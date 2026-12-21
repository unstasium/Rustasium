// render/entity/models/zombie_villager.rs - Famille `ZombieVillagerModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.ZombieVillagerModel` — kinds `ModelKind::ZombieVillager`.
//
// `ZombieVillagerModel.createBodyLayer()` (64x64) :
//   `HumanoidModel.createMesh(NONE, 0.0F)` puis :
//     head  texOffs(0, 0)  box(-4, -10, -4, 8, 10, 8)   (2 cubes sur la partie)
//           texOffs(24, 0) box(-1, -3, -6, 2, 4, 2)     pivot ZERO
//     hat   texOffs(32, 0) box(-4, -10, -4, 8, 10, 8, gonflé 0.5)
//           + enfant hat_rim texOffs(30, 47) box(-8, -8, -6, 16, 16, 1)
//             pivot ZERO, rotation (−π/2, 0, 0)
//     body  texOffs(16, 20) box(-4, 0, -3, 8, 12, 6)
//           texOffs(0, 38)  box(-4, 0, -3, 8, 20, 6, gonflé 0.05)  pivot ZERO
//     right_arm texOffs(44, 22) box(-3, -2, -2, 4, 12, 4) pivot (-5, 2, 0)
//     left_arm  idem mirroir (-1, -2, -2, 4, 12, 4),      pivot (5, 2, 0)
//     right_leg texOffs(0, 22)  box(-2, 0, -2, 4, 12, 4)  pivot (-2, 12, 0)
//     left_leg  idem mirroir,                              pivot (2, 12, 0)
//   10 cubes.
//
// `ZombieVillagerModel.setupAnim` = `HumanoidModel.setupAnim` +
// `AnimationUtils.animateZombieArms(leftArm, rightArm, isAggressive,
// attackTime, ageInTicks)`. Porté par [`part_pose_ext`] via
// `EntityAnimationState` (`aggressive`, `attack_ticks`, `age_in_ticks` + état
// humanoïde) ; `hatVisible(flag)` masque tête/chapeau/bord via
// `PartPose.visible` (`hat_visible`, vrai par défaut).
use super::{humanoid, zombie};
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `ZombieVillagerModel.createBodyLayer()` (10 cubes).
pub fn build() -> ModelPart {
    // MCP: ZombieVillagerModel.createBodyLayer
    let hat_rim = ModelPart::new([0.0, 0.0, 0.0])
        .rotated([(-PI / 2.0).to_degrees(), 0.0, 0.0])
        .add_box([30, 47], [-8.0, -8.0, -6.0], [16.0, 16.0, 1.0]);
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-4.0, -10.0, -4.0], [8.0, 10.0, 8.0])
                .add_box([24, 0], [-1.0, -3.0, -6.0], [2.0, 4.0, 2.0]),
        )
        .child(
            "hat",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box_inflated([32, 0], [-4.0, -10.0, -4.0], [8.0, 10.0, 8.0], 0.5)
                .child("hat_rim", hat_rim),
        )
        .child(
            "body",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([16, 20], [-4.0, 0.0, -3.0], [8.0, 12.0, 6.0])
                .add_box_inflated([0, 38], [-4.0, 0.0, -3.0], [8.0, 20.0, 6.0], 0.05),
        )
        .child(
            "right_arm",
            ModelPart::new([-5.0, 2.0, 0.0]).add_box(
                [44, 22],
                [-3.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
        .child(
            "left_arm",
            ModelPart::new([5.0, 2.0, 0.0]).add_box_mirrored(
                [44, 22],
                [-1.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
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
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// `HumanoidModel.setupAnim` + `animateZombieArms` (`isAggressive = false`,
/// `attackTime = 0`, âge 0) : identique à `AbstractZombieModel`.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    humanoid::part_rotation(name, base, p, true)
}

/// `ZombieVillagerModel.setupAnim` complet (+ `hatVisible`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = zombie::part_pose_ext(name, base, p, state);
    if matches!(name, "head" | "hat" | "hat_rim") {
        pose.visible = state.hat_visible;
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
    use crate::render::entity::models::ZOMBIE_ARM_X;

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 10 cubes : tête à 2 boîtes (crâne 10 de haut + nez 2x4x2), chapeau gonflé
    /// 0.5 + bord (`hat_rim`, rotation −90°), corps à 2 boîtes (dont veste
    /// gonflée 0.05), membres et pivots Vanilla.
    #[test]
    fn boites_zombie_villager_vanilla() {
        let m = build();
        assert_eq!(cubes(&m), 10);
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 2);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].max, [4.0, 0.0, 4.0]);
        assert_eq!(head.cubes[1].tex_offs, [24, 0]);
        assert_eq!(head.cubes[1].min, [-1.0, -3.0, -6.0]);
        assert_eq!(head.cubes[1].max, [1.0, 1.0, -4.0]);
        let hat = m.get("hat").unwrap();
        assert_eq!(hat.cubes[0].inflate, 0.5);
        let rim = hat.get("hat_rim").unwrap();
        assert_eq!(rim.cubes[0].tex_offs, [30, 47]);
        assert_eq!(rim.origin, [0.0, 0.0, 0.0]);
        assert!((rim.rotation[0] + 90.0).abs() < 1e-4);
        let body = m.get("body").unwrap();
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [16, 20]);
        assert_eq!(body.cubes[1].tex_offs, [0, 38]);
        assert_eq!(body.cubes[1].inflate, 0.05);
        assert_eq!(m.get("right_leg").unwrap().origin, [-2.0, 12.0, 0.0]);
        assert_eq!(m.get("left_leg").unwrap().origin, [2.0, 12.0, 0.0]);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Bornes d'animation : bras tendus du zombie ; le bord du chapeau suit le
    /// chapeau (rotation statique −90° conservée).
    #[test]
    fn animation_zombie_villager() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        let r = part_rotation("right_arm", [0.0; 3], &p);
        assert!((r[0] - ZOMBIE_ARM_X).abs() < 1e-6);
        assert!((r[1] + 0.1).abs() < 1e-6);
        assert!((r[2] - 0.1).abs() < 1e-6);
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1].to_degrees() - 45.0).abs() < 1e-3);
        assert_eq!(part_rotation("hat", [0.0; 3], &p), head);
        // hat_rim : rotation statique (−90°) inchangée par l'animation.
        assert_eq!(
            part_rotation("hat_rim", [(-90.0f32).to_radians(), 0.0, 0.0], &p)[0],
            (-90.0f32).to_radians()
        );
    }
}
