// render/entity/models/blaze.rs - Famille `BlazeModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.BlazeModel.createBodyLayer`
// (`LayerDefinitions.BLAZE`, `LayerDefinition.create(mesh, 64, 32)`) :
//
//   head    texOffs(0, 0)  box(-4, -4, -4, 8, 8, 8)   pivot ZERO
//   partN   texOffs(0, 16) box(0, 0, 0, 2, 8, 2)      pivot (f1, f2, f3)
//     N 0..3 : f1 = cos(N) × 9,       f2 = −2 + cos(N × 0.5),      f3 = sin(N) × 9
//     N 4..7 : f1 = cos(π/4 + N−4) × 7,  f2 = 2 + cos(N × 0.5),    f3 = sin(π/4 + N−4) × 7
//     N 8..11: f1 = cos(0.47123894 + N−8) × 5, f2 = 11 + cos(N × 0.75), f3 = sin(…) × 5
//   (pivots du `createBodyLayer` = pose à l'âge 0).
//
// `setupAnim` : les 12 bâtons sont **positionnés** selon l'âge
// (`x/y/z` recalculés) et la tête suit `headYaw`/`headPitch`. Positions portées
// par [`part_pose_ext`] via `EntityAnimationState::age_in_ticks`
// (`PartPose.offset` = position cible − pivot du layer, âge 0 = pivots du
// layer) ; `part_rotation` reste la tête seule.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// Nombre de bâtons rotatifs (`BlazeModel` : `new ModelPart[12]`).
pub const ROD_COUNT: usize = 12;

/// `Mth.cos` : `(float)Math.cos((double)value)`.
fn mth_cos(v: f32) -> f32 {
    (v as f64).cos() as f32
}

/// `Mth.sin` : `(float)Math.sin((double)value)`.
fn mth_sin(v: f32) -> f32 {
    (v as f64).sin() as f32
}

/// `BlazeModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let rod = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([0, 16], [0.0, 0.0, 0.0], [2.0, 8.0, 2.0])
    };
    let mut root = ModelPart::new([0.0, 0.0, 0.0]).child(
        "head",
        ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 0], [-4.0, -4.0, -4.0], [8.0, 8.0, 8.0]),
    );

    let mut f = 0.0f32;
    for i in 0..4 {
        let x = mth_cos(f) * 9.0;
        let y = -2.0 + mth_cos((i * 2) as f32 * 0.25);
        let z = mth_sin(f) * 9.0;
        root = root.child(&format!("part{}", i), rod([x, y, z]));
        f += 1.0;
    }

    f = std::f32::consts::FRAC_PI_4;
    for j in 4..8 {
        let x = mth_cos(f) * 7.0;
        let y = 2.0 + mth_cos((j * 2) as f32 * 0.25);
        let z = mth_sin(f) * 7.0;
        root = root.child(&format!("part{}", j), rod([x, y, z]));
        f += 1.0;
    }

    f = 0.47123894;
    for k in 8..12 {
        let x = mth_cos(f) * 5.0;
        let y = 11.0 + mth_cos(k as f32 * 1.5 * 0.5);
        let z = mth_sin(f) * 5.0;
        root = root.child(&format!("part{}", k), rod([x, y, z]));
        f += 1.0;
    }
    root
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (chemin historique `BlazeModel.setupAnim`) : seule la
/// tête tourne (`yRot = headYaw`, `xRot = headPitch`) ; les positions des 12
/// bâtons selon l'âge sont portées par [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    match name {
        "head" => [
            p.head_pitch.to_radians(),
            clamp_head_yaw(p.head_yaw).to_radians(),
            0.0,
        ],
        _ => base,
    }
}

/// Pivot initial du bâton `i` (`createBodyLayer`, âge 0).
fn rod_origin(i: usize) -> [f32; 3] {
    if i < 4 {
        let f = i as f32;
        [
            mth_cos(f) * 9.0,
            -2.0 + mth_cos((i * 2) as f32 * 0.25),
            mth_sin(f) * 9.0,
        ]
    } else if i < 8 {
        let f = PI / 4.0 + (i - 4) as f32;
        [
            mth_cos(f) * 7.0,
            2.0 + mth_cos((i * 2) as f32 * 0.25),
            mth_sin(f) * 7.0,
        ]
    } else {
        let f = 0.47123894 + (i - 8) as f32;
        [
            mth_cos(f) * 5.0,
            11.0 + mth_cos(i as f32 * 1.5 * 0.5),
            mth_sin(f) * 5.0,
        ]
    }
}

/// Position cible du bâton `i` à `age` (`BlazeModel.setupAnim`).
fn rod_position(i: usize, age: f32) -> [f32; 3] {
    if i < 4 {
        let f = age * PI * -0.1 + i as f32;
        [
            mth_cos(f) * 9.0,
            -2.0 + mth_cos((i * 2) as f32 * 0.25 + age * 0.25),
            mth_sin(f) * 9.0,
        ]
    } else if i < 8 {
        let f = PI / 4.0 + age * PI * 0.03 + (i - 4) as f32;
        [
            mth_cos(f) * 7.0,
            2.0 + mth_cos((i * 2) as f32 * 0.25 + age * 0.25),
            mth_sin(f) * 7.0,
        ]
    } else {
        let f = 0.47123894 + age * PI * -0.05 + (i - 8) as f32;
        [
            mth_cos(f) * 5.0,
            11.0 + mth_cos(i as f32 * 1.5 * 0.5 + age * 0.5),
            mth_sin(f) * 5.0,
        ]
    }
}

/// `BlazeModel.setupAnim` : tête lacet/tangage, bâtons positionnés par l'âge.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    if let Some(i) = name
        .strip_prefix("part")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|i| *i < ROD_COUNT)
    {
        let target = rod_position(i, state.age_in_ticks);
        let origin = rod_origin(i);
        pose.offset = [
            target[0] - origin[0],
            target[1] - origin[1],
            target[2] - origin[2],
        ];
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

    /// 1 tête + 12 bâtons (13 cubes) aux pivots exacts du layer (âge 0).
    #[test]
    fn boites_blaze_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 1 + ROD_COUNT);
        assert_eq!(m.get("head").unwrap().origin, [0.0, 0.0, 0.0]);
        assert_eq!(m.get("head").unwrap().cubes[0].min, [-4.0, -4.0, -4.0]);
        assert_eq!(m.get("head").unwrap().cubes[0].max, [4.0, 4.0, 4.0]);
        for i in 0..ROD_COUNT {
            let p = m.get(&format!("part{}", i)).unwrap();
            assert_eq!(p.cubes.len(), 1);
            assert_eq!(p.cubes[0].min, [0.0, 0.0, 0.0]);
            assert_eq!(p.cubes[0].max, [2.0, 8.0, 2.0]);
            assert_eq!(p.cubes[0].tex_offs, [0, 16]);
        }
        // Pivots calculés par `createBodyLayer` (Mth.cos/Mth.sin) :
        let close = |got: [f32; 3], want: [f32; 3]| {
            for a in 0..3 {
                assert!((got[a] - want[a]).abs() < 1e-5, "{:?} vs {:?}", got, want);
            }
        };
        close(m.get("part0").unwrap().origin, [9.0, -1.0, 0.0]);
        close(
            m.get("part4").unwrap().origin,
            [4.9497476, 1.5838532, 4.9497476],
        );
        close(
            m.get("part8").unwrap().origin,
            [4.4550323, 11.96017, 2.2699528],
        );
        close(
            m.get("part11").unwrap().origin,
            [-4.7307844, 10.614252, -1.6185418],
        );
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_blaze() {
        assert_eq!(tex_size(), [64, 32]);
    }

    /// Tête : lacet direct, tangage direct (radians, `setupAnim`).
    #[test]
    fn animation_blaze_tete() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 200.0,
            head_pitch: -10.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0] - (-10.0f32).to_radians()).abs() < 1e-6);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-6);
        assert_eq!(head[2], 0.0);
        // Les bâtons ne tournent pas (animation par position).
        assert_eq!(part_rotation("part3", [0.1, 0.2, 0.3], &p), [0.1, 0.2, 0.3]);
    }

    /// `setupAnim` étendu : positions des 12 bâtons animées par l'âge.
    #[test]
    fn animation_blaze_batons_age() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        // Âge 0 : aucun décalage (pivots du layer).
        let s0 = EntityAnimationState::default();
        for i in 0..ROD_COUNT {
            let pose = part_pose_ext(&format!("part{}", i), [0.0; 3], &p, &s0);
            assert_eq!(pose.offset, [0.0; 3], "part{}", i);
        }
        // Âge 2 : positions recalculées, delta = cible − pivot.
        let s = EntityAnimationState {
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        for i in 0..ROD_COUNT {
            let pose = part_pose_ext(&format!("part{}", i), [0.0; 3], &p, &s);
            let target = rod_position(i, 2.0);
            let origin = rod_origin(i);
            for a in 0..3 {
                assert!(
                    (pose.offset[a] - (target[a] - origin[a])).abs() < 1e-5,
                    "part{} axe {}",
                    i,
                    a
                );
            }
        }
        let part0 = part_pose_ext("part0", [0.0; 3], &p, &s);
        assert!((part0.offset[0] - (mth_cos(-0.2 * PI) * 9.0 - 9.0)).abs() < 1e-4);
        // Tête toujours pilotée par lacet/tangage.
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert_eq!(head.rotation, [0.0; 3]);
    }
}
