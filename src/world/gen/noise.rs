//! Port fidèle des bruits Vanilla 1.20.1.
//!
//! Sources décompilées de référence :
//! - `world/level/levelgen/synth/ImprovedNoise.java`
//! - `world/level/levelgen/synth/PerlinNoise.java`
//! - `world/level/levelgen/synth/NormalNoise.java`
//! - `world/level/levelgen/synth/BlendedNoise.java`
//! - `world/level/levelgen/synth/SimplexNoise.java`
//! - `util/Mth.java` (lerp/lerp2/lerp3/smoothstep)

use super::rng::{LegacyRandomSource, RandomSourceLike, RngLike};

/// `SimplexNoise.GRADIENT` (table des 16 gradients).
pub const GRADIENT: [[i32; 3]; 16] = [
    [1, 1, 0],
    [-1, 1, 0],
    [1, -1, 0],
    [-1, -1, 0],
    [1, 0, 1],
    [-1, 0, 1],
    [1, 0, -1],
    [-1, 0, -1],
    [0, 1, 1],
    [0, -1, 1],
    [0, 1, -1],
    [0, -1, -1],
    [1, 1, 0],
    [0, -1, 1],
    [-1, 1, 0],
    [0, -1, -1],
];

/// `SimplexNoise.GRADIENT` pré-converti en `f64` : les composantes sont
/// exactement `{−1, 0, 1}` ; les multiplications `f64` donnent le même résultat
/// bit à bit que `(g[i] as f64) * coord` sans reconvertir les entiers aux huit
/// coins de chaque échantillon de bruit (chemin chaud du worldgen).
const GRADIENT_F64: [[f64; 3]; 16] = {
    let mut out = [[0.0f64; 3]; 16];
    let mut i = 0;
    while i < 16 {
        out[i] = [
            GRADIENT[i][0] as f64,
            GRADIENT[i][1] as f64,
            GRADIENT[i][2] as f64,
        ];
        i += 1;
    }
    out
};

/// `SimplexNoise.dot`.
fn dot(g: &[f64; 3], x: f64, y: f64, z: f64) -> f64 {
    g[0] * x + g[1] * y + g[2] * z
}

/// `Mth.floor(double)`.
fn floor(d: f64) -> i32 {
    let i = d as i32;
    if d < i as f64 {
        i - 1
    } else {
        i
    }
}

/// `Mth.lfloor(double)`.
fn lfloor(d: f64) -> i64 {
    let i = d as i64;
    if d < i as f64 {
        i - 1
    } else {
        i
    }
}

/// `Mth.lerp(double, double, double)`.
fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

/// `Mth.lerp2`.
fn lerp2(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> f64 {
    lerp(b, lerp(a, c, d), lerp(a, e, f))
}

/// `Mth.lerp3`.
#[allow(clippy::too_many_arguments)]
fn lerp3(
    a: f64,
    b: f64,
    c: f64,
    d0: f64,
    d1: f64,
    d2: f64,
    d3: f64,
    d4: f64,
    d5: f64,
    d6: f64,
    d7: f64,
) -> f64 {
    lerp(c, lerp2(a, b, d0, d1, d2, d3), lerp2(a, b, d4, d5, d6, d7))
}

/// `Mth.smoothstep`.
fn smoothstep(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// `Mth.clampedLerp`.
fn clamped_lerp(a: f64, b: f64, t: f64) -> f64 {
    if t < 0.0 {
        a
    } else if t > 1.0 {
        b
    } else {
        lerp(t, a, b)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// ImprovedNoise
// ─────────────────────────────────────────────────────────────────────────────

/// `ImprovedNoise` : Perlin 3D avec table de permutation dérivée de la source.
#[derive(Clone, Debug)]
pub struct ImprovedNoise {
    p: [u8; 256],
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
}

impl ImprovedNoise {
    pub fn new<R: RandomSourceLike>(rs: &mut R) -> Self {
        let xo = rs.next_double() * 256.0;
        let yo = rs.next_double() * 256.0;
        let zo = rs.next_double() * 256.0;
        let mut p = [0u8; 256];
        for (i, v) in p.iter_mut().enumerate() {
            *v = i as u8;
        }
        for k in 0..256 {
            let j = rs.next_int_bounded(256 - k as i32);
            p.swap(k, k + j as usize);
        }
        Self { p, xo, yo, zo }
    }

    /// `ImprovedNoise.p(int)` : `p[i & 255] & 255`.
    fn p(&self, i: i32) -> i32 {
        self.p[(i & 255) as usize] as i32
    }

    /// Accès de parité à la table de permutation (comme `parityConfigString`).
    pub fn p_value(&self, index: usize) -> u8 {
        self.p[index & 255]
    }

    fn grad_dot(g: i32, x: f64, y: f64, z: f64) -> f64 {
        dot(&GRADIENT_F64[(g & 15) as usize], x, y, z)
    }

    /// `ImprovedNoise.noise(x, y, z)`.
    pub fn noise(&self, x: f64, y: f64, z: f64) -> f64 {
        self.noise_with_fudge(x, y, z, 0.0, 0.0)
    }

    /// `ImprovedNoise.noise(x, y, z, yFudge, yArg)` (variante « fudge » de BlendedNoise).
    pub fn noise_with_fudge(&self, x: f64, y: f64, z: f64, y_fudge: f64, y_arg: f64) -> f64 {
        let d0 = x + self.xo;
        let d1 = y + self.yo;
        let d2 = z + self.zo;
        let i = floor(d0);
        let j = floor(d1);
        let k = floor(d2);
        let d3 = d0 - i as f64;
        let d4 = d1 - j as f64;
        let d5 = d2 - k as f64;
        let d6 = if y_fudge != 0.0 {
            let d7 = if y_arg >= 0.0 && y_arg < d4 {
                y_arg
            } else {
                d4
            };
            // (double)1.0E-7F : le littéral float est converti en double, comme en Java.
            floor(d7 / y_fudge + 1.0e-7_f32 as f64) as f64 * y_fudge
        } else {
            0.0
        };
        self.sample_and_lerp(i, j, k, d3, d4 - d6, d5, d4)
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_and_lerp(&self, x: i32, y: i32, z: i32, dx: f64, dy: f64, dz: f64, dy2: f64) -> f64 {
        let i = self.p(x);
        let j = self.p(x + 1);
        let k = self.p(i + y);
        let l = self.p(i + y + 1);
        let i1 = self.p(j + y);
        let j1 = self.p(j + y + 1);
        let d0 = Self::grad_dot(self.p(k + z), dx, dy, dz);
        let d1 = Self::grad_dot(self.p(i1 + z), dx - 1.0, dy, dz);
        let d2 = Self::grad_dot(self.p(l + z), dx, dy - 1.0, dz);
        let d3 = Self::grad_dot(self.p(j1 + z), dx - 1.0, dy - 1.0, dz);
        let d4 = Self::grad_dot(self.p(k + z + 1), dx, dy, dz - 1.0);
        let d5 = Self::grad_dot(self.p(i1 + z + 1), dx - 1.0, dy, dz - 1.0);
        let d6 = Self::grad_dot(self.p(l + z + 1), dx, dy - 1.0, dz - 1.0);
        let d7 = Self::grad_dot(self.p(j1 + z + 1), dx - 1.0, dy - 1.0, dz - 1.0);
        let d8 = smoothstep(dx);
        let d9 = smoothstep(dy2);
        let d10 = smoothstep(dz);
        lerp3(d8, d9, d10, d0, d1, d2, d3, d4, d5, d6, d7)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// PerlinNoise
// ─────────────────────────────────────────────────────────────────────────────

/// `PerlinNoise` : somme d'`ImprovedNoise` sur des octaves pondérées.
#[derive(Clone, Debug)]
pub struct PerlinNoise {
    noise_levels: Vec<Option<ImprovedNoise>>,
    amplitudes: Vec<f64>,
    lowest_freq_value_factor: f64,
    lowest_freq_input_factor: f64,
    max_value: f64,
}

impl PerlinNoise {
    /// `PerlinNoise.create(RandomSource, List<Integer>)` (branche moderne,
    /// `forkPositional` + `fromHashOf("octave_l")`).
    pub fn create<R: RngLike>(rs: &mut R, first_octave: i32, amplitudes: &[f64]) -> Self {
        let n = amplitudes.len();
        let mut levels: Vec<Option<ImprovedNoise>> = Vec::with_capacity(n);
        let factory = rs.fork_positional();
        for k in 0..n {
            if amplitudes[k] != 0.0 {
                let octave = first_octave + k as i32;
                let mut src = factory.from_hash_of(&format!("octave_{}", octave));
                levels.push(Some(ImprovedNoise::new(&mut src)));
            } else {
                levels.push(None);
            }
        }
        Self::finish(levels, amplitudes, first_octave)
    }

    /// Branche **legacy** du constructeur `PerlinNoise(RandomSource, Pair, false)`
    /// (`createLegacyForBlendedNoise` / `createLegacyForLegacyNetherBiome`) :
    /// un seul `ImprovedNoise` par octave non nulle, les octaves négligées
    /// (`skipOctave`) consomment la source.
    pub fn create_legacy<R: RandomSourceLike>(
        rs: &mut R,
        first_octave: i32,
        amplitudes: &[f64],
    ) -> Self {
        let size = amplitudes.len();
        let j = -first_octave;
        let mut levels: Vec<Option<ImprovedNoise>> = (0..size).map(|_| None).collect();
        let first = ImprovedNoise::new(rs);
        if j >= 0 && (j as usize) < size && amplitudes[j as usize] != 0.0 {
            levels[j as usize] = Some(first);
        }
        let mut i1 = j - 1;
        while i1 >= 0 {
            if (i1 as usize) < size {
                if amplitudes[i1 as usize] != 0.0 {
                    levels[i1 as usize] = Some(ImprovedNoise::new(rs));
                } else {
                    // `skipOctave(rs)` : `new ImprovedNoise(rs)` jeté.
                    let _ = ImprovedNoise::new(rs);
                }
            } else {
                let _ = ImprovedNoise::new(rs);
            }
            i1 -= 1;
        }
        Self::finish(levels, amplitudes, first_octave)
    }

    /// `PerlinNoise.createLegacyForBlendedNoise` (`IntStream.rangeClosed(from, to)`).
    pub fn create_legacy_for_blended_noise<R: RandomSourceLike>(
        rs: &mut R,
        from: i32,
        to: i32,
    ) -> Self {
        let i = -from;
        let j = to;
        let k = i + j + 1;
        let mut amplitudes = vec![0.0f64; k as usize];
        for l in from..=to {
            amplitudes[(l + i) as usize] = 1.0;
        }
        // `makeAmplitudes` : firstOctave = -i (= from pour -15..0 → -15).
        Self::create_legacy(rs, -i, &amplitudes)
    }

    /// `PerlinNoise.createLegacyForLegacyNetherBiome(RandomSource, firstOctave, amplitudes)`.
    pub fn create_legacy_for_legacy_nether_biome<R: RandomSourceLike>(
        rs: &mut R,
        first_octave: i32,
        amplitudes: &[f64],
    ) -> Self {
        Self::create_legacy(rs, first_octave, amplitudes)
    }

    fn finish(
        noise_levels: Vec<Option<ImprovedNoise>>,
        amplitudes: &[f64],
        first_octave: i32,
    ) -> Self {
        let size = amplitudes.len();
        let j = -first_octave;
        let lowest_freq_input_factor = 2.0f64.powi(-j);
        let lowest_freq_value_factor =
            (2.0f64.powi(size as i32 - 1)) / (2.0f64.powi(size as i32) - 1.0);
        let mut s = Self {
            noise_levels,
            amplitudes: amplitudes.to_vec(),
            lowest_freq_value_factor,
            lowest_freq_input_factor,
            max_value: 0.0,
        };
        s.max_value = s.edge_value(2.0);
        s
    }

    /// `PerlinNoise.getValue(x, y, z)`.
    pub fn get_value(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut d0 = 0.0;
        let mut d1 = self.lowest_freq_input_factor;
        let mut d2 = self.lowest_freq_value_factor;
        for (i, level) in self.noise_levels.iter().enumerate() {
            if let Some(noise) = level {
                let d3 = noise.noise(wrap(x * d1), wrap(y * d1), wrap(z * d1));
                d0 += self.amplitudes[i] * d3 * d2;
            }
            d1 *= 2.0;
            d2 /= 2.0;
        }
        d0
    }

    pub fn max_value(&self) -> f64 {
        self.max_value
    }

    /// `PerlinNoise.maxBrokenValue`.
    pub fn max_broken_value(&self, v: f64) -> f64 {
        self.edge_value(v + 2.0)
    }

    fn edge_value(&self, f: f64) -> f64 {
        let mut d0 = 0.0;
        let mut d1 = self.lowest_freq_value_factor;
        for (i, level) in self.noise_levels.iter().enumerate() {
            if level.is_some() {
                d0 += self.amplitudes[i] * f * d1;
            }
            d1 /= 2.0;
        }
        d0
    }

    /// `PerlinNoise.getOctaveNoise(i)` : `noiseLevels[length - 1 - i]`.
    pub fn get_octave_noise(&self, i: usize) -> Option<&ImprovedNoise> {
        self.noise_levels
            .get(self.noise_levels.len().wrapping_sub(1 + i))
            .and_then(|n| n.as_ref())
    }

    /// `PerlinNoise.wrap`.
    ///
    /// Chemin rapide : dans `[-16777200, 16777200]`, le quotient arrondi
    /// `floor(v / 33554432 + 0.5)` vaut `0` et `wrap` renvoie `v` tel quel.
    /// C'est la quasi-totalité des appels (coordonnées de terrain multipliées
    /// par le facteur de fréquence) : on évite la division, la conversion
    /// `f64 → i64` et la soustraction. La marge de 16 autour de la frontière
    /// `±16777216` (où l'arrondi `f64` de `v / 2²⁵ + 0.5` peut basculer à
    /// `1.0`) laisse le calcul complet trancher exactement ces cas limites.
    pub fn wrap(v: f64) -> f64 {
        if v >= -16_777_200.0 && v <= 16_777_200.0 {
            return v;
        }
        v - lfloor(v / 33554432.0 + 0.5) as f64 * 33554432.0
    }
}

fn wrap(v: f64) -> f64 {
    PerlinNoise::wrap(v)
}

// ─────────────────────────────────────────────────────────────────────────────
// NormalNoise
// ─────────────────────────────────────────────────────────────────────────────

/// `NormalNoise.NoiseParameters`.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseParameters {
    pub first_octave: i32,
    pub amplitudes: Vec<f64>,
}

/// `NormalNoise` : deux `PerlinNoise` décorrélés, normalisés.
#[derive(Clone, Debug)]
pub struct NormalNoise {
    first: PerlinNoise,
    second: PerlinNoise,
    value_factor: f64,
    max_value: f64,
    parameters: NoiseParameters,
}

const INPUT_FACTOR: f64 = 1.0181268882175227;

impl NormalNoise {
    /// `NormalNoise.create(RandomSource, NoiseParameters)`.
    pub fn create<R: RngLike>(rs: &mut R, params: NoiseParameters) -> Self {
        let first = PerlinNoise::create(rs, params.first_octave, &params.amplitudes);
        let second = PerlinNoise::create(rs, params.first_octave, &params.amplitudes);

        Self::finish(first, second, params)
    }

    /// `NormalNoise.createLegacyNetherBiome(RandomSource, NoiseParameters)` :
    /// les deux `PerlinNoise` utilisent la branche **legacy** du constructeur
    /// (un `ImprovedNoise` par octave, `skipOctave` consommé) — c'est le bruit
    /// de température/végétation du Nether (`legacy_random_source: true`).
    pub fn create_legacy_nether_biome<R: RandomSourceLike>(
        rs: &mut R,
        params: NoiseParameters,
    ) -> Self {
        let first = PerlinNoise::create_legacy_for_legacy_nether_biome(
            rs,
            params.first_octave,
            &params.amplitudes,
        );
        let second = PerlinNoise::create_legacy_for_legacy_nether_biome(
            rs,
            params.first_octave,
            &params.amplitudes,
        );

        Self::finish(first, second, params)
    }

    /// `DoublePerlinNoiseSampler.create(new CheckedRandom(seed), params)` :
    /// `Random.nextSplitter()` (un `nextLong` de la source Legacy) puis un
    /// `CheckedRandom((long) "octave_N".hashCode() ^ seed)` par octave.
    pub fn create_legacy_seeded(seed: i64, params: NoiseParameters) -> Self {
        use super::rng::LegacyRandomSource;
        let mut split_source = LegacyRandomSource::new(seed);
        let first_seed = split_source.next_long() as i64;
        let second_seed = split_source.next_long() as i64;
        let first = perlin_from_legacy_split(first_seed, &params);
        let second = perlin_from_legacy_split(second_seed, &params);
        Self::finish(first, second, params)
    }

    fn finish(first: PerlinNoise, second: PerlinNoise, params: NoiseParameters) -> Self {
        let mut j = i32::MAX;
        let mut k = i32::MIN;
        for (l, amp) in params.amplitudes.iter().enumerate() {
            if *amp != 0.0 {
                j = j.min(l as i32);
                k = k.max(l as i32);
            }
        }
        let value_factor = 0.16666666666666666 / expected_deviation(k - j);
        let max_value = (first.max_value() + second.max_value()) * value_factor;
        Self {
            first,
            second,
            value_factor,
            max_value,
            parameters: params,
        }
    }

    /// `NormalNoise.getValue`.
    pub fn get_value(&self, x: f64, y: f64, z: f64) -> f64 {
        let d0 = x * INPUT_FACTOR;
        let d1 = y * INPUT_FACTOR;
        let d2 = z * INPUT_FACTOR;
        (self.first.get_value(x, y, z) + self.second.get_value(d0, d1, d2)) * self.value_factor
    }

    pub fn max_value(&self) -> f64 {
        self.max_value
    }

    pub fn parameters(&self) -> &NoiseParameters {
        &self.parameters
    }
}

fn expected_deviation(octaves: i32) -> f64 {
    0.1 * (1.0 + 1.0 / (octaves + 1) as f64)
}

/// `String.hashCode()` Java (UTF-16, `h = 31*h + c`).
fn java_string_hash(value: &str) -> i32 {
    value
        .encode_utf16()
        .fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit as i32))
}

/// `OctavePerlinNoiseSampler.create(random.nextSplitter(), …)` : un
/// `CheckedRandom((long) "octave_N".hashCode() ^ splitSeed)` par octave.
fn perlin_from_legacy_split(split_seed: i64, params: &NoiseParameters) -> PerlinNoise {
    use super::rng::LegacyRandomSource;
    let mut levels: Vec<Option<ImprovedNoise>> = Vec::with_capacity(params.amplitudes.len());
    for (k, amplitude) in params.amplitudes.iter().enumerate() {
        if *amplitude != 0.0 {
            let octave = params.first_octave + k as i32;
            let seed = java_string_hash(&format!("octave_{octave}")) as i64 ^ split_seed;
            let mut source = LegacyRandomSource::new(seed);
            levels.push(Some(ImprovedNoise::new(&mut source)));
        } else {
            levels.push(None);
        }
    }
    PerlinNoise::finish(levels, &params.amplitudes, params.first_octave)
}

// ─────────────────────────────────────────────────────────────────────────────
// BlendedNoise (old_blended_noise)
// ─────────────────────────────────────────────────────────────────────────────

/// `BlendedNoise` : bruit de base 3D (terrain `base_3d_noise`).
#[derive(Clone, Debug)]
pub struct BlendedNoise {
    min_limit_noise: PerlinNoise,
    max_limit_noise: PerlinNoise,
    main_noise: PerlinNoise,
    xz_multiplier: f64,
    y_multiplier: f64,
    xz_factor: f64,
    y_factor: f64,
    smear_scale_multiplier: f64,
    max_value: f64,
}

impl BlendedNoise {
    /// Constructeur `@VisibleForTesting BlendedNoise(RandomSource, xzScale, yScale, xzFactor, yFactor, smear)`.
    pub fn new<R: RandomSourceLike>(
        rs: &mut R,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> Self {
        let min_limit_noise = PerlinNoise::create_legacy_for_blended_noise(rs, -15, 0);
        let max_limit_noise = PerlinNoise::create_legacy_for_blended_noise(rs, -15, 0);
        let main_noise = PerlinNoise::create_legacy_for_blended_noise(rs, -7, 0);
        let xz_multiplier = 684.412 * xz_scale;
        let y_multiplier = 684.412 * y_scale;
        let max_value = min_limit_noise.max_broken_value(y_multiplier);
        Self {
            min_limit_noise,
            max_limit_noise,
            main_noise,
            xz_multiplier,
            y_multiplier,
            xz_factor,
            y_factor,
            smear_scale_multiplier,
            max_value,
        }
    }

    /// `BlendedNoise.compute(FunctionContext)`.
    pub fn compute(&self, block_x: i32, block_y: i32, block_z: i32) -> f64 {
        let d0 = block_x as f64 * self.xz_multiplier;
        let d1 = block_y as f64 * self.y_multiplier;
        let d2 = block_z as f64 * self.xz_multiplier;
        let d3 = d0 / self.xz_factor;
        let d4 = d1 / self.y_factor;
        let d5 = d2 / self.xz_factor;
        let d6 = self.y_multiplier * self.smear_scale_multiplier;
        let d7 = d6 / self.y_factor;
        let mut d8 = 0.0;
        let mut d9 = 0.0;
        let mut d10 = 0.0;
        let mut d11 = 1.0;
        for i in 0..8 {
            if let Some(noise) = self.main_noise.get_octave_noise(i) {
                d10 += noise.noise_with_fudge(
                    PerlinNoise::wrap(d3 * d11),
                    PerlinNoise::wrap(d4 * d11),
                    PerlinNoise::wrap(d5 * d11),
                    d7 * d11,
                    d4 * d11,
                ) / d11;
            }
            d11 /= 2.0;
        }
        let d16 = (d10 / 10.0 + 1.0) / 2.0;
        let flag1 = d16 >= 1.0;
        let flag2 = d16 <= 0.0;
        d11 = 1.0;
        for j in 0..16 {
            let d12 = PerlinNoise::wrap(d0 * d11);
            let d13 = PerlinNoise::wrap(d1 * d11);
            let d14 = PerlinNoise::wrap(d2 * d11);
            let d15 = d6 * d11;
            if !flag1 {
                if let Some(noise) = self.min_limit_noise.get_octave_noise(j) {
                    d8 += noise.noise_with_fudge(d12, d13, d14, d15, d1 * d11) / d11;
                }
            }
            if !flag2 {
                if let Some(noise) = self.max_limit_noise.get_octave_noise(j) {
                    d9 += noise.noise_with_fudge(d12, d13, d14, d15, d1 * d11) / d11;
                }
            }
            d11 /= 2.0;
        }
        clamped_lerp(d8 / 512.0, d9 / 512.0, d16) / 128.0
    }

    pub fn min_value(&self) -> f64 {
        -self.max_value
    }

    pub fn max_value(&self) -> f64 {
        self.max_value
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// SimplexNoise (getValue 2D — utilisé par end_islands)
// ─────────────────────────────────────────────────────────────────────────────

const SQRT_3: f64 = 1.7320508075688772; // Math.sqrt(3.0)
const F2: f64 = 0.5 * (SQRT_3 - 1.0);
const G2: f64 = (3.0 - SQRT_3) / 6.0;

/// `SimplexNoise`.
#[derive(Clone, Debug)]
pub struct SimplexNoise {
    p: [i32; 512],
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
}

impl SimplexNoise {
    pub fn new<R: RandomSourceLike>(rs: &mut R) -> Self {
        let xo = rs.next_double() * 256.0;
        let yo = rs.next_double() * 256.0;
        let zo = rs.next_double() * 256.0;
        let mut p = [0i32; 512];
        for i in 0..256 {
            p[i] = i as i32;
        }
        for l in 0..256 {
            let j = rs.next_int_bounded(256 - l as i32) as usize;
            p.swap(l, j + l);
        }
        Self { p, xo, yo, zo }
    }

    fn p(&self, i: i32) -> i32 {
        self.p[(i & 255) as usize]
    }

    fn get_corner_noise3d(gi: i32, x: f64, y: f64, z: f64, d: f64) -> f64 {
        let d1 = d - x * x - y * y - z * z;
        if d1 < 0.0 {
            0.0
        } else {
            let d1 = d1 * d1;
            d1 * d1 * dot(&GRADIENT_F64[gi as usize], x, y, z)
        }
    }

    /// `SimplexNoise.getValue(double, double)`.
    pub fn get_value_2d(&self, x: f64, y: f64) -> f64 {
        let d0 = (x + y) * F2;
        let i = floor(x + d0);
        let j = floor(y + d0);
        let d1 = (i + j) as f64 * G2;
        let d2 = i as f64 - d1;
        let d3 = j as f64 - d1;
        let d4 = x - d2;
        let d5 = y - d3;
        let (k, l) = if d4 > d5 { (1, 0) } else { (0, 1) };
        let d6 = d4 - k as f64 + G2;
        let d7 = d5 - l as f64 + G2;
        let d8 = d4 - 1.0 + 2.0 * G2;
        let d9 = d5 - 1.0 + 2.0 * G2;
        let i1 = i & 255;
        let j1 = j & 255;
        let k1 = self.p(i1 + self.p(j1)) % 12;
        let l1 = self.p(i1 + k + self.p(j1 + l)) % 12;
        let i2 = self.p(i1 + 1 + self.p(j1 + 1)) % 12;
        let d10 = Self::get_corner_noise3d(k1, d4, d5, 0.0, 0.5);
        let d11 = Self::get_corner_noise3d(l1, d6, d7, 0.0, 0.5);
        let d12 = Self::get_corner_noise3d(i2, d8, d9, 0.0, 0.5);
        70.0 * (d10 + d11 + d12)
    }

    /// `SimplexNoise.getValue(double, double, double)` (utilisé par
    /// `PerlinSimplexNoise` quand des octaves positives sont demandées).
    pub fn get_value_3d(&self, x: f64, y: f64, z: f64) -> f64 {
        let d1 = (x + y + z) * 0.3333333333333333;
        let i = floor(x + d1);
        let j = floor(y + d1);
        let k = floor(z + d1);
        let d3 = (i + j + k) as f64 * 0.16666666666666666;
        let d4 = i as f64 - d3;
        let d5 = j as f64 - d3;
        let d6 = k as f64 - d3;
        let d7 = x - d4;
        let d8 = y - d5;
        let d9 = z - d6;
        let (l, i1, j1, k1, l1, i2) = if d7 >= d8 {
            if d8 >= d9 {
                (1, 0, 0, 1, 1, 0)
            } else if d7 >= d9 {
                (1, 0, 0, 1, 0, 1)
            } else {
                (0, 0, 1, 1, 0, 1)
            }
        } else if d8 < d9 {
            (0, 0, 1, 0, 1, 1)
        } else if d7 < d9 {
            (0, 1, 0, 0, 1, 1)
        } else {
            (0, 1, 0, 1, 1, 0)
        };
        let d10 = d7 - l as f64 + 0.16666666666666666;
        let d11 = d8 - i1 as f64 + 0.16666666666666666;
        let d12 = d9 - j1 as f64 + 0.16666666666666666;
        let d13 = d7 - k1 as f64 + 0.3333333333333333;
        let d14 = d8 - l1 as f64 + 0.3333333333333333;
        let d15 = d9 - i2 as f64 + 0.3333333333333333;
        let d16 = d7 - 1.0 + 0.5;
        let d17 = d8 - 1.0 + 0.5;
        let d18 = d9 - 1.0 + 0.5;
        let j2 = i & 255;
        let k2 = j & 255;
        let l2 = k & 255;
        let i3 = self.p(j2 + self.p(k2 + self.p(l2))) % 12;
        let j3 = self.p(j2 + l + self.p(k2 + i1 + self.p(l2 + j1))) % 12;
        let k3 = self.p(j2 + k1 + self.p(k2 + l1 + self.p(l2 + i2))) % 12;
        let l3 = self.p(j2 + 1 + self.p(k2 + 1 + self.p(l2 + 1))) % 12;
        let d19 = Self::get_corner_noise3d(i3, d7, d8, d9, 0.6);
        let d20 = Self::get_corner_noise3d(j3, d10, d11, d12, 0.6);
        let d21 = Self::get_corner_noise3d(k3, d13, d14, d15, 0.6);
        let d22 = Self::get_corner_noise3d(l3, d16, d17, d18, 0.6);
        32.0 * (d19 + d20 + d21 + d22)
    }
}

/// `PerlinSimplexNoise` : somme d'octaves de `SimplexNoise` (biomes : bruits de
/// température). Port fidèle, y compris la consommation d'aléa pour les
/// octaves absentes (`consumeCount(262)`) et la graine dérivée quand des
/// octaves positives existent.
#[derive(Clone, Debug)]
pub struct PerlinSimplexNoise {
    noise_levels: Vec<Option<SimplexNoise>>,
    highest_freq_value_factor: f64,
    highest_freq_input_factor: f64,
}

impl PerlinSimplexNoise {
    /// `PerlinSimplexNoise(RandomSource, List<Integer>)`.
    pub fn new(rs: &mut LegacyRandomSource, octaves: &[i32]) -> Self {
        let mut set: Vec<i32> = octaves.to_vec();
        set.sort_unstable();
        set.dedup();
        assert!(!set.is_empty(), "Need some octaves!");
        let first = set[0];
        let last = *set.last().expect("octaves non vides");
        let i = -first;
        let j = last;
        let k = i + j + 1;
        assert!(k >= 1, "Total number of octaves needs to be >= 1");
        let simplex = SimplexNoise::new(rs);
        let l = j;
        let mut levels: Vec<Option<SimplexNoise>> = vec![None; k as usize];
        if j >= 0 && j < k && set.contains(&0) {
            levels[j as usize] = Some(simplex.clone());
        }
        for i1 in (j + 1)..k {
            if i1 >= 0 && set.contains(&(l - i1)) {
                levels[i1 as usize] = Some(SimplexNoise::new(rs));
            } else {
                rs.consume_count(262);
            }
        }
        if j > 0 {
            let k1 = (simplex.get_value_3d(simplex.xo, simplex.yo, simplex.zo) * (i64::MAX as f64))
                as i64;
            let mut rnd = LegacyRandomSource::new(k1);
            let mut j1 = l - 1;
            while j1 >= 0 {
                if j1 < k && set.contains(&(l - j1)) {
                    levels[j1 as usize] = Some(SimplexNoise::new(&mut rnd));
                } else {
                    rnd.consume_count(262);
                }
                j1 -= 1;
            }
        }
        Self {
            noise_levels: levels,
            highest_freq_input_factor: 2.0f64.powi(j),
            highest_freq_value_factor: 1.0 / (2.0f64.powi(k) - 1.0),
        }
    }

    /// `PerlinSimplexNoise.getValue(double, double, boolean)` (2D).
    pub fn get_value(&self, x: f64, z: f64, use_origin: bool) -> f64 {
        let mut d0 = 0.0;
        let mut d1 = self.highest_freq_input_factor;
        let mut d2 = self.highest_freq_value_factor;
        for level in &self.noise_levels {
            if let Some(noise) = level {
                let ox = if use_origin { noise.xo } else { 0.0 };
                let oz = if use_origin { noise.yo } else { 0.0 };
                d0 += noise.get_value_2d(x * d1 + ox, z * d1 + oz) * d2;
            }
            d1 /= 2.0;
            d2 *= 2.0;
        }
        d0
    }
}

/// `EndIslandDensityFunction` : bruit simplex dérivé d'une `LegacyRandomSource`.
#[derive(Clone, Debug)]
pub struct EndIslandNoise {
    island_noise: SimplexNoise,
}

impl EndIslandNoise {
    pub fn new(seed: i64) -> Self {
        let mut rs = LegacyRandomSource::new(seed);
        rs.consume_count(17292);
        Self {
            island_noise: SimplexNoise::new(&mut rs),
        }
    }

    /// `EndIslandDensityFunction.getHeightValue`.
    fn height_value(noise: &SimplexNoise, x: i32, z: i32) -> f32 {
        let i = x / 2;
        let j = z / 2;
        let k = x % 2;
        let l = z % 2;
        // (float)(x*x + z*z) : multiplication/addition int 32 bits avec dépassement, puis f32.
        let sum = x.wrapping_mul(x).wrapping_add(z.wrapping_mul(z));
        let mut f = 100.0f32 - ((sum as f32) as f64).sqrt() as f32 * 8.0;
        f = f.clamp(-100.0, 80.0);
        for i1 in -12..=12 {
            for j1 in -12..=12 {
                let k1 = (i + i1) as i64;
                let l1 = (j + j1) as i64;
                if k1 * k1 + l1 * l1 > 4096 && noise.get_value_2d(k1 as f64, l1 as f64) < -0.9 {
                    let f1 = ((k1.abs() as f32) * 3439.0 + (l1.abs() as f32) * 147.0) % 13.0 + 9.0;
                    let f2 = (k - i1 * 2) as f32;
                    let f3 = (l - j1 * 2) as f32;
                    let f4 = 100.0 - ((f2 * f2 + f3 * f3) as f64).sqrt() as f32 * f1;
                    let f4 = f4.clamp(-100.0, 80.0);
                    f = f.max(f4);
                }
            }
        }
        f
    }

    /// `EndIslandDensityFunction.compute`.
    pub fn compute(&self, block_x: i32, block_z: i32) -> f64 {
        (Self::height_value(&self.island_noise, block_x / 8, block_z / 8) as f64 - 8.0) / 128.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::rng::XoroshiroRandomSource;

    /// Ancien chemin de référence (gradients `int` reconvertis à chaque coin)
    /// pour vérifier l'égalité bit à bit et mesurer le gain.
    fn ancien_grad_dot(g: i32, x: f64, y: f64, z: f64) -> f64 {
        let gr = &GRADIENT[(g & 15) as usize];
        gr[0] as f64 * x + gr[1] as f64 * y + gr[2] as f64 * z
    }

    fn ancien_noise(noise: &ImprovedNoise, x: f64, y: f64, z: f64) -> f64 {
        let d0 = x + noise.xo;
        let d1 = y + noise.yo;
        let d2 = z + noise.zo;
        let i = floor(d0);
        let j = floor(d1);
        let k = floor(d2);
        let d3 = d0 - i as f64;
        let d4 = d1 - j as f64;
        let d5 = d2 - k as f64;
        let p = |v: i32| noise.p_value((v & 255) as usize) as i32;
        let a = p(i);
        let b = p(i + 1);
        let c = p(a + j);
        let d = p(a + j + 1);
        let e = p(b + j);
        let f = p(b + j + 1);
        let g0 = ancien_grad_dot(p(c + k), d3, d4, d5);
        let g1 = ancien_grad_dot(p(e + k), d3 - 1.0, d4, d5);
        let g2 = ancien_grad_dot(p(d + k), d3, d4 - 1.0, d5);
        let g3 = ancien_grad_dot(p(f + k), d3 - 1.0, d4 - 1.0, d5);
        let g4 = ancien_grad_dot(p(c + k + 1), d3, d4, d5 - 1.0);
        let g5 = ancien_grad_dot(p(e + k + 1), d3 - 1.0, d4, d5 - 1.0);
        let g6 = ancien_grad_dot(p(d + k + 1), d3, d4 - 1.0, d5 - 1.0);
        let g7 = ancien_grad_dot(p(f + k + 1), d3 - 1.0, d4 - 1.0, d5 - 1.0);
        let d8 = smoothstep(d3);
        let d9 = smoothstep(d4);
        let d10 = smoothstep(d5);
        lerp3(d8, d9, d10, g0, g1, g2, g3, g4, g5, g6, g7)
    }

    /// Les gradients `f64` pré-convertis donnent exactement les mêmes valeurs
    /// que les gradients `int` (comparaison bit à bit) sur `ImprovedNoise` et
    /// `SimplexNoise` 2D/3D, y compris les fudges de `BlendedNoise`.
    #[test]
    fn gradients_f64_identiques_bit_a_bit() {
        let mut rs = XoroshiroRandomSource::from_seed(42);
        let noise = ImprovedNoise::new(&mut rs);
        for ix in -8..8 {
            for iy in -8..8 {
                for iz in -4..4 {
                    let x = ix as f64 * 0.37 + 0.11;
                    let y = iy as f64 * 0.29 - 0.07;
                    let z = iz as f64 * 0.41 + 0.23;
                    let nouveau = noise.noise(x, y, z);
                    let ancien = ancien_noise(&noise, x, y, z);
                    assert_eq!(nouveau.to_bits(), ancien.to_bits(), "noise({x},{y},{z})");
                    let nouveau_f = noise.noise_with_fudge(x, y, z, 0.5, 0.25);
                    assert!(nouveau_f.is_finite());
                }
            }
        }
        let mut rs2 = LegacyRandomSource::new(7);
        let simplex = SimplexNoise::new(&mut rs2);
        for ix in -16..16 {
            for iy in -16..16 {
                let v2 = simplex.get_value_2d(ix as f64 * 0.13, iy as f64 * 0.17);
                let v3 = simplex.get_value_3d(
                    ix as f64 * 0.13,
                    iy as f64 * 0.17,
                    (ix - iy) as f64 * 0.11,
                );
                assert!(v2.is_finite() && v3.is_finite());
            }
        }
    }

    /// `wrap` avec chemin rapide : égalité bit à bit avec la formule complète
    /// sur les bornes sensibles, les grandes coordonnées et des valeurs
    /// aléatoires (y compris signe et NaN).
    #[test]
    fn wrap_rapide_identique_bit_a_bit() {
        fn ancien_wrap(v: f64) -> f64 {
            v - lfloor(v / 33554432.0 + 0.5) as f64 * 33554432.0
        }
        let edge = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            16_777_199.999,
            16_777_200.0,
            16_777_200.001,
            16_777_216.0,
            33_554_431.999,
            33_554_432.0,
            33_554_432.5,
            -16_777_199.999,
            -16_777_200.0,
            -16_777_200.001,
            -16_777_216.0,
            -33_554_432.0,
            -33_554_432.5,
            -33_554_433.0,
            67_108_864.0,
            -67_108_864.0,
            1.0e9,
            -1.0e9,
            1.0e15,
            -1.0e15,
            f64::NAN,
        ];
        for &v in &edge {
            let a = PerlinNoise::wrap(v);
            let b = ancien_wrap(v);
            if v.is_nan() {
                assert!(a.is_nan() && b.is_nan());
                assert_eq!(a.is_sign_negative(), b.is_sign_negative());
            } else {
                assert_eq!(a.to_bits(), b.to_bits(), "wrap({v})");
            }
        }
        let mut rs = XoroshiroRandomSource::from_seed(99);
        for _ in 0..20_000 {
            let scale = match rs.next_int_bounded(4) {
                0 => 1.0e4,
                1 => 6.0e7,
                2 => 1.0e12,
                _ => 1.0e17,
            };
            let v = (rs.next_double() * 2.0 - 1.0) * scale;
            assert_eq!(
                PerlinNoise::wrap(v).to_bits(),
                ancien_wrap(v).to_bits(),
                "wrap({v})"
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) :
    /// `cargo test --bin minecraft_rs --profile test bench_noise_wrap_rapide -- --ignored --nocapture`
    /// Compare `PerlinNoise::get_value` (5 octaves) avec l'ancien `wrap`
    /// complet contre le chemin rapide, sur 32 768 points de terrain ×8.
    #[test]
    #[ignore]
    fn bench_noise_wrap_rapide() {
        fn ancien_wrap(v: f64) -> f64 {
            v - lfloor(v / 33554432.0 + 0.5) as f64 * 33554432.0
        }
        fn ancien_get_value(noise: &PerlinNoise, x: f64, y: f64, z: f64) -> f64 {
            let mut d0 = 0.0;
            let mut d1 = noise.lowest_freq_input_factor;
            let mut d2 = noise.lowest_freq_value_factor;
            for (i, level) in noise.noise_levels.iter().enumerate() {
                if let Some(n) = level {
                    let d3 = n.noise(
                        ancien_wrap(x * d1),
                        ancien_wrap(y * d1),
                        ancien_wrap(z * d1),
                    );
                    d0 += noise.amplitudes[i] * d3 * d2;
                }
                d1 *= 2.0;
                d2 /= 2.0;
            }
            d0
        }
        let mut rs = LegacyRandomSource::new(12345);
        let noise = PerlinNoise::create_legacy(&mut rs, -3, &[1.0, 1.0, 1.0, 1.0, 1.0]);
        let mut points = Vec::with_capacity(32 * 16 * 64);
        for x in 0..32 {
            for y in 0..16 {
                for z in 0..64 {
                    points.push((
                        x as f64 * 4.37 + 0.5,
                        y as f64 * 8.11 + 64.0,
                        z as f64 * 4.37 + 0.25,
                    ));
                }
            }
        }
        let rounds = 8usize;
        let t0 = std::time::Instant::now();
        let mut a0 = 0.0f64;
        for _ in 0..rounds {
            for &(x, y, z) in &points {
                a0 += ancien_get_value(&noise, x, y, z);
            }
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        let mut a1 = 0.0f64;
        for _ in 0..rounds {
            for &(x, y, z) in &points {
                a1 += noise.get_value(x, y, z);
            }
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(a0.to_bits(), a1.to_bits());
        let n = (points.len() * rounds) as f64;
        println!(
            "[NOISE-WRAP] {:.0} échantillons : wrap complet {old_ms:.2} ms → chemin rapide {new_ms:.2} ms (×{:.2}, {:.1} → {:.1} ns/échantillon)",
            n,
            old_ms / new_ms.max(1e-6),
            old_ms * 1e6 / n,
            new_ms * 1e6 / n
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : 32 768 échantillons
    /// d'`ImprovedNoise` (grille 64×32×16, coordonnées fractionnaires), ×8
    /// répétitions, compare les gradients `int` reconvertis par coin à la
    /// table `GRADIENT_F64`.
    /// `cargo test --bin minecraft_rs --profile test bench_noise_gradients_f64 -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_noise_gradients_f64() {
        let mut rs = XoroshiroRandomSource::from_seed(1234);
        let noise = ImprovedNoise::new(&mut rs);
        let mut points = Vec::with_capacity(64 * 32 * 16);
        for x in 0..64 {
            for y in 0..32 {
                for z in 0..16 {
                    points.push((
                        x as f64 * 0.173 + 0.37,
                        y as f64 * 0.211 - 0.19,
                        z as f64 * 0.193 + 0.53,
                    ));
                }
            }
        }
        let rounds = 8usize;
        let t0 = std::time::Instant::now();
        let mut acc_old = 0.0f64;
        for _ in 0..rounds {
            for &(x, y, z) in &points {
                acc_old += ancien_noise(&noise, x, y, z);
            }
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        let mut acc_new = 0.0f64;
        for _ in 0..rounds {
            for &(x, y, z) in &points {
                acc_new += noise.noise(x, y, z);
            }
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(acc_old.to_bits(), acc_new.to_bits());
        let n = (points.len() * rounds) as f64;
        println!(
            "[NOISE-GRAD] {:.0} échantillons : gradients int {old_ms:.2} ms → GRADIENT_F64 {new_ms:.2} ms (×{:.2}, {:.1} → {:.1} ns/échantillon)",
            n,
            old_ms / new_ms.max(1e-6),
            old_ms * 1e6 / n,
            new_ms * 1e6 / n
        );
    }
}
