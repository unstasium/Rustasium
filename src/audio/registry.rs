// audio/registry.rs — Registre des sons (`assets/minecraft/sounds.json`).
//
// Le moteur audio expose historiquement des [`super::SoundEvent`] fermés. La
// commande `/playsound` accepte, comme Vanilla, un identifiant de ressource
// arbitraire : ce module charge la table `sounds.json` réelle (1 471 entrées
// dans le corpus 1.20.1) et résout un nom en variantes de fichiers `.ogg`, avec
// les `volume` / `pitch` / `weight` de chaque entrée.
//
// Les entrées `"type": "event"` (par exemple `entity.parrot.imitate.creeper`)
// sont **résolues récursivement** vers l'événement cible en composant volume et
// pitch, comme `SoundEngine` côté client. Les cycles éventuels sont coupés.
//
// Aucune erreur n'est fatale : fichier absent ou JSON invalide → registre vide
// (l'API reste utilisable, `/playsound` est simplement silencieux).
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

/// Chemin du `sounds.json` extrait du JAR Vanilla (relatif à la racine).
pub const SOUNDS_JSON_PATH: &str = "./assets/minecraft/sounds.json";

/// Une variante de fichier sonore d'une entrée `sounds.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundEntry {
    /// Chemin relatif sous `assets/minecraft/sounds/`, sans extension.
    pub name: String,
    /// Volume de l'entrée (`sounds.json` `volume`, défaut 1).
    pub volume: f32,
    /// Pitch de l'entrée (`sounds.json` `pitch`, défaut 1).
    pub pitch: f32,
    /// Poids de tirage (`sounds.json` `weight`, défaut 1).
    pub weight: u32,
    /// Distance d'atténuation (`sounds.json` `attenuation_distance`, défaut 16).
    pub attenuation_distance: f32,
}

struct SoundRegistry {
    /// Noms d'événements triés (`entity.player.levelup`, …).
    names: Vec<String>,
    /// Nom → variantes résolues.
    entries: BTreeMap<String, Vec<SoundEntry>>,
}

static REGISTRY: OnceLock<SoundRegistry> = OnceLock::new();

fn registry() -> &'static SoundRegistry {
    REGISTRY.get_or_init(load)
}

/// Noms d'événements du registre, triés (suggestions `/playsound`).
pub fn sound_names() -> &'static [String] {
    &registry().names
}

/// Variantes d'un événement (`minecraft:` optionnel). Vide si inconnu.
pub fn sound_entries(name: &str) -> &'static [SoundEntry] {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    registry()
        .entries
        .get(name)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Vrai si l'événement existe dans `sounds.json`.
pub fn sound_exists(name: &str) -> bool {
    !sound_entries(name).is_empty()
}

/// Une entrée brute, avant résolution des `type: "event"`.
struct RawSound {
    name: String,
    volume: f32,
    pitch: f32,
    weight: u32,
    attenuation_distance: f32,
    is_event: bool,
}

fn load() -> SoundRegistry {
    let Ok(text) = std::fs::read_to_string(Path::new(SOUNDS_JSON_PATH)) else {
        return SoundRegistry {
            names: Vec::new(),
            entries: BTreeMap::new(),
        };
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return SoundRegistry {
            names: Vec::new(),
            entries: BTreeMap::new(),
        };
    };
    let Some(object) = value.as_object() else {
        return SoundRegistry {
            names: Vec::new(),
            entries: BTreeMap::new(),
        };
    };

    let mut raw: BTreeMap<String, Vec<RawSound>> = BTreeMap::new();
    for (key, event) in object {
        let Some(list) = event.get("sounds").and_then(|v| v.as_array()) else {
            continue;
        };
        let mut sounds = Vec::new();
        for item in list {
            if let Some(name) = item.as_str() {
                sounds.push(RawSound {
                    name: name.to_string(),
                    volume: 1.0,
                    pitch: 1.0,
                    weight: 1,
                    attenuation_distance: 16.0,
                    is_event: false,
                });
                continue;
            }
            let Some(name) = item.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            sounds.push(RawSound {
                name: name.to_string(),
                volume: item
                    .get("volume")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32,
                pitch: item.get("pitch").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                weight: item
                    .get("weight")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1)
                    .max(1) as u32,
                attenuation_distance: item
                    .get("attenuation_distance")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(16.0) as f32,
                is_event: item.get("type").and_then(|t| t.as_str()) == Some("event"),
            });
        }
        if !sounds.is_empty() {
            raw.insert(key.clone(), sounds);
        }
    }

    let mut entries = BTreeMap::new();
    for name in raw.keys() {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        resolve(
            name,
            1.0,
            1.0,
            16.0,
            &raw,
            &mut visited,
            0,
            &mut out,
        );
        if !out.is_empty() {
            entries.insert(name.clone(), out);
        }
    }

    SoundRegistry {
        names: entries.keys().cloned().collect(),
        entries,
    }
}

/// Résout `name` en fichiers réels, en appliquant les multiplicateurs de volume
/// et de pitch des entrées `type: "event"` traversées.
fn resolve(
    name: &str,
    volume: f32,
    pitch: f32,
    attenuation_distance: f32,
    raw: &BTreeMap<String, Vec<RawSound>>,
    visited: &mut HashSet<String>,
    depth: usize,
    out: &mut Vec<SoundEntry>,
) {
    if depth > 8 || !visited.insert(name.to_string()) {
        return;
    }
    if let Some(sounds) = raw.get(name) {
        for sound in sounds {
            let v = volume * sound.volume;
            let p = pitch * sound.pitch;
            let a = attenuation_distance.min(sound.attenuation_distance);
            if sound.is_event {
                resolve(&sound.name, v, p, a, raw, visited, depth + 1, out);
            } else {
                out.push(SoundEntry {
                    name: sound.name.clone(),
                    volume: v,
                    pitch: p,
                    weight: sound.weight,
                    attenuation_distance: a,
                });
            }
        }
    }
    visited.remove(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registre_reel_charge() {
        // Le corpus `assets/` est présent à la racine du crate (tests).
        let names = sound_names();
        assert!(names.len() > 100, "sounds.json non chargé : {}", names.len());
        assert!(names.iter().any(|n| n == "entity.player.levelup"));
        let entries = sound_entries("minecraft:entity.player.levelup");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "random/levelup");
        assert_eq!(entries[0].volume, 1.0);
    }

    #[test]
    fn evenement_imbrique_resolu() {
        let entries = sound_entries("entity.parrot.imitate.creeper");
        assert!(!entries.is_empty(), "événement `type: event` non résolu");
        assert!(entries.iter().any(|e| e.name == "random/fuse"));
        assert!(entries[0].volume < 1.0, "volume de l'entrée perdu");
        assert!(entries[0].pitch > 1.0, "pitch de l'entrée perdu");
    }

    /// `attenuation_distance` des entrées `sounds.json` (16 par défaut).
    #[test]
    fn attenuation_distance_lue() {
        let portal = sound_entries("block.portal.ambient");
        assert_eq!(portal.len(), 1);
        assert_eq!(portal[0].attenuation_distance, 10.0);
        let drip = sound_entries("block.beehive.drip");
        assert!(drip.iter().all(|e| e.attenuation_distance == 8.0));
        // Entrées sans champ : 16 (défaut `SoundEventRegistrationSerializer`).
        let click = sound_entries("ui.button.click");
        assert_eq!(click[0].attenuation_distance, 16.0);
    }

    #[test]
    fn inconnu_vide() {
        assert!(sound_entries("does.not.exist").is_empty());
        assert!(!sound_exists("does.not.exist"));
    }
}
