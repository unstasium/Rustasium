// world/block - Registre d'états de blocs (Prismarine / minecraft-data).
//
// Le chunk stocke des **IDs d'états** (u16) ; ce module fait le pont entre
// états et blocs, et expose les propriétés (`facing`, `axis`, `level`…).
//
// Comportements de blocs (random ticks et ticks planifiés) :
//   - `crops`       : cultures (`CropBlock.randomTick`) ;
//   - `fire`        : feu (`FireBlock` : propagation, extinction, âge) ;
//   - `growth`      : plantes hautes (canne, cactus, bambou, varech, verrue
//                     du Nether, cabosse, lianes du Nether : `randomTick`) ;
//   - `leaves`      : feuilles (`LeavesBlock` : distance BFS, décomposition) ;
//   - `environment` : glace/neige/farmland/herbe (`IceBlock`, `SnowLayerBlock`,
//                     `FarmBlock`, `SpreadingSnowyDirtBlock`) + lumière/pluie
//                     approchées (pas de light engine) ;
//   - `frosted_ice` : glace givrée (`FrostedIceBlock` : fusion lente, fonte en
//                     eau/air, `neighborChanged` sur retrait d'une voisine) et
//                     enchantement Frost Walker (`onEntityMoved`) ;
//   - `sapling`     : pousses (`SaplingBlock` → features d'arbre existantes) ;
//   - `portal`      : bloc `nether_portal` et activation/voyage des portails ;
//   - `composter`   : composteur (`ComposterBlock` : niveaux, maturation 20
//                     ticks, récolte, insertion hopper) ;
//   - `brushable`   : reset du brossage des blocs suspects (module
//                     `world::block_entity::brushable::scheduled_tick`) ;
//   - `cauldron`    : chaudrons (`CauldronBlock`/`LayeredCauldronBlock` :
//                     bouteilles, seaux, pluie 5 %, sortie analogique) ;
//   - `copper`      : oxydation du cuivre (`WeatheringCopper` /
//                     `ChangeOverTimeBlock`) ;
//   - `waterlog`    : rétention de `waterlogged` (état `waterlogged=true`
//                     exposé comme source d'eau par le moteur de fluides) ;
//   - `amethyst`    : `budding_amethyst` (croissance des cristaux, support) ;
//   - `mushroom`    : petits champignons (`MushroomBlock` : propagation, cap
//                     de 5, support `#mushroom_grow_block` et lumière < 13) ;
//   - `dripstone`   : `pointed_dripstone` (croissance, fusion, chute, fluide
//                     vers chaudron/argile, dégâts de stalagmite) ;
//   - `big_dripleaf`: `BigDripleafBlock` (`tilt`, ticks planifiés, entité au
//                     sol, signal voisin, impact de projectile, os en poudre) ;
//   - `frogspawn`   : frai de grenouille (`FrogspawnBlock` : support eau,
//                     tick planifié 3600..12000, éclosion en têtards) ;
//   - `turtle_egg`  : œufs de tortue (`TurtleEggBlock` : empilement, éclosion
//                     random tick sur sable, écrasement/chute) ;
//   - `sniffer_egg` : œuf de sniffer (`SnifferEggBlock` : tick planifié
//                     4000/8000 + rand(300), boost mousse, éclosion) ;
//   - `sapling`     : inclut `mangrove_propagule` (âge suspendu, arbre) ;
//   - `bubble_column`: colonnes de bulles (`soul_sand`/`magma_block` +
//                     `bubble_column`, ticks planifiés, `drag`, effets
//                     d'entité, seau) ;
//   - `growth`      : `tick` de support différé de canne/cactus/bambou ;
//   - `big_dripleaf`: tige (`big_dripleaf_stem`) : support différé et tick.
//
// Le passage de random ticks (`world::tick::World::random_tick_pass`) consomme
// [`random_tick_dispatch`] : les changements **locaux** (`InPlace`) sont écrits
// sous le verrou du chunk échantillonné ; les comportements **monde** (`World`,
// accès aux voisins, à la colonne de ciel ou au worldgen) sont différés après
// libération du verrou et exécutés par [`random_tick_world`].
pub mod amethyst;
pub mod big_dripleaf;
pub mod bubble_column;
pub mod cauldron;
pub mod chorus;
pub mod composter;
pub mod concrete_powder;
pub mod copper;
pub mod coral;
pub mod crops;
pub mod dragon_egg;
pub mod dripstone;
pub mod environment;
pub mod fire;
pub mod frogspawn;
pub mod frosted_ice;
pub mod growth;
pub mod infested;
pub mod leaves;
pub mod lectern;
pub mod mushroom;
pub mod pitcher;
pub mod portal;
pub mod redstone_ore;
pub mod registry;
pub mod sapling;
pub mod scaffolding;
pub mod sniffer_egg;
pub mod sponge;
pub mod state;
pub mod turtle_egg;
pub mod waterlog;

use crate::world::chunk::{BLOCK_AIR, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::tick::{chunk_key_of, Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

pub use registry::{
    block_of_state, block_properties, cycle_state_property, default_state, install, is_air_state,
    is_door, is_installed, is_wooden_door, property, relative_block_property, state_count,
    state_name, state_properties, state_with, state_with_over,
};
pub use state::{BlockStatesDef, PropertyKind, StatePropertyDef};

/// Nature du random tick d'un **état** (Vanilla `BlockState.randomTick` +
/// `isRandomlyTicking`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RandomTickKind {
    /// L'état ne réagit pas au random tick.
    None,
    /// Changement d'état **local au chunk** (aucun accès voisin) : écrit
    /// directement sous le verrou du chunk échantillonné.
    InPlace(u16),
    /// Culture à `age` : `CropBlock.randomTick` (lumière + tirage de
    /// croissance), traité par le tick avec l'état du chunk et le RNG.
    Crop,
    /// Comportement au niveau **monde** (voisins, colonne de ciel, worldgen) :
    /// exécuté par [`random_tick_world`] après libération du verrou.
    World,
}

/// Implémentation historique du dispatch (chaîne de prédicats) : sert à
/// construire la table dense des états et de repli tant que les données
/// d'états ne sont pas installées.
fn random_tick_dispatch_slow(state: u16) -> RandomTickKind {
    let block = block_of_state(state);
    // Les tiges ont un random tick **monde** (fruit sur une case voisine).
    if crops::is_stem_block(block) {
        return RandomTickKind::World;
    }
    if crops::crop_of(block).is_some() {
        return RandomTickKind::Crop;
    }
    if fire::is_fire(block)
        || fire::is_lava(block)
        || leaves::is_leaves(block)
        || copper::is_randomly_ticking(block)
        || environment::is_environment_block(block)
        || frosted_ice::is_frosted_ice(block)
        || sapling::is_sapling(block)
        || amethyst::is_budding_amethyst(block)
        || dripstone::is_pointed_dripstone(block)
        || growth::is_growth_block(block)
        || mushroom::is_mushroom_block(block)
        || pitcher::is_pitcher_crop(block)
        || chorus::is_chorus_flower(block)
        || portal::is_portal_state(state)
        || turtle_egg::is_turtle_egg_block(block)
        || redstone_ore::is_lit_state(state)
    {
        return RandomTickKind::World;
    }
    RandomTickKind::None
}

/// Table dense `état → RandomTickKind` (un octet par état) : `random_tick_pass`
/// appelle ce dispatch pour chaque position tirée (des centaines de milliers
/// par seconde en jeu) ; la chaîne de ~18 prédicats (`OnceLock` + comparaisons
/// de blocs) est remplacée par une lecture indexée. Construite une fois depuis
/// [`random_tick_dispatch_slow`], donc strictement identique.
static RANDOM_TICK_TABLE: std::sync::OnceLock<Box<[RandomTickKind]>> =
    std::sync::OnceLock::new();

/// Dispatch du random tick d'un état : cultures (locales), puis blocs à
/// comportement monde (feu, feuilles, glace/neige, farmland, herbe, pousses).
#[inline]
pub fn random_tick_dispatch(state: u16) -> RandomTickKind {
    if is_installed() {
        let table = RANDOM_TICK_TABLE.get_or_init(|| {
            (0..state_count())
                .map(|s| random_tick_dispatch_slow(s as u16))
                .collect()
        });
        if let Some(&kind) = table.get(state as usize) {
            return kind;
        }
    }
    random_tick_dispatch_slow(state)
}

/// Random tick d'un **état** (compatibilité) : `Some(nouvel état)` pour les
/// comportements locaux (cultures), `None` sinon.
///
/// Les comportements monde passent par [`random_tick_dispatch`] +
/// [`random_tick_world`] (dispatch du planificateur `world::tick`).
pub fn random_tick_state(state: u16) -> Option<u16> {
    if crops::crop_of(block_of_state(state)).is_some() {
        return crops::random_tick_crop(state);
    }
    match random_tick_dispatch(state) {
        RandomTickKind::InPlace(next) => Some(next),
        _ => None,
    }
}

/// Blocs susceptibles de réagir à un **random tick** (Vanilla
/// `LevelChunkSection.maybeHas`) : sert de pré-filtre par palette au passage de
/// random ticks (`World::random_tick_pass`) pour ignorer en O(palette) un chunk
/// sans bloc concerné.
///
/// Union des cultures, du feu, des feuilles, des blocs d'environnement
/// (glace/neige/farmland/herbe) et des pousses.
pub fn random_tick_candidate_blocks() -> &'static [u16] {
    static BLOCKS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    if !is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        let mut blocks: Vec<u16> = crops::crop_blocks().to_vec();
        blocks.extend_from_slice(fire::candidate_blocks());
        blocks.extend_from_slice(leaves::leaves_blocks());
        blocks.extend_from_slice(copper::candidate_blocks());
        blocks.extend_from_slice(environment::candidate_blocks());
        blocks.extend(crate::minecraft_data::id_by_name("frosted_ice"));
        blocks.extend_from_slice(sapling::sapling_blocks());
        blocks.extend_from_slice(amethyst::candidate_blocks());
        blocks.extend_from_slice(dripstone::candidate_blocks());
        blocks.extend_from_slice(growth::candidate_blocks());
        blocks.extend_from_slice(mushroom::candidate_blocks());
        blocks.extend_from_slice(pitcher::candidate_blocks());
        blocks.extend_from_slice(chorus::candidate_blocks());
        blocks.extend(crate::minecraft_data::id_by_name("turtle_egg"));
        blocks.extend(crate::minecraft_data::id_by_name("redstone_ore"));
        blocks.extend(crate::minecraft_data::id_by_name("deepslate_redstone_ore"));
        blocks.push(portal::portal_block_id());
        blocks.sort_unstable();
        blocks.dedup();
        blocks
    })
}

/// Exécute le random tick **monde** d'un état à `pos` (feu, feuilles,
/// glace/neige, farmland, herbe, pousses) et renvoie les chunks dont un état a
/// changé.
///
/// Appelé par le passage de random ticks **après** libération du verrou du
/// chunk échantillonné (les comportements lisent/écrivent les chunks voisins,
/// la colonne de ciel ou passent par le worldgen).
/// Nature du random tick **monde** d'un bloc (chaîne historique de
/// `random_tick_world`). Précalculée en table dense `bloc → nature` : chaque
/// random tick monde (herbe, feuilles, farmland, pousses…) testait jusqu'à
/// seize prédicats `is_*` qui relisaient le nom du bloc à chaque appel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorldRandomTickKind {
    None,
    Stem,
    Fire,
    Lava,
    Leaves,
    Copper,
    RedstoneOre,
    Environment,
    FrostedIce,
    Sapling,
    Amethyst,
    Dripstone,
    Growth,
    Mushroom,
    Pitcher,
    Chorus,
    TurtleEgg,
    Portal,
}

impl WorldRandomTickKind {
    /// Code u8 compact pour la table dense (un octet par bloc).
    #[inline]
    fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Stem => 1,
            Self::Fire => 2,
            Self::Lava => 3,
            Self::Leaves => 4,
            Self::Copper => 5,
            Self::RedstoneOre => 6,
            Self::Environment => 7,
            Self::FrostedIce => 8,
            Self::Sapling => 9,
            Self::Amethyst => 10,
            Self::Dripstone => 11,
            Self::Growth => 12,
            Self::Mushroom => 13,
            Self::Pitcher => 14,
            Self::Chorus => 15,
            Self::TurtleEgg => 16,
            Self::Portal => 17,
        }
    }

    #[inline]
    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Stem,
            2 => Self::Fire,
            3 => Self::Lava,
            4 => Self::Leaves,
            5 => Self::Copper,
            6 => Self::RedstoneOre,
            7 => Self::Environment,
            8 => Self::FrostedIce,
            9 => Self::Sapling,
            10 => Self::Amethyst,
            11 => Self::Dripstone,
            12 => Self::Growth,
            13 => Self::Mushroom,
            14 => Self::Pitcher,
            15 => Self::Chorus,
            16 => Self::TurtleEgg,
            17 => Self::Portal,
            _ => Self::None,
        }
    }
}

/// Chaîne historique des prédicats (ordre de priorité exact conservé pour la
/// construction de la table dense).
fn world_random_tick_kind_slow(block: u16) -> WorldRandomTickKind {
    if crops::is_stem_block(block) {
        WorldRandomTickKind::Stem
    } else if fire::is_fire(block) {
        WorldRandomTickKind::Fire
    } else if fire::is_lava(block) {
        WorldRandomTickKind::Lava
    } else if leaves::is_leaves(block) {
        WorldRandomTickKind::Leaves
    } else if copper::is_randomly_ticking(block) {
        WorldRandomTickKind::Copper
    } else if redstone_ore::is_block(block) {
        WorldRandomTickKind::RedstoneOre
    } else if environment::is_environment_block(block) {
        WorldRandomTickKind::Environment
    } else if frosted_ice::is_frosted_ice(block) {
        WorldRandomTickKind::FrostedIce
    } else if sapling::is_sapling(block) {
        WorldRandomTickKind::Sapling
    } else if amethyst::is_budding_amethyst(block) {
        WorldRandomTickKind::Amethyst
    } else if dripstone::is_pointed_dripstone(block) {
        WorldRandomTickKind::Dripstone
    } else if growth::is_growth_block(block) {
        WorldRandomTickKind::Growth
    } else if mushroom::is_mushroom_block(block) {
        WorldRandomTickKind::Mushroom
    } else if pitcher::is_pitcher_crop(block) {
        WorldRandomTickKind::Pitcher
    } else if chorus::is_chorus_flower(block) {
        WorldRandomTickKind::Chorus
    } else if turtle_egg::is_turtle_egg_block(block) {
        WorldRandomTickKind::TurtleEgg
    } else if portal::is_portal_state(crate::world::block::default_state(block)) {
        // `portal::is_portal_state(state)` ne dépend que du bloc
        // (`block_of_state(state) == portal_block_id()`), donc la table par
        // bloc est exacte.
        WorldRandomTickKind::Portal
    } else {
        WorldRandomTickKind::None
    }
}

static WORLD_RANDOM_TICK_TABLE: std::sync::OnceLock<Box<[u8]>> =
    std::sync::OnceLock::new();

#[inline]
fn world_random_tick_kind(block: u16) -> WorldRandomTickKind {
    if is_installed() {
        let table = WORLD_RANDOM_TICK_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| world_random_tick_kind_slow(b as u16).code())
                .collect()
        });
        if let Some(&code) = table.get(block as usize) {
            return WorldRandomTickKind::from_code(code);
        }
    }
    world_random_tick_kind_slow(block)
}

pub fn random_tick_world(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    match world_random_tick_kind(block) {
        WorldRandomTickKind::None => Vec::new(),
        WorldRandomTickKind::Stem => crops::random_tick_stem(world, pos, rng),
        WorldRandomTickKind::Fire => fire::random_tick(world, pos, rng),
        // `LavaFluid.randomTick` : allumage autour de la lave.
        WorldRandomTickKind::Lava => fire::random_tick_lava(world, pos, rng),
        WorldRandomTickKind::Leaves => leaves::random_tick(world, pos),
        WorldRandomTickKind::Copper => copper::random_tick(world, pos, rng),
        WorldRandomTickKind::RedstoneOre => redstone_ore::random_tick(world, pos),
        WorldRandomTickKind::Environment => environment::random_tick(world, pos, rng),
        WorldRandomTickKind::FrostedIce => frosted_ice::random_tick(world, pos, rng),
        WorldRandomTickKind::Sapling => sapling::random_tick(world, pos, rng),
        WorldRandomTickKind::Amethyst => amethyst::random_tick(world, pos, rng),
        WorldRandomTickKind::Dripstone => dripstone::random_tick(world, pos, rng),
        WorldRandomTickKind::Growth => growth::random_tick(world, pos, state, rng),
        WorldRandomTickKind::Mushroom => mushroom::random_tick(world, pos, rng),
        WorldRandomTickKind::Pitcher => pitcher::random_tick(world, pos, rng),
        WorldRandomTickKind::Chorus => chorus::random_tick(world, pos, rng),
        WorldRandomTickKind::TurtleEgg => turtle_egg::random_tick(world, pos, rng),
        WorldRandomTickKind::Portal => {
            portal::random_tick(world, pos, rng);
            Vec::new()
        }
    }
}

/// Exécute le **tick planifié** d'un bloc (Vanilla `Block.tick`) servi par la
/// phase planifiée de [`World::tick`]. Aujourd'hui : le feu
/// (`FireBlock.tick`, ré-armé à chaque tick), le bureau de lecture et le
/// reset des blocs suspects (`BrushableBlock.tick` → `checkReset`). Renvoie
/// les chunks dont un état a changé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScheduledKind {
    None,
    Fire,
    Composter,
    Lectern,
    SculkCatalyst,
    PointedDripstone,
    Cauldron,
    Brushable,
    BigDripleaf,
    GrowthSupport,
    Frogspawn,
    SnifferEgg,
    Scaffolding,
    FrostedIce,
    Environment,
    CaveVines,
    Chorus,
    Coral,
    BubbleColumn,
    Leaves,
}

fn scheduled_kind_slow(block: u16) -> ScheduledKind {
    if fire::is_fire(block) {
        ScheduledKind::Fire
    } else if composter::is_composter(block) {
        ScheduledKind::Composter
    } else if lectern::is_lectern(block) {
        ScheduledKind::Lectern
    } else if crate::world::block_entity::sculk_catalyst::is_catalyst_block(block) {
        // `SculkCatalystBlock.tick` : `bloom=true` → `bloom=false` après 8 ticks.
        ScheduledKind::SculkCatalyst
    } else if dripstone::is_pointed_dripstone(block) {
        ScheduledKind::PointedDripstone
    } else if cauldron::is_cauldron(block) {
        ScheduledKind::Cauldron
    } else if crate::world::block_entity::brushable::is_brushable_block(block) {
        ScheduledKind::Brushable
    } else if big_dripleaf::is_big_dripleaf(block)
        || big_dripleaf::is_big_dripleaf_stem(block)
    {
        ScheduledKind::BigDripleaf
    } else if growth::has_support_tick(block) {
        ScheduledKind::GrowthSupport
    } else if frogspawn::is_frogspawn_block(block) {
        ScheduledKind::Frogspawn
    } else if sniffer_egg::is_sniffer_egg_block(block) {
        ScheduledKind::SnifferEgg
    } else if scaffolding::is_scaffolding(block) {
        ScheduledKind::Scaffolding
    } else if frosted_ice::is_frosted_ice(block) {
        ScheduledKind::FrostedIce
    } else if leaves::is_leaves(block) {
        ScheduledKind::Leaves
    } else if matches!(
        crate::minecraft_data::block_name(block),
        "farmland" | "dirt_path"
    ) {
        ScheduledKind::Environment
    } else if growth::is_cave_vines(block) {
        ScheduledKind::CaveVines
    } else if chorus::is_chorus_flower(block) || chorus::is_chorus_plant(block) {
        ScheduledKind::Chorus
    } else if coral::is_coral_block(block) {
        ScheduledKind::Coral
    } else if bubble_column::is_bubble_column_block(block)
        || bubble_column::is_soul_sand_block(block)
        || bubble_column::is_magma_block(block)
    {
        ScheduledKind::BubbleColumn
    } else {
        ScheduledKind::None
    }
}

static SCHEDULED_TABLE: std::sync::OnceLock<Box<[ScheduledKind]>> =
    std::sync::OnceLock::new();

#[inline]
fn scheduled_kind(block: u16) -> ScheduledKind {
    if is_installed() {
        let table = SCHEDULED_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| scheduled_kind_slow(b as u16))
                .collect()
        });
        if let Some(&kind) = table.get(block as usize) {
            return kind;
        }
    }
    scheduled_kind_slow(block)
}

pub fn scheduled_tick(world: &mut World, pos: Pos, block: u16) -> Vec<ChunkKey> {
    match scheduled_kind(block) {
        ScheduledKind::None => Vec::new(),
        ScheduledKind::Fire => fire::tick(world, pos),
        ScheduledKind::Composter => composter::scheduled_tick(world, pos),
        ScheduledKind::Lectern => lectern::scheduled_tick(world, pos),
        ScheduledKind::SculkCatalyst => {
            crate::world::block_entity::sculk_catalyst::scheduled_tick(world, pos)
        }
        ScheduledKind::PointedDripstone => dripstone::scheduled_tick(world, pos),
        ScheduledKind::Cauldron => cauldron::scheduled_tick(world, pos),
        ScheduledKind::Brushable => {
            crate::world::block_entity::brushable::scheduled_tick(world, pos)
        }
        ScheduledKind::BigDripleaf => big_dripleaf::scheduled_tick(world, pos),
        ScheduledKind::GrowthSupport => growth::scheduled_tick(world, pos),
        ScheduledKind::Frogspawn => frogspawn::scheduled_tick(world, pos),
        ScheduledKind::SnifferEgg => sniffer_egg::scheduled_tick(world, pos),
        ScheduledKind::Scaffolding => scaffolding::scheduled_tick(world, pos),
        ScheduledKind::FrostedIce => frosted_ice::scheduled_tick(world, pos),
        ScheduledKind::Leaves => leaves::scheduled_tick(world, pos),
        ScheduledKind::Environment => environment::scheduled_tick(world, pos, block),
        ScheduledKind::CaveVines => growth::cave_vines_scheduled_tick(world, pos),
        ScheduledKind::Chorus => chorus::scheduled_tick(world, pos),
        ScheduledKind::Coral => coral::scheduled_tick(world, pos),
        ScheduledKind::BubbleColumn => bubble_column::scheduled_tick(world, pos, block),
    }
}

/// Hook de voisinage **bloc** (`updateShape`/`neighborChanged` approchés) :
/// appelé par `World::on_neighbor_changed` (dans `world::fluid::sim`) pour la
/// position éditée et ses 6 voisins. Seuls les blocs portés par ce lot
/// réagissent :
///   - `pointed_dripstone` : recalcul d'épaisseur / planification de chute ;
///   - cristaux d'améthyste : retrait si le support n'est plus plein ;
///   - pousses (`SaplingBlock`/`MangrovePropaguleBlock`) : retrait si le
///     support/les feuilles manquent ;
///   - cultures et tiges attachées : retrait si le `farmland` ou la lumière
///     manquent (`CropBlock.canSurvive`) ;
///   - `bell` : support perdu → air, mur simple ↔ double (`BellBlock.updateShape`) ;
///   - `farmland`/`dirt_path` : bloc solide au-dessus → tick planifié à 1 tick
///     (retour en terre, `FarmBlock`/`DirtPathBlock.updateShape`) ;
///   - blocs suspects (`BrushableBlock.updateShape`) : planification du
///     contrôle de chute à 2 ticks (`schedule_fall_check`) ;
///   - feuilles (`LeavesBlock.updateShape`) : planification d'un tick de
///     recalcul de distance à 1 tick (cascade de décomposition), eau si
///     `waterlogged` ;
///   - feu / feu d'âme (`FireBlock.updateShape` / `SoulFireBlock.updateShape`) :
///     retrait immédiat si le support ou les voisins inflammables manquent,
///     réévaluation de l'état (`BaseFireBlock.getState` : `soul_fire` sur
///     sable/terre des âmes) et replanification du tick (`FireBlock.onPlace`) ;
///   - `sponge` : `SpongeBlock.onPlace`/`neighborChanged` → absorption de
///     l'eau (`maxDepth` 6, max 64 blocs) et passage en `wet_sponge` ;
///   - `wet_sponge` : `WetSpongeBlock.onPlace` → séchage en `sponge` en
///     dimension ultra-chaude (Nether), `levelEvent(2009)` et son
///     `block.fire.extinguish`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NeighborKind {
    None,
    Dripstone,
    Amethyst,
    Sapling,
    Crops,
    Bell,
    Campfire,
    Brushable,
    BigDripleaf,
    CaveVines,
    GrowthSupport,
    Mushroom,
    Pitcher,
    Chorus,
    Coral,
    ConcretePowder,
    Frogspawn,
    Scaffolding,
    Sponge,
    WetSponge,
    Environment,
    BubbleColumn,
    Leaves,
    Fire,
}

fn neighbor_kind_slow(block: u16) -> NeighborKind {
    if dripstone::is_pointed_dripstone(block) {
        NeighborKind::Dripstone
    } else if amethyst::is_amethyst_cluster(block) {
        NeighborKind::Amethyst
    } else if sapling::is_sapling(block) {
        NeighborKind::Sapling
    } else if crops::crop_of(block).is_some()
        || crops::is_stem_block(block)
        || matches!(
            crate::minecraft_data::block_name(block),
            "attached_pumpkin_stem" | "attached_melon_stem"
        )
    {
        NeighborKind::Crops
    } else if crate::world::block_entity::bell::is_bell_block(block) {
        NeighborKind::Bell
    } else if crate::world::block_entity::campfire::is_campfire_block(block) {
        NeighborKind::Campfire
    } else if crate::world::block_entity::brushable::is_brushable_block(block) {
        NeighborKind::Brushable
    } else if big_dripleaf::is_big_dripleaf(block)
        || big_dripleaf::is_big_dripleaf_stem(block)
    {
        NeighborKind::BigDripleaf
    } else if growth::is_cave_vines(block) {
        NeighborKind::CaveVines
    } else if growth::has_support_tick(block) {
        NeighborKind::GrowthSupport
    } else if mushroom::is_mushroom_block(block) {
        NeighborKind::Mushroom
    } else if pitcher::is_pitcher_crop(block) {
        NeighborKind::Pitcher
    } else if chorus::is_chorus_flower(block) || chorus::is_chorus_plant(block) {
        NeighborKind::Chorus
    } else if coral::is_coral_block(block) {
        NeighborKind::Coral
    } else if concrete_powder::is_concrete_powder(block) {
        NeighborKind::ConcretePowder
    } else if frogspawn::is_frogspawn_block(block) {
        NeighborKind::Frogspawn
    } else if scaffolding::is_scaffolding(block) {
        NeighborKind::Scaffolding
    } else if sponge::is_sponge_block(block) {
        NeighborKind::Sponge
    } else if sponge::is_wet_sponge_block(block) {
        NeighborKind::WetSponge
    } else if leaves::is_leaves(block) {
        NeighborKind::Leaves
    } else if matches!(
        crate::minecraft_data::block_name(block),
        "farmland" | "dirt_path"
    ) {
        NeighborKind::Environment
    } else if bubble_column::is_bubble_column_block(block)
        || bubble_column::is_soul_sand_block(block)
        || bubble_column::is_magma_block(block)
    {
        NeighborKind::BubbleColumn
    } else if fire::is_fire(block) || fire::is_soul_fire(block) {
        NeighborKind::Fire
    } else {
        NeighborKind::None
    }
}

static NEIGHBOR_TABLE: std::sync::OnceLock<Box<[NeighborKind]>> =
    std::sync::OnceLock::new();

#[inline]
fn neighbor_kind(block: u16) -> NeighborKind {
    if is_installed() {
        let table = NEIGHBOR_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| neighbor_kind_slow(b as u16))
                .collect()
        });
        if let Some(&kind) = table.get(block as usize) {
            return kind;
        }
    }
    neighbor_kind_slow(block)
}

pub fn block_neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    if !is_installed() {
        return Vec::new();
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    match neighbor_kind(block) {
        NeighborKind::None => Vec::new(),
        NeighborKind::Dripstone => dripstone::neighbor_update(world, pos),
        NeighborKind::Amethyst => amethyst::neighbor_update(world, pos),
        NeighborKind::Sapling => sapling::neighbor_update(world, pos),
        NeighborKind::Crops => crops::neighbor_update(world, pos),
        NeighborKind::Bell => crate::world::block_entity::bell::neighbor_update(world, pos),
        NeighborKind::Campfire => {
            crate::world::block_entity::campfire::neighbor_update(world, pos)
        }
        NeighborKind::Brushable => {
            // `BrushableBlock.updateShape` : `scheduleTick(pos, this, 2)` ; la
            // chute est ensuite exécutée par la file des blocs tombants
            // (`FallingBlockEntity.fall` + `disableDrop`).
            crate::entity::falling_block::schedule_fall_check(pos.0, pos.1, pos.2, 2);
            Vec::new()
        }
        NeighborKind::BigDripleaf => big_dripleaf::neighbor_update(world, pos),
        NeighborKind::CaveVines => growth::cave_vines_neighbor_update(world, pos),
        NeighborKind::GrowthSupport => growth::neighbor_update(world, pos),
        NeighborKind::Mushroom => mushroom::neighbor_update(world, pos),
        NeighborKind::Pitcher => pitcher::neighbor_update(world, pos),
        NeighborKind::Chorus => chorus::neighbor_update(world, pos),
        NeighborKind::Coral => coral::neighbor_update(world, pos),
        NeighborKind::ConcretePowder => concrete_powder::neighbor_update(world, pos),
        NeighborKind::Frogspawn => frogspawn::neighbor_update(world, pos),
        NeighborKind::Scaffolding => scaffolding::neighbor_update(world, pos),
        NeighborKind::Sponge => sponge::neighbor_update(world, pos),
        NeighborKind::WetSponge => sponge::wet_neighbor_update(world, pos),
        NeighborKind::Environment => environment::neighbor_update(world, pos),
        NeighborKind::BubbleColumn => bubble_column::neighbor_update(world, pos),
        NeighborKind::Leaves => leaves::neighbor_update(world, pos),
        NeighborKind::Fire => fire::neighbor_update(world, pos),
    }
}

/// `ServerLevel.tickChunk` — phase de **précipitation** : Vanilla tire un
/// échantillon par section de 16³ et applique `handlePrecipitation` au bloc
/// sous la hauteur de pluie. Ici, chaque chunk contenant un chaudron est
/// parcouru et chaque chaudron exposé reçoit son tirage (5 %), ce qui approxime
/// l'échantillon par section sans heightmap. Seuls les blocs portés par
/// [`cauldron`] réagissent (remplissage à la pluie) ; renvoie les chunks
/// modifiés.
///
/// Appelée par [`World::tick`] juste après les random ticks. Les chunks sans
/// chaudron sont ignorés en O(palette) (`Chunk::contains_block`).
pub fn precipitation_tick(world: &mut World, rng: &mut u32) -> Vec<ChunkKey> {
    if !is_installed() || !environment::is_raining() {
        return Vec::new();
    }
    if cauldron::block_ids().is_empty() {
        return Vec::new();
    }
    let mut dirty: Vec<ChunkKey> = Vec::new();
    // Vanilla `ServerChunkCache.tickChunks` ne parcourt que les chunks
    // « ticking » (distance de simulation) ; sans joueur, tous les chunks
    // chargés triés. Le tampon de clés est réutilisé entre ticks.
    let mut keys = std::mem::take(&mut world.tick_scratch.keys);
    crate::world::tick::collect_tick_chunk_keys(world, &mut keys);
    // Tampon réutilisé d'un chunk à l'autre : un chunk sans chaudron (cas
    // majoritaire) ne fait plus de `collect()` (une allocation vide par chunk
    // et par tick, soit ~625 allocations × 20 Hz dans un rayon de rendu 16).
    let mut positions =
        std::mem::take(&mut world.tick_scratch.cauldron_positions);
    for &key in &keys {
        // Index des chunks à chaudron : seuls ceux-ci sont verrouillés chaque
        // tick. Un chunk jamais examiné (insertion directe dans les tests ou
        // monde hors `note_chunk_portals`) est contrôlé une première fois via
        // le cache de palette, puis mémorisé dans `cauldron_chunks_scanned`.
        if !world.cauldron_chunks.contains(&key) {
            if world.cauldron_chunks_scanned.contains(&key) {
                continue;
            }
            let has = match world.chunks.get(&key) {
                Some(arc) => match arc.lock() {
                    Ok(mut chunk) => !chunk.cauldron_positions().is_empty(),
                    Err(_) => true,
                },
                None => continue,
            };
            world.cauldron_chunks_scanned.insert(key);
            if !has {
                continue;
            }
            world.cauldron_chunks.insert(key);
        }
        world.cauldron_chunks_scanned.insert(key);
        positions.clear();
        // Positions en cache dans le chunk (invalidées à chaque pose/retrait
        // de chaudron ; un chunk sans chaudron mémorise une liste vide après
        // le simple contrôle de palette) : les ticks de pluie ne re-scannent
        // plus les 98 304 voxels du chunk.
        {
            let Some(arc) = world.chunks.get(&key) else {
                continue;
            };
            let Ok(mut chunk) = arc.lock() else {
                continue;
            };
            for &(x, y, z) in chunk.cauldron_positions() {
                positions.push((
                    key.0 * CHUNK_SIZE_X as i32 + x as i32,
                    y as i32,
                    key.1 * CHUNK_SIZE_Z as i32 + z as i32,
                ));
            }
        }
        // Tous les chaudrons ont disparu (cassés/remplacés) : le chunk sort de
        // l'index jusqu'à la prochaine pose (`set_state_world_no_update`).
        if positions.is_empty() {
            world.cauldron_chunks.remove(&key);
            continue;
        }
        for &pos in &positions {
            for changed_key in cauldron::handle_precipitation(world, pos, rng) {
                if !dirty.contains(&changed_key) {
                    dirty.push(changed_key);
                }
            }
        }
    }
    world.tick_scratch.keys = keys;
    world.tick_scratch.cauldron_positions = positions;
    dirty
}

/// Écrit `state` à `pos` via le monde (Vanilla `setBlock(..., 3)`) et
/// enregistre le chunk touché dans `dirty` (dédupliqué).
///
/// Même comportement que [`World::set_state_world`] (notification de voisinage
/// groupée pendant [`World::tick`], synchrone sinon) ; renvoie `true` si
/// l'écriture a eu lieu.
///
/// **Allumage du TNT par le feu** : quand le feu consume un bloc
/// (`FireBlock.checkBurnOut` → mise à l'air), `TntBlock` s'**amorce** au lieu
/// de disparaître (`TntBlock.explode` — le feu est le seul chemin de mise à
/// l'air d'un TNT qui passe par ici).

/// `Block.pushEntitiesUp(oldState, newState, level, pos)` (1.20.1) : calcule
/// la forme de collision `newState \ oldState` en coordonnées monde et, si
/// elle est non vide, met en file le soulèvement des entités qui la
/// recouvrent (`World::pending_entity_pushes`, drainé par l'app qui possède
/// joueur et mobs : `App::apply_pending_entity_pushes`).
///
/// À appeler **avant ou après** l'écriture du bloc (les deux états sont
/// passés explicitement, comme Vanilla qui reçoit `blockstate`/`blockstate1`).
/// Retourne vrai si une forme non vide a été enregistrée.
pub fn push_entities_up(
    world: &mut World,
    pos: Pos,
    old_state: u16,
    new_state: u16,
) -> bool {
    let boxes = crate::physics::collision::collision_only_second_boxes(
        old_state,
        new_state,
        [pos.0, pos.1, pos.2],
    );
    if boxes.is_empty() {
        return false;
    }
    world
        .pending_entity_pushes
        .push(crate::physics::collision::PendingEntityPush { pos, boxes });
    true
}

pub(crate) fn edit_world(
    world: &mut World,
    pos: Pos,
    state: u16,
    dirty: &mut Vec<ChunkKey>,
) -> bool {
    if state == BLOCK_AIR {
        let current = world.get_state_world(pos.0, pos.1, pos.2);
        if crate::world::block_entity::tnt::is_tnt_block(block_of_state(current)) {
            crate::world::block_entity::tnt::prime_at(
                world,
                pos,
                crate::world::block_entity::tnt::TntTrigger::Fire,
            );
        }
    }
    if world.set_state_world_no_update(pos.0, pos.1, pos.2, state) {
        world.queue_neighbor_update(pos);
        let key = chunk_key_of(pos);
        if !dirty.contains(&key) {
            dirty.push(key);
        }
        true
    } else {
        false
    }
}

/// `BaseFireBlock.canBePlacedAt` + `getState` : pose un feu à `pos` si la case
/// est vide et qu'il peut survivre (sol plein dessous ou voisin inflammable).
/// Utilisé par le comportement de briquet d'un distributeur
/// (`DispenseItemBehavior` de `Items.FLINT_AND_STEEL`).
///
/// L'état posé est celui de `FireBlock.getStateForPlacement` : état par défaut
/// si le sol est inflammable ou plein, sinon propriétés directionnelles
/// marquées pour les voisins inflammables. Le premier tick planifié est posé
/// ici (Vanilla `onPlace`), la suite est ré-armée par le tick lui-même.
pub fn place_fire_at(world: &mut World, pos: Pos) -> bool {
    let target = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_air_state(target) {
        return false;
    }
    let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
    let below_solid = crate::world::chunk::Chunk::is_solid(block_of_state(below));
    let near_fuel = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ]
    .iter()
    .any(|d| fire::can_burn(world.get_state_world(pos.0 + d.0, pos.1 + d.1, pos.2 + d.2)));
    // `canSurvive` : `isFaceSturdy(below, UP) || isValidFireLocation`.
    if !(below_solid || near_fuel) {
        return false;
    }
    let below_name =
        crate::minecraft_data::block_name(block_of_state(below));
    let soul = matches!(below_name, "soul_sand" | "soul_soil");
    // `BaseFireBlock.getState` : feu d'âme sur sable/terre des âmes, sinon
    // `FireBlock.getStateForPlacement` (propriétés directionnelles).
    let mut state = if soul {
        crate::minecraft_data::id_by_name("soul_fire")
            .map(default_state)
            .unwrap_or_else(|| default_state(fire::fire_block()))
    } else {
        default_state(fire::fire_block())
    };
    if !soul && !fire::can_burn(below) && !below_solid {
        for (delta, name) in [
            ((-1, 0, 0), "west"),
            ((1, 0, 0), "east"),
            ((0, 0, -1), "north"),
            ((0, 0, 1), "south"),
            ((0, 1, 0), "up"),
        ] {
            let neighbor = world.get_state_world(pos.0 + delta.0, pos.1 + delta.1, pos.2 + delta.2);
            let value = if fire::can_burn(neighbor) {
                "true"
            } else {
                "false"
            };
            state = state_with_over(state, &[(name, value)]).unwrap_or(state);
        }
    }
    world.set_state_world(pos.0, pos.1, pos.2, state);
    // `BaseFireBlock.onPlace` : un feu posé dans un cadre d'obsidienne
    // l'allume (`findEmptyPortalShape`).
    let _ = portal::try_ignite_portal_from_fire(world, pos);
    // Vanilla `FireBlock.onPlace` (feu ordinaire uniquement ; `SoulFireBlock`
    // n'hérite que de `BaseFireBlock.onPlace` et ne planifie aucun tick) :
    // premier tick dans 30 + rand(10) ticks, RNG consommé une fois.
    if block_of_state(state) == fire::fire_block() {
        let mut rng = world.random_tick_rng;
        let delay = fire::tick_delay(&mut rng);
        world.random_tick_rng = rng;
        world.schedule_block_tick(pos, fire::fire_block(), delay, TickPriority::Normal);
    }
    true
}

// ─────────────────── Propriétés physiques des blocs (Vanilla) ───────────────
//
// `BlockBehaviour.Properties` 1.20.1 : friction par défaut 0,6, facteurs de
// vitesse et de saut par défaut 1,0. Seuls les blocs qui les surchargent dans
// `Blocks.java` diffèrent (valeurs exactes du code Java) :
//   - friction : glace/glace compactée/glace givrée 0,98, glace bleue 0,989,
//     bloc de slime 0,8 ;
//   - speedFactor : sable des âmes 0,4, bloc de miel 0,4 ;
//   - jumpFactor : bloc de miel 0,5.
//
// `Entity.getBlockPosBelowThatAffectsMyMovement()` = `getOnPos(0.500001F)` :
// bloc sous `y - 0,500001`. `Entity.getBlockSpeedFactor()` lit d'abord le bloc
// aux pieds (sauf eau/bulle où il s'arrête), puis le bloc du dessous seulement
// si le facteur des pieds vaut 1,0.

/// Propriétés physiques d'un bloc (`BlockBehaviour.Properties` 1.20.1) :
/// friction, facteur de vitesse et facteur de saut.
#[derive(Clone, Copy)]
struct BlockPhysicsProps {
    friction: f32,
    speed_factor: f32,
    jump_factor: f32,
    /// `water` ou `bubble_column` : `Entity.getBlockSpeedFactor` s'arrête au
    /// bloc aux pieds sans consulter celui du dessous.
    waterlike: bool,
    /// Bloc du tag `#minecraft:soul_speed_blocks` (`soul_sand`/`soul_soil`).
    soul_speed_block: bool,
}

impl BlockPhysicsProps {
    const DEFAULT: Self = Self {
        friction: 0.6,
        speed_factor: 1.0,
        jump_factor: 1.0,
        waterlike: false,
        soul_speed_block: false,
    };

    fn from_name(name: &str) -> Self {
        Self {
            friction: match name {
                "ice" | "packed_ice" | "frosted_ice" => 0.98,
                "blue_ice" => 0.989,
                "slime_block" => 0.8,
                _ => 0.6,
            },
            speed_factor: match name {
                "soul_sand" | "honey_block" => 0.4,
                _ => 1.0,
            },
            jump_factor: match name {
                "honey_block" => 0.5,
                _ => 1.0,
            },
            waterlike: matches!(name, "water" | "bubble_column"),
            soul_speed_block: matches!(name, "soul_sand" | "soul_soil"),
        }
    }
}

/// Table dense `id de bloc → propriétés physiques`, construite une seule fois
/// après chargement des données Prismarine. `block_friction`,
/// `block_speed_factor` et `block_jump_factor` sont appelées à chaque tick de
/// physique (joueur, mobs, particules, véhicules) : sans table, chacune
/// refaisait `block_name` + correspondance de chaînes.
static BLOCK_PHYSICS_PROPS: std::sync::OnceLock<Vec<BlockPhysicsProps>> =
    std::sync::OnceLock::new();

#[inline]
fn block_physics_props(block: u16) -> BlockPhysicsProps {
    if let Some(table) = BLOCK_PHYSICS_PROPS.get() {
        if let Some(&props) = table.get(block as usize) {
            return props;
        }
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 || block as usize >= count {
        return BlockPhysicsProps::from_name(crate::minecraft_data::block_name(block));
    }
    let table = BLOCK_PHYSICS_PROPS.get_or_init(|| {
        (0..count)
            .map(|id| {
                BlockPhysicsProps::from_name(crate::minecraft_data::block_name(id as u16))
            })
            .collect()
    });
    table
        .get(block as usize)
        .copied()
        .unwrap_or(BlockPhysicsProps::DEFAULT)
}

/// `Block.getFriction()` (Vanilla `BlockBehaviour.Properties.friction`).
#[inline]
pub fn block_friction(block: u16) -> f32 {
    block_physics_props(block).friction
}

/// `Block.getSpeedFactor()` (Vanilla `BlockBehaviour.Properties.speedFactor`).
#[inline]
pub fn block_speed_factor(block: u16) -> f32 {
    block_physics_props(block).speed_factor
}

/// `Block.getJumpFactor()` (`BlockBehaviour.Properties.jumpFactor`).
#[inline]
pub fn block_jump_factor(block: u16) -> f32 {
    block_physics_props(block).jump_factor
}

/// Bloc du tag `#minecraft:soul_speed_blocks` (`soul_sand`, `soul_soil`),
/// lu depuis la table dense (sans `block_name` par appel).
#[inline]
pub fn is_soul_speed_block(block: u16) -> bool {
    block_physics_props(block).soul_speed_block
}

/// Bloc sous `(x, y, z)` au sens de `getBlockPosBelowThatAffectsMyMovement`
/// (`getOnPos(0.500001F)`), utilisé pour la friction et les facteurs de saut.
#[inline]
pub fn block_below_affects_movement(world: &crate::world::world::World, x: f32, y: f32, z: f32) -> u16 {
    let bx = x.floor() as i32;
    let by = (y - 0.500001_f32).floor() as i32;
    let bz = z.floor() as i32;
    world.get_block_world(bx, by, bz)
}

/// Friction du bloc sous les pieds (`getBlockPosBelowThatAffectsMyMovement`).
#[inline]
pub fn friction_below(world: &crate::world::world::World, x: f32, y: f32, z: f32) -> f32 {
    block_friction(block_below_affects_movement(world, x, y, z))
}

/// Facteur de saut du bloc sous les pieds
/// (`Entity.getBlockJumpFactor` : bloc aux pieds s'il n'est pas 1,0, sinon
/// celui du dessous).
pub fn jump_factor_at(world: &crate::world::world::World, x: f32, y: f32, z: f32) -> f32 {
    let bx = x.floor() as i32;
    let by = y.floor() as i32;
    let bz = z.floor() as i32;
    // `getJumpFactor` regarde le bloc à `blockPosition()` (pieds) puis celui
    // sous les pieds : `blockPosition()` de l'entité est `y.floor()`.
    let f = block_jump_factor(world.get_block_world(bx, by, bz));
    if f == 1.0 {
        block_jump_factor(block_below_affects_movement(world, x, y, z))
    } else {
        f
    }
}

/// Facteur de vitesse au sol (`Entity.getBlockSpeedFactor`) : bloc aux pieds
/// (l'eau et la colonne de bulles court-circuitent le bloc du dessous), sinon
/// celui sous les pieds si le facteur des pieds vaut 1,0.
pub fn speed_factor_at(world: &crate::world::world::World, x: f32, y: f32, z: f32) -> f32 {
    let bx = x.floor() as i32;
    let by = y.floor() as i32;
    let bz = z.floor() as i32;
    let feet = world.get_block_world(bx, by, bz);
    let props = block_physics_props(feet);
    if props.waterlike {
        return props.speed_factor;
    }
    if props.speed_factor == 1.0 {
        block_speed_factor(block_below_affects_movement(world, x, y, z))
    } else {
        props.speed_factor
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_OAK_LEAVES, BLOCK_STONE, BLOCK_WHEAT};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Le dispatch couvre les cultures (local) et les blocs à comportement
    /// monde ; la compatibilité `random_tick_state` ne rend que le local.
    #[test]
    fn dispatch_et_compatibilite() {
        data();
        let wheat = state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        let advanced = random_tick_state(wheat).expect("culture locale");
        assert_eq!(property(advanced, "age"), Some("1"));
        assert_eq!(random_tick_state(default_state(BLOCK_STONE)), None);

        let leaves = default_state(BLOCK_OAK_LEAVES);
        assert_eq!(random_tick_dispatch(leaves), RandomTickKind::World);
        assert_eq!(random_tick_state(leaves), None);
    }

    /// Le pré-filtre couvre tous les blocs dispatchés en `World`.
    #[test]
    fn candidats_couvrent_le_dispatch_monde() {
        data();
        let candidates = random_tick_candidate_blocks();
        for name in [
            "fire",
            "oak_leaves",
            "ice",
            "snow",
            "farmland",
            "grass_block",
            "mycelium",
            "oak_sapling",
            "frosted_ice",
        ] {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            assert!(candidates.contains(&id), "{name} candidat");
            let state = default_state(id);
            assert_eq!(
                random_tick_dispatch(state),
                RandomTickKind::World,
                "{name} dispatché monde"
            );
        }
    }

    /// `edit_world` écrit et enregistre le chunk touché (dédupliqué).
    #[test]
    fn edit_world_trace_le_chunk() {
        data();
        let mut world = World::with_seed(1);
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        let mut dirty = Vec::new();
        assert!(edit_world(
            &mut world,
            (8, 300, 8),
            default_state(BLOCK_STONE),
            &mut dirty
        ));
        assert_eq!(dirty, vec![(0, 0)]);
        // Deuxième écriture même chunk : pas de doublon.
        assert!(edit_world(
            &mut world,
            (9, 300, 8),
            default_state(BLOCK_STONE),
            &mut dirty
        ));
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_STONE);
    }

    /// **Allumage du TNT par le feu** : `edit_world` met le bloc à l'air (le
    /// feu consume le TNT) mais **amorce** d'abord un `PrimedTnt`
    /// (`TntBlock.explode`), fuse 80.
    #[test]
    fn edit_world_primes_tnt_instead_of_removing() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::tnt::clear_primed();
        let mut world = World::with_seed(2);
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        let tnt = crate::minecraft_data::id_by_name("tnt").expect("tnt");
        world.set_block_world(8, 300, 8, tnt);
        let mut dirty = Vec::new();
        assert!(edit_world(&mut world, (8, 300, 8), BLOCK_AIR, &mut dirty));
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_AIR,
            "le TNT brûlé disparaît"
        );
        assert_eq!(
            crate::world::block_entity::tnt::primed_count(),
            1,
            "et s'amorce"
        );
        let primed = crate::world::block_entity::tnt::take_primed();
        assert_eq!(primed[0].fuse, crate::world::block_entity::tnt::TNT_FUSE);
        crate::world::block_entity::tnt::clear_primed();
    }

    /// `place_fire_at` : feu posé sur un sol solide (état par défaut + premier
    /// tick planifié) ; refusé sur une case occupée ou sans support.
    #[test]
    fn place_fire_at_requires_air_and_support() {
        data();
        let mut world = World::with_seed(3);
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        assert!(place_fire_at(&mut world, (8, 300, 8)), "sol solide : posé");
        assert!(fire::is_fire(world.get_block_world(8, 300, 8)));
        assert_eq!(world.ticks.len(), 1, "premier tick du feu planifié");

        // Case occupée : refusé.
        assert!(!place_fire_at(&mut world, (8, 300, 8)), "case occupée");
        // En l'air sans support ni voisin inflammable : refusé.
        assert!(!place_fire_at(&mut world, (5, 305, 5)), "sans support");
    }
    /// `BlockState.updateShape` vivant : les barrières se connectent au bloc
    /// adjacent posé par le joueur (ou une commande) et se déconnectent quand
    /// il disparaît ; un escalier prend sa forme par rapport à l'escalier
    /// voisin.
    #[test]
    fn voisinage_met_a_jour_les_formes_de_connexion() {
        data();
        let mut world = World::with_seed(4);
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        let stone = crate::world::block::default_state(BLOCK_STONE);
        let air = crate::world::block::default_state(0);
        let fence = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("oak_fence").unwrap(),
        );
        // La barrière est posée d'abord ; la pierre voisine posée ensuite
        // déclenche `updateShape` de la barrière (comme `setBlock(..., 3)`).
        world.set_state_world(9, 300, 8, fence);
        world.set_state_world(8, 300, 8, stone);
        assert_eq!(
            property(world.get_state_world(9, 300, 8), "west"),
            Some("true"),
            "barrière connectée à la pierre ouest"
        );
        // Un second bloc de pierre à l'est : la barrière suit.
        world.set_state_world(10, 300, 8, stone);
        assert_eq!(
            property(world.get_state_world(9, 300, 8), "east"),
            Some("true")
        );
        // Retrait de la pierre ouest : la connexion ouest disparaît.
        world.set_state_world(8, 300, 8, air);
        assert_eq!(
            property(world.get_state_world(9, 300, 8), "west"),
            Some("false")
        );

        // Escalier : forme `outer_right` quand l'escalier devant est
        // perpendiculaire (`StairBlock.getStairsShape`).
        let stairs_east = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("oak_stairs").unwrap(),
            &[("facing", "east"), ("half", "bottom")],
        )
        .unwrap();
        let stairs_south = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("oak_stairs").unwrap(),
            &[("facing", "south"), ("half", "bottom")],
        )
        .unwrap();
        world.set_state_world(0, 300, 0, stairs_east);
        world.set_state_world(1, 300, 0, stairs_south);
        assert_eq!(
            property(world.get_state_world(0, 300, 0), "shape"),
            Some("outer_right")
        );
        // Pose par le joueur / commande : l'état lui-même est formé avant
        // écriture (`shape_for_placement`).
        let shaped = {
            let view = crate::world::gen::shape_update::ReadOnlyShapeWorld(&world);
            crate::world::gen::shape_update::shape_for_placement(fence, &view, (9, 300, 8))
        };
        assert_eq!(property(shaped, "east"), Some("true"));
    }

    /// Support vivant : casser le bloc sous une torche la retire et dépose son
    /// butin (`updateOrDestroy` → `destroyBlock`).
    #[test]
    fn casser_le_support_d_une_torche_la_retire_avec_butin() {
        data();
        let mut world = World::with_seed(5);
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(0, 0))),
        );
        let stone = crate::world::block::default_state(BLOCK_STONE);
        let air = crate::world::block::default_state(0);
        let torch = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("torch").unwrap(),
        );
        world.set_state_world(8, 299, 8, stone);
        world.set_state_world(8, 300, 8, torch);
        assert_eq!(
            crate::minecraft_data::block_name(world.get_block_world(8, 300, 8)),
            "torch"
        );
        world.set_state_world(8, 299, 8, air);
        assert_eq!(
            crate::minecraft_data::block_name(world.get_block_world(8, 300, 8)),
            "air",
            "torche sans support retirée"
        );
        assert!(
            world
                .pending_piston_drops
                .iter()
                .any(|(p, st)| *p == (8, 300, 8) && *st == torch),
            "butin de la torche"
        );
    }

    /// Les tables denses de dispatch (`random tick`, tick planifié, voisinage)
    /// donnent exactement le même résultat que les chaînes de prédicats pour
    /// tous les états/blocs installés (et pour un état/bloc inconnu).
    #[test]
    fn dispatch_dense_equivaut_aux_predicats_pour_tous_les_etats_et_blocs() {
        data();
        let states = state_count() as u32;
        assert!(states > 20_000, "registre d'états installé");
        for state in 0..states as u16 {
            assert_eq!(
                random_tick_dispatch(state),
                random_tick_dispatch_slow(state),
                "random tick état {state}"
            );
        }
        assert_eq!(
            random_tick_dispatch(u16::MAX),
            random_tick_dispatch_slow(u16::MAX)
        );
        let blocks = crate::minecraft_data::block_count() as u32;
        assert!(blocks > 500);
        for block in 0..blocks as u16 {
            assert_eq!(
                scheduled_kind(block),
                scheduled_kind_slow(block),
                "tick planifié bloc {block}"
            );
            assert_eq!(
                neighbor_kind(block),
                neighbor_kind_slow(block),
                "voisinage bloc {block}"
            );
        }
        assert_eq!(scheduled_kind(u16::MAX), scheduled_kind_slow(u16::MAX));
        assert_eq!(neighbor_kind(u16::MAX), neighbor_kind_slow(u16::MAX));
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 appels de
    /// `random_tick_dispatch` sur un mélange réaliste d'états (air majoritaire,
    /// pierre, herbe, feuilles, blé, bûche, torche, eau), ancienne chaîne de
    /// prédicats vs table dense.
    /// `cargo test --bin minecraft_rs --profile test bench_dispatch_blocs_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_dispatch_blocs_dense() {
        data();
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        let states: Vec<u16> = vec![
            default_state(0),
            default_state(0),
            default_state(0),
            default_state(BLOCK_STONE),
            default_state(id("grass_block")),
            default_state(BLOCK_OAK_LEAVES),
            state_with(BLOCK_WHEAT, &[("age", "3")]).unwrap(),
            default_state(id("oak_log")),
            default_state(id("torch")),
            default_state(id("water")),
        ];
        let kind_code = |k: RandomTickKind| match k {
            RandomTickKind::None => 0u64,
            RandomTickKind::InPlace(v) => 1 + v as u64,
            RandomTickKind::Crop => 2,
            RandomTickKind::World => 3,
        };
        let n = 200_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let k = random_tick_dispatch_slow(states[i % states.len()]);
                acc_slow += kind_code(k) + 1;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let k = random_tick_dispatch(states[i % states.len()]);
                acc_fast += kind_code(k) + 1;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[BLOCK-DISPATCH] {n} appels : prédicats {best_slow:.3} ms → table dense {best_fast:.3} ms (×{:.2})",
            best_slow / best_fast.max(1e-9)
        );
    }

    /// Table dense des propriétés physiques : mêmes valeurs Vanilla que
    /// `BlockBehaviour.Properties` sur les blocs à surcharge, défauts sinon,
    /// drapeaux `waterlike`/`soul_speed_block` corrects.
    #[test]
    fn props_physiques_denses_conformes() {
        data();
        let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or_else(|| panic!("{n}"));
        assert!((block_friction(id("ice")) - 0.98).abs() < 1e-6);
        assert!((block_friction(id("packed_ice")) - 0.98).abs() < 1e-6);
        assert!((block_friction(id("frosted_ice")) - 0.98).abs() < 1e-6);
        assert!((block_friction(id("blue_ice")) - 0.989).abs() < 1e-6);
        assert!((block_friction(id("slime_block")) - 0.8).abs() < 1e-6);
        assert!((block_friction(id("stone")) - 0.6).abs() < 1e-6);
        assert!((block_speed_factor(id("soul_sand")) - 0.4).abs() < 1e-6);
        assert!((block_speed_factor(id("honey_block")) - 0.4).abs() < 1e-6);
        assert!((block_speed_factor(id("stone")) - 1.0).abs() < 1e-6);
        assert!((block_jump_factor(id("honey_block")) - 0.5).abs() < 1e-6);
        assert!((block_jump_factor(id("stone")) - 1.0).abs() < 1e-6);
        assert!(is_soul_speed_block(id("soul_sand")));
        assert!(is_soul_speed_block(id("soul_soil")));
        assert!(!is_soul_speed_block(id("stone")));
        assert!(block_physics_props(id("water")).waterlike);
        assert!(block_physics_props(id("bubble_column")).waterlike);
        assert!(!block_physics_props(id("stone")).waterlike);
        // Hachage hors registre / id inconnu : repli sans panique.
        assert_eq!(block_friction(u16::MAX), 0.6);
        // Cohérence sur tout le registre.
        for b in 0..crate::minecraft_data::block_count() as u16 {
            let name = crate::minecraft_data::block_name(b);
            let expected = BlockPhysicsProps::from_name(name);
            assert_eq!(block_friction(b), expected.friction, "{name}");
            assert_eq!(block_speed_factor(b), expected.speed_factor, "{name}");
            assert_eq!(block_jump_factor(b), expected.jump_factor, "{name}");
            assert_eq!(is_soul_speed_block(b), expected.soul_speed_block, "{name}");
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 lectures des
    /// propriétés physiques par bloc (`block_friction`, `block_speed_factor`,
    /// `block_jump_factor`) sur les 16 blocs à surcharge 1.20.1.
    /// `cargo test ... bench_props_physiques_blocs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_props_physiques_blocs() {
        data();
        let names = [
            "stone", "ice", "packed_ice", "frosted_ice", "blue_ice", "slime_block",
            "soul_sand", "honey_block", "water", "grass_block", "oak_planks", "sand",
            "dirt", "cobblestone", "obsidian", "netherrack",
        ];
        let blocks: Vec<u16> = names
            .iter()
            .map(|n| crate::minecraft_data::id_by_name(n).expect(n))
            .collect();
        let n = 200_000usize;
        let mut best = f64::MAX;
        let mut acc = 0.0f32;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let b = blocks[i % blocks.len()];
                acc += block_friction(b) + block_speed_factor(b) + block_jump_factor(b);
            }
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench props physiques] {n} lookups × 3 propriétés : {best:.3} ms (acc={acc:.1})"
        );
    }

    /// **Non-régression** : la table dense `bloc → random tick monde` donne
    /// exactement la nature de la chaîne de prédicats historique pour tous les
    /// blocs du registre (aucun bloc déplacé ou perdu par le précalcul).
    #[test]
    fn table_random_tick_world_equivalente_a_la_chaine() {
        data();
        let count = crate::minecraft_data::block_count();
        assert!(count > 0);
        for b in 0..count as u16 {
            assert_eq!(
                world_random_tick_kind(b),
                world_random_tick_kind_slow(b),
                "bloc {b} ({})",
                crate::minecraft_data::block_name(b)
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 classements du random
    /// tick monde (herbe, feuilles, terre, sable, pierre, cultures…) avant
    /// (chaîne de prédicats `is_*`) et après (table dense par bloc).
    /// `cargo test ... bench_dispatch_random_tick_world -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_dispatch_random_tick_world() {
        data();
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        let blocks: Vec<u16> = vec![
            id("stone"),
            id("dirt"),
            id("grass_block"),
            id("oak_leaves"),
            id("farmland"),
            id("sugar_cane"),
            id("oak_sapling"),
            id("copper_block"),
            id("redstone_ore"),
            id("ice"),
            id("wheat"),
            id("lava"),
            id("fire"),
            id("nether_portal"),
        ];
        let n = 200_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let k = world_random_tick_kind_slow(blocks[i % blocks.len()]);
                acc_slow += k.code() as u64 + 1;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let k = world_random_tick_kind(blocks[i % blocks.len()]);
                acc_fast += k.code() as u64 + 1;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        eprintln!(
            "[WORLD-RT] {n} classements : chaîne de prédicats {best_slow:.3} ms → table dense {best_fast:.3} ms (×{:.1}, acc={acc_slow})",
            best_slow / best_fast.max(1e-9)
        );
        assert!(best_fast < best_slow);
    }
}
