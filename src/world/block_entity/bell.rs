// world/block_entity/bell.rs — Cloche (`BellBlock`, `BellBlockEntity`,
// Minecraft 1.20.1).
//
// Portage de :
//   · `BellBlock.getStateForPlacement` / `canSurvive` / `updateShape` :
//     attachement `floor` / `ceiling` / `single_wall` / `double_wall`,
//     `facing`, support plein ou centre (`canAttach` / `canSupportCenter`) ;
//   · `BellBlockEntity` : `ticks`, `shaking` (durée 50), `clickDirection`,
//     `resonating` / `resonationTicks` (5 ticks avant résonance, 40 ticks de
//     résonance, `Glowing` 60 ticks sur les raiders à moins de 48 blocs) ;
//   · `BellRenderer.render` : formule exacte `Mth.sin(f / π) / (4 + f/3)`
//     (`f = ticks + partialTick`) et axe nord/sud (`xRot`) ou est/ouest
//     (`zRot`) — le rendu BER est branché dans `app/frame.rs`.
//
// Écarts documentés :
//   · le cache `nearbyEntities` / `lastRingTimestamp` (60 ticks) n'est pas
//     conservé : l'app interroge les entités vivantes proches à chaque tick ;
//   · l'événement `HEARD_BELL_TIME` du Brain des villageois n'est pas posé ;
//   · les particules de résonance sont émises côté app avec la formule
//     `MutableInt(16700985) += 5` et la couleur ARGB correspondante.

use crate::world::block::{block_of_state, property, state_with, state_with_over};
use crate::world::chunk::Face;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// Durée de balancement (`BellBlockEntity` : `ticks >= 50`).
pub const DURATION: i32 = 50;
/// Durée de `Glowing` appliquée aux raiders (`GLOW_DURATION`).
pub const GLOW_DURATION: i32 = 60;
/// Nombre maximum de ticks de résonance (`MAX_RESONATION_TICKS`).
pub const MAX_RESONATION_TICKS: i32 = 40;
/// Ticks de balancement avant de tester la résonance.
pub const TICKS_BEFORE_RESONATION: i32 = 5;
/// Rayon de recherche des raiders (`SEARCH_RADIUS`).
pub const SEARCH_RADIUS: f64 = 48.0;
/// Rayon d'audition (`HEAR_BELL_RADIUS`) — non utilisé ici (Brain absent).
pub const HEAR_BELL_RADIUS: f64 = 32.0;
/// Rayon de mise en surbrillance des raiders (`HIGHLIGHT_RAIDERS_RADIUS`).
pub const HIGHLIGHT_RAIDERS_RADIUS: f64 = 48.0;

/// `BellBlock` : bloc `bell`.
pub fn is_bell_block(block_id: u16) -> bool {
    crate::minecraft_data::block_name(block_id) == "bell"
}

/// État transient de `BellBlockEntity` (aucun champ n'est sauvegardé en NBT).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BellState {
    /// Compteur de balancement (`ticks`), remis à 0 après 50 ticks.
    pub ticks: i32,
    /// La cloche est en train de sonner/balancer.
    pub shaking: bool,
    /// `clickDirection` : direction du dernier coup (ou `facing` en redstone).
    pub click_direction: Option<Face>,
    /// `resonating`.
    pub resonating: bool,
    /// `resonationTicks`.
    pub resonation_ticks: i32,
}

impl Default for BellState {
    fn default() -> Self {
        Self {
            ticks: 0,
            shaking: false,
            click_direction: None,
            resonating: false,
            resonation_ticks: 0,
        }
    }
}

impl BellState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `BellBlockEntity.triggerEvent(1, dir)` / `onHit` : démarre le
    /// balancement, oriente le coup et remet la résonance à zéro.
    pub fn on_hit(&mut self, direction: Face) {
        self.click_direction = Some(direction);
        self.resonation_ticks = 0;
        self.ticks = 0;
        self.shaking = true;
    }

    /// Partie « animation » de `BellBlockEntity.tick` : `++ticks` puis arrêt à
    /// 50 ticks (`shaking=false`, `ticks=0`).
    pub fn tick_animation(&mut self) {
        if self.shaking {
            self.ticks += 1;
        }
        if self.ticks >= DURATION {
            self.shaking = false;
            self.ticks = 0;
        }
    }

    /// Condition Vanilla de démarrage de la résonance (`ticks >= 5 &&
    /// resonationTicks == 0 && areRaidersNearby`).
    pub fn should_start_resonation(&self, raiders_nearby: bool) -> bool {
        self.ticks >= TICKS_BEFORE_RESONATION
            && self.resonation_ticks == 0
            && raiders_nearby
    }

    /// `BellBlockEntity.tick` : avance la résonance ; retourne `true` le tick
    /// où elle se termine (action : `Glowing` + particules).
    pub fn step_resonation(&mut self) -> bool {
        if !self.resonating {
            return false;
        }
        if self.resonation_ticks < MAX_RESONATION_TICKS {
            self.resonation_ticks += 1;
            false
        } else {
            self.resonating = false;
            true
        }
    }

    /// Angle `f3` de `BellRenderer.render` (radians signés) :
    /// `sin(ticks / π) / (4 + ticks / 3)`, positif vers sud/ouest.
    pub fn swing_radians(&self) -> f32 {
        if !self.shaking {
            return 0.0;
        }
        let f = self.ticks as f32;
        let f3 = (f / std::f32::consts::PI).sin() / (4.0 + f / 3.0);
        match self.click_direction {
            Some(Face::North) => -f3,
            Some(Face::South) => f3,
            Some(Face::East) => -f3,
            Some(Face::West) => f3,
            _ => 0.0,
        }
    }
}

/// Enregistre un coup (`onHit`) sur la cloche à `pos` et met à jour son
/// `BellBlockEntity` (créé s'il manque).
pub fn ring_at(world: &mut World, pos: Pos, direction: Face) {
    if !is_bell_block(block_of_state(world.get_state_world(pos.0, pos.1, pos.2))) {
        return;
    }
    let mut state = match crate::world::block_entity::get(pos) {
        Some(crate::world::block_entity::BlockEntity::Bell(b)) => b,
        _ => BellState::new(),
    };
    state.on_hit(direction);
    crate::world::block_entity::store(
        pos,
        crate::world::block_entity::BlockEntity::Bell(state),
    );
}

fn opposite_face(face: Face) -> Face {
    match face {
        Face::North => Face::South,
        Face::South => Face::North,
        Face::West => Face::East,
        Face::East => Face::West,
        Face::Up => Face::Down,
        Face::Down => Face::Up,
    }
}

fn face_from_name(name: &str) -> Face {
    match name {
        "south" => Face::South,
        "west" => Face::West,
        "east" => Face::East,
        "up" => Face::Up,
        "down" => Face::Down,
        _ => Face::North,
    }
}

fn face_name(face: Face) -> &'static str {
    match face {
        Face::North => "north",
        Face::South => "south",
        Face::West => "west",
        Face::East => "east",
        Face::Up => "up",
        Face::Down => "down",
    }
}

fn horizontal_facing_for_yaw(yaw: f32) -> &'static str {
    let a = yaw.rem_euclid(360.0);
    if !(45.0..315.0).contains(&a) {
        "east"
    } else if a < 135.0 {
        "south"
    } else if a < 225.0 {
        "west"
    } else {
        "north"
    }
}

fn offset(pos: Pos, face: Face) -> Pos {
    let (dx, dy, dz) = face.normal();
    (pos.0 + dx, pos.1 + dy, pos.2 + dz)
}

/// `BlockState.isFaceSturdy(level, pos, face)` (support plein) : utilise les
/// boîtes de collision de l'état (équivalent pour les blocs pleins usuels).
fn face_full_at(world: &World, pos: Pos, face: Face) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    crate::world::block_model::is_face_full(boxes, face)
}

/// `Block.canSupportCenter` : face centre (`SupportType.CENTER`).
fn face_center_at(world: &World, pos: Pos, face: Face) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    crate::world::block_entity::sign::face_sturdy_center(state, face)
}

/// Support d'une cloche murale orientée `facing` : le voisin dans la direction
/// `facing` doit avoir une face opposée pleine (`FaceAttached...canAttach`).
fn wall_support(world: &World, pos: Pos, facing: Face) -> bool {
    let neighbor = offset(pos, facing);
    face_full_at(world, neighbor, opposite_face(facing))
}

fn wall_support_flipped(world: &World, pos: Pos, facing: Face) -> bool {
    let opp = opposite_face(facing);
    let neighbor = offset(pos, opp);
    face_full_at(world, neighbor, facing)
}

/// `BellBlock.canSurvive`.
pub fn can_survive(world: &World, state: u16, pos: Pos) -> bool {
    let attachment = property(state, "attachment").unwrap_or("floor");
    let facing = face_from_name(property(state, "facing").unwrap_or("north"));
    match attachment {
        "floor" => face_full_at(world, (pos.0, pos.1 - 1, pos.2), Face::Up),
        "ceiling" => face_center_at(world, (pos.0, pos.1 + 1, pos.2), Face::Down),
        "single_wall" | "double_wall" => wall_support(world, pos, facing),
        _ => false,
    }
}

/// `BellBlock.getStateForPlacement` : `face` est la face cliquée (le voisin
/// cliqué pour une attache murale), `player_yaw` le yaw moteur du joueur.
pub fn placement_state(
    world: &World,
    pos: Pos,
    face: Face,
    player_yaw: f32,
) -> Option<u16> {
    let bell = crate::minecraft_data::id_by_name("bell")?;
    let make = |attachment: &str, facing: &str| {
        state_with(
            bell,
            &[
                ("attachment", attachment),
                ("facing", facing),
                ("powered", "false"),
            ],
        )
    };
    if matches!(face, Face::Up | Face::Down) {
        let attachment = if face == Face::Down { "ceiling" } else { "floor" };
        let facing = horizontal_facing_for_yaw(player_yaw);
        let state = make(attachment, facing)?;
        return can_survive(world, state, pos).then_some(state);
    }
    let facing = opposite_face(face);
    let facing_name = face_name(facing);
    let axis_x = matches!(face, Face::East | Face::West);
    let double_wall = if axis_x {
        face_full_at(world, offset(pos, Face::West), Face::East)
            && face_full_at(world, offset(pos, Face::East), Face::West)
    } else {
        face_full_at(world, offset(pos, Face::North), Face::South)
            && face_full_at(world, offset(pos, Face::South), Face::North)
    };
    let wall_attachment = if double_wall { "double_wall" } else { "single_wall" };
    if let Some(state) = make(wall_attachment, facing_name) {
        if can_survive(world, state, pos) {
            return Some(state);
        }
    }
    // Repli Vanilla : sol si le bloc dessous est plein, plafond sinon, en
    // gardant `facing = cliquée opposée`.
    let floor = face_full_at(world, (pos.0, pos.1 - 1, pos.2), Face::Up);
    let attachment = if floor { "floor" } else { "ceiling" };
    let state = make(attachment, facing_name)?;
    can_survive(world, state, pos).then_some(state)
}

/// `BellBlock.updateShape` / `neighborChanged` minimal : recalcule
/// l'attachement depuis le monde (support perdu → air ; `double_wall` →
/// `single_wall` si un seul mur reste ; `single_wall` → `double_wall` si le
/// second mur apparaît).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_bell_block(block_of_state(state)) {
        return Vec::new();
    }
    let attachment = property(state, "attachment").unwrap_or("floor");
    let facing = face_from_name(property(state, "facing").unwrap_or("north"));
    let next: Option<u16> = match attachment {
        "floor" => {
            if face_full_at(world, (pos.0, pos.1 - 1, pos.2), Face::Up) {
                None
            } else {
                Some(crate::world::chunk::BLOCK_AIR)
            }
        }
        "ceiling" => {
            if face_center_at(world, (pos.0, pos.1 + 1, pos.2), Face::Down) {
                None
            } else {
                Some(crate::world::chunk::BLOCK_AIR)
            }
        }
        "single_wall" => {
            if !wall_support(world, pos, facing) {
                Some(crate::world::chunk::BLOCK_AIR)
            } else if wall_support_flipped(world, pos, facing) {
                state_with_over(state, &[("attachment", "double_wall")])
            } else {
                None
            }
        }
        "double_wall" => {
            let same = wall_support(world, pos, facing);
            let flipped = wall_support_flipped(world, pos, facing);
            if same && flipped {
                None
            } else if same {
                state_with_over(state, &[("attachment", "single_wall")])
            } else if flipped {
                let new_facing = face_name(opposite_face(facing));
                state_with_over(
                    state,
                    &[("attachment", "single_wall"), ("facing", new_facing)],
                )
            } else {
                Some(crate::world::chunk::BLOCK_AIR)
            }
        }
        _ => None,
    };
    let Some(next) = next else {
        return Vec::new();
    };
    if next == state {
        return Vec::new();
    }
    world.set_state_world(pos.0, pos.1, pos.2, next);
    if next == crate::world::chunk::BLOCK_AIR {
        crate::world::block_entity::forget(pos);
    }
    vec![(pos.0.div_euclid(16), pos.2.div_euclid(16))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_STONE};
    use crate::world::world::World;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn world_with_chunk() -> World {
        let mut w = World::with_seed(1);
        w.chunks.insert(
            (0, 0),
            Arc::new(Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        w
    }

    fn bell_state(attachment: &str, facing: &str) -> u16 {
        let bell = crate::minecraft_data::id_by_name("bell").unwrap();
        state_with(
            bell,
            &[
                ("attachment", attachment),
                ("facing", facing),
                ("powered", "false"),
            ],
        )
        .unwrap()
    }

    #[test]
    fn etat_balancement_et_angle_vanilla() {
        let mut s = BellState::new();
        assert_eq!(s.swing_radians(), 0.0);
        s.on_hit(Face::South);
        assert!(s.shaking);
        assert_eq!(s.ticks, 0);
        s.ticks = 7;
        let f = 7.0f32;
        let expected = (f / std::f32::consts::PI).sin() / (4.0 + f / 3.0);
        assert!((s.swing_radians() - expected).abs() < 1e-6);
        s.on_hit(Face::North);
        s.ticks = 7;
        assert!((s.swing_radians() + expected).abs() < 1e-6);
        s.on_hit(Face::East);
        s.ticks = 7;
        assert!((s.swing_radians() + expected).abs() < 1e-6);
        s.on_hit(Face::West);
        s.ticks = 7;
        assert!((s.swing_radians() - expected).abs() < 1e-6);
        s.click_direction = Some(Face::Up);
        s.ticks = 7;
        assert_eq!(s.swing_radians(), 0.0);

        // Animation : 50 ticks puis retour au repos.
        s = BellState::new();
        s.on_hit(Face::South);
        for _ in 0..49 {
            s.tick_animation();
            assert!(s.shaking);
        }
        s.tick_animation();
        assert!(!s.shaking);
        assert_eq!(s.ticks, 0);

        // Résonance : démarrage à ticks>=5 et resonationTicks==0, 40 ticks
        // d'incrément puis action au tick suivant.
        s = BellState::new();
        s.on_hit(Face::South);
        for _ in 0..4 {
            s.tick_animation();
        }
        assert!(!s.should_start_resonation(true), "ticks=4 < 5");
        s.tick_animation();
        assert!(s.should_start_resonation(true));
        assert!(!s.should_start_resonation(false));
        s.resonating = true;
        let mut ended = 0;
        for _ in 0..41 {
            if s.step_resonation() {
                ended += 1;
            }
        }
        assert_eq!(ended, 1);
        assert!(!s.resonating);
        assert_eq!(s.resonation_ticks, 40);
        assert!(!s.should_start_resonation(true), "déjà consommée");
    }

    #[test]
    fn pose_attachement_support_et_mises_a_jour() {
        data();
        let mut w = world_with_chunk();
        // Sol : cloche posée sur un bloc de pierre en (2,100,2).
        w.set_block_world(2, 100, 2, BLOCK_STONE);
        w.set_block_world(2, 101, 2, BLOCK_AIR);
        let state = placement_state(&w, (2, 101, 2), Face::Up, 270.0).expect("cloche sol");
        assert_eq!(property(state, "attachment"), Some("floor"));
        assert_eq!(property(state, "facing"), Some("north"));
        assert!(can_survive(&w, state, (2, 101, 2)));
        w.set_state_world(2, 101, 2, state);
        // Plafond : face dessous cliquée, bloc au-dessus.
        w.set_block_world(4, 102, 2, BLOCK_STONE);
        w.set_block_world(4, 101, 2, BLOCK_AIR);
        let ceil = placement_state(&w, (4, 101, 2), Face::Down, 0.0).expect("cloche plafond");
        assert_eq!(property(ceil, "attachment"), Some("ceiling"));
        assert_eq!(property(ceil, "facing"), Some("east"));
        assert!(can_survive(&w, ceil, (4, 101, 2)));
        // Mur simple : mur plein au sud de la cellule (6,101,2), clic face nord.
        w.set_block_world(6, 101, 3, BLOCK_STONE);
        w.set_block_world(6, 101, 2, BLOCK_AIR);
        let wall = placement_state(&w, (6, 101, 2), Face::North, 0.0).expect("cloche murale");
        assert_eq!(property(wall, "attachment"), Some("single_wall"));
        assert_eq!(property(wall, "facing"), Some("south"));
        assert!(can_survive(&w, wall, (6, 101, 2)));
        // Mur double : deux murs au nord et au sud de la cellule.
        w.set_block_world(8, 101, 1, BLOCK_STONE);
        w.set_block_world(8, 101, 3, BLOCK_STONE);
        w.set_block_world(8, 101, 2, BLOCK_AIR);
        let dbl = placement_state(&w, (8, 101, 2), Face::North, 0.0).expect("cloche double mur");
        assert_eq!(property(dbl, "attachment"), Some("double_wall"));
        assert_eq!(property(dbl, "facing"), Some("south"));

        // updateShape (hook de voisinage synchrone) : retrait du support sol
        // → air immédiatement.
        w.set_state_world_no_update(2, 101, 2, bell_state("floor", "north"));
        w.set_state_world_no_update(2, 100, 2, BLOCK_AIR);
        let dirty = neighbor_update(&mut w, (2, 101, 2));
        assert_eq!(dirty.len(), 1);
        assert_eq!(w.get_block_world(2, 101, 2), BLOCK_AIR);

        // Double mur → simple mur quand un côté disparaît, puis air.
        w.set_state_world_no_update(8, 101, 2, bell_state("double_wall", "south"));
        w.set_state_world_no_update(8, 101, 1, BLOCK_AIR);
        neighbor_update(&mut w, (8, 101, 2));
        let updated = w.get_state_world(8, 101, 2);
        assert_eq!(property(updated, "attachment"), Some("single_wall"));
        assert_eq!(property(updated, "facing"), Some("south"));
        w.set_state_world_no_update(8, 101, 3, BLOCK_AIR);
        neighbor_update(&mut w, (8, 101, 2));
        assert_eq!(w.get_block_world(8, 101, 2), BLOCK_AIR);
    }
}
