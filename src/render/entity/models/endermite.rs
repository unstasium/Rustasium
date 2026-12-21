// render/entity/models/endermite.rs - Famille `EndermiteModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.EndermiteModel` — kind `ModelKind::Endermite`.
// (Distinct de `SilverfishModel` : 4 segments, pas de couches dorsales.)
//
//   `createBodyLayer()` (LayerDefinition.create(mesh, 64, 32)) : 4 segments
//   (`BODY_SIZES` × `BODY_TEXS`) :
//     segment i : texOffs(BODY_TEXS[i]) box(-sx/2, 0, -sz/2, sx, sy, sz),
//                 pivot (0, 24 - sy, z) ; z avance de (sz_i + sz_{i+1}) / 2 ;
//       tailles : (4,3,2) (6,4,5) (3,3,1) (1,2,1)
//       texOffs : (0,0) (0,5) (0,14) (0,18)
//     pivots z : -3.5, 0.0, 3.0, 4.0.
//
//   `setupAnim` : ondulation par segment
//     yRot = cos(age * 0.9 + i * 0.15π) * π * 0.01 * (1 + |i − 2|)
//     x    = sin(age * 0.9 + i * 0.15π) * π * 0.1 * |i − 2|   (position)
//
// Portés par [`part_pose_ext`] via `EntityAnimationState::age_in_ticks` :
//   - lacets `segment_yaw(i, age)` (aussi pour le chemin historique
//     `part_rotation`, horloge = phase de marche) ;
//   - décalages de pivot `bodyParts[i].x = sin(age·0.9 + i·0.15π)·π·0.1·|i−2|`
//     (`PartPose.offset[0]`).
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `EndermiteModel.BODY_SIZES` (largeur, hauteur, profondeur par segment).
const BODY_SIZES: [[f32; 3]; 4] = [
    [4.0, 3.0, 2.0],
    [6.0, 4.0, 5.0],
    [3.0, 3.0, 1.0],
    [1.0, 2.0, 1.0],
];

/// `EndermiteModel.BODY_TEXS` (`texOffs` par segment).
const BODY_TEXS: [[u32; 2]; 4] = [[0, 0], [0, 5], [0, 14], [0, 18]];

/// `EndermiteModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let mut root = ModelPart::new([0.0, 0.0, 0.0]);
    let mut z = -3.5f32;
    for (i, size) in BODY_SIZES.iter().enumerate() {
        let [sx, sy, sz] = *size;
        root = root.child(
            &format!("segment{i}"),
            ModelPart::new([0.0, 24.0 - sy, z]).add_box(
                BODY_TEXS[i],
                [-sx * 0.5, 0.0, -sz * 0.5],
                [sx, sy, sz],
            ),
        );
        if i < 3 {
            z += (BODY_SIZES[i][2] + BODY_SIZES[i + 1][2]) * 0.5;
        }
    }
    root
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Lacet d'ondulation du segment `i` (`setupAnim`).
fn segment_yaw(i: usize, age: f32) -> f32 {
    let a = age * 0.9 + i as f32 * 0.15 * PI;
    a.cos() * PI * 0.01 * (1.0 + (i as f32 - 2.0).abs())
}

/// Rotation d'une partie (`EndermiteModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `ageInTicks` non exposé : la phase de marche 0..1 (2π) sert d'horloge.
    let age = p.limb_swing * TAU;
    let i = name
        .strip_prefix("segment")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|&i| i < 4);
    match i {
        Some(i) => [base[0], segment_yaw(i, age), base[2]],
        None => base,
    }
}

/// Décalage `x` du pivot du segment `i` (`setupAnim`).
fn segment_x(i: usize, age: f32) -> f32 {
    let a = age * 0.9 + i as f32 * 0.15 * PI;
    a.sin() * PI * 0.1 * (i as f32 - 2.0).abs()
}

/// `EndermiteModel.setupAnim` complet (lacet + translation x).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if let Some(i) = name
        .strip_prefix("segment")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|&i| i < 4)
    {
        let age = state.age_in_ticks;
        pose.rotation[1] = segment_yaw(i, age);
        pose.offset[0] = segment_x(i, age);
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

    /// Boîtes et pivots exacts de `createBodyLayer` : 4 segments aux pivots
    /// z = -3.5, 0.0, 3.0, 4.0.
    #[test]
    fn boites_endermite_vanilla() {
        let m = build();
        let cubes: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum();
        assert_eq!(cubes, 4);
        let attendu = [
            (0, [0.0, 21.0, -3.5]),
            (1, [0.0, 20.0, 0.0]),
            (2, [0.0, 21.0, 3.0]),
            (3, [0.0, 22.0, 4.0]),
        ];
        for (i, origin) in attendu {
            let seg = m.get(&format!("segment{i}")).unwrap();
            assert_eq!(seg.origin, origin, "segment{i}");
            assert_eq!(seg.cubes.len(), 1);
            assert_eq!(seg.cubes[0].tex_offs, BODY_TEXS[i]);
            assert_eq!(seg.cubes[0].size(), BODY_SIZES[i]);
            assert_eq!(seg.cubes[0].min[0], BODY_SIZES[i][0] * -0.5);
            assert_eq!(seg.cubes[0].min[2], BODY_SIZES[i][2] * -0.5);
        }
        // Segment 1 (le plus large) : boîte 6x4x5 à z = 0.
        let seg1 = &m.get("segment1").unwrap().cubes[0];
        assert_eq!(seg1.min, [-3.0, 0.0, -2.5]);
        assert_eq!(seg1.max, [3.0, 4.0, 2.5]);
        assert_eq!(tex_size(), [64, 32]);
    }

    /// Bornes d'animation : |yRot| ≤ π * 0.01 * 3 (segments 0/4), formule
    /// exacte de Java sur un cycle complet.
    #[test]
    fn bornes_animation_endermite() {
        for i in 0..=20 {
            let p = AnimParams {
                limb_swing: i as f32 / 20.0,
                limb_swing_amount: 1.0,
                head_yaw: 0.0,
                head_pitch: 0.0,
            };
            for seg in 0..4 {
                let r = part_rotation(&format!("segment{seg}"), [0.0; 3], &p);
                let bound = PI * 0.01 * (1.0 + (seg as f32 - 2.0).abs());
                assert!(r[1].abs() <= bound + 1e-5, "segment{seg} : {}", r[1]);
                // x/z (dont la translation x de Java) jamais modifiés.
                assert_eq!(r[0], 0.0);
                assert_eq!(r[2], 0.0);
            }
        }
        // Phase nulle : lacet = formule Java `age = 0`.
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        assert_eq!(
            part_rotation("segment3", [0.1, 0.2, 0.3], &idle),
            [0.1, segment_yaw(3, 0.0), 0.3]
        );
        assert_eq!(
            part_rotation("inconnu", [0.1, 0.2, 0.3], &idle),
            [0.1, 0.2, 0.3]
        );
    }

    /// `setupAnim` étendu : ondulation par âge avec translation x.
    #[test]
    fn animation_endermite_age_et_x() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 3.0,
            ..EntityAnimationState::default()
        };
        for i in 0..4 {
            let pose = part_pose_ext(&format!("segment{i}"), [0.0; 3], &p, &s);
            let a = 3.0f32 * 0.9 + i as f32 * 0.15 * PI;
            assert!(
                (pose.rotation[1] - a.cos() * PI * 0.01 * (1.0 + (i as f32 - 2.0).abs()))
                    .abs()
                    < 1e-5
            );
            assert!(
                (pose.offset[0] - a.sin() * PI * 0.1 * (i as f32 - 2.0).abs()).abs() < 1e-5
            );
        }
        // Segment central (i = 2) : |i − 2| = 0 → x nul, lacet doublé.
        let mid = part_pose_ext("segment2", [0.0; 3], &p, &s);
        assert_eq!(mid.offset[0], 0.0);
        // Partie inconnue inchangée.
        assert_eq!(part_pose_ext("inconnu", [0.1, 0.2, 0.3], &p, &s).rotation, [0.1, 0.2, 0.3]);
    }
}
