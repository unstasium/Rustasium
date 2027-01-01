// world/block/environment.rs — Blocs sensibles à l'**environnement** :
// glace, neige, farmland et herbe (Vanilla `IceBlock`, `SnowLayerBlock`,
// `FarmBlock`, `SpreadingSnowyDirtBlock`, 1.20.1).
//
// Port fidèle des random ticks :
//   - `IceBlock.randomTick` : `getBrightness(BLOCK, pos) > 11 - getLightBlock`
//     → `melt` (eau source, ou retrait en dimension ultra-chaude) ;
//   - `SnowLayerBlock.randomTick` : `getBrightness(BLOCK, pos) > 11` → le bloc
//     est retiré (Vanilla retire la couche entière, pas un niveau) ;
//   - `FarmBlock.randomTick` : hydratation (`isNearWater` : eau dans
//     `pos(-4,0,-4)..=pos(4,1,4)`, ou pluie) → `moisture = 7` ; sinon
//     séchage (`moisture - 1`) et retour en terre si `moisture == 0` et
//     qu'aucune culture ne « maintient » le farmland (`#maintains_farmland`) ;
//   - `FarmBlock.updateShape`/`tick` et `DirtPathBlock.updateShape`/`tick` :
//     un bloc solide posé au-dessus (`BlockState.isSolid`, calcul `legacySolid`
//     de Vanilla : volume/dimensions moyennes de la forme de collision ≥ 35/48
//     ou hauteur ≥ 1, sauf `fence_gate`/`moving_piston`) planifie un tick à
//     1 tick qui retransforme farmland/chemin en terre (`turnToDirt`) ;
//   - `SpreadingSnowyDirtBlock.randomTick` : herbe/mycelium → terre si
//     `canBeGrass` est faux (bloc plein au-dessus / eau) ; sinon, si la
//     lumière au-dessus est ≥ 9, 4 tentatives d'extension sur une terre
//     voisine (offsets `rand(3)-1, rand(5)-3, rand(3)-1`) ;
//   - `NyliumBlock.randomTick` : `canBeNylium` (occultation au-dessus < 15,
//     `LightEngine.getLightBlockInto`) sinon retour en `netherrack`.
//
// **Lumière réelle** (moteur `world::light`) : les random ticks lisent la
// lumière du chunk quand elle est initialisée (`Chunk::light_init`) :
//   · `IceBlock.randomTick` / `SnowLayerBlock.randomTick` lisent la
//     **block light** (`LightLayer.BLOCK`) — la glace fond si
//     `blockLight > 11 - getLightBlock` (filtre d'état) et la neige si
//     `blockLight > 11` (Vanilla ne fond pas au soleil) ;
//   · `SpreadingSnowyDirtBlock` / `SaplingBlock` lisent
//     `getMaxLocalRawBrightness` (max(blockLight, skyLight − skyDarken)) et
//     `CropBlock`/`StemBlock`/`Bamboo`/baies `getRawBrightness(pos, 0)` ;
//   · `canBeGrass` exige seulement que le bloc au-dessus ne soit pas un
//     occultant plein (`getLightBlockInto < 15`), pas un ciel dégagé.
// Repli documenté pour les chunks non éclairés (tests, chargement partiel) :
// lumière du ciel approchée « colonne ouverte au ciel + heure du jour »
// (15 jour, 4 nuit, 0 sous un bloc occultant), block light 0.
//
// **Météo / horloge** : `World` ne porte ni heure ni météo (elles vivent dans
// la boucle de jeu) ; l'état est **thread-local** ([`set_daytime`],
// [`set_raining`]) — `App::update_environment` le pousse depuis `App.weather`
// et `App.world_time` à chaque tick.
//
// **Précipitations par biome** (`Level.isRainingAt` / `Biome.getPrecipitationAt`,
// 1.20.1) : `is_raining_at` exige pluie active + ciel ouvert + précipitation
// **RAIN** du biome au point considéré (`has_precipitation` et température
// ajustée ≥ 0,15 ; la neige `SNOW` et les biomes secs `NONE` ne comptent pas).
// Le biome est résolu par le worldgen (`worldgen_biome_at` sur la grille quart,
// y converti en y Vanilla via `Dimension::to_vanilla_y`) et mis en cache par
// position ; sans données worldgen (dimension custom), repli documenté sur
// l'ancienne approximation « il pleut et le ciel est visible ».
//
// **Blocs traversés** (`Entity.checkInsideBlocks` → `entityInside`) :
// facteurs `makeStuckInBlock` purs de `SweetBerryBushBlock` (0,8/0,75/0,8,
// toute LivingEntity sauf renard/abeille) et `PowderSnowBlock` (0,9/1,5/0,9,
// toute entité mais pour une LivingEntity seulement si son bloc aux pieds est
// de la poudreuse), consommés par `Entity.move` ; règle de destruction de la
// poudreuse par une entité en feu (`mobGriefing` ou joueur, `mayInteract`) ;
// `HoneyBlock.entityInside` (`honey_slide_is_sliding_down` /
// `honey_slide_movement` : vitesse verticale clampée à −0,05, horizontale
// réduite si `vy < −0,13`, `fallDistance` remise à 0), appliqué au joueur et
// aux mobs. `maybeDoSlideEffects` (1/5 son `block.honey_block.slide`, 1/5
// 5 particules `BLOCK` de miel aux coordonnées de l'entité) est calculé par
// [`honey_slide_effect_rolls`] (deux tirages `nextInt(5)` dans l'ordre Java :
// son puis particules) et émis par l'app pour le joueur, les mobs, les
// wagonnets, le TNT amorcé et les bateaux (`doesEntityDoHoneyBlockSlideEffects`,
// [`entity_inside_honey_slide`] porte le glissement des entités non vivantes :
// objets, orbes d'XP, blocs tombants, wagonnets, bateaux, TNT) ; écart
// documenté : les projectiles (`AbstractArrow`/`ThrowableProjectile`/
// `ShulkerBullet` appellent `checkInsideBlocks` en Vanilla) ne glissent pas
// encore sur le miel ; le tirage utilise le PRNG du moteur (`rand_int`) au
// lieu du `RandomSource` du niveau.
use std::cell::{Cell, RefCell};
use std::hash::Hasher;
use std::sync::OnceLock;

use cgmath::Vector3;

use crate::entity::{rand01, rand_int};
use crate::physics::Aabb;
use crate::world::block::{
    block_of_state, default_state, edit_world, is_installed, property, state_with, state_with_over,
};
use crate::world::chunk::{BLOCK_DIRT, BLOCK_GRASS_BLOCK, CHUNK_SIZE_Y};
use crate::world::fluid::{fluid_of_state, state_amount, FluidKind};
use crate::world::gen::biome::{Biome, Precipitation};
use crate::world::gen::dimension::Dimension;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

// ─────────────────────────── État d'environnement ────────────────────────────

/// Capacité (puissance de 2) du cache direct-mappé de précipitation : une
/// entrée par slot, remplacée en cas de collision (pas de chaînage, aucune
/// allocation ni vidage périodique).
const PRECIPITATION_CACHE_CAPACITY: usize = 4096;

/// Clé du cache : `(graine, dimension, x, y Vanilla, z)`.
type PrecipitationCacheKey = (i64, u8, i32, i32, i32);

#[derive(Clone, Copy)]
struct PrecipitationCacheEntry {
    key: PrecipitationCacheKey,
    value: Precipitation,
    valid: bool,
}

const EMPTY_PRECIPITATION_ENTRY: PrecipitationCacheEntry = PrecipitationCacheEntry {
    key: (0, 0, 0, 0, 0),
    value: Precipitation::None,
    valid: false,
};

/// Index de slot : `ChunkHasher` (style FxHash) sur la clé à 5 champs, puis
/// masque ; remplace le `HashMap` SipHash par défaut.
#[inline]
fn precipitation_cache_slot(key: PrecipitationCacheKey) -> usize {
    let mut h = crate::world::world::ChunkHasher::default();
    h.write_i64(key.0);
    h.write_u8(key.1);
    h.write_i32(key.2);
    h.write_i32(key.3);
    h.write_i32(key.4);
    (h.finish() as usize) & (PRECIPITATION_CACHE_CAPACITY - 1)
}

#[inline]
fn precipitation_cache_get(key: PrecipitationCacheKey) -> Option<Precipitation> {
    PRECIPITATION_CACHE.with(|cell| {
        let cache = cell.borrow();
        let entry = cache[precipitation_cache_slot(key)];
        (entry.valid && entry.key == key).then_some(entry.value)
    })
}

#[inline]
fn precipitation_cache_put(key: PrecipitationCacheKey, value: Precipitation) {
    PRECIPITATION_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        let slot = precipitation_cache_slot(key);
        cache[slot] = PrecipitationCacheEntry {
            key,
            value,
            valid: true,
        };
    });
}

thread_local! {
    /// Jour (15) / nuit (4) pour la lumière du ciel approchée.
    static DAYTIME: Cell<bool> = const { Cell::new(true) };
    /// Heure du jour Vanilla (`DimensionType.timeOfDay`, 0..1) poussée par
    /// l'app (`App::update_environment`) ; 0,0 par défaut (midi : zénith).
    static TIME_OF_DAY: Cell<f32> = const { Cell::new(0.0) };
    /// Pluie : état de `Level.isRaining()` (poussé par l'app).
    static RAINING: Cell<bool> = const { Cell::new(false) };
    /// Cache direct-mappé de `Biome.getPrecipitationAt` par `(graine,
    /// dimension, x, y Vanilla, z)` — les biomes ne changent jamais ;
    /// `PRECIPITATION_CACHE_CAPACITY` slots fixes, remplacement direct.
    static PRECIPITATION_CACHE: RefCell<Vec<PrecipitationCacheEntry>> =
        RefCell::new(vec![EMPTY_PRECIPITATION_ENTRY; PRECIPITATION_CACHE_CAPACITY]);
}

/// Règle l'heure (jour/nuit) de la simulation d'environnement.
pub fn set_daytime(daytime: bool) {
    DAYTIME.with(|c| c.set(daytime));
}

/// Vrai s'il fait jour (défaut : vrai).
pub fn daytime() -> bool {
    DAYTIME.with(|c| c.get())
}

/// Règle l'heure du jour (`Level.getTimeOfDay(1.0F)`, 0..1).
pub fn set_time_of_day(time: f32) {
    TIME_OF_DAY.with(|c| c.set(time));
}

/// Heure du jour courante (défaut 0,0 = midi).
pub fn time_of_day() -> f32 {
    TIME_OF_DAY.with(|c| c.get())
}

/// `DimensionType.timeOfDay(dayTime)` (1.20.1) : heure courante à partir du
/// temps du monde (`0..24000`), `d0 = frac(dayTime/24000 − 0,25)`,
/// `d1 = 0,5 − cos(d0·π)/2`, `(d0·2 + d1)/3`.
pub fn dimension_time_of_day(day_time: i64) -> f32 {
    let d0 = ((day_time.rem_euclid(24000) as f64) / 24000.0 - 0.25).rem_euclid(1.0);
    let d1 = 0.5 - (d0 * std::f64::consts::PI).cos() / 2.0;
    ((d0 * 2.0 + d1) / 3.0) as f32
}

/// Règle l'état de pluie de la simulation d'environnement.
pub fn set_raining(raining: bool) {
    RAINING.with(|c| c.set(raining));
}

/// Vrai s'il pleut (défaut : faux).
pub fn is_raining() -> bool {
    RAINING.with(|c| c.get())
}

/// Seuil de température de `Biome.warmEnoughToRain` (`getTemperature >= 0.15`).
pub const RAIN_MIN_TEMPERATURE: f32 = 0.15;

/// `Biome.getPrecipitationAt` réduit à `(has_precipitation, température)` :
/// `NONE` sans précipitations, `SNOW` sous 0,15, `RAIN` sinon.
pub fn precipitation(has_precipitation: bool, temperature: f32) -> Precipitation {
    if !has_precipitation {
        Precipitation::None
    } else if temperature < RAIN_MIN_TEMPERATURE {
        Precipitation::Snow
    } else {
        Precipitation::Rain
    }
}

/// `Level.isRainingAt` **pur** : pluie active, ciel visible et précipitation
/// du biome égale à `RAIN` (la neige et les biomes secs ne comptent pas).
pub fn is_raining_at_biome(raining: bool, sky_open: bool, precip: Precipitation) -> bool {
    raining && sky_open && precip == Precipitation::Rain
}

fn dimension_cache_key(dim: Dimension) -> u8 {
    match dim {
        Dimension::Overworld => 0,
        Dimension::Nether => 1,
        Dimension::End => 2,
    }
}

/// `Biome` du monde à une position **moteur** (`y` local 0..384 converti en
/// y Vanilla par `Dimension::to_vanilla_y`) : équivalent `Level.getBiome`.
/// Les surcharges `/fillbiome` du chunk priment sur le générateur.
pub fn biome_at(world: &World, pos: Pos) -> Option<&'static Biome> {
    let id = world.biome_id_at(pos.0, pos.1, pos.2)?;
    crate::world::gen::biome::biome(id)
}

/// `Biome.getPrecipitationAt` au point (cache borné par graine/dimension/y
/// Vanilla) ; `None` si le worldgen n'est pas disponible. Les cellules
/// surchargées par `/fillbiome` court-circuitent le cache (leur biome peut
/// changer en cours de partie).
pub fn precipitation_at(world: &World, pos: Pos) -> Option<Precipitation> {
    let vanilla_y = world.dimension.to_vanilla_y(pos.1);
    if let Some(id) = world.biome_override_at_quart(
        pos.0.div_euclid(4),
        pos.1.div_euclid(4),
        pos.2.div_euclid(4),
    ) {
        return crate::world::gen::biome::biome(id)
            .map(|b| b.get_precipitation_at(pos.0, vanilla_y, pos.2));
    }
    let seed = world.generator.seed();
    let dim_key = dimension_cache_key(world.dimension);
    let key = (seed, dim_key, pos.0, vanilla_y, pos.2);
    if let Some(p) = precipitation_cache_get(key) {
        return Some(p);
    }
    let value = crate::world::gen::with_world_gen_dim(seed, world.dimension, |g| {
        let id = g.biome_at(pos.0, vanilla_y, pos.2);
        crate::world::gen::biome::biome(id)
            .map(|b| b.get_precipitation_at(pos.0, vanilla_y, pos.2))
    })
    .flatten()?;
    precipitation_cache_put(key, value);
    Some(value)
}

/// `Level.isRainingAt(pos)` avec un état de pluie explicite : pluie active,
/// ciel ouvert **et** précipitation `RAIN` du biome (repli « pluie + ciel
/// ouvert » si le biome n'est pas résoluble, ex. dimension custom).
pub fn is_raining_at_with(world: &World, pos: Pos, raining: bool) -> bool {
    if !raining || !sky_open(world, pos) {
        return false;
    }
    match precipitation_at(world, pos) {
        Some(p) => p == Precipitation::Rain,
        None => true,
    }
}

/// `Level.isRainingAt(pos)` : pluie thread-local + ciel ouvert + biome `RAIN`.
pub fn is_raining_at(world: &World, pos: Pos) -> bool {
    is_raining_at_with(world, pos, is_raining())
}

// ───────────────────── Facteurs `makeStuckInBlock` / poudreuse ───────────────

/// `SweetBerryBushBlock.entityInside` : `(0.8F, 0.75D, 0.8F)` pour toute
/// `LivingEntity` sauf le renard et l'abeille.
pub const SWEET_BERRY_BUSH_STUCK_SPEED: Vector3<f32> = Vector3::new(0.8, 0.75, 0.8);
/// `PowderSnowBlock.entityInside` : `(0.9F, 1.5D, 0.9F)`.
pub const POWDER_SNOW_STUCK_SPEED: Vector3<f32> = Vector3::new(0.9, 1.5, 0.9);
/// `WebBlock.entityInside` : `(0.25F, 0.05D, 0.25F)` pour toute entité.
pub const COBWEB_STUCK_SPEED: Vector3<f32> = Vector3::new(0.25, 0.05, 0.25);
/// Seuil de `Entity.move` (`stuckSpeedMultiplier.lengthSqr() > 1.0E-7D`).
pub const STUCK_SPEED_EPSILON: f32 = 1.0e-7;

/// Facteur `makeStuckInBlock` d'un bloc traversé, si `entityInside` l'appelle.
///
/// `SweetBerryBushBlock` : `is_living && !is_fox_or_bee`. `PowderSnowBlock` :
/// `!(entity instanceof LivingEntity) || entity.getFeetBlockState().is(this)`
/// — pour une LivingEntity, le bloc de ses pieds doit donc être de la poudreuse.
pub fn stuck_multiplier_for_block(
    block_name: &str,
    is_living: bool,
    is_fox_or_bee: bool,
    feet_block_is_powder_snow: bool,
) -> Option<Vector3<f32>> {
    match block_name {
        "sweet_berry_bush" if is_living && !is_fox_or_bee => Some(SWEET_BERRY_BUSH_STUCK_SPEED),
        "powder_snow" if !is_living || feet_block_is_powder_snow => Some(POWDER_SNOW_STUCK_SPEED),
        "cobweb" => Some(COBWEB_STUCK_SPEED),
        _ => None,
    }
}

/// Nature `makeStuckInBlock` d'un état de bloc (table dense par état).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum StuckKind {
    None = 0,
    SweetBerry = 1,
    PowderSnow = 2,
    Cobweb = 3,
}

fn stuck_kind_slow(state: u16) -> StuckKind {
    match crate::minecraft_data::block_name(block_of_state(state)) {
        "sweet_berry_bush" => StuckKind::SweetBerry,
        "powder_snow" => StuckKind::PowderSnow,
        "cobweb" => StuckKind::Cobweb,
        _ => StuckKind::None,
    }
}

/// Table dense `état -> StuckKind`, construite une fois après chargement du
/// registre : `Entity.checkInsideBlocks` appelle `makeStuckInBlock` pour
/// chaque cellule de l'AABB à chaque tick du joueur et des mobs ; le chemin
/// chaud évite `block_of_state` + `block_name` + comparaisons de chaînes.
static STUCK_KIND_TABLE: OnceLock<Vec<u8>> = OnceLock::new();

#[inline]
fn stuck_kind_of_state(state: u16) -> StuckKind {
    if let Some(table) = STUCK_KIND_TABLE.get() {
        if let Some(&kind) = table.get(state as usize) {
            return match kind {
                1 => StuckKind::SweetBerry,
                2 => StuckKind::PowderSnow,
                3 => StuckKind::Cobweb,
                _ => StuckKind::None,
            };
        }
    }
    if is_installed() {
        let count = crate::world::block::state_count();
        if count > 0 {
            let table = STUCK_KIND_TABLE.get_or_init(|| {
                (0..count)
                    .map(|s| stuck_kind_slow(s as u16) as u8)
                    .collect()
            });
            if let Some(&kind) = table.get(state as usize) {
                return match kind {
                    1 => StuckKind::SweetBerry,
                    2 => StuckKind::PowderSnow,
                    3 => StuckKind::Cobweb,
                    _ => StuckKind::None,
                };
            }
        }
    }
    stuck_kind_slow(state)
}

/// Variante état de bloc de [`stuck_multiplier_for_block`].
#[inline]
pub fn stuck_multiplier_for_state(
    state: u16,
    is_living: bool,
    is_fox_or_bee: bool,
    feet_block_is_powder_snow: bool,
) -> Option<Vector3<f32>> {
    match stuck_kind_of_state(state) {
        StuckKind::SweetBerry if is_living && !is_fox_or_bee => {
            Some(SWEET_BERRY_BUSH_STUCK_SPEED)
        }
        StuckKind::PowderSnow if !is_living || feet_block_is_powder_snow => {
            Some(POWDER_SNOW_STUCK_SPEED)
        }
        StuckKind::Cobweb => Some(COBWEB_STUCK_SPEED),
        _ => None,
    }
}

/// Parcourt les cellules de l'AABB (mêmes bornes que `Entity.checkInsideBlocks` :
/// `+1e-7` aux min, `-1e-7` aux max, ordre x/y/z croissant) et renvoie le
/// **dernier** facteur `makeStuckInBlock` rencontré (Vanilla : chaque
/// `entityInside` écrase `stuckSpeedMultiplier`).
pub fn stuck_multiplier_in_aabb(
    world: &World,
    aabb: &Aabb,
    feet: Pos,
    is_living: bool,
    is_fox_or_bee: bool,
) -> Option<Vector3<f32>> {
    let feet_state = world.get_state_world(feet.0, feet.1, feet.2);
    let feet_is_powder_snow = stuck_kind_of_state(feet_state) == StuckKind::PowderSnow;
    let x0 = (aabb.min.x as f64 + 1.0e-7).floor() as i32;
    let y0 = (aabb.min.y as f64 + 1.0e-7).floor() as i32;
    let z0 = (aabb.min.z as f64 + 1.0e-7).floor() as i32;
    let x1 = (aabb.max.x as f64 - 1.0e-7).floor() as i32;
    let y1 = (aabb.max.y as f64 - 1.0e-7).floor() as i32;
    let z1 = (aabb.max.z as f64 - 1.0e-7).floor() as i32;
    let mut result = None;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let state = world.get_state_world(x, y, z);
                if let Some(factor) = stuck_multiplier_for_state(
                    state,
                    is_living,
                    is_fox_or_bee,
                    feet_is_powder_snow,
                ) {
                    result = Some(factor);
                }
            }
        }
    }
    result
}

/// `Entity.move` : si `stuckSpeedMultiplier.lengthSqr() > 1.0E-7D`, multiplie
/// le déplacement (`delta`) par le facteur puis remet le facteur à zéro
/// (l'appelant remet aussi `deltaMovement` à zéro, comme Vanilla). Renvoie
/// vrai si le facteur a été consommé.
pub fn consume_stuck_speed(delta: &mut Vector3<f32>, stuck: &mut Vector3<f32>) -> bool {
    if stuck.x * stuck.x + stuck.y * stuck.y + stuck.z * stuck.z > STUCK_SPEED_EPSILON {
        delta.x *= stuck.x;
        delta.y *= stuck.y;
        delta.z *= stuck.z;
        *stuck = Vector3::new(0.0, 0.0, 0.0);
        true
    } else {
        false
    }
}

/// `PowderSnowBlock.entityInside` : détruit le bloc de poudreuse traversé si
/// l'entité est en feu, que `mobGriefing` est vrai ou qu'elle est le joueur
/// (`entity instanceof Player`), et que `entity.mayInteract(level, pos)`.
pub fn powder_snow_breaks_on_fire(
    is_on_fire: bool,
    is_player: bool,
    mob_griefing: bool,
    may_interact: bool,
) -> bool {
    is_on_fire && (mob_griefing || is_player) && may_interact
}

/// `HoneyBlock.isSlidingDown` (1.20.1) : l'entité glisse le long du bloc de
/// miel quand elle n'est pas au sol, que son `y` n'est pas au-dessus du
/// dessus du bloc (`y > by + 0.9375 - 1e-7`), que sa vitesse verticale est
/// `< -0.08` et qu'elle est assez décentrée (`|x - (bx + 0.5)|` ou `|z -
/// (bz + 0.5)|` > `0.4375 + bbWidth / 2`).
pub fn honey_slide_is_sliding_down(
    block: (i32, i32, i32),
    position: [f32; 3],
    velocity_y: f32,
    on_ground: bool,
    bb_width: f32,
) -> bool {
    if on_ground {
        return false;
    }
    let (bx, by, bz) = block;
    let py = position[1] as f64;
    if py > by as f64 + 0.9375 - 1.0e-7 {
        return false;
    }
    if (velocity_y as f64) >= -0.08 {
        return false;
    }
    let dx = ((bx as f64 + 0.5) - position[0] as f64).abs();
    let dz = ((bz as f64 + 0.5) - position[2] as f64).abs();
    let limit = 0.4375 + (bb_width as f64) / 2.0;
    dx + 1.0e-7 > limit || dz + 1.0e-7 > limit
}

/// `HoneyBlock.doSlideMovement` : clampe la chute à `-0.05` (en réduisant
/// aussi les composantes horizontales proportionnellement quand la vitesse
/// verticale est `< -0.13`, `d0 = -0.05 / vy`) et remet `fallDistance` à 0.
pub fn honey_slide_movement(velocity: &mut Vector3<f32>, fall_distance: &mut f32) {
    let vy = velocity.y as f64;
    if vy < -0.13 {
        let d0 = -0.05 / vy;
        velocity.x = (velocity.x as f64 * d0) as f32;
        velocity.y = -0.05;
        velocity.z = (velocity.z as f64 * d0) as f32;
    } else {
        velocity.y = -0.05;
    }
    *fall_distance = 0.0;
}

/// `HoneyBlock.maybeDoSlideEffects` : deux tirages `RandomSource.nextInt(5)`
/// indépendants (son, puis particules côté serveur). Renvoie
/// `(jouer_le_son, émettre_5_particules_bloc)`.
///
/// Vanilla n'appelle ces tirages que si l'entité est une `LivingEntity`, un
/// wagonnet, un TNT amorcé ou un bateau (`doesEntityDoHoneyBlockSlideEffects`).
#[inline]
pub fn honey_slide_effect_rolls(sound_roll: u32, particle_roll: u32) -> (bool, bool) {
    (sound_roll == 0, particle_roll == 0)
}

/// `Entity.checkInsideBlocks` → `HoneyBlock.entityInside` pour une entité
/// quelconque (objets, orbes d'XP, blocs tombants, wagonnets, bateaux, TNT) :
/// balaie la boîte englobante `min..max` avec l'epsilon `1e-7` de Vanilla et,
/// dès qu'une cellule de miel satisfait `isSlidingDown`, applique
/// `doSlideMovement` (vitesse verticale clampée à `-0.05`, horizontale
/// réduite si `vy < -0.13`) et remet `fall_distance` à zéro s'il est fourni.
///
/// Comme la version mobs, un seul `doSlideMovement` par tick est appliqué
/// (idempotent) ; les tirages d'effets (`maybeDoSlideEffects`) restent à la
/// charge de l'appelant, qui seul sait si l'espèce est éligible
/// (`LivingEntity`/wagonnet/TNT/bateau).
pub fn entity_inside_honey_slide(
    world: &World,
    min: [f32; 3],
    max: [f32; 3],
    position: [f32; 3],
    on_ground: bool,
    bb_width: f32,
    velocity: &mut Vector3<f32>,
    fall_distance: Option<&mut f32>,
) -> bool {
    if on_ground {
        return false;
    }
    let x0 = (min[0] as f64 + 1.0e-7).floor() as i32;
    let y0 = (min[1] as f64 + 1.0e-7).floor() as i32;
    let z0 = (min[2] as f64 + 1.0e-7).floor() as i32;
    let x1 = (max[0] as f64 - 1.0e-7).floor() as i32;
    let y1 = (max[1] as f64 - 1.0e-7).floor() as i32;
    let z1 = (max[2] as f64 - 1.0e-7).floor() as i32;
    let mut sliding = false;
    'scan: for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let state = world.get_state_world(x, y, z);
                if inside_state_flags(state) & INSIDE_HONEY == 0 {
                    continue;
                }
                if honey_slide_is_sliding_down(
                    (x, y, z),
                    position,
                    velocity.y,
                    on_ground,
                    bb_width,
                ) {
                    sliding = true;
                    break 'scan;
                }
            }
        }
    }
    if sliding {
        match fall_distance {
            Some(fall) => honey_slide_movement(velocity, fall),
            None => {
                let mut fall = 0.0;
                honey_slide_movement(velocity, &mut fall);
            }
        }
    }
    sliding
}

/// Drapeaux d'un état de bloc pour `Entity.checkInsideBlocks` (joueur et
/// mobs) : la boucle chaude appelait `block_name` + une longue chaîne de
/// `match`/`property` pour chaque cellule de l'AABB à chaque tick. Une table
/// dense par état précalcule ces classifications une fois après chargement du
/// registre ; les variantes rares (chaudron, feu de camp, dripleaf) sont
/// résolues par le même jeu de drapeaux, puis l'appelant garde ses tests de
/// contenu/état (position, `LIT`, `tilt`) comme en Vanilla.
pub const INSIDE_WATER: u16 = 1 << 0;
/// `BubbleColumnBlock.entityInside` (`bubble_column`).
pub const INSIDE_BUBBLE_COLUMN: u16 = 1 << 1;
/// Bloc `lava` (fluide de lave).
pub const INSIDE_LAVA: u16 = 1 << 2;
/// `fire` / `soul_fire` (`BlockTags.FIRE`).
pub const INSIDE_FIRE: u16 = 1 << 3;
/// `CactusBlock.entityInside`.
pub const INSIDE_CACTUS: u16 = 1 << 4;
/// `PowderSnowBlock.entityInside`.
pub const INSIDE_POWDER_SNOW: u16 = 1 << 5;
/// `LayeredCauldronBlock.entityInside` (`water_cauldron`).
pub const INSIDE_WATER_CAULDRON: u16 = 1 << 6;
/// `LayeredCauldronBlock.entityInside` (`powder_snow_cauldron`).
pub const INSIDE_POWDER_SNOW_CAULDRON: u16 = 1 << 7;
/// `LavaCauldronBlock.entityInside` (`lava_cauldron`).
pub const INSIDE_LAVA_CAULDRON: u16 = 1 << 8;
/// `SweetBerryBushBlock.entityInside` avec `age > 0` (épines).
pub const INSIDE_SWEET_BERRY_AGED: u16 = 1 << 9;
/// `WitherRoseBlock.entityInside`.
pub const INSIDE_WITHER_ROSE: u16 = 1 << 10;
/// `CampfireBlock.entityInside` (`campfire`/`soul_campfire`, `lit` testé par
/// `campfire::entity_inside_burn`).
pub const INSIDE_CAMPFIRE: u16 = 1 << 11;
/// `BigDripleafBlock.entityInside` avec `tilt == none` (feuille à plat).
pub const INSIDE_BIG_DRIPLEAF_NONE: u16 = 1 << 12;
/// `HoneyBlock.entityInside` (glissement le long du bloc de miel).
pub const INSIDE_HONEY: u16 = 1 << 13;

/// Calcul direct des drapeaux `inside_state_flags` (référence exhaustive des
/// tests et repli avant installation du registre).
fn inside_state_flags_direct(state: u16) -> u16 {
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    let mut flags = 0u16;
    if crate::world::fluid::is_water_state(state)
        || name == "water"
        || name == "bubble_column"
    {
        flags |= INSIDE_WATER;
    }
    match name {
        "bubble_column" => flags |= INSIDE_BUBBLE_COLUMN,
        "lava" => flags |= INSIDE_LAVA,
        "fire" | "soul_fire" => flags |= INSIDE_FIRE,
        "cactus" => flags |= INSIDE_CACTUS,
        "powder_snow" => flags |= INSIDE_POWDER_SNOW,
        "water_cauldron" => flags |= INSIDE_WATER_CAULDRON,
        "powder_snow_cauldron" => flags |= INSIDE_POWDER_SNOW_CAULDRON,
        "lava_cauldron" => flags |= INSIDE_LAVA_CAULDRON,
        "sweet_berry_bush" => {
            if property(state, "age")
                .and_then(|v| v.parse::<u8>().ok())
                .is_some_and(|age| age > 0)
            {
                flags |= INSIDE_SWEET_BERRY_AGED;
            }
        }
        "wither_rose" => flags |= INSIDE_WITHER_ROSE,
        "campfire" | "soul_campfire" => flags |= INSIDE_CAMPFIRE,
        "big_dripleaf" => {
            if property(state, "tilt") == Some("none") {
                flags |= INSIDE_BIG_DRIPLEAF_NONE;
            }
        }
        "honey_block" => flags |= INSIDE_HONEY,
        _ => {}
    }
    flags
}

/// Table dense `état → drapeaux` des blocs traversés par une entité.
static INSIDE_FLAGS_TABLE: OnceLock<Vec<u16>> = OnceLock::new();

/// Drapeaux `Entity.checkInsideBlocks` d'un **état** (lecture dense).
#[inline]
pub fn inside_state_flags(state: u16) -> u16 {
    if let Some(table) = INSIDE_FLAGS_TABLE.get() {
        if let Some(&flags) = table.get(state as usize) {
            return flags;
        }
    }
    if is_installed() {
        let count = crate::world::block::state_count();
        if count > 0 {
            let table = INSIDE_FLAGS_TABLE.get_or_init(|| {
                (0..count)
                    .map(|s| inside_state_flags_direct(s as u16))
                    .collect()
            });
            if let Some(&flags) = table.get(state as usize) {
                return flags;
            }
        }
    }
    inside_state_flags_direct(state)
}

// ─────────────────────────────── Lumière ─────────────────────────────────────

/// Un bloc occulte-t-il le ciel ?
///
/// Registre de rendu s'il est installé (`opaque` : air/eau/verre/feuilles ne
/// bloquent pas) ; repli sur la boîte de collision sinon (tests sans rendu).
fn blocks_sky(block: u16) -> bool {
    if crate::registry::is_ready() {
        crate::registry::is_opaque(block)
    } else {
        crate::minecraft_data::collision_boxes(block)
            .map(|boxes| !boxes.is_empty())
            .unwrap_or(false)
    }
}

/// La colonne au-dessus de `pos` (dans le chunk, jusqu'au sommet) est-elle
/// ouverte au ciel ? Un chunk non chargé → faux (repli sûr).
pub fn sky_open(world: &World, pos: Pos) -> bool {
    let (x, y, z) = pos;
    if y + 1 >= CHUNK_SIZE_Y as i32 {
        return true;
    }
    let cx = x.div_euclid(16);
    let cz = z.div_euclid(16);
    let Some(arc) = world.get_chunk(cx, cz) else {
        return false;
    };
    let Ok(chunk) = arc.lock() else {
        return false;
    };
    let lx = x.rem_euclid(16) as usize;
    let lz = z.rem_euclid(16) as usize;
    // Parcours **descendant** depuis le sommet en sautant les sections 16³
    // vides : le premier bloc occultant trouvé est le plus haut de la colonne.
    // S'il est sous `y` (aucun bloc au-dessus), la colonne est ouverte ; s'il
    // est au-dessus, elle est fermée. Équivalent exact de la montée
    // `(y+1)..CHUNK_SIZE_Y` précédente, sans balayer tout l'air au-dessus du
    // relief à chaque appel (précipitation, particules de pluie).
    for sy in (0..CHUNK_SIZE_Y / 16).rev() {
        let base = sy * 16;
        if base + 16 <= y as usize {
            // Toutes les sections restantes sont sous `y` : rien au-dessus.
            return true;
        }
        if chunk.section_is_empty(sy) {
            continue;
        }
        for ly in (base..base + 16).rev() {
            if blocks_sky(chunk.get_block(lx, ly, lz)) {
                return ly as i32 <= y;
            }
        }
    }
    true
}

/// Vrai si la lumière du chunk contenant `pos` est déjà initialisée
/// (`Chunk::light_init`). Sinon les accesseurs retombent sur l'approximation
/// de repli documentée de ce module.
fn chunk_light_ready(world: &World, pos: Pos) -> bool {
    let cx = pos.0.div_euclid(16);
    let cz = pos.2.div_euclid(16);
    let Some(arc) = world.get_chunk(cx, cz) else {
        return false;
    };
    let ready = match arc.lock() {
        Ok(chunk) => chunk.light_init(),
        Err(_) => false,
    };
    ready
}

/// `Level.getSkyDarken()` approché par le drapeau jour/nuit (`set_daytime`) :
/// 0 le jour, 11 la nuit (le ciel de 15 tombe alors à 4).
pub fn sky_darken() -> u8 {
    if daytime() {
        0
    } else {
        11
    }
}

/// `Level.getBrightness(LightLayer.BLOCK, pos)` : lumière des blocs (0..15)
/// lue dans le moteur de lumière ; 0 tant que le chunk n'est pas éclairé.
pub fn block_light_at(world: &World, pos: Pos) -> u8 {
    if !chunk_light_ready(world, pos) {
        return 0;
    }
    crate::world::chunk::light::block_light_of(world.get_light_world(pos.0, pos.1, pos.2))
}

/// `Level.getBrightness(LightLayer.SKY, pos)` : lumière du ciel (0..15).
/// Repli non éclairé : 15 si la dimension a un ciel et que la colonne est
/// ouverte au ciel, 0 sinon.
pub fn sky_light_at(world: &World, pos: Pos) -> u8 {
    if chunk_light_ready(world, pos) {
        return crate::world::chunk::light::sky_light_of(
            world.get_light_world(pos.0, pos.1, pos.2),
        );
    }
    if !world.dimension.has_skylight()
        || blocks_sky(world.get_block_world(pos.0, pos.1, pos.2))
        || !sky_open(world, pos)
    {
        return 0;
    }
    15
}

/// `LevelReader.getRawBrightness(pos, 0)` : max(lumière des blocs, lumière du
/// ciel sans assombrissement).
pub fn raw_brightness_at(world: &World, pos: Pos) -> u8 {
    block_light_at(world, pos).max(sky_light_at(world, pos))
}

/// `LevelReader.getMaxLocalRawBrightness(pos)` :
/// `getRawBrightness(pos, getSkyDarken())` = max(bloc, ciel − assombrissement).
pub fn max_local_raw_brightness(world: &World, pos: Pos) -> u8 {
    let sky = sky_light_at(world, pos).saturating_sub(sky_darken());
    block_light_at(world, pos).max(sky)
}

/// Ancien nom de [`max_local_raw_brightness`] (compatibilité des appelants).
pub fn light_at(world: &World, pos: Pos) -> u8 {
    max_local_raw_brightness(world, pos)
}

// ─────────────────────────── Blocs et pré-filtre ─────────────────────────────

/// Bloc `ice`.
fn ice_block() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| crate::minecraft_data::id_by_name("ice").unwrap_or(0))
}

/// Bloc `snow` (couche).
fn snow_block() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| crate::minecraft_data::id_by_name("snow").unwrap_or(0))
}

/// Bloc `farmland`.
fn farmland_block() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| crate::minecraft_data::id_by_name("farmland").unwrap_or(0))
}

/// Bloc `dirt_path`.
fn dirt_path_block() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| crate::minecraft_data::id_by_name("dirt_path").unwrap_or(0))
}

fn is_farmland_or_path_block(block: u16) -> bool {
    block == farmland_block() || block == dirt_path_block()
}

/// Vrai si `block` est un bloc d'environnement à random tick.
pub fn is_environment_block(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "ice"
            | "snow"
            | "farmland"
            | "grass_block"
            | "mycelium"
            | "crimson_nylium"
            | "warped_nylium"
    )
}

/// Pré-filtre par palette du passage de random ticks.
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: OnceLock<Vec<u16>> = OnceLock::new();
    if !is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        [
            "ice",
            "snow",
            "farmland",
            "grass_block",
            "mycelium",
            "crimson_nylium",
            "warped_nylium",
        ]
            .iter()
            .filter_map(|n| crate::minecraft_data::id_by_name(n))
            .collect()
    })
}

/// Random tick monde d'un bloc d'environnement (dispatch par bloc).
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    match crate::minecraft_data::block_name(block_of_state(state)) {
        "ice" => melt_ice(world, pos),
        "snow" => melt_snow(world, pos),
        "farmland" => tick_farmland(world, pos),
        "grass_block" | "mycelium" => tick_grass(world, pos, rng),
        "crimson_nylium" | "warped_nylium" => tick_nylium(world, pos),
        _ => Vec::new(),
    }
}

// ───────────────────────────── Glace / neige ─────────────────────────────────

/// `IceBlock.randomTick` + `melt` : lumière > 11 → eau source (retrait en
/// dimension ultra-chaude, `dimensionType().ultraWarm()` = Nether).
pub fn melt_ice(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if block_of_state(state) != ice_block() {
        return dirty;
    }
    // `IceBlock.randomTick` : `getBrightness(LightLayer.BLOCK, pos) >
    // 11 - state.getLightBlock(level, pos)`.
    let filter = crate::world::chunk::light::state_light_filter(state);
    if block_light_at(world, pos) > 11u8.saturating_sub(filter) {
        if world.dimension == crate::world::gen::dimension::Dimension::Nether {
            edit_world(world, pos, crate::world::chunk::BLOCK_AIR, &mut dirty);
        } else {
            edit_world(
                world,
                pos,
                crate::world::fluid::fluid_source_state(FluidKind::Water),
                &mut dirty,
            );
        }
    }
    dirty
}

/// `SnowLayerBlock.randomTick` : lumière > 11 → le bloc de couche est retiré
/// (Vanilla retire la couche entière).
pub fn melt_snow(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if block_of_state(state) != snow_block() {
        return dirty;
    }
    // `SnowLayerBlock.randomTick` : `getBrightness(LightLayer.BLOCK, pos) > 11`
    // puis `dropResources(state, pos)` avant le retrait.
    if block_light_at(world, pos) > 11 {
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, crate::world::chunk::BLOCK_AIR, &mut dirty);
    }
    dirty
}

// ──────────────────────────────── Farmland ───────────────────────────────────

/// `FarmBlock.isNearWater` : eau (source ou qui coule) dans
/// `pos(-4, 0, -4)..=pos(4, 1, 4)`.
fn is_near_water(world: &World, pos: Pos) -> bool {
    for dy in 0..=1 {
        for dx in -4..=4 {
            for dz in -4..=4 {
                let state = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
                if fluid_of_state(state) == Some(FluidKind::Water) {
                    return true;
                }
            }
        }
    }
    false
}

/// `#minecraft:maintains_farmland` (liste officielle 1.20.1 : cultures et
/// tiges, attachées comprises).
fn maintains_farmland(state: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "wheat"
            | "carrots"
            | "potatoes"
            | "beetroots"
            | "pumpkin_stem"
            | "melon_stem"
            | "attached_pumpkin_stem"
            | "attached_melon_stem"
    )
}

/// `FarmBlock.randomTick` : hydratation à 7 près de l'eau / sous la pluie,
/// séchage sinon, retour en terre si sec et sans culture au-dessus.
pub fn tick_farmland(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if block_of_state(state) != farmland_block() {
        return dirty;
    }
    let moisture = property(state, "moisture")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    let above = (pos.0, pos.1 + 1, pos.2);
    if !is_near_water(world, pos) && !is_raining_at(world, above) {
        if moisture > 0 {
            let value = (moisture - 1).to_string();
            if let Some(next) = state_with_over(state, &[("moisture", value.as_str())]) {
                edit_world(world, pos, next, &mut dirty);
            }
        } else if !maintains_farmland(world.get_state_world(above.0, above.1, above.2)) {
            edit_world(world, pos, default_state(BLOCK_DIRT), &mut dirty);
        }
    } else if moisture < 7 {
        if let Some(next) = state_with_over(state, &[("moisture", "7")]) {
            edit_world(world, pos, next, &mut dirty);
        }
    }
    dirty
}

/// `BlockState.isSolid` / `legacySolid` (1.20.1) : forme de collision non vide
/// dont les dimensions moyennes `(x+y+z)/3 >= 35/48` ou la hauteur `y >= 1`
/// (`forceSolidOn`/`forceSolidOff` ne concernent aucun bloc de ce test).
pub fn is_legacy_solid_state(state: u16) -> bool {
    // Lecture directe de la tranche `'static` (aucune `Vec` par appel : le
    // voisinage de farmland/chemin appelle `can_survive` à chaque mise à jour).
    let block = block_of_state(state);
    let boxes: &[[f32; 6]] = crate::minecraft_data::block_by_id(block)
        .and_then(|info| info.state_boxes(state))
        .or_else(|| crate::minecraft_data::collision_boxes(block))
        .unwrap_or(&[]);
    if boxes.is_empty() {
        return false;
    }
    let (mut min_x, mut min_y, mut min_z) = (f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y, mut max_z) = (f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for b in boxes {
        min_x = min_x.min(b[0]);
        min_y = min_y.min(b[1]);
        min_z = min_z.min(b[2]);
        max_x = max_x.max(b[3]);
        max_y = max_y.max(b[4]);
        max_z = max_z.max(b[5]);
    }
    let size_x = max_x - min_x;
    let size_y = max_y - min_y;
    let size_z = max_z - min_z;
    let avg = (size_x + size_y + size_z) / 3.0;
    avg >= 0.729_166_7 || size_y >= 1.0
}

/// `FarmBlock.canSurvive` / `DirtPathBlock.canSurvive` : le bloc au-dessus
/// n'est pas solide, ou est une barrière (`fence_gate`) ou un piston mobile
/// (`moving_piston`).
pub fn can_survive(world: &World, pos: Pos) -> bool {
    let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
    let name = crate::minecraft_data::block_name(block_of_state(above));
    if name == "fence_gate" || name.ends_with("_fence_gate") || name == "moving_piston" {
        return true;
    }
    !is_legacy_solid_state(above)
}

/// `FarmBlock.updateShape` / `DirtPathBlock.updateShape` : si un bloc solide
/// est au-dessus, planifie un tick à 1 tick (`scheduleTick(pos, this, 1)`).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if is_farmland_or_path_block(block) && !can_survive(world, pos) {
        world.schedule_block_tick(pos, block, 1, crate::world::tick::TickPriority::Normal);
    }
    Vec::new()
}

/// Tick planifié de `FarmBlock` / `DirtPathBlock` : `turnToDirt`.
pub fn scheduled_tick(world: &mut World, pos: Pos, block: u16) -> Vec<ChunkKey> {
    if block == farmland_block() {
        if can_survive(world, pos) {
            return Vec::new();
        }
        turn_to_dirt(world, pos)
    } else if block == dirt_path_block() {
        // `DirtPathBlock.tick` appelle `FarmBlock.turnToDirt` sans revérifier
        // `canSurvive`.
        turn_to_dirt(world, pos)
    } else {
        Vec::new()
    }
}

/// `FarmBlock.turnToDirt` : farmland / chemin → terre (les cultures au-dessus
/// ne sont pas retirées par ce module ; l'appelant peut les casser).
pub fn turn_to_dirt(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if is_farmland_or_path_block(block_of_state(state)) {
        let dirt = default_state(BLOCK_DIRT);
        // `FarmBlock.turnToDirt` : `pushEntitiesUp(state, dirt)`.
        crate::world::block::push_entities_up(world, pos, state, dirt);
        edit_world(world, pos, dirt, &mut dirty);
    }
    dirty
}

/// `FarmBlock.fallOn` : une entité vivante qui tombe de plus de 0,5 bloc
/// (`random < fall_distance - 0.5`) et dont le volume `largeur² × hauteur` est
/// supérieur à 0,512 tasse le farmland en terre. Le joueur est toujours
/// autorisé, les mobs seulement si `mob_griefing` est vrai (paramètre
/// `mob_griefing`, Vanilla `RULE_MOBGRIEFING`).
///
/// Sans entités dans ce module, l'app branche son `fallOn` ici ; renvoie les
/// chunks modifiés (vide si la condition ou le tirage échoue).
pub fn try_trample_farmland(
    world: &mut World,
    pos: Pos,
    fall_distance: f32,
    is_living: bool,
    is_player: bool,
    mob_griefing: bool,
    width: f32,
    height: f32,
    rng: &mut u32,
) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if block_of_state(state) != farmland_block() {
        return Vec::new();
    }
    if !is_living
        || fall_distance <= 0.5
        || (!is_player && !mob_griefing)
        || width * width * height <= 0.512
        || rand01(rng) >= fall_distance - 0.5
    {
        return Vec::new();
    }
    turn_to_dirt(world, pos)
}

// ─────────────────────────────── Nylium ──────────────────────────────────────

/// `NyliumBlock.canBeNylium` : `LightEngine.getLightBlockInto(level, nylium,
/// pos, above, abovePos, UP, above.getLightBlock(level, abovePos)) < 15`.
/// Un bloc au-dessus occultant (filtre 15) fait repasser le nylium en
/// netherrack ; l'air ou un bloc translucide le laisse en place.
fn can_be_nylium(world: &World, pos: Pos) -> bool {
    let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
    crate::world::chunk::light::state_light_filter(above) < 15
}

/// `NyliumBlock.randomTick` : retour en `netherrack` si `canBeNylium` est faux.
pub fn tick_nylium(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "crimson_nylium" | "warped_nylium"
    ) {
        return dirty;
    }
    if !can_be_nylium(world, pos) {
        let netherrack = crate::minecraft_data::id_by_name("netherrack")
            .map(default_state)
            .unwrap_or(crate::world::chunk::BLOCK_STONE);
        edit_world(world, pos, netherrack, &mut dirty);
    }
    dirty
}

// ─────────────────────────────── Herbe / mycelium ────────────────────────────

/// `SpreadingSnowyDirtBlock.canBeGrass` approché : une couche de neige
/// (`layers == 1`) au-dessus → vrai ; une eau pleine (`amount == 8`) → faux ;
/// sinon la lumière approchée à la position (le bloc au-dessus occulte le
/// ciel ou non) doit rester ≥ 4 (seuil documenté, cf. doc de module).
fn can_be_grass(world: &World, pos: Pos) -> bool {
    let above = (pos.0, pos.1 + 1, pos.2);
    let state = world.get_state_world(above.0, above.1, above.2);
    let block = block_of_state(state);
    if block == snow_block() && property(state, "layers") == Some("1") {
        return true;
    }
    if fluid_of_state(state) == Some(FluidKind::Water) && state_amount(state) == 8 {
        return false;
    }
    // `LightEngine.getLightBlockInto(..., UP, aboveState.getLightBlock)` :
    // l'occultation pleine du bloc au-dessus (filtre 15) tue l'herbe ; un sol
    // sombre sous un toit mais dégagé au-dessus la laisse vivre.
    crate::world::chunk::light::state_light_filter(state) < 15
}

/// `canPropagate` : `canBeGrass` sur la cible et pas d'eau (même partielle)
/// au-dessus d'elle.
fn can_propagate(world: &World, pos: Pos) -> bool {
    let above = (pos.0, pos.1 + 1, pos.2);
    let state = world.get_state_world(above.0, above.1, above.2);
    can_be_grass(world, pos) && fluid_of_state(state) != Some(FluidKind::Water)
}

/// `SpreadingSnowyDirtBlock.randomTick` : retour en terre si `canBeGrass` est
/// faux ; sinon extension (lumière ≥ 9 au-dessus, 4 tentatives) aux terres
/// voisines, avec la propriété `snowy` recalculée (neige au-dessus).
pub fn tick_grass(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !matches!(
        crate::minecraft_data::block_name(block),
        "grass_block" | "mycelium"
    ) {
        return dirty;
    }
    if !can_be_grass(world, pos) {
        edit_world(world, pos, default_state(BLOCK_DIRT), &mut dirty);
        return dirty;
    }
    let above = (pos.0, pos.1 + 1, pos.2);
    if max_local_raw_brightness(world, above) >= 9 {
        for _ in 0..4 {
            let dx = rand_int(rng, 3) as i32 - 1;
            let dy = rand_int(rng, 5) as i32 - 3;
            let dz = rand_int(rng, 3) as i32 - 1;
            let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
            if block_of_state(world.get_state_world(target.0, target.1, target.2)) != BLOCK_DIRT {
                continue;
            }
            if !can_propagate(world, target) {
                continue;
            }
            let snowy = crate::minecraft_data::block_name(block_of_state(world.get_state_world(
                target.0,
                target.1 + 1,
                target.2,
            ))) == "snow";
            let snowy = if snowy { "true" } else { "false" };
            if let Some(next) = state_with(block, &[("snowy", snowy)]) {
                edit_world(world, target, next, &mut dirty);
            }
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{random_tick_dispatch, state_with, RandomTickKind};
    use crate::world::chunk::{
        Chunk, BLOCK_AIR, BLOCK_OAK_LEAVES, BLOCK_SNOW, BLOCK_STONE, BLOCK_TORCH, BLOCK_WATER,
        BLOCK_WHEAT,
    };
    use crate::world::fluid::fluid_source_state;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// La table dense `état → drapeaux checkInsideBlocks` est exhaustivement
    /// équivalente au calcul direct sur tous les états du registre et hors
    /// registre.
    #[test]
    fn drapeaux_etats_traverses_equivalents_au_calcul_direct() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 1000, "registre d'états attendu, obtenu {count}");
        for s in 0..count as u32 {
            let state = s as u16;
            assert_eq!(
                inside_state_flags(state),
                inside_state_flags_direct(state),
                "état {state}"
            );
        }
        for state in [u16::MAX, count as u16, count as u16 + 17] {
            assert_eq!(
                inside_state_flags(state),
                inside_state_flags_direct(state),
                "hors registre {state}"
            );
        }
    }

    /// Sémantique des drapeaux sur les familles Vanilla (âge des baies,
    /// `tilt` du dripleaf, eau/lave, chaudrons, campfire).
    #[test]
    fn drapeaux_etats_traverses_familles_vanilla() {
        data();
        let state = |name: &str, extra: &[(&str, &str)]| -> u16 {
            let id = crate::minecraft_data::id_by_name(name)
                .unwrap_or_else(|| panic!("bloc {name}"));
            let st = if extra.is_empty() {
                default_state(id)
            } else {
                state_with(id, extra).unwrap_or_else(|| panic!("état {name} {extra:?}"))
            };
            st
        };
        assert_eq!(inside_state_flags(state("stone", &[])), 0);
        assert!(inside_state_flags(state("water", &[])) & INSIDE_WATER != 0);
        let bubble = state("bubble_column", &[]);
        let bf = inside_state_flags(bubble);
        assert!(bf & INSIDE_WATER != 0 && bf & INSIDE_BUBBLE_COLUMN != 0);
        assert!(inside_state_flags(state("lava", &[])) & INSIDE_LAVA != 0);
        assert!(inside_state_flags(state("soul_fire", &[])) & INSIDE_FIRE != 0);
        assert!(inside_state_flags(state("cactus", &[])) & INSIDE_CACTUS != 0);
        assert!(
            inside_state_flags(state("powder_snow", &[])) & INSIDE_POWDER_SNOW != 0
        );
        assert!(
            inside_state_flags(state("water_cauldron", &[("level", "2")]))
                & INSIDE_WATER_CAULDRON
                != 0
        );
        assert!(
            inside_state_flags(state("powder_snow_cauldron", &[("level", "1")]))
                & INSIDE_POWDER_SNOW_CAULDRON
                != 0
        );
        assert!(
            inside_state_flags(state("lava_cauldron", &[])) & INSIDE_LAVA_CAULDRON
                != 0
        );
        assert!(
            inside_state_flags(state("sweet_berry_bush", &[("age", "0")]))
                & INSIDE_SWEET_BERRY_AGED
                == 0
        );
        assert!(
            inside_state_flags(state("sweet_berry_bush", &[("age", "3")]))
                & INSIDE_SWEET_BERRY_AGED
                != 0
        );
        assert!(inside_state_flags(state("wither_rose", &[])) & INSIDE_WITHER_ROSE != 0);
        assert!(inside_state_flags(state("campfire", &[])) & INSIDE_CAMPFIRE != 0);
        assert!(inside_state_flags(state("soul_campfire", &[])) & INSIDE_CAMPFIRE != 0);
        assert!(
            inside_state_flags(state("big_dripleaf", &[("tilt", "none")]))
                & INSIDE_BIG_DRIPLEAF_NONE
                != 0
        );
        assert!(
            inside_state_flags(state("big_dripleaf", &[("tilt", "full")]))
                & INSIDE_BIG_DRIPLEAF_NONE
                == 0
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : classification `checkInsideBlocks`
    /// sur 12 états courants (pierre, air, herbe, eau, lave, sable, terre,
    /// feuilles, chêne, verre, neige, cactus), 2 000 000 d'appels : calcul direct
    /// (`block_name` + `match` + `property`) contre table dense.
    /// `cargo test --bin minecraft_rs --profile test bench_drapeaux_traverses -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_drapeaux_traverses() {
        data();
        let names = [
            "stone", "air", "grass_block", "water", "lava", "sand", "dirt",
            "oak_leaves", "oak_log", "glass", "snow", "cactus",
        ];
        let states: Vec<u16> = names
            .iter()
            .filter_map(|n| crate::minecraft_data::id_by_name(n).map(default_state))
            .collect();
        assert_eq!(states.len(), names.len());
        // Appel d'amorçage : construit la table avant la mesure.
        for &s in &states {
            std::hint::black_box(inside_state_flags(s));
        }
        let calls = 2_000_000usize;
        let run = |f: fn(u16) -> u16| -> (f64, usize) {
            let mut best = f64::INFINITY;
            let mut acc = 0usize;
            for _ in 0..3 {
                let t = std::time::Instant::now();
                for i in 0..calls {
                    let s = states[i % states.len()];
                    acc = acc.wrapping_add(f(std::hint::black_box(s)) as usize);
                }
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            (best, acc)
        };
        let (direct_ms, a) = run(inside_state_flags_direct);
        let (dense_ms, b) = run(inside_state_flags);
        std::hint::black_box((a, b));
        println!(
            "bench_drapeaux_traverses ({calls} appels) : direct {direct_ms:.2} ms → table dense {dense_ms:.2} ms (×{:.2})",
            direct_ms / dense_ms.max(1e-9)
        );
        assert!(dense_ms < direct_ms, "la table dense doit être plus rapide");
    }

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    /// Sol de pierre sous la ligne `y = 299` pour `x in ..` (supporte l'eau).
    fn stone_floor(world: &mut World, y: i32, x0: i32, x1: i32) {
        for x in x0..=x1 {
            world.set_block_world(x, y, 8, BLOCK_STONE);
        }
    }

    fn ice_state() -> u16 {
        crate::world::block::default_state(ice_block())
    }

    /// `FarmBlock`/`DirtPathBlock.updateShape`/`tick` : un bloc solide
    /// au-dessus planifie un tick à 1 tick qui retransforme en terre ; une
    /// barrière (`fence_gate`) ou un bloc non solide laisse survivre.
    #[test]
    fn farmland_et_dirt_path_retournent_en_terre_sous_un_bloc_solide() {
        data();
        set_raining(false);
        let farmland = state_with(farmland_block(), &[("moisture", "7")]).unwrap();
        let path = default_state(dirt_path_block());

        // Farmland sous pierre : tick planifié puis terre au tick suivant.
        let mut world = empty_world(11);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, farmland);
        assert!(can_survive(&world, (8, 300, 8)), "air au-dessus");
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        assert!(!can_survive(&world, (8, 300, 8)));
        neighbor_update(&mut world, (8, 300, 8));
        assert!(world.tick().contains(&(0, 0)), "le tick planifié change le bloc");
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_DIRT);

        // Dirt path sous pierre : retour en terre via le tick planifié.
        let mut world = empty_world(12);
        world.set_block_world(10, 299, 8, BLOCK_STONE);
        world.set_state_world(10, 300, 8, path);
        assert!(can_survive(&world, (10, 300, 8)));
        world.set_block_world(10, 301, 8, BLOCK_STONE);
        assert!(!can_survive(&world, (10, 300, 8)));
        neighbor_update(&mut world, (10, 300, 8));
        world.tick();
        assert_eq!(world.get_block_world(10, 300, 8), BLOCK_DIRT);

        // Barrière au-dessus : autorisée par `canSurvive`, pas de conversion.
        let gate = crate::minecraft_data::id_by_name("oak_fence_gate").unwrap();
        let mut world = empty_world(13);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, farmland);
        world.set_state_world(8, 301, 8, default_state(gate));
        assert!(can_survive(&world, (8, 300, 8)));
        assert!(neighbor_update(&mut world, (8, 300, 8)).is_empty());
        world.tick();
        assert_eq!(world.get_block_world(8, 300, 8), farmland_block());

        // Bloc non solide (neige fine) au-dessus : le farmland survit.
        let snow = state_with(BLOCK_SNOW, &[("layers", "1")]).unwrap();
        let mut world = empty_world(14);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, farmland);
        world.set_state_world(8, 301, 8, snow);
        assert!(can_survive(&world, (8, 300, 8)));
        world.tick();
        assert_eq!(world.get_block_world(8, 300, 8), farmland_block());
    }

    /// `IceBlock.randomTick` : la glace fond à la **lumière de bloc**
    /// (`blockLight > 11 - getLightBlock`), pas au soleil ; la nuit ou sous
    /// un toit sans source, elle reste.
    #[test]
    fn glace_fond_a_la_lumiere_de_bloc_et_pas_au_soleil() {
        data();
        set_daytime(true);
        set_raining(false);
        // Jour, ciel dégagé, aucune source : pas de fonte (Vanilla).
        let mut world = empty_world(1);
        world.flush_light();
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, ice_state());
        assert!(random_tick(&mut world, (8, 300, 8), &mut 7).is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), ice_block());

        // Nuit sans source : pas de fonte non plus.
        set_daytime(false);
        let mut world = empty_world(2);
        world.flush_light();
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, ice_state());
        assert!(random_tick(&mut world, (8, 300, 8), &mut 7).is_empty());
        set_daytime(true);

        // Torche voisine (lumière de bloc 13 > 11) : la glace fond en eau
        // source.
        let mut world = empty_world(3);
        world.flush_light();
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, ice_state());
        world.set_block_world(8, 300, 9, BLOCK_TORCH);
        let dirty = random_tick(&mut world, (8, 300, 8), &mut 7);
        assert_eq!(dirty, vec![(0, 0)]);
        let state = world.get_state_world(8, 300, 8);
        assert_eq!(fluid_of_state(state), Some(FluidKind::Water), "eau");
        assert_eq!(state_amount(state), 8, "eau source (level 0)");

        // Sous un toit sans source : pas de fonte.
        let mut world = empty_world(4);
        world.flush_light();
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, ice_state());
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        assert!(random_tick(&mut world, (8, 300, 8), &mut 7).is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), ice_block());
    }

    /// `SnowLayerBlock.randomTick` : la neige ne fond qu'à la lumière de bloc
    /// > 11 (pas au soleil), avec dépôt du butin (`dropResources`) au
    /// retrait.
    #[test]
    fn neige_fond_a_la_lumiere_de_bloc_et_pas_au_soleil() {
        data();
        set_daytime(true);
        let snow = state_with(BLOCK_SNOW, &[("layers", "3")]).unwrap();
        // Jour sans source : reste.
        let mut world = empty_world(4);
        world.flush_light();
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, snow);
        assert!(random_tick(&mut world, (8, 300, 8), &mut 7).is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_SNOW);

        // Torche voisine : fond et pousse le butin (butin en attente).
        let mut world = empty_world(5);
        world.flush_light();
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, snow);
        world.set_block_world(8, 300, 9, BLOCK_TORCH);
        assert_eq!(random_tick(&mut world, (8, 300, 8), &mut 7), vec![(0, 0)]);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
        assert!(
            world
                .pending_piston_drops
                .iter()
                .any(|(p, st)| *p == (8, 300, 8) && *st == snow),
            "dropResources de la couche de neige"
        );
        set_daytime(true);
    }

    /// Farmland : hydratation à 7 si de l'eau est à ≤ 4 blocs, sinon séchage
    /// d'un niveau puis retour en terre à 0.
    #[test]
    fn farmland_hydratation_et_sechage() {
        data();
        set_raining(false);
        let dry = state_with(farmland_block(), &[("moisture", "0")]).unwrap();

        // Eau à 3 blocs (dans la boîte 9×2×9) → moisture 7.
        let mut world = empty_world(6);
        stone_floor(&mut world, 299, 4, 12);
        world.set_state_world(8, 300, 8, dry);
        world.set_state_world(11, 300, 8, fluid_source_state(FluidKind::Water));
        assert_eq!(random_tick(&mut world, (8, 300, 8), &mut 7), vec![(0, 0)]);
        assert_eq!(
            property(world.get_state_world(8, 300, 8), "moisture"),
            Some("7")
        );
        // Borne : l'hydratation ne dépasse pas 7 et reste stable.
        assert!(random_tick(&mut world, (8, 300, 8), &mut 7).is_empty());
        assert_eq!(
            property(world.get_state_world(8, 300, 8), "moisture"),
            Some("7")
        );

        // Eau à 5 blocs (hors boîte) → séchage : 3 → 2.
        let mut world = empty_world(7);
        stone_floor(&mut world, 299, 4, 14);
        let wet3 = state_with(farmland_block(), &[("moisture", "3")]).unwrap();
        world.set_state_world(8, 300, 8, wet3);
        world.set_state_world(13, 300, 8, fluid_source_state(FluidKind::Water));
        random_tick(&mut world, (8, 300, 8), &mut 7);
        assert_eq!(
            property(world.get_state_world(8, 300, 8), "moisture"),
            Some("2")
        );

        // Sec (0) sans eau et sans culture au-dessus → terre.
        let mut world = empty_world(8);
        world.set_state_world(8, 300, 8, dry);
        random_tick(&mut world, (8, 300, 8), &mut 7);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_DIRT);
    }

    /// Une culture au-dessus « maintient » le farmland sec (pas de retour en
    /// terre) ; la pluie hydrate à 7.
    #[test]
    fn farmland_maintenu_par_une_culture() {
        data();
        set_raining(false);
        let dry = state_with(farmland_block(), &[("moisture", "0")]).unwrap();
        let mut world = empty_world(9);
        world.set_state_world(8, 300, 8, dry);
        world.set_state_world(8, 301, 8, state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap());
        random_tick(&mut world, (8, 300, 8), &mut 7);
        assert_eq!(
            world.get_block_world(8, 300, 8),
            farmland_block(),
            "maintenu"
        );

        // Pluie + ciel visible au-dessus → hydratation à 7. Le biome au point
        // doit être pluvieux (`RAIN`) : on choisit une position/graine dont le
        // biome n'est ni enneigé ni sec (un biome froid ou désertique ne
        // déclenche pas `isRainingAt`).
        set_raining(true);
        let (rain_seed, rx, rz) = [0u32, 1, 2, 3, 4, 5, 42, 10, 12345]
            .into_iter()
            .find_map(|seed| {
                let probe = empty_world(seed);
                (0..16).find_map(|x| {
                    (0..16).find_map(|z| {
                        if precipitation_at(&probe, (x, 301, z))
                            == Some(Precipitation::Rain)
                        {
                            Some((seed, x, z))
                        } else {
                            None
                        }
                    })
                })
            })
            .expect("une position de biome pluvieux");
        let mut world = empty_world(rain_seed);
        world.set_state_world(rx, 300, rz, dry);
        world.set_state_world(rx, 301, rz, state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap());
        random_tick(&mut world, (rx, 300, rz), &mut 7);
        assert_eq!(
            property(world.get_state_world(rx, 300, rz), "moisture"),
            Some("7")
        );
        set_raining(false);
    }

    /// `FarmBlock.fallOn` : une chute > 0,5 d'un joueur tasse le farmland en
    /// terre ; sans chute, avec un volume insuffisant ou en mode sans
    /// griefing pour un mob, rien ne change.
    #[test]
    fn farmland_trample_par_une_chute() {
        data();
        let farmland = state_with(farmland_block(), &[("moisture", "7")]).unwrap();
        let mut world = empty_world(31);
        world.set_state_world(8, 300, 8, farmland);

        // Chute de 0,5 : pas de tassement (seuil strict).
        let mut rng = 1;
        assert!(try_trample_farmland(
            &mut world,
            (8, 300, 8),
            0.5,
            true,
            true,
            true,
            0.6,
            1.8,
            &mut rng
        )
        .is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), farmland_block());

        // Joueur qui tombe de 3 blocs : tassement en terre.
        world.set_state_world(8, 300, 8, farmland);
        let mut rng = 1;
        let dirty = try_trample_farmland(
            &mut world,
            (8, 300, 8),
            3.0,
            true,
            true,
            true,
            0.6,
            1.8,
            &mut rng,
        );
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_DIRT);

        // Mob sans griefing : farmland intact.
        world.set_state_world(8, 300, 8, farmland);
        assert!(try_trample_farmland(
            &mut world,
            (8, 300, 8),
            3.0,
            true,
            false,
            false,
            0.6,
            1.8,
            &mut rng
        )
        .is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), farmland_block());

        // Petit mob (volume ≤ 0,512) : intact même avec griefing.
        assert!(try_trample_farmland(
            &mut world,
            (8, 300, 8),
            3.0,
            true,
            false,
            true,
            0.5,
            2.0,
            &mut rng
        )
        .is_empty());
        assert_eq!(world.get_block_world(8, 300, 8), farmland_block());
    }

    /// L'herbe s'étend sur la terre voisine le jour, pas la nuit ; recouverte
    /// d'un bloc plein, elle redevient de la terre.
    #[test]
    fn herbe_s_etend_et_se_retracte() {
        data();
        set_daytime(true);
        set_raining(false);
        let mut world = empty_world(11);
        world.set_block_world(8, 300, 8, BLOCK_GRASS_BLOCK);
        // Anneau de terre autour (sans la colonne au-dessus de l'herbe, sinon
        // le ciel est masqué et l'herbe redevient de la terre).
        for dx in -1..=1 {
            for dy in -3..=0 {
                for dz in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    world.set_block_world(8 + dx, 300 + dy, 8 + dz, BLOCK_DIRT);
                }
            }
        }
        let mut rng = 0xC0FF_EE00u32;
        let mut spread = false;
        for _ in 0..50 {
            if !tick_grass(&mut world, (8, 300, 8), &mut rng).is_empty() {
                spread = true;
                break;
            }
        }
        assert!(spread, "l'herbe s'étend sur la terre en ≤ 50 random ticks");
        let mut grown = false;
        for dx in -1..=1 {
            for dy in -3..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    if world.get_block_world(8 + dx, 300 + dy, 8 + dz) == BLOCK_GRASS_BLOCK {
                        grown = true;
                    }
                }
            }
        }
        assert!(grown, "au moins une terre voisine est devenue de l'herbe");

        // Nuit : la lumière au-dessus (4) < 9 → pas d'extension.
        set_daytime(false);
        let mut world = empty_world(12);
        world.set_block_world(8, 300, 8, BLOCK_GRASS_BLOCK);
        for dx in -1..=1 {
            for dz in -1..=1 {
                if dx != 0 || dz != 0 {
                    world.set_block_world(8 + dx, 300, 8 + dz, BLOCK_DIRT);
                }
            }
        }
        let mut rng = 0xC0FF_EE00u32;
        for _ in 0..50 {
            assert!(tick_grass(&mut world, (8, 300, 8), &mut rng).is_empty());
        }
        for (x, z) in [(7, 8), (9, 8), (8, 7), (8, 9)] {
            assert_eq!(world.get_block_world(x, 300, z), BLOCK_DIRT);
        }
        set_daytime(true);

        // Recouverte d'un bloc plein : retour en terre.
        let mut world = empty_world(13);
        world.set_block_world(8, 300, 8, BLOCK_GRASS_BLOCK);
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        tick_grass(&mut world, (8, 300, 8), &mut 0x1234);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_DIRT);
    }

    /// Ciel / lumière : la colonne est ouverte sur un chunk vide, un bloc plein
    /// la ferme ; la nuit la lumière du ciel tombe à 4.
    #[test]
    fn lumiere_du_ciel_approchee() {
        data();
        let mut world = empty_world(14);
        assert!(sky_open(&world, (8, 300, 8)));
        assert_eq!(light_at(&world, (8, 300, 8)), 15);
        world.set_block_world(8, 320, 8, BLOCK_STONE);
        assert!(!sky_open(&world, (8, 300, 8)));
        assert_eq!(light_at(&world, (8, 300, 8)), 0);
        set_daytime(false);
        assert_eq!(light_at(&world, (9, 319, 8)), 4);
        set_daytime(true);
        // Chunk non chargé → repli sûr.
        assert!(!sky_open(&world, (100, 300, 100)));
    }

    /// Le dispatch : les 5 blocs sont candidats et classés « comportement
    /// monde ».
    #[test]
    fn dispatch_et_candidats() {
        data();
        for (name, state) in [
            ("ice", ice_state()),
            ("snow", state_with(BLOCK_SNOW, &[("layers", "1")]).unwrap()),
            (
                "farmland",
                state_with(farmland_block(), &[("moisture", "0")]).unwrap(),
            ),
            (
                "grass_block",
                crate::world::block::default_state(BLOCK_GRASS_BLOCK),
            ),
        ] {
            let _ = name;
            assert_eq!(random_tick_dispatch(state), RandomTickKind::World);
        }
        let candidates = candidate_blocks();
        for name in [
            "ice",
            "snow",
            "farmland",
            "grass_block",
            "mycelium",
            "crimson_nylium",
            "warped_nylium",
        ] {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            assert!(candidates.contains(&id), "{name} candidat");
        }
        assert!(
            !candidates.contains(&BLOCK_OAK_LEAVES),
            "les feuilles ont leur module"
        );
        assert_eq!(
            random_tick_dispatch(crate::world::block::default_state(BLOCK_STONE)),
            RandomTickKind::None
        );
    }

    /// L'eau placée dans le monde n'est pas confondue avec un bloc solide
    /// (garde-fou de `is_near_water`).
    #[test]
    fn eau_pleine_reconnue() {
        data();
        let mut world = empty_world(15);
        world.set_state_world(4, 300, 4, fluid_source_state(FluidKind::Water));
        assert!(is_near_water(&world, (8, 300, 8)));
        assert_eq!(
            fluid_of_state(world.get_state_world(4, 300, 4)),
            Some(FluidKind::Water)
        );
        let _ = BLOCK_WATER;
    }

    /// `Biome.getPrecipitationAt` / `Level.isRainingAt` : pluie, neige, biome
    /// sec et seuil de température 0,15 ; helper pur `is_raining_at_biome`.
    #[test]
    fn precipitations_par_biome_pluie_neige_sec() {
        data();
        assert_eq!(precipitation(true, 0.149), Precipitation::Snow);
        assert_eq!(precipitation(true, 0.15), Precipitation::Rain);
        assert_eq!(precipitation(true, -0.7), Precipitation::Snow);
        assert_eq!(precipitation(false, 2.0), Precipitation::None);
        assert_eq!(precipitation(false, -0.7), Precipitation::None);

        let reg = crate::world::gen::biome::biome_registry().expect("registre de biomes");
        let biome_of = |key: &str| {
            crate::world::gen::biome::biome(reg.id(key).unwrap_or_else(|| panic!("{key}")))
                .unwrap_or_else(|| panic!("biome {key}"))
        };
        let plains = biome_of("minecraft:plains");
        let snowy = biome_of("minecraft:snowy_plains");
        let desert = biome_of("minecraft:desert");
        // y 64 (Vanilla) : sous le seuil d'altitude 80.
        assert_eq!(plains.get_precipitation_at(0, 64, 0), Precipitation::Rain);
        assert_eq!(snowy.get_precipitation_at(0, 64, 0), Precipitation::Snow);
        assert_eq!(desert.get_precipitation_at(0, 64, 0), Precipitation::None);
        assert!(plains.warm_enough_to_rain(0, 64, 0));
        assert!(!snowy.warm_enough_to_rain(0, 64, 0));
        assert!(!desert.has_precipitation);

        // `Level.isRainingAt` : uniquement RAIN, pluie active et ciel ouvert.
        assert!(is_raining_at_biome(true, true, Precipitation::Rain));
        assert!(!is_raining_at_biome(true, true, Precipitation::Snow));
        assert!(!is_raining_at_biome(true, true, Precipitation::None));
        assert!(!is_raining_at_biome(false, true, Precipitation::Rain));
        assert!(!is_raining_at_biome(true, false, Precipitation::Rain));

        // Résolution monde : `biome_at` convertit y moteur → y Vanilla.
        let mut world = World::with_seed(42);
        world.chunks.insert(
            (0, 0),
            Arc::new(Mutex::new(Chunk::new(0, 0))),
        );
        let pos = (8, 64, 8);
        let vanilla_y = world.dimension.to_vanilla_y(64);
        let expected = crate::world::gen::worldgen_biome_at(42, 8, vanilla_y, 8)
            .and_then(crate::world::gen::biome::biome)
            .map(|b| b.key);
        assert_eq!(biome_at(&world, pos).map(|b| b.key), expected);
        let precip = precipitation_at(&world, pos).expect("précipitation worldgen");
        assert_eq!(
            is_raining_at_with(&world, pos, true),
            sky_open(&world, pos) && precip == Precipitation::Rain
        );
    }

    /// Cache direct-mappé de précipitation : les collisions de slot
    /// n'altèrent jamais la valeur (recalcul worldgen à la clé différente),
    /// et les lectures répétées dès la 2e touche sont en cache.
    #[test]
    fn cache_precipitation_direct_mappe_sans_faux_positif() {
        data();
        let world = World::with_seed(77);
        // Plus de clés que la capacité du cache : force des collisions.
        let mut first = Vec::new();
        for i in 0..(PRECIPITATION_CACHE_CAPACITY as i32 + 512) {
            let pos = (i * 4, 64, (i % 37) * 4);
            let value = precipitation_at(&world, pos).expect("worldgen");
            first.push((pos, value));
        }
        for (pos, value) in &first {
            assert_eq!(
                precipitation_at(&world, *pos),
                Some(*value),
                "valeur stable malgré les collisions à {pos:?}"
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : recherche de cache de
    /// précipitation sur 200 000 clés chaudes — ancien `HashMap` SipHash
    /// (clé 5 champs) contre cache direct-mappé `ChunkHasher` sans
    /// allocation. `cargo test ... bench_precipitation_cache_direct_mappe -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark long"]
    fn bench_precipitation_cache_direct_mappe() {
        use std::collections::HashMap;
        use std::time::Instant;
        let keys: Vec<PrecipitationCacheKey> = (0..2_048usize)
            .map(|i| {
                let x = (i % 64) as i32 * 4;
                let z = (i / 64) as i32 * 4;
                (42i64, 0u8, x, 64i32, z)
            })
            .collect();
        let mut old: HashMap<PrecipitationCacheKey, Precipitation> = HashMap::new();
        for &key in &keys {
            old.insert(key, Precipitation::Rain);
            precipitation_cache_put(key, Precipitation::Rain);
        }
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        let rounds = 50usize;
        for _ in 0..3 {
            let t = Instant::now();
            let mut acc = 0usize;
            for _ in 0..rounds {
                for key in &keys {
                    if old.get(key).is_some() {
                        acc += 1;
                    }
                }
            }
            std::hint::black_box(acc);
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
            let t = Instant::now();
            let mut acc = 0usize;
            for _ in 0..rounds {
                for &key in &keys {
                    if precipitation_cache_get(key).is_some() {
                        acc += 1;
                    }
                }
            }
            std::hint::black_box(acc);
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
        }
        println!(
            "cache précipitation (2048 clés) : HashMap SipHash {:.4} ms/passe → direct-mappé ChunkHasher {:.4} ms/passe (×{:.2})",
            best_old,
            best_new,
            best_old / best_new.max(1e-9)
        );
    }

    /// Facteurs `makeStuckInBlock` : buisson à baies (0,8/0,75/0,8, toute
    /// LivingEntity sauf renard/abeille) et poudreuse (0,9/1,5/0,9 ; pour une
    /// LivingEntity seulement si le bloc aux pieds est de la poudreuse) ;
    /// consommation `Entity.move` et scan d'AABB.
    #[test]
    fn facteurs_make_stuck_in_block_vanilla() {
        let bush = stuck_multiplier_for_block("sweet_berry_bush", true, false, false);
        assert_eq!(
            bush,
            Some(Vector3::new(0.8, 0.75, 0.8)),
            "SweetBerryBushBlock : 0,8/0,75/0,8"
        );
        assert_eq!(
            stuck_multiplier_for_block("sweet_berry_bush", true, true, false),
            None,
            "renard/abeille exclus du buisson"
        );
        assert_eq!(
            stuck_multiplier_for_block("sweet_berry_bush", false, false, false),
            None
        );
        assert_eq!(
            stuck_multiplier_for_block("powder_snow", true, false, true),
            Some(Vector3::new(0.9, 1.5, 0.9)),
            "PowderSnowBlock : 0,9/1,5/0,9"
        );
        assert_eq!(
            stuck_multiplier_for_block("powder_snow", true, false, false),
            None,
            "LivingEntity : exigé que le bloc aux pieds soit de la poudreuse"
        );
        assert_eq!(
            stuck_multiplier_for_block("powder_snow", false, false, false),
            Some(Vector3::new(0.9, 1.5, 0.9)),
            "non-LivingEntity : toujours ralentie"
        );
        assert_eq!(
            stuck_multiplier_for_block("cobweb", true, true, false),
            Some(Vector3::new(0.25, 0.05, 0.25)),
            "WebBlock.entityInside : 0,25/0,05/0,25 pour toute entité"
        );
        assert_eq!(
            stuck_multiplier_for_block("cobweb", false, false, false),
            Some(Vector3::new(0.25, 0.05, 0.25))
        );

        // `Entity.move` : multiplication puis remise à zéro du facteur.
        let mut delta = Vector3::new(0.5, -0.2, 0.25);
        let mut stuck = Vector3::new(0.8, 0.75, 0.8);
        assert!(consume_stuck_speed(&mut delta, &mut stuck));
        assert!((delta.x - 0.4).abs() < 1e-6);
        assert!((delta.y - -0.15).abs() < 1e-6);
        assert!((delta.z - 0.2).abs() < 1e-6);
        assert_eq!(stuck, Vector3::new(0.0, 0.0, 0.0));
        // Facteur nul ou sous 1e-7 : inchangé, pas consommé.
        let mut unchanged = Vector3::new(0.5, 0.0, 0.0);
        assert!(!consume_stuck_speed(&mut unchanged, &mut stuck));
        assert_eq!(unchanged, Vector3::new(0.5, 0.0, 0.0));
        let mut tiny = Vector3::new(0.0, 0.0, 1.0e-5);
        assert!(!consume_stuck_speed(&mut unchanged, &mut tiny));
        assert!((tiny.z - 1.0e-5).abs() < 1e-12);

        // Scan d'AABB : buisson au pied du joueur, puis poudreuse.
        data();
        let mut world = empty_world(41);
        let aabb = crate::physics::Aabb::new(
            cgmath::Point3::new(8.5, 300.0, 8.5),
            0.6,
            1.8,
        );
        let bush_id = crate::minecraft_data::id_by_name("sweet_berry_bush").unwrap();
        world.set_state_world(8, 300, 8, default_state(bush_id));
        assert_eq!(
            stuck_multiplier_in_aabb(&world, &aabb, (8, 300, 8), true, false),
            Some(Vector3::new(0.8, 0.75, 0.8))
        );
        assert_eq!(
            stuck_multiplier_in_aabb(&world, &aabb, (8, 300, 8), true, true),
            None,
            "renard/abeille : pas ralenti par le buisson"
        );
        // Cellule voisine (hors AABB) : ignorée.
        world.set_state_world(8, 300, 8, BLOCK_AIR);
        world.set_state_world(9, 300, 8, default_state(bush_id));
        assert_eq!(
            stuck_multiplier_in_aabb(&world, &aabb, (8, 300, 8), true, false),
            None
        );
        // Poudreuse : le facteur n'est posé que si les pieds sont dans la
        // poudreuse ; la tête seule ne suffit pas pour une LivingEntity.
        let powder = crate::minecraft_data::id_by_name("powder_snow").unwrap();
        world.set_state_world(8, 301, 8, default_state(powder));
        assert_eq!(
            stuck_multiplier_in_aabb(&world, &aabb, (8, 300, 8), true, false),
            None,
            "poudreuse à la tête seulement : pas de stuck"
        );
        world.set_state_world(8, 300, 8, default_state(powder));
        assert_eq!(
            stuck_multiplier_in_aabb(&world, &aabb, (8, 300, 8), true, false),
            Some(Vector3::new(0.9, 1.5, 0.9))
        );
    }

    /// `PowderSnowBlock.entityInside` : destruction si en feu et
    /// (`mobGriefing` ou joueur) et `mayInteract`.
    #[test]
    fn destruction_poudreuse_par_entite_en_feu() {
        assert!(powder_snow_breaks_on_fire(true, true, false, true));
        assert!(powder_snow_breaks_on_fire(true, true, true, true));
        assert!(powder_snow_breaks_on_fire(true, false, true, true));
        assert!(!powder_snow_breaks_on_fire(true, false, false, true));
        assert!(!powder_snow_breaks_on_fire(false, true, true, true));
        assert!(!powder_snow_breaks_on_fire(true, true, true, false));
    }

    /// Positions de chaudron en cache : exactes après pose/retrait (avec les
    /// variantes remplies) et invalidées quand un chaudron change de bloc.
    #[test]
    fn cache_positions_chaudron_invalide_aux_editions() {
        data();
        let mut chunk = Chunk::new(0, 0);
        assert!(chunk.cauldron_positions().is_empty());
        let empty = default_state(crate::minecraft_data::id_by_name("cauldron").unwrap());
        let water = state_with(
            crate::minecraft_data::id_by_name("water_cauldron").unwrap(),
            &[("level", "2")],
        )
        .unwrap();
        chunk.set_state(3, 70, 4, empty);
        chunk.set_state(3, 70, 4, empty);
        assert_eq!(chunk.cauldron_positions(), &[(3, 70, 4)]);
        chunk.set_state(15, 70, 4, water);
        chunk.set_state(0, 200, 0, empty);
        let mut got = chunk.cauldron_positions().to_vec();
        got.sort_unstable();
        assert_eq!(got, vec![(0, 200, 0), (3, 70, 4), (15, 70, 4)]);
        // Remplacer un chaudron par de l'air retire sa position.
        chunk.set_state(3, 70, 4, BLOCK_AIR);
        let mut got = chunk.cauldron_positions().to_vec();
        got.sort_unstable();
        assert_eq!(got, vec![(0, 200, 0), (15, 70, 4)]);
        // Remplacer un bloc voisin par de la pierre ne l'ajoute pas.
        chunk.set_state(2, 70, 4, BLOCK_STONE);
        assert_eq!(chunk.cauldron_positions().len(), 2);
    }

    fn build_bench_world() -> World {
        let mut world = World::with_seed(11);
        let stone = default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let cauldron = default_state(
            crate::minecraft_data::id_by_name("cauldron").unwrap(),
        );
        for cx in -5..5 {
            for cz in -5..5 {
                let mut chunk = Chunk::new(cx, cz);
                for y in 0..80 {
                    for z in 0..16 {
                        for x in 0..16 {
                            chunk.set_block(x, y, z, stone);
                        }
                    }
                }
                if (cx + cz).rem_euclid(4) == 0 {
                    chunk.set_state(8, 300, 8, cauldron);
                }
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        world
    }

    /// Ancienne implémentation de `precipitation_tick` (balayage complet des
    /// voxels de chaque chunk à chaudron), conservée pour la mesure avant/après.
    fn old_precipitation_tick(world: &mut World, rng: &mut u32) -> Vec<crate::world::world::ChunkKey> {
        let mut dirty = Vec::new();
        let mut keys: Vec<_> = world.chunks.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let Some(arc) = world.get_chunk(key.0, key.1) else {
                continue;
            };
            let positions: Vec<(i32, i32, i32)> = {
                let Ok(chunk) = arc.lock() else {
                    continue;
                };
                let has = ["cauldron", "water_cauldron", "lava_cauldron", "powder_snow_cauldron"]
                    .into_iter()
                    .filter_map(crate::minecraft_data::id_by_name)
                    .any(|id| chunk.contains_block(id));
                if !has {
                    continue;
                }
                let mut out = Vec::new();
                for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
                    for z in 0..16 {
                        for x in 0..16 {
                            if crate::world::block::cauldron::is_cauldron(
                                chunk.get_block(x, y, z),
                            ) {
                                out.push((
                                    key.0 * 16 + x as i32,
                                    y as i32,
                                    key.1 * 16 + z as i32,
                                ));
                            }
                        }
                    }
                }
                out
            };
            for pos in positions {
                for key in crate::world::block::cauldron::handle_precipitation(
                    world, pos, rng,
                ) {
                    if !dirty.contains(&key) {
                        dirty.push(key);
                    }
                }
            }
        }
        dirty
    }

    /// **Bench (ignoré)** : coût des phases de précipitation et de neige/glace
    /// pluvieuses sur 10×10 chunks (terrain 80 blocs, 25 chunks avec un chaudron).
    /// `cargo test --bin minecraft_rs --profile test bench_precipitation_et_neige -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore = "mesure manuelle"]
    fn bench_precipitation_et_neige() {
        data();
        set_raining(true);
        let iterations = 100usize;
        let mut world_old = build_bench_world();
        let mut rng_old = 12345u32;
        let t_old_precip = std::time::Instant::now();
        for _ in 0..iterations {
            let _ = old_precipitation_tick(&mut world_old, &mut rng_old);
        }
        let old_precip = t_old_precip.elapsed().as_secs_f64() * 1000.0;
        let mut world = build_bench_world();
        let mut rng = 12345u32;
        let t0 = std::time::Instant::now();
        for _ in 0..iterations {
            let _ = crate::world::block::precipitation_tick(&mut world, &mut rng);
        }
        let precip = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(rng, rng_old, "même suite de tirages RNG");
        assert_eq!(
            world_old.get_state_world(8, 300, 8),
            world.get_state_world(8, 300, 8),
            "même résultat de remplissage"
        );
        let t1 = std::time::Instant::now();
        for _ in 0..iterations {
            let _ = ice_and_snow_tick(&mut world, &mut rng);
        }
        let snow = t1.elapsed().as_secs_f64() * 1000.0;
        set_raining(false);
        println!(
            "[METEO] {iterations} ticks : précipitation avant={:.3} ms/tick → après={:.3} ms/tick ; neige/glace après={:.3} ms/tick (rng={rng})",
            old_precip / iterations as f64,
            precip / iterations as f64,
            snow / iterations as f64
        );
    }

    fn weather_chunk_world(outside: bool, center: Option<(i32, i32)>, distance: i32) -> World {
        let mut world = World::with_seed(23);
        let cauldron = default_state(
            crate::minecraft_data::id_by_name("cauldron").unwrap(),
        );
        let mut keys: Vec<(i32, i32)> = Vec::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                keys.push((cx, cz));
            }
        }
        if outside {
            keys.push((5, 5));
        }
        for (cx, cz) in keys {
            let mut chunk = Chunk::new(cx, cz);
            chunk.set_state(8, 100, 8, cauldron);
            world
                .chunks
                .insert((cx, cz), Arc::new(Mutex::new(chunk)));
        }
        world.local_player.simulation_center = center;
        world.simulation_distance = distance;
        world
    }

    /// `ServerChunkCache.tickChunks` ne ticke que les chunks « ticking » dans
    /// la distance de simulation : précipitation et `iceandsnow` ignorent les
    /// chunks chargés hors du carré (aucun tirage RNG ni verrou), alors que
    /// sans centre de simulation (tests) ils parcourent tous les chunks.
    #[test]
    fn precipitation_et_glace_restreints_aux_chunks_ticking() {
        data();
        set_raining(true);
        let run = |world: &mut World, rng: &mut u32| {
            for _ in 0..40 {
                let _ = crate::world::block::precipitation_tick(world, rng);
                let _ = ice_and_snow_tick(world, rng);
            }
        };

        let mut rng_a = 0xA11CEu32;
        let mut a = weather_chunk_world(false, Some((0, 0)), 1);
        run(&mut a, &mut rng_a);

        // Même carré de simulation + un chunk hors rayon : aucun effet et
        // suite RNG identique (le chunk hors rayon n'est même pas visité).
        let mut rng_b = 0xA11CEu32;
        let mut b = weather_chunk_world(true, Some((0, 0)), 1);
        run(&mut b, &mut rng_b);
        assert_eq!(rng_a, rng_b, "chunks hors rayon sans tirage");
        assert_eq!(
            a.get_state_world(8, 100, 8),
            b.get_state_world(8, 100, 8),
            "même chaudron dans le rayon"
        );
        assert_eq!(
            b.get_state_world(5 * 16 + 8, 100, 5 * 16 + 8),
            default_state(crate::minecraft_data::id_by_name("cauldron").unwrap()),
            "chaudron hors rayon intact"
        );

        // Sans centre (aucun joueur), tous les chunks chargés sont visités :
        // la suite RNG diffère du carré de simulation.
        let mut rng_c = 0xA11CEu32;
        let mut c = weather_chunk_world(true, None, 1);
        run(&mut c, &mut rng_c);
        assert_ne!(rng_a, rng_c, "sans centre : tous les chunks chargés");
        set_raining(false);
    }

    /// Index des chunks à chaudron : mis à jour à la pose (`set_state_world`),
    /// découvert au premier tick de pluie pour une insertion directe, et le
    /// chunk est retiré de l'index quand son dernier chaudron disparaît.
    #[test]
    fn index_chaudrons_suit_pose_insertion_et_retrait() {
        data();
        set_raining(true);
        let cauldron = default_state(
            crate::minecraft_data::id_by_name("cauldron").unwrap(),
        );
        let mut world = World::with_seed(31);
        world.set_random_tick_speed(0);
        world.get_or_create_chunk(0, 0);
        world.set_state_world_no_update(8, 100, 8, cauldron);
        assert!(world.cauldron_chunks.contains(&(0, 0)), "pose indexée");
        let mut rng = 7u32;
        let _ = crate::world::block::precipitation_tick(&mut world, &mut rng);
        assert!(world.cauldron_chunks.contains(&(0, 0)));

        // Retrait : le tick de pluie constate la liste vide et désindexe.
        world.set_state_world_no_update(8, 100, 8, crate::world::chunk::BLOCK_AIR);
        let _ = crate::world::block::precipitation_tick(&mut world, &mut rng);
        assert!(!world.cauldron_chunks.contains(&(0, 0)));
        assert!(world.cauldron_chunks_scanned.contains(&(0, 0)));

        // Insertion directe hors `note_chunk_portals` : découverte unique.
        let mut chunk = Chunk::new(1, 0);
        chunk.set_state(4, 100, 4, cauldron);
        world.chunks.insert((1, 0), Arc::new(Mutex::new(chunk)));
        assert!(!world.cauldron_chunks.contains(&(1, 0)));
        let _ = crate::world::block::precipitation_tick(&mut world, &mut rng);
        assert!(world.cauldron_chunks.contains(&(1, 0)));
        set_raining(false);
    }

    /// **Mesure reproductible** (`#[ignore]`) : 31×31 chunks simulés avec un
    /// seul chaudron, 500 ticks de pluie : verrouillage de chaque chunk du
    /// carré pour lire `cauldron_positions` (avant index) contre l'index
    /// `cauldron_chunks` (un seul chunk verrouillé).
    /// `cargo test --bin minecraft_rs --profile test bench_precipitation_index_chaudrons -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_precipitation_index_chaudrons() {
        data();
        set_raining(true);
        let cauldron = default_state(
            crate::minecraft_data::id_by_name("cauldron").unwrap(),
        );
        let mut world = World::with_seed(37);
        world.set_random_tick_speed(0);
        world.local_player.simulation_center = Some((0, 0));
        world.simulation_distance = 15;
        for cx in -15..=15 {
            for cz in -15..=15 {
                let mut chunk = Chunk::new(cx, cz);
                if cx == 0 && cz == 0 {
                    chunk.set_state(8, 100, 8, cauldron);
                }
                world.chunks.insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        let mut rng = 99u32;
        // Premier tick : découverte unique de l'index.
        let _ = crate::world::block::precipitation_tick(&mut world, &mut rng);
        let ticks = 500usize;
        let run_old = |world: &World| -> usize {
            let mut keys = Vec::new();
            crate::world::tick::collect_tick_chunk_keys(world, &mut keys);
            let mut acc = 0usize;
            for &key in &keys {
                let Some(arc) = world.chunks.get(&key) else {
                    continue;
                };
                let Ok(mut chunk) = arc.lock() else {
                    continue;
                };
                acc += chunk.cauldron_positions().len();
            }
            acc
        };
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        let mut acc = 0usize;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..ticks {
                acc += run_old(&world);
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for _ in 0..ticks {
                let _ = crate::world::block::precipitation_tick(&mut world, &mut rng);
                acc += 1;
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        set_raining(false);
        println!(
            "[PLUIE-INDEX] 961 chunks, 1 chaudron, {ticks} ticks : verrou par chunk {:.4} ms/tick → index {:.4} ms/tick (×{:.1}, acc={acc})",
            best_old / ticks as f64,
            best_new / ticks as f64,
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

    /// **Mesure reproductible** (`#[ignore]`) : phases météo sur 65×65 chunks
    /// chargés (distance de rendu 32), centre de simulation à distance 8
    /// (17×17 = 289 chunks ticking) contre balayage de tous les chunks (ancien
    /// comportement / monde sans joueur). Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_meteo_simulation_carre -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_meteo_simulation_carre() {
        data();
        set_raining(true);
        let make_world = |center: Option<(i32, i32)>| {
            let mut world = World::with_seed(29);
            for cx in -32..=32 {
                for cz in -32..=32 {
                    world.chunks.insert(
                        (cx, cz),
                        Arc::new(Mutex::new(Chunk::new(cx, cz))),
                    );
                }
            }
            world.local_player.simulation_center = center;
            world.simulation_distance = 8;
            world
        };
        let iterations = 50usize;
        let mut world = make_world(None);
        let mut rng = 12345u32;
        let t0 = std::time::Instant::now();
        for _ in 0..iterations {
            let _ = crate::world::block::precipitation_tick(&mut world, &mut rng);
            let _ = ice_and_snow_tick(&mut world, &mut rng);
        }
        let all_ms = t0.elapsed().as_secs_f64() * 1000.0 / iterations as f64;

        let mut world = make_world(Some((0, 0)));
        let mut rng2 = 12345u32;
        let t1 = std::time::Instant::now();
        for _ in 0..iterations {
            let _ = crate::world::block::precipitation_tick(&mut world, &mut rng2);
            let _ = ice_and_snow_tick(&mut world, &mut rng2);
        }
        let sim_ms = t1.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
        set_raining(false);
        println!(
            "[METEO-SIM] {iterations} ticks sur 4225 chunks : tous={all_ms:.3} ms/tick, carré 289={sim_ms:.3} ms/tick, gain ×{:.1}",
            all_ms / sim_ms.max(1e-9)
        );
        assert!(sim_ms < all_ms, "le carré de simulation doit être plus rapide");
    }

    #[test]
    fn nylium_redevient_netherrack_sous_un_bloc_occultant() {
        data();
        let nylium = crate::minecraft_data::id_by_name("crimson_nylium").unwrap();
        let warped = crate::minecraft_data::id_by_name("warped_nylium").unwrap();
        let netherrack = crate::minecraft_data::id_by_name("netherrack").unwrap();
        let mut world = empty_world(7);
        stone_floor(&mut world, 299, 5, 11);
        let set = |world: &mut World, x: i32, y: i32, z: i32, state: u16| {
            if let Some(arc) = world.get_chunk(x.div_euclid(16), z.div_euclid(16)) {
                arc.lock().unwrap().set_state(
                    x.rem_euclid(16) as usize,
                    y as usize,
                    z.rem_euclid(16) as usize,
                    state,
                );
            }
        };
        // Nylium à l'air libre : conservé.
        set(&mut world, 8, 300, 8, default_state(nylium));
        let dirty = random_tick(&mut world, (8, 300, 8), &mut 1);
        assert!(dirty.is_empty(), "air au-dessus : nylium conservé");
        assert_eq!(block_of_state(world.get_state_world(8, 300, 8)), nylium);
        // Bloc plein au-dessus (filtre 15) : retour en netherrack.
        set(&mut world, 8, 301, 8, default_state(BLOCK_STONE));
        let dirty = random_tick(&mut world, (8, 300, 8), &mut 1);
        assert!(dirty.contains(&(0, 0)));
        assert_eq!(
            block_of_state(world.get_state_world(8, 300, 8)),
            netherrack
        );
        // Même règle pour le nylium déformé, et air translucide (verre) laisse.
        set(&mut world, 8, 300, 8, default_state(warped));
        let glass = crate::minecraft_data::id_by_name("glass").unwrap();
        set(&mut world, 8, 301, 8, default_state(glass));
        let filter = crate::world::chunk::light::state_light_filter(default_state(glass));
        if filter < 15 {
            assert!(random_tick(&mut world, (8, 300, 8), &mut 1).is_empty());
            assert_eq!(block_of_state(world.get_state_world(8, 300, 8)), warped);
        }
        set(&mut world, 8, 301, 8, default_state(BLOCK_STONE));
        assert!(!random_tick(&mut world, (8, 300, 8), &mut 1).is_empty());
        assert_eq!(block_of_state(world.get_state_world(8, 300, 8)), netherrack);
    }

    /// **Non-régression** : la table dense `état -> StuckKind` est strictement
    /// égale au calcul direct par nom sur **tous** les états du registre, et
    /// `stuck_multiplier_for_state` reproduit toutes les branches de
    /// `stuck_multiplier_for_block` (herbe sucrée, poudreuse, toile d'araignée,
    /// conditions vivant/renard-abeille/pieds dans la poudreuse).
    #[test]
    fn table_dense_entrave_egale_le_calcul_direct() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 20_000, "registre d'états Prismarine attendu ({count})");
        let mut counts = [0usize; 4];
        for state in 0..count as u32 {
            let state = state as u16;
            let dense = stuck_kind_of_state(state);
            let slow = stuck_kind_slow(state);
            assert_eq!(dense, slow, "état {state}");
            counts[dense as usize] += 1;
            let name = crate::minecraft_data::block_name(block_of_state(state));
            for (is_living, is_fox) in [(true, false), (false, false), (true, true)] {
                for feet in [false, true] {
                    assert_eq!(
                        stuck_multiplier_for_state(state, is_living, is_fox, feet),
                        stuck_multiplier_for_block(name, is_living, is_fox, feet),
                        "état {state} ({name})"
                    );
                }
            }
        }
        assert!(counts[1] > 0, "buisson à baies sucrées");
        assert!(counts[2] > 0, "poudreuse");
        assert!(counts[3] > 0, "toile d'araignée");
    }

    /// `is_legacy_solid_state` sans allocation égale la version à boîte
    /// allouée (mêmes bornes, même seuil 35/48).
    #[test]
    fn legacy_solid_sans_allocation_egale_reference() {
        data();
        let reference = |state: u16| -> bool {
            let boxes = crate::minecraft_data::collision_boxes_for_state(state);
            if boxes.is_empty() {
                return false;
            }
            let (mut min_x, mut min_y, mut min_z) =
                (f32::INFINITY, f32::INFINITY, f32::INFINITY);
            let (mut max_x, mut max_y, mut max_z) = (
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            );
            for b in &boxes {
                min_x = min_x.min(b[0]);
                min_y = min_y.min(b[1]);
                min_z = min_z.min(b[2]);
                max_x = max_x.max(b[3]);
                max_y = max_y.max(b[4]);
                max_z = max_z.max(b[5]);
            }
            let avg = (max_x - min_x + max_y - min_y + max_z - min_z) / 3.0;
            avg >= 0.729_166_7 || (max_y - min_y) >= 1.0
        };
        let count = crate::world::block::state_count();
        for state in 0..count as u32 {
            let state = state as u16;
            assert_eq!(is_legacy_solid_state(state), reference(state), "état {state}");
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : `makeStuckInBlock` par cellule
    /// d'AABB (appelé chaque tick pour le joueur et les mobs) : `block_of_state`
    /// + `block_name` contre table dense d'états.
    /// `cargo test --bin minecraft_rs --profile test bench_entrave_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_entrave_dense() {
        data();
        let mut states = Vec::new();
        for name in [
            "air", "stone", "water", "dirt", "grass_block", "oak_planks", "glass",
            "sweet_berry_bush", "powder_snow", "cobweb", "snow", "sand", "gravel",
            "oak_leaves", "oak_fence", "torch", "kelp", "vine",
        ] {
            if let Some(id) = crate::minecraft_data::id_by_name(name) {
                states.push(crate::world::block::default_state(id));
            }
        }
        assert!(states.len() >= 15);
        let n = 1_000_000usize;
        let old = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let state = states[i % states.len()];
                let name = crate::minecraft_data::block_name(block_of_state(state));
                let v = stuck_multiplier_for_block(name, true, false, false);
                acc = acc.wrapping_add(v.is_some() as usize);
            }
            std::hint::black_box(acc)
        };
        let new = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let state = states[i % states.len()];
                let v = stuck_multiplier_for_state(state, true, false, false);
                acc = acc.wrapping_add(v.is_some() as usize);
            }
            std::hint::black_box(acc)
        };
        let _ = (old(), new());
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = old();
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = new();
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "[ENTRAVE-DENSE] {n} cellules : direct {best_old:.3} ms → table dense {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

    /// `HoneyBlock.isSlidingDown` / `doSlideMovement` : seuils Vanilla.
    #[test]
    fn glissement_sur_bloc_de_miel_seuils_vanilla() {
        // Chute assez rapide, décentré par rapport au centre du bloc : glisse.
        assert!(honey_slide_is_sliding_down(
            (0, 0, 0),
            [1.3, 0.2, 0.0],
            -0.5,
            false,
            0.6
        ));
        // Au sol : jamais.
        assert!(!honey_slide_is_sliding_down(
            (0, 0, 0),
            [1.3, 0.2, 0.0],
            -0.5,
            true,
            0.6
        ));
        // Au-dessus du dessus (0,9375) : non.
        assert!(!honey_slide_is_sliding_down(
            (0, 0, 0),
            [0.0, 0.94, 0.0],
            -0.5,
            false,
            0.6
        ));
        // Vitesse verticale >= -0,08 : non.
        assert!(!honey_slide_is_sliding_down(
            (0, 0, 0),
            [0.0, 0.2, 0.0],
            -0.08,
            false,
            0.6
        ));
        // Trop centré (|x - 0,5| <= 0,4375 + 0,3) : non.
        assert!(!honey_slide_is_sliding_down(
            (0, 0, 0),
            [0.5, 0.2, 0.5],
            -0.5,
            false,
            0.6
        ));
        // Chute > 0,13 : horizontales réduites par -0,05 / vy.
        let mut v = Vector3::new(1.0, -0.5, -2.0);
        let mut fall = 7.0;
        honey_slide_movement(&mut v, &mut fall);
        assert!((v.y + 0.05).abs() < 1e-6);
        assert!((v.x - 0.1).abs() < 1e-6);
        assert!((v.z + 0.2).abs() < 1e-6);
        assert_eq!(fall, 0.0);
        // Chute <= 0,13 : horizontales inchangées.
        let mut v = Vector3::new(1.0, -0.1, -2.0);
        let mut fall = 3.0;
        honey_slide_movement(&mut v, &mut fall);
        assert_eq!(v.y, -0.05);
        assert_eq!(v.x, 1.0);
        assert_eq!(v.z, -2.0);
        assert_eq!(fall, 0.0);
    }
    #[test]
    fn glissement_miel_tirages_effets_vanilla() {
        assert_eq!(honey_slide_effect_rolls(0, 0), (true, true));
        assert_eq!(honey_slide_effect_rolls(0, 1), (true, false));
        assert_eq!(honey_slide_effect_rolls(4, 0), (false, true));
        assert_eq!(honey_slide_effect_rolls(1, 4), (false, false));
    }

    /// `entity_inside_honey_slide` : balayage AABB `checkInsideBlocks` et
    /// `doSlideMovement` sur une entité non vivante (bateau 1.375 de large au
    /// bord d'un bloc de miel) ; aucun effet sans cellule de miel.
    #[test]
    fn glissement_miel_balayage_aabb_non_vivant() {
        data();
        let mut world = crate::world::world::World::with_seed(5);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let honey = crate::minecraft_data::id_by_name("honey_block").unwrap();
        world.set_block_world(5, 10, 5, honey);
        let width = 1.375f32;
        let hw = width * 0.5;
        // Centre à 1.15 du centre du bloc (> 0.4375 + width/2 = 1.125) et
        // sous le dessus 10.9375 : glisse.
        let pos = [6.65f32, 10.93, 5.5];
        let min = [pos[0] - hw, pos[1], pos[2] - hw];
        let max = [pos[0] + hw, pos[1] + 0.5625, pos[2] + hw];
        let mut v = Vector3::new(0.4, -0.2, 1.0);
        let mut fall = 4.0;
        assert!(entity_inside_honey_slide(
            &world,
            min,
            max,
            pos,
            false,
            width,
            &mut v,
            Some(&mut fall),
        ));
        assert!((v.y + 0.05).abs() < 1e-6);
        assert!((v.x - 0.1).abs() < 1e-6);
        assert!((v.z - 0.25).abs() < 1e-6);
        assert_eq!(fall, 0.0);
        // Au sol : aucun glissement, vitesse inchangée.
        let mut v = Vector3::new(0.4, -0.2, 1.0);
        assert!(!entity_inside_honey_slide(
            &world,
            min,
            max,
            pos,
            true,
            width,
            &mut v,
            None,
        ));
        assert_eq!(v, Vector3::new(0.4, -0.2, 1.0));
        // Aucun bloc de miel dans l'AABB : rien.
        let mut v = Vector3::new(0.4, -0.2, 1.0);
        assert!(!entity_inside_honey_slide(
            &world,
            [2.0, 10.5, 2.0],
            [2.5, 11.0, 2.5],
            [2.25, 10.5, 2.25],
            false,
            0.5,
            &mut v,
            None,
        ));
        assert_eq!(v, Vector3::new(0.4, -0.2, 1.0));
    }
}

/// `ServerLevel.tickChunk` — phase `iceandsnow` : un échantillon 1/16 par chunk
/// (`getHeightmapPos(MOTION_BLOCKING)` + `Biome.shouldFreeze/shouldSnow`).
///
/// - `shouldFreeze` : biome froid, bloc de lumière < 10, eau au sol → glace ;
/// - `shouldSnow` : biome froid + règle `snowAccumulationHeight` (≤ 8) → couche
///   de neige (ou incrément des `layers` existants).
///
/// Le sommet est le premier air au-dessus du bloc non-air le plus haut de la
/// colonne (équivalent `MOTION_BLOCKING` sur un chunk chargé).
pub fn ice_and_snow_tick(
    world: &mut crate::world::world::World,
    rng: &mut u32,
) -> Vec<crate::world::world::ChunkKey> {
    use crate::world::chunk::{BLOCK_AIR, BLOCK_WATER, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
    let mut dirty = Vec::new();
    if !is_installed() || !is_raining() {
        return dirty;
    }
    let snow_max = world.snow_accumulation_height.clamp(0, 8) as u32;
    let water = crate::minecraft_data::id_by_name("water").unwrap_or(BLOCK_WATER);
    let ice = ice_block();
    let snow = snow_block();
    let snow_default = crate::world::block::default_state(snow);

    // Chunks « ticking » uniquement (distance de simulation quand un joueur
    // est connu, sinon tous les chunks chargés triés), tampon réutilisé.
    let mut keys = std::mem::take(&mut world.tick_scratch.keys);
    crate::world::tick::collect_tick_chunk_keys(world, &mut keys);
    for &key in &keys {
        // Clé du carré de simulation non chargée : ignorée sans tirage RNG,
        // comme Vanilla qui n'itère que les chunks chargés.
        if !world.chunks.contains_key(&key) {
            continue;
        }
        if crate::entity::rand_int(rng, 16) != 0 {
            continue;
        }
        let lx = crate::entity::rand_int(rng, CHUNK_SIZE_X as u32) as i32;
        let lz = crate::entity::rand_int(rng, CHUNK_SIZE_Z as u32) as i32;
        let x = key.0 * CHUNK_SIZE_X as i32 + lx;
        let z = key.1 * CHUNK_SIZE_Z as i32 + lz;
        let Some(arc) = world.get_chunk(key.0, key.1) else {
            continue;
        };
        let ground: Option<i32> = {
            let Ok(chunk) = arc.lock() else {
                continue;
            };
            // `Heightmap.Types.MOTION_BLOCKING` : blocs **solides** ou fluides
            // uniquement (le feu, les plantes, la neige fine ne bloquent pas).
            // Saute les sections 16³ vides (air au-dessus du relief).
            chunk
                .highest_motion_blocking_y(lx as usize, lz as usize)
                .map(|y| y as i32)
        };
        let Some(gy) = ground else {
            continue;
        };
        let ay = gy + 1;
        if ay < 0 || ay >= CHUNK_SIZE_Y as i32 {
            continue;
        }
        let Some(biome) = biome_at(world, (x, ay, z)) else {
            continue;
        };
        // `Biome.shouldFreeze`/`shouldSnow` : température du biome au point
        // (y Vanilla ; `warmEnoughToRain` = ≥ 0,15) ; `has_precipitation` fait
        // partie de `getPrecipitationAt` mais `shouldSnow` ne teste que la
        // température, aussi c'est `cold_enough_to_snow` qui décide ici.
        let vanilla_y = world.dimension.to_vanilla_y(ay);
        if !biome.cold_enough_to_snow(x, vanilla_y, z) {
            continue;
        }
        // `Biome.shouldFreeze` : `getBrightness(BLOCK) < 10` et eau au sol.
        let light = crate::world::chunk::light::block_light_of(world.get_light_world(x, gy, z));
        if light < 10 && world.get_block_world(x, gy, z) == water {
            world.set_state_world(x, gy, z, crate::world::block::default_state(ice));
            dirty.push(key);
        }
        // `Biome.shouldSnow` : sur un bloc supportant la neige (pas d'eau).
        // La pluie globale (`is_raining()`) est déjà vérifiée en tête ; le
        // biome froid peut produire de la **neige** (`isRainingAt` ne compte
        // que `RAIN` et ne doit donc pas être utilisé ici).
        if snow_max > 0
            && world.get_block_world(x, ay, z) == BLOCK_AIR
            && world.get_block_world(x, gy, z) != water
        {
            world.set_state_world(x, ay, z, snow_default);
            dirty.push(key);
        } else if snow_max > 0
            && crate::world::block::block_of_state(world.get_state_world(x, ay, z)) == snow
        {
            let state = world.get_state_world(x, ay, z);
            if let Some(layers) = crate::world::block::property(state, "layers")
                .and_then(|v| v.parse::<u32>().ok())
            {
                if layers < snow_max.min(8) {
                    if let Some(next) = crate::world::block::state_with(
                        snow,
                        &[("layers", (layers + 1).to_string().as_str())],
                    ) {
                        // `ServerLevel.tickChunk` (`iceandsnow`) :
                        // `Block.pushEntitiesUp(blockstate, blockstate1)`.
                        crate::world::block::push_entities_up(
                            world,
                            (x, ay, z),
                            state,
                            next,
                        );
                        world.set_state_world(x, ay, z, next);
                        dirty.push(key);
                    }
                }
            }
        }
    }
    world.tick_scratch.keys = keys;
    dirty.sort_unstable();
    dirty.dedup();
    dirty

}
