// render/entity/models/iron_golem.rs - Famille `IronGolemModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.IronGolemModel` — kinds `ModelKind::IronGolem`.
//
// `IronGolemModel.createBodyLayer()` (128x128) :
//   head  texOffs(0, 0)  box(-4, -12, -5.5, 8, 10, 8)
//         texOffs(24, 0) box(-1, -5, -7.5, 2, 4, 2)     pivot (0, −7, −2)
//   body  texOffs(0, 40) box(-9, -2, -6, 18, 12, 11)
//         texOffs(0, 70) box(-4.5, 10, -3, 9, 5, 6, gonflé 0.5) pivot (0, −7, 0)
//   right_arm texOffs(60, 21) box(-13, -2.5, -3, 4, 30, 6)  pivot (0, −7, 0)
//   left_arm  texOffs(60, 58) box(9, -2.5, -3, 4, 30, 6)     pivot (0, −7, 0)
//   right_leg texOffs(37, 0)  box(-3.5, -3, -3, 6, 16, 5)    pivot (−4, 11, 0)
//   left_leg  texOffs(60, 0) mirroir,                        pivot (5, 11, 0)
//   8 cubes.
//
// `IronGolemModel.setupAnim` : tête (lacet/tangage) et jambes
// `∓1.5 · triangleWave(limbSwing, 13) · amount` ; `prepareMobModel` : attaque
// (`iron_golem_attack_tick - partial_tick`, triangleWave 10, bras à
// `-2 + 1.5·tw`), sinon offre de fleur (`iron_golem_offer_flower_tick`,
// triangleWave 70, bras droit `-0.8 + 0.025·tw`, gauche 0), sinon marche
// (`(-0.2 ± 1.5·tw)·amount`). Portés par [`part_pose_ext`] via
// `EntityAnimationState::{iron_golem_attack_tick,
// iron_golem_offer_flower_tick, partial_tick}` ; `part_rotation` garde la
// marche seule. `Mth.triangleWave(x, p) = (|x % p − p/2| − p/4) / (p/4)`.
//
// Conversion de phase : `limbSwing · 0.6662 = limb_swing · 2π` (convention du
// portage), d'où `limbSwing = limb_swing · 2π / 0.6662`.
//
// `limbSwing` brut exact : `EntityAnimationState::limb_swing_raw`
// (`WalkAnimationState.position` non modulo) alimenté par
// `Mob::render_visuals_at`, donc `triangleWave(limbSwing, 13)` et la position
// de marche ne sont plus repliés modulo `2π/0.6662`. Le chemin historique
// `part_rotation` garde la reconstruction `limb_swing × 2π / 0.6662`.
use super::{apply_pose, clamp_head_yaw, raw_limb_swing, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::TAU;

/// Période Vanilla des jambes/bras de l'iron golem (`triangleWave(_, 13)`).
pub const GOLEM_WAVE_PERIOD: f32 = 13.0;
/// Facteur phase → position de marche : `2π / 0.6662`.
const WALK_PER_PHASE: f32 = TAU / 0.6662;

/// `Mth.triangleWave(x, period)`.
fn triangle_wave(x: f32, period: f32) -> f32 {
    ((x % period - period * 0.5).abs() - period * 0.25) / (period * 0.25)
}

/// `IronGolemModel.createBodyLayer()` (8 cubes).
pub fn build() -> ModelPart {
    // MCP: IronGolemModel.createBodyLayer
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, -7.0, -2.0])
                .add_box([0, 0], [-4.0, -12.0, -5.5], [8.0, 10.0, 8.0])
                .add_box([24, 0], [-1.0, -5.0, -7.5], [2.0, 4.0, 2.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, -7.0, 0.0])
                .add_box([0, 40], [-9.0, -2.0, -6.0], [18.0, 12.0, 11.0])
                .add_box_inflated([0, 70], [-4.5, 10.0, -3.0], [9.0, 5.0, 6.0], 0.5),
        )
        .child(
            "right_arm",
            ModelPart::new([0.0, -7.0, 0.0]).add_box(
                [60, 21],
                [-13.0, -2.5, -3.0],
                [4.0, 30.0, 6.0],
            ),
        )
        .child(
            "left_arm",
            ModelPart::new([0.0, -7.0, 0.0]).add_box([60, 58], [9.0, -2.5, -3.0], [4.0, 30.0, 6.0]),
        )
        .child(
            "right_leg",
            ModelPart::new([-4.0, 11.0, 0.0]).add_box(
                [37, 0],
                [-3.5, -3.0, -3.0],
                [6.0, 16.0, 5.0],
            ),
        )
        .child(
            "left_leg",
            ModelPart::new([5.0, 11.0, 0.0]).add_box_mirrored(
                [60, 0],
                [-3.5, -3.0, -3.0],
                [6.0, 16.0, 5.0],
            ),
        )
}

/// `LayerDefinition.create(mesh, 128, 128)`.
pub fn tex_size() -> [u32; 2] {
    [128, 128]
}

/// Rotation d'une partie (`setupAnim` + `prepareMobModel` de marche) :
/// tête lacet direct, jambes `∓1.5·tw`, bras `(-0.2 ± 1.5·tw)·amount`.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let wave = triangle_wave(p.limb_swing * WALK_PER_PHASE, GOLEM_WAVE_PERIOD);

    match name {
        "head" => [pitch, yaw, 0.0],
        "right_leg" => [-1.5 * wave * amount, 0.0, 0.0],
        "left_leg" => [1.5 * wave * amount, 0.0, 0.0],
        "right_arm" => [(-0.2 + 1.5 * wave) * amount, 0.0, 0.0],
        "left_arm" => [(-0.2 - 1.5 * wave) * amount, 0.0, 0.0],
        _ => base,
    }
}

/// `IronGolemModel.prepareMobModel` + `setupAnim` complets.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    let amount = p.limb_swing_amount;
    let wave = triangle_wave(
        raw_limb_swing(p, state.limb_swing_raw),
        GOLEM_WAVE_PERIOD,
    );
    match name {
        "right_leg" => {
            pose.rotation[0] = -1.5 * wave * amount;
            pose.rotation[1] = 0.0;
        }
        "left_leg" => {
            pose.rotation[0] = 1.5 * wave * amount;
            pose.rotation[1] = 0.0;
        }
        "right_arm" | "left_arm" => {
            let i = state.iron_golem_attack_tick;
            if i > 0.0 {
                let x = -2.0 + 1.5 * triangle_wave(i - state.partial_tick, 10.0);
                pose.rotation[0] = x;
            } else {
                let j = state.iron_golem_offer_flower_tick;
                if j > 0.0 {
                    if name == "right_arm" {
                        pose.rotation[0] = -0.8 + 0.025 * triangle_wave(j, 70.0);
                    } else {
                        pose.rotation[0] = 0.0;
                    }
                } else if name == "right_arm" {
                    pose.rotation[0] = (-0.2 + 1.5 * wave) * amount;
                } else {
                    pose.rotation[0] = (-0.2 - 1.5 * wave) * amount;
                }
            }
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

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 8 cubes : tête 2 boîtes (crâne 8x10x8 + nez 2x4x2), corps 2 boîtes
    /// (18x12x11 + jupe gonflée 0.5), bras 4x30x6 excentrés (±13/±9), jambes.
    #[test]
    fn boites_iron_golem_vanilla() {
        let g = build();
        assert_eq!(cubes(&g), 8);
        let head = g.get("head").unwrap();
        assert_eq!(head.origin, [0.0, -7.0, -2.0]);
        assert_eq!(head.cubes[0].min, [-4.0, -12.0, -5.5]);
        assert_eq!(head.cubes[0].max, [4.0, -2.0, 2.5]);
        assert_eq!(head.cubes[1].tex_offs, [24, 0]);
        assert_eq!(head.cubes[1].min, [-1.0, -5.0, -7.5]);
        let body = g.get("body").unwrap();
        assert_eq!(body.origin, [0.0, -7.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [0, 40]);
        assert_eq!(body.cubes[0].max, [9.0, 10.0, 5.0]);
        assert_eq!(body.cubes[1].tex_offs, [0, 70]);
        assert_eq!(body.cubes[1].inflate, 0.5);
        let ra = &g.get("right_arm").unwrap().cubes[0];
        assert_eq!(ra.tex_offs, [60, 21]);
        assert_eq!(ra.min, [-13.0, -2.5, -3.0]);
        assert_eq!(ra.max, [-9.0, 27.5, 3.0]);
        let la = &g.get("left_arm").unwrap().cubes[0];
        assert_eq!(la.tex_offs, [60, 58]);
        assert_eq!(la.min, [9.0, -2.5, -3.0]);
        assert_eq!(g.get("right_leg").unwrap().origin, [-4.0, 11.0, 0.0]);
        assert_eq!(g.get("left_leg").unwrap().origin, [5.0, 11.0, 0.0]);
        assert!(g.get("left_leg").unwrap().cubes[0].mirror);
        assert_eq!(tex_size(), [128, 128]);
    }

    /// `triangleWave` : période 13, extrêmes ±1 (0 → +1, 6.5 → −1).
    #[test]
    fn triangle_wave_vanilla() {
        assert!((triangle_wave(0.0, 13.0) - 1.0).abs() < 1e-6);
        assert!((triangle_wave(6.5, 13.0) + 1.0).abs() < 1e-6);
        assert!((triangle_wave(3.25, 13.0)).abs() < 1e-6);
        assert!((triangle_wave(13.0, 13.0) - 1.0).abs() < 1e-6);
    }

    /// Bornes d'animation : à `limb_swing = 0` la vague vaut +1 →
    /// jambes `∓1.5`, bras `+1.3 / −1.7` (× amount) ; tête directe.
    #[test]
    fn animation_iron_golem() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 120.0,
            head_pitch: 10.0,
        };
        assert!((part_rotation("right_leg", [0.0; 3], &p)[0] + 1.5).abs() < 1e-5);
        assert!((part_rotation("left_leg", [0.0; 3], &p)[0] - 1.5).abs() < 1e-5);
        assert!((part_rotation("right_arm", [0.0; 3], &p)[0] - 1.3).abs() < 1e-5);
        assert!((part_rotation("left_arm", [0.0; 3], &p)[0] + 1.7).abs() < 1e-5);
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-3);
        assert!((head[0].to_degrees() - 10.0).abs() < 1e-3);
        // Amount nul : tout au repos (y compris bras).
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert_eq!(part_rotation("right_arm", [0.0; 3], &idle)[0], 0.0);
        assert_eq!(part_rotation("right_leg", [0.0; 3], &idle)[0], 0.0);
    }

    /// `prepareMobModel` étendu : attaque, fleur et mouvement de repos.
    #[test]
    fn animation_iron_golem_attaque_fleur() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        // Attaque à 10 ticks, partial 0 : tw(10,10) = 1 → bras = −0.5.
        let s = EntityAnimationState {
            iron_golem_attack_tick: 10.0,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &s);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &s);
        assert!((ra.rotation[0] - (-0.5)).abs() < 1e-5);
        assert!((la.rotation[0] - (-0.5)).abs() < 1e-5);
        // Attaque à 5 ticks, partial 0.5 : tw(4.5,10) = (|4.5−5|−2.5)/2.5 = −0.8.
        let s = EntityAnimationState {
            iron_golem_attack_tick: 5.0,
            partial_tick: 0.5,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &s);
        assert!((ra.rotation[0] - (-2.0 + 1.5 * -0.8)).abs() < 1e-5);

        // Fleur à 0 tick? j=70 : tw(70,70) = 1 → bras droit −0.775, gauche 0.
        let s = EntityAnimationState {
            iron_golem_offer_flower_tick: 70.0,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &s);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &s);
        assert!((ra.rotation[0] - (-0.775)).abs() < 1e-5);
        assert_eq!(la.rotation[0], 0.0);
        // Sans attaque ni fleur : marche.
        let idle = part_pose_ext("right_arm", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((idle.rotation[0] - 1.3).abs() < 1e-5);
    }

    /// `triangleWave(limbSwing, 13)` avec `limbSwing` brut non modulo :
    /// `limbSwing = 2` → `wave = (|2−6,5|−3,25)/3,25 = 5/13`.
    #[test]
    fn iron_golem_triangle_wave_limb_swing_brut() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            limb_swing_raw: 2.0,
            ..EntityAnimationState::default()
        };
        let wave = 5.0f32 / 13.0f32;
        let rl = part_pose_ext("right_leg", [0.0; 3], &p, &s);
        let ll = part_pose_ext("left_leg", [0.0; 3], &p, &s);
        assert!((rl.rotation[0] + 1.5 * wave).abs() < 1e-5, "right_leg = {:?}", rl.rotation);
        assert!((ll.rotation[0] - 1.5 * wave).abs() < 1e-5, "left_leg = {:?}", ll.rotation);
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &s);
        assert!((ra.rotation[0] - (-0.2 + 1.5 * wave)).abs() < 1e-5);
    }

}
