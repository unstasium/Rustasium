// render/entity/models/silverfish.rs - Famille `SilverfishModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SilverfishModel` — kind `ModelKind::Silverfish`.
//
//   `createBodyLayer()` (LayerDefinition.create(mesh, 64, 32)) : 7 segments
//   (`BODY_SIZES` × `BODY_TEXS`) + 3 couches dorsales :
//     segment i : texOffs(BODY_TEXS[i]) box(-sx/2, 0, -sz/2, sx, sy, sz),
//                 pivot (0, 24 - sy, z) ; z avance de (sz_i + sz_{i+1}) / 2 ;
//       tailles : (3,2,2) (4,3,2) (6,4,3) (3,3,3) (2,2,3) (2,1,2) (1,1,2)
//       texOffs : (0,0) (0,4) (0,9) (0,16) (0,22) (11,0) (13,4)
//     layer0 texOffs(20, 0) box(-5, 0, -1.5, 10, 8, 3) pivot (0, 16,  1.0)
//     layer1 texOffs(20,11) box(-3, 0, -1.5,  6, 4, 3) pivot (0, 20,  7.0)
//     layer2 texOffs(20,18) box(-3, 0, -1.5,  6, 5, 2) pivot (0, 19, -1.5)
//
//   `setupAnim` : ondulation par segment
//     yRot = cos(age * 0.9 + i * 0.15π) * π * 0.05 * (1 + |i − 2|)
//     x    = sin(age * 0.9 + i * 0.15π) * π * 0.2 * |i − 2|   (position)
//   les couches recopient le lacet (et x) des segments 2, 4 et 1.
//
// Portés par [`part_pose_ext`] via `EntityAnimationState::age_in_ticks` :
//   - lacets `segment_yaw(i, age)` (segments + couches 2, 4, 1) ;
//   - décalages de pivot `x = sin(age·0.9 + i·0.15π)·π·0.2·|i−2|`
//     (`PartPose.offset[0]`) recopiés sur les couches 1 et 2 ; le chemin
//     historique `part_rotation` garde la phase de marche comme horloge.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `SilverfishModel.BODY_SIZES` (largeur, hauteur, profondeur par segment).
const BODY_SIZES: [[f32; 3]; 7] = [
    [3.0, 2.0, 2.0],
    [4.0, 3.0, 2.0],
    [6.0, 4.0, 3.0],
    [3.0, 3.0, 3.0],
    [2.0, 2.0, 3.0],
    [2.0, 1.0, 2.0],
    [1.0, 1.0, 2.0],
];

/// `SilverfishModel.BODY_TEXS` (`texOffs` par segment).
const BODY_TEXS: [[u32; 2]; 7] = [[0, 0], [0, 4], [0, 9], [0, 16], [0, 22], [11, 0], [13, 4]];

/// `SilverfishModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let mut root = ModelPart::new([0.0, 0.0, 0.0]);
    let mut z = -3.5f32;
    let mut pivots = [0.0f32; 7];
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
        pivots[i] = z;
        if i < 6 {
            z += (BODY_SIZES[i][2] + BODY_SIZES[i + 1][2]) * 0.5;
        }
    }
    let [_, _, sz2] = BODY_SIZES[2];
    let [_, _, sz4] = BODY_SIZES[4];
    let [_, _, sz1] = BODY_SIZES[1];
    root.child(
        "layer0",
        ModelPart::new([0.0, 16.0, pivots[2]]).add_box(
            [20, 0],
            [-5.0, 0.0, sz2 * -0.5],
            [10.0, 8.0, sz2],
        ),
    )
    .child(
        "layer1",
        ModelPart::new([0.0, 20.0, pivots[4]]).add_box(
            [20, 11],
            [-3.0, 0.0, sz4 * -0.5],
            [6.0, 4.0, sz4],
        ),
    )
    .child(
        "layer2",
        ModelPart::new([0.0, 19.0, pivots[1]]).add_box(
            [20, 18],
            [-3.0, 0.0, sz4 * -0.5],
            [6.0, 5.0, sz1],
        ),
    )
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Lacet d'ondulation du segment `i` (`setupAnim`).
fn segment_yaw(i: usize, age: f32) -> f32 {
    let a = age * 0.9 + i as f32 * 0.15 * PI;
    a.cos() * PI * 0.05 * (1.0 + (i as f32 - 2.0).abs())
}

/// Rotation d'une partie (`SilverfishModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `ageInTicks` non exposé : la phase de marche 0..1 (2π) sert d'horloge.
    let age = p.limb_swing * TAU;

    // Couches dorsales : lacet recopié des segments 2, 4 et 1.
    let i = match name {
        "layer0" => Some(2),
        "layer1" => Some(4),
        "layer2" => Some(1),
        _ => name
            .strip_prefix("segment")
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|&i| i < 7),
    };
    match i {
        Some(i) => [base[0], segment_yaw(i, age), base[2]],
        None => base,
    }
}

/// Décalage `x` du pivot du segment `i` (`setupAnim`).
fn segment_x(i: usize, age: f32) -> f32 {
    let a = age * 0.9 + i as f32 * 0.15 * PI;
    a.sin() * PI * 0.2 * (i as f32 - 2.0).abs()
}

/// `SilverfishModel.setupAnim` complet (lacet + translation x, couches).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    let age = state.age_in_ticks;
    let (i, copy_x) = match name {
        "layer0" => (Some(2), false),
        "layer1" => (Some(4), true),
        "layer2" => (Some(1), true),
        _ => (
            name.strip_prefix("segment")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&i| i < 7),
            true,
        ),
    };
    if let Some(i) = i {
        pose.rotation[1] = segment_yaw(i, age);
        if copy_x {
            pose.offset[0] = segment_x(i, age);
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

    /// Boîtes et pivots exacts de `createBodyLayer` : 10 cubes (7 segments + 3
    /// couches), pivots z cumulés des segments.
    #[test]
    fn boites_silverfish_vanilla() {
        let m = build();
        let cubes: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum();
        assert_eq!(cubes, 10);
        // Segments : pivots z = -3.5, -1.5, 1.0, 4.0, 7.0, 9.5, 11.5 et
        // y = 24 - hauteur.
        let attendu = [
            (0, [0.0, 22.0, -3.5]),
            (1, [0.0, 21.0, -1.5]),
            (2, [0.0, 20.0, 1.0]),
            (3, [0.0, 21.0, 4.0]),
            (4, [0.0, 22.0, 7.0]),
            (5, [0.0, 23.0, 9.5]),
            (6, [0.0, 23.0, 11.5]),
        ];
        for (i, origin) in attendu {
            let seg = m.get(&format!("segment{i}")).unwrap();
            assert_eq!(seg.origin, origin, "segment{i}");
            assert_eq!(seg.cubes.len(), 1);
            assert_eq!(seg.cubes[0].tex_offs, BODY_TEXS[i]);
            assert_eq!(seg.cubes[0].size(), BODY_SIZES[i]);
        }
        // Couches : texOffs et pivots exacts (z = pivots des segments 2, 4, 1).
        assert_eq!(m.get("layer0").unwrap().origin, [0.0, 16.0, 1.0]);
        assert_eq!(m.get("layer0").unwrap().cubes[0].tex_offs, [20, 0]);
        assert_eq!(m.get("layer0").unwrap().cubes[0].max, [5.0, 8.0, 1.5]);
        assert_eq!(m.get("layer1").unwrap().origin, [0.0, 20.0, 7.0]);
        assert_eq!(m.get("layer1").unwrap().cubes[0].tex_offs, [20, 11]);
        assert_eq!(m.get("layer2").unwrap().origin, [0.0, 19.0, -1.5]);
        assert_eq!(m.get("layer2").unwrap().cubes[0].tex_offs, [20, 18]);
        assert_eq!(m.get("layer2").unwrap().cubes[0].max, [3.0, 5.0, 0.5]);
        assert_eq!(tex_size(), [64, 32]);
    }

    /// Bornes d'animation : |yRot| ≤ π * 0.05 * 3 (segment 0/4), les couches
    /// recopient le lacet des segments 2, 4 et 1.
    #[test]
    fn bornes_animation_silverfish() {
        for i in 0..=20 {
            let p = AnimParams {
                limb_swing: i as f32 / 20.0,
                limb_swing_amount: 1.0,
                head_yaw: 0.0,
                head_pitch: 0.0,
            };
            for seg in 0..7 {
                let r = part_rotation(&format!("segment{seg}"), [0.0; 3], &p);
                let bound = PI * 0.05 * (1.0 + (seg as f32 - 2.0).abs());
                assert!(r[1].abs() <= bound + 1e-5, "segment{seg} : {}", r[1]);
            }
            for (layer, seg) in [("layer0", 2), ("layer1", 4), ("layer2", 1)] {
                assert_eq!(
                    part_rotation(layer, [0.0; 3], &p)[1],
                    part_rotation(&format!("segment{seg}"), [0.0; 3], &p)[1],
                    "{layer} doit recopier segment{seg}"
                );
            }
        }
        // À la phase nulle, le lacet vaut la formule Java `age = 0` ; la
        // composante x (position) n'est jamais touchée et une partie inconnue
        // est inchangée.
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        assert_eq!(
            part_rotation("segment0", [0.1, 0.2, 0.3], &idle),
            [0.1, segment_yaw(0, 0.0), 0.3]
        );
        assert_eq!(
            part_rotation("inconnu", [0.1, 0.2, 0.3], &idle),
            [0.1, 0.2, 0.3]
        );
    }

    /// `setupAnim` étendu : ondulation par âge avec translations x, couches
    /// recopiant segments 2, 4 et 1.
    #[test]
    fn animation_silverfish_age_et_x() {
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
        for i in 0..7 {
            let pose = part_pose_ext(&format!("segment{i}"), [0.0; 3], &p, &s);
            let a = 2.0f32 * 0.9 + i as f32 * 0.15 * PI;
            assert!(
                (pose.rotation[1] - a.cos() * PI * 0.05 * (1.0 + (i as f32 - 2.0).abs()))
                    .abs()
                    < 1e-5
            );
            assert!(
                (pose.offset[0] - a.sin() * PI * 0.2 * (i as f32 - 2.0).abs()).abs() < 1e-5
            );
        }
        for (layer, seg, copy_x) in [("layer0", 2, false), ("layer1", 4, true), ("layer2", 1, true)] {
            let l = part_pose_ext(layer, [0.0; 3], &p, &s);
            let seg_pose = part_pose_ext(&format!("segment{seg}"), [0.0; 3], &p, &s);
            assert_eq!(l.rotation[1], seg_pose.rotation[1], "{layer}");
            if copy_x {
                assert_eq!(l.offset[0], seg_pose.offset[0], "{layer}");
            } else {
                assert_eq!(l.offset[0], 0.0, "{layer}");
            }
        }
        assert_eq!(
            part_pose_ext("inconnu", [0.1, 0.2, 0.3], &p, &s).rotation,
            [0.1, 0.2, 0.3]
        );
    }
}
