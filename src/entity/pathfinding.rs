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
//     résultats `floor_node_mode(x, z, from_y)` ; le vol lit une table dense
//     par état (type brut + danger de voisinage) et un tableau de malus
//     précompensés (`PATH_STATE_TABLE`, `FlyAccess::malus_table`) ; les deux essais de
//     `find_path` partagent ces caches (`World` immuable pendant la
//     recherche). Tampons réutilisés par thread (`SearchScratch` : tables
//     `NodeMap`, tas ouvert, tampon de lissage) y compris pour les sondages
//     budgétés (`find_path_budget`/`find_swim_path_budget`) et les recherches
//     volantes/aquatiques ; chaque `NodeMap` porte une génération (réutilisation
//     sans remplissage O(capacité), entrées d'une génération antérieure vues
//     comme vides). Les requêtes ponctuelles (`aabb_collides`,
//     `standable_mode`, `floor_node_mode`…) utilisent `PathAccess::uncached`
//     (aucune allocation). Mesures reproductibles : `pathfinding_bench`,
//     `fly_pathfinding_bench`, `swim_pathfinding_bench`,
//     `budget_pathfinding_bench` ;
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
//   - `FlyingPathNavigation` : `FlyNodeEvaluator` 3D porté (`pathfinding::
//     FlyAccess` / `find_fly_path`) — grille 26 voisins, `BlockPathTypes` et
//     malus Vanilla, boîte d'entité `floor(width+1)` × `floor(height+1)`,
//     `checkNeighbourBlocks`, heuristique euclidienne ×1.5, budget borné. La
//     ligne de vol libre reste un raccourci exact quand elle est dégagée
//     (`can_reach_direction`, port de `GhastMoveControl.canReach`), sinon le
//     chemin A* est suivi (`FlyingPathNavigation.java`). Écarts documentés :
//     les tags `#fences`/`#walls`/`#trapdoors`/`#fire` sont approchés par les
//     noms Prismarine (`*_fence`, `*_wall`, `*_trapdoor`, `fire`/`soul_fire`)
//     et le PRNG des candidats de départ du petit mob n'est pas utilisé
//     (départ = case du mob, écart sans effet pour les mobs volants dont la
//     taille ≤ 1 passe partout ailleurs).
//   - `WaterBoundPathNavigation` / `SwimNodeEvaluator` : navigation aquatique
//     (poissons, calmars, dauphin, gardien, têtard) portée dans
//     `pathfinding::SwimAccess` / `find_swim_path` + les drapeaux
//     `PathNavigation::water_bound` et `allow_breaching` (dauphin) :
//     - classement `getBlockPathType` (boîte d'entité `floor(bb+1)` : eau
//       (`FluidTags.WATER`, bloc waterloggé compris) → `WATER` ; air sans
//       fluide au-dessus d'eau → `BREACH` ; tout le reste → `BLOCKED`) ;
//     - `findAcceptedNode` : `WATER` accepté, `BREACH` seulement si
//       `allow_breaching`, `costMalus = max(0, malus)` + 8 si le fluide de la
//       cellule est vide (`BREACH` = 4 + 8 = 12) ;
//     - `getNeighbors` : 6 cardinaux dans l'ordre Java (`DOWN, UP, NORTH,
//       SOUTH, WEST, EAST`) puis 4 diagonales horizontales
//       (`N+E, E+S, S+W, W+N`) conditionnées aux deux cardinaux acceptés ;
//     - `PathFinder` : distance euclidienne, `g += dist + costMalus`,
//       `h = dist × 1.5`, `walkedDistance < 48`, budget 256 (second essai
//       1024), atteinte à `manhattan ≤ reach_range` ;
//     - `WaterBoundPathNavigation` : `canUpdatePath` = `allow_breaching` ou
//       dans un liquide, `getStart` = `floor(bb.minY + 0.5)`, suivi à
//       `maxDistanceToWaypoint` avec `|dy| < 1`, destination stable =
//       bloc non entièrement plein, pas de saut. Suivi 3D renvoyé par
//       `PathNavigation::follow` (composante `y` consommée par la physique
//       de nage, pas borné à la distance du nœud pour éviter le dépassement
//       avec une vitesse instantanée). Écarts documentés : `getBlockPathType`
//       lit les tags d'eau via `fluid_of_state_or_waterlogged` (pas de tags
//       de blocs), `isStableDestination` teste la boîte de collision pleine,
//       `canMoveDirectly` (coupe de coin) n'est pas utilisé par le suivi
//       moteur, et les budgets sont fixes au lieu de `followRange × 16`.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use cgmath::{InnerSpace, Point3, Vector3};

use crate::physics::collision::block_collision_boxes_for_state;
use crate::physics::{Aabb, EPSILON};
use crate::world::block::{
    block_of_state, is_air_state, is_door, is_wooden_door, property,
};
use crate::minecraft_data::block_name;
use crate::world::chunk::{BLOCK_LAVA, BLOCK_WATER, CHUNK_SIZE_Y};
use crate::world::fluid::{fluid_of_state_or_waterlogged, FluidKind};
use crate::world::world::World;

/// Nœuds développés au maximum par recherche (budget A*, « max ~200 »).
pub const MAX_EXPLORED_NODES: usize = 200;
/// Budget A* volant (`FlyNodeEvaluator` 3D, 26 voisins) : base et second essai.
/// Vanilla `PathFinder.maxVisitedNodes = floor(followRange × 16)` (256 pour 16) ;
/// ces bornes couvrent les murs/détours en 3D sans boucle non bornée.
pub const MAX_FLY_EXPLORED_NODES: usize = 512;
pub const MAX_FLY_EXPLORED_NODES_RETRY: usize = 2048;
/// Distance euclidienne maximale parcourue par un chemin volant (blocs ;
/// `PathFinder.findPath` `maxDistance`, `FOLLOW_RANGE` 16 par défaut).
pub const FLY_MAX_PATH_DISTANCE: f32 = 48.0;
/// Portée d'atteinte par défaut (`FlyingPathNavigation.moveTo` → `createPath(…, 1)`).
pub const FLY_REACH_RANGE: i32 = 1;
/// Budgets A* aquatique (`SwimNodeEvaluator` : `PathFinder` Vanilla
/// `maxVisitedNodes = floor(followRange × 16)` = 256 ; second essai élargi
/// documenté pour couvrir les contours).
pub const MAX_SWIM_EXPLORED_NODES: usize = 256;
pub const MAX_SWIM_EXPLORED_NODES_RETRY: usize = 1024;
/// Distance euclidienne maximale parcourue par un chemin aquatique (blocs).
pub const SWIM_MAX_PATH_DISTANCE: f32 = 48.0;
/// Portée d'atteinte par défaut d'une cible aquatique (`createPath(…, 1)`).
pub const SWIM_REACH_RANGE: i32 = 1;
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
    /// `WaterBoundPathNavigation` : navigation 3D aquatique (poissons, calmars,
    /// dauphin, gardien, têtard) via `SwimNodeEvaluator` (`find_swim_path`).
    pub water_bound: bool,
    /// `WaterBoundPathNavigation.allowBreaching` : le dauphin peut traverser
    /// les cellules `BREACH` (air au-dessus de l'eau).
    pub allow_breaching: bool,
}

/// Vrai si la position du mob (pieds ou mi-hauteur) baigne dans un liquide
/// (eau ou lave) : `WaterBoundPathNavigation.canUpdatePath` =
/// `allowBreaching || isInLiquid()`. Approximation de `Entity.isInLiquid` par
/// les deux blocs couverts par le centre du mob.
fn position_in_liquid(world: &World, pos: Vector3<f32>, height: f32) -> bool {
    let bx = pos.x.floor() as i32;
    let bz = pos.z.floor() as i32;
    let y0 = pos.y.floor() as i32;
    let y1 = (pos.y + height * 0.5).floor() as i32;
    for y in [y0, y1] {
        let state = world.get_state_world(bx, y, bz);
        if fluid_of_state_or_waterlogged(state).is_some() {
            return true;
        }
    }
    false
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
            if self.water_bound {
                // `WaterBoundPathNavigation.createPath` : `canUpdatePath()` =
                // `allowBreaching || isInLiquid()` ; `SwimNodeEvaluator.getStart`
                // = `floor(bb.minY + 0.5)` (le mob peut être à cheval sur deux
                // blocs en nageant).
                let can_update =
                    self.allow_breaching || position_in_liquid(world, pos, height);
                let start = Node::new(
                    pos.x.floor() as i32,
                    (pos.y + 0.5).floor() as i32,
                    pos.z.floor() as i32,
                );
                self.path = if can_update {
                    find_swim_path_with(
                        world,
                        width,
                        height,
                        start,
                        goal,
                        SWIM_REACH_RANGE,
                        self.allow_breaching,
                        SWIM_MAX_PATH_DISTANCE,
                    )
                } else {
                    None
                };
            } else {
                self.path = find_path_for(
                    world,
                    width,
                    height,
                    Node::from_pos(pos),
                    goal,
                    self.walk_on_lava,
                );
            }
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
            Some(p) => {
                if self.water_bound {
                    (pos - p).magnitude()
                } else {
                    (pos.x - p.x).abs() + (pos.z - p.z).abs()
                }
            }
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
        if self.water_bound {
            // `PathNavigation.followThePath` (WaterBoundPathNavigation) :
            // `maxDistanceToWaypoint = bbWidth > 0.75 ? bbWidth/2 : 0.75 -
            // bbWidth/2` ; le nœud est atteint si `|dx|, |dz| < maxDist` et
            // `|dy| < 1`. La destination est le bas du bloc (`Vec3.atBottom
            // CenterOf`), donc le suivi est 3D (pas de saut).
            let max_dist = if width > 0.75 {
                width * 0.5
            } else {
                0.75 - width * 0.5
            };
            let node = loop {
                let Some(path) = &mut self.path else {
                    return (zero, false);
                };
                let Some(node) = path.current() else {
                    return (zero, false);
                };
                let nx = node.x as f32 + 0.5;
                let ny = node.y as f32;
                let nz = node.z as f32 + 0.5;
                if (pos.x - nx).abs() < max_dist
                    && (pos.z - nz).abs() < max_dist
                    && (pos.y - ny).abs() < 1.0
                {
                    path.advance();
                    continue;
                }
                break node;
            };
            let target = Vector3::new(
                node.x as f32 + 0.5,
                node.y as f32,
                node.z as f32 + 0.5,
            );
            let d = target - pos;
            let desired = if d.magnitude2() > 1.0e-6 {
                // Le déplacement moteur est appliqué directement (vitesse =
                // pas par tick) : borner le pas à la distance du nœud évite
                // de le dépasser et d'osciller autour avec une grande
                // `speedModifier` (calmar fuyant ×3).
                let dist = d.magnitude();
                d.normalize() * speed.min(dist)
            } else {
                zero
            };
            return (desired, false);
        }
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

// ───────────────────── FlyNodeEvaluator 3D (mobs volants) ───────────────────
//
// Portage de `net.minecraft.world.level.pathfinder.FlyNodeEvaluator`,
// `BlockPathTypes` et `PathFinder` (1.20.1) :
//   · `BlockPathType` reproduit l'énumération Java et sa table de malus
//     (`BLOCKED -1`, `WATER 8`, `DANGER_FIRE 8`, `DAMAGE_FIRE 16`, …) ;
//   · `FlyAccess` classe une position via `getBlockPathTypeRaw` +
//     l'ajustement `OPEN → WALKABLE` au-dessus d'un sol + `checkNeighbourBlocks`
//     (cactus/baies → `DANGER_OTHER`, feu/lave → `DANGER_FIRE`, eau → `WATER_BORDER`,
//     rosier/flèche → `DAMAGE_CAUTIOUS`), puis agrège la boîte d'entité
//     `entityWidth × entityHeight × entityDepth` (`floor(bb + 1)`) comme
//     `WalkNodeEvaluator.getBlockPathTypes` + `FlyNodeEvaluator.getBlockPathType`
//     (FENCE prioritaire, pire malus, type négatif immédiat, `OPEN` si boîte
//     de largeur 1) ;
//   · `getNeighbors` génère les 26 voisins dans l'ordre exact du Java (6
//     cardinaux, 12 arêtes conditionnées aux cardinaux ouverts et sans malus
//     négatif, 8 coins conditionnés aux 6 voisins précédents), avec les mêmes
//     `hasMalus`/`isOpen` ;
//   · `findAcceptedNode` : `costMalus = max(0, malus)` + `1` si `WALKABLE` ;
//   · `PathFinder` : distance euclidienne, `g = g + distance + costMalus`,
//     `h = distance_euclidienne × 1.5` (départ sans le facteur, comme Java),
//     `walkedDistance < maxDistance`, coût total borné, atteinte quand
//     `distanceManhattan(nœud, cible) <= reachRange` ;
//   · `FlyingPathNavigation` : `setCanPassDoors(true)` (portes ouvertes
//     franchissables, fermées bloquantes), `canOpenDoors = false`,
//     `getEntityPosAtNode` = centre `(x + offset, y, z + offset)` avec
//     `offset = floor(bbWidth + 1) / 2`, avance à `maxDistanceToWaypoint`
//     (`bbWidth > 0.75 ? bbWidth/2 : 0.75 - bbWidth/2`) et `|dy| < 1`.
//
// Écarts documentés : les tags de blocs sont approchés par les noms Prismarine
// (`*_trapdoor`, `*_fence`, `*_wall`, `*_fence_gate`, `*_leaves`, `*_rail`,
// `fire`/`soul_fire` ; `minecraft:` retiré), `isCollisionShapeFullBlock` est
// testé sur la boîte de collision unique `[0,0,0,1,1,1]`, la hauteur minimale
// du monde est `0` (le moteur n'a pas de sections négatives), les candidats de
// départ aléatoires de `FlyNodeEvaluator.getStart` ne sont pas nécessaires
// (le départ est la case du mob). Le raccourci de ligne de vol directe de
// `FlyingPathNavigation` (`canMoveDirectly`) évite l'A* quand la ligne est
// dégagée, sans changer la cible (même comportement observable).

/// `net.minecraft.world.level.pathfinder.BlockPathTypes` (1.20.1) : type d'une
/// cellule de pathfinding et son malus par défaut (`getMalus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockPathType {
    Blocked,
    Open,
    Walkable,
    WalkableDoor,
    Trapdoor,
    PowderSnow,
    DangerPowderSnow,
    Fence,
    Lava,
    Water,
    WaterBorder,
    Rail,
    UnpassableRail,
    DangerFire,
    DamageFire,
    DangerOther,
    DamageOther,
    DoorOpen,
    DoorWoodClosed,
    DoorIronClosed,
    Breach,
    Leaves,
    StickyHoney,
    Cocoa,
    DamageCautious,
}

impl BlockPathType {
    /// Ordre de déclaration Java (`EnumSet` itère dans cet ordre).
    pub const ALL: [BlockPathType; 25] = [
        BlockPathType::Blocked,
        BlockPathType::Open,
        BlockPathType::Walkable,
        BlockPathType::WalkableDoor,
        BlockPathType::Trapdoor,
        BlockPathType::PowderSnow,
        BlockPathType::DangerPowderSnow,
        BlockPathType::Fence,
        BlockPathType::Lava,
        BlockPathType::Water,
        BlockPathType::WaterBorder,
        BlockPathType::Rail,
        BlockPathType::UnpassableRail,
        BlockPathType::DangerFire,
        BlockPathType::DamageFire,
        BlockPathType::DangerOther,
        BlockPathType::DamageOther,
        BlockPathType::DoorOpen,
        BlockPathType::DoorWoodClosed,
        BlockPathType::DoorIronClosed,
        BlockPathType::Breach,
        BlockPathType::Leaves,
        BlockPathType::StickyHoney,
        BlockPathType::Cocoa,
        BlockPathType::DamageCautious,
    ];

    /// `BlockPathTypes.getMalus()`.
    pub const fn malus(self) -> f32 {
        match self {
            BlockPathType::Blocked => -1.0,
            BlockPathType::Open => 0.0,
            BlockPathType::Walkable => 0.0,
            BlockPathType::WalkableDoor => 0.0,
            BlockPathType::Trapdoor => 0.0,
            BlockPathType::PowderSnow => -1.0,
            BlockPathType::DangerPowderSnow => 0.0,
            BlockPathType::Fence => -1.0,
            BlockPathType::Lava => -1.0,
            BlockPathType::Water => 8.0,
            BlockPathType::WaterBorder => 8.0,
            BlockPathType::Rail => 0.0,
            BlockPathType::UnpassableRail => -1.0,
            BlockPathType::DangerFire => 8.0,
            BlockPathType::DamageFire => 16.0,
            BlockPathType::DangerOther => 8.0,
            BlockPathType::DamageOther => -1.0,
            BlockPathType::DoorOpen => 0.0,
            BlockPathType::DoorWoodClosed => -1.0,
            BlockPathType::DoorIronClosed => -1.0,
            BlockPathType::Breach => 4.0,
            BlockPathType::Leaves => -1.0,
            BlockPathType::StickyHoney => 8.0,
            BlockPathType::Cocoa => 0.0,
            BlockPathType::DamageCautious => 0.0,
        }
    }

    #[inline]
    const fn bit(self) -> u32 {
        let mut i = 0;
        while i < Self::ALL.len() {
            // Comparaison par discriminant (const) : `ALL` est dans l'ordre.
            if Self::ALL[i] as u8 == self as u8 {
                return 1 << i;
            }
            i += 1;
        }
        0
    }
}

/// Surcharges de malus par mob (`Mob.setPathfindingMalus`, ex. Perroquet
/// `DANGER_FIRE=-1`, `DAMAGE_FIRE=-1`, `COCOA=-1`).
pub type MalusOverride = (BlockPathType, f32);

fn is_rail_name(name: &str) -> bool {
    matches!(name, "rail" | "powered_rail" | "detector_rail" | "activator_rail")
}

fn is_burning_state(state: u16, block: u16, name: &str) -> bool {
    if block == BLOCK_LAVA {
        return true;
    }
    match name {
        "fire" | "soul_fire" | "magma_block" | "lava_cauldron" => true,
        "campfire" | "soul_campfire" => property(state, "lit") != Some("false"),
        _ => false,
    }
}

fn is_full_collision_state(state: u16) -> bool {
    let boxes = block_collision_boxes_for_state(state);
    boxes.len() == 1 && boxes[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
}

/// Type `getBlockPathTypeRaw` d'un état et danger de voisinage
/// (`checkNeighbourBlocks`) : les deux sont calculés une fois par état dans
/// une table dense, au lieu de relire le nom du bloc et ses propriétés à
/// chaque cellule évaluée par `FlyNodeEvaluator`.
#[derive(Clone, Copy)]
struct PathStateInfo {
    raw: BlockPathType,
    neighbor: Option<BlockPathType>,
}

fn compute_path_state_info(state: u16) -> PathStateInfo {
    let block = block_of_state(state);
    let name: &'static str = block_name(block);
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let fluid = fluid_of_state_or_waterlogged(state);
    // Ordre de `checkNeighbourBlocks` (premier danger rencontré).
    let neighbor = if name == "cactus" || name == "sweet_berry_bush" {
        Some(BlockPathType::DangerOther)
    } else if is_burning_state(state, block, name) {
        Some(BlockPathType::DangerFire)
    } else if fluid == Some(FluidKind::Water) {
        Some(BlockPathType::WaterBorder)
    } else if name == "wither_rose" || name == "pointed_dripstone" {
        Some(BlockPathType::DamageCautious)
    } else {
        None
    };
    let raw = if is_air_state(state) {
        BlockPathType::Open
    } else if name.ends_with("_trapdoor") || name == "lily_pad" || name == "big_dripleaf" {
        BlockPathType::Trapdoor
    } else if name == "powder_snow" {
        BlockPathType::PowderSnow
    } else if name == "cactus" || name == "sweet_berry_bush" {
        BlockPathType::DamageOther
    } else if name == "honey_block" {
        BlockPathType::StickyHoney
    } else if name == "cocoa" {
        BlockPathType::Cocoa
    } else if name == "wither_rose" || name == "pointed_dripstone" {
        BlockPathType::DamageCautious
    } else if fluid == Some(FluidKind::Lava) {
        BlockPathType::Lava
    } else if is_burning_state(state, block, name) {
        BlockPathType::DamageFire
    } else if is_door(block) {
        if property(state, "open") == Some("true") {
            BlockPathType::DoorOpen
        } else if is_wooden_door(block) {
            BlockPathType::DoorWoodClosed
        } else {
            BlockPathType::DoorIronClosed
        }
    } else if is_rail_name(name) {
        BlockPathType::Rail
    } else if name.ends_with("_leaves") {
        BlockPathType::Leaves
    } else if name.ends_with("_fence")
        || name.ends_with("_wall")
        || (name.ends_with("_fence_gate") && property(state, "open") != Some("true"))
    {
        BlockPathType::Fence
    } else if is_full_collision_state(state) {
        BlockPathType::Blocked
    } else if fluid == Some(FluidKind::Water) {
        BlockPathType::Water
    } else {
        BlockPathType::Open
    };
    PathStateInfo { raw, neighbor }
}

static PATH_STATE_TABLE: std::sync::OnceLock<Vec<PathStateInfo>> = std::sync::OnceLock::new();

/// Table dense `état → (type brut, danger de voisinage)`. Construite une seule
/// fois après chargement du registre ; repli direct si les données Prismarine
/// ne sont pas installées (états inconnus).
#[inline]
fn path_state_info(state: u16) -> PathStateInfo {
    if let Some(table) = PATH_STATE_TABLE.get() {
        if let Some(&info) = table.get(state as usize) {
            return info;
        }
    }
    let count = crate::world::block::state_count();
    if count == 0 {
        return compute_path_state_info(state);
    }
    let table = PATH_STATE_TABLE.get_or_init(|| {
        (0..count)
            .map(|s| compute_path_state_info(s as u16))
            .collect()
    });
    table
        .get(state as usize)
        .copied()
        .unwrap_or_else(|| compute_path_state_info(state))
}

/// Évaluateur paresseux des types de cellules (caches par recherche).
struct FlyAccess<'a> {
    world: &'a World,
    entity_width: i32,
    entity_height: i32,
    entity_depth: i32,
    mob_pos: (i32, i32, i32),
    states: NodeMap<u16>,
    cells: NodeMap<BlockPathType>,
    boxed: NodeMap<BlockPathType>,
    /// Table de malus par `BlockPathType` (`ty as usize` = index dans
    /// `BlockPathType::ALL`), surcharges de mob déjà appliquées.
    malus_table: [f32; 25],
}

impl<'a> FlyAccess<'a> {
    fn new(
        world: &'a World,
        width: f32,
        height: f32,
        mob_pos: (i32, i32, i32),
        malus_overrides: Vec<MalusOverride>,
    ) -> Self {
        Self {
            world,
            entity_width: (width + 1.0).floor().max(1.0) as i32,
            entity_height: (height + 1.0).floor().max(1.0) as i32,
            entity_depth: (width + 1.0).floor().max(1.0) as i32,
            mob_pos,
            states: NodeMap::with_capacity(128),
            cells: NodeMap::with_capacity(128),
            boxed: NodeMap::with_capacity(128),
            malus_table: {
                let mut table = [0.0f32; 25];
                for t in BlockPathType::ALL {
                    table[t as usize] = t.malus();
                }
                for (t, m) in &malus_overrides {
                    table[*t as usize] = *m;
                }
                table
            },
        }
    }

    #[inline]
    fn malus(&self, ty: BlockPathType) -> f32 {
        self.malus_table[ty as usize]
    }

    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> u16 {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return 0;
        }
        let key = Node::new(x, y, z);
        if let Some(s) = self.states.get(key) {
            return s;
        }
        let s = self.world.get_state_world(x, y, z);
        self.states.insert(key, s);
        s
    }

    /// `WalkNodeEvaluator.getBlockPathTypeRaw` (tags approchés par noms),
    /// résolu par la table dense d'états.
    #[inline]
    fn raw_type(&mut self, x: i32, y: i32, z: i32) -> BlockPathType {
        let state = self.state(x, y, z);
        path_state_info(state).raw
    }

    /// `WalkNodeEvaluator.checkNeighbourBlocks` (voisins à dx ou dz non nul,
    /// dy ∈ -1..=1, la colonne verticale du centre étant exclue comme Java).
    fn check_neighbour_blocks(&mut self, x: i32, y: i32, z: i32, cur: BlockPathType) -> BlockPathType {
        for l in -1..=1 {
            for i1 in -1..=1 {
                for j1 in -1..=1 {
                    if l == 0 && j1 == 0 {
                        continue;
                    }
                    let state = self.state(x + l, y + i1, z + j1);
                    if let Some(t) = path_state_info(state).neighbor {
                        return t;
                    }
                }
            }
        }
        cur
    }

    /// `FlyNodeEvaluator.getBlockPathType(BlockGetter, x, y, z)` (4 arguments) :
    /// ajustement selon la cellule du dessous puis voisinage.
    fn cell_type(&mut self, x: i32, y: i32, z: i32) -> BlockPathType {
        let key = Node::new(x, y, z);
        if let Some(t) = self.cells.get(key) {
            return t;
        }
        let mut t = self.raw_type(x, y, z);
        if t == BlockPathType::Open && y >= 1 {
            let below = self.raw_type(x, y - 1, z);
            if below != BlockPathType::DamageFire && below != BlockPathType::Lava {
                if below == BlockPathType::DamageOther {
                    t = BlockPathType::DamageOther;
                } else if below == BlockPathType::Cocoa {
                    t = BlockPathType::Cocoa;
                } else if below == BlockPathType::Fence {
                    if (x, y, z) != self.mob_pos {
                        t = BlockPathType::Fence;
                    }
                } else if !matches!(
                    below,
                    BlockPathType::Walkable | BlockPathType::Open | BlockPathType::Water
                ) {
                    t = BlockPathType::Walkable;
                } else {
                    t = BlockPathType::Open;
                }
            } else {
                t = BlockPathType::DamageFire;
            }
        }
        if matches!(t, BlockPathType::Walkable | BlockPathType::Open) {
            t = self.check_neighbour_blocks(x, y, z, t);
        }
        self.cells.insert(key, t);
        t
    }

    /// `WalkNodeEvaluator.evaluateBlockPathType` avec
    /// `canPassDoors = true`, `canOpenDoors = false` (`FlyingPathNavigation`).
    fn evaluate(&mut self, x: i32, y: i32, z: i32, mut t: BlockPathType) -> BlockPathType {
        // canPassDoors = true (`FlyingPathNavigation.createPathFinder`) : une
        // porte ouverte (`DoorOpen`) reste franchissable, une fermée garde son
        // malus négatif. canOpenDoors = false : pas de bascule vers
        // `WALKABLE_DOOR` (`DOOR_WOOD_CLOSED` reste bloquant).
        if t == BlockPathType::Rail {
            let here = self.state(x, y, z);
            let below = self.state(x, y - 1, z);
            if path_state_info(here).raw != BlockPathType::Rail
                && path_state_info(below).raw != BlockPathType::Rail
            {
                t = BlockPathType::UnpassableRail;
            }
        }
        t
    }

    /// `FlyNodeEvaluator.getBlockPathType(BlockGetter, x, y, z, Mob)` (5 args).
    fn boxed_type(&mut self, x: i32, y: i32, z: i32) -> BlockPathType {
        let key = Node::new(x, y, z);
        if let Some(t) = self.boxed.get(key) {
            return t;
        }
        let mut set = 0u32;
        let mut default = BlockPathType::Blocked;
        let (ew, eh, ed) = (self.entity_width, self.entity_height, self.entity_depth);
        for i in 0..ew {
            for j in 0..eh {
                for k in 0..ed {
                    let (cx, cy, cz) = (x + i, y + j, z + k);
                    let mut t = self.cell_type(cx, cy, cz);
                    t = self.evaluate(cx, cy, cz, t);
                    if i == 0 && j == 0 && k == 0 {
                        default = t;
                    }
                    set |= t.bit();
                }
            }
        }
        let out = if set & BlockPathType::Fence.bit() != 0 {
            BlockPathType::Fence
        } else {
            let mut best = BlockPathType::Blocked;
            let mut best_malus = self.malus(BlockPathType::Blocked);
            let mut result = None;
            // Itère les seuls types présents (bits dans l'ordre de `ALL`),
            // sans parcourir les 25 variantes à chaque cellule.
            let mut bits = set;
            while bits != 0 {
                let i = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let Some(&t) = BlockPathType::ALL.get(i) else {
                    break;
                };
                let m = self.malus(t);
                if m < 0.0 {
                    result = Some(t);
                    break;
                }
                if m >= best_malus {
                    best = t;
                    best_malus = m;
                }
            }
            match result {
                Some(t) => t,
                None => {
                    if default == BlockPathType::Open
                        && best_malus == 0.0
                        && self.entity_width <= 1
                    {
                        BlockPathType::Open
                    } else {
                        best
                    }
                }
            }
        };
        self.boxed.insert(key, out);
        out
    }

    /// `FlyNodeEvaluator.findAcceptedNode` : coût du nœud ou `None` si malus < 0.
    fn accepted(&mut self, x: i32, y: i32, z: i32) -> Option<f32> {
        let t = self.boxed_type(x, y, z);
        let f = self.malus(t);
        if f < 0.0 {
            return None;
        }
        let mut cost = f.max(0.0);
        if t == BlockPathType::Walkable {
            cost += 1.0;
        }
        Some(cost)
    }
}

fn euclid(a: Node, b: Node) -> f32 {
    let dx = (b.x - a.x) as f32;
    let dy = (b.y - a.y) as f32;
    let dz = (b.z - a.z) as f32;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn fly_is_open(pos: Node, closed: &NodeMap<bool>) -> bool {
    !closed.get(pos).unwrap_or(false)
}

/// Les 26 voisins de `FlyNodeEvaluator.getNeighbors` (ordre Java exact) :
/// remplit `out` de `(nœud, costMalus)` pour chaque voisin ouvert accepté.
fn fly_neighbors_into(
    access: &mut FlyAccess<'_>,
    node: Node,
    closed: &NodeMap<bool>,
    out: &mut Vec<(Node, f32)>,
) {
    let (x, y, z) = (node.x, node.y, node.z);
    // 6 cardinaux dans l'ordre : +z, -x, +x, -z, +y, -y.
    let card_pos = [
        Node::new(x, y, z + 1),
        Node::new(x - 1, y, z),
        Node::new(x + 1, y, z),
        Node::new(x, y, z - 1),
        Node::new(x, y + 1, z),
        Node::new(x, y - 1, z),
    ];
    let mut card = [None; 6];
    for i in 0..6 {
        card[i] = access.accepted(card_pos[i].x, card_pos[i].y, card_pos[i].z);
    }
    let has_malus = |c: Option<f32>| c.map_or(false, |v| v >= 0.0);
    out.clear();
    for i in 0..6 {
        if card[i].is_some() && fly_is_open(card_pos[i], closed) {
            out.push((card_pos[i], card[i].unwrap()));
        }
    }
    // 12 arêtes : conditions (voisin, cardinal associé).
    let edges: [(Node, usize, usize); 12] = [
        (Node::new(x, y + 1, z + 1), 0, 4),
        (Node::new(x - 1, y + 1, z), 1, 4),
        (Node::new(x + 1, y + 1, z), 2, 4),
        (Node::new(x, y + 1, z - 1), 3, 4),
        (Node::new(x, y - 1, z + 1), 0, 5),
        (Node::new(x - 1, y - 1, z), 1, 5),
        (Node::new(x + 1, y - 1, z), 2, 5),
        (Node::new(x, y - 1, z - 1), 3, 5),
        (Node::new(x + 1, y, z - 1), 3, 2),
        (Node::new(x + 1, y, z + 1), 0, 2),
        (Node::new(x - 1, y, z - 1), 3, 1),
        (Node::new(x - 1, y, z + 1), 0, 1),
    ];
    let mut edge_accepted = [None; 12];
    for i in 0..12 {
        let (p, a, b) = edges[i];
        edge_accepted[i] = access.accepted(p.x, p.y, p.z);
        if edge_accepted[i].is_some()
            && fly_is_open(p, closed)
            && has_malus(card[a])
            && has_malus(card[b])
        {
            out.push((p, edge_accepted[i].unwrap()));
        }
    }
    // 8 coins : node18..node25 du Java (masques de cardinaux et d'arêtes
    // requis, `hasMalus` sur chaque voisin listé).
    // cardinaux : 0=+z, 1=-x, 2=+x, 3=-z, 4=+y, 5=-y.
    // arêtes : 0=+y+z, 1=-x+y, 2=+x+y, 3=+y-z, 4=-y+z, 5=-x-y,
    //          6=+x-y, 7=-y-z, 8=+x-z, 9=+x+z, 10=-x-z, 11=-x+z.
    let corner_specs: [(i32, i32, i32, u32, u32); 8] = [
        // node18 (+x,+y,-z) : node14(8), node3, node2, node4, node9(3), node8(2).
        (x + 1, y + 1, z - 1, 1 << 2 | 1 << 3 | 1 << 4, 1 << 8 | 1 << 3 | 1 << 2),
        // node19 (+x,+y,+z) : node15(9), node, node2, node4, node6(0), node8(2).
        (x + 1, y + 1, z + 1, 1 << 0 | 1 << 2 | 1 << 4, 1 << 9 | 1 << 0 | 1 << 2),
        // node20 (-x,+y,-z) : node16(10), node3, node1, node4, node9(3), node7(1).
        (x - 1, y + 1, z - 1, 1 << 1 | 1 << 3 | 1 << 4, 1 << 10 | 1 << 3 | 1 << 1),
        // node21 (-x,+y,+z) : node17(11), node, node1, node4, node6(0), node7(1).
        (x - 1, y + 1, z + 1, 1 << 0 | 1 << 1 | 1 << 4, 1 << 11 | 1 << 0 | 1 << 1),
        // node22 (+x,-y,-z) : node14(8), node3, node2, node5, node13(7), node12(6).
        (x + 1, y - 1, z - 1, 1 << 2 | 1 << 3 | 1 << 5, 1 << 8 | 1 << 3 | 1 << 7 | 1 << 6),
        // node23 (+x,-y,+z) : node15(9), node, node2, node5, node10(4), node12(6).
        (x + 1, y - 1, z + 1, 1 << 0 | 1 << 2 | 1 << 5, 1 << 9 | 1 << 0 | 1 << 4 | 1 << 6),
        // node24 (-x,-y,-z) : node16(10), node3, node1, node5, node13(7), node11(5).
        (x - 1, y - 1, z - 1, 1 << 1 | 1 << 3 | 1 << 5, 1 << 10 | 1 << 3 | 1 << 7 | 1 << 5),
        // node25 (-x,-y,+z) : node17(11), node, node1, node5, node10(4), node11(5).
        (x - 1, y - 1, z + 1, 1 << 0 | 1 << 1 | 1 << 5, 1 << 11 | 1 << 0 | 1 << 4 | 1 << 5),
    ];
    for (cx, cy, cz, cards_mask, edges_mask) in corner_specs {
        let p = Node::new(cx, cy, cz);
        let acc = access.accepted(cx, cy, cz);
        let cards_ok = (0..6).all(|c| cards_mask & (1 << c) == 0 || has_malus(card[c]));
        let edges_ok =
            (0..12).all(|e| edges_mask & (1 << e) == 0 || has_malus(edge_accepted[e]));
        if acc.is_some() && fly_is_open(p, closed) && cards_ok && edges_ok {
            out.push((p, acc.unwrap()));
        }
    }
}

#[derive(Clone, Copy)]
struct FlyNodeInfo {
    g: f32,
    walked: f32,
    parent: Option<Node>,
}

/// Recherche A* 3D (`FlyNodeEvaluator` + `PathFinder`) : départ et cible sont
/// des cases de la grille (pieds du mob volant).
pub fn find_fly_path(
    world: &World,
    width: f32,
    height: f32,
    mob_pos: [i32; 3],
    start: Node,
    goal: Node,
    reach_range: i32,
) -> Option<Path> {
    find_fly_path_with(
        world,
        width,
        height,
        mob_pos,
        start,
        goal,
        reach_range,
        &[],
        FLY_MAX_PATH_DISTANCE,
    )
}

/// Variante complète (surcharges de malus par mob, distance maximale).
pub fn find_fly_path_with(
    world: &World,
    width: f32,
    height: f32,
    mob_pos: [i32; 3],
    start: Node,
    goal: Node,
    reach_range: i32,
    malus_overrides: &[MalusOverride],
    max_distance: f32,
) -> Option<Path> {
    let mut access = FlyAccess::new(
        world,
        width,
        height,
        (mob_pos[0], mob_pos[1], mob_pos[2]),
        malus_overrides.to_vec(),
    );
    if access.accepted(start.x, start.y, start.z).is_none() {
        return None;
    }
    if start.manhattan(goal) <= reach_range {
        return Some(Path::new(vec![goal]));
    }
    let res = SEARCH_SCRATCH.with(|cell| {
        let Ok(mut scratch) = cell.try_borrow_mut() else {
            let mut a = Vec::new();
            let mut b = Vec::new();
            let mut n = Vec::new();
            let mut o = Vec::new();
            return fly_search(
                &mut access,
                start,
                goal,
                reach_range,
                max_distance,
                MAX_FLY_EXPLORED_NODES,
                &mut a,
                &mut b,
                &mut n,
                &mut o,
            )
            .or_else(|| {
                fly_search(
                    &mut access,
                    start,
                    goal,
                    reach_range,
                    max_distance,
                    MAX_FLY_EXPLORED_NODES_RETRY,
                    &mut a,
                    &mut b,
                    &mut n,
                    &mut o,
                )
            });
        };
        let mut fly_infos = std::mem::take(&mut scratch.fly_infos);
        let mut fly_closed = std::mem::take(&mut scratch.fly_closed);
        let mut fly_neighbors = std::mem::take(&mut scratch.fly_neighbors);
        let mut fly_open = std::mem::take(&mut scratch.fly_open);
        let mut result = fly_search(
            &mut access,
            start,
            goal,
            reach_range,
            max_distance,
            MAX_FLY_EXPLORED_NODES,
            &mut fly_infos,
            &mut fly_closed,
            &mut fly_neighbors,
            &mut fly_open,
        );
        if result.is_none() {
            result = fly_search(
                &mut access,
                start,
                goal,
                reach_range,
                max_distance,
                MAX_FLY_EXPLORED_NODES_RETRY,
                &mut fly_infos,
                &mut fly_closed,
                &mut fly_neighbors,
                &mut fly_open,
            );
        }
        scratch.fly_infos = fly_infos;
        scratch.fly_closed = fly_closed;
        scratch.fly_neighbors = fly_neighbors;
        scratch.fly_open = fly_open;
        result
    });
    res
}

fn fly_search(
    access: &mut FlyAccess<'_>,
    start: Node,
    goal: Node,
    reach_range: i32,
    max_distance: f32,
    budget: usize,
    infos_scratch: &mut Vec<Option<(Node, FlyNodeInfo, u32)>>,
    closed_scratch: &mut Vec<Option<(Node, bool, u32)>>,
    neighbors_scratch: &mut Vec<(Node, f32)>,
    open_scratch: &mut Vec<OpenEntry>,
) -> Option<Path> {
    let mut infos: NodeMap<FlyNodeInfo> =
        NodeMap::from_scratch(std::mem::take(infos_scratch), 128);
    let mut closed: NodeMap<bool> = NodeMap::from_scratch(std::mem::take(closed_scratch), 128);
    infos.insert(
        start,
        FlyNodeInfo {
            g: 0.0,
            walked: 0.0,
            parent: None,
        },
    );
    let mut open_vec = std::mem::take(open_scratch);
    open_vec.clear();
    let mut open: BinaryHeap<OpenEntry> = BinaryHeap::from(open_vec);
    open.push(OpenEntry {
        f: euclid(start, goal),
        node: start,
    });
    let mut explored = 0usize;
    let result = loop {
        let Some(OpenEntry { node, .. }) = open.pop() else {
            break None;
        };
        if closed.get(node).unwrap_or(false) {
            continue;
        }
        let Some(info) = infos.get(node) else {
            continue;
        };
        closed.insert(node, true);
        if node.manhattan(goal) <= reach_range {
            let mut nodes = Vec::new();
            let mut cur = node;
            while let Some(i) = infos.get(cur) {
                nodes.push(cur);
                match i.parent {
                    Some(p) => cur = p,
                    None => break,
                }
            }
            nodes.reverse();
            if nodes.first().copied() == Some(start) {
                nodes.remove(0);
            }
            if nodes.is_empty() {
                nodes.push(start);
            }
            if nodes.len() > MAX_PATH_NODES {
                nodes.truncate(MAX_PATH_NODES);
            }
            break Some(Path::new(nodes));
        }
        explored += 1;
        if explored > budget {
            break None;
        }
        fly_neighbors_into(access, node, &closed, neighbors_scratch);
        for &(next, cost_malus) in neighbors_scratch.iter() {
            let dist = euclid(node, next);
            let walked = info.walked + dist;
            if walked >= max_distance {
                continue;
            }
            let ng = info.g + dist + cost_malus;
            let old_g = infos.get(next).map_or(f32::INFINITY, |i| i.g);
            if ng + 1.0e-4 < old_g {
                infos.insert(
                    next,
                    FlyNodeInfo {
                        g: ng,
                        walked,
                        parent: Some(node),
                    },
                );
                open.push(OpenEntry {
                    f: ng + euclid(next, goal) * HEURISTIC_WEIGHT,
                    node: next,
                });
            }
        }
    };
    *infos_scratch = infos.into_scratch();
    *closed_scratch = closed.into_scratch();
    *open_scratch = open.into_vec();
    result
}

// ───────────────────── SwimNodeEvaluator (mobs aquatiques) ──────────────────
//
// Portage de `net.minecraft.world.level.pathfinder.SwimNodeEvaluator`
// (Minecraft Java 1.20.1) pour `WaterBoundPathNavigation`.

/// Évaluateur paresseux aquatique (`SwimNodeEvaluator`), avec caches par
/// recherche des états de blocs et des types de cellules.
struct SwimAccess<'a> {
    world: &'a World,
    entity_width: i32,
    entity_height: i32,
    entity_depth: i32,
    allow_breaching: bool,
    states: NodeMap<u16>,
    types: NodeMap<BlockPathType>,
}

impl<'a> SwimAccess<'a> {
    fn new(world: &'a World, width: f32, height: f32, allow_breaching: bool) -> Self {
        Self {
            world,
            entity_width: (width + 1.0).floor().max(1.0) as i32,
            entity_height: (height + 1.0).floor().max(1.0) as i32,
            entity_depth: (width + 1.0).floor().max(1.0) as i32,
            allow_breaching,
            states: NodeMap::with_capacity(128),
            types: NodeMap::with_capacity(128),
        }
    }

    fn from_scratch(
        world: &'a World,
        width: f32,
        height: f32,
        allow_breaching: bool,
        states: Vec<Option<(Node, u16, u32)>>,
        types: Vec<Option<(Node, BlockPathType, u32)>>,
    ) -> Self {
        Self {
            world,
            entity_width: (width + 1.0).floor().max(1.0) as i32,
            entity_height: (height + 1.0).floor().max(1.0) as i32,
            entity_depth: (width + 1.0).floor().max(1.0) as i32,
            allow_breaching,
            states: NodeMap::from_scratch(states, 128),
            types: NodeMap::from_scratch(types, 128),
        }
    }

    fn into_scratch(
        self,
    ) -> (
        Vec<Option<(Node, u16, u32)>>,
        Vec<Option<(Node, BlockPathType, u32)>>,
    ) {
        (self.states.into_scratch(), self.types.into_scratch())
    }

    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> u16 {
        if y < 0 || y >= CHUNK_SIZE_Y as i32 {
            return 0;
        }
        let key = Node::new(x, y, z);
        if let Some(s) = self.states.get(key) {
            return s;
        }
        let s = self.world.get_state_world(x, y, z);
        self.states.insert(key, s);
        s
    }

    fn raw_fluid_is_water(state: u16) -> bool {
        fluid_of_state_or_waterlogged(state) == Some(FluidKind::Water)
    }

    /// `SwimNodeEvaluator.getBlockPathType(BlockGetter, x, y, z, Mob)` :
    /// boîte `entityWidth × entityHeight × entityDepth` ; dès qu'une cellule
    /// n'est pas dans l'eau, renvoie `BREACH` si c'est de l'air sans fluide
    /// au-dessus d'eau (et que l'appelant autorise la sortie de l'eau), sinon
    /// `BLOCKED`. Toutes les cellules dans l'eau → `WATER`.
    fn compute_block_path_type(&mut self, x: i32, y: i32, z: i32) -> BlockPathType {
        let (ew, eh, ed) = (self.entity_width, self.entity_height, self.entity_depth);
        for i in 0..ew {
            for j in 0..eh {
                for k in 0..ed {
                    let cx = x + i;
                    let cy = y + j;
                    let cz = z + k;
                    let state = self.state(cx, cy, cz);
                    let fluid = fluid_of_state_or_waterlogged(state);
                    if fluid.is_none() && is_air_state(state) {
                        // `blockstate.isPathfindable(level, pos.below(), WATER)` :
                        // pour un bloc d'air, le fluide sous la cellule est
                        // testé (`BlockBehaviour.isPathfindable`).
                        let below = self.state(cx, cy - 1, cz);
                        if Self::raw_fluid_is_water(below) {
                            return BlockPathType::Breach;
                        }
                    }
                    if fluid != Some(FluidKind::Water) {
                        return BlockPathType::Blocked;
                    }
                }
            }
        }
        BlockPathType::Water
    }

    fn cached_block_type(&mut self, x: i32, y: i32, z: i32) -> BlockPathType {
        let key = Node::new(x, y, z);
        if let Some(t) = self.types.get(key) {
            return t;
        }
        let t = self.compute_block_path_type(x, y, z);
        self.types.insert(key, t);
        t
    }

    /// `SwimNodeEvaluator.findAcceptedNode` : coût du nœud ou `None` si le
    /// type n'est pas franchissable (`WATER`, ou `BREACH` si autorisé) ou si
    /// le malus est négatif. Le fluide vide de la cellule (cas `BREACH` air)
    /// ajoute 8 de malus, comme Java.
    fn accepted(&mut self, x: i32, y: i32, z: i32) -> Option<f32> {
        let ty = self.cached_block_type(x, y, z);
        let allowed =
            (self.allow_breaching && ty == BlockPathType::Breach) || ty == BlockPathType::Water;
        if !allowed {
            return None;
        }
        let f = ty.malus();
        if f < 0.0 {
            return None;
        }
        let mut cost = f.max(0.0);
        let state = self.state(x, y, z);
        if fluid_of_state_or_waterlogged(state).is_none() {
            cost += 8.0;
        }
        Some(cost)
    }
}

/// Les voisins de `SwimNodeEvaluator.getNeighbors` dans l'ordre Java exact :
/// 6 cardinaux (`Direction.values()` = `DOWN, UP, NORTH, SOUTH, WEST, EAST`),
/// puis 4 diagonales horizontales (`Plane.HORIZONTAL` = `NORTH, EAST, SOUTH,
/// WEST`, chacune associée à sa direction `getClockWise`) dont les deux
/// cardinaux doivent être acceptés.
fn swim_neighbors_into(
    access: &mut SwimAccess<'_>,
    node: Node,
    closed: &NodeMap<bool>,
    out: &mut Vec<(Node, f32)>,
) {
    let (x, y, z) = (node.x, node.y, node.z);
    // Ordre Java : DOWN, UP, NORTH (z-1), SOUTH (z+1), WEST (x-1), EAST (x+1).
    const DIRS: [(i32, i32, i32); 6] = [
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
    ];
    let mut card: [Option<f32>; 6] = [None; 6];
    let mut card_pos: [Node; 6] = [Node::new(0, 0, 0); 6];
    for (i, &(dx, dy, dz)) in DIRS.iter().enumerate() {
        let p = Node::new(x + dx, y + dy, z + dz);
        card_pos[i] = p;
        card[i] = access.accepted(p.x, p.y, p.z);
    }
    out.clear();
    for i in 0..6 {
        if let Some(cost) = card[i] {
            if !closed.get(card_pos[i]).unwrap_or(false) {
                out.push((card_pos[i], cost));
            }
        }
    }
    // Diagonales : NORTH=2, SOUTH=3, WEST=4, EAST=5.
    // getClockWise : NORTH→EAST, EAST→SOUTH, SOUTH→WEST, WEST→NORTH.
    const DIAGONALS: [(usize, usize, i32, i32); 4] = [
        (2, 5, 1, -1),  // NORTH + EAST
        (5, 3, 1, 1),   // EAST + SOUTH
        (3, 4, -1, 1),  // SOUTH + WEST
        (4, 2, -1, -1), // WEST + NORTH
    ];
    for (a, b, dx, dz) in DIAGONALS {
        let p = Node::new(x + dx, y, z + dz);
        if card[a].is_some() && card[b].is_some() {
            if let Some(cost) = access.accepted(p.x, p.y, p.z) {
                if !closed.get(p).unwrap_or(false) {
                    out.push((p, cost));
                }
            }
        }
    }
}

/// Recherche A* aquatique (`SwimNodeEvaluator` + `PathFinder`) : départ et
/// cible sont des cases de la grille (pieds du mob nageur).
pub fn find_swim_path(
    world: &World,
    width: f32,
    height: f32,
    start: Node,
    goal: Node,
    allow_breaching: bool,
) -> Option<Path> {
    find_swim_path_with(
        world,
        width,
        height,
        start,
        goal,
        SWIM_REACH_RANGE,
        allow_breaching,
        SWIM_MAX_PATH_DISTANCE,
    )
}

/// Variante complète (portée d'atteinte, sortie de l'eau, distance max).
#[allow(clippy::too_many_arguments)]
pub fn find_swim_path_with(
    world: &World,
    width: f32,
    height: f32,
    start: Node,
    goal: Node,
    reach_range: i32,
    allow_breaching: bool,
    max_distance: f32,
) -> Option<Path> {
    let mut access = SwimAccess::new(world, width, height, allow_breaching);
    if access.accepted(start.x, start.y, start.z).is_none() {
        return None;
    }
    if start.manhattan(goal) <= reach_range {
        return Some(Path::new(vec![goal]));
    }
    let res = SEARCH_SCRATCH.with(|cell| {
        let Ok(mut scratch) = cell.try_borrow_mut() else {
            let mut a = Vec::new();
            let mut b = Vec::new();
            let mut n = Vec::new();
            let mut o = Vec::new();
            return swim_search(
                &mut access,
                start,
                goal,
                reach_range,
                max_distance,
                MAX_SWIM_EXPLORED_NODES,
                &mut a,
                &mut b,
                &mut n,
                &mut o,
            )
            .or_else(|| {
                swim_search(
                    &mut access,
                    start,
                    goal,
                    reach_range,
                    max_distance,
                    MAX_SWIM_EXPLORED_NODES_RETRY,
                    &mut a,
                    &mut b,
                    &mut n,
                    &mut o,
                )
            });
        };
        let mut swim_infos = std::mem::take(&mut scratch.swim_infos);
        let mut swim_closed = std::mem::take(&mut scratch.swim_closed);
        let mut swim_neighbors = std::mem::take(&mut scratch.swim_neighbors);
        let mut swim_open = std::mem::take(&mut scratch.swim_open);
        let mut result = swim_search(
            &mut access,
            start,
            goal,
            reach_range,
            max_distance,
            MAX_SWIM_EXPLORED_NODES,
            &mut swim_infos,
            &mut swim_closed,
            &mut swim_neighbors,
            &mut swim_open,
        );
        if result.is_none() {
            result = swim_search(
                &mut access,
                start,
                goal,
                reach_range,
                max_distance,
                MAX_SWIM_EXPLORED_NODES_RETRY,
                &mut swim_infos,
                &mut swim_closed,
                &mut swim_neighbors,
                &mut swim_open,
            );
        }
        scratch.swim_infos = swim_infos;
        scratch.swim_closed = swim_closed;
        scratch.swim_neighbors = swim_neighbors;
        scratch.swim_open = swim_open;
        result
    });
    res
}

/// `find_swim_path` limité à un budget de nœuds développés (vérification de
/// cibles atteignables par `pick_random_target` côté `ai::behaviors`).
pub fn find_swim_path_budget(
    world: &World,
    width: f32,
    height: f32,
    start: Node,
    goal: Node,
    budget: usize,
) -> Option<Path> {
    find_swim_path_budget_with(world, width, height, start, goal, budget, false)
}

fn find_swim_path_budget_with(
    world: &World,
    width: f32,
    height: f32,
    start: Node,
    goal: Node,
    budget: usize,
    allow_breaching: bool,
) -> Option<Path> {
    let mut access = SwimAccess::new(world, width, height, allow_breaching);
    if access.accepted(start.x, start.y, start.z).is_none() {
        return None;
    }
    SEARCH_SCRATCH.with(|cell| {
        let Ok(mut scratch) = cell.try_borrow_mut() else {
            let mut infos = Vec::new();
            let mut closed = Vec::new();
            let mut neighbors = Vec::new();
            let mut open = Vec::new();
            return swim_search(
                &mut access,
                start,
                goal,
                SWIM_REACH_RANGE,
                SWIM_MAX_PATH_DISTANCE,
                budget,
                &mut infos,
                &mut closed,
                &mut neighbors,
                &mut open,
            );
        };
        let mut infos = std::mem::take(&mut scratch.swim_infos);
        let mut closed = std::mem::take(&mut scratch.swim_closed);
        let mut neighbors = std::mem::take(&mut scratch.swim_neighbors);
        let mut open = std::mem::take(&mut scratch.swim_open);
        let result = swim_search(
            &mut access,
            start,
            goal,
            SWIM_REACH_RANGE,
            SWIM_MAX_PATH_DISTANCE,
            budget,
            &mut infos,
            &mut closed,
            &mut neighbors,
            &mut open,
        );
        scratch.swim_infos = infos;
        scratch.swim_closed = closed;
        scratch.swim_neighbors = neighbors;
        scratch.swim_open = open;
        result
    })
}

#[allow(clippy::too_many_arguments)]
fn swim_search(
    access: &mut SwimAccess<'_>,
    start: Node,
    goal: Node,
    reach_range: i32,
    max_distance: f32,
    budget: usize,
    infos_scratch: &mut Vec<Option<(Node, FlyNodeInfo, u32)>>,
    closed_scratch: &mut Vec<Option<(Node, bool, u32)>>,
    neighbors_scratch: &mut Vec<(Node, f32)>,
    open_scratch: &mut Vec<OpenEntry>,
) -> Option<Path> {
    let mut infos: NodeMap<FlyNodeInfo> =
        NodeMap::from_scratch(std::mem::take(infos_scratch), 128);
    let mut closed: NodeMap<bool> = NodeMap::from_scratch(std::mem::take(closed_scratch), 128);
    infos.insert(
        start,
        FlyNodeInfo {
            g: 0.0,
            walked: 0.0,
            parent: None,
        },
    );
    let mut open_vec = std::mem::take(open_scratch);
    open_vec.clear();
    let mut open: BinaryHeap<OpenEntry> = BinaryHeap::from(open_vec);
    open.push(OpenEntry {
        f: euclid(start, goal),
        node: start,
    });
    let mut explored = 0usize;
    let result = loop {
        let Some(OpenEntry { node, .. }) = open.pop() else {
            break None;
        };
        if closed.get(node).unwrap_or(false) {
            continue;
        }
        let Some(info) = infos.get(node) else {
            continue;
        };
        closed.insert(node, true);
        if node.manhattan(goal) <= reach_range {
            let mut nodes = Vec::new();
            let mut cur = node;
            while let Some(i) = infos.get(cur) {
                nodes.push(cur);
                match i.parent {
                    Some(p) => cur = p,
                    None => break,
                }
            }
            nodes.reverse();
            if nodes.first().copied() == Some(start) {
                nodes.remove(0);
            }
            if nodes.is_empty() {
                nodes.push(start);
            }
            if nodes.len() > MAX_PATH_NODES {
                nodes.truncate(MAX_PATH_NODES);
            }
            break Some(Path::new(nodes));
        }
        explored += 1;
        if explored > budget {
            break None;
        }
        swim_neighbors_into(access, node, &closed, neighbors_scratch);
        for &(next, cost_malus) in neighbors_scratch.iter() {
            let dist = euclid(node, next);
            let walked = info.walked + dist;
            if walked >= max_distance {
                continue;
            }
            let ng = info.g + dist + cost_malus;
            let old_g = infos.get(next).map_or(f32::INFINITY, |i| i.g);
            if ng + 1.0e-4 < old_g {
                infos.insert(
                    next,
                    FlyNodeInfo {
                        g: ng,
                        walked,
                        parent: Some(node),
                    },
                );
                open.push(OpenEntry {
                    f: ng + euclid(next, goal) * HEURISTIC_WEIGHT,
                    node: next,
                });
            }
        }
    };
    *infos_scratch = infos.into_scratch();
    *closed_scratch = closed.into_scratch();
    result
}

/// `FlyingPathNavigation` (`FlyingPathNavigation.java`) : navigation des mobs
/// volants (perroquet, abeille, allay, wither, phantom…).
///
/// Quand la ligne de vol directe vers la cible est dégagée
/// (`can_reach_direction`, port de `GhastMoveControl.canReach`), la cible
/// exacte et le `speedModifier` sont renvoyés (raccourci sans A*). Sinon un
/// chemin 3D `FlyNodeEvaluator` est calculé (`find_fly_path`, budget
/// `MAX_FLY_EXPLORED_NODES`/`_RETRY`, distance `FLY_MAX_PATH_DISTANCE`) puis
/// suivi nœud par nœud (`followThePath` : centre `x+offset, y, z+offset`,
/// avance à `maxDistanceToWaypoint` et `|dy| < 1`). En cas d'échec (chemin
/// introuvable ou épuisé), la navigation s'arrête (le but en choisit une
/// nouvelle, comme Vanilla `moveTo` renvoyant `false`).
#[derive(Clone, Debug, Default)]
pub struct FlyingPathNavigation {
    pub target: Option<Vector3<f32>>,
    pub speed_modifier: f32,
    /// Le chemin courant a été jugé bloqué/introuvable au tick précédent.
    pub blocked: bool,
    /// Chemin 3D courant (`None` = ligne directe ou pas de chemin).
    pub path: Option<Path>,
    /// Cible de grille du chemin courant.
    pub path_goal: Option<Node>,
    /// Compteur de ticks passés sur le nœud courant (garde-fou anti-blocage).
    pub node_ticks: i32,
    /// Écarts de malus par espèce (ex. perroquet : feu/cacao = -1).
    pub malus_overrides: Vec<MalusOverride>,
}

impl FlyingPathNavigation {
    pub fn new() -> Self {
        Self {
            target: None,
            speed_modifier: 1.0,
            blocked: false,
            path: None,
            path_goal: None,
            node_ticks: 0,
            malus_overrides: Vec::new(),
        }
    }

    /// `PathNavigation.moveTo(x, y, z, speed)` : nouvelle cible + vitesse.
    pub fn move_to(&mut self, target: Vector3<f32>, speed_modifier: f32) {
        self.target = Some(target);
        self.speed_modifier = speed_modifier;
        self.blocked = false;
        self.path = None;
        self.path_goal = None;
        self.node_ticks = 0;
    }

    /// `PathNavigation.stop()`.
    pub fn stop(&mut self) {
        self.target = None;
        self.blocked = false;
        self.path = None;
        self.path_goal = None;
        self.node_ticks = 0;
    }

    /// `PathNavigation.isDone()` (aucune cible active).
    pub fn is_done(&self) -> bool {
        self.target.is_none()
    }

    /// `FlyingPathNavigation.tick` : renvoie `(position voulue, speedModifier)`
    /// du `FlyingMoveControl.setWantedPosition`, ou `None` si terminé/arrêté.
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
            self.path = None;
            self.path_goal = None;
            return Some((target, self.speed_modifier));
        }
        let width = (aabb.max.x - aabb.min.x).max(0.05);
        let height = (aabb.max.y - aabb.min.y).max(0.05);
        let start = Node::new(
            pos.x.floor() as i32,
            (pos.y + 0.5).floor() as i32,
            pos.z.floor() as i32,
        );
        let goal = Node::new(
            target.x.floor() as i32,
            target.y.floor() as i32,
            target.z.floor() as i32,
        );
        if self.path.is_none() || self.path_goal != Some(goal) {
            let mob_pos = [pos.x.floor() as i32, pos.y.floor() as i32, pos.z.floor() as i32];
            let path = find_fly_path_with(
                world,
                width,
                height,
                mob_pos,
                start,
                goal,
                FLY_REACH_RANGE,
                &self.malus_overrides,
                FLY_MAX_PATH_DISTANCE,
            );
            match path {
                Some(p) if !p.is_done() => {
                    self.path = Some(p);
                    self.path_goal = Some(goal);
                    self.node_ticks = 0;
                }
                _ => {
                    self.blocked = true;
                    self.stop();
                    return None;
                }
            }
        }
        let offset = ((width + 1.0).floor()) * 0.5;
        let max_dist = if width > 0.75 {
            width * 0.5
        } else {
            0.75 - width * 0.5
        };
        self.node_ticks = self.node_ticks.saturating_add(1);
        let mut next_pos;
        loop {
            let Some(path) = self.path.as_mut() else {
                self.stop();
                return None;
            };
            let Some(node) = path.current() else {
                self.stop();
                return None;
            };
            let nx = node.x as f32 + offset;
            let ny = node.y as f32;
            let nz = node.z as f32 + offset;
            let reached = (pos.x - nx).abs() < max_dist
                && (pos.z - nz).abs() < max_dist
                && (pos.y - ny).abs() < 1.0;
            if reached {
                path.advance();
                self.node_ticks = 0;
                continue;
            }
            next_pos = Vector3::new(nx, ny, nz);
            break;
        }
        let speed = self.speed_modifier;
        Some((next_pos, speed))
    }
}

/// Table plate bornée `Node -> V` (adressage ouvert, linéaire) utilisée par
/// A* et ses caches de lecture : évite le coût de `std::collections::HashMap`
/// (SipHash) sur les quelques centaines de nœuds d'une recherche.
///
/// Chaque table porte une **génération** (`u32`) : `from_scratch` réutilise
/// le tampon sans le vider (les entrées d'une génération antérieure sont
/// traitées comme vides), ce qui supprime le remplissage O(capacité) à chaque
/// sondage budgété de `pick_random_target`.
struct NodeMap<V: Copy> {
    slots: Vec<Option<(Node, V, u32)>>,
    generation: u32,
    len: usize,
}

fn next_node_map_generation() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // 0 est réservé à « pas de génération » (`NodeMap::empty`).
    NEXT.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

impl<V: Copy> NodeMap<V> {
    fn with_capacity(hint: usize) -> Self {
        let cap = (hint.saturating_mul(2)).next_power_of_two().max(16);
        let generation = next_node_map_generation();
        Self {
            slots: vec![None; cap],
            generation: if generation == 0 { 1 } else { generation },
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
            generation: 0,
            len: 0,
        }
    }

    /// Récupère un tampon réutilisable (capacité conservée) et repart d'une
    /// génération neuve sans effacer les cases.
    fn from_scratch(slots: Vec<Option<(Node, V, u32)>>, hint: usize) -> Self {
        let cap = (hint.saturating_mul(2)).next_power_of_two().max(16);
        let mut slots = slots;
        if slots.len() < cap {
            slots.resize(cap, None);
        }
        let mut generation = next_node_map_generation();
        if generation == 0 {
            // Débordement du compteur (4 milliards de tables) : on repart
            // d'un tampon vide pour ne jamais ressusciter une vieille entrée.
            slots.fill(None);
            generation = next_node_map_generation().max(1);
        }
        Self {
            slots,
            generation,
            len: 0,
        }
    }

    /// Rend le tampon au scratch (conservé pour la prochaine recherche).
    fn into_scratch(self) -> Vec<Option<(Node, V, u32)>> {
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
                Some((k, v, generation)) if generation == self.generation => {
                    if k == key {
                        return Some(v);
                    }
                    i = (i + 1) & mask;
                }
                // Case vide ou datée d'une génération précédente : la sonde
                // s'arrête, comme sur une case `None` classique.
                _ => return None,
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
                Some((k, _, generation))
                    if generation == self.generation && k == key =>
                {
                    self.slots[i] = Some((key, value, self.generation));
                    return;
                }
                Some((_, _, generation)) if generation == self.generation => {
                    i = (i + 1) & mask;
                }
                _ => {
                    self.slots[i] = Some((key, value, self.generation));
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
        for (k, v, generation) in old.into_iter().flatten() {
            if generation == self.generation {
                self.insert_raw(k, v);
            }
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
        states: Vec<Option<(Node, u16, u32)>>,
        floors: Vec<Option<(Node, Option<Node>, u32)>>,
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
        Vec<Option<(Node, u16, u32)>>,
        Vec<Option<(Node, Option<Node>, u32)>>,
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
                    let (fx, fy, fz) = (x as f32, y as f32, z as f32);
                    if crate::world::block::is_door(block) {
                        if crate::world::block::property(state, "open") != Some("true")
                            && aabb.min.x < fx + 1.0
                            && aabb.max.x > fx
                            && aabb.min.y < fy + 1.0
                            && aabb.max.y > fy
                            && aabb.min.z < fz + 1.0
                            && aabb.max.z > fz
                        {
                            return true;
                        }
                        continue;
                    }
                    // Comparaison directe des bornes (mêmes inégalités strictes
                    // que `Aabb::intersects`, sans construire d'AABB par boîte).
                    for b in block_collision_boxes_for_state(state) {
                        if aabb.min.x < fx + b[3]
                            && aabb.max.x > fx + b[0]
                            && aabb.min.y < fy + b[4]
                            && aabb.max.y > fy + b[1]
                            && aabb.min.z < fz + b[5]
                            && aabb.max.z > fz + b[2]
                        {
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
    states: Vec<Option<(Node, u16, u32)>>,
    floors: Vec<Option<(Node, Option<Node>, u32)>>,
    infos: Vec<Option<(Node, NodeInfo, u32)>>,
    open: Vec<OpenEntry>,
    smooth: Vec<Node>,
    fly_infos: Vec<Option<(Node, FlyNodeInfo, u32)>>,
    fly_closed: Vec<Option<(Node, bool, u32)>>,
    fly_neighbors: Vec<(Node, f32)>,
    fly_open: Vec<OpenEntry>,
    swim_infos: Vec<Option<(Node, FlyNodeInfo, u32)>>,
    swim_closed: Vec<Option<(Node, bool, u32)>>,
    swim_neighbors: Vec<(Node, f32)>,
    swim_open: Vec<OpenEntry>,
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
    SEARCH_SCRATCH.with(|cell| {
        let Ok(mut scratch) = cell.try_borrow_mut() else {
            let mut access = PathAccess::new(world, width, height, lava_ok);
            let mut local = SearchScratch::default();
            return find_path_with_access_scratch(&mut access, start, goal, budget, &mut local);
        };
        let states = std::mem::take(&mut scratch.states);
        let floors = std::mem::take(&mut scratch.floors);
        let mut access =
            PathAccess::from_scratch(world, width, height, lava_ok, states, floors);
        let result =
            find_path_with_access_scratch(&mut access, start, goal, budget, &mut scratch);
        let (states, floors) = access.into_scratch();
        scratch.states = states;
        scratch.floors = floors;
        result
    })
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
    use crate::world::chunk::{
        BLOCK_AIR, BLOCK_LAVA, BLOCK_OAK_STAIRS, BLOCK_STONE, BLOCK_WATER,
    };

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

        // Ligne directe bloquée : le `FlyNodeEvaluator` 3D contourne le mur
        // (au-dessus, y=304) au lieu d'abandonner.
        let mut nav = FlyingPathNavigation::new();
        nav.move_to(to, 1.5);
        assert!(!nav.is_done());
        let first = nav
            .tick(&world, &aabb(from), from)
            .expect("un chemin 3D doit contourner le mur");
        assert!(!nav.blocked);
        assert_ne!(first.0, to, "la cible passe par un nœud de contournement");
        assert!(
            nav.path.as_ref().is_some_and(|p| !p.is_empty()),
            "chemin 3D actif"
        );
        // Cible enfermée dans une coque de pierre : aucun chemin → arrêt.
        for x in 18..=22 {
            for y in 303..=307 {
                for z in 14..=18 {
                    let shell = x == 18 || x == 22 || y == 303 || y == 307 || z == 14 || z == 18;
                    if shell {
                        world.set_block_world(x, y, z, BLOCK_STONE);
                    }
                }
            }
        }
        let inside = Vector3::new(20.5, 305.0, 16.5);
        let mut closed_nav = FlyingPathNavigation::new();
        closed_nav.move_to(inside, 1.0);
        assert!(
            closed_nav.tick(&world, &aabb(Vector3::new(4.5, 305.0, 8.5)), Vector3::new(4.5, 305.0, 8.5)).is_none(),
            "cible enfermée → pas de chemin"
        );
        assert!(closed_nav.is_done());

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

    /// `BlockPathTypes` : table de malus Vanilla exacte.
    #[test]
    fn fly_block_path_types_malus_vanilla() {
        let expected: &[(BlockPathType, f32)] = &[
            (BlockPathType::Blocked, -1.0),
            (BlockPathType::Open, 0.0),
            (BlockPathType::Walkable, 0.0),
            (BlockPathType::WalkableDoor, 0.0),
            (BlockPathType::Trapdoor, 0.0),
            (BlockPathType::PowderSnow, -1.0),
            (BlockPathType::DangerPowderSnow, 0.0),
            (BlockPathType::Fence, -1.0),
            (BlockPathType::Lava, -1.0),
            (BlockPathType::Water, 8.0),
            (BlockPathType::WaterBorder, 8.0),
            (BlockPathType::Rail, 0.0),
            (BlockPathType::UnpassableRail, -1.0),
            (BlockPathType::DangerFire, 8.0),
            (BlockPathType::DamageFire, 16.0),
            (BlockPathType::DangerOther, 8.0),
            (BlockPathType::DamageOther, -1.0),
            (BlockPathType::DoorOpen, 0.0),
            (BlockPathType::DoorWoodClosed, -1.0),
            (BlockPathType::DoorIronClosed, -1.0),
            (BlockPathType::Breach, 4.0),
            (BlockPathType::Leaves, -1.0),
            (BlockPathType::StickyHoney, 8.0),
            (BlockPathType::Cocoa, 0.0),
            (BlockPathType::DamageCautious, 0.0),
        ];
        assert_eq!(BlockPathType::ALL.len(), expected.len());
        for (i, (ty, m)) in expected.iter().enumerate() {
            assert_eq!(BlockPathType::ALL[i], *ty);
            assert_eq!(*ty as usize, i, "discriminant = index dans ALL");
            assert_eq!(ty.malus(), *m, "{ty:?}");
        }
    }

    /// `FlyNodeEvaluator` : classement des cellules (air au-dessus d'un sol,
    /// eau, lave, feu voisin, clôture, porte, cactus, feuilles), boîte
    /// d'entité et surcharges de malus (perroquet).
    #[test]
    fn fly_classification_des_cellules_et_boite_d_entite() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = |name: &str| {
            crate::world::block::default_state(
                crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name}")),
            )
        };
        let mut world = flat_world();
        // Sol de pierre déjà à y=299 : la case au-dessus est WALKABLE.
        let stone_top = {
            let mut acc = FlyAccess::new(&world, 0.6, 0.9, (0, 0, 0), vec![]);
            acc.boxed_type(4, 300, 4)
        };
        assert_eq!(stone_top, BlockPathType::Walkable);
        // Air loin du sol : OPEN.
        let air = {
            let mut acc = FlyAccess::new(&world, 0.6, 0.9, (0, 0, 0), vec![]);
            acc.boxed_type(4, 310, 4)
        };
        assert_eq!(air, BlockPathType::Open);

        // Blocs spéciaux : eau, lave, clôture, cactus, feuilles, porte.
        world.set_state_world(12, 300, 4, id("water"));
        world.set_state_world(24, 300, 4, id("lava"));
        world.set_state_world(14, 300, 4, id("oak_fence"));
        world.set_state_world(16, 300, 4, id("cactus"));
        world.set_state_world(17, 300, 4, id("oak_leaves"));
        let oak_door = crate::minecraft_data::id_by_name("oak_door").unwrap();
        let door_state = |open: &str, half: &str| {
            crate::world::block::state_with(
                oak_door,
                &[("half", half), ("facing", "east"), ("open", open)],
            )
            .unwrap()
        };
        world.set_state_world(18, 300, 4, door_state("false", "lower"));
        world.set_state_world(18, 301, 4, door_state("false", "upper"));
        world.set_state_world(21, 300, 4, id("fire"));
        let mut acc = FlyAccess::new(&world, 0.6, 0.9, (0, 0, 0), vec![]);
        assert_eq!(acc.boxed_type(12, 300, 4), BlockPathType::Water);
        assert_eq!(acc.boxed_type(24, 300, 4), BlockPathType::Lava);
        assert_eq!(acc.boxed_type(14, 300, 4), BlockPathType::Fence);
        assert_eq!(acc.boxed_type(16, 300, 4), BlockPathType::DamageOther);
        assert_eq!(acc.boxed_type(17, 300, 4), BlockPathType::Leaves);
        assert_eq!(acc.boxed_type(18, 300, 4), BlockPathType::DoorWoodClosed);
        // Feu : la case du feu est DAMAGE_FIRE (16 de malus), la case voisine
        // au-dessus du sol est DANGER_FIRE (8) via checkNeighbourBlocks.
        assert_eq!(acc.boxed_type(21, 300, 4), BlockPathType::DamageFire);
        assert_eq!(acc.boxed_type(20, 300, 4), BlockPathType::DangerFire);
        // Porte ouverte : franchissable (canPassDoors = true).
        world.set_state_world(18, 300, 4, door_state("true", "lower"));
        world.set_state_world(18, 301, 4, door_state("true", "upper"));
        let mut acc = FlyAccess::new(&world, 0.6, 0.9, (0, 0, 0), vec![]);
        assert_eq!(acc.boxed_type(18, 300, 4), BlockPathType::DoorOpen);
        // Boîte large (width 2 → 3×1×3 cases) : les obstacles voisins bloquent.
        world.set_state_world(13, 300, 5, id("stone"));
        let mut narrow = FlyAccess::new(&world, 0.6, 0.9, (0, 0, 0), vec![]);
        assert!(narrow.accepted(11, 300, 4).is_some(), "air libre");
        let mut wide = FlyAccess::new(&world, 2.0, 0.9, (0, 0, 0), vec![]);
        assert!(
            wide.accepted(11, 300, 4).is_none(),
            "la boîte large (3×3) touche la pierre voisine"
        );
        // Surcharge perroquet : DAMAGE_FIRE = -1.
        let mut parrot = FlyAccess::new(
            &world,
            0.6,
            0.9,
            (0, 0, 0),
            vec![
                (BlockPathType::DangerFire, -1.0),
                (BlockPathType::DamageFire, -1.0),
                (BlockPathType::Cocoa, -1.0),
            ],
        );
        assert!(parrot.accepted(21, 300, 4).is_none(), "feu interdit au perroquet");
    }

    /// A* volant 26 voisins : pas diagonaux en 3D, contournement d'un obstacle,
    /// distance bornée et cible enfermée sans chemin.
    #[test]
    fn fly_path_3d_diagonales_et_obstacle() {
        let world = flat_world();
        let start = Node::new(2, 308, 2);
        let goal = Node::new(6, 311, 6);
        let path = find_fly_path(&world, 0.6, 0.9, [2, 308, 2], start, goal, 0)
            .expect("chemin diagonal en air libre");
        assert_eq!(path.last(), Some(goal));
        assert!(
            path.len() <= 6,
            "les diagonales 3D réduisent le nombre de nœuds : {:?}",
            path.nodes
        );
        let mut prev = start;
        let mut all_three = false;
        for n in &path.nodes {
            assert!(
                (n.x - prev.x).abs() <= 1
                    && (n.y - prev.y).abs() <= 1
                    && (n.z - prev.z).abs() <= 1,
                "pas de 26 voisins : {prev:?} → {n:?}"
            );
            if n.x != prev.x && n.y != prev.y && n.z != prev.z {
                all_three = true;
            }
            prev = *n;
        }
        assert!(all_three, "au moins un pas diagonal 3D : {:?}", path.nodes);

        // Mur vertical épais x=10..11, y=300..=308, z=0..=31 : contournement
        // au-dessus ou par le côté, jamais à travers.
        let mut world = flat_world();
        for x in 10..=11 {
            for y in 300..=308 {
                for z in 0..32 {
                    world.set_block_world(x, y, z, BLOCK_STONE);
                }
            }
        }
        let s = Node::new(4, 304, 8);
        let g = Node::new(16, 304, 8);
        let path = find_fly_path(&world, 0.6, 0.9, [4, 304, 8], s, g, 0)
            .expect("contournement du mur en 3D");
        assert_eq!(path.last(), Some(g));
        for n in &path.nodes {
            assert!(
                !(10..=11).contains(&n.x) || n.y >= 309,
                "aucun nœud dans le mur : {n:?} ({:?})",
                path.nodes
            );
        }
        assert!(
            path.nodes.iter().any(|n| n.y >= 309),
            "le chemin passe au-dessus du mur : {:?}",
            path.nodes
        );

        // Distance maximale : une traversée de 60 blocs est refusée.
        let far = Node::new(2 + 60, 308, 2);
        assert!(
            find_fly_path_with(
                &world,
                0.6,
                0.9,
                [2, 308, 2],
                start,
                far,
                0,
                &[],
                FLY_MAX_PATH_DISTANCE,
            )
            .is_none(),
            "au-delà de FLY_MAX_PATH_DISTANCE"
        );

        // Coque scellée de pierre autour du but : aucun chemin.
        let mut world = flat_world();
        for x in 18..=22 {
            for y in 303..=307 {
                for z in 14..=18 {
                    if x == 18 || x == 22 || y == 303 || y == 307 || z == 14 || z == 18 {
                        world.set_block_world(x, y, z, BLOCK_STONE);
                    }
                }
            }
        }
        assert!(
            find_fly_path(
                &world,
                0.6,
                0.9,
                [4, 305, 8],
                Node::new(4, 305, 8),
                Node::new(20, 305, 16),
                0,
            )
            .is_none(),
            "but scellé : pas de chemin"
        );
    }

    /// `FlyingPathNavigation` : calcule un chemin 3D autour d'un mur, le suit
    /// nœud par nœud et atteint la cible ; la coque scellée arrête la nav.
    #[test]
    fn flying_path_navigation_suit_le_chemin_3d() {
        let mut world = flat_world();
        for y in 300..=303 {
            for z in 0..32 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let start = Vector3::new(4.5, 302.0, 8.5);
        let goal = Vector3::new(16.5, 302.0, 8.5);
        let mut nav = FlyingPathNavigation::new();
        nav.move_to(goal, 1.0);
        let mut pos = start;
        let mut steps = 0;
        while steps < 400 {
            let aabb = Aabb::new(Point3::new(pos.x, pos.y, pos.z), 0.9, 0.9);
            let Some((target, speed)) = nav.tick(&world, &aabb, pos) else {
                break;
            };
            assert_eq!(speed, 1.0);
            let delta = target - pos;
            let dist = delta.magnitude();
            if dist < 0.05 {
                break;
            }
            let step = 0.4_f32.min(dist);
            pos += delta / dist * step;
            steps += 1;
        }
        assert!(steps < 400, "la navigation doit aboutir");
        assert!(
            (pos - goal).magnitude() < 2.0,
            "arrivé près de la cible : {pos:?} vs {goal:?}"
        );
        assert!(!nav.blocked, "chemin trouvé");
    }

    /// Mesure reproductible du coût A* volant (`#[ignore]`, comme
    /// `pathfinding_bench`). Lancer avec
    /// `cargo test --bin minecraft_rs --profile test fly_pathfinding_bench -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fly_pathfinding_bench() {
        use std::time::Instant;
        let mut world = flat_world();
        for x in 10..=11 {
            for y in 300..=308 {
                for z in 0..32 {
                    world.set_block_world(x, y, z, BLOCK_STONE);
                }
            }
        }
        let queries = [
            (Node::new(4, 304, 8), Node::new(16, 304, 8)),
            (Node::new(4, 304, 4), Node::new(16, 304, 26)),
            (Node::new(4, 310, 8), Node::new(16, 302, 8)),
            (Node::new(4, 302, 2), Node::new(16, 306, 28)),
        ];
        for &(a, b) in &queries {
            let p = find_fly_path(&world, 0.6, 0.9, [a.x, a.y, a.z], a, b, 1)
                .expect("chemin volant du banc");
            assert!(p.last().is_some_and(|n| n.manhattan(b) <= 1));
        }
        let rounds = 30usize;
        let start_t = Instant::now();
        let mut nodes = 0usize;
        for _ in 0..rounds {
            for &(a, b) in &queries {
                if let Some(p) = find_fly_path(&world, 0.6, 0.9, [a.x, a.y, a.z], a, b, 1) {
                    nodes += p.nodes.len();
                }
            }
        }
        let elapsed = start_t.elapsed();
        let total = rounds * queries.len();
        println!(
            "[fly_pathfinding_bench] {total} recherches 3D : {:.3} ms/recherche ({:.2} ms total), {} nœuds",
            elapsed.as_secs_f64() * 1000.0 / total as f64,
            elapsed.as_secs_f64() * 1000.0,
            nodes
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


    /// Mesure reproductible des vérifications d'accessibilité budgétées
    /// (`find_path_budget` / `find_swim_path_budget`, utilisées en boucle par
    /// `pick_random_target` pour chaque candidat d'errance/fuite).
    /// `cargo test --bin minecraft_rs --profile test budget_pathfinding_bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn budget_pathfinding_bench() {
        use std::time::Instant;
        let mut world = flat_world();
        for y in 300..=302 {
            for z in 0..=19 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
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
            // Cible enfermée : explore tout le budget (cas d'échec fréquent
            // des candidats hors d'atteinte).
            (Node::new(5, 300, 9), Node::new(10, 300, 9)),
        ];
        for &(a, b) in &queries {
            let _ = find_path_budget(&world, W, H, a, b, MAX_EXPLORED_NODES);
        }
        let rounds = 200usize;
        let start = Instant::now();
        let mut ok = 0usize;
        for _ in 0..rounds {
            for &(a, b) in &queries {
                if find_path_budget(&world, W, H, a, b, MAX_EXPLORED_NODES).is_some() {
                    ok += 1;
                }
            }
        }
        let elapsed = start.elapsed();
        let total = rounds * queries.len();
        println!(
            "[budget_pathfinding_bench] {total} sondes terrestres : {:.4} ms/sonde ({:.2} ms total), {ok} réussies",
            elapsed.as_secs_f64() * 1000.0 / total as f64,
            elapsed.as_secs_f64() * 1000.0,
        );

        let world = swim_world();
        let swim_queries = [
            (Node::new(4, 300, 4), Node::new(8, 300, 8)),
            (Node::new(5, 300, 5), Node::new(9, 300, 9)),
            (Node::new(4, 303, 4), Node::new(8, 301, 8)),
            (Node::new(15, 300, 15), Node::new(11, 300, 11)),
        ];
        for &(a, b) in &swim_queries {
            let _ = find_swim_path_budget(&world, SWIM_W, SWIM_H, a, b, MAX_EXPLORED_NODES);
        }
        let rounds = 200usize;
        let start = Instant::now();
        let mut ok = 0usize;
        for _ in 0..rounds {
            for &(a, b) in &swim_queries {
                if find_swim_path_budget(&world, SWIM_W, SWIM_H, a, b, MAX_EXPLORED_NODES)
                    .is_some()
                {
                    ok += 1;
                }
            }
        }
        let elapsed = start.elapsed();
        let total = rounds * swim_queries.len();
        println!(
            "[budget_pathfinding_bench] {total} sondes aquatiques : {:.4} ms/sonde ({:.2} ms total), {ok} réussies",
            elapsed.as_secs_f64() * 1000.0 / total as f64,
            elapsed.as_secs_f64() * 1000.0,
        );
    }

    /// Dimensions d'un petit nageur (largeur/hauteur < 1 bloc : une seule
    /// cellule verticale dans la boîte d'entité `floor(bb+1)`).
    const SWIM_W: f32 = 0.6;
    const SWIM_H: f32 = 0.6;

    /// Bassin d'eau : sol de pierre à y=299, eau sur `y in 300..=303`,
    /// `x, z in 2..=18` (dans les chunks 0..=1 chargés par `flat_world`).
    fn swim_world() -> World {
        let mut world = flat_world();
        for x in 2..=18 {
            for z in 2..=18 {
                for y in 300..=303 {
                    world.set_block_world(x, y, z, BLOCK_WATER);
                }
            }
        }
        world
    }

    /// `SwimNodeEvaluator.getBlockPathType` : eau → WATER, air au-dessus
    /// d'eau → BREACH, bloc solide ou air sans eau dessous → BLOCKED ; un
    /// nageur normal ne peut ni partir ni arriver dans une cellule BREACH,
    /// le dauphin (`allow_breaching`) l'accepte avec le malus 4 + 8.
    #[test]
    fn swim_evaluateur_classe_eau_breach_et_bloc() {
        let mut world = flat_world();
        for y in 300..=301 {
            world.set_block_world(5, y, 5, BLOCK_WATER);
            world.set_block_world(6, y, 5, BLOCK_WATER);
        }
        // Air au-dessus de l'eau à (5,302,5) ; air au-dessus d'air à (7,302,5).
        let mut access = SwimAccess::new(&world, SWIM_W, SWIM_H, false);
        assert_eq!(access.cached_block_type(5, 300, 5), BlockPathType::Water);
        let t_air_over_water = access.cached_block_type(5, 302, 5);
        assert_eq!(t_air_over_water, BlockPathType::Breach);
        let t_air_over_air = access.cached_block_type(7, 302, 5);
        assert_eq!(t_air_over_air, BlockPathType::Blocked);
        let t_stone = access.cached_block_type(5, 299, 5);
        assert_eq!(t_stone, BlockPathType::Blocked);

        // Coût accepté : WATER = 8 (fluide non vide), BREACH = 4 + 8 = 12.
        assert_eq!(access.accepted(5, 300, 5), Some(8.0));
        assert_eq!(access.accepted(5, 302, 5), None, "BREACH refusé sans allow_breaching");
        let mut access_dolphin = SwimAccess::new(&world, SWIM_W, SWIM_H, true);
        assert_eq!(access_dolphin.accepted(5, 302, 5), Some(12.0));

        // Chemin en surface : un poisson bloqué dans l'air au-dessus de l'eau
        // n'a pas de départ valide ; le dauphin y parvient.
        let start_breach = Node::new(5, 302, 5);
        let goal_water = Node::new(5, 301, 5);
        assert!(
            find_swim_path(&world, SWIM_W, SWIM_H, start_breach, goal_water, false).is_none(),
            "pas de chemin depuis l'air sans allow_breaching"
        );
        let dolphin_path = find_swim_path(&world, SWIM_W, SWIM_H, start_breach, goal_water, true)
            .expect("le dauphin peut sortir de l'eau");
        assert!(dolphin_path.last().is_some_and(|n| n.manhattan(goal_water) <= 1));
    }

    /// A* aquatique 3D : les nœuds restent dans l'eau, contournent un mur
    /// plein et changent de profondeur (montée/descente).
    #[test]
    fn swim_chemin_3d_contourne_et_change_de_profondeur() {
        let mut world = swim_world();
        // Mur de x=10 sur z 2..=10, de y=300 à 303 : passage par z>=11.
        for y in 300..=303 {
            for z in 2..=10 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let start = Node::new(5, 300, 5);
        let goal = Node::new(15, 300, 5);
        let path = find_swim_path(&world, SWIM_W, SWIM_H, start, goal, false)
            .expect("chemin aquatique autour du mur");
        assert!(
            path.last().is_some_and(|n| n.manhattan(goal) <= SWIM_REACH_RANGE),
            "arrivée à portée du but : {:?}",
            path.last()
        );
        assert!(path.nodes.iter().any(|n| n.z >= 11), "contournement par z : {:?}", path.nodes);
        for n in &path.nodes {
            let state = world.get_state_world(n.x, n.y, n.z);
            assert_eq!(
                crate::world::block::block_of_state(state),
                BLOCK_WATER,
                "nœud hors de l'eau : {:?}",
                n
            );
        }

        // Montée de 300 à 303 dans la colonne d'eau (x=5,z=5).
        let deep_goal = Node::new(5, 303, 5);
        let up = find_swim_path(&world, SWIM_W, SWIM_H, start, deep_goal, false)
            .expect("nage verticale");
        assert!(up.last().is_some_and(|n| n.manhattan(deep_goal) <= SWIM_REACH_RANGE));
        assert!(up.nodes.iter().any(|n| n.y > 300), "le chemin monte : {:?}", up.nodes);
        let down = find_swim_path(&world, SWIM_W, SWIM_H, deep_goal, start, false)
            .expect("descente");
        assert!(down.last().is_some_and(|n| n.manhattan(start) <= SWIM_REACH_RANGE));
    }

    /// `SwimNodeEvaluator.getNeighbors` : 6 cardinaux dans l'ordre Java puis
    /// diagonales conditionnées aux DEUX cardinaux acceptés.
    #[test]
    fn swim_voisins_ordre_et_diagonales_conditionnees() {
        let mut world = flat_world();
        let start = Node::new(5, 300, 5);
        let diag = Node::new(6, 300, 4);
        // Seuls le départ et la diagonale sont dans l'eau : les cardinaux
        // NORTH (5,300,4) et EAST (6,300,5) sont de l'air → diagonale refusée.
        world.set_block_world(5, 300, 5, BLOCK_WATER);
        world.set_block_world(6, 300, 4, BLOCK_WATER);
        let mut access = SwimAccess::new(&world, SWIM_W, SWIM_H, false);
        let closed = NodeMap::with_capacity(16);
        let mut out = Vec::new();
        swim_neighbors_into(&mut access, start, &closed, &mut out);
        assert!(out.is_empty(), "diagonale refusée si les cardinaux manquent : {out:?}");

        // Ajout des deux cardinaux : NORTH puis EAST (ordre Java) et la
        // diagonale N+E en dernier.
        world.set_block_world(5, 300, 4, BLOCK_WATER);
        world.set_block_world(6, 300, 5, BLOCK_WATER);
        let mut access = SwimAccess::new(&world, SWIM_W, SWIM_H, false);
        swim_neighbors_into(&mut access, start, &closed, &mut out);
        let coords: Vec<(i32, i32, i32)> = out.iter().map(|(n, _)| (n.x, n.y, n.z)).collect();
        assert_eq!(coords, vec![(5, 300, 4), (6, 300, 5), (6, 300, 4)]);
        assert!(out.iter().any(|(n, _)| *n == diag));
    }

    /// `PathNavigation` en mode `WaterBoundPathNavigation` : chemin 3D suivi
    /// (composante `y` non nulle vers le haut), pas de saut, et pas de chemin
    /// hors liquide sans `allow_breaching`.
    #[test]
    fn path_navigation_water_bound_suit_le_chemin_3d() {
        let world = swim_world();
        let mut nav = PathNavigation::new();
        nav.water_bound = true;
        let pos = Vector3::new(5.5, 300.0, 5.5);
        let goal = Node::new(5, 302, 5);
        assert!(nav.ensure_path(&world, SWIM_W, SWIM_H, pos, goal), "chemin vertical");
        let (desired, jump) = nav.follow(pos, false, 0.5, W);
        assert!(!jump, "pas de saut en nage");
        assert!(desired.y > 0.0, "composante verticale de nage : {desired:?}");

        // Hors liquide : `canUpdatePath` faux → aucun chemin.
        let mut nav_air = PathNavigation::new();
        nav_air.water_bound = true;
        let air_pos = Vector3::new(5.5, 305.0, 5.5);
        assert!(!nav_air.ensure_path(&world, SWIM_W, SWIM_H, air_pos, goal));

        // Le dauphin (`allow_breaching`) peut viser l'air au-dessus de l'eau.
        let mut nav_dolphin = PathNavigation::new();
        nav_dolphin.water_bound = true;
        nav_dolphin.allow_breaching = true;
        let surface = Vector3::new(5.5, 303.0, 5.5);
        let air_goal = Node::new(5, 304, 5);
        assert!(
            nav_dolphin.ensure_path(&world, SWIM_W, SWIM_H, surface, air_goal),
            "sortie de l'eau autorisée pour le dauphin"
        );
    }

    /// **Mesure reproductible** (`#[ignore]`, comme `fly_pathfinding_bench`) :
    /// coût d'un A* aquatique 3D (`find_swim_path`) sur un bassin avec mur et
    /// changement de profondeur.
    /// `cargo test --bin minecraft_rs --profile test swim_pathfinding_bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn swim_pathfinding_bench() {
        use std::time::Instant;
        let mut world = swim_world();
        for y in 300..=302 {
            for z in 2..=10 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let queries = [
            (Node::new(4, 300, 4), Node::new(16, 300, 4)),
            (Node::new(4, 303, 4), Node::new(16, 300, 12)),
            (Node::new(5, 300, 3), Node::new(15, 301, 15)),
            (Node::new(15, 302, 8), Node::new(4, 300, 15)),
        ];
        for &(a, b) in &queries {
            find_swim_path(&world, SWIM_W, SWIM_H, a, b, false)
                .expect("chemin aquatique du banc");
        }
        let rounds = 30usize;
        let start_t = Instant::now();
        let mut nodes = 0usize;
        for _ in 0..rounds {
            for &(a, b) in &queries {
                if let Some(p) = find_swim_path(&world, SWIM_W, SWIM_H, a, b, false) {
                    nodes += p.nodes.len();
                }
            }
        }
        let elapsed = start_t.elapsed();
        let total = rounds * queries.len();
        println!(
            "[swim_pathfinding_bench] {total} recherches 3D : {:.3} ms/recherche ({:.2} ms total), {} nœuds",
            elapsed.as_secs_f64() * 1000.0 / total as f64,
            elapsed.as_secs_f64() * 1000.0,
            nodes
        );
    }
    /// La table dense `path_state_info` redonne exactement le calcul direct
    /// pour tous les états du registre.
    #[test]
    fn table_etats_pathfinding_egale_le_calcul_direct() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let count = crate::world::block::state_count();
        assert!(count > 0);
        for state in 0..count as u16 {
            let table = path_state_info(state);
            let direct = compute_path_state_info(state);
            assert_eq!(table.raw, direct.raw, "type brut état {state}");
            assert_eq!(table.neighbor, direct.neighbor, "voisin état {state}");
        }
    }

}
