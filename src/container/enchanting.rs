// container/enchanting.rs - Logique pure de la table d'enchantement.
//
// Portage fidèle de `EnchantmentMenu` / `EnchantmentHelper` (Minecraft Java
// 1.20.1) sans aucune dépendance UI :
//   · deux entrées : l'item à enchanter et le lapis-lazuli ;
//   · trois offres générées à partir de la puissance des bibliothèques et
//     d'une graine déterministe ;
//   · coût en niveaux (`getEnchantmentCost`, offre 0/1/2, remise à 0 quand
//     `cost < slot + 1`) et coût en lapis (1, 2 ou 3 selon l'emplacement) ;
//   · application d'une offre (consomme lapis + niveaux, garde l'item).
//
// Formules Vanilla reprises, dans l'ordre exact des appels au RNG :
//   · `getEnchantmentCost` : `j = nextInt(8) + 1 + (power >> 1) +
//     nextInt(power + 1)`, puis `j / 3` (offre 0), `j * 2 / 3 + 1` (offre 1),
//     `max(j, power * 2)` (offre 2), `power` plafonné à 15 ;
//   · `selectEnchantment` : bonus `1 + nextInt(i/4+1) + nextInt(i/4+1)`,
//     `f = (nextFloat() + nextFloat() - 1) * 0.15`,
//     `level = round(level + level * f)` borné à `[1, MAX]`, puis tirage
//     pondéré (`WeightedRandom`) et boucle `nextInt(50) <= level` ;
//   · `getAvailableEnchantmentResults` : filtre trésor / découvrable /
//     catégorie, niveau retenu par `getMinCost`/`getMaxCost` ;
//   · `EnchantmentMenu.getEnchantmentList` : graine `seed + slot`, et retrait
//     d'un enchantement au hasard pour un livre (`list.size() > 1`).
//
// Le RNG est le `LegacyRandomSource` de Java (LCG 48 bits, `nextInt` avec
// rejet), ce qui rend les offres identiques à Vanilla pour une même graine.
//
// Les enchantements appliqués sont fusionnés dans
// [`EnchantingState::item_meta`] (table latérale `ItemMeta`) : ils suivent
// l'item à sa sortie de la table sans changer `ItemStack` (qui reste `Copy`).

use crate::inventory::ItemStack;
use crate::minecraft_data::{
    all_enchantments, can_enchant, get_max_cost, get_min_cost, ItemMeta,
};

/// Emplacement de l'item à enchanter.
pub const SLOT_ITEM: usize = 0;
/// Emplacement du lapis-lazuli.
pub const SLOT_LAPIS: usize = 1;
/// Nombre d'offres de la table.
pub const OFFER_COUNT: usize = 3;
/// Nombre maximal de bibliothèques pris en compte.
pub const MAX_BOOKSHELVES: i32 = 15;
/// Valeur de `EnchantmentMenu.enchantClue`/`levelClue` quand aucun indice
/// n'est disponible (`-1` en Vanilla).
pub const CLUE_NONE: i32 = -1;

/// Un enchantement appliqué à un item, avec son niveau.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnchantmentInstance {
    /// Nom court Vanilla (`sharpness`, `protection`…).
    pub id: String,
    /// Niveau (1 = I).
    pub level: i32,
}

impl EnchantmentInstance {
    /// Construit une instance, niveau borné à au moins 1.
    pub fn new(id: impl Into<String>, level: i32) -> Self {
        Self {
            id: id.into(),
            level: level.max(1),
        }
    }
}

/// Une des trois offres proposées par la table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnchantingOffer {
    /// Emplacement de l'offre (0, 1 ou 2).
    pub slot: usize,
    /// Coût en niveaux du joueur (1..=30).
    pub power: i32,
    /// Lapis consommé (`slot + 1` en Vanilla).
    pub lapis_cost: u8,
    /// Enchantements accordés par l'offre (vide si aucun compatible).
    pub enchantments: Vec<EnchantmentInstance>,
}

impl EnchantingOffer {
    /// Vrai si l'offre accorde au moins un enchantement.
    pub fn is_empty(&self) -> bool {
        self.enchantments.is_empty()
    }
}

/// État complet de la table d'enchantement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnchantingState {
    /// Item à enchanter (slot 0).
    pub item: ItemStack,
    /// Métadonnées NBT de l'item à enchanter (enchantements préexistants,
    /// nom, durabilité) — table latérale, `ItemStack` reste `Copy`.
    pub item_meta: Option<ItemMeta>,
    /// Lapis-lazuli disponible (slot 1).
    pub lapis: ItemStack,
    /// Nombre de bibliothèques valides autour de la table.
    pub bookshelves: usize,
    /// Graine de la table (`EnchantmentMenu.enchantmentSeed`).
    pub seed: i64,
    /// Niveaux d'expérience du joueur.
    pub levels: i32,
    /// Mode créatif : les niveaux ne sont pas consommés.
    pub creative: bool,
    /// Offres courantes.
    pub offers: [Option<EnchantingOffer>; OFFER_COUNT],
    /// Enchantements appliqués à `item` (faute de NBT sur `ItemStack`).
    pub applied: Vec<EnchantmentInstance>,
    /// Indice d'enchantement de chaque offre (`EnchantmentMenu.enchantClue`,
    /// index dans le registre, `-1` si aucun indice).
    pub enchant_clue: [i32; OFFER_COUNT],
    /// Niveau de l'indice de chaque offre (`EnchantmentMenu.levelClue`, `-1`
    /// si aucun indice).
    pub level_clue: [i32; OFFER_COUNT],
}

impl Default for EnchantingState {
    fn default() -> Self {
        Self::new()
    }
}

impl EnchantingState {
    /// Table vide, sans bibliothèque.
    pub fn new() -> Self {
        Self {
            item: ItemStack::EMPTY,
            item_meta: None,
            lapis: ItemStack::EMPTY,
            bookshelves: 0,
            seed: 0,
            levels: 0,
            creative: false,
            offers: [None, None, None],
            applied: Vec::new(),
            enchant_clue: [CLUE_NONE; OFFER_COUNT],
            level_clue: [CLUE_NONE; OFFER_COUNT],
        }
    }

    /// Change l'item ; efface les enchantements appliqués si l'item change.
    pub fn set_item(&mut self, item: ItemStack) {
        if self.item != item {
            self.applied.clear();
            self.item_meta = None;
        }
        self.item = item;
        self.refresh();
    }

    /// Remplace les métadonnées de l'item puis régénère les offres : Vanilla
    /// `slotsChanged` est déclenché par tout changement du contenu du slot, y
    /// compris le NBT (un item déjà enchanté n'est pas enchantable).
    pub fn set_item_meta(&mut self, meta: Option<ItemMeta>) {
        self.item_meta = meta;
        self.refresh();
    }

    /// Métadonnées courantes de l'item, avec les enchantements déjà appliqués
    /// fusionnés.
    fn merged_item_meta(&self) -> ItemMeta {
        let mut meta = self.item_meta.clone().unwrap_or_default();
        for enchantment in &self.applied {
            let _ = meta.add(&enchantment.id, enchantment.level);
        }
        meta
    }

    /// Change la pile de lapis.
    pub fn set_lapis(&mut self, lapis: ItemStack) {
        self.lapis = lapis;
    }

    /// Change le nombre de bibliothèques et régénère les offres.
    pub fn set_bookshelves(&mut self, bookshelves: usize) {
        self.bookshelves = bookshelves;
        self.refresh();
    }

    /// Change la graine et régénère les offres.
    pub fn set_seed(&mut self, seed: i64) {
        self.seed = seed;
        self.refresh();
    }

    /// Change les niveaux disponibles (le calcul des offres n'en dépend pas).
    pub fn set_levels(&mut self, levels: i32) {
        self.levels = levels.max(0);
    }

    /// Active/désactive le mode créatif.
    pub fn set_creative(&mut self, creative: bool) {
        self.creative = creative;
    }

    /// Vrai si l'item peut recevoir des enchantements à la table.
    ///
    /// `ItemStack.isEnchantable` : item non vide, `isEnchantable` de l'item
    /// (livre avec `count == 1`, sinon objet à pile 1 et endommageable), et
    /// pas déjà enchanté. Un objet non enchantable (épée déjà enchantée,
    /// livre empilé…) ne produit aucune offre.
    pub fn is_enchantable(&self) -> bool {
        if self.item.is_empty() {
            return false;
        }
        let Some(name) = item_name(self.item) else {
            return false;
        };
        let base = if name == "book" {
            self.item.count == 1
        } else {
            self.item.max_stack() == 1 && self.item.is_damageable()
        };
        base && self.merged_item_meta().enchantments.is_empty()
    }

    /// Régénère les trois offres à partir de `seed` et `bookshelves`.
    ///
    /// Déterministe : mêmes entrées ⇒ mêmes offres. Les trois coûts sont tirés
    /// dans l'ordre (comme `EnchantmentMenu.slotsChanged`), puis chaque offre
    /// utilise la graine `seed + slot` (comme `getEnchantmentList`).
    pub fn refresh(&mut self) {
        self.offers = [None, None, None];
        // `EnchantmentMenu.slotsChanged` remet les indices à `-1` avant de
        // recalculer les trois offres (branche « item non enchantable »
        // comprise).
        self.enchant_clue = [CLUE_NONE; OFFER_COUNT];
        self.level_clue = [CLUE_NONE; OFFER_COUNT];
        if !self.is_enchantable() {
            return;
        }
        let power = enchanting_power(self.bookshelves);
        let mut rng = JavaRandom::new(self.seed);
        let mut costs = [0i32; OFFER_COUNT];
        for (slot, cost) in costs.iter_mut().enumerate() {
            *cost = get_enchantment_cost(&mut rng, slot, power, self.item);
            // `EnchantmentMenu.slotsChanged` : `if (costs[k] < k + 1) costs[k] = 0`.
            if *cost < slot as i32 + 1 {
                *cost = 0;
            }
        }
        let is_book = item_name(self.item) == Some("book");
        for (slot, &cost) in costs.iter().enumerate() {
            if cost <= 0 {
                continue;
            }
            let mut slot_rng = JavaRandom::new(self.seed.wrapping_add(slot as i64));
            let mut enchantments = select_enchantment(self.item, cost, &mut slot_rng);
            // `getEnchantmentList` : un livre perd un enchantement au hasard
            // quand il en a plus d'un.
            if is_book && enchantments.len() > 1 {
                let index = slot_rng.next_int(enchantments.len() as i32) as usize;
                enchantments.remove(index);
            }
            // `EnchantmentMenu.slotsChanged` : `list.get(this.random.nextInt(
            // list.size()))` avec le RNG laissé par `getEnchantmentList`
            // (graine `seed + slot`) → indice affiché au survol du bouton.
            if !enchantments.is_empty() {
                let index = slot_rng.next_int(enchantments.len() as i32) as usize;
                let picked = &enchantments[index];
                self.enchant_clue[slot] = enchantment_index(&picked.id);
                self.level_clue[slot] = picked.level;
            }
            self.offers[slot] = Some(EnchantingOffer {
                slot,
                power: cost,
                lapis_cost: (slot + 1) as u8,
                enchantments,
            });
        }
    }

    /// Offre `slot`, si elle existe.
    pub fn offer(&self, slot: usize) -> Option<&EnchantingOffer> {
        self.offers.get(slot).and_then(|o| o.as_ref())
    }

    /// Indice de l'offre `slot` (`EnchantmentMenu.enchantClue`/`levelClue`),
    /// `None` quand `enchantClue` vaut `-1`.
    ///
    /// L'index est converti en nom court par l'ordre du registre
    /// ([`all_enchantments`]), qui suit les identifiants Vanilla.
    pub fn clue(&self, slot: usize) -> Option<EnchantmentInstance> {
        let index = *self.enchant_clue.get(slot)?;
        if index == CLUE_NONE {
            return None;
        }
        let level = *self.level_clue.get(slot)?;
        let name = all_enchantments().get(index as usize)?.name.clone();
        Some(EnchantmentInstance::new(name, level))
    }

    /// Vrai si l'offre peut être appliquée (lapis et niveaux suffisants).
    ///
    /// En créatif, `EnchantmentMenu.clickMenuButton` ignore le lapis et les
    /// niveaux (`instabuild`).
    pub fn can_apply(&self, slot: usize) -> bool {
        let Some(offer) = self.offer(slot) else {
            return false;
        };
        if offer.enchantments.is_empty() || self.item.is_empty() {
            return false;
        }
        if self.creative {
            return true;
        }
        if self.lapis.count < offer.lapis_cost {
            return false;
        }
        // Le coût affiché est un **prérequis** ; le joueur dépense
        // `slot + 1` niveaux (`onEnchantmentPerformed(itemstack, i)`).
        self.levels >= offer.power && self.levels >= slot as i32 + 1
    }

    /// Applique l'offre `slot`.
    ///
    /// Consomme le lapis (1/2/3, sauf en créatif), débite `slot + 1` niveaux
    /// (`onEnchantmentPerformed`, sauf en créatif), fusionne les enchantements
    /// dans [`Self::applied`] et transforme un livre en livre enchanté.
    /// Retourne les enchantements accordés, ou `None` si l'offre n'est pas
    /// applicable.
    pub fn apply(&mut self, slot: usize) -> Option<Vec<EnchantmentInstance>> {
        if !self.can_apply(slot) {
            return None;
        }
        let offer = self.offer(slot)?.clone();
        if !self.creative {
            self.lapis.count -= offer.lapis_cost;
            if self.lapis.count == 0 {
                self.lapis = ItemStack::EMPTY;
            }
            self.levels -= slot as i32 + 1;
        }
        for enchantment in &offer.enchantments {
            merge_enchantment(&mut self.applied, enchantment.clone());
        }
        if item_name(self.item) == Some("book") {
            if let Some(id) = crate::minecraft_data::item_id_by_name("enchanted_book")
                .and_then(|id| u16::try_from(id).ok())
            {
                self.item = ItemStack::new_item(id, self.item.count);
            }
        }
        // Les enchantements deviennent visibles dans la table latérale NBT de
        // l'item (persistés à la sortie de la table).
        self.item_meta = Some(self.merged_item_meta());
        Some(offer.enchantments)
    }

    /// Niveau de l'enchantement `id` déjà appliqué, `0` s'il est absent.
    pub fn applied_level(&self, id: &str) -> i32 {
        self.applied
            .iter()
            .find(|e| e.id == id)
            .map_or(0, |e| e.level)
    }
}

/// Puissance de la table : bibliothèques plafonnées à 15.
pub fn enchanting_power(bookshelves: usize) -> i32 {
    (bookshelves as i32).clamp(0, MAX_BOOKSHELVES)
}

/// `EnchantmentHelper.getEnchantmentCost` : coût en niveaux de l'offre `slot`
/// pour une puissance de bibliothèques `bookshelves`.
///
/// Le RNG doit être celui de `EnchantmentMenu` (graine posée une fois avant
/// les trois appels). Ne pas confondre avec la remise à zéro de
/// `slotsChanged` (`cost < slot + 1` → 0), appliquée par [`EnchantingState::refresh`].
pub fn get_enchantment_cost(
    rng: &mut JavaRandom,
    slot: usize,
    bookshelves: i32,
    item: ItemStack,
) -> i32 {
    let Some(name) = item_name(item) else {
        return 0;
    };
    let enchantability = item_enchantability(name);
    if enchantability <= 0 {
        return 0;
    }
    let power = bookshelves.min(MAX_BOOKSHELVES);
    let roll = rng.next_int(8) + 1 + (power >> 1) + rng.next_int(power + 1);
    match slot {
        0 => (roll / 3).max(1),
        1 => roll * 2 / 3 + 1,
        _ => roll.max(power * 2),
    }
}

/// Ancienne API : coût d'une offre à partir d'un tirage `roll` déjà calculé.
pub fn offer_cost(roll: i32, slot: usize) -> i32 {
    let cost = match slot {
        0 => roll / 3,
        1 => roll * 2 / 3 + 1,
        _ => roll,
    };
    cost.clamp(1, 30)
}

// ─────────────────────── Sélection des enchantements ────────────────────────

/// `Item.getEnchantmentValue` en 1.20.1.
///
/// Outils/épées : valeur du matériau (`Tiers`), armures : valeur du matériau
/// d'armure (`ArmorMaterials`). Cas spéciaux : livre, arc, arbalète, canne à
/// pêche et trident valent 1 ; tout le reste (bouclier, élytra, cisailles…)
/// vaut 0 et ne peut donc pas être enchanté à la table.
fn item_enchantability(name: &str) -> i32 {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    match name {
        "book" | "bow" | "crossbow" | "fishing_rod" | "trident" => return 1,
        // Les armures ont leurs propres valeurs (`ArmorMaterials`).
        "leather_helmet" | "leather_chestplate" | "leather_leggings" | "leather_boots" => {
            return 15
        }
        "chainmail_helmet" | "chainmail_chestplate" | "chainmail_leggings"
        | "chainmail_boots" => return 12,
        "iron_helmet" | "iron_chestplate" | "iron_leggings" | "iron_boots" => return 9,
        "golden_helmet" | "golden_chestplate" | "golden_leggings" | "golden_boots" => {
            return 25
        }
        "diamond_helmet" | "diamond_chestplate" | "diamond_leggings" | "diamond_boots" => {
            return 10
        }
        "netherite_helmet" | "netherite_chestplate" | "netherite_leggings"
        | "netherite_boots" => return 15,
        "turtle_helmet" => return 9,
        _ => {}
    }
    let mut parts = name.splitn(2, '_');
    let material = parts.next().unwrap_or(name);
    let kind = parts.next().unwrap_or("");
    if !matches!(kind, "sword" | "axe" | "pickaxe" | "shovel" | "hoe") {
        return 0;
    }
    match material {
        "wooden" => 15,
        "stone" => 5,
        "iron" => 14,
        "golden" => 22,
        "diamond" => 10,
        "netherite" => 15,
        _ => 0,
    }
}

/// `Enchantment.isCompatibleWith` à partir des listes `exclude` du registre.
fn conflicting(a: &str, b: &str) -> bool {
    fn strip(s: &str) -> &str {
        s.strip_prefix("minecraft:").unwrap_or(s)
    }
    let a = strip(a);
    let b = strip(b);
    if a == b {
        return true;
    }
    let excludes = |from: &str, target: &str| {
        crate::minecraft_data::enchantment(from).is_some_and(|e| {
            e.exclude
                .iter()
                .any(|x| strip(x) == target)
        })
    };
    excludes(a, b) || excludes(b, a)
}

/// `EnchantmentHelper.getAvailableEnchantmentResults` : tous les niveaux
/// possibles pour `level`, dans l'ordre du registre.
///
/// Filtre les trésors (sauf `treasure_allowed`), les enchantements non
/// découvrables, et applique la catégorie de l'item (un livre accepte tout).
/// Pour chaque enchantement, le niveau le plus haut satisfaisant
/// `minCost(i) <= level <= maxCost(i)` est retenu.
pub fn available_enchantment_results(
    level: i32,
    item: ItemStack,
    treasure_allowed: bool,
) -> Vec<EnchantmentInstance> {
    let Some(name) = item_name(item) else {
        return Vec::new();
    };
    let is_book = name == "book";
    let mut list = Vec::new();
    for enchantment in all_enchantments() {
        if (enchantment.is_treasure && !treasure_allowed)
            || !enchantment.discoverable
            || (!is_book && !can_enchant(name, &enchantment.name))
        {
            continue;
        }
        let (min_a, min_b) = enchantment.min_cost;
        let (max_a, max_b) = enchantment.max_cost;
        for enchant_level in (1..=enchantment.max_level).rev() {
            let min = get_min_cost(enchant_level, min_a, min_b);
            let max = get_max_cost(enchant_level, max_a, max_b);
            if level >= min && level <= max {
                list.push(EnchantmentInstance::new(&enchantment.name, enchant_level));
                break;
            }
        }
    }
    list
}

/// `WeightedRandom.getRandomItem` : sélection proportionnelle au poids de
/// rareté (`Enchantment.Rarity.getWeight`).
fn weighted_random(rng: &mut JavaRandom, list: &[EnchantmentInstance]) -> Option<EnchantmentInstance> {
    let total: i32 = list
        .iter()
        .map(|e| {
            crate::minecraft_data::enchantment(&e.id).map_or(1, |c| c.weight.max(1))
        })
        .sum();
    if total <= 0 {
        return None;
    }
    let mut roll = rng.next_int(total);
    for entry in list {
        let weight = crate::minecraft_data::enchantment(&entry.id).map_or(1, |c| c.weight.max(1));
        if roll < weight {
            return Some(entry.clone());
        }
        roll -= weight;
    }
    None
}

/// `EnchantmentHelper.selectEnchantment` : tirage complet pour un coût donné.
///
/// Le RNG doit être initialisé avec la graine `seed + slot` de
/// `EnchantmentMenu.getEnchantmentList`.
pub fn select_enchantment(
    item: ItemStack,
    cost: i32,
    rng: &mut JavaRandom,
) -> Vec<EnchantmentInstance> {
    let Some(name) = item_name(item) else {
        return Vec::new();
    };
    let enchantability = item_enchantability(name);
    if enchantability <= 0 {
        return Vec::new();
    }
    let mut level = cost
        + 1
        + rng.next_int(enchantability / 4 + 1)
        + rng.next_int(enchantability / 4 + 1);
    let f = (rng.next_float() + rng.next_float() - 1.0) * 0.15;
    level = ((level as f32 + level as f32 * f) + 0.5).floor() as i32;
    level = level.max(1);

    let mut list = Vec::new();
    let mut candidates = available_enchantment_results(level, item, false);
    if candidates.is_empty() {
        return list;
    }
    if let Some(picked) = weighted_random(rng, &candidates) {
        list.push(picked);
    }
    while rng.next_int(50) <= level {
        if let Some(last) = list.last() {
            candidates.retain(|e| !conflicting(&last.id, &e.id));
        }
        if candidates.is_empty() {
            break;
        }
        if let Some(picked) = weighted_random(rng, &candidates) {
            list.push(picked);
        }
        level /= 2;
    }
    list
}

fn merge_enchantment(applied: &mut Vec<EnchantmentInstance>, enchantment: EnchantmentInstance) {
    if let Some(existing) = applied.iter_mut().find(|e| e.id == enchantment.id) {
        existing.level = existing.level.max(enchantment.level);
    } else {
        applied.push(enchantment);
    }
}

/// `BuiltInRegistries.ENCHANTMENT.getId` : index du registre pour un nom
/// court, `-1` si l'enchantement est inconnu.
fn enchantment_index(id: &str) -> i32 {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    all_enchantments()
        .iter()
        .position(|e| e.name == id)
        .map_or(CLUE_NONE, |index| index as i32)
}

/// Nom court d'un item (`None` si l'id n'est pas résolu).
fn item_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        Some(crate::minecraft_data::block_name(stack.id))
    }
}

/// `net.minecraft.world.level.levelgen.LegacyRandomSource` (Java 1.20.1) :
/// LCG 48 bits identique à `java.util.Random`, pour reproduire exactement les
/// offres d'une graine Vanilla.
#[derive(Debug, Clone)]
pub struct JavaRandom {
    seed: u64,
}

const JAVA_RANDOM_MULTIPLIER: u64 = 0x5DEECE66D;
const JAVA_RANDOM_MASK: u64 = (1 << 48) - 1;

impl JavaRandom {
    /// `RandomSource.create(seed)` / `setSeed(seed)`.
    pub fn new(seed: i64) -> Self {
        let mut rng = Self { seed: 0 };
        rng.set_seed(seed);
        rng
    }

    /// `LegacyRandomSource.setSeed` : `(seed ^ 0x5DEECE66D) & ((1 << 48) - 1)`.
    pub fn set_seed(&mut self, seed: i64) {
        self.seed = (seed as u64 ^ JAVA_RANDOM_MULTIPLIER) & JAVA_RANDOM_MASK;
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self
            .seed
            .wrapping_mul(JAVA_RANDOM_MULTIPLIER)
            .wrapping_add(11))
            & JAVA_RANDOM_MASK;
        (self.seed >> (48 - bits)) as i32
    }

    /// `java.util.Random.nextInt(bound)` avec la branche puissance de deux et
    /// la boucle de rejet de Java.
    pub fn next_int(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        if bound & -bound == bound {
            return (((bound as i64) * (self.next(31) as i64)) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if bits - val + (bound - 1) >= 0 {
                return val;
            }
        }
    }

    /// `java.util.Random.nextInt()` (sans borne) : `next(32)`.
    pub fn next_i32(&mut self) -> i32 {
        self.next(32)
    }

    /// `java.util.Random.nextFloat` : `next(24) / (float)(1 << 24)`.
    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }
}

/// Nouvelle graine d'enchantement du joueur (`Player.onEnchantmentPerformed` :
/// `enchantmentSeed = random.nextInt()`).
///
/// Écart documenté : le `RandomSource` du joueur Java n'est ni persisté ni
/// suivi par le moteur ; on dérive le tirage de façon déterministe de la
/// graine précédente et d'un sel (XP totale / graine du monde), en évitant
/// `0` que Vanilla réinterprète comme absent au chargement (`Player.readAdditionalSaveData`).
pub fn next_enchantment_seed(previous: i64, salt: i64) -> i32 {
    let mut rng = JavaRandom::new(
        (previous as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(salt as u64) as i64,
    );
    let seed = rng.next_i32();
    if seed == 0 { 1 } else { seed }
}

// ─────────────────── Noms des boutons (`EnchantmentNames`) ──────────────────

/// `EnchantmentNames.words` (Minecraft Java 1.20.1), dans l'ordre exact.
pub const ENCHANTMENT_NAME_WORDS: [&str; 62] = [
    "the", "elder", "scrolls", "klaatu", "berata", "niktu", "xyzzy", "bless", "curse", "light",
    "darkness", "fire", "air", "earth", "water", "hot", "dry", "cold", "wet", "ignite", "snuff",
    "embiggen", "twist", "shorten", "stretch", "fiddle", "destroy", "imbue", "galvanize",
    "enchant", "free", "limited", "range", "of", "towards", "inside", "sphere", "cube", "self",
    "other", "ball", "mental", "physical", "grow", "shrink", "demon", "elemental", "spirit",
    "animal", "creature", "beast", "humanoid", "undead", "fresh", "stale", "phnglui", "mglwnafh",
    "cthulhu", "rlyeh", "wgahnagl", "fhtagn", "baguette",
];

/// Portage de `EnchantmentNames` : un RNG propre, réamorcé avec la graine de
/// la table (`EnchantmentScreen.renderBg` → `initSeed(getEnchantmentSeed())`).
///
/// `getRandomName` tire `nextInt(2) + 3` mots dans [`ENCHANTMENT_NAME_WORDS`].
/// La troncature à la largeur du bouton (`StringSplitter.headByWidth`) est
/// appliquée par l'UI avec les métriques de la police SGA (`alt`).
#[derive(Debug, Clone)]
pub struct EnchantmentNames {
    random: JavaRandom,
}

impl EnchantmentNames {
    /// `EnchantmentNames` réamorcé avec la graine de la table.
    pub fn new(seed: i64) -> Self {
        Self {
            random: JavaRandom::new(seed),
        }
    }

    /// `EnchantmentNames.initSeed(seed)`.
    pub fn init_seed(&mut self, seed: i64) {
        self.random.set_seed(seed);
    }

    /// `EnchantmentNames.getRandomName` sans la troncature de largeur : 3 à 5
    /// mots séparés par une espace.
    pub fn get_random_name(&mut self) -> String {
        let count = self.random.next_int(2) + 3;
        let mut name = String::new();
        for j in 0..count {
            if j != 0 {
                name.push(' ');
            }
            let index = self.random.next_int(ENCHANTMENT_NAME_WORDS.len() as i32) as usize;
            name.push_str(ENCHANTMENT_NAME_WORDS[index]);
        }
        name
    }
}

/// Noms bruts des trois boutons pour les coûts donnés.
///
/// `EnchantmentScreen.renderBg` n'appelle `getRandomName` que si `costs[l] != 0`
/// (les boutons vides ne consomment donc pas de tirage) ; l'ordre des appels
/// suit les emplacements 0, 1, 2.
pub fn enchantment_names_for_costs(
    seed: i64,
    costs: &[i32; OFFER_COUNT],
) -> [Option<String>; OFFER_COUNT] {
    let mut names = EnchantmentNames::new(seed);
    std::array::from_fn(|i| {
        if costs[i] > 0 {
            Some(names.get_random_name())
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft_data::{max_level, min_cost};

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    fn item(name: &str) -> ItemStack {
        crate::minecraft_data::item_id_by_name(name)
            .and_then(|id| u16::try_from(id).ok())
            .map(|id| ItemStack::new_item(id, 1))
            .unwrap_or(ItemStack::EMPTY)
    }

    #[test]
    fn java_random_matches_legacy_random_source() {
        // `new java.util.Random(42)`, nextInt(100) : 30, 63, 48, 84, 70.
        let mut rng = JavaRandom::new(42);
        assert_eq!(
            (0..5).map(|_| rng.next_int(100)).collect::<Vec<_>>(),
            vec![30, 63, 48, 84, 70]
        );
        // `nextFloat` (24 bits) : 0.7275637, 0.054665208, 0.6832234.
        let mut rng = JavaRandom::new(42);
        assert!((rng.next_float() - 0.727_563_7).abs() < 1e-6);
        assert!((rng.next_float() - 0.054_665_21).abs() < 1e-6);
        assert!((rng.next_float() - 0.683_223_4).abs() < 1e-6);
        // Branche puissance de deux : `nextInt(8)` sur graine 0.
        let mut rng = JavaRandom::new(0);
        assert_eq!(
            (0..5).map(|_| rng.next_int(8)).collect::<Vec<_>>(),
            vec![5, 6, 1, 4, 5]
        );
    }

    #[test]
    fn get_enchantment_cost_vanilla_books_zero_fifteen_thirty() {
        if !data() {
            return;
        }
        let sword = item("diamond_sword");
        let costs = |seed: i64, books: i32| {
            let mut rng = JavaRandom::new(seed);
            (0..OFFER_COUNT)
                .map(|slot| get_enchantment_cost(&mut rng, slot, books, sword))
                .collect::<Vec<_>>()
        };
        // `EnchantmentHelper.getEnchantmentCost` sans la remise à zéro de
        // `slotsChanged` (seed 0, enchantabilité 10 d'une épée en diamant).
        assert_eq!(costs(0, 0), vec![2, 2, 6]);
        assert_eq!(costs(0, 15), vec![8, 13, 30]);
        assert_eq!(costs(0, 30), vec![8, 13, 30], "power plafonné à 15");
        // Les bibliothèques au-delà de 15 n'ont aucun effet.
        assert_eq!(costs(42, 15), costs(42, 64));
        // Item sans enchantabilité : coût nul.
        let mut rng = JavaRandom::new(0);
        assert_eq!(get_enchantment_cost(&mut rng, 0, 15, item("stone")), 0);
    }

    #[test]
    fn vanilla_offers_for_seed_42() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(42);
        state.set_bookshelves(15);
        state.set_item(item("diamond_sword"));
        // Résultats de `EnchantmentMenu` pour cette graine (RNG Java).
        let expected: [(i32, &[(&str, i32)]); 3] = [
            (4, &[("sharpness", 1)]),
            (9, &[("sharpness", 2)]),
            (30, &[("knockback", 2), ("sweeping", 3)]),
        ];
        for (slot, (cost, enchantments)) in expected.iter().enumerate() {
            let offer = state.offer(slot).expect("offre");
            assert_eq!(offer.power, *cost, "coût slot {slot}");
            assert_eq!(offer.enchantments.len(), enchantments.len());
            for (got, (id, level)) in offer.enchantments.iter().zip(enchantments.iter()) {
                assert_eq!(got.id, *id);
                assert_eq!(got.level, *level);
            }
        }
    }

    /// Indices `enchantClue`/`levelClue` pour la graine 42 (mêmes tirages
    /// Vanilla que `vanilla_offers_for_seed_42` : l'indice est tiré après la
    /// sélection, avec le RNG `seed + slot`).
    #[test]
    fn clues_match_vanilla_for_seed_42() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(42);
        state.set_bookshelves(15);
        state.set_item(item("diamond_sword"));
        // Ordre du registre (`BuiltInRegistries.ENCHANTMENT`) : sharpness = 13,
        // sweeping = 19. Offre 2 : `sweeping 3` tiré parmi
        // `[knockback 2, sweeping 3]` (indice 1).
        assert_eq!(state.enchant_clue, [13, 13, 19]);
        assert_eq!(state.level_clue, [1, 2, 3]);
        let clue = |slot| {
            state
                .clue(slot)
                .map(|c| (c.id, c.level))
        };
        assert_eq!(clue(0), Some(("sharpness".to_string(), 1)));
        assert_eq!(clue(1), Some(("sharpness".to_string(), 2)));
        assert_eq!(clue(2), Some(("sweeping".to_string(), 3)));
    }

    /// Tous les indices `-1` (aucun enchantement) → [`EnchantingState::clue`]
    /// renvoie `None` ; changer d'item réinitialise les indices.
    #[test]
    fn clue_is_none_when_vanilla_sends_minus_one() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        assert_eq!(state.enchant_clue, [CLUE_NONE; OFFER_COUNT]);
        assert_eq!(state.level_clue, [CLUE_NONE; OFFER_COUNT]);
        assert_eq!(state.clue(0), None);
        // Item non enchantable : la branche `else` de `slotsChanged` remet les
        // trois indices à `-1`.
        state.set_seed(42);
        state.set_bookshelves(15);
        state.set_item(item("stone"));
        assert_eq!(state.enchant_clue, [CLUE_NONE; OFFER_COUNT]);
        assert_eq!(state.clue(2), None);

        // Retirer l'item enchantable efface aussi les indices.
        state.set_item(item("diamond_sword"));
        assert!(state.clue(0).is_some());
        state.set_item(ItemStack::EMPTY);
        assert_eq!(state.enchant_clue, [CLUE_NONE; OFFER_COUNT]);
        assert_eq!(state.level_clue, [CLUE_NONE; OFFER_COUNT]);
        assert_eq!(state.clue(0), None);
    }

    /// L'indice est toujours l'un des enchantements réellement accordés par
    /// l'offre (non-régression sur plusieurs graines).
    #[test]
    fn clue_belongs_to_offer_for_many_seeds() {
        if !data() {
            return;
        }
        for seed in 0..40 {
            let mut state = EnchantingState::new();
            state.set_seed(seed);
            state.set_bookshelves(15);
            state.set_item(item("diamond_sword"));
            for slot in 0..OFFER_COUNT {
                let Some(offer) = state.offer(slot) else {
                    continue;
                };
                match state.clue(slot) {
                    Some(clue) => assert!(
                        offer.enchantments.contains(&clue),
                        "graine {seed}, offre {slot} : indice {clue:?} absent de {:?}",
                        offer.enchantments
                    ),
                    None => assert!(
                        offer.enchantments.is_empty(),
                        "graine {seed}, offre {slot} : offre non vide sans indice"
                    ),
                }
            }
        }
    }

    /// `EnchantmentNames` est déterministe pour une graine (mêmes mots, même
    /// ordre que Java : `nextInt(2) + 3` puis `nextInt(words.length)`).
    #[test]
    fn enchantment_names_match_vanilla_for_seed_42() {
        let mut names = EnchantmentNames::new(42);
        assert_eq!(
            names.get_random_name(),
            "mental towards stale scrolls"
        );
        assert_eq!(names.get_random_name(), "klaatu range shorten klaatu");
        assert_eq!(names.get_random_name(), "the air rlyeh rlyeh");

        // Réamorçage = même séquence (`initSeed` est appelé à chaque frame).
        let mut again = EnchantmentNames::new(0);
        again.init_seed(42);
        assert_eq!(again.get_random_name(), "mental towards stale scrolls");

        // Les boutons vides (`cost == 0`) ne consomment pas de tirage.
        assert_eq!(
            enchantment_names_for_costs(1, &[2, 3, 0]),
            [
                Some("the spirit fiddle elemental".to_string()),
                Some("berata wet ball".to_string()),
                None,
            ]
        );
        assert_eq!(
            enchantment_names_for_costs(42, &[4, 9, 30]),
            [
                Some("mental towards stale scrolls".to_string()),
                Some("klaatu range shorten klaatu".to_string()),
                Some("the air rlyeh rlyeh".to_string()),
            ]
        );
    }

    #[test]
    fn available_results_filter_treasure_and_category() {
        if !data() {
            return;
        }
        let sword = available_enchantment_results(30, item("diamond_sword"), false);
        assert!(sword.iter().any(|e| e.id == "sharpness"));
        // Trésors exclus de la table.
        for id in [
            "mending",
            "frost_walker",
            "soul_speed",
            "swift_sneak",
            "binding_curse",
            "vanishing_curse",
        ] {
            assert!(sword.iter().all(|e| e.id != id), "{id} est un trésor");
        }
        // Aucun enchantement d'armure sur une épée.
        assert!(sword.iter().all(|e| e.id != "protection"));
        // Chaque niveau est dans la fenêtre `minCost..=maxCost` du registre.
        for entry in &sword {
            let enchantment = crate::minecraft_data::enchantment(&entry.id).unwrap();
            let min = min_cost(&entry.id, entry.level);
            let max = crate::minecraft_data::get_max_cost(
                entry.level,
                enchantment.max_cost.0,
                enchantment.max_cost.1,
            );
            assert!(
                (min..=max).contains(&30),
                "{} {} hors fenêtre",
                enchantment.name,
                entry.level
            );
        }
        // Un livre accepte tous les types d'items (mais pas les trésors).
        let book = available_enchantment_results(30, item("book"), false);
        assert!(book.iter().any(|e| e.id == "protection"));
        assert!(book.iter().any(|e| e.id == "power"));
        // `treasureAllowed = true` autorise les trésors découvrables.
        let treasure = available_enchantment_results(30, item("book"), true);
        assert!(treasure.iter().any(|e| e.id == "mending"));
        // `soul_speed` / `swift_sneak` ne sont pas découvrables.
        assert!(treasure.iter().all(|e| e.id != "soul_speed"));
        assert!(treasure.iter().all(|e| e.id != "swift_sneak"));
    }

    #[test]
    fn power_caps_bookshelves_at_fifteen() {
        assert_eq!(enchanting_power(0), 0);
        assert_eq!(enchanting_power(7), 7);
        assert_eq!(enchanting_power(15), 15);
        assert_eq!(enchanting_power(64), 15);
    }

    #[test]
    fn offer_cost_matches_vanilla_and_is_bounded() {
        assert_eq!(offer_cost(0, 0), 1);
        assert_eq!(offer_cost(0, 1), 1);
        assert_eq!(offer_cost(0, 2), 1);
        assert_eq!(offer_cost(30, 0), 10);
        assert_eq!(offer_cost(30, 1), 21);
        assert_eq!(offer_cost(30, 2), 30);
        assert_eq!(offer_cost(90, 2), 30, "plafond 30");
        assert_eq!(offer_cost(-10, 0), 1, "plancher 1");
    }

    #[test]
    fn offers_are_deterministic_for_a_seed() {
        if !data() {
            return;
        }
        let mut a = EnchantingState::new();
        a.set_seed(42);
        a.set_bookshelves(15);
        a.set_item(item("diamond_sword"));
        let mut b = EnchantingState::new();
        b.set_seed(42);
        b.set_bookshelves(15);
        b.set_item(item("diamond_sword"));
        assert_eq!(a.offers, b.offers);
        for slot in 0..OFFER_COUNT {
            let offer = a.offer(slot).expect("offre");
            assert!((1..=30).contains(&offer.power));
            assert_eq!(offer.lapis_cost, (slot + 1) as u8);
        }
    }

    #[test]
    fn offers_only_contain_compatible_enchantments() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(7);
        state.set_bookshelves(15);
        state.set_item(item("diamond_sword"));
        for slot in 0..OFFER_COUNT {
            let offer = state.offer(slot).expect("offre");
            for enchantment in &offer.enchantments {
                assert!(
                    can_enchant("diamond_sword", &enchantment.id),
                    "{} incompatible avec une épée",
                    enchantment.id
                );
                assert!(enchantment.level >= 1);
                assert!(enchantment.level <= max_level(&enchantment.id));
            }
        }
        // Aucun enchantement d'armure ne doit apparaître sur une épée.
        assert!(state
            .offers
            .iter()
            .flatten()
            .flat_map(|o| o.enchantments.iter())
            .all(|e| e.id != "protection"));
    }

    #[test]
    fn non_enchantable_item_has_no_offers() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(1);
        state.set_item(item("stone"));
        assert!(!state.is_enchantable());
        assert!(state.offers.iter().all(Option::is_none));
        assert!(!state.can_apply(0));
        assert_eq!(state.apply(0), None);
    }

    #[test]
    fn apply_consumes_lapis_and_levels_and_keeps_item() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(123);
        state.set_bookshelves(15);
        state.set_item(item("diamond_sword"));
        state.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            3,
        ));
        state.set_levels(30);

        let offer = state.offer(0).expect("offre 0").clone();
        assert!(!offer.enchantments.is_empty(), "offre non vide");
        let before = state.item;
        let applied = state.apply(0).expect("application");
        assert_eq!(applied, offer.enchantments);
        assert_eq!(state.lapis.count, 3 - offer.lapis_cost);
        assert_eq!(state.levels, 30 - 1, "un clic sur l'offre 0 coûte 1 niveau");
        assert_eq!(state.item.id, before.id, "l'item reste dans la table");
        for enchantment in applied {
            assert_eq!(state.applied_level(&enchantment.id), enchantment.level);
        }
    }

    #[test]
    fn apply_requires_enough_lapis_and_levels() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(999);
        state.set_bookshelves(15);
        state.set_item(item("diamond_pickaxe"));

        let offer = state.offer(2).expect("offre 2").clone();
        state.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            offer.lapis_cost - 1,
        ));
        state.set_levels(offer.power);
        assert!(!state.can_apply(2));
        assert_eq!(state.apply(2), None);

        state.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            offer.lapis_cost,
        ));
        state.set_levels(offer.power - 1);
        assert!(!state.can_apply(2));
        assert_eq!(state.apply(2), None);

        state.set_levels(offer.power);
        assert!(state.can_apply(2));
    }

    #[test]
    fn creative_does_not_spend_levels_or_lapis() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(5);
        state.set_bookshelves(15);
        state.set_item(item("diamond_helmet"));
        state.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            3,
        ));
        state.set_levels(0);
        state.set_creative(true);
        let _offer = state.offer(1).expect("offre").clone();
        assert!(state.apply(1).is_some());
        assert_eq!(state.levels, 0);
        assert_eq!(state.lapis.count, 3, "le créatif ne consomme pas le lapis");
    }

    #[test]
    fn enchanting_a_book_turns_it_into_an_enchanted_book() {
        if !data() {
            return;
        }
        let mut state = EnchantingState::new();
        state.set_seed(17);
        state.set_bookshelves(15);
        state.set_item(item("book"));
        state.set_lapis(ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lapis_lazuli").unwrap() as u16,
            3,
        ));
        state.set_levels(30);
        assert!(state.offer(0).is_some_and(|o| !o.enchantments.is_empty()));
        assert!(state.apply(0).is_some());
        assert_eq!(item_name(state.item), Some("enchanted_book"));
    }
}
