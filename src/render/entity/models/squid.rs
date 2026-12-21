// render/entity/models/squid.rs - Famille `SquidModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SquidModel` — kinds `ModelKind::Squid`,
// `ModelKind::GlowSquid` (`LayerDefinition.create(mesh, 64, 32)`).
//
//   `createBodyLayer` (lignes 31-51), `CubeDeformation(0.02F)` :
//     body         texOffs(0, 0)  box(-6, -8, -6, 12, 16, 12) gonflé de 0.02,
//                  pivot (0, 8, 0)
//     tentacle{k}  texOffs(48, 0) box(-1, 0, -1, 2, 18, 2), k = 0..7 :
//                  pivot (cos(2πk/8)·5, 15, sin(2πk/8)·5),
//                  yaw = (−2πk/8 + π/2) (radians → degrés)
//
// `setupAnim` (lignes 53-58) : `tentacle.xRot = getBob(...)`, que
// `SquidRenderer.getBob` fournit comme `ageInTicks` : `Mth.lerp(partialTick,
// oldTentacleAngle, tentacleAngle)` (animé par `Squid.aiStep`, branche eau
// `sin(f²π)·π/4` / hors eau `|sin(movement)|·π/4`). Porté par
// [`part_pose_ext`] via `EntityAnimationState::squid_tentacle_angle` ; le
// chemin historique `part_rotation` garde l'approximation par `limb_swing`.
//
// Convention du dépôt (comme `humanoid.rs`/`quadruped.rs`/`creeper.rs`) :
// `part_rotation` renvoie les valeurs de `setupAnim` en **radians** (angles
// Java conservés).
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// `SquidModel.createTentacleName(k)` : `"tentacle" + k`.
fn tentacle_name(k: usize) -> String {
    format!("tentacle{k}")
}

/// `SquidModel.createBodyLayer` (corps + 8 tentacules).
pub fn build() -> ModelPart {
    let mut root = ModelPart::new([0.0, 0.0, 0.0]).child(
        "body",
        ModelPart::new([0.0, 8.0, 0.0]).add_box_inflated(
            [0, 0],
            [-6.0, -8.0, -6.0],
            [12.0, 16.0, 12.0],
            0.02,
        ),
    );
    for k in 0..8 {
        let angle = k as f32 * TAU / 8.0;
        let x = angle.cos() * 5.0;
        let z = angle.sin() * 5.0;
        let yaw = (k as f32 * -TAU / 8.0 + FRAC_PI_2).to_degrees();
        root = root.child(
            &tentacle_name(k),
            ModelPart::new([x, 15.0, z])
                .rotated([0.0, yaw, 0.0])
                .add_box([48, 0], [-1.0, 0.0, -1.0], [2.0, 18.0, 2.0]),
        );
    }
    root
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `setupAnim` : les 8 tentacules prennent l'angle `getBob` (radians) ;
/// `tentacleMovement` (0..2π) est reconstruit depuis `limb_swing` (0..1).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    if name.starts_with("tentacle") {
        let movement = p.limb_swing * TAU;
        let angle = if movement < PI {
            let f = movement / PI;
            (f * f * PI).sin() * PI * 0.25
        } else {
            0.0
        };
        [angle, base[1], base[2]]
    } else {
        base
    }
}

/// `SquidModel.setupAnim` avec l'angle interpolé `getBob`.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if let Some(k) = name
        .strip_prefix("tentacle")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|k| *k < 8)
    {
        let _ = k;
        pose.rotation[0] = state.squid_tentacle_angle;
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

    fn params(limb_swing: f32) -> AnimParams {
        AnimParams {
            limb_swing,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }
    }

    /// `createBodyLayer` : corps gonflé de 0.02, 8 tentacules 2×18×2,
    /// pivots/rotations exacts (`SquidModel` lignes 40-48).
    #[test]
    fn boites_squid_vanilla() {
        let m = build();
        assert_eq!(tex_size(), [64, 32]);

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 8.0, 0.0]);
        assert_eq!(body.cubes.len(), 1);
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        assert_eq!(body.cubes[0].min, [-6.0, -8.0, -6.0]);
        assert_eq!(body.cubes[0].max, [6.0, 8.0, 6.0]);
        assert!((body.cubes[0].inflate - 0.02).abs() < 1e-6);

        let mut cubes = 1;
        for k in 0..8 {
            let t = m.get(&tentacle_name(k)).unwrap();
            assert_eq!(t.cubes.len(), 1);
            assert_eq!(t.cubes[0].tex_offs, [48, 0]);
            assert_eq!(t.cubes[0].min, [-1.0, 0.0, -1.0]);
            assert_eq!(t.cubes[0].max, [1.0, 18.0, 1.0]);
            assert!((t.origin[1] - 15.0).abs() < 1e-6);
            let a = k as f32 * TAU / 8.0;
            assert!((t.origin[0] - a.cos() * 5.0).abs() < 1e-5);
            assert!((t.origin[2] - a.sin() * 5.0).abs() < 1e-5);
            let yaw = (k as f32 * -TAU / 8.0 + FRAC_PI_2).to_degrees();
            assert!((t.rotation[1] - yaw).abs() < 1e-4);
            cubes += 1;
        }
        assert_eq!(cubes, 9);

        // Repères : tentacule 0 à droite (yaw 90°), 4 à l'opposé (−90°).
        let t0 = m.get("tentacle0").unwrap();
        let t4 = m.get("tentacle4").unwrap();
        assert!((t0.origin[0] - 5.0).abs() < 1e-5);
        assert!(t0.origin[2].abs() < 1e-5);
        assert!((t4.origin[0] + 5.0).abs() < 1e-5);
        assert!((t0.rotation[1] - 90.0).abs() < 1e-4);
        assert!((t4.rotation[1] + 90.0).abs() < 1e-4);
    }

    /// `tentacleAngle = sin(f²π)·π/4` : nul au début du cycle, max π/4,
    /// nul sur la seconde moitié (`Squid.java` lignes 112-126).
    #[test]
    fn tentacules_animes_par_la_phase() {
        // f = movement/π = 0.5 → sin(π/4)·π/4 = 31.819805°.
        let r = part_rotation("tentacle3", [0.0, 12.0, 0.0], &params(0.25));
        assert!((r[0] - 31.819_805_f32.to_radians()).abs() < 1e-4);
        assert_eq!(r[1], 12.0, "yaw du pivot conservé");
        assert!(part_rotation("tentacle0", [0.0; 3], &params(0.0))[0].abs() < 1e-6);
        assert!(part_rotation("tentacle0", [0.0; 3], &params(0.6))[0].abs() < 1e-6);

        // Borne Vanilla : π/4 rad, jamais dépassée sur un cycle.
        let max = (0..=100)
            .map(|i| part_rotation("tentacle0", [0.0; 3], &params(i as f32 / 100.0))[0])
            .fold(0.0f32, f32::max);
        assert!(max <= PI * 0.25 + 1e-6, "max = {}", max);
        assert!(max > PI * 0.25 - 1e-3);

        // Le corps n'est pas touché par `setupAnim`.
        assert_eq!(
            part_rotation("body", [1.0, 2.0, 3.0], &params(0.25)),
            [1.0, 2.0, 3.0]
        );
    }

    /// `setupAnim` étendu : les 8 tentacules prennent l'angle `getBob`.
    #[test]
    fn animation_squid_get_bob() {
        let p = params(0.3);
        let s = EntityAnimationState {
            squid_tentacle_angle: 0.5,
            ..EntityAnimationState::default()
        };
        for k in 0..8 {
            let pose = part_pose_ext(&tentacle_name(k), [0.0, 12.0, 0.0], &p, &s);
            assert_eq!(pose.rotation[0], 0.5);
            assert_eq!(pose.rotation[1], 12.0);
        }
        assert_eq!(part_pose_ext("body", [1.0, 2.0, 3.0], &p, &s).rotation, [1.0, 2.0, 3.0]);
        // Défaut : angle 0 (tentacules droits).
        assert_eq!(
            part_pose_ext("tentacle0", [0.0; 3], &p, &EntityAnimationState::default()).rotation[0],
            0.0
        );
    }
}
