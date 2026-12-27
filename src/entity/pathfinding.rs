// entity/pathfinding.rs — Recherche de chemin A* bornée + suivi (P5b).
//
// Portage simplifié de `net.minecraft.world.level.pathfinder` (1.20.1) :
//
//   - **grille de nœuds** au pas de 1 bloc `(x, y, z)`, `y` = bloc des pieds
//     (`floor(position.y)`). Un nœud est valide si l'AABB du mob (dimensions
//     réelles × échelle, centrée en `(x+0.5, y, z+0.5)`) ne touche aucune
//     **boîte de collision d'état** (`physics::collision::block_collision_boxes_for_state`)
//     et s'il repose sur un support solide — ou flotte (eau, `FloatGoal`) ;
//   - **voisins** : 4 directions horizontales. Montée ≤ `MAX_CLIMB` (1 bloc :
//     le mob saute, `LivingEntity.jumpFromGround`) ; descente ≤
//     `MAX_FALL_DISTANCE` (4) — Vanilla `WalkNodeEvaluator` refuse les chutes
//     trop profondes, donc le fond d'un trou de plus de 4 blocs n'est pas un
//     nœud atteignable (le chemin vers ce nœud est introuvable) ;
//   - **coût** : 1.0 par pas, + `WATER_MALUS` (8.0, `BlockPathTypes.WATER`
//     Vanilla) dans l'eau ; heuristique de Manhattan pondérée
//     `HEURISTIC_WEIGHT` (1.5 : recherche dirigée, chemin plausible non
//     optimal — documenté) ;
//   - **lave** : jamais un nœud (`hazard_at`), ni un support pour un mob
//     terrestre (la lave du moteur a une boîte de collision pleine, Vanilla
//     `BlockPathTypes.LAVA` est un danger) ; `PathNavigation::walk_on_lava`
//     (strider, `StriderPathNavigation`) autorise la surface de lave comme
//     support et comme nœud (`hasValidPathType`/`isStableDestination`) ;
//   - **soleil** : `PathNavigation::avoid_sun` (`RestrictSunGoal`) tronque le
//     chemin au premier nœud à ciel ouvert quand le mob part d'un endroit
//     ombragé (port de `GroundPathNavigation.trimPath`) ;
//   - **caches de recherche** (résultat strictement identique) : chaque
//     recherche dispose d'une table plate `NodeMap` (adressage ouvert) pour
//     `g`/parent et de caches par appel des états de blocs lus et des
//     résultats `floor_node_mode(x, z, from_y)` ; les deux essais de
//     `find_path` partagent ces caches (`World` immuable pendant la
//     recherche). Tampons réutilisés par thread (`SearchScratch` : tables
//     `NodeMap`, tas ouvert, tampon de lissage) ; les requêtes ponctuelles
//     (`aabb_collides`, `standable_mode`, `floor_node_mode`…) utilisent
//     `PathAccess::uncached` (aucune allocation). Mesure reproductible :
//     `pathfinding_bench` ;
//   - **budget borné** : `MAX_EXPLORED_NODES` (200, consigne P5b) nœuds
//     développés par recherche ; si le premier essai échoue (budget épuisé),
//     un **second essai élargi** (`MAX_EXPLORED_NODES_RETRY` = 512) couvre les
//     détours réels — mesuré : mur de 20 blocs ≈ 207 nœuds, couloir en U ≈ 214
//     (heuristique pondérée 1.5), un but enfermé échoue en 200 + 512 sans
//     dépasser le plafond ; `MAX_PATH_NODES` (128) nœuds par chemin
//     reconstruit ; en cas d'échec définitif → `None` : les buts retombent sur
//     la poursuite directe ;
//   - **chemin lissé** : les nœuds intermédiaires alignés et libres sont
//     retirés (`straight_walkable`, uniquement à hauteur constante —
//     simplification documentée) ;
//   - `PathNavigation` (équivalent `PathNavigation`) : suit le chemin (avance
//     au nœud suivant quand il est atteint à `ARRIVE_DISTANCE`, demande un
//     saut si le nœud suivant est au-dessus), détecte le **blocage**
//     (`STUCK_LIMIT_TICKS` ticks sans progression → chemin abandonné) et
//     **recalcule** au plus une fois par `RECALC_COOLDOWN_TICKS` ticks, ou dès
//     que la cible a bougé de plus de 2 blocs (`PathNavigation.moveTo`).
//
// Simplifications documentées :
//   - pas de nœuds « sur dalle/escalier » (pieds non entiers) : le pas
//     automatique (0.6) les franchit au suivi direct ; le sommet d'un escalier
//     reste un nœud (hauteur pleine au-dessus de la marche) ;
//   - pas de diagonales (4 directions) : chemin Manhattan, lissé ensuite ;
//   - `FlyingPathNavigation` : pas de `FlyNodeEvaluator` 3D ; cible +
//     `speedModifier` + vérification de ligne de vol libre
//     (`can_reach_direction`, port de `GhastMoveControl.canReach`).

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use cgmath::{InnerSpace, Point3, Vector3};

use crate::physics::collision::block_collision_boxes_for_state;
use crate::physics::{Aabb, EPSILON};
use crate::world::chunk::{BLOCK_LAVA, BLOCK_WATER};
use crate::world::world::World;

/// Nœuds développés au maximum par recherche (budget A*, « max ~200 »).
pub const MAX_EXPLORED_NODES: usize = 200;
/// Second essai élargi quand le premier épuise son budget : couvre les détours
/// réels (mur de 20 blocs ≈ 207 nœuds, couloir en U ≈ 214 — mesuré) tout en
/// restant borné.
pub const MAX_EXPLORED_NODES_RETRY: usize = 512;
/// Chute maximale acceptée entre deux nœuds (blocs) : pas de nœud au-delà.
pub const MAX_FALL_DISTANCE: i32 = 4;
/// Montée maximale acceptée entre deux nœuds (blocs) : le mob saute.
pub const MAX_CLIMB: i32 = 1;
/// Malus de coût d'un nœud dans l'eau (`BlockPathTypes.WATER` = 8.0).
pub const WATER_MALUS: f32 = 8.0;
/// Poids de l'heuristique (Manhattan) : > 1 accélère la recherche.
pub const HEURISTIC_WEIGHT: f32 = 1.5;
/// Nœuds maximaux d'un chemin reconstruit.
pub const MAX_PATH_NODES: usize = 128;
/// Recalcul d'un chemin : au plus une fois tous les N ticks.
pub const RECALC_COOLDOWN_TICKS: i32 = 10;
/// Ticks sans progression horizontale avant d'abandonner le chemin.
pub const STUCK_LIMIT_TICKS: i32 = 40;
/// Marge d'atteinte d'un nœud : avance au suivant quand le centre du nœud est
/// à moins de `width / 2 + ARRIVE_MARGIN` (un mob bloqué par le bloc du nœud
/// s'arrête à `width / 2 + 0.5` du centre : il doit pouvoir avancer pour
/// déclencher le saut, comme Vanilla qui avance à `width²` de distance²).
pub const ARRIVE_MARGIN: f32 = 0.7;
/// Déplacement horizontal minimal par tick considéré comme une progression.
const STUCK_MIN_MOVE: f32 = 0.005;
/// La cible a bougé si la distance Manhattan (blocs) dépasse cette valeur.
const GOAL_MOVED_DISTANCE: i32 = 2;
/// Les 4 directions horizontales explorées.
const DIRECTIONS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// Un nœud de la grille : bloc des pieds du mob.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Node {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Node {
    pub fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// Nœud du bloc contenant `pos` (pieds).
    pub fn from_pos(pos: Vector3<f32>) -> Self {
        Self {
            x: pos.x.floor() as i32,
            y: pos.y.floor() as i32,
            z: pos.z.floor() as i32,
        }
    }

    /// Centre du bloc (pieds au sol du nœud).
    pub fn center(self) -> Vector3<f32> {
        Vector3::new(self.x as f32 + 0.5, self.y as f32, self.z as f32 + 0.5)
    }

    /// Distance Manhattan (heuristique admissible pour 4 directions).
    pub fn manhattan(self, other: Node) -> i32 {
        (self.x - other.x).abs() + (self.y - other.y).abs() + (self.z - other.z).abs()
    }
}

/// Chemin ordonné de nœuds (sans le nœud de départ) + curseur de suivi.
#[derive(Clone, Debug, Default)]
pub struct Path {
    pub nodes: Vec<Node>,
    /// Index du nœud visé.
    pub index: usize,
}

impl Path {
    pub fn new(nodes: Vec<Node>) -> Self {
        Self { nodes, index: 0 }
    }

    /// Nœud visé (`None` = chemin terminé).
    pub fn current(&self) -> Option<Node> {
        self.nodes.get(self.index).copied()
    }

    /// Chemin terminé (tous les nœuds atteints).
    pub fn is_done(&self) -> bool {
        self.index >= self.nodes.len()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Dernier nœud (destination).
    pub fn last(&self) -> Option<Node> {
        self.nodes.last().copied()
    }

    /// Passe au nœud suivant.
    pub fn advance(&mut self) {
        if self.index < self.nodes.len() {
            self.index += 1;
        }
    }
}

/// Suivi de chemin d'un mob (équivalent simplifié `PathNavigation`).
#[derive(Clone, Debug, Default)]
pub struct PathNavigation {
    pub path: Option<Path>,
    /// Dernière cible demandée (détection du déplacement).
    pub last_goal: Option<Node>,
    /// Ticks avant de pouvoir recalculer.
    pub recalc_cooldown: i32,
    /// Ticks sans progression horizontale.
    pub stuck_ticks: i32,
    /// Position au tick précédent (détection de blocage).
    pub last_pos: Option<Vector3<f32>>,
    /// `GroundPathNavigation.avoidSun` (`RestrictSunGoal` / squelette nu) :
    /// tronque le chemin au premier nœud à ciel ouvert.
    pub avoid_sun: bool,
    /// `StriderPathNavigation` : la lave est un support valide (`isStableDestination`
    /// vrai pour la lave).
    pub walk_on_lava: bool,
}

impl PathNavigation {
    pub fn new() -> Self {
        Self::default()
    }

    /// Garantit un chemin vers `goal` : recalcule s'il n'y en a pas, s'il est
    /// bloqué, ou si la cible a bougé de plus de 2 blocs (au plus une fois par
    /// `RECALC_COOLDOWN_TICKS` ticks). Vrai si un chemin actif reste à suivre.
    pub fn ensure_path(
        &mut self,
        world: &World,
        width: f32,
        height: f32,
        pos: Vector3<f32>,
        goal: Node,
    ) -> bool {
        if self.recalc_cooldown > 0 {
            self.recalc_cooldown -= 1;
        }
        let goal_moved = self
            .last_goal
            .map(|g| g.manhattan(goal) > GOAL_MOVED_DISTANCE)
            .unwrap_or(true);
        let stuck = self.stuck_ticks >= STUCK_LIMIT_TICKS;
        let needs_recalc = self.path.is_none() || stuck || goal_moved;
        if needs_recalc && self.recalc_cooldown <= 0 {
            self.path = find_path_for(
                world,
                width,
                height,
                Node::from_pos(pos),
                goal,
                self.walk_on_lava,
            );
            self.last_goal = Some(goal);
            self.stuck_ticks = 0;
            self.recalc_cooldown = RECALC_COOLDOWN_TICKS;
        }
        if self.avoid_sun {
            let current = Node::from_pos(pos);
            if !crate::entity::spawn::sky_visible_at(world, current.x, current.y, current.z) {
                if let Some(path) = self.path.as_mut() {
                    if let Some(i) = path.nodes.iter().position(|n| {
                        crate::entity::spawn::sky_visible_at(world, n.x, n.y, n.z)
                    }) {
                        path.nodes.truncate(i);
                    }
                }
            }
        }
        matches!(&self.path, Some(p) if !p.is_done())
    }

    /// Un tick de suivi : vitesse horizontale voulue + saut demandé.
    /// Avance dans le chemin quand le nœud visé est atteint ; abandonne le
    /// chemin après `STUCK_LIMIT_TICKS` ticks sans progression.
    pub fn follow(
        &mut self,
        pos: Vector3<f32>,
        on_ground: bool,
        speed: f32,
        width: f32,
    ) -> (Vector3<f32>, bool) {
        // Détection de blocage (indépendante du nœud visé).
        let moved = match self.last_pos {
            Some(p) => (pos.x - p.x).abs() + (pos.z - p.z).abs(),
            None => 0.0,
        };
        self.last_pos = Some(pos);
        if moved < STUCK_MIN_MOVE {
            self.stuck_ticks += 1;
        } else {
            self.stuck_ticks = 0;
        }
        if self.stuck_ticks >= STUCK_LIMIT_TICKS {
            self.path = None;
            self.stuck_ticks = 0;
            return (Vector3::new(0.0, 0.0, 0.0), false);
        }

        let zero = Vector3::new(0.0, 0.0, 0.0);
        let arrive = width * 0.5 + ARRIVE_MARGIN;
        // Avance tant que le nœud visé est atteint.
        let node = loop {
            let Some(path) = &mut self.path else {
                return (zero, false);
            };
            let Some(node) = path.current() else {
                return (zero, false);
            };
            let target = node.center();
            let dx = target.x - pos.x;
            let dz = target.z - pos.z;
            if dx * dx + dz * dz >= arrive * arrive {
                break node;
            }
            path.advance();
        };

        let target = node.center();
        let d = Vector3::new(target.x - pos.x, 0.0, target.z - pos.z);
        let desired = if d.magnitude2() > 1.0e-6 {
            let dir = d.normalize();
            Vector3::new(dir.x * speed, 0.0, dir.z * speed)
        } else {
            zero
        };
        // Saut : nœud suivant au-dessus des pieds, au sol.
        let jump = on_ground && node.y > pos.y.floor() as i32;
        (desired, jump)
    }

    /// Abandonne le chemin courant.
    pub fn stop(&mut self) {
        self.path = None;
        self.last_goal = None;
        self.stuck_ticks = 0;
    }
}

/// Entrée de la frontière A* (min-heap par `f`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct OpenEntry {
    f: f32,
    node: Node,
}

impl Eq for OpenEntry {}

impl Ord for OpenEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        // Inversé : `BinaryHeap` est un max-heap, on veut le plus petit `f`.
        other
            .f
            .partial_cmp(&self.f)
            .unwrap_or(Ordering::Equal)
            // Départage stable par nœud (déterminisme du résultat).
            .then_with(|| other.node.y.cmp(&self.node.y))
            .then_with(|| other.node.x.cmp(&self.node.x))
            .then_with(|| other.node.z.cmp(&self.node.z))
    }
}

impl PartialOrd for OpenEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// `Ghast.GhastMoveControl.canReach` (Ghast.java:202-214) /
/// `FlyingPathNavigation.canMoveDirectly` (`isClearForMovementBetween`) :
/// l'AABB balayée le long de `dir` sur `distance` blocs reste libre de toute
/// boîte de collision de bloc. `for (i = 1; i < distance; i++) aabb = aabb.move(dir)`
/// — le point de départ n'est pas testé.
pub fn can_reach_direction(world: &World, aabb: &Aabb, dir: Vector3<f32>, distance: i32) -> bool {
    let mut moved = *aabb;
    let mut access = PathAccess::new(world, 0.0, 0.0, false);
    for _ in 1..distance {
        moved = moved.offset(dir);
        if access.aabb_blocked(&moved) {
            return false;
        }
    }
    true
}

/// `FlyingPathNavigation` (`FlyingPathNavigation.java`) : navigation des mobs
/// volants (perroquet, abeille, wither).
///
/// Écart documenté : le `FlyNodeEvaluator` 3D (A* 26 directions sur la grille
/// de blocs) n'est pas porté ; la navigation simplifiée conserve la cible et
/// le `speedModifier` de `PathNavigation.moveTo(x, y, z, speed)` et vérifie
/// que la ligne de vol directe est libre (`can_reach_direction`). Le
/// déplacement réel est assuré par `FlyingMoveControl` (lacet/`yya`/`zza`,
/// collisions du balayage moteur) ; en cas de blocage la cible est abandonnée
/// (le but en choisit une nouvelle, comme `PathNavigation` en échec).
#[derive(Clone, Debug, Default)]
pub struct FlyingPathNavigation {
    pub target: Option<Vector3<f32>>,
    pub speed_modifier: f32,
    /// Le chemin courant a été jugé bloqué au tick précédent.
    pub blocked: bool,
}

impl FlyingPathNavigation {
    pub fn new() -> Self {
        Self {
            target: None,
            speed_modifier: 1.0,
            blocked: false,
        }
    }

    /// `PathNavigation.moveTo(x, y, z, speed)` : nouvelle cible + vitesse.
    pub fn move_to(&mut self, target: Vector3<f32>, speed_modifier: f32) {
        self.target = Some(target);
        self.speed_modifier = speed_modifier;
        self.blocked = false;
    }

    /// `PathNavigation.stop()`.
    pub fn stop(&mut self) {
        self.target = None;
        self.blocked = false;
    }

    /// `PathNavigation.isDone()` (aucune cible active).
    pub fn is_done(&self) -> bool {
        self.target.is_none()
    }

    /// `FlyingPathNavigation.tick` simplifié : vérifie la ligne de vol directe
    /// vers la cible depuis `aabb`; retourne `(cible, speedModifier)` si elle
    /// reste franchissable, sinon arrête la navigation (`None`).
    pub fn tick(
        &mut self,
        world: &World,
        aabb: &Aabb,
        pos: Vector3<f32>,
    ) -> Option<(Vector3<f32>, f32)> {
        let target = self.target?;
        let delta = target - pos;
        let dist = delta.magnitude();
        if dist < 1.0e-4 {
            self.stop();
            return None;
        }
        let dir = delta / dist;
        if can_reach_direction(world, aabb, dir, dist.ceil() as i32 + 1) {
            Some((target, self.speed_modifier))
        } else {
            self.stop();
            None
        }
    }
}

/// Table plate bornée `Node -> V` (adressage ouvert, linéaire) utilisée par
/// A* et ses caches de lecture : évite le coût de `std::collections::HashMap`
/// (SipHash) sur les quelques centaines de nœuds d'une recherche.
struct NodeMap<V: Copy> {
    slots: Vec<Option<(Node, V)>>,
    len: usize,
}

impl<V: Copy> NodeMap<V> {
    fn with_capacity(hint: usize) -> Self {
        let cap = (hint.saturating_mul(2)).next_power_of_two().max(16);
        Self {
            slots: vec![None; cap],
            len: 0,
        }
    }

    /// Table **sans cache** : aucune allocation, `get` renvoie toujours `None`
    /// et `insert` est un no-op. Utilisée par les requêtes ponctuelles
    /// (`aabb_blocked`, `standable_mode`, `floor_node_mode`…), où le coût des
    /// deux `Vec` d'un `PathAccess` complet dépassait le calcul lui-même.
    fn empty() -> Self {
        Self {
            slots: Vec::new(),
            len: 0,
        }
    }

    /// Récupère un tampon réutilisable (capacité conservée) et le vide.
    fn from_scratch(slots: Vec<Option<(Node, V)>>, hint: usize) -> Self {
        let cap = (hint.saturating_mul(2)).next_power_of_two().max(16);
        let mut slots = slots;
        slots.clear();
        slots.resize(cap, None);
        Self { slots, len: 0 }
    }

    /// Rend le tampon au scratch (conservé pour la prochaine recherche).
    fn into_scratch(self) -> Vec<Option<(Node, V)>> {
        self.slots
    }

    #[inline]
    fn hash(key: Node) -> usize {
        let mut h = (key.x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= (key.y as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        h = h.rotate_left(23)
            ^ (key.z as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
        (h ^ (h >> 29)) as usize
    }

    #[inline]
    fn get(&self, key: Node) -> Option<V> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut i = Self::hash(key) & mask;
        loop {
            match self.slots[i] {
                Some((k, v)) if k == key => return Some(v),
                None => return None,
                _ => i = (i + 1) & mask,
            }
        }
    }

    fn insert_raw(&mut self, key: Node, value: V) {
        if self.slots.is_empty() {
            return;
        }
        let mask = self.slots.len() - 1;
        let mut i = Self::hash(key) & mask;
        loop {
            match self.slots[i] {
                Some((k, _)) if k == key => {
                    self.slots[i] = Some((key, value));
                    return;
                }
                Some(_) => i = (i + 1) & mask,
                None => {
                    self.slots[i] = Some((key, value));
                    self.len += 1;
                    return;
                }
            }
        }
    }

    fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(16);
        let old = std::mem::replace(&mut self.slots, vec![None; new_cap]);
        self.len = 0;
        for (k, v) in old.into_iter().flatten() {
            self.insert_raw(k, v);
        }
    }

    fn insert(&mut self, key: Node, value: V) {
        if self.slots.is_empty() {
            return;
        }
        if (self.len + 1) * 10 >= self.slots.len() * 7 {
            self.grow();
        }
        self.insert_raw(key, value);
    }
}

/// Caches de lecture d'un monde **immuable** le temps d'une recherche A*
/// (et de son lissage) : les états de blocs et les résultats de
/// `floor_node_mode(x, z, from_y)` sont mémorisés par position. Le monde ne
/// change pas pendant `find_path` (référence partagée `&World`), donc les
/// valeurs mémorisées sont exactes et le résultat est identique au calcul
/// sans cache.
struct PathAccess<'a> {
    world: &'a World,
    width: f32,
    height: f32,
    lava_ok: bool,
    states: NodeMap<u16>,
    floors: NodeMap<Option<Node>>,
}

impl<'a> PathAccess<'a> {
    fn new(world: &'a World, width: f32, height: f32, lava_ok: bool) -> Self {
        Self {
            world,
            width,
            height,
            lava_ok,
            states: NodeMap::with_capacity(64),
            floors: NodeMap::with_capacity(64),
        }
    }

    /// Variante sans cache ni allocation pour une requête ponctuelle.
    fn uncached(world: &'a World, width: f32, height: f32, lava_ok: bool) -> Self {
        Self {
            world,
            width,
            height,
            lava_ok,
            states: NodeMap::empty(),
            floors: NodeMap::empty(),
        }
    }

    fn from_scratch(
        world: &'a World,
        width: f32,
        height: f32,
        lava_ok: bool,
        states: Vec<Option<(Node, u16)>>,
        floors: Vec<Option<(Node, Option<Node>)>>,
    ) -> Self {
        Self {
            world,
            width,
            height,
            lava_ok,
            states: NodeMap::from_scratch(states, 64),
            floors: NodeMap::from_scratch(floors, 64),
        }
    }

    fn into_scratch(
        self,
    ) -> (
        Vec<Option<(Node, u16)>>,
        Vec<Option<(Node, Option<Node>)>>,
    ) {
        (self.states.into_scratch(), self.floors.into_scratch())
    }

    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> u16 {
        let key = Node::new(x, y, z);
        if let Some(s) = self.states.get(key) {
            return s;
        }
        let s = self.world.get_state_world(x, y, z);
        self.states.insert(key, s);
        s
    }

    #[inline]
    fn block(&mut self, x: i32, y: i32, z: i32) -> u16 {
        crate::world::block::block_of_state(self.state(x, y, z))
    }

    /// L'AABB (dimensions du mob) touche-t-elle une boîte de collision de
    /// bloc ? `lava_ok` ignore la lave (`StriderPathNavigation`).
    fn aabb_blocked(&mut self, aabb: &Aabb) -> bool {
        let lava_ok = self.lava_ok;
        let min_x = (aabb.min.x - EPSILON).floor() as i32;
        let max_x = (aabb.max.x + EPSILON).floor() as i32;
        let min_y = (aabb.min.y - EPSILON).floor() as i32;
        let max_y = (aabb.max.y + EPSILON).floor() as i32;
        let min_z = (aabb.min.z - EPSILON).floor() as i32;
        let max_z = (aabb.max.z + EPSILON).floor() as i32;
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    let state = self.state(x, y, z);
                    let block = crate::world::block::block_of_state(state);
                    if lava_ok && block == BLOCK_LAVA {
                        continue;
                    }
                    // Vanilla `WalkNodeEvaluator.getBlockPathType` : une porte
                    // fermée est `BLOCKED` (elle bloque le nœud quelle que soit
                    // l'épaisseur de sa forme), une porte ouverte est
                    // franchissable. Toutes les portes (`DoorBlock`) sont
                    // concernées, pas seulement le chêne : villages (essences de
                    // biome) et forteresses (fer).
                    if crate::world::block::is_door(block) {
                        if crate::world::block::property(state, "open") != Some("true") {
                            let door_cell = Aabb {
                                min: Point3::new(x as f32, y as f32, z as f32),
                                max: Point3::new(
                                    x as f32 + 1.0,
                                    y as f32 + 1.0,
                                    z as f32 + 1.0,
                                ),
                            };
                            if aabb.intersects(&door_cell) {
                                return true;
                            }
                        }
                        continue;
                    }
                    for b in block_collision_boxes_for_state(state) {
                        let block_aabb = Aabb {
                            min: Point3::new(
                                x as f32 + b[0],
                                y as f32 + b[1],
                                z as f32 + b[2],
                            ),
                            max: Point3::new(
                                x as f32 + b[3],
                                y as f32 + b[4],
                                z as f32 + b[5],
                            ),
                        };
                        if aabb.intersects(&block_aabb) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// L'AABB du mob (pieds en `(x+0.5, y, z+0.5)`) est-elle libre ?
    fn node_valid(&mut self, x: i32, y: i32, z: i32) -> bool {
        let aabb = Aabb::new(
            Point3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5),
            self.width,
            self.height,
        );
        !self.aabb_blocked(&aabb)
    }

    /// Le bloc sous le nœud est-il porteur (boîte de collision non vide, hors
    /// lave) ? Pour un strider (`lava_ok`), la surface de lave du bloc du nœud
    /// (lave aux pieds, tête hors lave) est un support valide
    /// (`StriderPathNavigation.isStableDestination`).
    fn has_support(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.lava_ok
            && self.block(x, y, z) == BLOCK_LAVA
            && self.block(x, y + 1, z) != BLOCK_LAVA
        {
            return true;
        }
        let below = self.state(x, y - 1, z);
        crate::world::block::block_of_state(below) != BLOCK_LAVA
            && !block_collision_boxes_for_state(below).is_empty()
    }

    /// Un bloc dangereux occupe-t-il les pieds ou la tête du nœud ? La lave du
    /// moteur a une boîte pleine : sans ce garde, le nœud **au-dessus** de la
    /// lave serait valide (support non vide) et un mob terrestre la
    /// traverserait. Pour un strider (`lava_ok`), la lave aux pieds est
    /// autorisée, pas au-dessus.
    fn hazard_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        let feet = self.block(x, y, z) == BLOCK_LAVA;
        let head = self.block(x, y + 1, z) == BLOCK_LAVA;
        if self.lava_ok {
            head
        } else {
            feet || head
        }
    }

    /// Le nœud est-il dans l'eau (pieds ou au-dessus) ? (flottaison autorisée)
    fn water_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.block(x, y, z) == BLOCK_WATER
            || self.block(x, y + 1, z) == BLOCK_WATER
    }

    /// Nœud franchissable **et** reposant sur quelque chose (sol ou eau), hors
    /// lave.
    fn standable(&mut self, x: i32, y: i32, z: i32) -> bool {
        if y <= 1 || y >= crate::world::chunk::CHUNK_SIZE_Y as i32 - 1 {
            return false;
        }
        if self.hazard_at(x, y, z) {
            return false;
        }
        if !self.node_valid(x, y, z) {
            return false;
        }
        self.has_support(x, y, z) || self.water_at(x, y, z)
    }

    /// `floor_node_mode` mémorisé : clé `(x, z, from_y)`.
    fn floor_node(&mut self, x: i32, z: i32, from_y: i32) -> Option<Node> {
        let key = Node::new(x, from_y, z);
        if let Some(found) = self.floors.get(key) {
            return found;
        }
        let mut found = None;
        'search: for d in 0..=MAX_FALL_DISTANCE {
            for y in [from_y + d, from_y - d] {
                if self.standable(x, y, z) {
                    found = Some(Node::new(x, y, z));
                    break 'search;
                }
            }
        }
        self.floors.insert(key, found);
        found
    }

    /// Lissage : retire les nœuds intermédiaires si la ligne droite entre deux
    /// nœuds de même hauteur est libre (échantillonnage par nœuds).
    fn smooth(&mut self, nodes: &mut Vec<Node>) {
        let mut buf = Vec::new();
        self.smooth_with(nodes, &mut buf);
    }

    /// Variante réutilisant `out` comme tampon (aucune allocation quand sa
    /// capacité suffit : cas du scratch de recherche).
    fn smooth_with(&mut self, nodes: &mut Vec<Node>, out: &mut Vec<Node>) {
        if nodes.len() <= 2 {
            return;
        }
        out.clear();
        let mut i = 0usize;
        out.push(nodes[0]);
        while i + 1 < nodes.len() {
            let mut j = nodes.len() - 1;
            while j > i + 1 && !self.straight_walkable(nodes[i], nodes[j]) {
                j -= 1;
            }
            out.push(nodes[j]);
            i = j;
        }
        nodes.clear();
        nodes.extend_from_slice(out);
    }

    /// Ligne droite franchissable entre `a` et `b` (même hauteur uniquement).
    fn straight_walkable(&mut self, a: Node, b: Node) -> bool {
        if a.y != b.y {
            return false;
        }
        let steps = (b.x - a.x).abs().max((b.z - a.z).abs());
        for s in 1..steps {
            let t = s as f32 / steps as f32;
            let x = a.x + ((b.x - a.x) as f32 * t).round() as i32;
            let z = a.z + ((b.z - a.z) as f32 * t).round() as i32;
            if !self.standable(x, a.y, z) {
                return false;
            }
        }
        true
    }
}

/// Vrai si l'AABB du mob touche une boîte de collision de bloc (réutilise
/// `aabb_blocked` : `LongJumpToRandomPos.isClearTransition`).
pub fn aabb_collides(world: &World, aabb: &Aabb) -> bool {
    aabb_blocked(world, aabb)
}

/// L'AABB (dimensions du mob) touche-t-elle une boîte de collision de bloc ?
fn aabb_blocked(world: &World, aabb: &Aabb) -> bool {
    aabb_blocked_with(world, aabb, false)
}

/// Variante `aabb_blocked` : `lava_ok` ignore les boîtes de collision de la
/// lave (`StriderPathNavigation.hasValidPathType` accepte `LAVA`).
fn aabb_blocked_with(world: &World, aabb: &Aabb, lava_ok: bool) -> bool {
    PathAccess::uncached(world, 0.0, 0.0, lava_ok).aabb_blocked(aabb)
}

/// Le bloc sous le nœud est-il porteur ? (voir `PathAccess::has_support`.)
fn has_support(world: &World, x: i32, y: i32, z: i32, lava_ok: bool) -> bool {
    PathAccess::uncached(world, 0.0, 0.0, lava_ok).has_support(x, y, z)
}

/// Un bloc dangereux occupe-t-il les pieds ou la tête du nœud ?
fn hazard_at(world: &World, x: i32, y: i32, z: i32, lava_ok: bool) -> bool {
    PathAccess::uncached(world, 0.0, 0.0, lava_ok).hazard_at(x, y, z)
}

/// Le nœud est-il dans l'eau (pieds ou au-dessus) ?
fn water_at(world: &World, x: i32, y: i32, z: i32) -> bool {
    PathAccess::uncached(world, 0.0, 0.0, false).water_at(x, y, z)
}

/// Nœud franchissable **et** reposant sur quelque chose (sol ou eau), hors
/// lave.
fn standable_mode(
    world: &World,
    width: f32,
    height: f32,
    x: i32,
    y: i32,
    z: i32,
    lava_ok: bool,
) -> bool {
    PathAccess::uncached(world, width, height, lava_ok).standable(x, y, z)
}

/// `standable_mode` sans lave (`lava_ok = false`).
fn standable(world: &World, width: f32, height: f32, x: i32, y: i32, z: i32) -> bool {
    standable_mode(world, width, height, x, y, z, false)
}

/// Cherche le nœud le plus proche de `from_y` en `(x, z)` : hauteur libre
/// (`node_valid`) + support (sol/eau). Fenêtre ±`MAX_FALL_DISTANCE`, en
/// préférant la hauteur la plus proche puis la plus haute.
pub fn floor_node(
    world: &World,
    width: f32,
    height: f32,
    x: i32,
    z: i32,
    from_y: i32,
) -> Option<Node> {
    floor_node_mode(world, width, height, x, z, from_y, false)
}

fn floor_node_mode(
    world: &World,
    width: f32,
    height: f32,
    x: i32,
    z: i32,
    from_y: i32,
    lava_ok: bool,
) -> Option<Node> {
    PathAccess::uncached(world, width, height, lava_ok).floor_node(x, z, from_y)
}

/// Recherche A* bornée d'un chemin de `start` vers `goal` (les deux ajustés
/// sur la grille par `floor_node`) : premier essai à `MAX_EXPLORED_NODES`,
/// second essai élargi à `MAX_EXPLORED_NODES_RETRY` si le budget a été épuisé.
/// `None` si le but est inatteignable.
pub fn find_path(world: &World, width: f32, height: f32, start: Node, goal: Node) -> Option<Path> {
    find_path_for(world, width, height, start, goal, false)
}

/// Tampons réutilisés d'une recherche A* à l'autre (par thread) : tables de
/// lecture du monde, `g`/parents, tas ouvert et tampon de lissage. Évite les
/// allocations par recherche des mobs (mesure `pathfinding_bench`).
#[derive(Default)]
struct SearchScratch {
    states: Vec<Option<(Node, u16)>>,
    floors: Vec<Option<(Node, Option<Node>)>>,
    infos: Vec<Option<(Node, NodeInfo)>>,
    open: Vec<OpenEntry>,
    smooth: Vec<Node>,
}

thread_local! {
    static SEARCH_SCRATCH: std::cell::RefCell<SearchScratch> =
        std::cell::RefCell::new(SearchScratch::default());
}

/// Variante `find_path` avec `lava_ok` (strider : la lave est franchissable).
fn find_path_for(
    world: &World,
    width: f32,
    height: f32,
    start: Node,
    goal: Node,
    lava_ok: bool,
) -> Option<Path> {
    // Les deux essais partagent les caches de lecture du monde (immuable).
    SEARCH_SCRATCH.with(|cell| {
        let Ok(mut scratch) = cell.try_borrow_mut() else {
            let mut access = PathAccess::new(world, width, height, lava_ok);
            return find_path_with_access(&mut access, start, goal, MAX_EXPLORED_NODES)
                .or_else(|| {
                    find_path_with_access(
                        &mut access,
                        start,
                        goal,
                        MAX_EXPLORED_NODES_RETRY,
                    )
                });
        };
        let states = std::mem::take(&mut scratch.states);
        let floors = std::mem::take(&mut scratch.floors);
        let mut access =
            PathAccess::from_scratch(world, width, height, lava_ok, states, floors);
        let result = find_path_with_access_scratch(
            &mut access,
            start,
            goal,
            MAX_EXPLORED_NODES,
            &mut scratch,
        )
        .or_else(|| {
            find_path_with_access_scratch(
                &mut access,
                start,
                goal,
                MAX_EXPLORED_NODES_RETRY,
                &mut scratch,
            )
        });
        let (states, floors) = access.into_scratch();
        scratch.states = states;
        scratch.floors = floors;
        result
    })
}

/// A* borné à `budget` nœuds développés (cœur de `find_path`).
pub fn find_path_budget(
    world: &World,
    width: f32,
    height: f32,
    start: Node,
    goal: Node,
    budget: usize,
) -> Option<Path> {
    find_path_budget_for(world, width, height, start, goal, budget, false)
}

fn find_path_budget_for(
    world: &World,
    width: f32,
    height: f32,
    start: Node,
    goal: Node,
    budget: usize,
    lava_ok: bool,
) -> Option<Path> {
    let mut access = PathAccess::new(world, width, height, lava_ok);
    find_path_with_access(&mut access, start, goal, budget)
}

/// Coût enregistré pour un nœud de la frontière (`g` + parent).
#[derive(Clone, Copy)]
struct NodeInfo {
    g: f32,
    parent: Option<Node>,
}

fn find_path_with_access(
    access: &mut PathAccess<'_>,
    start: Node,
    goal: Node,
    budget: usize,
) -> Option<Path> {
    let mut scratch = SearchScratch::default();
    find_path_with_access_scratch(access, start, goal, budget, &mut scratch)
}

fn find_path_with_access_scratch(
    access: &mut PathAccess<'_>,
    start: Node,
    goal: Node,
    budget: usize,
    scratch: &mut SearchScratch,
) -> Option<Path> {
    let start = access.floor_node(start.x, start.z, start.y)?;
    let goal = access.floor_node(goal.x, goal.z, goal.y)?;
    if start == goal {
        return Some(Path::new(vec![goal]));
    }

    let h = |n: Node| n.manhattan(goal) as f32 * HEURISTIC_WEIGHT;
    let mut open_vec = std::mem::take(&mut scratch.open);
    open_vec.clear();
    let mut open: BinaryHeap<OpenEntry> = BinaryHeap::from(open_vec);
    let mut infos: NodeMap<NodeInfo> =
        NodeMap::from_scratch(std::mem::take(&mut scratch.infos), 64);
    infos.insert(
        start,
        NodeInfo {
            g: 0.0,
            parent: None,
        },
    );
    open.push(OpenEntry {
        f: h(start),
        node: start,
    });

    let mut explored = 0usize;
    let result = loop {
        let Some(OpenEntry { node, .. }) = open.pop() else {
            break None;
        };
        if node == goal {
            let mut nodes = reconstruct(&infos, node, start);
            nodes.remove(0); // le nœud de départ n'est pas une étape
            if nodes.len() > MAX_PATH_NODES {
                nodes.truncate(MAX_PATH_NODES);
            }
            access.smooth_with(&mut nodes, &mut scratch.smooth);
            break Some(Path::new(nodes));
        }
        explored += 1;
        if explored > budget {
            break None;
        }
        let g_node = infos.get(node).map_or(f32::INFINITY, |info| info.g);
        for (dx, dz) in DIRECTIONS {
            let (nx, nz) = (node.x + dx, node.z + dz);
            let Some(next) = access.floor_node(nx, nz, node.y) else {
                continue;
            };
            let dy = next.y - node.y;
            if dy > MAX_CLIMB || dy < -MAX_FALL_DISTANCE {
                continue; // montée impossible / chute trop profonde
            }
            let mut cost = 1.0;
            if access.water_at(next.x, next.y, next.z) {
                cost += WATER_MALUS;
            }
            let ng = g_node + cost;
            let old_g = infos.get(next).map_or(f32::INFINITY, |info| info.g);
            if ng + 1.0e-4 < old_g {
                infos.insert(
                    next,
                    NodeInfo {
                        g: ng,
                        parent: Some(node),
                    },
                );
                open.push(OpenEntry {
                    f: ng + h(next),
                    node: next,
                });
            }
        }
    };
    scratch.infos = infos.into_scratch();
    scratch.open = open.into_vec();
    result
}

/// Remonte la chaîne des parents jusqu'au départ (chemin départ → but).
fn reconstruct(infos: &NodeMap<NodeInfo>, mut cur: Node, start: Node) -> Vec<Node> {
    let mut out = vec![cur];
    while cur != start {
        match infos.get(cur).and_then(|info| info.parent) {
            Some(p) => {
                cur = p;
                out.push(cur);
            }
            None => break, // ne devrait pas arriver (garde-fou)
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_LAVA, BLOCK_OAK_STAIRS, BLOCK_STONE};

    const W: f32 = 0.6;
    const H: f32 = 1.95;

    /// Sol de pierre à y=299 sur 32×32 (4 chunks), au-dessus du terrain généré.
    fn flat_world() -> World {
        let mut world = World::with_seed(21);
        for cx in 0..=1 {
            for cz in 0..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..32 {
            for z in 0..32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    fn path_len(path: &Path) -> usize {
        path.nodes.len()
    }

    /// Le lissage peut réduire un chemin à très peu de nœuds : ce test fixe le
    /// nombre de nœuds d'un chemin lissé simple (documentation du lissage).
    /// Les tampons thread-local de recherche sont vidés entre deux appels :
    /// des recherches successives (succès, échec, succès) donnent exactement
    /// les mêmes chemins qu'un appel isolé.
    #[test]
    fn recherches_successives_sans_etat_residuel() {
        let mut world = flat_world();
        for y in 300..=302 {
            for z in 0..=8 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let a = Node::new(5, 300, 4);
        let b = Node::new(15, 300, 4);
        let first = find_path(&world, W, H, a, b).expect("premier chemin");
        assert!(find_path(&world, W, H, Node::new(5, 300, 5), Node::new(20, 300, 20))
            .is_some());
        let second = find_path(&world, W, H, a, b).expect("second chemin");
        assert_eq!(first.nodes, second.nodes);
        let c = Node::new(4, 300, 4);
        let d = Node::new(14, 300, 4);
        let p1 = find_path(&world, W, H, c, d).expect("chemin simple");
        let p2 = find_path(&world, W, H, c, d).expect("chemin simple répété");
        assert_eq!(p1.nodes, p2.nodes);
    }

    #[test]
    fn lissage_compte_les_noeuds() {
        let world = flat_world();
        let path = find_path(&world, W, H, Node::new(4, 300, 4), Node::new(10, 300, 4)).unwrap();
        assert_eq!(path_len(&path), 2);
    }

    /// A* : chemin autour d'un mur (le chemin direct est bloqué). Le chemin est
    /// lissé : il peut ne garder que quelques nœuds, mais doit passer par le
    /// sud du mur (z > 8).
    #[test]
    fn chemin_autour_d_un_mur() {
        let mut world = flat_world();
        // Mur plein de z=0 à z=8 à x=10 (bloquant, hauteur 3).
        for y in 300..=302 {
            for z in 0..=8 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let path = find_path(&world, W, H, Node::new(5, 300, 4), Node::new(15, 300, 4))
            .expect("un chemin doit exister autour du mur");

        assert_eq!(path.last(), Some(Node::new(15, 300, 4)));
        assert!(
            path.nodes.iter().any(|n| n.z > 8),
            "le chemin doit passer au sud du mur : {:?}",
            path.nodes
        );
        // Tous les nœuds sont franchissables et le mur n'est jamais traversé.
        for n in &path.nodes {
            assert!(
                standable(&world, W, H, n.x, n.y, n.z),
                "{n:?} non franchissable"
            );
            assert_ne!((n.x, n.z), (10, 4), "le chemin traverse le mur : {n:?}");
        }
    }

    /// Chute > 4 : le fond d'un trou de 5 blocs n'est pas atteignable (le nœud
    /// du fond existe mais aucune arête ne descend de plus de 4 blocs).
    #[test]
    fn pas_de_chemin_vers_un_trou_profond() {
        let mut world = flat_world();
        // Trou de 5 blocs en (10, 8) : sol de 295 à 299 retiré, fond à 294.
        for y in 295..=299 {
            world.set_block_world(10, y, 8, 0);
        }
        world.set_block_world(10, 294, 8, BLOCK_STONE); // fond du trou
                                                        // Le nœud du fond est valide (hauteur libre + support)…
        assert!(standable(&world, W, H, 10, 295, 8));
        // … mais inaccessible : la chute de 5 blocs est refusée.
        assert!(
            find_path(&world, W, H, Node::new(5, 300, 8), Node::new(10, 295, 8)).is_none(),
            "un trou de 5 blocs doit être inaccessible"
        );
    }

    /// Chute de 4 blocs : autorisée (limite Vanilla).
    #[test]
    fn trou_de_4_blocs_autorise() {
        let mut world = flat_world();
        // Trou de 4 blocs en (10, 8) : sol de 296 à 299 retiré, fond à 295.
        for y in 296..=299 {
            world.set_block_world(10, y, 8, 0);
        }
        world.set_block_world(10, 295, 8, BLOCK_STONE); // fond du trou
        let goal = Node::new(10, 296, 8);
        let path = find_path(&world, W, H, Node::new(5, 300, 8), goal)
            .expect("une chute de 4 blocs doit être autorisée");
        assert_eq!(path.last(), Some(goal));
    }

    /// Lissage : une ligne droite dégagée se réduit à deux nœuds (le premier
    /// pas et l'arrivée).
    #[test]
    fn lissage_supprime_les_noeuds_intermediaires() {
        let world = flat_world();
        let path = find_path(&world, W, H, Node::new(4, 300, 4), Node::new(14, 300, 4)).unwrap();
        assert_eq!(
            path.nodes,
            vec![Node::new(5, 300, 4), Node::new(14, 300, 4)],
            "chemin lissé"
        );
    }

    /// But enfermé : aucun chemin (recherche bornée, pas de panique).
    #[test]
    fn but_enferme_renvoie_none() {
        let mut world = flat_world();
        // Coque de pierre autour de (20, 300, 20) sur toute la hauteur utile.
        for x in 19..=21 {
            for z in 19..=21 {
                for y in 300..=302 {
                    if (x, z) != (20, 20) {
                        world.set_block_world(x, y, z, BLOCK_STONE);
                    }
                }
            }
        }
        assert!(
            find_path(&world, W, H, Node::new(5, 300, 5), Node::new(20, 300, 20)).is_none(),
            "but enfermé : pas de chemin"
        );
    }

    /// Marche d'un bloc : le chemin monte par saut (nœud à y+1).
    #[test]
    fn montee_d_un_bloc() {
        let mut world = flat_world();
        for z in 0..32 {
            world.set_block_world(10, 300, z, BLOCK_STONE);
        }
        let goal = Node::new(13, 300, 4);
        let path = find_path(&world, W, H, Node::new(8, 300, 4), goal)
            .expect("la marche d'un bloc doit être franchie");
        assert_eq!(path.last(), Some(goal));
        assert!(
            path.nodes.iter().any(|n| n.y == 301),
            "le chemin doit passer au-dessus de la marche : {:?}",
            path.nodes
        );
    }

    /// Mur long (20 blocs) : le détour (~207 nœuds) dépasse le budget de base
    /// (200) — le second essai élargi le trouve ; un budget minuscule échoue.
    #[test]
    fn mur_long_detour_par_second_essai() {
        let mut world = flat_world();
        for y in 300..=302 {
            for z in 0..=19 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let start = Node::new(5, 300, 4);
        let goal = Node::new(15, 300, 4);
        // Budget minuscule : échec borné (pas de panique, pas de boucle).
        assert!(find_path_budget(&world, W, H, start, goal, 8).is_none());
        // `find_path` (deux essais bornés) contourne le mur.
        let path = find_path(&world, W, H, start, goal).expect("détour long");
        assert_eq!(path.last(), Some(goal));
        assert!(
            path.nodes.iter().any(|n| n.z >= 20),
            "le détour doit passer au sud du mur : {:?}",
            path.nodes
        );
    }

    /// `PathNavigation` : suit le chemin et avance au fur et à mesure.
    #[test]
    fn navigation_suit_le_chemin() {
        let world = flat_world();
        let mut nav = PathNavigation::new();
        let mut pos = Vector3::new(4.5, 300.0, 4.5);
        let goal = Node::new(14, 300, 4);
        assert!(nav.ensure_path(&world, W, H, pos, goal));
        let mut ticks = 0;
        while ticks < 300 {
            if !nav.ensure_path(&world, W, H, pos, goal) {
                break;
            }
            let (desired, jump) = nav.follow(pos, true, 0.23, W);
            assert!(!jump, "pas de saut sur du plat");
            if desired.magnitude2() < 1.0e-9 {
                break;
            }
            pos += desired;
            ticks += 1;
        }
        assert!(ticks < 300, "le suivi doit se terminer");
        assert!(
            (pos.x - 14.5).abs() < 1.05 && (pos.z - 4.5).abs() < 1.05,
            "arrivé près du but (rayon d'avance) : {pos:?}"
        );
    }

    /// Blocage : un chemin dont le mob ne peut pas bouger est abandonné.
    #[test]
    fn blocage_abandonne_le_chemin() {
        let world = flat_world();
        let mut nav = PathNavigation::new();
        let pos = Vector3::new(4.5, 300.0, 4.5);
        assert!(nav.ensure_path(&world, W, H, pos, Node::new(14, 300, 4)));
        // Position figée (mob bloqué) : après STUCK_LIMIT_TICKS, chemin nul.
        for _ in 0..STUCK_LIMIT_TICKS {
            nav.follow(pos, true, 0.23, W);
        }
        assert!(nav.path.is_none(), "le chemin doit être abandonné");
    }

    /// Nœud valide selon les boîtes de collision : un bloc plein aux pieds
    /// invalide le nœud, l'air au-dessus est valide.
    #[test]
    fn validite_des_noeuds_selon_les_boites() {
        let mut world = flat_world();
        world.set_block_world(8, 300, 8, BLOCK_STONE); // cube dans l'espace des pieds
        assert!(!standable(&world, W, H, 8, 300, 8), "cube aux pieds");
        assert!(standable(&world, W, H, 8, 301, 8), "sur le cube");
        // Un nœud sans support (colonne vide) n'est pas un nœud.
        for y in 295..=299 {
            world.set_block_world(20, y, 20, 0);
        }
        assert!(!standable(&world, W, H, 20, 299, 20), "pas de support");
    }

    /// Lave : aucun nœud au-dessus (le support lave est refusé) ni dedans, donc
    /// aucune traversée — un mob terrestre ne marche pas sur la lave
    /// (`BlockPathTypes.LAVA`).
    #[test]
    fn lave_infranchissable() {
        let mut world = flat_world();
        for x in 12..=14 {
            for z in 0..32 {
                world.set_block_world(x, 299, z, BLOCK_LAVA);
                world.set_block_world(x, 300, z, BLOCK_LAVA);
            }
        }
        assert!(!standable(&world, W, H, 13, 301, 4), "au-dessus de la lave");
        assert!(
            find_path(&world, W, H, Node::new(8, 300, 4), Node::new(18, 300, 4)).is_none(),
            "la tranchée de lave doit être infranchissable"
        );
    }

    /// Largeur d'entité : une ouverture de 1 bloc laisse passer la poule
    /// (0.4) mais pas l'araignée (1.4) — `node_valid` teste l'AABB réelle.
    #[test]
    fn largeur_d_entite_limite_le_passage() {
        let mut world = flat_world();
        // Mur x=10 sur toute la profondeur, ouverture 1×2 en z=16.
        for z in 0..32 {
            for y in 300..=302 {
                let open = z == 16 && y <= 301;
                world.set_block_world(10, y, z, if open { BLOCK_AIR } else { BLOCK_STONE });
            }
        }
        let start = Node::new(5, 300, 16);
        let goal = Node::new(15, 300, 16);
        let chicken_w = 0.4;
        let chicken_h = 0.7;
        assert!(
            find_path(&world, chicken_w, chicken_h, start, goal).is_some(),
            "la poule passe par l'ouverture d'un bloc"
        );
        let spider_w = 1.4;
        let spider_h = 0.9;
        assert!(
            find_path(&world, spider_w, spider_h, start, goal).is_none(),
            "l'araignée (1.4 de large) ne passe pas"
        );
    }

    /// Hauteur d'entité : une ouverture d'un bloc de haut passe la poule mais
    /// pas la vache (1.4) — l'AABB de tête est testée.
    #[test]
    fn hauteur_d_entite_limite_le_passage() {
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                let open = z == 16 && y == 300;
                world.set_block_world(10, y, z, if open { BLOCK_AIR } else { BLOCK_STONE });
            }
        }
        let start = Node::new(5, 300, 16);
        let goal = Node::new(15, 300, 16);
        assert!(find_path(&world, 0.4, 0.7, start, goal).is_some(), "poule");
        assert!(
            find_path(&world, 0.9, 1.4, start, goal).is_none(),
            "vache : 1.4 de haut"
        );
    }

    /// Toutes les portes (`DoorBlock`) bloquent fermées et laissent passer
    /// ouvertes — pas seulement le chêne (villages d'essences variées,
    /// forteresses en fer).
    #[test]
    fn portes_de_toutes_essences() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let spruce = crate::minecraft_data::id_by_name("spruce_door").expect("spruce_door");
        let iron = crate::minecraft_data::id_by_name("iron_door").expect("iron_door");
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let start = Node::new(7, 300, 8);
        let goal = Node::new(17, 300, 8);
        let door = |block, open: bool| {
            let open = if open { "true" } else { "false" };
            let lower = crate::world::block::state_with(
                block,
                &[("half", "lower"), ("facing", "east"), ("open", open)],
            )
            .unwrap();
            let upper = crate::world::block::state_with(
                block,
                &[("half", "upper"), ("facing", "east"), ("open", open)],
            )
            .unwrap();
            (lower, upper)
        };

        let (lower, upper) = door(spruce, false);
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);
        assert!(
            find_path(&world, W, H, start, goal).is_none(),
            "porte en sapin fermée : bloquante"
        );
        let (lower, upper) = door(spruce, true);
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);
        assert!(
            find_path(&world, W, H, start, goal).is_some(),
            "porte en sapin ouverte : franchissable"
        );

        let (lower, upper) = door(iron, false);
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);
        assert!(
            find_path(&world, W, H, start, goal).is_none(),
            "porte en fer fermée : bloquante"
        );
        let (lower, upper) = door(iron, true);
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);
        assert!(
            find_path(&world, W, H, start, goal).is_some(),
            "porte en fer ouverte : franchissable"
        );
        assert!(crate::world::block::is_door(iron));
        assert!(
            !crate::world::block::is_wooden_door(iron),
            "le fer n'est ni cassable ni ouvrable par l'IA"
        );
    }

    /// Escalier en pierre : le sommet de chaque marche est un nœud (hauteur
    /// pleine), la montée puis la descente sont franchissables.
    #[test]
    fn escalier_est_franchissable() {
        let mut world = flat_world();
        // Crête continue sur z : le passage doit monter puis descendre.
        for z in 0..32 {
            for (x, y) in [(10, 300), (11, 301), (12, 302), (13, 301), (14, 300)] {
                world.set_block_world(x, y, z, BLOCK_OAK_STAIRS);
            }
        }
        let goal = Node::new(17, 300, 8);
        let path = find_path(&world, W, H, Node::new(7, 300, 8), goal)
            .expect("l'escalier doit être franchissable");
        assert_eq!(path.last(), Some(goal));
        assert!(
            path.nodes.iter().any(|n| n.y > 300),
            "le chemin monte sur les marches : {:?}",
            path.nodes
        );
    }

    /// `can_reach_direction` (`GhastMoveControl.canReach`) : un mur bloque la
    /// ligne de vol, l'air libre la laisse passer ; `FlyingPathNavigation`
    /// s'arrête si la ligne directe est bloquée et conserve cible +
    /// `speedModifier` sinon.
    #[test]
    fn ligne_de_vol_libre_et_flying_path_navigation() {
        let mut world = flat_world();
        let aabb = |pos: Vector3<f32>| Aabb::new(Point3::new(pos.x, pos.y, pos.z), 0.9, 0.9);
        let from: Vector3<f32> = Vector3::new(4.5, 302.0, 8.5);
        let to: Vector3<f32> = Vector3::new(16.5, 302.0, 8.5);
        let dir = (to - from).normalize();
        let dist = (to - from).magnitude().ceil() as i32 + 1;
        assert!(
            can_reach_direction(&world, &aabb(from), dir, dist),
            "air libre"
        );

        // Mur plein de x=10 (y 300..=303).
        for y in 300..=303 {
            for z in 0..32 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        assert!(
            !can_reach_direction(&world, &aabb(from), dir, dist),
            "mur bloquant"
        );

        let mut nav = FlyingPathNavigation::new();
        nav.move_to(to, 1.5);
        assert!(!nav.is_done());
        assert!(
            nav.tick(&world, &aabb(from), from).is_none(),
            "ligne bloquée → navigation arrêtée"
        );
        assert!(nav.is_done());

        // Au-dessus du mur : ligne libre, cible et speedModifier conservés.
        let high_from = Vector3::new(4.5, 305.0, 8.5);
        let high_to = Vector3::new(16.5, 305.0, 8.5);
        nav.move_to(high_to, 0.75);
        let (target, speed) = nav
            .tick(&world, &aabb(high_from), high_from)
            .expect("ligne libre au-dessus du mur");
        assert_eq!(target, high_to);
        assert_eq!(speed, 0.75);
        nav.stop();
        assert!(nav.is_done());
    }
    /// `StriderPathNavigation` : la lave est un support valide seulement avec
    /// `lava_ok` ; `avoid_sun` tronque le chemin au premier nœud à ciel ouvert
    /// depuis un départ ombragé.
    #[test]
    fn lave_strider_et_evitement_du_soleil() {
        // Couloir (z=3..5) avec une nappe de lave x=6..9 au niveau des pieds.
        let mut world = flat_world();
        for x in 0..32 {
            for y in 300..=302 {
                world.set_block_world(x, y, 3, BLOCK_STONE);
                world.set_block_world(x, y, 5, BLOCK_STONE);
            }
        }
        for x in 6..=9 {
            world.set_block_world(x, 300, 4, BLOCK_LAVA);
        }
        let start = Node::new(2, 300, 4);
        let goal = Node::new(14, 300, 4);
        assert!(
            find_path_for(&world, W, H, start, goal, false).is_none(),
            "un mob terrestre ne traverse pas la lave"
        );
        let path = find_path_for(&world, W, H, start, goal, true)
            .expect("chemin du strider sur la lave");
        assert!(path.nodes.iter().all(|n| standable_mode(
            &world, W, H, n.x, n.y, n.z, true
        )));
        // Squelette : toit ombragé x<=6, ciel ouvert au-delà.
        let mut world = flat_world();
        for x in 0..=6 {
            for z in 0..32 {
                world.set_block_world(x, 304, z, BLOCK_STONE);
            }
        }
        let pos = Vector3::new(4.5, 300.0, 4.5);
        let goal = Node::new(10, 300, 4);
        let mut nav = PathNavigation::new();
        assert!(nav.ensure_path(&world, W, H, pos, goal));
        assert!(
            nav.path.as_ref().unwrap().nodes.iter().any(|n| n.x >= 9),
            "sans avoid_sun le chemin atteint le but"
        );
        let mut sk = PathNavigation::new();
        sk.avoid_sun = true;
        let _ = sk.ensure_path(&world, W, H, pos, goal);
        let kept = &sk.path.as_ref().unwrap().nodes;
        assert!(
            kept.iter().all(|n| n.x < 7) && !kept.iter().any(|n| n.x >= 9),
            "le chemin s'arrête avant le premier nœud à ciel ouvert : {:?}",
            kept
        );
    }

    /// Mesure reproductible du coût A* (`#[ignore]` : dépend de la machine).
    /// Lancer avec `cargo test --bin minecraft_rs --profile test pathfinding_bench -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn pathfinding_bench() {
        use std::time::Instant;
        let mut world = flat_world();
        // Mur long (20 blocs) : déclenche le second essai élargi (~207 nœuds).
        for y in 300..=302 {
            for z in 0..=19 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        // Quelques piliers pour diversifier les détours.
        for &(px, pz) in &[(20, 6), (20, 14), (24, 10), (26, 20), (14, 24)] {
            for y in 300..=302 {
                world.set_block_world(px, y, pz, BLOCK_STONE);
            }
        }
        let queries = [
            (Node::new(5, 300, 4), Node::new(15, 300, 4)),
            (Node::new(2, 300, 2), Node::new(29, 300, 29)),
            (Node::new(18, 300, 2), Node::new(18, 300, 26)),
            (Node::new(5, 300, 18), Node::new(29, 300, 8)),
            (Node::new(3, 300, 28), Node::new(30, 300, 3)),
        ];
        // Échauffement (un chemin par requête, vérifie aussi l'existence).
        for &(a, b) in &queries {
            let p = find_path(&world, W, H, a, b).expect("chemin du banc");
            assert_eq!(p.last(), Some(b));
        }
        let rounds = 40usize;
        let start = Instant::now();
        let mut nodes = 0usize;
        let mut solved = 0usize;
        for _ in 0..rounds {
            for &(a, b) in &queries {
                if let Some(p) = find_path(&world, W, H, a, b) {
                    solved += 1;
                    nodes += p.nodes.len();
                }
            }
        }
        let elapsed = start.elapsed();
        let total = rounds * queries.len();
        println!(
            "[pathfinding_bench] {total} recherches : {:.3} ms/recherche ({:.2} ms total), {} résolues, {} nœuds",
            elapsed.as_secs_f64() * 1000.0 / total as f64,
            elapsed.as_secs_f64() * 1000.0,
            solved,
            nodes
        );
    }

}
