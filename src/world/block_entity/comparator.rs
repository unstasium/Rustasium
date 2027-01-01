// world/block_entity/comparator.rs — Comparateur (`ComparatorBlockEntity`, 1.20.1).
//
// Portage de `net.minecraft.world.level.block.entity.ComparatorBlockEntity` :
//   · un unique champ `output` (`OutputSignal`, Int), lu par
//     `ComparatorBlock.getOutputSignal` et écrit par
//     `ComparatorBlock.refreshOutputState` ;
//   · `saveAdditional` écrit toujours `OutputSignal` ; `load` le relit ;
//   · le noyau redstone du moteur garde sa proper carte de sortie
//     (`redstone::RedstoneTicks::comparator_output`) ; [`set_output_signal`]
//     maintient en miroir l'état du block entity quand il existe déjà
//     (comparateur posé ou importé), sans créer d'entrée dans les tests purs
//     de redstone.
//
// Écarts documentés : `ComparatorBlockEntity` n'a aucun `serverTick` en
// 1.20.1 ; sa sortie est recalculée par les mises à jour de voisinage et les
// ticks planifiés de bloc, déjà portés par `redstone::gate`.

use std::collections::HashMap;

use mc_anvil::nbt::Tag;

use super::{BlockEntity, Pos};

/// Clé NBT/sauvegarde (`ComparatorBlockEntity.saveAdditional`).
pub const OUTPUT_SIGNAL_KEY: &str = "OutputSignal";

/// Vrai si l'id de bloc est un comparateur (`Blocks.COMPARATOR`).
pub fn is_comparator_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "comparator"
}

/// État `ComparatorBlockEntity` : sortie analogique courante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComparatorState {
    /// `output` : sortie 0..=15 (`getOutputSignal`/`setOutputSignal`).
    pub output_signal: i32,
}

impl ComparatorState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn output_signal(&self) -> i32 {
        self.output_signal
    }

    /// `ComparatorBlockEntity.setOutputSignal(int)` : le signal est borné
    /// par `AnalogOutputSignal` 0..=15 à l'usage côté bloc ; l'état conserve
    /// la valeur écrite sans invention.
    pub fn set_output_signal(&mut self, output: i32) {
        self.output_signal = output;
    }

    /// `saveAdditional` natif (`block_entities.json`).
    pub fn save_data(&self, data: &mut HashMap<String, i64>) {
        data.insert(OUTPUT_SIGNAL_KEY.to_string(), i64::from(self.output_signal));
    }

    /// `load` natif ; champ absent = 0 (`CompoundTag.getInt`).
    pub fn load_data(data: &HashMap<String, i64>) -> Self {
        Self {
            output_signal: data
                .get(OUTPUT_SIGNAL_KEY)
                .copied()
                .unwrap_or(0)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        }
    }

    /// `ComparatorBlockEntity.saveAdditional` : écrit `OutputSignal` en
    /// conservant les champs inconnus du compound d'origine.
    pub fn to_anvil(
        original: Option<&Tag>,
        state: &Self,
        x: i32,
        world_y: i32,
        z: i32,
    ) -> Tag {
        let same_id = original.and_then(|t| t.get("id")).and_then(Tag::as_str)
            == Some("minecraft:comparator");
        let mut tag = if same_id {
            original
                .cloned()
                .unwrap_or_else(|| Tag::Compound(Vec::new()))
        } else {
            Tag::Compound(Vec::new())
        };
        tag.set(
            "id",
            Tag::String("minecraft:comparator".to_string()),
        );
        tag.set("x", Tag::Int(x));
        tag.set("y", Tag::Int(world_y));
        tag.set("z", Tag::Int(z));
        tag.set(OUTPUT_SIGNAL_KEY, Tag::Int(state.output_signal));
        tag
    }

    /// `ComparatorBlockEntity.load` : `OutputSignal` Int (absent = 0).
    pub fn from_anvil(tag: &Tag) -> Self {
        Self {
            output_signal: tag.get(OUTPUT_SIGNAL_KEY).and_then(Tag::as_i32).unwrap_or(0),
        }
    }
}

/// Met à jour le block entity comparateur **s'il existe déjà** à `pos`.
///
/// Appelé par les chemins redstone de `ComparatorBlock.refreshOutputState` ;
/// aucune entrée n'est créée pour les tests purs (le comparateur posé ou
/// importé a déjà son block entity).
pub fn set_output_signal(pos: Pos, output: i32) -> bool {
    let Ok(mut reg) = super::registry().lock() else {
        return false;
    };
    let changed = match reg.entries.get_mut(&pos) {
        Some(BlockEntity::Comparator(state)) if state.output_signal != output => {
            state.output_signal = output;
            true
        }
        _ => false,
    };
    if changed {
        // Le comparateur n'est pas un type rendu : seule la version de
        // concurrence du registre est mise à jour.
        reg.touch(pos);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparateur_nbt_et_sauvegarde() {
        let mut state = ComparatorState::new();
        assert_eq!(state.output_signal(), 0);
        state.set_output_signal(11);
        let tag = ComparatorState::to_anvil(None, &state, 4, 70, -2);
        assert_eq!(
            tag.get("id").and_then(|t| t.as_str()),
            Some("minecraft:comparator")
        );
        assert_eq!(tag.get("OutputSignal").and_then(Tag::as_i32), Some(11));
        assert_eq!(ComparatorState::from_anvil(&tag), state);
        // Champ inconnu conservé au ré-export.
        let original = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:comparator".into())),
            ("Keep".to_string(), Tag::String("ok".into())),
            ("OutputSignal".to_string(), Tag::Int(3)),
        ]);
        let merged = ComparatorState::to_anvil(Some(&original), &state, 4, 70, -2);
        assert_eq!(merged.get("Keep").and_then(Tag::as_str), Some("ok"));
        assert_eq!(merged.get(OUTPUT_SIGNAL_KEY).and_then(Tag::as_i32), Some(11));
        let mut data = HashMap::new();
        state.save_data(&mut data);
        assert_eq!(ComparatorState::load_data(&data), state);
        assert_eq!(
            ComparatorState::load_data(&HashMap::new()),
            ComparatorState::default()
        );
    }

    #[test]
    fn miroir_redstone_seulement_sur_entree_existante() {
        let pos = (31001, 80, -31001);
        assert!(!set_output_signal(pos, 7));
        super::super::store(pos, BlockEntity::Comparator(ComparatorState::new()));
        assert!(set_output_signal(pos, 7));
        match super::super::get(pos) {
            Some(BlockEntity::Comparator(state)) => assert_eq!(state.output_signal, 7),
            other => panic!("comparateur attendu, obtenu {other:?}"),
        }
        assert!(!set_output_signal(pos, 7));
        super::super::forget(pos);
    }
}
