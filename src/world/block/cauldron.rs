// world/block/cauldron.rs - Chaudrons (`CauldronBlock`, `LayeredCauldronBlock`,
// `LavaCauldronBlock`, `PowderSnowCauldronBlock`, 1.20.1).
//
// États (blocs distincts, propriétés existantes du registre) :
//   - `cauldron` : vide (aucune propriété) ;
//   - `water_cauldron` / `powder_snow_cauldron` : `level` 1..3 ;
//   - `lava_cauldron` : plein (pas de `level` ; sortie comparateur 3).
//
// Comportements portés :
//   - **précipitations** (`CauldronBlock.handlePrecipitation`,
//     `LayeredCauldronBlock.handlePrecipitation`) : à ciel ouvert et quand il
//     pleut/neige, `shouldHandlePrecipitation` tire 5 % pour `RAIN` et 10 %
//     pour `SNOW` (précipitation du biome via `environment::precipitation_at`,
//     repli pluie si worldgen absent) :
//       · `cauldron` vide + `RAIN` → `water_cauldron[level=1]`, + `SNOW` →
//         `powder_snow_cauldron[level=1]` ;
//       · `water_cauldron[level<3]` + `RAIN` → `level+1` (`SNOW` ignorée) ;
//       · `powder_snow_cauldron[level<3]` + `SNOW` → `level+1` (`RAIN`
//         ignorée) ; `lava_cauldron` inchangé ;
//       · `GameEvent.BLOCK_CHANGE` émis avec l'état résultant ;
//   - **bouteille d'eau** (`potion`) : vide → eau 1, eau < 3 → +1, eau 3 →
//     rien ; la bouteille devient `glass_bottle` ;
//   - **bouteille vide** (`glass_bottle`) : eau > 0 → -1 (vide à 0) et
//     `potion` (bouteille d'eau) rendue ;
//   - **seaux** : eau/lave/neige poudreuse remplissent au maximum (niveau 3) ;
//     un seau vide ne retire le contenu que si l'eau/neige est au niveau 3
//     (`fillBucket` Vanilla), la lave toujours ; le seau correspondant est
//     rendu ;
//   - **sortie comparateur** : `level`, 3 pour la lave, 0 pour le vide.
//
// Le nettoyage d'objets à l'eau (`CauldronInteraction.BANNER`, `DYED_ITEM` et
// `SHULKER_BOX` : bannière au dernier motif retiré, cuir déteint, boîte de
// shulker colorée convertie en `shulker_box` avec son tag conservé) est porté
// par `app::gameplay::use_cauldron_cleaning`.
//
// `entityInside` (`LayeredCauldronBlock` : entité en feu dans le contenu →
// `clearFire`, baisse d'un niveau pour l'eau ou conversion de la neige
// poudreuse en eau de même niveau ; `LavaCauldronBlock` : `lavaHurt` si
// l'entité est dans le contenu) est porté par `app::gameplay::update_environment`
// via [`is_entity_inside_content`] et [`handle_entity_on_fire_inside`].
//
// Écarts documentés : aucun `Block.pushEntitiesUp` ici (vérifié dans
// `CauldronBlock`/`LayeredCauldronBlock` : le chaudron n'ajoute pas de forme
// de collision lors de ses conversions ; seuls `mud → clay` dans
// `PointedDripstoneBlock` et d'autres blocs l'appellent). Le tick planifié
// `AbstractCauldronBlock.tick` est dans [`scheduled_tick`], avec
// `GameEvent.BLOCK_CHANGE` et `levelEvent(1046/1047)` sourds.
use crate::entity::rand01;
use crate::world::block::{
    block_of_state, default_state, edit_world, environment, is_installed, property, state_with,
};
use crate::world::fluid::FluidKind;
use crate::world::gen::biome::Precipitation;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

/// Chance de remplissage par échantillon de précipitation
/// (`CauldronBlock.RAIN_FILL_CHANCE`).
pub const RAIN_FILL_CHANCE: f32 = 0.05;

/// Contenu d'un chaudron.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CauldronKind {
    Empty,
    Water,
    Lava,
    PowderSnow,
}

/// Résultat d'une interaction (`CauldronInteraction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CauldronUse {
    /// Objet non géré par ce chaudron (`InteractionResult.PASS`).
    Pass,
    /// Le contenu a changé ; `item_out` est l'objet rendu au joueur.
    Changed { item_out: Option<&'static str> },
}

fn id(name: &str) -> Option<u16> {
    crate::minecraft_data::id_by_name(name)
}

/// Table dense `bloc -> chaudron ?` (4 blocs sur ~1 000) : `is_cauldron` est
/// interrogé par voxel lors des balayages et par `set_state` pour invalider
/// le cache de positions ; sans table, chaque appel ferait une recherche de
/// nom de bloc (`block_name` + comparaison de chaînes).
fn cauldron_table() -> Option<&'static [bool]> {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Option<Box<[bool]>>> = OnceLock::new();
    if !is_installed() {
        return None;
    }
    TABLE
        .get_or_init(|| {
            let count = crate::minecraft_data::block_count();
            if count == 0 {
                return None;
            }
            Some(
                (0..count)
                    .map(|b| {
                        matches!(
                            crate::minecraft_data::block_name(b as u16),
                            "cauldron"
                                | "water_cauldron"
                                | "lava_cauldron"
                                | "powder_snow_cauldron"
                        )
                    })
                    .collect(),
            )
        })
        .as_deref()
}

/// Vrai si `block` est un chaudron (vide ou rempli).
#[inline]
pub fn is_cauldron(block: u16) -> bool {
    cauldron_table()
        .and_then(|table| table.get(block as usize))
        .copied()
        .unwrap_or(false)
}

/// IDs (triés) des quatre blocs de chaudron Vanilla. Utilisé par les
/// balayages groupés (`Chunk::cauldron_positions`, précipitation) pour
/// filtrer la palette sans parcourir les noms par voxel.
pub fn block_ids() -> &'static [u16] {
    use std::sync::OnceLock;
    static IDS: OnceLock<Vec<u16>> = OnceLock::new();
    if !is_installed() {
        return &[];
    }
    IDS.get_or_init(|| {
        let mut ids: Vec<u16> = ["cauldron", "water_cauldron", "lava_cauldron", "powder_snow_cauldron"]
            .into_iter()
            .filter_map(crate::minecraft_data::id_by_name)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    })
}

/// Type de chaudron d'un état.
pub fn kind(state: u16) -> Option<CauldronKind> {
    let block = block_of_state(state);
    if !is_cauldron(block) {
        return None;
    }
    Some(match crate::minecraft_data::block_name(block) {
        "water_cauldron" => CauldronKind::Water,
        "lava_cauldron" => CauldronKind::Lava,
        "powder_snow_cauldron" => CauldronKind::PowderSnow,
        _ => CauldronKind::Empty,
    })
}

/// Niveau 1..3 (0 pour le chaudron vide et la lave, qui n'ont pas `level`).
pub fn level(state: u16) -> u8 {
    match kind(state) {
        Some(CauldronKind::Water | CauldronKind::PowderSnow) => property(state, "level")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0)
            .min(3),
        _ => 0,
    }
}

/// `getAnalogOutputSignal` : `level`, 3 pour la lave, 0 pour le vide.
pub fn analog_output(state: u16) -> u8 {
    match kind(state) {
        Some(CauldronKind::Lava) => 3,
        Some(CauldronKind::Water | CauldronKind::PowderSnow) => level(state),
        Some(CauldronKind::Empty) => 0,
        None => 0,
    }
}

/// État par défaut d'un chaudron d'eau/lave/neige poudreuse.
fn empty_state() -> Option<u16> {
    id("cauldron").map(default_state)
}

fn layered_state(name: &str, level: u8) -> Option<u16> {
    let block = id(name)?;
    let value = level.clamp(1, 3).to_string();
    state_with(block, &[("level", value.as_str())])
}

fn write(world: &mut World, pos: Pos, state: Option<u16>) -> bool {
    let Some(state) = state else {
        return false;
    };
    let mut dirty = Vec::new();
    edit_world(world, pos, state, &mut dirty)
}

/// `Level.gameEvent(GameEvent.BLOCK_CHANGE, pos, Context.of(state))` pour une
/// conversion de chaudron (sans entité source).
fn emit_block_change(world: &mut World, pos: Pos, state: u16) {
    crate::world::game_event::emit(
        world,
        crate::world::game_event::GameEvent::BlockChange,
        [
            pos.0 as f64 + 0.5,
            pos.1 as f64 + 0.5,
            pos.2 as f64 + 0.5,
        ],
        crate::world::game_event::GameEventContext::new(false, Some(state)),
    );
}

/// `CauldronBlock.POWDER_SNOW_FILL_CHANCE` (10 % pour `Precipitation.SNOW`).
pub const POWDER_SNOW_FILL_CHANCE: f32 = 0.1;

/// Précipitation du biome au point (`Biome.getPrecipitationAt`) si le ciel est
/// ouvert et qu'il précipite (`Level.isRaining()`), sinon `None`. Repli pluie
/// (`RAIN`) si le biome n'est pas résoluble (dimension custom sans worldgen),
/// comme `environment::is_raining_at_with`.
fn precipitation_above(world: &World, pos: Pos) -> Option<Precipitation> {
    if !environment::is_raining() || !environment::sky_open(world, pos) {
        return None;
    }
    Some(environment::precipitation_at(world, pos).unwrap_or(Precipitation::Rain))
}

/// `CauldronBlock.shouldHandlePrecipitation` : 5 % sous `RAIN`, 10 % sous
/// `SNOW` (`NONE` → faux sans consommer d'aléa).
fn should_handle_precipitation(precipitation: Precipitation, rng: &mut u32) -> bool {
    match precipitation {
        Precipitation::Rain => rand01(rng) < RAIN_FILL_CHANCE,
        Precipitation::Snow => rand01(rng) < POWDER_SNOW_FILL_CHANCE,
        Precipitation::None => false,
    }
}

/// `CauldronBlock.handlePrecipitation` / `LayeredCauldronBlock.handlePrecipitation` :
/// à ciel ouvert et en précipitations, chaudron vide + pluie 5 % → eau niveau 1,
/// + neige 10 % → neige poudreuse niveau 1 ; chaudron d'eau niveau < 3 + pluie
/// 5 % → +1 ; chaudron de neige poudreuse niveau < 3 + neige 10 % → +1 (la
/// pluie n'entre pas dans un chaudron de neige, la neige n'augmente pas un
/// chaudron d'eau) ; émet `GameEvent.BLOCK_CHANGE`. Renvoie les chunks
/// modifiés.
pub fn handle_precipitation(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let Some(kind) = kind(state) else {
        return dirty;
    };
    let Some(precipitation) = precipitation_above(world, pos) else {
        return dirty;
    };
    if !should_handle_precipitation(precipitation, rng) {
        return dirty;
    }
    let next = match (kind, precipitation) {
        (CauldronKind::Empty, Precipitation::Rain) => layered_state("water_cauldron", 1),
        (CauldronKind::Empty, Precipitation::Snow) => {
            layered_state("powder_snow_cauldron", 1)
        }
        (CauldronKind::Water, Precipitation::Rain) if level(state) < 3 => {
            layered_state("water_cauldron", level(state) + 1)
        }
        (CauldronKind::PowderSnow, Precipitation::Snow) if level(state) < 3 => {
            layered_state("powder_snow_cauldron", level(state) + 1)
        }
        _ => None,
    };
    if let Some(next) = next {
        edit_world(world, pos, next, &mut dirty);
        crate::world::game_event::emit(
            world,
            crate::world::game_event::GameEvent::BlockChange,
            [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            crate::world::game_event::GameEventContext::new(false, Some(next)),
        );
    }
    dirty
}

/// `AbstractCauldronBlock.canReceiveStalactiteDrip` par type de chaudron :
///   - `cauldron` vide : `true` (tout fluide, `CauldronBlock` surcharge) ;
///   - `water_cauldron` : eau uniquement (`LayeredCauldronBlock` RAIN) ;
///   - `powder_snow_cauldron` : jamais (prédicat SNOW) ;
///   - `lava_cauldron` : jamais (pas de surcharge → `false`).
pub fn can_receive_stalactite_drip(state: u16, fluid: FluidKind) -> bool {
    match kind(state) {
        Some(CauldronKind::Empty) => true,
        Some(CauldronKind::Water) => fluid == FluidKind::Water,
        Some(CauldronKind::PowderSnow | CauldronKind::Lava) | None => false,
    }
}

/// `AbstractCauldronBlock.tick` (tick planifié par la goutte d'une stalactite
/// dans `PointedDripstoneBlock.maybeTransferFluid`) :
///   - recherche de la pointe de stalactite au-dessus (`canDripThrough`,
///     11 blocs max, `PointedDripstoneBlock.findStalactiteTipAboveCauldron`) ;
///   - fluide de la stalactite (`getCauldronFillFluidType`) ; s'il est
///     recevable (`canReceiveStalactiteDrip`) :
///       · `cauldron` vide + eau → `water_cauldron[level=1]` ;
///       · `cauldron` vide + lave → `lava_cauldron` ;
///       · `water_cauldron[level<3]` + eau → niveau +1 ;
///       · plein / autre fluide → aucun changement.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let Some(cauldron_kind) = kind(state) else {
        return dirty;
    };
    let Some(tip_pos) = crate::world::block::dripstone::find_stalactite_tip_above_cauldron(world, pos)
    else {
        return dirty;
    };
    let Some(fluid) =
        crate::world::block::dripstone::get_cauldron_fill_fluid_type(world, tip_pos)
    else {
        return dirty;
    };
    if !can_receive_stalactite_drip(state, fluid) {
        return dirty;
    }
    let next = match (cauldron_kind, fluid) {
        (CauldronKind::Empty, FluidKind::Water) => layered_state("water_cauldron", 1),
        (CauldronKind::Empty, FluidKind::Lava) => id("lava_cauldron").map(default_state),
        (CauldronKind::Water, FluidKind::Water) if level(state) < 3 => {
            layered_state("water_cauldron", level(state) + 1)
        }
        _ => None,
    };
    if let Some(next) = next {
        edit_world(world, pos, next, &mut dirty);
        // `AbstractCauldronBlock.receiveStalactiteDrip` : `BLOCK_CHANGE` puis
        // `levelEvent(1047)` pour l'eau, 1046 pour la lave.
        emit_block_change(world, pos, next);
        crate::world::block_entity::dispenser::emit_cauldron_drip_event(
            world,
            pos,
            fluid == FluidKind::Lava,
        );
    }
    dirty
}

/// `LayeredCauldronBlock.lowerFillLevel` : -1 niveau, vide à 0. Émet
/// `GameEvent.BLOCK_CHANGE` sur l'état résultant, comme Vanilla.
fn lower_water(world: &mut World, pos: Pos, state: u16) -> bool {
    let next = match level(state) {
        0 | 1 => empty_state(),
        n => layered_state("water_cauldron", n - 1),
    };
    let changed = write(world, pos, next);
    if changed {
        if let Some(next) = next {
            emit_block_change(world, pos, next);
        }
    }
    changed
}

/// `LayeredCauldronBlock.lowerFillLevel` : baisse d'un niveau un chaudron
/// d'eau (nettoyage de bannière / cuir teinté par l'app). `false` si ce n'est
/// pas un chaudron d'eau non vide.
pub fn lower_level(world: &mut World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if kind(state) != Some(CauldronKind::Water) || level(state) == 0 {
        return false;
    }
    lower_water(world, pos, state)
}

/// `AbstractCauldronBlock.getContentHeight` : hauteur du contenu dans le bloc
/// (0 pour vide, `0.9375` pour la lave, `(6 + 3 × niveau) / 16` pour les
/// chaudrons à niveaux).
pub fn content_height(state: u16) -> f64 {
    match kind(state) {
        Some(CauldronKind::Water | CauldronKind::PowderSnow) => {
            (6.0 + level(state) as f64 * 3.0) / 16.0
        }
        Some(CauldronKind::Lava) => 0.9375,
        _ => 0.0,
    }
}

/// `AbstractCauldronBlock.isEntityInsideContent` : le joueur est dans le
/// contenu si ses pieds sont sous la surface et le haut de son AABB au-dessus
/// de `y + 0.25`.
pub fn is_entity_inside_content(
    state: u16,
    block_y: i32,
    feet_y: f32,
    aabb_max_y: f32,
) -> bool {
    let base = block_y as f64;
    (feet_y as f64) < base + content_height(state)
        && (aabb_max_y as f64) > base + 0.25
}

/// `LayeredCauldronBlock.entityInside` : une entité en feu dans le contenu est
/// éteinte ; `handleEntityOnFireInside` baisse le niveau d'eau d'un cran, ou
/// convertit un chaudron de neige poudreuse en `water_cauldron` **de même
/// niveau** (`PowderSnowCauldronBlock.handleEntityOnFireInside`). Renvoie vrai
/// si l'état du bloc a changé.
pub fn handle_entity_on_fire_inside(world: &mut World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    match kind(state) {
        Some(CauldronKind::Water) if level(state) > 0 => lower_water(world, pos, state),
        Some(CauldronKind::PowderSnow) if level(state) > 0 => {
            let next = layered_state("water_cauldron", level(state));
            match next {
                Some(next) if next != state && write(world, pos, Some(next)) => {
                    // `PowderSnowCauldronBlock.handleEntityOnFireInside` passe
                    // par `LayeredCauldronBlock.lowerFillLevel` (BLOCK_CHANGE).
                    emit_block_change(world, pos, next);
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// Interaction `use` avec un objet nommé (`CauldronInteraction`).
///
/// `item` est le nom technique Prismarine : `"potion"` (bouteille d'eau),
/// `"glass_bottle"`, `"bucket"`, `"water_bucket"`, `"lava_bucket"`,
/// `"powder_snow_bucket"`. `item_out` est l'objet rendu (à donner par l'app).
pub fn use_item(world: &mut World, pos: Pos, item: &str) -> CauldronUse {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let Some(kind) = kind(state) else {
        return CauldronUse::Pass;
    };

    // Seaux qui remplissent (interactions par défaut de tous les chaudrons).
    let fill = match item {
        "water_bucket" => Some((layered_state("water_cauldron", 3), "bucket")),
        "lava_bucket" => Some((id("lava_cauldron").map(default_state), "bucket")),
        "powder_snow_bucket" => Some((layered_state("powder_snow_cauldron", 3), "bucket")),
        _ => None,
    };
    if let Some((next, out)) = fill {
        return if write(world, pos, next) {
            CauldronUse::Changed {
                item_out: Some(out),
            }
        } else {
            CauldronUse::Pass
        };
    }

    match item {
        // Bouteille d'eau (`Items.POTION` avec `Potions.WATER`).
        "potion" => match kind {
            CauldronKind::Empty => {
                if write(world, pos, layered_state("water_cauldron", 1)) {
                    CauldronUse::Changed {
                        item_out: Some("glass_bottle"),
                    }
                } else {
                    CauldronUse::Pass
                }
            }
            CauldronKind::Water if level(state) < 3 => {
                if write(
                    world,
                    pos,
                    layered_state("water_cauldron", level(state) + 1),
                ) {
                    CauldronUse::Changed {
                        item_out: Some("glass_bottle"),
                    }
                } else {
                    CauldronUse::Pass
                }
            }
            _ => CauldronUse::Pass,
        },
        // Bouteille vide : puise un niveau d'eau.
        "glass_bottle" => {
            if kind == CauldronKind::Water && lower_water(world, pos, state) {
                CauldronUse::Changed {
                    item_out: Some("potion"),
                }
            } else {
                CauldronUse::Pass
            }
        }
        // Seau vide : retire le contenu si plein (eau/neige niveau 3, lave).
        "bucket" => {
            let out = match kind {
                CauldronKind::Water if level(state) == 3 => Some("water_bucket"),
                CauldronKind::Lava => Some("lava_bucket"),
                CauldronKind::PowderSnow if level(state) == 3 => Some("powder_snow_bucket"),
                _ => None,
            };
            match (out, empty_state()) {
                (Some(out), Some(next)) => {
                    if write(world, pos, Some(next)) {
                        CauldronUse::Changed {
                            item_out: Some(out),
                        }
                    } else {
                        CauldronUse::Pass
                    }
                }
                _ => CauldronUse::Pass,
            }
        }
        _ => CauldronUse::Pass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    fn water(state_level: u8) -> u16 {
        let value = state_level.to_string();
        state_with(id("water_cauldron").unwrap(), &[("level", value.as_str())]).unwrap()
    }

    fn cauldron_pos(world: &mut World) -> Pos {
        let pos = (8, 300, 8);
        world.set_state_world(pos.0, pos.1, pos.2, default_state(id("cauldron").unwrap()));
        pos
    }

    /// Bouteille d'eau / bouteille vide : niveaux 0 → 1 → 2 → 3 → 2 → 1 → 0.
    #[test]
    fn bouteilles_remplissent_et_vident() {
        data();
        let mut world = empty_world(1);
        let pos = cauldron_pos(&mut world);
        for expected in 1..=3 {
            assert_eq!(
                use_item(&mut world, pos, "potion"),
                CauldronUse::Changed {
                    item_out: Some("glass_bottle")
                }
            );
            assert_eq!(level(world.get_state_world(8, 300, 8)), expected);
            assert_eq!(
                kind(world.get_state_world(8, 300, 8)),
                Some(CauldronKind::Water)
            );
        }
        assert_eq!(
            use_item(&mut world, pos, "potion"),
            CauldronUse::Pass,
            "plein : la bouteille n'est pas vidée"
        );
        for expected in [2, 1] {
            assert_eq!(
                use_item(&mut world, pos, "glass_bottle"),
                CauldronUse::Changed {
                    item_out: Some("potion")
                }
            );
            assert_eq!(level(world.get_state_world(8, 300, 8)), expected);
        }
        // 1 → 0 : le chaudron redevient vide.
        assert_eq!(
            use_item(&mut world, pos, "glass_bottle"),
            CauldronUse::Changed {
                item_out: Some("potion")
            }
        );
        assert_eq!(
            kind(world.get_state_world(8, 300, 8)),
            Some(CauldronKind::Empty)
        );
    }

    /// Seaux : remplissage au maximum ; vidage seulement à 3 pour l'eau,
    /// toujours pour la lave.
    #[test]
    fn seaux_remplissent_et_vident() {
        data();
        let mut world = empty_world(2);
        let pos = cauldron_pos(&mut world);
        assert_eq!(
            use_item(&mut world, pos, "water_bucket"),
            CauldronUse::Changed {
                item_out: Some("bucket")
            }
        );
        assert_eq!(level(world.get_state_world(8, 300, 8)), 3);

        // Eau niveau 2 : le seau vide refuse (Vanilla `fillBucket` exige 3).
        world.set_state_world(8, 300, 8, water(2));
        assert_eq!(use_item(&mut world, pos, "bucket"), CauldronUse::Pass);
        assert_eq!(level(world.get_state_world(8, 300, 8)), 2);

        world.set_state_world(8, 300, 8, water(3));
        assert_eq!(
            use_item(&mut world, pos, "bucket"),
            CauldronUse::Changed {
                item_out: Some("water_bucket")
            }
        );
        assert_eq!(
            kind(world.get_state_world(8, 300, 8)),
            Some(CauldronKind::Empty)
        );

        assert_eq!(
            use_item(&mut world, pos, "lava_bucket"),
            CauldronUse::Changed {
                item_out: Some("bucket")
            }
        );
        assert_eq!(
            kind(world.get_state_world(8, 300, 8)),
            Some(CauldronKind::Lava)
        );
        assert_eq!(analog_output(world.get_state_world(8, 300, 8)), 3);
        assert_eq!(
            use_item(&mut world, pos, "bucket"),
            CauldronUse::Changed {
                item_out: Some("lava_bucket")
            }
        );
    }

    /// Pluie : un chaudron vide à ciel ouvert se remplit à l'eau (5 %) ; le
    /// même chaudron sous un toit reste vide.
    #[test]
    fn pluie_remplit_un_chaudron_a_ciel_ouvert() {
        data();
        environment::set_raining(true);
        environment::set_daytime(true);
        let mut world = empty_world(3);
        let pos = cauldron_pos(&mut world);
        let mut rng = 1;
        let mut filled = false;
        for _ in 0..5000 {
            if !handle_precipitation(&mut world, pos, &mut rng).is_empty() {
                filled = true;
                break;
            }
            // Revenir à vide si un remplissage partiel a eu lieu.
            world.set_state_world(8, 300, 8, default_state(id("cauldron").unwrap()));
        }
        assert!(filled, "5 % par échantillon : remplissage en ≤ 5000 essais");
        assert_eq!(
            kind(world.get_state_world(8, 300, 8)),
            Some(CauldronKind::Water)
        );

        // Sous un toit : le ciel est masqué, aucune précipitation.
        let mut world = empty_world(4);
        let pos = cauldron_pos(&mut world);
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        let mut rng = 1;
        for _ in 0..1000 {
            assert!(handle_precipitation(&mut world, pos, &mut rng).is_empty());
        }
        assert_eq!(
            kind(world.get_state_world(8, 300, 8)),
            Some(CauldronKind::Empty)
        );
        environment::set_raining(false);
    }

    /// Intégration : la phase de précipitation de `World::tick` remplit le
    /// chaudron vide à ciel ouvert (5 % par tick), sans toucher un chaudron
    /// couvert.
    #[test]
    fn world_tick_applique_la_pluie() {
        data();
        environment::set_raining(true);
        environment::set_daytime(true);
        let mut world = empty_world(5);
        let pos = cauldron_pos(&mut world);
        world.set_block_world(10, 301, 8, BLOCK_STONE);
        world.set_state_world(10, 300, 8, default_state(id("cauldron").unwrap()));
        for _ in 0..600 {
            world.tick();
            if kind(world.get_state_world(8, 300, 8)) == Some(CauldronKind::Water) {
                break;
            }
        }
        assert_eq!(
            kind(world.get_state_world(8, 300, 8)),
            Some(CauldronKind::Water),
            "le chaudron à ciel ouvert se remplit"
        );
        assert_eq!(
            kind(world.get_state_world(10, 300, 8)),
            Some(CauldronKind::Empty),
            "le chaudron sous un toit reste vide"
        );
        environment::set_raining(false);
    }

    /// `receiveStalactiteDrip` (eau/lave) : le tick planifié émet
    /// `GameEvent.BLOCK_CHANGE` et `levelEvent(1047/1046)` ; `lowerFillLevel`
    /// (et la fonte de la neige poudreuse) émet aussi `BLOCK_CHANGE`.
    #[test]
    fn goutte_dans_chaudron_emet_block_change_et_son() {
        data();
        use crate::world::block_entity::dispenser::{
            clear_dispenser_level_events, take_dispenser_level_events,
            DispenserLevelEvent,
        };
        use crate::world::fluid::fluid_source_state;
        let mut world = empty_world(21);
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
        world.set_block_world(8, 301, 8, crate::minecraft_data::id_by_name("dripstone_block").unwrap());
        world.set_state_world(
            8,
            300,
            8,
            state_with(
                id("pointed_dripstone").unwrap(),
                &[
                    ("vertical_direction", "down"),
                    ("thickness", "tip"),
                    ("waterlogged", "false"),
                ],
            )
            .unwrap(),
        );
        let pos = (8, 297, 8);
        world.set_state_world(8, 297, 8, default_state(id("cauldron").unwrap()));
        clear_dispenser_level_events();
        world.vibration_log.clear();
        let dirty = scheduled_tick(&mut world, pos);
        assert!(!dirty.is_empty(), "eau vers eau_cauldron");
        assert_eq!(kind(world.get_state_world(8, 297, 8)), Some(CauldronKind::Water));
        assert_eq!(level(world.get_state_world(8, 297, 8)), 1);
        assert!(world.vibration_log.iter().any(|(_, ev, src)| {
            *ev == crate::world::game_event::GameEvent::BlockChange
                && src[0].floor() as i32 == 8
                && src[1].floor() as i32 == 297
                && src[2].floor() as i32 == 8
        }));
        assert!(take_dispenser_level_events().contains(
            &DispenserLevelEvent::CauldronDrip { pos, lava: false }
        ));

        // Lave dans chaudron vide : 1046 (`lava = true`).
        let mut world = empty_world(22);
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Lava));
        world.set_block_world(8, 301, 8, crate::minecraft_data::id_by_name("dripstone_block").unwrap());
        world.set_state_world(
            8,
            300,
            8,
            state_with(
                id("pointed_dripstone").unwrap(),
                &[
                    ("vertical_direction", "down"),
                    ("thickness", "tip"),
                    ("waterlogged", "false"),
                ],
            )
            .unwrap(),
        );
        let pos = (8, 297, 8);
        world.set_state_world(8, 297, 8, default_state(id("cauldron").unwrap()));
        clear_dispenser_level_events();
        let _ = scheduled_tick(&mut world, pos);
        assert_eq!(kind(world.get_state_world(8, 297, 8)), Some(CauldronKind::Lava));
        assert!(take_dispenser_level_events().contains(
            &DispenserLevelEvent::CauldronDrip { pos, lava: true }
        ));

        // `lowerFillLevel` public émet BLOCK_CHANGE à chaque baisse.
        let mut world = empty_world(23);
        let pos = (8, 297, 8);
        world.set_state_world(8, 297, 8, default_state(id("cauldron").unwrap()));
        world.set_state_world(8, 297, 8, water(2));
        world.vibration_log.clear();
        assert!(lower_level(&mut world, pos));
        assert!(world
            .vibration_log
            .iter()
            .any(|(_, ev, _)| *ev == crate::world::game_event::GameEvent::BlockChange));
    }

    /// `lowerFillLevel` public : eau 2→1→vide ; refusé sur vide ou lave.
    #[test]
    fn lower_level_baisse_un_chaudron_d_eau() {
        data();
        let mut world = empty_world(6);
        let pos = cauldron_pos(&mut world);
        assert!(!lower_level(&mut world, pos), "chaudron vide : refusé");
        world.set_state_world(8, 300, 8, water(2));
        assert!(lower_level(&mut world, pos));
        assert_eq!(level(world.get_state_world(8, 300, 8)), 1);
        assert!(lower_level(&mut world, pos));
        assert_eq!(
            kind(world.get_state_world(8, 300, 8)),
            Some(CauldronKind::Empty)
        );
        assert!(!lower_level(&mut world, pos));
        let lava = default_state(id("lava_cauldron").unwrap());
        world.set_state_world(8, 300, 8, lava);
        assert!(!lower_level(&mut world, pos), "lave : pas de niveau d'eau");
    }

    /// Sortie analogique : eau 1..3, lave 3, vide 0.
    #[test]
    fn sortie_analogique() {
        data();
        for l in 1..=3 {
            assert_eq!(analog_output(water(l)), l);
        }
        assert_eq!(
            analog_output(default_state(id("lava_cauldron").unwrap())),
            3
        );
        assert_eq!(analog_output(default_state(id("cauldron").unwrap())), 0);
        assert_eq!(analog_output(default_state(BLOCK_STONE)), 0);
    }

    /// Neige de biome : `Precipitation.SNOW` remplit un chaudron vide en neige
    /// poudreuse (10 %) et incrémente un chaudron de neige poudreuse ; un
    /// chaudron d'eau n'est pas rempli par la neige, un chaudron de neige n'est
    /// pas rempli par la pluie.
    #[test]
    fn neige_remplit_le_chaudron_de_poudreuse_et_pas_l_eau() {
        data();
        use crate::world::gen::biome::Precipitation;
        assert!(should_handle_precipitation(Precipitation::None, &mut 1) == false);
        let mut rng = 0x1234_5678u32;
        let mut rain = 0;
        let mut snow = 0;
        for _ in 0..2000 {
            if should_handle_precipitation(Precipitation::Rain, &mut rng) {
                rain += 1;
            }
            if should_handle_precipitation(Precipitation::Snow, &mut rng) {
                snow += 1;
            }
        }
        assert!((50..=150).contains(&rain), "~5 % de pluie ({rain})");
        assert!((120..=280).contains(&snow), "~10 % de neige ({snow})");

        // Résolution monde : on fixe temporairement le biome de la graine via
        // le générateur ? Non : on vérifie le comportement avec le biome réel
        // de la graine 1 ; pour rendre le test déterministe on choisit une
        // position dont la précipitation worldgen est SNOW si elle existe,
        // sinon on teste le chemin via `should_handle_precipitation` + l'état
        // intermédiaire. Utilisation de la graine 42 et recherche d'un biome
        // neigeux (`snowy_plains`).
        let seed = 42i64;
        let vanilla_y = crate::world::gen::dimension::Dimension::Overworld.to_vanilla_y(300);
        let find_precip = |want: Precipitation| -> Option<(i32, i32)> {
            let mut r: i32 = 0;
            while r <= 8192 {
                let step = if r == 0 { 1 } else { 512 };
                let mut dz = -r;
                while dz <= r {
                    let mut dx = -r;
                    while dx <= r {
                        if r == 0 || dx.abs() == r || dz.abs() == r {
                            if let Some(id) =
                                crate::world::gen::worldgen_biome_at(seed, dx, vanilla_y, dz)
                            {
                                if let Some(biome) = crate::world::gen::biome::biome(id) {
                                    if biome.get_precipitation_at(dx, vanilla_y, dz) == want {
                                        return Some((dx, dz));
                                    }
                                }
                            }
                        }
                        dx += step;
                    }
                    dz += step;
                }
                r += 512;
            }
            None
        };
        let (sx, sz) = find_precip(Precipitation::Snow).expect("biome neigeux (graine 42)");
        environment::set_raining(true);
        environment::set_daytime(true);
        let mut world = World::with_seed_i64(seed);
        let cx = sx.div_euclid(16);
        let cz = sz.div_euclid(16);
        world.chunks.insert(
            (cx, cz),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(cx, cz))),
        );
        let pos = (sx, 300, sz);
        // Vide + neige → powder_snow_cauldron niveau 1.
        world.set_state_world(sx, 300, sz, default_state(id("cauldron").unwrap()));
        let mut rng = 1u32;
        let mut filled = false;
        for _ in 0..5000 {
            if !handle_precipitation(&mut world, pos, &mut rng).is_empty() {
                filled = true;
                break;
            }
            world.set_state_world(sx, 300, sz, default_state(id("cauldron").unwrap()));
        }
        assert!(filled, "neige : chaudron vide rempli en ≤ 5000 essais");
        assert_eq!(
            kind(world.get_state_world(sx, 300, sz)),
            Some(CauldronKind::PowderSnow)
        );
        assert_eq!(level(world.get_state_world(sx, 300, sz)), 1);

        // Chaudron de neige poudreuse niveau 1 → niveau 2 (max 3).
        world.set_state_world(
            sx,
            300,
            sz,
            layered_state("powder_snow_cauldron", 1).unwrap(),
        );
        for _ in 0..5000 {
            if !handle_precipitation(&mut world, pos, &mut rng).is_empty() {
                break;
            }
        }
        assert_eq!(
            level(world.get_state_world(sx, 300, sz)),
            2,
            "neige : chaudron de poudreuse incrémenté"
        );
        // La neige n'incrémente pas un chaudron d'eau.
        world.set_state_world(
            sx,
            300,
            sz,
            layered_state("water_cauldron", 1).unwrap(),
        );
        for _ in 0..500 {
            assert!(
                handle_precipitation(&mut world, pos, &mut rng).is_empty(),
                "neige sur chaudron d'eau : ignorée"
            );
        }
        assert_eq!(level(world.get_state_world(sx, 300, sz)), 1);

        // La pluie n'incrémente pas un chaudron de neige poudreuse.
        let (rx, rz) = find_precip(Precipitation::Rain).expect("biome pluvieux (graine 42)");
        let rcx = rx.div_euclid(16);
        let rcz = rz.div_euclid(16);
        world.chunks.insert(
            (rcx, rcz),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(rcx, rcz))),
        );
        let rpos = (rx, 300, rz);
        world.set_state_world(
            rx,
            300,
            rz,
            layered_state("powder_snow_cauldron", 1).unwrap(),
        );
        for _ in 0..500 {
            assert!(
                handle_precipitation(&mut world, rpos, &mut rng).is_empty(),
                "pluie sur chaudron de poudreuse : ignorée"
            );
        }
        environment::set_raining(false);
    }

}
