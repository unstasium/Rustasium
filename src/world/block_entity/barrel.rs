// world/block_entity/barrel.rs - Tonneau (`BarrelBlockEntity`, Minecraft 1.20.1).
//
// Portage de `BarrelBlockEntity` (mcp_reborn/.../block/entity/BarrelBlockEntity.java)
// + `BarrelBlock.use` :
//   · 27 slots (`getContainerSize` = 27, `ChestMenu.threeRows` comme un coffre
//     simple) — mêmes règles de clic/shift-clic (`AbstractContainerMenu`) ;
//   · `RandomizableContainerBlockEntity` : `LootTable` optionnelle, tirée à la
//     première ouverture (`unpackLootTable`) puis effacée ;
//   · `BarrelBlockEntity` **n'a pas de `serverTick`** (seul le couvercle est une
//     animation cliente, `open` du blockstate) : [`BarrelState::tick`] est un
//     no-op documenté.
//
// ── Table de butin (documenté) ───────────────────────────────────────────────
// Il **n'existe pas** de table `chests/barrel` dans `loot_tables/` : la table
// `blocks/barrel.json` est le **drop du bloc** (le tonneau lui-même). Les
// tonneaux des structures Vanilla (avant-poste pillard, épaves, villages…)
// portent leur butin par **NBT** (`BlockEntityTag.LootTable` = `chests/<structure>`,
// ex. `chests/pillager_outpost`, `chests/shipwreck_supply`,
// `chests/village/village_fisher`), exactement comme les coffres.
// Le moteur réutilise la carte d'attente position→table des coffres
// (`pending_loot`, `set_pending_chest_loot` : le nom historique couvre les
// conteneurs randomisables) ; le worldgen qui poserait un tonneau de structure
// appelle `set_pending_chest_loot(pos, "chests/<structure>")`, puis l'ouverture
// ou la casse tire la table (`unpack_loot`).
//
// Le tick générique vit dans le registre (`world::block_entity::tick_all`) ;
// l'ouverture passe par `App::open_barrel` (même menu que le coffre simple).

use crate::inventory::ItemStack;
use super::Pos;

/// Slots d'un tonneau (`BarrelBlockEntity.getContainerSize`).
pub const BARREL_SLOTS: usize = 27;

/// Id Prismarine de `minecraft:barrel` (`None` si les données ne sont pas
/// chargées — aucun repli numérique inventé).
pub fn barrel_block_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("barrel")
}

/// Vrai si l'id de bloc est un tonneau (comparaison par nom Prismarine).
pub fn is_barrel_block(id: u16) -> bool {
    crate::minecraft_data::block_name(id) == "barrel"
}

/// État d'un tonneau : 27 slots + table de butin en attente
/// (`RandomizableContainerBlockEntity.lootTable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarrelState {
    pub slots: [ItemStack; BARREL_SLOTS],
    /// Index **stable** de la table (`minecraft_data::loot`), tirée à la
    /// première ouverture puis effacée ; `None` = tonneau normal.
    pub loot_table: Option<u16>,
    /// `RandomizableContainerBlockEntity.lootTableSeed` : graine du tirage
    /// (`0` = RNG du monde ; non nulle → RNG dérivé déterministe, comme
    /// `LootTable.getRandomItems(..., seed)`).
    pub loot_table_seed: i64,
}

impl Default for BarrelState {
    fn default() -> Self {
        Self::single()
    }
}

impl BarrelState {
    /// Tonneau vide (posé par le joueur ou déjà tiré).
    pub fn single() -> Self {
        Self {
            slots: [ItemStack::EMPTY; BARREL_SLOTS],
            loot_table: None,
            loot_table_seed: 0,
        }
    }

    /// Le tonneau est-il vide ?
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_empty())
    }

    /// Première pile non vide.
    pub fn first_non_empty(&self) -> Option<usize> {
        self.slots.iter().position(|s| !s.is_empty())
    }

    /// Vide les 27 slots et retourne les piles non vides (drop à la casse).
    pub fn drain(&mut self) -> Vec<ItemStack> {
        let mut out = Vec::new();
        for slot in self.slots.iter_mut() {
            if !slot.is_empty() {
                out.push(*slot);
                *slot = ItemStack::EMPTY;
            }
        }
        out
    }

    /// `BarrelBlockEntity` n'a pas de `serverTick` : no-op documenté.
    pub fn tick(&mut self) {}

    /// `RandomizableContainerBlockEntity.unpackLootTable` : tire la table si
    /// elle est en attente et le tonneau vide, puis l'efface (une seule fois,
    /// même si le tirage ne remplit rien). Même logique que
    /// [`super::ChestState::unpack_loot`]. Retourne `true` si un tirage a eu
    /// lieu.
    pub fn unpack_loot(&mut self, rng: &mut u32) -> bool {
        self.unpack_loot_with_luck(0.0, rng)
    }

    /// Variante avec la chance du joueur (`RandomizableContainerBlockEntity.
    /// unpackLootTable` : `withLuck(player.getLuck())`).
    pub fn unpack_loot_with_luck(&mut self, luck: f32, rng: &mut u32) -> bool {
        self.unpack_loot_with_luck_at(None, luck, rng)
    }

    /// Variante avec position du block entity : les métadonnées produites par
    /// la table de butin (`ItemMeta` : enchantements, nom, potion, ragoût,
    /// instrument, fumage…) sont écrites dans la table latérale `pos`.
    pub fn unpack_loot_with_luck_at(
        &mut self,
        pos: Option<Pos>,
        luck: f32,
        rng: &mut u32,
    ) -> bool {
        self.unpack_loot_with_luck_at_resolved(pos, luck, rng, None)
    }

    /// Variante complète : `resolver` résout `exploration_map` (monde + cartes).
    pub fn unpack_loot_with_luck_at_resolved(
        &mut self,
        pos: Option<Pos>,
        luck: f32,
        rng: &mut u32,
        resolver: Option<&crate::minecraft_data::loot::ExplorationMapResolver<'_>>,
    ) -> bool {
        let Some(index) = self.loot_table.take() else {
            return false;
        };
        if !self.is_empty() {
            return false;
        }
        let seed = self.loot_table_seed;
        self.loot_table_seed = 0;
        let mut ctx = crate::minecraft_data::loot::LootContext::bare()
            .with_luck(luck)
            .with_meta_functions();
        if let Some(resolver) = resolver {
            ctx = ctx.with_exploration_map(resolver);
        }
        // `withOptionalRandomSeed(seed)` : une graine non nulle crée un RNG
        // dédié sans consommer celui du monde ; 0 garde le RNG ambiant.
        let mut local = if seed != 0 {
            crate::world::block_entity::brushable::seed_to_rng(seed)
        } else {
            *rng
        };
        let drops = crate::minecraft_data::loot::roll_drops_index(index, &ctx, &mut local);
        let metas = crate::minecraft_data::loot::fill_slots_drops(&mut self.slots, drops, &mut local);
        if seed == 0 {
            *rng = local;
        }
        if let Some(pos) = pos {
            crate::container::store_block_entity_meta(pos, metas);
        }
        true
    }

    /// Répartit des piles dans les 27 slots (`LootTable.fill` simplifié, mêmes
    /// règles que `ChestState::fill` : empiler puis première case vide).
    pub fn fill(&mut self, stacks: Vec<ItemStack>) {
        for stack in stacks {
            if stack.is_empty() {
                continue;
            }
            let mut remaining = stack.count as u32;
            for slot in self.slots.iter_mut() {
                if remaining == 0 {
                    break;
                }
                if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
                    let space = (crate::inventory::MAX_STACK - slot.count) as u32;
                    let moved = remaining.min(space);
                    slot.count += moved as u8;
                    remaining -= moved;
                }
            }
            let mut stack = stack;
            while remaining > 0 {
                let Some(i) = self.slots.iter().position(|s| s.is_empty()) else {
                    break;
                };
                let moved = remaining.min(crate::inventory::MAX_STACK as u32);
                stack.count = moved as u8;
                self.slots[i] = stack;
                remaining -= moved;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn barrel_has_27_slots_and_drains() {
        let mut b = BarrelState::single();
        assert_eq!(b.slots.len(), BARREL_SLOTS);
        assert!(b.is_empty());
        b.slots[0] = ItemStack::new(1, 64);
        b.slots[26] = ItemStack::new(9, 2);
        assert_eq!(b.first_non_empty(), Some(0));
        let dropped = b.drain();
        assert_eq!(dropped, vec![ItemStack::new(1, 64), ItemStack::new(9, 2)]);
        assert!(b.is_empty() && b.drain().is_empty());
    }

    /// `loot_tables/blocks/barrel.json` est le drop du **bloc** ; il n'y a pas
    /// de table `chests/barrel` — un tonneau de structure porte
    /// `chests/<structure>` (NBT) et le tirage est paresseux, une seule fois.
    #[test]
    fn structure_barrel_loot_is_lazy_and_unpacked_once() {
        data();
        assert!(
            crate::minecraft_data::loot::index_of("chests/barrel").is_none(),
            "pas de table chests/barrel (documenté)"
        );
        let index = crate::minecraft_data::loot::index_of("chests/pillager_outpost")
            .expect("table de l'avant-poste");
        let mut b = BarrelState::single();
        b.loot_table = Some(index);
        let mut rng = 0x1234_5678u32;
        assert!(b.unpack_loot(&mut rng));
        assert_eq!(b.loot_table, None, "table effacée après tirage");
        let filled = b.slots.iter().filter(|s| !s.is_empty()).count();
        assert!(filled > 0, "avant-poste : butin tiré ({filled} piles)");
        assert!(!b.unpack_loot(&mut rng), "pas de second tirage");
        // Un tonneau non vide ne consomme pas sa table (tirage différé).
        let mut b2 = BarrelState::single();
        b2.loot_table = Some(index);
        b2.slots[3] = ItemStack::new(1, 1);
        assert!(!b2.unpack_loot(&mut rng));
        assert_eq!(
            b2.loot_table, None,
            "Vanilla efface la table dans tous les cas"
        );
    }

    #[test]
    fn barrel_block_predicate_matches_by_name() {
        data();
        assert!(is_barrel_block(
            crate::minecraft_data::id_by_name("barrel").unwrap()
        ));
        assert!(!is_barrel_block(crate::world::chunk::BLOCK_FURNACE));
        assert_eq!(
            barrel_block_id(),
            crate::minecraft_data::id_by_name("barrel")
        );
    }
}
