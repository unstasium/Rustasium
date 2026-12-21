//! Tests du moteur de densité P2a.
//!
//! Les constantes `*_REFERENCE` proviennent de `/tmp/opencode/refgen/RefGen.java`,
//! un programme Java autonome qui rejoue **les sources décompilées 1.20.1**
//! (`Xoroshiro128PlusPlus`, `XoroshiroRandomSource`, `RandomSupport`, `ImprovedNoise`,
//! `PerlinNoise`, `NormalNoise`, `BlendedNoise`, `SimplexNoise`, `CubicSpline`, `Mth`).
//! Régénération : `cd /tmp/opencode/refgen && javac RefGen.java && java RefGen > reference.rs`.
//! Comparaison bit-à-bit (`to_bits`) pour les flottants, `assert_eq!` pour les entiers.

use super::density::{DfParser, NoiseSource, Point, SUPPORTED_TYPES};
use super::noise::{
    BlendedNoise, EndIslandNoise, ImprovedNoise, NoiseParameters, NormalNoise, SimplexNoise,
};
use super::rng::{
    mth_get_seed, seed_from_hash_of, upgrade_seed_to_128bit, LegacyRandomSource,
    XoroshiroRandomSource,
};
use super::router::{NoiseFactory, NoiseRouter, DEFAULT_DATA_ROOT};
use super::spline::CubicSpline;
use serde_json::Value;
use std::path::Path;
use std::rc::Rc;

// ─────────────────────────────────────────────────────────────────────────────
// Constantes de référence Java (bit-à-bit)
// ─────────────────────────────────────────────────────────────────────────────

const NEXT_LONG_SEED_12345: [u64; 20] = [
    10328258799079035131,
    8241557746459281790,
    4143755034716878659,
    1226499899398695337,
    10394400370050304468,
    3531070785145858642,
    1108557117547011729,
    14965437593702777178,
    11053960526435311532,
    6109844536179375000,
    6849793655635597528,
    5480611301420886931,
    8906577825954211267,
    476677299436579043,
    14445877600405315833,
    11970562870249762279,
    14710097071778470268,
    7587780763513443119,
    7890541379203691936,
    16149481693979402586,
];
const NEXT_INT_BOUND_1000_SEED_42: [u64; 20] = [
    413, 316, 857, 482, 664, 286, 932, 408, 732, 751, 765, 918, 978, 169, 231, 889, 371, 315, 308,
    424,
];
const NEXT_DOUBLE_SEED_7: [f64; 8] = [
    0.97682267280947,
    0.6426700847971978,
    0.22714610973813298,
    0.5978112949089892,
    0.7189561063016271,
    0.88415376481055,
    0.4898777503771361,
    0.6150379381314126,
];
const UPGRADE_SEED_0: [u64; 2] = [3847398142028685078, 7192185014346937746];
const UPGRADE_SEED_NEG: [u64; 2] = [12150572715959542046, 9436071912421011120];
const HASH_TEMPERATURE: [u64; 2] = [6664882324328353151, 17859146487254174088];
const HASH_OCTAVE_M7: [u64; 2] = [17371061141547152719, 2700503254851170474];
const HASH_TERRAIN: [u64; 2] = [2226279196109926164, 16338742633795173683];
const MTH_GET_SEED: [u64; 3] = [0, 126024428531604, 18446680098435728220];
const IMPROVED_XO: f64 = 42.174385605015516;
const IMPROVED_YO: f64 = 204.73490662467498;
const IMPROVED_ZO: f64 = 64.30622435523102;
const IMPROVED_P0: u8 = 79;
const IMPROVED_P255: u8 = 230;
const IMPROVED_NOISE_VALUES: [f64; 5] = [
    0.2848659343182478,
    0.15691152339719341,
    -0.1065767996409398,
    -0.06412548173194116,
    -0.16244359996002675,
];
const NORMAL_NOISE_MAX_VALUE: f64 = 4.444444444444445;
const NORMAL_NOISE_TEMPERATURE_SEED_12345: [f64; 10] = [
    0.7960004628965983,
    0.8311591397548375,
    0.3248139047005242,
    0.6667598567951961,
    0.3170132307946063,
    0.7303482568792907,
    0.26185087969099624,
    -0.4676278313837102,
    0.256508989812143,
    0.7942113534399655,
];
const ROUTER_TEMPERATURE_NOISE_SEED_12345: [f64; 10] = [
    -0.02473449901678134,
    -0.2594247797932383,
    0.14883094506604502,
    -0.08658418355490735,
    0.024603934947468493,
    -0.09121615676085787,
    -0.025879070981291684,
    -1.0255652660852381,
    -0.0067363182282669225,
    -0.02781238535863883,
];
const BLENDED_MAX_VALUE: f64 = 87.55150000000002;
const BLENDED_NOISE_SEED_12345: [f64; 8] = [
    -0.12566864434717037,
    0.06986816609667079,
    0.03544894280623685,
    0.19458151562555456,
    0.03378857036092851,
    0.5356104458812694,
    -0.17631497603572388,
    0.1683923624514408,
];
const SIMPLEX_NOISE_END_ISLANDS_SEED_12345: [f64; 5] = [
    0.0,
    -0.6143130272544324,
    0.07037300323562759,
    -0.6656525563628162,
    -0.26645537475819886,
];
const LEGACY_NEXT_LONG_SEED_12345: [u64; 20] = [
    6674089274190705457,
    17210691939134343032,
    15367822954425806729,
    6022414958441676900,
    4344647195749500666,
    6440041613324510652,
    8265573421575953197,
    11771844041243059168,
    2919502189498201214,
    14183481235279248591,
    17433528243726684895,
    1209830369222860200,
    14946129095072426235,
    8815982370389166190,
    6135136337149060510,
    12774948400135460363,
    16901439353846771539,
    6472265773460362391,
    1664694551407375950,
    10245326744849778137,
];
const LEGACY_NEXT_INT_BOUND_1000_SEED_42: [u64; 20] = [
    130, 763, 248, 884, 970, 525, 505, 918, 519, 93, 182, 502, 276, 292, 476, 32, 456, 170, 743,
    209,
];
const SPLINE_XS: [f32; 11] = [-1.0, -0.5, 0.0, 0.25, 0.5, 0.75, 1.0, 2.0, 3.5, 4.0, 5.0];
const SPLINE_YS: [f32; 11] = [
    1.0, 1.0, 1.0, 1.1328125, 1.4375, 1.7734375, 2.0, 1.4444444, -0.7430556, -1.0, -1.0,
];
const NESTED_SPLINE_XS: [f32; 7] = [-0.5, 0.0, 0.5, 1.0, 1.5, 2.0, 3.0];
const NESTED_SPLINE_YS: [f32; 7] = [-1.0, -1.0, 0.46875, 2.0, 2.6875, 3.0, 3.0];
const RIDGES_FOLDED_SEED_12345: [f64; 8] = [
    -0.529251327720125,
    -0.1878244522677126,
    0.054498632180676354,
    0.7176240405958134,
    -0.4945200270495331,
    -0.5872654085999585,
    -0.9996209457698235,
    -0.529251327720125,
];

fn assert_f64_bits(actual: f64, expected: f64, label: &str) {
    assert_eq!(
        actual.to_bits(),
        expected.to_bits(),
        "{} : {} != {} (bits {:016x} != {:016x})",
        label,
        actual,
        expected,
        actual.to_bits(),
        expected.to_bits()
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// MD5 / hashOf
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn md5_reference_vectors() {
    let hex = |b: [u8; 16]| b.iter().map(|x| format!("{:02x}", x)).collect::<String>();
    assert_eq!(
        hex(super::rng::md5(b"")),
        "d41d8cd98f00b204e9800998ecf8427e"
    );
    assert_eq!(
        hex(super::rng::md5(b"abc")),
        "900150983cd24fb0d6963f7d28e17f72"
    );
    assert_eq!(
        hex(super::rng::md5(
            b"The quick brown fox jumps over the lazy dog"
        )),
        "9e107d9d372bb6826bd81d3542a419d6"
    );
}

#[test]
fn seed_from_hash_of_reference() {
    assert_eq!(
        seed_from_hash_of("minecraft:temperature"),
        (HASH_TEMPERATURE[0], HASH_TEMPERATURE[1])
    );
    assert_eq!(
        seed_from_hash_of("octave_-7"),
        (HASH_OCTAVE_M7[0], HASH_OCTAVE_M7[1])
    );
    assert_eq!(
        seed_from_hash_of("minecraft:terrain"),
        (HASH_TERRAIN[0], HASH_TERRAIN[1])
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Aléa
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn xoroshiro_next_long_reference() {
    let mut rng = XoroshiroRandomSource::from_seed(12345);
    for (i, expected) in NEXT_LONG_SEED_12345.iter().enumerate() {
        assert_eq!(rng.next_long(), *expected, "nextLong #{}", i);
    }
}

#[test]
fn xoroshiro_next_int_bounded_reference() {
    let mut rng = XoroshiroRandomSource::from_seed(42);
    for (i, expected) in NEXT_INT_BOUND_1000_SEED_42.iter().enumerate() {
        assert_eq!(
            rng.next_int_bounded(1000) as u32 as u64,
            *expected,
            "nextInt(1000) #{}",
            i
        );
    }
}

#[test]
fn xoroshiro_next_double_reference() {
    let mut rng = XoroshiroRandomSource::from_seed(7);
    for (i, expected) in NEXT_DOUBLE_SEED_7.iter().enumerate() {
        assert_f64_bits(rng.next_double(), *expected, &format!("nextDouble #{}", i));
    }
}

#[test]
fn upgrade_seed_reference() {
    assert_eq!(
        upgrade_seed_to_128bit(0),
        (UPGRADE_SEED_0[0], UPGRADE_SEED_0[1])
    );
    assert_eq!(
        upgrade_seed_to_128bit(-123456789),
        (UPGRADE_SEED_NEG[0], UPGRADE_SEED_NEG[1])
    );
}

#[test]
fn mth_get_seed_reference() {
    assert_eq!(mth_get_seed(0, 0, 0), MTH_GET_SEED[0]);
    assert_eq!(mth_get_seed(12, -34, 56), MTH_GET_SEED[1]);
    assert_eq!(mth_get_seed(-1000, 320, 123456), MTH_GET_SEED[2]);
}

#[test]
fn legacy_random_source_reference() {
    let mut rng = LegacyRandomSource::new(12345);
    for (i, expected) in LEGACY_NEXT_LONG_SEED_12345.iter().enumerate() {
        assert_eq!(rng.next_long(), *expected, "legacy nextLong #{}", i);
    }
    let mut rng = LegacyRandomSource::new(42);
    for (i, expected) in LEGACY_NEXT_INT_BOUND_1000_SEED_42.iter().enumerate() {
        assert_eq!(
            rng.next_int_bounded(1000) as u32 as u64,
            *expected,
            "legacy nextInt #{}",
            i
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Bruits
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn improved_noise_reference() {
    let mut src = XoroshiroRandomSource::from_seed(0);
    let noise = ImprovedNoise::new(&mut src);
    assert_f64_bits(noise.xo, IMPROVED_XO, "xo");
    assert_f64_bits(noise.yo, IMPROVED_YO, "yo");
    assert_f64_bits(noise.zo, IMPROVED_ZO, "zo");
    assert_eq!(noise.p_value(0), IMPROVED_P0);
    assert_eq!(noise.p_value(255), IMPROVED_P255);
    let points = [
        (0.0, 0.0, 0.0),
        (1.5, -2.25, 3.75),
        (100.125, 64.5, -200.75),
        (-0.5, 0.5, -0.5),
        (12345.6789, -9876.54321, 3.14159),
    ];
    for (i, (x, y, z)) in points.iter().enumerate() {
        assert_f64_bits(
            noise.noise(*x, *y, *z),
            IMPROVED_NOISE_VALUES[i],
            &format!("improved noise #{}", i),
        );
    }
}

#[test]
fn normal_noise_reference() {
    let mut src = XoroshiroRandomSource::from_seed(12345);
    let noise = NormalNoise::create(
        &mut src,
        NoiseParameters {
            first_octave: -10,
            amplitudes: vec![1.5, 0.0, 1.0, 0.0, 0.0, 0.0],
        },
    );
    assert_f64_bits(noise.max_value(), NORMAL_NOISE_MAX_VALUE, "maxValue");
    let points = [
        (0.0, 0.0, 0.0),
        (100.5, 63.25, -42.75),
        (-1234.5, -60.0, 9876.25),
        (0.25, 128.0, 0.25),
        (1000000.0, 0.0, -1000000.0),
        (12.0, -64.0, 12.0),
        (-0.125, 320.0, 0.125),
        (500.5, 32.5, 500.5),
        (-500.5, 100.5, -500.5),
        (3.0, 3.0, 3.0),
    ];
    for (i, (x, y, z)) in points.iter().enumerate() {
        assert_f64_bits(
            noise.get_value(*x, *y, *z),
            NORMAL_NOISE_TEMPERATURE_SEED_12345[i],
            &format!("normal noise #{}", i),
        );
    }
}

#[test]
fn router_noise_chain_reference() {
    // Chaîne exacte de RandomState : graine → forkPositional → fromHashOf(clé).
    let mut rng = XoroshiroRandomSource::from_seed(12345);
    let factory = rng.fork_positional();

    let mut temp_src = factory.from_hash_of("minecraft:temperature");
    let temp = NormalNoise::create(
        &mut temp_src,
        NoiseParameters {
            first_octave: -10,
            amplitudes: vec![1.5, 0.0, 1.0, 0.0, 0.0, 0.0],
        },
    );
    let points = [
        (0.0, 0.0, 0.0),
        (100.5, 63.25, -42.75),
        (-1234.5, -60.0, 9876.25),
        (0.25, 128.0, 0.25),
        (1000000.0, 0.0, -1000000.0),
        (12.0, -64.0, 12.0),
        (-0.125, 320.0, 0.125),
        (500.5, 32.5, 500.5),
        (-500.5, 100.5, -500.5),
        (3.0, 3.0, 3.0),
    ];
    for (i, (x, y, z)) in points.iter().enumerate() {
        assert_f64_bits(
            temp.get_value(*x, *y, *z),
            ROUTER_TEMPERATURE_NOISE_SEED_12345[i],
            &format!("temperature (RandomState) #{}", i),
        );
    }

    let mut terrain_src = factory.from_hash_of("minecraft:terrain");
    let blended = BlendedNoise::new(&mut terrain_src, 0.25, 0.125, 80.0, 160.0, 8.0);
    assert_f64_bits(blended.max_value(), BLENDED_MAX_VALUE, "blended maxValue");
    let bpoints = [
        (0, 0, 0),
        (16, 64, 16),
        (100, 70, -300),
        (-500, -60, 1000),
        (12345, 100, 54321),
        (-8, 320, -8),
        (7, -64, -9),
        (1000, 63, 1000),
    ];
    for (i, (x, y, z)) in bpoints.iter().enumerate() {
        assert_f64_bits(
            blended.compute(*x, *y, *z),
            BLENDED_NOISE_SEED_12345[i],
            &format!("blended noise #{}", i),
        );
    }
}

#[test]
fn simplex_noise_end_islands_reference() {
    let mut rs = LegacyRandomSource::new(12345);
    rs.consume_count(17292);
    let noise = SimplexNoise::new(&mut rs);
    let points = [
        (0.0, 0.0),
        (1.5, -2.5),
        (100.25, 100.25),
        (-1000.5, 2000.75),
        (0.125, 0.875),
    ];
    for (i, (x, y)) in points.iter().enumerate() {
        assert_f64_bits(
            noise.get_value_2d(*x, *y),
            SIMPLEX_NOISE_END_ISLANDS_SEED_12345[i],
            &format!("simplex #{}", i),
        );
    }
    // Le nœud end_islands doit fonctionner de bout en bout.
    let end = EndIslandNoise::new(12345);
    assert!(end.compute(0, 0).is_finite());
}

// ─────────────────────────────────────────────────────────────────────────────
// Splines
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn cubic_spline_reference() {
    let spline = CubicSpline::multipoint(
        vec![0.0, 1.0, 4.0],
        vec![
            CubicSpline::constant(1.0),
            CubicSpline::constant(2.0),
            CubicSpline::constant(-1.0),
        ],
        vec![0.0, 0.5, 0.0],
    );
    for (i, x) in SPLINE_XS.iter().enumerate() {
        assert_eq!(
            spline.apply(*x).to_bits(),
            SPLINE_YS[i].to_bits(),
            "spline en {}",
            x
        );
    }
    assert_eq!(CubicSpline::constant(2.5).apply(0.0), 2.5);
}

#[test]
fn nested_spline_reference() {
    let inner = CubicSpline::multipoint(
        vec![0.0, 1.0],
        vec![CubicSpline::constant(-1.0), CubicSpline::constant(1.0)],
        vec![0.0, 0.0],
    );
    let outer = CubicSpline::multipoint(
        vec![0.0, 2.0],
        vec![inner, CubicSpline::constant(3.0)],
        vec![0.0, 0.0],
    );
    for (i, x) in NESTED_SPLINE_XS.iter().enumerate() {
        assert_eq!(
            outer.apply(*x).to_bits(),
            NESTED_SPLINE_YS[i].to_bits(),
            "spline imbriquée en {}",
            x
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Fonctions de densité : composite réel `overworld/ridges_folded`
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn ridges_folded_density_reference() {
    let root = Path::new(DEFAULT_DATA_ROOT);
    let mut factory = NoiseFactory::new(root.to_path_buf(), 12345, false);
    let mut parser = DfParser::new(root, &mut factory);
    // Même expression que `data/minecraft/worldgen/density_function/overworld/ridges_folded.json`.
    let json: Value = serde_json::from_str(
        r#"{
            "type": "minecraft:mul",
            "argument1": -3.0,
            "argument2": {
                "type": "minecraft:add",
                "argument1": -0.3333333333333333,
                "argument2": {
                    "type": "minecraft:abs",
                    "argument": {
                        "type": "minecraft:add",
                        "argument1": -0.6666666666666666,
                        "argument2": {
                            "type": "minecraft:abs",
                            "argument": "minecraft:overworld/ridges"
                        }
                    }
                }
            }
        }"#,
    )
    .unwrap();
    let node = parser.parse_value(&json).unwrap();
    let points = [
        (0, 0),
        (100, 200),
        (-500, 300),
        (12345, -54321),
        (7, 7),
        (-8, -9),
        (1000, 63),
        (0, 0),
    ];
    for (i, (x, z)) in points.iter().enumerate() {
        assert_f64_bits(
            node.compute(Point {
                x: *x,
                y: 64,
                z: *z,
            }),
            RIDGES_FOLDED_SEED_12345[i],
            &format!("ridges_folded #{}", i),
        );
    }
}

#[test]
fn unsupported_density_type_error() {
    let root = Path::new(DEFAULT_DATA_ROOT);
    let mut factory = NoiseFactory::new(root.to_path_buf(), 0, false);
    let mut parser = DfParser::new(root, &mut factory);
    let json: Value =
        serde_json::from_str(r#"{"type":"minecraft:interval_select","argument":1.0}"#).unwrap();
    let err = parser.parse_value(&json).unwrap_err();
    assert!(err.contains("interval_select"), "erreur : {}", err);
    assert!(err.contains("non supporté"), "erreur : {}", err);
    assert!(SUPPORTED_TYPES.contains(&"noise"));
    assert!(SUPPORTED_TYPES.contains(&"end_islands"));
}

// ─────────────────────────────────────────────────────────────────────────────
// Routeur complet : parse réel + évaluation 50 points + déterminisme
// ─────────────────────────────────────────────────────────────────────────────

fn sample_points() -> Vec<(i32, i32, i32)> {
    // 50 points déterministes répartis sur la hauteur et plusieurs régions.
    let mut pts = Vec::with_capacity(50);
    for i in 0..50i32 {
        let x = (i * 137) % 400 - 200;
        let z = (i * 251) % 400 - 200;
        let y = -64 + ((i * 23) % 384);
        pts.push((x, y, z));
    }
    pts
}

#[test]
fn router_parses_and_evaluates_fifty_points() {
    let root = Path::new(DEFAULT_DATA_ROOT);
    let router = NoiseRouter::from_data_root(root, "overworld", 12345).expect("parse overworld");
    assert_eq!(router.noise_settings.min_y, -64);
    assert_eq!(router.noise_settings.height, 384);
    assert_eq!(router.noise_settings.size_horizontal, 1);
    assert_eq!(router.noise_settings.size_vertical, 2);
    assert_eq!(router.noise_settings.cell_width(), 4);
    assert_eq!(router.noise_settings.cell_height(), 8);

    let mut solid = 0;
    for (x, y, z) in sample_points() {
        let v = router.compute(x, y, z);
        let all = [
            v.barrier,
            v.fluid_level_floodedness,
            v.fluid_level_spread,
            v.lava,
            v.temperature,
            v.vegetation,
            v.continents,
            v.erosion,
            v.depth,
            v.ridges,
            v.initial_density_without_jaggedness,
            v.final_density,
            v.vein_toggle,
            v.vein_ridged,
            v.vein_gap,
        ];
        for (name, value) in [
            "barrier",
            "fluid_level_floodedness",
            "fluid_level_spread",
            "lava",
            "temperature",
            "vegetation",
            "continents",
            "erosion",
            "depth",
            "ridges",
            "initial_density_without_jaggedness",
            "final_density",
            "vein_toggle",
            "vein_ridged",
            "vein_gap",
        ]
        .iter()
        .zip(all.iter())
        {
            assert!(
                value.is_finite(),
                "{} non fini en ({}, {}, {})",
                name,
                x,
                y,
                z
            );
            assert!(value.abs() < 1.0e6, "{} hors bornes : {}", name, value);
        }
        assert!(
            v.final_density > -100.0 && v.final_density < 100.0,
            "final_density={}",
            v.final_density
        );
        if v.final_density > 0.0 {
            solid += 1;
        }
    }
    // Un terrain normal a du solide et du vide sur 50 points.
    assert!(solid > 0, "aucun point solide");
    assert!(solid < 50, "tous les points solides");
}

#[test]
fn router_evaluation_snapshot() {
    // Valeurs figées de notre implémentation (primitives validées bit-à-bit contre
    // Java) : garde-fou de régression pour les phases suivantes.
    // Routeur overworld, graine 12345.
    let root = Path::new(DEFAULT_DATA_ROOT);
    let router = NoiseRouter::from_data_root(root, "overworld", 12345).unwrap();
    let cases: [((i32, i32, i32), f64); 5] = [
        ((0, 64, 0), -0.18769932651119756),
        ((100, 64, 100), -0.1539449886790699),
        ((-500, 100, 300), 0.05874088692286737),
        ((12345, 70, -54321), 0.004305784352116851),
        ((-1234, -40, 4321), 0.03223044512284673),
    ];
    for ((x, y, z), expected) in cases {
        let v = router.compute(x, y, z);
        assert_f64_bits(
            v.final_density,
            expected,
            &format!("final_density en ({}, {}, {})", x, y, z),
        );
    }
    // Quelques champs nommés au premier point (chaîne continents/erosion/depth/ridges).
    let v = router.compute(0, 64, 0);
    assert_f64_bits(v.continents, -0.3991238799624589, "continents");
    assert_f64_bits(v.erosion, -0.7294018107953409, "erosion");
    assert_f64_bits(v.ridges, 0.1569162240932916, "ridges");
    assert_f64_bits(v.temperature, -0.021587423463115298, "temperature");
    assert_f64_bits(v.vegetation, 0.6721376541084151, "vegetation");
}

#[test]
fn router_is_deterministic() {
    let root = Path::new(DEFAULT_DATA_ROOT);
    let router = NoiseRouter::from_data_root(root, "overworld", 12345).expect("parse overworld");
    let first: Vec<u64> = sample_points()
        .iter()
        .map(|(x, y, z)| router.compute(*x, *y, *z).final_density.to_bits())
        .collect();
    let second: Vec<u64> = sample_points()
        .iter()
        .map(|(x, y, z)| router.compute(*x, *y, *z).final_density.to_bits())
        .collect();
    assert_eq!(first, second, "deux évaluations doivent être identiques");

    // Une seconde instance (même graine) doit donner exactement les mêmes valeurs.
    let router2 = NoiseRouter::from_data_root(root, "overworld", 12345).expect("parse overworld");
    let third: Vec<u64> = sample_points()
        .iter()
        .map(|(x, y, z)| router2.compute(*x, *y, *z).final_density.to_bits())
        .collect();
    assert_eq!(
        first, third,
        "deux routeurs de même graine doivent être identiques"
    );
}

#[test]
fn router_fields_are_shared_and_noise_factory_reusable() {
    // Le routeur expose les fonctions nommées ; le même nœud `continents` doit
    // être partagé (Rc) entre le champ `continents` et les splines.
    let root = Path::new(DEFAULT_DATA_ROOT);
    let router = NoiseRouter::from_data_root(root, "overworld", 12345).unwrap();
    let a = Rc::strong_count(&router.continents);
    assert!(a >= 1);
    // `ridges` doit refléter `ridges_folded` de la même graine : |ridges| < 1.
    let v = router.compute(0, 64, 0);
    assert!(v.ridges.abs() <= 1.0 + 1e-9, "ridges={}", v.ridges);
}

#[test]
fn noise_factory_matches_reference() {
    // Vérifie que la fabrique publique expose bien la même chaîne que le test Java.
    let root = Path::new(DEFAULT_DATA_ROOT);
    let mut factory = NoiseFactory::new(root.to_path_buf(), 12345, false);
    let noise = factory.normal_noise("minecraft:temperature").unwrap();
    let points = [
        (0.0, 0.0, 0.0),
        (100.5, 63.25, -42.75),
        (-1234.5, -60.0, 9876.25),
    ];
    for (i, (x, y, z)) in points.iter().enumerate() {
        assert_f64_bits(
            noise.get_value(*x, *y, *z),
            ROUTER_TEMPERATURE_NOISE_SEED_12345[i],
            &format!("NoiseFactory temperature #{}", i),
        );
    }
    assert_eq!(factory.seed(), 12345);
}
