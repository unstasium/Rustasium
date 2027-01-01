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
//   - `BambooStalkBlock.randomTick` / `growBamboo` / `canSurvive`,
//     `BambooSaplingBlock.randomTick` / `growBamboo` et le tag
//     `#bamboo_plantable_on` ;
//   - `KelpBlock` + `GrowingPlantHeadBlock.randomTick`/`canGrowInto` ;
//   - `NetherWartBlock.randomTick` / `mayPlaceOn` ;
//   - `CocoaBlock.randomTick` / `canSurvive` ;
//   - `WeepingVinesBlock`/`TwistingVinesBlock` + `GrowingPlantHeadBlock`
//     (`NetherVines.isValidGrowthState` = air) ;
//   - `VineBlock.randomTick` complet : tirage 1/4, direction `Direction.
//     getRandom` (ordre DOWN, UP, NORTH, SOUTH, WEST, EAST), croissance sur
//     une face horizontale (copie de faces, attache diagonale, 5 % de pousse
//     verticale), pousse vers le haut (support plein au-dessus, copie de
//     faces vers `pos.above()`), pousse vers le bas (`copyRandomFaces`), et
//     `canSpread` (moins de 5 vignes dans le cube 9×3×9). La règle de jeu
//     `doVinesSpread` est portée par un état thread-local
//     ([`set_do_vines_spread`], vrai par défaut comme Vanilla) et alimentée par
//     l'app depuis la règle de jeu (`app/frame.rs`).
//
// Simplifications documentées :
//   - la canne à sucre et le cactus avancent leur `age` à **chaque** random
//     tick (Vanilla 1.20.1 fait de même) ; le random tick lui-même est déjà le
//     tirage probabiliste ;
//   - le bambou suit `growBamboo` pour l'âge/l'épaisseur, `stage` et les mises
//     à jour `leaves` des deux blocs **sous** la pousse (comme Vanilla) ;
//   - le varech et les lianes du Nether n'ont pas de limite de hauteur dans
//     Vanilla autre que la hauteur du monde ; la limite d'âge 25 borne de
//     fait une colonne à 26 têtes ([`GROWING_PLANT_MAX_HEIGHT`]), utilisée
//     comme garde-fou ;
//   - les propriétés `waterlogged` ne sont pas prises en compte pour
//     l'adjacence à l'eau (le moteur approxime `FluidState` par le bloc
//     `water`/`lava`) ;
//   - le cactus ne propage pas les dégâts d'entité ici : `CactusBlock.
//     entityInside` (1,0 dégât `cactus`, 0,1 d'exhaustion) est appliqué au
//     joueur par `app::gameplay::update_environment` et aux mobs par leur
//     `tick` (`entity::mob`, fenêtre d'invulnérabilité de 10 ticks).
use std::cell::Cell;
use std::sync::OnceLock;

use crate::entity::{rand01, rand_int};
use crate::world::chunk::{Chunk, CHUNK_SIZE_Y};
use crate::world::fluid::{fluid_of_state, FluidKind};
use crate::world::gen::tags;
use crate::world::tick::{Pos, TickPriority};
use crate::world::chunk::Face;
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
    "bamboo_sapling",
    "kelp",
    "nether_wart",
    "cocoa",
    "twisting_vines",
    "weeping_vines",
    "vine",
    "sweet_berry_bush",
    "cave_vines",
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
    /// 0..15 dans [`World`] via [`super::environment::raw_brightness_at`].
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

    /// Borne basse de construction du monde (`Level.getMinBuildHeight`),
    /// exprimée en y **local** moteur (0 par défaut).
    fn min_build_height(&self) -> i32 {
        i32::MIN
    }

    /// Borne haute exclusive de construction (`Level.getMaxBuildHeight`).
    fn max_build_height(&self) -> i32 {
        i32::MAX
    }
}

impl GrowthView for World {
    fn state_at(&self, pos: Pos) -> u16 {
        self.get_state_world(pos.0, pos.1, pos.2)
    }

    fn brightness_at(&self, pos: Pos) -> u8 {
        super::environment::raw_brightness_at(self, pos)
    }

    fn min_build_height(&self) -> i32 {
        0
    }

    fn max_build_height(&self) -> i32 {
        self.dimension.height()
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
        "bamboo_sapling" => bamboo_sapling_plan(view, pos, rng),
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
        "vine" => vine_plan(view, pos, state, rng),
        "sweet_berry_bush" => sweet_berry_plan(view, pos, state, rng),
        "cave_vines" => cave_vines_plan(view, pos, state, rng),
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

/// `canSurvive` des plantes hautes à tick de support différé (canne à sucre,
/// cactus, bambou) : les règles pures de croissance réutilisées telles
/// quelles (`SugarCaneBlock.canSurvive`, `CactusBlock.canSurvive`,
/// `BambooStalkBlock.canSurvive`).
pub fn can_survive(world: &World, pos: Pos, state: u16) -> bool {
    match crate::minecraft_data::block_name(block_of_state(state)) {
        "sugar_cane" => sugar_cane_can_survive(world, pos),
        "cactus" => cactus_can_survive(world, pos),
        "bamboo" | "bamboo_sapling" => tags::is_in_tag(
            "minecraft:bamboo_plantable_on",
            block_of_state(world.get_state_world(pos.0, pos.1 - 1, pos.2)),
        ),
        _ => true,
    }
}

/// Vrai pour les blocs dont le `tick` planifié détruit la plante si
/// `canSurvive` est faux (`SugarCaneBlock`, `CactusBlock`, `BambooStalkBlock`).
pub fn has_support_tick(block: u16) -> bool {
    super::is_installed()
        && matches!(
            crate::minecraft_data::block_name(block),
            "sugar_cane" | "cactus" | "bamboo"
        )
}

/// `Block.tick` des plantes hautes : `destroyBlock(pos, true)` si
/// `canSurvive` est faux. Le butin est mis en file dans
/// `World::pending_piston_drops` (équivalent `destroyBlock(pos, true)`), comme
/// pour `coral`/`sapling`/`crops`.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    if !super::is_installed() {
        return dirty;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !has_support_tick(block_of_state(state)) {
        return dirty;
    }
    if !can_survive(world, pos, state) {
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, crate::world::chunk::BLOCK_AIR, &mut dirty);
    }
    dirty
}

/// `updateShape` des plantes hautes : planifie un tick à 1 tick si le support
/// est perdu ; pour le bambou, `neighborState(UP).AGE > AGE` fait cycler
/// `AGE` (`BambooStalkBlock.updateShape`).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    if !super::is_installed() {
        return dirty;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !has_support_tick(block) {
        return dirty;
    }
    if !can_survive(world, pos, state) {
        world.schedule_block_tick(pos, block, 1, TickPriority::Normal);
        return dirty;
    }
    if crate::minecraft_data::block_name(block) == "bamboo" {
        let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
        if crate::minecraft_data::block_name(block_of_state(above)) == "bamboo" {
            let age = property(state, "age").and_then(|v| v.parse::<u8>().ok());
            let age_above = property(above, "age").and_then(|v| v.parse::<u8>().ok());
            if let (Some(age), Some(age_above)) = (age, age_above) {
                if age_above > age {
                    let next_age = if age == 0 { "1" } else { "0" };
                    if let Some(next) = state_with_over(state, &[("age", next_age)]) {
                        if world.set_state_world_no_update(pos.0, pos.1, pos.2, next) {
                            dirty.push(crate::world::tick::chunk_key_of(pos));
                        }
                    }
                }
            }
        }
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

// ────────────────────────────── Pousse de bambou ────────────────────────────

/// `BambooSaplingBlock.randomTick` + `growBamboo` : 1 tirage sur 3
/// (`nextInt(3) == 0`, consommé en premier), case au-dessus vide et lumière
/// brute ≥ 9 → pose de `bamboo[leaves=small]` au-dessus (l'état par défaut
/// `age=0, stage=0, leaves=none` modifié par `LEAVES=SMALL`). La pousse
/// elle-même reste en place ; `updateShape` (UP = bambou) la convertit en
/// `bamboo` par défaut au passage de voisinage suivant.
fn bamboo_sapling_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    if rand_int(rng, 3) != 0 {
        return Vec::new();
    }
    let target = above(pos);
    if !view.is_air_at(target) || view.brightness_at(target) < 9 {
        return Vec::new();
    }
    let Some(bamboo) = default_of("bamboo") else {
        return Vec::new();
    };
    let Some(next) = state_with_over(bamboo, &[("leaves", "small")]) else {
        return Vec::new();
    };
    vec![BlockUpdate {
        pos: target,
        state: next,
    }]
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
    let below2 = offset(pos, 0, -2, 0);
    let below2_state = view.state_at(below2);
    // `bambooleaves` : LARGE si le bloc du dessous est un bambou déjà feuillu,
    // sinon SMALL. Dans le cas LARGE, si le bloc à −2 est aussi du bambou,
    // `growBamboo` rétrograde ses feuilles : dessous → SMALL, −2 → NONE
    // (écrits avant la nouvelle pousse, comme les `setBlock(..., 3)` Java).
    let mut updates: Vec<BlockUpdate> = Vec::with_capacity(3);
    let leaves = if block_of_state(below_state) == bamboo
        && property(below_state, "leaves") != Some("none")
    {
        if block_of_state(below2_state) == bamboo {
            if let Some(small) = state_with_over(below_state, &[("leaves", "small")]) {
                updates.push(BlockUpdate {
                    pos: below(pos),
                    state: small,
                });
                if let Some(none_state) =
                    state_with_over(below2_state, &[("leaves", "none")])
                {
                    updates.push(BlockUpdate {
                        pos: below2,
                        state: none_state,
                    });
                }
            }
        }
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
    updates.push(BlockUpdate {
        pos: target,
        state: new_state,
    });
    updates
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

// ───────────────────────────────── Vignes ──────────────────────────────────

thread_local! {
    /// Règle `GameRules.RULE_DOVINESSPREAD` (défaut Vanilla `true`).
    static DO_VINES_SPREAD: Cell<bool> = const { Cell::new(true) };
}

/// Renseigne la règle `doVinesSpread` (`GameRules.RULE_DOVINESSPREAD`).
/// Défaut : `true` (Vanilla). L'app n'appelle pas encore ce setter.
pub fn set_do_vines_spread(enabled: bool) {
    DO_VINES_SPREAD.with(|cell| cell.set(enabled));
}

/// État courant de la règle `doVinesSpread`.
pub fn do_vines_spread() -> bool {
    DO_VINES_SPREAD.with(|cell| cell.get())
}

/// `Direction.values()` (ordre Java 1.20.1) : DOWN, UP, NORTH, SOUTH, WEST,
/// EAST.
const JAVA_DIRECTIONS: [(&str, i32, i32, i32); 6] = [
    ("down", 0, -1, 0),
    ("up", 0, 1, 0),
    ("north", 0, 0, -1),
    ("south", 0, 0, 1),
    ("west", -1, 0, 0),
    ("east", 1, 0, 0),
];

/// `Direction.Plane.HORIZONTAL` (ordre Java : NORTH, EAST, SOUTH, WEST).
const HORIZONTAL_DIRECTIONS: [(&str, i32, i32); 4] = [
    ("north", 0, -1),
    ("east", 1, 0),
    ("south", 0, 1),
    ("west", -1, 0),
];

fn direction_vec(name: &str) -> (i32, i32, i32) {
    JAVA_DIRECTIONS
        .iter()
        .find(|(dir, ..)| *dir == name)
        .map(|&(_, dx, dy, dz)| (dx, dy, dz))
        .unwrap_or((0, 0, 0))
}

fn direction_opposite(name: &str) -> &'static str {
    match name {
        "down" => "up",
        "up" => "down",
        "north" => "south",
        "south" => "north",
        "west" => "east",
        _ => "west",
    }
}

fn direction_clockwise(name: &str) -> &'static str {
    match name {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        _ => "north",
    }
}

fn direction_counter_clockwise(name: &str) -> &'static str {
    match name {
        "north" => "west",
        "west" => "south",
        "south" => "east",
        _ => "north",
    }
}

fn face_of_direction(name: &str) -> Face {
    match name {
        "down" => Face::Down,
        "up" => Face::Up,
        "north" => Face::North,
        "south" => Face::South,
        "west" => Face::West,
        _ => Face::East,
    }
}

fn vine_has_face(state: u16, face: &str) -> bool {
    property(state, face) == Some("true")
}

fn vine_with_face(state: u16, face: &str, value: bool) -> Option<u16> {
    state_with_over(
        state,
        &[(face, if value { "true" } else { "false" })],
    )
}

fn vine_has_horizontal_connection(state: u16) -> bool {
    HORIZONTAL_DIRECTIONS
        .iter()
        .any(|(dir, ..)| vine_has_face(state, dir))
}

/// `MultifaceBlock.canAttachTo(level, direction, neighborPos, neighborState)` :
/// la face **opposée à `direction`** du voisin est pleine dans la forme de
/// support ou de collision. Les formes de support sont approchées par les
/// boîtes de collision (+ `soul_sand`/`mud` pleins, comme les autres modules).
fn vine_can_attach_to(neighbor_state: u16, face: Face) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(neighbor_state));
    if matches!(name, "soul_sand" | "mud") {
        return true;
    }
    if name.ends_with("_leaves") {
        // `LeavesBlock.getBlockSupportShape` est vide, mais sa forme de
        // collision est pleine : `canAttachTo` teste le OU des deux.
        return true;
    }
    super::amethyst::is_face_sturdy(neighbor_state, face)
}

/// `VineBlock.isAcceptableNeighbour(level, neighborPos, direction)`.
fn vine_is_acceptable_neighbour<V: GrowthView + ?Sized>(
    view: &V,
    neighbor_pos: Pos,
    direction: &str,
) -> bool {
    let neighbor_state = view.state_at(neighbor_pos);
    vine_can_attach_to(
        neighbor_state,
        face_of_direction(direction_opposite(direction)),
    )
}

/// `VineBlock.canSupportAtFace(level, pos, direction)`.
fn vine_can_support_at_face<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    direction: &str,
) -> bool {
    if direction == "down" {
        return false;
    }
    let (dx, dy, dz) = direction_vec(direction);
    let neighbor = offset(pos, dx, dy, dz);
    if vine_is_acceptable_neighbour(view, neighbor, direction) {
        return true;
    }
    if dy != 0 {
        return false;
    }
    let above_state = view.state_at(above(pos));
    block_is(above_state, "vine") && vine_has_face(above_state, direction)
}

/// `VineBlock.canSpread(level, pos)` : recherche de moins de 5 vignes dans
/// le cube `x±4, y-1..=y+1, z±4` (le cube inclut la position courante).
fn vine_can_spread<V: GrowthView + ?Sized>(view: &V, pos: Pos) -> bool {
    let mut remaining = 5;
    for dy in -1..=1 {
        for dx in -4..=4 {
            for dz in -4..=4 {
                let p = offset(pos, dx, dy, dz);
                if block_is(view.state_at(p), "vine") {
                    remaining -= 1;
                    if remaining <= 0 {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// `VineBlock.copyRandomFaces(state, targetState, random)` : copie sur l'état
/// cible les faces horizontales de `state` retenues par `nextBoolean`.
fn vine_copy_random_faces(state: u16, target: u16, rng: &mut u32) -> u16 {
    let mut out = target;
    for (dir, ..) in HORIZONTAL_DIRECTIONS {
        if rand_int(rng, 2) != 0 && vine_has_face(state, dir) {
            if let Some(next) = vine_with_face(out, dir, true) {
                out = next;
            }
        }
    }
    out
}

/// `VineBlock.randomTick` (1.20.1) : règle `doVinesSpread`, tirage 1/4,
/// direction `Direction.getRandom`, puis croissance/copie de faces sur les
/// faces horizontales, vers le haut (support plein ou copie de faces) et vers
/// le bas (`copyRandomFaces`). Les écritures sont des mises à jour d'état
/// dédoublonnées par rapport à l'état lu (une écriture identique est un no-op
/// côté Vanilla `setBlock`).
fn vine_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    if !do_vines_spread() {
        return Vec::new();
    }
    if rand_int(rng, 4) != 0 {
        return Vec::new();
    }
    let direction = JAVA_DIRECTIONS[rand_int(rng, 6) as usize].0;
    let (dx, dy, dz) = direction_vec(direction);
    let mut updates: Vec<BlockUpdate> = Vec::new();
    let mut set_block = |pos_to_set: Pos, next: u16| {
        if view.state_at(pos_to_set) != next {
            updates.push(BlockUpdate {
                pos: pos_to_set,
                state: next,
            });
        }
    };
    let horizontal = dy == 0;
    if horizontal && !vine_has_face(state, direction) {
        if !vine_can_spread(view, pos) {
            return updates;
        }
        let target = offset(pos, dx, dy, dz);
        if view.is_air_at(target) {
            let cw = direction_clockwise(direction);
            let ccw = direction_counter_clockwise(direction);
            let flag = vine_has_face(state, cw);
            let flag1 = vine_has_face(state, ccw);
            let (cwx, _, cwz) = direction_vec(cw);
            let (ccwx, _, ccwz) = direction_vec(ccw);
            let side_cw = offset(target, cwx, 0, cwz);
            let side_ccw = offset(target, ccwx, 0, ccwz);
            let default_vine = default_of("vine");
            if flag && vine_is_acceptable_neighbour(view, side_cw, cw) {
                if let Some(base) = default_vine {
                    if let Some(next) = vine_with_face(base, cw, true) {
                        set_block(target, next);
                    }
                }
            } else if flag1 && vine_is_acceptable_neighbour(view, side_ccw, ccw) {
                if let Some(base) = default_vine {
                    if let Some(next) = vine_with_face(base, ccw, true) {
                        set_block(target, next);
                    }
                }
            } else {
                let opposite = direction_opposite(direction);
                let from_cw = offset(pos, cwx, 0, cwz);
                let from_ccw = offset(pos, ccwx, 0, ccwz);
                if flag
                    && view.is_air_at(side_cw)
                    && vine_is_acceptable_neighbour(view, from_cw, opposite)
                {
                    if let Some(base) = default_vine {
                        if let Some(next) = vine_with_face(base, opposite, true) {
                            set_block(side_cw, next);
                        }
                    }
                } else if flag1
                    && view.is_air_at(side_ccw)
                    && vine_is_acceptable_neighbour(view, from_ccw, opposite)
                {
                    if let Some(base) = default_vine {
                        if let Some(next) = vine_with_face(base, opposite, true) {
                            set_block(side_ccw, next);
                        }
                    }
                } else if rand01(rng) < 0.05
                    && vine_is_acceptable_neighbour(view, above(target), "up")
                {
                    if let Some(base) = default_vine {
                        if let Some(next) = vine_with_face(base, "up", true) {
                            set_block(target, next);
                        }
                    }
                }
            }
        } else if vine_is_acceptable_neighbour(view, target, direction) {
            if let Some(next) = vine_with_face(state, direction, true) {
                set_block(pos, next);
            }
        }
        return updates;
    }
    // Branche verticale (ou face horizontale déjà présente).
    if direction == "up" && pos.1 < view.max_build_height() - 1 {
        if vine_can_support_at_face(view, pos, "up") {
            if let Some(next) = vine_with_face(state, "up", true) {
                set_block(pos, next);
            }
            return updates;
        }
        let above_pos = above(pos);
        if view.is_air_at(above_pos) {
            if !vine_can_spread(view, pos) {
                return updates;
            }
            let mut state3 = state;
            for (dir, ddx, ddz) in HORIZONTAL_DIRECTIONS {
                let clear = rand_int(rng, 2) != 0
                    || !vine_is_acceptable_neighbour(
                        view,
                        offset(above_pos, ddx, 0, ddz),
                        dir,
                    );
                if clear {
                    if let Some(next) = vine_with_face(state3, dir, false) {
                        state3 = next;
                    }
                }
            }
            if vine_has_horizontal_connection(state3) {
                set_block(above_pos, state3);
            }
            return updates;
        }
    }
    if pos.1 > view.min_build_height() {
        let below_pos = below(pos);
        let below_state = view.state_at(below_pos);
        if view.is_air_at(below_pos) || block_is(below_state, "vine") {
            let state1 = if view.is_air_at(below_pos) {
                match default_of("vine") {
                    Some(base) => base,
                    None => return updates,
                }
            } else {
                below_state
            };
            let state2 = vine_copy_random_faces(state, state1, rng);
            if state1 != state2 && vine_has_horizontal_connection(state2) {
                set_block(below_pos, state2);
            }
        }
    }
    updates
}

// ─────────────────────── Buisson à baies sucrées ────────────────────────────

/// `SweetBerryBushBlock.randomTick` : `age < 3`, `nextInt(5) == 0`, lumière
/// brute au-dessus ≥ 9 → `age + 1` (l'ordre des tirages est celui de Java :
/// `nextInt(5)` est consommé avant le test de lumière).
fn sweet_berry_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= 3 {
        return Vec::new();
    }
    if rand_int(rng, 5) != 0 {
        return Vec::new();
    }
    if view.brightness_at(above(pos)) < 9 {
        return Vec::new();
    }
    with_age(state, age + 1)
        .map(|next| vec![BlockUpdate { pos, state: next }])
        .unwrap_or_default()
}

// ─────────────────────────── Lianes lumineuses ──────────────────────────────

/// `CaveVinesBlock` : `GrowingPlantHeadBlock.randomTick` (direction DOWN,
/// `growPerTickProbability = 0.1D`, âge < 25, `canGrowInto` = air) et
/// `getGrowIntoState` qui tire les baies (`nextFloat() < 0.11F`) sur la
/// nouvelle tête. L'ancienne tête devient `cave_vines_plant` en conservant
/// ses propres baies (`updateBodyAfterConvertedFromHead`) : les deux écritures
/// sont produites dans le plan, dans l'ordre tête→corps puis nouvelle tête.
fn cave_vines_plan<V: GrowthView + ?Sized>(
    view: &V,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<BlockUpdate> {
    let Some(age) = age_of(state) else {
        return Vec::new();
    };
    if age >= AGE_25_MAX || (rand01(rng) as f64) >= 0.1 {
        return Vec::new();
    }
    let target = below(pos);
    if !view.is_air_at(target) {
        return Vec::new();
    }
    let new_berries = if rand01(rng) < 0.11 { "true" } else { "false" };
    let old_berries = property(state, "berries").unwrap_or("false");
    let Some(body_base) = default_of("cave_vines_plant") else {
        return Vec::new();
    };
    let Some(body) = crate::world::block::state_with_over(
        body_base,
        &[("berries", old_berries)],
    ) else {
        return Vec::new();
    };
    let age_text = (age + 1).to_string();
    let Some(new_head) = crate::world::block::state_with_over(
        state,
        &[("age", age_text.as_str()), ("berries", new_berries)],
    ) else {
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

/// Vrai si `block` est une liane lumineuse (`cave_vines` tête ou
/// `cave_vines_plant` corps).
pub fn is_cave_vines(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "cave_vines" | "cave_vines_plant"
    )
}

/// `GrowingPlantBlock.canSurvive` pour les lianes lumineuses (pousse vers le
/// bas) : le bloc au-dessus est une liane lumineuse ou sa face inférieure est
/// pleine (`isFaceSturdy(level, above, DOWN)`).
pub fn cave_vines_can_survive(world: &World, pos: Pos, state: u16) -> bool {
    let _ = state;
    let above_pos = above(pos);
    let above_state = world.get_state_world(above_pos.0, above_pos.1, above_pos.2);
    let above_block = block_of_state(above_state);
    if is_cave_vines(above_block) {
        return true;
    }
    crate::world::block_model::is_face_full(
        crate::physics::collision::block_collision_boxes_for_state(above_state),
        crate::world::chunk::Face::Down,
    )
}

/// `GrowingPlantBodyBlock.updateShape` / `updateHeadAfterConvertedFromBody`
/// pour `cave_vines_plant` : si le bloc du dessous n'est plus une liane
/// lumineuse, le corps devient une tête `cave_vines` (âge tiré
/// `nextInt(25)`, baies conservées) ; sinon support perdu → tick planifié 1.
pub fn cave_vines_neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name != "cave_vines" && name != "cave_vines_plant" {
        return dirty;
    }
    if name == "cave_vines" {
        // `GrowingPlantHeadBlock.updateShape` : une tête avec une liane en
        // dessous devient le corps (`getBodyBlock().defaultBlockState()` avec
        // les baies de la tête).
        let below_state = world.get_state_world(pos.0, pos.1 - 1, pos.2);
        let below_block = block_of_state(below_state);
        if is_cave_vines(below_block) {
            let berries = property(state, "berries").unwrap_or("false");
            if let Some(body_base) = default_of("cave_vines_plant") {
                if let Some(body) = crate::world::block::state_with_over(
                    body_base,
                    &[("berries", berries)],
                ) {
                    edit_world(world, pos, body, &mut dirty);
                }
            }
        }
    } else {
        // Corps : si le dessous n'est ni tête ni corps → redevient tête
        // (`updateHeadAfterConvertedFromBody`, âge `nextInt(25)`). Le corps
        // doit encore être soutenu (une liane sans support au-dessus est
        // simplement détruite par son tick planifié, et une pose isolée n'est
        // pas convertie par un simple updateShape de voisinage).
        let below_state = world.get_state_world(pos.0, pos.1 - 1, pos.2);
        let below_block = block_of_state(below_state);
        let supported = cave_vines_can_survive(world, pos, state);
        if supported && !is_cave_vines(below_block) {
            let mut rng = world.random_tick_rng;
            let age = rand_int(&mut rng, 25);
            world.random_tick_rng = rng;
            let age_text = age.to_string();
            let berries = property(state, "berries").unwrap_or("false");
            if let Some(head_base) = default_of("cave_vines") {
                if let Some(head) = crate::world::block::state_with_over(
                    head_base,
                    &[("age", age_text.as_str()), ("berries", berries)],
                ) {
                    edit_world(world, pos, head, &mut dirty);
                }
            }
        }
    }
    if !cave_vines_can_survive(world, pos, state) {
        let block_id = block_of_state(state);
        world.schedule_block_tick(pos, block_id, 1, crate::world::tick::TickPriority::Normal);
    }
    dirty
}

/// Tick planifié d'une liane lumineuse (`GrowingPlantBlock.tick` : détruite si
/// elle ne peut plus survivre ; les drops ne sont pas générés ici, comme les
/// autres hooks `updateShape` du moteur).
pub fn cave_vines_scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if is_cave_vines(block_of_state(state)) && !cave_vines_can_survive(world, pos, state) {
        edit_world(world, pos, crate::world::chunk::BLOCK_AIR, &mut dirty);
    }
    dirty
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

    fn can_survive_for_test(view: &TestView, pos: Pos, state: u16) -> bool {
        match crate::minecraft_data::block_name(block_of_state(state)) {
            "bamboo" | "bamboo_sapling" => tags::is_in_tag(
                "minecraft:bamboo_plantable_on",
                view.block_at(below(pos)),
            ),
            _ => true,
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

    /// `BambooStalkBlock.growBamboo` : quand le bloc du dessous est un bambou
    /// déjà feuillé (`leaves != none`) et que celui à −2 est aussi du bambou,
    /// la pousse dégrade les feuilles : dessous → `small`, −2 → `none`, puis
    /// pose la nouvelle pousse `leaves=large` (et `age=1` puisque −2 est du
    /// bambou). L'ordre des écritures reproduit les `setBlock` Java.
    #[test]
    fn bambou_pousse_retrograde_les_feuilles_des_deux_blocs_dessous() {
        data();
        let mut view = TestView::new();
        view.set_block((0, 63, 0), "dirt");
        let b = id("bamboo");
        let low = state_with(
            b,
            &[("age", "1"), ("leaves", "small"), ("stage", "1")],
        )
        .unwrap();
        let mid = state_with(
            b,
            &[("age", "1"), ("leaves", "large"), ("stage", "1")],
        )
        .unwrap();
        let top = state_with(
            b,
            &[("age", "1"), ("leaves", "none"), ("stage", "0")],
        )
        .unwrap();
        view.set_state((0, 64, 0), low);
        view.set_state((0, 65, 0), mid);
        view.set_state((0, 66, 0), top);
        let plan = plan_eventually(&view, (0, 66, 0), top, 200);
        assert_eq!(plan.len(), 3, "dessous + −2 + nouvelle pousse");
        assert_eq!(plan[0].pos, (0, 65, 0));
        assert_eq!(property(plan[0].state, "leaves"), Some("small"));
        assert_eq!(property(plan[0].state, "age"), Some("1"), "champs conservés");
        assert_eq!(property(plan[0].state, "stage"), Some("1"));
        assert_eq!(plan[1].pos, (0, 64, 0));
        assert_eq!(property(plan[1].state, "leaves"), Some("none"));
        assert_eq!(property(plan[1].state, "age"), Some("1"));
        assert_eq!(property(plan[1].state, "stage"), Some("1"));
        assert_eq!(plan[2].pos, (0, 67, 0));
        assert_eq!(property(plan[2].state, "leaves"), Some("large"));
        assert_eq!(property(plan[2].state, "age"), Some("1"));
        assert_eq!(property(plan[2].state, "stage"), Some("0"));

        // Dessous sans feuilles : simple pousse `small`, aucune écriture aux
        // blocs inférieurs.
        view.set_state((0, 65, 0), top);
        let plan = plan_eventually(&view, (0, 66, 0), top, 200);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].pos, (0, 67, 0));
        assert_eq!(property(plan[0].state, "leaves"), Some("small"));
    }

    /// `BambooSaplingBlock.randomTick` : 1/3, air au-dessus et lumière ≥ 9 →
    /// `bamboo[leaves=small]` au-dessus, la pousse restant en place (la
    /// conversion en `bamboo` est faite par `updateShape`, testée dans
    /// `shape_update`).
    #[test]
    fn pousse_de_bambou_conditions_et_pousse_au_dessus() {
        data();
        let mut view = TestView::new();
        view.set_block((0, 63, 0), "dirt");
        let sapling = view.set_block((0, 64, 0), "bamboo_sapling");
        let plan = plan_eventually(&view, (0, 64, 0), sapling, 200);
        assert_eq!(plan.len(), 1, "une pousse de bambou");
        assert_eq!(plan[0].pos, (0, 65, 0));
        let grown = plan[0].state;
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(grown)),
            "bamboo"
        );
        assert_eq!(property(grown, "leaves"), Some("small"));
        assert_eq!(property(grown, "age"), Some("0"));
        assert_eq!(property(grown, "stage"), Some("0"));

        // Lumière < 9 : rien, même après de nombreux essais.
        view.brightness = 8;
        for _ in 0..100 {
            assert!(random_tick_plan(&view, (0, 64, 0), sapling, &mut 7).is_empty());
        }
        // Case au-dessus occupée : rien.
        view.brightness = 15;
        view.set_block((0, 65, 0), "stone");
        for _ in 0..100 {
            assert!(random_tick_plan(&view, (0, 64, 0), sapling, &mut 8).is_empty());
        }
        // Mauvais support : `can_survive` faux (l'updateShape de voisinage
        // retire la pousse ; `randomTick` Java ne revérifie pas le support).
        view.air((0, 65, 0));
        view.set_block((0, 63, 0), "stone");
        assert!(!can_survive_for_test(&view, (0, 64, 0), sapling));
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
    /// `VineBlock.randomTick` : la règle `doVinesSpread=false` bloque tout
    /// (sans consommer le RNG), le tirage 1/4 et la direction sont ceux de
    /// Vanilla ; une face absente s'ajoute sur un support voisin acceptable.
    #[test]
    fn vigne_regle_direction_et_face_sur_support() {
        data();
        let vine = state("vine");
        let stone = state("stone");
        let mut view = TestView::new();
        // Vigne sur un mur au nord (face sud absente) : direction tirée = sud
        // -> la face sud de la vigne s'ajoute (VineBlock.randomTick, branche
        // `blockstate4` non air + `isAcceptableNeighbour`).
        view.set_state((0, 64, 0), vine);
        view.set_state((0, 64, 1), stone);
        let mut rng = 1u32;
        let mut added = None;
        for seed in 1..5000u32 {
            rng = seed;
            let plan = random_tick_plan(&view, (0, 64, 0), vine, &mut rng);
            if plan.iter().any(|u| {
                u.pos == (0, 64, 0) && property(u.state, "south") == Some("true")
            }) {
                added = Some(plan);
                break;
            }
        }
        let plan = added.expect("une graine doit tirer sud sur 1/4×1/6");
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].pos, (0, 64, 0));
        apply(&mut view, &plan);

        // Règle `doVinesSpread=false` : aucun plan, même sur un tirage gagnant.
        let mut rule_view = TestView::new();
        rule_view.set_state((0, 64, 0), vine);
        rule_view.set_state((0, 64, 1), stone);
        let mut found_seed = None;
        for seed in 1..5000u32 {
            let mut r = seed;
            let plan = random_tick_plan(&rule_view, (0, 64, 0), vine, &mut r);
            if !plan.is_empty() {
                found_seed = Some(seed);
                break;
            }
        }
        let seed = found_seed.expect("tirage gagnant");
        set_do_vines_spread(false);
        let mut saved_rng = seed;
        let before = saved_rng;
        assert!(random_tick_plan(&rule_view, (0, 64, 0), vine, &mut saved_rng).is_empty());
        assert_eq!(saved_rng, before, "règle désactivée : aucun tirage");
        set_do_vines_spread(true);
    }

    /// Croissance sur une face horizontale : la nouvelle vigne prend la face
    /// de la direction perpendiculaire (`Plane.HORIZONTAL` : NORTH, EAST,
    /// SOUTH, WEST) et le côté adjacent acceptable.
    #[test]
    fn vigne_pousse_sur_face_et_attache_horizontale() {
        data();
        let stone = state("stone");
        let base = state_with_over(
            state("vine"),
            &[("east", "true")],
        )
        .unwrap();
        // Direction tirée = nord : cible (0,64,-1) vide, côté est de la cible
        // (1,64,-1) plein -> nouvelle vigne `east=true`.
        let mut view = TestView::new();
        view.set_state((0, 64, 0), base);
        view.set_state((1, 64, -1), stone);
        let mut plan_found = None;
        for seed in 1..10000u32 {
            let mut rng = seed;
            let plan = random_tick_plan(&view, (0, 64, 0), base, &mut rng);
            if plan
                .iter()
                .any(|u| u.pos == (0, 64, -1) && property(u.state, "east") == Some("true"))
            {
                plan_found = Some(plan);
                break;
            }
        }
        let plan = plan_found.expect("tirage nord + flag east");
        assert_eq!(plan.len(), 1);
        let new_state = plan[0].state;
        assert_eq!(property(new_state, "east"), Some("true"));
        assert_eq!(property(new_state, "north"), Some("false"));
        assert_eq!(property(new_state, "up"), Some("false"));
        apply(&mut view, &plan);
    }

    /// Croissance vers le haut : support plein au-dessus → `up=true` ; sinon
    /// `pos.above()` air reçoit une copie filtrée des faces (`nextBoolean`).
    #[test]
    fn vigne_pousse_vers_le_haut_support_et_copie_de_faces() {
        data();
        let stone = state("stone");
        let base = state("vine");
        // Support au-dessus : direction up -> up=true sur la vigne.
        let mut support = TestView::new();
        support.set_state((0, 64, 0), base);
        support.set_state((0, 65, 0), stone);
        let mut found = None;
        for seed in 1..10000u32 {
            let mut rng = seed;
            let plan = random_tick_plan(&support, (0, 64, 0), base, &mut rng);
            if plan
                .iter()
                .any(|u| u.pos == (0, 64, 0) && property(u.state, "up") == Some("true"))
            {
                found = Some(plan);
                break;
            }
        }
        let plan = found.expect("tirage up");
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].pos, (0, 64, 0));
        assert_eq!(property(plan[0].state, "up"), Some("true"));

        // Sans support : `up` -> pose au-dessus d'une copie de faces filtrée.
        let mut north = TestView::new();
        let base_north =
            state_with_over(base, &[("north", "true")]).unwrap();
        north.set_state((0, 64, 0), base_north);
        // Support plein au nord de la case au-dessus (`pos.above() + north`) :
        // la face nord peut être conservée par `copyRandomFaces`-like filtre.
        north.set_state((0, 65, -1), stone);
        let mut grown = None;
        for seed in 1..20000u32 {
            let mut rng = seed;
            let plan = random_tick_plan(&north, (0, 64, 0), base_north, &mut rng);
            if let Some(update) = plan.iter().find(|u| u.pos == (0, 65, 0)) {
                if property(update.state, "north") == Some("true") {
                    grown = Some(update.state);
                    break;
                }
            }
        }
        let state_above = grown.expect("tirage up + nextBoolean nord conservé");
        assert_eq!(property(state_above, "north"), Some("true"));
        assert_eq!(property(state_above, "up"), Some("false"));
    }

    /// Descente : `copyRandomFaces` copie les faces horizontales de la vigne
    /// vers la case du dessous (air ou vigne), jamais sans connexion.
    #[test]
    fn vigne_descend_par_copie_de_faces() {
        data();
        let base = state_with_over(
            state("vine"),
            &[("north", "true"), ("east", "true")],
        )
        .unwrap();
        let mut view = TestView::new();
        view.set_state((0, 64, 0), base);
        let mut found = None;
        for seed in 1..20000u32 {
            let mut rng = seed;
            let plan = random_tick_plan(&view, (0, 64, 0), base, &mut rng);
            if let Some(u) = plan.iter().find(|u| u.pos == (0, 63, 0)) {
                found = Some(u.state);
                break;
            }
        }
        let below = found.expect("tirage vers le bas avec copie de faces");
        assert!(
            property(below, "north") == Some("true")
                || property(below, "east") == Some("true"),
            "au moins une face copiée"
        );
        assert_eq!(property(below, "up"), Some("false"));
    }

    /// `canSpread` : le cube 9×3×9 compte les vignes (position incluse) et
    /// refuse à partir de 5 vignes.
    #[test]
    fn vigne_can_spread_limite_a_quatre_vignes_dans_le_cube() {
        data();
        let vine = state("vine");
        let mut view = TestView::new();
        view.set_state((0, 64, 0), vine);
        assert!(vine_can_spread(&view, (0, 64, 0)));
        for (i, (dx, dy, dz)) in [
            (4, 0, 4),
            (-4, 0, -4),
            (0, 1, 0),
            (4, -1, -4),
        ]
        .into_iter()
        .enumerate()
        {
            view.set_state((dx, 64 + dy, dz), vine);
            if i < 3 {
                assert!(vine_can_spread(&view, (0, 64, 0)), "moins de 5 vignes");
            }
        }
        assert!(
            !vine_can_spread(&view, (0, 64, 0)),
            "5e vigne dans le cube (position incluse) : refus"
        );
    }


    /// `SweetBerryBushBlock.randomTick` et `CaveVinesBlock.randomTick` :
    /// buisson âge 0..2 (tirage 1/5, lumière ≥ 9 au-dessus), liane lumineuse
    /// (`nextDouble() < 0.1`, tête `cave_vines` → tige `cave_vines_plant` +
    /// nouvelle tête âge+1 et baies `< 0.11`).
    #[test]
    fn buisson_a_baies_et_liane_lumineuse_croissance() {
        data();
        let mut view = TestView::new();
        let bush = view.set_block((4, 64, 4), "sweet_berry_bush");
        let plan = plan_eventually(&view, (4, 64, 4), bush, 64);
        assert_eq!(plan.len(), 1, "buisson : +1 d'âge");
        assert_eq!(property(plan[0].state, "age"), Some("1"));
        // Saturation à 3 et lumière < 9 (aucun plan).
        let mature = crate::world::block::state_with(id("sweet_berry_bush"), &[("age", "3")])
            .unwrap();
        assert!(random_tick_plan(&view, (4, 64, 4), mature, &mut 1).is_empty());
        let mut dark = TestView::new();
        dark.brightness = 8;
        let b0 = dark.set_block((4, 64, 4), "sweet_berry_bush");
        for seed in 1..200u32 {
            assert!(random_tick_plan(&dark, (4, 64, 4), b0, &mut { seed }).is_empty());
        }

        // Liane lumineuse : tête sur un plafond plein, air en dessous.
        let mut vines = TestView::new();
        vines.set_block((0, 65, 0), "stone");
        let head = vines.set_block((0, 64, 0), "cave_vines");
        let plan = plan_eventually(&vines, (0, 64, 0), head, 200);
        assert_eq!(plan.len(), 2, "ancienne tête + nouvelle tête");
        let body = plan
            .iter()
            .find(|u| u.pos == (0, 64, 0))
            .expect("tête convertie en corps");
        assert_eq!(block_of_state(body.state), id("cave_vines_plant"));
        assert_eq!(property(body.state, "berries"), Some("false"));
        let new_head = plan
            .iter()
            .find(|u| u.pos == (0, 63, 0))
            .expect("nouvelle tête en dessous");
        assert_eq!(block_of_state(new_head.state), id("cave_vines"));
        assert_eq!(property(new_head.state, "age"), Some("1"));
        // Âge 25 : plus de croissance.
        let old = crate::world::block::state_with(
            id("cave_vines"),
            &[("age", "25"), ("berries", "true")],
        )
        .unwrap();
        assert!(random_tick_plan(&vines, (0, 64, 0), old, &mut 7).is_empty());
    }

    /// Support des lianes lumineuses : `cave_vines_can_survive` et conversion
    /// tête ↔ corps dans `cave_vines_neighbor_update` / tick planifié.
    #[test]
    fn liane_lumineuse_support_et_conversion() {
        data();
        let mut w = World::with_seed(3);
        w.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(Chunk::new(0, 0))),
        );
        let stone = default_state(id("stone"));
        let head_state = default_state(id("cave_vines"));
        w.set_state_world_no_update(2, 10, 2, stone);
        w.set_state_world_no_update(2, 9, 2, head_state);
        assert!(cave_vines_can_survive(&w, (2, 9, 2), head_state));
        // Une tête avec un corps en dessous devient le corps (baies copiées).
        let berry = state_with(id("cave_vines"), &[("berries", "true"), ("age", "4")]).unwrap();
        w.set_state_world_no_update(2, 9, 2, berry);
        w.set_state_world_no_update(2, 8, 2, head_state);
        let _ = cave_vines_neighbor_update(&mut w, (2, 9, 2));
        let converted = w.get_state_world(2, 9, 2);
        assert_eq!(block_of_state(converted), id("cave_vines_plant"));
        assert_eq!(property(converted, "berries"), Some("true"));
        // Support retiré (plafond en air) : tick planifié puis destruction.
        w.set_state_world_no_update(2, 10, 2, 0);
        let _ = cave_vines_neighbor_update(&mut w, (2, 9, 2));
        assert!(!w.ticks.is_empty(), "tick planifié");
        let _ = cave_vines_scheduled_tick(&mut w, (2, 9, 2));
        assert_eq!(w.get_state_world(2, 9, 2), 0, "liane détruite");
    }
    #[test]
    fn support_differe_des_plantes_hautes() {
        data();
        // Canne à sucre sans eau/sable : tick planifié puis destruction.
        let mut w = World::with_seed(8);
        w.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(Chunk::new(0, 0))),
        );
        let cane = state("sugar_cane");
        w.set_state_world_no_update(8, 300, 8, cane);
        assert!(!can_survive(&w, (8, 300, 8), cane));
        neighbor_update(&mut w, (8, 300, 8));
        assert_eq!(w.ticks.len(), 1, "tick de support à 1 tick");
        let dirty = scheduled_tick(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert!(is_air_state(w.get_state_world(8, 300, 8)));
        assert_eq!(
            w.pending_piston_drops.last().copied(),
            Some(((8, 300, 8), cane)),
            "canne à sucre arrachée : butin mis en file"
        );
        // Cactus sur sable : survit ; sans support : détruit avec butin.
        let cactus = state("cactus");
        let sand = id("sand");
        w.set_state_world_no_update(8, 299, 8, default_state(sand));
        w.set_state_world_no_update(8, 300, 8, cactus);
        assert!(can_survive(&w, (8, 300, 8), cactus));
        w.set_state_world_no_update(8, 299, 8, BLOCK_STONE);
        neighbor_update(&mut w, (8, 300, 8));
        let _ = scheduled_tick(&mut w, (8, 300, 8));
        assert!(is_air_state(w.get_state_world(8, 300, 8)));
        assert_eq!(
            w.pending_piston_drops.last().copied(),
            Some(((8, 300, 8), cactus)),
            "cactus arraché : butin mis en file"
        );
        // Bambou : support perdu → tick ; voisin au-dessus d'âge supérieur →
        // cycle de `AGE` (0 → 1).
        let bamboo = state("bamboo");
        w.set_state_world_no_update(8, 298, 8, default_state(id("dirt")));
        w.set_state_world_no_update(8, 299, 8, bamboo);
        w.set_state_world_no_update(8, 300, 8, bamboo);
        w.set_state_world_no_update(
            8,
            300,
            8,
            state_with(id("bamboo"), &[("age", "1")]).unwrap(),
        );
        let _ = neighbor_update(&mut w, (8, 299, 8));
        assert_eq!(
            property(w.get_state_world(8, 299, 8), "age"),
            Some("1"),
            "bambou : age cyclé"
        );
        w.set_state_world_no_update(8, 298, 8, BLOCK_STONE);
        neighbor_update(&mut w, (8, 299, 8));
        let bamboo_state = w.get_state_world(8, 299, 8);
        let _ = scheduled_tick(&mut w, (8, 299, 8));
        assert!(is_air_state(w.get_state_world(8, 299, 8)));
        assert_eq!(
            w.pending_piston_drops.last().copied(),
            Some(((8, 299, 8), bamboo_state)),
            "bambou arraché : butin mis en file"
        );
    }

}
