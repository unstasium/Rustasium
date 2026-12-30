// world/fluid/sim.rs - Simulation des fluides (port de FlowingFluid 1.20.1).
//
// Port de `net.minecraft.world.level.material.FlowingFluid` / `WaterFluid` /
// `LavaFluid` sur les **états de blocs** du moteur (`water[level]`,
// `lava[level]`) :
//
//   - `FlowingFluid.tick` : recalcule l'état local (`getNewLiquid`) puis
//     `spread` ;
//   - `spread` : **descente d'abord** (`canSpreadTo(DOWN)`) ; les côtés ne sont
//     étalés que si la descente est possible **et** qu'il y a ≥ 3 sources
//     voisines, ou si la descente est impossible et que le dessous n'est pas un
//     « trou d'eau » ;
//   - `spreadToSides` : `getSpread` + `getSlopeDistance` (une seule direction
//     — ou un seul groupe de directions à distance de pente minimale — quand
//     une source est en hauteur : l'eau coule vers le trou le plus proche) ;
//   - `getNewLiquid` : niveau = max des voisins - décroissance ; **source
//     infinie** (2 sources horizontales + bloc solide/source dessous) pour
//     l'eau (règle de jeu `waterSourceConversion` par défaut) ;
//   - `LavaFluid.spreadTo` : lave qui tombe sur de l'eau → **pierre** ;
//   - `LiquidBlock.shouldSpreadLiquid` : lave au contact de l'eau → **obsidienne**
//     (source) ou **cobblestone** (lave qui coule) ;
//   - **waterlogging** : un état `waterlogged=true` expose une source d'eau
//     (`FluidState.getType` = eau) ; il se propage comme une source
//     (`FlowingFluid.spread`), compte dans `getNewLiquid`/`sourceNeighborCount`
//     et `placeLiquid` (`SimpleWaterloggedBlock`) n'est utilisé que pour une
//     source d'eau qui arrive sur un bloc waterloggable encore sec. Retirer
//     `waterlogged` (`world::block::waterlog::on_water_removed`) ou remplacer le
//     bloc hôte retire l'eau.
//
// Ticks planifiés (Vanilla `LevelTicks`/`LevelChunkTicks`) :
//   - les fluides sont planifiés dans la **file unifiée** du monde
//     (`world::tick::TickScheduler`, `TickKind::Fluid`) : clé (position,
//     fluide), dédupliquée tant que le tick est en attente ;
//   - ordre de service : échéance, puis priorité (`TickPriority.NORMAL` pour
//     les fluides), puis ordre d'insertion (déterminisme) ;
//   - `World::tick` sert les ticks de fluides échus dans sa phase « fluides »
//     (l'horloge unifiée avance d'un pas par tick de monde) ;
//     `World::tick_fluids` reste un wrapper de compatibilité (il avance
//     l'horloge puis draine), borné par `MAX_FLUID_TICKS_PER_TICK`.
//
// Limites documentées :
//   - `beforeDestroyingBlock` est porté : l'eau **drop** le bloc remplacé
//     (`pending_fluid_drops`, items créés par l'app via `spawn_drops_state`),
//     la lave émet `levelEvent(1501)` (`pending_fluid_fizz`) ;
//   - `getFlow` est porté dans [`crate::world::fluid::flow`] (poussée des
//     entités dans `physics::fluid`, UV animées dans `mesher::fluid`) ; le
//     tick aléatoire de la lave (`LavaFluid.randomTick`) est porté par
//     `block::fire::random_tick_lava` (règle `doFireTick`) ;
//   - les écritures de la génération de terrain (accès direct au chunk) ne
//     planifient pas de tick : un océan généré est à l'équilibre et reste
//     statique ; seules les éditions (`set_state_world`) et la propagation
//     planifient des ticks.



use crate::world::block::{default_state, is_installed};
use crate::world::chunk::{
    BLOCK_AIR, BLOCK_COBBLESTONE, BLOCK_OBSIDIAN, BLOCK_STONE, CHUNK_SIZE_X, CHUNK_SIZE_Z,
};
use crate::world::fluid::{
    fluid_falling_state, fluid_flowing_state, fluid_of_state, fluid_of_state_or_waterlogged,
    fluid_own_height, fluid_own_height_or_waterlogged, fluid_source_state,
    has_waterlogged_property, is_liquid_state, is_waterlogged, state_amount, state_is_falling,
    state_is_source, FluidKind, LAVA_MIN_LEVEL_CUTOFF,
};
use crate::world::tick::{TickKind, TickPriority};
use crate::world::world::{ChunkKey, World};

/// Limite de ticks de fluides exécutés par phase de fluides (Vanilla
/// `ServerLevel` : 65 536).
pub const MAX_FLUID_TICKS_PER_TICK: usize = 65_536;

/// Position monde.
type Pos = (i32, i32, i32);

/// Les 4 directions horizontales (Vanilla `Direction.Plane.HORIZONTAL`).
const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];

/// Les 6 directions (voisinage d'une édition).
const NEIGHBORS_6: [Pos; 6] = [
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// Directions de `LiquidBlock.shouldSpreadLiquid` : tout sauf le bas (le
/// `getOpposite()` de `DOWN` teste en fait le bloc **au-dessus**).
const LAVA_WATER_CHECK: [Pos; 5] = [(0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

/// Tick planifié d'un fluide : porté par la file unifiée du monde
/// (`world::tick::TickScheduler`, `TickKind::Fluid` + `TickPriority::NORMAL`),
/// cf. [`World::schedule_fluid_tick`]. Le type `FluidTick` historique a été
/// remplacé par `world::tick::ScheduledTick` (mêmes échéance/priorité/ordre
/// d'insertion, une seule file pour les fluides et les blocs).

#[inline]
fn add(pos: Pos, d: Pos) -> Pos {
    (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2)
}

/// Clé de chunk d'une position monde.
#[inline]
fn chunk_key_of(pos: Pos) -> ChunkKey {
    (
        pos.0.div_euclid(CHUNK_SIZE_X as i32),
        pos.2.div_euclid(CHUNK_SIZE_Z as i32),
    )
}

impl World {
    /// **Un tick de simulation des fluides** (wrapper de compatibilité : appelé
    /// par la boucle de jeu avant son recâblage sur [`World::tick`]).
    ///
    /// Avance l'horloge du monde d'un pas puis draine les ticks de fluides
    /// échus de la file unifiée (ordre Vanilla : échéance, priorité,
    /// insertion), dans la limite de [`MAX_FLUID_TICKS_PER_TICK`]. Renvoie les
    /// chunks modifiés (à re-mailler : surfaces à hauteur variable).
    ///
    /// `World::tick` sert exactement les mêmes ticks dans sa phase fluides
    /// (sans ré-avancer l'horloge) : **ne pas appeler les deux** pour un même
    /// tick de jeu.
    pub fn tick_fluids(&mut self) -> Vec<ChunkKey> {
        self.ticks.advance();
        self.drain_due_fluid_ticks()
    }

    /// Draine les ticks de fluides **échus** de la file unifiée (l'horloge
    /// n'est pas touchée : `World::tick` l'a déjà avancée) et renvoie les
    /// chunks dont l'eau/lave a bougé.
    ///
    /// C'est le corps de la phase fluides de [`World::tick`] (et de
    /// [`World::tick_fluids`], son wrapper compatible). Les ticks orphelins
    /// (chunk déchargé, fluide remplacé depuis) sont ignorés.
    pub(crate) fn drain_due_fluid_ticks(&mut self) -> Vec<ChunkKey> {
        self.fluid_dirty.clear();
        if !is_installed() {
            return Vec::new();
        }
        let mut ran = 0usize;
        while ran < MAX_FLUID_TICKS_PER_TICK {
            let Some(tick) = self
                .ticks
                .pop_due_where(|kind| matches!(kind, TickKind::Fluid(_)))
            else {
                break;
            };
            let TickKind::Fluid(kind) = tick.kind else {
                continue;
            };
            ran += 1;
            self.last_served_ticks.push(tick);
            // Tick orphelin : chunk déchargé ou état devenu autre chose.
            if !self.chunks.contains_key(&chunk_key_of(tick.pos)) {
                continue;
            }
            if fluid_of_state_or_waterlogged(self.state_at(tick.pos)) != Some(kind) {
                continue;
            }
            self.tick_fluid_at(tick.pos, kind);
        }
        std::mem::take(&mut self.fluid_dirty)
    }

    /// Vrai en dimension **ultra-chaude** (Nether) : délais/decroissance de la
    /// lave réduits (`DimensionType.ultraWarm()`).
    fn ultra_warm(&self) -> bool {
        self.dimension == crate::world::gen::dimension::Dimension::Nether
    }

    /// Notifie une **édition de bloc** : conversions lave/eau et planification
    /// des fluides voisins (Vanilla `setBlock(..., 3)` : `onPlace` du bloc posé
    /// + `neighborChanged` des 6 voisins).
    ///
    /// Appelé par [`World::flush_neighbor_updates`] (file de neighbor updates
    /// alimentée par [`World::set_state_world`]) ; implémentation **itérative**
    /// (file explicite) car une conversion en cascade (lac de lave au contact
    /// de l'eau) peut toucher des milliers de blocs — jamais de récursion.
    ///
    /// Renvoie les chunks dont un état a changé (conversions lave/eau) — hors
    /// l'édition elle-même, déjà marquée par `set_state_world_no_update`.
    pub fn on_neighbor_changed(&mut self, pos: Pos) -> Vec<ChunkKey> {
        if !is_installed() {
            return Vec::new();
        }
        // Vanilla `setBlock(..., 3)` : `onPlace` du bloc posé + `neighborChanged`
        // des 6 voisins (les deux planifient/convertissent). Table sur la pile
        // (aucune allocation par édition) : la cascade de fluides réutilise ses
        // tampons de travail sur `World`.
        let mut seeds = [pos; 7];
        for (i, d) in NEIGHBORS_6.iter().enumerate() {
            seeds[i + 1] = add(pos, *d);
        }
        let mut dirty = self.process_fluid_updates(&seeds);
        // `FrostedIceBlock.neighborChanged` : quand la position éditée perd un
        // `frosted_ice` (l'ancien bloc est `frosted_ice`, comme
        // `Level.blockUpdated(pos, oldState.getBlock())`), les 6 voisines
        // `frosted_ice` qui ont désormais moins de 2 voisines givrées fondent.
        if self.neighbor_removed_frosted.remove(&pos) {
            for d in NEIGHBORS_6 {
                let neighbor = add(pos, d);
                for key in crate::world::block::frosted_ice::neighbor_changed(self, neighbor) {
                    if !dirty.contains(&key) {
                        dirty.push(key);
                    }
                }
            }
        }
        let center_state = self.state_at(pos);
        // Hooks spécifiques des blocs de ce lot (dripstone, améthyste,
        // propagule de mangrove, cultures, cloches…) : les écritures
        // éventuelles repassent par la file de neighbor updates (bornée,
        // state stable → convergence).
        for seed in seeds.iter().copied() {
            for key in crate::world::block::block_neighbor_update(self, seed) {
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
        }
        // `BlockState.updateShape(dir, neighborState)` générique sur les 6
        // voisins de la position éditée (`Level.setBlock` →
        // `updateNeighbourShapes` + `updateOrDestroy`) : pour chaque voisin,
        // seule la direction vers le bloc modifié est évaluée, comme Vanilla
        // (`NeighborUpdater.executeShapeUpdate`). Connexions des barrières/
        // murets/barreaux/vignes, formes des escaliers, coffres doubles,
        // portes/demi-blocs, plantes et supports (torches, boutons, panneaux,
        // neige…). L'état d'air produit dépose le butin (`destroyBlock(pos,
        // true)`). La position éditée elle-même garde son état (Vanilla ne
        // rappelle pas `updateShape` sur le bloc posé ; `BlockInput.place` et
        // la pose joueur appliquent `updateFromNeighbourShapes` avant
        // l'écriture, cf. `shape_update::shape_for_placement`).
        
        for d in NEIGHBORS_6 {
            let seed = add(pos, d);
            let old = self.state_at(seed);
            if crate::world::block::is_air_state(old) {
                continue;
            }
            let dir = match d {
                (0, -1, 0) => crate::world::gen::block_predicate::Dir::Up,
                (0, 1, 0) => crate::world::gen::block_predicate::Dir::Down,
                (0, 0, -1) => crate::world::gen::block_predicate::Dir::South,
                (0, 0, 1) => crate::world::gen::block_predicate::Dir::North,
                (-1, 0, 0) => crate::world::gen::block_predicate::Dir::East,
                _ => crate::world::gen::block_predicate::Dir::West,
            };
            let next = {
                let view = crate::world::gen::shape_update::ReadOnlyShapeWorld(self);
                crate::world::gen::shape_update::update_shape(
                    old,
                    dir,
                    center_state,
                    &view,
                    seed,
                    pos,
                )
            };
            if next == old {
                continue;
            }
            if crate::world::block::is_air_state(next) {
                // `Block.updateOrDestroy` → `destroyBlock(pos, true, null)` :
                // butin déposé avant le retrait, block entity retiré
                // (`LevelChunk.setBlockState` → `removeBlockEntity`).
                self.pending_piston_drops.push((seed, old));
                crate::world::block_entity::take(seed);
            }
            if self.set_state_world_no_update(seed.0, seed.1, seed.2, next) {
                // Les formes modifiées (connexions, supports) notifient leur
                // propre voisinage au prochain passage de la file ; pas de
                // récursion : la file est drainée par `flush_neighbor_updates`.
                self.neighbor_updates.push(seed);
                let key = chunk_key_of(seed);
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
        }
        dirty
    }

    /// Planifie un tick de fluide à `pos` dans `delay` ticks (priorité
    /// `NORMAL`).
    ///
    /// Dédupliqué tant qu'un tick (même position, même fluide) est en attente
    /// (Vanilla `LevelChunkTicks.ticksPerPosition`, file unifiée du monde) ;
    /// les positions hors chunks chargés sont ignorées (Vanilla exige un chunk
    /// chargé). Renvoie `false` si le tick était déjà planifié.
    pub fn schedule_fluid_tick(&mut self, pos: Pos, kind: FluidKind, delay: u32) -> bool {
        if !self.chunks.contains_key(&chunk_key_of(pos)) {
            return false;
        }
        self.ticks
            .schedule(pos, TickKind::Fluid(kind), delay, TickPriority::Normal)
    }

    /// Enregistre un chunk touché par la simulation (retourné par
    /// [`World::tick_fluids`]/[`World::tick`]). Renvoie la clé du chunk
    /// lorsqu'elle est chargeable (les écritures hors chunk chargé — étalement
    /// en bordure — sont ignorées).
    fn record_fluid_write(&mut self, pos: Pos) -> Option<ChunkKey> {
        let key = chunk_key_of(pos);
        if !self.chunks.contains_key(&key) {
            return None;
        }
        if !self.fluid_dirty.contains(&key) {
            self.fluid_dirty.push(key);
        }
        Some(key)
    }

    /// Notifie les 6 voisins de `pos` (Vanilla `Level.updateNeighborsAt`).
    ///
    /// Les conversions éventuelles sont tracées dans `fluid_dirty` (retourné par
    /// le drain des fluides) ; la liste renvoyée par la cascade est donc
    /// ignorée ici.
    fn notify_fluid_neighbors(&mut self, pos: Pos) {
        let mut seeds = [pos; 6];
        for (i, d) in NEIGHBORS_6.iter().enumerate() {
            seeds[i] = add(pos, *d);
        }
        let _ = self.process_fluid_updates(&seeds);
    }

    /// Cœur itératif des notifications : pour chaque position atteinte,
    /// convertit la lave au contact de l'eau ou planifie son tick.
    ///
    /// **Sans récursion sur la planification** : Vanilla `neighborChanged` ne
    /// touche que les 6 voisins de l'édition — un simple `schedule` ne propage
    /// donc pas (sinon une édition au bord d'un océan parcourrait l'océan
    /// entier). Seules les **conversions** (qui sont des éditions) notifient
    /// leur propre voisinage, et la cascade s'arrête quand il n'y a plus de
    /// lave au contact de l'eau. Chaque position n'est visitée qu'une fois
    /// (`visited`) : la cascade est bornée par le nombre de blocs touchés.
    ///
    /// Renvoie les chunks dont une **conversion** a changé l'état.
    fn process_fluid_updates(&mut self, seeds: &[Pos]) -> Vec<ChunkKey> {
        let mut dirty: Vec<ChunkKey> = Vec::new();
        // Tampons de travail réutilisés entre les appels (capacité conservée,
        // aucun vec/hashset neuf par édition de bloc).
        let mut queue = std::mem::take(&mut self.fluid_update_queue);
        let mut visited = std::mem::take(&mut self.fluid_update_visited);
        queue.clear();
        visited.clear();
        queue.extend_from_slice(seeds);
        while let Some(p) = queue.pop() {
            if !visited.insert(p) {
                continue;
            }
            let state = self.state_at(p);
            let Some(kind) = fluid_of_state_or_waterlogged(state) else {
                continue;
            };
            // `LiquidBlock.shouldSpreadLiquid` : lave au contact de l'eau.
            if kind == FluidKind::Lava && self.lava_touches_water(p) {
                let block = if state_is_source(state) {
                    BLOCK_OBSIDIAN
                } else {
                    BLOCK_COBBLESTONE
                };
                self.set_state_world_no_update(p.0, p.1, p.2, default_state(block));
                // `LiquidBlock.shouldSpreadLiquid` appelle aussi `fizz`.
                self.pending_fluid_fizz.push(p);
                if let Some(key) = self.record_fluid_write(p) {
                    if !dirty.contains(&key) {
                        dirty.push(key);
                    }
                }
                // La conversion est une édition : ses voisins sont notifiés.
                for d in NEIGHBORS_6 {
                    queue.push(add(p, d));
                }
                continue;
            }
            // `LiquidBlock.onPlace`/`neighborChanged` : planifie le tick.
            self.schedule_fluid_tick(p, kind, kind.tick_delay_in(self.ultra_warm()));
        }
        self.fluid_update_queue = queue;
        self.fluid_update_visited = visited;
        dirty
    }

    /// Vrai si la lave à `pos` touche de l'eau (au-dessus ou sur un côté).
    fn lava_touches_water(&self, pos: Pos) -> bool {
        LAVA_WATER_CHECK.iter().any(|d| {
            fluid_of_state_or_waterlogged(self.state_at(add(pos, *d))) == Some(FluidKind::Water)
        })
    }

    /// Lecture d'un état monde (0 = air si le chunk n'est pas chargé).
    #[inline]
    fn state_at(&self, pos: Pos) -> u16 {
        self.get_state_world(pos.0, pos.1, pos.2)
    }

    /// `FlowingFluid.tick` : recalcule l'état local puis étale.
    fn tick_fluid_at(&mut self, pos: Pos, kind: FluidKind) {
        let mut state = self.state_at(pos);
        if fluid_of_state_or_waterlogged(state) != Some(kind) {
            return;
        }
        // Une source waterloggée est une source (`FluidState.isSource`) : pas de
        // recalcul, `spread` seulement (Vanilla `tick`).
        if !state_is_source(state) {
            let new_state = self.get_new_liquid(pos, kind);
            let delay = self.get_spread_delay(kind, state, new_state);
            if new_state == BLOCK_AIR {
                // `FluidState.isEmpty()` → setBlock(AIR, 3).
                state = BLOCK_AIR;
                self.set_state_world_no_update(pos.0, pos.1, pos.2, BLOCK_AIR);
                self.record_fluid_write(pos);
                self.notify_fluid_neighbors(pos);
            } else if new_state != state {
                // `setBlock(..., 2)` + `scheduleTick(delay)` + `updateNeighborsAt`.
                state = new_state;
                self.set_state_world_no_update(pos.0, pos.1, pos.2, new_state);
                self.record_fluid_write(pos);
                self.schedule_fluid_tick(pos, kind, delay);
                self.notify_fluid_neighbors(pos);
            }
        }
        self.spread(pos, state, kind);
    }

    /// `FlowingFluid.getSpreadDelay` : délai normal, ×4 pour la lave quand la
    /// hauteur augmente (3 chances sur 4, PRNG déterministe du monde).
    fn get_spread_delay(&mut self, kind: FluidKind, old: u16, new: u16) -> u32 {
        let mut delay = kind.tick_delay_in(self.ultra_warm());
        if kind == FluidKind::Lava
            && old != BLOCK_AIR
            && new != BLOCK_AIR
            && !state_is_falling(old)
            && !state_is_falling(new)
            && fluid_own_height(new) > fluid_own_height(old)
            && crate::entity::rand_int(&mut self.fluid_rng, 4) != 0
        {
            delay *= 4;
        }
        delay
    }

    /// `FlowingFluid.spread` : descente d'abord, puis étalement latéral.
    fn spread(&mut self, pos: Pos, state: u16, kind: FluidKind) {
        if state == BLOCK_AIR {
            return;
        }
        let below = add(pos, (0, -1, 0));
        let below_state = self.state_at(below);
        let new_below = self.get_new_liquid(below, kind);
        let new_below_kind = fluid_of_state(new_below);
        if self.can_spread_to(
            below,
            below_state,
            new_below_kind,
            (0, -1, 0),
            state_is_source(new_below) && new_below_kind.is_some(),
        ) {
            self.spread_to(below, true, kind, new_below);
            if self.source_neighbor_count(pos, kind) >= 3 {
                self.spread_to_sides(pos, kind, state);
            }
        } else if state_is_source(state)
            || !self.is_water_hole(
                pos,
                kind,
                new_below_kind,
                new_below_kind.is_some() && state_is_source(new_below),
            )
        {
            self.spread_to_sides(pos, kind, state);
        }
    }

    /// `FlowingFluid.spreadToSides` : `amount - dropOff` (7 si en chute), puis
    /// `getSpread` et `spreadTo` pour chaque direction retenue.
    fn spread_to_sides(&mut self, pos: Pos, kind: FluidKind, state: u16) {
        let mut amount = state_amount(state) as i32 - kind.drop_off_in(self.ultra_warm()) as i32;
        if state_is_falling(state) {
            amount = 7;
        }
        if amount <= 0 {
            return;
        }
        let spreads = self.get_spread(pos, kind);
        for &(d, fluid_state) in spreads.as_slice() {
            let dir = (d.0, 0, d.1);
            let target = add(pos, dir);
            let target_state = self.state_at(target);
            let incoming = fluid_of_state(fluid_state);
            let incoming_source = incoming.is_some() && state_is_source(fluid_state);
            if self.can_spread_to(target, target_state, incoming, dir, incoming_source) {
                self.spread_to(target, false, kind, fluid_state);
            }
        }
    }

    /// `FlowingFluid.spreadTo` (+ override `LavaFluid`) : pose le fluide, ou
    /// **pierre** si la lave tombe sur un bloc liquide d'eau.
    ///
    /// `LiquidBlockContainer.placeLiquid` (`SimpleWaterloggedBlock`) : un bloc
    /// waterloggable encore sec **accueille** la source d'eau (il n'est pas
    /// remplacé) et planifie un tick d'eau.
    fn spread_to(&mut self, pos: Pos, down: bool, kind: FluidKind, fluid_state: u16) {
        if down && kind == FluidKind::Lava {
            let target = self.state_at(pos);
            if fluid_of_state_or_waterlogged(target) == Some(FluidKind::Water) {
                // `LavaFluid.spreadTo` : seule une **source de lave** tombant
                // sur un bloc **liquide** d'eau produit de la pierre ; sinon
                // `fizz` sans rien poser.
                if is_liquid_state(target) {
                    self.set_state_world(pos.0, pos.1, pos.2, default_state(BLOCK_STONE));
                    self.record_fluid_write(pos);
                }
                // `this.fizz(level, pos)` → `levelEvent(1501, pos, 0)`.
                self.pending_fluid_fizz.push(pos);
                return;
            }
        }
        // `spreadTo` : `block instanceof LiquidBlockContainer` →
        // `placeLiquid(...)` (eau seulement), au lieu de remplacer le bloc.
        let target = self.state_at(pos);
        if kind == FluidKind::Water
            && crate::world::block::waterlog::is_waterloggable(target)
            && crate::world::block::waterlog::waterlogged(target) == Some(false)
            && fluid_of_state(fluid_state) == Some(FluidKind::Water)
            && state_is_source(fluid_state)
        {
            let _ = crate::world::block::waterlog::on_water_placed(self, pos);
            self.record_fluid_write(pos);
            // `SimpleWaterloggedBlock.placeLiquid` : `scheduleTick(water)`.
            self.schedule_fluid_tick(pos, kind, kind.tick_delay_in(self.ultra_warm()));
            return;
        }
        // `FlowingFluid.spreadTo` : `if (!blockstate.isAir()) beforeDestroyingBlock(...)`.
        // Eau → `Block.dropResources` (items au sol, différés à l'app) ;
        // lave → `fizz` (`levelEvent(1501)`).
        if target != BLOCK_AIR {
            match kind {
                FluidKind::Water => self.pending_fluid_drops.push((pos, target)),
                FluidKind::Lava => self.pending_fluid_fizz.push(pos),
            }
        }
        self.set_state_world(pos.0, pos.1, pos.2, fluid_state);
        self.record_fluid_write(pos);
    }

    /// `FlowingFluid.canSpreadTo` : remplaçable + paroi traversable + bloc
    /// pouvant accueillir le fluide.
    fn can_spread_to(
        &self,
        target: Pos,
        target_state: u16,
        incoming: Option<FluidKind>,
        dir: Pos,
        incoming_source: bool,
    ) -> bool {
        can_be_replaced_with(self, target, target_state, incoming, dir.1 < 0)
            && can_pass_through_wall(self, target, dir)
            && can_hold_fluid_state(target_state, incoming, incoming_source)
    }

    /// `FlowingFluid.getNewLiquid` : état du fluide à `pos` d'après son
    /// voisinage (sources infinies comprises).
    fn get_new_liquid(&self, pos: Pos, kind: FluidKind) -> u16 {
        let mut max_amount: u8 = 0;
        let mut sources = 0u32;
        for (dx, dz) in HORIZONTAL {
            let dir = (dx, 0, dz);
            let n = add(pos, dir);
            let nstate = self.state_at(n);
            if fluid_of_state_or_waterlogged(nstate) == Some(kind)
                && can_pass_through_wall(self, n, dir)
            {
                if state_is_source(nstate) {
                    sources += 1;
                }
                max_amount = max_amount.max(state_amount(nstate));
            }
        }

        // Source infinie : 2 sources horizontales + support solide/source
        // dessous. `WaterFluid`/`LavaFluid.canConvertToSource` lisent les
        // règles de jeu `waterSourceConversion` / `lavaSourceConversion`.
        if kind.can_convert_to_source_with(
            self.water_source_conversion,
            self.lava_source_conversion,
        ) && sources >= 2
        {
            let below = add(pos, (0, -1, 0));
            let below_state = self.state_at(below);
            if has_collision(below_state)
                || (fluid_of_state_or_waterlogged(below_state) == Some(kind)
                    && state_is_source(below_state))
            {
                return fluid_source_state(kind);
            }
        }

        // Fluide du dessus → chute (amount 8, falling).
        let above = add(pos, (0, 1, 0));
        let above_state = self.state_at(above);
        if fluid_of_state_or_waterlogged(above_state) == Some(kind)
            && can_pass_through_wall(self, above, (0, 1, 0))
        {
            return fluid_falling_state(kind);
        }

        let level = max_amount as i32 - kind.drop_off_in(self.ultra_warm()) as i32;
        if level <= 0 {
            BLOCK_AIR
        } else {
            fluid_flowing_state(kind, level as u8)
        }
    }

    /// `FlowingFluid.isWaterHole` : le dessous peut recevoir le fluide (paroi
    /// traversable + même fluide ou bloc traversable).
    ///
    /// `incoming`/`incoming_source` sont le type et la source du fluide qui
    /// descend (`FluidState.getType()` de `getNewLiquid`, ou le fluide qui
    /// coule pour `getSpread`/`getSlopeDistance`) : `canHoldFluid` d'un
    /// `SimpleWaterloggedBlock` n'accepte que `Fluids.WATER` (source).
    fn is_water_hole(
        &self,
        pos: Pos,
        kind: FluidKind,
        incoming: Option<FluidKind>,
        incoming_source: bool,
    ) -> bool {
        let below = add(pos, (0, -1, 0));
        if !can_pass_through_wall(self, below, (0, -1, 0)) {
            return false;
        }
        let below_state = self.state_at(below);
        if fluid_of_state_or_waterlogged(below_state) == Some(kind) {
            return true;
        }
        can_hold_fluid_state(below_state, incoming, incoming_source)
    }

    /// `FlowingFluid.sourceNeighborCount` : sources horizontales de ce type.
    fn source_neighbor_count(&self, pos: Pos, kind: FluidKind) -> u32 {
        HORIZONTAL
            .iter()
            .filter(|(dx, dz)| {
                let n = add(pos, (*dx, 0, *dz));
                let s = self.state_at(n);
                fluid_of_state_or_waterlogged(s) == Some(kind) && state_is_source(s)
            })
            .count() as u32
    }

    /// `FlowingFluid.getSpread` : directions d'étalement et état cible, en ne
    /// gardant que la (les) distance(s) de pente minimale(s).
    ///
    /// Retourne une liste sur la pile (4 directions au plus) : aucune `Vec`
    /// allouée par appel, les courants d'eau/lave étant recalculés à chaque
    /// tick et à chaque étalement.
    fn get_spread(&self, pos: Pos, kind: FluidKind) -> SpreadList {
        let mut best = 1000i32;
        let mut out = SpreadList::new();
        let mut cache = SlopeCache::new();
        for (dx, dz) in HORIZONTAL {
            let dir = (dx, 0, dz);
            let n = add(pos, dir);
            let new_fluid = self.get_new_liquid(n, kind);
            if !self.can_pass_through(n, kind, dir) {
                continue;
            }
            let hole = cache.water_hole(self, n, kind);
            let distance = if hole {
                0
            } else {
                self.get_slope_distance(n, 1, (-dx, -dz), kind, &mut cache)
            };
            if distance < best {
                out.clear();
            }
            if distance <= best {
                out.push(((dx, dz), new_fluid));
                best = distance;
            }
        }
        out
    }

    /// `FlowingFluid.getSlopeDistance` : distance jusqu'au premier « trou
    /// d'eau » (1000 si aucun dans `slopeFindDistance`).
    fn get_slope_distance(
        &self,
        pos: Pos,
        distance: i32,
        skip: (i32, i32),
        kind: FluidKind,
        cache: &mut SlopeCache,
    ) -> i32 {
        let mut best = 1000i32;
        for (dx, dz) in HORIZONTAL {
            if (dx, dz) == skip {
                continue;
            }
            let dir = (dx, 0, dz);
            let n = add(pos, dir);
            if !self.can_pass_through(n, kind, dir) {
                continue;
            }
            if cache.water_hole(self, n, kind) {
                return distance;
            }
            if distance < kind.slope_find_distance_in(self.ultra_warm()) {
                let d = self.get_slope_distance(n, distance + 1, (-dx, -dz), kind, cache);
                if d < best {
                    best = d;
                }
            }
        }
        best
    }

    /// `FlowingFluid.canPassThrough` : cible non-source, paroi traversable et
    /// bloc pouvant accueillir le fluide.
    fn can_pass_through(&self, target: Pos, kind: FluidKind, dir: Pos) -> bool {
        let state = self.state_at(target);
        if fluid_of_state_or_waterlogged(state) == Some(kind) && state_is_source(state) {
            return false; // isSourceBlockOfThisType
        }
        // `getFlowing()` (fluide qui coule) n'est pas `Fluids.WATER`.
        can_pass_through_wall(self, target, dir)
            && can_hold_fluid_state(state, Some(kind), false)
    }
}

/// Liste sur pile des directions d'étalement retenues par `getSpread`
/// (4 directions horizontales au plus).
struct SpreadList {
    entries: [((i32, i32), u16); 4],
    len: usize,
}

impl SpreadList {
    fn new() -> Self {
        Self {
            entries: [((0, 0), 0); 4],
            len: 0,
        }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn push(&mut self, entry: ((i32, i32), u16)) {
        if self.len < self.entries.len() {
            self.entries[self.len] = entry;
            self.len += 1;
        }
    }

    fn as_slice(&self) -> &[((i32, i32), u16)] {
        &self.entries[..self.len]
    }
}

/// Cache de `getSpread` : « trous d'eau » par colonne (x, z). Table ouverte
/// sur pile (256 cases, hachage multiplicatif + sondage linéaire) : l'ancien
/// `HashMap` était alloué à chaque appel de `spreadToSides`, alors que
/// l'exploration de pente ne consulte que quelques dizaines de colonnes. En
/// cas de table pleine, le résultat est recalculé sans être mémorisé (mêmes
/// valeurs).
const SLOPE_CACHE_CAP: usize = 256;

struct SlopeCache {
    entries: [Option<((i32, i32), bool)>; SLOPE_CACHE_CAP],
    len: usize,
}

impl SlopeCache {
    fn new() -> Self {
        Self {
            entries: [None; SLOPE_CACHE_CAP],
            len: 0,
        }
    }

    #[inline]
    fn hash_key(x: i32, z: i32) -> usize {
        let key = ((x as u32 as u64) << 32) | (z as u32 as u64);
        (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - 8)) as usize % SLOPE_CACHE_CAP
    }

    fn water_hole(&mut self, world: &World, pos: Pos, kind: FluidKind) -> bool {
        let key = (pos.0, pos.2);
        let mut slot = Self::hash_key(key.0, key.1);
        loop {
            match self.entries[slot] {
                Some((k, hole)) if k == key => return hole,
                Some(_) => {
                    slot = (slot + 1) % SLOPE_CACHE_CAP;
                }
                None => break,
            }
        }
        // `getSpread`/`getSlopeDistance` passent `this.getFlowing()` (jamais une
        // source) à `isWaterHole`.
        let hole = world.is_water_hole(pos, kind, Some(kind), false);
        if self.len < SLOPE_CACHE_CAP {
            self.entries[slot] = Some((key, hole));
            self.len += 1;
        }
        hole
    }
}

/// Vanilla `FluidState.canBeReplacedWith` : le fluide **entrant** peut-il
/// remplacer celui de la cible ?
///
/// - cible vide (`EmptyFluid`) : toujours ;
/// - cible eau (bloc liquide **ou waterloggé**) : seulement par le haut et par
///   un fluide non-eau (lave) ;
/// - cible lave : par l'eau, si la lave est assez haute (`MIN_LEVEL_CUTOFF`).
fn can_be_replaced_with(
    world: &World,
    pos: Pos,
    target_state: u16,
    incoming: Option<FluidKind>,
    down: bool,
) -> bool {
    match fluid_of_state_or_waterlogged(target_state) {
        None => true,
        Some(FluidKind::Water) => down && incoming != Some(FluidKind::Water),
        Some(FluidKind::Lava) => {
            fluid_height(world, pos, FluidKind::Lava) >= LAVA_MIN_LEVEL_CUTOFF
                && incoming == Some(FluidKind::Water)
        }
    }
}

/// Vanilla `FlowingFluid.canPassThroughWall` : la face de collision de la
/// cible ne doit pas être entièrement occultée.
///
/// Approximation documentée : la forme de collision **de la cible** est
/// comparée à la face partagée (les deux formes ne sont pas fusionnées). Un
/// bloc plein (toutes les faces couvertes) bloque ; une forme partielle qui
/// n'atteint pas la face (dalle, escalier, barrière, bloc waterloggé) laisse
/// passer. `dir` est la direction **source → cible**.
fn can_pass_through_wall(world: &World, pos: Pos, dir: Pos) -> bool {
    let state = world.state_at(pos);
    // Les états waterloggés portent une source d'eau : leur forme partielle ne
    // doit pas être traitée comme un mur plein (le fluide est « dans » le bloc).
    if is_waterlogged(state) {
        let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
        return !collision_covers_face(boxes, (-dir.0, -dir.1, -dir.2));
    }
    !has_collision(state)
}

/// Vrai si une boîte de collision couvre entièrement la face `face` (normale
/// `face`, plan à 0 ou 1 selon son signe) de la cellule.
pub(crate) fn collision_covers_face(boxes: &[[f32; 6]], face: Pos) -> bool {
    const EPS: f32 = 1e-4;
    let full = |a: f32, b: f32| a <= EPS && b >= 1.0 - EPS;
    boxes.iter().any(|b| {
        let (min_x, min_y, min_z, max_x, max_y, max_z) = (b[0], b[1], b[2], b[3], b[4], b[5]);
        if face.0 > 0 {
            max_x >= 1.0 - EPS && full(min_y, max_y) && full(min_z, max_z)
        } else if face.0 < 0 {
            min_x <= EPS && full(min_y, max_y) && full(min_z, max_z)
        } else if face.1 > 0 {
            max_y >= 1.0 - EPS && full(min_x, max_x) && full(min_z, max_z)
        } else if face.1 < 0 {
            min_y <= EPS && full(min_x, max_x) && full(min_z, max_z)
        } else if face.2 > 0 {
            max_z >= 1.0 - EPS && full(min_x, max_x) && full(min_y, max_y)
        } else {
            min_z <= EPS && full(min_x, max_x) && full(min_y, max_y)
        }
    })
}

/// Le bloc (état) a-t-il une collision (`BlockState.blocksMotion`) ?
fn has_collision(state: u16) -> bool {
    !crate::physics::collision::block_collision_boxes_for_state(state).is_empty()
}

/// Vanilla `FlowingFluid.canHoldFluid` : le bloc peut accueillir un fluide.
///
/// - `LiquidBlockContainer` (`SimpleWaterloggedBlock`) : `canPlaceLiquid` —
///   seule une **source d'eau** (`Fluids.WATER`) est acceptée ; les blocs
///   waterloggables sont donc exclus pour la lave et pour l'eau qui coule ;
/// - sinon : pas de collision, plus les exclusions Vanilla sans collision
///   (échelles, cannes à sucre, panneaux, portails…).
fn can_hold_fluid_state_raw(state: u16, incoming: Option<FluidKind>, incoming_source: bool) -> bool {
    if has_waterlogged_property(state) {
        return incoming == Some(FluidKind::Water) && incoming_source;
    }
    if has_collision(state) {
        return false;
    }
    let name = crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
    !matches!(
        name,
        "ladder"
            | "sugar_cane"
            | "bubble_column"
            | "nether_portal"
            | "end_portal"
            | "end_gateway"
            | "structure_void"
    )
}

/// Drapeaux précalculés de `canHoldFluid` par état (`u8`) : waterloggable,
/// collidable, exclu sans collision. Le tick des fluides interroge chaque
/// voisin à chaque diffusion ; rejouer `property("waterlogged")`,
/// `block_collision_boxes_for_state` et le matching de nom coûtait cher.
const HOLD_WATERLOGGED: u8 = 1 << 0;
const HOLD_COLLISION: u8 = 1 << 1;
const HOLD_EXCLUDED: u8 = 1 << 2;

static FLUID_HOLD_TABLE: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();

#[inline]
fn fluid_hold_table() -> Option<&'static [u8]> {
    if let Some(table) = FLUID_HOLD_TABLE.get() {
        return Some(table.as_ref());
    }
    let count = crate::world::block::state_count();
    if count == 0 || !crate::world::block::is_installed() {
        return None;
    }
    let table = FLUID_HOLD_TABLE.get_or_init(|| {
        (0..count)
            .map(|s| {
                let state = s as u16;
                let mut flags = 0u8;
                if has_waterlogged_property(state) {
                    flags |= HOLD_WATERLOGGED;
                }
                if has_collision(state) {
                    flags |= HOLD_COLLISION;
                }
                let name = crate::minecraft_data::block_name(
                    crate::world::block::block_of_state(state),
                );
                if matches!(
                    name,
                    "ladder"
                        | "sugar_cane"
                        | "bubble_column"
                        | "nether_portal"
                        | "end_portal"
                        | "end_gateway"
                        | "structure_void"
                ) {
                    flags |= HOLD_EXCLUDED;
                }
                flags
            })
            .collect::<Box<[u8]>>()
    });
    Some(table.as_ref())
}

#[inline]
fn can_hold_fluid_state(state: u16, incoming: Option<FluidKind>, incoming_source: bool) -> bool {
    if let Some(table) = fluid_hold_table() {
        if let Some(&flags) = table.get(state as usize) {
            if flags & HOLD_WATERLOGGED != 0 {
                return incoming == Some(FluidKind::Water) && incoming_source;
            }
            if flags & HOLD_COLLISION != 0 {
                return false;
            }
            return flags & HOLD_EXCLUDED == 0;
        }
    }
    can_hold_fluid_state_raw(state, incoming, incoming_source)
}

/// Vanilla `FlowingFluid.getHeight` : hauteur visible d'un fluide à `pos`
/// (1.0 si le même fluide est au-dessus, sinon hauteur propre).
fn fluid_height(world: &World, pos: Pos, kind: FluidKind) -> f32 {
    let state = world.state_at(pos);
    if fluid_of_state_or_waterlogged(state) != Some(kind) {
        return 0.0;
    }
    if fluid_of_state_or_waterlogged(world.state_at(add(pos, (0, 1, 0)))) == Some(kind) {
        1.0
    } else {
        fluid_own_height_or_waterlogged(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::BLOCK_DIRT;
    use crate::world::fluid::{fluid_source_state, fluid_state};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Monde plat : sol de pierre à y=299 sur tout le chunk (0, 0).
    fn flat_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world.get_or_create_chunk(0, 0);
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    fn run(world: &mut World, ticks: usize) {
        for _ in 0..ticks {
            world.tick_fluids();
        }
    }

    /// `level` du fluide à `pos` (`None` si ce n'est pas un fluide).
    fn level_at(world: &World, pos: Pos) -> Option<u8> {
        let state = world.get_state_world(pos.0, pos.1, pos.2);
        fluid_of_state(state).map(|_| crate::world::fluid::state_level(state))
    }

    /// Tous les états fluides d'une zone (déterminisme, comparaisons).
    fn fluid_states(world: &World, y0: i32, y1: i32) -> Vec<(Pos, u16)> {
        let mut out = Vec::new();
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                for y in y0..y1 {
                    let s = world.get_state_world(x, y, z);
                    if fluid_of_state(s).is_some() {
                        out.push(((x, y, z), s));
                    }
                }
            }
        }
        out
    }

    /// Une source d'eau se propage sur **7 niveaux** (1..7) puis s'arrête
    /// (décroissance 1 par bloc), dans les 4 directions.
    #[test]
    fn source_eau_propage_7_niveaux() {
        data();
        let mut world = flat_world(1);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        run(&mut world, 200);

        for d in 1..=7i32 {
            assert_eq!(
                level_at(&world, (8 + d, 300, 8)),
                Some(d as u8),
                "est à {d}"
            );
            assert_eq!(
                level_at(&world, (8 - d, 300, 8)),
                Some(d as u8),
                "ouest à {d}"
            );
            assert_eq!(
                level_at(&world, (8, 300, 8 + d)),
                Some(d as u8),
                "sud à {d}"
            );
            assert_eq!(
                level_at(&world, (8, 300, 8 - d)),
                Some(d as u8),
                "nord à {d}"
            );
        }
        // Distance 8 : plus rien (amount 1 - dropOff 1 = 0).
        assert_eq!(level_at(&world, (8 + 8, 300, 8)), None);
        assert_eq!(level_at(&world, (8, 300, 8 - 8)), None);
        // La source reste une source (pas de conversion : une seule source).
        assert_eq!(level_at(&world, (8, 300, 8)), Some(0));
    }

    /// La lave est **plus lente** (30 ticks) et décroît de 2 par bloc :
    /// niveaux 2, 4, 6.
    #[test]
    fn lave_plus_lente_et_niveaux_pairs() {
        data();
        let mut world = flat_world(2);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));

        run(&mut world, 29);
        assert_eq!(
            level_at(&world, (9, 300, 8)),
            None,
            "lave : rien avant 30 ticks"
        );
        run(&mut world, 1);
        assert_eq!(
            level_at(&world, (9, 300, 8)),
            Some(2),
            "lave : niveau 2 à 30 ticks"
        );

        run(&mut world, 200);
        assert_eq!(level_at(&world, (10, 300, 8)), Some(4));
        assert_eq!(level_at(&world, (11, 300, 8)), Some(6));
        assert_eq!(
            level_at(&world, (12, 300, 8)),
            None,
            "amount 2 - dropOff 2 = 0"
        );
    }

    /// **Descente prioritaire** : un trou sous la source se remplit avant tout
    /// étalement horizontal (Vanilla `spread` : `canSpreadTo(DOWN)` d'abord).
    #[test]
    fn descente_prioritaire() {
        data();
        let mut world = World::with_seed(3);
        world.get_or_create_chunk(0, 0);
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_block_world(x, 298, z, BLOCK_STONE);
                // Sol à y=299 percé sous la source.
                if (x, z) != (8, 8) {
                    world.set_block_world(x, 299, z, BLOCK_STONE);
                }
            }
        }
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));

        // 1er tick de la source (t=5) : elle tombe, sans s'étaler.
        run(&mut world, 5);
        assert_eq!(
            level_at(&world, (8, 299, 8)),
            Some(8),
            "le trou est rempli (chute)"
        );
        assert_eq!(
            level_at(&world, (9, 300, 8)),
            None,
            "pas d'étalement au 1er tick"
        );

        // Ensuite le côté s'étale (descente impossible : le dessous est de l'eau).
        run(&mut world, 30);
        assert_eq!(
            level_at(&world, (9, 300, 8)),
            Some(1),
            "étalement après la descente"
        );
    }

    /// **Lave ultra-chaude (Nether)** : `getTickDelay` 10 (au lieu de 30) et
    /// décroissance 1 (au lieu de 2) — `LavaFluid` selon `ultraWarm()`.
    #[test]
    fn lave_ultrachaude_nether() {
        data();
        let mut world =
            World::with_seed_and_dimension(7, crate::world::gen::dimension::Dimension::Nether);
        world.get_or_create_chunk(0, 0);
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_block_world(x, 99, z, BLOCK_STONE);
            }
        }
        // Dégage la zone de test (la worldgen du Nether peut y poser de la
        // netherrack/lave qui bloquerait l'étalement horizontal).
        for x in 7..=15 {
            for z in 7..=9 {
                for y in 100..=102 {
                    world.set_block_world(x, y, z, crate::world::chunk::BLOCK_AIR);
                }
            }
        }
        world.set_state_world(8, 100, 8, fluid_source_state(FluidKind::Lava));
        run(&mut world, 9);
        assert_eq!(
            level_at(&world, (9, 100, 8)),
            None,
            "lave du Nether : rien avant 10 ticks"
        );
        run(&mut world, 1);
        assert_eq!(
            level_at(&world, (9, 100, 8)),
            Some(1),
            "lave du Nether : décroissance 1 (niveau 1 à 10 ticks)"
        );
    }

    /// **Source infinie** : 2 sources horizontales + bloc solide dessous →
    /// nouvelle source (Vanilla `getNewLiquid`, règle `waterSourceConversion`).
    #[test]
    fn source_infinie() {
        data();
        let mut world = flat_world(4);
        world.set_state_world(7, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(9, 300, 8, fluid_source_state(FluidKind::Water));
        run(&mut world, 60);
        assert_eq!(
            level_at(&world, (8, 300, 8)),
            Some(0),
            "le milieu devient source"
        );

        // La lave ne se convertit pas en source (règle de jeu par défaut).
        let mut lava_world = flat_world(5);
        lava_world.set_state_world(7, 300, 8, fluid_source_state(FluidKind::Lava));
        lava_world.set_state_world(9, 300, 8, fluid_source_state(FluidKind::Lava));
        run(&mut lava_world, 200);
        assert_ne!(
            level_at(&lava_world, (8, 300, 8)),
            Some(0),
            "pas de source de lave"
        );
    }

    /// Règles de jeu `waterSourceConversion` / `lavaSourceConversion` :
    /// désactiver l'eau empêche les sources infinies d'eau ; activer la lave
    /// autorise les sources infinies de lave (2 sources + support solide).
    #[test]
    fn regles_conversion_source_eau_et_lave() {
        data();
        let mut water = flat_world(41);
        water.water_source_conversion = false;
        water.set_state_world(7, 300, 8, fluid_source_state(FluidKind::Water));
        water.set_state_world(9, 300, 8, fluid_source_state(FluidKind::Water));
        run(&mut water, 60);
        assert_eq!(
            level_at(&water, (8, 300, 8)),
            Some(1),
            "waterSourceConversion=false : le milieu reste un écoulement niveau 1"
        );

        let mut lava = flat_world(42);
        lava.lava_source_conversion = true;
        lava.set_state_world(7, 300, 8, fluid_source_state(FluidKind::Lava));
        lava.set_state_world(9, 300, 8, fluid_source_state(FluidKind::Lava));
        run(&mut lava, 200);
        assert_eq!(
            level_at(&lava, (8, 300, 8)),
            Some(0),
            "lavaSourceConversion=true : le milieu devient source de lave"
        );
        assert_eq!(
            FluidKind::Water.can_convert_to_source_with(false, true),
            false
        );
        assert_eq!(
            FluidKind::Lava.can_convert_to_source_with(false, true),
            true
        );
    }

    /// **Mélanges eau/lave** : eau sur lave → obsidienne (source) ou
    /// cobblestone (lave qui coule) ; lave qui tombe sur l'eau → pierre.
    #[test]
    fn melanges_eau_lave() {
        data();
        // Eau posée à côté d'une source de lave → obsidienne.
        let mut world = flat_world(6);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        world.set_state_world(9, 300, 8, fluid_source_state(FluidKind::Water));
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_OBSIDIAN,
            "eau + lave source → obsidienne"
        );

        // Eau posée à côté de lave qui coule → cobblestone.
        let mut world = flat_world(7);
        world.set_state_world(4, 300, 8, fluid_state(FluidKind::Lava, 4));
        world.set_state_world(5, 300, 8, fluid_source_state(FluidKind::Water));
        assert_eq!(
            world.get_block_world(4, 300, 8),
            BLOCK_COBBLESTONE,
            "eau + lave qui coule → cobblestone"
        );

        // Lave qui tombe sur l'eau → pierre (LavaFluid.spreadTo).
        let mut world = flat_world(8);
        world.set_state_world(12, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(12, 301, 8, fluid_source_state(FluidKind::Lava));
        run(&mut world, 40);
        assert_eq!(
            world.get_block_world(12, 300, 8),
            BLOCK_STONE,
            "lave sur eau → pierre"
        );
        assert_ne!(
            world.get_block_world(12, 301, 8),
            BLOCK_STONE,
            "la lave n'est pas consommée"
        );
    }

    /// Casser le bloc sous une source déclenche l'écoulement (tick planifié
    /// par `on_neighbor_changed` lors de l'édition).
    #[test]
    fn edition_declenche_ecoulement() {
        data();
        let mut world = flat_world(9);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        run(&mut world, 40);
        assert_eq!(level_at(&world, (8, 300, 8)), Some(0));

        // Casse le sol sous la source → l'eau doit couler dans le trou.
        world.set_block_world(8, 299, 8, BLOCK_AIR);
        run(&mut world, 10);
        assert_eq!(level_at(&world, (8, 299, 8)), Some(8), "chute dans le trou");

        // Repose un bloc sous une source : plus d'écoulement vers le bas.
        let mut world = flat_world(10);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_block_world(8, 300, 8, BLOCK_DIRT); // remplace l'eau
        run(&mut world, 20);
        assert_eq!(
            level_at(&world, (8, 300, 8)),
            None,
            "l'eau remplacée ne revient pas"
        );
    }

    /// Les ticks sont dédupliqués tant qu'ils sont en attente, et les écritures
    /// de la simulation renvoient les chunks touchés (re-maillage).
    #[test]
    fn ticks_dedupliques_et_chunks_touches() {
        data();
        let mut world = flat_world(11);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        // 3 planifications identiques → un seul tick en file (file unifiée).
        world.schedule_fluid_tick((8, 300, 8), FluidKind::Water, 5);
        world.schedule_fluid_tick((8, 300, 8), FluidKind::Water, 5);
        assert_eq!(world.ticks.len(), 1, "déduplication (position, fluide)");

        // Le tick de la source étale : le chunk touché est renvoyé.
        run(&mut world, 4);
        let touched = world.tick_fluids();
        assert_eq!(touched, vec![(0, 0)], "le chunk édité est renvoyé");
        assert_eq!(level_at(&world, (9, 300, 8)), Some(1), "la source a étalé");
    }

    /// Retirer la source **assèche** l'écoulement : chaque niveau se recalcule
    /// (`getNewLiquid`) et vide en cascade jusqu'au bout.
    #[test]
    fn assechement_apres_retrait_de_la_source() {
        data();
        let mut world = World::with_seed(14);
        world.get_or_create_chunk(0, 0);
        // Tranchée fermée vers l'ouest (mur en x=7, bout en x=17, murs nord/sud,
        // sol continu) : l'eau ne peut s'écouler que vers l'est.
        for x in 7..=18 {
            world.set_block_world(x, 299, 8, BLOCK_STONE);
            world.set_block_world(x, 300, 7, BLOCK_STONE);
            world.set_block_world(x, 300, 9, BLOCK_STONE);
        }
        world.set_block_world(7, 300, 8, BLOCK_STONE);
        world.set_block_world(17, 300, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        run(&mut world, 200);

        for d in 1..=7i32 {
            assert_eq!(
                level_at(&world, (8 + d, 300, 8)),
                Some(d as u8),
                "niveau {d}"
            );
        }
        assert_eq!(
            level_at(&world, (16, 300, 8)),
            None,
            "bout de la tranchée sec"
        );

        // Retire la source : tout doit s'assécher.
        world.set_block_world(8, 300, 8, BLOCK_STONE);
        run(&mut world, 400);
        for x in 8..=16 {
            assert_eq!(
                level_at(&world, (x, 300, 8)),
                None,
                "l'eau doit s'assécher en x={x}"
            );
        }
    }

    /// Table dense `canHoldFluid` : équivalence exhaustive avec le calcul
    /// direct pour tous les états et les combinaisons fluide/source.
    #[test]
    fn table_dense_can_hold_fluid_equivalente() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 0, "registre d'états installé");
        let incoming_cases = [
            (None, false),
            (Some(FluidKind::Water), false),
            (Some(FluidKind::Water), true),
            (Some(FluidKind::Lava), false),
            (Some(FluidKind::Lava), true),
        ];
        for raw in 0..count as u32 {
            let state = raw as u16;
            for &(incoming, source) in &incoming_cases {
                assert_eq!(
                    can_hold_fluid_state(state, incoming, source),
                    can_hold_fluid_state_raw(state, incoming, source),
                    "canHoldFluid état {state}, {incoming:?}, source={source}"
                );
            }
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 1 000 000 d'appels à
    /// `can_hold_fluid_state` (table dense contre calcul direct).
    /// `cargo test --bin minecraft_rs --profile test bench_can_hold_fluid -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_can_hold_fluid() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 0);
        let states: Vec<u16> = (0..count).map(|s| s as u16).collect();
        let n = 1_000_000usize;
        let _ = can_hold_fluid_state(0, Some(FluidKind::Water), true);
        let mut best_dense = std::time::Duration::MAX;
        let mut best_raw = std::time::Duration::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..n {
                let s = states[i % states.len()];
                if can_hold_fluid_state(s, Some(FluidKind::Water), false) {
                    acc += 1;
                }
            }
            std::hint::black_box(acc);
            best_dense = best_dense.min(t.elapsed());
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..n {
                let s = states[i % states.len()];
                if can_hold_fluid_state_raw(s, Some(FluidKind::Water), false) {
                    acc += 1;
                }
            }
            std::hint::black_box(acc);
            best_raw = best_raw.min(t.elapsed());
        }
        eprintln!(
            "[CAN-HOLD-FLUID] {n} appels : direct {:.3} ms, dense {:.3} ms, gain ×{:.2}",
            best_raw.as_secs_f64() * 1000.0,
            best_dense.as_secs_f64() * 1000.0,
            best_raw.as_secs_f64() / best_dense.as_secs_f64().max(1e-9)
        );
    }

    /// État waterloggé d'une trappe (source d'eau Vanilla
    /// `SimpleWaterloggedBlock.getFluidState`).
    fn wet_trapdoor() -> u16 {
        let trapdoor = crate::minecraft_data::id_by_name("oak_trapdoor").unwrap();
        crate::world::block::state_with(trapdoor, &[("waterlogged", "true")]).unwrap()
    }

    fn trapdoor_block() -> u16 {
        crate::minecraft_data::id_by_name("oak_trapdoor").unwrap()
    }

    /// **Source waterloggée** : un bloc `waterlogged=true` se comporte comme
    /// une source d'eau (`FlowingFluid.spread`) : il étale aux 4 voisins
    /// (niveau 1, décroissance 1) sans être remplacé.
    #[test]
    fn source_waterloggee_propage() {
        data();
        let mut world = flat_world(31);
        world.set_state_world(8, 300, 8, wet_trapdoor());
        run(&mut world, 80);

        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            assert_eq!(
                level_at(&world, (8 + dx, 300, 8 + dz)),
                Some(1),
                "l'eau doit s'écouler en ({dx}, {dz})"
            );
        }
        // Le bloc hôte n'est pas remplacé et reste waterloggé.
        let host = world.get_state_world(8, 300, 8);
        assert_eq!(crate::world::block::block_of_state(host), trapdoor_block());
        assert_eq!(crate::world::fluid::is_waterlogged(host), true);

        // Propagation complète comme une source normale (7 niveaux).
        for d in 1..=7i32 {
            assert_eq!(
                level_at(&world, (8 + d, 300, 8)),
                Some(d as u8),
                "niveau {d} à l'est"
            );
        }
        assert_eq!(level_at(&world, (16, 300, 8)), None, "distance 8 : sec");
    }

    /// **Non-régression** : un bloc waterloggable **sec** (`waterlogged=false`)
    /// ne crée aucune eau (il ne compte pas comme source).
    #[test]
    fn bloc_waterloggable_sec_ne_propage_pas() {
        data();
        let mut world = flat_world(32);
        let dry = crate::world::block::state_with(trapdoor_block(), &[("waterlogged", "false")])
            .unwrap();
        world.set_state_world(8, 300, 8, dry);
        run(&mut world, 80);
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            assert_eq!(
                level_at(&world, (8 + dx, 300, 8 + dz)),
                None,
                "aucune eau en ({dx}, {dz})"
            );
        }
        assert_eq!(
            crate::world::fluid::fluid_of_state_or_waterlogged(world.get_state_world(8, 300, 8)),
            None
        );
    }

    /// **Retrait de l'eau** : `on_water_removed` remet `waterlogged=false` sans
    /// casser le bloc hôte, et l'écoulement s'assèche en cascade.
    #[test]
    fn retrait_eau_waterloggee() {
        data();
        let mut world = flat_world(33);
        world.set_state_world(8, 300, 8, wet_trapdoor());
        run(&mut world, 120);
        assert_eq!(level_at(&world, (9, 300, 8)), Some(1), "eau déjà étalée");

        assert_eq!(
            crate::world::block::waterlog::on_water_removed(&mut world, (8, 300, 8)),
            vec![(0, 0)]
        );
        let host = world.get_state_world(8, 300, 8);
        assert_eq!(crate::world::block::block_of_state(host), trapdoor_block());
        assert_eq!(crate::world::fluid::is_waterlogged(host), false);
        let dry = crate::world::block::state_with(trapdoor_block(), &[("waterlogged", "false")])
            .unwrap();
        assert_eq!(host, dry, "seul waterlogged change");

        run(&mut world, 400);
        for x in 8..=16 {
            assert_eq!(
                level_at(&world, (x, 300, 8)),
                None,
                "l'eau doit s'assécher en x={x}"
            );
        }
    }

    /// **Déterminisme** : deux simulations identiques d'un scénario waterloggé
    /// donnent exactement les mêmes états.
    #[test]
    fn determinisme_waterlog() {
        data();
        let scenario = || -> (Vec<(Pos, u16)>, u16) {
            let mut world = flat_world(34);
            world.set_state_world(8, 300, 8, wet_trapdoor());
            world.set_state_world(3, 300, 12, fluid_source_state(FluidKind::Lava));
            run(&mut world, 300);
            (fluid_states(&world, 298, 306), world.get_state_world(8, 300, 8))
        };
        let a = scenario();
        let b = scenario();
        assert!(!a.0.is_empty(), "le scénario doit produire des fluides");
        assert_eq!(a, b, "deux simulations identiques → mêmes états");
    }

    /// **Déterminisme** : deux mondes identiques (même graine) produisent
    /// exactement les mêmes états après simulation.
    #[test]
    fn determinisme_de_la_simulation() {        data();
        let scenario = |seed: u32| -> Vec<(Pos, u16)> {
            let mut world = flat_world(seed);
            world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
            world.set_state_world(3, 300, 12, fluid_source_state(FluidKind::Lava));
            world.set_block_world(2, 299, 12, BLOCK_AIR);
            run(&mut world, 300);
            fluid_states(&world, 298, 306)
        };
        let a = scenario(42);
        let b = scenario(42);
        assert!(!a.is_empty(), "le scénario doit produire des fluides");
        assert_eq!(a, b, "même graine → même simulation");
    }

    /// Une position hors chunk chargé ne peut pas recevoir de tick planifié.
    #[test]
    fn pas_de_tick_hors_chunk_charge() {
        data();
        let mut world = flat_world(12);
        world.schedule_fluid_tick((100, 300, 100), FluidKind::Water, 5);
        assert!(world.ticks.is_empty(), "chunk (6, 6) non chargé");
        assert!(world.tick_fluids().is_empty());
    }

    /// `WaterFluid.beforeDestroyingBlock` : l'eau qui remplace un bloc
    /// remplaçable (ici une torche, sans collision) le **drop** (file différée
    /// pour l'app, équivalent `Block.dropResources`).
    #[test]
    fn eau_detruit_et_drop_le_bloc() {
        data();
        let torch = crate::minecraft_data::id_by_name("torch").expect("torch");
        let mut world = flat_world(50);
        world.set_state_world(9, 300, 8, default_state(torch));
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        run(&mut world, 40);

        assert_eq!(
            level_at(&world, (9, 300, 8)),
            Some(1),
            "l'eau a remplacé la torche"
        );
        let drops = world.take_fluid_drops();
        assert!(
            drops.iter().any(|(pos, state)| *pos == (9, 300, 8)
                && crate::world::block::block_of_state(*state) == torch),
            "torche droppée : {drops:?}"
        );
        // La file est vidée par le drain.
        assert!(world.take_fluid_drops().is_empty());
    }

    /// `LavaFluid.beforeDestroyingBlock` : la lave qui détruit un bloc émet
    /// `levelEvent(1501)` (`fizz`), sans drop.
    #[test]
    fn lave_detruit_et_fizz() {
        data();
        let torch = crate::minecraft_data::id_by_name("torch").expect("torch");
        let mut world = flat_world(51);
        world.set_state_world(9, 300, 8, default_state(torch));
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        run(&mut world, 80);

        assert_eq!(
            level_at(&world, (9, 300, 8)),
            Some(2),
            "la lave a remplacé la torche (niveau 2)"
        );
        let fizz = world.take_fluid_fizz();
        assert!(
            fizz.iter().any(|p| *p == (9, 300, 8)),
            "fizz à la position détruite : {fizz:?}"
        );
        assert!(world.take_fluid_drops().is_empty(), "la lave ne drop pas");
    }

    /// `doFireTick=false` : pas de fizz/allumage par la lave (le tick aléatoire
    /// de la lave est court-circuité, Vanilla `LavaFluid.randomTick`).
    #[test]
    fn lave_sans_dofiretick_n_allume_pas() {
        data();
        let mut world = flat_world(52);
        world.do_fire_tick = false;
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        world.set_state_world(9, 300, 8, default_state(crate::world::chunk::BLOCK_OAK_PLANKS));
        let mut rng = 0x1234_5678u32;
        for _ in 0..200 {
            assert!(
                crate::world::block::fire::random_tick_lava(&mut world, (8, 300, 8), &mut rng)
                    .is_empty(),
                "aucun feu sans doFireTick"
            );
        }
    }

    /// Les notifications de voisinage et la cascade de conversions
    /// réutilisent les tampons de travail du monde : après le premier passage,
    /// leurs capacités restent stables (aucune réallocation par édition).
    #[test]
    fn notifications_reutilisent_les_tampons_de_travail() {
        data();
        let mut world = flat_world(61);
        world.set_state_world(7, 300, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(9, 300, 8, fluid_source_state(FluidKind::Lava));
        let _ = world.flush_neighbor_updates();
        assert!(world.fluid_update_queue.capacity() >= 7, "file amorcée");
        assert!(world.fluid_update_visited.capacity() >= 1, "visité amorcé");
        // Une première passe d'éditions dimensionne les tampons pour la
        // cascade ; les passes suivantes identiques ne doivent plus allouer.
        for i in 0..5 {
            world.set_state_world(6 + i % 5, 300, 8, fluid_source_state(FluidKind::Water));
            let _ = world.flush_neighbor_updates();
        }
        let q_cap = world.fluid_update_queue.capacity();
        let v_cap = world.fluid_update_visited.capacity();
        for i in 0..10 {
            // Conversions et planifications répétées sur la même petite zone.
            world.set_state_world(6 + i % 5, 300, 8, fluid_source_state(FluidKind::Water));
            let _ = world.flush_neighbor_updates();
        }
        assert_eq!(
            world.fluid_update_queue.capacity(),
            q_cap,
            "capacité de la file conservée"
        );
        assert_eq!(
            world.fluid_update_visited.capacity(),
            v_cap,
            "capacité de l'ensemble visité conservée"
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût d'une simulation de
    /// fluides (une source d'eau + une source de lave, 60 ticks avec
    /// `flush_neighbor_updates` puis `tick_fluids` à chaque tick, comme
    /// `World::tick`). Chaque scénario repart d'un monde plat identique ; le
    /// mieux sur 3 passes est affiché.
    ///
    /// `cargo test --bin minecraft_rs --profile test bench_simulation_fluides -- --ignored --nocapture`
    #[test]
    #[ignore = "mesure manuelle"]
    fn bench_simulation_fluides() {
        use std::time::Instant;
        data();
        let scenario = || -> u64 {
            let mut world = flat_world(99);
            world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
            world.set_state_world(3, 300, 12, fluid_source_state(FluidKind::Lava));
            for _ in 0..60 {
                let _ = world.flush_neighbor_updates();
                let _ = world.tick_fluids();
            }
            let mut checksum = 0u64;
            for x in 0..CHUNK_SIZE_X as i32 {
                for z in 0..CHUNK_SIZE_Z as i32 {
                    checksum = checksum.wrapping_mul(31)
                        + world.get_state_world(x, 300, z) as u64;
                }
            }
            checksum
        };
        let expected = scenario();
        let mut best = f64::INFINITY;
        let mut checksum = 0u64;
        for _ in 0..3 {
            let start = Instant::now();
            checksum = scenario();
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(checksum, expected, "déterminisme du scénario");
        println!(
            "[bench_simulation_fluides] {:.3} ms pour 60 ticks (checksum {checksum})",
            best
        );
    }
}
