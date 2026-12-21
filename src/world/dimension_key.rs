//! Clés de dimension **internées** (identifiant `u16`).
//!
//! Le moteur garde `Dimension` comme **profil de génération/rendu** (Overworld,
//! Nether, End) ; une dimension Java custom n'a pas de profil de génération.
//! `DimensionKey` est l'identité stable d'une dimension de registre
//! (`namespace:path`), y compris les trois clés Vanilla. Les trois builtins
//! occupent toujours les indices `0..2`, ce qui rend les tests et les caches
//! déterministes.
//!
//! L'interner est process-global et n'oublie jamais une clé : les `&'static str`
//! renvoyés par [`DimensionKey::as_str`] restent valides pendant toute la durée
//! du processus.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, OnceLock};

use crate::world::gen::dimension::Dimension;

/// Clé de dimension internée (`u16`).
///
/// Les builtins [`DimensionKey::OVERWORLD`], [`DimensionKey::NETHER`] et
/// [`DimensionKey::END`] valent respectivement `0`, `1` et `2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DimensionKey(u16);

impl DimensionKey {
    pub const OVERWORLD: Self = Self(0);
    pub const NETHER: Self = Self(1);
    pub const END: Self = Self(2);

    /// Clé builtin correspondant à un profil de dimension moteur.
    pub fn from_builtin(dimension: Dimension) -> Self {
        match dimension {
            Dimension::Overworld => Self::OVERWORLD,
            Dimension::Nether => Self::NETHER,
            Dimension::End => Self::END,
        }
    }

    /// Profil de génération/rendu, uniquement pour les trois builtins.
    pub fn builtin_dim(self) -> Option<Dimension> {
        match self.0 {
            0 => Some(Dimension::Overworld),
            1 => Some(Dimension::Nether),
            2 => Some(Dimension::End),
            _ => None,
        }
    }

    /// Vrai pour les trois dimensions Vanilla.
    pub fn builtin(self) -> bool {
        self.0 < 3
    }

    /// Index d'internement (stable pour le processus, builtins `0..2`).
    pub fn as_u16(self) -> u16 {
        self.0
    }

    /// Reconstruit une clé depuis son index d'internement.
    ///
    /// `None` si l'index n'a jamais été distribué (entrée corrompue).
    pub fn from_u16(index: u16) -> Option<Self> {
        let interner = interner().lock().ok()?;
        (usize::from(index) < interner.strings.len()).then_some(Self(index))
    }

    /// Internée une clé de registre (`namespace:path`).
    ///
    /// Les trois clés Vanilla renvoient leurs constantes. Une clé custom doit
    /// être une resource location sûre : namespace non vide, composants de
    /// chemin non vides, sans `.`/`..`, sans antislash, NUL, `:` supplémentaire
    /// ni chemin absolu. `None` sinon.
    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "minecraft:overworld" => return Some(Self::OVERWORLD),
            "minecraft:the_nether" => return Some(Self::NETHER),
            "minecraft:the_end" => return Some(Self::END),
            _ => {}
        }
        if !valid_custom_key(key) {
            return None;
        }
        let mut interner = interner().lock().ok()?;
        if let Some(&index) = interner.map.get(key) {
            return Some(Self(index));
        }
        // Les clés sont peu nombreuses (quelques dimensions par monde) : la
        // fuite volontaire est bornée et garantit les `&'static str`.
        let leaked: &'static str = Box::leak(key.to_string().into_boxed_str());
        let index = u16::try_from(interner.strings.len()).ok()?;
        interner.strings.push(leaked);
        interner.map.insert(leaked, index);
        Some(Self(index))
    }

    /// Chaîne de registre (`minecraft:overworld`, `namespace:path`).
    pub fn as_str(self) -> &'static str {
        interner()
            .lock()
            .ok()
            .and_then(|interner| interner.strings.get(usize::from(self.0)).copied())
            .unwrap_or("minecraft:overworld")
    }
}

impl Default for DimensionKey {
    fn default() -> Self {
        Self::OVERWORLD
    }
}

impl fmt::Display for DimensionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<Dimension> for DimensionKey {
    fn from(dimension: Dimension) -> Self {
        Self::from_builtin(dimension)
    }
}

struct Interner {
    strings: Vec<&'static str>,
    map: HashMap<&'static str, u16>,
}

fn interner() -> &'static Mutex<Interner> {
    static INTERNER: OnceLock<Mutex<Interner>> = OnceLock::new();
    INTERNER.get_or_init(|| {
        let mut interner = Interner {
            strings: Vec::with_capacity(8),
            map: HashMap::with_capacity(8),
        };
        for (index, key) in [
            "minecraft:overworld",
            "minecraft:the_nether",
            "minecraft:the_end",
        ]
        .into_iter()
        .enumerate()
        {
            interner.strings.push(key);
            interner.map.insert(key, index as u16);
        }
        Mutex::new(interner)
    })
}

/// Valide une clé custom `namespace:path...` (identique aux chemins Anvil de
/// `world::java`).
fn valid_custom_key(key: &str) -> bool {
    if key.contains('\\') || key.contains('\0') {
        return false;
    }
    let Some((namespace, path)) = key.split_once(':') else {
        return false;
    };
    if path.contains(':') || !valid_namespace(namespace) {
        return false;
    }
    path.split('/').all(valid_component)
}

fn valid_namespace(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace != "."
        && namespace != ".."
        && namespace
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn valid_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains('\\')
        && !part.contains('/')
        && !part.contains(':')
        && !part.contains('\0')
        && !std::path::Path::new(part).is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_have_fixed_indices() {
        assert_eq!(DimensionKey::OVERWORLD.as_u16(), 0);
        assert_eq!(DimensionKey::NETHER.as_u16(), 1);
        assert_eq!(DimensionKey::END.as_u16(), 2);
        assert_eq!(DimensionKey::OVERWORLD.as_str(), "minecraft:overworld");
        assert_eq!(DimensionKey::NETHER.as_str(), "minecraft:the_nether");
        assert_eq!(DimensionKey::END.as_str(), "minecraft:the_end");
        assert!(DimensionKey::OVERWORLD.builtin());
        assert_eq!(DimensionKey::NETHER.builtin_dim(), Some(Dimension::Nether));
        assert_eq!(
            DimensionKey::from_builtin(Dimension::End),
            DimensionKey::END
        );
        assert_eq!(
            DimensionKey::parse("minecraft:the_nether"),
            Some(DimensionKey::NETHER)
        );
    }

    #[test]
    fn custom_keys_are_interned_stably() {
        let a = DimensionKey::parse("test_pack:custom/deep").expect("clé custom");
        let b = DimensionKey::parse("test_pack:custom/deep").expect("même clé");
        assert_eq!(a, b);
        assert_eq!(a.as_str(), "test_pack:custom/deep");
        assert!(!a.builtin());
        assert_eq!(a.builtin_dim(), None);
        assert_eq!(DimensionKey::from_u16(a.as_u16()), Some(a));
        assert_eq!(DimensionKey::from_u16(u16::MAX), None);
    }

    #[test]
    fn unsafe_keys_are_rejected() {
        for key in [
            "",
            "minecraft",
            ":overworld",
            "minecraft:",
            "minecraft:/abs",
            "minecraft:a/",
            "minecraft:a//b",
            "minecraft:.",
            "minecraft:..",
            "minecraft:a/./b",
            "minecraft:a/../b",
            "minecraft:a/../../b",
            "minecraft:../b",
            "../evil",
            "minecraft:a\\b",
            "minecraft\\a",
            "minecraft:a:b",
            "minecraft:a\0b",
        ] {
            assert_eq!(DimensionKey::parse(key), None, "clé {key:?}");
        }
        assert!(DimensionKey::parse("my_pack:dim_1").is_some());
        assert!(DimensionKey::parse("minecraft:a/b/c").is_some());
    }
}
