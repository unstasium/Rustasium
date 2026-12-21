// render/entity/models/guardian.rs - Famille `GuardianModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.GuardianModel` — kinds `ModelKind::Guardian`,
// `ModelKind::ElderGuardian` (même modèle ; l'elder n'est qu'une échelle de
// rendu, `ElderGuardianRenderer.scale`).
//
// `LayerDefinition.create(mesh, 64, 64)`. Tout est enfant de `head` :
//   head  5 cubes — corps texOffs(0, 0) box(-6, 10, -8, 12, 12, 16),
//         flancs texOffs(0, 28) box(±8, 10, -6, 2, 12, 12) (gauche miroir),
//         dessus/dessous texOffs(16, 40) box(-6, 8|22, -6, 12, 2, 12) ;
//   spike0..spike11 texOffs(0, 0) box(-1, -4.5, -1, 2, 9, 2), pivot et
//         rotation statiques `getSpikeX/Y/Z(i, 0, 0)` et `π * SPIKE_*_ROT[i]` ;
//   eye   texOffs(8, 0) box(-1, 15, 0, 2, 2, 1) pivot (0, 0, -8.25) ;
//   tail0 texOffs(40, 0) box(-2, 14, 7, 4, 4, 8) pivot ZERO,
//     tail1 texOffs(0, 54) box(0, 14, 0, 3, 3, 7) pivot (-1.5, 0.5, 14),
//       tail2 texOffs(41, 32) box(0, 14, 0, 2, 2, 6) + texOffs(25, 19)
//             box(1, 10.5, 3, 1, 9, 9) pivot (0.5, 0.5, 6).
//
// `setupAnim` porté : tête (`xRot` = tangage, `yRot` = `netHeadYaw` direct ;
// la limite `getMaxHeadYRot()` est appliquée en amont par l'IA, pas au rendu).
//
// Portés par [`part_pose_ext`] via `EntityAnimationState` :
//   - `setupSpikes` : positions `getSpikeX/Y/Z(i, ageInTicks, f1)` avec
//     `f1 = (1 − guardian_spikes_animation) × 0.55` (décalages par rapport aux
//     pivots de `createBodyLayer`, `ageInTicks` inclut la fraction de tick) ;
//   - `eye.x`/`eye.y` (`guardian_eye_x`/`guardian_eye_y`, calculés en amont
//     par [`eye_x_from_dot`] selon la cible/caméra) et `eye.visible = true` ;
//   - `tail0..2.yRot = sin(guardian_tail_animation) × π × {0.05, 0.1, 0.15}`.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `SPIKE_X_ROT` (`GuardianModel`), en tours de π.
const SPIKE_X_ROT: [f32; 12] = [
    1.75, 0.25, 0.0, 0.0, 0.5, 0.5, 0.5, 0.5, 1.25, 0.75, 0.0, 0.0,
];
/// `SPIKE_Y_ROT` (`GuardianModel`), en tours de π.
const SPIKE_Y_ROT: [f32; 12] = [
    0.0, 0.0, 0.0, 0.0, 0.25, 1.75, 1.25, 0.75, 0.0, 0.0, 0.0, 0.0,
];
/// `SPIKE_Z_ROT` (`GuardianModel`), en tours de π.
const SPIKE_Z_ROT: [f32; 12] = [
    0.0, 0.0, 0.25, 1.75, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.75, 1.25,
];
/// `SPIKE_X` (pivots des épines).
const SPIKE_X: [f32; 12] = [
    0.0, 0.0, 8.0, -8.0, -8.0, 8.0, 8.0, -8.0, 0.0, 0.0, 8.0, -8.0,
];
/// `SPIKE_Y` (pivots des épines).
const SPIKE_Y: [f32; 12] = [
    -8.0, -8.0, -8.0, -8.0, 0.0, 0.0, 0.0, 0.0, 8.0, 8.0, 8.0, 8.0,
];
/// `SPIKE_Z` (pivots des épines).
const SPIKE_Z: [f32; 12] = [
    8.0, -8.0, 0.0, 0.0, -8.0, -8.0, 8.0, 8.0, 8.0, -8.0, 0.0, 0.0,
];

/// `getSpikeOffset(i, 0, 0)` : `1 + cos(i) * 0.01` (création de la couche).
fn spike_offset(i: usize) -> f32 {
    1.0 + (i as f32).cos() * 0.01
}

/// `GuardianModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let mut head = ModelPart::new([0.0, 0.0, 0.0])
        .add_box([0, 0], [-6.0, 10.0, -8.0], [12.0, 12.0, 16.0])
        .add_box([0, 28], [-8.0, 10.0, -6.0], [2.0, 12.0, 12.0])
        .add_box_mirrored([0, 28], [6.0, 10.0, -6.0], [2.0, 12.0, 12.0])
        .add_box([16, 40], [-6.0, 8.0, -6.0], [12.0, 2.0, 12.0])
        .add_box([16, 40], [-6.0, 22.0, -6.0], [12.0, 2.0, 12.0]);
    // 12 épines : pivot statique `getSpike*(i, 0, 0)`, rotation `π * SPIKE_*_ROT[i]`.
    for i in 0..12 {
        let offset = spike_offset(i);
        let origin = [
            SPIKE_X[i] * offset,
            16.0 + SPIKE_Y[i] * offset,
            SPIKE_Z[i] * offset,
        ];
        let rotation = [
            (PI * SPIKE_X_ROT[i]).to_degrees(),
            (PI * SPIKE_Y_ROT[i]).to_degrees(),
            (PI * SPIKE_Z_ROT[i]).to_degrees(),
        ];
        head = head.child(
            &format!("spike{}", i),
            ModelPart::new(origin).rotated(rotation).add_box(
                [0, 0],
                [-1.0, -4.5, -1.0],
                [2.0, 9.0, 2.0],
            ),
        );
    }
    head = head
        .child(
            "eye",
            ModelPart::new([0.0, 0.0, -8.25]).add_box([8, 0], [-1.0, 15.0, 0.0], [2.0, 2.0, 1.0]),
        )
        .child(
            "tail0",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([40, 0], [-2.0, 14.0, 7.0], [4.0, 4.0, 8.0])
                .child(
                    "tail1",
                    ModelPart::new([-1.5, 0.5, 14.0])
                        .add_box([0, 54], [0.0, 14.0, 0.0], [3.0, 3.0, 7.0])
                        .child(
                            "tail2",
                            ModelPart::new([0.5, 0.5, 6.0])
                                .add_box([41, 32], [0.0, 14.0, 0.0], [2.0, 2.0, 6.0])
                                .add_box([25, 19], [1.0, 10.5, 3.0], [1.0, 9.0, 9.0]),
                        ),
                ),
        );
    ModelPart::new([0.0, 0.0, 0.0]).child("head", head)
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`GuardianModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    match name {
        // `this.head.yRot = p_102723_ * (PI/180)` ;
        // `this.head.xRot = p_102724_ * (PI/180)`.
        "head" => [
            p.head_pitch.to_radians(),
            clamp_head_yaw(p.head_yaw).to_radians(),
            0.0,
        ],
        // Épines (positions), œil et queue : voir `part_pose_ext` ; leurs
        // rotations statiques sont dans `build`.
        _ => base,
    }
}

/// `GuardianModel.setupAnim` : `this.eye.x = Mth.sqrt(|dot|) × 2 × signum(dot)`
/// où `dot` = `getViewVector · normalize(vec31 - vec3).yRot(π/2)`.
pub fn eye_x_from_dot(dot: f32) -> f32 {
    dot.abs().sqrt() * 2.0 * dot.signum()
}

fn get_spike_offset(i: usize, age_in_ticks: f32, f1: f32) -> f32 {
    1.0 + (age_in_ticks * 1.5 + i as f32).cos() * 0.01 - f1
}

/// `GuardianModel.setupAnim` complet : tête, épines, œil et queue.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    if let Some(i) = name
        .strip_prefix("spike")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|i| *i < 12)
    {
        let f1 = (1.0 - state.guardian_spikes_animation) * 0.55;
        let age = state.age_in_ticks;
        let offset = get_spike_offset(i, age, f1);
        let origin_offset = spike_offset(i);
        // `setupSpikes` écrit les positions absolues ; le pivot du mesh est
        // `getSpike*(i, 0, 0)` → décalage = cible − pivot.
        pose.offset = [
            SPIKE_X[i] * (offset - origin_offset),
            SPIKE_Y[i] * (offset - origin_offset),
            SPIKE_Z[i] * (offset - origin_offset),
        ];
    } else {
        match name {
            // `eye.y = d0 > 0 ? 0 : 1` (déjà résolu dans l'état), `eye.x` idem.
            "eye" => {
                pose.offset = [state.guardian_eye_x, state.guardian_eye_y, 0.0];
                pose.visible = true;
            }
            "tail0" => {
                pose.rotation[1] = state.guardian_tail_animation.sin() * PI * 0.05;
            }
            "tail1" => {
                pose.rotation[1] = state.guardian_tail_animation.sin() * PI * 0.1;
            }
            "tail2" => {
                pose.rotation[1] = state.guardian_tail_animation.sin() * PI * 0.15;
            }
            _ => {}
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

    /// Nombre de cubes d'un arbre (récursif).
    fn cubes(model: &ModelPart) -> usize {
        model.cubes.len()
            + model
                .children
                .iter()
                .map(|(_, child)| cubes(child))
                .sum::<usize>()
    }

    /// 22 cubes : tête 5, épines 12, œil 1, queue 4 (tail2 en porte 2).
    #[test]
    fn boites_guardian_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 1);
        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 0.0, 0.0]);
        assert_eq!(head.cubes.len(), 5);
        assert_eq!(cubes(&m), 22);
        // Corps 12x12x16 + flancs 2x12x12 (gauche miroir) + dessus/dessous.
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-6.0, 10.0, -8.0]);
        assert_eq!(head.cubes[0].max, [6.0, 22.0, 8.0]);
        assert_eq!(head.cubes[1].min, [-8.0, 10.0, -6.0]);
        assert!(!head.cubes[1].mirror);
        assert_eq!(head.cubes[2].min, [6.0, 10.0, -6.0]);
        assert!(head.cubes[2].mirror);
        assert_eq!(head.cubes[3].tex_offs, [16, 40]);
        assert_eq!(head.cubes[3].min, [-6.0, 8.0, -6.0]);
        assert_eq!(head.cubes[4].min, [-6.0, 22.0, -6.0]);
        // 12 épines (1 cube chacune), pivots et rotations statiques.
        for i in 0..12 {
            let spike = head.get(&format!("spike{}", i)).unwrap();
            assert_eq!(spike.cubes.len(), 1, "spike{}", i);
            assert_eq!(spike.cubes[0].tex_offs, [0, 0], "spike{}", i);
            assert_eq!(spike.cubes[0].min, [-1.0, -4.5, -1.0], "spike{}", i);
            let offset = 1.0 + (i as f32).cos() * 0.01;
            assert!(
                (spike.origin[0] - SPIKE_X[i] * offset).abs() < 1e-5,
                "spike{}",
                i
            );
            assert!(
                (spike.origin[1] - (16.0 + SPIKE_Y[i] * offset)).abs() < 1e-5,
                "spike{}",
                i
            );
            assert!(
                (spike.origin[2] - SPIKE_Z[i] * offset).abs() < 1e-5,
                "spike{}",
                i
            );
            assert!((spike.rotation[0] - (PI * SPIKE_X_ROT[i]).to_degrees()).abs() < 1e-4);
            assert!((spike.rotation[1] - (PI * SPIKE_Y_ROT[i]).to_degrees()).abs() < 1e-4);
            assert!((spike.rotation[2] - (PI * SPIKE_Z_ROT[i]).to_degrees()).abs() < 1e-4);
        }
        // Pivots clés des épines (recalculés depuis la formule Java).
        let s0 = head.get("spike0").unwrap();
        assert!((s0.origin[1] - 7.92).abs() < 1e-4);
        assert!((s0.origin[2] - 8.08).abs() < 1e-4);
        assert!((s0.rotation[0] - 315.0).abs() < 1e-4);
        let s3 = head.get("spike3").unwrap();
        assert!((s3.origin[0] - (-7.9208)).abs() < 1e-3);
        assert!((s3.origin[1] - 8.0792).abs() < 1e-3);
        assert!((s3.rotation[2] - 315.0).abs() < 1e-4);
        let s5 = head.get("spike5").unwrap();
        assert!((s5.origin[1] - 16.0).abs() < 1e-5);
        assert!((s5.rotation[1] - 315.0).abs() < 1e-4);
        // Œil et queue.
        let eye = head.get("eye").unwrap();
        assert_eq!(eye.origin, [0.0, 0.0, -8.25]);
        assert_eq!(eye.cubes[0].tex_offs, [8, 0]);
        assert_eq!(eye.cubes[0].min, [-1.0, 15.0, 0.0]);
        let tail0 = head.get("tail0").unwrap();
        assert_eq!(tail0.origin, [0.0, 0.0, 0.0]);
        assert_eq!(tail0.cubes[0].tex_offs, [40, 0]);
        let tail1 = tail0.get("tail1").unwrap();
        assert_eq!(tail1.origin, [-1.5, 0.5, 14.0]);
        assert_eq!(tail1.cubes[0].tex_offs, [0, 54]);
        let tail2 = tail1.get("tail2").unwrap();
        assert_eq!(tail2.origin, [0.5, 0.5, 6.0]);
        assert_eq!(tail2.cubes.len(), 2);
        assert_eq!(tail2.cubes[1].tex_offs, [25, 19]);
        assert_eq!(tail2.cubes[1].min, [1.0, 10.5, 3.0]);
    }

    /// `setupAnim` : tête (tangage + lacet direct) ; épines/œil/queue
    /// conservent leurs rotations statiques.
    #[test]
    fn setup_anim_guardian() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.7,
            head_yaw: -120.0,
            head_pitch: 20.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() - 20.0).abs() < 1e-4);
        assert!(
            (head[1] - p.head_yaw.to_radians()).abs() < 1e-4,
            "lacet = {}",
            head[1]
        );
        // Épines : rotation statique (`build`), jamais modifiée.
        let m = build();
        for i in 0..12 {
            let name = format!("spike{}", i);
            let base = m.get("head").unwrap().get(&name).unwrap().rotation;
            assert_eq!(part_rotation(&name, base, &p), base);
        }
        assert_eq!(part_rotation("eye", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        assert_eq!(part_rotation("tail0", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
        assert_eq!(part_rotation("tail2", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
    }

    /// `LayerDefinition.create(mesh, 64, 64)`.
    #[test]
    fn texture_guardian_64x64() {
        assert_eq!(tex_size(), [64, 64]);
    }

    /// `setupAnim` étendu : épines, œil et queue selon l'état/âge.
    #[test]
    fn animation_guardian_spikes_oeil_queue() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 0.0,
            guardian_spikes_animation: 0.0,
            guardian_eye_x: 1.5,
            guardian_eye_y: 1.0,
            guardian_tail_animation: PI / 2.0,
            ..EntityAnimationState::default()
        };
        // Épines : f1 = 0.55, âge 0 → offset = 1 + 0.01 − 0.55 = 0.46.
        // spike0 (SPIKE_Y = −8, pivot y = 7.92) → cible 12.32, delta 4.4.
        let spike0 = part_pose_ext("spike0", [0.0; 3], &p, &s);
        assert!((spike0.offset[1] - 4.4).abs() < 1e-5, "offset = {:?}", spike0.offset);
        assert_eq!(spike0.offset[0], 0.0);
        assert!((spike0.offset[2] - 8.0 * (0.46 - 1.01)).abs() < 1e-4);
        // Âge 2 : cos(2 × 1.5 + 0) = cos(3).
        let s_age = EntityAnimationState {
            age_in_ticks: 2.0,
            ..s
        };
        let target_offset = 1.0 + (3.0f32).cos() * 0.01 - 0.55;
        let spike0_age = part_pose_ext("spike0", [0.0; 3], &p, &s_age);
        assert!(
            (spike0_age.offset[1] - (-8.0) * (target_offset - 1.01)).abs() < 1e-4
        );

        // Œil : positions absolues (pivot [0,0,−8.25] → offset x/y).
        let eye = part_pose_ext("eye", [0.1, 0.2, 0.3], &p, &s);
        assert_eq!(eye.offset, [1.5, 1.0, 0.0]);
        assert!(eye.visible);
        assert_eq!(eye.rotation, [0.1, 0.2, 0.3]);

        // Queue : sin(π/2) = 1 → π × {0.05, 0.1, 0.15}.
        let t0 = part_pose_ext("tail0", [0.0; 3], &p, &s);
        let t1 = part_pose_ext("tail1", [0.0; 3], &p, &s);
        let t2 = part_pose_ext("tail2", [0.0; 3], &p, &s);
        assert!((t0.rotation[1] - PI * 0.05).abs() < 1e-5);
        assert!((t1.rotation[1] - PI * 0.1).abs() < 1e-5);
        assert!((t2.rotation[1] - PI * 0.15).abs() < 1e-5);
        // Queue au repos : sin(0) = 0.
        let rest = part_pose_ext("tail2", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(rest.rotation[1], 0.0);

        // Formule `eye.x = sqrt(|dot|) × 2 × signum(dot)`.
        assert!((eye_x_from_dot(0.25) - 1.0).abs() < 1e-5);
        assert!((eye_x_from_dot(-0.25) + 1.0).abs() < 1e-5);
        assert_eq!(eye_x_from_dot(0.0), 0.0);
    }
}
