// render/entity/models/pufferfish_mid.rs - Famille `PufferfishMidModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.PufferfishMidModel.createBodyLayer`
// (`LayerDefinitions.PUFFERFISH_MEDIUM`, texture 32x32) — état gonflé 1
// (`Pufferfish.STATE_MID`) de `ModelKind::Pufferfish` ; géométrie choisie par
// `entity_layers_ext` selon `EntityAnimationState::puffer_puff_state`.
//
// 11 boîtes (`createBodyLayer`, p. 22-46) :
//   body(0,22,0) texOffs(12,22) box(-2.5,-5,-2.5, 5,5,5)
//   right_blue_fin(-2.5,17,-1.5) texOffs(24,0) box(-2,0,0, 2,0,2)
//   left_blue_fin(2.5,17,-1.5)   texOffs(24,3) box( 0,0,0, 2,0,2)
//   top_front_fin(0,17,-2.5)     texOffs(15,16) box(-2.5,-1,0, 5,1,1) rot x=π/4
//   top_back_fin(0,17,2.5)       texOffs(10,16) box(-2.5,-1,-1, 5,1,1) rot x=-π/4
//   right_front_fin(-2.5,22,-2.5) texOffs(8,16) box(-1,-5,0, 1,5,1) rot y=-π/4
//   right_back_fin(-2.5,22,2.5)   texOffs(8,16) box(-1,-5,0, 1,5,1) rot y=π/4
//   left_back_fin(2.5,22,2.5)     texOffs(4,16) box(0,-5,0, 1,5,1) rot y=-π/4
//   left_front_fin(2.5,22,-2.5)   texOffs(0,16) box(0,-5,0, 1,5,1) rot y=π/4
//   bottom_back_fin(0.5,22,2.5)   texOffs(8,22) box(0,0,0, 1,1,1) rot x=π/4
//   bottom_front_fin(0,22,-2.5)   texOffs(17,21) box(-2.5,0,0, 5,1,1) rot x=-π/4
//
// `setupAnim` (l. 60-63) : `right_blue_fin.zRot = -0.2 + 0.4·sin(age×0.2)`,
// `left_blue_fin.zRot = 0.2 - 0.4·sin(age×0.2)` — mêmes noms et formule que
// `PufferfishBigModel`, portés par `pufferfish_big::part_pose_ext`.
use super::ModelPart;

/// `PufferfishMidModel.createBodyLayer` : 11 boîtes.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 22.0, 0.0]).add_box([12, 22], [-2.5, -5.0, -2.5], [5.0, 5.0, 5.0]),
        )
        .child(
            "right_blue_fin",
            ModelPart::new([-2.5, 17.0, -1.5]).add_box([24, 0], [-2.0, 0.0, 0.0], [2.0, 0.0, 2.0]),
        )
        .child(
            "left_blue_fin",
            ModelPart::new([2.5, 17.0, -1.5]).add_box([24, 3], [0.0, 0.0, 0.0], [2.0, 0.0, 2.0]),
        )
        .child(
            "top_front_fin",
            ModelPart::new([0.0, 17.0, -2.5])
                .rotated([45.0, 0.0, 0.0])
                .add_box([15, 16], [-2.5, -1.0, 0.0], [5.0, 1.0, 1.0]),
        )
        .child(
            "top_back_fin",
            ModelPart::new([0.0, 17.0, 2.5])
                .rotated([-45.0, 0.0, 0.0])
                .add_box([10, 16], [-2.5, -1.0, -1.0], [5.0, 1.0, 1.0]),
        )
        .child(
            "right_front_fin",
            ModelPart::new([-2.5, 22.0, -2.5])
                .rotated([0.0, -45.0, 0.0])
                .add_box([8, 16], [-1.0, -5.0, 0.0], [1.0, 5.0, 1.0]),
        )
        .child(
            "right_back_fin",
            ModelPart::new([-2.5, 22.0, 2.5])
                .rotated([0.0, 45.0, 0.0])
                .add_box([8, 16], [-1.0, -5.0, 0.0], [1.0, 5.0, 1.0]),
        )
        .child(
            "left_back_fin",
            ModelPart::new([2.5, 22.0, 2.5])
                .rotated([0.0, -45.0, 0.0])
                .add_box([4, 16], [0.0, -5.0, 0.0], [1.0, 5.0, 1.0]),
        )
        .child(
            "left_front_fin",
            ModelPart::new([2.5, 22.0, -2.5])
                .rotated([0.0, 45.0, 0.0])
                .add_box([0, 16], [0.0, -5.0, 0.0], [1.0, 5.0, 1.0]),
        )
        .child(
            "bottom_back_fin",
            ModelPart::new([0.5, 22.0, 2.5])
                .rotated([45.0, 0.0, 0.0])
                .add_box([8, 22], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
        )
        .child(
            "bottom_front_fin",
            ModelPart::new([0.0, 22.0, -2.5])
                .rotated([-45.0, 0.0, 0.0])
                .add_box([17, 21], [-2.5, 0.0, 0.0], [5.0, 1.0, 1.0]),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}
