//! Points d'intérêt Java 1.20.1 (`poi/r.<x>.<z>.mca`).
//!
//! Format Vanilla (`SectionStorage` + `PoiSection`/`PoiRecord`) :
//! - un fichier de région Anvil ordinaire (`r.<rx>.<rz>.mca`, zlib) ;
//! - chaque chunk est un compound racine avec :
//!   - `DataVersion` : Int = 3465 (1.20.1) ;
//!   - `Sections` : Compound indexé par la **section Y** en chaîne
//!     (`"-4"`, `"0"`, `"19"`…), chaque valeur étant un compound :
//!     - `Valid` : Byte (0/1) — écrit à 1 par nos écritures ;
//!     - `Records` : List<Compound> ;
//!   - chaque record : `pos` IntArray `[x, y, z]` (coordonnées **monde**),
//!     `type` String (ResourceLocation, p. ex. `minecraft:home`) et
//!     `free_tickets` Int (défaut 0 s'il est absent).
//!
//! Les types de POI sont laissés sous forme de chaîne : `mc-anvil` ne connaît
//! pas le registre du moteur. La conversion `PoiType` ↔ ResourceLocation est
//! faite par l'application.
//!
//! Principe : on ne réécrit que les sections/records concernés. Les chunks,
//! sections, records et champs inconnus sont conservés tels quels ; les régions
//! absentes sont créées. Les écritures sont atomiques (fichier temporaire puis
//! renommage, avec restauration en cas d'échec).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::nbt::{Root, Tag};
use crate::region::{self, ChunkRecord, RegionFile};

/// `DataVersion` de Minecraft Java 1.20.1.
pub const DATA_VERSION: i32 = 3465;
/// Limite horizontale Vanilla (`Level.MAX_LEVEL_SIZE`).
pub const MAX_HORIZONTAL: i32 = 30_000_000;
/// Altitude monde minimale (Overworld 1.20.1).
pub const MIN_Y: i32 = -64;
/// Altitude monde maximale inclusive (Overworld 1.20.1).
pub const MAX_Y: i32 = 319;

/// Un POI lu depuis une région Java.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoiRecord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// ResourceLocation Java (`minecraft:home`, `minecraft:cartographer`…).
    pub kind: String,
    pub free_tickets: i32,
}

impl PoiRecord {
    /// Position sous forme de tableau, comme le tag `pos`.
    pub fn pos(&self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }
}

/// Un POI à écrire (ajout ou mise à jour à sa position).
///
/// Seul le record à la position exacte est modifié : les autres records de la
/// section et les autres chunks de la région restent intacts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoiRecordEdit {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// ResourceLocation Java (`minecraft:home`, `minecraft:farmer`…).
    pub kind: String,
    pub free_tickets: i32,
    /// Dossier de POI relatif au monde : `poi`, `DIM-1/poi`, `DIM1/poi` ou
    /// `dimensions/<namespace>/<path...>/poi`.
    pub poi: String,
}

/// Valide une position de bloc et retourne la section Y correspondante.
fn section_of(x: i32, y: i32, z: i32) -> Result<i32, String> {
    if !(MIN_Y..=MAX_Y).contains(&y) {
        return Err(format!(
            "POI y hors monde : {y} (attendu {MIN_Y}..={MAX_Y})"
        ));
    }
    if x.abs() > MAX_HORIZONTAL || z.abs() > MAX_HORIZONTAL {
        return Err(format!("POI x/z hors monde : ({x},{z})"));
    }
    Ok(y.div_euclid(16))
}

/// `true` si `kind` est une ResourceLocation exploitable (`namespace:path`).
pub fn valid_poi_kind(kind: &str) -> bool {
    let Some((namespace, path)) = kind.split_once(':') else {
        return false;
    };
    !namespace.is_empty()
        && !path.is_empty()
        && kind
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/'))
}

/// Lit tous les POI d'un dossier de dimension (`world/poi`, `world/DIM-1/poi`…).
///
/// Une région absente est considérée vide. Une région/`chunk` illisible,
/// un `DataVersion` différent de 1.20.1 ou des coordonnées incohérentes sont
/// des erreurs : on ne devine jamais un format inconnu.
pub fn read_poi(world: &Path, poi: &str) -> Result<Vec<PoiRecord>, String> {
    if !crate::world::valid_storage_dir(poi, "poi") {
        return Err(format!("dossier POI non supporté : {poi}"));
    }
    read_poi_dir(&world.join(poi))
}

/// Comme [`read_poi`], avec le dossier absolu déjà résolu.
pub fn read_poi_dir(dir: &Path) -> Result<Vec<PoiRecord>, String> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    if !dir.is_dir() {
        return Err(format!("{} : n'est pas un dossier", dir.display()));
    }
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("{} : {e}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path.extension().map(|ext| ext == "mca").unwrap_or(false)
                && region::parse_region_name(path).is_some()
        })
        .collect();
    files.sort();

    let mut out = Vec::new();
    for path in files {
        let rf = RegionFile::open(&path)?;
        for rec in rf.read_all()? {
            out.extend(records_from_chunk(
                &rec.nbt,
                &path,
                rec.local_x,
                rec.local_z,
            )?);
        }
    }
    Ok(out)
}

fn records_from_chunk(
    root: &Root,
    path: &Path,
    local_x: usize,
    local_z: usize,
) -> Result<Vec<PoiRecord>, String> {
    let ctx = format!("{} chunk {local_x},{local_z}", path.display());
    let data_version = root
        .tag
        .get("DataVersion")
        .and_then(Tag::as_i32)
        .ok_or_else(|| format!("{ctx} : DataVersion manquant"))?;
    if data_version != DATA_VERSION {
        return Err(format!(
            "{ctx} : DataVersion {data_version} ≠ {DATA_VERSION} (monde non 1.20.1)"
        ));
    }
    let Some(sections) = root.tag.get("Sections") else {
        return Ok(Vec::new());
    };
    let sections = sections
        .as_compound()
        .ok_or_else(|| format!("{ctx} : `Sections` n'est pas un compound"))?;

    let mut out = Vec::new();
    for (key, section) in sections {
        let key_y: i32 = key
            .parse()
            .map_err(|_| format!("{ctx} : clé de section invalide `{key}`"))?;
        let Some(records) = section.get("Records") else {
            continue;
        };
        let records = records
            .as_list()
            .ok_or_else(|| format!("{ctx} section {key} : `Records` n'est pas une liste"))?;
        for record in records {
            let (pos, kind, free_tickets) =
                parse_record(record).map_err(|e| format!("{ctx} section {key} : {e}"))?;
            if pos[1].div_euclid(16) != key_y {
                return Err(format!(
                    "{ctx} section {key} : record {pos:?} n'appartient pas à cette section"
                ));
            }
            section_of(pos[0], pos[1], pos[2]).map_err(|e| format!("{ctx} : {e}"))?;
            out.push(PoiRecord {
                x: pos[0],
                y: pos[1],
                z: pos[2],
                kind,
                free_tickets,
            });
        }
    }
    Ok(out)
}

fn parse_record(record: &Tag) -> Result<([i32; 3], String, i32), String> {
    let pos = match record.get("pos") {
        Some(Tag::IntArray(values)) if values.len() == 3 => [values[0], values[1], values[2]],
        Some(_) => return Err("`pos` doit être un IntArray de 3 entiers".to_string()),
        None => return Err("`pos` manquant".to_string()),
    };
    let kind = record
        .get("type")
        .and_then(Tag::as_str)
        .ok_or_else(|| "`type` manquant ou non-chaîne".to_string())?
        .to_string();
    if !valid_poi_kind(&kind) {
        return Err(format!("`type` invalide `{kind}`"));
    }
    let free_tickets = match record.get("free_tickets") {
        None => 0,
        Some(Tag::Int(value)) => *value,
        Some(_) => return Err("`free_tickets` doit être un Int".to_string()),
    };
    if free_tickets < 0 {
        return Err(format!("`free_tickets` négatif : {free_tickets}"));
    }
    Ok((pos, kind, free_tickets))
}

/// Écrit/met à jour des POI dans les régions de leur dossier de dimension.
///
/// - les régions et dossiers absents sont créés ;
/// - les chunks/sections/records non concernés et tous les champs inconnus
///   sont conservés (on repart du NBT original) ;
/// - un `DataVersion` existant différent de 3465 annule l'écriture ;
/// - l'écriture est atomique fichier par fichier (`.tmp` + renommage, rollback
///   si un commit échoue).
///
/// Retourne le nombre de records écrits.
pub fn write_poi(world: &Path, edits: &[PoiRecordEdit]) -> Result<usize, String> {
    if edits.is_empty() {
        return Ok(0);
    }

    // Regroupe par région ; valide tout avant la première écriture.
    let mut by_region: BTreeMap<PathBuf, Vec<&PoiRecordEdit>> = BTreeMap::new();
    for edit in edits {
        if !crate::world::valid_storage_dir(&edit.poi, "poi") {
            return Err(format!("dossier POI non supporté : {}", edit.poi));
        }
        section_of(edit.x, edit.y, edit.z)?;
        if !valid_poi_kind(&edit.kind) {
            return Err(format!("type POI invalide : {}", edit.kind));
        }
        if edit.free_tickets < 0 {
            return Err(format!(
                "POI ({},{},{}) : free_tickets négatif {}",
                edit.x, edit.y, edit.z, edit.free_tickets
            ));
        }
        let cx = edit.x.div_euclid(16);
        let cz = edit.z.div_euclid(16);
        let path = region::region_path(&world.join(&edit.poi), cx, cz);
        by_region.entry(path).or_default().push(edit);
    }

    let mut encoded: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    for (path, region_edits) in by_region {
        let mut records = read_region_or_empty(&path)?;
        for edit in region_edits {
            let cx = edit.x.div_euclid(16);
            let cz = edit.z.div_euclid(16);
            let lx = cx.rem_euclid(32) as usize;
            let lz = cz.rem_euclid(32) as usize;
            let slot = records
                .iter()
                .position(|rec| rec.local_x == lx && rec.local_z == lz);
            let record = match slot {
                Some(index) => &mut records[index],
                None => {
                    records.push(ChunkRecord {
                        local_x: lx,
                        local_z: lz,
                        timestamp: unix_seconds(),
                        nbt: new_poi_chunk(),
                    });
                    records.last_mut().expect("chunk POI inséré")
                }
            };
            validate_chunk_version(&record.nbt, &path, lx, lz)?;
            apply_record(&mut record.nbt, edit)?;
        }
        encoded.insert(path.clone(), region::encode_region(&path, &records)?);
    }

    commit(encoded)?;
    Ok(edits.len())
}

fn read_region_or_empty(path: &Path) -> Result<Vec<ChunkRecord>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    RegionFile::open(path)?.read_all()
}

fn validate_chunk_version(root: &Root, path: &Path, lx: usize, lz: usize) -> Result<(), String> {
    let version = root.tag.get("DataVersion").and_then(Tag::as_i32);
    if version != Some(DATA_VERSION) {
        return Err(format!(
            "{} chunk {lx},{lz} : DataVersion {version:?} ≠ {DATA_VERSION} : écriture POI refusée",
            path.display()
        ));
    }
    Ok(())
}

fn new_poi_chunk() -> Root {
    Root::new(Tag::Compound(vec![
        ("Sections".to_string(), Tag::Compound(Vec::new())),
        ("DataVersion".to_string(), Tag::Int(DATA_VERSION)),
    ]))
}

fn apply_record(root: &mut Root, edit: &PoiRecordEdit) -> Result<(), String> {
    let section_key = section_of(edit.x, edit.y, edit.z)?.to_string();
    let section = section_mut(&mut root.tag, &section_key)?;
    if section.as_compound().is_none() {
        return Err(format!("section {section_key} : n'est pas un compound"));
    }
    section.set("Valid", Tag::Byte(1));
    if section.get("Records").is_none() {
        section.set(
            "Records",
            Tag::List {
                elem_type: 10,
                items: Vec::new(),
            },
        );
    }
    let list_tag = section
        .get_mut("Records")
        .expect("`Records` vient d'être créé");
    let Tag::List { elem_type, items } = list_tag else {
        return Err(format!(
            "section {section_key} : `Records` n'est pas une liste"
        ));
    };
    if *elem_type != 10 {
        return Err(format!(
            "section {section_key} : `Records` contient des tags de type {elem_type} (compound attendu)"
        ));
    }

    let target = [edit.x, edit.y, edit.z];
    if let Some(record) = items
        .iter_mut()
        .find(|record| record_pos(record) == Some(target))
    {
        record.set("type", Tag::String(edit.kind.clone()));
        record.set("free_tickets", Tag::Int(edit.free_tickets));
        return Ok(());
    }

    items.push(Tag::Compound(vec![
        ("pos".to_string(), Tag::IntArray(target.to_vec())),
        ("type".to_string(), Tag::String(edit.kind.clone())),
        ("free_tickets".to_string(), Tag::Int(edit.free_tickets)),
    ]));
    Ok(())
}

fn section_mut<'a>(root: &'a mut Tag, key: &str) -> Result<&'a mut Tag, String> {
    if root.get("Sections").is_none() {
        root.set("Sections", Tag::Compound(Vec::new()));
    }
    let sections = root
        .get_mut("Sections")
        .and_then(Tag::as_compound_mut)
        .ok_or_else(|| "`Sections` n'est pas un compound".to_string())?;
    if let Some(index) = sections.iter().position(|(name, _)| name == key) {
        return Ok(&mut sections[index].1);
    }
    sections.push((
        key.to_string(),
        Tag::Compound(vec![
            ("Valid".to_string(), Tag::Byte(1)),
            (
                "Records".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: Vec::new(),
                },
            ),
        ]),
    ));
    Ok(&mut sections.last_mut().expect("section POI insérée").1)
}

fn record_pos(record: &Tag) -> Option<[i32; 3]> {
    match record.get("pos") {
        Some(Tag::IntArray(values)) if values.len() == 3 => Some([values[0], values[1], values[2]]),
        _ => None,
    }
}

fn unix_seconds() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().min(u64::from(u32::MAX)) as u32)
        .unwrap_or(0)
}

// ─────────────────────────────────────────────── commit atomique

const TX_TMP_SUFFIX: &str = ".poi.tmp";
const TX_BAK_SUFFIX: &str = ".poi.bak";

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

/// Écrit tous les `.tmp`, puis renomme chaque cible avec `.bak` de secours.
/// Un échec restaure les fichiers déjà remplacés.
fn commit(files: BTreeMap<PathBuf, Vec<u8>>) -> Result<(), String> {
    let mut staged: Vec<StagedFile> = Vec::new();
    for (target, bytes) in files {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{} : {e}", parent.display()))?;
        }
        let existed = target.exists();
        if existed && !target.is_file() {
            cleanup_temps(&staged);
            return Err(format!(
                "{} : la cible existe mais n'est pas un fichier",
                target.display()
            ));
        }
        let tmp = sibling_with_suffix(&target, TX_TMP_SUFFIX);
        let written = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            cleanup_temps(&staged);
            return Err(format!("écriture {} : {e}", tmp.display()));
        }
        staged.push(StagedFile {
            target,
            tmp,
            bak: PathBuf::new(),
            existed,
            backed_up: false,
            committed: false,
        });
    }

    for index in 0..staged.len() {
        let bak = sibling_with_suffix(&staged[index].target, TX_BAK_SUFFIX);
        staged[index].bak = bak;
        if staged[index].existed {
            if let Err(e) = fs::copy(&staged[index].target, &staged[index].bak) {
                let reason = format!(
                    "sauvegarde de {} impossible : {e}",
                    staged[index].target.display()
                );
                return Err(rollback(&mut staged, reason));
            }
            staged[index].backed_up = true;
        }
        if let Err(e) = fs::rename(&staged[index].tmp, &staged[index].target) {
            let reason = format!(
                "commit de {} impossible : {e}",
                staged[index].target.display()
            );
            return Err(rollback(&mut staged, reason));
        }
        staged[index].committed = true;
    }

    for file in &staged {
        if file.backed_up {
            let _ = fs::remove_file(&file.bak);
        }
    }
    Ok(())
}

fn cleanup_temps(files: &[StagedFile]) {
    for file in files {
        let _ = fs::remove_file(&file.tmp);
    }
}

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
                            "restauration de {} impossible ({e} / {e2}) ; original dans {}",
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
            let _ = fs::remove_file(&file.bak);
            file.backed_up = false;
        }
        let _ = fs::remove_file(&file.tmp);
    }
    if problems.is_empty() {
        format!("{reason} — écriture POI annulée, fichiers originaux restaurés")
    } else {
        format!(
            "{reason} — ROLLBACK POI INCOMPLET : {}",
            problems.join(" ; ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mc-anvil-poi-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn edit(x: i32, y: i32, z: i32, kind: &str, free: i32, poi: &str) -> PoiRecordEdit {
        PoiRecordEdit {
            x,
            y,
            z,
            kind: kind.to_string(),
            free_tickets: free,
            poi: poi.to_string(),
        }
    }

    #[test]
    fn write_read_roundtrip_home_job_bell() {
        let dir = temp_dir("roundtrip");
        let edits = vec![
            edit(10, 64, 10, "minecraft:home", 0, "poi"),
            edit(12, 65, 10, "minecraft:farmer", 1, "poi"),
            edit(14, 70, 10, "minecraft:meeting", 32, "poi"),
        ];
        assert_eq!(write_poi(&dir, &edits).unwrap(), 3);

        let mut back = read_poi(&dir, "poi").unwrap();
        back.sort_by_key(|r| r.pos());
        let mut expected: Vec<PoiRecord> = edits
            .iter()
            .map(|e| PoiRecord {
                x: e.x,
                y: e.y,
                z: e.z,
                kind: e.kind.clone(),
                free_tickets: e.free_tickets,
            })
            .collect();
        expected.sort_by_key(|r| r.pos());
        assert_eq!(back, expected);

        // Le chemin attendu existe bien (`poi/r.0.0.mca` pour ces chunks).
        assert!(dir.join("poi/r.0.0.mca").is_file());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn update_in_place_and_preserve_unknown_nbt() {
        let dir = temp_dir("preserve");
        let path = dir.join("poi/r.0.0.mca");
        fs::create_dir_all(dir.join("poi")).unwrap();
        let mut section = Tag::Compound(vec![
            ("Valid".to_string(), Tag::Byte(1)),
            (
                "Records".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("pos".to_string(), Tag::IntArray(vec![1, 64, 1])),
                        ("type".to_string(), Tag::String("minecraft:home".into())),
                        ("free_tickets".to_string(), Tag::Int(0)),
                        ("modded_field".to_string(), Tag::String("gardé".into())),
                    ])],
                },
            ),
            ("UnknownSectionField".to_string(), Tag::Int(9)),
        ]);
        // Un champ inconnu au niveau de la section est conservé.
        if let Tag::Compound(entries) = &mut section {
            entries.insert(1, ("Extra".to_string(), Tag::Byte(3)));
        }
        let chunk = Root::new(Tag::Compound(vec![
            ("UnknownRoot".to_string(), Tag::String("racine".into())),
            (
                "Sections".to_string(),
                Tag::Compound(vec![("4".to_string(), section)]),
            ),
            ("DataVersion".to_string(), Tag::Int(DATA_VERSION)),
        ]));
        // Un chunk voisin inconnu (aucune section modifiée) doit survivre.
        let neighbour = Root::new(Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(DATA_VERSION)),
            (
                "Sections".to_string(),
                Tag::Compound(vec![(
                    "0".to_string(),
                    Tag::Compound(vec![(
                        "Records".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![
                                ("pos".to_string(), Tag::IntArray(vec![100, 5, 100])),
                                (
                                    "type".to_string(),
                                    Tag::String("minecraft:librarian".into()),
                                ),
                                ("free_tickets".to_string(), Tag::Int(1)),
                            ])],
                        },
                    )]),
                )]),
            ),
        ]));
        region::write_region(
            &path,
            &[
                ChunkRecord {
                    local_x: 0,
                    local_z: 0,
                    timestamp: 1,
                    nbt: chunk,
                },
                ChunkRecord {
                    local_x: 1,
                    local_z: 0,
                    timestamp: 1,
                    nbt: neighbour.clone(),
                },
            ],
        )
        .unwrap();

        write_poi(&dir, &[edit(1, 64, 1, "minecraft:farmer", 1, "poi")]).unwrap();

        let rf = RegionFile::open(&path).unwrap();
        let records = rf.read_all().unwrap();
        let updated = records
            .iter()
            .find(|r| r.local_x == 0 && r.local_z == 0)
            .unwrap();
        assert_eq!(
            updated.nbt.tag.get("UnknownRoot").and_then(Tag::as_str),
            Some("racine")
        );
        let record = updated
            .nbt
            .tag
            .get("Sections")
            .and_then(|s| s.get("4"))
            .and_then(|s| s.get("Records"))
            .and_then(Tag::as_list)
            .unwrap()[0]
            .clone();
        assert_eq!(
            record.get("type").and_then(Tag::as_str),
            Some("minecraft:farmer")
        );
        assert_eq!(record.get("free_tickets").and_then(Tag::as_i32), Some(1));
        assert_eq!(
            record.get("modded_field").and_then(Tag::as_str),
            Some("gardé"),
            "champ inconnu du record préservé"
        );
        assert_eq!(
            updated
                .nbt
                .tag
                .get("Sections")
                .and_then(|s| s.get("4"))
                .and_then(|s| s.get("Extra"))
                .and_then(Tag::as_i8),
            Some(3),
            "champ inconnu de section préservé"
        );
        let untouched = records
            .iter()
            .find(|r| r.local_x == 1 && r.local_z == 0)
            .unwrap();
        assert_eq!(untouched.nbt, neighbour, "chunk voisin intact");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn creates_missing_dir_and_regions() {
        let dir = temp_dir("create");
        write_poi(
            &dir,
            &[
                edit(0, 64, 0, "minecraft:home", 1, "DIM-1/poi"),
                edit(0, 64, 0, "minecraft:home", 1, "dimensions/test/custom/poi"),
            ],
        )
        .unwrap();
        assert!(dir.join("DIM-1/poi/r.0.0.mca").is_file());
        assert!(dir.join("dimensions/test/custom/poi/r.0.0.mca").is_file());
        assert_eq!(read_poi(&dir, "DIM-1/poi").unwrap().len(), 1);
        assert_eq!(
            read_poi(&dir, "dimensions/test/custom/poi").unwrap().len(),
            1
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_bad_data_version_and_coordinates() {
        let dir = temp_dir("reject");
        fs::create_dir_all(dir.join("poi")).unwrap();
        let path = dir.join("poi/r.0.0.mca");
        let old = Root::new(Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3464)),
            ("Sections".to_string(), Tag::Compound(Vec::new())),
        ]));
        region::write_region(
            &path,
            &[ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 1,
                nbt: old.clone(),
            }],
        )
        .unwrap();
        let err = write_poi(&dir, &[edit(1, 64, 1, "minecraft:home", 1, "poi")]).unwrap_err();
        assert!(err.contains("DataVersion"), "{err}");
        // La région n'a pas été modifiée.
        assert_eq!(
            RegionFile::open(&path).unwrap().read_all().unwrap()[0].nbt,
            old
        );

        assert!(write_poi(&dir, &[edit(0, 400, 0, "minecraft:home", 1, "poi")]).is_err());
        assert!(write_poi(&dir, &[edit(0, 64, 0, "home", 1, "poi")]).is_err());
        assert!(write_poi(&dir, &[edit(0, 64, 0, "minecraft:home", 1, "../poi")]).is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_into_region_and_nbt_roundtrip() {
        let dir = temp_dir("nbt");
        write_poi(
            &dir,
            &[edit(-33, 70, 33, "minecraft:cartographer", 1, "poi")],
        )
        .unwrap();
        let path = dir.join("poi/r.-1.0.mca");
        assert!(path.is_file());
        let rf = RegionFile::open(&path).unwrap();
        let records = rf.read_all().unwrap();
        assert_eq!(records.len(), 1);
        // Le chunk relu passe un aller-retour NBT zlib sans perte.
        let raw = rf.read_raw(29, 2).unwrap().unwrap();
        let parsed = crate::nbt::parse(&raw).unwrap();
        assert_eq!(parsed, records[0].nbt);
        assert_eq!(read_poi(&dir, "poi").unwrap()[0].x, -33);
        fs::remove_dir_all(&dir).ok();
    }
}
