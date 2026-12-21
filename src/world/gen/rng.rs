//! Port fidèle de l'aléa Vanilla 1.20.1 (moteur de densité).
//!
//! Sources décompilées de référence (`/home/eliott/mcp_reborn/src/main/java/net/minecraft/`) :
//! - `world/level/levelgen/RandomSupport.java`
//! - `world/level/levelgen/Xoroshiro128PlusPlus.java`
//! - `world/level/levelgen/XoroshiroRandomSource.java`
//! - `world/level/levelgen/BitRandomSource.java`
//! - `world/level/levelgen/LegacyRandomSource.java`
//! - `util/Mth.java` (`getSeed`)
//!
//! Toutes les opérations 64 bits sont faites en `u64` avec wrapping/rotations
//! explicites pour reproduire les opérations Java non signées.

/// `RandomSupport.GOLDEN_RATIO_64` (-7046029254386353131L).
pub const GOLDEN_RATIO_64: u64 = 0x9E37_79B9_7F4A_7C15;
/// `RandomSupport.SILVER_RATIO_64` (7640891576956012809L).
pub const SILVER_RATIO_64: u64 = 0x6A09_E667_F3BC_C909;

/// `RandomSupport.mixStafford13` (splitmix64 finalizer).
pub fn mix_stafford13(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9); // -4658895280553007687L
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB); // -7723592293110705685L
    x ^ (x >> 31)
}

/// `RandomSupport.upgradeSeedTo128bit` : renvoie `(seedLo, seedHi)`.
pub fn upgrade_seed_to_128bit(seed: i64) -> (u64, u64) {
    let i = (seed as u64) ^ SILVER_RATIO_64;
    let j = i.wrapping_add(GOLDEN_RATIO_64);
    (mix_stafford13(i), mix_stafford13(j))
}

/// `Mth.getSeed(int, int, int)` — utilisé par `PositionalRandomFactory.at`.
pub fn mth_get_seed(x: i32, y: i32, z: i32) -> u64 {
    // (long)(x * 3129871) : la multiplication est faite en int (32 bits) puis sign-extendue.
    let a = x.wrapping_mul(3129871) as i64;
    let b = (z as i64).wrapping_mul(116129781);
    let c = y as i64;
    let i = a ^ b ^ c;
    let i = i
        .wrapping_mul(i)
        .wrapping_mul(42317861)
        .wrapping_add(i.wrapping_mul(11));
    (i >> 16) as u64
}

// ─────────────────────────────────────────────────────────────────────────────
// MD5 (nécessaire à `RandomSupport.seedFromHashOf`)
// Implémenté localement (RFC 1321) pour éviter toute dépendance nouvelle.
// ─────────────────────────────────────────────────────────────────────────────

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const MD5_K: [u32; 64] = [
    0xd76a_a478,
    0xe8c7_b756,
    0x2420_70db,
    0xc1bd_ceee,
    0xf57c_0faf,
    0x4787_c62a,
    0xa830_4613,
    0xfd46_9501,
    0x6980_98d8,
    0x8b44_f7af,
    0xffff_5bb1,
    0x895c_d7be,
    0x6b90_1122,
    0xfd98_7193,
    0xa679_438e,
    0x49b4_0821,
    0xf61e_2562,
    0xc040_b340,
    0x265e_5a51,
    0xe9b6_c7aa,
    0xd62f_105d,
    0x0244_1453,
    0xd8a1_e681,
    0xe7d3_fbc8,
    0x21e1_cde6,
    0xc337_07d6,
    0xf4d5_0d87,
    0x455a_14ed,
    0xa9e3_e905,
    0xfcef_a3f8,
    0x676f_02d9,
    0x8d2a_4c8a,
    0xfffa_3942,
    0x8771_f681,
    0x6d9d_6122,
    0xfde5_380c,
    0xa4be_ea44,
    0x4bde_cfa9,
    0xf6bb_4b60,
    0xbebf_bc70,
    0x289b_7ec6,
    0xeaa1_27fa,
    0xd4ef_3085,
    0x0488_1d05,
    0xd9d4_d039,
    0xe6db_99e5,
    0x1fa2_7cf8,
    0xc4ac_5665,
    0xf429_2244,
    0x432a_ff97,
    0xab94_23a7,
    0xfc93_a039,
    0x655b_59c3,
    0x8f0c_cc92,
    0xffef_f47d,
    0x8584_5dd1,
    0x6fa8_7e4f,
    0xfe2c_e6e0,
    0xa301_4314,
    0x4e08_11a1,
    0xf753_7e82,
    0xbd3a_f235,
    0x2ad7_d2bb,
    0xeb86_d391,
];

/// MD5 (RFC 1321) — renvoie le digest 16 octets.
pub fn md5(input: &[u8]) -> [u8; 16] {
    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    // message + padding : 0x80 puis zéros jusqu'à ≡ 56 (mod 64), puis longueur en bits LE.
    let mut data = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in data.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(MD5_K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(MD5_S[i]));
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

/// `RandomSupport.seedFromHashOf` : MD5 de la chaîne UTF-8, deux longs big-endian.
pub fn seed_from_hash_of(name: &str) -> (u64, u64) {
    let digest = md5(name.as_bytes());
    let mut lo = [0u8; 8];
    let mut hi = [0u8; 8];
    lo.copy_from_slice(&digest[0..8]);
    hi.copy_from_slice(&digest[8..16]);
    (u64::from_be_bytes(lo), u64::from_be_bytes(hi))
}

/// Constantes de tour de SHA-256 (FIPS 180-4).
const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// SHA-256 (FIPS 180-4) — nécessaire à `BiomeManager.obfuscateSeed`
/// (`Hashing.sha256().hashLong(seed).asLong()`), sans dépendance externe.
pub fn sha256(input: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    // message + padding : 0x80 puis zéros jusqu'à ≡ 56 (mod 64), puis longueur en bits BE.
    let mut data = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in data.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            *slot = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(v);
        }
    }

    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// `BiomeManager.obfuscateSeed` : `Hashing.sha256().hashLong(seed).asLong()`.
///
/// Guava écrit le `long` en petit-boutiste (`Hasher.putLong`) et lit les 8
/// premiers octets du digest en grand-boutiste (`HashCode.asLong`).
pub fn obfuscate_seed(seed: i64) -> i64 {
    let digest = sha256(&seed.to_le_bytes());
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[0..8]);
    i64::from_be_bytes(first)
}

// ─────────────────────────────────────────────────────────────────────────────
// Xoroshiro128PlusPlus
// ─────────────────────────────────────────────────────────────────────────────

/// `Xoroshiro128PlusPlus` — état 128 bits.
#[derive(Clone, Debug)]
pub struct Xoroshiro128PlusPlus {
    seed_lo: u64,
    seed_hi: u64,
}

impl Xoroshiro128PlusPlus {
    pub fn new(seed_lo: u64, seed_hi: u64) -> Self {
        if (seed_lo | seed_hi) == 0 {
            Self {
                seed_lo: GOLDEN_RATIO_64,
                seed_hi: SILVER_RATIO_64,
            }
        } else {
            Self { seed_lo, seed_hi }
        }
    }

    /// `Xoroshiro128PlusPlus.nextLong()` — rendu en `u64` (mêmes bits que le `long` Java).
    pub fn next_long(&mut self) -> u64 {
        let i = self.seed_lo;
        let j = self.seed_hi;
        let k = i.wrapping_add(j).rotate_left(17).wrapping_add(i);
        let j = j ^ i;
        self.seed_lo = i.rotate_left(49) ^ j ^ (j << 21);
        self.seed_hi = j.rotate_left(28);
        k
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Sources aléatoires
// ─────────────────────────────────────────────────────────────────────────────

/// Sous-ensemble de `RandomSource` utilisé par les bruits (`nextDouble`,
/// `nextInt(bound)`, `nextBoolean`, `consumeCount`).
pub trait RandomSourceLike {
    fn next_double(&mut self) -> f64;
    fn next_int_bounded(&mut self, bound: i32) -> i32;
    fn consume_count(&mut self, count: u32);
    /// `BitRandomSource.nextBoolean()`.
    fn next_boolean(&mut self) -> bool;
}

/// `RandomSource.forkPositional()` : fabrique positionnelle dérivée de la
/// source (consomme un `nextLong` pour Legacy, deux pour Xoroshiro).
pub trait RngLike: RandomSourceLike {
    fn fork_positional(&mut self) -> PositionalFactory;
}

/// `XoroshiroRandomSource` (1.20.1).
#[derive(Clone, Debug)]
pub struct XoroshiroRandomSource {
    rng: Xoroshiro128PlusPlus,
    /// `GaussianGenerator` (cache de la seconde gaussienne, comme Java).
    gaussian: Option<f64>,
}

/// `(double)1.110223E-16F` = 2^-53 exactement (comme Vanilla).
const DOUBLE_UNIT: f64 = 1.0 / 9007199254740992.0; // 2^-53

impl XoroshiroRandomSource {
    pub fn from_seed(seed: i64) -> Self {
        let (lo, hi) = upgrade_seed_to_128bit(seed);
        Self {
            rng: Xoroshiro128PlusPlus::new(lo, hi),
            gaussian: None,
        }
    }

    pub fn new(seed_lo: u64, seed_hi: u64) -> Self {
        Self {
            rng: Xoroshiro128PlusPlus::new(seed_lo, seed_hi),
            gaussian: None,
        }
    }

    /// `GaussianGenerator.next()` sur `XoroshiroRandomSource.nextDouble()`.
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(value) = self.gaussian.take() {
            return value;
        }
        loop {
            let x = 2.0 * self.next_double() - 1.0;
            let y = 2.0 * self.next_double() - 1.0;
            let s = x * x + y * y;
            if s < 1.0 && s != 0.0 {
                let f = (-2.0 * s.ln() / s).sqrt();
                self.gaussian = Some(y * f);
                return x * f;
            }
        }
    }

    /// `GaussianGenerator.next()` sur `BitRandomSource.nextDouble()`
    /// (`next(26)`/`next(27)` : bits de poids fort du `nextLong`).
    pub fn next_gaussian_bit(&mut self) -> f64 {
        if let Some(value) = self.gaussian.take() {
            return value;
        }
        loop {
            let i = self.next_top_bits(26) as i64;
            let j = self.next_top_bits(27) as i64;
            let k = (i << 27).wrapping_add(j) as u64;
            let x = 2.0 * (k as f64 * DOUBLE_UNIT) - 1.0;
            let i = self.next_top_bits(26) as i64;
            let j = self.next_top_bits(27) as i64;
            let k = (i << 27).wrapping_add(j) as u64;
            let y = 2.0 * (k as f64 * DOUBLE_UNIT) - 1.0;
            let s = x * x + y * y;
            if s < 1.0 && s != 0.0 {
                let f = (-2.0 * s.ln() / s).sqrt();
                self.gaussian = Some(y * f);
                return x * f;
            }
        }
    }

    pub fn next_long(&mut self) -> u64 {
        self.rng.next_long()
    }

    /// `(int) nextLong()`.
    pub fn next_int(&mut self) -> i32 {
        self.rng.next_long() as i32
    }

    /// `XoroshiroRandomSource.nextInt(int)` — multiplication 32×32 → 64, cf. source Java.
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "Bound must be positive");
        let mut i = self.next_int() as u32 as u64;
        let mut j = i.wrapping_mul(bound as u64);
        let mut k = j & 0xFFFF_FFFF;
        if k < bound as u64 {
            // Integer.remainderUnsigned(~bound + 1, bound) == 2^32 % bound
            let l = (1u64 << 32) % bound as u64;
            while k < l {
                i = self.next_int() as u32 as u64;
                j = i.wrapping_mul(bound as u64);
                k = j & 0xFFFF_FFFF;
            }
        }
        (j >> 32) as i32
    }

    fn next_bits(&mut self, bits: u32) -> u64 {
        self.rng.next_long() >> (64 - bits)
    }

    /// `WorldgenRandom.next(int bits)` sur une source Xoroshiro :
    /// `nextLong() >>> (64 - bits)`.
    pub fn next_top_bits(&mut self, bits: u32) -> u64 {
        self.next_bits(bits)
    }

    pub fn next_double(&mut self) -> f64 {
        self.next_bits(53) as f64 * DOUBLE_UNIT
    }

    /// `BitRandomSource.nextFloat()` : `(float)next(24) * 5.9604645E-8F`.
    pub fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * 5.9604645e-8f32
    }

    /// `BitRandomSource.nextBoolean()` : `next(1) != 0`.
    pub fn next_boolean(&mut self) -> bool {
        self.next_bits(1) != 0
    }

    /// `forkPositional()` : consomme deux `nextLong` et renvoie la fabrique positionnelle.
    pub fn fork_positional(&mut self) -> PositionalRandomFactory {
        PositionalRandomFactory {
            seed_lo: self.rng.next_long(),
            seed_hi: self.rng.next_long(),
        }
    }
}

impl RandomSourceLike for XoroshiroRandomSource {
    fn next_double(&mut self) -> f64 {
        XoroshiroRandomSource::next_double(self)
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        XoroshiroRandomSource::next_int_bounded(self, bound)
    }
    /// `XoroshiroRandomSource.consumeCount` = `count` × `nextLong`.
    fn consume_count(&mut self, count: u32) {
        for _ in 0..count {
            self.rng.next_long();
        }
    }
    fn next_boolean(&mut self) -> bool {
        XoroshiroRandomSource::next_boolean(self)
    }
}

impl RngLike for XoroshiroRandomSource {
    fn fork_positional(&mut self) -> PositionalFactory {
        PositionalFactory::Xoroshiro(XoroshiroRandomSource::fork_positional(self))
    }
}

/// `XoroshiroRandomSource.XoroshiroPositionalRandomFactory`.
#[derive(Clone, Copy, Debug)]
pub struct PositionalRandomFactory {
    seed_lo: u64,
    seed_hi: u64,
}

impl PositionalRandomFactory {
    pub fn from_hash_of(&self, name: &str) -> XoroshiroRandomSource {
        let (lo, hi) = seed_from_hash_of(name);
        XoroshiroRandomSource::new(lo ^ self.seed_lo, hi ^ self.seed_hi)
    }

    /// `PositionalRandomFactory.at(x, y, z)` (Mth.getSeed + xor).
    pub fn at(&self, x: i32, y: i32, z: i32) -> XoroshiroRandomSource {
        let s = mth_get_seed(x, y, z);
        XoroshiroRandomSource::new(s ^ self.seed_lo, self.seed_hi)
    }
}

/// `LegacyRandomSource.LegacyPositionalRandomFactory` :
/// `at(x,y,z)` = `new LegacyRandomSource(Mth.getSeed(x,y,z) ^ seed)`,
/// `fromHashOf(name)` = `new LegacyRandomSource(name.hashCode() ^ seed)`.
#[derive(Clone, Copy, Debug)]
pub struct LegacyPositionalRandomFactory {
    seed: i64,
}

impl LegacyPositionalRandomFactory {
    pub fn new(seed: i64) -> Self {
        Self { seed }
    }

    /// `RandomSource.create(world_seed).forkPositional()`.
    ///
    /// Vanilla ne transmet **pas** la graine du monde telle quelle : `forkPositional`
    /// appelle `nextLong()` (deux `next(32)` du LCG), et c'est ce tirage qui
    /// devient la graine de la fabrique (`LegacyRandomSource.forkPositional`).
    /// L'oublier décale tout le `CappedProcessor` des ruines océaniques et le
    /// toit effondré des pyramides du désert.
    pub fn from_world_seed(seed: i64) -> Self {
        LegacyRandomSource::new(seed).fork_positional()
    }

    pub fn seed(&self) -> i64 {
        self.seed
    }

    /// `fromHashOf` (Legacy) : `String.hashCode()` **et non** MD5.
    pub fn from_hash_of(&self, name: &str) -> LegacyRandomSource {
        LegacyRandomSource::new((crate::saves::java_hash_code(name) as i64) ^ self.seed)
    }

    pub fn at(&self, x: i32, y: i32, z: i32) -> LegacyRandomSource {
        LegacyRandomSource::new((mth_get_seed(x, y, z) as i64) ^ self.seed)
    }
}

/// `RandomSource` 1.20.1 unifié : Xoroshiro (défaut) ou Legacy
/// (`legacy_random_source: true` du Nether — cf. `RandomState`).
#[derive(Clone, Debug)]
pub enum RandomSource {
    Xoroshiro(XoroshiroRandomSource),
    Legacy(LegacyRandomSource),
}

impl RandomSource {
    /// Source fraîche de `RandomState.random` avant `forkPositional`.
    pub fn from_seed(seed: i64, legacy: bool) -> Self {
        if legacy {
            RandomSource::Legacy(LegacyRandomSource::new(seed))
        } else {
            RandomSource::Xoroshiro(XoroshiroRandomSource::from_seed(seed))
        }
    }

    pub fn next_int(&mut self) -> i32 {
        match self {
            RandomSource::Xoroshiro(r) => r.next_int(),
            RandomSource::Legacy(r) => r.next_int(),
        }
    }

    pub fn next_long(&mut self) -> i64 {
        match self {
            RandomSource::Xoroshiro(r) => r.next_long() as i64,
            RandomSource::Legacy(r) => r.next_long() as i64,
        }
    }

    pub fn next_float(&mut self) -> f32 {
        match self {
            RandomSource::Xoroshiro(r) => r.next_float(),
            RandomSource::Legacy(r) => r.next_float(),
        }
    }

    pub fn next_double(&mut self) -> f64 {
        match self {
            RandomSource::Xoroshiro(r) => r.next_double(),
            RandomSource::Legacy(r) => r.next_double(),
        }
    }

    pub fn next_boolean(&mut self) -> bool {
        match self {
            RandomSource::Xoroshiro(r) => r.next_boolean(),
            RandomSource::Legacy(r) => r.next_boolean(),
        }
    }

    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        match self {
            RandomSource::Xoroshiro(r) => r.next_int_bounded(bound),
            RandomSource::Legacy(r) => r.next_int_bounded(bound),
        }
    }
}

impl RandomSourceLike for RandomSource {
    fn next_double(&mut self) -> f64 {
        RandomSource::next_double(self)
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        RandomSource::next_int_bounded(self, bound)
    }
    fn consume_count(&mut self, count: u32) {
        match self {
            RandomSource::Xoroshiro(r) => r.consume_count(count),
            RandomSource::Legacy(r) => r.consume_count(count),
        }
    }
    fn next_boolean(&mut self) -> bool {
        RandomSource::next_boolean(self)
    }
}

impl RngLike for RandomSource {
    fn fork_positional(&mut self) -> PositionalFactory {
        match self {
            RandomSource::Xoroshiro(r) => PositionalFactory::Xoroshiro(r.fork_positional()),
            RandomSource::Legacy(r) => {
                PositionalFactory::Legacy(LegacyPositionalRandomFactory::new(r.next_long() as i64))
            }
        }
    }
}

/// Fabrique positionnelle unifiée (`RandomState.random` : Xoroshiro pour
/// l'Overworld, Legacy pour le Nether).
#[derive(Clone, Debug)]
pub enum PositionalFactory {
    Xoroshiro(PositionalRandomFactory),
    Legacy(LegacyPositionalRandomFactory),
}

impl PositionalFactory {
    /// `PositionalRandomFactory.fromHashOf(name)`.
    pub fn from_hash_of(&self, name: &str) -> RandomSource {
        match self {
            PositionalFactory::Xoroshiro(f) => RandomSource::Xoroshiro(f.from_hash_of(name)),
            PositionalFactory::Legacy(f) => RandomSource::Legacy(f.from_hash_of(name)),
        }
    }

    /// `PositionalRandomFactory.at(x, y, z)`.
    pub fn at(&self, x: i32, y: i32, z: i32) -> RandomSource {
        match self {
            PositionalFactory::Xoroshiro(f) => RandomSource::Xoroshiro(f.at(x, y, z)),
            PositionalFactory::Legacy(f) => RandomSource::Legacy(f.at(x, y, z)),
        }
    }

    /// `RandomState.random` = `newInstance(seed).forkPositional()`.
    pub fn from_seed(seed: i64, legacy: bool) -> Self {
        let mut src = RandomSource::from_seed(seed, legacy);
        src.fork_positional()
    }

    /// Vrai si la fabrique est Legacy (diagnostics/tests).
    pub fn is_legacy(&self) -> bool {
        matches!(self, PositionalFactory::Legacy(_))
    }
}

/// `LegacyRandomSource` (LCG 48 bits) — utilisé par `end_islands` et le mode legacy.
#[derive(Clone, Debug)]
pub struct LegacyRandomSource {
    seed: u64,
    /// `GaussianGenerator` (cache de la seconde gaussienne, comme Java).
    gaussian: Option<f64>,
}
const LEGACY_MULTIPLIER: u64 = 25214903917;
const LEGACY_INCREMENT: u64 = 11;
const LEGACY_MASK: u64 = 281474976710655; // 2^48 - 1

impl LegacyRandomSource {
    pub fn new(seed: i64) -> Self {
        let mut s = Self {
            seed: 0,
            gaussian: None,
        };
        s.set_seed(seed);
        s
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.seed = ((seed as u64) ^ LEGACY_MULTIPLIER) & LEGACY_MASK;
        self.gaussian = None;
    }
    /// `LegacyRandomSource.next(bits)`.
    fn next(&mut self, bits: u32) -> i32 {
        let i = self.seed;
        let j = i
            .wrapping_mul(LEGACY_MULTIPLIER)
            .wrapping_add(LEGACY_INCREMENT)
            & LEGACY_MASK;
        self.seed = j;
        (j >> (48 - bits)) as i32
    }

    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `BitRandomSource.nextInt(int)`.
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "Bound must be positive");
        if bound & (bound - 1) == 0 {
            return ((bound as i64) * (self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let i = self.next(31);
            let j = i % bound;
            // Reproduit le dépassement int Java : (i - j + (bound - 1)) < 0
            let v = i as i64 - j as i64 + bound as i64 - 1;
            if (v as i32) >= 0 {
                return j;
            }
        }
    }

    pub fn next_long(&mut self) -> u64 {
        let i = self.next(32) as i64;
        let j = self.next(32) as i64;
        ((i << 32).wrapping_add(j)) as u64
    }

    pub fn next_double(&mut self) -> f64 {
        let i = self.next(26) as i64;
        let j = self.next(27) as i64;
        let k = (i << 27).wrapping_add(j) as u64;
        (k as f64) * DOUBLE_UNIT
    }

    /// `GaussianGenerator.next()` sur `nextDouble()`.
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(value) = self.gaussian.take() {
            return value;
        }
        loop {
            let x = 2.0 * self.next_double() - 1.0;
            let y = 2.0 * self.next_double() - 1.0;
            let s = x * x + y * y;
            if s < 1.0 && s != 0.0 {
                let f = (-2.0 * s.ln() / s).sqrt();
                self.gaussian = Some(y * f);
                return x * f;
            }
        }
    }

    /// `BitRandomSource.nextFloat()` : `next(24) * 5.9604645E-8F`.
    pub fn next_float(&mut self) -> f32 {
        (self.next(24) as f32) * 5.9604645e-8f32
    }

    /// `BitRandomSource.nextBoolean()` : `next(1) != 0`.
    pub fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    /// `RandomSource.consumeCount` par défaut : `count` × `nextInt()`.
    pub fn consume_count(&mut self, count: u32) {
        for _ in 0..count {
            self.next_int();
        }
    }

    /// `RandomSource.forkPositional()` (Legacy) :
    /// `LegacyPositionalRandomFactory(nextLong())`.
    pub fn fork_positional(&mut self) -> LegacyPositionalRandomFactory {
        LegacyPositionalRandomFactory::new(self.next_long() as i64)
    }
}

impl RandomSourceLike for LegacyRandomSource {
    fn next_double(&mut self) -> f64 {
        LegacyRandomSource::next_double(self)
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        LegacyRandomSource::next_int_bounded(self, bound)
    }
    fn consume_count(&mut self, count: u32) {
        LegacyRandomSource::consume_count(self, count)
    }
    fn next_boolean(&mut self) -> bool {
        LegacyRandomSource::next_boolean(self)
    }
}

impl RngLike for LegacyRandomSource {
    fn fork_positional(&mut self) -> PositionalFactory {
        PositionalFactory::Legacy(LegacyRandomSource::fork_positional(self))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// `RandomSource` unifié (carvers/décorations, P2d)
// ─────────────────────────────────────────────────────────────────────────────

/// `RandomSource` 1.20.1 : Xoroshiro pour la décoration (`WorldgenRandom` +
/// `XoroshiroRandomSource`), Legacy pour `RandomSource.create(long)` (carvers,
/// tunnels, `createTunnel` récursif) et `legacy_random_source`.
#[derive(Clone, Debug)]
pub enum Rng {
    Xoroshiro(XoroshiroRandomSource),
    Legacy(LegacyRandomSource),
    /// `WorldgenRandom(new XoroshiroRandomSource(seed))` : la source Xoroshiro
    /// est enveloppée dans l'API `BitRandomSource` (`next(bits)` = bits de
    /// poids fort du `nextLong`), c'est l'aléa des **placements** Vanilla
    /// (`applyBiomeDecoration` → structures et features). Diffère de
    /// [`Rng::Xoroshiro`] (API native de `XoroshiroRandomSource`, bits de
    /// poids faible pour `nextInt`).
    Worldgen(XoroshiroRandomSource),
}

impl Rng {
    /// `WorldgenRandom.setFeatureSeed(seed, index, step)` puis création de la
    /// source Xoroshiro (`decorationSeed + index + 10000 * step`).
    pub fn xoroshiro_seed(seed: i64) -> Self {
        Rng::Xoroshiro(XoroshiroRandomSource::from_seed(seed))
    }

    /// `new WorldgenRandom(new XoroshiroRandomSource(seed))` : sémantique
    /// `BitRandomSource` sur la source Xoroshiro (placements).
    pub fn worldgen_seed(seed: i64) -> Self {
        Rng::Worldgen(XoroshiroRandomSource::from_seed(seed))
    }

    /// `RandomSource.create(long)` = `new LegacyRandomSource(seed)`.
    pub fn legacy_seed(seed: i64) -> Self {
        Rng::Legacy(LegacyRandomSource::new(seed))
    }

    /// `RandomSource.create(seed).forkPositional().at(x, y, z)` (Legacy).
    ///
    /// La fabrique doit d'abord consommer le `nextLong()` de `forkPositional`
    /// (cf. [`LegacyPositionalRandomFactory::from_world_seed`]) : XOR direct
    /// avec la graine du monde est le bug historique, pas Vanilla.
    pub fn legacy_positional_at(seed: i64, x: i32, y: i32, z: i32) -> Self {
        Rng::Legacy(LegacyPositionalRandomFactory::from_world_seed(seed).at(x, y, z))
    }

    /// `WorldgenRandom.setLargeFeatureSeed(seed, x, z)`.
    pub fn set_large_feature_seed(&mut self, seed: i64, x: i32, z: i32) {
        self.set_seed(seed);
        let i = self.next_long();
        let j = self.next_long();
        let k = (x as i64).wrapping_mul(i) ^ (z as i64).wrapping_mul(j) ^ seed;
        self.set_seed(k);
    }

    /// `WorldgenRandom.setLargeFeatureWithSalt(seed, x, z, salt)`.
    pub fn set_large_feature_with_salt(&mut self, seed: i64, x: i32, z: i32, salt: i32) {
        let i = (x as i64)
            .wrapping_mul(341873128712)
            .wrapping_add((z as i64).wrapping_mul(132897987541))
            .wrapping_add(seed)
            .wrapping_add(salt as i64);
        self.set_seed(i);
    }

    pub fn next_int(&mut self) -> i32 {
        match self {
            Rng::Xoroshiro(r) => r.next_int(),
            Rng::Legacy(r) => r.next_int(),
            // `BitRandomSource.nextInt()` = `next(32)`.
            Rng::Worldgen(r) => r.next_top_bits(32) as i32,
        }
    }

    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        match self {
            Rng::Xoroshiro(r) => r.next_int_bounded(bound),
            Rng::Legacy(r) => r.next_int_bounded(bound),
            // `BitRandomSource.nextInt(bound)` (bits de poids fort).
            Rng::Worldgen(r) => {
                assert!(bound > 0, "Bound must be positive");
                if bound & (bound - 1) == 0 {
                    return ((bound as i64) * (r.next_top_bits(31) as i64) >> 31) as i32;
                }
                loop {
                    let i = r.next_top_bits(31) as i32;
                    let j = i % bound;
                    let v = i as i64 - j as i64 + bound as i64 - 1;
                    if (v as i32) >= 0 {
                        return j;
                    }
                }
            }
        }
    }

    pub fn next_long(&mut self) -> i64 {
        match self {
            Rng::Xoroshiro(r) => r.next_long() as i64,
            Rng::Legacy(r) => r.next_long() as i64,
            // `BitRandomSource.nextLong()` = deux `next(32)` **signés** :
            // `long k = (long)(int)next(32) << 32; return k + (long)(int)next(32);`
            // (les deux moitiés sont des `int` Java, donc étendues en signe).
            Rng::Worldgen(r) => {
                let i = r.next_top_bits(32) as u32 as i32 as i64;
                let j = r.next_top_bits(32) as u32 as i32 as i64;
                ((i << 32).wrapping_add(j)) as i64
            }
        }
    }

    pub fn next_float(&mut self) -> f32 {
        match self {
            Rng::Xoroshiro(r) => r.next_float(),
            Rng::Legacy(r) => r.next_float(),
            Rng::Worldgen(r) => (r.next_top_bits(24) as f32) * 5.9604645e-8f32,
        }
    }

    pub fn next_double(&mut self) -> f64 {
        match self {
            Rng::Xoroshiro(r) => r.next_double(),
            Rng::Legacy(r) => r.next_double(),
            Rng::Worldgen(r) => {
                let i = r.next_top_bits(26) as i64;
                let j = r.next_top_bits(27) as i64;
                let k = ((i << 27).wrapping_add(j)) as u64;
                (k as f64) * DOUBLE_UNIT
            }
        }
    }

    pub fn next_boolean(&mut self) -> bool {
        match self {
            Rng::Xoroshiro(r) => r.next_boolean(),
            Rng::Legacy(r) => r.next_boolean(),
            Rng::Worldgen(r) => r.next_top_bits(1) != 0,
        }
    }

    /// `Random.nextGaussian()` (cache par source, comme `GaussianGenerator`).
    pub fn next_gaussian(&mut self) -> f64 {
        match self {
            Rng::Xoroshiro(r) => r.next_gaussian(),
            Rng::Legacy(r) => r.next_gaussian(),
            Rng::Worldgen(r) => r.next_gaussian_bit(),
        }
    }

    /// `RandomSource.setSeed(long)` (Xoroshiro : re-seed via `upgradeSeedTo128bit`).
    pub fn set_seed(&mut self, seed: i64) {
        match self {
            Rng::Xoroshiro(r) => *r = XoroshiroRandomSource::from_seed(seed),
            Rng::Legacy(r) => r.set_seed(seed),
            Rng::Worldgen(r) => *r = XoroshiroRandomSource::from_seed(seed),
        }
    }
}

/// `Mth.randomBetweenInclusive(random, min, max)`.
pub fn random_between_inclusive(rng: &mut Rng, min: i32, max: i32) -> i32 {
    if max <= min {
        return min;
    }
    min + rng.next_int_bounded(max - min + 1)
}

/// `Mth.randomBetween(random, min, max)` (f32).
pub fn random_between(rng: &mut Rng, min: f32, max: f32) -> f32 {
    min + rng.next_float() * (max - min)
}

/// `Mth.nextInt(random, min, max)`.
pub fn next_int_between(rng: &mut Rng, min: i32, max: i32) -> i32 {
    if max <= min {
        return min;
    }
    min + rng.next_int_bounded(max - min + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAVA_MULTIPLIER: u64 = 25214903917;
    const JAVA_INCREMENT: u64 = 11;
    const JAVA_MASK: u64 = (1 << 48) - 1;

    /// Implémentation **indépendante** de `LegacyRandomSource` (LCG Java) pour
    /// servir d'oracle dans les tests : ne réutilise aucune fonction de
    /// [`LegacyRandomSource`], seulement les constantes de `java.util.Random`.
    struct JavaLegacy {
        seed: u64,
    }

    impl JavaLegacy {
        fn new(seed: i64) -> Self {
            Self {
                seed: ((seed as u64) ^ JAVA_MULTIPLIER) & JAVA_MASK,
            }
        }

        fn next(&mut self, bits: u32) -> i32 {
            self.seed = self
                .seed
                .wrapping_mul(JAVA_MULTIPLIER)
                .wrapping_add(JAVA_INCREMENT)
                & JAVA_MASK;
            (self.seed >> (48 - bits)) as i32
        }

        fn next_int(&mut self) -> i32 {
            self.next(32)
        }

        fn next_long(&mut self) -> i64 {
            let hi = self.next(32) as i64;
            let lo = self.next(32) as i64;
            (hi << 32).wrapping_add(lo)
        }

        fn next_float(&mut self) -> f32 {
            (self.next(24) as f32) * 5.9604645e-8f32
        }
    }

    /// `RandomSource.create(seed).forkPositional()` : `nextLong()` d'abord.
    fn java_factory_seed(seed: i64) -> i64 {
        JavaLegacy::new(seed).next_long()
    }

    /// Réplique indépendante de `Mth.getSeed` (arithmétique `int`/`long` Java).
    fn java_mth_get_seed(x: i32, y: i32, z: i32) -> i64 {
        let a = x.wrapping_mul(3129871) as i64;
        let i = a ^ (z as i64).wrapping_mul(116129781) ^ (y as i64);
        i.wrapping_mul(i)
            .wrapping_mul(42317861)
            .wrapping_add(i.wrapping_mul(11))
            >> 16
    }

    /// **Golden Java** : `RandomSource.create(42).forkPositional().at(10, 64, -3)`.
    ///
    /// Graine de fabrique `-5025562857975149833`, graine du `at` `5025553409939195079`,
    /// premier `nextInt` `892943640`, `nextFloat` suivant `0.11955398…`.
    #[test]
    fn legacy_positional_factory_consumes_fork_next_long() {
        let seed = 42i64;
        let (x, y, z) = (10, 64, -3);
        let factory_seed = java_factory_seed(seed);
        assert_eq!(factory_seed, -5025562857975149833);

        let expected_at = factory_seed ^ java_mth_get_seed(x, y, z);
        assert_eq!(expected_at, 5025553409939195079);
        assert_eq!(
            LegacyPositionalRandomFactory::from_world_seed(seed).seed(),
            factory_seed
        );
        assert_eq!(
            LegacyPositionalRandomFactory::from_world_seed(seed)
                .at(x, y, z)
                .next_int(),
            892943640
        );

        let mut expected = JavaLegacy::new(expected_at);
        assert_eq!(expected.next_int(), 892943640);
        assert!((expected.next_float() - 0.119_553_98).abs() < 1e-6);
    }

    /// `Rng::legacy_positional_at` = `create(seed).forkPositional().at(...)` et
    /// **pas** `LegacyRandomSource(Mth.getSeed ^ seed)` (bug historique).
    #[test]
    fn legacy_positional_at_matches_fork_positional() {
        for (x, y, z) in [(0, 0, 0), (10, 64, -3), (100, 50, -200)] {
            let expected_at = java_factory_seed(42) ^ java_mth_get_seed(x, y, z);
            let mut expected = JavaLegacy::new(expected_at);
            let mut actual = Rng::legacy_positional_at(42, x, y, z);
            for i in 0..8 {
                assert_eq!(
                    actual.next_int(),
                    expected.next_int(),
                    "next_int #{i} at ({x},{y},{z})"
                );
            }
            let old_seed = 42i64 ^ java_mth_get_seed(x, y, z);
            assert_ne!(expected_at, old_seed, "l'ancien XOR direct diffère");
        }
    }

    /// `fromHashOf` Legacy reste `String.hashCode() ^ seed` de la **fabrique**
    /// (déjà dérivée par `forkPositional`).
    #[test]
    fn legacy_from_hash_of_uses_factory_seed() {
        let factory = LegacyPositionalRandomFactory::from_world_seed(42);
        let expected =
            (crate::saves::java_hash_code("minecraft:aquifer") as i64) ^ java_factory_seed(42);
        let mut random = factory.from_hash_of("minecraft:aquifer");
        let mut oracle = JavaLegacy::new(expected);
        for _ in 0..4 {
            assert_eq!(random.next_int(), oracle.next_int());
        }
    }

    /// `WorldgenRandom(new XoroshiroRandomSource(seed))` : oracle Java
    /// (`RngOracle.java`, méthodes de `BitRandomSource` sur la source
    /// Xoroshiro — aléa P2d des features/placements).
    #[test]
    fn worldgen_random_matches_java_oracle() {
        let check = |rng: &mut Rng, label: &str, int: i32, b1000: i32, long: i64, fbits: u32, dbits: u64, boolean: bool| {
            assert_eq!(rng.next_int(), int, "{label} nextInt");
            assert_eq!(rng.next_int_bounded(1000), b1000, "{label} nextInt(1000)");
            assert_eq!(rng.next_long(), long, "{label} nextLong");
            assert_eq!(rng.next_float().to_bits(), fbits, "{label} nextFloat");
            assert_eq!(rng.next_double().to_bits(), dbits, "{label} nextDouble");
            assert_eq!(rng.next_boolean(), boolean, "{label} nextBoolean");
        };

        let mut w = Rng::worldgen_seed(42);
        check(
            &mut w,
            "seed42",
            -1093360684,
            973,
            -7542733517267348717,
            1055502648,
            4604012528850646063,
            false,
        );
        let seed = 0x5EEDi64 + 17 + 10_000 * 5;
        w.set_seed(seed);
        check(
            &mut w,
            "feature",
            -1205300013,
            647,
            2129196406045557487,
            1061763396,
            4596014816757248672,
            false,
        );
        w.set_large_feature_seed(12345, -3, 7);
        check(
            &mut w,
            "large",
            -1659321407,
            952,
            6459807356182489705,
            1062126269,
            4595100812786411908,
            true,
        );
        // `setDecorationSeed` (valeur de retour + RNG re-seedé sur k).
        let deco = super::super::feature::set_decoration_seed(
            2_283_676_330_622_849_061,
            16,
            -16,
        );
        let mut w2 = Rng::worldgen_seed(0);
        w2.set_seed(deco);
        assert_eq!(deco, 122_049_127_206_098_725);
        check(
            &mut w2,
            "after_deco",
            327398102,
            129,
            8290940068124616306,
            1063974753,
            4604291466377655672,
            false,
        );
        w.set_seed(0);
        w.set_large_feature_with_salt(42, 10, -20, 10387312);
        check(
            &mut w,
            "salt",
            -10528949,
            159,
            -2376301975180519765,
            1052365172,
            4595961250680560584,
            true,
        );
    }

}
