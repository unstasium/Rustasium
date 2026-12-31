// world/block_entity/pending_loot.rs - Tables de butin des coffres de structures.
//
// Le générateur de structures écrit ses coffres dans le chunk **avant** que le
// monde ne soit jouable ; à ce moment aucun `BlockEntity` n'existe pour eux.
// Vanilla stocke la table dans le `ChestBlockEntity` posé au worldgen
// (`ChestBlockEntity.setLootTable(loot, random.nextLong())`) et le contenu est
// tiré à la première ouverture (`RandomizableContainerBlockEntity.
// unpackLootTable`).
//
// Le moteur reprend ce modèle avec une **carte d'attente globale** indexée par
// position absolue :
//   · le placement d'une structure appelle
//     [`set_pending_chest_loot`] (via `StructureWorld::set_chest_loot`) ;
//   · `take_chest` / `drop_at` transfèrent la table dans le `ChestState` à la
//     première ouverture (ou au drop du bloc), puis la tirent.
//
// Les tables sont stockées en **index stable** (`minecraft_data::loot`), le
// même que celui persisté dans `block_entities.json` (`HashMap<String, i64>`
// ne porte que des entiers). Les positions dont le chunk n'est jamais chargé
// restent en attente (quelques octets par coffre) ; un monde rechargé
// repopule la carte en régénérant les chunks (worldgen déterministe).

use std::sync::{Mutex, OnceLock};

use crate::world::world::PosMap;

use super::Pos;

/// Entrée de la carte d'attente : table de butin (index stable) + graine
/// `LootTableSeed` (`0` = tirage au RNG du monde, comme Vanilla quand la
/// graine vaut 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingLoot {
    pub table: u16,
    pub seed: i64,
}

fn pending() -> &'static Mutex<PosMap<PendingLoot>> {
    static PENDING: OnceLock<Mutex<PosMap<PendingLoot>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(PosMap::default()))
}

/// Associe la table `table` (`chests/desert_pyramid`, préfixe `minecraft:`
/// toléré) au coffre de `pos` avec une graine nulle (tirage au RNG du monde).
/// Table inconnue → ignorée (aucune table posée).
pub fn set_pending_chest_loot(pos: Pos, table: &str) {
    set_pending_chest_loot_with_seed(pos, table, 0);
}

/// Variante avec `LootTableSeed` (`RandomizableContainerBlockEntity.
/// setLootTable(loot, random.nextLong())` ou NBT `LootTableSeed`).
pub fn set_pending_chest_loot_with_seed(pos: Pos, table: &str, seed: i64) {
    let Some(index) = crate::minecraft_data::loot::index_of(table) else {
        return;
    };
    if let Ok(mut map) = pending().lock() {
        map.insert(pos, PendingLoot { table: index, seed });
    }
}

/// Retire et retourne l'entrée complète (table + graine) d'un coffre.
pub fn take_pending_chest_loot_entry(pos: Pos) -> Option<PendingLoot> {
    pending().lock().ok().and_then(|mut map| map.remove(&pos))
}

/// Consulte l'entrée complète sans la retirer.
pub fn pending_chest_loot_entry(pos: Pos) -> Option<PendingLoot> {
    pending().lock().ok().and_then(|map| map.get(&pos).copied())
}

/// Retire et retourne la table en attente d'un coffre (index stable).
pub fn take_pending_chest_loot(pos: Pos) -> Option<u16> {
    take_pending_chest_loot_entry(pos).map(|entry| entry.table)
}

/// Consulte la table en attente sans la retirer.
pub fn pending_chest_loot(pos: Pos) -> Option<u16> {
    pending_chest_loot_entry(pos).map(|entry| entry.table)
}

/// Tables en attente dont la position appartient au chunk `(cx, cz)`.
pub fn pending_entries_in_chunk(cx: i32, cz: i32) -> Vec<(Pos, PendingLoot)> {
    let Ok(map) = pending().lock() else {
        return Vec::new();
    };
    map.iter()
        .filter(|(pos, _)| {
            pos.0.div_euclid(16) == cx && pos.2.div_euclid(16) == cz
        })
        .map(|(pos, entry)| (*pos, *entry))
        .collect()
}

/// Nombre de coffres en attente (diagnostic / tests).
pub fn pending_chest_loot_count() -> usize {
    pending().lock().map(|map| map.len()).unwrap_or(0)
}

/// Vide la carte (tests, changement de monde).
pub fn clear_pending_chest_loot() {
    if let Ok(mut map) = pending().lock() {
        map.clear();
    }
}
