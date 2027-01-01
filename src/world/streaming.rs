// world/streaming.rs - Chargement progressif des chunks autour du joueur
//
// `World::update_around_player` reste l'unique porte d'entrée du chargement /
// déchargement : ce module ne fournit que la **sélection** des chunks à générer
// quand un budget est fixé. Deux budgets complémentaires vivent sur `World` :
//
// * `World::chunk_budget` (`None` par défaut) : plafond **dur** du nombre de
//   chunks manquants générés par appel ;
// * `World::generation_budget_ms` (`None` par défaut) : plafond **temps** ; la
//   génération s'arrête avant de commencer un nouveau chunk dès que le temps
//   écoulé le dépasse (au moins un chunk est toujours tenté).
//
// Les deux valent `None` par défaut : tout est généré d'un coup, comme avant
// (les tests existants gardent donc exactement le même comportement). L'App
// fixe les deux budgets ([`DEFAULT_CHUNK_BUDGET`],
// [`DEFAULT_GENERATION_BUDGET_MS`]) pour que le jeu streame sans figer la frame.
//
// Ordre de génération : distance² au chunk du joueur croissante, puis `(x, z)`
// croissant pour départager les ex æquo. Le résultat est donc déterministe
// quelle que soit l'itération des maps.
//
// Maillage : [`MESH_REQUESTS_PER_FRAME`] sections au plus sont demandées par
// frame (sections sales d'abord, puis jamais maillées), et le balayage des
// sections manquantes parcourt les **anneaux de distance croissante** autour du
// joueur ([`ring_columns`]) au lieu de l'ordre lexicographique global. Les
// colonnes entièrement traitées sont mémorisées (`mesh_complete_chunks`) et
// sautées sans verrou : le coût du balayage ne dépend plus du nombre de chunks
// chargés mais des seules colonnes en cours de streaming.
use super::world::{ChunkKey, ChunkSet, World};
use crate::world::chunk::Chunk;
use crate::world::gen::carver::CarvingMask;
use crate::world::gen::dimension::Dimension;
use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

/// Budget de génération par frame utilisé par le jeu : au plus 16 chunks
/// manquants générés par appel de `update_around_player` (plafond dur). À
/// 60 FPS, un rayon de 20 (41×41 = 1681 chunks) se remplit en quelques
/// secondes ; le rayon 128 se remplit progressivement en arrière-plan, sans
/// freeze. Le budget temps ci-dessous borne en plus la durée réelle.
pub const DEFAULT_CHUNK_BUDGET: usize = 16;

/// Budget **temps** de génération par frame utilisé par le jeu (millisecondes).
///
/// 6 ms : à 60 FPS la frame dispose de ~16,6 ms ; la génération ne doit en
/// consommer qu'une fraction pour laisser le reste au maillage, à la physique,
/// au rendu et à l'UI. En release, un chunk coûte typiquement < 1 ms : le
/// plafond de 16 chunks reste atteignable dans le budget (les lots parallèles
/// rayon sont dimensionnés d'après le coût mesuré). En debug (~30 ms/chunk), le
/// budget limite de fait à un chunk par frame : la frame est bornée (pas de
/// freeze de ~0,5 s) au prix d'un remplissage plus lent — c'est le compromis
/// voulu, la vitesse de développement passant après la réactivité.
pub const DEFAULT_GENERATION_BUDGET_MS: f32 = 6.0;

impl World {
    /// Fixe (ou retire avec `None`) le budget de génération par appel de
    /// [`World::update_around_player`].
    pub fn set_chunk_budget(&mut self, budget: Option<usize>) {
        self.chunk_budget = budget;
    }

    /// Budget courant (`None` = génération complète en un appel).
    pub fn chunk_budget(&self) -> Option<usize> {
        self.chunk_budget
    }

    /// Fixe (ou retire avec `None`) le budget **temps** (ms) de génération par
    /// appel. Sans [`World::chunk_budget`], il est ignoré : la génération reste
    /// complète (comportement historique).
    pub fn set_generation_budget_ms(&mut self, budget: Option<f32>) {
        self.generation_budget_ms = budget;
    }

    /// Budget temps courant en millisecondes (`None` = pas de limite).
    pub fn generation_budget_ms(&self) -> Option<f32> {
        self.generation_budget_ms
    }

    /// Fixe les budgets du flush de lumière du chemin chaud (nombre de chunks
    /// et/ou millisecondes). `None` dans les deux champs : en mode streaming
    /// (`chunk_budget = Some`) les limites **moteur**
    /// [`crate::world::light::ENGINE_LIGHT_FLUSH_MAX_CHUNKS`] /
    /// [`crate::world::light::ENGINE_LIGHT_FLUSH_MAX_MS`] s'appliquent ;
    /// hors streaming, le flush reste complet en un appel (tests, appels
    /// historiques).
    pub fn set_light_flush_budget(&mut self, max_chunks: Option<usize>, max_ms: Option<f32>) {
        self.light_flush_budget_chunks = max_chunks;
        self.light_flush_budget_ms = max_ms;
    }

    /// Budgets de lumière courants `(chunks, ms)`.
    pub fn light_flush_budget(&self) -> (Option<usize>, Option<f32>) {
        (self.light_flush_budget_chunks, self.light_flush_budget_ms)
    }
}

/// Trie `missing` du plus proche au plus loin du chunk `center` et ne conserve
/// que les `budget` premiers.
///
/// `budget == None` laisse la liste intacte (comportement historique : le tri
/// de `generate_missing_chunks` s'occupe du déterminisme de la décoration).
/// `budget == Some(0)` vide la liste (aucune génération).
#[inline]
fn distance_order_key(key: ChunkKey, center: ChunkKey) -> (i64, i32, i32) {
    let dx = (key.0 as i64) - (center.0 as i64);
    let dz = (key.1 as i64) - (center.1 as i64);
    (dx * dx + dz * dz, key.0, key.1)
}

pub(crate) fn limit_to_nearest(
    missing: &mut Vec<ChunkKey>,
    center: ChunkKey,
    budget: Option<usize>,
) {
    let Some(budget) = budget else { return };
    if missing.len() <= budget {
        return;
    }
    // Sélection O(M) des `budget` premiers selon l'ordre total (distance², x,
    // z), puis tri des seuls éléments retenus : même ensemble et même ordre que
    // le tri complet + troncature, sans trier les ~2 000 clés écartées à
    // chaque frame de streaming.
    if budget == 0 {
        missing.clear();
        return;
    }
    let last = budget - 1;
    missing.select_nth_unstable_by_key(last, |&key| distance_order_key(key, center));
    missing.truncate(budget);
    missing.sort_unstable_by_key(|&key| distance_order_key(key, center));
}

/// Trie `missing` du plus proche au plus loin, **sans troncature** (chemin
/// asynchrone : la file d'envoi est bornée par le nombre de jobs en vol, pas
/// par le budget d'insertion).
pub(crate) fn sort_by_distance(missing: &mut [ChunkKey], center: ChunkKey) {
    missing.sort_unstable_by_key(|&key| distance_order_key(key, center));
}

/// Distance² (en chunks) entre `key` et `center`, utilisée comme priorité de
/// streaming/maillage. Le calcul en `i64` évite tout débordement.
pub(crate) fn chunk_distance2(key: ChunkKey, center: ChunkKey) -> i64 {
    let dx = (key.0 as i64) - (center.0 as i64);
    let dz = (key.1 as i64) - (center.1 as i64);
    dx * dx + dz * dz
}

/// Colonnes d'un **anneau carré** de rayon `ring` autour de `center`, dans un
/// ordre déterministe : `dx` croissant puis `dz` croissant. L'anneau 0 est le
/// chunk central ; l'anneau `r` contient les colonnes à distance de Chebyshev
/// exactement `r`.
///
/// C'est l'ordre du streaming Vanilla (`ViewArea`/tickets joueur : carré de
/// rayon `renderDistance`), et il garantit que les sections proches du joueur
/// sont maillées avant celles du bord, sans tri global ni allocation.
pub(crate) fn ring_columns(center: ChunkKey, ring: i32) -> impl Iterator<Item = ChunkKey> {
    let r = ring.max(0);
    // Périmètre seul (O(8r) colonnes au lieu de balayer le carré (2r+1)² et
    // filtrer) : pour `dx` sur les bords (`±r`), tous les `dz` ; sinon
    // seulement `dz = ±r`. L'ordre `dx` croissant puis `dz` croissant est
    // identique au filtrage du carré (aucune allocation par anneau).
    (-r..=r).flat_map(move |dx| {
        let full_row = dx == -r || dx == r;
        let mut next_index = 0i32;
        std::iter::from_fn(move || {
            if full_row {
                if next_index > 2 * r {
                    return None;
                }
                let dz = next_index - r;
                next_index += 1;
                Some((center.0 + dx, center.1 + dz))
            } else {
                let dz = if next_index == 0 {
                    -r
                } else if next_index == 1 && r > 0 {
                    r
                } else {
                    return None;
                };
                next_index += 1;
                Some((center.0 + dx, center.1 + dz))
            }
        })
    })
}

/// Priorité d'une section : distance² de sa colonne au joueur, puis clé
/// complète (déterminisme).
pub(crate) fn section_order_key(
    center: ChunkKey,
    key: super::world::SectionKey,
) -> (i64, i32, i32, u8) {
    (
        chunk_distance2(key.chunk_key(), center),
        key.cx,
        key.cz,
        key.sy,
    )
}

/// Nombre de threads de génération par défaut : le parallélisme matériel,
/// borné à 8 pour ne pas saturer une machine pendant le streaming. Le pool
/// rayon du maillage reste indépendant ; les deux se partagent le CPU.
pub fn default_async_threads() -> usize {
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8)
}

/// Demande de génération envoyée à un worker : clé + époque de streaming.
#[derive(Clone, Copy, Debug)]
struct GenerationJob {
    key: ChunkKey,
    epoch: u64,
}

/// Chunk terminé renvoyé par un worker. `epoch` permet au thread principal de
/// jeter un résultat devenu obsolète (joueur/distance de rendu déplacés).
pub(crate) struct GenerationResult {
    pub(crate) key: ChunkKey,
    pub(crate) epoch: u64,
    pub(crate) chunk: Chunk,
    pub(crate) mask: Option<CarvingMask>,
}

/// Pool de génération de terrain **hors du thread principal**.
///
/// Chaque worker possède son propre cache de générateur worldgen
/// (`gen::with_world_gen` est thread-local : les `Rc` du graphe de densité ne
/// sont pas `Send`). Aucun générateur n'est partagé : la génération reste
/// identique au chemin synchrone (même graine, même dimension, même ordre
/// interne par chunk), seul le thread d'exécution change.
///
/// Retour par canal `mpsc` ; le thread principal draine au plus un petit lot
/// par frame (cf. `World::drain_async_chunks`). Le nombre de jobs **en vol**
/// est plafonné à `2 × threads` (backpressure : la file de requêtes ne peut
/// pas grandir sans borne, même si le monde est immense).
pub(crate) struct AsyncGenerator {
    sender: Sender<GenerationJob>,
    receiver: Receiver<GenerationResult>,
    threads: usize,
    dimension: Dimension,
    /// Monde superflat : les workers génèrent directement les couches du
    /// preset (aucun worldgen ni décoration).
    superflat: bool,
    /// Couches superflat personnalisées (`FlatLevelGeneratorSettings`), IDs de
    /// blocs depuis `min_y` ; `None` = preset par défaut de `fill_flat_chunk`.
    flat_layers: Option<Arc<Vec<u16>>>,
    /// Clés demandées et pas encore revenues (déduplication + backpressure).
    in_flight: ChunkSet,
}

impl AsyncGenerator {
    pub(crate) fn new(
        seed: i64,
        dimension: Dimension,
        superflat: bool,
        flat_layers: Option<Arc<Vec<u16>>>,
        threads: usize,
    ) -> Self {
        let threads = threads.max(1);
        let (job_tx, job_rx) = mpsc::channel::<GenerationJob>();
        let (result_tx, result_rx) = mpsc::channel::<GenerationResult>();
        // Un seul `Receiver` partagé : les workers se relaient sous ce verrou
        // (il n'est tenu que pendant le `recv`, jamais pendant la génération).
        let job_rx = Arc::new(Mutex::new(job_rx));
        for index in 0..threads {
            let jobs = job_rx.clone();
            let results = result_tx.clone();
            let layers = flat_layers.clone();
            let _ = thread::Builder::new()
                .name(format!("worldgen-{index}"))
                .spawn(move || loop {
                    let job = {
                        let guard = match jobs.lock() {
                            Ok(guard) => guard,
                            Err(_) => break,
                        };
                        match guard.recv() {
                            Ok(job) => job,
                            // `World` détruit (ou pool remplacé) : fin propre.
                            Err(_) => break,
                        }
                    };
                    let flat = layers.as_deref().map(|v| v.as_slice());
                    let (chunk, mask) =
                        super::world::generate_chunk(job.key, seed, dimension, superflat, flat);
                    if results
                        .send(GenerationResult {
                            key: job.key,
                            epoch: job.epoch,
                            chunk,
                            mask,
                        })
                        .is_err()
                    {
                        break;
                    }
                });
        }
        Self {
            sender: job_tx,
            receiver: result_rx,
            threads,
            dimension,
            superflat,
            flat_layers,
            in_flight: ChunkSet::default(),
        }
    }

    pub(crate) fn threads(&self) -> usize {
        self.threads
    }

    pub(crate) fn dimension(&self) -> Dimension {
        self.dimension
    }

    pub(crate) fn superflat(&self) -> bool {
        self.superflat
    }

    /// Couches superflat personnalisées du pool (`None` = preset par défaut).
    pub(crate) fn flat_layers(&self) -> Option<&[u16]> {
        self.flat_layers.as_deref().map(|v| v.as_slice())
    }

    /// Plafond de jobs simultanés (backpressure).
    pub(crate) fn capacity(&self) -> usize {
        self.threads * 2
    }

    pub(crate) fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    pub(crate) fn has_in_flight(&self) -> bool {
        !self.in_flight.is_empty()
    }

    pub(crate) fn is_in_flight(&self, key: ChunkKey) -> bool {
        self.in_flight.contains(&key)
    }

    /// Envoie un job si la clé n'est pas déjà en vol et qu'il reste de la
    /// place. Renvoie `false` quand le job est refusé (déduplication/cap).
    pub(crate) fn submit(&mut self, key: ChunkKey, epoch: u64) -> bool {
        if self.in_flight.contains(&key) || self.in_flight.len() >= self.capacity() {
            return false;
        }
        if self.sender.send(GenerationJob { key, epoch }).is_err() {
            return false;
        }
        self.in_flight.insert(key);
        true
    }

    /// Récupère un résultat terminé, sans bloquer. La clé quitte la file des
    /// jobs en vol quel que soit le sort réservé au résultat (inséré ou
    /// rejeté comme obsolète).
    pub(crate) fn poll(&mut self) -> Option<GenerationResult> {
        let result = self.receiver.try_recv().ok()?;
        self.in_flight.remove(&result.key);
        Some(result)
    }
}

/// Plafond d'insertions de chunks asynchrones par frame, même si le budget de
/// comptage est plus grand : borne aussi le coût de la lumière/du maillage
/// déclenché par l'insertion (les workers peuvent produire plus vite que le
/// thread principal ne doit consommer).
// 4 chunks/frame : à 144 Hz cela fait ~576 chunks/s, de quoi rattraper une
// rangée de 29 chunks en ~8 frames lors d'un déplacement rapide. Le budget
// temps `DEFAULT_GENERATION_BUDGET_MS` borne toujours la dépense d'insertion
// (décoration/lumière restent hors frame ou budgétées séparément).
pub const ASYNC_MAX_INSERTS_PER_FRAME: usize = 4;

/// Nombre maximal de chunks décorés par frame en mode streaming asynchrone :
/// étale la décoration (et le recalcul de lumière qu'elle déclenche) au lieu
/// d'une rafale quand plusieurs voisinages 3×3 se complètent d'un coup.
pub const ASYNC_DECORATE_PER_FRAME: usize = 1;

/// Nombre maximal de **sections** dont le maillage est demandé par frame.
///
/// Ce n'est pas une valeur de gameplay : c'est le débit d'entrée de
/// l'`AsyncMesher` côté thread principal. Il est aligné sur les autres budgets
/// par frame du pipeline (`DEFAULT_CHUNK_BUDGET` = 16 insertions,
/// `DEFAULT_UPLOAD_BUDGET` = 24 uploads GPU) : produire plus vite que l'upload
/// ne ferait qu'accumuler des meshes CPU. Les sections **sales** (édition,
/// décoration, lumière) sont demandées en premier, puis les sections jamais
/// maillées, les plus proches du joueur d'abord.
pub const MESH_REQUESTS_PER_FRAME: usize = 24;

/// Nombre maximal de chunks qu'un monde **au repos** peut retenir pour une
/// distance de rendu et une marge données.
///
/// La zone générée est un carré de rayon `render_distance + stream_margin` ;
/// le déchargement utilise un rayon supérieur de **2 chunks**
/// (`update_around_player`), une hystérésis volontaire qui évite de recharger
/// une rangée à chaque franchissement de bord. La borne dure est donc
/// `(2 × (render_distance + stream_margin + 2) + 1)²` : à rayon 20 + marge 3,
/// 51² = 2 601 chunks (la cible utile de 47² = 2 209 chunks, plus la couronne
/// de rétention). Ce n'est **pas** une fuite : le déchargement s'applique à
/// chaque appel et la taille est bornée par cette valeur. Seuls les meshes
/// arrivés après le déchargement de leur colonne (AsyncMesher) sont nettoyés
/// au passage par `orphan_meshes`.
pub fn max_retained_chunks(render_distance: i32, stream_margin: i32) -> usize {
    let radius = (render_distance + stream_margin + 2).max(0) as usize;
    let side = 2 * radius + 1;
    side * side
}

/// Marge de chunks préchargés/décorés au-delà de la distance de rendu. Elle est
/// générée et conservée pour que le streaming se produise hors champ, mais
/// n'est ni maillée ni dessinée avant d'entrer dans la distance de rendu.
///
/// **Minimum 2** : la décoration (`ChunkStatus.FEATURES`) exige les 8 voisins
/// chargés. Avec une marge de 1, les chunks de la couronne visible à distance
/// `render_distance` ont leur voisin extérieur à `render_distance + 1` chargé,
/// mais ce voisin n'a pas encore les siens : la bordure visible ne peut être
/// décorée qu'après le déplacement du joueur (les chunks de l'anneau extérieur
/// restaient invisibles/retardés). Avec 2, l'anneau `render_distance + 1` est
/// pré-décoré et toute la couronne visible est prête avant d'entrer dans le
/// champ, tout en restant hors du maillage/rendu. Pour les grandes distances
/// (≥ 16), 3 chunks masquent le streaming d'un déplacement rapide.
pub fn preload_margin(render_distance: i32) -> i32 {
    if render_distance >= 16 {
        // 3 chunks de marge suffisent à masquer le streaming quand le joueur
        // avance à vitesse normale. L'ancienne marge de 8 portait le préchargement
        // d'un rayon 32 à 81×81 = 6 561 chunks (dont ~2 300 jamais visibles),
        // soit ~70 s de génération + décoration + lumière avant l'entrée en jeu.
        // À 3, la cible est 71×71 = 5 041 chunks (−23 %) pour la même zone
        // visible (65×65), et la couronne reste préchargée hors champ.
        3
    } else {
        2
    }
}

/// Au-delà de ce nombre de chunks chargés, le recalage de lumière de fin de
/// streaming n'est pas effectué d'un bloc (le coût serait une frame géante) :
/// le chemin asynchrone garde alors l'éclairage incrémental par frame, comme
/// le streaming synchrone budgété. En dessous (petites zones, tests), le
/// recalage complet rend la lumière **identique** au chemin synchrone.
pub const ASYNC_LIGHT_RESYNC_MAX_CHUNKS: usize = 32;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::CHUNK_SIZE_X;
    use cgmath::Point3;
    use std::collections::HashSet;

    /// Position monde au centre du chunk `(cx, cz)` (y sans importance).
    fn center_of(cx: i32, cz: i32) -> Point3<f32> {
        Point3::new(
            cx as f32 * CHUNK_SIZE_X as f32 + 0.5,
            70.0,
            cz as f32 * CHUNK_SIZE_X as f32 + 0.5,
        )
    }

    /// Clés attendues pour un carré de rayon `r` autour de `(0, 0)`.
    fn expected_square(r: i32) -> HashSet<ChunkKey> {
        let mut keys = HashSet::new();
        for cx in -r..=r {
            for cz in -r..=r {
                keys.insert((cx, cz));
            }
        }
        keys
    }

    /// Budget 4, rayon 4 : le premier appel ajoute au plus 4 chunks, les plus
    /// proches ; les appels suivants complètent tout le carré.
    #[test]
    fn chunk_budget_limits_generation_per_call() {
        let mut world = World::with_seed(42);
        world.render_distance = 4;
        world.set_chunk_budget(Some(4));
        let pos = center_of(0, 0);

        world.update_around_player(pos);
        assert!(
            world.chunks.len() <= 4,
            "un seul appel ne génère que le budget : {} chunks",
            world.chunks.len()
        );
        assert!(!world.chunks.is_empty(), "au moins un chunk généré");
        // Les chunks générés sont les plus proches du joueur : (0,0) puis les
        // quatre voisins directs sont à distance² ≤ 1.
        for &(x, z) in world.chunks.keys() {
            assert!(
                x * x + z * z <= 1,
                "chunk ({x}, {z}) généré avant un chunk plus proche"
            );
        }

        // Appels répétés (avec marge) : tout le carré finit par exister.
        let expected = expected_square(4);
        let mut calls = 0;
        while !expected.iter().all(|k| world.chunks.contains_key(k)) && calls < 64 {
            world.update_around_player(pos);
            calls += 1;
        }
        for key in &expected {
            assert!(world.chunks.contains_key(key), "chunk {key:?} manquant");
        }
        assert_eq!(world.chunks.len(), expected.len(), "aucun chunk en trop");
    }

    /// Sans budget (`None`, défaut), un seul appel génère tout le carré :
    /// comportement historique conservé pour les tests et les appelants directs.
    #[test]
    fn chunk_budget_none_generates_everything() {
        let mut world = World::with_seed(42);
        assert_eq!(world.chunk_budget(), None, "défaut = pas de budget");
        assert_eq!(
            world.generation_budget_ms(),
            None,
            "défaut = pas de budget temps"
        );
        world.render_distance = 2;
        world.update_around_player(center_of(0, 0));
        assert_eq!(
            world.chunks.len(),
            expected_square(2).len(),
            "5×5 chunks en un appel"
        );
        for key in expected_square(2) {
            assert!(world.chunks.contains_key(&key), "chunk {key:?} manquant");
        }
    }

    /// Budget temps quasi nul + grand rayon : un appel ne fait progresser
    /// qu'un chunk (le premier est toujours tenté), et les appels répétés
    /// finissent par tout remplir. Déterministe : un budget de 0 ms est
    /// dépassé dès le premier chunk, donc l'arrêt est certain.
    #[test]
    fn generation_time_budget_stops_early() {
        let mut world = World::with_seed(42);
        world.render_distance = 4;
        world.set_chunk_budget(Some(64)); // plafond dur volontairement large
        world.set_generation_budget_ms(Some(0.0));
        let pos = center_of(0, 0);

        world.update_around_player(pos);
        assert!(
            (1..=2).contains(&world.chunks.len()),
            "budget temps nul : au plus 1-2 chunks, obtenu {}",
            world.chunks.len()
        );
        assert!(world.chunks.contains_key(&(0, 0)), "le plus proche d'abord");

        // Appels répétés : tout le carré de rayon 4 finit par être chargé.
        let expected = expected_square(4);
        let mut calls = 0;
        while !expected.iter().all(|k| world.chunks.contains_key(k)) && calls < expected.len() + 8 {
            world.update_around_player(pos);
            calls += 1;
        }
        for key in &expected {
            assert!(world.chunks.contains_key(key), "chunk {key:?} manquant");
        }
        assert_eq!(world.chunks.len(), expected.len(), "aucun chunk en trop");
    }

    /// Sans budget temps (`None`), le budget de comptage garde exactement son
    /// comportement historique. Un budget temps seul (sans budget de comptage)
    /// est ignoré : la génération reste complète.
    #[test]
    fn generation_time_budget_none_is_legacy() {
        // (a) comptage seul.
        let mut world = World::with_seed(42);
        world.render_distance = 4;
        world.set_chunk_budget(Some(4));
        assert_eq!(world.generation_budget_ms(), None);
        world.update_around_player(center_of(0, 0));
        assert_eq!(world.chunks.len(), 4, "plafond de comptage inchangé");

        // (b) temps seul, sans plafond de comptage : ignoré (comportement
        // historique = tout générer).
        let mut legacy = World::with_seed(42);
        legacy.render_distance = 2;
        legacy.set_generation_budget_ms(Some(0.0));
        assert_eq!(legacy.chunk_budget(), None);
        legacy.update_around_player(center_of(0, 0));
        assert_eq!(
            legacy.chunks.len(),
            expected_square(2).len(),
            "budget temps sans budget de comptage = aucun effet"
        );
    }

    /// Rejouer le même appel est idempotent, et réduire la distance de rendu
    /// décharge la couronne sans que le joueur bouge (le fast path tient compte
    /// de `render_distance`, pas seulement du centre).
    #[test]
    fn streaming_is_idempotent_and_tracks_render_distance() {
        let mut world = World::with_seed(1);
        world.render_distance = 3;
        world.update_around_player(center_of(0, 0));
        assert_eq!(world.chunks.len(), expected_square(3).len());
        world.update_around_player(center_of(0, 0));
        assert_eq!(world.chunks.len(), expected_square(3).len(), "idempotent");

        // `unload_distance` = render_distance + 2 : 25 chunks restent en cache.
        world.render_distance = 0;
        world.update_around_player(center_of(0, 0));
        assert_eq!(
            world.chunks.len(),
            25,
            "couronne déchargée sans déplacement"
        );
        assert!(world.chunks.contains_key(&(0, 0)));
    }

    /// `limit_to_nearest` est déterministe : distance² puis `(x, z)`, et
    /// `Some(0)` ne garde rien.
    #[test]
    fn limit_to_nearest_orders_and_truncates() {
        let mut missing = vec![(2, 0), (0, 1), (-1, 0), (0, -1), (1, 0), (0, 0)];
        limit_to_nearest(&mut missing, (0, 0), Some(4));
        assert_eq!(missing, vec![(0, 0), (-1, 0), (0, -1), (0, 1)]);
        // Les clés restantes sont stables sur une entrée mélangée.
        let mut shuffled = vec![(0, 1), (0, 0), (1, 0), (-1, 0), (0, -1)];
        limit_to_nearest(&mut shuffled, (0, 0), Some(3));
        assert_eq!(shuffled, vec![(0, 0), (-1, 0), (0, -1)]);

        let mut none_left = vec![(0, 0)];
        limit_to_nearest(&mut none_left, (0, 0), Some(0));
        assert!(none_left.is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : sélection des 16 chunks les
    /// plus proches parmi un carré 47×47 (2 209 clés, config rayon 20 + marge
    /// 3) ; compare le tri complet (ancien) à `select_nth` + tri des 16.
    /// `cargo test --bin minecraft_rs --profile test bench_limit_to_nearest -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_limit_to_nearest() {
        let radius = 20 + 3;
        let all: Vec<ChunkKey> = (-radius..=radius)
            .flat_map(|x| (-radius..=radius).map(move |z| (x, z)))
            .collect();
        let center = (0, 0);
        let iterations = 50usize;
        let t0 = std::time::Instant::now();
        let mut acc = 0usize;
        for _ in 0..iterations {
            let mut keys = all.clone();
            let budget = 16usize;
            if keys.len() > budget {
                keys.sort_by_key(|&(x, z)| {
                    let dx = (x as i64) - (center.0 as i64);
                    let dz = (z as i64) - (center.1 as i64);
                    (dx * dx + dz * dz, x, z)
                });
                keys.truncate(budget);
            }
            acc += keys.len();
            std::hint::black_box(&keys);
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        let mut expected_acc = 0usize;
        for _ in 0..iterations {
            let mut keys = all.clone();
            limit_to_nearest(&mut keys, center, Some(16));
            expected_acc += keys.len();
            std::hint::black_box(&keys);
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(acc, expected_acc);
        // Même ensemble et même ordre que le tri complet.
        let mut ref_keys = all.clone();
        ref_keys.sort_by_key(|&(x, z)| {
            let dx = (x as i64) - (center.0 as i64);
            let dz = (z as i64) - (center.1 as i64);
            (dx * dx + dz * dz, x, z)
        });
        ref_keys.truncate(16);
        let mut got = all.clone();
        limit_to_nearest(&mut got, center, Some(16));
        assert_eq!(got, ref_keys);
        println!(
            "[STREAM-LIMIT] {} clés × {iterations} : tri complet {old_ms:.2} ms, select_nth {new_ms:.2} ms, gain ×{:.1}",
            all.len(),
            old_ms / new_ms.max(1e-6)
        );
    }

    /// Les anneaux de maillage couvrent exactement le carré de rayon `r`, sans
    /// doublon, dans un ordre déterministe : le centre d'abord, puis les
    /// anneaux de distance de Chebyshev croissante (priorité au joueur).
    #[test]
    fn ring_columns_cover_square_in_distance_order() {
        let center = (4, -3);
        assert_eq!(ring_columns(center, 0).collect::<Vec<_>>(), vec![center]);

        let mut all = Vec::new();
        let mut seen = HashSet::new();
        for ring in 0..=3 {
            let columns: Vec<ChunkKey> = ring_columns(center, ring).collect();
            let expected = if ring == 0 { 1 } else { 8 * ring as usize };
            assert_eq!(
                columns.len(),
                expected,
                "un anneau de rayon {ring} a 8r colonnes (1 pour le centre)"
            );
            // Toutes les colonnes de l'anneau sont à distance de Chebyshev r.
            for &(x, z) in &columns {
                let dx = (x - center.0).abs();
                let dz = (z - center.1).abs();
                assert_eq!(dx.max(dz), ring, "({x},{z}) hors de l'anneau {ring}");
                assert!(seen.insert((x, z)), "doublon ({x},{z})");
            }
            all.extend(columns);
        }
        assert_eq!(all.len(), 7 * 7, "carré 7×7 exactement");
        // Ordre stable : rejouer donne exactement la même suite.
        let replay: Vec<ChunkKey> = (0..=3).flat_map(|r| ring_columns(center, r)).collect();
        assert_eq!(all, replay);
        // Priorité : l'anneau 1 est demandé avant l'anneau 3.
        assert!(chunk_distance2((center.0 + 1, center.1), center)
            < chunk_distance2((center.0 + 3, center.1), center));
    }

    /// L'itérateur optimisé du périmètre produit exactement la même séquence
    /// que le filtrage du carré complet (ordre `dx` puis `dz` croissants),
    /// sans parcourir les colonnes intérieures.
    #[test]
    fn ring_columns_fast_matches_full_square_filter() {
        for center in [(0, 0), (7, -4)] {
            for ring in 0..=5 {
                let fast: Vec<ChunkKey> = ring_columns(center, ring).collect();
                let r = ring;
                let reference: Vec<ChunkKey> = (-r..=r)
                    .flat_map(move |dx| {
                        (-r..=r).filter_map(move |dz| {
                            (dx.abs().max(dz.abs()) == r)
                                .then_some((center.0 + dx, center.1 + dz))
                        })
                    })
                    .collect();
                assert_eq!(fast, reference, "centre {center:?}, anneau {ring}");
            }
        }
    }

    /// La marge de préchargement couvre toujours les 8 voisins de chaque
    /// chunk visible : sans cela la décoration (qui exige le voisinage 3×3)
    /// ne peut jamais traiter la bordure de la distance de rendu, qui reste
    /// absente jusqu'au déplacement du joueur.
    #[test]
    fn preload_margin_covers_visible_border_neighbors() {
        for rd in 0..=32 {
            let margin = preload_margin(rd);
            assert!(
                margin >= 1,
                "rd {rd} : marge {margin} ne charge pas les voisins 3×3 de la bordure"
            );
            // Distance par défaut du jeu : 2 chunks de marge (l'anneau
            // `rd + 1` est pré-décoré avant d'entrer dans le champ).
            if rd < 16 {
                assert!(margin >= 2, "rd {rd} : marge {margin} < 2");
            }
            let r = rd + margin;
            for cx in -rd..=rd {
                for cz in -rd..=rd {
                    for dx in -1..=1 {
                        for dz in -1..=1 {
                            let nx = cx + dx;
                            let nz = cz + dz;
                            assert!(
                                nx.abs() <= r && nz.abs() <= r,
                                "rd {rd} marge {margin} : voisin ({nx},{nz}) du visible ({cx},{cz}) hors zone"
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(preload_margin(12), 2, "distance de rendu par défaut");
        assert_eq!(preload_margin(20), 3);
    }

    /// La borne de rétention est `(2 × (distance + marge + 2) + 1)²` : le
    /// déchargement s'applique à chaque appel et nettoie **toutes** les maps
    /// latérales en une passe, sans accumulation lors des téléports.
    #[test]
    fn unload_is_bounded_and_sweeps_all_side_maps() {
        use crate::world::world::SectionKey;

        let mut world = World::with_seed(7);
        world.render_distance = 2;
        world.stream_margin = 1;
        // Budget de génération nul : aucun chunk manquant à générer, on ne
        // mesure que la rétention/le déchargement.
        world.set_chunk_budget(Some(0));

        // 15×15 chunks insérés directement (rayon 7 > rayon de déchargement 5).
        for cx in -7..=7 {
            for cz in -7..=7 {
                let mut chunk = Chunk::new(cx, cz);
                chunk.mark_light_initialized();
                world.chunks.insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        // Maps latérales d'un chunk qui sera déchargé : elles doivent toutes
        // disparaître en un seul passage.
        let far = (7, 0);
        let far_section = SectionKey::at(far.0, far.1, 0);
        world
            .meshes
            .insert(far, Arc::new(Mutex::new(None)));
        world.mesh_revisions.insert(far, 1);
        world
            .section_meshes
            .insert(far_section, Arc::new(Mutex::new(None)));
        world.section_mesh_revisions.insert(far_section, 1);
        world.meshed_sections.insert(far_section);
        world.dirty_sections.insert(far_section);
        world.light_pending.insert(far);

        world.update_around_player(center_of(0, 0));

        let bound = max_retained_chunks(2, 1);
        assert_eq!(bound, 11 * 11, "rayon 5 → carré 11×11");
        // Configuration signalée par l'utilisateur : 20 + marge 3. La cible
        // utile est 47² = 2 209 ; la rétention (+2) borne à 51² = 2 601.
        assert_eq!(max_retained_chunks(20, 3), 2601);
        assert_eq!((2 * (20 + 3) + 1) * (2 * (20 + 3) + 1), 2209);
        assert!(
            world.chunks.len() <= bound,
            "rétention bornée : {} > {bound}",
            world.chunks.len()
        );
        assert_eq!(world.chunks.len(), bound, "tout le carré de rétention reste");
        assert!(!world.chunks.contains_key(&far), "chunk lointain déchargé");
        assert!(!world.meshes.contains_key(&far));
        assert!(!world.mesh_revisions.contains_key(&far));
        assert!(!world.section_meshes.contains_key(&far_section));
        assert!(!world.section_mesh_revisions.contains_key(&far_section));
        assert!(!world.meshed_sections.contains(&far_section));
        assert!(!world.dirty_sections.contains(&far_section));
        assert!(!world.light_pending.contains(&far));

        // Téléport loin : tout le carré précédent est déchargé, sans résidu.
        let far_pos = cgmath::Point3::new(
            100.0 * CHUNK_SIZE_X as f32 + 0.5,
            70.0,
            100.0 * CHUNK_SIZE_X as f32 + 0.5,
        );
        world.update_around_player(far_pos);
        assert!(world.chunks.is_empty(), "aucun chunk ne survit au téléport");
        assert!(world.section_meshes.is_empty());
        assert!(world.section_mesh_revisions.is_empty());
        assert!(world.light_pending.is_empty());
    }
}
