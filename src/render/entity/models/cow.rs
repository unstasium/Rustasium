// render/entity/models/cow.rs - Famille `CowModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.CowModel.createBodyLayer()`
// (`LayerDefinitions` : `ModelLayers.COW`/`MOOSHROOM`, texture 64x32).
//
//   head   texOffs(0, 0)  box(-4, -4, -6, 8, 8, 6)  pivot (0, 4, -8)
//     cornes texOffs(22, 0) 1x3x1 : right_horn (-5, -5, -4) / left_horn (4, -5, -4)
//   body   texOffs(18, 4) box(-6,-10, -7, 12, 18, 10) pivot (0, 5, 2) rot x=90°
//     pis  texOffs(52, 0) box(-2,  2, -8, 4, 6, 1)
//   pattes texOffs(0, 16) box(-2, 0, -2, 4, 12, 4) :
//     right_hind_leg(-4, 12,  7)  left_hind_leg (4, 12,  7)
//     right_front_leg(-4, 12, -6) left_front_leg(4, 12, -6)
//
// `CowModel` n'utilise **pas** `QuadrupedModel.createBodyMesh` (tête, corps et
// pattes propres) ; les paramètres bébé de `AgeableListModel` sont (false, 10,
// 4, 2, 2, 24). `setupAnim` est hérité de `QuadrupedModel.setupAnim` : pattes
// opposées deux à deux et lacet de tête (le corps ne tourne pas).
use super::quadruped;
use super::{apply_pose, AnimParams};
use crate::render::entity::model::ModelPart;

/// `CowModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([0, 16], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 4.0, -8.0])
                .add_box([0, 0], [-4.0, -4.0, -6.0], [8.0, 8.0, 6.0])
                .add_box([22, 0], [-5.0, -5.0, -4.0], [1.0, 3.0, 1.0])
                .add_box([22, 0], [4.0, -5.0, -4.0], [1.0, 3.0, 1.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 5.0, 2.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box([18, 4], [-6.0, -10.0, -7.0], [12.0, 18.0, 10.0])
                .add_box([52, 0], [-2.0, 2.0, -8.0], [4.0, 6.0, 1.0]),
        )
        .child("right_hind_leg", leg([-4.0, 12.0, 7.0]))
        .child("left_hind_leg", leg([4.0, 12.0, 7.0]))
        .child("right_front_leg", leg([-4.0, 12.0, -6.0]))
        .child("left_front_leg", leg([4.0, 12.0, -6.0]))
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `CowModel` hérite de `QuadrupedModel.setupAnim` (pattes opposées + tête).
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
    use crate::render::entity::models::{clamp_head_yaw, LEG_SWING};
    use std::f32::consts::PI;

    /// Boîtes/pivots exacts de `CowModel.createBodyLayer` (9 cubes Vanilla).
    #[test]
    fn boites_vache_vanilla() {
        let c = build();
        let head = c.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 4.0, -8.0]);
        assert_eq!(head.cubes.len(), 3);
        // Crâne 8x8x6 (texOffs 0,0).
        assert_eq!(head.cubes[0].tex_offs, [0, 0]);
        assert_eq!(head.cubes[0].min, [-4.0, -4.0, -6.0]);
        assert_eq!(head.cubes[0].max, [4.0, 4.0, 0.0]);
        // Cornes 1x3x1 de part et d'autre du crâne (texOffs 22,0).
        for (i, x) in [(1, -5.0), (2, 4.0)] {
            assert_eq!(head.cubes[i].tex_offs, [22, 0]);
            assert_eq!(head.cubes[i].min, [x, -5.0, -4.0]);
            assert_eq!(head.cubes[i].max, [x + 1.0, -2.0, -3.0]);
        }

        let body = c.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 5.0, 2.0]);
        assert_eq!(body.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(body.cubes.len(), 2);
        // Corps 12x18x10 (texOffs 18,4) et pis 4x6x1 (texOffs 52,0).
        assert_eq!(body.cubes[0].tex_offs, [18, 4]);
        assert_eq!(body.cubes[0].min, [-6.0, -10.0, -7.0]);
        assert_eq!(body.cubes[0].max, [6.0, 8.0, 3.0]);
        assert_eq!(body.cubes[1].tex_offs, [52, 0]);
        assert_eq!(body.cubes[1].min, [-2.0, 2.0, -8.0]);
        assert_eq!(body.cubes[1].max, [2.0, 8.0, -7.0]);

        for (name, origin) in [
            ("right_hind_leg", [-4.0, 12.0, 7.0]),
            ("left_hind_leg", [4.0, 12.0, 7.0]),
            ("right_front_leg", [-4.0, 12.0, -6.0]),
            ("left_front_leg", [4.0, 12.0, -6.0]),
        ] {
            let leg = c.get(name).unwrap();
            assert_eq!(leg.origin, origin);
            assert_eq!(leg.cubes[0].tex_offs, [0, 16]);
            assert_eq!(leg.cubes[0].min, [-2.0, 0.0, -2.0]);
            assert_eq!(leg.cubes[0].max, [2.0, 12.0, 2.0]);
        }
        assert_eq!(tex_size(), [64, 32]);
    }

    /// `QuadrupedModel.setupAnim` : pattes opposées, tête lacet direct.
    #[test]
    fn animation_vache_bornes() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 200.0,
            head_pitch: -20.0,
        };
        let proche = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(proche(
            part_rotation("right_hind_leg", [0.0; 3], &p)[0],
            -LEG_SWING
        ));
        assert!(proche(
            part_rotation("left_hind_leg", [0.0; 3], &p)[0],
            LEG_SWING
        ));
        assert!(proche(
            part_rotation("right_front_leg", [0.0; 3], &p)[0],
            LEG_SWING
        ));
        assert!(proche(
            part_rotation("left_front_leg", [0.0; 3], &p)[0],
            -LEG_SWING
        ));
        // Lacet total (tête seule, le corps ne suit pas) = lacet direct ;
        // tangage direct.
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - clamp_head_yaw(200.0f32).to_radians()).abs() < 1e-5);
        assert!((head[0] - (-20.0f32).to_radians()).abs() < 1e-6);
        // Le corps conserve sa rotation de base (Vanilla ne touche pas body.yRot).
        assert_eq!(part_rotation("body", [PI / 2.0, 0.0, 0.0], &p)[1], 0.0);
        // Au repos (amount 0), les pattes reviennent à leur rotation initiale.
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert_eq!(part_rotation("right_hind_leg", [0.0; 3], &idle)[0], 0.0);
    }
}
