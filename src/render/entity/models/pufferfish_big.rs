// render/entity/models/pufferfish_big.rs - Famille `PufferfishBigModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.PufferfishBigModel.createBodyLayer`
// (`LayerDefinitions.PUFFERFISH_BIG`, texture 32x32) — kinds `ModelKind::Pufferfish`.
//
//   body(0,22,0) texOffs(0,0) box(-4,-8,-4, 8,8,8)
//   right_blue_fin(-4,15,-2) texOffs(24,0) box(-2,0,-1, 2,1,2)
//   left_blue_fin(4,15,-2)   texOffs(24,3) box( 0,0,-1, 2,1,2)
//   top_front_fin(0,14,-4)   texOffs(15,17) box(-4,-1,0, 8,1,0) rot x= π/4
//   top_middle_fin(0,14,0)   texOffs(14,16) box(-4,-1,0, 8,1,1)
//   top_back_fin(0,14,4)     texOffs(23,18) box(-4,-1,0, 8,1,0) rot x=-π/4
//   right_front_fin(-4,22,-4) texOffs(5,17) box(-1,-8,0, 1,8,0) rot y=-π/4
//   left_front_fin(4,22,-4)   texOffs(1,17) box( 0,-8,0, 1,8,0) rot y= π/4
//   bottom_front_fin(0,22,-4) texOffs(15,20) box(-4,0,0, 8,1,0) rot x=-π/4
//   bottom_middle_fin(0,22,0) texOffs(15,20) box(-4,0,0, 8,1,0)
//   bottom_back_fin(0,22,4)   texOffs(15,20) box(-4,0,0, 8,1,0) rot x= π/4
//   right_back_fin(-4,22,4)   texOffs(9,17) box(-1,-8,0, 1,8,0) rot y= π/4
//   left_back_fin(4,22,4)     texOffs(9,17) box( 0,-8,0, 1,8,0) rot y=-π/4
//
// `PufferfishBigModel.setupAnim` (l.50-53) : nageoires bleues
// `zRot = ∓0.2F ± 0.4F * Mth.sin(ageInTicks * 0.2F)` — porté par
// [`part_pose_ext`] via `EntityAnimationState::age_in_ticks` ; le chemin
// historique `part_rotation` garde la composante constante (`sin = 0`).
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `PufferfishBigModel.createBodyLayer` : 13 boîtes (corps + 12 nageoires).
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 22.0, 0.0]).add_box([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]),
        )
        .child(
            "right_blue_fin",
            ModelPart::new([-4.0, 15.0, -2.0]).add_box([24, 0], [-2.0, 0.0, -1.0], [2.0, 1.0, 2.0]),
        )
        .child(
            "left_blue_fin",
            ModelPart::new([4.0, 15.0, -2.0]).add_box([24, 3], [0.0, 0.0, -1.0], [2.0, 1.0, 2.0]),
        )
        .child(
            "top_front_fin",
            ModelPart::new([0.0, 14.0, -4.0])
                .rotated([45.0, 0.0, 0.0])
                .add_box([15, 17], [-4.0, -1.0, 0.0], [8.0, 1.0, 0.0]),
        )
        .child(
            "top_middle_fin",
            ModelPart::new([0.0, 14.0, 0.0]).add_box([14, 16], [-4.0, -1.0, 0.0], [8.0, 1.0, 1.0]),
        )
        .child(
            "top_back_fin",
            ModelPart::new([0.0, 14.0, 4.0])
                .rotated([-45.0, 0.0, 0.0])
                .add_box([23, 18], [-4.0, -1.0, 0.0], [8.0, 1.0, 0.0]),
        )
        .child(
            "right_front_fin",
            ModelPart::new([-4.0, 22.0, -4.0])
                .rotated([0.0, -45.0, 0.0])
                .add_box([5, 17], [-1.0, -8.0, 0.0], [1.0, 8.0, 0.0]),
        )
        .child(
            "left_front_fin",
            ModelPart::new([4.0, 22.0, -4.0])
                .rotated([0.0, 45.0, 0.0])
                .add_box([1, 17], [0.0, -8.0, 0.0], [1.0, 8.0, 0.0]),
        )
        .child(
            "bottom_front_fin",
            ModelPart::new([0.0, 22.0, -4.0])
                .rotated([-45.0, 0.0, 0.0])
                .add_box([15, 20], [-4.0, 0.0, 0.0], [8.0, 1.0, 0.0]),
        )
        .child(
            "bottom_middle_fin",
            ModelPart::new([0.0, 22.0, 0.0]).add_box([15, 20], [-4.0, 0.0, 0.0], [8.0, 1.0, 0.0]),
        )
        .child(
            "bottom_back_fin",
            ModelPart::new([0.0, 22.0, 4.0])
                .rotated([45.0, 0.0, 0.0])
                .add_box([15, 20], [-4.0, 0.0, 0.0], [8.0, 1.0, 0.0]),
        )
        .child(
            "right_back_fin",
            ModelPart::new([-4.0, 22.0, 4.0])
                .rotated([0.0, 45.0, 0.0])
                .add_box([9, 17], [-1.0, -8.0, 0.0], [1.0, 8.0, 0.0]),
        )
        .child(
            "left_back_fin",
            ModelPart::new([4.0, 22.0, 4.0])
                .rotated([0.0, -45.0, 0.0])
                .add_box([9, 17], [0.0, -8.0, 0.0], [1.0, 8.0, 0.0]),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}

/// Rotation d'une partie (`PufferfishBigModel.setupAnim`), à partir de la
/// rotation initiale du modèle (`base`).
///
/// `right_blue_fin.zRot = -0.2 + 0.4 * sin(ageInTicks * 0.2)` et
/// `left_blue_fin.zRot = 0.2 - 0.4 * sin(ageInTicks * 0.2)` : le chemin
/// historique fixe `sin = 0` (l'âge est porté par [`part_pose_ext`]). Bornes
/// Vanilla : droite ∈ [-0.6, 0.2], gauche ∈ [-0.2, 0.6].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = p;
    match name {
        "right_blue_fin" => [base[0], base[1], -0.2],
        "left_blue_fin" => [base[0], base[1], 0.2],
        _ => base,
    }
}

/// `PufferfishBigModel.setupAnim` avec l'âge.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let sin = (state.age_in_ticks * 0.2).sin();
    let mut pose = PartPose::rotation_only(base);
    match name {
        "right_blue_fin" => pose.rotation[2] = -0.2 + 0.4 * sin,
        "left_blue_fin" => pose.rotation[2] = 0.2 - 0.4 * sin,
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

    /// 13 boîtes, rotations `PartPose` des 12 nageoires et texOffs exacts.
    #[test]
    fn boites_poisson_globe_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 13, "corps + 12 nageoires");
        assert_eq!(
            m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>(),
            13
        );

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 22.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        assert_eq!(body.cubes[0].min, [-4.0, -8.0, -4.0]);
        assert_eq!(body.cubes[0].max, [4.0, 0.0, 4.0]);

        assert_eq!(m.get("right_blue_fin").unwrap().origin, [-4.0, 15.0, -2.0]);
        assert_eq!(m.get("right_blue_fin").unwrap().cubes[0].tex_offs, [24, 0]);
        assert_eq!(m.get("left_blue_fin").unwrap().origin, [4.0, 15.0, -2.0]);
        assert_eq!(m.get("left_blue_fin").unwrap().cubes[0].tex_offs, [24, 3]);

        let top_front = m.get("top_front_fin").unwrap();
        assert_eq!(top_front.origin, [0.0, 14.0, -4.0]);
        assert_eq!(top_front.rotation, [45.0, 0.0, 0.0]);
        assert_eq!(top_front.cubes[0].tex_offs, [15, 17]);
        assert_eq!(top_front.cubes[0].size(), [8.0, 1.0, 0.0]);
        assert_eq!(m.get("top_middle_fin").unwrap().cubes[0].tex_offs, [14, 16]);
        let top_back = m.get("top_back_fin").unwrap();
        assert_eq!(top_back.rotation, [-45.0, 0.0, 0.0]);
        assert_eq!(top_back.cubes[0].tex_offs, [23, 18]);

        let right_front = m.get("right_front_fin").unwrap();
        assert_eq!(right_front.origin, [-4.0, 22.0, -4.0]);
        assert_eq!(right_front.rotation, [0.0, -45.0, 0.0]);
        assert_eq!(right_front.cubes[0].tex_offs, [5, 17]);
        let left_front = m.get("left_front_fin").unwrap();
        assert_eq!(left_front.rotation, [0.0, 45.0, 0.0]);
        assert_eq!(left_front.cubes[0].tex_offs, [1, 17]);

        let bottom_front = m.get("bottom_front_fin").unwrap();
        assert_eq!(bottom_front.origin, [0.0, 22.0, -4.0]);
        assert_eq!(bottom_front.rotation, [-45.0, 0.0, 0.0]);
        assert_eq!(
            m.get("bottom_middle_fin").unwrap().cubes[0].tex_offs,
            [15, 20]
        );
        assert_eq!(m.get("bottom_back_fin").unwrap().rotation, [45.0, 0.0, 0.0]);

        let right_back = m.get("right_back_fin").unwrap();
        assert_eq!(right_back.origin, [-4.0, 22.0, 4.0]);
        assert_eq!(right_back.rotation, [0.0, 45.0, 0.0]);
        assert_eq!(right_back.cubes[0].tex_offs, [9, 17]);
        let left_back = m.get("left_back_fin").unwrap();
        assert_eq!(left_back.rotation, [0.0, -45.0, 0.0]);
        assert_eq!(left_back.cubes[0].tex_offs, [9, 17]);
    }

    /// `LayerDefinition.create(mesh, 32, 32)`.
    #[test]
    fn texture_32x32() {
        assert_eq!(tex_size(), [32, 32]);
    }

    /// Nageoires bleues : composante constante (`sin = 0`), bornes Vanilla.
    #[test]
    fn animation_nageoires_bleues() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.5,
            head_yaw: 10.0,
            head_pitch: -5.0,
        };
        let right = part_rotation("right_blue_fin", [0.0; 3], &p)[2];
        let left = part_rotation("left_blue_fin", [0.0; 3], &p)[2];
        assert!((right + 0.2).abs() < 1e-6);
        assert!((left - 0.2).abs() < 1e-6);
        // Bornes Vanilla de l'oscillation complète.
        assert!(right >= -0.6 && right <= 0.2);
        assert!(left >= -0.2 && left <= 0.6);
        // Les autres nageoires gardent leur rotation `PartPose`.
        assert_eq!(
            part_rotation("top_front_fin", [0.0, 0.0, 0.5], &p),
            [0.0, 0.0, 0.5]
        );
        let mut m = build();
        animate(&mut m, &p);
        assert!((m.get("left_blue_fin").unwrap().rotation[2] - 0.2f32.to_degrees()).abs() < 1e-6);
        assert_eq!(m.get("top_back_fin").unwrap().rotation, [-45.0, 0.0, 0.0]);
    }

    /// `setupAnim` étendu : `sin(age × 0.2)`.
    #[test]
    fn animation_poisson_globe_age() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let sin = (2.0f32 * 0.2).sin();
        let right = part_pose_ext("right_blue_fin", [0.0; 3], &p, &s);
        let left = part_pose_ext("left_blue_fin", [0.0; 3], &p, &s);
        assert!((right.rotation[2] - (-0.2 + 0.4 * sin)).abs() < 1e-5);
        assert!((left.rotation[2] - (0.2 - 0.4 * sin)).abs() < 1e-5);
        assert_eq!(part_pose_ext("body", [0.0; 3], &p, &s).rotation, [0.0; 3]);
        // Âge 0 : composante constante (`sin = 0`), comme le chemin historique.
        let zero = part_pose_ext("right_blue_fin", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((zero.rotation[2] + 0.2).abs() < 1e-6);
    }
}

/// `setupAnim` selon l'état de gonflement (`EntityAnimationState::puffer_puff_state`) :
/// l'état 0 (petit) anime `right_fin`/`left_fin` (même formule que les
/// `*_blue_fin` des modèles mid/big), les états 1 et 2 partagent les noms
/// `right_blue_fin`/`left_blue_fin` du modèle big.
pub fn part_pose_ext_state(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    if state.puffer_puff_state <= 0 {
        let swing = 0.4 * (state.age_in_ticks * 0.2).sin();
        let rot = match name {
            "right_fin" => [base[0], base[1], -0.2 + swing],
            "left_fin" => [base[0], base[1], 0.2 - swing],
            _ => base,
        };
        return PartPose::rotation_only(rot);
    }
    part_pose_ext(name, base, p, state)
}
