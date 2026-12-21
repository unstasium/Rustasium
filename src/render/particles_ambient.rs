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
// - `LanternBlock` / `SoulLanternBlock` : **aucun** `animateTick` Vanilla →
//   rien n'est émis (la lumière reste portée par le maillage/lightmap) ;
// - `NoteBlock.triggerEvent` (particule `NOTE`) est émis côté app, au moment
//   où le bloc de note joue (voir `App::tick`), pas ici.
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
//   (`±1/5000` par axe) n'est pas simulée par le moteur de particules ;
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
}

/// Son + position monde (`Level.playLocalSound`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AmbientSoundEvent {
    pub sound: AmbientSound,
    pub position: [f32; 3],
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
    let mut sounds = Vec::new();
    let base = [
        camera.x.floor() as i32,
        camera.y.floor() as i32,
        camera.z.floor() as i32,
    ];
    let mut rng = particles.ambient_rng;
    for _ in 0..ATTEMPTS {
        do_animate_tick(world, particles, &mut rng, base, RANGE_NEAR, &mut sounds);
        do_animate_tick(world, particles, &mut rng, base, RANGE_FAR, &mut sounds);
    }
    tick_campfire_block_entities(world, particles, &mut rng, camera, &mut sounds);
    particles.ambient_rng = rng;
    sounds
}

/// `ClientLevel.doAnimateTick` : position aléatoire dans `±range`, état du
/// bloc puis `Block.animateTick` et fluide.
fn do_animate_tick(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    base: [i32; 3],
    range: i32,
    sounds: &mut Vec<AmbientSoundEvent>,
) {
    let x = base[0] + next_int(rng, range) - next_int(rng, range);
    let y = base[1] + next_int(rng, range) - next_int(rng, range);
    let z = base[2] + next_int(rng, range) - next_int(rng, range);
    let state = world.get_state_world(x, y, z);
    animate_tick(world, particles, rng, state, (x, y, z), sounds);
}

/// Réplique les `animateTick` de blocs/fluides retenus.
fn animate_tick(
    world: &World,
    particles: &mut ParticleSystem,
    rng: &mut u32,
    state: u16,
    pos: (i32, i32, i32),
    sounds: &mut Vec<AmbientSoundEvent>,
) {
    if is_air_state(state) {
        return;
    }
    let block = block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    let (x, y, z) = pos;
    let (fx, fy, fz) = (x as f32, y as f32, z as f32);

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
                    sounds.push(AmbientSoundEvent {
                        sound: AmbientSound::CampfireCrackle,
                        position: center,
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
                            sounds.push(AmbientSoundEvent {
                                sound: AmbientSound::FurnaceFireCrackle,
                                position: center,
                            });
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
                            sounds.push(AmbientSoundEvent {
                                sound: AmbientSound::SmokerSmoke,
                                position: center,
                            });
                        }
                        particles.spawn_with_velocity(
                            ParticleKind::Smoke,
                            Vector3::new(fx + 0.5, fy + 1.1, fz + 0.5),
                            Vector3::new(0.0, 0.0, 0.0),
                        );
                    }
                    _ => {
                        if next_int(rng, 10) == 0 {
                            sounds.push(AmbientSoundEvent {
                                sound: AmbientSound::BlastFurnaceFireCrackle,
                                position: center,
                            });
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
                            sounds.push(AmbientSoundEvent {
                                sound: AmbientSound::CandleAmbient,
                                position: [p.x + 0.5, p.y + 0.5, p.z + 0.5],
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
                sounds.push(AmbientSoundEvent {
                    sound: AmbientSound::PortalAmbient,
                    position: [fx + 0.5, fy + 0.5, fz + 0.5],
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
                    sounds.push(AmbientSoundEvent {
                        sound: AmbientSound::LavaPop,
                        position: p,
                    });
                }
                if next_int(rng, 200) == 0 {
                    sounds.push(AmbientSoundEvent {
                        sound: AmbientSound::LavaAmbient,
                        position: [fx, fy, fz],
                    });
                }
            }
        }
        // `BaseFireBlock.animateTick` (`fire` et `soul_fire`).
        "fire" | "soul_fire" => {
            // `BaseFireBlock.animateTick` : `nextInt(24) == 0` →
            // `FIRE_AMBIENT` au centre du bloc (volume 1+rand, pitch
            // `rand·0.7+0.3`).
            if next_int(rng, 24) == 0 {
                sounds.push(AmbientSoundEvent {
                    sound: AmbientSound::FireAmbient,
                    position: [fx + 0.5, fy + 0.5, fz + 0.5],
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
}
