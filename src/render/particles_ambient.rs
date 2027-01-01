// render/particles_ambient.rs — Émetteurs `animateTick` des blocs (1.20.1).
//
// Portage client des `animateTick` Vanilla, appelés par
// `ClientLevel.animateTick(playerX, playerY, playerZ)` depuis
// `Minecraft.tick` (mcp_reborn, `Minecraft.java` l.1800-1803) :
//
// ```java
// for (int j = 0; j < 667; ++j) {
//    doAnimateTick(x, y, z, 16, ...);
//    doAnimateTick(x, y, z, 32, ...);
// }
// ```
//
// `doAnimateTick` tire `i = x + nextInt(range) - nextInt(range)` sur chaque
// axe (distribution triangulaire centrée sur le joueur), lit l'état du bloc,
// appelle `Block.animateTick`, puis `FluidState.animateTick`. Ce module
// reproduit exactement ce balayage : **667 × 2 positions aléatoires par tick**
// (rayon 16 puis 32), jamais un scan complet de chunk.
//
// Références Java reprises :
// - `TorchBlock.animateTick` / `WallTorchBlock.animateTick` (smoke + flame) ;
// - `CampfireBlock.animateTick` (crépitement 1/10, lave 1/5) et
//   `CampfireBlockEntity.particleTick` / `CampfireBlock.makeParticles`
//   (fumée `CAMPFIRE_COSY_SMOKE` 11 %, 2-3 particules, vitesse `0.07`) ;
// - `AbstractCandleBlock.animateTick` + `CandleBlock.PARTICLE_OFFSETS` /
//   `CandleCakeBlock.PARTICLE_OFFSETS` (fumée 30 %, `SMALL_FLAME` toujours) ;
// - `EnchantmentTableBlock.animateTick` (`BOOKSHELF_OFFSETS`, 1/16 par offset,
//   validité bookshelf + bloqueur d'air) ;
// - `NetherPortalBlock.animateTick` (4 essais, son `PORTAL_AMBIENT` 1/100) ;
// - `LavaFluid.animateTick` (`LAVA` 1/100 + `LAVA_POP`, `LAVA_AMBIENT` 1/200) ;
// - `BaseFireBlock.animateTick` (`LARGE_SMOKE` sur les faces inflammables ou
//   3 au-dessus d'un sol solide, `FIRE_AMBIENT` 1/24) ;
// - `RedstoneTorchBlock.animateTick` : `DustParticle` rouge
//   (`DustParticleOptions.REDSTONE`, `±0.1` aléatoire autour du centre) ;
// - `LightningRodBlock.animateTick` : sous orage, `ELECTRIC_SPARK` le long de
//   l'axe de `facing` si le paratonnerre est au sommet de la heightmap ;
// - `LanternBlock` / `SoulLanternBlock` : **aucun** `animateTick` Vanilla →
//   rien n'est émis (la lumière reste portée par le maillage/lightmap) ;
// - `NoteBlock.triggerEvent` (particule `NOTE`) est émis côté app, au moment
//   où le bloc de note joue (voir `App::tick`), pas ici ;
// - **blocs ajoutés** (2e passe) : `BrewingStandBlock` (fumée),
//   `CryingObsidianBlock`/`WetSpongeBlock` (gouttes sur faces non pleines),
//   `RespawnAnchorBlock` (`REVERSE_PORTAL` si chargé), `RedStoneOreBlock`
//   (poussière rouge sur faces exposées si `lit`), `RepeaterBlock`,
//   `LeverBlock`, `RedStoneWireBlock` (poussières colorées par `power`),
//   `WitherRoseBlock`, `SporeBlossomBlock` (`FALLING_SPORE_BLOSSOM` +
//   `SPORE_BLOSSOM_AIR`), `EndRodBlock`, `EndPortalBlock`, `MyceliumBlock`,
//   `CherryLeavesBlock`, `BeehiveBlock`/`BeeNestBlock` (miel si
//   `honey_level >= 5`) et `BubbleColumnBlock` (`CURRENT_DOWN` /
//   `BUBBLE_COLUMN_UP`) ; nouveaux `ParticleKind` : `DrippingHoney`,
//   `DrippingObsidianTear`, `ReversePortal`, `BubbleColumnUp`, `CurrentDown`,
//   `FallingSporeBlossom`, `SporeBlossomAir`, `CherryLeaves`, `Mycelium`.
//
//   · `LeavesBlock` (pluie), `PointedDripstoneBlock` (stalactite qui goutte),
//     `EndGatewayBlock` (`getParticleAmount`, particules `PORTAL` du cube)
//     depuis la 3e passe.
//   · **particules d'ambiance de biome** (`ClientLevel.doAnimateTick`) :
//     `Biome.getAmbientParticle()` (`AmbientParticleSettings`) après chaque
//     `doAnimateTick`, si l'état du bloc n'est pas une forme de collision
//     pleine ; tirage `nextFloat() <= probability` puis position
//     `(x + nextDouble, y + nextDouble, z + nextDouble)` et constructeur
//     provider exact (`ash`, `white_ash`, `crimson_spore`, `warped_spore`) via
//     `ParticleSystem::spawn_biome_ambient` sur le RNG d'ambiance. Écart
//     documenté : un type d'ambiance de datapack hors de ces quatre noms est
//     ignoré.
//
//   · **gouttes sous plafond du client** (`ClientLevel.doAnimateTick` l.
//     382-391 + `trySpawnDripParticles` l. 416-445) : pour tout état portant un
//     fluide (lave/eau ou bloc waterloggé), tirage 1/10 puis
//     `Fluid.getDripParticle()` (`DrippingWater`/`DrippingLava`) ; le bloc
//     dessous est testé (`getFluidState().isEmpty()`, forme de collision
//     `maxY < 1`, `#impermeable` = verre/verre teinté) avec les trois cas
//     Vanilla (sous le bloc, à `y + minY − 0.05`, ou sous un plafond plein à
//     `y − 0.05` si le bloc en dessous est vide/sans fluide) et position
//     `Mth.lerp(nextDouble, min, max)` dans la boîte de la forme.
//
// Écarts restants documentés (aucune invention) :
// - les sons locaux de `RespawnAnchorBlock` (`RESPAWN_ANCHOR_AMBIENT`) et
//   `BubbleColumnBlock` (`BUBBLE_COLUMN_*_AMBIENT`) sont portés par
//   `AmbientSound::RespawnAnchorAmbient`/`BubbleColumnUpwardsAmbient`/
//   `BubbleColumnWhirlpoolAmbient` et mappés dans `app/frame.rs` ;
// - `LeavesBlock` : `canOcclude` est approché par `is_full_cube` ;
//   `PointedDripstoneBlock` : offset de forme supposé nul ; les enfants
//   `FALLING_*`/`LANDING_*` et les sons locaux sont portés par le tick de
//   `ParticleSystem` (`DripParticle`, `DripHangParticle`,
//   `DripstoneFallAndLandParticle`, `HoneyFallAndLandParticle`, collision de
//   `Particle.move` comprise), y compris la goutte `levelEvent 1504` émise
//   par `dripstone::maybe_transfer_fluid` ; `spawnDripParticle` consomme le
//   RNG séparé des particules (`ParticleSystem::rng`) au lieu du RNG partagé
//   de `Level.random` ;
// - `FALLING_DUST` (`FallingBlock.animateTick`, `BrushableBlock.animateTick`)
//   et `DUST_COLOR_TRANSITION` (`SculkSensorBlock.animateTick` actif) sont
//   portés (`ParticleKind::FallingDust`/`DustColorTransition`) ; le voisin
//   « face pleine » est approché par la boîte de collision (`is_face_full`) et
//   `isCollisionShapeFullBlock` par `is_full_cube` ;
// - `BubbleColumnUp`/`CurrentDown`/`CherryLeaves` ont désormais leurs ticks
//   dédiés (`ParticleSystem::tick`, cf. `render/particles.rs`) et `Mycelium`
//   tire son gris 0,2..0,3 ; `ReversePortal` garde sa trajectoire paramétrique
//   (`x += xd·f`) ;
// - couleurs `RedStoneWireBlock` quantifiées en u8 (packed RGB) au lieu du
//   `Vector3f` flottant de `DustParticleOptions`.
//
// Écarts assumés :
// - le RNG est déterministe (`ParticleSystem::ambient_rng`) au lieu du
//   `RandomSource.create()` non semé de `ClientLevel.animateTick` ;
// - les sons `LAVA_POP`, `LAVA_AMBIENT`, `PORTAL_AMBIENT`,
//   `CAMPFIRE_CRACKLE`, `FIRE_AMBIENT`, `CANDLE_AMBIENT` sont renvoyés à
//   l'app ; `CANDLE_EXTINGUISH` est joué par l'interaction de bougie
//   (`AbstractCandleBlock.extinguish`) côté gameplay ;
// - le ticker de block entity des feux de camp est simulé à partir du registre
//   `block_entity::positions_of(Campfire)` : fumée principale **et** les 4
//   colonnes de cuisson (`CampfireBlockEntity.particleTick`, 2ᵉ boucle) ; la
//   dérive horizontale aléatoire de `CampfireSmokeParticle.tick`
//   (`±1/5000` par axe) est simulée par le tick dédié de `render::particles`
//   (gravité directe `3e-6` et absence de friction comprises) ;
// - `CampfireSmokeParticle` « signal » est un type séparé pour sa durée
//   (280-330 ticks) et conserve le même sprite `big_smoke_*`.

use cgmath::Vector3;

use crate::render::particles::{ParticleKind, ParticleSystem};
use crate::world::block::{block_of_state, is_air_state, portal, property};
use crate::world::block_entity::{self, BlockEntityKind};
use crate::world::chunk::Chunk;
use crate::world::world::World;

/// Nombre d'itérations de `ClientLevel.animateTick` (`for (j = 0; j < 667; ++j)`).
const ATTEMPTS: usize = 667;
/// Rayons des deux passes Vanilla (`doAnimateTick(..., 16, ...)` puis `32`).
const RANGE_NEAR: i32 = 16;
const RANGE_FAR: i32 = 32;
/// Rayon de simulation des block entities de feu de camp (chunks chargés).
const CAMPFIRE_RADIUS: f32 = 32.0;

/// Son local émis par un `animateTick`. L'app le traduit en
/// `audio::SoundEvent` (les événements absents du moteur ne sont pas listés).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AmbientSound {
    LavaPop,
    LavaAmbient,
    PortalAmbient,
    CampfireCrackle,
    FurnaceFireCrackle,
    BlastFurnaceFireCrackle,
    SmokerSmoke,
    FireAmbient,
    CandleAmbient,
    RespawnAnchorAmbient,
    BubbleColumnUpwardsAmbient,
    BubbleColumnWhirlpoolAmbient,
}

/// Son + position monde (`Level.playLocalSound`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AmbientSoundEvent {
    pub sound: AmbientSound,
    pub position: [f32; 3],
    /// Multiplicateur de volume d'instance (`SoundInstance.getVolume`, 1.0 par
    /// défaut).
    pub volume: f32,
    /// Multiplicateur de hauteur d'instance (`SoundInstance.getPitch`, 1.0 par
    /// défaut).
    pub pitch: f32,
}

impl AmbientSoundEvent {
    /// Événement au volume et à la hauteur nominaux (1,0).
    pub fn nominal(sound: AmbientSound, position: [f32; 3]) -> Self {
        Self {
            sound,
            position,
            volume: 1.0,
            pitch: 1.0,
        }
    }
}

/// Contexte météo/horloge de `ClientLevel.animateTick` : utilisé par les
/// `animateTick` qui interrogent `Level.isThundering()` /
/// `Level.getGameTime()` (paratonnerre). Valeurs par défaut : pas d'orage,
/// horloge 0 — les tests et appels historiques gardent le même comportement.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AmbientWeather {
    /// `Level.isThundering()`.
    pub thundering: bool,
    /// `Level.getGameTime()` (ticks de jeu).
    pub game_time: i64,
}

/// `NoteBlockInstrument.isTunable()` : seuls les instruments `BASE_BLOCK`
/// jouent une `NoteParticle` (`NoteBlock.triggerEvent`).
pub fn note_block_is_tunable(instrument: &str) -> bool {
    matches!(
        instrument,
        "harp"
            | "basedrum"
            | "snare"
            | "hat"
            | "bass"
            | "flute"
            | "bell"
            | "guitar"
            | "chime"
            | "xylophone"
            | "iron_xylophone"
            | "cow_bell"
            | "didgeridoo"
            | "bit"
            | "banjo"
            | "pling"
    )
}

/// `CandleBlock.PARTICLE_OFFSETS` (1 à 4 bougies), offsets locaux au bloc.
pub fn candle_particle_offsets(candles: u8) -> &'static [[f32; 3]] {
    const ONE: &[[f32; 3]] = &[[0.5, 0.5, 0.5]];
    const TWO: &[[f32; 3]] = &[[0.375, 0.44, 0.5], [0.625, 0.5, 0.44]];
    const THREE: &[[f32; 3]] = &[[0.5, 0.313, 0.625], [0.375, 0.44, 0.5], [0.56, 0.5, 0.44]];
    const FOUR: &[[f32; 3]] = &[
        [0.44, 0.313, 0.56],
        [0.625, 0.44, 0.56],
        [0.375, 0.44, 0.375],
        [0.56, 0.5, 0.375],
    ];
    match candles {
        2 => TWO,
        3 => THREE,
        4 => FOUR,
        _ => ONE,
    }
}

/// Vrai pour `candle`, `*_candle`, `candle_cake`, `*_candle_cake`
/// (`AbstractCandleBlock` / `CandleCakeBlock`).
pub fn is_candle_block_name(name: &str) -> bool {
    name == "candle"
        || name.ends_with("_candle")
        || name == "candle_cake"
        || name.ends_with("_candle_cake")
}

/// `getParticleOffsets` d'une bougie ou d'un candle cake : offsets locaux.
pub fn candle_offsets_for_block(name: &str, state: u16) -> &'static [[f32; 3]] {
    if name == "candle_cake" || name.ends_with("_candle_cake") {
        // `CandleCakeBlock.PARTICLE_OFFSETS`.
        &[[0.5, 1.0, 0.5]]
    } else {
        let candles = property(state, "candles")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(1);
        candle_particle_offsets(candles)
    }
}

/// Avance tous les émetteurs ambiants d'un tick Vanilla et renvoie les sons
/// locaux à jouer. `camera` = position des yeux (`Camera.getPosition`).
pub fn tick(
    world: &World,
    particles: &mut ParticleSystem,
    camera: Vector3<f32>,
) -> Vec<AmbientSoundEvent> {
    tick_with_weather(world, particles, camera, AmbientWeather::default())
}

/// Variante de [`tick`] avec le contexte météo/horloge (`isThundering`,
/// `getGameTime`) pour les blocs dont l'`animateTick` en dépend (paratonnerre).
pub fn tick_with_weather(
    world: &World,
    particles: &mut ParticleSystem,
    camera: Vector3<f32>,
    weather: AmbientWeather,
) -> Vec<AmbientSoundEvent> {
    let mut sounds = Vec::new();
    let base = [
        camera.x.floor() as i32,
        camera.y.floor() as i32,
        camera.z.floor() as i32,
    ];
    let mut rng = particles.ambient_rng;
    for _ in 0..ATTEMPTS {
        do_animate_tick(
            world,
            particles,
            &mut rng,
            base,
            RANGE_NEAR,
            &mut sounds,
            weather,
        );
        do_animate_tick(
            world,
            particles,
            &mut rng,
            base,
            RANGE_FAR,
            &mut sounds,
            weather,
        );
    }
    tick_campfire_block_entities(world, particles, &mut rng, camera, &mut sounds);
    particles.ambient_rng = rng;
    sounds
}

/// `ClientLevel.doAnimateTick` : position aléatoire dans `±range`, état du
/// bloc puis `Block.animateTick` et fluide.
#[allow(clippy::too_many_arguments)]
fn do_animate_tick(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    base: [i32; 3],
    range: i32,
    sounds: &mut Vec<AmbientSoundEvent>,
    weather: AmbientWeather,
) {
    let x = base[0] + next_int(rng, range) - next_int(rng, range);
    let y = base[1] + next_int(rng, range) - next_int(rng, range);
    let z = base[2] + next_int(rng, range) - next_int(rng, range);
    let state = world.get_state_world(x, y, z);
    animate_tick_with_weather(world, particles, rng, state, (x, y, z), sounds, weather);
    // `ClientLevel.doAnimateTick` : après `FluidState.animateTick`, tirage
    // `this.random.nextInt(10) == 0` puis `trySpawnDripParticles` sous le
    // fluide (liquide ou bloc waterloggé). Écart documenté : les deux tirages
    // `this.random` de Vanilla (probabilité et position) consomment ici le RNG
    // d'ambiance déterministe, comme le reste du balayage.
    spawn_fluid_drip_particles(world, particles, rng, state, (x, y, z));
    spawn_biome_ambient_particle(world, particles, rng, state, (x, y, z));
}

/// `ClientLevel.doAnimateTick` (l. 382-391) : si l'état porte un fluide
/// (`water`/`lava`/`waterlogged=true`), tirage 1/10 ; la cible est
/// `Fluid.getDripParticle()` (`DRIPPING_WATER`/`DRIPPING_LAVA`) et le test de
/// solidité de la face inférieure `blockstate.isFaceSturdy(DOWN)`.
fn spawn_fluid_drip_particles(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    state: u16,
    pos: (i32, i32, i32),
) {
    let Some(fluid) = crate::world::fluid::fluid_of_state_or_waterlogged(state) else {
        return;
    };
    if next_int(rng, 10) != 0 {
        return;
    }
    let kind = match fluid {
        crate::world::fluid::FluidKind::Lava => crate::render::particles::ParticleKind::DrippingLava,
        crate::world::fluid::FluidKind::Water => {
            crate::render::particles::ParticleKind::DrippingWater
        }
    };
    // `blockstate.isFaceSturdy(this, pos, Direction.DOWN)` : forme de support
    // = forme de collision (SupportType.FULL → `Block.isFaceFull`).
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    let flag = crate::world::block_model::is_face_full(&boxes, crate::world::chunk::Face::Down);
    let below = (pos.0, pos.1 - 1, pos.2);
    let below_state = world.get_state_world(below.0, below.1, below.2);
    try_spawn_drip_particles(world, particles, rng, below, below_state, kind, flag);
}

/// Bornes Y `(min, max)` de la forme de collision (`VoxelShape.min/max(Y)`),
/// `(0, 0)` pour une forme vide comme `Shapes.empty()`.
fn shape_y_bounds(boxes: &[[f32; 6]]) -> (f32, f32) {
    if boxes.is_empty() {
        return (0.0, 0.0);
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for b in boxes {
        min_y = min_y.min(b[1]);
        max_y = max_y.max(b[4]);
    }
    (min_y, max_y)
}

/// Bornes X/Z `(min_x, max_x, min_z, max_z)` de la forme de collision.
fn shape_xz_bounds(boxes: &[[f32; 6]]) -> (f32, f32, f32, f32) {
    if boxes.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for b in boxes {
        min_x = min_x.min(b[0]);
        max_x = max_x.max(b[3]);
        min_z = min_z.min(b[2]);
        max_z = max_z.max(b[5]);
    }
    (min_x, max_x, min_z, max_z)
}

/// `BlockTags.IMPERMEABLE` (`VanillaBlockTagsProvider` l.68) : verre et verre
/// teinté, y compris `tinted_glass` (pas les vitres/pannes).
fn is_impermeable_block_name(name: &str) -> bool {
    name == "glass" || name == "tinted_glass" || name.ends_with("_stained_glass")
}

/// `ClientLevel.trySpawnDripParticles` (l. 416-445) : une goutte tombe sous
/// le bloc `pos` si sa forme laisse passer, avec les cas Vanilla :
///   - `getFluidState().isEmpty()` obligatoire ;
///   - forme max Y < 1 : goutte sous le bloc si `flag` (face inférieure du
///     fluide pleine) ;
///   - forme max Y ≥ 1 et bloc non `#impermeable` :
///       · `minY > 0` → goutte à `y + minY − 0.05` dans la boîte de la forme ;
///       · sinon, si le bloc dessous a `maxY < 1` et pas de fluide → goutte à
///         `y − 0.05` (dessous du plafond) dans la boîte de la forme.
fn try_spawn_drip_particles(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    pos: (i32, i32, i32),
    state: u16,
    kind: crate::render::particles::ParticleKind,
    flag: bool,
) {
    if crate::world::fluid::fluid_of_state_or_waterlogged(state).is_some() {
        return;
    }
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    let (_, max_y) = shape_y_bounds(&boxes);
    if max_y < 1.0 {
        if flag {
            spawn_fluid_particle(
                particles,
                rng,
                kind,
                pos.0 as f64,
                pos.0 as f64 + 1.0,
                pos.2 as f64,
                pos.2 as f64 + 1.0,
                pos.1 as f64 + 1.0 - 0.05,
            );
        }
    } else if !is_impermeable_block_name(crate::minecraft_data::block_name(
        crate::world::block::block_of_state(state),
    )) {
        let (min_y, _) = shape_y_bounds(&boxes);
        if min_y > 0.0 {
            spawn_shape_particle(
                particles,
                rng,
                kind,
                pos,
                &boxes,
                pos.1 as f64 + min_y as f64 - 0.05,
            );
        } else {
            let below = (pos.0, pos.1 - 1, pos.2);
            let below_state = world.get_state_world(below.0, below.1, below.2);
            let below_boxes =
                crate::physics::collision::block_collision_boxes_for_state(below_state);
            let (_, below_max_y) = shape_y_bounds(&below_boxes);
            if below_max_y < 1.0
                && crate::world::fluid::fluid_of_state_or_waterlogged(below_state).is_none()
            {
                spawn_shape_particle(
                    particles,
                    rng,
                    kind,
                    pos,
                    &boxes,
                    pos.1 as f64 - 0.05,
                );
            }
        }
    }
}

/// `ClientLevel.spawnParticle(BlockPos, ParticleOptions, VoxelShape, y)`.
fn spawn_shape_particle(
    particles: &mut ParticleSystem,
    rng: &mut u32,
    kind: crate::render::particles::ParticleKind,
    pos: (i32, i32, i32),
    boxes: &[[f32; 6]],
    y: f64,
) {
    let (min_x, max_x, min_z, max_z) = shape_xz_bounds(boxes);
    spawn_fluid_particle(
        particles,
        rng,
        kind,
        pos.0 as f64 + min_x as f64,
        pos.0 as f64 + max_x as f64,
        pos.2 as f64 + min_z as f64,
        pos.2 as f64 + max_z as f64,
        y,
    );
}

/// `ClientLevel.spawnFluidParticle` : `Mth.lerp(nextDouble, min, max)` sur X
/// et Z, Y fixé, vitesse nulle.
#[allow(clippy::too_many_arguments)]
fn spawn_fluid_particle(
    particles: &mut ParticleSystem,
    rng: &mut u32,
    kind: crate::render::particles::ParticleKind,
    min_x: f64,
    max_x: f64,
    min_z: f64,
    max_z: f64,
    y: f64,
) {
    let x = min_x + (max_x - min_x) * next_f64(rng);
    let z = min_z + (max_z - min_z) * next_f64(rng);
    particles.spawn_with_velocity(
        kind,
        Vector3::new(x as f32, y as f32, z as f32),
        Vector3::new(0.0, 0.0, 0.0),
    );
}

/// `ClientLevel.doAnimateTick` (l.401-408) : si l'état du bloc n'est pas une
/// forme de collision pleine, lit `Biome.getAmbientParticle()` et tire
/// `nextFloat() <= probability` ; en cas de succès, émet la particule à
/// `(x + nextDouble, y + nextDouble, z + nextDouble)` avec vitesse nulle.
/// Les quatre types d'ambiance Vanilla 1.20.1 (`ash`, `white_ash`,
/// `crimson_spore`, `warped_spore`) sont portés ; un datapack référençant un
/// autre type est ignoré (écart documenté).
fn spawn_biome_ambient_particle(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    state: u16,
    pos: (i32, i32, i32),
) {
    if state_collision_shape_full(state) {
        return;
    }
    let Some(biome) = world
        .biome_id_at(pos.0, pos.1, pos.2)
        .and_then(crate::world::gen::biome::biome)
    else {
        return;
    };
    let Some(settings) = biome.effects.ambient_particle.as_ref() else {
        return;
    };
    if !settings.can_spawn(next_f32(rng)) {
        return;
    }
    let kind = match settings.option.as_str() {
        "ash" => crate::render::particles::ParticleKind::Ash,
        "white_ash" => crate::render::particles::ParticleKind::WhiteAsh,
        "crimson_spore" => crate::render::particles::ParticleKind::CrimsonSpore,
        "warped_spore" => crate::render::particles::ParticleKind::WarpedSpore,
        _ => return,
    };
    let position = Vector3::new(
        pos.0 as f32 + next_f64(rng) as f32,
        pos.1 as f32 + next_f64(rng) as f32,
        pos.2 as f32 + next_f64(rng) as f32,
    );
    particles.spawn_biome_ambient(kind, position, rng);
}

/// Un bloc a-t-il vocation à exécuter `Block.animateTick`/`Fluid.animateTick`
/// dans ce module ? Calcul direct (construit la table dense ci-dessous).
///
/// La liste couvre géométriquement tous les blocs traités par
/// [`animate_tick`] : les familles testées par prédicat (blocs tombants,
/// suspects, capteurs sculk, feuilles, stalactites, passerelles de l'End) et
/// tous les noms de la table `match name` (bougies incluses). Un bloc absent
/// de cette classification ne peut produire ni particule ni son : le
/// balayage `ClientLevel.animateTick` (1 334 positions aléatoires par tick)
/// le filtrait jusqu'ici après `block_name` + plusieurs parcours de chaîne.
fn block_may_animate_slow(block: u16) -> bool {
    if block == 0 || crate::minecraft_data::block_count() == 0 {
        return false;
    }
    let name = crate::minecraft_data::block_name(block);
    if name == "air" || name == "cave_air" || name == "void_air" {
        return false;
    }
    if name.ends_with("_leaves")
        || crate::entity::falling_block::is_falling_block(block)
        || crate::world::block_entity::brushable::is_brushable_block(block)
        || crate::world::block_entity::sculk_sensor::is_any_sensor_block(block)
        || is_candle_block_name(name)
    {
        return true;
    }
    matches!(
        name,
        "pointed_dripstone"
            | "end_gateway"
            | "torch"
            | "soul_torch"
            | "soul_wall_torch"
            | "wall_torch"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "campfire"
            | "soul_campfire"
            | "furnace"
            | "smoker"
            | "blast_furnace"
            | "enchanting_table"
            | "ender_chest"
            | "nether_portal"
            | "lava"
            | "fire"
            | "soul_fire"
            | "brewing_stand"
            | "crying_obsidian"
            | "wet_sponge"
            | "respawn_anchor"
            | "redstone_ore"
            | "deepslate_redstone_ore"
            | "repeater"
            | "lever"
            | "redstone_wire"
            | "wither_rose"
            | "spore_blossom"
            | "end_rod"
            | "end_portal"
            | "mycelium"
            | "beehive"
            | "bee_nest"
            | "bubble_column"
            | "lightning_rod"
    )
}

/// Table dense `bloc → animateTick potentiel ?` (un octet par bloc).
static MAY_ANIMATE_TABLE: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();

#[inline]
fn block_may_animate(block: u16) -> bool {
    if let Some(table) = MAY_ANIMATE_TABLE.get() {
        return table.get(block as usize).copied().unwrap_or(0) != 0;
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return block_may_animate_slow(block);
    }
    let table = MAY_ANIMATE_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| u8::from(block_may_animate_slow(b as u16)))
            .collect::<Box<[u8]>>()
    });
    table.get(block as usize).copied().unwrap_or(0) != 0
}

/// Réplique les `animateTick` de blocs/fluides retenus (contexte météo par
/// défaut : pas d'orage).
fn animate_tick(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    state: u16,
    pos: (i32, i32, i32),
    sounds: &mut Vec<AmbientSoundEvent>,
) {
    animate_tick_with_weather(
        world,
        particles,
        rng,
        state,
        pos,
        sounds,
        AmbientWeather::default(),
    );
}

/// Réplique les `animateTick` de blocs/fluides retenus avec le contexte
/// météo/horloge du client.
#[allow(clippy::too_many_arguments)]
fn animate_tick_with_weather(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    state: u16,
    pos: (i32, i32, i32),
    sounds: &mut Vec<AmbientSoundEvent>,
    weather: AmbientWeather,
) {
    if is_air_state(state) {
        return;
    }
    let block = block_of_state(state);
    if !block_may_animate(block) {
        return;
    }
    let name = crate::minecraft_data::block_name(block);
    let (x, y, z) = pos;
    let (fx, fy, fz) = (x as f32, y as f32, z as f32);

    // `FallingBlock.animateTick` / `BrushableBlock.animateTick` : tirage 1/16,
    // si le bloc du dessous est libre (`FallingBlock.isFree` = air/feu/fluide/
    // remplaçable) → `FALLING_DUST` (`BlockParticleOption`) à
    // `(x + rand, y - 0.05, z + rand)` (`ParticleUtils.spawnParticleBelow`).
    if crate::entity::falling_block::is_falling_block(block)
        || crate::world::block_entity::brushable::is_brushable_block(block)
    {
        if next_int(rng, 16) == 0 {
            let below = world.get_state_world(x, y - 1, z);
            if crate::entity::falling_block::is_free_block(block_of_state(below)) {
                let d0 = fx as f64 + next_f64(rng);
                let d1 = fy as f64 - 0.05;
                let d2 = fz as f64 + next_f64(rng);
                particles.spawn_falling_dust(
                    block,
                    Vector3::new(d0 as f32, d1 as f32, d2 as f32),
                    Vector3::new(0.0, 0.0, 0.0),
                );
            }
        }
        return;
    }
    // `SculkSensorBlock.animateTick` (et `CalibratedSculkSensorBlock`) : en
    // phase `ACTIVE`, `Direction.getRandom` (nextInt(6)) ; si la direction
    // n'est ni UP ni DOWN, une `DUST_COLOR_TRANSITION` `SCULK_TO_REDSTONE`
    // (`from = 3790560`, `to = 0xFF0000`) sur la face latérale :
    // `d0 = x+0.5 + (stepX == 0 ? 0.5 - rand : stepX·0.6)`,
    // `d1 = y+0.25`, `d2 = z+0.5 + (stepZ == 0 ? 0.5 - rand : stepZ·0.6)`,
    // `yd = nextFloat · 0.04`.
    if crate::world::block_entity::sculk_sensor::is_any_sensor_block(block) {
        if crate::world::block_entity::sculk_sensor::phase_of(state)
            == crate::world::block_entity::sculk_sensor::SculkSensorPhase::Active
        {
            // Ordre `Direction.values()` : DOWN, UP, NORTH, SOUTH, WEST, EAST.
            let dir = next_int(rng, 6);
            if dir < 2 {
                return;
            }
            let (sx, sz) = match dir {
                2 => (0.0, -1.0),
                3 => (0.0, 1.0),
                4 => (-1.0, 0.0),
                _ => (1.0, 0.0),
            };
            let d0 = fx as f64 + 0.5
                + if sx == 0.0 {
                    0.5 - next_f64(rng)
                } else {
                    sx * 0.6
                };
            let d1 = fy as f64 + 0.25;
            let d2 = fz as f64 + 0.5
                + if sz == 0.0 {
                    0.5 - next_f64(rng)
                } else {
                    sz * 0.6
                };
            let d3 = next_f32(rng) as f64 * 0.04;
            particles.spawn_dust_color_transition(
                Vector3::new(d0 as f32, d1 as f32, d2 as f32),
                Vector3::new(0.0, d3 as f32, 0.0),
                3_790_560,
                0xFF0000,
            );
        }
        return;
    }

    // `LeavesBlock.animateTick` : sous la pluie (`isRainingAt(pos.above())`),
    // tirage 1/15 ; si le bloc dessous n'occulte pas ou que sa face du dessus
    // n'est pas pleine → goutte suspendue `DRIPPING_WATER` sous la feuille.
    if name.ends_with("_leaves") {
        if crate::world::block::environment::is_raining_at(world, (x, y + 1, z))
            && next_int(rng, 15) == 1
        {
            let below = world.get_state_world(x, y - 1, z);
            let can_occlude = crate::world::chunk::is_full_cube(block_of_state(below));
            if !can_occlude
                || !crate::world::block::amethyst::is_face_sturdy(
                    below,
                    crate::world::chunk::Face::Up,
                )
            {
                let d0 = fx + next_f64(rng) as f32;
                let d1 = fy - 0.05;
                let d2 = fz + next_f64(rng) as f32;
                particles.spawn_with_velocity(
                    ParticleKind::DrippingWater,
                    Vector3::new(d0, d1, d2),
                    Vector3::new(0.0, 0.0, 0.0),
                );
            }
        }
        // `CherryLeavesBlock` a son propre `animateTick` plus bas dans la
        // table : ne pas sortir ici.
    }
    // `PointedDripstoneBlock.animateTick` : stalactite `canDrip`, tirage
    // `nextFloat <= 0.12` ; `getFluidAboveStalactite` filtré par
    // `f < 0.02 || canFillCauldron(fluid)` ; position
    // `(x+0.5, y+1-0.6875-0.0625, z+0.5)`.
    if name == "pointed_dripstone" {
        if crate::world::block::dripstone::can_drip(state) {
            let f = next_f32(rng);
            if f <= 0.12 {
                if let Some(fluid) =
                    crate::world::block::dripstone::drip_fluid_source(world, (x, y, z), state)
                {
                    let fillable = matches!(
                        fluid,
                        Some(crate::world::fluid::FluidKind::Water)
                            | Some(crate::world::fluid::FluidKind::Lava)
                    );
                    if f < 0.02 || fillable {
                        let resolved = fluid.unwrap_or(
                            if world.dimension
                                == crate::world::gen::dimension::Dimension::Nether
                            {
                                crate::world::fluid::FluidKind::Lava
                            } else {
                                crate::world::fluid::FluidKind::Water
                            },
                        );
                        let kind = match resolved {
                            crate::world::fluid::FluidKind::Lava => {
                                ParticleKind::DrippingDripstoneLava
                            }
                            _ => ParticleKind::DrippingDripstoneWater,
                        };
                        particles.spawn_with_velocity(
                            kind,
                            Vector3::new(fx + 0.5, fy + 1.0 - 0.6875 - 0.0625, fz + 0.5),
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                }
            }
        }
        return;
    }
    // `EndGatewayBlock.animateTick` : `amount = getParticleAmount()` (faces
    // rendues de la passerelle), `amount` particules `PORTAL` dans le cube du
    // bloc avec le tirage exact de Vanilla.
    if name == "end_gateway" {
        let amount =
            crate::world::block_entity::end_gateway::particle_amount_at(world, (x, y, z));
        for _ in 0..amount {
            let mut d0 = x as f64 + next_f64(rng);
            let d1 = y as f64 + next_f64(rng);
            let mut d2 = z as f64 + next_f64(rng);
            let mut d3 = (next_f64(rng) - 0.5) * 0.5;
            let d4 = (next_f64(rng) - 0.5) * 0.5;
            let mut d5 = (next_f64(rng) - 0.5) * 0.5;
            let k = (next_int(rng, 2) * 2 - 1) as f64;
            if next_bool(rng) {
                d2 = z as f64 + 0.5 + 0.25 * k;
                d5 = next_f32(rng) as f64 * 2.0 * k;
            } else {
                d0 = x as f64 + 0.5 + 0.25 * k;
                d3 = next_f32(rng) as f64 * 2.0 * k;
            }
            particles.spawn_with_velocity(
                ParticleKind::Portal,
                Vector3::new(d0 as f32, d1 as f32, d2 as f32),
                Vector3::new(d3 as f32, d4 as f32, d5 as f32),
            );
        }
        return;
    }

    match name {
        // `TorchBlock.animateTick` : fumée + flamme au centre haut.
        "torch" => {
            let center = Vector3::new(fx + 0.5, fy + 0.7, fz + 0.5);
            particles.spawn_with_velocity(ParticleKind::Smoke, center, Vector3::new(0.0, 0.0, 0.0));
            particles.spawn_with_velocity(ParticleKind::Flame, center, Vector3::new(0.0, 0.0, 0.0));
        }
        // `SOUL_TORCH`/`SOUL_WALL_TORCH` : même `TorchBlock`, `flameParticle =
        // SOUL_FIRE_FLAME` (sprite `soul_fire_flame`).
        "soul_torch" | "soul_wall_torch" => {
            let (ox, oy, oz) = if name == "soul_wall_torch" {
                wall_torch_offset(state)
            } else {
                (0.0, 0.0, 0.0)
            };
            let center = Vector3::new(fx + 0.5 + ox, fy + 0.7 + oy, fz + 0.5 + oz);
            particles.spawn_with_velocity(ParticleKind::Smoke, center, Vector3::new(0.0, 0.0, 0.0));
            particles.spawn_with_velocity(
                ParticleKind::SoulFlame,
                center,
                Vector3::new(0.0, 0.0, 0.0),
            );
        }
        // `WallTorchBlock.animateTick` : offset `0.27 × opposite(facing)` et
        // `+0.22` en Y.
        "wall_torch" => {
            let (ox, oy, oz) = wall_torch_offset(state);
            let center = Vector3::new(fx + 0.5 + ox, fy + 0.7 + oy, fz + 0.5 + oz);
            particles.spawn_with_velocity(ParticleKind::Smoke, center, Vector3::new(0.0, 0.0, 0.0));
            particles.spawn_with_velocity(ParticleKind::Flame, center, Vector3::new(0.0, 0.0, 0.0));
        }
        // `LightningRodBlock.animateTick` : sous orage, si
        // `nextInt(200) <= gameTime % 200` et que le paratonnerre est au
        // sommet de la heightmap `WORLD_SURFACE` (`world_surface_y - 1`),
        // `ParticleUtils.spawnParticlesAlongAxis` émet 1 ou 2
        // `ELECTRIC_SPARK` le long de l'axe de `facing` (`±0.5` sur l'axe,
        // `±0.125` sur les autres, vitesse ±1 sur l'axe seulement).
        "lightning_rod" => {
            if weather.thundering {
                let roll = next_int(rng, 200) as i64;
                if roll <= weather.game_time.rem_euclid(200) {
                    let top = crate::world::wandering_trader::world_surface_y(world, x, z) - 1;
                    if y == top {
                        let facing = property(state, "facing").unwrap_or("north");
                        let axis = if facing == "east" || facing == "west" {
                            0u8
                        } else if facing == "up" || facing == "down" {
                            1u8
                        } else {
                            2u8
                        };
                        let count = next_int(rng, 2) + 1;
                        let center = [fx as f64 + 0.5, fy as f64 + 0.5, fz as f64 + 0.5];
                        for _ in 0..count {
                            let mut spread = |a: u8, v: f64| -> f64 {
                                let half = if a == axis { 0.5 } else { 0.125 };
                                v + (next_f64(rng) * 2.0 - 1.0) * half
                            };
                            let d0 = spread(0, center[0]);
                            let d1 = spread(1, center[1]);
                            let d2 = spread(2, center[2]);
                            let d3 = if axis == 0 {
                                next_f64(rng) * 2.0 - 1.0
                            } else {
                                0.0
                            };
                            let d4 = if axis == 1 {
                                next_f64(rng) * 2.0 - 1.0
                            } else {
                                0.0
                            };
                            let d5 = if axis == 2 {
                                next_f64(rng) * 2.0 - 1.0
                            } else {
                                0.0
                            };
                            particles.spawn_with_velocity(
                                ParticleKind::ElectricSpark,
                                Vector3::new(d0 as f32, d1 as f32, d2 as f32),
                                Vector3::new(d3 as f32, d4 as f32, d5 as f32),
                            );
                        }
                    }
                }
            }
        }
        // `RedstoneTorchBlock.animateTick` (héritée par
        // `RedstoneWallTorchBlock`) : si `lit`, une `DustParticle` rouge
        // (`DustParticleOptions.REDSTONE` = `(1,0,0)`, scale 1.0) au centre
        // avec `±0.1` aléatoire sur chaque axe, sans probabilité.
        "redstone_torch" | "redstone_wall_torch" => {
            if property(state, "lit") == Some("true") {
                let p = Vector3::new(
                    fx + 0.5 + (next_f64(rng) - 0.5) as f32 * 0.2,
                    fy + 0.7 + (next_f64(rng) - 0.5) as f32 * 0.2,
                    fz + 0.5 + (next_f64(rng) - 0.5) as f32 * 0.2,
                );
                particles.spawn_dust(p, 0xFF0000);
            }
        }
        // `CampfireBlock.animateTick` (seulement allumé) : `nextInt(10)` son,
        // `nextInt(5)` une `LAVA` avec `(r/2, 5e-5, r/2)`.
        "campfire" | "soul_campfire" => {
            if property(state, "lit") == Some("true") {
                let center = [fx + 0.5, fy + 0.5, fz + 0.5];
                if next_int(rng, 10) == 0 {
                    let volume = 0.5 + next_f32(rng);
                    let pitch = next_f32(rng) * 0.7 + 0.6;
                    sounds.push(AmbientSoundEvent {
                        sound: AmbientSound::CampfireCrackle,
                        position: center,
                        volume,
                        pitch,
                    });
                }
                if next_int(rng, 5) == 0 {
                    for _ in 0..(next_int(rng, 1) + 1) {
                        let velocity =
                            Vector3::new(next_f32(rng) / 2.0, 5.0e-5, next_f32(rng) / 2.0);
                        particles.spawn_with_velocity(
                            ParticleKind::Lava,
                            Vector3::new(center[0], center[1], center[2]),
                            velocity,
                        );
                    }
                }
            }
        }
        // `AbstractFurnaceBlock` : seuls les états `lit=true` émettent.
        //   · `FurnaceBlock.animateTick` : son `FURNACE_FIRE_CRACKLE` 1/10,
        //     puis `SMOKE` + `FLAME` devant la face (`FACING`, x/z 0.52) à
        //     `y + rand*6/16`.
        //   · `SmokerBlock.animateTick` : son `SMOKER_SMOKE` 1/10, puis une
        //     `SMOKE` au-dessus (`y + 1.1`).
        //   · `BlastFurnaceBlock.animateTick` : son
        //     `BLASTFURNACE_FIRE_CRACKLE` 1/10, puis une `SMOKE` devant la
        //     face à `y + rand*9/16`.
        "furnace" | "smoker" | "blast_furnace" => {
            if property(state, "lit") == Some("true") {
                let center = [fx + 0.5, fy, fz + 0.5];
                match name {
                    "furnace" => {
                        if next_int(rng, 10) == 0 {
                            sounds.push(AmbientSoundEvent::nominal(AmbientSound::FurnaceFireCrackle, center));
                        }
                        let d4 = next_f64(rng) as f32 * 0.6 - 0.3;
                        let (step_x, step_z, axis_x, axis_z) = facing_step(state);
                        let d5 = if axis_x { step_x * 0.52 } else { d4 };
                        let d6 = next_f64(rng) as f32 * 6.0 / 16.0;
                        let d7 = if axis_z { step_z * 0.52 } else { d4 };
                        let p = Vector3::new(fx + 0.5 + d5, fy + d6, fz + 0.5 + d7);
                        particles.spawn_with_velocity(
                            ParticleKind::Smoke,
                            p,
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                        particles.spawn_with_velocity(
                            ParticleKind::Flame,
                            p,
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                    "smoker" => {
                        if next_int(rng, 10) == 0 {
                            sounds.push(AmbientSoundEvent::nominal(AmbientSound::SmokerSmoke, center));
                        }
                        particles.spawn_with_velocity(
                            ParticleKind::Smoke,
                            Vector3::new(fx + 0.5, fy + 1.1, fz + 0.5),
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                    _ => {
                        if next_int(rng, 10) == 0 {
                            sounds.push(AmbientSoundEvent::nominal(AmbientSound::BlastFurnaceFireCrackle, center));
                        }
                        let d4 = next_f64(rng) as f32 * 0.6 - 0.3;
                        let (step_x, step_z, axis_x, axis_z) = facing_step(state);
                        let d5 = if axis_x { step_x * 0.52 } else { d4 };
                        let d6 = next_f64(rng) as f32 * 9.0 / 16.0;
                        let d7 = if axis_z { step_z * 0.52 } else { d4 };
                        particles.spawn_with_velocity(
                            ParticleKind::Smoke,
                            Vector3::new(fx + 0.5 + d5, fy + d6, fz + 0.5 + d7),
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                }
            }
        }
        // `AbstractCandleBlock.animateTick` : offsets selon `candles`, fumée si
        // `r < 0.3`, `SMALL_FLAME` toujours.
        "candle"
        | "candle_cake"
        | "white_candle"
        | "orange_candle"
        | "magenta_candle"
        | "light_blue_candle"
        | "yellow_candle"
        | "lime_candle"
        | "pink_candle"
        | "gray_candle"
        | "light_gray_candle"
        | "cyan_candle"
        | "purple_candle"
        | "blue_candle"
        | "brown_candle"
        | "green_candle"
        | "red_candle"
        | "black_candle"
        | "white_candle_cake"
        | "orange_candle_cake"
        | "magenta_candle_cake"
        | "light_blue_candle_cake"
        | "yellow_candle_cake"
        | "lime_candle_cake"
        | "pink_candle_cake"
        | "gray_candle_cake"
        | "light_gray_candle_cake"
        | "cyan_candle_cake"
        | "purple_candle_cake"
        | "blue_candle_cake"
        | "brown_candle_cake"
        | "green_candle_cake"
        | "red_candle_cake"
        | "black_candle_cake" => {
            if property(state, "lit") == Some("true") {
                let offsets = candle_offsets_for_block(name, state);
                for off in offsets {
                    let p = Vector3::new(fx + off[0], fy + off[1], fz + off[2]);
                    let f = next_f32(rng);
                    if f < 0.3 {
                        particles.spawn_with_velocity(
                            ParticleKind::Smoke,
                            p,
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                        // `CANDLE_AMBIENT` : `f < 0.17`, joué au centre du
                        // point d'émission (`p + 0.5` sur chaque axe).
                        if f < 0.17 {
                            let volume = 1.0 + next_f32(rng);
                            let pitch = next_f32(rng) * 0.7 + 0.3;
                            sounds.push(AmbientSoundEvent {
                                sound: AmbientSound::CandleAmbient,
                                position: [p.x + 0.5, p.y + 0.5, p.z + 0.5],
                                volume,
                                pitch,
                            });
                        }
                    }
                    particles.spawn_with_velocity(
                        ParticleKind::SmallFlame,
                        p,
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        // `EnchantmentTableBlock.animateTick` : 32 offsets du périmètre (x/z
        // à ±2, y 0..1), 1/16 par offset, bookshelf valide.
        "enchanting_table" => {
            for ox in -2i32..=2 {
                for oz in -2i32..=2 {
                    if ox.abs() != 2 && oz.abs() != 2 {
                        continue;
                    }
                    for oy in 0..=1 {
                        if next_int(rng, 16) == 0
                            && is_valid_bookshelf(world, (x, y, z), (ox, oy, oz))
                        {
                            let p = Vector3::new(fx + 0.5, fy + 2.0, fz + 0.5);
                            let velocity = Vector3::new(
                                (ox as f32 + next_f32(rng)) - 0.5,
                                (oy as f32 - next_f32(rng)) - 1.0,
                                (oz as f32 + next_f32(rng)) - 0.5,
                            );
                            particles.spawn_with_velocity(ParticleKind::Enchantment, p, velocity);
                        }
                    }
                }
            }
        }
        // `NetherPortalBlock.animateTick` : son 1/100 puis 4 essais.
        "nether_portal" => {
            if next_int(rng, 100) == 0 {
                let pitch = next_f32(rng) * 0.4 + 0.8;
                sounds.push(AmbientSoundEvent {
                    sound: AmbientSound::PortalAmbient,
                    position: [fx + 0.5, fy + 0.5, fz + 0.5],
                    volume: 0.5,
                    pitch,
                });
            }
            for _ in 0..4 {
                let mut d0 = fx + next_f64(rng) as f32;
                let d1 = fy + next_f64(rng) as f32;
                let mut d2 = fz + next_f64(rng) as f32;
                let mut d3 = (next_f32(rng) - 0.5) * 0.5;
                let d4 = (next_f32(rng) - 0.5) * 0.5;
                let mut d5 = (next_f32(rng) - 0.5) * 0.5;
                let j = next_int(rng, 2) * 2 - 1;
                let west = is_portal(world.get_state_world(x - 1, y, z));
                let east = is_portal(world.get_state_world(x + 1, y, z));
                if !west && !east {
                    d0 = fx + 0.5 + 0.25 * j as f32;
                    d3 = next_f32(rng) * 2.0 * j as f32;
                } else {
                    d2 = fz + 0.5 + 0.25 * j as f32;
                    d5 = next_f32(rng) * 2.0 * j as f32;
                }
                particles.spawn_with_velocity(
                    ParticleKind::Portal,
                    Vector3::new(d0, d1, d2),
                    Vector3::new(d3, d4, d5),
                );
            }
        }
        // `EnderChestBlock.animateTick` : 3 particules `PORTAL` dans le cube
        // (`±0.25` en X/Z, Y aléatoire, vitesses `d3/d4/d5` Vanilla).
        "ender_chest" => {
            for _ in 0..3 {
                let j = next_int(rng, 2) * 2 - 1;
                let k = next_int(rng, 2) * 2 - 1;
                let d0 = fx + 0.5 + 0.25 * j as f32;
                let d1 = fy + next_f32(rng);
                let d2 = fz + 0.5 + 0.25 * k as f32;
                let d3 = next_f32(rng) * j as f32;
                let d4 = (next_f32(rng) - 0.5) * 0.125;
                let d5 = next_f32(rng) * k as f32;
                particles.spawn_with_velocity(
                    ParticleKind::Portal,
                    Vector3::new(d0, d1, d2),
                    Vector3::new(d3, d4, d5),
                );
            }
        }
        // `LavaFluid.animateTick` : seulement si le bloc au-dessus est de
        // l'air ; `LAVA` 1/100 (+ son) et `LAVA_AMBIENT` 1/200.
        "lava" => {
            let above = world.get_state_world(x, y + 1, z);
            if is_air_state(above) {
                if next_int(rng, 100) == 0 {
                    let p = [
                        fx + next_f64(rng) as f32,
                        fy + 1.0,
                        fz + next_f64(rng) as f32,
                    ];
                    particles.spawn_with_velocity(
                        ParticleKind::Lava,
                        Vector3::new(p[0], p[1], p[2]),
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                    sounds.push(AmbientSoundEvent::nominal(AmbientSound::LavaPop, p));
                }
                if next_int(rng, 200) == 0 {
                    sounds.push(AmbientSoundEvent::nominal(
                        AmbientSound::LavaAmbient,
                        [fx, fy, fz],
                    ));
                }
            }
        }
        // `BaseFireBlock.animateTick` (`fire` et `soul_fire`).
        "fire" | "soul_fire" => {
            // `BaseFireBlock.animateTick` : `nextInt(24) == 0` →
            // `FIRE_AMBIENT` au centre du bloc (volume 1+rand, pitch
            // `rand·0.7+0.3`).
            if next_int(rng, 24) == 0 {
                let volume = 1.0 + next_f32(rng);
                let pitch = next_f32(rng) * 0.7 + 0.3;
                sounds.push(AmbientSoundEvent {
                    sound: AmbientSound::FireAmbient,
                    position: [fx + 0.5, fy + 0.5, fz + 0.5],
                    volume,
                    pitch,
                });
            }
            let below = world.get_state_world(x, y - 1, z);
            let below_block = block_of_state(below);
            if !crate::world::block::fire::can_burn(below) && !Chunk::is_solid(below_block) {
                for (dx, dz, along_x, along_z) in [
                    (-1, 0, true, false),
                    (1, 0, true, false),
                    (0, -1, false, true),
                    (0, 1, false, true),
                ] {
                    let neighbor = world.get_state_world(x + dx, y, z + dz);
                    if crate::world::block::fire::can_burn(neighbor) {
                        for _ in 0..2 {
                            let px = if along_x && dx < 0 {
                                fx + next_f64(rng) as f32 * 0.1
                            } else if along_x {
                                fx + 1.0 - next_f64(rng) as f32 * 0.1
                            } else {
                                fx + next_f64(rng) as f32
                            };
                            let py = fy + next_f64(rng) as f32;
                            let pz = if along_z && dz < 0 {
                                fz + next_f64(rng) as f32 * 0.1
                            } else if along_z {
                                fz + 1.0 - next_f64(rng) as f32 * 0.1
                            } else {
                                fz + next_f64(rng) as f32
                            };
                            particles.spawn_with_velocity(
                                ParticleKind::LargeSmoke,
                                Vector3::new(px, py, pz),
                                Vector3::new(0.0, 0.0, 0.0),
                            );
                        }
                    }
                }
                let above = world.get_state_world(x, y + 1, z);
                if crate::world::block::fire::can_burn(above) {
                    for _ in 0..2 {
                        let px = fx + next_f64(rng) as f32;
                        let py = fy + 1.0 - next_f64(rng) as f32 * 0.1;
                        let pz = fz + next_f64(rng) as f32;
                        particles.spawn_with_velocity(
                            ParticleKind::LargeSmoke,
                            Vector3::new(px, py, pz),
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                }
            } else {
                for _ in 0..3 {
                    let p = Vector3::new(
                        fx + next_f64(rng) as f32,
                        fy + next_f64(rng) as f32 * 0.5 + 0.5,
                        fz + next_f64(rng) as f32,
                    );
                    particles.spawn_with_velocity(
                        ParticleKind::LargeSmoke,
                        p,
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        // `BrewingStandBlock.animateTick` : une `SMOKE` à
        // `(x+0.4+r·0.2, y+0.7+r·0.3, z+0.4+r·0.2)` à chaque évaluation.
        "brewing_stand" => {
            let d0 = fx + 0.4 + next_f64(rng) as f32 * 0.2;
            let d1 = fy + 0.7 + next_f64(rng) as f32 * 0.3;
            let d2 = fz + 0.4 + next_f64(rng) as f32 * 0.2;
            particles.spawn_with_velocity(
                ParticleKind::Smoke,
                Vector3::new(d0, d1, d2),
                Vector3::new(0.0, 0.0, 0.0),
            );
        }
        // `CryingObsidianBlock.animateTick` : 1/5, direction aléatoire sauf UP,
        // voisin dont la face opposée n'est pas pleine → `DRIPPING_OBSIDIAN_TEAR`.
        "crying_obsidian" => {
            if next_int(rng, 5) == 0 {
                if let Some(dir) = random_direction_except_up(rng) {
                    let (nx, ny, nz) = (x + dir[0], y + dir[1], z + dir[2]);
                    if !neighbor_face_sturdy(world, (nx, ny, nz), opposite_face_dir(dir)) {
                        let d0 = if dir[0] == 0 {
                            next_f64(rng)
                        } else {
                            0.5 + dir[0] as f64 * 0.6
                        };
                        let d1 = if dir[1] == 0 {
                            next_f64(rng)
                        } else {
                            0.5 + dir[1] as f64 * 0.6
                        };
                        let d2 = if dir[2] == 0 {
                            next_f64(rng)
                        } else {
                            0.5 + dir[2] as f64 * 0.6
                        };
                        particles.spawn_with_velocity(
                            ParticleKind::DrippingObsidianTear,
                            Vector3::new(fx + d0 as f32, fy + d1 as f32, fz + d2 as f32),
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                }
            }
        }
        // `WetSpongeBlock.animateTick` : direction aléatoire sauf UP, voisin
        // dont la face n'est pas pleine → `DRIPPING_WATER`.
        "wet_sponge" => {
            if let Some(dir) = random_direction_except_up(rng) {
                let (nx, ny, nz) = (x + dir[0], y + dir[1], z + dir[2]);
                if !neighbor_face_sturdy(world, (nx, ny, nz), opposite_face_dir(dir)) {
                    let mut d0 = fx as f64;
                    let mut d1 = fy as f64;
                    let mut d2 = fz as f64;
                    if dir[1] == -1 {
                        d1 -= 0.05;
                        d0 += next_f64(rng);
                        d2 += next_f64(rng);
                    } else {
                        d1 += next_f64(rng) * 0.8;
                        if dir[0] != 0 {
                            d2 += next_f64(rng);
                            if dir[0] == 1 {
                                d0 += 1.0;
                            } else {
                                d0 += 0.05;
                            }
                        } else {
                            d0 += next_f64(rng);
                            if dir[2] == 1 {
                                d2 += 1.0;
                            } else {
                                d2 += 0.05;
                            }
                        }
                    }
                    particles.spawn_with_velocity(
                        ParticleKind::DrippingWater,
                        Vector3::new(d0 as f32, d1 as f32, d2 as f32),
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        // `RespawnAnchorBlock.animateTick` : si `charge != 0`, une
        // `REVERSE_PORTAL` au-dessus (`y+1`) avec `yd = nextFloat·0.04`.
        "respawn_anchor" => {
            let charge = property(state, "charges").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
            if charge != 0 {
                // `RespawnAnchorBlock.animateTick` : tirage du son **avant** les
                // coordonnées de la particule (même ordre de RNG).
                if next_int(rng, 100) == 0 {
                    sounds.push(AmbientSoundEvent::nominal(
                        AmbientSound::RespawnAnchorAmbient,
                        [fx + 0.5, fy + 0.5, fz + 0.5],
                    ));
                }
                let d0 = fx + 0.5 + (0.5 - next_f64(rng)) as f32;
                let d1 = fy + 1.0;
                let d2 = fz + 0.5 + (0.5 - next_f64(rng)) as f32;
                let d3 = next_f32(rng) * 0.04;
                particles.spawn_with_velocity(
                    ParticleKind::ReversePortal,
                    Vector3::new(d0, d1, d2),
                    Vector3::new(0.0, d3, 0.0),
                );
            }
        }
        // `RedStoneOreBlock.spawnParticles` (si `lit=true`) : pour chacune des
        // 6 directions, si le voisin n'est pas un bloc plein, une poussière
        // rouge sur la face correspondante.
        "redstone_ore" | "deepslate_redstone_ore" => {
            if property(state, "lit") == Some("true") {
                for dir in [
                    [0, -1, 0],
                    [0, 1, 0],
                    [0, 0, -1],
                    [0, 0, 1],
                    [-1, 0, 0],
                    [1, 0, 0],
                ] {
                    let (nx, ny, nz) = (x + dir[0], y + dir[1], z + dir[2]);
                    let neighbor = world.get_state_world(nx, ny, nz);
                    if !crate::world::gen::shape_update::is_solid_render_state(neighbor) {
                        let d1 = if dir[0] != 0 {
                            0.5 + 0.5625 * dir[0] as f64
                        } else {
                            next_f64(rng)
                        };
                        let d2 = if dir[1] != 0 {
                            0.5 + 0.5625 * dir[1] as f64
                        } else {
                            next_f64(rng)
                        };
                        let d3 = if dir[2] != 0 {
                            0.5 + 0.5625 * dir[2] as f64
                        } else {
                            next_f64(rng)
                        };
                        particles.spawn_dust(
                            Vector3::new(fx + d1 as f32, fy + d2 as f32, fz + d3 as f32),
                            0xFF0000,
                        );
                    }
                }
            }
        }
        // `RepeaterBlock.animateTick` : si `powered`, poussière rouge au centre
        // (`±0.2/2` aléatoire), décalée le long de `FACING` par `f/16`
        // (`f = -5` ou `delay·2−1`).
        "repeater" => {
            if property(state, "powered") == Some("true") {
                let d0 = fx + 0.5 + ((next_f64(rng) - 0.5) * 0.2) as f32;
                let d1 = fy + 0.4 + ((next_f64(rng) - 0.5) * 0.2) as f32;
                let d2 = fz + 0.5 + ((next_f64(rng) - 0.5) * 0.2) as f32;
                let mut f = -5.0f32;
                if next_bool(rng) {
                    let delay = property(state, "delay")
                        .and_then(|v| v.parse::<i32>().ok())
                        .unwrap_or(1);
                    f = (delay * 2 - 1) as f32;
                }
                f /= 16.0;
                let (step_x, step_z, _, _) = facing_step(state);
                let d3 = f * step_x;
                let d4 = f * step_z;
                particles.spawn_dust(
                    Vector3::new(d0 as f32 + d3, d1 as f32, d2 as f32 + d4),
                    0xFF0000,
                );
            }
        }
        // `LeverBlock.animateTick` : si `powered` et 25 %, poussière rouge à
        // `0.5 + 0.1·opposite(FACING) + 0.2·opposite(connectedDirection)`.
        "lever" => {
            if property(state, "powered") == Some("true") && next_f32(rng) < 0.25 {
                let (face_x, face_z) = direction_step(property(state, "facing").unwrap_or("north"));
                let (dir_x, dir_y, dir_z) = (-face_x, 0.0f32, -face_z);
                let connected = match property(state, "face").unwrap_or("wall") {
                    "floor" => (0.0f32, -1.0f32),  // UP -> opposite DOWN
                    "ceiling" => (0.0f32, 1.0f32), // DOWN -> opposite UP
                    _ => (dir_x, dir_z),
                };
                let (d0, d1, d2) = if property(state, "face").unwrap_or("wall") == "wall" {
                    (fx + 0.5 + 0.1 * dir_x + 0.2 * dir_x, fy + 0.5, fz + 0.5 + 0.1 * dir_z + 0.2 * dir_z)
                } else {
                    (fx + 0.5 + 0.1 * dir_x, fy + 0.5 + 0.2 * connected.1, fz + 0.5 + 0.1 * dir_z)
                };
                let _ = (dir_y, connected.0);
                particles.spawn_dust(Vector3::new(d0, d1, d2), 0xFF0000);
            }
        }
        // `RedStoneWireBlock.animateTick` : si `power != 0`, poussière colorée
        // le long de chaque côté connecté (`COLORS[power]`).
        "redstone_wire" => {
            let power = property(state, "power")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0);
            if power != 0 {
                let f = power as f32 / 15.0;
                let f1 = f * 0.6 + if f > 0.0 { 0.4 } else { 0.3 };
                let f2 = (f * f * 0.7 - 0.5).clamp(0.0, 1.0);
                let f3 = (f * f * 0.6 - 0.7).clamp(0.0, 1.0);
                let rgb = ((f1 * 255.0) as u32) << 16
                    | ((f2 * 255.0) as u32) << 8
                    | (f3 * 255.0) as u32;
                for (prop, side_dir) in [
                    ("north", (0.0f32, 0.0f32, -1.0f32)),
                    ("east", (1.0f32, 0.0f32, 0.0f32)),
                    ("south", (0.0f32, 0.0f32, 1.0f32)),
                    ("west", (-1.0f32, 0.0f32, 0.0f32)),
                ] {
                    let side = property(state, prop).unwrap_or("none");
                    let down = (0.0f32, -1.0f32, 0.0f32);
                    let up = (0.0f32, 1.0f32, 0.0f32);
                    match side {
                        "up" => {
                            spawn_dust_along_line(
                                particles, rng, (fx, fy, fz), rgb, side_dir, up, -0.5, 0.5,
                            );
                            spawn_dust_along_line(
                                particles, rng, (fx, fy, fz), rgb, down, side_dir, 0.0, 0.5,
                            );
                        }
                        "side" => {
                            spawn_dust_along_line(
                                particles, rng, (fx, fy, fz), rgb, down, side_dir, 0.0, 0.5,
                            );
                        }
                        _ => {
                            spawn_dust_along_line(
                                particles, rng, (fx, fy, fz), rgb, down, side_dir, 0.0, 0.3,
                            );
                        }
                    }
                }
            }
        }
        // `WitherRoseBlock.animateTick` : 3 essais, `nextBoolean` puis `SMOKE`
        // autour du centre de la forme (`(0.5, 0.5, 0.5)`).
        "wither_rose" => {
            let d0 = fx + 0.5;
            let d1 = fz + 0.5;
            for _ in 0..3 {
                if next_bool(rng) {
                    particles.spawn_with_velocity(
                        ParticleKind::Smoke,
                        Vector3::new(
                            d0 + next_f64(rng) as f32 / 5.0,
                            fy + (0.5 - next_f64(rng)) as f32,
                            d1 + next_f64(rng) as f32 / 5.0,
                        ),
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        // `SporeBlossomBlock.animateTick` : une `FALLING_SPORE_BLOSSOM` sous la
        // fleur (`y+0.7`) puis 14 `SPORE_BLOSSOM_AIR` dans le cube autour, si
        // le bloc tiré n'a pas de forme de collision pleine.
        "spore_blossom" => {
            particles.spawn_with_velocity(
                ParticleKind::FallingSporeBlossom,
                Vector3::new(
                    fx + next_f64(rng) as f32,
                    fy + 0.7,
                    fz + next_f64(rng) as f32,
                ),
                Vector3::new(0.0, 0.0, 0.0),
            );
            for _ in 0..14 {
                let px = x + (next_int(rng, 21) - 10);
                let py = y - next_int(rng, 10);
                let pz = z + (next_int(rng, 21) - 10);
                let st = world.get_state_world(px, py, pz);
                if !is_full_collision_block(st) {
                    particles.spawn_with_velocity(
                        ParticleKind::SporeBlossomAir,
                        Vector3::new(
                            px as f32 + next_f64(rng) as f32,
                            py as f32 + next_f64(rng) as f32,
                            pz as f32 + next_f64(rng) as f32,
                        ),
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        // `EndRodBlock.animateTick` : à 1/5, une `END_ROD` autour du centre
        // décalée le long de `FACING` par `d3 = 0.4 − (r1+r2)·0.4`, vitesse
        // gaussienne ×0.005.
        "end_rod" => {
            let d0 = fx + 0.55 - next_f32(rng) * 0.1;
            let d1 = fy + 0.55 - next_f32(rng) * 0.1;
            let d2 = fz + 0.55 - next_f32(rng) * 0.1;
            let d3 = 0.4 - (next_f32(rng) + next_f32(rng)) * 0.4;
            if next_int(rng, 5) == 0 {
                let (sx, sy, sz) = facing_vector(state, "facing", (0, 1, 0));
                particles.spawn_with_velocity(
                    ParticleKind::EndRod,
                    Vector3::new(d0 + sx * d3, d1 + sy * d3, d2 + sz * d3),
                    Vector3::new(
                        next_gaussian(rng) as f32 * 0.005,
                        next_gaussian(rng) as f32 * 0.005,
                        next_gaussian(rng) as f32 * 0.005,
                    ),
                );
            }
        }
        // `EndPortalBlock.animateTick` : une `SMOKE` à `y + 0.8`.
        "end_portal" => {
            particles.spawn_with_velocity(
                ParticleKind::Smoke,
                Vector3::new(
                    fx + next_f64(rng) as f32,
                    fy + 0.8,
                    fz + next_f64(rng) as f32,
                ),
                Vector3::new(0.0, 0.0, 0.0),
            );
        }
        // `MyceliumBlock.animateTick` : 1/10, une `MYCELIUM` à `y + 1.1`.
        "mycelium" => {
            if next_int(rng, 10) == 0 {
                particles.spawn_with_velocity(
                    ParticleKind::Mycelium,
                    Vector3::new(
                        fx + next_f64(rng) as f32,
                        fy + 1.1,
                        fz + next_f64(rng) as f32,
                    ),
                    Vector3::new(0.0, 0.0, 0.0),
                );
            }
        }
        // `CherryLeavesBlock.animateTick` : 1/10, si le bloc du dessous n'a pas
        // de face supérieure pleine, une `CHERRY_LEAVES` à `y − 0.05`.
        "cherry_leaves" => {
            if next_int(rng, 10) == 0 {
                let below = world.get_state_world(x, y - 1, z);
                let boxes = crate::physics::collision::block_collision_boxes_for_state(below);
                if !crate::world::block_model::is_face_full(
                    &boxes,
                    crate::world::chunk::Face::Up,
                ) {
                    particles.spawn_with_velocity(
                        ParticleKind::CherryLeaves,
                        Vector3::new(
                            fx + next_f64(rng) as f32,
                            fy - 0.05,
                            fz + next_f64(rng) as f32,
                        ),
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        // `BeehiveBlock.animateTick` : `honey_level >= 5`, 1 essai ; si le
        // liquide est vide, `nextFloat() >= 0.3` et le bloc du dessous n'est
        // ni plein ni fluide → `DRIPPING_HONEY` à `y − 0.05`.
        "beehive" | "bee_nest" => {
            let honey = property(state, "honey_level")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0);
            if honey >= 5 && next_f32(rng) >= 0.3 {
                let (bx, by, bz) = (x, y - 1, z);
                let below = world.get_state_world(bx, by, bz);
                let below_block = crate::world::block::block_of_state(below);
                let below_non_full = !is_full_collision_block(below);
                let below_no_fluid = !crate::world::fluid::is_water_state(below)
                    && crate::minecraft_data::block_name(below_block) != "lava";
                if below_non_full && below_no_fluid {
                    particles.spawn_with_velocity(
                        ParticleKind::DrippingHoney,
                        Vector3::new(
                            fx + next_f64(rng) as f32,
                            fy - 0.05,
                            fz + next_f64(rng) as f32,
                        ),
                        Vector3::new(0.0, 0.0, 0.0),
                    );
                }
            }
        }
        // `BubbleColumnBlock.animateTick` : `drag_down` → `CURRENT_DOWN` au
        // centre (`+0.5, +0.8`) ; sinon deux `BUBBLE_COLUMN_UP` (`y+0.008`).
        "bubble_column" => {
            if property(state, "drag") == Some("true") {
                particles.spawn_with_velocity(
                    ParticleKind::CurrentDown,
                    Vector3::new(fx + 0.5, fy + 0.8, fz),
                    Vector3::new(0.0, -0.05, 0.0),
                );
                if next_int(rng, 200) == 0 {
                    let volume = 0.2 + next_f32(rng) * 0.2;
                    let pitch = 0.9 + next_f32(rng) * 0.15;
                    sounds.push(AmbientSoundEvent {
                        sound: AmbientSound::BubbleColumnWhirlpoolAmbient,
                        position: [fx, fy, fz],
                        volume,
                        pitch,
                    });
                }
            } else {
                particles.spawn_with_velocity(
                    ParticleKind::BubbleColumnUp,
                    Vector3::new(fx + 0.5, fy, fz + 0.5),
                    Vector3::new(0.0, 0.008, 0.0),
                );
                particles.spawn_with_velocity(
                    ParticleKind::BubbleColumnUp,
                    Vector3::new(
                        fx + next_f32(rng),
                        fy + next_f32(rng),
                        fz + next_f32(rng),
                    ),
                    Vector3::new(0.0, 0.008, 0.0),
                );
                if next_int(rng, 200) == 0 {
                    let volume = 0.2 + next_f32(rng) * 0.2;
                    let pitch = 0.9 + next_f32(rng) * 0.15;
                    sounds.push(AmbientSoundEvent {
                        sound: AmbientSound::BubbleColumnUpwardsAmbient,
                        position: [fx, fy, fz],
                        volume,
                        pitch,
                    });
                }
            }
        }
        // `RedstoneTorchBlock` : `DustParticleOptions.REDSTONE` non modélisé.
        // `LanternBlock`/`SoulLanternBlock` : pas d'`animateTick` Vanilla.
        _ => {}
    }
}

/// Direction horizontale `FACING` d'un état (`furnace`/`smoker`/
/// `blast_furnace`) : `(step_x, step_z, axis_x, axis_z)` — `Direction.getStepX`
/// / `getStepZ` et `Direction.Axis`.
fn facing_step(state: u16) -> (f32, f32, bool, bool) {
    match property(state, "facing") {
        Some("east") => (1.0, 0.0, true, false),
        Some("west") => (-1.0, 0.0, true, false),
        Some("south") => (0.0, 1.0, false, true),
        _ => (0.0, -1.0, false, true), // north (défaut)
    }
}

/// `WallTorchBlock.animateTick` : `direction.getOpposite()` × 0.27 en X/Z et
/// `+0.22` en Y (les deux composantes sont utilisées par le portage Java).
fn wall_torch_offset(state: u16) -> (f32, f32, f32) {
    let (dx, dz) = match property(state, "facing") {
        Some("north") => (0.0, 1.0),
        Some("south") => (0.0, -1.0),
        Some("west") => (1.0, 0.0),
        Some("east") => (-1.0, 0.0),
        _ => (0.0, 0.0),
    };
    (0.27 * dx, 0.22, 0.27 * dz)
}

/// `EnchantmentTableBlock.isValidBookShelf` : bookshelf dans
/// `#ENCHANTMENT_POWER_PROVIDER` et bloqueur d'air (tag
/// `#ENCHANTMENT_POWER_TRANSMITTER`) entre la table et l'étagère.
fn is_valid_bookshelf(world: &World, table: (i32, i32, i32), offset: (i32, i32, i32)) -> bool {
    let (x, y, z) = table;
    let (ox, oy, oz) = offset;
    let provider = world.get_state_world(x + ox, y + oy, z + oz);
    let name = crate::minecraft_data::block_name(block_of_state(provider));
    let provider_ok = matches!(name, "bookshelf" | "chiseled_bookshelf");
    if !provider_ok {
        return false;
    }
    let transmitter = world.get_state_world(x + ox / 2, y + oy, z + oz / 2);
    is_air_state(transmitter)
}

fn is_portal(state: u16) -> bool {
    portal::is_portal_state(state)
}

/// `CampfireBlock.makeParticles` (CampfireBlock.java:188-196) : une
/// `CAMPFIRE_COSY_SMOKE`/`CAMPFIRE_SIGNAL_SMOKE` montante
/// (`addAlwaysVisibleParticle`, vitesse `(0, 0.07, 0)` + la dérive du
/// constructeur `CampfireSmokeParticle` : `nextFloat()/500`) et, si
/// `with_smoke`, une `SMOKE` (`yd = 0.005`) à `y + 0.4`.
fn spawn_make_particles(
    particles: &mut ParticleSystem,
    rng: &mut u32,
    pos: (i32, i32, i32),
    signal: bool,
    with_smoke: bool,
) {
    let kind = if signal {
        ParticleKind::CampfireSignalSmoke
    } else {
        ParticleKind::CampfireSmoke
    };
    let px = pos.0 as f32
        + 0.5
        + next_f64(rng) as f32 / 3.0 * if next_bool(rng) { 1.0 } else { -1.0 };
    let py = pos.1 as f32 + next_f64(rng) as f32 + next_f64(rng) as f32;
    let pz = pos.2 as f32
        + 0.5
        + next_f64(rng) as f32 / 3.0 * if next_bool(rng) { 1.0 } else { -1.0 };
    particles.spawn_with_velocity(
        kind,
        Vector3::new(px, py, pz),
        // `CampfireSmokeParticle` (l.22) : `yd = 0.07 + nextFloat()/500`.
        Vector3::new(0.0, 0.07 + next_f32(rng) / 500.0, 0.0),
    );
    if with_smoke {
        let sx = pos.0 as f32
            + 0.5
            + next_f64(rng) as f32 / 4.0 * if next_bool(rng) { 1.0 } else { -1.0 };
        let sy = pos.1 as f32 + 0.4;
        let sz = pos.2 as f32
            + 0.5
            + next_f64(rng) as f32 / 4.0 * if next_bool(rng) { 1.0 } else { -1.0 };
        particles.spawn_with_velocity(
            ParticleKind::Smoke,
            Vector3::new(sx, sy, sz),
            Vector3::new(0.0, 0.005, 0.0),
        );
    }
}

/// `CampfireBlock.dowse` côté client (CampfireBlock.java:147-151) : **20 ×**
/// `makeParticles(level, pos, signal_fire, true)` — la gerbe d'extinction de
/// la pelle (`ShovelItem.useOn`) ou de l'eau (`placeLiquid`).
pub fn spawn_campfire_dowse(
    particles: &mut ParticleSystem,
    rng: &mut u32,
    pos: (i32, i32, i32),
    signal: bool,
) {
    for _ in 0..20 {
        spawn_make_particles(particles, rng, pos, signal, true);
    }
}

/// `CampfireBlockEntity.particleTick` (ticker de block entity, pas
/// `animateTick`) : 11 % de chance par tick, 2-3 `CAMPFIRE_*_SMOKE` avec
/// vitesse `(0, 0.07, 0)`, puis **4 colonnes de cuisson** (une par slot occupé,
/// 20 %, 4 `SMOKE` chacune).
fn tick_campfire_block_entities(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    camera: Vector3<f32>,
    sounds: &mut Vec<AmbientSoundEvent>,
) {
    let _ = sounds;
    for (x, y, z) in block_entity::positions_of(BlockEntityKind::Campfire) {
        let dx = x as f32 + 0.5 - camera.x;
        let dy = y as f32 + 0.5 - camera.y;
        let dz = z as f32 + 0.5 - camera.z;
        if dx * dx + dy * dy + dz * dz > CAMPFIRE_RADIUS * CAMPFIRE_RADIUS {
            continue;
        }
        let state = world.get_state_world(x, y, z);
        let name = crate::minecraft_data::block_name(block_of_state(state));
        if !matches!(name, "campfire" | "soul_campfire") || property(state, "lit") != Some("true") {
            continue;
        }
        let signal = property(state, "signal_fire") == Some("true");
        // 1re boucle de `particleTick` (CampfireBlockEntity.java:87-91).
        if next_f32(rng) < 0.11 {
            for _ in 0..(next_int(rng, 2) + 2) {
                spawn_make_particles(particles, rng, (x, y, z), signal, false);
            }
        }
        // 2ᵉ boucle (l.93-107) : chaque slot de cuisson occupé a 20 % de
        // chance d'émettre 4 `SMOKE` sur sa colonne (`cooking_smoke_column`).
        let Some(block_entity::BlockEntity::Campfire(campfire)) = block_entity::get((x, y, z))
        else {
            continue;
        };
        for (slot, stack) in campfire.slots.iter().enumerate() {
            if stack.is_empty() || next_f32(rng) >= 0.2 {
                continue;
            }
            let Some([ox, oy, oz]) =
                crate::world::block_entity::campfire::cooking_smoke_column(state, slot)
            else {
                continue;
            };
            for _ in 0..4 {
                particles.spawn_with_velocity(
                    ParticleKind::Smoke,
                    Vector3::new(x as f32 + ox, y as f32 + oy, z as f32 + oz),
                    Vector3::new(0.0, 5.0e-4, 0.0),
                );
            }
        }
    }
}

/// Direction `Direction.getRandom` (ordre de l'enum Java : DOWN, UP, NORTH,
/// SOUTH, WEST, EAST) sauf `UP`.
fn random_direction_except_up(rng: &mut u32) -> Option<[i32; 3]> {
    match next_int(rng, 6) {
        0 => Some([0, -1, 0]),
        1 => None, // UP exclu
        2 => Some([0, 0, -1]),
        3 => Some([0, 0, 1]),
        4 => Some([-1, 0, 0]),
        _ => Some([1, 0, 0]),
    }
}

/// Face du voisin tournée vers le bloc (`direction.getOpposite()`) pour
/// `isFaceSturdy`.
fn opposite_face_dir(dir: [i32; 3]) -> crate::world::chunk::Face {
    use crate::world::chunk::Face;
    match dir {
        [0, 1, 0] => Face::Down,
        [0, -1, 0] => Face::Up,
        [0, 0, -1] => Face::South,
        [0, 0, 1] => Face::North,
        [-1, 0, 0] => Face::East,
        _ => Face::West,
    }
}

/// `blockstate.isFaceSturdy(level, pos, direction)` approché par la forme de
/// collision de l'état voisin (`is_face_full`). Les blocs sans boîte (air,
/// fleurs) ne sont pas pleins.
fn neighbor_face_sturdy(
    world: &World,
    pos: (i32, i32, i32),
    face: crate::world::chunk::Face,
) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    crate::world::block_model::is_face_full(&boxes, face)
}

/// Forme de collision pleine (cube 1×1×1) : approximation de
/// `isCollisionShapeFullBlock` par le cube plein du registre.
fn is_full_collision_block(state: u16) -> bool {
    let block = crate::world::block::block_of_state(state);
    crate::world::chunk::is_full_cube(block)
}

/// `BlockState.isCollisionShapeFullBlock` : forme de collision exacte de
/// l'état courant (`Shapes.block()`), via les boîtes précompilées de la
/// physique (indépendant du registre de rendu, donc valable en headless).
fn state_collision_shape_full(state: u16) -> bool {
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    const EPS: f32 = 1.0e-4;
    boxes.len() == 1
        && boxes[0][0].abs() <= EPS
        && boxes[0][1].abs() <= EPS
        && boxes[0][2].abs() <= EPS
        && (boxes[0][3] - 1.0).abs() <= EPS
        && (boxes[0][4] - 1.0).abs() <= EPS
        && (boxes[0][5] - 1.0).abs() <= EPS
}

/// `RedStoneWireBlock.spawnParticlesAlongLine` : poussière rouge le long d'un
/// segment `base + f2·side` (`f2 ∈ [start, end]`), avec probabilité
/// `0.2 · (end − start)`.
#[allow(clippy::too_many_arguments)]
fn spawn_dust_along_line(
    particles: &mut ParticleSystem,
    rng: &mut u32,
    pos: (f32, f32, f32),
    rgb: u32,
    base: (f32, f32, f32),
    side: (f32, f32, f32),
    start: f32,
    end: f32,
) {
    let f = end - start;
    if next_f32(rng) >= 0.2 * f {
        return;
    }
    let f2 = start + f * next_f32(rng);
    let d0 = 0.5 + 0.4375 * base.0 + f2 * side.0;
    let d1 = 0.5 + 0.4375 * base.1 + f2 * side.1;
    let d2 = 0.5 + 0.4375 * base.2 + f2 * side.2;
    particles.spawn_dust(Vector3::new(pos.0 + d0, pos.1 + d1, pos.2 + d2), rgb);
}

/// Composante horizontale de `FACING` (`Direction.getStepX/Z`), pour le
/// levier et le répéteur.
fn direction_step(name: &str) -> (f32, f32) {
    match name {
        "east" => (1.0, 0.0),
        "west" => (-1.0, 0.0),
        "south" => (0.0, 1.0),
        "north" => (0.0, -1.0),
        _ => (0.0, 0.0),
    }
}

/// Vecteur pas complet d'une propriété directionnelle (`facing` avec valeur
/// `up`/`down`/horizontale), avec repli.
fn facing_vector(state: u16, prop: &str, fallback: (i32, i32, i32)) -> (f32, f32, f32) {
    let (x, y, z) = match property(state, prop) {
        Some("up") => (0, 1, 0),
        Some("down") => (0, -1, 0),
        Some("north") => (0, 0, -1),
        Some("south") => (0, 0, 1),
        Some("west") => (-1, 0, 0),
        Some("east") => (1, 0, 0),
        _ => fallback,
    };
    (x as f32, y as f32, z as f32)
}

/// Gaussienne standard (Box-Muller) pour les vitesses `nextGaussian` de
/// `EndRodBlock.animateTick`.
fn next_gaussian(rng: &mut u32) -> f64 {
    let u1 = (next_f64(rng)).max(1.0e-12);
    let u2 = next_f64(rng);
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

// ─────────────────────────────────────────────────────────────────────────────
// RNG xorshift32 local (même famille que `ParticleSystem::rng`).
// ─────────────────────────────────────────────────────────────────────────────

fn next_u32(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = if x == 0 { 0x9E37_79B9 } else { x };
    *state
}

fn next_f32(state: &mut u32) -> f32 {
    (next_u32(state) >> 8) as f32 / 16_777_216.0
}

fn next_f64(state: &mut u32) -> f64 {
    next_f32(state) as f64
}

fn next_bool(state: &mut u32) -> bool {
    next_u32(state) & 1 == 1
}

fn next_int(state: &mut u32, bound: i32) -> i32 {
    if bound <= 0 {
        return 0;
    }
    (next_u32(state) % bound as u32) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instruments_de_note_tunables() {
        for instrument in [
            "harp",
            "basedrum",
            "snare",
            "hat",
            "bass",
            "flute",
            "bell",
            "guitar",
            "chime",
            "xylophone",
            "iron_xylophone",
            "cow_bell",
            "didgeridoo",
            "bit",
            "banjo",
            "pling",
        ] {
            assert!(note_block_is_tunable(instrument), "{instrument}");
        }
        for instrument in ["zombie", "skeleton", "creeper", "dragon", "custom_head"] {
            assert!(!note_block_is_tunable(instrument), "{instrument}");
        }
    }

    #[test]
    fn offsets_de_bougies_vanilla() {
        assert_eq!(candle_particle_offsets(1), &[[0.5, 0.5, 0.5]]);
        assert_eq!(
            candle_particle_offsets(2),
            &[[0.375, 0.44, 0.5], [0.625, 0.5, 0.44]]
        );
        assert_eq!(candle_particle_offsets(3).len(), 3);
        assert_eq!(candle_particle_offsets(4).len(), 4);
        // Valeur hors 1..4 : repli sur une bougie (`defaultReturnValue` vide
        // dans Vanilla, mais les états n'ont que 1..4).
        assert_eq!(candle_particle_offsets(0), candle_particle_offsets(1));
    }

    /// `ClientLevel.doAnimateTick` : les particules d'ambiance de biome
    /// (`Biome.getAmbientParticle`) sont émises dans un biome du Nether
    /// (probabilité `crimson_spore` / `warped_spore`), avec un état de bloc
    /// non plein et un tirage `nextFloat() <= probability`.
    #[test]
    fn biome_ambient_emet_les_particules_du_biome() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = World::with_seed_and_dimension(7, crate::world::gen::dimension::Dimension::Nether);
        // Repère une colonne dont le biome porte une particule d'ambiance
        // (warped_forest ou crimson_forest) via le générateur du monde.
        let mut located: Option<((i32, i32, i32), &'static str)> = None;
        'search: for z in (-512..=512).step_by(64) {
            for x in (-512..=512).step_by(64) {
                let y = 200;
                let Some(id) = world.biome_id_at(x, y, z) else { continue };
                let Some(biome) = crate::world::gen::biome::biome(id) else { continue };
                if let Some(p) = &biome.effects.ambient_particle {
                    if p.option == "warped_spore" || p.option == "crimson_spore" {
                        located = Some(((x, y, z), if p.option == "warped_spore" {
                            "warped_spore"
                        } else {
                            "crimson_spore"
                        }));
                        break 'search;
                    }
                }
            }
        }
        let Some((pos, expected)) = located else {
            panic!("aucun biome à particules trouvé");
        };
        let mut ps = ParticleSystem::new(21);
        let mut rng = ps.ambient_rng;
        let state = crate::world::block::default_state(crate::world::chunk::BLOCK_AIR);
        for _ in 0..2000 {
            spawn_biome_ambient_particle(&world, &mut ps, &mut rng, state, pos);
            if !ps.is_empty() {
                break;
            }
        }
        assert!(!ps.is_empty(), "aucune particule d'ambiance émise");
        let p = &ps.particles[0];
        let expected_kind = if expected == "warped_spore" {
            crate::render::particles::ParticleKind::WarpedSpore
        } else {
            crate::render::particles::ParticleKind::CrimsonSpore
        };
        assert_eq!(p.kind, expected_kind);
        // Position dans le bloc `[x, x+1[ × [y-0.125, y+0.875[ × [z, z+1[`.
        assert!(p.position.x >= pos.0 as f32 && p.position.x < pos.0 as f32 + 1.0);
        assert!(p.position.z >= pos.2 as f32 && p.position.z < pos.2 as f32 + 1.0);
        assert!(
            p.position.y >= pos.1 as f32 - 0.125
                && p.position.y < pos.1 as f32 + 0.875
        );
        ps.ambient_rng = rng;
    }

    /// Un bloc plein (`isCollisionShapeFullBlock`) supprime les particules
    /// d'ambiance ; un bloc non plein les laisse passer.
    #[test]
    fn biome_ambient_respecte_la_forme_pleine() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = World::with_seed_and_dimension(7, crate::world::gen::dimension::Dimension::Nether);
        let mut located = None;
        'search2: for z in (-512..=512).step_by(64) {
            for x in (-512..=512).step_by(64) {
                let y = 200;
                let Some(id) = world.biome_id_at(x, y, z) else { continue };
                let Some(biome) = crate::world::gen::biome::biome(id) else { continue };
                if biome
                    .effects
                    .ambient_particle
                    .as_ref()
                    .is_some_and(|p| p.option == "crimson_spore" || p.option == "warped_spore")
                {
                    located = Some((x, y, z));
                    break 'search2;
                }
            }
        }
        let Some(pos) = located else { panic!("aucun biome à particules trouvé") };
        let stone = crate::world::block::default_state(crate::world::chunk::BLOCK_STONE);
        let mut ps = ParticleSystem::new(23);
        let mut rng = ps.ambient_rng;
        for _ in 0..2000 {
            spawn_biome_ambient_particle(&world, &mut ps, &mut rng, stone, pos);
        }
        assert!(ps.is_empty(), "un bloc plein bloque les particules d'ambiance");
    }

    /// Aucun bloc émetteur dans un monde vide : le balayage ne crée aucune
    /// particule, même avec 667 × 2 essais.
    #[test]
    fn monde_vide_n_emet_rien() {
        let world = World::with_seed(1234);
        let mut ps = ParticleSystem::new(7);
        let sounds = tick(&world, &mut ps, Vector3::new(8.0, 300.0, 8.0));
        assert_eq!(ps.len(), 0, "aucun émetteur sans bloc");
        assert!(sounds.is_empty());
    }

    /// Deux systèmes identiques produisent le même résultat (RNG ambiant
    /// déterministe).
    #[test]
    fn balayage_deterministe() {
        let world = World::with_seed(99);
        let mut a = ParticleSystem::new(0xDEAD_BEEF);
        let mut b = ParticleSystem::new(0xDEAD_BEEF);
        let cam = Vector3::new(0.5, 64.0, 0.5);
        let sa = tick(&world, &mut a, cam);
        let sb = tick(&world, &mut b, cam);
        assert_eq!(a.particles, b.particles);
        assert_eq!(sa, sb);
        assert_eq!(a.ambient_rng, b.ambient_rng);
    }

    /// Une torche réelle émet bien `SMOKE` + `FLAME` à `(x+0.5, y+0.7, z+0.5)`
    /// (appel direct de `TorchBlock.animateTick`).
    #[test]
    fn torche_emet_fumee_et_flamme() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = World::with_seed(11);
        let state = crate::world::block::default_state(crate::world::chunk::BLOCK_TORCH);
        let mut ps = ParticleSystem::new(5);
        let mut rng = ps.ambient_rng;
        let mut sounds = Vec::new();
        animate_tick(&world, &mut ps, &mut rng, state, (8, 200, 8), &mut sounds);
        assert!(sounds.is_empty(), "une torche n'émet pas de son");

        assert_eq!(ps.len(), 2, "smoke + flame");
        let kinds: Vec<ParticleKind> = ps.particles.iter().map(|p| p.kind).collect();
        assert!(kinds.contains(&ParticleKind::Smoke));
        assert!(kinds.contains(&ParticleKind::Flame));
        // Positions Vanilla : centre du bloc, y + 0.7.
        for p in ps.particles.iter() {
            assert!((p.position.x - 8.5).abs() < 1e-6);
            assert!((p.position.z - 8.5).abs() < 1e-6);
            assert!((p.position.y - 200.7).abs() < 1e-6);
            assert_eq!(p.velocity, Vector3::new(0.0, 0.0, 0.0));
        }
    }

    /// `EnderChestBlock.animateTick` : 3 particules `PORTAL` dans le cube du
    /// coffre de l'Ender (`±0.25` en X/Z, Y aléatoire, vitesses Vanilla).
    #[test]
    fn coffre_de_l_ender_emet_trois_particules_portail() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = World::with_seed(11);
        let id = crate::minecraft_data::id_by_name("ender_chest").expect("ender_chest");
        let state = crate::world::block::default_state(id);
        let mut ps = ParticleSystem::new(21);
        let mut rng = ps.ambient_rng;
        let mut sounds = Vec::new();
        animate_tick(&world, &mut ps, &mut rng, state, (4, 70, 9), &mut sounds);
        assert!(sounds.is_empty(), "pas de son pour le coffre de l'Ender");
        assert_eq!(ps.len(), 3, "3 particules PORTAL");
        for p in ps.iter() {
            assert_eq!(p.kind, ParticleKind::Portal);
            assert!((p.position.x - 4.5).abs() <= 0.25 + 1e-6);
            assert!((p.position.z - 9.5).abs() <= 0.25 + 1e-6);
            assert!(p.position.y >= 70.0 && p.position.y < 71.0);
            assert!(p.velocity.x.abs() <= 1.0 + 1e-6);
            assert!(p.velocity.y.abs() <= 0.0625 + 1e-6);
            assert!(p.velocity.z.abs() <= 1.0 + 1e-6);
        }
    }

    /// Une torche de redstone allumée émet une `Dust` rouge au centre
    /// (`±0.1` sur chaque axe), sans probabilité.
    #[test]
    fn torche_redstone_emet_une_dust_rouge() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = World::with_seed(13);
        let id = crate::minecraft_data::id_by_name("redstone_torch").expect("redstone_torch");
        let state = crate::world::block::default_state(id);
        assert_eq!(property(state, "lit"), Some("true"));
        let mut ps = ParticleSystem::new(7);
        let mut rng = ps.ambient_rng;
        let mut sounds = Vec::new();
        animate_tick(&world, &mut ps, &mut rng, state, (2, 70, 3), &mut sounds);
        assert_eq!(ps.len(), 1);
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::Dust { rgb: 0xFF0000 });
        assert!((p.position.x - 2.5).abs() <= 0.1 + 1e-6);
        assert!((p.position.y - 70.7).abs() <= 0.1 + 1e-6);
        assert!((p.position.z - 3.5).abs() <= 0.1 + 1e-6);
        assert_eq!(p.velocity, Vector3::new(0.0, 0.0, 0.0));
        assert!(sounds.is_empty());
    }

    /// Une torche de redstone éteinte n'émet rien.
    #[test]
    fn torche_redstone_eteinte_n_emet_rien() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = World::with_seed(13);
        let id = crate::minecraft_data::id_by_name("redstone_torch").expect("redstone_torch");
        let state = crate::world::block::default_state(id);
        let state =
            crate::world::block::state_with_over(state, &[("lit", "false")]).expect("lit=false");
        let mut ps = ParticleSystem::new(7);
        let mut rng = ps.ambient_rng;
        let mut sounds = Vec::new();
        animate_tick(&world, &mut ps, &mut rng, state, (2, 70, 3), &mut sounds);
        assert!(ps.is_empty());
        assert!(sounds.is_empty());
    }

    /// `candle_offsets_for_block` : bougie simple, 4 bougies, cake.
    #[test]
    fn offsets_de_bougies_par_etat() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = crate::minecraft_data::id_by_name("candle").expect("candle");
        let one = crate::world::block::default_state(id);
        assert_eq!(candle_offsets_for_block("candle", one), &[[0.5, 0.5, 0.5]]);
        let four = crate::world::block::state_with_over(one, &[("candles", "4")]).expect("4");
        assert_eq!(candle_offsets_for_block("candle", four).len(), 4);
        let cake = crate::minecraft_data::id_by_name("candle_cake").expect("candle_cake");
        let cake = crate::world::block::default_state(cake);
        assert_eq!(
            candle_offsets_for_block("candle_cake", cake),
            &[[0.5, 1.0, 0.5]]
        );
        assert!(is_candle_block_name("red_candle"));
        assert!(is_candle_block_name("black_candle_cake"));
        assert!(!is_candle_block_name("torch"));
    }

    fn etat_de(name: &str, props: &[(&str, &str)]) -> u16 {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"));
        let base = crate::world::block::default_state(id);
        if props.is_empty() {
            base
        } else {
            crate::world::block::state_with_over(base, props).expect("propriétés")
        }
    }

    fn eval(
        world: &World,
        state: u16,
        pos: (i32, i32, i32),
        seed: u32,
    ) -> (ParticleSystem, Vec<AmbientSoundEvent>) {
        let mut ps = ParticleSystem::new(seed);
        let mut rng = seed | 1;
        let mut sounds = Vec::new();
        animate_tick(world, &mut ps, &mut rng, state, pos, &mut sounds);
        (ps, sounds)
    }

    /// Les nouveaux types d'ambiance ont une texture réelle dans l'atlas
    /// (`assets/minecraft/particles/*.json`).
    #[test]
    fn nouvelles_particules_ont_une_texture() {
        for (kind, name) in [
            (ParticleKind::DrippingHoney, "drip_hang"),
            (ParticleKind::DrippingObsidianTear, "drip_hang"),
            (ParticleKind::FallingSporeBlossom, "drip_fall"),
            (ParticleKind::SporeBlossomAir, "drip_fall"),
            (ParticleKind::ReversePortal, "generic_0"),
            (ParticleKind::BubbleColumnUp, "bubble"),
            (ParticleKind::CurrentDown, "bubble"),
            (ParticleKind::Mycelium, "generic_0"),
            (ParticleKind::CherryLeaves, "cherry_0"),
        ] {
            assert_eq!(ParticleKindTextureName(kind), name, "{kind:?}");
        }
    }

    #[allow(non_snake_case)]
    fn ParticleKindTextureName(kind: ParticleKind) -> &'static str {
        crate::render::particles::kind_texture_name(kind)
    }

    /// Alambic : `SMOKE` à chaque évaluation, position `(0.4..0.6, 0.7..1.0)`.
    #[test]
    fn alambic_emet_une_fumee() {
        let world = World::with_seed(1);
        let state = etat_de("brewing_stand", &[]);
        let (ps, _) = eval(&world, state, (3, 64, 5), 11);
        assert_eq!(ps.len(), 1);
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::Smoke);
        assert!(p.position.x >= 3.4 && p.position.x <= 3.6);
        assert!(p.position.y >= 64.7 && p.position.y <= 65.0);
        assert!(p.position.z >= 5.4 && p.position.z <= 5.6);
    }

    /// Minerai de redstone : allumé → poussières rouges sur les faces non
    /// pleines ; éteint → aucune.
    #[test]
    fn minerai_de_redstone_allume_emet_des_poussieres() {
        let world = World::with_seed(2);
        let side = etat_de("deepslate_redstone_ore", &[("lit", "true")]);
        let (ps, _) = eval(&world, side, (0, 70, 0), 3);
        assert_eq!(ps.len(), 6, "une poussière par face exposée");
        assert!(ps
            .particles
            .iter()
            .all(|p| matches!(p.kind, ParticleKind::Dust { rgb: 0xFF0000 })));
        let off = etat_de("deepslate_redstone_ore", &[("lit", "false")]);
        let (ps, _) = eval(&world, off, (0, 70, 0), 3);
        assert!(ps.is_empty());
    }

    /// Répéteur alimenté : une poussière rouge, éteint : aucune.
    #[test]
    fn repetiteur_alimente_emet_une_poussiere() {
        let world = World::with_seed(4);
        let on = etat_de(
            "repeater",
            &[("powered", "true"), ("facing", "east"), ("delay", "3")],
        );
        let (ps, _) = eval(&world, on, (8, 60, 8), 5);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.particles[0].kind, ParticleKind::Dust { rgb: 0xFF0000 });
        let off = etat_de("repeater", &[("powered", "false")]);
        let (ps, _) = eval(&world, off, (8, 60, 8), 5);
        assert!(ps.is_empty());
    }

    /// Levier alimenté : 25 % de chance ; sur plusieurs appels, des poussières
    /// rouges sont émises avec la position du levier.
    #[test]
    fn levier_alimente_emet_parfois_une_poussiere() {
        let world = World::with_seed(6);
        for face in ["floor", "ceiling", "wall"] {
            let st = etat_de(
                "lever",
                &[("powered", "true"), ("face", face), ("facing", "east")],
            );
            let mut ps = ParticleSystem::new(7);
            let mut rng = 7u32;
            for _ in 0..200 {
                animate_tick(&world, &mut ps, &mut rng, st, (1, 80, 2), &mut Vec::new());
            }
            assert!(!ps.is_empty(), "face {face} : émision attendue");
            assert!(ps
                .particles
                .iter()
                .all(|p| matches!(p.kind, ParticleKind::Dust { rgb: 0xFF0000 })));
        }
    }

    /// Fil de redstone alimenté : poussières colorées (pas seulement rouge vif
    /// quand la puissance est intermédiaire), même avec des côtés `none`.
    #[test]
    fn fil_de_redstone_alimente_emet_des_poussieres() {
        let world = World::with_seed(8);
        let st = etat_de("redstone_wire", &[("power", "8")]);
        let mut ps = ParticleSystem::new(9);
        let mut rng = 9u32;
        for _ in 0..80 {
            animate_tick(&world, &mut ps, &mut rng, st, (4, 70, 4), &mut Vec::new());
        }
        assert!(!ps.is_empty(), "le fil sous tension émet");
        for p in &ps.particles {
            let ParticleKind::Dust { rgb } = p.kind else {
                panic!("poussière attendue");
            };
            assert_ne!(rgb, 0xFF0000, "couleur dépendante de la puissance");
        }
    }

    /// Ancre de réapparition chargée : `REVERSE_PORTAL` au-dessus ; charge 0 :
    /// rien.
    #[test]
    fn ancre_de_reapparition_chargee_emet_un_portail_inverse() {
        let world = World::with_seed(10);
        let charged = etat_de("respawn_anchor", &[("charges", "2")]);
        let (ps, _) = eval(&world, charged, (2, 90, 2), 13);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.particles[0].kind, ParticleKind::ReversePortal);
        assert!((ps.particles[0].position.y - 91.0).abs() < 1e-6);
        let empty = etat_de("respawn_anchor", &[]);
        let (ps, _) = eval(&world, empty, (2, 90, 2), 13);
        assert!(ps.is_empty());
    }

    /// Fleur de spore : une `FALLING_SPORE_BLOSSOM` à `y+0.7` et 14
    /// `SPORE_BLOSSOM_AIR` dans un monde d'air.
    #[test]
    fn fleur_de_spore_emet_fleur_tombante_et_spores() {
        let world = World::with_seed(12);
        let st = etat_de("spore_blossom", &[]);
        let (ps, _) = eval(&world, st, (0, 100, 0), 15);
        assert_eq!(ps.len(), 15);
        let falling = ps
            .particles
            .iter()
            .filter(|p| p.kind == ParticleKind::FallingSporeBlossom)
            .count();
        let air = ps
            .particles
            .iter()
            .filter(|p| p.kind == ParticleKind::SporeBlossomAir)
            .count();
        assert_eq!(falling, 1);
        assert_eq!(air, 14);
    }

    /// Rose du Wither : 3 essais de `SMOKE` par tick ; émission sur plusieurs
    /// appels avec la bonne plage de positions.
    #[test]
    fn rose_du_wither_emet_de_la_fumee() {
        let world = World::with_seed(14);
        let st = etat_de("wither_rose", &[]);
        let mut ps = ParticleSystem::new(17);
        let mut rng = 17u32;
        for _ in 0..40 {
            animate_tick(&world, &mut ps, &mut rng, st, (6, 80, 6), &mut Vec::new());
        }
        assert!(!ps.is_empty());
        assert!(ps
            .particles
            .iter()
            .all(|p| p.kind == ParticleKind::Smoke
                && (p.position.x - 6.5).abs() <= 0.2
                && (p.position.z - 6.5).abs() <= 0.2));
    }

    /// Colonne de bulles : `drag_down` → `CURRENT_DOWN` ; sinon deux
    /// `BUBBLE_COLUMN_UP`.
    #[test]
    fn colonne_de_bulles_emet_les_bonnes_particules() {
        let world = World::with_seed(16);
        let down = etat_de("bubble_column", &[("drag", "true")]);
        let (ps, _) = eval(&world, down, (1, 50, 1), 18);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.particles[0].kind, ParticleKind::CurrentDown);
        let up = etat_de("bubble_column", &[("drag", "false")]);
        let (ps, _) = eval(&world, up, (1, 50, 1), 18);
        assert_eq!(ps.len(), 2);
        assert!(ps
            .particles
            .iter()
            .all(|p| p.kind == ParticleKind::BubbleColumnUp));
    }

    /// Ruche pleine : goutte de miel sous le bloc ; vide : aucune.
    #[test]
    fn ruche_pleine_emet_une_goutte_de_miel() {
        let world = World::with_seed(18);
        let full = etat_de("beehive", &[("honey_level", "5")]);
        let mut ps = ParticleSystem::new(19);
        let mut rng = 19u32;
        for _ in 0..100 {
            animate_tick(&world, &mut ps, &mut rng, full, (0, 70, 0), &mut Vec::new());
        }
        assert!(!ps.is_empty());
        assert!(ps
            .particles
            .iter()
            .all(|p| p.kind == ParticleKind::DrippingHoney
                && (p.position.y - 69.95).abs() < 1e-4));
        let empty = etat_de("beehive", &[("honey_level", "0")]);
        let mut rng = 19u32;
        let (ps, _) = {
            let mut ps = ParticleSystem::new(19);
            let mut sounds = Vec::new();
            animate_tick(&world, &mut ps, &mut rng, empty, (0, 70, 0), &mut sounds);
            (ps, sounds)
        };
        assert!(ps.is_empty());
    }

    /// Obsidienne pleurante et éponge mouillée : gouttes sur les faces non
    /// pleines (air).
    #[test]
    fn obsidienne_pleurante_et_eponge_mouillee_gouttent() {
        let world = World::with_seed(20);
        let obsidian = etat_de("crying_obsidian", &[]);
        let mut ps = ParticleSystem::new(21);
        let mut rng = 21u32;
        for _ in 0..80 {
            animate_tick(&world, &mut ps, &mut rng, obsidian, (0, 70, 0), &mut Vec::new());
        }
        assert!(ps
            .particles
            .iter()
            .any(|p| p.kind == ParticleKind::DrippingObsidianTear));
        let sponge = etat_de("wet_sponge", &[]);
        let mut ps = ParticleSystem::new(22);
        let mut rng = 22u32;
        for _ in 0..40 {
            animate_tick(&world, &mut ps, &mut rng, sponge, (0, 70, 0), &mut Vec::new());
        }
        assert!(ps
            .particles
            .iter()
            .any(|p| p.kind == ParticleKind::DrippingWater));
    }

    /// Mycelium, feuilles de cerisier et baguette de l'End émettent leurs
    /// particules au fil des appels.
    #[test]
    fn mycelium_cerisier_et_baguette_end() {
        let world = World::with_seed(24);
        let mycelium = etat_de("mycelium", &[]);
        let mut ps = ParticleSystem::new(25);
        let mut rng = 25u32;
        for _ in 0..100 {
            animate_tick(&world, &mut ps, &mut rng, mycelium, (0, 70, 0), &mut Vec::new());
        }
        assert!(ps.particles.iter().all(|p| p.kind == ParticleKind::Mycelium));
        assert!(!ps.is_empty());

        let cherry = etat_de("cherry_leaves", &[]);
        let mut ps = ParticleSystem::new(26);
        let mut rng = 26u32;
        for _ in 0..100 {
            animate_tick(&world, &mut ps, &mut rng, cherry, (0, 70, 0), &mut Vec::new());
        }
        assert!(ps.particles.iter().all(|p| p.kind == ParticleKind::CherryLeaves));
        assert!(!ps.is_empty());

        let rod = etat_de("end_rod", &[("facing", "up")]);
        let mut ps = ParticleSystem::new(27);
        let mut rng = 27u32;
        for _ in 0..100 {
            animate_tick(&world, &mut ps, &mut rng, rod, (0, 70, 0), &mut Vec::new());
        }
        assert!(ps.particles.iter().all(|p| p.kind == ParticleKind::EndRod));
        assert!(!ps.is_empty());
    }

    /// Portail de l'End : une `SMOKE` à `y + 0.8` à chaque évaluation.
    #[test]
    fn portail_de_l_end_emet_une_fumee() {
        let world = World::with_seed(28);
        let st = etat_de("end_portal", &[]);
        let (ps, _) = eval(&world, st, (0, 40, 0), 29);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps.particles[0].kind, ParticleKind::Smoke);
        assert!((ps.particles[0].position.y - 40.8).abs() < 1e-6);
    }

    /// `LeavesBlock.animateTick` sous la pluie : goutte suspendue sous la
    /// feuille si le bloc dessous n'est pas plein/occulte.
    #[test]
    fn feuilles_sous_pluie_gouttent() {
        crate::world::block::environment::set_raining(true);
        let mut world = World::with_seed(42);
        world.get_or_create_chunk(0, 0);
        let leaves = etat_de("oak_leaves", &[]);
        world.set_block_world(2, 200, 2, leaf_block_id());
        let mut ps = ParticleSystem::new(31);
        let mut rng = 31u32;
        let mut emitted = false;
        for _ in 0..120 {
            animate_tick(&world, &mut ps, &mut rng, leaves, (2, 200, 2), &mut Vec::new());
            if ps.particles.iter().any(|p| p.kind == ParticleKind::DrippingWater) {
                emitted = true;
                break;
            }
        }
        crate::world::block::environment::set_raining(false);
        assert!(emitted, "une goutte DrippingWater doit tomber sous les feuilles");
        let p = ps
            .particles
            .iter()
            .find(|p| p.kind == ParticleKind::DrippingWater)
            .unwrap();
        assert!((p.position.y - (200.0 - 0.05)).abs() < 1e-4);
        assert!((p.position.x - 2.0).abs() <= 1.0 + 1e-4);
        assert!((p.position.z - 2.0).abs() <= 1.0 + 1e-4);
    }

    /// `ClientLevel.doAnimateTick` → `trySpawnDripParticles` : goutte de lave
    /// sous un plafond de pierre d'un bloc (air dessous), goutte d'eau sous
    /// une dalle waterloggée, et aucun passage à travers le verre
    /// (`BlockTags.IMPERMEABLE`).
    #[test]
    fn gouttes_sous_plafond_lave_eau_et_verre_impermeable() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(57);
        world.get_or_create_chunk(0, 0);
        let lava = etat_de("lava", &[("level", "0")]);
        let stone = etat_de("stone", &[]);
        let air = crate::world::block::default_state(crate::world::chunk::BLOCK_AIR);
        // Lave à y=100, plafond de pierre y=99, air y=98 : la goutte tombe
        // sous la pierre (`below.y - 0.05` = 98.95).
        world.set_state_world(2, 100, 2, lava);
        world.set_state_world(2, 99, 2, stone);
        world.set_state_world(2, 98, 2, air);
        let mut ps = ParticleSystem::new(1);
        let mut rng = 123u32;
        let mut found = None;
        for _ in 0..200 {
            spawn_fluid_drip_particles(&world, &mut ps, &mut rng, lava, (2, 100, 2));
            if let Some(p) = ps
                .particles
                .iter()
                .find(|p| p.kind == ParticleKind::DrippingLava)
            {
                found = Some((p.position.x, p.position.y, p.position.z));
                break;
            }
        }
        let (px, py, pz) = found.expect("goutte de lave émise");
        assert!((py - (99.0 - 0.05)).abs() < 1e-4, "y = {py}");
        assert!(px >= 2.0 && px < 3.0, "x = {px}");
        assert!(pz >= 2.0 && pz < 3.0, "z = {pz}");

        // Dalle basse waterloggée : la face inférieure est pleine (`flag`) et
        // le bloc dessous est vide → goutte d'eau à `slab.y - 0.05` = 99.95.
        let slab = etat_de(
            "oak_slab",
            &[("type", "bottom"), ("waterlogged", "true")],
        );
        world.set_state_world(4, 100, 4, slab);
        world.set_state_world(4, 99, 4, air);
        let mut ps = ParticleSystem::new(2);
        let mut rng = 456u32;
        let mut found = None;
        for _ in 0..200 {
            spawn_fluid_drip_particles(&world, &mut ps, &mut rng, slab, (4, 100, 4));
            if let Some(p) = ps
                .particles
                .iter()
                .find(|p| p.kind == ParticleKind::DrippingWater)
            {
                found = Some(p.position.y);
                break;
            }
        }
        let py = found.expect("goutte d'eau émise");
        assert!((py - (100.0 - 0.05)).abs() < 1e-4, "y = {py}");

        // Verre imperméable (`BlockTags.IMPERMEABLE`) : aucune goutte.
        let glass = etat_de("glass", &[]);
        let water = etat_de("water", &[("level", "0")]);
        world.set_state_world(6, 100, 6, water);
        world.set_state_world(6, 99, 6, glass);
        world.set_state_world(6, 98, 6, air);
        let mut ps = ParticleSystem::new(3);
        let mut rng = 789u32;
        for _ in 0..200 {
            spawn_fluid_drip_particles(&world, &mut ps, &mut rng, water, (6, 100, 6));
        }
        assert!(
            ps.particles.is_empty(),
            "le verre imperméable bloque les gouttes"
        );
    }

    /// `FallingBlock.animateTick` : 1/16, uniquement si le bloc dessous est
    /// libre ; `BrushableBlock` (sable suspect) émet aussi `FALLING_DUST`.
    #[test]
    fn bloc_tombant_et_brushable_emettent_falling_dust() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(51);
        world.get_or_create_chunk(0, 0);
        world.set_block_world(2, 79, 2, crate::world::chunk::BLOCK_AIR);
        world.set_block_world(4, 79, 4, crate::world::chunk::BLOCK_AIR);
        let sand_id = crate::minecraft_data::id_by_name("sand").unwrap();
        let sand = etat_de("sand", &[]);
        let stone = etat_de("stone", &[]);
        let mut ps = ParticleSystem::new(51);
        let mut rng = 51u32;
        let mut emitted = false;
        for _ in 0..120 {
            animate_tick(&world, &mut ps, &mut rng, sand, (2, 80, 2), &mut Vec::new());
            if !ps.is_empty() {
                emitted = true;
                break;
            }
        }
        assert!(emitted, "sable sur air : poussière attendue");
        let p = &ps.particles[0];
        assert_eq!(p.kind, ParticleKind::FallingDust { block_id: sand_id });
        assert!((p.position.y - (80.0 - 0.05)).abs() < 1e-4);
        assert!((p.position.x - 2.0).abs() <= 1.0 + 1e-4);
        assert!((p.position.z - 2.0).abs() <= 1.0 + 1e-4);
        assert_eq!(p.velocity, Vector3::new(0.0, 0.0, 0.0));

        // Bloc dessous non libre : aucune poussière.
        world.set_block_world(2, 79, 2, stone);
        let mut ps = ParticleSystem::new(52);
        let mut rng = 52u32;
        for _ in 0..200 {
            animate_tick(&world, &mut ps, &mut rng, sand, (2, 80, 2), &mut Vec::new());
        }
        assert!(ps.is_empty(), "sable sur pierre : rien");

        // Sable suspect (`BrushableBlock`).
        let suspicious_id = crate::minecraft_data::id_by_name("suspicious_sand").unwrap();
        let suspicious = etat_de("suspicious_sand", &[]);
        let mut ps = ParticleSystem::new(53);
        let mut rng = 53u32;
        let mut emitted = false;
        for _ in 0..120 {
            animate_tick(&world, &mut ps, &mut rng, suspicious, (4, 80, 4), &mut Vec::new());
            if !ps.is_empty() {
                emitted = true;
                break;
            }
        }
        assert!(emitted, "sable suspect : poussière attendue");
        assert_eq!(
            ps.particles[0].kind,
            ParticleKind::FallingDust { block_id: suspicious_id }
        );
    }

    /// `LightningRodBlock.animateTick` : sous orage uniquement, tirage
    /// `nextInt(200) <= gameTime % 200`, sommet de la heightmap requis,
    /// `ELECTRIC_SPARK` le long de l'axe de `facing` (1 ou 2 particules).
    #[test]
    fn paratonnerre_emet_sous_orage_au_sommet() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(56);
        world.get_or_create_chunk(0, 0);
        let top = crate::world::wandering_trader::world_surface_y(&world, 4, 4) - 1;
        let rod = etat_de("lightning_rod", &[("facing", "up")]);
        world.set_state_world(4, top, 4, rod);

        // Pas d'orage : rien, et le RNG n'est pas consommé.
        let mut ps = ParticleSystem::new(56);
        let mut rng = 56u32;
        let before = rng;
        let weather = AmbientWeather {
            thundering: false,
            game_time: 199,
        };
        for _ in 0..20 {
            animate_tick_with_weather(
                &world,
                &mut ps,
                &mut rng,
                rod,
                (4, top, 4),
                &mut Vec::new(),
                weather,
            );
        }
        assert!(ps.is_empty(), "sans orage : aucune étincelle");
        assert_eq!(rng, before, "le tirage nextInt(200) est court-circuité");

        // Orage et gameTime % 200 = 199 : le tirage est toujours accepté.
        let mut ps = ParticleSystem::new(57);
        let mut rng = 57u32;
        animate_tick_with_weather(
            &world,
            &mut ps,
            &mut rng,
            rod,
            (4, top, 4),
            &mut Vec::new(),
            AmbientWeather {
                thundering: true,
                game_time: 199,
            },
        );
        assert!(
            ps.particles.len() == 1 || ps.particles.len() == 2,
            "UniformInt.of(1,2) : {} particules",
            ps.particles.len()
        );
        for p in &ps.particles {
            assert_eq!(p.kind, ParticleKind::ElectricSpark);
            // Axe Y : ±0.5 en y, ±0.125 en x/z.
            assert!((p.position.x - 4.5).abs() <= 0.125 + 1e-4);
            assert!((p.position.z - 4.5).abs() <= 0.125 + 1e-4);
            assert!((p.position.y - (top as f32 + 0.5)).abs() <= 0.5 + 1e-4);
            assert_eq!(p.velocity.x, 0.0);
            assert_eq!(p.velocity.z, 0.0);
            assert!(p.velocity.y.abs() <= 1.0 + 1e-5);
        }

        // Hors sommet (un bloc au-dessus) : rien.
        let mut ps = ParticleSystem::new(58);
        let mut rng = 58u32;
        animate_tick_with_weather(
            &world,
            &mut ps,
            &mut rng,
            rod,
            (4, top + 1, 4),
            &mut Vec::new(),
            AmbientWeather {
                thundering: true,
                game_time: 199,
            },
        );
        assert!(ps.is_empty(), "hors sommet : aucune étincelle");
    }

    /// `SculkSensorBlock.animateTick` : en phase active, direction horizontale
    /// tirée par `nextInt(6)` (UP/DOWN écartés), `DUST_COLOR_TRANSITION`
    /// `SCULK_TO_REDSTONE` à `y + 0.25` avec `yd = nextFloat·0.04`.
    #[test]
    fn capteur_sculk_actif_emet_transition_de_couleur() {
        let world = World::with_seed(54);
        let active = etat_de(
            "sculk_sensor",
            &[("sculk_sensor_phase", "active")],
        );
        let mut ps = ParticleSystem::new(54);
        let mut rng = 54u32;
        let mut emitted = false;
        for _ in 0..80 {
            animate_tick(&world, &mut ps, &mut rng, active, (3, 40, 5), &mut Vec::new());
            if !ps.is_empty() {
                emitted = true;
                break;
            }
        }
        assert!(emitted, "capteur actif : poussière attendue");
        let p = &ps.particles[0];
        assert!(matches!(p.kind, ParticleKind::DustColorTransition { .. }));
        assert!((p.position.y - 40.25).abs() < 1e-4);
        assert!(p.position.x >= 2.9 && p.position.x <= 4.1, "x={}", p.position.x);
        assert!(p.position.z >= 4.9 && p.position.z <= 6.1, "z={}", p.position.z);
        assert!(p.velocity.x == 0.0 && p.velocity.z == 0.0);
        assert!(p.velocity.y >= 0.0 && p.velocity.y < 0.04);

        let inactive = etat_de(
            "sculk_sensor",
            &[("sculk_sensor_phase", "inactive")],
        );
        let mut ps = ParticleSystem::new(55);
        let mut rng = 55u32;
        for _ in 0..80 {
            animate_tick(&world, &mut ps, &mut rng, inactive, (3, 40, 5), &mut Vec::new());
        }
        assert!(ps.is_empty(), "capteur inactif : rien");
    }

    fn leaf_block_id() -> u16 {
        let id = crate::minecraft_data::id_by_name("oak_leaves").unwrap();
        crate::world::block::default_state(id)
    }

    /// `PointedDripstoneBlock.animateTick` : une stalactite alimentée en eau
    /// émet `DRIPPING_DRIPSTONE_WATER` à `(x+0.5, y+0.25, z+0.5)`.
    #[test]
    fn stalactite_emet_une_goutte_dripstone() {
        let mut world = World::with_seed(43);
        world.get_or_create_chunk(0, 0);
        let tip = etat_de(
            "pointed_dripstone",
            &[("vertical_direction", "down"), ("thickness", "tip")],
        );
        let stone = etat_de("stone", &[]);
        let water = etat_de("water", &[("level", "0")]);
        world.set_block_world(2, 80, 2, tip);
        world.set_block_world(2, 81, 2, stone);
        world.set_block_world(2, 82, 2, water);
        let mut ps = ParticleSystem::new(32);
        let mut rng = 32u32;
        let mut emitted = false;
        for _ in 0..120 {
            animate_tick(&world, &mut ps, &mut rng, tip, (2, 80, 2), &mut Vec::new());
            if ps.particles.iter().any(|p| p.kind == ParticleKind::DrippingDripstoneWater) {
                emitted = true;
                break;
            }
        }
        assert!(emitted, "goutte de dripstone attendue");
        let p = ps
            .particles
            .iter()
            .find(|p| p.kind == ParticleKind::DrippingDripstoneWater)
            .unwrap();
        assert!((p.position.x - 2.5).abs() < 1e-5);
        assert!((p.position.y - 80.25).abs() < 1e-4);
        assert!((p.position.z - 2.5).abs() < 1e-5);

        // Une stalagmite (`vertical_direction=up`) ne goutte pas.
        let stalagmite = etat_de(
            "pointed_dripstone",
            &[("vertical_direction", "up"), ("thickness", "tip")],
        );
        let mut ps = ParticleSystem::new(33);
        let mut rng = 33u32;
        for _ in 0..120 {
            animate_tick(&world, &mut ps, &mut rng, stalagmite, (2, 80, 2), &mut Vec::new());
        }
        assert!(ps.is_empty());
    }

    /// `EndGatewayBlock.animateTick` : `getParticleAmount()` particules
    /// `PORTAL` (6 faces exposées dans l'air) dans le cube du bloc.
    #[test]
    fn passerelle_de_l_end_emet_ses_particules_portail() {
        let mut world = World::with_seed(44);
        world.get_or_create_chunk(0, 0);
        let gateway = etat_de("end_gateway", &[]);
        // Dégage le cube voisin : le terrain du seed 44 peut contenir de la
        // roche opaque autour de (3,100,3) selon le registre de rendu installé
        // par les autres tests du binaire (6 faces visibles attendues).
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    world.set_block_world(3 + dx, 100 + dy, 3 + dz, crate::world::chunk::BLOCK_AIR);
                }
            }
        }
        world.set_block_world(3, 100, 3, gateway);
        let (ps, _) = eval(&world, gateway, (3, 100, 3), 17);
        assert_eq!(ps.len(), 6, "six faces rendues → six particules PORTAL");
        for p in &ps.particles {
            assert_eq!(p.kind, ParticleKind::Portal);
            assert!((p.position.x - 3.0).abs() <= 1.0 + 1e-4);
            assert!((p.position.y - 100.0).abs() <= 1.0 + 1e-4);
            assert!((p.position.z - 3.0).abs() <= 1.0 + 1e-4);
        }
    }

    /// Sons locaux `animateTick` : ancre de réapparition (1/100) et colonne à
    /// bulles (1/200, volume/pitch tirés exactement) émis avec leur position et
    /// leurs multiplicateurs.
    #[test]
    fn sons_ambiance_ancre_et_colonne_a_bulles() {
        use crate::render::particles_ambient::{animate_tick, AmbientSound, AmbientSoundEvent};
        // Ancre chargée : tirage 1/100 puis particule. On force le premier
        // tirage à 0 par essais successifs déterministes.
        let anchor = etat_de("respawn_anchor", &[("charges", "3")]);
        let bubble_down = etat_de("bubble_column", &[("drag", "true")]);
        let bubble_up = etat_de("bubble_column", &[("drag", "false")]);
        let (mut found_anchor, mut found_whirl, mut found_up) = (false, false, false);
        let mut world = World::with_seed(7);
        world.set_block_world(1, 64, 1, anchor);
        world.set_block_world(3, 64, 1, bubble_down);
        world.set_block_world(5, 64, 1, bubble_up);
        for seed in 1u32..2000 {
            let mut ps = ParticleSystem::new(seed);
            let mut rng = seed.wrapping_mul(2654435761) | 1;
            let mut sounds: Vec<AmbientSoundEvent> = Vec::new();
            let mut ps2 = ParticleSystem::new(seed);
            let mut rng2 = rng;
            animate_tick(&world, &mut ps2, &mut rng2, anchor, (1, 64, 1), &mut sounds);
            for ev in &sounds {
                if ev.sound == AmbientSound::RespawnAnchorAmbient {
                    assert_eq!(ev.position, [1.5, 64.5, 1.5]);
                    assert_eq!(ev.volume, 1.0);
                    assert_eq!(ev.pitch, 1.0);
                    found_anchor = true;
                }
            }
            let mut sounds = Vec::new();
            let mut rng = seed.wrapping_mul(2246822519) | 1;
            animate_tick(&world, &mut ps, &mut rng, bubble_down, (3, 64, 1), &mut sounds);
            for ev in &sounds {
                if ev.sound == AmbientSound::BubbleColumnWhirlpoolAmbient {
                    assert_eq!(ev.position, [3.0, 64.0, 1.0]);
                    assert!((0.2..0.4).contains(&ev.volume));
                    assert!((0.9..1.05).contains(&ev.pitch));
                    found_whirl = true;
                }
            }
            let mut sounds = Vec::new();
            animate_tick(&world, &mut ps, &mut rng, bubble_up, (5, 64, 1), &mut sounds);
            for ev in &sounds {
                if ev.sound == AmbientSound::BubbleColumnUpwardsAmbient {
                    assert_eq!(ev.position, [5.0, 64.0, 1.0]);
                    assert!((0.2..0.4).contains(&ev.volume));
                    assert!((0.9..1.05).contains(&ev.pitch));
                    found_up = true;
                }
            }
            if found_anchor && found_whirl && found_up {
                break;
            }
        }
        assert!(found_anchor, "ambiance d'ancre chargée attendue");
        assert!(found_whirl, "ambiance tourbillonnante attendue");
        assert!(found_up, "ambiance montante attendue");
    }


    /// La table dense `bloc → animateTick potentiel` couvre tous les blocs
    /// traités par `animate_tick` (familles + noms de la table `match`) et
    /// rejette les blocs ordinaires.
    #[test]
    fn table_dense_des_blocs_animes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        for name in [
            "torch",
            "soul_wall_torch",
            "wall_torch",
            "redstone_torch",
            "campfire",
            "soul_campfire",
            "furnace",
            "smoker",
            "blast_furnace",
            "candle",
            "red_candle_cake",
            "enchanting_table",
            "ender_chest",
            "nether_portal",
            "lava",
            "fire",
            "soul_fire",
            "brewing_stand",
            "crying_obsidian",
            "wet_sponge",
            "respawn_anchor",
            "redstone_ore",
            "deepslate_redstone_ore",
            "repeater",
            "lever",
            "redstone_wire",
            "wither_rose",
            "spore_blossom",
            "end_rod",
            "end_portal",
            "mycelium",
            "cherry_leaves",
            "oak_leaves",
            "beehive",
            "bee_nest",
            "bubble_column",
            "lightning_rod",
            "pointed_dripstone",
            "end_gateway",
            "sand",
            "suspicious_sand",
            "suspicious_gravel",
            "sculk_sensor",
            "calibrated_sculk_sensor",
        ] {
            assert!(
                block_may_animate(id(name)),
                "{name} doit être classé animable"
            );
            assert!(
                block_may_animate_slow(id(name)),
                "calcul direct : {name} animable"
            );
        }
        for name in [
            "air",
            "stone",
            "dirt",
            "oak_planks",
            "water",
            "glass",
            "deepslate",
            "grass_block",
            "smooth_stone",
        ] {
            assert!(
                !block_may_animate(id(name)),
                "{name} ne doit pas être classé animable"
            );
        }
        // Équivalence table / calcul direct sur tout le registre.
        for block in 0..crate::minecraft_data::block_count() as u16 {
            assert_eq!(
                block_may_animate(block),
                block_may_animate_slow(block),
                "bloc {block}"
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 1 000 000 d'appels
    /// `animate_tick` sur des états ordinaires sans `animateTick` (pierre,
    /// terre, planches, eau) — le balayage `ClientLevel.animateTick` en fait
    /// 1 334 par tick. Lancer avec
    /// `cargo test --bin minecraft_rs --profile test bench_animate_tick_blocs_ordinaires -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_animate_tick_blocs_ordinaires() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let world = World::with_seed(99);
        let states = [
            etat_de("stone", &[]),
            etat_de("dirt", &[]),
            etat_de("oak_planks", &[]),
            etat_de("water", &[("level", "0")]),
        ];
        let n = 1_000_000usize;
        let mut ps = ParticleSystem::new(7);
        let mut rng = 7u32;
        let mut sounds = Vec::new();
        let t = std::time::Instant::now();
        for i in 0..n {
            let state = std::hint::black_box(states[i % states.len()]);
            animate_tick(&world, &mut ps, &mut rng, state, (3, 64, 5), &mut sounds);
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert!(ps.is_empty() && sounds.is_empty());
        println!("[ANIMATE-TICK-ORDINAIRE] {n} appels : {ms:.3} ms");
    }

    /// **Mesure reproductible** (`#[ignore]`) : un tick complet
    /// `ClientLevel.animateTick` (1 334 positions, 3×3 chunks chargés autour
    /// de la caméra) sur l'Overworld — borne le coût du balayage par tick.
    /// `cargo test --bin minecraft_rs --profile test bench_animate_tick_tick_complet -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_animate_tick_tick_complet() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use std::sync::{Arc, Mutex};
        let mut world = World::with_seed(1234);
        for cx in -1..=1 {
            for cz in -1..=1 {
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(crate::world::chunk::Chunk::new(cx, cz))));
            }
        }
        let camera = Vector3::new(8.0, 100.0, 8.0);
        let ticks = 200usize;
        let mut best = f64::MAX;
        for _ in 0..3 {
            let mut ps = ParticleSystem::new(31);
            let t = std::time::Instant::now();
            for _ in 0..ticks {
                let _ = tick_with_weather(&world, &mut ps, camera, AmbientWeather::default());
                ps.particles.clear();
            }
            let ms = t.elapsed().as_secs_f64() * 1000.0 / ticks as f64;
            best = best.min(ms);
        }
        println!("[ANIMATE-TICK-COMPLET] {ticks} ticks : {best:.3} ms/tick");
    }
}
