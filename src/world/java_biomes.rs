//! Biomes et heightmaps Java (M2, lecture seule).
//!
//! `JavaChunkData` conserve les tags bruts `sections[].biomes` et
//! `Heightmaps`. Ce module les décode en tableaux **indépendants du moteur**,
//! sans toucher au chunk moteur ni au registre des biomes.
//!
//! ## Format Anvil (1.18+)
//!
//! - **Biomes** : chaque section possède un compound `biomes` avec une
//!   `palette` (List de String) et, sauf palette de taille 1, un `data`
//!   (LongArray). Les indices sont empaquetés **sans chevauchement** : un long
//!   contient `64 / bits` valeurs de `bits = max(1, ceil_log2(palette.len()))`
//!   bits, les bits de poids faible d'abord. Une section fait 4×4×4 = 64
//!   valeurs, ordonnées `y`, puis `z`, puis `x` (ordre vanilla).
//! - **Heightmaps** : compound de LongArrays, 9 bits par entrée, 7 entrées par
//!   long (63 bits utilisés), sans chevauchement, 256 colonnes (`x` puis `z`).
//!   La valeur brute est relative au bas du monde (`min_build_height` : -64 en
//!   Overworld, 0 pour le Nether/End, déduit des `Y` de section) ;
//!   [`parse_heightmaps`] renvoie donc des Y **monde**.
//!
//! `biomes_raw` ne contient que les sections ayant un tag `biomes`, dans
//! l'ordre de la liste `sections`. `JavaChunkData::from_root` conserve aussi le
//! `Y` réel de chaque section ([`JavaChunkData::biome_section_y`]) et le bas du
//! monde ([`JavaChunkData::min_section_y`]) : [`parse_biomes`] l'utilise quand
//! il est disponible. Pour les données construites à la main (champ vide), il
//! retombe sur une heuristique fondée sur la **taille** de la liste, qui
//! reflète la hauteur du `DimensionType` Vanilla 1.18+ :
//!
//! - Overworld (384 blocs) : 24 sections, Y = -4..19 ;
//! - Nether / End (256 blocs) : 16 sections, Y = 0..15.
//!
//! Toute autre taille retombe sur l'ancienne convention `i - 4` (sections
//! supposées commencer à -4). Quand la liste brute `sections` est disponible,
//! [`parse_biomes_from_sections`] préfère également le **vrai** `Y`.

use mc_anvil::nbt::Tag;

use crate::world::java_chunk::JavaChunkData;

/// Nombre de valeurs d'une section de biomes (4×4×4).
pub const BIOME_SECTION_VALUES: usize = 64;

/// Nombre de colonnes d'un heightmap (16×16).
pub const HEIGHTMAP_VALUES: usize = 256;

/// Bas du monde de l'Overworld 1.20.1 (`min_build_height`).
pub const MIN_BUILD_HEIGHT: i32 = -64;

/// Biomes décodés d'une section verticale (4×4×4).
#[derive(Clone, Debug, PartialEq)]
pub struct JavaBiomeSection {
    /// Index de section verticale, -4..19 pour l'Overworld 1.18+.
    pub section_y: i32,
    /// Palette de la section, ex. `"minecraft:frozen_ocean"`.
    pub palette: Vec<String>,
    /// 64 indices de palette (ordre `y`, `z`, `x`), taillés à
    /// [`BIOME_SECTION_VALUES`].
    pub values: Vec<u16>,
}

/// `ceil(log2(n))` pour `n >= 1`, au moins 1 bit.
fn bits_for(n: usize) -> u32 {
    if n <= 1 {
        return 1;
    }
    let mut bits = 0u32;
    let mut capacity = 1usize;
    while capacity < n {
        capacity <<= 1;
        bits += 1;
    }
    bits.max(1)
}

/// Extrait les valeurs empaquetées d'un LongArray sans chevauchement.
///
/// `bits` est la largeur d'une valeur, `per_long = 64 / bits` le nombre de
/// valeurs par long (division entière : les bits restants sont ignorés).
/// Les valeurs absentes (tableau trop court) restent à zéro.
fn unpack_longs(longs: &[i64], bits: u32, count: usize) -> Vec<u16> {
    let bits = bits.clamp(1, 32);
    let per_long = (64 / bits) as usize;
    debug_assert!(per_long > 0);
    let mask = (1u64 << bits) - 1;
    let mut out = vec![0u16; count];
    for (i, slot) in out.iter_mut().enumerate() {
        let long_index = i / per_long;
        let Some(&word) = longs.get(long_index) else {
            break;
        };
        let shift = ((i % per_long) as u32) * bits;
        let value = ((word as u64) >> shift) & mask;
        *slot = value as u16;
    }
    out
}

/// Décode les biomes d'une section. Un tag invalide (palette absente ou mal
/// formée, `data` manquant) donne une section vide ou des zéros, jamais une
/// panique.
fn parse_section(section_y: i32, tag: &Tag) -> JavaBiomeSection {
    let palette: Vec<String> = tag
        .get("palette")
        .and_then(|t| t.as_list())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut values = if palette.len() <= 1 {
        // Palette de taille 1 : vanilla omet `data`, tout pointe sur l'entrée 0.
        vec![0u16; BIOME_SECTION_VALUES]
    } else {
        let bits = bits_for(palette.len());
        let longs = tag
            .get("data")
            .and_then(|t| match t {
                Tag::LongArray(v) => Some(v.as_slice()),
                _ => None,
            })
            .unwrap_or(&[]);
        unpack_longs(longs, bits, BIOME_SECTION_VALUES)
    };

    // Les indices hors palette (données corrompues) sont ramenés à la dernière
    // entrée pour garantir un index valide côté consommateur.
    let last = palette.len().saturating_sub(1) as u16;
    if !palette.is_empty() {
        for value in &mut values {
            if usize::from(*value) >= palette.len() {
                *value = last;
            }
        }
    }

    JavaBiomeSection {
        section_y,
        palette,
        values,
    }
}

/// Première section verticale d'un `DimensionType` Vanilla 1.18+ d'après le
/// nombre de sections de biomes.
///
/// L'Overworld fait 384 blocs (24 sections, -4..19) ; le Nether et l'End en
/// font 256 (16 sections, 0..15). Les autres tailles (datapacks / données
/// anciennes) retombent sur -4, l'ancienne convention.
fn section_base_y(count: usize) -> i32 {
    match count {
        24 => -4,
        16 => 0,
        _ => -4,
    }
}

/// Lit un entier NBT (`Int`, `Byte` ou `Short`, comme `sections[].Y`).
fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i8().map(i32::from))
        .or_else(|| tag.as_i16().map(i32::from))
}

/// Décode toutes les sections de biomes du chunk.
///
/// Le `Y` réel n'est pas conservé par [`JavaChunkData`] : il est déduit du
/// nombre de sections (voir [`section_base_y`]). Les sections sans tag
/// `biomes` sont absentes de `biomes_raw` et donc de la sortie.
pub fn parse_biomes(data: &JavaChunkData) -> Vec<JavaBiomeSection> {
    // `biome_section_y` est rempli par `JavaChunkData::from_root` avec le `Y`
    // réel de chaque section ; l'heuristique sur le nombre de sections ne sert
    // plus qu'aux données construites à la main (anciens tests/appels).
    if data.biome_section_y.len() == data.biomes_raw.len() {
        return data
            .biomes_raw
            .iter()
            .zip(&data.biome_section_y)
            .map(|(tag, &section_y)| parse_section(section_y, tag))
            .collect();
    }
    let base = section_base_y(data.biomes_raw.len());
    data.biomes_raw
        .iter()
        .enumerate()
        .map(|(i, tag)| parse_section(base + i as i32, tag))
        .collect()
}

/// Décode les biomes directement depuis la liste brute `sections` du NBT, en
/// préférant le `Y` **réel** de chaque section (`sections[].Y`).
///
/// À utiliser quand le NBT d'origine est disponible (tests de corpus,
/// diagnostics) : contrairement à [`parse_biomes`], aucune déduction sur la
/// hauteur de dimension n'est nécessaire. Le repli `i - 4` ne sert qu'aux
/// sections sans `Y` (données anciennes ou mal formées).
pub fn parse_biomes_from_sections(sections: &[Tag]) -> Vec<JavaBiomeSection> {
    sections
        .iter()
        .enumerate()
        .filter_map(|(i, section)| {
            let tag = section.get("biomes")?;
            let section_y = section.get("Y").and_then(tag_i32).unwrap_or(i as i32 - 4);
            Some(parse_section(section_y, tag))
        })
        .collect()
}

/// Heightmaps vanilla décodés en Y monde (-64..319).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JavaHeightmaps {
    /// `Heightmaps.WORLD_SURFACE`.
    pub world_surface: Option<[i32; HEIGHTMAP_VALUES]>,
    /// `Heightmaps.OCEAN_FLOOR`.
    pub ocean_floor: Option<[i32; HEIGHTMAP_VALUES]>,
    /// `Heightmaps.MOTION_BLOCKING`.
    pub motion_blocking: Option<[i32; HEIGHTMAP_VALUES]>,
    /// `Heightmaps.MOTION_BLOCKING_NO_LEAVES`.
    pub motion_blocking_no_leaves: Option<[i32; HEIGHTMAP_VALUES]>,
}

/// Décode un LongArray de heightmap (9 bits, 7 valeurs par long, sans
/// chevauchement) en Y monde. `min_build_y` est le bas du monde réel
/// (`-64` Overworld, `0` Nether/End), cf. `Heightmap.setHeight` :
/// la valeur brute vaut `hauteur - min_build_height`.
fn parse_heightmap(tag: Option<&Tag>, min_build_y: i32) -> Option<[i32; HEIGHTMAP_VALUES]> {
    let Tag::LongArray(longs) = tag? else {
        return None;
    };
    let raw = unpack_longs(longs, 9, HEIGHTMAP_VALUES);
    let mut out = [0i32; HEIGHTMAP_VALUES];
    for (slot, value) in out.iter_mut().zip(raw) {
        // Valeur brute = hauteur - min_build_height.
        *slot = i32::from(value) + min_build_y;
    }
    Some(out)
}

/// Décode les quatre heightmaps connus du chunk. Les clés absentes ou
/// malformées restent `None`.
pub fn parse_heightmaps(data: &JavaChunkData) -> JavaHeightmaps {
    let heightmaps = data.heightmaps.as_ref();
    let min_y = data.min_build_y();
    JavaHeightmaps {
        world_surface: parse_heightmap(heightmaps.and_then(|h| h.get("WORLD_SURFACE")), min_y),
        ocean_floor: parse_heightmap(heightmaps.and_then(|h| h.get("OCEAN_FLOOR")), min_y),
        motion_blocking: parse_heightmap(heightmaps.and_then(|h| h.get("MOTION_BLOCKING")), min_y),
        motion_blocking_no_leaves: parse_heightmap(
            heightmaps.and_then(|h| h.get("MOTION_BLOCKING_NO_LEAVES")),
            min_y,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::PathBuf;

    use mc_anvil::region::{region_path, RegionFile};

    use crate::world::java_chunk::{JavaChunkData, JavaChunkSource};

    fn corpus_dir() -> Option<PathBuf> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_worlds")
            .join("Minecraft_Rust");
        if dir.join("level.dat").is_file() {
            Some(dir)
        } else {
            None
        }
    }

    /// Charge le chunk (0,0) du corpus.
    fn chunk_0_0(dir: &std::path::Path) -> Option<JavaChunkData> {
        let path = region_path(&dir.join("region"), 0, 0);
        let region = RegionFile::open(&path).ok()?;
        let record = region.read_chunk(0, 0).ok()??;
        Some(JavaChunkData::from_root(
            &record.nbt.tag,
            JavaChunkSource::default(),
        ))
    }

    #[test]
    fn corpus_chunk_biomes_cover_24_sections() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let data = chunk_0_0(&dir).expect("chunk (0,0)");
        let sections = parse_biomes(&data);

        assert_eq!(sections.len(), 24, "24 sections de biomes (-4..19)");
        let ys: Vec<i32> = sections.iter().map(|s| s.section_y).collect();
        assert_eq!(ys.first(), Some(&-4));
        assert_eq!(ys.last(), Some(&19));
        assert_eq!(ys, (-4..=19).collect::<Vec<_>>());
        for section in &sections {
            assert_eq!(section.values.len(), BIOME_SECTION_VALUES);
            assert!(!section.palette.is_empty(), "palette de section non vide");
            for &value in &section.values {
                assert!(
                    usize::from(value) < section.palette.len(),
                    "indice de palette valide ({} / {})",
                    value,
                    section.palette.len()
                );
            }
        }
    }

    #[test]
    fn corpus_chunk_has_cold_or_frozen_ocean() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let data = chunk_0_0(&dir).expect("chunk (0,0)");
        let sections = parse_biomes(&data);
        let biomes: Vec<&str> = sections
            .iter()
            .flat_map(|s| s.palette.iter().map(String::as_str))
            .collect();
        assert!(
            biomes
                .iter()
                .any(|b| *b == "minecraft:frozen_ocean" || *b == "minecraft:cold_ocean"),
            "frozen_ocean ou cold_ocean attendu, palettes : {biomes:?}"
        );
    }

    #[test]
    fn corpus_chunk_heightmaps_are_decoded() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let data = chunk_0_0(&dir).expect("chunk (0,0)");
        let heightmaps = parse_heightmaps(&data);

        let maps = [
            ("WORLD_SURFACE", heightmaps.world_surface),
            ("OCEAN_FLOOR", heightmaps.ocean_floor),
            ("MOTION_BLOCKING", heightmaps.motion_blocking),
            (
                "MOTION_BLOCKING_NO_LEAVES",
                heightmaps.motion_blocking_no_leaves,
            ),
        ];
        for (name, map) in maps {
            let map = map.unwrap_or_else(|| panic!("heightmap {name} décodé"));
            assert_eq!(map.len(), HEIGHTMAP_VALUES);
            for value in map {
                assert!(
                    (MIN_BUILD_HEIGHT..=319).contains(&value),
                    "{name} hors plage monde : {value}"
                );
            }
        }
    }

    #[test]
    fn invalid_or_empty_data_does_not_panic() {
        let empty = JavaChunkData::default();
        assert!(parse_biomes(&empty).is_empty());
        let heightmaps = parse_heightmaps(&empty);
        assert_eq!(heightmaps, JavaHeightmaps::default());

        let malformed = JavaChunkData {
            biomes_raw: vec![
                // Palette absente.
                Tag::Compound(vec![]),
                // Palette d'un seul élément, sans `data`.
                Tag::Compound(vec![(
                    "palette".to_string(),
                    Tag::List {
                        elem_type: 8,
                        items: vec![Tag::String("minecraft:plains".into())],
                    },
                )]),
                // LongArray trop court / type inattendu.
                Tag::Compound(vec![
                    (
                        "palette".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![
                                Tag::String("minecraft:plains".into()),
                                Tag::String("minecraft:desert".into()),
                                Tag::String("minecraft:ocean".into()),
                            ],
                        },
                    ),
                    ("data".to_string(), Tag::IntArray(vec![1, 2, 3])),
                ]),
            ],
            heightmaps: Some(Tag::Compound(vec![
                ("WORLD_SURFACE".to_string(), Tag::Int(7)),
                ("OCEAN_FLOOR".to_string(), Tag::LongArray(vec![])),
            ])),
            ..JavaChunkData::default()
        };

        let sections = parse_biomes(&malformed);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].section_y, -4);
        assert!(sections[0].palette.is_empty());
        assert_eq!(sections[0].values, vec![0u16; BIOME_SECTION_VALUES]);
        assert_eq!(sections[1].values, vec![0u16; BIOME_SECTION_VALUES]);
        assert_eq!(sections[2].values, vec![0u16; BIOME_SECTION_VALUES]);

        let heightmaps = parse_heightmaps(&malformed);
        assert!(heightmaps.world_surface.is_none());
        // Un LongArray vide est bien formé : 256 zéros, soit Y=-64.
        assert_eq!(
            heightmaps.ocean_floor,
            Some([MIN_BUILD_HEIGHT; HEIGHTMAP_VALUES])
        );
        assert!(heightmaps.motion_blocking.is_none());
        assert!(heightmaps.motion_blocking_no_leaves.is_none());
    }

    /// `sections[].Y` réel prioritaire ; repli `i - 4` sans `Y`.
    #[test]
    fn parse_from_sections_prefere_le_y_reel() {
        let biomes = || {
            Tag::Compound(vec![(
                "palette".to_string(),
                Tag::List {
                    elem_type: 8,
                    items: vec![Tag::String("minecraft:nether_wastes".into())],
                },
            )])
        };
        let sections = vec![
            Tag::Compound(vec![
                ("Y".to_string(), Tag::Int(7)),
                ("biomes".to_string(), biomes()),
            ]),
            // Données anciennes : pas de `Y`, repli index - 4.
            Tag::Compound(vec![("biomes".to_string(), biomes())]),
            // Section sans biomes : absente de la sortie.
            Tag::Compound(vec![("Y".to_string(), Tag::Int(9))]),
        ];
        let parsed = parse_biomes_from_sections(&sections);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].section_y, 7);
        assert_eq!(parsed[1].section_y, -3);
        assert_eq!(
            parsed[0].palette,
            vec!["minecraft:nether_wastes".to_string()]
        );
    }

    /// `parse_biomes` déduit la base de la hauteur Vanilla : 24 sections
    /// (Overworld) → -4, 16 sections (Nether/End) → 0.
    #[test]
    fn parse_biomes_deduit_la_base_de_la_taille() {
        let empty = || {
            Tag::Compound(vec![(
                "palette".to_string(),
                Tag::List {
                    elem_type: 8,
                    items: vec![Tag::String("minecraft:plains".into())],
                },
            )])
        };
        let data = |n: usize| JavaChunkData {
            biomes_raw: (0..n).map(|_| empty()).collect(),
            ..JavaChunkData::default()
        };
        let overworld = parse_biomes(&data(24));
        assert_eq!(overworld.first().unwrap().section_y, -4);
        assert_eq!(overworld.last().unwrap().section_y, 19);
        let nether = parse_biomes(&data(16));
        assert_eq!(nether.first().unwrap().section_y, 0);
        assert_eq!(nether.last().unwrap().section_y, 15);
    }

    /// Le `Y` réel conservé par `JavaChunkData` prime sur l'heuristique de
    /// taille (dimension custom, hauteur non Vanilla).
    #[test]
    fn parse_biomes_prefere_le_y_conserve() {
        let biomes = || {
            Tag::Compound(vec![(
                "palette".to_string(),
                Tag::List {
                    elem_type: 8,
                    items: vec![Tag::String("minecraft:desert".into())],
                },
            )])
        };
        let data = JavaChunkData {
            biomes_raw: vec![biomes(), biomes()],
            biome_section_y: vec![8, 9],
            ..JavaChunkData::default()
        };
        let parsed = parse_biomes(&data);
        assert_eq!(
            parsed.iter().map(|s| s.section_y).collect::<Vec<_>>(),
            vec![8, 9]
        );
    }

    /// Heightmaps : la valeur brute est relative au bas du monde réel de la
    /// dimension, pas toujours -64 (Nether/End : 0).
    #[test]
    fn heightmaps_utilisent_le_bas_du_monde_des_sections() {
        // 16 sections Y 0..15 → min_build_height = 0 (Nether/End).
        let sections: Vec<Tag> = (0..16)
            .map(|y| {
                Tag::Compound(vec![
                    ("Y".to_string(), Tag::Int(y)),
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
                ])
            })
            .collect();
        // WORLD_SURFACE = 1 pour toutes les colonnes (Y monde 1).
        let mut longs = vec![0i64; 37];
        for value in &mut longs {
            for i in 0..7 {
                *value |= 1i64 << (i * 9);
            }
        }
        let data = JavaChunkData::from_root(
            &Tag::Compound(vec![
                (
                    "sections".to_string(),
                    Tag::List {
                        elem_type: 10,
                        items: sections,
                    },
                ),
                (
                    "Heightmaps".to_string(),
                    Tag::Compound(vec![("WORLD_SURFACE".to_string(), Tag::LongArray(longs))]),
                ),
            ]),
            JavaChunkSource::default(),
        );
        let maps = parse_heightmaps(&data);
        assert_eq!(maps.world_surface.unwrap()[0], 1);
        assert_eq!(maps.world_surface.unwrap()[255], 1);
    }

    #[test]
    fn unpack_longs_is_non_spanning() {
        // 5 bits : 12 valeurs par long ; valeurs 1, 2, 3 dans les 3 premiers
        // créneaux, le reste à zéro.
        let longs = [1 | (2 << 5) | (3 << 10)];
        let values = unpack_longs(&longs, 5, 16);
        assert_eq!(&values[..4], &[1, 2, 3, 0]);
        assert_eq!(values.len(), 16);

        // 9 bits : 7 valeurs par long, la 8e vient du long suivant.
        let longs = [
            0x1FF
                | (0x1FF << 9)
                | (0x1FF << 18)
                | (0x1FF << 27)
                | (0x1FF << 36)
                | (0x1FF << 45)
                | (0x1FF << 54),
            5,
        ];
        let values = unpack_longs(&longs, 9, 8);
        assert_eq!(values, vec![511, 511, 511, 511, 511, 511, 511, 5]);
    }
}
