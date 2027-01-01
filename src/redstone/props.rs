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
use std::sync::{LazyLock, OnceLock};

use super::Dir;

/// Accès injectés au registre d'états.
#[derive(Clone, Copy)]
struct StateAccess {
    property: fn(u16, &str) -> Option<&'static str>,
    with_over: fn(u16, &[(&str, &str)]) -> Option<u16>,
    default_state: fn(u16) -> u16,
}

#[cfg(not(test))]
static ACCESS: OnceLock<StateAccess> = OnceLock::new();

#[cfg(test)]
thread_local! {
    static ACCESS: std::cell::Cell<Option<StateAccess>> = const { std::cell::Cell::new(None) };
}

fn access() -> Option<StateAccess> {
    #[cfg(not(test))]
    {
        ACCESS.get().copied()
    }
    #[cfg(test)]
    {
        ACCESS.with(|slot| slot.get())
    }
}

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
    let access = StateAccess {
        property,
        with_over,
        default_state,
    };
    #[cfg(not(test))]
    {
        ACCESS.set(access).is_ok()
    }
    #[cfg(test)]
    {
        ACCESS.with(|slot| {
            slot.set(Some(access));
            true
        })
    }
}

/// Vrai si les accesseurs d'états sont installés.
pub fn available() -> bool {
    access().is_some()
}

/// Valeur textuelle d'une propriété (`None` si l'état n'en a pas).
pub fn prop(state: u16, name: &str) -> Option<&'static str> {
    (access()?.property)(state, name)
}

/// Propriété booléenne (`"true"`/`"false"`).
pub fn prop_bool(state: u16, name: &str) -> Option<bool> {
    match prop(state, name)? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Propriété entière (`power`, `delay`…) : analyse ASCII sans allocation ni
/// `str::parse` générique (les valeurs Prismarine sont des suites de chiffres).
pub fn prop_u8(state: u16, name: &str) -> Option<u8> {
    let text = prop(state, name)?;
    let mut value = 0u32;
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(b - b'0');
        if value > 255 {
            return None;
        }
    }
    Some(value as u8)
}

/// Chaînes statiques `"0"`..`"255"` pour [`with_u8`] : évite une allocation
/// `value.to_string()` à chaque mise à jour de propriété redstone.
static U8_TEXT: LazyLock<[String; 256]> =
    LazyLock::new(|| std::array::from_fn(|i| i.to_string()));

/// Propriété `facing`/`face` textuelle → [`Dir`].
pub fn prop_dir(state: u16, name: &str) -> Option<Dir> {
    Dir::from_name(prop(state, name)?)
}

/// État dérivé : propriétés fusionnées (les autres sont conservées).
pub fn with_props(state: u16, props: &[(&str, &str)]) -> Option<u16> {
    (access()?.with_over)(state, props)
}

/// État dérivé avec une propriété booléenne surchargée.
pub fn with_bool(state: u16, name: &str, value: bool) -> Option<u16> {
    with_props(state, &[(name, if value { "true" } else { "false" })])
}

/// État dérivé avec une propriété entière surchargée (sans allocation :
/// table statique des représentations décimales).
pub fn with_u8(state: u16, name: &str, value: u8) -> Option<u16> {
    with_props(state, &[(name, U8_TEXT[value as usize].as_str())])
}

/// État dérivé avec une propriété textuelle surchargée.
pub fn with_str(state: u16, name: &str, value: &str) -> Option<u16> {
    with_props(state, &[(name, value)])
}

/// État par défaut d'un bloc (`0` = air dans les données Prismarine).
pub fn default_state(block: u16) -> u16 {
    match access() {
        Some(access) => (access.default_state)(block),
        None => block,
    }
}
