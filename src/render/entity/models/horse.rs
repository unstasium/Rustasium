// render/entity/models/horse.rs - Famille `HorseModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.HorseModel.createBodyMesh(CubeDeformation.NONE)`
// (`LayerDefinitions` : `ModelLayers.HORSE`/`SKELETON_HORSE`/`ZOMBIE_HORSE`,
// texture 64x64).
//
//   body       texOffs(0, 32) box(-5, -8, -17, 10, 10, 22) +0.05  pivot (0, 11, 5)
//     tail     texOffs(42, 36) box(-1.5, 0, 0, 3, 14, 4)  pivot (0, -5, 2) rot x=30°
//     saddle   texOffs(26, 0)  box(-5, -8, -9, 10, 9, 9) +0.5
//   head_parts texOffs(0, 35) box(-2.05, -6, -2, 4, 12, 7)  pivot (0, 4, -12) rot x=30°
//     head     texOffs(0, 13)  box(-3, -11, -2, 6, 5, 7)
//       left_ear  texOffs(19, 16) box(0.55, -13, 4, 2, 3, 1) -0.001
//       right_ear texOffs(19, 16) box(-2.55, -13, 4, 2, 3, 1) -0.001
//     mane     texOffs(56, 36) box(-1, -11, 5.01, 2, 16, 2)
//     upper_mouth texOffs(0, 25) box(-2, -11, -7, 4, 5, 5)
//     left/right_saddle_mouth texOffs(29, 5) box(±2/-3, -9, -6, 1, 2, 2)
//     left/right_saddle_line  texOffs(32, 2) box(±3.1, -6, -8, 0, 3, 16) rot x=-30°
//     head_saddle      texOffs(1, 1)  box(-3, -11, -1.9, 6, 5, 6) +0.22
//     mouth_saddle_wrap texOffs(19, 0) box(-2, -11, -4, 4, 5, 2) +0.2
//   pattes texOffs(48, 21) box(4x11x4, y = -1.01) : gauche mirroité (min x=-3),
//     droite normal (min x=-1) :
//       left/right_hind_leg  pivots (±4, 14,  7)  (z = -1.0)
//       left/right_front_leg pivots (±4, 14, -12) (z = -1.9)
//   pattes bébé : mêmes boîtes/pivots avec `CubeDeformation.extend(0, 5.5, 0)`.
//
// `setupAnim` + `prepareMobModel` complets portés par [`part_pose_ext`] via
// `EntityAnimationState` (`horse_eat_animation`, `horse_stand_animation`,
// `horse_mouth_animation`, `horse_tail_counter`, `in_water`, `saddled`,
// `vehicle`, `is_baby`, `age_in_ticks`) : tête/encolure (manger, se lever,
// bouche, hochement), corps (`-π/4·stand`), pattes avant/arrière et bébé
// (positions et rotations), queue (positions + lacet), visibilité selle/
// rênes/pattes adultes/bébé (`PartPose.visible`). Le chemin historique
// `part_rotation` porte le cas neutre exact (eat = stand = mouth = 0, à sec,
// `tailCounter = 0`).
// Écarts restants géométriques/état :
//   - `Mob::render_visuals` alimente `saddled`/`vehicle`/`has_chest` et les
//     compteurs `AbstractHorse.standAnim`/`eatAnim`/`mouthAnim`/`tailCounter`
//     (`tick_horse_anim`, `HorseAnimState`), interpolés par `render_visuals_at`.
//   - Le gonflement bébé vertical (`p_170670_.extend(0, 5.5, 0)`, l.84) est
//     porté par [`Cube::inflated_xyz`] (`grow = [deform, deform + 5.5,
//     deform]`), UV inchangés comme `ModelPart.Cube`.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `HorseModel.DEG_30` (`((float)Math.PI / 6F)`).
const DEG_30: f32 = PI / 6.0;
/// Lacet de tête maximal du cheval (`HorseModel.setupAnim` : ±20°).
const HEAD_YAW_LIMIT: f32 = 20.0;
/// Phase du hochement de tête en marche : `cos(limbSwing · 0.8)` avec
/// `limbSwing = limb_swing · 2π / 0.6662` (même conversion que les pattes,
/// cf. `animate.rs`).
const HEAD_BOB: f32 = TAU * 0.8 / 0.6662;

/// `HorseModel.createBodyMesh(CubeDeformation.NONE)` : couche commune aux
/// chevaux et à `ChestedHorseModel` (ânes/mules).
pub fn create_body_mesh() -> ModelPart {
    create_body_mesh_deformed(0.0)
}

/// `LayerDefinitions.HORSE_ARMOR` : `HorseModel.createBodyMesh(new
/// CubeDeformation(0.1F))`. Le corps garde son `+0.05` propre, les oreilles
/// leur `-0.001`, la selle son `+0.5` (constantes Java).
pub fn build_armor() -> ModelPart {
    create_body_mesh_deformed(0.1)
}

/// `CubeListBuilder.mirror().addBox(..., deformation)` (pas de combinaison
/// exposée par `ModelPart`).
fn mirrored_deformed(
    part: ModelPart,
    tex_offs: [u32; 2],
    min: [f32; 3],
    size: [f32; 3],
    grow: [f32; 3],
) -> ModelPart {
    let mut part = part;
    part.cubes.push(
        crate::render::entity::model::Cube::inflated_xyz(tex_offs, min, size, grow).mirrored(),
    );
    part
}

fn create_body_mesh_deformed(deform: f32) -> ModelPart {
    // Pattes : `texOffs(48, 21)`, gauche mirroité, droite normal.
    // `leg` reçoit le gonflement par axe : uniforme `(deform)` pour les
    // adultes, `deform.extend(0, 5.5, 0)` pour les bébés (l.84).
    let leg = |mirrored: bool, origin: [f32; 3], z: f32, grow: [f32; 3]| {
        let part = ModelPart::new(origin);
        if mirrored {
            mirrored_deformed(part, [48, 21], [-3.0, -1.01, z], [4.0, 11.0, 4.0], grow)
        } else {
            part.add_box_inflated_xyz([48, 21], [-1.0, -1.01, z], [4.0, 11.0, 4.0], grow)
        }
    };
    let adult_grow = [deform; 3];
    let baby_grow = [deform, deform + 5.5, deform];

    let head = ModelPart::new([0.0, 0.0, 0.0])
        .add_box_inflated([0, 13], [-3.0, -11.0, -2.0], [6.0, 5.0, 7.0], deform)
        .child(
            "left_ear",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [19, 16],
                [0.55, -13.0, 4.0],
                [2.0, 3.0, 1.0],
                -0.001,
            ),
        )
        .child(
            "right_ear",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [19, 16],
                [-2.55, -13.0, 4.0],
                [2.0, 3.0, 1.0],
                -0.001,
            ),
        );

    let head_parts = ModelPart::new([0.0, 4.0, -12.0])
        .rotated([30.0, 0.0, 0.0])
        .add_box_inflated([0, 35], [-2.05, -6.0, -2.0], [4.0, 12.0, 7.0], deform)
        .child("head", head)
        .child(
            "mane",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [56, 36],
                [-1.0, -11.0, 5.01],
                [2.0, 16.0, 2.0],
                deform,
            ),
        )
        .child(
            "upper_mouth",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [0, 25],
                [-2.0, -11.0, -7.0],
                [4.0, 5.0, 5.0],
                deform,
            ),
        )
        .child(
            "left_saddle_mouth",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [29, 5],
                [2.0, -9.0, -6.0],
                [1.0, 2.0, 2.0],
                deform,
            ),
        )
        .child(
            "right_saddle_mouth",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [29, 5],
                [-3.0, -9.0, -6.0],
                [1.0, 2.0, 2.0],
                deform,
            ),
        )
        .child(
            "left_saddle_line",
            ModelPart::new([0.0, 0.0, 0.0])
                .rotated([-30.0, 0.0, 0.0])
                .add_box([32, 2], [3.1, -6.0, -8.0], [0.0, 3.0, 16.0]),
        )
        .child(
            "right_saddle_line",
            ModelPart::new([0.0, 0.0, 0.0])
                .rotated([-30.0, 0.0, 0.0])
                .add_box([32, 2], [-3.1, -6.0, -8.0], [0.0, 3.0, 16.0]),
        )
        .child(
            "head_saddle",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [1, 1],
                [-3.0, -11.0, -1.9],
                [6.0, 5.0, 6.0],
                0.22,
            ),
        )
        .child(
            "mouth_saddle_wrap",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [19, 0],
                [-2.0, -11.0, -4.0],
                [4.0, 5.0, 2.0],
                0.2,
            ),
        );

    let body = ModelPart::new([0.0, 11.0, 5.0])
        .add_box_inflated([0, 32], [-5.0, -8.0, -17.0], [10.0, 10.0, 22.0], 0.05)
        .child(
            "tail",
            ModelPart::new([0.0, -5.0, 2.0])
                .rotated([30.0, 0.0, 0.0])
                .add_box_inflated([42, 36], [-1.5, 0.0, 0.0], [3.0, 14.0, 4.0], deform),
        )
        .child(
            "saddle",
            ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                [26, 0],
                [-5.0, -8.0, -9.0],
                [10.0, 9.0, 9.0],
                0.5,
            ),
        );

    ModelPart::new([0.0, 0.0, 0.0])
        .child("body", body)
        .child("head_parts", head_parts)
        .child("left_hind_leg", leg(true, [4.0, 14.0, 7.0], -1.0, adult_grow))
        .child("right_hind_leg", leg(false, [-4.0, 14.0, 7.0], -1.0, adult_grow))
        .child("left_front_leg", leg(true, [4.0, 14.0, -12.0], -1.9, adult_grow))
        .child("right_front_leg", leg(false, [-4.0, 14.0, -12.0], -1.9, adult_grow))
        // Pattes bébé : `CubeDeformation.extend(0, 5.5, 0)` (y seul).
        .child("left_hind_baby_leg", leg(true, [4.0, 14.0, 7.0], -1.0, baby_grow))
        .child("right_hind_baby_leg", leg(false, [-4.0, 14.0, 7.0], -1.0, baby_grow))
        .child("left_front_baby_leg", leg(true, [4.0, 14.0, -12.0], -1.9, baby_grow))
        .child(
            "right_front_baby_leg",
            leg(false, [-4.0, 14.0, -12.0], -1.9, baby_grow),
        )
}

/// Couche du cheval (`ModelLayers.HORSE`/`SKELETON_HORSE`/`ZOMBIE_HORSE`).
/// `LayerDefinitions.HORSE_ARMOR` est le même mesh gonflé de 0.1
/// ([`build_armor`]).
pub fn build() -> ModelPart {
    create_body_mesh()
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`HorseModel.setupAnim`, cas neutre exact : ni selle,
/// ni monture, ni manger/debout/bouche, à sec, queue au repos).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    // `f3` : lacet de tête relatif au corps, écrêté à ±20° par le cheval.
    let yaw = clamp_head_yaw(p.head_yaw)
        .clamp(-HEAD_YAW_LIMIT, HEAD_YAW_LIMIT)
        .to_radians();
    // `f4` : tangage + hochement en marche (`cos(limbSwing · 0.8) · 0.15 · amount`).
    let mut pitch = p.head_pitch.to_radians();
    if amount > 0.2 {
        pitch += (p.limb_swing * HEAD_BOB).cos() * 0.15 * amount;
    }
    // `f11 = cos(limbSwing · 0.6662 + π)` → `−cos(phase)`.
    let cos_phase = phase.cos();

    match name {
        // `head_parts.xRot = DEG_30 + f4`, `head_parts.yRot = f3`.
        "head_parts" => [DEG_30 + pitch, yaw, base[2]],
        // `body.xRot = 0` (le cheval ne tourne pas son corps avec la tête).
        "body" => [0.0, base[1], base[2]],
        // `tail.xRot = DEG_30 + amount · 0.75`, `yRot = 0` (tailCounter au repos).
        "tail" => [DEG_30 + amount * 0.75, 0.0, base[2]],
        // `leftHindLeg.xRot = −f11 · 0.5 · amount` (pattes bébé copiées).
        "left_hind_leg" | "left_hind_baby_leg" => [cos_phase * 0.5 * amount, base[1], base[2]],
        "right_hind_leg" | "right_hind_baby_leg" => [-cos_phase * 0.5 * amount, base[1], base[2]],
        // `leftFrontLeg.xRot = f11 · 0.8 · amount` (pattes bébé copiées).
        "left_front_leg" | "left_front_baby_leg" => [-cos_phase * 0.8 * amount, base[1], base[2]],
        "right_front_leg" | "right_front_baby_leg" => [cos_phase * 0.8 * amount, base[1], base[2]],
        _ => base,
    }
}

/// `HorseModel.prepareMobModel` + `setupAnim` complets.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw_deg = clamp_head_yaw(p.head_yaw).clamp(-HEAD_YAW_LIMIT, HEAD_YAW_LIMIT);
    let mut f4 = p.head_pitch.to_radians();
    if amount > 0.2 {
        f4 += (p.limb_swing * HEAD_BOB).cos() * 0.15 * amount;
    }
    let f5 = state.horse_eat_animation;
    let f6 = state.horse_stand_animation;
    let f7 = 1.0 - f6;
    let f8 = state.horse_mouth_animation;
    let f9 = state.age_in_ticks;
    let f10 = if state.in_water { 0.2 } else { 1.0 };
    let f11 = (f10 * phase + PI).cos();
    let f12 = f11 * 0.8 * amount;
    let f13 =
        (1.0 - f6.max(f5)) * (DEG_30 + f4 + f8 * f9.sin() * 0.05);
    let f14 = 0.2617994 * f6;
    let f15 = (f9 * 0.6 + PI).cos();
    let f16 = (-PI / 3.0 + f15) * f6 + f12 * f7;
    let f17 = (-PI / 3.0 - f15) * f6 - f12 * f7;

    let mut pose = PartPose::rotation_only(base);
    match name {
        "head_parts" => {
            let x_rot = f6 * (0.2617994 + f4)
                + f5 * (2.1816616 + f9.sin() * 0.05)
                + f13;
            // `f3` = lacet clampé (±20°) en degrés.
            let yaw_rad = f6 * yaw_deg.to_radians()
                + (1.0 - f6.max(f5)) * yaw_deg.to_radians();
            let y = f6 * -4.0 + f5 * 11.0 + (1.0 - f6.max(f5)) * 4.0;
            let z = f6 * -4.0 + f5 * -12.0 + (1.0 - f6.max(f5)) * -12.0;
            pose.rotation = [x_rot, yaw_rad, base[2]];
            // Pivot mesh : (0, 4, −12).
            pose.offset = [0.0, y - 4.0, z - (-12.0)];
        }
        "body" => {
            pose.rotation = [f6 * (-PI / 4.0), base[1], base[2]];
            // `setupAnim` réécrit `body.y = 11` (pivot mesh y = 11).
            pose.offset = [0.0, 0.0, 0.0];
        }
        "tail" => {
            let y_rot = if state.horse_tail_counter {
                (f9 * 0.7).cos()
            } else {
                0.0
            };
            pose.rotation = [DEG_30 + amount * 0.75, y_rot, base[2]];
            pose.offset = [0.0, amount, amount * 2.0];
        }
        "left_hind_leg" | "left_hind_baby_leg" => {
            pose.rotation = [
                f14 - f11 * 0.5 * amount * f7,
                base[1],
                base[2],
            ];
            pose.visible = if name.ends_with("baby_leg") {
                state.is_baby
            } else {
                !state.is_baby
            };
        }
        "right_hind_leg" | "right_hind_baby_leg" => {
            pose.rotation = [
                f14 + f11 * 0.5 * amount * f7,
                base[1],
                base[2],
            ];
            pose.visible = if name.ends_with("baby_leg") {
                state.is_baby
            } else {
                !state.is_baby
            };
        }
        "left_front_leg" | "left_front_baby_leg" => {
            pose.rotation = [f16, base[1], base[2]];
            pose.offset = [0.0, -12.0 * f6, 2.0 + 4.0 * f6];
            pose.visible = if name.ends_with("baby_leg") {
                state.is_baby
            } else {
                !state.is_baby
            };
        }
        "right_front_leg" | "right_front_baby_leg" => {
            pose.rotation = [f17, base[1], base[2]];
            pose.offset = [0.0, -12.0 * f6, 2.0 + 4.0 * f6];
            pose.visible = if name.ends_with("baby_leg") {
                state.is_baby
            } else {
                !state.is_baby
            };
        }
        "saddle" | "left_saddle_mouth" | "right_saddle_mouth" | "head_saddle"
        | "mouth_saddle_wrap" => {
            pose.visible = state.saddled;
        }
        "left_saddle_line" | "right_saddle_line" => {
            pose.visible = state.vehicle && state.saddled;
        }
        _ => {}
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

    /// Nombre de cubes d'une partie, enfants compris.
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// Boîtes/pivots exacts de `HorseModel.createBodyMesh` (23 cubes Vanilla).
    #[test]
    fn boites_cheval_vanilla() {
        let m = build();
        assert_eq!(cubes(&m), 23);
        assert_eq!(tex_size(), [64, 64]);

        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 11.0, 5.0]);
        assert_eq!(body.rotation, [0.0, 0.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 32]);
        assert_eq!(body.cubes[0].min, [-5.0, -8.0, -17.0]);
        assert_eq!(body.cubes[0].max, [5.0, 2.0, 5.0]);
        assert_eq!(body.cubes[0].inflate, 0.05);

        let tail = body.get("tail").unwrap();
        assert_eq!(tail.origin, [0.0, -5.0, 2.0]);
        assert_eq!(tail.rotation, [30.0, 0.0, 0.0]);
        assert_eq!(tail.cubes[0].tex_offs, [42, 36]);
        assert_eq!(tail.cubes[0].min, [-1.5, 0.0, 0.0]);
        assert_eq!(tail.cubes[0].max, [1.5, 14.0, 4.0]);

        let saddle = body.get("saddle").unwrap();
        assert_eq!(saddle.cubes[0].tex_offs, [26, 0]);
        assert_eq!(saddle.cubes[0].inflate, 0.5);

        let head_parts = m.get("head_parts").unwrap();
        assert_eq!(head_parts.origin, [0.0, 4.0, -12.0]);
        assert_eq!(head_parts.rotation, [30.0, 0.0, 0.0]);
        assert_eq!(head_parts.cubes[0].tex_offs, [0, 35]);
        assert_eq!(head_parts.cubes[0].min, [-2.05, -6.0, -2.0]);
        assert_eq!(head_parts.cubes[0].max, [1.95, 6.0, 5.0]);
        // 9 enfants : head, mane, upper_mouth, 2 mâchoires, 2 rênes, 2 selles.
        assert_eq!(head_parts.children.len(), 9);

        let head = head_parts.get("head").unwrap();
        assert_eq!(head.cubes[0].tex_offs, [0, 13]);
        assert_eq!(head.cubes[0].min, [-3.0, -11.0, -2.0]);
        assert_eq!(head.cubes[0].max, [3.0, -6.0, 5.0]);
        let left_ear = head.get("left_ear").unwrap();
        assert_eq!(left_ear.cubes[0].min, [0.55, -13.0, 4.0]);
        assert_eq!(left_ear.cubes[0].inflate, -0.001);
        assert_eq!(
            head.get("right_ear").unwrap().cubes[0].min,
            [-2.55, -13.0, 4.0]
        );

        let mane = head_parts.get("mane").unwrap();
        assert_eq!(mane.cubes[0].tex_offs, [56, 36]);
        assert_eq!(mane.cubes[0].min, [-1.0, -11.0, 5.01]);
        let upper_mouth = head_parts.get("upper_mouth").unwrap();
        assert_eq!(upper_mouth.cubes[0].tex_offs, [0, 25]);
        let head_saddle = head_parts.get("head_saddle").unwrap();
        assert_eq!(head_saddle.cubes[0].inflate, 0.22);
        let wrap = head_parts.get("mouth_saddle_wrap").unwrap();
        assert_eq!(wrap.cubes[0].inflate, 0.2);
        for (name, x) in [("left_saddle_line", 3.1), ("right_saddle_line", -3.1)] {
            let line = head_parts.get(name).unwrap();
            assert_eq!(line.rotation, [-30.0, 0.0, 0.0]);
            assert_eq!(line.cubes[0].min, [x, -6.0, -8.0]);
            assert_eq!(line.cubes[0].max, [x, -3.0, 8.0]);
        }

        // Pattes : gauches mirroitées (min x = -3), droites normal (min x = -1).
        for (name, origin, mirrored) in [
            ("left_hind_leg", [4.0, 14.0, 7.0], true),
            ("right_hind_leg", [-4.0, 14.0, 7.0], false),
            ("left_front_leg", [4.0, 14.0, -12.0], true),
            ("right_front_leg", [-4.0, 14.0, -12.0], false),
            ("left_hind_baby_leg", [4.0, 14.0, 7.0], true),
            ("right_hind_baby_leg", [-4.0, 14.0, 7.0], false),
            ("left_front_baby_leg", [4.0, 14.0, -12.0], true),
            ("right_front_baby_leg", [-4.0, 14.0, -12.0], false),
        ] {
            let leg = m.get(name).unwrap();
            assert_eq!(leg.origin, origin, "{}", name);
            assert_eq!(leg.cubes[0].tex_offs, [48, 21], "{}", name);
            assert_eq!(leg.cubes[0].mirror, mirrored, "{}", name);
            assert_eq!(leg.cubes[0].size(), [4.0, 11.0, 4.0], "{}", name);
            assert_eq!(leg.cubes[0].min[1], -1.01, "{}", name);
            let expected = if name.contains("baby") {
                [0.0, 5.5, 0.0]
            } else {
                [0.0, 0.0, 0.0]
            };
            assert_eq!(leg.cubes[0].grow, expected, "gonflement {name}");
        }
    }

    /// `LayerDefinitions.HORSE_ARMOR` : même mesh gonflé de 0.1, sauf le corps
    /// (`+0.05` propre), les oreilles (`-0.001`) et la selle (`+0.5`).
    #[test]
    fn boites_armure_cheval_vanilla() {
        let m = build_armor();
        assert_eq!(cubes(&m), 23);
        let body = m.get("body").unwrap();
        assert!((body.cubes[0].inflate - 0.05).abs() < 1e-6);
        let head_parts = m.get("head_parts").unwrap();
        assert!((head_parts.cubes[0].inflate - 0.1).abs() < 1e-6);
        let head = head_parts.get("head").unwrap();
        assert!((head.cubes[0].inflate - 0.1).abs() < 1e-6);
        assert!((head.get("left_ear").unwrap().cubes[0].inflate + 0.001).abs() < 1e-6);
        assert!((body.get("saddle").unwrap().cubes[0].inflate - 0.5).abs() < 1e-6);
        assert!((body.get("tail").unwrap().cubes[0].inflate - 0.1).abs() < 1e-6);
        for name in [
            "left_hind_leg",
            "right_hind_leg",
            "left_front_leg",
            "right_front_leg",
        ] {
            assert!(
                (m.get(name).unwrap().cubes[0].inflate - 0.1).abs() < 1e-6,
                "{name}"
            );
        }
        // Pattes bébé de la couche armure : `deform.extend(0, 5.5, 0)`.
        for name in [
            "left_hind_baby_leg",
            "right_hind_baby_leg",
            "left_front_baby_leg",
            "right_front_baby_leg",
        ] {
            let g = m.get(name).unwrap().cubes[0].grow;
            assert!((g[0] - 0.1).abs() < 1e-6 && (g[1] - 5.6).abs() < 1e-6 && (g[2] - 0.1).abs() < 1e-6,
                "gonflement armure bébé {name} : {g:?}");
        }
        // La couche de base reste non gonflée (hors corps/selle/oreilles).
        let base = build();
        assert!((base.get("head_parts").unwrap().cubes[0].inflate).abs() < 1e-6);
        assert!((base.get("left_hind_leg").unwrap().cubes[0].inflate).abs() < 1e-6);
    }

    /// `setupAnim` (cas neutre) : pattes opposées, tête écrêtée à ±20°, queue.
    #[test]
    fn animation_cheval_bornes() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 50.0,
            head_pitch: 0.0,
        };
        // Phase 0 : diagionale opposée (left_hind = +0.5, left_front = −0.8).
        let proche = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(proche(part_rotation("left_hind_leg", [0.0; 3], &p)[0], 0.5));
        assert!(proche(
            part_rotation("right_hind_leg", [0.0; 3], &p)[0],
            -0.5
        ));
        assert!(proche(
            part_rotation("left_front_leg", [0.0; 3], &p)[0],
            -0.8
        ));
        assert!(proche(
            part_rotation("right_front_leg", [0.0; 3], &p)[0],
            0.8
        ));
        // Pattes bébé copiées des pattes adultes.
        assert!(proche(
            part_rotation("left_hind_baby_leg", [0.0; 3], &p)[0],
            0.5
        ));
        assert!(proche(
            part_rotation("right_front_baby_leg", [0.0; 3], &p)[0],
            0.8
        ));
        // Lacet de tête écrêté à ±20°, tangage + hochement (±0.15) à phase 0.
        let hp = part_rotation("head_parts", [30.0f32.to_radians(), 0.0, 0.0], &p);
        assert!(proche(hp[0], DEG_30 + 0.15));
        assert!(proche(hp[1], 20.0f32.to_radians()));
        assert!(proche(hp[2], 0.0));
        // Queue : `DEG_30 + amount · 0.75`, `yRot = 0`.
        let tail = part_rotation("tail", [30.0f32.to_radians(), 0.0, 0.0], &p);
        assert!(proche(tail[0], DEG_30 + 0.75));
        assert!(proche(tail[1], 0.0));
        // Au repos : pattes et queue au repos, tête = tangage seul.
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert!(proche(
            part_rotation("right_hind_leg", [0.0; 3], &idle)[0],
            0.0
        ));
        assert!(proche(
            part_rotation("head_parts", [0.0; 3], &idle)[0],
            DEG_30
        ));
        assert!(proche(part_rotation("tail", [0.0; 3], &idle)[0], DEG_30));
        // Parts non animées par le cheval : rotation initiale conservée.
        assert_eq!(part_rotation("head", [1.0, 2.0, 3.0], &p), [1.0, 2.0, 3.0]);
        assert_eq!(
            part_rotation("saddle", [1.0, 2.0, 3.0], &p),
            [1.0, 2.0, 3.0]
        );
        // `body.xRot = 0` ; `head_parts.yRot` toujours ≤ 20°.
        assert!(proche(part_rotation("body", [0.0; 3], &p)[0], 0.0));
        for yaw in [-100.0f32, 0.0, 100.0] {
            let q = AnimParams { head_yaw: yaw, ..p };
            let r = part_rotation("head_parts", [0.0; 3], &q)[1].to_degrees();
            assert!(r.abs() <= 20.0 + 1e-4, "lacet {}", r);
        }
    }

    /// `prepareMobModel`/`setupAnim` étendus : debout, mange, bouche, queue,
    /// bébé et visibilités.
    #[test]
    fn animation_cheval_etats() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 10.0,
            head_pitch: 5.0,
        };
        // Défaut : offsets nuls, pattes adultes visibles, bébé/self cachés.
        let def = EntityAnimationState::default();
        let hp = part_pose_ext("head_parts", [0.0; 3], &p, &def);
        assert_eq!(hp.offset, [0.0; 3]);
        assert!((hp.rotation[0] - (DEG_30 + 5.0f32.to_radians())).abs() < 1e-5);
        assert!((hp.rotation[1] - 10.0f32.to_radians()).abs() < 1e-5);
        assert!(part_pose_ext("left_hind_leg", [0.0; 3], &p, &def).visible);
        assert!(!part_pose_ext("left_hind_baby_leg", [0.0; 3], &p, &def).visible);
        assert!(!part_pose_ext("saddle", [0.0; 3], &p, &def).visible);
        assert!(!part_pose_ext("left_saddle_line", [0.0; 3], &p, &def).visible);
        let saddled = EntityAnimationState {
            saddled: true,
            ..def
        };
        assert!(part_pose_ext("saddle", [0.0; 3], &p, &saddled).visible);
        assert!(part_pose_ext("head_saddle", [0.0; 3], &p, &saddled).visible);
        assert!(!part_pose_ext("left_saddle_line", [0.0; 3], &p, &saddled).visible);
        let riding = EntityAnimationState {
            vehicle: true,
            ..saddled
        };
        assert!(part_pose_ext("left_saddle_line", [0.0; 3], &p, &riding).visible);

        // Debout (stand = 1) : corps −π/4, tête relevée, pattes avant avancées.
        let stand = EntityAnimationState {
            horse_stand_animation: 1.0,
            ..def
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &stand);
        assert!((body.rotation[0] + PI / 4.0).abs() < 1e-5);
        let hp = part_pose_ext("head_parts", [0.0; 3], &p, &stand);
        assert!((hp.rotation[0] - (0.2617994 + 5.0f32.to_radians())).abs() < 1e-5);
        assert!((hp.rotation[1] - 10.0f32.to_radians()).abs() < 1e-5);
        assert_eq!(hp.offset, [0.0, -8.0, 8.0]);
        let lf = part_pose_ext("left_front_leg", [0.0; 3], &p, &stand);
        let f15 = PI.cos();
        assert!((lf.rotation[0] - (-PI / 3.0 + f15)).abs() < 1e-5);
        assert_eq!(lf.offset, [0.0, -12.0, 6.0]);
        let rf = part_pose_ext("right_front_leg", [0.0; 3], &p, &stand);
        assert!((rf.rotation[0] - (-PI / 3.0 - f15)).abs() < 1e-5);

        // Mange (eat = 1) : tête vers 2.1816616 + sin(age)·0.05, y=11/z=−12.
        let eat = EntityAnimationState {
            horse_eat_animation: 1.0,
            age_in_ticks: 2.0,
            ..def
        };
        let hp = part_pose_ext("head_parts", [0.0; 3], &p, &eat);
        assert!(
            (hp.rotation[0] - (2.1816616 + 2.0f32.sin() * 0.05)).abs() < 1e-5
        );
        assert_eq!(hp.offset, [0.0, 7.0, 0.0]);

        // Queue : y/z décalés par amount, lacet si tailCounter.
        let paced = AnimParams {
            limb_swing_amount: 1.0,
            ..p
        };
        let tail = part_pose_ext("tail", [0.0; 3], &paced, &def);
        assert!((tail.rotation[0] - (DEG_30 + 0.75)).abs() < 1e-5);
        assert_eq!(tail.offset, [0.0, 1.0, 2.0]);
        let wag = EntityAnimationState {
            horse_tail_counter: true,
            age_in_ticks: 0.0,
            ..def
        };
        let tail = part_pose_ext("tail", [0.0; 3], &p, &wag);
        assert!((tail.rotation[1] - 1.0).abs() < 1e-5);

        // Bébé : pattes adultes masquées, pattes bébé visibles et copiées.
        let baby = EntityAnimationState {
            is_baby: true,
            ..def
        };
        assert!(!part_pose_ext("left_hind_leg", [0.0; 3], &paced, &baby).visible);
        let bh = part_pose_ext("left_hind_baby_leg", [0.0; 3], &paced, &baby);
        assert!(bh.visible);
        let ah = part_pose_ext("left_hind_leg", [0.0; 3], &paced, &baby);
        assert_eq!(bh.rotation, ah.rotation);

        // Eau : facteur f10 = 0.2 sur la phase f11.
        let p_walk = AnimParams {
            limb_swing: 0.25,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let dry = EntityAnimationState::default();
        let wet = EntityAnimationState {
            in_water: true,
            ..def
        };
        let lh_dry = part_pose_ext("left_hind_leg", [0.0; 3], &p_walk, &dry);
        let lh_wet = part_pose_ext("left_hind_leg", [0.0; 3], &p_walk, &wet);
        let phase = 0.25 * TAU;
        let expected_dry = -((phase + PI).cos()) * 0.5;
        let expected_wet = -((0.2 * phase + PI).cos()) * 0.5;
        assert!((lh_dry.rotation[0] - expected_dry).abs() < 1e-5);
        assert!((lh_wet.rotation[0] - expected_wet).abs() < 1e-5);
    }
}
