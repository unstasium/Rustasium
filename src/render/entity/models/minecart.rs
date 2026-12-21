// render/entity/models/minecart.rs - Modèle `MinecartModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.MinecartModel.createBodyLayer`
// (`LayerDefinitions.MINECART`, texture 64x32, `textures/entity/minecart.png`).
//
//   bottom texOffs(0,10) box(-10,-8,-1, 20,16,2) pivot (0,4,0) rotX 90°
//   front  texOffs(0, 0) box(-8,-9,-1, 16, 8,2) pivot (-9,4,0) rotY 270°
//   back   texOffs(0, 0) box(-8,-9,-1, 16, 8,2) pivot ( 9,4,0) rotY  90°
//   left   texOffs(0, 0) box(-8,-9,-1, 16, 8,2) pivot (0,4,-7) rotY 180°
//   right  texOffs(0, 0) box(-8,-9,-1, 16, 8,2) pivot (0,4, 7) sans rotation
//
// `MinecartModel.setupAnim` est vide : la seule animation Vanilla du rendu
// vient de `MinecartRenderer` (lacet, inclinaison de rail, secousse de dégâts).
use crate::render::entity::model::ModelPart;
use std::sync::OnceLock;

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// `MinecartModel.createBodyLayer` : 5 boîtes.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "bottom",
            ModelPart::new([0.0, 4.0, 0.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box([0, 10], [-10.0, -8.0, -1.0], [20.0, 16.0, 2.0]),
        )
        .child(
            "front",
            ModelPart::new([-9.0, 4.0, 0.0])
                .rotated([0.0, 270.0, 0.0])
                .add_box([0, 0], [-8.0, -9.0, -1.0], [16.0, 8.0, 2.0]),
        )
        .child(
            "back",
            ModelPart::new([9.0, 4.0, 0.0])
                .rotated([0.0, 90.0, 0.0])
                .add_box([0, 0], [-8.0, -9.0, -1.0], [16.0, 8.0, 2.0]),
        )
        .child(
            "left",
            ModelPart::new([0.0, 4.0, -7.0])
                .rotated([0.0, 180.0, 0.0])
                .add_box([0, 0], [-8.0, -9.0, -1.0], [16.0, 8.0, 2.0]),
        )
        .child(
            "right",
            ModelPart::new([0.0, 4.0, 7.0])
                .add_box([0, 0], [-8.0, -9.0, -1.0], [16.0, 8.0, 2.0]),
        )
}

/// Modèle partagé, construit une seule fois (`MinecartRenderer.model`).
pub fn template() -> &'static ModelPart {
    static TEMPLATE: OnceLock<ModelPart> = OnceLock::new();
    TEMPLATE.get_or_init(build)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::model::Face;

    #[test]
    fn wagonnet_vanilla_5_boites() {
        let m = build();
        assert_eq!(m.children.len(), 5);
        assert_eq!(m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>(), 5);
        let bottom = m.get("bottom").unwrap();
        assert_eq!(bottom.origin, [0.0, 4.0, 0.0]);
        assert_eq!(bottom.rotation, [90.0, 0.0, 0.0]);
        assert_eq!(bottom.cubes[0].tex_offs, [0, 10]);
        assert_eq!(bottom.cubes[0].size(), [20.0, 16.0, 2.0]);
        for name in ["front", "back", "left", "right"] {
            let part = m.get(name).unwrap();
            assert_eq!(part.cubes[0].tex_offs, [0, 0]);
            assert_eq!(part.cubes[0].size(), [16.0, 8.0, 2.0]);
        }
        assert_eq!(m.get("front").unwrap().origin, [-9.0, 4.0, 0.0]);
        assert_eq!(m.get("back").unwrap().origin, [9.0, 4.0, 0.0]);
        assert_eq!(m.get("left").unwrap().origin, [0.0, 4.0, -7.0]);
        assert_eq!(m.get("right").unwrap().origin, [0.0, 4.0, 7.0]);
    }

    /// UV exacts de la coque `texOffs(0,10)` (20×16×2) sur 64×32.
    #[test]
    fn uv_coque_exacts() {
        let model = build();
        let cube = &model.get("bottom").unwrap().cubes[0];
        let north = cube.face_uv_rect(Face::North, tex_size());
        assert!((north.0[0] - 2.0 / 64.0).abs() < 1e-6);
        assert!((north.1[0] - 22.0 / 64.0).abs() < 1e-6);
        assert!((north.0[1] - 12.0 / 32.0).abs() < 1e-6);
        assert!((north.1[1] - 28.0 / 32.0).abs() < 1e-6);
    }

    #[test]
    fn template_stable() {
        assert_eq!(template() as *const ModelPart, template() as *const ModelPart);
    }
}
