// world/lod_worker.rs — Génération des colonnes LOD lointaines en arrière-plan.
//
// Le rendu LOD lointain (`render::lod_render`) échantillonnait le worldgen
// (`build_worldgen_column_lod`) **sur le thread principal**, ce qui provoquait
// des hoquets lors des déplacements rapides. Ce module déporte ce calcul sur
// des workers std dédiés : le thread principal ne fait plus que soumettre des
// tâches (clé, stride, révision, graine, dimension) et récupérer les meshes
// prêts à téléverser.
//
// Chaque worker possède son cache worldgen thread-local
// (`gen::with_world_gen_dim`), chargé à la première tâche et réutilisé
// ensuite : aucune donnée partagée entre threads, aucun verrou côté générateur.
// Le nombre de tâches en vol est borné par l'appelant
// (`submit_if_capacity`) pour que les résultats en attente ne s'accumulent pas
// en mémoire. `Drop` ferme le canal et joint tous les workers (aucun thread
// orphelin dans les tests).
//
// Écarts documentés (aucune invention) :
//   · seules les colonnes **lointaines** (sans chunk chargé) sont déportées ;
//     les colonnes de chunks chargés restent extraites sur le thread principal
//     (`World::build_lod_column`), car elles nécessitent le verrou du chunk ;
//   · le nombre de workers est fixe (`DEFAULT_LOD_WORKERS`) et ne s'adapte pas
//     à la charge : le budget de constructions par frame et le plafond de
//     tâches en vol bornent le travail ;
//   · aucune priorisation entre tâches : le thread principal soumet les
//     anneaux proches d'abord, le canal FIFO conserve globalement cet ordre.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crate::world::gen::dimension::Dimension;
use crate::world::lod::{build_worldgen_column_lod, LodMesh};
use crate::world::world::ChunkKey;

/// Nombre de workers par défaut (reste modeste : le serveur a déjà les
/// workers de maillage et de chargement de monde).
pub const DEFAULT_LOD_WORKERS: usize = 2;

/// Plafond par défaut de tâches simultanément en vol (soumises, non drainées).
pub const DEFAULT_MAX_LOD_IN_FLIGHT: usize = 24;

/// Tâche de génération d'une colonne LOD lointaine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LodJob {
    pub key: ChunkKey,
    pub stride: u8,
    pub revision: u64,
    pub seed: i64,
    pub dimension: Dimension,
}

/// Résultat produit par un worker.
///
/// `mesh == None` : la colonne n'a pas de LOD (générateur
/// indisponible). L'appelant doit tout de même oublier la clé de ses tâches
/// en vol pour ne pas la redemander indéfiniment.
#[derive(Debug)]
pub struct LodJobResult {
    pub key: ChunkKey,
    pub stride: u8,
    pub revision: u64,
    pub seed: i64,
    pub dimension: Dimension,
    pub mesh: Option<LodMesh>,
}

impl LodJobResult {
    /// Vrai si le résultat correspond encore à la demande courante (la
    /// graine, la dimension, la résolution et la révision n'ont pas changé).
    #[allow(clippy::too_many_arguments)]
    pub fn matches(
        &self,
        key: ChunkKey,
        stride: u8,
        revision: u64,
        seed: i64,
        dimension: Dimension,
    ) -> bool {
        self.key == key
            && self.stride == stride
            && self.revision == revision
            && self.seed == seed
            && self.dimension == dimension
    }
}

/// Pool de workers de génération LOD lointaine.
pub struct DistantLodWorkers {
    tx: Option<Sender<LodJob>>,
    rx: Receiver<LodJobResult>,
    handles: Vec<JoinHandle<()>>,
    in_flight: usize,
    submitted: u64,
    completed: u64,
}

impl DistantLodWorkers {
    /// Démarre `workers` threads (au moins 1). Chaque worker charge son propre
    /// générateur worldgen à la première tâche.
    pub fn new(workers: usize) -> Self {
        let workers = workers.max(1);
        let (job_tx, job_rx) = mpsc::channel::<LodJob>();
        let (res_tx, res_rx) = mpsc::channel::<LodJobResult>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let mut handles = Vec::with_capacity(workers);
        for i in 0..workers {
            let job_rx = Arc::clone(&job_rx);
            let res_tx = res_tx.clone();
            let handle = thread::Builder::new()
                .name(format!("mcrs-lod-{i}"))
                .spawn(move || loop {
                    let job = {
                        let guard = match job_rx.lock() {
                            Ok(g) => g,
                            // Verrou empoisonné : le pool est en cours de
                            // fermeture, le worker s'arrête proprement.
                            Err(_) => break,
                        };
                        match guard.recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        }
                    };
                    let mesh = build_worldgen_column_lod(
                        job.seed,
                        job.dimension,
                        job.key,
                        job.stride,
                        job.revision,
                    );
                    let result = LodJobResult {
                        key: job.key,
                        stride: job.stride,
                        revision: job.revision,
                        seed: job.seed,
                        dimension: job.dimension,
                        mesh,
                    };
                    if res_tx.send(result).is_err() {
                        break;
                    }
                })
                .expect("spawn worker LOD");
            handles.push(handle);
        }
        // Le sender original du canal de résultats n'est pas gardé : quand
        // tous les workers s'arrêtent (canal de tâches fermé), `rx` se
        // déconnecte au lieu de bloquer sur un sender orphelin.
        drop(res_tx);
        Self {
            tx: Some(job_tx),
            rx: res_rx,
            handles,
            in_flight: 0,
            submitted: 0,
            completed: 0,
        }
    }

    /// Nombre de tâches soumises et pas encore drainées.
    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    /// Total de tâches soumises depuis la création du pool.
    pub fn submitted(&self) -> u64 {
        self.submitted
    }

    /// Total de résultats drainés depuis la création du pool.
    pub fn completed(&self) -> u64 {
        self.completed
    }

    /// Soumet une tâche sans condition de capacité. Retourne `false` si le
    /// pool est fermé (workers arrêtés).
    pub fn submit(&mut self, job: LodJob) -> bool {
        let Some(tx) = &self.tx else {
            return false;
        };
        if tx.send(job).is_ok() {
            self.in_flight += 1;
            self.submitted += 1;
            true
        } else {
            false
        }
    }

    /// Soumet une tâche seulement si le nombre de tâches en vol est sous
    /// `max_in_flight` (borne mémoire des résultats en attente).
    pub fn submit_if_capacity(&mut self, job: LodJob, max_in_flight: usize) -> bool {
        if self.in_flight >= max_in_flight {
            return false;
        }
        self.submit(job)
    }

    /// Récupère sans bloquer jusqu'à `max` résultats prêts. Ne bloque jamais
    /// le thread principal.
    pub fn drain_ready(&mut self, max: usize) -> Vec<LodJobResult> {
        let mut out = Vec::new();
        while out.len() < max {
            match self.rx.try_recv() {
                Ok(result) => {
                    self.in_flight = self.in_flight.saturating_sub(1);
                    self.completed += 1;
                    out.push(result);
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        out
    }
}

impl Drop for DistantLodWorkers {
    fn drop(&mut self) {
        // Ferme le canal de tâches : les workers terminent leur tâche
        // courante puis sortent de leur boucle.
        self.tx.take();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
    }

    fn wait_for_results(
        pool: &mut DistantLodWorkers,
        expected: usize,
        timeout: std::time::Duration,
    ) -> Vec<LodJobResult> {
        let mut out = Vec::new();
        let deadline = std::time::Instant::now() + timeout;
        while out.len() < expected && std::time::Instant::now() < deadline {
            out.extend(pool.drain_ready(expected));
            if out.len() < expected {
                thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        out
    }

    #[test]
    fn workers_produisent_les_memes_meshes_que_le_synchrone() {
        data();
        let mut pool = DistantLodWorkers::new(2);
        assert_eq!(pool.in_flight(), 0);
        let jobs = [
            LodJob {
                key: (1, 0),
                stride: 8,
                revision: 11,
                seed: 42,
                dimension: Dimension::Overworld,
            },
            LodJob {
                key: (-2, 3),
                stride: 4,
                revision: 12,
                seed: 42,
                dimension: Dimension::Overworld,
            },
            LodJob {
                key: (0, 0),
                stride: 8,
                revision: 13,
                seed: 7,
                dimension: Dimension::Overworld,
            },
        ];
        for job in jobs {
            assert!(pool.submit(job));
        }
        assert_eq!(pool.in_flight(), 3);
        let mut results = wait_for_results(&mut pool, jobs.len(), std::time::Duration::from_secs(60));
        assert_eq!(results.len(), jobs.len(), "tous les résultats arrivent");
        assert_eq!(pool.in_flight(), 0);
        assert_eq!(pool.submitted(), 3);
        assert_eq!(pool.completed(), 3);
        results.sort_by_key(|r| (r.seed, r.key, r.stride));
        for result in results {
            let expected = build_worldgen_column_lod(
                result.seed,
                result.dimension,
                result.key,
                result.stride,
                result.revision,
            )
            .expect("worldgen disponible");
            assert!(result.matches(
                result.key,
                result.stride,
                result.revision,
                result.seed,
                result.dimension
            ));
            assert!(!result.matches(
                result.key,
                result.stride,
                result.revision,
                result.seed + 1,
                result.dimension
            ));
            let mesh = result.mesh.expect("mesh LOD");
            assert_eq!(mesh, expected, "même mesh que le calcul synchrone");
        }
    }

    #[test]
    fn nether_lod_sous_le_toit_et_capacite_en_vol_bornee() {
        data();
        let mut pool = DistantLodWorkers::new(1);
        let job = LodJob {
            key: (5, 5),
            stride: 8,
            revision: 1,
            seed: 42,
            dimension: Dimension::Nether,
        };
        assert!(pool.submit_if_capacity(job, 2));
        assert_eq!(pool.in_flight(), 1);
        let results = wait_for_results(&mut pool, 1, std::time::Duration::from_secs(60));
        assert_eq!(results.len(), 1);
        let mesh = results[0].mesh.as_ref().expect("le Nether a un LOD lointain");
        assert!(!mesh.indices.is_empty());
        assert!(mesh.max_y <= 123.0, "toit de bedrock ignoré");
        // Capacité nulle : aucune tâche acceptée.
        assert!(!pool.submit_if_capacity(job, 0));
        assert_eq!(pool.in_flight(), 0);
    }

    /// **Bench (ignoré)** : coût bloquant du thread principal pour 8 colonnes
    /// lointaines (stride 8). `cargo test --bin minecraft_rs lod_worker_bench
    /// -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn lod_worker_bench() {
        data();
        let keys = [(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (7, 1), (8, 1)];
        let stride = 8u8;
        let revision = 77u64;

        // Référence : tout sur le thread appelant.
        let t0 = std::time::Instant::now();
        let expected: Vec<_> = keys
            .iter()
            .map(|&key| {
                build_worldgen_column_lod(42, Dimension::Overworld, key, stride, revision)
                    .expect("worldgen")
            })
            .collect();
        let sync_ms = t0.elapsed().as_secs_f64() * 1000.0;

        // Déporté : coût de soumission sur le thread appelant, puis attente.
        let mut pool = DistantLodWorkers::new(DEFAULT_LOD_WORKERS);
        let t1 = std::time::Instant::now();
        for &key in &keys {
            assert!(pool.submit(LodJob {
                key,
                stride,
                revision,
                seed: 42,
                dimension: Dimension::Overworld,
            }));
        }
        let submit_ms = t1.elapsed().as_secs_f64() * 1000.0;
        let t2 = std::time::Instant::now();
        let mut results = wait_for_results(&mut pool, keys.len(), std::time::Duration::from_secs(120));
        let total_ms = t2.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(results.len(), keys.len());
        results.sort_by_key(|r| r.key);
        for (result, exp) in results.iter().zip(expected.iter()) {
            assert_eq!(result.mesh.as_ref().expect("mesh"), exp);
        }
        println!(
            "[LOD-WORKER] {} colonnes stride {stride} : synchrone bloquant {sync_ms:.2} ms, \
             soumission thread principal {submit_ms:.3} ms, attente workers {total_ms:.2} ms \
             ({} workers)",
            keys.len(),
            pool.submitted().min(DEFAULT_LOD_WORKERS as u64),
        );
    }

    #[test]
    fn drop_joint_proprement_les_workers() {
        data();
        let mut pool = DistantLodWorkers::new(2);
        for i in 0..8 {
            assert!(pool.submit(LodJob {
                key: (i, -i),
                stride: 8,
                revision: 1,
                seed: 42,
                dimension: Dimension::Overworld,
            }));
        }
        // Aucun drain : `Drop` doit fermer le canal puis joindre les threads
        // sans blocage (les résultats en attente sont simplement abandonnés).
        drop(pool);
    }
}
