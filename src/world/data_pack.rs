// world/data_pack.rs - Data Packs et fonctions Vanilla 1.20.1
//
// Les Data Packs permettent d'étendre le jeu sans modding :
//   - Functions (.mcfunction) : listes de commandes exécutées séquentiellement
//   - Tags : regroupement de blocs/items/entités/fluides/fonctions
//
// La découverte des packs (dossiers et `.zip`, `pack.mcmeta`, validation des
// chemins) est déléguée à `minecraft_data::datapack` : un seul scanner pour
// les recettes/tables de butin déjà appliquées et pour les fonctions.
//
// L'exécution est **différée** : `World::tick` déplie la file de fonctions en
// commandes (`take_tick_commands`) et l'application les exécute hors du verrou
// du monde (même chemin que les blocs de commande). Un `/function` demandé par
// le joueur part donc au tick suivant (50 ms), ce qui évite toute réentrance
// du dispatcher sur `&mut App`.

use crate::minecraft_data::datapack::{discover_datapacks_in_dir, Datapack};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use crate::world::world::World;

/// Plafond de commandes dépliées par tick (`maxCommandChainLength` Vanilla).
pub const MAX_FUNCTION_COMMANDS_PER_TICK: usize = 65_536;

/// Plafond de fonctions en attente (anti-emballement d'une fonction récursive).
pub const MAX_QUEUED_FUNCTIONS: usize = 4_096;

/// Fonction en attente d'exécution, avec la position de reprise pour qu'un
/// fichier plus long que le plafond d'un tick ne rejoue pas ses premières lignes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedFunction {
    pub id: String,
    /// Nombre de lignes déjà dépliées.
    pub offset: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Function {
    /// Identifiant namespacé (`minecraft:hello`, `mypack:sub/dir`).
    pub name: String,
    /// Lignes exécutables (commentaires et lignes vides retirés).
    pub commands: Vec<String>,
}

/// Métadonnées d'un pack chargé (affichage / diagnostic).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataPackInfo {
    pub name: String,
    pub description: String,
    pub pack_format: i32,
    /// Dossier du pack ou archive `.zip`.
    pub path: PathBuf,
    pub functions: usize,
    pub tags: usize,
}

/// Registre des Data Packs chargés (fonctions + tags fusionnés).
#[derive(Debug, Default)]
pub struct DataPackRegistry {
    pub packs: Vec<DataPackInfo>,
    /// Fonctions par identifiant namespacé (`ns:chemin`), dernier pack gagnant.
    pub functions: HashMap<String, Function>,
    /// Tags par identifiant (`ns:blocs/planches`), fusionnés dans l'ordre des packs.
    pub tags: HashMap<String, Vec<String>>,
    /// Fonctions demandées, dépliées au tick suivant.
    pub function_queue: VecDeque<QueuedFunction>,
    /// Entrées ignorées (pack illisible, JSON invalide, fonction inconnue…).
    pub issues: Vec<String>,
}

/// Identifiant namespacé d'une fonction (`foo` → `minecraft:foo`).
pub fn normalize_function_id(name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    }
}

/// Lignes exécutables d'un fichier `.mcfunction` : commentaires `#` et lignes
/// vides retirés, préfixe de macro `$` retiré (best-effort sans arguments).
fn mcfuntion_commands(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let line = line.strip_prefix('$').unwrap_or(line).trim();
            line.strip_prefix('/').unwrap_or(line).to_string()
        })
        .collect()
}

/// Entrées `values` d'un fichier de tag (chaînes et objets `{ "id": … }`).
fn tag_values(json: &serde_json::Value) -> (Vec<String>, bool) {
    let replace = json
        .get("replace")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let values = json
        .get("values")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    serde_json::Value::String(id) => Some(id.clone()),
                    serde_json::Value::Object(obj) => obj
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    (values, replace)
}

impl DataPackRegistry {
    /// Vide le registre (changement de monde).
    pub fn clear(&mut self) {
        self.packs.clear();
        self.functions.clear();
        self.tags.clear();
        self.function_queue.clear();
        self.issues.clear();
    }

    /// Charge `<world_dir>/datapacks/` (dossiers et `.zip`).
    pub fn load_from_world_dir(&mut self, world_dir: &Path) -> usize {
        self.load_from_dir(&world_dir.join("datapacks"))
    }

    /// Charge un dossier de data packs. Renvoie le nombre de packs retenus.
    pub fn load_from_dir(&mut self, dir: &Path) -> usize {
        self.clear();
        let scan = discover_datapacks_in_dir(dir);
        self.issues
            .extend(scan.errors.iter().map(|issue| issue.to_string()));
        for pack in &scan.packs {
            self.load_datapack(pack);
        }
        self.packs.len()
    }

    fn load_datapack(&mut self, pack: &Datapack) {
        let mut info = DataPackInfo {
            name: pack.name.clone(),
            description: pack.meta.description.clone(),
            pack_format: pack.meta.pack_format,
            path: pack.root.clone(),
            functions: 0,
            tags: 0,
        };

        for namespace in &pack.namespaces {
            // Fonctions : `functions/` (1.20.1) et repli `function/`.
            let mut entries: Vec<(&str, String)> = Vec::new();
            for category in ["functions", "function"] {
                for rel in pack.files_in_namespace_dir(namespace, category) {
                    entries.push((category, rel));
                }
            }
            for (category, rel) in entries {
                if !rel.ends_with(".mcfunction") {
                    continue;
                }
                let rel_path = format!("data/{namespace}/{category}/{rel}");
                let bytes = match pack.read_file(&rel_path) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        self.issues
                            .push(format!("{}:{} : {e}", pack.name, rel_path));
                        continue;
                    }
                };
                let text = String::from_utf8_lossy(&bytes);
                let commands = mcfuntion_commands(&text);
                let id = format!(
                    "{namespace}:{}",
                    rel.trim_end_matches(".mcfunction").replace('\\', "/")
                );
                self.functions
                    .insert(id.clone(), Function { name: id, commands });
                info.functions += 1;
            }

            // Tags : `tags/<catégorie>/<nom>.json`.
            for rel in pack.files_in_namespace_dir(namespace, "tags") {
                if !rel.ends_with(".json") {
                    continue;
                }
                let rel_path = format!("data/{namespace}/tags/{rel}");
                let bytes = match pack.read_file(&rel_path) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        self.issues
                            .push(format!("{}:{} : {e}", pack.name, rel_path));
                        continue;
                    }
                };
                let json: serde_json::Value = match serde_json::from_slice(&bytes) {
                    Ok(json) => json,
                    Err(e) => {
                        self.issues
                            .push(format!("{}:{} : JSON invalide ({e})", pack.name, rel_path));
                        continue;
                    }
                };
                let Some((category, name)) = rel.split_once('/') else {
                    self.issues
                        .push(format!("{}:{} : tag sans catégorie", pack.name, rel_path));
                    continue;
                };
                let id = format!("{namespace}:{category}/{}", name.trim_end_matches(".json"));
                let (values, replace) = tag_values(&json);
                if replace {
                    self.tags.insert(id, values);
                } else {
                    self.tags.entry(id).or_default().extend(values);
                }
                info.tags += 1;
            }
        }

        self.packs.push(info);
    }

    /// Ajoute une fonction (data pack en mémoire, tests, éditeur).
    pub fn add_function(&mut self, id: &str, commands: Vec<String>) {
        let id = normalize_function_id(id);
        self.functions
            .insert(id.clone(), Function { name: id, commands });
    }

    pub fn get_function(&self, id: &str) -> Option<&Function> {
        self.functions.get(&normalize_function_id(id))
    }

    /// Planifie une fonction (`/function`). Faux si elle n'existe pas.
    pub fn schedule_function(&mut self, name: &str) -> bool {
        let id = normalize_function_id(name);
        if !self.functions.contains_key(&id) {
            return false;
        }
        if self.function_queue.len() >= MAX_QUEUED_FUNCTIONS {
            return false;
        }
        self.function_queue
            .push_back(QueuedFunction { id, offset: 0 });
        true
    }

    /// Déplie les fonctions en attente en lignes de commandes (plafond `max`).
    /// Une fonction trop longue reste partiellement en file pour le tick suivant.
    pub fn take_tick_commands(&mut self, max: usize) -> Vec<String> {
        let mut out = Vec::new();
        while out.len() < max {
            let Some(mut queued) = self.function_queue.pop_front() else {
                break;
            };
            let Some(function) = self.functions.get(&queued.id).cloned() else {
                self.issues
                    .push(format!("fonction inconnue : {}", queued.id));
                continue;
            };
            if queued.offset >= function.commands.len() {
                continue;
            }
            let room = max - out.len();
            let remaining = &function.commands[queued.offset..];
            let take = remaining.len().min(room);
            out.extend(remaining[..take].iter().cloned());
            queued.offset += take;
            if queued.offset < function.commands.len() {
                // Reprise exacte au tick suivant (pas de rejeu).
                self.function_queue.push_front(queued);
            }
        }
        out
    }

    /// Valeurs d'un tag (`ns:catégorie/nom`).
    pub fn tag(&self, id: &str) -> Option<&[String]> {
        self.tags.get(id).map(Vec::as_slice)
    }

    pub fn is_empty(&self) -> bool {
        self.packs.is_empty()
    }
}

impl World {
    /// Charge les data packs du monde (fonctions et tags).
    pub fn load_world_data_packs(&mut self, world_dir: &Path) -> usize {
        self.data_packs.load_from_world_dir(world_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_ID: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("mcrs-dp-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("dossier temporaire");
        root
    }

    fn write_file(root: &Path, rel: &str, contents: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("dossier parent");
        }
        std::fs::write(path, contents).expect("écriture fichier");
    }

    const META: &str = r#"{"pack":{"pack_format":15,"description":"Test"}}"#;

    fn folder_pack(root: &Path) -> PathBuf {
        let pack = root.join("datapacks").join("Test");
        write_file(&pack, "pack.mcmeta", META);
        write_file(
            &pack,
            "data/test/functions/hello.mcfunction",
            "# un commentaire\nsay hello\n\n/function test:other\n",
        );
        write_file(
            &pack,
            "data/test/functions/sub/other.mcfunction",
            "say other\n",
        );
        write_file(
            &pack,
            "data/test/tags/blocks/test.json",
            r#"{"values":["minecraft:stone",{"id":"minecraft:dirt","required":false}]}"#,
        );
        write_file(
            &pack,
            "data/test/tags/items/replace.json",
            r#"{"replace":true,"values":["minecraft:stick"]}"#,
        );
        pack
    }

    #[test]
    fn charge_fonctions_et_tags_d_un_pack_dossier() {
        let root = temp_root("folder");
        folder_pack(&root);
        let mut registry = DataPackRegistry::default();
        assert_eq!(registry.load_from_world_dir(&root), 1);
        assert!(registry.issues.is_empty(), "{:?}", registry.issues);

        let hello = registry.get_function("test:hello").expect("fonction hello");
        assert_eq!(
            hello.commands,
            vec!["say hello", "function test:other"],
            "commentaires, lignes vides et `/` retirés"
        );
        assert!(registry.get_function("minecraft:hello").is_none());
        assert!(registry.get_function("test:sub/other").is_some());

        assert_eq!(
            registry.tag("test:blocks/test"),
            Some(
                ["minecraft:stone", "minecraft:dirt"]
                    .map(str::to_string)
                    .as_slice()
            )
        );
        assert_eq!(
            registry.tag("test:items/replace"),
            Some(["minecraft:stick"].map(str::to_string).as_slice())
        );
        assert_eq!(registry.packs[0].functions, 2);
        assert_eq!(registry.packs[0].tags, 2);
        assert_eq!(registry.packs[0].pack_format, 15);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn file_de_fonctions_plafonnee_par_tick() {
        let root = temp_root("queue");
        folder_pack(&root);
        let mut registry = DataPackRegistry::default();
        registry.load_from_world_dir(&root);

        assert!(!registry.schedule_function("test:missing"), "inconnue");
        assert!(registry.schedule_function("test:hello"));

        let first = registry.take_tick_commands(1);
        assert_eq!(first, vec!["say hello"]);
        let rest = registry.take_tick_commands(10);
        assert_eq!(rest, vec!["function test:other"]);
        assert!(registry.take_tick_commands(10).is_empty());

        // Namespace par défaut.
        registry.add_function("minecraft:plain", vec!["say plain".to_string()]);
        assert!(registry.schedule_function("plain"));
        assert_eq!(registry.take_tick_commands(4), vec!["say plain"]);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn charge_un_pack_zip() {
        let root = temp_root("zip");
        let zip_path = root.join("datapacks").join("zipped.zip");
        std::fs::create_dir_all(zip_path.parent().unwrap()).expect("dossier datapacks");
        {
            let file = std::fs::File::create(&zip_path).expect("création ZIP");
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("Zipped/pack.mcmeta", options)
                .expect("entrée mcmeta");
            zip.write_all(META.as_bytes()).expect("écriture mcmeta");
            zip.start_file("Zipped/data/demo/functions/zip.mcfunction", options)
                .expect("entrée fonction");
            zip.write_all(b"say from zip\n").expect("écriture fonction");
            zip.finish().expect("finalisation ZIP");
        }

        let mut registry = DataPackRegistry::default();
        assert_eq!(registry.load_from_world_dir(&root), 1);
        assert!(registry.issues.is_empty(), "{:?}", registry.issues);
        assert_eq!(
            registry
                .get_function("demo:zip")
                .map(|f| f.commands.clone()),
            Some(vec!["say from zip".to_string()])
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dossier_absent_ne_panique_pas() {
        let root = temp_root("absent");
        let mut registry = DataPackRegistry::default();
        assert_eq!(registry.load_from_world_dir(&root), 0);
        assert!(registry.is_empty());
        assert!(registry.issues.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
