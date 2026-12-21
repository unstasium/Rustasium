// render/entity/models/tropical_fish_a.rs - Famille `TropicalFishModelA` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.TropicalFishModelA.createBodyLayer`
// (`LayerDefinitions.TROPICAL_FISH_SMALL`, `CubeDeformation.NONE` — le modèle
// principal de `TropicalFishRenderer`, texture `tropical_a.png` 32x32) —
// kinds `ModelKind::TropicalFish`.
//
//   body(0,22,0)      texOffs(0, 0)  box(-1,-1.5,-3, 2,3,6)
//   tail(0,22,3)      texOffs(22, -6) box( 0,-1.5, 0, 0,3,6)
//   right_fin(-1,22.5,0) texOffs(2, 16) box(-2,-1,0, 2,2,0) rot y= π/4
//   left_fin(1,22.5,0)   texOffs(2, 12) box( 0,-1,0, 2,2,0) rot y=-π/4
//   top_fin(0,20.5,-3)   texOffs(10, -5) box( 0,-3,0, 0,3,6)
//
// `TropicalFishModelA.setupAnim` (l.41-48) : `tail.yRot = -f * 0.45F *
// Mth.sin(0.6F * ageInTicks)` avec `f = isInWater() ? 1.0F : 1.5F` — porté par
// [`part_pose_ext`] via `EntityAnimationState::{age_in_ticks, in_water}` ;
// `part_rotation` sans âge conserve `base`.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `TropicalFishModelA.createBodyLayer(NONE)` : 5 boîtes.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 22.0, 0.0]).add_box([0, 0], [-1.0, -1.5, -3.0], [2.0, 3.0, 6.0]),
        )
        .child(
            "tail",
            ModelPart::new([0.0, 22.0, 3.0]).add_box([22, 0], [0.0, -1.5, 0.0], [0.0, 3.0, 6.0]),
        )
        .child(
            "right_fin",
            ModelPart::new([-1.0, 22.5, 0.0])
                .rotated([0.0, 45.0, 0.0]) // π/4
                .add_box([2, 16], [-2.0, -1.0, 0.0], [2.0, 2.0, 0.0]),
        )
        .child(
            "left_fin",
            ModelPart::new([1.0, 22.5, 0.0])
                .rotated([0.0, -45.0, 0.0]) // -π/4
                .add_box([2, 12], [0.0, -1.0, 0.0], [2.0, 2.0, 0.0]),
        )
        .child(
            "top_fin",
            ModelPart::new([0.0, 20.5, -3.0]).add_box([10, 0], [0.0, -3.0, 0.0], [0.0, 3.0, 6.0]),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}

/// Rotation d'une partie (`TropicalFishModelA.setupAnim`), à partir de la
/// rotation initiale du modèle (`base`).
///
/// La seule animation Vanilla est `tail.yRot = -f * 0.45 * sin(0.6 *
/// ageInTicks)` (`f = isInWater() ? 1.0 : 1.5`, bornes ±0.675 rad) : `AnimParams`
/// n'a ni âge ni état d'eau → aucune composante portable, `base` est conservé.
///
/// Note UV : `tail` (`texOffs(22, -6)`) et `top_fin` (`texOffs(10, -5)`) ont
/// une composante négative non représentable par `Cube.tex_offs: [u32; 2]`
/// (cf. `model.rs`) ; les valeurs stockées sont `[22, 0]`/`[10, 0]` (à corriger
/// si `tex_offs` devient signé).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `TropicalFishModelA.setupAnim` avec âge et état d'eau.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if name == "tail" {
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

    /// 5 boîtes, pivots/rotations des nageoires et texOffs exacts.
    #[test]
    fn boites_poisson_tropical_a_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 5);
        assert_eq!(
            m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>(),
            5
        );

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 22.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        assert_eq!(body.cubes[0].min, [-1.0, -1.5, -3.0]);
        assert_eq!(body.cubes[0].max, [1.0, 1.5, 3.0]);

        let tail = m.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, 22.0, 3.0]);
        assert_eq!(tail.cubes[0].size(), [0.0, 3.0, 6.0]);
        // Vanilla `texOffs(22, -6)` : composante négative stockée à 0 (u32).
        assert_eq!(tail.cubes[0].tex_offs, [22, 0]);

        let right = m.get("right_fin").unwrap();
        assert_eq!(right.origin, [-1.0, 22.5, 0.0]);
        assert_eq!(right.rotation, [0.0, 45.0, 0.0], "π/4");
        assert_eq!(right.cubes[0].tex_offs, [2, 16]);
        assert_eq!(right.cubes[0].size(), [2.0, 2.0, 0.0]);
        let left = m.get("left_fin").unwrap();
        assert_eq!(left.origin, [1.0, 22.5, 0.0]);
        assert_eq!(left.rotation, [0.0, -45.0, 0.0], "-π/4");
        assert_eq!(left.cubes[0].tex_offs, [2, 12]);

        let top = m.get("top_fin").unwrap();
        assert_eq!(top.origin, [0.0, 20.5, -3.0]);
        assert_eq!(top.cubes[0].size(), [0.0, 3.0, 6.0]);
        // Vanilla `texOffs(10, -5)` : composante négative stockée à 0 (u32).
        assert_eq!(top.cubes[0].tex_offs, [10, 0]);
    }

    /// `LayerDefinition.create(mesh, 32, 32)`.
    #[test]
    fn texture_32x32() {
        assert_eq!(tex_size(), [32, 32]);
    }

    /// Chemin historique sans âge/état d'eau : `base` conservé (bornes Vanilla
    /// documentées : `|tail.yRot| ≤ 1.5 * 0.45 = 0.675`).
    #[test]
    fn animation_documentee_sans_age() {
        let p = AnimParams {
            limb_swing: 0.6,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        assert_eq!(part_rotation("tail", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("body", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        let mut m = build();
        animate(&mut m, &p);
        assert_eq!(m.get("tail").unwrap().rotation, [0.0; 3]);
        assert_eq!(m.get("right_fin").unwrap().rotation, [0.0, 45.0, 0.0]);
    }

    /// `setupAnim` étendu : queue selon âge et eau.
    #[test]
    fn animation_poisson_tropical_age_eau() {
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
        let tail = part_pose_ext("tail", [0.0; 3], &p, &water);
        assert!((tail.rotation[1] + 0.45 * (2.0f32 * 0.6).sin()).abs() < 1e-5);
        let air = EntityAnimationState {
            in_water: false,
            ..water
        };
        let tail = part_pose_ext("tail", [0.0; 3], &p, &air);
        assert!((tail.rotation[1] + 1.5 * 0.45 * (2.0f32 * 0.6).sin()).abs() < 1e-5);
        assert_eq!(part_pose_ext("body", [0.0; 3], &p, &water).rotation, [0.0; 3]);
    }
}
