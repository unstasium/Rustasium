// render/entity/models/quadruped.rs - Base partagée `QuadrupedModel`
// (Java 1.20.1, textures 64x32).
//
//   `QuadrupedModel.createBodyMesh(legHeight, CubeDeformation.NONE)` :
//     head  texOffs(0, 0)  box(-4, -4, -8, 8, 8, 8)  pivot (0, 18-h, -6)
//     body  texOffs(28,8)  box(-5,-10, -7, 10,16, 8) pivot (0, 17-h, 2) rot x=90°
//     pattes texOffs(0,16) box(-2, 0, -2, 4, h, 4) :
//       right_hind_leg (-3, 24-h,  7)   left_hind_leg (3, 24-h,  7)
//       right_front_leg(-3, 24-h, -5)   left_front_leg(3, 24-h, -5)
//
// Les ports exacts de `CowModel`/`PigModel`/`SheepModel` vivent dans
// `cow.rs`/`pig.rs`/`sheep.rs` (qui réutilisent `create_body_mesh` et ce
// `part_rotation`). Les builders `cow()`/`pig()`/`sheep()` restent exposés ici
// pour les familles provisoires qui les réutilisent encore (goat, camel,
// wolf, fox, …) jusqu'à leur portage.
//
// `QuadrupedModel.setupAnim` (pattes opposées + tête) est partagé par les
// familles `cow.rs`, `pig.rs`, `sheep.rs` via `part_rotation`. **Le corps ne
// tourne pas** : Vanilla applique `head.yRot = netHeadYaw` et ne touche jamais
// `body.yRot` (le suivi de `yBodyRot` est fait par `Mob.tickHeadTurn` en amont,
// pas par le modèle).
use super::{clamp_head_yaw, swing, AnimParams, LEG_SWING};
use crate::render::entity::model::ModelPart;
use std::f32::consts::{PI, TAU};

/// Texture de la vache (`assets/minecraft/textures/entity/cow/cow.png`).
pub const COW_TEXTURE: &str = "minecraft/textures/entity/cow/cow.png";
/// Texture du cochon (`assets/minecraft/textures/entity/pig/pig.png`).
pub const PIG_TEXTURE: &str = "minecraft/textures/entity/pig/pig.png";
/// Texture du mouton (`assets/minecraft/textures/entity/sheep/sheep.png`).
pub const SHEEP_TEXTURE: &str = "minecraft/textures/entity/sheep/sheep.png";

/// `QuadrupedModel.createBodyMesh(legHeight, CubeDeformation.NONE)`.
pub fn create_body_mesh(leg_height: f32) -> ModelPart {
    let leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([0, 16], [-2.0, 0.0, -2.0], [4.0, leg_height, 4.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 18.0 - leg_height, -6.0]).add_box(
                [0, 0],
                [-4.0, -4.0, -8.0],
                [8.0, 8.0, 8.0],
            ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 17.0 - leg_height, 2.0])
                .rotated([90.0, 0.0, 0.0])
                .add_box([28, 8], [-5.0, -10.0, -7.0], [10.0, 16.0, 8.0]),
        )
        .child("right_hind_leg", leg([-3.0, 24.0 - leg_height, 7.0]))
        .child("left_hind_leg", leg([3.0, 24.0 - leg_height, 7.0]))
        .child("right_front_leg", leg([-3.0, 24.0 - leg_height, -5.0]))
        .child("left_front_leg", leg([3.0, 24.0 - leg_height, -5.0]))
}

/// `CowModel.createBodyLayer` (pas de `createBodyMesh` : boîtes propres).
pub fn cow() -> ModelPart {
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

/// `PigModel.createBodyLayer(NONE)` : `createBodyMesh(6)` + tête remplacée
/// (`addOrReplaceChild`).
pub fn pig() -> ModelPart {
    let mut root = create_body_mesh(6.0);
    root.set_child(
        "head",
        ModelPart::new([0.0, 12.0, -6.0])
            .add_box([0, 0], [-4.0, -4.0, -8.0], [8.0, 8.0, 8.0])
            .add_box([16, 16], [-2.0, 0.0, -9.0], [4.0, 3.0, 1.0]),
    );
    root
}

/// `SheepModel.createBodyLayer` : `createBodyMesh(12)` + tête et corps remplacés.
pub fn sheep() -> ModelPart {
    let mut root = create_body_mesh(12.0);
    root.set_child(
        "head",
        ModelPart::new([0.0, 6.0, -8.0]).add_box([0, 0], [-3.0, -4.0, -6.0], [6.0, 6.0, 8.0]),
    );
    root.set_child(
        "body",
        ModelPart::new([0.0, 5.0, 2.0])
            .rotated([90.0, 0.0, 0.0])
            .add_box([28, 8], [-4.0, -10.0, -7.0], [8.0, 16.0, 6.0]),
    );
    root
}

/// Rotation d'une partie (`QuadrupedModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
///
/// Exactement Java : `head.xRot = headPitch`, `head.yRot = netHeadYaw` (sans
/// écrêtage dans `LivingEntityRenderer`), et **aucune** rotation du corps.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        "head" => [pitch, yaw, 0.0],
        "right_hind_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        "left_hind_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "right_front_leg" => [swing(phase + PI, amount, LEG_SWING), 0.0, 0.0],
        "left_front_leg" => [swing(phase, amount, LEG_SWING), 0.0, 0.0],
        _ => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `createBodyMesh(6)` (cochon) : tête/corps/pattes aux pivots Vanilla.
    #[test]
    fn boites_quadrupede_generique() {
        let m = create_body_mesh(6.0);
        assert_eq!(m.get("head").unwrap().origin, [0.0, 12.0, -6.0]);
        assert_eq!(m.get("body").unwrap().origin, [0.0, 11.0, 2.0]);
        assert_eq!(m.get("body").unwrap().rotation, [90.0, 0.0, 0.0]);
        assert_eq!(m.get("right_hind_leg").unwrap().origin, [-3.0, 18.0, 7.0]);
        assert_eq!(m.get("left_front_leg").unwrap().origin, [3.0, 18.0, -5.0]);
        assert_eq!(
            m.get("right_hind_leg").unwrap().cubes[0].max,
            [2.0, 6.0, 2.0]
        );
    }

    /// Vache : 3 cubes de tête (crâne + 2 cornes) et 2 de corps (corps + pis).
    #[test]
    fn boites_vache_vanilla() {
        let c = cow();
        assert_eq!(c.get("head").unwrap().cubes.len(), 3);
        assert_eq!(c.get("head").unwrap().cubes[0].tex_offs, [0, 0]);
        assert_eq!(c.get("head").unwrap().cubes[0].max, [4.0, 4.0, 0.0]);
        // Cornes : 1x3x1 de part et d'autre du crâne (texOffs 22,0).
        assert_eq!(c.get("head").unwrap().cubes[1].min, [-5.0, -5.0, -4.0]);
        assert_eq!(c.get("head").unwrap().cubes[2].min, [4.0, -5.0, -4.0]);
        assert_eq!(c.get("body").unwrap().cubes.len(), 2);
        assert_eq!(c.get("body").unwrap().cubes[0].tex_offs, [18, 4]);
        assert_eq!(c.get("body").unwrap().cubes[0].max, [6.0, 8.0, 3.0]);
        assert_eq!(c.get("body").unwrap().cubes[1].tex_offs, [52, 0]);
        assert_eq!(c.get("right_hind_leg").unwrap().origin, [-4.0, 12.0, 7.0]);
        assert_eq!(c.get("right_front_leg").unwrap().origin, [-4.0, 12.0, -6.0]);
        assert_eq!(
            c.get("left_hind_leg").unwrap().cubes[0].max,
            [2.0, 12.0, 2.0]
        );
    }

    /// Cochon : tête 8x8x8 + groin 4x3x1 (texOffs 16,16), pattes hautes de 6.
    #[test]
    fn boites_cochon_vanilla() {
        let p = pig();
        assert_eq!(p.get("head").unwrap().cubes.len(), 2);
        assert_eq!(p.get("head").unwrap().cubes[1].tex_offs, [16, 16]);
        assert_eq!(p.get("head").unwrap().cubes[1].min, [-2.0, 0.0, -9.0]);
        assert_eq!(p.get("head").unwrap().cubes[1].max, [2.0, 3.0, -8.0]);
        assert_eq!(p.get("body").unwrap().cubes[0].tex_offs, [28, 8]);
        assert_eq!(
            p.get("right_hind_leg").unwrap().cubes[0].max,
            [2.0, 6.0, 2.0]
        );
    }

    /// Mouton : tête 6x6x8, corps 8x16x6, pattes hautes de 12.
    #[test]
    fn boites_mouton_vanilla() {
        let s = sheep();
        assert_eq!(s.get("head").unwrap().cubes.len(), 1);
        assert_eq!(s.get("head").unwrap().cubes[0].min, [-3.0, -4.0, -6.0]);
        assert_eq!(s.get("head").unwrap().cubes[0].max, [3.0, 2.0, 2.0]);
        assert_eq!(s.get("body").unwrap().cubes[0].tex_offs, [28, 8]);
        assert_eq!(s.get("body").unwrap().cubes[0].max, [4.0, 6.0, -1.0]);
        assert_eq!(
            s.get("right_hind_leg").unwrap().cubes[0].max,
            [2.0, 12.0, 2.0]
        );
        assert_eq!(s.get("left_front_leg").unwrap().origin, [3.0, 12.0, -5.0]);
    }
}
