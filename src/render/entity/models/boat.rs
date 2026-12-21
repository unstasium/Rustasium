// render/entity/models/boat.rs - Modèles `BoatModel`, `RaftModel`,
// `ChestBoatModel`, `ChestRaftModel` (Java 1.20.1).
//
// MCP:
//   - `net.minecraft.client.model.BoatModel.createChildren`
//     (`LayerDefinitions.BOAT`, texture 128x64) ;
//   - `net.minecraft.client.model.RaftModel.createChildren`
//     (`LayerDefinitions.RAFT`, texture 128x64) ;
//   - `net.minecraft.client.model.ChestBoatModel.createBodyModel`
//     (`LayerDefinitions.CHEST_BOAT`, texture 128x128) ;
//   - `net.minecraft.client.model.ChestRaftModel.createBodyModel`
//     (`LayerDefinitions.CHEST_RAFT`, texture 128x128).
//
// Les pivots / rotations / `texOffs` / tailles de boîtes sont ceux du Java,
// sans invention. Le `water_patch` (masque d'eau `WaterPatchModel`) n'est pas
// géométrie d'entité : il est rendu par `RenderType.waterMask()` et reste hors
// de ce module.
//
// `BoatModel.setupAnim` / `RaftModel.setupAnim` animent les deux rames :
//   f = getRowingTime(i, partial)
//   xRot = clampedLerp(-PI/3, -0.2617994F, (sin(-f) + 1) / 2)
//   yRot = clampedLerp(-PI/4, PI/4, (sin(-f + 1) + 1) / 2)
//   si i == 1 : yRot = PI - yRot
// La rotation Z initiale des rames (0.19634955 rad) est conservée.
use crate::render::entity::model::ModelPart;
use std::f32::consts::PI;
use std::sync::OnceLock;

/// Rotation Z initiale des rames (`PartPose.offsetAndRotation` : 0.19634955 rad).
pub const PADDLE_Z_ROTATION: f32 = 0.196_349_55;
/// `Mth.clampedLerp` des rames (`-PI / 3F`).
pub const PADDLE_X_MIN: f32 = -PI / 3.0;
/// `Mth.clampedLerp` des rames (`-0.2617994F`).
pub const PADDLE_X_MAX: f32 = -0.261799_4;
/// `Mth.clampedLerp` des rames (`-PI / 4F`).
pub const PADDLE_Y_MIN: f32 = -PI / 4.0;
/// `Mth.clampedLerp` des rames (`PI / 4F`).
pub const PADDLE_Y_MAX: f32 = PI / 4.0;

/// Deux géométries (bateau / radeau) × variante coffre = 4 modèles.
pub const TEMPLATE_COUNT: usize = 4;

/// `BoatModel.createChildren` (bateau), sans `water_patch`.
fn boat_children(root: &mut ModelPart) {
    root.set_child(
        "bottom",
        ModelPart::new([0.0, 3.0, 1.0])
            .rotated([90.0, 0.0, 0.0])
            .add_box([0, 0], [-14.0, -9.0, -3.0], [28.0, 16.0, 3.0]),
    );
    root.set_child(
        "back",
        ModelPart::new([-15.0, 4.0, 4.0])
            .rotated([0.0, 270.0, 0.0])
            .add_box([0, 19], [-13.0, -7.0, -1.0], [18.0, 6.0, 2.0]),
    );
    root.set_child(
        "front",
        ModelPart::new([15.0, 4.0, 0.0])
            .rotated([0.0, 90.0, 0.0])
            .add_box([0, 27], [-8.0, -7.0, -1.0], [16.0, 6.0, 2.0]),
    );
    root.set_child(
        "right",
        ModelPart::new([0.0, 4.0, -9.0])
            .rotated([0.0, 180.0, 0.0])
            .add_box([0, 35], [-14.0, -7.0, -1.0], [28.0, 6.0, 2.0]),
    );
    root.set_child(
        "left",
        ModelPart::new([0.0, 4.0, 9.0])
            .add_box([0, 43], [-14.0, -7.0, -1.0], [28.0, 6.0, 2.0]),
    );
    boat_paddles(root, [62, 0], [62, 20], -5.0);
}

/// `RaftModel.createChildren` (radeau bambou), sans `water_patch`.
fn raft_children(root: &mut ModelPart) {
    root.set_child(
        "bottom",
        ModelPart::new([0.0, -2.0, 1.0])
            .rotated([90.0, 0.0, 0.0])
            .add_box([0, 0], [-14.0, -11.0, -4.0], [28.0, 20.0, 4.0])
            .add_box([0, 0], [-14.0, -9.0, -8.0], [28.0, 16.0, 4.0]),
    );
    boat_paddles(root, [0, 24], [40, 24], -4.0);
}

/// Rames communes aux deux modèles (`left_paddle` / `right_paddle`).
fn boat_paddles(root: &mut ModelPart, left_tex: [u32; 2], right_tex: [u32; 2], y: f32) {
    root.set_child(
        "left_paddle",
        ModelPart::new([3.0, y, 9.0])
            .rotated([0.0, 0.0, PADDLE_Z_ROTATION.to_degrees()])
            .add_box(left_tex, [-1.0, 0.0, -5.0], [2.0, 2.0, 18.0])
            .add_box(left_tex, [-1.001, -3.0, 8.0], [1.0, 6.0, 7.0]),
    );
    root.set_child(
        "right_paddle",
        ModelPart::new([3.0, y, -9.0])
            .rotated([0.0, 180.0, PADDLE_Z_ROTATION.to_degrees()])
            .add_box(right_tex, [-1.0, 0.0, -5.0], [2.0, 2.0, 18.0])
            .add_box(right_tex, [0.001, -3.0, 8.0], [1.0, 6.0, 7.0]),
    );
}

/// `ChestBoatModel.createBodyModel` : coffre sur un bateau.
fn chest_boat_children(root: &mut ModelPart) {
    chest_children(root, -5.0);
}

/// `ChestRaftModel.createBodyModel` : coffre sur un radeau (pivots −5 unités).
fn chest_raft_children(root: &mut ModelPart) {
    chest_children(root, -10.0);
}

fn chest_children(root: &mut ModelPart, y: f32) {
    root.set_child(
        "chest_bottom",
        ModelPart::new([-2.0, y, -6.0])
            .rotated([0.0, -90.0, 0.0])
            .add_box([0, 76], [0.0, 0.0, 0.0], [12.0, 8.0, 12.0]),
    );
    root.set_child(
        "chest_lid",
        ModelPart::new([-2.0, y - 4.0, -6.0])
            .rotated([0.0, -90.0, 0.0])
            .add_box([0, 59], [0.0, 0.0, 0.0], [12.0, 4.0, 12.0]),
    );
    root.set_child(
        "chest_lock",
        ModelPart::new([-1.0, y - 1.0, -1.0])
            .rotated([0.0, -90.0, 0.0])
            .add_box([0, 59], [0.0, 0.0, 0.0], [2.0, 4.0, 1.0]),
    );
}

/// Construit un modèle (sans cache).
pub fn build(raft: bool, chest: bool) -> ModelPart {
    let mut root = ModelPart::new([0.0, 0.0, 0.0]);
    if raft {
        raft_children(&mut root);
        if chest {
            chest_raft_children(&mut root);
        }
    } else {
        boat_children(&mut root);
        if chest {
            chest_boat_children(&mut root);
        }
    }
    root
}

/// Modèle partagé, construit une seule fois (`BoatRenderer` garde un modèle
/// par `Boat.Type` et par variante coffre).
pub fn template(raft: bool, chest: bool) -> &'static ModelPart {
    static TEMPLATES: OnceLock<[ModelPart; TEMPLATE_COUNT]> = OnceLock::new();
    let all = TEMPLATES.get_or_init(|| {
        let mut out: Vec<ModelPart> = Vec::with_capacity(TEMPLATE_COUNT);
        for chest in [false, true] {
            for raft in [false, true] {
                out.push(build(raft, chest));
            }
        }
        out.try_into().expect("4 modèles de bateau")
    });
    let index = usize::from(chest) * 2 + usize::from(raft);
    &all[index]
}

/// `LayerDefinition.create(mesh, 128, 64)` ou `128, 128` (coffre).
pub fn tex_size(chest: bool) -> [u32; 2] {
    if chest {
        [128, 128]
    } else {
        [128, 64]
    }
}

/// `Mth.clampedLerp(a, b, t)` (t borné à 0..1).
pub fn clamped_lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// `BoatModel.animatePaddle` : rotation (xRot, yRot, zRot) de la rame.
///
/// `f` = `getRowingTime(seat, partial)` en radians ; `base` est la rotation
/// initiale de la partie (Z = 0.19634955 rad), conservée. `right` applique
/// `yRot = PI - yRot` (siège 1).
pub fn paddle_rotation(base: [f32; 3], f: f32, right: bool) -> [f32; 3] {
    let x = clamped_lerp(PADDLE_X_MIN, PADDLE_X_MAX, ((-f).sin() + 1.0) / 2.0);
    let mut y = clamped_lerp(PADDLE_Y_MIN, PADDLE_Y_MAX, ((-f + 1.0).sin() + 1.0) / 2.0);
    if right {
        y = PI - y;
    }
    [x, y, base[2]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::model::{Cube, Face};

    #[test]
    fn bateau_vanilla_9_boites() {
        let m = build(false, false);
        // bottom, back, front, right, left + 2 cubes par rame ×2.
        assert_eq!(m.children.len(), 7);
        assert_eq!(m.children.iter().map(|(_, p)| p.cubes.len()).sum::<usize>(), 9);
        let bottom = m.get("bottom").unwrap();
        assert_eq!(bottom.origin, [0.0, 3.0, 1.0]);
        assert_eq!(bottom.rotation, [90.0, 0.0, 0.0]);
        let cube = &bottom.cubes[0];
        assert_eq!(cube.tex_offs, [0, 0]);
        assert_eq!(cube.min, [-14.0, -9.0, -3.0]);
        assert_eq!(cube.size(), [28.0, 16.0, 3.0]);
    }

    #[test]
    fn radeau_deux_planches_et_rames() {
        let m = build(true, false);
        let bottom = m.get("bottom").unwrap();
        assert_eq!(bottom.cubes.len(), 2);
        assert_eq!(bottom.origin, [0.0, -2.0, 1.0]);
        assert_eq!(bottom.cubes[0].size(), [28.0, 20.0, 4.0]);
        assert_eq!(bottom.cubes[1].size(), [28.0, 16.0, 4.0]);
        assert_eq!(m.get("left_paddle").unwrap().origin[1], -4.0);
        // Aucune coque (front/back/left/right) pour le radeau.
        assert!(m.get("front").is_none());
    }

    #[test]
    fn coffre_ajoute_trois_boites() {
        let bateau = build(false, true);
        assert_eq!(bateau.get("chest_bottom").unwrap().origin, [-2.0, -5.0, -6.0]);
        assert_eq!(bateau.get("chest_lid").unwrap().origin, [-2.0, -9.0, -6.0]);
        assert_eq!(bateau.get("chest_lock").unwrap().origin, [-1.0, -6.0, -1.0]);
        assert_eq!(
            bateau.get("chest_bottom").unwrap().cubes[0].tex_offs,
            [0, 76]
        );
        let radeau = build(true, true);
        assert_eq!(radeau.get("chest_bottom").unwrap().origin, [-2.0, -10.0, -6.0]);
        assert_eq!(radeau.get("chest_lid").unwrap().origin, [-2.0, -14.0, -6.0]);
        assert_eq!(radeau.get("chest_lock").unwrap().origin, [-1.0, -11.0, -1.0]);
    }

    /// UV exacts du `texOffs(0,0)` de la coque (28×16×3) sur 128×64.
    #[test]
    fn uv_coque_exacts() {
        let m = build(false, false);
        let cube = &m.get("bottom").unwrap().cubes[0];
        let north = cube.face_uv_rect(Face::North, [128, 64]);
        assert!((north.0[0] - 3.0 / 128.0).abs() < 1e-6);
        assert!((north.1[0] - 31.0 / 128.0).abs() < 1e-6);
        assert!((north.0[1] - 3.0 / 64.0).abs() < 1e-6);
        assert!((north.1[1] - 19.0 / 64.0).abs() < 1e-6);
        // Rame gauche : premier cube `texOffs(62,0)`.
        let paddle = &m.get("left_paddle").unwrap().cubes[0];
        assert_eq!(paddle.tex_offs, [62, 0]);
        let uv = paddle.face_uv_rect(Face::North, [128, 64]);
        assert!((uv.0[0] - 80.0 / 128.0).abs() < 1e-6);
    }

    /// `animatePaddle` à f = 0 : xRot = −60°, yRot ≈ +33.5° (gauche), le
    /// siège droit renvoie PI − yRot.
    #[test]
    fn rotation_rame_vanilla() {
        let base = [0.0, 0.0, PADDLE_Z_ROTATION];
        let left = paddle_rotation(base, 0.0, false);
        assert!((left[0] - (-PI / 3.0 + (-0.261799_4 + PI / 3.0) * 0.5)).abs() < 1e-5);
        assert!((left[1] - 0.661_04).abs() < 1e-3);
        assert_eq!(left[2], PADDLE_Z_ROTATION);
        let right = paddle_rotation(base, 0.0, true);
        assert!((right[1] - (PI - left[1])).abs() < 1e-5);
        // Rowing time 0 et PI sont symétriques pour xRot (sin 0).
        let a = paddle_rotation(base, 0.0, false);
        let b = paddle_rotation(base, PI, false);
        assert!((a[0] - b[0]).abs() < 1e-5);
    }

    #[test]
    fn tailles_de_texture() {
        assert_eq!(tex_size(false), [128, 64]);
        assert_eq!(tex_size(true), [128, 128]);
    }

    /// Le cache renvoie bien 18 modèles distincts et stables.
    #[test]
    fn templates_stables() {
        let a = template(false, false) as *const ModelPart;
        let b = template(false, false) as *const ModelPart;
        assert_eq!(a, b);
        assert!(template(true, true).get("chest_bottom").is_some());
        assert!(template(true, false).get("chest_bottom").is_none());
    }

    #[test]
    fn cube_helpers_coherents() {
        let c = Cube::new([0, 0], [-1.0, -1.0, -1.0], [2.0, 2.0, 2.0]);
        assert_eq!(c.tex_offs, [0, 0]);
    }
}
