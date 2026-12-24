//! Piles d'items Anvil brutes (M2).
//!
//! Une pile Java contient `id`, `Count`, `Slot`, `Damage` et un sous-arbre NBT
//! (`tag` : enchantements, nom, lore…) que le moteur ne modélise pas encore.
//! On conserve le tag brut pour un export lossless ultérieur.

use mc_anvil::nbt::Tag;

#[derive(Clone, Debug, PartialEq)]
pub struct JavaItemStack {
    pub slot: i32,
    pub id: String,
    pub count: u32,
    pub damage: i32,
    /// NBT brut complet de la pile (`tag`, `Damage`, `Slot`…).
    pub raw: Tag,
}

impl JavaItemStack {
    /// Slot moteur correspondant (cf. [`engine_slot_from_java`]).
    pub fn engine_slot(&self) -> Option<usize> {
        engine_slot_from_java(self.slot)
    }
}

fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i8().map(i32::from))
        .or_else(|| tag.as_i16().map(i32::from))
}

pub fn parse_item_stack(tag: &Tag) -> Option<JavaItemStack> {
    let id = tag.get("id")?.as_str()?.to_string();
    let count = tag.get("Count").and_then(tag_i32).unwrap_or(1).max(0) as u32;
    let slot = tag.get("Slot").and_then(tag_i32).unwrap_or(0);
    // Java 1.20.1 (`ItemStack.save`) écrit `Damage` dans le compound `tag` ;
    // le `Damage` de haut niveau (versions antérieures/outils) reste accepté en
    // repli.
    let damage = tag
        .get("tag")
        .and_then(|inner| inner.get("Damage"))
        .and_then(tag_i32)
        .or_else(|| tag.get("Damage").and_then(tag_i32))
        .unwrap_or(0);
    Some(JavaItemStack {
        slot,
        id,
        count,
        damage,
        raw: tag.clone(),
    })
}

pub fn parse_items(tags: &[Tag]) -> Vec<JavaItemStack> {
    tags.iter().filter_map(parse_item_stack).collect()
}

/// Slot **Java** (`Inventory.save`) → slot **moteur** (`Inventory.slots`).
///
/// Java : `0..=35` inventaire, `100..=103` armure (pieds→tête), `150`
/// off-hand. Le `Slot` est un `Byte` : 150 y est écrit `-106`, d'où le test
/// sur les deux valeurs.
pub fn engine_slot_from_java(slot: i32) -> Option<usize> {
    match slot {
        0..=35 => Some(slot as usize),
        100..=103 => Some(36 + (slot - 100) as usize),
        150 | -106 => Some(40),
        _ => None,
    }
}

/// Slot **moteur** → slot **Java** (`Inventory.save`), pour l'export.
pub fn java_slot_from_engine(slot: usize) -> i32 {
    match slot {
        0..=35 => slot as i32,
        36..=39 => 100 + (slot as i32 - 36),
        40 => 150,
        other => other as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(id: &str, count: i8, slot: i8, damage: i32) -> Tag {
        Tag::Compound(vec![
            ("id".to_string(), Tag::String(id.to_string())),
            ("Count".to_string(), Tag::Byte(count)),
            ("Slot".to_string(), Tag::Byte(slot)),
            ("Damage".to_string(), Tag::Int(damage)),
        ])
    }

    #[test]
    fn parse_stack_keeps_raw_and_damage() {
        let tag = stack("minecraft:diamond_sword", 1, 5, 12);
        let item = parse_item_stack(&tag).unwrap();
        assert_eq!(item.id, "minecraft:diamond_sword");
        assert_eq!(item.count, 1);
        assert_eq!(item.slot, 5);
        assert_eq!(item.damage, 12);
        assert_eq!(item.raw, tag);

        // 1.20.1 : `Damage` dans `tag` (prévaut sur un éventuel haut niveau).
        let nested = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:iron_sword".into())),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("Damage".to_string(), Tag::Int(33))]),
            ),
        ]);
        let item = parse_item_stack(&nested).unwrap();
        assert_eq!(item.damage, 33);
        assert_eq!(item.raw, nested);
    }

    /// Mapping des slots Java (armure 100..103, off-hand 150/-106) vers le
    /// moteur (36..39, 40), et retour.
    #[test]
    fn slots_java_vers_moteur_et_retour() {
        for (java, engine) in [
            (0, 0),
            (8, 8),
            (35, 35),
            (100, 36),
            (101, 37),
            (102, 38),
            (103, 39),
            (150, 40),
            (-106, 40),
        ] {
            assert_eq!(engine_slot_from_java(java), Some(engine), "java {java}");
        }
        assert_eq!(engine_slot_from_java(36), None, "36 n'est pas un slot Java");
        assert_eq!(engine_slot_from_java(999), None);
        for engine in 0..=40 {
            let java = java_slot_from_engine(engine);
            assert_eq!(
                engine_slot_from_java(java),
                Some(engine),
                "aller-retour slot {engine} -> {java}"
            );
        }
        // Off-hand écrit par Java comme un octet signé.
        assert_eq!(java_slot_from_engine(40), 150);
        let offhand = stack("minecraft:shield", 1, -106, 0);
        let item = parse_item_stack(&offhand).unwrap();
        assert_eq!(item.engine_slot(), Some(40));
    }

    #[test]
    fn parse_items_ignore_invalid_entries() {
        let valid = stack("minecraft:stone", 3, 0, 0);
        let invalid = Tag::Compound(vec![("Count".to_string(), Tag::Byte(1))]);
        let items = parse_items(&[valid, invalid]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].count, 3);
    }
}
