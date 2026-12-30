//! Port de `Aquifer.java` (1.20.1), `NoiseBasedAquifer` inclus.
//!
//! L'aquifère décide, pour chaque bloc où `final_density <= 0`, s'il s'agit
//! d'eau, de lave ou d'air, à partir de « centres d'aquifère » espacés de
//! 16×12×16 blocs (avec un décalage aléatoire positionnel de ±10/±9/±10), des
//! bruits `fluid_level_floodedness` / `fluid_level_spread` / `barrier` / `lava`
//! et du niveau de surface préliminaire (`NoiseChunk.preliminarySurfaceLevel`).
//!
//! Le comportement de bord de chunk est fidèle : les centres sont choisis sur
//! une grille **partagée** (indépendante du chunk) via l'aléa positionnel
//! `minecraft:aquifer`, donc deux chunks voisins voient exactement les mêmes
//! centres → océans continus.

use std::cell::Cell;
use std::rc::Rc;

use super::blocks::{BLOCK_AIR, BLOCK_LAVA, BLOCK_WATER};
use super::density::{DfRef, Point};
use super::noise_chunk::PreliminarySurface;
use super::rng::PositionalFactory;

/// `DimensionType.WAY_BELOW_MIN_Y` (1.20.1) : `MIN_Y << 4` = -2032 × 16.
pub const WAY_BELOW_MIN_Y: i32 = -32512;

/// `Aquifer.FluidStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidStatus {
    pub fluid_level: i32,
    pub fluid_type: u16,
}

impl FluidStatus {
    pub fn new(fluid_level: i32, fluid_type: u16) -> Self {
        Self {
            fluid_level,
            fluid_type,
        }
    }

    /// `FluidStatus.at(y)`.
    pub fn at(&self, y: i32) -> u16 {
        if y < self.fluid_level {
            self.fluid_type
        } else {
            BLOCK_AIR
        }
    }
}

/// `Aquifer.FluidPicker` global de `NoiseBasedChunkGenerator.createFluidPicker`.
#[derive(Clone, Copy, Debug)]
pub struct GlobalFluidPicker {
    pub lava: FluidStatus,
    pub water: FluidStatus,
}

impl GlobalFluidPicker {
    pub fn new(sea_level: i32, default_fluid: u16) -> Self {
        Self {
            lava: FluidStatus::new(-54, BLOCK_LAVA),
            water: FluidStatus::new(sea_level, default_fluid),
        }
    }

    /// `(x, y, z) -> y < Math.min(-54, seaLevel) ? lava : water`.
    pub fn compute_fluid(&self, _x: i32, y: i32, _z: i32) -> FluidStatus {
        if y < (-54).min(self.water.fluid_level) {
            self.lava
        } else {
            self.water
        }
    }
}

/// `Aquifer` : `computeSubstance` + `shouldScheduleFluidUpdate`.
pub trait Aquifer {
    /// `null` = solide (densité > 0) ; sinon le bloc fluide/air.
    fn compute_substance(&self, p: Point, density: f64) -> Option<u16>;
    fn should_schedule_fluid_update(&self) -> bool;
}

/// Aquifère concret d'un `NoiseChunk` : enum au lieu de `dyn Aquifer` pour
/// que `compute_substance` soit en ligne dans le remplissage de chunk (pas de
/// dispatch dynamique par voxel).
pub enum ChunkAquifer {
    Disabled(DisabledAquifer),
    Noise(Box<NoiseBasedAquifer>),
}

impl ChunkAquifer {
    #[inline]
    pub fn compute_substance(&self, p: Point, density: f64) -> Option<u16> {
        match self {
            ChunkAquifer::Disabled(a) => a.compute_substance(p, density),
            ChunkAquifer::Noise(a) => a.compute_substance_impl(p, density),
        }
    }

    #[inline]
    pub fn should_schedule_fluid_update(&self) -> bool {
        match self {
            ChunkAquifer::Disabled(a) => a.should_schedule_fluid_update(),
            ChunkAquifer::Noise(a) => a.should_schedule_fluid_update(),
        }
    }
}

/// `Aquifer.createDisabled`.
pub struct DisabledAquifer {
    picker: GlobalFluidPicker,
}

impl DisabledAquifer {
    pub fn new(picker: GlobalFluidPicker) -> Self {
        Self { picker }
    }
}

impl Aquifer for DisabledAquifer {
    #[inline]
    fn compute_substance(&self, p: Point, density: f64) -> Option<u16> {
        if density > 0.0 {
            None
        } else {
            Some(self.picker.compute_fluid(p.x, p.y, p.z).at(p.y))
        }
    }

    fn should_schedule_fluid_update(&self) -> bool {
        false
    }
}

// `BlockPos.asLong` / `getX` / `getY` / `getZ` (1.20.1 : 26/12/26 bits).
#[inline]
fn block_pos_as_long(x: i32, y: i32, z: i32) -> i64 {
    (((x as i64) & 0x3FF_FFFF) << 38) | ((y as i64) & 0xFFF) | (((z as i64) & 0x3FF_FFFF) << 12)
}

#[inline]
fn block_pos_get_x(packed: i64) -> i32 {
    // Java : `(p << 64 - X_OFFSET - X_LENGTH) >> (64 - X_LENGTH)` = `p >> 38`
    // (X_OFFSET + X_LENGTH = 64).
    (packed >> 38) as i32
}

#[inline]
fn block_pos_get_y(packed: i64) -> i32 {
    ((packed << 52) >> 52) as i32
}

#[inline]
fn block_pos_get_z(packed: i64) -> i32 {
    ((packed << 26) >> 38) as i32
}

/// `Aquifer.NoiseBasedAquifer`.
pub struct NoiseBasedAquifer {
    // `NoiseRouter` (mappé par le NoiseChunk).
    barrier_noise: DfRef,
    fluid_level_floodedness_noise: DfRef,
    fluid_level_spread_noise: DfRef,
    lava_noise: DfRef,
    erosion: DfRef,
    depth: DfRef,
    preliminary: Rc<PreliminarySurface>,
    positional_random_factory: PositionalFactory,
    global_fluid_picker: GlobalFluidPicker,
    min_grid_x: i32,
    min_grid_y: i32,
    min_grid_z: i32,
    grid_size_x: i32,
    grid_size_y: i32,
    grid_size_z: i32,
    aquifer_cache: Vec<Cell<Option<FluidStatus>>>,
    /// Centres d'aquifère des 12 voisins de chaque nœud 16×12×16 de la grille
    /// du chunk (positions pré-décodées `(x, y, z)`). Dépend uniquement des
    /// coordonnées de nœud (`PositionalFactory::at` est sans état) : calculés
    /// une fois par chunk au lieu d'être reconstruits à chaque voxel.
    candidate_positions: Vec<[(i32, i32, i32); 12]>,
    /// Index de grille de chaque centre de `candidate_positions` (évite de
    /// recalculer divisions/indices de grille à chaque voxel).
    candidate_indices: Vec<[u32; 12]>,
    should_schedule_fluid_update: Cell<bool>,
}

const X_RANGE: i32 = 10;
const Y_RANGE: i32 = 9;
const Z_RANGE: i32 = 10;
const X_SPACING: i32 = 16;
const Y_SPACING: i32 = 12;
const Z_SPACING: i32 = 16;

/// `similarity(Mth.square(10), Mth.square(12))` = 1 - |144-100|/25.
const FLOWING_UPDATE_SIMILARITY: f64 = -0.76;

/// `SURFACE_SAMPLING_OFFSETS_IN_CHUNKS` (coordonnées en chunks).
const SURFACE_SAMPLING_OFFSETS_IN_CHUNKS: [[i32; 2]; 13] = [
    [0, 0],
    [-2, -1],
    [-1, -1],
    [0, -1],
    [1, -1],
    [-3, 0],
    [-2, 0],
    [-1, 0],
    [1, 0],
    [-2, 1],
    [-1, 1],
    [0, 1],
    [1, 1],
];

/// Sélection des trois centres d'aquifère les plus proches
/// (`NoiseBasedAquifer.computeSubstance`, comparaisons `>=` incluses pour
/// reproduire exactement les égalités Java). Renvoie
/// `(j2, k2, l2, distance1, distance2, distance3)`.
pub fn select_three_nearest(candidates: &[i64], p: Point) -> (i64, i64, i64, i32, i32, i32) {
    let (i, j, k) = (p.x, p.y, p.z);
    let mut k1 = i32::MAX;
    let mut l1 = i32::MAX;
    let mut i2 = i32::MAX;
    let mut j2: i64 = 0;
    let mut k2: i64 = 0;
    let mut l2: i64 = 0;
    for &i5 in candidates {
        let i6 = block_pos_get_x(i5) - i;
        let j5 = block_pos_get_y(i5) - j;
        let k5 = block_pos_get_z(i5) - k;
        let l5 = i6
            .wrapping_mul(i6)
            .wrapping_add(j5.wrapping_mul(j5))
            .wrapping_add(k5.wrapping_mul(k5));
        if k1 >= l5 {
            l2 = k2;
            k2 = j2;
            j2 = i5;
            i2 = l1;
            l1 = k1;
            k1 = l5;
        } else if l1 >= l5 {
            l2 = k2;
            k2 = i5;
            i2 = l1;
            l1 = l5;
        } else if i2 >= l5 {
            l2 = i5;
            i2 = l5;
        }
    }
    (j2, k2, l2, k1, l1, i2)
}

/// Comme [`select_three_nearest`], sur des positions `(x, y, z)` déjà
/// décodées (mêmes comparaisons `>=`, même ordre de candidats).
#[inline]
pub(crate) fn select_three_nearest_xyz(
    candidates: &[(i32, i32, i32); 12],
    p: Point,
) -> ((i32, i32, i32), (i32, i32, i32), (i32, i32, i32), i32, i32, i32) {
    let (i, j, k) = (p.x, p.y, p.z);
    let mut k1 = i32::MAX;
    let mut l1 = i32::MAX;
    let mut i2 = i32::MAX;
    let mut j2 = (0, 0, 0);
    let mut k2 = (0, 0, 0);
    let mut l2 = (0, 0, 0);
    for &(cx, cy, cz) in candidates {
        let i6 = cx - i;
        let j5 = cy - j;
        let k5 = cz - k;
        let l5 = i6
            .wrapping_mul(i6)
            .wrapping_add(j5.wrapping_mul(j5))
            .wrapping_add(k5.wrapping_mul(k5));
        if k1 >= l5 {
            l2 = k2;
            k2 = j2;
            j2 = (cx, cy, cz);
            i2 = l1;
            l1 = k1;
            k1 = l5;
        } else if l1 >= l5 {
            l2 = k2;
            k2 = (cx, cy, cz);
            i2 = l1;
            l1 = l5;
        } else if i2 >= l5 {
            l2 = (cx, cy, cz);
            i2 = l5;
        }
    }
    (j2, k2, l2, k1, l1, i2)
}

/// Comme [`select_three_nearest_xyz`], mais renvoie les **slots** (0..12) des
/// trois centres dans `candidates` avec leurs distances : le chemin chaud lit
/// ensuite l'index de grille précalculé du slot.
#[inline]
pub(crate) fn select_three_nearest_slots(
    candidates: &[(i32, i32, i32); 12],
    p: Point,
) -> (usize, usize, usize, i32, i32, i32) {
    let (i, j, k) = (p.x, p.y, p.z);
    let mut k1 = i32::MAX;
    let mut l1 = i32::MAX;
    let mut i2 = i32::MAX;
    let mut s2 = 0usize;
    let mut s3 = 0usize;
    let mut s4 = 0usize;
    for (slot, &(cx, cy, cz)) in candidates.iter().enumerate() {
        let i6 = cx - i;
        let j5 = cy - j;
        let k5 = cz - k;
        let l5 = i6
            .wrapping_mul(i6)
            .wrapping_add(j5.wrapping_mul(j5))
            .wrapping_add(k5.wrapping_mul(k5));
        if k1 >= l5 {
            s3 = s2;
            s2 = s4;
            s4 = slot;
            i2 = l1;
            l1 = k1;
            k1 = l5;
        } else if l1 >= l5 {
            s3 = s2;
            s2 = slot;
            i2 = l1;
            l1 = l5;
        } else if i2 >= l5 {
            s3 = slot;
            i2 = l5;
        }
    }
    (s4, s2, s3, k1, l1, i2)
}

/// `NoiseBasedAquifer.similarity` (exposé pour les tests).
#[inline]
pub fn similarity(a: i32, b: i32) -> f64 {
    1.0 - (b.wrapping_sub(a).wrapping_abs() as f64) / 25.0
}

/// Index de la grille d'aquifères (`((y - minY) * gridSizeZ + (z - minZ)) *
/// gridSizeX + (x - minX)`), partagé par `get_index` et la boucle chaude.
#[inline]
fn get_grid_index(
    min_grid_x: i32,
    min_grid_y: i32,
    min_grid_z: i32,
    grid_size_x: i32,
    grid_size_z: i32,
    x: i32,
    y: i32,
    z: i32,
) -> usize {
    let i = x - min_grid_x;
    let j = y - min_grid_y;
    let k = z - min_grid_z;
    ((j * grid_size_z + k) * grid_size_x + i) as usize
}

impl NoiseBasedAquifer {
    /// `new Aquifer.NoiseBasedAquifer(noiseChunk, chunkPos, router, random, minY, height, picker)`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        preliminary: Rc<PreliminarySurface>,
        barrier_noise: DfRef,
        fluid_level_floodedness_noise: DfRef,
        fluid_level_spread_noise: DfRef,
        lava_noise: DfRef,
        erosion: DfRef,
        depth: DfRef,
        positional_random_factory: PositionalFactory,
        chunk_min_block_x: i32,
        chunk_min_block_z: i32,
        min_y: i32,
        height: i32,
        global_fluid_picker: GlobalFluidPicker,
    ) -> Self {
        let min_grid_x = Self::grid_x(chunk_min_block_x) - 1;
        let max_grid_x = Self::grid_x(chunk_min_block_x + 15) + 1;
        let grid_size_x = max_grid_x - min_grid_x + 1;
        let min_grid_y = Self::grid_y(min_y) - 1;
        let max_grid_y = Self::grid_y(min_y + height) + 1;
        let grid_size_y = max_grid_y - min_grid_y + 1;
        let min_grid_z = Self::grid_z(chunk_min_block_z) - 1;
        let max_grid_z = Self::grid_z(chunk_min_block_z + 15) + 1;
        let grid_size_z = max_grid_z - min_grid_z + 1;
        let len = (grid_size_x * grid_size_y * grid_size_z) as usize;
        let mut candidate_positions: Vec<[(i32, i32, i32); 12]> =
            vec![[(0, 0, 0); 12]; len];
        let mut candidate_indices: Vec<[u32; 12]> = vec![[0; 12]; len];
        // Nœuds `(l, i1, j1)` effectivement interrogés dans ce chunk : leurs
        // 12 voisins tiennent dans la grille allouée (voir NASM).
        for l in min_grid_x..=(min_grid_x + grid_size_x - 2) {
            for i1 in (min_grid_y + 1)..=(min_grid_y + grid_size_y - 2) {
                for j1 in min_grid_z..=(min_grid_z + grid_size_z - 2) {
                    let base = get_grid_index(
                        min_grid_x,
                        min_grid_y,
                        min_grid_z,
                        grid_size_x,
                        grid_size_z,
                        l,
                        i1,
                        j1,
                    );
                    let mut arr = [(0i32, 0i32, 0i32); 12];
                    let mut idx_arr = [0u32; 12];
                    let mut count = 0usize;
                    for i3 in 0..=1 {
                        for j3 in -1..=1 {
                            for k3 in 0..=1 {
                                let l3 = l + i3;
                                let i4 = i1 + j3;
                                let j4 = j1 + k3;
                                let mut randomsource =
                                    positional_random_factory.at(l3, i4, j4);
                                arr[count] = (
                                    l3 * X_SPACING
                                        + randomsource.next_int_bounded(X_RANGE),
                                    i4 * Y_SPACING
                                        + randomsource.next_int_bounded(Y_RANGE),
                                    j4 * Z_SPACING
                                        + randomsource.next_int_bounded(Z_RANGE),
                                );
                                idx_arr[count] = get_grid_index(
                                    min_grid_x,
                                    min_grid_y,
                                    min_grid_z,
                                    grid_size_x,
                                    grid_size_z,
                                    l3,
                                    i4,
                                    j4,
                                ) as u32;
                                count += 1;
                            }
                        }
                    }
                    candidate_positions[base] = arr;
                    candidate_indices[base] = idx_arr;
                }
            }
        }
        Self {
            barrier_noise,
            fluid_level_floodedness_noise,
            fluid_level_spread_noise,
            lava_noise,
            erosion,
            depth,
            preliminary,
            positional_random_factory,
            global_fluid_picker,
            min_grid_x,
            min_grid_y,
            min_grid_z,
            grid_size_x,
            grid_size_y,
            grid_size_z,
            aquifer_cache: vec![Cell::new(None); len],
            candidate_positions,
            candidate_indices,
            should_schedule_fluid_update: Cell::new(false),
        }
    }

    #[inline]
    fn get_index(&self, x: i32, y: i32, z: i32) -> usize {
        get_grid_index(
            self.min_grid_x,
            self.min_grid_y,
            self.min_grid_z,
            self.grid_size_x,
            self.grid_size_z,
            x,
            y,
            z,
        )
    }

    #[inline]
    fn grid_x(v: i32) -> i32 {
        // X_SPACING = 16 : division euclidienne par une puissance de 2 = décalage
        // arithmétique (comme `v >> 4` pour les négatifs).
        v >> 4
    }
    #[inline]
    fn grid_y(v: i32) -> i32 {
        v.div_euclid(Y_SPACING)
    }
    #[inline]
    fn grid_z(v: i32) -> i32 {
        // Z_SPACING = 16 (idem X).
        v >> 4
    }

    /// `NoiseBasedAquifer.computeSubstance`.
    #[inline]
    fn compute_substance_impl(&self, p: Point, density: f64) -> Option<u16> {
        let i = p.x;
        let j = p.y;
        let k = p.z;
        if density > 0.0 {
            self.should_schedule_fluid_update.set(false);
            return None;
        }
        let global = self.global_fluid_picker.compute_fluid(i, j, k);
        if global.at(j) == BLOCK_LAVA {
            self.should_schedule_fluid_update.set(false);
            return Some(BLOCK_LAVA);
        }
        let l = (i - 5) >> 4;
        let i1 = (j + 1).div_euclid(Y_SPACING);
        let j1 = (k - 5) >> 4;
        // Centres précalculés pour ce nœud de grille (aucun tirage/emprunt
        // par voxel), puis sélection des trois plus proches.
        let base = get_grid_index(
            self.min_grid_x,
            self.min_grid_y,
            self.min_grid_z,
            self.grid_size_x,
            self.grid_size_z,
            l,
            i1,
            j1,
        );
        let (slot1, slot2, slot3, k1, l1, i2) =
            select_three_nearest_slots(&self.candidate_positions[base], p);

        let status1 = self.get_aquifer_status_slot(base, slot1);
        let d1 = similarity(k1, l1);
        let blockstate = status1.at(j);
        if d1 <= 0.0 {
            self.should_schedule_fluid_update
                .set(d1 >= FLOWING_UPDATE_SIMILARITY);
            return Some(blockstate);
        }
        if blockstate == BLOCK_WATER
            && self
                .global_fluid_picker
                .compute_fluid(i, j - 1, k)
                .at(j - 1)
                == BLOCK_LAVA
        {
            self.should_schedule_fluid_update.set(true);
            return Some(blockstate);
        }
        let mut barrier = f64::NAN;
        let status2 = self.get_aquifer_status_slot(base, slot2);
        let d2 = d1 * self.calculate_pressure(p, &mut barrier, status1, status2);
        if density + d2 > 0.0 {
            self.should_schedule_fluid_update.set(false);
            return None;
        }
        let status3 = self.get_aquifer_status_slot(base, slot3);
        let d0 = similarity(k1, i2);
        if d0 > 0.0 {
            let d3 = d1 * d0 * self.calculate_pressure(p, &mut barrier, status1, status3);
            if density + d3 > 0.0 {
                self.should_schedule_fluid_update.set(false);
                return None;
            }
        }
        let d4 = similarity(l1, i2);
        if d4 > 0.0 {
            let d5 = d1 * d4 * self.calculate_pressure(p, &mut barrier, status2, status3);
            if density + d5 > 0.0 {
                self.should_schedule_fluid_update.set(false);
                return None;
            }
        }
        self.should_schedule_fluid_update.set(true);
        Some(blockstate)
    }

    /// `NoiseBasedAquifer.calculatePressure` (exposé pour les tests).
    pub fn calculate_pressure(
        &self,
        p: Point,
        barrier: &mut f64,
        status1: FluidStatus,
        status2: FluidStatus,
    ) -> f64 {
        let i = p.y;
        let blockstate = status1.at(i);
        let blockstate1 = status2.at(i);
        if (blockstate != BLOCK_LAVA || blockstate1 != BLOCK_WATER)
            && (blockstate != BLOCK_WATER || blockstate1 != BLOCK_LAVA)
        {
            let j = (status1.fluid_level - status2.fluid_level).abs();
            if j == 0 {
                return 0.0;
            }
            let d0 = 0.5 * (status1.fluid_level + status2.fluid_level) as f64;
            let d1 = i as f64 + 0.5 - d0;
            let d2 = j as f64 / 2.0;
            let d9 = d2 - d1.abs();
            let d10 = if d1 > 0.0 {
                let d11 = 0.0 + d9;
                if d11 > 0.0 {
                    d11 / 1.5
                } else {
                    d11 / 2.5
                }
            } else {
                let d15 = 3.0 + d9;
                if d15 > 0.0 {
                    d15 / 3.0
                } else {
                    d15 / 10.0
                }
            };
            let d12 = if !(-2.0..=2.0).contains(&d10) {
                0.0
            } else if barrier.is_nan() {
                let d14 = self.barrier_noise.compute_ctx(p, true);
                *barrier = d14;
                d14
            } else {
                *barrier
            };
            2.0 * (d12 + d10)
        } else {
            2.0
        }
    }

    /// `NoiseBasedAquifer.getAquiferStatus` pour un centre précalculé du
    /// nœud `base` (slot `0..12`) : l'index de grille est précalculé et le
    /// cache n'utilise qu'une `Cell` (sans drapeau d'emprunt `RefCell`).
    /// Le calcul froid (`compute_fluid`) est hors ligne pour garder le chemin
    /// « cache touché » petit et inlinable dans `computeSubstance`.
    #[inline(always)]
    fn get_aquifer_status_slot(&self, base: usize, slot: usize) -> FluidStatus {
        let k1 = self.candidate_indices[base][slot] as usize;
        if let Some(status) = self.aquifer_cache[k1].get() {
            return status;
        }
        self.compute_status_slot(base, slot, k1)
    }

    #[cold]
    #[inline(never)]
    fn compute_status_slot(&self, base: usize, slot: usize, k1: usize) -> FluidStatus {
        let (i, j, k) = self.candidate_positions[base][slot];
        let status = self.compute_fluid(i, j, k);
        self.aquifer_cache[k1].set(Some(status));
        status
    }

    /// `NoiseBasedAquifer.computeFluid`.
    fn compute_fluid(&self, x: i32, y: i32, z: i32) -> FluidStatus {
        let global = self.global_fluid_picker.compute_fluid(x, y, z);
        let mut i = i32::MAX;
        let j = y + 12;
        let k = y - 12;
        let mut flag = false;

        for offset in SURFACE_SAMPLING_OFFSETS_IN_CHUNKS {
            let l = x + (offset[0] << 4);
            let i1 = z + (offset[1] << 4);
            let j1 = self.preliminary.level(l, i1);
            let k1 = j1.wrapping_add(8);
            let flag1 = offset[0] == 0 && offset[1] == 0;
            if flag1 && k > k1 {
                return global;
            }
            let flag2 = j > k1;
            if flag2 || flag1 {
                let status = self.global_fluid_picker.compute_fluid(l, k1, i1);
                if status.at(k1) != BLOCK_AIR {
                    if flag1 {
                        flag = true;
                    }
                    if flag2 {
                        return status;
                    }
                }
            }
            i = i.min(j1);
        }

        let l1 = self.compute_surface_level(x, y, z, global, i, flag);
        FluidStatus {
            fluid_level: l1,
            fluid_type: self.compute_fluid_type(x, y, z, global, l1),
        }
    }

    /// `NoiseBasedAquifer.computeSurfaceLevel`.
    fn compute_surface_level(
        &self,
        x: i32,
        y: i32,
        z: i32,
        global: FluidStatus,
        preliminary: i32,
        flag: bool,
    ) -> i32 {
        let sp = Point { x, y, z };
        // `OverworldBiomeBuilder.isDeepDarkRegion`.
        let deep_dark =
            self.erosion.compute_ctx(sp, false) < -0.225 && self.depth.compute_ctx(sp, false) > 0.9;
        let (d0, d1) = if deep_dark {
            (-1.0, -1.0)
        } else {
            let i = preliminary.wrapping_add(8).wrapping_sub(y);
            let d2 = if flag {
                clamped_map(i as f64, 0.0, 64.0, 1.0, 0.0)
            } else {
                0.0
            };
            let d3 = self
                .fluid_level_floodedness_noise
                .compute_ctx(sp, false)
                .clamp(-1.0, 1.0);
            let d4 = map(d2, 1.0, 0.0, -0.3, 0.8);
            let d5 = map(d2, 1.0, 0.0, -0.8, 0.4);
            (d3 - d5, d3 - d4)
        };

        if d1 > 0.0 {
            global.fluid_level
        } else if d0 > 0.0 {
            self.compute_randomized_fluid_surface_level(x, y, z, preliminary)
        } else {
            WAY_BELOW_MIN_Y
        }
    }

    /// `NoiseBasedAquifer.computeRandomizedFluidSurfaceLevel`.
    fn compute_randomized_fluid_surface_level(
        &self,
        x: i32,
        y: i32,
        z: i32,
        preliminary: i32,
    ) -> i32 {
        let k = x.div_euclid(16);
        let l = y.div_euclid(40);
        let i1 = z.div_euclid(16);
        let j1 = l * 40 + 20;
        let d0 = self
            .fluid_level_spread_noise
            .compute_ctx(Point { x: k, y: l, z: i1 }, false)
            * 10.0;
        let l1 = quantize(d0, 3);
        let i2 = j1 + l1;
        preliminary.min(i2)
    }

    /// `NoiseBasedAquifer.computeFluidType`.
    fn compute_fluid_type(&self, x: i32, y: i32, z: i32, status: FluidStatus, level: i32) -> u16 {
        let mut blockstate = status.fluid_type;
        if level <= -10 && level != WAY_BELOW_MIN_Y && status.fluid_type != BLOCK_LAVA {
            let k = x.div_euclid(64);
            let l = y.div_euclid(40);
            let i1 = z.div_euclid(64);
            let d0 = self
                .lava_noise
                .compute_ctx(Point { x: k, y: l, z: i1 }, false);
            if d0.abs() > 0.3 {
                blockstate = BLOCK_LAVA;
            }
        }
        blockstate
    }
}

impl Aquifer for NoiseBasedAquifer {
    fn compute_substance(&self, p: Point, density: f64) -> Option<u16> {
        self.compute_substance_impl(p, density)
    }

    fn should_schedule_fluid_update(&self) -> bool {
        self.should_schedule_fluid_update.get()
    }
}

/// `Mth.clampedMap`.
fn clamped_map(v: f64, from: f64, to: f64, from_value: f64, to_value: f64) -> f64 {
    let t = (v - from) / (to - from);
    if t < 0.0 {
        from_value
    } else if t > 1.0 {
        to_value
    } else {
        from_value + t * (to_value - from_value)
    }
}

/// `Mth.map` (sans clamp).
fn map(v: f64, from: f64, to: f64, from_value: f64, to_value: f64) -> f64 {
    from_value + (v - from) * (to_value - from_value) / (to - from)
}

/// `Mth.quantize(value, step)` = `floor(value / step) * step`.
fn quantize(v: f64, step: i32) -> i32 {
    (v / step as f64).floor() as i32 * step
}
