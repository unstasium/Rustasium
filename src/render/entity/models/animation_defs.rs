// render/entity/models/animation_defs.rs - Keyframes Vanilla (1.20.1).
//
// Généré à l'identique depuis `net.minecraft.client.animation.definitions` :
// `CamelAnimation.java`, `FrogAnimation.java`, `SnifferAnimation.java`.
// Les valeurs sont celles de Java (`degreeVec` en degrés, `posVec` brut,
// `scaleVec` brut) et sont converties par `animation::sample_bone`
// (`KeyframeAnimations`). Le bouclage (`.looping()`) est appliqué par les
// appelants via `AnimationDef::length`.
use crate::render::entity::animation::{AnimationChannel, AnimationDef, ChannelTarget, Interpolation, Keyframe};

/// `CamelAnimation.CAMEL_WALK`.
pub static CAMEL_WALK: AnimationDef = AnimationDef {
    length: 1.5,
    channels: &[
        AnimationChannel {
            bone: "root",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 2.5], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [2.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [-2.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [2.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.125, value: [-2.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [2.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [0.0, 4.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2083, value: [0.0, 4.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-20.4, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.375, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-20.4, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -0.21, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0833, value: [0.0, 4.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, -0.21, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.625, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [22.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [0.0, 4.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.625, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [0.0, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.125, value: [0.0, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [0.0, 0.0, 22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.125, value: [0.0, 0.0, 22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "tail",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [15.94102, -8.42106, 20.94102], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [15.94102, 8.42106, -20.94102], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [15.94102, -8.42106, 20.94102], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

/// `CamelAnimation.CAMEL_SIT`.
pub static CAMEL_SIT: AnimationDef = AnimationDef {
    length: 2.0,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3, value: [30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.8, value: [24.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3, value: [0.0, 0.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.8, value: [0.0, -6.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, -19.9, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-90.0, 10.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, -2.0, 11.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, -2.0, 11.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7, value: [0.0, -8.4, 11.4], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-90.0, -10.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, -2.0, 11.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, -2.0, 11.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7, value: [0.0, -8.4, 11.4], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-10.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7, value: [-15.0, -3.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [-65.0, -9.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-90.0, -15.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7, value: [1.0, -0.62, 0.25], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [0.5, -11.25, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-10.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7, value: [-15.0, 3.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [-65.0, 9.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-90.0, 15.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7, value: [-1.0, -0.62, 0.25], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [-0.5, -11.25, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7, value: [-27.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-21.25, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "tail",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7, value: [5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [80.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [50.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `CamelAnimation.CAMEL_SIT_POSE`.
pub static CAMEL_SIT_POSE: AnimationDef = AnimationDef {
    length: 1.0,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -19.9, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, -19.9, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, 10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-90.0, 10.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, -10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-90.0, -10.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, -15.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-90.0, -15.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, 15.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-90.0, 15.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [-1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "tail",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [50.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [50.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `CamelAnimation.CAMEL_STANDUP`.
pub static CAMEL_STANDUP: AnimationDef = AnimationDef {
    length: 2.6,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7, value: [-17.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [-17.83, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.3, value: [-5.83, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -19.9, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7, value: [0.0, -19.9, -3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4, value: [0.0, -12.76, -4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8, value: [0.0, -10.1, -4.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.3, value: [0.0, -2.9, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, 10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [-90.0, 10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [-49.06, 10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.8, value: [-22.5, 10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.3, value: [-25.0, 10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, -20.6, 8.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [0.0, -7.14, 4.42], interpolation: Interpolation::Linear },
                Keyframe { time: 1.8, value: [0.0, -1.27, -1.33], interpolation: Interpolation::Linear },
                Keyframe { time: 2.3, value: [0.0, -1.27, -0.33], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, -10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [-90.0, -10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [-49.06, -10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.8, value: [-22.5, -10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.3, value: [-25.0, -10.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -20.6, 12.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, -20.6, 8.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [0.0, -7.14, 4.42], interpolation: Interpolation::Linear },
                Keyframe { time: 1.8, value: [0.0, -1.27, -1.33], interpolation: Interpolation::Linear },
                Keyframe { time: 2.3, value: [0.0, -1.27, -0.33], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, -15.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.6, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [-60.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.2, value: [30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3, value: [-2.0, -20.5, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.6, value: [-2.0, -20.5, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [-2.0, -10.5, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-2.0, -0.4, -3.9], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [-2.0, -4.3, -9.8], interpolation: Interpolation::Linear },
                Keyframe { time: 2.2, value: [-1.0, -2.5, -5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, 15.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.6, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [-60.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.2, value: [30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [-1.0, -20.5, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3, value: [2.0, -20.5, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.6, value: [2.0, -20.5, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1, value: [2.0, -10.5, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [2.0, -0.4, -3.9], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9, value: [2.0, -4.3, -9.8], interpolation: Interpolation::Linear },
                Keyframe { time: 2.2, value: [1.0, -2.5, -5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.8, value: [55.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [65.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.4, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "tail",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [50.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4, value: [55.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9, value: [55.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [17.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6, value: [5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `CamelAnimation.CAMEL_DASH`.
pub static CAMEL_DASH: AnimationDef = AnimationDef {
    length: 0.5,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "tail",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [67.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.125, value: [112.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [67.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [112.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [67.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.125, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [44.97272, 1.76749, -1.76833], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.125, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [44.97272, 1.76749, -1.76833], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [44.97272, 1.76749, -1.76833], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.125, value: [44.97272, -1.76749, 1.76833], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [44.97272, -1.76749, 1.76833], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.125, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.125, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -67.5, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, -67.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 67.5, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 67.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `CamelAnimation.CAMEL_IDLE`.
pub static CAMEL_IDLE: AnimationDef = AnimationDef {
    length: 4.0,
    channels: &[
        AnimationChannel {
            bone: "tail",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [5.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [4.98107, 0.43523, -4.98107], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [4.9872, -0.29424, 3.36745], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0, value: [5.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0, value: [-2.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 2.5, value: [0.0, 0.0, -45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.625, value: [0.0, 0.0, 22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.75, value: [0.0, 0.0, -45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.875, value: [0.0, 0.0, 22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, -45.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 2.5, value: [0.0, 0.0, 45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.625, value: [0.0, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.75, value: [0.0, 0.0, 45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.875, value: [0.0, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 45.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

/// `FrogAnimation.FROG_CROAK`.
pub static FROG_CROAK: AnimationDef = AnimationDef {
    length: 3.0,
    channels: &[
        AnimationChannel {
            bone: "croaking_body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4167, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4583, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.9583, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "croaking_body",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4167, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4583, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5417, value: [1.3, 2.1, 1.6], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [1.3, 2.1, 1.6], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7083, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.25, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.3333, value: [1.3, 2.1, 1.6], interpolation: Interpolation::Linear },
                Keyframe { time: 2.4167, value: [1.3, 2.1, 1.6], interpolation: Interpolation::Linear },
                Keyframe { time: 2.5, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.5833, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6667, value: [1.3, 2.1, 1.6], interpolation: Interpolation::Linear },
                Keyframe { time: 2.875, value: [1.3, 2.1, 1.6], interpolation: Interpolation::Linear },
                Keyframe { time: 2.9583, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `FrogAnimation.FROG_WALK`.
pub static FROG_WALK: AnimationDef = AnimationDef {
    length: 1.25,
    channels: &[
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -5.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.2917, value: [7.5, -2.67, -7.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7917, value: [22.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.125, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, -5.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.1, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.2917, value: [-0.5, -0.25, -0.13], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [-0.5, 0.1, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9583, value: [0.5, 1.0, -0.11], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.1, -2.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.125, value: [22.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4583, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [0.0, 5.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9583, value: [7.5, 2.33, 7.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.5, 0.1, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.2917, value: [-0.5, 1.0, 0.12], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [0.0, 0.1, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9583, value: [0.5, -0.25, -0.13], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.5, 0.1, 2.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.2917, value: [45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7917, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.1, 1.2], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.1, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4583, value: [0.0, 2.0, 1.06], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7917, value: [0.0, 0.1, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.1, 1.2], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-33.75, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.0417, value: [-45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7917, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9583, value: [45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [-33.75, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 1.14, 0.11], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.1, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7917, value: [0.0, 0.1, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.125, value: [0.0, 2.0, 0.95], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 1.14, 0.11], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 5.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.2917, value: [-7.5, 0.33, 7.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [0.0, -5.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9583, value: [-7.5, 0.33, -7.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 5.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `FrogAnimation.FROG_JUMP`.
pub static FROG_JUMP: AnimationDef = AnimationDef {
    length: 0.5,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [-22.5, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-56.14, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [-56.14, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-56.14, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [-56.14, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [45.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `FrogAnimation.FROG_TONGUE`.
pub static FROG_TONGUE: AnimationDef = AnimationDef {
    length: 0.5,
    channels: &[
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.0833, value: [-60.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4167, value: [-60.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.0833, value: [0.998, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4167, value: [0.998, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "tongue",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.0833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4167, value: [-18.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "tongue",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0833, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.5, 1.0, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.4167, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `FrogAnimation.FROG_SWIM`.
pub static FROG_SWIM: AnimationDef = AnimationDef {
    length: 1.04167,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [-10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [90.0, 22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [45.0, 22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [-22.5, -22.5, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.875, value: [-45.0, -22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [22.5, 0.0, 22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [90.0, 22.5, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -0.64, 2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [0.0, -0.64, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.875, value: [0.0, -0.27, -1.14], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [0.0, -1.45, 0.43], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [0.0, -0.64, 2.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [90.0, -22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [45.0, -22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [-22.5, 22.5, 22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.875, value: [-45.0, 22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [22.5, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [90.0, -22.5, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -0.64, 2.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [0.0, -0.64, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.875, value: [0.0, -0.27, -1.14], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [0.0, -1.45, 0.43], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [0.0, -0.64, 2.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [67.5, -45.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7917, value: [90.0, 45.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [-2.5, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [-2.0, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [1.0, -2.0, -1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7917, value: [0.58, 0.0, -2.83], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [-2.5, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [-2.5, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [67.5, 45.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7917, value: [90.0, -45.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [2.5, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [2.0, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [-1.0, -2.0, -1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7917, value: [-0.58, 0.0, -2.83], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [2.5, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0417, value: [2.5, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

/// `FrogAnimation.FROG_IDLE_WATER`.
pub static FROG_IDLE_WATER: AnimationDef = AnimationDef {
    length: 3.0,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.625, value: [-10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [0.0, 0.0, -45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, -22.5], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [-1.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [-1.0, -0.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [-1.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 22.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [0.0, 0.0, 45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 22.5], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_arm",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.2083, value: [1.0, -0.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [1.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [22.5, -22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [22.5, -22.5, -45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [22.5, -22.5, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [0.0, -1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [22.5, 22.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [22.5, 22.5, 45.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [22.5, 22.5, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [0.0, -1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.0, value: [0.0, 0.0, 1.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

/// `SnifferAnimation.BABY_TRANSFORM`.
pub static BABY_TRANSFORM: AnimationDef = AnimationDef {
    length: 0.0,
    channels: &[
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.2, 1.2, 1.2], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 1.0, 1.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_SNIFFSNIFF`.
pub static SNIFFER_SNIFFSNIFF: AnimationDef = AnimationDef {
    length: 8.0,
    channels: &[
        AnimationChannel {
            bone: "nose",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5417, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [1.0, 0.5, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [1.0, 2.5, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7917, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9167, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [1.0, 3.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.125, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_LONGSNIFF`.
pub static SNIFFER_LONGSNIFF: AnimationDef = AnimationDef {
    length: 1.0,
    channels: &[
        AnimationChannel {
            bone: "nose",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0833, value: [1.0, 0.7, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.125, value: [1.0, 3.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.25, value: [1.0, 3.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.7083, value: [1.0, 4.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.8333, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.125, value: [-5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.875, value: [-20.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_WALK`.
pub static SNIFFER_WALK: AnimationDef = AnimationDef {
    length: 2.0,
    channels: &[
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-7.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-7.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 2.67, -0.67], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3333, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9167, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 2.67, -0.67], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [25.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -0.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 2.22, 0.78], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, -0.5], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9167, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [25.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [25.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 2.22, 0.78], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3333, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, -0.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 2.22, 0.78], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, 0.0, -2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [-1.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [1.0, 0.0, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-1.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [1.0, 0.0, -2.5], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.2083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.375, value: [0.0, -1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, -1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [7.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.1667, value: [9.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.875, value: [-1.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.25, value: [7.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.75, value: [5.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0, value: [7.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [0.0, 0.0, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, -7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5, value: [0.0, 0.0, 7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 7.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_SNIFF_SEARCH`.
pub static SNIFFER_SNIFF_SEARCH: AnimationDef = AnimationDef {
    length: 2.0,
    channels: &[
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-7.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-7.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 2.67, -0.67], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3333, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9167, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 2.67, -0.67], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [25.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -0.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 2.22, 0.78], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, -0.5], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [0.0, 0.0, 3.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9167, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.1667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [25.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.1667, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [-35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [25.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 2.22, 0.78], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3333, value: [0.0, 4.0, -1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 0.0, -2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, -0.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 2.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 2.22, 0.78], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [1.25, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.125, value: [33.61503, 11.46526, 9.803], interpolation: Interpolation::Linear },
                Keyframe { time: 0.875, value: [34.71128, 17.67415, 14.15251], interpolation: Interpolation::Linear },
                Keyframe { time: 1.125, value: [37.21128, -17.67415, -14.15251], interpolation: Interpolation::Linear },
                Keyframe { time: 1.875, value: [38.30529, -21.62827, -17.40292], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, -2.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, -2.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.25, value: [0.0, 0.0, -15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, -2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 0.0, -15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, -15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, -2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 0.0, -15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.25, value: [0.0, 0.0, 15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [0.0, 0.0, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, 0.0, 15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [0.0, 0.0, 15.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "nose",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.0833, value: [1.0, 1.5, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.2083, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.375, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [1.0, 2.5, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.625, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.8333, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9167, value: [1.0, 2.5, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0833, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2917, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.3333, value: [1.0, 2.5, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.625, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.6667, value: [1.0, 3.5, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.8333, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_DIG`.
pub static SNIFFER_DIG: AnimationDef = AnimationDef {
    length: 8.0,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [1.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [-5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.5, value: [2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.5, value: [2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 4.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 4.5, value: [2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 5.6667, value: [5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 5.8333, value: [-2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 6.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, -7.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 0.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5417, value: [1.04, 0.98, 1.02], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.1667, value: [10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.4167, value: [-10.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.875, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.5, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.6667, value: [38.44, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.875, value: [10.95951, 13.57454, -14.93501], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.2083, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.5833, value: [55.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.7917, value: [4.2932, -16.187, 10.90042], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.125, value: [47.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.4167, value: [54.71135, 7.98009, -5.56662], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.5, value: [55.72895, -6.77684, 4.46197], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.5833, value: [54.71135, 7.98009, -5.56662], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.6667, value: [55.72895, -6.77684, 4.46197], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.75, value: [54.71135, 7.98009, -5.56662], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 4.8333, value: [55.72895, -6.77684, 4.46197], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.0, value: [65.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.75, value: [65.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 5.9167, value: [-32.5, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 6.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.625, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.875, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0833, value: [0.0, 3.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.2917, value: [0.0, 6.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.2083, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 4.125, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 5.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 5.75, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 6.0, value: [0.0, 1.5, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 6.25, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, -2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [0.0, 0.0, -50.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, -30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 5.9167, value: [0.0, 0.0, -30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 6.0833, value: [0.0, 0.0, -65.0], interpolation: Interpolation::Linear },
                Keyframe { time: 6.3333, value: [0.0, 0.0, -30.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 2.5], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [0.0, 0.0, 50.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5833, value: [0.0, 0.0, 30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 5.9167, value: [0.0, 0.0, 30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 6.0833, value: [0.0, 0.0, 65.0], interpolation: Interpolation::Linear },
                Keyframe { time: 6.3333, value: [0.0, 0.0, 30.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, 0.0, 90.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2917, value: [-2.0, -0.75, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [-4.0, -5.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [0.0, 0.0, 90.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [-2.0, -0.75, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [-4.0, -5.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 90.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [-2.0, -0.75, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-4.0, -5.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, 0.0, -90.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2917, value: [2.0, -0.75, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [4.0, -5.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [0.0, 0.0, -90.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [2.0, -0.75, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [4.0, -5.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, -90.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.3333, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.4167, value: [2.0, -0.75, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [4.0, -5.5, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_STAND_UP`.
pub static SNIFFER_STAND_UP: AnimationDef = AnimationDef {
    length: 3.0,
    channels: &[
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-2.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.25, value: [0.0, -7.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.75, value: [0.0, -7.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.7083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.3333, value: [-5.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.7083, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.0, value: [10.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, 1.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9167, value: [0.0, 0.0, -30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2083, value: [0.0, 0.0, -5.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.9167, value: [0.0, 0.0, 30.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2083, value: [0.0, 0.0, 5.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [-4.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.2083, value: [6.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0833, value: [0.0, 0.0, 90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0833, value: [-4.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [6.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.1667, value: [0.0, 0.0, 90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.1667, value: [-4.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4167, value: [6.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, -90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0, value: [4.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.2083, value: [-6.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0833, value: [0.0, 0.0, -90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.0833, value: [4.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.3333, value: [-6.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.5833, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.1667, value: [0.0, 0.0, -90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 0.1667, value: [4.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.4167, value: [-6.0, -5.5, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.6667, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_BABY_FALL`.
pub static SNIFFER_BABY_FALL: AnimationDef = AnimationDef {
    length: 4.0,
    channels: &[
        AnimationChannel {
            bone: "bone",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [-98.91, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9583, value: [-90.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.7083, value: [-68.28, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.9583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "bone",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 20.0, 17.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [0.0, 25.19, 20.37], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.9583, value: [0.0, 20.0, 17.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.7083, value: [0.0, 17.06, 11.25], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.8333, value: [0.0, 9.85, 2.2], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.9583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "body",
            target: ChannelTarget::Scale,
            keyframes: &[
                Keyframe { time: 1.0, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9583, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.9167, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [1.05, 0.95, 1.05], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0833, value: [1.0, 1.0, 1.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.2917, value: [17.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9583, value: [-10.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.75, value: [35.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.9167, value: [-30.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0417, value: [7.5, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.125, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 7.0, 19.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 7.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9583, value: [0.0, 7.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.75, value: [0.0, 7.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.9583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, -5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9583, value: [0.0, 0.0, -5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.7083, value: [0.0, 0.0, -5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.9167, value: [0.0, 0.0, -90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.125, value: [0.0, 0.0, -5.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.9583, value: [0.0, 0.0, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.7083, value: [0.0, 0.0, 5.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.9167, value: [0.0, 0.0, 90.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 3.125, value: [0.0, 0.0, 5.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.25, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.5, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.75, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.625, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.875, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.125, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.375, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.625, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.25, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.5, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "right_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.25, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.5, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.75, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_front_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.375, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.625, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.875, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.125, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.375, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.625, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_mid_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.25, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.75, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.0, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.25, value: [-15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 2.5, value: [15.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 3.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
        AnimationChannel {
            bone: "left_hind_leg",
            target: ChannelTarget::Position,
            keyframes: &[
                Keyframe { time: 1.0, value: [0.0, 4.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 1.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
            ],
        },
    ],
};

/// `SnifferAnimation.SNIFFER_HAPPY`.
pub static SNIFFER_HAPPY: AnimationDef = AnimationDef {
    length: 2.0,
    channels: &[
        AnimationChannel {
            bone: "head",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::Linear },
                Keyframe { time: 0.5, value: [-32.00206, 19.3546, -11.70092], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.5, value: [-32.00206, -19.3546, 11.70092], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 2.0, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "left_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [0.0, 0.0, -67.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.125, value: [0.0, 0.0, -67.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2917, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
        AnimationChannel {
            bone: "right_ear",
            target: ChannelTarget::Rotation,
            keyframes: &[
                Keyframe { time: 0.5, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.75, value: [0.0, 0.0, 67.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 0.9583, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.125, value: [0.0, 0.0, 67.5], interpolation: Interpolation::CatmullRom },
                Keyframe { time: 1.2917, value: [0.0, 0.0, 0.0], interpolation: Interpolation::CatmullRom },
            ],
        },
    ],
};
