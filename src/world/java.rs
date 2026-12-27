//! Import **lecture seule** d'un monde Java 1.20.1 (Anvil).
//!
//! Le monde est la source de vérité : les chunks `full` sont lus depuis les
//! régions `.mca` et convertis en chunks moteur ; les chunks absents ou
//! partiels des **dimensions Vanilla** sont générés par le worldgen du moteur
//! (même graine). Une **dimension custom** (`dimensions/<ns>/<path>/`) est
//! importée uniquement : ses chunks absents restent vides, aucun terrain n'est
//! généré. Aucune écriture n'est faite dans le monde Java.
//!
//! Ce module ne s'occupe que du **format** : entités, block entities et
//! playerdata restent à importer dans une étape ultérieure. Les blocs, la
//! lumière et les métadonnées de niveau (graine, mode, position) sont couverts.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cgmath::Point3;

use mc_anvil::nbt::{self, Tag};
use mc_anvil::region::{self, RegionFile};

use crate::minecraft_data::ItemMeta;
use crate::world::chunk::{Chunk, BLOCK_AIR, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::dimension_key::DimensionKey;
use crate::world::gen::dimension::Dimension;
use crate::world::java_block_entities::{parse_block_entity, JavaBlockEntity};
use crate::world::java_chunk::{JavaChunkData, JavaChunkSource};
use crate::world::java_player::{self, JavaPlayerState};
use crate::world::java_state::state_from_anvil;

/// Nombre de voxels d'un chunk moteur (16×384×16).
const VOXELS: usize = CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z;

/// `DataVersion` de Minecraft Java 1.20.1.
pub const JAVA_DATA_VERSION: i32 = 3465;

/// Métadonnées utiles de `level.dat`.
#[derive(Clone, Debug)]
pub struct JavaLevel {
    pub name: String,
    pub seed: i64,
    pub data_version: i32,
    pub game_mode: u8,
    pub difficulty: u8,
    pub allow_commands: bool,
    /// Secondes depuis l'epoch (Vanilla stocke des millisecondes).
    pub last_played: u64,
    /// Position du joueur en coordonnées **moteur** (`y = y_monde + 64`).
    pub player_pos: Option<Point3<f32>>,
    pub player_dimension: Option<String>,
    /// Spawn du monde en coordonnées **monde** (`SpawnX/Y/Z`), y monde.
    pub spawn: Option<(i32, i32, i32)>,
    /// Index [`crate::saves::WORLD_TYPES`] (`flat` = 1).
    pub world_type: usize,
}

/// Entité Java convertible en entité moteur (whitelist M2).
#[derive(Clone, Debug)]
pub struct JavaEntity {
    /// `minecraft:zombie`, `minecraft:item`…
    pub id: String,
    /// Position **moteur** (`y = y_monde + 64`).
    pub pos: Point3<f32>,
    pub health: Option<f32>,
    /// Pour `minecraft:item` : `(id d'item, count)`.
    pub item: Option<(String, u32)>,
    /// Métadonnées de la pile (`Item.tag`) pour `minecraft:item` : le NBT brut
    /// reste la source de vérité (champs inconnus préservés).
    pub item_meta: Option<ItemMeta>,
    /// UUID Java (`UUID` IntArray) si présent.
    pub uuid: Option<[i32; 4]>,
    /// Compound NBT brut de l'entité (préserve équipement, brain, etc.).
    pub raw: Tag,
}

/// Description en lecture seule d'une dimension Java et de ses dossiers.
///
/// Les trois dimensions Vanilla pointent vers l'emplacement historique
/// (`region/`, `DIM-1/`, `DIM1/`) ; les dimensions custom déclarées dans un
/// datapack vivent sous `dimensions/<namespace>/<path>/`.
#[derive(Clone, Debug, PartialEq)]
pub struct JavaDimensionInfo {
    /// `minecraft:overworld`, `minecraft:the_nether`, `minecraft:the_end`
    /// ou `namespace:path`.
    pub key: String,
    pub region_dir: PathBuf,
    pub entity_dir: PathBuf,
    pub data_dir: PathBuf,
    pub poi_dir: PathBuf,
    /// `true` uniquement pour les trois dimensions Vanilla.
    pub builtin: bool,
    /// `DimensionType` best-effort (bornes de stockage validées).
    pub dimension_type: JavaDimensionType,
}

/// Paramètres utiles d'un `DimensionType` Java 1.20.1.
///
/// Le moteur ne génère **jamais** de terrain dans une dimension custom : ce
/// type sert à clipper le spawn et à valider que le stockage tient dans le
/// chunk moteur (`min_y..min_y+height` ⊆ `-64..320`). Les autres champs sont
/// conservés pour les effets/rendu, best-effort.
#[derive(Clone, Debug, PartialEq)]
pub struct JavaDimensionType {
    /// `min_y` du `DimensionType` (coordonnées monde).
    pub min_y: i32,
    /// `height` du `DimensionType`.
    pub height: i32,
    pub coordinate_scale: f64,
    pub ultrawarm: bool,
    pub skylight: bool,
    /// `effects` (`minecraft:overworld`, `minecraft:the_nether`,
    /// `minecraft:the_end`).
    pub effects: String,
}

impl Default for JavaDimensionType {
    fn default() -> Self {
        Self::builtin(Dimension::Overworld)
    }
}

impl JavaDimensionType {
    /// Type Vanilla d'un profil de dimension.
    pub fn builtin(dimension: Dimension) -> Self {
        match dimension {
            Dimension::Overworld => Self {
                min_y: -64,
                height: 384,
                coordinate_scale: 1.0,
                ultrawarm: false,
                skylight: true,
                effects: "minecraft:overworld".to_string(),
            },
            Dimension::Nether => Self {
                // `min_y 0`, `height 256` (`logical_height` 128 : le bruit
                // n'en remplit que la moitié, mais le stockage Java fait 256).
                min_y: 0,
                height: 256,
                coordinate_scale: 8.0,
                ultrawarm: true,
                skylight: false,
                effects: "minecraft:the_nether".to_string(),
            },
            Dimension::End => Self {
                min_y: 0,
                height: 256,
                coordinate_scale: 1.0,
                ultrawarm: false,
                skylight: false,
                effects: "minecraft:the_end".to_string(),
            },
        }
    }

    /// Le stockage Java tient-il entièrement dans le chunk moteur
    /// (`-64..320`) ? Une dimension hors bornes est refusée à l'import.
    pub fn storage_supported(&self) -> bool {
        self.height > 0
            && self.min_y >= -64
            && self
                .min_y
                .checked_add(self.height)
                .map(|top| top <= 320)
                .unwrap_or(false)
    }

    /// Applique les champs présents d'un compound `type` inline.
    fn apply_nbt(&mut self, tag: &Tag) {
        if let Some(value) = tag.get("min_y").and_then(tag_i32) {
            self.min_y = value;
        }
        if let Some(value) = tag.get("height").and_then(tag_i32) {
            self.height = value;
        }
        if let Some(value) = tag.get("coordinate_scale").and_then(tag_f64) {
            self.coordinate_scale = value;
        }
        if let Some(value) = tag.get("ultrawarm") {
            self.ultrawarm = tag_bool(value).unwrap_or(self.ultrawarm);
        }
        if let Some(value) = tag.get("has_skylight") {
            self.skylight = tag_bool(value).unwrap_or(self.skylight);
        } else if let Some(value) = tag.get("hasSkyLight") {
            self.skylight = tag_bool(value).unwrap_or(self.skylight);
        }
        if let Some(value) = tag.get("effects").and_then(|t| t.as_str()) {
            self.effects = value.to_string();
        }
    }

    /// Applique les champs présents d'un objet JSON `dimension_type`.
    fn apply_json(&mut self, value: &serde_json::Value) {
        if let Some(value) = value.get("min_y").and_then(|v| v.as_i64()) {
            self.min_y = value.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        }
        if let Some(value) = value.get("height").and_then(|v| v.as_i64()) {
            self.height = value.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        }
        if let Some(value) = value.get("coordinate_scale").and_then(|v| v.as_f64()) {
            self.coordinate_scale = value;
        }
        if let Some(value) = value.get("ultrawarm").and_then(|v| v.as_bool()) {
            self.ultrawarm = value;
        }
        if let Some(value) = value.get("has_skylight").and_then(|v| v.as_bool()) {
            self.skylight = value;
        }
        if let Some(value) = value.get("effects").and_then(|v| v.as_str()) {
            self.effects = value.to_string();
        }
    }
}

/// Un POI Java lu dans `poi/` (coordonnées **monde** Java, y ∈ −64..=319).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaPoiRecord {
    pub pos: [i32; 3],
    /// ResourceLocation Java (`minecraft:home`, `minecraft:farmer`…).
    pub kind: String,
    pub free_tickets: i32,
}

impl JavaPoiRecord {
    /// Convertit la position Java en position moteur (`y + 64`).
    pub fn engine_pos(&self) -> crate::world::gen::feature::Pos {
        crate::world::gen::feature::Pos::new(
            self.pos[0],
            self.pos[1].saturating_add(64),
            self.pos[2],
        )
    }
}

/// Accès en lecture à un monde Java.
///
/// Le cache de régions est partagé entre les workers de génération : chaque
/// région n'est lue qu'une fois, puis les chunks sont décodés à la demande.
pub struct JavaWorld {
    pub dir: PathBuf,
    pub level: JavaLevel,
    /// Joueur sauvegardé (`playerdata/<uuid>.dat`, sinon `level.dat Player`).
    pub player: Option<JavaPlayerState>,
    regions: Mutex<HashMap<PathBuf, Option<Arc<RegionFile>>>>,
    /// Clés custom déclarées dans `WorldGenSettings.dimensions` (lecture
    /// seule, jamais chargées par le moteur).
    dimension_keys: Vec<String>,
    /// Types déclarés dans `WorldGenSettings.dimensions` (inline ou via une
    /// resource `dimension_type/*.json` d'un datapack).
    dimension_types: HashMap<String, JavaDimensionType>,
}

impl JavaWorld {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, String> {
        let dir = dir.as_ref().to_path_buf();
        let level_path = dir.join("level.dat");
        // `level.dat` peut être tronqué par un crash ; Vanilla conserve
        // `level.dat_old`. On ne remplace jamais la source, on la lit seulement.
        let primary = std::fs::read(&level_path)
            .map_err(|e| format!("{} : {e}", level_path.display()))
            .and_then(|bytes| nbt::read_gzip(&bytes).map_err(|e| format!("level.dat : {e}")));
        let root = match primary {
            Ok(root) => root,
            Err(primary_error) => {
                let old_path = dir.join("level.dat_old");
                let bytes = std::fs::read(&old_path).map_err(|e| {
                    format!(
                        "{primary_error} ; repli {} impossible : {e}",
                        old_path.display()
                    )
                })?;
                let root = nbt::read_gzip(&bytes).map_err(|e| format!("level.dat_old : {e}"))?;
                eprintln!("[JAVA] level.dat illisible ({primary_error}) — repli sur level.dat_old");
                root
            }
        };
        let data = root.tag.get("Data").unwrap_or(&root.tag);
        let level = parse_level(data);
        if level.data_version != JAVA_DATA_VERSION {
            return Err(format!(
                "DataVersion {} non supportée (attendu {JAVA_DATA_VERSION} pour 1.20.1)",
                level.data_version
            ));
        }
        let preferred_uuid = data
            .get("Player")
            .and_then(|p| p.get("UUID"))
            .and_then(|t| match t {
                Tag::IntArray(values) if values.len() == 4 => {
                    Some([values[0], values[1], values[2], values[3]])
                }
                _ => None,
            });
        // `playerdata/<uuid>.dat` est la source de vérité en solo récent ;
        // `level.dat Data.Player` sert de repli.
        let player = java_player::load_playerdata(&dir, preferred_uuid)
            .or_else(|| data.get("Player").and_then(java_player::parse_player));
        // Clés custom du datapack : elles peuvent exister sans dossier sur
        // disque (dimension jamais visitée). La découverte reste purement
        // passive, aucune de ces dimensions n'est chargée par le moteur.
        let dimensions_tag = data
            .get("WorldGenSettings")
            .and_then(|w| w.get("dimensions"));
        let dimension_keys: Vec<String> = dimensions_tag
            .and_then(|d| d.as_compound())
            .map(|entries| entries.iter().map(|(key, _)| key.clone()).collect())
            .unwrap_or_default();
        let mut dimension_types = HashMap::new();
        if let Some(entries) = dimensions_tag.and_then(|d| d.as_compound()) {
            for (key, entry) in entries {
                dimension_types.insert(key.clone(), dimension_type_for(&dir, key, entry));
            }
        }
        Ok(Self {
            dir,
            level,
            player,
            regions: Mutex::new(HashMap::new()),
            dimension_keys,
            dimension_types,
        })
    }

    /// Statistiques du joueur sauvegardé (`stats/<uuid>.json`), en lecture.
    pub fn player_stats(&self) -> Option<crate::world::java_stats::JavaStats> {
        crate::world::java_stats::load_stats(
            &self.dir,
            self.player.as_ref().and_then(|player| player.uuid),
        )
    }

    /// Advancements du joueur sauvegardé (`advancements/<uuid>.json`).
    pub fn player_advancements(&self) -> Vec<crate::world::java_stats::JavaAdvancement> {
        crate::world::java_stats::load_advancements(
            &self.dir,
            self.player.as_ref().and_then(|player| player.uuid),
        )
    }

    /// Toutes les block entities de l'Overworld.
    pub fn all_block_entities(&self) -> Vec<JavaBlockEntity> {
        self.all_block_entities_dim(Dimension::Overworld)
    }

    /// Toutes les block entities brutes/décodées d'une dimension.
    /// (215 dans le corpus Overworld, y compris 5 dans des chunks non `full`.)
    pub fn all_block_entities_dim(&self, dimension: Dimension) -> Vec<JavaBlockEntity> {
        read_block_entities(&self.region_dir(dimension))
    }

    /// Block entities d'une dimension identifiée par sa clé de registre.
    ///
    /// Les builtins délèguent aux variantes `_dim` (mêmes dossiers, même
    /// ordre de scan) ; une clé custom utilise
    /// `dimensions/<namespace>/<path>/region`.
    pub fn all_block_entities_by_key(&self, key: DimensionKey) -> Vec<JavaBlockEntity> {
        if let Some(dimension) = key.builtin_dim() {
            return self.all_block_entities_dim(dimension);
        }
        match self.region_dir_for_key(key.as_str()) {
            Some(dir) => read_block_entities(&dir),
            None => Vec::new(),
        }
    }

    /// POI Java de l'Overworld (`poi/`).
    pub fn poi_records(&self) -> Vec<JavaPoiRecord> {
        self.poi_records_dim(Dimension::Overworld)
    }

    /// POI Java d'une dimension builtin (`poi`, `DIM-1/poi`, `DIM1/poi`).
    pub fn poi_records_dim(&self, dimension: Dimension) -> Vec<JavaPoiRecord> {
        let key = DimensionKey::from_builtin(dimension);
        self.poi_records_by_key(key)
    }

    /// POI Java d'une dimension identifiée par sa clé de registre.
    ///
    /// Lecture seule ; une région absente ou illisible est ignorée (aucun POI).
    pub fn poi_records_by_key(&self, key: DimensionKey) -> Vec<JavaPoiRecord> {
        let Some(dir) = self.poi_dir_for_key(key.as_str()) else {
            return Vec::new();
        };
        mc_anvil::poi::read_poi_dir(&dir)
            .unwrap_or_default()
            .into_iter()
            .map(|record| JavaPoiRecord {
                pos: record.pos(),
                kind: record.kind,
                free_tickets: record.free_tickets,
            })
            .collect()
    }

    /// Dossier de région d'une dimension (Vanilla 1.20.1).
    pub fn region_dir(&self, dimension: Dimension) -> PathBuf {
        match dimension {
            Dimension::Overworld => self.dir.join("region"),
            Dimension::Nether => self.dir.join("DIM-1").join("region"),
            Dimension::End => self.dir.join("DIM1").join("region"),
        }
    }

    /// Charge un chunk `full` depuis Anvil. `None` si le chunk est absent,
    /// partiel, ou si la région est illisible.
    pub fn load_chunk(&self, chunk_x: i32, chunk_z: i32, dimension: Dimension) -> Option<Chunk> {
        self.load_chunk_from_dir_with_min_y(
            chunk_x,
            chunk_z,
            &self.region_dir(dimension),
            dimension.min_y(),
        )
    }

    /// Charge un chunk `full` pour une clé de dimension.
    ///
    /// Builtins : délégation byte-identique à [`Self::load_chunk`]. Custom :
    /// lecture du seul dossier `dimensions/<namespace>/<path>/region` ; aucun
    /// worldgen n'est jamais déclenché ici.
    pub fn load_chunk_by_key(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        key: DimensionKey,
    ) -> Option<Chunk> {
        if let Some(dimension) = key.builtin_dim() {
            return self.load_chunk(chunk_x, chunk_z, dimension);
        }
        let dir = self.region_dir_for_key(key.as_str())?;
        self.load_chunk_from_dir(chunk_x, chunk_z, &dir)
    }

    /// Lecture Anvil commune (région déjà résolue). Les dimensions custom
    /// gardent `min_y = -64` (convention historique du moteur) jusqu'à ce que
    /// leur `DimensionType` soit résolu ici.
    fn load_chunk_from_dir(&self, chunk_x: i32, chunk_z: i32, dir: &Path) -> Option<Chunk> {
        self.load_chunk_from_dir_with_min_y(chunk_x, chunk_z, dir, -64)
    }

    /// Lecture Anvil d'un chunk avec le `min_y` de sa dimension
    /// (`Dimension::min_y` : -64 Overworld, 0 Nether/End) pour convertir
    /// `y_local = y_vanilla − min_y`.
    fn load_chunk_from_dir_with_min_y(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        dir: &Path,
        min_y: i32,
    ) -> Option<Chunk> {
        let path = region::region_path(dir, chunk_x, chunk_z);
        let rf = self.region_file(&path)?;
        let rec = rf
            .read_chunk(
                chunk_x.rem_euclid(32) as usize,
                chunk_z.rem_euclid(32) as usize,
            )
            .ok()??;
        if rec.nbt.tag.get("Status").and_then(|t| t.as_str()) != Some("minecraft:full") {
            return None;
        }
        // Sécurité : ne pas importer un chunk dont les coordonnées internes ne
        // correspondent pas à la clé demandée (région corrompue/déplacée).
        if rec.nbt.tag.get("xPos").and_then(|t| t.as_i32()) != Some(chunk_x)
            || rec.nbt.tag.get("zPos").and_then(|t| t.as_i32()) != Some(chunk_z)
        {
            return None;
        }
        import_chunk(chunk_x, chunk_z, &rec.nbt, &path, rec.timestamp, min_y)
    }

    /// Dossier des régions d'entités d'une dimension (`entities/`, 1.17+).
    pub fn entity_region_dir(&self, dimension: Dimension) -> PathBuf {
        match dimension {
            Dimension::Overworld => self.dir.join("entities"),
            Dimension::Nether => self.dir.join("DIM-1").join("entities"),
            Dimension::End => self.dir.join("DIM1").join("entities"),
        }
    }

    /// Découverte **en lecture seule** des dimensions du monde.
    ///
    /// Renvoie toujours les trois dimensions Vanilla (même si leurs dossiers
    /// n'existent pas encore), puis les dimensions custom déclarées dans
    /// `WorldGenSettings.dimensions` et/ou matérialisées sur disque sous
    /// `dimensions/<namespace>/<path>/` (présence d'un dossier `region` ou
    /// `entities`). Aucun chargement de chunk n'est effectué. Une dimension
    /// custom dont le `DimensionType` sort de `-64..320` est **exclue**.
    pub fn dimension_infos(&self) -> Vec<JavaDimensionInfo> {
        let mut out: Vec<JavaDimensionInfo> = VANILLA_DIMENSION_KEYS
            .iter()
            .filter_map(|key| DimensionKey::parse(key))
            .filter_map(|key| self.dimension_info(key))
            .collect();
        let mut seen: HashSet<String> = out.iter().map(|info| info.key.clone()).collect();

        let mut candidates = self.dimension_keys.clone();
        candidates.extend(scan_custom_dimension_keys(&self.dir));
        candidates.sort();
        candidates.dedup();

        let mut custom = Vec::new();
        for key in candidates {
            // Les clés Vanilla gardent leur emplacement historique, même si
            // un datapack déclare aussi `dimensions/minecraft/overworld/`.
            if seen.contains(&key) {
                continue;
            }
            let Some(key) = DimensionKey::parse(&key) else {
                continue;
            };
            let Some(info) = self.dimension_info(key) else {
                continue;
            };
            seen.insert(info.key.clone());
            custom.push(info);
        }
        custom.sort_by(|a, b| a.key.cmp(&b.key));
        out.extend(custom);
        out
    }

    /// Description d'une dimension par clé, `None` si la clé est invalide ou
    /// si son stockage sort du chunk moteur.
    pub fn dimension_info(&self, key: DimensionKey) -> Option<JavaDimensionInfo> {
        if !key.builtin() && DimensionKey::parse(key.as_str()).is_none() {
            return None;
        }
        let key_str = key.as_str();
        let mut info = if let Some(info) = builtin_dimension_info(&self.dir, key_str) {
            info
        } else {
            let base = self.custom_dimension_base(key_str)?;
            JavaDimensionInfo {
                key: key_str.to_string(),
                region_dir: base.join("region"),
                entity_dir: base.join("entities"),
                data_dir: base.join("data"),
                poi_dir: base.join("poi"),
                builtin: false,
                dimension_type: JavaDimensionType::default(),
            }
        };
        let declared = self
            .dimension_types
            .get(key_str)
            .cloned()
            .unwrap_or_else(|| fallback_dimension_type(key));
        // Un datapack peut surcharger un type builtin : on ne casse jamais les
        // trois dimensions historiques, on retombe sur le type Vanilla.
        info.dimension_type = if info.builtin && !declared.storage_supported() {
            JavaDimensionType::builtin(key.builtin_dim()?)
        } else {
            declared
        };
        if !info.builtin && !info.dimension_type.storage_supported() {
            return None;
        }
        Some(info)
    }

    /// Toutes les clés de dimensions découvertes (builtins en tête).
    pub fn dimension_keys(&self) -> Vec<DimensionKey> {
        self.dimension_infos()
            .into_iter()
            .filter_map(|info| DimensionKey::parse(&info.key))
            .collect()
    }

    /// Dossier `region/` d'une clé de dimension, sans accès disque.
    ///
    /// Renvoie `None` si la clé est invalide (namespace/path vides, `..`,
    /// chemin absolu, antislash…). Une clé custom valide renvoie son chemin
    /// même si le dossier n'existe pas.
    pub fn region_dir_for_key(&self, key: &str) -> Option<PathBuf> {
        if let Some(info) = builtin_dimension_info(&self.dir, key) {
            return Some(info.region_dir);
        }
        self.custom_dimension_base(key)
            .map(|base| base.join("region"))
    }

    /// Dossier `entities/` d'une clé de dimension, sans accès disque.
    pub fn entity_dir_for_key(&self, key: &str) -> Option<PathBuf> {
        if let Some(info) = builtin_dimension_info(&self.dir, key) {
            return Some(info.entity_dir);
        }
        self.custom_dimension_base(key)
            .map(|base| base.join("entities"))
    }

    /// Dossier `data/` d'une clé de dimension, sans accès disque.
    pub fn data_dir_for_key(&self, key: &str) -> Option<PathBuf> {
        if let Some(info) = builtin_dimension_info(&self.dir, key) {
            return Some(info.data_dir);
        }
        self.custom_dimension_base(key)
            .map(|base| base.join("data"))
    }

    /// Dossier `poi/` d'une clé de dimension, sans accès disque.
    pub fn poi_dir_for_key(&self, key: &str) -> Option<PathBuf> {
        if let Some(info) = builtin_dimension_info(&self.dir, key) {
            return Some(info.poi_dir);
        }
        self.custom_dimension_base(key).map(|base| base.join("poi"))
    }

    /// Dossier relatif au monde (`region`, `DIM-1/region`,
    /// `dimensions/<ns>/<path>/region`), tel qu'utilisé par `mc-anvil` pour
    /// l'export. `None` si la clé est invalide.
    pub fn region_rel_dir_for_key(&self, key: &str) -> Option<String> {
        region_rel_dir_for_key(key)
    }

    /// Dossier relatif des entités (`entities`, `DIM-1/entities`,
    /// `dimensions/<ns>/<path>/entities`).
    pub fn entity_rel_dir_for_key(&self, key: &str) -> Option<String> {
        entity_rel_dir_for_key(key)
    }

    /// Dossier relatif des données (`data`, `DIM-1/data`,
    /// `dimensions/<ns>/<path>/data`).
    pub fn data_rel_dir_for_key(&self, key: &str) -> Option<String> {
        data_rel_dir_for_key(key)
    }

    /// Dossier relatif des POI (`poi`, `DIM-1/poi`,
    /// `dimensions/<ns>/<path>/poi`).
    pub fn poi_rel_dir_for_key(&self, key: &str) -> Option<String> {
        poi_rel_dir_for_key(key)
    }

    /// Racine `dimensions/<namespace>/<path...>` d'une clé custom validée.
    fn custom_dimension_base(&self, key: &str) -> Option<PathBuf> {
        let (namespace, components) = custom_key_components(key)?;
        let mut base = self.dir.join("dimensions").join(namespace);
        for component in components {
            base.push(component);
        }
        Some(base)
    }

    /// Charge la liste `Entities` brute d'un chunk d'entités (M2 : préservée,
    /// pas encore instanciée).
    pub fn load_entity_chunk(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        dimension: Dimension,
    ) -> Option<Vec<Tag>> {
        self.load_entity_chunk_from_dir(chunk_x, chunk_z, &self.entity_region_dir(dimension))
    }

    /// Variante par clé de dimension (builtins : délégation identique).
    pub fn load_entity_chunk_by_key(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        key: DimensionKey,
    ) -> Option<Vec<Tag>> {
        if let Some(dimension) = key.builtin_dim() {
            return self.load_entity_chunk(chunk_x, chunk_z, dimension);
        }
        let dir = self.entity_dir_for_key(key.as_str())?;
        self.load_entity_chunk_from_dir(chunk_x, chunk_z, &dir)
    }

    fn load_entity_chunk_from_dir(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        dir: &Path,
    ) -> Option<Vec<Tag>> {
        let path = region::region_path(dir, chunk_x, chunk_z);
        let rf = self.region_file(&path)?;
        let rec = rf
            .read_chunk(
                chunk_x.rem_euclid(32) as usize,
                chunk_z.rem_euclid(32) as usize,
            )
            .ok()??;
        rec.nbt
            .tag
            .get("Entities")
            .and_then(|t| t.as_list())
            .map(|items| items.to_vec())
    }

    /// Entités convertibles de l'Overworld (mobs connus + items).
    pub fn spawnable_entities(&self) -> Vec<JavaEntity> {
        self.spawnable_entities_dim(Dimension::Overworld)
    }

    /// Entités convertibles d'une dimension (mobs connus + items).
    pub fn spawnable_entities_dim(&self, dimension: Dimension) -> Vec<JavaEntity> {
        spawnable_from(self.all_entities_dim(dimension))
    }

    /// Entités convertibles d'une dimension par clé.
    pub fn spawnable_entities_by_key(&self, key: DimensionKey) -> Vec<JavaEntity> {
        if let Some(dimension) = key.builtin_dim() {
            return self.spawnable_entities_dim(dimension);
        }
        spawnable_from(self.all_entities_by_key(key))
    }

    /// Entités **préservées** d'une dimension (véhicules, bouchon de pêche) :
    /// le moteur ne les simule pas, mais un import/export doit les conserver
    /// telles quelles. Séparé de [`Self::spawnable_entities_dim`] pour ne pas
    /// changer le compte d'entités instanciées des appelants existants.
    pub fn preserved_entities(&self) -> Vec<JavaEntity> {
        self.preserved_entities_dim(Dimension::Overworld)
    }

    /// Variante dimensionnelle de [`Self::preserved_entities`].
    pub fn preserved_entities_dim(&self, dimension: Dimension) -> Vec<JavaEntity> {
        preserved_from(self.all_entities_dim(dimension))
    }

    /// Variante par clé de [`Self::preserved_entities`].
    pub fn preserved_entities_by_key(&self, key: DimensionKey) -> Vec<JavaEntity> {
        if let Some(dimension) = key.builtin_dim() {
            return self.preserved_entities_dim(dimension);
        }
        preserved_from(self.all_entities_by_key(key))
    }

    /// Toutes les entités brutes de l'Overworld.
    pub fn all_entities(&self) -> Vec<Tag> {
        self.all_entities_dim(Dimension::Overworld)
    }

    /// Toutes les entités brutes d'une dimension (diagnostic/validation M2).
    pub fn all_entities_dim(&self, dimension: Dimension) -> Vec<Tag> {
        read_entities(&self.entity_region_dir(dimension))
    }

    /// Toutes les entités brutes d'une dimension par clé.
    pub fn all_entities_by_key(&self, key: DimensionKey) -> Vec<Tag> {
        if let Some(dimension) = key.builtin_dim() {
            return self.all_entities_dim(dimension);
        }
        match self.entity_dir_for_key(key.as_str()) {
            Some(dir) => read_entities(&dir),
            None => Vec::new(),
        }
    }

    fn region_file(&self, path: &Path) -> Option<Arc<RegionFile>> {
        let mut cache = self.regions.lock().ok()?;
        if let Some(entry) = cache.get(path) {
            return entry.clone();
        }
        let opened = RegionFile::open(path).ok().map(Arc::new);
        cache.insert(path.to_path_buf(), opened.clone());
        opened
    }
}

/// Block entities d'un dossier `region/` (ordre stable, régions triées).
fn read_block_entities(dir: &Path) -> Vec<JavaBlockEntity> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "mca").unwrap_or(false))
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let Ok(rf) = RegionFile::open(&path) else {
            continue;
        };
        let Ok(records) = rf.read_all() else {
            continue;
        };
        for rec in records {
            // On ne clone que la liste `block_entities`, pas tout le NBT
            // brut du chunk (ticks, biomes…), pour garder le chargement
            // rapide.
            if let Some(list) = rec.nbt.tag.get("block_entities").and_then(|t| t.as_list()) {
                out.extend(list.iter().filter_map(parse_block_entity));
            }
        }
    }
    out
}

/// Entités brutes d'un dossier `entities/` (ordre stable, régions triées).
fn read_entities(dir: &Path) -> Vec<Tag> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "mca").unwrap_or(false))
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let Ok(rf) = RegionFile::open(&path) else {
            continue;
        };
        let Ok(records) = rf.read_all() else {
            continue;
        };
        for rec in records {
            if let Some(items) = rec.nbt.tag.get("Entities").and_then(|t| t.as_list()) {
                out.extend(items.iter().cloned());
            }
        }
    }
    out
}

fn spawnable_from(entities: Vec<Tag>) -> Vec<JavaEntity> {
    entities
        .iter()
        .filter_map(parse_entity)
        .filter(|entity| {
            entity.id == "minecraft:item"
                || crate::entity::registry::MobKind::from_name(&entity.id).is_some()
                || crate::entity::registry::is_armor_stand(&entity.id)
                || crate::world::java_entity::is_boat_entity_id(&entity.id)
                || crate::world::java_entity::is_minecart_entity_id(&entity.id)
                || matches!(
                    entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id),
                    "item_frame" | "glow_item_frame" | "painting"
                )
        })
        .collect()
}

fn preserved_from(entities: Vec<Tag>) -> Vec<JavaEntity> {
    entities
        .iter()
        .filter_map(parse_entity)
        .filter(|entity| is_preserved_entity(&entity.id))
        .collect()
}

/// Dossier relatif `region` d'une clé (builtin ou custom), sans accès disque.
pub fn region_rel_dir_for_key(key: &str) -> Option<String> {
    relative_dir_for_key(key, "region")
}

/// Dossier relatif `entities` d'une clé.
pub fn entity_rel_dir_for_key(key: &str) -> Option<String> {
    relative_dir_for_key(key, "entities")
}

/// Dossier relatif `data` d'une clé.
pub fn data_rel_dir_for_key(key: &str) -> Option<String> {
    relative_dir_for_key(key, "data")
}

/// Dossier relatif `poi` d'une clé.
pub fn poi_rel_dir_for_key(key: &str) -> Option<String> {
    relative_dir_for_key(key, "poi")
}

fn relative_dir_for_key(key: &str, leaf: &str) -> Option<String> {
    match key {
        "minecraft:overworld" => return Some(leaf.to_string()),
        "minecraft:the_nether" => return Some(format!("DIM-1/{leaf}")),
        "minecraft:the_end" => return Some(format!("DIM1/{leaf}")),
        _ => {}
    }
    let (namespace, components) = custom_key_components(key)?;
    Some(format!(
        "dimensions/{namespace}/{}/{leaf}",
        components.join("/")
    ))
}

/// Convertit une ResourceLocation POI Java en type moteur.
///
/// Les treize métiers Vanilla (`minecraft:farmer`, `minecraft:librarian`…)
/// partagent le type [`PoiType::JobSite`] ; un type inconnu (mod) est ignoré.
pub fn poi_kind_from_java(kind: &str) -> Option<crate::world::poi::PoiType> {
    use crate::world::poi::PoiType;
    match kind {
        "minecraft:home" => Some(PoiType::Home),
        "minecraft:meeting" => Some(PoiType::Meeting),
        "minecraft:nether_portal" => Some(PoiType::NetherPortal),
        "minecraft:lodestone" => Some(PoiType::Lodestone),
        "minecraft:beehive" => Some(PoiType::Beehive),
        "minecraft:bee_nest" => Some(PoiType::BeeNest),
        "minecraft:lightning_rod" => Some(PoiType::LightningRod),
        "minecraft:armorer"
        | "minecraft:butcher"
        | "minecraft:cartographer"
        | "minecraft:cleric"
        | "minecraft:farmer"
        | "minecraft:fisherman"
        | "minecraft:fletcher"
        | "minecraft:leatherworker"
        | "minecraft:librarian"
        | "minecraft:mason"
        | "minecraft:shepherd"
        | "minecraft:toolsmith"
        | "minecraft:weaponsmith" => Some(PoiType::JobSite),
        _ => None,
    }
}

impl crate::world::world::World {
    /// Importe les POI Java de la dimension courante dans le registre moteur.
    ///
    /// Lecture seule côté Anvil : rien n'est écrit dans le monde source. Les
    /// positions Java (`y`) sont converties en positions moteur (`y + 64`) et
    /// les tickets sont bornés à la capacité du type moteur. Les types inconnus
    /// (mods) sont ignorés. Retourne le nombre de POI ajoutés.
    ///
    /// À appeler après avoir renseigné `java_world` (chargement d'un monde
    /// Java). Idempotent : un POI déjà présent n'est pas dupliqué.
    pub fn load_java_pois(&mut self) -> usize {
        let Some(java) = self.java_world.clone() else {
            return 0;
        };
        let records = java.poi_records_by_key(self.dimension_key);
        let mut imported = 0;
        for record in records {
            let Some(kind) = poi_kind_from_java(&record.kind) else {
                continue;
            };
            let tickets = record.free_tickets.clamp(0, i32::from(kind.max_tickets())) as u8;
            if self.pois.add(record.engine_pos(), kind, tickets).is_ok() {
                imported += 1;
            }
        }
        imported
    }
}

/// Type de repli pour une clé : type Vanilla pour un builtin, Overworld pour
/// une dimension custom sans `dimension_type` résolvable.
fn fallback_dimension_type(key: DimensionKey) -> JavaDimensionType {
    key.builtin_dim()
        .map(JavaDimensionType::builtin)
        .unwrap_or_default()
}

/// Résout le `DimensionType` d'une entrée `WorldGenSettings.dimensions`.
fn dimension_type_for(dir: &Path, key: &str, entry: &Tag) -> JavaDimensionType {
    let dimension_key = DimensionKey::parse(key);
    let mut ty = dimension_key
        .map(fallback_dimension_type)
        .unwrap_or_default();
    let Some(kind) = entry.get("type") else {
        return ty;
    };
    match kind {
        Tag::Compound(_) => ty.apply_nbt(kind),
        Tag::String(id) => {
            if let Some(builtin) = builtin_type_for_id(id) {
                ty = builtin;
            } else if let Some(root) = load_dimension_type_json(dir, id) {
                ty.apply_json(&root);
            }
        }
        _ => {}
    }
    ty
}

fn builtin_type_for_id(id: &str) -> Option<JavaDimensionType> {
    match id {
        "minecraft:overworld" => Some(JavaDimensionType::builtin(Dimension::Overworld)),
        "minecraft:the_nether" => Some(JavaDimensionType::builtin(Dimension::Nether)),
        "minecraft:the_end" => Some(JavaDimensionType::builtin(Dimension::End)),
        _ => None,
    }
}

/// Cherche `data/<ns>/dimension_type/<path>.json`, d'abord à la racine du
/// monde puis dans chaque datapack décompressé (`datapacks/*/data/...`).
fn load_dimension_type_json(dir: &Path, id: &str) -> Option<serde_json::Value> {
    let (namespace, components) = custom_key_components(id)?;
    let relative = PathBuf::from("data")
        .join(&namespace)
        .join("dimension_type")
        .join(format!("{}.json", components.join("/")));
    let mut candidates = vec![dir.join(&relative)];
    if let Ok(entries) = std::fs::read_dir(dir.join("datapacks")) {
        let mut packs: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        packs.sort();
        candidates.extend(packs.into_iter().map(|pack| pack.join(&relative)));
    }
    candidates.into_iter().find_map(|path| {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    })
}

/// Clés des trois dimensions Vanilla (ordre d'affichage stable).
const VANILLA_DIMENSION_KEYS: [&str; 3] = [
    "minecraft:overworld",
    "minecraft:the_nether",
    "minecraft:the_end",
];

/// Emplacement historique d'une dimension Vanilla, ou `None` si `key` n'en
/// est pas une. `data/` est à la racine pour l'Overworld, sous `DIM-1`/`DIM1`
/// pour les deux autres.
fn builtin_dimension_info(dir: &Path, key: &str) -> Option<JavaDimensionInfo> {
    let base = match key {
        "minecraft:overworld" => dir.to_path_buf(),
        "minecraft:the_nether" => dir.join("DIM-1"),
        "minecraft:the_end" => dir.join("DIM1"),
        _ => return None,
    };
    Some(JavaDimensionInfo {
        key: key.to_string(),
        region_dir: base.join("region"),
        entity_dir: base.join("entities"),
        data_dir: base.join("data"),
        poi_dir: base.join("poi"),
        builtin: true,
        dimension_type: match key {
            "minecraft:overworld" => JavaDimensionType::builtin(Dimension::Overworld),
            "minecraft:the_nether" => JavaDimensionType::builtin(Dimension::Nether),
            _ => JavaDimensionType::builtin(Dimension::End),
        },
    })
}

/// Découpe une clé custom `namespace:path` en composants sûrs.
///
/// Refuse : clé sans `:` ou avec plusieurs `:`, namespace vide/invalide,
/// chemin vide, composant vide/`.`/`..`, antislash, NUL, ou absolu.
/// `path` peut contenir des `/` (`namespace:a/b/c`).
fn custom_key_components(key: &str) -> Option<(String, Vec<String>)> {
    if key.contains('\\') || key.contains('\0') {
        return None;
    }
    let (namespace, path) = key.split_once(':')?;
    if path.contains(':') || !valid_namespace(namespace) {
        return None;
    }
    let mut components = Vec::new();
    for part in path.split('/') {
        if !valid_component(part) {
            return None;
        }
        components.push(part.to_string());
    }
    Some((namespace.to_string(), components))
}

/// Namespace de resource location : non vide, ni `.`/`..`, caractères sûrs.
fn valid_namespace(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace != "."
        && namespace != ".."
        && namespace
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Un composant de chemin de dimension valide (jamais traversant).
fn valid_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains('\\')
        && !part.contains('/')
        && !part.contains(':')
        && !part.contains('\0')
        && !Path::new(part).is_absolute()
}

/// Vérifie des composants issus d'un parcours disque : premier = namespace,
/// suivants = chemin.
fn valid_dimension_components(parts: &[String]) -> bool {
    parts.len() >= 2
        && valid_namespace(&parts[0])
        && parts[1..].iter().all(|part| valid_component(part))
}

/// Parcourt `dimensions/` et renvoie les clés des dimensions matérialisées
/// (un dossier `region` ou `entities` dans `dimensions/<namespace>/<path>`).
///
/// Les liens symboliques ne sont pas suivis (pas de boucle) et les dossiers de
/// données d'une dimension (`region`, `entities`, `data`) ne sont pas explorés.
fn scan_custom_dimension_keys(root: &Path) -> Vec<String> {
    const MAX_DEPTH: usize = 16;
    let mut keys = Vec::new();
    let mut stack: Vec<(PathBuf, Vec<String>)> = vec![(root.join("dimensions"), Vec::new())];
    while let Some((dir, parts)) = stack.pop() {
        if parts.len() > MAX_DEPTH {
            continue;
        }
        if parts.len() >= 2
            && (dir.join("region").is_dir() || dir.join("entities").is_dir())
            && valid_dimension_components(&parts)
        {
            keys.push(format!("{}:{}", parts[0], parts[1..].join("/")));
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            // `file_type` ne suit pas les liens symboliques.
            if !file_type.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if parts.len() >= 2 && matches!(name.as_str(), "region" | "entities" | "data") {
                continue;
            }
            let mut child = parts.clone();
            child.push(name);
            stack.push((entry.path(), child));
        }
    }
    keys
}

/// Convertit le compound `Data` de `level.dat`.
fn parse_level(data: &Tag) -> JavaLevel {
    let name = data
        .get("LevelName")
        .and_then(|t| t.as_str())
        .unwrap_or("Java World")
        .to_string();
    let seed = data
        .get("WorldGenSettings")
        .and_then(|w| w.get("seed"))
        .and_then(|t| t.as_i64())
        .unwrap_or(0);
    let data_version = data
        .get("DataVersion")
        .and_then(|t| t.as_i32())
        .unwrap_or(0);
    let game_mode = data
        .get("GameType")
        .and_then(|t| t.as_i32())
        .unwrap_or(0)
        .clamp(0, 3) as u8;
    let difficulty = data
        .get("Difficulty")
        .and_then(|t| t.as_i8())
        .unwrap_or(2)
        .clamp(0, 3) as u8;
    let allow_commands = data
        .get("allowCommands")
        .and_then(|t| t.as_i8())
        .unwrap_or(0)
        != 0;
    let last_played = data
        .get("LastPlayed")
        .and_then(|t| t.as_i64())
        .unwrap_or(0)
        .max(0) as u64
        / 1000;

    let spawn = match (
        data.get("SpawnX").and_then(|t| t.as_i32()),
        data.get("SpawnY").and_then(|t| t.as_i32()),
        data.get("SpawnZ").and_then(|t| t.as_i32()),
    ) {
        (Some(x), Some(y), Some(z)) => Some((x, y, z)),
        _ => None,
    };

    let player = data.get("Player");
    let player_pos = player
        .and_then(|p| p.get("Pos"))
        .and_then(|t| t.as_list())
        .and_then(|list| {
            let x = tag_f64(list.first()?)?;
            let y = tag_f64(list.get(1)?)?;
            let z = tag_f64(list.get(2)?)?;
            // Le moteur stocke Y sur 0..383 (monde -64..319).
            Some(Point3::new(x as f32, (y + 64.0) as f32, z as f32))
        });
    let player_dimension = player
        .and_then(|p| p.get("Dimension"))
        .and_then(|t| t.as_str())
        .map(|s| s.to_string());

    let world_type = if data
        .get("WorldGenSettings")
        .and_then(|w| w.get("dimensions"))
        .and_then(|d| d.get("minecraft:overworld"))
        .and_then(|o| o.get("generator"))
        .and_then(|g| g.get("type"))
        .and_then(|t| t.as_str())
        == Some("minecraft:flat")
    {
        crate::saves::WORLD_TYPE_FLAT
    } else {
        0
    };

    JavaLevel {
        name,
        seed,
        data_version,
        game_mode,
        difficulty,
        allow_commands,
        last_played,
        player_pos,
        player_dimension,
        spawn,
        world_type,
    }
}

/// Importe un chunk Anvil complet.
fn import_chunk(
    chunk_x: i32,
    chunk_z: i32,
    root: &nbt::Root,
    region_path: &std::path::Path,
    timestamp: u32,
    min_y: i32,
) -> Option<Chunk> {
    let sections = root.tag.get("sections").and_then(|t| t.as_list())?;
    let mut states = vec![BLOCK_AIR; VOXELS];
    let mut light = vec![0u8; VOXELS];
    let mut has_light = false;
    let mut unmapped: Vec<String> = Vec::new();

    for section in sections {
        let Some(section_y) = section.get("Y").and_then(tag_i32) else {
            continue;
        };
        // `y_local = y_vanilla − min_y` (Overworld : +64 ; Nether/End : 0).
        let base_y = section_y * 16 - min_y;
        if base_y < 0 || base_y + 16 > CHUNK_SIZE_Y as i32 {
            continue;
        }

        if let Some(block_states) = section.get("block_states") {
            if let Some(palette) = block_states.get("palette").and_then(|t| t.as_list()) {
                // Une seule conversion par entrée de palette.
                let mapped: Vec<u16> = palette
                    .iter()
                    .map(|entry| {
                        let name = entry
                            .get("Name")
                            .and_then(|t| t.as_str())
                            .unwrap_or("minecraft:air");
                        let props: Vec<(String, String)> = entry
                            .get("Properties")
                            .and_then(|t| t.as_compound())
                            .map(|compound| {
                                compound
                                    .iter()
                                    .filter_map(|(k, v)| {
                                        v.as_str().map(|s| (k.clone(), s.to_string()))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let state = state_from_anvil(name, &props);
                        if crate::world::block::is_air_state(state) && !is_air_name(name) {
                            if props.is_empty() {
                                unmapped.push(name.to_string());
                            } else {
                                unmapped.push(format!("{name}{props:?}"));
                            }
                        }
                        state
                    })
                    .collect();

                if let Ok(indices) = mc_anvil::chunk::decode_indices(block_states) {
                    for (i, palette_index) in indices.iter().enumerate().take(4096) {
                        let state = mapped
                            .get(*palette_index as usize)
                            .copied()
                            .unwrap_or(BLOCK_AIR);
                        let ly = i >> 8;
                        let z = (i >> 4) & 15;
                        let x = i & 15;
                        let index = ((base_y as usize + ly) * 16 + z) * 16 + x;
                        states[index] = state;
                    }
                }
            }
        }

        let sky = as_byte_array(section.get("SkyLight"));
        let block = as_byte_array(section.get("BlockLight"));
        if sky.is_some() || block.is_some() {
            has_light = true;
        }
        for i in 0..4096 {
            let ly = i >> 8;
            let z = (i >> 4) & 15;
            let x = i & 15;
            let index = ((base_y as usize + ly) * 16 + z) * 16 + x;
            light[index] = (nibble(sky, i) << 4) | nibble(block, i);
        }
    }

    let mut chunk = Chunk::from_states(chunk_x, chunk_z, &states);
    chunk.set_light_all(&light);
    if has_light {
        // La lumière Anvil est la vérité : ne pas la recalculer au chargement.
        chunk.mark_light_initialized();
    }

    // Enveloppe opaque M2 : tout ce qui n'est pas encore décodé est conservé
    // tel quel (block entities, ticks, heightmaps, biomes…).
    let mut java = JavaChunkData::from_root(
        &root.tag,
        JavaChunkSource {
            region: region_path.display().to_string(),
            timestamp,
            data_version: root
                .tag
                .get("DataVersion")
                .and_then(|t| t.as_i32())
                .unwrap_or(0),
        },
    );
    unmapped.sort();
    unmapped.dedup();
    java.unmapped_palette = unmapped;
    chunk.set_java_data(java);
    Some(chunk)
}

fn is_air_name(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(name, "air" | "cave_air" | "void_air")
}

fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i8().map(i32::from))
        .or_else(|| tag.as_i16().map(i32::from))
}

fn tag_f64(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(*v as f64),
        _ => None,
    }
}

fn tag_f32(tag: &Tag) -> Option<f32> {
    match tag {
        Tag::Float(v) => Some(*v),
        Tag::Double(v) => Some(*v as f32),
        _ => None,
    }
}

fn tag_bool(tag: &Tag) -> Option<bool> {
    match tag {
        Tag::Byte(v) => Some(*v != 0),
        Tag::Short(v) => Some(*v != 0),
        Tag::Int(v) => Some(*v != 0),
        _ => None,
    }
}

/// Vrai pour les entités dont le NBT brut doit être conservé même quand aucun
/// état runtime n'est associé (bouchon de pêche, variantes historiques). Les
/// bateaux et wagonnets sont désormais **instanciés** (`spawnable_from`) mais
/// restent listés ici : leur NBT d'origine est la base de l'export, et une
/// entité non reconnue (mod, variante exotique) doit être réémise telle quelle.
///
/// Variantes Vanilla 1.20.1 : `boat`/`chest_boat` (l'essence vit dans `Type`),
/// ids historiques `*_boat`, les sept `*_minecart` et `fishing_bobber`.
pub fn is_preserved_entity(id: &str) -> bool {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    id == "fishing_bobber"
        || id == "boat"
        || id == "chest_boat"
        || id.ends_with("_boat")
        || id.ends_with("_chest_boat")
        || id.ends_with("_raft")
        || id.ends_with("_chest_raft")
        || matches!(
            id,
            "minecart"
                | "chest_minecart"
                | "furnace_minecart"
                | "hopper_minecart"
                | "tnt_minecart"
                | "spawner_minecart"
                | "command_block_minecart"
        )
}

/// Convertit le NBT d'une entité Java en entité moteur (mobs, items et
/// entités préservées : véhicules/bouchon de pêche).
pub(crate) fn parse_entity(tag: &Tag) -> Option<JavaEntity> {
    let id = tag.get("id")?.as_str()?.to_string();
    let pos = tag.get("Pos")?.as_list()?;
    let x = tag_f64(pos.first()?)?;
    let y = tag_f64(pos.get(1)?)?;
    let z = tag_f64(pos.get(2)?)?;
    let health = tag.get("Health").and_then(tag_f32);
    let item = if id == "minecraft:item" {
        let stack = tag.get("Item")?;
        let name = stack.get("id")?.as_str()?.to_string();
        let count = stack.get("Count").and_then(tag_i32).unwrap_or(1).max(0) as u32;
        Some((name, count))
    } else {
        None
    };
    let item_meta = if id == "minecraft:item" {
        tag.get("Item").and_then(|stack| {
            let mut meta = stack.get("tag").map(ItemMeta::from_nbt).unwrap_or_default();
            // `Damage` de haut niveau (écrit par certaines versions/outils).
            if meta.damage == 0 {
                meta.damage = stack.get("Damage").and_then(tag_i32).unwrap_or(0);
            }
            (!meta.is_empty()).then_some(meta)
        })
    } else {
        None
    };
    let uuid = match tag.get("UUID") {
        Some(Tag::IntArray(values)) if values.len() == 4 => {
            Some([values[0], values[1], values[2], values[3]])
        }
        _ => None,
    };
    Some(JavaEntity {
        id,
        pos: Point3::new(x as f32, (y + 64.0) as f32, z as f32),
        health,
        item,
        item_meta,
        uuid,
        raw: tag.clone(),
    })
}

fn as_byte_array(tag: Option<&Tag>) -> Option<&[u8]> {
    match tag {
        Some(Tag::ByteArray(bytes)) => Some(bytes.as_slice()),
        _ => None,
    }
}

/// Nibble `i` d'un `DataLayer` Anvil (2048 octets, poids faible puis fort).
#[inline]
fn nibble(bytes: Option<&[u8]>, i: usize) -> u8 {
    let Some(bytes) = bytes else { return 0 };
    let Some(&byte) = bytes.get(i / 2) else {
        return 0;
    };
    if i & 1 == 0 {
        byte & 0x0F
    } else {
        byte >> 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus() -> Option<PathBuf> {
        let dir = PathBuf::from("test_worlds/Minecraft_Rust");
        if dir.join("level.dat").is_file() {
            Some(dir)
        } else {
            None
        }
    }

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn open_corpus_level() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        assert_eq!(java.level.name, "Minecraft_Rust");
        assert_eq!(java.level.data_version, JAVA_DATA_VERSION);
        assert_eq!(java.level.seed, 2283676330622849061);
        assert_eq!(java.level.game_mode, 1);
        assert!(java.level.allow_commands);
        let pos = java.level.player_pos.unwrap();
        assert!((pos.x - (-124.38)).abs() < 1.0);
        assert!((pos.y - (66.0 + 64.0)).abs() < 0.01);
    }

    /// Stats/advancements exposés par `JavaWorld` (lecture seule).
    #[test]
    fn player_stats_and_advancements_exposed() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let stats = java.player_stats().expect("stats du corpus");
        assert_eq!(stats.custom.get("minecraft:jump"), Some(&14));
        let advancements = java.player_advancements();
        assert!(
            advancements
                .iter()
                .any(|a| a.id == "minecraft:story/form_obsidian" && a.done),
            "advancement form_obsidian accompli"
        );
    }

    fn multidim_corpus() -> Option<PathBuf> {
        let dir = PathBuf::from("test_worlds/Minecraft_Rust_Multidim");
        if dir.join("level.dat").is_file()
            && dir.join("DIM-1/region").is_dir()
            && dir.join("DIM1/region").is_dir()
        {
            Some(dir)
        } else {
            None
        }
    }

    /// Nether/End : mêmes lecteurs Anvil, dossiers `DIM-1`/`DIM1`.
    #[test]
    fn importe_nether_et_end() {
        let Some(dir) = multidim_corpus() else {
            eprintln!("corpus multi-dimensions absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        assert!(
            java.load_chunk(0, 0, Dimension::Nether).is_some(),
            "chunk Nether (0,0)"
        );
        let end = java.load_chunk(6, 0, Dimension::End);
        assert!(end.is_some(), "chunk End (6,0) — plateforme");
        assert!(java.load_chunk(0, 0, Dimension::Overworld).is_some());
    }

    /// `DimensionType` Vanilla : stockage 384/256/256 (Nether : height 256,
    /// logical_height 128, le bruit n'en remplit que la moitié).
    #[test]
    fn builtin_dimension_types_match_vanilla_storage() {
        for (dimension, min_y, height) in [
            (Dimension::Overworld, -64, 384),
            (Dimension::Nether, 0, 256),
            (Dimension::End, 0, 256),
        ] {
            let ty = JavaDimensionType::builtin(dimension);
            assert_eq!(ty.min_y, min_y, "{dimension:?}");
            assert_eq!(ty.height, height, "{dimension:?}");
            assert!(ty.storage_supported(), "{dimension:?}");
        }
    }

    /// M2 : joueur et block entities exposés par `JavaWorld`.
    #[test]
    fn java_player_and_block_entities_exposed() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let player = java.player.as_ref().expect("joueur Java");
        assert_eq!(player.health, 20.0);
        assert_eq!(player.food, 20);
        assert!(player.inventory.is_empty());
        assert!(player.uuid.is_some());

        let bes = java.all_block_entities();
        assert_eq!(bes.len(), 215);
        assert_eq!(
            bes.iter()
                .filter(|b| b.id == "minecraft:mob_spawner")
                .count(),
            58
        );
        assert_eq!(bes.iter().filter(|b| b.id == "minecraft:chest").count(), 45);
        assert!(bes.iter().any(|b| b.id == "minecraft:brushable_block"));
    }

    /// Un `level.dat` tronqué est lu depuis `level.dat_old`, sans écrire.
    #[test]
    fn open_replie_sur_level_dat_old() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let tmp = std::env::temp_dir().join(format!(
            "mc-java-old-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("level.dat"), b"tronque").unwrap();
        std::fs::write(
            tmp.join("level.dat_old"),
            std::fs::read(dir.join("level.dat")).unwrap(),
        )
        .unwrap();
        let java = JavaWorld::open(&tmp).expect("repli level.dat_old");
        assert_eq!(java.level.name, "Minecraft_Rust");
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Une version inconnue est refusée explicitement (pas d'import lossy).
    #[test]
    fn data_version_non_supportee_est_refusee() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let tmp = std::env::temp_dir().join(format!(
            "mc-java-version-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let bytes = std::fs::read(dir.join("level.dat")).unwrap();
        let mut root = mc_anvil::nbt::read_gzip(&bytes).unwrap();
        if let Some(data) = root.tag.get_mut("Data") {
            data.set("DataVersion", Tag::Int(3464));
        }
        let out = mc_anvil::nbt::write_gzip(&root).unwrap();
        std::fs::write(tmp.join("level.dat"), out).unwrap();
        assert!(JavaWorld::open(&tmp).is_err(), "version 3464 refusée");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn import_portal_chunk() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        // Portail : x=-133, y=68 (monde), z=-31 → chunk (-9,-2), local (11,4,1).
        let chunk = java
            .load_chunk(-9, -2, Dimension::Overworld)
            .expect("chunk du portail");
        let lx = (-133i32).rem_euclid(16) as usize;
        let lz = (-31i32).rem_euclid(16) as usize;
        let state = chunk.get_state(lx, 68 + 64, lz);
        assert!(
            crate::world::block::state_name(state).contains("nether_portal"),
            "état au portail : {}",
            crate::world::block::state_name(state)
        );

        // Glowstone du lampadaire à côté : x=-132, y=67, z=-34 — chunk (-9,-3).
        let lamp = java
            .load_chunk(-9, -3, Dimension::Overworld)
            .expect("chunk du lampadaire");
        let lx = (-132i32).rem_euclid(16) as usize;
        let lz = (-34i32).rem_euclid(16) as usize;
        let state = lamp.get_state(lx, 67 + 64, lz);
        assert!(
            crate::world::block::state_name(state).contains("glowstone"),
            "état du lampadaire : {}",
            crate::world::block::state_name(state)
        );
        // La lumière Anvil doit avoir été importée (glowstone = blocklight 15).
        assert!(
            lamp.block_light(lx, 67 + 64, lz) > 0,
            "blocklight importée attendue près du glowstone"
        );
    }

    #[test]
    fn world_loads_java_chunks() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let seed = java.level.seed;
        let mut world =
            crate::world::world::World::with_seed_and_dimension_i64(seed, Dimension::Overworld);
        world.java_world = Some(Arc::new(java));
        let chunk = world.get_or_create_chunk(-9, -2);
        let chunk = chunk.lock().unwrap();
        let lx = (-133i32).rem_euclid(16) as usize;
        let lz = (-31i32).rem_euclid(16) as usize;
        let state = chunk.get_state(lx, 68 + 64, lz);
        assert!(
            crate::world::block::state_name(state).contains("nether_portal"),
            "état importé : {}",
            crate::world::block::state_name(state)
        );
    }

    /// Parité du **terrain de base** (NOISE → SURFACE → CARVERS) sur le chunk
    /// naturel (0,0), avec la graine 64 bits.
    ///
    /// On compare uniquement les blocs certains d'être du terrain :
    /// `stone`, `deepslate`, `bedrock` et l'eau **de niveau 0** (aquifère).
    /// Les minerais, le tuf, la diorite, l'andésite, le granite, la glace, etc.
    /// sont des **features** : `get_or_create_chunk` ne décore pas, et le chunk
    /// Java a été tické (eau qui coule, obsidienne sur lave). Ils sont couverts
    /// par le diagnostic `features_diagnostic_sur_chunk_0_0` (M4).
    #[test]
    fn terrain_core_64bit_seed_matches_java_chunk_0_0() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let imported = java
            .load_chunk(0, 0, Dimension::Overworld)
            .expect("chunk (0,0) full");
        let seed = java.level.seed;
        let mut world = crate::world::world::World::with_seed_i64(seed);
        let generated = world.get_or_create_chunk(0, 0);
        let generated = generated.lock().unwrap();

        let is_core = |state: u16| {
            let name =
                crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
            match name {
                "stone" | "deepslate" | "bedrock" => true,
                // L'eau d'aquifère est de niveau 0 ; les niveaux 1..8 sont des
                // fluides tickés (post-génération), pas du terrain.
                "water" => crate::world::block::property(state, "level") == Some("0"),
                _ => false,
            }
        };
        let name = |state: u16| {
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state))
        };

        let mut total = 0usize;
        let mut mismatches = 0usize;
        let mut examples: Vec<String> = Vec::new();
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..CHUNK_SIZE_Y {
                    let a = imported.get_state(x, y, z);
                    let b = generated.get_state(x, y, z);
                    // On ne compare que les positions où **Java** est du
                    // terrain de base : si Java a du tuf/minerai (feature),
                    // l'engine y a le terrain sous-jacent et ce n'est pas une
                    // divergence de terrain.
                    if is_core(a) {
                        total += 1;
                        if crate::world::block::block_of_state(a)
                            != crate::world::block::block_of_state(b)
                        {
                            mismatches += 1;
                            if examples.len() < 12 {
                                examples.push(format!(
                                    "({x},{y},{z}) java={} engine={}",
                                    name(a),
                                    name(b)
                                ));
                            }
                        }
                    }
                }
            }
        }
        assert!(
            total > 1000,
            "trop peu de blocs de terrain comparés : {total}"
        );
        assert_eq!(
            mismatches, 0,
            "terrain de base divergent : {mismatches}/{total} — exemples : {examples:?}"
        );
    }

    /// **Diagnostic** (M4) de l'écart avec la décoration : minerais, tuf,
    /// diorite/andésite/granite, glace, fluides tickés. Le chunk Java contient
    /// les features et a été tické ; `get_or_create_chunk` ne décore pas.
    #[ignore = "diagnostic décoration/fluides tickés (M4)"]
    #[test]
    fn features_diagnostic_sur_chunk_0_0() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let imported = java
            .load_chunk(0, 0, Dimension::Overworld)
            .expect("chunk (0,0) full");
        let mut world = crate::world::world::World::with_seed_i64(java.level.seed);
        let generated = world.get_or_create_chunk(0, 0);
        let generated = generated.lock().unwrap();
        let name = |state: u16| {
            crate::minecraft_data::block_name(crate::world::block::block_of_state(state))
        };
        let mut mismatches = 0usize;
        let mut examples: Vec<String> = Vec::new();
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..CHUNK_SIZE_Y {
                    let a = imported.get_state(x, y, z);
                    let b = generated.get_state(x, y, z);
                    if crate::world::block::block_of_state(a)
                        != crate::world::block::block_of_state(b)
                    {
                        mismatches += 1;
                        if examples.len() < 12 {
                            examples.push(format!(
                                "({x},{y},{z}) java={} engine={}",
                                name(a),
                                name(b)
                            ));
                        }
                    }
                }
            }
        }
        eprintln!(
            "[JAVA] diagnostic features chunk (0,0) : {mismatches}/98304 — exemples : {examples:?}"
        );
    }

    /// M2 phase 1 : les données brutes non décodées sont conservées.
    #[test]
    fn java_chunk_preserves_block_entities_and_heightmaps() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        // Spawner de mineshaft à (-40,-28,-303) → chunk (-3,-19).
        let chunk = java
            .load_chunk(-3, -19, Dimension::Overworld)
            .expect("chunk avec block entity");
        let data = chunk.java_data().expect("enveloppe Java attachée");
        assert!(
            data.block_entities.iter().any(|be| {
                be.get("id").and_then(|t| t.as_str()) == Some("minecraft:mob_spawner")
            }),
            "spawner brut attendu, {} entrées",
            data.block_entities.len()
        );
        assert!(data.heightmaps.is_some(), "heightmaps brutes conservées");
        assert_eq!(data.source.data_version, JAVA_DATA_VERSION);
        assert!(data.source.region.ends_with("r.-1.-1.mca"));
        assert!(
            data.unmapped_palette.is_empty(),
            "palette non reconnue : {:?}",
            data.unmapped_palette
        );
    }

    /// M2 phase 1 : les entités des régions `entities/` sont lisibles et
    /// conservées brutes (215 entités / 25 types dans le corpus).
    #[test]
    fn java_entities_are_preserved_raw() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let entities = java.all_entities();
        assert_eq!(entities.len(), 215, "entités du corpus");
        let mut types: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for e in &entities {
            if let Some(id) = e.get("id").and_then(|t| t.as_str()) {
                types.insert(id);
            }
        }
        assert_eq!(types.len(), 25, "types d'entités : {types:?}");
        assert!(types.contains("minecraft:chest_minecart"));
        assert!(types.contains("minecraft:item"));
        assert!(types.contains("minecraft:zombie"));
        // Le NBT brut (Pos, Health, UUID…) doit rester accessible.
        assert!(entities.iter().all(|e| e.get("Pos").is_some()));
    }

    /// M2 : les mobs/items connus sont convertibles ; les bateaux/wagonnets
    /// sont désormais instanciés eux aussi (leur inventaire Java est conservé),
    /// les blocs tombants restent bruts.
    #[test]
    fn java_spawnable_entities_whitelist() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let entities = java.spawnable_entities();
        assert!(
            entities.len() > 150,
            "entités convertibles : {}",
            entities.len()
        );
        assert!(
            entities.iter().any(|e| e.id == "minecraft:chest_minecart"),
            "les wagonnets sont instanciés pour conserver leur inventaire"
        );
        assert!(
            entities
                .iter()
                .any(|e| e.id == "minecraft:zombie" && e.health.is_some()),
            "zombie avec Health"
        );
        let item = entities
            .iter()
            .find(|e| e.id == "minecraft:item")
            .expect("item au sol");
        assert!(item.item.is_some(), "Item/Count conservés");
        assert!(
            item.pos.y > 0.0 && item.pos.y < 384.0,
            "Y moteur dans 0..383 : {}",
            item.pos.y
        );
    }

    /// Les véhicules du corpus sont exposés séparément (préservés, non
    /// instanciés) et portent leur UUID.
    #[test]
    fn preserved_entities_corpus() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let preserved = java.preserved_entities();
        assert!(
            preserved.iter().any(|e| e.id == "minecraft:chest_minecart"),
            "wagonnet coffre du corpus préservé"
        );
        assert!(
            preserved.iter().all(|e| e.uuid.is_some()),
            "UUID Java conservé"
        );
    }

    /// Variantes Vanilla des entités préservées (véhicules + bouchon).
    #[test]
    fn preserved_entity_whitelist_variants() {
        for id in [
            "minecraft:boat",
            "minecraft:oak_boat",
            "minecraft:oak_chest_boat",
            "minecraft:bamboo_raft",
            "minecraft:bamboo_chest_raft",
            "minecraft:minecart",
            "minecraft:chest_minecart",
            "minecraft:furnace_minecart",
            "minecraft:hopper_minecart",
            "minecraft:tnt_minecart",
            "minecraft:spawner_minecart",
            "minecraft:command_block_minecart",
            "minecraft:fishing_bobber",
        ] {
            assert!(is_preserved_entity(id), "{id} doit être préservé");
        }
        for id in [
            "minecraft:zombie",
            "minecraft:item",
            "minecraft:armor_stand",
        ] {
            assert!(!is_preserved_entity(id), "{id} n'est pas un véhicule");
        }
    }

    /// Les 14 items au sol du corpus sont parsés avec leur pile (`Item`).
    #[test]
    fn java_spawnable_items_parse() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let items: Vec<JavaEntity> = java
            .spawnable_entities()
            .into_iter()
            .filter(|e| e.id == "minecraft:item")
            .collect();
        assert_eq!(items.len(), 14, "items au sol du corpus");
        assert!(items.iter().all(|e| e.item.is_some()));
        assert!(items
            .iter()
            .any(|e| e.item.as_ref().unwrap().0.contains("azalea")));
    }

    /// M2 phase 1 : les ticks planifiés bruts sont conservés.
    #[test]
    fn java_chunk_preserves_scheduled_ticks() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        // Tick de feu à (-80,-54,48) → chunk (-5,3).
        let chunk = java
            .load_chunk(-5, 3, Dimension::Overworld)
            .expect("chunk avec ticks planifiés");
        let data = chunk.java_data().expect("enveloppe Java attachée");
        assert!(
            !data.block_ticks.is_empty(),
            "ticks blocs bruts attendus (block_ticks)"
        );
        let first = &data.block_ticks[0];
        assert!(first.get("i").and_then(|t| t.as_str()).is_some());
        assert!(first.get("t").is_some(), "échéance brute conservée");
        assert!(first.get("x").is_some() && first.get("z").is_some());
    }

    #[test]
    fn nether_end_export_import_roundtrip_preserves_y() {
        data();
        use crate::world::block::default_state;
        use crate::world::chunk::{BLOCK_GRASS_BLOCK, BLOCK_STONE};
        for dimension in [Dimension::Nether, Dimension::End] {
            let mut original = Chunk::new(0, 0);
            // Nether/End : `min_y = 0`, Y monde == Y local moteur.
            // Y monde 0 et 255 (dernier bloc de la hauteur 256).
            original.set_block(3, 0, 7, default_state(BLOCK_STONE));
            original.set_block(4, 255, 7, default_state(BLOCK_GRASS_BLOCK));

            let root = crate::world::java_chunk_export::export_chunk_nbt(&original, dimension, 0);
            let imported = import_chunk(
                0,
                0,
                &nbt::Root::new(root),
                Path::new("test_worlds/roundtrip"),
                0,
                dimension.min_y(),
            )
            .expect("chunk exporté réimportable");
            assert_eq!(
                imported.get_state(3, 0, 7),
                original.get_state(3, 0, 7),
                "{dimension:?} : Y monde 0"
            );
            assert_eq!(
                imported.get_state(4, 255, 7),
                original.get_state(4, 255, 7),
                "{dimension:?} : Y monde 255"
            );
            // Aucun bloc fantôme décalé de 64 vers le bas/le haut.
            assert_eq!(imported.get_state(3, 64, 7), BLOCK_AIR);
        }
    }

    #[test]
    fn unknown_block_is_quarantined_without_dropping_known_sections() {
        data();
        let section = |y: i32, name: &str| {
            Tag::Compound(vec![
                ("Y".to_string(), Tag::Int(y)),
                (
                    "block_states".to_string(),
                    Tag::Compound(vec![(
                        "palette".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![(
                                "Name".to_string(),
                                Tag::String(name.to_string()),
                            )])],
                        },
                    )]),
                ),
            ])
        };
        let root = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(JAVA_DATA_VERSION)),
            ("xPos".to_string(), Tag::Int(0)),
            ("zPos".to_string(), Tag::Int(0)),
            ("Status".to_string(), Tag::String("minecraft:full".into())),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        section(0, "minecraft:stone"),
                        section(1, "mythic:unknown_block"),
                    ],
                },
            ),
        ]);
        let chunk = import_chunk(
            0,
            0,
            &nbt::Root::new(root),
            Path::new("test_worlds/unknown"),
            0,
            -64,
        )
        .expect("chunk lisible");
        // La section connue reste intacte ; l'inconnue devient de l'air mais
        // est signalée (elle n'est pas écrite par le moteur, la source Anvil
        // reste la vérité pour un export).
        assert_eq!(
            chunk.get_state(0, 64, 0),
            crate::world::block::default_state(crate::minecraft_data::id_by_name("stone").unwrap())
        );
        assert_eq!(chunk.get_state(0, 80, 0), BLOCK_AIR);
        let data = chunk.java_data().expect("données Java");
        assert_eq!(data.unmapped_palette, vec!["mythic:unknown_block"]);
    }

    #[test]
    fn partial_chunks_are_not_imported() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        // Chunk de bordure `structure_starts` : pas de chunk full → None.
        // On cherche un chunk non-full via l'API pour ne pas coder en dur.
        let mut found_partial = false;
        'outer: for cx in -16..16 {
            for cz in -16..16 {
                if java.load_chunk(cx, cz, Dimension::Overworld).is_none() {
                    // On ne peut pas distinguer absent/partiel ici ; le test
                    // vérifie au moins qu'aucun panic ne se produit.
                    found_partial = true;
                    break 'outer;
                }
            }
        }
        assert!(found_partial, "au moins un chunk absent/partiel attendu");
    }

    // ── Découverte des dimensions custom (lecture seule) ────────────────────

    fn temp_dimension_world(tag: &str) -> PathBuf {
        let tmp = std::env::temp_dir().join(format!(
            "mc-java-dim-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        tmp
    }

    /// Construit un `JavaWorld` sans `level.dat` : la découverte des
    /// dimensions ne dépend que de `dir` et des clés déclarées.
    fn java_world_at(dir: &Path, dimension_keys: Vec<String>) -> JavaWorld {
        JavaWorld {
            dir: dir.to_path_buf(),
            level: JavaLevel {
                name: "test".to_string(),
                seed: 0,
                data_version: JAVA_DATA_VERSION,
                game_mode: 0,
                difficulty: 2,
                allow_commands: false,
                last_played: 0,
                player_pos: None,
                player_dimension: None,
                spawn: None,
                world_type: 0,
            },
            player: None,
            regions: Mutex::new(HashMap::new()),
            dimension_keys,
            dimension_types: HashMap::new(),
        }
    }

    /// Un dossier custom avec `region` + `entities` + `data` est découvert,
    /// y compris un chemin imbriqué ; les Vanilla restent en tête.
    #[test]
    fn custom_dimensions_discovered_from_disk() {
        let root = temp_dimension_world("scan");
        let foo = root.join("dimensions/minecraft/custom/foo");
        std::fs::create_dir_all(foo.join("region")).unwrap();
        std::fs::create_dir_all(foo.join("entities")).unwrap();
        std::fs::create_dir_all(foo.join("data")).unwrap();
        std::fs::write(foo.join("region/r.0.0.mca"), b"pas un vrai mca").unwrap();
        std::fs::create_dir_all(root.join("dimensions/example_pack/deep/nested/region")).unwrap();
        // Dimension matérialisée par ses seules entités.
        std::fs::create_dir_all(root.join("dimensions/minecraft/custom/foo2/entities")).unwrap();

        let java = java_world_at(&root, Vec::new());
        let infos = java.dimension_infos();
        let keys: Vec<&str> = infos.iter().map(|info| info.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "minecraft:overworld",
                "minecraft:the_nether",
                "minecraft:the_end",
                "example_pack:deep/nested",
                "minecraft:custom/foo",
                "minecraft:custom/foo2",
            ],
            "dimensions : {keys:?}"
        );

        let vanilla: Vec<&JavaDimensionInfo> = infos.iter().filter(|info| info.builtin).collect();
        assert_eq!(vanilla.len(), 3);

        let custom = infos
            .iter()
            .find(|info| info.key == "minecraft:custom/foo")
            .expect("dimension custom découverte");
        assert!(!custom.builtin);
        assert_eq!(custom.region_dir, foo.join("region"));
        assert_eq!(custom.entity_dir, foo.join("entities"));
        assert_eq!(custom.data_dir, foo.join("data"));

        assert_eq!(
            java.region_dir_for_key("minecraft:custom/foo"),
            Some(foo.join("region"))
        );
        assert_eq!(
            java.entity_dir_for_key("minecraft:custom/foo"),
            Some(foo.join("entities"))
        );
        assert_eq!(
            java.data_dir_for_key("minecraft:custom/foo"),
            Some(foo.join("data"))
        );
        assert_eq!(
            java.region_dir_for_key("example_pack:deep/nested"),
            Some(root.join("dimensions/example_pack/deep/nested/region"))
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// Les clés `WorldGenSettings.dimensions` sont exposées même sans dossier
    /// sur disque ; les doublons et clés invalides sont ignorés.
    #[test]
    fn declared_dimension_keys_are_exposed() {
        let root = temp_dimension_world("declared");
        let java = java_world_at(
            &root,
            vec![
                "minecraft:declared/only".to_string(),
                "minecraft:overworld".to_string(),
                "bad:../../etc".to_string(),
            ],
        );
        let infos = java.dimension_infos();
        let declared = infos
            .iter()
            .find(|info| info.key == "minecraft:declared/only")
            .expect("clé déclarée exposée");
        assert!(!declared.builtin);
        assert_eq!(
            declared.region_dir,
            root.join("dimensions/minecraft/declared/only/region")
        );
        assert_eq!(
            infos
                .iter()
                .filter(|info| info.key == "minecraft:overworld")
                .count(),
            1,
            "pas de doublon Vanilla"
        );
        assert!(
            !infos.iter().any(|info| info.key.contains("..")),
            "clé traversante ignorée : {infos:?}"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// Les clés Vanilla gardent leurs dossiers historiques (`DIM-1`/`DIM1`).
    #[test]
    fn vanilla_keys_still_resolve() {
        let root = temp_dimension_world("vanilla");
        let java = java_world_at(&root, Vec::new());

        assert_eq!(
            java.region_dir_for_key("minecraft:overworld"),
            Some(root.join("region"))
        );
        assert_eq!(
            java.region_dir_for_key("minecraft:the_nether"),
            Some(root.join("DIM-1/region"))
        );
        assert_eq!(
            java.region_dir_for_key("minecraft:the_end"),
            Some(root.join("DIM1/region"))
        );
        assert_eq!(
            java.entity_dir_for_key("minecraft:the_nether"),
            Some(root.join("DIM-1/entities"))
        );
        assert_eq!(
            java.data_dir_for_key("minecraft:overworld"),
            Some(root.join("data"))
        );
        assert_eq!(
            java.data_dir_for_key("minecraft:the_end"),
            Some(root.join("DIM1/data"))
        );

        for dimension in [Dimension::Overworld, Dimension::Nether, Dimension::End] {
            assert_eq!(
                java.region_dir_for_key(dimension.key()),
                Some(java.region_dir(dimension))
            );
            assert_eq!(
                java.entity_dir_for_key(dimension.key()),
                Some(java.entity_region_dir(dimension))
            );
        }
        let infos = java.dimension_infos();
        assert_eq!(infos.len(), 3, "uniquement les trois Vanilla");
        assert!(infos.iter().all(|info| info.builtin));

        std::fs::remove_dir_all(&root).ok();
    }

    /// Aucune clé traversante (ou mal formée) ne produit de chemin.
    #[test]
    fn dimension_key_traversal_rejected() {
        let root = temp_dimension_world("traversal");
        let java = java_world_at(&root, Vec::new());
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
            assert_eq!(java.region_dir_for_key(key), None, "clé {key:?}");
            assert_eq!(java.entity_dir_for_key(key), None, "clé {key:?}");
            assert_eq!(java.data_dir_for_key(key), None, "clé {key:?}");
        }
        // Formes valides, y compris chemin imbriqué.
        assert!(java.region_dir_for_key("minecraft:a/b/c").is_some());
        assert!(java.data_dir_for_key("my_pack:dim_1").is_some());

        std::fs::remove_dir_all(&root).ok();
    }

    /// Les listes Overworld ne fusionnent jamais les entités d'une dimension
    /// custom.
    #[test]
    fn overworld_lists_ignore_custom_dimensions() {
        let root = temp_dimension_world("isolated");
        let custom = root.join("dimensions/minecraft/custom/isolated");
        std::fs::create_dir_all(custom.join("region")).unwrap();
        std::fs::create_dir_all(custom.join("entities")).unwrap();
        std::fs::write(custom.join("region/r.0.0.mca"), b"pas un vrai mca").unwrap();
        std::fs::write(custom.join("entities/r.0.0.mca"), b"pas un vrai mca").unwrap();

        let java = java_world_at(&root, Vec::new());
        assert!(
            java.dimension_infos()
                .iter()
                .any(|info| info.key == "minecraft:custom/isolated"),
            "dimension custom découverte"
        );
        assert!(java.all_entities().is_empty(), "entités custom exclues");
        assert!(
            java.all_block_entities().is_empty(),
            "block entities custom exclues"
        );
        assert!(java.spawnable_entities().is_empty());
        assert!(
            !java
                .region_dir(Dimension::Overworld)
                .starts_with(root.join("dimensions")),
            "l'Overworld garde son dossier racine"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    // ── DimensionType + chargement par clé ─────────────────────────────────

    /// Écrit un `level.dat` minimal (DataVersion 3465) avec les dimensions
    /// déclarées fournies.
    fn write_level_with_dimensions(dir: &Path, dimensions: Vec<(String, Tag)>) {
        let data = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(JAVA_DATA_VERSION)),
            ("LevelName".to_string(), Tag::String("custom".into())),
            (
                "WorldGenSettings".to_string(),
                Tag::Compound(vec![
                    ("seed".to_string(), Tag::Long(42)),
                    ("dimensions".to_string(), Tag::Compound(dimensions)),
                ]),
            ),
        ]);
        std::fs::write(
            dir.join("level.dat"),
            mc_anvil::nbt::write_gzip(&mc_anvil::nbt::Root::new(Tag::Compound(vec![(
                "Data".to_string(),
                data,
            )])))
            .unwrap(),
        )
        .unwrap();
    }

    fn inline_type(min_y: i32, height: i32, ultrawarm: bool, skylight: bool, effects: &str) -> Tag {
        Tag::Compound(vec![
            ("min_y".to_string(), Tag::Int(min_y)),
            ("height".to_string(), Tag::Int(height)),
            ("coordinate_scale".to_string(), Tag::Double(8.0)),
            (
                "ultrawarm".to_string(),
                Tag::Byte(if ultrawarm { 1 } else { 0 }),
            ),
            (
                "has_skylight".to_string(),
                Tag::Byte(if skylight { 1 } else { 0 }),
            ),
            ("effects".to_string(), Tag::String(effects.to_string())),
        ])
    }

    #[test]
    fn dimension_types_parse_inline_string_and_json() {
        let root = temp_dimension_world("types");
        write_level_with_dimensions(
            &root,
            vec![
                (
                    "test:inline".to_string(),
                    Tag::Compound(vec![(
                        "type".to_string(),
                        inline_type(-64, 384, true, false, "minecraft:the_nether"),
                    )]),
                ),
                (
                    "test:from_json".to_string(),
                    Tag::Compound(vec![(
                        "type".to_string(),
                        Tag::String("test_pack:custom".into()),
                    )]),
                ),
                (
                    "test:too_tall".to_string(),
                    Tag::Compound(vec![(
                        "type".to_string(),
                        inline_type(-64, 512, false, true, "minecraft:overworld"),
                    )]),
                ),
            ],
        );
        let pack = root.join("datapacks/pack/data/test_pack/dimension_type");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(
            pack.join("custom.json"),
            r#"{"min_y":0,"height":128,"coordinate_scale":8.0,"ultrawarm":true,"has_skylight":false,"effects":"minecraft:the_nether"}"#,
        )
        .unwrap();

        let java = JavaWorld::open(&root).expect("monde lisible");
        let inline = java
            .dimension_info(DimensionKey::parse("test:inline").unwrap())
            .expect("type inline");
        assert_eq!(inline.dimension_type.min_y, -64);
        assert_eq!(inline.dimension_type.height, 384);
        assert!(inline.dimension_type.ultrawarm);
        assert!(!inline.dimension_type.skylight);
        assert_eq!(inline.dimension_type.effects, "minecraft:the_nether");
        assert!(inline.dimension_type.storage_supported());

        let json = java
            .dimension_info(DimensionKey::parse("test:from_json").unwrap())
            .expect("type JSON");
        assert_eq!(json.dimension_type.min_y, 0);
        assert_eq!(json.dimension_type.height, 128);
        assert_eq!(json.dimension_type.coordinate_scale, 8.0);
        assert!(json.dimension_type.ultrawarm);

        // Stockage hors `-64..320` : la dimension est refusée.
        assert!(
            java.dimension_info(DimensionKey::parse("test:too_tall").unwrap())
                .is_none(),
            "height 512 doit être rejetée"
        );
        assert!(!java
            .dimension_infos()
            .iter()
            .any(|info| info.key == "test:too_tall"));

        // Bornes exactes du stockage moteur.
        let mut boundary = JavaDimensionType::builtin(Dimension::Overworld);
        boundary.min_y = 0;
        boundary.height = 320;
        assert!(boundary.storage_supported(), "0..320 accepté");
        boundary.min_y = 1;
        assert!(!boundary.storage_supported(), "1..321 refusé");
        boundary.min_y = -65;
        boundary.height = 384;
        assert!(!boundary.storage_supported(), "min_y < -64 refusé");

        std::fs::remove_dir_all(&root).ok();
    }

    fn full_chunk_nbt(chunk_x: i32, chunk_z: i32, stone: bool) -> mc_anvil::nbt::Root {
        let sections = if stone {
            vec![Tag::Compound(vec![
                ("Y".to_string(), Tag::Int(0)),
                (
                    "block_states".to_string(),
                    Tag::Compound(vec![(
                        "palette".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![(
                                "Name".to_string(),
                                Tag::String("minecraft:stone".into()),
                            )])],
                        },
                    )]),
                ),
            ])]
        } else {
            Vec::new()
        };
        mc_anvil::nbt::Root::new(Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(JAVA_DATA_VERSION)),
            ("xPos".to_string(), Tag::Int(chunk_x)),
            ("zPos".to_string(), Tag::Int(chunk_z)),
            ("Status".to_string(), Tag::String("minecraft:full".into())),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: sections,
                },
            ),
        ]))
    }

    fn custom_world_with_chunk(tag: &str) -> (PathBuf, JavaWorld, DimensionKey) {
        let root = temp_dimension_world(tag);
        let base = root.join("dimensions/test/custom");
        std::fs::create_dir_all(base.join("region")).unwrap();
        std::fs::create_dir_all(base.join("entities")).unwrap();
        let key = DimensionKey::parse("test:custom").unwrap();
        mc_anvil::region::write_region(
            base.join("region/r.0.0.mca"),
            &[mc_anvil::region::ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 1,
                nbt: full_chunk_nbt(0, 0, true),
            }],
        )
        .unwrap();
        let zombie = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:zombie".into())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(1.5), Tag::Double(70.0), Tag::Double(2.5)],
                },
            ),
            ("UUID".to_string(), Tag::IntArray(vec![1, 2, 3, 4])),
        ]);
        mc_anvil::region::write_region(
            base.join("entities/r.0.0.mca"),
            &[mc_anvil::region::ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 1,
                nbt: mc_anvil::nbt::Root::new(Tag::Compound(vec![
                    ("DataVersion".to_string(), Tag::Int(JAVA_DATA_VERSION)),
                    ("Position".to_string(), Tag::IntArray(vec![0, 0])),
                    (
                        "Entities".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![zombie],
                        },
                    ),
                ])),
            }],
        )
        .unwrap();
        let java = java_world_at(&root, vec!["test:custom".to_string()]);
        (root, java, key)
    }

    #[test]
    fn custom_chunks_and_entities_load_by_key() {
        data();
        let (root, java, key) = custom_world_with_chunk("load");
        let info = java.dimension_info(key).expect("type custom par défaut");
        assert!(!info.builtin);
        assert_eq!(info.region_dir, root.join("dimensions/test/custom/region"));
        assert_eq!(
            info.entity_dir,
            root.join("dimensions/test/custom/entities")
        );
        assert!(java
            .dimension_info(key)
            .unwrap()
            .dimension_type
            .storage_supported());

        let chunk = java.load_chunk_by_key(0, 0, key).expect("chunk custom");
        assert_eq!(
            chunk.get_block(0, 64, 0),
            crate::world::block::default_state(1)
        );
        assert!(chunk.java_data().is_some());

        let entities = java.spawnable_entities_by_key(key);
        assert_eq!(entities.len(), 1, "zombie custom importé");
        assert_eq!(entities[0].id, "minecraft:zombie");
        let raw = java
            .load_entity_chunk_by_key(0, 0, key)
            .expect("entités custom");
        assert_eq!(raw.len(), 1);

        // L'Overworld ne voit rien de cette dimension.
        assert!(java.load_chunk(0, 0, Dimension::Overworld).is_none());
        assert!(java.spawnable_entities().is_empty());

        // Chemins relatifs utilisés par l'export.
        assert_eq!(
            java.region_rel_dir_for_key(key.as_str()).as_deref(),
            Some("dimensions/test/custom/region")
        );
        assert_eq!(
            java.entity_rel_dir_for_key(key.as_str()).as_deref(),
            Some("dimensions/test/custom/entities")
        );
        assert_eq!(
            java.data_rel_dir_for_key(key.as_str()).as_deref(),
            Some("dimensions/test/custom/data")
        );
        assert_eq!(
            java.poi_rel_dir_for_key(key.as_str()).as_deref(),
            Some("dimensions/test/custom/poi")
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// Un chunk custom absent ne déclenche **jamais** le worldgen : il reste
    /// vide (void).
    #[test]
    fn missing_custom_chunk_stays_void() {
        data();
        let (_root, java, key) = custom_world_with_chunk("void");
        let mut world = crate::world::world::World::with_seed_and_dimension_key_i64(42, key);
        assert!(world.is_custom_dimension());
        assert_eq!(world.dimension_key, key);
        world.java_world = Some(Arc::new(java));

        let loaded = world.get_or_create_chunk(0, 0);
        assert!(loaded.lock().unwrap().java_data().is_some(), "chunk Anvil");

        let void = world.get_or_create_chunk(5, 5);
        let void = void.lock().unwrap();
        assert!(void.java_data().is_none(), "chunk void sans source");
        for y in [0usize, 64, 128, 383] {
            assert_eq!(void.get_state(0, y, 0), BLOCK_AIR, "void à y={y}");
        }
        drop(void);
        // Aucun chunk voisin n'a été généré par cette requête.
        assert!(!world.chunks.contains_key(&(6, 5)));

        // Même sans source Java attachée, une dimension custom ne génère rien.
        let mut bare = crate::world::world::World::with_seed_and_dimension_key_i64(42, key);
        bare.update_around_player(cgmath::Point3::new(0.5, 64.0, 0.5));
        assert!(!bare.chunks.is_empty());
        for (_, chunk) in &bare.chunks {
            let chunk = chunk.lock().unwrap();
            assert!(chunk.java_data().is_none());
            assert_eq!(chunk.get_state(0, 64, 0), BLOCK_AIR);
        }

        std::fs::remove_dir_all(&_root).ok();
    }

    /// Les variantes builtins restent byte-identiques (mêmes emplacements et
    /// mêmes entités que les méthodes `_dim`).
    #[test]
    fn builtin_key_methods_delegate_identically() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        data();
        let java = JavaWorld::open(&dir).unwrap();
        let nether = DimensionKey::NETHER;
        assert_eq!(
            java.load_chunk_by_key(0, 0, nether).is_some(),
            java.load_chunk(0, 0, Dimension::Nether).is_some()
        );
        assert_eq!(
            java.all_entities_by_key(nether).len(),
            java.all_entities_dim(Dimension::Nether).len()
        );
        assert_eq!(
            java.region_rel_dir_for_key(nether.as_str()).as_deref(),
            Some("DIM-1/region")
        );
        assert_eq!(
            java.entity_rel_dir_for_key(DimensionKey::END.as_str())
                .as_deref(),
            Some("DIM1/entities")
        );
        assert_eq!(
            java.entity_rel_dir_for_key(DimensionKey::OVERWORLD.as_str())
                .as_deref(),
            Some("entities")
        );
    }

    /// Les POI Java (`poi/`, `DIM-1/poi`, `dimensions/.../poi`) sont lus en
    /// lecture seule et exposés au `PoiManager` moteur (`y` converti en y
    /// moteur).
    #[test]
    fn java_pois_are_read_and_imported_into_manager() {
        data();
        let root = temp_dimension_world("poi");
        mc_anvil::poi::write_poi(
            &root,
            &[
                mc_anvil::poi::PoiRecordEdit {
                    x: 10,
                    y: 64,
                    z: 10,
                    kind: "minecraft:home".into(),
                    free_tickets: 1,
                    poi: "poi".into(),
                },
                mc_anvil::poi::PoiRecordEdit {
                    x: 12,
                    y: 64,
                    z: 10,
                    kind: "minecraft:cartographer".into(),
                    free_tickets: 1,
                    poi: "poi".into(),
                },
                mc_anvil::poi::PoiRecordEdit {
                    x: 1,
                    y: 64,
                    z: 1,
                    kind: "mod:unknown_poi".into(),
                    free_tickets: 0,
                    poi: "poi".into(),
                },
                mc_anvil::poi::PoiRecordEdit {
                    x: 3,
                    y: 70,
                    z: 3,
                    kind: "minecraft:nether_portal".into(),
                    free_tickets: 0,
                    poi: "DIM-1/poi".into(),
                },
                mc_anvil::poi::PoiRecordEdit {
                    x: 4,
                    y: 80,
                    z: 4,
                    kind: "minecraft:meeting".into(),
                    free_tickets: 32,
                    poi: "dimensions/test/custom/poi".into(),
                },
            ],
        )
        .unwrap();

        let java = java_world_at(&root, Vec::new());
        assert_eq!(java.poi_records_by_key(DimensionKey::OVERWORLD).len(), 3);
        let nether = java.poi_records_by_key(DimensionKey::NETHER);
        assert_eq!(nether.len(), 1);
        assert_eq!(nether[0].kind, "minecraft:nether_portal");
        let custom = DimensionKey::parse("test:custom").unwrap();
        assert_eq!(java.poi_records_by_key(custom).len(), 1);

        let mut world =
            crate::world::world::World::with_seed_and_dimension_i64(42, Dimension::Overworld);
        world.java_world = Some(Arc::new(java));
        // Le type inconnu (`mod:...`) est ignoré ; home + cartographer importés.
        assert_eq!(world.load_java_pois(), 2);
        let home = world
            .pois()
            .get(crate::world::gen::feature::Pos::new(10, 128, 10))
            .expect("lit importé (y Java 64 → moteur 128)");
        assert_eq!(home.kind, crate::world::poi::PoiType::Home);
        assert_eq!(home.free_tickets, 1);
        let job = world
            .pois()
            .get(crate::world::gen::feature::Pos::new(12, 128, 10))
            .expect("établi importé");
        assert_eq!(job.kind, crate::world::poi::PoiType::JobSite);
        // Idempotent : un second import n'ajoute rien.
        assert_eq!(world.load_java_pois(), 0);

        std::fs::remove_dir_all(&root).ok();
    }
}
