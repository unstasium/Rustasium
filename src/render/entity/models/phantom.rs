// render/entity/models/phantom.rs - Famille `PhantomModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.PhantomModel.createBodyLayer`
// (`LayerDefinitions.PHANTOM`, `LayerDefinition.create(mesh, 64, 64)`) :
//
//   body             texOffs(0, 8)   box(-3, -2, -8, 5, 3, 9)   pivot ZERO, rot x=−0.1
//   tail_base        texOffs(3, 20)  box(-2, 0, 0, 3, 2, 6)      pivot (0, −2, 1)
//   tail_tip         texOffs(4, 29)  box(-1, 0, 0, 1, 1, 6)      pivot (0, 0.5, 6)
//   left_wing_base   texOffs(23, 12) box(0, 0, 0, 6, 2, 9)       pivot (2, −2, −8),  rot z=0.1
//   left_wing_tip    texOffs(16, 24) box(0, 0, 0, 13, 1, 9)      pivot (6, 0, 0),    rot z=0.1
//   right_wing_base  texOffs(23, 12) mirroir box(-6, 0, 0, 6, 2, 9)  pivot (−3, −2, −8), rot z=−0.1
//   right_wing_tip   texOffs(16, 24) mirroir box(-13, 0, 0, 13, 1, 9) pivot (−6, 0, 0),   rot z=−0.1
//   head             texOffs(0, 0)   box(-4, -2, -5, 7, 3, 5)    pivot (0, 1, −7), rot x=0.2
//
// `setupAnim` : battement d'ailes et queue pilotés par
// `f = (uniqueFlapTickOffset + ageInTicks) × 7.448451 × π/180` — porté par
// [`part_pose_ext`] via `EntityAnimationState::age_in_ticks` et
// `phantom_flap_tick_offset` ; le chemin `part_rotation` garde la pose de repos.
use super::{apply_pose, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};

/// `PhantomModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let body = ModelPart::new([0.0, 0.0, 0.0])
        .rotated([(-0.1f32).to_degrees(), 0.0, 0.0])
        .add_box([0, 8], [-3.0, -2.0, -8.0], [5.0, 3.0, 9.0])
        .child(
            "tail_base",
            ModelPart::new([0.0, -2.0, 1.0])
                .add_box([3, 20], [-2.0, 0.0, 0.0], [3.0, 2.0, 6.0])
                .child(
                    "tail_tip",
                    ModelPart::new([0.0, 0.5, 6.0]).add_box(
                        [4, 29],
                        [-1.0, 0.0, 0.0],
                        [1.0, 1.0, 6.0],
                    ),
                ),
        )
        .child(
            "left_wing_base",
            ModelPart::new([2.0, -2.0, -8.0])
                .rotated([0.0, 0.0, 0.1f32.to_degrees()])
                .add_box([23, 12], [0.0, 0.0, 0.0], [6.0, 2.0, 9.0])
                .child(
                    "left_wing_tip",
                    ModelPart::new([6.0, 0.0, 0.0])
                        .rotated([0.0, 0.0, 0.1f32.to_degrees()])
                        .add_box([16, 24], [0.0, 0.0, 0.0], [13.0, 1.0, 9.0]),
                ),
        )
        .child(
            "right_wing_base",
            ModelPart::new([-3.0, -2.0, -8.0])
                .rotated([0.0, 0.0, (-0.1f32).to_degrees()])
                .add_box_mirrored([23, 12], [-6.0, 0.0, 0.0], [6.0, 2.0, 9.0])
                .child(
                    "right_wing_tip",
                    ModelPart::new([-6.0, 0.0, 0.0])
                        .rotated([0.0, 0.0, (-0.1f32).to_degrees()])
                        .add_box_mirrored([16, 24], [-13.0, 0.0, 0.0], [13.0, 1.0, 9.0]),
                ),
        )
        .child(
            "head",
            ModelPart::new([0.0, 1.0, -7.0])
                .rotated([0.2f32.to_degrees(), 0.0, 0.0])
                .add_box([0, 0], [-4.0, -2.0, -5.0], [7.0, 3.0, 5.0]),
        );
    ModelPart::new([0.0, 0.0, 0.0]).child("body", body)
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (chemin historique `PhantomModel.setupAnim` sans
/// état) : le battement dépend de l'âge (`uniqueFlapTickOffset + ageInTicks`),
/// absent d'`AnimParams` → pose de repos (`base`). Le battement complet est
/// porté par [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let _ = (name, p);
    base
}

/// `PhantomModel.setupAnim` complet (battement d'ailes + queue).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    _p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let f = (state.phantom_flap_tick_offset + state.age_in_ticks)
        * 7.448451
        * (std::f32::consts::PI / 180.0);
    let wing_rot = (f.cos() * 16.0).to_radians();
    let tail_rot = -(5.0 + (f * 2.0).cos() * 5.0).to_radians();
    let mut pose = PartPose::rotation_only(base);
    match name {
        "left_wing_base" | "left_wing_tip" => pose.rotation[2] = wing_rot,
        "right_wing_base" | "right_wing_tip" => pose.rotation[2] = -wing_rot,
        "tail_base" | "tail_tip" => pose.rotation[0] = tail_rot,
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
    use std::f32::consts::PI;

    /// 8 cubes : corps, queue (base + pointe), 2 × (base + pointe d'aile), tête.
    #[test]
    fn boites_phantom_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 1);
        let body = m.get("body").unwrap();
        assert_eq!(body.cubes.len(), 1);
        assert_eq!(body.origin, [0.0, 0.0, 0.0]);
        assert_eq!(body.cubes[0].min, [-3.0, -2.0, -8.0]);
        assert_eq!(body.cubes[0].max, [2.0, 1.0, 1.0]);
        // Rotations initiales du `PartPose` (degrés) : corps −0.1 rad, ailes ±0.1 rad.
        assert!((body.rotation[0] - (-0.1f32).to_degrees()).abs() < 1e-5);
        let tail_base = body.get("tail_base").unwrap();
        assert_eq!(tail_base.origin, [0.0, -2.0, 1.0]);
        assert_eq!(tail_base.cubes[0].tex_offs, [3, 20]);
        let tail_tip = tail_base.get("tail_tip").unwrap();
        assert_eq!(tail_tip.origin, [0.0, 0.5, 6.0]);
        assert_eq!(tail_tip.cubes[0].max, [0.0, 1.0, 6.0]);
        let lwb = body.get("left_wing_base").unwrap();
        assert_eq!(lwb.origin, [2.0, -2.0, -8.0]);
        assert!((lwb.rotation[2] - 0.1f32.to_degrees()).abs() < 1e-5);
        assert!(!lwb.cubes[0].mirror);
        let lwt = lwb.get("left_wing_tip").unwrap();
        assert_eq!(lwt.origin, [6.0, 0.0, 0.0]);
        assert_eq!(lwt.cubes[0].max, [13.0, 1.0, 9.0]);
        let rwb = body.get("right_wing_base").unwrap();
        assert_eq!(rwb.origin, [-3.0, -2.0, -8.0]);
        assert!(
            rwb.cubes[0].mirror,
            "aile droite : CubeListBuilder.mirror()"
        );
        assert_eq!(rwb.cubes[0].min, [-6.0, 0.0, 0.0]);
        assert!((rwb.rotation[2] - (-0.1f32).to_degrees()).abs() < 1e-5);
        assert!(rwb.get("right_wing_tip").unwrap().cubes[0].mirror);
        let head = body.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 1.0, -7.0]);
        assert_eq!(head.cubes[0].min, [-4.0, -2.0, -5.0]);
        assert!((head.rotation[0] - 0.2f32.to_degrees()).abs() < 1e-5);
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_phantom() {
        assert_eq!(tex_size(), [64, 64]);
    }

    /// `setupAnim` (battement) dépend de l'âge : pose de repos, bornes Vanilla
    /// des rotations initiales respectées.
    #[test]
    fn animation_phantom_au_repos() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        for name in [
            "body",
            "tail_base",
            "tail_tip",
            "left_wing_base",
            "left_wing_tip",
            "right_wing_base",
            "right_wing_tip",
            "head",
        ] {
            let r = part_rotation(name, [0.1, 0.2, 0.3], &p);
            assert_eq!(r, [0.1, 0.2, 0.3], "{}", name);
        }
        // Bornes Vanilla du battement (±16° d'ailes, −10°..0° de queue) : la pose
        // de repos (PartPose) y est incluse.
        let m = build();
        let body = m.get("body").unwrap();
        let wing = body.get("left_wing_base").unwrap().rotation[2].to_radians();
        assert!(wing.abs() <= 16.0f32.to_radians());
        let tail = body.get("tail_base").unwrap().rotation[0].to_radians();
        assert!(tail.abs() <= 10.0f32.to_radians());
    }

    /// `setupAnim` étendu : battement d'ailes et queue par âge + offset.
    #[test]
    fn animation_phantom_age() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 4.0,
            phantom_flap_tick_offset: 3.0,
            ..EntityAnimationState::default()
        };
        let f = (3.0 + 4.0) * 7.448451 * (PI / 180.0);
        let wing = (f.cos() * 16.0f32).to_radians();
        let tail = -(5.0 + (f * 2.0).cos() * 5.0).to_radians();
        let lwb = part_pose_ext("left_wing_base", [0.0; 3], &p, &s);
        let lwt = part_pose_ext("left_wing_tip", [0.0; 3], &p, &s);
        assert!((lwb.rotation[2] - wing).abs() < 1e-6);
        assert!((lwt.rotation[2] - wing).abs() < 1e-6);
        let rwb = part_pose_ext("right_wing_base", [0.0; 3], &p, &s);
        assert!((rwb.rotation[2] + wing).abs() < 1e-6);
        let tb = part_pose_ext("tail_base", [0.0; 3], &p, &s);
        let tt = part_pose_ext("tail_tip", [0.0; 3], &p, &s);
        assert!((tb.rotation[0] - tail).abs() < 1e-6);
        assert!((tt.rotation[0] - tail).abs() < 1e-6);
        // Corps et tête conservent leur pose de mesh.
        assert_eq!(part_pose_ext("body", [0.1, 0.2, 0.3], &p, &s).rotation, [0.1, 0.2, 0.3]);
        assert_eq!(part_pose_ext("head", [0.1, 0.2, 0.3], &p, &s).rotation, [0.1, 0.2, 0.3]);
        // Aux âges multiples de 42.96°? f=0 (offset 0, âge 0) : aile 16°, queue −10°.
        let zero = part_pose_ext("left_wing_base", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((zero.rotation[2] - 16.0f32.to_radians()).abs() < 1e-6);
        let tail0 = part_pose_ext("tail_base", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((tail0.rotation[0] + 10.0f32.to_radians()).abs() < 1e-6);
    }
}
