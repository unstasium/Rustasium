// world/fluid - Fluides Vanilla : états, constantes et helpers (1.20.1).
//
// Le chunk stocke des **états** : `water[level=0..15]` et `lava[level=0..15]`.
// Encodage Vanilla (`LiquidBlock.getFluidState` / `FlowingFluid.getLegacyLevel`) :
//   - `level == 0`    → source (amount 8, plein) ;
//   - `level == 1..7` → fluide qui coule (amount = 8 - level) ;
//   - `level >= 8`    → fluide en chute (`falling`, amount 8) ;
//   - `level 9..15`   → inutilisés (traités comme `falling`).
//
// Les données Prismarine n'exposent pas de propriété `falling` : elle est
// encodée dans `level >= 8`, exactement comme `getLegacyLevel` de Vanilla.
//
// La simulation (`FlowingFluid.spread`/`getSpread`, source infinie, mélange
// eau/lave, ticks planifiés) est dans [`sim`]. Ce module ne contient que les
// helpers d'état purs, partagés par la simulation, le mesher et la physique.
//
// API (câblage par la boucle de jeu) :
//   - `World::tick()` : **point d'entrée unique** du tick de monde (phases
//     Vanilla : ticks planifiés → neighbor updates → random ticks → fluides →
//     redstone) — c'est lui qui sert les ticks de fluides ;
//   - `World::tick_fluids()` : wrapper de compatibilité (un pas d'horloge puis
//     les ticks de fluides échus), renvoie les chunks touchés (à re-mailler) ;
//   - `World::on_neighbor_changed(pos)` : notification d'une édition de bloc
//     (appelée par la file de neighbor updates alimentée par
//     `World::set_state_world`) ;
//   - `World::schedule_fluid_tick(pos, kind, delay)` : planification manuelle
//     dans la **file unifiée** (`world::tick::TickScheduler`, `TickKind::Fluid`) ;
//   - helpers d'état : [`fluid_of_state`], [`state_level`], [`state_amount`],
//     [`state_is_source`], [`state_is_falling`], [`fluid_own_height`]…
//
// Waterlogging (`SimpleWaterloggedBlock`, 1.20.1) :
//   - un état `waterlogged=true` expose une **source d'eau** Vanilla
//     (`BlockBehaviour.getFluidState` des blocs waterloggables renvoie
//     `Fluids.WATER.getSource(false)`), cf.
//     [`is_waterlogged`]/[`fluid_of_state_or_waterlogged`] ;
//   - cette source participe à la propagation (`FlowingFluid.spread`), compte
//     comme source voisine, et est rendue par `mesher::fluid` à la hauteur
//     `getHeight` (8/9) sans les faces couvertes par le bloc hôte ;
//   - `waterlogged=false` (retrait par [`crate::world::block::waterlog`]) ou le
//     remplacement/casse du bloc hôte retire l'eau (l'état n'en porte plus).
//
// Limites documentées :
//   - le mesher lit les snapshots de bordures **par état**
//     (`NeighborBorders::*_state`, par niveau de fluide/waterlogged) ;
//     la simulation interne reste dans le chunk courant ;
//   - `getFlow` est porté ([`flow::get_flow`]) et partagé par la poussée des
//     entités (`physics::fluid`) et les UV animées du mesher ; les particules
//     `animateTick` (lave/eau) et `shouldRenderBackwardUpFace` restent hors
//     périmètre.

pub mod flow;
pub mod sim;

pub use flow::{fluid_height, get_flow};

use crate::world::block::{block_of_state, property, state_with};
use crate::world::chunk::{BLOCK_LAVA, BLOCK_WATER};
use std::sync::OnceLock;

/// Hauteur de la surface d'une source / d'un fluide en chute
/// (`FlowingFluid.getOwnHeight` = `amount / 9` = 8/9 pour une source).
pub const SOURCE_HEIGHT: f32 = 8.0 / 9.0;

/// Hauteur Vanilla maximale d'un fluide (`LiquidBlockRenderer.MAX_FLUID_HEIGHT`).
pub const MAX_FLUID_HEIGHT: f32 = 8.0 / 9.0;

/// Seuil `LavaFluid.MIN_LEVEL_CUTOFF` : une lave dont la hauteur est ≥ 0.4444
/// peut être remplacée par de l'eau qui s'y écoule.
pub const LAVA_MIN_LEVEL_CUTOFF: f32 = 0.444_444_45;

/// Type de fluide simulé (`Fluids.WATER`/`Fluids.LAVA`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FluidKind {
    Water,
    Lava,
}

impl FluidKind {
    /// Fluide d'un **bloc** (`water`/`lava`), `None` sinon.
    ///
    /// Comparaison d'ID de bloc : correcte avec ou sans registre d'états
    /// (sans données, un état est son ID de bloc).
    pub fn of_block(block: u16) -> Option<Self> {
        if block == BLOCK_WATER {
            Some(FluidKind::Water)
        } else if block == BLOCK_LAVA {
            Some(FluidKind::Lava)
        } else {
            None
        }
    }

    /// Fluide d'un **état** de bloc (`None` pour l'air et les blocs normaux).
    pub fn of_state(state: u16) -> Option<Self> {
        Self::of_block(block_of_state(state))
    }

    /// ID du bloc porteur (`water`/`lava`).
    pub fn block(self) -> u16 {
        match self {
            FluidKind::Water => BLOCK_WATER,
            FluidKind::Lava => BLOCK_LAVA,
        }
    }

    /// Nom technique Prismarine.
    pub fn name(self) -> &'static str {
        match self {
            FluidKind::Water => "water",
            FluidKind::Lava => "lava",
        }
    }

    /// Décroissance par distance (`getDropOff`) : eau 1, lave 2.
    pub fn drop_off(self) -> u8 {
        match self {
            FluidKind::Water => 1,
            FluidKind::Lava => 2,
        }
    }

    /// `getDropOff` dans une dimension **ultra-chaude** (Nether) : lave 1,
    /// eau 1 (`LavaFluid.getDropOff` : `ultraWarm() ? 1 : 2`).
    pub fn drop_off_in(self, ultra_warm: bool) -> u8 {
        if ultra_warm {
            1
        } else {
            self.drop_off()
        }
    }

    /// Délai de tick planifié (`getTickDelay`) : eau 5, lave 30.
    pub fn tick_delay(self) -> u32 {
        match self {
            FluidKind::Water => 5,
            FluidKind::Lava => 30,
        }
    }

    /// `getTickDelay` dans une dimension **ultra-chaude** (Nether) : lave 10,
    /// eau 5 (`LavaFluid.getTickDelay` : `ultraWarm() ? 10 : 30`).
    pub fn tick_delay_in(self, ultra_warm: bool) -> u32 {
        match (self, ultra_warm) {
            (FluidKind::Lava, true) => 10,
            _ => self.tick_delay(),
        }
    }

    /// Distance de recherche de pente (`getSlopeFindDistance`) : eau 4, lave 2.
    pub fn slope_find_distance(self) -> i32 {
        match self {
            FluidKind::Water => 4,
            FluidKind::Lava => 2,
        }
    }

    /// `getSlopeFindDistance` dans une dimension **ultra-chaude** (Nether) :
    /// lave 4 (`LavaFluid.getSlopeFindDistance` : `ultraWarm() ? 4 : 2`).
    pub fn slope_find_distance_in(self, ultra_warm: bool) -> i32 {
        match (self, ultra_warm) {
            (FluidKind::Lava, true) => 4,
            _ => self.slope_find_distance(),
        }
    }

    /// Conversion en source (`canConvertToSource`) : valeurs **par défaut**
    /// des règles de jeu Vanilla — eau oui (`waterSourceConversion=true`),
    /// lave non (`lavaSourceConversion=false`). La simulation lit les règles
    /// effectives du monde via [`FluidKind::can_convert_to_source_with`].
    pub fn can_convert_to_source(self) -> bool {
        self.can_convert_to_source_with(true, false)
    }

    /// `WaterFluid.canConvertToSource` / `LavaFluid.canConvertToSource` selon
    /// les règles de jeu `waterSourceConversion` et `lavaSourceConversion`.
    pub fn can_convert_to_source_with(self, water: bool, lava: bool) -> bool {
        match self {
            FluidKind::Water => water,
            FluidKind::Lava => lava,
        }
    }

    /// L'état est-il un état de ce fluide ?
    pub fn matches_state(self, state: u16) -> bool {
        fluid_of_state(state) == Some(self)
    }
}

// ─────────────── Cache dense par état (fluide + waterlogged) ───────────────
//
// Le mesher (balayage de chaque section 16³, deux passes fluide/modèle), la
// physique et la simulation interrogent `fluid_of_state_or_waterlogged` /
// `is_waterlogged` des dizaines de milliers de fois par chunk : sans cache,
// chaque état non liquide relisait `state_properties` et comparait des
// chaînes (`"waterlogged"`, `"true"`). Cette table d'un octet par état
// (≤ 32 Kio pour ~24 000 états) est construite une seule fois après
// l'installation du registre ; sans données, on retombe sur le calcul direct.

/// 0 = aucun, 1 = eau (`water`), 2 = lave (`lava`).
const FLUID_MASK: u8 = 0b11;
/// `BlockStateProperties.WATERLOGGED` vaut `true`.
const FLAG_WATERLOGGED: u8 = 1 << 2;
/// L'état possède une propriété `waterlogged` (quelle que soit sa valeur).
const FLAG_HAS_WATERLOGGED: u8 = 1 << 3;
/// Bloc `LiquidBlockContainer` dont `getFluidState()` renvoie toujours une
/// source d'eau (`kelp`, `kelp_plant`, `seagrass`, `tall_seagrass`,
/// `bubble_column` — sans propriété `waterlogged`).
const FLAG_WATER_CONTAINER: u8 = 1 << 4;

/// Blocs `LiquidBlockContainer` Vanilla 1.20.1 dont `getFluidState` renvoie
/// inconditionnellement `Fluids.WATER.getSource(false)` :
/// `KelpBlock`, `KelpPlantBlock`, `SeagrassBlock`, `TallSeagrassBlock`,
/// `BubbleColumnBlock` (`canPlaceLiquid` = false). Le bloc reste rendu par
/// sa couche `ItemBlockRenderTypes` (cutout pour les plantes), tandis que
/// l'eau de la case est rendue par `LiquidBlockRenderer` et compte comme
/// fluide pour les voisins, la nage/le souffle et la simulation.
pub fn is_water_source_container_block(block: u16) -> bool {
    if crate::minecraft_data::block_count() == 0 {
        return false;
    }
    matches!(
        crate::minecraft_data::block_name(block),
        "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column"
    )
}

static STATE_FLUID_FLAGS: OnceLock<Vec<u8>> = OnceLock::new();

#[inline]
fn state_fluid_flags() -> Option<&'static [u8]> {
    if let Some(table) = STATE_FLUID_FLAGS.get() {
        return Some(table.as_slice());
    }
    let count = crate::world::block::state_count();
    if count == 0 {
        return None;
    }
    let table = STATE_FLUID_FLAGS.get_or_init(|| {
        (0..count)
            .map(|state| {
                let s = state as u16;
                let block = block_of_state(s);
                let mut flags = if block == BLOCK_WATER {
                    1
                } else if block == BLOCK_LAVA {
                    2
                } else {
                    0
                };
                match property(s, "waterlogged") {
                    Some("true") => flags |= FLAG_WATERLOGGED | FLAG_HAS_WATERLOGGED,
                    Some(_) => flags |= FLAG_HAS_WATERLOGGED,
                    None => {}
                }
                if is_water_source_container_block(block) {
                    flags |= FLAG_WATER_CONTAINER;
                }
                flags
            })
            .collect()
    });
    if table.len() == count {
        Some(table.as_slice())
    } else {
        None
    }
}

#[inline]
fn fluid_kind_of_flags(flags: u8) -> Option<FluidKind> {
    match flags & FLUID_MASK {
        1 => Some(FluidKind::Water),
        2 => Some(FluidKind::Lava),
        _ if flags & (FLAG_WATERLOGGED | FLAG_WATER_CONTAINER) != 0 => {
            Some(FluidKind::Water)
        }
        _ => None,
    }
}

/// Fluide d'un état (`FluidState.getType`), `None` pour un état non fluide.
///
/// Un bloc **waterloggé** n'est pas un bloc liquide : c'est
/// [`fluid_of_state_or_waterlogged`] qui expose sa source d'eau.
pub fn fluid_of_state(state: u16) -> Option<FluidKind> {
    if let Some(&flags) = state_fluid_flags().and_then(|t| t.get(state as usize)) {
        return match flags & FLUID_MASK {
            1 => Some(FluidKind::Water),
            2 => Some(FluidKind::Lava),
            _ => None,
        };
    }
    FluidKind::of_state(state)
}

/// `BlockStateProperties.WATERLOGGED` : l'état porte `waterlogged=true`
/// (`SimpleWaterloggedBlock`).
pub fn is_waterlogged(state: u16) -> bool {
    if let Some(&flags) = state_fluid_flags().and_then(|t| t.get(state as usize)) {
        return flags & FLAG_WATERLOGGED != 0;
    }
    property(state, "waterlogged") == Some("true")
}

/// Vrai si l'état est un `SimpleWaterloggedBlock` (la propriété
/// `waterlogged` existe, quelle que soit sa valeur).
pub fn has_waterlogged_property(state: u16) -> bool {
    if let Some(&flags) = state_fluid_flags().and_then(|t| t.get(state as usize)) {
        return flags & FLAG_HAS_WATERLOGGED != 0;
    }
    property(state, "waterlogged").is_some()
}

/// `FluidState.getType` en tenant compte du waterlogging et des
/// `LiquidBlockContainer` à eau permanente : un état `waterlogged=true` ou
/// une plante/colonne d'eau (`kelp`, `seagrass`…) expose une **source d'eau**
/// (`Fluids.WATER`, cf. `TrapDoorBlock.getFluidState`/`KelpBlock.getFluidState`).
pub fn fluid_of_state_or_waterlogged(state: u16) -> Option<FluidKind> {
    if let Some(&flags) = state_fluid_flags().and_then(|t| t.get(state as usize)) {
        return fluid_kind_of_flags(flags);
    }
    match fluid_of_state(state) {
        Some(kind) => Some(kind),
        None if is_waterlogged(state) || is_water_source_container(state) => Some(FluidKind::Water),
        None => None,
    }
}

/// Vrai si l'état est un `LiquidBlockContainer` à eau permanente
/// (`FLAG_WATER_CONTAINER`).
pub fn is_water_source_container(state: u16) -> bool {
    if let Some(&flags) = state_fluid_flags().and_then(|t| t.get(state as usize)) {
        return flags & FLAG_WATER_CONTAINER != 0;
    }
    is_water_source_container_block(block_of_state(state))
}

/// Vrai si l'état est de l'eau (fluide `water` ou bloc `waterlogged=true`).
/// Équivalent pratique de `FluidState.is(Fluids.WATER)` / `Entity.isInWater`.
pub fn is_water_state(state: u16) -> bool {
    fluid_of_state_or_waterlogged(state) == Some(FluidKind::Water)
}

/// Hauteur **propre** de la surface d'eau d'un état, waterlogging et
/// `LiquidBlockContainer` à eau compris : ces états sont des sources
/// (`getOwnHeight` = 8/9).
pub fn fluid_own_height_or_waterlogged(state: u16) -> f32 {
    if is_waterlogged(state) || is_water_source_container(state) {
        SOURCE_HEIGHT
    } else {
        fluid_own_height(state)
    }
}

/// Vrai si le bloc est un **bloc liquide** (`water`/`lava`, Vanilla `LiquidBlock`).
pub fn is_liquid_state(state: u16) -> bool {
    fluid_of_state(state).is_some()
}

/// Table dense `état → level` (un octet par état) : `state_level` est appelé
/// pour chaque voxel fluide par la simulation, le mesher et la physique ; sans
/// cache il relisait `property(state, "level")` puis analysait la chaîne
/// (`parse::<u8>`). Construite une fois après chargement du registre, repli
/// direct avant installation.
static STATE_LEVEL_TABLE: OnceLock<Vec<u8>> = OnceLock::new();

fn state_level_direct(state: u16) -> u8 {
    property(state, "level")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(0)
        .min(15)
}

#[inline]
fn state_level_table() -> Option<&'static [u8]> {
    if let Some(table) = STATE_LEVEL_TABLE.get() {
        return Some(table.as_slice());
    }
    let count = crate::world::block::state_count();
    if count == 0 {
        return None;
    }
    let table = STATE_LEVEL_TABLE.get_or_init(|| {
        (0..count)
            .map(|state| state_level_direct(state as u16))
            .collect()
    });
    (table.len() == count).then_some(table.as_slice())
}

/// `level` d'un état fluide (0..15, borné) ; 0 (source) si la propriété est absente.
pub fn state_level(state: u16) -> u8 {
    if let Some(&level) = state_level_table().and_then(|t| t.get(state as usize)) {
        return level;
    }
    state_level_direct(state)
}

/// `FluidState.isSource()` : `level == 0` (à n'utiliser que sur un état fluide).
pub fn state_is_source(state: u16) -> bool {
    state_level(state) == 0
}

/// `FluidState.getAmount()` : 8 pour une source ou une chute, `8 - level` sinon.
pub fn state_amount(state: u16) -> u8 {
    match state_level(state) {
        0 => 8,
        1..=7 => 8 - state_level(state),
        _ => 8, // falling (8..15)
    }
}

/// `FluidState.getValue(FALLING)` : `level >= 8` (encodage `getLegacyLevel`).
pub fn state_is_falling(state: u16) -> bool {
    state_level(state) >= 8
}

/// État d'un fluide à un `level` donné (`level` 0..15, borné).
///
/// Sans registre d'états (pas de données), l'état retombe sur l'ID de bloc.
pub fn fluid_state(kind: FluidKind, level: u8) -> u16 {
    let level = level.min(15).to_string();
    state_with(kind.block(), &[("level", level.as_str())]).unwrap_or(kind.block())
}

/// État source (`level = 0`) d'un fluide.
pub fn fluid_source_state(kind: FluidKind) -> u16 {
    fluid_state(kind, 0)
}

/// État en chute (`falling`, `level = 8`) d'un fluide.
pub fn fluid_falling_state(kind: FluidKind) -> u16 {
    fluid_state(kind, 8)
}

/// État qui coule d'`amount` (1..7) → `level = 8 - amount` (Vanilla
/// `getFlowing(amount, false)`).
pub fn fluid_flowing_state(kind: FluidKind, amount: u8) -> u16 {
    fluid_state(kind, 8 - amount.clamp(1, 7))
}

/// Hauteur **propre** de la surface d'un état fluide (Vanilla
/// `FluidRenderer.getHeight` sur le bloc seul) :
///   - source (`level = 0`) : 8/9 ;
///   - `level` 1..7 : `(8 - level) / 9` ;
///   - chute (`level >= 8`) : 8/9 (la colonne est couverte par le fluide
///     du dessus, la hauteur visible vaut alors 1.0, cf. mesher).
pub fn fluid_own_height(state: u16) -> f32 {
    let level = state_level(state);
    match level {
        0 => SOURCE_HEIGHT,
        1..=7 => (8 - level) as f32 / 9.0,
        _ => SOURCE_HEIGHT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Table dense `state_level` : égalité stricte avec le calcul direct
    /// (`property` + `parse`) sur **tous** les états du registre.
    #[test]
    fn table_dense_level_egale_au_calcul_direct() {
        data();
        let count = crate::world::block::state_count() as u16;
        assert!(count > 20_000);
        for state in 0..count {
            assert_eq!(
                state_level(state),
                state_level_direct(state),
                "level état {state}"
            );
        }
        assert_eq!(state_level(u16::MAX), state_level_direct(u16::MAX));
    }

    /// **Mesure reproductible** (`#[ignore]`) : 1 000 000 lectures de
    /// `state_level` sur eau/lave (niveaux 0..15) et blocs ordinaires —
    /// `property` + `parse::<u8>` vs table dense octet.
    /// `cargo test --bin minecraft_rs --profile test bench_state_level_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_state_level_dense() {
        data();
        let mut etats: Vec<u16> = Vec::new();
        for kind in [FluidKind::Water, FluidKind::Lava] {
            for level in 0..=15u8 {
                etats.push(fluid_state(kind, level));
            }
        }
        for nom in ["air", "stone", "oak_stairs", "oak_leaves", "dirt", "grass_block"] {
            if let Some(b) = crate::minecraft_data::id_by_name(nom) {
                etats.push(crate::world::block::default_state(b));
            }
        }
        let n = 1_000_000usize;
        let total = etats.len();
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                acc_slow += state_level_direct(etats[(i * 7919) % total]) as u64;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                acc_fast += state_level(etats[(i * 7919) % total]) as u64;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[STATE-LEVEL-DENSE] {n} lectures ({} états) : direct {best_slow:.3} ms → dense {best_fast:.3} ms (×{:.2})",
            etats.len(),
            best_slow / best_fast.max(1e-9)
        );
    }

    /// Les états Prismarine `water`/`lava` portent la propriété `level` 0..15 et
    /// l'encodage Vanilla source / qui-coule / chute est reproduit.
    #[test]
    fn etats_fluides_et_encodage_vanilla() {
        data();
        let water_source = fluid_source_state(FluidKind::Water);
        assert_eq!(block_of_state(water_source), BLOCK_WATER);
        assert_eq!(state_level(water_source), 0);
        assert!(state_is_source(water_source));
        assert!(!state_is_falling(water_source));
        assert_eq!(state_amount(water_source), 8);

        // level 1..7 : amount 7..1, non en chute.
        for level in 1..=7u8 {
            let s = fluid_state(FluidKind::Water, level);
            assert_eq!(block_of_state(s), BLOCK_WATER, "level {level}");
            assert_eq!(state_level(s), level);
            assert!(!state_is_source(s));
            assert!(!state_is_falling(s));
            assert_eq!(state_amount(s), 8 - level);
            assert_eq!(fluid_flowing_state(FluidKind::Water, 8 - level), s);
        }

        // level 8..15 : chute, amount 8.
        for level in 8..=15u8 {
            let s = fluid_state(FluidKind::Water, level);
            assert!(state_is_falling(s), "level {level}");
            assert!(!state_is_source(s));
            assert_eq!(state_amount(s), 8);
        }
        assert_eq!(
            fluid_falling_state(FluidKind::Water),
            fluid_state(FluidKind::Water, 8)
        );

        // Lave : mêmes règles, IDs distincts.
        let lava_source = fluid_source_state(FluidKind::Lava);
        assert_eq!(block_of_state(lava_source), BLOCK_LAVA);
        assert_ne!(lava_source, water_source);
        assert_eq!(state_amount(fluid_state(FluidKind::Lava, 6)), 2);
    }

    /// Constantes Vanilla par fluide (décroissance, délai, pente, conversion).
    #[test]
    fn constantes_par_fluide() {
        assert_eq!(FluidKind::Water.drop_off(), 1);
        assert_eq!(FluidKind::Lava.drop_off(), 2);
        assert_eq!(FluidKind::Water.tick_delay(), 5);
        assert_eq!(FluidKind::Lava.tick_delay(), 30);
        assert_eq!(FluidKind::Water.slope_find_distance(), 4);
        assert_eq!(FluidKind::Lava.slope_find_distance(), 2);
        assert!(FluidKind::Water.can_convert_to_source());
        assert!(!FluidKind::Lava.can_convert_to_source());

        // Dimension ultra-chaude (Nether) : lave 10 ticks, décroissance 1,
        // pente 4 (`LavaFluid.getTickDelay/getDropOff/getSlopeFindDistance`).
        assert_eq!(FluidKind::Lava.tick_delay_in(true), 10);
        assert_eq!(FluidKind::Lava.drop_off_in(true), 1);
        assert_eq!(FluidKind::Lava.slope_find_distance_in(true), 4);
        // Eau inchangée en ultra-chaud.
        assert_eq!(FluidKind::Water.tick_delay_in(true), 5);
        assert_eq!(FluidKind::Water.drop_off_in(true), 1);
        // Hors ultra-chaud : valeurs par défaut.
        assert_eq!(FluidKind::Lava.tick_delay_in(false), 30);
        assert_eq!(FluidKind::Lava.drop_off_in(false), 2);
        assert_eq!(FluidKind::Lava.slope_find_distance_in(false), 2);
    }

    /// Hauteurs Vanilla : source 8/9, `level` n → `(8 - n) / 9`.
    #[test]
    fn hauteurs_vanilla_par_niveau() {
        data();
        assert_eq!(
            fluid_own_height(fluid_source_state(FluidKind::Water)),
            8.0 / 9.0
        );
        assert_eq!(
            fluid_own_height(fluid_falling_state(FluidKind::Water)),
            8.0 / 9.0
        );
        for level in 1..=7u8 {
            let s = fluid_state(FluidKind::Water, level);
            let expected = (8 - level) as f32 / 9.0;
            assert!(
                (fluid_own_height(s) - expected).abs() < 1e-6,
                "level {level} : {} vs {expected}",
                fluid_own_height(s)
            );
        }
        // La source est plus haute que n'importe quel niveau qui coule.
        assert!(
            fluid_own_height(fluid_source_state(FluidKind::Water))
                > fluid_own_height(fluid_state(FluidKind::Water, 1))
        );
        // Lave idem.
        assert_eq!(
            fluid_own_height(fluid_source_state(FluidKind::Lava)),
            8.0 / 9.0
        );
        assert!((fluid_own_height(fluid_state(FluidKind::Lava, 6)) - 2.0 / 9.0).abs() < 1e-6);
    }

    /// `fluid_of_state` ne reconnaît que l'eau et la lave.
    #[test]
    fn detection_fluides() {
        data();
        assert_eq!(
            fluid_of_state(fluid_source_state(FluidKind::Water)),
            Some(FluidKind::Water)
        );
        assert_eq!(
            fluid_of_state(fluid_state(FluidKind::Lava, 3)),
            Some(FluidKind::Lava)
        );
        assert_eq!(fluid_of_state(0), None, "air");
        assert_eq!(
            fluid_of_state(crate::world::block::default_state(
                crate::world::chunk::BLOCK_STONE
            )),
            None
        );
        assert!(is_liquid_state(fluid_source_state(FluidKind::Water)));
        assert!(!is_liquid_state(0));
    }
    /// `KelpBlock`/`KelpPlantBlock`/`SeagrassBlock`/`TallSeagrassBlock`/
    /// `BubbleColumnBlock` implémentent `LiquidBlockContainer` et leur
    /// `getFluidState()` renvoie toujours `Fluids.WATER.getSource(false)` :
    /// eau source exposée pour les voisins, la nage/le souffle et le mesher,
    /// sans être un bloc liquide (`LiquidBlock`) ni un `SimpleWaterloggedBlock`.
    #[test]
    fn plantes_aquatiques_exposent_une_source_deau() {
        data();
        for name in ["kelp", "kelp_plant", "seagrass", "tall_seagrass", "bubble_column"] {
            let block = crate::minecraft_data::id_by_name(name)
                .unwrap_or_else(|| panic!("bloc {name}"));
            let state = crate::world::block::default_state(block);
            assert!(is_water_source_container(state), "{name}: conteneur d'eau");
            assert_eq!(
                fluid_of_state_or_waterlogged(state),
                Some(FluidKind::Water),
                "{name}: source d'eau Vanilla"
            );
            assert_eq!(
                fluid_own_height_or_waterlogged(state),
                SOURCE_HEIGHT,
                "{name}: hauteur de source"
            );
            assert_eq!(state_amount(state), 8, "{name}: amount 8");
            assert!(state_is_source(state), "{name}: source");
            assert_eq!(
                fluid_of_state(state),
                None,
                "{name}: pas un bloc liquide (LiquidBlock)"
            );
            assert!(!is_waterlogged(state), "{name}: pas SimpleWaterloggedBlock");
            assert!(is_water_state(state), "{name}: isInWater Vanilla");
        }
    }

}
