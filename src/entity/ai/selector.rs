// entity/ai/selector.rs — `GoalSelector` Vanilla 1.20.1.
//
// Source de vérité :
//   `mcp_reborn/src/main/java/net/minecraft/world/entity/ai/goal/GoalSelector.java`
//
// Portage fidèle de la mécanique :
//   - `availableGoals` est un `LinkedHashSet<WrappedGoal>` Java : ici un `Vec`
//     en **ordre d'insertion** (jamais trié par priorité) ;
//   - `lockedFlags` est un `EnumMap<Goal.Flag, WrappedGoal>` : ici
//     `locked: [Option<usize>; 4]` (index dans `available`), un but actif
//     verrouille chacun de ses drapeaux, ce qui donne l'exclusivité par
//     drapeau et la préemption `canBeReplacedBy` (priorité strictement
//     inférieure + but verrouillant interruptible) ;
//   - `disabledFlags` : `EnumSet` des drapeaux désactivés
//     (`disableControlFlag`/`enableControlFlag`/`setControlFlag`) ;
//   - `tick()` : `goalCleanup` (retire les buts actifs dont un drapeau est
//     désactivé ou dont `canContinueToUse()` est faux → `stop()`), purge des
//     verrous non actifs, puis `goalUpdate` (parcours en ordre d'insertion :
//     buts non actifs, drapeaux autorisés, `canBeReplacedBy` vrai pour tous
//     leurs drapeaux, `canUse()` vrai → `stop()` des buts verrouillant ces
//     drapeaux, pose des verrous, `start()`), puis `tickRunningGoals(true)` ;
//   - `tickRunningGoals(all)` : si `all`, tick tous les buts actifs ; sinon
//     seulement ceux dont `requiresUpdateEveryTick()` est vrai.
//
// Écarts documentés :
//   - `Goal.equals`/`hashCode` Java (identité d'objet des buts) : le `Vec`
//     n'effectue pas de déduplication par égalité (chaque entrée de
//     `addGoal` est un but distinct, comme les instances Java de
//     `registerGoals()`).
//   - `newGoalRate` est conservé (`setNewGoalRate`) mais, comme en 1.20.1,
//     n'est lu par aucune méthode de `GoalSelector`.
//   - `removeGoal`/`removeAllGoals` : Vanilla laisse d'éventuelles entrées de
//     `lockedFlags` pointant vers des buts retirés (nettoyées au tick suivant
//     car le but n'est plus dans `availableGoals`) ; avec des indices, on
//     remappe immédiatement `locked` pour ne jamais désigner un autre but.

use super::goal::{GoalFlags, GoalMeta, WrappedGoal};

/// Callbacks d'exécution d'un but pour un hôte (`Mob` en jeu, hôte de test
/// pour la mécanique du sélecteur).
pub trait GoalRuntime<G: GoalMeta> {
    fn can_use(&mut self, goal: &mut G) -> bool;
    fn can_continue_to_use(&mut self, goal: &mut G) -> bool;
    fn start(&mut self, goal: &mut G);
    fn stop(&mut self, goal: &mut G);
    fn tick(&mut self, goal: &mut G);
}

/// `GoalSelector.java` : sélecteur de buts d'un mob (ou de cibles).
#[derive(Clone, Debug)]
pub struct GoalSelector<G: GoalMeta> {
    /// `availableGoals` (LinkedHashSet Java) en ordre d'insertion.
    pub available: Vec<WrappedGoal<G>>,
    /// `lockedFlags` (EnumMap<Goal.Flag, WrappedGoal>) : par drapeau
    /// (`0=MOVE`, `1=LOOK`, `2=JUMP`, `3=TARGET`), index du but actif qui le
    /// verrouille dans `available`.
    pub locked: [Option<usize>; GoalFlags::COUNT],
    /// `disabledFlags` : drapeaux de contrôle désactivés.
    pub disabled_flags: GoalFlags,
    /// `newGoalRate` (défaut 3, non lu en 1.20.1).
    new_goal_rate: i32,
}

impl<G: GoalMeta> Default for GoalSelector<G> {
    fn default() -> Self {
        Self::new()
    }
}

impl<G: GoalMeta> GoalSelector<G> {
    pub fn new() -> Self {
        Self {
            available: Vec::new(),
            locked: [None; GoalFlags::COUNT],
            disabled_flags: GoalFlags::NONE,
            new_goal_rate: 3,
        }
    }

    /// Construit un sélecteur depuis une suite `(priorité, but)` en
    /// conservant l'ordre d'insertion.
    pub fn from_iter<I: IntoIterator<Item = (i32, G)>>(goals: I) -> Self {
        let mut selector = Self::new();
        for (priority, goal) in goals {
            selector.add_goal(priority, goal);
        }
        selector
    }

    /// `GoalSelector.addGoal(int, Goal)` : ajoute un `WrappedGoal` en fin de
    /// `availableGoals` (ordre d'insertion significatif).
    pub fn add_goal(&mut self, priority: i32, goal: G) {
        self.available.push(WrappedGoal::new(priority, goal));
    }

    /// `GoalSelector.removeAllGoals(Predicate<Goal>)` : retire les buts dont
    /// le prédicat est vrai (sans appeler `stop`, comme Vanilla).
    pub fn remove_all_goals<F: FnMut(&G) -> bool>(&mut self, mut predicate: F) {
        let old = std::mem::take(&mut self.available);
        let old_len = old.len();
        let mut removed = vec![false; old_len];
        let mut old_to_new: Vec<Option<usize>> = vec![None; old_len];
        for (old_index, wrapped) in old.into_iter().enumerate() {
            if predicate(wrapped.get_goal()) {
                removed[old_index] = true;
            } else {
                old_to_new[old_index] = Some(self.available.len());
                self.available.push(wrapped);
            }
        }
        if removed.iter().any(|r| *r) {
            for slot in self.locked.iter_mut() {
                if let Some(old_index) = *slot {
                    *slot = if removed[old_index] {
                        None
                    } else {
                        old_to_new[old_index]
                    };
                }
            }
        }
    }

    /// `GoalSelector.removeGoal(Goal)` : stoppe les buts actifs correspondant
    /// au prédicat puis les retire de `availableGoals`.
    pub fn remove_goal_where<R: GoalRuntime<G>, F: FnMut(&G) -> bool>(
        &mut self,
        mut predicate: F,
        rt: &mut R,
    ) {
        for wrapped in self.available.iter_mut() {
            if wrapped.is_running() && predicate(wrapped.get_goal()) {
                wrapped.stop_with(rt);
            }
        }
        self.remove_all_goals(predicate);
    }

    #[inline]
    pub fn set_new_goal_rate(&mut self, rate: i32) {
        self.new_goal_rate = rate;
    }

    #[inline]
    pub fn new_goal_rate(&self) -> i32 {
        self.new_goal_rate
    }

    /// `goalContainsAnyFlags(wrappedGoal, disabledFlags)`.
    fn goal_contains_any_flags(flags: GoalFlags, disabled: GoalFlags) -> bool {
        flags.intersects(disabled)
    }

    /// `goalCanBeReplacedForAllFlags` : pour chaque drapeau du but candidat,
    /// le but qui le verrouille (ou `NO_GOAL` s'il est libre) doit pouvoir
    /// être remplacé par le candidat (`canBeReplacedBy`).
    fn can_be_replaced_for_all_flags(&self, candidate_index: usize) -> bool {
        let candidate = &self.available[candidate_index];
        for flag in candidate.get_flags().iter() {
            match self.locked[flag.index()] {
                Some(holder_index) => {
                    if !self.available[holder_index].can_be_replaced_by(candidate) {
                        return false;
                    }
                }
                None => {
                    // `NO_GOAL` a la priorité `Integer.MAX_VALUE` et est
                    // interruptible : `canBeReplacedBy(candidate)` vaut
                    // `candidate.priority < MAX_VALUE`.
                    if candidate.get_priority() >= i32::MAX {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `GoalSelector.tick()` : cleanup → purge des verrous → goalUpdate →
    /// tickRunningGoals(true).
    pub fn tick<R: GoalRuntime<G>>(&mut self, rt: &mut R) {
        // ── goalCleanup ─────────────────────────────────────────────────────
        for i in 0..self.available.len() {
            if !self.available[i].is_running() {
                continue;
            }
            let flags = self.available[i].get_flags();
            if Self::goal_contains_any_flags(flags, self.disabled_flags) {
                self.available[i].stop_with(rt);
            } else if !rt.can_continue_to_use(self.available[i].goal_mut()) {
                self.available[i].stop_with(rt);
            }
        }
        // Retire les entrées de `lockedFlags` dont le but n'est plus actif
        // (`Iterator<Map.Entry<...>>` de GoalSelector.tick).
        for slot in self.locked.iter_mut() {
            if let Some(index) = *slot {
                if !self.available[index].is_running() {
                    *slot = None;
                }
            }
        }

        // ── goalUpdate ──────────────────────────────────────────────────────
        for i in 0..self.available.len() {
            if self.available[i].is_running() {
                continue;
            }
            let flags = self.available[i].get_flags();
            if Self::goal_contains_any_flags(flags, self.disabled_flags) {
                continue;
            }
            if !self.can_be_replaced_for_all_flags(i) {
                continue;
            }
            if !rt.can_use(self.available[i].goal_mut()) {
                continue;
            }
            // Pour chaque drapeau (ordre EnumSet MOVE, LOOK, JUMP, TARGET) :
            // stoppe l'ancien verrouilleur puis pose le nouveau verrou.
            for flag in flags.iter() {
                let slot = flag.index();
                if let Some(holder_index) = self.locked[slot] {
                    if holder_index != i {
                        self.available[holder_index].stop_with(rt);
                    }
                }
                self.locked[slot] = Some(i);
            }
            self.available[i].start_with(rt);
        }

        // ── tickRunningGoals(true) ──────────────────────────────────────────
        self.tick_running_goals(true, rt);
    }

    /// `GoalSelector.tickRunningGoals(boolean all)` : tick les buts actifs en
    /// ordre d'insertion ; si `all` est faux, seulement ceux dont
    /// `requiresUpdateEveryTick()` est vrai.
    pub fn tick_running_goals<R: GoalRuntime<G>>(&mut self, all: bool, rt: &mut R) {
        for i in 0..self.available.len() {
            if !self.available[i].is_running() {
                continue;
            }
            if !all && !self.available[i].requires_update_every_tick() {
                continue;
            }
            self.available[i].tick_with(rt);
        }
    }

    pub fn get_available_goals(&self) -> &[WrappedGoal<G>] {
        &self.available
    }

    /// `GoalSelector.getRunningGoals()` (filtre `WrappedGoal::isRunning`), en
    /// ordre d'insertion.
    pub fn get_running_goals(&self) -> impl Iterator<Item = &WrappedGoal<G>> {
        self.available.iter().filter(|wrapped| wrapped.is_running())
    }

    /// Vrai si un but égal à `goal` est actif dans ce sélecteur.
    pub fn is_running_goal(&self, goal: &G) -> bool
    where
        G: PartialEq,
    {
        self.available
            .iter()
            .any(|wrapped| wrapped.is_running() && wrapped.get_goal() == goal)
    }

    /// `GoalSelector.disableControlFlag(Flag)`.
    pub fn disable_control_flag(&mut self, flag: GoalFlags) {
        debug_assert_eq!(flag.bits().count_ones(), 1, "drapeau unique attendu");
        self.disabled_flags = self.disabled_flags.union(flag);
    }

    /// `GoalSelector.enableControlFlag(Flag)`.
    pub fn enable_control_flag(&mut self, flag: GoalFlags) {
        debug_assert_eq!(flag.bits().count_ones(), 1, "drapeau unique attendu");
        self.disabled_flags = self.disabled_flags.without(flag);
    }

    /// `GoalSelector.setControlFlag(Flag, boolean)`.
    pub fn set_control_flag(&mut self, flag: GoalFlags, enabled: bool) {
        if enabled {
            self.enable_control_flag(flag);
        } else {
            self.disable_control_flag(flag);
        }
    }

    /// Stoppe tous les buts actifs (ordre d'insertion), sans retirer la table.
    pub fn stop_all_running<R: GoalRuntime<G>>(&mut self, rt: &mut R) {
        for wrapped in self.available.iter_mut() {
            if wrapped.is_running() {
                wrapped.stop_with(rt);
            }
        }
    }

    /// Remet tous les buts à l'état non actif sans appeler `stop` (nouveau
    /// sélecteur lors d'une conversion de mob).
    pub fn reset_running_flags(&mut self) {
        for wrapped in self.available.iter_mut() {
            wrapped.reset_running();
        }
        self.locked = [None; GoalFlags::COUNT];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::goal::{adjusted_tick_delay, reduced_tick_delay};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Clone, Debug)]
    struct TestGoal {
        id: &'static str,
        flags: GoalFlags,
        interruptable: bool,
        every_tick: bool,
        // État partagé avec le test (comme l'état d'un but Java porté par Mob).
        can_use: Rc<Cell<bool>>,
        can_continue: Rc<Cell<bool>>,
    }

    impl TestGoal {
        fn new(
            id: &'static str,
            flags: GoalFlags,
        ) -> (Self, Rc<Cell<bool>>, Rc<Cell<bool>>) {
            let can_use = Rc::new(Cell::new(true));
            let can_continue = Rc::new(Cell::new(true));
            (
                Self {
                    id,
                    flags,
                    interruptable: true,
                    every_tick: false,
                    can_use: can_use.clone(),
                    can_continue: can_continue.clone(),
                },
                can_use,
                can_continue,
            )
        }

        fn non_interruptable(mut self) -> Self {
            self.interruptable = false;
            self
        }

        fn every_tick(mut self) -> Self {
            self.every_tick = true;
            self
        }
    }

    impl GoalMeta for TestGoal {
        fn flags(&self) -> GoalFlags {
            self.flags
        }

        fn is_interruptable(&self) -> bool {
            self.interruptable
        }

        fn requires_update_every_tick(&self) -> bool {
            self.every_tick
        }
    }

    struct TestRuntime {
        log: Rc<RefCell<Vec<String>>>,
    }

    impl TestRuntime {
        fn new() -> (Self, Rc<RefCell<Vec<String>>>) {
            let log = Rc::new(RefCell::new(Vec::new()));
            (Self { log: log.clone() }, log)
        }

        fn push(&self, event: impl Into<String>) {
            self.log.borrow_mut().push(event.into());
        }
    }

    impl GoalRuntime<TestGoal> for TestRuntime {
        fn can_use(&mut self, goal: &mut TestGoal) -> bool {
            self.push(format!("can_use:{}", goal.id));
            goal.can_use.get()
        }

        fn can_continue_to_use(&mut self, goal: &mut TestGoal) -> bool {
            self.push(format!("can_continue:{}", goal.id));
            goal.can_continue.get()
        }

        fn start(&mut self, goal: &mut TestGoal) {
            self.push(format!("start:{}", goal.id));
        }

        fn stop(&mut self, goal: &mut TestGoal) {
            self.push(format!("stop:{}", goal.id));
        }

        fn tick(&mut self, goal: &mut TestGoal) {
            self.push(format!("tick:{}", goal.id));
        }
    }

    /// Verrouillage par drapeaux : un but actif sur MOVE exclut un autre but
    /// MOVE ; un drapeau libre permet la cohabitation (MOVE vs LOOK).
    #[test]
    fn verrouillage_par_flags_et_exclusivite() {
        let (mut rt, log) = TestRuntime::new();
        let (move_goal, _, _) = TestGoal::new("move", GoalFlags::MOVE);
        let (look_goal, _, _) = TestGoal::new("look", GoalFlags::LOOK);
        let (other_move, _, _) = TestGoal::new("other_move", GoalFlags::MOVE);
        let mut selector = GoalSelector::from_iter([
            (2, move_goal),
            (2, look_goal),
            (2, other_move),
        ]);
        selector.tick(&mut rt);
        let events = log.borrow().clone();
        // MOVE (priorité 2) et LOOK (priorité 2) démarrent tous les deux ;
        // other_move (priorité 2, MOVE) ne peut pas remplacer move (priorité
        // égale → pas strictement inférieure).
        assert!(events.contains(&"start:move".to_string()));
        assert!(events.contains(&"start:look".to_string()));
        assert!(!events.contains(&"start:other_move".to_string()));
        assert_eq!(selector.locked[GoalFlags::MOVE.index()], Some(0));
        assert_eq!(selector.locked[GoalFlags::LOOK.index()], Some(1));
        assert_eq!(selector.locked[GoalFlags::JUMP.index()], None);
        assert!(selector.available[0].is_running());
        assert!(selector.available[1].is_running());
        assert!(!selector.available[2].is_running());
    }

    /// Préemption stricte : priorité strictement inférieure remplace le but
    /// actif (stop puis start dans le même goalUpdate).
    #[test]
    fn preemption_stricte_priorite_inferieure() {
        let (mut rt, log) = TestRuntime::new();
        let (low, _, _) = TestGoal::new("low_priority", GoalFlags::MOVE);
        let (high, _, _) = TestGoal::new("high_priority", GoalFlags::MOVE);
        // Insertion en désordre de priorité : 5 puis 2.
        let mut selector = GoalSelector::from_iter([(5, low), (2, high)]);
        selector.tick(&mut rt);
        let events = log.borrow().clone();
        // Le premier (priorité 5) démarre puis se fait remplacer par le second
        // (priorité 2, strictement inférieure) dans le même tick.
        assert_eq!(
            events
                .iter()
                .filter(|e| e.starts_with("start:") || e.starts_with("stop:"))
                .cloned()
                .collect::<Vec<_>>(),
            vec![
                "start:low_priority".to_string(),
                "stop:low_priority".to_string(),
                "start:high_priority".to_string()
            ]
        );
        assert!(selector.available[0].is_running() == false);
        assert!(selector.available[1].is_running());
        assert_eq!(selector.locked[GoalFlags::MOVE.index()], Some(1));
    }

    /// `WrappedGoal.canBeReplacedBy` : `isInterruptable && other.priority < self`.
    #[test]
    fn wrapped_goal_can_be_replaced_by_priorite_stricte() {
        let make = |priority: i32, interruptable: bool| {
            let mut goal = TestGoal::new("x", GoalFlags::MOVE).0;
            goal.interruptable = interruptable;
            WrappedGoal::new(priority, goal)
        };
        let old = make(5, true);
        assert!(old.can_be_replaced_by(&make(4, true)), "4 < 5");
        assert!(!old.can_be_replaced_by(&make(5, true)), "égalité : non");
        assert!(!old.can_be_replaced_by(&make(6, true)), "6 > 5 : non");
        let stubborn = make(5, false);
        assert!(
            !stubborn.can_be_replaced_by(&make(1, true)),
            "non interruptible : jamais remplacé"
        );
    }

    /// Priorité égale : `canBeReplacedBy` exige `other.priority < self` —
    /// le premier inséré reste actif.
    #[test]
    fn priorite_egale_ne_remplace_pas() {
        let (mut rt, log) = TestRuntime::new();
        let (first, _, _) = TestGoal::new("first", GoalFlags::MOVE);
        let (second, _, _) = TestGoal::new("second", GoalFlags::MOVE);
        let mut selector = GoalSelector::from_iter([(3, first), (3, second)]);
        selector.tick(&mut rt);
        assert!(selector.available[0].is_running());
        assert!(!selector.available[1].is_running());
        assert!(!log.borrow().iter().any(|e| e == "start:second"));
    }

    /// `isInterruptable == false` : le but actif ne peut être remplacé par
    /// aucun autre (même plus prioritaire) ; il bloque les drapeaux jusqu'à
    /// son arrêt.
    #[test]
    fn but_non_interruptible_bloque_la_preemption() {
        let (mut rt, log) = TestRuntime::new();
        let (stubborn, stubborn_use, stubborn_continue) =
            TestGoal::new("stubborn", GoalFlags::MOVE);
        let stubborn = stubborn.non_interruptable();
        let (urgent, _, _) = TestGoal::new("urgent", GoalFlags::MOVE);
        let mut selector = GoalSelector::from_iter([(5, stubborn), (1, urgent)]);
        selector.tick(&mut rt);
        assert!(selector.available[0].is_running());
        assert!(!selector.available[1].is_running());
        assert!(!log.borrow().iter().any(|e| e == "start:urgent"));

        // Une fois `canContinueToUse` et `canUse` faux, cleanup stoppe le but
        // et goalUpdate (même tick) peut démarrer urgent.
        stubborn_continue.set(false);
        stubborn_use.set(false);
        selector.tick(&mut rt);
        assert!(!selector.available[0].is_running());
        assert!(selector.available[1].is_running());
        assert!(log.borrow().iter().any(|e| e == "start:urgent"));
    }

    /// `disabledFlags` : désactive un drapeau → cleanup stoppe les buts
    /// actifs qui l'utilisent et goalUpdate ignore les candidats qui
    /// l'utilisent ; les autres drapeaux restent opérationnels.
    #[test]
    fn disabled_flags_stoppe_et_empeche_les_buts() {
        let (mut rt, log) = TestRuntime::new();
        let (move_goal, _, _) = TestGoal::new("move", GoalFlags::MOVE);
        let (look_goal, _, _) = TestGoal::new("look", GoalFlags::LOOK);
        let mut selector = GoalSelector::from_iter([(1, move_goal), (2, look_goal)]);
        selector.disable_control_flag(GoalFlags::MOVE);
        selector.tick(&mut rt);
        assert!(!selector.available[0].is_running());
        assert!(selector.available[1].is_running());
        assert!(!log.borrow().iter().any(|e| e == "start:move"));

        // Désactivé alors qu'il tournait : stoppé au cleanup.
        selector.enable_control_flag(GoalFlags::MOVE);
        selector.tick(&mut rt);
        assert!(selector.available[0].is_running());
        selector.disable_control_flag(GoalFlags::MOVE);
        selector.tick(&mut rt);
        assert!(!selector.available[0].is_running());
        assert!(selector.available[1].is_running(), "LOOK non désactivé");
        assert!(selector.disabled_flags.contains(GoalFlags::MOVE));
    }

    /// L'ordre d'insertion (et non la priorité) gouverne `available`, le
    /// parcours de goalUpdate et `tickRunningGoals`.
    #[test]
    fn ordre_insertion_et_pas_tri_par_priorite() {
        let (mut rt, log) = TestRuntime::new();
        let (first, _, _) = TestGoal::new("priority_9", GoalFlags::MOVE);
        let (second, _, _) = TestGoal::new("priority_1", GoalFlags::LOOK);
        let mut selector = GoalSelector::from_iter([(9, first), (1, second)]);
        assert_eq!(selector.available[0].get_priority(), 9);
        assert_eq!(selector.available[1].get_priority(), 1);
        selector.tick(&mut rt);
        let ticked: Vec<String> = log
            .borrow()
            .iter()
            .filter(|e| e.starts_with("tick:"))
            .cloned()
            .collect();
        assert_eq!(ticked, vec!["tick:priority_9", "tick:priority_1"]);
    }

    /// `tickRunningGoals(false)` ne tick que les buts actifs dont
    /// `requiresUpdateEveryTick` est vrai ; `true` les tick tous.
    #[test]
    fn tick_running_goals_false_ne_tick_que_requires_every_tick() {
        let (mut rt, log) = TestRuntime::new();
        let (slow, _, _) = TestGoal::new("slow", GoalFlags::MOVE);
        let (fast, _, _) = TestGoal::new("fast", GoalFlags::LOOK);
        let fast = fast.every_tick();
        let mut selector = GoalSelector::from_iter([(1, slow), (2, fast)]);
        selector.tick(&mut rt);
        log.borrow_mut().clear();
        selector.tick_running_goals(false, &mut rt);
        let events = log.borrow().clone();
        assert_eq!(events, vec!["tick:fast"]);
        log.borrow_mut().clear();
        selector.tick_running_goals(true, &mut rt);
        let events = log.borrow().clone();
        assert_eq!(events, vec!["tick:slow", "tick:fast"]);
    }

    /// Cleanup : un but dont `canContinueToUse` devient faux est stoppé et
    /// libère ses drapeaux ; un autre but du même drapeau peut démarrer.
    #[test]
    fn cleanup_stoppe_et_libere_les_drapeaux() {
        let (mut rt, log) = TestRuntime::new();
        let (first, first_use, first_continue) = TestGoal::new("first", GoalFlags::MOVE);
        let (second, _, _) = TestGoal::new("second", GoalFlags::MOVE);
        let mut selector = GoalSelector::from_iter([(1, first), (2, second)]);
        selector.tick(&mut rt);
        assert!(selector.available[0].is_running());
        assert!(!selector.available[1].is_running());
        first_continue.set(false);
        first_use.set(false);
        selector.tick(&mut rt);
        assert!(!selector.available[0].is_running());
        assert!(selector.available[1].is_running());
        assert_eq!(selector.locked[GoalFlags::MOVE.index()], Some(1));
        assert!(log.borrow().iter().any(|e| e == "stop:first"));
    }

    /// `adjusted_tick_delay` : `positiveCeilDiv(d, 2)` si le but n'exige pas
    /// de tick par tick, `d` sinon (Goal.java:45-51).
    #[test]
    fn adjusted_tick_delay_et_positive_ceil_div() {
        assert_eq!(reduced_tick_delay(0), 0);
        assert_eq!(reduced_tick_delay(1), 1);
        assert_eq!(reduced_tick_delay(2), 1);
        assert_eq!(reduced_tick_delay(3), 2);
        assert_eq!(reduced_tick_delay(4), 2);
        assert_eq!(reduced_tick_delay(5), 3);
        assert_eq!(reduced_tick_delay(40), 20);
        assert_eq!(reduced_tick_delay(60), 30);
        assert_eq!(reduced_tick_delay(100), 50);
        assert_eq!(reduced_tick_delay(-1), 0);
        assert_eq!(adjusted_tick_delay(true, 40), 40);
        assert_eq!(adjusted_tick_delay(true, 5), 5);
        assert_eq!(adjusted_tick_delay(false, 40), 20);
        assert_eq!(adjusted_tick_delay(false, 5), 3);
    }

    /// Retrait d'un but : ses verrous sont nettoyés/remappés, pas détournés
    /// vers un autre but.
    #[test]
    fn remove_goal_remappe_les_verrous() {
        let (mut rt, _) = TestRuntime::new();
        let (first, _, _) = TestGoal::new("first", GoalFlags::MOVE);
        let (second, _, _) = TestGoal::new("second", GoalFlags::LOOK);
        let (third, _, _) = TestGoal::new("third", GoalFlags::MOVE);
        let mut selector = GoalSelector::from_iter([(1, first), (2, second), (3, third)]);
        selector.tick(&mut rt);
        assert_eq!(selector.locked[GoalFlags::LOOK.index()], Some(1));
        // Retire le premier : LOOK doit maintenant pointer sur l'index 0.
        selector.remove_goal_where(|goal| goal.id == "first", &mut rt);
        assert_eq!(selector.available.len(), 2);
        assert_eq!(selector.locked[GoalFlags::MOVE.index()], None);
        assert_eq!(selector.locked[GoalFlags::LOOK.index()], Some(0));
        assert!(selector.available[0].is_running(), "second toujours actif");
        assert!(!selector.available[0].requires_update_every_tick());
    }
}
