// render/entity/models/skeleton.rs - Famille `SkeletonModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SkeletonModel` — kinds `ModelKind::Skeleton`,
// `ModelKind::Stray`, `ModelKind::WitherSkeleton`.
//
// `SkeletonModel.createBodyLayer()` (64x32) :
//   `HumanoidModel.createMesh(CubeDeformation.NONE, 0.0F)` puis remplacement des
//   membres par des membres fins (2x12x2) :
//     right_arm texOffs(40,16) box(-1, -2, -1, 2, 12, 2) pivot (-5, 2, 0)
//     left_arm  idem mirroir, pivot (5, 2, 0)
//     right_leg texOffs(0, 16) box(-1, 0, -1, 2, 12, 2)  pivot (-2, 12, 0)
//     left_leg  idem mirroir, pivot (2, 12, 0)
//   7 cubes (portés par `humanoid::skeleton`).
//
// `SkeletonModel.setupAnim` = `HumanoidModel.setupAnim` puis, si agressif avec
// une main vide ou sans arc, le geste de tir (`rightArm/leftArm` tendus +
// `AnimationUtils.bobArms`). `prepareMobModel` arme `ArmPose.BOW_AND_ARROW`
// (main principale) si `isAggressive && mainHand == BOW`. Porté par
// [`part_pose_ext`] via `EntityAnimationState` (`aggressive`, `attack_ticks`,
// `age_in_ticks`, `main_hand_bow`, `main_arm_right`, état humanoïde).
use super::humanoid;
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::{EntityAnimationState, HumanoidArmPose};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `SkeletonModel.createBodyLayer()` : mesh humanoïde à membres fins (7 cubes).
pub fn build() -> ModelPart {
    // MCP: SkeletonModel.createBodyLayer — HumanoidModel.createMesh + membres fins
    humanoid::skeleton()
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `HumanoidModel.setupAnim` (bras balancés, âge 0) — la branche agressive de
/// `SkeletonModel.setupAnim` dépend de l'état d'entité (hors `AnimParams`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    humanoid::part_rotation(name, base, p, false)
}

/// `SkeletonModel.prepareMobModel` + `setupAnim` complets.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut effective = *state;
    // `prepareMobModel` : remet les poses à EMPTY puis BOW_AND_ARROW si arc.
    effective.right_arm_pose = HumanoidArmPose::Empty;
    effective.left_arm_pose = HumanoidArmPose::Empty;
    if state.aggressive && state.main_hand_bow {
        if state.main_arm_right {
            effective.right_arm_pose = HumanoidArmPose::BowAndArrow;
        } else {
            effective.left_arm_pose = HumanoidArmPose::BowAndArrow;
        }
    }
    let mut pose = humanoid::part_pose_ext(name, base, p, &effective);
    if state.aggressive && !state.main_hand_bow {
        let attack = state.attack_ticks.clamp(0.0, 1.0);
        let f = (attack * PI).sin();
        let f1 = ((1.0 - (1.0 - attack) * (1.0 - attack)) * PI).sin();
        match name {
            "right_arm" => {
                let x = -PI / 2.0 - (f * 1.2 - f1 * 0.4);
                pose.rotation = [
                    x + (state.age_in_ticks * 0.067).sin() * 0.05,
                    -(0.1 - f * 0.6),
                    (state.age_in_ticks * 0.09).cos() * 0.05 + 0.05,
                ];
            }
            "left_arm" => {
                let x = -PI / 2.0 - (f * 1.2 - f1 * 0.4);
                pose.rotation = [
                    x - (state.age_in_ticks * 0.067).sin() * 0.05,
                    0.1 - f * 0.6,
                    -((state.age_in_ticks * 0.09).cos() * 0.05 + 0.05),
                ];
            }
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
    use crate::render::entity::models::ARM_SWING;

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 7 cubes, membres fins 2x12x2 (pivots ±5/±2), tête 8x8x8 identique au
    /// zombie, texture 64x32.
    #[test]
    fn boites_squelette_vanilla() {
        let s = build();
        assert_eq!(cubes(&s), 7);
        let arm = &s.get("right_arm").unwrap().cubes[0];
        assert_eq!(arm.tex_offs, [40, 16]);
        assert_eq!(arm.min, [-1.0, -2.0, -1.0]);
        assert_eq!(arm.max, [1.0, 10.0, 1.0]);
        assert!(s.get("left_arm").unwrap().cubes[0].mirror);
        let leg = &s.get("right_leg").unwrap().cubes[0];
        assert_eq!(leg.tex_offs, [0, 16]);
        assert_eq!(leg.max, [1.0, 12.0, 1.0]);
        assert_eq!(s.get("right_leg").unwrap().origin, [-2.0, 12.0, 0.0]);
        assert_eq!(s.get("left_leg").unwrap().origin, [2.0, 12.0, 0.0]);
        assert_eq!(s.get("head").unwrap().cubes[0].max, [4.0, 0.0, 4.0]);
        assert_eq!(tex_size(), [64, 32]);
    }

    /// Bornes d'animation : bras opposés `±1.0·amount` (zRot ±0.1 du bob à
    /// l'âge 0), jambes `±1.4·amount`, tête directe.
    #[test]
    fn animation_squelette() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: -120.0,
            head_pitch: 0.0,
        };
        let right = part_rotation("right_arm", [0.0; 3], &p);
        assert!((right[0] - ARM_SWING).abs() < 1e-5);
        assert!((right[2] - 0.1).abs() < 1e-6);
        let left = part_rotation("left_arm", [0.0; 3], &p);
        assert!((left[0] + ARM_SWING).abs() < 1e-5);
        assert!((left[2] + 0.1).abs() < 1e-6);
        assert!((part_rotation("right_leg", [0.0; 3], &p)[0] + 1.4).abs() < 1e-5);
        assert!((part_rotation("left_leg", [0.0; 3], &p)[0] - 1.4).abs() < 1e-5);
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-3, "lacet direct");
        assert_eq!(part_rotation("hat", [0.0; 3], &p), head);
    }
}
