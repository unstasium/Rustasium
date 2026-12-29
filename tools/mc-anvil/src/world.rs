//! Opérations monde : inspection, vérification, aller-retour NBT, patch d'un bloc.
//!
//! Toutes les opérations d'écriture travaillent sur une **copie** du monde.
//! Le corpus source est ouvert en lecture seule.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::chunk::Chunk;
use crate::level_edit::{self, LevelEdit};
use crate::nbt::{self, Root, Tag};
use crate::region::{self, ChunkRecord, RegionFile};

pub struct World {
    pub dir: PathBuf,
}

/// Vérifie un dossier de stockage **relatif** au monde.
///
/// Builtins : `region`/`DIM-1/region`/`DIM1/region` (ou `entities`, `poi`…).
/// Custom : `dimensions/<namespace>/<path...>/<leaf>` où chaque composant est
/// non vide, sans `.`/`..`, antislash, NUL ni `:` ; aucun chemin absolu.
/// Un seul helper est partagé par les régions, entités, POI et chunks neufs.
pub fn valid_storage_dir(rel: &str, leaf: &str) -> bool {
    let builtin = match leaf {
        "region" => matches!(rel, "region" | "DIM-1/region" | "DIM1/region"),
        "entities" => matches!(rel, "entities" | "DIM-1/entities" | "DIM1/entities"),
        "poi" => matches!(rel, "poi" | "DIM-1/poi" | "DIM1/poi"),
        _ => false,
    };
    if builtin {
        return true;
    }
    if rel.contains('\\') || rel.contains('\0') || rel.starts_with('/') {
        return false;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    // dimensions / namespace / path... / leaf
    if parts.len() < 4 || parts[0] != "dimensions" || parts[parts.len() - 1] != leaf {
        return false;
    }
    let namespace = parts[1];
    if namespace.is_empty()
        || namespace == "."
        || namespace == ".."
        || !namespace
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return false;
    }
    parts[2..parts.len() - 1].iter().all(|part| {
        !part.is_empty()
            && *part != "."
            && *part != ".."
            && !part.contains('\\')
            && !part.contains(':')
            && !part.contains('\0')
            && !Path::new(part).is_absolute()
    })
}

/// Une édition de bloc à appliquer lors de l'export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockEdit {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Nom complet Anvil (`minecraft:stone`).
    pub name: String,
    pub properties: Vec<(String, String)>,
    /// Dossier de région relatif au monde : `region` (Overworld),
    /// `DIM-1/region` (Nether), `DIM1/region` (End).
    pub region: String,
}

/// Une block entity à réécrire dans le NBT de son chunk (compound complet,
/// `id`/`x`/`y`/`z` inclus). Le remplacement se fait par position ; les entrées
/// inconnues du chunk sont conservées.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockEntityEdit {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// `region`, `DIM-1/region`, `DIM1/region`.
    pub region: String,
    pub nbt: Tag,
}

/// Une block entity à retirer du NBT de son chunk. La suppression se fait par
/// position (`x`/`y`/`z`) ; les autres entrées du chunk sont conservées.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockEntityRemove {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// `region`, `DIM-1/region`, `DIM1/region`.
    pub region: String,
}

/// Un chunk **entier** à écrire dans une région (chunk généré/exploré hors de
/// la source Anvil, ou remplacement d'un chunk partiel). Le compound `nbt`
/// doit être un `Chunk` 1.20.1 complet (`DataVersion` 3465, `xPos`/`zPos`
/// concordants).
///
/// Le chunk ne doit pas déjà exister en version `full` dans la source : la
/// planification refuse alors l'écriture pour ne jamais écraser un chunk
/// importé. Les régions absentes sont créées ; les chunks voisins sont
/// conservés tels quels.
#[derive(Clone, Debug, PartialEq)]
pub struct NewChunk {
    /// Coordonnée de chunk (`xPos`).
    pub x: i32,
    /// Coordonnée de chunk (`zPos`).
    pub z: i32,
    /// `region`, `DIM-1/region`, `DIM1/region`.
    pub region: String,
    /// Compound racine complet du chunk Anvil.
    pub nbt: Tag,
}

/// Une entité à réécrire dans une région `entities/` (compound complet,
/// `UUID`/`Pos` inclus).
#[derive(Clone, Debug, PartialEq)]
pub struct EntityEdit {
    /// Coordonnées monde de l'entité (pour choisir le chunk).
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// `entities`, `DIM-1/entities`, `DIM1/entities`.
    pub region: String,
    pub uuid: [i32; 4],
    pub nbt: Tag,
}

/// Entité à retirer (morte, désépawnée ou déplacée de chunk).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityRemove {
    /// Ancienne position monde (chunk d'origine).
    pub x: i32,
    pub z: i32,
    pub region: String,
    pub uuid: [i32; 4],
}

/// Une pile d'inventaire à réécrire. `raw` permet de conserver le NBT
/// d'origine (enchantements, nom, lore) quand la pile n'a pas changé.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerItem {
    pub slot: i32,
    pub id: String,
    pub count: u32,
    pub damage: i32,
    pub raw: Option<Tag>,
}

/// État joueur à réécrire dans `level.dat` et `playerdata/<uuid>.dat`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerEdit {
    /// UUID Java (4 ints) ; `None` = celui de `level.dat`/premier joueur.
    pub uuid: Option<[i32; 4]>,
    /// Position **monde** (`y` Java, pas le y moteur).
    pub pos: [f64; 3],
    /// `[yaw, pitch]` en degrés.
    pub rotation: [f32; 2],
    pub health: Option<f32>,
    pub food: Option<i32>,
    pub saturation: Option<f32>,
    pub exhaustion: Option<f32>,
    pub xp_level: Option<i32>,
    pub xp_progress: Option<f32>,
    pub xp_total: Option<i32>,
    /// `SelectedItemSlot` (0..=8) ; `None` conserve la valeur Java.
    pub selected_slot: Option<i32>,
    /// `Some` remplace l'inventaire ; `None` conserve l'inventaire Java.
    pub inventory: Option<Vec<PlayerItem>>,
    /// `Some` remplace la liste `EnderItems` (`Slot` 0..26) ; `None` conserve
    /// le NBT Java d'origine.
    pub ender_items: Option<Vec<PlayerItem>>,
    /// Dimension Java (`minecraft:overworld`, `the_nether`, `the_end`).
    pub dimension: Option<String>,
    /// `ShoulderEntityLeft` : `None` conserve le NBT d'origine ; un compound
    /// non vide remplace la clé, un compound vide la retire
    /// (`Player.addAdditionalSaveData`).
    pub shoulder_left: Option<Tag>,
    /// `ShoulderEntityRight` : même convention.
    pub shoulder_right: Option<Tag>,
    /// `warden_spawn_tracker` (`WardenSpawnTracker.CODEC` : compound
    /// `ticks_since_last_warning`/`warning_level`/`cooldown_ticks`) ; `None`
    /// conserve le NBT d'origine.
    pub warden_spawn_tracker: Option<Tag>,
    /// `LastDeathLocation` (`GlobalPos` : dimension + bloc en coordonnées
    /// **Java**) ; `None` conserve le NBT d'origine.
    pub last_death_location: Option<(String, [i32; 3])>,
}

#[derive(Default)]
pub struct Report {
    pub chunks: usize,
    pub full_chunks: usize,
    pub sections: usize,
    pub max_palette: usize,
    pub statuses: BTreeMap<String, usize>,
    pub block_entities: BTreeMap<String, usize>,
    pub entities: BTreeMap<String, usize>,
    pub poi: BTreeMap<String, usize>,
    pub block_ticks: usize,
    pub fluid_ticks: usize,
    pub scheduled_chunks: usize,
    pub heightmap_chunks: usize,
    pub light_both: usize,
    pub light_sky: usize,
    pub light_block: usize,
    pub light_none: usize,
    pub playerdata: usize,
    pub nbt_files: usize,
    pub json_files: usize,
    pub errors: Vec<String>,
}

impl Report {
    fn error(&mut self, msg: String) {
        if self.errors.len() < 50 {
            self.errors.push(msg);
        }
    }

    fn bump(map: &mut BTreeMap<String, usize>, key: Option<&str>) {
        *map.entry(key.unwrap_or("?").to_string()).or_default() += 1;
    }

    pub fn print(&self) {
        println!(
            "Chunks          : {} ({} full)",
            self.chunks, self.full_chunks
        );
        println!("Sections        : {}", self.sections);
        println!("Palette max     : {}", self.max_palette);
        println!("Statuts         :");
        for (k, v) in &self.statuses {
            println!("  {k:32} {v}");
        }
        println!(
            "Lumière         : {} sky+block, {} sky seul, {} block seul, {} sans lumière",
            self.light_both, self.light_sky, self.light_block, self.light_none
        );
        println!("Heightmaps      : {} chunks", self.heightmap_chunks);
        println!(
            "Ticks planifiés : {} block, {} fluid, {} chunks concernés",
            self.block_ticks, self.fluid_ticks, self.scheduled_chunks
        );
        println!(
            "Block entities  : {}",
            self.block_entities.values().sum::<usize>()
        );
        for (k, v) in top(&self.block_entities, 8) {
            println!("  {k:32} {v}");
        }
        println!(
            "Entités         : {}",
            self.entities.values().sum::<usize>()
        );
        for (k, v) in top(&self.entities, 8) {
            println!("  {k:32} {v}");
        }
        println!("POI             : {}", self.poi.values().sum::<usize>());
        for (k, v) in top(&self.poi, 8) {
            println!("  {k:32} {v}");
        }
        println!(
            "Fichiers        : {} NBT relus, {} playerdata, {} JSON",
            self.nbt_files, self.playerdata, self.json_files
        );
        if self.errors.is_empty() {
            println!("Erreurs         : 0");
        } else {
            println!("Erreurs         : {}", self.errors.len());
            for e in self.errors.iter().take(20) {
                println!("  ! {e}");
            }
            if self.errors.len() > 20 {
                println!("  … {} autres", self.errors.len() - 20);
            }
        }
    }
}

fn top(map: &BTreeMap<String, usize>, n: usize) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = map.iter().map(|(k, v)| (k.clone(), *v)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

impl World {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, String> {
        let dir = dir.as_ref().to_path_buf();
        if !dir.join("level.dat").is_file() {
            return Err(format!(
                "{} : level.dat absent (ce n'est pas un monde Java)",
                dir.display()
            ));
        }
        Ok(Self { dir })
    }

    pub fn level(&self) -> Result<Root, String> {
        let path = self.dir.join("level.dat");
        let bytes = fs::read(&path).map_err(|e| format!("{} : {e}", path.display()))?;
        nbt::read_gzip(&bytes).map_err(|e| format!("level.dat : {e}"))
    }

    // ─────────────────────────────────────────────── chemins

    /// Dossiers `region/` découverts, nommés `overworld`/`the_nether`/
    /// `the_end` pour les builtins et `dimensions/<ns>/<path...>` pour les
    /// dimensions custom (récursif, sans suivre les liens symboliques).
    pub fn region_dirs(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        let candidates = [
            ("overworld", self.dir.join("region")),
            ("the_nether", self.dir.join("DIM-1").join("region")),
            ("the_end", self.dir.join("DIM1").join("region")),
        ];
        for (name, dir) in candidates {
            if dir.is_dir() {
                out.push((name.to_string(), dir));
            }
        }
        let dims = self.dir.join("dimensions");
        if !dims.is_dir() {
            return out;
        }
        const MAX_DEPTH: usize = 16;
        let mut stack: Vec<(PathBuf, Vec<String>)> = vec![(dims, Vec::new())];
        while let Some((dir, parts)) = stack.pop() {
            if parts.len() > MAX_DEPTH {
                continue;
            }
            if parts.len() >= 2 {
                let region = dir.join("region");
                if region.is_dir()
                    && valid_storage_dir(
                        &format!("dimensions/{}/region", parts.join("/")),
                        "region",
                    )
                {
                    out.push((format!("dimensions/{}", parts.join("/")), region));
                }
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if !file_type.is_dir() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                if parts.len() >= 2
                    && matches!(name.as_str(), "region" | "entities" | "data" | "poi")
                {
                    continue;
                }
                let mut child = parts.clone();
                child.push(name);
                stack.push((entry.path(), child));
            }
        }
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out
    }

    pub fn region_files(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        for (dim, dir) in self.region_dirs() {
            for path in files_with_ext(&dir, "mca") {
                out.push((dim.clone(), path));
            }
        }
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out
    }

    pub fn all_mca_files(&self) -> Vec<PathBuf> {
        files_with_ext(&self.dir, "mca")
    }

    // ─────────────────────────────────────────────── info

    pub fn info(&self) -> Result<(), String> {
        let root = self.level()?;
        let data = root.tag.get("Data").unwrap_or(&root.tag);

        let version = data
            .get("Version")
            .and_then(|v| v.get("Name"))
            .and_then(|t| t.as_str())
            .unwrap_or("?");
        let data_version = data
            .get("DataVersion")
            .and_then(|t| t.as_i32())
            .unwrap_or(0);
        let name = data
            .get("LevelName")
            .and_then(|t| t.as_str())
            .unwrap_or("?");
        let seed = data
            .get("WorldGenSettings")
            .and_then(|w| w.get("seed"))
            .and_then(|t| t.as_i64());
        let spawn = (
            data.get("SpawnX").and_then(|t| t.as_i32()),
            data.get("SpawnY").and_then(|t| t.as_i32()),
            data.get("SpawnZ").and_then(|t| t.as_i32()),
        );
        let game_type = data.get("GameType").and_then(|t| t.as_i32());
        let difficulty = data.get("Difficulty").and_then(|t| t.as_i8());
        let allow_commands = data.get("allowCommands").and_then(|t| t.as_i8());
        let day_time = data.get("DayTime").and_then(|t| t.as_i64());
        let modded = data.get("WasModded").and_then(|t| t.as_i8());

        println!("Monde           : {name}");
        println!("Version         : {version} (DataVersion {data_version})");
        println!("Seed            : {seed:?}");
        println!("Mode de jeu     : {game_type:?}, difficulté {difficulty:?}, commandes {allow_commands:?}");
        println!("Spawn           : {spawn:?}");
        println!("Temps           : {day_time:?} ticks");
        println!(
            "Pluie/orage     : {}/{}",
            data.get("raining").and_then(|t| t.as_i8()).unwrap_or(0),
            data.get("thundering").and_then(|t| t.as_i8()).unwrap_or(0)
        );
        println!(
            "Packs           : {}",
            data.get("DataPacks")
                .map(|p| format!("{p:?}"))
                .unwrap_or_else(|| "?".to_string())
        );
        println!("Moddé           : {}", modded.unwrap_or(0));

        if let Some(player) = data.get("Player") {
            let pos = player.get("Pos").and_then(|t| t.as_list());
            let dim = player.get("Dimension").and_then(|t| t.as_str());
            let inv = player
                .get("Inventory")
                .and_then(|t| t.as_list())
                .map(|l| l.len())
                .unwrap_or(0);
            println!("Joueur level.dat: pos {pos:?}, dimension {dim:?}, inventaire {inv} stacks");
        }

        if let Some(dims) = data
            .get("WorldGenSettings")
            .and_then(|w| w.get("dimensions"))
            .and_then(|d| d.as_compound())
        {
            println!("Dimensions      :");
            for (k, _) in dims {
                println!("  {k}");
            }
        }

        println!("Régions de blocs:");
        let mut total_chunks = 0;
        for (dim, dir) in self.region_dirs() {
            let mut files = 0;
            let mut chunks = 0;
            for path in files_with_ext(&dir, "mca") {
                files += 1;
                chunks += RegionFile::open(&path)?.chunk_count();
            }
            total_chunks += chunks;
            println!("  {dim:28} {files} fichiers, {chunks} chunks");
        }
        println!("  TOTAL                        {total_chunks} chunks");

        for sub in ["entities", "poi"] {
            let dir = self.dir.join(sub);
            if dir.is_dir() {
                let files = files_with_ext(&dir, "mca").len();
                println!("Régions {sub:12}: {files} fichiers");
            }
        }
        println!(
            "Taille du monde : {:.1} Mo",
            dir_size(&self.dir)? as f64 / 1_048_576.0
        );
        Ok(())
    }

    // ─────────────────────────────────────────────── verify

    pub fn verify(&self) -> Result<Report, String> {
        let mut report = Report::default();

        for (dim, path) in self.region_files() {
            let Ok(rf) = RegionFile::open(&path) else {
                report.error(format!("région illisible/ignorée : {}", path.display()));
                continue;
            };
            let Some((rx, rz)) = rf.region_coords() else {
                report.error(format!("nom de région invalide : {}", path.display()));
                continue;
            };
            for rec in rf.read_all()? {
                report.chunks += 1;
                let chunk = Chunk::new(rec.nbt.clone());

                let status = chunk.status().unwrap_or("?").to_string();
                *report.statuses.entry(status).or_default() += 1;
                if chunk.is_full() {
                    report.full_chunks += 1;
                }

                let gx = rx * 32 + rec.local_x as i32;
                let gz = rz * 32 + rec.local_z as i32;
                if chunk.x_pos() != Some(gx) || chunk.z_pos() != Some(gz) {
                    report.error(format!(
                        "{dim} chunk ({gx},{gz}) : xPos/zPos incohérents ({:?},{:?})",
                        chunk.x_pos(),
                        chunk.z_pos()
                    ));
                }
                if chunk.data_version() != Some(3465) {
                    report.error(format!(
                        "{dim} chunk ({gx},{gz}) : DataVersion {:?}",
                        chunk.data_version()
                    ));
                }

                report.sections += chunk.sections().len();
                for sec in chunk.sections() {
                    if let Some(bs) = sec.get("block_states") {
                        if let Some(pal) = crate::chunk::palette(bs) {
                            report.max_palette = report.max_palette.max(pal.len());
                        }
                    }
                }

                for be in chunk.block_entities() {
                    Report::bump(
                        &mut report.block_entities,
                        be.get("id").and_then(|t| t.as_str()),
                    );
                }
                report.block_ticks += chunk.block_ticks_count();
                report.fluid_ticks += chunk.fluid_ticks_count();
                if chunk.block_ticks_count() > 0 || chunk.fluid_ticks_count() > 0 {
                    report.scheduled_chunks += 1;
                }
                if chunk
                    .heightmaps()
                    .and_then(|t| t.as_compound())
                    .map(|hm| !hm.is_empty())
                    .unwrap_or(false)
                {
                    report.heightmap_chunks += 1;
                }
                let (sky, block) = chunk.light_sections();
                if sky > 0 && block > 0 {
                    report.light_both += 1;
                } else if sky > 0 {
                    report.light_sky += 1;
                } else if block > 0 {
                    report.light_block += 1;
                } else {
                    report.light_none += 1;
                }
            }
        }

        // Entités (régions séparées depuis 1.17)
        for path in files_with_ext(&self.dir.join("entities"), "mca") {
            let Ok(rf) = RegionFile::open(&path) else {
                continue;
            };
            for rec in rf.read_all()? {
                let chunk = Chunk::new(rec.nbt);
                if let Some(list) = chunk.root.tag.get("Entities").and_then(|t| t.as_list()) {
                    for e in list {
                        Report::bump(&mut report.entities, e.get("id").and_then(|t| t.as_str()));
                    }
                }
            }
        }

        // POI : `Sections` est un compound indexé par Y, chaque section a des
        // `Records` (villages, portails…).
        for path in files_with_ext(&self.dir.join("poi"), "mca") {
            let Ok(rf) = RegionFile::open(&path) else {
                continue;
            };
            for rec in rf.read_all()? {
                let Some(sections) = rec.nbt.tag.get("Sections").and_then(|t| t.as_compound())
                else {
                    continue;
                };
                for (_, sec) in sections {
                    if let Some(records) = sec.get("Records").and_then(|t| t.as_list()) {
                        for r in records {
                            Report::bump(&mut report.poi, r.get("type").and_then(|t| t.as_str()));
                        }
                    }
                }
            }
        }

        // Fichiers NBT hors régions
        for path in self.nbt_dat_files() {
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    report.error(format!("{} : {e}", path.display()));
                    continue;
                }
            };
            match nbt::read_gzip(&bytes) {
                Ok(_) => {
                    report.nbt_files += 1;
                    if path
                        .parent()
                        .and_then(|p| p.file_name())
                        .map(|n| n == "playerdata")
                        .unwrap_or(false)
                    {
                        report.playerdata += 1;
                    }
                }
                Err(e) => report.error(format!("{} : {e}", path.display())),
            }
        }

        for dir in [self.dir.join("stats"), self.dir.join("advancements")] {
            report.json_files += files_with_ext(&dir, "json").len();
        }

        Ok(report)
    }

    // ─────────────────────────────────────────────── roundtrip

    /// Copie le monde, ré-encode **tous** les NBT (level.dat, playerdata, data,
    /// régions blocs/entités/POI) et vérifie que l'arbre relu est identique.
    pub fn roundtrip(&self, out: impl AsRef<Path>) -> Result<usize, String> {
        let out = out.as_ref();
        if out.exists() {
            return Err(format!("{} existe déjà", out.display()));
        }
        copy_dir(&self.dir, out)?;

        let mut nbt_files = 0;
        for src in self.nbt_dat_files() {
            let rel = src
                .strip_prefix(&self.dir)
                .map_err(|_| "chemin hors monde".to_string())?;
            let dst = out.join(rel);
            reencode_gzip(&src, &dst)?;
            nbt_files += 1;
        }

        let mut chunks = 0;
        for src in self.all_mca_files() {
            let rel = src
                .strip_prefix(&self.dir)
                .map_err(|_| "chemin hors monde".to_string())?;
            let dst = out.join(rel);
            chunks += reencode_region(&src, &dst)?;
        }

        println!("level.dat / playerdata / data : {nbt_files} fichiers NBT identiques");
        println!("régions (blocs, entités, POI) : {chunks} chunks NBT identiques");
        Ok(chunks)
    }

    // ─────────────────────────────────────────────── bloc

    /// Lit un bloc (sans écrire).
    pub fn block(&self, x: i32, y: i32, z: i32) -> Result<String, String> {
        if y < -64 || y > 319 {
            return Err(format!("Y hors monde : {y}"));
        }
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let lx = x.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        let src_region = region::region_path(&self.dir.join("region"), cx, cz);
        let rf = RegionFile::open(&src_region)?;
        let rec = rf
            .read_chunk(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize)?
            .ok_or_else(|| format!("chunk ({cx},{cz}) absent de {}", src_region.display()))?;
        let chunk = Chunk::new(rec.nbt);
        chunk
            .block_name_local(lx, y, lz)
            .ok_or_else(|| format!("bloc introuvable en ({x},{y},{z})"))
    }

    // ─────────────────────────────────────────────── export multi-blocs

    /// Copie le monde et applique une liste d'éditions de blocs **dans la
    /// copie**, en repartant du NBT original de chaque chunk (les champs
    /// inconnus sont préservés). Les chunks touchés voient leur lumière et
    /// leurs heightmaps invalidées : Java les recalcule au chargement.
    ///
    /// Le monde source n'est jamais modifié. Toutes les éditions sont validées
    /// en mémoire **avant** la copie, pour ne pas laisser de sortie partielle.
    pub fn export_with_edits(
        &self,
        out: impl AsRef<Path>,
        edits: &[BlockEdit],
    ) -> Result<usize, String> {
        let out = out.as_ref();
        if out.exists() {
            return Err(format!("{} existe déjà", out.display()));
        }
        if edits.is_empty() {
            return self.roundtrip(out);
        }

        let patched = self.patched_regions(edits)?;
        copy_dir(&self.dir, out)?;
        for (src, records) in &patched {
            let rel = src.strip_prefix(&self.dir).unwrap_or(src);
            let dst = out.join(rel);
            region::write_region(&dst, records)?;
        }
        Ok(edits.len())
    }

    /// Applique les éditions **dans le monde lui-même**, région par région.
    ///
    /// Tous les fichiers cibles sont validés et préparés avant la première
    /// écriture, puis commités via des `.tmp`/`.bak` avec rollback en cas
    /// d'échec (voir [`Self::apply_full_state_in_place`]).
    ///
    /// **L'appelant doit sauvegarder le monde avant** (backup) : cette méthode
    /// modifie la source.
    pub fn apply_edits_in_place(
        &self,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
    ) -> Result<usize, String> {
        self.apply_state_in_place(edits, player, &[])
    }

    /// Comme [`Self::apply_edits_in_place`], avec block entities.
    pub fn apply_state_in_place(
        &self,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
    ) -> Result<usize, String> {
        self.apply_full_state_in_place(edits, player, block_entities, &[], &[])
    }

    /// Sauvegarde en place complète (blocs, joueur, BE, entités).
    ///
    /// Transactionnelle au niveau fichier : pré-validation intégrale, staging
    /// des `.tmp`, commit par renommage avec `.bak`, rollback complet en cas
    /// d'échec. Les chunks non touchés gardent leur NBT original. Un crash
    /// entre deux renommages reste possible (le backup zip de l'appelant reste
    /// l'ultime filet de sécurité).
    pub fn apply_full_state_in_place(
        &self,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
        entities: &[EntityEdit],
        entity_removals: &[EntityRemove],
    ) -> Result<usize, String> {
        self.apply_full_state_in_place_with_be_removals(
            edits,
            player,
            block_entities,
            &[],
            entities,
            entity_removals,
        )
    }

    /// Comme [`Self::apply_full_state_in_place`], avec retrait explicite de
    /// block entities (bloc cassé). Les retraits sont appliqués **avant** les
    /// éditions : une édition sur la même position gagne.
    pub fn apply_full_state_in_place_with_be_removals(
        &self,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
        block_entity_removals: &[BlockEntityRemove],
        entities: &[EntityEdit],
        entity_removals: &[EntityRemove],
    ) -> Result<usize, String> {
        self.apply_full_state_with_chunks(
            edits,
            player,
            block_entities,
            block_entity_removals,
            entities,
            entity_removals,
            &[],
            None,
        )
    }

    /// Sauvegarde en place complète **avec chunks générés et `level.dat`**.
    ///
    /// Les `new_chunks` sont écrits dans les régions (créées si absentes) ; les
    /// chunks existants et non listés restent intacts. `level_edit` patche
    /// `level.dat` en conservant tous les champs inconnus. Toutes les
    /// modifications sont pré-validées en mémoire puis commitées via
    /// [`SavePlan`] (rollback en cas d'échec).
    pub fn apply_full_state_with_chunks(
        &self,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
        block_entity_removals: &[BlockEntityRemove],
        entities: &[EntityEdit],
        entity_removals: &[EntityRemove],
        new_chunks: &[NewChunk],
        level_edit: Option<&LevelEdit>,
    ) -> Result<usize, String> {
        // Phase 1 — pré-validation complète : tous les fichiers cibles sont
        // lus, tous les NBT sont parsés et toutes les modifications sont
        // calculées en mémoire. Aucun fichier cible n'est touché ici.
        let mut plan = SavePlan::default();
        if !edits.is_empty() {
            for (path, records) in self.patched_regions(edits)? {
                plan.regions.insert(path, records);
            }
        }
        if let Some(player) = player {
            plan_player(&mut plan, &self.dir, player)?;
        }
        if !block_entities.is_empty() || !block_entity_removals.is_empty() {
            plan_block_entities(&mut plan, &self.dir, block_entities, block_entity_removals)?;
        }
        if !entities.is_empty() || !entity_removals.is_empty() {
            plan_entities(&mut plan, &self.dir, entities, entity_removals)?;
        }
        plan_new_chunks(&mut plan, &self.dir, new_chunks)?;
        if let Some(level_edit) = level_edit {
            plan_level_edit(&mut plan, &self.dir, level_edit)?;
        }

        // Phase 2 — écriture des `.tmp` puis commit par renommage atomique,
        // avec restauration en cas d'échec.
        plan.commit()?;
        Ok(edits.len())
    }

    /// Prépare en mémoire les régions patchées (validation avant toute
    /// écriture). Retourne `(chemin source, records patchés)`.
    fn patched_regions(
        &self,
        edits: &[BlockEdit],
    ) -> Result<Vec<(PathBuf, Vec<ChunkRecord>)>, String> {
        let mut by_region: BTreeMap<PathBuf, Vec<&BlockEdit>> = BTreeMap::new();
        for edit in edits {
            if !(-64..=319).contains(&edit.y) {
                return Err(format!("Y hors monde : {}", edit.y));
            }
            let cx = edit.x.div_euclid(16);
            let cz = edit.z.div_euclid(16);
            if !valid_storage_dir(&edit.region, "region") {
                return Err(format!("région non supportée : {}", edit.region));
            }
            let path = region::region_path(&self.dir.join(&edit.region), cx, cz);
            by_region.entry(path).or_default().push(edit);
        }

        let mut patched: Vec<(PathBuf, Vec<ChunkRecord>)> = Vec::new();
        for (path, region_edits) in by_region {
            let rf = RegionFile::open(&path)?;
            let mut records = rf.read_all()?;
            for edit in region_edits {
                let cx = edit.x.div_euclid(16);
                let cz = edit.z.div_euclid(16);
                let lx = edit.x.rem_euclid(16) as usize;
                let lz = edit.z.rem_euclid(16) as usize;
                let lxl = cx.rem_euclid(32) as usize;
                let lzl = cz.rem_euclid(32) as usize;
                let rec = records
                    .iter_mut()
                    .find(|r| r.local_x == lxl && r.local_z == lzl)
                    .ok_or_else(|| {
                        format!("chunk ({cx},{cz}) absent de la région {}", path.display())
                    })?;
                if !data_version_ok(&rec.nbt) {
                    return Err(format!(
                        "chunk ({cx},{cz}) DataVersion {:?} ≠ 3465 : écriture refusée",
                        rec.nbt.tag.get("DataVersion").and_then(|t| t.as_i32())
                    ));
                }
                let mut chunk = Chunk::new(rec.nbt.clone());
                let refs: Vec<(&str, &str)> = edit
                    .properties
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                chunk.set_block_local(lx, edit.y, lz, &edit.name, &refs)?;
                chunk.invalidate_light();
                chunk.invalidate_heightmaps();
                rec.nbt = chunk.root;
            }
            patched.push((path, records));
        }
        Ok(patched)
    }

    /// Export multi-blocs + réécriture de l'état joueur (position, rotation,
    /// vie, faim, XP) dans `level.dat` et `playerdata/<uuid>.dat`.
    pub fn export_with_edits_and_player(
        &self,
        out: impl AsRef<Path>,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
    ) -> Result<usize, String> {
        self.export_with_state(out, edits, player, &[])
    }

    /// Comme [`Self::export_with_edits_and_player`], avec réécriture des block
    /// entities connues (coffres, spawners…) dans les chunks.
    pub fn export_with_state(
        &self,
        out: impl AsRef<Path>,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
    ) -> Result<usize, String> {
        self.export_full_state(out, edits, player, block_entities, &[], &[])
    }

    /// Export complet : blocs, joueur, block entities, entités.
    pub fn export_full_state(
        &self,
        out: impl AsRef<Path>,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
        entities: &[EntityEdit],
        entity_removals: &[EntityRemove],
    ) -> Result<usize, String> {
        self.export_full_state_with_be_removals(
            out,
            edits,
            player,
            block_entities,
            &[],
            entities,
            entity_removals,
        )
    }

    /// Comme [`Self::export_full_state`], avec retrait explicite de block
    /// entities dans la copie exportée.
    pub fn export_full_state_with_be_removals(
        &self,
        out: impl AsRef<Path>,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
        block_entity_removals: &[BlockEntityRemove],
        entities: &[EntityEdit],
        entity_removals: &[EntityRemove],
    ) -> Result<usize, String> {
        let out = out.as_ref();
        let count = self.export_with_edits(out, edits)?;
        if let Some(player) = player {
            patch_player(out, player)?;
        }
        if !block_entities.is_empty() || !block_entity_removals.is_empty() {
            patch_block_entities_with_removals(out, block_entities, block_entity_removals)?;
        }
        if !entities.is_empty() || !entity_removals.is_empty() {
            patch_entities(out, entities, entity_removals)?;
        }
        Ok(count)
    }

    /// Export complet **avec chunks générés et `level.dat`**.
    ///
    /// Comme [`Self::export_full_state_with_be_removals`], puis écrit les
    /// chunks générés (régions manquantes créées) et patche `level.dat`. Le
    /// monde source n'est jamais modifié.
    pub fn export_full_state_with_chunks(
        &self,
        out: impl AsRef<Path>,
        edits: &[BlockEdit],
        player: Option<&PlayerEdit>,
        block_entities: &[BlockEntityEdit],
        block_entity_removals: &[BlockEntityRemove],
        entities: &[EntityEdit],
        entity_removals: &[EntityRemove],
        new_chunks: &[NewChunk],
        level_edit: Option<&LevelEdit>,
    ) -> Result<usize, String> {
        let out = out.as_ref();
        let count = self.export_full_state_with_be_removals(
            out,
            edits,
            player,
            block_entities,
            block_entity_removals,
            entities,
            entity_removals,
        )?;
        if !new_chunks.is_empty() {
            patch_new_chunks(out, new_chunks)?;
        }
        if let Some(level_edit) = level_edit {
            patch_level_edit(out, level_edit)?;
        }
        Ok(count)
    }

    // ─────────────────────────────────────────────── patch

    /// Copie le monde et remplace **un bloc** dans la copie.
    pub fn patch(
        &self,
        out: impl AsRef<Path>,
        x: i32,
        y: i32,
        z: i32,
        block: &str,
    ) -> Result<(), String> {
        let out = out.as_ref();
        if out.exists() {
            return Err(format!("{} existe déjà", out.display()));
        }
        if y < -64 || y > 319 {
            return Err(format!("Y hors monde : {y}"));
        }

        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let lx = x.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        let lxl = cx.rem_euclid(32) as usize;
        let lzl = cz.rem_euclid(32) as usize;

        let src_region = region::region_path(&self.dir.join("region"), cx, cz);
        if !src_region.is_file() {
            return Err(format!(
                "région absente pour le chunk ({cx},{cz}) : {}",
                src_region.display()
            ));
        }
        // On valide et on prépare la modification **avant** de copier le
        // monde : pas de sortie partielle si le bloc est introuvable.
        let rf = RegionFile::open(&src_region)?;
        let mut records = rf.read_all()?;
        let rec = records
            .iter_mut()
            .find(|r| r.local_x == lxl && r.local_z == lzl)
            .ok_or_else(|| format!("chunk ({cx},{cz}) absent de la région"))?;

        let mut chunk = Chunk::new(rec.nbt.clone());
        let old = chunk
            .block_name_local(lx, y, lz)
            .ok_or_else(|| format!("bloc introuvable en ({x},{y},{z})"))?;
        chunk.set_block_local(lx, y, lz, block, &[])?;
        chunk.invalidate_light();
        chunk.invalidate_heightmaps();
        rec.nbt = chunk.root;

        copy_dir(&self.dir, out)?;
        let dst = out.join(src_region.strip_prefix(&self.dir).unwrap_or(&src_region));
        region::write_region(&dst, &records)?;

        println!(
            "Chunk           : ({cx},{cz}), région {}",
            src_region.display()
        );
        println!("Bloc            : ({x},{y},{z}) {old} -> {block}");
        println!("Écrit           : {}", dst.display());
        Ok(())
    }

    // ─────────────────────────────────────────────── helpers

    fn nbt_dat_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let level = self.dir.join("level.dat");
        if level.is_file() {
            out.push(level);
        }
        let old = self.dir.join("level.dat_old");
        if old.is_file() {
            out.push(old);
        }
        for p in files_with_ext(&self.dir, "dat") {
            // `level.dat` est déjà ajouté ; les autres `.dat` sont du NBT gzip.
            if p.file_name().map(|n| n == "level.dat").unwrap_or(false) {
                continue;
            }
            out.push(p);
        }
        out.sort();
        out.dedup();
        out
    }
}

// ─────────────────────────────────────────────────────────────── copie

fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("{} : {e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("{} : {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "session.lock" || name_str.ends_with(".tmp") {
            continue;
        }
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        let target = dst.join(&name);
        if ty.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if ty.is_file() {
            // Copie manuelle : on ne conserve pas le mode lecture seule du
            // corpus source.
            let bytes = fs::read(entry.path()).map_err(|e| e.to_string())?;
            fs::write(&target, bytes).map_err(|e| format!("{} : {e}", target.display()))?;
        }
    }
    Ok(())
}

fn files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_with_ext(&path, ext));
        } else if path.extension().map(|e| e == ext).unwrap_or(false) {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn dir_size(dir: &Path) -> Result<u64, String> {
    let mut total = 0;
    for entry in fs::read_dir(dir).map_err(|e| format!("{} : {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let meta = entry.metadata().map_err(|e| e.to_string())?;
        if meta.is_dir() {
            total += dir_size(&entry.path())?;
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    Ok(total)
}

fn uuid_of(tag: &Tag) -> Option<[i32; 4]> {
    match tag.get("UUID") {
        Some(Tag::IntArray(values)) if values.len() == 4 => {
            Some([values[0], values[1], values[2], values[3]])
        }
        _ => None,
    }
}

fn patch_player_tag(player: &mut Tag, edit: &PlayerEdit) -> bool {
    if player.as_compound().is_none() {
        return false;
    }
    player.set(
        "Pos",
        Tag::List {
            elem_type: 6,
            items: vec![
                Tag::Double(edit.pos[0]),
                Tag::Double(edit.pos[1]),
                Tag::Double(edit.pos[2]),
            ],
        },
    );
    player.set(
        "Rotation",
        Tag::List {
            elem_type: 5,
            items: vec![Tag::Float(edit.rotation[0]), Tag::Float(edit.rotation[1])],
        },
    );
    if let Some(health) = edit.health {
        player.set("Health", Tag::Float(health));
    }
    if let Some(food) = edit.food {
        player.set("foodLevel", Tag::Int(food));
    }
    if let Some(saturation) = edit.saturation {
        player.set("foodSaturationLevel", Tag::Float(saturation));
    }
    if let Some(exhaustion) = edit.exhaustion {
        player.set("foodExhaustionLevel", Tag::Float(exhaustion));
    }
    if let Some(level) = edit.xp_level {
        player.set("XpLevel", Tag::Int(level));
    }
    if let Some(progress) = edit.xp_progress {
        player.set("XpP", Tag::Float(progress));
    }
    if let Some(total) = edit.xp_total {
        player.set("XpTotal", Tag::Int(total));
    }
    if let Some(slot) = edit.selected_slot {
        player.set("SelectedItemSlot", Tag::Int(slot.clamp(0, 8)));
    }
    if let Some(dimension) = &edit.dimension {
        player.set("Dimension", Tag::String(dimension.clone()));
    }
    for (key, tag) in [
        ("ShoulderEntityLeft", &edit.shoulder_left),
        ("ShoulderEntityRight", &edit.shoulder_right),
    ] {
        if let Some(tag) = tag {
            if tag.as_compound().is_some_and(|entries| entries.is_empty()) {
                player.remove(key);
            } else {
                player.set(key, tag.clone());
            }
        }
    }
    if let Some(items) = &edit.inventory {
        let list: Vec<Tag> = items.iter().map(player_item_tag).collect();
        player.set(
            "Inventory",
            Tag::List {
                elem_type: 10,
                items: list,
            },
        );
    }
    if let Some(items) = &edit.ender_items {
        let list: Vec<Tag> = items.iter().map(player_item_tag).collect();
        player.set(
            "EnderItems",
            Tag::List {
                elem_type: 10,
                items: list,
            },
        );
    }
    if let Some(tag) = &edit.warden_spawn_tracker {
        if tag.as_compound().is_some() {
            player.set("warden_spawn_tracker", tag.clone());
        }
    }
    if let Some((dimension, pos)) = &edit.last_death_location {
        player.set(
            "LastDeathLocation",
            Tag::Compound(vec![
                ("dimension".to_string(), Tag::String(dimension.clone())),
                ("pos".to_string(), Tag::IntArray(pos.to_vec())),
            ]),
        );
    }
    true
}

/// Compound d'une entrée `Inventory`/`EnderItems` (`ItemStack.save` + `Slot`).
fn player_item_tag(item: &PlayerItem) -> Tag {
    let count = item.count.min(127) as i8;
    if let Some(raw) = &item.raw {
        let mut tag = raw.clone();
        if tag.as_compound().is_some() {
            tag.set("id", Tag::String(item.id.clone()));
            tag.set("Count", Tag::Byte(count));
            tag.set("Slot", Tag::Byte(item.slot as i8));
            if item.damage != 0 {
                tag.set("Damage", Tag::Int(item.damage));
            }
            return tag;
        }
    }
    let mut entries = vec![
        ("id".to_string(), Tag::String(item.id.clone())),
        ("Count".to_string(), Tag::Byte(count)),
        ("Slot".to_string(), Tag::Byte(item.slot as i8)),
    ];
    if item.damage != 0 {
        entries.push(("Damage".to_string(), Tag::Int(item.damage)));
    }
    Tag::Compound(entries)
}

/// Applique uniquement des éditions de block entities (compatibilité).
pub fn patch_block_entities(world: &Path, edits: &[BlockEntityEdit]) -> Result<(), String> {
    patch_block_entities_with_removals(world, edits, &[])
}

/// Applique des éditions et des retraits de block entities dans les chunks.
///
/// Toutes les régions sont préparées en mémoire avant la moindre écriture :
/// une région/chunk absent, un `DataVersion` incohérent ou une position hors
/// monde annulent l'opération complète. Les retraits sont appliqués avant les
/// éditions. Les autres entrées et les autres tags du chunk restent intacts.
/// L'écriture elle-même est transactionnelle (voir `SavePlan::commit`).
pub fn patch_block_entities_with_removals(
    world: &Path,
    edits: &[BlockEntityEdit],
    removals: &[BlockEntityRemove],
) -> Result<(), String> {
    let mut plan = SavePlan::default();
    plan_block_entities(&mut plan, world, edits, removals)?;
    plan.commit()
}

fn plan_block_entities(
    plan: &mut SavePlan,
    world: &Path,
    edits: &[BlockEntityEdit],
    removals: &[BlockEntityRemove],
) -> Result<(), String> {
    let valid_region = |region: &str| valid_storage_dir(region, "region");

    #[derive(Default)]
    struct Changes<'a> {
        edits: Vec<&'a BlockEntityEdit>,
        removals: Vec<&'a BlockEntityRemove>,
    }

    // Regroupe par (fichier de région, chunk local) pour lire/écrire chaque
    // région une seule fois.
    let mut by_chunk: BTreeMap<(PathBuf, usize, usize), Changes> = BTreeMap::new();
    for edit in edits {
        if !valid_region(&edit.region) {
            return Err(format!("région non supportée : {}", edit.region));
        }
        if !(-64..=319).contains(&edit.y) {
            return Err(format!("block entity Y hors monde : {}", edit.y));
        }
        let cx = edit.x.div_euclid(16);
        let cz = edit.z.div_euclid(16);
        let path = region::region_path(&world.join(&edit.region), cx, cz);
        let key = (path, cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize);
        by_chunk.entry(key).or_default().edits.push(edit);
    }
    for remove in removals {
        if !valid_region(&remove.region) {
            return Err(format!("région non supportée : {}", remove.region));
        }
        if !(-64..=319).contains(&remove.y) {
            return Err(format!("block entity Y hors monde : {}", remove.y));
        }
        let cx = remove.x.div_euclid(16);
        let cz = remove.z.div_euclid(16);
        let path = region::region_path(&world.join(&remove.region), cx, cz);
        let key = (path, cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize);
        by_chunk.entry(key).or_default().removals.push(remove);
    }

    // Toutes les modifications sont appliquées au plan, région par région.
    for ((path, lxl, lzl), changes) in &by_chunk {
        let records = plan.region_mut(path)?;
        let rec = records
            .iter_mut()
            .find(|r| r.local_x == *lxl && r.local_z == *lzl)
            .ok_or_else(|| {
                format!(
                    "chunk ({},{}) absent de la région {}",
                    lxl,
                    lzl,
                    path.display()
                )
            })?;
        if !data_version_ok(&rec.nbt) {
            return Err(format!(
                "chunk ({lxl},{lzl}) DataVersion ≠ 3465 : block entity non écrite"
            ));
        }
        let mut chunk = Chunk::new(rec.nbt.clone());
        let mut list = chunk
            .root
            .tag
            .get("block_entities")
            .and_then(|t| t.as_list())
            .map(|l| l.to_vec())
            .unwrap_or_default();

        for remove in &changes.removals {
            list.retain(|entry| {
                !(entry.get("x").and_then(|t| t.as_i32()) == Some(remove.x)
                    && entry.get("y").and_then(|t| t.as_i32()) == Some(remove.y)
                    && entry.get("z").and_then(|t| t.as_i32()) == Some(remove.z))
            });
        }

        for edit in &changes.edits {
            let matches = |entry: &Tag| {
                entry.get("x").and_then(|t| t.as_i32()) == Some(edit.x)
                    && entry.get("y").and_then(|t| t.as_i32()) == Some(edit.y)
                    && entry.get("z").and_then(|t| t.as_i32()) == Some(edit.z)
            };
            if let Some(slot) = list.iter_mut().find(|entry| matches(entry)) {
                *slot = edit.nbt.clone();
            } else {
                list.push(edit.nbt.clone());
            }
        }

        chunk.root.tag.set(
            "block_entities",
            Tag::List {
                elem_type: 10,
                items: list,
            },
        );
        rec.nbt = chunk.root;
    }

    Ok(())
}

/// Écrit des chunks entiers dans le monde (régions absentes créées).
///
/// Toutes les validations (région, coordonnées, `DataVersion`) sont faites
/// avant la première écriture ; `SavePlan::commit` rend l'opération
/// transactionnelle.
pub fn patch_new_chunks(world: &Path, new_chunks: &[NewChunk]) -> Result<(), String> {
    let mut plan = SavePlan::default();
    plan_new_chunks(&mut plan, world, new_chunks)?;
    plan.commit()
}

/// Patche `level.dat` (champs fournis uniquement), en conservant le reste.
pub fn patch_level_edit(world: &Path, edit: &LevelEdit) -> Result<(), String> {
    let mut plan = SavePlan::default();
    plan_level_edit(&mut plan, world, edit)?;
    plan.commit()
}

fn plan_new_chunks(
    plan: &mut SavePlan,
    world: &Path,
    new_chunks: &[NewChunk],
) -> Result<(), String> {
    let valid_region = |region: &str| valid_storage_dir(region, "region");
    for chunk in new_chunks {
        if !valid_region(&chunk.region) {
            return Err(format!("région non supportée : {}", chunk.region));
        }
        if chunk.nbt.get("DataVersion").and_then(Tag::as_i32)
            != Some(crate::level_edit::DATA_VERSION)
        {
            return Err(format!(
                "chunk ({},{}) : DataVersion {:?} ≠ 3465 : écriture refusée",
                chunk.x,
                chunk.z,
                chunk.nbt.get("DataVersion").and_then(Tag::as_i32)
            ));
        }
        if chunk.nbt.get("xPos").and_then(Tag::as_i32) != Some(chunk.x)
            || chunk.nbt.get("zPos").and_then(Tag::as_i32) != Some(chunk.z)
        {
            return Err(format!(
                "chunk ({},{}) : xPos/zPos internes incohérents",
                chunk.x, chunk.z
            ));
        }

        let path = region::region_path(&world.join(&chunk.region), chunk.x, chunk.z);
        let lx = chunk.x.rem_euclid(32) as usize;
        let lz = chunk.z.rem_euclid(32) as usize;
        let records = plan.region_or_empty_mut(&path)?;
        if let Some(existing) = records.iter().find(|r| r.local_x == lx && r.local_z == lz) {
            // Ne jamais écraser un chunk `full` déjà importé (source de
            // vérité) : seuls les chunks absents/partiels sont remplacés.
            if existing.nbt.tag.get("Status").and_then(Tag::as_str) == Some("minecraft:full") {
                return Err(format!(
                    "chunk ({},{}) déjà présent en version full dans {} : écrasement refusé",
                    chunk.x,
                    chunk.z,
                    path.display()
                ));
            }
        }
        let record = ChunkRecord {
            local_x: lx,
            local_z: lz,
            timestamp: unix_seconds(),
            nbt: Root::new(chunk.nbt.clone()),
        };
        if let Some(slot) = records
            .iter_mut()
            .find(|r| r.local_x == lx && r.local_z == lz)
        {
            *slot = record;
        } else {
            records.push(record);
        }
    }
    Ok(())
}

fn plan_level_edit(plan: &mut SavePlan, world: &Path, edit: &LevelEdit) -> Result<(), String> {
    let path = world.join("level.dat");
    // Un patch joueur a pu déjà programmer `level.dat` : repartir de ces
    // octets pour ne pas perdre sa modification.
    let mut root = if let Some(bytes) = plan.raw.get(&path) {
        nbt::read_gzip(bytes).map_err(|e| format!("level.dat : {e}"))?
    } else {
        let bytes = fs::read(&path).map_err(|e| format!("{} : {e}", path.display()))?;
        nbt::read_gzip(&bytes).map_err(|e| format!("level.dat : {e}"))?
    };
    if !level_edit::patch_level(&mut root.tag, edit) {
        return Err("level.dat : racine `Data` invalide".to_string());
    }
    let out = nbt::write_gzip(&root).map_err(|e| format!("level.dat : {e}"))?;
    plan.raw.insert(path, out);
    Ok(())
}

fn unix_seconds() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().min(u64::from(u32::MAX)) as u32)
        .unwrap_or(0)
}

/// Lit une région ; une région **absente** vaut vide (dimension jamais
/// générée), mais une région existante illisible est une erreur : ne jamais la
/// réécrire en perdant ses chunks.
fn read_region_or_empty(path: &Path) -> Result<Vec<ChunkRecord>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let rf = RegionFile::open(path)?;
    rf.read_all()
}

fn data_version_ok(nbt: &Root) -> bool {
    nbt.tag.get("DataVersion").and_then(|t| t.as_i32()) == Some(3465)
}

// ─────────────────────────────────────────────── sauvegarde transactionnelle

const TX_TMP_SUFFIX: &str = ".mc-anvil.tmp";
const TX_BAK_SUFFIX: &str = ".mc-anvil.bak";

#[cfg(test)]
thread_local! {
    /// Point d'injection de panne pour les tests (1 = premier fichier commité).
    static COMMIT_FAIL_AT: std::cell::Cell<usize> = std::cell::Cell::new(0);
}

#[cfg(test)]
fn commit_failure_at() -> usize {
    COMMIT_FAIL_AT.with(|c| c.get())
}

#[cfg(not(test))]
fn commit_failure_at() -> usize {
    0
}

/// Plan de sauvegarde : contenu final de chaque fichier cible, entièrement
/// calculé avant la première écriture. Seules les régions touchées sont
/// chargées ; elles sont encodées une par une au moment du staging.
#[derive(Default)]
struct SavePlan {
    regions: BTreeMap<PathBuf, Vec<ChunkRecord>>,
    raw: BTreeMap<PathBuf, Vec<u8>>,
}

impl SavePlan {
    /// Région existante (erreur si absente), en tenant compte des
    /// modifications déjà planifiées pour ce même fichier.
    fn region_mut(&mut self, path: &Path) -> Result<&mut Vec<ChunkRecord>, String> {
        if !self.regions.contains_key(path) {
            let records = RegionFile::open(path)?.read_all()?;
            self.regions.insert(path.to_path_buf(), records);
        }
        Ok(self.regions.get_mut(path).expect("région insérée"))
    }

    /// Région optionnelle : une région absente vaut vide (dimension jamais
    /// générée), mais une région existante illisible reste une erreur.
    fn region_or_empty_mut(&mut self, path: &Path) -> Result<&mut Vec<ChunkRecord>, String> {
        if !self.regions.contains_key(path) {
            let records = read_region_or_empty(path)?;
            self.regions.insert(path.to_path_buf(), records);
        }
        Ok(self.regions.get_mut(path).expect("région insérée"))
    }

    /// Staged les `.tmp` puis commit les renommages. En cas d'échec, tous les
    /// fichiers déjà remplacés sont restaurés depuis leur `.bak`.
    fn commit(self) -> Result<(), String> {
        let mut files: Vec<StagedFile> = Vec::new();
        if let Err(err) = self.stage(&mut files) {
            cleanup_temps(&files);
            return Err(err);
        }

        let total = files.len();
        let fail_at = commit_failure_at();
        let mut failure: Option<String> = None;

        for (idx, file) in files.iter_mut().enumerate() {
            if file.existed {
                if let Err(e) = fs::copy(&file.target, &file.bak) {
                    failure = Some(format!(
                        "sauvegarde de {} impossible : {e}",
                        file.target.display()
                    ));
                    break;
                }
                file.backed_up = true;
            }
            if let Err(e) = fs::rename(&file.tmp, &file.target) {
                failure = Some(format!(
                    "commit de {} impossible : {e}",
                    file.target.display()
                ));
                break;
            }
            file.committed = true;
            if fail_at == idx + 1 {
                failure = Some(format!("échec injecté au commit {}/{}", idx + 1, total));
                break;
            }
        }

        let Some(reason) = failure else {
            // Succès complet : les `.bak` ne servent plus.
            for file in &files {
                if file.backed_up {
                    let _ = fs::remove_file(&file.bak);
                }
            }
            return Ok(());
        };

        Err(rollback(&mut files, reason))
    }

    fn stage(&self, files: &mut Vec<StagedFile>) -> Result<(), String> {
        for (path, records) in &self.regions {
            let bytes = region::encode_region(path, records)?;
            stage_file(files, path, &bytes)?;
        }
        for (path, bytes) in &self.raw {
            stage_file(files, path, bytes)?;
        }
        Ok(())
    }
}

struct StagedFile {
    target: PathBuf,
    tmp: PathBuf,
    bak: PathBuf,
    existed: bool,
    backed_up: bool,
    committed: bool,
}

fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

fn stage_file(files: &mut Vec<StagedFile>, target: &Path, bytes: &[u8]) -> Result<(), String> {
    let existed = target.exists();
    if existed && !target.is_file() {
        return Err(format!(
            "{} : la cible existe mais n'est pas un fichier",
            target.display()
        ));
    }
    let tmp = sibling_with_suffix(target, TX_TMP_SUFFIX);
    let bak = sibling_with_suffix(target, TX_BAK_SUFFIX);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{} : {e}", parent.display()))?;
    }
    let written = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(format!("écriture {} : {e}", tmp.display()));
    }
    files.push(StagedFile {
        target: target.to_path_buf(),
        tmp,
        bak,
        existed,
        backed_up: false,
        committed: false,
    });
    Ok(())
}

fn cleanup_temps(files: &[StagedFile]) {
    for file in files {
        let _ = fs::remove_file(&file.tmp);
    }
}

/// Restaure, dans l'ordre inverse, tous les fichiers déjà remplacés, puis
/// supprime les `.tmp` et `.bak` inutiles. Retourne le message d'erreur final.
fn rollback(files: &mut [StagedFile], reason: String) -> String {
    let mut problems = Vec::new();
    for file in files.iter_mut().rev() {
        if file.committed {
            if file.existed {
                if let Err(e) = fs::rename(&file.bak, &file.target) {
                    match fs::copy(&file.bak, &file.target) {
                        Ok(_) => {
                            let _ = fs::remove_file(&file.bak);
                        }
                        Err(e2) => problems.push(format!(
                            "restauration de {} impossible ({e} / {e2}) ; original conservé dans {}",
                            file.target.display(),
                            file.bak.display()
                        )),
                    }
                }
                file.backed_up = false;
            } else if let Err(e) = fs::remove_file(&file.target) {
                if file.target.exists() {
                    problems.push(format!(
                        "suppression de {} impossible : {e}",
                        file.target.display()
                    ));
                }
            }
            file.committed = false;
        } else if file.backed_up {
            // Le `.bak` est une copie de l'original encore en place.
            let _ = fs::remove_file(&file.bak);
            file.backed_up = false;
        }
        let _ = fs::remove_file(&file.tmp);
    }

    if problems.is_empty() {
        format!("{reason} — sauvegarde annulée, fichiers originaux restaurés")
    } else {
        format!("{reason} — ROLLBACK INCOMPLET : {}", problems.join(" ; "))
    }
}

fn entity_uuid(tag: &Tag) -> Option<[i32; 4]> {
    match tag.get("UUID") {
        Some(Tag::IntArray(values)) if values.len() == 4 => {
            Some([values[0], values[1], values[2], values[3]])
        }
        _ => None,
    }
}

fn patch_entities(
    world: &Path,
    edits: &[EntityEdit],
    removals: &[EntityRemove],
) -> Result<(), String> {
    let mut plan = SavePlan::default();
    plan_entities(&mut plan, world, edits, removals)?;
    plan.commit()
}

fn plan_entities(
    plan: &mut SavePlan,
    world: &Path,
    edits: &[EntityEdit],
    removals: &[EntityRemove],
) -> Result<(), String> {
    let valid_region = |region: &str| valid_storage_dir(region, "entities");

    #[derive(Default)]
    struct Changes<'a> {
        edits: Vec<&'a EntityEdit>,
        removes: Vec<&'a EntityRemove>,
    }

    let mut by_chunk: BTreeMap<(String, i32, i32), Changes> = BTreeMap::new();
    for edit in edits {
        if !valid_region(&edit.region) {
            return Err(format!("région d'entités non supportée : {}", edit.region));
        }
        let cx = edit.x.div_euclid(16);
        let cz = edit.z.div_euclid(16);
        by_chunk
            .entry((edit.region.clone(), cx, cz))
            .or_default()
            .edits
            .push(edit);
    }
    for remove in removals {
        if !valid_region(&remove.region) {
            return Err(format!(
                "région d'entités non supportée : {}",
                remove.region
            ));
        }
        let cx = remove.x.div_euclid(16);
        let cz = remove.z.div_euclid(16);
        by_chunk
            .entry((remove.region.clone(), cx, cz))
            .or_default()
            .removes
            .push(remove);
    }

    let mut by_region: BTreeMap<String, Vec<(i32, i32, Changes)>> = BTreeMap::new();
    for ((region, cx, cz), changes) in by_chunk {
        by_region.entry(region).or_default().push((cx, cz, changes));
    }

    for (region, chunks) in by_region {
        let dir = world.join(&region);
        for (cx, cz, changes) in chunks {
            let path = region::region_path(&dir, cx, cz);
            let lx = cx.rem_euclid(32) as usize;
            let lz = cz.rem_euclid(32) as usize;
            // Région absente = vide ; les chunks non modifiés sont conservés.
            let all = plan.region_or_empty_mut(&path)?;
            let existing = all.iter().find(|r| r.local_x == lx && r.local_z == lz);
            let timestamp = existing.map(|r| r.timestamp).unwrap_or(0);
            if let Some(existing) = existing {
                if !data_version_ok(&existing.nbt) {
                    return Err(format!(
                        "chunk d'entités ({cx},{cz}) DataVersion ≠ 3465 : écriture refusée"
                    ));
                }
            }
            let mut chunk = existing
                .map(|r| Chunk::new(r.nbt.clone()))
                .unwrap_or_else(|| {
                    Chunk::new(Root::new(Tag::Compound(vec![
                        ("DataVersion".to_string(), Tag::Int(3465)),
                        ("Position".to_string(), Tag::IntArray(vec![cx, cz])),
                        (
                            "Entities".to_string(),
                            Tag::List {
                                elem_type: 10,
                                items: vec![],
                            },
                        ),
                    ])))
                });
            let mut entities = chunk
                .root
                .tag
                .get("Entities")
                .and_then(|t| t.as_list())
                .map(|l| l.to_vec())
                .unwrap_or_default();
            for remove in &changes.removes {
                entities.retain(|e| entity_uuid(e) != Some(remove.uuid));
            }
            for edit in &changes.edits {
                if let Some(slot) = entities
                    .iter_mut()
                    .find(|e| entity_uuid(e) == Some(edit.uuid))
                {
                    *slot = edit.nbt.clone();
                } else {
                    entities.push(edit.nbt.clone());
                }
            }
            chunk.root.tag.set(
                "Entities",
                Tag::List {
                    elem_type: 10,
                    items: entities,
                },
            );
            let record = ChunkRecord {
                local_x: lx,
                local_z: lz,
                timestamp,
                nbt: chunk.root,
            };
            if let Some(slot) = all.iter_mut().find(|r| r.local_x == lx && r.local_z == lz) {
                *slot = record;
            } else {
                all.push(record);
            }
        }
    }
    Ok(())
}

fn patch_player(world: &Path, edit: &PlayerEdit) -> Result<(), String> {
    let mut plan = SavePlan::default();
    plan_player(&mut plan, world, edit)?;
    plan.commit()
}

fn plan_player(plan: &mut SavePlan, world: &Path, edit: &PlayerEdit) -> Result<(), String> {
    // `level.dat` : Data.Player.
    let level_path = world.join("level.dat");
    let bytes = fs::read(&level_path).map_err(|e| format!("{} : {e}", level_path.display()))?;
    let mut root = nbt::read_gzip(&bytes).map_err(|e| format!("level.dat : {e}"))?;
    let uuid = edit.uuid.or_else(|| {
        root.tag
            .get("Data")
            .and_then(|d| d.get("Player"))
            .and_then(uuid_of)
    });
    if let Some(player) = root
        .tag
        .get_mut("Data")
        .and_then(|data| data.get_mut("Player"))
    {
        patch_player_tag(player, edit);
    }
    let out = nbt::write_gzip(&root).map_err(|e| format!("level.dat : {e}"))?;
    plan.raw.insert(level_path, out);

    // `playerdata/<uuid>.dat` (un seul joueur en solo).
    let dir = world.join("playerdata");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(());
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "dat").unwrap_or(false))
        .collect();
    paths.sort();
    // Sans UUID connu, ne jamais deviner entre plusieurs joueurs.
    if uuid.is_none() && paths.len() > 1 {
        return Ok(());
    }
    for path in paths {
        let Ok(bytes) = fs::read(&path) else { continue };
        let Ok(mut root) = nbt::read_gzip(&bytes) else {
            continue;
        };
        let player = if root.tag.get("Pos").is_some() {
            &mut root.tag
        } else if let Some(player) = root
            .tag
            .get_mut("Data")
            .and_then(|data| data.get_mut("Player"))
        {
            player
        } else {
            continue;
        };
        let file_uuid = uuid_of(player);
        if uuid.is_some() && file_uuid != uuid {
            continue;
        }
        if patch_player_tag(player, edit) {
            let out = nbt::write_gzip(&root).map_err(|e| format!("{} : {e}", path.display()))?;
            plan.raw.insert(path, out);
            break;
        }
    }
    Ok(())
}

fn reencode_gzip(src: &Path, dst: &Path) -> Result<(), String> {
    let bytes = fs::read(src).map_err(|e| format!("{} : {e}", src.display()))?;
    let root = nbt::read_gzip(&bytes).map_err(|e| format!("{} : {e}", src.display()))?;
    let out = nbt::write_gzip(&root).map_err(|e| format!("{} : {e}", src.display()))?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{} : {e}", parent.display()))?;
    }
    fs::write(dst, out).map_err(|e| format!("{} : {e}", dst.display()))?;
    let back = nbt::read_gzip(&fs::read(dst).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{} : {e}", dst.display()))?;
    if root != back {
        return Err(format!(
            "{} : NBT non identique après ré-encodage",
            src.display()
        ));
    }
    Ok(())
}

fn reencode_region(src: &Path, dst: &Path) -> Result<usize, String> {
    // Les régions vides (0 octet) existent dans de vrais mondes
    // (`poi/r.*.mca` non utilisé) : on les copie telles quelles.
    if fs::metadata(src).map(|m| m.len() < 8192).unwrap_or(false) {
        fs::copy(src, dst).map_err(|e| format!("{} : {e}", dst.display()))?;
        return Ok(0);
    }
    let rf = RegionFile::open(src)?;
    let original: Vec<ChunkRecord> = rf.read_all()?;
    region::write_region(dst, &original)?;
    let back = RegionFile::open(dst)?.read_all()?;
    if original.len() != back.len() {
        return Err(format!(
            "{} : {} chunks avant, {} après",
            src.display(),
            original.len(),
            back.len()
        ));
    }
    for (a, b) in original.iter().zip(back.iter()) {
        if a.local_x != b.local_x
            || a.local_z != b.local_z
            || a.timestamp != b.timestamp
            || a.nbt != b.nbt
        {
            return Err(format!(
                "{} : chunk ({},{}) non identique après ré-encodage",
                src.display(),
                a.local_x,
                a.local_z
            ));
        }
    }
    Ok(original.len())
}

// ─────────────────────────────────────────────────────────────── tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::Tag;

    #[test]
    fn report_bump() {
        let mut r = Report::default();
        Report::bump(&mut r.entities, Some("minecraft:pig"));
        Report::bump(&mut r.entities, Some("minecraft:pig"));
        Report::bump(&mut r.entities, None);
        assert_eq!(r.entities.get("minecraft:pig"), Some(&2));
        assert_eq!(r.entities.get("?"), Some(&1));
    }

    #[test]
    fn ext_scan_is_recursive() {
        let dir = std::env::temp_dir().join(format!(
            "mc-anvil-scan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("region")).unwrap();
        fs::write(dir.join("region/r.0.0.mca"), b"x").unwrap();
        fs::write(dir.join("level.dat"), b"x").unwrap();
        let files = files_with_ext(&dir, "mca");
        assert_eq!(files.len(), 1);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn level_dat_is_detected() {
        let dir = std::env::temp_dir().join(format!(
            "mc-anvil-open-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert!(World::open(&dir).is_err());
        fs::write(dir.join("level.dat"), b"x").unwrap();
        assert!(World::open(&dir).is_ok());
        fs::remove_dir_all(&dir).ok();
    }

    /// Export multi-blocs : la copie est patchée, la source reste intacte.
    #[test]
    fn export_with_edits_patches_copy_only() {
        let src =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_worlds/Minecraft_Rust");
        if !src.join("level.dat").is_file() {
            eprintln!("corpus absent — test ignoré");
            return;
        }
        let out = std::env::temp_dir().join(format!(
            "mc-anvil-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let world = World::open(&src).unwrap();
        let edits = vec![
            BlockEdit {
                x: -132,
                y: 67,
                z: -34,
                name: "minecraft:glass".into(),
                properties: vec![],
                region: "region".into(),
            },
            BlockEdit {
                x: -133,
                y: 68,
                z: -31,
                name: "minecraft:air".into(),
                properties: vec![],
                region: "region".into(),
            },
        ];
        assert_eq!(world.export_with_edits(&out, &edits).unwrap(), 2);

        let exported = World::open(&out).unwrap();
        assert_eq!(exported.block(-132, 67, -34).unwrap(), "minecraft:glass");
        assert_eq!(exported.block(-133, 68, -31).unwrap(), "minecraft:air");
        assert_eq!(world.block(-132, 67, -34).unwrap(), "minecraft:glowstone");
        assert_eq!(
            world.block(-133, 68, -31).unwrap(),
            "minecraft:nether_portal"
        );
        assert!(out.join("level.dat").is_file());
        assert!(out.join("region").is_dir());

        std::fs::remove_dir_all(&out).ok();
    }

    /// Écriture en place sur une **copie** : la source n'est pas touchée.
    #[test]
    fn apply_edits_in_place_writes_copy_only() {
        let src =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_worlds/Minecraft_Rust");
        if !src.join("level.dat").is_file() {
            eprintln!("corpus absent — test ignoré");
            return;
        }
        let copy = std::env::temp_dir().join(format!(
            "mc-anvil-inplace-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        World::open(&src).unwrap().roundtrip(&copy).unwrap();
        let world = World::open(&copy).unwrap();
        world
            .apply_edits_in_place(
                &[BlockEdit {
                    x: -132,
                    y: 67,
                    z: -34,
                    name: "minecraft:glass".into(),
                    properties: vec![],
                    region: "region".into(),
                }],
                Some(&PlayerEdit {
                    uuid: None,
                    pos: [-121.0, 71.0, -31.0],
                    rotation: [90.0, 0.0],
                    health: Some(19.0),
                    food: Some(18),
                    saturation: Some(4.0),
                    exhaustion: Some(0.5),
                    xp_level: None,
                    xp_progress: None,
                    xp_total: None,
                    selected_slot: None,
                    inventory: None,
                    ender_items: None,
                    dimension: None,
                    shoulder_left: None,
                    shoulder_right: None,
                    warden_spawn_tracker: None,
                    last_death_location: None,
                }),
            )
            .unwrap();

        assert_eq!(world.block(-132, 67, -34).unwrap(), "minecraft:glass");
        let level = nbt::read_gzip(&fs::read(copy.join("level.dat")).unwrap()).unwrap();
        let pos = level
            .tag
            .get("Data")
            .and_then(|d| d.get("Player"))
            .and_then(|p| p.get("Pos"))
            .and_then(|t| t.as_list())
            .and_then(|l| l.first());
        match pos {
            Some(Tag::Double(v)) => assert_eq!(*v, -121.0),
            other => panic!("Pos[0] = {other:?}"),
        }

        let source = World::open(&src).unwrap();
        assert_eq!(source.block(-132, 67, -34).unwrap(), "minecraft:glowstone");
        std::fs::remove_dir_all(&copy).ok();
    }

    /// L'export réécrit `level.dat` + `playerdata` (position, rotation, vie,
    /// faim, XP) sans toucher à la source.
    #[test]
    fn export_patches_player_state() {
        let src =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_worlds/Minecraft_Rust");
        if !src.join("level.dat").is_file() {
            eprintln!("corpus absent — test ignoré");
            return;
        }
        let out = std::env::temp_dir().join(format!(
            "mc-anvil-player-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let world = World::open(&src).unwrap();
        let player = PlayerEdit {
            uuid: None,
            pos: [-120.0, 70.0, -30.0],
            rotation: [180.0, 5.0],
            health: Some(18.0),
            food: Some(15),
            saturation: Some(3.0),
            exhaustion: Some(1.0),
            xp_level: Some(7),
            xp_progress: Some(0.5),
            xp_total: Some(100),
            selected_slot: Some(4),
            inventory: Some(vec![PlayerItem {
                slot: 0,
                id: "minecraft:stone".into(),
                count: 3,
                damage: 0,
                raw: None,
            }]),
            ender_items: None,
            dimension: Some("minecraft:the_nether".into()),
            shoulder_left: None,
            shoulder_right: None,
            warden_spawn_tracker: None,
            last_death_location: None,
        };
        world
            .export_with_edits_and_player(&out, &[], Some(&player))
            .unwrap();

        let level = nbt::read_gzip(&fs::read(out.join("level.dat")).unwrap()).unwrap();
        let p = level
            .tag
            .get("Data")
            .and_then(|d| d.get("Player"))
            .expect("Player");
        match p.get("Pos") {
            Some(Tag::List { items, .. }) => match &items[0] {
                Tag::Double(v) => assert_eq!(*v, -120.0),
                other => panic!("Pos[0] = {other:?}"),
            },
            other => panic!("Pos = {other:?}"),
        }
        match p.get("Health") {
            Some(Tag::Float(v)) => assert_eq!(*v, 18.0),
            other => panic!("Health = {other:?}"),
        }
        match p.get("foodLevel") {
            Some(Tag::Int(v)) => assert_eq!(*v, 15),
            other => panic!("foodLevel = {other:?}"),
        }
        assert_eq!(
            p.get("SelectedItemSlot").and_then(|t| t.as_i32()),
            Some(4),
            "slot de hotbar écrit"
        );
        match p.get("Inventory") {
            Some(Tag::List { items, .. }) => {
                assert_eq!(items.len(), 1);
                let stack = &items[0];
                assert_eq!(
                    stack.get("id").and_then(|t| t.as_str()),
                    Some("minecraft:stone")
                );
                assert_eq!(stack.get("Count").and_then(|t| t.as_i8()), Some(3));
                assert_eq!(stack.get("Slot").and_then(|t| t.as_i8()), Some(0));
            }
            other => panic!("Inventory = {other:?}"),
        }
        assert_eq!(
            p.get("Dimension").and_then(|t| t.as_str()),
            Some("minecraft:the_nether")
        );

        let mut dat = fs::read_dir(out.join("playerdata"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().map(|e| e == "dat").unwrap_or(false));
        let path = dat.next().expect("playerdata");
        let playerdata = nbt::read_gzip(&fs::read(&path).unwrap()).unwrap();
        match playerdata.tag.get("Pos") {
            Some(Tag::List { items, .. }) => match &items[1] {
                Tag::Double(v) => assert_eq!(*v, 70.0),
                other => panic!("playerdata Pos[1] = {other:?}"),
            },
            other => panic!("playerdata Pos = {other:?}"),
        }

        // La source n'a pas bougé.
        let source = nbt::read_gzip(&fs::read(src.join("level.dat")).unwrap()).unwrap();
        let source_pos = source
            .tag
            .get("Data")
            .and_then(|d| d.get("Player"))
            .and_then(|p| p.get("Pos"))
            .and_then(|t| t.as_list())
            .and_then(|l| l.first());
        match source_pos {
            Some(Tag::Double(v)) => assert!((*v - (-124.38)).abs() < 1.0),
            other => panic!("source Pos[0] = {other:?}"),
        }

        std::fs::remove_dir_all(&out).ok();
    }

    fn block_in_region(world: &Path, region_rel: &str, x: i32, y: i32, z: i32) -> Option<String> {
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let path = region::region_path(&world.join(region_rel), cx, cz);
        let rf = RegionFile::open(&path).ok()?;
        let rec = rf
            .read_chunk(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize)
            .ok()??;
        let chunk = Chunk::new(rec.nbt);
        chunk.block_name_local(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize)
    }

    /// Nether/End : les éditions ciblent `DIM-1/region`/`DIM1/region`.
    #[test]
    fn apply_edits_in_nether_region() {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_worlds/Minecraft_Rust_Multidim");
        if !src.join("DIM-1/region").is_dir() {
            eprintln!("corpus multi-dimensions absent — test ignoré");
            return;
        }
        let copy = std::env::temp_dir().join(format!(
            "mc-anvil-nether-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        World::open(&src).unwrap().roundtrip(&copy).unwrap();
        let world = World::open(&copy).unwrap();

        world
            .apply_edits_in_place(
                &[BlockEdit {
                    x: 0,
                    y: 64,
                    z: 0,
                    name: "minecraft:glass".into(),
                    properties: vec![],
                    region: "DIM-1/region".into(),
                }],
                Some(&PlayerEdit {
                    uuid: None,
                    pos: [0.5, 64.0, 0.5],
                    rotation: [0.0, 0.0],
                    health: None,
                    food: None,
                    saturation: None,
                    exhaustion: None,
                    xp_level: None,
                    xp_progress: None,
                    xp_total: None,
                    selected_slot: None,
                    inventory: None,
                    ender_items: None,
                    dimension: Some("minecraft:the_nether".into()),
                    shoulder_left: None,
                    shoulder_right: None,
                    warden_spawn_tracker: None,
                    last_death_location: None,
                }),
            )
            .unwrap();

        assert_eq!(
            block_in_region(&copy, "DIM-1/region", 0, 64, 0).as_deref(),
            Some("minecraft:glass")
        );
        let level = nbt::read_gzip(&fs::read(copy.join("level.dat")).unwrap()).unwrap();
        assert_eq!(
            level
                .tag
                .get("Data")
                .and_then(|d| d.get("Player"))
                .and_then(|p| p.get("Dimension"))
                .and_then(|t| t.as_str()),
            Some("minecraft:the_nether")
        );
        assert_ne!(
            block_in_region(&src, "DIM-1/region", 0, 64, 0).as_deref(),
            Some("minecraft:glass"),
            "la source Nether ne doit pas être modifiée"
        );
        std::fs::remove_dir_all(&copy).ok();
    }

    /// Réécriture d'une block entity (coffre) dans le chunk, sans toucher aux
    /// autres entrées.
    #[test]
    fn patch_block_entity_in_place() {
        let src =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_worlds/Minecraft_Rust");
        if !src.join("level.dat").is_file() {
            eprintln!("corpus absent — test ignoré");
            return;
        }
        let copy = std::env::temp_dir().join(format!(
            "mc-anvil-be-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        World::open(&src).unwrap().roundtrip(&copy).unwrap();
        let world = World::open(&copy).unwrap();

        let (x, y, z) = (-6, -9, -301);
        let nbt = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:chest".into())),
            ("x".to_string(), Tag::Int(x)),
            ("y".to_string(), Tag::Int(y)),
            ("z".to_string(), Tag::Int(z)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("id".to_string(), Tag::String("minecraft:stone".into())),
                        ("Count".to_string(), Tag::Byte(2)),
                        ("Slot".to_string(), Tag::Byte(0)),
                    ])],
                },
            ),
        ]);
        world
            .apply_state_in_place(
                &[],
                None,
                &[BlockEntityEdit {
                    x,
                    y,
                    z,
                    region: "region".into(),
                    nbt,
                }],
            )
            .unwrap();

        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let path = region::region_path(&copy.join("region"), cx, cz);
        let rf = RegionFile::open(&path).unwrap();
        let rec = rf
            .read_chunk(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize)
            .unwrap()
            .expect("chunk");
        let chunk = Chunk::new(rec.nbt);
        let list = chunk
            .root
            .tag
            .get("block_entities")
            .and_then(|t| t.as_list())
            .expect("block_entities");
        let chest = list
            .iter()
            .find(|e| {
                e.get("x").and_then(|t| t.as_i32()) == Some(x)
                    && e.get("y").and_then(|t| t.as_i32()) == Some(y)
                    && e.get("z").and_then(|t| t.as_i32()) == Some(z)
            })
            .expect("coffre patché");
        match chest.get("Items") {
            Some(Tag::List { items, .. }) => {
                assert_eq!(items.len(), 1);
                assert_eq!(
                    items[0].get("id").and_then(|t| t.as_str()),
                    Some("minecraft:stone")
                );
            }
            other => panic!("Items = {other:?}"),
        }

        std::fs::remove_dir_all(&copy).ok();
    }

    /// Entités : mise à jour par UUID (y compris changement de chunk) et
    /// suppression.
    #[test]
    fn patch_entities_by_uuid() {
        let src =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_worlds/Minecraft_Rust");
        if !src.join("level.dat").is_file() {
            eprintln!("corpus absent — test ignoré");
            return;
        }
        let copy = std::env::temp_dir().join(format!(
            "mc-anvil-ent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        World::open(&src).unwrap().roundtrip(&copy).unwrap();
        let world = World::open(&copy).unwrap();

        // Première entité du corpus.
        let path = copy.join("entities/r.0.0.mca");
        let rf = RegionFile::open(&path).unwrap();
        let rec = rf.read_all().unwrap().into_iter().next().unwrap();
        let chunk = Chunk::new(rec.nbt);
        let entities = chunk
            .root
            .tag
            .get("Entities")
            .and_then(|t| t.as_list())
            .unwrap();
        let first = &entities[0];
        let uuid = entity_uuid(first).expect("UUID");
        let mut nbt = first.clone();
        let pos = nbt.get("Pos").and_then(|t| t.as_list()).unwrap();
        let x = match pos[0] {
            Tag::Double(v) => v + 40.0,
            _ => panic!("Pos"),
        };
        let z = match pos[2] {
            Tag::Double(v) => v,
            _ => panic!("Pos"),
        };
        nbt.set(
            "Pos",
            Tag::List {
                elem_type: 6,
                items: vec![
                    Tag::Double(x),
                    Tag::Double(match pos[1] {
                        Tag::Double(v) => v + 5.0,
                        _ => 70.0,
                    }),
                    Tag::Double(z),
                ],
            },
        );
        nbt.set("Health", Tag::Float(7.0));
        world
            .apply_full_state_in_place(
                &[],
                None,
                &[],
                &[EntityEdit {
                    x: x.floor() as i32,
                    y: 70,
                    z: z.floor() as i32,
                    region: "entities".into(),
                    uuid,
                    nbt,
                }],
                &[],
            )
            .unwrap();

        let cx = (x.floor() as i32).div_euclid(16);
        let cz = (z.floor() as i32).div_euclid(16);
        let path = region::region_path(&copy.join("entities"), cx, cz);
        let rf = RegionFile::open(&path).unwrap();
        let rec = rf
            .read_chunk(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize)
            .unwrap()
            .expect("chunk entités");
        let chunk = Chunk::new(rec.nbt);
        let found = chunk
            .root
            .tag
            .get("Entities")
            .and_then(|t| t.as_list())
            .unwrap()
            .iter()
            .find(|e| entity_uuid(e) == Some(uuid))
            .expect("entité déplacée");
        match found.get("Health") {
            Some(Tag::Float(v)) => assert_eq!(*v, 7.0),
            other => panic!("Health = {other:?}"),
        }

        // Suppression d'une autre entité.
        if let Some(second) = entities.get(1) {
            if let Some(uuid2) = entity_uuid(second) {
                let pos2 = second.get("Pos").and_then(|t| t.as_list()).unwrap();
                let (x2, z2) = match (&pos2[0], &pos2[2]) {
                    (Tag::Double(x), Tag::Double(z)) => (*x, *z),
                    _ => (0.0, 0.0),
                };
                world
                    .apply_full_state_in_place(
                        &[],
                        None,
                        &[],
                        &[],
                        &[EntityRemove {
                            x: x2.floor() as i32,
                            z: z2.floor() as i32,
                            region: "entities".into(),
                            uuid: uuid2,
                        }],
                    )
                    .unwrap();
            }
        }

        std::fs::remove_dir_all(&copy).ok();
    }

    /// Retrait d'une block entity : seule l'entrée ciblée disparaît, les
    /// autres BE et les autres chunks restent identiques.
    #[test]
    fn remove_block_entity_preserves_others() {
        let src =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test_worlds/Minecraft_Rust");
        if !src.join("level.dat").is_file() {
            eprintln!("corpus absent — test ignoré");
            return;
        }
        let copy = std::env::temp_dir().join(format!(
            "mc-anvil-be-remove-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        World::open(&src).unwrap().roundtrip(&copy).unwrap();
        let world = World::open(&copy).unwrap();

        // Cherche un chunk contenant au moins deux block entities.
        let mut target = None;
        for (_, path) in world.region_files() {
            let rel = path
                .strip_prefix(&copy)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if !matches!(rel.as_str(), "region" | "DIM-1/region" | "DIM1/region") {
                continue;
            }
            let rf = RegionFile::open(&path).unwrap();
            for rec in rf.read_all().unwrap() {
                let Some(list) = rec.nbt.tag.get("block_entities").and_then(|t| t.as_list()) else {
                    continue;
                };
                if list.len() < 2 {
                    continue;
                }
                let coords = |t: &Tag| {
                    Some((
                        t.get("x")?.as_i32()?,
                        t.get("y")?.as_i32()?,
                        t.get("z")?.as_i32()?,
                    ))
                };
                if let Some((x, y, z)) = coords(&list[0]) {
                    target = Some((rel, path.clone(), rec.local_x, rec.local_z, x, y, z));
                    break;
                }
            }
            if target.is_some() {
                break;
            }
        }
        let Some((region, path, lx, lz, x, y, z)) = target else {
            eprintln!("aucun chunk avec 2 BE — test ignoré");
            std::fs::remove_dir_all(&copy).ok();
            return;
        };

        let before = RegionFile::open(&path).unwrap().read_all().unwrap();
        patch_block_entities_with_removals(
            &copy,
            &[],
            &[BlockEntityRemove {
                x,
                y,
                z,
                region: region.clone(),
            }],
        )
        .unwrap();
        let after = RegionFile::open(&path).unwrap().read_all().unwrap();
        assert_eq!(before.len(), after.len(), "aucun chunk perdu");

        for (a, b) in before.iter().zip(after.iter()) {
            assert_eq!((a.local_x, a.local_z), (b.local_x, b.local_z));
            if (a.local_x, a.local_z) != (lx, lz) {
                assert_eq!(a.nbt, b.nbt, "chunk non ciblé inchangé");
                continue;
            }
            let old = a
                .nbt
                .tag
                .get("block_entities")
                .and_then(|t| t.as_list())
                .unwrap()
                .to_vec();
            let new = b
                .nbt
                .tag
                .get("block_entities")
                .and_then(|t| t.as_list())
                .unwrap()
                .to_vec();
            assert_eq!(new.len(), old.len() - 1);
            assert_eq!(new, old[1..], "les BE restantes sont identiques");
            let mut expected = a.nbt.clone();
            expected.tag.set(
                "block_entities",
                Tag::List {
                    elem_type: 10,
                    items: new,
                },
            );
            assert_eq!(expected, b.nbt, "seul le tag block_entities change");
        }

        std::fs::remove_dir_all(&copy).ok();
    }

    #[test]
    fn tag_helpers_used_by_patch() {
        let mut tag = Tag::Compound(vec![("a".to_string(), Tag::Int(1))]);
        tag.set("b", Tag::String("x".into()));
        assert_eq!(tag.get("b").and_then(|t| t.as_str()), Some("x"));
        assert!(tag.remove("a").is_some());
        assert!(tag.get("a").is_none());
    }

    // ─────────────────────────────── transaction / rollback

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mc-anvil-{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_player_tag(uuid: [i32; 4]) -> Tag {
        Tag::Compound(vec![
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(0.5), Tag::Double(64.0), Tag::Double(0.5)],
                },
            ),
            (
                "Rotation".to_string(),
                Tag::List {
                    elem_type: 5,
                    items: vec![Tag::Float(0.0), Tag::Float(0.0)],
                },
            ),
            ("Health".to_string(), Tag::Float(20.0)),
        ])
    }

    /// Monde synthétique minimal : une région de blocs (un chunk avec une
    /// section), une région d'entités, `level.dat` et un `playerdata`.
    fn sample_world(prefix: &str) -> PathBuf {
        let dir = unique_temp_dir(prefix);
        fs::create_dir_all(dir.join("region")).unwrap();
        fs::create_dir_all(dir.join("entities")).unwrap();
        fs::create_dir_all(dir.join("playerdata")).unwrap();

        let player = sample_player_tag([1, 2, 3, 4]);
        let level = Root::new(Tag::Compound(vec![(
            "Data".to_string(),
            Tag::Compound(vec![
                ("DataVersion".to_string(), Tag::Int(3465)),
                ("Player".to_string(), player.clone()),
            ]),
        )]));
        fs::write(dir.join("level.dat"), nbt::write_gzip(&level).unwrap()).unwrap();
        fs::write(
            dir.join("playerdata/00000000-0000-0000-0000-000000000001.dat"),
            nbt::write_gzip(&Root::new(player)).unwrap(),
        )
        .unwrap();

        let section = Tag::Compound(vec![
            ("Y".to_string(), Tag::Byte(4)),
            (
                "block_states".to_string(),
                Tag::Compound(vec![(
                    "palette".to_string(),
                    Tag::List {
                        elem_type: 10,
                        items: vec![Tag::Compound(vec![(
                            "Name".to_string(),
                            Tag::String("minecraft:air".to_string()),
                        )])],
                    },
                )]),
            ),
        ]);
        let chunk = Root::new(Tag::Compound(vec![
            ("xPos".to_string(), Tag::Int(0)),
            ("zPos".to_string(), Tag::Int(0)),
            ("DataVersion".to_string(), Tag::Int(3465)),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![section],
                },
            ),
            (
                "block_entities".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![],
                },
            ),
            ("Heightmaps".to_string(), Tag::Compound(vec![])),
        ]));
        region::write_region(
            dir.join("region/r.0.0.mca"),
            &[ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 7,
                nbt: chunk,
            }],
        )
        .unwrap();

        let entity = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:pig".to_string())),
            ("UUID".to_string(), Tag::IntArray(vec![5, 6, 7, 8])),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(0.5), Tag::Double(64.0), Tag::Double(0.5)],
                },
            ),
        ]);
        let entities = Root::new(Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("Position".to_string(), Tag::IntArray(vec![0, 0])),
            (
                "Entities".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![entity],
                },
            ),
        ]));
        region::write_region(
            dir.join("entities/r.0.0.mca"),
            &[ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 9,
                nbt: entities,
            }],
        )
        .unwrap();
        dir
    }

    fn sample_player_edit() -> PlayerEdit {
        PlayerEdit {
            uuid: Some([1, 2, 3, 4]),
            pos: [-5.0, 70.0, 5.0],
            rotation: [90.0, 0.0],
            health: Some(17.0),
            food: Some(12),
            saturation: Some(2.0),
            exhaustion: None,
            xp_level: Some(3),
            xp_progress: None,
            xp_total: None,
            selected_slot: Some(2),
            inventory: None,
            ender_items: None,
            dimension: Some("minecraft:overworld".into()),
            shoulder_left: None,
            shoulder_right: None,
            warden_spawn_tracker: None,
            last_death_location: None,
        }
    }

    fn sample_be_edit() -> BlockEntityEdit {
        BlockEntityEdit {
            x: 0,
            y: 64,
            z: 1,
            region: "region".into(),
            nbt: Tag::Compound(vec![
                ("id".to_string(), Tag::String("minecraft:chest".to_string())),
                ("x".to_string(), Tag::Int(0)),
                ("y".to_string(), Tag::Int(64)),
                ("z".to_string(), Tag::Int(1)),
            ]),
        }
    }

    fn sample_entity_edit() -> EntityEdit {
        EntityEdit {
            x: 0,
            y: 64,
            z: 0,
            region: "entities".into(),
            uuid: [9, 9, 9, 9],
            nbt: Tag::Compound(vec![
                ("id".to_string(), Tag::String("minecraft:cow".to_string())),
                ("UUID".to_string(), Tag::IntArray(vec![9, 9, 9, 9])),
                (
                    "Pos".to_string(),
                    Tag::List {
                        elem_type: 6,
                        items: vec![Tag::Double(1.5), Tag::Double(64.0), Tag::Double(0.5)],
                    },
                ),
            ]),
        }
    }

    fn snapshot_tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(base, &path, out);
                } else {
                    let rel = path.strip_prefix(base).unwrap().to_path_buf();
                    out.insert(rel, fs::read(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, dir, &mut out);
        out
    }

    fn has_tx_artifacts(dir: &Path) -> bool {
        fn walk(dir: &Path) -> bool {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if name.contains(".mc-anvil.") {
                    return true;
                }
                if path.is_dir() && walk(&path) {
                    return true;
                }
            }
            false
        }
        walk(dir)
    }

    fn sample_full_save(world: &World) -> Result<usize, String> {
        world.apply_full_state_in_place(
            &[BlockEdit {
                x: 0,
                y: 64,
                z: 0,
                name: "minecraft:stone".into(),
                properties: vec![],
                region: "region".into(),
            }],
            Some(&sample_player_edit()),
            &[sample_be_edit()],
            &[sample_entity_edit()],
            &[],
        )
    }

    /// Une panne au milieu du commit restaure **tous** les fichiers déjà
    /// remplacés et ne laisse ni `.tmp` ni `.bak`.
    #[test]
    fn failed_commit_restores_every_original_file() {
        let dir = sample_world("tx-rollback");
        let before = snapshot_tree(&dir);
        let world = World::open(&dir).unwrap();

        // 3/4 : les régions et `level.dat` ont déjà été remplacés quand la
        // panne est injectée ; `playerdata` n'a pas encore été commité.
        COMMIT_FAIL_AT.with(|c| c.set(3));
        let err = sample_full_save(&world).unwrap_err();
        COMMIT_FAIL_AT.with(|c| c.set(0));

        assert!(err.contains("échec injecté"), "{err}");
        let after = snapshot_tree(&dir);
        assert_eq!(
            before, after,
            "tous les fichiers doivent être byte-identiques après rollback"
        );
        assert!(!has_tx_artifacts(&dir), "temps/backups non nettoyés");

        fs::remove_dir_all(&dir).ok();
    }

    /// Un échec de pré-validation (chunk absent) n'écrit rien du tout.
    #[test]
    fn prevalidation_failure_writes_nothing() {
        let dir = sample_world("tx-prevalidation");
        let before = snapshot_tree(&dir);
        let world = World::open(&dir).unwrap();

        let edits = [
            BlockEdit {
                x: 0,
                y: 64,
                z: 0,
                name: "minecraft:stone".into(),
                properties: vec![],
                region: "region".into(),
            },
            // Chunk absent : la validation doit annuler toute l'opération.
            BlockEdit {
                x: 1600,
                y: 64,
                z: 1600,
                name: "minecraft:stone".into(),
                properties: vec![],
                region: "region".into(),
            },
        ];
        let err = world
            .apply_full_state_in_place(
                &edits,
                Some(&sample_player_edit()),
                &[sample_be_edit()],
                &[sample_entity_edit()],
                &[],
            )
            .unwrap_err();
        assert!(err.contains("r.3.3.mca"), "{err}");
        assert_eq!(before, snapshot_tree(&dir), "aucune écriture attendue");
        assert!(!has_tx_artifacts(&dir));

        fs::remove_dir_all(&dir).ok();
    }

    /// Commit complet : blocs + BE dans le **même** fichier de région, joueur,
    /// entités ; les backups/temps sont supprimés.
    #[test]
    fn successful_save_applies_all_and_cleans_up() {
        let dir = sample_world("tx-success");
        let before = snapshot_tree(&dir);
        let world = World::open(&dir).unwrap();

        assert_eq!(sample_full_save(&world).unwrap(), 1);
        let after = snapshot_tree(&dir);
        assert!(!has_tx_artifacts(&dir), "temps/backups non nettoyés");
        assert_eq!(before.len(), after.len(), "aucun fichier en trop");

        // Bloc + block entity dans la même région (les deux phases se
        // composent au lieu de s'écraser).
        assert_eq!(world.block(0, 64, 0).unwrap(), "minecraft:stone");
        let rf = RegionFile::open(dir.join("region/r.0.0.mca")).unwrap();
        let rec = rf.read_chunk(0, 0).unwrap().expect("chunk");
        let chunk = Chunk::new(rec.nbt);
        let be = chunk
            .root
            .tag
            .get("block_entities")
            .and_then(|t| t.as_list())
            .expect("block_entities")
            .iter()
            .find(|e| {
                e.get("x").and_then(|t| t.as_i32()) == Some(0)
                    && e.get("y").and_then(|t| t.as_i32()) == Some(64)
                    && e.get("z").and_then(|t| t.as_i32()) == Some(1)
            })
            .expect("block entity écrite");
        assert_eq!(
            be.get("id").and_then(|t| t.as_str()),
            Some("minecraft:chest")
        );

        // `level.dat` et `playerdata`.
        let level = nbt::read_gzip(&fs::read(dir.join("level.dat")).unwrap()).unwrap();
        match level
            .tag
            .get("Data")
            .and_then(|d| d.get("Player"))
            .and_then(|p| p.get("Health"))
        {
            Some(Tag::Float(v)) => assert_eq!(*v, 17.0),
            other => panic!("Health = {other:?}"),
        }
        let dat =
            fs::read(dir.join("playerdata/00000000-0000-0000-0000-000000000001.dat")).unwrap();
        let playerdata = nbt::read_gzip(&dat).unwrap();
        match playerdata.tag.get("Pos").and_then(|t| t.as_list()) {
            Some(items) => match &items[0] {
                Tag::Double(v) => assert_eq!(*v, -5.0),
                other => panic!("Pos[0] = {other:?}"),
            },
            other => panic!("Pos = {other:?}"),
        }

        // Entité ajoutée par UUID.
        let rf = RegionFile::open(dir.join("entities/r.0.0.mca")).unwrap();
        let rec = rf.read_chunk(0, 0).unwrap().expect("chunk entités");
        let found = Chunk::new(rec.nbt)
            .root
            .tag
            .get("Entities")
            .and_then(|t| t.as_list())
            .expect("Entities")
            .iter()
            .any(|e| entity_uuid(e) == Some([9, 9, 9, 9]));
        assert!(found, "entité ajoutée");

        // Les quatre cibles ont bien changé.
        for rel in [
            "level.dat",
            "playerdata/00000000-0000-0000-0000-000000000001.dat",
            "region/r.0.0.mca",
            "entities/r.0.0.mca",
        ] {
            let key = PathBuf::from(rel);
            assert_ne!(before.get(&key), after.get(&key), "{rel} modifié");
        }

        fs::remove_dir_all(&dir).ok();
    }

    /// Chunk généré hors de la source : exporté dans une région créée, sans
    /// toucher le monde source, et `level.dat` patché sans perdre les champs
    /// inconnus.
    #[test]
    fn export_with_new_chunks_and_level_edit_preserves_source() {
        let dir = sample_world("newchunk-export");
        // Ajoute un champ inconnu à `level.dat` pour vérifier sa préservation.
        let level_path = dir.join("level.dat");
        let mut level = nbt::read_gzip(&fs::read(&level_path).unwrap()).unwrap();
        level
            .tag
            .get_mut("Data")
            .unwrap()
            .set("UnknownField", Tag::String("gardé".into()));
        fs::write(&level_path, nbt::write_gzip(&level).unwrap()).unwrap();

        let before_region = fs::read(dir.join("region/r.0.0.mca")).unwrap();
        let before_level = fs::read(&level_path).unwrap();

        let out = unique_temp_dir("newchunk-export-out");
        fs::remove_dir_all(&out).ok(); // `export_*` exige une sortie absente
        let world = World::open(&dir).unwrap();

        let chunk_nbt = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("xPos".to_string(), Tag::Int(40)),
            ("zPos".to_string(), Tag::Int(40)),
            ("Status".to_string(), Tag::String("minecraft:full".into())),
            ("marker".to_string(), Tag::Int(99)),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![],
                },
            ),
            (
                "block_entities".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![],
                },
            ),
        ]);
        let new_chunks = vec![NewChunk {
            x: 40,
            z: 40,
            region: "region".into(),
            nbt: chunk_nbt,
        }];
        let mut rules = BTreeMap::new();
        rules.insert("doDaylightCycle".to_string(), "false".to_string());
        let edit = LevelEdit {
            time: Some(1234),
            day_time: Some(5678),
            raining: Some(true),
            thundering: Some(false),
            rain_time: Some(100),
            difficulty: Some(3),
            difficulty_locked: Some(true),
            spawn: Some((1, 70, -2)),
            game_rules: rules,
            last_played: Some(42),
            ..LevelEdit::default()
        };

        let applied = world
            .export_full_state_with_chunks(
                &out,
                &[],
                None,
                &[],
                &[],
                &[],
                &[],
                &new_chunks,
                Some(&edit),
            )
            .unwrap();
        let _ = applied;

        // La source est byte-identique.
        assert_eq!(
            fs::read(dir.join("region/r.0.0.mca")).unwrap(),
            before_region
        );
        assert_eq!(fs::read(&level_path).unwrap(), before_level);

        // Le chunk 40,40 est dans r.1.1.mca (créé) et relu intact.
        let region_path = out.join("region/r.1.1.mca");
        assert!(region_path.is_file(), "région manquante créée");
        let rf = RegionFile::open(&region_path).unwrap();
        let rec = rf
            .read_chunk(40usize.rem_euclid(32), 40usize.rem_euclid(32))
            .unwrap()
            .expect("chunk généré");
        assert_eq!(rec.nbt.tag.get("marker").and_then(Tag::as_i32), Some(99));

        // Le chunk source est toujours dans la copie.
        let src = RegionFile::open(out.join("region/r.0.0.mca"))
            .unwrap()
            .read_chunk(0, 0)
            .unwrap()
            .expect("chunk source copié");
        assert_eq!(src.nbt.tag.get("xPos").and_then(Tag::as_i32), Some(0));

        // level.dat : champs patchés, champ inconnu conservé.
        let exported = nbt::read_gzip(&fs::read(out.join("level.dat")).unwrap()).unwrap();
        let data = exported.tag.get("Data").unwrap();
        assert_eq!(data.get("Time"), Some(&Tag::Long(1234)));
        assert_eq!(data.get("DayTime"), Some(&Tag::Long(5678)));
        assert_eq!(data.get("raining"), Some(&Tag::Byte(1)));
        assert_eq!(data.get("rainTime"), Some(&Tag::Int(100)));
        assert_eq!(data.get("Difficulty"), Some(&Tag::Byte(3)));
        assert_eq!(data.get("SpawnY"), Some(&Tag::Int(70)));
        assert_eq!(
            data.get("UnknownField").and_then(Tag::as_str),
            Some("gardé")
        );
        let rules = data.get("GameRules").unwrap().as_compound().unwrap();
        assert!(rules
            .iter()
            .any(|(k, v)| k == "doDaylightCycle" && v == &Tag::String("false".into())));

        fs::remove_dir_all(&dir).ok();
        fs::remove_dir_all(&out).ok();
    }

    /// En place : un chunk généré dans une **nouvelle** région laisse la
    /// région source byte-identique et `level.dat` patché.
    #[test]
    fn apply_new_chunks_in_place_keeps_untouched_region_bytes() {
        let dir = sample_world("newchunk-inplace");
        let region_path = dir.join("region/r.0.0.mca");
        let before_region = fs::read(&region_path).unwrap();
        let world = World::open(&dir).unwrap();

        let chunk = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("xPos".to_string(), Tag::Int(-40)),
            ("zPos".to_string(), Tag::Int(40)),
            ("Status".to_string(), Tag::String("minecraft:full".into())),
            ("marker".to_string(), Tag::Int(123)),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![],
                },
            ),
        ]);
        let new_chunks = vec![NewChunk {
            x: -40,
            z: 40,
            region: "region".into(),
            nbt: chunk,
        }];
        let edit = LevelEdit {
            time: Some(99),
            ..LevelEdit::default()
        };
        world
            .apply_full_state_with_chunks(&[], None, &[], &[], &[], &[], &new_chunks, Some(&edit))
            .unwrap();

        // La région non touchée est byte-identique ; la nouvelle est créée.
        assert_eq!(fs::read(&region_path).unwrap(), before_region);
        let created = dir.join("region/r.-2.1.mca");
        assert!(created.is_file(), "région absente créée");
        let rec = RegionFile::open(&created)
            .unwrap()
            .read_chunk(
                (-40i32).rem_euclid(32) as usize,
                40i32.rem_euclid(32) as usize,
            )
            .unwrap()
            .expect("chunk généré");
        assert_eq!(rec.nbt.tag.get("marker").and_then(Tag::as_i32), Some(123));

        let level = nbt::read_gzip(&fs::read(dir.join("level.dat")).unwrap()).unwrap();
        assert_eq!(
            level.tag.get("Data").and_then(|d| d.get("Time")),
            Some(&Tag::Long(99))
        );
        assert_eq!(
            level.tag.get("Data").and_then(|d| d.get("DataVersion")),
            Some(&Tag::Int(3465)),
            "DataVersion préservée"
        );

        fs::remove_dir_all(&dir).ok();
    }

    /// Un chunk `full` existant n'est jamais écrasé par `NewChunk`.
    #[test]
    fn new_chunk_refuses_to_overwrite_full_source_chunk() {
        let dir = sample_world("newchunk-refuse");
        // Rendre le chunk source `full`.
        let path = dir.join("region/r.0.0.mca");
        let mut records = RegionFile::open(&path).unwrap().read_all().unwrap();
        records[0]
            .nbt
            .tag
            .set("Status", Tag::String("minecraft:full".into()));
        region::write_region(&path, &records).unwrap();

        let chunk = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("xPos".to_string(), Tag::Int(0)),
            ("zPos".to_string(), Tag::Int(0)),
            ("Status".to_string(), Tag::String("minecraft:full".into())),
        ]);
        let err = patch_new_chunks(
            &dir,
            &[NewChunk {
                x: 0,
                z: 0,
                region: "region".into(),
                nbt: chunk,
            }],
        )
        .unwrap_err();
        assert!(err.contains("écrasement refusé"), "{err}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn custom_storage_dirs_validated() {
        assert!(valid_storage_dir("region", "region"));
        assert!(valid_storage_dir("DIM-1/region", "region"));
        assert!(valid_storage_dir("DIM1/region", "region"));
        assert!(valid_storage_dir("dimensions/test/custom/region", "region"));
        assert!(valid_storage_dir(
            "dimensions/minecraft/deep/nested/region",
            "region"
        ));
        assert!(valid_storage_dir(
            "dimensions/test/custom/entities",
            "entities"
        ));
        assert!(valid_storage_dir("entities", "entities"));

        for rel in [
            "",
            "region/../region",
            "dimensions/../region",
            "dimensions/test/../region",
            "dimensions/test/./region",
            "dimensions/test//region",
            "dimensions/test/region/",
            "/dimensions/test/custom/region",
            "dimensions/test\\custom\\region",
            "dimensions/custom/region",
            "dimensions/test/a:b/region",
            "dimensions/test/a\0b/region",
            "DIM-2/region",
        ] {
            let leaf = if rel.ends_with("entities") {
                "entities"
            } else {
                "region"
            };
            assert!(!valid_storage_dir(rel, leaf), "chemin accepté : {rel:?}");
        }
    }

    #[test]
    fn custom_region_dirs_are_recursive() {
        let dir = std::env::temp_dir().join(format!(
            "mc-anvil-dims-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("dimensions/test/custom/region")).unwrap();
        fs::create_dir_all(dir.join("dimensions/pack/deep/nested/region")).unwrap();
        fs::create_dir_all(dir.join("dimensions/test/custom/entities")).unwrap();
        let world = World { dir: dir.clone() };
        let names: Vec<String> = world
            .region_dirs()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(names.contains(&"dimensions/test/custom".to_string()));
        assert!(names.contains(&"dimensions/pack/deep/nested".to_string()));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn custom_region_and_entities_are_writable() {
        let dir = std::env::temp_dir().join(format!(
            "mc-anvil-custom-write-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let chunk = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("xPos".to_string(), Tag::Int(0)),
            ("zPos".to_string(), Tag::Int(0)),
            ("Status".to_string(), Tag::String("minecraft:full".into())),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: Vec::new(),
                },
            ),
        ]);
        patch_new_chunks(
            &dir,
            &[NewChunk {
                x: 0,
                z: 0,
                region: "dimensions/test/custom/region".into(),
                nbt: chunk,
            }],
        )
        .expect("région custom écrite");
        let path = dir.join("dimensions/test/custom/region/r.0.0.mca");
        assert!(path.is_file());

        let uuid = [1, 2, 3, 4];
        let entity = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:boat".into())),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(2.5), Tag::Double(70.0), Tag::Double(2.5)],
                },
            ),
        ]);
        patch_entities(
            &dir,
            &[EntityEdit {
                x: 2,
                y: 70,
                z: 2,
                region: "dimensions/test/custom/entities".into(),
                uuid,
                nbt: entity,
            }],
            &[],
        )
        .expect("région d'entités custom écrite");
        assert!(dir
            .join("dimensions/test/custom/entities/r.0.0.mca")
            .is_file());

        // Une traversée est refusée avant toute écriture.
        let err = patch_new_chunks(
            &dir,
            &[NewChunk {
                x: 0,
                z: 0,
                region: "dimensions/test/../region".into(),
                nbt: Tag::Compound(vec![
                    ("DataVersion".to_string(), Tag::Int(3465)),
                    ("xPos".to_string(), Tag::Int(0)),
                    ("zPos".to_string(), Tag::Int(0)),
                ]),
            }],
        )
        .unwrap_err();
        assert!(err.contains("région non supportée"), "{err}");

        fs::remove_dir_all(&dir).ok();
    }
    /// `warden_spawn_tracker` : le compound `WardenSpawnTracker.CODEC` est
    /// remplacé quand fourni, conservé quand `None`.
    #[test]
    fn patch_player_warden_spawn_tracker_tag() {
        let mut player = Tag::Compound(vec![
            ("Pos".into(), Tag::List { elem_type: 6, items: vec![] }),
            (
                "warden_spawn_tracker".into(),
                Tag::Compound(vec![("warning_level".into(), Tag::Int(1))]),
            ),
        ]);
        let mut edit = sample_player_edit();
        edit.warden_spawn_tracker = Some(Tag::Compound(vec![
            ("ticks_since_last_warning".into(), Tag::Int(120)),
            ("warning_level".into(), Tag::Int(3)),
            ("cooldown_ticks".into(), Tag::Int(77)),
        ]));
        assert!(patch_player_tag(&mut player, &edit));
        let tag = player.get("warden_spawn_tracker").expect("clé écrite");
        assert_eq!(
            tag.get("warning_level").and_then(Tag::as_i32),
            Some(3)
        );
        assert_eq!(
            tag.get("ticks_since_last_warning").and_then(Tag::as_i32),
            Some(120)
        );
        assert_eq!(tag.get("cooldown_ticks").and_then(Tag::as_i32), Some(77));

        let mut keep = Tag::Compound(vec![(
            "warden_spawn_tracker".into(),
            Tag::Compound(vec![("warning_level".into(), Tag::Int(2))]),
        )]);
        let mut no_change = sample_player_edit();
        no_change.warden_spawn_tracker = None;
        assert!(patch_player_tag(&mut keep, &no_change));
        assert_eq!(
            keep.get("warden_spawn_tracker")
                .and_then(|t| t.get("warning_level"))
                .and_then(Tag::as_i32),
            Some(2)
        );
    }

    /// `ShoulderEntityLeft`/`Right` : compound remplacé, compound vide retiré,
    /// `None` conserve le NBT d'origine.
    #[test]
    fn patch_player_shoulder_entity_tags() {
        let mut player = Tag::Compound(vec![
            ("Pos".into(), Tag::List { elem_type: 6, items: vec![] }),
            (
                "ShoulderEntityRight".into(),
                Tag::Compound(vec![("id".into(), Tag::String("minecraft:cow".into()))]),
            ),
        ]);
        let mut edit = sample_player_edit();
        edit.shoulder_left = Some(Tag::Compound(vec![
            ("id".into(), Tag::String("minecraft:parrot".into())),
            ("Variant".into(), Tag::Int(4)),
        ]));
        edit.shoulder_right = Some(Tag::Compound(vec![]));
        assert!(patch_player_tag(&mut player, &edit));
        assert_eq!(
            player
                .get("ShoulderEntityLeft")
                .and_then(|t| t.get("Variant"))
                .and_then(Tag::as_i32),
            Some(4)
        );
        assert!(
            player.get("ShoulderEntityRight").is_none(),
            "compound vide retire la clé"
        );
        // `None` laisse le NBT existant intact.
        let mut keep = Tag::Compound(vec![(
            "ShoulderEntityLeft".into(),
            Tag::Compound(vec![("Variant".into(), Tag::Int(2))]),
        )]);
        let mut no_change = sample_player_edit();
        no_change.shoulder_left = None;
        no_change.shoulder_right = None;
        assert!(patch_player_tag(&mut keep, &no_change));
        assert_eq!(
            keep.get("ShoulderEntityLeft")
                .and_then(|t| t.get("Variant"))
                .and_then(Tag::as_i32),
            Some(2)
        );
    }
}
