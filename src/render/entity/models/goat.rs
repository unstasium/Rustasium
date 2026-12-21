// render/entity/models/goat.rs - Famille `GoatModel` (Java 1.20.1).
//
// MCP: `GoatModel.createBodyLayer()` (`LayerDefinitions.GOAT`, 64x64) :
//   head   pivot (1, 14, 0) :
//     texOffs(2, 61) box(-6, -11, -10, 3, 2, 1)        ("right ear")
//     texOffs(2, 61).mirror() box(2, -11, -10, 3, 2, 1) ("left ear")
//     texOffs(23, 52) box(-0.5, -3, -14, 0, 7, 5)       ("goatee", barbiche)
//     left_horn  texOffs(12, 55) box(-0.01, -16, -10, 2, 7, 2)  pivot (0, 0, 0)
//     right_horn texOffs(12, 55) box(-2.99, -16, -10, 2, 7, 2)  pivot (0, 0, 0)
//     nose       texOffs(34, 46) box(-3, -4, -8, 5, 7, 10)
//                pivot (0, -8, -8) rot x=0.9599 rad
//   body   pivot (0, 24, 0) :
//     texOffs(1, 1)  box(-4, -17, -7, 9, 11, 16)
//     texOffs(0, 28) box(-5, -18, -8, 11, 14, 11)
//   pattes :
//     left_hind_leg  texOffs(36, 29) box(0, 4, 0, 3, 6, 3)  (1, 14, 4)
//     right_hind_leg texOffs(49, 29) box(0, 4, 0, 3, 6, 3)  (-3, 14, 4)
//     left_front_leg texOffs(49, 2)  box(0, 0, 0, 3, 10, 3) (1, 14, -6)
//     right_front_leg texOffs(35, 2) box(0, 0, 0, 3, 10, 3) (-3, 14, -6)
//
// `GoatModel.setupAnim` : visibilité des cornes (`hasLeftHorn`/`hasRightHorn`,
// portée par `part_pose_ext` via `PartPose.visible`) et
// `head.xRot = getRammingXHeadRot()` si non nul (charge : `lowerHeadTick`,
// portée par `EntityAnimationState::goat_lower_head_ticks`) ; le reste est
// `QuadrupedModel.setupAnim` (tête + pattes opposées à 1.4).
// Le chemin historique `part_rotation` reste sans état (cornes visibles, pas
// de charge).
use super::{clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `GoatModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let hind_leg = |tex_offs: [u32; 2], origin: [f32; 3]| {
        ModelPart::new(origin).add_box(tex_offs, [0.0, 4.0, 0.0], [3.0, 6.0, 3.0])
    };
    let front_leg = |tex_offs: [u32; 2], origin: [f32; 3]| {
        ModelPart::new(origin).add_box(tex_offs, [0.0, 0.0, 0.0], [3.0, 10.0, 3.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([1.0, 14.0, 0.0])
                .add_box([2, 61], [-6.0, -11.0, -10.0], [3.0, 2.0, 1.0])
                .add_box_mirrored([2, 61], [2.0, -11.0, -10.0], [3.0, 2.0, 1.0])
                .add_box([23, 52], [-0.5, -3.0, -14.0], [0.0, 7.0, 5.0])
                .child(
                    "left_horn",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [12, 55],
                        [-0.01, -16.0, -10.0],
                        [2.0, 7.0, 2.0],
                    ),
                )
                .child(
                    "right_horn",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [12, 55],
                        [-2.99, -16.0, -10.0],
                        [2.0, 7.0, 2.0],
                    ),
                )
                .child(
                    "nose",
                    ModelPart::new([0.0, -8.0, -8.0])
                        .rotated([0.9599_f32.to_degrees(), 0.0, 0.0])
                        .add_box([34, 46], [-3.0, -4.0, -8.0], [5.0, 7.0, 10.0]),
                ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 24.0, 0.0])
                .add_box([1, 1], [-4.0, -17.0, -7.0], [9.0, 11.0, 16.0])
                .add_box([0, 28], [-5.0, -18.0, -8.0], [11.0, 14.0, 11.0]),
        )
        .child("left_hind_leg", hind_leg([36, 29], [1.0, 14.0, 4.0]))
        .child("right_hind_leg", hind_leg([49, 29], [-3.0, 14.0, 4.0]))
        .child("left_front_leg", front_leg([49, 2], [1.0, 14.0, -6.0]))
        .child("right_front_leg", front_leg([35, 2], [-3.0, 14.0, -6.0]))
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`QuadrupedModel.setupAnim` hérité), à partir de la
/// rotation initiale du modèle (`base`, en degrés). Cornes (visibilité) et
/// charge (`getRammingXHeadRot`) sont portées par [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `QuadrupedModel.setupAnim` : `head.xRot`/`head.yRot`.
        "head" => [pitch, yaw, 0.0],
        // `QuadrupedModel.setupAnim` : pattes opposées à `1.4F * amount`.
        "right_hind_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "left_hind_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "right_front_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "left_front_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        // Cornes, nez (rot 0.9599 rad) et corps gardent la pose du mesh.
        _ => base,
    }
}

/// `Goat.getRammingXHeadRot()` : `lowerHeadTick / 20 × 30°` en radians.
pub fn ramming_head_x_rot(lower_head_ticks: f32) -> f32 {
    lower_head_ticks / 20.0 * 30.0 * (PI / 180.0)
}

/// `GoatModel.setupAnim` complet (visibilité des cornes + charge).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    match name {
        "left_horn" => pose.visible = state.has_left_horn,
        "right_horn" => pose.visible = state.has_right_horn,
        "head" => {
            // `float f = p_170587_.getRammingXHeadRot(); if (f != 0.0F) head.xRot = f;`
            let f = ramming_head_x_rot(state.goat_lower_head_ticks);
            if f != 0.0 {
                pose.rotation[0] = f;
            }
        }
        _ => {}
    }
    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    super::apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 cubes : tête 3 (2 oreilles + barbiche), 2 cornes, nez 1, corps 2,
    /// 4 pattes — comptes de `createBodyLayer`.
    #[test]
    fn boites_chevre_vanilla() {
        let m = build();
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 3);
        assert_eq!(head.cubes[0].tex_offs, [2, 61]);
        assert_eq!(head.cubes[0].min, [-6.0, -11.0, -10.0]);
        assert!(!head.cubes[0].mirror);
        assert!(head.cubes[1].mirror); // "left ear" mirroitée
        assert_eq!(head.cubes[1].min, [2.0, -11.0, -10.0]);
        assert_eq!(head.cubes[2].tex_offs, [23, 52]);
        assert_eq!(head.cubes[2].min, [-0.5, -3.0, -14.0]);
        assert_eq!(head.cubes[2].max, [-0.5, 4.0, -9.0]); // barbiche plate (0 de large)
        let left_horn = head.get("left_horn").unwrap();
        assert_eq!(left_horn.cubes[0].tex_offs, [12, 55]);
        assert_eq!(left_horn.cubes[0].min, [-0.01, -16.0, -10.0]);
        let right_horn = head.get("right_horn").unwrap();
        assert_eq!(right_horn.cubes[0].min, [-2.99, -16.0, -10.0]);
        let nose = head.get("nose").unwrap();
        assert_eq!(nose.cubes[0].tex_offs, [34, 46]);
        assert_eq!(nose.cubes[0].min, [-3.0, -4.0, -8.0]);
        assert_eq!(nose.cubes[0].max, [2.0, 3.0, 2.0]);
        assert_eq!(m.get("body").unwrap().cubes.len(), 2);
        assert_eq!(m.get("body").unwrap().cubes[0].tex_offs, [1, 1]);
        assert_eq!(m.get("body").unwrap().cubes[1].tex_offs, [0, 28]);
        let head_cubes =
            head.cubes.len() + left_horn.cubes.len() + right_horn.cubes.len() + nose.cubes.len();
        let legs_cubes: usize = [
            "left_hind_leg",
            "right_hind_leg",
            "left_front_leg",
            "right_front_leg",
        ]
        .iter()
        .map(|name| m.get(name).unwrap().cubes.len())
        .sum();
        let body_cubes = m.get("body").unwrap().cubes.len();
        assert_eq!(head_cubes + body_cubes + legs_cubes, 12);
    }

    /// Pivots et rotations exacts (`PartPose`).
    #[test]
    fn pivots_chevre_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().origin, [1.0, 14.0, 0.0]);
        let head = m.get("head").unwrap();
        assert_eq!(head.get("left_horn").unwrap().origin, [0.0, 0.0, 0.0]);
        assert_eq!(head.get("right_horn").unwrap().origin, [0.0, 0.0, 0.0]);
        let nose = head.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, -8.0, -8.0]);
        // `0.9599F` rad ≈ 54.998°.
        assert!((nose.rotation[0] - 54.99822).abs() < 1e-4);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 24.0, 0.0]);
        assert_eq!(m.get("body").unwrap().rotation, [0.0; 3]);
        for (name, origin, tex_offs, max) in [
            (
                "left_hind_leg",
                [1.0, 14.0, 4.0],
                [36, 29],
                [3.0, 10.0, 3.0],
            ),
            (
                "right_hind_leg",
                [-3.0, 14.0, 4.0],
                [49, 29],
                [3.0, 10.0, 3.0],
            ),
            (
                "left_front_leg",
                [1.0, 14.0, -6.0],
                [49, 2],
                [3.0, 10.0, 3.0],
            ),
            (
                "right_front_leg",
                [-3.0, 14.0, -6.0],
                [35, 2],
                [3.0, 10.0, 3.0],
            ),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
            assert_eq!(m.get(name).unwrap().cubes[0].tex_offs, tex_offs);
            assert_eq!(m.get(name).unwrap().cubes[0].max, max);
        }
    }

    /// Animation : `QuadrupedModel` — pattes dans ±1.4·amount, lacet direct.
    #[test]
    fn animation_chevre_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: -120.0,
            head_pitch: -15.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() + 15.0).abs() < 1e-4);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-4);
        assert!((part_rotation("right_hind_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_front_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert_eq!(part_rotation("left_hind_leg", [0.0; 3], &idle)[0], 0.0);
        // Cornes et nez gardent la pose du mesh (visibilité/charge dans
        // `part_pose_ext`).
        assert_eq!(part_rotation("left_horn", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(
            part_rotation("nose", [54.99822, 0.0, 0.0], &p),
            [54.99822, 0.0, 0.0]
        );
    }

    /// `GoatModel.setupAnim` étendu : cornes masquées selon `has*Horn`, tête
    /// forcée à `getRammingXHeadRot()` pendant la charge.
    #[test]
    fn animation_chevre_etendue() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 20.0,
            head_pitch: -15.0,
        };
        let mut s = EntityAnimationState {
            has_left_horn: false,
            has_right_horn: true,
            goat_lower_head_ticks: 10.0,
            ..EntityAnimationState::default()
        };
        assert!(!part_pose_ext("left_horn", [0.0; 3], &p, &s).visible);
        assert!(part_pose_ext("right_horn", [0.0; 3], &p, &s).visible);
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        // 10 / 20 × 30° = 15°.
        assert!((head.rotation[0].to_degrees() - 15.0).abs() < 1e-4);
        assert!((head.rotation[1] - 20.0f32.to_radians()).abs() < 1e-5);
        // Sans charge : tangage de tête normal.
        s.goat_lower_head_ticks = 0.0;
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0].to_degrees() + 15.0).abs() < 1e-4);
        // 20 ticks → 30°.
        assert!((ramming_head_x_rot(20.0).to_degrees() - 30.0).abs() < 1e-4);
    }
}
