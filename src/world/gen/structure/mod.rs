//! Moteur de **structures** Vanilla 1.20.1 (`P2e`) : `StructureSet` /
//! `StructurePlacement` (`random_spread`, `concentric_rings`), `StructureStart`,
//! pièces (`StructurePiece`), templates NBT (`StructureTemplate`), `Beardifier`.
//!
//! ## Ordre et aléa
//!
//! Vanilla place les structures pendant `ChunkStatus.FEATURES`
//! (`ChunkGenerator.applyBiomeDecoration`) : pour chaque étape `k`, les
//! structures de l'étape (ordre **alphabétique** du registre — l'ordre du jar)
//! puis les features. Chaque placement reçoit
//! `WorldgenRandom.setFeatureSeed(decorationSeed, l, k)` où `l` est l'index de
//! la structure **parmi toutes les structures de son étape** (registre complet,
//! portées ou non). Ici, le même aléa est reproduit lors du terrain
//! (`generate_chunk_with_mask`), avant la décoration : les structures écrivent
//! dans le chunk courant avec une zone inscriptible = le chunk (chaque chunk
//! pose sa part, comme `StructureStart.placeInChunk`).
//!
//! ## Portée multi-chunks
//!
//! Une structure à cheval sur plusieurs chunks est **complète** : le start est
//! généré une fois (cache par `(set, chunk)`), sa boîte ajustée (`±12` pour
//! `terrain_adaptation`) détermine les chunks qui le « référencent » (rayon 8
//! chunks, comme `createReferences`), et chaque chunk pose les pièces dont la
//! boîte intersecte sa zone inscriptible. Les lectures hors du chunk courant
//! sont approximées (air pour les blocs, hauteur **bruit** via
//! `getBaseHeight`) : la position des pièces reste identique pour tous les
//! chunks (aucune couture), documenté dans le README.

pub mod beardifier;
pub mod bounding;
pub mod jigsaw;
pub mod manager;
pub mod piece;
pub mod placement;
pub mod runtime;
pub mod structures;
pub mod template;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;

use super::biome::{biome_registry, BiomeId, BiomeRegistry, BiomeSource};
use super::chunk_gen::{HeightmapKind, OverworldGenerator};
use super::rng::Rng;
use bounding::BoundingBox;
use placement::{ExclusionZone, FrequencyReduction, SpreadType, StructurePlacement, StructureSet};
use structures::Piece;
use template::StructureTemplate;
use crate::world::world::ChunkHasher;

/// Table de chaînes à hachage rapide (`ChunkHasher`) : les registres de
/// structures et tags de biomes sont consultés à chaque chunk (placement,
/// `blocking_biome`, exclusion de sets).
type FastStringMap<V> = HashMap<String, V, BuildHasherDefault<ChunkHasher>>;

/// `Structure.terrainAdaptation` (réexport pour les appelants).
pub use beardifier::TerrainAdjustment;

/// Entité à créer dans le monde par une structure (port de
/// `StructureTemplate.placeEntities` → `ServerLevelAccessor.addFreshEntityWithPassengers`
/// et de `MineShaftCorridor.createChest` → `MinecartChest`).
///
/// Produite pendant la génération (le `StructureWorld` du chunk la collecte) ;
/// `pos` est exprimée dans les coordonnées worldgen Vanilla tant qu'elle est
/// dans la pièce/template, puis convertie en coordonnées monde moteur
/// (`y - min_y`) par le gestionnaire de chunks.
#[derive(Clone, Debug, PartialEq)]
pub struct StructureEntitySpawn {
    /// Position exacte `(x, y, z)`.
    pub pos: (f64, f64, f64),
    /// Rotation finale Vanilla (degrés) : `yaw` (YRot), `pitch` (XRot).
    pub yaw: f32,
    pub pitch: f32,
    /// Identifiant d'entité sans namespace (`villager`, `chest_minecart`…).
    pub id: String,
    /// NBT de l'entité (`Pos` et `Rotation` finaux, sans `UUID`).
    pub nbt: crate::world::gen::nbt::Tag,
    /// `StructurePlaceSettings.shouldFinalizeEntities()` : vrai pour les
    /// pièces jigsaw (`SinglePoolElement`), l'app rejoue alors `finalizeSpawn`
    /// (variantes aléatoires `Horse`/`Sheep`/`Cat`,
    /// `Villager.assignProfessionWhenSpawned`).
    pub finalize_spawn: bool,
}

/// `ChunkGenerator.MAX_STRUCTURE_DISTANCE` : rayon (en chunks) des
/// « structure references ».
pub const MAX_STRUCTURE_DISTANCE: i32 = 8;

/// `StructureSet` réel (`worldgen/structure_set/*.json`) filtré aux biomes
/// possibles, avec les structures résolues.
#[derive(Clone, Debug)]
pub struct ResolvedStructureSet {
    pub name: String,
    pub entries: Vec<(usize, i32)>,
    pub placement: StructurePlacement,
}

/// Une structure du registre (`worldgen/structure/*.json`).
#[derive(Clone, Debug)]
pub struct StructureDef {
    /// `minecraft:desert_pyramid`.
    pub name: String,
    /// Nom court (`desert_pyramid`).
    pub short: String,
    pub biomes: Vec<BiomeId>,
    /// Index d'étape (`GenerationStep.Decoration`).
    pub step: usize,
    /// Index `l` de la structure **parmi toutes celles de son étape** (ordre
    /// alphabétique du registre, comme le chargement du jar) : entre dans la
    /// graine `setFeatureSeed(decorationSeed, l, k)`.
    pub step_index: usize,
    pub terrain_adaptation: TerrainAdjustment,
    pub kind: structures::StructureKind,
    /// `Structure.StructureSettings.spawn_overrides` brut (JSON) : surcharges
    /// de mobs par catégorie, consommées par `NaturalSpawner.getMobsAt`
    /// (forteresse, monument, avant-poste, hutte des marais, cité ancienne…).
    pub spawn_overrides: Value,
}

/// `StructureStart` : pièces générées pour un chunk de départ.
pub struct StructureStart {
    /// Index de la structure dans [`StructureRegistry::structures`].
    pub structure: usize,
    pub chunk: (i32, i32),
    pub pieces: Vec<Piece>,
    /// `pieceContainer.calculateBoundingBox()` (boîte brute des pièces).
    pub bounding_box: BoundingBox,
}

impl StructureStart {
    pub fn is_valid(&self) -> bool {
        !self.pieces.is_empty()
    }

    /// `StructureStart.getBoundingBox()` (`adjustBoundingBox` : `±12` si
    /// l'adaptation de terrain n'est pas `none`).
    pub fn adjusted_bounding_box(&self, adaptation: TerrainAdjustment) -> BoundingBox {
        if adaptation.adjusts_terrain() {
            self.bounding_box.inflated_by(12)
        } else {
            self.bounding_box
        }
    }
}

/// Tags de biomes (`tags/worldgen/biome/*.json`), résolus en `BiomeId`.
pub struct BiomeTags {
    map: FastStringMap<Vec<BiomeId>>,
}

impl BiomeTags {
    /// Charge tous les tags de biome depuis `<data_root>/../tags/worldgen/biome`.
    pub fn load(registry: &BiomeRegistry) -> Result<Self, String> {
        let dir = Path::new(super::router::DEFAULT_DATA_ROOT)
            .parent()
            .ok_or("racine worldgen introuvable")?
            .join("tags")
            .join("worldgen")
            .join("biome");
        let mut raw: HashMap<String, Vec<String>> = HashMap::new();
        let mut files: Vec<PathBuf> = walkdir::WalkDir::new(&dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
            .collect();
        files.sort();
        for path in files {
            let stem = path
                .strip_prefix(&dir)
                .map_err(|e| format!("tag invalide : {} ({e})", path.display()))?
                .with_extension("");
            let stem = stem
                .to_str()
                .ok_or_else(|| format!("tag invalide : {}", path.display()))?
                .replace('\\', "/");
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
            let json: Value = serde_json::from_str(&text)
                .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
            let values: Vec<String> = json
                .get("values")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            raw.insert(format!("minecraft:{stem}"), values);
        }
        let mut map: FastStringMap<Vec<BiomeId>> = FastStringMap::default();
        let names: Vec<String> = raw.keys().cloned().collect();
        for name in names {
            let mut visiting = Vec::new();
            let ids = resolve_tag(&name, &raw, registry, &mut visiting)?;
            map.insert(name, ids);
        }
        Ok(Self { map })
    }

    /// Biomes d'un tag (`#minecraft:has_structure/...`).
    ///
    /// Chemin chaud (`blocking_biome` de chaque cellule de mineshaft, filtres de
    /// placement) : aucune allocation quand le nom porte déjà le préfixe
    /// `minecraft:` (cas de tous les appels internes), hachage rapide.
    #[inline]
    pub fn get(&self, name: &str) -> &[BiomeId] {
        let short = name.strip_prefix('#').unwrap_or(name);
        if short.starts_with("minecraft:") {
            return self.map.get(short).map(|v| v.as_slice()).unwrap_or(&[]);
        }
        let key = format!("minecraft:{short}");
        self.map.get(&key).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

fn resolve_tag(
    name: &str,
    raw: &HashMap<String, Vec<String>>,
    registry: &BiomeRegistry,
    visiting: &mut Vec<String>,
) -> Result<Vec<BiomeId>, String> {
    let key = if name.starts_with("minecraft:") {
        name.to_string()
    } else {
        format!("minecraft:{}", name)
    };
    if visiting.iter().any(|n| n == &key) {
        return Err(format!("tag de biome cyclique : {key}"));
    }
    let Some(values) = raw.get(&key) else {
        // Tag absent du datapack : ensemble vide, comme une résolution sans
        // données (les 69 tags de `worldgen/tags/worldgen/biome` du jar sont
        // normalement tous présents).
        return Ok(Vec::new());
    };
    visiting.push(key.clone());
    let mut out = Vec::new();
    for value in values {
        if let Some(tag) = value.strip_prefix('#') {
            for id in resolve_tag(tag, raw, registry, visiting)? {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        } else if let Some(id) = registry.id(value) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    visiting.pop();
    Ok(out)
}

/// Registre des structures d'un monde (structures + sets + tags de biomes).
pub struct StructureRegistry {
    pub structures: Vec<StructureDef>,
    pub sets: Vec<ResolvedStructureSet>,
    /// Nom court → index.
    pub by_short: FastStringMap<usize>,
    /// Index du set par nom (`minecraft:desert_pyramids`).
    pub set_by_short: FastStringMap<usize>,
    pub biome_tags: BiomeTags,
    /// Positions de ring (strongholds) par index de set, calculées à la
    /// demande. La clé booléenne distingue les positions **brutes** (sans
    /// recherche de biome) des positions **raffinées** (`findBiomeHorizontal`,
    /// utilisées par le manager) : les deux caches ne se contaminent pas.
    pub rings: RefCell<
        HashMap<
            (usize, bool),
            Vec<(i32, i32)>,
            std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
        >,
    >,
    /// Graine du monde (rings).
    pub seed: i64,
    /// Pools jigsaw (`worldgen/template_pool/**`), chargés une fois.
    pub pools: jigsaw::TemplatePoolRegistry,
}

impl StructureRegistry {
    /// Registre vide (`generate_structures: false`) : aucun start, aucun set.
    /// Les autres consommateurs (beardifier, décoration) restent inchangés.
    pub fn empty(seed: i64) -> Self {
        Self {
            structures: Vec::new(),
            sets: Vec::new(),
            by_short: FastStringMap::default(),
            set_by_short: FastStringMap::default(),
            biome_tags: BiomeTags {
                map: FastStringMap::default(),
            },
            rings: RefCell::new(HashMap::default()),
            seed,
            pools: jigsaw::TemplatePoolRegistry::empty(),
        }
    }

    /// Charge `worldgen/structure/*.json` + `worldgen/structure_set/*.json` et
    /// filtre les sets dont aucun biome n'est possible (`hasBiomesForStructureSet`).
    pub fn load(root: &Path, possible_biomes: &[BiomeId], seed: i64) -> Result<Self, String> {
        let registry = biome_registry()?;
        let biome_tags = BiomeTags::load(registry)?;

        // 1) Structures (ordre alphabétique = ordre du registre Vanilla).
        let dir = root.join("structure");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map_err(|e| format!("lecture impossible de {} : {}", dir.display(), e))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
            .collect();
        files.sort();
        // Toutes les structures du registre (y compris Nether/End, portées ;
        // `StructureKind::Unsupported` reste le repli d'un type inconnu d'un
        // datapack) : l'index `l` de `setFeatureSeed` est calculé sur cette
        // liste **complète**, avant le filtre de biomes (Vanilla
        // `ChunkGenerator.applyBiomeDecoration` : `Map<step, List<Structure>>`
        // construit depuis le registre entier).
        let mut all_structures: Vec<StructureDef> = Vec::with_capacity(files.len());
        for path in &files {
            let short = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| format!("structure invalide : {}", path.display()))?
                .to_string();
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
            let json: Value = serde_json::from_str(&text)
                .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
            let biomes_tag = json
                .get("biomes")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("{} : `biomes` manquant", path.display()))?;
            let biomes = biome_tags.get(biomes_tag).to_vec();
            let step_name = json.get("step").and_then(|v| v.as_str()).unwrap_or("");
            let step = super::feature::STEP_NAMES
                .iter()
                .position(|s| *s == step_name)
                .unwrap_or(0);
            let terrain_adaptation = TerrainAdjustment::parse(
                json.get("terrain_adaptation")
                    .and_then(|v| v.as_str())
                    .unwrap_or("none"),
            );
            let kind = structures::StructureKind::parse(&short, &json)?;
            all_structures.push(StructureDef {
                name: format!("minecraft:{short}"),
                short,
                biomes,
                step,
                step_index: 0,
                terrain_adaptation,
                kind,
                spawn_overrides: json
                    .get("spawn_overrides")
                    .cloned()
                    .unwrap_or(Value::Null),
            });
        }
        // `l` : index de la structure parmi toutes celles de son étape, dans
        // l'ordre du registre **avant** filtrage par biomes possibles.
        for i in 0..all_structures.len() {
            let step = all_structures[i].step;
            all_structures[i].step_index = all_structures[..i]
                .iter()
                .filter(|s| s.step == step)
                .count();
        }
        // `hasBiomesForStructureSet` : ne garder que les structures dont au
        // moins un biome est possible dans la dimension.
        let mut structures = Vec::with_capacity(all_structures.len());
        let mut by_short: FastStringMap<usize> = FastStringMap::default();
        for def in all_structures {
            if !def.biomes.iter().any(|b| possible_biomes.contains(b)) {
                continue;
            }
            by_short.insert(def.short.clone(), structures.len());
            structures.push(def);
        }

        // 2) Structure sets.
        let set_dir = root.join("structure_set");
        let mut set_files: Vec<PathBuf> = std::fs::read_dir(&set_dir)
            .map_err(|e| format!("lecture impossible de {} : {}", set_dir.display(), e))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
            .collect();
        set_files.sort();
        let mut sets = Vec::new();
        let mut set_by_short: FastStringMap<usize> = FastStringMap::default();
        for path in &set_files {
            let short = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| format!("set invalide : {}", path.display()))?
                .to_string();
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
            let json: Value = serde_json::from_str(&text)
                .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
            let Some(entries_json) = json.get("structures").and_then(|v| v.as_array()) else {
                continue;
            };
            let mut entries: Vec<(usize, i32)> = Vec::new();
            for entry in entries_json {
                let name = entry
                    .get("structure")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let weight = entry.get("weight").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
                let short_name = name.strip_prefix("minecraft:").unwrap_or(name);
                if let Some(index) = by_short.get(short_name) {
                    entries.push((*index, weight));
                }
            }
            if entries.is_empty() {
                // Aucune structure du set n'a de biome possible ici (nether/end).
                continue;
            }
            let Some(placement_json) = json.get("placement") else {
                continue;
            };
            let placement = parse_placement(placement_json, &biome_tags, registry)?;
            let index = sets.len();
            set_by_short.insert(short.clone(), index);
            sets.push(ResolvedStructureSet {
                name: format!("minecraft:{short}"),
                entries,
                placement,
            });
        }

        // 3) Pools jigsaw (`template_pool/**`) + `processor_list/*.json`.
        let pools = jigsaw::TemplatePoolRegistry::load(root)?;

        Ok(Self {
            structures,
            sets,
            by_short,
            set_by_short,
            biome_tags,
            rings: RefCell::new(HashMap::default()),
            seed,
            pools,
        })
    }

    /// Nombre de structures portées (diagnostic).
    pub fn supported_count(&self) -> usize {
        self.structures
            .iter()
            .filter(|s| !matches!(s.kind, structures::StructureKind::Unsupported(_)))
            .count()
    }

    /// `is_structure_chunk` d'un set (frequency + exclusion + rings).
    pub fn set_is_structure_chunk(&self, set_index: usize, x: i32, z: i32) -> bool {
        let Some(set) = self.sets.get(set_index) else {
            return false;
        };
        if let StructurePlacement::ConcentricRings {
            distance,
            spread,
            count,
            ..
        } = set.placement
        {
            // Variante **brute** : le manager utilise la version raffinée
            // (`ring_chunks_refined`) avec la source de biomes du générateur.
            let rings = self.ring_chunks(set_index, distance, spread, count);
            return rings.contains(&(x, z));
        }
        set.placement
            .is_structure_chunk(self.seed, x, z, || match &set.placement {
                StructurePlacement::RandomSpread {
                    exclusion_zone: Some(zone),
                    ..
                } => self.has_structure_chunk_in_range(&zone.other_set, x, z, zone.chunk_count),
                _ => false,
            })
    }

    /// `ChunkGeneratorStructureState.hasStructureChunkInRange(otherSet, …)`.
    pub fn has_structure_chunk_in_range(
        &self,
        other_set: &str,
        x: i32,
        z: i32,
        chunk_count: i32,
    ) -> bool {
        let short = other_set.strip_prefix("minecraft:").unwrap_or(other_set);
        let Some(&set_index) = self.set_by_short.get(short) else {
            return false;
        };
        let Some(set) = self.sets.get(set_index) else {
            return false;
        };
        match &set.placement {
            StructurePlacement::RandomSpread {
                spacing,
                separation,
                salt,
                spread_type,
                ..
            } => {
                let (i0, i1) = (
                    (x - chunk_count).div_euclid(*spacing),
                    (x + chunk_count).div_euclid(*spacing),
                );
                let (j0, j1) = (
                    (z - chunk_count).div_euclid(*spacing),
                    (z + chunk_count).div_euclid(*spacing),
                );
                for i in i0..=i1 {
                    for j in j0..=j1 {
                        let mut rng = Rng::legacy_seed(0);
                        rng.set_large_feature_with_salt(self.seed, i, j, *salt);
                        let k = spacing - separation;
                        let l = spread_type.evaluate(&mut rng, k);
                        let m = spread_type.evaluate(&mut rng, k);
                        let (cx, cz) = (i * spacing + l, j * spacing + m);
                        if (cx - x).abs() <= chunk_count && (cz - z).abs() <= chunk_count {
                            return true;
                        }
                    }
                }
                false
            }
            StructurePlacement::ConcentricRings { .. } => false,
        }
    }

    /// Positions de ring **brutes** d'un set (mémorisées) : tirage
    /// trigonométrique seul, sans recherche du biome préféré.
    pub fn ring_chunks(
        &self,
        set_index: usize,
        distance: i32,
        spread: i32,
        count: i32,
    ) -> Vec<(i32, i32)> {
        if let Some(v) = self.rings.borrow().get(&(set_index, false)) {
            return v.clone();
        }
        let rings = placement::concentric_ring_chunks(self.seed, distance, spread, count);
        self.rings
            .borrow_mut()
            .insert((set_index, false), rings.clone());
        rings
    }

    /// Positions de ring **raffinées** (Vanilla) : chaque anneau est déplacé
    /// vers un biome de `preferred` dans un carré de 112 blocs autour du
    /// tirage (`BiomeSource.findBiomeHorizontal`). Mémorisées par set.
    pub fn ring_chunks_refined(
        &self,
        set_index: usize,
        distance: i32,
        spread: i32,
        count: i32,
        preferred: &[u16],
        fixed_biome: Option<u16>,
        biome_at_quart: impl FnMut(i32, i32) -> u16,
    ) -> Vec<(i32, i32)> {
        if let Some(v) = self.rings.borrow().get(&(set_index, true)) {
            return v.clone();
        }
        let rings = placement::concentric_ring_chunks_with_biomes(
            self.seed,
            distance,
            spread,
            count,
            preferred,
            fixed_biome,
            biome_at_quart,
        );
        // Vanilla garde un `List<ChunkPos>` (doublons possibles après
        // raffinement) ; `StructureManager` ne retient qu'un start par chunk,
        // on déduplique donc les candidats en gardant l'ordre du tirage.
        let mut seen = std::collections::HashSet::new();
        let rings: Vec<(i32, i32)> = rings
            .into_iter()
            .filter(|pos| seen.insert(*pos))
            .collect();
        self.rings
            .borrow_mut()
            .insert((set_index, true), rings.clone());
        rings
    }

    /// `Structure.biomes` contient le biome du point d'échantillonnage.
    pub fn biome_allowed(&self, structure: usize, biome: BiomeId) -> bool {
        self.structures
            .get(structure)
            .map(|s| s.biomes.contains(&biome))
            .unwrap_or(false)
    }
}

/// Parse un `StructurePlacement` JSON.
fn parse_placement(
    json: &Value,
    tags: &BiomeTags,
    _registry: &BiomeRegistry,
) -> Result<StructurePlacement, String> {
    let ty = json.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let locate_offset = json
        .get("locate_offset")
        .and_then(|v| v.as_array())
        .map(|a| {
            (
                a.first().and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                a.get(1).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                a.get(2).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            )
        })
        .unwrap_or((0, 0, 0));
    let frequency_reduction = FrequencyReduction::parse(
        json.get("frequency_reduction_method")
            .and_then(|v| v.as_str())
            .unwrap_or("default"),
    );
    let frequency = json
        .get("frequency")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0) as f32;
    let salt = json.get("salt").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let exclusion_zone = json.get("exclusion_zone").map(|zone| ExclusionZone {
        other_set: zone
            .get("other_set")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        chunk_count: zone
            .get("chunk_count")
            .and_then(|v| v.as_i64())
            .unwrap_or(1) as i32,
    });
    match ty {
        "minecraft:random_spread" => Ok(StructurePlacement::RandomSpread {
            locate_offset,
            frequency_reduction,
            frequency,
            salt,
            exclusion_zone,
            spacing: json.get("spacing").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
            separation: json.get("separation").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            spread_type: SpreadType::parse(
                json.get("spread_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("linear"),
            ),
        }),
        "minecraft:concentric_rings" => {
            let preferred: Vec<u16> = json
                .get("preferred_biomes")
                .map(|v| match v {
                    Value::String(s) => tags.get(s).iter().map(|b| b.0).collect(),
                    Value::Array(arr) => arr
                        .iter()
                        .filter_map(|v| v.as_str())
                        .flat_map(|s| tags.get(s).iter().map(|b| b.0))
                        .collect(),
                    _ => Vec::new(),
                })
                .unwrap_or_default();
            Ok(StructurePlacement::ConcentricRings {
                distance: json.get("distance").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                spread: json.get("spread").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                count: json.get("count").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                preferred_biomes: preferred,
            })
        }
        other => Err(format!("placement inconnu : {other}")),
    }
}

/// Contexte de génération d'un start (`Structure.GenerationContext`).
pub struct GenContext<'a> {
    pub gen: &'a OverworldGenerator,
    pub chunk: (i32, i32),
    pub random: Rng,
    pub seed: i64,
}

impl<'a> GenContext<'a> {
    /// `ChunkPos.getMinBlockX()`.
    pub fn min_block_x(&self) -> i32 {
        self.chunk.0 * 16
    }

    /// `ChunkPos.getMinBlockZ()`.
    pub fn min_block_z(&self) -> i32 {
        self.chunk.1 * 16
    }

    /// `ChunkPos.getMiddleBlockX/Z`.
    pub fn middle(&self) -> (i32, i32) {
        (self.min_block_x() + 8, self.min_block_z() + 8)
    }

    /// `ChunkGenerator.getFirstOccupiedHeight` = `getBaseHeight - 1`.
    pub fn first_occupied_height(&self, x: i32, z: i32, kind: HeightmapKind) -> i32 {
        self.gen.base_height_of(x, z, kind) - 1
    }

    /// `Structure.getLowestY(context, dx, dz)`.
    pub fn lowest_y(&self, dx: i32, dz: i32) -> i32 {
        let x = self.min_block_x();
        let z = self.min_block_z();
        let heights = [
            self.first_occupied_height(x, z, HeightmapKind::WorldSurfaceWg),
            self.first_occupied_height(x, z + dz, HeightmapKind::WorldSurfaceWg),
            self.first_occupied_height(x + dx, z, HeightmapKind::WorldSurfaceWg),
            self.first_occupied_height(x + dx, z + dz, HeightmapKind::WorldSurfaceWg),
        ];
        heights.into_iter().min().unwrap_or(0)
    }

    /// `Structure.onTopOfChunkCenter` : stub au centre du chunk, au-dessus du
    /// premier bloc du heightmap demandé.
    pub fn on_top_of_chunk_center(&self, kind: HeightmapKind) -> (i32, i32, i32) {
        let (x, z) = self.middle();
        (x, self.first_occupied_height(x, z, kind), z)
    }

    /// `Structure.isValidBiome` : biome quart au point du stub.
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> BiomeId {
        self.gen.biome_at_quart(x >> 2, y >> 2, z >> 2)
    }

    /// `StructureTemplateManager.getOrCreate` (cache thread-local).
    pub fn template(&self, name: &str) -> Result<Rc<StructureTemplate>, String> {
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        self.gen.template(short)
    }

    /// `Structure.GenerationContext.random`.
    pub fn random_mut(&mut self) -> &mut Rng {
        &mut self.random
    }
}

/// Graine de décoration d'un chunk (`WorldgenRandom.setDecorationSeed`).
pub fn decoration_seed(level_seed: i64, chunk_x: i32, chunk_z: i32) -> i64 {
    super::feature::set_decoration_seed(level_seed, chunk_x * 16, chunk_z * 16)
}

/// `BiomeSource::possible_biomes` (filtre des sets).
pub fn possible_biomes(source: &BiomeSource) -> Vec<BiomeId> {
    source.possible_biomes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags_de_test() -> (HashMap<String, Vec<BiomeId>>, BiomeTags) {
        let entries: Vec<(&str, Vec<BiomeId>)> = vec![
            ("minecraft:mineshaft_blocking", vec![BiomeId(7)]),
            ("minecraft:required_ocean_monument_surrounding", vec![BiomeId(3), BiomeId(4)]),
            ("minecraft:has_structure/village_plains", vec![BiomeId(1)]),
        ];
        let mut old: HashMap<String, Vec<BiomeId>> = HashMap::new();
        let mut new: FastStringMap<Vec<BiomeId>> = FastStringMap::default();
        for (k, v) in entries {
            old.insert(k.to_string(), v.clone());
            new.insert(k.to_string(), v);
        }
        (old, BiomeTags { map: new })
    }

    fn old_get<'a>(map: &'a HashMap<String, Vec<BiomeId>>, name: &str) -> &'a [BiomeId] {
        let name = if name.starts_with('#') {
            name.to_string()
        } else {
            format!("#{}", name)
        };
        let short = name.trim_start_matches('#');
        let key = if short.starts_with("minecraft:") {
            short.to_string()
        } else {
            format!("minecraft:{}", short)
        };
        map.get(&key).map(|v| v.as_slice()).unwrap_or(&[])
    }

    #[test]
    fn biome_tags_get_sans_allocation_et_prefixes() {
        let (old, new) = tags_de_test();
        for name in [
            "#minecraft:mineshaft_blocking",
            "minecraft:mineshaft_blocking",
            "#mineshaft_blocking",
            "mineshaft_blocking",
            "#minecraft:required_ocean_monument_surrounding",
            "#minecraft:has_structure/village_plains",
            "#minecraft:absent",
            "",
        ] {
            assert_eq!(new.get(name), old_get(&old, name), "nom {name:?}");
        }
        assert_eq!(new.get("#minecraft:mineshaft_blocking"), &[BiomeId(7)]);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 500 000 lectures de tag de
    /// biome (`blocking_biome` / filtres de placement) — ancienne version
    /// `HashMap` SipHash + allocations de clé contre table `ChunkHasher` sans
    /// allocation. Le résultat lu est identique.
    #[test]
    #[ignore]
    fn bench_biome_tags_lookup() {
        let (old, new) = tags_de_test();
        let names = [
            "#minecraft:mineshaft_blocking",
            "#minecraft:required_ocean_monument_surrounding",
            "#minecraft:has_structure/village_plains",
        ];
        let iters = 500_000usize;
        let t0 = std::time::Instant::now();
        let mut acc = 0usize;
        for i in 0..iters {
            acc += old_get(&old, names[i % names.len()]).len();
        }
        let old_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        let mut acc2 = 0usize;
        for i in 0..iters {
            acc2 += new.get(names[i % names.len()]).len();
        }
        let new_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(acc, acc2);
        println!(
            "[BIOME-TAGS-BENCH] {iters} lectures : HashMap+alloc SipHash {old_ms:.2} ms, ChunkHasher sans alloc {new_ms:.2} ms, gain ×{:.2}",
            old_ms / new_ms.max(1e-9)
        );
    }
}
