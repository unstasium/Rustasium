//! Données Java **brutes** préservées par chunk (M2, phase 1).
//!
//! Objectif : ne rien perdre avant de savoir tout décoder. Le chunk importé
//! garde les block entities, entités legacy, ticks planifiés, heightmaps,
//! structures, biomes et métadonnées tels quels. Les phases suivantes pourront
//! les décoder sans jamais reconstruire le chunk depuis une représentation
//! lossy.

use mc_anvil::nbt::Tag;

/// Origine du chunk (région, timestamp, version).
#[derive(Clone, Debug, Default)]
pub struct JavaChunkSource {
    pub region: String,
    pub timestamp: u32,
    pub data_version: i32,
}

/// Enveloppe opaque des données Anvil non décodées.
#[derive(Clone, Debug, Default)]
pub struct JavaChunkData {
    /// `block_entities` du chunk (coffres, spawners, brushable…).
    pub block_entities: Vec<Tag>,
    /// Ancienne clé `entities` du chunk de blocs (1.16 et avant ; souvent vide
    /// en 1.20.1, les entités vivent dans `entities/`).
    pub legacy_entities: Vec<Tag>,
    /// `block_ticks` : ticks planifiés de blocs.
    pub block_ticks: Vec<Tag>,
    /// `fluid_ticks` : ticks planifiés de fluides.
    pub fluid_ticks: Vec<Tag>,
    pub heightmaps: Option<Tag>,
    pub structures: Option<Tag>,
    pub post_processing: Option<Tag>,
    pub blending_data: Option<Tag>,
    pub below_zero_retrogen: Option<Tag>,
    /// `InhabitedTime` (Long).
    pub inhabited_time: i64,
    /// `LastUpdate` (Long).
    pub last_update: i64,
    /// `isLightOn` (Byte).
    pub is_light_on: Option<bool>,
    /// Palettes de biomes par section (`sections[].biomes`), brutes.
    pub biomes_raw: Vec<Tag>,
    /// `Y` de section de chaque entrée de [`Self::biomes_raw`] (même ordre et
    /// même longueur). Permet de ne pas dépendre d'une heuristique sur le
    /// nombre de sections pour retrouver la position verticale (dimensions
    /// custom, hauteurs non Vanilla). Vide pour les données construites à la
    /// main : les lecteurs retombent alors sur l'ancienne convention.
    pub biome_section_y: Vec<i32>,
    /// `Y` de la première section du monde (`yPos` du chunk, à défaut la
    /// première section portant des blocs), en sections
    /// (`min_build_height / 16`). Sert à décoder les heightmaps relatifs au bas
    /// du monde sans supposer -64 (Nether/End : 0).
    pub min_section_y: Option<i32>,
    /// Entrées de palette non reconnues (nom non-air mappé en air).
    pub unmapped_palette: Vec<String>,
    pub source: JavaChunkSource,
}

impl JavaChunkData {
    pub fn from_root(root: &Tag, source: JavaChunkSource) -> Self {
        let list = |key: &str| -> Vec<Tag> {
            root.get(key)
                .and_then(|t| t.as_list())
                .map(|items| items.to_vec())
                .unwrap_or_default()
        };
        let long = |key: &str| -> i64 { root.get(key).and_then(|t| t.as_i64()).unwrap_or(0) };
        let sections = root.get("sections").and_then(|t| t.as_list());
        let mut biomes_raw = Vec::new();
        let mut biome_section_y = Vec::new();
        if let Some(sections) = sections {
            for (i, section) in sections.iter().enumerate() {
                if let Some(biomes) = section.get("biomes") {
                    biomes_raw.push(biomes.clone());
                    // Le `Y` est un Byte en 1.20.1 ; on tolère Int/Short comme
                    // le reste du format. Sans `Y`, on retombe sur l'ancienne
                    // convention (sections démarrant à -4).
                    biome_section_y
                        .push(section.get("Y").and_then(tag_i32).unwrap_or(i as i32 - 4));
                }
            }
        }
        // Bas du monde réel : `yPos` (Vanilla `ChunkAccess.getMinSection`)
        // d'abord ; à défaut, première section contenant des blocs. Les
        // sections de lumière (`Y=-5`/`20` en Overworld) n'en portent pas et
        // ne doivent pas fausser le calcul.
        let min_section_y = root.get("yPos").and_then(tag_i32).or_else(|| {
            sections.and_then(|sections| {
                sections
                    .iter()
                    .filter(|section| section.get("block_states").is_some())
                    .filter_map(|section| section.get("Y").and_then(tag_i32))
                    .min()
            })
        });

        Self {
            block_entities: list("block_entities"),
            legacy_entities: list("entities"),
            block_ticks: list("block_ticks"),
            fluid_ticks: list("fluid_ticks"),
            heightmaps: root.get("Heightmaps").cloned(),
            structures: root.get("structures").cloned(),
            post_processing: root.get("PostProcessing").cloned(),
            blending_data: root.get("blending_data").cloned(),
            below_zero_retrogen: root.get("below_zero_retrogen").cloned(),
            inhabited_time: long("InhabitedTime"),
            last_update: long("LastUpdate"),
            is_light_on: root
                .get("isLightOn")
                .and_then(|t| t.as_i8())
                .map(|v| v != 0),
            biomes_raw,
            biome_section_y,
            min_section_y,
            unmapped_palette: Vec::new(),
            source,
        }
    }

    /// Bas du monde (`min_build_height`) déduit des sections, en coordonnées
    /// monde. `-64` (Overworld) si l'information manque.
    pub fn min_build_y(&self) -> i32 {
        self.min_section_y
            .map(|section_y| section_y * 16)
            .unwrap_or(-64)
    }

    /// `(block entities, ticks blocs, ticks fluides, entités legacy)`.
    pub fn raw_counts(&self) -> (usize, usize, usize, usize) {
        (
            self.block_entities.len(),
            self.block_ticks.len(),
            self.fluid_ticks.len(),
            self.legacy_entities.len(),
        )
    }
}

/// Lit un entier NBT (`Int`, `Byte` ou `Short`, comme `sections[].Y`).
fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i8().map(i32::from))
        .or_else(|| tag.as_i16().map(i32::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_root_preserves_raw_lists() {
        let root = Tag::Compound(vec![
            (
                "block_entities".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("minecraft:chest".into()),
                    )])],
                },
            ),
            (
                "block_ticks".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("i".to_string(), Tag::String("minecraft:fire".into())),
                        ("x".to_string(), Tag::Int(1)),
                    ])],
                },
            ),
            ("InhabitedTime".to_string(), Tag::Long(42)),
            ("isLightOn".to_string(), Tag::Byte(1)),
        ]);
        let data = JavaChunkData::from_root(
            &root,
            JavaChunkSource {
                region: "r.0.0.mca".into(),
                timestamp: 7,
                data_version: 3465,
            },
        );
        let (be, ticks, fluid, entities) = data.raw_counts();
        assert_eq!((be, ticks, fluid, entities), (1, 1, 0, 0));
        assert_eq!(data.inhabited_time, 42);
        assert_eq!(data.is_light_on, Some(true));
        assert_eq!(data.source.data_version, 3465);
    }

    #[test]
    fn from_root_preserves_biome_section_y_and_min_build_y() {
        let section = |y: i32, blocks: bool| {
            let mut entries = vec![("Y".to_string(), Tag::Byte(y as i8))];
            if blocks {
                entries.push((
                    "block_states".to_string(),
                    Tag::Compound(vec![(
                        "palette".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: Vec::new(),
                        },
                    )]),
                ));
            }
            entries.push((
                "biomes".to_string(),
                Tag::Compound(vec![(
                    "palette".to_string(),
                    Tag::List {
                        elem_type: 8,
                        items: vec![Tag::String("minecraft:plains".into())],
                    },
                )]),
            ));
            Tag::Compound(entries)
        };
        // Hauteur custom (5 sections) et section de lumière sans blocs en bas.
        let root = Tag::Compound(vec![(
            "sections".to_string(),
            Tag::List {
                elem_type: 10,
                items: vec![section(7, false), section(8, true), section(9, true)],
            },
        )]);
        let data = JavaChunkData::from_root(&root, JavaChunkSource::default());
        assert_eq!(data.biome_section_y, vec![7, 8, 9]);
        assert_eq!(data.min_section_y, Some(8));
        assert_eq!(data.min_build_y(), 128, "5 sections custom : bas = Y 128");
    }

    #[test]
    fn y_pos_prime_sur_la_premiere_section_non_vide() {
        let root = Tag::Compound(vec![
            ("yPos".to_string(), Tag::Int(-4)),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Y".to_string(), Tag::Int(8)),
                        (
                            "block_states".to_string(),
                            Tag::Compound(vec![(
                                "palette".to_string(),
                                Tag::List {
                                    elem_type: 10,
                                    items: Vec::new(),
                                },
                            )]),
                        ),
                    ])],
                },
            ),
        ]);
        let data = JavaChunkData::from_root(&root, JavaChunkSource::default());
        // Toutes les sections vides ne sont pas écrites : `yPos` reste la
        // référence Vanilla pour le bas du monde.
        assert_eq!(data.min_build_y(), -64);
    }
}
