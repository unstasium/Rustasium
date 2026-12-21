// redstone/props.rs - Lecture/écriture des propriétés d'états de blocs.
//
// Le module est **pur** : il ne connaît pas le registre d'états du moteur.
// L'appelant injecte trois fonctions (cf. `install_state_accessors`) :
//   - `property(état, nom)`      → valeur textuelle (`"15"`, `"true"`, `"east"`…) ;
//   - `with_over(état, props)`   → état dérivé, propriétés fusionnées ;
//   - `default_state(bloc)`      → état par défaut d'un bloc (pour créer une
//     tête de piston, de l'air…).
//
// Sans injection, toutes les lectures renvoient `None` et les écritures
// échouent : le module devient inerte (cf. `ready()` dans `mod.rs`).
use std::sync::OnceLock;

use super::Dir;

/// Accès injectés au registre d'états.
#[derive(Clone, Copy)]
struct StateAccess {
    property: fn(u16, &str) -> Option<&'static str>,
    with_over: fn(u16, &[(&str, &str)]) -> Option<u16>,
    default_state: fn(u16) -> u16,
}

static ACCESS: OnceLock<StateAccess> = OnceLock::new();

/// Installe les accesseurs d'états (idempotent : seul le premier appel gagne).
///
/// Câblage moteur attendu :
/// ```ignore
/// redstone::install_state_accessors(
///     crate::world::block::property,
///     crate::world::block::state_with_over,
///     crate::world::block::default_state,
/// );
/// ```
pub fn install_state_accessors(
    property: fn(u16, &str) -> Option<&'static str>,
    with_over: fn(u16, &[(&str, &str)]) -> Option<u16>,
    default_state: fn(u16) -> u16,
) -> bool {
    ACCESS
        .set(StateAccess {
            property,
            with_over,
            default_state,
        })
        .is_ok()
}

/// Vrai si les accesseurs d'états sont installés.
pub fn available() -> bool {
    ACCESS.get().is_some()
}

/// Valeur textuelle d'une propriété (`None` si l'état n'en a pas).
pub fn prop(state: u16, name: &str) -> Option<&'static str> {
    (ACCESS.get()?.property)(state, name)
}

/// Propriété booléenne (`"true"`/`"false"`).
pub fn prop_bool(state: u16, name: &str) -> Option<bool> {
    match prop(state, name)? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Propriété entière (`power`, `delay`…).
pub fn prop_u8(state: u16, name: &str) -> Option<u8> {
    prop(state, name)?.parse::<u8>().ok()
}

/// Propriété `facing`/`face` textuelle → [`Dir`].
pub fn prop_dir(state: u16, name: &str) -> Option<Dir> {
    Dir::from_name(prop(state, name)?)
}

/// État dérivé : propriétés fusionnées (les autres sont conservées).
pub fn with_props(state: u16, props: &[(&str, &str)]) -> Option<u16> {
    (ACCESS.get()?.with_over)(state, props)
}

/// État dérivé avec une propriété booléenne surchargée.
pub fn with_bool(state: u16, name: &str, value: bool) -> Option<u16> {
    with_props(state, &[(name, if value { "true" } else { "false" })])
}

/// État dérivé avec une propriété entière surchargée.
pub fn with_u8(state: u16, name: &str, value: u8) -> Option<u16> {
    let text = value.to_string();
    with_props(state, &[(name, text.as_str())])
}

/// État dérivé avec une propriété textuelle surchargée.
pub fn with_str(state: u16, name: &str, value: &str) -> Option<u16> {
    with_props(state, &[(name, value)])
}

/// État par défaut d'un bloc (`0` = air dans les données Prismarine).
pub fn default_state(block: u16) -> u16 {
    match ACCESS.get() {
        Some(access) => (access.default_state)(block),
        None => block,
    }
}
