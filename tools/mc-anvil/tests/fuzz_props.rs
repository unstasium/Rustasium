//! Tests de fuzz/propriété déterministes pour la couche NBT/Anvil.
//!
//! Objectif : aucun entrée malformée (monde téléchargé, fichier corrompu,
//! chunk d'un autre joueur) ne doit provoquer de panique ni de corruption
//! silencieuse. Tous les tests sont déterministes (PRNG SplitMix64 local) et
//! n'utilisent pas de corpus externe.
//!
//! Ce que l'on couvre :
//! - aller-retour NBT complet (tous les tags, y compris listes vides de type
//!   inconnu), valeurs flottantes comparées bit à bit (NaN/-0.0) ;
//! - aller-retour région Anvil avec sections/palettes/data, timestamps,
//!   slots vides, doublons et enregistrements qui se chevauchent ;
//! - entrées tronquées / longueurs aberrantes / types inconnus : `Err` ;
//! - palettes invalides côté `chunk` : `None`/`Err`, jamais de panique.
//!
//! Les cas « tolérés » (racine End, octets de remplissage après la racine,
//! slot de région vide) sont documentés explicitement dans les assertions.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use mc_anvil::chunk::{self, Chunk};
use mc_anvil::nbt::{self, Root, Tag};
use mc_anvil::region::{self, ChunkRecord, RegionFile};

// ─────────────────────────────────────────────────────────────── PRNG local

/// SplitMix64 : petit, déterministe, aucune dépendance.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        assert!(n > 0);
        (self.next_u64() % n as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

// ─────────────────────────────────────────────────────────────── temp dirs

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "mc-anvil-fuzz-{}-{seq}-{label}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("création du dossier temporaire");
        Self { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.path).ok();
    }
}

// ─────────────────────────────────────────────── génération de tags aléatoires

fn gen_string(rng: &mut Rng, max_chars: usize) -> String {
    const CHARS: &[char] = &[
        'a', 'Z', '0', ' ', '-', '_', '.', 'é', '✓', '🦀', '\0', '\n', '"',
    ];
    let n = rng.below(max_chars + 1);
    (0..n)
        .map(|_| CHARS[rng.below(CHARS.len())])
        .collect::<String>()
}

fn gen_bytes(rng: &mut Rng, max: usize) -> Vec<u8> {
    let n = rng.below(max + 1);
    (0..n).map(|_| rng.next_u64() as u8).collect()
}

fn gen_ints(rng: &mut Rng, max: usize) -> Vec<i32> {
    let n = rng.below(max + 1);
    (0..n).map(|_| rng.next_u64() as i32).collect()
}

fn gen_longs(rng: &mut Rng, max: usize) -> Vec<i64> {
    let n = rng.below(max + 1);
    (0..n).map(|_| rng.next_u64() as i64).collect()
}

fn gen_list(rng: &mut Rng, depth: usize) -> Tag {
    // Liste vide : conserve le type d'élément, y compris Type 0 (End) et les
    // types inconnus (13+) que Java peut rencontrer dans des fichiers moddés.
    if depth == 0 || rng.chance(18) {
        return Tag::List {
            elem_type: rng.below(14) as u8,
            items: Vec::new(),
        };
    }
    let elem_type = 1 + rng.below(12) as u8;
    let n = rng.below(4);
    Tag::List {
        elem_type,
        items: (0..n)
            .map(|_| gen_tag_of_type(rng, elem_type, depth - 1))
            .collect(),
    }
}

fn gen_compound(rng: &mut Rng, depth: usize) -> Tag {
    let n = rng.below(5);
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        // Le suffixe évite les clés dupliquées ; l'ordre et les doublons sont
        // testés séparément.
        let key = format!("{}_{i}", gen_string(rng, 6));
        entries.push((key, gen_tag(rng, depth - 1)));
    }
    Tag::Compound(entries)
}

fn gen_tag_of_type(rng: &mut Rng, type_id: u8, depth: usize) -> Tag {
    match type_id {
        1 => Tag::Byte(rng.next_u64() as i8),
        2 => Tag::Short(rng.next_u64() as i16),
        3 => Tag::Int(rng.next_u64() as i32),
        4 => Tag::Long(rng.next_u64() as i64),
        // Bits aléatoires : couvre NaN, infinis, -0.0 et dénormaux. L'aller-
        // retour doit préserver les bits exacts.
        5 => Tag::Float(f32::from_bits(rng.next_u64() as u32)),
        6 => Tag::Double(f64::from_bits(rng.next_u64())),
        7 => Tag::ByteArray(gen_bytes(rng, 8)),
        8 => Tag::String(gen_string(rng, 12)),
        9 => gen_list(rng, depth),
        10 => gen_compound(rng, depth),
        11 => Tag::IntArray(gen_ints(rng, 8)),
        12 => Tag::LongArray(gen_longs(rng, 8)),
        other => panic!("type de tag non généré : {other}"),
    }
}

fn gen_tag(rng: &mut Rng, depth: usize) -> Tag {
    if depth == 0 {
        // Feuilles uniquement (les tableaux et chaînes sont des feuilles).
        const LEAVES: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 11, 12];
        let type_id = LEAVES[rng.below(LEAVES.len())];
        gen_tag_of_type(rng, type_id, 0)
    } else {
        let type_id = 1 + rng.below(12) as u8;
        gen_tag_of_type(rng, type_id, depth)
    }
}

fn gen_root(rng: &mut Rng) -> Root {
    Root {
        name: gen_string(rng, 10),
        tag: gen_tag(rng, 4),
    }
}

// ─────────────────────────────────────────────── égalité sémantique NBT

fn tag_sem_eq(a: &Tag, b: &Tag) -> bool {
    match (a, b) {
        // Comparaison bit à bit volontaire : NaN doit rester identique et les
        // zéros signés ne doivent pas être confondus.
        (Tag::Float(x), Tag::Float(y)) => x.to_bits() == y.to_bits(),
        (Tag::Double(x), Tag::Double(y)) => x.to_bits() == y.to_bits(),
        (Tag::End, Tag::End) => true,
        (Tag::Byte(x), Tag::Byte(y)) => x == y,
        (Tag::Short(x), Tag::Short(y)) => x == y,
        (Tag::Int(x), Tag::Int(y)) => x == y,
        (Tag::Long(x), Tag::Long(y)) => x == y,
        (Tag::ByteArray(x), Tag::ByteArray(y)) => x == y,
        (Tag::String(x), Tag::String(y)) => x == y,
        (Tag::IntArray(x), Tag::IntArray(y)) => x == y,
        (Tag::LongArray(x), Tag::LongArray(y)) => x == y,
        (
            Tag::List {
                elem_type: ea,
                items: ia,
            },
            Tag::List {
                elem_type: eb,
                items: ib,
            },
        ) => ea == eb && ia.len() == ib.len() && ia.iter().zip(ib).all(|(x, y)| tag_sem_eq(x, y)),
        (Tag::Compound(ea), Tag::Compound(eb)) => {
            ea.len() == eb.len()
                && ea
                    .iter()
                    .zip(eb)
                    .all(|((ka, va), (kb, vb))| ka == kb && tag_sem_eq(va, vb))
        }
        _ => false,
    }
}

fn assert_root_eq(expected: &Root, actual: &Root, context: &str) {
    assert_eq!(expected.name, actual.name, "{context}: nom de racine");
    assert!(
        tag_sem_eq(&expected.tag, &actual.tag),
        "{context}: tag différent\nexpected = {expected:?}\nactual   = {actual:?}"
    );
}

// ─────────────────────────────────────────────── helpers NBT malformé

fn raw_root(type_id: u8, name: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![type_id];
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(payload);
    out
}

fn be_i32(v: i32) -> [u8; 4] {
    v.to_be_bytes()
}

// ─────────────────────────────────────────────── génération de chunks

fn gen_block_name(rng: &mut Rng) -> String {
    const NAMES: &[&str] = &[
        "minecraft:air",
        "minecraft:stone",
        "minecraft:dirt",
        "minecraft:oak_stairs",
        "minecraft:water",
        "mod:custom_block",
    ];
    NAMES[rng.below(NAMES.len())].to_string()
}

fn gen_chunk_root(rng: &mut Rng, local_x: usize, local_z: usize) -> Root {
    let mut entries = vec![
        ("xPos".to_string(), Tag::Int(local_x as i32)),
        ("zPos".to_string(), Tag::Int(local_z as i32)),
        ("DataVersion".to_string(), Tag::Int(3465)),
        (
            "Status".to_string(),
            Tag::String("minecraft:full".to_string()),
        ),
    ];

    let section_count = rng.below(5);
    let mut sections = Vec::with_capacity(section_count);
    for _ in 0..section_count {
        let y = rng.below(24) as i32 - 4; // -4..=19
        let palette_len = 1 + rng.below(6);
        let mut palette = Vec::with_capacity(palette_len);
        for p in 0..palette_len {
            let name = if p == 0 {
                "minecraft:air".to_string()
            } else {
                gen_block_name(rng)
            };
            let mut entry = vec![("Name".to_string(), Tag::String(name))];
            if rng.chance(25) {
                entry.push((
                    "Properties".to_string(),
                    Tag::Compound(vec![
                        ("facing".to_string(), Tag::String("north".to_string())),
                        (
                            "half".to_string(),
                            Tag::String(if rng.chance(50) {
                                "bottom".to_string()
                            } else {
                                "top".to_string()
                            }),
                        ),
                    ]),
                ));
            }
            palette.push(Tag::Compound(entry));
        }

        let bits = chunk::bits_for(palette_len);
        let indices: Vec<u16> = (0..4096).map(|_| rng.below(palette_len) as u16).collect();
        let mut block_states = vec![(
            "palette".to_string(),
            Tag::List {
                elem_type: 10,
                items: palette,
            },
        )];
        if palette_len > 1 {
            block_states.push((
                "data".to_string(),
                Tag::LongArray(chunk::pack(&indices, bits)),
            ));
        }

        let mut section = vec![
            ("Y".to_string(), Tag::Byte(y as i8)),
            ("block_states".to_string(), Tag::Compound(block_states)),
        ];
        if rng.chance(50) {
            section.push((
                "biomes".to_string(),
                Tag::Compound(vec![(
                    "palette".to_string(),
                    Tag::List {
                        elem_type: 8,
                        items: vec![Tag::String("minecraft:plains".to_string())],
                    },
                )]),
            ));
        }
        if rng.chance(20) {
            section.push(("SkyLight".to_string(), Tag::ByteArray(vec![0xAB; 512])));
        }
        sections.push(Tag::Compound(section));
    }
    entries.push((
        "sections".to_string(),
        Tag::List {
            elem_type: 10,
            items: sections,
        },
    ));

    if rng.chance(40) {
        let n = rng.below(3);
        let items = (0..n)
            .map(|i| {
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:chest".to_string())),
                    ("x".to_string(), Tag::Int(i as i32)),
                    ("y".to_string(), Tag::Int(64)),
                    ("z".to_string(), Tag::Int(0)),
                ])
            })
            .collect();
        entries.push((
            "block_entities".to_string(),
            Tag::List {
                elem_type: 10,
                items,
            },
        ));
    }
    if rng.chance(30) {
        entries.push((
            "Heightmaps".to_string(),
            Tag::Compound(vec![(
                "MOTION_BLOCKING".to_string(),
                Tag::LongArray(gen_longs(rng, 4)),
            )]),
        ));
    }
    if rng.chance(20) {
        // Champ inconnu, liste vide de type inconnu : doit être préservé.
        entries.push((
            "mc_anvil:unknown".to_string(),
            Tag::List {
                elem_type: 13,
                items: Vec::new(),
            },
        ));
    }

    Root::new(Tag::Compound(entries))
}

fn gen_record(rng: &mut Rng, local_x: usize, local_z: usize) -> ChunkRecord {
    let timestamp = match rng.below(4) {
        0 => 0,
        1 => u32::MAX,
        _ => rng.next_u64() as u32,
    };
    ChunkRecord {
        local_x,
        local_z,
        timestamp,
        nbt: gen_chunk_root(rng, local_x, local_z),
    }
}

fn unique_coords(rng: &mut Rng, count: usize) -> Vec<(usize, usize)> {
    let mut used = [false; 1024];
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let x = rng.below(32);
        let z = rng.below(32);
        if !used[z * 32 + x] {
            used[z * 32 + x] = true;
            out.push((x, z));
        }
    }
    out
}

// ─────────────────────────────────────────────── helpers région bas niveau

fn set_location(data: &mut [u8], idx: usize, offset: usize, sectors: usize) {
    let p = idx * 4;
    data[p] = ((offset >> 16) & 0xFF) as u8;
    data[p + 1] = ((offset >> 8) & 0xFF) as u8;
    data[p + 2] = (offset & 0xFF) as u8;
    data[p + 3] = sectors as u8;
}

fn set_timestamp(data: &mut [u8], idx: usize, timestamp: u32) {
    let p = 4096 + idx * 4;
    data[p..p + 4].copy_from_slice(&timestamp.to_be_bytes());
}

fn region_with_header(entries: &[(usize, usize, usize, u32)], body: &[u8]) -> Vec<u8> {
    let mut data = vec![0u8; 8192];
    for &(idx, offset, sectors, timestamp) in entries {
        set_location(&mut data, idx, offset, sectors);
        set_timestamp(&mut data, idx, timestamp);
    }
    data.extend_from_slice(body);
    data
}

fn write_bytes(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).expect("écriture du fichier de test");
}

// ═══════════════════════════════════════════════════════ propriétés NBT

#[test]
fn nbt_random_trees_roundtrip_semantically() {
    let mut rng = Rng::new(0xC0FF_EE_1234_5678);
    for case in 0..400 {
        let root = gen_root(&mut rng);

        let raw = nbt::write(&root);
        let back = nbt::parse(&raw)
            .unwrap_or_else(|e| panic!("cas {case}: parse a échoué: {e}\nroot = {root:?}"));
        assert_root_eq(&root, &back, &format!("cas {case} (brut)"));

        // L'encodage doit être idempotent (pas de dérive d'ordre/type).
        assert_eq!(
            nbt::write(&back),
            raw,
            "cas {case}: encodage non idempotent"
        );

        let gz = nbt::write_gzip(&root).expect("compression gzip");
        let gz_back =
            nbt::read_gzip(&gz).unwrap_or_else(|e| panic!("cas {case}: read_gzip a échoué: {e}"));
        assert_root_eq(&root, &gz_back, &format!("cas {case} (gzip)"));
    }
}

#[test]
fn nbt_unknown_and_edge_tags_roundtrip() {
    // Liste vide de type End et de type inconnu : Java tolère, le lecteur doit
    // préserver le type pour ne pas « reconstruire » le fichier autrement.
    for elem_type in [0u8, 1, 9, 10, 12, 13, 200, 255] {
        let root = Root::new(Tag::Compound(vec![
            (
                "empty".to_string(),
                Tag::List {
                    elem_type,
                    items: Vec::new(),
                },
            ),
            ("duplicate".to_string(), Tag::Int(1)),
            ("duplicate".to_string(), Tag::String("second".to_string())),
            (
                "unicode/🦀".to_string(),
                Tag::String("héllo\0monde".to_string()),
            ),
            ("nan".to_string(), Tag::Float(f32::from_bits(0x7FC0_1234))),
            (
                "neg_zero".to_string(),
                Tag::Double(f64::from_bits(0x8000_0000_0000_0000)),
            ),
        ]));
        let back = nbt::parse(&nbt::write(&root)).unwrap();
        assert_root_eq(&root, &back, &format!("elem_type {elem_type}"));
    }
}

#[test]
fn nbt_truncation_and_padding() {
    let mut rng = Rng::new(0xDEAD_BEEF_CAFE);
    for case in 0..25 {
        let root = gen_root(&mut rng);
        let bytes = nbt::write(&root);

        // Toute troncature stricte doit être une erreur, sans panique.
        for cut in 0..bytes.len() {
            let res = nbt::parse(&bytes[..cut]);
            assert!(
                res.is_err(),
                "cas {case}, coupe {cut}/{}: parse a accepté un préfixe incomplet: {res:?}",
                bytes.len()
            );
        }

        // Octets de remplissage après la racine : tolérés par Java et par ce
        // lecteur. On vérifie qu'ils ne changent pas l'arbre lu.
        let mut padded = bytes.clone();
        padded.extend_from_slice(&[0xFF, 0x00, 0x13, 0x37]);
        let back =
            nbt::parse(&padded).unwrap_or_else(|e| panic!("cas {case}: remplissage rejeté: {e}"));
        assert_root_eq(&root, &back, &format!("cas {case} (remplissage)"));
    }

    // Racine End : cas dégénéré explicitement préservé, même avec du bruit.
    assert_eq!(nbt::parse(&[0]).unwrap(), Root::new(Tag::End));
    assert_eq!(nbt::parse(&[0, 1, 2, 3]).unwrap(), Root::new(Tag::End));
}

#[test]
fn nbt_malformed_inputs_are_errors_not_panics() {
    // Chaque cas est construit à la main pour rester borné en mémoire.
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("vide", Vec::new()),
        ("racine byte sans payload", vec![1, 0, 0]),
        ("racine inconnue 13", raw_root(13, "", &[])),
        ("racine inconnue 255", raw_root(255, "", &[])),
        ("longueur ByteArray négative", raw_root(7, "", &be_i32(-1))),
        ("longueur IntArray négative", raw_root(11, "", &be_i32(-1))),
        ("longueur LongArray négative", raw_root(12, "", &be_i32(-1))),
        (
            "longueur List négative",
            raw_root(9, "", &[3, 0xFF, 0xFF, 0xFF, 0xFF]),
        ),
        (
            "List de End avec éléments",
            raw_root(9, "", &[0, 0, 0, 0, 1]),
        ),
        // Très grande longueur > fichier. ByteArray ne préalloue pas : cas sûr.
        (
            "longueur ByteArray i32::MAX",
            raw_root(7, "", &be_i32(i32::MAX)),
        ),
        (
            "chaîne u16::MAX sans octets",
            raw_root(8, "", &[0xFF, 0xFF]),
        ),
        (
            "chaîne UTF-8 invalide",
            raw_root(8, "", &[0, 2, 0xFF, 0xFE]),
        ),
        (
            "compound avec type d'entrée inconnu",
            raw_root(10, "", &[13, 0, 0]),
        ),
        (
            "compound sans terminateur",
            raw_root(10, "", &[3, 0, 1, b'x', 0, 0, 0, 1]),
        ),
        // Longueurs « grandes » mais bornées : le parseur doit s'arrêter sur
        // l'absence d'octets, pas allouer/paniquer.
        (
            "List 200k éléments absents",
            raw_root(9, "", &[1, 0, 3, 0x0D, 0x40]),
        ),
        (
            "IntArray 200k éléments absents",
            raw_root(11, "", &be_i32(200_000)),
        ),
        (
            "LongArray 200k éléments absents",
            raw_root(12, "", &be_i32(200_000)),
        ),
    ];

    for (name, bytes) in cases {
        let res = nbt::parse(&bytes);
        assert!(
            res.is_err(),
            "cas « {name} » : entrée malformée acceptée ou panique attendue évitée : {res:?}"
        );
    }

    // Gzip vide / tronqué / aléatoire : erreur, sans panique.
    assert!(nbt::read_gzip(&[]).is_err());
    let root = Root::new(Tag::Compound(vec![("x".to_string(), Tag::Int(1))]));
    let gz = nbt::write_gzip(&root).unwrap();
    for cut in [1, 2, 3, 5, gz.len() / 2, gz.len() - 1] {
        let res = nbt::read_gzip(&gz[..cut]);
        assert!(
            res.is_err(),
            "gzip tronqué à {cut}/{} accepté: {res:?}",
            gz.len()
        );
    }
    let mut rng = Rng::new(0x5EED);
    for _ in 0..128 {
        let n = rng.below(65);
        let random: Vec<u8> = (0..n).map(|_| rng.next_u64() as u8).collect();
        let res = nbt::read_gzip(&random);
        assert!(
            res.is_err(),
            "octets aléatoires acceptés comme gzip+NBT: {random:?} -> {res:?}"
        );
    }
}

// ═══════════════════════════════════════════════════════ propriétés région

#[test]
fn region_random_chunks_roundtrip_and_rewrite_is_byte_identical() {
    let dir = TempDir::new("region-random");
    let mut rng = Rng::new(0xA11C_E5_2024);
    let mut total_chunks = 0usize;

    for case in 0..40 {
        let count = rng.below(7); // 0..=6 chunks, parfois région vide
        let coords = unique_coords(&mut rng, count);
        let records: Vec<ChunkRecord> = coords
            .iter()
            .map(|&(x, z)| gen_record(&mut rng, x, z))
            .collect();
        total_chunks += records.len();

        let path = dir.file(&format!("r.{case}.0.mca"));
        region::write_region(&path, &records).expect("écriture région");
        let rf = RegionFile::open(&path).expect("ouverture région");
        assert_eq!(rf.region_coords(), Some((case as i32, 0)));
        assert_eq!(rf.chunk_count(), records.len(), "cas {case}");

        let back = rf.read_all().expect("lecture de tous les chunks");
        assert_eq!(back.len(), records.len(), "cas {case}: nombre de chunks");
        for expected in &records {
            let got = back
                .iter()
                .find(|r| r.local_x == expected.local_x && r.local_z == expected.local_z)
                .unwrap_or_else(|| {
                    panic!(
                        "cas {case}: chunk ({},{}) manquant",
                        expected.local_x, expected.local_z
                    )
                });
            assert_eq!(got.timestamp, expected.timestamp, "cas {case}: timestamp");
            assert_root_eq(
                &expected.nbt,
                &got.nbt,
                &format!(
                    "cas {case}: chunk ({},{})",
                    expected.local_x, expected.local_z
                ),
            );

            // read_raw + parse direct : même arbre.
            let raw = rf
                .read_raw(expected.local_x, expected.local_z)
                .expect("read_raw")
                .expect("chunk présent");
            let parsed = nbt::parse(&raw).expect("NBT du chunk");
            assert_root_eq(&expected.nbt, &parsed, &format!("cas {case}: read_raw"));
        }

        // write -> read -> write : octets strictement identiques (offsets,
        // timestamps, ordre et zlib déterministes).
        let path2 = dir.file(&format!("r.{case}.1.mca"));
        region::write_region(&path2, &back).expect("réécriture région");
        assert_eq!(
            fs::read(&path).unwrap(),
            fs::read(&path2).unwrap(),
            "cas {case}: réécriture non déterministe"
        );
    }

    assert!(total_chunks > 50, "couverture insuffisante: {total_chunks}");
}

#[test]
fn region_edge_cases_empty_slots_timestamps_and_overlap() {
    let dir = TempDir::new("region-edge");

    // Région vide : exactement 8192 octets, aucune entrée.
    let empty_path = dir.file("r.0.0.mca");
    region::write_region(&empty_path, &[]).unwrap();
    assert_eq!(fs::metadata(&empty_path).unwrap().len(), 8192);
    let rf = RegionFile::open(&empty_path).unwrap();
    assert_eq!(rf.chunk_count(), 0);
    assert!(rf.read_all().unwrap().is_empty());
    for (x, z) in [(0, 0), (31, 31), (5, 7)] {
        assert!(rf.read_raw(x, z).unwrap().is_none(), "slot ({x},{z})");
        assert_eq!(rf.timestamp(x, z), 0);
    }
    // Coordonnées hors région : pas de panique. Selon l'implémentation, erreur
    // explicite ou slot aliasé (documenté comme toléré ici).
    let out_of_range = rf.read_raw(32, 0);
    assert!(
        out_of_range.is_err() || out_of_range.unwrap().is_none(),
        "read_raw(32,0) doit être une erreur ou un slot vide"
    );

    // Fichiers trop courts : Erreur d'ouverture (0 octet inclus).
    for len in [0usize, 1, 4095, 8191] {
        let p = dir.file(&format!("short-{len}.mca"));
        write_bytes(&p, &vec![0u8; len]);
        assert!(RegionFile::open(&p).is_err(), "{len} octets acceptés");
    }

    // Timestamps aux bornes + slots vides au milieu.
    let records = vec![
        ChunkRecord {
            local_x: 0,
            local_z: 0,
            timestamp: 0,
            nbt: gen_chunk_root(&mut Rng::new(1), 0, 0),
        },
        ChunkRecord {
            local_x: 31,
            local_z: 31,
            timestamp: u32::MAX,
            nbt: gen_chunk_root(&mut Rng::new(2), 31, 31),
        },
    ];
    let ts_path = dir.file("r.1.1.mca");
    region::write_region(&ts_path, &records).unwrap();
    let rf = RegionFile::open(&ts_path).unwrap();
    assert_eq!(rf.chunk_count(), 2);
    assert_eq!(rf.timestamp(0, 0), 0);
    assert_eq!(rf.timestamp(31, 31), u32::MAX);
    assert!(rf.read_raw(15, 15).unwrap().is_none());

    // Doublons : l'écriture accepte, l'en-tête ne garde qu'une entrée et la
    // dernière valeur écrite gagne (résultat documenté, pas de corruption des
    // autres chunks). Aucune panique.
    let a = ChunkRecord {
        local_x: 3,
        local_z: 4,
        timestamp: 10,
        nbt: gen_chunk_root(&mut Rng::new(3), 3, 4),
    };
    let b = ChunkRecord {
        local_x: 3,
        local_z: 4,
        timestamp: 20,
        nbt: gen_chunk_root(&mut Rng::new(4), 3, 4),
    };
    let dup_path = dir.file("r.2.2.mca");
    region::write_region(&dup_path, &[a, b.clone()]).unwrap();
    let rf = RegionFile::open(&dup_path).unwrap();
    assert_eq!(rf.chunk_count(), 1);
    let all = rf.read_all().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].timestamp, 20);
    assert_root_eq(&b.nbt, &all[0].nbt, "doublon : dernière valeur");

    // Chevauchement manuel : deux entrées d'en-tête pointent vers le même
    // secteur. Les deux lectures doivent réussir sans panique.
    let root = gen_chunk_root(&mut Rng::new(5), 7, 8);
    let compressed = nbt::write_zlib(&root).unwrap();
    let payload_len = 1 + compressed.len();
    let mut body = Vec::new();
    body.extend_from_slice(&(payload_len as u32).to_be_bytes());
    body.push(2); // zlib
    body.extend_from_slice(&compressed);
    // Le root généré peut dépasser un secteur : on complète jusqu'au multiple
    // de 4096 et on annonce le bon nombre de secteurs dans l'en-tête.
    let sectors = (body.len() + 4095) / 4096;
    body.resize(sectors * 4096, 0);

    let overlap = region_with_header(&[(0, 2, sectors, 111), (1, 2, sectors, 222)], &body);
    let overlap_path = dir.file("r.3.3.mca");
    write_bytes(&overlap_path, &overlap);
    let rf = RegionFile::open(&overlap_path).unwrap();
    assert_eq!(rf.chunk_count(), 2);
    let raw0 = rf.read_raw(0, 0).unwrap().unwrap();
    let raw1 = rf.read_raw(1, 0).unwrap().unwrap();
    assert_eq!(raw0, raw1);
    let c0 = rf.read_chunk(0, 0).unwrap().unwrap();
    let c1 = rf.read_chunk(1, 0).unwrap().unwrap();
    assert_root_eq(&root, &c0.nbt, "chevauchement 0");
    assert_root_eq(&root, &c1.nbt, "chevauchement 1");
    assert_eq!(c0.timestamp, 111);
    assert_eq!(c1.timestamp, 222);
    assert_eq!(rf.read_all().unwrap().len(), 2);
}

#[test]
fn region_malformed_files_and_chunks_are_errors() {
    let dir = TempDir::new("region-bad");

    // Offsets/secteurs invalides.
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "offset dans l'en-tête",
            region_with_header(&[(0, 1, 1, 0)], &[]),
        ),
        (
            "offset hors fichier",
            region_with_header(&[(0, 2, 1, 0)], &[]),
        ),
        (
            "offset 24 bits maximal",
            region_with_header(&[(0, 0xFF_FFFF, 1, 0)], &[]),
        ),
        (
            "secteurs nuls (slot toléré vide)",
            region_with_header(&[(0, 2, 0, 0)], &[]),
        ),
    ];
    for (name, bytes) in cases {
        let p = dir.file(&format!("bad-{}.mca", name.replace(' ', "_")));
        write_bytes(&p, &bytes);
        let rf = RegionFile::open(&p).unwrap();
        let res = rf.read_raw(0, 0);
        if name.starts_with("secteurs nuls") {
            assert!(res.unwrap().is_none(), "{name}: slot vide attendu");
        } else {
            assert!(res.is_err(), "{name}: accepté: {res:?}");
        }
    }

    // Payload tronqué / longueur annoncée trop grande.
    let mut body = Vec::new();
    body.extend_from_slice(&100u32.to_be_bytes()); // longueur mensongère
    body.push(2);
    body.extend_from_slice(&[1, 2, 3]);
    let p = dir.file("truncated-payload.mca");
    write_bytes(&p, &region_with_header(&[(0, 2, 1, 0)], &body));
    let rf = RegionFile::open(&p).unwrap();
    assert!(rf.read_raw(0, 0).is_err());

    // Payload zlib réellement tronqué (le fichier s'arrête au milieu).
    let root = gen_chunk_root(&mut Rng::new(6), 0, 0);
    let compressed = nbt::write_zlib(&root).unwrap();
    let payload_len = 1 + compressed.len();
    let mut body = Vec::new();
    body.extend_from_slice(&(payload_len as u32).to_be_bytes());
    body.push(2);
    body.extend_from_slice(&compressed);
    body.truncate(2 + compressed.len() / 2);
    let p = dir.file("truncated-zlib.mca");
    write_bytes(&p, &region_with_header(&[(0, 2, 1, 0)], &body));
    let rf = RegionFile::open(&p).unwrap();
    let res = rf.read_raw(0, 0);
    assert!(res.is_err(), "payload zlib tronqué accepté: {res:?}");
    assert!(rf.read_chunk(0, 0).is_err());

    // Compression inconnue / données corrompues.
    for (name, comp, payload) in [
        ("compression-9", 9u8, &[1u8, 2, 3][..]),
        ("zlib-garbage", 2, &[1u8, 2, 3][..]),
        ("gzip-garbage", 1, &[1u8, 2, 3][..]),
    ] {
        let mut body = Vec::new();
        let len = 1 + payload.len();
        body.extend_from_slice(&(len as u32).to_be_bytes());
        body.push(comp);
        body.extend_from_slice(payload);
        let p = dir.file(&format!("{name}.mca"));
        write_bytes(&p, &region_with_header(&[(0, 2, 1, 0)], &body));
        let rf = RegionFile::open(&p).unwrap();
        assert!(rf.read_raw(0, 0).is_err(), "{name}: accepté");
    }

    // Compression brute (3) avec un NBT valide : supportée.
    let raw = nbt::write(&root);
    let mut body = Vec::new();
    let len = 1 + raw.len();
    body.extend_from_slice(&(len as u32).to_be_bytes());
    body.push(3);
    body.extend_from_slice(&raw);
    let p = dir.file("raw-ok.mca");
    write_bytes(&p, &region_with_header(&[(0, 2, 1, 0)], &body));
    let rf = RegionFile::open(&p).unwrap();
    let got = rf.read_chunk(0, 0).unwrap().unwrap();
    assert_root_eq(&root, &got.nbt, "compression brute");

    // Chunk externe annoncé mais `.mcc` absent : Erreur, pas de panique.
    let mut body = vec![0u8; 8];
    body[..4].copy_from_slice(&(0x8000_0000u32 | 1).to_be_bytes());
    let p = dir.file("r.4.4.mca");
    write_bytes(&p, &region_with_header(&[(0, 2, 1, 0)], &body));
    let rf = RegionFile::open(&p).unwrap();
    assert!(rf.read_raw(0, 0).is_err());

    // Longueur zéro avec octets de compression : slot vide toléré.
    let body = vec![0u8; 8];
    let p = dir.file("zero-length.mca");
    write_bytes(&p, &region_with_header(&[(0, 2, 1, 0)], &body));
    let rf = RegionFile::open(&p).unwrap();
    assert!(rf.read_raw(0, 0).unwrap().is_none());

    // Chunk zlib valide mais NBT invalide : Erreur via read_chunk.
    let bad_nbt = vec![13u8, 0, 0];
    let z = {
        // Flux zlib de `bad_nbt` construit à la main (bloc DEFLATE stocké) :
        // en-tête zlib + LEN/NLEN + données + Adler-32.
        let mut z = vec![
            0x78,
            0x01,
            0x01,
            bad_nbt.len() as u8,
            0x00,
            !(bad_nbt.len() as u8),
            0xFF,
        ];
        z.extend_from_slice(&bad_nbt);
        let mut a = 1u32;
        let mut b = 0u32;
        for &byte in &bad_nbt {
            a = (a + byte as u32) % 65521;
            b = (b + a) % 65521;
        }
        z.extend_from_slice(&((b << 16) | a).to_be_bytes());
        z
    };
    let mut body = Vec::new();
    let len = 1 + z.len();
    body.extend_from_slice(&(len as u32).to_be_bytes());
    body.push(2);
    body.extend_from_slice(&z);
    let p = dir.file("bad-nbt.mca");
    write_bytes(&p, &region_with_header(&[(0, 2, 1, 0)], &body));
    let rf = RegionFile::open(&p).unwrap();
    assert!(rf.read_raw(0, 0).is_ok());
    assert!(rf.read_chunk(0, 0).is_err());

    // Coordonnées invalides à l'écriture : Erreur explicite, aucun fichier
    // partiel (les octets ne sont construits qu'après validation).
    for (x, z) in [(32usize, 0usize), (0, 32), (usize::MAX, 0)] {
        let p = dir.file(&format!("invalid-{x}-{z}.mca"));
        let rec = ChunkRecord {
            local_x: x,
            local_z: z,
            timestamp: 0,
            nbt: Root::new(Tag::End),
        };
        let res = region::write_region(&p, &[rec]);
        assert!(res.is_err(), "coordonnées ({x},{z}) acceptées");
        assert!(!p.exists(), "fichier partiel créé pour ({x},{z})");
    }
}

// ═══════════════════════════════════════════════════════ propriétés chunk

fn section_with(block_states: Option<Tag>) -> Tag {
    let mut entries = vec![("Y".to_string(), Tag::Byte(0))];
    if let Some(bs) = block_states {
        entries.push(("block_states".to_string(), bs));
    }
    Tag::Compound(entries)
}

fn chunk_with_section(section: Tag) -> Chunk {
    Chunk::new(Root::new(Tag::Compound(vec![
        (
            "Status".to_string(),
            Tag::String("minecraft:full".to_string()),
        ),
        (
            "sections".to_string(),
            Tag::List {
                elem_type: 10,
                items: vec![section],
            },
        ),
    ])))
}

fn palette_of(len: usize) -> Tag {
    Tag::List {
        elem_type: 10,
        items: (0..len)
            .map(|i| {
                Tag::Compound(vec![(
                    "Name".to_string(),
                    Tag::String(format!("minecraft:test_{i}")),
                )])
            })
            .collect(),
    }
}

#[test]
fn chunk_pack_decode_property() {
    let mut rng = Rng::new(0xB17_5EED);
    for &palette_len in &[
        1usize, 2, 3, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255, 256, 257,
    ] {
        let bits = chunk::bits_for(palette_len);
        let indices: Vec<u16> = (0..4096).map(|_| rng.below(palette_len) as u16).collect();
        let block_states = Tag::Compound(vec![
            ("palette".to_string(), palette_of(palette_len)),
            (
                "data".to_string(),
                Tag::LongArray(chunk::pack(&indices, bits)),
            ),
        ]);
        let decoded = chunk::decode_indices(&block_states)
            .unwrap_or_else(|e| panic!("palette {palette_len}: {e}"));
        assert_eq!(decoded, indices, "palette {palette_len}, bits {bits}");
    }

    assert_eq!(chunk::bits_for(0), 4);
    assert_eq!(chunk::bits_for(1), 4);
    assert_eq!(chunk::bits_for(16), 4);
    assert_eq!(chunk::bits_for(17), 5);
    assert_eq!(chunk::bits_for(32), 5);
    assert_eq!(chunk::bits_for(33), 6);
}

#[test]
fn chunk_invalid_palettes_and_coordinates_do_not_panic() {
    // Palette vide.
    let empty_palette = Tag::Compound(vec![(
        "palette".to_string(),
        Tag::List {
            elem_type: 10,
            items: Vec::new(),
        },
    )]);
    let mut c = chunk_with_section(section_with(Some(empty_palette.clone())));
    assert!(chunk::decode_indices(&empty_palette).is_err());
    assert!(c.block_name_local(0, 0, 0).is_none());
    assert!(c.set_block_local(0, 0, 0, "minecraft:stone", &[]).is_err());

    // Palette absente / mauvais type.
    for bs in [
        Tag::Compound(vec![]),
        Tag::String("pas un compound".to_string()),
    ] {
        let mut c = chunk_with_section(section_with(Some(bs)));
        assert!(c.block_name_local(0, 0, 0).is_none());
        assert!(c.set_block_local(0, 0, 0, "minecraft:stone", &[]).is_err());
    }
    let mut c = chunk_with_section(section_with(None));
    assert!(c.block_name_local(0, 0, 0).is_none());
    assert!(c.set_block_local(0, 0, 0, "minecraft:stone", &[]).is_err());

    // Données trop courtes.
    let short = Tag::Compound(vec![
        ("palette".to_string(), palette_of(3)),
        ("data".to_string(), Tag::LongArray(vec![0])),
    ]);
    assert!(chunk::decode_indices(&short).is_err());
    let mut c = chunk_with_section(section_with(Some(short.clone())));
    assert!(c.block_name_local(0, 0, 0).is_none());
    assert!(c.set_block_local(0, 0, 0, "minecraft:stone", &[]).is_err());

    // Indices hors palette.
    let out_of_range = Tag::Compound(vec![
        ("palette".to_string(), palette_of(2)),
        (
            "data".to_string(),
            Tag::LongArray(chunk::pack(&[9u16; 4096], chunk::bits_for(2))),
        ),
    ]);
    assert!(chunk::decode_indices(&out_of_range).is_err());
    let c = chunk_with_section(section_with(Some(out_of_range)));
    assert!(c.block_name_local(0, 0, 0).is_none());

    // Palette d'un seul élément sans `data` : tous les blocs sont l'élément 0.
    let single = Tag::Compound(vec![("palette".to_string(), palette_of(1))]);
    let mut c = chunk_with_section(section_with(Some(single)));
    assert_eq!(
        c.block_name_local(0, 0, 0).as_deref(),
        Some("minecraft:test_0")
    );
    assert!(c.set_block_local(0, 0, 0, "minecraft:stone", &[]).is_ok());

    // Entrées de palette non-compound : pas de panique, résultat None/Err.
    let bad_entries = Tag::Compound(vec![
        (
            "palette".to_string(),
            Tag::List {
                elem_type: 8,
                items: vec![Tag::String("minecraft:air".to_string())],
            },
        ),
        ("data".to_string(), Tag::LongArray(vec![0; 256])),
    ]);
    let mut c = chunk_with_section(section_with(Some(bad_entries)));
    assert!(c.block_name_local(0, 0, 0).is_none());
    assert!(c.set_block_local(0, 0, 0, "minecraft:stone", &[]).is_err());

    // Coordonnées / sections invalides.
    let mut c = chunk_with_section(section_with(Some(Tag::Compound(vec![(
        "palette".to_string(),
        palette_of(1),
    )]))));
    // x/z hors 0..15 : aucune validation dans le lecteur, l'index peut aliaser
    // un bloc du même section, mais ne doit jamais paniquer.
    let _ = c.block_name_local(99, 0, 99);
    assert!(c.block_name_local(1000, 0, 1000).is_none());
    assert!(c.set_block_local(16, 0, 0, "minecraft:stone", &[]).is_err());
    assert!(c.set_block_local(0, 0, 16, "minecraft:stone", &[]).is_err());
    assert!(c
        .set_block_local(0, -65, 0, "minecraft:stone", &[])
        .is_err());
    assert!(c
        .set_block_local(0, 320, 0, "minecraft:stone", &[])
        .is_err());
    assert!(c.set_block_local(0, 16, 0, "minecraft:stone", &[]).is_err()); // section absente

    // Section Y d'un type inattendu, chunk sans sections, racine End.
    let wrong_y = Tag::Compound(vec![
        ("Y".to_string(), Tag::String("zero".to_string())),
        ("block_states".to_string(), Tag::Compound(vec![])),
    ]);
    let c = chunk_with_section(wrong_y);
    assert!(c.section(0).is_none());
    assert!(c.block_name_local(0, 0, 0).is_none());

    for root in [
        Root::new(Tag::End),
        Root::new(Tag::Compound(vec![("sections".to_string(), Tag::Int(1))])),
    ] {
        let c = Chunk::new(root);
        assert!(c.sections().is_empty());
        assert_eq!(c.block_entity_count(), 0);
        assert_eq!(c.block_ticks_count(), 0);
        assert_eq!(c.light_sections(), (0, 0));
        assert!(c.block_name_local(0, 0, 0).is_none());
    }
}
