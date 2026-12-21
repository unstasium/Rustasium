// render/entity/models/dolphin.rs - Famille `DolphinModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.DolphinModel` — kinds `ModelKind::Dolphin`
// (`LayerDefinition.create(mesh, 64, 64)`).
//
//   `createBodyLayer` (lignes 28-42) :
//     body      texOffs(22, 0)  box(-4, -7, 0, 8, 7, 13)   pivot (0, 22, -5)
//     back_fin  texOffs(51, 0)  box(-0.5, 0, 8, 1, 4, 5)   rotation (60°, 0, 0)
//     left_fin  texOffs(48, 20) box(-0.5, -4, 0, 1, 4, 7)  miroir,
//               pivot (2, -2, 4), rotation (60°, 0, 120°)
//     right_fin texOffs(48, 20) box(-0.5, -4, 0, 1, 4, 7)
//               pivot (-2, -2, 4), rotation (60°, 0, -120°)
//     tail      texOffs(0, 19)  box(-2, -2.5, 0, 4, 5, 11)
//               pivot (0, -2.5, 11), rotation (-6°, 0, 0)
//     tail_fin  texOffs(19, 20) box(-5, -0.5, 0, 10, 1, 6) pivot (0, 0, 9)
//     head      texOffs(0, 0)   box(-4, -3, -3, 8, 7, 6)   pivot (0, -4, -3)
//     nose      texOffs(0, 13)  box(-1, 2, -7, 2, 2, 4)    pivot (0, 0, 0)
//
// `setupAnim` (lignes 48-56) : `body` suit lacet/tangage de la tête ; si
// l'entité bouge (`horizontalDistanceSqr > 1e-7`) la queue ondule avec
// `ageInTicks * 0.3` (`getBob` par défaut = ageInTicks). Porté par
// [`part_pose_ext`] via `EntityAnimationState::{delta_movement, age_in_ticks}` ;
// le chemin historique `part_rotation` garde l'approximation
// `limb_swing_amount`/`limb_swing`.
//
// Convention du dépôt : `part_rotation` renvoie les valeurs de `setupAnim` en
// **radians** (angles Java conservés) ; les rotations de `PartPose` non
// touchées par `setupAnim` restent en degrés.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::TAU;

/// `DolphinModel.createBodyLayer`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0]).child(
        "body",
        ModelPart::new([0.0, 22.0, -5.0])
            .add_box([22, 0], [-4.0, -7.0, 0.0], [8.0, 7.0, 13.0])
            .child(
                "back_fin",
                ModelPart::new([0.0, 0.0, 0.0])
                    .rotated([60.0, 0.0, 0.0])
                    .add_box([51, 0], [-0.5, 0.0, 8.0], [1.0, 4.0, 5.0]),
            )
            .child(
                "left_fin",
                ModelPart::new([2.0, -2.0, 4.0])
                    .rotated([60.0, 0.0, 120.0])
                    .add_box_mirrored([48, 20], [-0.5, -4.0, 0.0], [1.0, 4.0, 7.0]),
            )
            .child(
                "right_fin",
                ModelPart::new([-2.0, -2.0, 4.0])
                    .rotated([60.0, 0.0, -120.0])
                    .add_box([48, 20], [-0.5, -4.0, 0.0], [1.0, 4.0, 7.0]),
            )
            .child(
                "tail",
                ModelPart::new([0.0, -2.5, 11.0])
                    .rotated([-6.0, 0.0, 0.0])
                    .add_box([0, 19], [-2.0, -2.5, 0.0], [4.0, 5.0, 11.0])
                    .child(
                        "tail_fin",
                        ModelPart::new([0.0, 0.0, 9.0]).add_box(
                            [19, 20],
                            [-5.0, -0.5, 0.0],
                            [10.0, 1.0, 6.0],
                        ),
                    ),
            )
            .child(
                "head",
                ModelPart::new([0.0, -4.0, -3.0])
                    .add_box([0, 0], [-4.0, -3.0, -3.0], [8.0, 7.0, 6.0])
                    .child(
                        "nose",
                        ModelPart::new([0.0, 0.0, 0.0]).add_box(
                            [0, 13],
                            [-1.0, 2.0, -7.0],
                            [2.0, 2.0, 4.0],
                        ),
                    ),
            ),
    )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// `setupAnim` : `body` reçoit le lacet/tangage (radians) ; en nage, la queue
/// et la nageoire caudale ondulent (`cos(ageInTicks·0.3)` ≈ `cos(2π·phase)`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let moving = p.limb_swing_amount > 0.0;
    let bob = (p.limb_swing * TAU).cos();

    match name {
        "body" => {
            let mut x = p.head_pitch.to_radians();
            if moving {
                x += -0.05 - 0.05 * bob;
            }
            [x, p.head_yaw.to_radians(), 0.0]
        }
        "tail" => {
            if moving {
                [-0.1 * bob, base[1], base[2]]
            } else {
                base
            }
        }
        "tail_fin" => {
            if moving {
                [-0.2 * bob, base[1], base[2]]
            } else {
                base
            }
        }
        _ => base,
    }
}

/// `DolphinModel.setupAnim` avec `delta_movement` et âge.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    let moving = state.delta_movement[0] * state.delta_movement[0]
        + state.delta_movement[2] * state.delta_movement[2]
        > 1.0e-7;
    let bob = (state.age_in_ticks * 0.3).cos();
    match name {
        "body" => {
            let mut x = p.head_pitch.to_radians();
            if moving {
                x += -0.05 - 0.05 * bob;
            }
            pose.rotation = [x, p.head_yaw.to_radians(), 0.0];
        }
        "tail" => {
            pose.rotation = if moving {
                [-0.1 * bob, base[1], base[2]]
            } else {
                base
            };
        }
        "tail_fin" => {
            pose.rotation = if moving {
                [-0.2 * bob, base[1], base[2]]
            } else {
                base
            };
        }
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

    /// Boîtes, pivots, miroirs et rotations de `PartPose` exacts
    /// (`DolphinModel` lignes 33-40).
    #[test]
    fn boites_dauphin_vanilla() {
        let m = build();
        assert_eq!(tex_size(), [64, 64]);
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 22.0, -5.0]);
        assert_eq!(body.cubes.len(), 1);
        assert_eq!(body.cubes[0].tex_offs, [22, 0]);
        assert_eq!(body.cubes[0].min, [-4.0, -7.0, 0.0]);
        assert_eq!(body.cubes[0].max, [4.0, 0.0, 13.0]);

        let back = body.get("back_fin").unwrap();
        assert_eq!(back.origin, [0.0, 0.0, 0.0]);
        assert!((back.rotation[0] - 60.0).abs() < 1e-4);
        assert_eq!(back.cubes[0].tex_offs, [51, 0]);
        assert_eq!(back.cubes[0].min, [-0.5, 0.0, 8.0]);
        assert_eq!(back.cubes[0].max, [0.5, 4.0, 13.0]);

        let left = body.get("left_fin").unwrap();
        assert!(left.cubes[0].mirror, "left_fin est miroité");
        assert_eq!(left.origin, [2.0, -2.0, 4.0]);
        assert_eq!(left.cubes[0].tex_offs, [48, 20]);
        assert!((left.rotation[0] - 60.0).abs() < 1e-4);
        assert!((left.rotation[2] - 120.0).abs() < 1e-4);

        let right = body.get("right_fin").unwrap();
        assert!(!right.cubes[0].mirror);
        assert_eq!(right.origin, [-2.0, -2.0, 4.0]);
        assert!((right.rotation[2] + 120.0).abs() < 1e-4);

        let tail = body.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, -2.5, 11.0]);
        assert!((tail.rotation[0] + 6.0).abs() < 1e-4);
        assert_eq!(tail.cubes[0].tex_offs, [0, 19]);
        assert_eq!(tail.cubes[0].max, [2.0, 2.5, 11.0]);
        let tail_fin = tail.get("tail_fin").unwrap();
        assert_eq!(tail_fin.origin, [0.0, 0.0, 9.0]);
        assert_eq!(tail_fin.cubes[0].tex_offs, [19, 20]);
        assert_eq!(tail_fin.cubes[0].min, [-5.0, -0.5, 0.0]);

        let head = body.get("head").unwrap();
        assert_eq!(head.origin, [0.0, -4.0, -3.0]);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        let nose = head.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, 0.0, 0.0]);
        assert_eq!(nose.cubes[0].tex_offs, [0, 13]);
        assert_eq!(nose.cubes[0].min, [-1.0, 2.0, -7.0]);

        // 8 cubes au total (corps, 3 nageoires, queue, nageoire caudale,
        // tête, nez).
        fn count(part: &ModelPart) -> usize {
            part.cubes.len() + part.children.iter().map(|(_, c)| count(c)).sum::<usize>()
        }
        assert_eq!(count(&m), 8);
    }

    /// Tête/tangage directs, bob de nage et immobilité (`setupAnim`).
    #[test]
    fn nage_et_tete_du_dauphin() {
        let still = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 45.0,
            head_pitch: 30.0,
        };
        let body = part_rotation("body", [0.0; 3], &still);
        assert!((body[0] - 30.0f32.to_radians()).abs() < 1e-6);
        assert!((body[1] - 45.0f32.to_radians()).abs() < 1e-6);
        // À l'arrêt, la queue garde sa rotation de `PartPose` (−6°).
        assert_eq!(
            part_rotation("tail", [-6.0, 0.0, 0.0], &still),
            [-6.0, 0.0, 0.0]
        );

        let swim = AnimParams {
            limb_swing_amount: 1.0,
            ..still
        };
        // `body.xRot += -0.05 - 0.05·cos(0)` → −0.1 rad de plus.
        let body = part_rotation("body", [0.0; 3], &swim);
        assert!((body[0] - (30.0f32.to_radians() - 0.1)).abs() < 1e-6);
        // `tail.xRot = -0.1·cos(0)`, `tailFin.xRot = -0.2·cos(0)`.
        let tail = part_rotation("tail", [-6.0, 0.0, 0.0], &swim);
        assert!((tail[0] + 0.1).abs() < 1e-6);
        let fin = part_rotation("tail_fin", [0.0; 3], &swim);
        assert!((fin[0] + 0.2).abs() < 1e-6);
        // Bornes du bob sur un cycle : |x| ≤ 0.1 (queue) / 0.2 (nageoire).
        let max = (0..=100)
            .map(|i| {
                part_rotation(
                    "tail",
                    [0.0; 3],
                    &AnimParams {
                        limb_swing: i as f32 / 100.0,
                        ..swim
                    },
                )[0]
                .abs()
            })
            .fold(0.0f32, f32::max);
        assert!(max <= 0.1 + 1e-6, "queue : {}", max);
    }

    /// `setupAnim` étendu : mouvement réel (`deltaMovement`) et âge.
    #[test]
    fn nage_et_tete_du_dauphin_etendue() {
        let p = AnimParams {
            limb_swing: 0.7,
            limb_swing_amount: 0.0,
            head_yaw: 10.0,
            head_pitch: 20.0,
        };
        let still = EntityAnimationState::default();
        let body = part_pose_ext("body", [0.0; 3], &p, &still);
        assert!((body.rotation[0] - 20.0f32.to_radians()).abs() < 1e-5);
        assert!((body.rotation[1] - 10.0f32.to_radians()).abs() < 1e-5);
        let tail = part_pose_ext("tail", [-6.0, 0.0, 0.0], &p, &still);
        assert_eq!(tail.rotation, [-6.0, 0.0, 0.0]);

        let swim = EntityAnimationState {
            age_in_ticks: 4.0,
            delta_movement: [0.2, 0.0, 0.0],
            ..EntityAnimationState::default()
        };
        let bob = (4.0f32 * 0.3).cos();
        let body = part_pose_ext("body", [0.0; 3], &p, &swim);
        assert!((body.rotation[0] - (20.0f32.to_radians() - 0.05 - 0.05 * bob)).abs() < 1e-5);
        let tail = part_pose_ext("tail", [-6.0, 0.0, 0.0], &p, &swim);
        assert!((tail.rotation[0] + 0.1 * bob).abs() < 1e-5);
        let fin = part_pose_ext("tail_fin", [0.0; 3], &p, &swim);
        assert!((fin.rotation[0] + 0.2 * bob).abs() < 1e-5);
        // Mouvement uniquement vertical : pas de nage horizontale.
        let vertical = EntityAnimationState {
            delta_movement: [0.0, 1.0, 0.0],
            ..swim
        };
        let tail = part_pose_ext("tail", [-6.0, 0.0, 0.0], &p, &vertical);
        assert_eq!(tail.rotation, [-6.0, 0.0, 0.0]);
    }
}
