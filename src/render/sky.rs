// render/sky.rs - Cycle jour/nuit : dôme céleste, soleil, lune, étoiles et
// bande d'horizon (port de `LevelRenderer.renderSky`, Vanilla 1.20.1).
//
// Références Java (`/home/eliott/mcp_reborn/src/main/java/net/minecraft/`) :
// - `client/renderer/LevelRenderer.java` : `renderSky`, `createStars`,
//   `drawStars`, `buildSkyDisc`, `createLightSky`/`createDarkSky` ;
// - `client/multiplayer/ClientLevel.java` : `getSkyColor`, `getCloudColor`,
//   `getStarBrightness`, `getSkyDarken` ;
// - `client/renderer/DimensionSpecialEffects.java` : `getSunriseColor`,
//   `OverworldEffects.getBrightnessDependentFogColor` ;
// - `client/renderer/FogRenderer.java` : `setupColor` (couleur de brouillard) ;
// - `world/level/dimension/DimensionType.java` : `timeOfDay`, `moonPhase` ;
// - `world/level/LevelTimeAccess.java` : `getTimeOfDay`.
//
// Convention de l'API : `set_time_of_day(t)` reçoit la fraction de journée
// Vanilla (`t = dayTime / 24000`) : 0 = lever (6 h), 0.25 = midi, 0.5 = coucher
// (18 h), 0.75 = minuit. La valeur interne `time_of_day` est celle de
// `DimensionType.timeOfDay` (0 = midi, 0.5 = minuit), comme les shaders Vanilla :
// elle est utilisée telle quelle dans `getSkyColor`, `getSunriseColor` et la
// rotation de la sphère céleste.

use wgpu::util::DeviceExt;

use crate::world::gen::dimension::Dimension;
use crate::world::gen::rng::LegacyRandomSource;

/// Rayon du disque de ciel (`LevelRenderer.SKY_DISC_RADIUS`).
pub const SKY_DISC_RADIUS: f32 = 512.0;
/// Hauteur du disque de ciel clair, relative à la caméra (`buildSkyDisc(16)`).
pub const SKY_DISC_HEIGHT: f32 = 16.0;
/// Hauteur du disque « sombre » (`buildSkyDisc(-16)` + `translate(0, 12, 0)`).
pub const DARK_DISC_HEIGHT: f32 = -4.0;
/// `ClientLevel.ClientLevelData.getHorizonHeight` (monde non superflat) : 63.
pub const HORIZON_HEIGHT: f32 = 63.0;
/// Demi-taille du quad du soleil (`renderSky`, f12 = 30).
pub const SUN_SIZE: f32 = 30.0;
/// Demi-taille du quad de la lune (`renderSky`, f12 = 20).
pub const MOON_SIZE: f32 = 20.0;
/// Distance des quads soleil/lune sur la sphère céleste (`renderSky`, y = ±100).
///
/// Distance de la sphère céleste (`LevelRenderer` : rayon 100). Le plan
/// lointain suit désormais `renderDistance · 64` (Vanilla), donc la sphère
/// n'est plus rasée par le clip.
pub const CELESTIAL_DISTANCE: f32 = 100.0;
/// Nombre d'itérations de `drawStars` (1500 quads potentiels).
pub const STAR_COUNT: usize = 1500;
/// Graine Vanilla des étoiles (`RandomSource.create(10842L)`).
pub const STAR_SEED: i64 = 10842;
/// Couleur de ciel de `minecraft:plains` (`sky_color` = 7907327 = 0x78A7FF).
pub const PLAINS_SKY_COLOR: [f32; 3] = [120.0 / 255.0, 167.0 / 255.0, 255.0 / 255.0];
/// Couleur de brouillard de `minecraft:plains` (`fog_color` = 12638463 = 0xC0D8FF).
pub const PLAINS_FOG_COLOR: [f32; 3] = [192.0 / 255.0, 216.0 / 255.0, 255.0 / 255.0];
/// Brouillard du Nether (`NetherEffects.getBrightnessDependentFogColor` :
/// couleur constante 0x330808).
pub const NETHER_FOG_COLOR: [f32; 3] = [
    0x33 as f32 / 255.0,
    0x08 as f32 / 255.0,
    0x08 as f32 / 255.0,
];
/// Brouillard de l'End (`EndEffects` : `0xA080A0 × 0.15`).
pub const END_FOG_COLOR: [f32; 3] = [
    0xA0 as f32 / 255.0 * 0.15,
    0x80 as f32 / 255.0 * 0.15,
    0xA0 as f32 / 255.0 * 0.15,
];
/// Demi-arête du cube `end_sky.png` (camera-relative, dans le plan lointain).
pub const END_SKY_DISTANCE: f32 = 100.0;
/// Teinte des sommets du ciel de l'End : `renderEndSky` color(40, 40, 40, 255).
/// Vanilla multiplie la texture par cette couleur ; on la convertit en linéaire
/// car la swapchain du moteur est sRGB (cf. `srgb_to_linear3`).
pub const END_SKY_TINT: f32 = 40.0 / 255.0;
/// `renderEndSky` : les UV vont de 0 à 16, la texture étant répétée 16 fois par
/// face (`TextureManager` laisse le wrap GL_REPEAT par défaut).
pub const END_SKY_UV_SCALE: f32 = 16.0;

const TAU: f32 = std::f32::consts::TAU;
const HALF_PI: f32 = std::f32::consts::FRAC_PI_2;

// ─────────────────────────────────────────────────────────────────────────────
// Math Vanilla (pur, testable sans GPU)
// ─────────────────────────────────────────────────────────────────────────────

/// `Mth.frac` : partie fractionnaire.
fn frac(x: f64) -> f64 {
    x - x.floor()
}

/// `DimensionType.timeOfDay(dayTime)` : convertit la fraction de journée
/// (`dayTime / 24000`, 0 = lever) en temps Vanilla (0 = midi, 0.5 = minuit).
pub fn vanilla_time_of_day(day_fraction: f32) -> f32 {
    let d0 = frac(day_fraction as f64 - 0.25);
    let d1 = 0.5 - (d0 * std::f64::consts::PI).cos() / 2.0;
    ((d0 * 2.0 + d1) / 3.0) as f32
}

/// Luminance pondérée Vanilla (`0.3·r + 0.59·g + 0.11·b`).
fn luma(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

/// `Level.getSunAngle` : `timeOfDay · 2π` (radians).
pub fn sun_angle(time_of_day: f32) -> f32 {
    time_of_day * TAU
}

/// `LevelRenderer.renderSky` : direction du soleil après
/// `mulPose(YP, -90°) · mulPose(XP, timeOfDay·360°)` appliqué à `(0, 1, 0)`.
pub fn sun_direction(time_of_day: f32) -> [f32; 3] {
    let a = sun_angle(time_of_day);
    [-a.sin(), a.cos(), 0.0]
}

/// Direction de la lune : `(0, -1, 0)` dans le même repère céleste.
pub fn moon_direction(time_of_day: f32) -> [f32; 3] {
    let s = sun_direction(time_of_day);
    [-s[0], -s[1], -s[2]]
}

/// Direction de visée (`Camera.getLookVector`) extraite de la matrice
/// projection · vue.
///
/// Pour une projection perspective standard, la 2ᵉ rangée de `P·V` vaut
/// `(far+near)/(near-far) · backward`, soit exactement l'axe avant de la
/// caméra (le facteur est négatif). En stockage colonne (`[[f32; 4]; 4]`),
/// cette rangée est `[mvp[0][2], mvp[1][2], mvp[2][2]]`.
pub fn camera_look_from_mvp(mvp: &[[f32; 4]; 4]) -> [f32; 3] {
    let v = [mvp[0][2], mvp[1][2], mvp[2][2]];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, -1.0]
    }
}

/// `CubicSampler.gaussianSampleVec3` : moyenne 6³ pondérée par le noyau
/// gaussien `{0,1,4,6,4,1,0}` autour de `pos` (coordonnées **quart**).
pub fn gaussian_sample3(
    pos: [f64; 3],
    fetch: &dyn Fn(i32, i32, i32) -> [f32; 3],
) -> [f32; 3] {
    const K: [f64; 7] = [0.0, 1.0, 4.0, 6.0, 4.0, 1.0, 0.0];
    let i = pos[0].floor() as i32;
    let j = pos[1].floor() as i32;
    let k = pos[2].floor() as i32;
    let fx = pos[0] - i as f64;
    let fy = pos[1] - j as f64;
    let fz = pos[2] - k as f64;
    let lerp = |t: f64, a: f64, b: f64| a + t * (b - a);
    let mut total = 0.0f64;
    let mut acc = [0.0f32; 3];
    for l in 0..6 {
        let wx = lerp(fx, K[l + 1], K[l]);
        let qx = i - 2 + l as i32;
        for m in 0..6 {
            let wy = lerp(fy, K[m + 1], K[m]);
            let qy = j - 2 + m as i32;
            for n in 0..6 {
                let wz = lerp(fz, K[n + 1], K[n]);
                let qz = k - 2 + n as i32;
                let w = wx * wy * wz;
                total += w;
                let c = fetch(qx, qy, qz);
                acc[0] += c[0] * w as f32;
                acc[1] += c[1] * w as f32;
                acc[2] += c[2] * w as f32;
            }
        }
    }
    let inv = if total.abs() > 1e-12 {
        (1.0 / total) as f32
    } else {
        0.0
    };
    [acc[0] * inv, acc[1] * inv, acc[2] * inv]
}

/// Variante de [`gaussian_sample3`] pour **deux** couleurs partageant les
/// mêmes coordonnées (`ClientLevel.getSkyColor` + `FogRenderer.setupColor`) :
/// un seul appel à `fetch` par point (6³ = 216 au lieu de 2 × 216) et poids
/// `wx`/`wy`/`wz` précalculés hors des boucles. Même noyau, même ordre
/// d'accumulation (résultat identique bit à bit à deux appels séparés).
pub fn gaussian_sample3_pair(
    pos: [f64; 3],
    fetch: &dyn Fn(i32, i32, i32) -> ([f32; 3], [f32; 3]),
) -> ([f32; 3], [f32; 3]) {
    const K: [f64; 7] = [0.0, 1.0, 4.0, 6.0, 4.0, 1.0, 0.0];
    let i = pos[0].floor() as i32;
    let j = pos[1].floor() as i32;
    let k = pos[2].floor() as i32;
    let fx = pos[0] - i as f64;
    let fy = pos[1] - j as f64;
    let fz = pos[2] - k as f64;
    let lerp = |t: f64, a: f64, b: f64| a + t * (b - a);
    let mut wx = [0.0f64; 6];
    let mut wy = [0.0f64; 6];
    let mut wz = [0.0f64; 6];
    for l in 0..6 {
        wx[l] = lerp(fx, K[l + 1], K[l]);
        wy[l] = lerp(fy, K[l + 1], K[l]);
        wz[l] = lerp(fz, K[l + 1], K[l]);
    }
    let mut total = 0.0f64;
    let mut acc_a = [0.0f32; 3];
    let mut acc_b = [0.0f32; 3];
    for l in 0..6 {
        let qx = i - 2 + l as i32;
        let wxl = wx[l];
        for m in 0..6 {
            let qy = j - 2 + m as i32;
            let wxy = wxl * wy[m];
            for n in 0..6 {
                let qz = k - 2 + n as i32;
                let w = wxy * wz[n];
                total += w;
                let (a, b) = fetch(qx, qy, qz);
                let wf = w as f32;
                acc_a[0] += a[0] * wf;
                acc_a[1] += a[1] * wf;
                acc_a[2] += a[2] * wf;
                acc_b[0] += b[0] * wf;
                acc_b[1] += b[1] * wf;
                acc_b[2] += b[2] * wf;
            }
        }
    }
    let inv = if total.abs() > 1e-12 {
        (1.0 / total) as f32
    } else {
        0.0
    };
    (
        [acc_a[0] * inv, acc_a[1] * inv, acc_a[2] * inv],
        [acc_b[0] * inv, acc_b[1] * inv, acc_b[2] * inv],
    )
}

/// `ClientLevel.getSkyColor` : couleur du ciel = couleur du biome × facteur
/// horaire, puis assombrie par la pluie (`×5/16`), l'orage et enfin éclaircie
/// par le flash d'éclair (`getSkyFlashTime`, `0.45` vers `(0.8, 0.8, 1.0)`).
pub fn sky_color(
    time_of_day: f32,
    biome_sky: [f32; 3],
    rain: f32,
    thunder: f32,
    flash_time: f32,
) -> [f32; 3] {
    let f1 = ((time_of_day * TAU).cos() * 2.0 + 0.5).clamp(0.0, 1.0);
    let mut c = [biome_sky[0] * f1, biome_sky[1] * f1, biome_sky[2] * f1];
    if rain > 0.0 {
        let g = luma(c) * 0.6;
        let f7 = 1.0 - rain * 0.75;
        for v in c.iter_mut() {
            *v = *v * f7 + g * (1.0 - f7);
        }
    }
    if thunder > 0.0 {
        let g = luma(c) * 0.2;
        let f8 = 1.0 - thunder * 0.75;
        for v in c.iter_mut() {
            *v = *v * f8 + g * (1.0 - f8);
        }
    }
    // `ClientLevel.getSkyColor` : `f11 = min(i - partialTick, 1) * 0.45`.
    if flash_time > 0.0 {
        let f11 = flash_time.min(1.0) * 0.45;
        for (v, target) in c.iter_mut().zip([0.8f32, 0.8, 1.0]) {
            *v = *v * (1.0 - f11) + target * f11;
        }
    }
    c
}

/// `ClientLevel.getCloudColor` : couleur des nuages (blanc le jour, sombre la
/// nuit, gris sous la pluie/orage).
pub fn cloud_color(time_of_day: f32, rain: f32, thunder: f32) -> [f32; 3] {
    let f1 = ((time_of_day * TAU).cos() * 2.0 + 0.5).clamp(0.0, 1.0);
    let mut c = [1.0f32, 1.0, 1.0];
    if rain > 0.0 {
        let g = luma(c) * 0.6;
        let f7 = 1.0 - rain * 0.95;
        for v in c.iter_mut() {
            *v = *v * f7 + g * (1.0 - f7);
        }
    }
    c[0] *= f1 * 0.9 + 0.1;
    c[1] *= f1 * 0.9 + 0.1;
    c[2] *= f1 * 0.85 + 0.15;
    if thunder > 0.0 {
        let g = luma(c) * 0.2;
        let f8 = 1.0 - thunder * 0.95;
        for v in c.iter_mut() {
            *v = *v * f8 + g * (1.0 - f8);
        }
    }
    c
}

/// `ClientLevel.getStarBrightness` : 0 le jour, 0.5 à minuit.
pub fn star_brightness(time_of_day: f32) -> f32 {
    let f1 = (1.0 - ((time_of_day * TAU).cos() * 2.0 + 0.25)).clamp(0.0, 1.0);
    f1 * f1 * 0.5
}

/// `DimensionSpecialEffects.getSunriseColor` : couleur de la bande d'horizon
/// (rgb + alpha), `None` hors de la fenêtre de lever/coucher.
pub fn sunrise_color(time_of_day: f32) -> Option<[f32; 4]> {
    let f1 = (time_of_day * TAU).cos();
    if (-0.4..=0.4).contains(&f1) {
        let f3 = (f1 - 0.0) / 0.4 * 0.5 + 0.5;
        let mut f4 = 1.0 - (1.0 - (f3 * std::f32::consts::PI).sin()) * 0.99;
        f4 *= f4;
        Some([f3 * 0.3 + 0.7, f3 * f3 * 0.7 + 0.2, f3 * f3 * 0.0 + 0.2, f4])
    } else {
        None
    }
}

/// `FogRenderer.setupColor` (1.20.1) : influence directionnelle de
/// `getSunriseColor` sur le brouillard. Vanilla teste d'abord
/// `options.getEffectiveRenderDistance() >= 4`, puis
/// `f12 = sin(getSunAngle()) > 0 ? -1 : 1`,
/// `f16 = max(0, look · (f12, 0, 0)) * sunrise[3]` et mélange le brouillard
/// vers `sunrise.rgb` avec ce poids. `look` est le vecteur de visée **normalisé**
/// (`Camera.getLookVector`).
pub fn sunrise_fog_weight(
    time_of_day: f32,
    look: [f32; 3],
    render_distance_chunks: i32,
) -> f32 {
    if render_distance_chunks < 4 {
        return 0.0;
    }
    let Some(sunrise) = sunrise_color(time_of_day) else {
        return 0.0;
    };
    let side = if sun_angle(time_of_day).sin() > 0.0 {
        -1.0
    } else {
        1.0
    };
    (look[0] * side).max(0.0) * sunrise[3]
}

/// Mélange la couleur de brouillard avec `getSunriseColor` (orange chaud) à
/// l'aube et au coucher, exactement comme `FogRenderer.setupColor`
/// (`setupColor` applique la teinte avant l'assombrissement pluie/orage).
pub fn apply_sunrise_fog_tint(
    fog: [f32; 3],
    time_of_day: f32,
    look: [f32; 3],
    render_distance_chunks: i32,
) -> [f32; 3] {
    let weight = sunrise_fog_weight(time_of_day, look, render_distance_chunks);
    if weight <= 0.0 {
        return fog;
    }
    let sunrise = sunrise_color(time_of_day).expect("weight non nul ⇒ couleur");
    [
        fog[0] * (1.0 - weight) + sunrise[0] * weight,
        fog[1] * (1.0 - weight) + sunrise[1] * weight,
        fog[2] * (1.0 - weight) + sunrise[2] * weight,
    ]
}

/// `FogRenderer.setupColor` (branche terrestre) : brouillard =
/// `OverworldEffects.getBrightnessDependentFogColor(couleur de biome, facteur
/// horaire)`, mélangé à la couleur du ciel selon la distance de rendu
/// (`f4 = 1 - (0.25 + 0.75·rd/32)^0.25`), teinté à l'aube/coucher selon la
/// direction de visée, puis assombri par la pluie et l'orage.
///
/// `look` = `Camera.getLookVector()` normalisé. La teinte d'aube/coucher
/// n'existe que si `render_distance_chunks >= 4` (Vanilla).
pub fn fog_color(
    time_of_day: f32,
    biome_fog: [f32; 3],
    sky: [f32; 3],
    render_distance_chunks: i32,
    rain: f32,
    thunder: f32,
    look: [f32; 3],
) -> [f32; 3] {
    let f11 = ((time_of_day * TAU).cos() * 2.0 + 0.5).clamp(0.0, 1.0);
    let bright = [
        biome_fog[0] * (f11 * 0.94 + 0.06),
        biome_fog[1] * (f11 * 0.94 + 0.06),
        biome_fog[2] * (f11 * 0.91 + 0.09),
    ];
    let rd = render_distance_chunks.max(2) as f32;
    let f4 = 1.0 - (0.25 + 0.75 * rd / 32.0).powf(0.25);
    let mut c = [
        bright[0] + (sky[0] - bright[0]) * f4,
        bright[1] + (sky[1] - bright[1]) * f4,
        bright[2] + (sky[2] - bright[2]) * f4,
    ];
    // Teinte chaude d'aube/coucher (`FogRenderer.setupColor`, 1.20.1) :
    // uniquement dans la direction du soleil (look · ±X) et si rd ≥ 4.
    c = apply_sunrise_fog_tint(c, time_of_day, look, render_distance_chunks);
    if rain > 0.0 {
        let f14 = 1.0 - rain * 0.5;
        let f17 = 1.0 - rain * 0.4;
        c = [c[0] * f14, c[1] * f14, c[2] * f17];
    }
    if thunder > 0.0 {
        let f18 = 1.0 - thunder * 0.5;
        c = [c[0] * f18, c[1] * f18, c[2] * f18];
    }
    c
}

/// `FogRenderer.DarknessFogFunction.setupFog` (1.20.1) : la distance de
/// brouillard `far` (`renderDistance·16`, ou `max(..., 32)` en terrain) est
/// ramenée vers 15 blocs par le facteur Darkness :
/// `f = Mth.lerp(factor, far, 15.0)`.
///
/// Retourne `(start, end)` pour `FOG_TERRAIN` : `start = f·0.75`, `end = f`.
/// (`FOG_SKY` a `start = 0`, à la charge de l'appelant.)
pub fn darkness_fog(far: f32, factor: f32) -> (f32, f32) {
    let factor = factor.clamp(0.0, 1.0);
    let f = far + (15.0 - far) * factor;
    (f * 0.75, f)
}

/// `FogRenderer.BlindnessFogFunction.setupFog` : `far` = distance de rendu
/// (`renderDistance × 16` en blocs), `duration` en ticks (`-1` = infini).
/// `f = isInfinite ? 5 : lerp(min(1, duration / 20), far, 5)` ;
/// `start = f × 0.25`, `end = f` (`FOG_SKY` : `0` → `f × 0.8`, traité par
/// l'appelant qui n'utilise ici que le mode terrain).
pub fn blindness_fog(far: f32, duration: i32) -> (f32, f32) {
    let f = if duration == -1 {
        5.0
    } else {
        let t = (duration as f32 / 20.0).clamp(0.0, 1.0);
        far + (5.0 - far) * t
    };
    (f * 0.25, f)
}

/// `FogRenderer.MobEffectFogFunction.getModifiedVoidDarkness` par défaut
/// (Blindness) : `1 - duration / 20` quand l'effet finit dans ≤ 19 ticks,
/// utilisé au carré pour assombrir la couleur du brouillard.
pub fn blindness_void_darkness(duration: i32) -> f32 {
    if duration != -1 && (0..=19).contains(&duration) {
        1.0 - duration as f32 / 20.0
    } else {
        0.0
    }
}

/// `FogRenderer.DarknessFogFunction.getModifiedVoidDarkness` : `1 - factor`.
/// `setupColor` élève cette valeur au carré et en multiplie la couleur du
/// brouillard (`if (f5 < 1) { f5 *= f5; fog *= f5 }`), sauf lave/poudreuse.
pub fn darkness_fog_color_scale(factor: f32) -> f32 {
    let f5 = 1.0 - factor.clamp(0.0, 1.0);
    f5 * f5
}

/// Conversion sRGB → linéaire (les couleurs de biome/ciel/brouillard sont des
/// constantes `0xRRGGBB`, alors que les shaders écrivent dans une swapchain
/// sRGB après échantillonnage linéaire des textures).
pub fn srgb_to_linear3(color: [f32; 3]) -> [f32; 3] {
    let f = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [f(color[0]), f(color[1]), f(color[2])]
}

/// Couleur d'un `u32` RGB Vanilla (`0xRRGGBB`) en flottants 0..1.
pub fn rgb24(color: u32) -> [f32; 3] {
    [
        ((color >> 16) & 0xFF) as f32 / 255.0,
        ((color >> 8) & 0xFF) as f32 / 255.0,
        (color & 0xFF) as f32 / 255.0,
    ]
}

/// `BitRandomSource.nextFloat` = `next(24) / 2^24`, dérivé de `nextInt()`
/// (bits 24..47 de la graine LCG, cf. `LegacyRandomSource.next`).
fn next_float(rng: &mut LegacyRandomSource) -> f32 {
    ((rng.next_int() as u32) >> 8) as f32 / 16_777_216.0
}

/// `MarsagliaPolarGaussian.nextGaussian` (utilisé par `LegacyRandomSource`).
struct Gaussian {
    next: f64,
    have_next: bool,
}

impl Gaussian {
    fn new() -> Self {
        Self {
            next: 0.0,
            have_next: false,
        }
    }

    fn next_gaussian(&mut self, rng: &mut LegacyRandomSource) -> f64 {
        if self.have_next {
            self.have_next = false;
            return self.next;
        }
        let (d0, d1, d2) = loop {
            let d0 = 2.0 * rng.next_double() - 1.0;
            let d1 = 2.0 * rng.next_double() - 1.0;
            let d2 = d0 * d0 + d1 * d1;
            if d2 < 1.0 && d2 != 0.0 {
                break (d0, d1, d2);
            }
        };
        let d3 = (-2.0 * d2.ln() / d2).sqrt();
        self.next = d1 * d3;
        self.have_next = true;
        d0 * d3
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Sommets et atlas céleste
// ─────────────────────────────────────────────────────────────────────────────

/// Sommet commun aux passes du ciel : position (repère local ou céleste),
/// UV dans l'atlas céleste, couleur (× couleur d'uniform).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SkyVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl SkyVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkyVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// Taille de l'atlas céleste (soleil 32×32 + lune 128×64 + texel blanc).
pub const CELESTIAL_ATLAS_SIZE: (u32, u32) = (256, 64);
/// UV du centre du texel blanc de l'atlas (étoiles et bande d'horizon).
pub const WHITE_UV: [f32; 2] = [232.5 / 256.0, 8.5 / 64.0];

/// Bornes UV du soleil dans l'atlas céleste.
fn sun_uv() -> ([f32; 2], [f32; 2]) {
    ([0.0, 0.0], [32.0 / 256.0, 32.0 / 64.0])
}

/// Bornes UV de la phase `phase` (0..7) de `moon_phases.png` dans l'atlas.
/// `renderSky` : `l = phase % 4`, `i = phase / 4 % 2` (colonnes × lignes).
fn moon_phase_uv(phase: u8) -> ([f32; 2], [f32; 2]) {
    let l = (phase % 4) as f32;
    let i = (phase / 4 % 2) as f32;
    (
        [(64.0 + l * 32.0) / 256.0, i * 32.0 / 64.0],
        [(64.0 + l * 32.0 + 32.0) / 256.0, (i * 32.0 + 32.0) / 64.0],
    )
}

/// Construit l'atlas céleste côté CPU : `sun.png` (0,0)-(32,32),
/// `moon_phases.png` (64,0)-(192,64), texel blanc opaque (224,0)-(240,16).
/// Un PNG manquant laisse une zone de repli blanche (jamais de panic).
pub fn build_celestial_atlas(assets_root: &std::path::Path) -> image::RgbaImage {
    let (w, h) = CELESTIAL_ATLAS_SIZE;
    let mut atlas = image::RgbaImage::from_pixel(w, h, image::Rgba([0, 0, 0, 0]));

    let sun_path = assets_root.join("minecraft/textures/environment/sun.png");
    match image::open(&sun_path) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let resized =
                image::imageops::resize(&rgba, 32, 32, image::imageops::FilterType::Nearest);
            image::imageops::replace(&mut atlas, &resized, 0, 0);
        }
        Err(err) => {
            crate::vlog!(
                "[CIEL] {} introuvable ou illisible ({}) : soleil de repli uni",
                sun_path.display(),
                err
            );
            for y in 0..32 {
                for x in 0..32 {
                    atlas.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
                }
            }
        }
    }

    let moon_path = assets_root.join("minecraft/textures/environment/moon_phases.png");
    match image::open(&moon_path) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let resized =
                image::imageops::resize(&rgba, 128, 64, image::imageops::FilterType::Nearest);
            image::imageops::replace(&mut atlas, &resized, 64, 0);
        }
        Err(err) => {
            crate::vlog!(
                "[CIEL] {} introuvable ou illisible ({}) : lune de repli unie",
                moon_path.display(),
                err
            );
            for y in 0..64 {
                for x in 64..192 {
                    atlas.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
                }
            }
        }
    }

    // Texel blanc (étoiles, bande d'horizon) : bloc 16×16 pour que le filtrage
    // linéaire reste blanc même en débordant d'un demi-texel.
    for y in 0..16 {
        for x in 224..240 {
            atlas.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }

    atlas
}

// ─────────────────────────────────────────────────────────────────────────────
// Géométrie (pure, testable)
// ─────────────────────────────────────────────────────────────────────────────

/// Disque de ciel Vanilla : centre + 8 points de rayon 512, émis en triangles
/// (WebGPU n'a pas de `TriangleFan`). `buildSkyDisc` : centre `(0, y, 0)` et
/// bord `(512·cos, y, 512·sin)` pour `i = -180..180` par pas de 45°.
fn build_disc(y: f32, color: [f32; 4]) -> Vec<SkyVertex> {
    let center = SkyVertex {
        position: [0.0, y, 0.0],
        uv: WHITE_UV,
        color,
    };
    let rim: Vec<SkyVertex> = (-180..=180)
        .step_by(45)
        .map(|i| {
            let a = (i as f32).to_radians();
            SkyVertex {
                position: [SKY_DISC_RADIUS * a.cos(), y, SKY_DISC_RADIUS * a.sin()],
                uv: WHITE_UV,
                color,
            }
        })
        .collect();
    let mut verts = Vec::with_capacity(24);
    for i in 0..rim.len() - 1 {
        verts.push(center);
        verts.push(rim[i]);
        verts.push(rim[i + 1]);
    }
    verts
}

/// Quad du soleil (`renderSky`) : `(±30, 100, ±30)` sur la sphère céleste.
/// Émis en **6 sommets** (deux triangles) : WebGPU ne connaît pas la topologie
/// « quads », un `draw` de 4 sommets ne dessinerait qu'un seul triangle.
fn build_sun() -> Vec<SkyVertex> {
    let s = SUN_SIZE;
    let d = CELESTIAL_DISTANCE;
    let (uv0, uv1) = sun_uv();
    let white = [1.0f32; 4];
    let uv = |u: f32, v: f32| {
        [
            uv0[0] + (uv1[0] - uv0[0]) * u,
            uv0[1] + (uv1[1] - uv0[1]) * v,
        ]
    };
    let corners = [
        SkyVertex {
            position: [-s, d, -s],
            uv: uv(0.0, 0.0),
            color: white,
        },
        SkyVertex {
            position: [s, d, -s],
            uv: uv(1.0, 0.0),
            color: white,
        },
        SkyVertex {
            position: [s, d, s],
            uv: uv(1.0, 1.0),
            color: white,
        },
        SkyVertex {
            position: [-s, d, s],
            uv: uv(0.0, 1.0),
            color: white,
        },
    ];
    quad_to_triangles(&corners)
}

/// Quad de la lune (`renderSky`, ordre et UV Vanilla) pour une phase donnée,
/// émis en **6 sommets** (deux triangles).
fn build_moon(phase: u8) -> Vec<SkyVertex> {
    let s = MOON_SIZE;
    let d = CELESTIAL_DISTANCE;
    let (uv0, uv1) = moon_phase_uv(phase);
    let white = [1.0f32; 4];
    let corners = [
        SkyVertex {
            position: [-s, -d, s],
            uv: [uv1[0], uv1[1]],
            color: white,
        },
        SkyVertex {
            position: [s, -d, s],
            uv: [uv0[0], uv1[1]],
            color: white,
        },
        SkyVertex {
            position: [s, -d, -s],
            uv: [uv0[0], uv0[1]],
            color: white,
        },
        SkyVertex {
            position: [-s, -d, -s],
            uv: [uv1[0], uv0[1]],
            color: white,
        },
    ];
    quad_to_triangles(&corners)
}

/// Développe 4 sommets de quad en 6 sommets (deux triangles) dans l'ordre
/// `(0,1,2)` puis `(0,2,3)`.
fn quad_to_triangles(corners: &[SkyVertex; 4]) -> Vec<SkyVertex> {
    vec![
        corners[0], corners[1], corners[2], corners[0], corners[2], corners[3],
    ]
}

/// Bande d'horizon Vanilla (`renderSky`) : éventail de centre `(0, 100, 0)` et
/// de bord `(sin·120, cos·120, -cos·40·α)`, couleur `c` au centre (alpha = α)
/// et alpha nul sur le bord. Émis en triangles (16 secteurs).
fn build_horizon_band(c: [f32; 4]) -> Vec<SkyVertex> {
    let center = SkyVertex {
        position: [0.0, 100.0, 0.0],
        uv: WHITE_UV,
        color: c,
    };
    let rim: Vec<SkyVertex> = (0..=16)
        .map(|j| {
            let a = j as f32 * TAU / 16.0;
            let (sin, cos) = a.sin_cos();
            SkyVertex {
                position: [sin * 120.0, cos * 120.0, -cos * 40.0 * c[3]],
                uv: WHITE_UV,
                color: [c[0], c[1], c[2], 0.0],
            }
        })
        .collect();
    let mut verts = Vec::with_capacity(48);
    for i in 0..rim.len() - 1 {
        verts.push(center);
        verts.push(rim[i]);
        verts.push(rim[i + 1]);
    }
    verts
}

/// Cube camera-relative de l'End (`renderEndSky`), texturé par
/// `environment/end_sky.png` (répété 16×16 par face, cf. UV 0..16 de Vanilla)
/// et teinté par `color(40, 40, 40, 255)`.
///
/// Les 6 quads reprennent **exactement** l'ordre/les rotations de Vanilla
/// (`Axis.XP` 90/-90/180, `Axis.ZP` 90/-90) et les UV associés, afin que le
/// sens de la texture corresponde (elle est répétée, mais l'orientation reste
/// celle du rendu d'origine).
fn build_end_sky() -> Vec<SkyVertex> {
    let d = END_SKY_DISTANCE;
    let tint = srgb_to_linear3([END_SKY_TINT; 3]);
    let color = [tint[0], tint[1], tint[2], 1.0];
    // (position, uv 0..16) pour les 4 sommets de chaque face, dans l'ordre
    // `renderEndSky` : i=0 bas, 1 -Z, 2 +Z, 3 haut, 4 +X, 5 -X.
    let faces: [[([f32; 3], [f32; 2]); 4]; 6] = [
        // i=0 : aucune rotation (face -Y).
        [
            ([-d, -d, -d], [0.0, 0.0]),
            ([-d, -d, d], [0.0, END_SKY_UV_SCALE]),
            ([d, -d, d], [END_SKY_UV_SCALE, END_SKY_UV_SCALE]),
            ([d, -d, -d], [END_SKY_UV_SCALE, 0.0]),
        ],
        // i=1 : XP.rotationDegrees(90) → face -Z.
        [
            ([-d, d, -d], [0.0, 0.0]),
            ([-d, -d, -d], [0.0, END_SKY_UV_SCALE]),
            ([d, -d, -d], [END_SKY_UV_SCALE, END_SKY_UV_SCALE]),
            ([d, d, -d], [END_SKY_UV_SCALE, 0.0]),
        ],
        // i=2 : XP.rotationDegrees(-90) → face +Z.
        [
            ([-d, -d, d], [0.0, 0.0]),
            ([-d, d, d], [0.0, END_SKY_UV_SCALE]),
            ([d, d, d], [END_SKY_UV_SCALE, END_SKY_UV_SCALE]),
            ([d, -d, d], [END_SKY_UV_SCALE, 0.0]),
        ],
        // i=3 : XP.rotationDegrees(180) → face +Y.
        [
            ([-d, d, d], [0.0, 0.0]),
            ([-d, d, -d], [0.0, END_SKY_UV_SCALE]),
            ([d, d, -d], [END_SKY_UV_SCALE, END_SKY_UV_SCALE]),
            ([d, d, d], [END_SKY_UV_SCALE, 0.0]),
        ],
        // i=4 : ZP.rotationDegrees(90) → face +X.
        [
            ([d, -d, -d], [0.0, 0.0]),
            ([d, -d, d], [0.0, END_SKY_UV_SCALE]),
            ([d, d, d], [END_SKY_UV_SCALE, END_SKY_UV_SCALE]),
            ([d, d, -d], [END_SKY_UV_SCALE, 0.0]),
        ],
        // i=5 : ZP.rotationDegrees(-90) → face -X.
        [
            ([-d, d, -d], [0.0, 0.0]),
            ([-d, d, d], [0.0, END_SKY_UV_SCALE]),
            ([-d, -d, d], [END_SKY_UV_SCALE, END_SKY_UV_SCALE]),
            ([-d, -d, -d], [END_SKY_UV_SCALE, 0.0]),
        ],
    ];
    let mut verts = Vec::with_capacity(36);
    for corners in faces {
        for &i in &[0usize, 1, 2, 0, 2, 3] {
            let (position, uv) = corners[i];
            verts.push(SkyVertex {
                position,
                uv,
                color,
            });
        }
    }
    verts
}

/// Étoiles Vanilla (`drawStars`) : 1500 itérations de `RandomSource.create(10842)`
/// (points uniformes dans le cube, rejetés si `d² ∉ (0.01, 1)`), chaque étoile
/// acceptée devenant un quad de demi-taille `0.15 + rand·0.1` à la distance 100.
///
/// Renvoie `(sommets, indices)` : 4 sommets + 6 indices par étoile.
pub fn build_stars() -> (Vec<SkyVertex>, Vec<u32>) {
    let mut rng = LegacyRandomSource::new(STAR_SEED);
    let mut verts: Vec<SkyVertex> = Vec::with_capacity(STAR_COUNT * 4);
    let mut indices: Vec<u32> = Vec::with_capacity(STAR_COUNT * 6);

    for _ in 0..STAR_COUNT {
        let d0 = next_float(&mut rng) as f64 * 2.0 - 1.0;
        let d1 = next_float(&mut rng) as f64 * 2.0 - 1.0;
        let d2 = next_float(&mut rng) as f64 * 2.0 - 1.0;
        let d3 = 0.15 + next_float(&mut rng) as f64 * 0.1;
        let d4 = d0 * d0 + d1 * d1 + d2 * d2;
        if !(d4 < 1.0 && d4 > 0.01) {
            continue;
        }
        let d4 = 1.0 / d4.sqrt();
        let (d0, d1, d2) = (d0 * d4, d1 * d4, d2 * d4);
        // Rayon et taille mis à l'échelle de `CELESTIAL_DISTANCE` (Vanilla : 100).
        let scale = CELESTIAL_DISTANCE as f64 / 100.0;
        let d3 = d3 * scale;
        let (d5, d6, d7) = (d0 * 100.0 * scale, d1 * 100.0 * scale, d2 * 100.0 * scale);
        let d8 = d0.atan2(d2);
        let (d9, d10) = d8.sin_cos();
        let d11 = (d0 * d0 + d2 * d2).sqrt().atan2(d1);
        let (d12, d13) = d11.sin_cos();
        let d14 = rng.next_double() * std::f64::consts::PI * 2.0;
        let (d15, d16) = d14.sin_cos();

        let base = verts.len() as u32;
        for j in 0..4i32 {
            let d18 = ((j & 2) - 1) as f64 * d3;
            let d19 = ((j + 1 & 2) - 1) as f64 * d3;
            let d21 = d18 * d16 - d19 * d15;
            let d22 = d19 * d16 + d18 * d15;
            let d23 = d21 * d12;
            let d24 = -d21 * d13;
            let d25 = d24 * d9 - d22 * d10;
            let d26 = d22 * d9 + d24 * d10;
            verts.push(SkyVertex {
                position: [(d5 + d25) as f32, (d6 + d23) as f32, (d7 + d26) as f32],
                uv: WHITE_UV,
                color: [1.0; 4],
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    (verts, indices)
}

// ─────────────────────────────────────────────────────────────────────────────
// Ressources GPU
// ─────────────────────────────────────────────────────────────────────────────

/// Uniforms communs aux passes du ciel (144 octets, alignés 16).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct SkyUniforms {
    mvp: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    color: [f32; 4],
    fog_color: [f32; 4],
    fog_end: f32,
    rotation: f32,
    band_rotation: f32,
    mode: u32,
    fog_enabled: u32,
    scale: f32,
    _pad: [u32; 2],
}

/// Mode de transformation du vertex shader.
const MODE_DISC: u32 = 0;
const MODE_CELESTIAL: u32 = 1;
const MODE_BAND: u32 = 2;
const MODE_END: u32 = 3;

/// Rendu du ciel : disques clair/sombre, bande d'horizon, soleil, lune, étoiles.
pub struct SkyRenderer {
    disc_pipeline: wgpu::RenderPipeline,
    celestial_pipeline: wgpu::RenderPipeline,
    band_pipeline: wgpu::RenderPipeline,
    disc_ubo: wgpu::Buffer,
    celestial_ubo: wgpu::Buffer,
    star_ubo: wgpu::Buffer,
    band_ubo: wgpu::Buffer,
    disc_bind_group: wgpu::BindGroup,
    celestial_bind_group: wgpu::BindGroup,
    star_bind_group: wgpu::BindGroup,
    band_bind_group: wgpu::BindGroup,
    /// Ciel de l'End (`end_sky.png`, cube camera-relative).
    end_sky_bind_group: wgpu::BindGroup,
    end_sky_ubo: wgpu::Buffer,
    end_sky_vertices: wgpu::Buffer,
    end_sky_vertex_count: u32,
    atlas_view: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,
    /// Disque clair (0..24), disque sombre (24..48), soleil (48..54), lune (54..60).
    static_vertices: wgpu::Buffer,
    band_vertices: wgpu::Buffer,
    star_vertex_buffer: wgpu::Buffer,
    star_index_buffer: wgpu::Buffer,
    star_index_count: u32,

    // ── État ──
    /// Temps Vanilla (`DimensionType.timeOfDay`) : 0 = midi, 0.5 = minuit.
    time_of_day: f32,
    /// Fraction de journée reçue de `set_time_of_day` (0 = lever).
    day_fraction: f32,
    weather: u8,
    moon_phase: u8,
    render_distance: i32,
    dimension: Dimension,
    world_seed: Option<i64>,
    biome_sky: [f32; 3],
    biome_fog: [f32; 3],
    biome_pos: Option<(i32, i32, i32)>,
    rain_level: f32,
    thunder_level: f32,
    /// `ClientLevel.skyFlashTime` (0 = aucun éclair) ; force la couleur du ciel
    /// vers `(0.8, 0.8, 1.0)` et la lightmap ciel à 1.0.
    sky_flash_time: i32,
    /// Direction de visée normalisée (`Camera.getLookVector`), extraite du MVP
    /// à chaque frame ; sert à la teinte d'aube/coucher du brouillard.
    camera_look: [f32; 3],

    // ── Valeurs dérivées (recalculées à chaque changement d'état) ──
    sky_color: [f32; 3],
    cloud_color: [f32; 3],
    fog_color: [f32; 3],
    star_brightness: f32,
    celestial_rotation: f32,
    band_rotation: f32,

    // ── Suivi des uploads ──
    uploaded_static: Option<([f32; 3], u8)>,
    uploaded_band: Option<Option<[f32; 4]>>,
    band_count: u32,
    camera_y: f32,
}

impl SkyRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets_root: &std::path::Path,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Sky Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
        });

        // Atlas céleste (soleil + lune + texel blanc) : 256×64.
        let atlas_image = build_celestial_atlas(assets_root);
        let (atlas_w, atlas_h) = CELESTIAL_ATLAS_SIZE;
        let atlas_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Celestial Atlas (sun/moon)"),
            size: wgpu::Extent3d {
                width: atlas_w,
                height: atlas_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &atlas_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            atlas_image.as_raw(),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * atlas_w),
                rows_per_image: Some(atlas_h),
            },
            wgpu::Extent3d {
                width: atlas_w,
                height: atlas_h,
                depth_or_array_layers: 1,
            },
        );
        let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor::default());
        // « nearest » comme les textures Vanilla (pas de mipmaps, pas de flou) :
        // les UV restent dans chaque zone de l'atlas.
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Celestial Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sky Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<SkyUniforms>() as u64
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sky Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let make_ubo = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<SkyUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let make_bind_group = |label: &str, ubo: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&atlas_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&atlas_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: ubo.as_entire_binding(),
                    },
                ],
            })
        };

        let disc_ubo = make_ubo("Sky Disc UBO");
        let celestial_ubo = make_ubo("Sky Celestial UBO");
        let star_ubo = make_ubo("Sky Star UBO");
        let band_ubo = make_ubo("Sky Horizon Band UBO");
        let disc_bind_group = make_bind_group("Sky Disc Bind Group", &disc_ubo);
        let celestial_bind_group = make_bind_group("Sky Celestial Bind Group", &celestial_ubo);
        let star_bind_group = make_bind_group("Sky Star Bind Group", &star_ubo);
        let band_bind_group = make_bind_group("Sky Band Bind Group", &band_ubo);

        // Ciel de l'End : texture `environment/end_sky.png` (128×128) et cube
        // camera-relative, bind group dédié (même layout / UBO).
        let end_path = assets_root.join("minecraft/textures/environment/end_sky.png");
        let end_image = match image::open(&end_path) {
            Ok(img) => img.to_rgba8(),
            Err(err) => {
                crate::vlog!(
                    "[CIEL] {} introuvable ou illisible ({}) : ciel de l'End de repli",
                    end_path.display(),
                    err
                );
                image::RgbaImage::from_pixel(1, 1, image::Rgba([16, 10, 16, 255]))
            }
        };
        let (end_w, end_h) = end_image.dimensions();
        let end_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("End Sky Texture"),
            size: wgpu::Extent3d {
                width: end_w,
                height: end_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &end_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            end_image.as_raw(),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * end_w),
                rows_per_image: Some(end_h),
            },
            wgpu::Extent3d {
                width: end_w,
                height: end_h,
                depth_or_array_layers: 1,
            },
        );
        let end_view = end_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let end_sky_ubo = make_ubo("End Sky UBO");
        // `renderEndSky` laisse le wrap GL_REPEAT par défaut : la texture est
        // répétée 16×16 par face (UV 0..16). Sampler dédié, nearest comme les
        // textures d'environnement Vanilla.
        let end_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("End Sky Sampler (repeat)"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let end_sky_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("End Sky Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&end_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&end_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: end_sky_ubo.as_entire_binding(),
                },
            ],
        });
        let end_sky_cpu = build_end_sky();
        let end_sky_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("End Sky Vertex Buffer"),
            contents: bytemuck::cast_slice(&end_sky_cpu),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let end_sky_vertex_count = end_sky_cpu.len() as u32;

        // Pipeline du disque : opaque, pas d'écriture de profondeur (le terrain
        // est dessiné après et recouvre le ciel).
        let disc_pipeline = Self::create_pipeline(
            device,
            &pipeline_layout,
            format,
            &shader,
            "Sky Disc Pipeline",
            wgpu::BlendState::REPLACE,
            wgpu::PrimitiveTopology::TriangleList,
        );
        // Soleil/lune/étoiles : `blendFuncSeparate(SRC_ALPHA, ONE, ONE, ZERO)`.
        let celestial_pipeline = Self::create_pipeline(
            device,
            &pipeline_layout,
            format,
            &shader,
            "Sky Celestial Pipeline",
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
            },
            wgpu::PrimitiveTopology::TriangleList,
        );
        // Bande d'horizon : alpha blending standard.
        let band_pipeline = Self::create_pipeline(
            device,
            &pipeline_layout,
            format,
            &shader,
            "Sky Horizon Band Pipeline",
            wgpu::BlendState::ALPHA_BLENDING,
            wgpu::PrimitiveTopology::TriangleList,
        );

        let mut static_vertices_cpu = Vec::with_capacity(60);
        static_vertices_cpu.extend(build_disc(SKY_DISC_HEIGHT, [1.0; 4]));
        static_vertices_cpu.extend(build_disc(DARK_DISC_HEIGHT, [0.0, 0.0, 0.0, 1.0]));
        static_vertices_cpu.extend(build_sun());
        static_vertices_cpu.extend(build_moon(0));
        let static_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sky Static Vertex Buffer"),
            contents: bytemuck::cast_slice(&static_vertices_cpu),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        let band_cpu = build_horizon_band([0.0, 0.0, 0.0, 0.0]);
        let band_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sky Horizon Band Vertex Buffer"),
            contents: bytemuck::cast_slice(&band_cpu),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        let (star_verts, star_indices) = build_stars();
        let star_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sky Star Vertex Buffer"),
            contents: bytemuck::cast_slice(&star_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let star_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sky Star Index Buffer"),
            contents: bytemuck::cast_slice(&star_indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let mut sky = Self {
            disc_pipeline,
            celestial_pipeline,
            band_pipeline,
            disc_ubo,
            celestial_ubo,
            star_ubo,
            band_ubo,
            disc_bind_group,
            celestial_bind_group,
            star_bind_group,
            band_bind_group,
            end_sky_bind_group,
            end_sky_ubo,
            end_sky_vertices,
            end_sky_vertex_count,
            atlas_view,
            atlas_sampler,
            static_vertices,
            band_vertices,
            star_vertex_buffer,
            star_index_buffer,
            star_index_count: star_indices.len() as u32,
            time_of_day: vanilla_time_of_day(0.25),
            day_fraction: 0.25,
            weather: 0,
            moon_phase: 0,
            render_distance: 12,
            dimension: Dimension::Overworld,
            world_seed: None,
            biome_sky: PLAINS_SKY_COLOR,
            biome_fog: PLAINS_FOG_COLOR,
            biome_pos: None,
            rain_level: 0.0,
            thunder_level: 0.0,
            sky_flash_time: 0,
            camera_look: [0.0, 0.0, -1.0],
            sky_color: [0.0; 3],
            cloud_color: [1.0; 3],
            fog_color: [0.0; 3],
            star_brightness: 0.0,
            celestial_rotation: 0.0,
            band_rotation: HALF_PI,
            uploaded_static: None,
            uploaded_band: None,
            band_count: 17,
            camera_y: 0.0,
        };
        sky.refresh_colors();
        sky
    }

    fn create_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        shader: &wgpu::ShaderModule,
        label: &str,
        blend: wgpu::BlendState,
        topology: wgpu::PrimitiveTopology,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: "vs_main",
                buffers: &[SkyVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                // Les quads célestes sont vus des deux côtés (soleil/lune) et la
                // bande d'horizon est un éventail : aucun culling.
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `RenderSystem.depthMask(false)` : le ciel ne masque rien.
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        })
    }

    // ── API ──

    /// Définit l'heure : `t = dayTime / 24000` (0 = lever, 0.25 = midi,
    /// 0.5 = coucher, 0.75 = minuit), convertie par `DimensionType.timeOfDay`.
    pub fn set_time_of_day(&mut self, t: f32) {
        let t = t.rem_euclid(1.0);
        self.day_fraction = t;
        self.time_of_day = vanilla_time_of_day(t);
        self.refresh_colors();
    }

    /// Définit la météo : 0 = clair, 1 = pluie, 2 = orage (variante
    /// immédiate, utilisée par le mode démo ; l'app passe par
    /// [`Self::set_weather_mode`] + [`Self::set_weather_levels`]).
    pub fn set_weather(&mut self, weather: u8) {
        self.set_weather_mode(weather);
        self.rain_level = if self.weather >= 1 { 1.0 } else { 0.0 };
        self.thunder_level = if self.weather == 2 { 1.0 } else { 0.0 };
        self.refresh_colors();
    }

    /// Change l'état météo (0/1/2) sans toucher aux niveaux interpolés
    /// (`rainLevel`/`thunderLevel` sont pilotés par `WeatherLevels`).
    pub fn set_weather_mode(&mut self, weather: u8) {
        self.weather = weather.min(2);
    }

    /// `Level.getRainLevel(partialTick)` / `getThunderLevel(partialTick)` :
    /// niveaux déjà interpolés par l'app (`WeatherLevels`).
    pub fn set_weather_levels(&mut self, rain_level: f32, thunder_level: f32) {
        self.rain_level = rain_level.clamp(0.0, 1.0);
        self.thunder_level = thunder_level.clamp(0.0, 1.0);
        self.refresh_colors();
    }

    /// `ClientLevel.setSkyFlashTime` : flash d'éclair restant (ticks, 0..2).
    pub fn set_sky_flash_time(&mut self, time: i32) {
        let time = time.max(0);
        if self.sky_flash_time != time {
            self.sky_flash_time = time;
            self.refresh_colors();
        }
    }

    /// `ClientLevel.getSkyFlashTime` courant.
    pub fn sky_flash_time(&self) -> i32 {
        self.sky_flash_time
    }

    /// Phase de lune 0..7 (`moon_phases.png`, 0 = pleine lune).
    pub fn set_moon_phase(&mut self, phase: u8) {
        self.moon_phase = phase % 8;
    }

    /// Graine du monde : sert à échantillonner le biome (couleurs de ciel et de
    /// brouillard) via `worldgen_biome_at_fiddled`.
    pub fn set_world_seed(&mut self, seed: i64) {
        self.world_seed = Some(seed);
        self.biome_pos = None;
    }

    /// Distance de rendu en chunks : fin du brouillard du ciel
    /// (`FogRenderer.FogMode.FOG_SKY` : 0 → `renderDistance · 16` blocs).
    pub fn set_render_distance(&mut self, chunks: i32) {
        self.render_distance = chunks.clamp(2, 32);
        self.refresh_colors();
    }

    /// Dimension : ciel, soleil/lune/étoiles, nuages et couleur de brouillard.
    pub fn set_dimension(&mut self, dimension: Dimension) {
        self.dimension = dimension;
        self.biome_pos = None;
        self.uploaded_static = None;
        self.uploaded_band = None;
        self.refresh_colors();
    }

    /// Dimension courante.
    pub fn dimension(&self) -> Dimension {
        self.dimension
    }

    /// Heure Vanilla interne (`DimensionType.timeOfDay`).
    pub fn time_of_day(&self) -> f32 {
        self.time_of_day
    }

    /// Fraction de journée reçue par `set_time_of_day`.
    pub fn day_fraction(&self) -> f32 {
        self.day_fraction
    }

    /// Couleur du ciel (`getSkyColor`, pluie/orage inclus).
    pub fn sky_color(&self) -> [f32; 3] {
        self.sky_color
    }

    /// Couleur des nuages (`getCloudColor`, pluie/orage inclus).
    pub fn cloud_color(&self) -> [f32; 3] {
        self.cloud_color
    }

    /// Couleur du brouillard (`FogRenderer.setupColor`).
    pub fn fog_color(&self) -> [f32; 3] {
        self.fog_color
    }

    /// Niveau de pluie (0..1) et d'orage (0..1).
    pub fn levels(&self) -> (f32, f32) {
        (self.rain_level, self.thunder_level)
    }

    /// Météo : 0 = clair, 1 = pluie, 2 = orage.
    pub fn weather(&self) -> u8 {
        self.weather
    }

    /// Multiplicateur de densité de brouillard (moteur : le brouillard des
    /// chunks est exponentiel ; Vanilla ne fait qu'assombrir sa couleur, on
    /// ajoute en plus une densification douce sous la pluie/orage).
    pub fn fog_density_multiplier(&self) -> f32 {
        1.0 + 0.6 * self.rain_level + 0.4 * self.thunder_level
    }

    /// Biome de la caméra : `ClientLevel.getSkyColor` échantillonne les biomes
    /// autour du joueur ; on prend le biome « zoomé » au point caméra
    /// (`worldgen_biome_at_fiddled`), recalculé seulement quand la caméra a
    /// bougé de 4 blocs (coût : bruit multi-noise).
    pub fn update_biome(&mut self, camera: [f32; 3]) {
        if self.dimension != Dimension::Overworld {
            return;
        }
        let Some(seed) = self.world_seed else {
            return;
        };
        let pos = (camera[0] as i32, camera[1] as i32, camera[2] as i32);
        if let Some(prev) = self.biome_pos {
            let moved = (pos.0 - prev.0).abs() >= 4
                || (pos.1 - prev.1).abs() >= 4
                || (pos.2 - prev.2).abs() >= 4;
            if !moved {
                return;
            }
        }
        self.biome_pos = Some(pos);
        // `ClientLevel.getSkyColor` : `gaussianSampleVec3((pos − 2) × 0.25)`
        // sur `biomeManager.getNoiseBiomeAtQuart` (couleur de ciel du biome).
        let base = [
            (camera[0] as f64 - 2.0) * 0.25,
            (camera[1] as f64 - 2.0) * 0.25,
            (camera[2] as f64 - 2.0) * 0.25,
        ];
        let (sky, fog) = crate::world::gen::with_world_gen(seed, |g| {
            // `ClientLevel.getSkyColor` et `FogRenderer.setupColor` utilisent le
            // **même** noyau gaussien sur `getNoiseBiomeAtQuart` ; la teinte de
            // luminosité du brouillard est appliquée après (linéaire). Un seul
            // échantillonnage par point sert les deux couleurs (216 évaluations
            // de biome au lieu de 432).
            gaussian_sample3_pair(base, &|qx, qy, qz| {
                let id = g.biome_at_quart(qx, qy, qz);
                match crate::world::gen::biome::biome(id) {
                    Some(b) => (
                        rgb24(b.effects.sky_color),
                        rgb24(b.effects.fog_color),
                    ),
                    None => (PLAINS_SKY_COLOR, PLAINS_FOG_COLOR),
                }
            })
        })
        .unwrap_or((PLAINS_SKY_COLOR, PLAINS_FOG_COLOR));
        if sky != self.biome_sky || fog != self.biome_fog {
            self.biome_sky = sky;
            self.biome_fog = fog;
            self.refresh_colors();
        }
    }

    /// Recalcule toutes les couleurs dérivées de l'heure, de la météo et de la
    /// dimension (`ClientLevel` + `DimensionSpecialEffects`).
    fn refresh_colors(&mut self) {
        let t = self.time_of_day;
        match self.dimension {
            Dimension::Overworld => {
                self.sky_color = sky_color(
                    t,
                    self.biome_sky,
                    self.rain_level,
                    self.thunder_level,
                    self.sky_flash_time as f32,
                );
                self.cloud_color = cloud_color(t, self.rain_level, self.thunder_level);
                self.refresh_fog();
                self.star_brightness = star_brightness(t) * (1.0 - self.rain_level);
                self.celestial_rotation = sun_angle(t);
                // `renderSky` : `f3 = sin(getSunAngle()) < 0 ? 180° : 0°` puis `+ 90°`.
                self.band_rotation = if self.celestial_rotation.sin() < 0.0 {
                    std::f32::consts::PI
                } else {
                    0.0
                } + HALF_PI;
            }
            Dimension::Nether => {
                // `NetherEffects` : pas de ciel, brouillard constant, pas de
                // soleil/lune/étoiles. La couleur de clear = brouillard.
                self.sky_color = NETHER_FOG_COLOR;
                self.fog_color = NETHER_FOG_COLOR;
                self.cloud_color = [0.0; 3];
                self.star_brightness = 0.0;
                self.celestial_rotation = 0.0;
                self.band_rotation = HALF_PI;
            }
            Dimension::End => {
                // `EndEffects` : ciel `end_sky.png`, brouillard 0xA080A0 × 0.15,
                // ni soleil/lune/étoiles, nuages désactivés.
                self.sky_color = END_FOG_COLOR;
                self.fog_color = END_FOG_COLOR;
                self.cloud_color = [0.0; 3];
                self.star_brightness = 0.0;
                self.celestial_rotation = 0.0;
                self.band_rotation = HALF_PI;
            }
        }
    }

    /// `FogRenderer.setupColor` (Overworld uniquement) : la teinte
    /// d'aube/coucher dépend de la direction de visée, recalculée à chaque
    /// frame dans [`Self::prepare`].
    fn refresh_fog(&mut self) {
        if self.dimension == Dimension::Overworld {
            self.fog_color = fog_color(
                self.time_of_day,
                self.biome_fog,
                self.sky_color,
                self.render_distance,
                self.rain_level,
                self.thunder_level,
                self.camera_look,
            );
        }
    }

    /// Prépare le ciel pour la frame : (re)génère la géométrie qui a changé et
    /// met à jour les uniforms. `mvp` = matrice caméra complète, `camera` =
    /// position des yeux.
    pub fn prepare(&mut self, queue: &wgpu::Queue, mvp: &[[f32; 4]; 4], camera: [f32; 3]) {
        self.camera_y = camera[1];
        // `Camera.getLookVector` extrait du MVP (cf. `camera_look_from_mvp`) :
        // le brouillard d'aube/coucher est directionnel chez Vanilla.
        let look = camera_look_from_mvp(mvp);
        if look != self.camera_look {
            self.camera_look = look;
            self.refresh_fog();
        }

        // Disques + soleil + lune : la couleur du disque est bakée dans les
        // sommets (reconstruits quand elle change) et les UV de la lune quand
        // la phase change.
        let key = (self.sky_color, self.moon_phase);
        if self.uploaded_static != Some(key) {
            self.uploaded_static = Some(key);
            let mut verts = Vec::with_capacity(60);
            let sky_linear = srgb_to_linear3(self.sky_color);
            verts.extend(build_disc(
                SKY_DISC_HEIGHT,
                [sky_linear[0], sky_linear[1], sky_linear[2], 1.0],
            ));
            verts.extend(build_disc(DARK_DISC_HEIGHT, [0.0, 0.0, 0.0, 1.0]));
            verts.extend(build_sun());
            verts.extend(build_moon(self.moon_phase));
            queue.write_buffer(&self.static_vertices, 0, bytemuck::cast_slice(&verts));
        }

        // Bande d'horizon (n'existe que dans la fenêtre lever/coucher).
        let sunrise = sunrise_color(self.time_of_day);
        if self.uploaded_band != Some(sunrise) {
            self.uploaded_band = Some(sunrise);
            match sunrise {
                Some(c) => {
                    let lin = srgb_to_linear3([c[0], c[1], c[2]]);
                    let verts = build_horizon_band([lin[0], lin[1], lin[2], c[3]]);
                    queue.write_buffer(&self.band_vertices, 0, bytemuck::cast_slice(&verts));
                    self.band_count = verts.len() as u32;
                }
                None => self.band_count = 0,
            }
        }

        let fog_end = self.render_distance as f32 * 16.0;
        let fog_linear = srgb_to_linear3(self.fog_color);
        let base = SkyUniforms {
            mvp: *mvp,
            camera_pos: [camera[0], camera[1], camera[2], 0.0],
            color: [1.0; 4],
            fog_color: [fog_linear[0], fog_linear[1], fog_linear[2], 1.0],
            fog_end,
            rotation: self.celestial_rotation,
            band_rotation: self.band_rotation,
            mode: if self.dimension == Dimension::End {
                MODE_END
            } else {
                MODE_DISC
            },
            fog_enabled: if self.dimension == Dimension::Overworld {
                1
            } else {
                0
            },
            scale: 1.0,
            _pad: [0; 2],
        };

        queue.write_buffer(&self.disc_ubo, 0, bytemuck::bytes_of(&base));

        // Le cube de l'End reste dans le plan lointain (`renderDistance·64`) :
        // à faible distance de rendu, il est réduit sans jamais écrire la
        // profondeur (le terrain est dessiné après et le recouvre).
        let far = self.render_distance as f32 * 64.0;
        let end_scale = (far * 0.8 / END_SKY_DISTANCE).clamp(0.05, 1.0);
        let end = SkyUniforms {
            mode: MODE_END,
            color: [1.0; 4],
            fog_enabled: 0,
            scale: end_scale,
            ..base
        };
        queue.write_buffer(&self.end_sky_ubo, 0, bytemuck::bytes_of(&end));

        let celestial = SkyUniforms {
            mode: MODE_CELESTIAL,
            // `setShaderColor(1, 1, 1, 1 - rain)` : valeur d'affichage, décodée
            // pour la swapchain sRGB (textures soleil/lune opaques).
            color: [1.0, 1.0, 1.0, srgb_to_linear3([1.0 - self.rain_level; 3])[0]],
            // `position_tex.fsh` (soleil/lune) n'applique pas de brouillard.
            fog_enabled: 0,
            ..base
        };
        queue.write_buffer(&self.celestial_ubo, 0, bytemuck::bytes_of(&celestial));

        // Étoiles : `setupNoFog()` (pas de brouillard) et couleur (b,b,b,b).
        // `b` est une valeur d'affichage Vanilla : la swapchain du moteur est
        // sRGB, on la décode pour que l'ajout additif `b·b` retombe sur `b²`
        // à l'écran (cf. `srgb_to_linear3`).
        let b = self.star_brightness;
        let bl = srgb_to_linear3([b; 3])[0];
        let stars = SkyUniforms {
            mode: MODE_CELESTIAL,
            color: [bl, bl, bl, bl],
            fog_enabled: 0,
            ..base
        };
        queue.write_buffer(&self.star_ubo, 0, bytemuck::bytes_of(&stars));

        let band = SkyUniforms {
            mode: MODE_BAND,
            color: [1.0; 4],
            // `position_color.fsh` (bande d'horizon) n'applique pas de brouillard.
            fog_enabled: 0,
            ..base
        };
        queue.write_buffer(&self.band_ubo, 0, bytemuck::bytes_of(&band));
    }

    /// Dessine le ciel dans la passe opaque (avant les chunks), dans l'ordre
    /// Vanilla : disque → bande d'horizon → soleil/lune → étoiles → disque
    /// sombre (si les yeux sont sous l'horizon, `getHorizonHeight` = 63).
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        match self.dimension {
            Dimension::Nether => {
                // `NetherEffects` : aucun ciel (la couleur de clear = brouillard).
                return;
            }
            Dimension::End => {
                // `LevelRenderer.renderEndSky` : cube de `end_sky.png`.
                pass.set_pipeline(&self.disc_pipeline);
                pass.set_bind_group(0, &self.end_sky_bind_group, &[]);
                pass.set_vertex_buffer(0, self.end_sky_vertices.slice(..));
                pass.draw(0..self.end_sky_vertex_count, 0..1);
                return;
            }
            Dimension::Overworld => {}
        }

        pass.set_pipeline(&self.disc_pipeline);
        pass.set_bind_group(0, &self.disc_bind_group, &[]);
        pass.set_vertex_buffer(0, self.static_vertices.slice(..));
        pass.draw(0..24, 0..1);

        if self.band_count > 0 {
            pass.set_pipeline(&self.band_pipeline);
            pass.set_bind_group(0, &self.band_bind_group, &[]);
            pass.set_vertex_buffer(0, self.band_vertices.slice(..));
            pass.draw(0..self.band_count, 0..1);
        }

        pass.set_pipeline(&self.celestial_pipeline);
        pass.set_bind_group(0, &self.celestial_bind_group, &[]);
        pass.set_vertex_buffer(0, self.static_vertices.slice(..));
        // Soleil et lune : deux tirages de 6 sommets (deux triangles chacun).
        pass.draw(48..54, 0..1);
        pass.draw(54..60, 0..1);

        if self.star_index_count > 0 && self.star_brightness > 0.0 {
            pass.set_bind_group(0, &self.star_bind_group, &[]);
            pass.set_vertex_buffer(0, self.star_vertex_buffer.slice(..));
            pass.set_index_buffer(self.star_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.star_index_count, 0, 0..1);
        }

        if self.camera_y < HORIZON_HEIGHT {
            pass.set_pipeline(&self.disc_pipeline);
            pass.set_bind_group(0, &self.disc_bind_group, &[]);
            pass.set_vertex_buffer(0, self.static_vertices.slice(..));
            pass.draw(24..48, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `DimensionType.timeOfDay` : 0 = midi (dayTime 6000), 0.5 = minuit,
    /// lever (dayTime 0) ≈ 0.7845, coucher (dayTime 12000) ≈ 0.2155.
    #[test]
    fn echantillonnage_gaussien_du_ciel() {
        // Constante → même couleur.
        let c = gaussian_sample3([0.3, 0.7, 1.2], &|_, _, _| [0.2, 0.4, 0.6]);
        assert!((c[0] - 0.2).abs() < 1e-5);
        assert!((c[1] - 0.4).abs() < 1e-5);
        assert!((c[2] - 0.6).abs() < 1e-5);
        // Linéaire en x : la moyenne pondérée reste dans l'intervalle des
        // échantillons et suit le centre (noyau symétrique).
        let l = gaussian_sample3([10.0, 0.0, 0.0], &|x, _, _| [x as f32, 0.0, 0.0]);
        assert!(l[0] > 6.0 && l[0] < 14.0, "moyenne locale {l:?}");
    }

    /// La variante à deux sorties est strictement identique à deux appels de
    /// `gaussian_sample3` (même noyau, même ordre d'accumulation).
    #[test]
    fn echantillonnage_gaussien_du_ciel_pair_equivaut_a_deux_appels() {
        let fetch_a = |x: i32, y: i32, z: i32| {
            [
                (x as f32) * 0.13 + 0.2,
                (y as f32) * -0.07 + 1.1,
                (z as f32) * 0.05 - 0.3,
            ]
        };
        let fetch_b = |x: i32, y: i32, z: i32| {
            [
                ((x + z) as f32) * 0.011 + 0.7,
                (y as f32 * 0.3).sin(),
                (x as f32 * 0.2).cos(),
            ]
        };
        for pos in [
            [0.3, 0.7, 1.2],
            [-4.6, 12.25, 33.9],
            [100.0, -64.5, 7.75],
        ] {
            let a = gaussian_sample3(pos, &fetch_a);
            let b = gaussian_sample3(pos, &fetch_b);
            let (pa, pb) = gaussian_sample3_pair(pos, &|x, y, z| {
                (fetch_a(x, y, z), fetch_b(x, y, z))
            });
            assert_eq!(a, pa, "ciel identique pour {pos:?}");
            assert_eq!(b, pb, "brouillard identique pour {pos:?}");
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : `update_biome` (216 évaluations
    /// de biome) — deux `gaussian_sample3` (ancien) contre
    /// `gaussian_sample3_pair` (nouveau), 200 positions caméra.
    /// `cargo test --bin minecraft_rs --profile test bench_update_biome_gaussien -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_update_biome_gaussien() {
        use std::time::Instant;
        assert!(crate::minecraft_data::init());
        let seed = 42i64;
        let base_positions: Vec<[f64; 3]> = (0..200)
            .map(|i| {
                let f = i as f64;
                [
                    (f * 37.0 - 2.0) * 0.25,
                    (f * 1.7 % 40.0 - 2.0) * 0.25,
                    (f * 19.0 % 300.0 - 2.0) * 0.25,
                ]
            })
            .collect();
        let round = |pair: bool| {
            crate::world::gen::with_world_gen(seed, |g| {
                let mut acc = 0.0f32;
                for &base in &base_positions {
                    if pair {
                        let (sky, fog) = gaussian_sample3_pair(base, &|qx, qy, qz| {
                            let id = g.biome_at_quart(qx, qy, qz);
                            match crate::world::gen::biome::biome(id) {
                                Some(b) => (
                                    rgb24(b.effects.sky_color),
                                    rgb24(b.effects.fog_color),
                                ),
                                None => (PLAINS_SKY_COLOR, PLAINS_FOG_COLOR),
                            }
                        });
                        acc += sky[0] + fog[1];
                    } else {
                        let sky = gaussian_sample3(base, &|qx, qy, qz| {
                            let id = g.biome_at_quart(qx, qy, qz);
                            match crate::world::gen::biome::biome(id) {
                                Some(b) => rgb24(b.effects.sky_color),
                                None => PLAINS_SKY_COLOR,
                            }
                        });
                        let fog = gaussian_sample3(base, &|qx, qy, qz| {
                            let id = g.biome_at_quart(qx, qy, qz);
                            match crate::world::gen::biome::biome(id) {
                                Some(b) => rgb24(b.effects.fog_color),
                                None => PLAINS_FOG_COLOR,
                            }
                        });
                        acc += sky[0] + fog[1];
                    }
                }
                std::hint::black_box(acc);
            })
            .expect("worldgen");
        };
        let mut best_old = f64::INFINITY;
        let mut best_new = f64::INFINITY;
        for _ in 0..3 {
            let t = Instant::now();
            round(false);
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            round(true);
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "bench_update_biome_gaussien (200 positions) : deux passes {best_old:.2} ms → passe unique {best_new:.2} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
    }

    #[test]
    fn conversion_heure_vanilla() {
        assert!((vanilla_time_of_day(0.25) - 0.0).abs() < 1e-6, "midi");
        assert!((vanilla_time_of_day(0.75) - 0.5).abs() < 1e-6, "minuit");
        assert!((vanilla_time_of_day(0.0) - 0.7845).abs() < 1e-3, "lever");
        assert!((vanilla_time_of_day(0.5) - 0.2155).abs() < 1e-3, "coucher");
    }

    /// Ciel de l'End : cube de 6 faces (36 sommets) texturé par end_sky.png,
    /// camera-relative (arêtes à ±100), UV 0..16 (16 répétitions par face) et
    /// teinte `color(40,40,40)` de `renderEndSky`.
    #[test]
    fn geometrie_du_ciel_de_l_end() {
        let verts = build_end_sky();
        assert_eq!(verts.len(), 36, "6 faces × 2 triangles");
        for v in &verts {
            assert!(v
                .position
                .iter()
                .all(|c| c.abs() <= END_SKY_DISTANCE + 1e-6));
            assert!(v.uv.iter().all(|&c| (0.0..=END_SKY_UV_SCALE).contains(&c)));
        }
        // UV 0..16 : `renderEndSky` répète la texture 16 fois par face.
        assert!(verts.iter().any(|v| v.uv[0] == 0.0));
        assert!(verts.iter().any(|v| v.uv[0] == END_SKY_UV_SCALE));
        assert!(verts.iter().any(|v| v.uv[1] == END_SKY_UV_SCALE));
        // Teinte 40/255 décodée en linéaire (swapchain sRGB).
        let expected = srgb_to_linear3([END_SKY_TINT; 3]);
        for v in &verts {
            assert_eq!(v.color, [expected[0], expected[1], expected[2], 1.0]);
        }
        // Les 6 faces couvrent bien les deux côtés de chaque axe.
        for axis in 0..3 {
            assert!(verts.iter().any(|v| v.position[axis] > 0.0));
            assert!(verts.iter().any(|v| v.position[axis] < 0.0));
        }
    }

    /// Couleur du ciel aux 4 moments de la journée (biome plains) : bleu clair à
    /// midi, orangé/sombre au coucher, noir à minuit, symétrique à l'aube.
    #[test]
    fn couleurs_ciel_aux_quatre_moments() {
        let midi = sky_color(vanilla_time_of_day(0.25), PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);
        let coucher = sky_color(vanilla_time_of_day(0.5), PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);
        let minuit = sky_color(vanilla_time_of_day(0.75), PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);
        let aube = sky_color(vanilla_time_of_day(0.0), PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);

        // Midi : couleur pleine du biome (120, 167, 255).
        assert!((midi[0] - 0.4706).abs() < 0.01, "midi r = {:?}", midi);
        assert!((midi[1] - 0.6549).abs() < 0.01, "midi g = {:?}", midi);
        assert!(midi[2] > 0.99, "midi b = {:?}", midi);
        assert!(midi[2] > midi[1] && midi[1] > midi[0], "ciel bleu à midi");

        // Coucher : bleu atténué (cos = 0.215 → facteur 0.930) mais pas noir.
        assert!(
            coucher[0] > 0.40 && coucher[0] < 0.48,
            "coucher r = {:?}",
            coucher
        );
        assert!(
            coucher[2] > 0.89 && coucher[2] < 0.97,
            "coucher b = {:?}",
            coucher
        );
        assert!(coucher[2] > coucher[0], "coucher encore bleuté");

        // Minuit : ciel noir.
        assert!(minuit.iter().all(|&v| v <= 0.01), "minuit = {:?}", minuit);

        // Aube : même facteur horaire que le coucher (formule symétrique).
        for i in 0..3 {
            assert!((aube[i] - coucher[i]).abs() < 1e-5, "aube == coucher");
        }
    }

    /// Pluie et orage assombrissent le ciel (facteurs Vanilla 5/16 et 0.75).
    #[test]
    fn pluie_et_orage_assombrissent_le_ciel() {
        let t = vanilla_time_of_day(0.25);
        let clair = sky_color(t, PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);
        let pluie = sky_color(t, PLAINS_SKY_COLOR, 1.0, 0.0, 0.0);
        let orage = sky_color(t, PLAINS_SKY_COLOR, 1.0, 1.0, 0.0);
        for i in 0..3 {
            assert!(pluie[i] < clair[i], "pluie sombre (canal {})", i);
            assert!(orage[i] < pluie[i], "orage plus sombre (canal {})", i);
        }
        // La pluie désature vers le gris : l'écart bleu/rouge diminue.
        assert!((pluie[2] - pluie[0]) < (clair[2] - clair[0]));
    }

    /// Flash d'éclair : éclaircit le ciel vers `(0.8, 0.8, 1.0)` (`0.45`).
    #[test]
    fn flash_eclair_eclaircit_le_ciel() {
        let t = vanilla_time_of_day(0.75); // nuit
        let nuit = sky_color(t, PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);
        let flash = sky_color(t, PLAINS_SKY_COLOR, 0.0, 0.0, 2.0);
        for i in 0..3 {
            assert!(flash[i] > nuit[i], "flash éclaircit (canal {})", i);
        }
        // `f11 = min(life,1) * 0.45` : life 2 et 1 donnent le même résultat.
        let un = sky_color(t, PLAINS_SKY_COLOR, 0.0, 0.0, 1.0);
        assert_eq!(flash, un);
        assert!(flash[2] >= flash[0], "flash bleuté");
    }

    /// Couleur du brouillard : claire à midi, très sombre à minuit, cohérente
    /// avec la couleur du ciel, assombrie par la pluie puis l'orage.
    #[test]
    fn couleurs_brouillard() {
        let midi_t = vanilla_time_of_day(0.25);
        let ciel_midi = sky_color(midi_t, PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);
        let look = [0.0, 0.0, -1.0];
        let midi = fog_color(midi_t, PLAINS_FOG_COLOR, ciel_midi, 12, 0.0, 0.0, look);
        assert!(midi[0] > 0.65 && midi[0] < 0.78, "midi r = {:?}", midi);
        assert!(midi[1] > 0.77 && midi[1] < 0.87, "midi g = {:?}", midi);
        assert!(midi[2] > 0.97, "midi b = {:?}", midi);

        let nuit_t = vanilla_time_of_day(0.75);
        let ciel_nuit = sky_color(nuit_t, PLAINS_SKY_COLOR, 0.0, 0.0, 0.0);
        let nuit = fog_color(nuit_t, PLAINS_FOG_COLOR, ciel_nuit, 12, 0.0, 0.0, look);
        assert!(nuit.iter().all(|&v| v < 0.12), "nuit = {:?}", nuit);
        assert!(nuit[2] > nuit[0], "nuit bleutée");

        let pluie = fog_color(midi_t, PLAINS_FOG_COLOR, ciel_midi, 12, 1.0, 0.0, look);
        let orage = fog_color(midi_t, PLAINS_FOG_COLOR, ciel_midi, 12, 1.0, 1.0, look);
        for i in 0..3 {
            assert!(pluie[i] < midi[i], "brouillard plus sombre sous la pluie");
            assert!(orage[i] < pluie[i], "brouillard plus sombre sous l'orage");
        }
    }

    /// Soleil et lune sur l'arc céleste (`getSunAngle = timeOfDay·2π`) : zénith à
    /// midi (t = 0), horizons à t = 0.25 / 0.75, nadir à minuit ; la lune est
    /// opposée au soleil. À la fraction de journée « coucher » (0.5 → t = 0.2155),
    /// le soleil est encore au-dessus de l'horizon (il se couche vers 12700 ticks
    /// chez Vanilla), et il est passé dessous à la fraction « nuit » (0.6).
    #[test]
    fn soleil_et_lune_sur_l_arc() {
        let midi = sun_direction(0.0);
        assert!(midi[1] > 0.99, "soleil au zénith à midi : {:?}", midi);
        let horizon_soir = sun_direction(0.25);
        assert!(
            horizon_soir[1].abs() < 0.01,
            "soleil à l'horizon (t = 0.25)"
        );
        assert!(horizon_soir[0] < -0.99, "côté -X : {:?}", horizon_soir);
        let minuit = sun_direction(0.5);
        assert!(minuit[1] < -0.99, "soleil sous l'horizon à minuit");
        let horizon_matin = sun_direction(0.75);
        assert!(
            horizon_matin[1].abs() < 0.01,
            "soleil à l'horizon (t = 0.75)"
        );
        assert!(horizon_matin[0] > 0.99, "côté +X : {:?}", horizon_matin);

        // Fractions de journée Vanilla : coucher (0.5) encore au-dessus de
        // l'horizon, nuit (0.6) sous l'horizon.
        let coucher = sun_direction(vanilla_time_of_day(0.5));
        assert!(coucher[1] > 0.2, "soleil au coucher : {:?}", coucher);
        let nuit = sun_direction(vanilla_time_of_day(0.6));
        assert!(nuit[1] < 0.0, "soleil couché : {:?}", nuit);
        let aube = sun_direction(vanilla_time_of_day(0.0));
        assert!(aube[1] > 0.2, "soleil à l'aube : {:?}", aube);

        for t in [0.0f32, 0.13, 0.25, 0.4, 0.5, 0.66, 0.75, 0.9] {
            let s = sun_direction(t);
            let m = moon_direction(t);
            for i in 0..3 {
                assert!((s[i] + m[i]).abs() < 1e-6, "lune opposée au soleil");
            }
        }
    }

    /// Alpha des étoiles selon l'heure : nul à midi, maximal à minuit, faible
    /// au lever/coucher, et multiplié par (1 - pluie).
    #[test]
    fn alpha_des_etoiles() {
        assert!(star_brightness(vanilla_time_of_day(0.25)) <= 0.001, "midi");
        assert!(
            (star_brightness(vanilla_time_of_day(0.75)) - 0.5).abs() < 1e-6,
            "minuit"
        );
        let coucher = star_brightness(vanilla_time_of_day(0.5));
        assert!(coucher > 0.0 && coucher < 0.1, "coucher : {:?}", coucher);
        let aube = star_brightness(vanilla_time_of_day(0.0));
        assert!(aube > 0.0 && aube < 0.1, "aube : {:?}", aube);
        // Crépuscule (t = 0.25, cos = 0) : étoiles visibles mais loin du
        // maximum de minuit (f1 = 0.75 → 0.28125).
        let intermediaire = star_brightness(0.25);
        assert!(
            coucher < intermediaire && intermediaire < 0.5,
            "étoiles intermédiaires = {}",
            intermediaire
        );
        assert!((intermediaire - 0.28125).abs() < 1e-6);
    }

    /// Bande d'horizon : orangée autour du lever/coucher (α > 0), absente à
    /// midi et à minuit.
    #[test]
    fn bande_d_horizon_orangee() {
        assert!(
            sunrise_color(vanilla_time_of_day(0.25)).is_none(),
            "pas de bande à midi"
        );
        assert!(
            sunrise_color(vanilla_time_of_day(0.75)).is_none(),
            "pas de bande à minuit"
        );
        let coucher = sunrise_color(vanilla_time_of_day(0.5)).expect("bande au coucher");
        assert!(
            coucher[0] > 0.85 && coucher[1] > 0.5 && coucher[2] < 0.3,
            "{:?}",
            coucher
        );
        assert!(coucher[3] > 0.0, "alpha > 0");
        let aube = sunrise_color(vanilla_time_of_day(0.0)).expect("bande à l'aube");
        assert!((aube[0] - coucher[0]).abs() < 1e-5 && (aube[3] - coucher[3]).abs() < 1e-5);
    }

    /// Brouillard teinté à l'aube/coucher : `FogRenderer.setupColor` n'applique
    /// la couleur `getSunriseColor` que si `rd >= 4` **et** que la caméra
    /// regarde vers le soleil (`look · ±X > 0`). Aucun effet à midi/minuit, ni
    /// en regardant ailleurs.
    #[test]
    fn brouillard_teinte_aube_coucher() {
        let midi = vanilla_time_of_day(0.25);
        let nuit = vanilla_time_of_day(0.75);
        let base = [0.5, 0.6, 0.8];
        assert_eq!(sunrise_fog_weight(midi, [1.0, 0.0, 0.0], 12), 0.0);
        assert_eq!(sunrise_fog_weight(nuit, [1.0, 0.0, 0.0], 12), 0.0);

        // Fraction 0.0 = lever : `sin(sunAngle) < 0` ⇒ côté +X.
        let aube = vanilla_time_of_day(0.0);
        assert!(sunrise_fog_weight(aube, [-1.0, 0.0, 0.0], 12) == 0.0);
        assert!(sunrise_fog_weight(aube, [1.0, 0.0, 0.0], 12) > 0.0);
        // Fraction 0.5 = coucher : `sin(sunAngle) > 0` ⇒ côté -X.
        let coucher = vanilla_time_of_day(0.5);
        assert!(sunrise_fog_weight(coucher, [1.0, 0.0, 0.0], 12) == 0.0);
        assert!(sunrise_fog_weight(coucher, [-1.0, 0.0, 0.0], 12) > 0.0);
        // Vanilla : pas de teinte si la distance de rendu effective est < 4.
        assert_eq!(sunrise_fog_weight(aube, [1.0, 0.0, 0.0], 3), 0.0);

        let base_teinte = apply_sunrise_fog_tint(base, aube, [1.0, 0.0, 0.0], 12);
        assert!(base_teinte[0] > base[0], "rouge réchauffé : {:?}", base_teinte);
        assert!(base_teinte[2] < base[2], "bleu atténué : {:?}", base_teinte);
        assert_eq!(apply_sunrise_fog_tint(base, midi, [1.0, 0.0, 0.0], 12), base);
        assert_eq!(apply_sunrise_fog_tint(base, nuit, [1.0, 0.0, 0.0], 12), base);
        assert_eq!(apply_sunrise_fog_tint(base, aube, [1.0, 0.0, 0.0], 3), base);
        assert_eq!(apply_sunrise_fog_tint(base, aube, [0.0, 0.0, -1.0], 12), base);
    }

    /// Le vecteur de visée extrait du MVP correspond à `look_at_rh`.
    #[test]
    fn direction_de_visee_depuis_le_mvp() {
        use cgmath::{perspective, Deg, InnerSpace, Matrix4, Point3, Vector3};
        let proj: Matrix4<f32> = perspective(Deg(70.0), 16.0 / 9.0, 0.1, 1024.0);
        let eye = Point3::new(10.0f32, 64.0, -20.0);
        // Cible +Y franche : `look_at_rh` dégénère quand la visée est
        // parallèle à `up`, on prend donc une direction oblique proche du zénith.
        for target in [
            Point3::new(11.0, 65.0, -19.0), // +X +Y +Z
            Point3::new(10.0, 64.0, -19.0), // +Z
            Point3::new(9.0, 65.0, -20.0),  // -X +Y
        ] {
            let view = Matrix4::look_at_rh(eye, target, Vector3::unit_y());
            let mvp: [[f32; 4]; 4] = (proj * view).into();
            let look = camera_look_from_mvp(&mvp);
            let want = (target - eye).normalize();
            for i in 0..3 {
                assert!(
                    (look[i] - want[i]).abs() < 1e-4,
                    "look {:?} != {:?}",
                    look,
                    want
                );
            }
        }
    }

    /// Géométrie : disque de 24 sommets (8 triangles, centre + 8 bords à 512),
    /// soleil et lune aux bonnes tailles/distances, bande de 48 sommets.
    #[test]
    fn geometrie_du_ciel() {
        let disc = build_disc(SKY_DISC_HEIGHT, [1.0; 4]);
        assert_eq!(disc.len(), 24);
        assert_eq!(disc[0].position, [0.0, SKY_DISC_HEIGHT, 0.0]);
        for v in &disc {
            let r = (v.position[0] * v.position[0] + v.position[2] * v.position[2]).sqrt();
            // Chaque triangle reprend le centre : rayon 0 ou rayon 512.
            assert!(
                r < 0.01 || (r - SKY_DISC_RADIUS).abs() < 0.01,
                "sommet du disque : {:?}",
                v.position
            );
            assert_eq!(v.position[1], SKY_DISC_HEIGHT);
        }

        let sun = build_sun();
        assert_eq!(sun.len(), 6, "quad = 6 sommets (2 triangles)");
        for v in &sun {
            assert_eq!(v.position[1], CELESTIAL_DISTANCE);
            assert_eq!(v.position[0].abs(), SUN_SIZE);
        }
        // La sphère céleste (rayon 100 + demi-taille du soleil) reste sous le
        // plan lointain du moteur (`renderDistance · 64`, ≥ 512 blocs).
        let corner =
            (SUN_SIZE * SUN_SIZE + CELESTIAL_DISTANCE * CELESTIAL_DISTANCE + SUN_SIZE * SUN_SIZE)
                .sqrt();
        assert!(corner < 128.0, "coin du soleil à {} blocs", corner);

        let moon = build_moon(0);
        assert_eq!(moon.len(), 6, "quad = 6 sommets (2 triangles)");
        for v in &moon {
            assert_eq!(v.position[1], -CELESTIAL_DISTANCE);
        }
        // Phase 0 = première case de la texture (u 64..96 px de l'atlas 256).
        assert!((moon[0].uv[0] - 96.0 / 256.0).abs() < 1e-6);
        assert!((moon[2].uv[0] - 64.0 / 256.0).abs() < 1e-6);

        let band = build_horizon_band([0.9, 0.6, 0.2, 1.0]);
        assert_eq!(band.len(), 48);
        assert_eq!(band[0].color[3], 1.0);
        assert_eq!(band[1].color[3], 0.0);
    }

    /// Les étoiles sont déterministes (même graine Vanilla 10842) et leur
    /// nombre est du même ordre que Vanilla (~785 attendues sur 1500 tirages).
    #[test]
    fn etoiles_deterministes() {
        let (v1, i1) = build_stars();
        let (v2, i2) = build_stars();
        assert_eq!(v1.len(), v2.len());
        assert_eq!(i1, i2);
        for (a, b) in v1.iter().zip(v2.iter()) {
            assert_eq!(a.position, b.position);
        }
        let stars = v1.len() / 4;
        assert!((600..1000).contains(&stars), "{} étoiles", stars);
        assert_eq!(i1.len(), stars * 6);
        // Toutes les étoiles sont sur la sphère de rayon `CELESTIAL_DISTANCE`.
        for v in &v1 {
            let r = (v.position[0] * v.position[0]
                + v.position[1] * v.position[1]
                + v.position[2] * v.position[2])
                .sqrt();
            assert!((r - CELESTIAL_DISTANCE).abs() < 0.5, "rayon étoile = {}", r);
        }
    }

    /// L'atlas céleste contient bien le soleil, la lune et le texel blanc
    /// (quel que soit l'état de `assets/`).
    #[test]
    fn atlas_celeste_complet() {
        let atlas = build_celestial_atlas(std::path::Path::new("./assets"));
        assert_eq!(atlas.dimensions(), CELESTIAL_ATLAS_SIZE);
        assert_eq!(
            atlas.get_pixel(232, 8).0,
            [255, 255, 255, 255],
            "texel blanc"
        );
        // La lune est au moins partiellement opaque.
        let opaque = (64..192)
            .flat_map(|x| (0..64).map(move |y| (x, y)))
            .filter(|&(x, y)| atlas.get_pixel(x, y).0[3] > 0)
            .count();
        assert!(opaque > 100, "zone lune vide");
    }

    /// `rgb24` : conversion `0xRRGGBB` → flottants.
    #[test]
    fn rgb24_vanilla() {
        assert_eq!(rgb24(7907327), PLAINS_SKY_COLOR);
        assert_eq!(rgb24(12638463), PLAINS_FOG_COLOR);
        assert_eq!(rgb24(0x00FF00), [0.0, 1.0, 0.0]);
    }

    /// `DarknessFogFunction.setupFog` : à facteur 1 la fin tombe à 15 blocs
    /// (début 11,25) ; à facteur 0 la distance de rendu est inchangée.
    #[test]
    fn brouillard_darkness_vanilla() {
        let (start, end) = darkness_fog(256.0, 0.0);
        assert!((start - 192.0).abs() < 1e-6);
        assert!((end - 256.0).abs() < 1e-6);

        let (start, end) = darkness_fog(256.0, 1.0);
        assert!((start - 11.25).abs() < 1e-6, "{start}");
        assert!((end - 15.0).abs() < 1e-6, "{end}");

        // `Mth.lerp(0.5, 256, 15) = 135.5`.
        let (start, end) = darkness_fog(256.0, 0.5);
        assert!((start - 101.625).abs() < 1e-5, "{start}");
        assert!((end - 135.5).abs() < 1e-5, "{end}");
    }

    /// `BlindnessFogFunction` : infini → 5 ; durée ≥ 20 ticks → 5 ;
    /// durée intermédiaire interpolée `far → 5` ; `start = f × 0,25`.
    #[test]
    fn brouillard_cecite_vanilla() {
        let (start, end) = blindness_fog(160.0, -1);
        assert!((start - 1.25).abs() < 1e-6);
        assert!((end - 5.0).abs() < 1e-6);

        let (_, end) = blindness_fog(160.0, 20);
        assert!((end - 5.0).abs() < 1e-6);
        let (_, end) = blindness_fog(160.0, 40);
        assert!((end - 5.0).abs() < 1e-6, "durée longue bornée à 5");

        // lerp(0.5, 160, 5) = 82.5 ; start = 20.625.
        let (start, end) = blindness_fog(160.0, 10);
        assert!((end - 82.5).abs() < 1e-4, "{end}");
        assert!((start - 20.625).abs() < 1e-4, "{start}");

        let (start, end) = blindness_fog(160.0, 0);
        assert!((start - 40.0).abs() < 1e-4);
        assert!((end - 160.0).abs() < 1e-4);

        // `getModifiedVoidDarkness` (Blindness) : uniquement ≤ 19 ticks finis.
        assert_eq!(blindness_void_darkness(-1), 0.0);
        assert_eq!(blindness_void_darkness(20), 0.0);
        assert!((blindness_void_darkness(10) - 0.5).abs() < 1e-6);
        assert!((blindness_void_darkness(19) - 0.05).abs() < 1e-6);
    }

    /// `getModifiedVoidDarkness` : `(1 - factor)²` appliqué à la couleur.
    #[test]
    fn couleur_brouillard_darkness() {
        assert!((darkness_fog_color_scale(0.0) - 1.0).abs() < 1e-6);
        assert!((darkness_fog_color_scale(1.0) - 0.0).abs() < 1e-6);
        assert!((darkness_fog_color_scale(0.5) - 0.25).abs() < 1e-6);
    }
}
