// render/entity/models/rabbit.rs - Famille `RabbitModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.RabbitModel` — kinds `ModelKind::Rabbit`
// (`LayerDefinition.create(mesh, 64, 32)`).
//
//   `createBodyLayer` (lignes 53-68) :
//     left_hind_foot  texOffs(26, 24) box(-1, 5.5, -3.7, 2, 1, 7)   pivot (3, 17.5, 3.7)
//     right_hind_foot texOffs(8, 24)  box(-1, 5.5, -3.7, 2, 1, 7)   pivot (-3, 17.5, 3.7)
//     left_haunch     texOffs(30, 15) box(-1, 0, 0, 2, 4, 5)        pivot (3, 17.5, 3.7)
//                     rotation (-0.34906584 rad = −20°)
//     right_haunch    texOffs(16, 15) box(-1, 0, 0, 2, 4, 5)        pivot (-3, 17.5, 3.7)
//                     rotation (−20°)
//     body            texOffs(0, 0)   box(-3, -2, -10, 6, 5, 10)    pivot (0, 19, 8)
//                     rotation (−20°)
//     left_front_leg  texOffs(8, 15)  box(-1, 0, -1, 2, 7, 2)       pivot (3, 17, -1)
//                     rotation (-0.17453292 rad = −10°)
//     right_front_leg texOffs(0, 15)  box(-1, 0, -1, 2, 7, 2)       pivot (-3, 17, -1)
//                     rotation (−10°)
//     head            texOffs(32, 0)  box(-2.5, -4, -5, 5, 4, 5)    pivot (0, 16, -1)
//     right_ear       texOffs(52, 0)  box(-2.5, -9, -1, 2, 5, 1)    pivot (0, 16, -1)
//                     rotation (0, -0.2617994 rad = −15°, 0)
//     left_ear        texOffs(58, 0)  box(0.5, -9, -1, 2, 5, 1)     pivot (0, 16, -1)
//                     rotation (0, +15°, 0)
//     tail            texOffs(52, 6)  box(-1.5, -1.5, 0, 3, 3, 2)   pivot (0, 20, 7)
//                     rotation (−20°)
//     nose            texOffs(32, 9)  box(-0.5, -2.5, -5.5, 1, 1, 1) pivot (0, 16, -1)
//
// `setupAnim` (lignes 100-117) : nez/tête/oreilles suivent lacet/tangage
// (oreilles décalées de ±0.2617994 rad) ; `jumpRotation = sin(jumpCompletion·π)`
// pilote haunches (`·50 − 21`), pieds arrière (`·50`) et pattes avant
// (`·−40 − 11`). Porté par [`part_pose_ext`] via
// `EntityAnimationState::rabbit_jump_completion` (`getJumpCompletion`) ; le
// chemin historique `part_rotation` mappe la phase de marche sur la complétion.
//
// Convention du dépôt : `part_rotation` renvoie les valeurs de `setupAnim` en
// **radians** (angles Java conservés) ; les rotations de `PartPose` non
// touchées par `setupAnim` restent en degrés.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `RabbitModel.createBodyLayer`.
pub fn build() -> ModelPart {
    let haunch = |origin: [f32; 3], tex: [u32; 2]| {
        ModelPart::new(origin).rotated([-20.0, 0.0, 0.0]).add_box(
            tex,
            [-1.0, 0.0, 0.0],
            [2.0, 4.0, 5.0],
        )
    };
    let front_leg = |origin: [f32; 3], tex: [u32; 2]| {
        ModelPart::new(origin).rotated([-10.0, 0.0, 0.0]).add_box(
            tex,
            [-1.0, 0.0, -1.0],
            [2.0, 7.0, 2.0],
        )
    };

    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "left_hind_foot",
            ModelPart::new([3.0, 17.5, 3.7]).add_box([26, 24], [-1.0, 5.5, -3.7], [2.0, 1.0, 7.0]),
        )
        .child(
            "right_hind_foot",
            ModelPart::new([-3.0, 17.5, 3.7]).add_box([8, 24], [-1.0, 5.5, -3.7], [2.0, 1.0, 7.0]),
        )
        .child("left_haunch", haunch([3.0, 17.5, 3.7], [30, 15]))
        .child("right_haunch", haunch([-3.0, 17.5, 3.7], [16, 15]))
        .child(
            "body",
            ModelPart::new([0.0, 19.0, 8.0])
                .rotated([-20.0, 0.0, 0.0])
                .add_box([0, 0], [-3.0, -2.0, -10.0], [6.0, 5.0, 10.0]),
        )
        .child("left_front_leg", front_leg([3.0, 17.0, -1.0], [8, 15]))
        .child("right_front_leg", front_leg([-3.0, 17.0, -1.0], [0, 15]))
        .child(
            "head",
            ModelPart::new([0.0, 16.0, -1.0]).add_box([32, 0], [-2.5, -4.0, -5.0], [5.0, 4.0, 5.0]),
        )
        .child(
            "right_ear",
            ModelPart::new([0.0, 16.0, -1.0])
                .rotated([0.0, -15.0, 0.0])
                .add_box([52, 0], [-2.5, -9.0, -1.0], [2.0, 5.0, 1.0]),
        )
        .child(
            "left_ear",
            ModelPart::new([0.0, 16.0, -1.0])
                .rotated([0.0, 15.0, 0.0])
                .add_box([58, 0], [0.5, -9.0, -1.0], [2.0, 5.0, 1.0]),
        )
        .child(
            "tail",
            ModelPart::new([0.0, 20.0, 7.0])
                .rotated([-20.0, 0.0, 0.0])
                .add_box([52, 6], [-1.5, -1.5, 0.0], [3.0, 3.0, 2.0]),
        )
        .child(
            "nose",
            ModelPart::new([0.0, 16.0, -1.0]).add_box([32, 9], [-0.5, -2.5, -5.5], [1.0, 1.0, 1.0]),
        )
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `setupAnim` : tête/oreilles/nez sur lacet/tangage ; `jumpRotation` (phase
/// `limb_swing` ≈ complétion du saut) pilote les membres.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `jumpRotation = sin(getJumpCompletion(partial) · π)` : la complétion du
    // saut (0..1, `Rabbit.java` ligne 144) est approximée par la phase
    // `limb_swing` (écart documenté en tête de fichier).
    let jump_completion = p.limb_swing;
    let jump_rotation = (jump_completion * PI).sin();
    let pitch = p.head_pitch.to_radians();
    let yaw = p.head_yaw.to_radians();

    match name {
        "head" | "nose" => [pitch, yaw, 0.0],
        // `rightEar.yRot = nose.yRot − 0.2617994`, `leftEar` en positif.
        "right_ear" => [pitch, yaw - 0.261_799_4, 0.0],
        "left_ear" => [pitch, yaw + 0.261_799_4, 0.0],
        // `(jumpRotation · 50 − 21) · π/180` (haunch), `·50` (pieds),
        // `·−40 − 11` (pattes avant).
        "left_haunch" | "right_haunch" => {
            [(jump_rotation * 50.0 - 21.0).to_radians(), base[1], base[2]]
        }
        "left_hind_foot" | "right_hind_foot" => {
            [(jump_rotation * 50.0).to_radians(), base[1], base[2]]
        }
        "left_front_leg" | "right_front_leg" => [
            (jump_rotation * -40.0 - 11.0).to_radians(),
            base[1],
            base[2],
        ],
        // `body` (rotation −20°) et `tail` ne sont pas touchés par `setupAnim`.
        _ => base,
    }
}

/// `RabbitModel.setupAnim` avec la complétion de saut réelle.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let jump_rotation = (state.rabbit_jump_completion * PI).sin();
    let pitch = p.head_pitch.to_radians();
    let yaw = p.head_yaw.to_radians();
    let mut pose = PartPose::rotation_only(base);
    pose.rotation = match name {
        "head" | "nose" => [pitch, yaw, 0.0],
        "right_ear" => [pitch, yaw - 0.261_799_4, 0.0],
        "left_ear" => [pitch, yaw + 0.261_799_4, 0.0],
        "left_haunch" | "right_haunch" => {
            [(jump_rotation * 50.0 - 21.0).to_radians(), base[1], base[2]]
        }
        "left_hind_foot" | "right_hind_foot" => {
            [(jump_rotation * 50.0).to_radians(), base[1], base[2]]
        }
        "left_front_leg" | "right_front_leg" => [
            (jump_rotation * -40.0 - 11.0).to_radians(),
            base[1],
            base[2],
        ],
        _ => base,
    };
    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boîtes, pivots et rotations de `PartPose` exacts (`RabbitModel`
    /// lignes 56-67) : 12 cubes.
    #[test]
    fn boites_lapin_vanilla() {
        let m = build();
        assert_eq!(tex_size(), [64, 32]);

        let lf = m.get("left_hind_foot").unwrap();
        assert_eq!(lf.origin, [3.0, 17.5, 3.7]);
        assert_eq!(lf.cubes[0].tex_offs, [26, 24]);
        assert_eq!(lf.cubes[0].min, [-1.0, 5.5, -3.7]);
        assert_eq!(lf.cubes[0].max, [1.0, 6.5, 3.3]);
        let rf = m.get("right_hind_foot").unwrap();
        assert_eq!(rf.origin, [-3.0, 17.5, 3.7]);
        assert_eq!(rf.cubes[0].tex_offs, [8, 24]);

        for (name, origin, tex) in [
            ("left_haunch", [3.0, 17.5, 3.7], [30, 15]),
            ("right_haunch", [-3.0, 17.5, 3.7], [16, 15]),
        ] {
            let h = m.get(name).unwrap();
            assert_eq!(h.origin, origin, "{name}");
            assert_eq!(h.cubes[0].tex_offs, tex, "{name}");
            assert_eq!(h.cubes[0].max, [1.0, 4.0, 5.0]);
            assert!((h.rotation[0] + 20.0).abs() < 1e-4, "{name}");
        }

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 19.0, 8.0]);
        assert!((body.rotation[0] + 20.0).abs() < 1e-4);
        assert_eq!(body.cubes[0].tex_offs, [0, 0]);
        assert_eq!(body.cubes[0].min, [-3.0, -2.0, -10.0]);
        assert_eq!(body.cubes[0].max, [3.0, 3.0, 0.0]);

        for (name, origin, tex) in [
            ("left_front_leg", [3.0, 17.0, -1.0], [8, 15]),
            ("right_front_leg", [-3.0, 17.0, -1.0], [0, 15]),
        ] {
            let leg = m.get(name).unwrap();
            assert_eq!(leg.origin, origin, "{name}");
            assert_eq!(leg.cubes[0].tex_offs, tex, "{name}");
            assert_eq!(leg.cubes[0].max, [1.0, 7.0, 1.0]);
            assert!((leg.rotation[0] + 10.0).abs() < 1e-4, "{name}");
        }

        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 16.0, -1.0]);
        assert_eq!(head.cubes[0].tex_offs, [32, 0]);
        assert_eq!(head.cubes[0].max, [2.5, 0.0, 0.0]);
        let re = m.get("right_ear").unwrap();
        assert_eq!(re.cubes[0].tex_offs, [52, 0]);
        assert_eq!(re.cubes[0].min, [-2.5, -9.0, -1.0]);
        assert!((re.rotation[1] + 15.0).abs() < 1e-4);
        let le = m.get("left_ear").unwrap();
        assert_eq!(le.cubes[0].tex_offs, [58, 0]);
        assert_eq!(le.cubes[0].min, [0.5, -9.0, -1.0]);
        assert!((le.rotation[1] - 15.0).abs() < 1e-4);
        let tail = m.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, 20.0, 7.0]);
        assert_eq!(tail.cubes[0].tex_offs, [52, 6]);
        assert_eq!(tail.cubes[0].max, [1.5, 1.5, 2.0]);
        assert!((tail.rotation[0] + 20.0).abs() < 1e-4);
        let nose = m.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, 16.0, -1.0]);
        assert_eq!(nose.cubes[0].tex_offs, [32, 9]);
        assert_eq!(nose.cubes[0].max, [0.5, -1.5, -4.5]);
    }

    /// Saut : `jumpRotation = sin(π·completion)` — à la moitié du cycle le
    /// saut est maximal (`setupAnim` lignes 100-117).
    #[test]
    fn saut_du_lapin() {
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 20.0,
            head_pitch: 10.0,
        };
        // Tête/nez : lacet/tangage directs ; oreilles décalées de ±15°.
        let head = part_rotation("head", [0.0; 3], &idle);
        assert!((head[0] - 10.0f32.to_radians()).abs() < 1e-6);
        assert!((head[1] - 20.0f32.to_radians()).abs() < 1e-6);
        let nose = part_rotation("nose", [0.0; 3], &idle);
        assert_eq!(nose, head);
        let re = part_rotation("right_ear", [0.0; 3], &idle);
        assert!((re[1] - (20.0f32.to_radians() - 0.261_799_4)).abs() < 1e-6);
        let le = part_rotation("left_ear", [0.0; 3], &idle);
        assert!((le[1] - (20.0f32.to_radians() + 0.261_799_4)).abs() < 1e-6);

        // jump = sin(0) = 0 : haunch −21°, pieds 0, pattes avant −11°.
        assert!(
            (part_rotation("left_haunch", [0.0; 3], &idle)[0] + 21.0f32.to_radians()).abs() < 1e-6
        );
        assert!(
            (part_rotation("right_haunch", [0.0; 3], &idle)[0] + 21.0f32.to_radians()).abs() < 1e-6
        );
        assert!(part_rotation("left_hind_foot", [0.0; 3], &idle)[0].abs() < 1e-6);
        assert!(
            (part_rotation("left_front_leg", [0.0; 3], &idle)[0] + 11.0f32.to_radians()).abs()
                < 1e-6
        );

        // jump = sin(π/2) = 1 : haunch 29°, pieds 50°, pattes avant −51°.
        let hop = AnimParams {
            limb_swing: 0.5,
            ..idle
        };
        assert!(
            (part_rotation("left_haunch", [0.0; 3], &hop)[0] - 29.0f32.to_radians()).abs() < 1e-6
        );
        assert!(
            (part_rotation("right_hind_foot", [0.0; 3], &hop)[0] - 50.0f32.to_radians()).abs()
                < 1e-6
        );
        assert!(
            (part_rotation("right_front_leg", [0.0; 3], &hop)[0] + 51.0f32.to_radians()).abs()
                < 1e-6
        );

        // Bornes Vanilla sur un cycle : haunch ∈ [−21°, 29°], pieds ∈ [0°, 50°],
        // pattes avant ∈ [−51°, −11°].
        for i in 0..=100 {
            let p = AnimParams {
                limb_swing: i as f32 / 100.0,
                ..idle
            };
            let h = part_rotation("left_haunch", [0.0; 3], &p)[0].to_degrees();
            assert!(
                ((-21.0 - 1e-3)..=(29.0 + 1e-3)).contains(&h),
                "haunch = {h}"
            );
            let f = part_rotation("left_hind_foot", [0.0; 3], &p)[0].to_degrees();
            assert!(((-1e-3)..=(50.0 + 1e-3)).contains(&f), "pied = {f}");
            let l = part_rotation("left_front_leg", [0.0; 3], &p)[0].to_degrees();
            assert!(
                ((-51.0 - 1e-3)..=(-11.0 + 1e-3)).contains(&l),
                "patte = {l}"
            );
        }

        // `body` et `tail` gardent leur rotation de `PartPose`.
        assert_eq!(
            part_rotation("body", [-20.0, 0.0, 0.0], &hop),
            [-20.0, 0.0, 0.0]
        );
        assert_eq!(
            part_rotation("tail", [-20.0, 0.0, 0.0], &hop),
            [-20.0, 0.0, 0.0]
        );
    }

    /// `setupAnim` étendu : complétion de saut fournie par l'état.
    #[test]
    fn animation_lapin_saut_etat() {
        let p = AnimParams {
            limb_swing: 0.25,
            limb_swing_amount: 1.0,
            head_yaw: 15.0,
            head_pitch: -5.0,
        };
        let s = EntityAnimationState {
            rabbit_jump_completion: 0.5,
            ..EntityAnimationState::default()
        };
        let jump = (0.5 * PI).sin();
        let h = part_pose_ext("left_haunch", [0.0; 3], &p, &s);
        assert!((h.rotation[0] - (jump * 50.0 - 21.0).to_radians()).abs() < 1e-5);
        let foot = part_pose_ext("right_hind_foot", [0.0; 3], &p, &s);
        assert!((foot.rotation[0] - (jump * 50.0).to_radians()).abs() < 1e-5);
        let front = part_pose_ext("left_front_leg", [0.0; 3], &p, &s);
        assert!((front.rotation[0] - (jump * -40.0 - 11.0).to_radians()).abs() < 1e-5);
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] + 5.0f32.to_radians()).abs() < 1e-5);
        assert!((head.rotation[1] - 15.0f32.to_radians()).abs() < 1e-5);
        let ear = part_pose_ext("right_ear", [0.0; 3], &p, &s);
        assert!((ear.rotation[1] - (15.0f32.to_radians() - 0.2617994)).abs() < 1e-5);
        // Complétion 0 : haunch −21°, pieds 0°, pattes avant −11°.
        let rest = part_pose_ext("left_haunch", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((rest.rotation[0] + 21.0f32.to_radians()).abs() < 1e-5);
        let front_rest = part_pose_ext("right_front_leg", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((front_rest.rotation[0] + 11.0f32.to_radians()).abs() < 1e-5);
    }
}
