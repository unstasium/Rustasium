// render/entity/models/enderman.rs - Famille `EndermanModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.EndermanModel` — kinds `ModelKind::Enderman`.
//
// `createBodyLayer` : `HumanoidModel.createMesh(CubeDeformation.NONE, -14.0F)`
// remplacé pièce à pièce (toutes les parties sont redéfinies) :
//   head  texOffs(0, 0)  box(-4, -8, -4, 8, 8, 8)      pivot (0, -13, 0)
//   hat   texOffs(0, 16) box(-4, -8, -4, 8, 8, 8) gonflé -0.5, pivot (0, -13, 0)
//   body  texOffs(32, 16) box(-4, 0, -2, 8, 12, 4)     pivot (0, -14, 0)
//   right_arm texOffs(56, 0) box(-1, -2, -1, 2, 30, 2) pivot (-5, -12, 0)
//   left_arm  idem mirroir, pivot (5, -12, 0)
//   right_leg texOffs(56, 0) box(-1, 0, -1, 2, 30, 2)  pivot (-2, -5, 0)
//   left_leg  idem mirroir, pivot (2, -5, 0)
// `LayerDefinition.create(mesh, 64, 32)`.
//
// `setupAnim` : `HumanoidModel.setupAnim` (bras/jambes balancés, pincement des
// jambes 0.005 rad) puis ajustements `EndermanModel` — xRot des membres × 0.5,
// bornés à ±0.4 ; le chapeau copie la tête (`hat.copyFrom(head)`).
//
// Portés par [`part_pose_ext`] : `carrying` (bras xRot = −0.5, zRot ±0.05),
// `creepy` (tête abaissée de 5 unités — le chapeau copié avant reste à
// y = −13), `head.visible = true`. Couche `EnderEyesLayer`
// (`enderman_eyes.png`) ajoutée par `entity_layers_ext` (sans shader émissif
// `RenderType.eyes` : la couche est dessinée avec la géométrie de base).
//
// `CarriedBlockLayer` (bloc porté dans les mains) est câblé hors modèle par
// `app/frame.rs` → `render/entity/projectile.rs::CarriedBlockRenderData`
// (transformation Vanilla exacte, cube `[0,1]³` texturé par l'atlas des blocs).
// `EndermanRenderer.getRenderOffset` (creepy : `(nextGaussian()×0,02, 0,
// nextGaussian()×0,02)`) est porté par `EntityVisualData::render_offset`,
// rempli par `Mob::render_visuals_at` et ajouté aux sommets finaux par
// `render::entity::apply_visual_transforms`.
// Écarts documentés : couche d'yeux sans shader émissif dédié (dessinée avec
// le blend standard).
use super::{apply_pose, clamp_head_yaw, swing, AnimParams, ARM_SWING, LEG_SWING, LEG_YAW_RAD};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `EndermanModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, -13.0, 0.0]).add_box([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]),
        )
        .child(
            "hat",
            ModelPart::new([0.0, -13.0, 0.0]).add_box_inflated(
                [0, 16],
                [-4.0, -8.0, -4.0],
                [8.0, 8.0, 8.0],
                -0.5,
            ),
        )
        .child(
            "body",
            ModelPart::new([0.0, -14.0, 0.0]).add_box(
                [32, 16],
                [-4.0, 0.0, -2.0],
                [8.0, 12.0, 4.0],
            ),
        )
        .child(
            "right_arm",
            ModelPart::new([-5.0, -12.0, 0.0]).add_box(
                [56, 0],
                [-1.0, -2.0, -1.0],
                [2.0, 30.0, 2.0],
            ),
        )
        .child(
            "left_arm",
            ModelPart::new([5.0, -12.0, 0.0]).add_box_mirrored(
                [56, 0],
                [-1.0, -2.0, -1.0],
                [2.0, 30.0, 2.0],
            ),
        )
        .child(
            "right_leg",
            ModelPart::new([-2.0, -5.0, 0.0]).add_box([56, 0], [-1.0, 0.0, -1.0], [2.0, 30.0, 2.0]),
        )
        .child(
            "left_leg",
            ModelPart::new([2.0, -5.0, 0.0]).add_box_mirrored(
                [56, 0],
                [-1.0, 0.0, -1.0],
                [2.0, 30.0, 2.0],
            ),
        )
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (`HumanoidModel.setupAnim` + `EndermanModel.setupAnim`),
/// à partir de la rotation initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    // EndermanModel : xRot des membres × 0.5 puis borné à ±0.4.
    let arm = |offset: f32| (swing(phase + offset, amount, ARM_SWING) * 0.5).clamp(-0.4, 0.4);
    let leg = |offset: f32| (swing(phase + offset, amount, LEG_SWING) * 0.5).clamp(-0.4, 0.4);

    match name {
        // `this.hat.copyFrom(this.head)`.
        "head" | "hat" => [pitch, yaw, 0.0],
        "right_arm" => [arm(PI), 0.0, 0.0],
        "left_arm" => [arm(0.0), 0.0, 0.0],
        // Pincement Vanilla des jambes conservé (0.005 rad, y et z).
        "right_leg" => [leg(0.0), LEG_YAW_RAD, LEG_YAW_RAD],
        "left_leg" => [leg(PI), -LEG_YAW_RAD, -LEG_YAW_RAD],
        _ => base,
    }
}

/// `EndermanModel.setupAnim` complet : ajustements au-dessus de
/// `HumanoidModel.setupAnim` (porté par `part_rotation`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    match name {
        "right_arm" => {
            if state.carrying {
                pose.rotation = [-0.5, 0.0, 0.05];
            }
        }
        "left_arm" => {
            if state.carrying {
                pose.rotation = [-0.5, 0.0, -0.05];
            }
        }
        // `hat.copyFrom(head)` est fait avant `if (creepy) head.y -= 5` :
        // seule la tête descend, le chapeau garde son pivot à y = −13.
        "head" => {
            if state.creepy {
                pose.offset[1] = -5.0;
            }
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

    /// 7 parties d'un cube : tête/chapeau/corps/bras/jambes, pivots Vanilla.
    #[test]
    fn boites_enderman_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 7);
        let cube = |part: &str| m.get(part).unwrap().cubes[0].clone();
        // Tête et chapeau (gonflé -0.5, texOffs propres à l'enderman).
        assert_eq!(cube("head").tex_offs, [0, 0]);
        assert_eq!(cube("head").min, [-4.0, -8.0, -4.0]);
        assert_eq!(m.get("head").unwrap().origin, [0.0, -13.0, 0.0]);
        assert_eq!(cube("hat").tex_offs, [0, 16]);
        assert_eq!(cube("hat").inflate, -0.5);
        assert_eq!(m.get("hat").unwrap().origin, [0.0, -13.0, 0.0]);
        // Corps.
        assert_eq!(cube("body").tex_offs, [32, 16]);
        assert_eq!(cube("body").max, [4.0, 12.0, 2.0]);
        assert_eq!(m.get("body").unwrap().origin, [0.0, -14.0, 0.0]);
        // Longs membres 2x30x2 (texOffs 56,0), gauches miroir.
        for (name, origin, max) in [
            ("right_arm", [-5.0, -12.0, 0.0], [1.0, 28.0, 1.0]),
            ("left_arm", [5.0, -12.0, 0.0], [1.0, 28.0, 1.0]),
            ("right_leg", [-2.0, -5.0, 0.0], [1.0, 30.0, 1.0]),
            ("left_leg", [2.0, -5.0, 0.0], [1.0, 30.0, 1.0]),
        ] {
            let part = m.get(name).unwrap();
            assert_eq!(part.origin, origin, "{}", name);
            assert_eq!(part.cubes[0].tex_offs, [56, 0], "{}", name);
            assert_eq!(part.cubes[0].max, max, "{}", name);
        }
        assert!(m.get("left_arm").unwrap().cubes[0].mirror);
        assert!(m.get("left_leg").unwrap().cubes[0].mirror);
    }

    /// `setupAnim` : tête/chapeau identiques et lacet direct, membres × 0.5
    /// bornés à ±0.4 (Vanilla `EndermanModel`).
    #[test]
    fn setup_anim_enderman_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: -25.0,
        };
        // Le chapeau suit exactement la tête.
        assert_eq!(
            part_rotation("hat", [0.0; 3], &p),
            part_rotation("head", [0.0; 3], &p)
        );
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0].to_degrees() + 25.0).abs() < 1e-4);
        assert!(
            (head[1] - p.head_yaw.to_radians()).abs() < 1e-4,
            "lacet = {}",
            head[1]
        );
        // Phase 0.5, amount 1 : cos = ±1 → 0.5/0.7 ramenés à ±0.4.
        let ra = part_rotation("right_arm", [0.0; 3], &p)[0];
        let la = part_rotation("left_arm", [0.0; 3], &p)[0];
        let rl = part_rotation("right_leg", [0.0; 3], &p)[0];
        let ll = part_rotation("left_leg", [0.0; 3], &p)[0];
        assert!((ra - 0.4).abs() < 1e-5, "bras droit = {}", ra);
        assert!((la + 0.4).abs() < 1e-5);
        assert!((rl + 0.4).abs() < 1e-5);
        assert!((ll - 0.4).abs() < 1e-5);
        for x in [ra, la, rl, ll] {
            assert!(x.abs() <= 0.4 + 1e-6);
        }
        // Pincement des jambes (0.005 rad) conservé.
        assert!((part_rotation("right_leg", [0.0; 3], &p)[1] - LEG_YAW_RAD).abs() < 1e-6);
        assert!((part_rotation("left_leg", [0.0; 3], &p)[2] + LEG_YAW_RAD).abs() < 1e-6);
        // Amount nul → membres au repos (pincement seul).
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert!(part_rotation("right_arm", [0.0; 3], &idle)[0].abs() < 1e-6);
        assert!(part_rotation("left_leg", [0.0; 3], &idle)[0].abs() < 1e-6);
    }

    /// `LayerDefinition.create(mesh, 64, 32)`.
    #[test]
    fn texture_enderman_64x32() {
        assert_eq!(tex_size(), [64, 32]);
    }

    /// `carrying` et `creepy` (`EndermanModel.setupAnim`).
    #[test]
    fn animation_enderman_carrying_creepy() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 30.0,
            head_pitch: 10.0,
        };
        let s = EntityAnimationState {
            carrying: true,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &s);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &s);
        assert_eq!(ra.rotation, [-0.5, 0.0, 0.05]);
        assert_eq!(la.rotation, [-0.5, 0.0, -0.05]);
        // Les jambes restent animées par la marche.
        let rl = part_pose_ext("right_leg", [0.0; 3], &p, &s);
        assert!((rl.rotation[0] + 0.4).abs() < 1e-5);
        // Sans carrying : bras balancés classiques.
        let idle = part_pose_ext("right_arm", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((idle.rotation[0] - 0.4).abs() < 1e-5);
        assert_eq!(idle.rotation[2], 0.0);

        // Creepy : tête à y = −18 (offset −5), chapeau inchangé.
        let s = EntityAnimationState {
            creepy: true,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert_eq!(head.offset, [0.0, -5.0, 0.0]);
        let hat = part_pose_ext("hat", [0.0; 3], &p, &s);
        assert_eq!(hat.offset, [0.0, 0.0, 0.0]);
        assert_eq!(hat.rotation, head.rotation);
        assert!(head.visible);
    }
}
