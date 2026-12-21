// render/entity/models/llama.rs - Famille `LlamaModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.LlamaModel.createBodyLayer(CubeDeformation.NONE)`
// (`LayerDefinitions` : `ModelLayers.LLAMA`/`TRADER_LLAMA`, texture 128x64).
//
//   head  texOffs(0, 0)  box(-2, -14, -10, 4, 4, 9)  pivot (0, 7, -6)
//     cou    texOffs(0, 14) box(-4, -16, -6, 8, 18, 6)  (« neck »)
//     oreille texOffs(17, 0) box(-4, -19, -4, 3, 3, 2) (« ear » gauche)
//     oreille texOffs(17, 0) box( 1, -19, -4, 3, 3, 2) (« ear » droit)
//   body  texOffs(29, 0) box(-6, -10, -7, 12, 18, 10) pivot (0, 5, 2) rot x=90°
//   coffres texOffs(45, 28)/(45, 41) box(-3, 0, 0, 8, 8, 3) :
//     right_chest pivot (-8.5, 3, 3) rot y=90° ; left_chest pivot (5.5, 3, 3) y=90°
//   pattes texOffs(29, 29) box(-2, 0, -2, 4, 14, 4) :
//     right_hind_leg(-3.5, 10,  6)  left_hind_leg (3.5, 10,  6)
//     right_front_leg(-3.5, 10, -5) left_front_leg(3.5, 10, -5)
//
// `LlamaModel.setupAnim` : tête (tangage + lacet direct par le moteur) et
// pattes opposées deux à deux ; `LlamaModel` étend `EntityModel` (pas de
// `QuadrupedModel`), le corps n'est donc **pas** tourné avec la tête.
// `right_chest`/`left_chest` ne sont visibles que si `!isBaby() && hasChest()`
// (porté par [`part_pose_ext`] via `PartPose.visible` et
// `EntityAnimationState::{is_baby, has_chest}`) ; le chemin historique
// `part_rotation` les émet toujours. Le `renderToBuffer` des bébés (échelles
// 0.714…/0.625…/0.454… par groupe) est porté par `render/entity/baby.rs`.
use super::{apply_pose, clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `LlamaModel.createBodyLayer(CubeDeformation.NONE)`.
/// `LayerDefinitions.LLAMA_DECOR` réutilise ce mesh avec un gonflement de 0.5
/// (tapis/décor), porté par [`build_decor`].
pub fn build() -> ModelPart {
    create_body_layer(0.0)
}

/// `LayerDefinitions.LLAMA_DECOR` : `LlamaModel.createBodyLayer(new
/// CubeDeformation(0.5F))` (tapis/décor gonflé autour du lama).
pub fn build_decor() -> ModelPart {
    create_body_layer(0.5)
}

fn create_body_layer(deform: f32) -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box_inflated(
            [29, 29],
            [-2.0, 0.0, -2.0],
            [4.0, 14.0, 4.0],
            deform,
        )
    };

    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 7.0, -6.0])
                .add_box_inflated([0, 0], [-2.0, -14.0, -10.0], [4.0, 4.0, 9.0], deform)
                .add_box_inflated([0, 14], [-4.0, -16.0, -6.0], [8.0, 18.0, 6.0], deform)
                .add_box_inflated([17, 0], [-4.0, -19.0, -4.0], [3.0, 3.0, 2.0], deform)
                .add_box_inflated([17, 0], [1.0, -19.0, -4.0], [3.0, 3.0, 2.0], deform),
        )
        .child(
            "body",
            ModelPart::new([0.0, 5.0, 2.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box_inflated([29, 0], [-6.0, -10.0, -7.0], [12.0, 18.0, 10.0], deform),
        )
        .child(
            "right_chest",
            ModelPart::new([-8.5, 3.0, 3.0])
                .rotated([0.0, 90.0, 0.0])
                .add_box_inflated([45, 28], [-3.0, 0.0, 0.0], [8.0, 8.0, 3.0], deform),
        )
        .child(
            "left_chest",
            ModelPart::new([5.5, 3.0, 3.0])
                .rotated([0.0, 90.0, 0.0])
                .add_box_inflated([45, 41], [-3.0, 0.0, 0.0], [8.0, 8.0, 3.0], deform),
        )
        .child("right_hind_leg", leg([-3.5, 10.0, 6.0]))
        .child("left_hind_leg", leg([3.5, 10.0, 6.0]))
        .child("right_front_leg", leg([-3.5, 10.0, -5.0]))
        .child("left_front_leg", leg([3.5, 10.0, -5.0]))
}

/// `LayerDefinition.create(mesh, 128, 64)`.
pub fn tex_size() -> [u32; 2] {
    [128, 64]
}

/// Rotation d'une partie (`LlamaModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `head.xRot = headPitch`, `head.yRot = netHeadYaw` (corps inchangé).
        "head" => [pitch, yaw, base[2]],
        // Pattes opposées deux à deux (`cos(limbSwing · 0.6662)` → phase).
        "right_hind_leg" => [swing(phase, amount, LEG_SWING), base[1], base[2]],
        "left_hind_leg" => [swing(phase + PI, amount, LEG_SWING), base[1], base[2]],
        "right_front_leg" => [swing(phase + PI, amount, LEG_SWING), base[1], base[2]],
        "left_front_leg" => [swing(phase, amount, LEG_SWING), base[1], base[2]],
        _ => base,
    }
}

/// `LlamaModel.setupAnim` complet (visibilité des coffres).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    if name == "right_chest" || name == "left_chest" {
        pose.visible = !state.is_baby && state.has_chest;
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

    /// Boîtes/pivots exacts de `LlamaModel.createBodyLayer` (11 cubes Vanilla).
    #[test]
    fn boites_lama_vanilla() {
        let m = build();
        assert_eq!(tex_size(), [128, 64]);

        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 7.0, -6.0]);
        assert_eq!(head.cubes.len(), 4);
        // Crâne 4x4x9 (texOffs 0,0).
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-2.0, -14.0, -10.0]);
        assert_eq!(head.cubes[0].max, [2.0, -10.0, -1.0]);
        // Cou 8x18x6 (texOffs 0,14).
        assert_eq!(head.cubes[1].tex_offs, [0, 14]);
        assert_eq!(head.cubes[1].min, [-4.0, -16.0, -6.0]);
        assert_eq!(head.cubes[1].max, [4.0, 2.0, 0.0]);
        // Oreilles 3x3x2 (texOffs 17,0).
        for (i, x) in [(2, -4.0), (3, 1.0)] {
            assert_eq!(head.cubes[i].tex_offs, [17, 0]);
            assert_eq!(head.cubes[i].min, [x, -19.0, -4.0]);
            assert_eq!(head.cubes[i].max, [x + 3.0, -16.0, -2.0]);
        }

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 5.0, 2.0]);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [29, 0]);
        assert_eq!(body.cubes[0].min, [-6.0, -10.0, -7.0]);
        assert_eq!(body.cubes[0].max, [6.0, 8.0, 3.0]);

        // Coffres 8x8x3 (texOffs 45,28 / 45,41), tournés à 90° autour de Y.
        let right = m.get("right_chest").unwrap();
        assert_eq!(right.origin, [-8.5, 3.0, 3.0]);
        assert_eq!(right.rotation, [0.0, 90.0, 0.0]);
        assert_eq!(right.cubes[0].tex_offs, [45, 28]);
        assert_eq!(right.cubes[0].max, [5.0, 8.0, 3.0]);
        let left = m.get("left_chest").unwrap();
        assert_eq!(left.origin, [5.5, 3.0, 3.0]);
        assert_eq!(left.rotation, [0.0, 90.0, 0.0]);
        assert_eq!(left.cubes[0].tex_offs, [45, 41]);

        for (name, origin) in [
            ("right_hind_leg", [-3.5, 10.0, 6.0]),
            ("left_hind_leg", [3.5, 10.0, 6.0]),
            ("right_front_leg", [-3.5, 10.0, -5.0]),
            ("left_front_leg", [3.5, 10.0, -5.0]),
        ] {
            let leg = m.get(name).unwrap();
            assert_eq!(leg.origin, origin);
            assert_eq!(leg.cubes[0].tex_offs, [29, 29]);
            assert_eq!(leg.cubes[0].min, [-2.0, 0.0, -2.0]);
            assert_eq!(leg.cubes[0].max, [2.0, 14.0, 2.0]);
        }
    }

    /// `LayerDefinitions.LLAMA_DECOR` : `createBodyLayer(0.5)`, mêmes 11
    /// cubes, tous gonflés de 0.5 (tapis/décor).
    #[test]
    fn boites_decor_lama_vanilla() {
        let decor = build_decor();
        assert_eq!(tex_size(), [128, 64]);
        let mut count = 0;
        // Parcours récursif (fn locale, un closure ne peut pas s'auto-appeler).
        fn walk(part: &ModelPart, count: &mut usize) {
            for cube in &part.cubes {
                assert!((cube.inflate - 0.5).abs() < 1e-6);
                *count += 1;
            }
            for (_, child) in &part.children {
                walk(child, count);
            }
        }
        walk(&decor, &mut count);
        assert_eq!(count, 11);
        // La couche de base n'est pas gonflée.
        let base = build();
        assert_eq!(base.get("body").unwrap().cubes[0].inflate, 0.0);
    }

    /// `setupAnim` : tête lacet direct, pattes opposées, corps/coffres fixes.
    #[test]
    fn animation_lama_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: -25.0,
        };
        let proche = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let head = part_rotation("head", [0.0, 0.0, 0.5], &p);
        assert!(proche(head[1], p.head_yaw.to_radians()));
        assert!(proche(head[0], (-25.0f32).to_radians()));
        // Rotation initiale conservée sur l'axe Z.
        assert!(proche(head[2], 0.5));
        assert!(proche(
            part_rotation("right_hind_leg", [0.0; 3], &p)[0],
            -LEG_SWING
        ));
        assert!(proche(
            part_rotation("left_front_leg", [0.0; 3], &p)[0],
            -LEG_SWING
        ));
        // Corps et coffres ne tournent pas avec la tête (pas de body-follow).
        assert_eq!(part_rotation("body", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(
            part_rotation("left_chest", [0.0, 90.0, 0.0], &p),
            [0.0, 90.0, 0.0]
        );
    }

    /// Visibilité des coffres : `!isBaby && hasChest`.
    #[test]
    fn animation_lama_coffres_visibilite() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let none = EntityAnimationState::default();
        assert!(!part_pose_ext("right_chest", [0.0; 3], &p, &none).visible);
        assert!(!part_pose_ext("left_chest", [0.0; 3], &p, &none).visible);
        let chest = EntityAnimationState {
            has_chest: true,
            ..EntityAnimationState::default()
        };
        assert!(part_pose_ext("right_chest", [0.0, 90.0, 0.0], &p, &chest).visible);
        assert_eq!(
            part_pose_ext("left_chest", [0.0, 90.0, 0.0], &p, &chest).rotation,
            [0.0, 90.0, 0.0]
        );
        let baby = EntityAnimationState {
            is_baby: true,
            ..chest
        };
        assert!(!part_pose_ext("left_chest", [0.0; 3], &p, &baby).visible);
        // Les autres parties restent visibles.
        assert!(part_pose_ext("body", [0.0; 3], &p, &none).visible);
    }
}
