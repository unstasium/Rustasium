// world/tick.rs — Planificateur de ticks unifié (Vanilla `LevelTicks`).
//
// **[`World::tick`]** est le point d'entrée unique de la simulation : il exécute
// les phases suivantes, dans l'ordre Vanilla :
//
//   1. **ticks planifiés** : une **file unique** partagée par les fluides
//      (`TickKind::Fluid`) et les blocs (`TickKind::Block`), ordonnée par
//      échéance (`due_tick`), puis priorité Vanilla (`HIGH` avant `NORMAL`),
//      puis ordre d'insertion (`seq`) ; dédupliquée par `(position, kind)`
//      tant que le tick est en attente (Vanilla
//      `LevelChunkTicks.ticksPerPosition`) ;
//   2. **neighbor updates** : file de positions éditées, alimentée par
//      [`World::set_state_world`] et drainée par le cascade existant
//      [`World::on_neighbor_changed`] (conversions lave/eau + planification
//      des fluides voisins) ; flood borné (`MAX_NEIGHBOR_UPDATES_PER_FLUSH`)
//      et dédupliqué ;
//   3. **random ticks** (Vanilla `ServerLevel.tickChunk`) : `randomTickSpeed`
//      positions tirées par **section de 16³** et par tick, dans les chunks
//      chargés proches du joueur (rayon de simulation) ; chaque random tick
//      tombant sur un bloc réagissant l'active : cultures (changement local
//      `age`), feu (planification du premier tick), feuilles (distance BFS,
//      décomposition), glace/neige (fonte), farmland (hydratation/séchage),
//      herbe (extension), pousses (croissance → feature d'arbre). Les
//      comportements locaux sont écrits sous le verrou du chunk ; les
//      comportements **monde** (voisins, colonne de ciel, worldgen) sont
//      différés après libération du verrou (`block::random_tick_world`) ;
//      la **précipitation** (chaudrons, 5 % par cauldron exposé) est servie
//      dans la même phase (`block::precipitation_tick`) ;
//   4. **fluides** : les ticks de fluides échus de la file unifiée
//      ([`World::tick_fluids`], conservé en wrapper de compatibilité) ;
//   5. **redstone** : la file [`crate::redstone::RedstoneTicks`] du monde
//      (cascade existante `redstone::tick`) ;
//   6. **TNT amorcé** : les `PrimedTnt` du registre de module
//      (`block_entity::tnt::tick_all` — gravité, fuse 80, explosion rayon 4
//      à fuse 0), après les blocs/fluides comme les entités de Vanilla.
//
// L'horloge du monde (`TickScheduler::now`) avance d'**un pas par tick de
// monde** : les ticks de blocs et de fluides la partagent, comme les deux
// `LevelTicks` (blocs/fluides) d'un `ServerLevel`. `World::tick_fluids()` reste
// appelable seul (boucle de jeu pas encore recâblée) : il avance l'horloge puis
// sert les ticks de fluides — **ne pas** l'appeler en plus de `World::tick`.
//
// Les phases « planifié / neighbor / random » de `World::tick` **groupent** les
// notifications de voisinage des éditions qui y ont lieu (dédup) ; les phases
// fluides/redstone notifient de façon synchrone (comportement historique : un
// fluide qui s'écoule planifie son successeur sans décalage d'un tick).
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet, VecDeque};
use std::hash::BuildHasherDefault;

use crate::entity::rand_int;
use crate::world::block::{block_of_state, is_installed};
use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::command_block::CommandSource;
use crate::world::fluid::FluidKind;
use crate::world::world::{ChunkHasher, ChunkKey, ChunkSet, World};

/// Ensemble de `(position, nature)` de ticks planifiés à hachage rapide
/// (`ChunkHasher`, style FxHash) : `schedule` insère et
/// `take_due_where_into`/`pop_due_where` retirent à chaque tick servi.
type PendingTickSet =
    HashSet<(Pos, TickKind), BuildHasherDefault<ChunkHasher>>;

/// Ensemble de positions de neighbor updates à hachage rapide : `push` insère
/// et `pop` retire à chaque position drainée par [`World::tick`].
type NeighborPosSet = HashSet<Pos, BuildHasherDefault<ChunkHasher>>;

/// Position monde (coordonnées blocs).
pub type Pos = (i32, i32, i32);

/// `randomTickSpeed` du moteur : random ticks par **section de 16³** et par
/// tick (règle de jeu Vanilla `randomTickSpeed`, défaut 3).
pub const DEFAULT_RANDOM_TICK_SPEED: u32 = 3;

/// Borne de ticks planifiés servis par tick de monde, par nature (Vanilla
/// `ServerLevel` : 65 536 ticks de blocs et 65 536 ticks de fluides).
pub const MAX_SCHEDULED_TICKS_PER_TICK: usize = 65_536;

/// Borne de neighbor updates traitées par drain : garde-fou anti-boucle quand
/// une cascade d'éditions se réveille en chaîne ; le reste de la file est
/// traité au drain suivant (aucune position n'est perdue).
pub const MAX_NEIGHBOR_UPDATES_PER_FLUSH: usize = 65_536;

/// Hauteur d'une section de chunk (Vanilla : sections de 16³).
const SECTION_HEIGHT: usize = 16;

/// Nombre de sections d'un chunk (`CHUNK_SIZE_Y / 16`).
const SECTIONS_PER_CHUNK: usize = CHUNK_SIZE_Y / SECTION_HEIGHT;

/// Clé de chunk d'une position monde.
#[inline]
pub(crate) fn chunk_key_of(pos: Pos) -> ChunkKey {
    (
        pos.0.div_euclid(CHUNK_SIZE_X as i32),
        pos.2.div_euclid(CHUNK_SIZE_Z as i32),
    )
}

/// Remplit `out` avec les clés des chunks à ticker, dans l'ordre trié
/// `(cx, cz)` : carré `(2·simulation_distance+1)²` autour du centre de
/// simulation s'il est connu (Vanilla `ServerChunkCache.tickChunks` ne ticke
/// que les chunks « ticking » dans la distance de simulation), sinon tous les
/// chunks chargés triés (tests, mondes sans joueur). Les clés du carré qui ne
/// sont pas chargées sont présentes : l'appelant doit tester `chunks`.
pub(crate) fn collect_tick_chunk_keys(world: &World, out: &mut Vec<ChunkKey>) {
    out.clear();
    match world.local_player.simulation_center {
        Some(center) if world.simulation_distance <= 64 => {
            let r = world.simulation_distance.max(0);
            let side = (2 * r + 1) as usize;
            out.reserve(side * side);
            for cx in (center.0 - r)..=(center.0 + r) {
                for cz in (center.1 - r)..=(center.1 + r) {
                    out.push((cx, cz));
                }
            }
        }
        _ => {
            out.extend(world.chunks.keys().copied());
            out.sort_unstable();
        }
    }
}

/// Accumulateur de chunks sales à déduplication **O(1)** (`ChunkSet`, même
/// hachage rapide que le reste du monde) tout en conservant l'**ordre
/// d'insertion** historique du `Vec` : remplacer `Vec::contains` linéaire par
/// une table de hachage évite un coût quadratique quand un tick touche des
/// centaines de chunks (neighbor updates en cascade, fluides, random ticks).
///
/// L'ordre des clés renvoyées est identique à l'ancien `extend_unique` (première
/// apparition seulement), donc les listes de chunks sales transmises au maillage
/// restent déterministes et inchangées.
pub(crate) struct DirtyChunks {
    keys: Vec<ChunkKey>,
    seen: ChunkSet,
}

impl DirtyChunks {
    pub(crate) fn new() -> Self {
        Self {
            keys: Vec::new(),
            seen: ChunkSet::default(),
        }
    }

    #[inline]
    pub(crate) fn insert(&mut self, key: ChunkKey) -> bool {
        if self.seen.insert(key) {
            self.keys.push(key);
            true
        } else {
            false
        }
    }

    #[inline]
    pub(crate) fn extend(&mut self, src: impl IntoIterator<Item = ChunkKey>) {
        for key in src {
            self.insert(key);
        }
    }

    #[inline]
    pub(crate) fn into_vec(self) -> Vec<ChunkKey> {
        self.keys
    }
}

/// Priorité d'un tick planifié (Vanilla `TickPriority`) : une valeur **plus
/// faible** est servie en premier à échéance égale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TickPriority {
    /// `TickPriority.HIGH` (-1) : servi avant `NORMAL`.
    High = -1,
    /// `TickPriority.NORMAL` (0) : priorité par défaut (fluides planifiés,
    /// ticks de blocs).
    Normal = 0,
}

impl TickPriority {
    /// Valeur Vanilla `TickPriority.getValue()` (`HIGH` = -1, `NORMAL` = 0),
    /// écrite dans le champ NBT `p` de `SavedTick`.
    pub fn java_value(self) -> i32 {
        match self {
            TickPriority::High => -1,
            TickPriority::Normal => 0,
        }
    }
}

/// Nature d'un tick planifié (la déduplication se fait par `(position, kind)`,
/// comme Vanilla déduplique par `(position, type de tick)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TickKind {
    /// Tick d'un fluide (Vanilla `LevelTicks<Fluid>`), servi par la phase
    /// fluides de [`World::tick`].
    Fluid(FluidKind),
    /// Tick planifié d'un **bloc**, identifié par son ID de bloc (Vanilla
    /// `LevelTicks<Block>`). Le comportement planifié est dispatché par
    /// [`crate::world::block::scheduled_tick`] (aujourd'hui le feu, qui se
    /// ré-arme lui-même) ; la redstone a sa propre file, les fluides leur
    /// `TickKind::Fluid`.
    Block(u16),
}

/// Tick planifié en attente ou servi (Vanilla `ScheduledTick`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduledTick {
    /// Tick du monde à partir duquel le tick peut être servi (`triggerTick`).
    pub due_tick: u64,
    /// Priorité Vanilla (servi avant les valeurs plus grandes).
    pub priority: TickPriority,
    /// Ordre d'insertion (`subTickOrder`) : départage échéance/priorité égales.
    pub seq: u64,
    pub pos: Pos,
    pub kind: TickKind,
}

impl Ord for ScheduledTick {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.due_tick, self.priority, self.seq).cmp(&(other.due_tick, other.priority, other.seq))
    }
}

impl PartialOrd for ScheduledTick {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// **File unique** des ticks planifiés (Vanilla `LevelTicks`), partagée par les
/// fluides et les blocs : une horloge, un compteur d'ordre d'insertion, un
/// ensemble de déduplication `(position, kind)`.
///
/// Ordre de service (Vanilla) : échéance → priorité → ordre d'insertion.
#[derive(Default)]
pub struct TickScheduler {
    /// Ticks en attente (tas min par échéance/priorité/insertion).
    queue: BinaryHeap<Reverse<ScheduledTick>>,
    /// `(position, kind)` déjà planifiés tant que le tick est en attente.
    pending: PendingTickSet,
    /// Horloge du monde : un pas par tick de monde.
    now: u64,
    /// Compteur monotone d'ordre d'insertion (`subTickOrder`).
    seq: u64,
    /// Tampon réutilisé des ticks échus refusés par `take_due_where_into`
    /// (aucune allocation par tick lorsque le filtre laisse des ticks en file).
    kept_back: Vec<ScheduledTick>,
}

impl TickScheduler {
    /// File vide, horloge à 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// Tick courant de l'horloge du monde (`LevelTicks` partagent l'horloge du
    /// `ServerLevel`).
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Avance l'horloge d'un pas (un tick de monde).
    pub fn advance(&mut self) {
        self.now += 1;
    }

    /// Planifie `kind` à `pos` dans `delay` ticks, avec `priority`.
    ///
    /// Renvoie `false` si `(pos, kind)` est déjà en attente (Vanilla
    /// `LevelChunkTicks.schedule` : pas de doublon tant que le tick est en
    /// file).
    pub fn schedule(
        &mut self,
        pos: Pos,
        kind: TickKind,
        delay: u32,
        priority: TickPriority,
    ) -> bool {
        if !self.pending.insert((pos, kind)) {
            return false;
        }
        self.seq += 1;
        self.queue.push(Reverse(ScheduledTick {
            due_tick: self.now + u64::from(delay),
            priority,
            seq: self.seq,
            pos,
            kind,
        }));
        true
    }

    /// Snapshot **trié** des ticks en attente (ordre Vanilla de service :
    /// échéance, priorité, ordre d'insertion). Utilisé par l'export Anvil
    /// (`block_ticks`/`fluid_ticks`, cf. `world::java_chunk_export`).
    pub fn pending_ticks(&self) -> Vec<ScheduledTick> {
        let mut ticks: Vec<ScheduledTick> = self.queue.iter().map(|r| r.0).collect();
        ticks.sort_unstable();
        ticks
    }

    /// Nombre de ticks en attente.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Vrai si aucun tick n'est en attente.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Extrait jusqu'à `limit` ticks **échus** (`due_tick <= now`) acceptés par
    /// `keep`, dans l'ordre Vanilla. Les ticks échus refusés **restent en
    /// file** (un seul parcours des échus par appel : les ticks refusés sont
    /// remis en tas).
    pub fn take_due_where(
        &mut self,
        limit: usize,
        keep: impl FnMut(&TickKind) -> bool,
    ) -> Vec<ScheduledTick> {
        let mut taken: Vec<ScheduledTick> = Vec::new();
        self.take_due_where_into(limit, keep, &mut taken);
        taken
    }

    /// Variante sans allocation de [`TickScheduler::take_due_where`] : vide
    /// `taken` puis y place les ticks servis (capacité réutilisée d'un appel à
    /// l'autre, tampon `kept_back` interne pour les ticks refusés).
    pub fn take_due_where_into(
        &mut self,
        limit: usize,
        mut keep: impl FnMut(&TickKind) -> bool,
        taken: &mut Vec<ScheduledTick>,
    ) {
        taken.clear();
        self.kept_back.clear();
        while let Some(Reverse(next)) = self.queue.peek().copied() {
            if next.due_tick > self.now {
                break;
            }
            self.queue.pop();
            if taken.len() >= limit || !keep(&next.kind) {
                self.kept_back.push(next);
            } else {
                self.pending.remove(&(next.pos, next.kind));
                taken.push(next);
            }
        }
        while let Some(tick) = self.kept_back.pop() {
            self.queue.push(Reverse(tick));
        }
    }

    /// Retire le **prochain** tick échu si `keep` l'accepte (les ticks échus
    /// refusés restent en file). `None` si le prochain échu est refusé ou si
    /// aucun tick n'est échu : c'est la primitive O(1) du drain des fluides.
    pub fn pop_due_where(&mut self, keep: impl FnOnce(&TickKind) -> bool) -> Option<ScheduledTick> {
        let Reverse(next) = *self.queue.peek()?;
        if next.due_tick > self.now || !keep(&next.kind) {
            return None;
        }
        self.queue.pop();
        self.pending.remove(&(next.pos, next.kind));
        Some(next)
    }
}

/// File des **neighbor updates** : positions **éditées** en attente de
/// notification de leur voisinage (Vanilla `Level.updateNeighborsAt`).
///
/// Dédupliquée tant qu'une position est en attente (FIFO : l'ordre Vanilla des
/// éditions est conservé) ; drainée par [`World::flush_neighbor_updates`],
/// bornée par [`MAX_NEIGHBOR_UPDATES_PER_FLUSH`].
#[derive(Default)]
pub struct NeighborQueue {
    queue: VecDeque<Pos>,
    queued: NeighborPosSet,
    /// Notifications traitées depuis la création du monde (diagnostic/tests).
    pub processed: u64,
}

impl NeighborQueue {
    /// Enfile `pos` (renvoie `false` si elle est déjà en attente).
    pub fn push(&mut self, pos: Pos) -> bool {
        if !self.queued.insert(pos) {
            return false;
        }
        self.queue.push_back(pos);
        true
    }

    /// Retire la plus ancienne position en attente (FIFO).
    pub fn pop(&mut self) -> Option<Pos> {
        let pos = self.queue.pop_front()?;
        self.queued.remove(&pos);
        Some(pos)
    }

    /// Nombre de positions en attente.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Vrai si aucune position n'est en attente.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Phase d'un tick de monde, dans l'ordre d'exécution Vanilla
/// (`World::phase_log`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickPhase {
    /// Ticks planifiés (échéance + priorité) — blocs.
    Scheduled,
    /// Neighbor updates en attente.
    NeighborUpdates,
    /// Random ticks (`random_tick_speed` par section de 16³).
    RandomTicks,
    /// Ticks de fluides échus.
    Fluids,
    /// Ticks redstone (file du monde).
    Redstone,
    /// Capteurs sculk : sélection/trajet des vibrations et phases
    /// active/cooldown (`VibrationSystem.Ticker` + `SculkSensorBlock.tick`).
    SculkSensors,
    /// Entités légères du monde : **TNT amorcé** (`PrimedTnt.tick`), après les
    /// blocs/fluides comme les entités de `ServerLevel.tick`.
    Tnt,
    /// Blocs de commande (impulse, chain, repeating) : s'activent à 20 Hz.
    CommandBlocks,
}

impl World {
    /// Plafond de commandes en attente (`maxCommandChainLength` Vanilla).
    pub const MAX_PENDING_COMMANDS: usize = 65_536;

    /// **Un tick de monde** : point d'entrée unique de la simulation.
    ///
    /// Phases, dans l'ordre Vanilla :
    ///   1. ticks planifiés de blocs (priorité `HIGH` avant `NORMAL`) ;
    ///   2. neighbor updates (file alimentée par `set_state_world`) ;
    ///   3. random ticks (`random_tick_speed` par section 16³, rayon de
    ///      simulation autour du joueur) ;
    ///   4. fluides ([`World::tick_fluids`] sans l'avancée d'horloge) ;
    ///   5. redstone (`redstone::tick` sur la file du monde) ;
    ///   6. TNT amorcé (`PrimedTnt.tick` : gravité, fuse, explosion rayon 4) —
    ///      les entités Vanilla tickent après les blocs/fluides ;
    ///   7. blocs de commande et fonctions de data packs : les commandes sont
    ///      collectées dans `pending_commands` pour l'application.
    ///
    /// L'horloge unifiée avance d'**un pas par appel** (ne pas appeler
    /// `tick_fluids()` en plus). Renvoie l'**union dédupliquée** des chunks
    /// dont un bloc a changé (à re-mailler par l'appelant) et renseigne
    /// [`World::phase_log`] / [`World::last_served_ticks`].
    pub fn tick(&mut self) -> Vec<ChunkKey> {
        // Les éditions du tick notifient la redstone (`Level.setBlock(..., 3)`) ;
        // la génération et le hors-tick ne sont pas concernés.
        self.tick_redstone_notify = true;
        let out = self.tick_inner();
        self.tick_redstone_notify = false;
        out
    }

    fn tick_inner(&mut self) -> Vec<ChunkKey> {
        self.phase_log.clear();
        self.last_served_ticks.clear();
        let mut dirty = DirtyChunks::new();

        // Un pas d'horloge par tick de monde : blocs et fluides la partagent.
        self.ticks.advance();

        // `ServerChunkCache.tickChunks` : `incrementInhabitedTime(j)` pour les
        // chunks à moins de 128 blocs du joueur (`anyPlayerCloseEnoughForSpawning`).
        self.increment_inhabited_times();

        // Phase 1 : ticks planifiés de blocs. Les notifications de voisinage
        // de cette phase sont **groupées** et traitées par la phase 2.
        self.phase_log.push(TickPhase::Scheduled);
        self.defer_neighbor_updates = true;
        dirty.extend(self.serve_due_block_ticks());

        // Phase 2 : neighbor updates (éditions groupées, dédupliquées).
        self.phase_log.push(TickPhase::NeighborUpdates);
        dirty.extend(self.flush_neighbor_updates());

        // Phase 3 : random ticks, puis précipitation (un échantillon par
        // section de 16³ : chaudrons à ciel ouvert).
        self.phase_log.push(TickPhase::RandomTicks);
        dirty.extend(self.tick_random());
        dirty.extend(self.tick_precipitation());
        dirty.extend(self.tick_ice_and_snow());

        // Les phases fluides/redstone/TNT notifient immédiatement (comportement
        // historique : une eau qui s'écoule planifie son successeur sans
        // décalage) ; plus de groupement au-delà de la phase 3.
        self.defer_neighbor_updates = false;

        // Phase 4 : fluides (ticks de fluides échus de la file unifiée).
        self.phase_log.push(TickPhase::Fluids);
        dirty.extend(self.drain_due_fluid_ticks());

        // Phase 5 : redstone (file `RedstoneTicks` du monde).
        self.phase_log.push(TickPhase::Redstone);
        dirty.extend(self.tick_redstone());

        // Phase 5b : capteurs sculk (`VibrationSystem.Ticker` + ticks de phase).
        self.phase_log.push(TickPhase::SculkSensors);
        dirty.extend(
            crate::world::block_entity::sculk_sensor::tick_world(self),
        );
        // Phase 5c : hurleurs sculk (`SculkShriekerBlockEntity` + tracker).
        dirty.extend(
            crate::world::block_entity::sculk_shrieker::tick_world(self),
        );
        // Phase 5c' : catalyseurs sculk (`SculkCatalystBlockEntity.serverTick`
        // → `SculkSpreader.updateCursors`).
        dirty.extend(
            crate::world::block_entity::sculk_catalyst::tick_world(self),
        );

        // Phase 6 : TNT amorcé (entités — `PrimedTnt.tick`, explosions
        // comprises : blocs détruits + drops en attente pour l'app).
        self.phase_log.push(TickPhase::Tnt);
        dirty.extend(crate::world::block_entity::tnt::tick_all(self));

        // Phase 7 : Blocs de commande (impulse, chain, repeating).
        // Les repeating s'activent à chaque tick ; les chain/impulse via la
        // file d'exécution remplie par le système redstone.
        self.phase_log.push(TickPhase::CommandBlocks);
        dirty.extend(self.tick_command_blocks());

        dirty.into_vec()
    }

    /// Tick des blocs de commande (appelé à 20 Hz).
    ///
    /// - les blocs `repeating` « Always Active » s'exécutent chaque tick ;
    /// - la file d'exécution (impulse armés par la redstone) est vidée ;
    /// - les fonctions de data pack demandées sont dépliées en commandes.
    ///
    /// Les commandes ne sont **pas** exécutées ici (le monde est verrouillé
    /// par l'application) : elles sont poussées dans [`World::pending_commands`]
    /// et l'application les exécute après le tick, puis renvoie le résultat via
    /// [`World::report_command_result`] (chaînes conditionnelles).
    fn tick_command_blocks(&mut self) -> Vec<ChunkKey> {
        let mut dirty: Vec<ChunkKey> = Vec::new();

        // Cohérence registre ↔ blocs du monde : un bloc placé/remplacé par
        // `/setblock`, un monde généré ou une explosion met à jour
        // `facing`/`conditional`, remplace l'état si la variante change, ou
        // retire l'entrée si le bloc n'est plus un bloc de commande. Les
        // chunks déchargés sont laissés intacts (non tickés).
        //
        // Ce balayage n'a lieu que si une édition d'état de bloc de commande a
        // eu lieu (`set_state_world_no_update` lève `command_blocks_dirty`) :
        // dans un monde sans modification, le tick ne relit plus l'état de
        // chaque bloc de commande enregistré (O(N) verrous de chunk par tick).
        if self.command_blocks_dirty {
            self.command_blocks_dirty = false;
            let positions: Vec<Pos> = self.command_blocks.blocks.keys().copied().collect();
            for pos in positions {
                let key = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                if !self.chunks.contains_key(&key) {
                    continue;
                }
                let state = self.get_state_world(pos.0, pos.1, pos.2);
                match crate::world::command_block::data_for_state(state) {
                    Some(live) => {
                        let same_mode = self
                            .command_blocks
                            .get(&pos)
                            .is_some_and(|data| data.mode == live.mode);
                        if same_mode {
                            if let Some(data) = self.command_blocks.get_mut(&pos) {
                                data.facing = live.facing;
                                data.conditional = live.conditional;
                            }
                        } else {
                            // Nouvelle variante : `newBlockEntity` recrée l'état.
                            self.command_blocks.register(pos, live);
                        }
                    }
                    None => self.command_blocks.unregister(&pos),
                }
            }
        }

        for pos in self.command_blocks.due_executions() {
            dirty.push(crate::world::tick::chunk_key_of(pos));
            if let Some(command) = self.command_blocks.command_at(pos) {
                // `BaseCommandBlock.performCommand` : `successCount` repart à
                // 0 avant chaque exécution.
                self.command_blocks.begin_command(pos);
                self.push_pending_command(CommandSource::CommandBlock(pos), command, 0, 0);
            }
        }

        // Fonctions `/function` : dépliées ici, exécutées après le tick.
        let commands = self
            .data_packs
            .take_tick_commands_ctx(self.max_command_chain_length);
        for deployed in commands {
            if !deployed.command.trim().is_empty() {
                self.push_pending_command(
                    CommandSource::Function,
                    deployed.command,
                    deployed.call,
                    deployed.depth,
                );
            }
        }

        dirty.sort();
        dirty.dedup();
        dirty
    }

    /// Ajoute une commande à exécuter après le tick, sous plafond.
    fn push_pending_command(
        &mut self,
        source: crate::world::command_block::CommandSource,
        command: String,
        function_call: u64,
        function_depth: u32,
    ) {
        if self.pending_commands.len() < self.max_command_chain_length {
            self.pending_commands
                .push(crate::world::command_block::PendingCommand {
                    source,
                    command,
                    function_call,
                    function_depth,
                });
        }
    }

    /// Retire jusqu'à `max` commandes en attente. À appeler **hors** du verrou
    /// du monde : l'exécution (`/give`, `/setblock`…) peut le reprendre.
    pub fn drain_pending_commands(
        &mut self,
        max: usize,
    ) -> Vec<crate::world::command_block::PendingCommand> {
        let take = self.pending_commands.len().min(max);
        self.pending_commands.drain(..take).collect()
    }

    /// `/return` (`ServerFunctionManager.ExecutionContext.abortCurrentDepth`) :
    /// retire les commandes en attente et les lignes encore en file de
    /// l'appel `call` à une profondeur `>= depth`.
    pub fn abort_function(&mut self, call: u64, depth: u32) {
        self.pending_commands.retain(|pending| {
            !(pending.source == CommandSource::Function
                && pending.function_call == call
                && pending.function_depth >= depth)
        });
        self.data_packs.abort_function(call, depth);
    }

    /// Résultat d'un bloc de commande : compteurs (`successCount`) puis
    /// propagation au bloc `chain` suivant s'il est dans la direction du bloc
    /// et que sa condition est remplie.
    pub fn report_command_result(&mut self, pos: Pos, success: bool) {
        self.command_blocks.record_result(pos, success);
        if let Some(next) = self.command_blocks.next_chain_block(pos, success) {
            if let Some(command) = self.command_blocks.command_at(next) {
                self.push_pending_command(CommandSource::CommandBlock(next), command, 0, 0);
            }
        }
    }

    /// `MinecartCommandBlock.activateMinecart` : met en file la commande d'un
    /// wagonnet de bloc de commande (`id` = `Minecart::command_block_id`),
    /// exécutée hors verrou comme les commandes de blocs.
    pub fn queue_minecart_command(&mut self, id: u64, command: String) {
        self.push_pending_command(
            CommandSource::MinecartCommandBlock(id),
            command,
            0,
            0,
        );
    }

    /// Planifie un tick de **bloc** (Vanilla `LevelTicks<Block>`) à `pos` dans
    /// `delay` ticks, avec `priority` (dédupliqué par `(position, bloc)`).
    ///
    /// Le tick servi est dispatché par [`crate::world::block::scheduled_tick`]
    /// (aujourd'hui le feu, qui se ré-arme lui-même) puis notifie le voisinage
    /// de sa position (Vanilla `neighborChanged`).
    pub fn schedule_block_tick(
        &mut self,
        pos: Pos,
        block: u16,
        delay: u32,
        priority: TickPriority,
    ) -> bool {
        self.ticks
            .schedule(pos, TickKind::Block(block), delay, priority)
    }

    /// Phase « ticks planifiés » : sert les ticks de blocs échus (les fluides
    /// sont servis par la phase fluides, même file) et renvoie les chunks dont
    /// un état a changé (comportements planifiés, ex. le feu).
    ///
    /// Chaque tick servi est tracé dans [`World::last_served_ticks`] ; les
    /// ticks orphelins (chunk déchargé, bloc remplacé depuis) sont ignorés.
    fn serve_due_block_ticks(&mut self) -> Vec<ChunkKey> {
        let mut dirty = DirtyChunks::new();
        // Réutilise `last_served_ticks` comme tampon de service (vidé par
        // `tick_inner`) : plus d'allocation du Vec `served` à chaque tick.
        let mut served = std::mem::take(&mut self.last_served_ticks);
        served.clear();
        self.ticks
            .take_due_where_into(MAX_SCHEDULED_TICKS_PER_TICK, |kind| {
                !matches!(kind, TickKind::Fluid(_))
            }, &mut served);
        for i in 0..served.len() {
            let tick = served[i];
            if !self.chunks.contains_key(&chunk_key_of(tick.pos)) {
                continue;
            }
            let TickKind::Block(block) = tick.kind else {
                continue;
            };
            let state = self.get_state_world(tick.pos.0, tick.pos.1, tick.pos.2);
            if block_of_state(state) != block {
                continue; // le bloc a changé depuis la planification
            }
            // Comportement planifié du bloc (Vanilla `Block.tick`), puis
            // notification de son voisinage (Vanilla `neighborChanged`).
            dirty.extend(
                crate::world::block::scheduled_tick(self, tick.pos, block),
            );
            self.queue_neighbor_update(tick.pos);
        }
        self.last_served_ticks = served;
        dirty.into_vec()
    }

    /// Sert les ticks planifiés du **bureau de lecture** lorsque son écran
    /// gèle la boucle de ticks du monde (`GameState::Furnace` : le monde ne
    /// tick plus tant qu'un conteneur est ouvert). Avance l'horloge d'un pas
    /// et n'exécute que les ticks de bloc `lectern` échus (retour de
    /// `powered=false` après 2 ticks) ; les autres ticks échus restent en file
    /// pour le prochain `World::tick`, comme les autres systèmes gelés par un
    /// écran ouvert. Renvoie les chunks modifiés (à re-mailler).
    pub fn tick_lectern_screen(&mut self) -> Vec<ChunkKey> {
        let block_id = crate::world::block::lectern::lectern_block();
        if block_id == 0 {
            return Vec::new();
        }
        let mut dirty = DirtyChunks::new();
        self.ticks.advance();
        let served = self
            .ticks
            .take_due_where(MAX_SCHEDULED_TICKS_PER_TICK, |kind| {
                matches!(kind, TickKind::Block(id) if *id == block_id)
            });
        for tick in served {
            self.last_served_ticks.push(tick);
            if !self.chunks.contains_key(&chunk_key_of(tick.pos)) {
                continue;
            }
            let TickKind::Block(block) = tick.kind else {
                continue;
            };
            let state = self.get_state_world(tick.pos.0, tick.pos.1, tick.pos.2);
            if block_of_state(state) != block {
                continue;
            }
            dirty.extend(
                crate::world::block::lectern::scheduled_tick(self, tick.pos),
            );
            self.queue_neighbor_update(tick.pos);
        }
        dirty.extend(self.flush_neighbor_updates());
        dirty.into_vec()
    }

    /// Enfile la notification de voisinage d'une **édition** à `pos` (Vanilla
    /// `Level.updateNeighborsAt`).
    ///
    /// Hors tick de monde, la file est drainée **immédiatement** (comportement
    /// historique de [`World::set_state_world`] : conversions lave/eau et
    /// planification des fluides voisins synchrones) ; pendant [`World::tick`],
    /// elle est drainée par la phase neighbor updates (éditions groupées et
    /// dédupliquées). Les positions hors chunk chargé sont ignorées.
    pub fn queue_neighbor_update(&mut self, pos: Pos) -> bool {
        if !self.chunks.contains_key(&chunk_key_of(pos)) {
            return false;
        }
        let inserted = self.neighbor_updates.push(pos);
        if inserted && !self.defer_neighbor_updates {
            let _ = self.flush_neighbor_updates();
        }
        inserted
    }

    /// Draine la file des neighbor updates (bornée, FIFO) : chaque position
    /// éditée passe par le cascade existant [`World::on_neighbor_changed`]
    /// (conversions lave/eau + planification des fluides voisins).
    ///
    /// Renvoie les chunks dont un état a changé pendant le drain (l'édition
    /// elle-même a déjà marqué son chunk sale). Au-delà de
    /// [`MAX_NEIGHBOR_UPDATES_PER_FLUSH`] positions, le reste de la file est
    /// traité au drain suivant (pas de boucle infinie possible : chaque drain
    /// en consomme au moins une).
    pub fn flush_neighbor_updates(&mut self) -> Vec<ChunkKey> {
        let mut dirty = DirtyChunks::new();
        let mut processed = 0usize;
        while processed < MAX_NEIGHBOR_UPDATES_PER_FLUSH {
            let Some(pos) = self.neighbor_updates.pop() else {
                break;
            };
            processed += 1;
            self.neighbor_updates.processed += 1;
            dirty.extend(self.on_neighbor_changed(pos));
        }
        dirty.into_vec()
    }

    /// `ChunkAccess.getInhabitedTime()` du chunk contenant `(x, z)` (`0` si
    /// chunk non chargé).
    pub fn inhabited_time_at(&self, x: i32, z: i32) -> i64 {
        let key = (
            x.div_euclid(CHUNK_SIZE_X as i32),
            z.div_euclid(CHUNK_SIZE_Z as i32),
        );
        self.chunks
            .get(&key)
            .and_then(|arc| arc.lock().ok().map(|c| c.inhabited_time()))
            .unwrap_or(0)
    }

    /// Fixe l'`InhabitedTime` du chunk contenant `(x, z)` (tests/outils).
    pub fn set_inhabited_time_at(&mut self, x: i32, z: i32, ticks: i64) -> bool {
        let key = (
            x.div_euclid(CHUNK_SIZE_X as i32),
            z.div_euclid(CHUNK_SIZE_Z as i32),
        );
        let Some(arc) = self.chunks.get(&key) else {
            return false;
        };
        let Ok(mut chunk) = arc.lock() else {
            return false;
        };
        chunk.set_inhabited_time(ticks);
        true
    }

    /// `ServerChunkCache.tickChunks` : incrémente l'`InhabitedTime` de 1 de
    /// chaque chunk chargé dont le centre est à moins de 128 blocs du joueur
    /// (`ChunkMap.playerIsCloseEnoughForSpawning`, spectateurs exclus). Le
    /// joueur local unique vient de `World::local_player`.
    fn increment_inhabited_times(&mut self) {
        let Some(player) = self.local_player.position else {
            return;
        };
        if self.local_player.spectator {
            return;
        }
        let center_cx = (player[0] / CHUNK_SIZE_X as f64).floor() as i32;
        let center_cz = (player[2] / CHUNK_SIZE_Z as f64).floor() as i32;
        const SPAWN_RADIUS_CHUNKS: i32 = 9;
        for cx in (center_cx - SPAWN_RADIUS_CHUNKS)..=(center_cx + SPAWN_RADIUS_CHUNKS) {
            for cz in (center_cz - SPAWN_RADIUS_CHUNKS)..=(center_cz + SPAWN_RADIUS_CHUNKS) {
                let dx = (cx * CHUNK_SIZE_X as i32 + 8) as f64 - player[0];
                let dz = (cz * CHUNK_SIZE_Z as i32 + 8) as f64 - player[2];
                if dx * dx + dz * dz >= 16384.0 {
                    continue;
                }
                let Some(arc) = self.chunks.get(&(cx, cz)) else {
                    continue;
                };
                if let Ok(mut chunk) = arc.lock() {
                    chunk.increment_inhabited_time(1);
                }
            }
        }
    }

    /// Phase « random ticks » (Vanilla `ServerLevel.tickChunk`) : renvoie les
    /// chunks dont un bloc a changé. Utilise le PRNG du monde.
    pub fn tick_random(&mut self) -> Vec<ChunkKey> {
        let mut rng = self.random_tick_rng;
        let dirty = self.random_tick_pass(&mut rng, false);
        self.random_tick_rng = rng;
        dirty
    }

    /// Phase de **précipitation** (`ServerLevel.tickChunk`, après les random
    /// ticks) : chaque chunk contenant un chaudron est parcouru et chaque
    /// chaudron exposé à la pluie reçoit son tirage de remplissage (5 %).
    /// Retourne les chunks modifiés.
    pub fn tick_precipitation(&mut self) -> Vec<ChunkKey> {
        let mut rng = self.random_tick_rng;
        let dirty = crate::world::block::precipitation_tick(self, &mut rng);
        self.random_tick_rng = rng;
        dirty
    }

    /// `ServerLevel.tickChunk` — `iceandsnow` (un échantillon 1/16 par chunk) :
    /// congélation de l'eau et accumulation de neige.
    pub fn tick_ice_and_snow(&mut self) -> Vec<ChunkKey> {
        let mut rng = self.random_tick_rng;
        let dirty = crate::world::block::environment::ice_and_snow_tick(self, &mut rng);
        self.random_tick_rng = rng;
        dirty
    }

    /// Un passage de random ticks : `random_tick_speed` positions tirées par
    /// **section de 16³** et par tick, sur les chunks chargés dans le rayon de
    /// simulation ([`World::simulation_center`] ; tous les chunks chargés si
    /// aucun joueur n'est connu).
    ///
    /// `crop_only` restreint le passage aux cultures, sur **tous** les chunks
    /// chargés : c'est le wrapper de compatibilité [`World::tick_crops`]
    /// (ancien tick planifié 1/100 remplacé par les random ticks).
    ///
    /// Dispatch ([`crate::world::block::random_tick_dispatch`]) :
    ///   - comportements **locaux** (`InPlace`) écrits directement sous le
    ///     verrou du chunk échantillonné (cultures) ;
    ///   - comportements **monde** (`World`) différés après libération du
    ///     verrou : feu, feuilles, glace/neige, farmland, herbe, pousses
    ///     ([`crate::world::block::random_tick_world`]) — ils accèdent aux
    ///     chunks voisins, à la colonne de ciel ou au worldgen, ce qui
    ///     interdirait de tenir le verrou du chunk courant.
    ///
    /// Le **pré-filtre par palette** (équivalent `LevelChunkSection.maybeHas`)
    /// évite de tirer des positions dans un chunk sans bloc réagissant aux
    /// random ticks, et le cache paresseux par section
    /// (`Chunk::section_has_candidates`) reproduit `isRandomlyTicking` de
    /// Vanilla : seules les sections 16³ contenant un bloc candidat tirent
    /// `randomTickSpeed` positions (les sections vides ou minérales ne
    /// consomment ni tirages RNG ni lectures) ; [`World::random_tick_samples`]
    /// compte les positions réellement tirées (diagnostic et tests de taux).
    pub(crate) fn random_tick_pass(&mut self, rng: &mut u32, crop_only: bool) -> Vec<ChunkKey> {
        let mut dirty = DirtyChunks::new();
        if !is_installed() || self.random_tick_speed == 0 {
            return dirty.into_vec();
        }
        let candidates: &[u16] = if crop_only {
            crate::world::block::crops::crop_blocks()
        } else {
            crate::world::block::random_tick_candidate_blocks()
        };
        // Ordre trié : le tirage est indépendant de l'ordre des chunks, mais
        // les chunks renvoyés/compteurs doivent être déterministes.
        //
        // Avec un centre de simulation connu (jeu normal), on parcourt
        // directement le carré `(2·simulation_distance+1)²` dans l'ordre
        // `(cx, cz)` — identique au tri de `ChunkKey` — au lieu de collecter,
        // trier et parcourir **tous** les chunks chargés (distance de rendu
        // souvent bien supérieure) à chaque tick. Les clés absentes sont
        // simplement ignorées par le `get` ci-dessous ; le comportement et
        // l'ordre des tirages RNG sont inchangés.
        let mut keys = std::mem::take(&mut self.tick_scratch.keys);
        if crop_only {
            keys.clear();
            keys.extend(self.chunks.keys().copied());
            keys.sort_unstable();
        } else {
            collect_tick_chunk_keys(self, &mut keys);
        }
        // Scratch réutilisés d'un chunk à l'autre et d'un tick à l'autre
        // (aucune allocation par chunk ni par tick pour ces deux files).
        let mut world_ticks = std::mem::take(&mut self.tick_scratch.world_ticks);
        let mut in_place_changes = std::mem::take(&mut self.tick_scratch.in_place);
        for &key in &keys {
            if !crop_only && !self.chunk_in_simulation_range(key) {
                continue;
            }
            if !self.chunks.contains_key(&key) {
                continue;
            }
            let mut changed = false;
            let mut samples = 0u64;
            world_ticks.clear();
            // Écritures `InPlace` : elles écrivent **directement** dans le chunk
            // (verrou tenu) sans passer par `set_state_world`, donc sans marquer
            // la section exacte ; l'appelant remaillait alors toute la colonne
            // (~24 sections) pour un seul bloc. Positions marquées après
            // libération du verrou.
            in_place_changes.clear();
            {
            let Some(arc) = self.chunks.get(&key) else {
                continue;
            };
            let Ok(mut chunk) = arc.lock() else {
                continue;
            };
                let candidate_slot = usize::from(crop_only);
                // Vanilla `LevelChunkSection.maybeHas` : un chunk sans bloc
                // réagissant aux random ticks est ignoré en O(1) grâce au
                // cache de palette (`has_random_tick_candidates`), au lieu de
                // reparcourir la palette à chaque tick.
                if !chunk.has_random_tick_candidates(candidate_slot, candidates) {
                    continue;
                }
                for section in 0..SECTIONS_PER_CHUNK {
                    // `LevelChunkSection.isRandomlyTicking()` : une section
                    // sans bloc candidat ne tire aucune position (ni RNG).
                    if !chunk.section_has_candidates(section, candidate_slot, candidates) {
                        continue;
                    }
                    for _ in 0..self.random_tick_speed {
                        let x = rand_int(rng, CHUNK_SIZE_X as u32) as usize;
                        let y = section * SECTION_HEIGHT
                            + rand_int(rng, SECTION_HEIGHT as u32) as usize;
                        let z = rand_int(rng, CHUNK_SIZE_Z as u32) as usize;
                        samples += 1;
                        let state = chunk.get_state(x, y, z);
                        if crop_only {
                            if crate::world::block::crops::is_stem_block(
                                crate::world::block::block_of_state(state),
                            ) {
                                // `StemBlock.randomTick` a besoin du monde
                                // (fruit voisin) : traité verrou relâché.
                                world_ticks.push((x, y, z));
                                continue;
                            }
                            if let Some(next) =
                                crate::world::block::crops::random_tick_crop_in_chunk(
                                    state, x, y, z, &chunk, rng,
                                )
                            {
                                chunk.set_state(x, y, z, next);
                                changed = true;
                                in_place_changes.push((x, y, z));
                            }
                            continue;
                        }
                        match crate::world::block::random_tick_dispatch(state) {
                            crate::world::block::RandomTickKind::Crop => {
                                if let Some(next) =
                                    crate::world::block::crops::random_tick_crop_in_chunk(
                                        state, x, y, z, &chunk, rng,
                                    )
                                {
                                    chunk.set_state(x, y, z, next);
                                    changed = true;
                                    in_place_changes.push((x, y, z));
                                }
                            }
                            crate::world::block::RandomTickKind::InPlace(next) => {
                                chunk.set_state(x, y, z, next);
                                changed = true;
                                in_place_changes.push((x, y, z));
                            }
                            crate::world::block::RandomTickKind::World => {
                                world_ticks.push((x, y, z));
                            }
                            crate::world::block::RandomTickKind::None => {}
                        }
                    }
                }
            }
            self.random_tick_samples += samples;
            for &(lx, ly, lz) in &in_place_changes {
                // Cultures/feuilles/plantes : modèles non fusionnés en runs
                // verticaux → une seule section à re-mailler (pas 4).
                self.mark_block_section_shallow(
                    key.0 * CHUNK_SIZE_X as i32 + lx as i32,
                    ly as i32,
                    key.1 * CHUNK_SIZE_Z as i32 + lz as i32,
                );
            }
            // Comportements monde : le verrou du chunk est relâché (accès
            // voisins / colonne de ciel / worldgen).
            for &(lx, ly, lz) in &world_ticks {
                let pos = (
                    key.0 * CHUNK_SIZE_X as i32 + lx as i32,
                    ly as i32,
                    key.1 * CHUNK_SIZE_Z as i32 + lz as i32,
                );
                dirty.extend(crate::world::block::random_tick_world(self, pos, rng));
            }
            if changed {
                // Le chunk devient sale pour l'AsyncMesher ; la clé est aussi
                // renvoyée à l'appelant (`World::tick`) qui demandera le
                // re-maillage.
                self.touch_chunk_dirty(key);
                dirty.insert(key);
            }
        }
        self.tick_scratch.keys = keys;
        self.tick_scratch.world_ticks = world_ticks;
        self.tick_scratch.in_place = in_place_changes;
        dirty.into_vec()
    }

    /// Vrai si `key` reçoit des random ticks : dans le rayon
    /// [`World::simulation_distance`] (carré, en chunks) autour du chunk du
    /// joueur ([`World::simulation_center`], renseigné par
    /// [`World::update_around_player`]). Sans joueur connu, tous les chunks
    /// chargés sont simulés (tests, mondes sans joueur).
    fn chunk_in_simulation_range(&self, key: ChunkKey) -> bool {
        match self.local_player.simulation_center {
            None => true,
            Some(center) => {
                (key.0 - center.0).abs() <= self.simulation_distance
                    && (key.1 - center.1).abs() <= self.simulation_distance
            }
        }
    }

    /// Règle de jeu `randomTickSpeed` : nombre de random ticks par section de
    /// 16³ et par tick.
    ///
    /// La boucle de jeu peut le brancher sur la règle de jeu (hors périmètre de
    /// ce module, tenu par `gamerules.rs`) :
    /// `world.set_random_tick_speed(game_rules.get("randomTickSpeed") as u32)`.
    pub fn set_random_tick_speed(&mut self, speed: u32) {
        self.random_tick_speed = speed;
    }

    /// Rayon (en chunks, carré) des random ticks autour du joueur (Vanilla
    /// `simulationDistance`).
    pub fn set_simulation_distance(&mut self, distance: i32) {
        self.simulation_distance = distance.max(0);
    }

    /// Phase « redstone » : un tick de la file [`crate::redstone::RedstoneTicks`]
    /// du monde, via le module existant (`redstone::tick`) et son adaptateur.
    /// Renvoie les chunks dont un état a changé (à re-mailler).
    fn tick_redstone(&mut self) -> Vec<ChunkKey> {
        // La file est prise par valeur puis restituée : l'adaptateur emprunte
        // le monde entier.
        let mut ticks = std::mem::take(&mut self.redstone_ticks);
        let dirty;
        {
            let mut adapter = crate::redstone::integration::WorldRedstone::new(self);
            // `Entity.checkInsideBlocks` : plaques de pression et fils de
            // déclenchement d'abord (avant les ticks planifiés de blocs).
            crate::redstone::process_entity_triggers(&mut adapter, &mut ticks);
            crate::redstone::tick(&mut adapter, &mut ticks);
            dirty = std::mem::take(&mut adapter.dirty);
        }
        self.redstone_ticks = ticks;
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{property, state_with};
    use crate::world::chunk::{BLOCK_OAK_LEAVES, BLOCK_OBSIDIAN, BLOCK_STONE, BLOCK_WHEAT};
    use crate::world::fluid::fluid_source_state;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Sol de pierre à y=299 sur tout le chunk `(cx, 0)` : les fluides posés à
    /// y=300 s'étalent horizontalement.
    fn flat_chunk(world: &mut World, cx: i32) {
        world.get_or_create_chunk(cx, 0);
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_block_world(cx * CHUNK_SIZE_X as i32 + x, 299, z, BLOCK_STONE);
            }
        }
    }

    /// Somme des `age` et âge maximal observé dans le chunk.
    fn age_stats(world: &World, key: ChunkKey) -> (u64, u64) {
        let arc = world.chunks[&key].clone();
        let chunk = arc.lock().unwrap();
        let (mut total, mut max_seen) = (0u64, 0u64);
        for y in 0..CHUNK_SIZE_Y {
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    if let Some(age) = property(chunk.get_state(x, y, z), "age")
                        .and_then(|v| v.parse::<u64>().ok())
                    {
                        total += age;
                        max_seen = max_seen.max(age);
                    }
                }
            }
        }
        (total, max_seen)
    }

    /// Nombre de cultures à l'âge `age` dans le chunk.
    fn count_age(world: &World, key: ChunkKey, age: &str) -> u64 {
        let arc = world.chunks[&key].clone();
        let chunk = arc.lock().unwrap();
        let mut count = 0u64;
        for y in 0..CHUNK_SIZE_Y {
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    if property(chunk.get_state(x, y, z), "age") == Some(age) {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Remplit une section de 16³ du chunk `key` avec `state`.
    fn fill_section(world: &World, key: ChunkKey, state: u16, section: usize) {
        let arc = world.chunks[&key].clone();
        let mut chunk = arc.lock().unwrap();
        for y in section * SECTION_HEIGHT..(section + 1) * SECTION_HEIGHT {
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    chunk.set_state(x, y, z, state);
                }
            }
        }
    }

    /// Ordre de service : échéance, puis priorité (`HIGH` avant `NORMAL`), puis
    /// ordre d'insertion ; déduplication par `(position, kind)`.
    #[test]
    fn scheduler_ordre_priorite_et_dedup() {
        let mut s = TickScheduler::new();
        // Même échéance, priorités et ordres d'insertion différents.
        assert!(s.schedule((1, 0, 0), TickKind::Block(1), 1, TickPriority::Normal));
        assert!(s.schedule((2, 0, 0), TickKind::Block(1), 1, TickPriority::High));
        // Dédup par (position, kind) — même position, kind différent : accepté.
        assert!(!s.schedule((1, 0, 0), TickKind::Block(1), 5, TickPriority::High));
        assert!(s.schedule(
            (1, 0, 0),
            TickKind::Fluid(FluidKind::Water),
            1,
            TickPriority::Normal
        ));
        assert_eq!(s.len(), 3);

        // Échéance non atteinte : rien n'est servi.
        assert!(s.take_due_where(8, |_| true).is_empty());
        s.advance();
        let served = s.take_due_where(8, |_| true);
        assert_eq!(
            served.iter().map(|t| t.pos).collect::<Vec<_>>(),
            vec![(2, 0, 0), (1, 0, 0), (1, 0, 0)],
            "HIGH d'abord, puis NORMAL dans l'ordre d'insertion"
        );
        assert_eq!(served[1].kind, TickKind::Block(1));
        assert_eq!(served[2].kind, TickKind::Fluid(FluidKind::Water));
        assert!(s.is_empty(), "les 3 ticks sont sortis de la file");

        // Une fois servi, le même (position, kind) peut être replanifié.
        assert!(s.schedule((1, 0, 0), TickKind::Block(1), 0, TickPriority::Normal));
        // La borne `limit` laisse le reste en file pour l'appel suivant.
        assert!(s.schedule((3, 0, 0), TickKind::Block(1), 0, TickPriority::Normal));
        let un = s.take_due_where(1, |_| true);
        assert_eq!(un.len(), 1);
        assert_eq!(s.len(), 1, "le tick au-delà de la borne reste en file");
    }

    /// Le filtre de `take_due_where` laisse passer les ticks d'une autre nature
    /// (phase blocs / phase fluides partagent la file).
    #[test]
    fn scheduler_filtre_par_nature() {
        let mut s = TickScheduler::new();
        s.schedule((1, 1, 1), TickKind::Block(7), 0, TickPriority::Normal);
        s.schedule(
            (2, 2, 2),
            TickKind::Fluid(FluidKind::Lava),
            0,
            TickPriority::Normal,
        );
        s.advance();
        let blocs = s.take_due_where(8, |k| !matches!(k, TickKind::Fluid(_)));
        assert_eq!(blocs.len(), 1);
        assert_eq!(blocs[0].kind, TickKind::Block(7));
        let fluide = s
            .pop_due_where(|k| matches!(k, TickKind::Fluid(_)))
            .unwrap();
        assert_eq!(fluide.kind, TickKind::Fluid(FluidKind::Lava));
        assert!(s.is_empty());
    }

    /// `World::tick` exécute les phases dans l'ordre Vanilla, sert les ticks de
    /// blocs échus par priorité et groupe les neighbor updates en phase 2.
    #[test]
    fn world_tick_ordre_des_phases_et_priorite() {
        data();
        let mut world = World::with_seed(11);
        world.get_or_create_chunk(0, 0);
        world.set_block_world(1, 300, 1, BLOCK_STONE);
        world.set_block_world(2, 300, 2, BLOCK_STONE);
        world.set_random_tick_speed(0);
        let processed_before = world.neighbor_updates.processed;

        // Même échéance : NORMAL planifié avant HIGH (l'ordre de service ne
        // doit rien au hasard de l'insertion).
        assert!(world.schedule_block_tick((1, 300, 1), BLOCK_STONE, 1, TickPriority::Normal));
        assert!(world.schedule_block_tick((2, 300, 2), BLOCK_STONE, 1, TickPriority::High));
        assert!(
            !world.schedule_block_tick((1, 300, 1), BLOCK_STONE, 1, TickPriority::High),
            "dédup (position, bloc)"
        );

        let dirty = world.tick();
        assert_eq!(
            world.phase_log,
            vec![
                TickPhase::Scheduled,
                TickPhase::NeighborUpdates,
                TickPhase::RandomTicks,
                TickPhase::Fluids,
                TickPhase::Redstone,
                TickPhase::SculkSensors,
                TickPhase::Tnt,
                TickPhase::CommandBlocks,
            ],
            "ordre Vanilla des phases (planifié avant random)"
        );
        assert_eq!(
            world
                .last_served_ticks
                .iter()
                .map(|t| t.pos)
                .collect::<Vec<_>>(),
            vec![(2, 300, 2), (1, 300, 1)],
            "priorité HIGH avant NORMAL"
        );
        assert_eq!(
            world.neighbor_updates.processed - processed_before,
            2,
            "les notifications de la phase planifiée passent par la file (phase 2)"
        );
        assert!(world.neighbor_updates.is_empty());
        assert!(dirty.is_empty(), "aucun état de bloc n'a changé");
        assert!(world.ticks.is_empty());
    }

    /// Pré-filtre par palette du passage de random ticks : le parcours unique
    /// de la palette (`contains_any_block_sorted`) donne exactement le même
    /// verdict que le balayage candidat par candidat, avec un coût réduit.
    #[test]
    fn pre_filtre_palette_random_ticks_equivalents_et_plus_rapide() {
        data();
        use crate::world::chunk::Chunk;
        use crate::world::block::crops::crop_blocks;
        use crate::world::block::random_tick_candidate_blocks;

        let mut chunk = Chunk::new(0, 0);
        let names = [
            "stone", "dirt", "granite", "diorite", "andesite", "deepslate",
            "cobblestone", "oak_planks", "oak_log", "glass", "sand", "gravel",
            "sandstone", "obsidian", "bedrock", "coal_ore", "iron_ore",
            "gold_ore", "diamond_ore", "emerald_ore", "clay", "bricks",
            "oak_stairs", "oak_slab",
        ];
        for (i, name) in names.iter().enumerate() {
            let id = crate::minecraft_data::id_by_name(name)
                .unwrap_or_else(|| panic!("bloc {name}"));
            chunk.set_block(i % 16, 10 + i / 16, 3, id);
        }
        for candidates in [
            random_tick_candidate_blocks(),
            crop_blocks(),
            &[][..],
        ] {
            let old = candidates.iter().any(|&id| chunk.contains_block(id));
            let new = chunk.contains_any_block_sorted(candidates);
            assert_eq!(old, new, "verdict identique ({} candidats)", candidates.len());
        }
        assert!(!chunk.contains_any_block_sorted(random_tick_candidate_blocks()));

        // Mesure reproductible (micro-bench, même machine) sur le pré-filtre,
        // sur un chunk **sans** bloc candidat (cas majoritaire d'un monde
        // normal : la boucle doit rejeter le chunk au plus vite).
        let candidates = random_tick_candidate_blocks();
        let iters = 10_000usize;
        let t0 = std::time::Instant::now();
        let mut old_hits = 0usize;
        for _ in 0..iters {
            if candidates.iter().any(|&id| chunk.contains_block(id)) {
                old_hits += 1;
            }
        }
        let old = t0.elapsed();
        let t1 = std::time::Instant::now();
        let mut new_hits = 0usize;
        for _ in 0..iters {
            if chunk.contains_any_block_sorted(candidates) {
                new_hits += 1;
            }
        }
        let new = t1.elapsed();
        assert_eq!(old_hits, new_hits);
        eprintln!(
            "pré-filtre palette ({} candidats, {} états) × {iters} : ancien {:?}, nouveau {:?}, gain ×{:.1}",
            candidates.len(),
            names.len(),
            old,
            new,
            old.as_secs_f64() / new.as_secs_f64().max(1e-9)
        );
        assert!(
            new < old,
            "le parcours unique de palette doit être plus rapide ({old:?} → {new:?})"
        );

        // Avec un bloc réagissant (blé, état variante) : les deux disent vrai.
        let wheat_state = state_with(BLOCK_WHEAT, &[("age", "3")]).unwrap();
        chunk.set_state(7, 40, 7, wheat_state);
        assert!(chunk.contains_any_block_sorted(random_tick_candidate_blocks()));
        assert!(crop_blocks().iter().any(|&id| chunk.contains_block(id)));
    }

    /// Cache de palette par chunk (`has_random_tick_candidates`) : un chunk
    /// sans candidat reste faux tant que la palette ne change pas, et redevient
    /// vrai dès qu'une édition ajoute un état candidat à la palette (la
    /// longueur de palette invalide le cache).
    #[test]
    fn cache_palette_random_ticks_invalide_a_l_ajout_d_etat() {
        data();
        use crate::world::block::random_tick_candidate_blocks;
        use crate::world::chunk::Chunk;
        let candidates = random_tick_candidate_blocks();
        let mut chunk = Chunk::new(0, 0);
        assert!(!chunk.has_random_tick_candidates(0, candidates));
        let wheat_state = state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        chunk.set_state(3, 40, 3, wheat_state);
        assert!(chunk.has_random_tick_candidates(0, candidates));
        // Retrait du bloc : la palette garde l'état (ajout seul), le pré-filtre
        // reste vrai comme `contains_any_block_sorted` (le filtre par section
        // élimine la section sans candidat).
        chunk.set_state(3, 40, 3, 0);
        assert!(chunk.has_random_tick_candidates(0, candidates));
        assert_eq!(
            chunk.has_random_tick_candidates(0, candidates),
            chunk.contains_any_block_sorted(candidates)
        );
    }

    /// Taux de random ticks : `speed` positions par section de 16³ et par tick.
    /// La croissance suit `CropBlock.randomTick` (stochastique) ; `speed = 0`
    /// ne tire rien.
    #[test]
    fn random_tick_taux_par_section() {
        data();
        let mut world = World::with_seed(7);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        // Chunk entier en blé age 0 : tout échantillon tombe sur une culture
        // mûrissable (3 échantillons par section au plus : pas de saturation
        // dans le tick).
        let seed_state = state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        for section in 0..SECTIONS_PER_CHUNK {
            fill_section(&world, key, seed_state, section);
        }
        world.set_random_tick_speed(3);
        world.local_player.simulation_center = Some(key);
        world.simulation_distance = 0;

        let sections = SECTIONS_PER_CHUNK as u64;
        let samples_before = world.random_tick_samples;
        let (ages_before, _) = age_stats(&world, key);
        let dirty = world.tick_random();
        assert_eq!(
            world.random_tick_samples - samples_before,
            3 * sections,
            "speed = 3 par section ({sections} sections)"
        );
        // Croissance stochastique (`CropBlock.randomTick`) : au plus un stade
        // par échantillon ; le chunk n'est sale que si une culture a poussé.
        let grown = age_stats(&world, key).0 - ages_before;
        assert!(grown <= 3 * sections, "{grown} stades pour {sections} sections");
        assert!(
            (grown == 0 && dirty.is_empty()) || dirty == vec![key],
            "dirty cohérent avec la croissance"
        );

        // speed = 0 : aucun échantillon, aucune croissance.
        world.set_random_tick_speed(0);
        let samples = world.random_tick_samples;
        let (ages, _) = age_stats(&world, key);
        assert!(world.tick_random().is_empty());
        assert_eq!(
            world.random_tick_samples, samples,
            "speed = 0 → aucun tirage"
        );
        assert_eq!(
            age_stats(&world, key).0,
            ages,
            "speed = 0 → aucune croissance"
        );
    }

    /// Le taux est **par section de 16³** : le chunk reçoit 3 × sections
    /// tirages ; seuls ceux des sections cultivées peuvent faire pousser une
    /// culture (croissance stochastique de `CropBlock.randomTick`).
    #[test]
    fn random_tick_taux_par_section_partiel() {
        data();
        let mut world = World::with_seed(8);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        let seed_state = state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        // Vide le terrain généré : seules les sections 0 et 1 seront candidates.
        for section in 0..SECTIONS_PER_CHUNK {
            fill_section(&world, key, 0, section);
        }
        for section in 0..2 {
            fill_section(&world, key, seed_state, section);
        }
        world.set_random_tick_speed(3);
        world.local_player.simulation_center = Some(key);
        world.simulation_distance = 0;

        let (ages_before, _) = age_stats(&world, key);
        let samples_before = world.random_tick_samples;
        let dirty = world.tick_random();
        let grown = age_stats(&world, key).0 - ages_before;
        assert!(grown <= 3 * 2, "3 stades maximum par section cultivée (N = 2)");
        assert!(
            (grown == 0 && dirty.is_empty()) || dirty == vec![key],
            "dirty cohérent avec la croissance"
        );
        assert_eq!(
            world.random_tick_samples - samples_before,
            3 * 2,
            "3 tirages par section contenant un candidat (N = 2 sections cultivées)"
        );
    }

    /// `LevelChunkSection.isRandomlyTicking()` : seules les sections qui
    /// contiennent un bloc candidat tirent des positions ; l'invalidation par
    /// `set_state` recalcule le cache de la section modifiée, et le créneau
    /// `crop_only` (`tick_crops`) a son propre masque.
    #[test]
    fn random_tick_sections_candidates_et_invalidation() {
        data();
        let mut world = World::with_seed(12);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        let wheat = state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        let stone = crate::world::block::default_state(BLOCK_STONE);
        let leaves = crate::world::block::default_state(BLOCK_OAK_LEAVES);
        // Vide le terrain généré pour ne garder que les sections posées ici.
        for section in 0..SECTIONS_PER_CHUNK {
            fill_section(&world, key, 0, section);
        }
        // Section 5 : blé ; section 2 : pierre (non candidate) ; section 20 :
        // feuilles (candidate aux random ticks, pas aux cultures).
        fill_section(&world, key, wheat, 5);
        fill_section(&world, key, stone, 2);
        fill_section(&world, key, leaves, 20);
        world.set_random_tick_speed(3);
        world.local_player.simulation_center = Some(key);
        world.simulation_distance = 0;

        let s0 = world.random_tick_samples;
        world.tick_random();
        assert_eq!(
            world.random_tick_samples - s0,
            3 * 2,
            "seules les sections 5 (blé) et 20 (feuilles) tirent 3 positions"
        );

        // `tick_crops` : seul le blé de la section 5 compte (les feuilles ne
        // sont pas des cultures) → 3 tirages.
        let mut rng = 99u32;
        let s0 = world.random_tick_samples;
        world.tick_crops_seeded(&mut rng);
        assert_eq!(
            world.random_tick_samples - s0,
            3,
            "crop_only : seule la section 5 (blé) est candidate"
        );

        // Retrait du blé : la section 5 est invalidée et ne tire plus rien ;
        // il reste les feuilles de la section 20 (3 tirages).
        {
            let arc = world.chunks[&key].clone();
            let mut chunk = arc.lock().unwrap();
            for y in 5 * SECTION_HEIGHT..(5 + 1) * SECTION_HEIGHT {
                for z in 0..CHUNK_SIZE_Z {
                    for x in 0..CHUNK_SIZE_X {
                        chunk.set_state(x, y, z, 0);
                    }
                }
            }
        }
        let s0 = world.random_tick_samples;
        world.tick_random();
        assert_eq!(world.random_tick_samples - s0, 3, "section 5 vide : sautée");

        // Ajout d'un candidat dans une section auparavant vide (section 10).
        fill_section(&world, key, wheat, 10);
        let s0 = world.random_tick_samples;
        world.tick_random();
        assert_eq!(
            world.random_tick_samples - s0,
            3 * 2,
            "section 10 nouvellement candidate recomptée"
        );
    }

    /// Random ticks de cultures : stades gagnés un par un, saturation à l'âge
    /// max (aucune croissance ensuite), chunk renvoyé sale.
    #[test]
    fn random_tick_culture_sature_a_l_age_max() {
        data();
        let mut world = World::with_seed(9);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        // Section 0 pleine de blé à l'avant-dernier stade (6) : un random tick
        // la sature (7).
        let almost = state_with(BLOCK_WHEAT, &[("age", "6")]).unwrap();
        fill_section(&world, key, almost, 0);
        world.set_random_tick_speed(3);
        world.local_player.simulation_center = Some(key);
        world.simulation_distance = 0;

        let mut grew = 0usize;
        // ~1 % de chance par random tick (`getGrowthSpeed` en culture dense).
        for _ in 0..500 {
            grew += world.tick_random().len();
        }
        assert!(grew > 0, "des cultures doivent mûrir");
        let (total, max_seen) = age_stats(&world, key);
        assert_eq!(max_seen, 7, "l'âge ne dépasse jamais le maximum");
        assert!(total > 0, "des stades ont été gagnés");
        let ripe = count_age(&world, key, "7");
        let green = count_age(&world, key, "6");
        assert!(ripe >= 1, "{ripe} tiges mûres après 1500 random ticks");
        assert_eq!(
            ripe + green,
            4096,
            "seules les cultures de la section 0 existent"
        );

        // Section entièrement saturée : plus aucune croissance, aucun chunk sale.
        let mature = state_with(BLOCK_WHEAT, &[("age", "7")]).unwrap();
        fill_section(&world, key, mature, 0);
        for _ in 0..50 {
            assert!(
                world.tick_random().is_empty(),
                "âge max atteint : plus de random tick"
            );
        }
        assert_eq!(max(&world, key), 7);
        assert!(world.chunks[&key].lock().unwrap().dirty);
    }

    /// Âge maximal observé (utilitaire du test de saturation).
    fn max(world: &World, key: ChunkKey) -> u64 {
        age_stats(world, key).1
    }

    /// Le rayon de simulation borne les chunks random-tickés : un chunk loin du
    /// joueur n'est pas simulé.
    #[test]
    fn random_ticks_bornees_par_le_rayon_de_simulation() {
        data();
        let mut world = World::with_seed(10);
        let presque = state_with(BLOCK_WHEAT, &[("age", "6")]).unwrap();
        for key in [(0, 0), (4, 0)] {
            world.get_or_create_chunk(key.0, key.1);
            fill_section(&world, key, presque, 0);
        }
        world.set_random_tick_speed(3);
        world.local_player.simulation_center = Some((0, 0));
        world.simulation_distance = 1;

        let mut dirty = Vec::new();
        for _ in 0..500 {
            dirty.extend(world.tick_random());
        }
        assert!(dirty.contains(&(0, 0)), "le chunk du joueur est simulé");
        assert!(
            !dirty.contains(&(4, 0)),
            "un chunk hors rayon de simulation ne reçoit pas de random tick"
        );
        assert_eq!(
            count_age(&world, (4, 0), "7"),
            0,
            "culture du chunk lointain intacte"
        );
        assert!(count_age(&world, (0, 0), "7") > 0);
    }

    /// Dédup de la file de neighbor updates et borne du drain.
    #[test]
    fn neighbor_updates_dedup_et_borne() {
        let mut world = World::with_seed(12);
        // Dédup : trois fois la même position → une seule notification.
        assert!(world.neighbor_updates.push((4, 300, 4)));
        assert!(!world.neighbor_updates.push((4, 300, 4)));
        assert!(!world.neighbor_updates.push((4, 300, 4)));
        assert_eq!(world.neighbor_updates.len(), 1);
        world.flush_neighbor_updates();
        assert_eq!(world.neighbor_updates.processed, 1);
        assert!(world.neighbor_updates.is_empty());

        // Borne : au-delà de MAX_NEIGHBOR_UPDATES_PER_FLUSH, le drain s'arrête
        // et le reste est traité au drain suivant (terminaison garantie).
        for i in 0..(MAX_NEIGHBOR_UPDATES_PER_FLUSH + 3) as i32 {
            world.neighbor_updates.push((i, 300, 0));
        }
        assert_eq!(
            world.neighbor_updates.len(),
            MAX_NEIGHBOR_UPDATES_PER_FLUSH + 3
        );
        world.flush_neighbor_updates();
        assert_eq!(world.neighbor_updates.len(), 3, "drain borné");
        world.flush_neighbor_updates();
        assert!(
            world.neighbor_updates.is_empty(),
            "le drain suivant vide la file"
        );
    }

    /// Une grille de redstone éditée de proche en proche ne boucle pas : la file
    /// se vide, le nombre de notifications reste borné, `World::tick` termine.
    #[test]
    fn neighbor_updates_grille_redstone_sans_boucle() {
        data();
        let mut world = World::with_seed(13);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        let dust = crate::minecraft_data::id_by_name("redstone_wire")
            .expect("bloc redstone_wire dans les données");
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_state_world(x, 300, z, crate::world::block::default_state(dust));
            }
        }
        assert!(world.neighbor_updates.is_empty(), "file drainée hors tick");
        let processed = world.neighbor_updates.processed;
        assert_eq!(processed, (CHUNK_SIZE_X * CHUNK_SIZE_Z) as u64);
        for _ in 0..20 {
            world.tick();
            assert!(
                world.neighbor_updates.len() < MAX_NEIGHBOR_UPDATES_PER_FLUSH,
                "la file ne s'emballe pas"
            );
        }
        assert!(world.neighbor_updates.processed >= processed);
    }

    /// Compatibilité `set_state_world` : hors tick, la notification reste
    /// synchrone (eau + lave adjacentes → obsidienne immédiate).
    #[test]
    fn edition_notifie_immediatement_hors_tick() {
        data();
        let mut world = World::with_seed(21);
        flat_chunk(&mut world, 0);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        world.set_state_world(9, 300, 8, fluid_source_state(FluidKind::Water));
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_OBSIDIAN,
            "conversion synchrone hors tick"
        );
        assert!(world.neighbor_updates.is_empty());
        assert!(world.neighbor_updates.processed >= 2);
    }

    /// `World::tick` renvoie l'union dédupliquée des chunks sales (ici deux
    /// chunks touchés par les fluides).
    #[test]
    fn world_tick_union_des_chunks_sales() {
        data();
        let mut world = World::with_seed(20);
        flat_chunk(&mut world, 0);
        flat_chunk(&mut world, 1);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(24, 300, 8, fluid_source_state(FluidKind::Water));

        let mut union: Vec<ChunkKey> = Vec::new();
        let mut un_tick_complet = false;
        for _ in 0..10 {
            let dirty = world.tick();
            let mut dedup = dirty.clone();
            dedup.sort_unstable();
            dedup.dedup();
            assert_eq!(dedup, dirty, "un tick ne renvoie chaque chunk qu'une fois");
            if dedup == vec![(0, 0), (1, 0)] {
                un_tick_complet = true;
            }
            union.extend(dirty);
        }
        let mut dedup = union.clone();
        dedup.sort_unstable();
        dedup.dedup();
        assert_eq!(
            dedup,
            vec![(0, 0), (1, 0)],
            "les deux chunks touchés sont renvoyés"
        );
        assert!(
            un_tick_complet,
            "au moins un tick renvoie l'union des deux chunks dans le même tick"
        );
    }

    /// Horloge unique : `World::tick` comme `tick_fluids()` (wrapper de
    /// compatibilité) avancent l'horloge d'exactement un pas.
    #[test]
    fn horloge_avance_d_un_pas_par_tick() {
        let mut world = World::with_seed(15);
        world.get_or_create_chunk(0, 0);
        assert_eq!(world.ticks.now(), 0);
        world.tick_fluids();
        assert_eq!(world.ticks.now(), 1, "tick_fluids autonome = un pas");
        world.tick();
        assert_eq!(world.ticks.now(), 2, "World::tick = un pas");
        world.tick();
        assert_eq!(world.ticks.now(), 3);
    }

    /// Nombre de blocs d'un **nom** dans le chunk (diagnostic des random ticks
    /// monde : feuilles, glace, eau…).
    fn count_block_name(world: &World, key: ChunkKey, name: &str) -> u64 {
        let arc = world.chunks[&key].clone();
        let chunk = arc.lock().unwrap();
        let mut count = 0u64;
        for y in 0..CHUNK_SIZE_Y {
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    if crate::minecraft_data::block_name(block_of_state(chunk.get_state(x, y, z)))
                        == name
                    {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Random ticks **monde** : une section de feuilles sans bûche se
    /// décompose (distance recalculée à 7), le chunk est renvoyé sale.
    #[test]
    fn random_tick_monde_feuilles_se_decomposent() {
        data();
        let mut world = World::with_seed(16);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        fill_section(
            &world,
            key,
            crate::world::block::default_state(BLOCK_OAK_LEAVES),
            0,
        );
        let before = count_block_name(&world, key, "oak_leaves");
        assert_eq!(
            before,
            (CHUNK_SIZE_X * CHUNK_SIZE_Z * SECTION_HEIGHT) as u64
        );

        let mut dirty = Vec::new();
        for _ in 0..50 {
            dirty.extend(world.tick_random());
        }
        let after = count_block_name(&world, key, "oak_leaves");
        assert!(
            after < before,
            "des feuilles se décomposent ({before} → {after})"
        );
        assert!(dirty.contains(&key), "le chunk est renvoyé sale");
    }

    /// Random ticks **monde** : la glace près d'une source de lumière de bloc
    /// fond en eau (Vanilla : `blockLight > 11 - getLightBlock`, pas le
    /// soleil).
    #[test]
    fn random_tick_monde_glace_fond() {
        data();
        crate::world::block::environment::set_daytime(true);
        let mut world = World::with_seed(17);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        let ice = crate::minecraft_data::id_by_name("ice").expect("ice");
        // Section haute (au-dessus du terrain généré) : ciel ouvert.
        fill_section(&world, key, crate::world::block::default_state(ice), 19);
        // Torche juste sous la section (supportée par une pierre) : lumière
        // de bloc 13 sur la glace.
        let torch = crate::minecraft_data::id_by_name("torch").expect("torch");
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        world.set_block_world(8, 302, 8, stone);
        world.set_block_world(8, 303, 8, torch);
        world.flush_light();
        world.set_random_tick_speed(64);
        let before = count_block_name(&world, key, "water");

        let mut dirty = Vec::new();
        for _ in 0..50 {
            dirty.extend(world.tick_random());
        }
        assert!(
            count_block_name(&world, key, "water") > before,
            "de la glace a fondu en eau ({before} → {})",
            count_block_name(&world, key, "water")
        );
        assert!(dirty.contains(&key));
    }

    /// Random ticks **monde** : le farmland sec près d'une eau s'hydrate à 7
    /// (comportement dispatché après libération du verrou du chunk).
    #[test]
    fn random_tick_monde_farmland_s_hydrate() {
        data();
        crate::world::block::environment::set_raining(false);
        let mut world = World::with_seed(18);
        let key = (0, 0);
        world.get_or_create_chunk(key.0, key.1);
        let farmland = crate::minecraft_data::id_by_name("farmland").expect("farmland");
        let dry = state_with(farmland, &[("moisture", "0")]).unwrap();
        // Section 0 pleine de farmland sec ; l'eau à (8, 1, 8) hydrate la zone
        // `dx/dz <= 4` à `y = 0` (une fois hydratée, elle ne sèche plus).
        fill_section(&world, key, dry, 0);
        world.set_state_world(
            8,
            1,
            8,
            crate::world::fluid::fluid_source_state(crate::world::fluid::FluidKind::Water),
        );
        world.set_random_tick_speed(64);
        let moisture_seven = |world: &World| -> u64 {
            let arc = world.chunks[&key].clone();
            let chunk = arc.lock().unwrap();
            let mut count = 0u64;
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    if property(chunk.get_state(x, 0, z), "moisture") == Some("7") {
                        count += 1;
                    }
                }
            }
            count
        };
        let mut hydrated = false;
        for _ in 0..50 {
            world.tick_random();
            if moisture_seven(&world) > 0 {
                hydrated = true;
                break;
            }
        }
        assert!(hydrated, "du farmland proche de l'eau passe à moisture 7");
    }

    #[test]
    fn tick_collecte_la_commande_d_un_bloc_repeating() {
        data();
        let mut world = World::with_seed(5);
        world.set_random_tick_speed(0);
        world.command_blocks.register(
            (3, 64, 3),
            crate::world::command_block::CommandBlockData {
                command: "/say hello".to_string(),
                mode: crate::world::command_block::CommandBlockMode::Repeating,
                always_active: true,
                ..Default::default()
            },
        );

        world.tick();
        let pending = world.drain_pending_commands(8);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].command, "say hello", "`/` retiré");
        assert_eq!(
            pending[0].source,
            crate::world::command_block::CommandSource::CommandBlock((3, 64, 3))
        );
        // Le tick suivant ne rejoue pas la commande déjà drainée.
        assert!(world.drain_pending_commands(8).is_empty());
    }

    /// `GameRules.RULE_MAX_COMMAND_CHAIN_LENGTH` borne le nombre de commandes
    /// en attente par tick (0 = aucune commande de bloc ni fonction).
    #[test]
    fn max_command_chain_length_borne_les_commandes_en_attente() {
        data();
        use crate::world::command_block::{CommandBlockData, CommandBlockMode};
        let mut make_world = |limit: usize| {
            let mut world = World::with_seed(9);
            world.set_random_tick_speed(0);
            world.max_command_chain_length = limit;
            for x in 0..4 {
                world.command_blocks.register(
                    (x, 64, 3),
                    CommandBlockData {
                        command: format!("say {x}"),
                        mode: CommandBlockMode::Repeating,
                        always_active: true,
                        ..Default::default()
                    },
                );
            }
            world
        };
        let mut full = make_world(65_536);
        full.tick();
        assert_eq!(full.drain_pending_commands(8).len(), 4);

        let mut two = make_world(2);
        two.tick();
        assert_eq!(two.drain_pending_commands(8).len(), 2);

        let mut none = make_world(0);
        none.tick();
        assert!(none.drain_pending_commands(8).is_empty());
    }

    /// La resynchronisation registre ↔ monde n'a lieu que lorsqu'un état de
    /// bloc de commande est édité (`command_blocks_dirty`), et le drapeau est
    /// consommé par le tick suivant.
    #[test]
    fn tick_command_blocks_ne_resynchronise_que_sur_edition() {
        data();
        use crate::world::block::state_with;
        use crate::world::command_block::{CommandBlockData, DIRECTION_EAST};
        let mut world = World::with_seed(8);
        world.set_random_tick_speed(0);
        world.get_or_create_chunk(0, 0);
        let pos = (2, 64, 2);
        let impulse = crate::minecraft_data::id_by_name("command_block").unwrap();
        world.set_state_world_no_update(
            pos.0,
            pos.1,
            pos.2,
            state_with(impulse, &[("facing", "east")]).unwrap(),
        );
        world.command_blocks.register(
            pos,
            CommandBlockData {
                command: "say x".into(),
                ..Default::default()
            },
        );
        // Édition en attente → le premier tick resynchronise puis consomme.
        world.tick();
        assert!(!world.command_blocks_dirty);
        assert_eq!(
            world.command_blocks.get(&pos).map(|d| d.facing),
            Some(DIRECTION_EAST)
        );

        // Édition d'un bloc ordinaire : aucun balayage de blocs de commande.
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        world.set_state_world_no_update(5, 70, 5, crate::world::block::default_state(stone));
        assert!(!world.command_blocks_dirty);
        world.tick();
        assert!(!world.command_blocks_dirty);

        // Édition de l'état d'un bloc de commande : resynchronisation au tick.
        world.set_state_world_no_update(
            pos.0,
            pos.1,
            pos.2,
            state_with(
                impulse,
                &[("facing", "south"), ("conditional", "true")],
            )
            .unwrap(),
        );
        assert!(world.command_blocks_dirty);
        world.tick();
        assert!(!world.command_blocks_dirty);
        let data = world.command_blocks.get(&pos).expect("toujours enregistré");
        assert_eq!(data.facing, crate::world::command_block::DIRECTION_SOUTH);
        assert!(data.conditional);
    }

    #[test]
    fn chaine_de_blocs_de_commande_propage_le_succes() {
        data();
        let mut world = World::with_seed(6);
        use crate::world::command_block::{CommandBlockData, CommandBlockMode, DIRECTION_EAST};
        world.command_blocks.register(
            (0, 64, 0),
            CommandBlockData {
                mode: CommandBlockMode::Impulse,
                facing: DIRECTION_EAST,
                command: "say a".to_string(),
                ..Default::default()
            },
        );
        world.command_blocks.register(
            (1, 64, 0),
            CommandBlockData {
                mode: CommandBlockMode::Chain,
                conditional: true,
                command: "say b".to_string(),
                ..Default::default()
            },
        );

        // Échec : la chaîne conditionnelle ne part pas.
        world.report_command_result((0, 64, 0), false);
        assert!(world.drain_pending_commands(8).is_empty());

        world.report_command_result((0, 64, 0), true);
        let pending = world.drain_pending_commands(8);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].command, "say b");
    }

    /// Le tick des blocs de commande resynchronise le registre sur l'état des
    /// blocs chargés : `facing`/`conditional`, variante remplacée → nouvel
    /// état, bloc supprimé → entrée retirée ; chunks déchargés intacts.
    #[test]
    fn tick_command_blocks_suit_l_etat_des_blocs() {
        data();
        use crate::world::block::state_with;
        use crate::world::command_block::{
            CommandBlockData, CommandBlockMode, DIRECTION_EAST, DIRECTION_SOUTH,
            DIRECTION_WEST,
        };
        use crate::world::chunk::BLOCK_AIR;
        let mut world = World::with_seed(7);
        world.set_random_tick_speed(0);
        world.get_or_create_chunk(0, 0);
        let pos = (3, 64, 3);
        let impulse = crate::minecraft_data::id_by_name("command_block").unwrap();
        let repeating =
            crate::minecraft_data::id_by_name("repeating_command_block").unwrap();
        world.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            state_with(impulse, &[("facing", "east")]).unwrap(),
        );
        world.command_blocks.register(
            pos,
            CommandBlockData {
                command: "say x".into(),
                ..Default::default()
            },
        );
        world.tick();
        {
            let data = world.command_blocks.get(&pos).expect("bloc conservé");
            assert_eq!(data.facing, DIRECTION_EAST);
            assert!(!data.conditional);
            assert_eq!(data.command, "say x");
        }
        world.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            state_with(
                impulse,
                &[("facing", "west"), ("conditional", "true")],
            )
            .unwrap(),
        );
        world.tick();
        {
            let data = world.command_blocks.get(&pos).expect("bloc conservé");
            assert_eq!(data.facing, DIRECTION_WEST);
            assert!(data.conditional);
            assert_eq!(data.command, "say x", "état conservé sur même variante");
        }
        // Variante changée : `newBlockEntity` recrée un état par défaut.
        world.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            state_with(repeating, &[("facing", "south")]).unwrap(),
        );
        world.tick();
        {
            let data = world.command_blocks.get(&pos).expect("nouvelle variante");
            assert_eq!(data.mode, CommandBlockMode::Repeating);
            assert_eq!(data.facing, DIRECTION_SOUTH);
            assert_eq!(data.command, "");
            assert!(!data.conditional);
        }
        // Bloc retiré (setblock air, explosion…) : entrée retirée au tick.
        world.set_block_world(pos.0, pos.1, pos.2, BLOCK_AIR);
        world.tick();
        assert!(world.command_blocks.get(&pos).is_none());

        // Chunk déchargé : le registre est conservé (non tické).
        let unloaded = (40, 64, 40);
        world.command_blocks.register(
            unloaded,
            CommandBlockData {
                command: "say garde".into(),
                ..Default::default()
            },
        );
        world.tick();
        assert_eq!(
            world
                .command_blocks
                .get(&unloaded)
                .map(|d| d.command.as_str()),
            Some("say garde")
        );
    }

    /// Mesure reproductible (ignorée) du pré-filtre de palette des random
    /// ticks sur 289 chunks (distance de simulation 8) dont la palette compte
    /// ~120 états sans bloc candidat : ancien scan de palette à chaque tick
    /// (`contains_any_block_sorted`) contre cache par chunk
    /// (`has_random_tick_candidates`, invalidé seulement si la palette grandit).
    /// `cargo test --bin minecraft_rs --profile test bench_prefiltre_palette_random_ticks -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_prefiltre_palette_random_ticks() {
        data();
        use crate::world::block::random_tick_candidate_blocks;
        use crate::world::chunk::Chunk;
        use std::sync::{Arc, Mutex};
        let candidates = random_tick_candidate_blocks();
        // ~120 états distincts hors candidats (palette réaliste de chunk).
        let mut states = Vec::new();
        let count = crate::world::block::state_count();
        let mut st = 1u16;
        while states.len() < 120 && (st as usize) < count {
            let block = crate::world::block::block_of_state(st);
            if !candidates.binary_search(&block).is_ok() {
                states.push(st);
            }
            st = st.saturating_add(97);
        }
        let mut world = World::with_seed(1);
        world.local_player.simulation_center = Some((0, 0));
        world.simulation_distance = 8;
        for cx in -8..=8 {
            for cz in -8..=8 {
                let mut chunk = Chunk::new(cx, cz);
                for (i, &s) in states.iter().enumerate() {
                    chunk.set_state(i % 16, i / 16, 3, s);
                }
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        let keys: Vec<ChunkKey> = world.chunks.keys().copied().collect();
        let rounds = 200usize;
        let mut best_old = f64::INFINITY;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let mut hits = 0usize;
            for _ in 0..rounds {
                for key in &keys {
                    let arc = &world.chunks[key];
                    let c = arc.lock().unwrap();
                    if c.contains_any_block_sorted(candidates) {
                        hits += 1;
                    }
                }
            }
            std::hint::black_box(hits);
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
        }
        let mut best_new = f64::INFINITY;
        for _ in 0..3 {
            // Échauffe le cache une fois (comme après le premier tick).
            for key in &keys {
                let arc = &world.chunks[key];
                let mut c = arc.lock().unwrap();
                c.has_random_tick_candidates(0, candidates);
            }
            let t = std::time::Instant::now();
            let mut hits = 0usize;
            for _ in 0..rounds {
                for key in &keys {
                    let arc = &world.chunks[key];
                    let mut c = arc.lock().unwrap();
                    if c.has_random_tick_candidates(0, candidates) {
                        hits += 1;
                    }
                }
            }
            std::hint::black_box(hits);
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
        }
        println!(
            "pré-filtre random ticks 289 chunks (palette {} états) : scan {:.4} ms/tick → cache {:.4} ms/tick (×{:.2})",
            states.len(),
            best_old,
            best_new,
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

    /// Mesure reproductible (ignorée) du coût de collecte des clés de random
    /// ticks : ancien balayage complet trié de tous les chunks chargés (RD 32,
    /// 65×65 = 4 225 chunks) contre parcours direct du carré de simulation
    /// (distance 8, 17×17 = 289 clés), tampon réutilisé sans allocation.
    /// `cargo test ... -- --ignored`.
    #[test]
    #[ignore]
    fn bench_collecte_cles_random_ticks() {
        let mut world = World::with_seed(1);
        for cx in -32..=32 {
            for cz in -32..=32 {
                world
                    .chunks
                    .insert((cx, cz), std::sync::Arc::new(std::sync::Mutex::new(
                        crate::world::chunk::Chunk::new(cx, cz),
                    )));
            }
        }
        world.local_player.simulation_center = Some((0, 0));
        world.simulation_distance = 8;
        let iterations = 200;
        let mut sum_old = 0usize;
        let t0 = std::time::Instant::now();
        for _ in 0..iterations {
            let mut keys: Vec<ChunkKey> = world.chunks.keys().copied().collect();
            keys.sort_unstable();
            sum_old = sum_old.wrapping_add(keys.len());
        }
        let old = t0.elapsed();
        let mut sum_new = 0usize;
        let mut scratch: Vec<ChunkKey> = Vec::new();
        let t1 = std::time::Instant::now();
        for _ in 0..iterations {
            collect_tick_chunk_keys(&world, &mut scratch);
            sum_new = sum_new.wrapping_add(scratch.len());
        }
        let new = t1.elapsed();
        println!(
            "collecte clés random ticks: ancien={:.4} ms/tick ({} clés), nouveau={:.4} ms/tick ({} clés)",
            old.as_secs_f64() * 1000.0 / iterations as f64,
            sum_old / iterations as usize,
            new.as_secs_f64() * 1000.0 / iterations as f64,
            sum_new / iterations as usize,
        );
        assert!(sum_old > sum_new);
    }

    /// `take_due_where_into` : mêmes ticks servis que `take_due_where`
    /// (échéance/priorité/insertion), tampon fourni vidé puis rempli, capacité
    /// conservée entre appels ; les ticks échus refusés restent en file.
    #[test]
    fn take_due_where_into_equivaut_et_reutilise_le_tampon() {
        let mut a = TickScheduler::new();
        let mut b = TickScheduler::new();
        for s in [&mut a, &mut b] {
            assert!(s.schedule((1, 64, 2), TickKind::Block(10), 0, TickPriority::Normal));
            assert!(s.schedule((3, 64, 4), TickKind::Fluid(FluidKind::Water), 0, TickPriority::Normal));
            assert!(s.schedule((2, 64, 3), TickKind::Block(11), 0, TickPriority::High));
            assert!(s.schedule((5, 64, 6), TickKind::Block(12), 5, TickPriority::Normal));
        }
        let old = a.take_due_where(8, |k| !matches!(k, TickKind::Fluid(_)));
        let mut buf: Vec<ScheduledTick> = Vec::with_capacity(16);
        b.take_due_where_into(8, |k| !matches!(k, TickKind::Fluid(_)), &mut buf);
        assert_eq!(old, buf, "mêmes ticks servis dans le même ordre");
        // Les ticks refusés restent en file (le fluide échu).
        assert_eq!(b.len(), 2, "fluide refusé + tick futur conservés");
        // Réemploi du tampon : un deuxième appel vide et réutilise le même Vec.
        let cap_before = buf.capacity();
        b.advance();
        b.take_due_where_into(8, |k| matches!(k, TickKind::Fluid(_)), &mut buf);
        assert_eq!(buf.len(), 1);
        assert!(matches!(buf[0].kind, TickKind::Fluid(_)));
        assert!(
            buf.capacity() >= cap_before,
            "capacité conservée ({} >= {})",
            buf.capacity(),
            cap_before
        );
    }

    /// Mesure reproductible (ignorée) : service de 128 ticks planifiés par
    /// tick, `take_due_where` (Vec neuf par appel) contre `take_due_where_into`
    /// (tampon réutilisé). `cargo test ... -- --ignored`.
    #[test]
    #[ignore]
    fn bench_take_due_where_into() {
        fn run(reuse: bool, rounds: usize) -> usize {
            let mut s = TickScheduler::new();
            let mut buf: Vec<ScheduledTick> = Vec::new();
            let mut sum = 0usize;
            for round in 0..rounds {
                s.advance();
                for i in 0..128i32 {
                    s.schedule(
                        (i % 16, 64, i / 16),
                        TickKind::Block(1 + (i as u16 % 3)),
                        (round % 5) as u32,
                        TickPriority::Normal,
                    );
                }
                s.advance();
                if reuse {
                    s.take_due_where_into(1024, |_| true, &mut buf);
                    sum = sum.wrapping_add(buf.len());
                } else {
                    let v = s.take_due_where(1024, |_| true);
                    sum = sum.wrapping_add(v.len());
                }
            }
            std::hint::black_box(sum)
        }
        let rounds = 20_000;
        // Chauffe.
        let _ = (run(false, 200), run(true, 200));
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = run(false, rounds);
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = run(true, rounds);
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "take_due_where : allouant {:.2} ms → tampon réutilisé {:.2} ms (×{:.2})",
            old,
            new,
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// `InhabitedTime` : `World::tick` incrémente de 1 les chunks dont le
    /// centre est à moins de 128 blocs du joueur ; au-delà (ou sans joueur,
    /// ou spectateur) aucun changement.
    #[test]
    fn inhabited_time_incremente_les_chunks_proches_du_joueur() {
        data();
        let mut world = World::with_seed(7);
        for cx in -10..=10 {
            for cz in -2..=2 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        // Joueur au centre du chunk (0, 0) : (8.0, 64.0, 8.0).
        world.local_player.position = Some([8.0, 64.0, 8.0]);
        world.local_player.spectator = false;
        for _ in 0..5 {
            world.tick();
        }
        // Le chunk (0, 0) et ses voisins à moins de 128 blocs : +5.
        assert_eq!(world.inhabited_time_at(8, 8), 5);
        assert_eq!(world.inhabited_time_at(8 + 7 * 16, 8), 5, "centre à 112 blocs");
        // Centre du chunk (8, 0) à 136 blocs : hors portée.
        assert_eq!(world.inhabited_time_at(8 + 8 * 16, 8), 0);
        assert_eq!(world.inhabited_time_at(8, 8 + 8 * 16), 0);

        // Spectateur : plus d'incrément.
        world.local_player.spectator = true;
        world.tick();
        assert_eq!(world.inhabited_time_at(8, 8), 5);
        // Sans joueur : plus d'incrément.
        world.local_player.spectator = false;
        world.local_player.position = None;
        world.tick();
        assert_eq!(world.inhabited_time_at(8, 8), 5);
        // Horloge du monde : 7 ticks, l'arrêt du compteur ne l'affecte pas.
        assert_eq!(world.ticks.now(), 7);
    }

    /// `InhabitedTime` importé d'un chunk Java est conservé et réécrit à
    /// l'export Anvil.
    #[test]
    fn inhabited_time_java_import_export() {
        use crate::world::java_chunk::{JavaChunkData, JavaChunkSource};
        data();
        let root = mc_anvil::nbt::Tag::Compound(vec![
            ("DataVersion".into(), mc_anvil::nbt::Tag::Int(3465)),
            ("xPos".into(), mc_anvil::nbt::Tag::Int(0)),
            ("zPos".into(), mc_anvil::nbt::Tag::Int(0)),
            ("yPos".into(), mc_anvil::nbt::Tag::Int(-4)),
            ("Status".into(), mc_anvil::nbt::Tag::String("minecraft:full".into())),
            ("InhabitedTime".into(), mc_anvil::nbt::Tag::Long(12_345)),
            ("sections".into(), mc_anvil::nbt::Tag::List { elem_type: 10, items: vec![] }),
        ]);
        let java = JavaChunkData::from_root(&root, JavaChunkSource::default());
        let mut chunk = crate::world::chunk::Chunk::new(0, 0);
        chunk.set_java_data(java);
        assert_eq!(chunk.inhabited_time(), 12_345);
        let exported = crate::world::java_chunk_export::export_chunk_nbt(
            &chunk,
            crate::world::gen::dimension::Dimension::Overworld,
            42,
        );
        assert_eq!(
            exported.get("InhabitedTime").and_then(mc_anvil::nbt::Tag::as_i64),
            Some(12_345)
        );
        chunk.increment_inhabited_time(7);
        assert_eq!(chunk.inhabited_time(), 12_352);
    }

    /// Mesure reproductible (ignorée) : file de neighbor updates sur un motif
    /// `push 128 positions / pop 80` (dédup + retrait), ancien `HashSet<Pos>`
    /// SipHash contre `NeighborQueue` à `ChunkHasher`. `cargo test ... -- --ignored`.
    #[test]
    #[ignore]
    fn bench_neighbor_queue_hachage_rapide() {
        #[derive(Default)]
        struct OldNeighborQueue {
            queue: VecDeque<Pos>,
            queued: HashSet<Pos>,
        }
        impl OldNeighborQueue {
            fn push(&mut self, pos: Pos) -> bool {
                if !self.queued.insert(pos) {
                    return false;
                }
                self.queue.push_back(pos);
                true
            }
            fn pop(&mut self) -> Option<Pos> {
                let pos = self.queue.pop_front()?;
                self.queued.remove(&pos);
                Some(pos)
            }
        }
        const ROUNDS: usize = 80_000;
        let run_old = || -> usize {
            let mut q = OldNeighborQueue::default();
            let mut acc = 0usize;
            for round in 0..ROUNDS {
                for i in 0..128i32 {
                    if q.push((i, 64, (round as i32) % 32)) {
                        acc = acc.wrapping_add(1);
                    }
                }
                for _ in 0..80 {
                    if let Some(p) = q.pop() {
                        acc = acc.wrapping_add(p.0 as usize);
                    }
                }
            }
            std::hint::black_box(acc)
        };
        let run_new = || -> usize {
            let mut q = NeighborQueue::default();
            let mut acc = 0usize;
            for round in 0..ROUNDS {
                for i in 0..128i32 {
                    if q.push((i, 64, (round as i32) % 32)) {
                        acc = acc.wrapping_add(1);
                    }
                }
                for _ in 0..80 {
                    if let Some(p) = q.pop() {
                        acc = acc.wrapping_add(p.0 as usize);
                    }
                }
            }
            std::hint::black_box(acc)
        };
        let _ = (run_old(), run_new());
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = run_old();
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = run_new();
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "neighbor queue : SipHash {old:.2} ms → ChunkHasher {new:.2} ms (×{:.2})",
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// `DirtyChunks` : déduplication et ordre d'insertion identiques à
    /// l'ancien `Vec::contains` + `push` (première apparition), y compris sur
    /// un flux mêlant doublons proches et chunks distincts.
    #[test]
    fn dirty_chunks_meme_ordre_que_vec_contains() {
        let flux = [
            (0, 0), (1, 0), (0, 0), (2, 0), (1, 0), (-3, 4), (2, 0), (0, 0),
            (-3, 4), (7, -2), (7, -2), (5, 5),
        ];
        let mut reference: Vec<ChunkKey> = Vec::new();
        let mut new = DirtyChunks::new();
        for key in flux {
            if !reference.contains(&key) {
                reference.push(key);
            }
            new.insert(key);
        }
        assert_eq!(new.into_vec(), reference);
        assert_eq!(reference, vec![(0, 0), (1, 0), (2, 0), (-3, 4), (7, -2), (5, 5)]);
    }

    /// Mesure reproductible (ignorée) : fusion de `N` listes de `K` clés
    /// distinctes, ancien `Vec::contains` (O(n²)) contre `DirtyChunks`
    /// (`ChunkSet`, O(n)). `cargo test ... -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_dirty_chunks_vs_vec_contains() {
        const LISTES: usize = 64;
        const PAR_LISTE: usize = 12;
        let run_old = || -> usize {
            let mut dst: Vec<ChunkKey> = Vec::new();
            for l in 0..LISTES {
                for k in 0..PAR_LISTE {
                    let key = (l as i32, k as i32);
                    if !dst.contains(&key) {
                        dst.push(key);
                    }
                }
            }
            dst.len()
        };
        let run_new = || -> usize {
            let mut dst = DirtyChunks::new();
            for l in 0..LISTES {
                for k in 0..PAR_LISTE {
                    dst.insert((l as i32, k as i32));
                }
            }
            dst.into_vec().len()
        };
        assert_eq!(run_old(), run_new());
        let mut old = f64::MAX;
        let mut new = f64::MAX;
        for _ in 0..50 {
            let t = std::time::Instant::now();
            std::hint::black_box(run_old());
            old = old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            std::hint::black_box(run_new());
            new = new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "dirty chunks {} clés : Vec::contains {old:.4} ms → DirtyChunks {new:.4} ms (×{:.1})",
            LISTES * PAR_LISTE,
            old / new.max(1e-9)
        );
        assert!(new < old);
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût par tick de la phase
    /// `CommandBlocks` avec 400 blocs de commande enregistrés dans 3 chunks
    /// chargés (dont 1 repeating Always Active), sans édition entre les ticks.
    /// Ancien chemin : balayage de tous les blocs (lecture d'état sous verrou
    /// de chunk) + `due_executions` balayant tous les blocs et triant les
    /// repeating. Nouveau : resynchronisation sautée (`command_blocks_dirty`),
    /// `due_executions` limité à l'index trié `repeating`.
    /// `cargo test --bin minecraft_rs --profile test bench_tick_command_blocks -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_tick_command_blocks() {
        data();
        use crate::world::command_block::{CommandBlockData, CommandBlockMode};
        let mut world = World::with_seed(11);
        world.set_random_tick_speed(0);
        let impulse = crate::minecraft_data::id_by_name("command_block").unwrap();
        let repeating_id =
            crate::minecraft_data::id_by_name("repeating_command_block").unwrap();
        for cx in 0..3 {
            world.get_or_create_chunk(cx, 0);
        }
        for i in 0..400 {
            let pos = (i % 48, 100, (i / 48) * 4 + 2);
            let repeating = i == 0;
            let state = crate::world::block::default_state(if repeating {
                repeating_id
            } else {
                impulse
            });
            world.set_state_world_no_update(pos.0, pos.1, pos.2, state);
            world.command_blocks.register(
                pos,
                CommandBlockData {
                    mode: if repeating {
                        CommandBlockMode::Repeating
                    } else {
                        CommandBlockMode::Impulse
                    },
                    always_active: repeating,
                    ..Default::default()
                },
            );
        }
        // Amène le monde à l'état stable (drapeau consommé, file vide).
        world.tick();
        let _ = world.drain_pending_commands(8);
        assert!(!world.command_blocks_dirty);

        let ticks = 2000usize;
        // Ancien chemin reproduit : balayage complet + balayage/tri repeating.
        let run_old = |world: &mut World| -> usize {
            let mut acc = 0usize;
            let positions: Vec<Pos> = world.command_blocks.blocks.keys().copied().collect();
            for pos in positions {
                let key = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                if !world.chunks.contains_key(&key) {
                    continue;
                }
                let state = world.get_state_world(pos.0, pos.1, pos.2);
                if crate::world::command_block::data_for_state(state).is_some() {
                    acc += 1;
                }
            }
            let mut repeating: Vec<Pos> = world
                .command_blocks
                .blocks
                .iter()
                .filter(|(_, d)| d.mode == CommandBlockMode::Repeating)
                .map(|(p, _)| *p)
                .collect();
            repeating.sort();
            acc += repeating.len();
            acc
        };
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        let mut acc = 0usize;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..ticks {
                acc += run_old(&mut world);
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for _ in 0..ticks {
                let _ = world.tick_command_blocks();
                acc += 1;
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "[CMD] 400 blocs de commande, {ticks} ticks : ancien balayage {:.4} ms/tick → synchro paresseuse + index repeating {:.4} ms/tick (×{:.1}, acc={acc})",
            best_old / ticks as f64,
            best_new / ticks as f64,
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old, "le chemin paresseux doit être plus rapide");
    }


}
