//! Statistiques et advancements Java 1.20.1 (M2).
//!
//! Lecture seule de :
//! - `stats/<uuid>.json` (racine `{"stats": {...}, "DataVersion": 3465}`) ;
//! - `advancements/<uuid>.json` (id → `{criteria, done}`).
//!
//! Le format JSON est volontairement tolérant : les catégories inconnues de
//! `stats` sont **conservées** (`JavaStats::other`) pour ne pas les perdre lors
//! d'une réécriture, et toute entrée d'advancement qui n'est pas un objet
//! (par exemple `DataVersion`) est sautée. Un JSON invalide ne panique jamais :
//! [`parse_stats`] renvoie `None` et [`parse_advancements`] un vecteur vide.
//!
//! Sélection du fichier : les `.json` sont triés pour un « premier » stable.
//! Si un UUID est fourni (`[i32; 4]`, ordre NBT `UUID`), on cherche un fichier
//! dont le nom correspond à l'UUID Java formaté
//! (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, chaque `i32` en hexadécimal
//! complément à deux sur 8 chiffres), avec ou sans tirets, ou contenant les
//! quatre segments hexadécimaux ; sans correspondance, aucun fichier n'est lu
//! (jamais les stats d'un autre joueur). Sans UUID, le premier `.json` est
//! utilisé.
//!
//! Écriture ([`write_stats`], [`write_advancements`]) : si un UUID est fourni,
//! le fichier existant de **ce** joueur est réutilisé (même nom exact), sinon
//! un `stats/<uuid-canonique>.json` est créé — on n'écrase jamais le fichier
//! d'un autre joueur. Sans UUID, l'écriture n'est autorisée que s'il existe
//! exactement un `.json`. Les écritures sont atomiques (temporaire + `rename`)
//! et conservent `DataVersion` 3465.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Version de données Vanilla 1.20.1, réécrite telle quelle dans les fichiers.
const DATA_VERSION: i64 = 3465;

/// Statistiques d'un joueur Java, par catégorie Vanilla.
///
/// Les catégories connues sont exposées par champ ; les catégories inconnues
/// (datapacks/mods) sont conservées dans [`JavaStats::other`] et réécrites
/// telles quelles, sans perte. Les clés d'objets sont les identifiants complets
/// (`minecraft:jump`, `minecraft:obsidian`, …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JavaStats {
    pub custom: BTreeMap<String, i64>,
    pub used: BTreeMap<String, i64>,
    pub mined: BTreeMap<String, i64>,
    pub crafted: BTreeMap<String, i64>,
    pub broken: BTreeMap<String, i64>,
    pub picked_up: BTreeMap<String, i64>,
    pub dropped: BTreeMap<String, i64>,
    pub killed: BTreeMap<String, i64>,
    pub killed_by: BTreeMap<String, i64>,
    /// Catégories inconnues (datapacks/mods) : conservées telles quelles pour
    /// ne pas les perdre lors d'une réécriture du fichier.
    pub other: BTreeMap<String, BTreeMap<String, i64>>,
}

/// Un advancement (ou une recette débloquée) tel que stocké par Java.
#[derive(Clone, Debug, PartialEq)]
pub struct JavaAdvancement {
    pub id: String,
    pub done: bool,
    /// Critère → date ISO telle qu'écrite par le jeu
    /// (`"2026-10-20 19:13:54 +0200"`).
    pub criteria: BTreeMap<String, String>,
}

// ─────────────────────────────────────────────────────────────── stats JSON

fn collect_i64(object: &Value, out: &mut BTreeMap<String, i64>) {
    let Some(object) = object.as_object() else {
        return;
    };
    for (key, value) in object {
        if let Some(n) = value.as_i64() {
            out.insert(key.clone(), n);
        } else if let Some(n) = value.as_u64() {
            // `as_i64` échoue au-delà de `i64::MAX` : on sature plutôt que de
            // perdre la statistique.
            out.insert(key.clone(), i64::try_from(n).unwrap_or(i64::MAX));
        } else if let Some(n) = value.as_f64() {
            // Tolérance : certaines stats peuvent être sérialisées en flottant.
            out.insert(key.clone(), n as i64);
        }
    }
}

/// Parse le contenu de `stats/<uuid>.json`.
///
/// Renvoie `None` si le texte n'est pas un objet JSON ou si la clé `stats`
/// n'est pas un objet. Un objet `stats` vide donne `Some(JavaStats::default())`.
pub fn parse_stats(text: &str) -> Option<JavaStats> {
    let root: Value = serde_json::from_str(text).ok()?;
    let stats = root.get("stats")?.as_object()?;

    let mut out = JavaStats::default();
    for (category, value) in stats {
        let target = match category.as_str() {
            "minecraft:custom" => &mut out.custom,
            "minecraft:used" => &mut out.used,
            "minecraft:mined" => &mut out.mined,
            "minecraft:crafted" => &mut out.crafted,
            "minecraft:broken" => &mut out.broken,
            "minecraft:picked_up" => &mut out.picked_up,
            "minecraft:dropped" => &mut out.dropped,
            "minecraft:killed" => &mut out.killed,
            "minecraft:killed_by" => &mut out.killed_by,
            other => {
                // Catégorie non Vanilla : la conserver au lieu de la perdre à
                // la prochaine écriture.
                let mut values = BTreeMap::new();
                collect_i64(value, &mut values);
                out.other.insert(other.to_string(), values);
                continue;
            }
        };
        collect_i64(value, target);
    }
    Some(out)
}

// ────────────────────────────────────────────────────────── advancements JSON

/// Parse le contenu de `advancements/<uuid>.json`.
///
/// Les entrées non-objet (`DataVersion`) sont ignorées. Résultat trié par id
/// pour rester déterministe quel que soit l'ordre du fichier.
pub fn parse_advancements(text: &str) -> Vec<JavaAdvancement> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(entries) = root.as_object() else {
        return Vec::new();
    };

    let mut out: Vec<JavaAdvancement> = entries
        .iter()
        .filter_map(|(id, value)| {
            let entry = value.as_object()?;
            let done = entry.get("done").and_then(Value::as_bool).unwrap_or(false);
            let mut criteria = BTreeMap::new();
            if let Some(object) = entry.get("criteria").and_then(Value::as_object) {
                for (criterion, date) in object {
                    if let Some(date) = date.as_str() {
                        criteria.insert(criterion.clone(), date.to_string());
                    }
                }
            }
            Some(JavaAdvancement {
                id: id.clone(),
                done,
                criteria,
            })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

// ─────────────────────────────────────────────────────── sélection fichier

/// UUID Java « formaté » depuis les quatre `i32` NBT (complément à deux).
///
/// La disposition Java est `8-4-4-4-12` : le premier `i32` donne les 8 premiers
/// chiffres, le deuxième est coupé en deux groupes de 4, le troisième aussi, et
/// le dernier fournit les 12 derniers chiffres.
pub fn java_uuid_string(uuid: [i32; 4]) -> String {
    let [a, b, c, d] = uuid.map(|v| v as u32);
    format!(
        "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}",
        b >> 16,
        b & 0xffff,
        c >> 16,
        c & 0xffff,
    )
}

/// Vrai si le nom de fichier (sans extension) désigne cet UUID.
fn filename_matches_uuid(stem: &str, uuid: [i32; 4]) -> bool {
    let stem = stem.to_ascii_lowercase();
    let formatted = java_uuid_string(uuid);
    let compact = formatted.replace('-', "");
    if stem.contains(&formatted) || stem.contains(&compact) {
        return true;
    }
    // Tolérance : nom préfixé/suffixé qui contient les quatre `i32` en hexa
    // complément à deux sur 8 chiffres.
    let segments: Vec<String> = uuid.iter().map(|v| format!("{:08x}", *v as u32)).collect();
    segments.iter().all(|segment| stem.contains(segment))
}

/// Liste triée des `*.json` d'un sous-dossier (`stats`/`advancements`).
fn json_files(world_dir: &Path, subdir: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(world_dir.join(subdir)) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    // `read_dir` n'a pas d'ordre garanti : on trie pour un « premier » stable.
    paths.sort();
    paths
}

/// Choisit `stats/<uuid>.json` (ou `advancements/<uuid>.json`).
fn select_json(world_dir: &Path, subdir: &str, uuid: Option<[i32; 4]>) -> Option<PathBuf> {
    let paths = json_files(world_dir, subdir);
    if let Some(wanted) = uuid {
        // UUID demandé : ne jamais lire le fichier d'un autre joueur si aucun
        // nom ne correspond.
        return paths.into_iter().find(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| filename_matches_uuid(stem, wanted))
        });
    }
    paths.into_iter().next()
}

/// Choisit la destination d'écriture, sans jamais viser le fichier d'un autre
/// joueur.
///
/// - UUID fourni : fichier existant dont le nom correspond (canonique ou sans
///   tirets), sinon `subdir/<uuid-canonique>.json` ;
/// - UUID absent : unique `.json` du dossier ; erreur s'il n'y en a aucun ou
///   plusieurs (impossible de savoir à qui écrire).
fn target_json(world_dir: &Path, subdir: &str, uuid: Option<[i32; 4]>) -> Result<PathBuf, String> {
    let dir = world_dir.join(subdir);
    let paths = json_files(world_dir, subdir);
    match uuid {
        Some(wanted) => {
            if let Some(path) = paths.iter().find(|path| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| filename_matches_uuid(stem, wanted))
            }) {
                return Ok(path.clone());
            }
            Ok(dir.join(format!("{}.json", java_uuid_string(wanted))))
        }
        None => match paths.as_slice() {
            [only] => Ok(only.clone()),
            [] => Err(format!(
                "aucun fichier .json dans {} : impossible de choisir un joueur",
                dir.display()
            )),
            _ => Err(format!(
                "plusieurs fichiers .json dans {} : UUID requis pour choisir le joueur",
                dir.display()
            )),
        },
    }
}

/// Écrit un fichier de façon **atomique** : contenu dans `*.json.tmp` puis
/// `rename` par-dessus la destination. Une erreur d'écriture laisse donc le
/// fichier d'origine intact.
fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("création de {} impossible : {e}", parent.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, content)
        .map_err(|e| format!("écriture de {} impossible : {e}", tmp.display()))?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            // Windows refuse d'écraser une destination existante.
            if cfg!(windows) && path.exists() {
                let _ = std::fs::remove_file(path);
                if std::fs::rename(&tmp, path).is_ok() {
                    return Ok(());
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Err(format!(
                "renommage vers {} impossible : {e}",
                path.display()
            ))
        }
    }
}

fn numbers_value(numbers: &BTreeMap<String, i64>) -> Value {
    let mut object = Map::new();
    for (key, value) in numbers {
        object.insert(key.clone(), Value::from(*value));
    }
    Value::Object(object)
}

/// Construit la racine `{"stats": {...}, "DataVersion": 3465}`. `custom` est
/// toujours présente ; les autres catégories ne le sont que si non vides.
fn stats_value(stats: &JavaStats) -> Value {
    let categories: [(&str, &BTreeMap<String, i64>); 9] = [
        ("minecraft:custom", &stats.custom),
        ("minecraft:used", &stats.used),
        ("minecraft:mined", &stats.mined),
        ("minecraft:crafted", &stats.crafted),
        ("minecraft:broken", &stats.broken),
        ("minecraft:picked_up", &stats.picked_up),
        ("minecraft:dropped", &stats.dropped),
        ("minecraft:killed", &stats.killed),
        ("minecraft:killed_by", &stats.killed_by),
    ];
    let mut stats_object = Map::new();
    for (name, values) in categories {
        if name == "minecraft:custom" || !values.is_empty() {
            stats_object.insert(name.to_string(), numbers_value(values));
        }
    }
    for (name, values) in &stats.other {
        // Ne jamais écraser une catégorie Vanilla avec une entrée inconnue de
        // même nom (données malformées) : les clés connues sont prioritaires.
        stats_object
            .entry(name.clone())
            .or_insert_with(|| numbers_value(values));
    }

    let mut root = Map::new();
    root.insert("stats".to_string(), Value::Object(stats_object));
    root.insert("DataVersion".to_string(), Value::from(DATA_VERSION));
    Value::Object(root)
}

/// Construit l'objet `id → {criteria, done}` + `DataVersion`. Les ids sont
/// triés ; une éventuelle entrée `DataVersion` du vecteur est ignorée pour ne
/// pas écraser la version de données.
fn advancements_value(advancements: &[JavaAdvancement]) -> Value {
    let mut entries: BTreeMap<&str, &JavaAdvancement> = BTreeMap::new();
    for advancement in advancements {
        if advancement.id != "DataVersion" {
            entries.insert(advancement.id.as_str(), advancement);
        }
    }

    let mut root = Map::new();
    for (id, advancement) in entries {
        let mut criteria = Map::new();
        for (criterion, date) in &advancement.criteria {
            criteria.insert(criterion.clone(), Value::String(date.clone()));
        }
        let mut entry = Map::new();
        entry.insert("criteria".to_string(), Value::Object(criteria));
        entry.insert("done".to_string(), Value::Bool(advancement.done));
        root.insert(id.to_string(), Value::Object(entry));
    }
    root.insert("DataVersion".to_string(), Value::from(DATA_VERSION));
    Value::Object(root)
}

/// Écrit `stats/<uuid>.json` au format Vanilla 1.20.1.
///
/// Si `uuid` est fourni, le fichier existant de ce joueur est réutilisé (nom
/// exact), sinon `stats/<uuid-canonique>.json` est créé. Si `uuid` est absent,
/// il doit exister exactement un `.json` dans `stats/`. Renvoie le chemin écrit.
pub fn write_stats(
    world_dir: &Path,
    uuid: Option<[i32; 4]>,
    stats: &JavaStats,
) -> Result<PathBuf, String> {
    let path = target_json(world_dir, "stats", uuid)?;
    let text = serde_json::to_string(&stats_value(stats))
        .map_err(|e| format!("sérialisation des stats impossible : {e}"))?;
    write_atomic(&path, &text)?;
    Ok(path)
}

/// Écrit `advancements/<uuid>.json` au format Vanilla 1.20.1.
///
/// Même sélection de fichier que [`write_stats`] ; `DataVersion` 3465 est
/// toujours réécrite. Renvoie le chemin écrit.
pub fn write_advancements(
    world_dir: &Path,
    uuid: Option<[i32; 4]>,
    advancements: &[JavaAdvancement],
) -> Result<PathBuf, String> {
    let path = target_json(world_dir, "advancements", uuid)?;
    let text = serde_json::to_string_pretty(&advancements_value(advancements))
        .map_err(|e| format!("sérialisation des advancements impossible : {e}"))?;
    write_atomic(&path, &text)?;
    Ok(path)
}

fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Charge les statistiques du monde. Voir la doc du module pour la sélection
/// du fichier ; renvoie `None` si le dossier/fichier est absent ou illisible.
pub fn load_stats(world_dir: &Path, uuid: Option<[i32; 4]>) -> Option<JavaStats> {
    let path = select_json(world_dir, "stats", uuid)?;
    parse_stats(&read_text(&path)?)
}

/// Charge les advancements du monde. Renvoie un vecteur vide si le dossier ou
/// le fichier est absent/illisible.
pub fn load_advancements(world_dir: &Path, uuid: Option<[i32; 4]>) -> Vec<JavaAdvancement> {
    let Some(path) = select_json(world_dir, "advancements", uuid) else {
        return Vec::new();
    };
    let Some(text) = read_text(&path) else {
        return Vec::new();
    };
    parse_advancements(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UUID du joueur du corpus (ordre NBT).
    const UUID: [i32; 4] = [-88737165, -2120333825, -1281145790, 1309643132];

    fn corpus() -> Option<PathBuf> {
        let dir = PathBuf::from("test_worlds/Minecraft_Rust");
        if dir.join("stats").is_dir() {
            Some(dir)
        } else {
            None
        }
    }

    #[test]
    fn uuid_format_matches_filename() {
        assert_eq!(
            java_uuid_string(UUID),
            "fab5fa73-819e-45ff-b3a3-44424e0f917c"
        );
        assert!(filename_matches_uuid(
            "fab5fa73-819e-45ff-b3a3-44424e0f917c",
            UUID
        ));
        assert!(!filename_matches_uuid(
            "00000000-0000-0000-0000-000000000000",
            UUID
        ));
    }

    #[test]
    fn load_stats_ne_lit_pas_le_fichier_d_un_autre_joueur() {
        let world = TempWorld::new("other_player");
        let other = [1, 2, 3, 4];
        write_stats(world.path(), Some(other), &fixture_stats()).expect("écriture stats");
        assert!(load_stats(world.path(), Some(UUID)).is_none());
        assert!(load_advancements(world.path(), Some(UUID)).is_empty());
        // Sans UUID, le premier fichier reste accessible (comportement documenté).
        assert!(load_stats(world.path(), None).is_some());
    }

    #[test]
    fn parse_stats_minimal_and_unknown_categories() {
        let text = r#"{"stats":{
            "minecraft:custom":{"minecraft:jump":14},
            "minecraft:used":{"minecraft:obsidian":19},
            "minecraft:inconnu":{"x":1}
        },"DataVersion":3465}"#;
        let stats = parse_stats(text).expect("JSON valide");
        assert_eq!(stats.custom.get("minecraft:jump"), Some(&14));
        assert_eq!(stats.used.get("minecraft:obsidian"), Some(&19));
        assert!(stats.mined.is_empty());
        assert_eq!(
            stats.other.get("minecraft:inconnu"),
            Some(&std::collections::BTreeMap::from([("x".to_string(), 1)]))
        );
        // Une catégorie inconnue est réécrite, pas perdue.
        let value = stats_value(&stats);
        assert_eq!(value["stats"]["minecraft:inconnu"]["x"], Value::from(1));
    }

    #[test]
    fn corpus_stats_values() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let stats = load_stats(&dir, Some(UUID)).expect("stats lisibles");
        assert_eq!(stats.custom.get("minecraft:jump"), Some(&14));
        assert_eq!(stats.used.get("minecraft:obsidian"), Some(&19));
        assert_eq!(stats.used.get("minecraft:flint_and_steel"), Some(&1));
        // Sans UUID : premier `.json` du dossier (ici le seul).
        assert_eq!(load_stats(&dir, None).as_ref(), Some(&stats));
    }

    #[test]
    fn corpus_advancements() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let advancements = load_advancements(&dir, Some(UUID));
        // 9 advancements réels : la 10e clé du JSON est `DataVersion`.
        assert_eq!(advancements.len(), 9);
        let obsidian = advancements
            .iter()
            .find(|a| a.id == "minecraft:story/form_obsidian")
            .expect("advancement form_obsidian");
        assert!(obsidian.done);
        assert_eq!(
            obsidian.criteria.get("obsidian").map(String::as_str),
            Some("2026-10-20 19:13:54 +0200")
        );
        // `DataVersion` n'est pas un advancement.
        assert!(advancements.iter().all(|a| a.id != "DataVersion"));
    }

    #[test]
    fn invalid_json_does_not_panic() {
        assert_eq!(parse_stats("pas du json"), None);
        assert_eq!(parse_stats(""), None);
        assert_eq!(parse_stats("[]"), None);
        assert_eq!(parse_stats("{}"), None);
        assert!(parse_advancements("{").is_empty());
        assert!(parse_advancements("[]").is_empty());
    }

    // ─────────────────────────────────────────────────────── écriture JSON

    /// Dossier de monde temporaire, supprimé à la fin du test.
    struct TempWorld(PathBuf);

    impl TempWorld {
        fn new(label: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "mcrs_java_stats_{label}_{}_{}_{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed),
                nanos
            ));
            std::fs::create_dir_all(&dir).expect("dossier temporaire");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempWorld {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture_stats() -> JavaStats {
        let mut stats = JavaStats::default();
        stats.custom.insert("minecraft:jump".to_string(), 14);
        stats.custom.insert("minecraft:play_time".to_string(), 1803);
        stats.used.insert("minecraft:obsidian".to_string(), 19);
        stats
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).expect("fichier lisible"))
            .expect("JSON valide")
    }

    #[test]
    fn write_stats_creates_canonical_file_and_roundtrips() {
        let world = TempWorld::new("stats_new");
        let stats = fixture_stats();
        let path = write_stats(world.path(), Some(UUID), &stats).expect("écriture stats");

        assert_eq!(
            path,
            world
                .path()
                .join("stats")
                .join(format!("{}.json", java_uuid_string(UUID)))
        );
        assert!(path.is_file());

        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(parse_stats(&text), Some(stats.clone()));

        let root = read_json(&path);
        assert_eq!(root["DataVersion"], Value::from(3465));
        let categories = root["stats"].as_object().expect("objet stats");
        assert_eq!(
            categories["minecraft:custom"]["minecraft:jump"],
            Value::from(14)
        );
        assert_eq!(
            categories["minecraft:used"]["minecraft:obsidian"],
            Value::from(19)
        );
        // Catégories vides omises…
        assert!(!categories.contains_key("minecraft:mined"));
        assert!(!categories.contains_key("minecraft:killed_by"));
        // …mais `minecraft:custom` est toujours présente, même vide.
        assert!(categories.contains_key("minecraft:custom"));

        let empty_path =
            write_stats(world.path(), None, &JavaStats::default()).expect("stats vides");
        let empty_root = read_json(&empty_path);
        assert_eq!(
            empty_root["stats"]["minecraft:custom"],
            Value::Object(Map::new())
        );
        assert_eq!(empty_root["stats"].as_object().unwrap().len(), 1);
        assert_eq!(empty_root["DataVersion"], Value::from(3465));
    }

    #[test]
    fn write_stats_reuses_only_the_matching_uuid_file() {
        let canonical = java_uuid_string(UUID);
        let dashless = canonical.replace('-', "");
        let other_name = "11111111-1111-1111-1111-111111111111.json";

        let world = TempWorld::new("stats_select");
        let stats_dir = world.path().join("stats");
        std::fs::create_dir_all(&stats_dir).unwrap();
        let matching = stats_dir.join(format!("{dashless}.json"));
        let other = stats_dir.join(other_name);
        std::fs::write(&matching, r#"{"stats":{"minecraft:custom":{}}}"#).unwrap();
        std::fs::write(
            &other,
            r#"{"stats":{"minecraft:custom":{"minecraft:jump":1}}}"#,
        )
        .unwrap();
        let other_before = std::fs::read_to_string(&other).unwrap();

        // Plusieurs fichiers sans UUID : erreur, aucun fichier modifié.
        let stats = fixture_stats();
        assert!(write_stats(world.path(), None, &stats).is_err());
        assert_eq!(std::fs::read_to_string(&other).unwrap(), other_before);

        // UUID fourni : le nom exact existant (sans tirets) est réutilisé.
        let written = write_stats(world.path(), Some(UUID), &stats).expect("écriture stats");
        assert_eq!(written, matching);
        assert_eq!(
            parse_stats(&std::fs::read_to_string(&matching).unwrap()),
            Some(stats.clone())
        );
        // Le fichier d'un autre joueur n'est jamais touché.
        assert_eq!(std::fs::read_to_string(&other).unwrap(), other_before);

        // Aucun fichier de cet UUID : nouveau fichier canonique, l'autre reste intact.
        let world2 = TempWorld::new("stats_select_other");
        let stats_dir2 = world2.path().join("stats");
        std::fs::create_dir_all(&stats_dir2).unwrap();
        let other2 = stats_dir2.join(other_name);
        std::fs::write(&other2, other_before.as_str()).unwrap();
        let written2 = write_stats(world2.path(), Some(UUID), &stats).expect("création stats");
        assert_eq!(written2, stats_dir2.join(format!("{canonical}.json")));
        assert_eq!(std::fs::read_to_string(&other2).unwrap(), other_before);

        // Un seul fichier sans UUID : il est utilisé.
        let world3 = TempWorld::new("stats_single");
        let stats_dir3 = world3.path().join("stats");
        std::fs::create_dir_all(&stats_dir3).unwrap();
        let only = stats_dir3.join("only.json");
        std::fs::write(&only, "{}").unwrap();
        assert_eq!(
            write_stats(world3.path(), None, &stats).expect("unique fichier"),
            only
        );
        assert_eq!(
            parse_stats(&std::fs::read_to_string(&only).unwrap()),
            Some(stats)
        );

        // Aucun fichier sans UUID : erreur avant toute création.
        let world4 = TempWorld::new("stats_none");
        assert!(write_stats(world4.path(), None, &JavaStats::default()).is_err());
        assert!(!world4.path().join("stats").exists());
    }

    #[test]
    fn write_advancements_roundtrips_criteria_and_dataversion() {
        let world = TempWorld::new("adv_new");
        let mut criteria = BTreeMap::new();
        criteria.insert(
            "obsidian".to_string(),
            "2026-10-20 19:13:54 +0200".to_string(),
        );
        let advancements = vec![
            JavaAdvancement {
                id: "minecraft:story/form_obsidian".to_string(),
                done: true,
                criteria,
            },
            JavaAdvancement {
                id: "minecraft:adventure/adventuring_time".to_string(),
                done: false,
                criteria: BTreeMap::new(),
            },
        ];

        let path = write_advancements(world.path(), Some(UUID), &advancements)
            .expect("écriture advancements");
        assert_eq!(
            path,
            world
                .path()
                .join("advancements")
                .join(format!("{}.json", java_uuid_string(UUID)))
        );

        let text = std::fs::read_to_string(&path).unwrap();
        let parsed = parse_advancements(&text);
        assert_eq!(parsed.len(), 2);
        let obsidian = parsed
            .iter()
            .find(|a| a.id == "minecraft:story/form_obsidian")
            .expect("form_obsidian");
        assert!(obsidian.done);
        assert_eq!(
            obsidian.criteria.get("obsidian").map(String::as_str),
            Some("2026-10-20 19:13:54 +0200")
        );
        let adventuring = parsed
            .iter()
            .find(|a| a.id == "minecraft:adventure/adventuring_time")
            .expect("adventuring_time");
        assert!(!adventuring.done);
        assert!(adventuring.criteria.is_empty());

        let root = read_json(&path);
        assert_eq!(root["DataVersion"], Value::from(3465));
        assert_eq!(
            root.as_object().unwrap().len(),
            3,
            "2 advancements + DataVersion"
        );
        // `criteria` est toujours présente, même vide (forme Vanilla).
        assert_eq!(
            root["minecraft:adventure/adventuring_time"]["criteria"],
            Value::Object(Map::new())
        );
        assert_eq!(
            root["minecraft:story/form_obsidian"]["done"],
            Value::Bool(true)
        );
    }

    #[test]
    fn write_failure_leaves_existing_file_intact() {
        let world = TempWorld::new("atomic");
        let stats = fixture_stats();
        let stats_path = write_stats(world.path(), Some(UUID), &stats).expect("écriture initiale");
        let stats_before = std::fs::read_to_string(&stats_path).unwrap();

        // Un dossier à l'emplacement du temporaire fait échouer l'écriture.
        std::fs::create_dir_all(stats_path.with_extension("json.tmp")).unwrap();
        let mut changed = stats.clone();
        changed.custom.insert("minecraft:jump".to_string(), 999);
        assert!(write_stats(world.path(), Some(UUID), &changed).is_err());
        assert_eq!(
            std::fs::read_to_string(&stats_path).unwrap(),
            stats_before,
            "le fichier d'origine doit rester intact"
        );

        let world_adv = TempWorld::new("atomic_adv");
        let advancements = vec![JavaAdvancement {
            id: "minecraft:story/form_obsidian".to_string(),
            done: true,
            criteria: BTreeMap::new(),
        }];
        let adv_path =
            write_advancements(world_adv.path(), Some(UUID), &advancements).expect("écriture");
        let adv_before = std::fs::read_to_string(&adv_path).unwrap();
        std::fs::create_dir_all(adv_path.with_extension("json.tmp")).unwrap();
        let changed_adv = vec![JavaAdvancement {
            id: "minecraft:story/form_obsidian".to_string(),
            done: false,
            criteria: BTreeMap::new(),
        }];
        assert!(write_advancements(world_adv.path(), Some(UUID), &changed_adv).is_err());
        assert_eq!(std::fs::read_to_string(&adv_path).unwrap(), adv_before);
    }
}
