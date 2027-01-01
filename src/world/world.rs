// world/world.rs - World Manager multi-chunks avec générateur procédural
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::dimension_key::DimensionKey;
use crate::world::gen::dimension::{Dimension, WorldPreset};
use crate::world::gen::feature::Pos;
use crate::world::gen::profile;
use crate::world::gen::structure::manager::VillageStartInfo;
use crate::world::gen::TerrainGenerator;
use crate::world::mesher::{GreedyMesh, GreedyMesher};
use crate::world::poi::{PoiManager, PoiType};
use cgmath::Point3;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

/// Clé de chunk (chunk_x, chunk_z)
pub type ChunkKey = (i32, i32);

/// Entrée compacte d'une lecture groupée de lumière/bloc (tampon thread-local
/// réutilisé : aucune allocation par frame).
#[derive(Clone, Copy)]
struct LightQueryEntry {
    cx: i32,
    cz: i32,
    index: u32,
    lx: u8,
    y: u16,
    lz: u8,
}

/// Groupe de positions appartenant à un même chunk, pour les lectures en lot
/// (`get_light_world_batch_into`, `block_state_light_world_batch_into`).
struct LightQueryGroup {
    key: (i32, i32),
    entries: Vec<LightQueryEntry>,
}

/// Table de regroupement réutilisée par thread : table ouverte `(cx, cz) →
/// index de groupe` + groupes à tampons recyclés. Remplace le tri complet
/// (`O(n log n)`) des lectures en lot par une insertion `O(1)` attendue et un
/// seul verrou par chunk, sans allocation entre appels.
#[derive(Default)]
struct LightQueryScratch {
    groups: Vec<LightQueryGroup>,
    slots: Vec<u32>,
    used_slots: Vec<usize>,
}

impl LightQueryScratch {
    fn reset(&mut self, expected: usize) {
        for &slot in &self.used_slots {
            self.slots[slot] = u32::MAX;
        }
        self.used_slots.clear();
        for group in &mut self.groups {
            group.entries.clear();
        }
        self.groups.clear();
        let needed = (expected.saturating_mul(2)).max(16).next_power_of_two();
        if self.slots.len() < needed {
            self.slots = vec![u32::MAX; needed];
        }
    }

    fn push(&mut self, chunk_x: i32, chunk_z: i32, entry: LightQueryEntry) {
        let mask = self.slots.len() - 1;
        let mut h = (chunk_x as u32).wrapping_mul(0x9E37_79B1)
            ^ (chunk_z as u32).wrapping_mul(0x85EB_CA77);
        h ^= h >> 16;
        let mut slot = (h as usize) & mask;
        loop {
            if self.slots[slot] == u32::MAX {
                self.slots[slot] = self.groups.len() as u32;
                self.used_slots.push(slot);
                self.groups.push(LightQueryGroup {
                    key: (chunk_x, chunk_z),
                    entries: vec![entry],
                });
                return;
            }
            let group = &mut self.groups[self.slots[slot] as usize];
            if group.key == (chunk_x, chunk_z) {
                group.entries.push(entry);
                return;
            }
            slot = (slot + 1) & mask;
        }
    }

    fn group_positions(&mut self, positions: &[(i32, i32, i32)]) {
        self.reset(positions.len());
        for (index, &(x, y, z)) in positions.iter().enumerate() {
            if y < 0 || y as usize >= CHUNK_SIZE_Y {
                continue;
            }
            let (chunk_x, lx) = chunk_local_16(x);
            let (chunk_z, lz) = chunk_local_16(z);
            self.push(
                chunk_x,
                chunk_z,
                LightQueryEntry {
                    cx: chunk_x,
                    cz: chunk_z,
                    index: index as u32,
                    lx: lx as u8,
                    y: y as u16,
                    lz: lz as u8,
                },
            );
        }
    }
}

/// Hasher rapide (style FxHash) pour la table `World::chunks`, clé entière
/// `(i32, i32)` : remplace SipHash sur le chemin d'accès bloc le plus chaud
/// (`get_state_world`/`get_block_world`/`get_light_world`, physique, rendu,
/// LOD). Aucun usage cryptographique : seulement des clés de chunk internes.
#[derive(Default)]
pub struct ChunkHasher {
    hash: u64,
}

impl ChunkHasher {
    #[inline]
    fn add(&mut self, value: u64) {
        self.hash = (self.hash.rotate_left(5) ^ value)
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for ChunkHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut h = self.hash;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(u64::from(b));
        }
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.add(u64::from(i as u32));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.add(i as u64);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.add(i as u64);
    }
}

/// Table `World::chunks` (`ChunkHasher` au lieu du SipHash par défaut).
pub type ChunkMap =
    HashMap<ChunkKey, Arc<Mutex<Chunk>>, BuildHasherDefault<ChunkHasher>>;

/// Table `ChunkKey → V` à hachage rapide (`ChunkHasher`) pour les cartes
/// chaudes du monde (révisions de mesh, LOD, palettes, décoration, lumière).
/// SipHash par défaut coûtait une part notable des lectures par frame et par
/// édition ; `ChunkHasher` est déterministe (aucun usage cryptographique).
pub type ChunkValueMap<V> = HashMap<ChunkKey, V, BuildHasherDefault<ChunkHasher>>;

/// Ensemble de `ChunkKey` à hachage rapide (`ChunkHasher`).
pub type ChunkSet = HashSet<ChunkKey, BuildHasherDefault<ChunkHasher>>;

/// Table `Pos → V` à hachage rapide (`ChunkHasher`) pour les cartes chaudes
/// à clé de position `(x, y, z)` (block entities, sculk, fluides).
pub type PosMap<V> = HashMap<(i32, i32, i32), V, BuildHasherDefault<ChunkHasher>>;

/// Ensemble de positions `(x, y, z)` à hachage rapide (`ChunkHasher`).
pub type PosSet = HashSet<(i32, i32, i32), BuildHasherDefault<ChunkHasher>>;

/// Table `SectionKey → V` à hachage rapide (`ChunkHasher`).
pub type SectionValueMap<V> =
    HashMap<SectionKey, V, BuildHasherDefault<ChunkHasher>>;

/// Ensemble de sections sales à re-mailler (`ChunkHasher` également : une
/// édition insère jusqu'à quatre sections, et SipHash coûtait une part
/// notable du chemin chaud de `set_state_world_no_update`).
pub type SectionSet =
    HashSet<SectionKey, BuildHasherDefault<ChunkHasher>>;

/// IDs de blocs particuliers consultés à chaque édition (`set_state_world`).
#[derive(Clone, Copy)]
struct SpecialBlockIds {
    lightning_rod: u16,
    lodestone: u16,
    end_gateway: u16,
    end_portal: u16,
    frosted_ice: u16,
    command_block: u16,
    chain_command_block: u16,
    repeating_command_block: u16,
}

impl SpecialBlockIds {
    /// Vrai pour les trois blocs de commande (`command_block`,
    /// `chain_command_block`, `repeating_command_block`).
    #[inline]
    fn is_command_block(self, block: u16) -> bool {
        block != u16::MAX
            && (block == self.command_block
                || block == self.chain_command_block
                || block == self.repeating_command_block)
    }
}

/// Résout (une seule fois, registre installé) les IDs de `lightning_rod`,
/// `lodestone`, `end_gateway` et `end_portal` pour éviter `id_by_name` et les
/// comparaisons de noms à chaque édition de bloc. Tant que le registre n'est
/// pas installé, renvoie les mêmes replis que le chemin historique.
#[inline]
fn special_block_ids() -> SpecialBlockIds {
    if !crate::world::block::is_installed() {
        return SpecialBlockIds {
            lightning_rod: u16::MAX,
            lodestone: u16::MAX,
            end_gateway: crate::world::block::portal::end_gateway_block_id(),
            end_portal: crate::world::block::portal::end_portal_block_id(),
            frosted_ice: u16::MAX,
            command_block: crate::minecraft_data::id_by_name("command_block")
                .unwrap_or(u16::MAX),
            chain_command_block: crate::minecraft_data::id_by_name("chain_command_block")
                .unwrap_or(u16::MAX),
            repeating_command_block: crate::minecraft_data::id_by_name(
                "repeating_command_block",
            )
            .unwrap_or(u16::MAX),
        };
    }
    static IDS: std::sync::OnceLock<SpecialBlockIds> = std::sync::OnceLock::new();
    *IDS.get_or_init(|| SpecialBlockIds {
        lightning_rod: crate::minecraft_data::id_by_name("lightning_rod").unwrap_or(u16::MAX),
        lodestone: crate::minecraft_data::id_by_name("lodestone").unwrap_or(u16::MAX),
        end_gateway: crate::minecraft_data::id_by_name("end_gateway")
            .unwrap_or(crate::world::gen::blocks::BLOCK_END_GATEWAY),
        end_portal: crate::minecraft_data::id_by_name("end_portal")
            .unwrap_or(crate::world::gen::blocks::BLOCK_END_PORTAL),
        frosted_ice: crate::minecraft_data::id_by_name("frosted_ice").unwrap_or(u16::MAX),
        command_block: crate::minecraft_data::id_by_name("command_block")
            .unwrap_or(u16::MAX),
        chain_command_block: crate::minecraft_data::id_by_name("chain_command_block")
            .unwrap_or(u16::MAX),
        repeating_command_block: crate::minecraft_data::id_by_name(
            "repeating_command_block",
        )
        .unwrap_or(u16::MAX),
    })
}

/// Taille verticale d'une section de rendu/mesh.
/// Capacité du journal borné des éditions de blocs (`World::edit_log`).
const EDIT_LOG_CAPACITY: usize = 4096;

pub const SECTION_SIZE: usize = 16;
/// Nombre de sections dans une colonne 1.20.1 (384 / 16).
pub const SECTION_COUNT: usize = CHUNK_SIZE_Y / SECTION_SIZE;

/// Clé d'une section 16³. Les blocs restent stockés dans la colonne `Chunk`
/// (compatibilité Anvil/Java), mais **mesh, révision et upload** sont par
/// section : une édition ne reconstruit qu'une section.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct SectionKey {
    pub cx: i32,
    pub cz: i32,
    pub sy: u8,
}

impl SectionKey {
    pub fn new(cx: i32, cz: i32, sy: u8) -> Self {
        Self { cx, cz, sy }
    }

    pub fn at(cx: i32, cz: i32, sy: usize) -> Self {
        Self {
            cx,
            cz,
            sy: sy as u8,
        }
    }

    pub fn chunk_key(self) -> ChunkKey {
        (self.cx, self.cz)
    }

    pub fn y_start(self) -> usize {
        self.sy as usize * SECTION_SIZE
    }

    pub fn from_block(wx: i32, wy: i32, wz: i32) -> Option<Self> {
        if wy < 0 || wy >= CHUNK_SIZE_Y as i32 {
            return None;
        }
        Some(Self {
            cx: wx.div_euclid(CHUNK_SIZE_X as i32),
            cz: wz.div_euclid(CHUNK_SIZE_Z as i32),
            sy: (wy as usize / SECTION_SIZE) as u8,
        })
    }
}

/// Distance de rendu en chunks
pub const RENDER_DISTANCE: i32 = 3;

/// Seuil (nombre de chunks manquants) au-delà duquel la génération d'un lot
/// passe par rayon : chaque worker a son propre cache de générateur worldgen
/// (thread-local), les chunks sont indépendants et le résultat est déterministe.
const PARALLEL_GEN_THRESHOLD: usize = 8;

/// Couches du preset **superflat** 1.20.1 (`world_preset/flat.json`) : bedrock
/// 1, dirt 2, grass_block 1, empilées depuis `min_y` = −64 → couches locales
/// 0..3. `FlatLevelGeneratorSettings::getDefault`.
pub fn default_flat_layers() -> Vec<u16> {
    let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap_or(31);
    vec![
        bedrock,
        crate::world::chunk::BLOCK_DIRT,
        crate::world::chunk::BLOCK_DIRT,
        crate::world::chunk::BLOCK_GRASS_BLOCK,
    ]
}

/// Remplit un chunk **vide** avec des couches superflat explicites (IDs de
/// blocs, index 0 = `min_y` ; `FlatLevelSource.fillFromNoise`). Les couches
/// au-delà de 384 ou de la hauteur du chunk sont ignorées.
pub fn fill_flat_chunk_layers(chunk: &mut Chunk, layers: &[u16]) {
    let count = layers.len().min(CHUNK_SIZE_Y);
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            for (y, &block) in layers.iter().take(count).enumerate() {
                if block != crate::world::chunk::BLOCK_AIR {
                    chunk.set_block(x, y, z, block);
                }
            }
        }
    }
    chunk.dirty = true;
}

/// Remplit un chunk **vide** avec le preset superflat par défaut (bedrock 1,
/// dirt 2, grass_block 1). Utilisé à la génération native d'un monde plat
/// (aucun worldgen ni feature) et par le chargement des mondes plats/Java.
pub fn fill_flat_chunk(chunk: &mut Chunk) {
    fill_flat_chunk_layers(chunk, &default_flat_layers());
}

/// Génère un chunk (terrain : NOISE → SURFACE → CARVERS) : worldgen Vanilla
/// (`gen::generate_worldgen_chunk_with_mask_dim`) quand les données sont
/// disponibles, repli documenté sur le terrain basique sinon. Le `CarvingMask`
/// est conservé pour la décoration (`carving_mask` placement).
///
/// `superflat` : monde plat Overworld natif — seules les couches du preset
/// sont posées, sans bruit ni features (Vanilla `FlatLevelSource`). Les chunks
/// plats sont marqués `decorated` dès leur insertion par le `World` : aucune
/// décoration asynchrone (arbres/champignons flottants) ne doit s'y appliquer.
pub(crate) fn generate_chunk(
    key: ChunkKey,
    seed: i64,
    dimension: Dimension,
    superflat: bool,
    flat_layers: Option<&[u16]>,
) -> (Chunk, Option<crate::world::gen::carver::CarvingMask>) {
    let mut chunk = Chunk::new(key.0, key.1);
    if superflat {
        match flat_layers {
            Some(layers) => fill_flat_chunk_layers(&mut chunk, layers),
            None => fill_flat_chunk(&mut chunk),
        }
        return (chunk, None);
    }
    match crate::world::gen::generate_worldgen_chunk_with_mask_dim(&mut chunk, seed, dimension) {
        Some(mask) => (chunk, Some(mask)),
        None => {
            chunk.generate_basic_terrain();
            (chunk, None)
        }
    }
}

/// Génère un lot de chunks (rayon au-delà de [`PARALLEL_GEN_THRESHOLD`]).
///
/// Le résultat est indexé comme `keys` (ordre d'entrée) : la parallélisation ne
/// change ni la seed ni le contenu, seule l'affectation aux threads varie.
fn generate_chunk_batch(
    keys: &[ChunkKey],
    seed: i64,
    dimension: Dimension,
    superflat: bool,
    flat_layers: Option<&[u16]>,
) -> Vec<(
    ChunkKey,
    Chunk,
    Option<crate::world::gen::carver::CarvingMask>,
)> {
    if keys.len() >= PARALLEL_GEN_THRESHOLD {
        keys.par_iter()
            .map(|&key| {
                let (chunk, mask) = generate_chunk(key, seed, dimension, superflat, flat_layers);
                (key, chunk, mask)
            })
            .collect()
    } else {
        keys.iter()
            .map(|&key| {
                let (chunk, mask) = generate_chunk(key, seed, dimension, superflat, flat_layers);
                (key, chunk, mask)
            })
            .collect()
    }
}

/// Type de POI d'un bloc de village (Vanilla `PoiTypes` : lits, établis,
/// cloche). Les blocs de travail sont ceux que les villageois Vanilla
/// reconnaissent comme `JobSite` ; les lits des villages sont des `Home`.
pub(crate) fn village_poi_type(name: &str) -> Option<PoiType> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    if short.ends_with("_bed") {
        return Some(PoiType::Home);
    }
    match short {
        "bell" => Some(PoiType::Meeting),
        "barrel" | "blast_furnace" | "brewing_stand" | "cartography_table" | "cauldron"
        | "composter" | "fletching_table" | "grindstone" | "lectern" | "loom"
        | "smithing_table" | "smoker" | "stonecutter" => Some(PoiType::JobSite),
        _ => None,
    }
}

/// Table dense `bloc -> PoiType` construite une fois : l'enregistrement des
/// PoI de village balaie des dizaines de milliers de cellules par chunk et
/// comparait jusqu'ici le nom du bloc (suffixes `_bed`, matchs de chaînes) à
/// chaque cellule non-air.
static VILLAGE_POI_TABLE: std::sync::OnceLock<Vec<Option<PoiType>>> =
    std::sync::OnceLock::new();

/// `village_poi_type` par identifiant de bloc (table dense, sans nom ni
/// comparaison de chaînes). Repli sur le calcul par nom avant chargement des
/// données.
#[inline]
pub(crate) fn village_poi_type_for_block(block: u16) -> Option<PoiType> {
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return village_poi_type(crate::minecraft_data::block_name(block));
    }
    let table = VILLAGE_POI_TABLE.get_or_init(|| {
        (0..count)
            .map(|id| village_poi_type(crate::minecraft_data::block_name(id as u16)))
            .collect()
    });
    if let Some(&kind) = table.get(block as usize) {
        return kind;
    }
    village_poi_type(crate::minecraft_data::block_name(block))
}

/// Balaie un chunk pour ses PoI de village, restreint à l'union x/z des starts
/// et aux sections non vides du chunk (même ordre de résultat que le balayage
/// complet `ly → lx → lz`, mais sans lire les sections d'air ni refaire la
/// correspondance de chaînes par cellule).
fn scan_village_pois_in_chunk(
    chunk: &Chunk,
    key: ChunkKey,
    starts: &[VillageStartInfo],
) -> Vec<(Pos, PoiType)> {
    let min_x = key.0 * CHUNK_SIZE_X as i32;
    let min_z = key.1 * CHUNK_SIZE_Z as i32;
    let max_x = min_x + CHUNK_SIZE_X as i32 - 1;
    let max_z = min_z + CHUNK_SIZE_Z as i32 - 1;
    let mut ux0 = i32::MAX;
    let mut ux1 = i32::MIN;
    let mut uz0 = i32::MAX;
    let mut uz1 = i32::MIN;
    for v in starts {
        let x0 = v.bounds.min_x.max(min_x);
        let x1 = v.bounds.max_x.min(max_x);
        let z0 = v.bounds.min_z.max(min_z);
        let z1 = v.bounds.max_z.min(max_z);
        if x0 <= x1 && z0 <= z1 {
            ux0 = ux0.min(x0);
            ux1 = ux1.max(x1);
            uz0 = uz0.min(z0);
            uz1 = uz1.max(z1);
        }
    }
    let mut found = Vec::new();
    if ux0 > ux1 || uz0 > uz1 {
        return found;
    }
    let lx0 = (ux0 - min_x) as usize;
    let lx1 = (ux1 - min_x) as usize;
    let lz0 = (uz0 - min_z) as usize;
    let lz1 = (uz1 - min_z) as usize;
    let sections = CHUNK_SIZE_Y / 16;
    for sy in 0..sections {
        if chunk.section_is_empty(sy) {
            continue;
        }
        let ly_start = sy * 16;
        let ly_end = (ly_start + 16).min(CHUNK_SIZE_Y);
        for ly in ly_start..ly_end {
            for lx in lx0..=lx1 {
                for lz in lz0..=lz1 {
                    let state = chunk.get_state(lx, ly, lz);
                    if state == 0 {
                        continue;
                    }
                    let block = crate::world::block::block_of_state(state);
                    let Some(kind) = village_poi_type_for_block(block) else {
                        continue;
                    };
                    let x = min_x + lx as i32;
                    let z = min_z + lz as i32;
                    if starts.iter().any(|v| {
                        x >= v.bounds.min_x
                            && x <= v.bounds.max_x
                            && z >= v.bounds.min_z
                            && z <= v.bounds.max_z
                    }) {
                        found.push((Pos::new(x, ly as i32, z), kind));
                    }
                }
            }
        }
    }
    found
}

/// 8-voisinage horizontal d'un chunk (4 bords + 4 coins).
const NEIGHBOR_OFFSETS_8: [(i32, i32); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (-1, 1),
    (1, -1),
    (1, 1),
];

/// Bordures des 4 voisins horizontaux, copiées sous verrou bref.
///
/// - `neg_x` : colonne `x=15` du chunk `(cx-1, cz)` — index `[z * CHUNK_SIZE_Y + y]` ;
/// - `pos_x` : colonne `x=0`  du chunk `(cx+1, cz)` — index `[z * CHUNK_SIZE_Y + y]` ;
/// - `neg_z` : ligne  `z=15` du chunk `(cx, cz-1)` — index `[x * CHUNK_SIZE_Y + y]` ;
/// - `pos_z` : ligne  `z=0`  du chunk `(cx, cz+1)` — index `[x * CHUNK_SIZE_Y + y]`.
///
/// Les tableaux `*_light` portent la **lumière packée** (`skylight << 4 |
/// blocklight`) des mêmes cellules : le mesher éclaire correctement les faces
/// de bordure (et l'AO/la lumière lisent le voisin, comme les blocs).
///
/// `None` = voisin non chargé, donc air (comportement historique : les faces
/// de bordure sont émises) et `FULL_SKY` côté lumière.
#[derive(Clone)]
pub struct NeighborBorders {
    pub neg_x: Option<Box<[u16]>>,
    pub pos_x: Option<Box<[u16]>>,
    pub neg_z: Option<Box<[u16]>>,
    pub pos_z: Option<Box<[u16]>>,
    pub neg_x_light: Option<Box<[u8]>>,
    pub pos_x_light: Option<Box<[u8]>>,
    pub neg_z_light: Option<Box<[u8]>>,
    pub pos_z_light: Option<Box<[u8]>>,
    /// États de bloc des mêmes bordures (même indexation que les blocs) : le
    /// moteur de lumière y lit le filtre et l'émission **par état** (un
    /// fourneau `lit=true` en bordure émet pour son voisin, comme Vanilla).
    pub neg_x_state: Option<Box<[u16]>>,
    pub pos_x_state: Option<Box<[u16]>>,
    pub neg_z_state: Option<Box<[u16]>>,
    pub pos_z_state: Option<Box<[u16]>>,
    /// Première couche `y` couverte par les tableaux compacts (`0` pour une
    /// copie complète, `y0` de la bande pour [`World::neighbor_borders_band`]).
    pub y0: usize,
    /// Nombre de couches `y` stockées par colonne/ligne (`CHUNK_SIZE_Y` pour
    /// une copie complète). Les tableaux ont `rows × 16` cellules : l'index
    /// d'une cellule `(t, y)` est `t * rows + (y - y0)` (voir
    /// [`NeighborBorders::cell_index`]).
    pub rows: usize,
}

impl Default for NeighborBorders {
    fn default() -> Self {
        Self::full_window(0, CHUNK_SIZE_Y)
    }
}

impl NeighborBorders {
    /// Bordures vides pour la fenêtre verticale `[y0, y0 + rows)`.
    pub fn full_window(y0: usize, rows: usize) -> Self {
        Self {
            neg_x: None,
            pos_x: None,
            neg_z: None,
            pos_z: None,
            neg_x_light: None,
            pos_x_light: None,
            neg_z_light: None,
            pos_z_light: None,
            neg_x_state: None,
            pos_x_state: None,
            neg_z_state: None,
            pos_z_state: None,
            y0,
            rows,
        }
    }

    /// Index d'une cellule `(t, y)` dans les tableaux compacts, ou `None` si
    /// `y` est hors de la fenêtre couverte.
    #[inline]
    pub fn cell_index(&self, t: usize, y: usize) -> Option<usize> {
        if self.rows == 0 || y < self.y0 || y >= self.y0 + self.rows {
            return None;
        }
        Some(t * self.rows + (y - self.y0))
    }
}

/// World gérant plusieurs chunks
/// Demande d'apparition d'un mob issu d'un œuf éclos (`TurtleEggBlock`,
/// `SnifferEggBlock`) : créée par le bloc pendant le tick monde, consommée par
/// `App::spawn_pending_egg_spawns`. `age` est l'âge Java négatif
/// (`setAge(-24000)` tortue, `-48000` sniffer) et `home_pos` le `HomePos`
/// posé sur les bébés tortues.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EggSpawn {
    pub kind: crate::entity::registry::MobKind,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub age: i32,
    pub home_pos: Option<(i32, i32, i32)>,
}

/// Décomposition rapide d'une coordonnée monde en `(chunk, local)` pour les
/// chunks de 16 blocs : équivalent exact de `div_euclid(16)` / `rem_euclid(16)`
/// (décalage arithmétique et masque, y compris pour les coordonnées négatives)
/// sans division ni branche.
#[inline]
fn chunk_local_16(v: i32) -> (i32, usize) {
    (v >> 4, (v & 15) as usize)
}

/// Tampon `u16` réutilisable pour les bordures (réalloue seulement si la
/// fenêtre verticale change de taille ; le contenu est entièrement écrasé par
/// `Chunk::copy_border_*`).
#[inline]
fn ensure_border_u16(slot: &mut Option<Box<[u16]>>, len: usize) -> &mut [u16] {
    if slot.as_ref().is_none_or(|buf| buf.len() != len) {
        *slot = Some(vec![0u16; len].into_boxed_slice());
    }
    &mut slot.as_mut().expect("tampon présent")[..]
}

/// Idem [`ensure_border_u16`] pour la lumière (`u8`).
#[inline]
fn ensure_border_u8(slot: &mut Option<Box<[u8]>>, len: usize) -> &mut [u8] {
    if slot.as_ref().is_none_or(|buf| buf.len() != len) {
        *slot = Some(vec![0u8; len].into_boxed_slice());
    }
    &mut slot.as_mut().expect("tampon présent")[..]
}

/// État du joueur local unique lu par le moteur (`ServerPlayer` côté app) :
/// tracker de hurleurs sculk, position des pieds et drapeaux vivant/spectateur.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalPlayerState {
    /// `ServerPlayer.wardenSpawnTracker` : niveau d'avertissement partagé par
    /// tous les hurleurs sculk, cooldown 200 ticks et décroissance après
    /// 12000 ticks. Avancé une fois par `World::tick` ; persisté par l'app.
    pub tracker: crate::world::block_entity::sculk_shrieker::WardenSpawnTracker,
    /// Position des pieds (coordonnées monde) ; `None` = aucun joueur (tests
    /// purs) : `WardenSpawnTracker.tryWarn` ne produit aucun avertissement et
    /// l'`InhabitedTime` n'avance pas.
    pub position: Option<[f64; 3]>,
    /// `ServerPlayer.isAlive()`.
    pub alive: bool,
    /// `ServerPlayer.isSpectator()` : exclu de `getNearbyPlayers` et de
    /// `ChunkMap.playerIsCloseEnoughForSpawning`.
    pub spectator: bool,
    /// Chunk du joueur, centre des random ticks (renseigné par
    /// [`World::update_around_player`]). `None` = tous les chunks chargés
    /// (tests, mondes sans joueur).
    pub simulation_center: Option<ChunkKey>,
}

impl Default for LocalPlayerState {
    fn default() -> Self {
        Self {
            tracker: Default::default(),
            position: None,
            alive: true,
            spectator: false,
            simulation_center: None,
        }
    }
}

/// Tampons réutilisables du tick par chunk (aucune allocation par tick).
#[derive(Default)]
pub(crate) struct TickScratch {
    pub(crate) keys: Vec<ChunkKey>,
    pub(crate) world_ticks: Vec<(usize, usize, usize)>,
    pub(crate) in_place: Vec<(usize, usize, usize)>,
    /// Positions monde des chaudrons du chunk courant (`precipitation_tick`),
    /// tampon réutilisé entre chunks et entre ticks.
    pub(crate) cauldron_positions: Vec<(i32, i32, i32)>,
}

pub struct World {
    pub chunks: ChunkMap,
    /// Index des chunks dont la palette contient un bloc `end_portal` ou
    /// `end_gateway` (`app::frame::build_end_portal_render_data` évite de
    /// verrouiller et scanner tous les chunks à chaque frame). Maintenu à
    /// l'insertion/déchargement des chunks et sur les éditions de ces blocs
    /// (cf. [`World::note_chunk_portals`]).
    pub portal_chunks: ChunkSet,
    /// Index des chunks dont la palette contient un chaudron (`precipitation_tick`
    /// ne verrouille plus que ceux-ci au lieu de tous les chunks simulés à
    /// chaque tick de pluie). Construit à l'insertion (`note_chunk_portals`)
    /// ou paresseusement au premier tick de pluie pour les insertions directes,
    /// et complété sur les éditions posant un chaudron.
    pub(crate) cauldron_chunks: ChunkSet,
    /// Chunks déjà examinés par l'index des chaudrons (évite de relire la
    /// palette de chaque chunk sans chaudron à chaque tick).
    pub(crate) cauldron_chunks_scanned: ChunkSet,
    pub meshes: ChunkValueMap<Arc<Mutex<Option<GreedyMesh>>>>,
    /// Dimension du monde (P7) : pilote les paramètres de génération
    /// (`noise_settings`), le stockage (`saves::dimension_path`) et les effets
    /// de rendu (brouillard du Nether, cf. `gen::dimension`).
    pub dimension: Dimension,
    /// Clé de registre de la dimension courante (builtin ou custom).
    pub dimension_key: DimensionKey,
    /// Monde superflat natif (Overworld uniquement) : les chunks sont générés
    /// directement avec les couches du preset (`world_preset/flat.json`), sans
    /// worldgen ni décoration. Activer avant toute génération via
    /// [`World::set_superflat`].
    pub superflat: bool,
    /// Couches superflat personnalisées (`FlatLevelGeneratorSettings`) :
    /// IDs de blocs empilés depuis `min_y` (index 0), longueur ≤ 384. `None`
    /// = preset par défaut de `fill_flat_chunk`.
    flat_layers: Option<Arc<Vec<u16>>>,
    /// Vrai pour une dimension Java **custom** : import Anvil uniquement,
    /// aucun terrain n'est généré ; un chunk absent reste vide.
    pub custom_dimension: bool,
    /// Source Anvil en **lecture seule** (monde Java 1.20.1 importé).
    /// `None` = monde natif généré. Les chunks `full` sont lus depuis le
    /// monde ; les chunks absents/partiels retombent sur le worldgen.
    pub java_world: Option<Arc<crate::world::java::JavaWorld>>,
    /// Révision du mesh de chaque chunk : bumpée à chaque mesh stocké.
    /// Le renderer compare ces révisions aux siennes pour ne (re)uploader
    /// que les buffers des chunks qui ont réellement changé.
    pub mesh_revisions: ChunkValueMap<u64>,
    /// Meshes **par section** : seules les sections non vides sont stockées.
    pub section_meshes: SectionValueMap<Arc<Mutex<Option<GreedyMesh>>>>,
    /// Révision de mesh par section non vide (le renderer compare cette map).
    pub section_mesh_revisions: SectionValueMap<u64>,
    /// Incrémenté à chaque changement de mesh de section (ajout/retrait) ;
    /// permet au renderer d'éviter le plan O(sections) quand rien n'a bougé.
    pub section_mesh_generation: u64,
    /// Révision LOD agrégée par colonne (`lod_column_revision`) : maintenue
    /// en O(1) à chaque stockage/suppression de mesh de section ou de colonne,
    /// au lieu de relire les 24 entrées de `section_mesh_revisions` par
    /// colonne à chaque frame.
    pub lod_revisions: ChunkValueMap<u64>,
    /// Sections déjà maillées, y compris les sections vides (aucun mesh stocké
    /// mais aucune requête de maillage en boucle).
    pub meshed_sections: SectionSet,
    /// Colonnes dont au moins une section a été traitée par l'`AsyncMesher`
    /// (mesh stocké ou section vide marquée). Sert au **fast path** de
    /// [`World::update_around_player`] : le maillage du jeu est par section, la
    /// map historique `meshes` (par colonne) reste vide, et tester `meshes`
    /// faisait donc toujours croire à du travail en attente — un scan complet
    /// de la zone à chaque frame, même au repos.
    pub(crate) meshed_chunks: ChunkSet,
    /// Sections touchées par une édition, à envoyer à l'AsyncMesher.
    pub dirty_sections: SectionSet,
    pub render_distance: i32,
    /// Chunks **au-delà** de la distance de rendu conservés/générés pour que le
    /// streaming se fasse hors champ. Ils ne sont ni maillés ni dessinés tant
    /// que le joueur ne s'en approche pas.
    pub stream_margin: i32,
    /// `Level.getWorldBorder().getCollisionShape()` : plans de collision de la
    /// bordure, synchronisés par l'app à chaque tick (la physique des entités
    /// et du joueur consulte ce champ via `physics::sweep_axis`).
    pub border_collision: Option<crate::world::world_border::BorderCollision>,
    pub generator: TerrainGenerator,
    /// Biome fixe du preset `single_biome_surface`
    /// (`FixedBiomeSource`, Overworld uniquement ; `None` = source de la
    /// dimension). Synchronisé avec le réglage global de `gen::chunk_gen` par
    /// [`World::set_fixed_biome`] (les appelants cross-module qui ne reçoivent
    /// que graine + dimension le lisent).
    pub fixed_biome: Option<crate::world::gen::biome::BiomeId>,
    /// Preset de monde du monde courant (`normal`, `flat`, `large_biomes`,
    /// `amplified`, `single_biome_surface`). Synchronisé avec le réglage global
    /// [`crate::world::gen::chunk_gen::set_world_preset`] (graine + dimension)
    /// par [`World::set_world_preset`] pour que tous les appelants worldgen
    /// (workers asynchrones, décoration, spawn) résolvent le même générateur.
    pub world_preset: WorldPreset,
    /// Compteur global monotone des révisions de mesh (jamais réutilisé :
    /// une même valeur ne désigne qu'un seul état de mesh).
    next_mesh_revision: u64,
    /// Révision globale incrémentée à chaque édition de bloc. Le maillage
    /// asynchrone compare cette valeur avant/après : si elle a changé, un
    /// snapshot de bordures a pu devenir périmé et le mesh est rejeté.
    edit_revision: Arc<AtomicU64>,
    /// Journal borné des dernières éditions `(révision, x, z)` : permet aux
    /// consommateurs (colonnes de météo) de savoir si une édition depuis leur
    /// dernière synchronisation touche leur zone au lieu de reconstruire sur
    /// n'importe quelle édition du monde.
    edit_log: VecDeque<(u64, i32, i32)>,
    /// Chunks déjà décorés (`ChunkStatus.FEATURES` appliqué).
    decorated: ChunkSet,
    /// `CarvingMask` de l'étape CARVERS par chunk (utilisé par le placement
    /// `carving_mask` puis libéré après décoration).
    carving_masks: ChunkValueMap<crate::world::gen::carver::CarvingMask>,
    /// **File unifiée** des ticks planifiés (fluides + blocs) : horloge du
    /// monde, échéances, priorités Vanilla (`HIGH`/`NORMAL`), déduplication
    /// par `(position, kind)` — cf. `world::tick::TickScheduler`. Avancée
    /// d'un pas par [`World::tick`] (et par `tick_fluids` autonome).
    pub ticks: crate::world::tick::TickScheduler,
    /// File des **neighbor updates** en attente (positions éditées, dédupliquées).
    /// Alimentée par [`World::set_state_world`] ; drainée par la phase neighbor
    /// updates de [`World::tick`], ou immédiatement hors tick (comportement
    /// historique : conversions lave/eau synchrones).
    pub neighbor_updates: crate::world::tick::NeighborQueue,
    /// `randomTickSpeed` : random ticks par **section de 16³** et par tick
    /// (défaut Vanilla 3, cf. `world::tick::DEFAULT_RANDOM_TICK_SPEED`).
    /// La boucle de jeu peut le brancher sur la règle de jeu homonyme
    /// (`world.set_random_tick_speed(game_rules.get("randomTickSpeed"))`).
    pub random_tick_speed: u32,
    /// Règle `snowAccumulationHeight` (1.20.1, défaut 1, plafond 8) : hauteur
    /// maximale des couches de neige posées par `tickChunk` (iceandsnow).
    pub snow_accumulation_height: i32,
    /// Blocs de note joués pendant la phase redstone (`NoteBlock.playNote`),
    /// drainés par l'app pour l'audio.
    pub pending_note_blocks: Vec<((i32, i32, i32), &'static str, u8)>,
    /// Blocs de note à tête personnalisée (`custom_head`) dont le son vient de
    /// `note_block_sound` de la tête au-dessus (`NoteBlock.getCustomSoundId`).
    pub pending_note_block_custom: Vec<((i32, i32, i32), String)>,
    /// Particules `PORTAL` émises par `DragonEggBlock.teleport` (128 par
    /// téléportation, position + vélocité) — drainées par l'app.
    pub pending_portal_particles: Vec<([f32; 3], [f32; 3])>,
    /// Particules `DUST` rouges de `RedStoneOreBlock.spawnParticles`
    /// (position + couleur RGB packée) — drainées par l'app.
    pub pending_dust_particles: Vec<([f32; 3], u32)>,
    /// Demandes de `Block.pushEntitiesUp` (conversion de bloc qui ajoute de
    /// la collision, ex. mud → clay, farmland → dirt, neige qui s'épaissit,
    /// œil dans un cadre de portail) : boîtes monde `new \ old` à soulever
    /// pour le joueur et les mobs, drainées par l'app.
    pub pending_entity_pushes: Vec<crate::physics::collision::PendingEntityPush>,
    /// Blocs détruits par un **fluide** (`FlowingFluid.spreadTo` →
    /// `WaterFluid.beforeDestroyingBlock` → `Block.dropResources`) : état du
    /// bloc remplacé, drainé par l'app pour créer les items au sol.
    pub pending_fluid_drops: Vec<((i32, i32, i32), u16)>,
    /// Blocs détruits par un piston (`PistonBaseBlock.moveBlocks` →
    /// `dropResources`), à convertir en items au sol par l'app.
    pub pending_piston_drops: Vec<((i32, i32, i32), u16)>,
    /// Échafaudages détruits par `ScaffoldingBlock.tick` (distance 7 après
    /// `destroyBlock(pos, true)`), état d'origine à convertir en items au sol.
    pub pending_scaffolding_drops: Vec<((i32, i32, i32), u16)>,
    /// Feuilles décomposées par `LeavesBlock.randomTick` (`dropResources` +
    /// `removeBlock(pos, false)`), état d'origine à convertir en items au sol
    /// par l'app (`spawn_drops_state`, table `blocks/*_leaves` sans outil).
    pub pending_leaf_drops: Vec<((i32, i32, i32), u16)>,
    /// `LavaFluid.beforeDestroyingBlock` : `levelEvent(1501)` (fizz) émis quand
    /// la lave détruit un bloc ; drainé par l'app (fumée + son).
    pub pending_fluid_fizz: Vec<(i32, i32, i32)>,
    /// Cloches frappées pendant la phase redstone (`BellBlock.attemptToRing`).
    pub pending_bells: Vec<(i32, i32, i32)>,
    /// Sons de piston (`PistonBaseBlock.triggerEvent`) : `(base, extension)`.
    pub pending_piston_events: Vec<((i32, i32, i32), bool)>,
    /// Sons de blocs ponctuels émis par les ticks planifiés (ex. bascule de
    /// `big_dripleaf`) : `(pos, nom d'événement, volume, pitch)`, drainés par
    /// `app/frame.rs` (`play_named`).
    pub pending_block_sounds: Vec<((i32, i32, i32), &'static str, f32, f32)>,
    /// `levelEvent(1500)` du composteur (`ComposterBlock.handleFill`) :
    /// `(position, montée de niveau)`, drainé par l'app pour le son et les
    /// particules (insertions par hopper).
    pub pending_composter_fills: Vec<((i32, i32, i32), bool)>,
    /// Composteurs devenus mûrs par tick planifié (`block.composter.ready`),
    /// drainés par l'app pour l'audio.
    pub pending_composter_ready: Vec<(i32, i32, i32)>,
    /// Sons des distributeurs/goutteurs et de leurs récoltes (`levelEvent`
    /// 1000/1001/1002, cire, ruche, ancre…) : `(position, nom sounds.json,
    /// volume, pitch)` — drainés par l'app pour l'audio.
    pub pending_dispenser_sounds: Vec<((i32, i32, i32), &'static str, f32, f32)>,
    /// Abeilles relâchées par un distributeur (ruche vidée) à faire sortir
    /// côté app : `(position de la ruche, mob)`. Position de sortie = face +X
    /// calculée par l'app (`frame.rs`).
    pub pending_dispenser_mobs: Vec<((i32, i32, i32), crate::entity::mob::Mob)>,
    /// Mobs créés par un œuf de spawn distribué (`DispenseItemBehavior` des
    /// `SpawnEggItem`, `MobSpawnType.DISPENSER`) : position déjà posée au
    /// centre du bloc devant le distributeur (`EntityType.spawn`), à ajouter
    /// tel quel à `App::mobs` (file séparée des abeilles de ruche).
    pub pending_dispenser_spawn_eggs: Vec<crate::entity::mob::Mob>,
    /// Demandes de tonte d'un mouton par des cisailles distribuées
    /// (`ShearsDispenseItemBehavior.tryShearLivingEntity`) : les mobs vivent
    /// dans `App::mobs`, l'app résout la demande (`App::resolve_dispenser_shears`).
    pub pending_dispenser_shears:
        Vec<crate::world::block_entity::dispenser::DispenserShearRequest>,
    /// Bateaux posés par un distributeur (`BoatDispenseItemBehavior`), à
    /// ajouter tels quels à `App::worlds.boats`.
    pub pending_dispenser_boats: Vec<crate::world::vehicle::Boat>,
    /// Wagonnets posés par un distributeur (`MinecartItem`), à ajouter à
    /// `App::worlds.minecarts`.
    pub pending_dispenser_minecarts: Vec<crate::world::vehicle::Minecart>,
    /// Armor stands posés par un distributeur (`Items.ARMOR_STAND`), à ajouter
    /// à `App::worlds.armor_stands`.
    pub pending_dispenser_armor_stands: Vec<crate::entity::armor_stand::ArmorStand>,
    /// Golems de neige/fer et withers invoqués par les motifs de blocs
    /// (`CarvedPumpkinBlock`/`WitherSkullBlock`) : mobs déjà positionnés, à
    /// ajouter silencieusement à `App::mobs` (sans son d'ambiance).
    pub pending_dispenser_pattern_mobs: Vec<crate::entity::mob::Mob>,
    /// Demandes d'équipement d'armure/tête sur entités (`ArmorItem.dispenseArmor`),
    /// résolues par l'app (`App::resolve_dispenser_armor`) sur les armor stands.
    pub pending_dispenser_armor:
        Vec<crate::world::block_entity::dispenser::DispenserArmorRequest>,
    /// Demandes d'équipement de monture (selle/armure/tapis/coffre), résolues
    /// par l'app (`App::resolve_dispenser_mob_equip`) sur `App::mobs`.
    pub pending_dispenser_mob_equip:
        Vec<crate::world::block_entity::dispenser::DispenserMobEquipRequest>,
    /// Capteurs sculk du monde : état de vibration (sélection, trajet,
    /// fréquence) indexé par position. La phase/puissance reste dans l'état de
    /// bloc (`sculk_sensor_phase`, `power`).
    pub sculk_sensors: PosMap<crate::world::block_entity::sculk_sensor::SculkSensorState>,
    /// Hurleurs sculk du monde : avertissement, cooldown et écoute des
    /// vibrations (`SculkShriekerBlockEntity`), indexés par position.
    pub sculk_shriekers: PosMap<crate::world::block_entity::sculk_shrieker::SculkShriekerState>,
    /// État du joueur local unique publié par l'app avant le tick du monde
    /// (`ServerPlayer` : `wardenSpawnTracker`, position des pieds, vivant,
    /// spectateur). Groupé et encadré (`Box`) pour ne pas gonfler la taille
    /// sur pile de `World` (plusieurs `World` temporaires dans les tests).
    pub local_player: Box<LocalPlayerState>,
    /// Catalyseurs sculk du monde : curseurs du `SculkSpreader`
    /// (`SculkCatalystBlockEntity`), indexés par position.
    pub sculk_catalysts: PosMap<crate::world::block_entity::sculk_catalyst::SculkCatalystState>,
    /// Passerelles de l'End (`TheEndGatewayBlockEntity` : âge, cooldown,
    /// `exitPortal`, `exactTeleport`), indexées par position **moteur**
    /// (`y` local). Alimentée à la pose du bloc, par la décoration (config
    /// `EndGatewayFeature`), par `App::restore_block_entities` et par
    /// `end_gateway` ; persistée dans `block_entities.json`.
    pub end_gateways: PosMap<crate::world::block_entity::EndGatewayState>,
    /// Sons des catalyseurs sculk à jouer (`block.sculk_catalyst.bloom`,
    /// `block.sculk.spread`, poses de pousses sculk).
    pub pending_sculk_catalyst_effects: Vec<
        crate::world::block_entity::sculk_catalyst::CatalystEffect,
    >,
    /// Particules `SCULK_SOUL` des blooms de catalyseurs.
    pub pending_sculk_catalyst_particles: Vec<
        crate::world::block_entity::sculk_catalyst::CatalystBloomParticle,
    >,
    /// Événements `levelEvent(3006)` des catalyseurs sculk (charge/pop).
    pub pending_sculk_charge_events: Vec<
        crate::world::block_entity::sculk_catalyst::SculkChargeEvent,
    >,
    /// Événements `levelEvent(3009)` (`SnifferEggBlock.onPlace` sur mousse) :
    /// fissures d'œuf (`EGG_CRACK`) sur les faces du bloc.
    pub pending_egg_crack_events: Vec<(i32, i32, i32)>,
    /// Clics des capteurs sculk à jouer (`block.sculk_sensor.clicking[_stop]`).
    pub pending_sculk_clicks:
        Vec<crate::world::block_entity::sculk_sensor::SculkClick>,
    /// Particules de vibration à créer au rendu (`VibrationSignalParticle`).
    pub pending_vibration_particles: Vec<
        crate::world::block_entity::sculk_sensor::VibrationParticleSpawn,
    >,
    /// Sons/particules/wardens produits par les hurleurs sculk à drainer.
    pub pending_sculk_shrieker_effects: Vec<
        crate::world::block_entity::sculk_shrieker::ShriekerEffect,
    >,
    pub pending_sculk_shriek_particles: Vec<
        crate::world::block_entity::sculk_shrieker::ShriekParticleSpawn,
    >,
    pub pending_warden_spawns: Vec<
        crate::world::block_entity::sculk_shrieker::PendingWardenSpawn,
    >,
    /// Têtards à créer par `FrogspawnBlock.tick` (`hatchFrogspawn`) :
    /// `(x, y, z, yaw)` en coordonnées monde moteur, consommés par
    /// `app::mobs::update_mobs`.
    pub pending_tadpole_spawns: Vec<(f64, f64, f64, f32)>,
    /// Zombified piglins à créer par `NetherPortalBlock.randomTick`
    /// (`EntityType.ZOMBIFIED_PIGLIN.spawn(..., STRUCTURE)` à `pos.above()`) :
    /// positions bloc du portail, consommées par
    /// `App::spawn_pending_portal_spawns`.
    pub pending_portal_spawns: Vec<(f64, f64, f64)>,
    /// Bébés tortues/sniffers éclos par `TurtleEggBlock`/`SnifferEggBlock`,
    /// consommés par `App::spawn_pending_egg_spawns` (`app/gameplay.rs`).
    pub pending_egg_spawns: Vec<EggSpawn>,
    /// Demandes `Warden.applyDarknessAround(..., 40)` de
    /// `SculkShriekerBlockEntity.tryRespond`, appliquées par l'app.
    pub pending_sculk_shrieker_darkness:
        Vec<crate::world::block_entity::sculk_shrieker::ShriekerDarkness>,
    /// Journal borné des vibrations émises (`GameEvent.STEP`, `BLOCK_DESTROY`…)
    /// pour les **auditeurs mobiles** — le Warden (`Warden.VibrationUser`,
    /// rayon 16). Le système sculk hors-mob ne voyait que les capteurs ; les
    /// entités lisent ce journal à leur tick et avancent leur curseur
    /// [`WardenState::last_vibration_seq`](crate::entity::mob::WardenState).
    /// Chaque entrée est `(séquence, événement, position source)`.
    pub vibration_log: Vec<(
        u64,
        crate::world::game_event::GameEvent,
        [f64; 3],
    )>,
    /// Compteur monotone du journal de vibrations (jamais remis à zéro).
    pub next_vibration_seq: u64,
    /// Difficulté Vanilla (`Difficulty` : 0 paisible … 3 difficile) et règle
    /// `doWardenSpawning`, consultées par `SculkShriekerBlockEntity.canRespond`.
    pub difficulty: u8,
    pub do_warden_spawning: bool,
    /// Règle de jeu `doMobSpawning` (lue par `NetherPortalBlock.randomTick`),
    /// synchronisée par l'app depuis `gamerules` (défaut projet false).
    pub do_mob_spawning: bool,
    /// Boîtes englobantes `(min, max)` des Wardens vivants, publiées par
    /// l'app avant le tick du monde : `WardenSpawnTracker.hasNearbyWarden`
    /// (`AABB.ofSize(center, 48, 48, 48)`) les consulte avant d'augmenter
    /// l'avertissement d'un hurleur sculk.
    pub warden_boxes: Vec<([f64; 3], [f64; 3])>,
    /// Règle de jeu `doFireTick` (lue par `FireBlock.tick` et
    /// `LavaFluid.randomTick`). Synchronisée par l'app depuis `gamerules`.
    pub do_fire_tick: bool,
    /// Règles de jeu `waterSourceConversion` (défaut true) et
    /// `lavaSourceConversion` (défaut false) : conversion des fluides en
    /// source (`FlowingFluid.getNewLiquid`). Synchronisées par l'app.
    pub water_source_conversion: bool,
    pub lava_source_conversion: bool,
    /// Règle `tntExplosionDropDecay` (défaut Vanilla false) : quand elle est
    /// vraie, les explosions de TNT (`PrimedTnt`, `MinecartTNT`) utilisent
    /// `DESTROY_WITH_DECAY`. Synchronisée par l'app depuis `gamerules`.
    pub tnt_explosion_drop_decay: bool,


    /// Tampons réutilisés par les phases de tick par chunk (`random_tick_pass`,
    /// `precipitation_tick`, `ice_and_snow_tick`) : la liste triée des clés
    /// du carré de simulation, les comportements monde et les éditions locales
    /// différées (groupés dans un seul `Box` pour la taille de `World`).
    pub(crate) tick_scratch: Box<TickScratch>,
    /// Rayon (en chunks, carré) des random ticks autour du joueur
    /// (Vanilla `simulationDistance`).
    pub simulation_distance: i32,
    /// PRNG des random ticks (xorshift, déterministe par monde).
    pub random_tick_rng: u32,
    /// Positions de random tick tirées depuis la création (diagnostic/tests :
    /// taux de random ticks).
    pub random_tick_samples: u64,
    /// Phases exécutées par le dernier [`World::tick`], dans l'ordre d'exécution
    /// (diagnostic/tests).
    pub phase_log: Vec<crate::world::tick::TickPhase>,
    /// Ticks servis par le dernier [`World::tick`] (diagnostic/tests : ordre de
    /// priorité).
    pub last_served_ticks: Vec<crate::world::tick::ScheduledTick>,
    /// File redstone du monde, drainée par la phase redstone de
    /// [`World::tick`] (le module `redstone` garde sa propre cascade).
    pub redstone_ticks: crate::redstone::RedstoneTicks,
    /// Registre des blocs de commande (impulse, chain, repeating).
    pub command_blocks: crate::world::command_block::CommandBlockRegistry,
    /// Une édition d'état de bloc de commande (ou de son voisinage) impose de
    /// resynchroniser `command_blocks` sur les états courants au prochain
    /// tick : `facing`/`conditional`, variante, retrait.
    pub(crate) command_blocks_dirty: bool,
    /// Scoreboard du monde (objectifs, scores, équipes, affichage).
    pub scoreboard: crate::world::scoreboard::Scoreboard,
    /// Barres de boss personnalisées (`CustomBossEvents`, `/bossbar`) :
    /// état runtime non persisté, diffusé au joueur local par `players`.
    pub custom_bossbars: crate::world::bossbar::CustomBossBars,
    /// Registre des blocs de structure (structure_block, jigsaw, structure_void).
    pub structure_blocks: crate::world::structure_block::StructureBlockRegistry,
    /// Registre des Data Packs (functions, tags, recipes, etc.).
    pub data_packs: crate::world::data_pack::DataPackRegistry,
    /// Commandes collectées par le tick (blocs de commande, fonctions de data
    /// packs) : l'application les exécute **hors** du verrou du monde, puis
    /// renvoie le résultat à `World::report_command_result`.
    pub pending_commands: Vec<crate::world::command_block::PendingCommand>,
    /// Règle `maxCommandChainLength` (défaut Vanilla 65 536) : plafond des
    /// commandes en attente et des lignes dépliées par tick, synchronisé par
    /// l'app depuis `gamerules` (comme `GameRules.RULE_MAX_COMMAND_CHAIN_LENGTH`
    /// lu par `CommandBlock.executeChain` / `ServerFunctionManager`).
    pub max_command_chain_length: usize,
    /// Vrai pendant les phases « planifié / neighbor / random » de
    /// [`World::tick`] : les éditions y diffèrent leurs notifications à la
    /// phase neighbor updates du même tick (groupage/dédup). Les phases
    /// fluides/redstone notifient immédiatement (propagation sans décalage).
    /// Champ interne au planificateur (`world::tick`).
    pub(crate) defer_neighbor_updates: bool,
    /// Dans [`World::tick`] : chaque édition notifie aussi la redstone
    /// (`Block.neighborChanged` Vanilla). Désactivé pendant la génération et
    /// pendant une notification redstone (garde anti-récursion).
    pub(crate) tick_redstone_notify: bool,
    /// Garde anti-récursion de [`World::redstone_neighbor_changed`].
    pub(crate) in_redstone_notify: bool,
    /// Chunks touchés par le dernier [`World::tick_fluids`] (re-maillage).
    pub fluid_dirty: Vec<ChunkKey>,
    /// File de travail réutilisée par la cascade de notifications de fluides
    /// (`world::fluid::sim::process_fluid_updates`) : évite une allocation de
    /// `Vec`/`HashSet` à chaque édition de bloc.
    pub(crate) fluid_update_queue: Vec<(i32, i32, i32)>,
    /// Ensemble des positions déjà visitées par la cascade de fluides
    /// courante (capacité conservée entre les appels).
    pub(crate) fluid_update_visited: PosSet,
    /// Positions dont la dernière édition a retiré un bloc `frosted_ice`
    /// (`neighborChanged` Vanilla reçoit l'ancien bloc) : au prochain
    /// `on_neighbor_changed`, les voisines `frosted_ice` encore présentes
    /// réévaluent `fewerNeigboursThan(2)`.
    pub(crate) neighbor_removed_frosted: PosSet,
    /// Lumière en attente de recalcul complet (chunks non initialisés ou
    /// périmés). Évite que `neighbor_borders` — appelé pour **chaque** chunk
    /// maillé — ne scanne et verrouille tout le monde à chaque fois (O(n²)).
    pub(crate) light_dirty: bool,
    /// Chunks **connus** comme à recalculer (insérés, décorés, édités avant
    /// initialisation). `flush_light_tracked` traite cette file sans scanner
    /// ni verrouiller tous les chunks ; [`World::light_pending_chunks`] reste,
    /// lui, un scan complet (API publique et filet de sécurité).
    pub(crate) light_pending: ChunkSet,
    /// Un écrivain **hors** `World` a pu salir la lumière sans clé connue :
    /// le prochain flush rapide refait un scan complet avant de faire
    /// confiance à `light_pending` (cf. [`World::mark_light_dirty`]).
    pub(crate) light_scan_needed: bool,
    /// `chunks.len()` à la dernière synchronisation de `light_pending` : une
    /// différence signale une insertion directe (`chunks.insert`) hors des
    /// points de passage (session, tests) → scan de réconciliation.
    pub(crate) light_known_len: usize,
    /// Chunks (non encore décorés) candidats à la décoration : eux-mêmes ou
    /// un de leurs 8 voisins vient d'être chargé. Évite de rescanner tous les
    /// chunks à chaque `decorate_pending`.
    decorate_candidates: ChunkSet,
    /// `chunks.len()` à la dernière synchronisation de `decorate_candidates`
    /// (même rôle de réconciliation que `light_known_len`).
    decorate_known_len: usize,
    /// Décoration asynchrone : clés envoyées à l'`AsyncDecorator`, en attente
    /// de résultat. Évite d'envoyer deux fois le même chunk (et de courir deux
    /// décorations concurrentes sur la même région 3×3).
    decorate_in_flight: ChunkSet,
    /// Quand vrai, `update_around_player` ne décore plus sur le thread
    /// principal : les candidats sont pris par `take_decorate_ready` et
    /// exécutés hors frame par l'`AsyncDecorator`.
    async_decoration: bool,
    /// Entrées de `meshes`/`mesh_revisions` devenues orphelines (mesh collecté
    /// après le déchargement de son chunk par l'`AsyncMesher`). Compteur pour
    /// ne balayer les maps latérales que lorsqu'elles peuvent en contenir.
    orphan_meshes: usize,
    /// Colonnes dont toutes les sections non vides ont été demandées au
    /// maillage (les sections vides sont marquées dans `meshed_sections`).
    /// `sections_without_mesh_limited` les saute **sans verrou** : le balayage
    /// ne coûte plus O(colonnes chargées × verrou) à chaque frame, seulement
    /// les colonnes encore en cours de streaming.
    pub(crate) mesh_complete_chunks: ChunkSet,
    /// Sections déjà renvoyées par le balayage mais dont le mesh n'est pas
    /// encore stocké : évite de les redemander à chaque frame (elles
    /// consommeraient le budget de [`crate::world::streaming::MESH_REQUESTS_PER_FRAME`]).
    /// Retirées par [`World::store_section_mesh`] et au déchargement.
    pub(crate) mesh_requested_sections: SectionSet,
    /// Diagnostics (tests/mesures) : nombre de parcours complets de chunks.
    pub(crate) light_full_scans: u64,
    decorate_full_scans: u64,
    chunk_sweeps: u64,
    /// PRNG de la simulation des fluides (délai ×4 de la lave), par monde pour
    /// un déterminisme complet (pas d'état global partagé).
    pub fluid_rng: u32,
    /// Octets de meshes **CPU** libérés depuis la création (diagnostic
    /// mémoire : la libération a lieu après l'upload GPU).
    cpu_mesh_bytes_released: u64,
    /// Nombre maximal de chunks **manquants** générés par appel de
    /// [`World::update_around_player`]. `None` (défaut) = tout générer d'un
    /// coup : comportement historique, celui des tests. L'App le fixe à
    /// [`crate::world::streaming::DEFAULT_CHUNK_BUDGET`] pour streamer : les
    /// chunks apparaissent alors **progressivement**, du plus proche au plus
    /// loin, sans bloquer la frame (cf. `world::streaming`).
    pub chunk_budget: Option<usize>,
    /// Budget **temps** (millisecondes) de génération par appel de
    /// [`World::update_around_player`], en complément de
    /// [`World::chunk_budget`]. `None` (défaut) = pas de limite de temps : le
    /// budget de comptage s'applique seul (comportement historique des tests).
    ///
    /// Interaction : le budget de comptage reste un **plafond dur** ; le budget
    /// temps arrête en plus la génération **avant de commencer** un chunk dès
    /// que le temps écoulé dépasse la limite. Le premier chunk est donc toujours
    /// tenté (au moins un chunk progresse même avec un budget minuscule), puis
    /// l'appel rend la main sans figer la frame. Le budget temps n'est pris en
    /// compte que si [`World::chunk_budget`] est `Some` (cf.
    /// [`crate::world::streaming`]).
    pub generation_budget_ms: Option<f32>,
    /// Budget **nombre** du flush de lumière du chemin chaud
    /// ([`World::flush_light_tracked`] / [`World::flush_light_near`]) :
    /// nombre maximal de chunks éclairés par appel. `None` = pas de budget
    /// explicite. Quand les deux budgets lumière sont `None`, le mode streaming
    /// (`chunk_budget = Some`) applique les limites **moteur**
    /// [`crate::world::light::ENGINE_LIGHT_FLUSH_MAX_CHUNKS`] /
    /// [`crate::world::light::ENGINE_LIGHT_FLUSH_MAX_MS`] : ce ne sont pas des
    /// valeurs de gameplay, seulement la borne de temps du thread principal.
    pub light_flush_budget_chunks: Option<usize>,
    /// Budget **temps** (ms) du flush de lumière du chemin chaud. Les chunks
    /// non traités restent dans `light_pending` et sont éclairés aux appels
    /// suivants (exactitude conservée, seule la latence change). Voir
    /// [`World::light_flush_budget_chunks`].
    pub light_flush_budget_ms: Option<f32>,
    /// **Génération asynchrone** (opt-in) : quand `true`, les chunks manquants
    /// sont générés par un pool de workers (`world::streaming::AsyncGenerator`)
    /// et le thread principal ne fait qu'insérer les résultats terminés dans
    /// la limite des budgets (`chunk_budget`/`generation_budget_ms`). `false`
    /// (défaut) conserve **exactement** le chemin synchrone historique : aucun
    /// test ni appelant existant n'est affecté. Seul `app/frame.rs` l'active
    /// pour le jeu.
    pub async_generation: bool,
    /// Nombre de threads du pool asynchrone (`0` = automatique, cf.
    /// [`crate::world::streaming::default_async_threads`]).
    pub async_generation_threads: usize,
    /// Époque de streaming : incrémentée à chaque changement de chunk joueur,
    /// de distance de rendu ou d'activation du mode asynchrone. Les résultats
    /// d'une époque antérieure sont jetés à la réception.
    generation_epoch: u64,
    /// Pool de workers (créé paresseusement, jamais dans `new`).
    async_generator: Option<crate::world::streaming::AsyncGenerator>,
    /// Diagnostic/tests : résultats asynchrones jetés (obsolètes, hors zone ou
    /// déjà présents) et chunks insérés par le chemin asynchrone.
    pub(crate) async_stale_results: u64,
    pub(crate) async_inserted_chunks: u64,
    /// Un chunk asynchrone a été inséré depuis le dernier recalage de lumière :
    /// quand la cible de streaming est complète, un flush complet remet la
    /// lumière dans l'état exact du chemin synchrone pour les petites zones
    /// (cf. `ASYNC_LIGHT_RESYNC_MAX_CHUNKS`), les flushs partiels par frame ne
    /// voyant pas les voisins arrivés après coup.
    async_light_resync: bool,
    /// Chunk du joueur lors du dernier appel **complet** de
    /// [`World::update_around_player`] : sert de « fast path » quand rien n'a
    /// bougé (même centre, aucun chunk manquant, aucune lumière/maillage en
    /// attente), pour éviter les parcours O(chunks) à chaque frame.
    last_center: Option<ChunkKey>,
    /// Distance de rendu du dernier appel complet : un changement (même sans
    /// déplacement) impose un parcours pour charger/décharger la nouvelle
    /// couronne.
    last_render_distance: i32,
    /// **POI des villages générés** (lits → `Home`, établis → `JobSite`,
    /// cloches → `Meeting`). Rempli quand un chunk de village est chargé ;
    /// partagé avec l'app (`App::mobs`) qui réserve les tickets des villageois.
    pub pois: PoiManager,
    /// Villages dont les villageois n'ont pas encore été instanciés par l'app.
    /// Rempli par [`World::register_village_chunk`], vidé par
    /// [`World::drain_pending_village_spawns`].
    pending_village_spawns: Vec<VillageStartInfo>,
    /// Entités de structures générées (sorcière/chat, illagers, shulkers,
    /// gardiens…), en attente d'instanciation par l'app.
    pending_structure_entity_spawns: Vec<((i32, i32, i32), &'static str)>,
    /// Objets de structures (élytre des cités de l'End), en attente.
    pending_structure_item_spawns: Vec<((i32, i32, i32), &'static str, &'static str)>,
    /// Entités de templates de structures / wagonnets de butin, en attente
    /// d'instanciation par l'app (NBT complet, position exacte, rotation).
    pending_structure_template_spawns:
        Vec<crate::world::gen::structure::StructureEntitySpawn>,
    /// Créatures initiales nées avec la génération/décoration d'un chunk
    /// (`ChunkStatus.SPAWN` → `spawnMobsForChunkGeneration`), en attente
    /// d'instanciation par l'app.
    pending_initial_mob_spawns: Vec<crate::entity::spawn::InitialMobSpawn>,
    /// Starts de village déjà mis en attente/instanciés (dédup reload/régén).
    village_starts_seen: ChunkSet,
    /// Chunks dont les POI de village ont déjà été scannés (dédup).
    village_chunks_scanned: ChunkSet,
}

/// Vrai si le chunk contient encore un `end_portal` ou `end_gateway` réel.
/// `Chunk::contains_block` teste la palette (qui peut retenir un état
/// inutilisé après édition) : pré-filtre O(palette), puis parcours exact des
/// voxels seulement pour les rares chunks qui en contiennent dans la palette.
fn chunk_has_end_portal_exact(
    chunk: &crate::world::chunk::Chunk,
    portal: u16,
    gateway: u16,
) -> bool {
    if !chunk.contains_block(portal) && !chunk.contains_block(gateway) {
        return false;
    }
    let found = std::sync::atomic::AtomicBool::new(false);
    chunk.for_each_block(|_, _, _, block| {
        if block == portal || block == gateway {
            found.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    found.load(std::sync::atomic::Ordering::Relaxed)
}

impl World {
    pub fn new() -> Self {
        Self::with_seed(42)
    }

    /// Crée un monde avec une graine 32 bits (compatibilité tests/API).
    pub fn with_seed(seed: u32) -> Self {
        Self::with_seed_i64(seed as i64)
    }

    /// Crée un monde avec une graine **64 bits** (graine Vanilla Java).
    pub fn with_seed_i64(seed: i64) -> Self {
        Self::with_seed_and_dimension_i64(seed, Dimension::Overworld)
    }

    /// Crée un monde d'une **dimension** donnée avec une graine 32 bits.
    pub fn with_seed_and_dimension(seed: u32, dimension: Dimension) -> Self {
        Self::with_seed_and_dimension_i64(seed as i64, dimension)
    }

    /// Crée un monde d'une **dimension** donnée (P7) : le générateur, les
    /// paramètres de génération (min_y/hauteur/bloc par défaut) et le stockage
    /// en découlent. La graine est conservée en **64 bits** (Java).
    pub fn with_seed_and_dimension_i64(seed: i64, dimension: Dimension) -> Self {
        // Les teintes de biome du maillage ont besoin de la graine (le chunk
        // ne la stocke pas) : cf. `mesher::set_world_seed`.
        crate::world::mesher::set_world_seed(seed as u64);
        // Un monde créé sans réglage explicite repart sans biome fixe (évite
        // qu'un `single_biome_surface` précédent de même graine fuite dans un
        // autre monde ; `set_fixed_biome` est appelé après construction par
        // le chargement d'un monde « biome unique »).
        crate::world::gen::chunk_gen::set_fixed_biome(seed, dimension, None);
        // Même remise à zéro pour le preset de monde (`normal` par défaut).
        crate::world::gen::chunk_gen::set_world_preset(seed, dimension, WorldPreset::Normal);
        Self {
            dimension,
            dimension_key: DimensionKey::from_builtin(dimension),
            superflat: false,
            flat_layers: None,
            custom_dimension: false,
            java_world: None,
            chunks: ChunkMap::default(),
            portal_chunks: ChunkSet::default(),
            cauldron_chunks: ChunkSet::default(),
            cauldron_chunks_scanned: ChunkSet::default(),
            meshes: ChunkValueMap::default(),
            mesh_revisions: ChunkValueMap::default(),
            section_meshes: SectionValueMap::default(),
            section_mesh_revisions: SectionValueMap::default(),
            section_mesh_generation: 0,
            lod_revisions: ChunkValueMap::default(),
            meshed_sections: SectionSet::default(),
            meshed_chunks: ChunkSet::default(),
            dirty_sections: SectionSet::default(),
            render_distance: RENDER_DISTANCE,
            stream_margin: 0,
            border_collision: None,
            generator: TerrainGenerator::new(seed),
            fixed_biome: None,
            world_preset: WorldPreset::Normal,
            next_mesh_revision: 0,
            edit_revision: Arc::new(AtomicU64::new(0)),
            edit_log: VecDeque::new(),
            decorated: ChunkSet::default(),
            carving_masks: ChunkValueMap::default(),
            fluid_dirty: Vec::new(),
            fluid_update_queue: Vec::new(),
            fluid_update_visited: PosSet::default(),
            neighbor_removed_frosted: PosSet::default(),
            light_dirty: false,
            light_pending: ChunkSet::default(),
            light_scan_needed: false,
            light_known_len: 0,
            decorate_candidates: ChunkSet::default(),
            decorate_known_len: 0,
            decorate_in_flight: ChunkSet::default(),
            async_decoration: false,
            orphan_meshes: 0,
            mesh_complete_chunks: ChunkSet::default(),
            mesh_requested_sections: SectionSet::default(),
            light_full_scans: 0,
            decorate_full_scans: 0,
            chunk_sweeps: 0,
            // Graine fixe : la simulation d'un monde est entièrement déterministe.
            fluid_rng: 0x5EED_F1A5,
            // Planificateur unifié : horloge à 0, files vides.
            ticks: crate::world::tick::TickScheduler::new(),
            neighbor_updates: crate::world::tick::NeighborQueue::default(),
            random_tick_speed: crate::world::tick::DEFAULT_RANDOM_TICK_SPEED,
            snow_accumulation_height: 1,
            pending_note_blocks: Vec::new(),
            pending_note_block_custom: Vec::new(),
            pending_portal_particles: Vec::new(),
            pending_dust_particles: Vec::new(),
            pending_entity_pushes: Vec::new(),
            pending_fluid_drops: Vec::new(),
            pending_piston_drops: Vec::new(),
            pending_scaffolding_drops: Vec::new(),
            pending_leaf_drops: Vec::new(),
            pending_fluid_fizz: Vec::new(),
            pending_bells: Vec::new(),
            pending_piston_events: Vec::new(),
            pending_block_sounds: Vec::new(),
            pending_composter_fills: Vec::new(),
            pending_composter_ready: Vec::new(),
            pending_dispenser_sounds: Vec::new(),
            pending_dispenser_mobs: Vec::new(),
            pending_dispenser_spawn_eggs: Vec::new(),
            pending_dispenser_shears: Vec::new(),
            pending_dispenser_boats: Vec::new(),
            pending_dispenser_minecarts: Vec::new(),
            pending_dispenser_armor_stands: Vec::new(),
            pending_dispenser_pattern_mobs: Vec::new(),
            pending_dispenser_armor: Vec::new(),
            pending_dispenser_mob_equip: Vec::new(),
            sculk_sensors: PosMap::default(),
            sculk_shriekers: PosMap::default(),
            local_player: Box::new(LocalPlayerState::default()),
            sculk_catalysts: PosMap::default(),
            end_gateways: PosMap::default(),
            pending_sculk_catalyst_effects: Vec::new(),
            pending_sculk_catalyst_particles: Vec::new(),
            pending_sculk_charge_events: Vec::new(),
            pending_egg_crack_events: Vec::new(),
            pending_sculk_clicks: Vec::new(),
            pending_vibration_particles: Vec::new(),
            pending_sculk_shrieker_effects: Vec::new(),
            pending_sculk_shriek_particles: Vec::new(),
            pending_warden_spawns: Vec::new(),
            pending_tadpole_spawns: Vec::new(),
            pending_portal_spawns: Vec::new(),
            pending_egg_spawns: Vec::new(),
            pending_sculk_shrieker_darkness: Vec::new(),
            vibration_log: Vec::new(),
            next_vibration_seq: 0,
            // `Difficulty.NORMAL` et `doWardenSpawning=true` (défauts Vanilla).
            difficulty: 2,
            do_warden_spawning: true,
            do_mob_spawning: false,
            warden_boxes: Vec::new(),
            // Règle `doFireTick` (défaut Vanilla true), synchronisée par l'app.
            do_fire_tick: true,
            water_source_conversion: true,
            lava_source_conversion: false,
            // Règle `tntExplosionDropDecay` (défaut Vanilla false).
            tnt_explosion_drop_decay: false,
            tick_scratch: Box::default(),
            simulation_distance: RENDER_DISTANCE,
            // PRNG xorshift des random ticks, dérivé de la graine (jamais 0).
            random_tick_rng: (seed as u64).wrapping_mul(0x9E37_79B9) as u32 | 1,
            random_tick_samples: 0,
            phase_log: Vec::with_capacity(5),
            last_served_ticks: Vec::new(),
            redstone_ticks: crate::redstone::RedstoneTicks::new(),
            command_blocks: crate::world::command_block::CommandBlockRegistry::default(),
            command_blocks_dirty: true,
            scoreboard: crate::world::scoreboard::Scoreboard::default(),
            custom_bossbars: crate::world::bossbar::CustomBossBars::new(),
            structure_blocks: crate::world::structure_block::StructureBlockRegistry::default(),
            data_packs: crate::world::data_pack::DataPackRegistry::default(),
            pending_commands: Vec::new(),
            max_command_chain_length: Self::MAX_PENDING_COMMANDS,
            defer_neighbor_updates: false,
            tick_redstone_notify: false,
            in_redstone_notify: false,
            cpu_mesh_bytes_released: 0,
            chunk_budget: None,
            generation_budget_ms: None,
            light_flush_budget_chunks: None,
            light_flush_budget_ms: None,
            async_generation: false,
            async_generation_threads: 0,
            generation_epoch: 0,
            async_generator: None,
            async_stale_results: 0,
            async_inserted_chunks: 0,
            async_light_resync: false,
            last_center: None,
            last_render_distance: 0,
            pois: PoiManager::new(),
            pending_village_spawns: Vec::new(),
            pending_structure_entity_spawns: Vec::new(),
            pending_structure_item_spawns: Vec::new(),
            pending_structure_template_spawns: Vec::new(),
            pending_initial_mob_spawns: Vec::new(),
            village_starts_seen: ChunkSet::default(),
            village_chunks_scanned: ChunkSet::default(),
        }
    }

    /// Crée un monde pour une **clé de dimension** arbitraire.
    ///
    /// Les builtins gardent leur profil de génération. Une clé custom utilise
    /// le profil Overworld pour le rendu/maillage mais `custom_dimension = true`
    /// interdit toute génération : seuls les chunks Anvil existent, les autres
    /// sont vides.
    pub fn with_seed_and_dimension_key_i64(seed: i64, key: DimensionKey) -> Self {
        let dimension = key.builtin_dim().unwrap_or(Dimension::Overworld);
        let mut world = Self::with_seed_and_dimension_i64(seed, dimension);
        world.dimension_key = key;
        world.custom_dimension = !key.builtin();
        world
    }

    /// Vrai si la dimension courante est importée uniquement (custom Java).
    pub fn is_custom_dimension(&self) -> bool {
        self.custom_dimension
    }

    /// Active/désactive la génération **superflat** (Overworld natif). Toute
    /// modification invalide les jobs asynchrones en vol et recrée le pool.
    pub fn set_superflat(&mut self, enabled: bool) {
        if self.superflat == enabled {
            return;
        }
        self.superflat = enabled;
        self.generation_epoch = self.generation_epoch.wrapping_add(1);
        self.async_generator = None;
    }

    /// Fixe les couches superflat personnalisées (IDs de blocs, de `min_y` vers
    /// le haut ; `None` = preset par défaut). Toute modification invalide les
    /// jobs asynchrones en vol et recrée le pool, comme [`World::set_superflat`].
    pub fn set_flat_layers(&mut self, layers: Option<Vec<u16>>) {
        let next = layers.map(Arc::new);
        let same = match (&self.flat_layers, &next) {
            (None, None) => true,
            (Some(a), Some(b)) => a.as_slice() == b.as_slice(),
            _ => false,
        };
        if same {
            return;
        }
        self.flat_layers = next;
        self.generation_epoch = self.generation_epoch.wrapping_add(1);
        self.async_generator = None;
    }

    /// Active le preset **`single_biome_surface`** : `FixedBiomeSource` avec le
    /// biome donné pour l'Overworld (`None` = source multi-noise normale).
    /// Le réglage est publié dans `gen::chunk_gen::set_fixed_biome` (graine +
    /// dimension) pour que tous les appelants worldgen/rendu/audio qui
    /// résolvent le générateur par graine voient la même source ; l'époque de
    /// génération est invalidée comme pour [`World::set_superflat`].
    pub fn set_fixed_biome(&mut self, biome: Option<crate::world::gen::biome::BiomeId>) {
        if self.fixed_biome == biome {
            return;
        }
        self.fixed_biome = biome;
        crate::world::gen::chunk_gen::set_fixed_biome(
            self.generator.seed(),
            self.dimension,
            biome,
        );
        self.generation_epoch = self.generation_epoch.wrapping_add(1);
        self.async_generator = None;
    }

    /// Active un **preset de monde** (`world_preset/*.json` : `normal`,
    /// `flat`, `large_biomes`, `amplified`, `single_biome_surface`).
    ///
    /// Pour l'Overworld, `large_biomes`/`amplified` sélectionnent leur
    /// `noise_settings` (`noise_settings/large_biomes.json` /
    /// `noise_settings/amplified.json`) et son routeur de densité ; le Nether
    /// et l'End restent sur leurs réglages respectifs. Le réglage est publié
    /// dans `gen::chunk_gen::set_world_preset` (graine + dimension) pour que
    /// tous les appelants worldgen/rendu/workers asynchrones qui résolvent le
    /// générateur par graine + dimension voient le même preset ; le cache de
    /// générateurs inclut le preset dans sa clé et l'époque de génération est
    /// invalidée comme pour [`World::set_superflat`].
    pub fn set_world_preset(&mut self, preset: WorldPreset) {
        if self.world_preset == preset {
            return;
        }
        self.world_preset = preset;
        crate::world::gen::chunk_gen::set_world_preset(
            self.generator.seed(),
            self.dimension,
            preset,
        );
        self.generation_epoch = self.generation_epoch.wrapping_add(1);
        self.async_generator = None;
    }

    /// Active/désactive la génération de terrain asynchrone (opt-in).
    ///
    /// Désactivée par défaut : le chemin synchrone historique reste
    /// byte-identique. L'activation (et toute modification de la cible de
    /// streaming) incrémente l'époque : les jobs déjà en vol restent dans le
    /// pool mais leurs résultats seront ignorés. La désactivation détruit le
    /// pool (les workers terminent le job courant puis s'arrêtent).
    pub fn set_async_generation(&mut self, enabled: bool) {
        if self.async_generation == enabled {
            return;
        }
        self.async_generation = enabled;
        self.generation_epoch = self.generation_epoch.wrapping_add(1);
        if !enabled {
            self.async_generator = None;
        }
    }

    /// Vrai si la génération asynchrone est active.
    pub fn async_generation_enabled(&self) -> bool {
        self.async_generation
    }

    /// Fixe le nombre de threads du pool asynchrone (`0` = automatique).
    /// Recrée le pool à la prochaine génération et invalide les jobs en vol.
    pub fn set_async_generation_threads(&mut self, threads: usize) {
        self.async_generation_threads = threads;
        self.generation_epoch = self.generation_epoch.wrapping_add(1);
        self.async_generator = None;
    }

    /// Nombre de threads configuré (`0` = automatique).
    pub fn async_generation_threads(&self) -> usize {
        self.async_generation_threads
    }

    /// Résultats asynchrones rejetés depuis la création (diagnostic/tests).
    pub fn async_stale_result_count(&self) -> u64 {
        self.async_stale_results
    }

    /// Chunks insérés par le chemin asynchrone depuis la création
    /// (diagnostic/tests).
    pub fn async_inserted_chunk_count(&self) -> u64 {
        self.async_inserted_chunks
    }

    /// Jobs de génération actuellement en vol (diagnostic/tests de
    /// backpressure : toujours ≤ `2 × threads`).
    pub fn async_in_flight(&self) -> usize {
        self.async_generator
            .as_ref()
            .map(|pool| pool.in_flight())
            .unwrap_or(0)
    }

    /// Crée (paresseusement) le pool de génération pour la graine/dimension
    /// courantes. Jamais appelé par `new` : le mode asynchrone doit être
    /// explicitement activé.
    fn ensure_async_generator(&mut self) -> bool {
        let dimension = self.dimension;
        let threads = if self.async_generation_threads == 0 {
            crate::world::streaming::default_async_threads()
        } else {
            self.async_generation_threads
        };
        let superflat = self.superflat;
        let flat_layers = self.flat_layers.clone();
        let recreate = match &self.async_generator {
            None => true,
            Some(pool) => {
                pool.dimension() != dimension
                    || pool.threads() != threads
                    || pool.superflat() != superflat
                    || pool.flat_layers() != flat_layers.as_deref().map(|v| v.as_slice())
            }
        };
        if recreate {
            self.async_generator = Some(crate::world::streaming::AsyncGenerator::new(
                self.generator.seed(),
                dimension,
                superflat,
                flat_layers,
                threads,
            ));
        }
        self.async_generator.is_some()
    }

    /// Envoie les clés manquantes au pool, dans l'ordre (déjà trié par
    /// distance), sans dépasser le plafond de jobs en vol. Les clés déjà en
    /// vol ou déjà chargées sont ignorées : aucun doublon de génération.
    fn enqueue_async_chunks(&mut self, missing: &[ChunkKey]) {
        if missing.is_empty() || !self.ensure_async_generator() {
            return;
        }
        let epoch = self.generation_epoch;
        let mut to_submit: Vec<ChunkKey> = Vec::new();
        {
            let Some(pool) = self.async_generator.as_ref() else {
                return;
            };
            let mut slots = pool.capacity().saturating_sub(pool.in_flight());
            for &key in missing {
                if slots == 0 {
                    break;
                }
                if self.chunks.contains_key(&key) || pool.is_in_flight(key) {
                    continue;
                }
                to_submit.push(key);
                slots -= 1;
            }
        }
        if let Some(pool) = self.async_generator.as_mut() {
            for key in to_submit {
                let _ = pool.submit(key, epoch);
            }
        }
    }

    /// Draine au plus `max` résultats terminés (et, si fourni, dans le budget
    /// temps) : seuls les résultats de l'époque courante, encore dans la zone
    /// de streaming (distance de rendu + marge) et pas déjà chargés sont
    /// insérés. Les autres sont comptés dans
    /// [`World::async_stale_result_count`] et jetés.
    ///
    /// Renvoie les clés insérées (leur 8-voisinage sera sali par l'appelant,
    /// comme pour le chemin synchrone).
    fn drain_async_chunks(
        &mut self,
        center: ChunkKey,
        max: usize,
        time_budget: Option<std::time::Duration>,
    ) -> Vec<ChunkKey> {
        let mut fresh = Vec::new();
        if max == 0 || self.async_generator.is_none() {
            return fresh;
        }
        let epoch = self.generation_epoch;
        // La zone « désirée » est celle du **streaming** (distance de rendu +
        // marge de préchargement), exactement celle dans laquelle
        // `enqueue_async_chunks` a soumis des jobs. Utiliser seulement
        // `render_distance` rejetait tous les chunks de la couronne de marge :
        // ils étaient régénérés à chaque frame puis jetés (churn CPU permanent
        // et `has_pending_streaming` toujours vrai).
        let radius = self.render_distance + self.stream_margin;
        // Les résultats **obsolètes** (ancienne époque après un téléport,
        // hors zone) ne coûtent qu'un rejet : on les draine sans les compter
        // dans le budget d'insertion, mais sans dépasser une frame de sondages.
        // Sinon il fallait `max` frames pour vider la file d'anciens jobs avant
        // que les nouveaux puissent être soumis (récupération lente après TP).
        let poll_cap = max
            + self
                .async_generator
                .as_ref()
                .map(|pool| pool.capacity())
                .unwrap_or(0);
        let start = std::time::Instant::now();
        let mut inserted = 0usize;
        let mut polls = 0usize;
        loop {
            if inserted >= max || polls >= poll_cap {
                break;
            }
            // Le premier résultat **inséré** est toujours accepté (budget nul
            // compris), puis on rend la main dès le budget temps dépassé.
            if inserted > 0 {
                if let Some(budget) = time_budget {
                    if start.elapsed() >= budget {
                        break;
                    }
                }
            }
            let Some(result) = self.async_generator.as_mut().and_then(|pool| pool.poll()) else {
                break;
            };
            polls += 1;
            let key = result.key;
            let desired = (key.0 - center.0).abs() <= radius && (key.1 - center.1).abs() <= radius;
            if result.epoch != epoch || !desired || self.chunks.contains_key(&key) {
                self.async_stale_results += 1;
                continue;
            }
            if let Some(mask) = result.mask {
                self.carving_masks.insert(key, mask);
            }
            self.chunks.insert(key, Arc::new(Mutex::new(result.chunk)));
            self.note_chunk_portals(key);
            if self.superflat {
                self.decorated.insert(key);
            }
            self.note_light_pending(key);
            self.async_light_resync = true;
            self.note_chunk_loaded(key);
            if !self.superflat {
                self.register_village_chunk(key);
                self.register_pending_containers(key);
                self.collect_structure_spawns(key);
            }
            self.async_inserted_chunks += 1;
            inserted += 1;
            fresh.push(key);
        }
        fresh
    }

    /// Enregistre les block entities de **structure** de ce chunk dès son
    /// insertion : Vanilla les crée au worldgen (`ChestBlockEntity`,
    /// `BrushableBlockEntity`, panneaux, générateurs, fourneaux, crânes…).
    ///
    /// Deux files globales sont consommées :
    /// 1. `gen::structure::template::take_pending_block_entities_in_chunk` :
    ///    NBT complet des blocs de templates (`BlockEntity.load` via
    ///    `block_entity_from_nbt`) ;
    /// 2. `block_entity::pending_loot` : tables `LootTable` posées par les
    ///    pièces procédurales (`set_chest_loot`), créées ici comme coffres /
    ///    distributeurs / blocs suspects portant la table.
    ///
    /// Les positions de `pending_loot` sont historiquement en y **worldgen**
    /// pour les structures (`min_y..max_y`) mais en y local pour certains
    /// appelants : [`Self::resolve_pending_loot_pos`] essaie la conversion
    /// `y - min_y` puis le y tel quel, en vérifiant le bloc réel du chunk.
    pub fn register_pending_containers(&mut self, key: ChunkKey) {
        let pending_block_entities =
            crate::world::gen::structure::template::take_pending_block_entities_in_chunk(
                self.dimension,
                self.generator.seed(),
                key.0,
                key.1,
            );
        for ((x, y, z), nbt) in pending_block_entities {
            let state = self.get_state_world(x, y, z);
            crate::world::gen::structure::template::materialize_pending_block_entity(
                (x, y, z),
                &nbt,
                state,
            );
        }
        if crate::world::block_entity::pending_chest_loot_count() == 0 {
            return;
        }
        for (pos, pending) in crate::world::block_entity::pending_entries_in_chunk(key.0, key.1) {
            let table = pending.table;
            let seed = pending.seed;
            let Some(pos) = self.resolve_pending_loot_pos(pos) else {
                continue;
            };
            // La table reste aussi dans la carte d'attente (les tests et le
            // drop la consultent) ; le coffre enregistré porte déjà la sienne.
            if crate::world::block_entity::is_registered(pos) {
                continue;
            }
            let state = self.get_state_world(pos.0, pos.1, pos.2);
            let block = crate::world::block::block_of_state(state);
            let name = crate::world::chunk::block_name(block);
            if crate::world::block_entity::chest::is_chest_block(block) {
                let mut c = crate::world::block_entity::ChestState::single();
                c.loot_table = Some(table);
                c.loot_table_seed = seed;
                crate::world::block_entity::store(
                    pos,
                    crate::world::block_entity::BlockEntity::Chest(c),
                );
                // Moitié partenaire d'un double coffre : le NBT de structure ne
                // porte souvent la table que sur une moitié ; l'autre doit
                // quand même exister pour le rendu (`ENTITYBLOCK_ANIMATED`).
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let npos = (pos.0 + dx, pos.1, pos.2 + dz);
                    if crate::world::block_entity::is_registered(npos) {
                        continue;
                    }
                    let nstate = self.get_state_world(npos.0, npos.1, npos.2);
                    let nblock = crate::world::block::block_of_state(nstate);
                    if crate::world::chunk::block_name(nblock) == name {
                        crate::world::block_entity::store(
                            npos,
                            crate::world::block_entity::BlockEntity::Chest(
                                crate::world::block_entity::ChestState::single(),
                            ),
                        );
                    }
                }
            } else if name == "dispenser" || name == "dropper" {
                let mut d =
                    crate::world::block_entity::DispenserState::new(name == "dropper");
                d.loot_table = Some(table);
                d.loot_table_seed = seed;
                crate::world::block_entity::store(
                    pos,
                    crate::world::block_entity::BlockEntity::Dispenser(d),
                );
            } else if crate::world::block_entity::brushable::is_brushable_block(block) {
                // Bloc suspect de structure : `BrushableBlockEntity` porte sa
                // `LootTable` (archaeology/…) dès la génération ; le tirage
                // reste paresseux (premier brossage).
                let Some(table_name) = crate::minecraft_data::loot::table_name(table) else {
                    continue;
                };
                let mut state = crate::world::block_entity::BrushableState::new();
                state.set_loot_table(table_name, seed);
                crate::world::block_entity::store(
                    pos,
                    crate::world::block_entity::BlockEntity::Brushable(state),
                );
            }
        }
    }

    /// Convertit une position de `pending_loot` en position **moteur**
    /// (`y` local 0..height) : les structures stockent le y worldgen
    /// (`y - min_y`), les tests/appels directs un y local. On vérifie lequel
    /// des deux candidats porte un bloc conteneur dans le chunk chargé.
    fn resolve_pending_loot_pos(&self, pos: crate::world::block_entity::Pos) -> Option<crate::world::block_entity::Pos> {
        let min_y = self.dimension.min_y();
        let height = self.dimension.height();
        let is_pending_container = |block: u16| -> bool {
            crate::world::block_entity::chest::is_chest_block(block)
                || matches!(crate::world::chunk::block_name(block), "dispenser" | "dropper")
                || crate::world::block_entity::brushable::is_brushable_block(block)
        };
        let candidates = [(pos.0, pos.1 - min_y, pos.2), pos];
        for (i, cand) in candidates.iter().enumerate() {
            // Si `min_y == 0` les deux candidats coïncident.
            if i == 1 && cand.1 == candidates[0].1 {
                continue;
            }
            if !(0..height).contains(&cand.1) {
                continue;
            }
            let state = self.get_state_world(cand.0, cand.1, cand.2);
            if is_pending_container(crate::world::block::block_of_state(state)) {
                return Some(*cand);
            }
        }
        None
    }

    /// `Raid.findRandomSpawnPos` : hauteur `WORLD_SURFACE` (premier air au
    /// dessus du bloc le plus haut) d'une colonne où un raid peut apparaître.
    ///
    /// Conditions Vanilla : `hasChunksAt(x-10, z-10, x+10, z+10)` (tous les
    /// chunks de la boîte chargés), puis
    /// `NaturalSpawner.isSpawnPositionOk(ON_GROUND, ..., RAVAGER)` ou sol en
    /// neige avec air au-dessus. Renvoie `None` si la colonne est invalide.
    pub fn raid_spawn_y(&self, x: i32, z: i32) -> Option<i32> {
        let cx0 = (x - 10).div_euclid(CHUNK_SIZE_X as i32);
        let cx1 = (x + 10).div_euclid(CHUNK_SIZE_X as i32);
        let cz0 = (z - 10).div_euclid(CHUNK_SIZE_Z as i32);
        let cz1 = (z + 10).div_euclid(CHUNK_SIZE_Z as i32);
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                if !self.chunks.contains_key(&(cx, cz)) {
                    return None;
                }
            }
        }
        let y = crate::world::wandering_trader::world_surface_y(self, x, z);
        if crate::world::wandering_trader::spawn_position_ok(self, x, y, z) {
            return Some(y);
        }
        let below = crate::minecraft_data::block_name(self.get_block_world(x, y - 1, z));
        let at = crate::minecraft_data::block_name(self.get_block_world(x, y, z));
        (below == "snow" && at == "air").then_some(y)
    }

    /// `PoiManager.sectionsToVillage(SectionPos)` : distance de Manhattan en
    /// sections 16³ au centre de village occupé le plus proche (niveau 0 pour
    /// un POI de village `PoiTypeTags.VILLAGE` — `home`/`meeting`/`job_site` —
    /// **occupé** : `isOccupied` = `freeTickets != maxTickets`), plafonnée à 7
    /// (`Level` sans village, `isCloseToVillage` refuse > 6). Le `DistanceTracker`
    /// de Vanilla est un BFS multi-source sur le graphe des sections (faces) :
    /// la distance minimale est exactement la distance de Manhattan 3D.
    ///
    /// Écart documenté : seuls les POI chargés de `world.pois` comptent (pas de
    /// chargement paresseux des sections non chargées).
    pub fn sections_to_village(&self, section: (i32, i32, i32)) -> i32 {
        // Recherche bornée à l'index par chunk (`|Δsection| ≤ 6` pour toute
        // distance < 7) : équivalent exact du balayage global, sans parcourir
        // les milliers de POI hors de portée.
        self.pois.min_village_section_distance(section)
    }

    /// `ServerLevel.isVillage(BlockPos)` : `sectionsToVillage <= 1`.
    pub fn is_village_at(&self, pos: Pos) -> bool {
        self.sections_to_village((pos.x >> 4, pos.y >> 4, pos.z >> 4)) <= 1
    }

    /// `ServerLevel.isCloseToVillage(BlockPos, int)`: `distance > 6` est faux,
    /// sinon `sectionsToVillage(section) <= distance`.
    pub fn is_close_to_village(&self, pos: Pos, distance: i32) -> bool {
        distance <= 6 && self.sections_to_village((pos.x >> 4, pos.y >> 4, pos.z >> 4)) <= distance
    }

    /// `Raid.moveRaidCenterToNearbyVillageSection` : centre de section
    /// (`SectionPos.center()`, `sx*16+8, sy*16+8, sz*16+8`) d'une section de
    /// village (`isVillage` : à ≤ 1 section d'un POI de village) dans le cube
    /// de ±2 sections autour de `center`, la plus proche de `center`.
    pub fn nearby_village_section_center(&self, center: Pos) -> Option<Pos> {
        let csx = center.x >> 4;
        let csy = center.y >> 4;
        let csz = center.z >> 4;
        let mut best: Option<(i64, Pos)> = None;
        // Un POI ne peut contribuer que si sa section x/z est à ±3 de celle du
        // centre (`±2` pour la section candidate, `±1` pour le voisinage testé).
        self.pois.for_each_in_chunk_range(
            csx - 3,
            csx + 3,
            csz - 3,
            csz + 3,
            |record| {
                // `isVillageCenter` : POI de village **occupé** uniquement.
                if !matches!(
                    record.kind,
                    PoiType::Home | PoiType::Meeting | PoiType::JobSite
                ) || record.free_tickets == record.max_tickets
                {
                    return;
                }
                let rsx = record.pos.x >> 4;
                let rsy = record.pos.y >> 4;
                let rsz = record.pos.z >> 4;
                for (dx, dy, dz) in [
                    (0, 0, 0),
                    (1, 0, 0),
                    (-1, 0, 0),
                    (0, 1, 0),
                    (0, -1, 0),
                    (0, 0, 1),
                    (0, 0, -1),
                ] {
                    let sx = rsx + dx;
                    let sy = rsy + dy;
                    let sz = rsz + dz;
                    if (sx - csx).abs() > 2 || (sy - csy).abs() > 2 || (sz - csz).abs() > 2 {
                        continue;
                    }
                    let cand = Pos::new(sx * 16 + 8, sy * 16 + 8, sz * 16 + 8);
                    let dx = i64::from(cand.x - center.x);
                    let dy = i64::from(cand.y - center.y);
                    let dz = i64::from(cand.z - center.z);
                    let d2 = dx * dx + dy * dy + dz * dz;
                    if best.is_none_or(|(best_d2, _)| d2 < best_d2) {
                        best = Some((d2, cand));
                    }
                }
            },
        );
        best.map(|(_, pos)| pos)
    }

    /// `BehaviorUtils.findSectionClosestToVillage(level, section, radius)`
    /// (BehaviorUtils.java:99-104) : centre de la section (`SectionPos.center`)
    /// dont `sectionsToVillage` est strictement inférieur à celui de la section
    /// de `center`, dans le cube `±radius` de sections ; à défaut, la section
    /// d'origine. Ordre de parcours `(x, y, z)` croissant (départage stable).
    pub fn find_section_closest_to_village(&self, center: Pos, radius: i32) -> Pos {
        let csx = center.x >> 4;
        let csy = center.y >> 4;
        let csz = center.z >> 4;
        let initial = self.sections_to_village((csx, csy, csz));
        let mut best_dist = initial;
        let mut best = (csx, csy, csz);
        for sx in (csx - radius)..=(csx + radius) {
            for sy in (csy - radius)..=(csy + radius) {
                for sz in (csz - radius)..=(csz + radius) {
                    let d = self.sections_to_village((sx, sy, sz));
                    if d < best_dist {
                        best_dist = d;
                        best = (sx, sy, sz);
                    }
                }
            }
        }
        Pos::new(best.0 * 16 + 8, best.1 * 16 + 8, best.2 * 16 + 8)
    }

    /// Starts de village visibles depuis `(cx, cz)` (lecture seule).
    ///
    /// Utilise le `StructureManager` réel (set `villages` uniquement) : même
    /// résultat que la génération, sans écrire dans un chunk. Sert de source
    /// publique aux tests et à l'app ; [`World::register_village_chunk`] s'en
    /// sert pour alimenter les files d'attente internes.
    pub fn village_starts_for_chunk(&self, cx: i32, cz: i32) -> Vec<VillageStartInfo> {
        crate::world::gen::with_world_gen_dim(self.generator.seed(), self.dimension, |gen| {
            gen.village_starts_for_chunk(cx, cz)
        })
        .unwrap_or_default()
    }

    /// Villages en attente d'instanciation (lecture seule, ordre d'arrivée
    /// déterministe : ordre de chargement des chunks).
    pub fn pending_village_spawns(&self) -> &[VillageStartInfo] {
        &self.pending_village_spawns
    }

    /// Retire et renvoie les villages en attente. L'app les consomme pour créer
    /// les villageois (`app::mobs::spawn_pending_village_villagers`). Les starts
    /// restent marqués « vus » : un rechargement ne les remet pas en attente.
    /// Draine les demandes de `Block.pushEntitiesUp` à appliquer aux entités.
    pub fn take_pending_entity_pushes(&mut self) -> Vec<crate::physics::collision::PendingEntityPush> {
        std::mem::take(&mut self.pending_entity_pushes)
    }

    /// Draine les blocs de note joués (`NoteBlock.playNote`).
    pub fn take_note_block_events(&mut self) -> Vec<((i32, i32, i32), &'static str, u8)> {
        std::mem::take(&mut self.pending_note_blocks)
    }

    /// Draine les notes à son personnalisé (`note_block_sound` d'une tête
    /// au-dessus, `NoteBlock.triggerEvent` → `getCustomSoundId`).
    pub fn take_note_block_custom_events(&mut self) -> Vec<((i32, i32, i32), String)> {
        std::mem::take(&mut self.pending_note_block_custom)
    }

    /// Draine les particules `PORTAL` des téléportations d'œuf de dragon.
    pub fn take_portal_particles(&mut self) -> Vec<([f32; 3], [f32; 3])> {
        std::mem::take(&mut self.pending_portal_particles)
    }

    /// Draine les particules `DUST` rouges des minerais de redstone.
    pub fn take_dust_particles(&mut self) -> Vec<([f32; 3], u32)> {
        std::mem::take(&mut self.pending_dust_particles)
    }

    /// Blocs détruits par un fluide (`WaterFluid.beforeDestroyingBlock`) à
    /// convertir en items au sol par l'app (`spawn_drops_state`).
    pub fn take_fluid_drops(&mut self) -> Vec<((i32, i32, i32), u16)> {
        std::mem::take(&mut self.pending_fluid_drops)
    }

    /// Blocs détruits par un piston (`PistonBaseBlock.moveBlocks`) à convertir
    /// en items au sol par l'app (`spawn_drops_state`).
    pub fn take_piston_drops(&mut self) -> Vec<((i32, i32, i32), u16)> {
        std::mem::take(&mut self.pending_piston_drops)
    }

    /// Échafaudages détruits au tick planifié (`ScaffoldingBlock.tick`) à
    /// convertir en items au sol par l'app (`spawn_drops_state`).
    pub fn take_scaffolding_drops(&mut self) -> Vec<((i32, i32, i32), u16)> {
        std::mem::take(&mut self.pending_scaffolding_drops)
    }

    /// Feuilles décomposées au random tick (`LeavesBlock.randomTick`) à
    /// convertir en items au sol par l'app (`spawn_drops_state`).
    pub fn take_leaf_drops(&mut self) -> Vec<((i32, i32, i32), u16)> {
        std::mem::take(&mut self.pending_leaf_drops)
    }

    /// `levelEvent(1501)` de la lave (`LavaFluid.beforeDestroyingBlock`) :
    /// positions où jouer le fizz (fumée + `block.lava.extinguish`).
    pub fn take_fluid_fizz(&mut self) -> Vec<(i32, i32, i32)> {
        std::mem::take(&mut self.pending_fluid_fizz)
    }

    /// Draine les coups de cloche (`BellBlock.attemptToRing`).
    pub fn take_bell_events(&mut self) -> Vec<(i32, i32, i32)> {
        std::mem::take(&mut self.pending_bells)
    }

    /// Draine les sons de piston (`(base, extension)`).
    pub fn take_piston_events(&mut self) -> Vec<((i32, i32, i32), bool)> {
        std::mem::take(&mut self.pending_piston_events)
    }

    /// Draine les sons de blocs ponctuels des ticks planifiés
    /// (`(pos, nom, volume, pitch)`).
    pub fn take_block_sounds(&mut self) -> Vec<((i32, i32, i32), &'static str, f32, f32)> {
        std::mem::take(&mut self.pending_block_sounds)
    }

    /// Draine les remplissages de composteur par hopper (`levelEvent(1500)`).
    pub fn take_composter_fills(&mut self) -> Vec<((i32, i32, i32), bool)> {
        std::mem::take(&mut self.pending_composter_fills)
    }

    /// Draine les composteurs arrivés à maturité (`block.composter.ready`).
    pub fn take_composter_ready(&mut self) -> Vec<(i32, i32, i32)> {
        std::mem::take(&mut self.pending_composter_ready)
    }

    /// Draine les sons des distributeurs/goutteurs.
    pub fn take_dispenser_sounds(&mut self) -> Vec<((i32, i32, i32), &'static str, f32, f32)> {
        std::mem::take(&mut self.pending_dispenser_sounds)
    }

    /// Draine les abeilles relâchées par un distributeur.
    pub fn take_dispenser_mobs(
        &mut self,
    ) -> Vec<((i32, i32, i32), crate::entity::mob::Mob)> {
        std::mem::take(&mut self.pending_dispenser_mobs)
    }

    /// Draine les mobs créés par des œufs de spawn distribués.
    pub fn take_dispenser_spawn_eggs(&mut self) -> Vec<crate::entity::mob::Mob> {
        std::mem::take(&mut self.pending_dispenser_spawn_eggs)
    }

    /// Draine les demandes de tonte de mouton par un distributeur.
    pub fn take_dispenser_shears(
        &mut self,
    ) -> Vec<crate::world::block_entity::dispenser::DispenserShearRequest> {
        std::mem::take(&mut self.pending_dispenser_shears)
    }

    /// Draine les bateaux posés par un distributeur.
    pub fn take_dispenser_boats(&mut self) -> Vec<crate::world::vehicle::Boat> {
        std::mem::take(&mut self.pending_dispenser_boats)
    }

    /// Draine les wagonnets posés par un distributeur.
    pub fn take_dispenser_minecarts(&mut self) -> Vec<crate::world::vehicle::Minecart> {
        std::mem::take(&mut self.pending_dispenser_minecarts)
    }

    /// Draine les armor stands posés par un distributeur.
    pub fn take_dispenser_armor_stands(
        &mut self,
    ) -> Vec<crate::entity::armor_stand::ArmorStand> {
        std::mem::take(&mut self.pending_dispenser_armor_stands)
    }

    /// Draine les mobs invoqués par les motifs de blocs (golems, wither).
    pub fn take_dispenser_pattern_mobs(&mut self) -> Vec<crate::entity::mob::Mob> {
        std::mem::take(&mut self.pending_dispenser_pattern_mobs)
    }

    /// Draine les demandes d'équipement d'armure/tête.
    pub fn take_dispenser_armor(
        &mut self,
    ) -> Vec<crate::world::block_entity::dispenser::DispenserArmorRequest> {
        std::mem::take(&mut self.pending_dispenser_armor)
    }

    /// Draine les demandes d'équipement de monture.
    pub fn take_dispenser_mob_equip(
        &mut self,
    ) -> Vec<crate::world::block_entity::dispenser::DispenserMobEquipRequest> {
        std::mem::take(&mut self.pending_dispenser_mob_equip)
    }

    pub fn drain_pending_village_spawns(&mut self) -> Vec<VillageStartInfo> {
        std::mem::take(&mut self.pending_village_spawns)
    }

    /// Retire et renvoie les spawns d'entités de structures en attente
    /// (`Mob::new` côté app).
    pub fn drain_pending_structure_entity_spawns(
        &mut self,
    ) -> Vec<((i32, i32, i32), &'static str)> {
        std::mem::take(&mut self.pending_structure_entity_spawns)
    }

    /// Retire et renvoie les objets de structures en attente (élytre et
    /// orientation du cadre d'objet : `((x, y, z), item, facing)`).
    pub fn drain_pending_structure_item_spawns(
        &mut self,
    ) -> Vec<((i32, i32, i32), &'static str, &'static str)> {
        std::mem::take(&mut self.pending_structure_item_spawns)
    }

    /// Retire et renvoie les entités de templates/wagonnets de structures en
    /// attente (NBT complet, position exacte, rotation).
    pub fn drain_pending_structure_template_spawns(
        &mut self,
    ) -> Vec<crate::world::gen::structure::StructureEntitySpawn> {
        std::mem::take(&mut self.pending_structure_template_spawns)
    }

    /// Retire et renvoie les créatures initiales de génération de chunk en
    /// attente (`ChunkStatus.SPAWN`).
    pub fn drain_pending_initial_mob_spawns(
        &mut self,
    ) -> Vec<crate::entity::spawn::InitialMobSpawn> {
        std::mem::take(&mut self.pending_initial_mob_spawns)
    }

    /// File une créature initiale (usage des tests de l'app : le chemin réel
    /// est `spawn_initial_mobs_for_chunk`).
    #[cfg(test)]
    pub(crate) fn push_initial_mob_spawn_for_test(
        &mut self,
        spawn: crate::entity::spawn::InitialMobSpawn,
    ) {
        self.pending_initial_mob_spawns.push(spawn);
    }

    /// `ChunkStatus.SPAWN` (Overworld/Nether natif, hors superflat/Java) :
    /// génère les créatures initiales du chunk `key` désormais décoré
    /// (`NoiseBasedChunkGenerator.spawnOriginalMobs` →
    /// `NaturalSpawner.spawnMobsForChunkGeneration`) et les met en file pour
    /// l'app. Ne fait rien si `disable_mob_generation` (End) ou si le biome
    /// n'a pas de créatures.
    pub(crate) fn spawn_initial_mobs_for_chunk(&mut self, key: ChunkKey) {
        if self.java_world.is_some() || self.superflat || self.custom_dimension {
            return;
        }
        let seed = self.generator.seed();
        let dimension = self.dimension;
        let Some(generator) = crate::world::gen::world_gen_rc_dim(seed, dimension) else {
            return;
        };
        if generator.gen_settings.disable_mob_generation {
            return;
        }
        let min_x = key.0 * CHUNK_SIZE_X as i32;
        let min_z = key.1 * CHUNK_SIZE_Z as i32;
        let max_y = generator.settings.min_y + generator.settings.height;
        let biome_id = generator.biome_at(min_x, max_y - 1, min_z);
        let Some(biome) = crate::world::gen::biome::biome(biome_id) else {
            return;
        };
        let Some(arc) = self.chunks.get(&key).cloned() else {
            return;
        };
        let spawns = {
            let Ok(chunk) = arc.lock() else {
                return;
            };
            crate::entity::spawn::initial_mob_spawns_for_chunk(
                &chunk, seed, dimension, biome,
            )
        };
        if !spawns.is_empty() {
            self.pending_initial_mob_spawns.extend(spawns);
        }
    }

    /// Vide les spawns d'entités/objets de structures portés par le chunk
    /// `key` dans les files d'attente du monde. Idempotent : les vecteurs du
    /// chunk sont drainés, un second appel ne duplique rien.
    pub fn collect_structure_spawns(&mut self, key: ChunkKey) {
        let Some(arc) = self.chunks.get(&key).cloned() else {
            return;
        };
        let Ok(mut chunk) = arc.lock() else {
            return;
        };
        if !chunk.structure_entity_spawns.is_empty() {
            self.pending_structure_entity_spawns
                .append(&mut chunk.structure_entity_spawns);
        }
        if !chunk.structure_item_spawns.is_empty() {
            self.pending_structure_item_spawns
                .append(&mut chunk.structure_item_spawns);
        }
        if !chunk.structure_template_entity_spawns.is_empty() {
            self.pending_structure_template_spawns
                .append(&mut chunk.structure_template_entity_spawns);
        }
    }

    /// Registre POI des villages (lecture seule).
    pub fn pois(&self) -> &PoiManager {
        &self.pois
    }

    /// Registre POI des villages (mutable : réservation des tickets par
    /// `entity::villager::acquire_pois`).
    pub fn pois_mut(&mut self) -> &mut PoiManager {
        &mut self.pois
    }

    /// Enregistre les POI de village du chunk et met en attente ses starts.
    ///
    /// Appelé à l'insertion d'un chunk (génération ou rechargement). Idempotent
    /// par chunk (`village_chunks_scanned`) et par start
    /// (`village_starts_seen`) : un rechargement ne duplique ni les POI ni les
    /// villageois. Les mondes Java (lecture seule) et les autres dimensions sont
    /// ignorés.
    pub fn register_village_chunk(&mut self, key: ChunkKey) {
        if self.java_world.is_some() || self.dimension != Dimension::Overworld {
            return;
        }
        if !crate::world::gen::chunk_gen::generate_structures_enabled(
            self.generator.seed(),
            self.dimension,
        ) {
            return;
        }
        if !self.village_chunks_scanned.insert(key) {
            return;
        }
        let starts = self.village_starts_for_chunk(key.0, key.1);
        if starts.is_empty() {
            return;
        }
        let Some(arc) = self.chunks.get(&key).cloned() else {
            return;
        };
        // Scan des blocs **réellement posés** dans ce chunk, restreint aux
        // boîtes des villages visibles (pas de POI hors village).
        let found = match arc.lock() {
            Ok(chunk) => scan_village_pois_in_chunk(&chunk, key, &starts),
            Err(_) => Vec::new(),
        };
        for (pos, kind) in found {
            // `AlreadyExists` (double scan) est sans effet.
            let _ = self.pois.add_default(pos, kind);
        }
        for info in starts {
            if self.village_starts_seen.insert(info.start_chunk) {
                self.pending_village_spawns.push(info);
            }
        }
    }

    /// Obtient ou crée un chunk.
    ///
    /// Monde Java : les chunks `full` sont lus depuis Anvil et marqués
    /// `decorated` (aucune feature ne doit réécrire un chunk importé) ; les
    /// chunks absents/partiels retombent sur le worldgen pour les builtins.
    /// Une dimension **custom** ne génère jamais rien : un chunk absent reste
    /// vide (void).
    pub fn get_or_create_chunk(&mut self, chunk_x: i32, chunk_z: i32) -> Arc<Mutex<Chunk>> {
        let key = (chunk_x, chunk_z);
        if let Some(arc) = self.chunks.get(&key) {
            return arc.clone();
        }
        if let Some(java) = self.java_world.clone() {
            let loaded = if self.custom_dimension {
                java.load_chunk_by_key(chunk_x, chunk_z, self.dimension_key)
            } else {
                java.load_chunk(chunk_x, chunk_z, self.dimension)
            };
            if let Some(chunk) = loaded {
                self.decorated.insert(key);
                // Monde Java : la lumière Anvil est la vérité quand elle est
                // présente ; sinon le chunk doit être éclairé comme un chunk
                // généré.
                if !chunk.light_init() {
                    self.note_light_pending(key);
                } else {
                    self.light_known_len += 1;
                }
                let arc = Arc::new(Mutex::new(chunk));
                self.chunks.insert(key, arc.clone());
                self.note_chunk_portals(key);
                self.decorate_known_len += 1;
                return arc;
            }
            // Dimension custom : jamais de worldgen. Un chunk absent de la
            // source reste **vide** (void), avec une lumière pleine et déjà
            // initialisée pour éviter un recalcul inutile.
            if self.custom_dimension {
                let mut chunk = Chunk::new(chunk_x, chunk_z);
                chunk.mark_light_initialized();
                self.decorated.insert(key);
                let arc = Arc::new(Mutex::new(chunk));
                self.chunks.insert(key, arc.clone());
                self.note_chunk_portals(key);
                self.light_known_len += 1;
                self.decorate_known_len += 1;
                return arc;
            }
        }
        // Garde-fou : même sans source Java chargée, une dimension custom ne
        // génère jamais de terrain.
        if self.custom_dimension {
            let mut chunk = Chunk::new(chunk_x, chunk_z);
            chunk.mark_light_initialized();
            self.decorated.insert(key);
            let arc = Arc::new(Mutex::new(chunk));
            self.chunks.insert(key, arc.clone());
            self.note_chunk_portals(key);
            self.light_known_len += 1;
            self.decorate_known_len += 1;
            return arc;
        }
        let dimension = self.dimension;
        let seed = self.generator.seed();
        let superflat = self.superflat;
        let flat_layers = self.flat_layers.clone();
        let mut created = false;
        let arc = self
            .chunks
            .entry(key)
            .or_insert_with(|| {
                let (chunk, mask) = generate_chunk(
                    key,
                    seed,
                    dimension,
                    superflat,
                    flat_layers.as_deref().map(|v| v.as_slice()),
                );
                if let Some(mask) = mask {
                    self.carving_masks.insert(key, mask);
                }
                created = true;
                Arc::new(Mutex::new(chunk))
            })
            .clone();
        if created {
            if self.superflat {
                // `FlatLevelSource` : aucun `ChunkStatus.FEATURES`, les chunks
                // plats sont complets dès leur génération (pas de décoration
                // asynchrone ni d'arbres flottants).
                self.decorated.insert(key);
            }
            self.note_light_pending(key);
            self.note_chunk_loaded(key);
            if !self.superflat {
                self.register_village_chunk(key);
                self.register_pending_containers(key);
                self.collect_structure_spawns(key);
            }
        }
        arc
    }

    /// Enregistre un chunk dans la file de lumière (inséré, décoré ou édité
    /// avant son éclairage initial) : le prochain flush rapide le traitera
    /// sans scanner tout le monde.
    fn note_light_pending(&mut self, key: ChunkKey) {
        self.note_light_dirty_key(key);
        self.light_known_len += 1;
    }

    /// Ajoute un chunk **déjà chargé** à la file de lumière (décoration,
    /// édition avant l'éclairage initial), sans toucher au compte de chunks.
    fn note_light_dirty_key(&mut self, key: ChunkKey) {
        self.light_pending.insert(key);
        self.light_dirty = true;
    }

    /// Signale qu'un écrivain **hors** `World` a modifié un chunk sans passer
    /// par un point de passage suivi (API de compatibilité) : le prochain
    /// flush rapide refait un scan complet, comme avant l'optimisation.
    pub fn mark_light_dirty(&mut self) {
        self.light_scan_needed = true;
        self.light_dirty = true;
    }

    /// Enregistre un chunk nouvellement chargé comme candidat de décoration
    /// (lui et ses 8 voisins déjà chargés) : un chunk devient décorable quand
    /// son voisinage 3×3 est complet.
    /// Met à jour l'index [`World::portal_chunks`] pour la clé `key` en
    /// scannant la palette du chunk (O(palette)) : le rendu des portails de
    /// l'End n'a plus à verrouiller tous les chunks chargés chaque frame.
    pub fn note_chunk_portals(&mut self, key: ChunkKey) {
        let portal_id = crate::world::block::portal::end_portal_block_id();
        let gateway_id = crate::world::block::portal::end_gateway_block_id();
        let (has, has_cauldron) = match self.chunks.get(&key) {
            Some(arc) => match arc.lock() {
                Ok(mut chunk) => (
                    chunk_has_end_portal_exact(&chunk, portal_id, gateway_id),
                    !chunk.cauldron_positions().is_empty(),
                ),
                // Verrou empoisonné : on conserve les clés par prudence (le
                // rendu saura ignorer le chunk, la pluie relira sans paniquer).
                Err(_) => (true, true),
            },
            None => (false, false),
        };
        if has {
            self.portal_chunks.insert(key);
        } else {
            self.portal_chunks.remove(&key);
        }
        if has_cauldron {
            self.cauldron_chunks.insert(key);
        } else {
            self.cauldron_chunks.remove(&key);
        }
        self.cauldron_chunks_scanned.insert(key);
    }

    fn note_chunk_loaded(&mut self, key: ChunkKey) {
        // Une nouvelle colonne peut contenir des sections à mailler : elle ne
        // peut pas être « complète » (le balayage la visitera dans l'ordre de
        // distance, cf. `sections_without_mesh_limited`).
        self.mesh_complete_chunks.remove(&key);
        if !self.decorated.contains(&key) {
            self.decorate_candidates.insert(key);
        }
        for (dx, dz) in NEIGHBOR_OFFSETS_8 {
            let nk = (key.0 + dx, key.1 + dz);
            if self.chunks.contains_key(&nk) && !self.decorated.contains(&nk) {
                self.decorate_candidates.insert(nk);
            }
        }
        self.decorate_known_len += 1;
    }

    /// Génère les chunks manquants d'un lot, **en parallèle** (rayon) au-delà
    /// d'un seuil, puis applique la **décoration** (`ChunkStatus.FEATURES`).
    ///
    /// Les générateurs worldgen sont mis en cache **par thread**
    /// (cf. `gen::with_world_gen`), donc chaque worker rayon charge son propre
    /// `OverworldGenerator` (les `Rc` du graphe de densité ne sont pas `Send`) ;
    /// le résultat est identique quelle que soit l'affectation des chunks aux
    /// threads (déterminisme par graine). La décoration, elle, est séquentielle
    /// et dans l'ordre trié des clés (les features écrivent dans les chunks
    /// voisins via le `WorldGenRegion` 3×3 : un ordre fixe garantit le
    /// déterminisme).
    fn generate_missing_chunks(
        &mut self,
        keys: &[ChunkKey],
        time_budget: Option<std::time::Duration>,
    ) -> Vec<ChunkKey> {
        if keys.is_empty() {
            return Vec::new();
        }
        let mut keys: Vec<ChunkKey> = keys.to_vec();
        // Chunks effectivement ajoutés par cet appel (chargés depuis Anvil ou
        // générés) : l'appelant s'en sert pour salir leur 8-voisinage sans
        // recopier tout l'ensemble des clés chargées (cf. `update_around_player`).
        let mut fresh: Vec<ChunkKey> = Vec::new();

        // Garde-fou : une dimension custom sans source Java ne génère rien.
        if self.custom_dimension && self.java_world.is_none() {
            for key in keys {
                let mut chunk = Chunk::new(key.0, key.1);
                chunk.mark_light_initialized();
                self.decorated.insert(key);
                self.chunks.insert(key, Arc::new(Mutex::new(chunk)));
                self.note_chunk_portals(key);
                self.light_known_len += 1;
                self.decorate_known_len += 1;
                fresh.push(key);
            }
            return fresh;
        }

        // Monde Java : charger d'abord les chunks `full` depuis Anvil. Ceux
        // qui manquent (bordure, chunks partiels) sont générés par le
        // worldgen avec la même graine.
        if let Some(java) = self.java_world.clone() {
            let dimension = self.dimension;
            let key = self.dimension_key;
            let custom = self.custom_dimension;
            let loaded: Vec<(ChunkKey, Chunk)> = keys
                .par_iter()
                .filter_map(|&chunk_key| {
                    let chunk = if custom {
                        java.load_chunk_by_key(chunk_key.0, chunk_key.1, key)
                    } else {
                        java.load_chunk(chunk_key.0, chunk_key.1, dimension)
                    };
                    chunk.map(|chunk| (chunk_key, chunk))
                })
                .collect();
            if !loaded.is_empty() {
                let loaded_keys: ChunkSet = loaded.iter().map(|(key, _)| *key).collect();
                for (key, chunk) in loaded {
                    self.decorated.insert(key);
                    // Lumière Anvil présente = vérité ; absente = à calculer.
                    if !chunk.light_init() {
                        self.light_pending.insert(key);
                        self.light_dirty = true;
                    }
                    self.chunks.insert(key, Arc::new(Mutex::new(chunk)));
                    self.note_chunk_portals(key);
                    self.light_known_len += 1;
                    self.decorate_known_len += 1;
                    fresh.push(key);
                }
                keys.retain(|key| !loaded_keys.contains(key));
                if keys.is_empty() {
                    return fresh;
                }
            }
            // Dimension custom : les chunks absents restent vides. Aucun appel
            // au worldgen, aucune décoration, aucun village.
            if custom {
                for key in keys {
                    let mut chunk = Chunk::new(key.0, key.1);
                    chunk.mark_light_initialized();
                    self.decorated.insert(key);
                    self.chunks.insert(key, Arc::new(Mutex::new(chunk)));
                    self.note_chunk_portals(key);
                    self.light_known_len += 1;
                    self.decorate_known_len += 1;
                    fresh.push(key);
                }
                return fresh;
            }
        }

        let seed = self.generator.seed();
        let dimension = self.dimension;
        let superflat = self.superflat;
        let flat_layers = self.flat_layers.clone();
        let flat_slice = flat_layers.as_deref().map(|v| v.as_slice());
        let start = std::time::Instant::now();
        let generated: Vec<(
            ChunkKey,
            Chunk,
            Option<crate::world::gen::carver::CarvingMask>,
        )> = if let Some(budget) = time_budget {
            // Budget temps : les chunks (déjà triés du plus proche au plus
            // loin) sont générés par **lots adaptatifs**. Avant chaque lot
            // — donc avant de commencer un nouveau chunk — on rend la main
            // si le budget est dépassé. Le premier chunk est toujours
            // tenté : un budget minuscule (0 ms) fait progresser d'exactement
            // un chunk par appel. La taille des lots suivants est déduite du
            // coût mesuré du lot précédent (coût par chunk), ce qui conserve
            // la parallélisation rayon quand le budget le permet, sans
            // dépasser le budget de beaucoup.
            let mut generated = Vec::with_capacity(keys.len());
            let mut idx = 0usize;
            let mut per_chunk: Option<std::time::Duration> = None;
            while idx < keys.len() {
                if idx > 0 {
                    let elapsed = start.elapsed();
                    if elapsed >= budget {
                        break;
                    }
                    let remaining = budget - elapsed;
                    let fit = per_chunk
                        .filter(|cost| !cost.is_zero())
                        .map(|cost| (remaining.as_secs_f64() / cost.as_secs_f64()).floor() as usize)
                        .unwrap_or(1)
                        .max(1);
                    let end = (idx + fit).min(keys.len());
                    let t0 = std::time::Instant::now();
                    let batch = generate_chunk_batch(
                        &keys[idx..end],
                        seed,
                        dimension,
                        superflat,
                        flat_slice,
                    );
                    per_chunk = Some(t0.elapsed() / (end - idx) as u32);
                    generated.extend(batch);
                    idx = end;
                } else {
                    // Premier chunk : garanti (budget nul compris).
                    let t0 = std::time::Instant::now();
                    let (chunk, mask) =
                        generate_chunk(keys[0], seed, dimension, superflat, flat_slice);
                    per_chunk = Some(t0.elapsed());
                    generated.push((keys[0], chunk, mask));
                    idx = 1;
                }
            }
            generated
        } else {
            let generated =
                generate_chunk_batch(&keys, seed, dimension, superflat, flat_slice);
            if keys.len() >= PARALLEL_GEN_THRESHOLD {
                let ms = start.elapsed().as_millis();
                let count = generated.len();
                crate::vlog!(
                    "[WORLDGEN] {count} chunks en {ms} ms ({:.1} ms/chunk, rayon)",
                    ms as f64 / count as f64
                );
            }
            generated
        };
        for (key, chunk, mask) in generated {
            if let Some(mask) = mask {
                self.carving_masks.insert(key, mask);
            }
            self.chunks.insert(key, Arc::new(Mutex::new(chunk)));
            self.note_chunk_portals(key);
            if self.superflat {
                self.decorated.insert(key);
            }
            self.note_light_pending(key);
            self.note_chunk_loaded(key);
            if !self.superflat {
                self.register_village_chunk(key);
                self.register_pending_containers(key);
                self.collect_structure_spawns(key);
            }
            fresh.push(key);
        }
        self.decorate_pending_after_generation();
        // La lumière est calculée par `update_around_player` après les
        // déchargements (un seul `flush_light` par appel, au lieu d'un ici puis
        // d'un second immédiatement après : le second scan O(chunks) est évité).
        fresh
    }

    /// Décoration de fin de génération synchrone.
    ///
    /// Sans budget (`chunk_budget = None`, tests/appels historiques) : toute la
    /// file, comportement inchangé. En mode streaming (`chunk_budget = Some`),
    /// une seule décoration par appel, comme le chemin asynchrone : une
    /// décoration de plusieurs chunks (features + écritures 3×3) ne doit pas
    /// s'ajouter au budget de génération et figer la frame.
    fn decorate_pending_after_generation(&mut self) {
        if self.chunk_budget.is_some() {
            self.decorate_pending_limited(crate::world::streaming::ASYNC_DECORATE_PER_FRAME);
        } else {
            self.decorate_pending();
        }
    }

    /// Décore tous les chunks décorables (8 voisins chargés). Utilisé par les
    /// tests pour comparer série et parallèle ; l'ordre est l'ordre trié des
    /// clés, identique à celui de la génération par lots.
    pub fn decorate_all(&mut self) {
        self.decorate_pending();
    }

    /// Applique la décoration (`ChunkStatus.FEATURES`) aux chunks dont les 8
    /// voisins sont chargés, **en séquentiel** et dans l'ordre trié des clés.
    ///
    /// Chaque décoration verrouille les 9 chunks de la région 3×3 (un seul
    /// décorateur à la fois → aucun interblocage), exécute les features du
    /// chunk central (écritures possibles dans les voisins, comme le
    /// `WorldGenRegion` Vanilla) puis marque les chunks modifiés sales pour le
    /// re-maillage.
    /// Reconstruit `decorate_candidates` si des chunks ont été insérés hors
    /// des points de passage (tests, chargement direct).
    fn sync_decorate_candidates(&mut self) {
        if self.decorate_known_len != self.chunks.len() {
            self.decorate_full_scans += 1;
            self.decorate_candidates = self
                .chunks
                .keys()
                .copied()
                .filter(|k| !self.decorated.contains(k))
                .collect();
            self.decorate_known_len = self.chunks.len();
        }
    }

    /// Active/désactive la décoration hors frame (`AsyncDecorator`).
    pub fn set_async_decoration(&mut self, enabled: bool) {
        self.async_decoration = enabled;
    }

    pub fn async_decoration_enabled(&self) -> bool {
        self.async_decoration
    }

    /// Retire au plus `max` chunks décorables (8 voisins chargés, pas encore
    /// décorés/en vol) et les marque en vol. Utilisé par l'app pour alimenter
    /// l'`AsyncDecorator` sans bloquer la frame.
    pub fn take_decorate_ready(&mut self, max: usize) -> Vec<ChunkKey> {
        // Backpressure : quelques décoration en vol suffisent à saturer le
        // worker (~25–100 chunks/s). Sans plafond, on empilerait des milliers
        // de clés et on retarderait les chunks proches.
        const MAX_IN_FLIGHT: usize = 4;
        if max == 0
            || self.java_world.is_some()
            || self.superflat
            || self.decorate_in_flight.len() >= MAX_IN_FLIGHT
        {
            return Vec::new();
        }
        let max = max.min(MAX_IN_FLIGHT - self.decorate_in_flight.len());
        self.sync_decorate_candidates();
        let mut ready: Vec<ChunkKey> = self
            .decorate_candidates
            .iter()
            .copied()
            .filter(|k| !self.decorated.contains(k) && !self.decorate_in_flight.contains(k))
            .filter(|k| {
                (-1..=1)
                    .all(|dx| (-1..=1).all(|dz| self.chunks.contains_key(&(k.0 + dx, k.1 + dz))))
            })
            .collect();
        // Priorité au joueur : les chunks proches passent avant la couronne
        // lointaine. L'ancien tri lexicographique `(x, z)` faisait attendre les
        // nouveaux chunks des directions +X/+Z derrière tout l'arriéré des
        // coordonnées négatives (latence de plusieurs secondes en déplacement).
        // Le tri reste total et déterministe (distance², x, z).
        let center = self.last_center;
        let order = |k: &ChunkKey| match center {
            Some(c) => (crate::world::streaming::chunk_distance2(*k, c), k.0, k.1),
            None => (0i64, k.0, k.1),
        };
        if ready.len() > max {
            ready.select_nth_unstable_by_key(max - 1, order);
            ready.truncate(max);
        }
        ready.sort_unstable_by_key(order);
        for key in &ready {
            self.decorate_in_flight.insert(*key);
        }
        ready
    }

    /// Termine une décoration asynchrone. `completed == false` : la région a
    /// été déchargée entre-temps, le chunk reste candidat (ou sera régénéré).
    pub fn finish_decoration(
        &mut self,
        key: ChunkKey,
        written: &[ChunkKey],
        completed: bool,
    ) {
        self.decorate_in_flight.remove(&key);
        if !completed || !self.chunks.contains_key(&key) {
            return;
        }
        self.decorated.insert(key);
        self.decorate_candidates.remove(&key);
        self.carving_masks.remove(&key);
        // Le chunk décoré doit être maillé même si aucune feature n'a écrit
        // dedans (plaine, océan) : le balayage ne le demande qu'une fois
        // `decorated` posé, mais la file sale est prioritaire et évite de
        // dépendre du budget du balayage.
        self.mark_chunk_sections_dirty(key);
        crate::world::block_entity::end_gateway::adopt_pending_gateways_around(self, key);
        self.spawn_initial_mobs_for_chunk(key);
        for &k in written {
            if !self.chunks.contains_key(&k) {
                continue;
            }
            self.note_light_dirty_key(k);
            self.touch_chunk_dirty(k);
            self.mark_chunk_sections_dirty(k);
            crate::world::block_entity::end_gateway::adopt_pending_gateways_around(self, k);
        }
    }

    fn decorate_pending(&mut self) {
        self.decorate_pending_limited(usize::MAX);
    }

    /// Variante bornée de [`World::decorate_pending`] : décore au plus
    /// `max_chunks` chunks (par groupes modulo 3 disjoints, donc sans changer
    /// l'ordre ni la sûreté). Utilisée par le streaming asynchrone pour étaler
    /// décoration et lumière sur plusieurs frames ; `usize::MAX` = tout.
    fn decorate_pending_limited(&mut self, max_chunks: usize) {
        if max_chunks == 0 {
            return;
        }
        // Monde Java en lecture seule ou monde superflat natif : ne jamais
        // exécuter de features. Elles écrivent dans la région 3×3
        // (`WorldGenRegion`) et modifieraient les chunks importés / poseraient
        // des arbres et champignons flottants sur le plat.
        if self.java_world.is_some() || self.superflat {
            for key in self.chunks.keys().copied().collect::<Vec<_>>() {
                self.decorated.insert(key);
            }
            self.decorate_candidates.clear();
            self.decorate_known_len = self.chunks.len();
            return;
        }
        let seed = self.generator.seed();
        let dimension = self.dimension;
        self.sync_decorate_candidates();
        let mut pending: Vec<ChunkKey> = self
            .decorate_candidates
            .iter()
            .copied()
            .filter(|k| !self.decorated.contains(k))
            .filter(|k| {
                (-1..=1)
                    .all(|dx| (-1..=1).all(|dz| self.chunks.contains_key(&(k.0 + dx, k.1 + dz))))
            })
            .collect();
        if pending.is_empty() {
            return;
        }
        pending.sort_unstable();
        let Some(generator) = crate::world::gen::world_gen_rc_dim(seed, dimension) else {
            return;
        };
        let start = std::time::Instant::now();
        let min_y = generator.settings.min_y;
        let mut decorated = 0usize;
        // Écritures de la passe, dédupliquées : lumière et drapeau « sale » sont
        // posés **une seule fois par chunk** après tous les groupes, au lieu
        // d'un verrouillage par job (les régions 3×3 se recouvrent largement).
        let mut written_all: ChunkSet = ChunkSet::default();
        // Groupes modulo 3 : deux chunks d'un même groupe sont à ≥ 3 chunks de
        // distance, donc leurs régions 3×3 sont **disjointes** → décoration
        // parallèle sûre (aucun chunk écrit par deux décorateurs à la fois) et
        // déterministe (l'ordre des groupes est fixe, et dans un groupe les
        // écritures ne se recouvrent pas).
        'groups: for gz in 0..3i32 {
            for gx in 0..3i32 {
                let remaining = max_chunks.saturating_sub(decorated);
                if remaining == 0 {
                    break 'groups;
                }
                let batch: Vec<ChunkKey> = pending
                    .iter()
                    .copied()
                    .filter(|k| k.0.rem_euclid(3) == gx && k.1.rem_euclid(3) == gz)
                    .take(remaining)
                    .collect();
                if batch.is_empty() {
                    continue;
                }
                // Pré-collecte (mono-thread) : Arcs, clés des 9 chunks, masque.
                struct DecorJob {
                    key: ChunkKey,
                    arcs: Vec<Arc<Mutex<Chunk>>>,
                    keys: [(i32, i32); 9],
                    mask: crate::world::gen::carver::CarvingMask,
                }
                let jobs: Vec<DecorJob> = batch
                    .iter()
                    .filter_map(|key| {
                        let mut arcs: Vec<Arc<Mutex<Chunk>>> = Vec::with_capacity(9);
                        let mut keys = [(0, 0); 9];
                        for dz in -1..=1 {
                            for dx in -1..=1 {
                                let k = (key.0 + dx, key.1 + dz);
                                let arc = self.chunks.get(&k)?;
                                keys[((dx + 1) + (dz + 1) * 3) as usize] = k;
                                arcs.push(arc.clone());
                            }
                        }
                        let mask = self.carving_masks.get(key).cloned().unwrap_or_else(|| {
                            crate::world::gen::carver::CarvingMask::new(min_y, 384)
                        });
                        Some(DecorJob {
                            key: *key,
                            arcs,
                            keys,
                            mask,
                        })
                    })
                    .collect();
                if jobs.is_empty() {
                    continue;
                }
                let parallel = jobs.len() >= PARALLEL_GEN_THRESHOLD;
                let run = |job: DecorJob| -> (ChunkKey, Vec<ChunkKey>) {
                    let Some(generator) = crate::world::gen::world_gen_rc_dim(seed, dimension)
                    else {
                        return (job.key, Vec::new());
                    };
                    // Les 9 verrous sont pris d'un coup ; les régions d'un même
                    // groupe sont disjointes, et les workers de maillage ne
                    // tiennent qu'un verrou à la fois (aucun interblocage).
                    let guards: Vec<MutexGuard<Chunk>> =
                        job.arcs.iter().map(|arc| arc.lock().unwrap()).collect();
                    let mut region = crate::world::gen::feature::WorldGenRegion::new(
                        guards, job.keys, job.key, &generator, &job.mask,
                    );
                    let _ = crate::world::gen::decorate_worldgen_chunk_dim(
                        &mut region,
                        seed,
                        dimension,
                        job.key,
                    );
                    (job.key, region.written_chunks())
                };
                let results: Vec<(ChunkKey, Vec<ChunkKey>)> = if parallel {
                    jobs.into_par_iter().map(run).collect()
                } else {
                    jobs.into_iter().map(run).collect()
                };
                for (key, written) in results {
                    self.decorated.insert(key);
                    self.decorate_candidates.remove(&key);
                    self.carving_masks.remove(&key);
                    decorated += 1;
                    // Marking différé (lumière + remesh) : accumulé ici, appliqué
                    // une seule fois après tous les groupes. Le chunk décoré
                    // lui-même est inclus : son terrain doit être maillé même
                    // si aucune feature n'a écrit dedans.
                    written_all.insert(key);
                    written_all.extend(written);
                    // `EndGatewayFeature.place` a pu enregistrer la config
                    // `exit`/`exact` d'une passerelle : créer son état monde.
                    crate::world::block_entity::end_gateway::adopt_pending_gateways_around(
                        self, key,
                    );
                    // `ChunkStatus.SPAWN` : créatures initiales du chunk.
                    self.spawn_initial_mobs_for_chunk(key);
                }
            }
        }
        // Fin de région : un seul passage de marquage par chunk touché. Les
        // features ont pu relire les blocs/heightmaps pendant la passe ; rien
        // ici ne modifie un bloc, seulement les drapeaux lumière/maillage.
        let light_start = profile::begin();
        for &k in &written_all {
            self.note_light_dirty_key(k);
        }
        profile::record(profile::Scope::LightMark, light_start);
        let dirty_start = profile::begin();
        for &k in &written_all {
            self.touch_chunk_dirty(k);
            // La décoration peut arriver **après** le maillage initial d'un
            // chunk streamé (arbres, minerais…). Sans re-demande explicite, le
            // mesh restait sans végétation : les arbres n'apparaissaient que
            // dans les chunks maillés après leur décoration.
            self.mark_chunk_sections_dirty(k);
        }
        profile::record(profile::Scope::DirtyMark, dirty_start);
        if decorated > 0 {
            let ms = start.elapsed().as_millis();
            crate::vlog!(
                "[WORLDGEN] décoration {decorated} chunks en {ms} ms ({:.2} ms/chunk)",
                ms as f64 / decorated as f64
            );
            if profile::enabled() {
                let s = profile::take();
                let n = decorated as f64;
                eprintln!(
                    "[DECO-PROFILE] {decorated} chunks {:.2} ms/chunk | biomes {:.2} features {:.2} | set_block {} blocs {:.2} ms | heightmap {:.2} | light {:.2} dirty {:.2}",
                    start.elapsed().as_secs_f64() * 1000.0 / n,
                    s.ms(profile::Scope::Biomes) / n,
                    s.ms(profile::Scope::Features) / n,
                    s.blocks,
                    s.ms(profile::Scope::SetBlock) / n,
                    s.ms(profile::Scope::Heightmap) / n,
                    s.ms(profile::Scope::LightMark) / n,
                    s.ms(profile::Scope::DirtyMark) / n,
                );
            }
        }
    }

    /// Obtient un chunk existant
    /// Compteur global des éditions de blocs du monde (`edit_revision`) :
    /// incrémenté à chaque [`World::set_state_world_no_update`] effective.
    /// Permet aux consommateurs (météo, LOD, caches) de détecter une édition
    /// sans parcourir les chunks.
    pub fn edit_revision_value(&self) -> u64 {
        self.edit_revision.load(Ordering::SeqCst)
    }

    /// Vrai si au moins une édition de bloc depuis `since_revision` (non
    /// comprise) coupe le rectangle inclusif `min_x..=max_x × min_z..=max_z`.
    ///
    /// Si le journal borné (`EDIT_LOG_CAPACITY`) ne remonte plus jusqu'à
    /// `since_revision`, des éditions ont pu être évincées : renvoie `true`
    /// par prudence (reconstruction conservatrice).
    pub fn edits_in_rect_since(
        &self,
        since_revision: u64,
        min_x: i32,
        max_x: i32,
        min_z: i32,
        max_z: i32,
    ) -> bool {
        let current = self.edit_revision.load(Ordering::SeqCst);
        if current <= since_revision {
            return false;
        }
        match self.edit_log.front() {
            Some(&(oldest, _, _)) if oldest > since_revision + 1 => return true,
            None => return true,
            _ => {}
        }
        self.edit_log.iter().any(|&(rev, x, z)| {
            rev > since_revision && x >= min_x && x <= max_x && z >= min_z && z <= max_z
        })
    }

    pub fn get_chunk(&self, chunk_x: i32, chunk_z: i32) -> Option<Arc<Mutex<Chunk>>> {
        self.chunks.get(&(chunk_x, chunk_z)).cloned()
    }

    /// Surcharge de biome (`/fillbiome`) d'une cellule quart globale en
    /// coordonnées **moteur** (`qx`/`qz` monde / 4, `qy` = y local / 4).
    pub fn biome_override_at_quart(
        &self,
        qx: i32,
        qy: i32,
        qz: i32,
    ) -> Option<crate::world::gen::biome::BiomeId> {
        if !(0..(CHUNK_SIZE_Y / 4) as i32).contains(&qy) {
            return None;
        }
        // Cas courant (aucun chunk vivant avec `/fillbiome`) : aucun verrou.
        // Le compteur global est exact (incrément/décrément dans
        // `Chunk::set_biome_override_local` et `Drop`) ; s'il est non nul, le
        // verrou et la lecture par chunk ci-dessous restent la référence.
        if !crate::world::chunk::any_biome_overrides_present() {
            return None;
        }
        let key = (qx.div_euclid(4), qz.div_euclid(4));
        let arc = self.chunks.get(&key)?;
        let chunk = arc.lock().ok()?;
        chunk.biome_override_quart_global(qx, qy, qz)
    }

    /// Biome **du générateur** (sans surcharge `/fillbiome`) à une cellule
    /// quart globale en coordonnées moteur (`vanilla_qy = qy + min_y / 4`).
    pub fn worldgen_biome_id_at_quart(
        &self,
        qx: i32,
        qy_engine: i32,
        qz: i32,
    ) -> Option<crate::world::gen::biome::BiomeId> {
        let seed = self.generator.seed();
        let dimension = self.dimension;
        let vanilla_qy = self.dimension.to_vanilla_y(qy_engine * 4) >> 2;
        crate::world::gen::with_world_gen_dim(seed, dimension, |g| {
            g.biome_at_quart_cached(qx, vanilla_qy, qz)
        })
    }

    /// Biome effectif (surcharge `/fillbiome` puis générateur) à une cellule
    /// quart globale en coordonnées moteur.
    pub fn biome_id_at_quart(
        &self,
        qx: i32,
        qy_engine: i32,
        qz: i32,
    ) -> Option<crate::world::gen::biome::BiomeId> {
        if let Some(id) = self.biome_override_at_quart(qx, qy_engine, qz) {
            return Some(id);
        }
        self.worldgen_biome_id_at_quart(qx, qy_engine, qz)
    }

    /// Biome effectif à un point bloc en coordonnées **moteur** (`y` local
    /// `0..384`), sur la grille quart (`Level.getBiome`).
    pub fn biome_id_at(
        &self,
        x: i32,
        y_engine: i32,
        z: i32,
    ) -> Option<crate::world::gen::biome::BiomeId> {
        self.biome_id_at_quart(x.div_euclid(4), y_engine.div_euclid(4), z.div_euclid(4))
    }

    /// Définit un bloc en coordonnées monde (niveau **bloc** : écrit l'état par
    /// défaut du bloc, cf. [`World::set_state_world`]).
    pub fn set_block_world(&mut self, x: i32, y: i32, z: i32, block_id: u16) {
        self.set_state_world(x, y, z, crate::world::block::default_state(block_id));
    }

    /// Définit un **état** de bloc en coordonnées monde.
    ///
    /// Une édition en bordure de chunk invalide aussi le maillage des voisins
    /// (faces et AO dépendent de la colonne/ligne frontalière), et même la
    /// diagonale quand le bloc touché est sur un coin de chunk (l'AO de la
    /// diagonale lit ce bloc de coin à travers le plan de la face). Chaque
    /// voisin est marqué sale sous un verrou bref, **un chunk à la fois**.
    ///
    /// L'édition notifie ensuite son voisinage via la file de neighbor updates
    /// ([`World::queue_neighbor_update`], équivalent Vanilla
    /// `setBlock(..., 3)`) : conversions lave/eau et planification des ticks de
    /// fluides voisins. Hors [`World::tick`], la file est drainée
    /// immédiatement (notification synchrone) ; pendant `World::tick`, elle est
    /// traitée par la phase neighbor updates (éditions groupées/dédupliquées).
    pub fn set_state_world(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if self.set_state_world_no_update(x, y, z, state) {
            self.queue_neighbor_update((x, y, z));
            // `Level.setBlock(..., 3)` : les voisins redstone sont notifiés.
            // Limité au tick (pas la génération) et non réentrant (les mises à
            // jour de composants redstone se propagent par la file planifiée).
            if self.tick_redstone_notify && !self.in_redstone_notify {
                self.in_redstone_notify = true;
                let _ = self.redstone_neighbor_changed((x, y, z));
                self.in_redstone_notify = false;
            }
        }
    }

    /// Écriture d'état **sans notification de voisinage** (Vanilla
    /// `setBlock(..., 2)`) : utilisée par la simulation des fluides pour ses
    /// propres mises à jour, qui notifient explicitement leur voisinage.
    ///
    /// C'est **le** point de passage des éditions : la lumière est mise à jour
    /// de façon incrémentale ici (ajout/retrait de source, colonne de ciel,
    /// diffusion BFS) — sauf si le chunk n'est pas encore éclairé (`light_init`
    /// faux ou recalcul déjà en attente), auquel cas le recalcul complet à
    /// venir (`World::flush_light`) prend tout en charge.
    ///
    /// Renvoie `true` si l'écriture a eu lieu (chunk chargé **et ordonnée dans
    /// les bornes** — une écriture hors monde ne salit ni révision ni voisins).
    pub fn set_state_world_no_update(&mut self, x: i32, y: i32, z: i32, state: u16) -> bool {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return false;
        }
        // Taille 16 = puissance de deux : mêmes résultats que
        // `div_euclid`/`rem_euclid` pour x/z négatifs, sans division.
        let chunk_x = x >> 4;
        let chunk_z = z >> 4;
        let lx = (x & 15) as usize;
        let lz = (z & 15) as usize;
        let ly = y as usize;

        let mut old_state = 0u16;
        let mut light_ready = false;
        let edited = match self.chunks.get(&(chunk_x, chunk_z)) {
            Some(chunk_arc) => match chunk_arc.lock() {
                Ok(mut chunk) => {
                    old_state = chunk.state_in_bounds(lx, ly, lz);
                    // Mise à jour incrémentale possible seulement si la lumière
                    // du chunk est déjà exacte (initialisée et non périmée).
                    light_ready = chunk.light_init() && !chunk.light_stale();
                    chunk.set_state(lx, ly, lz, state)
                }
                Err(_) => false,
            },
            None => false,
        };
        if !edited {
            return false;
        }

        // `TheEndGatewayBlock.newBlockEntity` / retrait du bloc : un état neuf
        // (âge 0, sans sortie) est créé quand le bloc `end_gateway` est posé,
        // et oublié quand il est remplacé (comme le block entity Vanilla).
        if old_state != state {
            let old_block = crate::world::block::block_of_state(old_state);
            let new_block = crate::world::block::block_of_state(state);
            let special = special_block_ids();
            if special.is_command_block(old_block) || special.is_command_block(new_block) {
                self.command_blocks_dirty = true;
            }
            if old_block != new_block {
                // Un chaudron posé (manuellement, par structure ou /setblock)
                // entre dans l'index de précipitation ; son retrait est
                // constaté par `precipitation_tick` quand la liste du chunk
                // devient vide.
                if crate::world::block::cauldron::is_cauldron(new_block) {
                    self.cauldron_chunks.insert((chunk_x, chunk_z));
                }
                // `FrostedIceBlock.neighborChanged` reçoit l'ancien bloc
                // (`Level.blockUpdated(pos, oldState.getBlock())`) : un départ
                // de `frosted_ice` notifie les voisines givrées.
                if old_block == special.frosted_ice {
                    self.neighbor_removed_frosted.insert((x, y, z));
                }
                let gateway = special.end_gateway;
                if new_block == gateway {
                    self.end_gateways.entry((x, y, z)).or_default();
                } else if old_block == gateway {
                    self.end_gateways.remove(&(x, y, z));
                }
                // Index des chunks à portail/passerelle de l'End (rendu).
                let portal = special.end_portal;
                let old_portal = old_block == portal || old_block == gateway;
                let new_portal = new_block == portal || new_block == gateway;
                if old_portal || new_portal {
                    let key = (chunk_x, chunk_z);
                    let still = self
                        .chunks
                        .get(&key)
                        .and_then(|arc| {
                            arc.lock()
                                .ok()
                                .map(|chunk| chunk_has_end_portal_exact(&chunk, portal, gateway))
                        })
                        .unwrap_or(true);
                    if still {
                        self.portal_chunks.insert(key);
                    } else {
                        self.portal_chunks.remove(&key);
                    }
                }
                // `LightningRodBlock` : POI `LIGHTNING_ROD` créé/retiré comme
                // `PoiTypes` (`ServerLevel.onBlockStateChange`) pour que
                // `findLightningRod` (`entity::lightning`) voie les paratonnerres
                // posés/cassés par le joueur ou les structures.
                let old_rod = old_block == special.lightning_rod;
                let new_rod = new_block == special.lightning_rod;
                if new_rod && !old_rod {
                    let pos = crate::world::gen::feature::Pos::new(x, y, z);
                    if !self.pois.contains(pos) {
                        let _ = self.pois.add_default(pos, PoiType::LightningRod);
                    }
                } else if old_rod && !new_rod {
                    let pos = crate::world::gen::feature::Pos::new(x, y, z);
                    if self
                        .pois
                        .get(pos)
                        .is_some_and(|r| r.kind == PoiType::LightningRod)
                    {
                        self.pois.remove(pos);
                    }
                }
                // `LodestoneBlock` : POI `LODESTONE` créé/retiré
                // (`PoiTypes`, `CompassItem.inventoryTick` consulte
                // `PoiManager.existsAtPosition`).
                let old_lodestone = old_block == special.lodestone;
                let new_lodestone = new_block == special.lodestone;
                if new_lodestone && !old_lodestone {
                    let pos = crate::world::gen::feature::Pos::new(x, y, z);
                    if !self.pois.contains(pos) {
                        let _ = self.pois.add_default(pos, PoiType::Lodestone);
                    }
                } else if old_lodestone && !new_lodestone {
                    let pos = crate::world::gen::feature::Pos::new(x, y, z);
                    if self
                        .pois
                        .get(pos)
                        .is_some_and(|r| r.kind == PoiType::Lodestone)
                    {
                        self.pois.remove(pos);
                    }
                }
            }
        }

        // Lumière : mise à jour incrémentale (aucun recalcul complet).
        let light_diff = crate::world::chunk::light::light_props_differ(old_state, state);
        if light_ready && light_diff {
            self.update_light_on_edit(x, y, z, old_state, state);
            // La lumière est de nouveau exacte : `Chunk::set_state` avait posé
            // `light_stale`, l'incrémental l'a résorbé.
            if let Some(arc) = self.chunks.get(&(chunk_x, chunk_z)) {
                if let Ok(mut chunk) = arc.lock() {
                    chunk.clear_light_stale();
                }
            }
        } else if light_diff {
            // Chunk pas encore éclairé : le recalcul complet à venir
            // (`flush_light`) prendra l'édition en compte. On connaît la clé
            // éditée, inutile de rescanner tout le monde.
            self.note_light_dirty_key((chunk_x, chunk_z));
        }

        // Toute édition invalide les snapshots de bordures en vol : les workers
        // de l'AsyncMesher comparent cette révision et rejettent un mesh périmé.
        let revision = self.edit_revision.fetch_add(1, Ordering::SeqCst) + 1;
        if self.edit_log.len() >= EDIT_LOG_CAPACITY {
            self.edit_log.pop_front();
        }
        self.edit_log.push_back((revision, x, z));

        // Voisins dont le maillage dépend de cette édition (pile fixe : aucune
        // allocation sur le chemin chaud d'une édition intérieure).
        let mut affected: [ChunkKey; 5] = [(0, 0); 5];
        let mut affected_len = 0usize;
        let mut push_affected = |key: ChunkKey| {
            affected[affected_len] = key;
            affected_len += 1;
        };
        if lx == 0 {
            push_affected((chunk_x - 1, chunk_z));
        }
        if lx == CHUNK_SIZE_X - 1 {
            push_affected((chunk_x + 1, chunk_z));
        }
        if lz == 0 {
            push_affected((chunk_x, chunk_z - 1));
        }
        if lz == CHUNK_SIZE_Z - 1 {
            push_affected((chunk_x, chunk_z + 1));
        }
        let on_x_edge = lx == 0 || lx == CHUNK_SIZE_X - 1;
        let on_z_edge = lz == 0 || lz == CHUNK_SIZE_Z - 1;
        if on_x_edge && on_z_edge {
            let dx = if lx == 0 { -1 } else { 1 };
            let dz = if lz == 0 { -1 } else { 1 };
            push_affected((chunk_x + dx, chunk_z + dz));
        }
        for &key in &affected[..affected_len] {
            self.touch_chunk_dirty(key);
        }
        self.mark_block_sections_dirty(x, y, z);
        true
    }

    /// Marque un chunk chargé comme sale (verrou bref, un seul chunk à la fois :
    /// jamais deux verrous tenus simultanément, cf. [`World::neighbor_borders`]).
    pub(crate) fn touch_chunk_dirty(&mut self, key: ChunkKey) {
        if let Some(chunk_arc) = self.chunks.get(&key) {
            if let Ok(mut chunk) = chunk_arc.lock() {
                chunk.dirty = true;
            }
        }
    }

    /// Marque pour re-maillage toutes les sections **non vides** d'un chunk
    /// dont le contenu vient de changer (décoration de features). On ne peut
    /// pas se limiter aux sections déjà dans `meshed_sections` : un job de
    /// l'`AsyncMesher` peut être en vol au moment de la décoration et produire
    /// un mesh calculé avant les features ; il doit être remplacé lui aussi.
    pub fn mark_chunk_sections_dirty(&mut self, key: ChunkKey) {
        let Some(arc) = self.chunks.get(&key).cloned() else {
            return;
        };
        if let Ok(chunk) = arc.lock() {
            for sy in 0..SECTION_COUNT {
                if !chunk.section_is_empty(sy) {
                    self.dirty_sections.insert(SectionKey::at(key.0, key.1, sy));
                }
            }
        };
    }

    /// Après l'insertion d'un chunk, salit les sections de ses 4 voisins dont
    /// le mesh dépend de la tranche de bordure partagée : une section `sy` du
    /// voisin n'est re-maillée que si la tranche de bordure du **nouveau**
    /// chunk à `sy` contient au moins un bloc non-air (sinon le mesher avait
    /// déjà vu de l'air des deux côtés, rien ne change). Vanilla fait de même
    /// via `setSectionDirtyWithNeighbors` mais pour toutes les sections ;
    /// restreindre évite ~80 sections re-maillées par chunk streamé.
    ///
    /// La lumière des bordures est traitée séparément : `compute_light_pass`
    /// salit les sections déjà maillées qu'elle modifie.
    fn mark_fresh_chunk_border_neighbors(&mut self, key: ChunkKey) {
        let Some(arc) = self.chunks.get(&key).cloned() else {
            return;
        };
        // Masque de sections par côté : bit `sy` posé si la bordure -X/+X/-Z/+Z
        // de cette section contient un bloc non-air.
        let mut sides = [0u32; 4];
        if let Ok(chunk) = arc.lock() {
            for sy in 0..SECTION_COUNT {
                let y0 = sy * SECTION_SIZE;
                let y1 = (y0 + SECTION_SIZE).min(CHUNK_SIZE_Y);
                let mut neg_x = false;
                let mut pos_x = false;
                let mut neg_z = false;
                let mut pos_z = false;
                'scan: for y in y0..y1 {
                    for a in 0..CHUNK_SIZE_X {
                        if !neg_x && chunk.get_block(0, y, a) != 0 {
                            neg_x = true;
                        }
                        if !pos_x && chunk.get_block(CHUNK_SIZE_X - 1, y, a) != 0 {
                            pos_x = true;
                        }
                        if !neg_z && chunk.get_block(a, y, 0) != 0 {
                            neg_z = true;
                        }
                        if !pos_z && chunk.get_block(a, y, CHUNK_SIZE_Z - 1) != 0 {
                            pos_z = true;
                        }
                        if neg_x && pos_x && neg_z && pos_z {
                            break 'scan;
                        }
                    }
                }
                sides[0] |= (neg_x as u32) << sy;
                sides[1] |= (pos_x as u32) << sy;
                sides[2] |= (neg_z as u32) << sy;
                sides[3] |= (pos_z as u32) << sy;
            }
        }
        let neighbors = [
            ((key.0 - 1, key.1), sides[0]),
            ((key.0 + 1, key.1), sides[1]),
            ((key.0, key.1 - 1), sides[2]),
            ((key.0, key.1 + 1), sides[3]),
        ];
        for (nk, mask) in neighbors {
            if mask == 0 {
                continue;
            }
            for sy in 0..SECTION_COUNT {
                if mask & (1u32 << sy) == 0 {
                    continue;
                }
                let sk = SectionKey::at(nk.0, nk.1, sy);
                // Uniquement les sections déjà maillées : les autres seront
                // maillées avec le voisin déjà présent.
                if self.meshed_sections.contains(&sk) {
                    self.prepare_section_remesh(sk);
                }
            }
        }
    }

    /// Copie les bordures des 4 voisins horizontaux de `key`.
    ///
    /// **Lumière d'abord** : `flush_light` traite les chunks en attente, de
    /// sorte qu'un maillage (ou une copie de bordures) ne voie jamais une
    /// lumière périmée ; c'est ce qui garantit l'éclairage correct dès le
    /// maillage initial (`app::session`) et pour chaque job de l'`AsyncMesher`.
    ///
    /// **Anti-deadlock** : ne verrouille JAMAIS deux chunks à la fois. Chaque
    /// voisin est verrouillé séparément, sa colonne/ligne est copiée (16×384
    /// `u16` = 12 Kio + 6 Kio de lumière), puis le verrou est relâché. C'est ce
    /// qui garantit l'absence d'interblocage quand plusieurs threads rayon
    /// maillent des chunks adjacents (chacun ne tient au plus qu'un verrou de
    /// chunk). `None` = voisin non chargé (= air).
    pub fn neighbor_borders(&mut self, key: ChunkKey) -> NeighborBorders {
        // Hors streaming (tests, chargement), la lumière est synchronisée
        // avant la copie : le mesh initial ne voit jamais une lumière périmée.
        //
        // En streaming (`chunk_budget = Some`), on ne flushe **pas** ici : ce
        // chemin est exécuté par le coordinateur de l'`AsyncMesher`, qui tient
        // le verrou du monde ; un flush local (jusqu'à
        // `ENGINE_LIGHT_FLUSH_MAX_MS` par colonne) bloquait le thread principal
        // plusieurs millisecondes par vague. La lumière est budgétée sur le
        // thread principal (`flush_light_tracked`), et toute modification de
        // bordure salit les sections déjà maillées (`compute_light_pass` →
        // `prepare_changed_sections`) : le mesh se corrige à la frame suivante
        // au lieu de bloquer la frame courante.
        self.maybe_flush_light_near(key);
        self.neighbor_borders_raw(key)
    }

    /// Synchronise la lumière locale du voisinage avant une copie de bordures,
    /// uniquement hors streaming (cf. [`Self::neighbor_borders`]).
    fn maybe_flush_light_near(&mut self, key: ChunkKey) {
        if self.light_dirty && self.chunk_budget.is_none() {
            self.flush_light_near(key);
        }
    }

    /// Comme [`Self::neighbor_borders`], mais ne copie que la fenêtre verticale
    /// `[y0, y1)` (mêmes règles de flush de lumière). L'`AsyncMesher` s'en sert
    /// pour ne copier que les bandes de runs réellement demandées par un lot
    /// d'éditions au lieu de la colonne entière (4 × 16 × 384 cellules).
    pub(crate) fn neighbor_borders_window(
        &mut self,
        key: ChunkKey,
        y0: usize,
        y1: usize,
    ) -> NeighborBorders {
        let mut out = NeighborBorders::full_window(y0, y1.saturating_sub(y0));
        self.neighbor_borders_window_into(key, y0, y1, &mut out);
        out
    }

    /// Variante de [`Self::neighbor_borders_window`] qui écrit dans `out` en
    /// réutilisant les tableaux `Box<[_]>` déjà alloués (même fenêtre → aucune
    /// allocation ; fenêtre différente → seuls les tableaux de taille changée
    /// sont réalloués). Utilisée par le coordinateur de l'`AsyncMesher` (pool
    /// de bordures recyclées entre lots) et par le pool de `FocusGrid` du
    /// moteur de lumière.
    pub(crate) fn neighbor_borders_window_into(
        &mut self,
        key: ChunkKey,
        y0: usize,
        y1: usize,
        out: &mut NeighborBorders,
    ) {
        self.maybe_flush_light_near(key);
        self.neighbor_borders_range_into(key, y0, y1, out);
    }

    /// Fenêtre verticale `(y0, y1)` minimale couvrant toutes les bordures lues
    /// par le maillage des sections `sections` : chaque section lit la fenêtre
    /// de runs [`crate::world::mesher::RUN_SECTIONS`] qui la contient, plus une
    /// couche au-dessus et au-dessous (grille `scan_start - 1`/`scan_end`).
    /// Sans section, renvoie la fenêtre complète.
    pub(crate) fn mesh_border_window(
        sections: impl IntoIterator<Item = u8>,
    ) -> (usize, usize) {
        let run = crate::world::mesher::RUN_SECTIONS;
        let mut y0 = CHUNK_SIZE_Y;
        let mut y1 = 0usize;
        for sy in sections {
            let first = (sy as usize / run) * run * SECTION_SIZE;
            let end = ((sy as usize / run + 1) * run * SECTION_SIZE).min(CHUNK_SIZE_Y);
            y0 = y0.min(first.saturating_sub(1));
            y1 = y1.max((end + 1).min(CHUNK_SIZE_Y));
        }
        if y0 > y1 {
            (0, CHUNK_SIZE_Y)
        } else {
            (y0, y1.max(y0))
        }
    }

    /// Sections de biomes Anvil des 3×3 chunks autour de `key` (partagées par
    /// `Arc` avec chaque chunk). Sert au mélange `biomeBlendRadius` du mesher
    /// sur les chunks importés de Java : un seul verrou de chunk à la fois,
    /// `None` pour un chunk natif ou non chargé.
    pub fn java_biome_neighborhood(
        &self,
        key: ChunkKey,
    ) -> crate::world::mesher::JavaBiomeNeighborhood {
        let mut slots: [Option<
            Arc<Vec<crate::world::java_biomes::JavaBiomeSection>>,
        >; 9] = std::array::from_fn(|_| None);
        for dz in -1..=1i32 {
            for dx in -1..=1i32 {
                let Some(arc) = self.chunks.get(&(key.0 + dx, key.1 + dz)) else {
                    continue;
                };
                let Ok(chunk) = arc.lock() else { continue };
                slots[((dz + 1) * 3 + (dx + 1)) as usize] = chunk.java_biome_sections();
            }
        }
        crate::world::mesher::JavaBiomeNeighborhood::new(key.0, key.1, slots)
    }

    /// Copie des bordures **sans** passage du moteur de lumière (le moteur
    /// lui-même l'utilise : un `flush_light` récursif serait infini).
    pub(crate) fn neighbor_borders_raw(&self, key: ChunkKey) -> NeighborBorders {
        let mut out = NeighborBorders::full_window(0, CHUNK_SIZE_Y);
        self.neighbor_borders_raw_into(key, &mut out);
        out
    }

    /// Variante de [`Self::neighbor_borders_raw`] sans allocation quand `out`
    /// possède déjà des tableaux de la bonne taille (pool du moteur de lumière).
    pub(crate) fn neighbor_borders_raw_into(&self, key: ChunkKey, out: &mut NeighborBorders) {
        self.neighbor_borders_range_into(key, 0, CHUNK_SIZE_Y, out);
    }

    /// Bordures limitées à la fenêtre verticale `[y0, y1)` (lignes hors
    /// fenêtre laissées à zéro). Le maillage d'une section ne lit que la
    /// fenêtre de runs [`crate::world::mesher::RUN_SECTIONS`] sections ±1 :
    /// le remaillage d'une section après édition copie ~66 lignes au lieu de
    /// 384, sans changer les valeurs lues par le mesher.
    pub(crate) fn neighbor_borders_band(&self, key: ChunkKey, sy: u8) -> NeighborBorders {
        let first = (sy as usize / crate::world::mesher::RUN_SECTIONS)
            * crate::world::mesher::RUN_SECTIONS
            * SECTION_SIZE;
        let end = ((sy as usize / crate::world::mesher::RUN_SECTIONS + 1)
            * crate::world::mesher::RUN_SECTIONS
            * SECTION_SIZE)
            .min(CHUNK_SIZE_Y);
        let y0 = first.saturating_sub(1);
        let y1 = (end + 1).min(CHUNK_SIZE_Y);
        self.neighbor_borders_range(key, y0, y1)
    }

    /// Copie des bordures des 4 voisins sur `y ∈ [y0, y1)` : chaque voisin est
    /// verrouillé **une seule fois** (blocs + lumière), jamais deux à la fois.
    fn neighbor_borders_range(
        &self,
        key: ChunkKey,
        y0: usize,
        y1: usize,
    ) -> NeighborBorders {
        let mut out = NeighborBorders::full_window(y0, y1.saturating_sub(y0));
        self.neighbor_borders_range_into(key, y0, y1, &mut out);
        out
    }

    /// Cœur de [`Self::neighbor_borders_range`] qui réutilise les tableaux de
    /// `out` (aucune allocation quand les tailles correspondent).
    fn neighbor_borders_range_into(
        &self,
        key: ChunkKey,
        y0: usize,
        y1: usize,
        out: &mut NeighborBorders,
    ) {
        let (cx, cz) = key;
        let NeighborBorders {
            neg_x,
            pos_x,
            neg_z,
            pos_z,
            neg_x_light,
            pos_x_light,
            neg_z_light,
            pos_z_light,
            neg_x_state,
            pos_x_state,
            neg_z_state,
            pos_z_state,
            y0: out_y0,
            rows: out_rows,
        } = out;
        self.border_column_both_into(
            cx - 1,
            cz,
            CHUNK_SIZE_X - 1,
            y0,
            y1,
            neg_x,
            neg_x_state,
            neg_x_light,
        );
        self.border_column_both_into(
            cx + 1,
            cz,
            0,
            y0,
            y1,
            pos_x,
            pos_x_state,
            pos_x_light,
        );
        self.border_row_both_into(
            cx,
            cz - 1,
            CHUNK_SIZE_Z - 1,
            y0,
            y1,
            neg_z,
            neg_z_state,
            neg_z_light,
        );
        self.border_row_both_into(cx, cz + 1, 0, y0, y1, pos_z, pos_z_state, pos_z_light);
        *out_y0 = y0;
        *out_rows = y1.saturating_sub(y0);
    }

    /// Colonne `x` d'un voisin (`[z * rows + (y - y0)]`), blocs + lumière sous
    /// un seul verrou, écrite dans les tableaux réutilisables de `out`
    /// (`None` si le voisin n'est pas chargé).
    #[allow(clippy::too_many_arguments)]
    fn border_column_both_into(
        &self,
        cx: i32,
        cz: i32,
        x: usize,
        y0: usize,
        y1: usize,
        blocks: &mut Option<Box<[u16]>>,
        states: &mut Option<Box<[u16]>>,
        light: &mut Option<Box<[u8]>>,
    ) {
        let Some(arc) = self.chunks.get(&(cx, cz)) else {
            *blocks = None;
            *states = None;
            *light = None;
            return;
        };
        let Ok(chunk) = arc.lock() else {
            *blocks = None;
            *states = None;
            *light = None;
            return;
        };
        let rows = y1.saturating_sub(y0);
        let len = rows * CHUNK_SIZE_Z;
        let b = ensure_border_u16(blocks, len);
        let s = ensure_border_u16(states, len);
        let l = ensure_border_u8(light, len);
        chunk.copy_border_column(x, y0, y1, b, s, l);
    }

    /// Ligne `z` d'un voisin (`[x * rows + (y - y0)]`), blocs + lumière sous un
    /// seul verrou, écrite dans les tableaux réutilisables de `out`.
    #[allow(clippy::too_many_arguments)]
    fn border_row_both_into(
        &self,
        cx: i32,
        cz: i32,
        z: usize,
        y0: usize,
        y1: usize,
        blocks: &mut Option<Box<[u16]>>,
        states: &mut Option<Box<[u16]>>,
        light: &mut Option<Box<[u8]>>,
    ) {
        let Some(arc) = self.chunks.get(&(cx, cz)) else {
            *blocks = None;
            *states = None;
            *light = None;
            return;
        };
        let Ok(chunk) = arc.lock() else {
            *blocks = None;
            *states = None;
            *light = None;
            return;
        };
        let rows = y1.saturating_sub(y0);
        let len = rows * CHUNK_SIZE_X;
        let b = ensure_border_u16(blocks, len);
        let s = ensure_border_u16(states, len);
        let l = ensure_border_u8(light, len);
        chunk.copy_border_row(z, y0, y1, b, s, l);
    }

    /// Obtient un bloc en coordonnées monde (niveau **bloc**)
    pub fn get_block_world(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < 0 || y as usize >= CHUNK_SIZE_Y {
            return 0;
        }
        let (chunk_x, lx) = chunk_local_16(x);
        let (chunk_z, lz) = chunk_local_16(z);
        if let Some(chunk_arc) = self.chunks.get(&(chunk_x, chunk_z)) {
            if let Ok(chunk) = chunk_arc.lock() {
                return chunk.block_in_bounds(lx, y as usize, lz);
            }
        }
        0
    }

    /// Obtient un **état** de bloc en coordonnées monde (0 = air si le chunk
    /// n'est pas chargé).
    pub fn get_state_world(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < 0 || y as usize >= CHUNK_SIZE_Y {
            return 0;
        }
        let (chunk_x, lx) = chunk_local_16(x);
        let (chunk_z, lz) = chunk_local_16(z);
        if let Some(chunk_arc) = self.chunks.get(&(chunk_x, chunk_z)) {
            if let Ok(chunk) = chunk_arc.lock() {
                return chunk.state_in_bounds(lx, y as usize, lz);
            }
        }
        0
    }

    /// Remplit `out` avec les états de blocs de la boîte **inclusive**
    /// `min..=max` (index `((x-min[0])*ny + (y-min[1]))*nz + (z-min[2])`),
    /// en verrouillant chaque chunk touché **une seule fois** au lieu d'un
    /// hachage + verrou par voxel. Équivalent exact de `get_state_world`
    /// (air `0` pour un chunk absent ou hors bornes verticales).
    ///
    /// Utilisé par les balayages de collision (`physics::collision`), qui
    /// lisaient auparavant des dizaines de voxels par appel.
    pub fn fill_states_box(&self, min: [i32; 3], max: [i32; 3], out: &mut [u16]) {
        if max[0] < min[0] || max[1] < min[1] || max[2] < min[2] {
            return;
        }
        let nx = (max[0] - min[0] + 1) as usize;
        let ny = (max[1] - min[1] + 1) as usize;
        let nz = (max[2] - min[2] + 1) as usize;
        if out.len() < nx * ny * nz {
            return;
        }
        // Zéro initial remplacé par un zéro ciblé : seules les cellules hors
        // monde (y hors 0..384), des chunks absents ou non verrouillables sont
        // mises à l'air ; les cellules d'un chunk chargé sont toutes écrites
        // ci-dessous (évite un `fill(0)` complet du volume avant écrasement).
        let y0 = min[1].max(0);
        let y1 = max[1].min(CHUNK_SIZE_Y as i32 - 1);
        // Bandes Y hors du monde : toujours de l'air.
        if min[1] < 0 || max[1] >= CHUNK_SIZE_Y as i32 {
            for x in 0..nx {
                for y in 0..ny {
                    let wy = min[1] + y as i32;
                    if wy < 0 || wy >= CHUNK_SIZE_Y as i32 {
                        let base = (x * ny + y) * nz;
                        out[base..base + nz].fill(0);
                    }
                }
            }
        }
        if y0 > y1 {
            return;
        }
        let (cx0, _) = chunk_local_16(min[0]);
        let (cx1, _) = chunk_local_16(max[0]);
        let (cz0, _) = chunk_local_16(min[2]);
        let (cz1, _) = chunk_local_16(max[2]);
        for cx in cx0..=cx1 {
            let x_start = (cx * CHUNK_SIZE_X as i32).max(min[0]);
            let x_end = ((cx + 1) * CHUNK_SIZE_X as i32 - 1).min(max[0]);
            let out_x0 = (x_start - min[0]) as usize;
            let out_x1 = (x_end - min[0]) as usize;
            for cz in cz0..=cz1 {
                let z_start = (cz * CHUNK_SIZE_Z as i32).max(min[2]);
                let z_end = ((cz + 1) * CHUNK_SIZE_Z as i32 - 1).min(max[2]);
                let out_z0 = (z_start - min[2]) as usize;
                let z_count = (z_end - z_start + 1) as usize;
                let chunk_arc = match self.chunks.get(&(cx, cz)) {
                    Some(arc) => arc,
                    None => {
                        // Chunk absent : tout le rectangle (ses z propres) est
                        // de l'air.
                        for x in out_x0..=out_x1 {
                            for y in 0..ny {
                                let base = (x * ny + y) * nz + out_z0;
                                out[base..base + z_count].fill(0);
                            }
                        }
                        continue;
                    }
                };
                let Ok(chunk) = chunk_arc.lock() else {
                    for x in out_x0..=out_x1 {
                        for y in 0..ny {
                            let base = (x * ny + y) * nz + out_z0;
                            out[base..base + z_count].fill(0);
                        }
                    }
                    continue;
                };
                let lz_start = (z_start - cz * CHUNK_SIZE_Z as i32) as usize;
                for x in x_start..=x_end {
                    let lx = (x - cx * CHUNK_SIZE_X as i32) as usize;
                    let out_x = (x - min[0]) as usize;
                    for y in y0..=y1 {
                        let ly = y as usize;
                        let out_base =
                            (out_x * ny + (y - min[1]) as usize) * nz + out_z0;
                        // Index linéaire local `((y·16 + z)·16 + x)` : z avance
                        // de +1 → +16 (pas de multiplication par voxel).
                        let mut idx =
                            (ly * CHUNK_SIZE_X + lz_start) * CHUNK_SIZE_X + lx;
                        let dst = &mut out[out_base..out_base + z_count];
                        for slot in dst {
                            *slot = chunk.state_at_index_in_bounds(idx);
                            idx += CHUNK_SIZE_X;
                        }
                    }
                }
            }
        }
    }

    /// Lumière packée (`skylight << 4 | blocklight`) en coordonnées monde.
    ///
    /// Utilisé par le rendu des entités/items/block entities (lightmap
    /// `LightTexture`) : `FULL_SKY` hors monde chargé, comme `Chunk::get_light`.
    pub fn get_light_world(&self, x: i32, y: i32, z: i32) -> u8 {
        use crate::world::chunk::light::FULL_SKY;
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return FULL_SKY;
        }
        let (chunk_x, lx) = chunk_local_16(x);
        let (chunk_z, lz) = chunk_local_16(z);
        if let Some(chunk_arc) = self.chunks.get(&(chunk_x, chunk_z)) {
            if let Ok(chunk) = chunk_arc.lock() {
                return chunk.light_in_bounds(lx, y as usize, lz);
            }
        }
        FULL_SKY
    }

    /// Variante groupée de [`Self::get_light_world`] pour une liste de
    /// positions (rendu des items/entités/particules) : les positions sont
    /// regroupées par chunk et chaque chunk n'est verrouillé qu'**une seule
    /// fois** au lieu d'un hachage + verrou par position. Résultat dans le
    /// même ordre que `positions` ; hors bornes verticales ou chunk absent :
    /// `FULL_SKY`.
    pub fn get_light_world_batch(&self, positions: &[(i32, i32, i32)]) -> Vec<u8> {
        let mut out = Vec::with_capacity(positions.len());
        self.get_light_world_batch_into(positions, &mut out);
        out
    }

    /// Variante de [`Self::get_light_world_batch`] qui réutilise `out` (vidé
    /// puis rempli) : le rendu par frame n'alloue plus de `Vec<u8>` à chaque
    /// passe (particules, entités, météo).
    ///
    /// Regroupement par chunk dans une table ouverte réutilisée par thread
    /// (aucune `HashMap` ni `Vec` par chunk allouée par frame, pas de tri), puis
    /// un seul verrou par chunk touché.
    pub fn get_light_world_batch_into(
        &self,
        positions: &[(i32, i32, i32)],
        out: &mut Vec<u8>,
    ) {
        use crate::world::chunk::light::FULL_SKY;
        thread_local! {
            static SCRATCH: std::cell::RefCell<LightQueryScratch> =
                std::cell::RefCell::new(LightQueryScratch::default());
        }
        out.clear();
        out.resize(positions.len(), FULL_SKY);
        SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            scratch.group_positions(positions);
            for group in &scratch.groups {
                if let Some(chunk_arc) = self.chunks.get(&group.key) {
                    if let Ok(chunk) = chunk_arc.lock() {
                        for e in &group.entries {
                            out[e.index as usize] =
                                chunk.light_in_bounds(e.lx as usize, e.y as usize, e.lz as usize);
                        }
                    }
                }
            }
        });
    }

    /// Cellule d'ombre : bloc du dessous (`y - 1`) et lumière packée à `y`,
    /// lus sous un seul verrou de chunk (`render/shadow.rs`). `None` si le
    /// chunk n'est pas chargé ou `y` hors bornes.
    pub fn shadow_cell_world(&self, x: i32, y: i32, z: i32) -> Option<(u16, u8)> {
        if y < 0 || y as usize >= CHUNK_SIZE_Y {
            return None;
        }
        let (chunk_x, lx) = chunk_local_16(x);
        let (chunk_z, lz) = chunk_local_16(z);
        let chunk_arc = self.chunks.get(&(chunk_x, chunk_z))?;
        let chunk = chunk_arc.lock().ok()?;
        let below = if y == 0 {
            0
        } else {
            chunk.state_in_bounds(lx, (y - 1) as usize, lz)
        };
        let light = chunk.light_in_bounds(lx, y as usize, lz);
        Some((below, light))
    }

    /// Variante groupée de [`Self::shadow_cell_world`] : `(état du bloc en
    /// dessous, lumière packée au-dessus)` pour une liste de cellules, les
    /// positions étant regroupées par chunk via la table ouverte
    /// thread-local (`LightQueryScratch`) et chaque chunk n'étant verrouillé
    /// qu'une fois. Utilisée par les ombres portées des entités
    /// (`render::shadows::build_shadow_quads`), qui verrouillait auparavant
    /// le chunk à chaque cellule de chaque caster. Résultat dans l'ordre de
    /// `positions` ; `None` hors hauteur ou chunk absent, comme l'accesseur
    /// unitaire.
    pub fn shadow_cells_world_batch(
        &self,
        positions: &[(i32, i32, i32)],
    ) -> Vec<Option<(u16, u8)>> {
        let mut out = Vec::with_capacity(positions.len());
        self.shadow_cells_world_batch_into(positions, &mut out);
        out
    }

    /// Variante de [`Self::shadow_cells_world_batch`] qui réutilise `out`
    /// (vidé puis rempli) pour éviter une allocation par frame.
    pub fn shadow_cells_world_batch_into(
        &self,
        positions: &[(i32, i32, i32)],
        out: &mut Vec<Option<(u16, u8)>>,
    ) {
        thread_local! {
            static SHADOW_SCRATCH: std::cell::RefCell<LightQueryScratch> =
                std::cell::RefCell::new(LightQueryScratch::default());
        }
        out.clear();
        out.resize(positions.len(), None);
        SHADOW_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            scratch.group_positions(positions);
            for group in &scratch.groups {
                if let Some(chunk_arc) = self.chunks.get(&group.key) {
                    if let Ok(chunk) = chunk_arc.lock() {
                        for e in &group.entries {
                            let lx = e.lx as usize;
                            let y = e.y as usize;
                            let lz = e.lz as usize;
                            let below = if y == 0 {
                                0
                            } else {
                                chunk.state_in_bounds(lx, y - 1, lz)
                            };
                            let light = chunk.light_in_bounds(lx, y, lz);
                            out[e.index as usize] = Some((below, light));
                        }
                    }
                }
            }
        });
    }

    /// Bloc, état et lumière d'une position monde lus sous **un seul verrou**
    /// de chunk (un seul hachage). Utilisé par le rendu des block entities et
    /// des décorations, qui lisait auparavant bloc, état et lumière par trois
    /// appels distincts (`get_block_world` + `get_state_world` +
    /// `get_light_world`). Hors bornes verticales / chunk absent : air, état 0,
    /// `FULL_SKY`, comme les accesseurs séparés.
    pub fn block_state_light_world(&self, x: i32, y: i32, z: i32) -> (u16, u16, u8) {
        use crate::world::chunk::light::FULL_SKY;
        if y < 0 || y as usize >= CHUNK_SIZE_Y {
            return (crate::world::chunk::BLOCK_AIR, 0, FULL_SKY);
        }
        let (chunk_x, lx) = chunk_local_16(x);
        let (chunk_z, lz) = chunk_local_16(z);
        if let Some(chunk_arc) = self.chunks.get(&(chunk_x, chunk_z)) {
            if let Ok(chunk) = chunk_arc.lock() {
                let (state, block) =
                    chunk.state_and_block_in_bounds(lx, y as usize, lz);
                let light = chunk.light_in_bounds(lx, y as usize, lz);
                return (block, state, light);
            }
        }
        (crate::world::chunk::BLOCK_AIR, 0, FULL_SKY)
    }

    /// Variante groupée de [`Self::block_state_light_world`] pour une liste de
    /// positions (rendu des block entities) : les positions sont regroupées
    /// par chunk via une table ouverte thread-local réutilisée (sans tri ni
    /// allocation) et chaque chunk n'est verrouillé qu'**une fois** (au lieu
    /// d'un verrou + hachage de chunk par position). Résultat dans le même
    /// ordre que `positions` ; une position hors hauteur ou dans un chunk
    /// absent donne `(BLOCK_AIR, 0, FULL_SKY)` comme l'accesseur unitaire.
    pub fn block_state_light_world_batch(
        &self,
        positions: &[(i32, i32, i32)],
    ) -> Vec<(u16, u16, u8)> {
        let mut out = Vec::with_capacity(positions.len());
        self.block_state_light_world_batch_into(positions, &mut out);
        out
    }

    /// Variante de [`Self::block_state_light_world_batch`] qui réutilise
    /// `out` (vidé puis rempli) : aucune allocation du vecteur de résultat
    /// lors des préparations de rendu répétées.
    pub fn block_state_light_world_batch_into(
        &self,
        positions: &[(i32, i32, i32)],
        out: &mut Vec<(u16, u16, u8)>,
    ) {
        use crate::world::chunk::light::FULL_SKY;
        thread_local! {
            static SCRATCH: std::cell::RefCell<LightQueryScratch> =
                std::cell::RefCell::new(LightQueryScratch::default());
        }
        out.clear();
        out.resize(
            positions.len(),
            (crate::world::chunk::BLOCK_AIR, 0, FULL_SKY),
        );
        SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            scratch.group_positions(positions);
            for group in &scratch.groups {
                if let Some(chunk_arc) = self.chunks.get(&group.key) {
                    if let Ok(chunk) = chunk_arc.lock() {
                        for e in &group.entries {
                            let lx = e.lx as usize;
                            let y = e.y as usize;
                            let lz = e.lz as usize;
                            let (state, block) = chunk.state_and_block_in_bounds(lx, y, lz);
                            let light = chunk.light_in_bounds(lx, y, lz);
                            out[e.index as usize] = (block, state, light);
                        }
                    }
                }
            }
        });
    }

    /// Obtient la hauteur du terrain à une position monde (X, Z) : hauteur
    /// Vanilla de la dimension (`getBaseHeight`), repli FBM historique.
    ///
    /// Note : dans le Nether, la hauteur renvoyée est celle du **premier bloc
    /// non-air en partant du haut**, c'est-à-dire le toit de bedrock (y=127) —
    /// les appelants du Nether doivent viser un y explicite (cf.
    /// `portal_travel`/`session::nether_spawn_height`).
    pub fn get_height(&self, x: f32, z: f32) -> i32 {
        crate::world::gen::worldgen_surface_height_dim(
            self.generator.seed(),
            x as i32,
            z as i32,
            self.dimension,
        )
        .unwrap_or_else(|| self.generator.fbm_surface_height(x as i32, z as i32))
    }

    /// Met à jour les chunks autour du joueur (charge/décharge).
    ///
    /// **Streaming** : quand [`World::chunk_budget`] vaut `Some(n)`, au plus
    /// `n` chunks manquants sont générés par appel, en commençant par les plus
    /// proches du chunk du joueur (tri par distance² puis `(x, z)` pour un
    /// ordre déterministe). Les appels suivants complètent la zone : les
    /// chunks apparaissent donc **progressivement** au lieu de figer la frame
    /// pendant la génération de tout le carré de rendu. Les déchargements, la
    /// rétention et l'ordonnancement du maillage sont inchangés. `None`
    /// (défaut, tests) conserve le comportement historique : tout générer.
    ///
    /// **Fast path** : si le joueur est resté dans le même chunk et que tout
    /// est à jour (aucun chunk manquant, aucune lumière ni maillage en
    /// attente), l'appel ne fait que rafraîchir le centre de simulation et
    /// rend la main sans parcourir toutes les maps.
    ///
    /// **Budget temps** : quand [`World::generation_budget_ms`] est aussi fixé,
    /// la génération s'arrête avant de commencer un chunk dès que le temps
    /// écoulé dépasse le budget (après au moins un chunk). Voir la doc des deux
    /// champs pour l'interaction avec le budget de comptage.
    ///
    /// **Asynchrone** (opt-in, [`World::async_generation`]) : les manquants
    /// sont envoyés à un pool de workers (plafonné à `2 × threads` jobs en vol)
    /// et seuls les résultats terminés, de l'époque courante et encore dans la
    /// zone, sont insérés par cet appel ; `chunk_budget` borne le nombre
    /// d'insertions et `generation_budget_ms` le temps d'insertion. Décoration
    /// et lumière restent sur le thread principal, réparties par frame en mode
    /// budgété.
    pub fn update_around_player(&mut self, player_pos: Point3<f32>) {
        let player_chunk_x = (player_pos.x / CHUNK_SIZE_X as f32).floor() as i32;
        let player_chunk_z = (player_pos.z / CHUNK_SIZE_Z as f32).floor() as i32;
        let center = (player_chunk_x, player_chunk_z);

        // Centre des random ticks (rayon `simulation_distance`) : les chunks
        // proches du joueur sont les seuls random-tickés (Vanilla).
        self.local_player.simulation_center = Some(center);
        self.local_player.position =
            Some([player_pos.x as f64, player_pos.y as f64, player_pos.z as f64]);

        // Cible de streaming (centre + distance) : un changement invalide les
        // jobs asynchrones en vol (époque). Le chemin synchrone n'utilise pas
        // l'époque : cette incrémentation ne change aucun chunk généré.
        let target_changed =
            self.last_center != Some(center) || self.last_render_distance != self.render_distance;
        if target_changed {
            self.generation_epoch = self.generation_epoch.wrapping_add(1);
        }

        // Fast path : rien à faire si le centre n'a pas bougé et que le monde
        // est quiescent. On évite surtout la copie de l'ensemble des clés et
        // les 5 `retain` ; le test de travail restant est O(chunks) sans verrou.
        // En asynchrone, des résultats peuvent encore arriver : il faut les
        // drainer même si tous les chunks visibles sont déjà là (sinon les
        // jobs resteraient en vol indéfiniment).
        if self.last_center == Some(center)
            && self.last_render_distance == self.render_distance
            && !self.light_dirty
            && !(self.async_generation
                && self
                    .async_generator
                    .as_ref()
                    .is_some_and(|pool| pool.has_in_flight()))
            && !self.has_pending_streaming(center)
        {
            return;
        }

        // Budget temps : uniquement en complément du budget de comptage (le
        // plafond dur), cf. la documentation des deux champs.
        let time_budget = if self.chunk_budget.is_some() {
            self.generation_budget_ms
                .filter(|ms| ms.is_finite() && *ms >= 0.0)
                // Borne haute : évite un panic de `from_secs_f32` sur une
                // valeur absurde, sans changer le comportement utile.
                .map(|ms| std::time::Duration::from_secs_f32((ms / 1000.0).min(60.0)))
        } else {
            None
        };

        // Asynchrone : insérer d'abord les chunks déjà générés par les workers
        // (dans les budgets), puis calculer ce qui manque encore. Les résultats
        // obsolètes sont écartés par l'époque/la zone dans `drain_async_chunks`.
        let mut fresh =
            if self.async_generation && self.java_world.is_none() && !self.custom_dimension {
                let max_inserts = self
                    .chunk_budget
                    .unwrap_or(crate::world::streaming::DEFAULT_CHUNK_BUDGET)
                    .min(crate::world::streaming::ASYNC_MAX_INSERTS_PER_FRAME);
                self.drain_async_chunks(center, max_inserts, time_budget)
            } else {
                Vec::new()
            };

        // Chunks déjà présents : inutile de recopier tous les clés, les chunks
        // neufs sont désormais renvoyés directement par la génération (leur
        // 8-voisinage doit être sali : meshes calculés avant leur arrivée).
        // Charger les chunks dans la distance de rendu (génération parallèle
        // par rayon au-delà d'un seuil : les 625 chunks du démarrage tombent
        // dans ce cas, chaque worker chargeant son générateur worldgen).
        let mut missing: Vec<ChunkKey> = Vec::new();
        let stream_radius = self.render_distance + self.stream_margin;
        for cx in (player_chunk_x - stream_radius)..=(player_chunk_x + stream_radius) {
            for cz in (player_chunk_z - stream_radius)..=(player_chunk_z + stream_radius) {
                let key = (cx, cz);
                if !self.chunks.contains_key(&key) {
                    missing.push(key);
                }
            }
        }
        crate::world::streaming::limit_to_nearest(&mut missing, center, self.chunk_budget);
        if self.async_generation && self.java_world.is_none() && !self.custom_dimension {
            // Envoi borné (backpressure) : les plus proches d'abord. Les chunks
            // manquants restants seront demandés aux frames suivantes.
            crate::world::streaming::sort_by_distance(&mut missing, center);
            self.enqueue_async_chunks(&missing);
            if self.chunk_budget.is_some() {
                // Mode **streaming** (jeu) : décoration des chunks éligibles.
                // Par défaut on la fait ici, une par frame ; avec
                // l'`AsyncDecorator`, elle est prise hors frame par
                // `take_decorate_ready` (une décoration de 8–40 ms sur le
                // thread principal faisait tomber le jeu à ~30 FPS en
                // déplacement).
                if !self.async_decoration {
                    self.decorate_pending_limited(
                        crate::world::streaming::ASYNC_DECORATE_PER_FRAME,
                    );
                }
            } else {
                // Mode **complet** (tests, appels sans budget) : décoration
                // unique une fois la cible chargée, dans le même ordre trié que
                // le chemin synchrone non budgété → résultat identique.
                let fully_loaded = missing.is_empty()
                    && !self
                        .async_generator
                        .as_ref()
                        .is_some_and(|pool| pool.has_in_flight());
                if fully_loaded {
                    self.decorate_pending();
                    if self.async_light_resync {
                        // Recalage unique de la lumière pour les petites zones :
                        // les flushs partiels ne voient pas les voisins arrivés
                        // après eux. Au-delà du seuil, le coût d'un recalcul
                        // global serait une frame géante ; on garde l'éclairage
                        // incrémental (même compromis que le streaming budgété).
                        if self.chunks.len()
                            <= crate::world::streaming::ASYNC_LIGHT_RESYNC_MAX_CHUNKS
                        {
                            for arc in self.chunks.values() {
                                if let Ok(mut chunk) = arc.lock() {
                                    chunk.mark_light_stale();
                                }
                            }
                            self.mark_light_dirty();
                        }
                        self.async_light_resync = false;
                    }
                }
            }
        } else {
            fresh = self.generate_missing_chunks(&missing, time_budget);
        }
        self.last_center = Some(center);
        self.last_render_distance = self.render_distance;

        // Un chunk qui arrive change les faces/AO de bordure de ses 8 voisins
        // déjà maillés (le mesher lisait « voisin absent = air »). On ne salit
        // que les sections réellement concernées : celles dont la tranche de
        // bordure du nouveau chunk contient un bloc non-air, côté par côté.
        // L'ancien `touch_chunk_dirty` ne faisait que poser `chunk.dirty`, que
        // le coordinateur de l'AsyncMesher ne lit plus : les faces de bordure
        // restaient dédoublées après l'arrivée du voisin.
        for key in fresh {
            self.mark_fresh_chunk_border_neighbors(key);
        }

        // Décharger les chunks trop loin (optionnel, pour la mémoire).
        //
        // **Un seul parcours** de `chunks` : on collecte les clés hors rayon
        // puis on les retire de toutes les maps latérales (chunks, meshes,
        // révisions, décoration, masques de carving, files internes). Les maps
        // latérales sont des sous-ensembles de `chunks` ; seuls des meshes
        // collectés après un déchargement peuvent y être orphelins, et le
        // compteur `orphan_meshes` ne les fait balayer que dans ce cas.
        //
        // **Coût** : l'ancienne version faisait, pour *chaque* clé déchargée,
        // quatre `retain` sur les maps de sections et un `any` sur toutes les
        // révisions : O(déchargés × sections) — un téléport de ~2 200 chunks
        // parcourait des centaines de millions d'entrées sous le verrou du
        // monde (frames de 100–300 ms). Les retraits de sections sont
        // maintenant faits en **une passe par map** (O(sections)).
        let unload_distance = self.render_distance + self.stream_margin + 2;
        let to_unload: Vec<ChunkKey> = self
            .chunks
            .keys()
            .copied()
            .filter(|&(cx, cz)| {
                let dx = (cx - player_chunk_x).abs();
                let dz = (cz - player_chunk_z).abs();
                dx > unload_distance || dz > unload_distance
            })
            .collect();
        self.chunk_sweeps += 1;
        if !to_unload.is_empty() {
            // Retrait **ciblé** par colonne : seules les `SECTION_COUNT` clés
            // de chaque chunk déchargé sont retirées des maps de sections
            // (O(déchargés × sections) au lieu de 5 `retain` balayant toutes
            // les sections du monde à chaque franchissement de chunk).
            let mut sections_unloaded = 0usize;
            for key in &to_unload {
                self.chunks.remove(key);
                self.lod_revisions.remove(key);
                self.portal_chunks.remove(key);
                self.cauldron_chunks.remove(key);
                self.cauldron_chunks_scanned.remove(key);
                self.meshes.remove(key);
                self.mesh_revisions.remove(key);
                self.meshed_chunks.remove(key);
                self.decorated.remove(key);
                self.carving_masks.remove(key);
                self.light_pending.remove(key);
                self.decorate_candidates.remove(key);
                let mut had_section_revision = false;
                for sy in 0..SECTION_COUNT {
                    let sk = SectionKey::at(key.0, key.1, sy);
                    if self.section_mesh_revisions.remove(&sk).is_some() {
                        had_section_revision = true;
                    }
                    self.section_meshes.remove(&sk);
                    self.meshed_sections.remove(&sk);
                    self.dirty_sections.remove(&sk);
                    self.mesh_requested_sections.remove(&sk);
                }
                self.mesh_complete_chunks.remove(key);
                if had_section_revision {
                    sections_unloaded += 1;
                }
            }
            if sections_unloaded > 0 {
                self.section_mesh_generation = self
                    .section_mesh_generation
                    .wrapping_add(sections_unloaded as u64);
            }
            self.light_known_len = self.light_known_len.saturating_sub(to_unload.len());
            self.decorate_known_len = self.decorate_known_len.saturating_sub(to_unload.len());
        }
        // Meshes arrivés après le déchargement de leur chunk (AsyncMesher) :
        // nettoyage des maps latérales, comme l'ancien `retain`.
        if self.orphan_meshes > 0 {
            self.meshes.retain(|k, _| self.chunks.contains_key(k));
            self.mesh_revisions
                .retain(|k, _| self.chunks.contains_key(k));
            self.orphan_meshes = 0;
        }

        // Lumière : traite les chunks en attente (nouveaux chunks, décoration,
        // écritures hors `World`) et marque à re-mailler ceux dont la lumière a
        // changé (les chunks neufs sont demandés par `chunks_without_mesh`, et
        // l'AsyncMesher élargit son lot aux voisins sales). Un seul flush par
        // appel : `generate_missing_chunks` ne flushe plus lui-même.
        //
        // Variante **suivie** (file de clés connues) : pas de scan/verrou de
        // tous les chunks à chaque déplacement ; un scan de réconciliation n'a
        // lieu que si un écrivain direct a été signalé (`mark_light_dirty`) ou
        // si le nombre de chunks a changé hors points de passage.
        self.flush_light_tracked();
    }

    /// Stocke le mesh de `key` et lui attribue une nouvelle révision.
    ///
    /// Unique point d'écriture de `meshes` : toute mise à jour passe par ici
    /// pour que `mesh_revisions` reste synchronisé avec le contenu réel.
    pub fn store_mesh(&mut self, key: ChunkKey, mesh: GreedyMesh) {
        self.meshes
            .entry(key)
            .or_default()
            .lock()
            .unwrap()
            .replace(mesh);
        self.next_mesh_revision += 1;
        self.mesh_revisions.insert(key, self.next_mesh_revision);
        self.lod_revisions.insert(key, self.next_mesh_revision);
        // Mesh collecté après le déchargement de son chunk : la clé n'existe
        // plus dans `chunks`, le nettoyage des maps latérales devra la retirer.
        if !self.chunks.contains_key(&key) {
            self.orphan_meshes += 1;
        }
    }

    /// Stocke le mesh d'une **section** et bump sa révision. Une section vide
    /// est seulement marquée comme maillée (aucun mesh alloué) ; si elle avait
    /// un mesh, il est retiré pour que le renderer libère ses buffers.
    pub fn store_section_mesh(&mut self, key: SectionKey, mesh: GreedyMesh) {
        self.section_mesh_generation = self.section_mesh_generation.wrapping_add(1);
        self.meshed_sections.insert(key);
        // La requête de balayage est satisfaite : une future édition pourra la
        // redemander (elle passera alors par `dirty_sections`).
        self.mesh_requested_sections.remove(&key);
        // Colonne traitée (même si la section est vide) : le fast path de
        // `update_around_player` n'a plus de maillage en attente pour elle. Un
        // mesh arrivé après le déchargement de sa colonne ne la ressuscite pas.
        if self.chunks.contains_key(&key.chunk_key()) {
            self.meshed_chunks.insert(key.chunk_key());
        }
        if mesh.vertex_count == 0 {
            self.section_meshes.remove(&key);
            if self.section_mesh_revisions.remove(&key).is_some() {
                // La section disparaît : la colonne change d'état LOD même si
                // aucune autre section n'a été touchée.
                self.next_mesh_revision += 1;
                self.lod_revisions
                    .insert(key.chunk_key(), self.next_mesh_revision);
            }
            return;
        }
        self.section_meshes
            .entry(key)
            .or_default()
            .lock()
            .unwrap()
            .replace(mesh);
        self.next_mesh_revision += 1;
        self.section_mesh_revisions
            .insert(key, self.next_mesh_revision);
        self.lod_revisions
            .insert(key.chunk_key(), self.next_mesh_revision);
        if !self.chunks.contains_key(&key.chunk_key()) {
            self.orphan_meshes += 1;
        }
    }

    /// Libère le mesh CPU d'une section après upload (la révision reste, pour
    /// que le renderer ne le re-uploade pas). La clé reste dans
    /// `meshed_sections` : une section vide n'est pas redemandée en boucle.
    pub fn release_section_cpu_mesh(&mut self, key: SectionKey) {
        let mut released = 0usize;
        if let Some(arc) = self.section_meshes.get(&key) {
            if let Ok(mut slot) = arc.lock() {
                if let Some(mesh) = slot.as_ref() {
                    released = mesh.byte_size();
                }
                *slot = None;
            }
        }
        self.cpu_mesh_bytes_released += released as u64;
    }

    pub fn release_section_cpu_mesh_if_revision(&mut self, key: SectionKey, revision: u64) {
        if self.section_mesh_revisions.get(&key).copied() != Some(revision) {
            return;
        }
        self.release_section_cpu_mesh(key);
    }

    /// Prépare un remesh de section : marque la section et le chunk dirty (le
    /// coordinateur peut ainsi accepter un job), sans perdre le marqueur
    /// « déjà maillée ».
    pub fn prepare_section_remesh(&mut self, key: SectionKey) -> bool {
        let Some(arc) = self.chunks.get(&key.chunk_key()).cloned() else {
            return false;
        };
        if let Ok(mut chunk) = arc.lock() {
            chunk.dirty = true;
        } else {
            return false;
        }
        self.dirty_sections.insert(key);
        true
    }

    /// Marque sales et renvoie les sections **déjà maillées** d'une colonne
    /// modifiée par un tick (ex. random tick qui écrit directement dans le
    /// chunk). Les sections encore jamais maillées sont laissées à
    /// [`World::sections_without_mesh_limited`] : demander les 24 sections de
    /// chaque chunk touché au démarrage créait des dizaines de milliers de
    /// requêtes d'un coup (lot géant sous le verrou du monde).
    pub fn prepare_changed_sections(&mut self, key: ChunkKey) -> Vec<SectionKey> {
        let Some(arc) = self.chunks.get(&key).cloned() else {
            return Vec::new();
        };
        let Ok(mut chunk) = arc.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for sy in 0..SECTION_COUNT {
            let sk = SectionKey::at(key.0, key.1, sy);
            if chunk.section_is_empty(sy) {
                continue;
            }
            if self.meshed_sections.contains(&sk) {
                out.push(sk);
            }
        }
        // Le verrou du chunk est déjà tenu : marquer `dirty` et les sections
        // ici évite un second verrou (et un second hachage) par section via
        // `prepare_section_remesh`.
        if !out.is_empty() {
            chunk.dirty = true;
            for sk in &out {
                self.dirty_sections.insert(*sk);
            }
        }
        out
    }

    /// Sections **dans la distance de rendu** qui n'ont jamais été maillées.
    pub fn sections_without_mesh(&mut self) -> Vec<SectionKey> {
        self.sections_without_mesh_limited(usize::MAX)
    }

    /// Variante bornée de [`World::sections_without_mesh`] : s'arrête dès que
    /// `max` sections non vides ont été trouvées (les sections vides des
    /// colonnes visitées sont quand même marquées maillées).
    ///
    /// **Priorité** : les colonnes sont visitées par **anneaux de distance de
    /// Chebyshev croissante** autour de [`World::last_center`]
    /// ([`crate::world::streaming::ring_columns`]), comme le streaming Vanilla
    /// : le joueur et l'avant de la caméra (rayon le plus court) passent avant
    /// le bord de la distance de rendu. Sans centre connu (tests, insertion
    /// directe), le parcours reste l'ordre trié des clés.
    ///
    /// **Coût** : une colonne déjà entièrement demandée est sautée sans verrou
    /// (`mesh_complete_chunks`) ; les sections déjà demandées mais pas encore
    /// maillées le sont aussi (`mesh_requested_sections`). Le balayage ne
    /// dépend donc plus du nombre de chunks chargés, seulement des colonnes en
    /// cours de streaming — c'était 5–7 ms par frame à rayon 20 (rescan complet
    /// à chaque insertion + verrouillage de toutes les colonnes).
    ///
    /// **Prêt à mailler** : seules les colonnes **décorées** (`ChunkStatus`
    /// FEATURES) et **éclairées** sont demandées, comme le `lightOnInSection`
    /// de Vanilla : mailler un chunk nu ou sombre produirait un mesh remplacé
    /// juste après (double travail + pop-in des features).
    pub fn sections_without_mesh_limited(&mut self, max: usize) -> Vec<SectionKey> {
        if max == 0 || self.meshed_sections.len() >= self.chunks.len() * SECTION_COUNT {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(max.min(SECTION_COUNT));
        match self.last_center {
            Some(center) => {
                'rings: for ring in 0..=self.render_distance.max(0) {
                    for key in crate::world::streaming::ring_columns(center, ring) {
                        if out.len() >= max {
                            break 'rings;
                        }
                        self.scan_column_for_mesh(key, max, &mut out);
                    }
                }
            }
            None => {
                let mut keys: Vec<ChunkKey> = self.chunks.keys().copied().collect();
                keys.sort_unstable();
                for key in keys {
                    if out.len() >= max {
                        break;
                    }
                    self.scan_column_for_mesh(key, max, &mut out);
                }
            }
        }
        out
    }

    /// Visite une colonne pour le balayage de maillage (cf.
    /// [`World::sections_without_mesh_limited`]) et ajoute ses sections non
    /// vides jamais demandées à `out` dans la limite de `max`.
    ///
    /// La colonne est marquée complète dès que toutes ses sections sont vides,
    /// déjà maillées ou déjà demandées : le prochain balayage la sautera sans
    /// prendre son verrou. Une colonne dont le budget a coupé l'examen avant la
    /// fin n'est pas marquée (les sections restantes seront prises au prochain
    /// appel).
    fn scan_column_for_mesh(&mut self, key: ChunkKey, max: usize, out: &mut Vec<SectionKey>) {
        if self.mesh_complete_chunks.contains(&key) {
            return;
        }
        // Vanilla ne met pas en file un chunk sans données complètes ni sans
        // lumière (`LevelRenderer.compileChunks` → `lightOnInSection`).
        if !self.decorated.contains(&key) {
            return;
        }
        if self.light_pending.contains(&key) {
            return;
        }
        let Some(arc) = self.chunks.get(&key).cloned() else {
            return;
        };
        let Ok(chunk) = arc.lock() else {
            return;
        };
        if !chunk.light_init() {
            return;
        }
        let mut all_scheduled = true;
        for sy in 0..SECTION_COUNT {
            let sk = SectionKey::at(key.0, key.1, sy);
            if self.meshed_sections.contains(&sk) || self.mesh_requested_sections.contains(&sk) {
                continue;
            }
            if chunk.section_is_empty(sy) {
                self.meshed_sections.insert(sk);
                continue;
            }
            if out.len() >= max {
                // Budget épuisé : la colonne reste incomplète, le prochain
                // balayage reprendra ses sections restantes.
                all_scheduled = false;
                break;
            }
            out.push(sk);
            self.mesh_requested_sections.insert(sk);
        }
        drop(chunk);
        // Colonne entièrement vide : aucun `store_section_mesh` ne viendra la
        // marquer comme traitée, on le fait ici (fast path du streaming).
        if all_scheduled {
            self.meshed_chunks.insert(key);
            self.mesh_complete_chunks.insert(key);
        }
    }

    /// Chunk du joueur au dernier [`World::update_around_player`] (priorité de
    /// streaming/maillage). `None` avant le premier appel.
    pub fn streaming_center(&self) -> Option<ChunkKey> {
        self.last_center
    }

    /// Vide la file des sections touchées par des éditions et renvoie leur
    /// liste (le thread principal les envoie à l'AsyncMesher).
    pub fn take_dirty_sections(&mut self) -> Vec<SectionKey> {
        self.dirty_sections.drain().collect()
    }

    /// Retire et renvoie au plus `max` sections **sales**, les plus proches du
    /// joueur d'abord (distance² de leur colonne puis clé), pour le budget de
    /// maillage par frame ([`crate::world::streaming::MESH_REQUESTS_PER_FRAME`]).
    ///
    /// Le reliquat reste dans `dirty_sections` (aucune perte) ; les sections
    /// dont le chunk n'est pas encore éclairé y restent aussi : demander leur
    /// mesh maintenant produirait un mesh sombre, remplacé dès l'arrivée de la
    /// lumière (double travail et scintillement). Les sections renvoyées sont
    /// mémorisées dans `mesh_requested_sections` pour que le balayage ne les
    /// redemande pas.
    pub fn take_dirty_sections_prioritized(
        &mut self,
        center: ChunkKey,
        max: usize,
    ) -> Vec<SectionKey> {
        if max == 0 || self.dirty_sections.is_empty() {
            return Vec::new();
        }
        let mut candidates: Vec<SectionKey> = self
            .dirty_sections
            .iter()
            .copied()
            .filter(|sk| !self.light_pending.contains(&sk.chunk_key()))
            .collect();
        if candidates.is_empty() {
            return Vec::new();
        }
        let order = |sk: &SectionKey| crate::world::streaming::section_order_key(center, *sk);
        if candidates.len() > max {
            // Sélection O(n) des `max` plus proches, puis tri du lot (ordre
            // déterministe) : inutile de trier toute la file à chaque frame.
            candidates.select_nth_unstable_by_key(max - 1, order);
            candidates.truncate(max);
        }
        candidates.sort_unstable_by_key(order);
        for sk in &candidates {
            self.dirty_sections.remove(sk);
            self.mesh_requested_sections.insert(*sk);
        }
        candidates
    }

    /// Demande explicite de toutes les sections d'une colonne (nouveau chunk,
    /// commande de rebuild complet). Pour une édition, utiliser
    /// `dirty_sections` afin de ne remailler qu'une section.
    pub fn all_sections(key: ChunkKey) -> impl Iterator<Item = SectionKey> {
        (0..SECTION_COUNT).map(move |sy| SectionKey::at(key.0, key.1, sy))
    }

    /// Marque les sections touchées par une édition de bloc, y compris les
    /// voisines de bord (faces, AO et sections verticales). Les sections hors
    /// monde sont ignorées.
    pub fn mark_block_sections_dirty(&mut self, wx: i32, wy: i32, wz: i32) {
        let Some(base) = SectionKey::from_block(wx, wy, wz) else {
            return;
        };
        // Une édition peut modifier un run inter-sections : le renderer doit
        // refaire un plan même avant le retour du mesh.
        self.section_mesh_generation = self.section_mesh_generation.wrapping_add(1);
        let lx = wx.rem_euclid(CHUNK_SIZE_X as i32);
        let ly = wy.rem_euclid(SECTION_SIZE as i32);
        let lz = wz.rem_euclid(CHUNK_SIZE_Z as i32);
        let x_edges: &[i32] = if lx == 0 {
            &[-1, 0]
        } else if lx == 15 {
            &[0, 1]
        } else {
            &[0]
        };
        let z_edges: &[i32] = if lz == 0 {
            &[-1, 0]
        } else if lz == 15 {
            &[0, 1]
        } else {
            &[0]
        };
        let _ = ly;
        // Le mesher fusionne les runs verticaux sur une fenêtre de
        // `RUN_SECTIONS` sections : une édition dans la fenêtre doit remailler
        // toutes ses sections (pas seulement sy), sinon le mesh propriétaire du
        // run reste périmé. Aux bornes de fenêtre, la fenêtre voisine lit aussi
        // le bloc (face/AO), on la marque également.
        let run = crate::world::mesher::RUN_SECTIONS;
        let window = base.sy as usize / run;
        let mut windows = [window; 3];
        let mut window_count = 1usize;
        if base.sy as usize % run == 0 && window > 0 {
            windows[window_count] = window - 1;
            window_count += 1;
        }
        if base.sy as usize % run == run - 1 {
            windows[window_count] = window + 1;
            window_count += 1;
        }
        for &win in &windows[..window_count] {
            let first = win * run;
            for sy in first..(first + run).min(SECTION_COUNT) {
                for &dx in x_edges {
                    for &dz in z_edges {
                        self.dirty_sections.insert(SectionKey::new(
                            base.cx + dx,
                            base.cz + dz,
                            sy as u8,
                        ));
                    }
                }
            }
        }
    }

    /// Marquage **superficiel** pour les random ticks non-cubiques (cultures,
    /// feuilles, plantes) : seule la section exacte (et les colonnes voisines
    /// de bord pour l'AO/les faces) est re-maillée. Les runs verticaux de
    /// `mark_block_sections_dirty` ne concernent que les cubes pleins : les
    /// random ticks sur des modèles ne peuvent pas périmer 4 sections.
    pub fn mark_block_section_shallow(&mut self, wx: i32, wy: i32, wz: i32) {
        let Some(base) = SectionKey::from_block(wx, wy, wz) else {
            return;
        };
        self.section_mesh_generation = self.section_mesh_generation.wrapping_add(1);
        let lx = wx.rem_euclid(CHUNK_SIZE_X as i32);
        let lz = wz.rem_euclid(CHUNK_SIZE_Z as i32);
        let x_edges: &[i32] = if lx == 0 {
            &[-1, 0]
        } else if lx == CHUNK_SIZE_X as i32 - 1 {
            &[0, 1]
        } else {
            &[0]
        };
        let z_edges: &[i32] = if lz == 0 {
            &[-1, 0]
        } else if lz == CHUNK_SIZE_Z as i32 - 1 {
            &[0, 1]
        } else {
            &[0]
        };
        for &dx in x_edges {
            for &dz in z_edges {
                self.dirty_sections.insert(SectionKey::new(
                    base.cx + dx,
                    base.cz + dz,
                    base.sy,
                ));
            }
        }
    }

    /// Libère le **mesh CPU** d'un chunk après son upload GPU.
    ///
    /// La révision de mesh n'est **pas** touchée : le renderer continue de
    /// considérer ses buffers GPU à jour (`sync_chunk_meshes` ne ré-uploade
    /// pas), et la clé reste dans `meshes` avec la valeur `None` — sinon
    /// `chunks_without_mesh` redemanderait un maillage déjà rendu, en boucle.
    ///
    /// Aucune borne de rétention n'est nécessaire : le mesh CPU d'une révision
    /// donnée n'est **jamais** réutilisé après l'upload (tout nouvel upload
    /// provient d'une nouvelle révision, `store_mesh`). Le conserver ne ferait
    /// que doubler la mémoire d'un mesh déjà présent côté GPU (iGPU : même RAM).
    /// Un chunk dont le mesh manquerait à nouveau est re-maillé à la demande
    /// par l'`AsyncMesher` (cf. `Renderer::sync_chunk_meshes` →
    /// `ChunkSync::needs_mesh` → [`World::prepare_remesh`]).
    ///
    /// Variante sans contrôle de révision : voir
    /// [`World::release_cpu_mesh_if_revision`] pour le chemin d'upload (le mesh
    /// d'une révision plus récente, pas encore uploadée, doit être conservé).
    pub fn release_cpu_mesh(&mut self, key: ChunkKey) {
        let mut released_bytes = 0usize;
        if let Some(arc) = self.meshes.get(&key) {
            if let Ok(mut slot) = arc.lock() {
                if let Some(mesh) = slot.as_ref() {
                    released_bytes = mesh.byte_size();
                }
                *slot = None;
            }
        }
        self.cpu_mesh_bytes_released += released_bytes as u64;
    }

    /// Octets de meshes CPU libérés depuis la création du monde (diagnostic
    /// mémoire : ~380 Ko/chunk sur du terrain réel, cf. `GreedyMesh::byte_size`).
    pub fn cpu_mesh_bytes_released(&self) -> u64 {
        self.cpu_mesh_bytes_released
    }

    /// Comme [`World::release_cpu_mesh`], mais ne libère que si la **révision
    /// courante** du chunk est `revision` (celle effectivement uploadée) : un
    /// mesh stocké entre-temps (édition re-maillée avant la libération) est
    /// conservé, il n'a pas encore de buffers GPU.
    pub fn release_cpu_mesh_if_revision(&mut self, key: ChunkKey, revision: u64) {
        if self.mesh_revisions.get(&key).copied() != Some(revision) {
            return;
        }
        self.release_cpu_mesh(key);
    }

    /// Prépare le **re-maillage** d'un chunk dont le mesh CPU a été libéré
    /// (clé signalée par `ChunkSync::needs_mesh`) : le drapeau `dirty` est
    /// nécessaire pour que le coordinateur de l'`AsyncMesher` accepte la
    /// requête (un chunk propre est ignoré). Renvoie `true` si le chunk est
    /// chargé — l'appelant envoie alors `AsyncMesher::request_mesh(key)`.
    pub fn prepare_remesh(&mut self, key: ChunkKey) -> bool {
        match self.chunks.get(&key).cloned() {
            Some(arc) => match arc.lock() {
                Ok(mut chunk) => {
                    chunk.dirty = true;
                    true
                }
                Err(_) => false,
            },
            None => false,
        }
    }

    /// Somme des sommets des **meshes CPU** actuellement conservés (0 quand
    /// tous les chunks uploadés ont libéré leur mesh — diagnostic/tests).
    pub fn cpu_mesh_vertex_count(&self) -> usize {
        let mut total = 0usize;
        for arc in self.meshes.values().chain(self.section_meshes.values()) {
            if let Ok(slot) = arc.lock() {
                if let Some(mesh) = slot.as_ref() {
                    total += mesh.vertex_count;
                }
            }
        }
        total
    }

    /// Révision LOD agrégée d'une colonne (O(1) : [`Self::lod_revisions`]).
    /// Change à chaque ajout/modification/suppression de mesh de section ou
    /// de mesh de colonne ; sert à invalider les buffers GPU de
    /// `render::lod_render` après une édition/re-maillage.
    pub fn lod_column_revision(&self, key: ChunkKey) -> u64 {
        self.lod_revisions.get(&key).copied().unwrap_or(0)
    }

    /// Récupère le mesh d'un chunk (pour le rendu)
    pub fn get_mesh(&self, chunk_x: i32, chunk_z: i32) -> Option<Arc<Mutex<Option<GreedyMesh>>>> {
        self.meshes.get(&(chunk_x, chunk_z)).cloned()
    }

    /// Itère sur tous les chunks chargés avec leurs meshes
    pub fn for_each_loaded_chunk<F>(&self, mut f: F)
    where
        F: FnMut(ChunkKey, &Chunk, Option<&GreedyMesh>),
    {
        // Collect keys first to avoid borrow issues
        let keys: Vec<ChunkKey> = self.chunks.keys().cloned().collect();
        for key in keys {
            if let (Some(chunk_arc), Some(mesh_arc)) =
                (self.chunks.get(&key), self.meshes.get(&key))
            {
                if let (Ok(chunk), Ok(mesh_guard)) = (chunk_arc.lock(), mesh_arc.lock()) {
                    f(key, &chunk, mesh_guard.as_ref());
                }
            }
        }
    }

    /// Compte les chunks chargés
    pub fn loaded_chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Liste des chunks **dans la distance de rendu** qui n'ont pas encore de
    /// mesh GPU (à demander au mesher). Les chunks de la marge de streaming
    /// (préchargés au-delà de `render_distance`) sont exclus : ils ne doivent
    /// pas être maillés tant que le joueur ne s'en approche pas.
    pub fn chunks_without_mesh(&self) -> Vec<ChunkKey> {
        let radius = self.render_distance;
        self.chunks
            .keys()
            .filter(|&&(cx, cz)| {
                let in_view = self.last_center.is_none_or(|(ccx, ccz)| {
                    (cx - ccx).abs() <= radius && (cz - ccz).abs() <= radius
                });
                in_view && !self.meshes.contains_key(&(cx, cz))
            })
            .copied()
            .collect()
    }

    /// Vrai s'il reste du travail de streaming autour de `center` : un chunk
    /// manquant dans la distance de rendu, ou un chunk chargé sans mesh.
    ///
    /// Utilisé par le fast path de [`World::update_around_player`] : aucun
    /// verrou de chunk n'est pris, seuls les index sont parcourus.
    fn has_pending_streaming(&self, center: ChunkKey) -> bool {
        let r = self.render_distance;
        let sr = r + self.stream_margin;
        // Un seul parcours du carré de streaming : chunk manquant dans la
        // marge, ou chunk chargé dans la distance de rendu sans mesh demandé.
        // Avant, un second balayage parcourait **toutes** les clés chargées
        // (`chunks.keys()`, O(N)) à chaque frame en jeu.
        for cx in (center.0 - sr)..=(center.0 + sr) {
            let in_x = (cx - center.0).abs() <= r;
            for cz in (center.1 - sr)..=(center.1 + sr) {
                let key = (cx, cz);
                if !self.chunks.contains_key(&key) {
                    return true;
                }
                if in_x && (cz - center.1).abs() <= r {
                    if !self.meshed_chunks.contains(&key)
                        && !self.meshes.contains_key(&key)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Tâche de maillage asynchrone : thread coordinateur + pool rayon.
///
/// Un seul thread coordinateur consomme les requêtes du canal `mpsc`, draine
/// tout ce qui est immédiatement disponible en un lot dédupliqué, élargit le
/// lot aux voisins sales (8-voisinage : un chunk fraîchement chargé ou une
/// édition de bordure/coin invalide leur mesh), puis maille en parallèle
/// (`par_iter`) sur le pool global rayon.
///
/// Le verrou du `World` n'est JAMAIS tenu pendant le maillage : il n'est pris
/// que brièvement pour récupérer les `Arc<Mutex<Chunk>>`, lire la révision
/// d'édition et copier les bordures des 4 voisins de chaque chunk (un verrou
/// de chunk à la fois, jamais deux simultanément → pas d'interblocage entre
/// les maillages parallèles de chunks adjacents). Chaque job verrouille ensuite
/// uniquement son propre chunk.
/// Requête de maillage : une section précise, ou une colonne entière
/// (compatibilité / nouveaux chunks).
pub enum MeshRequest {
    Section(SectionKey),
    Column(ChunkKey),
}

impl From<SectionKey> for MeshRequest {
    fn from(value: SectionKey) -> Self {
        Self::Section(value)
    }
}

impl From<ChunkKey> for MeshRequest {
    fn from(value: ChunkKey) -> Self {
        Self::Column(value)
    }
}

pub struct AsyncMesher {
    // Channel pour envoyer des chunks à mesher
    sender: std::sync::mpsc::Sender<SectionKey>,
    // Channel pour recevoir les meshes finis
    receiver: std::sync::mpsc::Receiver<(SectionKey, GreedyMesh)>,
    // Clés demandées mais pas encore prises en charge par le coordinateur
    // (déduplication : une clé déjà en attente n'est pas renvoyée une 2e fois)
    pending: Arc<Mutex<SectionSet>>,
    // Nombre de chunks du lot en cours de maillage
    active: Arc<AtomicUsize>,
    // Nombre de chunks effectivement maillés depuis la création
    meshed: Arc<AtomicU64>,
}

impl AsyncMesher {
    pub fn new(world: Arc<Mutex<World>>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<SectionKey>();
        let (result_tx, result_rx) = std::sync::mpsc::channel::<(SectionKey, GreedyMesh)>();

        let pending: Arc<Mutex<SectionSet>> = Arc::new(Mutex::new(SectionSet::default()));
        let active = Arc::new(AtomicUsize::new(0));
        let meshed = Arc::new(AtomicU64::new(0));

        // La graine du monde est (re)publiée pour les teintes de biome du
        // maillage asynchrone (au cas où le monde n'a pas été créé par
        // `World::with_seed`, ex. rechargement de sauvegarde).
        if let Ok(w) = world.lock() {
            crate::world::mesher::set_world_seed(w.generator.seed() as u64);
        }

        let pending_worker = pending.clone();
        let active_worker = active.clone();
        let meshed_worker = meshed.clone();

        // Thread coordinateur
        thread::spawn(move || {
            // Pool de bordures recyclées d'un lot au suivant : les tableaux
            // `Box<[_]>` d'une colonne remaillée à la même fenêtre verticale
            // sont réutilisés sans allocation (12 tableaux par colonne).
            let mut nb_pool: Vec<NeighborBorders> = Vec::new();
            // 1re requête bloquante, puis on draine tout ce qui est disponible.
            while let Ok(first) = rx.recv() {
                // Lot dédupliqué : une clé retirée de `pending` redevient
                // demandable (éditions pendant le maillage).
                let mut batch: Vec<SectionKey> = Vec::new();
                {
                    let mut pending = match pending_worker.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    let mut seen: SectionSet = SectionSet::default();
                    for key in std::iter::once(first).chain(rx.try_iter()) {
                        if pending.remove(&key) && seen.insert(key) {
                            batch.push(key);
                        }
                    }
                }
                if batch.is_empty() {
                    continue;
                }
                let batch_len = batch.len();
                active_worker.fetch_add(batch_len, Ordering::Relaxed);

                // Verrou bref sur le World : récupérer les Arc<Mutex<Chunk>>
                // et copier les bordures. Les jobs sont groupés par colonne :
                // une seule prise de verrou de chunk par colonne et les
                // sections d'une même fenêtre de runs sont maillées en un seul
                // balayage de 64 blocs.
                //
                // Fenêtre verticale couvrant les sections demandées d'une
                // colonne : pour un lot d'éditions (1 à 3 sections voisines),
                // copier la colonne entière (384 lignes × 4 voisins) est
                // inutile, seul le maillage de la bande de runs (±1 couche)
                // lira ces bordures.
                let mut job_groups: Vec<(ChunkKey, Arc<Mutex<Chunk>>, Vec<SectionKey>)> =
                    Vec::new();
                let mut job_count = 0usize;
                let mut jobs: Vec<(
                    ChunkKey,
                    Arc<Mutex<Chunk>>,
                    NeighborBorders,
                    Vec<SectionKey>,
                    crate::world::mesher::JavaBiomeNeighborhood,
                )> = Vec::new();
                {
                    let mut world_lock = match world.lock() {
                        Ok(w) => w,
                        Err(_) => break,
                    };
                    let mut included: SectionSet = SectionSet::default();
                    let mut group_of: ChunkValueMap<usize> = ChunkValueMap::default();
                    for key in &batch {
                        let chunk_key = key.chunk_key();
                        if let Some(arc) = world_lock.chunks.get(&chunk_key).cloned() {
                            if included.insert(*key) {
                                job_count += 1;
                                if let Some(&idx) = group_of.get(&chunk_key) {
                                    job_groups[idx].2.push(*key);
                                } else {
                                    group_of.insert(chunk_key, job_groups.len());
                                    job_groups.push((chunk_key, arc, vec![*key]));
                                }
                            }
                        }
                    }
                    // Les bordures ne sont copiées qu'une fois par colonne et
                    // limitées à la fenêtre verticale des sections demandées.
                    jobs.reserve(job_groups.len());
                    for (chunk_key, arc, keys) in job_groups {
                        let (y0, y1) =
                            World::mesh_border_window(keys.iter().map(|k| k.sy));
                        let mut nb = nb_pool
                            .pop()
                            .unwrap_or_else(|| NeighborBorders::full_window(y0, y1 - y0));
                        world_lock.neighbor_borders_window_into(
                            chunk_key, y0, y1, &mut nb,
                        );
                        let java_nb = world_lock.java_biome_neighborhood(chunk_key);
                        jobs.push((chunk_key, arc, nb, keys, java_nb));
                    }
                }
                // Le lot effectif peut différer du lot demandé : chunks déchargés
                // et/ou voisins sales ajoutés. `active` doit refléter le travail réel.
                if job_count >= batch_len {
                    active_worker.fetch_add(job_count - batch_len, Ordering::Relaxed);
                } else {
                    active_worker.fetch_sub(batch_len - job_count, Ordering::Relaxed);
                }

                // Maillage parallèle HORS verrou du World. Les bordures de chaque
                // colonne ont été copiées AVANT de verrouiller le chunk principal
                // (jamais deux verrous de chunk tenus à la fois).
                let recycled: Vec<NeighborBorders> = jobs.into_par_iter().map(|(_, chunk_arc, nb, keys, java_nb)| {
                    // Pas d'invalidation globale sur `edit_revision` : une
                    // édition salit déjà précisément les sections concernées
                    // (chunk édité + voisins de bord, fenêtre de run comprise)
                    // et le thread principal les redemande. Rejeter **tout** un
                    // lot dès qu'une édition survenait ailleurs provoquait une
                    // famine : les gros lots étaient intégralement jetés puis
                    // reconstruits à chaque tick. Un mesh légèrement périmé est
                    // remplacé par le re-maillage déjà programmé.
                    if let Ok(mut chunk) = chunk_arc.lock() {
                        // Regroupe les sections demandées par fenêtre de runs.
                        let mut windows: HashMap<usize, Vec<usize>> = HashMap::new();
                        for (i, key) in keys.iter().enumerate() {
                            let first = (key.sy as usize
                                / crate::world::mesher::RUN_SECTIONS)
                                * crate::world::mesher::RUN_SECTIONS;
                            windows.entry(first).or_default().push(i);
                        }
                        let mut meshes: Vec<Option<GreedyMesh>> =
                            (0..keys.len()).map(|_| None).collect();
                        // Une seule instance de teintes de biome par colonne,
                        // partagée entre toutes ses fenêtres de runs (et les
                        // sections isolées d'une même édition groupée).
                        let tints = crate::world::mesher::ChunkBiomeTints::with_java_neighborhood(
                            &chunk,
                            crate::world::mesher::world_seed().map(|s| s as i64),
                            java_nb,
                        );
                        for (first, indices) in windows {
                            if indices.len() == 1 {
                                let key = &keys[indices[0]];
                                meshes[indices[0]] = Some(
                                    GreedyMesher::mesh_section_with_borders_and_tints(
                                        &chunk, &nb, key.sy, &tints,
                                    ),
                                );
                            } else {
                                let requested: Vec<u8> =
                                    indices.iter().map(|&i| keys[i].sy).collect();
                                for (sy, mesh) in
                                    GreedyMesher::mesh_window_with_borders_and_tints(
                                        &chunk, &nb, first, &tints,
                                    )
                                {
                                    if let Some(pos) =
                                        requested.iter().position(|&r| r == sy)
                                    {
                                        meshes[indices[pos]] = Some(mesh);
                                    }
                                }
                            }
                        }
                        chunk.dirty = false;
                        for (key, mesh) in keys.iter().zip(meshes.into_iter()) {
                            if let Some(mesh) = mesh {
                                if result_tx.send((*key, mesh)).is_ok() {
                                    meshed_worker.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                    active_worker.fetch_sub(keys.len(), Ordering::Relaxed);
                    nb
                }).collect();
                nb_pool.extend(recycled);
            }
        });

        Self {
            sender: tx,
            receiver: result_rx,
            pending,
            active,
            meshed,
        }
    }

    /// Demande le maillage d'une section. Si la clé est déjà en attente, la
    /// demande est ignorée (déduplication).
    pub fn request_mesh(&self, key: impl Into<MeshRequest>) {
        match key.into() {
            MeshRequest::Section(key) => self.request_one_section(key),
            // Les éditions de blocs passent par `dirty_sections` et les
            // nouveaux chunks par `sections_without_mesh` : un appel de colonne
            // historique ne doit plus remailler 24 sections.
            MeshRequest::Column(_) => {}
        }
    }

    fn request_one_section(&self, key: SectionKey) {
        let inserted = self.pending.lock().unwrap().insert(key);
        if inserted && self.sender.send(key).is_err() {
            self.pending.lock().unwrap().remove(&key);
        }
    }

    /// Récupère les meshes terminés (non-bloquant). Retourne le nombre récupéré.
    pub fn collect_finished(&self, world: &mut World) -> usize {
        self.collect_finished_limited(world, usize::MAX)
    }

    /// Variante bornée de [`AsyncMesher::collect_finished`] : le thread de
    /// rendu ne stocke qu'un lot par frame, le reliquat reste dans le canal
    /// (aucune perte). Sans borne, une rafale de plusieurs centaines de
    /// sections était stockée sous le verrou du monde d'un coup.
    pub fn collect_finished_limited(&self, world: &mut World, max: usize) -> usize {
        let mut count = 0;
        while count < max {
            let Ok((key, mesh)) = self.receiver.try_recv() else {
                break;
            };
            world.store_section_mesh(key, mesh);
            // Le drapeau `dirty` a déjà été levé par le worker juste après le
            // maillage ; ne pas le relire ici, sinon un edit survenu entre le
            // maillage et la collecte serait perdu.
            count += 1;
        }
        count
    }

    /// Nombre de chunks effectivement maillés depuis la création du mesher.
    pub fn meshed_count(&self) -> u64 {
        self.meshed.load(Ordering::Relaxed)
    }

    /// Nombre de clés « en vol » : en attente de traitement + en cours de maillage.
    pub fn in_flight(&self) -> usize {
        self.pending.lock().unwrap().len() + self.active.load(Ordering::Relaxed)
    }
}

/// Résultat d'une décoration exécutée hors frame.
pub struct DecorationResult {
    pub key: ChunkKey,
    /// Chunks dont les blocs ont été modifiés par les features (région 3×3).
    pub written: Vec<ChunkKey>,
    /// `false` si la région a été déchargée avant l'exécution.
    pub completed: bool,
}

/// Décoration asynchrone des chunks streamés.
///
/// La décoration Vanilla (features + heightmaps) coûte 8–40 ms par chunk :
/// exécutée sur le thread principal, elle cassait la frame à chaque nouveau
/// chunk et faisait tomber le jeu à ~30 FPS en déplacement. Ici un worker
/// dédié prend les clés préparées par [`World::take_decorate_ready`], copie les
/// 9 `Arc<Mutex<Chunk>>` sous verrou bref, exécute les features **hors** du
/// verrou du monde, puis rend `(clé, chunks écrits)` au thread principal.
pub struct AsyncDecorator {
    sender: std::sync::mpsc::Sender<ChunkKey>,
    receiver: std::sync::mpsc::Receiver<DecorationResult>,
}

impl AsyncDecorator {
    pub fn new(world: Arc<Mutex<World>>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<ChunkKey>();
        let (result_tx, result_rx) = std::sync::mpsc::channel::<DecorationResult>();

        thread::spawn(move || {
            // Un générateur worldgen par thread (cache thread-local) ; il est
            // chargé au premier chunk puis réutilisé.
            while let Ok(first) = rx.recv() {
                let mut keys = vec![first];
                keys.extend(rx.try_iter());
                for key in keys {
                    let result = Self::decorate_one(&world, key);
                    if result_tx.send(result).is_err() {
                        return;
                    }
                }
            }
        });

        Self {
            sender: tx,
            receiver: result_rx,
        }
    }

    /// Envoie un chunk prêt à décorer (déjà marqué en vol par le monde).
    pub fn request(&self, key: ChunkKey) {
        let _ = self.sender.send(key);
    }

    /// Résultats terminés (non-bloquant).
    pub fn collect_finished(&self) -> Vec<DecorationResult> {
        self.receiver.try_iter().collect()
    }

    fn decorate_one(world: &Arc<Mutex<World>>, key: ChunkKey) -> DecorationResult {
        let mut arcs: Vec<Arc<Mutex<Chunk>>> = Vec::with_capacity(9);
        let mut keys = [(0, 0); 9];
        let (seed, dimension, mask) = {
            let world = match world.lock() {
                Ok(w) => w,
                Err(_) => {
                    return DecorationResult {
                        key,
                        written: Vec::new(),
                        completed: false,
                    }
                }
            };
            if !world.chunks.contains_key(&key) || world.decorated.contains(&key) {
                return DecorationResult {
                    key,
                    written: Vec::new(),
                    completed: false,
                };
            }
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let nk = (key.0 + dx, key.1 + dz);
                    let Some(arc) = world.chunks.get(&nk).cloned() else {
                        return DecorationResult {
                            key,
                            written: Vec::new(),
                            completed: false,
                        };
                    };
                    keys[((dx + 1) + (dz + 1) * 3) as usize] = nk;
                    arcs.push(arc);
                }
            }
            let mask = world
                .carving_masks
                .get(&key)
                .cloned()
                .unwrap_or_else(|| {
                    crate::world::gen::carver::CarvingMask::new(world.dimension.min_y(), 384)
                });
            (world.generator.seed(), world.dimension, mask)
        };

        let Some(generator) = crate::world::gen::world_gen_rc_dim(seed, dimension) else {
            return DecorationResult {
                key,
                written: Vec::new(),
                completed: false,
            };
        };
        // 9 verrous de chunk : aucun autre code ne les tient simultanément en
        // attendant le verrou du monde (le thread principal et l'AsyncMesher
        // ne verrouillent qu'un chunk à la fois) → pas d'interblocage.
        let guards: Vec<std::sync::MutexGuard<'_, Chunk>> =
            arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = crate::world::gen::feature::WorldGenRegion::new(
            guards,
            keys,
            key,
            &generator,
            &mask,
        );
        let _ = crate::world::gen::decorate_worldgen_chunk_dim(
            &mut region,
            seed,
            dimension,
            key,
        );
        let written = region.written_chunks();
        DecorationResult {
            key,
            written,
            completed: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        BLOCK_AIR, BLOCK_DIRT, BLOCK_GLASS, BLOCK_GRASS_BLOCK, BLOCK_GRASS_PLANT, BLOCK_OAK_SLAB,
        BLOCK_OAK_STAIRS, BLOCK_STONE, BLOCK_WATER,
    };
    use std::time::{Duration, Instant};

    /// La graine Java 64 bits ne doit pas être tronquée en 32 bits.
    #[test]
    fn seed_java_64_bits_est_conservee() {
        let seed = 2_283_676_330_622_849_061i64;
        let world = World::with_seed_i64(seed);
        assert_eq!(world.generator.seed(), seed);
        // L'ancien chemin u32 (tests) reste disponible.
        assert_eq!(World::with_seed(42).generator.seed(), 42);
    }

    /// `neighbor_borders` copie la bonne colonne/ligne de chacun des 4 voisins
    /// (index `z * CHUNK_SIZE_Y + y` pour les colonnes, `x * CHUNK_SIZE_Y + y`
    /// pour les lignes) et renvoie `None` quand le voisin n'est pas chargé.
    #[test]
    fn neighbor_borders_copie_les_4_bords() {
        let mut world = World::with_seed(1);
        for key in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            world.get_or_create_chunk(key.0, key.1);
        }
        // Marqueurs distinctifs à y=300 (toujours de l'air généré).
        world.chunks[&(1, 0)]
            .lock()
            .unwrap()
            .set_block(0, 300, 7, BLOCK_GLASS);
        world.chunks[&(-1, 0)]
            .lock()
            .unwrap()
            .set_block(15, 301, 7, BLOCK_STONE);
        world.chunks[&(0, 1)]
            .lock()
            .unwrap()
            .set_block(3, 302, 0, BLOCK_WATER);
        world.chunks[&(0, -1)]
            .lock()
            .unwrap()
            .set_block(4, 303, 15, BLOCK_DIRT);

        let nb = world.neighbor_borders((0, 0));
        let pos_x = nb.pos_x.as_ref().expect("voisin +X chargé");
        assert_eq!(pos_x[7 * CHUNK_SIZE_Y + 300], BLOCK_GLASS);
        assert_eq!(
            pos_x[7 * CHUNK_SIZE_Y + 299],
            BLOCK_AIR,
            "même colonne, autre y"
        );
        let neg_x = nb.neg_x.as_ref().expect("voisin -X chargé");
        assert_eq!(neg_x[7 * CHUNK_SIZE_Y + 301], BLOCK_STONE);
        let pos_z = nb.pos_z.as_ref().expect("voisin +Z chargé");
        assert_eq!(pos_z[3 * CHUNK_SIZE_Y + 302], BLOCK_WATER);
        let neg_z = nb.neg_z.as_ref().expect("voisin -Z chargé");
        assert_eq!(neg_z[4 * CHUNK_SIZE_Y + 303], BLOCK_DIRT);

        // Voisin non chargé → None (traité comme air par le mesher).
        let vide = world.neighbor_borders((9, 9));
        assert!(vide.neg_x.is_none());
        assert!(vide.pos_x.is_none());
        assert!(vide.neg_z.is_none());
        assert!(vide.pos_z.is_none());
        assert!(vide.pos_x_light.is_none(), "pas de lumière sans voisin");
    }

    /// Les bordures copient aussi la **lumière** : une torche du chunk voisin
    /// La fenêtre partielle (`neighbor_borders_band`) contient exactement les
    /// mêmes blocs/lumière que la copie complète sur la fenêtre de runs ±1, et
    /// laisse le reste à zéro (le maillage d'une section n'en dépend pas).
    #[test]
    fn neighbor_borders_band_egale_la_fenetre_du_complet() {
        use crate::world::block::default_state;
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(19);
        let states = [0u16, default_state(1), default_state(8), default_state(9), default_state(12)];
        for cx in -1..=1 {
            for cz in -1..=1 {
                let arc = Arc::new(Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    for y in 0..384 {
                        for z in 0..16 {
                            for x in 0..16 {
                                let st = states[(x + z * 3 + y * 5 + cx.rem_euclid(3) as usize
                                    + cz.rem_euclid(3) as usize * 7) % states.len()];
                                c.set_state(x, y, z, st);
                                c.set_light(x, y, z, ((x * 7 + y * 13 + z * 3) & 0xFF) as u8);
                            }
                        }
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        let full = world.neighbor_borders_raw((0, 0));
        let pairs = [
            (&full.neg_x, &full.neg_x_light),
            (&full.pos_x, &full.pos_x_light),
            (&full.neg_z, &full.neg_z_light),
            (&full.pos_z, &full.pos_z_light),
        ];
        assert!(pairs.iter().all(|(b, l)| b.is_some() && l.is_some()));
        for sy in 0..crate::world::world::SECTION_COUNT as u8 {
            let band = world.neighbor_borders_band((0, 0), sy);
            let first = (sy as usize / crate::world::mesher::RUN_SECTIONS)
                * crate::world::mesher::RUN_SECTIONS
                * SECTION_SIZE;
            let end = (((sy as usize / crate::world::mesher::RUN_SECTIONS) + 1)
                * crate::world::mesher::RUN_SECTIONS
                * SECTION_SIZE)
                .min(CHUNK_SIZE_Y);
            let y0 = first.saturating_sub(1);
            let y1 = (end + 1).min(CHUNK_SIZE_Y);
            let b_pairs = [
                (&band.neg_x, &band.neg_x_light),
                (&band.pos_x, &band.pos_x_light),
                (&band.neg_z, &band.neg_z_light),
                (&band.pos_z, &band.pos_z_light),
            ];
            let rows = y1 - y0;
            assert_eq!(band.y0, y0, "début de fenêtre sy={sy}");
            assert_eq!(band.rows, rows, "hauteur de fenêtre sy={sy}");
            assert_eq!(full.y0, 0);
            assert_eq!(full.rows, CHUNK_SIZE_Y);
            for ((fb, fl), (bb, bl)) in pairs.iter().zip(b_pairs.iter()) {
                let fb = fb.as_ref().unwrap();
                let fl = fl.as_ref().unwrap();
                let bb = bb.as_ref().unwrap();
                let bl = bl.as_ref().unwrap();
                assert_eq!(bb.len(), 16 * rows, "tableau compact blocs sy={sy}");
                assert_eq!(bl.len(), 16 * rows, "tableau compact lumière sy={sy}");
                for y in y0..y1 {
                    for t in 0..16 {
                        let full_idx = t * CHUNK_SIZE_Y + y;
                        let band_idx = band.cell_index(t, y).expect("index dans la bande");
                        assert_eq!(band_idx, t * rows + (y - y0));
                        assert_eq!(bb[band_idx], fb[full_idx], "bloc sy={sy} y={y} t={t}");
                        assert_eq!(bl[band_idx], fl[full_idx], "lumière sy={sy} y={y} t={t}");
                    }
                }
                assert!(band.cell_index(0, y0.wrapping_sub(1)).is_none());
                assert!(band.cell_index(0, y1).is_none());
            }
        }
    }

    /// La copie dans une structure réutilisée (`*_into`) donne exactement les
    /// mêmes tableaux que la copie allouante, y compris après un changement de
    /// fenêtre verticale (réallocation ciblée) et avec un voisin absent puis
    /// rechargé.
    #[test]
    fn neighbor_borders_into_identiques_et_reutilises() {
        use crate::world::block::default_state;
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(23);
        let states = [0u16, default_state(1), default_state(8), default_state(9)];
        for cx in -1..=1 {
            for cz in -1..=1 {
                let arc = Arc::new(Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    for y in 0..CHUNK_SIZE_Y {
                        for z in 0..16 {
                            for x in 0..16 {
                                let st = states[(x + z * 3 + y * 7 + cx.rem_euclid(3) as usize
                                    + cz.rem_euclid(3) as usize * 5) % states.len()];
                                c.set_state(x, y, z, st);
                                c.set_light(x, y, z, ((x * 5 + y * 11 + z * 13) & 0x37) as u8);
                            }
                        }
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        let assert_same = |a: &NeighborBorders, b: &NeighborBorders, label: &str| {
            assert_eq!(a.y0, b.y0, "y0 {label}");
            assert_eq!(a.rows, b.rows, "rows {label}");
            let pairs = [
                (&a.neg_x, &b.neg_x, "neg_x"),
                (&a.pos_x, &b.pos_x, "pos_x"),
                (&a.neg_z, &b.neg_z, "neg_z"),
                (&a.pos_z, &b.pos_z, "pos_z"),
                (&a.neg_x_state, &b.neg_x_state, "neg_x_state"),
                (&a.pos_x_state, &b.pos_x_state, "pos_x_state"),
                (&a.neg_z_state, &b.neg_z_state, "neg_z_state"),
                (&a.pos_z_state, &b.pos_z_state, "pos_z_state"),
            ];
            for (x, y, name) in pairs {
                assert_eq!(x, y, "blocs {label} {name}");
            }
            let lights = [
                (&a.neg_x_light, &b.neg_x_light),
                (&a.pos_x_light, &b.pos_x_light),
                (&a.neg_z_light, &b.neg_z_light),
                (&a.pos_z_light, &b.pos_z_light),
            ];
            for (x, y) in lights {
                assert_eq!(x, y, "lumière {label}");
            }
        };

        let mut reused = NeighborBorders::full_window(0, CHUNK_SIZE_Y);
        let mut band_fills = 0usize;
        for (y0, y1) in [(0usize, CHUNK_SIZE_Y), (63, 129), (191, 257), (63, 129)] {
            let fresh = world.neighbor_borders_range((0, 0), y0, y1);
            let before = reused.neg_x.as_ref().map(|b| b.as_ptr());
            world.neighbor_borders_range_into((0, 0), y0, y1, &mut reused);
            assert_same(&fresh, &reused, &format!("fenêtre {y0}..{y1}"));
            if y0 == 63 && y1 == 129 {
                band_fills += 1;
                if band_fills == 2 {
                    // Même taille de fenêtre (66 lignes) → tampon réutilisé.
                    assert_eq!(before, reused.neg_x.as_ref().map(|b| b.as_ptr()));
                }
            }
        }
        // Voisin absent → None ; rechargé → re-rempli sans changement d'API.
        let saved = world.chunks.remove(&(1, 0));
        world.neighbor_borders_range_into((0, 0), 63, 129, &mut reused);
        assert!(reused.pos_x.is_none());
        assert!(reused.pos_x_state.is_none());
        assert!(reused.pos_x_light.is_none());
        let fresh_missing = world.neighbor_borders_range((0, 0), 63, 129);
        assert_same(&fresh_missing, &reused, "voisin absent");
        world.chunks.insert((1, 0), saved.unwrap());
        world.neighbor_borders_range_into((0, 0), 63, 129, &mut reused);
        let fresh_back = world.neighbor_borders_range((0, 0), 63, 129);
        assert_same(&fresh_back, &reused, "voisin rechargé");
        assert!(reused.pos_x.is_some());
    }

    /// éclaire la colonne frontalière (le mesher éclaire les faces de bordure).
    #[test]
    fn neighbor_borders_copient_la_lumiere() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
        use crate::world::chunk::BLOCK_TORCH;

        let mut world = World::with_seed(11);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        world.flush_light();
        // Torche en (16, 200, 8) — chunk (1, 0), colonne x=0, **au-dessus du
        // sol** (skylight 15) et à 1 bloc de la jointure.
        world.set_block_world(16, 200, 8, BLOCK_TORCH);

        let nb = world.neighbor_borders((0, 0));
        let light = nb.pos_x_light.as_ref().expect("voisin +X chargé");
        let at = |y: usize, z: usize| light[z * CHUNK_SIZE_Y + y];
        assert_eq!(at(200, 8) >> 4, 15, "skylight conservé");
        assert_eq!(at(200, 8) & 0x0F, 14, "blocklight de la torche");
        assert_eq!(at(200, 9) & 0x0F, 13, "atténuation 1");
        assert_eq!(at(200 - 14, 8) & 0x0F, 0, "rayon 14 (axe Y)");

        // La même information est vue par le mesher du chunk (0, 0) sur sa
        // colonne x=15 (côté +X).
        let chunk = world.chunks[&(0, 0)].lock().unwrap();
        let ctx = crate::world::mesher::MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0; 3],
        };
        assert_eq!(ctx.light(16, 200, 8) & 0x0F, 14, "voisin via MeshCtx");
        assert_eq!(ctx.light(16, 200, 9) & 0x0F, 13);
        assert_eq!(ctx.light(16, 200, 8) >> 4, 15);
        assert_eq!(ctx.light(-1, 50, 8), crate::world::chunk::light::FULL_SKY);
    }

    /// **Mesher** : la lumière par sommet distingue une grotte (noire) d'une
    /// zone éclairée par une torche, et les faces voisines d'un bloc émissif
    /// sont vues en pleine luminosité (Vanilla `getLightColor`).
    #[test]
    fn mesher_sombre_vs_eclaire() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
        use crate::world::chunk::{Face, BLOCK_STONE, BLOCK_TORCH};

        let mut world = World::with_seed(12);
        let arc = world.get_or_create_chunk(0, 0);
        {
            let mut chunk = arc.lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(x, 100, z, BLOCK_STONE); // sol
                    chunk.set_block(x, 110, z, BLOCK_STONE); // plafond → grotte
                }
            }
            // Murs d'enceinte : sans eux, la lumière du ciel entre par les
            // côtés du chunk de test (chunk isolé) et la « grotte » n'est pas
            // réellement fermée.
            for y in 100..=111 {
                for x in 0..CHUNK_SIZE_X {
                    chunk.set_block(x, y, 0, BLOCK_STONE);
                    chunk.set_block(x, y, CHUNK_SIZE_Z - 1, BLOCK_STONE);
                }
                for z in 0..CHUNK_SIZE_Z {
                    chunk.set_block(0, y, z, BLOCK_STONE);
                    chunk.set_block(CHUNK_SIZE_X - 1, y, z, BLOCK_STONE);
                }
            }
            // Creuser l'intérieur : le terrain généré est solide à cette
            // profondeur, sinon la « grotte » n'existe pas (pas de faces).
            for y in 101..110 {
                for x in 1..CHUNK_SIZE_X - 1 {
                    for z in 1..CHUNK_SIZE_Z - 1 {
                        chunk.set_block(x, y, z, crate::world::chunk::BLOCK_AIR);
                    }
                }
            }
        }
        world.flush_light();

        let floor_top = 101.0;
        let up_lights = |mesh: &GreedyMesh| -> Vec<u8> {
            mesh.opaque_vertices
                .iter()
                .filter(|v| {
                    v.face_id() == Face::Up as u8
                        && v.block_id() == BLOCK_STONE
                        // Uniquement le **sol intérieur** de la grotte : le
                        // dessus du plafond et des murs est exposé au ciel.
                        // (positions du mesh en coordonnées **monde**)
                        && (v.world_position(mesh.origin)[1] - floor_top).abs() < 0.01
                })
                .map(|v| v.light())
                .collect()
        };

        let mesh_sombre = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_chunk(&chunk)
        };
        let sombre = up_lights(&mesh_sombre);
        assert!(!sombre.is_empty(), "le sol de la grotte produit des faces");
        assert!(
            sombre.iter().all(|&l| l == 0),
            "grotte non éclairée : lumière nulle ({:?})",
            &sombre[..4.min(sombre.len())]
        );

        // Torche posée dans la grotte (mise à jour incrémentale) : les faces
        // proches s'éclairent.
        world.set_block_world(8, 101, 8, BLOCK_TORCH);
        let mesh_eclaire = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_chunk(&chunk)
        };
        let eclaire = up_lights(&mesh_eclaire);
        assert!(
            eclaire.iter().filter(|&&l| l > 0).count() > 0,
            "la torche doit éclairer des sommets du sol"
        );
        assert!(
            eclaire.iter().any(|&l| l & 0x0F >= 12),
            "un sommet proche de la torche doit être très éclairé ({:?})",
            eclaire.iter().map(|l| l & 0x0F).max()
        );
        // Les sommets éloignés restent sombres.
        assert!(eclaire.iter().any(|&l| l & 0x0F == 0));
    }

    /// Une édition sur un bord (ou un coin) de chunk marque les voisins sales :
    /// leurs faces/AO dépendent de cette colonne/ligne, sinon des faces
    /// resteraient manquantes après l'édition.
    #[test]
    fn edition_en_bordure_marque_les_voisins() {
        let mut world = World::with_seed(2);
        let keys = [(0, 0), (1, 0), (0, 1), (1, 1)];
        for key in keys {
            world.get_or_create_chunk(key.0, key.1);
        }
        let clear = |world: &World| {
            for key in keys {
                world.chunks[&key].lock().unwrap().dirty = false;
            }
        };
        let dirty = |world: &World, key: ChunkKey| world.chunks[&key].lock().unwrap().dirty;

        // Édition au milieu : seul le chunk édité est sale.
        clear(&world);
        world.set_block_world(8, 300, 8, BLOCK_STONE);
        assert!(dirty(&world, (0, 0)));
        assert!(!dirty(&world, (1, 0)));
        assert!(!dirty(&world, (0, 1)));
        assert!(!dirty(&world, (1, 1)));

        // Édition sur le bord x=15 : le voisin +X est sale.
        clear(&world);
        world.set_block_world(15, 300, 8, BLOCK_STONE);
        assert!(dirty(&world, (0, 0)));
        assert!(dirty(&world, (1, 0)), "le voisin +X doit être re-maillé");

        // Édition sur le coin (15, 15) : bords +X et +Z, plus la diagonale (1,1)
        // (l'AO de la diagonale lit ce bloc de coin).
        clear(&world);
        world.set_block_world(15, 300, 15, BLOCK_STONE);
        assert!(dirty(&world, (1, 0)), "bord +X");
        assert!(dirty(&world, (0, 1)), "bord +Z");
        assert!(dirty(&world, (1, 1)), "diagonale du coin");

        // La révision d'édition avance à chaque écriture.
        assert!(world.edit_revision.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn section_mesh_generation_tracks_create_modify_delete() {
        use crate::world::mesher::GreedyMesher;
        use crate::world::world::NeighborBorders;
        let mut world = World::with_seed(1);
        let arc = world.get_or_create_chunk(0, 0);
        let key = SectionKey::at(0, 0, 0);
        let mesh = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_section_with_borders(&chunk, &NeighborBorders::default(), 0)
        };
        let g0 = world.section_mesh_generation;
        world.store_section_mesh(key, mesh);
        assert!(world.section_mesh_generation > g0, "création");
        let g1 = world.section_mesh_generation;
        let mesh = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_section_with_borders(&chunk, &NeighborBorders::default(), 0)
        };
        world.store_section_mesh(key, mesh);
        assert!(world.section_mesh_generation > g1, "modification");
        let g2 = world.section_mesh_generation;
        world.store_section_mesh(key, GreedyMesh::default_for_test());
        assert!(world.section_mesh_generation > g2, "suppression");
    }

    #[test]
    fn section_mesh_generation_tracks_block_edit_unload_and_neighbor() {
        use crate::world::mesher::GreedyMesher;
        use crate::world::world::NeighborBorders;
        let mut world = World::with_seed(1);
        world.render_distance = 1;
        world.stream_margin = 0;
        let far = world.get_or_create_chunk(10, 0);
        let far_key = SectionKey::at(10, 0, 0);
        let mesh = {
            let c = far.lock().unwrap();
            GreedyMesher::mesh_section_with_borders(&c, &NeighborBorders::default(), 0)
        };
        world.store_section_mesh(far_key, mesh);
        // Édition de bloc (même sans mesh immédiat).
        let g = world.section_mesh_generation;
        world.mark_block_sections_dirty(0, 64, 0);
        assert!(world.section_mesh_generation > g, "édition de bloc");
        // Mesh de voisine.
        let g = world.section_mesh_generation;
        world.store_section_mesh(SectionKey::at(1, 0, 0), GreedyMesh::default_for_test());
        assert!(world.section_mesh_generation > g, "remesh voisine");
        // Déchargement d'un chunk hors distance.
        let g = world.section_mesh_generation;
        world.update_around_player(Point3::new(0.5, 64.0, 0.5));
        assert!(world.section_mesh_generation > g, "chunk déchargé");
    }

    /// Déchargement ciblé : toutes les maps de sections (`revisions`,
    /// `section_meshes`, `meshed_sections`, `dirty_sections`,
    /// `mesh_requested_sections`, `mesh_complete_chunks`) perdent exactement
    /// les sections de la colonne déchargée, sans toucher celles du voisin
    /// resté à portée.
    #[test]
    fn dechargement_retire_ciblement_les_sections_du_chunk() {
        use crate::world::mesher::GreedyMesher;
        let mut world = World::with_seed(1);
        world.render_distance = 1;
        world.stream_margin = 0;
        let _ = world.get_or_create_chunk(0, 0);
        let far = world.get_or_create_chunk(10, 0);
        let near_sk = SectionKey::at(0, 0, 2);
        let far_sk = SectionKey::at(10, 0, 2);
        let far_sk_b = SectionKey::at(10, 0, 5);
        let mesh = {
            let c = far.lock().unwrap();
            GreedyMesher::mesh_section_with_borders(&c, &NeighborBorders::default(), 0)
        };
        world.set_block_world(0, 32, 0, BLOCK_STONE);
        let near_mesh = {
            let c = world.get_chunk(0, 0).unwrap();
            let c = c.lock().unwrap();
            GreedyMesher::mesh_section_with_borders(&c, &NeighborBorders::default(), 2)
        };
        assert!(near_mesh.vertex_count > 0, "mesh témoin non vide");
        world.store_section_mesh(near_sk, near_mesh);
        world.store_section_mesh(far_sk, GreedyMesh::default_for_test());
        world.store_section_mesh(far_sk_b, mesh);
        world.dirty_sections.insert(far_sk);
        world.meshed_sections.insert(far_sk);
        world.mesh_requested_sections.insert(far_sk_b);
        world.mesh_complete_chunks.insert((10, 0));

        world.update_around_player(Point3::new(0.5, 64.0, 0.5));

        assert!(!world.chunks.contains_key(&(10, 0)), "colonne retirée");
        for sk in [far_sk, far_sk_b] {
            assert!(!world.section_mesh_revisions.contains_key(&sk));
            assert!(!world.section_meshes.contains_key(&sk));
            assert!(!world.meshed_sections.contains(&sk));
            assert!(!world.dirty_sections.contains(&sk));
            assert!(!world.mesh_requested_sections.contains(&sk));
        }
        assert!(!world.mesh_complete_chunks.contains(&(10, 0)));
        // Le voisin conservé garde ses entrées.
        assert!(world.section_mesh_revisions.contains_key(&near_sk));
        assert!(world.section_meshes.contains_key(&near_sk));
        assert!(world.meshed_sections.contains(&near_sk));
    }

    /// Une édition dans une fenêtre de run vertical (4 sections) doit salir
    /// toute la fenêtre, sinon le mesh propriétaire du run reste périmé.
    #[test]
    fn edition_marque_toute_la_fenetre_de_run() {
        let mut world = World::with_seed(1);
        let _ = world.get_or_create_chunk(0, 0);
        world.dirty_sections.clear();

        // y=85 → section 5, fenêtre 1 (sections 4..7), x/z et y non
        // frontaliers de fenêtre.
        world.mark_block_sections_dirty(5, 85, 5);
        for sy in 4..8 {
            assert!(
                world.dirty_sections.contains(&SectionKey::at(0, 0, sy)),
                "section sy={sy} de la fenêtre doit être sale"
            );
        }
        assert!(!world.dirty_sections.contains(&SectionKey::at(0, 0, 3)));
        assert!(!world.dirty_sections.contains(&SectionKey::at(0, 0, 8)));

        // Coin x/z=0 et début de fenêtre y=64 : les 4 fenêtres voisines en X/Z
        // et la fenêtre précédente en Y sont concernées (AO/faces).
        world.dirty_sections.clear();
        world.mark_block_sections_dirty(0, 64, 0);
        for sy in 0..8 {
            for dx in [-1, 0] {
                for dz in [-1, 0] {
                    assert!(
                        world.dirty_sections.contains(&SectionKey::new(dx, dz, sy)),
                        "voisin ({dx},{dz}) sy={sy} doit être sale"
                    );
                }
            }
        }
    }

    /// Intégration : une édition de bordure déclenche bien le re-maillage du
    /// voisin par l'AsyncMesher, et la face frontière apparaît/disparaît selon
    /// le bloc du chunk adjacent (bordures copiées avant le verrou principal).
    #[test]
    fn edition_en_bordure_remaillée_par_async_mesher() {
        crate::world::mesher::greedy::init_test_registry();
        use crate::world::chunk::Face;

        let mut world = World::with_seed(3);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        // A(15, 300, 8) et B(0, 300, 8) : blocs adjacents à la jointure.
        world.set_block_world(15, 300, 8, BLOCK_STONE);
        world.set_block_world(16, 300, 8, BLOCK_STONE);
        for key in [(0, 0), (1, 0)] {
            world.chunks[&key].lock().unwrap().dirty = true;
        }

        let world = Arc::new(Mutex::new(world));
        let mesher = AsyncMesher::new(world.clone());
        let a_sec = SectionKey::at(0, 0, 18);
        let b_sec = SectionKey::at(1, 0, 18);
        mesher.request_mesh(a_sec);
        mesher.request_mesh(b_sec);
        let mut received = 0usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        while received < 2 && Instant::now() < deadline {
            {
                let mut w = world.lock().unwrap();
                received += mesher.collect_finished(&mut w);
            }
            if received < 2 {
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert_eq!(received, 2, "les 2 chunks doivent être maillés");

        // Face Ouest de B à la jointure (x monde = 16) au niveau du bloc A.
        let face_ouest_jointure = |world: &World| -> bool {
            let mesh_arc = world.section_meshes[&b_sec].clone();
            let mesh = mesh_arc.lock().unwrap();
            let mesh = mesh.as_ref().unwrap();
            mesh.opaque_vertices.iter().any(|v| {
                let p = v.world_position(mesh.origin);
                v.face_id() == Face::West as u8 && p[0] == 16.0 && p[1] == 300.0
            })
        };
        {
            let w = world.lock().unwrap();
            assert!(
                !face_ouest_jointure(&w),
                "B ne doit pas générer sa face Ouest masquée par le bloc de A"
            );
        }

        // Casse le bloc de A : B est marqué sale, re-maillé, et la face apparaît.
        {
            let mut w = world.lock().unwrap();
            w.set_block_world(15, 300, 8, BLOCK_AIR);
            assert!(
                w.chunks[&(1, 0)].lock().unwrap().dirty,
                "l'édition de bordure doit marquer le voisin sale"
            );
        }
        mesher.request_mesh(a_sec);
        mesher.request_mesh(b_sec);
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut apparue = false;
        while !apparue && Instant::now() < deadline {
            {
                let mut w = world.lock().unwrap();
                mesher.collect_finished(&mut w);
                apparue = face_ouest_jointure(&w);
            }
            if !apparue {
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert!(
            apparue,
            "la face Ouest de B doit apparaître après l'édition de A"
        );
    }

    /// L'`AsyncMesher` groupe les sections d'une même fenêtre de runs : les
    /// meshes reçus pour plusieurs sections d'une colonne sont identiques à
    /// `mesh_section_with_borders` section par section.
    #[test]
    fn async_mesher_fenetre_groupee_identique() {
        crate::world::mesher::greedy::init_test_registry();
        let mut world = World::with_seed(9);
        let arc = world.get_or_create_chunk(0, 0);
        {
            let mut c = arc.lock().unwrap();
            for y in 60..100 {
                c.set_block(4, y, 4, BLOCK_STONE);
            }
            c.set_block(5, 64, 4, crate::world::chunk::BLOCK_DANDELION);
            c.set_block(6, 64, 4, crate::world::chunk::BLOCK_WATER);
        }
        let sections = [3u8, 4, 5];
        let expected: Vec<_> = {
            let nb = world.neighbor_borders((0, 0));
            let c = arc.lock().unwrap();
            sections
                .iter()
                .map(|&sy| GreedyMesher::mesh_section_with_borders(&c, &nb, sy))
                .collect()
        };
        let world = Arc::new(Mutex::new(world));
        let mesher = AsyncMesher::new(world.clone());
        for &sy in &sections {
            mesher.request_mesh(SectionKey::at(0, 0, sy as usize));
        }
        let mut received = 0usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        while received < sections.len() && Instant::now() < deadline {
            {
                let mut w = world.lock().unwrap();
                received += mesher.collect_finished(&mut w);
            }
            if received < sections.len() {
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert_eq!(received, sections.len(), "sections maillées");
        let w = world.lock().unwrap();
        for (i, &sy) in sections.iter().enumerate() {
            let mesh_arc = w.section_meshes[&SectionKey::at(0, 0, sy as usize)].clone();
            let mesh = mesh_arc.lock().unwrap();
            let mesh = mesh.as_ref().unwrap();
            let b = &expected[i];
            assert_eq!(mesh.origin, b.origin, "origine section {sy}");
            assert_eq!(mesh.opaque_vertices, b.opaque_vertices, "sommets opaques {sy}");
            assert_eq!(mesh.opaque_indices, b.opaque_indices, "indices opaques {sy}");
            assert_eq!(mesh.cutout_vertices, b.cutout_vertices, "sommets cutout {sy}");
            assert_eq!(mesh.transparent_vertices, b.transparent_vertices, "transparents {sy}");
        }
    }

    /// L'`AsyncMesher` ne copie que la bande verticale des fenêtres de runs
    /// demandées par le lot, même quand les sections maillées sont riches en
    /// blocs de bordure : le mesh obtenu reste identique octet pour octet à
    /// celui construit avec les bordures complètes (384 lignes).
    #[test]
    fn async_mesher_bordures_en_bande_identiques_a_la_colonne_complete() {
        crate::world::mesher::greedy::init_test_registry();
        let mut world = World::with_seed(21);
        world.get_or_create_chunk(0, 0);
        let east = world.get_or_create_chunk(1, 0);
        let north = world.get_or_create_chunk(0, -1);
        // Blocs de bordure des voisins à plusieurs hauteurs : y ≈ 70 (fenêtre
        // 1, sections 4..7), y ≈ 260 (fenêtre 4, sections 16..19).
        {
            let mut c = east.lock().unwrap();
            for y in [70usize, 72, 80, 260] {
                c.set_block(0, y, 8, BLOCK_STONE);
            }
            c.set_block(0, 80, 7, crate::world::chunk::BLOCK_TORCH);
        }
        {
            let mut c = north.lock().unwrap();
            for y in [70usize, 72, 80, 260] {
                c.set_block(8, y, 15, BLOCK_STONE);
            }
            c.set_block(8, 80, 14, crate::world::chunk::BLOCK_DANDELION);
        }
        {
            let mut c = world.chunks[&(0, 0)].lock().unwrap();
            for y in 60..100 {
                c.set_block(15, y, 8, BLOCK_STONE);
                c.set_block(8, y, 0, BLOCK_STONE);
            }
            for y in 250..280 {
                c.set_block(15, y, 8, BLOCK_STONE);
            }
            c.set_block(4, 70, 4, crate::world::chunk::BLOCK_WATER);
        }
        // Sections demandées : sy = 5 (fenêtre 1, lignes 63..129) et sy = 16
        // (fenêtre 4, lignes 255..321) — deux fenêtres disjointes.
        world.flush_light();
        let sections = [5u8, 16];
        let expected: Vec<_> = {
            let c = world.chunks[&(0, 0)].clone();
            let c = c.lock().unwrap();
            let mut out = Vec::new();
            for &sy in &sections {
                let nb = world.neighbor_borders_raw((0, 0));
                out.push(GreedyMesher::mesh_section_with_borders(&c, &nb, sy));
            }
            out
        };
        let window = World::mesh_border_window(sections);
        assert_eq!(window, (63, 321), "fenêtre couvrant les deux bandes ±1");
        assert!(window.1 - window.0 < CHUNK_SIZE_Y, "moins que la colonne entière");
        // Une section isolée ne copie que sa bande de runs (66 lignes) au lieu
        // des 384 lignes de la colonne.
        assert_eq!(World::mesh_border_window([5u8]), (63, 129));
        assert_eq!(World::mesh_border_window([0u8]), (0, 65));
        assert_eq!(World::mesh_border_window([23u8]), (319, 384));
        assert_eq!(World::mesh_border_window(std::iter::empty()), (0, CHUNK_SIZE_Y));

        let world = Arc::new(Mutex::new(world));
        let mesher = AsyncMesher::new(world.clone());
        for &sy in &sections {
            mesher.request_mesh(SectionKey::at(0, 0, sy as usize));
        }
        let mut received = 0usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        while received < sections.len() && Instant::now() < deadline {
            {
                let mut w = world.lock().unwrap();
                received += mesher.collect_finished(&mut w);
            }
            if received < sections.len() {
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert_eq!(received, sections.len(), "sections maillées");
        let w = world.lock().unwrap();
        for (i, &sy) in sections.iter().enumerate() {
            let mesh_arc = w.section_meshes[&SectionKey::at(0, 0, sy as usize)].clone();
            let mesh = mesh_arc.lock().unwrap();
            let mesh = mesh.as_ref().unwrap();
            let b = &expected[i];
            assert_eq!(mesh.opaque_vertices.len(), b.opaque_vertices.len(), "nombre de sommets {sy}");
            // Compare tout sauf la teinte de biome : la graine publiée
            // globalement (`set_world_seed`) peut changer sous les tests
            // parallèles qui créent d'autres mondes ; bordures, lumière, AO,
            // UV et positions restent déterministes.
            let geometry = |v: &crate::world::mesher::GreedyVertex| {
                (
                    v.local_units(),
                    v.face_id(),
                    v.ao_code(),
                    v.light(),
                    v.alpha_test(),
                    v.block_id(),
                    v.quad_size(),
                    v.layer(),
                    v.no_shade(),
                    v.tex_coords(),
                )
            };
            for (i, (lv, rv)) in mesh.opaque_vertices.iter().zip(b.opaque_vertices.iter()).enumerate() {
                assert_eq!(geometry(lv), geometry(rv), "sommet {i} de la section {sy}");
            }
            assert_eq!(mesh.opaque_indices, b.opaque_indices, "indices {sy}");
            assert_eq!(mesh.cutout_vertices.len(), b.cutout_vertices.len(), "cutout {sy}");
            for (i, (lv, rv)) in mesh.cutout_vertices.iter().zip(b.cutout_vertices.iter()).enumerate() {
                assert_eq!(geometry(lv), geometry(rv), "cutout {i} section {sy}");
            }
            assert_eq!(mesh.transparent_vertices.len(), b.transparent_vertices.len(), "eau {sy}");
            for (i, (lv, rv)) in mesh.transparent_vertices.iter().zip(b.transparent_vertices.iter()).enumerate() {
                assert_eq!(geometry(lv), geometry(rv), "eau {i} section {sy}");
            }
            assert_eq!(mesh.transparent_indices, b.transparent_indices, "indices eau {sy}");
        }
    }

    /// **Le chiffre** : sur 3×3 chunks de terrain réel (seed 1234), le maillage
    /// avec bordures supprime les faces enterrées aux jointures. Imprime les
    /// sommets/octets dans les deux cas et vérifie la réduction.
    #[test]
    fn reduction_sur_terrain_reel() {
        crate::world::mesher::greedy::init_test_registry();
        let mut world = World::with_seed(1234);
        for cx in -1..=1 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        let keys: Vec<ChunkKey> = world.chunks.keys().copied().collect();
        assert_eq!(keys.len(), 9);

        let (mut avec_total, mut sans_total) = (0usize, 0usize);
        for key in keys {
            // Bordures d'abord, verrou du chunk principal ensuite (comme en prod).
            let nb = world.neighbor_borders(key);
            let chunk_arc = world.chunks[&key].clone();
            let chunk = chunk_arc.lock().unwrap();
            sans_total += GreedyMesher::mesh_chunk(&chunk).vertex_count;
            avec_total += GreedyMesher::mesh_chunk_with_borders(&chunk, &nb).vertex_count;
        }

        let octets_sans = sans_total * 32;
        let octets_avec = avec_total * 32;
        let pct = 100.0 * (1.0 - avec_total as f64 / sans_total as f64);
        println!("[BORDERS] sans bordures : {sans_total} sommets ({octets_sans} octets)");
        println!("[BORDERS] avec bordures : {avec_total} sommets ({octets_avec} octets)");
        println!(
            "[BORDERS] réduction : {pct:.1}% ({} sommets, {} octets en moins)",
            sans_total - avec_total,
            octets_sans - octets_avec
        );
        assert!(
            avec_total < sans_total,
            "le maillage avec bordures doit être plus petit ({avec_total} vs {sans_total})"
        );
    }

    /// **Dimension Nether** (P7) : un `World` du Nether génère **et décore**
    /// ses chunks avec les paramètres de la dimension (netherrack, bedrock au
    /// toit) et reste indépendant d'un monde Overworld de même graine.
    #[test]
    fn nether_world_generates_decorates_and_is_independent() {
        use crate::world::gen::dimension::Dimension;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut nether = World::with_seed_and_dimension(42, Dimension::Nether);
        nether.render_distance = 1;
        nether.update_around_player(Point3::new(8.5, 70.0, 8.5));
        assert_eq!(nether.dimension, Dimension::Nether);
        assert_eq!(nether.chunks.len(), 9, "3×3 chunks du Nether");
        assert!(!nether.decorated.is_empty(), "chunks décorés");
        {
            let chunk = nether.chunks[&(0, 0)].lock().unwrap();
            assert_eq!(
                crate::world::block::block_of_state(chunk.get_state(0, 0, 0)),
                crate::world::gen::blocks::BLOCK_BEDROCK,
                "bedrock du sol"
            );
            assert_eq!(
                crate::world::block::block_of_state(chunk.get_state(0, 127, 0)),
                crate::world::gen::blocks::BLOCK_BEDROCK,
                "bedrock du toit"
            );
            let mut netherrack = 0usize;
            for y in 1..127usize {
                if crate::world::block::block_of_state(chunk.get_state(8, y, 8))
                    == crate::world::gen::blocks::BLOCK_NETHERRACK
                {
                    netherrack += 1;
                }
            }
            assert!(netherrack > 20, "colonne de netherrack ({netherrack})");
        }
        // Un monde Overworld de même graine n'a ni bedrock au toit ni
        // netherrack : les dimensions sont indépendantes.
        let mut overworld = World::with_seed_and_dimension(42, Dimension::Overworld);
        overworld.get_or_create_chunk(0, 0);
        assert_eq!(overworld.dimension, Dimension::Overworld);
        let chunk = overworld.chunks[&(0, 0)].lock().unwrap();
        assert_ne!(
            crate::world::block::block_of_state(chunk.get_state(0, 127, 0)),
            crate::world::gen::blocks::BLOCK_BEDROCK
        );
    }

    /// Le cache de générateurs est indexé par **(dimension, graine)** : le
    /// générateur du Nether n'est pas celui de l'Overworld.
    #[test]
    fn worldgen_cache_is_per_dimension() {
        use crate::world::gen::dimension::Dimension;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let overworld = crate::world::gen::world_gen_rc_dim(42, Dimension::Overworld).unwrap();
        let nether = crate::world::gen::world_gen_rc_dim(42, Dimension::Nether).unwrap();
        assert_eq!(overworld.dimension, Dimension::Overworld);
        assert_eq!(nether.dimension, Dimension::Nether);
        assert_ne!(overworld.settings.min_y, nether.settings.min_y);
        assert!(!std::rc::Rc::ptr_eq(&overworld, &nether));
    }

    /// Libération du mesh CPU : révision conservée, clé conservée dans `meshes`
    /// (sinon `chunks_without_mesh` redemanderait un maillage déjà rendu), et
    /// re-maillage effectif après `prepare_remesh` + `AsyncMesher` (un chunk
    /// libéré est re-maillé au lieu de rester vide).
    #[test]
    fn release_cpu_mesh_then_remesh() {
        crate::world::mesher::greedy::init_test_registry();
        let mut world = World::with_seed(21);
        let arc = Arc::new(Mutex::new(Chunk::new(0, 0)));
        world.chunks.insert((0, 0), arc.clone());
        let key = SectionKey::at(0, 0, 18);
        let mesh = {
            let mut chunk = arc.lock().unwrap();
            chunk.set_block(0, 300, 0, BLOCK_STONE);
            GreedyMesher::mesh_section_with_borders(&chunk, &NeighborBorders::default(), 18)
        };
        assert!(
            mesh.vertex_count > 0,
            "un bloc de pierre produit des sommets"
        );
        let vertices = mesh.vertex_count;
        let bytes = mesh.byte_size();
        world.store_section_mesh(key, mesh);
        let revision = world.section_mesh_revisions[&key];
        assert_eq!(world.cpu_mesh_vertex_count(), vertices);
        assert_eq!(world.cpu_mesh_bytes_released(), 0);

        world.release_section_cpu_mesh(key);
        assert_eq!(world.cpu_mesh_vertex_count(), 0, "mesh CPU libéré");
        assert_eq!(
            world.cpu_mesh_bytes_released(),
            bytes as u64,
            "octets libérés comptabilisés ({bytes})"
        );
        assert_eq!(
            world.section_mesh_revisions[&key], revision,
            "révision conservée : les buffers GPU restent à jour"
        );
        assert!(
            world.section_meshes.contains_key(&key),
            "clé conservée dans section_meshes"
        );
        assert!(world.section_meshes[&key].lock().unwrap().is_none());
        assert!(
            !world.sections_without_mesh().contains(&key),
            "pas de re-demande intempestive d'une section déjà uploadée"
        );

        // Re-demande : `prepare_remesh` remet `dirty` (requis par le
        // coordinateur) puis l'AsyncMesher remaille et la révision avance.
        let world = Arc::new(Mutex::new(world));
        let mesher = AsyncMesher::new(world.clone());
        {
            let mut w = world.lock().unwrap();
            assert!(w.prepare_section_remesh(key));
            mesher.request_mesh(key);
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut remeshed = false;
        while !remeshed && Instant::now() < deadline {
            {
                let mut w = world.lock().unwrap();
                mesher.collect_finished(&mut w);
                remeshed = w.section_mesh_revisions.get(&key).copied() != Some(revision);
            }
            if !remeshed {
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert!(
            remeshed,
            "le mesh libéré doit pouvoir être redemandé et remaillé"
        );
        {
            let w = world.lock().unwrap();
            assert!(
                w.section_meshes[&key].lock().unwrap().is_some(),
                "mesh CPU de nouveau présent"
            );
            assert!(
                !w.chunks[&(0, 0)].lock().unwrap().dirty,
                "dirty levé après maillage"
            );
        }
    }

    /// `prepare_remesh` refuse un chunk non chargé (pas de requête orpheline).
    #[test]
    fn prepare_remesh_refuse_un_chunk_non_charge() {
        let mut world = World::with_seed(22);
        assert!(!world.prepare_remesh((4, -7)));
    }

    /// **Non-régression visuelle** : un chunk de référence (couches de pierre/
    /// herbe, eau, verre, escalier, dalle, croix de plante) produit exactement
    /// les mêmes nombres de sommets/indices/quad qu'avant l'optimisation
    /// mémoire. Le mesher n'a pas changé : la libération des meshes CPU et le
    /// passage des indices en u16 se font à l'**upload** (`render::draw`), sans
    /// toucher aux données du mesh.
    #[test]
    fn reference_chunk_vertex_counts_stable() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
        let mut chunk = Chunk::new(0, 0);
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                chunk.set_block(x, 1, z, BLOCK_STONE);
                chunk.set_block(x, 2, z, BLOCK_GRASS_BLOCK);
            }
        }
        chunk.set_block(3, 3, 3, BLOCK_STONE);
        chunk.set_block(5, 3, 5, BLOCK_WATER);
        chunk.set_block(7, 3, 7, BLOCK_GLASS);
        chunk.set_block(9, 3, 9, BLOCK_OAK_STAIRS);
        chunk.set_block(11, 3, 11, BLOCK_OAK_SLAB);
        chunk.set_block(13, 3, 13, BLOCK_GRASS_PLANT);

        // Graine `None` : teintes du registre → résultat déterministe,
        // indépendant de l'ordre d'exécution des tests (statique `WORLD_SEED`).
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), None);
        // Constantes mesurées sur le moteur d'avant l'optimisation mémoire
        // (toute régression se voit ici) ; la couche transparente suit
        // `LiquidBlockRenderer` (faces latérales doubles + dessous) et la
        // couche cutout ne duplique plus les faces arrière des croix
        // (`models.rs` : les modèles Vanilla déclarent déjà leurs deux faces,
        // comme `a45633e` — la plante de référence passe de 16 à 12 sommets) :
        //   [REF] opaque_v=172 opaque_i=258 opaque_tris=86
        //         cutout_v=36 cutout_i=54 cutout_tris=18
        //         transparent_v=40 transparent_i=60 transparent_tris=20
        //         quads=31 total_v=248 total_tris=124
        // (verre/plante en couche `cutout` Vanilla, cf. ItemBlockRenderTypes)
        assert_eq!(mesh.opaque_vertex_count, 172, "opaque_vertex_count");
        assert_eq!(mesh.opaque_indices.len(), 258, "opaque_indices");
        assert_eq!(mesh.opaque_triangle_count, 86, "opaque_triangle_count");
        assert_eq!(mesh.cutout_vertex_count, 36, "cutout_vertex_count");
        assert_eq!(mesh.cutout_indices.len(), 54, "cutout_indices");
        assert_eq!(mesh.cutout_triangle_count, 18, "cutout_triangle_count");
        assert_eq!(
            mesh.transparent_vertex_count, 40,
            "transparent_vertex_count"
        );
        assert_eq!(mesh.transparent_indices.len(), 60, "transparent_indices");
        assert_eq!(
            mesh.transparent_triangle_count, 20,
            "transparent_triangle_count"
        );
        assert_eq!(mesh.quad_count, 31, "quad_count");
        assert_eq!(mesh.vertex_count, 248, "total sommets");
        assert_eq!(mesh.triangle_count, 124, "total triangles");
        // Taille CPU exacte du mesh : 248 sommets × 16 o + 372 indices × 4 o
        // (vertex compacté : méta/UV/teinte/AO/lumière packés).
        assert_eq!(
            mesh.byte_size(),
            248 * 16 + 372 * 4,
            "taille mémoire du mesh de référence"
        );

        // Non-régression de l'**upload** : les indices du chunk de référence
        // passent en u16 sans changer de valeur (mémoire d'index divisée par 2).
        match crate::render::draw::pack_indices(&mesh.opaque_indices, mesh.opaque_vertex_count) {
            crate::render::draw::PackedIndices::U16(v) => {
                assert_eq!(
                    v,
                    mesh.opaque_indices
                        .iter()
                        .map(|&i| i as u16)
                        .collect::<Vec<u16>>()
                );
            }
            crate::render::draw::PackedIndices::U32(_) => {
                panic!("248 sommets doivent tenir sur 16 bits")
            }
        }
    }

    /// Contrôle de cohérence des compteurs du mesh (indices = 6 par quad,
    /// triangles = 2 par quad) — protège les constantes de référence ci-dessus.
    #[test]
    fn reference_chunk_counts_are_coherent() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
        let mut chunk = Chunk::new(0, 0);
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_Z {
                chunk.set_block(x, 1, z, BLOCK_STONE);
                chunk.set_block(x, 2, z, BLOCK_GRASS_BLOCK);
            }
        }
        chunk.set_block(3, 3, 3, BLOCK_STONE);
        chunk.set_block(5, 3, 5, BLOCK_WATER);
        chunk.set_block(7, 3, 7, BLOCK_GLASS);
        chunk.set_block(9, 3, 9, BLOCK_OAK_STAIRS);
        chunk.set_block(11, 3, 11, BLOCK_OAK_SLAB);
        chunk.set_block(13, 3, 13, BLOCK_GRASS_PLANT);
        let mesh = GreedyMesher::mesh_chunk_with_seed(&chunk, &NeighborBorders::default(), None);
        assert_eq!(mesh.opaque_indices.len() % 6, 0);
        assert_eq!(mesh.cutout_indices.len() % 6, 0);
        assert_eq!(mesh.transparent_indices.len() % 6, 0);
        assert_eq!(
            mesh.vertex_count,
            mesh.opaque_vertex_count + mesh.cutout_vertex_count + mesh.transparent_vertex_count
        );
        assert_eq!(
            mesh.triangle_count,
            mesh.opaque_triangle_count
                + mesh.cutout_triangle_count
                + mesh.transparent_triangle_count
        );
        assert_eq!(mesh.opaque_vertex_count, mesh.opaque_vertices.len());
        assert_eq!(mesh.cutout_vertex_count, mesh.cutout_vertices.len());
        assert_eq!(
            mesh.transparent_vertex_count,
            mesh.transparent_vertices.len()
        );
    }

    /// Le pool déduplique les requêtes : une clé demandée 2 fois n'est maillée qu'une fois.
    #[test]
    fn async_mesher_dedup() {
        let mut world = World::with_seed(1234);
        // Quelques chunks générés (le générateur remplit tout le chunk).
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);

        let world = Arc::new(Mutex::new(world));
        let mesher = AsyncMesher::new(world.clone());

        // 3 requêtes dont 2 fois la même clé → 2 sections distinctes à mailler.
        let a = SectionKey::at(0, 0, 0);
        let b = SectionKey::at(1, 0, 0);
        mesher.request_mesh(a);
        mesher.request_mesh(b);
        mesher.request_mesh(a);

        // Attend les 2 meshes (le maillage est asynchrone).
        let mut received = 0usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        while received < 2 && Instant::now() < deadline {
            {
                let mut world = world.lock().unwrap();
                received += mesher.collect_finished(&mut world);
            }
            if received < 2 {
                thread::sleep(Duration::from_millis(2));
            }
        }

        assert_eq!(received, 2, "les 2 clés distinctes doivent être maillées");
        assert_eq!(
            mesher.meshed_count(),
            2,
            "3 requêtes dont 1 doublon → 2 maillages effectifs"
        );
        {
            let world = world.lock().unwrap();
            assert!(world.section_meshes.contains_key(&a));
            assert!(world.section_meshes.contains_key(&b));
            // Chaque mesh stocké a reçu une révision distincte.
            let rev0 = world.section_mesh_revisions.get(&a).copied();
            let rev1 = world.section_mesh_revisions.get(&b).copied();
            assert!(rev0.is_some() && rev1.is_some());
            assert_ne!(rev0, rev1, "les révisions sont uniques et monotones");
            // `dirty` levé uniquement après un maillage réussi.
            assert!(!world.chunks[&(0, 0)].lock().unwrap().dirty);
            assert!(!world.chunks[&(1, 0)].lock().unwrap().dirty);
        }

        // Plus rien en vol une fois tous les meshes collectés.
        let deadline = Instant::now() + Duration::from_secs(5);
        while mesher.in_flight() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(mesher.in_flight(), 0);
    }

    /// Révision LOD agrégée : O(1) par colonne, mise à jour au stockage,
    /// remplacement par un mesh vide et déchargement.
    #[test]
    fn lod_column_revision_agregee_suit_les_meshs_et_le_dechargement() {
        use crate::world::mesher::GreedyMesher;
        use crate::world::world::NeighborBorders;
        let mut world = World::with_seed(1);
        let arc = world.get_or_create_chunk(0, 0);
        let key = SectionKey::at(0, 0, 0);
        assert_eq!(world.lod_column_revision((0, 0)), 0);
        let mesh = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_section_with_borders(&chunk, &NeighborBorders::default(), 0)
        };
        world.store_section_mesh(key, mesh);
        let r1 = world.lod_column_revision((0, 0));
        assert!(r1 > 0, "premier mesh de section : révision LOD non nulle");
        // Une autre colonne n'est pas affectée.
        assert_eq!(world.lod_column_revision((1, 1)), 0);
        // Section remplacée par un mesh vide : la révision change encore,
        // même si aucun mesh n'est conservé.
        world.store_section_mesh(key, GreedyMesh::default_for_test());
        let r2 = world.lod_column_revision((0, 0));
        assert!(r2 > r1, "suppression de section : révision LOD bumpée");
        assert!(!world.section_mesh_revisions.contains_key(&key));

        // Déchargement loin du chunk : la révision LOD disparaît.
        let arc = world.get_or_create_chunk(1, 0);
        let mesh = {
            let chunk = arc.lock().unwrap();
            GreedyMesher::mesh_section_with_borders(&chunk, &NeighborBorders::default(), 0)
        };
        world.store_section_mesh(SectionKey::at(1, 0, 0), mesh);
        assert!(world.lod_column_revision((1, 0)) > 0);
        world.render_distance = 0;
        world.update_around_player(Point3::new(5.0 * CHUNK_SIZE_X as f32 + 0.5, 70.0, 0.5));
        assert_eq!(world.lod_column_revision((1, 0)), 0);
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût de `lod_column_revision`
    /// agrégé O(1) contre l'ancien parcours des 24 sections sur 6 500 chunks.
    /// `cargo test --bin minecraft_rs --profile test bench_lod_revision_agregee -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_lod_revision_agregee() {
        use crate::world::world::SectionKey;
        let chunks: Vec<ChunkKey> = (0..6500).map(|i| (i % 100, i / 100)).collect();
        let mut sections: HashMap<SectionKey, u64> = HashMap::new();
        let mut lod: HashMap<ChunkKey, u64> = HashMap::new();
        let mut rev = 0u64;
        for &(cx, cz) in &chunks {
            for sy in 0..24usize {
                rev += 1;
                sections.insert(SectionKey::at(cx, cz, sy), rev);
            }
            lod.insert((cx, cz), rev);
        }
        let iters = 200usize;
        let t0 = std::time::Instant::now();
        let mut sum_old = 0u64;
        for _ in 0..iters {
            for &key in &chunks {
                let mut r = 0u64;
                for sy in 0..24usize {
                    if let Some(&v) = sections.get(&SectionKey::at(key.0, key.1, sy)) {
                        r = r.max(v);
                    }
                }
                sum_old = sum_old.wrapping_add(r);
            }
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        let mut sum_new = 0u64;
        for _ in 0..iters {
            for &key in &chunks {
                sum_new = sum_new.wrapping_add(lod.get(&key).copied().unwrap_or(0));
            }
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(sum_old, sum_new);
        println!(
            "[LOD-REV] {} chunks × {iters} passages : ancien {old_ms:.2} ms, agrégé {new_ms:.2} ms, gain ×{:.1}",
            chunks.len(),
            old_ms / new_ms.max(1e-6)
        );
    }

    /// `store_mesh` bump la révision, et le déchargement d'un chunk retire
    /// mesh ET révision (le renderer s'en sert pour libérer ses buffers).
    #[test]
    fn mesh_revision_tracks_store_and_unload() {
        let mut world = World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        {
            let chunk_arc = world.get_chunk(0, 0).unwrap();
            let chunk = chunk_arc.lock().unwrap();
            let mesh = GreedyMesher::mesh_chunk(&chunk);
            drop(chunk);
            world.store_mesh((0, 0), mesh);
        }
        assert_eq!(world.mesh_revisions.get(&(0, 0)).copied(), Some(1));
        assert!(world.meshes.contains_key(&(0, 0)));

        // Chunk (0,0) hors de la fenêtre de déchargement centrée sur (5,0).
        world.render_distance = 0;
        world.update_around_player(Point3::new(5.0 * CHUNK_SIZE_X as f32 + 0.5, 70.0, 0.5));
        assert!(!world.meshes.contains_key(&(0, 0)));
        assert!(!world.mesh_revisions.contains_key(&(0, 0)));
    }

    /// Aller-retour d'**états** au niveau monde : `set_state_world` écrit un
    /// état précis, `set_block_world` écrit l'état par défaut, et une édition
    /// de coin marque les voisins sales comme au niveau bloc.
    #[test]
    fn etat_du_monde_round_trip_et_voisins_sales() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::block::{default_state, property, state_with};

        let mut world = World::with_seed(5);
        let keys = [(0, 0), (1, 0), (0, 1), (1, 1)];
        for key in keys {
            world.get_or_create_chunk(key.0, key.1);
        }

        // Escalier facing=east posé au milieu : état relu à l'identique.
        let stairs_east = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        world.set_state_world(8, 300, 8, stairs_east);
        assert_eq!(world.get_state_world(8, 300, 8), stairs_east);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_OAK_STAIRS);
        assert_eq!(
            property(world.get_state_world(8, 300, 8), "facing"),
            Some("east")
        );

        // set_block_world écrit l'état par défaut.
        world.set_block_world(8, 300, 8, BLOCK_OAK_STAIRS);
        assert_eq!(
            world.get_state_world(8, 300, 8),
            default_state(BLOCK_OAK_STAIRS)
        );
        assert_eq!(
            property(world.get_state_world(8, 300, 8), "facing"),
            Some("north")
        );

        // Chunk non chargé : état 0 (air), écriture sans effet.
        assert_eq!(world.get_state_world(9 * 16, 300, 9 * 16), 0);
        world.set_state_world(9 * 16, 300, 9 * 16, stairs_east);

        // Édition d'état sur le coin (15, 15) : bords +X/+Z et diagonale sales.
        for key in keys {
            world.chunks[&key].lock().unwrap().dirty = false;
        }
        let slab_top = state_with(BLOCK_OAK_SLAB, &[("type", "top")]).unwrap();
        world.set_state_world(15, 300, 15, slab_top);
        let dirty = |world: &World, key: ChunkKey| world.chunks[&key].lock().unwrap().dirty;
        assert!(dirty(&world, (1, 0)), "bord +X");
        assert!(dirty(&world, (0, 1)), "bord +Z");
        assert!(dirty(&world, (1, 1)), "diagonale du coin");
        assert_eq!(world.get_block_world(15, 300, 15), BLOCK_OAK_SLAB);
        assert_eq!(
            property(world.get_state_world(15, 300, 15), "type"),
            Some("top")
        );
    }

    // ─────────────── Optimisations de streaming (files suivies) ───────────────

    /// **File de lumière O(1)** : un chunk inséré est en attente ; le flush
    /// suivi le traite ; un second flush ne fait aucun scan complet. Une
    /// insertion directe (`chunks.insert`) est rattrapée par réconciliation.
    #[test]
    fn light_pending_tracking() {
        let mut world = World::with_seed(31);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        assert!(world.light_dirty, "insertion = lumière en attente");
        // La file suivie et le scan complet voient exactement les mêmes clés.
        let mut tracked: Vec<ChunkKey> = world.light_pending.iter().copied().collect();
        tracked.sort_unstable();
        assert_eq!(tracked, world.light_pending_chunks());
        assert_eq!(tracked, vec![(0, 0), (1, 0)]);

        assert_eq!(world.flush_light_tracked(), 2, "deux chunks éclairés");
        assert!(!world.light_dirty);
        assert!(world.light_pending.is_empty());
        assert!(world.light_pending_chunks().is_empty());

        // Rien en attente : aucun scan, aucune clé verrouillée.
        let scans = world.light_full_scans;
        assert_eq!(world.flush_light_tracked(), 0);
        assert_eq!(world.light_full_scans, scans, "flush quiescent = O(1)");

        // Insertion directe hors des points de passage : la réconciliation
        // (len différente) retrouve le chunk non éclairé.
        let arc = Arc::new(Mutex::new(Chunk::new(5, 5)));
        world.chunks.insert((5, 5), arc.clone());
        assert_eq!(world.flush_light_tracked(), 1, "insertion directe détectée");
        assert!(arc.lock().unwrap().light_init());

        // Écrivain externe signalé : scan complet comme avant.
        world.mark_light_dirty();
        assert!(world.light_dirty);
        world.flush_light_tracked();
    }

    /// Le balayage unique de `update_around_player` conserve exactement l'état
    /// des 5 maps après un rétrécissement de la distance de rendu.
    #[test]
    fn retain_pass_equivalence() {
        let mut world = World::with_seed(32);
        // 7×7 chunks vides déjà éclairés : aucune génération au prochain appel.
        let mut expected: HashSet<ChunkKey> = HashSet::new();
        for cx in -3..=3 {
            for cz in -3..=3 {
                let key = (cx, cz);
                let mut chunk = Chunk::new(cx, cz);
                chunk.mark_light_initialized();
                world.chunks.insert(key, Arc::new(Mutex::new(chunk)));
                world.meshes.insert(key, Arc::new(Mutex::new(None)));
                world.mesh_revisions.insert(key, 1);
                world.decorated.insert(key);
                world
                    .carving_masks
                    .insert(key, crate::world::gen::carver::CarvingMask::new(0, 384));
                expected.insert(key);
            }
        }
        world.render_distance = 1;
        world.update_around_player(Point3::new(0.5, 70.0, 0.5));
        // unload_distance = 3 : tout le 7×7 est conservé.
        assert_eq!(world.chunks.len(), 49);
        assert_eq!(world.decorated.len(), 49);
        assert_eq!(world.meshes.len(), 49);
        assert_eq!(world.mesh_revisions.len(), 49);
        assert_eq!(world.carving_masks.len(), 49);

        // Rétrécissement sans déplacement : unload_distance = 2.
        world.render_distance = 0;
        world.update_around_player(Point3::new(0.5, 70.0, 0.5));
        let kept: HashSet<ChunkKey> = expected
            .into_iter()
            .filter(|&(cx, cz)| cx.abs() <= 2 && cz.abs() <= 2)
            .collect();
        assert_eq!(kept.len(), 25);
        assert_eq!(world.chunks.keys().copied().collect::<HashSet<_>>(), kept);
        assert_eq!(world.meshes.keys().copied().collect::<HashSet<_>>(), kept);
        assert_eq!(
            world.mesh_revisions.keys().copied().collect::<HashSet<_>>(),
            kept
        );
        assert_eq!(
            world.decorated.iter().copied().collect::<HashSet<_>>(),
            kept
        );
        assert_eq!(
            world.carving_masks.keys().copied().collect::<HashSet<_>>(),
            kept
        );
        assert!(
            world.light_pending.is_empty(),
            "aucune clé déchargée ne reste dans la file de lumière"
        );
        assert!(
            world.decorate_candidates.is_empty(),
            "aucune clé déchargée ne reste candidate à la décoration"
        );
    }

    /// **File de décoration** : seuls les chunks éligibles (voisinage 3×3
    /// complet) sont décorés, une seule fois, et les candidats en attente
    /// d'un voisin le deviennent sans rescanner tout le monde.
    #[test]
    fn decorate_pending_queue() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(33);
        for cx in -1..=1 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        world.decorate_all();
        assert_eq!(world.decorated.len(), 1, "seul le centre a un 3×3 complet");
        assert!(world.decorated.contains(&(0, 0)));
        assert_eq!(world.decorate_full_scans, 0, "file suivie, aucun scan");

        // Ajoute la couronne : les 3×3 intérieurs du 5×5 deviennent éligibles.
        for cx in -2..=2 {
            for cz in -2..=2 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        world.decorate_all();
        assert_eq!(world.decorated.len(), 9, "les 9 chunks intérieurs décorés");
        for cx in -1..=1 {
            for cz in -1..=1 {
                assert!(world.decorated.contains(&(cx, cz)), "({cx},{cz}) décoré");
            }
        }
        // Il ne reste en file que les non-décorés (couronne du 5×5, non
        // éligible faute de voisinage complet) : aucun décoré n'est rejoué.
        assert!(world
            .decorate_candidates
            .iter()
            .all(|k| !world.decorated.contains(k)));
        assert_eq!(world.decorate_candidates.len(), 16);
        assert_eq!(world.decorate_full_scans, 0);

        // Second appel : aucune décoration rejouée (rien n'est candidat).
        world.decorate_all();
        assert_eq!(world.decorated.len(), 9);
        assert!(world
            .decorate_candidates
            .iter()
            .all(|k| !world.decorated.contains(k)));
    }

    /// Mesure : après réconciliation, un déplacement d'un chunk ne fait plus
    /// aucun scan complet de lumière/décoration, seulement le balayage unique
    /// de déchargement.
    #[test]
    fn streaming_scan_budget() {
        let mut world = World::with_seed(34);
        for cx in -3..=3 {
            for cz in -3..=3 {
                let mut chunk = Chunk::new(cx, cz);
                chunk.mark_light_initialized();
                world.chunks.insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        world.render_distance = 2;
        world.update_around_player(Point3::new(0.5, 70.0, 0.5));
        // Première passe : réconciliation (insertions directes) une fois.
        let scans = world.light_full_scans;
        let deco_scans = world.decorate_full_scans;
        let sweeps = world.chunk_sweeps;

        world.update_around_player(Point3::new(16.5, 70.0, 0.5));
        assert_eq!(
            world.light_full_scans, scans,
            "aucun scan complet de lumière"
        );
        assert_eq!(
            world.decorate_full_scans, deco_scans,
            "aucun scan de décoration"
        );
        assert_eq!(world.chunk_sweeps, sweeps + 1, "un seul balayage de chunks");
        eprintln!(
            "[PERF] update_around_player: 1 balayage chunks, 0 scan lumière, 0 scan décoration \
             (avant : 5 retain + scan lumière + scan décoration)"
        );
    }

    /// **Priorité du balayage de maillage** : le chunk du joueur d'abord, puis
    /// les anneaux de distance croissante ; une section déjà demandée n'est
    /// jamais redemandée (elle consommerait le budget de la frame), et toutes
    /// les colonnes finissent par être couvertes.
    #[test]
    fn mesh_scan_requests_nearest_first_and_skips_requested() {
        let mut world = World::with_seed(35);
        world.render_distance = 2;
        world.stream_margin = 0;
        world.set_chunk_budget(Some(0));
        for cx in -2..=2 {
            for cz in -2..=2 {
                let mut chunk = Chunk::new(cx, cz);
                chunk.set_block(0, 300, 0, BLOCK_STONE);
                chunk.mark_light_initialized();
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(chunk)));
                world.finish_decoration((cx, cz), &[], true);
            }
        }
        world.update_around_player(Point3::new(0.5, 70.0, 0.5));

        let first = world.sections_without_mesh_limited(3);
        assert_eq!(first.len(), 3, "budget respecté");
        assert_eq!(
            first[0],
            SectionKey::at(0, 0, 18),
            "le chunk du joueur est demandé en premier"
        );
        for sk in &first {
            let dx = sk.cx.abs();
            let dz = sk.cz.abs();
            assert!(dx.max(dz) <= 1, "section {sk:?} hors du 1er anneau");
            assert!(
                world.mesh_requested_sections.contains(sk),
                "section demandée mémorisée"
            );
        }

        let second = world.sections_without_mesh_limited(10);
        assert!(
            second.iter().all(|sk| !first.contains(sk)),
            "aucune section redemandée avant la fin de son mesh"
        );
        let mut all: HashSet<SectionKey> = first.iter().copied().collect();
        all.extend(second);
        for _ in 0..32 {
            all.extend(world.sections_without_mesh_limited(25));
        }
        for cx in -2..=2 {
            for cz in -2..=2 {
                assert!(
                    all.contains(&SectionKey::at(cx, cz, 18)),
                    "colonne ({cx},{cz}) jamais demandée"
                );
                assert!(
                    world.mesh_complete_chunks.contains(&(cx, cz)),
                    "colonne ({cx},{cz}) non marquée complète"
                );
            }
        }
    }

    /// Un chunk non décoré ou pas encore éclairé n'est **pas** maillé : son
    /// mesh serait remplacé juste après (features/lumière), comme le
    /// `lightOnInSection` de Vanilla qui gate `compileChunks`.
    #[test]
    fn mesh_scan_waits_for_decoration_and_light() {
        let mut world = World::with_seed(36);
        world.render_distance = 1;
        world.stream_margin = 0;
        world.set_chunk_budget(Some(0));
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::new(cx, cz);
                chunk.set_block(0, 300, 0, BLOCK_STONE);
                chunk.mark_light_initialized();
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        world.update_around_player(Point3::new(0.5, 70.0, 0.5));

        // Aucun chunk décoré : rien à mailler.
        assert!(world.sections_without_mesh_limited(64).is_empty());

        // Centre décoré et éclairé : lui seul est demandé.
        world.finish_decoration((0, 0), &[], true);
        let ready = world.sections_without_mesh_limited(64);
        assert_eq!(ready, vec![SectionKey::at(0, 0, 18)]);

        // Voisin décoré mais lumière en attente : pas demandé.
        world.finish_decoration((1, 0), &[], true);
        world.light_pending.insert((1, 0));
        let waiting = world.sections_without_mesh_limited(64);
        assert!(
            waiting.is_empty(),
            "chunk dont la lumière est en attente maillé trop tôt : {waiting:?}"
        );

        // Lumière prête : il est demandé.
        world.light_pending.remove(&(1, 0));
        assert_eq!(
            world.sections_without_mesh_limited(64),
            vec![SectionKey::at(1, 0, 18)]
        );

        // Voisin décoré mais jamais éclairé (`light_init == false`) : pas
        // demandé non plus.
        let mut unlit = Chunk::new(-1, 0);
        unlit.set_block(0, 300, 0, BLOCK_STONE);
        world
            .chunks
            .insert((-1, 0), Arc::new(Mutex::new(unlit)));
        world.finish_decoration((-1, 0), &[], true);
        assert!(world.sections_without_mesh_limited(64).is_empty());
    }

    /// **Budget des sections sales** : les plus proches d'abord, au plus
    /// `max`, le reliquat reste dans la file (aucune perte) et les chunks pas
    /// encore éclairés attendent.
    #[test]
    fn dirty_section_budget_is_nearest_first() {
        let mut world = World::with_seed(37);
        let mut expected: HashSet<SectionKey> = HashSet::new();
        for cx in -2..=2 {
            for cz in -2..=2 {
                let sk = SectionKey::at(cx, cz, 18);
                world.dirty_sections.insert(sk);
                expected.insert(sk);
            }
        }
        world.light_pending.insert((2, 2));

        let first = world.take_dirty_sections_prioritized((0, 0), 4);
        assert_eq!(first.len(), 4, "budget respecté");
        assert_eq!(
            first[0],
            SectionKey::at(0, 0, 18),
            "le plus proche d'abord"
        );
        for sk in &first {
            assert!(
                !world.dirty_sections.contains(sk),
                "section prélevée encore en file"
            );
            assert!(world.mesh_requested_sections.contains(sk));
            assert!(
                crate::world::streaming::chunk_distance2(sk.chunk_key(), (0, 0)) <= 1,
                "les 4 premiers sont les plus proches : {sk:?}"
            );
        }
        assert!(
            world.dirty_sections.contains(&SectionKey::at(2, 2, 18)),
            "section non éclairée conservée en file"
        );

        let mut taken: Vec<SectionKey> = first;
        // Vider la file par appels successifs : tout finit par sortir, une
        // seule fois, une fois la lumière du chunk (2,2) prête.
        world.light_pending.remove(&(2, 2));
        for _ in 0..8 {
            taken.extend(world.take_dirty_sections_prioritized((0, 0), 4));
        }
        assert!(world.dirty_sections.is_empty(), "file vidée");
        assert_eq!(taken.len(), expected.len(), "aucune section perdue/dupliquée");
        assert_eq!(taken.iter().copied().collect::<HashSet<_>>(), expected);
    }

    /// **Décoration terminée** : le chunk lui-même est sale même si aucune
    /// feature n'a écrit dedans (plaine/océan), sinon son terrain ne serait
    /// jamais maillé par le chemin asynchrone.
    #[test]
    fn finish_decoration_marks_all_non_empty_sections_dirty() {
        let mut world = World::with_seed(38);
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(0, 300, 0, BLOCK_STONE); // section 18
        chunk.set_block(0, 100, 0, BLOCK_STONE); // section 6
        chunk.mark_light_initialized();
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(chunk)));
        world.dirty_sections.clear();

        world.finish_decoration((0, 0), &[], true);
        assert!(world.decorated.contains(&(0, 0)));
        assert!(world.dirty_sections.contains(&SectionKey::at(0, 0, 18)));
        assert!(world.dirty_sections.contains(&SectionKey::at(0, 0, 6)));
        assert!(
            !world.dirty_sections.contains(&SectionKey::at(0, 0, 0)),
            "les sections vides ne sont pas salies"
        );
    }

    /// Clés d'un carré de rayon `r` autour de `(0, 0)`.
    fn square_keys(r: i32) -> HashSet<ChunkKey> {
        let mut keys = HashSet::new();
        for cx in -r..=r {
            for cz in -r..=r {
                keys.insert((cx, cz));
            }
        }
        keys
    }

    fn center_of(cx: i32, cz: i32) -> Point3<f32> {
        Point3::new(
            cx as f32 * CHUNK_SIZE_X as f32 + 0.5,
            70.0,
            cz as f32 * CHUNK_SIZE_Z as f32 + 0.5,
        )
    }

    /// Fait avancer le streaming asynchrone jusqu'à ce que `expected` soit
    /// entièrement chargé et qu'aucun job ne soit en vol. Vérifie au passage
    /// la borne de backpressure (`in_flight ≤ 2 × threads`).
    fn drive_async(world: &mut World, pos: Point3<f32>, expected: &HashSet<ChunkKey>) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            world.update_around_player(pos);
            let cap = world
                .async_generator
                .as_ref()
                .map(|pool| pool.capacity())
                .unwrap_or_else(|| crate::world::streaming::default_async_threads() * 2);
            assert!(
                world.async_in_flight() <= cap,
                "backpressure : {} jobs en vol > cap {cap}",
                world.async_in_flight()
            );
            if expected.iter().all(|k| world.chunks.contains_key(k)) && world.async_in_flight() == 0
            {
                // Un dernier appel déclenche la décoration différée (cible
                // complète) ; il est idempotent ensuite.
                world.update_around_player(pos);
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timeout : génération asynchrone incomplète ({} chunks)",
                world.chunks.len()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Défaut : le mode asynchrone est désactivé et le chemin synchrone garde
    /// exactement son comportement (tout générer en un appel, sans pool).
    #[test]
    fn async_generation_disabled_by_default_is_legacy() {
        let mut world = World::with_seed(90);
        assert!(!world.async_generation);
        assert!(!world.async_generation_enabled());
        assert_eq!(world.async_generation_threads(), 0);
        assert!(world.async_generator.is_none(), "aucun pool dans `new`");
        world.render_distance = 2;
        world.update_around_player(center_of(0, 0));
        assert_eq!(world.chunks.len(), square_keys(2).len());
        assert_eq!(world.async_inserted_chunks, 0);
        assert!(world.async_generator.is_none(), "pool jamais créé");
    }

    /// Mode asynchrone avec petit rayon : les mêmes chunks finissent par être
    /// chargés, et le résultat est identique au chemin synchrone (mêmes blocs,
    /// même décoration).
    #[test]
    fn async_generation_loads_same_chunks_as_sync() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let expected = square_keys(2);

        let mut sync = World::with_seed(91);
        sync.render_distance = 2;
        sync.update_around_player(center_of(0, 0));
        assert_eq!(sync.chunks.len(), expected.len());

        let mut asynchronous = World::with_seed(91);
        asynchronous.render_distance = 2;
        asynchronous.set_async_generation_threads(2);
        asynchronous.set_async_generation(true);
        drive_async(&mut asynchronous, center_of(0, 0), &expected);

        assert_eq!(
            asynchronous.chunks.keys().copied().collect::<HashSet<_>>(),
            expected
        );
        assert_eq!(asynchronous.decorated, sync.decorated);
        for key in &expected {
            let a = asynchronous.chunks[key].lock().unwrap();
            let b = sync.chunks[key].lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    for y in 0..CHUNK_SIZE_Y {
                        assert_eq!(
                            a.get_state(x, y, z),
                            b.get_state(x, y, z),
                            "état différent en {key:?} ({x},{y},{z})"
                        );
                        assert_eq!(
                            a.get_light(x, y, z),
                            b.get_light(x, y, z),
                            "lumière différente en {key:?} ({x},{y},{z})"
                        );
                    }
                }
            }
        }
    }

    /// La décoration asynchrone priorise les chunks les plus proches du
    /// joueur (`last_center`) au lieu de l'ordre lexicographique `(x, z)` :
    /// en déplacement, les nouveaux chunks à +X/+Z ne restent plus derrière
    /// tout l'arriéré des coordonnées négatives.
    #[test]
    fn take_decorate_ready_prioritizes_nearest_to_player() {
        let mut world = World::with_seed(95);
        for cx in -2..=8 {
            for cz in -2..=8 {
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
            }
        }
        world.last_center = Some((3, 3));
        let first = world.take_decorate_ready(1);
        assert_eq!(first, vec![(3, 3)], "le chunk du joueur d'abord");
        let second = world.take_decorate_ready(1);
        assert_eq!(
            second,
            vec![(2, 3)],
            "puis distance² 1, ordre (x, z) déterministe (et non lexicographique global)"
        );
        assert!(world.decorate_in_flight.contains(&(3, 3)));
        assert!(world.decorate_in_flight.contains(&(2, 3)));
    }

    /// Superflat natif : les workers asynchrones posent directement les
    /// couches du preset, marquent les chunks `decorated` et **aucune feature**
    /// (arbre, champignon…) n'est appliquée par la décoration asynchrone.
    #[test]
    fn superflat_native_generation_has_layers_and_no_features() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let expected = square_keys(1);
        let mut world = World::with_seed(777);
        world.set_superflat(true);
        world.render_distance = 1;
        world.set_chunk_budget(Some(16));
        world.set_async_generation_threads(2);
        world.set_async_generation(true);
        world.set_async_decoration(true);
        drive_async(&mut world, center_of(0, 0), &expected);
        assert_eq!(
            world.chunks.len(),
            expected.len(),
            "tous les chunks plats chargés"
        );
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();
        for key in &expected {
            assert!(
                world.decorated.contains(key),
                "chunk plat {key:?} marqué décoré dès sa génération"
            );
            let chunk = world.chunks[key].lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    assert_eq!(chunk.get_block(x, 0, z), bedrock, "bedrock y=0");
                    assert_eq!(
                        chunk.get_block(x, 1, z),
                        crate::world::chunk::BLOCK_DIRT,
                        "dirt y=1"
                    );
                    assert_eq!(
                        chunk.get_block(x, 2, z),
                        crate::world::chunk::BLOCK_DIRT,
                        "dirt y=2"
                    );
                    assert_eq!(
                        chunk.get_block(x, 3, z),
                        crate::world::chunk::BLOCK_GRASS_BLOCK,
                        "herbe y=3"
                    );
                    // Aucune feature (arbre/champignon/fleur) au-dessus du plat.
                    for y in 4..CHUNK_SIZE_Y {
                        assert_eq!(
                            chunk.get_block(x, y, z),
                            BLOCK_AIR,
                            "bloc non-air {key:?} ({x},{y},{z}) : feature interdite en superflat"
                        );
                    }
                }
            }
        }
        // Le générateur asynchrone a été créé avec l'option superflat.
        assert!(world.superflat);
    }

    /// Superflat personnalisé (couches `FlatLevelGeneratorSettings`) : les
    /// workers asynchrones posent les blocs fournis (bas → haut) et recréent
    /// le pool quand les couches changent.
    #[test]
    fn superflat_native_generation_custom_layers() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let sand = crate::minecraft_data::id_by_name("sand").unwrap();
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();
        let layers = vec![bedrock, stone, stone, sand];
        let expected = square_keys(1);
        let mut world = World::with_seed(778);
        world.set_superflat(true);
        world.set_flat_layers(Some(layers.clone()));
        world.render_distance = 1;
        world.set_chunk_budget(Some(16));
        world.set_async_generation_threads(2);
        world.set_async_generation(true);
        drive_async(&mut world, center_of(0, 0), &expected);
        assert_eq!(world.chunks.len(), expected.len());
        let pool = world.async_generator.as_ref().expect("pool asynchrone");
        assert_eq!(pool.flat_layers(), Some(layers.as_slice()));
        for key in &expected {
            let chunk = world.chunks[key].lock().unwrap();
            for x in 0..CHUNK_SIZE_X {
                for z in 0..CHUNK_SIZE_Z {
                    assert_eq!(chunk.get_block(x, 0, z), bedrock, "bedrock y=0");
                    assert_eq!(chunk.get_block(x, 1, z), stone, "stone y=1");
                    assert_eq!(chunk.get_block(x, 2, z), stone, "stone y=2");
                    assert_eq!(chunk.get_block(x, 3, z), sand, "sand y=3");
                    assert_eq!(chunk.get_block(x, 4, z), BLOCK_AIR, "air y=4");
                }
            }
        }
        // Nouveau jeu de couches → pool recréé avec les nouvelles couches.
        let mut world = World::with_seed(779);
        world.set_superflat(true);
        world.set_flat_layers(Some(vec![bedrock]));
        world.render_distance = 0;
        world.set_chunk_budget(Some(8));
        world.set_async_generation_threads(1);
        world.set_async_generation(true);
        let expected = square_keys(0);
        drive_async(&mut world, center_of(0, 0), &expected);
        let chunk = world.chunks[&(0, 0)].lock().unwrap();
        assert_eq!(chunk.get_block(0, 0, 0), bedrock);
        assert_eq!(chunk.get_block(0, 1, 0), BLOCK_AIR);
    }

    /// Un résultat produit pour une ancienne époque (joueur déplacé) est jeté,
    /// jamais inséré : aucun chunk fantôme hors de la zone courante.
    #[test]
    fn async_generation_discards_stale_results() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(92);
        world.render_distance = 0;
        world.set_async_generation_threads(1);
        world.set_async_generation(true);

        // Époque A : demande (0,0), sans drainer (le résultat reste au canal).
        world.update_around_player(center_of(0, 0));
        // Époque B : joueur très loin ; (0,0) sort de la zone désirée.
        let far = center_of(8, 8);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            world.update_around_player(far);
            if world.async_stale_result_count() > 0 {
                break;
            }
            assert!(Instant::now() < deadline, "aucun résultat obsolète reçu");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            !world.chunks.contains_key(&(0, 0)),
            "résultat d'une ancienne époque inséré"
        );
        let only_far: HashSet<ChunkKey> = std::iter::once((8, 8)).collect();
        drive_async(&mut world, far, &only_far);
        assert_eq!(world.chunks.len(), 1);
        assert!(world.chunks.contains_key(&(8, 8)));
    }

    /// Aucun doublon : les appels répétés (y compris quand un job est déjà en
    /// vol) ne réinsèrent ni ne régénèrent une clé déjà chargée.
    #[test]
    fn async_generation_never_inserts_duplicates() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let expected = square_keys(1);
        let mut world = World::with_seed(93);
        world.render_distance = 1;
        // Configuration du jeu : budget de comptage actif (chemin « streaming »
        // avec décoration bornée par frame).
        world.set_chunk_budget(Some(4));
        world.set_async_generation_threads(2);
        world.set_async_generation(true);
        drive_async(&mut world, center_of(0, 0), &expected);

        let inserted = world.async_inserted_chunks;
        assert_eq!(inserted, expected.len() as u64);
        for _ in 0..8 {
            world.update_around_player(center_of(0, 0));
        }
        assert_eq!(world.chunks.len(), expected.len(), "aucun doublon");
        assert_eq!(
            world.async_inserted_chunks, inserted,
            "aucune réinsertion après chargement complet"
        );
        assert_eq!(
            world.chunks.keys().copied().collect::<HashSet<_>>(),
            expected
        );
    }

    /// La couronne de **préchargement** (`stream_margin`) est insérée par le
    /// chemin asynchrone, pas rejetée comme « hors zone » : la zone désirée du
    /// drain est distance de rendu + marge, comme celle des jobs soumis. Avant
    /// ce correctif, chaque chunk de marge était régénéré puis jeté en boucle.
    #[test]
    fn async_preload_margin_chunks_are_inserted_not_rejected() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(94);
        world.render_distance = 1;
        world.stream_margin = 1;
        world.set_chunk_budget(Some(16));
        world.set_async_generation_threads(2);
        world.set_async_generation(true);
        let expected = square_keys(2);
        drive_async(&mut world, center_of(0, 0), &expected);
        assert!(
            expected.iter().all(|k| world.chunks.contains_key(k)),
            "chunks de marge absents : {} / {}",
            world.chunks.len(),
            expected.len()
        );
        assert_eq!(
            world.async_stale_result_count(),
            0,
            "aucun résultat de marge rejeté"
        );
    }

    /// Start de village (premier trouvé) pour la graine : évite de scanner au
    /// hasard les chunks dans les tests.
    fn test_village_start(seed: i64) -> VillageStartInfo {
        crate::world::gen::with_world_gen(seed, |gen| {
            let set = *gen
                .structures
                .set_by_short
                .get("villages")
                .expect("set villages");
            let spacing = gen.structures.sets[set].placement.spacing().max(1);
            for i in -8..=8 {
                for j in -8..=8 {
                    let (cx, cz) = gen.structures.sets[set].placement.potential_chunk(
                        gen.structures.seed,
                        i * spacing,
                        j * spacing,
                    );
                    let Some(start) = gen.structure_start_for_set(set, cx, cz) else {
                        continue;
                    };
                    if !gen.structures.structures[start.structure]
                        .short
                        .starts_with("village_")
                    {
                        continue;
                    }
                    if let Some(info) = gen
                        .village_starts_for_chunk(cx, cz)
                        .into_iter()
                        .find(|v| v.start_chunk == (cx, cz))
                    {
                        return info;
                    }
                }
            }
            panic!("aucun village pour la graine {seed}");
        })
        .expect("données worldgen")
    }

    /// Génère tous les chunks de la boîte d'un village (le start et ses voisins).
    fn generate_village_chunks(world: &mut World, village: &VillageStartInfo) {
        let b = village.bounds;
        for cx in b.min_x.div_euclid(16)..=b.max_x.div_euclid(16) {
            for cz in b.min_z.div_euclid(16)..=b.max_z.div_euclid(16) {
                world.get_or_create_chunk(cx, cz);
            }
        }
        // Le chunk de départ est toujours inclus.
        world.get_or_create_chunk(village.start_chunk.0, village.start_chunk.1);
    }

    /// **Villages générés** : un village produit ≥ 1 villageois en attente (puis
    /// drainé par l'app) et des POI (lits/établis/cloche) ; un rechargement du
    /// chunk ne duplique ni les POI ni les spawns.
    #[test]
    fn village_genere_villageois_et_poi_sans_doublon() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let village = test_village_start(42);
        let mut world = World::with_seed(42);
        generate_village_chunks(&mut world, &village);

        assert!(
            world
                .pending_village_spawns()
                .iter()
                .any(|v| v.start_chunk == village.start_chunk),
            "le start du village est en attente de villageois"
        );
        assert!(
            world
                .pending_village_spawns()
                .iter()
                .all(|v| v.villagers >= 1),
            "chaque village demande ≥ 1 villageois"
        );
        assert!(!world.pois().is_empty(), "POI de village enregistrés");
        assert!(
            world.pois().iter().any(|p| p.kind == PoiType::Home),
            "au moins un lit (Home)"
        );

        let drained = world.drain_pending_village_spawns();
        assert!(
            drained.iter().any(|v| v.start_chunk == village.start_chunk),
            "le drain renvoie le village"
        );
        assert!(world.pending_village_spawns().is_empty());

        // Rechargement simulé : le chunk est retiré puis régénéré. Le start et
        // les POI sont déjà connus → aucune nouvelle mise en attente.
        let pois_before = world.pois().len();
        let pending_before = world.pending_village_spawns().len();
        world.chunks.remove(&village.start_chunk);
        world.get_or_create_chunk(village.start_chunk.0, village.start_chunk.1);
        world.get_or_create_chunk(village.start_chunk.0, village.start_chunk.1);
        assert_eq!(
            world.pending_village_spawns().len(),
            pending_before,
            "aucun spawn dupliqué au rechargement"
        );
        assert_eq!(world.pois().len(), pois_before, "aucun POI dupliqué");
    }

    /// La génération des villages et l'enregistrement des POI sont
    /// **déterministes** pour une même graine.
    #[test]
    fn village_poi_et_spawns_deterministes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let village = test_village_start(42);
        let setup = || {
            let mut world = World::with_seed(42);
            generate_village_chunks(&mut world, &village);
            let mut pois: Vec<(Pos, String)> = world
                .pois()
                .iter()
                .map(|p| (p.pos, format!("{:?}", p.kind)))
                .collect();
            pois.sort();
            (pois, world.pending_village_spawns().to_vec())
        };
        let (pois_a, pending_a) = setup();
        let (pois_b, pending_b) = setup();
        assert_eq!(pois_a, pois_b, "mêmes POI");
        assert_eq!(pending_a, pending_b, "mêmes spawns en attente");
    }

    /// Le balayage optimisé des PoI de village (sections non vides + table
    /// dense de blocs + bornes x/z des starts) rend exactement le même résultat,
    /// dans le même ordre, que le balayage complet historique.
    #[test]
    fn scan_poi_village_equivaut_au_balayage_complet() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let village = test_village_start(42);
        let mut world = World::with_seed(42);
        generate_village_chunks(&mut world, &village);
        let b = village.bounds;
        let mut chunks_checked = 0usize;
        let mut total = 0usize;
        for cx in b.min_x.div_euclid(16)..=b.max_x.div_euclid(16) {
            for cz in b.min_z.div_euclid(16)..=b.max_z.div_euclid(16) {
                let key = (cx, cz);
                let Some(arc) = world.chunks.get(&key).cloned() else {
                    continue;
                };
                let starts = world.village_starts_for_chunk(cx, cz);
                if starts.is_empty() {
                    continue;
                }
                let chunk = arc.lock().unwrap();
                let min_x = cx * 16;
                let min_z = cz * 16;
                let mut old = Vec::new();
                for ly in 0..CHUNK_SIZE_Y {
                    for lx in 0..CHUNK_SIZE_X {
                        for lz in 0..CHUNK_SIZE_Z {
                            let state = chunk.get_state(lx, ly, lz);
                            if state == 0 {
                                continue;
                            }
                            let name = crate::world::chunk::block_name(
                                crate::world::block::block_of_state(state),
                            );
                            let Some(kind) = village_poi_type(name) else {
                                continue;
                            };
                            let x = min_x + lx as i32;
                            let z = min_z + lz as i32;
                            if starts.iter().any(|v| {
                                x >= v.bounds.min_x
                                    && x <= v.bounds.max_x
                                    && z >= v.bounds.min_z
                                    && z <= v.bounds.max_z
                            }) {
                                old.push((Pos::new(x, ly as i32, z), kind));
                            }
                        }
                    }
                }
                let new = scan_village_pois_in_chunk(&chunk, key, &starts);
                assert_eq!(new, old, "chunk {key:?}");
                chunks_checked += 1;
                total += new.len();
            }
        }
        assert!(chunks_checked > 0, "au moins un chunk de village balayé");
        assert!(total > 0, "des PoI de village attendus");
    }

    /// **Mesure reproductible** (`#[ignore]`) : balayage des PoI d'un chunk de
    /// village — ancien balayage 16×384×16 (nom de bloc + correspondance de
    /// chaînes par cellule) contre balayage à sections non vides + table dense.
    /// `cargo test --bin minecraft_rs --profile test bench_scan_poi_village -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_scan_poi_village() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let village = test_village_start(42);
        let mut world = World::with_seed(42);
        generate_village_chunks(&mut world, &village);
        // Choisit le chunk du village qui contient le plus de PoI (plus
        // représentatif que le seul chunk de départ, souvent sans PoI).
        let b = village.bounds;
        let mut key = village.start_chunk;
        let mut best_count = 0usize;
        for cx in b.min_x.div_euclid(16)..=b.max_x.div_euclid(16) {
            for cz in b.min_z.div_euclid(16)..=b.max_z.div_euclid(16) {
                let Some(arc) = world.chunks.get(&(cx, cz)).cloned() else {
                    continue;
                };
                let starts = world.village_starts_for_chunk(cx, cz);
                if starts.is_empty() {
                    continue;
                }
                let chunk = arc.lock().unwrap();
                let n = scan_village_pois_in_chunk(&chunk, (cx, cz), &starts).len();
                if n > best_count {
                    best_count = n;
                    key = (cx, cz);
                }
            }
        }
        let starts = world.village_starts_for_chunk(key.0, key.1);
        let arc = world.chunks.get(&key).expect("chunk village").clone();
        let chunk = arc.lock().unwrap();
        let min_x = key.0 * 16;
        let min_z = key.1 * 16;
        let old_scan = || -> Vec<(Pos, PoiType)> {
            let mut found = Vec::new();
            for ly in 0..CHUNK_SIZE_Y {
                for lx in 0..CHUNK_SIZE_X {
                    for lz in 0..CHUNK_SIZE_Z {
                        let state = chunk.get_state(lx, ly, lz);
                        if state == 0 {
                            continue;
                        }
                        let name = crate::world::chunk::block_name(
                            crate::world::block::block_of_state(state),
                        );
                        let Some(kind) = village_poi_type(name) else {
                            continue;
                        };
                        let x = min_x + lx as i32;
                        let z = min_z + lz as i32;
                        if starts.iter().any(|v| {
                            x >= v.bounds.min_x
                                && x <= v.bounds.max_x
                                && z >= v.bounds.min_z
                                && z <= v.bounds.max_z
                        }) {
                            found.push((Pos::new(x, ly as i32, z), kind));
                        }
                    }
                }
            }
            found
        };
        let a = old_scan();
        let b = scan_village_pois_in_chunk(&chunk, key, &starts);
        assert_eq!(a, b);
        let iterations = 20usize;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..iterations {
                std::hint::black_box(old_scan());
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for _ in 0..iterations {
                std::hint::black_box(scan_village_pois_in_chunk(&chunk, key, &starts));
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "[SCAN-POI] {iterations} balayages de chunk village : complet {best_old:.2} ms → optimisé {best_new:.2} ms (×{:.1}, {} PoI)",
            best_old / best_new.max(1e-9),
            b.len()
        );
        assert!(best_new < best_old);
    }

    /// **Batch lumière/dirty** : après `decorate_all`, tout chunk dont les blocs
    /// ont changé est marqué sale **et** présent une seule fois dans la file de
    /// lumière. Régression : le marquage était appliqué par job (régions 3×3
    /// recouvrantes) ; il est désormais dédupliqué en fin de passe.
    #[test]
    fn decoration_batch_marks_written_chunks() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let hash_chunk = |chunk: &Chunk| {
            let mut h = 0xcbf29ce484222325u64;
            for i in 0..Chunk::block_count() {
                h ^= chunk.state_at_index(i) as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
            h
        };
        let mut world = World::with_seed(42);
        world.render_distance = 3;
        let keys: Vec<ChunkKey> = (-3..=3)
            .flat_map(|cx| (-3..=3).map(move |cz| (cx, cz)))
            .collect();
        for &key in &keys {
            world.get_or_create_chunk(key.0, key.1);
        }
        let mut before = HashMap::new();
        for &key in &keys {
            let arc = world.chunks.get(&key).cloned().expect("chunk chargé");
            let mut chunk = arc.lock().unwrap();
            before.insert(key, hash_chunk(&chunk));
            // Neutralise l'état laissé par la génération : seul le marquage de
            // la décoration doit être observé ensuite.
            chunk.dirty = false;
        }
        world.light_pending.clear();
        world.light_dirty = false;

        world.decorate_all();

        let mut changed = 0usize;
        for &key in &keys {
            let arc = world.chunks.get(&key).cloned().expect("chunk chargé");
            let chunk = arc.lock().unwrap();
            if hash_chunk(&chunk) != before[&key] {
                changed += 1;
                assert!(chunk.dirty, "chunk décoré {key:?} marqué sale");
                assert!(
                    world.light_pending.contains(&key),
                    "chunk décoré {key:?} dans la file de lumière"
                );
            }
        }
        assert!(changed > 0, "la décoration a modifié des chunks");
        assert!(
            world
                .light_pending
                .iter()
                .all(|k| world.chunks.contains_key(k)),
            "aucune clé de lumière fantôme"
        );
    }

    /// Mesure (diagnostic, ignorée par défaut) : compare le balayage de
    /// maillage **historique** (liste triée globale + verrou de chaque colonne,
    /// reconstruite à chaque insertion) au balayage par anneaux avec colonnes
    /// complètes sautées, dans un monde de rayon 10 déjà maillé où une section
    /// frontière reste à demander à chaque frame.
    ///
    /// `cargo test -j2 --bin minecraft_rs measure_mesh_scan -- --ignored --nocapture`
    #[test]
    #[ignore = "mesure manuelle"]
    fn measure_mesh_scan_cost() {
        fn legacy_scan(world: &mut World, max: usize) -> usize {
            let mut keys: Vec<ChunkKey> = world.chunks.keys().copied().collect();
            keys.sort_unstable();
            let radius = world.render_distance;
            let mut out = 0usize;
            for (cx, cz) in keys {
                if out >= max {
                    break;
                }
                if let Some((ccx, ccz)) = world.last_center {
                    if (cx - ccx).abs() > radius || (cz - ccz).abs() > radius {
                        continue;
                    }
                }
                let Some(arc) = world.chunks.get(&(cx, cz)).cloned() else {
                    continue;
                };
                let Ok(chunk) = arc.lock() else {
                    continue;
                };
                for sy in 0..SECTION_COUNT {
                    let key = SectionKey::at(cx, cz, sy);
                    if world.meshed_sections.contains(&key) {
                        continue;
                    }
                    if chunk.section_is_empty(sy) {
                        world.meshed_sections.insert(key);
                    } else {
                        out += 1;
                        if out >= max {
                            break;
                        }
                    }
                }
            }
            out
        }

        let rd = 10i32;
        let mut world = World::with_seed(7);
        world.render_distance = rd;
        world.stream_margin = 0;
        world.set_chunk_budget(Some(0));
        for cx in -(rd + 1)..=(rd + 1) {
            for cz in -(rd + 1)..=(rd + 1) {
                let mut chunk = Chunk::new(cx, cz);
                chunk.set_block(0, 300, 0, BLOCK_STONE);
                chunk.mark_light_initialized();
                world.decorated.insert((cx, cz));
                world.chunks.insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        world.update_around_player(Point3::new(0.5, 70.0, 0.5));
        // Tout l'intérieur est maillé, sauf une section à la frontière (10,10).
        for key in world.chunks.keys().copied().collect::<Vec<_>>() {
            for sy in 0..SECTION_COUNT {
                world.meshed_sections.insert(SectionKey::at(key.0, key.1, sy));
            }
            world.meshed_chunks.insert(key);
        }
        let frontier = SectionKey::at(rd, rd, 18);

        let mut legacy_total = 0usize;
        let start = Instant::now();
        for _ in 0..100 {
            world.meshed_sections.remove(&frontier);
            legacy_total += legacy_scan(&mut world, 8);
        }
        let legacy = start.elapsed();

        let mut new_total = 0usize;
        let start = Instant::now();
        for _ in 0..100 {
            // Simule une nouvelle colonne frontière à demander à chaque frame.
            world.meshed_sections.remove(&frontier);
            world.mesh_requested_sections.remove(&frontier);
            world.mesh_complete_chunks.remove(&(rd, rd));
            new_total += world.sections_without_mesh_limited(8).len();
        }
        let optimized = start.elapsed();
        eprintln!(
            "[MEASURE] balayage x100 (rd={rd}, {} chunks) : historique {legacy:?} \
             ({legacy_total} sections), anneaux {optimized:?} ({new_total} sections)",
            world.chunks.len()
        );
    }

    /// **Re-maillage après décoration** : une section déjà maillée dont le
    /// chunk est modifié par une feature doit être redemandée, sinon les arbres
    /// n'apparaissent jamais dans les chunks streamés maillés trop tôt.
    #[test]
    fn decoration_marks_non_empty_sections_dirty() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(42);
        world.render_distance = 2;
        let keys: Vec<ChunkKey> = (-2..=2)
            .flat_map(|cx| (-2..=2).map(move |cz| (cx, cz)))
            .collect();
        for &key in &keys {
            world.get_or_create_chunk(key.0, key.1);
        }
        world.dirty_sections.clear();
        world.decorate_all();
        assert!(
            !world.dirty_sections.is_empty(),
            "la décoration doit salir des sections"
        );
        for sk in &world.dirty_sections {
            let arc = world
                .chunks
                .get(&sk.chunk_key())
                .cloned()
                .expect("section sale d'un chunk chargé");
            let chunk = arc.lock().unwrap();
            assert!(
                !chunk.section_is_empty(sk.sy as usize),
                "seule une section non vide est salie : {sk:?}"
            );
        }
    }

    /// `World::register_pending_containers` consomme les deux files de block
    /// entities de structure : NBT de templates (canal
    /// `gen::structure::template`) et tables `pending_loot` (y worldgen
    /// converti en y local moteur).
    #[test]
    fn register_pending_block_entities_materializes_template_nbt_and_loot() {
        use crate::world::block_entity;
        use crate::world::gen::nbt::Tag;
        use crate::world::gen::structure::template;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        block_entity::clear_pending_chest_loot();
        template::clear_pending_block_entities();

        let seed = 7_654_321_i64;
        let mut world = World::with_seed_i64(seed);
        let key = (0, 0);
        world
            .chunks
            .insert(key, Arc::new(Mutex::new(Chunk::new(key.0, key.1))));
        let sign = crate::minecraft_data::id_by_name("oak_sign").unwrap();
        let chest = crate::minecraft_data::id_by_name("chest").unwrap();
        world.set_state_world(5, 200, 6, crate::world::block::default_state(sign));
        world.set_state_world(1, 100, 1, crate::world::block::default_state(chest));

        let nbt = Tag::Compound(vec![(
            "front_text".to_string(),
            Tag::Compound(vec![(
                "messages".to_string(),
                Tag::List(vec![Tag::String("{\"text\":\"Salut\"}".into())]),
            )]),
        )]);
        template::set_pending_block_entity(
            Dimension::Overworld,
            seed,
            (5, 200, 6),
            nbt,
        );
        // Coffre procédural : table en y **worldgen** (`min_y = -64`, y local
        // 100 => y worldgen 36).
        block_entity::set_pending_chest_loot((1, 36, 1), "chests/desert_pyramid");
        world.register_pending_containers(key);

        match block_entity::get((5, 200, 6)) {
            Some(block_entity::BlockEntity::Sign(s)) => {
                assert_eq!(s.front[0], "Salut");
            }
            other => panic!("panneau attendu, obtenu {other:?}"),
        }
        match block_entity::get((1, 100, 1)) {
            Some(block_entity::BlockEntity::Chest(c)) => {
                let expected = crate::minecraft_data::loot::index_of("chests/desert_pyramid")
                    .expect("table");
                assert_eq!(c.loot_table, Some(expected));
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
         block_entity::clear_registry();
        block_entity::clear_pending_chest_loot();
        template::clear_pending_block_entities();
    }

    #[test]
    fn chunk_hasher_stable_et_distinct_sur_cles_voisines() {
        use std::hash::{Hash, Hasher};
        let h = |k: ChunkKey| {
            let mut hasher = ChunkHasher::default();
            k.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(h((0, 0)), h((0, 0)));
        assert_eq!(h((-1, 2)), h((-1, 2)));
        assert_ne!(h((0, 0)), h((0, 1)));
        assert_ne!(h((0, 0)), h((1, 0)));
        assert_ne!(h((1, 1)), h((0, 0)));
    }

    #[test]
    fn chunk_hasher_bytes_stable_et_distincts() {
        use std::hash::Hasher;
        let h = |s: &str| {
            let mut hasher = ChunkHasher::default();
            Hasher::write(&mut hasher, s.as_bytes());
            hasher.finish()
        };
        assert_eq!(h("generic_0"), h("generic_0"));
        for s in ["generic_0", "generic_00", "a", "b", "explosion_15", "creeper_spawn_egg"] {
            let mut hasher = ChunkHasher::default();
            std::hash::Hash::hash(&s, &mut hasher);
            assert_eq!(hasher.finish(), {
                let mut again = ChunkHasher::default();
                std::hash::Hash::hash(&s, &mut again);
                again.finish()
            });
        }
        let names = ["generic_0", "generic_1", "explosion_0", "sga_a", "cherry_11", ""];
        for (i, a) in names.iter().enumerate() {
            for (j, b) in names.iter().enumerate() {
                if i != j {
                    assert_ne!(h(a), h(b), "{a:?} vs {b:?}");
                }
            }
        }
    }

    /// Le maillage d'une section avec les bordures en **bande** (`±1` autour
    /// de la fenêtre de runs) est identique champ pour champ au maillage avec
    /// les bordures complètes, sur un terrain généré 3×3.
    #[test]
    fn maillage_section_bande_egale_maillage_complet() {
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(42);
        for cx in -1..=1 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        world.flush_light();
        let full = world.neighbor_borders_raw((0, 0));
        let chunk = world.get_chunk(0, 0).unwrap();
        let chunk = chunk.lock().unwrap();
        let mut nonempty = 0usize;
        for sy in 0..crate::world::world::SECTION_COUNT as u8 {
            let band = world.neighbor_borders_band((0, 0), sy);
            let a = crate::world::mesher::GreedyMesher::mesh_section_with_borders(&chunk, &full, sy);
            let b = crate::world::mesher::GreedyMesher::mesh_section_with_borders(&chunk, &band, sy);
            assert_eq!(a.origin, b.origin, "origine sy={sy}");
            assert_eq!(a.opaque_vertices, b.opaque_vertices, "sommets opaques sy={sy}");
            assert_eq!(a.opaque_indices, b.opaque_indices, "indices opaques sy={sy}");
            assert_eq!(a.cutout_vertices, b.cutout_vertices, "sommets cutout sy={sy}");
            assert_eq!(a.cutout_indices, b.cutout_indices, "indices cutout sy={sy}");
            assert_eq!(a.transparent_vertices, b.transparent_vertices, "sommets transparents sy={sy}");
            assert_eq!(a.transparent_indices, b.transparent_indices, "indices transparents sy={sy}");
            assert_eq!(a.quad_count, b.quad_count, "quads sy={sy}");
            if a.vertex_count > 0 {
                nonempty += 1;
            }
        }
        assert!(nonempty > 0, "le terrain 3×3 a des sections non vides");
    }

    /// `block_state_light_world` donne exactement les mêmes bloc, état et
    /// lumière que les trois accesseurs séparés (chunk chargé, chunk absent,
    /// y hors bornes).
    #[test]
    fn bloc_etat_lumiere_groupe_equivaut_aux_accesseurs() {
        let mut world = World::with_seed(5);
        world.get_or_create_chunk(0, 0);
        world.set_block_world(3, 70, 4, crate::world::chunk::BLOCK_STONE);
        let cases = [
            (3, 70, 4),
            (0, 0, 0),
            (15, 383, 15),
            (3, -1, 4),
            (3, 400, 4),
            (40, 70, 40),
        ];
        for (x, y, z) in cases {
            let separate = (
                world.get_block_world(x, y, z),
                world.get_state_world(x, y, z),
                world.get_light_world(x, y, z),
            );
            assert_eq!(
                world.block_state_light_world(x, y, z),
                separate,
                "position ({x},{y},{z})"
            );
        }
    }

    /// **Bench (ignoré)** : coût d'une édition de bloc intérieure
    /// (`set_state_world_no_update`, pierre ↔ terre, même propriétés de
    /// lumière, chunk éclairé) — point de passage de la décoration worldgen,
    /// des fluides et de `/setblock`.
    /// `cargo test --bin minecraft_rs --profile test bench_set_state_world -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_set_state_world() {
        assert!(crate::minecraft_data::init());
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let dirt = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("dirt").unwrap(),
        );
        let mut world = World::with_seed(42);
        world.get_or_create_chunk(0, 0);
        world.flush_light();
        // Réchauffe les tables paresseuses (lumière, portails, POI…).
        world.set_state_world_no_update(8, 100, 8, stone);
        let n = 200_000usize;
        let t = std::time::Instant::now();
        for i in 0..n {
            world.set_state_world_no_update(8, 100, 8, if i % 2 == 0 { dirt } else { stone });
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        // Bords de chunk (marquage des voisins) inclus dans une 2ᵉ mesure.
        let t = std::time::Instant::now();
        for i in 0..n {
            world.set_state_world_no_update(0, 100, 0, if i % 2 == 0 { dirt } else { stone });
        }
        let ms_border = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[SET-STATE] {n} éditions intérieures : {ms:.2} ms ({:.0} ns/édition), bords : {ms_border:.2} ms ({:.0} ns/édition)",
            ms * 1e6 / n as f64,
            ms_border * 1e6 / n as f64,
        );
        assert_eq!(world.get_state_world(8, 100, 8), if n % 2 == 0 { stone } else { dirt });
    }

    /// **Bench (ignoré)** : accès `get_state_world` / `get_block_world` sur
    /// une zone chargée (simulation des scans physiques/rendu/LOD).
    /// `cargo test --bin minecraft_rs --profile test bench_acces_bloc_monde -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_acces_bloc_monde() {
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(42);
        for cx in -2..=2 {
            for cz in -2..=2 {
                let arc = Arc::new(Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    for x in 0..16 {
                        for z in 0..16 {
                            for y in 0..80 {
                                c.set_block(x, y, z, if y < 60 { 1 } else { 0 });
                            }
                        }
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        let mut acc = 0u64;
        let n = 2_000_000usize;
        let t = std::time::Instant::now();
        for i in 0..n {
            let x = (i as i32 % 80) - 40;
            let z = ((i as i32 / 80) % 80) - 40;
            let y = (i as i32 % 90) - 5;
            acc = acc.wrapping_add(u64::from(world.get_state_world(x, y, z)));
        }
        let ms_state = t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        for i in 0..n {
            let x = (i as i32 % 80) - 40;
            let z = ((i as i32 / 80) % 80) - 40;
            let y = (i as i32 % 90) - 5;
            acc = acc.wrapping_add(u64::from(world.get_block_world(x, y, z)));
        }
        let ms_block = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[ACCES-BLOC] {n} get_state_world : {ms_state:.2} ms ({:.1} ns/appel), get_block_world : {ms_block:.2} ms ({:.1} ns/appel), acc={acc}",
            ms_state * 1e6 / n as f64,
            ms_block * 1e6 / n as f64
        );
    }

    /// **Bench (ignoré)** : copie des 4 bordures de voisins (`neighbor_borders_raw`,
    /// 4 × 16×384 blocs + lumière) pour une colonne à mailler.
    /// `cargo test --bin minecraft_rs --profile test bench_copier_bordures -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_copier_bordures() {
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(42);
        for cx in -1..=1 {
            for cz in -1..=1 {
                let arc = Arc::new(Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    for x in 0..16 {
                        for z in 0..16 {
                            for y in 0..80 {
                                c.set_block(x, y, z, if y < 60 { 1 } else { 8 });
                            }
                        }
                    }
                    for i in 0..crate::world::chunk::CHUNK_SIZE_Y * 16 {
                        c.set_light(i % 16, i / 16, 0, 0xAB);
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        let n = 2000usize;
        let mut acc = 0u64;
        let t = std::time::Instant::now();
        for _ in 0..n {
            let nb = world.neighbor_borders_raw((0, 0));
            acc = acc.wrapping_add(u64::from(nb.pos_x.as_ref().unwrap()[100]));
            acc = acc.wrapping_add(u64::from(nb.neg_z_light.as_ref().unwrap()[100]));
        }
        let ms_full = t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        for i in 0..n {
            let sy = (i % 24) as u8;
            let nb = world.neighbor_borders_band((0, 0), sy);
            acc = acc.wrapping_add(u64::from(nb.pos_x.as_ref().unwrap()[100]));
            acc = acc.wrapping_add(u64::from(nb.neg_z_light.as_ref().unwrap()[100]));
        }
        let ms_band = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[BORDURES] {n} complètes : {ms_full:.2} ms ({:.3} ms/colonne), bande section : {ms_band:.2} ms ({:.3} ms/section), acc={acc}",
            ms_full / n as f64,
            ms_band / n as f64
        );
    }

    /// **Bench (ignoré)** : bordures copiées dans une structure neuve
    /// (allocation de 12 `Box<[_]>`) contre une structure réutilisée (pool de
    /// l'`AsyncMesher` / `FocusGrid`), sur une bande de 66 lignes (édition
    /// typique) et une colonne complète (chargement).
    /// `cargo test --bin minecraft_rs --profile test bench_bordures_reutilisees -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_bordures_reutilisees() {
        assert!(crate::minecraft_data::init());
        let mut world = World::with_seed(42);
        for cx in -1..=1 {
            for cz in -1..=1 {
                let arc = Arc::new(Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    for x in 0..16 {
                        for z in 0..16 {
                            for y in 0..100 {
                                c.set_block(x, y, z, if y < 60 { 1 } else { 8 });
                            }
                        }
                    }
                    for i in 0..CHUNK_SIZE_Y * 16 {
                        c.set_light(i % 16, i / 16, 0, 0xAB);
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        let mut acc = 0u64;
        let n = 4000usize;
        for (label, y0, y1) in [("bande 66 lignes", 63usize, 129usize), ("colonne 384", 0, CHUNK_SIZE_Y)] {
            let t = std::time::Instant::now();
            for _ in 0..n {
                let nb = world.neighbor_borders_range((0, 0), y0, y1);
                acc = acc.wrapping_add(u64::from(nb.pos_x.as_ref().unwrap()[100]));
                acc = acc.wrapping_add(u64::from(nb.neg_z_light.as_ref().unwrap()[100]));
            }
            let ms_alloc = t.elapsed().as_secs_f64() * 1000.0;
            let mut reused = NeighborBorders::full_window(y0, y1 - y0);
            world.neighbor_borders_range_into((0, 0), y0, y1, &mut reused);
            let t = std::time::Instant::now();
            for _ in 0..n {
                world.neighbor_borders_range_into((0, 0), y0, y1, &mut reused);
                acc = acc.wrapping_add(u64::from(reused.pos_x.as_ref().unwrap()[100]));
                acc = acc.wrapping_add(u64::from(reused.neg_z_light.as_ref().unwrap()[100]));
            }
            let ms_reuse = t.elapsed().as_secs_f64() * 1000.0;
            println!(
                "[BORDURES-REUSE] {label}, {n} copies : neuve {ms_alloc:.2} ms ({:.3} ms/copie), réutilisée {ms_reuse:.2} ms ({:.3} ms/copie), gain ×{:.2}, acc={acc}",
                ms_alloc / n as f64,
                ms_reuse / n as f64,
                ms_alloc / ms_reuse.max(1e-9),
            );
        }
    }

    /// `World::fill_states_box` : lecture groupée (un verrou par chunk) —
    /// équivalence exacte avec `get_state_world` sur les bords de chunk, les
    /// chunks absents et les bornes verticales.
    #[test]
    fn fill_states_box_equivaut_get_state_world() {
        assert!(crate::minecraft_data::init());
        let mut world = World::new();
        for (cx, cz) in [(0, 0), (1, 0), (-1, 0)] {
            world
                .chunks
                .insert((cx, cz), Arc::new(std::sync::Mutex::new(Chunk::new(cx, cz))));
        }
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let glass = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("glass").unwrap(),
        );
        let coords = [
            (0, 0, 0, stone),
            (15, 0, 15, glass),
            (16, 0, 0, stone),
            (16, 2, 16, glass),
            (-1, 1, 5, stone),
            (31, 383, 0, stone),
        ];
        for (x, y, z, st) in coords {
            world.set_state_world(x, y, z, st);
        }
        let cases = [
            ([0, -1, 0], [16, 3, 16]),
            ([14, 0, 0], [17, 2, 16]),
            ([-2, 0, 0], [2, 384, 4]),
            ([15, 383, 15], [16, 400, 16]),
            ([10, 0, 10], [10, 0, 10]),
        ];
        for (min, max) in cases {
            let nx = (max[0] - min[0] + 1) as usize;
            let ny = (max[1] - min[1] + 1) as usize;
            let nz = (max[2] - min[2] + 1) as usize;
            let mut out = vec![0xFFFFu16; nx * ny * nz];
            world.fill_states_box(min, max, &mut out);
            for x in min[0]..=max[0] {
                for y in min[1]..=max[1] {
                    for z in min[2]..=max[2] {
                        let idx = ((x - min[0]) as usize * ny + (y - min[1]) as usize) * nz
                            + (z - min[2]) as usize;
                        assert_eq!(
                            out[idx],
                            world.get_state_world(x, y, z),
                            "écart en ({x}, {y}, {z}) boîte {min:?}..={max:?}"
                        );
                    }
                }
            }
        }
    }

    /// `World::get_light_world_batch` : équivalence exacte avec
    /// `get_light_world` (bords de chunk, chunks absents, y hors bornes,
    /// lumière distincte par position).
    #[test]
    fn get_light_world_batch_equivaut_get_light_world() {
        let mut world = World::new();
        for (cx, cz) in [(0, 0), (1, 0), (0, -1), (1, 1)] {
            world
                .chunks
                .insert((cx, cz), Arc::new(std::sync::Mutex::new(Chunk::new(cx, cz))));
        }
        let set = |world: &World, x: i32, y: i32, z: i32, light: u8| {
            let cx = x.div_euclid(16);
            let cz = z.div_euclid(16);
            let lx = x.rem_euclid(16) as usize;
            let lz = z.rem_euclid(16) as usize;
            world.chunks[&(cx, cz)]
                .lock()
                .unwrap()
                .set_light(lx, y as usize, lz, light);
        };
        let marked = [
            (0, 10, 0, 0x12u8),
            (15, 10, 15, 0x34),
            (16, 10, 0, 0x56),
            (16, 2, 16, 0x78),
            (0, 1, -1, 0x9A),
        ];
        for (x, y, z, l) in marked {
            set(&world, x, y, z, l);
        }
        // Positions variées dans le désordre, avec doublons, hors bornes et
        // chunk absent.
        let positions = [
            (16, 2, 16),
            (0, 10, 0),
            (99, 10, 99),
            (0, -1, 0),
            (0, 400, 0),
            (15, 10, 15),
            (0, 10, 0),
            (16, 10, 0),
            (0, 1, -1),
        ];
        let got = world.get_light_world_batch(&positions);
        assert_eq!(got.len(), positions.len());
        for (i, &(x, y, z)) in positions.iter().enumerate() {
            assert_eq!(
                got[i],
                world.get_light_world(x, y, z),
                "écart en ({x}, {y}, {z})"
            );
        }
        assert_eq!(got[0], 0x78);
        assert_eq!(got[6], 0x12);
        assert_eq!(got[7], 0x56);
        assert!(world.get_light_world_batch(&[]).is_empty());
    }

    /// `World::block_state_light_world_batch_into` : équivalence exacte avec
    /// l'accesseur unitaire et réutilisation de la capacité de sortie.
    #[test]
    fn block_state_light_world_batch_into_equivaut_et_reutilise() {
        let mut world = World::new();
        for cx in 0..2 {
            for cz in 0..2 {
                let arc = Arc::new(std::sync::Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    c.set_block(3, 64, 4, crate::world::chunk::BLOCK_STONE);
                    c.set_state(5, 65, 6, 19);
                    c.set_light(3, 64, 4, 0x2A);
                    c.set_light(5, 65, 6, 0x7F);
                    c.set_light(15, 70, 15, 0xC3);
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        let positions = [
            (3, 64, 4),
            (16 + 5, 65, 16 + 6),
            (15, 70, 15),
            (99, 10, 99),
            (0, -1, 0),
            (0, 400, 0),
            (3, 64, 4),
        ];
        let mut out = Vec::new();
        world.block_state_light_world_batch_into(&positions, &mut out);
        assert_eq!(out.len(), positions.len());
        for (i, &(x, y, z)) in positions.iter().enumerate() {
            assert_eq!(
                out[i],
                world.block_state_light_world(x, y, z),
                "écart en ({x}, {y}, {z})"
            );
        }
        assert_eq!(world.block_state_light_world_batch(&positions), out);
        let cap = out.capacity();
        world.block_state_light_world_batch_into(&positions, &mut out);
        assert_eq!(out.capacity(), cap, "capacité conservée");
        assert!(world.block_state_light_world_batch(&[]).is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 2 048 lectures bloc+état+
    /// lumière réparties dans 4 chunks — variante qui alloue un `Vec` par
    /// appel (`block_state_light_world_batch`) vs variante `_into` avec tampon
    /// réutilisé (chemin de `App::on_redraw`).
    /// `cargo test --bin minecraft_rs --profile test bench_block_state_light_batch_into -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_block_state_light_batch_into() {
        let mut world = World::new();
        for cx in 0..2 {
            for cz in 0..2 {
                let arc = Arc::new(std::sync::Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    for i in 0..1024usize {
                        let x = i % 16;
                        let y = 20 + (i / 16) % 80;
                        let z = (i * 7) % 16;
                        c.set_block(x, y, z, crate::world::chunk::BLOCK_STONE);
                        c.set_light(x, y, z, (i % 251) as u8);
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        // 64 positions (16 par chunk) : le coût d'allocation des deux `Vec`
        // par appel devient visible face au travail de lecture très court.
        let positions: Vec<(i32, i32, i32)> = (0..64usize)
            .map(|i| {
                (
                    (i * 37 % 32) as i32,
                    (i * 53 % 120) as i32,
                    (i * 29 % 32) as i32,
                )
            })
            .collect();
        let iters = 5000usize;
        let mut acc = 0u64;
        let mut best_alloc = f64::MAX;
        let mut best_reuse = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..iters {
                let rows = world.block_state_light_world_batch(&positions);
                acc += rows.iter().map(|&(b, s, l)| b as u64 + s as u64 + l as u64).sum::<u64>();
            }
            best_alloc = best_alloc.min(t.elapsed().as_secs_f64() * 1000.0);
            let mut out = Vec::new();
            let t = std::time::Instant::now();
            for _ in 0..iters {
                world.block_state_light_world_batch_into(&positions, &mut out);
                acc += out.iter().map(|&(b, s, l)| b as u64 + s as u64 + l as u64).sum::<u64>();
            }
            best_reuse = best_reuse.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench block_state_light_batch] {iters} × 64 lectures : alloué {best_alloc:.3} ms, réutilisé {best_reuse:.3} ms (×{:.2}, acc={acc})",
            best_alloc / best_reuse.max(1e-9)
        );
        assert!(best_reuse <= best_alloc);
    }

    /// **Mesure reproductible** (`#[ignore]`) : lectures de lumière groupées
    /// sur 2 048 positions réparties dans 4 chunks — ancien regroupement
    /// `HashMap<(i32,i32), Vec<…>>` vs table ouverte thread-local (sans
    /// allocation ni tri par appel).
    /// `cargo test --bin minecraft_rs --profile test bench_light_world_batch -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_light_world_batch() {
        use std::collections::HashMap;
        let mut world = World::new();
        for cx in 0..2 {
            for cz in 0..2 {
                let arc = Arc::new(std::sync::Mutex::new(Chunk::new(cx, cz)));
                {
                    let mut c = arc.lock().unwrap();
                    for i in 0..crate::world::chunk::Chunk::block_count() {
                        c.set_light(i % 16, i / 16 % 384, (i / 16 / 384) % 16, (i % 251) as u8);
                    }
                }
                world.chunks.insert((cx, cz), arc);
            }
        }
        let mut state = 0x1234_5678u32;
        let positions: Vec<(i32, i32, i32)> = (0..2048)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let x = (state % 64) as i32;
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let z = (state % 64) as i32;
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let y = (state % 384) as i32;
                (x, y, z)
            })
            .collect();
        let old = |positions: &[(i32, i32, i32)]| -> Vec<u8> {
            use crate::world::chunk::light::FULL_SKY;
            let mut out = vec![FULL_SKY; positions.len()];
            let mut groups: HashMap<(i32, i32), Vec<(usize, usize, usize, usize)>> =
                HashMap::with_capacity(positions.len().min(256));
            for (index, &(x, y, z)) in positions.iter().enumerate() {
                if y < 0 || y as usize >= CHUNK_SIZE_Y {
                    continue;
                }
                let cx = x.div_euclid(16);
                let lx = x.rem_euclid(16) as usize;
                let cz = z.div_euclid(16);
                let lz = z.rem_euclid(16) as usize;
                groups
                    .entry((cx, cz))
                    .or_default()
                    .push((index, lx, y as usize, lz));
            }
            for (key, entries) in groups {
                let Some(arc) = world.chunks.get(&key) else { continue };
                let Ok(chunk) = arc.lock() else { continue };
                for (index, lx, y, lz) in entries {
                    out[index] = chunk.light_in_bounds(lx, y, lz);
                }
            }
            out
        };
        let mut new_out = Vec::new();
        world.get_light_world_batch_into(&positions, &mut new_out);
        assert_eq!(old(&positions), new_out);
        let iters = 200usize;
        let t0 = std::time::Instant::now();
        let mut acc = 0u64;
        for _ in 0..iters {
            acc = acc.wrapping_add(old(&positions).iter().map(|&v| v as u64).sum::<u64>());
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let mut scratch = Vec::new();
        let t1 = std::time::Instant::now();
        for _ in 0..iters {
            world.get_light_world_batch_into(&positions, &mut scratch);
            acc = acc.wrapping_add(scratch.iter().map(|&v| v as u64).sum::<u64>());
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[LIGHT-BATCH] {} positions × {iters} : HashMap+Vec {old_ms:.2} ms, table ouverte thread-local {new_ms:.2} ms, gain ×{:.2}, acc={acc}",
            positions.len(),
            old_ms / new_ms.max(1e-6)
        );
    }
}

#[cfg(test)]
mod raid_world_tests {
    use super::*;

    /// `World::raid_spawn_y`, `is_village_at` et
    /// `nearby_village_section_center` : hauteur `WORLD_SURFACE`, chunks
    /// chargés requis, POI de village dans la section ou une face adjacente.
    #[test]
    fn raid_spawn_et_village_suivent_les_poi_et_les_chunks() {
        let mut world = World::with_seed(41);
        for cx in -2..=2 {
            for cz in -2..=2 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        // Colonne plate : pierre à y=100, air jusqu'au sommet.
        for x in -20..=20 {
            for z in -20..=20 {
                for y in 101..crate::world::chunk::CHUNK_SIZE_Y as i32 {
                    world.set_block_world(x, y, z, 0);
                }
                world.set_block_world(x, 100, z, crate::world::chunk::BLOCK_STONE);
            }
        }
        assert_eq!(world.raid_spawn_y(0, 0), Some(101));
        // Chunk lointain absent : `hasChunksAt(±10)` échoue.
        assert_eq!(world.raid_spawn_y(1000, 1000), None);

        let center = Pos::new(0, 101, 0);
        assert!(!world.is_village_at(center));
        assert!(world.nearby_village_section_center(center).is_none());

        // POI de rassemblement dans la section (0, 6, 0) : village dans la
        // section elle-même et les 6 sections adjacentes par une face.
        let poi = Pos::new(2, 101, 2);
        world
            .pois
            .add_default(poi, PoiType::Meeting)
            .expect("POI ajouté");
        // `PoiManager.isVillageCenter` exige un POI **occupé**
        // (`Occupancy.IS_OCCUPIED`) : libre, il ne crée pas de village.
        assert!(!world.is_village_at(center), "POI libre = pas un centre de village");
        world.pois.reserve(poi).expect("ticket pris");
        assert!(world.is_village_at(center));
        assert!(!world.is_village_at(Pos::new(32, 101, 32)), "section diagonale hors village");
        assert!(world.is_village_at(Pos::new(16, 101, 0)), "section +X adjacente");

        // Recherche du centre de section de village le plus proche dans ±2
        // sections : centre de la section (0, 6, 0) = (8, 104, 8).
        assert_eq!(
            world.nearby_village_section_center(Pos::new(0, 101, 0)),
            Some(Pos::new(8, 104, 8))
        );
        // Au-delà du cube de ±2 sections : aucune section candidate.
        assert_eq!(
            world.nearby_village_section_center(Pos::new(200, 101, 200)),
            None
        );
    }

    /// `sections_to_village` / `is_close_to_village` : distance de Manhattan
    /// par sections (et non une boîte en coordonnées de blocs), POI occupés
    /// seulement, section négative correcte (`-31 >> 4 == -2`).
    #[test]
    fn sections_to_village_manhattan_occupe_et_negatif() {
        let mut world = World::new();
        let poi = Pos::new(2, 101, 2); // section (0, 6, 0)
        world.pois.add_default(poi, PoiType::Meeting).unwrap();
        assert_eq!(world.sections_to_village((0, 6, 0)), 7);
        assert!(!world.is_close_to_village(Pos::new(2, 101, 2), 6));
        world.pois.reserve(poi).unwrap();
        assert_eq!(world.sections_to_village((0, 6, 0)), 0);
        assert_eq!(world.sections_to_village((1, 6, 0)), 1);
        assert_eq!(world.sections_to_village((-1, 6, 0)), 1);
        assert_eq!(world.sections_to_village((0, 7, 0)), 1);
        assert_eq!(world.sections_to_village((0, 6, -1)), 1);
        // Deux sections en diagonale : Manhattan 2, donc hors `isVillage`.
        assert_eq!(world.sections_to_village((1, 6, 1)), 2);
        assert_eq!(world.sections_to_village((1, 7, 1)), 3);
        assert_eq!(world.sections_to_village((2, 6, 2)), 4);
        assert!(!world.is_village_at(Pos::new(32, 101, 32)));
        assert!(world.is_close_to_village(Pos::new(32, 101, 32), 4));
        assert!(!world.is_close_to_village(Pos::new(32, 101, 32), 3));
        assert!(!world.is_village_at(Pos::new(16, 101, 16)), "diagonale 1+1");
        // Bloc à -31 dans la section -2 : à 2 sections (Manhattan) du centre,
        // l'ancien test par différences de blocs (≤ 31) le croyait proche.
        let p_neg = Pos::new(-31, 101, -31); // section (-2, 6, -2), distance 4
        assert_eq!(world.sections_to_village((-2, 6, -2)), 4);
        assert!(!world.is_village_at(p_neg));
        assert!(!world.is_close_to_village(p_neg, 1));
        // Section à 6 : limite `isCloseToVillage`, au-delà (7) toujours faux.
        assert!(world.is_close_to_village(Pos::new(6 * 16, 101, 0), 6));
        assert!(!world.is_close_to_village(Pos::new(7 * 16, 101, 0), 6));
        assert!(!world.is_close_to_village(Pos::new(0, 101, 0), 7));
        // POI non-village (lit seul `Bed`, cloche seule `Bell`) ignoré.
        world.pois.add_default(Pos::new(500, 64, 500), PoiType::Bed).unwrap();
        world.pois.reserve(Pos::new(500, 64, 500)).unwrap();
        assert_eq!(world.sections_to_village((31, 4, 31)), 7);
    }
}
