// input.rs - Gestion des entrées clavier/souris
//
// `input_to_actions` lit les touches liées depuis `crate::data::binds`
// (`KeyMapping` 1.20.1) au lieu de touches en dur : réassigner un bind dans
// l'écran « Key Binds » change donc réellement le jeu (mouvement, attaque,
// utilisation, inventaire, hotbar). Seules restent en dur les touches que
// Vanilla ne lie pas (`KeyboardHandler` : F3 = debug).
use std::collections::HashSet;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::data::binds::{self, BoundKey};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Action {
    #[default]
    None,
    Forward,
    Backward,
    Left,
    Right,
    Jump,
    Sprint,
    Sneak,
    BreakBlock,
    PlaceBlock,
    ToggleDebug,
    /// Ouvrir/fermer l'inventaire (touche E par défaut)
    OpenInventory,
    /// Sélectionner un slot de hotbar direct (touches 1-9 → indices 0-8)
    HotbarSlot(usize),
}

#[derive(Debug, Clone, Default)]
pub struct InputState {
    pub pressed_keys: HashSet<KeyCode>,
    pub pressed_mouse: HashSet<MouseButton>,
    pub mouse_delta: (f64, f64),
    pub mouse_position: (f64, f64),
    pub scroll_delta: f32,
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_key_pressed(&self, key: KeyCode) -> bool {
        self.pressed_keys.contains(&key)
    }

    pub fn is_mouse_pressed(&self, button: MouseButton) -> bool {
        self.pressed_mouse.contains(&button)
    }

    pub fn was_mouse_just_pressed(&self, button: MouseButton, prev: &InputState) -> bool {
        self.pressed_mouse.contains(&button) && !prev.pressed_mouse.contains(&button)
    }

    pub fn was_key_just_pressed(&self, key: KeyCode, prev: &InputState) -> bool {
        self.pressed_keys.contains(&key) && !prev.pressed_keys.contains(&key)
    }

    pub fn consume_mouse_delta(&mut self) -> (f64, f64) {
        let delta = self.mouse_delta;
        self.mouse_delta = (0.0, 0.0);
        delta
    }

    pub fn consume_scroll(&mut self) -> f32 {
        let delta = self.scroll_delta;
        self.scroll_delta = 0.0;
        delta
    }
}

pub fn handle_keyboard_input(state: &mut InputState, key: PhysicalKey, pressed: bool) {
    if let PhysicalKey::Code(key_code) = key {
        if pressed {
            state.pressed_keys.insert(key_code);
        } else {
            state.pressed_keys.remove(&key_code);
        }
    }
}

pub fn handle_mouse_input(state: &mut InputState, button: MouseButton, pressed: bool) {
    if pressed {
        state.pressed_mouse.insert(button);
    } else {
        state.pressed_mouse.remove(&button);
    }
}

pub fn handle_mouse_motion(state: &mut InputState, x: f64, y: f64) {
    state.mouse_delta = (x - state.mouse_position.0, y - state.mouse_position.1);
    state.mouse_position = (x, y);
}

pub fn handle_scroll(state: &mut InputState, delta: f32) {
    state.scroll_delta += delta;
}

/// Touche liée au bind `id` est-elle maintenue ?
pub fn bind_held(id: &str, state: &InputState) -> bool {
    held(id, state)
}

/// Touche liée au bind `id` est-elle maintenue ? (implémentation interne)
fn held(id: &str, state: &InputState) -> bool {
    match binds::bind_index(id).map(binds::bound_key) {
        Some(BoundKey::Keyboard(code)) => {
            binds::winit_key(code).map_or(false, |k| state.is_key_pressed(k))
        }
        Some(BoundKey::Mouse(b)) => {
            binds::mouse_button(b).map_or(false, |m| state.is_mouse_pressed(m))
        }
        _ => false,
    }
}

/// Touche liée au bind `id` vient-elle d'être pressée ? (clavier ou souris)
fn just_pressed(id: &str, state: &InputState, prev: &InputState) -> bool {
    match binds::bind_index(id).map(binds::bound_key) {
        Some(BoundKey::Keyboard(code)) => {
            binds::winit_key(code).map_or(false, |k| state.was_key_just_pressed(k, prev))
        }
        Some(BoundKey::Mouse(b)) => {
            binds::mouse_button(b).map_or(false, |m| state.was_mouse_just_pressed(m, prev))
        }
        _ => false,
    }
}

/// Touches 1-9 de la hotbar (`KeyMapping` `key.hotbar.*`).
const HOTBAR_BINDS: [&str; 9] = [
    "key.hotbar.1",
    "key.hotbar.2",
    "key.hotbar.3",
    "key.hotbar.4",
    "key.hotbar.5",
    "key.hotbar.6",
    "key.hotbar.7",
    "key.hotbar.8",
    "key.hotbar.9",
];

/// Convertit l'état d'entrée en actions de jeu
pub fn input_to_actions(state: &InputState, prev_state: &InputState) -> Vec<Action> {
    let mut actions = Vec::new();

    // Mouvement (touches réassignables, `KeyMapping`)
    if held("key.forward", state) {
        actions.push(Action::Forward);
    }
    if held("key.back", state) {
        actions.push(Action::Backward);
    }
    if held("key.left", state) {
        actions.push(Action::Left);
    }
    if held("key.right", state) {
        actions.push(Action::Right);
    }
    if held("key.jump", state) {
        actions.push(Action::Jump);
    }
    if held("key.sneak", state) {
        actions.push(Action::Sneak);
    }
    if held("key.sprint", state) {
        actions.push(Action::Sprint);
    }

    // Attaque / utilisation (souris gauche/droite par défaut, réassignables)
    if just_pressed("key.attack", state, prev_state) {
        actions.push(Action::BreakBlock);
    }
    if just_pressed("key.use", state, prev_state) {
        actions.push(Action::PlaceBlock);
    }

    // Debug : F3 en dur (Vanilla `KeyboardHandler`, non réassignable).
    if state.was_key_just_pressed(KeyCode::F3, prev_state) {
        actions.push(Action::ToggleDebug);
    }

    // Inventaire (E par défaut, réassignable)
    if just_pressed("key.inventory", state, prev_state) {
        actions.push(Action::OpenInventory);
    }

    // Hotbar 1-9 (just pressed, réassignables)
    for (i, id) in HOTBAR_BINDS.iter().enumerate() {
        if just_pressed(id, state, prev_state) {
            actions.push(Action::HotbarSlot(i));
        }
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::binds;

    fn pressed_key(code: KeyCode) -> InputState {
        let mut s = InputState::new();
        s.pressed_keys.insert(code);
        s
    }

    fn empty() -> InputState {
        InputState::new()
    }

    /// Les binds par défaut produisent les actions historiques.
    #[test]
    fn actions_par_defaut() {
        binds::reset_keys();
        let prev = empty();

        let a = input_to_actions(&pressed_key(KeyCode::KeyW), &prev);
        assert!(a.contains(&Action::Forward));
        let a = input_to_actions(&pressed_key(KeyCode::KeyS), &prev);
        assert!(a.contains(&Action::Backward));
        let a = input_to_actions(&pressed_key(KeyCode::KeyA), &prev);
        assert!(a.contains(&Action::Left));
        let a = input_to_actions(&pressed_key(KeyCode::KeyD), &prev);
        assert!(a.contains(&Action::Right));
        let a = input_to_actions(&pressed_key(KeyCode::Space), &prev);
        assert!(a.contains(&Action::Jump));
        let a = input_to_actions(&pressed_key(KeyCode::ShiftLeft), &prev);
        assert!(a.contains(&Action::Sneak));
        let a = input_to_actions(&pressed_key(KeyCode::ControlLeft), &prev);
        assert!(a.contains(&Action::Sprint));

        // Just-pressed : E (inventaire), 3 (hotbar), F3 (debug).
        let a = input_to_actions(&pressed_key(KeyCode::KeyE), &prev);
        assert!(a.contains(&Action::OpenInventory));
        let a = input_to_actions(&pressed_key(KeyCode::Digit3), &prev);
        assert!(a.contains(&Action::HotbarSlot(2)));
        let a = input_to_actions(&pressed_key(KeyCode::F3), &prev);
        assert!(a.contains(&Action::ToggleDebug));

        // Souris : clic gauche (attaque) / droit (utilisation) just-pressed.
        let mut s = InputState::new();
        s.pressed_mouse.insert(MouseButton::Left);
        let a = input_to_actions(&s, &prev);
        assert!(a.contains(&Action::BreakBlock));
        let mut s = InputState::new();
        s.pressed_mouse.insert(MouseButton::Right);
        let a = input_to_actions(&s, &prev);
        assert!(a.contains(&Action::PlaceBlock));

        // Maintien : pas de nouvelle action « just-pressed ».
        let a = input_to_actions(&pressed_key(KeyCode::KeyE), &pressed_key(KeyCode::KeyE));
        assert!(!a.contains(&Action::OpenInventory));
    }

    /// Un rebind (stocké en mémoire par `data/binds.rs`) change réellement les
    /// actions : W n'avance plus, Z avance, l'attaque passe sur G.
    #[test]
    fn rebind_effectif() {
        binds::reset_keys();
        let prev = empty();
        let fwd = binds::bind_index("key.forward").unwrap();
        let attack = binds::bind_index("key.attack").unwrap();

        binds::set_key(fwd, "KeyZ");
        assert!(!input_to_actions(&pressed_key(KeyCode::KeyW), &prev).contains(&Action::Forward));
        assert!(input_to_actions(&pressed_key(KeyCode::KeyZ), &prev).contains(&Action::Forward));

        binds::set_key(attack, "KeyG");
        let a = input_to_actions(&pressed_key(KeyCode::KeyG), &prev);
        assert!(a.contains(&Action::BreakBlock));
        let mut s = InputState::new();
        s.pressed_mouse.insert(MouseButton::Left);
        assert!(!input_to_actions(&s, &prev).contains(&Action::BreakBlock));

        // Hotbar rebindée (3 → P).
        let h3 = binds::bind_index("key.hotbar.3").unwrap();
        binds::set_key(h3, "KeyP");
        assert!(
            input_to_actions(&pressed_key(KeyCode::KeyP), &prev).contains(&Action::HotbarSlot(2))
        );
        assert!(!input_to_actions(&pressed_key(KeyCode::Digit3), &prev)
            .contains(&Action::HotbarSlot(2)));

        binds::reset_keys();
        assert!(input_to_actions(&pressed_key(KeyCode::KeyW), &prev).contains(&Action::Forward));
    }

    /// Un bind non lié (Échap au rebind) ne produit aucune action.
    #[test]
    fn bind_non_lie() {
        binds::reset_keys();
        let prev = empty();
        let fwd = binds::bind_index("key.forward").unwrap();
        binds::set_key(fwd, "");
        assert!(!input_to_actions(&pressed_key(KeyCode::KeyW), &prev).contains(&Action::Forward));
        binds::reset_keys();
    }
}
