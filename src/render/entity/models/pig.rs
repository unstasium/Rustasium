// render/entity/models/pig.rs - Famille `PigModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.PigModel.createBodyLayer(CubeDeformation.NONE)`
// (`LayerDefinitions` : `ModelLayers.PIG`, texture 64x32).
//
//   `QuadrupedModel.createBodyMesh(6, NONE)` puis tête **remplacée**
//   (`addOrReplaceChild`) :
//     head  texOffs(0, 0)  box(-4, -4, -8, 8, 8, 8)  pivot (0, 12, -6)
//       groin texOffs(16, 16) box(-2, 0, -9, 4, 3, 1)
//   corps et pattes de `createBodyMesh(6)` :
//     body  texOffs(28, 8) box(-5, -10, -7, 10, 16, 8) pivot (0, 11, 2) rot x=90°
//     pattes texOffs(0, 16) box(-2, 0, -2, 4, 6, 4) :
//       right_hind_leg (-3, 18,  7)   left_hind_leg (3, 18,  7)
//       right_front_leg(-3, 18, -5)   left_front_leg(3, 18, -5)
//
// Les paramètres bébé de `AgeableListModel` sont (false, 4, 4, 2, 2, 24).
// `setupAnim` est hérité de `QuadrupedModel.setupAnim` (pattes opposées et
// lacet de tête, cf. `quadruped::part_rotation`).
use super::quadruped;
use super::{apply_pose, AnimParams};
use crate::render::entity::model::ModelPart;

/// `PigModel.createBodyLayer(CubeDeformation.NONE)` : `createBodyMesh(6)` avec
/// la tête du cochon (crâne + groin) à la place de la tête générique.
pub fn build() -> ModelPart {
    let mut root = quadruped::create_body_mesh(6.0);
    root.set_child(
        "head",
        ModelPart::new([0.0, 12.0, -6.0])
            .add_box([0, 0], [-4.0, -4.0, -8.0], [8.0, 8.0, 8.0])
            .add_box([16, 16], [-2.0, 0.0, -9.0], [4.0, 3.0, 1.0]),
    );
    root
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `PigModel` hérite de `QuadrupedModel.setupAnim` (pattes opposées + tête).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    quadruped::part_rotation(name, base, p)
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::models::clamp_head_yaw;

    /// Boîtes/pivots exacts de `PigModel.createBodyLayer` (7 cubes Vanilla).
    #[test]
    fn boites_cochon_vanilla() {
        let p = build();
        let head = p.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 12.0, -6.0]);
        assert_eq!(head.cubes.len(), 2);
        // Crâne 8x8x8 (texOffs 0,0) + groin 4x3x1 (texOffs 16,16).
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-4.0, -4.0, -8.0]);
        assert_eq!(head.cubes[0].max, [4.0, 4.0, 0.0]);
        assert_eq!(head.cubes[1].tex_offs, [16, 16]);
        assert_eq!(head.cubes[1].min, [-2.0, 0.0, -9.0]);
        assert_eq!(head.cubes[1].max, [2.0, 3.0, -8.0]);

        let body = p.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 11.0, 2.0]);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [28, 8]);
        assert_eq!(body.cubes[0].min, [-5.0, -10.0, -7.0]);
        assert_eq!(body.cubes[0].max, [5.0, 6.0, 1.0]);

        for (name, origin) in [
            ("right_hind_leg", [-3.0, 18.0, 7.0]),
            ("left_hind_leg", [3.0, 18.0, 7.0]),
            ("right_front_leg", [-3.0, 18.0, -5.0]),
            ("left_front_leg", [3.0, 18.0, -5.0]),
        ] {
            let leg = p.get(name).unwrap();
            assert_eq!(leg.origin, origin);
            assert_eq!(leg.cubes[0].tex_offs, [0, 16]);
            assert_eq!(leg.cubes[0].max, [2.0, 6.0, 2.0]);
        }
        assert_eq!(tex_size(), [64, 32]);
    }

    /// `QuadrupedModel.setupAnim` : pattes opposées, tête lacet direct.
    #[test]
    fn animation_cochon_bornes() {
        let p = AnimParams {
            limb_swing: 0.25,
            limb_swing_amount: 1.0,
            head_yaw: -200.0,
            head_pitch: 15.0,
        };
        // Quart de cycle : pattes à rotation nulle.
        for name in [
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
        ] {
            assert!(part_rotation(name, [0.0; 3], &p)[0].abs() < 1e-5);
        }
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - clamp_head_yaw(-200.0f32).to_radians()).abs() < 1e-5);
        assert!((head[0] - 15.0f32.to_radians()).abs() < 1e-6);
        // Vanilla ne tourne pas le corps (`QuadrupedModel.setupAnim`).
        assert_eq!(part_rotation("body", [0.0; 3], &p)[1], 0.0);
        // Amplitude nulle → pattes au repos.
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert!(part_rotation("right_hind_leg", [0.0; 3], &idle)[0].abs() < 1e-6);
    }
}
