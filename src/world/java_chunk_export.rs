//! Export d'un chunk moteur vers le NBT Anvil `Chunk` 1.20.1 (`DataVersion`
//! 3465).
//!
//! Ce module construit un arbre NBT **pur** (aucune I/O) à partir d'un
//! [`Chunk`] du moteur, utilisé par la sauvegarde des chunks générés en format
//! Java (`app::java_import` → `mc_anvil::world::NewChunk`).
//!
//! # Format produit
//!
//! Compound racine (`Root` de nom vide) d'un chunk **plein** :
//!
//! ```text
//! DataVersion, xPos, zPos, yPos, Status, LastUpdate, InhabitedTime,
//! sections[], block_entities[], block_ticks[], fluid_ticks[],
//! PostProcessing[], Heightmaps, isLightOn, structures
//! ```
//!
//! Sources Vanilla 1.20.1 :
//! - `net/minecraft/world/level/chunk/storage/ChunkSerializer.java`
//!   (`write` : `DataVersion`, `xPos`/`zPos`/`yPos`, `Status`,
//!   `LastUpdate`, `InhabitedTime`, `sections`, `block_entities`,
//!   `block_ticks`, `fluid_ticks`, `PostProcessing`, `Heightmaps`,
//!   `isLightOn`, `structures`) ;
//! - `net/minecraft/world/level/chunk/LevelChunkSection.java` +
//!   `PalettedContainer.java` (`block_states`/`biomes`, palette + `data`) ;
//! - `net/minecraft/world/level/levelgen/Heightmap.java` ;
//! - Minecraft Wiki, « Chunk format » (1.18+) pour l'empaquetage.
//!
//! # Empaquetage des palettes
//!
//! Les valeurs sont empaquetées **sans chevauchement** (« non-spanning ») :
//! `per_long = 64 / bits` valeurs par `Long`, bits de poids faible d'abord, le
//! reste du `Long` à zéro. C'est le format 1.16+ (et non l'ancien format qui
//! faisait chevaucher les valeurs sur deux longs).
//!
//! Largeurs (1.20.1) :
//!
//! - **blocs** : `PalettedContainer.Strategy.SECTION_STATES` impose
//!   `minBitsPerEntry = 4` ; `calculateBits` renvoie `0` pour une palette de
//!   taille 1 (aucun `data`) puis `max(4, ceil_log2(n))`. On n'utilise donc
//!   **pas** `max(1, …)` : une section à 2..16 états utilise 4 bits, comme
//!   Vanilla et comme le décodeur `mc_anvil` (`bits_for`).
//! - **biomes** : `SECTION_BIOMES` impose `minBitsPerEntry = 1` ;
//!   `max(1, ceil_log2(n))`, et aucun `data` si la palette est de taille 1.
//! - **heightmaps** : 9 bits, 7 valeurs par long, 37 longs, sans chevauchement.
//!
//! Ordre des index :
//!
//! - blocs : `(y * 16 + z) * 16 + x` **dans la section** ;
//! - biomes : `(qy * 4 + qz) * 4 + qx` (4×4×4 = 64 cellules quart) ;
//! - heightmaps : `x + z * 16` (256 colonnes).
//!
//! # Hauteurs de section
//!
//! | Dimension | `min_y` | sections | `yPos` |
//! |-----------|---------|----------|--------|
//! | Overworld | -64     | -4..19 (24) | -4 |
//! | Nether    | 0       | 0..15 (16)  | 0  |
//! | End       | 0       | 0..15 (16)  | 0  |
//!
//! Le Nether et l'End utilisent la hauteur du `DimensionType` (256 blocs,
//! `dimension_type/the_nether.json` / `the_end.json`), même si le
//! `noise_settings` du Nether n'en remplit que 128. C'est aussi la convention
//! de [`crate::world::java_biomes`]. Le stockage moteur reste 384 blocs : seuls
//! les `y` locaux couverts par la dimension sont exportés.
//!
//! # Limites assumées
//!
//! - `block_entities` sont fournis par l'appelant via [`ChunkExportExtras`]
//!   (registre moteur) ; `block_ticks` / `fluid_ticks` sont sérialisés depuis
//!   la file unifiée du monde ([`World::ticks`], `pending_ticks`) au format
//!   `SavedTick` 1.20.1 : `i` (`minecraft:...`), `x`/`y`/`z` (Y **monde** =
//!   Y moteur − 64), `t` (délai restant `due_tick − now`, comme
//!   `ChunkSerializer.saveTicks` qui passe le `gameTime` et
//!   `SavedTick.saveTick` qui soustrait `triggerTick − gameTime`), `p`
//!   (priorité Vanilla : `HIGH` = -1, `NORMAL` = 0) ; cf.
//!   [`ticks_by_chunk`] / [`scheduled_tick_to_java`] ;
//! - `PostProcessing` reste une liste vide par section : le worldgen moteur
//!   n'émet pas de `markForPostProcessing` (lacunes/`LakeFeature` ne
//!   s'appuient pas sur cette passe après génération) ; un chunk importé
//!   conserve son `PostProcessing` brut dans son fichier région (il n'est pas
//!   ré-exporté) ;
//! - `SkyLight`/`BlockLight` sont exportés quand la lumière moteur a été
//!   calculée (nibbles 2048 octets par section) et `isLightOn` vaut alors 1,
//!   comme Vanilla. Sans lumière calculée, `isLightOn` vaut 0 et Java relighte
//!   le chunk ;
//! - pas de carvers ni de blending ; `structures.starts` est écrit au format
//!   1.20.1 (`id`/`ChunkX`/`ChunkZ`/`references`/`Children`) pour les chunks
//!   générés qui sont un chunk de départ, avec `structures.References`
//!   (positions `ChunkPos.asLong`). Les `Children` sérialisent les pièces au
//!   format Java (`StructurePiece.createTag` + champs par type, cf.
//!   [`super::gen::structure::structures::Piece::java_nbt`]) ; un chunk importé
//!   conserve son compound `structures` brut ;
//! - les chunks importés réutilisent leurs palettes de biomes brutes
//!   ([`crate::world::java_biomes::parse_biomes`]) ; les chunks natifs sont
//!   échantillonnés avec le générateur de la dimension et retombent sur
//!   `minecraft:plains` si les données worldgen sont absentes.

use std::collections::HashMap;

use mc_anvil::nbt::Tag;

use crate::world::block::is_air_state;
use crate::world::chunk::{
    block_name, Chunk, BLOCK_AIR, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::fluid::FluidKind;
use crate::world::gen::dimension::Dimension;
use crate::world::java_biomes::{self, JavaBiomeSection, BIOME_SECTION_VALUES};
use crate::world::tick::{ScheduledTick, TickKind};
use crate::world::world::ChunkKey;

/// `DataVersion` de Minecraft Java 1.20.1 (le dernier 1.20.x).
pub const DATA_VERSION_1_20_1: i32 = 3465;

/// Nombre de sections d'une dimension (`DimensionType.height / 16`).
pub const OVERWORLD_SECTIONS: i32 = 24;
/// Nether et End : 16 sections (hauteur 256 du `DimensionType`).
pub const OTHER_DIMENSION_SECTIONS: i32 = 16;

/// Nombre de valeurs d'une section de blocs (16³).
const SECTION_BLOCK_VALUES: usize = 16 * 16 * 16;
/// Nombre de colonnes d'un heightmap (16²).
const HEIGHTMAP_COLUMNS: usize = 16 * 16;
/// Largeur d'une valeur de heightmap (bits).
const HEIGHTMAP_BITS: u32 = 9;
/// Nombre de valeurs par `Long` d'un heightmap (`64 / 9`).
const HEIGHTMAP_PER_LONG: usize = 7;

/// Biome de repli quand le générateur n'est pas disponible.
pub const FALLBACK_BIOME: &str = "minecraft:plains";

/// Résultat d'un export : compound racine du chunk (`Tag::Compound`).
///
/// L'API demandée expose le `Tag` brut ; cette enveloppe la rend explicite et
/// permet d'ajouter plus tard des métadonnées sans casser l'appelant.
#[derive(Clone, Debug, PartialEq)]
pub struct AnvilChunkExport {
    /// Compound racine du chunk Anvil (nom NBT vide).
    pub root: Tag,
}

impl AnvilChunkExport {
    pub fn new(chunk: &Chunk, dimension: Dimension, seed: i64) -> Self {
        Self {
            root: export_chunk_nbt(chunk, dimension, seed),
        }
    }

    pub fn into_root(self) -> Tag {
        self.root
    }

    pub fn root(&self) -> &Tag {
        &self.root
    }
}

/// Données additionnelles à inclure dans le NBT d'un chunk généré : block
/// entities et ticks planifiés. Les listes doivent contenir des compounds
/// Anvil complets (`id`/`x`/`y`/`z` inclus pour les block entities).
#[derive(Clone, Copy, Debug, Default)]
pub struct ChunkExportExtras<'a> {
    pub block_entities: &'a [Tag],
    pub block_ticks: &'a [Tag],
    pub fluid_ticks: &'a [Tag],
}

/// Construit le NBT `Chunk` (1.20.1) d'un chunk moteur.
///
/// Fonction **pure et déterministe** : aucune I/O, aucun accès disque direct
/// (le générateur de biomes peut lire les JSON worldgen via son cache
/// `thread_local`, comme le reste du worldgen).
///
/// `seed` ne sert qu'à échantillonner les biomes des chunks **natifs** ; un
/// chunk importé réutilise ses palettes brutes.
pub fn export_chunk_nbt(chunk: &Chunk, dimension: Dimension, seed: i64) -> Tag {
    export_chunk_nbt_with(chunk, dimension, seed, ChunkExportExtras::default())
}

/// Comme [`export_chunk_nbt`], avec block entities et ticks planifiés.
pub fn export_chunk_nbt_with(
    chunk: &Chunk,
    dimension: Dimension,
    seed: i64,
    extras: ChunkExportExtras<'_>,
) -> Tag {
    build_chunk_nbt(chunk, dimension, seed, extras)
}

/// `ceil(log2(n))` avec `ceil(log2(1)) = 0`.
pub fn ceil_log2(n: usize) -> u32 {
    if n <= 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as u32
    }
}

/// Largeur d'un index de palette de blocs, ou `0` si la palette est uniforme
/// (Vanilla omet alors `data`).
///
/// `PalettedContainer.Strategy.SECTION_STATES` : `max(4, ceil_log2(n))`.
pub fn block_state_bits(palette_len: usize) -> u32 {
    if palette_len <= 1 {
        0
    } else {
        ceil_log2(palette_len).max(4)
    }
}

/// Largeur d'un index de palette de biomes, ou `0` si uniforme.
///
/// `PalettedContainer.Strategy.SECTION_BIOMES` : `max(1, ceil_log2(n))`.
pub fn biome_bits(palette_len: usize) -> u32 {
    if palette_len <= 1 {
        0
    } else {
        ceil_log2(palette_len).max(1)
    }
}

/// Empaquette des index de palette en `Long`s **sans chevauchement**.
///
/// `bits` doit être dans `1..=32` ; `per_long = 64 / bits`, bits de poids
/// faible d'abord, bits inutilisés à zéro. Les valeurs sont tronquées au masque
/// de `bits` bits (les appelants garantissent déjà `value < 2^bits`).
pub fn pack_indices(indices: &[u16], bits: u32) -> Vec<i64> {
    assert!((1..=32).contains(&bits), "bits hors plage : {bits}");
    let bits = bits as usize;
    let per_long = 64 / bits;
    assert!(per_long > 0);
    let mask = (1u64 << bits) - 1;
    let mut words = vec![0u64; (indices.len() + per_long - 1) / per_long];
    for (i, &value) in indices.iter().enumerate() {
        words[i / per_long] |= ((value as u64) & mask) << ((i % per_long) * bits);
    }
    words.into_iter().map(|word| word as i64).collect()
}

/// Range vertical des sections d'une dimension : `(première, dernière)`
/// incluses.
pub fn section_range(dimension: Dimension) -> (i32, i32) {
    match dimension {
        Dimension::Overworld => (-4, -4 + OVERWORLD_SECTIONS - 1),
        Dimension::Nether | Dimension::End => (0, OTHER_DIMENSION_SECTIONS - 1),
    }
}

/// `yPos` du chunk (`min_y / 16`).
pub fn y_pos(dimension: Dimension) -> i32 {
    dimension.min_y() / 16
}

/// Index moteur (`0..383`) du premier bloc d'une section Java `Y`.
///
/// Chaque dimension a son propre `min_y` (`Dimension::min_y` : Overworld -64,
/// Nether/End 0) et le stockage d'un chunk va de `0` à `height − 1` :
/// `y_local = y_vanilla − min_y` (`Dimension::to_local_y`). La section Java
/// `Y=0` correspond donc au y moteur 64 en Overworld, mais à 0 dans le
/// Nether et l'End — comme la génération (`chunk_gen`) et la physique.
pub fn engine_local_y_start(dimension: Dimension, section_y: i32) -> i32 {
    dimension.to_local_y(section_y * 16)
}

// ─────────────────────────────────────────────────────────────────────────────
// Ticks planifiés (`block_ticks` / `fluid_ticks`)
// ─────────────────────────────────────────────────────────────────────────────

/// Construit un compound `SavedTick` 1.20.1 :
/// `{ i: "minecraft:…", x, y, z, t: délai, p: priorité }`
/// (`SavedTick.saveTick`). `y` est l'Y **monde** Java.
pub fn java_tick_tag(id: &str, x: i32, y: i32, z: i32, delay: i32, priority: i32) -> Tag {
    Tag::Compound(vec![
        ("i".to_string(), Tag::String(id.to_string())),
        ("x".to_string(), Tag::Int(x)),
        ("y".to_string(), Tag::Int(y)),
        ("z".to_string(), Tag::Int(z)),
        ("t".to_string(), Tag::Int(delay)),
        ("p".to_string(), Tag::Int(priority)),
    ])
}

/// Convertit un tick de la file unifiée en compound Anvil.
///
/// Retourne `(est_fluide, tag)`. `now` est l'horloge du planificateur
/// (`World::ticks.now()`, équivalent du `gameTime` Vanilla) : le champ `t`
/// vaut `due_tick − now` borné à `0..=i32::MAX` comme
/// `SavedTick.saveTick(type, pos, (int)(triggerTick − gameTime), priority)`.
/// `y` est ramené en coordonnées monde Java (`dimension.to_vanilla_y`).
pub fn scheduled_tick_to_java(
    tick: &ScheduledTick,
    now: u64,
    dimension: Dimension,
) -> (bool, Tag) {
    let delay = tick.due_tick.saturating_sub(now).min(i32::MAX as u64) as i32;
    let (is_fluid, id) = match tick.kind {
        TickKind::Block(block) => (
            false,
            format!("minecraft:{}", block_name(block)),
        ),
        TickKind::Fluid(FluidKind::Water) => (true, "minecraft:water".to_string()),
        TickKind::Fluid(FluidKind::Lava) => (true, "minecraft:lava".to_string()),
    };
    let tag = java_tick_tag(
        &id,
        tick.pos.0,
        dimension.to_vanilla_y(tick.pos.1),
        tick.pos.2,
        delay,
        tick.priority.java_value(),
    );
    (is_fluid, tag)
}

/// Répartit les ticks en attente par chunk (`(cx, cz)`), en séparant
/// `block_ticks` et `fluid_ticks`. L'ordre de la file (échéance, priorité,
/// ordre d'insertion) est conservé dans chaque liste (HashMap non ordonné
/// pour les clés, comme les chunks).
pub fn ticks_by_chunk(
    ticks: &[ScheduledTick],
    now: u64,
    dimension: Dimension,
) -> HashMap<ChunkKey, (Vec<Tag>, Vec<Tag>)> {
    let mut map: HashMap<ChunkKey, (Vec<Tag>, Vec<Tag>)> = HashMap::new();
    for tick in ticks {
        // Vanilla répartit chaque tick dans le chunk de sa position
        // (`ChunkPos(pos)`), y compris aux bordures négatives (`div_euclid`).
        let key = (
            tick.pos.0.div_euclid(CHUNK_SIZE_X as i32),
            tick.pos.2.div_euclid(CHUNK_SIZE_Z as i32),
        );
        let (is_fluid, tag) = scheduled_tick_to_java(tick, now, dimension);
        let entry = map.entry(key).or_default();
        if is_fluid {
            entry.1.push(tag);
        } else {
            entry.0.push(tag);
        }
    }
    map
}

/// Ticks en attente d'un chunk donné, sous la forme
/// `(block_ticks, fluid_ticks)` prêts pour [`ChunkExportExtras`].
pub fn ticks_for_chunk(
    ticks: &[ScheduledTick],
    now: u64,
    cx: i32,
    cz: i32,
    dimension: Dimension,
) -> (Vec<Tag>, Vec<Tag>) {
    let mut block = Vec::new();
    let mut fluid = Vec::new();
    for tick in ticks {
        if tick.pos.0.div_euclid(CHUNK_SIZE_X as i32) != cx
            || tick.pos.2.div_euclid(CHUNK_SIZE_Z as i32) != cz
        {
            continue;
        }
        let (is_fluid, tag) = scheduled_tick_to_java(tick, now, dimension);
        if is_fluid {
            fluid.push(tag);
        } else {
            block.push(tag);
        }
    }
    (block, fluid)
}

// ─────────────────────────────────────────────────────────────────────────────
// Construction du compound racine
// ─────────────────────────────────────────────────────────────────────────────

fn build_chunk_nbt(
    chunk: &Chunk,
    dimension: Dimension,
    seed: i64,
    extras: ChunkExportExtras<'_>,
) -> Tag {
    let (first_section, last_section) = section_range(dimension);
    let imported_biomes = imported_biome_sections(chunk);
    // Vanilla n'écrit `isLightOn=true` que si la lumière est correcte, et
    // accompagne alors chaque section de ses nibbles `SkyLight`/`BlockLight`.
    // Sans lumière calculée, on laisse Java relighte (pas de tableaux).
    let has_light = chunk.light_init() && !chunk.light_stale();

    let mut sections = Vec::with_capacity((last_section - first_section + 1) as usize);
    let mut post_processing = Vec::with_capacity(sections.capacity());
    for section_y in first_section..=last_section {
        let block_states = build_block_states(chunk, dimension, section_y);
        let biomes = build_biomes(chunk, dimension, seed, section_y, imported_biomes.as_ref());
        let mut entries = vec![
            ("Y".to_string(), Tag::Int(section_y)),
            ("block_states".to_string(), block_states),
            ("biomes".to_string(), biomes),
        ];
        if has_light {
            if let Some((sky, block)) = export_light_layers(chunk, dimension, section_y) {
                entries.push(("SkyLight".to_string(), sky));
                entries.push(("BlockLight".to_string(), block));
            }
        }
        sections.push(Tag::Compound(entries));
        // Une liste vide par section (offsets de PostProcessing Vanilla).
        post_processing.push(Tag::List {
            elem_type: 2, // Short
            items: Vec::new(),
        });
    }

    let heightmaps = build_heightmaps(chunk, dimension);
    let structures = build_structures(chunk, dimension, seed);

    Tag::Compound(vec![
        ("DataVersion".to_string(), Tag::Int(DATA_VERSION_1_20_1)),
        ("xPos".to_string(), Tag::Int(chunk.chunk_x)),
        ("zPos".to_string(), Tag::Int(chunk.chunk_z)),
        ("yPos".to_string(), Tag::Int(y_pos(dimension))),
        (
            "Status".to_string(),
            Tag::String("minecraft:full".to_string()),
        ),
        ("LastUpdate".to_string(), Tag::Long(0)),
        ("InhabitedTime".to_string(), Tag::Long(chunk.inhabited_time())),
        (
            "sections".to_string(),
            Tag::List {
                elem_type: 10, // Compound
                items: sections,
            },
        ),
        (
            "block_entities".to_string(),
            Tag::List {
                elem_type: 10,
                items: extras.block_entities.to_vec(),
            },
        ),
        (
            "block_ticks".to_string(),
            Tag::List {
                elem_type: 10,
                items: extras.block_ticks.to_vec(),
            },
        ),
        (
            "fluid_ticks".to_string(),
            Tag::List {
                elem_type: 10,
                items: extras.fluid_ticks.to_vec(),
            },
        ),
        (
            "PostProcessing".to_string(),
            Tag::List {
                elem_type: 9, // List<Short>
                items: post_processing,
            },
        ),
        ("Heightmaps".to_string(), heightmaps),
        (
            "isLightOn".to_string(),
            // `ChunkSerializer.write` n'écrit le booléen que si la lumière est
            // correcte. Sans tableaux exportés, Java doit relighte : `false`
            // évite de lui faire croire que des nibbles absents sont valides.
            Tag::Byte(has_light as i8),
        ),
        (
            "structures".to_string(),
            // `structures` = `{ starts: { <structure id>: StructureStart },
            //                   References: { <structure id>: LongArray } }`
            // (1.20.1, `ChunkSerializer.packStructureData`). Les chunks
            // importés conservent leur NBT brut (`JavaChunkData.structures`).
            structures,
        ),
    ])
}

/// `ChunkPos.asLong` : `x & 0xFFFFFFFF | (z & 0xFFFFFFFF) << 32`.
pub fn pack_chunk_pos(cx: i32, cz: i32) -> i64 {
    (cx as i64 & 0xFFFF_FFFF) | ((cz as i64 & 0xFFFF_FFFF) << 32)
}

/// `structures` compound d'un chunk 1.20.1.
///
/// Format Vanilla (`ChunkSerializer.packStructureData`) :
///
/// ```text
/// structures: {
///   starts: {
///     "minecraft:desert_pyramid": {
///       id: "minecraft:desert_pyramid",
///       ChunkX: int, ChunkZ: int,
///       references: int,
///       Children: [ { id: "minecraft:shcc", BB: [I;…], O: int, GD: int,
///                     EntryDoor: "OPENING", Chest: byte }, … ]
///     }
///   },
///   References: { "minecraft:village_plains": [LongArray de ChunkPos] }
/// }
/// ```
///
/// **Clé** : 1.20.1 indexe `starts` par **identifiant de structure**
/// (`minecraft:monument`), pas par `"chunkX,chunkZ"` (cette forme n'existe pas
/// dans le format Vanilla). Un chunk n'y figure que s'il est le chunk de
/// départ (`start.chunk == (xPos, zPos)`), comme `LevelChunk.getOrCreateStart`.
///
/// **`Children`** : chaque pièce est sérialisée au format
/// `StructurePiece.createTag` 1.20.1 : `id` (registre
/// `BuiltInRegistries.STRUCTURE_PIECE`, en minuscules), `BB` (`IntArray` de 6),
/// `O` (orientation 2D), `GD` (profondeur), puis les champs
/// `addAdditionalSaveData` du type. Les types portés couvrent stronghold,
/// forteresse du Nether, villages et autres structures jigsaw, mineshaft,
/// pyramide du désert, igloo, épave, ruine océanique, portail en ruine,
/// trésor enterré, fossile du Nether, monument océanique, manoir et cité de
/// l'End. Les trois constructeurs autonomes (monument/manoir/cité) sont
/// exportés comme pièces Java valides ; le manoir et la cité utilisent un
/// template réel, donc Java recalcule leur boîte au chargement (les blocs
/// déjà générés restent dans les sections).
///
/// `References` liste, pour chaque start **référencé** par ce chunk, la
/// position de son chunk de départ (les coordonnées de référence Vanilla).
/// Un chunk importé (`java_data.structures`) conserve son compound brut.
fn build_structures(chunk: &Chunk, dimension: Dimension, seed: i64) -> Tag {
    if let Some(raw) = chunk.java_data().and_then(|data| data.structures.clone()) {
        return raw;
    }

    let Some(gen) = crate::world::gen::world_gen_rc_dim(seed, dimension) else {
        return Tag::Compound(vec![
            ("starts".to_string(), Tag::Compound(Vec::new())),
            ("References".to_string(), Tag::Compound(Vec::new())),
        ]);
    };
    let (cx, cz) = (chunk.chunk_x, chunk.chunk_z);
    let mut starts: Vec<(String, Tag)> = Vec::new();
    let mut references: HashMap<String, Vec<i64>> = HashMap::new();

    for start in gen.structure_starts_for_chunk(cx, cz) {
        let def = &gen.structures.structures[start.structure];
        let id = format!("minecraft:{}", def.short);
        references
            .entry(id.clone())
            .or_default()
            .push(pack_chunk_pos(start.chunk.0, start.chunk.1));
        if start.chunk != (cx, cz) {
            continue;
        }
        let references = start_reference_count(&start, def.terrain_adaptation);
        let children: Vec<Tag> = start.pieces.iter().map(|piece| piece.java_nbt()).collect();
        starts.push((
            id.clone(),
            Tag::Compound(vec![
                ("id".to_string(), Tag::String(id)),
                ("ChunkX".to_string(), Tag::Int(start.chunk.0)),
                ("ChunkZ".to_string(), Tag::Int(start.chunk.1)),
                ("references".to_string(), Tag::Int(references)),
                (
                    "Children".to_string(),
                    Tag::List {
                        elem_type: 10, // Compound
                        items: children,
                    },
                ),
            ]),
        ));
    }
    starts.sort_by(|a, b| a.0.cmp(&b.0));
    let mut reference_entries: Vec<(String, Tag)> = references
        .into_iter()
        .map(|(id, mut positions)| {
            positions.sort_unstable();
            positions.dedup();
            (id, Tag::LongArray(positions))
        })
        .collect();
    reference_entries.sort_by(|a, b| a.0.cmp(&b.0));

    Tag::Compound(vec![
        ("starts".to_string(), Tag::Compound(starts)),
        ("References".to_string(), Tag::Compound(reference_entries)),
    ])
}

/// Nombre de chunks qui référencent un start (rayon 8, intersection de la
/// boîte ajustée), c'est-à-dire `StructureStart.references` après génération.
fn start_reference_count(
    start: &super::gen::structure::StructureStart,
    adaptation: super::gen::structure::TerrainAdjustment,
) -> i32 {
    let bbox = start.adjusted_bounding_box(adaptation);
    let mut count = 0;
    for dx in -super::gen::structure::MAX_STRUCTURE_DISTANCE
        ..=super::gen::structure::MAX_STRUCTURE_DISTANCE
    {
        for dz in -super::gen::structure::MAX_STRUCTURE_DISTANCE
            ..=super::gen::structure::MAX_STRUCTURE_DISTANCE
        {
            let x = start.chunk.0 + dx;
            let z = start.chunk.1 + dz;
            if bbox.intersects_xz(x * 16, z * 16, x * 16 + 15, z * 16 + 15) {
                count += 1;
            }
        }
    }
    count
}

// ─────────────────────────────────────────────────────────────────────────────
// Sections de blocs
// ─────────────────────────────────────────────────────────────────────────────

/// Tableaux `SkyLight`/`BlockLight` (2048 octets, deux nibbles par octet,
/// index `(y*16+z)*16+x` dans la section) d'un chunk dont la lumière est
/// calculée. `None` si la section sort du stockage moteur.
fn export_light_layers(
    chunk: &Chunk,
    dimension: Dimension,
    section_y: i32,
) -> Option<(Tag, Tag)> {
    let local_y_start = engine_local_y_start(dimension, section_y);
    if !(0..CHUNK_SIZE_Y as i32).contains(&local_y_start) {
        return None;
    }
    let base = local_y_start as usize;
    let mut sky = vec![0u8; SECTION_BLOCK_VALUES / 2];
    let mut block = vec![0u8; SECTION_BLOCK_VALUES / 2];
    for i in 0..SECTION_BLOCK_VALUES {
        let ly = i >> 8;
        let z = (i >> 4) & 15;
        let x = i & 15;
        let light = chunk.get_light(x, base + ly, z);
        let (sky_nibble, block_nibble) = (light >> 4, light & 0x0F);
        let byte = i / 2;
        if i & 1 == 0 {
            sky[byte] |= sky_nibble;
            block[byte] |= block_nibble;
        } else {
            sky[byte] |= sky_nibble << 4;
            block[byte] |= block_nibble << 4;
        }
    }
    Some((Tag::ByteArray(sky), Tag::ByteArray(block)))
}

fn build_block_states(chunk: &Chunk, dimension: Dimension, section_y: i32) -> Tag {
    // Coordonnée moteur : `y_local = y_vanilla − min_y` (`Dimension` :
    // Overworld `y + 64`, Nether/End `y`). Une section Java `Y` commence à
    // `section_y * 16` en Y Vanilla.
    let local_y_start = engine_local_y_start(dimension, section_y);
    debug_assert!(
        (0..CHUNK_SIZE_Y as i32).contains(&local_y_start),
        "section {section_y} hors du stockage moteur"
    );
    let local_y_start = local_y_start.clamp(0, CHUNK_SIZE_Y as i32) as usize;

    // Palette : l'air (état 0) d'abord s'il est présent, puis les états dans
    // l'ordre de première apparition (balayage y, z, x). Une section uniforme
    // garde donc une palette de taille 1, même sans air.
    let mut states = Vec::with_capacity(SECTION_BLOCK_VALUES);
    let mut has_air = false;
    for ly in 0..16usize {
        for z in 0..CHUNK_SIZE_Z {
            for x in 0..CHUNK_SIZE_X {
                let y = local_y_start + ly;
                let state = if y < CHUNK_SIZE_Y {
                    chunk.get_state(x, y, z)
                } else {
                    BLOCK_AIR
                };
                if state == BLOCK_AIR {
                    has_air = true;
                } else {
                    states.push(state);
                }
            }
        }
    }

    let mut palette_states: Vec<u16> = Vec::new();
    let mut palette_index: HashMap<u16, u16> = HashMap::new();
    if has_air {
        palette_index.insert(BLOCK_AIR, 0);
        palette_states.push(BLOCK_AIR);
    }
    for state in states {
        if !palette_index.contains_key(&state) {
            let index = palette_states.len() as u16;
            palette_index.insert(state, index);
            palette_states.push(state);
        }
    }
    // Sections entièrement vides (y hors dimension) : palette `[air]`.
    if palette_states.is_empty() {
        palette_states.push(BLOCK_AIR);
        palette_index.insert(BLOCK_AIR, 0);
    }

    let palette: Vec<Tag> = palette_states
        .iter()
        .map(|&state| block_palette_entry(state))
        .collect();

    let mut entries = vec![(
        "palette".to_string(),
        Tag::List {
            elem_type: 10,
            items: palette,
        },
    )];

    if palette_states.len() > 1 {
        let bits = block_state_bits(palette_states.len());
        let mut indices = Vec::with_capacity(SECTION_BLOCK_VALUES);
        for ly in 0..16usize {
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    let y = local_y_start + ly;
                    let state = if y < CHUNK_SIZE_Y {
                        chunk.get_state(x, y, z)
                    } else {
                        BLOCK_AIR
                    };
                    indices.push(palette_index[&state]);
                }
            }
        }
        debug_assert_eq!(indices.len(), SECTION_BLOCK_VALUES);
        entries.push((
            "data".to_string(),
            Tag::LongArray(pack_indices(&indices, bits)),
        ));
    }

    Tag::Compound(entries)
}

/// Entrée de palette Anvil d'un état interne : `{Name, Properties?}`.
fn block_palette_entry(state: u16) -> Tag {
    let (name, properties) = state_to_anvil_or_fallback(state);
    let mut entry = vec![("Name".to_string(), Tag::String(name))];
    if !properties.is_empty() {
        entry.push((
            "Properties".to_string(),
            Tag::Compound(
                properties
                    .into_iter()
                    .map(|(key, value)| (key, Tag::String(value)))
                    .collect(),
            ),
        ));
    }
    Tag::Compound(entry)
}

/// `world::java_state::state_to_anvil`, avec repli si le registre n'est pas
/// installé (nom seul, air si le nom est inconnu).
fn state_to_anvil_or_fallback(state: u16) -> (String, Vec<(String, String)>) {
    if let Some((name, properties)) = crate::world::java_state::state_to_anvil(state) {
        return (name, properties);
    }
    let block = crate::world::block::block_of_state(state);
    let name = block_name(block);
    if name.is_empty() || name == "?" {
        ("minecraft:air".to_string(), Vec::new())
    } else {
        (format!("minecraft:{name}"), Vec::new())
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Biomes
// ─────────────────────────────────────────────────────────────────────────────

/// Palettes de biomes d'un chunk importé, indexées par `Y` de section.
fn imported_biome_sections(chunk: &Chunk) -> Option<HashMap<i32, JavaBiomeSection>> {
    let data = chunk.java_data()?;
    if data.biomes_raw.is_empty() {
        return None;
    }
    let sections = java_biomes::parse_biomes(data);
    if sections.is_empty() {
        return None;
    }
    Some(
        sections
            .into_iter()
            .map(|section| (section.section_y, section))
            .collect(),
    )
}

fn build_biomes(
    chunk: &Chunk,
    dimension: Dimension,
    seed: i64,
    section_y: i32,
    imported: Option<&HashMap<i32, JavaBiomeSection>>,
) -> Tag {
    if let Some(section) = imported.and_then(|map| map.get(&section_y)) {
        if !section.palette.is_empty() {
            return biomes_from_section(
                section
                    .palette
                    .iter()
                    .map(|name| normalize_biome_name(name)),
                section.values.iter().copied(),
            );
        }
    }

    let keys = generate_biome_keys(chunk, dimension, seed, section_y);
    biomes_from_section(keys.into_iter(), std::iter::empty())
}

/// Échantillonne les 64 cellules quart d'une section avec le générateur de la
/// dimension. Repli `minecraft:plains` si les données worldgen sont absentes.
fn generate_biome_keys(
    chunk: &Chunk,
    dimension: Dimension,
    seed: i64,
    section_y: i32,
) -> Vec<String> {
    let generator = crate::world::gen::world_gen_rc_dim(seed, dimension);
    let mut keys = Vec::with_capacity(BIOME_SECTION_VALUES);
    for qy in 0..4 {
        for qz in 0..4 {
            for qx in 0..4 {
                // Centre de la cellule quart en coordonnées monde, comme
                // `NoiseBasedChunkGenerator` / `fillBiomesFromNoise` (le biome
                // est échantillonné sur la grille quart). Une surcharge
                // `/fillbiome` du chunk est prioritaire.
                let x = chunk.chunk_x * 16 + qx * 4 + 2;
                let y = section_y * 16 + qy * 4 + 2;
                let z = chunk.chunk_z * 16 + qz * 4 + 2;
                let overridden = chunk.biome_override_world(x, y, z);
                let key = if let Some(id) = overridden {
                    crate::world::gen::biome_key(id)
                } else {
                    generator
                        .as_ref()
                        .map(|generator| crate::world::gen::biome_key(generator.biome_at(x, y, z)))
                        .unwrap_or(FALLBACK_BIOME)
                };
                keys.push(if key == "minecraft:unknown" || key.is_empty() {
                    FALLBACK_BIOME.to_string()
                } else {
                    key.to_string()
                });
            }
        }
    }
    keys
}

/// Construit `{palette, data?}` à partir d'une suite de noms de biomes (dans
/// l'ordre des 64 cellules) et, éventuellement, d'index déjà connus (import).
fn biomes_from_section<I, J>(names: I, imported_values: J) -> Tag
where
    I: IntoIterator<Item = String>,
    J: IntoIterator<Item = u16>,
{
    let names: Vec<String> = names.into_iter().collect();
    let mut palette: Vec<String> = Vec::new();
    let mut index_of: HashMap<String, u16> = HashMap::new();
    let mut values: Vec<u16> = Vec::with_capacity(BIOME_SECTION_VALUES);

    let imported_values: Vec<u16> = imported_values.into_iter().collect();
    if imported_values.len() >= BIOME_SECTION_VALUES {
        // Import : conserver **exactement** l'ordre de la palette d'origine et
        // les index existants. Dédupliquer les noms décalerait les index et
        // changerait les biomes du chunk.
        palette.extend(names);
        values.extend(imported_values.into_iter().take(BIOME_SECTION_VALUES));
    } else {
        for name in names {
            let index = *index_of.entry(name.clone()).or_insert_with(|| {
                let index = palette.len() as u16;
                palette.push(name);
                index
            });
            values.push(index);
        }
        values.resize(BIOME_SECTION_VALUES, 0);
    }

    if palette.is_empty() {
        palette.push(FALLBACK_BIOME.to_string());
    }
    // Index hors palette (NBT importé corrompu) → dernière entrée.
    let last = (palette.len() - 1) as u16;
    for value in &mut values {
        if usize::from(*value) >= palette.len() {
            *value = last;
        }
    }

    let mut entries = vec![(
        "palette".to_string(),
        Tag::List {
            elem_type: 8, // String
            items: palette
                .iter()
                .map(|name| Tag::String(name.clone()))
                .collect(),
        },
    )];

    if palette.len() > 1 {
        let bits = biome_bits(palette.len());
        entries.push((
            "data".to_string(),
            Tag::LongArray(pack_indices(&values, bits)),
        ));
    }
    Tag::Compound(entries)
}

/// Garantit le préfixe `minecraft:` d'un nom de biome importé.
fn normalize_biome_name(name: &str) -> String {
    if name.is_empty() {
        FALLBACK_BIOME.to_string()
    } else if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Heightmaps
// ─────────────────────────────────────────────────────────────────────────────

/// Hauteurs d'une colonne, en Y **monde** (`heightmap + 1`, comme Vanilla).
#[derive(Clone, Copy, Debug, Default)]
struct ColumnHeights {
    /// `Heightmap.Types.WORLD_SURFACE` : premier air au-dessus du dernier
    /// bloc non-air.
    world_surface: i32,
    /// `OCEAN_FLOOR` : premier air au-dessus du dernier bloc solide.
    ocean_floor: i32,
    /// `MOTION_BLOCKING` : bloc solide ou fluide.
    motion_blocking: i32,
    /// `MOTION_BLOCKING_NO_LEAVES` : idem sans les feuilles.
    motion_blocking_no_leaves: i32,
}

fn build_heightmaps(chunk: &Chunk, dimension: Dimension) -> Tag {
    let min_y = dimension.min_y();
    let (first_section, last_section) = section_range(dimension);
    let max_world_y = (last_section + 1) * 16; // fin exclusive (Y monde)
    // Stockage moteur `0..height` : borner la boucle à la portion réelle de la
    // dimension (`y_local = y_vanilla − min_y`), sinon le Nether/End liraient
    // les 64 blocs sous leur `min_y` et décaleraient tous les heightmaps.
    let local_start = dimension
        .to_local_y(first_section * 16)
        .clamp(0, CHUNK_SIZE_Y as i32) as usize;
    let local_end = dimension
        .to_local_y(max_world_y)
        .clamp(0, CHUNK_SIZE_Y as i32) as usize;

    let mut columns = vec![ColumnHeights::default(); HEIGHTMAP_COLUMNS];
    for column in &mut columns {
        *column = ColumnHeights {
            world_surface: min_y,
            ocean_floor: min_y,
            motion_blocking: min_y,
            motion_blocking_no_leaves: min_y,
        };
    }

    for z in 0..CHUNK_SIZE_Z {
        for x in 0..CHUNK_SIZE_X {
            let mut heights = ColumnHeights {
                world_surface: min_y,
                ocean_floor: min_y,
                motion_blocking: min_y,
                motion_blocking_no_leaves: min_y,
            };
            for ly in local_start..local_end {
                let state = chunk.get_state(x, ly, z);
                if is_air_state(state) {
                    continue;
                }
                let world_y = dimension.to_vanilla_y(ly as i32);
                let block = crate::world::block::block_of_state(state);
                let solid = crate::minecraft_data::collision_boxes(block)
                    .map(|boxes| !boxes.is_empty())
                    .unwrap_or(false);
                let fluid = crate::minecraft_data::is_fluid(block);
                let leaves = crate::minecraft_data::block_name(block).ends_with("leaves");

                // WORLD_SURFACE = premier air (donc hauteur du bloc + 1).
                heights.world_surface = world_y + 1;
                if solid {
                    heights.ocean_floor = world_y + 1;
                }
                if solid || fluid {
                    heights.motion_blocking = world_y + 1;
                    if !leaves {
                        heights.motion_blocking_no_leaves = world_y + 1;
                    }
                }
            }
            columns[z * CHUNK_SIZE_X + x] = heights;
        }
    }

    let mut packs = [0u16; HEIGHTMAP_COLUMNS];
    let mut heightmap = |name: &str, get: fn(&ColumnHeights) -> i32| -> (String, Tag) {
        for (slot, column) in packs.iter_mut().zip(&columns) {
            // Valeur brute relative au bas du monde (`min_build_height`).
            *slot = (get(column) - min_y).clamp(0, (1 << HEIGHTMAP_BITS) - 1) as u16;
        }
        let longs = pack_heightmap(&packs);
        (name.to_string(), Tag::LongArray(longs))
    };

    Tag::Compound(vec![
        heightmap("WORLD_SURFACE", |c| c.world_surface),
        heightmap("OCEAN_FLOOR", |c| c.ocean_floor),
        heightmap("MOTION_BLOCKING", |c| c.motion_blocking),
        heightmap("MOTION_BLOCKING_NO_LEAVES", |c| c.motion_blocking_no_leaves),
    ])
}

/// Empaquette 256 hauteurs (ordre `x + z*16`) en 37 `Long`, 9 bits sans
/// chevauchement (7 valeurs par long, 63 bits utilisés par long).
fn pack_heightmap(values: &[u16; HEIGHTMAP_COLUMNS]) -> Vec<i64> {
    debug_assert_eq!(64 / HEIGHTMAP_BITS as usize, HEIGHTMAP_PER_LONG);
    let mut words = vec![0u64; (HEIGHTMAP_COLUMNS + HEIGHTMAP_PER_LONG - 1) / HEIGHTMAP_PER_LONG];
    for (i, &value) in values.iter().enumerate() {
        words[i / HEIGHTMAP_PER_LONG] |= ((value as u64) & ((1 << HEIGHTMAP_BITS) - 1))
            << ((i % HEIGHTMAP_PER_LONG) * HEIGHTMAP_BITS as usize);
    }
    debug_assert_eq!(words.len(), 37);
    words.into_iter().map(|word| word as i64).collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use mc_anvil::nbt::{Root, Tag};

    use crate::world::block::default_state;
    use crate::world::chunk::{
        Chunk, BLOCK_GRASS_BLOCK, BLOCK_OAK_LEAVES, BLOCK_STONE, BLOCK_WATER,
    };

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    /// Décodeur **indépendant** des `block_states` d'une section (ne réutilise
    /// pas [`pack_indices`]) : palette → 4096 index, largeur Vanilla
    /// `max(4, ceil_log2(n))` ou palette uniforme.
    fn decode_block_states(block_states: &Tag) -> Vec<u16> {
        let palette = block_states
            .get("palette")
            .and_then(Tag::as_list)
            .expect("palette");
        let states: Vec<u16> = palette
            .iter()
            .map(|entry| {
                let name = entry
                    .get("Name")
                    .and_then(Tag::as_str)
                    .expect("Name de palette");
                let properties: Vec<(String, String)> = match entry.get("Properties") {
                    Some(Tag::Compound(entries)) => entries
                        .iter()
                        .filter_map(|(key, value)| {
                            value.as_str().map(|value| (key.clone(), value.to_string()))
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                crate::world::java_state::state_from_anvil(name, &properties)
            })
            .collect();

        if states.len() <= 1 {
            return vec![states.first().copied().unwrap_or(0); SECTION_BLOCK_VALUES];
        }

        // `ceil_log2(n)` puis minimum 4 (1.16+ / 1.20.1).
        let bits = (usize::BITS - (states.len() - 1).leading_zeros()) as usize;
        let bits = bits.max(4);
        let per_long = 64 / bits;
        let mask = (1u64 << bits) - 1;
        let data = match block_states.get("data") {
            Some(Tag::LongArray(longs)) => longs,
            other => panic!("data LongArray attendu, obtenu {other:?}"),
        };
        assert!(
            data.len() >= (SECTION_BLOCK_VALUES + per_long - 1) / per_long,
            "data trop court"
        );
        (0..SECTION_BLOCK_VALUES)
            .map(|i| {
                let word = data[i / per_long] as u64;
                let index = ((word >> ((i % per_long) * bits)) & mask) as usize;
                states.get(index).copied().expect("index de palette valide")
            })
            .collect()
    }

    /// Décodeur indépendant d'un heightmap 9 bits / 7 par long.
    fn decode_heightmap(tag: &Tag) -> [i32; HEIGHTMAP_COLUMNS] {
        let Tag::LongArray(longs) = tag else {
            panic!("LongArray attendu pour un heightmap");
        };
        assert_eq!(longs.len(), 37, "37 longs de 9 bits");
        let mut out = [0i32; HEIGHTMAP_COLUMNS];
        for (i, slot) in out.iter_mut().enumerate() {
            let word = longs[i / HEIGHTMAP_PER_LONG] as u64;
            *slot = ((word >> ((i % HEIGHTMAP_PER_LONG) * 9)) & 0x1FF) as i32;
        }
        out
    }

    fn roundtrip(root: &Tag) -> Tag {
        let gz = mc_anvil::nbt::write_gzip(&Root::new(root.clone())).expect("écriture gzip");
        mc_anvil::nbt::read_gzip(&gz).expect("relecture gzip").tag
    }

    /// Compare l'intégralité des états du chunk aux sections Anvil décodées.
    fn assert_chunk_roundtrip(chunk: &Chunk, root: &Tag, dimension: Dimension) {
        let sections = root
            .get("sections")
            .and_then(Tag::as_list)
            .expect("sections");
        let (first, last) = section_range(dimension);
        assert_eq!(sections.len() as i32, last - first + 1);

        for section in sections {
            let section_y = section.get("Y").and_then(Tag::as_i32).expect("Y");
            let local_y_start = engine_local_y_start(dimension, section_y);
            let states = decode_block_states(section.get("block_states").expect("block_states"));
            for i in 0..SECTION_BLOCK_VALUES {
                let ly = i / (16 * 16);
                let z = (i / 16) % 16;
                let x = i % 16;
                let local_y = (local_y_start + ly as i32) as usize;
                assert_eq!(
                    states[i],
                    chunk.get_state(x, local_y, z),
                    "état ({x},{local_y},{z}) section {section_y}"
                );
            }
        }
    }

    /// 1. Chunk synthétique : pierre en bas, herbe en surface ; l'export
    ///    survit à un aller-retour gzip et se redécode bloc par bloc.
    #[test]
    fn synthetic_chunk_roundtrips_through_anvil_nbt() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(0, 0, 0, BLOCK_STONE);
        // y local 63 = Y monde -1 (Overworld min_y = -64).
        chunk.set_block(0, 63, 0, BLOCK_GRASS_BLOCK);
        chunk.set_block(15, 63, 15, BLOCK_STONE);

        let root = export_chunk_nbt(&chunk, Dimension::Overworld, 0);
        assert_eq!(root.get("DataVersion").and_then(Tag::as_i32), Some(3465));
        assert_eq!(root.get("xPos").and_then(Tag::as_i32), Some(0));
        assert_eq!(root.get("zPos").and_then(Tag::as_i32), Some(0));
        assert_eq!(root.get("yPos").and_then(Tag::as_i32), Some(-4));
        assert_eq!(
            root.get("Status").and_then(Tag::as_str),
            Some("minecraft:full")
        );
        // Lumière non calculée : Java doit relighte (pas de nibbles exportés).
        assert_eq!(root.get("isLightOn").and_then(Tag::as_i8), Some(0));
        assert!(root
            .get("sections")
            .and_then(Tag::as_list)
            .expect("sections")
            .iter()
            .all(|s| s.get("SkyLight").is_none() && s.get("BlockLight").is_none()));
        assert_eq!(
            root.get("block_entities")
                .and_then(Tag::as_list)
                .map(|l| l.len()),
            Some(0)
        );

        let parsed = roundtrip(&root);
        assert_chunk_roundtrip(&chunk, &parsed, Dimension::Overworld);
    }

    /// 2. Chunk généré (worldgen Vanilla) : export puis re-décodage complet
    ///    vers les mêmes états moteur. Ignoré si les données worldgen manquent.
    #[test]
    fn generated_chunk_roundtrips_through_anvil_nbt() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let seed = 42i64;
        let mut chunk = Chunk::new(0, 0);
        if !crate::world::gen::generate_worldgen_chunk(&mut chunk, seed) {
            eprintln!("données worldgen absentes — test ignoré");
            return;
        }

        let root = export_chunk_nbt(&chunk, Dimension::Overworld, seed);
        let parsed = roundtrip(&root);
        assert_chunk_roundtrip(&chunk, &parsed, Dimension::Overworld);
    }

    /// 3. Section uniforme : palette de taille 1, **sans** `data` (Vanilla).
    ///    Une section d'air reste présente avec `[air]`.
    #[test]
    fn uniform_section_has_single_palette_entry_without_data() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let mut chunk = Chunk::new(0, 0);
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    chunk.set_block(x, y, z, BLOCK_STONE);
                }
            }
        }

        let root = export_chunk_nbt(&chunk, Dimension::Overworld, 0);
        let sections = root
            .get("sections")
            .and_then(Tag::as_list)
            .expect("sections");

        let stone_section = sections
            .iter()
            .find(|s| s.get("Y").and_then(Tag::as_i32) == Some(-4))
            .expect("section -4");
        let stone_states = stone_section.get("block_states").expect("block_states");
        let stone_palette = stone_states
            .get("palette")
            .and_then(Tag::as_list)
            .expect("palette");
        assert_eq!(stone_palette.len(), 1);
        assert_eq!(
            stone_palette[0].get("Name").and_then(Tag::as_str),
            Some("minecraft:stone")
        );
        assert!(
            stone_states.get("data").is_none(),
            "palette uniforme : data omis"
        );

        // Section d'air, présente pour rester prévisible.
        let air_section = sections
            .iter()
            .find(|s| s.get("Y").and_then(Tag::as_i32) == Some(19))
            .expect("section 19");
        let air_states = air_section.get("block_states").expect("block_states");
        let air_palette = air_states
            .get("palette")
            .and_then(Tag::as_list)
            .expect("palette");
        assert_eq!(air_palette.len(), 1);
        assert_eq!(
            air_palette[0].get("Name").and_then(Tag::as_str),
            Some("minecraft:air")
        );
        assert!(air_states.get("data").is_none());
    }

    /// 4. Heightmaps exacts et empaquetage 9 bits non chevauchant.
    #[test]
    fn heightmaps_match_known_column_values_and_pack_9_bits() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let mut chunk = Chunk::new(2, 3);

        // Colonne (0,0) : pierre en Y monde -64, eau en -63.
        chunk.set_block(0, 0, 0, BLOCK_STONE);
        chunk.set_block(0, 1, 0, BLOCK_WATER);
        // Colonne (1,0) : pierre en -64, feuilles en -63.
        chunk.set_block(1, 0, 0, BLOCK_STONE);
        chunk.set_block(1, 1, 0, BLOCK_OAK_LEAVES);
        // Colonne (2,0) : vide.

        let root = export_chunk_nbt(&chunk, Dimension::Overworld, 0);
        let heightmaps = root.get("Heightmaps").expect("Heightmaps");

        let world_surface = decode_heightmap(heightmaps.get("WORLD_SURFACE").expect("WS"));
        let ocean_floor = decode_heightmap(heightmaps.get("OCEAN_FLOOR").expect("OF"));
        let motion = decode_heightmap(heightmaps.get("MOTION_BLOCKING").expect("MB"));
        let no_leaves =
            decode_heightmap(heightmaps.get("MOTION_BLOCKING_NO_LEAVES").expect("MBNL"));

        // Index de colonne = x + z*16 ; valeurs brutes = hauteur - min_y.
        let col0 = 0;
        assert_eq!(world_surface[col0], 2, "pierre -64 + eau -63 → hauteur 2");
        assert_eq!(ocean_floor[col0], 1, "dernier solide -64 → hauteur 1");
        assert_eq!(motion[col0], 2, "l'eau bloque le mouvement");
        assert_eq!(no_leaves[col0], 2);

        let col1 = 1;
        assert_eq!(world_surface[col1], 2, "feuilles en -63");
        assert_eq!(no_leaves[col1], 1, "feuilles exclues");
        assert_eq!(motion[col1], 2, "les feuilles bloquent le mouvement");

        let empty = 2;
        for map in [world_surface, ocean_floor, motion, no_leaves] {
            assert_eq!(map[empty], 0, "colonne vide → min_y");
        }

        // Empaquetage : 37 longs, 7 valeurs par long, 63 bits utilisés,
        // dernier long = 4 valeurs (36 bits) et 28 bits hauts à zéro.
        let Tag::LongArray(ws_longs) = heightmaps.get("WORLD_SURFACE").unwrap() else {
            panic!("LongArray");
        };
        assert_eq!(ws_longs.len(), 37);
        assert_eq!((ws_longs[36] as u64) >> 36, 0, "bits de poids fort à zéro");
        assert_eq!((ws_longs[0] as u64) & 0x1FF, 2);
        assert_eq!(((ws_longs[0] as u64) >> 9) & 0x1FF, 2);
        assert_eq!(((ws_longs[0] as u64) >> 18) & 0x1FF, 0);
    }

    /// Empaquetage non chevauchant : 5 bits, 12 valeurs par long, aucune
    /// valeur ne traverse un `Long`.
    #[test]
    fn pack_indices_is_non_spanning() {
        let indices: Vec<u16> = (0..24).map(|i| (i % 32) as u16).collect();
        let packed = pack_indices(&indices, 5);
        assert_eq!(packed.len(), 2);
        for (i, &value) in indices.iter().enumerate() {
            let word = packed[i / 12] as u64;
            let decoded = ((word >> ((i % 12) * 5)) & 0x1F) as u16;
            assert_eq!(decoded, value, "index {i}");
        }
        // 12e valeur (index 12) commence dans le second long, pas de
        // chevauchement avec le premier.
        assert_eq!(((packed[0] as u64) >> 60) & 0xF, 0);
    }

    /// Nether/End (`min_y = 0`) : les sections Java `Y=0` correspondent au y
    /// **moteur** 0 (`y_local == y_vanilla`), et les heightmaps sont relatifs
    /// à `min_y = 0`.
    #[test]
    fn nether_and_end_export_use_engine_y_offset() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        for dimension in [Dimension::Nether, Dimension::End] {
            let mut chunk = Chunk::new(0, 0);
            // Nether/End : Y monde 0 et 1 → y moteur 0 et 1 (pas de +64).
            chunk.set_block(3, 0, 7, BLOCK_STONE);
            chunk.set_block(4, 1, 7, BLOCK_GRASS_BLOCK);

            let root = export_chunk_nbt(&chunk, dimension, 0);
            let sections = root.get("sections").and_then(Tag::as_list).unwrap();
            let section = sections
                .iter()
                .find(|s| s.get("Y").and_then(Tag::as_i32) == Some(0))
                .expect("section Y=0");
            let states = decode_block_states(section.get("block_states").unwrap());
            let index = |ly: usize, x: usize, z: usize| (ly * 16 + z) * 16 + x;
            assert_eq!(
                states[index(0, 3, 7)],
                crate::world::block::default_state(BLOCK_STONE),
                "{dimension:?} : bloc au Y monde 0"
            );
            assert_eq!(
                states[index(1, 4, 7)],
                crate::world::block::default_state(BLOCK_GRASS_BLOCK),
                "{dimension:?} : bloc au Y monde 1"
            );

            // WORLD_SURFACE brut = hauteur - min_y : la colonne (3,7) n'a
            // qu'un bloc (Y monde 0 → 1), la colonne (4,7) en a deux (→ 2).
            let heightmaps = root.get("Heightmaps").unwrap();
            let world_surface = decode_heightmap(heightmaps.get("WORLD_SURFACE").unwrap());
            assert_eq!(world_surface[3 + 7 * 16], 1, "{dimension:?}");
            assert_eq!(world_surface[4 + 7 * 16], 2, "{dimension:?}");
        }
    }

    /// Lumière calculée : nibbles exportés et `isLightOn=1`.
    #[test]
    fn computed_light_is_exported_as_nibbles() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let mut chunk = Chunk::new(0, 0);
        // Section Java Y=0 = y moteur 64.
        chunk.set_light(0, 64, 0, 15 << 4); // skylight 15, index pair
        chunk.set_light(1, 64, 0, 7 << 4); // skylight 7, index impair
        chunk.set_light(0, 65, 0, 4); // blocklight 4, ly=1
        chunk.mark_light_initialized();

        let root = export_chunk_nbt(&chunk, Dimension::Overworld, 0);
        assert_eq!(root.get("isLightOn").and_then(Tag::as_i8), Some(1));
        let section = root
            .get("sections")
            .and_then(Tag::as_list)
            .unwrap()
            .iter()
            .find(|s| s.get("Y").and_then(Tag::as_i32) == Some(0))
            .expect("section Y=0");
        let sky = match section.get("SkyLight") {
            Some(Tag::ByteArray(bytes)) => bytes.clone(),
            other => panic!("SkyLight attendu, obtenu {other:?}"),
        };
        let block = match section.get("BlockLight") {
            Some(Tag::ByteArray(bytes)) => bytes.clone(),
            other => panic!("BlockLight attendu, obtenu {other:?}"),
        };
        assert_eq!(sky.len(), 2048);
        assert_eq!(sky[0] & 0x0F, 15, "index pair = nibble bas");
        assert_eq!(sky[0] >> 4, 7, "index impair = nibble haut");
        assert_eq!(block[128] & 0x0F, 4, "ly=1 → octet 128");
    }

    /// Layout des dimensions : 24 sections -4..19 pour l'Overworld, 16
    /// sections 0..15 pour le Nether et l'End, avec le bon `yPos`.
    #[test]
    fn dimension_section_layout() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let chunk = Chunk::new(0, 0);
        for (dimension, expected_sections, expected_y_pos, first, last) in [
            (Dimension::Overworld, 24, -4, -4, 19),
            (Dimension::Nether, 16, 0, 0, 15),
            (Dimension::End, 16, 0, 0, 15),
        ] {
            let root = export_chunk_nbt(&chunk, dimension, 0);
            assert_eq!(root.get("yPos").and_then(Tag::as_i32), Some(expected_y_pos));
            let sections = root
                .get("sections")
                .and_then(Tag::as_list)
                .expect("sections");
            assert_eq!(sections.len(), expected_sections, "{dimension:?}");
            assert_eq!(
                sections
                    .first()
                    .and_then(|s| s.get("Y"))
                    .and_then(Tag::as_i32),
                Some(first)
            );
            assert_eq!(
                sections
                    .last()
                    .and_then(|s| s.get("Y"))
                    .and_then(Tag::as_i32),
                Some(last)
            );
            for section in sections {
                let biomes = section.get("biomes").expect("biomes");
                let palette = biomes
                    .get("palette")
                    .and_then(Tag::as_list)
                    .expect("palette de biomes");
                assert!(!palette.is_empty());
                if palette.len() == 1 {
                    assert!(biomes.get("data").is_none());
                } else {
                    assert!(biomes.get("data").is_some());
                }
            }
        }
    }

    /// Les états avec propriétés (escalier) survivent à l'export/relecture.
    #[test]
    fn block_state_properties_survive_roundtrip() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let mut chunk = Chunk::new(0, 0);
        let state = default_state(crate::world::chunk::BLOCK_OAK_STAIRS);
        chunk.set_state(3, 5, 7, state);
        chunk.set_state(4, 5, 7, default_state(BLOCK_STONE));

        let root = export_chunk_nbt(&chunk, Dimension::Overworld, 0);
        let parsed = roundtrip(&root);
        assert_chunk_roundtrip(&chunk, &parsed, Dimension::Overworld);
    }

    /// 5. Les extras (block entities, ticks) sont insérés dans les listes du
    ///    chunk généré.
    #[test]
    fn extras_are_embedded_in_generated_chunk() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let chunk = Chunk::new(3, -2);
        let be = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:chest".into())),
            ("x".to_string(), Tag::Int(48)),
            ("y".to_string(), Tag::Int(64)),
            ("z".to_string(), Tag::Int(-32)),
        ]);
        let tick = Tag::Compound(vec![(
            "i".to_string(),
            Tag::String("minecraft:water".into()),
        )]);
        let extras = ChunkExportExtras {
            block_entities: std::slice::from_ref(&be),
            block_ticks: std::slice::from_ref(&tick),
            fluid_ticks: std::slice::from_ref(&tick),
        };
        let root = export_chunk_nbt_with(&chunk, Dimension::Overworld, 0, extras);
        for key in ["block_entities", "block_ticks", "fluid_ticks"] {
            let list = root.get(key).and_then(Tag::as_list).expect(key);
            assert_eq!(list.len(), 1, "{key}");
        }
        assert_eq!(
            root.get("block_entities")
                .and_then(Tag::as_list)
                .and_then(|l| l.first())
                .and_then(|t| t.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:chest")
        );
    }

    /// 6. Un chunk de départ de structure exporte `structures.starts` au
    ///    format 1.20.1 (`id`/`ChunkX`/`ChunkZ`/`references`) et
    ///    `structures.References` (positions `ChunkPos.asLong`).
    #[test]
    fn structure_start_is_exported_in_java_shape() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let seed = 42i64;
        let Some(gen) = crate::world::gen::world_gen_rc(seed) else {
            eprintln!("données worldgen absentes — test ignoré");
            return;
        };
        let set = *gen
            .structures
            .set_by_short
            .get("desert_pyramids")
            .expect("set desert_pyramids");
        // Chunk de départ d'une pyramide proche de l'origine.
        let mut chosen = None;
        'search: for ring in 0i32..10 {
            for i in -ring..=ring {
                for j in -ring..=ring {
                    if ring > 0 && i.abs() != ring && j.abs() != ring {
                        continue;
                    }
                    let (cx, cz) =
                        gen.structures.sets[set]
                            .placement
                            .potential_chunk(seed, i * 32, j * 32);
                    if let Some(start) = gen.structure_start_for_set(set, cx, cz) {
                        chosen = Some(start);
                        break 'search;
                    }
                }
            }
        }
        let start = chosen.expect("une pyramide pour la graine 42");
        let mut chunk = Chunk::new(start.chunk.0, start.chunk.1);
        gen.generate_chunk(&mut chunk);
        let root = export_chunk_nbt(&chunk, Dimension::Overworld, seed);
        let structures = root.get("structures").expect("structures");
        let starts = structures
            .get("starts")
            .and_then(Tag::as_compound)
            .expect("structures.starts");
        assert!(
            !starts.is_empty(),
            "au moins un start dans le chunk de départ {:?}",
            start.chunk
        );
        let key = &starts[0].0;
        assert_eq!(key, "minecraft:desert_pyramid", "clé = id de structure");
        let tag = &starts[0].1;
        assert_eq!(tag.get("id").and_then(Tag::as_str), Some(key.as_str()));
        assert_eq!(tag.get("ChunkX").and_then(Tag::as_i32), Some(start.chunk.0));
        assert_eq!(tag.get("ChunkZ").and_then(Tag::as_i32), Some(start.chunk.1));
        assert!(
            tag.get("references").and_then(Tag::as_i32).unwrap_or(0) >= 1,
            "references du start"
        );
        // `Children` : les pièces sont sérialisées au format Java.
        let children = tag
            .get("Children")
            .and_then(Tag::as_list)
            .expect("Children du start");
        assert!(
            !children.is_empty(),
            "un start généré doit avoir au moins une pièce"
        );
        for child in children {
            assert_piece_nbt(child, "minecraft:tedp");
        }

        let references = structures
            .get("References")
            .and_then(Tag::as_compound)
            .expect("structures.References");
        let entry = references
            .iter()
            .find(|(id, _)| id == key)
            .expect("référence de la pyramide");
        let Tag::LongArray(positions) = &entry.1 else {
            panic!("LongArray de ChunkPos attendu");
        };
        assert_eq!(
            positions,
            &vec![pack_chunk_pos(start.chunk.0, start.chunk.1)],
            "position du start référencé"
        );

        // Aller-retour gzip : le compound `structures` reste lisible.
        let parsed = roundtrip(&root);
        assert_eq!(
            parsed
                .get("structures")
                .and_then(|s| s.get("starts"))
                .and_then(Tag::as_compound)
                .map(|c| c.len()),
            Some(starts.len())
        );
    }

    /// 7. Un chunk importé conserve **tel quel** son compound `structures`
    ///    (aucun start moteur ne remplace le NBT source).
    #[test]
    fn imported_source_structures_are_preserved() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let raw = Tag::Compound(vec![
            (
                "starts".to_string(),
                Tag::Compound(vec![(
                    "minecraft:stronghold".to_string(),
                    Tag::Compound(vec![
                        (
                            "id".to_string(),
                            Tag::String("minecraft:stronghold".to_string()),
                        ),
                        ("ChunkX".to_string(), Tag::Int(7)),
                        ("ChunkZ".to_string(), Tag::Int(-3)),
                        ("references".to_string(), Tag::Int(4)),
                        (
                            "UnknownFutureTag".to_string(),
                            Tag::String("conservé".to_string()),
                        ),
                    ]),
                )]),
            ),
            (
                "References".to_string(),
                Tag::Compound(vec![(
                    "minecraft:stronghold".to_string(),
                    Tag::LongArray(vec![pack_chunk_pos(7, -3)]),
                )]),
            ),
        ]);
        let mut chunk = Chunk::new(7, -3);
        let root = Tag::Compound(vec![("structures".to_string(), raw.clone())]);
        chunk.set_java_data(crate::world::java_chunk::JavaChunkData::from_root(
            &root,
            crate::world::java_chunk::JavaChunkSource::default(),
        ));
        let exported = export_chunk_nbt(&chunk, Dimension::Overworld, 42);
        assert_eq!(
            exported.get("structures"),
            Some(&raw),
            "structures source préservées (tags inconnus compris)"
        );
    }

    /// Vérifie la forme minimale commune d'une entrée de `Children`.
    fn assert_piece_nbt(piece: &Tag, expected_id: &str) {
        let id = piece.get("id").and_then(Tag::as_str).expect("id de pièce");
        if expected_id.ends_with('*') {
            assert!(
                id.starts_with(expected_id.trim_end_matches('*')),
                "id de pièce inattendu : {id}"
            );
        } else {
            assert_eq!(id, expected_id, "id de pièce");
        }
        let Tag::IntArray(bb) = piece.get("BB").expect("BB de pièce") else {
            panic!("BB doit être un IntArray");
        };
        assert_eq!(bb.len(), 6, "BB = [minX,minY,minZ,maxX,maxY,maxZ]");
        assert!(
            bb[0] <= bb[3] && bb[1] <= bb[4] && bb[2] <= bb[5],
            "BB non inversée : {bb:?}"
        );
        let o = piece.get("O").and_then(Tag::as_i32).expect("O");
        assert!(
            (-1..=3).contains(&o),
            "O = Direction.get2DDataValue() (-1..=3), obtenu {o}"
        );
        assert!(
            piece.get("GD").and_then(Tag::as_i32).is_some(),
            "GD (profondeur) présent"
        );
    }

    /// Récupère le start d'un set proche de l'origine et vérifie son export.
    fn find_set_start(
        gen: &crate::world::gen::chunk_gen::OverworldGenerator,
        set_short: &str,
        structure_short: &str,
        radius_chunks: i32,
    ) -> Option<std::rc::Rc<crate::world::gen::structure::StructureStart>> {
        let set = *gen.structures.set_by_short.get(set_short)?;
        let spacing = gen.structures.sets[set].placement.spacing().max(1);
        let candidates: Vec<(i32, i32)> = match &gen.structures.sets[set].placement {
            crate::world::gen::structure::placement::StructurePlacement::ConcentricRings {
                ..
            } => gen.ring_chunks_for_set(set),
            _ => {
                let cells = (radius_chunks / spacing).max(1);
                let mut out = Vec::new();
                for i in -cells..=cells {
                    for j in -cells..=cells {
                        out.push(gen.structures.sets[set].placement.potential_chunk(
                            gen.structures.seed,
                            i * spacing,
                            j * spacing,
                        ));
                    }
                }
                out
            }
        };
        for (cx, cz) in candidates {
            if let Some(start) = gen.structure_start_for_set(set, cx, cz) {
                let short = &gen.structures.structures[start.structure].short;
                let matches = if let Some(prefix) = structure_short.strip_suffix('*') {
                    short.starts_with(prefix)
                } else {
                    short == structure_short
                };
                if matches {
                    return Some(start);
                }
            }
        }
        None
    }

    /// Extrait `starts[id].Children` d'un export.
    fn children_of(root: &Tag, structure_id: &str) -> Vec<Tag> {
        let starts = root
            .get("structures")
            .and_then(|s| s.get("starts"))
            .and_then(Tag::as_compound)
            .expect("structures.starts");
        let start = starts
            .iter()
            .find(|(key, _)| key == structure_id)
            .map(|(_, value)| value)
            .unwrap_or_else(|| {
                panic!(
                    "start {structure_id} absent : {:?}",
                    starts.iter().map(|(k, _)| k).collect::<Vec<_>>()
                )
            });
        start
            .get("Children")
            .and_then(Tag::as_list)
            .expect("Children")
            .to_vec()
    }

    /// 8. Stronghold généré : `Children` non vide, pièces `sh*` valides,
    ///    boîtes cohérentes, et aller-retour gzip.
    #[test]
    fn generated_stronghold_exports_valid_children() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let seed = 42i64;
        let Some(gen) = crate::world::gen::world_gen_rc(seed) else {
            eprintln!("données worldgen absentes — test ignoré");
            return;
        };
        let Some(start) = find_set_start(&gen, "strongholds", "stronghold", 0) else {
            eprintln!("aucun stronghold pour la graine 42 — test ignoré");
            return;
        };
        let mut chunk = Chunk::new(start.chunk.0, start.chunk.1);
        gen.generate_chunk(&mut chunk);
        let root = export_chunk_nbt(&chunk, Dimension::Overworld, seed);

        let children = children_of(&root, "minecraft:stronghold");
        assert_eq!(children.len(), start.pieces.len(), "toutes les pièces");
        assert!(children.len() >= 5, "stronghold multi-pièces");
        for child in &children {
            assert_piece_nbt(child, "minecraft:sh*");
            // `StrongholdPiece` écrit toujours `EntryDoor` (enum Java).
            assert!(
                child.get("EntryDoor").and_then(Tag::as_str).is_some(),
                "EntryDoor présent"
            );
        }
        // Une pièce `PortalRoom` (shpr) fait partie des strongholds complets.
        assert!(
            children
                .iter()
                .any(|c| { c.get("id").and_then(Tag::as_str) == Some("minecraft:shpr") }),
            "salle du portail sérialisée"
        );

        // La boîte de chaque pièce intersectionne la boîte du start.
        for child in &children {
            let Tag::IntArray(bb) = child.get("BB").unwrap() else {
                panic!("BB");
            };
            assert!(
                bb[3] >= start.bounding_box.min_x
                    && bb[0] <= start.bounding_box.max_x
                    && bb[5] >= start.bounding_box.min_z
                    && bb[2] <= start.bounding_box.max_z,
                "pièce dans l'emprise du start"
            );
        }

        // Aller-retour gzip : `Children` reste lisible et identique.
        let parsed = roundtrip(&root);
        let reparsed = children_of(&parsed, "minecraft:stronghold");
        assert_eq!(reparsed, children, "Children identiques après gzip");
    }

    /// 9. Forteresse du Nether : `Children` `ne*` valides (Seed/Mob/Chest).
    #[test]
    fn generated_nether_fortress_exports_valid_children() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let seed = 42i64;
        let Some(gen) = crate::world::gen::world_gen_rc_dim(seed, Dimension::Nether) else {
            eprintln!("données worldgen Nether absentes — test ignoré");
            return;
        };
        let Some(start) = find_set_start(&gen, "nether_complexes", "fortress", 80 * 27) else {
            eprintln!("aucune forteresse pour la graine 42 — test ignoré");
            return;
        };
        let mut chunk = Chunk::new(start.chunk.0, start.chunk.1);
        gen.generate_chunk(&mut chunk);
        let root = export_chunk_nbt(&chunk, Dimension::Nether, seed);

        let children = children_of(&root, "minecraft:fortress");
        assert_eq!(children.len(), start.pieces.len());
        assert!(children.len() >= 5);
        for child in &children {
            assert_piece_nbt(child, "minecraft:ne*");
        }
        // `StartPiece`/`BridgeCrossing` n'ont pas de champ additionnel ; au
        // moins une pièce de pont ou de château doit être sérialisée.
        let ids: Vec<&str> = children
            .iter()
            .filter_map(|c| c.get("id").and_then(Tag::as_str))
            .collect();
        assert!(
            ids.iter().any(|id| *id != "minecraft:nestart"),
            "pièces filles : {ids:?}"
        );

        let parsed = roundtrip(&root);
        assert_eq!(children_of(&parsed, "minecraft:fortress"), children);
    }

    /// 10. Village jigsaw : `Children` `minecraft:jigsaw` avec
    ///     `pool_element` typé (single/feature/list) valides.
    #[test]
    fn generated_village_exports_valid_jigsaw_children() {
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let seed = 42i64;
        let Some(gen) = crate::world::gen::world_gen_rc(seed) else {
            eprintln!("données worldgen absentes — test ignoré");
            return;
        };
        let Some(start) = find_set_start(&gen, "villages", "village_*", 40 * 34) else {
            eprintln!("aucun village pour la graine 42 — test ignoré");
            return;
        };
        let mut chunk = Chunk::new(start.chunk.0, start.chunk.1);
        gen.generate_chunk(&mut chunk);
        let root = export_chunk_nbt(&chunk, Dimension::Overworld, seed);
        let id = format!(
            "minecraft:{}",
            gen.structures.structures[start.structure].short
        );
        let children = children_of(&root, &id);
        assert_eq!(children.len(), start.pieces.len());
        assert!(children.len() >= 2);
        for child in &children {
            assert_piece_nbt(child, "minecraft:jigsaw");
            let element = child.get("pool_element").expect("pool_element");
            let element_type = element
                .get("element_type")
                .and_then(Tag::as_str)
                .expect("element_type");
            assert!(
                element_type.starts_with("minecraft:"),
                "element_type Java : {element_type}"
            );
            assert!(
                child.get("rotation").and_then(Tag::as_str).is_some(),
                "rotation présente"
            );
            assert!(
                child.get("junctions").and_then(Tag::as_list).is_some(),
                "junctions présentes"
            );
        }

        let parsed = roundtrip(&root);
        assert_eq!(children_of(&parsed, &id), children);
    }

    /// 11. Ticks planifiés : format `SavedTick` Vanilla (Y monde = Y moteur −
    ///     64, `t` = délai restant, `p` priorité), routage fluide/bloc,
    ///     découpage par chunk (y compris bords négatifs) et priorité `High`.
    #[test]
    fn scheduled_ticks_export_vanilla_shape_and_chunk_routing() {
        use crate::world::tick::{
            ScheduledTick, TickKind, TickPriority,
        };
        if !data() {
            eprintln!("données Prismarine absentes — test ignoré");
            return;
        }
        let ticks = vec![
            ScheduledTick {
                due_tick: 25,
                priority: TickPriority::Normal,
                seq: 1,
                pos: (3, 64 + 70, 7),
                kind: TickKind::Block(crate::world::block::fire::fire_block()),
            },
            ScheduledTick {
                due_tick: 30,
                priority: TickPriority::High,
                seq: 2,
                pos: (-1, 64 - 60, -17),
                kind: TickKind::Fluid(crate::world::fluid::FluidKind::Water),
            },
            ScheduledTick {
                due_tick: 5,
                priority: TickPriority::Normal,
                seq: 3,
                pos: (4, 64 + 5, 8),
                kind: TickKind::Fluid(crate::world::fluid::FluidKind::Lava),
            },
        ];
        let map = ticks_by_chunk(&ticks, 20, Dimension::Overworld);
        // Chunk (0, 0) : feu + lave ; chunk (-1, -2) : eau.
        let (b0, f0) = map.get(&(0, 0)).expect("chunk (0,0)");
        assert_eq!(b0.len(), 1);
        assert_eq!(f0.len(), 1);
        let fire = &b0[0];
        assert_eq!(
            fire.get("i").and_then(Tag::as_str),
            Some("minecraft:fire")
        );
        assert_eq!(fire.get("x").and_then(Tag::as_i32), Some(3));
        assert_eq!(fire.get("y").and_then(Tag::as_i32), Some(70), "Y monde");
        assert_eq!(fire.get("z").and_then(Tag::as_i32), Some(7));
        assert_eq!(fire.get("t").and_then(Tag::as_i32), Some(5), "25 − 20");
        assert_eq!(fire.get("p").and_then(Tag::as_i32), Some(0));
        let lava = &f0[0];
        assert_eq!(
            lava.get("i").and_then(Tag::as_str),
            Some("minecraft:lava")
        );
        assert_eq!(lava.get("t").and_then(Tag::as_i32), Some(0), "échu borné à 0");

        let (b1, f1) = map.get(&(-1, -2)).expect("chunk (-1,-2)");
        assert!(b1.is_empty());
        assert_eq!(f1.len(), 1);
        let water = &f1[0];
        assert_eq!(
            water.get("i").and_then(Tag::as_str),
            Some("minecraft:water")
        );
        assert_eq!(water.get("y").and_then(Tag::as_i32), Some(-60));
        assert_eq!(water.get("t").and_then(Tag::as_i32), Some(10));
        assert_eq!(water.get("p").and_then(Tag::as_i32), Some(-1));

        // Le même tick injecté dans les extras d'un export de chunk survit
        // à l'aller-retour NBT.
        let chunk = Chunk::new(0, 0);
        let block_slice: Vec<Tag> = b0.clone();
        let fluid_slice: Vec<Tag> = f0.clone();
        let extras = ChunkExportExtras {
            block_entities: &[],
            block_ticks: &block_slice,
            fluid_ticks: &fluid_slice,
        };
        let root = export_chunk_nbt_with(&chunk, Dimension::Overworld, 0, extras);
        let parsed = roundtrip(&root);
        assert_eq!(
            parsed
                .get("block_ticks")
                .and_then(Tag::as_list)
                .map(|l| l.len()),
            Some(1)
        );
        assert_eq!(
            parsed
                .get("fluid_ticks")
                .and_then(Tag::as_list)
                .and_then(|l| l.first())
                .and_then(|t| t.get("t"))
                .and_then(Tag::as_i32),
            Some(0)
        );
        // `ticks_for_chunk` renvoie la même répartition.
        let (tb, tf) = ticks_for_chunk(&ticks, 20, 0, 0, Dimension::Overworld);
        assert_eq!(tb, block_slice);
        assert_eq!(tf, fluid_slice);
    }
}
