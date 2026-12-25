// render/entity/models/pufferfish_small.rs - Famille `PufferfishSmallModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.PufferfishSmallModel.createBodyLayer`
// (`LayerDefinitions.PUFFERFISH_SMALL`, texture 32x32) — état non gonflé
// (`Pufferfish.STATE_SMALL`) de `ModelKind::Pufferfish` ; géométrie choisie
// par `entity_layers_ext` selon `EntityAnimationState::puffer_puff_state`.
//
// 6 boîtes (`createBodyLayer`, l. 31-38) :
//   body(0,23,0)        texOffs(0,27)  box(-1.5,-2,-1.5, 3,2,3)
//   right_eye(0,20,0)   texOffs(24,6)  box(-1.5,0,-1.5, 1,1,1)
//   left_eye(0,20,0)    texOffs(28,6)  box(0.5,0,-1.5, 1,1,1)
//   back_fin(0,22,1.5)  texOffs(-3,0)  box(-1.5,0,0, 3,0,3)
//   right_fin(-1.5,22,-1.5) texOffs(25,0) box(-1,0,0, 1,0,2)
//   left_fin(1.5,22,-1.5)   texOffs(25,0) box( 0,0,0, 1,0,2)
//
// Écart documenté : `texOffs(-3, 0)` de `back_fin` (uv négatif avant `u+d`)
// n'est pas représentable avec `Cube.tex_offs: [u32; 2]` ; calé sur `[0, 0]`
// comme `SalmonModel.right_fin` (`texOffs(-4,0)`), faces visibles identiques
// au découpage `d=3, w=3, h=0` de Vanilla (u=0..3 sur DOWN/UP, 0..3 sur
// NORTH/EAST).
//
// `setupAnim` (l. 50-53) : `right_fin.zRot = -0.2 + 0.4·sin(age×0.2)`,
// `left_fin.zRot = 0.2 - 0.4·sin(age×0.2)` — porté par
// `pufferfish_big::part_pose_ext_state`.
use super::ModelPart;

/// `PufferfishSmallModel.createBodyLayer` : 6 boîtes.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 23.0, 0.0]).add_box([0, 27], [-1.5, -2.0, -1.5], [3.0, 2.0, 3.0]),
        )
        .child(
            "right_eye",
            ModelPart::new([0.0, 20.0, 0.0]).add_box([24, 6], [-1.5, 0.0, -1.5], [1.0, 1.0, 1.0]),
        )
        .child(
            "left_eye",
            ModelPart::new([0.0, 20.0, 0.0]).add_box([28, 6], [0.5, 0.0, -1.5], [1.0, 1.0, 1.0]),
        )
        .child(
            "back_fin",
            ModelPart::new([0.0, 22.0, 1.5]).add_box([0, 0], [-1.5, 0.0, 0.0], [3.0, 0.0, 3.0]),
        )
        .child(
            "right_fin",
            ModelPart::new([-1.5, 22.0, -1.5]).add_box([25, 0], [-1.0, 0.0, 0.0], [1.0, 0.0, 2.0]),
        )
        .child(
            "left_fin",
            ModelPart::new([1.5, 22.0, -1.5]).add_box([25, 0], [0.0, 0.0, 0.0], [1.0, 0.0, 2.0]),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}
