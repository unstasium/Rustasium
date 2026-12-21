//! `StructurePlacement` / `StructureSet` (port de
//! `world/level/levelgen/structure/placement/*` et `StructureSet.java`).
//!
//! - `RandomSpreadStructurePlacement` : chunk potentiel `(i·spacing + spread)`
//!   par `setLargeFeatureWithSalt` (Legacy), séparation, type de dispersion
//!   (`linear`/`triangular`) ;
//! - `StructurePlacement.FrequencyReductionMethod` : `default`, `legacy_type_1`
//!   (pillager outpost), `legacy_type_2` (buried treasure), `legacy_type_3`
//!   (mineshaft) — RNG Legacy, comme Java ;
//! - `ExclusionZone` (pillager outposts ⊄ villages) : géré par le
//!   `StructureManager` (qui connaît tous les sets) ;
//! - `ConcentricRingsStructurePlacement` (strongholds) : positions de ring
//!   calculées à l'identique (RNG Legacy + trigonométrie, `fork` par anneau)
//!   puis raffinées par la recherche du biome préféré
//!   (`BiomeSource.findBiomeHorizontal`, carré quart de rayon 112 blocs) —
//!   port public complet (surcharges `increment`/`findClosest`/`y` compris).

use super::super::rng::Rng;

/// `RandomSpreadType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpreadType {
    Linear,
    Triangular,
}

impl SpreadType {
    pub fn parse(name: &str) -> Self {
        match name {
            "triangular" => SpreadType::Triangular,
            _ => SpreadType::Linear,
        }
    }

    /// `RandomSpreadType.evaluate`.
    pub fn evaluate(self, rng: &mut Rng, bound: i32) -> i32 {
        match self {
            SpreadType::Linear => rng.next_int_bounded(bound),
            SpreadType::Triangular => {
                (rng.next_int_bounded(bound) + rng.next_int_bounded(bound)) / 2
            }
        }
    }
}

/// `StructurePlacement.FrequencyReductionMethod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrequencyReduction {
    Default,
    LegacyType1,
    LegacyType2,
    LegacyType3,
}

impl FrequencyReduction {
    pub fn parse(name: &str) -> Self {
        match name {
            "legacy_type_1" => FrequencyReduction::LegacyType1,
            "legacy_type_2" => FrequencyReduction::LegacyType2,
            "legacy_type_3" => FrequencyReduction::LegacyType3,
            _ => FrequencyReduction::Default,
        }
    }

    /// `FrequencyReductionMethod.shouldGenerate`.
    pub fn should_generate(self, seed: i64, salt: i32, x: i32, z: i32, frequency: f32) -> bool {
        match self {
            FrequencyReduction::Default => {
                let mut rng = Rng::legacy_seed(0);
                rng.set_large_feature_with_salt(seed, x, z, salt);
                rng.next_float() < frequency
            }
            FrequencyReduction::LegacyType1 => {
                // `legacyPillagerOutpostReducer` : RNG re-seedé par le chunk.
                let i = x >> 4;
                let j = z >> 4;
                let mut rng = Rng::legacy_seed((i ^ (j << 4)) as i64 ^ seed);
                rng.next_int();
                rng.next_int_bounded((1.0f32 / frequency) as i32) == 0
            }
            FrequencyReduction::LegacyType2 => {
                // `legacyArbitrarySaltProbabilityReducer` (salt 10387320) :
                // `setLargeFeatureWithSalt(seed, x, z, 10387320)` puis
                // `nextFloat() < frequency` (Vanilla, pas `nextDouble`).
                let mut rng = Rng::legacy_seed(0);
                rng.set_large_feature_with_salt(seed, x, z, 10387320);
                rng.next_float() < frequency
            }
            FrequencyReduction::LegacyType3 => {
                let mut rng = Rng::legacy_seed(0);
                rng.set_large_feature_seed(seed, x, z);
                rng.next_double() < frequency as f64
            }
        }
    }
}

/// `ExclusionZone` : un chunk n'est pas un placement chunk si `other_set` a un
/// placement chunk dans `chunk_count` chunks.
#[derive(Clone, Debug)]
pub struct ExclusionZone {
    pub other_set: String,
    pub chunk_count: i32,
}

/// `StructurePlacement` (sous-ensemble : random_spread + concentric_rings).
#[derive(Clone, Debug)]
pub enum StructurePlacement {
    RandomSpread {
        locate_offset: (i32, i32, i32),
        frequency_reduction: FrequencyReduction,
        frequency: f32,
        salt: i32,
        exclusion_zone: Option<ExclusionZone>,
        spacing: i32,
        separation: i32,
        spread_type: SpreadType,
    },
    ConcentricRings {
        distance: i32,
        spread: i32,
        count: i32,
        /// Biomes préférés (`#minecraft:stronghold_biased_to`), cible de
        /// `findBiomeHorizontal` (`concentric_ring_chunks_with_biomes`).
        preferred_biomes: Vec<u16>,
    },
}

impl StructurePlacement {
    pub fn locate_offset(&self) -> (i32, i32, i32) {
        match self {
            StructurePlacement::RandomSpread { locate_offset, .. } => *locate_offset,
            _ => (0, 0, 0),
        }
    }

    /// `StructurePlacement.getLocatePos` : position bloc de « locate ».
    pub fn locate_pos(&self, chunk_x: i32, chunk_z: i32) -> (i32, i32, i32) {
        let (dx, dy, dz) = self.locate_offset();
        (chunk_x * 16 + dx, dy, chunk_z * 16 + dz)
    }

    /// `RandomSpreadStructurePlacement.getPotentialStructureChunk`.
    pub fn potential_chunk(&self, seed: i64, x: i32, z: i32) -> (i32, i32) {
        match self {
            StructurePlacement::RandomSpread {
                salt,
                spacing,
                separation,
                spread_type,
                ..
            } => {
                let i = x.div_euclid(*spacing);
                let j = z.div_euclid(*spacing);
                let mut rng = Rng::legacy_seed(0);
                rng.set_large_feature_with_salt(seed, i, j, *salt);
                let k = spacing - separation;
                let l = spread_type.evaluate(&mut rng, k);
                let m = spread_type.evaluate(&mut rng, k);
                (i * spacing + l, j * spacing + m)
            }
            // Un seul « chunk de ring » par set : les positions de ring sont
            // traitées à part (`is_structure_chunk` via le registre).
            StructurePlacement::ConcentricRings { .. } => (x, z),
        }
    }

    /// `StructurePlacement.isPlacementChunk` (sans la zone d'exclusion, qui
    /// dépend des autres sets).
    pub fn is_placement_chunk(&self, seed: i64, x: i32, z: i32) -> bool {
        match self {
            StructurePlacement::RandomSpread { .. } => self.potential_chunk(seed, x, z) == (x, z),
            StructurePlacement::ConcentricRings { .. } => false, // via le registre
        }
    }

    /// `StructurePlacement.isStructureChunk` (frequency + exclusion).
    /// `forbidden` : réponse de la zone d'exclusion (fournie par le manager).
    pub fn is_structure_chunk(
        &self,
        seed: i64,
        x: i32,
        z: i32,
        forbidden: impl FnOnce() -> bool,
    ) -> bool {
        if !self.is_placement_chunk(seed, x, z) {
            return false;
        }
        match self {
            StructurePlacement::RandomSpread {
                frequency,
                frequency_reduction,
                salt,
                ..
            } => {
                if *frequency < 1.0
                    && !frequency_reduction.should_generate(seed, *salt, x, z, *frequency)
                {
                    return false;
                }
            }
            StructurePlacement::ConcentricRings { .. } => {}
        }
        !forbidden()
    }

    /// `spacing` (0 pour concentric rings).
    pub fn spacing(&self) -> i32 {
        match self {
            StructurePlacement::RandomSpread { spacing, .. } => *spacing,
            StructurePlacement::ConcentricRings { .. } => 0,
        }
    }
}

/// `ConcentricRingsStructurePlacement` : positions de ring brutes (chunks),
/// **sans** la recherche du biome préféré.
///
/// Le tirage Legacy est identique à Vanilla, y compris le `fork()` consommé
/// par chaque anneau (il décale l'angle/distribution des anneaux suivants) ;
/// seule la position finale reste celle du tirage trigonométrique.
pub fn concentric_ring_chunks(
    seed: i64,
    distance: i32,
    spread: i32,
    count: i32,
) -> Vec<(i32, i32)> {
    concentric_ring_chunks_with_biomes(seed, distance, spread, count, &[], None, |_, _| u16::MAX)
}

/// `ChunkGeneratorStructureState.generateRingPositions` complet :
/// tirage Legacy puis `BiomeSource.findBiomeHorizontal(..., 112, preferred)`
/// par anneau.
///
/// `biome_at_quart` prend les coordonnées **quart** (`QuartPos`) ; c'est le
/// même échantillonneur que `BiomeSource.getNoiseBiome`. Quand aucun biome
/// préféré n'est trouvé (ou `preferred` vide), la position brute est gardée,
/// comme le `pair == null` de Vanilla.
pub fn concentric_ring_chunks_with_biomes(
    seed: i64,
    distance: i32,
    spread: i32,
    count: i32,
    preferred: &[u16],
    fixed_biome: Option<u16>,
    mut biome_at_quart: impl FnMut(i32, i32) -> u16,
) -> Vec<(i32, i32)> {
    if count == 0 {
        return Vec::new();
    }
    let mut rng = Rng::legacy_seed(0);
    rng.set_seed(seed);
    let mut d0 = rng.next_double() * std::f64::consts::PI * 2.0;
    // Java : `int k = placement.spread()` tel quel (pas de `max(1)`).
    let mut k = spread;
    let mut l = 0;
    let mut i1 = 0;
    let mut out = Vec::with_capacity(count as usize);
    for j1 in 0..count {
        let d1 = (4 * distance + distance * i1 * 6) as f64
            + (rng.next_double() - 0.5) * distance as f64 * 2.5;
        // `Math.round(double)` = `floor(x + 0.5)` (et non `f64::round`, qui
        // arrondit les demi-entiers loin de zéro).
        let k1 = (d0.cos() * d1 + 0.5).floor() as i32;
        let l1 = (d0.sin() * d1 + 0.5).floor() as i32;
        // `randomsource.fork()` : `new LegacyRandomSource(this.nextLong())`
        // (consommé même quand la recherche de biome ne trouve rien).
        let ring_seed = rng.next_long();
        // Sans biome préféré la recherche ne peut rien trouver : inutile de
        // parcourir le carré de 57×57 quarts (le `fork` est déjà consommé).
        let refined = if preferred.is_empty() {
            None
        } else {
            let mut ring_random = Rng::legacy_seed(ring_seed);
            let preferred = preferred.to_vec();
            match fixed_biome {
                // `FixedBiomeSource.findBiomeHorizontal` (surcharge Vanilla) :
                // pas de parcours quart ; si le biome fixe satisfait le
                // prédicat, point aléatoire dans `x/z ± radius` avec deux
                // `nextInt(radius * 2 + 1)`, sinon `None` (position brute).
                Some(biome) => {
                    if preferred.contains(&biome) {
                        let dx = ring_random.next_int_bounded(112 * 2 + 1);
                        let dz = ring_random.next_int_bounded(112 * 2 + 1);
                        Some((k1 * 16 + 8 - 112 + dx, 0, l1 * 16 + 8 - 112 + dz))
                    } else {
                        None
                    }
                }
                None => find_biome_horizontal(
                    k1 * 16 + 8,
                    0,
                    l1 * 16 + 8,
                    112,
                    1,
                    |biome| preferred.contains(&biome),
                    &mut ring_random,
                    false,
                    |qx, _qy, qz| biome_at_quart(qx, qz),
                ),
            }
        };
        match refined {
            Some((x, _, z)) => out.push((x.div_euclid(16), z.div_euclid(16))),
            None => out.push((k1, l1)),
        }
        d0 += (std::f64::consts::PI * 2.0) / k as f64;
        l += 1;
        if l == k {
            i1 += 1;
            l = 0;
            k += 2 * k / (i1 + 1);
            k = k.min(count - j1);
            d0 += rng.next_double() * std::f64::consts::PI * 2.0;
        }
    }
    out
}

/// `BiomeSource.findBiomeHorizontal(x, y, z, radius, increment, predicate,
/// random, findClosest, sampler)` (1.20.1) — port complet public.
///
/// Parcourt les cellules quart dans l'ordre Java exact : `k1` de
/// `QuartPos.fromBlock(radius)` (ou `0` si `findClosest`) à `radius` quart par
/// pas `increment`, `l1` (z) puis `i2` (x) ; si `findClosest`, seules les
/// bordures du carré sont visitées et la première correspondance est
/// retournée ; sinon toutes les positions sont visitées et le résultat est
/// choisi par réservoir `random.nextInt(i1 + 1) == 0`. Retourne la position
/// bloc `(QuartPos.toBlock(x), block_y, QuartPos.toBlock(z))`.
#[allow(clippy::too_many_arguments)]
pub fn find_biome_horizontal<P, B>(
    block_x: i32,
    block_y: i32,
    block_z: i32,
    radius: i32,
    increment: i32,
    mut predicate: P,
    rng: &mut Rng,
    find_closest: bool,
    mut biome_at_quart: B,
) -> Option<(i32, i32, i32)>
where
    P: FnMut(u16) -> bool,
    B: FnMut(i32, i32, i32) -> u16,
{
    let quart_x = block_x >> 2;
    let quart_z = block_z >> 2;
    let quart_radius = radius >> 2;
    let quart_y = block_y >> 2;
    let mut pair: Option<(i32, i32, i32)> = None;
    let mut matches = 0i32;
    let start_k = if find_closest { 0 } else { quart_radius };
    let mut k1 = start_k;
    while k1 <= quart_radius {
        let mut l1 = -k1;
        while l1 <= k1 {
            let flag = l1.abs() == k1;
            let mut i2 = -k1;
            while i2 <= k1 {
                if find_closest {
                    let flag1 = i2.abs() == k1;
                    if !flag1 && !flag {
                        i2 += increment;
                        continue;
                    }
                }
                let k2 = quart_x + i2;
                let j2 = quart_z + l1;
                let holder = biome_at_quart(k2, quart_y, j2);
                if predicate(holder) {
                    if pair.is_none() || rng.next_int_bounded(matches + 1) == 0 {
                        let blockpos = (k2 << 2, block_y, j2 << 2);
                        if find_closest {
                            return Some(blockpos);
                        }
                        pair = Some(blockpos);
                    }
                    matches += 1;
                }
                i2 += increment;
            }
            l1 += increment;
        }
        k1 += increment;
    }
    pair
}

/// Une entrée d'un `StructureSet` (`structure` + `weight`).
#[derive(Clone, Debug)]
pub struct StructureSelectionEntry {
    pub structure: String,
    pub weight: i32,
}

/// `StructureSet` (structures + placement), filtré aux biomes possibles.
#[derive(Clone, Debug)]
pub struct StructureSet {
    pub name: String,
    pub structures: Vec<StructureSelectionEntry>,
    pub placement: StructurePlacement,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les placements réels du monde (JSON) donnent des chunks potentiels
    /// déterministes, dans la grille `spacing`.
    #[test]
    fn potential_chunks_follow_spacing_grid() {
        // desert_pyramids : spacing 32, separation 8, salt 14357617.
        let placement = StructurePlacement::RandomSpread {
            locate_offset: (0, 0, 0),
            frequency_reduction: FrequencyReduction::Default,
            frequency: 1.0,
            salt: 14357617,
            exclusion_zone: None,
            spacing: 32,
            separation: 8,
            spread_type: SpreadType::Linear,
        };
        for (i, j) in [(0, 0), (1, 2), (-3, 5)] {
            // `getPotentialStructureChunk` prend des coordonnées de **chunk**.
            let (cx, cz) = placement.potential_chunk(42, i * 32, j * 32);
            assert!(
                (i * 32..i * 32 + 24).contains(&cx) && (j * 32..j * 32 + 24).contains(&cz),
                "chunk potentiel dans la cellule ({i},{j}) : ({cx},{cz})"
            );
            assert!(placement.is_placement_chunk(42, cx, cz));
            assert!(!placement.is_placement_chunk(42, cx + 1, cz));
        }
    }

    /// Réducteurs de fréquence : valeurs attendues (Legacy) et bornes.
    #[test]
    fn frequency_reducers_are_deterministic() {
        // Legacy type 1 (pillager outpost) : ~20 % des chunks.
        let mut hits = 0;
        for x in 0..64 {
            for z in 0..64 {
                if FrequencyReduction::LegacyType1.should_generate(42, 165745296, x, z, 0.2) {
                    hits += 1;
                }
            }
        }
        let ratio = hits as f64 / (64.0 * 64.0);
        assert!((0.1..0.3).contains(&ratio), "ratio {ratio}");
        // Fréquence 1.0 : toujours vrai (default).
        assert!(FrequencyReduction::Default.should_generate(42, 0, 1, 2, 1.0));
        // Déterminisme.
        assert_eq!(
            FrequencyReduction::LegacyType2.should_generate(7, 0, 3, 4, 0.01),
            FrequencyReduction::LegacyType2.should_generate(7, 0, 3, 4, 0.01)
        );
    }

    /// Concentric rings : 3 rings (strongholds), distances croissantes.
    #[test]
    fn concentric_rings_are_deterministic() {
        let rings = concentric_ring_chunks(42, 32, 3, 3);
        assert_eq!(rings.len(), 3);
        assert_eq!(rings, concentric_ring_chunks(42, 32, 3, 3));
        let dist = |p: (i32, i32)| ((p.0 * p.0 + p.1 * p.1) as f64).sqrt();
        // Rayons ~ (4·distance) = 128 chunks (jitter ±2,5·distance) ; avec
        // count=3 et spread=3, les 3 rings sont dans le premier groupe.
        for ring in &rings {
            assert!((60.0..220.0).contains(&dist(*ring)), "{ring:?}");
        }
    }

    /// Oracle indépendant de `legacyArbitrarySaltProbabilityReducer`
    /// (`StructurePlacement.legacy_type_2`) : LCG Java + `nextFloat`.
    fn java_legacy_type_2(seed: i64, x: i32, z: i32, frequency: f32) -> bool {
        const M: u64 = 25214903917;
        const A: u64 = 11;
        const MASK: u64 = (1 << 48) - 1;
        let s = (x as i64)
            .wrapping_mul(341873128712)
            .wrapping_add((z as i64).wrapping_mul(132897987541))
            .wrapping_add(seed)
            .wrapping_add(10387320);
        let mut state = ((s as u64) ^ M) & MASK;
        state = state.wrapping_mul(M).wrapping_add(A) & MASK;
        let bits = (state >> (48 - 24)) as u32;
        let value = bits as f32 * 5.9604645e-8f32;
        value < frequency
    }

    /// **Golden Java** (`WorldgenRandom` du jar 1.20.1, graine 42) :
    /// `RandomSpreadStructurePlacement.getPotentialStructureChunk` pour les
    /// placements réels. Les cellules `(i, j)` sont des multiplicateurs de
    /// `spacing` (`i*spacing`, `j*spacing`), comme le jeu.
    #[test]
    fn potential_chunks_match_java_oracle() {
        let placement = |spacing, separation, salt| StructurePlacement::RandomSpread {
            locate_offset: (0, 0, 0),
            frequency_reduction: FrequencyReduction::Default,
            frequency: 1.0,
            salt,
            exclusion_zone: None,
            spacing,
            separation,
            spread_type: SpreadType::Linear,
        };
        // villages (spacing 34, separation 8, salt 10387312).
        let villages = placement(34, 8, 10387312);
        assert_eq!(villages.potential_chunk(42, 0, 0), (9, 11));
        assert_eq!(villages.potential_chunk(42, -34, 34), (-27, 56));
        assert_eq!(villages.potential_chunk(42, 68, 68), (84, 85));
        // ruined_portals (spacing 40, separation 15, salt 34222645).
        let portals = placement(40, 15, 34222645);
        assert_eq!(portals.potential_chunk(42, 0, 0), (16, 22));
        assert_eq!(portals.potential_chunk(42, -40, -40), (-19, -38));
        assert_eq!(portals.potential_chunk(42, 80, 80), (84, 81));
        // desert_pyramids (spacing 32, separation 8, salt 14357617).
        let pyramids = placement(32, 8, 14357617);
        assert_eq!(pyramids.potential_chunk(42, 0, 0), (1, 7));
        assert_eq!(pyramids.potential_chunk(42, 64, 64), (87, 71));
        // mineshafts (spacing 1, separation 0, salt 0) : identité.
        let mineshafts = placement(1, 0, 0);
        for (x, z) in [(-2, -2), (0, 0), (2, 2)] {
            assert_eq!(mineshafts.potential_chunk(42, x, z), (x, z));
        }
    }

    /// **Golden Java** : buried treasure (`legacy_type_2`, fréquence 0,01,
    /// graine 42) — les 46 chunks de départ de `[0,64)²`.
    #[test]
    fn legacy_type_2_golden_chunks() {
        let expected: &[(i32, i32)] = &[
            (0, 12),
            (0, 23),
            (2, 28),
            (3, 50),
            (4, 29),
            (7, 61),
            (8, 59),
            (9, 29),
            (11, 56),
            (13, 29),
            (15, 18),
            (17, 21),
            (19, 60),
            (22, 55),
            (23, 13),
            (23, 30),
            (25, 8),
            (29, 47),
            (30, 30),
            (32, 28),
            (33, 1),
            (35, 29),
            (35, 41),
            (35, 44),
            (35, 47),
            (35, 61),
            (36, 11),
            (38, 31),
            (41, 1),
            (43, 42),
            (45, 36),
            (47, 6),
            (52, 1),
            (52, 21),
            (52, 46),
            (54, 17),
            (54, 40),
            (56, 9),
            (56, 17),
            (57, 59),
            (58, 10),
            (59, 47),
            (61, 12),
            (61, 32),
            (63, 27),
            (63, 51),
        ];
        let mut actual = Vec::new();
        for x in 0..64 {
            for z in 0..64 {
                if FrequencyReduction::LegacyType2.should_generate(42, 0, x, z, 0.01) {
                    actual.push((x, z));
                }
                assert_eq!(
                    FrequencyReduction::LegacyType2.should_generate(42, 0, x, z, 0.01),
                    java_legacy_type_2(42, x, z, 0.01),
                    "oracle indépendant en ({x},{z})"
                );
            }
        }
        assert_eq!(actual, expected);
    }

    /// `BiomeSource.findBiomeHorizontal` : oracles Java (`BiomeOracle.java`,
    /// `LegacyRandomSource` + boucle de 1.20.1 sur un biome synthétique
    /// `floorMod(qx·31 + qz·17 + qy·13, 23) < 3`).
    #[test]
    fn find_biome_horizontal_matches_java_oracle() {
        let biome = |qx: i32, qy: i32, qz: i32| -> u16 {
            let h = (qx as i64) * 31 + (qz as i64) * 17 + (qy as i64) * 13;
            h.rem_euclid(23) as u16
        };
        let cases: &[((i32, i32, i32), [(i64, Option<(i32, i32, i32)>); 3])] = &[
            (
                (8, 8, 112),
                [
                    (42, Some((12, 64, -92))),
                    (12345, Some((-16, 64, -36))),
                    (-777, Some((52, 64, 24))),
                ],
            ),
            (
                (-500, 300, 112),
                [
                    (42, Some((-540, 64, 200))),
                    (12345, Some((-420, 64, 252))),
                    (-777, Some((-556, 64, 316))),
                ],
            ),
            (
                (12345, -54321, 112),
                [
                    (42, Some((12312, 64, -54424))),
                    (12345, Some((12420, 64, -54372))),
                    (-777, Some((12296, 64, -54308))),
                ],
            ),
            (
                (-8, 16, 64),
                [
                    (42, Some((48, 64, -28))),
                    (12345, Some((-52, 64, 68))),
                    (-777, Some((-12, 64, 60))),
                ],
            ),
        ];
        for ((x, z, radius), expected) in cases {
            for (seed, want) in expected {
                let mut rng = Rng::legacy_seed(*seed);
                let got = find_biome_horizontal(
                    *x,
                    64,
                    *z,
                    *radius,
                    1,
                    |b| b < 3,
                    &mut rng,
                    false,
                    biome,
                );
                assert_eq!(got, *want, "find seed={seed} x={x} z={z} r={radius}");
            }
        }
        // `findClosest = true` : première correspondance de la bordure (le
        // centre (2,2) n'est pas visité).
        for seed in [42i64, 12345, -777] {
            let mut rng = Rng::legacy_seed(seed);
            let got = find_biome_horizontal(8, 0, 8, 112, 1, |b| b < 3, &mut rng, true, biome);
            assert_eq!(got, Some((4, 0, 4)), "closest seed={seed}");
        }
    }

    /// `generateRingPositions` : oracles Java pour 4 anneaux (`distance 32`,
    /// `spread 3`, même biome synthétique).
    #[test]
    fn concentric_rings_with_biomes_match_java_oracle() {
        let biome = |qx: i32, qz: i32| -> u16 {
            let h = (qx as i64) * 31 + (qz as i64) * 17;
            h.rem_euclid(23) as u16
        };
        let preferred = [0u16, 1, 2];
        let expected: &[(i64, [(i32, i32); 4])] = &[
            (42, [(-23, -146), (106, 42), (-125, 105), (310, 1)]),
            (12345, [(-104, 127), (-33, -109), (114, 28), (296, 3)]),
            (
                -777,
                [(-26, 106), (-114, -111), (104, -24), (-3, 341)],
            ),
        ];
        for (seed, want) in expected {
            let got = concentric_ring_chunks_with_biomes(
                *seed,
                32,
                3,
                4,
                &preferred,
                None,
                |qx, qz| biome(qx, qz),
            );
            assert_eq!(got, want.to_vec(), "rings seed={seed}");
        }
    }

}
