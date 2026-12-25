// render/entity/models/drowned.rs - Famille `DrownedModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.DrownedModel` — kinds `ModelKind::Drowned`.
//
// `DrownedModel.createBodyLayer(CubeDeformation.NONE)` (64x64) :
//   `HumanoidModel.createMesh(NONE, 0.0F)` puis remplacement de deux membres
//   (textures décalées, **sans** miroir) :
//     left_arm texOffs(32, 48) box(-1, -2, -2, 4, 12, 4) pivot (5, 2, 0)
//     left_leg texOffs(16, 48) box(-2, 0, -2, 4, 12, 4)  pivot (1.9, 12, 0)
//   7 cubes.
//
// `DrownedModel.setupAnim` = `ZombieModel.setupAnim`
// (`HumanoidModel` + `animateZombieArms`) puis :
//   - `ArmPose.THROW_SPEAR` (trident en main + agressif, `prepareMobModel`) :
//     l'état expose `right_arm_pose`/`left_arm_pose = ThrowSpear`, appliqué
//     par `HumanoidModel` puis réappliqué ici comme Java
//     (`xRot = xRot·0.5 − π`, `yRot = 0`) ;
//   - branche `swimAmount > 0` : bras/bras/jambes de nage
//     (`rotlerpRad` vers `−2.5132742`, `±0.15`, tête à 0).
// Porté par [`part_pose_ext`] via `EntityAnimationState` (`swim_amount`,
// `right_arm_pose`/`left_arm_pose`, `age_in_ticks` + état zombie).
//
// Couche `DrownedOuterLayer` (`drowned_outer_layer.png`,
// `createBodyLayer(new CubeDeformation(0.25F))`) : géométrie dédiée
// `build_outer()` ajoutée par `render/entity::entity_layers_ext`.
use super::{humanoid, zombie};
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::{EntityAnimationState, HumanoidArmPose};
use crate::render::entity::model::{ModelPart, PartPose};

/// `DrownedModel.createBodyLayer(CubeDeformation)` : `HumanoidModel.createMesh`
/// avec la déformation demandée, puis bras/jambe gauches remplacés (sans
/// miroir, UV 32,48 / 16,48) avec la **même** déformation.
pub fn create_body_layer(deformation: f32) -> ModelPart {
    let mut root = humanoid::create_mesh(deformation, 0.0);
    root.set_child(
        "left_arm",
        ModelPart::new([5.0, 2.0, 0.0]).add_box_inflated(
            [32, 48],
            [-1.0, -2.0, -2.0],
            [4.0, 12.0, 4.0],
            deformation,
        ),
    );
    root.set_child(
        "left_leg",
        ModelPart::new([1.9, 12.0, 0.0]).add_box_inflated(
            [16, 48],
            [-2.0, 0.0, -2.0],
            [4.0, 12.0, 4.0],
            deformation,
        ),
    );
    root
}

/// `DrownedModel.createBodyLayer(CubeDeformation.NONE)` (7 cubes).
pub fn build() -> ModelPart {
    create_body_layer(0.0)
}

/// `DrownedOuterLayer` (`LayerDefinitions.DROWNED_OUTER_LAYER`) :
/// `DrownedModel.createBodyLayer(new CubeDeformation(0.25F))`.
pub fn build_outer() -> ModelPart {
    create_body_layer(0.25)
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// `AbstractZombieModel.setupAnim` : marche humanoïde + bras tendus
/// (`animateZombieArms`, `isAggressive = false`, `attackTime = 0`, âge 0) ;
/// trident et nage dépendent de l'état d'entité (hors `AnimParams`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    humanoid::part_rotation(name, base, p, true)
}

/// `DrownedModel.setupAnim` complet (trident + nage).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = zombie::part_pose_ext(name, base, p, state);
    // Branche THROW_SPEAR après `super.setupAnim`.
    match name {
        "left_arm" if state.left_arm_pose == HumanoidArmPose::ThrowSpear => {
            pose.rotation[0] = pose.rotation[0] * 0.5 - std::f32::consts::PI;
            pose.rotation[1] = 0.0;
        }
        "right_arm" if state.right_arm_pose == HumanoidArmPose::ThrowSpear => {
            pose.rotation[0] = pose.rotation[0] * 0.5 - std::f32::consts::PI;
            pose.rotation[1] = 0.0;
        }
        _ => {}
    }
    // `if (this.swimAmount > 0.0F)`.
    if state.swim_amount > 0.0 {
        let swim = state.swim_amount.clamp(0.0, 1.0);
        let s = (0.1 * state.age_in_ticks).sin();
        match name {
            "right_arm" => {
                pose.rotation[0] = humanoid::rotlerp_rad(swim, pose.rotation[0], -2.5132742)
                    + swim * 0.35 * s;
                pose.rotation[2] = humanoid::rotlerp_rad(swim, pose.rotation[2], -0.15);
            }
            "left_arm" => {
                pose.rotation[0] = humanoid::rotlerp_rad(swim, pose.rotation[0], -2.5132742)
                    - swim * 0.35 * s;
                pose.rotation[2] = humanoid::rotlerp_rad(swim, pose.rotation[2], 0.15);
            }
            "left_leg" => pose.rotation[0] -= swim * 0.55 * s,
            "right_leg" => pose.rotation[0] += swim * 0.55 * s,
            "head" | "hat" => pose.rotation[0] = 0.0,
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
    use crate::render::entity::models::ZOMBIE_ARM_X;

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 7 cubes : seul le bras/la jambe gauches changent (texOffs 32,48 / 16,48,
    /// non miroir), les pivots restent ceux d'`HumanoidModel`.
    #[test]
    fn boites_drowned_vanilla() {
        let d = build();
        assert_eq!(cubes(&d), 7);
        let la = &d.get("left_arm").unwrap().cubes[0];
        assert_eq!(la.tex_offs, [32, 48]);
        assert_eq!(la.min, [-1.0, -2.0, -2.0]);
        assert_eq!(la.max, [3.0, 10.0, 2.0]);
        assert!(!la.mirror, "left_arm du drowned non miroité");
        let ll = &d.get("left_leg").unwrap().cubes[0];
        assert_eq!(ll.tex_offs, [16, 48]);
        assert_eq!(ll.max, [2.0, 12.0, 2.0]);
        assert!(!ll.mirror, "left_leg du drowned non miroité");
        assert_eq!(d.get("left_arm").unwrap().origin, [5.0, 2.0, 0.0]);
        assert_eq!(d.get("left_leg").unwrap().origin, [1.9, 12.0, 0.0]);
        // Les membres droits et la tête restent ceux d'`HumanoidModel`.
        assert!(d.get("right_arm").unwrap().cubes[0].max == [1.0, 10.0, 2.0]);
        assert_eq!(d.get("head").unwrap().cubes[0].tex_offs, [0, 0]);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// `DrownedOuterLayer` : `createBodyLayer(0.25F)` gonfle les 7 cubes de
    /// 0.25 (et le chapeau de `0.25 + 0.5`), sans miroir sur les membres
    /// gauches.
    #[test]
    fn couche_exterieure_drowned_gonflee() {
        let outer = build_outer();
        assert_eq!(cubes(&outer), 7);
        let head = &outer.get("head").unwrap().cubes[0];
        assert!((head.inflate - 0.25).abs() < 1e-6);
        let hat = &outer.get("hat").unwrap().cubes[0];
        assert!((hat.inflate - 0.75).abs() < 1e-6);
        let la = &outer.get("left_arm").unwrap().cubes[0];
        assert!(!la.mirror);
        assert!((la.inflate - 0.25).abs() < 1e-6);
        assert_eq!(la.tex_offs, [32, 48]);
        let ll = &outer.get("left_leg").unwrap().cubes[0];
        assert!(!ll.mirror);
        assert!((ll.inflate - 0.25).abs() < 1e-6);
        assert_eq!(outer.get("left_arm").unwrap().origin, [5.0, 2.0, 0.0]);
        assert_eq!(outer.get("left_leg").unwrap().origin, [1.9, 12.0, 0.0]);
    }

    /// Bornes d'animation : mêmes bras tendus que le zombie.
    #[test]
    fn animation_drowned() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let r = part_rotation("right_arm", [0.0; 3], &p);
        assert!((r[0] - ZOMBIE_ARM_X).abs() < 1e-6);
        assert!((r[1] + 0.1).abs() < 1e-6);
        assert!((r[2] - 0.1).abs() < 1e-6);
        let l = part_rotation("left_arm", [0.0; 3], &p);
        assert!((l[0] - ZOMBIE_ARM_X).abs() < 1e-6);
        assert!((l[1] - 0.1).abs() < 1e-6);
        assert!((l[2] + 0.1).abs() < 1e-6);
    }
}
