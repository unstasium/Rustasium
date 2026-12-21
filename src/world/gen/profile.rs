//! Profilage interne de la décoration (`MC_DECO_PROFILE=1`).
//!
//! Les scopes mesurés sont **locaux au travail de décoration** (échantillonnage
//! des biomes, features, écritures de blocs, mise à jour des heightmaps,
//! marquage lumière/sale) et non des compteurs FPS/chargement globaux. Quand la
//! variable d'environnement n'est pas posée, `begin()` renvoie `None` et aucun
//! `Instant::now()` n'est payé ; les compteurs d'atomes restent à zéro.
//!
//! Le coût est volontairement regroupé au niveau du processus : les workers
//! rayon de `World::decorate_pending` ajoutent leurs durées aux mêmes atomes,
//! et `World` publie une ligne par passe de décoration (voir
//! `[DECO-PROFILE]`). Les tests qui mesurent doivent tourner avec
//! `--test-threads=1` pour ne pas mélanger les compteurs de plusieurs mondes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

/// Scopes internes mesurés.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Scope {
    /// `region_biomes` : échantillonnage des biomes de la région 3×3.
    Biomes = 0,
    /// `decorate_chunk` : exécution des features proprement dite.
    Features = 1,
    /// `WorldGenRegion::set_state` jusqu'à l'écriture du chunk.
    SetBlock = 2,
    /// Mise à jour/matérialisation des heightmaps après une écriture.
    Heightmap = 3,
    /// Marquage d'un chunk à rééclairer (`note_light_dirty_key`).
    LightMark = 4,
    /// Marquage d'un chunk à re-mailler (`touch_chunk_dirty`).
    DirtyMark = 5,
}

const SCOPE_COUNT: usize = 6;

/// `MC_DECO_PROFILE=1` : active les mesures (résolu une seule fois).
pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("MC_DECO_PROFILE").is_some())
}

/// Démarre un scope, ou `None` si le profilage est désactivé (aucun coût).
#[inline]
pub fn begin() -> Option<Instant> {
    if enabled() {
        Some(Instant::now())
    } else {
        None
    }
}

/// Ajoute la durée écoulée depuis `start` au scope (no-op si désactivé).
#[inline]
pub fn record(scope: Scope, start: Option<Instant>) {
    if let Some(start) = start {
        NS[scope as usize].fetch_add(
            start.elapsed().as_nanos().min(u64::MAX as u128) as u64,
            Ordering::Relaxed,
        );
    }
}

/// Compte une écriture de bloc tentée par la décoration.
#[inline]
pub fn add_block() {
    if enabled() {
        BLOCKS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Compteurs cumulés depuis le dernier [`take`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    pub ns: [u64; SCOPE_COUNT],
    pub blocks: u64,
}

impl Snapshot {
    /// Millisecondes passées dans `scope`.
    pub fn ms(&self, scope: Scope) -> f64 {
        self.ns[scope as usize] as f64 / 1e6
    }
}

/// Lit puis remet à zéro les compteurs (frontière d'une passe de décoration).
pub fn take() -> Snapshot {
    let mut ns = [0u64; SCOPE_COUNT];
    for (slot, atom) in ns.iter_mut().zip(NS.iter()) {
        *slot = atom.swap(0, Ordering::Relaxed);
    }
    Snapshot {
        ns,
        blocks: BLOCKS.swap(0, Ordering::Relaxed),
    }
}

static NS: [AtomicU64; SCOPE_COUNT] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
static BLOCKS: AtomicU64 = AtomicU64::new(0);
