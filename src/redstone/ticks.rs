// redstone/ticks.rs - File de ticks planifiés du module redstone.
//
// Même philosophie que le tick planifié des fluides (`World::tick_fluids`) :
// une échéance en ticks, dédupliquée par position. `schedule` est appelé par
// `RedstoneWorld::schedule_tick` (l'intégration peut y brancher sa propre
// file) ; la file de **référence** du module est celle-ci, drainée par
// [`super::tick`].
//
// Place dans le **tick unifié** (`world::tick::World::tick`) : la redstone est
// la phase 5 du tick de monde, après les fluides — le monde tient sa propre
// file (`World::redstone_ticks`) et `World::tick` appelle `redstone::tick` sans
// la réécrire. Cette file reste **séparée de la file unifiée des ticks
// planifiés** (`world::tick::TickScheduler` : fluides + blocs) car elle porte
// aussi l'état transitoire du module (sortie analogique des comparateurs,
// historique anti-spam des torches) et sa cascade de voisinage (`super::tick`
// draine `Pending`), cf. `RedstoneTicks`.
//
// Délais Vanilla portés :
//   - torche : 2 ticks (clignotement) + 160 ticks d'anti-spam après 8
//     extinctions en 60 ticks ;
//   - répéteur : `delay * 2` (2 à 8 ticks) ;
//   - comparateur : 2 ticks ;
//   - observateur : 2 ticks (impulsion) ;
//   - piston : 2 ticks d'activation, puis `moving_piston` 2 ticks ;
//   - lampe : 4 ticks à l'extinction ;
//   - bouton : 20 (pierre) / 30 (bois) ticks ;
//   - plaque : 20 (10 pondérées) ticks tant qu'elle est pressée.
//
// ## Priorités (`TickPriority`)
//
// Vanilla ordonne les ticks de blocs par `(triggerTick, priority,
// subTickOrder)`. Le module porte la même règle : échéance, puis priorité
// (plus petite valeur = servie en premier), puis ordre d'insertion stable.
// Priorités utilisées (cf. `DiodeBlock.checkTickOnNeighbor`,
// `PistonBaseBlock.checkIfExtend`, `ObserverBlock`,
// `RedstoneTorchBlock.checkTickOnNeighbor`) :
//
// | Bloc | Priorité | Délai |
// |---|---|---|
// | répéteur/comparateur, allumage | `High` (-1) | 2/4/6/8 (répéteur), 2 |
// | répéteur/comparateur, extinction | `VeryHigh` (-2) | idem |
// | piston, extension | `Normal` (0) | 2 |
// | piston, rétraction | `VeryHigh` (-2) | 2 |
// | observateur | `Normal` (0) | 2 |
// | torche | `Normal` (0) | 2 |
// | mouvement (`moving_piston`) | `Normal` (0) | 2 |
//
// Conséquence testée : à échéance égale, un répéteur qui s'éteint passe avant
// une torche, elle-même avant l'extension d'un piston — l'ordre ne dépend ni
// de l'ordre de pose ni du hasard.
//
// La file porte aussi l'état transitoire du module, équivalent des
// `BlockEntity` Vanilla :
//   - sortie analogique mémorisée des comparateurs (pour détecter les
//     changements et planifier la mise à jour de 2 ticks) ;
//   - historique anti-spam des torches (8 extinctions / 60 ticks) ;
//   - mouvement en cours de chaque `moving_piston` (bloc final, tête ou bloc
//     poussé/tiré, sens, extension/rétraction).
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::{Dir, Pos};
use crate::world::world::PosMap;

/// `TickPriority` Vanilla (1.20.1) : **plus la valeur est petite, plus le tick
/// est servi tôt** à échéance égale. Le module utilise `High`, `VeryHigh` et
/// `Normal` ; l'énumération complète documente l'ordre Vanilla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum TickPriority {
    /// `TickPriority.EXTREMELY_HIGH` (-3).
    ExtremelyHigh = -3,
    /// `TickPriority.VERY_HIGH` (-2) : extinction d'une porte logique,
    /// rétraction de piston.
    VeryHigh = -2,
    /// `TickPriority.HIGH` (-1) : allumage d'une porte logique.
    High = -1,
    /// `TickPriority.NORMAL` (0) : fluides, torches, observateurs, mouvement
    /// de piston.
    #[default]
    Normal = 0,
    /// `TickPriority.LOW` (1).
    Low = 1,
    /// `TickPriority.VERY_LOW` (2).
    VeryLow = 2,
    /// `TickPriority.EXTREMELY_LOW` (3).
    ExtremelyLow = 3,
}

/// Enregistrement transitoire d'un `moving_piston` (équivalent du
/// `PistonMovingBlockEntity` Vanilla, sans `BlockEntity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovingPiston {
    /// État final posé à l'échéance (`air` pour une tête rétractée).
    pub final_state: u16,
    /// Position du piston base (pour invalider une tête orpheline).
    pub piston: Pos,
    /// Vrai si ce `moving_piston` porte la tête (`piston_head`).
    pub head: bool,
    /// Sens du mouvement : `true` = extension, `false` = rétraction.
    pub extending: bool,
    /// Direction du mouvement (identique à `facing` du bloc).
    pub facing: Dir,
    /// Tick du module au moment de la création (`PistonMovingBlockEntity`
    /// naît avec `progress = 0`).
    pub started: u64,
}

impl MovingPiston {
    /// `PistonMovingBlockEntity.progress` au tick `now`.
    ///
    /// Vanilla ajoute `0.5` par tick (`tick` : `f = progress + 0.5F`) ; la
    /// durée du mouvement vaut donc **2 ticks** (`TICKS_TO_EXTEND`). Le
    /// `moving_piston` est résolu à l'échéance : la valeur n'atteint `1.0`
    /// qu'au dernier tick de vie de l'enregistrement.
    pub fn progress(&self, now: u64) -> f32 {
        ((now.saturating_sub(self.started)) as f32 * 0.5).clamp(0.0, 1.0)
    }

    /// `PistonMovingBlockEntity.progressO` au tick `now` : valeur du tick
    /// précédent (`tick` fait `progressO = progress` avant d'ajouter `0.5`).
    pub fn progress_old(&self, now: u64) -> f32 {
        (self.progress(now) - 0.5).max(0.0)
    }
}

/// File de ticks planifiés (une par monde côté intégration).
#[derive(Default)]
pub struct RedstoneTicks {
    /// Tick courant du module.
    now: u64,
    /// Tas min `(échéance, priorité, ordre d'insertion)` → position (clé
    /// inversée par `Reverse`) : même ordre total que l'ancien `BTreeMap`,
    /// services en O(log n) sans parcours d'arbre ni allocations par tick.
    queue: BinaryHeap<Reverse<(u64, TickPriority, u64, Pos)>>,
    /// Position → échéance déjà planifiée (déduplication), à hachage rapide
    /// (`PosMap`, `ChunkHasher`) comme les autres cartes chaudes du monde.
    pending: PosMap<u64>,
    /// Ordre d'insertion monotone (`subTickOrder`).
    seq: u64,
    /// Sortie analogique mémorisée des comparateurs (0 absent).
    comparator_output: PosMap<u8>,
    /// Historique `(position, tick)` des extinctions de torches.
    torch_burnout: Vec<(Pos, u64)>,
    /// `moving_piston` en cours → état final et métadonnées de mouvement.
    moving: PosMap<MovingPiston>,
}

impl RedstoneTicks {
    /// File vide, tick courant 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// Tick courant (compteur de ticks redstone écoulés).
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Planifie `pos` dans `delay` ticks avec la priorité `Normal` (API
    /// historique ; les portes logiques/pistons utilisent
    /// [`RedstoneTicks::schedule_with_priority`]).
    pub fn schedule(&mut self, pos: Pos, delay: u8) -> bool {
        self.schedule_with_priority(pos, delay, TickPriority::Normal)
    }

    /// Planifie `pos` dans `delay` ticks avec `priority`. Renvoie `false` si la
    /// position est déjà planifiée (équivalent `BlockTickScheduler.isTicking`).
    pub fn schedule_with_priority(&mut self, pos: Pos, delay: u8, priority: TickPriority) -> bool {
        if self.pending.contains_key(&pos) {
            return false;
        }
        let due = self.now + u64::from(delay);
        self.seq += 1;
        self.queue
            .push(Reverse((due, priority, self.seq, pos)));
        self.pending.insert(pos, due);
        true
    }

    /// Vrai si `pos` a un tick en attente.
    pub fn is_scheduled(&self, pos: Pos) -> bool {
        self.pending.contains_key(&pos)
    }

    /// Nombre de positions planifiées.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Vrai si aucun tick n'est en attente.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Avance d'un tick et extrait les positions échues, dans l'ordre Vanilla
    /// `(échéance, priorité, ordre d'insertion)`.
    pub(crate) fn take_due(&mut self) -> Vec<Pos> {
        self.now += 1;
        let mut due = Vec::new();
        while let Some(&Reverse((due_tick, _priority, _seq, pos))) = self.queue.peek() {
            if due_tick > self.now {
                break;
            }
            self.queue.pop();
            self.pending.remove(&pos);
            due.push(pos);
        }
        due
    }

    /// Mémorise le mouvement d'un `moving_piston` à `pos`.
    pub(crate) fn set_moving(&mut self, pos: Pos, moving: MovingPiston) {
        self.moving.insert(pos, moving);
    }

    /// Retire et renvoie le mouvement de `pos` (`None` : `moving_piston`
    /// orphelin, par exemple après un rechargement sans `BlockEntity`).
    pub(crate) fn take_moving(&mut self, pos: Pos) -> Option<MovingPiston> {
        self.moving.remove(&pos)
    }

    /// Vrai si un mouvement est en cours à `pos` (diagnostic/tests).
    pub fn is_moving(&self, pos: Pos) -> bool {
        self.moving.contains_key(&pos)
    }

    /// Nombre de `moving_piston` en cours (diagnostic/tests).
    pub fn moving_len(&self) -> usize {
        self.moving.len()
    }

    /// Mouvements en cours, triés par position (rendu déterministe : l'ordre
    /// d'une `HashMap` ne l'est pas).
    pub fn moving_snapshot(&self) -> Vec<(Pos, MovingPiston)> {
        let mut entries: Vec<(Pos, MovingPiston)> =
            self.moving.iter().map(|(pos, moving)| (*pos, *moving)).collect();
        entries.sort_by_key(|(pos, _)| *pos);
        entries
    }

    /// Sortie analogique mémorisée d'un comparateur (0 par défaut).
    pub(crate) fn comparator_output(&self, pos: Pos) -> u8 {
        self.comparator_output.get(&pos).copied().unwrap_or(0)
    }

    /// Mémorise la sortie analogique d'un comparateur.
    pub(crate) fn set_comparator_output(&mut self, pos: Pos, output: u8) {
        if output == 0 {
            self.comparator_output.remove(&pos);
        } else {
            self.comparator_output.insert(pos, output);
        }
    }

    /// Purge les extinctions de torches de plus de 60 ticks (Vanilla
    /// `RedstoneTorchBlock.scheduledTick`).
    pub(crate) fn purge_burnout(&mut self) {
        let now = self.now;
        self.torch_burnout
            .retain(|(_, tick)| now.saturating_sub(*tick) <= 60);
    }

    /// `RedstoneTorchBlock.isBurnedOut` : 8 extinctions de la même torche en
    /// moins de 60 ticks. `add` ajoute l'extinction courante avant de compter.
    pub(crate) fn torch_burned_out(&mut self, pos: Pos, add: bool) -> bool {
        if add {
            self.torch_burnout.push((pos, self.now));
        }
        let count = self.torch_burnout.iter().filter(|(p, _)| *p == pos).count();
        count >= 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_dedupliquee_et_echeances() {
        let mut ticks = RedstoneTicks::new();
        assert!(ticks.is_empty());
        assert!(ticks.schedule((0, 0, 0), 2));
        assert!(!ticks.schedule((0, 0, 0), 5), "déjà planifié");
        assert!(ticks.is_scheduled((0, 0, 0)));
        assert_eq!(ticks.len(), 1);

        // Tick 1 : rien n'est échu.
        assert!(ticks.take_due().is_empty());
        // Tick 2 : échéance atteinte (2 = 0 + 2).
        assert_eq!(ticks.take_due(), vec![(0, 0, 0)]);
        assert!(!ticks.is_scheduled((0, 0, 0)));
        assert_eq!(ticks.now(), 2);

        // Redéposer la même position est possible après échéance.
        assert!(ticks.schedule((0, 0, 0), 0));
        assert_eq!(ticks.take_due(), vec![(0, 0, 0)]);
    }

    #[test]
    fn anti_spam_torche() {
        let mut ticks = RedstoneTicks::new();
        let pos = (1, 2, 3);
        for _ in 0..7 {
            assert!(!ticks.torch_burned_out(pos, true));
        }
        assert!(ticks.torch_burned_out(pos, true), "8e extinction = brûlée");
        // Après 60 ticks, l'historique est purgé (relit possible).
        for _ in 0..61 {
            ticks.take_due();
        }
        ticks.purge_burnout();
        assert!(!ticks.torch_burned_out(pos, false));
    }

    #[test]
    fn progression_moving_piston_sur_deux_ticks() {
        let moving = MovingPiston {
            final_state: 0,
            piston: (0, 0, 0),
            head: false,
            extending: true,
            facing: Dir::East,
            started: 10,
        };
        // Création : progress = 0, progressO = 0.
        assert_eq!(moving.progress(10), 0.0);
        assert_eq!(moving.progress_old(10), 0.0);
        // Tick suivant : 0,5 courant, 0 précédent (Mth.lerp 0 → 0,5).
        assert_eq!(moving.progress(11), 0.5);
        assert_eq!(moving.progress_old(11), 0.0);
        // Dernier tick : 1,0 courant, 0,5 précédent.
        assert_eq!(moving.progress(12), 1.0);
        assert_eq!(moving.progress_old(12), 0.5);
        // Au-delà, borné à 1.
        assert_eq!(moving.progress(20), 1.0);
        assert_eq!(moving.progress_old(20), 0.5);
    }

    #[test]
    fn snapshot_moving_deterministe() {
        let mut ticks = RedstoneTicks::new();
        for pos in [(2, 0, 0), (0, 0, 1), (1, 2, 3)] {
            ticks.set_moving(
                pos,
                MovingPiston {
                    final_state: 0,
                    piston: (0, 0, 0),
                    head: false,
                    extending: true,
                    facing: Dir::East,
                    started: 0,
                },
            );
        }
        let positions: Vec<Pos> = ticks
            .moving_snapshot()
            .into_iter()
            .map(|(pos, _)| pos)
            .collect();
        assert_eq!(positions, vec![(0, 0, 1), (1, 2, 3), (2, 0, 0)]);
    }
    /// Le tas `BinaryHeap` + `PosMap` conserve exactement l'ordre Vanilla
    /// `(échéance, priorité, ordre d'insertion)` de l'ancien `BTreeMap` :
    /// mêmes services, mêmes départs à égalité d'échéance et de priorité, et
    /// déduplication inchangée.
    #[test]
    fn tas_min_equivaut_a_l_ancien_btreemap() {
        let mut ticks = RedstoneTicks::new();
        let mut model: std::collections::BTreeMap<(u64, TickPriority, u64), Pos> =
            std::collections::BTreeMap::new();
        let mut pending: std::collections::HashMap<Pos, u64> = std::collections::HashMap::new();
        let mut seq = 0u64;
        for i in 0..2_000i32 {
            let pos = (i % 37 - 18, i / 37 - 4, i % 11 - 5);
            let delay = ((i * 7) % 5) as u8;
            let priority = match i % 4 {
                0 => TickPriority::VeryHigh,
                1 => TickPriority::High,
                2 => TickPriority::Normal,
                _ => TickPriority::Low,
            };
            let ok = ticks.schedule_with_priority(pos, delay, priority);
            if !pending.contains_key(&pos) {
                seq += 1;
                let due = ticks.now() + delay as u64;
                model.insert((due, priority, seq), pos);
                pending.insert(pos, due);
                assert!(ok, "nouvelle position planifiée");
            } else {
                assert!(!ok, "doublon refusé");
            }
            // Replanification vraie d'une position déjà échue plus tard.
            if i % 17 == 0 {
                assert!(ticks.is_scheduled(pos));
            }
        }
        assert_eq!(ticks.len(), model.len());
        for _ in 0..=6 {
            let got = ticks.take_due();
            let now = ticks.now();
            let mut want = Vec::new();
            while let Some((&key, &pos)) = model.iter().next() {
                if key.0 > now {
                    break;
                }
                model.remove(&key);
                pending.remove(&pos);
                want.push(pos);
            }
            assert_eq!(got, want, "tick {now}");
        }
        assert_eq!(ticks.len(), 0);
        assert!(model.is_empty());
        assert!(pending.is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 20 000 positions uniques
    /// planifiées avec délais 0..200 et priorités mêlées, puis drainage
    /// complet (200 ticks), ×8 rounds. Compare l'ancien couple
    /// `BTreeMap<(u64, TickPriority, u64), Pos>` + `HashMap<Pos, u64>`
    /// (SipHash) au nouveau tas min `BinaryHeap` + `PosMap`.
    /// `cargo test --bin minecraft_rs --profile test bench_redstone_ticks_scheduler -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_redstone_ticks_scheduler() {
        use std::collections::{BTreeMap, HashMap};
        const N: usize = 20_000;
        const ROUNDS: usize = 8;
        let positions: Vec<Pos> = (0..N)
            .map(|i| ((i % 100) as i32 - 50, (i / 100) as i32 % 20, (i / 2000) as i32 - 5))
            .collect();
        let delays: Vec<u8> = (0..N).map(|i| ((i * 17) % 200) as u8).collect();
        let priorities: Vec<TickPriority> = (0..N)
            .map(|i| match i % 4 {
                0 => TickPriority::VeryHigh,
                1 => TickPriority::High,
                2 => TickPriority::Normal,
                _ => TickPriority::Low,
            })
            .collect();

        let t0 = std::time::Instant::now();
        let mut old_acc = 0usize;
        for _ in 0..ROUNDS {
            let mut queue: BTreeMap<(u64, TickPriority, u64), Pos> = BTreeMap::new();
            let mut pending: HashMap<Pos, u64> = HashMap::new();
            let mut seq = 0u64;
            for i in 0..N {
                let pos = positions[i];
                if pending.contains_key(&pos) {
                    continue;
                }
                seq += 1;
                let due = delays[i] as u64;
                queue.insert((due, priorities[i], seq), pos);
                pending.insert(pos, due);
            }
            for tick in 1..=200u64 {
                let mut due = Vec::new();
                while let Some((&(due_tick, priority, seq), &pos)) = queue.iter().next() {
                    if due_tick > tick {
                        break;
                    }
                    queue.remove(&(due_tick, priority, seq));
                    pending.remove(&pos);
                    due.push(pos);
                }
                old_acc += due.len();
            }
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = std::time::Instant::now();
        let mut new_acc = 0usize;
        for _ in 0..ROUNDS {
            let mut ticks = RedstoneTicks::new();
            for i in 0..N {
                ticks.schedule_with_priority(positions[i], delays[i], priorities[i]);
            }
            for _ in 0..200 {
                new_acc += ticks.take_due().len();
            }
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(old_acc, new_acc);
        println!(
            "[REDSTONE-TICKS] {N} positions × {ROUNDS} rounds : BTreeMap+HashMap {old_ms:.2} ms → BinaryHeap+PosMap {new_ms:.2} ms (×{:.2})",
            old_ms / new_ms.max(1e-6)
        );
    }

}
