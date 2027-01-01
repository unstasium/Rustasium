// world/block_entity/bed.rs — Lit (`BedBlock`, `BedBlockEntity`, 1.20.1).
//
// Portage de `net.minecraft.world.level.block.entity.BedBlockEntity` :
//   · `color` (`DyeColor`) est initialisé depuis le bloc (`BedBlock.getColor`) ;
//   · `saveAdditional` n'écrit **aucun** champ propre (le NBT Vanilla ne
//     contient que `id`/`x`/`y`/`z`, la couleur restant portée par l'état de
//     bloc) ; [`BedState::to_anvil`] respecte ce format ;
//   · la couleur est conservée côté moteur (`block_entities.json`) pour que
//     `BedBlockEntity.getColor` survive à un rechargement natif, et relue
//     depuis le bloc à l'import Java.
//
// Écarts documentés : aucun ; `BedBlockEntity.getUpdatePacket` est un paquet
// client sans équivalent dans le moteur local.

use std::collections::HashMap;

/// Couleurs `DyeColor` Vanilla dans l'ordre de l'enum (0 = white … 15 = black).
pub const BED_COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// État du block entity de lit (`BedBlockEntity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BedState {
    /// `BedBlockEntity.color` (`DyeColor.getId()`, 0..=15).
    pub color: u8,
}

impl BedState {
    pub fn new(color: u8) -> Self {
        Self {
            color: color.min(15),
        }
    }

    /// `BedBlockEntity(BlockPos, BlockState)` : couleur lue sur le bloc.
    pub fn from_block_id(block_id: u16) -> Self {
        Self::new(color_from_block_id(block_id).unwrap_or(0))
    }

    pub fn save_data(&self, data: &mut HashMap<String, i64>) {
        data.insert("color".to_string(), i64::from(self.color.min(15)));
    }

    pub fn load_data(data: &HashMap<String, i64>) -> Self {
        let color = data.get("color").copied().unwrap_or(0).clamp(0, 15) as u8;
        Self { color }
    }

    /// `BlockEntity.saveWithFullMetadata` : `id`, `x`, `y`, `z` uniquement
    /// (aucun champ propre, comme `BedBlockEntity.saveAdditional` vide).
    pub fn to_anvil(
        original: Option<&mc_anvil::nbt::Tag>,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> mc_anvil::nbt::Tag {
        let same_id = original
            .and_then(|t| t.get("id"))
            .and_then(mc_anvil::nbt::Tag::as_str)
            == Some("minecraft:bed");
        let mut tag = if same_id {
            original
                .cloned()
                .unwrap_or_else(|| mc_anvil::nbt::Tag::Compound(Vec::new()))
        } else {
            mc_anvil::nbt::Tag::Compound(Vec::new())
        };
        tag.set(
            "id",
            mc_anvil::nbt::Tag::String("minecraft:bed".to_string()),
        );
        tag.set("x", mc_anvil::nbt::Tag::Int(x));
        tag.set("y", mc_anvil::nbt::Tag::Int(world_y));
        tag.set("z", mc_anvil::nbt::Tag::Int(z));
        tag
    }

    pub fn from_anvil(tag: &mc_anvil::nbt::Tag) -> Self {
        Self::new(
            tag.get("color")
                .and_then(mc_anvil::nbt::Tag::as_i32)
                .unwrap_or(0)
                .clamp(0, 15) as u8,
        )
    }
}

/// Vrai si l'id de bloc est un lit (`*_bed`, seize couleurs).
pub fn is_bed_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id).ends_with("_bed")
}

/// `BedBlock.getColor()` depuis le nom du bloc (`red_bed` → 14).
pub fn color_from_block_id(id: u16) -> Option<u8> {
    let name = crate::minecraft_data::block_name(id);
    let color = name.strip_suffix("_bed")?;
    BED_COLORS
        .iter()
        .position(|&c| c == color)
        .map(|i| i as u8)
}

/// Nom de bloc d'un lit pour une couleur (`red` → `red_bed`).
pub fn block_name_for_color(color: u8) -> String {
    format!("{}_bed", BED_COLORS[usize::from(color.min(15))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_couleur_et_anvil() {
        assert!(is_bed_block(crate::minecraft_data::id_by_name("red_bed").unwrap()));
        assert_eq!(
            color_from_block_id(crate::minecraft_data::id_by_name("cyan_bed").unwrap()),
            Some(9)
        );
        assert_eq!(block_name_for_color(14), "red_bed");
        let state = BedState::new(14);
        let tag = BedState::to_anvil(None, 1, 2, 3);
        assert_eq!(tag.get("id").and_then(|t| t.as_str()), Some("minecraft:bed"));
        assert!(tag.get("OutputSignal").is_none());
        assert_eq!(BedState::from_anvil(&tag), BedState::default());
        let mut data = HashMap::new();
        state.save_data(&mut data);
        assert_eq!(BedState::load_data(&data), state);
    }
}
