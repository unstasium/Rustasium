// render/entity/models/tadpole.rs - Famille `TadpoleModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.TadpoleModel.createBodyLayer`
// (`LayerDefinitions.TADPOLE`, texture 16x16) — kinds `ModelKind::Tadpole`.
//
//   body texOffs(0, 0) box(-1.5, -1, 0, 3,2,3) pivot (0, 22, -3)
//   tail texOffs(0, 0) box( 0,   -1, 0, 0,2,7) pivot (0, 22,  0)
//
// `TadpoleModel.setupAnim` (l.45-48) : `tail.yRot = -f * 0.25F *
// Mth.sin(0.3F * ageInTicks)` avec `f = isInWater() ? 1.0F : 1.5F` — porté par
// [`part_pose_ext`] via `EntityAnimationState::{age_in_ticks, in_water}` ;
// `part_rotation` sans âge conserve `base`.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `TadpoleModel.createBodyLayer` : 2 boîtes (body, tail).
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 22.0, -3.0]).add_box([0, 0], [-1.5, -1.0, 0.0], [3.0, 2.0, 3.0]),
        )
        .child(
            "tail",
            ModelPart::new([0.0, 22.0, 0.0]).add_box([0, 0], [0.0, -1.0, 0.0], [0.0, 2.0, 7.0]),
        )
}

/// `LayerDefinition.create(mesh, 16, 16)`.
pub fn tex_size() -> [u32; 2] {
    [16, 16]
}

/// Rotation d'une partie (`TadpoleModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
///
/// La seule animation Vanilla est `tail.yRot = -f * 0.25 * sin(0.3 * ageInTicks)`
/// (`f = isInWater() ? 1.0 : 1.5`, bornes ±0.375 rad) : `AnimParams` n'a ni
/// âge ni état d'eau → aucune composante portable, `base` est conservé.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `TadpoleModel.setupAnim` avec âge et état d'eau.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if name == "tail" {
        let f = if state.in_water { 1.0 } else { 1.5 };
        pose.rotation[1] = -f * 0.25 * (0.3 * state.age_in_ticks).sin();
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

    /// 2 boîtes, pivots et texOffs exacts de `createBodyLayer`.
    #[test]
    fn boites_tetard_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 2, "body + tail");
        assert_eq!(
            m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>(),
            2
        );

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 22.0, -3.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        assert_eq!(body.cubes[0].min, [-1.5, -1.0, 0.0]);
        assert_eq!(body.cubes[0].max, [1.5, 1.0, 3.0]);

        let tail = m.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, 22.0, 0.0]);
        assert_eq!(tail.cubes[0].tex_offs, [0, 0]);
        assert_eq!(tail.cubes[0].size(), [0.0, 2.0, 7.0]);
        assert_eq!(tail.cubes[0].max, [0.0, 1.0, 7.0]);
    }

    /// `LayerDefinition.create(mesh, 16, 16)` (le PNG fait 16x16).
    #[test]
    fn texture_16x16() {
        assert_eq!(tex_size(), [16, 16]);
    }

    /// Chemin historique sans âge/état d'eau : `base` conservé, bornes Vanilla
    /// documentées (`|tail.yRot| ≤ 1.5 * 0.25 = 0.375`).
    #[test]
    fn animation_documentee_sans_age() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 1.0,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        assert_eq!(part_rotation("tail", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("body", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        let mut m = build();
        animate(&mut m, &p);
        assert_eq!(m.get("tail").unwrap().rotation, [0.0; 3]);
    }

    /// `setupAnim` étendu : queue selon âge et eau.
    #[test]
    fn animation_tetard_age_eau() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let water = EntityAnimationState {
            age_in_ticks: 4.0,
            in_water: true,
            ..EntityAnimationState::default()
        };
        let tail = part_pose_ext("tail", [0.0; 3], &p, &water);
        assert!((tail.rotation[1] + 0.25 * (0.3 * 4.0f32).sin()).abs() < 1e-5);
        let air = EntityAnimationState {
            in_water: false,
            ..water
        };
        let tail = part_pose_ext("tail", [0.0; 3], &p, &air);
        assert!((tail.rotation[1] + 1.5 * 0.25 * (0.3 * 4.0f32).sin()).abs() < 1e-5);
        assert_eq!(part_pose_ext("body", [0.0; 3], &p, &water).rotation, [0.0; 3]);
    }
}
