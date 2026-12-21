// render/entity/models/wolf.rs - Famille `WolfModel` (Java 1.20.1).
//
// MCP: `WolfModel.createBodyLayer()` (`LayerDefinitions.WOLF`, 64x32) :
//   head       pivot (-1, 13.5, -7) — vide, porte `real_head` :
//     texOffs(0, 0)   box(-2, -3, -2, 6, 6, 4)       (crâne)
//     texOffs(16, 14) box(-2, -5, 0, 2, 2, 1)        (oreille droite)
//     texOffs(16, 14) box(2, -5, 0, 2, 2, 1)         (oreille gauche)
//     texOffs(0, 10)  box(-0.5, -0.001, -5, 3, 3, 4) (museau)
//   body       pivot (0, 14, 2)   rot x=90°  texOffs(18, 14) box(-3, -2, -3, 6, 9, 6)
//   upper_body pivot (-1, 14, -3) rot x=90°  texOffs(21, 0)  box(-3, -3, -3, 8, 6, 7)
//   pattes     texOffs(0, 18) box(0, 0, -1, 2, 8, 2) :
//     right_hind_leg (-2.5, 16, 7)   left_hind_leg (0.5, 16, 7)
//     right_front_leg(-2.5, 16, -4)  left_front_leg(0.5, 16, -4)
//   tail       pivot (-1, 12, 8) rot x=π/5 — porte `real_tail` :
//     texOffs(9, 18) box(0, 0, -1, 2, 8, 2)
//
// `WolfModel.setupAnim` : tête (tangage + lacet) ; `tail.xRot = ageInTicks`.
// La marche (`prepareMobModel`) balance les 4 pattes et `tail.yRot` (loup
// non-angry) ; l'assise (`isInSittingPose`) et l'angry (`isAngry`) sont portés
// par [`part_pose_ext`] via `EntityAnimationState::sitting`/`angry`.
use super::{clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// `WolfModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([0, 18], [0.0, 0.0, -1.0], [2.0, 8.0, 2.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([-1.0, 13.5, -7.0]).child(
                "real_head",
                ModelPart::new([0.0, 0.0, 0.0])
                    .add_box([0, 0], [-2.0, -3.0, -2.0], [6.0, 6.0, 4.0])
                    .add_box([16, 14], [-2.0, -5.0, 0.0], [2.0, 2.0, 1.0])
                    .add_box([16, 14], [2.0, -5.0, 0.0], [2.0, 2.0, 1.0])
                    .add_box([0, 10], [-0.5, -0.001, -5.0], [3.0, 3.0, 4.0]),
            ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 14.0, 2.0])
                .rotated([FRAC_PI_2.to_degrees(), 0.0, 0.0])
                .add_box([18, 14], [-3.0, -2.0, -3.0], [6.0, 9.0, 6.0]),
        )
        .child(
            "upper_body",
            ModelPart::new([-1.0, 14.0, -3.0])
                .rotated([FRAC_PI_2.to_degrees(), 0.0, 0.0])
                .add_box([21, 0], [-3.0, -3.0, -3.0], [8.0, 6.0, 7.0]),
        )
        .child("right_hind_leg", leg([-2.5, 16.0, 7.0]))
        .child("left_hind_leg", leg([0.5, 16.0, 7.0]))
        .child("right_front_leg", leg([-2.5, 16.0, -4.0]))
        .child("left_front_leg", leg([0.5, 16.0, -4.0]))
        .child(
            "tail",
            ModelPart::new([-1.0, 12.0, 8.0])
                .rotated([(PI / 5.0).to_degrees(), 0.0, 0.0])
                .child(
                    "real_tail",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [9, 18],
                        [0.0, 0.0, -1.0],
                        [2.0, 8.0, 2.0],
                    ),
                ),
        )
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (`setupAnim` + marche de `prepareMobModel`), à partir
/// de la rotation initiale du modèle (`base`, en degrés).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `setupAnim` : `head.xRot = headPitch`, `head.yRot = netHeadYaw`.
        "head" => [pitch, yaw, 0.0],
        // `prepareMobModel` (marche) : pattes opposées deux à deux.
        "right_hind_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "left_hind_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "right_front_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "left_front_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        // `prepareMobModel` (loup non-angry) : `tail.yRot` balance avec la
        // marche. `setupAnim` fixe `tail.xRot = ageInTicks` — l'âge n'est pas
        // porté par `AnimParams`, la queue garde donc son π/5 de repos.
        "tail" => [base[0], swing(phase, amount, LEG_SWING), base[2]],
        // `real_head` (roll d'entité) et `real_tail` gardent la pose du mesh.
        _ => base,
    }
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    super::apply_pose(model, &|name, base| part_rotation(name, base, p));
}

/// `WolfModel.prepareMobModel` + `setupAnim` avec les états d'entité.
///
/// MCP: `WolfModel.prepareMobModel` (l.71-113) et `setupAnim` (l.115-119) :
///   - `tail.yRot = isAngry ? 0 : cos(limbSwing·0.6662)·1.4·amount` ;
///   - assis (`isInSittingPose`) : positions/rotations de `upperBody`, `body`,
///     `tail` et des quatre pattes ;
///   - `tail.xRot = ageInTicks` (dans les deux poses).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));

    // `prepareMobModel` : `if (isAngry()) tail.yRot = 0` sinon balancement.
    if name == "tail" {
        let phase = p.limb_swing * TAU;
        pose.rotation[1] = if state.angry {
            0.0
        } else {
            (phase).cos() * LEG_SWING * p.limb_swing_amount
        };
        // `setupAnim` : `tail.xRot = ageInTicks`. L'état par défaut (âge 0)
        // conserve la pose de repos du mesh pour rester identique au chemin
        // historique `part_rotation` (aperçus sans entité).
        if state.age_in_ticks > 0.0 {
            pose.rotation[0] = state.age_in_ticks;
        }
    }

    if state.sitting {
        // `upperBody.setPos(-1, 16, -3)`, `xRot = 1.2566371`.
        // `body.setPos(0, 18, 0)`, `xRot = π/4`.
        // `tail.setPos(-1, 21, 6)`.
        // Pattes : positions et rotations d'assise.
        match name {
            "upper_body" => {
                pose.offset = [0.0, 2.0, 0.0];
                pose.rotation = [1.2566371, 0.0, 0.0];
            }
            "body" => {
                pose.offset = [0.0, 4.0, -2.0];
                pose.rotation = [PI / 4.0, 0.0, 0.0];
            }
            "tail" => pose.offset = [0.0, 9.0, -2.0],
            "right_hind_leg" => {
                pose.offset = [0.0, 6.7, -5.0];
                pose.rotation[0] = PI * 1.5;
            }
            "left_hind_leg" => {
                pose.offset = [0.0, 6.7, -5.0];
                pose.rotation[0] = PI * 1.5;
            }
            "right_front_leg" => {
                pose.offset = [0.01, 1.0, 0.0];
                pose.rotation[0] = 5.811947;
            }
            "left_front_leg" => {
                pose.offset = [0.01, 1.0, 0.0];
                pose.rotation[0] = 5.811947;
            }
            _ => {}
        }
    }

    pose
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `setupAnim` : `tail.xRot = ageInTicks` ; `prepareMobModel` : queue
    /// immobile si `isAngry`, sinon balancement de marche.
    #[test]
    fn queue_animee_et_colere() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let calm = EntityAnimationState {
            age_in_ticks: 0.4,
            ..EntityAnimationState::default()
        };
        let tail = part_pose_ext("tail", [PI / 5.0, 0.0, 0.0], &p, &calm);
        assert!((tail.rotation[0] - 0.4).abs() < 1e-6, "xRot = âge");
        assert!((tail.rotation[1] - (-LEG_SWING)).abs() < 1e-5, "balancement");

        let angry = EntityAnimationState {
            angry: true,
            ..calm
        };
        let tail = part_pose_ext("tail", [PI / 5.0, 0.0, 0.0], &p, &angry);
        assert_eq!(tail.rotation[1], 0.0, "isAngry → tail.yRot = 0");
    }

    /// Assise (`isInSittingPose`) : positions/rotations de `prepareMobModel`.
    #[test]
    fn assise_repositionne_le_corps() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let sit = EntityAnimationState {
            sitting: true,
            ..EntityAnimationState::default()
        };
        let upper = part_pose_ext("upper_body", [0.0; 3], &p, &sit);
        assert_eq!(upper.offset, [0.0, 2.0, 0.0]);
        assert!((upper.rotation[0] - 1.2566371).abs() < 1e-6);
        let body = part_pose_ext("body", [0.0; 3], &p, &sit);
        assert_eq!(body.offset, [0.0, 4.0, -2.0]);
        assert!((body.rotation[0] - PI / 4.0).abs() < 1e-6);
        let hind = part_pose_ext("right_hind_leg", [0.0; 3], &p, &sit);
        assert_eq!(hind.offset, [0.0, 6.7, -5.0]);
        assert!((hind.rotation[0] - PI * 1.5).abs() < 1e-6);
        let front = part_pose_ext("left_front_leg", [0.0; 3], &p, &sit);
        assert_eq!(front.offset, [0.01, 1.0, 0.0]);
        assert!((front.rotation[0] - 5.811947).abs() < 1e-6);
    }

    /// 11 cubes : `real_head` 4 (crâne + 2 oreilles + museau), corps 1,
    /// avant-train 1, 4 pattes, `real_tail` 1 — comptes de `createBodyLayer`.
    #[test]
    fn boites_loup_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().cubes.len(), 0);
        let real_head = m.get("head").unwrap().get("real_head").unwrap();
        assert_eq!(real_head.cubes.len(), 4);
        assert_eq!(real_head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(real_head.cubes[0].min, [-2.0, -3.0, -2.0]);
        assert_eq!(real_head.cubes[0].max, [4.0, 3.0, 2.0]);
        assert_eq!(real_head.cubes[1].tex_offs, [16, 14]);
        assert_eq!(real_head.cubes[1].min, [-2.0, -5.0, 0.0]);
        assert_eq!(real_head.cubes[2].min, [2.0, -5.0, 0.0]);
        assert_eq!(real_head.cubes[3].tex_offs, [0, 10]);
        assert_eq!(real_head.cubes[3].min, [-0.5, -0.001, -5.0]);
        assert_eq!(real_head.cubes[3].max, [2.5, 2.999, -1.0]);
        assert_eq!(m.get("body").unwrap().cubes.len(), 1);
        assert_eq!(m.get("upper_body").unwrap().cubes.len(), 1);
        let tail = m.get("tail").unwrap();
        assert_eq!(tail.cubes.len(), 0);
        assert_eq!(tail.get("real_tail").unwrap().cubes.len(), 1);
        let total: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>()
            + real_head.cubes.len()
            + tail.get("real_tail").unwrap().cubes.len();
        assert_eq!(total, 11);
    }

    /// Pivots et rotations exacts (`PartPose.offset` / `offsetAndRotation`).
    #[test]
    fn pivots_loup_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().origin, [-1.0, 13.5, -7.0]);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 14.0, 2.0]);
        assert_eq!(m.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        assert_eq!(m.get("upper_body").unwrap().origin, [-1.0, 14.0, -3.0]);
        assert_eq!(m.get("upper_body").unwrap().rotation, [90.0, 0.0, 0.0]);
        assert_eq!(m.get("tail").unwrap().origin, [-1.0, 12.0, 8.0]);
        assert_eq!(m.get("tail").unwrap().rotation, [36.0, 0.0, 0.0]); // π/5
        for (name, origin) in [
            ("right_hind_leg", [-2.5, 16.0, 7.0]),
            ("left_hind_leg", [0.5, 16.0, 7.0]),
            ("right_front_leg", [-2.5, 16.0, -4.0]),
            ("left_front_leg", [0.5, 16.0, -4.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
            assert_eq!(m.get(name).unwrap().cubes[0].tex_offs, [0, 18]);
            assert_eq!(m.get(name).unwrap().cubes[0].max, [2.0, 8.0, 1.0]);
        }
    }

    /// Animation : lacet de tête lacet direct, pattes dans ±1.4·amount, queue
    /// (x de repos, y balancé par la marche).
    #[test]
    fn animation_loup_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 120.0,
            head_pitch: -20.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() + 20.0).abs() < 1e-4);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-4);
        assert!((part_rotation("right_hind_leg", [0.0; 3], &p)[0] + LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_hind_leg", [0.0; 3], &p)[0] - LEG_SWING).abs() < 1e-5);
        // Pattes opposées : right_hind ≡ left_front, left_hind ≡ right_front.
        assert_eq!(
            part_rotation("right_hind_leg", [0.0; 3], &p),
            part_rotation("left_front_leg", [0.0; 3], &p)
        );
        assert_eq!(
            part_rotation("left_hind_leg", [0.0; 3], &p),
            part_rotation("right_front_leg", [0.0; 3], &p)
        );
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert_eq!(part_rotation("right_front_leg", [0.0; 3], &idle)[0], 0.0);
        // Queue : π/5 de repos en x, balancement de marche en y (non-angry).
        let tail = part_rotation("tail", [36.0, 0.0, 0.0], &p);
        assert_eq!(tail[0], 36.0);
        assert!((tail[1] + LEG_SWING).abs() < 1e-5);
        // `real_head` et `real_tail` restent sur la pose du mesh.
        assert_eq!(
            part_rotation("real_head", [0.1, 0.2, 0.3], &p),
            [0.1, 0.2, 0.3]
        );
        assert_eq!(
            part_rotation("real_tail", [36.0, 0.0, 0.0], &p),
            [36.0, 0.0, 0.0]
        );
    }
}
