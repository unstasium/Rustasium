// world/fishing.rs - Pêche (canne, attente, touche, butin) — module pur.
//
// Le module ne possède ni la canne du joueur, ni l'entité hameçon : il décrit
// l'**état** d'une partie de pêche et son avancement à 20 Hz. L'application
// l'instancie au lancer, appelle [`FishingState::tick`] (ou
// [`FishingState::tick_with_water`] en test/hors monde) puis
// [`FishingState::catch`] quand le joueur ferre.
//
// ## Règles Vanilla (1.20.1) reprises
//
// - attente : `100..=600` ticks, réduite de `100 × Lure` ticks (Lure I..III) ;
// - approche : `20..=80` ticks (`timeUntilHooked`) puis fenêtre de touche
//   `nibble` de `20..=40` ticks avant que le poisson ne s'échappe ;
// - butin : trois catégories — poisson (85), trésor (5, eau libre seulement),
//   déchet (10). Luck of the Sea déplace les poids par `quality × luck`
//   (`fish: -1`, `treasure: +2`, `junk: -2`, poids borné à 0) ;
// - les piles sont tirées des **tables de butin extraites**
//   (`gameplay/fishing/{fish,treasure,junk}`) via `minecraft_data::loot`,
//   avec `set_damage` (canne/arc), `set_count` (encre ×10),
//   `enchant_with_levels` (arc/canne/livre) et `set_potion` (fiole d'eau) ;
// - durabilité : 1 point par prise (64 max pour une canne) ; la canne casse
//   quand la durabilité est atteinte.
//
// Les catalogues publics ([`FISH_CATALOG`], etc.) servent de repli si les
// données JSON ne sont pas chargées et documentent les contenus attendus.

use cgmath::Vector3;

use crate::inventory::ItemStack;
use crate::minecraft_data::loot::{self, LootContext, LootDrop};
use crate::minecraft_data::ItemMeta;
use crate::world::chunk::BLOCK_WATER;
use crate::world::world::World;

/// Attente minimale avant la touche (ticks).
pub const MIN_WAIT_TICKS: u32 = 100;
/// Attente maximale avant la touche (ticks).
pub const MAX_WAIT_TICKS: u32 = 600;
/// Réduction d'attente par niveau de Lure (ticks).
pub const LURE_WAIT_REDUCTION: u32 = 100;
/// Délai minimal de la touche (ticks).
pub const MIN_BITE_TICKS: u32 = 20;
/// Délai maximal de la touche (ticks).
pub const MAX_BITE_TICKS: u32 = 80;
/// Fenêtre de touche minimale (`nibble`) avant fuite du poisson (ticks).
pub const MIN_NIBBLE_TICKS: u32 = 20;
/// Fenêtre de touche maximale (`nibble`) avant fuite du poisson (ticks).
pub const MAX_NIBBLE_TICKS: u32 = 40;
/// Durabilité maximale d'une canne non enchantée.
pub const ROD_MAX_DAMAGE: u16 = 64;
/// Points de durabilité consommés par une prise.
pub const ROD_DAMAGE_PER_CATCH: u16 = 1;

/// Catalogue de poissons (table `gameplay/fishing/fish`).
pub const FISH_CATALOG: &[&str] = &["cod", "salmon", "tropical_fish", "pufferfish"];
/// Catalogue de trésors (table `gameplay/fishing/treasure`).
pub const TREASURE_CATALOG: &[&str] = &[
    "bow",
    "book",
    "enchanted_book",
    "fishing_rod",
    "name_tag",
    "nautilus_shell",
    "saddle",
];
/// Catalogue de déchets (table `gameplay/fishing/junk`).
pub const JUNK_CATALOG: &[&str] = &[
    "lily_pad",
    "leather_boots",
    "leather",
    "bone",
    "potion",
    "string",
    "fishing_rod",
    "bowl",
    "stick",
    "ink_sac",
    "tripwire_hook",
    "rotten_flesh",
    "bamboo",
];

/// Catégorie de butin de pêche (`FishingHook` : 3 sous-tables).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FishingCategory {
    Fish,
    Treasure,
    Junk,
}

impl FishingCategory {
    /// Nom de la table de butin extraite.
    pub fn loot_table(self) -> &'static str {
        match self {
            FishingCategory::Fish => "gameplay/fishing/fish",
            FishingCategory::Treasure => "gameplay/fishing/treasure",
            FishingCategory::Junk => "gameplay/fishing/junk",
        }
    }

    /// Catalogue de repli / documentation.
    pub fn catalog(self) -> &'static [&'static str] {
        match self {
            FishingCategory::Fish => FISH_CATALOG,
            FishingCategory::Treasure => TREASURE_CATALOG,
            FishingCategory::Junk => JUNK_CATALOG,
        }
    }
}

/// Événements de pêche (son, particules, HUD) pour l'application.
#[derive(Debug, Clone, PartialEq)]
pub enum FishingEvent {
    /// Le bouchon vient de se poser / l'attente commence.
    Cast,
    /// Fin de l'attente : éclaboussure (le poisson approche).
    Splash,
    /// Touche : le joueur peut ferrer.
    Bite,
    /// Une prise a été remontée.
    Catch(FishingCatch),
    /// Le joueur a remonté la ligne sans prise.
    Reel,
    /// La canne a cassé.
    RodBroke,
}

/// Résultat d'une prise.
#[derive(Debug, Clone, PartialEq)]
pub struct FishingCatch {
    pub category: FishingCategory,
    pub loot: Vec<ItemStack>,
    /// Métadonnées latérales de chaque pile (`set_damage` : canne/arc usés ;
    /// `enchant_with_levels` : arc, canne et livre enchantés). Même longueur
    /// que [`Self::loot`] ; `None` = pile sans métadonnée.
    pub loot_meta: Vec<Option<ItemMeta>>,
    pub xp: u32,
    pub rod_broken: bool,
}

/// État d'une partie de pêche.
#[derive(Debug, Clone)]
pub struct FishingState {
    /// Ligne lancée.
    pub cast: bool,
    /// Ticks restants avant l'approche du poisson.
    pub wait_ticks: u32,
    /// Ticks restants avant la touche (`0` = touche en cours).
    pub bite_ticks: u32,
    /// Fenêtre de touche (`nibble`, `20..=40`) : le poisson mord puis
    /// s'échappe si le joueur ne ferre pas à temps.
    pub nibble_ticks: u32,
    /// Niveau de Lure utilisé pour le tirage d'attente en cours (permet de
    /// recalculer l'attente si la canne enchantée est synchronisée après le
    /// lancer).
    pub wait_lure: u8,
    /// Position du bouchon (monde).
    pub bobber_pos: Vector3<f32>,
    /// Niveau de Lure (0-3) : réduit l'attente.
    pub lure: u8,
    /// Niveau de Luck of the Sea (0-3) : déplace les poids de butin.
    pub luck: u8,
    /// Eau libre autour du bouchon (condition du trésor).
    pub in_open_water: bool,
    /// Durabilité consommée sur la canne.
    pub rod_damage: u16,
    /// Durabilité maximale de la canne.
    pub rod_max_damage: u16,
    /// La canne a cassé (état terminal jusqu'à réarmement).
    pub rod_broken: bool,
    /// PRNG déterministe (xorshift, même famille que le reste du moteur).
    pub rng: u32,
    /// Dernière catégorie tirée (diagnostic/HUD).
    pub last_category: Option<FishingCategory>,
}

impl Default for FishingState {
    fn default() -> Self {
        Self::new(0, 0, 0x5EED_F15A)
    }
}

impl FishingState {
    /// Nouvelle partie de pêche. `seed` doit être non nul (0 remplacé).
    pub fn new(lure: u8, luck: u8, seed: u32) -> Self {
        Self {
            cast: false,
            wait_ticks: 0,
            bite_ticks: 0,
            nibble_ticks: 0,
            wait_lure: 0,
            bobber_pos: Vector3::new(0.0, 0.0, 0.0),
            lure: lure.min(3),
            luck: luck.min(3),
            in_open_water: false,
            rod_damage: 0,
            rod_max_damage: ROD_MAX_DAMAGE,
            rod_broken: false,
            rng: if seed == 0 { 0xA5A5_5A5A } else { seed },
            last_category: None,
        }
    }

    /// Canne avec une durabilité maximale explicite (`Item.getMaxDamage`).
    pub fn with_rod_damage(mut self, max_damage: u16) -> Self {
        self.rod_max_damage = max_damage.max(1);
        self
    }

    /// Lance la ligne à `bobber_pos`. Faux si une ligne est déjà lancée ou si
    /// la canne est cassée.
    pub fn start_cast(&mut self, bobber_pos: Vector3<f32>) -> bool {
        if self.cast || self.rod_broken {
            return false;
        }
        self.cast = true;
        self.bobber_pos = bobber_pos;
        self.wait_lure = self.lure;
        self.wait_ticks = self.roll_wait_ticks();
        self.bite_ticks = 0;
        self.nibble_ticks = 0;
        self.in_open_water = false;
        true
    }

    /// Synchronise Lure et Luck of the Sea depuis la canne tenue
    /// (`EnchantmentHelper.getFishingSpeedBonus` / `getFishingLuckBonus`).
    ///
    /// Si l'attente en cours a été tirée avec un autre niveau de Lure (le
    /// lancer précède la synchronisation du premier tick), elle est retirée
    /// avec le nouveau niveau. Le butin n'est jamais encore tiré à ce stade :
    /// Luck ne sert qu'au moment de [`Self::catch`].
    pub fn sync_rod_enchantments(&mut self, lure: u8, luck: u8) {
        let lure = lure.min(3);
        let luck = luck.min(3);
        self.luck = luck;
        if self.lure != lure {
            self.lure = lure;
            if self.cast && self.wait_ticks > 0 && self.wait_lure != lure {
                self.wait_lure = lure;
                self.wait_ticks = self.roll_wait_ticks();
            }
        }
    }

    /// Remonte la ligne. Réinitialise l'attente, sans durabilité perdue.
    pub fn reel_in(&mut self) -> Option<FishingEvent> {
        if !self.cast {
            return None;
        }
        self.reset_line();
        Some(FishingEvent::Reel)
    }

    /// Vrai quand la touche est en cours et que [`Self::catch`] peut aboutir.
    pub fn is_biting(&self) -> bool {
        self.cast && self.wait_ticks == 0 && self.bite_ticks == 0
    }

    /// Attente tirée dans `100..=600`, moins `100 × Lure`.
    ///
    /// Vanilla (`FishingHook.catchingFish`) retire `lureSpeed × 20 × 5` ; si
    /// le résultat est `<= 0`, le tirage est refait au tick suivant. On
    /// reproduit ce comportement en refaisant le tirage jusqu'à obtenir une
    /// attente strictement positive.
    pub fn roll_wait_ticks(&mut self) -> u32 {
        loop {
            let base = MIN_WAIT_TICKS
                + crate::entity::rand_int(&mut self.rng, MAX_WAIT_TICKS - MIN_WAIT_TICKS + 1);
            let reduced = base as i32 - self.lure as i32 * LURE_WAIT_REDUCTION as i32;
            if reduced > 0 {
                return reduced as u32;
            }
        }
    }

    /// Délai d'approche du poisson tiré dans `20..=80`
    /// (`timeUntilHooked`).
    pub fn roll_bite_ticks(&mut self) -> u32 {
        MIN_BITE_TICKS + crate::entity::rand_int(&mut self.rng, MAX_BITE_TICKS - MIN_BITE_TICKS + 1)
    }

    /// Fenêtre de touche tirée dans `20..=40` (`nibble`).
    pub fn roll_nibble_ticks(&mut self) -> u32 {
        MIN_NIBBLE_TICKS
            + crate::entity::rand_int(&mut self.rng, MAX_NIBBLE_TICKS - MIN_NIBBLE_TICKS + 1)
    }

    /// Un tick avec lecture de l'eau autour du bouchon.
    ///
    /// Le bouchon est « dans l'eau » si la case courante ou celle juste en
    /// dessous est de l'eau (comme un bouchon qui flotte à la surface). L'eau
    /// libre est calculée sur une zone 5×5 (condition Vanilla du trésor).
    pub fn tick(&mut self, world: &World) -> Vec<FishingEvent> {
        if !self.cast {
            return Vec::new();
        }
        let in_water = block_at_bobber(world, &self.bobber_pos) == BLOCK_WATER;
        if in_water {
            self.in_open_water = open_water(world, &self.bobber_pos);
        } else {
            self.in_open_water = false;
        }
        self.tick_with_water(in_water)
    }

    /// Un tick sans monde (tests, serveur sans chunks chargés).
    pub fn tick_with_water(&mut self, in_water: bool) -> Vec<FishingEvent> {
        if !self.cast || !in_water {
            return Vec::new();
        }
        let mut events = Vec::new();

        if self.wait_ticks > 0 {
            self.wait_ticks -= 1;
            if self.wait_ticks == 0 {
                // `timeUntilLured <= 0` → `timeUntilHooked = nextInt(20, 80)`.
                self.bite_ticks = self.roll_bite_ticks();
                events.push(FishingEvent::Splash);
            }
        } else if self.bite_ticks > 0 {
            self.bite_ticks -= 1;
            if self.bite_ticks == 0 {
                // Fin de l'approche : éclaboussure, `nibble = nextInt(20, 40)`.
                self.nibble_ticks = self.roll_nibble_ticks();
                events.push(FishingEvent::Bite);
            }
        } else if self.nibble_ticks > 0 {
            // Le poisson s'échappe si le joueur ne ferre pas dans la fenêtre :
            // `timeUntilLured = 0` puis nouveau tirage au tick suivant.
            self.nibble_ticks -= 1;
            if self.nibble_ticks == 0 {
                self.wait_lure = self.lure;
                self.wait_ticks = self.roll_wait_ticks();
            }
        }
        events
    }

    /// Ferre et remonte le butin. `None` si la touche n'est pas en cours.
    ///
    /// Consomme [`ROD_DAMAGE_PER_CATCH`] sur [`Self::rod_damage`] ; la canne
    /// casse à `rod_max_damage`.
    pub fn catch(&mut self) -> Option<FishingCatch> {
        let mut caught = self.take_catch()?;
        self.damage_rod(ROD_DAMAGE_PER_CATCH);
        caught.rod_broken = self.rod_broken;
        Some(caught)
    }

    /// Comme [`Self::catch`], mais applique la durabilité à la pile de canne
    /// réelle (`ItemStack.damage`) et vide la pile si elle casse.
    pub fn catch_with_rod(&mut self, rod: &mut ItemStack) -> Option<FishingCatch> {
        let mut caught = self.take_catch()?;
        if rod.is_empty() {
            self.rod_broken = true;
        } else {
            let broke = rod.hurt(ROD_DAMAGE_PER_CATCH);
            if broke {
                rod.count = 0;
                rod.damage = rod.max_damage();
                self.rod_broken = true;
            } else {
                rod.damage = rod.damage.saturating_add(ROD_DAMAGE_PER_CATCH);
            }
            self.rod_damage = rod.damage;
        }
        caught.rod_broken = self.rod_broken;
        Some(caught)
    }

    fn take_catch(&mut self) -> Option<FishingCatch> {
        if !self.is_biting() {
            return None;
        }
        let category = roll_category(&mut self.rng, self.luck, self.in_open_water);
        let drops = roll_loot_drops(category, self.luck, self.in_open_water, &mut self.rng);
        let (loot, loot_meta): (Vec<ItemStack>, Vec<Option<ItemMeta>>) = drops
            .into_iter()
            .map(|drop| (drop.stack, drop.meta))
            .unzip();
        let xp = 1 + crate::entity::rand_int(&mut self.rng, 6);
        self.last_category = Some(category);
        self.reset_line();
        Some(FishingCatch {
            category,
            loot,
            loot_meta,
            xp,
            rod_broken: self.rod_broken,
        })
    }

    /// Applique des dégâts à la canne ; renvoie vrai si elle casse.
    pub fn damage_rod(&mut self, amount: u16) -> bool {
        if self.rod_broken {
            return true;
        }
        self.rod_damage = self.rod_damage.saturating_add(amount);
        if self.rod_damage >= self.rod_max_damage {
            self.rod_broken = true;
            self.cast = false;
        }
        self.rod_broken
    }

    /// Réarme une canne cassée (nouvelle canne donnée par l'inventaire).
    pub fn replace_rod(&mut self, max_damage: u16) {
        self.rod_damage = 0;
        self.rod_max_damage = max_damage.max(1);
        self.rod_broken = false;
    }

    fn reset_line(&mut self) {
        self.cast = false;
        self.wait_ticks = 0;
        self.bite_ticks = 0;
        self.nibble_ticks = 0;
        self.in_open_water = false;
    }
}

/// Poids Vanilla des catégories, modifiés par `Luck of the Sea`
/// (`weight + quality × luck`, borné à 0 ; trésor seulement en eau libre).
pub fn category_weights(luck: u8, open_water: bool) -> (u32, u32, u32) {
    let luck = luck.min(3) as i32;
    let fish = (85 - luck).max(0) as u32;
    let junk = (10 - 2 * luck).max(0) as u32;
    let treasure = if open_water {
        (5 + 2 * luck).max(0) as u32
    } else {
        0
    };
    (fish, treasure, junk)
}

/// Tirage pondéré d'une catégorie (déterministe pour un `rng` donné).
pub fn roll_category(rng: &mut u32, luck: u8, open_water: bool) -> FishingCategory {
    let (fish, treasure, junk) = category_weights(luck, open_water);
    let total = fish + treasure + junk;
    if total == 0 {
        return FishingCategory::Fish;
    }
    let mut pick = crate::entity::rand_int(rng, total);
    if pick < fish {
        return FishingCategory::Fish;
    }
    pick -= fish;
    if pick < treasure {
        return FishingCategory::Treasure;
    }
    FishingCategory::Junk
}

/// Tirage du butin d'une catégorie depuis les tables extraites, **avec**
/// métadonnées (`set_damage` sur canne/arc, `enchant_with_levels` sur
/// arc/canne/livre, `set_potion` sur la fiole d'eau, `set_count` sur l'encre).
/// Repli sur le catalogue si les données ne sont pas chargées.
///
/// `luck` et `open_water` sont portés par le contexte (la catégorie a déjà
/// été tirée par [`roll_category`]) ; `Luck of the Sea` y ajoute son niveau
/// comme `FishingHook.retrieve` (`luck + player.getLuck()`, ce dernier à 0
/// ici — pas d'attribut `generic.luck` côté joueur).
pub fn roll_loot_drops(
    category: FishingCategory,
    luck: u8,
    open_water: bool,
    rng: &mut u32,
) -> Vec<LootDrop> {
    let ctx = LootContext::bare()
        .with_luck(luck.min(3) as f32)
        .with_open_water(open_water)
        .with_meta_functions();
    let drops = loot::roll_drops(category.loot_table(), &ctx, rng);
    if !drops.is_empty() {
        return drops;
    }
    let catalog = category.catalog();
    if catalog.is_empty() {
        return Vec::new();
    }
    let idx = crate::entity::rand_int(rng, catalog.len() as u32) as usize;
    let name = catalog[idx];
    if let Some(id) = crate::minecraft_data::item_id_u16(name) {
        vec![LootDrop::stack_only(ItemStack::new_item(id, 1))]
    } else {
        Vec::new()
    }
}

/// Variante historique (piles seules), sans Luck/eau libre.
pub fn roll_loot(category: FishingCategory, rng: &mut u32) -> Vec<ItemStack> {
    roll_loot_drops(category, 0, true, rng)
        .into_iter()
        .map(|drop| drop.stack)
        .collect()
}

/// Volume d'appel du lancer (`FishingRodItem.use` : `playSound(..., 0.5F, …)`).
pub const ROD_SOUND_THROW_VOLUME: f32 = 0.5;
/// Volume d'appel de la remontée (`FishingRodItem.use` : `1.0F`).
pub const ROD_SOUND_RETRIEVE_VOLUME: f32 = 1.0;

/// Pitch Vanilla des sons de canne :
/// `0.4F / (random.nextFloat() * 0.4F + 0.8F)` (`FishingRodItem.use`).
pub fn rod_sound_pitch(rng: &mut u32) -> f32 {
    0.4 / (crate::entity::rand01(rng) * 0.4 + 0.8)
}

fn block_at(world: &World, pos: &Vector3<f32>) -> u16 {
    world.get_block_world(
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    )
}

fn block_at_bobber(world: &World, pos: &Vector3<f32>) -> u16 {
    let x = pos.x.floor() as i32;
    let y = pos.y.floor() as i32;
    let z = pos.z.floor() as i32;
    let current = world.get_block_world(x, y, z);
    if current == BLOCK_WATER {
        return current;
    }
    world.get_block_world(x, y - 1, z)
}

/// Type d'une zone d'eau (`FishingHook.OpenWaterType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenWaterType {
    Invalid,
    AboveWater,
    InsideWater,
}

/// `FishingHook.getOpenWaterTypeForBlock` : air ou nénuphar = au-dessus de
/// l'eau ; eau **source** (sans collision) = dans l'eau ; tout le reste est
/// invalide.
fn open_water_type_for_block(state: u16) -> OpenWaterType {
    if state == crate::world::chunk::BLOCK_AIR {
        return OpenWaterType::AboveWater;
    }
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name == "lily_pad" {
        return OpenWaterType::AboveWater;
    }
    // `FluidState.isSource()` : `level == 0` pour l'eau Vanilla.
    if name == "water" && crate::world::block::property(state, "level") == Some("0") {
        return OpenWaterType::InsideWater;
    }
    OpenWaterType::Invalid
}

/// `FishingHook.getOpenWaterTypeForArea` : une zone 5×5 n'est valide que si
/// ses 25 blocs ont le **même** type.
fn open_water_type_for_area(world: &World, x: i32, y: i32, z: i32) -> OpenWaterType {
    let mut kind = None;
    for dx in -2..=2 {
        for dz in -2..=2 {
            let t = open_water_type_for_block(world.get_state_world(x + dx, y, z + dz));
            match kind {
                None => kind = Some(t),
                Some(k) if k == t => {}
                Some(_) => return OpenWaterType::Invalid,
            }
        }
    }
    kind.unwrap_or(OpenWaterType::Invalid)
}

/// Eau libre Vanilla (`FishingHook.calculateOpenWater`) : quatre couches
/// `y-1 ..= y+2`, chacune 5×5 homogène. La première couche doit être dans
/// l'eau ; une couche « au-dessus de l'eau » ne peut pas être suivie d'une
/// couche « dans l'eau ».
fn open_water(world: &World, pos: &Vector3<f32>) -> bool {
    let x = pos.x.floor() as i32;
    let y = pos.y.floor() as i32;
    let z = pos.z.floor() as i32;
    // Le bouchon peut flotter juste au-dessus de la case d'eau.
    let water_y = if world.get_block_world(x, y, z) == BLOCK_WATER {
        y
    } else if world.get_block_world(x, y - 1, z) == BLOCK_WATER {
        y - 1
    } else {
        return false;
    };

    let mut previous = OpenWaterType::Invalid;
    for dy in -1..=2 {
        let current = open_water_type_for_area(world, x, water_y + dy, z);
        match current {
            OpenWaterType::Invalid => return false,
            OpenWaterType::AboveWater => {
                if previous == OpenWaterType::Invalid {
                    return false;
                }
            }
            OpenWaterType::InsideWater => {
                if previous == OpenWaterType::AboveWater {
                    return false;
                }
            }
        }
        previous = current;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn empty_world() -> World {
        data();
        let mut world = World::new();
        for (cx, cz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
            world
                .chunks
                .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
        }
        world
    }

    fn set_water(world: &mut World, x: i32, y: i32, z: i32) {
        let water = crate::minecraft_data::id_by_name("water").expect("water");
        world.set_block_world(x, y, z, water);
    }

    fn stack_name(stack: &ItemStack) -> &'static str {
        if stack.item {
            crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("?")
        } else {
            crate::minecraft_data::block_name(stack.id)
        }
    }

    #[test]
    fn wait_bounds_and_lure_reduction() {
        for seed in 1..64u32 {
            let mut f = FishingState::new(0, 0, seed);
            assert!(f.start_cast(Vector3::new(0.5, 63.5, 0.5)));
            assert!(
                (MIN_WAIT_TICKS..=MAX_WAIT_TICKS).contains(&f.wait_ticks),
                "attente {} hors bornes",
                f.wait_ticks
            );
        }
        for seed in 1..64u32 {
            let mut f = FishingState::new(3, 0, seed);
            f.start_cast(Vector3::new(0.5, 63.5, 0.5));
            assert!(
                f.wait_ticks <= MAX_WAIT_TICKS - 3 * LURE_WAIT_REDUCTION,
                "Lure III : {} > 300",
                f.wait_ticks
            );
        }
    }

    #[test]
    fn bite_delay_is_twenty_to_eighty_ticks() {
        let mut f = FishingState::new(0, 0, 42);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 1;
        f.bite_ticks = 0;
        let events = f.tick_with_water(true);
        assert_eq!(events, vec![FishingEvent::Splash]);
        assert!((MIN_BITE_TICKS..=MAX_BITE_TICKS).contains(&f.bite_ticks));
        assert!(!f.is_biting());

        let mut ticks = 0;
        while !f.is_biting() {
            f.tick_with_water(true);
            ticks += 1;
            assert!(ticks <= MAX_BITE_TICKS + 1, "touche jamais atteinte");
        }
        assert!(
            (MIN_BITE_TICKS..=MAX_BITE_TICKS).contains(&ticks),
            "{ticks}"
        );
    }

    #[test]
    fn catch_requires_bite_and_returns_catalog_item() {
        data();
        let mut f = FishingState::new(0, 0, 99);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        assert!(f.catch().is_none(), "pas de prise sans touche");

        f.wait_ticks = 0;
        f.bite_ticks = 0;
        assert!(f.is_biting());
        let caught = f.catch().expect("prise");
        assert!(!f.cast, "la ligne est remontée");
        assert_eq!(caught.loot.len(), 1);
        let name = stack_name(&caught.loot[0]);
        assert!(
            caught.category.catalog().contains(&name),
            "{name} hors catalogue {:?}",
            caught.category.catalog()
        );
        assert!((1..=6).contains(&caught.xp));
        assert_eq!(f.rod_damage, ROD_DAMAGE_PER_CATCH);
    }

    #[test]
    fn loot_tables_cover_fish_treasure_and_junk() {
        data();
        for (category, catalog) in [
            (FishingCategory::Fish, FISH_CATALOG),
            (FishingCategory::Treasure, TREASURE_CATALOG),
            (FishingCategory::Junk, JUNK_CATALOG),
        ] {
            let mut rng = 0x1234_5678u32;
            let mut seen = 0usize;
            for _ in 0..200 {
                let stacks = roll_loot(category, &mut rng);
                assert_eq!(stacks.len(), 1, "{category:?}");
                let name = stack_name(&stacks[0]);
                assert!(
                    catalog.contains(&name),
                    "{category:?} : {name} hors catalogue"
                );
                seen += 1;
            }
            assert_eq!(seen, 200);
        }
    }

    #[test]
    fn treasure_requires_open_water() {
        let (fish, treasure, junk) = category_weights(0, false);
        assert_eq!((fish, treasure, junk), (85, 0, 10));
        let (_, treasure, _) = category_weights(3, true);
        assert_eq!(treasure, 11);
        let mut rng = 1u32;
        for _ in 0..5000 {
            assert_ne!(
                roll_category(&mut rng, 3, false),
                FishingCategory::Treasure,
                "trésor hors eau libre"
            );
        }
        let mut rng = 1u32;
        let mut saw = false;
        for _ in 0..5000 {
            saw |= roll_category(&mut rng, 3, true) == FishingCategory::Treasure;
        }
        assert!(saw, "trésor possible en eau libre");
    }

    #[test]
    fn rod_durability_breaks_and_rearms() {
        let mut f = FishingState::new(0, 0, 5).with_rod_damage(2);
        for i in 0..2 {
            f.start_cast(Vector3::new(0.5, 63.5, 0.5));
            f.wait_ticks = 0;
            f.bite_ticks = 0;
            let caught = f.catch().expect("prise");
            assert_eq!(caught.rod_broken, i == 1);
        }
        assert!(f.rod_broken);
        assert!(!f.start_cast(Vector3::new(0.5, 63.5, 0.5)), "canne cassée");
        f.replace_rod(ROD_MAX_DAMAGE);
        assert!(f.start_cast(Vector3::new(0.5, 63.5, 0.5)));
    }

    #[test]
    fn tick_reads_water_from_world_and_dry_bobber_waits() {
        let mut world = empty_world();
        // Eau sur 3 couches : `y-1` et `y` dans l'eau, `y+1`/`y+2` à l'air
        // (condition Vanilla des quatre couches de `calculateOpenWater`).
        for x in -2..=2 {
            for z in -2..=2 {
                for y in 61..=63 {
                    set_water(&mut world, x, y, z);
                }
            }
        }
        let mut f = FishingState::new(0, 0, 11);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 2;
        let events = f.tick(&world);
        assert_eq!(f.wait_ticks, 1);
        assert!(events.is_empty());
        assert!(f.in_open_water, "grande nappe d'eau = eau libre");

        // Un seul bloc d'eau peu profond : la couche `y-1` est de l'air, donc
        // la première couche « au-dessus de l'eau » invalide la zone.
        let mut shallow = empty_world();
        for x in -2..=2 {
            for z in -2..=2 {
                set_water(&mut shallow, x, 63, z);
            }
        }
        let mut g = FishingState::new(0, 0, 12);
        g.start_cast(Vector3::new(0.5, 63.5, 0.5));
        g.tick(&shallow);
        assert!(!g.in_open_water, "eau d'un bloc = pas d'eau libre");

        let dry = empty_world();
        f.tick(&dry);
        assert_eq!(f.wait_ticks, 1, "hors de l'eau, l'attente est figée");
    }

    #[test]
    fn catch_with_rod_applies_item_durability() {
        data();
        let rod_id = crate::minecraft_data::item_id_u16("fishing_rod").expect("fishing_rod");
        let mut rod = ItemStack::new_item(rod_id, 1);
        let mut f = FishingState::new(0, 0, 3);
        f.start_cast(Vector3::new(0.0, 63.5, 0.0));
        f.wait_ticks = 0;
        f.bite_ticks = 0;
        let caught = f.catch_with_rod(&mut rod).expect("prise");
        assert!(!caught.rod_broken);
        assert_eq!(rod.damage, 1);
    }

    #[test]
    fn nibble_window_lets_the_fish_escape() {
        let mut f = FishingState::new(0, 0, 21);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        f.wait_ticks = 0;
        f.bite_ticks = 1;
        let events = f.tick_with_water(true);
        assert_eq!(events, vec![FishingEvent::Bite], "fin de l'approche");
        assert!((MIN_NIBBLE_TICKS..=MAX_NIBBLE_TICKS).contains(&f.nibble_ticks));
        assert!(f.is_biting(), "fenêtre de touche ouverte");

        // Sans ferrage, le poisson s'échappe à la fin du `nibble` et une
        // nouvelle attente est tirée.
        let mut ticks = 0;
        while f.nibble_ticks > 0 {
            f.tick_with_water(true);
            ticks += 1;
            assert!(ticks <= MAX_NIBBLE_TICKS + 1);
        }
        assert!(!f.is_biting());
        assert!(f.wait_ticks > 0, "nouvelle attente après fuite");
    }

    #[test]
    fn sync_rod_enchantments_recomputes_wait_with_lure() {
        let mut f = FishingState::new(0, 0, 7);
        f.start_cast(Vector3::new(0.5, 63.5, 0.5));
        assert!(f.wait_ticks > 0);
        f.sync_rod_enchantments(3, 2);
        assert_eq!(f.lure, 3);
        assert_eq!(f.luck, 2);
        assert!(
            f.wait_ticks <= MAX_WAIT_TICKS - 3 * LURE_WAIT_REDUCTION,
            "Lure III synchronisé : {}",
            f.wait_ticks
        );
    }

    #[test]
    fn luck_weights_match_the_fishing_table_quality() {
        // `gameplay/fishing.json` : fish 85 (quality -1), junk 10 (-2),
        // treasure 5 (+2). En eau fermée, le trésor est filtré par la
        // condition `entity_properties` (poids 0).
        for luck in 0u8..=3 {
            let (fish, treasure, junk) = category_weights(luck, true);
            assert_eq!(fish, 85 - luck as u32);
            assert_eq!(junk, 10 - 2 * luck as u32);
            assert_eq!(treasure, 5 + 2 * luck as u32);
            let (fish, treasure, junk) = category_weights(luck, false);
            assert_eq!(fish, 85 - luck as u32);
            assert_eq!(junk, 10 - 2 * luck as u32);
            assert_eq!(treasure, 0);
        }
    }

    #[test]
    fn fishing_loot_is_deterministic_and_has_real_tables() {
        data();
        // Même graine → mêmes piles et mêmes métadonnées.
        let mut a = 0xDEAD_BEEFu32;
        let mut b = 0xDEAD_BEEFu32;
        let first = roll_loot_drops(FishingCategory::Treasure, 3, true, &mut a);
        let second = roll_loot_drops(FishingCategory::Treasure, 3, true, &mut b);
        assert_eq!(first, second);
        assert_eq!(a, b, "même nombre de tirages");

        // Le trésor réel contient des items de la table (arc, canne, livre,
        // nametag, selle, coquille) avec `set_damage`/`enchant_with_levels`.
        let mut saw_damage = false;
        let mut saw_enchant = false;
        let mut saw_book = false;
        let mut rng = 0x5EED_1234u32;
        for _ in 0..400 {
            for drop in roll_loot_drops(FishingCategory::Treasure, 3, true, &mut rng) {
                let name = stack_name(&drop.stack);
                assert!(
                    TREASURE_CATALOG.contains(&name),
                    "{name} hors table trésor"
                );
                if let Some(meta) = &drop.meta {
                    if !meta.enchantments.is_empty() {
                        saw_enchant = true;
                    }
                    if name == "enchanted_book" {
                        saw_book = true;
                    }
                }
                if drop.stack.damage > 0 {
                    saw_damage = true;
                    // `SetItemDamageFunction` : `damage = floor((1 − fraction)
                    // × max)` avec `fraction ∈ [0, 0.25]` → durabilité restante
                    // 75..100 %.
                    let max = drop.stack.max_damage() as u32;
                    assert!(
                        drop.stack.damage as u32 + 1 >= max * 3 / 4,
                        "set_damage 0..25 % : {}/{}",
                        drop.stack.damage,
                        max
                    );
                    assert!(drop.stack.damage as u32 <= max);
                }
            }
        }
        assert!(saw_damage, "set_damage sur canne/arc");
        assert!(saw_enchant, "enchant_with_levels sur le trésor");
        assert!(saw_book, "livre → livre enchanté");
    }

    #[test]
    fn junk_set_count_and_water_potion() {
        data();
        let mut saw_ink = false;
        let mut saw_potion = false;
        let mut rng = 0x0BAD_F00Du32;
        for _ in 0..2000 {
            for drop in roll_loot_drops(FishingCategory::Junk, 0, false, &mut rng) {
                let name = stack_name(&drop.stack);
                if name == "ink_sac" {
                    assert_eq!(drop.stack.count, 10, "set_count 10");
                    saw_ink = true;
                }
                if name == "potion" {
                    assert_eq!(
                        drop.meta.as_ref().and_then(|m| m.potion.as_deref()),
                        Some("water"),
                        "set_potion water"
                    );
                    saw_potion = true;
                }
            }
        }
        assert!(saw_ink, "encre ×10");
        assert!(saw_potion, "fiole d'eau");
    }
}
