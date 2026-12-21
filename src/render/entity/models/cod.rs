// render/entity/models/cod.rs - Famille `CodModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.CodModel.createBodyLayer`
// (`LayerDefinitions.COD`, texture 32x32) — kinds `ModelKind::Cod`.
//
//   body     texOffs(0, 0)  box(-1,-2, 0, 2,4,7) pivot (0, 22, 0)
//   head     texOffs(11, 0) box(-1,-2,-3, 2,4,3) pivot (0, 22, 0)
//   nose     texOffs(0, 0)  box(-1,-2,-1, 2,3,1) pivot (0, 22, -3)
//   right_fin texOffs(22, 1) box(-2,0,-1, 2,0,2) pivot (-1,23,0) rot z=-π/4
//   left_fin  texOffs(22, 4) box( 0,0,-1, 2,0,2) pivot ( 1,23,0) rot z= π/4
//   tail_fin  texOffs(22, 3) box( 0,-2,0, 0,4,4) pivot (0, 22, 7)
//   top_fin   texOffs(20, -6) box(0,-1,-1, 0,1,6) pivot (0, 20, 0)
//
// `CodModel.setupAnim` (l.42-48) : `tail_fin.yRot = -f * 0.45F *
// Mth.sin(0.6F * ageInTicks)` avec `f = isInWater() ? 1.0F : 1.5F` — porté
// par [`part_pose_ext`] via `EntityAnimationState::{age_in_ticks, in_water}` ;
// `part_rotation` sans âge conserve `base`.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `CodModel.createBodyLayer` : 7 boîtes (corps, tête, nez, 2 nageoires,
/// queue, aileron dorsal).
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 22.0, 0.0]).add_box([0, 0], [-1.0, -2.0, 0.0], [2.0, 4.0, 7.0]),
        )
        .child(
            "head",
            ModelPart::new([0.0, 22.0, 0.0]).add_box([11, 0], [-1.0, -2.0, -3.0], [2.0, 4.0, 3.0]),
        )
        .child(
            "nose",
            ModelPart::new([0.0, 22.0, -3.0]).add_box([0, 0], [-1.0, -2.0, -1.0], [2.0, 3.0, 1.0]),
        )
        .child(
            "right_fin",
            ModelPart::new([-1.0, 23.0, 0.0])
                .rotated([0.0, 0.0, -45.0]) // -π/4
                .add_box([22, 1], [-2.0, 0.0, -1.0], [2.0, 0.0, 2.0]),
        )
        .child(
            "left_fin",
            ModelPart::new([1.0, 23.0, 0.0])
                .rotated([0.0, 0.0, 45.0]) // π/4
                .add_box([22, 4], [0.0, 0.0, -1.0], [2.0, 0.0, 2.0]),
        )
        .child(
            "tail_fin",
            ModelPart::new([0.0, 22.0, 7.0]).add_box([22, 3], [0.0, -2.0, 0.0], [0.0, 4.0, 4.0]),
        )
        .child(
            "top_fin",
            ModelPart::new([0.0, 20.0, 0.0]).add_box([20, 0], [0.0, -1.0, -1.0], [0.0, 1.0, 6.0]),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}

/// Rotation d'une partie (`CodModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
///
/// La seule animation Vanilla est `tail_fin.yRot = -f * 0.45 * sin(0.6 *
/// ageInTicks)` (`f = isInWater() ? 1.0 : 1.5`, bornes ±0.675 rad) : `AnimParams`
/// n'a ni âge ni état d'eau → aucune composante portable, `base` est conservé.
///
/// Note UV : `top_fin` a `texOffs(20, -6)` (composante négative non
/// représentable par `Cube.tex_offs: [u32; 2]`, cf. `model.rs`) ; la valeur
/// stockée est `[20, 0]` (à corriger si `tex_offs` devient signé).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `CodModel.setupAnim` avec âge et état d'eau.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if name == "tail_fin" {
        let f = if state.in_water { 1.0 } else { 1.5 };
        pose.rotation[1] = -f * 0.45 * (0.6 * state.age_in_ticks).sin();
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

    /// 7 boîtes, pivots/rotations des nageoires et tailles plates exacts.
    #[test]
    fn boites_morue_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 7);
        assert_eq!(
            m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>(),
            7
        );

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 22.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        assert_eq!(body.cubes[0].max, [1.0, 2.0, 7.0]);

        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 22.0, 0.0]);
        assert_eq!(head.cubes[0].tex_offs, [11, 0]);
        assert_eq!(head.cubes[0].min, [-1.0, -2.0, -3.0]);

        let nose = m.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, 22.0, -3.0]);
        assert_eq!(nose.cubes[0].tex_offs, [0, 0]);
        assert_eq!(nose.cubes[0].max, [1.0, 1.0, 0.0]);

        let right = m.get("right_fin").unwrap();
        assert_eq!(right.origin, [-1.0, 23.0, 0.0]);
        assert_eq!(right.rotation, [0.0, 0.0, -45.0], "-π/4");
        assert_eq!(right.cubes[0].tex_offs, [22, 1]);
        assert_eq!(right.cubes[0].size(), [2.0, 0.0, 2.0]);
        let left = m.get("left_fin").unwrap();
        assert_eq!(left.origin, [1.0, 23.0, 0.0]);
        assert_eq!(left.rotation, [0.0, 0.0, 45.0], "π/4");
        assert_eq!(left.cubes[0].tex_offs, [22, 4]);

        let tail = m.get("tail_fin").unwrap();
        assert_eq!(tail.origin, [0.0, 22.0, 7.0]);
        assert_eq!(tail.cubes[0].tex_offs, [22, 3]);
        assert_eq!(tail.cubes[0].size(), [0.0, 4.0, 4.0]);

        let top = m.get("top_fin").unwrap();
        assert_eq!(top.origin, [0.0, 20.0, 0.0]);
        assert_eq!(top.cubes[0].size(), [0.0, 1.0, 6.0]);
        // Vanilla `texOffs(20, -6)` : composante négative stockée à 0 (u32).
        assert_eq!(top.cubes[0].tex_offs, [20, 0]);
    }

    /// `LayerDefinition.create(mesh, 32, 32)`.
    #[test]
    fn texture_32x32() {
        assert_eq!(tex_size(), [32, 32]);
    }

    /// Chemin historique sans âge/état d'eau : `base` conservé, bornes Vanilla
    /// documentées (`|tail_fin.yRot| ≤ 1.5 * 0.45 = 0.675`).
    #[test]
    fn animation_documentee_sans_age() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        assert_eq!(part_rotation("tail_fin", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("body", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        let mut m = build();
        animate(&mut m, &p);
        assert_eq!(m.get("tail_fin").unwrap().rotation, [0.0; 3]);
        // Les nageoires gardent leur rotation `PartPose` (±π/4).
        assert_eq!(m.get("right_fin").unwrap().rotation, [0.0, 0.0, -45.0]);
    }

    /// `setupAnim` étendu : queue selon âge et `isInWater`.
    #[test]
    fn animation_morue_age_eau() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let water = EntityAnimationState {
            age_in_ticks: 2.0,
            in_water: true,
            ..EntityAnimationState::default()
        };
        let air = EntityAnimationState {
            in_water: false,
            ..water
        };
        let tail_w = part_pose_ext("tail_fin", [0.0; 3], &p, &water);
        assert!((tail_w.rotation[1] + 0.45 * (2.0f32 * 0.6).sin()).abs() < 1e-5);
        let tail_a = part_pose_ext("tail_fin", [0.0; 3], &p, &air);
        assert!((tail_a.rotation[1] + 1.5 * 0.45 * (2.0f32 * 0.6).sin()).abs() < 1e-5);
        assert_eq!(part_pose_ext("body", [0.0; 3], &p, &water).rotation, [0.0; 3]);
        // Âge 0 : aucune rotation.
        let zero = part_pose_ext("tail_fin", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(zero.rotation, [0.0; 3]);
    }
}
