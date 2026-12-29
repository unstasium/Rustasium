// world/gen/mod.rs — Génération de terrain procédurale avec Perlin Noise
//
// Sous-modules P2a : port fidèle du moteur de densité Vanilla 1.20.1.
// Sous-modules P2b : NoiseChunk (cellules 4×8×4 + interpolation), aquifères,
// filons de minerai, biomes (MultiNoise) et remplissage de chunk Vanilla.
pub mod aquifer;
pub mod biome;
pub mod block_predicate;
pub mod blocks;
pub mod carver;
pub mod chunk_gen;
pub mod density;
pub mod dimension;
pub mod feature;
pub mod mth;
pub mod nbt;
pub mod noise;
pub mod noise_chunk;
pub mod ore_veinifier;
pub mod profile;
pub mod rng;
pub mod router;
pub mod shape_update;
pub mod spline;
pub mod state_provider;
pub mod structure;
pub mod surface;
pub mod tags;
pub mod value_providers;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_chunk;
#[cfg(test)]
mod tests_end;
#[cfg(test)]
mod tests_features;
#[cfg(test)]
mod tests_golden;
#[cfg(test)]
mod tests_nether;
#[cfg(test)]
mod tests_presets;
#[cfg(test)]
mod tests_structures;
#[cfg(test)]
mod tests_surface;
#[cfg(test)]
mod tests_single_biome;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::rc::Rc;

use biome::BiomeId;
use chunk_gen::OverworldGenerator;
use dimension::{Dimension, WorldPreset};

// Cache par graine, dimension, preset de monde et biome fixe (thread-local :
// le générateur contient des `Rc`, et la génération de chunk est appelée depuis
// le thread principal ; un `Option` mémorise les échecs de chargement pour ne
// pas relire les JSON à chaque chunk).
type WorldGenKey = (u8, i64, WorldPreset, Option<BiomeId>);
type WorldGenSlot = Option<Rc<OverworldGenerator>>;

thread_local! {
    static WORLDGEN: RefCell<
        HashMap<WorldGenKey, WorldGenSlot, BuildHasherDefault<crate::world::world::ChunkHasher>>,
    > = RefCell::new(HashMap::default());
    /// Cache à une entrée du dernier générateur résolu : `biome_at_fiddled` et
    /// les teintes de biome du mesher demandent le même générateur des milliers
    /// de fois par colonne. Évite le hachage de la table à chaque appel.
    static LAST_WORLDGEN: RefCell<Option<(WorldGenKey, WorldGenSlot)>> = const { RefCell::new(None) };
}

/// Clé du cache : la dimension est un petit entier stable.
fn dimension_cache_key(dim: Dimension) -> u8 {
    match dim {
        Dimension::Overworld => 0,
        Dimension::Nether => 1,
        Dimension::End => 2,
    }
}

/// Exécute `f` avec le générateur worldgen de `seed` pour `dim`
/// (chargé à la demande). `None` si les données worldgen sont indisponibles
/// (repli de l'appelant).
pub fn with_world_gen_dim<R>(
    seed: i64,
    dim: Dimension,
    f: impl FnOnce(&OverworldGenerator) -> R,
) -> Option<R> {
    world_gen_rc_dim(seed, dim).map(|g| f(&g))
}

/// Exécute `f` avec le générateur de l'**Overworld** de `seed`.
pub fn with_world_gen<R>(seed: i64, f: impl FnOnce(&OverworldGenerator) -> R) -> Option<R> {
    with_world_gen_dim(seed, Dimension::Overworld, f)
}

/// `Rc` du générateur worldgen de `seed`/`dim` (cache thread-local), pour les
/// appelants qui doivent le garder vivant (décoration : `WorldGenRegion`).
///
/// Le preset de monde actif (`chunk_gen::world_preset_for`, presets
/// `large_biomes`/`amplified`/`single_biome_surface`/`flat`) et le biome fixe
/// éventuel (`chunk_gen::fixed_biome_for`) font partie de la clé du cache : un
/// monde normal, un monde `large_biomes`, un monde `amplified` et un monde
/// « biome unique » de même graine ne partagent jamais leur générateur.
pub fn world_gen_rc_dim(seed: i64, dim: Dimension) -> Option<Rc<OverworldGenerator>> {
    let (preset, fixed) = chunk_gen::world_gen_config_for(seed, dim);
    world_gen_rc_dim_with_preset(seed, dim, preset, fixed)
}

/// Variante explicite de [`world_gen_rc_dim`] (utilisée par les tests et les
/// chargements directs du preset `single_biome_surface`).
pub fn world_gen_rc_dim_with_fixed_biome(
    seed: i64,
    dim: Dimension,
    fixed_biome: Option<BiomeId>,
) -> Option<Rc<OverworldGenerator>> {
    let (preset, _) = chunk_gen::world_gen_config_for(seed, dim);
    world_gen_rc_dim_with_preset(seed, dim, preset, fixed_biome)
}

/// Variante explicite avec preset de monde (`large_biomes`, `amplified`…).
pub fn world_gen_rc_dim_with_preset(
    seed: i64,
    dim: Dimension,
    preset: WorldPreset,
    fixed_biome: Option<BiomeId>,
) -> Option<Rc<OverworldGenerator>> {
    let key = (dimension_cache_key(dim), seed, preset, fixed_biome);
    if let Some(hit) = LAST_WORLDGEN.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|(last_key, _)| *last_key == key)
            .map(|(_, slot)| slot.clone())
    }) {
        return hit;
    }
    let slot = WORLDGEN.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache
            .entry(key)
            .or_insert_with(|| {
                OverworldGenerator::load_dimension_with_preset_and_fixed_biome(
                    seed,
                    dim,
                    preset,
                    fixed_biome,
                )
                .ok()
                .map(Rc::new)
            })
            .clone()
    });
    LAST_WORLDGEN.with(|cell| {
        *cell.borrow_mut() = Some((key, slot.clone()));
    });
    slot
}

/// `Rc` du générateur de l'Overworld de `seed` (compatibilité P2).
pub fn world_gen_rc(seed: i64) -> Option<Rc<OverworldGenerator>> {
    world_gen_rc_dim(seed, Dimension::Overworld)
}

/// Remplit `chunk` avec le générateur Vanilla si les données worldgen sont
/// disponibles. Renvoie `false` si l'appelant doit se replier sur
/// [`crate::world::chunk::Chunk::generate_basic_terrain`].
pub fn generate_worldgen_chunk(chunk: &mut crate::world::chunk::Chunk, seed: i64) -> bool {
    with_world_gen(seed, |g| g.generate_chunk(chunk)).is_some()
}

/// Comme [`generate_worldgen_chunk`], mais renvoie aussi le `CarvingMask` de
/// l'étape CARVERS (placement `carving_mask` de la décoration).
pub fn generate_worldgen_chunk_with_mask(
    chunk: &mut crate::world::chunk::Chunk,
    seed: i64,
) -> Option<carver::CarvingMask> {
    generate_worldgen_chunk_with_mask_dim(chunk, seed, Dimension::Overworld)
}

/// Variante par dimension de [`generate_worldgen_chunk_with_mask`].
pub fn generate_worldgen_chunk_with_mask_dim(
    chunk: &mut crate::world::chunk::Chunk,
    seed: i64,
    dim: Dimension,
) -> Option<carver::CarvingMask> {
    with_world_gen_dim(seed, dim, |g| g.generate_chunk_with_mask(chunk))
}

/// Décore un chunk (`ChunkStatus.FEATURES`) dans une région 3×3 déjà
/// verrouillée : features + `FeatureSorter`, RNG positionnel Vanilla.
/// Renvoie le nombre de features posées (0 si les données sont indisponibles).
pub fn decorate_worldgen_chunk(
    region: &mut feature::WorldGenRegion,
    seed: i64,
    center: (i32, i32),
) -> usize {
    decorate_worldgen_chunk_dim(region, seed, Dimension::Overworld, center)
}

/// Variante par dimension de [`decorate_worldgen_chunk`].
pub fn decorate_worldgen_chunk_dim(
    region: &mut feature::WorldGenRegion,
    seed: i64,
    dim: Dimension,
    center: (i32, i32),
) -> usize {
    with_world_gen_dim(seed, dim, |g| {
        let biomes_start = profile::begin();
        let biomes = feature::region_biomes(region, center);
        profile::record(profile::Scope::Biomes, biomes_start);
        let features_start = profile::begin();
        let placed = feature::decorate_chunk(region, &g.features, &biomes, center.0, center.1);
        profile::record(profile::Scope::Features, features_start);
        placed
    })
    .unwrap_or(0)
}

/// Hauteur Vanilla d'une colonne (premier bloc non-air en partant du haut)
/// pour la position de spawn, si les données worldgen sont disponibles.
/// L'ordonnée est un **y local** moteur (0..383), comme `surface_height`.
pub fn worldgen_surface_height(seed: i64, x: i32, z: i32) -> Option<i32> {
    worldgen_surface_height_dim(seed, x, z, Dimension::Overworld)
}

/// Variante par dimension de [`worldgen_surface_height`].
pub fn worldgen_surface_height_dim(seed: i64, x: i32, z: i32, dim: Dimension) -> Option<i32> {
    with_world_gen_dim(seed, dim, |g| g.surface_height_local(x, z))
}

/// Biome Vanilla à un point bloc (échantillonné sur la grille quart, comme
/// `ChunkAccess.fillBiomesFromNoise`), si les données sont disponibles.
pub fn worldgen_biome_at(seed: i64, x: i32, y: i32, z: i32) -> Option<BiomeId> {
    with_world_gen(seed, |g| g.biome_at(x, y, z))
}

/// Clé d'un biome (`minecraft:plains`).
pub fn biome_key(biome_id: BiomeId) -> &'static str {
    biome::biome_key(biome_id)
}

/// `Climate.Sampler.findSpawnPosition` pour une graine : coordonnées monde
/// **(x, z)** du point de spawn Vanilla (`spawn_target` de
/// `noise_settings/overworld.json`, `Climate.SpawnFinder`).
///
/// L'ordonnée n'est pas renvoyée : elle se calcule via la heightmap du chunk
/// généré (`OverworldGenerator::base_height`, ou `TerrainGenerator::surface_height`).
/// Repli documenté `(0, 0)` si les données worldgen sont indisponibles.
pub fn find_spawn(seed: u64) -> (i32, i32) {
    with_world_gen(seed as i64, |g| g.find_spawn()).unwrap_or((0, 0))
}

/// Variante par dimension (le Nether n'a pas de `spawn_target` : `(0, 0)`).
pub fn find_spawn_dim(seed: u64, dim: Dimension) -> (i32, i32) {
    with_world_gen_dim(seed as i64, dim, |g| g.find_spawn()).unwrap_or((0, 0))
}

/// Biome « zoomé » (`BiomeManager.getBiome`, utilisé par les règles de
/// surface) à un point bloc, si les données sont disponibles.
pub fn worldgen_biome_at_fiddled(seed: i64, x: i32, y: i32, z: i32) -> Option<BiomeId> {
    with_world_gen(seed, |g| g.biome_at_fiddled(x, y, z))
}

use crate::world::chunk::{
    BLOCK_AIR, BLOCK_COAL_ORE, BLOCK_DANDELION, BLOCK_DIAMOND_ORE, BLOCK_DIRT, BLOCK_GOLD_ORE,
    BLOCK_GRASS_BLOCK, BLOCK_GRASS_PLANT, BLOCK_IRON_ORE, BLOCK_OAK_LEAVES, BLOCK_OAK_LOG,
    BLOCK_POPPY, BLOCK_REDSTONE_ORE, BLOCK_STONE, BLOCK_WATER, CHUNK_SIZE_X, CHUNK_SIZE_Y,
    CHUNK_SIZE_Z,
};
use ::noise::{Fbm, NoiseFn, Perlin};

/// Générateur de terrain utilisant FBM (Fractional Brownian Motion) sur Perlin Noise
pub struct TerrainGenerator {
    /// Noise principal pour la hauteur du terrain (hills)
    height_noise: Fbm<Perlin>,
    /// Noise pour les détails de surface (small variations)
    detail_noise: Fbm<Perlin>,
    /// Noise pour l'eau (lacs, rivières)
    water_noise: Fbm<Perlin>,
    /// Noise pour les cavernes (optionnel, pour plus tard)
    cave_noise: Fbm<Perlin>,
    /// Hauteur de base du terrain (niveau de la mer approximatif)
    base_height: f64,
    /// Amplitude des collines
    height_amplitude: f64,
    /// Niveau de l'eau (sea level)
    water_level: i32,
    /// Graine du monde **64 bits** (Vanilla Java utilise un `i64` ; le repli
    /// FBM n'utilise que les 32 bits bas, mais le worldgen reçoit la graine
    /// complète).
    seed: i64,
}

impl TerrainGenerator {
    pub fn new(seed: i64) -> Self {
        let fbm_seed = seed as u32;
        let mut height_noise = Fbm::new(fbm_seed);
        height_noise.octaves = 4;
        height_noise.frequency = 0.01;
        height_noise.persistence = 0.5;
        height_noise.lacunarity = 2.0;

        let mut detail_noise = Fbm::new(fbm_seed.wrapping_add(1));
        detail_noise.octaves = 2;
        detail_noise.frequency = 0.05;
        detail_noise.persistence = 0.5;
        detail_noise.lacunarity = 2.0;

        let mut water_noise = Fbm::new(fbm_seed.wrapping_add(3));
        water_noise.octaves = 3;
        water_noise.frequency = 0.02;
        water_noise.persistence = 0.5;
        water_noise.lacunarity = 2.0;

        let mut cave_noise = Fbm::new(fbm_seed.wrapping_add(2));
        cave_noise.octaves = 3;
        cave_noise.frequency = 0.03;
        cave_noise.persistence = 0.5;
        cave_noise.lacunarity = 2.0;

        Self {
            height_noise,
            detail_noise,
            water_noise,
            cave_noise,
            base_height: 64.0,
            height_amplitude: 20.0,
            water_level: 63, // Niveau de la mer
            seed,
        }
    }

    /// Calcule la hauteur de surface à une position monde (X, Z).
    ///
    /// Quand les données worldgen sont disponibles, la hauteur Vanilla réelle
    /// de la colonne est renvoyée (`getBaseHeight`, premier bloc non-air en
    /// partant du haut) : c'est ce qui permet à la position de spawn de
    /// `app/*` de rester cohérente avec le terrain généré (P2b). Sinon, repli
    /// sur le bruit FBM historique.
    pub fn surface_height(&self, world_x: i32, world_z: i32) -> i32 {
        if let Some(h) = worldgen_surface_height(self.seed, world_x, world_z) {
            return h;
        }
        self.fbm_surface_height(world_x, world_z)
    }

    /// Hauteur FBM historique (utilisée par le générateur de repli et les
    /// tests qui ne chargent pas les données worldgen).
    pub fn fbm_surface_height(&self, world_x: i32, world_z: i32) -> i32 {
        let x = world_x as f64;
        let z = world_z as f64;

        // Height noise principal (collines)
        let height = self.height_noise.get([x, z]);

        // Detail noise (petites variations)
        let detail = self.detail_noise.get([x * 2.0, z * 2.0]) * 2.0;

        // Combiner
        let total = height * self.height_amplitude + detail;
        let surface_y = (self.base_height + total).floor() as i32;

        // Clamp entre 0 et 255
        surface_y.clamp(1, CHUNK_SIZE_Y as i32 - 2)
    }

    /// Graine du monde **64 bits** (générateur worldgen P2b).
    pub fn seed(&self) -> i64 {
        self.seed
    }

    /// Remplit un chunk avec le terrain procédural
    pub fn generate_chunk(&self, chunk: &mut crate::world::chunk::Chunk) {
        let chunk_world_x = chunk.chunk_x * CHUNK_SIZE_X as i32;
        let chunk_world_z = chunk.chunk_z * CHUNK_SIZE_Z as i32;

        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                let world_x = chunk_world_x + x as i32;
                let world_z = chunk_world_z + z as i32;

                let surface_y = self.fbm_surface_height(world_x, world_z);

                // Remplir de bas en haut (avec creusement de cavernes)
                for y in 0..=surface_y {
                    let block_id = if y == surface_y {
                        BLOCK_GRASS_BLOCK
                    } else if y >= surface_y - 3 && y < surface_y {
                        BLOCK_DIRT
                    } else {
                        BLOCK_STONE
                    };

                    // Cavernes : deux bruits 3D (spaghetti caves) creusent la pierre.
                    // On épargne la surface (y >= surface_y - 1) pour éviter l'herbe flottante.
                    let carve = y < surface_y - 1 && y > 4 && self.is_cave(world_x, y, world_z);

                    if !carve {
                        chunk.set_block(x, y as usize, z, block_id);
                    }
                }

                // Ajouter de l'eau au-dessus du niveau de l'eau si pas de bloc solide
                for y in (surface_y + 1)..=self.water_level {
                    // Vérifier si c'est un bon endroit pour l'eau (bruit d'eau)
                    let water_noise = self.water_noise.get([
                        world_x as f64 * 0.1,
                        y as f64 * 0.1,
                        world_z as f64 * 0.1,
                    ]);
                    if water_noise > 0.3 {
                        chunk.set_block(x, y as usize, z, BLOCK_WATER);
                    }
                }

                // Au-dessus de la surface = air (déjà initialisé à 0)

                // Décoration : herbes hautes et fleurs sur l'herbe (surface émergée)
                if surface_y > self.water_level && surface_y + 1 < CHUNK_SIZE_Y as i32 {
                    let r = self.rand01(world_x, world_z, 101);
                    if r < 0.18 {
                        // ~18% des colonnes d'herbe reçoivent une plante
                        let plant = if r < 0.12 {
                            BLOCK_GRASS_PLANT
                        } else if r < 0.15 {
                            BLOCK_POPPY
                        } else {
                            BLOCK_DANDELION
                        };
                        chunk.set_block(x, (surface_y + 1) as usize, z, plant);
                    }
                }
            }
        }

        // ===== Minerais =====
        let base_x = chunk.chunk_x * CHUNK_SIZE_X as i32;
        let base_z = chunk.chunk_z * CHUNK_SIZE_Z as i32;
        self.generate_ores(chunk, base_x, base_z);

        // ===== Arbres =====
        // On échantillonne une zone élargie (marge de 2 blocs) autour du chunk pour
        // capter les arbres dont le tronc est dans un chunk voisin mais dont le
        // feuillage déborde dans ce chunk. Le placement est 100% déterministe (graine).
        let margin = 2;
        for wx in (base_x - margin)..(base_x + CHUNK_SIZE_X as i32 + margin) {
            for wz in (base_z - margin)..(base_z + CHUNK_SIZE_Z as i32 + margin) {
                if let Some(trunk_h) = self.tree_at(wx, wz) {
                    let ground_y = self.fbm_surface_height(wx, wz);
                    self.place_tree_into_chunk(chunk, wx, ground_y, wz, trunk_h);
                }
            }
        }

        chunk.dirty = true;
    }

    /// Cavernes "spaghetti" : deux bruits 3D ; on creuse quand les deux sont proches de 0.
    fn is_cave(&self, wx: i32, y: i32, wz: i32) -> bool {
        let x = wx as f64;
        let yy = y as f64 * 2.0; // plus étiré verticalement → tunnels plus horizontaux
        let z = wz as f64;
        let n1 = self.cave_noise.get([x, yy, z]);
        let n2 = self.cave_noise.get([x + 1000.0, yy + 1000.0, z + 1000.0]);
        n1 * n1 + n2 * n2 < 0.055
    }

    /// Génère les filons de minerais dans la pierre (distribution par profondeur).
    fn generate_ores(&self, chunk: &mut crate::world::chunk::Chunk, base_x: i32, base_z: i32) {
        // (bloc, tentatives, taille du filon, y min, y max)
        let ores: &[(u16, u32, i32, i32, i32)] = &[
            (BLOCK_COAL_ORE, 20, 12, 6, 120),
            (BLOCK_IRON_ORE, 12, 9, 6, 64),
            (BLOCK_GOLD_ORE, 3, 6, 6, 32),
            (BLOCK_REDSTONE_ORE, 6, 8, 6, 20),
            (BLOCK_DIAMOND_ORE, 2, 5, 6, 16),
        ];

        for (oi, &(id, tries, size, ymin, ymax)) in ores.iter().enumerate() {
            for a in 0..tries {
                let salt = 200 + oi as u32 * 101 + a;
                let ox = (self.rand01(base_x + a as i32, base_z, salt) * 16.0) as i32;
                let oz = (self.rand01(base_x, base_z + a as i32, salt + 1) * 16.0) as i32;
                let oy = ymin
                    + (self.rand01(base_x + a as i32, base_z + a as i32, salt + 2)
                        * (ymax - ymin) as f64) as i32;

                let mut px = ox;
                let mut py = oy;
                let mut pz = oz;
                for _ in 0..size {
                    if px >= 0
                        && px < CHUNK_SIZE_X as i32
                        && pz >= 0
                        && pz < CHUNK_SIZE_Z as i32
                        && py > 0
                        && py < CHUNK_SIZE_Y as i32
                    {
                        let (ux, uy, uz) = (px as usize, py as usize, pz as usize);
                        if chunk.get_block(ux, uy, uz) == BLOCK_STONE {
                            chunk.set_block(ux, uy, uz, id);
                        }
                    }
                    // Petite marche aléatoire pour former un amas
                    let d = self.rand01(base_x + px * 3 + py, base_z + pz * 5 + py, salt + 7);
                    match (d * 6.0) as i32 {
                        0 => px += 1,
                        1 => px -= 1,
                        2 => py += 1,
                        3 => py -= 1,
                        4 => pz += 1,
                        _ => pz -= 1,
                    }
                }
            }
        }
    }

    /// PRNG déterministe : renvoie une valeur dans [0, 1) pour (x, z, salt).
    fn rand01(&self, x: i32, z: i32, salt: u32) -> f64 {
        let mut h: u64 = (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (z as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ (salt as u64).wrapping_mul(0x1656_67B1_9E37_79F9)
            ^ (self.seed as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        h ^= h >> 33;
        h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        h ^= h >> 33;
        h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
        h ^= h >> 33;
        (h >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Décide si un arbre pousse au sol à (wx, wz). Renvoie la hauteur du tronc.
    fn tree_at(&self, wx: i32, wz: i32) -> Option<i32> {
        let ground = self.fbm_surface_height(wx, wz);
        // Pas d'arbre dans l'eau ni sur les sommets trop hauts
        if ground <= self.water_level || ground >= CHUNK_SIZE_Y as i32 - 12 {
            return None;
        }
        let r = self.rand01(wx, wz, 7);
        if r >= 0.012 {
            // ~1.2% des colonnes → forêts denses mais pas étouffantes
            return None;
        }
        // Hauteur du tronc : 4 ou 5 blocs
        let h = if self.rand01(wx, wz, 11) < 0.5 { 4 } else { 5 };
        Some(h)
    }

    /// Écrit, dans le chunk courant, les blocs d'un arbre dont le tronc est à
    /// (tr_wx, ground_y.., tr_wz). Les blocs hors de ce chunk sont ignorés.
    fn place_tree_into_chunk(
        &self,
        chunk: &mut crate::world::chunk::Chunk,
        tr_wx: i32,
        ground_y: i32,
        tr_wz: i32,
        trunk_h: i32,
    ) {
        let cx = chunk.chunk_x * CHUNK_SIZE_X as i32;
        let cz = chunk.chunk_z * CHUNK_SIZE_Z as i32;

        // Écrit un bloc si dans ce chunk. `only_air` empêche d'écraser des blocs existants.
        let mut put = |wx: i32, wy: i32, wz: i32, id: u16, only_air: bool| {
            let lx = wx - cx;
            let lz = wz - cz;
            if lx < 0 || lx >= CHUNK_SIZE_X as i32 || lz < 0 || lz >= CHUNK_SIZE_Z as i32 {
                return;
            }
            if wy < 0 || wy >= CHUNK_SIZE_Y as i32 {
                return;
            }
            let (lx, wy, lz) = (lx as usize, wy as usize, lz as usize);
            if only_air && chunk.get_block(lx, wy, lz) != BLOCK_AIR {
                return;
            }
            chunk.set_block(lx, wy, lz, id);
        };

        let top_y = ground_y + trunk_h;

        // Feuillage : 2 couches de rayon 2 en haut du tronc, puis 2 couches de rayon 1
        for dy in -2..=1i32 {
            let radius: i32 = if dy <= -1 { 2 } else { 1 };
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    // On laisse la place au tronc (colonne centrale) sur les couches basses
                    if dx == 0 && dz == 0 && dy <= 0 {
                        continue;
                    }
                    // Coins retirés sur les grandes couches (forme arrondie)
                    if radius == 2 && dx.abs() == 2 && dz.abs() == 2 {
                        continue;
                    }
                    // Coins retirés au sommet
                    if radius == 1 && dy == 1 && dx.abs() == 1 && dz.abs() == 1 {
                        continue;
                    }
                    put(tr_wx + dx, top_y + dy, tr_wz + dz, BLOCK_OAK_LEAVES, true);
                }
            }
        }
        // Pointe du feuillage
        put(tr_wx, top_y + 1, tr_wz, BLOCK_OAK_LEAVES, true);

        // Tronc (posé en dernier : écrase le feuillage au centre)
        for y in (ground_y + 1)..=top_y {
            put(tr_wx, y, tr_wz, BLOCK_OAK_LOG, false);
        }
        // Base : herbe sous le tronc → dirt (comme Vanilla)
        put(tr_wx, ground_y, tr_wz, BLOCK_DIRT, false);
    }

    /// Génère une colonne verticale à une position monde (pour rayoncasting, etc.)
    pub fn get_column(&self, world_x: i32, world_z: i32) -> Vec<u16> {
        let surface_y = self.fbm_surface_height(world_x, world_z);
        let mut column = vec![BLOCK_AIR; CHUNK_SIZE_Y];

        for y in 0..=surface_y {
            let y_idx = y as usize;
            column[y_idx] = if y == surface_y {
                BLOCK_GRASS_BLOCK
            } else if y >= surface_y - 3 && y < surface_y {
                BLOCK_DIRT
            } else {
                BLOCK_STONE
            };
        }
        column
    }
}

/// Génère un chunk complet avec le terrain procédural
pub fn generate_terrain_chunk(chunk: &mut crate::world::chunk::Chunk, seed: u32) {
    let generator = TerrainGenerator::new(seed as i64);
    generator.generate_chunk(chunk);
}
