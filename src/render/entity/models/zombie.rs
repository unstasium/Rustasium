// render/entity/models/zombie.rs - Famille `ZombieModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.ZombieModel` — kinds `ModelKind::Zombie`,
// `ModelKind::Husk`.
//
// `ZombieModel` n'a pas de `createBodyLayer` : sa couche est
// `LayerDefinitions.ZOMBIE = LayerDefinition.create(HumanoidModel.createMesh(
// CubeDeformation.NONE, 0.0F), 64, 64)` (tête, chapeau, corps et 4 membres,
// 7 cubes — portée par `humanoid::create_mesh`).
//
// `ZombieModel.setupAnim` = `AbstractZombieModel.setupAnim` :
//   `HumanoidModel.setupAnim(...)` puis
//   `AnimationUtils.animateZombieArms(leftArm, rightArm, isAggressive,
//    attackTime, ageInTicks)`.
// Porté par [`part_pose_ext`] via `EntityAnimationState` (`aggressive`,
// `attack_ticks`, `age_in_ticks` + tout l'état humanoïde) ; le chemin
// historique `part_rotation` reste l'état neutre (`isAggressive = false`,
// `attackTime = 0`, âge 0).
use super::humanoid;
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `LayerDefinitions.ZOMBIE` : `HumanoidModel.createMesh(NONE, 0)` (7 cubes).
pub fn build() -> ModelPart {
    // MCP: ZombieModel.java + LayerDefinitions.ZOMBIE — HumanoidModel.createMesh
    humanoid::create_mesh(0.0, 0.0)
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// `AbstractZombieModel.setupAnim` : marche humanoïde + bras tendus
/// (`animateZombieArms`, `isAggressive = false`, `attackTime = 0`, âge 0).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    humanoid::part_rotation(name, base, p, true)
}

/// `AbstractZombieModel.setupAnim` complet : `HumanoidModel` puis
/// `animateZombieArms`.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = humanoid::part_pose_ext(name, base, p, state);
    let attack = state.attack_ticks.clamp(0.0, 1.0);
    match name {
        "right_arm" => {
            pose.rotation = humanoid::zombie_arm_pose(
                true,
                state.aggressive,
                attack,
                state.age_in_ticks,
            );
        }
        "left_arm" => {
            pose.rotation = humanoid::zombie_arm_pose(
                false,
                state.aggressive,
                attack,
                state.age_in_ticks,
            );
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
    use crate::render::entity::models::{LEG_SWING, ZOMBIE_ARM_X};

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 7 cubes (tête, chapeau, corps, 2 bras, 2 jambes) et pivots Vanilla.
    #[test]
    fn boites_zombie_vanilla() {
        let z = build();
        assert_eq!(cubes(&z), 7);
        assert_eq!(z.get("head").unwrap().cubes[0].tex_offs, [0, 0]);
        assert_eq!(z.get("head").unwrap().cubes[0].min, [-4.0, -8.0, -4.0]);
        assert_eq!(z.get("hat").unwrap().cubes[0].tex_offs, [32, 0]);
        assert_eq!(z.get("hat").unwrap().cubes[0].inflate, 0.5);
        assert_eq!(z.get("body").unwrap().cubes[0].tex_offs, [16, 16]);
        assert_eq!(z.get("right_arm").unwrap().origin, [-5.0, 2.0, 0.0]);
        assert_eq!(z.get("left_arm").unwrap().origin, [5.0, 2.0, 0.0]);
        assert!(z.get("left_arm").unwrap().cubes[0].mirror);
        assert_eq!(z.get("right_leg").unwrap().origin, [-1.9, 12.0, 0.0]);
        assert_eq!(z.get("left_leg").unwrap().origin, [1.9, 12.0, 0.0]);
        assert!(z.get("left_leg").unwrap().cubes[0].mirror);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Bornes d'animation : bras tendus `−π/2.25` (y/z ±0.1), jambes opposées
    /// `±1.4` à la demi-phase, tête lacet direct.
    #[test]
    fn animation_zombie() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: 30.0,
        };
        let right = part_rotation("right_arm", [0.0; 3], &p);
        assert!((right[0] - ZOMBIE_ARM_X).abs() < 1e-6);
        assert!((right[1] + 0.1).abs() < 1e-6);
        assert!((right[2] - 0.1).abs() < 1e-6);
        let left = part_rotation("left_arm", [0.0; 3], &p);
        assert!((left[0] - ZOMBIE_ARM_X).abs() < 1e-6);
        assert!((left[1] - 0.1).abs() < 1e-6);
        assert!((left[2] + 0.1).abs() < 1e-6);
        // Jambes : phase 0.5 → cos(π) = −1 (droite) / +1 (gauche).
        assert!((part_rotation("right_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_leg", [0.0; 3], &p)[0] - LEG_SWING).abs() < 1e-5);
        // Tête : lacet direct à 90°, tangage direct ; chapeau copié.
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-3);
        assert!((head[0].to_degrees() - 30.0).abs() < 1e-3);
        assert_eq!(part_rotation("hat", [0.0; 3], &p), head);
    }
}
