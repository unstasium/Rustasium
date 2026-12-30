//! Port de `NoiseChunk.java` / `NoiseInterpolator.java` (1.20.1) : échantillonnage
//! par cellules `cellWidth × cellHeight × cellWidth` (4×8×4, Overworld comme
//! Nether) des fonctions marquées `interpolated`, puis interpolation
//! trilinéaire.
//!
//! - `flat_cache` est rempli sur la grille quart (`QuartPos`, pas de 4 blocs) ;
//! - `cache_2d` / `cache_once` / `cache_all_in_cell` ont leur état **par chunk**
//!   (comme `NoiseChunk.wrap`, qui remplace chaque marqueur par une classe
//!   interne au chunk) ;
//! - `beardifier` = contribution réelle des structures (`Beardifier`,
//!   `Kind::Beardifier` de `density.rs`, P2e) ;
//! - le blender est `Blender.empty()` (pas de blending inter-chunk).
//!
//! Les nœuds `Kind::Chunk*` vivent dans `density.rs` (le graphe de densité) et
//! délèguent ici leur évaluation ; `NoiseChunk` fournit le contexte mutable
//! (`Ctx`) partagé via `Rc<RefCell<_>>`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use super::aquifer::{ChunkAquifer, DisabledAquifer, GlobalFluidPicker, NoiseBasedAquifer};
use super::density::{map_all, DensityFunction, DfRef, DfVisitor, Kind, Point};
use super::ore_veinifier::OreVeinifier;
use super::rng::PositionalFactory;
use super::router::{NoiseRouter, NoiseSettings};

/// `Mth.lerp`.
#[inline]
pub fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

/// `Mth.lerp2`.
#[inline]
pub fn lerp2(t1: f64, t2: f64, v00: f64, v10: f64, v01: f64, v11: f64) -> f64 {
    lerp(t2, lerp(t1, v00, v10), lerp(t1, v01, v11))
}

/// `Mth.lerp3` (ordre des arguments Vanilla).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn lerp3(
    t1: f64,
    t2: f64,
    t3: f64,
    v000: f64,
    v100: f64,
    v010: f64,
    v110: f64,
    v001: f64,
    v101: f64,
    v011: f64,
    v111: f64,
) -> f64 {
    lerp(
        t3,
        lerp2(t1, t2, v000, v100, v010, v110),
        lerp2(t1, t2, v001, v101, v011, v111),
    )
}

/// `QuartPos.fromBlock` (`>> 2`, division par 4 vers -∞).
#[inline]
pub fn quart_from_block(v: i32) -> i32 {
    v >> 2
}

/// `QuartPos.toBlock` (`<< 2`).
#[inline]
pub fn quart_to_block(v: i32) -> i32 {
    v << 2
}

/// Contexte mutable du chunk (`NoiseChunk implements FunctionContext`).
///
/// Tous les champs sont des `Cell` (valeurs `Copy` uniquement) : le contexte
/// est partagé par `Rc` entre le `NoiseChunk` et ses nœuds dense/interpolés,
/// et la boucle `fillFromNoise` lit/écrit ces champs à chaque voxel — `Cell`
/// évite les contrôles d'emprunt runtime d'un `RefCell` (sémantique identique,
/// aucun emprunt long n'étant possible).
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    pub cell_start_block_x: Cell<i32>,
    pub cell_start_block_y: Cell<i32>,
    pub cell_start_block_z: Cell<i32>,
    pub in_cell_x: Cell<i32>,
    pub in_cell_y: Cell<i32>,
    pub in_cell_z: Cell<i32>,
    pub interpolation_counter: Cell<i64>,
    pub array_interpolation_counter: Cell<i64>,
    pub array_index: Cell<i32>,
    pub interpolating: Cell<bool>,
    pub filling_cell: Cell<bool>,
}

impl Ctx {
    /// `NoiseChunk.blockX/blockY/blockZ`.
    #[inline]
    pub fn block_pos(&self) -> Point {
        Point {
            x: self.cell_start_block_x.get() + self.in_cell_x.get(),
            y: self.cell_start_block_y.get() + self.in_cell_y.get(),
            z: self.cell_start_block_z.get() + self.in_cell_z.get(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Nœuds locaux au chunk (équivalents NoiseChunk.NoiseInterpolator & caches)
// ─────────────────────────────────────────────────────────────────────────────

/// `NoiseChunk.NoiseInterpolator` : 2 tranches (x courant / x suivant) de
/// `(cellCountXZ+1) × (cellCountY+1)` valeurs aux coins de cellules, puis
/// interpolation trilinéaire dans la cellule.
#[derive(Debug)]
pub struct InterpolatorState {
    inner: DfRef,
    slice0: RefCell<Vec<Vec<f64>>>,
    slice1: RefCell<Vec<Vec<f64>>>,
    noise000: Cell<f64>,
    noise001: Cell<f64>,
    noise100: Cell<f64>,
    noise101: Cell<f64>,
    noise010: Cell<f64>,
    noise011: Cell<f64>,
    noise110: Cell<f64>,
    noise111: Cell<f64>,
    value_xz00: Cell<f64>,
    value_xz10: Cell<f64>,
    value_xz01: Cell<f64>,
    value_xz11: Cell<f64>,
    value_z0: Cell<f64>,
    value_z1: Cell<f64>,
    value: Cell<f64>,
    ctx: Rc<Ctx>,
    cell_width: i32,
    cell_height: i32,
}

impl InterpolatorState {
    fn new(
        inner: DfRef,
        ctx: Rc<Ctx>,
        cell_width: i32,
        cell_height: i32,
        cell_count_xz: i32,
        cell_count_y: i32,
    ) -> Self {
        let allocate = || {
            (0..=cell_count_xz)
                .map(|_| vec![0.0f64; (cell_count_y + 1) as usize])
                .collect::<Vec<_>>()
        };
        Self {
            inner,
            slice0: RefCell::new(allocate()),
            slice1: RefCell::new(allocate()),
            noise000: Cell::new(0.0),
            noise001: Cell::new(0.0),
            noise100: Cell::new(0.0),
            noise101: Cell::new(0.0),
            noise010: Cell::new(0.0),
            noise011: Cell::new(0.0),
            noise110: Cell::new(0.0),
            noise111: Cell::new(0.0),
            value_xz00: Cell::new(0.0),
            value_xz10: Cell::new(0.0),
            value_xz01: Cell::new(0.0),
            value_xz11: Cell::new(0.0),
            value_z0: Cell::new(0.0),
            value_z1: Cell::new(0.0),
            value: Cell::new(0.0),
            ctx,
            cell_width,
            cell_height,
        }
    }

    /// `NoiseInterpolator.selectCellYZ`.
    fn select_cell_yz(&self, y: i32, z: i32) {
        let s0 = self.slice0.borrow();
        let s1 = self.slice1.borrow();
        let (y, z) = (y as usize, z as usize);
        self.noise000.set(s0[z][y]);
        self.noise001.set(s0[z + 1][y]);
        self.noise100.set(s1[z][y]);
        self.noise101.set(s1[z + 1][y]);
        self.noise010.set(s0[z][y + 1]);
        self.noise011.set(s0[z + 1][y + 1]);
        self.noise110.set(s1[z][y + 1]);
        self.noise111.set(s1[z + 1][y + 1]);
    }

    /// `NoiseInterpolator.updateForY`.
    #[inline]
    fn update_for_y(&self, t: f64) {
        self.value_xz00
            .set(lerp(t, self.noise000.get(), self.noise010.get()));
        self.value_xz10
            .set(lerp(t, self.noise100.get(), self.noise110.get()));
        self.value_xz01
            .set(lerp(t, self.noise001.get(), self.noise011.get()));
        self.value_xz11
            .set(lerp(t, self.noise101.get(), self.noise111.get()));
    }

    /// `NoiseInterpolator.updateForX`.
    #[inline]
    fn update_for_x(&self, t: f64) {
        self.value_z0
            .set(lerp(t, self.value_xz00.get(), self.value_xz10.get()));
        self.value_z1
            .set(lerp(t, self.value_xz01.get(), self.value_xz11.get()));
    }

    /// `NoiseInterpolator.updateForZ`.
    #[inline]
    fn update_for_z(&self, t: f64) {
        self.value
            .set(lerp(t, self.value_z0.get(), self.value_z1.get()));
    }

    /// `NoiseInterpolator.compute`.
    pub fn compute(&self, p: Point, in_chunk: bool) -> f64 {
        if !in_chunk {
            return self.inner.compute_ctx(p, false);
        }
        let (interpolating, filling, ix, iy, iz) = (
            self.ctx.interpolating.get(),
            self.ctx.filling_cell.get(),
            self.ctx.in_cell_x.get(),
            self.ctx.in_cell_y.get(),
            self.ctx.in_cell_z.get(),
        );
        // Java lève IllegalStateException hors boucle ; repli documenté : on
        // évalue directement (jamais atteint par le remplissage de chunk).
        if !interpolating {
            return self.inner.compute_ctx(p, false);
        }
        if filling {
            lerp3(
                ix as f64 / self.cell_width as f64,
                iy as f64 / self.cell_height as f64,
                iz as f64 / self.cell_width as f64,
                self.noise000.get(),
                self.noise100.get(),
                self.noise010.get(),
                self.noise110.get(),
                self.noise001.get(),
                self.noise101.get(),
                self.noise011.get(),
                self.noise111.get(),
            )
        } else {
            self.value.get()
        }
    }

    /// Mise à jour complète `updateForY` + `updateForX` + `updateForZ` en un
    /// seul passage, sans écrire les cellules intermédiaires `value_xz*` /
    /// `value_z*` : le résultat stocké dans `value` est bit à bit identique à
    /// la chaîne des trois mises à jour (même ordre d'opérations flottantes :
    /// y d'abord, puis x, puis z).
    #[inline]
    fn update_xyz(&self, tx: f64, ty: f64, tz: f64) {
        let y00 = lerp(ty, self.noise000.get(), self.noise010.get());
        let y10 = lerp(ty, self.noise100.get(), self.noise110.get());
        let y01 = lerp(ty, self.noise001.get(), self.noise011.get());
        let y11 = lerp(ty, self.noise101.get(), self.noise111.get());
        let z0 = lerp(tx, y00, y10);
        let z1 = lerp(tx, y01, y11);
        self.value.set(lerp(tz, z0, z1));
    }

    fn swap_slices(&self) {
        let mut s0 = self.slice0.borrow_mut();
        let mut s1 = self.slice1.borrow_mut();
        std::mem::swap(&mut *s0, &mut *s1);
    }
}

/// `NoiseChunk.FlatCache` : valeurs sur la grille quart `(noiseSizeXZ+1)²`.
#[derive(Debug)]
pub struct FlatCacheState {
    inner: DfRef,
    values: Vec<f64>,
    side: i32,
    first_noise_x: i32,
    first_noise_z: i32,
}

impl FlatCacheState {
    fn new(inner: DfRef, first_noise_x: i32, first_noise_z: i32, noise_size_xz: i32) -> Self {
        let side = noise_size_xz + 1;
        let mut values = vec![0.0f64; (side * side) as usize];
        for i in 0..side {
            let x = quart_to_block(first_noise_x + i);
            for l in 0..side {
                let z = quart_to_block(first_noise_z + l);
                values[(i * side + l) as usize] = inner.compute_ctx(Point { x, y: 0, z }, false);
            }
        }
        Self {
            inner,
            values,
            side,
            first_noise_x,
            first_noise_z,
        }
    }

    /// `NoiseChunk.FlatCache.compute`.
    pub fn compute(&self, p: Point, in_chunk: bool) -> f64 {
        let i = quart_from_block(p.x);
        let j = quart_from_block(p.z);
        let k = i - self.first_noise_x;
        let l = j - self.first_noise_z;
        if k >= 0 && l >= 0 && k < self.side && l < self.side {
            self.values[(k * self.side + l) as usize]
        } else {
            self.inner.compute_ctx(p, in_chunk)
        }
    }
}

/// `NoiseChunk.Cache2D` (cache par colonne `(x, z)`).
#[derive(Debug)]
pub struct Cache2DState {
    inner: DfRef,
    last_pos: Cell<Option<(i32, i32)>>,
    last_value: Cell<f64>,
}

impl Cache2DState {
    fn new(inner: DfRef) -> Self {
        Self {
            inner,
            last_pos: Cell::new(None),
            last_value: Cell::new(0.0),
        }
    }

    /// `NoiseChunk.Cache2D.compute`.
    pub fn compute(&self, p: Point, in_chunk: bool) -> f64 {
        let key = (p.x, p.z);
        if self.last_pos.get() == Some(key) {
            return self.last_value.get();
        }
        let v = self.inner.compute_ctx(p, in_chunk);
        self.last_pos.set(Some(key));
        self.last_value.set(v);
        v
    }
}

/// `NoiseChunk.CacheOnce` (cache par point, indexé par les compteurs
/// d'interpolation du chunk).
#[derive(Debug)]
pub struct CacheOnceState {
    inner: DfRef,
    last_counter: Cell<i64>,
    last_array_counter: Cell<i64>,
    last_value: Cell<f64>,
    last_array: RefCell<Option<Vec<f64>>>,
    ctx: Rc<Ctx>,
}

impl CacheOnceState {
    fn new(inner: DfRef, ctx: Rc<Ctx>) -> Self {
        Self {
            inner,
            last_counter: Cell::new(i64::MIN),
            last_array_counter: Cell::new(i64::MIN),
            last_value: Cell::new(0.0),
            last_array: RefCell::new(None),
            ctx,
        }
    }

    /// `NoiseChunk.CacheOnce.compute`.
    pub fn compute(&self, p: Point, in_chunk: bool) -> f64 {
        if !in_chunk {
            return self.inner.compute_ctx(p, false);
        }
        let (counter, array_counter, array_index) = (
            self.ctx.interpolation_counter.get(),
            self.ctx.array_interpolation_counter.get(),
            self.ctx.array_index.get(),
        );
        if let Some(arr) = self.last_array.borrow().as_ref() {
            if self.last_array_counter.get() == array_counter {
                return arr[array_index as usize];
            }
        }
        if self.last_counter.get() == counter {
            return self.last_value.get();
        }
        self.last_counter.set(counter);
        let v = self.inner.compute_ctx(p, true);
        self.last_value.set(v);
        v
    }
}

/// `NoiseChunk.CacheAllInCell` : tableau `cellWidth × cellHeight × cellWidth`
/// rempli à chaque cellule (`fillArray`) puis lu par coordonnées in-cell.
#[derive(Debug)]
pub struct CellCacheState {
    inner: DfRef,
    values: RefCell<Vec<f64>>,
    ctx: Rc<Ctx>,
    cell_width: i32,
    cell_height: i32,
}

impl CellCacheState {
    fn new(inner: DfRef, ctx: Rc<Ctx>, cell_width: i32, cell_height: i32) -> Self {
        let len = (cell_width * cell_width * cell_height) as usize;
        Self {
            inner,
            values: RefCell::new(vec![0.0; len]),
            ctx,
            cell_width,
            cell_height,
        }
    }

    /// `NoiseChunk.CacheAllInCell.compute`.
    pub fn compute(&self, p: Point, in_chunk: bool) -> f64 {
        if !in_chunk {
            return self.inner.compute_ctx(p, false);
        }
        let (interpolating, i, j, k) = (
            self.ctx.interpolating.get(),
            self.ctx.in_cell_x.get(),
            self.ctx.in_cell_y.get(),
            self.ctx.in_cell_z.get(),
        );
        if !interpolating {
            return self.inner.compute_ctx(p, false);
        }
        if i >= 0
            && j >= 0
            && k >= 0
            && i < self.cell_width
            && j < self.cell_height
            && k < self.cell_width
        {
            let idx = ((self.cell_height - 1 - j) * self.cell_width + i) * self.cell_width + k;
            self.values.borrow()[idx as usize]
        } else {
            self.inner.compute_ctx(p, false)
        }
    }

    /// Emprunte le tableau dense de la cellule courante (rempli par
    /// `select_cell_yz`) : le remplissage de chunk lit la densité sans repasser
    /// par `DensityFunction::compute_ctx` ni par le contexte emprunté à chaque
    /// voxel. Index : `((cellHeight - 1 - inCellY) * cellWidth + inCellX) *
    /// cellWidth + inCellZ` (même formule que [`Self::compute`]).
    #[inline]
    pub(crate) fn borrow_values(&self) -> std::cell::Ref<'_, Vec<f64>> {
        self.values.borrow()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// `NoiseChunk`
// ─────────────────────────────────────────────────────────────────────────────

/// Visiteur `NoiseChunk.wrap` : remplace les marqueurs par leurs nœuds locaux.
pub struct ChunkWrapVisitor {
    ctx: Rc<Ctx>,
    interpolators: Vec<Rc<InterpolatorState>>,
    cell_caches: Vec<Rc<CellCacheState>>,
    /// Mémoïsation par nœud d'origine (identité) : un sous-graphe partagé
    /// n'est mappé qu'une fois (les `Holder` multiples vers la même fonction
    /// nommée ne dupliquent plus les wrappers/tableaux `flat_cache`).
    memo: HashMap<usize, DfRef, std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>>,
    cell_width: i32,
    cell_height: i32,
    cell_count_xz: i32,
    cell_count_y: i32,
    first_noise_x: i32,
    first_noise_z: i32,
    noise_size_xz: i32,
}

impl DfVisitor for ChunkWrapVisitor {
    fn lookup(&self, node: &DfRef) -> Option<DfRef> {
        self.memo.get(&(Rc::as_ptr(node) as usize)).cloned()
    }

    fn store(&mut self, node: &DfRef, mapped: DfRef) {
        self.memo.insert(Rc::as_ptr(node) as usize, mapped);
    }

    fn apply(&mut self, node: DfRef) -> DfRef {
        match node.kind() {
            Kind::Interpolated(inner) => {
                let st = Rc::new(InterpolatorState::new(
                    inner.clone(),
                    self.ctx.clone(),
                    self.cell_width,
                    self.cell_height,
                    self.cell_count_xz,
                    self.cell_count_y,
                ));
                self.interpolators.push(st.clone());
                DensityFunction::new(Kind::ChunkInterpolator(st))
            }
            Kind::FlatCache(inner) => {
                let st = Rc::new(FlatCacheState::new(
                    inner.clone(),
                    self.first_noise_x,
                    self.first_noise_z,
                    self.noise_size_xz,
                ));
                DensityFunction::new(Kind::ChunkFlatCache(st))
            }
            Kind::Cache2D(inner) => {
                let st = Rc::new(Cache2DState::new(inner.clone()));
                DensityFunction::new(Kind::ChunkCache2D(st))
            }
            Kind::CacheOnce(inner) => {
                let st = Rc::new(CacheOnceState::new(inner.clone(), self.ctx.clone()));
                DensityFunction::new(Kind::ChunkCacheOnce(st))
            }
            Kind::CacheAllInCell(inner) => {
                let st = Rc::new(CellCacheState::new(
                    inner.clone(),
                    self.ctx.clone(),
                    self.cell_width,
                    self.cell_height,
                ));
                self.cell_caches.push(st.clone());
                DensityFunction::new(Kind::ChunkCellCache(st))
            }
            // `NoiseChunk.wrapNew` : HolderHolder → la fonction référencée.
            Kind::Holder(inner) => inner.clone(),
            _ => node,
        }
    }
}

/// `NoiseChunk.preliminarySurfaceLevel` : niveau de surface préliminaire
/// (premier y, de haut en bas par pas de `cellHeight`, où
/// `initial_density_without_jaggedness > 0.390625`), mémoïsé par colonne quart.
pub struct PreliminarySurface {
    initial_density: DfRef,
    cache: RefCell<
        HashMap<(i32, i32), i32, std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>>,
    >,
    min_y: i32,
    height: i32,
    cell_height: i32,
}

impl PreliminarySurface {
    pub fn new(initial_density: DfRef, min_y: i32, height: i32, cell_height: i32) -> Self {
        Self {
            initial_density,
            cache: RefCell::new(HashMap::default()),
            min_y,
            height,
            cell_height,
        }
    }

    /// `NoiseChunk.preliminarySurfaceLevel(x, z)`.
    pub fn level(&self, x: i32, z: i32) -> i32 {
        let i = quart_to_block(quart_from_block(x));
        let j = quart_to_block(quart_from_block(z));
        if let Some(v) = self.cache.borrow().get(&(i, j)) {
            return *v;
        }
        let mut y = self.min_y + self.height;
        let value = loop {
            if y < self.min_y {
                break i32::MAX;
            }
            if self
                .initial_density
                .compute_ctx(Point { x: i, y, z: j }, false)
                > 0.390625
            {
                break y;
            }
            y -= self.cell_height;
        };
        self.cache.borrow_mut().insert((i, j), value);
        value
    }
}

/// `NoiseChunk` : une instance par chunk (ou par colonne pour `getBaseHeight`).
pub struct NoiseChunk {
    pub settings: NoiseSettings,
    pub cell_width: i32,
    pub cell_height: i32,
    pub cell_count_xz: i32,
    pub cell_count_y: i32,
    pub cell_noise_min_y: i32,
    pub first_cell_x: i32,
    pub first_cell_z: i32,
    pub first_noise_x: i32,
    pub first_noise_z: i32,
    pub noise_size_xz: i32,
    ctx: Rc<Ctx>,
    interpolators: Vec<Rc<InterpolatorState>>,
    cell_caches: Vec<Rc<CellCacheState>>,
    /// `initialDensityNoJaggedness` (mappé).
    pub initial_density_no_jaggedness: DfRef,
    /// `cacheAllInCell(add(finalDensity, beardifier))` (mappé).
    pub density: DfRef,
    /// Cache dense `cache_all_in_cell` de la densité finale (`density` est
    /// toujours `ChunkCellCache` dans le routeur Vanilla) : accès direct pendant
    /// `fillFromNoise` sans traversée du graphe.
    density_cache: Option<Rc<CellCacheState>>,
    pub aquifer: ChunkAquifer,
    pub ore_veinifier: Option<OreVeinifier>,
    /// `NoiseChunk.preliminarySurfaceLevel` partagé par l'aquifère, la surface
    /// et les carvers (comme l'instance unique Java mise en cache par chunk).
    pub preliminary: Rc<PreliminarySurface>,
}

/// Mode de remplissage d'un tableau (`ContextProvider` Java).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FillKind {
    /// `sliceFillingContextProvider.forIndex` (remplissage des tranches).
    Slice,
    /// `NoiseChunk.fillAllDirectly` (remplissage d'une cellule).
    Cell,
}

impl NoiseChunk {
    /// `NoiseChunk.forChunk` / `new NoiseChunk(...)`.
    #[allow(clippy::too_many_arguments)]
    pub fn for_chunk(
        cell_count_xz: i32,
        min_block_x: i32,
        min_block_z: i32,
        router: &NoiseRouter,
        settings: &NoiseSettings,
        aquifers_enabled: bool,
        ore_veins_enabled: bool,
        fluid_picker: GlobalFluidPicker,
        aquifer_random: PositionalFactory,
        ore_random: PositionalFactory,
        beardifier: Option<Rc<super::structure::beardifier::Beardifier>>,
    ) -> Self {
        let cell_width = settings.cell_width();
        let cell_height = settings.cell_height();
        let cell_count_y = settings.height.div_euclid(cell_height);
        let cell_noise_min_y = settings.min_y.div_euclid(cell_height);
        let first_cell_x = min_block_x.div_euclid(cell_width);
        let first_cell_z = min_block_z.div_euclid(cell_width);
        let first_noise_x = quart_from_block(min_block_x);
        let first_noise_z = quart_from_block(min_block_z);
        let noise_size_xz = quart_from_block(cell_count_xz * cell_width);

        let ctx = Rc::new(Ctx::default());
        let mut visitor = ChunkWrapVisitor {
            ctx: ctx.clone(),
            interpolators: Vec::new(),
            cell_caches: Vec::new(),
            memo: HashMap::default(),
            cell_width,
            cell_height,
            cell_count_xz,
            cell_count_y,
            first_noise_x,
            first_noise_z,
            noise_size_xz,
        };

        // `noiserouter1 = noiserouter.mapAll(this::wrap)` (les 15 champs).
        let barrier = map_all(&router.barrier, &mut visitor);
        let fluid_level_floodedness = map_all(&router.fluid_level_floodedness, &mut visitor);
        let fluid_level_spread = map_all(&router.fluid_level_spread, &mut visitor);
        let lava = map_all(&router.lava, &mut visitor);
        let erosion = map_all(&router.erosion, &mut visitor);
        let depth = map_all(&router.depth, &mut visitor);
        let initial_density_no_jaggedness =
            map_all(&router.initial_density_without_jaggedness, &mut visitor);
        let final_density = map_all(&router.final_density, &mut visitor);
        let vein_toggle = map_all(&router.vein_toggle, &mut visitor);
        let vein_ridged = map_all(&router.vein_ridged, &mut visitor);
        let vein_gap = map_all(&router.vein_gap, &mut visitor);

        // `cacheAllInCell(add(finalDensity, BeardifierMarker)).mapAll(this::wrap)` :
        // le marqueur est remplacé par la fonction réelle (`NoiseChunk.wrap`,
        // `this.beardifier`) — vide si le chunk ne voit aucune structure.
        let beardifier = beardifier
            .unwrap_or_else(|| Rc::new(super::structure::beardifier::Beardifier::empty()));
        let with_beardifier = DensityFunction::new(Kind::Add(
            final_density,
            DensityFunction::new(Kind::Beardifier(beardifier)),
        ));
        let density = visitor.apply(DensityFunction::new(Kind::CacheAllInCell(with_beardifier)));
        let density_cache = match density.kind() {
            Kind::ChunkCellCache(st) => Some(st.clone()),
            _ => None,
        };

        let interpolators = std::mem::take(&mut visitor.interpolators);
        let cell_caches = std::mem::take(&mut visitor.cell_caches);

        let preliminary = Rc::new(PreliminarySurface::new(
            initial_density_no_jaggedness.clone(),
            settings.min_y,
            settings.height,
            cell_height,
        ));
        let aquifer = if aquifers_enabled {
            ChunkAquifer::Noise(Box::new(NoiseBasedAquifer::new(
                preliminary.clone(),
                barrier,
                fluid_level_floodedness,
                fluid_level_spread,
                lava,
                erosion,
                depth,
                aquifer_random,
                min_block_x,
                min_block_z,
                settings.min_y,
                settings.height,
                fluid_picker,
            )))
        } else {
            ChunkAquifer::Disabled(DisabledAquifer::new(fluid_picker))
        };
        let ore_veinifier = if ore_veins_enabled {
            Some(OreVeinifier::new(
                vein_toggle,
                vein_ridged,
                vein_gap,
                ore_random,
            ))
        } else {
            None
        };

        Self {
            settings: *settings,
            cell_width,
            cell_height,
            cell_count_xz,
            cell_count_y,
            cell_noise_min_y,
            first_cell_x,
            first_cell_z,
            first_noise_x,
            first_noise_z,
            noise_size_xz,
            ctx,
            interpolators,
            cell_caches,
            initial_density_no_jaggedness,
            density,
            density_cache,
            aquifer,
            ore_veinifier,
            preliminary,
        }
    }
    /// `NoiseChunk.blockX/blockY/blockZ` (contexte courant).
    pub fn block_pos(&self) -> Point {
        self.ctx.block_pos()
    }

    /// `NoiseChunk.initializeForFirstCellX`.
    pub fn initialize_for_first_cell_x(&mut self) {
        assert!(
            !self.ctx.interpolating.get(),
            "début d'interpolation sur un chunk déjà actif"
        );
        self.ctx.interpolating.set(true);
        self.ctx.interpolation_counter.set(0);
        self.fill_slice(true, self.first_cell_x);
    }

    /// `NoiseChunk.advanceCellX`.
    pub fn advance_cell_x(&mut self, k: i32) {
        self.fill_slice(false, self.first_cell_x + k + 1);
        self.ctx
            .cell_start_block_x
            .set((self.first_cell_x + k) * self.cell_width);
    }

    /// `NoiseChunk.fillSlice`.
    fn fill_slice(&mut self, first: bool, x_cell: i32) {
        self.ctx.cell_start_block_x.set(x_cell * self.cell_width);
        self.ctx.in_cell_x.set(0);
        for i in 0..=self.cell_count_xz {
            let z_cell = self.first_cell_z + i;
            self.ctx.cell_start_block_z.set(z_cell * self.cell_width);
            self.ctx.in_cell_z.set(0);
            self.ctx
                .array_interpolation_counter
                .set(self.ctx.array_interpolation_counter.get() + 1);
            for interp in &self.interpolators {
                let inner = interp.inner.clone();
                if first {
                    let mut slices = interp.slice0.borrow_mut();
                    let array = &mut slices[i as usize];
                    self.fill_array(&inner, array, FillKind::Slice);
                } else {
                    let mut slices = interp.slice1.borrow_mut();
                    let array = &mut slices[i as usize];
                    self.fill_array(&inner, array, FillKind::Slice);
                }
            }
        }
        self.ctx
            .array_interpolation_counter
            .set(self.ctx.array_interpolation_counter.get() + 1);
    }

    /// `NoiseChunk.selectCellYZ`.
    pub fn select_cell_yz(&mut self, y: i32, z: i32) {
        for interp in &self.interpolators {
            interp.select_cell_yz(y, z);
        }
        self.ctx.filling_cell.set(true);
        self.ctx
            .cell_start_block_y
            .set((y + self.cell_noise_min_y) * self.cell_height);
        self.ctx
            .cell_start_block_z
            .set((self.first_cell_z + z) * self.cell_width);
        self.ctx
            .array_interpolation_counter
            .set(self.ctx.array_interpolation_counter.get() + 1);
        for cache in &self.cell_caches {
            let inner = cache.inner.clone();
            let mut values = cache.values.borrow_mut();
            self.fill_array(&inner, &mut values, FillKind::Cell);
        }
        self.ctx
            .array_interpolation_counter
            .set(self.ctx.array_interpolation_counter.get() + 1);
        self.ctx.filling_cell.set(false);
    }

    /// `NoiseChunk.updateForY`.
    #[inline]
    pub fn update_for_y(&mut self, y: i32, t: f64) {
        self.ctx
            .in_cell_y
            .set(y - self.ctx.cell_start_block_y.get());
        for interp in &self.interpolators {
            interp.update_for_y(t);
        }
    }

    /// `NoiseChunk.updateForX`.
    #[inline]
    pub fn update_for_x(&mut self, x: i32, t: f64) {
        self.ctx
            .in_cell_x
            .set(x - self.ctx.cell_start_block_x.get());
        for interp in &self.interpolators {
            interp.update_for_x(t);
        }
    }

    /// `NoiseChunk.updateForZ`.
    #[inline]
    pub fn update_for_z(&mut self, z: i32, t: f64) {
        self.ctx
            .in_cell_z
            .set(z - self.ctx.cell_start_block_z.get());
        self.ctx
            .interpolation_counter
            .set(self.ctx.interpolation_counter.get() + 1);
        for interp in &self.interpolators {
            interp.update_for_z(t);
        }
    }

    /// `NoiseChunk.swapSlices`.
    pub fn swap_slices(&mut self) {
        for interp in &self.interpolators {
            interp.swap_slices();
        }
    }

    /// Fixe la position du voxel courant dans le contexte sans recalculer les
    /// interpolateurs (`in_cell_*` + compteur d'interpolation, comme la partie
    /// contexte de `updateForY/X/Z`). Utilisé par le remplissage de chunk :
    /// l'aquifère et les caches lisent le contexte, mais les interpolateurs ne
    /// servent qu'au filon de minerai (rafraîchis à la demande par
    /// [`Self::refresh_interpolators`]).
    #[inline]
    pub fn set_block_pos(&mut self, x: i32, y: i32, z: i32) {
        let ctx = &self.ctx;
        ctx.in_cell_x.set(x - ctx.cell_start_block_x.get());
        ctx.in_cell_y.set(y - ctx.cell_start_block_y.get());
        ctx.in_cell_z.set(z - ctx.cell_start_block_z.get());
        ctx.interpolation_counter
            .set(ctx.interpolation_counter.get() + 1);
    }

    /// Même effet que [`Self::set_block_pos`] quand les coordonnées dans la
    /// cellule courante sont déjà connues (boucle de remplissage de chunk) :
    /// évite trois lectures de `cell_start_*` et trois soustractions par voxel.
    #[inline]
    pub fn set_cell_offset(&mut self, in_cell_x: i32, in_cell_y: i32, in_cell_z: i32) {
        let ctx = &self.ctx;
        ctx.in_cell_x.set(in_cell_x);
        ctx.in_cell_y.set(in_cell_y);
        ctx.in_cell_z.set(in_cell_z);
        ctx.interpolation_counter
            .set(ctx.interpolation_counter.get() + 1);
    }

    /// Variante de [`Self::set_cell_offset`] suivie du rafraîchissement des
    /// interpolateurs, avec les fractions calculées directement depuis les
    /// décalages dans la cellule (sans relire `in_cell_*` dans le contexte).
    #[inline]
    pub fn set_cell_offset_and_refresh(
        &mut self,
        in_cell_x: i32,
        in_cell_y: i32,
        in_cell_z: i32,
    ) {
        self.set_cell_offset(in_cell_x, in_cell_y, in_cell_z);
        if !self.interpolators.is_empty() {
            let tx = in_cell_x as f64 / self.cell_width as f64;
            let ty = in_cell_y as f64 / self.cell_height as f64;
            let tz = in_cell_z as f64 / self.cell_width as f64;
            for interp in &self.interpolators {
                interp.update_xyz(tx, ty, tz);
            }
        }
    }

    /// Recalcule les valeurs des interpolateurs pour la position courante du
    /// contexte (`in_cell_x/y/z`) : équivalent de
    /// `update_for_y` + `update_for_x` + `update_for_z`, en un seul passage.
    #[inline]
    pub fn refresh_interpolators(&mut self) {
        if self.interpolators.is_empty() {
            return;
        }
        let tx = self.ctx.in_cell_x.get() as f64 / self.cell_width as f64;
        let ty = self.ctx.in_cell_y.get() as f64 / self.cell_height as f64;
        let tz = self.ctx.in_cell_z.get() as f64 / self.cell_width as f64;
        for interp in &self.interpolators {
            interp.update_xyz(tx, ty, tz);
        }
    }

    /// `NoiseChunk.stopInterpolation`.
    pub fn stop_interpolation(&mut self) {
        assert!(
            self.ctx.interpolating.get(),
            "fin d'interpolation sur un chunk inactif"
        );
        self.ctx.interpolating.set(false);
    }

    /// `NoiseChunk.getInterpolatedState` : `blockStateRule.calculate(this)`
    /// (aquifère puis filons de minerai ; `None` = bloc par défaut).
    pub fn get_interpolated_state(&self) -> Option<u16> {
        let p = self.block_pos();
        let density = self.density.compute_ctx(p, true);
        self.state_from_density(p, density)
    }

    /// `MaterialRuleList.calculate` à partir d'une densité déjà connue
    /// (aquifère puis filons ; `None` = bloc par défaut).
    #[inline]
    pub(crate) fn state_from_density(&self, p: Point, density: f64) -> Option<u16> {
        if let Some(substance) = self.aquifer.compute_substance(p, density) {
            return Some(substance);
        }
        if let Some(veins) = &self.ore_veinifier {
            return veins.compute(p);
        }
        None
    }

    /// Cache dense de la densité finale (emprunté une fois par cellule pendant
    /// le remplissage : `borrow_values()[idx]` avec
    /// `idx = ((cellHeight - 1 - k2) * cellWidth + k3) * cellWidth + j4`).
    #[inline]
    pub(crate) fn density_cell_cache(&self) -> Option<Rc<CellCacheState>> {
        self.density_cache.clone()
    }

    /// `DensityFunction.ContextProvider.fillAllDirectly` / `forIndex`.
    fn fill_all_directly(&self, df: &DfRef, array: &mut [f64], kind: FillKind) {
        match kind {
            FillKind::Slice => {
                for (index, slot) in array.iter_mut().enumerate() {
                    let cell_height = self.cell_height;
                    let cell_noise_min_y = self.cell_noise_min_y;
                    self.ctx
                        .cell_start_block_y
                        .set((index as i32 + cell_noise_min_y) * cell_height);
                    self.ctx
                        .interpolation_counter
                        .set(self.ctx.interpolation_counter.get() + 1);
                    self.ctx.in_cell_y.set(0);
                    self.ctx.array_index.set(index as i32);
                    let pos = self.ctx.block_pos();
                    *slot = df.compute_ctx(pos, true);
                }
            }
            FillKind::Cell => {
                let mut index = 0usize;
                for i in (0..self.cell_height).rev() {
                    self.ctx.in_cell_y.set(i);
                    for j in 0..self.cell_width {
                        self.ctx.in_cell_x.set(j);
                        for k in 0..self.cell_width {
                            self.ctx.in_cell_z.set(k);
                            self.ctx.array_index.set(index as i32);
                            let pos = self.ctx.block_pos();
                            array[index] = df.compute_ctx(pos, true);
                            index += 1;
                        }
                    }
                }
            }
        }
    }

    /// `DensityFunction.fillArray` : dispatch fidèle aux `fillArray` Java
    /// (`NoiseInterpolator`, `CacheOnce`, `Cache2D`, `FlatCache`, `CacheAllInCell`).
    fn fill_array(&self, df: &DfRef, array: &mut [f64], kind: FillKind) {
        match df.kind() {
            Kind::ChunkInterpolator(st) => {
                if self.ctx.filling_cell.get() {
                    self.fill_all_directly(df, array, kind);
                } else {
                    let inner = st.inner.clone();
                    self.fill_array(&inner, array, kind);
                }
            }
            Kind::ChunkCacheOnce(st) => {
                let array_counter = self.ctx.array_interpolation_counter.get();
                let reuse = {
                    let last = st.last_array.borrow();
                    if st.last_array_counter.get() == array_counter {
                        last.as_ref().map(|arr| arr.clone())
                    } else {
                        None
                    }
                };
                if let Some(arr) = reuse {
                    let n = array.len().min(arr.len());
                    array[..n].copy_from_slice(&arr[..n]);
                } else {
                    let inner = st.inner.clone();
                    self.fill_array(&inner, array, kind);
                    let mut last = st.last_array.borrow_mut();
                    match last.as_mut() {
                        Some(existing) if existing.len() == array.len() => {
                            existing.copy_from_slice(array);
                        }
                        _ => *last = Some(array.to_vec()),
                    }
                    st.last_array_counter.set(array_counter);
                }
            }
            Kind::ChunkCache2D(st) => {
                let inner = st.inner.clone();
                self.fill_array(&inner, array, kind);
            }
            Kind::ChunkFlatCache(_) | Kind::ChunkCellCache(_) => {
                self.fill_all_directly(df, array, kind);
            }
            _ => self.fill_all_directly(df, array, kind),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::chunk_gen::OverworldGenerator;

    /// **Validation bit-à-bit de l'interpolation** : chaque valeur de tranche
    /// remplie par `fillSlice` doit être exactement la valeur du nœud interne
    /// au coin de cellule (évaluation ponctuelle), et cette valeur doit être
    /// identique à celle du routeur brut (P2a, cross-validé Java).
    #[test]
    fn interpolator_corners_match_raw_router_bit_for_bit() {
        let generator = OverworldGenerator::load(1234).expect("données worldgen");
        let mut nc = generator.noise_chunk(0, 0, 4);
        nc.initialize_for_first_cell_x();
        assert!(!nc.interpolators.is_empty(), "au moins un interpolated");
        for interp in &nc.interpolators {
            let s0 = interp.slice0.borrow();
            for z in 0..=nc.cell_count_xz as usize {
                let z_world = (nc.first_cell_z + z as i32) * nc.cell_width;
                for y in 0..=nc.cell_count_y as usize {
                    let y_world = (y as i32 + nc.cell_noise_min_y) * nc.cell_height;
                    let p = Point {
                        x: nc.first_cell_x * nc.cell_width,
                        y: y_world,
                        z: z_world,
                    };
                    let raw = interp.inner.compute(p);
                    assert_eq!(
                        s0[z][y].to_bits(),
                        raw.to_bits(),
                        "tranche (y={y_world}, z={z_world})"
                    );
                }
            }
        }
        // Le nœud `cache_all_in_cell` mappé doit coïncider ponctuellement avec
        // le routeur brut (P2a) : la valeur de `final_density` à un point hors
        // boucle de chunk est identique.
        let p = Point { x: 8, y: 70, z: -3 };
        let raw_router = generator.router.final_density.compute(p);
        let mapped_cell = nc.density.compute(p);
        assert_eq!(mapped_cell.to_bits(), raw_router.to_bits());
    }

    /// La cellule 4×8×4 remplit bien `cellWidth × cellHeight × cellWidth`
    /// valeurs et l'évaluation `in_chunk` lit l'index attendu.
    #[test]
    fn cell_cache_indexing_matches_java() {
        let generator = OverworldGenerator::load(7).expect("données worldgen");
        let mut nc = generator.noise_chunk(0, 0, 4);
        nc.initialize_for_first_cell_x();
        nc.advance_cell_x(0);
        nc.select_cell_yz(0, 0);
        assert_eq!(nc.cell_caches.len(), 1);
        let cache = &nc.cell_caches[0];
        let values = cache.values.borrow();
        assert_eq!(
            values.len(),
            (nc.cell_width * nc.cell_height * nc.cell_width) as usize
        );
        // Index Java : ((cellHeight - 1 - inCellY) * cellWidth + inCellX) * cellWidth + inCellZ.
        for (idx, value) in values.iter().enumerate() {
            let in_cell_z = (idx as i32) % nc.cell_width;
            let rest = (idx as i32) / nc.cell_width;
            let in_cell_x = rest % nc.cell_width;
            let in_cell_y = nc.cell_height - 1 - rest / nc.cell_width;
            let p = Point {
                x: nc.first_cell_x * nc.cell_width + in_cell_x,
                y: (0 + nc.cell_noise_min_y) * nc.cell_height + in_cell_y,
                z: nc.first_cell_z * nc.cell_width + in_cell_z,
            };
            // `cache_all_in_cell` : l'index lu correspond exactement.
            nc.ctx.interpolating.set(true);
            nc.ctx.filling_cell.set(false);
            nc.ctx.in_cell_x.set(in_cell_x);
            nc.ctx.in_cell_y.set(in_cell_y);
            nc.ctx.in_cell_z.set(in_cell_z);
            let read = cache.compute(p, true);
            assert_eq!(read.to_bits(), value.to_bits(), "index {idx}");
        }
    }

    /// `InterpolatorState::update_xyz` (chemin fusionné du remplissage de
    /// chunk) donne exactement le même flottant que la chaîne
    /// `update_for_y` + `update_for_x` + `update_for_z`.
    #[test]
    fn update_xyz_egale_la_chaine_des_trois_mises_a_jour() {
        let generator = OverworldGenerator::load(99).expect("données worldgen");
        let mut nc = generator.noise_chunk(0, 0, 4);
        nc.initialize_for_first_cell_x();
        nc.select_cell_yz(0, 0);
        assert!(!nc.interpolators.is_empty());
        let samples = [
            (0.0f64, 0.0f64, 0.0f64),
            (0.25, 0.5, 0.75),
            (0.593, 0.817, 0.211),
            (1.0, 1.0, 1.0),
        ];
        for interp in &nc.interpolators {
            for &(tx, ty, tz) in &samples {
                interp.update_for_y(ty);
                interp.update_for_x(tx);
                interp.update_for_z(tz);
                let chained = interp.value.get();
                interp.update_xyz(tx, ty, tz);
                let fused = interp.value.get();
                assert_eq!(
                    chained.to_bits(),
                    fused.to_bits(),
                    "écart pour ({tx}, {ty}, {tz})"
                );
            }
        }
    }
}
