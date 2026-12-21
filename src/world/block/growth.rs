// world/block/growth.rs — Croissance des **plantes** par random ticks
// (Vanilla 1.20.1 : canne à sucre, cactus, bambou, varech, verrue du Nether,
// cabosse et lianes du Nether).
//
// Port des `randomTick` Vanilla, avec une séparation nette entre :
//   - les **règles pures** ([`random_tick_plan`]) : elles lisent le monde via
//     le trait [`GrowthView`] et renvoient la liste des états à écrire, sans
//     toucher au monde. C'est ce qui rend chaque règle testable avec une vue
//     en mémoire (aucun chunk, aucun GPU) ;
//   - l'**application** ([`random_tick`]) : la même règle, appliquée à un
//     [`World`] via `edit_world` (comme `sapling::random_tick`), pour le
//     passage de random ticks.
//
// Références Vanilla (sources décompilées du dépôt `mcp_reborn`) :
//   - `SugarCaneBlock.randomTick` / `canSurvive` ;
//   - `CactusBlock.randomTick` / `canSurvive` ;
//   - `BambooStalkBlock.randomTick` / `growBamboo` / `canSurvive` et le tag
//     `#bamboo_plantable_on` ;
//   - `KelpBlock` + `GrowingPlantHeadBlock.randomTick`/`canGrowInto` ;
//   - `NetherWartBlock.randomTick` / `mayPlaceOn` ;
//   - `CocoaBlock.randomTick` / `canSurvive` ;
//   - `WeepingVinesBlock`/`TwistingVinesBlock` + `GrowingPlantHeadBlock`
//     (`NetherVines.isValidGrowthState` = air) ;
//   - `VineBlock.randomTick` n'est **pas** porté (règle optionnelle) : ses
//     directions aléatoires et la copie de faces demandent un modèle de
//     multiface qui n'existe pas encore ici.
//
// Simplifications documentées :
//   - la canne à sucre et le cactus avancent leur `age` à **chaque** random
//     tick (Vanilla 1.20.1 fait de même) ; le random tick lui-même est déjà le
//     tirage probabiliste ;
//   - le bambou suit `growBamboo` pour l'âge/l'épaisseur et `stage`, mais les
//     mises à jour `leaves` des deux blocs **sous** la pousse ne sont pas
//     répliquées (seul le nouveau bloc reçoit ses feuilles) ;
//   - le varech et les lianes du Nether n'ont pas de limite de hauteur dans
//     Vanilla autre que la hauteur du monde ; la limite d'âge 25 borne de
//     fait une colonne à 26 têtes ([`GROWING_PLANT_MAX_HEIGHT`]), utilisée
//     comme garde-fou ;
//   - les propriétés `waterlogged` ne sont pas prises en compte pour
//     l'adjacence à l'eau (le moteur approxime `FluidState` par le bloc
//     `water`/`lava`) ;
//   - le cactus ne propage pas les dégâts d'entité ici : `CactusBlock.
//     entityInside` (1,0 dégât `cactus`, 0,1 d'exhaustion) est appliqué au
//     joueur par `app::gameplay::update_environment` ; les mobs ne reçoivent
//     pas encore ces dégâts (leur `hurt` n'a pas la fenêtre d'invulnérabilité
//     de 10 ticks).
use std::sync::OnceLock;

use crate::entity::{rand01, rand_int};
use crate::world::chunk::{Chunk, CHUNK_SIZE_Y};
use crate::world::fluid::{fluid_of_state, FluidKind};
use crate::world::gen::tags;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

use super::{
    block_of_state, default_state, edit_world, is_air_state, property, state_with, state_with_over,
};

/// Hauteur maximale d'une canne à sucre (`SugarCaneBlock.randomTick`, `i < 3`).
pub const SUGAR_CANE_MAX_HEIGHT: i32 = 3;
/// Hauteur maximale d'un cactus (`CactusBlock.randomTick`, `i < 3`).
pub const CACTUS_MAX_HEIGHT: i32 = 3;
/// Hauteur maximale du bambou (`BambooStalkBlock.MAX_HEIGHT`).
pub const BAMBOO_MAX_HEIGHT: i32 = 16;
/// Âge maximal d'une canne/cactus (`AGE_15`).
pub const AGE_15_MAX: u32 = 15;
/// Âge maximal du varech et des lianes du Nether (`AGE_25`).
pub const AGE_25_MAX: u32 = 25;
/// Garde-fou de hauteur pour les plantes à tête vieillissante : une tête
/// d'âge 0 qui pousse jusqu'à l'âge 25 a ajouté 25 blocs, soit 26 au total.
pub const GROWING_PLANT_MAX_HEIGHT: i32 = (AGE_25_MAX + 1) as i32;
/// Probabilité de croissance du varech par random tick (`KelpBlock` : 0,14).
const KELP_GROW_PROBABILITY: f32 = 0.14;
/// Probabilité de croissance des lianes du Nether (`NetherVines` : 0,1).
const NETHER_VINE_GROW_PROBABILITY: f32 = 0.1;

/// Blocs dont ce module porte le random tick. Les corps (`kelp_plant`,
/// `*_vines_plant`) ne sont **pas** aléatoirement tickés par Vanilla : seules
/// les têtes poussent.
const GROWTH_NAMES: &[&str] = &[
    "sugar_cane",
    "cactus",
    "bamboo",
    "kelp",
    "nether_wart",
    "cocoa",
    "twisting_vines",
    "weeping_vines",
];

/// Une écriture d'état planifiée par une règle de croissance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockUpdate {
    pub pos: Pos,
    pub state: u16,
}

/// Vue minimale du monde lue par les règles pures.
///
/// [`World`] l'implémente pour le jeu ; les tests fournissent une carte en
/// mémoire ([`tests::TestView`]). Aucune méthode ne panique : une position
/// inconnue est de l'air et une position non chargée est traitée ainsi.
pub trait GrowthView {
    /// État de bloc à `pos` (air si absent).
    fn state_at(&self, pos: Pos) -> u16;

    /// Lumière brute au-dessus de `pos` (`getRawBrightness`) : 15 par défaut,
    /// 0..15 dans [`World`] via [`super::environment::light_at`].
    fn brightness_at(&self, _pos: Pos) -> u8 {
        15
    }

    /// Fluide à `pos` (`FluidState.getType`).
    fn fluid_at(&self, pos: Pos) -> Option<FluidKind> {
        fluid_of_state(self.state_at(pos))
    }

    /// Bloc à `pos`.
    fn block_at(&self, pos: Pos) -> u16 {
        block_of_state(self.state_at(pos))
    }

    /// Vrai si le bloc a une boîte de collision (`BlockState.isSolid`).
    fn is_solid_at(&self, pos: Pos) -> bool {
        Chunk::is_solid(self.block_at(pos))
    }

    /// Vrai si l'état est de l'air (`level.isEmptyBlock`).
    fn is_air_at(&self, pos: Pos) -> bool {
        is_air_state(self.state_at(pos))
    }
}

impl GrowthView for World {
    fn state_at(&self, pos: Pos) -> u16 {
        self.get_state_world(pos.0, pos.1, pos.2)
    }

    fn brightness_at(&self, pos: Pos) -> u8 {
        super::environment::light_at(self, pos)
    }
}

/// Vrai si le bloc est une plante dont ce module gère le random tick.
pub fn is_growth_block(block: u16) -> bool {
    GROWTH_NAMES.contains(&crate::minecraft_data::block_name(block))
}

/// Pré-filtre par palette du passage de random ticks (Vanilla
/// `LevelChunkSection.maybeHas`).
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: OnceLock<Vec<u16>> = OnceLock::new();
    if !super::is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        GROWTH_NAMES
            .iter()
            .filter_map(|name| crate::minecraft_data::id_by_name(name))
            .collect()
    })
}

/// Règle **pure** de random tick : renvoie les états à écrire (0, 1 ou 2
/// blocs), sans modifier le monde.
///
/// `state` est l'état courant de `pos` (l'appelant le lit sous le verrou du
/// chunk). Un état qui n'est pas une plante de [`GROWTH_NAMES`] renvoie un
/// plan vide, sans panic.
pub fn random_tick_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    match crate::minecraft_data::block_name(block_of_state(state)) {
        "sugar_cane" => sugar_cane_plan(view, pos, state),
        "cactus" => cactus_plan(view, pos, state),
        "bamboo" => bamboo_plan(view, pos, state, rng),
        "kelp" => kelp_plan(view, pos, state, rng),
        "nether_wart" => nether_wart_plan(view, pos, state, rng),
        "cocoa" => cocoa_plan(view, pos, state, rng),
        "twisting_vines" => nether_vine_plan(
            view,
            pos,
            state,
            rng,
            "twisting_vines",
            "twisting_vines_plant",
            1,
        ),
        "weeping_vines" => nether_vine_plan(
            view,
            pos,
            state,
            rng,
            "weeping_vines",
            "weeping_vines_plant",
            -1,
        ),
        _ => Vec::new(),
    }
}

/// Applique le random tick d'une plante au monde réel.
///
/// Même contrat que les autres comportements monde : renvoie les chunks dont
/// un état a changé (pour le re-maillage). Les écritures passent par
/// [`edit_world`] (notification de voisinage + TNT).
pub fn random_tick(world: &mut World, pos: Pos, state: u16, rng: &mut u32) -> Vec<ChunkKey> {
    let updates = random_tick_plan(world, pos, state, rng);
    let mut dirty: Vec<ChunkKey> = Vec::new();
    for update in updates {
        edit_world(world, update.pos, update.state, &mut dirty);
    }
    dirty
}

// ────────────────────────────── Outils ──────────────────────────────────────

fn offset(pos: Pos, dx: i32, dy: i32, dz: i32) -> Pos {
    (pos.0 + dx, pos.1 + dy, pos.2 + dz)
}

fn above(pos: Pos) -> Pos {
    offset(pos, 0, 1, 0)
}

fn below(pos: Pos) -> Pos {
    offset(pos, 0, -1, 0)
}

fn age_of(state: u16) -> Option<u32> {
    property(state, "age").and_then(|value| value.parse::<u32>().ok())
}

fn with_age(state: u16, age: u32) -> Option<u16> {
    let age = age.to_string();
    state_with_over(state, &[("age", age.as_str())])
}

fn default_of(name: &str) -> Option<u16> {
    crate::minecraft_data::id_by_name(name).map(default_state)
}

fn block_is(state: u16, name: &str) -> bool {
    crate::minecraft_data::block_name(block_of_state(state)) == name
}

/// Nombre de blocs `block` consécutifs **sous** `pos` (borné par la hauteur du
/// monde pour ne jamais boucler indéfiniment).
fn count_below<V: GrowthView + ?Sized>(view: &V, pos: Pos, block: u16) -> i32 {
    let mut count = 0;
    while count < CHUNK_SIZE_Y as i32 {
        if view.block_at(offset(pos, 0, -(count + 1), 0)) != block {
            break;
        }
        count += 1;
    }
    count
}

fn count_below_any<V: GrowthView + ?Sized>(view: &V, pos: Pos, names: &[&str]) -> i32 {
    let mut count = 0;
    while count < CHUNK_SIZE_Y as i32 {
        let b = view.block_at(offset(pos, 0, -(count + 1), 0));
        if !names.contains(&crate::minecraft_data::block_name(b)) {
            break;
        }
        count += 1;
    }
    count
}

fn is_jungle_log(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "jungle_log" | "jungle_wood" | "stripped_jungle_log" | "stripped_jungle_wood"
    )
}

// ──────────────────────────── Canne à sucre ─────────────────────────────────

/// `SugarCaneBlock.canSurvive` : sur une autre canne, ou sur `#dirt`/`#sand`
/// avec de l'eau (`FluidTags.WATER`) ou de la glace givrée sur un côté
/// horizontal du bloc de support.
fn sugar_cane_can_survive<V: GrowthView + ?Sized>(view: &V, pos: Pos) -> bool {
    let support = below(pos);
    let support_block = view.block_at(support);
    if block_is(view.state_at(support), "sugar_cane") {
        return true;
    }
    if !(tags::is_in_tag("minecraft:dirt", support_block)
        || tags::is_in_tag("minecraft:sand", support_block))
    {
        return false;
    }
    for delta in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        let neighbor = offset(support, delta.0, 0, delta.1);
        if view.fluid_at(neighbor) == Some(FluidKind::Water)
            || block_is(view.state_at(neighbor), "frosted_ice")
        {
            return true;
        }
    }
    false
}

/// `SugarCaneBlock.randomTick` : +1 d'âge, et à 15 pose une canne au-dessus
/// (hauteur maximale 3) en remettant l'âge du bloc courant à 0.
fn sugar_cane_plan<V: GrowthView + ?Sized>(view: &V, pos: Pos, state: u16) -> Vec<BlockUpdate> {
    if !sugar_cane_can_survive(view, pos) || !view.is_air_at(above(pos)) {
        return Vec::new();
    }
    if 1 + count_below(view, pos, block_of_state(state)) >= SUGAR_CANE_MAX_HEIGHT {
        return Vec::new();
    }
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= AGE_15_MAX {
        let Some(new_head) = default_of("sugar_cane") else {
            return Vec::new();
        };
        let Some(reset) = with_age(state, 0) else {
            return Vec::new();
        };
        vec![
            BlockUpdate {
                pos: above(pos),
                state: new_head,
            },
            BlockUpdate { pos, state: reset },
        ]
    } else {
        with_age(state, age + 1)
            .map(|next| vec![BlockUpdate { pos, state: next }])
            .unwrap_or_default()
    }
}

// ─────────────────────────────── Cactus ─────────────────────────────────────

/// `CactusBlock.canSurvive` : aucun voisin horizontal solide (ni lave), support
/// `#sand`/cactus, et pas de liquide au-dessus.
fn cactus_can_survive<V: GrowthView + ?Sized>(view: &V, pos: Pos) -> bool {
    for delta in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        let neighbor = offset(pos, delta.0, 0, delta.1);
        if view.is_solid_at(neighbor) || view.fluid_at(neighbor) == Some(FluidKind::Lava) {
            return false;
        }
    }
    let support = view.block_at(below(pos));
    let support_ok = crate::minecraft_data::block_name(support) == "cactus"
        || tags::is_in_tag("minecraft:sand", support);
    support_ok && view.fluid_at(above(pos)).is_none()
}

/// `CactusBlock.randomTick` : +1 d'âge, et à 15 pose un cactus au-dessus
/// (hauteur maximale 3) en remettant l'âge à 0.
fn cactus_plan<V: GrowthView + ?Sized>(view: &V, pos: Pos, state: u16) -> Vec<BlockUpdate> {
    if !cactus_can_survive(view, pos) {
        return Vec::new();
    }
    if 1 + count_below(view, pos, block_of_state(state)) >= CACTUS_MAX_HEIGHT {
        return Vec::new();
    }
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= AGE_15_MAX {
        let Some(new_head) = default_of("cactus") else {
            return Vec::new();
        };
        let Some(reset) = with_age(state, 0) else {
            return Vec::new();
        };
        vec![
            BlockUpdate {
                pos: above(pos),
                state: new_head,
            },
            BlockUpdate { pos, state: reset },
        ]
    } else {
        with_age(state, age + 1)
            .map(|next| vec![BlockUpdate { pos, state: next }])
            .unwrap_or_default()
    }
}

// ─────────────────────────────── Bambou ─────────────────────────────────────

/// `BambooStalkBlock.randomTick` + `growBamboo` (âge/épaisseur, feuilles,
/// `stage`). La pousse n'a lieu qu'à `stage == 0`, 1 fois sur 3, si la case
/// au-dessus est vide, si la lumière brute y est ≥ 9 et si la hauteur est
/// < 16.
fn bamboo_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    // `isRandomlyTicking` : stage 0 uniquement.
    if property(state, "stage") == Some("1") {
        return Vec::new();
    }
    if rand_int(rng, 3) != 0 {
        return Vec::new();
    }
    let target = above(pos);
    if !view.is_air_at(target) || view.brightness_at(target) < 9 {
        return Vec::new();
    }
    let bamboo = block_of_state(state);
    if !tags::is_in_tag("minecraft:bamboo_plantable_on", view.block_at(below(pos))) {
        return Vec::new();
    }
    let height = 1 + count_below(view, pos, bamboo);
    if height >= BAMBOO_MAX_HEIGHT {
        return Vec::new();
    }
    let age =
        if property(state, "age") != Some("1") && view.block_at(offset(pos, 0, -2, 0)) != bamboo {
            "0"
        } else {
            "1"
        };
    let below_state = view.state_at(below(pos));
    let leaves = if block_of_state(below_state) == bamboo
        && property(below_state, "leaves") != Some("none")
    {
        "large"
    } else {
        "small"
    };
    // `j = (height < 11 || !(rand < 0.25)) && height != 15 ? 0 : 1` :
    // le sommet (15) est toujours terminé, au-delà de 11 la pousse peut
    // s'arrêter.
    let stage = if height == 15 || (height >= 11 && rand01(rng) < 0.25) {
        "1"
    } else {
        "0"
    };
    let Some(new_state) = state_with(
        block_of_state(state),
        &[("age", age), ("leaves", leaves), ("stage", stage)],
    ) else {
        return Vec::new();
    };
    vec![BlockUpdate {
        pos: target,
        state: new_state,
    }]
}

// ─────────────────────────────── Varech ─────────────────────────────────────

/// `KelpBlock`/`GrowingPlantHeadBlock.randomTick` : une tête de varech d'âge
/// < 25 pousse au-dessus dans l'eau avec une probabilité de 0,14. La tête
/// courante devient `kelp_plant`, la nouvelle tête prend `age + 1`.
fn kelp_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= AGE_25_MAX || rand01(rng) >= KELP_GROW_PROBABILITY {
        return Vec::new();
    }
    let target = above(pos);
    if view.fluid_at(target) != Some(FluidKind::Water) {
        return Vec::new();
    }
    if 1 + count_below_any(view, pos, &["kelp", "kelp_plant"]) >= GROWING_PLANT_MAX_HEIGHT {
        return Vec::new();
    }
    let (Some(body), Some(new_head)) = (default_of("kelp_plant"), with_age(state, age + 1)) else {
        return Vec::new();
    };
    vec![
        BlockUpdate { pos, state: body },
        BlockUpdate {
            pos: target,
            state: new_head,
        },
    ]
}

// ───────────────────────── Verrue du Nether ─────────────────────────────────

/// `NetherWartBlock.randomTick` (`nextInt(10) == 0`, âge < 3) et
/// `mayPlaceOn(SOUL_SAND)`.
fn nether_wart_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    if !block_is(view.state_at(below(pos)), "soul_sand") {
        return Vec::new();
    }
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= 3 || rand_int(rng, 10) != 0 {
        return Vec::new();
    }
    with_age(state, age + 1)
        .map(|next| vec![BlockUpdate { pos, state: next }])
        .unwrap_or_default()
}

// ─────────────────────────────── Cabosse ────────────────────────────────────

/// `CocoaBlock.randomTick` (`nextInt(5) == 0`, âge < 2) et `canSurvive` :
/// le voisin dans la direction `facing` est un `#jungle_logs`.
fn cocoa_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= 2 {
        return Vec::new();
    }
    let delta = match property(state, "facing") {
        Some("north") => (0, 0, -1),
        Some("south") => (0, 0, 1),
        Some("west") => (-1, 0, 0),
        Some("east") => (1, 0, 0),
        _ => return Vec::new(),
    };
    if !is_jungle_log(view.block_at(offset(pos, delta.0, delta.1, delta.2))) {
        return Vec::new();
    }
    if rand_int(rng, 5) != 0 {
        return Vec::new();
    }
    // `state_with_over` conserve `facing` (Vanilla ne change que `age`).
    with_age(state, age + 1)
        .map(|next| vec![BlockUpdate { pos, state: next }])
        .unwrap_or_default()
}

// ──────────────────────── Lianes du Nether ──────────────────────────────────

/// `GrowingPlantHeadBlock.randomTick` pour `twisting_vines` (vers le haut) et
/// `weeping_vines` (vers le bas) : âge < 25, probabilité 0,1, cible = air.
/// La tête courante devient le corps et la cible reçoit la nouvelle tête.
fn nether_vine_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
    _head: &str,
    body: &str,
    direction: i32,
) -> Vec<BlockUpdate> {
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= AGE_25_MAX || rand01(rng) >= NETHER_VINE_GROW_PROBABILITY {
        return Vec::new();
    }
    let target = offset(pos, 0, direction, 0);
    if !view.is_air_at(target) {
        return Vec::new();
    }
    let (Some(body_state), Some(new_head)) = (default_of(body), with_age(state, age + 1)) else {
        return Vec::new();
    };
    vec![
        BlockUpdate {
            pos,
            state: body_state,
        },
        BlockUpdate {
            pos: target,
            state: new_head,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use crate::world::block::{
        default_state, property, random_tick_candidate_blocks, random_tick_dispatch, state_with,
        RandomTickKind,
    };
    use crate::world::chunk::BLOCK_STONE;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name} absent"))
    }

    fn state(name: &str) -> u16 {
        default_state(id(name))
    }

    /// Vue en mémoire : aucune dépendance à `World`/chunks pour tester les
    /// règles pures.
    struct TestView {
        states: HashMap<Pos, u16>,
        brightness: u8,
    }

    impl TestView {
        fn new() -> Self {
            Self {
                states: HashMap::new(),
                brightness: 15,
            }
        }

        fn set_block(&mut self, pos: Pos, name: &str) -> u16 {
            let s = state(name);
            self.states.insert(pos, s);
            s
        }

        fn set_state(&mut self, pos: Pos, state: u16) {
            self.states.insert(pos, state);
        }

        fn air(&mut self, pos: Pos) {
            self.states.remove(&pos);
        }
    }

    impl GrowthView for TestView {
        fn state_at(&self, pos: Pos) -> u16 {
            self.states.get(&pos).copied().unwrap_or_default()
        }

        fn brightness_at(&self, _pos: Pos) -> u8 {
            self.brightness
        }
    }

    fn apply(view: &mut TestView, updates: &[BlockUpdate]) {
        for update in updates {
            view.set_state(update.pos, update.state);
        }
    }

    /// Cherche un tirage qui déclenche la règle (les règles probabilistes sont
    /// déterministes à graine fixe ; la boucle évite de coder une graine).
    fn plan_eventually(view: &TestView, pos: Pos, state: u16, attempts: u32) -> Vec<BlockUpdate> {
        let mut rng = 0x1234_5678u32;
        for _ in 0..attempts {
            let plan = random_tick_plan(view, pos, state, &mut rng);
            if !plan.is_empty() {
                return plan;
            }
        }
        Vec::new()
    }

    #[test]
    fn candidats_et_dispatch_monde() {
        data();
        let candidates = random_tick_candidate_blocks();
        for name in GROWTH_NAMES {
            let block = id(name);
            assert!(is_growth_block(block), "{name} est une plante gérée");
            assert!(candidates.contains(&block), "{name} est un candidat");
            assert_eq!(
                random_tick_dispatch(state(name)),
                RandomTickKind::World,
                "{name} est dispatché en monde"
            );
        }
        assert!(!is_growth_block(BLOCK_STONE));
        // Les corps ne sont pas des têtes aléatoirement tickées.
        assert!(!is_growth_block(id("kelp_plant")));
        assert!(!is_growth_block(id("weeping_vines_plant")));
    }

    #[test]
    fn canne_a_sucre_age_eau_et_hauteur() {
        data();
        let mut view = TestView::new();
        view.set_block((0, 63, 0), "sand");
        view.set_block((1, 63, 0), "water");
        let cane = view.set_block((0, 64, 0), "sugar_cane");

        // Sans eau adjacente : pas de croissance.
        let mut dry = TestView::new();
        dry.set_block((0, 63, 0), "sand");
        let dry_cane = dry.set_block((0, 64, 0), "sugar_cane");
        assert!(random_tick_plan(&dry, (0, 64, 0), dry_cane, &mut 1).is_empty());

        // Avec eau : l'âge avance d'abord, puis une canne apparaît à 15.
        let mut current = cane;
        let mut pos = (0, 64, 0);
        for _ in 0..15 {
            let plan = random_tick_plan(&view, pos, current, &mut 7);
            assert_eq!(plan.len(), 1, "simple montée d'âge");
            apply(&mut view, &plan);
            current = plan[0].state;
            assert_eq!(pos, plan[0].pos);
        }
        assert_eq!(property(current, "age"), Some("15"));
        let plan = random_tick_plan(&view, pos, current, &mut 8);
        assert_eq!(plan.len(), 2, "pose au-dessus + remise à zéro");
        apply(&mut view, &plan);
        assert_eq!(property(view.state_at((0, 65, 0)), "age"), Some("0"));

        // La nouvelle tête pousse jusqu'à la hauteur 3, puis s'arrête.
        pos = (0, 65, 0);
        current = view.state_at(pos);
        for _ in 0..15 {
            let plan = random_tick_plan(&view, pos, current, &mut 9);
            apply(&mut view, &plan);
            current = plan[0].state;
        }
        let plan = random_tick_plan(&view, pos, current, &mut 10);
        apply(&mut view, &plan);
        assert_eq!(property(view.state_at((0, 66, 0)), "age"), Some("0"));
        let top = view.state_at((0, 66, 0));
        for _ in 0..20 {
            assert!(
                random_tick_plan(&view, (0, 66, 0), top, &mut 11).is_empty(),
                "hauteur maximale 3"
            );
        }
        assert!(view.is_air_at((0, 67, 0)));

        // Mauvais support : pas de croissance.
        let mut stone = TestView::new();
        stone.set_block((0, 63, 0), "stone");
        stone.set_block((1, 63, 0), "water");
        let cane = stone.set_block((0, 64, 0), "sugar_cane");
        assert!(random_tick_plan(&stone, (0, 64, 0), cane, &mut 12).is_empty());
    }

    #[test]
    fn cactus_age_air_et_hauteur() {
        data();
        let mut view = TestView::new();
        view.set_block((0, 63, 0), "sand");
        let mut cactus = view.set_block((0, 64, 0), "cactus");
        let plan = random_tick_plan(&view, (0, 64, 0), cactus, &mut 1);
        assert_eq!(plan.len(), 1);
        apply(&mut view, &plan);
        cactus = plan[0].state;
        assert_eq!(property(cactus, "age"), Some("1"));

        // À 15 : pose au-dessus et remise à 0.
        cactus = state_with(id("cactus"), &[("age", "15")]).unwrap();
        view.set_state((0, 64, 0), cactus);
        let plan = random_tick_plan(&view, (0, 64, 0), cactus, &mut 2);
        assert_eq!(plan.len(), 2);
        apply(&mut view, &plan);
        assert_eq!(property(view.state_at((0, 64, 0)), "age"), Some("0"));
        assert_eq!(property(view.state_at((0, 65, 0)), "age"), Some("0"));

        // Trois cactus : hauteur maximale.
        view.set_block((0, 65, 0), "cactus");
        view.set_block((0, 66, 0), "cactus");
        let top = state_with(id("cactus"), &[("age", "15")]).unwrap();
        view.set_state((0, 66, 0), top);
        assert!(random_tick_plan(&view, (0, 66, 0), top, &mut 3).is_empty());

        // Voisin horizontal solide : `canSurvive` faux.
        let mut blocked = TestView::new();
        blocked.set_block((0, 63, 0), "sand");
        blocked.set_block((1, 64, 0), "stone");
        let cactus = blocked.set_block((0, 64, 0), "cactus");
        assert!(random_tick_plan(&blocked, (0, 64, 0), cactus, &mut 4).is_empty());

        // Mauvais support.
        let mut dirt = TestView::new();
        dirt.set_block((0, 63, 0), "dirt");
        let cactus = dirt.set_block((0, 64, 0), "cactus");
        assert!(random_tick_plan(&dirt, (0, 64, 0), cactus, &mut 5).is_empty());
    }

    #[test]
    fn bambou_lumiere_stage_et_hauteur() {
        data();
        let mut view = TestView::new();
        view.set_block((0, 63, 0), "dirt");
        let bamboo = view.set_block((0, 64, 0), "bamboo");
        let plan = plan_eventually(&view, (0, 64, 0), bamboo, 200);
        assert_eq!(plan.len(), 1, "une pousse de bambou");
        apply(&mut view, &plan);
        let grown = view.state_at((0, 65, 0));
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(grown)),
            "bamboo"
        );
        assert_eq!(property(grown, "leaves"), Some("small"));

        // Stage 1 : plus de random tick.
        let stage1 = state_with(id("bamboo"), &[("stage", "1")]).unwrap();
        view.set_state((0, 64, 0), stage1);
        for _ in 0..100 {
            assert!(random_tick_plan(&view, (0, 64, 0), stage1, &mut 3).is_empty());
        }

        // Lumière < 9 : pas de croissance.
        view.set_state((0, 64, 0), bamboo);
        view.air((0, 65, 0));
        view.brightness = 8;
        for _ in 0..100 {
            assert!(random_tick_plan(&view, (0, 64, 0), bamboo, &mut 4).is_empty());
        }

        // 16 blocs : plafond.
        let mut tall = TestView::new();
        tall.set_block((0, 63, 0), "dirt");
        for y in 64..80 {
            tall.set_block((0, y, 0), "bamboo");
        }
        let top = tall.state_at((0, 79, 0));
        for _ in 0..20 {
            assert!(random_tick_plan(&tall, (0, 79, 0), top, &mut 5).is_empty());
        }

        // Mauvais support.
        let mut stone = TestView::new();
        stone.set_block((0, 63, 0), "stone");
        let bamboo = stone.set_block((0, 64, 0), "bamboo");
        assert!(plan_eventually(&stone, (0, 64, 0), bamboo, 200).is_empty());
    }

    #[test]
    fn varech_eau_age_et_hauteur() {
        data();
        let mut view = TestView::new();
        view.set_block((0, 64, 0), "water");
        let kelp = view.set_block((0, 63, 0), "kelp");
        let plan = plan_eventually(&view, (0, 63, 0), kelp, 300);
        assert_eq!(plan.len(), 2, "tête → corps + nouvelle tête");
        apply(&mut view, &plan);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(view.state_at((0, 63, 0)))),
            "kelp_plant"
        );
        assert_eq!(property(view.state_at((0, 64, 0)), "age"), Some("1"));

        // Âge 25 : plus de croissance.
        let old = state_with(id("kelp"), &[("age", "25")]).unwrap();
        view.set_state((0, 63, 0), old);
        for _ in 0..100 {
            assert!(random_tick_plan(&view, (0, 63, 0), old, &mut 2).is_empty());
        }

        // Pas d'eau au-dessus.
        let mut dry = TestView::new();
        let kelp = dry.set_block((0, 63, 0), "kelp");
        assert!(plan_eventually(&dry, (0, 63, 0), kelp, 300).is_empty());

        // 26 blocs : garde-fou de hauteur.
        let mut tall = TestView::new();
        for y in 60..85 {
            tall.set_block((0, y, 0), "kelp_plant");
        }
        let head = tall.set_block((0, 85, 0), "kelp");
        tall.set_block((0, 86, 0), "water");
        for _ in 0..100 {
            assert!(random_tick_plan(&tall, (0, 85, 0), head, &mut 3).is_empty());
        }
    }

    #[test]
    fn verrue_du_nether_soul_sand_et_age() {
        data();
        let mut view = TestView::new();
        view.set_block((0, 63, 0), "soul_sand");
        let wart = view.set_block((0, 64, 0), "nether_wart");
        let plan = plan_eventually(&view, (0, 64, 0), wart, 300);
        assert_eq!(plan.len(), 1);
        apply(&mut view, &plan);
        assert_eq!(property(view.state_at((0, 64, 0)), "age"), Some("1"));

        let old = state_with(id("nether_wart"), &[("age", "3")]).unwrap();
        view.set_state((0, 64, 0), old);
        for _ in 0..100 {
            assert!(random_tick_plan(&view, (0, 64, 0), old, &mut 2).is_empty());
        }

        let mut dirt = TestView::new();
        dirt.set_block((0, 63, 0), "dirt");
        let wart = dirt.set_block((0, 64, 0), "nether_wart");
        assert!(plan_eventually(&dirt, (0, 64, 0), wart, 300).is_empty());
    }

    #[test]
    fn cabosse_jungle_log_facing_et_age() {
        data();
        let cocoa = state_with(id("cocoa"), &[("facing", "north")]).unwrap();

        let mut north = TestView::new();
        north.set_block((0, 64, -1), "jungle_log");
        north.set_state((0, 64, 0), cocoa);
        let plan = plan_eventually(&north, (0, 64, 0), cocoa, 200);
        assert_eq!(plan.len(), 1);
        apply(&mut north, &plan);
        let grown = north.state_at((0, 64, 0));
        assert_eq!(property(grown, "age"), Some("1"));
        assert_eq!(property(grown, "facing"), Some("north"), "facing conservé");

        // Direction est : le support doit être à l'est.
        let east = state_with(id("cocoa"), &[("facing", "east")]).unwrap();
        let mut side = TestView::new();
        side.set_block((1, 64, 0), "jungle_wood");
        side.set_state((0, 64, 0), east);
        assert_eq!(plan_eventually(&side, (0, 64, 0), east, 200).len(), 1);

        // Âge 2 : saturée.
        let old = state_with(id("cocoa"), &[("age", "2"), ("facing", "north")]).unwrap();
        north.set_state((0, 64, 0), old);
        for _ in 0..100 {
            assert!(random_tick_plan(&north, (0, 64, 0), old, &mut 3).is_empty());
        }

        // Mauvais support (chêne) : pas de croissance.
        let mut oak = TestView::new();
        oak.set_block((0, 64, -1), "oak_log");
        oak.set_state((0, 64, 0), cocoa);
        assert!(plan_eventually(&oak, (0, 64, 0), cocoa, 200).is_empty());
    }

    #[test]
    fn lianes_du_nether_haut_bas_et_age() {
        data();

        // Twisting vines : pousse vers le haut, tête → corps.
        let mut up = TestView::new();
        let head = up.set_block((0, 64, 0), "twisting_vines");
        let plan = plan_eventually(&up, (0, 64, 0), head, 300);
        assert_eq!(plan.len(), 2);
        apply(&mut up, &plan);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(up.state_at((0, 64, 0)))),
            "twisting_vines_plant"
        );
        assert_eq!(property(up.state_at((0, 65, 0)), "age"), Some("1"));

        // Weeping vines : pousse vers le bas.
        let mut down = TestView::new();
        let head = down.set_block((0, 64, 0), "weeping_vines");
        let plan = plan_eventually(&down, (0, 64, 0), head, 300);
        apply(&mut down, &plan);
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(down.state_at((0, 64, 0)))),
            "weeping_vines_plant"
        );
        assert_eq!(property(down.state_at((0, 63, 0)), "age"), Some("1"));

        // Âge 25 : plus de random tick.
        let old = state_with(id("twisting_vines"), &[("age", "25")]).unwrap();
        up.set_state((0, 64, 0), old);
        for _ in 0..100 {
            assert!(random_tick_plan(&up, (0, 64, 0), old, &mut 4).is_empty());
        }

        // Cible occupée : pas de croissance.
        let mut blocked = TestView::new();
        let head = blocked.set_block((0, 64, 0), "twisting_vines");
        blocked.set_block((0, 65, 0), "stone");
        assert!(plan_eventually(&blocked, (0, 64, 0), head, 300).is_empty());
    }

    #[test]
    fn etats_inconnus_ne_paniquent_pas() {
        data();
        let view = TestView::new();
        for state in [u16::MAX, 0, BLOCK_STONE] {
            let mut rng = 1u32;
            assert!(random_tick_plan(&view, (0, 0, 0), state, &mut rng).is_empty());
        }
    }

    #[test]
    fn random_tick_applique_au_monde_et_trace_le_chunk() {
        data();
        let mut world = World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        world.set_block_world(4, 299, 4, id("sand"));
        world.set_block_world(5, 299, 4, id("water"));
        let cane = state("sugar_cane");
        world.set_state_world(4, 300, 4, cane);

        let mut rng = 0x1234_5678u32;
        let dirty = random_tick(&mut world, (4, 300, 4), cane, &mut rng);
        assert_eq!(property(world.get_state_world(4, 300, 4), "age"), Some("1"));
        assert_eq!(dirty, vec![(0, 0)], "chunk touché, dédupliqué");
    }
}
