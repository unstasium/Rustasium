// render/weather.rs - Pluie et neige (`LevelRenderer.renderSnowAndRain`, 1.20.1).
//
// Colonnes de quads verticaux de 1 bloc de large autour de la caméra
// (`RAIN_RADIUS` = 10 blocs, soit 21×21 colonnes ; l'alpha s'annule vers
// 14 blocs, comme `renderSnowAndRain`), texturées par `rain.png` / `snow.png`
// selon la précipitation du biome (`Biome.getPrecipitationAt` : neige si
// `coldEnoughToSnow` < 0.15).
//
// Écarts documentés par rapport à Vanilla :
// - la colonne est ancrée sur `World::motion_blocking_height` (heightmap
//   `MOTION_BLOCKING` du chunk chargé, blocs posés/détruits compris) ; pour les
//   colonnes dont le chunk n'est pas chargé, repli sur la hauteur de surface du
//   worldgen (`base_height_of(MotionBlocking)`) puis `camY ± 10` sans graine.
//   La géométrie est reconstruite dès qu'une édition de bloc touche la boîte
//   des colonnes visibles (`World::edits_in_rect_since` comparée à la révision
//   mémorisée, en plus du déplacement de 2 blocs) : une édition sous la pluie
//   déplace la colonne à la frame suivante, une édition lointaine ne force
//   plus la reconstruction des 441 colonnes ; si le journal borné du monde
//   déborde (éditions innombrables entre deux frames), la reconstruction
//   redevient conservatrice ;
// - l'éclairage (`LevelRenderer.getLightColor`) est échantillonné par colonne
//   dans le `World` à `l2 = max(sol, camY)` et porté par le sommet : la couleur
//   est `(1, 1, 1, alpha)` et la lumière packée `[block, sky]` est échantillonnée
//   dans la `LightTexture` 16×16 (`@group(1)` du shader, comme les entités et
//   les particules), donc heure, météo, gamma et vision nocturne s'appliquent.
//   La neige utilise la formule Vanilla `(niveau·16·3 + 240)/4`, soit
//   `0.75·niveau + 3.75` en niveaux de lightmap, qui éclaircit les ombres ;
//   [`weather_light`] reste le modèle monochrome CPU équivalent (tests/docs) ;
// - la géométrie n'est reconstruite que quand la caméra a bougé de 2 blocs
//   (le défilement des UV reste animé par l'uniform) : les appels de biome
//   (multi-noise) sont ainsi amortis et mis en cache par colonne ;
// - les éclairs (`LightningBolt` + flash `LightTexture`) ne font pas partie de
//   `LevelRenderer.renderSnowAndRain` : seules la pluie/neige sont rendues ici.
//
// Éclaboussures et son (`LevelRenderer.tickRain`) : [`tick_rain_samples`] et
// [`tick_rain_world_full`] reproduisent la boucle Vanilla complète (un seul
// `RandomSource` par tick, graine `ticks·312987231`, `nextInt(21)-10`, compte
// `(int)(100·f²)`, `f = getRainLevel/(fancy ? 1 : 2)`, `nextDouble` pour le
// point d'impact, `MOTION_BLOCKING`, `getPrecipitationAt == RAIN`, puis le
// tirage `nextInt(3) < rainSoundTime++` pour `weather.rain` (0.2, pitch 1.0)
// ou `weather.rain.above` (0.1, pitch 0.5)). L'appelant fournit la
// hauteur/surface/le biome ; `app/frame.rs` câble le `World`, met en file les
// particules et transmet le son à `AudioEngine::play_rain_sound`.
// `ParticleTypes.RAIN` = `WaterDropParticle` et `SMOKE` sur lave/magma/feu de
// camp allumé, comme Vanilla. Aucune particule n'est créée pour
// `Precipitation.SNOW` : Vanilla ne fait que les colonnes de neige
// (`renderSnowAndRain`) ; `SnowflakeParticle` n'est émis que par
// `PowderSnowBlock`, hors météo.
//
// Perf : `motion_blocking_height` utilise `Chunk::highest_state_y_where`
// (sections 16³ vides sautées, boîtes de collision par état sans allocation) et
// la fumée de pluie passe par une table dense `état → magma/feu de camp allumé`
// au lieu de relire `block_name`/`property` à chaque éclaboussure.
//
/// Vrai si une édition de bloc depuis `since_revision` touche le carré de
/// colonnes de pluie/neige rendues autour de `camera` (rayon `radius`, bornes
/// incluses comme la boucle `-radius..=radius` de `build_columns_with_light_into`).
pub fn edits_affect_rain_columns(
    world: &World,
    since_revision: u64,
    camera: [f32; 3],
    radius: i32,
) -> bool {
    let cx = camera[0].floor() as i32;
    let cz = camera[2].floor() as i32;
    let r = radius.max(0);
    world.edits_in_rect_since(since_revision, cx - r, cx + r, cz - r, cz + r)
}

// Niveau de pluie : [`WeatherLevels`] porte `Level.oRainLevel/rainLevel` et
// `oThunderLevel/thunderLevel` : `ServerLevel.advanceWeatherCycle` fait varier
// les niveaux de ±0.01 par tick, `Level.getRainLevel(partialTick)` interpole
// (`Mth.lerp`), `getThunderLevel(partial)` multiplie par `getRainLevel`.
// `App::tick_world_clock` avance ces niveaux chaque tick, le rendu utilise
// `getRainLevel(partialTick)` (`renderSnowAndRain`) et `tickRain` utilise
// `getRainLevel(1.0F)`.

use crate::world::world::ChunkHasher;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::{Arc, Mutex, OnceLock};

use wgpu::util::DeviceExt;

use crate::audio::{RainSoundKind, RainSoundPlay, RainSoundState};
use crate::world::gen::rng::LegacyRandomSource;
use crate::world::world::World;

/// Rayon des colonnes de pluie (`LevelRenderer.renderSnowAndRain` :
/// `l = Minecraft.useFancyGraphics() ? 10 : 5`).
pub const RAIN_RADIUS: i32 = 10;
pub const RAIN_RADIUS_FAST: i32 = 5;

/// Rayon effectif selon l'option Graphics (`useFancyGraphics`).
pub fn rain_radius(fancy: bool) -> i32 {
    if fancy {
        RAIN_RADIUS
    } else {
        RAIN_RADIUS_FAST
    }
}
/// Diamètre des colonnes (`LevelRenderer.RAIN_DIAMETER`).
pub const RAIN_DIAMETER: i32 = 21;
/// Météo : 0 = clair, 1 = pluie, 2 = orage.
pub const WEATHER_CLEAR: u8 = 0;
pub const WEATHER_RAIN: u8 = 1;
pub const WEATHER_THUNDER: u8 = 2;

/// Précipitation d'une colonne (`Biome.Precipitation`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Precipitation {
    None,
    Rain,
    Snow,
}

/// `Biome.getPrecipitationAt` : `NONE` si le biome n'a pas de précipitations,
/// `SNOW` si `coldEnoughToSnow(pos)` (`getTemperature < 0.15`), `RAIN` sinon.
pub fn precipitation(has_precipitation: bool, cold_enough_to_snow: bool) -> Precipitation {
    if !has_precipitation {
        Precipitation::None
    } else if cold_enough_to_snow {
        Precipitation::Snow
    } else {
        Precipitation::Rain
    }
}

// ─────────────────────────────── Niveaux météo ──────────────────────────────

/// Pas de variation par tick (`ServerLevel.advanceWeatherCycle` : ±0.01).
pub const WEATHER_LEVEL_STEP: f32 = 0.01;

/// `Level.oRainLevel`/`rainLevel` et `oThunderLevel`/`thunderLevel`
/// (Vanilla 1.20.1).
///
/// - `tick(raining, thundering)` est `ServerLevel.advanceWeatherCycle` :
///   `o = current`, puis `current ±= 0.01`, borné à `[0, 1]` (l'orage est
///   avancé avant la pluie, comme Java) ;
/// - `get_rain_level(partial)` = `Mth.lerp(partial, oRainLevel, rainLevel)` ;
/// - `get_thunder_level(partial)` = `lerp(partial, oThunderLevel,
///   thunderLevel) * get_rain_level(partial)` (`Level.getThunderLevel`) ;
/// - `set_rain_level`/`set_thunder_level` = `Level.setRainLevel` (les deux
///   champs prennent la même valeur, utilisé par `ClientPacketListener`) ;
/// - `prepare_weather` = `Level.prepareWeather` (monde chargé sous la pluie :
///   `rainLevel = 1`, `thunderLevel = 1`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WeatherLevels {
    o_rain_level: f32,
    rain_level: f32,
    o_thunder_level: f32,
    thunder_level: f32,
}

impl WeatherLevels {
    pub fn new() -> Self {
        Self::default()
    }

    /// `Level.setRainLevel` : borne à `[0, 1]` et copie dans `oRainLevel`.
    pub fn set_rain_level(&mut self, level: f32) {
        let f = level.clamp(0.0, 1.0);
        self.o_rain_level = f;
        self.rain_level = f;
    }

    /// `Level.setThunderLevel` : borne à `[0, 1]` et copie dans `oThunderLevel`.
    pub fn set_thunder_level(&mut self, level: f32) {
        let f = level.clamp(0.0, 1.0);
        self.o_thunder_level = f;
        self.thunder_level = f;
    }

    /// `Level.prepareWeather` : au chargement d'un monde pluvieux/orageux.
    pub fn prepare_weather(&mut self, raining: bool, thundering: bool) {
        if raining {
            self.rain_level = 1.0;
        }
        if thundering {
            self.thunder_level = 1.0;
        }
    }

    /// Un tick de `ServerLevel.advanceWeatherCycle` : `rainLevel` et
    /// `thunderLevel` convergent de ±0.01 par tick vers 1 (pluie/orage) ou 0.
    pub fn tick(&mut self, raining: bool, thundering: bool) {
        self.o_thunder_level = self.thunder_level;
        if thundering {
            self.thunder_level += WEATHER_LEVEL_STEP;
        } else {
            self.thunder_level -= WEATHER_LEVEL_STEP;
        }
        self.thunder_level = self.thunder_level.clamp(0.0, 1.0);

        self.o_rain_level = self.rain_level;
        if raining {
            self.rain_level += WEATHER_LEVEL_STEP;
        } else {
            self.rain_level -= WEATHER_LEVEL_STEP;
        }
        self.rain_level = self.rain_level.clamp(0.0, 1.0);
    }

    /// `Level.getRainLevel(partialTick)` = `Mth.lerp(partial, o, current)`.
    pub fn get_rain_level(&self, partial: f32) -> f32 {
        self.o_rain_level + (self.rain_level - self.o_rain_level) * partial
    }

    /// `Level.getThunderLevel(partialTick)` =
    /// `Mth.lerp(partial, oThunder, thunder) * getRainLevel(partial)`.
    pub fn get_thunder_level(&self, partial: f32) -> f32 {
        (self.o_thunder_level + (self.thunder_level - self.o_thunder_level) * partial)
            * self.get_rain_level(partial)
    }

    /// Valeur courante sans interpolation (`getRainLevel(1.0F)`).
    pub fn rain_level(&self) -> f32 {
        self.rain_level
    }

    /// Valeur courante sans interpolation de l'orage.
    pub fn thunder_level(&self) -> f32 {
        self.thunder_level
    }

    /// Valeur au tick précédent (`oRainLevel`).
    pub fn previous_rain_level(&self) -> f32 {
        self.o_rain_level
    }
}

// ───────────────────────────── Éclairage des colonnes ────────────────────────

/// Lumière packée Vanilla : `skylight << 4 | blocklight` (`Level.getBrightness`),
/// comme `world::light::pack_light`.
pub fn pack_light(sky: u8, block: u8) -> u8 {
    ((sky & 15) << 4) | (block & 15)
}

/// `LightTexture.getBrightness` en niveaux **fractionnaires** : la neige
/// échantillonne la lightmap entre deux texels (`0.75·niveau + 3.75`).
fn brightness_f(level: f32) -> f32 {
    let f = (level / 15.0).clamp(0.0, 1.0);
    f / (4.0 - 3.0 * f)
}

/// Facteur lumineux d'une colonne, équivalent monochrome de `getLightColor`
/// + échantillonnage de `LightTexture` (1.20.1).
///
/// - pluie : coordonnées lightmap `sky·16` / `block·16` (niveaux bruts) ;
/// - neige : `(niveau·16·3 + 240)/4` → `0.75·niveau + 3.75` (éclaircit les
///   ombres, `LevelRenderer.renderSnowAndRain`) ;
/// - luminance des canaux RGB de `LightTexture.compute_pixels` (ciel + courbe
///   du blocklight, `flicker = 0`), sans l'heure ni le gamma (écart documenté).
pub fn weather_light(packed: u8, snow: bool) -> f32 {
    let mut sky = (packed >> 4) as f32;
    let mut block = (packed & 15) as f32;
    if snow {
        sky = sky * 0.75 + 3.75;
        block = block * 0.75 + 3.75;
    }
    // `f8` (ciel, midi : `f1 = 1`) et `f9` (`flicker + 1.5`, flicker = 0).
    let f8 = brightness_f(sky);
    let f9 = brightness_f(block) * 1.5;
    let r = (f9 + f8).min(1.0);
    let g = (f9 * ((f9 * 0.6 + 0.4) * 0.6 + 0.4) + f8).min(1.0);
    let b = (f9 * (f9 * f9 * 0.6 + 0.4) + f8).min(1.0);
    ((r + g + b) / 3.0).clamp(0.0, 1.0)
}

/// Handle vers le `World`, câblé par `app/frame.rs`. Le `WeatherRenderer` n'a
/// pas de référence au monde (le `Renderer` ne la transporte pas) : ce slot
/// global permet d'échantillonner `getLightColor` **uniquement lors d'une
/// reconstruction** de géométrie, sans relire 441 colonnes à chaque frame.
static WORLD_HANDLE: OnceLock<Mutex<Option<Arc<Mutex<World>>>>> = OnceLock::new();

fn world_slot() -> &'static Mutex<Option<Arc<Mutex<World>>>> {
    WORLD_HANDLE.get_or_init(|| Mutex::new(None))
}

/// Publie le `World` courant pour l'éclairage des colonnes (`app/frame.rs`).
/// Idempotent tant que le monde n'est pas remplacé (chargement d'une sauvegarde).
pub fn bind_world(world: &Arc<Mutex<World>>) {
    let mut slot = world_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let same = slot
        .as_ref()
        .is_some_and(|bound| Arc::ptr_eq(bound, world));
    if !same {
        *slot = Some(world.clone());
    }
}

fn bound_world() -> Option<Arc<Mutex<World>>> {
    world_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}


static RAIN_SIZE_TABLE: OnceLock<([f32; 1024], [f32; 1024])> = OnceLock::new();

fn rain_size_arrays() -> &'static ([f32; 1024], [f32; 1024]) {
    RAIN_SIZE_TABLE.get_or_init(|| {
        let mut sizes_x = [0.0f32; 32 * 32];
        let mut sizes_z = [0.0f32; 32 * 32];
        for i in 0..32i32 {
            for j in 0..32i32 {
                let f = (j - 16) as f32;
                let f1 = (i - 16) as f32;
                let f2 = (f * f + f1 * f1).sqrt();
                // Vanilla divise par zéro au centre exact (f2 = 0) : on
                // renvoie un quad dégénéré (taille nulle) plutôt qu'un NaN.
                if f2 < 1e-4 {
                    continue;
                }
                sizes_x[(i << 5 | j) as usize] = -f1 / f2;
                sizes_z[(i << 5 | j) as usize] = f / f2;
            }
        }
        (sizes_x, sizes_z)
    })
}

/// Table `rainSizeX`/`rainSizeZ` Vanilla (32×32) : les colonnes de pluie sont
/// des quads de 1 bloc tournés vers la caméra (offsets relatifs -16..15).
pub fn rain_size_table() -> (Vec<f32>, Vec<f32>) {
    let (sizes_x, sizes_z) = rain_size_arrays();
    (sizes_x.to_vec(), sizes_z.to_vec())
}

/// Graine du `RandomSource` par colonne (`renderSnowAndRain`) : opérations
/// **i32 débordantes** comme Java, puis XOR.
fn column_seed(x: i32, z: i32) -> i64 {
    let a = x
        .wrapping_mul(x)
        .wrapping_mul(3121)
        .wrapping_add(x.wrapping_mul(45238971));
    let b = z
        .wrapping_mul(z)
        .wrapping_mul(418711)
        .wrapping_add(z.wrapping_mul(13761));
    (a ^ b) as i64
}

/// Hash de défilement par colonne (`i3 = ticks + x²·3121 + x·45238971 +
/// z²·418711 + z·13761 & 31`), en i32 débordant.
fn column_hash(x: i32, z: i32) -> u32 {
    let h = x
        .wrapping_mul(x)
        .wrapping_mul(3121)
        .wrapping_add(x.wrapping_mul(45238971))
        .wrapping_add(z.wrapping_mul(z).wrapping_mul(418711))
        .wrapping_add(z.wrapping_mul(13761));
    (h & 31) as u32
}

/// `BitRandomSource.nextFloat` = `next(24) / 2^24` (bits 24..47 de la graine).
fn next_float(rng: &mut LegacyRandomSource) -> f32 {
    ((rng.next_int() as u32) >> 8) as f32 / 16_777_216.0
}

/// `MarsagliaPolarGaussian.nextGaussian` (deux tirages pour un `nextDouble`
/// dans `nextGaussian` : on consomme donc autant de tirages que Vanilla).
struct Gaussian {
    next: f64,
    have_next: bool,
}

impl Gaussian {
    fn new() -> Self {
        Self {
            next: 0.0,
            have_next: false,
        }
    }

    fn next_gaussian(&mut self, rng: &mut LegacyRandomSource) -> f64 {
        if self.have_next {
            self.have_next = false;
            return self.next;
        }
        let (d0, d1, d2) = loop {
            let d0 = 2.0 * rng.next_double() - 1.0;
            let d1 = 2.0 * rng.next_double() - 1.0;
            let d2 = d0 * d0 + d1 * d1;
            if d2 < 1.0 && d2 != 0.0 {
                break (d0, d1, d2);
            }
        };
        let d3 = (-2.0 * d2.ln() / d2).sqrt();
        self.next = d1 * d3;
        self.have_next = true;
        d0 * d3
    }
}

/// Sommet d'une colonne de pluie/neige : position monde, `uv.x` = bord (0/1),
/// `uv.y` = hash de défilement, `uv_v` = base de texture de la colonne
/// (`j2`/`k2` Vanilla selon le sommet), `extra` = aléas par colonne,
/// `color` = `(1, 1, 1, alpha)` (Vanilla `PARTICLE`), `light` =
/// `[block_light, sky_light]` 0..15 (niveaux bruts en pluie, `(3·n+240)/4` en
/// neige) pour la `LightTexture`.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WeatherVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub uv_v: f32,
    pub extra: [f32; 4],
    pub color: [f32; 4],
    pub light: [f32; 2],
}

impl WeatherVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<WeatherVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 40,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 56,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

/// Construit les colonnes de pluie/neige autour de la caméra.
///
/// `precip_at(x, z)` fournit la précipitation du biome (le cache et
/// l'échantillonnage worldgen vivent dans `WeatherRenderer`).
/// Renvoie `(sommets, indices, colonnes de pluie, colonnes de neige)` : les
/// quads de pluie occupent `[0, pluie·6)` indices, ceux de neige la suite.
pub fn build_columns(
    camera: [f32; 3],
    rain_level: f32,
    precip_at: &mut dyn FnMut(i32, i32) -> Precipitation,
) -> (Vec<WeatherVertex>, Vec<u32>, u32, u32) {
    // Repli historique sans heightmap : colonne centrée sur la caméra.
    build_columns_with_height(camera, rain_level, precip_at, &mut |_, _| None)
}

/// Variante avec heightmap : `height_at(x, z)` renvoie le sommet de la colonne
/// (premier y d'air au-dessus du terrain, `MOTION_BLOCKING`) ou `None` pour
/// garder le repli `camY ± RAIN_RADIUS`.
///
/// Vanilla `LevelRenderer.renderSnowAndRain` ancre chaque colonne sur
/// `level.getHeight(Heightmap.Types.MOTION_BLOCKING, x, z)` :
/// `bas = max(camY - RAIN_RADIUS, sol)`, `haut = max(camY + RAIN_RADIUS, sol)`,
/// et la colonne est ignorée si `bas == haut`. La pluie part donc du sol et
/// monte jusqu'à 10 blocs au-dessus de la caméra, elle ne flotte ni ne
/// s'enfouit sous le terrain.
pub fn build_columns_with_height(
    camera: [f32; 3],
    rain_level: f32,
    precip_at: &mut dyn FnMut(i32, i32) -> Precipitation,
    height_at: &mut dyn FnMut(i32, i32) -> Option<i32>,
) -> (Vec<WeatherVertex>, Vec<u32>, u32, u32) {
    build_columns_with_height_radius(
        camera,
        rain_level,
        RAIN_RADIUS,
        precip_at,
        height_at,
    )
}

/// Variante avec rayon explicite (`useFancyGraphics` : 10, sinon 5).
pub fn build_columns_with_height_radius(
    camera: [f32; 3],
    rain_level: f32,
    radius: i32,
    precip_at: &mut dyn FnMut(i32, i32) -> Precipitation,
    height_at: &mut dyn FnMut(i32, i32) -> Option<i32>,
) -> (Vec<WeatherVertex>, Vec<u32>, u32, u32) {
    build_columns_with_light(
        camera,
        rain_level,
        radius,
        precip_at,
        height_at,
        // Sans source de lumière : plein ciel (comportement historique).
        &mut |_, _, _| crate::world::chunk::light::FULL_SKY,
    )
}

/// Variante avec éclairage Vanilla : `light_at(x, y, z)` renvoie la lumière
/// packée (`skylight << 4 | blocklight`) à `y = max(sol, camY)`
/// (`LevelRenderer.renderSnowAndRain`, `l2`).
/// Tampons réutilisables de la construction des colonnes de météo (quatre
/// `Vec` dans lesquels pluie et neige sont écrites séparément puis
/// téléversées en deux tranches GPU).
#[derive(Default)]
pub struct WeatherScratch {
    pub rain_verts: Vec<WeatherVertex>,
    pub snow_verts: Vec<WeatherVertex>,
    pub rain_indices: Vec<u32>,
    pub snow_indices: Vec<u32>,
}

/// Variante sans allocation de [`build_columns_with_light`] : vide `scratch`
/// puis y écrit les sommets/indices de pluie et de neige. Renvoie
/// `(colonnes_pluie, colonnes_neige)` ; l'index de base des quads de neige
/// reste relatif à ses propres sommets (l'appelant décale lors du
/// téléversement ou de l'assemblage).
pub fn build_columns_with_light_into(
    camera: [f32; 3],
    rain_level: f32,
    radius: i32,
    precip_at: &mut dyn FnMut(i32, i32) -> Precipitation,
    height_at: &mut dyn FnMut(i32, i32) -> Option<i32>,
    light_at: &mut dyn FnMut(i32, i32, i32) -> u8,
    scratch: &mut WeatherScratch,
) -> (u32, u32) {
    let (sizes_x, sizes_z) = rain_size_arrays();
    let cx = camera[0].floor() as i32;
    let cz = camera[2].floor() as i32;
    // Vanilla `j = Mth.floor(cameraY)` (coordonnée bloc entière).
    let cam_y = camera[1].floor() as i32;

    let WeatherScratch {
        rain_verts,
        snow_verts,
        rain_indices,
        snow_indices,
    } = scratch;
    rain_verts.clear();
    snow_verts.clear();
    rain_indices.clear();
    snow_indices.clear();

    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let x = cx + dx;
            let z = cz + dz;
            let precip = precip_at(x, z);
            if precip == Precipitation::None {
                continue;
            }

            let idx = ((dz + 16) * 32 + dx + 16) as usize;
            let d0 = sizes_x[idx] * 0.5;
            let d1 = sizes_z[idx] * 0.5;
            let wx = x as f32 + 0.5;
            let wz = z as f32 + 0.5;

            // `renderSnowAndRain` :
            //   int i2 = level.getHeight(MOTION_BLOCKING, x, z); // premier air
            //   int j2 = max(j - l, i2);   // bas  = max(camY - l, sol)
            //   int k2 = max(j + l, i2);   // haut = max(camY + l, sol)
            //   if (j2 != k2) { ... }
            // La colonne monte donc jusqu'à 10 blocs au-dessus de la caméra et
            // s'arrête au sol ; si le sol est plus haut que camY + l, elle est
            // dégénérée et Vanilla ne dessine rien.
            let ground = height_at(x, z);
            let (bottom, top) = match ground {
                Some(ground) => {
                    let bottom = (cam_y - radius).max(ground);
                    let top = (cam_y + radius).max(ground);
                    if bottom == top {
                        continue;
                    }
                    (bottom, top)
                }
                None => (cam_y - radius, cam_y + radius),
            };
            let y0 = bottom as f32;
            let y1 = top as f32;

            // `f3 = distance(centre, caméra) / l` : atténuation du bord.
            let rx = wx - camera[0];
            let rz = wz - camera[2];
            let dist = (rx * rx + rz * rz).sqrt();
            let f3 = dist / radius as f32;

            let mut rng = LegacyRandomSource::new(column_seed(x, z));
            let (extra, alpha) = match precip {
                Precipitation::Rain => {
                    let rand = next_float(&mut rng);
                    let a = ((1.0 - f3 * f3) * 0.5 + 0.5) * rain_level;
                    ([rand, 0.0, 0.0, 0.0], a)
                }
                Precipitation::Snow => {
                    let mut gaussian = Gaussian::new();
                    let r1 = rng.next_double() as f32;
                    let g1 = gaussian.next_gaussian(&mut rng) as f32;
                    let r2 = rng.next_double() as f32;
                    let g2 = gaussian.next_gaussian(&mut rng) as f32;
                    let a = ((1.0 - f3 * f3) * 0.3 + 0.5) * rain_level;
                    ([r1, g1, r2, g2], a)
                }
                Precipitation::None => unreachable!(),
            };
            // Vanilla écrit la couleur dans un COLOR UBYTE normalisé : les
            // alphas négatifs des coins (f3 > 1) sont donc ramenés à 0.
            let alpha = alpha.clamp(0.0, 1.0);
            let hash = column_hash(x, z) as f32;
            // `getLightColor(level, pos.set(x, l2, z))` avec
            // `l2 = max(sol, floor(camY))`, puis `.color(1, 1, 1, alpha)` et
            // `.uv2(light)` (échantillonnage de la LightTexture par le shader).
            let light_y = ground.map_or(cam_y, |g| g.max(cam_y));
            let packed = light_at(x, light_y, z);
            let mut block = (packed & 15) as f32;
            let mut sky = (packed >> 4) as f32;
            if precip == Precipitation::Snow {
                // `(niveau·3 + 240)/4` : `niveau·16` → niveaux de lightmap.
                block = block * 0.75 + 3.75;
                sky = sky * 0.75 + 3.75;
            }
            let color = [1.0, 1.0, 1.0, alpha];
            let light = [block, sky];

            // Quad Vanilla : (x0,y1,z0), (x1,y1,z1), (x1,y0,z1), (x0,y0,z0).
            // Les deux sommets du haut portent `j2·0.25` (bas) et ceux du bas
            // `k2·0.25` (haut) : la texture est volontairement croisée.
            let corners = [
                [wx - d0, y1, wz - d1],
                [wx + d0, y1, wz + d1],
                [wx + d0, y0, wz + d1],
                [wx - d0, y0, wz - d1],
            ];
            let (verts, indices) = if precip == Precipitation::Rain {
                (&mut *rain_verts, &mut *rain_indices)
            } else {
                (&mut *snow_verts, &mut *snow_indices)
            };
            let base = verts.len() as u32;
            for (i, corner) in corners.iter().enumerate() {
                let uv_v = if i < 2 {
                    bottom as f32 * 0.25
                } else {
                    top as f32 * 0.25
                };
                verts.push(WeatherVertex {
                    position: *corner,
                    uv: [i as f32 % 2.0, hash],
                    uv_v,
                    extra,
                    color,
                    light,
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }

    let rain_columns = (rain_indices.len() / 6) as u32;
    let snow_columns = (snow_indices.len() / 6) as u32;
    (rain_columns, snow_columns)
}

/// Variante historique allouante : assemble pluie puis neige dans deux `Vec`
/// combinés (indices de neige décalés du nombre de sommets de pluie).
pub fn build_columns_with_light(
    camera: [f32; 3],
    rain_level: f32,
    radius: i32,
    precip_at: &mut dyn FnMut(i32, i32) -> Precipitation,
    height_at: &mut dyn FnMut(i32, i32) -> Option<i32>,
    light_at: &mut dyn FnMut(i32, i32, i32) -> u8,
) -> (Vec<WeatherVertex>, Vec<u32>, u32, u32) {
    let mut scratch = WeatherScratch::default();
    let (rain_columns, snow_columns) = build_columns_with_light_into(
        camera,
        rain_level,
        radius,
        precip_at,
        height_at,
        light_at,
        &mut scratch,
    );
    let WeatherScratch {
        mut rain_verts,
        snow_verts,
        mut rain_indices,
        snow_indices,
    } = scratch;
    let offset = rain_verts.len() as u32;
    rain_verts.extend(snow_verts);
    rain_indices.extend(snow_indices.iter().map(|i| i + offset));
    (rain_verts, rain_indices, rain_columns, snow_columns)
}

/// Type de particule créée au point d'impact (`LevelRenderer.tickRain`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SplashKind {
    /// `ParticleTypes.RAIN` (`WaterDropParticle`).
    Rain,
    /// `ParticleTypes.SMOKE` sur lave / magma / feu de camp allumé.
    Smoke,
}

/// Éclaboussure à créer : type + position monde exacte.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RainSplash {
    pub kind: SplashKind,
    pub position: [f32; 3],
}

/// Ce que `tickRain` lit dans le bloc sous la goutte.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SplashSurface {
    /// `max(collisionShape.max(Y, d0, d1), fluidHeight)`.
    pub height: f32,
    /// `lava || magma || lit campfire` → `ParticleTypes.SMOKE`.
    pub smoke: bool,
}

/// `LevelRenderer.tickRain` (1.20.1), variante pure.
///
/// - `ticks` : `LevelRenderer.ticks` (compteur de rendu) ;
/// - `camera` : position de la caméra (yeux) ;
/// - `rain_level` : `getRainLevel(1.0F)` ;
/// - `height_at(x, z)` : `getHeightmapPos(MOTION_BLOCKING)` → premier y d'air
///   (coordonnée monde) ;
/// - `precip_at(x, y, z)` : `Biome.getPrecipitationAt` au sommet ;
/// - `surface_at(x, y, z, d0, d1)` : forme/fluide du bloc `pos.below()`.
///
/// `nextInt(21) - 10` consomme deux tirages par itération ; `nextDouble` deux
/// de plus uniquement pour une colonne de pluie (après le test `MINIMAL`).
pub fn tick_rain_samples(
    ticks: i32,
    camera: [f32; 3],
    rain_level: f32,
    fancy: bool,
    decreased: bool,
    minimal: bool,
    height_at: &mut dyn FnMut(i32, i32) -> Option<i32>,
    precip_at: &mut dyn FnMut(i32, i32, i32) -> Precipitation,
    surface_at: &mut dyn FnMut(i32, i32, i32, f32, f32) -> SplashSurface,
) -> Vec<RainSplash> {
    tick_rain_inner(
        None,
        ticks,
        camera,
        rain_level,
        fancy,
        decreased,
        minimal,
        height_at,
        precip_at,
        Some(surface_at),
    )
    .splashes
}

/// `LevelRenderer.tickRain` complet (particules + son), sans `World`.
///
/// `sound_state` = `LevelRenderer.rainSoundTime` ; renvoie le `weather.rain` /
/// `.above` éventuel. Le `RandomSource` est créé avec
/// `RandomSource.create((long)ticks * 312987231L)` à chaque appel, comme
/// Java (`LevelRenderer.java:391`).
#[allow(clippy::too_many_arguments)]
fn tick_rain_inner(
    sound_state: Option<&mut RainSoundState>,
    ticks: i32,
    camera: [f32; 3],
    rain_level: f32,
    fancy: bool,
    decreased: bool,
    minimal: bool,
    height_at: &mut dyn FnMut(i32, i32) -> Option<i32>,
    precip_at: &mut dyn FnMut(i32, i32, i32) -> Precipitation,
    mut surface_at: Option<&mut dyn FnMut(i32, i32, i32, f32, f32) -> SplashSurface>,
) -> RainTick {
    // `f = getRainLevel(1.0F) / (useFancyGraphics() ? 1 : 2)`.
    let f = rain_level / if fancy { 1.0 } else { 2.0 };
    if f <= 0.0 {
        return RainTick::default();
    }
    let mut rng = LegacyRandomSource::new((ticks as i64).wrapping_mul(312_987_231));
    let bx = camera[0].floor() as i32;
    let by = camera[1].floor() as i32;
    let bz = camera[2].floor() as i32;
    // `i = (int)(100.0F * f * f) / (DECREASED ? 2 : 1)`.
    let mut count = (100.0 * f * f) as i32;
    if decreased {
        count /= 2;
    }
    let mut splashes = Vec::new();
    let mut blockpos1: Option<[i32; 3]> = None;
    for _ in 0..count {
        let k = rng.next_int_bounded(21) - 10;
        let l = rng.next_int_bounded(21) - 10;
        let Some(top) = height_at(bx + k, bz + l) else {
            continue;
        };
        // `pos.y > minBuildHeight && pos.y <= camY+10 && pos.y >= camY-10`.
        if top <= 0 || top > by + 10 || top < by - 10 {
            continue;
        }
        if precip_at(bx + k, top, bz + l) != Precipitation::Rain {
            continue;
        }
        // `blockpos1 = blockpos2.below()` (dernier bloc non-air).
        let below = top - 1;
        blockpos1 = Some([bx + k, below, bz + l]);
        if minimal {
            break;
        }
        let d0 = rng.next_double() as f32;
        let d1 = rng.next_double() as f32;
        if let Some(surface_at) = surface_at.as_deref_mut() {
            let surface = surface_at(bx + k, below, bz + l, d0, d1);
            let kind = if surface.smoke {
                SplashKind::Smoke
            } else {
                SplashKind::Rain
            };
            splashes.push(RainSplash {
                kind,
                // `(double)blockpos1.getX() + d0`, `+ max(shape, fluid)`, `+ d1`.
                position: [
                    (bx + k) as f32 + d0,
                    below as f32 + surface.height,
                    (bz + l) as f32 + d1,
                ],
            });
        }
    }
    // `if (blockpos1 != null && randomsource.nextInt(3) < this.rainSoundTime++)`.
    let mut sound = None;
    if let Some(state) = sound_state {
        if let Some(pos) = blockpos1 {
            let roll = rng.next_int_bounded(3);
            if state.next_tick_trigger(roll) {
                // `blockpos1.getY() > camY + 1 && heightmap(camPos).getY() >
                // floor(camY)`.
                let above = pos[1] > by + 1 && height_at(bx, bz).is_some_and(|h| h > by);
                sound = Some(RainSoundPlay {
                    kind: if above {
                        RainSoundKind::RainAbove
                    } else {
                        RainSoundKind::Rain
                    },
                    pos,
                });
            }
        }
    }
    RainTick { splashes, sound }
}

/// `tick_rain_inner` limité au son (délégation de `audio::ambient::tick_rain_sound`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn tick_rain_sound_core(
    state: &mut RainSoundState,
    ticks: i32,
    camera: [f32; 3],
    rain_level: f32,
    fancy: bool,
    decreased: bool,
    minimal: bool,
    height_at: &mut dyn FnMut(i32, i32) -> Option<i32>,
    precip_at: &mut dyn FnMut(i32, i32, i32) -> Precipitation,
) -> Option<RainSoundPlay> {
    tick_rain_inner(
        Some(state),
        ticks,
        camera,
        rain_level,
        fancy,
        decreased,
        minimal,
        height_at,
        precip_at,
        None,
    )
    .sound
}

/// `getHeightmapPos(MOTION_BLOCKING)` sur le `World` chargé : premier y d'air
/// au-dessus du bloc solide/fluide le plus haut (coordonnée locale moteur).
///
/// Équivalent de `world::block::environment::ice_and_snow_tick` : seuls les
/// blocs avec boîte de collision ou les fluides bloquent (`MOTION_BLOCKING`).
pub fn motion_blocking_height(world: &World, x: i32, z: i32) -> Option<i32> {
    use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Z};
    let cx = x.div_euclid(CHUNK_SIZE_X as i32);
    let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
    let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    let chunk_arc = world.get_chunk(cx, cz)?;
    let chunk = chunk_arc.lock().ok()?;
    // `Heightmap.Types.MOTION_BLOCKING` : seuls les blocs avec boîte de
    // collision (par état, table dense) ou les fluides bloquent. Le parcours
    // saute les sections 16³ vides au-dessus du relief au lieu de balayer
    // ~300 blocs d'air par échantillon de pluie.
    let top = chunk.highest_state_y_where(lx, lz, |state| {
        state != 0
            && (!crate::physics::collision::block_collision_boxes_for_state(state).is_empty()
                || crate::world::fluid::fluid_of_state(state).is_some())
    });
    Some(top.map_or(0, |y| y as i32 + 1))
}

/// `VoxelShape.max(Axis.Y, d0, d1)` + hauteur de fluide du bloc sous la goutte,
/// et détection des blocs qui produisent de la fumée (`tickRain`).
///
/// La forme est celle de **l'état** (`collision_boxes_for_state`) : dalles,
/// escaliers et tapis utilisent leur hauteur réelle ; la hauteur de fluide
/// est exacte (`FluidState.getHeight`).
fn splash_smoke_raw(state: u16) -> bool {
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    name.contains("magma")
        || (name.contains("campfire")
            && crate::world::block::property(state, "lit") == Some("true"))
}

/// Table dense `état → fumée de pluie` (magma ou feu de camp allumé),
/// construite une fois : `splash_surface` est appelé pour chaque goutte de
/// pluie et relisait sinon `block_name` + `contains` + `property` à chaque
/// impact.
static STATE_RAIN_SMOKE: OnceLock<Box<[u8]>> = OnceLock::new();

#[inline]
fn state_rain_smoke(state: u16) -> bool {
    if let Some(table) = STATE_RAIN_SMOKE.get() {
        if let Some(&v) = table.get(state as usize) {
            return v != 0;
        }
    }
    let count = crate::world::block::state_count();
    if count > 0 && crate::world::block::is_installed() {
        let table = STATE_RAIN_SMOKE.get_or_init(|| {
            (0..count)
                .map(|s| u8::from(splash_smoke_raw(s as u16)))
                .collect()
        });
        if let Some(&v) = table.get(state as usize) {
            return v != 0;
        }
    }
    splash_smoke_raw(state)
}

fn splash_surface(world: &World, x: i32, y: i32, z: i32, d0: f32, d1: f32) -> SplashSurface {
    let state = world.get_state_world(x, y, z);
    let mut height = 0.0f32;
    for b in crate::physics::collision::block_collision_boxes_for_state(state) {
        // Boîte relative `[minx,miny,minz,maxx,maxy,maxz]`.
        if d0 >= b[0] && d0 <= b[3] && d1 >= b[2] && d1 <= b[5] {
            height = height.max(b[4]);
        }
    }
    let mut smoke = false;
    if let Some(kind) = crate::world::fluid::fluid_of_state(state) {
        height = height.max(crate::world::fluid::fluid_own_height_or_waterlogged(state));
        if kind == crate::world::fluid::FluidKind::Lava {
            smoke = true;
        }
    }
    // `blockstate.is(Blocks.MAGMA_BLOCK) || CampfireBlock.isLitCampfire(blockstate)`.
    if state_rain_smoke(state) {
        smoke = true;
    }
    SplashSurface { height, smoke }
}

/// Résultat d'un tick de `LevelRenderer.tickRain` : particules au sol et son
/// de pluie éventuel (`weather.rain` / `weather.rain.above`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RainTick {
    pub splashes: Vec<RainSplash>,
    pub sound: Option<RainSoundPlay>,
}

/// `LevelRenderer.tickRain` sur le `World` : câble hauteur, biome (worldgen de
/// la graine) et surface/fluide, et met à jour `rainSoundTime` (`state`).
/// `app/frame.rs` pousse les particules dans le `ParticleSystem` et transmet
/// le son à `AudioEngine::play_rain_sound` (catégorie `WEATHER`).
pub fn tick_rain_world_full(
    world: &World,
    state: &mut RainSoundState,
    ticks: i32,
    camera: [f32; 3],
    rain_level: f32,
    fancy: bool,
    decreased: bool,
    minimal: bool,
) -> RainTick {
    let seed = world.generator.seed();
    let mut heights = |x: i32, z: i32| motion_blocking_height(world, x, z);
    let mut precip = |x: i32, y: i32, z: i32| {
        crate::world::gen::worldgen_biome_at_fiddled(seed, x, y, z)
            .and_then(crate::world::gen::biome::biome)
            .map_or(Precipitation::None, |b| {
                precipitation(b.has_precipitation, b.cold_enough_to_snow(x, y, z))
            })
    };
    let mut surface = |x: i32, y: i32, z: i32, d0: f32, d1: f32| {
        splash_surface(world, x, y, z, d0, d1)
    };
    tick_rain_inner(
        Some(state),
        ticks,
        camera,
        rain_level,
        fancy,
        decreased,
        minimal,
        &mut heights,
        &mut precip,
        Some(&mut surface),
    )
}

/// Variante historique de [`tick_rain_world_full`] sans état de son : renvoie
/// uniquement les éclaboussures (les tirages RNG jusqu'à la boucle de
/// particules sont identiques).
pub fn tick_rain_world(
    world: &World,
    ticks: i32,
    camera: [f32; 3],
    rain_level: f32,
    fancy: bool,
    decreased: bool,
    minimal: bool,
) -> Vec<RainSplash> {
    let mut unused = RainSoundState::new();
    tick_rain_world_full(
        world,
        &mut unused,
        ticks,
        camera,
        rain_level,
        fancy,
        decreased,
        minimal,
    )
    .splashes
}

/// Tables `(x, z) → précipitation/hauteur` des colonnes de météo : clés de
/// position consultées par chaque colonne et à chaque reconstruction après un
/// déplacement de 2 blocs ; `ChunkHasher` remplace le SipHash par défaut.
type WeatherCacheMap<V> = HashMap<(i32, i32), V, BuildHasherDefault<ChunkHasher>>;

/// Uniforms de la météo (112 octets).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct WeatherUniforms {
    mvp: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color: [f32; 4],
    fog_start: f32,
    fog_end: f32,
    weather_time: f32,
    kind: u32,
}

/// Ressources et état de la pluie/neige.
pub struct WeatherRenderer {
    pipeline: wgpu::RenderPipeline,
    rain_bind_group: wgpu::BindGroup,
    snow_bind_group: wgpu::BindGroup,
    rain_ubo: wgpu::Buffer,
    snow_ubo: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    index_buffer: wgpu::Buffer,
    index_capacity: usize,
    rain_range: (u32, u32),
    snow_range: (u32, u32),
    weather: u8,
    world_seed: Option<i64>,
    built_at: Option<(i32, i32, i32)>,
    built_weather: u8,
    /// `rain_level` utilisé pour cuire l'alpha des colonnes ; un changement
    /// notable force une reconstruction (Vanilla recalcule l'alpha chaque frame).
    built_rain_level: f32,
    /// Rayon utilisé pour la dernière reconstruction (`useFancyGraphics`).
    built_radius: i32,
    /// Dernier compteur d'éditions du monde utilisé pour reconstruire les
    /// colonnes (`World::edit_revision_value`).
    built_edit_revision: u64,
    precip_cache: WeatherCacheMap<Precipitation>,
    /// Sommets de colonne (`MOTION_BLOCKING`, y local) par (x, z), dérivés du
    /// worldgen de la graine (même cache que les précipitations).
    height_cache: WeatherCacheMap<i32>,
    /// Tampons réutilisés d'une reconstruction à l'autre (aucune allocation
    /// de géométrie/lumière par déplacement de 2 blocs).
    scratch: WeatherScratch,
    light_positions_scratch: Vec<(i32, i32, i32)>,
    light_values_scratch: Vec<u8>,
    light_grid_scratch: Vec<u8>,
    texture_rain: wgpu::TextureView,
    texture_snow: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

impl WeatherRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets_root: &std::path::Path,
        lightmap_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Weather Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("weather.wgsl").into()),
        });

        let load = |name: &str| -> wgpu::Texture {
            let path = assets_root.join(format!("minecraft/textures/environment/{}", name));
            let (image, width, height) = match image::open(&path) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    (rgba, w, h)
                }
                Err(err) => {
                    crate::vlog!(
                        "[MÉTÉO] {} introuvable ou illisible ({}) : texture de repli",
                        path.display(),
                        err
                    );
                    (
                        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255])),
                        1,
                        1,
                    )
                }
            };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&format!("Weather Texture {}", name)),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                image.as_raw(),
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            texture
        };
        let rain_texture = load("rain.png");
        let snow_texture = load("snow.png");
        let texture_rain = rain_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let texture_snow = snow_texture.create_view(&wgpu::TextureViewDescriptor::default());

        // Répétition : `v` suit la hauteur monde (`y · 0.25`) et déborde.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Weather Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Weather Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<WeatherUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Weather Pipeline Layout"),
            // Groupe 0 : texture pluie/neige + uniforms ; groupe 1 : lightmap.
            bind_group_layouts: &[&bind_group_layout, lightmap_layout],
            push_constant_ranges: &[],
        });

        let make_ubo = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<WeatherUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let rain_ubo = make_ubo("Weather Rain UBO");
        let snow_ubo = make_ubo("Weather Snow UBO");
        let make_bind_group = |label: &str, view: &wgpu::TextureView, ubo: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: ubo.as_entire_binding(),
                    },
                ],
            })
        };
        let rain_bind_group = make_bind_group("Weather Rain Bind Group", &texture_rain, &rain_ubo);
        let snow_bind_group = make_bind_group("Weather Snow Bind Group", &texture_snow, &snow_ubo);

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Weather Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[WeatherVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                // `RenderSystem.disableCull()` : les quads sont vus des deux côtés.
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `depthMask(useShaderTransparency())` = false en graphismes
                // normaux : la pluie ne masque jamais le terrain.
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Weather Vertex Buffer"),
            size: (RAIN_DIAMETER as usize
                * RAIN_DIAMETER as usize
                * 4
                * std::mem::size_of::<WeatherVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Weather Index Buffer"),
            size: (RAIN_DIAMETER as usize * RAIN_DIAMETER as usize * 6 * std::mem::size_of::<u32>())
                as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            rain_bind_group,
            snow_bind_group,
            rain_ubo,
            snow_ubo,
            vertex_buffer,
            vertex_capacity: RAIN_DIAMETER as usize * RAIN_DIAMETER as usize * 4,
            index_buffer,
            index_capacity: RAIN_DIAMETER as usize * RAIN_DIAMETER as usize * 6,
            rain_range: (0, 0),
            snow_range: (0, 0),
            weather: WEATHER_CLEAR,
            world_seed: None,
            built_at: None,
            built_weather: WEATHER_CLEAR,
            built_rain_level: 0.0,
            built_radius: RAIN_RADIUS,
            built_edit_revision: 0,
            precip_cache: HashMap::default(),
            height_cache: HashMap::default(),
            scratch: WeatherScratch::default(),
            light_positions_scratch: Vec::new(),
            light_values_scratch: Vec::new(),
            light_grid_scratch: Vec::new(),
            texture_rain,
            texture_snow,
            sampler,
        }
    }

    /// Météo : 0 = clair, 1 = pluie, 2 = orage (invalide la géométrie).
    pub fn set_weather(&mut self, weather: u8) {
        let weather = weather.min(2);
        if weather != self.weather {
            self.weather = weather;
            self.built_at = None;
        }
    }

    /// Graine du monde (biomes → pluie ou neige).
    pub fn set_world_seed(&mut self, seed: i64) {
        if self.world_seed != Some(seed) {
            self.world_seed = Some(seed);
            self.precip_cache.clear();
            self.height_cache.clear();
            self.built_at = None;
            self.built_edit_revision = 0;
        }
    }

    /// Nombre de colonnes actuellement générées (diagnostic).
    pub fn column_count(&self) -> (u32, u32) {
        (self.rain_range.1 / 6, self.snow_range.1 / 6)
    }

    /// Prépare la frame : reconstruit les colonnes si la caméra a bougé de
    /// 2 blocs (ou si la météo/graine a changé), puis met à jour les uniforms.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mvp: &[[f32; 4]; 4],
        camera: [f32; 3],
        rain_level: f32,
        fog_color: [f32; 3],
        fog_start: f32,
        fog_end: f32,
        animation_time: f32,
    ) {
        // `renderSnowAndRain` : `if (!(f <= 0.0F))` sur `getRainLevel(partial)`
        // (la pluie continue de tomber pendant la décroissance du niveau).
        if rain_level <= 0.0 {
            self.rain_range = (0, 0);
            self.snow_range = (0, 0);
            return;
        }

        let pos = (camera[0] as i32, camera[1] as i32, camera[2] as i32);
        let radius = rain_radius(crate::world::mesher::fancy_graphics());
        // Verrou unique du monde pour la hauteur/lumière et le compteur
        // d'éditions de cette reconstruction (lecture seule : aucun verrou
        // de chunk imbriqué hors `World::get_chunk`).
        let bound = bound_world();
        let world_guard = bound.as_ref().and_then(|w| w.lock().ok());
        let edit_revision = world_guard
            .as_ref()
            .map(|w| w.edit_revision_value())
            .unwrap_or(0);
        let edits_stale = if edit_revision < self.built_edit_revision {
            true
        } else if edit_revision == self.built_edit_revision {
            false
        } else {
            world_guard.as_ref().is_none_or(|w| {
                edits_affect_rain_columns(w, self.built_edit_revision, camera, radius)
            })
        };
        let stale = match self.built_at {
            Some(prev) => {
                self.built_weather != self.weather
                    || self.built_radius != radius
                    || edits_stale
                    || (rain_level - self.built_rain_level).abs() > 0.01
                    || (pos.0 - prev.0).abs() >= 2
                    || (pos.2 - prev.2).abs() >= 2
                    || (pos.1 - prev.1).abs() >= 8
            }
            None => true,
        };
        if !stale {
            // Les éditions hors zone sont ignorées pour la géométrie mais la
            // révision est quand même acquittée : seules les suivantes seront
            // comparées.
            self.built_edit_revision = edit_revision;
        }

        if stale {
            if self.precip_cache.len() > 4096 {
                self.precip_cache.clear();
            }
            if self.height_cache.len() > 4096 {
                self.height_cache.clear();
            }
            let y = camera[1] as i32;
            let mut cache = std::mem::take(&mut self.precip_cache);
            let mut heights = std::mem::take(&mut self.height_cache);
            let seed = self.world_seed;
            let mut lookup = |x: i32, z: i32| -> Precipitation {
                if let Some(&p) = cache.get(&(x, z)) {
                    return p;
                }
                let p = match seed {
                    Some(seed) => {
                        let biome = crate::world::gen::worldgen_biome_at_fiddled(seed, x, y, z)
                            .and_then(crate::world::gen::biome::biome);
                        match biome {
                            Some(b) => {
                                precipitation(b.has_precipitation, b.cold_enough_to_snow(x, y, z))
                            }
                            None => Precipitation::Rain,
                        }
                    }
                    None => Precipitation::Rain,
                };
                cache.insert((x, z), p);
                p
            };
            // Sommet de colonne `MOTION_BLOCKING` : d'abord la heightmap du
            // chunk chargé (blocs posés/détruits immédiatement visibles, comme
            // `level.getHeight(MOTION_BLOCKING, x, z)`), sinon le terrain généré
            // (`base_height_of`, convention moteur 0-based comme les chunks).
            // `None` → repli caméra.
            let mut height_lookup = |x: i32, z: i32| -> Option<i32> {
                if let Some(world) = world_guard.as_ref() {
                    if let Some(h) = motion_blocking_height(world, x, z) {
                        return Some(h);
                    }
                }
                if let Some(&h) = heights.get(&(x, z)) {
                    return Some(h);
                }
                let h = seed.and_then(|seed| {
                    crate::world::gen::with_world_gen_dim(
                        seed,
                        crate::world::gen::dimension::Dimension::Overworld,
                        |g| {
                            // `base_height_of` renvoie le premier y d'air au-dessus
                            // du terrain, en y Vanilla ; les chunks moteur sont
                            // indexés à partir de `min_y` (0-based).
                            g.base_height_of(
                                x,
                                z,
                                crate::world::gen::chunk_gen::HeightmapKind::MotionBlocking,
                            ) - g.settings.min_y
                        },
                    )
                });
                if let Some(h) = h {
                    heights.insert((x, z), h);
                }
                h
            };
            // Éclairage groupé des colonnes (`LevelRenderer.renderSnowAndRain`
            // échantillonne `getLightColor` une fois par colonne) : toutes les
            // positions sont connues avant la construction puis lues en un seul
            // lot par chunk (`World::get_light_world_batch_into`) au lieu d'un
            // verrou de chunk par colonne.
            let side = (2 * radius + 1).max(0) as usize;
            let mut light_positions = std::mem::take(&mut self.light_positions_scratch);
            light_positions.clear();
            light_positions.reserve(side * side);
            let cx = camera[0].floor() as i32;
            let cz = camera[2].floor() as i32;
            let cam_y = camera[1].floor() as i32;
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    let x = cx + dx;
                    let z = cz + dz;
                    if lookup(x, z) == Precipitation::None {
                        continue;
                    }
                    let ground = height_lookup(x, z);
                    let light_y = ground.map_or(cam_y, |g| g.max(cam_y));
                    light_positions.push((x, light_y, z));
                }
            }
            let mut light_values = std::mem::take(&mut self.light_values_scratch);
            light_values.clear();
            if let Some(world) = world_guard.as_ref() {
                world.get_light_world_batch_into(&light_positions, &mut light_values);
            }
            if light_values.len() < light_positions.len() {
                light_values.resize(
                    light_positions.len(),
                    crate::world::chunk::light::FULL_SKY,
                );
            }
            // Grille plate `(2r+1)²` des lumières par colonne (remplace le
            // `HashMap<(x, z), u8>` alloué à chaque reconstruction).
            let mut light_grid = std::mem::take(&mut self.light_grid_scratch);
            light_grid.clear();
            light_grid.resize(side * side, crate::world::chunk::light::FULL_SKY);
            for (&(x, _, z), &light) in
                light_positions.iter().zip(light_values.iter())
            {
                let gx = x - cx + radius;
                let gz = z - cz + radius;
                if gx >= 0 && gz >= 0 {
                    let (ux, uz) = (gx as usize, gz as usize);
                    if ux < side && uz < side {
                        light_grid[uz * side + ux] = light;
                    }
                }
            }
            let mut light_lookup = |x: i32, _y: i32, z: i32| -> u8 {
                let gx = x - cx + radius;
                let gz = z - cz + radius;
                if gx >= 0 && gz >= 0 {
                    let (ux, uz) = (gx as usize, gz as usize);
                    if ux < side && uz < side {
                        return light_grid[uz * side + ux];
                    }
                }
                crate::world::chunk::light::FULL_SKY
            };
            let mut scratch = std::mem::take(&mut self.scratch);
            let (rain_columns, snow_columns) = build_columns_with_light_into(
                camera,
                rain_level,
                radius,
                &mut lookup,
                &mut height_lookup,
                &mut light_lookup,
                &mut scratch,
            );
            self.precip_cache = cache;
            self.height_cache = heights;
            self.built_at = Some(pos);
            self.built_weather = self.weather;
            self.built_rain_level = rain_level;
            self.built_radius = radius;
            self.built_edit_revision = edit_revision;

            let total_verts = scratch.rain_verts.len() + scratch.snow_verts.len();
            let total_indices = scratch.rain_indices.len() + scratch.snow_indices.len();
            if total_verts > self.vertex_capacity {
                self.vertex_capacity = total_verts.next_power_of_two();
                self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Weather Vertex Buffer (grown)"),
                    size: (self.vertex_capacity * std::mem::size_of::<WeatherVertex>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            if total_indices > self.index_capacity {
                self.index_capacity = total_indices.next_power_of_two();
                self.index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Weather Index Buffer (grown)"),
                    size: (self.index_capacity * std::mem::size_of::<u32>()) as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            let vertex_stride = std::mem::size_of::<WeatherVertex>() as u64;
            let index_stride = std::mem::size_of::<u32>() as u64;
            let rain_vertex_len = scratch.rain_verts.len() as u64;
            if !scratch.rain_verts.is_empty() {
                queue.write_buffer(
                    &self.vertex_buffer,
                    0,
                    bytemuck::cast_slice(&scratch.rain_verts),
                );
            }
            if !scratch.snow_verts.is_empty() {
                queue.write_buffer(
                    &self.vertex_buffer,
                    rain_vertex_len * vertex_stride,
                    bytemuck::cast_slice(&scratch.snow_verts),
                );
            }
            if !scratch.snow_indices.is_empty() {
                let offset = scratch.rain_verts.len() as u32;
                for index in scratch.snow_indices.iter_mut() {
                    *index += offset;
                }
            }
            if !scratch.rain_indices.is_empty() {
                queue.write_buffer(
                    &self.index_buffer,
                    0,
                    bytemuck::cast_slice(&scratch.rain_indices),
                );
            }
            if !scratch.snow_indices.is_empty() {
                queue.write_buffer(
                    &self.index_buffer,
                    scratch.rain_indices.len() as u64 * index_stride,
                    bytemuck::cast_slice(&scratch.snow_indices),
                );
            }
            self.rain_range = (0, rain_columns * 6);
            self.snow_range = (rain_columns * 6, snow_columns * 6);
            self.scratch = scratch;
            self.light_positions_scratch = light_positions;
            self.light_values_scratch = light_values;
            self.light_grid_scratch = light_grid;
        }

        // `weather_time` : ticks Vanilla (20 par seconde) + partie fractionnaire.
        let time = animation_time * 20.0;
        let base = WeatherUniforms {
            mvp: *mvp,
            camera_pos: [camera[0], camera[1], camera[2], 0.0],
            fog_color: [fog_color[0], fog_color[1], fog_color[2], 1.0],
            fog_start,
            fog_end,
            weather_time: time,
            kind: 0,
        };
        queue.write_buffer(&self.rain_ubo, 0, bytemuck::bytes_of(&base));
        let snow = WeatherUniforms { kind: 1, ..base };
        queue.write_buffer(&self.snow_ubo, 0, bytemuck::bytes_of(&snow));
    }

    /// Dessine la pluie puis la neige (après le terrain et les nuages).
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.rain_range.1 == 0 && self.snow_range.1 == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        if self.rain_range.1 > 0 {
            pass.set_bind_group(0, &self.rain_bind_group, &[]);
            pass.draw_indexed(
                self.rain_range.0..self.rain_range.0 + self.rain_range.1,
                0,
                0..1,
            );
        }
        if self.snow_range.1 > 0 {
            pass.set_bind_group(0, &self.snow_bind_group, &[]);
            pass.draw_indexed(
                self.snow_range.0..self.snow_range.0 + self.snow_range.1,
                0,
                0..1,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Biome.getPrecipitationAt` : pas de précipitation sans précipitation,
    /// neige si froid (< 0.15), pluie sinon.
    #[test]
    fn rayon_pluie_suit_fancy_graphics() {
        assert_eq!(rain_radius(true), 10);
        assert_eq!(rain_radius(false), 5);
        let camera = [0.5, 70.0, 0.5];
        let (v_fast, _, _, _) = build_columns_with_height_radius(
            camera,
            1.0,
            rain_radius(false),
            &mut |_, _| Precipitation::Rain,
            &mut |_, _| None,
        );
        let (v_fancy, _, _, _) = build_columns_with_height_radius(
            camera,
            1.0,
            rain_radius(true),
            &mut |_, _| Precipitation::Rain,
            &mut |_, _| None,
        );
        assert_eq!(v_fast.len(), 11 * 11 * 4, "rayon 5 → 11×11 colonnes");
        assert_eq!(v_fancy.len(), 21 * 21 * 4, "rayon 10 → 21×21 colonnes");
    }

    #[test]
    fn precipitation_par_biome() {
        assert_eq!(precipitation(false, false), Precipitation::None);
        assert_eq!(precipitation(false, true), Precipitation::None);
        assert_eq!(precipitation(true, true), Precipitation::Snow);
        assert_eq!(precipitation(true, false), Precipitation::Rain);
    }

    /// Nombre de colonnes : 0 par temps clair, 21×21 = 441 sous la pluie
    /// (toutes les colonnes ont des précipitations), et uniquement les colonnes
    /// humides sinon.
    #[test]
    fn nombre_de_colonnes_de_pluie() {
        let camera = [0.5, 70.0, 0.5];
        let (vides, idx, rain, snow) = build_columns(camera, 0.0, &mut |_, _| Precipitation::None);
        assert!(vides.is_empty() && idx.is_empty());
        assert_eq!((rain, snow), (0, 0));

        let (verts, indices, rain, snow) =
            build_columns(camera, 1.0, &mut |_, _| Precipitation::Rain);
        assert_eq!(rain, (RAIN_DIAMETER * RAIN_DIAMETER) as u32);
        assert_eq!(snow, 0);
        assert_eq!(verts.len(), rain as usize * 4);
        assert_eq!(indices.len(), rain as usize * 6);
        // Deux colonnes voisines ont des aléas différents (graine par colonne).
        assert_ne!(verts[0].extra, verts[4].extra);

        // Un biome sec au centre : seules les colonnes humides sont générées.
        let (verts, _, rain, snow) = build_columns(camera, 1.0, &mut |x, z| {
            if x == 0 && z == 0 {
                Precipitation::None
            } else if z > 0 {
                Precipitation::Snow
            } else {
                Precipitation::Rain
            }
        });
        assert_eq!(rain + snow, (RAIN_DIAMETER * RAIN_DIAMETER - 1) as u32);
        assert!(snow > 0 && rain > 0);
        // Les quads de pluie précèdent ceux de neige.
        assert!(verts.len() > 4);
    }

    /// L'intensité de l'orage est portée par le niveau de pluie : alpha nul à
    /// 0, alpha > 0 sous la pluie, et colonnes de neige plus opaques à faible
    /// distance (0.3 + 0.5 = 0.8 contre 0.5 + 0.5 = 1.0 au centre).
    #[test]
    fn intensite_de_l_orage() {
        let camera = [0.5, 70.0, 0.5];
        let (verts, _, _, _) = build_columns(camera, 1.0, &mut |_, _| Precipitation::Rain);
        // La colonne du centre (0.5, 0.5) a l'alpha maximal 1.0.
        let center = verts
            .iter()
            .filter(|v| (v.position[0] - 0.5).abs() < 0.5 && (v.position[2] - 0.5).abs() < 0.5)
            .map(|v| v.color[3])
            .fold(0.0f32, f32::max);
        assert!(center > 0.9, "alpha centre = {}", center);

        let (verts, _, _, _) = build_columns(camera, 0.5, &mut |_, _| Precipitation::Rain);
        let half = verts.iter().map(|v| v.color[3]).fold(0.0f32, f32::max);
        assert!(half > 0.4 && half < 0.6, "alpha pluie/2 = {}", half);

        let (snow, _, _, _) = build_columns(camera, 1.0, &mut |_, _| Precipitation::Snow);
        assert!(snow.iter().all(|v| v.color[3] >= 0.0 && v.color[3] <= 1.0));
    }

    /// Les quads de pluie font 1 bloc de large (taille de la table Vanilla),
    /// s'étendent sur 20 blocs de haut et leur UV vaut 0/1 en u.
    #[test]
    fn geometrie_des_colonnes() {
        let camera = [0.5, 70.0, 0.5];
        let (verts, _, _, _) = build_columns(camera, 1.0, &mut |_, _| Precipitation::Rain);
        let quad = &verts[0..4];
        let width = (quad[1].position[0] - quad[0].position[0]).abs();
        assert!(width > 0.5 && width <= 1.0, "largeur = {}", width);
        assert_eq!(quad[0].position[1], 80.0);
        assert_eq!(quad[2].position[1], 60.0);
        assert_eq!(quad[0].uv[0], 0.0);
        assert_eq!(quad[1].uv[0], 1.0);
        // UV croisés : sommets du haut = bas de colonne (60·0.25 = 15),
        // sommets du bas = haut de colonne (80·0.25 = 20).
        assert_eq!(quad[0].uv_v, 15.0);
        assert_eq!(quad[1].uv_v, 15.0);
        assert_eq!(quad[2].uv_v, 20.0);
        assert_eq!(quad[3].uv_v, 20.0);
        // Hash de défilement dans [0, 31].
        for v in &verts {
            assert!((0.0..=31.0).contains(&v.uv[1]));
        }
    }

    /// `renderSnowAndRain` : `j2 = max(camY-10, sol)`, `k2 = max(camY+10, sol)`,
    /// colonne ignorée si `j2 == k2`. Le repli sans heightmap reste
    /// `camY ± 10`.
    #[test]
    fn colonnes_ancrees_sur_la_heightmap() {
        let camera = [0.5, 70.0, 0.5];
        // x == 0 : sol 64 (entre 60 et 80) → bas 64, haut 80.
        // x == 1 : sol 55 (sous 60)             → bas 60, haut 80.
        // sinon  : sol 90 (au-dessus de 80)     → colonne dégénérée, ignorée.
        let mut height = |x: i32, _z: i32| -> Option<i32> {
            match x {
                0 => Some(64),
                1 => Some(55),
                _ => Some(90),
            }
        };
        let (verts, _, rain, _) =
            build_columns_with_height(camera, 1.0, &mut |_, _| Precipitation::Rain, &mut height);
        // 21 colonnes pour x=0 + 21 pour x=1.
        assert_eq!(rain, (RAIN_DIAMETER * 2) as u32);
        let mut seen = std::collections::HashSet::new();
        for quad in verts.chunks(4) {
            let top = quad.iter().map(|v| v.position[1]).fold(f32::MIN, f32::max);
            let bottom = quad.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
            assert!((top - 80.0).abs() < 0.01, "haut = {top}");
            assert!(
                (bottom - 64.0).abs() < 0.01 || (bottom - 60.0).abs() < 0.01,
                "bas = {bottom}"
            );
            assert!((top - bottom - 20.0).abs() < 0.01 || (top - bottom - 16.0).abs() < 0.01);
            seen.insert(bottom as i32);
        }
        assert!(seen.contains(&64) && seen.contains(&60));

        // Sans heightmap (repli), la colonne reste centrée sur la caméra.
        let (verts, _, _, _) = build_columns(camera, 1.0, &mut |_, _| Precipitation::Rain);
        let top = verts.iter().map(|v| v.position[1]).fold(f32::MIN, f32::max);
        assert!((top - 80.0).abs() < 0.01);
        let bottom = verts.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
        assert!((bottom - 60.0).abs() < 0.01);
    }

    /// Invalidation localisée : seules les éditions dans la boîte des colonnes
    /// de pluie marquent la géométrie périmée.
    #[test]
    fn editions_hors_zone_meteo_n_invalident_pas_les_colonnes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::chunk::{Chunk, BLOCK_AIR, BLOCK_STONE};
        use crate::world::block::default_state;
        use std::sync::{Arc, Mutex};
        let mut world = World::with_seed(42);
        for cx in -1..=1 {
            for cz in -1..=1 {
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
            }
        }
        let camera = [0.5_f32, 80.0, 0.5];
        let radius = RAIN_RADIUS;
        let built = world.edit_revision_value();
        // Édition dans le chunk voisin chargé (1, 1), hors boîte rayon 10
        // (x/z 16..31) → pas de rebuild.
        world.set_state_world(20, 70, 20, default_state(BLOCK_STONE));
        let rev_after_far = world.edit_revision_value();
        assert_eq!(rev_after_far, built + 1);
        assert!(!edits_affect_rain_columns(&world, built, camera, radius));
        // Édition dans la boîte (bord inclus) → rebuild.
        world.set_state_world(10, 70, -10, default_state(BLOCK_STONE));
        assert!(edits_affect_rain_columns(
            &world,
            rev_after_far,
            camera,
            radius
        ));
        // Une fois acquittée à la révision courante, plus de rebuild.
        let rev = world.edit_revision_value();
        assert!(!edits_affect_rain_columns(&world, rev, camera, radius));
        // Destruction dans la boîte → rebuild.
        world.set_state_world(10, 70, -10, BLOCK_AIR);
        assert!(edits_affect_rain_columns(&world, rev, camera, radius));
        // Débordement du journal borné : reconstruction conservatrice.
        let base = world.edit_revision_value();
        for i in 0..5000 {
            let x = 20 + (i % 8) as i32;
            let z = 20 + ((i / 8) % 8) as i32;
            let y = (i / 64) as i32;
            world.set_state_world(x, y, z, default_state(BLOCK_STONE));
        }
        assert!(world.edit_revision_value() >= base + 5000);
        assert!(edits_affect_rain_columns(&world, base, camera, radius));
    }

    /// La heightmap `MOTION_BLOCKING` lit le chunk chargé : poser un bloc
    /// au-dessus du sol déplace la hauteur de la colonne de pluie et
    /// incrémente `World::edit_revision_value` (invalidant la géométrie).
    #[test]
    fn hauteur_pluie_suit_le_monde_charge_et_ses_editions() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::chunk::{Chunk, BLOCK_AIR, BLOCK_STONE};
        use std::sync::{Arc, Mutex};
        let mut world = World::with_seed(42);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        assert_eq!(motion_blocking_height(&world, 3, 4), Some(0), "chunk vide");
        let r0 = world.edit_revision_value();
        world.set_state_world(
            3,
            70,
            4,
            crate::world::block::default_state(BLOCK_STONE),
        );
        assert_eq!(world.edit_revision_value(), r0 + 1);
        assert_eq!(
            motion_blocking_height(&world, 3, 4),
            Some(71),
            "premier air au-dessus du bloc posé"
        );
        // Un second bloc plus haut : la colonne monte encore.
        world.set_state_world(
            3,
            74,
            4,
            crate::world::block::default_state(BLOCK_STONE),
        );
        assert_eq!(motion_blocking_height(&world, 3, 4), Some(75));
        // Destruction : retour au premier air (0).
        world.set_state_world(3, 74, 4, BLOCK_AIR);
        world.set_state_world(3, 70, 4, BLOCK_AIR);
        assert_eq!(motion_blocking_height(&world, 3, 4), Some(0));
        assert_eq!(world.edit_revision_value(), r0 + 4);
        // Chunk non chargé : `None` → repli worldgen/caméra.
        assert_eq!(motion_blocking_height(&world, 400, 400), None);
    }

    /// L'éclaboussure de pluie lit la forme de l'état : une dalle basse a une
    /// hauteur de 0,5 (et non 1,0 comme le bloc plein), comme
    /// `VoxelShape.max(Axis.Y, d0, d1)` de `LevelRenderer.tickRain`.
    #[test]
    fn eclaboussure_hauteur_de_dalle_par_etat() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::chunk::Chunk;
        use std::sync::{Arc, Mutex};
        let mut world = World::with_seed(42);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let bottom = crate::world::block::state_with(
            crate::world::chunk::BLOCK_OAK_SLAB,
            &[("type", "bottom")],
        )
        .expect("dalle basse");
        world.set_state_world(3, 70, 4, bottom);
        let s = splash_surface(&world, 3, 70, 4, 0.5, 0.5);
        assert!((s.height - 0.5).abs() < 1e-5, "dalle basse : {}", s.height);
        assert!(!s.smoke);
        // Dalle supérieure (`type=top`) : la surface est à 1,0.
        let top = crate::world::block::state_with(
            crate::world::chunk::BLOCK_OAK_SLAB,
            &[("type", "top")],
        )
        .expect("dalle haute");
        world.set_state_world(3, 70, 4, top);
        let s = splash_surface(&world, 3, 70, 4, 0.5, 0.5);
        assert!((s.height - 1.0).abs() < 1e-5, "dalle haute : {}", s.height);
    }

    /// La table `rainSizeX/Z` est bien une rotation unitaire (norme 1) et
    /// n'utilise que des offsets -16..15.
    #[test]
    fn table_des_tailles_vanilla() {
        let (sx, sz) = rain_size_table();
        assert_eq!(sx.len(), 1024);
        let idx = (0 * 32 + 0) as usize; // offset (-16, -16)
        let n = (sx[idx] * sx[idx] + sz[idx] * sz[idx]).sqrt();
        assert!((n - 1.0).abs() < 1e-5, "norme = {}", n);
        // Centre (offset 0,0) : quad dégénéré (Vanilla diviserait par zéro).
        let center = (16 * 32 + 16) as usize;
        assert_eq!(sx[center], 0.0);
        assert_eq!(sz[center], 0.0);
    }

    /// Le hash par colonne reproduit `i3 & 31` (arithmétique i32 débordante).
    #[test]
    fn hash_de_colonne() {
        for x in [-10i32, -1, 0, 3, 7, 100] {
            for z in [-5i32, 0, 2, 42] {
                assert!(column_hash(x, z) < 32);
            }
        }
        // Valeur de référence calculée à la main pour (1, 1) :
        // 1·3121 + 45238971 + 418711 + 13761 = 45694564 → & 31 = 4.
        assert_eq!(column_hash(1, 1), 4);
    }

    /// `getLightColor` : plein ciel = 1.0, obscurité = 0.0, et la neige
    /// éclaircit les ombres (`(niveau·3 + 240)/4`, soit `0.75·niveau + 3.75`).
    #[test]
    fn eclairage_des_colonnes() {
        assert!((weather_light(pack_light(15, 0), false) - 1.0).abs() < 1e-6);
        assert_eq!(weather_light(pack_light(0, 0), false), 0.0);
        // Bloc éclairé (torche) sans ciel : visible.
        assert!(weather_light(pack_light(0, 14), false) > 0.5);
        // Neige dans le noir : minimum ~3.75/15 de lightmap → > 0.
        let snow_dark = weather_light(pack_light(0, 0), true);
        assert!(snow_dark > 0.0, "neige éclaircie = {snow_dark}");
        assert!(snow_dark < weather_light(pack_light(15, 0), true));
        // Plein ciel : la neige reste blanche (clamp à 1).
        assert!((weather_light(pack_light(15, 0), true) - 1.0).abs() < 1e-6);
    }

    /// La lumière est portée par le sommet (`light = [block, sky]` pour la
    /// `LightTexture`) et la couleur reste `(1, 1, 1, alpha)` comme Vanilla.
    #[test]
    fn lumiere_appliquee_aux_colonnes() {
        let camera = [0.5, 70.0, 0.5];
        let (sombres, _, _, _) = build_columns_with_light(
            camera,
            1.0,
            RAIN_RADIUS,
            &mut |_, _| Precipitation::Rain,
            &mut |_, _| Some(64),
            &mut |_, _, _| 0, // sky 0, block 0
        );
        assert!(sombres.iter().all(|v| v.light == [0.0, 0.0]));
        assert!(sombres.iter().all(|v| v.color[..3] == [1.0, 1.0, 1.0]));
        let (clair, _, _, _) = build_columns_with_light(
            camera,
            1.0,
            RAIN_RADIUS,
            &mut |_, _| Precipitation::Rain,
            &mut |_, _| Some(64),
            &mut |_, _, _| pack_light(15, 0),
        );
        // pack_light(ciel, bloc) → light = [bloc, ciel] = [0, 15].
        assert!(clair.iter().all(|v| v.light == [0.0, 15.0]));
        // Neige : `0.75·niveau + 3.75` sur chaque canal.
        let (neige, _, _, _) = build_columns_with_light(
            camera,
            1.0,
            RAIN_RADIUS,
            &mut |_, _| Precipitation::Snow,
            &mut |_, _| Some(64),
            &mut |_, _, _| pack_light(0, 0),
        );
        assert!(neige.iter().all(|v| v.light == [3.75, 3.75]));
        assert!(neige.iter().all(|v| v.color[..3] == [1.0, 1.0, 1.0]));
        // La lumière est lue à `l2 = max(sol, camY)` = 70, pas au sol 64.
        let mut lu_y = None;
        let _ = build_columns_with_light(
            camera,
            1.0,
            RAIN_RADIUS,
            &mut |_, _| Precipitation::Rain,
            &mut |_, _| Some(64),
            &mut |_, y, _| {
                lu_y = Some(y);
                pack_light(15, 0)
            },
        );
        assert_eq!(lu_y, Some(70));
    }

    /// Non-régression : sans précipitation, aucune colonne et la lumière n'est
    /// jamais interrogée (le niveau de pluie nul est filtré par `prepare`, qui
    /// ne reconstruit pas la géométrie).
    #[test]
    fn sans_pluie_aucune_colonne() {
        let camera = [0.5, 70.0, 0.5];
        let mut appels = 0;
        let (verts, idx, rain, snow) = build_columns_with_light(
            camera,
            0.0,
            RAIN_RADIUS,
            &mut |_, _| Precipitation::None,
            &mut |_, _| Some(64),
            &mut |_, _, _| {
                appels += 1;
                0
            },
        );
        assert!(verts.is_empty() && idx.is_empty());
        assert_eq!((rain, snow), (0, 0));
        assert_eq!(appels, 0);

        let mut appels = 0;
        let (verts, _, _, _) = build_columns_with_light(
            camera,
            1.0,
            RAIN_RADIUS,
            &mut |_, _| Precipitation::None,
            &mut |_, _| Some(64),
            &mut |_, _, _| {
                appels += 1;
                0
            },
        );
        assert!(verts.is_empty());
        assert_eq!(appels, 0);
    }

    /// `LevelRenderer.tickRain` : pour `ticks` fixé, la graine
    /// `ticks·312987231` donne `(int)(100·f²)` gouttes (100 en fancy, 50 en
    /// `DECREASED`, 1 en `MINIMAL`), aux positions `bloc + nextDouble`.
    #[test]
    fn eclaboussures_de_pluie() {
        let camera = [0.5, 70.5, 0.5];
        // Sol à camY (70), donc toutes les colonnes passent le test ±10 blocs.
        let mut height = |_x: i32, _z: i32| Some(70i32);
        let mut surface = |_x: i32, _y: i32, _z: i32, _d0: f32, _d1: f32| SplashSurface {
            height: 1.0,
            smoke: false,
        };
        let splashes = tick_rain_samples(
            1234,
            camera,
            1.0,
            true,
            false,
            false,
            &mut height,
            &mut |_, _, _| Precipitation::Rain,
            &mut surface,
        );
        assert_eq!(splashes.len(), 100, "100·f² avec f = 1");
        // `blockpos1 = sol - 1`, `y = bloc + max(shape, fluide) = 70`.
        for s in &splashes {
            assert_eq!(s.kind, SplashKind::Rain);
            assert!((s.position[1] - 70.0).abs() < 1e-6);
            assert!((-10.0..11.0).contains(&s.position[0]));
            assert!((-10.0..11.0).contains(&s.position[2]));
        }
        // Reproductible pour une même graine, différent pour une autre.
        let again = tick_rain_samples(
            1234,
            camera,
            1.0,
            true,
            false,
            false,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::Rain,
            &mut surface,
        );
        assert_eq!(splashes, again);
        let other = tick_rain_samples(
            1235,
            camera,
            1.0,
            true,
            false,
            false,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::Rain,
            &mut surface,
        );
        assert_ne!(splashes, other);

        // Graphismes rapides : f = 0.5 → 25.
        let fast = tick_rain_samples(
            1234,
            camera,
            1.0,
            false,
            false,
            false,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::Rain,
            &mut surface,
        );
        assert_eq!(fast.len(), 25);

        // `DECREASED` : moitié du compte ; `MINIMAL` : une seule goutte.
        let decreased = tick_rain_samples(
            1234,
            camera,
            1.0,
            true,
            true,
            false,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::Rain,
            &mut surface,
        );
        assert_eq!(decreased.len(), 50);
        // `MINIMAL` : Vanilla interrompt avant `addParticle` → aucune goutte.
        let minimal = tick_rain_samples(
            1234,
            camera,
            1.0,
            true,
            false,
            true,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::Rain,
            &mut surface,
        );
        assert!(minimal.is_empty());
    }

    /// Hors de la fenêtre verticale `camY ± 10`, `tickRain` ignore la colonne ;
    /// `SNOW` et `NONE` ne créent aucune particule (seul `RAIN` en crée).
    #[test]
    fn eclaboussures_filtrees_par_altitude_et_biome() {
        let camera = [0.5, 70.5, 0.5];
        let mut surface = |_x: i32, _y: i32, _z: i32, _d0: f32, _d1: f32| SplashSurface {
            height: 1.0,
            smoke: false,
        };
        let none = tick_rain_samples(
            7,
            camera,
            1.0,
            true,
            false,
            false,
            &mut |_, _| Some(81), // > camY + 10
            &mut |_, _, _| Precipitation::Rain,
            &mut surface,
        );
        assert!(none.is_empty());

        let snow = tick_rain_samples(
            7,
            camera,
            1.0,
            true,
            false,
            false,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::Snow,
            &mut surface,
        );
        assert!(
            snow.is_empty(),
            "Vanilla tickRain ne crée aucune particule pour SNOW"
        );

        let dry = tick_rain_samples(
            7,
            camera,
            1.0,
            true,
            false,
            false,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::None,
            &mut surface,
        );
        assert!(dry.is_empty());
    }

    #[test]
    fn pas_d_eclaboussure_sans_pluie() {
        let splashes = tick_rain_samples(
            7,
            [0.5, 70.5, 0.5],
            0.0,
            true,
            false,
            false,
            &mut |_, _| Some(70),
            &mut |_, _, _| Precipitation::Rain,
            &mut |_, _, _, _, _| SplashSurface {
                height: 1.0,
                smoke: false,
            },
        );
        assert!(splashes.is_empty());
    }

    /// `WeatherLevels` : ±0.01 par tick (`ServerLevel.advanceWeatherCycle`),
    /// `getRainLevel(partial) = Mth.lerp(partial, o, courant)`,
    /// `getThunderLevel(partial) = lerp(o, courant) * getRainLevel`.
    #[test]
    fn niveaux_meteo_rampe_et_interpolation() {
        let mut levels = WeatherLevels::new();
        assert_eq!(levels.get_rain_level(1.0), 0.0);
        levels.tick(true, false);
        assert!((levels.rain_level() - 0.01).abs() < 1e-6);
        assert_eq!(levels.previous_rain_level(), 0.0);
        assert!((levels.get_rain_level(0.0) - 0.0).abs() < 1e-6);
        assert!((levels.get_rain_level(0.5) - 0.005).abs() < 1e-6);
        assert!((levels.get_rain_level(1.0) - 0.01).abs() < 1e-6);

        // 99 ticks de plus → plafond à 1.0 (0.01 × 100).
        for _ in 0..99 {
            levels.tick(true, false);
        }
        assert!((levels.rain_level() - 1.0).abs() < 1e-4);
        // Extinction : o = 1.0, courant = 0.99 → lerp sur le partial.
        levels.tick(false, false);
        assert!((levels.previous_rain_level() - 1.0).abs() < 1e-4);
        assert!((levels.rain_level() - 0.99).abs() < 1e-4);
        assert!((levels.get_rain_level(0.25) - 0.9975).abs() < 1e-3);
        assert!((levels.get_rain_level(1.0) - 0.99).abs() < 1e-3);

        // Orage : niveau séparé, multiplié par `getRainLevel`.
        let mut storm = WeatherLevels::new();
        storm.prepare_weather(true, true);
        assert_eq!(storm.rain_level(), 1.0);
        assert_eq!(storm.thunder_level(), 1.0);
        storm.set_rain_level(0.5);
        storm.set_thunder_level(0.5);
        assert!((storm.get_rain_level(1.0) - 0.5).abs() < 1e-6);
        assert!((storm.get_thunder_level(1.0) - 0.25).abs() < 1e-6);
        // `setRainLevel` borne à [0, 1].
        storm.set_rain_level(3.0);
        assert_eq!(storm.rain_level(), 1.0);
        storm.set_rain_level(-2.0);
        assert_eq!(storm.rain_level(), 0.0);
    }

    /// `LevelRenderer.tickRain` combiné : les éclaboussures et le son
    /// partagent le même `RandomSource` ; `rainSoundTime` est incrémenté à
    /// chaque tick où une colonne de pluie est trouvée et remis à 0 quand
    /// `nextInt(3) < rainSoundTime` déclenche `weather.rain.above` (bloc
    /// au-dessus de la caméra).
    #[test]
    fn pluie_combinee_particules_et_son() {
        let camera = [0.5, 60.5, 0.5];
        let mut state = RainSoundState::new();
        let mut splashes_total = 0;
        let mut first_sound = None;
        for tick in 0..100 {
            let (splashes, sound) = {
                let outcome = tick_rain_inner(
                    Some(&mut state),
                    tick,
                    camera,
                    1.0,
                    true,
                    false,
                    false,
                    &mut |_, _| Some(65),
                    &mut |_, _, _| Precipitation::Rain,
                    Some(&mut |_, _, _, _, _| SplashSurface {
                        height: 1.0,
                        smoke: false,
                    }),
                );
                (outcome.splashes, outcome.sound)
            };
            splashes_total += splashes.len();
            if let Some(sound) = sound {
                first_sound = Some(sound);
                break;
            }
        }
        assert!(splashes_total > 0, "les éclaboussures sont produites");
        let sound = first_sound.expect("un son de pluie doit être déclenché");
        assert_eq!(sound.kind, RainSoundKind::RainAbove);
        // `blockpos1 = sol 65 - 1`, coordonnées tirées dans caméra ± 10.
        assert_eq!(sound.pos[1], 64);
        assert!((-10..=10).contains(&sound.pos[0]));
        assert!((-10..=10).contains(&sound.pos[2]));
        assert_eq!(sound.name(), "weather.rain.above");
        assert_eq!(sound.volume(), 0.1);
        assert_eq!(sound.pitch(), 0.5);
        assert_eq!(state.rain_sound_time(), 0);

        // Sans colonne de pluie, `rainSoundTime` n'est ni consommé ni incrémenté.
        let mut idle = RainSoundState::new();
        for tick in 0..20 {
            let outcome = tick_rain_inner(
                Some(&mut idle),
                tick,
                camera,
                1.0,
                true,
                false,
                false,
                &mut |_, _| Some(65),
                &mut |_, _, _| Precipitation::Snow,
                None,
            );
            assert!(outcome.sound.is_none());
        }
        assert_eq!(idle.rain_sound_time(), 0);
    }

    /// `build_columns_with_light_into` produit exactement la même géométrie
    /// que le builder historique (sommets/indices/colonnes) et ses quatre
    /// tampons conservent leur capacité d'un appel à l'autre.
    #[test]
    fn scratch_into_equivaut_au_builder_et_reutilise_les_tampons() {
        let camera = [12.5, 80.0, -7.5];
        let mut precip = |x: i32, z: i32| {
            let n = (x * 3 + z * 5).rem_euclid(15);
            if n % 5 == 0 {
                Precipitation::None
            } else if n % 3 == 0 {
                Precipitation::Snow
            } else {
                Precipitation::Rain
            }
        };
        let mut height = |x: i32, z: i32| Some(60 + (x + z).rem_euclid(7));
        let mut light = |x: i32, y: i32, z: i32| {
            (((x + z).rem_euclid(15) as u8) << 4) | (y.rem_euclid(15) as u8)
        };
        let (rc_ref, sc_ref) = {
            let mut scratch = WeatherScratch::default();
            build_columns_with_light_into(
                camera,
                0.8,
                3,
                &mut precip,
                &mut height,
                &mut light,
                &mut scratch,
            )
        };
        let (verts_ref, indices_ref, rc_ref2, sc_ref2) = build_columns_with_light(
            camera,
            0.8,
            3,
            &mut precip,
            &mut height,
            &mut light,
        );
        assert_eq!((rc_ref, sc_ref), (rc_ref2, sc_ref2));

        let mut scratch = WeatherScratch::default();
        let (rc, sc) = build_columns_with_light_into(
            camera,
            0.8,
            3,
            &mut precip,
            &mut height,
            &mut light,
            &mut scratch,
        );
        assert_eq!((rc, sc), (rc_ref, sc_ref));
        let mut combined_verts = scratch.rain_verts.clone();
        combined_verts.extend_from_slice(&scratch.snow_verts);
        let offset = scratch.rain_verts.len() as u32;
        let mut combined_indices = scratch.rain_indices.clone();
        combined_indices.extend(scratch.snow_indices.iter().map(|i| i + offset));
        assert_eq!(combined_verts.len(), verts_ref.len());
        for (a, b) in combined_verts.iter().zip(verts_ref.iter()) {
            assert_eq!(a.position.map(f32::to_bits), b.position.map(f32::to_bits));
            assert_eq!(a.uv.map(f32::to_bits), b.uv.map(f32::to_bits));
            assert_eq!(a.uv_v.to_bits(), b.uv_v.to_bits());
            assert_eq!(a.extra.map(f32::to_bits), b.extra.map(f32::to_bits));
            assert_eq!(a.color.map(f32::to_bits), b.color.map(f32::to_bits));
            assert_eq!(a.light.map(f32::to_bits), b.light.map(f32::to_bits));
        }
        assert_eq!(combined_indices, indices_ref);

        // Capacités conservées après un second passage (pas de réallocation).
        let caps = (
            scratch.rain_verts.capacity(),
            scratch.snow_verts.capacity(),
            scratch.rain_indices.capacity(),
            scratch.snow_indices.capacity(),
        );
        assert!(caps.0 > 0 && caps.1 > 0 && caps.2 > 0 && caps.3 > 0);
        build_columns_with_light_into(
            camera,
            0.8,
            3,
            &mut precip,
            &mut height,
            &mut light,
            &mut scratch,
        );
        assert_eq!(
            (
                scratch.rain_verts.capacity(),
                scratch.snow_verts.capacity(),
                scratch.rain_indices.capacity(),
                scratch.snow_indices.capacity(),
            ),
            caps,
            "tampons réutilisés sans réallocation"
        );
        assert_eq!(scratch.rain_verts.len(), rc as usize * 4);
        assert_eq!(scratch.snow_verts.len(), sc as usize * 4);
    }

    /// Mesure reproductible (ignoré) : reconstruction des colonnes de météo au
    /// rayon `RAIN_RADIUS` (pluie + neige), builder allouant contre tampons
    /// réutilisés. Meilleur sur 3 passages de 500 appels.
    #[test]
    #[ignore = "benchmark long"]
    fn bench_meteo_colonnes_tampons_reutilises() {
        use std::time::Instant;
        let camera = [0.5, 80.0, 0.5];
        let mut precip = |x: i32, z: i32| {
            if (x + z).rem_euclid(8) == 0 {
                Precipitation::Snow
            } else {
                Precipitation::Rain
            }
        };
        let mut height = |x: i32, z: i32| Some(64 + (x ^ z).rem_euclid(9));
        let mut light = |x: i32, _y: i32, z: i32| (((x + z).rem_euclid(15) as u8) << 4) | 7;
        let iterations = 500usize;
        let mut best_alloc = f64::MAX;
        let mut best_into = f64::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let mut sink = 0usize;
            for _ in 0..iterations {
                let (verts, indices, _, _) = build_columns_with_light(
                    camera,
                    1.0,
                    RAIN_RADIUS,
                    &mut precip,
                    &mut height,
                    &mut light,
                );
                sink = verts.len() + indices.len();
            }
            std::hint::black_box(sink);
            best_alloc = best_alloc.min(start.elapsed().as_secs_f64());

            let start = Instant::now();
            let mut scratch = WeatherScratch::default();
            let mut sink = 0usize;
            for _ in 0..iterations {
                let (rc, sc) = build_columns_with_light_into(
                    camera,
                    1.0,
                    RAIN_RADIUS,
                    &mut precip,
                    &mut height,
                    &mut light,
                    &mut scratch,
                );
                sink = (rc + sc) as usize;
            }
            std::hint::black_box(sink);
            best_into = best_into.min(start.elapsed().as_secs_f64());
        }
        println!(
            "[BENCH météo] {iterations} reconstructions (rayon {RAIN_RADIUS}) : allouant {:.3} ms, tampons réutilisés {:.3} ms (×{:.2})",
            best_alloc * 1000.0,
            best_into * 1000.0,
            best_alloc / best_into.max(1e-9)
        );
    }

    /// Équivalence exhaustive : la table dense `état → fumée de pluie` donne
    /// exactement le prédicat historique (`magma` ou feu de camp `lit=true`).
    #[test]
    fn fumee_pluie_dense_equivaut_au_predicat_brut() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let count = crate::world::block::state_count();
        assert!(count > 0);
        for state in 0..count as u16 {
            assert_eq!(
                state_rain_smoke(state),
                splash_smoke_raw(state),
                "état {state}"
            );
        }
        // Cas de référence via `splash_surface` : magma, feu de camp allumé /
        // éteint (même état de bloc, propriété `lit`).
        use crate::world::chunk::Chunk;
        use std::sync::{Arc, Mutex};
        let mut world = World::with_seed(42);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let magma = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("magma_block").unwrap(),
        );
        world.set_state_world(1, 70, 1, magma);
        assert!(splash_surface(&world, 1, 70, 1, 0.5, 0.5).smoke);
        let campfire = crate::minecraft_data::id_by_name("campfire").unwrap();
        let lit = crate::world::block::state_with(campfire, &[("lit", "true")]).unwrap();
        let unlit = crate::world::block::state_with(campfire, &[("lit", "false")]).unwrap();
        world.set_state_world(2, 70, 1, unlit);
        assert!(!splash_surface(&world, 2, 70, 1, 0.5, 0.5).smoke);
        world.set_state_world(2, 70, 1, lit);
        assert!(splash_surface(&world, 2, 70, 1, 0.5, 0.5).smoke);
    }

    /// La hauteur `MOTION_BLOCKING` saute les sections vides sans changer le
    /// résultat du balayage naïf : bloc solide, dalle, plante traversable et
    /// fluide au-dessus sont classés comme avant.
    #[test]
    fn hauteur_pluie_saute_les_sections_vides_sans_changer_le_resultat() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::chunk::{Chunk, CHUNK_SIZE_Y, BLOCK_OAK_SLAB, BLOCK_STONE};
        use std::sync::{Arc, Mutex};
        let mut world = World::with_seed(42);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        fn naive(world: &World, x: i32, z: i32) -> Option<i32> {
            use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
            let cx = x.div_euclid(CHUNK_SIZE_X as i32);
            let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
            let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
            let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
            let arc = world.get_chunk(cx, cz)?;
            let chunk = arc.lock().ok()?;
            for y in (0..CHUNK_SIZE_Y).rev() {
                let state = chunk.get_state(lx, y, lz);
                if state == 0 {
                    continue;
                }
                let solid = !crate::minecraft_data::collision_boxes_for_state(state).is_empty();
                let fluid = crate::world::fluid::fluid_of_state(state).is_some();
                if solid || fluid {
                    return Some(y as i32 + 1);
                }
            }
            Some(0)
        }
        assert_eq!(motion_blocking_height(&world, 3, 4), Some(0));
        assert_eq!(motion_blocking_height(&world, 3, 4), naive(&world, 3, 4));
        // Plante/buisson sans collision sous le solide : ignoré par les deux.
        let grass = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("short_grass").unwrap_or(
                crate::minecraft_data::id_by_name("grass").unwrap(),
            ),
        );
        world.set_state_world(3, 70, 4, grass);
        assert_eq!(motion_blocking_height(&world, 3, 4), naive(&world, 3, 4));
        world.set_state_world(
            3,
            70,
            4,
            crate::world::block::default_state(BLOCK_STONE),
        );
        assert_eq!(motion_blocking_height(&world, 3, 4), Some(71));
        assert_eq!(motion_blocking_height(&world, 3, 4), naive(&world, 3, 4));
        // Dalle haute au-dessus du solide, puis eau plus haut.
        let top = crate::world::block::state_with(BLOCK_OAK_SLAB, &[("type", "top")]).unwrap();
        world.set_state_world(3, 74, 4, top);
        assert_eq!(motion_blocking_height(&world, 3, 4), naive(&world, 3, 4));
        let water = crate::world::block::default_state(crate::world::chunk::BLOCK_WATER);
        world.set_state_world(3, 80, 4, water);
        assert_eq!(motion_blocking_height(&world, 3, 4), Some(81));
        assert_eq!(motion_blocking_height(&world, 3, 4), naive(&world, 3, 4));
        // Colonne vide d'un chunk chargé : 0 (et non None).
        assert_eq!(motion_blocking_height(&world, 3, 4), Some(81));
        assert_eq!(motion_blocking_height(&world, 0, 0), Some(0));
        let _ = CHUNK_SIZE_Y;
    }

    /// Mesure reproductible (ignoré) : hauteur `MOTION_BLOCKING` d'une colonne
    /// de chunk chargé (solide à y=70) — balayage naïf sur 384 blocs contre
    /// parcours par sections vides. Meilleur sur 3 passages de 100 000 appels.
    #[test]
    #[ignore = "benchmark long"]
    fn bench_hauteur_pluie_sections_vides() {
        use crate::world::chunk::{Chunk, CHUNK_SIZE_Y};
        use std::sync::{Arc, Mutex};
        use std::time::Instant;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(42);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world.set_state_world(
            3,
            70,
            4,
            crate::world::block::default_state(crate::world::chunk::BLOCK_STONE),
        );
        let naive = |x: i32, z: i32| -> Option<i32> {
            let arc = world.get_chunk(0, 0)?;
            let chunk = arc.lock().ok()?;
            let lx = x.rem_euclid(16) as usize;
            let lz = z.rem_euclid(16) as usize;
            for y in (0..CHUNK_SIZE_Y).rev() {
                let state = chunk.get_state(lx, y, lz);
                if state == 0 {
                    continue;
                }
                let solid =
                    !crate::minecraft_data::collision_boxes_for_state(state).is_empty();
                let fluid = crate::world::fluid::fluid_of_state(state).is_some();
                if solid || fluid {
                    return Some(y as i32 + 1);
                }
            }
            Some(0)
        };
        let iterations = 50_000usize;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let mut sink = 0i64;
            for i in 0..iterations {
                sink += naive((i & 15) as i32, ((i >> 4) & 15) as i32).unwrap() as i64;
            }
            std::hint::black_box(sink);
            best_old = best_old.min(start.elapsed().as_secs_f64());

            let start = Instant::now();
            let mut sink = 0i64;
            for i in 0..iterations {
                sink += motion_blocking_height(&world, (i & 15) as i32, ((i >> 4) & 15) as i32)
                    .unwrap() as i64;
            }
            std::hint::black_box(sink);
            best_new = best_new.min(start.elapsed().as_secs_f64());
        }
        println!(
            "[BENCH hauteur pluie] {iterations} appels : naïf {:.3} ms, sections {:.3} ms (×{:.2})",
            best_old * 1000.0,
            best_new * 1000.0,
            best_old / best_new.max(1e-9)
        );
    }
}
