//! Lecteur NBT minimal (format binaire « Named Binary Tag » Java Edition).
//!
//! Port ciblé de `net/minecraft/nbt/*` (1.20.1) pour les **structures**
//! (`data/minecraft/structures/**/*.nbt`, extraits du `client.jar` et stockés
//! **décompressés** dans `minecraft_data_json/worldgen/structures/`) :
//!
//! | ID | Tag | Variante Rust |
//! |---|---|---|
//! | 0 | End | `Tag::End` |
//! | 1 | Byte | `Tag::Byte(i8)` |
//! | 2 | Short | `Tag::Short(i16)` |
//! | 3 | Int | `Tag::Int(i32)` |
//! | 4 | Long | `Tag::Long(i64)` |
//! | 5 | Float | `Tag::Float(f32)` |
//! | 6 | Double | `Tag::Double(f64)` |
//! | 7 | ByteArray | `Tag::ByteArray(Vec<u8>)` |
//! | 8 | String | `Tag::String(String)` |
//! | 9 | List | `Tag::List(Vec<Tag>)` |
//! | 10 | Compound | `Tag::Compound(Vec<(String, Tag)>)` |
//! | 11 | IntArray | `Tag::IntArray(Vec<i32>)` |
//! | 12 | LongArray | `Tag::LongArray(Vec<i64>)` |
//!
//! Le module est **pur** (aucun accès disque hors [`parse_file`]) et testable :
//! la lecture d'un vrai fichier du jar (`igloo/top.nbt`, `shipwreck/...`) est
//! vérifiée dans les tests. Les listes de tags (`List`) sont hétérogènes comme
//! dans le format binaire (l'élément 0 fixe le type) ; un type inconnu ou une
//! donnée tronquée produit une `Err` claire (jamais de panic).
//!
//! Les compound conservent l'**ordre** des champs (`Vec<(String, Tag)>`),
//! utile aux diagnostics et au déterminisme ; `get` fait une recherche
//! linéaire (les compound réels des structures ont < 20 champs).

use std::path::Path;

/// Un tag NBT (sous-ensemble complet du format binaire).
#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    /// Nom du type (`Byte`, `Compound`, …) pour les messages d'erreur.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Tag::End => "End",
            Tag::Byte(_) => "Byte",
            Tag::Short(_) => "Short",
            Tag::Int(_) => "Int",
            Tag::Long(_) => "Long",
            Tag::Float(_) => "Float",
            Tag::Double(_) => "Double",
            Tag::ByteArray(_) => "ByteArray",
            Tag::String(_) => "String",
            Tag::List(_) => "List",
            Tag::Compound(_) => "Compound",
            Tag::IntArray(_) => "IntArray",
            Tag::LongArray(_) => "LongArray",
        }
    }

    /// Champ d'un compound (`None` si absent ou si ce n'est pas un compound).
    pub fn get(&self, name: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(entries) => entries.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Champs d'un compound (ordre du fichier), ou tranche vide.
    pub fn entries(&self) -> &[(String, Tag)] {
        match self {
            Tag::Compound(entries) => entries,
            _ => &[],
        }
    }

    /// `getInt` (`Byte`/`Short`/`Int`/`Long` acceptés, comme `CompoundTag`).
    pub fn int(&self, name: &str) -> Option<i32> {
        match self.get(name)? {
            Tag::Byte(v) => Some(*v as i32),
            Tag::Short(v) => Some(*v as i32),
            Tag::Int(v) => Some(*v),
            Tag::Long(v) => Some(*v as i32),
            _ => None,
        }
    }

    pub fn long(&self, name: &str) -> Option<i64> {
        match self.get(name)? {
            Tag::Long(v) => Some(*v),
            Tag::Int(v) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn byte(&self, name: &str) -> Option<i8> {
        match self.get(name)? {
            Tag::Byte(v) => Some(*v),
            _ => None,
        }
    }

    pub fn bool(&self, name: &str) -> Option<bool> {
        self.byte(name).map(|v| v != 0)
    }

    pub fn float(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Tag::Float(v) => Some(*v),
            Tag::Double(v) => Some(*v as f32),
            _ => None,
        }
    }

    pub fn double(&self, name: &str) -> Option<f64> {
        match self.get(name)? {
            Tag::Double(v) => Some(*v),
            Tag::Float(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn string(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Tag::String(v) => Some(v),
            _ => None,
        }
    }

    pub fn list(&self, name: &str) -> Option<&[Tag]> {
        match self.get(name)? {
            Tag::List(v) => Some(v),
            _ => None,
        }
    }

    /// Éléments d'un tag `List` lui-même.
    pub fn as_list(&self) -> Option<&[Tag]> {
        match self {
            Tag::List(v) => Some(v),
            _ => None,
        }
    }

    /// Liste d'entiers (`List` de tags numériques ou `IntArray`), comme
    /// `CompoundTag.getIntArray`/`ListTag` de `pos`.
    pub fn int_list(&self, name: &str) -> Option<Vec<i32>> {
        match self.get(name)? {
            Tag::IntArray(v) => Some(v.clone()),
            Tag::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(match item {
                        Tag::Byte(v) => *v as i32,
                        Tag::Short(v) => *v as i32,
                        Tag::Int(v) => *v,
                        Tag::Long(v) => *v as i32,
                        _ => return None,
                    });
                }
                Some(out)
            }
            _ => None,
        }
    }
}

/// Lecteur d'octets big-endian (le format NBT est gros-boutiste).
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

/// Profondeur maximale des compound/list imbriqués (protection anti-panic).
const MAX_DEPTH: u32 = 64;

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "NBT : dépassement de position".to_string())?;
        if end > self.data.len() {
            return Err(format!(
                "NBT tronqué : {} octets demandés à la position {} (taille {})",
                n,
                self.pos,
                self.data.len()
            ));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn i8(&mut self) -> Result<i8, String> {
        Ok(self.u8()? as i8)
    }

    fn i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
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

    /// Chaîne `UTF-8` préfixée par sa longueur `u16` (format « modified UTF-8 »
    /// de Java, identique à UTF-8 pour les noms de blocs/propriétés réels).
    fn string(&mut self) -> Result<String, String> {
        let len = self.i16()? as u16 as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes)
            .map(|s| s.to_string())
            .map_err(|e| format!("NBT : chaîne UTF-8 invalide ({e})"))
    }

    /// Charge la charge utile d'un tag de type `ty` (sans l'en-tête de type).
    fn payload(&mut self, ty: u8, depth: u32) -> Result<Tag, String> {
        if depth > MAX_DEPTH {
            return Err(format!("NBT : imbrication > {MAX_DEPTH}"));
        }
        Ok(match ty {
            0 => Tag::End,
            1 => Tag::Byte(self.i8()?),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(self.f32()?),
            6 => Tag::Double(self.f64()?),
            7 => {
                let len = self.i32()? as usize;
                Tag::ByteArray(self.take(len)?.to_vec())
            }
            8 => Tag::String(self.string()?),
            9 => {
                let elem_ty = self.u8()?;
                let len = self.i32()? as usize;
                // Borne grossière : un élément fait au moins 1 octet.
                if len > self.data.len() {
                    return Err(format!("NBT : liste de {len} éléments irréaliste"));
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.payload(elem_ty, depth + 1)?);
                }
                Tag::List(items)
            }
            10 => {
                let mut entries = Vec::new();
                loop {
                    let field_ty = self.u8()?;
                    if field_ty == 0 {
                        break;
                    }
                    let name = self.string()?;
                    let value = self.payload(field_ty, depth + 1)?;
                    entries.push((name, value));
                }
                Tag::Compound(entries)
            }
            11 => {
                let len = self.i32()? as usize;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    out.push(self.i32()?);
                }
                Tag::IntArray(out)
            }
            12 => {
                let len = self.i32()? as usize;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    out.push(self.i64()?);
                }
                Tag::LongArray(out)
            }
            other => return Err(format!("NBT : type de tag inconnu {other}")),
        })
    }

    /// Racine : un tag nommé (toujours un `Compound` dans les fichiers réels).
    fn root(&mut self) -> Result<Tag, String> {
        let ty = self.u8()?;
        if ty != 10 {
            return Err(format!("NBT : racine de type {} (Compound attendu)", ty));
        }
        let _name = self.string()?;
        self.payload(10, 0)
    }
}

/// Parse un fichier NBT **décompressé** (octets bruts).
pub fn parse(bytes: &[u8]) -> Result<Tag, String> {
    let mut reader = Reader::new(bytes);
    let tag = reader.root()?;
    if reader.pos != bytes.len() {
        return Err(format!(
            "NBT : {} octets non lus après la racine",
            bytes.len() - reader.pos
        ));
    }
    Ok(tag)
}

/// Lit et parse un fichier `.nbt`.
pub fn parse_file(path: &Path) -> Result<Tag, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
    parse(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodeur minimal pour les tests (mêmes conventions big-endian).
    fn enc_string(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u16).to_be_bytes());
        out.extend_from_slice(s.as_bytes());
    }

    fn enc_tag(out: &mut Vec<u8>, ty: u8, name: &str, payload: &[u8]) {
        out.push(ty);
        enc_string(out, name);
        out.extend_from_slice(payload);
    }

    /// Aller-retour : compound {size:[3,7,5], name:"test", flag:1b, d:1.5d}.
    #[test]
    fn parse_compound_aller_retour() {
        let mut out = Vec::new();
        out.push(10);
        enc_string(&mut out, "root");
        // size : List<Int>
        let mut list = Vec::new();
        list.push(3); // type Int
        list.extend_from_slice(&3i32.to_be_bytes());
        list.extend_from_slice(&3i32.to_be_bytes());
        list.extend_from_slice(&7i32.to_be_bytes());
        list.extend_from_slice(&5i32.to_be_bytes());
        enc_tag(&mut out, 9, "size", &list);
        enc_tag(&mut out, 8, "name", &{
            let mut s = Vec::new();
            enc_string(&mut s, "test");
            s
        });
        enc_tag(&mut out, 1, "flag", &[1]);
        enc_tag(&mut out, 6, "d", &1.5f64.to_be_bytes());
        out.push(0); // End (sans nom dans le format binaire)

        let tag = parse(&out).expect("NBT valide");
        assert_eq!(tag.kind_name(), "Compound");
        assert_eq!(tag.int_list("size"), Some(vec![3, 7, 5]));
        assert_eq!(tag.string("name"), Some("test"));
        assert_eq!(tag.byte("flag"), Some(1));
        assert_eq!(tag.bool("flag"), Some(true));
        assert_eq!(tag.double("d"), Some(1.5));
        assert_eq!(tag.int("absent"), None);
        // Ordre des champs conservé.
        let names: Vec<&str> = tag.entries().iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["size", "name", "flag", "d"]);
    }

    /// Les fichiers réels du `client.jar` (extraits décompressés) sont lus :
    /// tailles et nombre de blocs attendus.
    #[test]
    fn parse_real_structure_files() {
        let root = Path::new(super::super::router::DEFAULT_DATA_ROOT)
            .parent()
            .expect("racine worldgen")
            .join("structures");

        let top = parse_file(&root.join("igloo/top.nbt")).expect("igloo/top.nbt");
        assert_eq!(top.int_list("size"), Some(vec![7, 5, 8]));
        let blocks = top.list("blocks").expect("blocks");
        assert_eq!(blocks.len(), 152, "igloo/top : 152 blocs");
        let palette = top.list("palette").expect("palette");
        assert_eq!(palette.len(), 11, "igloo/top : 11 états de palette");
        // Chaque bloc référence un état valide et porte une position de 3 ints.
        for b in blocks {
            let state = b.int("state").expect("state");
            assert!((state as usize) < palette.len());
            assert_eq!(b.int_list("pos").map(|v| v.len()), Some(3));
        }

        // Multi-palettes (shipwreck) : 8 variantes de bois.
        let wreck = parse_file(&root.join("shipwreck/rightsideup_full.nbt")).expect("shipwreck");
        assert_eq!(wreck.int_list("size"), Some(vec![9, 9, 28]));
        assert_eq!(wreck.list("palettes").map(|p| p.len()), Some(8));
        assert_eq!(wreck.list("blocks").map(|b| b.len()), Some(662));

        // Blocs à NBT (coffre + marqueur de structure) dans igloo/bottom.
        let bottom = parse_file(&root.join("igloo/bottom.nbt")).expect("igloo/bottom.nbt");
        let with_nbt = bottom
            .list("blocks")
            .unwrap()
            .iter()
            .filter(|b| b.get("nbt").is_some())
            .count();
        assert_eq!(with_nbt, 4, "igloo/bottom : 4 blocs porteurs de NBT");
    }

    /// Données tronquées ou type inconnu : erreur claire, jamais de panic.
    #[test]
    fn parse_errors_are_clean() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[10, 0, 0]).is_err(), "nom de racine tronqué");
        // Racine non-compound.
        let mut out = Vec::new();
        out.push(3);
        enc_string(&mut out, "x");
        out.extend_from_slice(&7i32.to_be_bytes());
        assert!(parse(&out).is_err());
        // Type inconnu dans un compound.
        let mut bad = Vec::new();
        bad.push(10);
        enc_string(&mut bad, "root");
        bad.push(99);
        enc_string(&mut bad, "x");
        assert!(parse(&bad).is_err());
        // Octets non lus après la racine.
        let mut extra = Vec::new();
        extra.push(10);
        enc_string(&mut extra, "root");
        extra.push(0);
        extra.push(42);
        assert!(parse(&extra).is_err());
    }

    /// Accès typés : `int_list` accepte `IntArray` et `List` numérique.
    #[test]
    fn int_list_accepts_both_shapes() {
        let mut out = Vec::new();
        out.push(10);
        enc_string(&mut out, "root");
        let mut arr = Vec::new();
        arr.extend_from_slice(&2i32.to_be_bytes());
        arr.extend_from_slice(&11i32.to_be_bytes());
        arr.extend_from_slice(&(-3i32).to_be_bytes());
        enc_tag(&mut out, 11, "a", &arr);
        let mut list = Vec::new();
        list.push(3);
        list.extend_from_slice(&2i32.to_be_bytes());
        list.extend_from_slice(&4i32.to_be_bytes());
        list.extend_from_slice(&5i32.to_be_bytes());
        enc_tag(&mut out, 9, "b", &list);
        out.push(0);
        let tag = parse(&out).unwrap();
        assert_eq!(tag.int_list("a"), Some(vec![11, -3]));
        assert_eq!(tag.int_list("b"), Some(vec![4, 5]));
    }
}
