//! Vue Rust d'un chunk Anvil : palettes, sections, block entities, lumière.
//!
//! On ne « reconstruit » pas le chunk : on garde l'arbre NBT original et on ne
//! modifie que les champs nécessaires. C'est la base du **lossless patching** :
//! tout ce que le moteur ne comprend pas reste intact.

use crate::nbt::{Root, Tag};

pub struct Chunk {
    pub root: Root,
}

impl Chunk {
    pub fn new(root: Root) -> Self {
        Self { root }
    }

    pub fn status(&self) -> Option<&str> {
        self.root.tag.get("Status").and_then(|t| t.as_str())
    }

    pub fn data_version(&self) -> Option<i32> {
        self.root.tag.get("DataVersion").and_then(|t| t.as_i32())
    }

    pub fn x_pos(&self) -> Option<i32> {
        self.root.tag.get("xPos").and_then(|t| t.as_i32())
    }

    pub fn z_pos(&self) -> Option<i32> {
        self.root.tag.get("zPos").and_then(|t| t.as_i32())
    }

    pub fn is_full(&self) -> bool {
        self.status() == Some("minecraft:full")
    }

    pub fn sections(&self) -> &[Tag] {
        self.root
            .tag
            .get("sections")
            .and_then(|t| t.as_list())
            .unwrap_or(&[])
    }

    pub fn sections_mut(&mut self) -> Option<&mut Vec<Tag>> {
        self.root
            .tag
            .get_mut("sections")
            .and_then(|t| t.as_list_mut())
    }

    pub fn section(&self, section_y: i32) -> Option<&Tag> {
        self.sections()
            .iter()
            .find(|s| s.get("Y").and_then(tag_i32) == Some(section_y))
    }

    pub fn section_mut(&mut self, section_y: i32) -> Option<&mut Tag> {
        self.sections_mut()?
            .iter_mut()
            .find(|s| s.get("Y").and_then(tag_i32) == Some(section_y))
    }

    pub fn block_entities(&self) -> &[Tag] {
        self.root
            .tag
            .get("block_entities")
            .and_then(|t| t.as_list())
            .unwrap_or(&[])
    }

    pub fn block_entity_count(&self) -> usize {
        self.block_entities().len()
    }

    pub fn heightmaps(&self) -> Option<&Tag> {
        self.root.tag.get("Heightmaps")
    }

    pub fn block_ticks_count(&self) -> usize {
        self.root
            .tag
            .get("block_ticks")
            .and_then(|t| t.as_list())
            .map(|l| l.len())
            .unwrap_or(0)
    }

    pub fn fluid_ticks_count(&self) -> usize {
        self.root
            .tag
            .get("fluid_ticks")
            .and_then(|t| t.as_list())
            .map(|l| l.len())
            .unwrap_or(0)
    }

    /// Nombre de sections portant de la lumière (SkyLight ou BlockLight).
    pub fn light_sections(&self) -> (usize, usize) {
        let mut sky = 0;
        let mut block = 0;
        for s in self.sections() {
            if s.get("SkyLight").is_some() {
                sky += 1;
            }
            if s.get("BlockLight").is_some() {
                block += 1;
            }
        }
        (sky, block)
    }

    /// Nom du bloc à des coordonnées **locales au chunk** (x/z ∈ 0..15,
    /// y ∈ -64..319). `None` si la section n'existe pas.
    pub fn block_name_local(&self, x: usize, y: i32, z: usize) -> Option<String> {
        let sec = self.section(y.div_euclid(16))?;
        let bs = sec.get("block_states")?;
        let palette = palette(bs)?;
        let indices = decode_indices(bs).ok()?;
        let i = index(x, y, z);
        let pi = *indices.get(i)? as usize;
        palette.get(pi).and_then(block_name).map(|s| s.to_string())
    }

    /// Remplace un bloc (coordonnées locales). Retourne `(ancien, nouveau)`.
    ///
    /// Ajoute l'état à la palette si nécessaire et re-paquette les 4096
    /// indices. Ne touche ni aux heightmaps ni à la lumière : l'appelant doit
    /// choisir un bloc compatible ou invalider `isLightOn`.
    pub fn set_block_local(
        &mut self,
        x: usize,
        y: i32,
        z: usize,
        name: &str,
        props: &[(&str, &str)],
    ) -> Result<(String, String), String> {
        if x > 15 || z > 15 {
            return Err(format!("coordonnées locales invalides : {x},{z}"));
        }
        if y < -64 || y > 319 {
            return Err(format!("Y hors monde : {y}"));
        }
        let sy = y.div_euclid(16);
        let i = index(x, y, z);

        let sec = self
            .section(sy)
            .ok_or_else(|| format!("section Y={sy} absente"))?;
        let bs = sec
            .get("block_states")
            .ok_or_else(|| format!("section Y={sy} sans block_states"))?;

        let mut indices = decode_indices(bs)?;
        let old_name = {
            let palette = palette(bs).ok_or("palette absente")?;
            let pi = *indices.get(i).ok_or("index hors section")? as usize;
            palette
                .get(pi)
                .and_then(block_name)
                .ok_or("index de palette invalide")?
                .to_string()
        };

        let new_index = {
            let palette = self
                .section_mut(sy)
                .and_then(|s| s.get_mut("block_states"))
                .and_then(|bs| bs.get_mut("palette"))
                .and_then(|p| p.as_list_mut())
                .ok_or("palette absente")?;
            match palette.iter().position(|e| block_matches(e, name, props)) {
                Some(i) => i,
                None => {
                    palette.push(make_block(name, props));
                    palette.len() - 1
                }
            }
        };

        indices[i] = new_index as u16;
        let palette_len = {
            let sec = self.section(sy).ok_or("section absente")?;
            let bs = sec.get("block_states").ok_or("block_states absents")?;
            palette(bs).map(|p| p.len()).unwrap_or(0)
        };
        if palette_len == 0 {
            return Err("palette vide après insertion".to_string());
        }
        let bits = bits_for(palette_len);
        if bits > 16 {
            return Err(format!("palette trop grande : {palette_len} états"));
        }
        let packed = pack(&indices, bits);

        let bs = self
            .section_mut(sy)
            .and_then(|s| s.get_mut("block_states"))
            .ok_or("block_states absents")?;
        if palette_len <= 1 {
            bs.remove("data");
        } else {
            bs.set("data", Tag::LongArray(packed));
        }

        Ok((old_name, name.to_string()))
    }

    /// Force Java à recalculer la lumière de ce chunk au chargement.
    pub fn invalidate_light(&mut self) {
        self.root.tag.set("isLightOn", Tag::Byte(0));
    }

    /// Force Java à recalculer les heightmaps (si le bloc modifié change la
    /// hauteur de surface / motion blocking).
    pub fn invalidate_heightmaps(&mut self) {
        self.root.tag.remove("Heightmaps");
    }
}

// ─────────────────────────────────────────────────────────────── palette

/// `Y` des sections est un **Byte** dans les chunks 1.20.1 (`xPos`, `zPos` et
/// `DataVersion` sont des Int). On tolère les deux pour les fichiers anciens.
fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i8().map(i32::from))
        .or_else(|| tag.as_i16().map(i32::from))
}

pub fn palette(block_states: &Tag) -> Option<&[Tag]> {
    block_states.get("palette").and_then(|p| p.as_list())
}

pub fn block_name(entry: &Tag) -> Option<&str> {
    entry.get("Name").and_then(|t| t.as_str())
}

pub fn block_properties(entry: &Tag) -> Option<&Tag> {
    entry.get("Properties")
}

fn props_match(entry: &Tag, props: &[(&str, &str)]) -> bool {
    let mut expected: Vec<(String, String)> = props
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    expected.sort();
    let mut actual: Vec<(String, String)> = match block_properties(entry) {
        Some(Tag::Compound(entries)) => entries
            .iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
            .collect(),
        _ => Vec::new(),
    };
    actual.sort();
    expected == actual
}

fn block_matches(entry: &Tag, name: &str, props: &[(&str, &str)]) -> bool {
    block_name(entry) == Some(name) && props_match(entry, props)
}

fn make_block(name: &str, props: &[(&str, &str)]) -> Tag {
    let mut entries = vec![("Name".to_string(), Tag::String(name.to_string()))];
    if !props.is_empty() {
        entries.push((
            "Properties".to_string(),
            Tag::Compound(
                props
                    .iter()
                    .map(|(k, v)| (k.to_string(), Tag::String(v.to_string())))
                    .collect(),
            ),
        ));
    }
    Tag::Compound(entries)
}

// ─────────────────────────────────────────────────────────────── bits

#[inline]
fn index(x: usize, y: i32, z: usize) -> usize {
    let ly = y.rem_euclid(16) as usize;
    (ly << 8) | (z << 4) | x
}

pub fn bits_for(palette_len: usize) -> usize {
    if palette_len <= 1 {
        4
    } else {
        let bits = (usize::BITS - (palette_len - 1).leading_zeros()) as usize;
        bits.max(4)
    }
}

pub fn decode_indices(block_states: &Tag) -> Result<Vec<u16>, String> {
    let pal = palette(block_states).ok_or("palette absente")?;
    if pal.is_empty() {
        return Err("palette vide".to_string());
    }
    let bits = bits_for(pal.len());
    let per_long = 64 / bits;
    let mask = if bits == 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    };
    let Some(Tag::LongArray(data)) = block_states.get("data") else {
        return Ok(vec![0; 4096]);
    };
    let need = (4096 + per_long - 1) / per_long;
    if data.len() < need {
        return Err(format!(
            "données de palette trop courtes : {} longs, {need} attendus (bits {bits})",
            data.len()
        ));
    }
    let mut out = Vec::with_capacity(4096);
    for i in 0..4096 {
        let v = ((data[i / per_long] as u64) >> ((i % per_long) * bits)) & mask;
        if v as usize >= pal.len() {
            return Err(format!(
                "indice de palette {} hors palette ({})",
                v,
                pal.len()
            ));
        }
        out.push(v as u16);
    }
    Ok(out)
}

pub fn pack(indices: &[u16], bits: usize) -> Vec<i64> {
    let per_long = 64 / bits;
    let mut out = vec![0u64; (indices.len() + per_long - 1) / per_long];
    for (i, &v) in indices.iter().enumerate() {
        out[i / per_long] |= (v as u64) << ((i % per_long) * bits);
    }
    out.into_iter().map(|x| x as i64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(y: i32, palette: Vec<Tag>, indices: &[u16]) -> Tag {
        let bits = bits_for(palette.len());
        Tag::Compound(vec![
            // `Y` est un Byte dans les chunks 1.20.1.
            ("Y".to_string(), Tag::Byte(y as i8)),
            (
                "block_states".to_string(),
                Tag::Compound(vec![
                    (
                        "palette".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: palette,
                        },
                    ),
                    ("data".to_string(), Tag::LongArray(pack(indices, bits))),
                ]),
            ),
        ])
    }

    fn air() -> Tag {
        Tag::Compound(vec![(
            "Name".to_string(),
            Tag::String("minecraft:air".into()),
        )])
    }

    fn stone() -> Tag {
        Tag::Compound(vec![(
            "Name".to_string(),
            Tag::String("minecraft:stone".into()),
        )])
    }

    fn chunk_with(palette: Vec<Tag>, indices: &[u16]) -> Chunk {
        Chunk::new(Root::new(Tag::Compound(vec![
            ("Status".to_string(), Tag::String("minecraft:full".into())),
            ("xPos".to_string(), Tag::Int(0)),
            ("zPos".to_string(), Tag::Int(0)),
            ("DataVersion".to_string(), Tag::Int(3465)),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![section(0, palette, indices)],
                },
            ),
        ])))
    }

    #[test]
    fn read_block() {
        let mut idx = vec![0u16; 4096];
        idx[index(3, 5, 7)] = 1;
        let c = chunk_with(vec![air(), stone()], &idx);
        assert_eq!(
            c.block_name_local(3, 5, 7).as_deref(),
            Some("minecraft:stone")
        );
        assert_eq!(
            c.block_name_local(0, 5, 7).as_deref(),
            Some("minecraft:air")
        );
    }

    #[test]
    fn patch_block_same_palette() {
        let mut idx = vec![0u16; 4096];
        idx[index(3, 5, 7)] = 1;
        let mut c = chunk_with(vec![air(), stone()], &idx);
        let (old, new) = c.set_block_local(3, 5, 7, "minecraft:dirt", &[]).unwrap();
        assert_eq!(old, "minecraft:stone");
        assert_eq!(new, "minecraft:dirt");
        assert_eq!(
            c.block_name_local(3, 5, 7).as_deref(),
            Some("minecraft:dirt")
        );
    }

    #[test]
    fn palette_growth_changes_bit_width() {
        // 16 entrées → bits 4 ; ajouter une 17e passe à 5 bits.
        let mut palette = vec![air()];
        for i in 0..15 {
            palette.push(Tag::Compound(vec![(
                "Name".to_string(),
                Tag::String(format!("minecraft:test_{i}")),
            )]));
        }
        let mut idx = vec![0u16; 4096];
        idx[index(1, 2, 3)] = 15;
        let mut c = chunk_with(palette, &idx);
        assert_eq!(bits_for(16), 4);
        c.set_block_local(0, 0, 0, "minecraft:new_block", &[])
            .unwrap();
        assert_eq!(bits_for(17), 5);
        // Tous les anciens indices doivent survivre au re-paquetage.
        assert_eq!(
            c.block_name_local(1, 2, 3).as_deref(),
            Some("minecraft:test_14")
        );
        assert_eq!(
            c.block_name_local(0, 0, 0).as_deref(),
            Some("minecraft:new_block")
        );
    }

    #[test]
    fn properties_are_matched() {
        let mut idx = vec![0u16; 4096];
        idx[index(0, 0, 0)] = 1;
        let stair = Tag::Compound(vec![
            (
                "Name".to_string(),
                Tag::String("minecraft:oak_stairs".into()),
            ),
            (
                "Properties".to_string(),
                Tag::Compound(vec![
                    ("facing".to_string(), Tag::String("north".into())),
                    ("half".to_string(), Tag::String("bottom".into())),
                ]),
            ),
        ]);
        let c = chunk_with(vec![air(), stair], &idx);
        let mut c = c;
        // Même nom, propriétés différentes → nouvelle entrée de palette.
        c.set_block_local(
            1,
            0,
            0,
            "minecraft:oak_stairs",
            &[("facing", "east"), ("half", "bottom")],
        )
        .unwrap();
        let pal = palette(c.section(0).unwrap().get("block_states").unwrap()).unwrap();
        assert_eq!(pal.len(), 3);
    }
}
