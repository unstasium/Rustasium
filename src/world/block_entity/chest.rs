// world/block_entity/chest.rs - Coffre (`ChestBlockEntity`, Minecraft 1.20.1).
//
// Contenu :
//   · `ChestState` : les **27 slots** d'un `ChestBlockEntity` ; un **double
//     coffre** (deux coffres adjacents sur l'axe X, comme `ChestBlock.
//     getContainer` qui combine la paire) partage **54 slots** — le moteur
//     stocke alors une seule `ChestState` de 54 slots à la position
//     **canonique** (la plus à l'ouest), les deux moitiés pointant dessus ;
//   · `canonical_pos` / `is_chest_block` / `chest_block_id` : résolution de la
//     paire et de l'id de bloc Prismarine (`chest`, repli 177).
//
// Vanilla : `ChestBlockEntity` n'a **pas** de `serverTick` ; l'animation du
// couvercle est cliente (`ChestLidController`, `lidAnimateTick`) et le
// compteur d'ouvrants serveur (`ContainerOpenersCounter`) émet
// `blockEvent(1, openCount)` → `triggerEvent(1, count)` →
// `ChestLidController.shouldBeOpen(count > 0)`. Le moteur étant une session
// locale unique, `ChestState` porte directement le `ChestLidController` et son
// compteur d'ouvrants : [`ChestState::tick`] avance le lissage à 20 Hz
// (`openness`/`oOpenness`, pas de 0,1 borné 0..1) et le rendu lit
// [`ChestState::lid_open_at`].
//
// Écarts documentés :
//   · le double coffre est fusionné en un seul `ChestState` (54 slots) à la
//     position canonique : un seul `ChestLidController` pilote les deux
//     moitiés (Vanilla en a un par `ChestBlockEntity`, tous deux ouverts au
//     même rythme par `CompoundContainer.startOpen`) ;
//   · `ContainerOpenersCounter.recheckOpeners` (tick planifié à 5 ticks,
//     plusieurs joueurs) est sans objet avec une session locale unique :
//     `start_open`/`stop_open` tiennent `open_count` et émettent l'événement ;
//   · les sons `block.chest.open`/`close` restent joués par l'app
//     (`App::open_chest`/`close_container`), comme `ChestBlockEntity.playSound`
//     (moitié gauche silencieuse).

use crate::inventory::ItemStack;
use super::Pos;

/// `ChestLidController` (1.20.1) : lissage du couvercle entre l'état fermé
/// (`0.0`) et ouvert (`1.0`), à raison de `0.1F` par tick, avec conservation de
/// la valeur du tick précédent (`oOpenness`) pour l'interpolation au rendu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChestLidController {
    /// `shouldBeOpen` (`triggerEvent(1, count)` → `count > 0`).
    pub should_be_open: bool,
    /// `openness`.
    pub openness: f32,
    /// `oOpenness` (valeur avant le dernier `tickLid`).
    pub o_openness: f32,
}

impl Default for ChestLidController {
    fn default() -> Self {
        Self {
            should_be_open: false,
            openness: 0.0,
            o_openness: 0.0,
        }
    }
}

impl ChestLidController {
    /// `ChestLidController.tickLid` : `oOpenness = openness`, puis ±`0.1F`
    /// borné dans `[0, 1]` selon `shouldBeOpen`.
    pub fn tick_lid(&mut self) {
        self.o_openness = self.openness;
        if !self.should_be_open && self.openness > 0.0 {
            self.openness = (self.openness - 0.1).max(0.0);
        } else if self.should_be_open && self.openness < 1.0 {
            self.openness = (self.openness + 0.1).min(1.0);
        }
    }

    /// `ChestLidController.getOpenness(partial)` : `Mth.lerp(partial,
    /// oOpenness, openness)`.
    pub fn get_openness(&self, partial: f32) -> f32 {
        self.o_openness + (self.openness - self.o_openness) * partial
    }

    /// `ChestLidController.shouldBeOpen`.
    pub fn should_be_open(&mut self, open: bool) {
        self.should_be_open = open;
    }
}

/// Slots d'un coffre simple (`ChestBlockEntity` : 27).
pub const CHEST_SLOTS: usize = 27;
/// Slots d'un double coffre (2 × 27, comme le `CompoundContainer` Vanilla).
pub const DOUBLE_CHEST_SLOTS: usize = 54;

/// Id Prismarine de `minecraft:chest` (repli documenté si les données
/// Prismarine ne sont pas chargées : index de `blocks.json` 1.20).
pub fn chest_block_id() -> u16 {
    crate::minecraft_data::id_by_name("chest").unwrap_or(177)
}

/// Id Prismarine de `minecraft:trapped_chest` (`TrappedChestBlockEntity`, qui
/// étend `ChestBlockEntity` : même état `ChestState`, même inventaire 27
/// slots). Repli documenté sur `chest_block_id()` si les données Prismarine ne
/// sont pas chargées.
pub fn trapped_chest_block_id() -> u16 {
    crate::minecraft_data::id_by_name("trapped_chest").unwrap_or_else(chest_block_id)
}

/// Vrai si l'id de bloc est un coffre piégé.
pub fn is_trapped_chest_block(id: u16) -> bool {
    id == trapped_chest_block_id()
}

/// Vrai si l'id de bloc est un coffre (`chest` ou `trapped_chest`).
///
/// `TrappedChestBlockEntity` hérite de `ChestBlockEntity` : le moteur les
/// partage dans `ChestState` (l'id Java d'origine est conservé au moment de
/// l'export Anvil, cf. `app/java_import.rs`).
pub fn is_chest_block(id: u16) -> bool {
    id == chest_block_id() || is_trapped_chest_block(id)
}

/// Moitié voisine d'un coffre sur l'axe X (la paire se forme comme
/// `ChestBlock.getContainer`), lue via `block_at` **sans prendre le verrou du
/// monde**. Utilisé par `open_chest` et par la casse, qui tient déjà ce verrou
/// (un second `lock()` sur le même `Mutex` figerait le jeu).
pub fn find_partner(
    pos: (i32, i32, i32),
    block_at: impl Fn(i32, i32, i32) -> u16,
) -> Option<(i32, i32, i32)> {
    // Vanilla ne combine pas un `chest` avec un `trapped_chest` (types de
    // block entity distincts). Si le bloc courant est connu, la moitié
    // voisine doit être de la même famille ; les appelants synthétiques (bloc
    // courant absent) gardent l'ancienne tolérance.
    let current = block_at(pos.0, pos.1, pos.2);
    let same_family = |neighbor: u16| {
        if current == 0 || !is_chest_block(current) {
            is_chest_block(neighbor)
        } else if is_trapped_chest_block(current) {
            is_trapped_chest_block(neighbor)
        } else {
            neighbor == chest_block_id()
        }
    };
    for dx in [-1i32, 1] {
        let n = (pos.0 + dx, pos.1, pos.2);
        if same_family(block_at(n.0, n.1, n.2)) {
            return Some(n);
        }
    }
    None
}

/// Position canonique d'un coffre (simple ou moitié de couple) : la plus à
/// l'ouest (`min x`). C'est la clé du registre pour un double coffre.
pub fn canonical_pos(pos: (i32, i32, i32), partner: Option<(i32, i32, i32)>) -> (i32, i32, i32) {
    match partner {
        Some(p) if p.0 < pos.0 => p,
        _ => pos,
    }
}

/// État d'un coffre : 27 slots (simple) ou 54 (double coffre).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChestState {
    /// Toujours 54 emplacements ; seuls les `slot_count()` premiers sont
    /// accessibles (`ChestBlock.getContainer` : un double coffre expose les
    /// deux moitiés, un simple seulement la sienne).
    pub slots: [ItemStack; DOUBLE_CHEST_SLOTS],
    /// Le coffre est-il une moitié de double coffre (54 slots partagés) ?
    pub double: bool,
    /// `RandomizableContainerBlockEntity.lootTable` : index **stable** de la
    /// table de butin en attente (`minecraft_data::loot`), tirée à la première
    /// ouverture puis effacée (`unpackLootTable`). `None` = coffre normal
    /// (posé par le joueur, déjà tiré, ou sans table).
    pub loot_table: Option<u16>,
    /// `RandomizableContainerBlockEntity.lootTableSeed` : graine du tirage
    /// (`0` = RNG du monde ; non nulle → RNG dérivé déterministe, comme
    /// `LootTable.getRandomItems(..., seed)`).
    pub loot_table_seed: i64,
    /// `ChestBlockEntity.chestLidController` (animation cliente, non
    /// persistée).
    pub lid: ChestLidController,
    /// `ContainerOpenersCounter.openCount` (non persisté ; session locale).
    pub open_count: i32,
}

impl Default for ChestState {
    fn default() -> Self {
        Self::single()
    }
}

impl ChestState {
    /// Coffre simple : 27 slots.
    pub fn single() -> Self {
        Self {
            slots: [ItemStack::EMPTY; DOUBLE_CHEST_SLOTS],
            double: false,
            loot_table: None,
            loot_table_seed: 0,
            lid: ChestLidController::default(),
            open_count: 0,
        }
    }

    /// Double coffre : 54 slots partagés.
    pub fn double() -> Self {
        Self {
            double: true,
            ..Self::single()
        }
    }

    /// Nombre de slots accessibles (27 ou 54).
    pub fn slot_count(&self) -> usize {
        if self.double {
            DOUBLE_CHEST_SLOTS
        } else {
            CHEST_SLOTS
        }
    }

    /// Le coffre est-il vide (slots accessibles) ?
    pub fn is_empty(&self) -> bool {
        self.slots[..self.slot_count()].iter().all(|s| s.is_empty())
    }

    /// Première pile non vide parmi les slots accessibles.
    pub fn first_non_empty(&self) -> Option<usize> {
        (0..self.slot_count()).find(|&i| !self.slots[i].is_empty())
    }

    /// Vide les slots **accessibles** et retourne les piles non vides (drop du
    /// contenu à la casse, dans l'ordre des slots). Les 27 slots masqués d'un
    /// coffre simple ne sont jamais touchés : un état importé/sauvegardé peut
    /// en contenir, ils n'appartiennent pas à ce coffre.
    pub fn drain(&mut self) -> Vec<ItemStack> {
        let mut out = Vec::new();
        let n = self.slot_count();
        for slot in self.slots[..n].iter_mut() {
            if !slot.is_empty() {
                out.push(*slot);
                *slot = ItemStack::EMPTY;
            }
        }
        out
    }

    /// Réintègre les 27 slots **masqués** (moitié est d'un ancien double
    /// coffre) dans les 27 slots accessibles d'un coffre simple : empile les
    /// piles identiques (même métadonnée), puis remplit les cases libres.
    /// `metas` est la table latérale des 54 slots (enchantements, nom…), déplacée
    /// avec les piles. Retourne les piles qui n'ont pas trouvé de place (le
    /// trop-plein tombe au sol). Utilisé quand une moitié orpheline est
    /// ouverte : elle ne doit ni être perdue ni rester inaccessible.
    pub fn collapse_hidden_with_meta(
        &mut self,
        metas: &mut [Option<crate::minecraft_data::ItemMeta>; DOUBLE_CHEST_SLOTS],
    ) -> Vec<(ItemStack, Option<crate::minecraft_data::ItemMeta>)> {
        let mut overflow = Vec::new();
        for src in CHEST_SLOTS..DOUBLE_CHEST_SLOTS {
            let stack = self.slots[src];
            if stack.is_empty() {
                continue;
            }
            let meta = metas[src].take();
            self.slots[src] = ItemStack::EMPTY;
            let mut remaining = stack.count as u32;
            // Piles identiques d'abord (même NBT : deux épées enchantées
            // différentes ne fusionnent pas).
            for dst in 0..CHEST_SLOTS {
                if remaining == 0 {
                    break;
                }
                let slot = self.slots[dst];
                if slot.same_kind(stack)
                    && slot.count < crate::inventory::MAX_STACK
                    && metas[dst] == meta
                {
                    let space = (crate::inventory::MAX_STACK - slot.count) as u32;
                    let moved = remaining.min(space);
                    self.slots[dst].count += moved as u8;
                    remaining -= moved;
                }
            }
            while remaining > 0 {
                let Some(dst) = (0..CHEST_SLOTS).find(|&i| self.slots[i].is_empty()) else {
                    break;
                };
                let moved = remaining.min(crate::inventory::MAX_STACK as u32);
                let mut part = stack;
                part.count = moved as u8;
                self.slots[dst] = part;
                metas[dst] = meta.clone();
                remaining -= moved;
            }
            if remaining > 0 {
                let mut part = stack;
                part.count = remaining as u8;
                overflow.push((part, meta));
            }
        }
        overflow
    }

    /// Un pas de 20 Hz : `ChestBlockEntity` n'a pas de `serverTick` Vanilla,
    /// mais le ticker client `lidAnimateTick` appelle
    /// `chestLidController.tickLid()` pour chaque coffre chargé — c'est ce
    /// lissage que le moteur unifié avance ici.
    pub fn tick(&mut self) {
        self.lid.tick_lid();
    }

    /// `ChestBlockEntity.triggerEvent(id, param)` : `id == 1` →
    /// `chestLidController.shouldBeOpen(param > 0)`. Retourne `true` si
    /// l'événement est consommé.
    pub fn trigger_event(&mut self, id: i32, param: i32) -> bool {
        if id == 1 {
            self.lid.should_be_open(param > 0);
            true
        } else {
            false
        }
    }

    /// `ChestBlockEntity.startOpen` : incrémente `openCount` puis émet
    /// `blockEvent(1, openCount)` (`signalOpenCount`).
    pub fn start_open(&mut self) {
        self.open_count = self.open_count.saturating_add(1);
        self.trigger_event(1, self.open_count);
    }

    /// `ChestBlockEntity.stopOpen` : décrémente `openCount` puis émet
    /// `blockEvent(1, openCount)`.
    pub fn stop_open(&mut self) {
        self.open_count = (self.open_count - 1).max(0);
        self.trigger_event(1, self.open_count);
    }

    /// `ChestBlockEntity.getOpenNess(partialTicks)` :
    /// `chestLidController.getOpenness(partial)`.
    pub fn lid_open_at(&self, partial: f32) -> f32 {
        self.lid.get_openness(partial)
    }

    /// `RandomizableContainerBlockEntity.unpackLootTable` : si une table est
    /// en attente et le coffre **vide**, la tire (RNG du jeu) puis efface la
    /// table (Vanilla tire une seule fois, même si le tirage ne remplit rien).
    /// Retourne `true` si un tirage a eu lieu.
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
        // Seuls les slots accessibles du coffre (27 simple, 54 double)
        // reçoivent le butin (`ChestBlock.getContainer`).
        let accessible = self.slot_count();
        let mut metas = crate::minecraft_data::loot::fill_slots_drops(
            &mut self.slots[..accessible],
            drops,
            &mut local,
        );
        metas.resize(self.slots.len(), None);
        if seed == 0 {
            *rng = local;
        }
        if let Some(pos) = pos {
            crate::container::store_block_entity_meta(pos, metas);
        }
        true
    }

    /// Répartit des piles dans le coffre (`LootTable.fill` simplifié) :
    /// complète d'abord les piles de même item (≤ 64), puis remplit les
    /// premiers slots libres.
    pub fn fill(&mut self, stacks: Vec<ItemStack>) {
        let n = self.slot_count();
        for stack in stacks {
            if stack.is_empty() {
                continue;
            }
            let mut remaining = stack.count as u32;
            for i in 0..n {
                if remaining == 0 {
                    break;
                }
                let slot = &mut self.slots[i];
                if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
                    let space = (crate::inventory::MAX_STACK - slot.count) as u32;
                    let moved = remaining.min(space);
                    slot.count += moved as u8;
                    remaining -= moved;
                }
            }
            let mut stack = stack;
            while remaining > 0 {
                let Some(slot) = (0..n).find(|&i| self.slots[i].is_empty()) else {
                    break;
                };
                let moved = remaining.min(crate::inventory::MAX_STACK as u32);
                stack.count = moved as u8;
                self.slots[slot] = stack;
                remaining -= moved;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_chest_has_27_slots_double_has_54() {
        let single = ChestState::single();
        assert_eq!(single.slot_count(), CHEST_SLOTS);
        assert!(!single.double);
        assert!(single.is_empty());

        let double = ChestState::double();
        assert_eq!(double.slot_count(), DOUBLE_CHEST_SLOTS);
        assert!(double.double);
        assert_eq!(double.slots.len(), 54);
        // Les 27 slots « cachés » d'un coffre simple restent inaccessibles :
        // y écrire ne rend pas le coffre non vide.
        let mut s = ChestState::single();
        s.slots[40] = ItemStack::new(1, 3);
        assert!(s.is_empty(), "slot 40 hors d'un coffre simple");
        assert_eq!(s.first_non_empty(), None);
    }

    #[test]
    fn find_partner_west_first_without_world_lock() {
        let chest = chest_block_id();
        let air = crate::world::chunk::BLOCK_AIR;
        // Moitié ouest trouvée en premier.
        assert_eq!(
            find_partner((10, 64, 3), |x, _, _| if x == 9 { chest } else { air }),
            Some((9, 64, 3))
        );
        // Puis l'est.
        assert_eq!(
            find_partner((10, 64, 3), |x, _, _| if x == 11 { chest } else { air }),
            Some((11, 64, 3))
        );
        // Pas de paire sur l'axe Z.
        assert_eq!(
            find_partner((10, 64, 3), |_, _, z| if z == 4 { chest } else { air }),
            None
        );
        // Un coffre piégé ne se combine pas avec un coffre normal (et
        // inversement), mais deux coffres piégés voisins forment un couple.
        let trapped = trapped_chest_block_id();
        assert_eq!(
            find_partner((10, 64, 3), |x, _, _| {
                if x == 10 {
                    trapped
                } else if x == 9 || x == 11 {
                    chest
                } else {
                    air
                }
            }),
            None,
            "trapped_chest + chest ne se combinent pas"
        );
        assert_eq!(
            find_partner((10, 64, 3), |x, _, _| {
                if x == 10 || x == 9 {
                    trapped
                } else {
                    air
                }
            }),
            Some((9, 64, 3)),
            "deux coffres piégés se combinent"
        );
        assert_eq!(
            find_partner((10, 64, 3), |x, _, _| {
                if x == 10 {
                    chest
                } else if x == 11 {
                    trapped
                } else {
                    air
                }
            }),
            None,
            "chest + trapped_chest ne se combinent pas"
        );
    }

    #[test]
    fn canonical_pos_is_westmost() {
        assert_eq!(canonical_pos((10, 64, 3), None), (10, 64, 3));
        assert_eq!(canonical_pos((10, 64, 3), Some((9, 64, 3))), (9, 64, 3));
        assert_eq!(canonical_pos((10, 64, 3), Some((11, 64, 3))), (10, 64, 3));
    }

    #[test]
    fn drain_empties_all_slots_and_returns_stacks() {
        let mut c = ChestState::double();
        c.slots[0] = ItemStack::new(1, 64);
        c.slots[53] = ItemStack::new(9, 2);
        let dropped = c.drain();
        assert_eq!(dropped, vec![ItemStack::new(1, 64), ItemStack::new(9, 2)]);
        assert!(c.is_empty());
        assert!(c.drain().is_empty());
    }

    /// Un coffre **simple** ne draine que ses 27 slots accessibles : les slots
    /// 27..54 (état importé d'un ancien double coffre, fusion en attente) ne
    /// doivent pas être jetés comme s'ils faisaient partie du coffre.
    #[test]
    fn drain_single_chest_skips_hidden_slots() {
        let mut c = ChestState::single();
        c.slots[0] = ItemStack::new(1, 3);
        c.slots[30] = ItemStack::new(9, 7);
        let dropped = c.drain();
        assert_eq!(dropped, vec![ItemStack::new(1, 3)]);
        assert!(c.slots[0].is_empty());
        assert_eq!(c.slots[30], ItemStack::new(9, 7), "slot masqué conservé");
        assert!(c.is_empty(), "les slots masqués ne comptent pas");
    }

    /// Moitié orpheline : les 27 slots masqués sont repliés dans les slots
    /// accessibles (empilement puis cases libres), métadonnées comprises, et
    /// le trop-plein est retourné.
    #[test]
    fn collapse_hidden_reintroduces_orphan_half() {
        let mut c = ChestState::double();
        c.double = false;
        c.slots[0] = ItemStack::new(1, 60);
        c.slots[30] = ItemStack::new(1, 10);
        c.slots[31] = ItemStack::new(9, 5);
        let mut metas: [Option<crate::minecraft_data::ItemMeta>; DOUBLE_CHEST_SLOTS] =
            std::array::from_fn(|_| None);
        metas[31] = Some(crate::minecraft_data::ItemMeta {
            custom_name: Some("Témoin".into()),
            ..Default::default()
        });
        let overflow = c.collapse_hidden_with_meta(&mut metas);
        assert!(overflow.is_empty(), "place suffisante");
        assert_eq!(c.slots[0].count, 64, "empilé");
        assert_eq!(c.slots[1].count, 6, "reste de la pile");
        assert_eq!(c.slots[2], ItemStack::new(9, 5), "case libre");
        assert_eq!(
            metas[2].as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Témoin"),
            "métadonnée déplacée avec la pile"
        );
        assert!(metas[31].is_none());
        assert!(c.slots[27..].iter().all(|s| s.is_empty()));
    }

    #[test]
    fn chest_lid_controller_lisse_par_pas_de_0_1_et_interpole() {
        let mut lid = ChestLidController::default();
        assert_eq!(lid.get_openness(0.0), 0.0);
        lid.should_be_open(true);
        // 1er tick : oOpenness=0, openness=0.1.
        lid.tick_lid();
        assert!((lid.o_openness - 0.0).abs() < 1e-6);
        assert!((lid.openness - 0.1).abs() < 1e-6);
        assert!((lid.get_openness(0.0) - 0.0).abs() < 1e-6);
        assert!((lid.get_openness(0.5) - 0.05).abs() < 1e-6);
        assert!((lid.get_openness(1.0) - 0.1).abs() < 1e-6);
        // 9 ticks de plus : 1.0 exactement (clamp).
        for _ in 0..9 {
            lid.tick_lid();
        }
        assert!((lid.openness - 1.0).abs() < 1e-6);
        assert!((lid.o_openness - 0.9).abs() < 1e-6);
        lid.tick_lid();
        assert_eq!(lid.openness, 1.0);
        assert_eq!(lid.o_openness, 1.0);
        // Fermeture : 10 ticks pour revenir à 0, borné.
        lid.should_be_open(false);
        for _ in 0..10 {
            lid.tick_lid();
        }
        assert!(lid.openness.abs() < 1e-6);
        lid.tick_lid();
        assert_eq!(lid.openness, 0.0);
        assert_eq!(lid.o_openness, 0.0);
    }

    #[test]
    fn chest_trigger_event_et_open_count_pilotent_le_couvercle() {
        let mut chest = ChestState::single();
        assert!(!chest.trigger_event(2, 1), "id inconnu ignoré");
        chest.start_open();
        assert_eq!(chest.open_count, 1);
        assert!(chest.lid.should_be_open);
        chest.tick();
        assert!((chest.lid_open_at(1.0) - 0.1).abs() < 1e-6);
        chest.stop_open();
        assert_eq!(chest.open_count, 0);
        assert!(!chest.lid.should_be_open);
        chest.tick();
        assert!(chest.lid_open_at(1.0).abs() < 1e-6);
        // `blockEvent(1, n)` : n > 0 ouvre, n <= 0 ferme.
        assert!(chest.trigger_event(1, 3));
        assert!(chest.lid.should_be_open);
        assert!(chest.trigger_event(1, 0));
        assert!(!chest.lid.should_be_open);
    }

    #[test]
    fn chest_block_id_resolves_when_data_loaded() {
        if crate::minecraft_data::init() {
            assert_eq!(
                chest_block_id(),
                crate::minecraft_data::id_by_name("chest").unwrap()
            );
            assert!(is_chest_block(chest_block_id()));
            assert!(is_chest_block(trapped_chest_block_id()));
            assert!(is_trapped_chest_block(trapped_chest_block_id()));
            assert!(!is_trapped_chest_block(chest_block_id()));
            assert!(!is_chest_block(crate::world::chunk::BLOCK_FURNACE));
        }
    }
}
