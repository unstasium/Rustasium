//! `StructureManager` (port ciblé de `world/level/StructureManager.java` et
//! `ChunkGenerator.createStructures`/`createReferences`/`applyBiomeDecoration`).
//!
//! Pour un chunk `C`, les starts **référencés** sont ceux dont le chunk de
//! départ est à ≤ 8 chunks (`MAX_STRUCTURE_DISTANCE`) et dont la boîte ajustée
//! (`±12` si `terrain_adaptation`) intersecte la zone 2D de `C` — exactement
//! `createReferences` + `startsForStructure`. Les starts sont générés à la
//! demande (`Structure.generate`) et **mis en cache** par `(set, chunk)` :
//! déterministes, ils sont identiques pour tous les chunks qui les voient
//! (aucune couture entre chunks).
//!
//! Le placement (`placeInChunk`) écrit dans le chunk courant avec la zone
//! inscriptible de `C` ; l'aléa est `setFeatureSeed(decorationSeed, l, k)`
//! (WorldgenRandom sur Xoroshiro) comme `applyBiomeDecoration`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use super::super::chunk_gen::{HeightmapKind, OverworldGenerator};
use super::super::rng::Rng;
use super::beardifier::{Beardifier, Rigid, TerrainAdjustment};
use super::bounding::BoundingBox;
use super::piece::StructureWorld;
use super::placement::StructurePlacement;
use super::structures;
use super::template::StructureTemplate;
use super::{GenContext, StructureStart, MAX_STRUCTURE_DISTANCE};
use crate::world::chunk::Chunk;

/// Vue du monde pendant le placement : le chunk courant.
///
/// - lectures/écritures **dans** le chunk : état réel (une écriture est relue
///   par les processeurs suivants de la même passe) ;
/// - hors du chunk : lecture = air, écriture ignorée (portée documentée) ;
/// - hauteurs : `getBaseHeight` (niveau bruit, déterministe **pour tous les
///   chunks** → la position d'une pièce est la même quelle que soit la part
///   posée, ce qui évite les coutures).
pub struct ChunkStructureWorld<'a> {
    chunk: &'a mut Chunk,
    gen: &'a OverworldGenerator,
    min_y: i32,
    max_y: i32,
    /// Cache des hauteurs `getBaseHeight` hors du chunk : `isInterior`
    /// (mineshaft, décorations) appelle `getHeight` des centaines de fois par
    /// pièce ; sans cache chaque appel crée un `NoiseChunk` complet (~0,5 ms).
    height_cache: RefCell<
        HashMap<
            (HeightmapKind, i32, i32),
            i32,
            std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
        >,
    >,
    /// Heightmaps du chunk courant (primées avant les écritures de structures,
    /// comme la région Vanilla à `FEATURES`) : les colonnes du chunk sont
    /// lues directement, sans rejouer le bruit.
    heights: super::super::chunk_gen::Heightmaps,
}

impl<'a> ChunkStructureWorld<'a> {
    pub fn new(chunk: &'a mut Chunk, gen: &'a OverworldGenerator) -> Self {
        let heights = super::super::chunk_gen::Heightmaps::prime(chunk, gen.settings.min_y);
        Self {
            chunk,
            gen,
            min_y: gen.settings.min_y,
            max_y: gen.settings.min_y + gen.settings.height,
            height_cache: RefCell::new(HashMap::default()),
            heights,
        }
    }

    #[inline]
    fn in_chunk(&self, x: i32, z: i32) -> bool {
        (x >> 4) == self.chunk.chunk_x && (z >> 4) == self.chunk.chunk_z
    }
}

impl StructureWorld for ChunkStructureWorld<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < self.min_y || y >= self.max_y || !self.in_chunk(x, z) {
            return 0;
        }
        self.chunk.get_state(
            (x & 15) as usize,
            (y - self.min_y) as usize,
            (z & 15) as usize,
        )
    }

    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if y < self.min_y || y >= self.max_y || !self.in_chunk(x, z) {
            return;
        }
        self.chunk.set_state(
            (x & 15) as usize,
            (y - self.min_y) as usize,
            (z & 15) as usize,
            state,
        );
    }

    fn get_height(&self, kind: HeightmapKind, x: i32, z: i32) -> i32 {
        if self.in_chunk(x, z) {
            // Heightmap réelle du chunk (post-carvers, avant structures).
            return self
                .heights
                .get_first_available(kind, (x & 15) as usize, (z & 15) as usize);
        }
        if let Some(value) = self.height_cache.borrow().get(&(kind, x, z)) {
            return *value;
        }
        let value = self.gen.base_height_of(x, z, kind);
        self.height_cache.borrow_mut().insert((kind, x, z), value);
        value
    }

    fn min_y(&self) -> i32 {
        self.min_y
    }

    fn max_y(&self) -> i32 {
        self.max_y
    }

    fn seed(&self) -> i64 {
        self.gen.seed
    }

    fn blocking_biome(&self, x: i32, y: i32, z: i32) -> bool {
        let biome = self.gen.biome_at_quart(x >> 2, y >> 2, z >> 2);
        self.gen
            .structures
            .biome_tags
            .get("#minecraft:mineshaft_blocking")
            .contains(&biome)
    }

    /// Coffre/distributeur/bloc suspect de structure : la table de butin est
    /// mise en attente par position (les block entities n'existent pas encore
    /// au worldgen). Le bloc doit être un conteneur **effectivement écrit**
    /// dans le chunk (`chest`, `dispenser` pour les pièges du temple de jungle,
    /// ou `suspicious_sand`/`suspicious_gravel`).
    fn set_chest_loot(&mut self, x: i32, y: i32, z: i32, table: &str) {
        self.set_chest_loot_with_seed(x, y, z, table, 0);
    }

    fn set_chest_loot_with_seed(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        table: &str,
        seed: i64,
    ) {
        if y < self.min_y || y >= self.max_y || !self.in_chunk(x, z) {
            return;
        }
        let state = self.chunk.get_state(
            (x & 15) as usize,
            (y - self.min_y) as usize,
            (z & 15) as usize,
        );
        let block = crate::world::block::block_of_state(state);
        let dispenser = crate::minecraft_data::id_by_name("dispenser").unwrap_or(u16::MAX);
        if !crate::world::block_entity::chest::is_chest_block(block)
            && block != dispenser
            && !crate::world::block_entity::brushable::is_brushable_block(block)
        {
            return;
        }
        crate::world::block_entity::set_pending_chest_loot_with_seed((x, y, z), table, seed);
    }

    /// `StructureTemplateManager.getOrCreate` : templates NBT du moteur
    /// jigsaw (cache du générateur).
    fn template(&self, name: &str) -> Option<Rc<StructureTemplate>> {
        self.gen.template(name).ok()
    }

    /// `FeaturePoolElement.place` : pose la `PlacedFeature` (décor des
    /// villages, sculk de l'ancienne cité) dans une vue `WorldGenRegion`
    /// mono-chunk limitée au chunk courant (les écritures hors chunk sont
    /// ignorées, approximation documentée des structures).
    fn place_feature(&mut self, name: &str, rng: &mut Rng, pos: (i32, i32, i32)) -> bool {
        let full = if name.contains(':') {
            name.to_string()
        } else {
            format!("minecraft:{name}")
        };
        let Some(placed) = self.gen.features.placed_all.get(&full).cloned() else {
            return false;
        };
        let min_y = self.min_y;
        let height = self.max_y - self.min_y;
        let center = (self.chunk.chunk_x, self.chunk.chunk_z);
        let mask = super::super::carver::CarvingMask::new(min_y, height);
        let ok = {
            let gen = self.gen;
            let mut region = super::super::feature::WorldGenRegion::new_single(
                &mut *self.chunk,
                center,
                gen,
                &mask,
            );
            super::super::feature::place_placed_without_biome(
                &mut region,
                &placed,
                rng,
                super::super::feature::Pos::new(pos.0, pos.1, pos.2),
            )
        };
        if ok {
            self.heights = super::super::chunk_gen::Heightmaps::prime(&*self.chunk, min_y);
        }
        ok
    }

    /// `StructureTemplate.placeInWorld` : NBT d'un bloc du template. La vue
    /// du chunk le convertit en coordonnées monde moteur (`y - min_y`) et le
    /// met en attente pour `World::register_pending_containers`.
    fn set_block_entity(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        nbt: &super::super::nbt::Tag,
    ) {
        if y < self.min_y || y >= self.max_y || !self.in_chunk(x, z) {
            return;
        }
        super::template::set_pending_block_entity(
            self.gen.dimension,
            self.gen.seed,
            (x, y - self.min_y, z),
            nbt.clone(),
        );
    }

    /// `StructureTemplate.placeEntities` / `MineShaftCorridor.createChest` :
    /// collecte l'entité pour le chunk courant. La position worldgen Vanilla
    /// est convertie en coordonnées monde moteur (`y - min_y`, comme
    /// `village_starts_for_chunk`/`spawned_entities`) ; `Pos` du NBT suit la
    /// même convention. Le filtre de chunk reprend celui de `spawned_entities`.
    fn spawn_template_entity(&mut self, mut spawn: super::StructureEntitySpawn) {
        let ly = spawn.pos.1 - self.min_y as f64;
        let height = (self.max_y - self.min_y) as f64;
        if !(0.0..height).contains(&ly) {
            return;
        }
        let x = spawn.pos.0;
        let z = spawn.pos.2;
        if (x.floor() as i32) >> 4 != self.chunk.chunk_x
            || (z.floor() as i32) >> 4 != self.chunk.chunk_z
        {
            return;
        }
        spawn.pos.1 = ly;
        if let crate::world::gen::nbt::Tag::Compound(entries) = &mut spawn.nbt {
            let value = crate::world::gen::nbt::Tag::List(vec![
                crate::world::gen::nbt::Tag::Double(spawn.pos.0),
                crate::world::gen::nbt::Tag::Double(spawn.pos.1),
                crate::world::gen::nbt::Tag::Double(spawn.pos.2),
            ]);
            if let Some((_, slot)) = entries.iter_mut().find(|(name, _)| name == "Pos") {
                *slot = value;
            } else {
                entries.push(("Pos".to_string(), value));
            }
        }
        self.chunk.structure_template_entity_spawns.push(spawn);
    }
}

/// Village **généré** visible depuis un chunk, exposé en lecture seule pour
/// l'intégration des entités (`App::mobs`).
///
/// Les villages sont des structures jigsaw : `StructureStart::pieces` porte
/// déjà les pièces, mais ni les villageois ni les POI n'existent dans le chunk
/// (le worldgen n'a pas de pipeline d'entités, cf. `jigsaw.rs`). Cette vue
/// décrit donc ce qu'il faut faire apparaître : un centre déterministe, le
/// nombre de villageois et la boîte (x/z) dans laquelle enregistrer les POI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VillageStartInfo {
    /// Chunk de départ (`StructureStart.chunk`) : clé de déduplication.
    pub start_chunk: (i32, i32),
    /// Nom court de la structure (`village_plains`, `village_desert`…).
    pub structure: String,
    /// Nombre de pièces du start (diagnostic/tests).
    pub pieces: usize,
    /// Centres des pièces (coordonnées monde, **y local moteur** 0..height).
    pub piece_positions: Vec<(i32, i32, i32)>,
    /// Centre du village (x/z du start, `y` local moteur au-dessus du sol).
    pub center: (i32, i32, i32),
    /// Boîte ajustée du start en coordonnées worldgen (`y` Vanilla -64..319).
    /// Seuls x/z servent au filtrage des POI.
    pub bounds: BoundingBox,
    /// Biome du centre, sans namespace (`plains`, `desert`…).
    pub biome: Option<String>,
    /// Nombre de villageois à faire apparaître (déterministe, ≥ 1).
    pub villagers: usize,
}

impl OverworldGenerator {
    /// `true` si `short` est une structure de village jigsaw.
    pub fn is_village_short(short: &str) -> bool {
        short.starts_with("village_")
    }

    /// Starts de village visibles depuis le chunk `(cx, cz)` (`createReferences`
    /// restreint au set `villages`). Lecture seule, déterministe : même résultat
    /// que pendant la génération, sans écrire dans un chunk.
    pub fn village_starts_for_chunk(&self, cx: i32, cz: i32) -> Vec<VillageStartInfo> {
        if !super::super::chunk_gen::generate_structures_enabled(self.seed, self.dimension) {
            return Vec::new();
        }
        let Some(&set_index) = self.structures.set_by_short.get("villages") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (px, pz) in self.candidate_chunks(set_index, cx, cz, MAX_STRUCTURE_DISTANCE) {
            let Some(start) = self.structure_start(set_index, px, pz) else {
                continue;
            };
            let def = &self.structures.structures[start.structure];
            if !Self::is_village_short(&def.short) {
                continue;
            }
            let bounds = start.adjusted_bounding_box(def.terrain_adaptation);
            if !bounds.intersects_xz(cx * 16, cz * 16, cx * 16 + 15, cz * 16 + 15) {
                continue;
            }
            let (bx, _, bz) = start.bounding_box.center();
            // `base_height` est un y Vanilla : conversion en y **local moteur**
            // (0 = `min_y`) pour que les positions soient utilisables par l'app.
            let y =
                (self.base_height(bx, bz) - self.settings.min_y).clamp(1, self.settings.height - 1);
            let biome = self
                .biome_key_at(bx, y + self.settings.min_y, bz)
                .strip_prefix("minecraft:")
                .map(str::to_string);
            let piece_positions: Vec<(i32, i32, i32)> = start
                .pieces
                .iter()
                .map(|p| {
                    let b = p.base().bounding_box;
                    let (x, _, z) = b.center();
                    let y = (self.base_height(x, z) - self.settings.min_y)
                        .clamp(1, self.settings.height - 1);
                    (x, y, z)
                })
                .collect();
            // Un village Vanilla a toujours plusieurs villageois ; on en dérive
            // un nombre borné du nombre de pièces (maisons + place centrale).
            let villagers = ((start.pieces.len() + 2) / 3).clamp(1, 4);
            out.push(VillageStartInfo {
                start_chunk: start.chunk,
                structure: def.short.clone(),
                pieces: start.pieces.len(),
                piece_positions,
                center: (bx, y, bz),
                bounds,
                biome,
                villagers,
            });
        }
        out.sort_by_key(|v| v.start_chunk);
        out.dedup_by_key(|v| v.start_chunk);
        out
    }

    /// `StructureTemplateManager.getOrCreate` (cache thread-local).
    pub fn template(&self, short: &str) -> Result<Rc<StructureTemplate>, String> {
        let cached = self.templates.borrow().get(short).cloned();
        if let Some(value) = cached {
            return value.ok_or_else(|| format!("template absent : {short}"));
        }
        let root = Path::new(super::super::router::DEFAULT_DATA_ROOT)
            .parent()
            .ok_or("racine worldgen introuvable")?
            .join("structures")
            .join(format!("{short}.nbt"));
        let loaded = StructureTemplate::load(&root).map(Rc::new);
        let value = loaded.clone().ok();
        self.templates.borrow_mut().insert(short.to_string(), value);
        loaded
    }

    /// Portée (en chunks) des starts d'un set qui peuvent intersecter un
    /// chunk donné.
    ///
    /// - `None` : aucun de ses types n'est porté (`Unsupported`) — inutile de
    ///   parcourir la grille de placement ;
    /// - `Some(0)` : chaque pièce reste dans son chunk de départ (trésor
    ///   enterré) — seul le chunk courant peut être un start visible ;
    /// - `Some(MAX_STRUCTURE_DISTANCE)` : portée Vanilla (pièces multi-chunks).
    fn set_reach_chunks(&self, set_index: usize) -> Option<i32> {
        let set = self.structures.sets.get(set_index)?;
        if set.entries.is_empty()
            || set.entries.iter().all(|(i, _)| {
                matches!(
                    self.structures.structures[*i].kind,
                    structures::StructureKind::Unsupported(_)
                )
            })
        {
            return None;
        }
        let confined = set.placement.spacing() == 1
            && set.entries.iter().all(|(i, _)| {
                matches!(
                    self.structures.structures[*i].kind,
                    structures::StructureKind::BuriedTreasure
                )
            });
        Some(if confined { 0 } else { MAX_STRUCTURE_DISTANCE })
    }

    /// Chunks de départ potentiels d'un set à ≤ `radius` chunks de `(cx, cz)`.
    pub fn candidate_chunks(
        &self,
        set_index: usize,
        cx: i32,
        cz: i32,
        radius: i32,
    ) -> Vec<(i32, i32)> {
        let Some(set) = self.structures.sets.get(set_index) else {
            return Vec::new();
        };
        let Some(reach) = self.set_reach_chunks(set_index) else {
            return Vec::new();
        };
        let radius = radius.min(reach);
        match &set.placement {
            StructurePlacement::RandomSpread { spacing, .. } => {
                let mut out = Vec::new();
                let i0 = (cx - radius).div_euclid(*spacing);
                let i1 = (cx + radius).div_euclid(*spacing);
                let j0 = (cz - radius).div_euclid(*spacing);
                let j1 = (cz + radius).div_euclid(*spacing);
                for i in i0..=i1 {
                    for j in j0..=j1 {
                        // `getPotentialStructureChunk` attend des coordonnées
                        // de **chunk** : `i * spacing` est le premier chunk de
                        // la cellule `(i, j)`.
                        let (px, pz) =
                            set.placement
                                .potential_chunk(self.seed, i * *spacing, j * *spacing);
                        if (px - cx).abs() <= radius && (pz - cz).abs() <= radius {
                            out.push((px, pz));
                        }
                    }
                }
                out
            }
            StructurePlacement::ConcentricRings {
                distance,
                spread,
                count,
                ..
            } => self
                .ring_chunks_for_set(set_index)
                .into_iter()
                .filter(|(x, z)| (x - cx).abs() <= radius && (z - cz).abs() <= radius)
                .collect(),
        }
    }

    /// Positions de ring **raffinées** d'un set (strongholds) : le tirage
    /// Vanilla déplace chaque anneau vers un biome préféré via
    /// `BiomeSource.findBiomeHorizontal` (carré de 112 blocs, RNG `fork`).
    /// `distance`, `spread` et `count` sont relus du placement du set.
    pub fn ring_chunks_for_set(&self, set_index: usize) -> Vec<(i32, i32)> {
        let Some(set) = self.structures.sets.get(set_index) else {
            return Vec::new();
        };
        let StructurePlacement::ConcentricRings {
            distance,
            spread,
            count,
            preferred_biomes,
        } = &set.placement
        else {
            return Vec::new();
        };
        let preferred: Vec<u16> = preferred_biomes.clone();
        let gen = self;
        let fixed_biome = gen.biomes.fixed().map(|source| source.biome.0);
        self.structures.ring_chunks_refined(
            set_index,
            *distance,
            *spread,
            *count,
            &preferred,
            fixed_biome,
            |quart_x, quart_z| gen.biome_at_quart(quart_x, 0, quart_z).0,
        )
    }

    /// `StructurePlacement.isStructureChunk` avec les rings **raffinés**
    /// (strongholds) ; les autres placements délèguent au registre.
    fn is_structure_chunk_for_set(&self, set_index: usize, x: i32, z: i32) -> bool {
        if let Some(set) = self.structures.sets.get(set_index) {
            if matches!(
                set.placement,
                StructurePlacement::ConcentricRings { .. }
            ) {
                return self.ring_chunks_for_set(set_index).contains(&(x, z));
            }
        }
        self.structures.set_is_structure_chunk(set_index, x, z)
    }

    /// Start d'un **set** pour un chunk de départ (diagnostic/tests) : même
    /// cache que [`Self::structure_starts_for_chunk`], sans parcourir les
    /// autres sets.
    pub fn structure_start_for_set(
        &self,
        set_index: usize,
        cx: i32,
        cz: i32,
    ) -> Option<Rc<StructureStart>> {
        self.structure_start(set_index, cx, cz)
    }

    /// Start d'un set pour un chunk de départ (cache).
    fn structure_start(&self, set_index: usize, cx: i32, cz: i32) -> Option<Rc<StructureStart>> {
        if !super::super::chunk_gen::generate_structures_enabled(self.seed, self.dimension) {
            return None;
        }
        let key = (set_index, cx, cz);
        let cached = self.structure_cache.borrow().get(&key).cloned();
        if let Some(value) = cached {
            return value;
        }
        let value = self.generate_start_for_set(set_index, cx, cz).map(Rc::new);
        {
            let mut cache = self.structure_cache.borrow_mut();
            // Éviction simple (les starts sont des fonctions pures du seed :
            // les recalculer ne change aucun résultat).
            if cache.len() > 50_000 {
                cache.clear();
            }
            cache.insert(key, value.clone());
        }
        value
    }

    /// `ChunkGenerator.createStructures` pour un chunk de départ.
    fn generate_start_for_set(&self, set_index: usize, cx: i32, cz: i32) -> Option<StructureStart> {
        if !self.is_structure_chunk_for_set(set_index, cx, cz) {
            return None;
        }
        let set = self.structures.sets.get(set_index)?;
        if set.entries.len() == 1 {
            return self.try_generate_structure(set.entries[0].0, cx, cz);
        }
        // Sélection pondérée (`WorldgenRandom(Legacy(0))` + `setLargeFeatureSeed`).
        // Le repli vers l'entrée suivante n'a lieu que si `Structure.generate`
        // échoue (biome, collision, pièces vides), comme
        // `ChunkGenerator.tryGenerateStructure`. En particulier une forteresse
        // du Nether (poids 2) n'est plus « Unsupported » : un tirage forteresse
        // valide renvoie bien `fortress`, jamais un bastion (poids 3).
        let mut list = set.entries.clone();
        let mut rng = Rng::legacy_seed(0);
        rng.set_large_feature_seed(self.seed, cx, cz);
        let mut total: i32 = list.iter().map(|(_, w)| *w).sum();
        while !list.is_empty() {
            let mut j = rng.next_int_bounded(total);
            let mut k = 0;
            for (index, (_, weight)) in list.iter().enumerate() {
                j -= weight;
                if j < 0 {
                    k = index;
                    break;
                }
            }
            if let Some(start) = self.try_generate_structure(list[k].0, cx, cz) {
                return Some(start);
            }
            total -= list[k].1;
            list.remove(k);
        }
        None
    }

    /// `ChunkGenerator.tryGenerateStructure` : `Structure.generate` +
    /// `isValidBiome`.
    fn try_generate_structure(&self, structure: usize, cx: i32, cz: i32) -> Option<StructureStart> {
        let def = self.structures.structures.get(structure)?;
        if matches!(def.kind, structures::StructureKind::Unsupported(_)) {
            return None;
        }
        let mut random = Rng::legacy_seed(0);
        random.set_large_feature_seed(self.seed, cx, cz);
        let mut ctx = GenContext {
            gen: self,
            chunk: (cx, cz),
            random,
            seed: self.seed,
        };
        let (_, pieces) =
            structures::find_valid_generation_point(&mut ctx, &def.kind, &def.biomes)?;
        if pieces.is_empty() {
            return None;
        }
        let boxes: Vec<BoundingBox> = pieces.iter().map(|p| p.base().bounding_box).collect();
        let bounding_box = BoundingBox::encapsulating(&boxes)?;
        Some(StructureStart {
            structure,
            chunk: (cx, cz),
            pieces,
            bounding_box,
        })
    }

    /// Starts référencés par un chunk (`createReferences` + `startsForStructure`),
    /// triés par (étape, index d'étape, chunk de départ).
    pub fn structure_starts_for_chunk(&self, cx: i32, cz: i32) -> Vec<Rc<StructureStart>> {
        if !super::super::chunk_gen::generate_structures_enabled(self.seed, self.dimension) {
            return Vec::new();
        }
        let mut out: Vec<Rc<StructureStart>> = Vec::new();
        for set_index in 0..self.structures.sets.len() {
            for (px, pz) in self.candidate_chunks(set_index, cx, cz, MAX_STRUCTURE_DISTANCE) {
                let Some(start) = self.structure_start(set_index, px, pz) else {
                    continue;
                };
                let def = &self.structures.structures[start.structure];
                let bbox = start.adjusted_bounding_box(def.terrain_adaptation);
                if bbox.intersects_xz(cx * 16, cz * 16, cx * 16 + 15, cz * 16 + 15) {
                    out.push(start);
                }
            }
        }
        out.sort_by_key(|s| {
            let def = &self.structures.structures[s.structure];
            (def.step, def.step_index, s.chunk)
        });
        out
    }

    /// `Beardifier.forStructuresInChunk` : pièces rigides à ≤ 12 blocs du chunk
    /// et jonctions jigsaw dans la fenêtre du noyau (`±12` autour du chunk).
    pub fn beardifier_for_chunk(
        &self,
        cx: i32,
        cz: i32,
        starts: &[Rc<StructureStart>],
    ) -> Option<Rc<Beardifier>> {
        use super::jigsaw::Projection;
        let mut rigid = Vec::new();
        let mut junctions = Vec::new();
        let min_x = cx * 16;
        let min_z = cz * 16;
        for start in starts {
            let def = &self.structures.structures[start.structure];
            if def.terrain_adaptation == TerrainAdjustment::None {
                continue;
            }
            for piece in &start.pieces {
                let base = piece.base();
                if !base.is_close_to_chunk(cx, cz, super::beardifier::BEARD_KERNEL_RADIUS) {
                    continue;
                }
                // `PoolElementStructurePiece` : seul un élément **rigide**
                // contribue au `Rigid` ; sa `ground_level_delta` est celle de
                // la pièce. Les autres types de pièces utilisent un delta nul.
                if let structures::Piece::Jigsaw(jigsaw) = piece {
                    if jigsaw.element.projection == Projection::Rigid {
                        rigid.push(Rigid {
                            box_: base.bounding_box,
                            terrain_adjustment: def.terrain_adaptation,
                            ground_level_delta: jigsaw.ground_level_delta,
                        });
                    }
                    for junction in &jigsaw.junctions {
                        if junction.source_x > min_x - 12
                            && junction.source_z > min_z - 12
                            && junction.source_x < min_x + 15 + 12
                            && junction.source_z < min_z + 15 + 12
                        {
                            junctions.push(super::beardifier::JigsawJunction {
                                source_x: junction.source_x,
                                source_ground_y: junction.source_ground_y,
                                source_z: junction.source_z,
                            });
                        }
                    }
                } else {
                    rigid.push(Rigid {
                        box_: base.bounding_box,
                        terrain_adjustment: def.terrain_adaptation,
                        ground_level_delta: 0,
                    });
                }
            }
        }
        if rigid.is_empty() && junctions.is_empty() {
            None
        } else {
            Some(Rc::new(Beardifier { rigid, junctions }))
        }
    }

    /// `ChunkGenerator.applyBiomeDecoration` (partie structures) pour le chunk
    /// courant : place les pièces des starts référencés qui intersectent la
    /// zone inscriptible.
    pub fn place_structures_in_chunk(&self, chunk: &mut Chunk, starts: &[Rc<StructureStart>]) {
        if starts.is_empty() {
            return;
        }
        let min_x = chunk.chunk_x * 16;
        let min_z = chunk.chunk_z * 16;
        let min_y = self.settings.min_y;
        let max_y = min_y + self.settings.height;
        let writable_base =
            BoundingBox::new(min_x, min_y + 1, min_z, min_x + 15, max_y - 1, min_z + 15);
        let deco = super::decoration_seed(self.seed, chunk.chunk_x, chunk.chunk_z);
        // Une seule vue pour le chunk (heightmaps primées une fois, avant les
        // écritures de structures).
        let mut world = ChunkStructureWorld::new(chunk, self);
        let mut i = 0usize;
        while i < starts.len() {
            let structure = starts[i].structure;
            let def = &self.structures.structures[structure];
            // `worldgenrandom.setFeatureSeed(deco, l, k)` puis placement de
            // tous les starts de cette structure dans ce chunk (RNG partagé).
            let mut rng = Rng::worldgen_seed(
                deco.wrapping_add(def.step_index as i64)
                    .wrapping_add(10_000i64.wrapping_mul(def.step as i64)),
            );
            while i < starts.len() && starts[i].structure == structure {
                let start = &starts[i];
                let mut pieces = start.pieces.clone();
                let first = pieces[0].base().bounding_box;
                let (bx, _, bz) = first.center();
                let original_pos = (bx, first.min_y, bz);
                let mut writable = writable_base;
                for piece in pieces.iter_mut() {
                    if piece.base().bounding_box.intersects(&writable) {
                        piece.post_process(
                            &mut world,
                            &mut rng,
                            &mut writable,
                            original_pos,
                            self.seed,
                        );
                        // Entités/objets repères de la pièce : positions
                        // worldgen → coordonnées monde moteur (`y - min_y`),
                        // filtrées au chunk courant.
                        for &((x, y, z), kind) in piece.spawned_entities() {
                            let ly = y - min_y;
                            if x >= min_x
                                && x < min_x + 16
                                && z >= min_z
                                && z < min_z + 16
                                && (0..self.settings.height).contains(&ly)
                            {
                                let entry = ((x, ly, z), kind);
                                if !world.chunk.structure_entity_spawns.contains(&entry) {
                                    world.chunk.structure_entity_spawns.push(entry);
                                }
                            }
                        }
                        for &((x, y, z), item, facing) in piece.spawned_items() {
                            let ly = y - min_y;
                            if x >= min_x
                                && x < min_x + 16
                                && z >= min_z
                                && z < min_z + 16
                                && (0..self.settings.height).contains(&ly)
                            {
                                let entry = ((x, ly, z), item, facing);
                                if !world.chunk.structure_item_spawns.contains(&entry) {
                                    world.chunk.structure_item_spawns.push(entry);
                                }
                            }
                        }
                    }
                }
                // `WoodlandMansionStructure.afterPlace` : piliers de
                // cobblestone sous le manoir, dans la zone du chunk courant.
                if matches!(
                    start.pieces.first(),
                    Some(structures::Piece::WoodlandMansion(_))
                ) {
                    structures::woodland_mansion::after_place(
                        &mut world,
                        &start.pieces,
                        &writable_base,
                        min_y,
                    );
                }
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trouve un start de village pour la graine (cellules de placement réelles).
    fn village_start(seed: i64) -> (std::rc::Rc<StructureStart>, VillageStartInfo) {
        let gen = OverworldGenerator::load(seed).expect("données worldgen");
        let set = *gen
            .structures
            .set_by_short
            .get("villages")
            .expect("set villages");
        let spacing = gen.structures.sets[set].placement.spacing().max(1);
        for i in -8..=8 {
            for j in -8..=8 {
                let (cx, cz) = gen.structures.sets[set].placement.potential_chunk(
                    gen.structures.seed,
                    i * spacing,
                    j * spacing,
                );
                let Some(start) = gen.structure_start_for_set(set, cx, cz) else {
                    continue;
                };
                if !OverworldGenerator::is_village_short(
                    &gen.structures.structures[start.structure].short,
                ) {
                    continue;
                }
                let info = gen
                    .village_starts_for_chunk(cx, cz)
                    .into_iter()
                    .find(|v| v.start_chunk == (cx, cz))
                    .expect("le start de village est visible depuis son propre chunk");
                return (start, info);
            }
        }
        panic!("aucun village pour la graine {seed}");
    }

    /// Le manager expose un start de village avec un centre, des pièces et un
    /// nombre de villageois ≥ 1 — et la vue est déterministe.
    #[test]
    fn village_start_expose_centre_et_villageois() {
        let (start, info) = village_start(42);
        assert!(info.structure.starts_with("village_"));
        assert_eq!(info.start_chunk, start.chunk);
        assert_eq!(info.pieces, start.pieces.len());
        assert!(info.villagers >= 1 && info.villagers <= 4);
        assert_eq!(info.piece_positions.len(), start.pieces.len());
        assert!(info.center.1 > 0, "centre au-dessus du fond du monde");
        assert!(
            info.center.0 >= info.bounds.min_x && info.center.0 <= info.bounds.max_x,
            "centre x dans la boîte"
        );
        assert!(
            info.center.2 >= info.bounds.min_z && info.center.2 <= info.bounds.max_z,
            "centre z dans la boîte"
        );
        assert!(info.biome.is_some(), "biome renseigné");

        // Relecture : même résultat (déterminisme).
        let gen = OverworldGenerator::load(42).expect("données worldgen");
        let again = gen
            .village_starts_for_chunk(info.start_chunk.0, info.start_chunk.1)
            .into_iter()
            .find(|v| v.start_chunk == info.start_chunk)
            .expect("vue relue");
        assert_eq!(again, info);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 recherches dans le
    /// cache de hauteurs des structures (`(HeightmapKind, x, z)`), SipHash
    /// contre `ChunkHasher`.
    #[test]
    #[ignore]
    fn bench_structure_height_cache_hachage() {
        use std::hash::BuildHasherDefault;
        use std::time::Instant;
        use crate::world::world::ChunkHasher;
        type Key = (HeightmapKind, i32, i32);
        let keys: Vec<Key> = (0..64)
            .map(|i| {
                (
                    HeightmapKind::MotionBlocking,
                    (i % 8) * 11 - 40,
                    (i / 8) * 13 - 50,
                )
            })
            .collect();
        let old: HashMap<Key, i32> = keys.iter().enumerate().map(|(i, &k)| (k, i as i32)).collect();
        let new: HashMap<Key, i32, BuildHasherDefault<ChunkHasher>> =
            keys.iter().enumerate().map(|(i, &k)| (k, i as i32)).collect();
        const N: usize = 200_000;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                let v = old.get(&keys[i & 63]).copied();
                std::hint::black_box(v);
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            for i in 0..N {
                let v = new.get(&keys[i & 63]).copied();
                std::hint::black_box(v);
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench structure height cache] {N} recherches : SipHash {best_old:.3} ms → ChunkHasher {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}
