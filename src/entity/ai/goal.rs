// entity/ai/goal.rs — Socle `Goal` / `WrappedGoal` / `Goal.Flag` Vanilla 1.20.1.
//
// Source de vérité :
//   - `mcp_reborn/src/main/java/net/minecraft/world/entity/ai/goal/Goal.java`
//   - `.../ai/goal/WrappedGoal.java`
//   - `net/minecraft/util/Mth.java` (`positiveCeilDiv`)
//
// Chaque but enregistré dans un `GoalSelector` est encapsulé dans un
// [`WrappedGoal`] portant sa priorité (`addGoal(priority, goal)`) et son état
// `isRunning`. Les métadonnées statiques d'un but (drapeaux de contrôle,
// interruptibilité, `requiresUpdateEveryTick`) sont fournies par le trait
// [`GoalMeta`] ; le comportement dynamique (`canUse`/`canContinueToUse`/
// `start`/`stop`/`tick`) est délégué à un [`crate::entity::ai::selector::GoalRuntime`]
// (qui porte l'état de l'hôte et son contexte de tick).
//
// Écarts documentés :
//   - Java stocke les drapeaux dans un `EnumSet<Goal.Flag>` modifiable par
//     `setFlags` après construction ; ici `GoalFlags` est une valeur `Copy`
//     dérivée des métadonnées du but (les buts portés ne changent jamais leurs
//     drapeaux après le constructeur — sauf `Guardian` dont la table utilise
//     le portage générique documenté dans `tables.rs`).
//   - `Flag` est représenté par les constantes bitflags `MOVE=1`, `LOOK=2`,
//     `JUMP=4`, `TARGET=8` (ordre d'énumération Vanilla conservé par
//     [`GoalFlags::iter`]).

use std::ops::BitOr;

/// `Goal.Flag` (Goal.java:53-59) : ensemble de drapeaux de contrôle.
///
/// `MOVE = 1`, `LOOK = 2`, `JUMP = 4`, `TARGET = 8` ; l'ordre des bits suit
/// l'ordre ordinal de l'énumération Java (`MOVE`, `LOOK`, `JUMP`, `TARGET`)
/// pour que l'itération d'un `EnumSet` (goalUpdate de `GoalSelector`) soit
/// reproduite à l'identique.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GoalFlags(pub u8);

impl GoalFlags {
    pub const NONE: Self = Self(0);
    pub const MOVE: Self = Self(1);
    pub const LOOK: Self = Self(2);
    pub const JUMP: Self = Self(4);
    pub const TARGET: Self = Self(8);
    pub const ALL: Self = Self(0b1111);

    /// Nombre de valeurs distinctes de `Goal.Flag` (EnumMap Java).
    pub const COUNT: usize = 4;

    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Index `0..4` du drapeau (un seul bit attendu), utilisé par `locked`.
    #[inline]
    pub fn index(self) -> usize {
        debug_assert_eq!(self.0.count_ones(), 1, "drapeau unique attendu");
        self.0.trailing_zeros() as usize
    }

    /// Drapeau à partir de son index (`0 = MOVE`, `1 = LOOK`, `2 = JUMP`,
    /// `3 = TARGET`).
    #[inline]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::MOVE,
            1 => Self::LOOK,
            2 => Self::JUMP,
            3 => Self::TARGET,
            _ => Self::NONE,
        }
    }

    /// Itère les drapeaux dans l'ordre ordinal Java (`MOVE`, `LOOK`, `JUMP`,
    /// `TARGET`), comme `EnumSet` dans `GoalSelector.tick`.
    pub fn iter(self) -> impl Iterator<Item = GoalFlags> {
        [
            GoalFlags::MOVE,
            GoalFlags::LOOK,
            GoalFlags::JUMP,
            GoalFlags::TARGET,
        ]
        .into_iter()
        .filter(move |flag| self.contains(*flag))
    }
}

impl BitOr for GoalFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

/// `Goal.java` : métadonnées déclaratives d'un but.
///
/// `Goal.canUse`/`canContinueToUse`/`start`/`stop`/`tick` dépendent de l'hôte
/// et sont appelés via [`crate::entity::ai::selector::GoalRuntime`].
pub trait GoalMeta {
    /// `Goal.getFlags()` : drapeaux verrouillés par le but pendant son
    /// exécution (`EnumSet.noneOf` par défaut).
    fn flags(&self) -> GoalFlags {
        GoalFlags::NONE
    }

    /// `Goal.isInterruptable()` (Goal.java:15-17) : par défaut `true`.
    fn is_interruptable(&self) -> bool {
        true
    }

    /// `Goal.requiresUpdateEveryTick()` (Goal.java:25-27) : par défaut `false`.
    fn requires_update_every_tick(&self) -> bool {
        false
    }
}

/// `Mth.positiveCeilDiv(p_186074_, 2)` (`Goal.reducedTickDelay`,
/// Goal.java:49-51) : `ceil(delay / 2)`, division euclidienne pour rester
/// exact aussi sur les entiers négatifs (`-floorDiv(-a, 1)`).
#[inline]
pub fn reduced_tick_delay(delay: i32) -> i32 {
    delay.div_euclid(2) + delay.rem_euclid(2)
}

/// `Goal.adjustedTickDelay(int)` (Goal.java:45-47) :
/// `requiresUpdateEveryTick() ? delay : reducedTickDelay(delay)`.
#[inline]
pub fn adjusted_tick_delay(requires_update_every_tick: bool, delay: i32) -> i32 {
    if requires_update_every_tick {
        delay
    } else {
        reduced_tick_delay(delay)
    }
}

/// `WrappedGoal` (WrappedGoal.java) : but + priorité d'enregistrement +
/// état `isRunning`.
///
/// Le wrapper est créé par `GoalSelector.addGoal(priority, goal)`. `start` et
/// `stop` sont idempotents (comme en Java : `if (!this.isRunning)` /
/// `if (this.isRunning)`).
#[derive(Clone, Debug)]
pub struct WrappedGoal<G: GoalMeta> {
    goal: G,
    priority: i32,
    is_running: bool,
}

impl<G: GoalMeta> WrappedGoal<G> {
    pub fn new(priority: i32, goal: G) -> Self {
        Self {
            goal,
            priority,
            is_running: false,
        }
    }

    /// `WrappedGoal.canBeReplacedBy(other)` (WrappedGoal.java:17-19) :
    /// `this.isInterruptable() && other.getPriority() < this.getPriority()` —
    /// **priorité strictement inférieure** (plus petit = plus prioritaire).
    pub fn can_be_replaced_by(&self, other: &WrappedGoal<G>) -> bool {
        self.is_interruptable() && other.priority < self.priority
    }

    #[inline]
    pub fn get_goal(&self) -> &G {
        &self.goal
    }

    #[inline]
    pub fn goal_mut(&mut self) -> &mut G {
        &mut self.goal
    }

    #[inline]
    pub fn get_priority(&self) -> i32 {
        self.priority
    }

    #[inline]
    pub fn get_flags(&self) -> GoalFlags {
        self.goal.flags()
    }

    #[inline]
    pub fn is_interruptable(&self) -> bool {
        self.goal.is_interruptable()
    }

    #[inline]
    pub fn requires_update_every_tick(&self) -> bool {
        self.goal.requires_update_every_tick()
    }

    #[inline]
    pub fn is_running(&self) -> bool {
        self.is_running
    }

    /// `WrappedGoal.start()` : passe `isRunning` à vrai et appelle
    /// `goal.start()` seulement s'il ne tournait pas déjà.
    pub fn start_with<R: crate::entity::ai::selector::GoalRuntime<G>>(&mut self, rt: &mut R) {
        if !self.is_running {
            self.is_running = true;
            rt.start(&mut self.goal);
        }
    }

    /// `WrappedGoal.stop()` : repasse `isRunning` à faux et appelle
    /// `goal.stop()` seulement s'il tournait.
    pub fn stop_with<R: crate::entity::ai::selector::GoalRuntime<G>>(&mut self, rt: &mut R) {
        if self.is_running {
            self.is_running = false;
            rt.stop(&mut self.goal);
        }
    }

    /// Force l'état non actif sans appeler `stop` (utilisé au remplacement de
    /// la table lors d'une conversion de mob, comme un nouveau
    /// `GoalSelector` Vanilla).
    pub(crate) fn reset_running(&mut self) {
        self.is_running = false;
    }

    pub fn tick_with<R: crate::entity::ai::selector::GoalRuntime<G>>(&mut self, rt: &mut R) {
        rt.tick(&mut self.goal);
    }
}
