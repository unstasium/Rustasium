// render/entity/models/ocelot.rs - Famille `OcelotModel` (Java 1.20.1).
//
// MCP: `OcelotModel.createBodyMesh(CubeDeformation.NONE)`
// (`LayerDefinitions` : `layerdefinition9`, partagée par OCELOT **et** CAT,
// 64x32) :
//   head   pivot (0, 15, -9) :
//     texOffs(0, 0)   box(-2.5, -2, -3, 5, 4, 5)       (crâne, "main")
//     texOffs(0, 24)  box(-1.5, -0.001, -4, 3, 2, 2)    (museau, "nose")
//     texOffs(0, 10)  box(-2, -3, 0, 1, 1, 2)           (oreille, "ear1")
//     texOffs(6, 10)  box(1, -3, 0, 1, 1, 2)            (oreille, "ear2")
//   body   pivot (0, 12, -10) rot x=90°  texOffs(20, 0) box(-2, 3, -8, 4, 16, 6)
//   tail1  pivot (0, 15, 8) rot x=0.9 rad  texOffs(0, 15) box(-0.5, 0, 0, 1, 8, 1)
//   tail2  pivot (0, 20, 14)  texOffs(4, 15) box(-0.5, 0, 0, 1, 8, 1), gonflé -0.02
//   pattes (texOffs(8, 13) box(-1, 0, 1, 2, 6, 2)) :
//     left_hind_leg (1.1, 18, 5)     right_hind_leg (-1.1, 18, 5)
//   pattes avant (texOffs(40, 0) box(-1, 0, 0, 2, 10, 2)) :
//     left_front_leg (1.2, 14.1, -5) right_front_leg (-1.2, 14.1, -5)
//
// `OcelotModel.setupAnim` : tête (tangage + lacet) ; état 1 (marche, défaut
// sans état d'entité) : pattes opposées à amplitude 1.0 (pas 1.4) et
// `tail2.xRot = 1.7278761F + (π/4)·cos(limbSwing)·amount`. Les états 0 (crouch)
// et 2 (sprint) viennent de `prepareMobModel` : portés par [`part_pose_ext`]
// via `EntityAnimationState::crouching`/`sprinting` (positions et rotations de
// `prepareMobModel` + `setupAnim`). Le chemin historique `part_rotation` reste
// l'état 1.
use super::{clamp_head_yaw, swing, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// `OcelotModel.createBodyMesh(CubeDeformation.NONE)`.
pub fn build() -> ModelPart {
    let hind_leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([8, 13], [-1.0, 0.0, 1.0], [2.0, 6.0, 2.0])
    };
    let front_leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([40, 0], [-1.0, 0.0, 0.0], [2.0, 10.0, 2.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 15.0, -9.0])
                .add_box([0, 0], [-2.5, -2.0, -3.0], [5.0, 4.0, 5.0])
                .add_box([0, 24], [-1.5, -0.001, -4.0], [3.0, 2.0, 2.0])
                .add_box([0, 10], [-2.0, -3.0, 0.0], [1.0, 1.0, 2.0])
                .add_box([6, 10], [1.0, -3.0, 0.0], [1.0, 1.0, 2.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 12.0, -10.0])
                .rotated([FRAC_PI_2.to_degrees(), 0.0, 0.0])
                .add_box([20, 0], [-2.0, 3.0, -8.0], [4.0, 16.0, 6.0]),
        )
        .child(
            "tail1",
            ModelPart::new([0.0, 15.0, 8.0])
                .rotated([0.9_f32.to_degrees(), 0.0, 0.0])
                .add_box([0, 15], [-0.5, 0.0, 0.0], [1.0, 8.0, 1.0]),
        )
        .child(
            "tail2",
            ModelPart::new([0.0, 20.0, 14.0]).add_box_inflated(
                [4, 15],
                [-0.5, 0.0, 0.0],
                [1.0, 8.0, 1.0],
                -0.02,
            ),
        )
        .child("left_hind_leg", hind_leg([1.1, 18.0, 5.0]))
        .child("right_hind_leg", hind_leg([-1.1, 18.0, 5.0]))
        .child("left_front_leg", front_leg([1.2, 14.1, -5.0]))
        .child("right_front_leg", front_leg([-1.2, 14.1, -5.0]))
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (`setupAnim`, état 1 par défaut), à partir de la
/// rotation initiale du modèle (`base`, en degrés).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    // Vanilla : l'argument `Mth.cos(p_103148_)` est le `limbSwing` **brut** ;
    // le framework ne fournit que `phase = 0.6662·limbSwing (mod 2π)`
    // (`Mob::render_data`), d'où `limbSwing = phase / 0.6662`.
    let limb_swing = phase / 0.6662;

    match name {
        // `setupAnim` : `head.xRot = headPitch`, `head.yRot = netHeadYaw`.
        "head" => [pitch, yaw, 0.0],
        // État 1 : pattes opposées, amplitude `amount` (sans le facteur 1.4).
        "left_hind_leg" => [swing(phase, amount, 1.0), 0.0, 0.0],
        "right_hind_leg" => [swing(phase + PI, amount, 1.0), 0.0, 0.0],
        "left_front_leg" => [swing(phase + PI, amount, 1.0), 0.0, 0.0],
        "right_front_leg" => [swing(phase, amount, 1.0), 0.0, 0.0],
        // État 1 : `tail2.xRot = 1.7278761F + (π/4)·cos(limbSwing)·amount`.
        "tail2" => [1.7278761 + (PI / 4.0) * limb_swing.cos() * amount, 0.0, 0.0],
        // `body` (90°) et `tail1` (0.9 rad) gardent la pose du mesh.
        _ => base,
    }
}

/// Pose complète d'`OcelotModel.prepareMobModel` + `setupAnim` pour un état
/// `state_code` (0 = crouch, 1 = marche, 2 = sprint, 3 = assis, réservé au
/// chat) : positions absolues de `prepareMobModel` converties en décalages
/// par rapport aux pivots de `createBodyMesh`.
pub(crate) fn base_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state_code: i32,
    _state: &EntityAnimationState,
) -> PartPose {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let limb_swing = phase / 0.6662;
    let mut pose = PartPose::rotation_only(base);

    // `prepareMobModel` : positions par défaut (identiques aux pivots du mesh),
    // puis branches crouch/sprint.
    match state_code {
        0 => match name {
            "body" => pose.offset = [0.0, 1.0, 0.0],
            "head" => pose.offset = [0.0, 2.0, 0.0],
            "tail1" => pose.offset = [0.0, 1.0, 0.0],
            "tail2" => pose.offset = [0.0, -4.0, 2.0],
            _ => {}
        },
        2 => {
            if name == "tail2" {
                pose.offset = [0.0, -5.0, 2.0];
            }
        }
        _ => {}
    }
    if state_code == 0 || state_code == 2 {
        if name == "tail1" {
            pose.rotation[0] = FRAC_PI_2;
        }
    } else if name == "tail1" {
        pose.rotation[0] = 0.9;
    }

    // `setupAnim`.
    match name {
        "head" => pose.rotation = [pitch, yaw, 0.0],
        "body" => {
            if state_code != 3 {
                pose.rotation[0] = FRAC_PI_2;
            }
        }
        "left_hind_leg" | "right_hind_leg" | "left_front_leg" | "right_front_leg" => {
            if state_code != 3 {
                let x = if state_code == 2 {
                    match name {
                        "left_hind_leg" => (phase).cos() * amount,
                        "right_hind_leg" => (phase + 0.3).cos() * amount,
                        "left_front_leg" => (phase + PI + 0.3).cos() * amount,
                        _ => (phase + PI).cos() * amount,
                    }
                } else {
                    match name {
                        "left_hind_leg" | "right_front_leg" => (phase).cos() * amount,
                        _ => (phase + PI).cos() * amount,
                    }
                };
                pose.rotation = [x, 0.0, 0.0];
            }
        }
        "tail2" => {
            if state_code == 2 {
                pose.rotation[0] =
                    1.7278761 + (PI / 10.0) * limb_swing.cos() * amount;
            } else if state_code == 1 {
                pose.rotation[0] =
                    1.7278761 + (PI / 4.0) * limb_swing.cos() * amount;
            } else if state_code == 0 {
                pose.rotation[0] =
                    1.7278761 + 0.47123894 * limb_swing.cos() * amount;
            }
        }
        _ => {}
    }
    pose
}

/// `OcelotModel.prepareMobModel` + `setupAnim` avec les états d'entité
/// (`isCrouching` → état 0, sinon `isSprinting` → état 2, sinon état 1).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let code = if state.crouching {
        0
    } else if state.sprinting {
        2
    } else {
        1
    };
    base_pose_ext(name, base, p, code, state)
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    super::apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 11 cubes : tête 4 (crâne + museau + 2 oreilles), corps 1, 2 queues,
    /// 4 pattes — comptes de `createBodyMesh`.
    #[test]
    fn boites_ocelot_vanilla() {
        let m = build();
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes.len(), 4);
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-2.5, -2.0, -3.0]);
        assert_eq!(head.cubes[0].max, [2.5, 2.0, 2.0]);
        assert_eq!(head.cubes[1].tex_offs, [0, 24]);
        assert_eq!(head.cubes[1].min, [-1.5, -0.001, -4.0]);
        assert_eq!(head.cubes[2].tex_offs, [0, 10]);
        assert_eq!(head.cubes[2].min, [-2.0, -3.0, 0.0]);
        assert_eq!(head.cubes[3].tex_offs, [6, 10]);
        assert_eq!(head.cubes[3].min, [1.0, -3.0, 0.0]);
        assert_eq!(m.get("body").unwrap().cubes[0].tex_offs, [20, 0]);
        assert_eq!(m.get("tail1").unwrap().cubes[0].tex_offs, [0, 15]);
        let tail2 = m.get("tail2").unwrap().cubes[0].clone();
        assert_eq!(tail2.tex_offs, [4, 15]);
        assert_eq!(tail2.inflate, -0.02);
        assert_eq!(
            m.get("left_hind_leg").unwrap().cubes[0].max,
            [1.0, 6.0, 3.0]
        );
        assert_eq!(
            m.get("right_front_leg").unwrap().cubes[0].max,
            [1.0, 10.0, 2.0]
        );
        let total: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>();
        assert_eq!(total, 11);
    }

    /// Pivots et rotations exacts (`PartPose`).
    #[test]
    fn pivots_ocelot_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().origin, [0.0, 15.0, -9.0]);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 12.0, -10.0]);
        assert_eq!(m.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        assert_eq!(m.get("tail1").unwrap().origin, [0.0, 15.0, 8.0]);
        // `0.9F` rad ≈ 51.566°.
        assert!((m.get("tail1").unwrap().rotation[0] - 51.566196).abs() < 1e-4);
        assert_eq!(m.get("tail2").unwrap().origin, [0.0, 20.0, 14.0]);
        for (name, origin) in [
            ("left_hind_leg", [1.1, 18.0, 5.0]),
            ("right_hind_leg", [-1.1, 18.0, 5.0]),
            ("left_front_leg", [1.2, 14.1, -5.0]),
            ("right_front_leg", [-1.2, 14.1, -5.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
        }
    }

    /// Animation (état 1) : pattes à amplitude 1.0, queue dans ±π/4.
    #[test]
    fn animation_ocelot_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: -30.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() + 30.0).abs() < 1e-4);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-4);
        // Amplitude 1.0 : `cos(π)·amount` = −1 (pas −1.4).
        assert!((part_rotation("left_hind_leg", [0.0; 3], &p)[0] + 1.0).abs() < 1e-5);
        assert!((part_rotation("right_hind_leg", [0.0; 3], &p)[0] - 1.0).abs() < 1e-5);
        assert!((part_rotation("left_front_leg", [0.0; 3], &p)[0] - 1.0).abs() < 1e-5);
        assert!((part_rotation("right_front_leg", [0.0; 3], &p)[0] + 1.0).abs() < 1e-5);
        // Queue : `1.7278761F ± π/4·amount`.
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let tail = part_rotation("tail2", [0.0; 3], &idle)[0];
        assert!((tail - (1.7278761 + PI / 4.0)).abs() < 1e-5);
        let wag = AnimParams {
            limb_swing_amount: 1.0,
            ..p
        };
        let tail = part_rotation("tail2", [0.0; 3], &wag)[0];
        assert!((tail - 1.7278761).abs() <= PI / 4.0 + 1e-5);
        // Corps et `tail1` conservent la pose du mesh.
        assert_eq!(
            part_rotation("body", [90.0, 0.0, 0.0], &p),
            [90.0, 0.0, 0.0]
        );
        assert_eq!(
            part_rotation("tail1", [51.566196, 0.0, 0.0], &p),
            [51.566196, 0.0, 0.0]
        );
    }

    /// États `prepareMobModel` d'ocelot : crouch (0) et sprint (2).
    #[test]
    fn animation_ocelot_crouch_sprint() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let crouch = EntityAnimationState {
            crouching: true,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [FRAC_PI_2, 0.0, 0.0], &p, &crouch);
        assert_eq!(body.offset, [0.0, 1.0, 0.0]);
        assert_eq!(part_pose_ext("head", [0.0; 3], &p, &crouch).offset, [0.0, 2.0, 0.0]);
        assert_eq!(part_pose_ext("tail1", [0.0; 3], &p, &crouch).offset, [0.0, 1.0, 0.0]);
        let tail1 = part_pose_ext("tail1", [0.0; 3], &p, &crouch);
        assert!((tail1.rotation[0] - FRAC_PI_2).abs() < 1e-6);
        let tail2 = part_pose_ext("tail2", [0.0; 3], &p, &crouch);
        assert_eq!(tail2.offset, [0.0, -4.0, 2.0]);
        // Crouch : `tail2.xRot = 1.7278761 + 0.47123894·cos(limbSwing)`.
        assert!((tail2.rotation[0] - (1.7278761 + 0.47123894)).abs() < 1e-4);

        let sprint = EntityAnimationState {
            sprinting: true,
            ..EntityAnimationState::default()
        };
        let tail2 = part_pose_ext("tail2", [0.0; 3], &p, &sprint);
        assert_eq!(tail2.offset, [0.0, -5.0, 2.0]);
        assert!((tail2.rotation[0] - (1.7278761 + PI / 10.0)).abs() < 1e-4);
        // Sprint : déphasage +0.3 sur pattes arrière droite / avant gauche.
        let rh = part_pose_ext("right_hind_leg", [0.0; 3], &p, &sprint);
        assert!((rh.rotation[0] - 0.3f32.cos()).abs() < 1e-5);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &sprint);
        assert!((lf.rotation[0] - (PI + 0.3).cos()).abs() < 1e-5);
        let lh = part_pose_ext("left_hind_leg", [0.0; 3], &p, &sprint);
        assert!((lh.rotation[0] - 1.0).abs() < 1e-5);
        // État par défaut (marche) : pas de décalage, queue π/4.
        let walk = part_pose_ext("tail2", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(walk.offset, [0.0; 3]);
        assert!((walk.rotation[0] - (1.7278761 + PI / 4.0)).abs() < 1e-4);
    }
}
