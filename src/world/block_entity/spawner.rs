// world/block_entity/spawner.rs - Générateur de monstres (`BaseSpawner` /
// `SpawnerBlockEntity`, Minecraft 1.20.1).
//
// Portage de `BaseSpawner.serverTick` (mcp_reborn/.../level/BaseSpawner.java) :
//   · `spawnDelay` initial **20**, décrémenté d'un par tick quand un joueur
//     (non spectateur) est à ≤ `requiredPlayerRange` = **16** blocs du centre ;
//   · à 0, une **vague** : jusqu'à `spawnCount` = **4** tentatives de position
//     `(x + (rand − rand) · spawnRange + 0.5, y + nextInt(3) − 1, …)` avec
//     `spawnRange` = **4** ; puis `delay()` : `min + nextInt(max − min)` avec
//     `minSpawnDelay` = **200** et `maxSpawnDelay` = **800** (soit 10 à 40 s
//     entre deux vagues — c'est le délai Vanilla ; le « 20-40 » d'un ancien
//     brouillon de lot désignait des secondes, pas des ticks) ;
//   · `maxNearbyEntities` = **6** : une vague s'arrête si le rayon
//     `spawnRange` autour du spawner contient déjà autant d'entités du type ;
//   · entité absente (`SpawnData.id` vide) → `delay()` immédiat (spawner
//     inerte) ;
//   · `SpawnPotentials` : liste pondérée `{entity, weight}` de `SpawnData`
//     (`SimpleWeightedRandomList`). Quand elle est non vide, `delay()` (après
//     une vague réussie ou pour `spawnDelay == -1`) et l'initialisation d'une
//     vague sans `SpawnData` courant (`getOrCreateNextSpawnData`) tirent un
//     potentiel avec `nextInt(totalWeight)` puis remplacent l'entité à
//     invoquer (`SpawnData`) ; liste vide = comportement historique
//     (`entity` inchangée). Les entrées de poids nul ou négatif sont ignorées
//     au tirage ; un total nul ne remplace rien (Vanilla
//     `WeightedRandomList.getRandom` renvoie `Optional.empty()`).
//     Persistance : `block_entities.json` (`data: HashMap<String, i64>`) ajoute
//     `potentials_count` et `potential_<i>_{entity,weight}` (entité = index de
//     `MobKind::ALL`, `-1` = entrée sans id) ; une sauvegarde antérieure sans
//     ces clés se relit avec une liste vide (équivalent observable du
//     `single(nextSpawnData)` implicite de `BaseSpawner.load`). L'import NBT
//     Java lit `SpawnPotentials` (`data`/`weight` du codec, variantes
//     `Data`/`Weight` tolérées) ; l'export l'écrit. Écart mineur : un
//     `SpawnData` présent mais sans `id` valide est indistinguable de
//     l'absence de `SpawnData` (`entity: Option`), le tirage du potentiel se
//     fait donc dès l'échéance au lieu d'un `delay()` préalable.
//
// Le tick n'a **pas** accès au monde (le registre tick hors verrou de chunk) :
// `BaseSpawner` lit la position du joueur dans une case globale posée par
// l'app (`App::tick_block_entity_step` → [`set_player_position`]) et **pose**
// la vague dans l'état (`SpawnerState::pending_wave`) ; l'app la retire après
// `tick_all` (`block_entity::drain_spawner_waves`), valide `Level.noCollision`
// + le plafond d'entités proches (`App::apply_spawn_wave`, `app/containers.rs`),
// crée les mobs puis rappelle [`complete_wave`] (`spawnedAny` → `delay()`).
//
// ── Peuplement ──────────────────────────────────────────────────────────────
// `SpawnerBlockEntity.setEntityId(EntityType)` → `BaseSpawner.setEntityId` :
// le moteur expose [`set_entity`] (`SpawnerState::set_entity`) qui fixe
// l'entité d'un spawner du registre (crée l'état si le spawner généré n'a
// jamais été enregistré). Le worldgen s'en sert après avoir posé le bloc :
// - stronghold `PortalRoom` → `silverfish` (`structures/stronghold.rs`) ;
// - forteresse du Nether `MonsterThrone` → `blaze`
//   (`structures/nether_fortress.rs`) ;
// - mineshaft, couloir « araignée » → `cave_spider`
//   (`structures/mineshaft.rs`).
// Sans NBT, un spawner posé à la main naît sans entité et reste inerte
// (Vanilla : `SpawnData` vide) ; `/setblock … spawner{SpawnData:{entity:{id:…},
// …}}` crée le block entity par défaut puis charge le NBT (`BlockInput.place`
// → `BlockEntity.load`) et l'alimente via `set_entity`/`SpawnPotentials`. Le
// rendu client (`SpawnerRenderer`) est porté : l'entité affichée
// tourne au-dessus du bloc (`BaseSpawner.clientTick` : `oSpin`/`spin`,
// `getOrCreateDisplayEntity`) et deux particules `SMOKE` + `FLAME` sont
// émises par tick client à une position aléatoire du bloc quand le joueur
// est à portée (`requiredPlayerRange`) et que l'entité affichée existe.
// L'état de rotation est une table latérale (`spin_at`) mise à jour par
// l'app à 20 Hz : il ne touche pas le registre des block entities (aucune
// invalidation du snapshot de rendu). Écart documenté : le `spawnDelay`
// client distinct de Vanilla n'est pas dupliqué (le moteur n'a qu'un seul
// compteur serveur) ; la vitesse de rotation utilise ce délai courant.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::world::world::PosMap;

use crate::entity::registry::MobKind;
use crate::world::gen::rng::LegacyRandomSource;

use super::{BlockEntity, Pos};

/// Délai initial d'un `BaseSpawner` (`spawnDelay = 20`).
pub const DEFAULT_SPAWN_DELAY: i32 = 20;
/// Délai minimal entre deux vagues (`minSpawnDelay`).
pub const DEFAULT_MIN_SPAWN_DELAY: i32 = 200;
/// Délai maximal entre deux vagues (`maxSpawnDelay`).
pub const DEFAULT_MAX_SPAWN_DELAY: i32 = 800;
/// Nombre de tentatives par vague (`spawnCount`).
pub const DEFAULT_SPAWN_COUNT: i32 = 4;
/// Plafond d'entités du même type autour du spawner (`maxNearbyEntities`).
pub const DEFAULT_MAX_NEARBY_ENTITIES: i32 = 6;
/// Portée d'activation joueur (`requiredPlayerRange`).
pub const DEFAULT_REQUIRED_PLAYER_RANGE: i32 = 16;
/// Rayon de dispersion des positions tirées (`spawnRange`).
pub const DEFAULT_SPAWN_RANGE: i32 = 4;

/// Vrai si l'id de bloc est un générateur (`minecraft:spawner`).
pub fn is_spawner_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "spawner"
}

/// Id Prismarine de `minecraft:spawner` (`None` si données non chargées).
pub fn spawner_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("spawner")
}

/// Une vague émise par un spawner : positions tirées (Vanilla les tire dans
/// `serverTick`), à valider par l'app (collision + plafond d'entités).
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnWave {
    pub pos: Pos,
    pub kind: MobKind,
    /// Positions candidates `[x, y, z]` (`spawnCount` au plus).
    pub attempts: Vec<[f32; 3]>,
    /// `spawnRange` (plafond d'entités proches).
    pub spawn_range: i32,
    /// `maxNearbyEntities`.
    pub max_nearby: i32,
}

/// État d'un générateur : compteurs + entité à invoquer.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnerState {
    /// Ticks restants avant la prochaine vague (`-1` = à ré-initialiser).
    pub spawn_delay: i32,
    pub min_spawn_delay: i32,
    pub max_spawn_delay: i32,
    /// Tentatives par vague (`spawnCount`).
    pub spawn_count: i32,
    /// Plafond d'entités proches du même type (`maxNearbyEntities`).
    pub max_nearby_entities: i32,
    /// Portée d'activation joueur (`requiredPlayerRange`).
    pub required_player_range: i32,
    /// Rayon de dispersion (`spawnRange`).
    pub spawn_range: i32,
    /// `SpawnData.entity.id` : `None` = spawner sans entité (inerte).
    pub entity: Option<MobKind>,
    /// `SpawnPotentials` : liste pondérée des `SpawnData` possibles
    /// (`SimpleWeightedRandomList`). Vide = pas de remplacement de `entity`.
    pub potentials: Vec<SpawnPotential>,
    /// Vague émise en attente de validation par l'app (non persistée : la
    /// vague est retirée au même tick).
    pending_wave: Option<SpawnWave>,
}

/// Entrée de `SpawnPotentials` (`WeightedEntry.Wrapper<SpawnData>`) :
/// `{ data: { entity: { id } }, weight }`. `entity: None` représente une
/// `SpawnData` sans id exploitable (spawner inerte, comme `EntityType.by`
/// vide côté Vanilla).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnPotential {
    pub entity: Option<MobKind>,
    pub weight: i32,
}

impl SpawnPotential {
    /// Potentiel d'une entité avec son poids Vanilla (`weight >= 0`).
    pub fn new(entity: MobKind, weight: i32) -> Self {
        Self {
            entity: Some(entity),
            weight,
        }
    }
}

impl Default for SpawnerState {
    fn default() -> Self {
        Self {
            spawn_delay: DEFAULT_SPAWN_DELAY,
            min_spawn_delay: DEFAULT_MIN_SPAWN_DELAY,
            max_spawn_delay: DEFAULT_MAX_SPAWN_DELAY,
            spawn_count: DEFAULT_SPAWN_COUNT,
            max_nearby_entities: DEFAULT_MAX_NEARBY_ENTITIES,
            required_player_range: DEFAULT_REQUIRED_PLAYER_RANGE,
            spawn_range: DEFAULT_SPAWN_RANGE,
            entity: None,
            potentials: Vec::new(),
            pending_wave: None,
        }
    }
}

impl SpawnerState {
    /// `BaseSpawner.setEntityId` : fixe l'entité invoquée (écrase l'id du
    /// `SpawnData` courant sans toucher à `SpawnPotentials`).
    pub fn set_entity(&mut self, kind: MobKind) {
        self.entity = Some(kind);
    }

    /// Remplace la liste `SpawnPotentials` (sans toucher à l'entité courante
    /// `entity`, qui reste le `SpawnData` courant jusqu'au prochain `delay()`
    /// ou au prochain tirage si aucun `SpawnData` n'est défini).
    pub fn set_potentials(&mut self, potentials: Vec<SpawnPotential>) {
        self.potentials = potentials;
    }

    /// `WeightedRandomList.getRandom` + `WeightedRandom.getWeightedItem` :
    /// `nextInt(totalWeight)` puis parcours soustractif. Ne remplace `entity`
    /// que si la liste a un poids total strictement positif (total > 0 et
    /// <= i32::MAX comme `WeightedRandom.getTotalWeight`).
    fn select_potential(&mut self, rng: &mut LegacyRandomSource) {
        if self.potentials.is_empty() {
            return;
        }
        let total: i64 = self
            .potentials
            .iter()
            .filter(|p| p.weight > 0)
            .map(|p| p.weight as i64)
            .sum();
        if total <= 0 || total > i32::MAX as i64 {
            return;
        }
        let mut roll = rng.next_int_bounded(total as i32);
        for p in &self.potentials {
            if p.weight <= 0 {
                continue;
            }
            roll -= p.weight;
            if roll < 0 {
                self.entity = p.entity;
                return;
            }
        }
    }

    /// Retire la vague en attente (l'app la consomme après `tick_all`).
    pub fn take_pending_wave(&mut self) -> Option<SpawnWave> {
        self.pending_wave.take()
    }

    /// Vrai si un joueur est à portée (`EntityGetter.hasNearbyAlivePlayer` :
    /// `d² < range²` depuis le centre `(x+0.5, y+0.5, z+0.5)`).
    pub fn is_near_player(&self, pos: Pos, player: [f64; 3]) -> bool {
        let dx = player[0] - (pos.0 as f64 + 0.5);
        let dy = player[1] - (pos.1 as f64 + 0.5);
        let dz = player[2] - (pos.2 as f64 + 0.5);
        let range = self.required_player_range as f64;
        range < 0.0 || dx * dx + dy * dy + dz * dz < range * range
    }

    /// `BaseSpawner.delay` : `min + nextInt(max − min)` (ou `min` si la plage
    /// est vide), puis tirage pondéré dans `SpawnPotentials` qui remplace le
    /// `SpawnData` courant (`setNextSpawnData`) s'il y en a un. Ordre des
    /// tirages RNG Vanilla : délai d'abord, potentiel ensuite.
    pub fn delay(&mut self, rng: &mut LegacyRandomSource) {
        self.spawn_delay = if self.max_spawn_delay <= self.min_spawn_delay {
            self.min_spawn_delay
        } else {
            self.min_spawn_delay + rng.next_int_bounded(self.max_spawn_delay - self.min_spawn_delay)
        };
        self.select_potential(rng);
    }

    /// Un tick serveur (`BaseSpawner.serverTick`). Pose une [`SpawnWave`] dans
    /// l'état quand le délai est écoulé ; l'app la valide et rappelle
    /// [`complete_wave`].
    pub fn tick(&mut self, pos: Pos, player: Option<[f64; 3]>, rng: &mut LegacyRandomSource) {
        // `isNearPlayer` : sans joueur à portée, rien ne tourne (le délai est
        // gelé, comme Vanilla).
        let Some(player) = player else { return };
        if !self.is_near_player(pos, player) {
            return;
        }
        if self.spawn_delay == -1 {
            self.delay(rng);
        }
        if self.spawn_delay > 0 {
            self.spawn_delay -= 1;
            return;
        }
        // `getOrCreateNextSpawnData` : sans `SpawnData` courant (`entity`
        // absente), tirage pondéré dans `SpawnPotentials` (ou `SpawnData`
        // vide). Puis `EntityType.by(SpawnData.id)` vide → `delay()` + retour.
        if self.entity.is_none() && !self.potentials.is_empty() {
            self.select_potential(rng);
        }
        let Some(kind) = self.entity else {
            self.delay(rng);
            return;
        };
        let mut attempts = Vec::with_capacity(self.spawn_count.max(0) as usize);
        for _ in 0..self.spawn_count.max(0) {
            let x = pos.0 as f64
                + (rng.next_double() - rng.next_double()) * self.spawn_range as f64
                + 0.5;
            let y = (pos.1 + rng.next_int_bounded(3) - 1) as f64;
            let z = pos.2 as f64
                + (rng.next_double() - rng.next_double()) * self.spawn_range as f64
                + 0.5;
            attempts.push([x as f32, y as f32, z as f32]);
        }
        self.pending_wave = Some(SpawnWave {
            pos,
            kind,
            attempts,
            spawn_range: self.spawn_range,
            max_nearby: self.max_nearby_entities,
        });
    }
}

// ─────────────────────── Entité persistée (index stable) ─────────────────────
//
// `SavedBlockEntity.data` ne porte que des `i64` : l'entité est l'index de
// `MobKind::ALL` (ordre du registre des mobs, stable pour la version du monde).

/// Index stable de `kind` dans `MobKind::ALL` (`-1` si absent).
pub fn entity_index(kind: MobKind) -> i64 {
    MobKind::ALL
        .iter()
        .position(|k| *k == kind)
        .map(|i| i as i64)
        .unwrap_or(-1)
}

/// Entité depuis son index persisté (`None` si hors bornes).
pub fn entity_from_index(index: i64) -> Option<MobKind> {
    usize::try_from(index)
        .ok()
        .and_then(|i| MobKind::ALL.get(i).copied())
}

/// Écrit l'état dans `data` (`to_saved`).
///
/// Encodage des `SpawnPotentials` (clés ajoutées, compatibles avec les
/// sauvegardes antérieures qui n'ont pas ces clés → liste vide) :
///   · `potentials_count` : nombre d'entrées (0 si vide) ;
///   · `potential_<i>_entity` : index stable dans `MobKind::ALL` (`-1` =
///     entrée sans entité exploitable) ;
///   · `potential_<i>_weight` : poids Vanilla (`Weight`, >= 0).
pub fn save_data(state: &SpawnerState, data: &mut std::collections::HashMap<String, i64>) {
    data.insert("delay".to_string(), state.spawn_delay as i64);
    data.insert("min_delay".to_string(), state.min_spawn_delay as i64);
    data.insert("max_delay".to_string(), state.max_spawn_delay as i64);
    data.insert("count".to_string(), state.spawn_count as i64);
    data.insert("max_nearby".to_string(), state.max_nearby_entities as i64);
    data.insert(
        "player_range".to_string(),
        state.required_player_range as i64,
    );
    data.insert("spawn_range".to_string(), state.spawn_range as i64);
    data.insert(
        "entity".to_string(),
        state.entity.map(entity_index).unwrap_or(-1),
    );
    data.insert("potentials_count".to_string(), state.potentials.len() as i64);
    for (i, p) in state.potentials.iter().enumerate() {
        data.insert(
            format!("potential_{i}_entity"),
            p.entity.map(entity_index).unwrap_or(-1),
        );
        data.insert(format!("potential_{i}_weight"), p.weight as i64);
    }
}

/// Relit l'état depuis `data` (`from_saved`), défauts Vanilla si absents.
pub fn load_data(data: &std::collections::HashMap<String, i64>) -> SpawnerState {
    let d = SpawnerState::default();
    let get = |key: &str, default: i64| data.get(key).copied().unwrap_or(default);
    // Sauvegardes antérieures (sans `potentials_count`) ou corrompues : liste
    // vide = comportement historique (identité de `entity`). Borne la boucle
    // de lecture pour un fichier aberrant.
    let count = data
        .get("potentials_count")
        .copied()
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0)
        .min(4096);
    let mut potentials = Vec::with_capacity(count);
    for i in 0..count {
        let entity_key = format!("potential_{i}_entity");
        let weight_key = format!("potential_{i}_weight");
        // Entrée absente (fichier tronqué) : ignorée.
        if !data.contains_key(&entity_key) || !data.contains_key(&weight_key) {
            continue;
        }
        let weight = data[&weight_key].clamp(0, i32::MAX as i64) as i32;
        potentials.push(SpawnPotential {
            entity: entity_from_index(data[&entity_key]),
            weight,
        });
    }
    SpawnerState {
        spawn_delay: get("delay", d.spawn_delay as i64) as i32,
        min_spawn_delay: get("min_delay", d.min_spawn_delay as i64) as i32,
        max_spawn_delay: get("max_delay", d.max_spawn_delay as i64) as i32,
        spawn_count: get("count", d.spawn_count as i64) as i32,
        max_nearby_entities: get("max_nearby", d.max_nearby_entities as i64) as i32,
        required_player_range: get("player_range", d.required_player_range as i64) as i32,
        spawn_range: get("spawn_range", d.spawn_range as i64) as i32,
        entity: entity_from_index(get("entity", -1)),
        potentials,
        pending_wave: None,
    }
}

/// `BaseSpawner.load` : décode un générateur depuis un compound NBT
/// (`SpawnerBlockEntity` ou `MinecartSpawner` — même format `BaseSpawner`).
/// Les types d'entité inconnus du moteur restent `None` sans fausser les
/// poids des autres potentiels.
pub fn from_anvil_tag(tag: &mc_anvil::nbt::Tag) -> SpawnerState {
    use crate::entity::registry::MobKind;
    let int = |key: &str, default: i32| -> i32 {
        tag.get(key)
            .and_then(|t| {
                t.as_i32()
                    .or_else(|| t.as_i16().map(i32::from))
                    .or_else(|| t.as_i8().map(i32::from))
                    .or_else(|| t.as_i64().and_then(|v| i32::try_from(v).ok()))
            })
            .unwrap_or(default)
    };
    let spawn_data_entity = |spawn_data: &mc_anvil::nbt::Tag| -> Option<MobKind> {
        spawn_data
            .get("entity")
            .and_then(|e| e.get("id"))
            .and_then(|id| id.as_str())
            .and_then(MobKind::from_name)
    };
    let entity = tag.get("SpawnData").and_then(spawn_data_entity);
    let potentials = tag
        .get("SpawnPotentials")
        .and_then(|t| t.as_list())
        .map(|items| {
            items
                .iter()
                .take(4096)
                .filter_map(|item| {
                    let data = item.get("data").or_else(|| item.get("Data"))?;
                    let weight = item
                        .get("weight")
                        .or_else(|| item.get("Weight"))
                        .and_then(|w| {
                            w.as_i32()
                                .or_else(|| w.as_i16().map(i32::from))
                                .or_else(|| w.as_i8().map(i32::from))
                        })
                        .unwrap_or(1)
                        .max(0);
                    Some(SpawnPotential {
                        entity: spawn_data_entity(data),
                        weight,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    SpawnerState {
        spawn_delay: int("Delay", DEFAULT_SPAWN_DELAY),
        min_spawn_delay: int("MinSpawnDelay", DEFAULT_MIN_SPAWN_DELAY),
        max_spawn_delay: int("MaxSpawnDelay", DEFAULT_MAX_SPAWN_DELAY),
        spawn_count: int("SpawnCount", DEFAULT_SPAWN_COUNT),
        max_nearby_entities: int("MaxNearbyEntities", DEFAULT_MAX_NEARBY_ENTITIES),
        required_player_range: int("RequiredPlayerRange", DEFAULT_REQUIRED_PLAYER_RANGE),
        spawn_range: int("SpawnRange", DEFAULT_SPAWN_RANGE),
        entity,
        potentials,
        pending_wave: None,
    }
}

/// `BaseSpawner.save` : encode l'état dans un compound NBT existant (bloc
/// `mob_spawner` ou `MinecartSpawner`). `SpawnPotentials` est toujours écrit
/// (liste vide autorisée), `SpawnData` seulement si une entité est définie.
pub fn write_anvil_tag(tag: &mut mc_anvil::nbt::Tag, state: &SpawnerState) {
    use mc_anvil::nbt::Tag;
    let mob_id = |kind: MobKind| -> Tag {
        Tag::String(format!("minecraft:{}", kind.path()))
    };
    if let Some(entity) = state.entity {
        tag.set(
            "SpawnData",
            Tag::Compound(vec![(
                "entity".to_string(),
                Tag::Compound(vec![("id".to_string(), mob_id(entity))]),
            )]),
        );
    } else {
        tag.remove("SpawnData");
    }
    for (key, value) in [
        ("Delay", state.spawn_delay),
        ("MinSpawnDelay", state.min_spawn_delay),
        ("MaxSpawnDelay", state.max_spawn_delay),
        ("SpawnCount", state.spawn_count),
        ("MaxNearbyEntities", state.max_nearby_entities),
        ("RequiredPlayerRange", state.required_player_range),
        ("SpawnRange", state.spawn_range),
    ] {
        tag.set(key, Tag::Short(value.clamp(i16::MIN as i32, i16::MAX as i32) as i16));
    }
    let items = state
        .potentials
        .iter()
        .map(|p| {
            let entity = match p.entity {
                Some(kind) => Tag::Compound(vec![("id".to_string(), mob_id(kind))]),
                None => Tag::Compound(Vec::new()),
            };
            Tag::Compound(vec![
                ("weight".to_string(), Tag::Int(p.weight)),
                (
                    "data".to_string(),
                    Tag::Compound(vec![("entity".to_string(), entity)]),
                ),
            ])
        })
        .collect();
    tag.set(
        "SpawnPotentials",
        Tag::List {
            elem_type: 10,
            items,
        },
    );
}

// ───────────────────────── Contexte d'exécution (app) ────────────────────────

fn player_pos() -> &'static Mutex<Option<[f64; 3]>> {
    static PLAYER: OnceLock<Mutex<Option<[f64; 3]>>> = OnceLock::new();
    PLAYER.get_or_init(|| Mutex::new(None))
}

fn rng() -> &'static Mutex<LegacyRandomSource> {
    static RNG: OnceLock<Mutex<LegacyRandomSource>> = OnceLock::new();
    RNG.get_or_init(|| Mutex::new(LegacyRandomSource::new(0x1234_5678_9ABC_DEF0u64 as i64)))
}

/// Position du joueur la plus proche (ou `None`), posée par l'app avant
/// `tick_all` (`Level.hasNearbyAlivePlayer` côté Vanilla).
pub fn set_player_position(pos: Option<[f64; 3]>) {
    if let Ok(mut guard) = player_pos().lock() {
        *guard = pos;
    }
}

/// Position du joueur du dernier tick (`None` = aucun joueur : spawners gelés).
pub fn player_position() -> Option<[f64; 3]> {
    player_pos().lock().ok().and_then(|guard| *guard)
}

/// Exécute `f` avec l'aléa des spawners (`Level.random` côté Vanilla).
pub fn with_rng<R>(f: impl FnOnce(&mut LegacyRandomSource) -> R) -> R {
    let mut guard = rng().lock().unwrap_or_else(|p| p.into_inner());
    f(&mut guard)
}

/// Réinitialise l'aléa des spawners (tests / changement de monde).
pub fn reset_rng(seed: i64) {
    if let Ok(mut guard) = rng().lock() {
        *guard = LegacyRandomSource::new(seed);
    }
}

// ────────────────────────── Rendu client (`SpawnerRenderer`) ─────────────────

/// État de rotation client d'un spawner (`BaseSpawner.spin`/`oSpin`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct ClientSpin {
    spin: f64,
    o_spin: f64,
}

fn client_spins() -> &'static Mutex<PosMap<ClientSpin>> {
    static SPINS: OnceLock<Mutex<PosMap<ClientSpin>>> = OnceLock::new();
    SPINS.get_or_init(|| Mutex::new(PosMap::default()))
}

/// Oublie la rotation cliente d'une position (retrait du block entity).
pub fn remove_client_spin(pos: Pos) {
    if let Ok(mut map) = client_spins().lock() {
        map.remove(&pos);
    }
}

/// Vide toute la table de rotation cliente (changement de monde/registre).
pub fn clear_client_spins() {
    if let Ok(mut map) = client_spins().lock() {
        map.clear();
    }
}

/// Un tick client des spawners (`BaseSpawner.clientTick`, 20 Hz) :
///   - met à jour `oSpin`/`spin` pour chaque spawner enregistré
///     (`isNearPlayer(requiredPlayerRange)` et `displayEntity != null`, soit
///     `state.entity.is_some()` ici) : hors portée ou sans entité `oSpin =
///     spin` (aucune avance), sinon `spin += 1000 / (spawnDelay + 200)` modulo
///     360 (division en `f32` comme Java, stockage en `f64`) ;
///   - élague les entrées disparues du registre ;
///   - retourne les positions des spawners actifs (ceux pour lesquels
///     `clientTick` émet `SMOKE` puis `FLAME` à une position aléatoire du
///     bloc : l'app consomme cette liste pour ses particules visuelles).
pub fn client_tick_all(player: Option<[f64; 3]>) -> Vec<Pos> {
    let positions = super::positions_of(super::BlockEntityKind::Spawner);
    let mut active = Vec::new();
    let Ok(mut map) = client_spins().lock() else {
        return active;
    };
    if map.len() > positions.len() {
        map.retain(|pos, _| positions.contains(pos));
    }
    for pos in positions {
        let Some(super::BlockEntity::Spawner(state)) = super::get(pos) else {
            map.remove(&pos);
            continue;
        };
        let entry = map.entry(pos).or_default();
        let near = player.map_or(false, |p| state.is_near_player(pos, p));
        if !near {
            entry.o_spin = entry.spin;
            continue;
        }
        if state.entity.is_some() {
            let rate = (1000.0f32 / (state.spawn_delay as f32 + 200.0f32)) as f64;
            entry.o_spin = entry.spin;
            entry.spin = (entry.spin + rate) % 360.0;
            active.push(pos);
        }
    }
    active
}

/// Rotation interpolée d'un spawner en degrés (`Mth.lerp(partial, oSpin,
/// spin) * 10.0F`, utilisée comme lacet Y par `SpawnerRenderer.render`).
/// `None` si le spawner n'a pas encore d'état client.
pub fn spin_degrees_at(pos: Pos, partial: f32) -> Option<f32> {
    let map = client_spins().lock().ok()?;
    let spin = map.get(&pos)?;
    let a = partial.clamp(0.0, 1.0) as f64;
    let lerp = spin.o_spin + (spin.spin - spin.o_spin) * a;
    Some((lerp * 10.0) as f32)
}

/// Fin de vague (`serverTick` : `if (flag) delay(...)`) : si au moins un mob a
/// été créé, le spawner reprend son délai ; sinon il retentera au prochain tick
/// (`spawnDelay` reste 0).
pub fn complete_wave(pos: Pos, spawned_any: bool) {
    super::with_entity_mut(pos, |be| {
        if let BlockEntity::Spawner(s) = be {
            if s.spawn_delay == 0 && spawned_any {
                with_rng(|rng| s.delay(rng));
            }
        }
    });
}

/// Fixe l'entité d'un spawner du registre (`SpawnerBlockEntity.setEntityId`) :
/// crée l'état par défaut si le spawner généré n'est pas encore enregistré.
/// `false` si un autre type de block entity occupe la position.
pub fn set_entity(pos: Pos, kind: MobKind) -> bool {
    if let Some(done) = super::with_entity_mut(pos, |be| match be {
        BlockEntity::Spawner(s) => {
            s.set_entity(kind);
            true
        }
        _ => false,
    }) {
        return done;
    }
    // Aucun état enregistré : spawner de structure jamais ouvert — on le crée.
    if super::get(pos).is_none() {
        let mut state = SpawnerState::default();
        state.set_entity(kind);
        super::store(pos, BlockEntity::Spawner(state));
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng() -> LegacyRandomSource {
        LegacyRandomSource::new(42)
    }

    fn near(pos: Pos) -> Option<[f64; 3]> {
        Some([pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5])
    }

    /// Délai initial 20 : la vague part au 21e tick (Vanilla `spawnDelay`),
    /// puis `delay()` borne à `[200, 799]` (10 à 40 s).
    #[test]
    fn cadence_20_ticks_then_min_max_delay() {
        let pos = (1000, 64, 1000);
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::Zombie);
        let mut rng = rng();
        for _ in 0..20 {
            state.tick(pos, near(pos), &mut rng);
        }
        assert_eq!(state.spawn_delay, 0, "20 ticks décrémentés");
        assert!(state.pending_wave.is_none(), "pas de vague avant le délai");
        state.tick(pos, near(pos), &mut rng);
        let wave = state.take_pending_wave().expect("vague au délai écoulé");
        assert_eq!(wave.pos, pos);
        assert_eq!(wave.kind, MobKind::Zombie);
        assert_eq!(wave.attempts.len(), 4, "spawnCount = 4");
        for p in &wave.attempts {
            assert!(
                (p[0] - (pos.0 as f32 + 0.5)).abs() <= 4.0,
                "position dans spawnRange = 4"
            );
            assert!((p[1] - pos.1 as f32).abs() <= 1.0, "y + nextInt(3) − 1");
            assert!((p[2] - (pos.2 as f32 + 0.5)).abs() <= 4.0);
        }
        // Enregistré, `complete_wave(true)` applique `delay()` (200..800).
        crate::world::block_entity::store(pos, BlockEntity::Spawner(state));
        complete_wave(pos, true);
        let mut state = match crate::world::block_entity::take(pos) {
            Some(BlockEntity::Spawner(s)) => s,
            other => panic!("spawner attendu, obtenu {other:?}"),
        };
        assert!(
            (DEFAULT_MIN_SPAWN_DELAY..DEFAULT_MAX_SPAWN_DELAY).contains(&state.spawn_delay),
            "delay = 200..800 ({})",
            state.spawn_delay
        );
        // Sans succès, le spawner retente au tick suivant (délai 0 conservé).
        state.spawn_delay = 0;
        crate::world::block_entity::store(pos, BlockEntity::Spawner(state));
        complete_wave(pos, false);
        let state = match crate::world::block_entity::take(pos) {
            Some(BlockEntity::Spawner(s)) => s,
            other => panic!("spawner attendu, obtenu {other:?}"),
        };
        assert_eq!(state.spawn_delay, 0, "aucun mob : pas de délai");
    }

    /// Activation : au-delà de `requiredPlayerRange` = 16, le délai est gelé et
    /// aucune vague ne part.
    #[test]
    fn activation_distance_16_blocks() {
        let pos = (1100, 64, 1100);
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::Zombie);
        let mut rng = rng();
        let far = Some([pos.0 as f64 + 17.0, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]);
        for _ in 0..60 {
            state.tick(pos, far, &mut rng);
        }
        assert_eq!(
            state.spawn_delay, DEFAULT_SPAWN_DELAY,
            "délai gelé hors portée"
        );
        assert!(state.pending_wave.is_none());
        // À 16 blocs du **centre** pile : `d² < range²` est faux (strict) →
        // toujours gelé (le joueur est à `pos.x + 16.5`).
        let edge = Some([pos.0 as f64 + 16.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]);
        state.tick(pos, edge, &mut rng);
        assert_eq!(state.spawn_delay, DEFAULT_SPAWN_DELAY);
        // À 15.5 blocs : activé (le délai décrémente).
        let inside = Some([pos.0 as f64 + 16.0, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]);
        state.tick(pos, inside, &mut rng);
        assert_eq!(
            state.spawn_delay,
            DEFAULT_SPAWN_DELAY - 1,
            "activé à 15,5 blocs"
        );
        // Sans joueur : gelé aussi.
        state.tick(pos, None, &mut rng);
        assert_eq!(state.spawn_delay, DEFAULT_SPAWN_DELAY - 1);
        assert!(state.is_near_player(pos, near(pos).unwrap()));
    }

    /// Sans entité, le spawner est **inerte** : il consomme un délai à chaque
    /// échéance (comme `EntityType.by` vide).
    #[test]
    fn spawner_without_entity_delays_and_never_spawns() {
        let pos = (1200, 64, 1200);
        let mut state = SpawnerState::default();
        state.spawn_delay = 0;
        let mut rng = rng();
        state.tick(pos, near(pos), &mut rng);
        assert!(state.pending_wave.is_none(), "aucune vague");
        assert!((DEFAULT_MIN_SPAWN_DELAY..DEFAULT_MAX_SPAWN_DELAY).contains(&state.spawn_delay));
    }

    /// `setEntityId` + persistance : l'entité (ex. `cave_spider` du mineshaft)
    /// survit à l'aller-retour `data`.
    #[test]
    fn entity_round_trip_and_cave_spider_example() {
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::CaveSpider);
        assert_eq!(state.entity, Some(MobKind::CaveSpider));
        assert_eq!(
            entity_from_index(entity_index(MobKind::CaveSpider)),
            Some(MobKind::CaveSpider)
        );
        assert_eq!(entity_from_index(-1), None);
        assert_eq!(entity_from_index(1000), None);

        let mut data = std::collections::HashMap::new();
        save_data(&state, &mut data);
        let back = load_data(&data);
        assert_eq!(back, state, "entité + compteurs conservés");

        // `data` d'une version inconnue (index orphelin) : entité ignorée.
        data.insert("entity".to_string(), 1000);
        assert_eq!(load_data(&data).entity, None);
        // Défauts Vanilla quand `data` est vide.
        assert_eq!(
            load_data(&std::collections::HashMap::new()),
            SpawnerState::default()
        );
    }

    /// `spawnDelay == -1` (donnée sauvegardée) → `delay()` immédiat.
    #[test]
    fn minus_one_delay_is_reinitialized() {
        let pos = (1300, 64, 1300);
        let mut state = SpawnerState::default();
        state.spawn_delay = -1;
        let mut rng = rng();
        state.tick(pos, near(pos), &mut rng);
        assert!(
            (DEFAULT_MIN_SPAWN_DELAY..DEFAULT_MAX_SPAWN_DELAY).contains(&state.spawn_delay),
            "-1 → délai tiré"
        );
    }

    /// Liste `SpawnPotentials` vide : comportement historique inchangé —
    /// `delay()` ne remplace jamais l'entité courante.
    #[test]
    fn empty_potentials_keep_entity_unchanged() {
        let pos = (1400, 64, 1400);
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::Zombie);
        assert!(state.potentials.is_empty());
        let mut rng = rng();
        for _ in 0..20 {
            state.delay(&mut rng);
            assert_eq!(state.entity, Some(MobKind::Zombie), "entité conservée");
        }
        // Vague suivante : toujours le zombie configuré.
        state.spawn_delay = 0;
        for _ in 0..20 {
            state.tick(pos, near(pos), &mut rng);
        }
        state.tick(pos, near(pos), &mut rng);
        let wave = state.take_pending_wave().expect("vague");
        assert_eq!(wave.kind, MobKind::Zombie);
    }

    /// `set_potentials` n'altère pas le `SpawnData` courant (`entity`) ;
    /// `set_entity` n'altère pas la liste des potentiels.
    #[test]
    fn set_entity_and_set_potentials_are_independent() {
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::CaveSpider);
        state.set_potentials(vec![SpawnPotential::new(MobKind::Zombie, 2)]);
        assert_eq!(state.entity, Some(MobKind::CaveSpider));
        assert_eq!(
            state.potentials,
            vec![SpawnPotential {
                entity: Some(MobKind::Zombie),
                weight: 2
            }]
        );
        state.set_entity(MobKind::Blaze);
        assert_eq!(state.entity, Some(MobKind::Blaze));
        assert_eq!(state.potentials.len(), 1, "set_entity ne touche pas la liste");
        state.set_potentials(Vec::new());
        assert_eq!(state.entity, Some(MobKind::Blaze));
    }

    /// Tirage pondéré déterministe quand aucun `SpawnData` courant n'existe
    /// (`getOrCreateNextSpawnData`) : poids 0 exclus, poids > 0 choisis selon
    /// `nextInt(totalWeight)` exactement comme `WeightedRandom.getWeightedItem`.
    #[test]
    fn weighted_potential_selected_for_wave() {
        let pos = (1500, 64, 1500);
        let near_pos = near(pos);

        // Poids nul : jamais choisi (total = 1 → seul Skeleton possible).
        let mut state = SpawnerState::default();
        state.set_potentials(vec![
            SpawnPotential::new(MobKind::Zombie, 0),
            SpawnPotential::new(MobKind::Skeleton, 1),
        ]);
        state.spawn_delay = 0;
        let mut rng = rng();
        state.tick(pos, near_pos, &mut rng);
        let wave = state.take_pending_wave().expect("vague");
        assert_eq!(wave.kind, MobKind::Skeleton, "poids 0 ignoré");
        assert_eq!(state.entity, Some(MobKind::Skeleton), "spawnData remplacé");

        // Poids positifs : le kind émis correspond au tirage exact du RNG.
        let mut state = SpawnerState::default();
        state.set_potentials(vec![
            SpawnPotential::new(MobKind::Zombie, 1),
            SpawnPotential::new(MobKind::Skeleton, 3),
        ]);
        state.spawn_delay = 0;
        let mut rng = LegacyRandomSource::new(42);
        let mut control = rng.clone();
        let roll = control.next_int_bounded(4);
        let expected = if roll < 1 {
            MobKind::Zombie
        } else {
            MobKind::Skeleton
        };
        state.tick(pos, near_pos, &mut rng);
        let wave = state.take_pending_wave().expect("vague");
        assert_eq!(wave.kind, expected, "roll={roll}");
        assert_eq!(state.entity, Some(expected));

        // Toutes les entrées à poids nul : total 0 → aucun remplacement,
        // comportement inerte (`EntityType.by` vide → delay).
        let mut state = SpawnerState::default();
        state.set_potentials(vec![
            SpawnPotential::new(MobKind::Zombie, 0),
            SpawnPotential::new(MobKind::Skeleton, 0),
        ]);
        state.spawn_delay = 0;
        let mut rng = self::rng();
        state.tick(pos, near_pos, &mut rng);
        assert!(state.take_pending_wave().is_none(), "spawner inerte");
        assert_eq!(state.entity, None);
    }

    /// `delay()` tire d'abord le délai puis remplace `entity` par un
    /// potentiel (`BaseSpawner.delay` → `setNextSpawnData`), y compris pour
    /// `spawnDelay == -1` au tick suivant.
    #[test]
    fn delay_selects_weighted_potential_and_replaces_entity() {
        let pos = (1600, 64, 1600);
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::Silverfish);
        state.set_potentials(vec![
            SpawnPotential::new(MobKind::Zombie, 1),
            SpawnPotential::new(MobKind::Skeleton, 1),
        ]);
        let mut rng = LegacyRandomSource::new(7);
        let mut control = rng.clone();
        let expected_delay = DEFAULT_MIN_SPAWN_DELAY
            + control.next_int_bounded(DEFAULT_MAX_SPAWN_DELAY - DEFAULT_MIN_SPAWN_DELAY);
        let expected_kind = if control.next_int_bounded(2) < 1 {
            MobKind::Zombie
        } else {
            MobKind::Skeleton
        };
        state.delay(&mut rng);
        assert_eq!(state.spawn_delay, expected_delay);
        assert_eq!(
            state.entity,
            Some(expected_kind),
            "potentiel choisi après le délai"
        );
        assert_ne!(state.entity, Some(MobKind::Silverfish));

        // `spawn_delay == -1` → `delay()` (donc tirage du potentiel) dès le
        // premier tick actif, sans vague immédiate.
        state.spawn_delay = -1;
        let mut rng = LegacyRandomSource::new(99);
        state.tick(pos, near(pos), &mut rng);
        assert!(state.take_pending_wave().is_none());
        assert!(
            (DEFAULT_MIN_SPAWN_DELAY..DEFAULT_MAX_SPAWN_DELAY).contains(&state.spawn_delay),
            "-1 → délai tiré"
        );
        assert!(matches!(
            state.entity,
            Some(MobKind::Zombie) | Some(MobKind::Skeleton)
        ));
    }

    /// Persistance : `potentials` (plusieurs entrées, entrée sans entité)
    /// survivent à `save_data` → `load_data`, et une sauvegarde antérieure
    /// sans clés `potential*` reste compatible (liste vide, entité conservée).
    #[test]
    fn potentials_round_trip_and_legacy_save_compatibility() {
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::CaveSpider);
        state.set_potentials(vec![
            SpawnPotential::new(MobKind::Zombie, 3),
            SpawnPotential {
                entity: None,
                weight: 1,
            },
            SpawnPotential::new(MobKind::Skeleton, 2),
        ]);
        let mut data = std::collections::HashMap::new();
        save_data(&state, &mut data);
        assert_eq!(data.get("potentials_count"), Some(&3));
        assert_eq!(
            data.get("potential_0_entity"),
            Some(&entity_index(MobKind::Zombie))
        );
        assert_eq!(data.get("potential_0_weight"), Some(&3));
        assert_eq!(data.get("potential_1_entity"), Some(&-1));
        assert_eq!(load_data(&data), state, "potentiels conservés");

        // Ancienne sauvegarde : uniquement les clés historiques.
        let mut legacy = std::collections::HashMap::new();
        legacy.insert("delay".to_string(), 17);
        legacy.insert("entity".to_string(), entity_index(MobKind::CaveSpider));
        let back = load_data(&legacy);
        assert_eq!(back.spawn_delay, 17);
        assert_eq!(back.entity, Some(MobKind::CaveSpider));
        assert!(back.potentials.is_empty(), "pas de potentiels inventés");

        // Index de potentiel orphelin → entrée sans entité, jamais de panique.
        let mut orphan = data.clone();
        orphan.insert("potential_2_entity".to_string(), 100_000);
        assert_eq!(load_data(&orphan).potentials[2].entity, None);
    }
    /// `BaseSpawner.clientTick` (rotation cliente) : avance seulement à portée
    /// du joueur et quand l'entité affichée existe, au rythme
    /// `1000 / (spawnDelay + 200)` degrés/tick, avec interpolation
    /// `oSpin → spin` sur `partialTick`.
    #[test]
    fn client_spin_avance_a_portee_et_s_interpole() {
        let pos = (1700, 64, 1700);
        remove_client_spin(pos);
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::Zombie);
        state.spawn_delay = 20;
        crate::world::block_entity::store(pos, BlockEntity::Spawner(state));
        let near = Some([pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]);
        let far = Some([pos.0 as f64 + 17.0, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]);

        // Sans joueur : aucune avance, `spin_degrees_at` inégal à 0 seulement
        // après création de l'entrée (valeur initiale 0).
        assert!(!client_tick_all(None).contains(&pos));
        assert_eq!(spin_degrees_at(pos, 0.0), Some(0.0));

        // À portée : actif, avance de `1000 / 220` degrés (stockés ×10).
        let active = client_tick_all(near);
        assert!(active.contains(&pos), "spawner actif listé pour les particules");
        let expected = ((1000.0f32 / 220.0f32) as f64 * 10.0) as f32;
        // `Mth.lerp(partial, oSpin, spin)` : à partial 0 on voit l'ancienne
        // valeur `oSpin` (0), à 1 la nouvelle (`spin`).
        assert!(spin_degrees_at(pos, 0.0).unwrap().abs() < 1e-3);
        let mid = spin_degrees_at(pos, 0.5).unwrap();
        assert!((mid - expected / 2.0).abs() < 1e-3, "interpolation oSpin→spin");
        let end = spin_degrees_at(pos, 1.0).unwrap();
        assert!((end - expected).abs() < 1e-3, "end={end} expected={expected}");

        // Deuxième tick : cumul à 2×.
        assert!(client_tick_all(near).contains(&pos));
        assert!((spin_degrees_at(pos, 1.0).unwrap() - 2.0 * expected).abs() < 1e-3);

        // Hors portée : `oSpin = spin`, plus listé, la valeur ne bouge plus.
        assert!(!client_tick_all(far).contains(&pos));
        assert!((spin_degrees_at(pos, 0.0).unwrap() - 2.0 * expected).abs() < 1e-3);
        assert!((spin_degrees_at(pos, 0.5).unwrap() - 2.0 * expected).abs() < 1e-3);

        // Modulo 360 : 359,9° + 5° (délai 0 → 1000/200 = 5) → 4,9°.
        crate::world::block_entity::forget(pos);
        remove_client_spin(pos);
        let mut state = SpawnerState::default();
        state.set_entity(MobKind::Zombie);
        state.spawn_delay = 0;
        crate::world::block_entity::store(pos, BlockEntity::Spawner(state));
        client_spins()
            .lock()
            .unwrap()
            .insert(pos, ClientSpin { spin: 359.9, o_spin: 359.9 });
        assert!(client_tick_all(near).contains(&pos));
        let wrapped = spin_degrees_at(pos, 1.0).unwrap();
        assert!((wrapped - 49.0).abs() < 1e-3, "359,9 + 5 → 4,9 × 10 = 49° ({wrapped})");

        // Sans entité affichée : jamais listé ni avancé même à portée.
        crate::world::block_entity::forget(pos);
        remove_client_spin(pos);
        let state = SpawnerState::default();
        crate::world::block_entity::store(pos, BlockEntity::Spawner(state));
        assert!(!client_tick_all(near).contains(&pos));
        assert_eq!(spin_degrees_at(pos, 0.0), Some(0.0));

        crate::world::block_entity::forget(pos);
        remove_client_spin(pos);
    }

}
