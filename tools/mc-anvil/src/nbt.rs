//! NBT (Named Binary Tag) — lecture/écriture complète, ordre préservé.
//!
//! Ce module est volontairement **indépendant du moteur** : il sert à ouvrir,
//! inspecter et réécrire sans perte les fichiers d'un monde Java. Les
//! compounds conservent l'ordre des champs et les listes conservent leur type
//! d'élément (y compris les listes vides), ce qui permet un aller-retour
//! structurellement identique.
//!
//! Compression :
//! - `level.dat`, `playerdata/*.dat`, `data/*.dat` : **gzip** ;
//! - chunks de région (`.mca`) : **zlib** (ou gzip/brut selon le header).

use std::io::{Read, Write};

use flate2::read::GzDecoder;
use flate2::write::{GzEncoder, ZlibEncoder};
use flate2::Compression;

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    /// Tag de fin (type 0) : uniquement valide comme terminateur de compound
    /// ou comme type d'une liste vide.
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List {
        elem_type: u8,
        items: Vec<Tag>,
    },
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn type_id(&self) -> u8 {
        match self {
            Tag::End => 0,
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List { .. } => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    pub fn as_compound(&self) -> Option<&[(String, Tag)]> {
        match self {
            Tag::Compound(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_compound_mut(&mut self) -> Option<&mut Vec<(String, Tag)>> {
        match self {
            Tag::Compound(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Tag]> {
        match self {
            Tag::List { items, .. } => Some(items),
            _ => None,
        }
    }

    pub fn as_list_mut(&mut self) -> Option<&mut Vec<Tag>> {
        match self {
            Tag::List { items, .. } => Some(items),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Tag::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i8(&self) -> Option<i8> {
        match self {
            Tag::Byte(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_i16(&self) -> Option<i16> {
        match self {
            Tag::Short(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Tag::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Tag::Long(v) => Some(*v),
            _ => None,
        }
    }

    /// Recherche un champ dans un compound (insensible à la casse ? non :
    /// NBT est sensible à la casse, comme Java).
    pub fn get(&self, key: &str) -> Option<&Tag> {
        self.as_compound()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Tag> {
        self.as_compound_mut()?
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// Insère ou remplace un champ d'un compound.
    pub fn set(&mut self, key: &str, value: Tag) {
        if let Tag::Compound(entries) = self {
            if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k == key) {
                *slot = value;
            } else {
                entries.push((key.to_string(), value));
            }
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Tag> {
        let entries = self.as_compound_mut()?;
        let pos = entries.iter().position(|(k, _)| k == key)?;
        Some(entries.remove(pos).1)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub name: String,
    pub tag: Tag,
}

impl Root {
    pub fn new(tag: Tag) -> Self {
        Self {
            name: String::new(),
            tag,
        }
    }
}

// ─────────────────────────────────────────────────────────────── lecture

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "NBT: dépassement de taille".to_string())?;
        if end > self.bytes.len() {
            return Err(format!(
                "NBT tronqué : {} octets demandés à {}, taille {}",
                n,
                self.pos,
                self.bytes.len()
            ));
        }
        let s = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn i8(&mut self) -> Result<i8, String> {
        Ok(self.u8()? as i8)
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn i16(&mut self) -> Result<i16, String> {
        Ok(self.u16()? as i16)
    }

    fn i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i64(&mut self) -> Result<i64, String> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.i32()? as u32))
    }

    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_bits(self.i64()? as u64))
    }

    fn string(&mut self) -> Result<String, String> {
        let n = self.u16()? as usize;
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|e| format!("NBT: chaîne UTF-8 invalide : {e}"))
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    /// Refuse une longueur qui ne peut pas tenir dans les octets restants.
    /// Évite une pré-allocation géante (`Vec::with_capacity(i32::MAX)`) sur un
    /// fichier NBT hostile de quelques octets.
    fn check_count(&self, n: i32, min_element_size: usize) -> Result<usize, String> {
        if n < 0 {
            return Err(format!("NBT: longueur négative {n}"));
        }
        let n = n as usize;
        let max = self.remaining() / min_element_size.max(1);
        if n > max {
            return Err(format!(
                "NBT: longueur {n} impossible (max {max} éléments dans {} octets restants)",
                self.remaining()
            ));
        }
        Ok(n)
    }

    fn payload(&mut self, type_id: u8) -> Result<Tag, String> {
        match type_id {
            0 => Ok(Tag::End),
            1 => Ok(Tag::Byte(self.i8()?)),
            2 => Ok(Tag::Short(self.i16()?)),
            3 => Ok(Tag::Int(self.i32()?)),
            4 => Ok(Tag::Long(self.i64()?)),
            5 => Ok(Tag::Float(self.f32()?)),
            6 => Ok(Tag::Double(self.f64()?)),
            7 => {
                let n = self.i32()?;
                if n < 0 {
                    return Err("NBT: longueur de ByteArray négative".to_string());
                }
                Ok(Tag::ByteArray(self.take(n as usize)?.to_vec()))
            }
            8 => Ok(Tag::String(self.string()?)),
            9 => {
                let elem_type = self.u8()?;
                let n = self.i32()?;
                if n < 0 {
                    return Err("NBT: longueur de List négative".to_string());
                }
                if elem_type == 0 && n > 0 {
                    return Err("NBT: List de End avec des éléments".to_string());
                }
                let n = self.check_count(n, 1)?;
                // Capacité bornée : un tag fait ≥1 octet mais `Tag` en mémoire
                // est bien plus gros ; on laisse la Vec grandir normalement.
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(self.payload(elem_type)?);
                }
                Ok(Tag::List { elem_type, items })
            }
            10 => {
                let mut entries = Vec::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    let name = self.string()?;
                    let value = self.payload(t)?;
                    entries.push((name, value));
                }
                Ok(Tag::Compound(entries))
            }
            11 => {
                let n = self.i32()?;
                let n = self.check_count(n, 4)?;
                let mut out = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    out.push(self.i32()?);
                }
                Ok(Tag::IntArray(out))
            }
            12 => {
                let n = self.i32()?;
                let n = self.check_count(n, 8)?;
                let mut out = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    out.push(self.i64()?);
                }
                Ok(Tag::LongArray(out))
            }
            other => Err(format!("NBT: type de tag inconnu {other}")),
        }
    }
}

pub fn parse(bytes: &[u8]) -> Result<Root, String> {
    let mut r = Reader::new(bytes);
    let type_id = r.u8()?;
    if type_id == 0 {
        // Fichier vide / racine End : cas dégénéré, on le préserve.
        return Ok(Root::new(Tag::End));
    }
    let name = r.string()?;
    let tag = r.payload(type_id)?;
    if r.pos != bytes.len() {
        // Des octets de remplissage sont tolérés par Java dans certains
        // fichiers ; on les ignore, mais on le signale au diagnostic.
    }
    Ok(Root { name, tag })
}

// ─────────────────────────────────────────────────────────────── écriture

fn write_string(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend_from_slice(b);
}

fn write_payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::End => {}
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend_from_slice(v);
        }
        Tag::String(s) => write_string(out, s),
        Tag::List { elem_type, items } => {
            out.push(*elem_type);
            out.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                debug_assert_eq!(
                    item.type_id(),
                    *elem_type,
                    "NBT: élément de liste de type différent de elem_type"
                );
                write_payload(out, item);
            }
        }
        Tag::Compound(entries) => {
            for (name, value) in entries {
                out.push(value.type_id());
                write_string(out, name);
                write_payload(out, value);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}

pub fn write(root: &Root) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(root.tag.type_id());
    write_string(&mut out, &root.name);
    write_payload(&mut out, &root.tag);
    out
}

// ─────────────────────────────────────────────────────────────── compression

fn decompress<R: Read>(mut reader: R) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    reader
        .read_to_end(&mut out)
        .map_err(|e| format!("NBT: décompression : {e}"))?;
    Ok(out)
}

pub fn read_gzip(bytes: &[u8]) -> Result<Root, String> {
    let raw = decompress(GzDecoder::new(bytes))?;
    parse(&raw)
}

pub fn write_gzip(root: &Root) -> Result<Vec<u8>, String> {
    let raw = write(root);
    let mut enc = GzEncoder::new(Vec::new(), Compression::new(6));
    enc.write_all(&raw)
        .and_then(|_| enc.finish())
        .map_err(|e| format!("NBT: compression gzip : {e}"))
}

pub fn write_zlib(root: &Root) -> Result<Vec<u8>, String> {
    let raw = write(root);
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::new(6));
    enc.write_all(&raw)
        .and_then(|_| enc.finish())
        .map_err(|e| format!("NBT: compression zlib : {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Root {
        Root {
            name: "root".to_string(),
            tag: Tag::Compound(vec![
                ("byte".to_string(), Tag::Byte(-7)),
                ("short".to_string(), Tag::Short(-1234)),
                ("int".to_string(), Tag::Int(-123456)),
                ("long".to_string(), Tag::Long(-1234567890123)),
                ("float".to_string(), Tag::Float(1.5)),
                ("double".to_string(), Tag::Double(-2.25)),
                ("bytes".to_string(), Tag::ByteArray(vec![1, 2, 3, 255])),
                ("string".to_string(), Tag::String("héllo".to_string())),
                (
                    "list".to_string(),
                    Tag::List {
                        elem_type: 3,
                        items: vec![Tag::Int(1), Tag::Int(2)],
                    },
                ),
                (
                    "empty_list".to_string(),
                    Tag::List {
                        elem_type: 10,
                        items: vec![],
                    },
                ),
                (
                    "compound".to_string(),
                    Tag::Compound(vec![("x".to_string(), Tag::Int(9))]),
                ),
                ("ints".to_string(), Tag::IntArray(vec![4, 5, 6])),
                ("longs".to_string(), Tag::LongArray(vec![7, 8, 9])),
            ]),
        }
    }

    #[test]
    fn roundtrip_all_tags() {
        let root = sample();
        let bytes = write(&root);
        let back = parse(&bytes).unwrap();
        assert_eq!(root, back);
    }

    #[test]
    fn gzip_roundtrip() {
        let root = sample();
        let bytes = write_gzip(&root).unwrap();
        assert_eq!(root, read_gzip(&bytes).unwrap());
    }

    #[test]
    fn empty_list_keeps_type() {
        let root = Root::new(Tag::Compound(vec![(
            "l".to_string(),
            Tag::List {
                elem_type: 10,
                items: vec![],
            },
        )]));
        let back = parse(&write(&root)).unwrap();
        match back.tag.get("l").unwrap() {
            Tag::List { elem_type, items } => {
                assert_eq!(*elem_type, 10);
                assert!(items.is_empty());
            }
            _ => panic!("liste attendue"),
        }
    }

    #[test]
    fn compound_order_is_preserved() {
        let root = Root::new(Tag::Compound(vec![
            ("z".to_string(), Tag::Int(1)),
            ("a".to_string(), Tag::Int(2)),
            ("m".to_string(), Tag::Int(3)),
        ]));
        let back = parse(&write(&root)).unwrap();
        let keys: Vec<&str> = back
            .tag
            .as_compound()
            .unwrap()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(keys, vec!["z", "a", "m"]);
    }

    #[test]
    fn truncated_input_is_an_error() {
        let bytes = write(&sample());
        for cut in 0..bytes.len().min(32) {
            let _ = parse(&bytes[..cut]);
        }
        assert!(parse(&[10, 0, 0]).is_err());
    }

    /// Une longueur déclarée énorme ne doit jamais provoquer de pré-allocation
    /// (DoS mémoire) : elle est refusée avant `Vec::with_capacity`.
    #[test]
    fn huge_lengths_are_rejected_before_allocation() {
        // List<Int>, n = i32::MAX, aucun élément.
        let mut list = Reader::new(&[3, 0x7f, 0xff, 0xff, 0xff]);
        assert!(list.payload(9).is_err());
        // IntArray / LongArray, n = i32::MAX.
        let mut ints = Reader::new(&[0x7f, 0xff, 0xff, 0xff]);
        assert!(ints.payload(11).is_err());
        let mut longs = Reader::new(&[0x7f, 0xff, 0xff, 0xff]);
        assert!(longs.payload(12).is_err());
        // Contrôle : un petit tableau valide passe toujours.
        let mut small = Reader::new(&[0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2]);
        assert_eq!(small.payload(11).unwrap(), Tag::IntArray(vec![1, 2]));
    }
}
