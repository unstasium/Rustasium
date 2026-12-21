// render/entity/models/salmon.rs - Famille `SalmonModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SalmonModel.createBodyLayer`
// (`LayerDefinitions.SALMON`, texture 32x32) — kinds `ModelKind::Salmon`.
//
//   body_front(0,20,0) texOffs(0, 0) box(-1.5,-2.5,0, 3,5,8)
//     top_front_fin(0,-4.5,5) texOffs(2, 1) box(0,0,0, 0,2,3)
//   body_back(0,20,8) texOffs(0, 13) box(-1.5,-2.5,0, 3,5,8)
//     back_fin(0,0,8)      texOffs(20, 10) box(0,-2.5,0, 0,5,6)
//     top_back_fin(0,-4.5,-1) texOffs(0, 2) box(0,0,0, 0,2,4)
//   head(0,20,0) texOffs(22, 0) box(-1,-2,-3, 2,4,3)
//   right_fin(-1.5,21.5,0) texOffs(-4,0) box(-2,0,0, 2,0,2) rot z=-π/4
//   left_fin(1.5,21.5,0)   texOffs(0, 0) box( 0,0,0, 2,0,2) rot z= π/4
//
// `SalmonModel.setupAnim` (l.45-54) : `body_back.yRot = -f * 0.25F *
// Mth.sin(f1 * 0.6F * ageInTicks)` avec `f/f1 = 1.3F/1.7F` hors eau (1.0 sinon)
// — porté par [`part_pose_ext`] via `EntityAnimationState::{age_in_ticks,
// in_water}` ; `part_rotation` sans âge conserve `base`.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `SalmonModel.createBodyLayer` : 8 boîtes (corps avant/arrière, tête,
/// 3 ailerons, 2 nageoires).
pub fn build() -> ModelPart {
    let body_front = ModelPart::new([0.0, 20.0, 0.0])
        .add_box([0, 0], [-1.5, -2.5, 0.0], [3.0, 5.0, 8.0])
        .child(
            "top_front_fin",
            ModelPart::new([0.0, -4.5, 5.0]).add_box([2, 1], [0.0, 0.0, 0.0], [0.0, 2.0, 3.0]),
        );
    let body_back = ModelPart::new([0.0, 20.0, 8.0])
        .add_box([0, 13], [-1.5, -2.5, 0.0], [3.0, 5.0, 8.0])
        .child(
            "back_fin",
            ModelPart::new([0.0, 0.0, 8.0]).add_box([20, 10], [0.0, -2.5, 0.0], [0.0, 5.0, 6.0]),
        )
        .child(
            "top_back_fin",
            ModelPart::new([0.0, -4.5, -1.0]).add_box([0, 2], [0.0, 0.0, 0.0], [0.0, 2.0, 4.0]),
        );
    ModelPart::new([0.0, 0.0, 0.0])
        .child("body_front", body_front)
        .child("body_back", body_back)
        .child(
            "head",
            ModelPart::new([0.0, 20.0, 0.0]).add_box([22, 0], [-1.0, -2.0, -3.0], [2.0, 4.0, 3.0]),
        )
        .child(
            "right_fin",
            ModelPart::new([-1.5, 21.5, 0.0])
                .rotated([0.0, 0.0, -45.0]) // -π/4
                .add_box([0, 0], [-2.0, 0.0, 0.0], [2.0, 0.0, 2.0]),
        )
        .child(
            "left_fin",
            ModelPart::new([1.5, 21.5, 0.0])
                .rotated([0.0, 0.0, 45.0]) // π/4
                .add_box([0, 0], [0.0, 0.0, 0.0], [2.0, 0.0, 2.0]),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}

/// Rotation d'une partie (`SalmonModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
///
/// La seule animation Vanilla est `body_back.yRot = -f * 0.25 * sin(f1 * 0.6 *
/// ageInTicks)` (`f = isInWater() ? 1.0 : 1.3`, `f1 = isInWater() ? 1.0 : 1.7`,
/// bornes ±0.325 en eau / ±0.5525 hors eau) : `AnimParams` n'a ni âge ni état
/// d'eau → aucune composante portable, `base` est conservé.
///
/// Note UV : `right_fin` a `texOffs(-4, 0)` (composante négative non
/// représentable par `Cube.tex_offs: [u32; 2]`, cf. `model.rs`) ; la valeur
/// stockée est `[0, 0]` (à corriger si `tex_offs` devient signé).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `SalmonModel.setupAnim` avec âge et état d'eau.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if name == "body_back" {
        let (f, f1) = if state.in_water { (1.0, 1.0) } else { (1.3, 1.7) };
        pose.rotation[1] = -f * 0.25 * (f1 * 0.6 * state.age_in_ticks).sin();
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

    fn cubes_rec(part: &ModelPart) -> usize {
        part.cubes.len()
            + part
                .children
                .iter()
                .map(|(_, c)| cubes_rec(c))
                .sum::<usize>()
    }

    /// 8 boîtes, hiérarchie corps avant/arrière + ailerons et pivots exacts.
    #[test]
    fn boites_saumon_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 5, "5 enfants racine");
        assert_eq!(cubes_rec(&m), 8, "8 boîtes Vanilla");

        let front = m.get("body_front").unwrap();
        assert_eq!(front.origin, [0.0, 20.0, 0.0]);
        assert_eq!(front.cubes[0].tex_offs, [0, 0]);
        assert_eq!(front.cubes[0].min, [-1.5, -2.5, 0.0]);
        assert_eq!(front.cubes[0].max, [1.5, 2.5, 8.0]);
        let top_front = front.get("top_front_fin").unwrap();
        assert_eq!(top_front.origin, [0.0, -4.5, 5.0]);
        assert_eq!(top_front.cubes[0].tex_offs, [2, 1]);
        assert_eq!(top_front.cubes[0].size(), [0.0, 2.0, 3.0]);

        let back = m.get("body_back").unwrap();
        assert_eq!(back.origin, [0.0, 20.0, 8.0]);
        assert_eq!(back.cubes[0].tex_offs, [0, 13]);
        let back_fin = back.get("back_fin").unwrap();
        assert_eq!(back_fin.origin, [0.0, 0.0, 8.0]);
        assert_eq!(back_fin.cubes[0].tex_offs, [20, 10]);
        assert_eq!(back_fin.cubes[0].size(), [0.0, 5.0, 6.0]);
        let top_back = back.get("top_back_fin").unwrap();
        assert_eq!(top_back.origin, [0.0, -4.5, -1.0]);
        assert_eq!(top_back.cubes[0].tex_offs, [0, 2]);

        assert_eq!(m.get("head").unwrap().origin, [0.0, 20.0, 0.0]);
        assert_eq!(m.get("head").unwrap().cubes[0].tex_offs, [22, 0]);

        let right = m.get("right_fin").unwrap();
        assert_eq!(right.origin, [-1.5, 21.5, 0.0]);
        assert_eq!(right.rotation, [0.0, 0.0, -45.0]);
        assert_eq!(right.cubes[0].size(), [2.0, 0.0, 2.0]);
        // Vanilla `texOffs(-4, 0)` : composante négative stockée à 0 (u32).
        assert_eq!(right.cubes[0].tex_offs, [0, 0]);
        let left = m.get("left_fin").unwrap();
        assert_eq!(left.origin, [1.5, 21.5, 0.0]);
        assert_eq!(left.rotation, [0.0, 0.0, 45.0]);
        assert_eq!(left.cubes[0].tex_offs, [0, 0]);
    }

    /// `LayerDefinition.create(mesh, 32, 32)`.
    #[test]
    fn texture_32x32() {
        assert_eq!(tex_size(), [32, 32]);
    }

    /// Chemin historique sans âge/état d'eau : `base` conservé (bornes Vanilla
    /// documentées : `|body_back.yRot| ≤ 0.325` en eau).
    #[test]
    fn animation_documentee_sans_age() {
        let p = AnimParams {
            limb_swing: 0.2,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        assert_eq!(part_rotation("body_back", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(
            part_rotation("body_front", [0.1, 0.2, 0.3], &p),
            [0.1, 0.2, 0.3]
        );
        let mut m = build();
        animate(&mut m, &p);
        assert_eq!(m.get("body_back").unwrap().rotation, [0.0; 3]);
        assert_eq!(m.get("right_fin").unwrap().rotation, [0.0, 0.0, -45.0]);
    }

    /// `setupAnim` étendu : queue selon âge et eau.
    #[test]
    fn animation_saumon_age_eau() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let water = EntityAnimationState {
            age_in_ticks: 3.0,
            in_water: true,
            ..EntityAnimationState::default()
        };
        let back = part_pose_ext("body_back", [0.0; 3], &p, &water);
        assert!((back.rotation[1] + 0.25 * (3.0f32 * 0.6).sin()).abs() < 1e-5);
        let air = EntityAnimationState {
            in_water: false,
            ..water
        };
        let back = part_pose_ext("body_back", [0.0; 3], &p, &air);
        assert!((back.rotation[1] + 1.3 * 0.25 * (1.7 * 0.6 * 3.0f32).sin()).abs() < 1e-5);
        assert_eq!(part_pose_ext("body_front", [0.0; 3], &p, &water).rotation, [0.0; 3]);
    }
}
