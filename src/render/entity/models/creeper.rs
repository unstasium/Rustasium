// render/entity/models/creeper.rs - Famille `CreeperModel` (Java 1.20.1).
//
// MCP: `CreeperModel.createBodyLayer(CubeDeformation.NONE)`
// (`LayerDefinitions.CREEPER`, texture 64x32).
//
//   head   texOffs(0, 0)  box(-4, -8, -4, 8, 8, 8)  pivot (0, 6, 0)
//   body   texOffs(16,16) box(-4, 0, -2, 8, 12, 4)  pivot (0, 6, 0)
//   pattes texOffs(0, 16) box(-2, 0, -2, 4, 6, 4) :
//     right_hind_leg (-2, 18,  4)   left_hind_leg (2, 18,  4)
//     right_front_leg(-2, 18, -4)   left_front_leg(2, 18, -4)
//
// `CreeperModel.setupAnim` : tête (lacet + tangage) et pattes opposées deux à
// deux (`cos(limbSwing * 0.6662F)` / `cos(… + π)`) ; partagé par les familles
// réutilisant ce builder (`spider.rs`, `slime.rs`, `ghast.rs`, …).
//
// Le gonflement n'est pas dans `CreeperModel.setupAnim` : il vient de
// `CreeperRenderer.scale` (`Mth.sin(f·100)·f·0.01`, puis `f⁴`), porté par
// [`part_pose_ext`] sur la racine (échelle globale autour des pieds).
use super::{clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// Texture du creeper (`assets/minecraft/textures/entity/creeper/creeper.png`).
pub const TEXTURE: &str = "minecraft/textures/entity/creeper/creeper.png";

/// `CreeperModel.createBodyLayer(CubeDeformation.NONE)`.
pub fn build() -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([0, 16], [-2.0, 0.0, -2.0], [4.0, 6.0, 4.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 6.0, 0.0]).add_box([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 6.0, 0.0]).add_box([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0]),
        )
        .child("right_hind_leg", leg([-2.0, 18.0, 4.0]))
        .child("left_hind_leg", leg([2.0, 18.0, 4.0]))
        .child("right_front_leg", leg([-2.0, 18.0, -4.0]))
        .child("left_front_leg", leg([2.0, 18.0, -4.0]))
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (`CreeperModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        "head" => [pitch, yaw, 0.0],
        // `CreeperModel` nomme ses champs à l'envers (`rightHindLeg` pointe
        // `left_hind_leg`, etc.) ; l'assignation Java finale est donc :
        //   left_hind = cos(phase), right_hind = cos(phase+π),
        //   left_front = cos(phase+π), right_front = cos(phase).
        "right_hind_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "left_hind_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "right_front_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "left_front_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        _ => base,
    }
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    super::apply_pose(model, &|name, base| part_rotation(name, base, p));
}

/// `CreeperRenderer.scale` (gonflement) appliqué à la racine du modèle.
///
/// MCP: `CreeperRenderer.java:22-31` :
/// `f1 = 1 + sin(f·100)·f·0.01`, `f = clamp(f,0,1)⁴`,
/// `scale((1+f·0.4)·f1, (1+f·0.1)/f1, (1+f·0.4)·f1)`.
///
/// Vanilla applique cette échelle **avant** `translate(0, −1.501)` : elle est
/// donc centrée sur l'origine de l'entité (les pieds, `y = 24` unités du
/// modèle). La racine `""` compense par `offset.y = 24·(1 − scaleY)` pour
/// conserver les pieds au sol.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    if name.is_empty() {
        let f = state.creeper_swell;
        let f1 = 1.0 + (f * 100.0).sin() * f * 0.01;
        let f = f.clamp(0.0, 1.0);
        let f = f * f * f * f;
        let f2 = (1.0 + f * 0.4) * f1;
        let f3 = (1.0 + f * 0.1) / f1;
        pose.scale = [f2, f3, f2];
        pose.offset = [0.0, 24.0 * (1.0 - f3), 0.0];
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boîtes et pivots exacts de `CreeperModel` (6 cubes, pattes à y = 18).
    #[test]
    fn boites_creeper_vanilla() {
        let m = build();
        assert_eq!(m.get("head").unwrap().cubes[0].min, [-4.0, -8.0, -4.0]);
        assert_eq!(m.get("body").unwrap().cubes[0].max, [4.0, 12.0, 2.0]);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 6.0, 0.0]);
        for (name, origin) in [
            ("right_hind_leg", [-2.0, 18.0, 4.0]),
            ("left_hind_leg", [2.0, 18.0, 4.0]),
            ("right_front_leg", [-2.0, 18.0, -4.0]),
            ("left_front_leg", [2.0, 18.0, -4.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin);
            assert_eq!(m.get(name).unwrap().cubes[0].max, [2.0, 6.0, 2.0]);
        }
    }

    /// `CreeperRenderer.scale` : gonflement nul → échelle 1 et aucun décalage ;
    /// gonflement 1 → `f1 = 1 + sin(100)·0.01`, `f = 1`, `f2 = 1.4·f1`,
    /// `f3 = 1.1/f1`, compensation des pieds `24·(1 − f3)`.
    #[test]
    fn gonflement_creeper() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let idle = part_pose_ext("", [0.0; 3], &p, &EntityAnimationState::default());
        assert_eq!(idle.scale, [1.0; 3]);
        assert_eq!(idle.offset, [0.0; 3]);

        let state = EntityAnimationState {
            creeper_swell: 1.0,
            ..EntityAnimationState::default()
        };
        let f1 = 1.0 + (100.0f32).sin() * 0.01;
        let f2 = 1.4 * f1;
        let f3 = 1.1 / f1;
        let pose = part_pose_ext("", [0.0; 3], &p, &state);
        assert!((pose.scale[0] - f2).abs() < 1e-6);
        assert!((pose.scale[1] - f3).abs() < 1e-6);
        assert!((pose.scale[2] - f2).abs() < 1e-6);
        assert!((pose.offset[1] - 24.0 * (1.0 - f3)).abs() < 1e-6);
        // Les parties non racine ne reçoivent pas l'échelle globale.
        assert_eq!(part_pose_ext("head", [0.0; 3], &p, &state).scale, [1.0; 3]);
    }

    /// `CreeperModel.setupAnim` : à la demi-phase (`cos(π) = −1`), les champs
    /// Java inversés donnent `left_hind/right_front = −1.4` et
    /// `right_hind/left_front = +1.4`.
    #[test]
    fn animation_creeper_champs_inverses() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 45.0,
            head_pitch: -20.0,
        };
        let rh = part_rotation("right_hind_leg", [0.0; 3], &p)[0];
        let lh = part_rotation("left_hind_leg", [0.0; 3], &p)[0];
        let rf = part_rotation("right_front_leg", [0.0; 3], &p)[0];
        let lf = part_rotation("left_front_leg", [0.0; 3], &p)[0];
        assert!((lh - (-LEG_SWING)).abs() < 1e-5, "left_hind = {lh}");
        assert!((rf - (-LEG_SWING)).abs() < 1e-5, "right_front = {rf}");
        assert!((rh - LEG_SWING).abs() < 1e-5, "right_hind = {rh}");
        assert!((lf - LEG_SWING).abs() < 1e-5, "left_front = {lf}");
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[0] - (-20.0f32).to_radians()).abs() < 1e-6);
        assert!((head[1] - 45.0f32.to_radians()).abs() < 1e-6);
    }
}
