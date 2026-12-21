//! Golden worldgen + déterminisme multi-threads.
//!
//! ## Golden (`test_data/worldgen_golden_seed91.txt`)
//!
//! Empreinte **stable** d'un ensemble de chunks générés par le code actuel,
//! destinée à être reproduite à l'identique par toutes les optimisations
//! worldgen ultérieures (RTree, densité, aquifère, bruits…).
//!
//! - Graine fixe : [`GOLDEN_SEED`] (`91`).
//! - 3 régions éloignées (`render_distance = 1`, 3×3 chunks chacune) :
//!   `(0, 0)`, `(40, -25)`, `(-60, 70)` → **27 chunks** sur plusieurs `cx/cz`,
//!   pas seulement autour de l'origine.
//! - Hash **FNV-1a 64 bits** (non randomisé, spécifié par la constante
//!   d'offset et le prime FNV) sur, par chunk :
//!   1. **blocs** : tous les états (`state_at_index`, 98 304 voxels) ;
//!   2. **biomes** : les 4×4 colonnes quart du chunk, tous les niveaux quart
//!      (`biome_quart_column`, 96 entrées Overworld) ;
//!   3. **heightmaps** : les 6 types (`Heightmaps::prime`) pour les 256
//!      colonnes.
//!
//! La lumière n'entre **pas** dans le golden (elle peut être optimisée sans
//! changer le terrain) mais elle est incluse dans le test de déterminisme
//! asynchrone.
//!
//! Format du fichier (texte, une ligne par chunk, `\n`) :
//!
//! ```text
//! # worldgen golden v1 seed=91
//! # columns: cx cz blocks biomes heightmaps combined
//! <cx> <cz> <blocks> <biomes> <heightmaps> <combined>
//! ```
//!
//! Les hashes sont en hexadécimal 16 caractères. `combined` agrège les trois
//! composantes dans l'ordre blocs → biomes → heightmaps.
//!
//! Régénération volontaire (uniquement après un changement **voulu** de
//! worldgen, jamais pour faire passer une optimisation) :
//! `MC_UPDATE_GOLDEN=1 cargo test --release worldgen_golden`.

use std::path::PathBuf;

use crate::world::chunk::{Chunk, CHUNK_SIZE_X};
use crate::world::world::World;

use super::chunk_gen::{HeightmapKind, Heightmaps, OverworldGenerator};
use super::dimension::Dimension;

/// Graine du golden (déjà utilisée par les tests d'équivalence sync/async).
pub const GOLDEN_SEED: u32 = 91;

/// Centres des régions golden (`render_distance = 1` → 3×3 chunks chacune).
pub const GOLDEN_REGIONS: [(i32, i32); 3] = [(0, 0), (40, -25), (-60, 70)];

/// Rayon de chaque région golden.
const GOLDEN_RADIUS: i32 = 1;

/// Tous les types de heightmap, dans un ordre fixe.
const HEIGHTMAP_KINDS: [HeightmapKind; 6] = [
    HeightmapKind::WorldSurfaceWg,
    HeightmapKind::OceanFloorWg,
    HeightmapKind::WorldSurface,
    HeightmapKind::OceanFloor,
    HeightmapKind::MotionBlocking,
    HeightmapKind::MotionBlockingNoLeaves,
];

/// FNV-1a 64 bits. Spécifié explicitement (offset basis + prime) pour ne
/// dépendre d'aucun hasher non spécifié (`DefaultHasher`, SipHash à clé
/// aléatoire).
#[derive(Clone, Copy)]
struct Fnv1a(u64);

impl Fnv1a {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn u8(&mut self, v: u8) {
        self.write(&[v]);
    }

    fn u16(&mut self, v: u16) {
        self.write(&v.to_le_bytes());
    }

    fn i32(&mut self, v: i32) {
        self.write(&v.to_le_bytes());
    }

    fn finish(self) -> u64 {
        self.0
    }
}

/// Empreintes d'un chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkDigest {
    pub blocks: u64,
    pub light: u64,
    pub biomes: u64,
    pub heightmaps: u64,
    /// `blocks` puis `biomes` puis `heightmaps` (sans la lumière).
    pub combined: u64,
}

impl ChunkDigest {
    pub fn hex(&self) -> String {
        format!("{:016x}", self.combined)
    }
}

/// Hash des blocs (tous les états) + lumière (tous les voxels).
fn hash_blocks_and_light(chunk: &Chunk) -> (u64, u64) {
    let mut blocks = Fnv1a::new();
    let mut light = Fnv1a::new();
    let count = Chunk::block_count();
    for i in 0..count {
        blocks.u16(chunk.state_at_index(i));
        light.u8(chunk.light_at_index(i));
    }
    (blocks.finish(), light.finish())
}

/// Hash des biomes : 4×4 colonnes quart du chunk × tous les niveaux quart.
fn hash_biomes(gen: &OverworldGenerator, cx: i32, cz: i32) -> u64 {
    let mut h = Fnv1a::new();
    for qx in 0..4 {
        for qz in 0..4 {
            let column = gen.biome_quart_column(cx * 4 + qx, cz * 4 + qz);
            h.write(&(column.len() as u32).to_le_bytes());
            for biome in column.iter() {
                h.u16(biome.0);
            }
        }
    }
    h.finish()
}

/// Hash des 6 heightmaps (post-décoration) sur les 256 colonnes.
fn hash_heightmaps(chunk: &Chunk, min_y: i32) -> u64 {
    let hm = Heightmaps::prime(chunk, min_y);
    let mut h = Fnv1a::new();
    for kind in HEIGHTMAP_KINDS {
        for x in 0..CHUNK_SIZE_X {
            for z in 0..CHUNK_SIZE_X {
                h.i32(hm.get_first_available(kind, x, z));
            }
        }
    }
    h.finish()
}

/// Empreinte complète d'un chunk (blocs, lumière, biomes, heightmaps).
pub fn digest_chunk(chunk: &Chunk, gen: &OverworldGenerator) -> ChunkDigest {
    let (blocks, light) = hash_blocks_and_light(chunk);
    let biomes = hash_biomes(gen, chunk.chunk_x, chunk.chunk_z);
    let heightmaps = hash_heightmaps(chunk, gen.settings.min_y);
    let mut combined = Fnv1a::new();
    combined.write(&blocks.to_le_bytes());
    combined.write(&biomes.to_le_bytes());
    combined.write(&heightmaps.to_le_bytes());
    ChunkDigest {
        blocks,
        light,
        biomes,
        heightmaps,
        combined: combined.finish(),
    }
}

fn center_of(cx: i32, cz: i32) -> cgmath::Point3<f32> {
    cgmath::Point3::new(
        cx as f32 * CHUNK_SIZE_X as f32 + 0.5,
        70.0,
        cz as f32 * CHUNK_SIZE_X as f32 + 0.5,
    )
}

/// Génère une région synchrone (`render_distance = 1`) et renvoie ses
/// empreintes triées par `(cx, cz)`.
fn generate_region_sync(seed: u32, center: (i32, i32)) -> Vec<((i32, i32), ChunkDigest)> {
    let mut world = World::with_seed(seed);
    world.render_distance = GOLDEN_RADIUS;
    world.update_around_player(center_of(center.0, center.1));
    let gen =
        super::world_gen_rc_dim(seed as i64, Dimension::Overworld).expect("générateur Overworld");
    let mut out = Vec::new();
    for cx in (center.0 - GOLDEN_RADIUS)..=(center.0 + GOLDEN_RADIUS) {
        for cz in (center.1 - GOLDEN_RADIUS)..=(center.1 + GOLDEN_RADIUS) {
            let chunk = world
                .chunks
                .get(&(cx, cz))
                .unwrap_or_else(|| panic!("chunk ({cx},{cz}) non généré"))
                .lock()
                .unwrap();
            out.push(((cx, cz), digest_chunk(&chunk, &gen)));
        }
    }
    out.sort_by_key(|(key, _)| *key);
    out
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_data/worldgen_golden_seed91.txt")
}

fn format_golden(rows: &[((i32, i32), ChunkDigest)]) -> String {
    let mut out = String::new();
    out.push_str("# worldgen golden v1 seed=");
    out.push_str(&GOLDEN_SEED.to_string());
    out.push('\n');
    out.push_str("# regions: (0,0) (40,-25) (-60,70) rayons=1\n");
    out.push_str("# columns: cx cz blocks biomes heightmaps combined\n");
    out.push_str(
        "# hash: FNV-1a 64 bits (etats de blocs, colonnes de biomes quart, 6 heightmaps)\n",
    );
    for ((cx, cz), d) in rows {
        out.push_str(&format!(
            "{cx} {cz} {:016x} {:016x} {:016x} {:016x}\n",
            d.blocks, d.biomes, d.heightmaps, d.combined
        ));
    }
    out
}

/// Calcule le golden courant (mêmes régions que le test) — utilisé pour
/// régénérer le fichier avec `MC_UPDATE_GOLDEN=1`.
pub fn compute_golden_rows() -> Vec<((i32, i32), ChunkDigest)> {
    let mut rows = Vec::new();
    for center in GOLDEN_REGIONS {
        rows.extend(generate_region_sync(GOLDEN_SEED, center));
    }
    rows
}

/// Golden : les chunks de 3 régions doivent produire exactement les hashes
/// commités. Documenté en tête de module (format, graine, composantes).
#[test]
fn worldgen_golden() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let rows = compute_golden_rows();
    assert_eq!(
        rows.len(),
        GOLDEN_REGIONS.len() * 9,
        "27 chunks attendus (3 régions de 3×3)"
    );
    let actual = format_golden(&rows);
    let path = golden_path();
    if std::env::var_os("MC_UPDATE_GOLDEN").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("création de test_data");
        }
        std::fs::write(&path, &actual).expect("écriture du golden");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("golden illisible {} : {e}", path.display()));
    assert_eq!(
        actual, expected,
        "golden worldgen modifié (seed {GOLDEN_SEED}) : toute optimisation doit \
         reproduire les hashes à l'identique (régénérer uniquement si le \
         changement est voulu, via MC_UPDATE_GOLDEN=1)"
    );
}

/// Même graine, génération asynchrone avec 1, 4 et `N` (= parallélisme
/// matériel borné) threads : hashes identiques (blocs + biomes + heightmaps +
/// lumière) au chemin synchrone. Couvre la zone qui a révélé le flaky
/// (`render_distance = 2`, seed 91, pool de 2 threads à l'origine).
#[test]
fn async_matches_sync_across_thread_counts() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let seed = GOLDEN_SEED;
    let radius = 2;

    // Référence synchrone (une seule génération, mémorisée).
    let mut sync = World::with_seed(seed);
    sync.render_distance = radius;
    sync.update_around_player(center_of(0, 0));
    let gen = super::world_gen_rc_dim(seed as i64, Dimension::Overworld).expect("générateur");
    let sync_digests: Vec<((i32, i32), ChunkDigest)> = {
        let mut v: Vec<_> = sync
            .chunks
            .iter()
            .map(|(&key, arc)| (key, digest_chunk(&arc.lock().unwrap(), &gen)))
            .collect();
        v.sort_by_key(|(key, _)| *key);
        v
    };
    assert_eq!(sync_digests.len(), 25, "5×5 chunks synchrones");

    let mut counts = vec![
        1usize,
        4,
        crate::world::streaming::default_async_threads().max(4),
    ];
    counts.dedup();
    for threads in counts {
        let mut world = World::with_seed(seed);
        world.render_distance = radius;
        world.set_async_generation_threads(threads);
        world.set_async_generation(true);
        drive_async(&mut world, (0, 0), radius);

        let mut digests: Vec<_> = world
            .chunks
            .iter()
            .map(|(&key, arc)| (key, digest_chunk(&arc.lock().unwrap(), &gen)))
            .collect();
        digests.sort_by_key(|(key, _)| *key);
        assert_eq!(
            digests, sync_digests,
            "hashes différents avec {threads} thread(s) de génération asynchrone"
        );
    }
}

/// **Non-régression de la cause racine du flaky sync/async** : le worldgen ne
/// doit pas dépendre du registre de **rendu** (`crate::registry`, installé au
/// démarrage graphique ou par les tests de maillage). Le chunk `(-1, 2)` de la
/// graine 91 contient des mineshafts dont le placement lit la solidité des
/// blocs : avant le correctif, installer le registre entre deux générations
/// changeait les blocs posés (planks vs pierre).
///
/// Si un autre test a déjà installé le registre, le test vérifie simplement
/// l'invariance (les deux générations voient le même registre).
#[test]
fn worldgen_is_independent_of_render_registry() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let gen = super::world_gen_rc_dim(GOLDEN_SEED as i64, Dimension::Overworld)
        .expect("générateur Overworld");
    let key = (-1, 2);
    let digest_terrain = |key: (i32, i32)| {
        let mut world = World::with_seed(GOLDEN_SEED);
        world.render_distance = 0;
        world.update_around_player(center_of(key.0, key.1));
        let chunk = world
            .chunks
            .get(&key)
            .expect("chunk généré")
            .lock()
            .unwrap();
        digest_chunk(&chunk, &gen)
    };
    let before = digest_terrain(key);
    // Installe (si pas déjà fait) le registre de rendu utilisé autrefois par le
    // worldgen via `world::chunk::is_full_cube`.
    crate::world::mesher::greedy::init_test_registry();
    let after = digest_terrain(key);
    assert_eq!(
        before, after,
        "le worldgen dépend du registre de rendu (blocs/biomes/heightmaps changés)"
    );
}

/// Le cache global de colonnes de biomes est clé par `(dimension, graine, qx,
/// qz)` : les entrées d'une graine/dimension ne doivent jamais être servies à
/// une autre, et un vidage (éviction) doit recalculer exactement les mêmes
/// valeurs. On intercale volontairement les lectures (graine 91/92, Overworld
/// et Nether) pour piéger toute collision de clé.
#[test]
fn biome_column_cache_is_isolated_per_seed_and_dimension() {
    assert!(crate::minecraft_data::init(), "données Prismarine requises");
    let ow91 = super::world_gen_rc_dim(91, Dimension::Overworld).expect("Overworld 91");
    let ow92 = super::world_gen_rc_dim(92, Dimension::Overworld).expect("Overworld 92");
    let ne91 = super::world_gen_rc_dim(91, Dimension::Nether).expect("Nether 91");

    let columns = |gen: &OverworldGenerator, qx: i32, qz: i32| -> Vec<u16> {
        let min_qy = gen.settings.min_y >> 2;
        let max_qy = (gen.settings.min_y + gen.settings.height) >> 2;
        (min_qy..max_qy)
            .map(|qy| gen.biome_at_quart(qx, qy, qz).0)
            .collect()
    };
    let cached = |gen: &OverworldGenerator, qx: i32, qz: i32| -> Vec<u16> {
        gen.biome_quart_column(qx, qz).iter().map(|b| b.0).collect()
    };

    for (qx, qz) in [(3, -5), (100, 64), (-77, 12), (0, 0)] {
        let expect_ow91 = columns(&ow91, qx, qz);
        let expect_ow92 = columns(&ow92, qx, qz);
        let expect_ne91 = columns(&ne91, qx, qz);

        // Lectures entrelacées : chaque cache doit renvoyer SA valeur.
        assert_eq!(
            cached(&ow91, qx, qz),
            expect_ow91,
            "Overworld 91 ({qx},{qz})"
        );
        assert_eq!(
            cached(&ow92, qx, qz),
            expect_ow92,
            "Overworld 92 ({qx},{qz})"
        );
        assert_eq!(cached(&ne91, qx, qz), expect_ne91, "Nether 91 ({qx},{qz})");
        // Relire après avoir rempli d'autres clés (aucun écrasement croisé).
        assert_eq!(cached(&ow91, qx, qz), expect_ow91, "relu Overworld 91");
    }

    // Les deux dimensions n'ont pas la même hauteur : la clé doit les séparer.
    assert_eq!(cached(&ow91, 0, 0).len(), 96, "96 niveaux quart Overworld");
    assert_eq!(cached(&ne91, 0, 0).len(), 32, "32 niveaux quart Nether");
    assert!(
        [(3, -5), (100, 64), (-77, 12)]
            .iter()
            .any(|&(qx, qz)| cached(&ow91, qx, qz) != cached(&ow92, qx, qz)),
        "graines différentes → au moins une colonne doit différer"
    );

    // Éviction (vidage complet) : recalcul bit-à-bit identique.
    super::chunk_gen::clear_biome_column_cache();
    assert_eq!(
        cached(&ow91, 3, -5),
        columns(&ow91, 3, -5),
        "après vidage, la colonne recalculée doit être identique"
    );
    assert_eq!(
        cached(&ne91, 100, 64),
        columns(&ne91, 100, 64),
        "après vidage, la colonne Nether recalculée doit être identique"
    );
}

/// Fait avancer le monde asynchrone (sans budget) jusqu'à ce que le carré
/// `radius` soit chargé, décoration comprise, et aucun job en vol.
fn drive_async(world: &mut World, center: (i32, i32), radius: i32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let pos = center_of(center.0, center.1);
    loop {
        world.update_around_player(pos);
        let loaded = (center.0 - radius..=center.0 + radius).all(|cx| {
            (center.1 - radius..=center.1 + radius).all(|cz| world.chunks.contains_key(&(cx, cz)))
        });
        if loaded && world.async_in_flight() == 0 {
            // Appel final idempotent : décoration différée de la cible complète.
            world.update_around_player(pos);
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timeout de génération asynchrone ({} chunks)",
            world.chunks.len()
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
