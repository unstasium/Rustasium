// world/data_pack.rs - Data Packs et fonctions Vanilla 1.20.1
//
// Les Data Packs permettent d'étendre le jeu sans modding :
//   - Functions (.mcfunction) : listes de commandes exécutées séquentiellement
//   - Tags : regroupement de blocs/items/entités/fluides/fonctions
//   - Predicates (`predicates/*.json`) : conditions de butin évaluées par
//     `/execute if predicate` via `advancements::loot_condition_matches_json`
//   - Item modifiers (`item_modifiers/*.json`) : fonctions de butin appliquées
//     par `/item modify` / `replace … from … <modifier>` (sous-ensemble)
//   - `/schedule` : file d'événements différés (runtime, non persistée) dont
//     les échéances sont servies par `take_tick_commands` (appelé par
//     `World::tick` via `tick_command_blocks`)
//
// La découverte des packs (dossiers et `.zip`, `pack.mcmeta`, validation des
// chemins) est déléguée à `minecraft_data::datapack` : un seul scanner pour
// les recettes/tables de butin déjà appliquées et pour les fonctions.
// `load_from_world_dir_selected` (et `World::load_world_data_packs_selected`)
// applique la liste `DataPacks.Enabled` (`WorldSave.data_packs`, ordre basse
// → haute priorité) utilisée par `/datapack` et `/reload`.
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
    /// Identifiant de l'appel de fonction de plus haut niveau
    /// (`ServerFunctionManager.ExecutionContext`) : `/return` n'abandonne que
    /// les commandes de ce même appel.
    pub call: u64,
    /// Profondeur d'appel dans la fonction (`QueuedCommand.depth` Vanilla) :
    /// 0 pour la fonction de départ, +1 par `/function` imbriqué.
    pub depth: u32,
}

/// Commande dépliée d'une fonction, avec son contexte d'exécution
/// (`call`/`depth` : voir [`QueuedFunction`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployedFunctionCommand {
    pub command: String,
    pub call: u64,
    pub depth: u32,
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
    pub predicates: usize,
    pub item_modifiers: usize,
}

/// Événement planifié (`/schedule` : `TimerQueue` de Vanilla, runtime non
/// persisté). `key` est l'identifiant normalisé de la fonction
/// (`ns:chemin`) ou du tag (`#ns:tag`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledFunction {
    pub key: String,
    /// Tick de jeu (`DataPackRegistry::game_time`) auquel l'événement est dû.
    pub due_tick: i64,
    /// Ordre d'insertion (départage deux événements à la même échéance).
    pub seq: u64,
}

/// Registre des Data Packs chargés (fonctions + tags + prédicats + modificateurs).
#[derive(Debug, Default)]
pub struct DataPackRegistry {
    pub packs: Vec<DataPackInfo>,
    /// Fonctions par identifiant namespacé (`ns:chemin`), dernier pack gagnant.
    pub functions: HashMap<String, Function>,
    /// Tags par identifiant (`ns:blocs/planches`), fusionnés dans l'ordre des packs.
    pub tags: HashMap<String, Vec<String>>,
    /// Prédicats de butin (`data/<ns>/predicates/**`), dernier pack gagnant.
    /// Le JSON est conservé tel quel et évalué par le moteur de prédicats
    /// (`advancements::loot_condition_matches_json`).
    pub predicates: HashMap<String, serde_json::Value>,
    /// Modificateurs d'item (`data/<ns>/item_modifiers/**`), dernier pack gagnant.
    pub item_modifiers: HashMap<String, serde_json::Value>,
    /// Fonctions demandées, dépliées au tick suivant.
    pub function_queue: VecDeque<QueuedFunction>,
    /// Événements `/schedule` en attente (runtime, non persistés).
    pub scheduled_functions: Vec<ScheduledFunction>,
    next_schedule_seq: u64,
    next_call_seq: u64,
    /// Horloge de jeu du registre (un pas par appel à `take_tick_commands`,
    /// c.-à-d. une fois par `World::tick`), utilisée par `/schedule`.
    game_time: i64,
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

/// Clé interne d'un tag de fonctions dans `DataPackRegistry::tags`
/// (`ns:tag` → `ns:functions/tag`), quand le namespace et le chemin sont
/// valides.
fn function_tag_storage_id(id: &str) -> Option<String> {
    let (namespace, path) = id.split_once(':')?;
    if namespace.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("{namespace}:functions/{path}"))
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
        self.predicates.clear();
        self.item_modifiers.clear();
        self.function_queue.clear();
        self.scheduled_functions.clear();
        self.next_schedule_seq = 0;
        self.next_call_seq = 0;
        self.issues.clear();
    }

    /// Charge `<world_dir>/datapacks/` (dossiers et `.zip`).
    pub fn load_from_world_dir(&mut self, world_dir: &Path) -> usize {
        self.load_from_dir(&world_dir.join("datapacks"))
    }

    /// Variante filtrée par `DataPacks.Enabled` (ordre basse → haute priorité,
    /// comme `PackRepository.getSelectedPacks`). Seuls les packs dont
    /// l'identifiant (`file/<nom>` ou `<nom>`) est activé sont chargés, dans
    /// l'ordre de la liste ; un identifiant interne (`vanilla`, `bundle`) est
    /// sans effet sur les packs de `<world_dir>/datapacks/`.
    pub fn load_from_world_dir_selected(&mut self, world_dir: &Path, enabled: &[String]) -> usize {
        self.load_from_dir_selected(&world_dir.join("datapacks"), enabled)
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

    pub fn load_from_dir_selected(&mut self, dir: &Path, enabled: &[String]) -> usize {
        self.clear();
        let scan = discover_datapacks_in_dir(dir);
        self.issues
            .extend(scan.errors.iter().map(|issue| issue.to_string()));
        let mut loaded = vec![false; scan.packs.len()];
        for id in enabled {
            for (index, pack) in scan.packs.iter().enumerate() {
                if !loaded[index]
                    && crate::minecraft_data::datapack::pack_matches_enabled_id(pack, id)
                {
                    loaded[index] = true;
                    self.load_datapack(pack);
                }
            }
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
            predicates: 0,
            item_modifiers: 0,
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

            // Prédicats de butin (`data/<ns>/predicates/**` + repli singulier).
            for category in ["predicates", "predicate"] {
                for rel in pack.files_in_namespace_dir(namespace, category) {
                    if !rel.ends_with(".json") {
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
                    match serde_json::from_slice::<serde_json::Value>(&bytes) {
                        Ok(json) if json.is_object() || json.is_array() => {
                            let id = format!(
                                "{namespace}:{}",
                                rel.trim_end_matches(".json").replace('\\', "/")
                            );
                            self.predicates.insert(id, json);
                            info.predicates += 1;
                        }
                        Ok(_) => self.issues.push(format!(
                            "{}:{} : prédicat invalide (objet ou tableau attendu)",
                            pack.name, rel_path
                        )),
                        Err(e) => self.issues.push(format!(
                            "{}:{} : JSON invalide ({e})",
                            pack.name, rel_path
                        )),
                    }
                }
            }

            // Modificateurs d'item (`data/<ns>/item_modifiers/**` + repli).
            for category in ["item_modifiers", "item_modifier"] {
                for rel in pack.files_in_namespace_dir(namespace, category) {
                    if !rel.ends_with(".json") {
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
                    match serde_json::from_slice::<serde_json::Value>(&bytes) {
                        Ok(json) if json.is_object() || json.is_array() => {
                            let id = format!(
                                "{namespace}:{}",
                                rel.trim_end_matches(".json").replace('\\', "/")
                            );
                            self.item_modifiers.insert(id, json);
                            info.item_modifiers += 1;
                        }
                        Ok(_) => self.issues.push(format!(
                            "{}:{} : modificateur d'item invalide (objet ou tableau attendu)",
                            pack.name, rel_path
                        )),
                        Err(e) => self.issues.push(format!(
                            "{}:{} : JSON invalide ({e})",
                            pack.name, rel_path
                        )),
                    }
                }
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

    /// Ajoute un prédicat (data pack en mémoire, tests).
    pub fn add_predicate(&mut self, id: &str, json: serde_json::Value) {
        self.predicates.insert(normalize_function_id(id), json);
    }

    /// Ajoute un modificateur d'item (data pack en mémoire, tests).
    pub fn add_item_modifier(&mut self, id: &str, json: serde_json::Value) {
        self.item_modifiers.insert(normalize_function_id(id), json);
    }

    /// Ajoute un tag de fonctions (`ns:tag` → `ns:functions/tag`).
    pub fn add_function_tag(&mut self, id: &str, functions: Vec<String>) {
        let id = normalize_function_id(id);
        if let Some(key) = function_tag_storage_id(&id) {
            self.tags
                .insert(key, functions.into_iter().map(|f| normalize_function_id(&f)).collect());
        }
    }

    /// Planifie une fonction (`/function`) dans un nouvel appel de haut niveau
    /// (profondeur 0). Faux si elle n'existe pas.
    pub fn schedule_function(&mut self, name: &str) -> bool {
        let call = self.next_call_seq;
        self.next_call_seq = self.next_call_seq.wrapping_add(1);
        self.schedule_function_in_call(name, call, 0)
    }

    /// Planifie une fonction dans l'appel `call` à la profondeur `depth`
    /// (appel imbriqué d'un `/function` exécuté à l'intérieur d'une fonction).
    pub fn schedule_function_in_call(&mut self, name: &str, call: u64, depth: u32) -> bool {
        let id = normalize_function_id(name);
        if !self.functions.contains_key(&id) {
            return false;
        }
        if self.function_queue.len() >= MAX_QUEUED_FUNCTIONS {
            return false;
        }
        self.function_queue.push_back(QueuedFunction {
            id,
            offset: 0,
            call,
            depth,
        });
        true
    }

    /// Horloge de jeu du registre (`/schedule` : équivalent `gameTime` du
    /// `ServerLevel`, un pas par `World::tick`).
    pub fn game_time(&self) -> i64 {
        self.game_time
    }

    /// Déplie les fonctions en attente en lignes de commandes (plafond `max`).
    /// Une fonction trop longue reste partiellement en file pour le tick suivant.
    ///
    /// Traite aussi les événements `/schedule` échus pour le tick courant
    /// (enfilés avant dépliage, comme `TimerQueue.tick` dans `ServerLevel.tick`).
    pub fn take_tick_commands(&mut self, max: usize) -> Vec<String> {
        self.take_tick_commands_ctx(max)
            .into_iter()
            .map(|deployed| deployed.command)
            .collect()
    }

    /// Variante de [`Self::take_tick_commands`] conservant `call`/`depth` de
    /// chaque ligne (utilisée par `World::tick` pour `/return`).
    pub fn take_tick_commands_ctx(&mut self, max: usize) -> Vec<DeployedFunctionCommand> {
        self.game_time += 1;
        let due = self.take_due_scheduled(self.game_time);
        for event in due {
            if let Some(tag) = event.key.strip_prefix('#') {
                self.schedule_tag(tag);
            } else {
                self.schedule_function(&event.key);
            }
        }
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
            out.extend(remaining[..take].iter().cloned().map(|command| {
                DeployedFunctionCommand {
                    command,
                    call: queued.call,
                    depth: queued.depth,
                }
            }));
            queued.offset += take;
            if queued.offset < function.commands.len() {
                // Reprise exacte au tick suivant (pas de rejeu).
                self.function_queue.push_front(queued);
            }
        }
        out
    }

    /// `/return` (`AbortingReturnValueConsumer` + `ExecutionContext.abortCurrentDepth`) :
    /// abandonne les lignes restantes de l'appel `call` à une profondeur
    /// `>= depth` (la fonction courante et ses appels imbriqués), sans toucher
    /// aux autres appels ni aux lignes de profondeur inférieure (appelant).
    pub fn abort_function(&mut self, call: u64, depth: u32) {
        self.function_queue
            .retain(|queued| !(queued.call == call && queued.depth >= depth));
    }

    /// Prédicat de butin chargé (`ns:chemin`).
    pub fn predicate(&self, id: &str) -> Option<&serde_json::Value> {
        let id = normalize_function_id(id);
        self.predicates.get(&id)
    }

    /// Modificateur d'item chargé (`ns:chemin`).
    pub fn item_modifier(&self, id: &str) -> Option<&serde_json::Value> {
        let id = normalize_function_id(id);
        self.item_modifiers.get(&id)
    }

    /// Fonctions d'un tag de fonctions (`ns:tag`), tag cherché sous
    /// `tags/functions/<tag>.json` (id interne `ns:functions/<tag>`).
    /// Les tags imbriqués `#ns:autre` sont dépliés ; un cycle est ignoré.
    /// `None` si le tag n'existe pas.
    pub fn function_tag(&self, id: &str) -> Option<Vec<String>> {
        let id = normalize_function_id(id);
        let tag_key = function_tag_storage_id(&id)?;
        if !self.tags.contains_key(&tag_key) {
            return None;
        }
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        self.collect_function_tag(&tag_key, &mut seen, &mut out);
        Some(out)
    }

    fn collect_function_tag(
        &self,
        tag_key: &str,
        seen: &mut std::collections::HashSet<String>,
        out: &mut Vec<String>,
    ) {
        if !seen.insert(tag_key.to_string()) {
            return;
        }
        let Some(values) = self.tags.get(tag_key) else {
            return;
        };
        for value in values {
            if let Some(nested) = value.strip_prefix('#') {
                let nested = normalize_function_id(nested);
                if let Some(key) = function_tag_storage_id(&nested) {
                    self.collect_function_tag(&key, seen, out);
                }
            } else {
                let function = normalize_function_id(value);
                if !out.contains(&function) {
                    out.push(function);
                }
            }
        }
    }

    /// Planifie une fonction ou un tag (`/schedule`) pour `due_tick`.
    /// `replace` retire d'abord les événements de même clé (sémantique
    /// `TimerQueue.remove` + `schedule`).
    pub fn schedule_event(
        &mut self,
        key: &str,
        due_tick: i64,
        replace: bool,
    ) -> bool {
        let key = if let Some(tag) = key.strip_prefix('#') {
            format!("#{}", normalize_function_id(tag))
        } else {
            normalize_function_id(key)
        };
        if replace {
            self.scheduled_functions.retain(|ev| ev.key != key);
        }
        if self.scheduled_functions.len() >= MAX_QUEUED_FUNCTIONS {
            return false;
        }
        let seq = self.next_schedule_seq;
        self.next_schedule_seq = self.next_schedule_seq.wrapping_add(1);
        self.scheduled_functions.push(ScheduledFunction {
            key,
            due_tick,
            seq,
        });
        true
    }

    /// Restaure une file d'événements planifiés (utilisé par `/reload`, qui
    /// conserve les événements en attente tout en rechargeant les fonctions).
    pub fn restore_scheduled_functions(&mut self, events: Vec<ScheduledFunction>) {
        self.next_schedule_seq = events
            .iter()
            .map(|event| event.seq.wrapping_add(1))
            .max()
            .unwrap_or(0);
        self.scheduled_functions = events;
    }

    /// `/schedule clear <function>` : retire les événements dont la clé
    /// textuelle correspond exactement à `id` (`TimerQueue.remove`).
    pub fn clear_scheduled(&mut self, id: &str) -> usize {
        let before = self.scheduled_functions.len();
        self.scheduled_functions.retain(|ev| ev.key != id);
        before - self.scheduled_functions.len()
    }

    /// Retire les événements échus (`due_tick <= now`), triés par échéance
    /// puis ordre d'insertion.
    pub fn take_due_scheduled(&mut self, now: i64) -> Vec<ScheduledFunction> {
        let mut due: Vec<ScheduledFunction> = Vec::new();
        let mut kept: Vec<ScheduledFunction> = Vec::new();
        for event in self.scheduled_functions.drain(..) {
            if event.due_tick <= now {
                due.push(event);
            } else {
                kept.push(event);
            }
        }
        self.scheduled_functions = kept;
        due.sort_by_key(|ev| (ev.due_tick, ev.seq));
        due
    }

    /// Enfile les fonctions d'un tag (`ns:tag`) ; faux si le tag est inconnu.
    pub fn schedule_tag(&mut self, id: &str) -> bool {
        let Some(functions) = self.function_tag(id) else {
            return false;
        };
        for function in functions {
            self.schedule_function(&function);
        }
        true
    }

    /// Variante de [`Self::schedule_tag`] dans un appel/profondeur existants
    /// (`/function #tag` imbriqué).
    pub fn schedule_tag_in_call(&mut self, id: &str, call: u64, depth: u32) -> bool {
        let Some(functions) = self.function_tag(id) else {
            return false;
        };
        for function in functions {
            if !self.schedule_function_in_call(&function, call, depth) {
                return false;
            }
        }
        true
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

    /// Variante filtrée par la liste `DataPacks.Enabled` du monde.
    pub fn load_world_data_packs_selected(
        &mut self,
        world_dir: &Path,
        enabled: &[String],
    ) -> usize {
        self.data_packs.load_from_world_dir_selected(world_dir, enabled)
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
    fn return_abort_ne_touche_que_l_appel_et_la_profondeur_cibles() {
        let mut registry = DataPackRegistry::default();
        registry.add_function("test:a", vec!["l1".into(), "l2".into(), "l3".into()]);
        registry.add_function("test:b", vec!["b1".into()]);
        assert!(registry.schedule_function("test:a"));
        assert!(registry.schedule_function("test:b"));
        // Une ligne de l'appel 0 (`a`), le reste de `a` est partiellement déplié.
        let first = registry.take_tick_commands_ctx(1);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].command, "l1");
        let call = first[0].call;
        // `/return` à profondeur 0 dans l'appel 0 : l2/l3 disparaissent.
        registry.abort_function(call, 0);
        let rest = registry.take_tick_commands_ctx(10);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].command, "b1");
        // Appel imbriqué : l'abandon à profondeur 1 ne touche pas l'appelant
        // (profondeur 0) du même appel.
        let call2 = call.wrapping_add(1000);
        registry.add_function("test:outer", vec!["o1".into(), "o2".into()]);
        registry.add_function("test:inner", vec!["i1".into()]);
        assert!(registry.schedule_function_in_call("test:outer", call2, 0));
        assert!(registry.schedule_function_in_call("test:inner", call2, 1));
        let deployed = registry.take_tick_commands_ctx(1);
        assert_eq!(deployed[0].command, "o1");
        assert_eq!(deployed[0].depth, 0);
        registry.abort_function(call2, 1);
        let remaining = registry.take_tick_commands_ctx(10);
        assert_eq!(remaining.len(), 1, "{remaining:?}");
        assert_eq!(remaining[0].command, "o2");
        assert_eq!(remaining[0].call, call2);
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
    fn charge_predicats_modificateurs_et_tags_de_fonctions() {
        let root = temp_root("predicates");
        let pack = root.join("datapacks").join("Test");
        write_file(&pack, "pack.mcmeta", META);
        for (name, text) in [("a", "say a"), ("b", "say b"), ("c", "say c")] {
            write_file(
                &pack,
                &format!("data/test/functions/{name}.mcfunction"),
                &format!("{text}\n"),
            );
        }
        write_file(
            &pack,
            "data/test/tags/functions/group.json",
            r##"{"values":["test:a","#test:sub"]}"##,
        );
        write_file(
            &pack,
            "data/test/tags/functions/sub.json",
            r#"{"values":["test:b","test:c"]}"#,
        );
        write_file(
            &pack,
            "data/test/predicates/overworld.json",
            r#"{"condition":"minecraft:location_check","predicate":{"dimension":"minecraft:overworld"}}"#,
        );
        write_file(
            &pack,
            "data/test/item_modifiers/two.json",
            r#"{"function":"minecraft:set_count","count":2}"#,
        );
        write_file(&pack, "data/test/predicates/bad.json", "{ broken");

        let mut registry = DataPackRegistry::default();
        assert_eq!(registry.load_from_world_dir(&root), 1);
        assert!(registry
            .predicate("test:overworld")
            .is_some_and(|p| p.get("condition").is_some()));
        assert!(registry.item_modifier("test:two").is_some());
        assert!(registry.issues.iter().any(|i| i.contains("bad.json")));
        assert_eq!(
            registry.function_tag("test:group"),
            Some(vec![
                "test:a".to_string(),
                "test:b".to_string(),
                "test:c".to_string()
            ])
        );
        assert!(registry.function_tag("test:missing").is_none());
        assert_eq!(registry.packs[0].predicates, 1);
        assert_eq!(registry.packs[0].item_modifiers, 1);

        // Un tag planifié enfile toutes ses fonctions.
        assert!(registry.schedule_tag("test:group"));
        let queued: Vec<String> = registry
            .take_tick_commands(10);
        assert_eq!(queued, vec!["say a", "say b", "say c"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn planification_schedule_remplace_ajoute_et_efface() {
        let mut registry = DataPackRegistry::default();
        assert!(registry.schedule_event("test:fn", 10, true));
        assert!(registry.schedule_event("test:fn", 12, false)); // append
        assert_eq!(registry.scheduled_functions.len(), 2);
        // Remplacement : retire les événements de même clé.
        assert!(registry.schedule_event("test:fn", 20, true));
        assert_eq!(registry.scheduled_functions.len(), 1);
        assert_eq!(registry.scheduled_functions[0].due_tick, 20);
        // Échéances : rien avant 20, puis l'événement est retiré.
        assert!(registry.take_due_scheduled(19).is_empty());
        let due = registry.take_due_scheduled(20);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].key, "test:fn");
        assert!(registry.take_due_scheduled(100).is_empty());
        // `clear` compare la clé textuelle exacte.
        assert!(registry.schedule_event("#test:tag", 5, true));
        assert_eq!(registry.clear_scheduled("#test:tag"), 1);
        assert_eq!(registry.clear_scheduled("#test:tag"), 0);
    }

    /// Sélection `DataPacks.Enabled` : seuls les packs activés sont chargés,
    /// dans l'ordre de la liste (bas → haut : le dernier écrase le précédent),
    /// et les identifiants internes (`vanilla`, `bundle`) sont sans effet.
    #[test]
    fn chargement_filtre_par_data_packs_actifs_et_ordre() {
        let root = temp_root("selected");
        for (name, body) in [("PackA", "say A\n"), ("PackB", "say B\n")] {
            let pack = root.join("datapacks").join(name);
            write_file(&pack, "pack.mcmeta", META);
            write_file(
                &pack,
                "data/demo/functions/shared.mcfunction",
                body,
            );
        }
        let mut registry = DataPackRegistry::default();
        assert_eq!(registry.load_from_world_dir_selected(&root, &["vanilla".into()]), 0);
        assert!(registry.get_function("demo:shared").is_none());

        assert_eq!(
            registry.load_from_world_dir_selected(
                &root,
                &["vanilla".into(), "file/PackA".into()]
            ),
            1
        );
        assert_eq!(
            registry.get_function("demo:shared").unwrap().commands,
            vec!["say A"]
        );

        assert_eq!(
            registry.load_from_world_dir_selected(
                &root,
                &["file/PackA".into(), "file/PackB".into()]
            ),
            2
        );
        assert_eq!(
            registry.get_function("demo:shared").unwrap().commands,
            vec!["say B"],
            "PackB (plus prioritaire) écrase PackA"
        );
        assert_eq!(
            registry.load_from_world_dir_selected(
                &root,
                &["file/PackB".into(), "file/PackA".into()]
            ),
            2
        );
        assert_eq!(
            registry.get_function("demo:shared").unwrap().commands,
            vec!["say A"],
            "l'ordre inverse fait gagner PackA"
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
