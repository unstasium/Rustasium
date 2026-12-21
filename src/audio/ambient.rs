// audio/ambient.rs — Sons d'ambiance Vanilla 1.20.1 (pluie, grottes, sous-marin).
//
// Trois sources distinctes côté Java :
//   - `LevelRenderer.tickRain` (`rainSoundTime`, `WEATHER_RAIN` /
//     `WEATHER_RAIN_ABOVE`, volumes 0.2 / 0.1, pitch 1.0 / 0.5) ;
//   - `BiomeAmbientSoundsHandler` (`ambient_sound` en boucle avec fondu de
//     40 ticks, `mood_sound` → `ambient.cave`, `additions_sound`) ;
//   - `UnderwaterAmbientSoundHandler` + `UnderwaterAmbientSoundInstances`
//     (`ambient.underwater.loop` avec fondu de 40 ticks, `.loop.additions`
//     à 1 %/tick, `.rare` à 0,1 %, `.ultra_rare` à 0,01 %, `.enter`/`.exit`).
//
// Ce module ne dépend pas de `rodio` : il ne contient que l'état et les
// décisions (cadence, sélection, fondu), testables de façon déterministe. Le
// moteur (`mod.rs`) exécute les actions retournées et gère les `Sink`.
//
// Écarts documentés :
//   - pluie : le `RandomSource` est bien recréé à chaque tick avec la graine
//     Vanilla `ticks * 312987231L` (`LevelRenderer.tickRain`, l. 391) ; c'est
//     fidèle à Java, `ticks` étant `LevelRenderer.ticks` (compteur de rendu
//     moteur `App::level_render_ticks`, distinct de `world_time`). Le calcul
//     vit désormais dans `render::weather` ([`tick_rain_world_full`]) qui met
//     en file `weather.rain`/`.above` ; `tick_rain_sound` ci-dessous délègue
//     au même cœur pour les tests/API historiques.
//   - le niveau de pluie vient de `render::weather::WeatherLevels`
//     (`ServerLevel.advanceWeatherCycle` ±0.01/tick, `Level.getRainLevel`) :
//     `tickRain` lit `getRainLevel(1.0F)` et le rendu
//     `getRainLevel(partialTick)`, comme Vanilla.
//   - les autres tirages (`BiomeAmbient`, sous-marin) utilisent le PRNG audio
//     (le `level.random` partagé de Vanilla n'est pas exposé).

use serde_json::Value;

use crate::render::weather::{motion_blocking_height, precipitation, Precipitation};
use crate::world::gen::biome::BiomeId;
use crate::world::world::World;

/// Durée du fondu d'entrée/sortie des boucles d'ambiance
/// (`BiomeAmbientSoundsHandler.LOOP_SOUND_CROSS_FADE_TIME`, 40 ticks).
pub const AMBIENT_FADE_TICKS: i32 = 40;

/// `Level.getMaxLightLevel()`.
pub const MAX_LIGHT_LEVEL: f32 = 15.0;

// ─────────────────────────────── Pluie ──────────────────────────────────────

/// État de `LevelRenderer.tickRain` : le compteur qui rend les gouttes
/// aléatoires mais régulières (`rainSoundTime`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RainSoundState {
    rain_sound_time: i32,
}

impl RainSoundState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Compteur courant (`rainSoundTime`), pour les diagnostics.
    pub fn rain_sound_time(&self) -> i32 {
        self.rain_sound_time
    }

    /// `randomsource.nextInt(3) < this.rainSoundTime++` : évalue le tirage,
    /// incrémente le compteur (débordement i32 comme Java) et le remet à 0
    /// quand le son est déclenché.
    pub(crate) fn next_tick_trigger(&mut self, roll: i32) -> bool {
        let trigger = roll < self.rain_sound_time;
        self.rain_sound_time = self.rain_sound_time.wrapping_add(1);
        if trigger {
            self.rain_sound_time = 0;
        }
        trigger
    }
}

/// Son de pluie choisi par `tickRain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RainSoundKind {
    /// `SoundEvents.WEATHER_RAIN` (volume 0.2, pitch 1.0).
    Rain,
    /// `SoundEvents.WEATHER_RAIN_ABOVE` (volume 0.1, pitch 0.5).
    RainAbove,
}

/// Lecture demandée par `tickRain` : variante et position du bloc sous la
/// goutte (`blockpos1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RainSoundPlay {
    pub kind: RainSoundKind,
    pub pos: [i32; 3],
}

impl RainSoundPlay {
    /// Nom `sounds.json` exact (`weather.rain` / `weather.rain.above`).
    pub fn name(self) -> &'static str {
        match self.kind {
            RainSoundKind::Rain => "weather.rain",
            RainSoundKind::RainAbove => "weather.rain.above",
        }
    }

    /// Volume passé à `playLocalSound` par `LevelRenderer.tickRain`.
    pub fn volume(self) -> f32 {
        match self.kind {
            RainSoundKind::Rain => 0.2,
            RainSoundKind::RainAbove => 0.1,
        }
    }

    /// Pitch passé à `playLocalSound` par `LevelRenderer.tickRain`.
    pub fn pitch(self) -> f32 {
        match self.kind {
            RainSoundKind::Rain => 1.0,
            RainSoundKind::RainAbove => 0.5,
        }
    }
}

/// `LevelRenderer.tickRain` — partie sonore uniquement.
///
/// Reproduit **exactement** la consommation du `RandomSource` Java (deux
/// `nextInt(21)` par colonne, deux `nextDouble` par goutte, puis le tirage
/// `nextInt(3)` du son) afin que la cadence et la variante soient identiques.
/// `height_at` = `getHeightmapPos(MOTION_BLOCKING)`, `precip_at` =
/// `Biome.getPrecipitationAt`.
pub fn tick_rain_sound(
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
    crate::render::weather::tick_rain_sound_core(
        state, ticks, camera, rain_level, fancy, decreased, minimal, height_at, precip_at,
    )
}

/// `tick_rain_sound` câblé sur le `World` chargé (mêmes helpers que
/// `render::weather::tick_rain_world_full` ; API historique conservée).
pub fn tick_rain_sound_world(
    state: &mut RainSoundState,
    world: &World,
    ticks: i32,
    camera: [f32; 3],
    rain_level: f32,
    fancy: bool,
    decreased: bool,
    minimal: bool,
) -> Option<RainSoundPlay> {
    let seed = world.generator.seed();
    tick_rain_sound(
        state,
        ticks,
        camera,
        rain_level,
        fancy,
        decreased,
        minimal,
        &mut |x, z| motion_blocking_height(world, x, z),
        &mut |x, y, z| {
            crate::world::gen::worldgen_biome_at_fiddled(seed, x, y, z)
                .and_then(crate::world::gen::biome::biome)
                .map_or(Precipitation::None, |b| {
                    precipitation(b.has_precipitation, b.cold_enough_to_snow(x, y, z))
                })
        },
    )
}

// ───────────────────────────── Sous l'eau ───────────────────────────────────

/// `UnderwaterAmbientSoundHandler.CHANCE_PER_TICK` (0.01).
pub const UNDERWATER_CHANCE: f32 = 0.01;
/// `RARE_CHANCE_PER_TICK` (0.001).
pub const UNDERWATER_RARE_CHANCE: f32 = 0.001;
/// `ULTRA_RARE_CHANCE_PER_TICK` (1.0E-4).
pub const UNDERWATER_ULTRA_RARE_CHANCE: f32 = 1.0e-4;

/// Variante de `ambient.underwater.loop.additions*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnderwaterAddition {
    /// `ambient.underwater.loop.additions` (f < 0.01).
    Normal,
    /// `ambient.underwater.loop.additions.rare` (f < 0.001).
    Rare,
    /// `ambient.underwater.loop.additions.ultra_rare` (f < 0.0001).
    UltraRare,
}

/// Résultat d'un tick des handlers sous-marins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnderwaterTick {
    /// Transition air → eau (`AMBIENT_UNDERWATER_ENTER`).
    pub enter: bool,
    /// Transition eau → air (`AMBIENT_UNDERWATER_EXIT`).
    pub exit: bool,
    /// Son additionnel joué ce tick (`SubSound`, relatif).
    pub addition: Option<UnderwaterAddition>,
    /// Volume de la boucle (`fade / 40`), déjà borné à `0..1`.
    pub loop_volume: f32,
    /// La boucle vient d'être créée (créer le `Sink`).
    pub loop_start: bool,
    /// Le fondu de sortie est terminé (arrêter le `Sink`).
    pub loop_stop: bool,
}

/// État de `UnderwaterAmbientSoundHandler` + `UnderwaterAmbientSoundInstance`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnderwaterAmbient {
    tick_delay: i32,
    fade: i32,
    loop_started: bool,
    was_underwater: bool,
}

impl UnderwaterAmbient {
    pub fn new() -> Self {
        Self::default()
    }

    /// Un tick (`LocalPlayer.tick` → handler + instance de boucle).
    ///
    /// `roll` = `level.random.nextFloat()`, consommé uniquement sous l'eau et
    /// quand `tickDelay <= 0` (comme Java).
    pub fn tick(&mut self, underwater: bool, roll: f32) -> UnderwaterTick {
        let enter = underwater && !self.was_underwater;
        let exit = !underwater && self.was_underwater;
        self.was_underwater = underwater;

        // `UnderwaterAmbientSoundHandler.tick`.
        self.tick_delay -= 1;
        let mut addition = None;
        if self.tick_delay <= 0 && underwater {
            if roll < UNDERWATER_ULTRA_RARE_CHANCE {
                addition = Some(UnderwaterAddition::UltraRare);
                self.tick_delay = 0;
            } else if roll < UNDERWATER_RARE_CHANCE {
                addition = Some(UnderwaterAddition::Rare);
                self.tick_delay = 0;
            } else if roll < UNDERWATER_CHANCE {
                addition = Some(UnderwaterAddition::Normal);
                self.tick_delay = 0;
            }
        }

        // `UnderwaterAmbientSoundInstance` : créée à l'entrée dans l'eau.
        let mut loop_start = false;
        if enter {
            self.loop_started = true;
            self.fade = 0;
            loop_start = true;
        }
        let mut loop_stop = false;
        if self.loop_started {
            if self.fade < 0 {
                self.loop_started = false;
                loop_stop = true;
            } else {
                // Pas d'incrément le tick de création (fade reste 0).
                if !enter {
                    self.fade += if underwater { 1 } else { -2 };
                    self.fade = self.fade.min(AMBIENT_FADE_TICKS);
                }
            }
        }
        let loop_volume = if self.loop_started && self.fade >= 0 {
            (self.fade as f32 / AMBIENT_FADE_TICKS as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        UnderwaterTick {
            enter,
            exit,
            addition,
            loop_volume,
            loop_start,
            loop_stop,
        }
    }
}

// ─────────────────────────── Ambiance de biome ──────────────────────────────

/// `AmbientMoodSettings` (`effects.mood_sound`).
#[derive(Debug, Clone, PartialEq)]
pub struct MoodSettings {
    pub sound: String,
    pub tick_delay: i32,
    pub block_search_extent: i32,
    pub offset: f32,
}

/// `AmbientAdditionsSettings` (`effects.additions_sound`).
#[derive(Debug, Clone, PartialEq)]
pub struct AdditionsSettings {
    pub sound: String,
    pub tick_chance: f32,
}

impl MoodSettings {
    /// Lit `effects.mood_sound` (JSON Vanilla).
    pub fn from_json(value: &Value) -> Option<Self> {
        let sound = value.get("sound")?.as_str()?.to_string();
        Some(Self {
            sound,
            tick_delay: value.get("tick_delay")?.as_i64()? as i32,
            block_search_extent: value.get("block_search_extent")?.as_i64()? as i32,
            offset: value.get("offset")?.as_f64()? as f32,
        })
    }
}

impl AdditionsSettings {
    /// Lit `effects.additions_sound` (JSON Vanilla).
    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            sound: value.get("sound")?.as_str()?.to_string(),
            tick_chance: value.get("tick_chance")?.as_f64()? as f32,
        })
    }
}

/// Mise à jour d'une boucle de biome (`LoopSoundInstance`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiomeLoopTick {
    pub biome: BiomeId,
    /// Premier tick de cette boucle : créer le `Sink`.
    pub start: bool,
    /// Volume `fade / 40` (borné).
    pub volume: f32,
    /// Fondu terminé : arrêter et retirer le `Sink`.
    pub stop: bool,
}

/// Son de « mauvaise humeur » (`ambient.cave`) à jouer, positionné.
#[derive(Debug, Clone, PartialEq)]
pub struct MoodPlay {
    pub sound: String,
    pub position: [f32; 3],
}

/// Actions d'un tick de `BiomeAmbientSoundsHandler`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BiomeAmbientActions {
    pub loops: Vec<BiomeLoopTick>,
    pub addition: Option<String>,
    pub mood: Option<MoodPlay>,
}

#[derive(Debug, Clone, Copy)]
struct LoopFade {
    biome: BiomeId,
    fade: i32,
    direction: i32,
}

/// État de `BiomeAmbientSoundsHandler`.
#[derive(Debug, Clone, Default)]
pub struct BiomeAmbient {
    previous: Option<BiomeId>,
    moodiness: f32,
    loops: Vec<LoopFade>,
}

impl BiomeAmbient {
    pub fn new() -> Self {
        Self::default()
    }

    /// `getMoodiness()` (diagnostic F3 dans Vanilla).
    pub fn moodiness(&self) -> f32 {
        self.moodiness
    }

    /// Un tick du handler de biome.
    ///
    /// `ambient_sound` = `Biome.getAmbientLoop()`, `mood`/`additions` =
    /// `getAmbientMood()`/`getAmbientAdditions()`.
    ///
    /// L'ordre des tirages suit Java : changement de biome → additions
    /// (`nextDouble`) → mood (trois `nextInt`).
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        biome: BiomeId,
        ambient_sound: Option<&str>,
        mood: Option<&MoodSettings>,
        additions: Option<&AdditionsSettings>,
        rand_f: &mut dyn FnMut() -> f32,
        rand_int: &mut dyn FnMut(i32) -> i32,
        light: &mut dyn FnMut(i32, i32, i32) -> (u8, u8),
        player: [f64; 3],
        eye_y: f64,
    ) -> BiomeAmbientActions {
        let mut actions = BiomeAmbientActions::default();
        let mut started = None;

        if self.previous != Some(biome) {
            self.previous = Some(biome);
            // `loopSounds.values().forEach(fadeOut)`.
            for l in &mut self.loops {
                l.fade = l.fade.min(AMBIENT_FADE_TICKS);
                l.direction = -1;
            }
            if ambient_sound.is_some() {
                if let Some(l) = self.loops.iter_mut().find(|l| l.biome == biome) {
                    // `fadeIn()` : on repart de la valeur courante.
                    l.fade = l.fade.max(0);
                    l.direction = 1;
                } else {
                    self.loops.push(LoopFade {
                        biome,
                        fade: 0,
                        direction: 1,
                    });
                    started = Some(biome);
                }
            }
        }

        // `additionsSettings.ifPresent` : `nextDouble() < tickChance`.
        if let Some(add) = additions {
            if rand_f() < add.tick_chance {
                actions.addition = Some(add.sound.clone());
            }
        }

        // `moodSettings.ifPresent`.
        if let Some(mood) = mood {
            let i = mood.block_search_extent * 2 + 1;
            let bx = (player[0] + rand_int(i) as f64 - mood.block_search_extent as f64).floor()
                as i32;
            let by = (player[1] + rand_int(i) as f64 - mood.block_search_extent as f64).floor()
                as i32;
            let bz = (player[2] + rand_int(i) as f64 - mood.block_search_extent as f64).floor()
                as i32;
            let (sky, block) = light(bx, by, bz);
            if sky > 0 {
                // `moodiness -= j / maxLightLevel * 0.001`.
                self.moodiness -= sky as f32 / MAX_LIGHT_LEVEL * 0.001;
            } else {
                // `moodiness -= (blockBrightness - 1) / tickDelay`.
                let delay = mood.tick_delay.max(1) as f32;
                self.moodiness -= (block as f32 - 1.0) / delay;
            }
            if self.moodiness >= 1.0 {
                let cx = bx as f64 + 0.5;
                let cy = by as f64 + 0.5;
                let cz = bz as f64 + 0.5;
                let dx = cx - player[0];
                let dy = cy - eye_y;
                let dz = cz - player[2];
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                if dist > 0.0 {
                    let d7 = dist + mood.offset as f64;
                    actions.mood = Some(MoodPlay {
                        sound: mood.sound.clone(),
                        position: [
                            (player[0] + dx / dist * d7) as f32,
                            (eye_y + dy / dist * d7) as f32,
                            (player[2] + dz / dist * d7) as f32,
                        ],
                    });
                }
                self.moodiness = 0.0;
            } else {
                self.moodiness = self.moodiness.max(0.0);
            }
        }

        // Tick des `LoopSoundInstance` : `fade += direction`, volume = fade/40,
        // `stop()` quand fade < 0.
        for l in &mut self.loops {
            l.fade += l.direction;
        }
        let mut kept = Vec::with_capacity(self.loops.len());
        for l in self.loops.drain(..) {
            let stop = l.fade < 0;
            actions.loops.push(BiomeLoopTick {
                biome: l.biome,
                start: started == Some(l.biome),
                volume: (l.fade as f32 / AMBIENT_FADE_TICKS as f32).clamp(0.0, 1.0),
                stop,
            });
            if !stop {
                kept.push(l);
            }
        }
        self.loops = kept;
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Pluie ────────────────────────────────────────────────────────────────

    /// Sans pluie (`f <= 0`), aucun son et aucun tirage.
    #[test]
    fn pluie_absente_sans_son() {
        let mut state = RainSoundState::new();
        let mut heights = 0;
        let out = tick_rain_sound(
            &mut state,
            0,
            [0.0, 64.0, 0.0],
            0.0,
            true,
            false,
            false,
            &mut |_, _| {
                heights += 1;
                Some(65)
            },
            &mut |_, _, _| Precipitation::Rain,
        );
        assert!(out.is_none());
        assert_eq!(heights, 0);
        assert_eq!(state.rain_sound_time(), 0);
    }

    /// La pluie déclenche bien un son, avec la variante `above` quand le bloc
    /// sous la goutte est au-dessus de la caméra et que la heightmap de la
    /// caméra dépasse `floor(camera.y)`.
    #[test]
    fn pluie_above_et_rain() {
        // Sol à y=65 (bloc sous la goutte y=64), caméra à y=60 : 64 > 61.
        let mut state = RainSoundState::new();
        let mut found_above = false;
        let mut found_rain = false;
        for tick in 0..200 {
            let mut height_at = |_x: i32, _z: i32| Some(65);
            let out = tick_rain_sound(
                &mut state,
                tick,
                [0.0, 60.0, 0.0],
                1.0,
                true,
                false,
                false,
                &mut height_at,
                &mut |_, _, _| Precipitation::Rain,
            );
            if let Some(play) = out {
                assert_eq!(play.kind, RainSoundKind::RainAbove);
                assert_eq!(play.pos[1], 64);
                found_above = true;
                break;
            }
        }
        assert!(found_above, "aucun son `weather.rain.above` déclenché");

        // Caméra à y=64 : le bloc sous la goutte (64) n'est pas > 65 → Rain.
        let mut state = RainSoundState::new();
        for tick in 0..200 {
            let mut height_at = |_x: i32, _z: i32| Some(65);
            let out = tick_rain_sound(
                &mut state,
                tick,
                [0.0, 64.0, 0.0],
                1.0,
                true,
                false,
                false,
                &mut height_at,
                &mut |_, _, _| Precipitation::Rain,
            );
            if let Some(play) = out {
                assert_eq!(play.kind, RainSoundKind::Rain);
                found_rain = true;
                break;
            }
        }
        assert!(found_rain, "aucun son `weather.rain` déclenché");
    }

    /// La cadence est celle de `rainSoundTime++` : après une série de ticks
    /// « trouvés », le nombre de sons reste proche de `ticks / 3` (1/3 de
    /// chance par tick, compteur remis à zéro à chaque lecture).
    #[test]
    fn pluie_cadence_vanilla() {
        let mut state = RainSoundState::new();
        let mut plays = 0;
        for tick in 0..300 {
            let mut height_at = |_x: i32, _z: i32| Some(70);
            if tick_rain_sound(
                &mut state,
                tick,
                [0.0, 64.0, 0.0],
                1.0,
                true,
                false,
                false,
                &mut height_at,
                &mut |_, _, _| Precipitation::Rain,
            )
            .is_some()
            {
                plays += 1;
            }
        }
        // Cadence attendue ≈ 100 (1/3) ; on reste déterministe mais tolérant.
        assert!(plays > 70 && plays < 130, "cadence inattendue : {plays}");
        assert!(state.rain_sound_time() < 4);
    }

    /// La neige ne joue aucun son (seul `Precipitation.RAIN` est traité).
    #[test]
    fn pluie_seule_joue_un_son() {
        let mut state = RainSoundState::new();
        for tick in 0..100 {
            let mut height_at = |_x: i32, _z: i32| Some(70);
            assert!(tick_rain_sound(
                &mut state,
                tick,
                [0.0, 64.0, 0.0],
                1.0,
                true,
                false,
                false,
                &mut height_at,
                &mut |_, _, _| Precipitation::Snow,
            )
            .is_none());
        }
    }

    /// Les volumes/pitch passés par `tickRain` sont ceux de Vanilla.
    #[test]
    fn pluie_volumes_et_pitch() {
        let rain = RainSoundPlay {
            kind: RainSoundKind::Rain,
            pos: [0, 0, 0],
        };
        assert_eq!(rain.name(), "weather.rain");
        assert_eq!(rain.volume(), 0.2);
        assert_eq!(rain.pitch(), 1.0);
        let above = RainSoundPlay {
            kind: RainSoundKind::RainAbove,
            pos: [0, 0, 0],
        };
        assert_eq!(above.name(), "weather.rain.above");
        assert_eq!(above.volume(), 0.1);
        assert_eq!(above.pitch(), 0.5);
    }

    // ── Sous l'eau ───────────────────────────────────────────────────────────

    /// Les seuils de chances sont ceux de `UnderwaterAmbientSoundHandler`.
    #[test]
    fn sous_marin_seuils() {
        let cases = [
            (0.00005, Some(UnderwaterAddition::UltraRare)),
            (0.0005, Some(UnderwaterAddition::Rare)),
            (0.005, Some(UnderwaterAddition::Normal)),
            (0.01, None),
            (0.5, None),
        ];
        for (roll, expected) in cases {
            let mut u = UnderwaterAmbient::new();
            let t = u.tick(true, roll);
            assert_eq!(t.addition, expected, "roll {roll}");
        }
        // Hors de l'eau, aucun tirage n'est consommé.
        let mut u = UnderwaterAmbient::new();
        assert_eq!(u.tick(false, 0.0).addition, None);
    }

    /// La boucle monte en 40 ticks, puis redescend de 2/tick à la sortie.
    #[test]
    fn sous_marin_fondu() {
        let mut u = UnderwaterAmbient::new();
        let enter = u.tick(true, 0.5);
        assert!(enter.enter && enter.loop_start);
        assert_eq!(enter.loop_volume, 0.0);
        for _ in 0..20 {
            u.tick(true, 0.5);
        }
        let mid = u.tick(true, 0.5);
        assert!((mid.loop_volume - 21.0 / 40.0).abs() < 1e-6);
        let exit = u.tick(false, 0.5);
        assert!(exit.exit);
        let mut stopped = false;
        for _ in 0..30 {
            if u.tick(false, 0.5).loop_stop {
                stopped = true;
                break;
            }
        }
        assert!(stopped, "la boucle ne s'arrête pas après la sortie");
    }

    // ── Biome ────────────────────────────────────────────────────────────────

    fn biome_a() -> BiomeId {
        BiomeId(0)
    }
    fn biome_b() -> BiomeId {
        BiomeId(1)
    }

    /// Le mood monte dans le noir (`block light 0`) à `1 / tick_delay` par
    /// tick et joue `ambient.cave` après ~6000 ticks, puis se remet à zéro.
    #[test]
    fn biome_mood_noir_6000_ticks() {
        let mood = MoodSettings {
            sound: "ambient.cave".to_string(),
            tick_delay: 6000,
            block_search_extent: 8,
            offset: 2.0,
        };
        let mut b = BiomeAmbient::new();
        let mut plays = 0;
        for tick in 0..12_000 {
            let mut rand_f = || 0.5; // pas d'addition
            let mut rand_int = |_n: i32| 8; // offset 0 → blockpos = joueur
            let mut light = |_x: i32, _y: i32, _z: i32| (0u8, 0u8);
            let a = b.tick(
                biome_a(),
                None,
                Some(&mood),
                None,
                &mut rand_f,
                &mut rand_int,
                &mut light,
                [0.5, 64.0, 0.5],
                65.62,
            );
            if let Some(play) = a.mood {
                plays += 1;
                assert_eq!(play.sound, "ambient.cave");
                // Position le long de la direction joueur → bloc, à +2 blocs.
                let dx = play.position[0] - 0.5;
                let dy = play.position[1] - 65.62;
                let dz = play.position[2] - 0.5;
                let d = (dx * dx + dy * dy + dz * dz).sqrt();
                // `d7 = d6 + offset` : le son est posé 2 blocs plus loin que le
                // bloc trouvé (d6 ≈ 1,12 ici pour un bloc au sol sous les yeux).
                assert!((d - (1.12 + 2.0)).abs() < 0.05, "distance {d}");
            }
            let _ = tick;
        }
        assert!(plays >= 1, "ambient.cave jamais joué dans le noir");
        assert!(plays <= 2, "mood joué trop souvent : {plays}");
    }

    /// La lumière du ciel fait **baisser** la moodiness (pas de son).
    #[test]
    fn biome_mood_lumiere_calme() {
        let mood = MoodSettings {
            sound: "ambient.cave".to_string(),
            tick_delay: 6000,
            block_search_extent: 0,
            offset: 2.0,
        };
        let mut b = BiomeAmbient::new();
        for _ in 0..2000 {
            let mut rand_f = || 0.5;
            let mut rand_int = |_n: i32| 0;
            let mut light = |_x: i32, _y: i32, _z: i32| (15u8, 0u8);
            let a = b.tick(
                biome_a(),
                None,
                Some(&mood),
                None,
                &mut rand_f,
                &mut rand_int,
                &mut light,
                [0.5, 64.0, 0.5],
                65.62,
            );
            assert!(a.mood.is_none());
        }
        assert_eq!(b.moodiness(), 0.0);
    }

    /// `additions_sound` est tiré avec `nextDouble() < tick_chance`.
    #[test]
    fn biome_additions() {
        let add = AdditionsSettings {
            sound: "ambient.crimson_forest.additions".to_string(),
            tick_chance: 0.0111,
        };
        let mut b = BiomeAmbient::new();
        let mut rand_int = |_n: i32| 0;
        let mut light = |_x: i32, _y: i32, _z: i32| (15u8, 15u8);
        let mut hit = false;
        for _ in 0..1000 {
            let mut rand_f = || 0.005;
            let a = b.tick(
                biome_a(),
                None,
                None,
                Some(&add),
                &mut rand_f,
                &mut rand_int,
                &mut light,
                [0.0, 64.0, 0.0],
                65.62,
            );
            if a.addition.as_deref() == Some("ambient.crimson_forest.additions") {
                hit = true;
                break;
            }
        }
        assert!(hit);
    }

    /// Une boucle de biome est unique : changement A → B fait fondre A et
    /// démarrer B, puis A est retiré après 40 ticks (pas de cumul).
    #[test]
    fn biome_boucles_sans_cumul() {
        let mut b = BiomeAmbient::new();
        let mut rand_f = || 0.5;
        let mut rand_int = |_n: i32| 0;
        let mut light = |_x: i32, _y: i32, _z: i32| (15u8, 15u8);

        let a0 = b.tick(
            biome_a(),
            Some("ambient.basalt_deltas.loop"),
            None,
            None,
            &mut rand_f,
            &mut rand_int,
            &mut light,
            [0.0, 64.0, 0.0],
            65.62,
        );
        assert_eq!(a0.loops.len(), 1);
        assert!(a0.loops[0].start);
        for _ in 0..39 {
            b.tick(
                biome_a(),
                Some("ambient.basalt_deltas.loop"),
                None,
                None,
                &mut rand_f,
                &mut rand_int,
                &mut light,
                [0.0, 64.0, 0.0],
                65.62,
            );
        }
        // B : A commence à fondre, B démarre.
        let switch = b.tick(
            biome_b(),
            Some("ambient.crimson_forest.loop"),
            None,
            None,
            &mut rand_f,
            &mut rand_int,
            &mut light,
            [0.0, 64.0, 0.0],
            65.62,
        );
        let a = switch
            .loops
            .iter()
            .find(|l| l.biome == biome_a())
            .unwrap();
        let nb = switch
            .loops
            .iter()
            .find(|l| l.biome == biome_b())
            .unwrap();
        assert!(nb.start);
        // A était à fade = 40 : `fadeOut` plafonne à 40 puis le tick retire 1.
        assert_eq!(a.volume, 39.0 / 40.0, "A doit entamer son fondu au maximum");
        assert_eq!(nb.volume, 1.0 / 40.0);

        let mut a_stopped = false;
        for _ in 0..60 {
            let t = b.tick(
                biome_b(),
                Some("ambient.crimson_forest.loop"),
                None,
                None,
                &mut rand_f,
                &mut rand_int,
                &mut light,
                [0.0, 64.0, 0.0],
                65.62,
            );
            assert!(
                t.loops.iter().filter(|l| l.biome == biome_a()).count() <= 1,
                "deux boucles A simultanées"
            );
            if t.loops.iter().any(|l| l.biome == biome_a() && l.stop) {
                a_stopped = true;
            }
            assert!(t.loops.iter().any(|l| l.biome == biome_b()));
            // B ne redémarre jamais.
            assert!(!t.loops.iter().any(|l| l.biome == biome_b() && l.start));
        }
        assert!(a_stopped, "la boucle A n'a pas été arrêtée");
    }
}
