// render/entity/models/sniffer.rs - Famille `SnifferModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SnifferModel` — kinds `ModelKind::Sniffer`
// (`LayerDefinition.create(mesh, 192, 192)`).
//
//   `createBodyLayer` (lignes 28-45) :
//     root (vide)  pivot (0, 5, 0)
//       bone (vide) pivot (0, 0, 0)
//         body   texOffs(62, 68)  box(-12.5, -14, -20, 25, 29, 40)
//                texOffs(62, 0)   box(-12.5, -14, -20, 25, 24, 40) gonflé 0.5
//                texOffs(87, 68)  box(-12.5, 12, -20, 25, 0, 40)  pivot (0, 0, 0)
//         head   texOffs(8, 15)   box(-6.5, -7.5, -11.5, 13, 18, 11)
//                texOffs(8, 4)    box(-6.5, 7.5, -11.5, 13, 0, 11) pivot (0, 6.5, -19.48)
//         left_ear   texOffs(2, 0)  box(0, 0, -3, 1, 19, 7)    pivot (6.51, -7.5, -4.51)
//         right_ear  texOffs(48, 0) box(-1, 0, -3, 1, 19, 7)   pivot (-6.51, -7.5, -4.51)
//         nose       texOffs(10, 45) box(-6.5, -2, -9, 13, 2, 9) pivot (0, -4.5, -11.5)
//         lower_beak texOffs(10, 57) box(-6.5, -7, -8, 13, 12, 9) pivot (0, 2.5, -12.5)
//         pattes texOffs(32/0, 87/105/123) box(-3.5, -1, -4, 7, 10, 8) :
//                right/left × front/mid/hind, pivots (±7.5, 10, ∓15/0/15)
//
// `setupAnim` (lignes 47-66) : tête = lacet/tangage ; `animateWalk` avec
// `SNIFFER_WALK` (ou `SNIFFER_SNIFF_SEARCH` si `sniffer_searching`) ; puis
// `SNIFFER_DIG` (digging), `SNIFFER_LONGSNIFF` (sniffing),
// `SNIFFER_STAND_UP` (rising), `SNIFFER_HAPPY` (feelingHappy, bouclant),
// `SNIFFER_SNIFFSNIFF` (scenting, bouclant) et `BABY_TRANSFORM` statique si
// `is_baby`. Tous les canaux (rotation/position/échelle) sont lus par
// `animation::sample_bone` ; le chemin historique `part_rotation` reste la
// marche (rotations seules, sans états).
//
// `limbSwing` brut (non modulo) : `EntityAnimationState::limb_swing_raw`
// alimenté par `Mob::render_visuals_at` ; `animateWalk` calcule
// `(long)(limbSwing × 50 × 9.0)` ms modulo la durée, exactement comme
// `HierarchicalModel.animateWalk`. Le chemin historique sans état
// (`part_rotation`) reconstruit `limb_swing × 2π / 0.6662` modulo un cycle.
// L'app alimente `EntityAnimationState` pour les états/ticks d'animation.
//
// Convention du dépôt : `part_rotation` renvoie les valeurs de `setupAnim` en
// **radians** (angles Java conservés).
use super::{apply_pose, animation_defs as anim, raw_limb_swing, AnimParams};
use crate::render::entity::animation::{sample_bone, AnimationDef, EntityAnimationState};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::TAU;

/// Un keyframe de rotation : timestamp (secondes), `degreeVec` (degrés) et
/// interpolation appliquée au segment **suivant** (`KeyframeAnimations.animate`
/// échantillonne avec `keyframe1.interpolation()`, le keyframe d'arrivée).
#[derive(Clone, Copy)]
struct Keyframe {
    t: f32,
    v: [f32; 3],
    catmullrom: bool,
}

const WALK_LENGTH: f32 = 2.0;
const WALK_SPEED: f32 = 9.0;
const WALK_SCALE: f32 = 100.0;

const SNIFFER_WALK_RIGHT_FRONT_LEG: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.5833,
        v: [35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.0,
        v: [-35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.1667,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 2.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
];
const SNIFFER_WALK_RIGHT_MID_LEG: [Keyframe; 7] = [
    Keyframe {
        t: 0.0,
        v: [-7.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.1667,
        v: [-35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.3333,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.1667,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.75,
        v: [35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 2.0,
        v: [-7.0, 0.0, 0.0],
        catmullrom: false,
    },
];
const SNIFFER_WALK_RIGHT_HIND_LEG: [Keyframe; 7] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.5833,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.0,
        v: [25.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.1667,
        v: [35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.5833,
        v: [-35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.75,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 2.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
];
const SNIFFER_WALK_LEFT_FRONT_LEG: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [-35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.1667,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.5833,
        v: [35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 2.0,
        v: [-35.0, 0.0, 0.0],
        catmullrom: false,
    },
];
const SNIFFER_WALK_LEFT_MID_LEG: [Keyframe; 6] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.1667,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.75,
        v: [35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.1667,
        v: [-35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.3333,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 2.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
];
const SNIFFER_WALK_LEFT_HIND_LEG: [Keyframe; 7] = [
    Keyframe {
        t: 0.0,
        v: [25.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.1667,
        v: [35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.5833,
        v: [-35.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 0.75,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.0,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.5833,
        v: [0.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 2.0,
        v: [25.0, 0.0, 0.0],
        catmullrom: false,
    },
];
const SNIFFER_WALK_BODY: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [1.0, 0.0, -2.5],
        catmullrom: false,
    },
    Keyframe {
        t: 0.5,
        v: [-1.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 1.0,
        v: [1.0, 0.0, 2.5],
        catmullrom: false,
    },
    Keyframe {
        t: 1.5,
        v: [-1.0, 0.0, 0.0],
        catmullrom: false,
    },
    Keyframe {
        t: 2.0,
        v: [1.0, 0.0, -2.5],
        catmullrom: false,
    },
];
const SNIFFER_WALK_HEAD: [Keyframe; 6] = [
    Keyframe {
        t: 0.0,
        v: [7.5, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.1667,
        v: [9.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 0.875,
        v: [-1.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.25,
        v: [7.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 1.75,
        v: [5.0, 0.0, 0.0],
        catmullrom: true,
    },
    Keyframe {
        t: 2.0,
        v: [7.5, 0.0, 0.0],
        catmullrom: true,
    },
];
const SNIFFER_WALK_LEFT_EAR: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, -2.5],
        catmullrom: true,
    },
    Keyframe {
        t: 0.5,
        v: [0.0, 0.0, -7.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.0,
        v: [0.0, 0.0, -2.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [0.0, 0.0, -7.5],
        catmullrom: true,
    },
    Keyframe {
        t: 2.0,
        v: [0.0, 0.0, -2.5],
        catmullrom: true,
    },
];
const SNIFFER_WALK_RIGHT_EAR: [Keyframe; 5] = [
    Keyframe {
        t: 0.0,
        v: [0.0, 0.0, 2.5],
        catmullrom: true,
    },
    Keyframe {
        t: 0.5,
        v: [0.0, 0.0, 7.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.0,
        v: [0.0, 0.0, 2.5],
        catmullrom: true,
    },
    Keyframe {
        t: 1.5,
        v: [0.0, 0.0, 7.5],
        catmullrom: true,
    },
    Keyframe {
        t: 2.0,
        v: [0.0, 0.0, 2.5],
        catmullrom: true,
    },
];

/// `Mth.catmullrom(delta, p0, p1, p2, p3)`.
fn catmullrom(delta: f32, p0: f32, p1: f32, p2: f32, p3: f32) -> f32 {
    0.5 * (2.0 * p1
        + (p2 - p0) * delta
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * delta * delta
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * delta * delta * delta)
}

/// `KeyframeAnimations.animate` : échantillonne une chaîne à `t` (secondes),
/// multiplie par `scale` (`animateWalk`) et convertit `degreeVec` en radians.
fn sample(kfs: &[Keyframe], t: f32, scale: f32) -> [f32; 3] {
    // `Mth.binarySearch(0, len, f <= kf[i].timestamp) - 1`, borné à ≥ 0.
    let insertion = kfs.iter().position(|k| t <= k.t).unwrap_or(kfs.len());
    let i = insertion.saturating_sub(1);
    let j = (i + 1).min(kfs.len() - 1);
    let (k0, k1) = (&kfs[i], &kfs[j]);
    let f2 = if j != i {
        ((t - k0.t) / (k1.t - k0.t)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = [0.0f32; 3];
    for c in 0..3 {
        let v = if k1.catmullrom {
            catmullrom(
                f2,
                kfs[i.saturating_sub(1)].v[c],
                k0.v[c],
                k1.v[c],
                kfs[(j + 1).min(kfs.len() - 1)].v[c],
            )
        } else {
            k0.v[c] + (k1.v[c] - k0.v[c]) * f2
        };
        out[c] = v * scale;
    }
    [
        out[0].to_radians(),
        out[1].to_radians(),
        out[2].to_radians(),
    ]
}

/// `HierarchicalModel.animateWalk` : `i = (long)(limbSwing · 50 · speed)` ms,
/// temps `i/1000` s modulo la durée (définitions en boucle). `limbSwing` brut
/// vient de `EntityAnimationState::limb_swing_raw` (position non modulo) ; le
/// chemin `part_rotation` sans état le reconstruit depuis la phase 0..1.
fn walk_elapsed(p: &AnimParams, state: &EntityAnimationState, speed: f32, length: f32) -> f32 {
    let limb_swing = raw_limb_swing(p, state.limb_swing_raw);
    let ms = (limb_swing * 50.0 * speed) as i64;
    (ms as f32 / 1000.0) % length
}

/// `SnifferModel.createBodyLayer`.
pub fn build() -> ModelPart {
    let leg = |origin: [f32; 3], tex: [i32; 2]| {
        ModelPart::new(origin).add_box(tex, [-3.5, -1.0, -4.0], [7.0, 10.0, 8.0])
    };

    let body = ModelPart::new([0.0, 0.0, 0.0])
        .add_box([62, 68], [-12.5, -14.0, -20.0], [25.0, 29.0, 40.0])
        .add_box_inflated([62, 0], [-12.5, -14.0, -20.0], [25.0, 24.0, 40.0], 0.5)
        .add_box([87, 68], [-12.5, 12.0, -20.0], [25.0, 0.0, 40.0])
        .child(
            "head",
            ModelPart::new([0.0, 6.5, -19.48])
                .add_box([8, 15], [-6.5, -7.5, -11.5], [13.0, 18.0, 11.0])
                .add_box([8, 4], [-6.5, 7.5, -11.5], [13.0, 0.0, 11.0])
                .child(
                    "left_ear",
                    ModelPart::new([6.51, -7.5, -4.51]).add_box(
                        [2, 0],
                        [0.0, 0.0, -3.0],
                        [1.0, 19.0, 7.0],
                    ),
                )
                .child(
                    "right_ear",
                    ModelPart::new([-6.51, -7.5, -4.51]).add_box(
                        [48, 0],
                        [-1.0, 0.0, -3.0],
                        [1.0, 19.0, 7.0],
                    ),
                )
                .child(
                    "nose",
                    ModelPart::new([0.0, -4.5, -11.5]).add_box(
                        [10, 45],
                        [-6.5, -2.0, -9.0],
                        [13.0, 2.0, 9.0],
                    ),
                )
                .child(
                    "lower_beak",
                    ModelPart::new([0.0, 2.5, -12.5]).add_box(
                        [10, 57],
                        [-6.5, -7.0, -8.0],
                        [13.0, 12.0, 9.0],
                    ),
                ),
        );

    ModelPart::new([0.0, 0.0, 0.0]).child(
        "root",
        ModelPart::new([0.0, 5.0, 0.0]).child(
            "bone",
            ModelPart::new([0.0, 0.0, 0.0])
                .child("body", body)
                .child("right_front_leg", leg([-7.5, 10.0, -15.0], [32, 87]))
                .child("right_mid_leg", leg([-7.5, 10.0, 0.0], [32, 105]))
                .child("right_hind_leg", leg([-7.5, 10.0, 15.0], [32, 123]))
                .child("left_front_leg", leg([7.5, 10.0, -15.0], [0, 87]))
                .child("left_mid_leg", leg([7.5, 10.0, 0.0], [0, 105]))
                .child("left_hind_leg", leg([7.5, 10.0, 15.0], [0, 123])),
        ),
    )
}

/// `LayerDefinition.create(mesh, 192, 192)`.
pub fn tex_size() -> [u32; 2] {
    [192, 192]
}

/// `setupAnim` (chemin historique sans état) : tête = lacet/tangage puis
/// `animateWalk(SNIFFER_WALK)` ; `part_pose_ext` choisit `SNIFFER_SNIFF_SEARCH`
/// via `sniffer_searching` et ajoute les autres états.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let state = EntityAnimationState {
        limb_swing_raw: p.limb_swing * TAU / 0.6662,
        ..EntityAnimationState::default()
    };
    let t = walk_elapsed(p, &state, WALK_SPEED, WALK_LENGTH);
    let scale = (p.limb_swing_amount * WALK_SCALE).min(1.0);
    let walk = |kfs: &[Keyframe]| sample(kfs, t, scale);

    match name {
        "head" => {
            let w = walk(&SNIFFER_WALK_HEAD);
            [
                p.head_pitch.to_radians() + w[0],
                p.head_yaw.to_radians(),
                0.0,
            ]
        }
        "body" => {
            let w = walk(&SNIFFER_WALK_BODY);
            [w[0], 0.0, w[2]]
        }
        "right_front_leg" => walk(&SNIFFER_WALK_RIGHT_FRONT_LEG),
        "right_mid_leg" => walk(&SNIFFER_WALK_RIGHT_MID_LEG),
        "right_hind_leg" => walk(&SNIFFER_WALK_RIGHT_HIND_LEG),
        "left_front_leg" => walk(&SNIFFER_WALK_LEFT_FRONT_LEG),
        "left_mid_leg" => walk(&SNIFFER_WALK_LEFT_MID_LEG),
        "left_hind_leg" => walk(&SNIFFER_WALK_LEFT_HIND_LEG),
        "left_ear" => walk(&SNIFFER_WALK_LEFT_EAR),
        "right_ear" => walk(&SNIFFER_WALK_RIGHT_EAR),
        // `root`, `bone`, `nose`, `lower_beak` : non animés par `SNIFFER_WALK`.
        _ => base,
    }
}

fn apply_def_sniffer(
    pose: &mut PartPose,
    name: &str,
    def: &AnimationDef,
    seconds: f32,
    weight: f32,
    looping: bool,
) {
    let mut t = seconds;
    if looping && def.length > 0.0 {
        t %= def.length;
    }
    let offset = sample_bone(def, name, t);
    for i in 0..3 {
        pose.rotation[i] += offset.rotation[i] * weight;
        pose.offset[i] += offset.position[i] * weight;
        pose.scale[i] += offset.scale[i] * weight;
    }
}

/// `SnifferModel.setupAnim` complet (marche + états + `BABY_TRANSFORM`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(base);
    if name == "head" {
        pose.rotation = [
            p.head_pitch.to_radians(),
            p.head_yaw.to_radians(),
            base[2],
        ];
    }

    // `animateWalk(SNIFFER_WALK | SNIFFER_SNIFF_SEARCH, ..., 9.0, 100.0)`.
    let t = walk_elapsed(p, state, WALK_SPEED, WALK_LENGTH);
    let weight = (p.limb_swing_amount * WALK_SCALE).min(1.0);
    let walk_def = if state.sniffer_searching {
        &anim::SNIFFER_SNIFF_SEARCH
    } else {
        &anim::SNIFFER_WALK
    };
    apply_def_sniffer(&mut pose, name, walk_def, t, weight, false);

    let apply = |pose: &mut PartPose, ticks: Option<f32>, def: &AnimationDef, looping: bool| {
        if let Some(ticks) = ticks {
            apply_def_sniffer(pose, name, def, ticks / 20.0, 1.0, looping);
        }
    };
    apply(&mut pose, state.sniffer_digging_ticks, &anim::SNIFFER_DIG, false);
    apply(
        &mut pose,
        state.sniffer_sniffing_ticks,
        &anim::SNIFFER_LONGSNIFF,
        false,
    );
    apply(
        &mut pose,
        state.sniffer_rising_ticks,
        &anim::SNIFFER_STAND_UP,
        false,
    );
    apply(
        &mut pose,
        state.sniffer_happy_ticks,
        &anim::SNIFFER_HAPPY,
        true,
    );
    apply(
        &mut pose,
        state.sniffer_scenting_ticks,
        &anim::SNIFFER_SNIFFSNIFF,
        true,
    );
    // `if (this.young) this.applyStatic(SnifferAnimation.BABY_TRANSFORM)`.
    if state.is_baby {
        apply_def_sniffer(&mut pose, name, &anim::BABY_TRANSFORM, 0.0, 1.0, false);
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

    fn count(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| count(c)).sum::<usize>()
    }

    /// Hiérarchie `root → bone → body/pattes`, boîtes et pivots exacts
    /// (`SnifferModel` lignes 30-44) : 15 cubes.
    #[test]
    fn boites_sniffer_vanilla() {
        let m = build();
        assert_eq!(tex_size(), [192, 192]);

        let root = m.get("root").unwrap();
        assert_eq!(root.origin, [0.0, 5.0, 0.0]);
        let bone = root.get("bone").unwrap();
        assert_eq!(bone.origin, [0.0, 0.0, 0.0]);

        let body = bone.get("body").unwrap();
        assert_eq!(body.cubes.len(), 3);
        assert_eq!(body.cubes[0].tex_offs, [62, 68]);
        assert_eq!(body.cubes[0].min, [-12.5, -14.0, -20.0]);
        assert_eq!(body.cubes[0].max, [12.5, 15.0, 20.0]);
        assert_eq!(body.cubes[1].tex_offs, [62, 0]);
        assert!((body.cubes[1].inflate - 0.5).abs() < 1e-6);
        assert_eq!(body.cubes[2].tex_offs, [87, 68]);
        assert_eq!(body.cubes[2].size(), [25.0, 0.0, 40.0]);

        let head = body.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 6.5, -19.48]);
        assert_eq!(head.cubes.len(), 2);
        assert_eq!(head.cubes[0].tex_offs, [8, 15]);
        assert_eq!(head.cubes[0].min, [-6.5, -7.5, -11.5]);
        assert_eq!(head.cubes[0].max, [6.5, 10.5, -0.5]);
        assert_eq!(head.cubes[1].tex_offs, [8, 4]);
        assert_eq!(head.cubes[1].size(), [13.0, 0.0, 11.0]);

        let left_ear = head.get("left_ear").unwrap();
        assert_eq!(left_ear.origin, [6.51, -7.5, -4.51]);
        assert_eq!(left_ear.cubes[0].tex_offs, [2, 0]);
        assert_eq!(left_ear.cubes[0].min, [0.0, 0.0, -3.0]);
        assert_eq!(left_ear.cubes[0].max, [1.0, 19.0, 4.0]);
        let right_ear = head.get("right_ear").unwrap();
        assert_eq!(right_ear.origin, [-6.51, -7.5, -4.51]);
        assert_eq!(right_ear.cubes[0].tex_offs, [48, 0]);
        assert_eq!(right_ear.cubes[0].min, [-1.0, 0.0, -3.0]);

        let nose = head.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, -4.5, -11.5]);
        assert_eq!(nose.cubes[0].tex_offs, [10, 45]);
        assert_eq!(nose.cubes[0].max, [6.5, 0.0, 0.0]);
        let beak = head.get("lower_beak").unwrap();
        assert_eq!(beak.origin, [0.0, 2.5, -12.5]);
        assert_eq!(beak.cubes[0].tex_offs, [10, 57]);
        assert_eq!(beak.cubes[0].max, [6.5, 5.0, 1.0]);

        for (name, origin, tex) in [
            ("right_front_leg", [-7.5, 10.0, -15.0], [32, 87]),
            ("right_mid_leg", [-7.5, 10.0, 0.0], [32, 105]),
            ("right_hind_leg", [-7.5, 10.0, 15.0], [32, 123]),
            ("left_front_leg", [7.5, 10.0, -15.0], [0, 87]),
            ("left_mid_leg", [7.5, 10.0, 0.0], [0, 105]),
            ("left_hind_leg", [7.5, 10.0, 15.0], [0, 123]),
        ] {
            let leg = bone.get(name).unwrap();
            assert_eq!(leg.origin, origin, "{name}");
            assert_eq!(leg.cubes[0].tex_offs, tex, "{name}");
            assert_eq!(leg.cubes[0].min, [-3.5, -1.0, -4.0]);
            assert_eq!(leg.cubes[0].max, [3.5, 9.0, 4.0]);
        }

        assert_eq!(count(&m), 15);
    }

    /// `setupAnim` : tête (lacet/tangage + keyframe), pattes/oreilles/corps à
    /// `t = 0` (keyframes `SNIFFER_WALK`), facteur `min(amount·100, 1)`.
    #[test]
    fn marche_du_sniffer() {
        let idle = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let walk = AnimParams {
            limb_swing_amount: 1.0,
            head_yaw: 20.0,
            head_pitch: 10.0,
            ..idle
        };
        let head = part_rotation("head", [0.0; 3], &walk);
        assert!((head[0] - (10.0 + 7.5f32).to_radians()).abs() < 1e-6);
        assert!((head[1] - 20.0f32.to_radians()).abs() < 1e-6);
        assert!((part_rotation("body", [0.0; 3], &walk)[0] - 1.0f32.to_radians()).abs() < 1e-6);
        assert!((part_rotation("body", [0.0; 3], &walk)[2] + 2.5f32.to_radians()).abs() < 1e-6);
        // Keyframes 0 des six pattes.
        assert!((part_rotation("right_front_leg", [0.0; 3], &walk)[0]).abs() < 1e-6);
        assert!(
            (part_rotation("right_mid_leg", [0.0; 3], &walk)[0] + 7.0f32.to_radians()).abs() < 1e-6
        );
        assert!((part_rotation("right_hind_leg", [0.0; 3], &walk)[0]).abs() < 1e-6);
        assert!(
            (part_rotation("left_front_leg", [0.0; 3], &walk)[0] + 35.0f32.to_radians()).abs()
                < 1e-6
        );
        assert!((part_rotation("left_mid_leg", [0.0; 3], &walk)[0]).abs() < 1e-6);
        assert!(
            (part_rotation("left_hind_leg", [0.0; 3], &walk)[0] - 25.0f32.to_radians()).abs()
                < 1e-6
        );
        assert!((part_rotation("left_ear", [0.0; 3], &walk)[2] + 2.5f32.to_radians()).abs() < 1e-6);
        assert!(
            (part_rotation("right_ear", [0.0; 3], &walk)[2] - 2.5f32.to_radians()).abs() < 1e-6
        );

        // À l'arrêt : aucune rotation de marche, tête seule.
        assert_eq!(part_rotation("right_front_leg", [0.0; 3], &idle), [0.0; 3]);
        assert_eq!(part_rotation("body", [0.0; 3], &idle), [0.0; 3]);

        // Bornes Vanilla sur un cycle : |x| ≤ 35° (pattes), corps ≤ 2.5°.
        for i in 0..=100 {
            let p = AnimParams {
                limb_swing: i as f32 / 100.0,
                ..walk
            };
            for leg in [
                "right_front_leg",
                "right_mid_leg",
                "right_hind_leg",
                "left_front_leg",
                "left_mid_leg",
                "left_hind_leg",
            ] {
                assert!(
                    part_rotation(leg, [0.0; 3], &p)[0].abs() <= 35.0f32.to_radians() + 1e-5,
                    "{leg} hors borne"
                );
            }
            assert!(part_rotation("body", [0.0; 3], &p)[2].abs() <= 2.5f32.to_radians() + 1e-5);
        }
    }

    /// `setupAnim` étendu : états sniff/dig/happy, bouclage, bébé, recherche.
    #[test]
    fn animation_sniffer_etats() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 10.0,
            head_pitch: -5.0,
        };
        let def = EntityAnimationState::default();
        // Long sniff à 0.125 s : nez scale [1,3,1], tête −5° (xRot).
        let sniff = EntityAnimationState {
            sniffer_sniffing_ticks: Some(0.125 * 20.0),
            ..def
        };
        let nose = part_pose_ext("nose", [0.0; 3], &p, &sniff);
        assert!((nose.scale[1] - 3.0).abs() < 0.03, "scale = {:?}", nose.scale);
        let head = part_pose_ext("head", [0.0; 3], &p, &sniff);
        assert!(
            (head.rotation[0] - (-5.0f32.to_radians() - 5.0f32.to_radians())).abs() < 1e-4,
            "rot = {:?}",
            head.rotation
        );
        // Dig à 0.5 s : body xRot = 1.5°.
        let dig = EntityAnimationState {
            sniffer_digging_ticks: Some(0.5 * 20.0),
            ..def
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &dig);
        assert!((body.rotation[0] - 1.5f32.to_radians()).abs() < 1e-4);
        // Happy bouclant (2 s) : à 0.5 s tête [-32.00206, 19.3546, -11.70092]°.
        let happy = EntityAnimationState {
            sniffer_happy_ticks: Some(0.5 * 20.0),
            ..def
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &happy);
        assert!(
            (head.rotation[0]
                - (-5.0f32.to_radians() - 32.00206f32.to_radians()))
            .abs()
                < 1e-3
        );
        assert!(
            (head.rotation[1] - (10.0f32.to_radians() + 19.3546f32.to_radians())).abs() < 1e-3
        );
        assert!((head.rotation[2] - (-11.70092f32).to_radians()).abs() < 1e-3);
        let happy_loop = EntityAnimationState {
            sniffer_happy_ticks: Some((0.5 + 2.0) * 20.0),
            ..def
        };
        let head2 = part_pose_ext("head", [0.0; 3], &p, &happy_loop);
        assert!((head2.rotation[0] - head.rotation[0]).abs() < 1e-4);

        // Bébé : BABY_TRANSFORM statique sur la tête (scale 1.2, offset y −1).
        let baby = EntityAnimationState {
            is_baby: true,
            ..def
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &baby);
        assert!((head.scale[0] - 1.2).abs() < 1e-5);
        assert_eq!(head.offset, [0.0, -1.0, 1.0]);

        // Recherche : SNIFFER_SNIFF_SEARCH ajoute head.posVec(0,−2,0) → +2 en y.
        let searching = EntityAnimationState {
            sniffer_searching: true,
            ..def
        };
        let walk = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            ..p
        };
        let head_search = part_pose_ext("head", [0.0; 3], &walk, &searching);
        assert_eq!(head_search.offset, [0.0, 2.0, 0.0]);
        let head_walk = part_pose_ext("head", [0.0; 3], &walk, &def);
        assert_eq!(head_walk.offset, [0.0, 0.0, 0.0]);
    }

    /// `animateWalk` keyframé : le temps vient de `limbSwing` brut non modulo
    /// (`EntityAnimationState::limb_swing_raw`).
    #[test]
    fn sniffer_walk_elapsed_utilise_le_limb_swing_brut() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let raw = 1.0f32;
        let s1 = EntityAnimationState {
            limb_swing_raw: raw,
            ..EntityAnimationState::default()
        };
        let s2 = EntityAnimationState {
            limb_swing_raw: raw + TAU / 0.6662,
            ..EntityAnimationState::default()
        };
        let expected = ((raw * 50.0 * WALK_SPEED) as i64 as f32 / 1000.0) % WALK_LENGTH;
        assert!((walk_elapsed(&p, &s1, WALK_SPEED, WALK_LENGTH) - expected).abs() < 1e-6);
        assert!(
            (walk_elapsed(&p, &s2, WALK_SPEED, WALK_LENGTH) - expected).abs() > 1e-3
        );
        let a = part_pose_ext("right_front_leg", [0.0; 3], &p, &s1);
        let b = part_pose_ext("right_front_leg", [0.0; 3], &p, &s2);
        assert_ne!(a.rotation, b.rotation);
    }

}
