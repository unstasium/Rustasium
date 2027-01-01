// render/entity/models/chicken.rs - Famille `ChickenModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.ChickenModel.createBodyLayer`
// (`LayerDefinitions.CHICKEN`, texture 64x32) — kinds `ModelKind::Chicken`.
//
//   head       texOffs(0, 0)   box(-2,-6,-2, 4,6,3)  pivot ( 0, 15, -4)
//   beak       texOffs(14, 0)  box(-2,-4,-4, 4,2,2)  pivot ( 0, 15, -4)
//   red_thing  texOffs(14, 4)  box(-1,-2,-3, 2,2,2)  pivot ( 0, 15, -4)
//   body       texOffs(0, 9)   box(-3,-4,-3, 6,8,6)  pivot ( 0, 16,  0) rot x=π/2
//   right_leg  texOffs(26, 0)  box(-1, 0,-3, 3,5,3)  pivot (-2, 19,  1)
//   left_leg   texOffs(26, 0)  box(-1, 0,-3, 3,5,3)  pivot ( 1, 19,  1)
//   right_wing texOffs(24, 13) box( 0, 0,-3, 1,4,6)  pivot (-4, 13,  0)
//   left_wing  texOffs(24, 13) box(-1, 0,-3, 1,4,6)  pivot ( 4, 13,  0)
//
// `ChickenModel.setupAnim` : tête (tangage + lacet, lacet direct par
// convention du registre), bec et crête copiés sur la tête, pattes opposées
// (`cos(limbSwing * 0.6662F) * 1.4F * limbSwingAmount`), ailes
// `zRot = ±pAgeInTicks`. Pour un poulet, `LivingEntityRenderer.render` passe
// `ChickenRenderer.getBob` comme `pAgeInTicks` (`(sin(flap) + 1) * flapSpeed`,
// borné à [0, 2] et nul au sol), porté par `state.chicken_bob`.
use super::{apply_pose, clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `ChickenModel.createBodyLayer` : 8 boîtes (head, beak, red_thing, body,
/// right_leg, left_leg, right_wing, left_wing).
pub fn build() -> ModelPart {
    let head_pose = || ModelPart::new([0.0, 15.0, -4.0]);
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([26, 0], [-1.0, 0.0, -3.0], [3.0, 5.0, 3.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            head_pose().add_box([0, 0], [-2.0, -6.0, -2.0], [4.0, 6.0, 3.0]),
        )
        .child(
            "beak",
            head_pose().add_box([14, 0], [-2.0, -4.0, -4.0], [4.0, 2.0, 2.0]),
        )
        .child(
            "red_thing",
            head_pose().add_box([14, 4], [-1.0, -2.0, -3.0], [2.0, 2.0, 2.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 16.0, 0.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box([0, 9], [-3.0, -4.0, -3.0], [6.0, 8.0, 6.0]),
        )
        .child("right_leg", leg([-2.0, 19.0, 1.0]))
        .child("left_leg", leg([1.0, 19.0, 1.0]))
        .child(
            "right_wing",
            ModelPart::new([-4.0, 13.0, 0.0]).add_box([24, 13], [0.0, 0.0, -3.0], [1.0, 4.0, 6.0]),
        )
        .child(
            "left_wing",
            ModelPart::new([4.0, 13.0, 0.0]).add_box([24, 13], [-1.0, 0.0, -3.0], [1.0, 4.0, 6.0]),
        )
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (`ChickenModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
///
/// - `head` : `xRot = headPitch`, `yRot = netHeadYaw` (lacet direct) ;
/// - `beak`/`red_thing` : copies de la tête (mêmes pivots) ;
/// - `right_leg`/`left_leg` : `cos(phase) * 1.4 * amount` opposées ;
/// - `right_wing`/`left_wing` : rotation de base ici ; l'angle
///   `zRot = ±chicken_bob` (dérivé de `ChickenRenderer.getBob`) est appliqué
///   par [`part_pose_ext`].
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let head = [
        p.head_pitch.to_radians(),
        clamp_head_yaw(p.head_yaw).to_radians(),
        0.0,
    ];

    match name {
        "head" | "beak" | "red_thing" => head,
        "right_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "left_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        _ => base,
    }
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

/// `ChickenModel.setupAnim` pour un poulet : `ChickenRenderer.getBob(entity,
/// partialTick)` est passé comme `pAgeInTicks` par `LivingEntityRenderer.render` :
/// `rightWing.zRot = bob`, `leftWing.zRot = -bob` (radians).
///
/// MCP: `ChickenRenderer.getBob` (`(Mth.sin(lerp(oFlap, flap)) + 1) *
/// lerp(oFlapSpeed, flapSpeed)`), `ChickenModel.setupAnim`
/// (`this.rightWing.zRot = p_102395_`, `this.leftWing.zRot = -p_102395_`).
/// L'angle reste borné à [0, 2] rad et vaut 0 au repos au sol (pas de rotation
/// continue avec `tickCount`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    match name {
        "right_wing" => pose.rotation[2] = state.chicken_bob,
        "left_wing" => pose.rotation[2] = -state.chicken_bob,
        _ => {}
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> AnimParams {
        AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }
    }

    /// `ChickenModel.setupAnim` : `rightWing.zRot = bob`,
    /// `leftWing.zRot = −bob`, où `bob = ChickenRenderer.getBob` (0..2) ;
    /// l'âge (`tickCount`) ne fait pas tourner les ailes.
    #[test]
    fn ailes_portees_par_le_bob_borne_et_repos() {
        let p = params();
        let state = EntityAnimationState {
            age_in_ticks: 10_000.0,
            chicken_bob: 0.7,
            ..EntityAnimationState::default()
        };
        let right = part_pose_ext("right_wing", [0.0; 3], &p, &state);
        let left = part_pose_ext("left_wing", [0.0; 3], &p, &state);
        assert!((right.rotation[2] - 0.7).abs() < 1e-6);
        assert!((left.rotation[2] + 0.7).abs() < 1e-6);
        // Au repos (getBob = 0, même avec un âge énorme) : ailes à 0.
        let idle = part_pose_ext(
            "right_wing",
            [0.0; 3],
            &p,
            &EntityAnimationState {
                age_in_ticks: 100_000.0,
                ..EntityAnimationState::default()
            },
        );
        assert_eq!(idle.rotation[2], 0.0);
        // Bob maximal getBob = (sin(flap) + 1) * flapSpeed ≤ 2 rad.
        let max = part_pose_ext(
            "left_wing",
            [0.0; 3],
            &p,
            &EntityAnimationState {
                chicken_bob: 2.0,
                ..EntityAnimationState::default()
            },
        );
        assert_eq!(max.rotation[2], -2.0);
    }

    /// 8 boîtes, une par partie, aux `texOffs`/pivots de `createBodyLayer`.
    #[test]
    fn boites_poulet_vanilla() {
        let m = build();
        let cubes: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum();
        assert_eq!(m.children.len(), 8, "8 parties");
        assert_eq!(cubes, 8, "8 boîtes");

        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 15.0, -4.0]);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-2.0, -6.0, -2.0]);
        assert_eq!(head.cubes[0].max, [2.0, 0.0, 1.0]);

        let beak = m.get("beak").unwrap();
        assert_eq!(beak.origin, [0.0, 15.0, -4.0]);
        assert_eq!(beak.cubes[0].tex_offs, [14, 0]);
        assert_eq!(beak.cubes[0].min, [-2.0, -4.0, -4.0]);
        assert_eq!(beak.cubes[0].max, [2.0, -2.0, -2.0]);

        let red = m.get("red_thing").unwrap();
        assert_eq!(red.origin, [0.0, 15.0, -4.0]);
        assert_eq!(red.cubes[0].tex_offs, [14, 4]);
        assert_eq!(red.cubes[0].min, [-1.0, -2.0, -3.0]);
        assert_eq!(red.cubes[0].max, [1.0, 0.0, -1.0]);

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 16.0, 0.0]);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 9]);
        assert_eq!(body.cubes[0].min, [-3.0, -4.0, -3.0]);
        assert_eq!(body.cubes[0].max, [3.0, 4.0, 3.0]);

        assert_eq!(m.get("right_leg").unwrap().origin, [-2.0, 19.0, 1.0]);
        assert_eq!(m.get("left_leg").unwrap().origin, [1.0, 19.0, 1.0]);
        assert_eq!(m.get("right_leg").unwrap().cubes[0].tex_offs, [26, 0]);
        assert_eq!(m.get("right_leg").unwrap().cubes[0].max, [2.0, 5.0, 0.0]);
        assert_eq!(m.get("left_leg").unwrap().cubes[0].max, [2.0, 5.0, 0.0]);

        assert_eq!(m.get("right_wing").unwrap().origin, [-4.0, 13.0, 0.0]);
        assert_eq!(m.get("right_wing").unwrap().cubes[0].min, [0.0, 0.0, -3.0]);
        assert_eq!(m.get("right_wing").unwrap().cubes[0].max, [1.0, 4.0, 3.0]);
        assert_eq!(m.get("left_wing").unwrap().origin, [4.0, 13.0, 0.0]);
        assert_eq!(m.get("left_wing").unwrap().cubes[0].min, [-1.0, 0.0, -3.0]);
        assert_eq!(m.get("left_wing").unwrap().cubes[0].max, [0.0, 4.0, 3.0]);
    }

    /// `LayerDefinition.create(mesh, 64, 32)`.
    #[test]
    fn texture_64x32() {
        assert_eq!(tex_size(), [64, 32]);
    }

    /// `setupAnim` : bec/crête copient la tête, pattes opposées (`cos(π) = -1`),
    /// lacet direct ; les ailes dépendent de l'âge (`part_pose_ext`).
    #[test]
    fn animation_tete_copiee_et_pattes_opposees() {
        let p = AnimParams {
            head_yaw: 30.0,
            head_pitch: -20.0,
            ..params()
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0] - (-20.0f32).to_radians()).abs() < 1e-6);
        assert!((head[1] - 30.0f32.to_radians()).abs() < 1e-6);
        assert_eq!(part_rotation("beak", [0.0; 3], &p), head);
        assert_eq!(part_rotation("red_thing", [0.0; 3], &p), head);

        let right = part_rotation("right_leg", [0.0; 3], &p)[0];
        let left = part_rotation("left_leg", [0.0; 3], &p)[0];
        assert!((right - LEG_SWING).abs() < 1e-5, "droite = {right}");
        assert!((left + LEG_SWING).abs() < 1e-5, "gauche = {left}");

        // Quart de cycle : `cos(π/2) = 0` → pattes au repos.
        let quarter = AnimParams {
            limb_swing: 0.25,
            ..p
        };
        assert!(part_rotation("right_leg", [0.0; 3], &quarter)[0].abs() < 1e-5);
        assert!(part_rotation("left_leg", [0.0; 3], &quarter)[0].abs() < 1e-5);

        // Lacet lacet direct (convention du registre).
        let clamped = AnimParams {
            head_yaw: 200.0,
            ..p
        };
        assert!(
            (part_rotation("head", [0.0; 3], &clamped)[1].to_degrees() - 200.0).abs() < 1e-3
        );

        // Ailes : le chemin historique sans âge garde `base` (`zRot =
        // ±ageInTicks` est porté par `part_pose_ext`).
        assert_eq!(
            part_rotation("right_wing", [0.1, 0.2, 0.3], &p),
            [0.1, 0.2, 0.3]
        );
        assert_eq!(
            part_rotation("left_wing", [0.4, 0.5, 0.6], &p),
            [0.4, 0.5, 0.6]
        );
    }

    /// `animate` applique `part_rotation` à un clone (le corps garde son x=90°).
    #[test]
    fn animate_mute_le_clone() {
        let mut m = build();
        animate(&mut m, &params());
        assert_eq!(m.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        assert!((m.get("right_leg").unwrap().rotation[0] - LEG_SWING.to_degrees()).abs() < 1e-5);
        assert!((m.get("left_leg").unwrap().rotation[0] + LEG_SWING.to_degrees()).abs() < 1e-5);
    }
}
