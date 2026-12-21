// render/entity/models/lava_slime.rs - Famille `LavaSlimeModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.LavaSlimeModel` — kinds `ModelKind::MagmaCube`.
//
// 8 segments `cube0`..`cube7` (1 unité de haut, `y = 16 + i`) :
//   i ∈ {0, 1, 4, 5, 6, 7} → texOffs(0, i) ;
//   i == 2 → texOffs(24, 10) ; i == 3 → texOffs(24, 19) ;
//   boîte (-4, 16 + i, -4, 8, 1, 8) ;
// + `inside_cube` texOffs(0, 16) boîte (-2, 18, -2, 4, 4, 4).
// `LayerDefinition.create(mesh, 64, 32)`.
//
// `setupAnim` est vide. `prepareMobModel` translate les 8 segments en y selon
// le `squish` (`bodyCubes[i].y = -(4 - i) * f * 1.7`, `f = max(0,
// Mth.lerp(partialTick, oSquish, squish))`) : porté par [`part_pose_ext`] via
// `EntityAnimationState::squish` (`PartPose.offset[1]`, pivots ZERO des
// segments). Le `MagmaCubeRenderer.scale` applique la taille variable hors
// modèle (rendu).
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `LavaSlimeModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let mut root = ModelPart::new([0.0, 0.0, 0.0]);
    for i in 0..8 {
        // `int j = 0; int k = i;` puis `i == 2 → (24, 10)`, `i == 3 → (24, 19)`.
        let (j, k) = match i {
            2 => (24, 10),
            3 => (24, 19),
            _ => (0, i as u32),
        };
        root = root.child(
            &format!("cube{}", i),
            ModelPart::new([0.0, 0.0, 0.0]).add_box(
                [j, k],
                [-4.0, 16.0 + i as f32, -4.0],
                [8.0, 1.0, 8.0],
            ),
        );
    }
    root.child(
        "inside_cube",
        ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 16], [-2.0, 18.0, -2.0], [4.0, 4.0, 4.0]),
    )
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `LavaSlimeModel.setupAnim` : vide — la rotation du modèle est conservée.
pub fn part_rotation(_name: &str, base: [f32; 3], _p: &AnimParams) -> [f32; 3] {
    base
}

/// `LavaSlimeModel.prepareMobModel` : translation en y des 8 segments selon le
/// `squish` (`f = max(0, state.squish)`, `cube_i.y = -(4 - i) × f × 1.7`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if let Some(i) = name
        .strip_prefix("cube")
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|i| (0..8).contains(i))
    {
        let f = state.squish.max(0.0);
        pose.offset[1] = -((4 - i) as f32) * f * 1.7;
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

    /// 9 cubes : 8 segments (1 de haut, `y = 16 + i`) + `inside_cube`.
    #[test]
    fn boites_magma_cube_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 9);
        for i in 0..8 {
            let part = m.get(&format!("cube{}", i)).unwrap();
            assert_eq!(part.cubes.len(), 1, "cube{}", i);
            let cube = &part.cubes[0];
            let (j, k) = match i {
                2 => (24, 10),
                3 => (24, 19),
                _ => (0, i as u32),
            };
            assert_eq!(cube.tex_offs, [j, k], "cube{}", i);
            assert_eq!(cube.min, [-4.0, 16.0 + i as f32, -4.0], "cube{}", i);
            assert_eq!(cube.max, [4.0, 17.0 + i as f32, 4.0], "cube{}", i);
        }
        let inside = &m.get("inside_cube").unwrap().cubes[0];
        assert_eq!(inside.tex_offs, [0, 16]);
        assert_eq!(inside.min, [-2.0, 18.0, -2.0]);
        assert_eq!(inside.max, [2.0, 22.0, 2.0]);
    }

    /// `setupAnim` vide : les rotations du modèle sont conservées.
    #[test]
    fn setup_anim_vide_magma() {
        let p = AnimParams {
            limb_swing: 0.2,
            limb_swing_amount: 1.0,
            head_yaw: 10.0,
            head_pitch: 5.0,
        };
        let m = build();
        for (name, part) in &m.children {
            assert_eq!(part_rotation(name, part.rotation, &p), part.rotation);
        }
    }

    /// `prepareMobModel` : `cube_i.y = -(4 - i) × f × 1.7` (f = squish ≥ 0).
    #[test]
    fn squish_magma_cube() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            squish: 1.0,
            ..EntityAnimationState::default()
        };
        for i in 0..8 {
            let pose = part_pose_ext(&format!("cube{}", i), [0.0; 3], &p, &s);
            let expected = -((4 - i) as f32) * 1.7;
            assert!((pose.offset[1] - expected).abs() < 1e-5, "cube{}", i);
            assert_eq!(pose.offset[0], 0.0);
            assert_eq!(pose.offset[2], 0.0);
        }
        // `inside_cube` n'est pas translaté.
        assert_eq!(part_pose_ext("inside_cube", [0.0; 3], &p, &s).offset, [0.0; 3]);
        // Squish négatif borné à 0 ; squish partiel.
        let neg = EntityAnimationState {
            squish: -0.5,
            ..EntityAnimationState::default()
        };
        assert_eq!(part_pose_ext("cube0", [0.0; 3], &p, &neg).offset, [0.0; 3]);
        let half = EntityAnimationState {
            squish: 0.5,
            ..EntityAnimationState::default()
        };
        assert!(
            (part_pose_ext("cube0", [0.0; 3], &p, &half).offset[1] + 4.0 * 0.5 * 1.7).abs()
                < 1e-5
        );
        // Défaut (squish 0) : aucun décalage.
        assert_eq!(
            part_pose_ext("cube3", [0.0; 3], &p, &EntityAnimationState::default()).offset,
            [0.0; 3]
        );
    }

    /// `LayerDefinition.create(mesh, 64, 32)`.
    #[test]
    fn texture_magma_64x32() {
        assert_eq!(tex_size(), [64, 32]);
    }
}
