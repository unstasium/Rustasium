// world/raycast.rs - DDA 3D Raycasting pour sélection de blocs
//
// DDA Amanatides & Woo : la face traversée est celle du **dernier plan franchi**,
// mémorisée au moment du pas dans la boucle (`last_face`). L'ancien calcul
// a posteriori (`t_max - t_delta`, minimum des 3 axes) renvoyait la mauvaise face
// et valait `inf - inf = NaN` dès qu'une composante de la direction était nulle.
use crate::physics::EPSILON;
use crate::world::chunk::Face;
use crate::world::world::World;
use cgmath::{InnerSpace, Point3, Vector3};
use std::sync::Mutex;

/// Résultat d'un raycast
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaycastResult {
    /// Coordonnées du bloc touché (monde)
    pub block_pos: (i32, i32, i32),
    /// Face du bloc touchée (normale sortante du bloc)
    pub face: Face,
    /// Position exacte d'impact sur la face
    pub hit_pos: Point3<f32>,
    /// Distance depuis l'origine du rayon
    pub distance: f32,
    /// État du bloc touché (forme réelle : dalle, escalier orienté…).
    pub state: u16,
}

// Dernier bloc touché par un raycast : `(x, y, z, block_id, state)`.
//
// Side-channel volontairement minimal : `app/frame.rs` ne transmet au renderer
// que la position du bloc visé (`set_targeted_block(Option<(i32, i32, i32)>)`)
// et `Renderer` n'a aucun accès au monde. Ce cache permet à `render::passes`
// de retrouver l'**état** du bloc visé pour dessiner sa shape réelle (dalle,
// escalier…) sans changer la signature appelée par `frame.rs`.
thread_local! {
    /// Dernier bloc touché par un raycast : `(x, y, z, block_id, state)`.
    ///
    /// **Thread-local** : raycast et rendu vivent sur le thread principal
    /// (aucune synchronisation nécessaire) et les tests parallèles ne se
    /// marchent plus dessus (régression : deux tests écrivaient ce cache).
    static LAST_HIT: std::cell::RefCell<Option<(i32, i32, i32, u16, u16)>> =
        const { std::cell::RefCell::new(None) };
}

/// Enregistre (ou efface) le dernier bloc touché par le DDA.
fn record_hit(hit: Option<((i32, i32, i32), u16, u16)>) {
    LAST_HIT.with(|slot| {
        *slot.borrow_mut() = hit.map(|((x, y, z), id, state)| (x, y, z, id, state));
    });
}

/// ID du bloc du dernier raycast si sa position correspond exactement à `pos`.
///
/// `None` si le cache est vide ou concerne un autre bloc (raycast plus récent,
/// monde modifié…) : le renderer retombe alors sur un cube plein.
pub fn last_hit_block_id(pos: (i32, i32, i32)) -> Option<u16> {
    LAST_HIT.with(|slot| {
        slot.borrow()
            .and_then(|(x, y, z, id, _)| if (x, y, z) == pos { Some(id) } else { None })
    })
}

/// **État** du dernier raycast si sa position correspond exactement à `pos`
/// (même cache que [`last_hit_block_id`], jamais désynchronisé).
pub fn last_hit_state(pos: (i32, i32, i32)) -> Option<u16> {
    LAST_HIT.with(|slot| {
        slot.borrow()
            .and_then(|(x, y, z, _, state)| if (x, y, z) == pos { Some(state) } else { None })
    })
}

/// Raycast DDA (Digital Differential Analyzer) 3D
/// Retourne le premier bloc **ciblable** (forme de collision non vide de son
/// **état**) réellement intersecté par le rayon.
pub fn raycast(
    world: &World,
    origin: Point3<f32>,
    direction: Vector3<f32>,
    max_distance: f32,
) -> Option<RaycastResult> {
    // Position de départ en coordonnées de blocs (entier)
    let mut x = origin.x.floor() as i32;
    let mut y = origin.y.floor() as i32;
    let mut z = origin.z.floor() as i32;

    // Direction du rayon
    let dx = direction.x;
    let dy = direction.y;
    let dz = direction.z;

    // Étape pour chaque axe (1, -1, ou 0)
    let step_x = if dx > 0.0 {
        1
    } else if dx < 0.0 {
        -1
    } else {
        0
    };
    let step_y = if dy > 0.0 {
        1
    } else if dy < 0.0 {
        -1
    } else {
        0
    };
    let step_z = if dz > 0.0 {
        1
    } else if dz < 0.0 {
        -1
    } else {
        0
    };

    // Distance (en t le long du rayon) au prochain plan de voxel pour chaque axe.
    // Un axe sans composante reste à +infini : jamais de soustraction inf - inf.
    let mut t_max_x = if step_x != 0 {
        let next_boundary = if step_x > 0 { x as f32 + 1.0 } else { x as f32 };
        (next_boundary - origin.x) / dx
    } else {
        f32::INFINITY
    };
    let mut t_max_y = if step_y != 0 {
        let next_boundary = if step_y > 0 { y as f32 + 1.0 } else { y as f32 };
        (next_boundary - origin.y) / dy
    } else {
        f32::INFINITY
    };
    let mut t_max_z = if step_z != 0 {
        let next_boundary = if step_z > 0 { z as f32 + 1.0 } else { z as f32 };
        (next_boundary - origin.z) / dz
    } else {
        f32::INFINITY
    };

    // Incrément de t pour traverser un voxel complet sur chaque axe
    let t_delta_x = if step_x != 0 {
        (1.0 / dx).abs()
    } else {
        f32::INFINITY
    };
    let t_delta_y = if step_y != 0 {
        (1.0 / dy).abs()
    } else {
        f32::INFINITY
    };
    let t_delta_z = if step_z != 0 {
        (1.0 / dz).abs()
    } else {
        f32::INFINITY
    };

    // Distance totale parcourue
    let mut distance = 0.0;

    // Face du **dernier plan franchi** : c'est la face d'entrée du voxel courant.
    // `None` tant qu'aucun pas n'a été fait (le rayon démarre dans ce voxel).
    let mut last_face: Option<Face> = None;

    // Boucle DDA
    while distance <= max_distance {
        // Forme réelle de l'état : le rayon doit **intersecter une boîte** du
        // bloc (et pas seulement entrer dans son voxel). Ex. : un rayon au-dessus
        // d'une dalle basse la traverse et touche le bloc derrière.
        let state = world.get_state_world(x, y, z);
        let boxes = raycast_boxes(state);
        if !boxes.is_empty() {
            // Sortie du voxel courant (bornée par la portée du rayon).
            let t_exit = t_max_x.min(t_max_y).min(t_max_z).min(max_distance);
            if let Some((t_hit, face)) = intersect_boxes(
                origin,
                direction,
                (x, y, z),
                boxes,
                distance,
                t_exit,
                last_face,
            ) {
                let block_id = crate::world::block::block_of_state(state);
                record_hit(Some(((x, y, z), block_id, state)));
                return Some(RaycastResult {
                    block_pos: (x, y, z),
                    face,
                    hit_pos: Point3::new(
                        origin.x + direction.x * t_hit,
                        origin.y + direction.y * t_hit,
                        origin.z + direction.z * t_hit,
                    ),
                    distance: t_hit,
                    state,
                });
            }
        }

        // Avancer vers le prochain voxel : axe dont le prochain plan est le plus
        // proche (les comparaisons avec +inf gèrent les composantes nulles).
        if t_max_x < t_max_y {
            if t_max_x < t_max_z {
                distance = t_max_x;
                x += step_x;
                t_max_x += t_delta_x;
                // On entre dans le voxel en franchissant le plan -X (West) en +X, etc.
                last_face = Some(if step_x > 0 { Face::West } else { Face::East });
            } else {
                distance = t_max_z;
                z += step_z;
                t_max_z += t_delta_z;
                last_face = Some(if step_z > 0 { Face::North } else { Face::South });
            }
        } else {
            if t_max_y < t_max_z {
                distance = t_max_y;
                y += step_y;
                t_max_y += t_delta_y;
                last_face = Some(if step_y > 0 { Face::Down } else { Face::Up });
            } else {
                distance = t_max_z;
                z += step_z;
                t_max_z += t_delta_z;
                last_face = Some(if step_z > 0 { Face::North } else { Face::South });
            }
        }
    }

    record_hit(None);
    None
}

/// Face traversée en entrant dans une boîte par son plan **min** (`dir_pos`) ou
/// **max** sur l'axe `axis` (0=X, 1=Y, 2=Z) — même convention que les pas DDA :
/// +X → West, -X → East, +Y → Down, -Y → Up, +Z → North, -Z → South.
#[inline]
fn face_for_axis(axis: usize, dir_pos: bool) -> Face {
    match axis {
        0 => {
            if dir_pos {
                Face::West
            } else {
                Face::East
            }
        }
        1 => {
            if dir_pos {
                Face::Down
            } else {
                Face::Up
            }
        }
        _ => {
            if dir_pos {
                Face::North
            } else {
                Face::South
            }
        }
    }
}

/// Première intersection du rayon avec les boîtes locales d'un état, dans
/// l'intervalle `[t_enter, t_exit]` du voxel `block`.
///
/// Retourne `(t, face)` : `t` distance d'impact, `face` face touchée. Si le
/// rayon **démarre dans** une boîte (ou entre par le plan du voxel), la face est
/// `entry_face` (dernier plan franchi) à défaut l'axe dominant de la direction.
fn intersect_boxes(
    origin: Point3<f32>,
    direction: Vector3<f32>,
    block: (i32, i32, i32),
    boxes: &[[f32; 6]],
    t_enter: f32,
    t_exit: f32,
    entry_face: Option<Face>,
) -> Option<(f32, Face)> {
    let o = [origin.x, origin.y, origin.z];
    let d = [direction.x, direction.y, direction.z];
    let base = [block.0 as f32, block.1 as f32, block.2 as f32];
    let mut best: Option<(f32, Face)> = None;

    for b in boxes {
        let min = [base[0] + b[0], base[1] + b[1], base[2] + b[2]];
        let max = [base[0] + b[3], base[1] + b[4], base[2] + b[5]];
        let mut t0 = t_enter;
        let mut t1 = t_exit;
        let mut hit_axis = usize::MAX;
        let mut hit_min_side = true;
        for a in 0..3 {
            if d[a].abs() < 1e-12 {
                // Rayon parallèle au plan : dehors si l'origine est hors de la
                // tranche (tolérance anti-grazing).
                if o[a] < min[a] - EPSILON || o[a] > max[a] + EPSILON {
                    t0 = f32::INFINITY;
                    break;
                }
                continue;
            }
            let inv = 1.0 / d[a];
            let mut ta = (min[a] - o[a]) * inv;
            let mut tb = (max[a] - o[a]) * inv;
            let mut min_side = true;
            if ta > tb {
                std::mem::swap(&mut ta, &mut tb);
                min_side = false;
            }
            if ta > t0 {
                t0 = ta;
                hit_axis = a;
                hit_min_side = min_side;
            }
            if tb < t1 {
                t1 = tb;
            }
            if t0 > t1 {
                break;
            }
        }
        if t0 > t1 || !t0.is_finite() {
            continue;
        }
        let t_hit = t0.max(t_enter).max(0.0);
        // Entrée par le plan du voxel (ou origine déjà dans la boîte) : la face
        // est celle du dernier plan franchi, sinon l'axe dominant.
        let face = if hit_axis == usize::MAX || t0 <= t_enter + EPSILON {
            entry_face.unwrap_or_else(|| face_for_direction(d[0], d[1], d[2]))
        } else {
            face_for_axis(hit_axis, hit_min_side)
        };
        if best.map_or(true, |(bt, _)| t_hit < bt) {
            best = Some((t_hit, face));
        }
    }
    best
}

/// Face « d'entrée » d'un rayon qui démarre déjà dans le voxel : axe dominant
/// de la direction (même convention que les pas DDA : +X → West, +Y → Down, …).
fn face_for_direction(dx: f32, dy: f32, dz: f32) -> Face {
    let (ax, ay, az) = (dx.abs(), dy.abs(), dz.abs());
    if ax >= ay && ax >= az {
        if dx >= 0.0 {
            Face::West
        } else {
            Face::East
        }
    } else if ay >= az {
        if dy >= 0.0 {
            Face::Down
        } else {
            Face::Up
        }
    } else if dz >= 0.0 {
        Face::North
    } else {
        Face::South
    }
}

/// Boîtes utilisées par le rayon pour un **état** de bloc : la forme de
/// **collision** exacte, ou à défaut le **contour d'interaction** Vanilla
/// (torche, plaque de pression, bouton, levier : collision vide mais cliquables
/// — `ClipContext.Block.OUTLINE`).
///
/// Vide = le rayon traverse (air, eau/lave, plantes).
#[inline]
fn raycast_boxes(state: u16) -> &'static [[f32; 6]] {
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    if !boxes.is_empty() {
        return boxes;
    }
    crate::physics::collision::interaction_outline_for_state(state).unwrap_or(boxes)
}

/// Vérifie si un bloc aux coordonnées monde est **ciblable** par le rayon :
/// la forme de collision de son **état** (ou son contour d'interaction) doit
/// être non vide.
///
/// Vanilla (`Player.pick(..., ClipContext.Block.OUTLINE, Fluid.NONE)`) : le rayon
/// traverse l'eau/lave et tout bloc sans forme. Données Prismarine par état
/// (`minecraft_data::collision_boxes_for_state`, source de
/// `physics::collision::block_collision_boxes_for_state`) avec repli interne :
/// air/eau/lave/plantes → vide ; dalles/escaliers → boîtes ; torches, plaques,
/// boutons et leviers → contour d'interaction (`interaction_outline_for_state`).
///
/// Limitation connue : les plantes (herbe haute, pissenlit, coquelicot, blé…)
/// ont une shape de **collision** vide dans les données et aucun contour
/// d'interaction, donc ne sont pas ciblables ; Vanilla les cible via leur
/// *outline* shape. On n'invente pas de boîte ici.
#[inline]
fn is_targetable(world: &World, x: i32, y: i32, z: i32) -> bool {
    let state = world.get_state_world(x, y, z);
    !raycast_boxes(state).is_empty()
}

/// Type de source visée par [`raycast_fluid_source`]
/// (`ClipContext.Fluid.SOURCE_ONLY` + blocs `BucketPickup`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluidSourceHit {
    /// Source d'eau (`water`, `level=0`).
    Water,
    /// Source de lave (`lava`, `level=0`).
    Lava,
    /// Bloc auquel l'état `waterlogged=true` donne une source d'eau
    /// (`SimpleWaterloggedBlock`).
    Waterlogged,
    /// Bloc de neige poudreuse (`PowderSnowBlock implements BucketPickup`).
    PowderSnow,
}

/// Rayon de source de fluide (`BucketItem.use` / `BottleItem.use` :
/// `ClipContext.Fluid.SOURCE_ONLY`).
///
/// Traverse l'air, les blocs sans collision et les fluides **non sources** ;
/// renvoie la première source d'eau/lave, le premier bloc waterloggé ou le
/// premier bloc de neige poudreuse rencontré avant tout bloc solide
/// (`raycast_boxes` non vide). C'est le rayon utilisé pour remplir un seau ou
/// une bouteille en verre.
pub fn raycast_fluid_source(
    world: &World,
    origin: Point3<f32>,
    direction: Vector3<f32>,
    max_distance: f32,
) -> Option<((i32, i32, i32), FluidSourceHit)> {
    use crate::world::fluid::{fluid_of_state, is_waterlogged, state_is_source, FluidKind};

    if direction.x == 0.0 && direction.y == 0.0 && direction.z == 0.0 {
        return None;
    }
    let mut x = origin.x.floor() as i32;
    let mut y = origin.y.floor() as i32;
    let mut z = origin.z.floor() as i32;
    let dx = direction.x;
    let dy = direction.y;
    let dz = direction.z;
    let step_x = if dx > 0.0 {
        1
    } else if dx < 0.0 {
        -1
    } else {
        0
    };
    let step_y = if dy > 0.0 {
        1
    } else if dy < 0.0 {
        -1
    } else {
        0
    };
    let step_z = if dz > 0.0 {
        1
    } else if dz < 0.0 {
        -1
    } else {
        0
    };
    let mut t_max_x = if step_x != 0 {
        let next = if step_x > 0 { x as f32 + 1.0 } else { x as f32 };
        (next - origin.x) / dx
    } else {
        f32::INFINITY
    };
    let mut t_max_y = if step_y != 0 {
        let next = if step_y > 0 { y as f32 + 1.0 } else { y as f32 };
        (next - origin.y) / dy
    } else {
        f32::INFINITY
    };
    let mut t_max_z = if step_z != 0 {
        let next = if step_z > 0 { z as f32 + 1.0 } else { z as f32 };
        (next - origin.z) / dz
    } else {
        f32::INFINITY
    };
    let t_delta_x = if step_x != 0 {
        (1.0 / dx).abs()
    } else {
        f32::INFINITY
    };
    let t_delta_y = if step_y != 0 {
        (1.0 / dy).abs()
    } else {
        f32::INFINITY
    };
    let t_delta_z = if step_z != 0 {
        (1.0 / dz).abs()
    } else {
        f32::INFINITY
    };

    let mut distance = 0.0f32;
    let mut steps = 0;
    while distance <= max_distance && steps < 8192 {
        steps += 1;
        let state = world.get_state_world(x, y, z);
        // Neige poudreuse : `BucketPickup` malgré une collision vide.
        if crate::world::block::block_of_state(state)
            == crate::world::gen::blocks::BLOCK_POWDER_SNOW
        {
            return Some(((x, y, z), FluidSourceHit::PowderSnow));
        }
        // Colonne de bulles (`BucketPickup`, `getFluidState` = eau source) :
        // le seau la prélève (le bloc devient de l'air), la bouteille la voit
        // comme une source d'eau sans la retirer.
        if crate::world::block::bubble_column::is_bubble_column_state(state) {
            return Some(((x, y, z), FluidSourceHit::Water));
        }
        if is_waterlogged(state) {
            return Some(((x, y, z), FluidSourceHit::Waterlogged));
        }
        if let Some(kind) = fluid_of_state(state) {
            if state_is_source(state) {
                return Some((
                    (x, y, z),
                    match kind {
                        FluidKind::Water => FluidSourceHit::Water,
                        FluidKind::Lava => FluidSourceHit::Lava,
                    },
                ));
            }
        }
        if !raycast_boxes(state).is_empty() {
            return None;
        }

        if t_max_x < t_max_y {
            if t_max_x < t_max_z {
                distance = t_max_x;
                x += step_x;
                t_max_x += t_delta_x;
            } else {
                distance = t_max_z;
                z += step_z;
                t_max_z += t_delta_z;
            }
        } else if t_max_y < t_max_z {
            distance = t_max_y;
            y += step_y;
            t_max_y += t_delta_y;
        } else {
            distance = t_max_z;
            z += step_z;
            t_max_z += t_delta_z;
        }
    }
    None
}

/// Raycast depuis la caméra du joueur (utilitaire)
pub fn raycast_from_camera(
    world: &World,
    camera_pos: Point3<f32>,
    camera_yaw: f32,
    camera_pitch: f32,
    reach: f32,
) -> Option<RaycastResult> {
    // Calculer le vecteur direction depuis yaw/pitch
    let yaw_rad = camera_yaw.to_radians();
    let pitch_rad = camera_pitch.to_radians();

    let direction = Vector3::new(
        yaw_rad.cos() * pitch_rad.cos(),
        -pitch_rad.sin(),
        yaw_rad.sin() * pitch_rad.cos(),
    )
    .normalize();

    raycast(world, camera_pos, direction, reach)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        Chunk, BLOCK_GRASS_PLANT, BLOCK_OAK_SLAB, BLOCK_OAK_STAIRS, BLOCK_STONE, BLOCK_WATER,
    };
    use std::sync::Arc;

    /// Monde de test : chunks (0,0), (-1,0), (0,-1) et (-1,-1) **vides** (pas de
    /// terrain généré), pour contrôler exactement les blocs traversés autour de
    /// l'origine (un rayon peut sortir du chunk (0,0)).
    fn empty_world() -> World {
        let mut world = World::new();
        for (cx, cz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
            world
                .chunks
                .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
        }
        world
    }

    /// Table de tests paramétrée : les 6 directions cardinales + la diagonale de
    /// l'audit (0.894, 0.447, 0) → (1,1,0) attendue **Down** (et non South).
    #[test]
    fn face_traversee_6_directions_et_diagonale() {
        let diag = Vector3::new(2.0, 1.0, 0.0).normalize();
        let cases: [(Point3<f32>, Vector3<f32>, (i32, i32, i32), Face, f32); 7] = [
            (
                Point3::new(0.5, 0.5, 0.5),
                Vector3::new(1.0, 0.0, 0.0),
                (1, 0, 0),
                Face::West,
                0.5,
            ),
            (
                Point3::new(0.5, 0.5, 0.5),
                Vector3::new(-1.0, 0.0, 0.0),
                (-1, 0, 0),
                Face::East,
                0.5,
            ),
            (
                Point3::new(0.5, 0.5, 0.5),
                Vector3::new(0.0, 1.0, 0.0),
                (0, 1, 0),
                Face::Down,
                0.5,
            ),
            // -Y : origine remontée (le monde ne descend pas sous y = 0) ;
            // le rayon entre dans (0,1,0) par le plan y = 2 → distance 0.5.
            (
                Point3::new(0.5, 2.5, 0.5),
                Vector3::new(0.0, -1.0, 0.0),
                (0, 1, 0),
                Face::Up,
                0.5,
            ),
            (
                Point3::new(0.5, 0.5, 0.5),
                Vector3::new(0.0, 0.0, 1.0),
                (0, 0, 1),
                Face::North,
                0.5,
            ),
            (
                Point3::new(0.5, 0.5, 0.5),
                Vector3::new(0.0, 0.0, -1.0),
                (0, 0, -1),
                Face::South,
                0.5,
            ),
            (
                Point3::new(0.5, 0.5, 0.5),
                diag,
                (1, 1, 0),
                Face::Down,
                5.0f32.sqrt() / 2.0,
            ),
        ];

        for (i, (origin, dir, block, face, dist)) in cases.iter().enumerate() {
            let mut world = empty_world();
            world.set_block_world(block.0, block.1, block.2, BLOCK_STONE);
            let hit = raycast(&world, *origin, *dir, 5.0)
                .unwrap_or_else(|| panic!("cas {i} : aucun bloc touché"));
            assert_eq!(hit.block_pos, *block, "cas {i} : mauvais bloc");
            assert_eq!(hit.face, *face, "cas {i} : mauvaise face");
            assert!(
                (hit.distance - *dist).abs() < 1e-4,
                "cas {i} : distance {} ≠ {dist}",
                hit.distance
            );
        }
    }

    /// Direction à composante Y nulle : l'ancien `t_max - t_delta` valait
    /// `inf - inf = NaN` et toutes les comparaisons étaient fausses.
    #[test]
    fn direction_avec_y_nul_pas_de_nan() {
        let mut world = empty_world();
        world.set_block_world(1, 0, 2, BLOCK_STONE);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.5, 0.5),
            Vector3::new(1.0, 0.0, 2.0).normalize(),
            5.0,
        )
        .expect("le rayon (dir.y = 0) doit toucher (1,0,2)");
        assert_eq!(hit.block_pos, (1, 0, 2));
        assert_eq!(hit.face, Face::North);
        assert!((hit.distance - 0.75 * 5.0f32.sqrt()).abs() < 1e-4);
    }

    /// Vanilla : `Player.pick(..., Fluid.NONE)` → le rayon traverse l'eau.
    #[test]
    fn leau_ne_bloque_pas_le_rayon() {
        let mut world = empty_world();
        world.set_block_world(1, 0, 0, BLOCK_WATER);
        world.set_block_world(2, 0, 0, BLOCK_STONE);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.5, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la pierre derrière l'eau doit être touchée");
        assert_eq!(hit.block_pos, (2, 0, 0));
        assert_eq!(hit.face, Face::West);
        assert!((hit.distance - 1.5).abs() < 1e-6);
    }

    /// Une shape non vide est ciblable : dalle, mais aussi herbe haute via son
    /// contour d'interaction Vanilla (`TallGrassBlock.SHAPE`).
    #[test]
    fn dalle_et_plante_ciblables() {
        crate::minecraft_data::init();
        let mut world = empty_world();
        world.set_block_world(1, 0, 0, BLOCK_OAK_SLAB);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.5, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la dalle doit être ciblable");
        assert_eq!(hit.block_pos, (1, 0, 0));
        assert_eq!(hit.face, Face::West);

        let mut world = empty_world();
        // Plante soutenue par un bloc de terre (sinon `updateShape` la casse).
        world.set_block_world(1, 99, 0, crate::world::chunk::BLOCK_DIRT);
        world.set_block_world(1, 100, 0, BLOCK_GRASS_PLANT);
        world.set_block_world(2, 100, 0, BLOCK_STONE);
        // Hauteur y = 0.5 : dans la boîte `2..14 × 0..13 × 2..14` /16.
        let hit = raycast(
            &world,
            Point3::new(0.5, 100.5, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("l'herbe haute doit être ciblable");
        assert_eq!(hit.block_pos, (1, 100, 0));
        assert_eq!(hit.face, Face::West);
        assert!((hit.distance - 0.625).abs() < 1e-4);
        // Au-dessus de la plante (y = 100.9 > 13/16) : le rayon traverse.
        let hit = raycast(
            &world,
            Point3::new(0.5, 100.9, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la pierre derrière la plante doit être touchée");
        assert_eq!(hit.block_pos, (2, 100, 0));
    }

    /// **Contour d'interaction** : une torche (collision vide) est ciblable à sa
    /// hauteur (`ClipContext.Block.OUTLINE` Vanilla) ; au-dessus de la flamme le
    /// rayon passe. Même chose pour une plaque de pression.
    #[test]
    fn torche_et_plaque_ciblables_par_contour() {
        data();
        use crate::world::block::{default_state, state_with};

        // Torche posée sur le sol : boîte 6..10 × 0..10 × 6..10 (en 1/16).
        let torch = default_state(crate::minecraft_data::id_by_name("torch").unwrap());
        let mut world = empty_world();
        world.set_state_world(1, 0, 0, torch);
        world.set_block_world(2, 0, 0, BLOCK_STONE);
        // Hauteur de la torche (y ≈ 0.4) : touchée, face ouest.
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.4, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la torche doit être ciblable");
        assert_eq!(hit.block_pos, (1, 0, 0));
        assert_eq!(hit.state, torch);
        assert_eq!(hit.face, Face::West);
        // Au-dessus (y ≈ 0.8, hors de la boîte 0..0.625) : le rayon traverse.
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.8, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la pierre derrière la torche doit être touchée");
        assert_eq!(
            hit.block_pos,
            (2, 0, 0),
            "au-dessus de la torche : traversé"
        );

        // Plaque de pression (1/16 de haut) : ciblable à ras du sol, traversée
        // au-dessus.
        let plate = state_with(
            crate::minecraft_data::id_by_name("oak_pressure_plate").unwrap(),
            &[("powered", "false")],
        )
        .unwrap();
        let mut world = empty_world();
        world.set_state_world(1, 0, 0, plate);
        world.set_block_world(2, 0, 0, BLOCK_STONE);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.03, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la plaque doit être ciblable");
        assert_eq!(hit.block_pos, (1, 0, 0));
        assert_eq!(hit.state, plate);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.5, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la pierre derrière la plaque doit être touchée");
        assert_eq!(
            hit.block_pos,
            (2, 0, 0),
            "au-dessus de la plaque : traversé"
        );
    }

    /// Rayon démarrant dans un bloc ciblable : renvoyé à distance 0, avec la
    /// face déduite de l'axe dominant (aucun plan n'a été franchi).
    #[test]
    fn bloc_englobant_lorigine() {
        let mut world = empty_world();
        world.set_block_world(0, 0, 0, BLOCK_STONE);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.5, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("le bloc de l'origine doit être touché");
        assert_eq!(hit.block_pos, (0, 0, 0));
        assert_eq!(hit.distance, 0.0);
        assert_eq!(hit.face, Face::West); // axe dominant +X
    }

    /// Le rayon ne cible jamais l'air, même sans aucune donnée Prismarine chargée.
    #[test]
    fn air_non_ciblable() {
        let world = empty_world();
        assert!(raycast(
            &world,
            Point3::new(0.5, 0.5, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0
        )
        .is_none());
        assert!(!is_targetable(&world, 0, 0, 0));
    }

    // ── États : forme réelle et cache ────────────────────────────────────────

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Le résultat porte l'**état** touché et le cache `last_hit_state` reste
    /// synchronisé avec `last_hit_block_id`.
    #[test]
    fn etat_dans_le_resultat_et_cache() {
        data();
        use crate::world::block::{block_of_state, state_with};
        let east = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();

        let mut world = empty_world();
        world.set_state_world(1, 0, 0, east);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.5, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("l'escalier doit être ciblé");
        assert_eq!(hit.state, east);
        assert_eq!(hit.block_pos, (1, 0, 0));
        assert_eq!(block_of_state(hit.state), BLOCK_OAK_STAIRS);
        // Cache : les deux accesseurs concernent la même position.
        assert_eq!(last_hit_state((1, 0, 0)), Some(east));
        assert_eq!(last_hit_block_id((1, 0, 0)), Some(BLOCK_OAK_STAIRS));
        assert_eq!(last_hit_state((2, 0, 0)), None);
        assert_eq!(last_hit_block_id((2, 0, 0)), None);
    }

    /// **Forme réelle de l'état** : un rayon au-dessus d'une dalle basse la
    /// traverse et touche le bloc derrière ; un rayon à sa hauteur la touche.
    #[test]
    fn dalle_forme_reelle_pas_la_boite_pleine() {
        data();
        use crate::world::block::state_with;
        let bottom = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();

        // y = 0.75 : au-dessus de la dalle (0..0.5) → traverse jusqu'à la pierre.
        let mut world = empty_world();
        world.set_state_world(1, 0, 0, bottom);
        world.set_block_world(2, 0, 0, BLOCK_STONE);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.75, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la pierre derrière la dalle doit être touchée");
        assert_eq!(
            hit.block_pos,
            (2, 0, 0),
            "la dalle ne bloque pas au-dessus d'elle"
        );
        assert_eq!(hit.face, Face::West);

        // y = 0.25 : dans la dalle → touchée, avec son état exact.
        let mut world = empty_world();
        world.set_state_world(1, 0, 0, bottom);
        let hit = raycast(
            &world,
            Point3::new(0.5, 0.25, 0.5),
            Vector3::new(1.0, 0.0, 0.0),
            5.0,
        )
        .expect("la dalle doit être ciblée à sa hauteur");
        assert_eq!(hit.block_pos, (1, 0, 0));
        assert_eq!(hit.state, bottom);
        assert_eq!(hit.face, Face::West);
        assert!((hit.distance - 0.5).abs() < 1e-6);
    }

    /// `raycast_fluid_source` : source d'eau/lave, eau non source traversée,
    /// neige poudreuse, bloc waterloggé et bloc solide bloquant.
    #[test]
    fn raycast_source_fluide_eau_lave_neige_et_waterlog() {
        data();
        use crate::world::block::{default_state, state_with};
        use crate::world::fluid::{fluid_source_state, fluid_state, FluidKind};
        use crate::world::gen::blocks::BLOCK_POWDER_SNOW;
        let origin = Point3::new(0.5, 0.5, 0.5);
        let dir = Vector3::new(1.0, 0.0, 0.0);

        // Eau source → Water, le bloc est retiré par le seau.
        let mut world = empty_world();
        world.set_state_world(1, 0, 0, fluid_source_state(FluidKind::Water));
        assert_eq!(
            raycast_fluid_source(&world, origin, dir, 5.0),
            Some(((1, 0, 0), FluidSourceHit::Water))
        );

        // Lave source → Lava.
        let mut world = empty_world();
        world.set_state_world(1, 0, 0, fluid_source_state(FluidKind::Lava));
        assert_eq!(
            raycast_fluid_source(&world, origin, dir, 5.0),
            Some(((1, 0, 0), FluidSourceHit::Lava))
        );

        // Eau qui coule (non source) : traversée, aucune source derrière.
        let mut world = empty_world();
        let flowing = fluid_state(FluidKind::Water, 1);
        world.set_state_world(1, 0, 0, flowing);
        assert_eq!(raycast_fluid_source(&world, origin, dir, 5.0), None);

        // Eau non source puis source plus loin : la source est trouvée.
        world.set_state_world(2, 0, 0, fluid_source_state(FluidKind::Water));
        assert_eq!(
            raycast_fluid_source(&world, origin, dir, 5.0),
            Some(((2, 0, 0), FluidSourceHit::Water))
        );

        // Un bloc solide avant la source bloque le rayon.
        world.set_block_world(1, 0, 0, BLOCK_STONE);
        assert_eq!(raycast_fluid_source(&world, origin, dir, 5.0), None);

        // Neige poudreuse (`BucketPickup` à collision vide).
        let mut world = empty_world();
        world.set_state_world(1, 0, 0, default_state(BLOCK_POWDER_SNOW));
        assert_eq!(
            raycast_fluid_source(&world, origin, dir, 5.0),
            Some(((1, 0, 0), FluidSourceHit::PowderSnow))
        );

        // Trappe waterloggée (`SimpleWaterloggedBlock`) → Waterlogged.
        let mut world = empty_world();
        let trapdoor = crate::minecraft_data::id_by_name("oak_trapdoor").unwrap();
        let wet = state_with(trapdoor, &[("waterlogged", "true")]).unwrap();
        world.set_state_world(1, 0, 0, wet);
        assert_eq!(
            raycast_fluid_source(&world, origin, dir, 5.0),
            Some(((1, 0, 0), FluidSourceHit::Waterlogged))
        );

        // Colonne de bulles → Water (BucketPickup, eau source côté fluide).
        let mut world = empty_world();
        let col = crate::world::block::bubble_column::bubble_column_state(false);
        world.set_state_world(1, 0, 0, col);
        assert_eq!(
            raycast_fluid_source(&world, origin, dir, 5.0),
            Some(((1, 0, 0), FluidSourceHit::Water))
        );

        // Hors portée : rien.
        let mut world = empty_world();
        world.set_state_world(8, 0, 0, fluid_source_state(FluidKind::Water));
        assert_eq!(raycast_fluid_source(&world, origin, dir, 5.0), None);
    }
}
