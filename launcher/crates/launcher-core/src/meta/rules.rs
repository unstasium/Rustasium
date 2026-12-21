//! Évaluation des règles `rules` du format Mojang.
//!
//! Sémantique officielle (identique au launcher Mojang) :
//! * **aucune règle** ⇒ autorisé (c'est le « défaut = allow ») ;
//! * des règles existent ⇒ refusé par défaut ; chaque règle qui correspond
//!   remplace le verdict par son action ; la **dernière règle correspondante
//!   gagne**.
//!
//! Ce second point est indispensable : `--demo` n'est autorisé que si la
//! fonctionnalité `is_demo_user` est active, et une bibliothèque réservée à
//! macOS ne doit pas être installée sous Linux.

use std::collections::HashMap;

use regex::Regex;

use super::{Rule, RuleAction};

/// Environnement système courant, normalisé au vocabulaire Mojang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsEnv {
    /// Nom : `linux`, `windows` ou `osx`.
    pub name: String,
    /// Architecture : `x86`, `x86_64` ou `arm64`.
    pub arch: String,
    /// Version du système (kernel), si connue. Utilisée par les regex `os.version`.
    pub version: Option<String>,
}

impl Default for OsEnv {
    fn default() -> Self {
        Self::current()
    }
}

impl OsEnv {
    /// Détecte l'environnement courant.
    pub fn current() -> Self {
        Self {
            name: os_name().to_string(),
            arch: os_arch().to_string(),
            version: os_version(),
        }
    }

    /// Construit un environnement explicite (tests).
    pub fn new(name: &str, arch: &str, version: Option<&str>) -> Self {
        Self {
            name: name.to_string(),
            arch: arch.to_string(),
            version: version.map(str::to_string),
        }
    }
}

/// Nom d'OS au format Mojang à partir de `std::env::consts::OS`.
pub fn os_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "osx",
        other => other,
    }
}

/// Architecture au format Mojang à partir de `std::env::consts::ARCH`.
pub fn os_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "arm" => "arm32",
        other => other,
    }
}

/// Version du système, sans dépendance externe : lecture de
/// `/proc/sys/kernel/osrelease` sous Linux, `None` ailleurs.
fn os_version() -> Option<String> {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    }
}

/// Ensemble des fonctionnalités actives au moment du lancement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Features {
    /// Mode démo (toujours faux pour nous).
    pub is_demo_user: bool,
    /// Résolution personnalisée demandée par l'instance.
    pub has_custom_resolution: bool,
    /// Support des « quick plays » (faux en P0).
    pub has_quick_plays_support: bool,
    /// Fonctionnalités additionnelles (ex. `is_quick_play_singleplayer`).
    pub extra: HashMap<String, bool>,
}

impl Features {
    /// Vue `HashMap` consommable par [`rules_allow`].
    pub fn to_map(&self) -> HashMap<String, bool> {
        let mut map = self.extra.clone();
        map.insert("is_demo_user".into(), self.is_demo_user);
        map.insert("has_custom_resolution".into(), self.has_custom_resolution);
        map.insert(
            "has_quick_plays_support".into(),
            self.has_quick_plays_support,
        );
        map
    }
}

/// Évalue une liste de règles.
///
/// * `rules == None` ou liste vide ⇒ autorisé (« défaut = allow ») ;
/// * sinon, refusé par défaut ; une règle dont toutes les conditions présentes
///   correspondent prend effet ; la dernière règle correspondante fixe le verdict.
pub fn rules_allow(rules: Option<&[Rule]>, env: &OsEnv, features: &HashMap<String, bool>) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }
    let mut allow = false;
    for rule in rules {
        if rule_matches(rule, env, features) {
            allow = rule.action == RuleAction::Allow;
        }
    }
    allow
}

/// `true` si une règle correspond à l'environnement donné.
fn rule_matches(rule: &Rule, env: &OsEnv, features: &HashMap<String, bool>) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if name != &env.name {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            if arch != &env.arch {
                return false;
            }
        }
        if let Some(pattern) = &os.version {
            // Sans version système connue, la condition ne peut pas correspondre.
            let Some(version) = &env.version else {
                return false;
            };
            match Regex::new(pattern) {
                Ok(re) => {
                    if !re.is_match(version) {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    }
    if let Some(features_rule) = &rule.features {
        for (key, expected) in features_rule {
            if features.get(key).copied().unwrap_or(false) != *expected {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::Rule;

    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn defaut_allow_sans_regles_mais_refus_si_aucune_regle_ne_matche() {
        let env = OsEnv::new("linux", "x86_64", None);
        let f = HashMap::new();
        // Pas de règles ⇒ autorisé.
        assert!(rules_allow(None, &env, &f));
        assert!(rules_allow(Some(&[]), &env, &f));
        // Des règles existent mais aucune ne correspond ⇒ refusé.
        let r = rules(r#"[{"action":"allow","os":{"name":"osx"}}]"#);
        assert!(!rules_allow(Some(&r), &env, &f));
        // Règle inconditionnelle ⇒ autorisé.
        let r = rules(r#"[{"action":"allow"}]"#);
        assert!(rules_allow(Some(&r), &env, &f));
    }

    #[test]
    fn allow_os_puis_disallow_version() {
        let r = rules(
            r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx","version":"^10\\.5\\.\\d$"}}]"#,
        );
        let f = HashMap::new();
        // Linux : allow.
        assert!(rules_allow(
            Some(&r),
            &OsEnv::new("linux", "x86_64", None),
            &f
        ));
        // macOS 10.5.8 : disallow.
        assert!(!rules_allow(
            Some(&r),
            &OsEnv::new("osx", "x86_64", Some("10.5.8")),
            &f
        ));
        // macOS 11 : allow (la regex ne matche pas).
        assert!(rules_allow(
            Some(&r),
            &OsEnv::new("osx", "x86_64", Some("11.6.0")),
            &f
        ));
        // macOS sans version connue : la condition ne matche pas ⇒ allow.
        assert!(rules_allow(
            Some(&r),
            &OsEnv::new("osx", "x86_64", None),
            &f
        ));
    }

    #[test]
    fn rules_features() {
        let r = rules(r#"[{"action":"allow","features":{"is_demo_user":true}}]"#);
        let mut f = HashMap::new();
        assert!(!rules_allow(Some(&r), &OsEnv::default(), &f));
        f.insert("is_demo_user".into(), true);
        assert!(rules_allow(Some(&r), &OsEnv::default(), &f));
    }

    #[test]
    fn features_to_map_complet() {
        let f = Features::default();
        let m = f.to_map();
        assert_eq!(m.get("is_demo_user"), Some(&false));
        assert_eq!(m.get("has_custom_resolution"), Some(&false));
        assert_eq!(m.get("has_quick_plays_support"), Some(&false));
    }
}
