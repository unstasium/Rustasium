// world/lod_worker.rs — Génération des colonnes LOD lointaines en arrière-plan.
//
// Le rendu LOD lointain (`render::lod_render`) échantillonnait le worldgen
// (`build_worldgen_column_lod`) et les chunks chargés (`build_column_lod_*`)
// **sur le thread principal**, ce qui provoquait des hoquets lors des
// déplacements rapides. Ce module déporte ces deux calculs sur des workers std
// dédiés : le thread principal ne fait plus que soumettre des tâches (clé,
// stride, révision, graine, dimension, priorité, source) et récupérer les
// meshes prêts à téléverser.
//
// Chaque worker possède son cache worldgen thread-local
// (`gen::with_world_gen_dim`), chargé à la première tâche et réutilisé
// ensuite : aucune donnée partagée entre threads, aucun verrou côté générateur.
// Le nombre de tâches en vol est borné par l'appelant
// (`submit_if_capacity` / `submit_prioritized`) pour que les résultats en
// attente ne s'accumulent pas en mémoire. `Drop` ferme la file et joint tous
// les workers (aucun thread orphelin dans les tests).
//
// File **priorisée** : chaque `LodJob` porte une priorité (plus petite = plus
// urgente ; `render::lod_render` utilise la distance de Chebyshev au centre
// joueur, donc les anneaux proches passent devant). Les ex æquo restent FIFO
// (numéro de séquence). Trois opérations permettent de réagir aux
// déplacements sans gaspiller de calcul :
//   · `cancel_queued` retire de la file les tâches devenues obsolètes
//     (hors rayon, stride changé, graine/dimension/révision changées, chunk
//     chargé entre-temps) avant que les workers ne les commencent ;
//   · `reprioritize_queued` recalcule les priorités restantes quand le centre
//     change ;
//   · `submit_prioritized` remplace la pire tâche encore en file quand le
//     plafond est atteint et qu'une tâche plus urgente arrive ;
//   · `cancel_running` lève un jeton coopératif partagé avec le worker : la
//     tâche en cours s'arrête au prochain point de contrôle
//     (`build_worldgen_column_lod_cancelled` /
//     `column_base_heights_batched_cancelled`) et renvoie `None` ; son
//     résultat reste filtré par `LodJobResult::matches` et les tables
//     `pending_distant` / `pending_loaded`.
//
// Deux sources de tâches (`LodJobSource`) partagent le même pool priorisé :
//   · `Worldgen` : colonne lointaine sans chunk chargé, générée par le
//     générateur thread-local du worker ;
//   · `Loaded(Arc<Mutex<Chunk>>)` : colonne d'un chunk **chargé** au-delà de
//     la zone pleine résolution ; le worker verrouille brièvement le chunk
//     (même verrou que le mesher synchrone) et construit le même mesh
//     `build_column_lod_for_dimension_seed` que l'ancien chemin synchrone.
//     `World::build_lod_column` reste l'enveloppe synchrone équivalente.
//
// Écarts documentés (aucune invention) :
//   · le nombre de workers est dimensionné au parallélisme matériel
//     (`default_lod_workers`, borné 2..=8 comme les workers de streaming) ;
//     le budget de constructions par frame et le plafond de tâches en vol
//     bornent toujours le travail et la mémoire ;
//   · l'annulation en cours est coopérative : le worker ne s'interrompt
//     qu'aux points de contrôle (colonnes/tranches verticales des hauteurs,
//     points de biome) et pas au milieu d'un appel de bruit ; le générateur
//     worldgen reste en cache thread-local.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use crate::world::chunk::Chunk;
use crate::world::gen::dimension::Dimension;
use crate::world::lod::{
    build_column_lod_for_dimension_seed, build_worldgen_column_lod_cancelled, LodMesh,
};
use crate::world::world::ChunkKey;

/// Nombre minimal de workers LOD (plancher de `default_lod_workers`).
pub const DEFAULT_LOD_WORKERS: usize = 2;

/// Nombre de workers LOD par défaut : parallélisme matériel borné à 8 (même
/// plafond que les workers de génération de chunks), minimum
/// `DEFAULT_LOD_WORKERS` pour que le pool reste utile sur un cœur.
pub fn default_lod_workers() -> usize {
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(DEFAULT_LOD_WORKERS, 8)
}

/// Plafond par défaut de tâches simultanément en vol (soumises, non drainées).
pub const DEFAULT_MAX_LOD_IN_FLIGHT: usize = 24;

/// Source du contenu d'une colonne LOD.
#[derive(Clone)]
pub enum LodJobSource {
    /// Colonne lointaine sans chunk chargé : échantillonnage du worldgen.
    Worldgen,
    /// Colonne d'un chunk chargé : verrou court sur le chunk, puis extraction.
    Loaded(Arc<Mutex<Chunk>>),
}

impl std::fmt::Debug for LodJobSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LodJobSource::Worldgen => f.write_str("Worldgen"),
            LodJobSource::Loaded(_) => f.write_str("Loaded"),
        }
    }
}

impl PartialEq for LodJobSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (LodJobSource::Worldgen, LodJobSource::Worldgen) => true,
            (LodJobSource::Loaded(a), LodJobSource::Loaded(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for LodJobSource {}

/// Tâche de génération d'une colonne LOD (lointaine ou chargée).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LodJob {
    pub key: ChunkKey,
    pub stride: u8,
    pub revision: u64,
    pub seed: i64,
    pub dimension: Dimension,
    /// Priorité de file : plus petit = traité plus tôt (les ex æquo sont FIFO).
    /// Utilisée par le pool pour ordonner la file et évincer la pire tâche
    /// en attente ; n'affecte pas le calcul ni le résultat.
    pub priority: i64,
    /// Origine des données de la colonne.
    pub source: LodJobSource,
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
    /// Vrai si la colonne vient d'un chunk chargé (sinon du worldgen).
    pub loaded: bool,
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

/// Issue d'une soumission priorisée (`submit_prioritized`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// Tâche acceptée dans la file.
    Accepted,
    /// Plafond atteint : la pire tâche en file a été remplacée par la nouvelle
    /// (l'appelant doit oublier l'ancienne clé de ses tâches en vol).
    Replaced(LodJob),
    /// Refusée (pool fermé, ou toutes les tâches en vol sont déjà en cours).
    Rejected,
}

struct QueuedJob {
    job: LodJob,
    seq: u64,
}

/// Tâche actuellement calculée par un worker : jeton d'annulation coopératif
/// partagé avec le thread principal (`cancel_running`).
struct RunningJob {
    seq: u64,
    job: LodJob,
    cancel: Arc<AtomicBool>,
}

/// File d'attente partagée workers / thread principal (plafonnée par
/// l'appelant, donc petite : une recherche linéaire de la meilleure ou de la
/// pire tâche coûte au plus quelques dizaines de comparaisons).
#[derive(Default)]
struct QueueState {
    jobs: Vec<QueuedJob>,
    running: Vec<RunningJob>,
    closed: bool,
}

impl QueueState {
    fn push(&mut self, job: LodJob, seq: u64) {
        self.jobs.push(QueuedJob { job, seq });
    }

    /// Meilleure tâche : priorité minimale, puis numéro de séquence minimal
    /// (FIFO pour les ex æquo).
    fn pop_next(&mut self) -> Option<QueuedJob> {
        let idx = self
            .jobs
            .iter()
            .enumerate()
            .min_by_key(|(_, q)| (q.job.priority, q.seq))
            .map(|(i, _)| i)?;
        Some(self.jobs.swap_remove(idx))
    }

    /// Index de la pire tâche en file (priorité maximale, puis la plus
    /// récente à priorité égale).
    fn worst_queued_index(&self) -> Option<usize> {
        self.jobs
            .iter()
            .enumerate()
            .max_by_key(|(_, q)| (q.job.priority, q.seq))
            .map(|(i, _)| i)
    }

    /// Retire les tâches pour lesquelles `keep` renvoie faux et les ajoute à
    /// `out` (vidé au préalable). Compactage **en place** de `self.jobs` :
    /// aucune allocation quand tout est conservé (cas courant d'un frame sans
    /// élagage), et `out` réutilise la capacité de l'appelant sinon.
    fn cancel_where_into(
        &mut self,
        keep: impl Fn(&LodJob) -> bool,
        out: &mut Vec<LodJob>,
    ) {
        out.clear();
        let len = self.jobs.len();
        let mut write = 0usize;
        for read in 0..len {
            let keep_job = keep(&self.jobs[read].job);
            if keep_job {
                if write != read {
                    self.jobs.swap(write, read);
                }
                write += 1;
            } else {
                out.push(self.jobs[read].job.clone());
            }
        }
        // Compactage en place : `swap` ramène les tâches conservées en tête
        // sans déplacer les autres ; les tâches annulées sont clonées dans
        // `out` (l'`Arc` d'un chunk chargé n'est qu'un incrément de compteur).
        // (Le déplacement en place ci-dessus conserve l'ordre relatif de la
        // file pour les ex æquo de priorité.)
        self.jobs.truncate(write);
    }

    /// Retire les tâches pour lesquelles `keep` renvoie faux et les retourne.
    #[cfg(test)]
    fn cancel_where(&mut self, keep: impl Fn(&LodJob) -> bool) -> Vec<LodJob> {
        let mut cancelled = Vec::new();
        self.cancel_where_into(keep, &mut cancelled);
        cancelled
    }
}

/// Pool de workers de génération LOD lointaine.
pub struct DistantLodWorkers {
    queue: Arc<(Mutex<QueueState>, Condvar)>,
    rx: Receiver<LodJobResult>,
    handles: Vec<JoinHandle<()>>,
    next_seq: u64,
    in_flight: usize,
    submitted: u64,
    completed: u64,
    cancelled: u64,
    cancelled_running: u64,
    evicted: u64,
}

impl DistantLodWorkers {
    /// Démarre `workers` threads (au moins 1). Chaque worker charge son propre
    /// générateur worldgen à la première tâche.
    pub fn new(workers: usize) -> Self {
        let workers = workers.max(1);
        let queue = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
        let (res_tx, res_rx) = mpsc::channel::<LodJobResult>();
        let mut handles = Vec::with_capacity(workers);
        for i in 0..workers {
            let queue = Arc::clone(&queue);
            let res_tx = res_tx.clone();
            let spawned = thread::Builder::new()
                .name(format!("mcrs-lod-{i}"))
                .spawn(move || loop {
                    let (seq, job, cancel) = {
                        let (lock, cond) = &*queue;
                        let mut guard = match lock.lock() {
                            Ok(g) => g,
                            // Verrou empoisonné : le pool est en cours de
                            // fermeture, le worker s'arrête proprement.
                            Err(_) => break,
                        };
                        loop {
                            if let Some(q) = guard.pop_next() {
                                let cancel = Arc::new(AtomicBool::new(false));
                                let job = q.job;
                                guard.running.push(RunningJob {
                                    seq: q.seq,
                                    job: job.clone(),
                                    cancel: Arc::clone(&cancel),
                                });
                                break (q.seq, job, cancel);
                            }
                            if guard.closed {
                                return;
                            }
                            guard = match cond.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                    };
                    let loaded = matches!(&job.source, LodJobSource::Loaded(_));
                    let mesh = if cancel.load(Ordering::Relaxed) {
                        None
                    } else {
                        match &job.source {
                            LodJobSource::Worldgen => build_worldgen_column_lod_cancelled(
                                job.seed,
                                job.dimension,
                                job.key,
                                job.stride,
                                job.revision,
                                &|| cancel.load(Ordering::Relaxed),
                            ),
                            LodJobSource::Loaded(chunk) => {
                                if cancel.load(Ordering::Relaxed) {
                                    None
                                } else {
                                    match chunk.lock() {
                                        Ok(guard) => Some(build_column_lod_for_dimension_seed(
                                            &guard,
                                            job.stride,
                                            job.revision,
                                            job.dimension,
                                            Some(job.seed),
                                        )),
                                        Err(_) => None,
                                    }
                                }
                            }
                        }
                    };
                    {
                        let (lock, _) = &*queue;
                        if let Ok(mut guard) = lock.lock() {
                            guard.running.retain(|r| r.seq != seq);
                        }
                    }
                    let result = LodJobResult {
                        key: job.key,
                        stride: job.stride,
                        revision: job.revision,
                        seed: job.seed,
                        dimension: job.dimension,
                        loaded,
                        mesh,
                    };
                    if res_tx.send(result).is_err() {
                        break;
                    }
                });
            match spawned {
                Ok(handle) => handles.push(handle),
                // Création de thread refusée (limite système) : on dégrade le
                // parallélisme au lieu de paniquer le thread principal.
                Err(_) => break,
            }
        }
        // Le sender original du canal de résultats n'est pas gardé : quand
        // tous les workers s'arrêtent, `rx` se déconnecte au lieu de bloquer
        // sur un sender orphelin.
        drop(res_tx);
        Self {
            queue,
            rx: res_rx,
            handles,
            next_seq: 0,
            in_flight: 0,
            submitted: 0,
            completed: 0,
            cancelled: 0,
            cancelled_running: 0,
            evicted: 0,
        }
    }

    /// Pool sans worker (tests de file : soumission/éviction/annulation sans
    /// concurrence).
    #[cfg(test)]
    fn new_sans_workers() -> Self {
        let (res_tx, res_rx) = mpsc::channel::<LodJobResult>();
        drop(res_tx);
        Self {
            queue: Arc::new((Mutex::new(QueueState::default()), Condvar::new())),
            rx: res_rx,
            handles: Vec::new(),
            next_seq: 0,
            in_flight: 0,
            submitted: 0,
            completed: 0,
            cancelled: 0,
            cancelled_running: 0,
            evicted: 0,
        }
    }

    /// Nombre de tâches soumises et pas encore drainées (ou annulées/évincées).
    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    /// Total de tâches acceptées dans la file depuis la création du pool
    /// (les tâches remplacées par éviction comptent aussi, voir `evicted`).
    pub fn submitted(&self) -> u64 {
        self.submitted
    }

    /// Total de résultats drainés depuis la création du pool.
    pub fn completed(&self) -> u64 {
        self.completed
    }

    /// Total de tâches retirées de la file avant exécution (`cancel_queued`).
    pub fn cancelled(&self) -> u64 {
        self.cancelled
    }

    /// Total de tâches en cours de calcul signalées obsolètes
    /// (`cancel_running`), arrêtées coopérativement par leur worker.
    pub fn cancelled_running(&self) -> u64 {
        self.cancelled_running
    }

    /// Nombre de tâches actuellement en cours de calcul (workers actifs).
    pub fn running(&self) -> usize {
        let (lock, _) = &*self.queue;
        lock.lock()
            .map(|g| g.running.len())
            .unwrap_or_else(|e| e.into_inner().running.len())
    }

    /// Total de tâches évincées par une soumission plus prioritaire.
    pub fn evicted(&self) -> u64 {
        self.evicted
    }

    /// Nombre de tâches encore en file (non commencées par un worker).
    pub fn queued(&self) -> usize {
        let (lock, _) = &*self.queue;
        lock.lock()
            .map(|g| g.jobs.len())
            .unwrap_or_else(|e| e.into_inner().jobs.len())
    }

    /// Priorités des tâches en file (ordre interne, pour les tests).
    #[cfg(test)]
    fn queued_priorities(&self) -> Vec<i64> {
        let (lock, _) = &*self.queue;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<i64> = guard.jobs.iter().map(|q| q.job.priority).collect();
        out.sort_unstable();
        out
    }

    /// Soumet une tâche sans condition de capacité. Retourne `false` si le
    /// pool est fermé (workers arrêtés).
    pub fn submit(&mut self, job: LodJob) -> bool {
        let (lock, cond) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.closed {
            return false;
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        guard.push(job, seq);
        cond.notify_one();
        self.in_flight += 1;
        self.submitted += 1;
        true
    }

    /// Soumet une tâche seulement si le nombre de tâches en vol est sous
    /// `max_in_flight` (borne mémoire des résultats en attente).
    pub fn submit_if_capacity(&mut self, job: LodJob, max_in_flight: usize) -> bool {
        if self.in_flight >= max_in_flight {
            return false;
        }
        self.submit(job)
    }

    /// Soumet une tâche en respectant le plafond `max_in_flight` ; si le
    /// plafond est atteint et qu'une tâche **en file** est moins prioritaire
    /// (priorité strictement plus grande), la pire est évincée au profit de la
    /// nouvelle et retournée dans `SubmitOutcome::Replaced`. Les tâches déjà en
    /// cours d'exécution ne sont jamais évincées.
    pub fn submit_prioritized(
        &mut self,
        job: LodJob,
        max_in_flight: usize,
    ) -> SubmitOutcome {
        let (lock, cond) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.closed {
            return SubmitOutcome::Rejected;
        }
        let mut evicted = None;
        if self.in_flight >= max_in_flight {
            let Some(worst) = guard.worst_queued_index() else {
                return SubmitOutcome::Rejected;
            };
            if guard.jobs[worst].job.priority <= job.priority {
                return SubmitOutcome::Rejected;
            }
            evicted = Some(guard.jobs.swap_remove(worst).job);
            self.evicted += 1;
            // `submitted` augmente pour la nouvelle tâche, `evicted` compense
            // l'ancienne : `in_flight` reste inchangé.
        } else {
            self.in_flight += 1;
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        guard.push(job, seq);
        cond.notify_one();
        self.submitted += 1;
        match evicted {
            Some(old) => SubmitOutcome::Replaced(old),
            None => SubmitOutcome::Accepted,
        }
    }

    /// Annule les tâches **encore en file** pour lesquelles `keep` renvoie
    /// faux, et retourne leurs jobs (l'appelant nettoie ses clés en vol).
    pub fn cancel_queued(&mut self, keep: impl Fn(&LodJob) -> bool) -> Vec<LodJob> {
        let mut cancelled = Vec::new();
        self.cancel_queued_into(keep, &mut cancelled);
        cancelled
    }

    /// Variante de [`Self::cancel_queued`] qui écrit dans `out` (vidé) : le
    /// tampon est réutilisé par le thread principal frame après frame sans
    /// allouer quand aucune tâche n'est annulée.
    pub fn cancel_queued_into(
        &mut self,
        keep: impl Fn(&LodJob) -> bool,
        out: &mut Vec<LodJob>,
    ) {
        let (lock, _) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.cancel_where_into(keep, out);
        self.in_flight = self.in_flight.saturating_sub(out.len());
        self.cancelled += out.len() as u64;
    }

    /// Signale aux workers les tâches **en cours de calcul** pour lesquelles
    /// `keep` renvoie faux : leur jeton coopératif est levé et le calcul
    /// s'arrête au prochain point de contrôle. Retourne le nombre de tâches
    /// nouvellement signalées (les tâches déjà signalées ne sont pas
    /// recomptées). Les tâches restent comptées dans `in_flight()` jusqu'à ce
    /// que leur résultat (`mesh == None`) soit drainé.
    pub fn cancel_running(&mut self, keep: impl Fn(&LodJob) -> bool) -> usize {
        let (lock, _) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut marked = 0usize;
        for running in guard.running.iter() {
            if !keep(&running.job) && !running.cancel.swap(true, Ordering::Relaxed) {
                marked += 1;
            }
        }
        drop(guard);
        self.cancelled_running += marked as u64;
        marked
    }

    /// Recalcule la priorité des tâches encore en file (sans changer leur
    /// numéro de séquence : les ex æquo restent FIFO).
    pub fn reprioritize_queued(&mut self, priority: impl Fn(&LodJob) -> i64) {
        let (lock, _) = &*self.queue;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        for q in guard.jobs.iter_mut() {
            q.job.priority = priority(&q.job);
        }
    }

    /// Récupère sans bloquer jusqu'à `max` résultats prêts. Ne bloque jamais
    /// le thread principal.
    pub fn drain_ready(&mut self, max: usize) -> Vec<LodJobResult> {
        let mut out = Vec::new();
        self.drain_ready_into(max, &mut out);
        out
    }

    /// Variante de [`Self::drain_ready`] qui écrit dans `out` (vidé) pour
    /// réutiliser son tampon entre frames (téléversement GPU des LOD).
    pub fn drain_ready_into(&mut self, max: usize, out: &mut Vec<LodJobResult>) {
        out.clear();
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
    }
}

impl Drop for DistantLodWorkers {
    fn drop(&mut self) {
        // Ferme la file et réveille les workers en attente : ils finissent
        // leur tâche courante puis sortent de leur boucle.
        let (lock, cond) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.closed = true;
            drop(guard);
            cond.notify_all();
        } else {
            lock.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
            cond.notify_all();
        }
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::lod::build_worldgen_column_lod;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::world::mesher::greedy::init_test_registry();
    }

    fn test_job(key: ChunkKey, priority: i64) -> LodJob {
        LodJob {
            key,
            stride: 8,
            revision: 1,
            seed: 42,
            dimension: Dimension::Overworld,
            priority,
            source: LodJobSource::Worldgen,
        }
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
    fn file_prioritaire_fifo_annulation_et_eviction() {
        // Ordre pur de la file : priorité croissante, FIFO aux ex æquo.
        let mut state = QueueState::default();
        state.push(test_job((1, 0), 50), 0);
        state.push(test_job((2, 0), 10), 1);
        state.push(test_job((3, 0), 10), 2);
        state.push(test_job((4, 0), 30), 3);
        let order: Vec<ChunkKey> = (0..4)
            .map(|_| state.pop_next().expect("file non vide").job.key)
            .collect();
        assert_eq!(order, vec![(2, 0), (3, 0), (4, 0), (1, 0)]);
        assert!(state.pop_next().is_none());

        // Annulation sélective et pire tâche en file.
        let mut state = QueueState::default();
        state.push(test_job((1, 0), 5), 0);
        state.push(test_job((2, 0), 40), 1);
        state.push(test_job((3, 0), 20), 2);
        assert_eq!(state.worst_queued_index(), Some(1));
        let cancelled = state.cancel_where(|j| j.key != (1, 0));
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].key, (1, 0));
        assert_eq!(state.jobs.len(), 2);

        // Plafond + éviction de la pire tâche en file (sans worker).
        let mut pool = DistantLodWorkers::new_sans_workers();
        assert!(matches!(pool.submit_prioritized(test_job((0, 0), 50), 2), SubmitOutcome::Accepted));
        assert!(matches!(pool.submit_prioritized(test_job((1, 0), 10), 2), SubmitOutcome::Accepted));
        assert_eq!(pool.in_flight(), 2);
        // Plus prioritaire que la pire (50) : évince (0,0).
        match pool.submit_prioritized(test_job((2, 0), 5), 2) {
            SubmitOutcome::Replaced(old) => assert_eq!(old.key, (0, 0)),
            other => panic!("éviction attendue, obtenu {other:?}"),
        }
        assert_eq!(pool.in_flight(), 2);
        assert_eq!(pool.evicted(), 1);
        // Moins prioritaire que toutes les tâches en file : refusée.
        assert_eq!(
            pool.submit_prioritized(test_job((3, 0), 80), 2),
            SubmitOutcome::Rejected
        );
        assert_eq!(pool.in_flight(), 2);
        assert_eq!(pool.queued_priorities(), vec![5, 10]);
        // Repriorisation : le centre a bougé, (1,0) devient la plus urgente.
        pool.reprioritize_queued(|j| if j.key == (1, 0) { 1 } else { 9 });
        assert_eq!(pool.queued_priorities(), vec![1, 9]);
        // Annulation de la plus lointaine.
        let cancelled = pool.cancel_queued(|j| j.key == (2, 0));
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].key, (1, 0));
        assert_eq!(pool.in_flight(), 1);
        assert_eq!(pool.cancelled(), 1);
        assert_eq!(pool.submitted(), 3);
        assert_eq!(pool.queued(), 1);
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
                priority: 1,
                source: LodJobSource::Worldgen,
            },
            LodJob {
                key: (-2, 3),
                stride: 4,
                revision: 12,
                seed: 42,
                dimension: Dimension::Overworld,
                priority: 5,
                source: LodJobSource::Worldgen,
            },
            LodJob {
                key: (0, 0),
                stride: 8,
                revision: 13,
                seed: 7,
                dimension: Dimension::Overworld,
                priority: 0,
                source: LodJobSource::Worldgen,
            },
        ];
        for job in &jobs {
            assert!(pool.submit(job.clone()));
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

    /// Une colonne de chunk **chargé** est extraite sur le worker à partir de
    /// l'`Arc<Mutex<Chunk>>` fourni, avec le même mesh que le calcul synchrone
    /// (`build_column_lod_for_dimension_seed`).
    #[test]
    fn workers_produisent_le_meme_mesh_pour_un_chunk_charge() {
        data();
        let mut chunk = crate::world::chunk::Chunk::new(3, -4);
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..96 {
                    chunk.set_block(x, y, z, crate::world::chunk::BLOCK_STONE);
                }
            }
        }
        for x in 0..16 {
            for z in 0..16 {
                chunk.set_block(x, 96, z, crate::world::chunk::BLOCK_GRASS_BLOCK);
            }
        }
        let chunk = Arc::new(Mutex::new(chunk));
        let expected = build_column_lod_for_dimension_seed(
            &chunk.lock().unwrap(),
            4,
            77,
            Dimension::Overworld,
            Some(42),
        );
        let mut pool = DistantLodWorkers::new(1);
        let job = LodJob {
            key: (3, -4),
            stride: 4,
            revision: 77,
            seed: 42,
            dimension: Dimension::Overworld,
            priority: 0,
            source: LodJobSource::Loaded(Arc::clone(&chunk)),
        };
        assert!(pool.submit(job));
        let results = wait_for_results(&mut pool, 1, std::time::Duration::from_secs(30));
        assert_eq!(results.len(), 1);
        assert!(results[0].loaded, "résultat marqué chargé");
        assert_eq!(results[0].mesh.as_ref(), Some(&expected));
        assert_eq!(pool.in_flight(), 0);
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
            priority: 0,
            source: LodJobSource::Worldgen,
        };
        assert!(pool.submit_if_capacity(job.clone(), 2));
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

    /// `cancel_queued_into` compacte la file en place sans la réordonner ni
    /// perdre de tâche conservée, et réutilise le tampon de sortie.
    #[test]
    fn annulation_en_place_compacte_et_reutilise_le_tampon() {
        let mut state = QueueState::default();
        for i in 0..8 {
            state.push(test_job((i, 0), (8 - i) as i64), i as u64);
        }
        let mut out = vec![test_job((99, 99), 0)];
        state.cancel_where_into(|j| j.key != (2, 0) && j.key != (5, 0), &mut out);
        assert_eq!(out.iter().map(|j| j.key).collect::<Vec<_>>(), vec![(2, 0), (5, 0)]);
        assert_eq!(state.jobs.len(), 6);
        let kept: Vec<i32> = state.jobs.iter().map(|q| q.job.key.0).collect();
        assert_eq!(kept, vec![0, 1, 3, 4, 6, 7], "ordre des tâches conservées");
        let cap = out.capacity();
        state.cancel_where_into(|_| true, &mut out);
        assert!(out.is_empty(), "tampon vidé");
        assert_eq!(state.jobs.len(), 6);
        assert_eq!(out.capacity(), cap, "capacité conservée");

        // Variante pool : mêmes résultats et compteurs.
        let mut pool = DistantLodWorkers::new_sans_workers();
        for i in 0..4 {
            assert!(pool.submit(test_job((i, 0), i as i64)));
        }
        let mut buf = Vec::new();
        pool.cancel_queued_into(|j| j.key.0 % 2 == 0, &mut buf);
        assert_eq!(buf.len(), 2, "deux tâches impaires annulées");
        assert_eq!(pool.in_flight(), 2);
        pool.cancel_queued_into(|_| true, &mut buf);
        assert!(buf.is_empty());
        assert_eq!(pool.in_flight(), 2);
    }

    /// **Bench (ignoré)** : compaction d'une file de 24 tâches sans annulation
    /// (cas d'un frame stable) — ancienne implémentation (allocation d'un
    /// `Vec` de conservation) contre `cancel_where_into` (en place).
    /// `cargo test --bin minecraft_rs --profile test bench_cancel_where -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_cancel_where_en_place() {
        use std::time::Instant;
        fn old_cancel(state: &mut QueueState, keep: impl Fn(&LodJob) -> bool) -> Vec<LodJob> {
            let mut kept = Vec::with_capacity(state.jobs.len());
            let mut cancelled = Vec::new();
            for q in state.jobs.drain(..) {
                if keep(&q.job) {
                    kept.push(q);
                } else {
                    cancelled.push(q.job);
                }
            }
            state.jobs = kept;
            cancelled
        }
        let mut state = QueueState::default();
        for i in 0..24 {
            state.push(test_job((i, 0), i as i64), i as u64);
        }
        let n = 200_000usize;
        let mut acc = 0usize;
        let t = Instant::now();
        for _ in 0..n {
            let cancelled = old_cancel(&mut state, |_| true);
            acc = acc.wrapping_add(cancelled.len());
        }
        let old_ms = t.elapsed().as_secs_f64() * 1000.0;
        let mut out = Vec::new();
        let t = Instant::now();
        for _ in 0..n {
            state.cancel_where_into(|_| true, &mut out);
            acc = acc.wrapping_add(out.len() + state.jobs.len());
        }
        let new_ms = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "[LOD-CANCEL] {n} compactions (24 tâches, 0 annulée) : ancienne {old_ms:.2} ms ({:.3} µs), en place {new_ms:.2} ms ({:.3} µs), gain ×{:.2}, acc={acc}",
            old_ms * 1000.0 / n as f64,
            new_ms * 1000.0 / n as f64,
            old_ms / new_ms.max(1e-9)
        );
        assert_eq!(state.jobs.len(), 24);
        assert!(out.is_empty());
    }

    #[test]
    fn annulation_cooperative_des_taches_en_cours() {
        data();
        // Stride 1 : calcul assez long pour qu'au moins un worker soit encore
        // en cours quand le thread principal signale l'obsolescence.
        let mut pool = DistantLodWorkers::new(1);
        let job = LodJob {
            key: (2, 2),
            stride: 1,
            revision: 3,
            seed: 42,
            dimension: Dimension::Overworld,
            priority: 0,
            source: LodJobSource::Worldgen,
        };
        assert!(pool.submit(job));
        // Attend que le worker ait commencé (tâche retirée de la file).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while pool.running() == 0 && std::time::Instant::now() < deadline {
            thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(pool.running(), 1, "tâche en cours de calcul");
        let marked = pool.cancel_running(|_| false);
        assert_eq!(marked, 1);
        assert_eq!(pool.cancelled_running(), 1);
        // Un second appel ne recompte pas la même tâche.
        assert_eq!(pool.cancel_running(|_| false), 0);
        let results = wait_for_results(&mut pool, 1, std::time::Duration::from_secs(60));
        assert_eq!(results.len(), 1);
        // Selon la fenêtre de course (tâche finie juste avant le signal), le
        // résultat peut être complet ou annulé ; s'il est annulé, le worker a
        // bien libéré sa place et le canal reste cohérent.
        assert_eq!(pool.in_flight(), 0);
        assert_eq!(pool.completed(), 1);
        assert_eq!(pool.running(), 0);

        // Une tâche non annulée produit toujours le mesh de référence après
        // utilisation de `cancel_running(true)`.
        let mut pool = DistantLodWorkers::new(1);
        let job = LodJob {
            key: (4, -1),
            stride: 8,
            revision: 9,
            seed: 42,
            dimension: Dimension::Overworld,
            priority: 0,
            source: LodJobSource::Worldgen,
        };
        assert!(pool.submit(job));
        assert_eq!(pool.cancel_running(|_| true), 0);
        let results = wait_for_results(&mut pool, 1, std::time::Duration::from_secs(60));
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].mesh.as_ref().expect("mesh non annulé"),
            &build_worldgen_column_lod(42, Dimension::Overworld, (4, -1), 8, 9)
                .expect("référence")
        );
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
                priority: 0,
                source: LodJobSource::Worldgen,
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
    fn workers_lod_par_defaut_adaptes_au_parallelisme() {
        let expected = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(DEFAULT_LOD_WORKERS, 8);
        let workers = default_lod_workers();
        assert_eq!(workers, expected);
        assert!((DEFAULT_LOD_WORKERS..=8).contains(&workers));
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
                priority: i as i64,
                source: LodJobSource::Worldgen,
            }));
        }
        // Aucun drain : `Drop` doit fermer la file puis joindre les threads
        // sans blocage (les résultats en attente sont simplement abandonnés).
        drop(pool);
    }
}
