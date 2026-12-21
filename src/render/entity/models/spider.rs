// render/entity/models/spider.rs - Famille `SpiderModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SpiderModel` — kinds `ModelKind::Spider`,
// `ModelKind::CaveSpider` (`LayerDefinitions` : les deux partagent
// `layerdefinition18 = SpiderModel.createSpiderBodyLayer()`).
//
//   `createSpiderBodyLayer()` (LayerDefinition.create(mesh, 64, 32)) :
//     head   texOffs(32, 4) box(-4, -4, -8, 8, 8, 8)  pivot (0, 15, -3)
//     body0  texOffs( 0, 0) box(-3, -3, -3, 6, 6, 6)  pivot (0, 15,  0)
//     body1  texOffs( 0,12) box(-5, -4, -6, 10, 8,12) pivot (0, 15,  9)
//     pattes texOffs(18, 0) box(-15,-1,-1,16,2,2) :
//       droite (-4, 15, z)          gauche (4, 15, z) mirroir
//       z = 2 (hind), 1 (middle hind), 0 (middle front), -1 (front)
//
//   `setupAnim` : tête (lacet + tangage), pattes fixes en lacet/roulis de repos
//   (`±π/4`, `±0.58119464`, `±π/8`) puis marche `cos(limbSwing * 0.6662F * 2)`
//   (lacet) et `|sin(limbSwing * 0.6662F)|` (roulis), opposée entre pattes.
//
// Convention d'angles (comme `creeper.rs`) : `part_rotation` renvoie des
// radians pour les composantes animées, `base` (pivots du build, en degrés)
// est conservé pour les composantes non touchées par `setupAnim`.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::model::ModelPart;
use std::f32::consts::{PI, TAU};

/// `SpiderModel.createSpiderBodyLayer()`.
pub fn build() -> ModelPart {
    let right_leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box([18, 0], [-15.0, -1.0, -1.0], [16.0, 2.0, 2.0])
    };
    let left_leg = |origin: [f32; 3]| {
        ModelPart::new(origin).add_box_mirrored([18, 0], [-1.0, -1.0, -1.0], [16.0, 2.0, 2.0])
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 15.0, -3.0]).add_box([32, 4], [-4.0, -4.0, -8.0], [8.0, 8.0, 8.0]),
        )
        .child(
            "body0",
            ModelPart::new([0.0, 15.0, 0.0]).add_box([0, 0], [-3.0, -3.0, -3.0], [6.0, 6.0, 6.0]),
        )
        .child(
            "body1",
            ModelPart::new([0.0, 15.0, 9.0]).add_box(
                [0, 12],
                [-5.0, -4.0, -6.0],
                [10.0, 8.0, 12.0],
            ),
        )
        .child("right_hind_leg", right_leg([-4.0, 15.0, 2.0]))
        .child("left_hind_leg", left_leg([4.0, 15.0, 2.0]))
        .child("right_middle_hind_leg", right_leg([-4.0, 15.0, 1.0]))
        .child("left_middle_hind_leg", left_leg([4.0, 15.0, 1.0]))
        .child("right_middle_front_leg", right_leg([-4.0, 15.0, 0.0]))
        .child("left_middle_front_leg", left_leg([4.0, 15.0, 0.0]))
        .child("right_front_leg", right_leg([-4.0, 15.0, -1.0]))
        .child("left_front_leg", left_leg([4.0, 15.0, -1.0]))
}

/// `LayerDefinition.create(mesh, 64, 32)`.
pub fn tex_size() -> [u32; 2] {
    [64, 32]
}

/// Rotation d'une partie (`SpiderModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `limbSwing * 0.6662F` : la phase 0..1 (un cycle = 2π) des autres familles.
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    // `limbSwing * 0.6662F * 2.0F` (les pattes avancent au double du pas).
    let swing2 = phase * 2.0;
    let f3 = -(swing2.cos() * 0.4) * amount;
    let f4 = -((swing2 + PI).cos() * 0.4) * amount;
    let f5 = -((swing2 + PI / 2.0).cos() * 0.4) * amount;
    let f6 = -((swing2 + PI * 1.5).cos() * 0.4) * amount;
    let f7 = (phase.sin() * 0.4).abs() * amount;
    let f8 = ((phase + PI).sin() * 0.4).abs() * amount;
    let f9 = ((phase + PI / 2.0).sin() * 0.4).abs() * amount;
    let f10 = ((phase + PI * 1.5).sin() * 0.4).abs() * amount;

    match name {
        // Tête : lacet + tangage absolus (z conservé).
        "head" => [pitch, yaw, base[2]],
        // Pattes : lacet de repos + marche, roulis de repos + `|sin|`.
        "right_hind_leg" => [base[0], PI / 4.0 + f3, -PI / 4.0 + f7],
        "left_hind_leg" => [base[0], -PI / 4.0 - f3, PI / 4.0 - f7],
        "right_middle_hind_leg" => [base[0], PI / 8.0 + f4, -0.58119464 + f8],
        "left_middle_hind_leg" => [base[0], -PI / 8.0 - f4, 0.58119464 - f8],
        "right_middle_front_leg" => [base[0], -PI / 8.0 + f5, -0.58119464 + f9],
        "left_middle_front_leg" => [base[0], PI / 8.0 - f5, 0.58119464 - f9],
        "right_front_leg" => [base[0], -PI / 4.0 + f6, -PI / 4.0 + f10],
        "left_front_leg" => [base[0], PI / 4.0 - f6, PI / 4.0 - f10],
        _ => base,
    }
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boîtes et pivots exacts de `createSpiderBodyLayer` : 11 cubes (tête,
    /// 2 corps, 8 pattes), pattes à y = 15.
    #[test]
    fn boites_spider_vanilla() {
        let m = build();
        let cubes: usize = m.children.iter().map(|(_, p)| p.cubes.len()).sum();
        assert_eq!(cubes, 11);
        assert_eq!(m.get("head").unwrap().origin, [0.0, 15.0, -3.0]);
        assert_eq!(m.get("head").unwrap().cubes[0].tex_offs, [32, 4]);
        assert_eq!(m.get("head").unwrap().cubes[0].min, [-4.0, -4.0, -8.0]);
        assert_eq!(m.get("body0").unwrap().cubes[0].max, [3.0, 3.0, 3.0]);
        assert_eq!(m.get("body1").unwrap().origin, [0.0, 15.0, 9.0]);
        assert_eq!(m.get("body1").unwrap().cubes[0].tex_offs, [0, 12]);
        assert_eq!(m.get("body1").unwrap().cubes[0].max, [5.0, 4.0, 6.0]);
        for (name, origin) in [
            ("right_hind_leg", [-4.0, 15.0, 2.0]),
            ("left_hind_leg", [4.0, 15.0, 2.0]),
            ("right_middle_hind_leg", [-4.0, 15.0, 1.0]),
            ("left_middle_hind_leg", [4.0, 15.0, 1.0]),
            ("right_middle_front_leg", [-4.0, 15.0, 0.0]),
            ("left_middle_front_leg", [4.0, 15.0, 0.0]),
            ("right_front_leg", [-4.0, 15.0, -1.0]),
            ("left_front_leg", [4.0, 15.0, -1.0]),
        ] {
            assert_eq!(m.get(name).unwrap().origin, origin, "{name}");
            assert_eq!(m.get(name).unwrap().cubes.len(), 1, "{name}");
        }
        // Pattes droites : boîte étendue vers -x ; gauches : mirroir vers +x.
        let right = &m.get("right_hind_leg").unwrap().cubes[0];
        assert_eq!(right.min, [-15.0, -1.0, -1.0]);
        assert_eq!(right.max, [1.0, 1.0, 1.0]);
        let left = &m.get("left_hind_leg").unwrap().cubes[0];
        assert_eq!(left.min, [-1.0, -1.0, -1.0]);
        assert_eq!(left.max, [15.0, 1.0, 1.0]);
        assert!(left.mirror && !right.mirror);
        assert_eq!(tex_size(), [64, 32]);
    }

    /// Bornes d'animation : roulis de repos ±π/4 (pattes extrêmes) et ±0.58119464
    /// (pattes médianes) ± 0.4 ; lacet ±π/4 / ±π/8 ± 0.4 ; tête exacte.
    #[test]
    fn bornes_animation_spider() {
        for i in 0..=20 {
            let p = AnimParams {
                limb_swing: i as f32 / 20.0,
                limb_swing_amount: 1.0,
                head_yaw: 45.0,
                head_pitch: -20.0,
            };
            let head = part_rotation("head", [0.0; 3], &p);
            assert!((head[0] - (-20.0f32).to_radians()).abs() < 1e-5);
            assert!((head[1] - 45.0f32.to_radians()).abs() < 1e-5);
            let h = part_rotation("right_hind_leg", [0.0; 3], &p);
            assert!((h[1] - PI / 4.0).abs() <= 0.4 + 1e-5, "lacet = {}", h[1]);
            assert!((h[2] + PI / 4.0).abs() <= 0.4 + 1e-5, "roulis = {}", h[2]);
            let mh = part_rotation("right_middle_hind_leg", [0.0; 3], &p);
            assert!((mh[1] - PI / 8.0).abs() <= 0.4 + 1e-5);
            assert!((mh[2] + 0.58119464).abs() <= 0.4 + 1e-5);
            // Opposition droite/gauche (lacet et roulis).
            let g = part_rotation("left_hind_leg", [0.0; 3], &p);
            assert!((h[1] + g[1]).abs() < 1e-5);
            assert!((h[2] + g[2]).abs() < 1e-5);
        }
        // Phase nulle, immobile : pattes au repos exact de Java.
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let h = part_rotation("right_hind_leg", [0.0; 3], &idle);
        assert!((h[1] - PI / 4.0).abs() < 1e-6);
        assert!((h[2] + PI / 4.0).abs() < 1e-6);
        let mf = part_rotation("right_middle_front_leg", [0.0; 3], &idle);
        assert!((mf[1] + PI / 8.0).abs() < 1e-6);
        assert!((mf[2] + 0.58119464).abs() < 1e-6);
    }
}
