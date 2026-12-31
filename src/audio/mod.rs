// audio/mod.rs - Moteur audio spatialisé (sons Vanilla + musique)
//
// Le moteur joue les sons de `assets/minecraft/sounds/**` (fichiers `.ogg`
// extraits du JAR Vanilla, cf. `README.md` du dossier) et, si un fichier est
// absent, une **synthèse de secours** (`synth.rs`) pour conserver l'ambiance.
// Il est *best-effort* : sans périphérique, `AudioEngine::new()` renvoie `None`
// et le jeu continue en silence.
//
// ## Audio 3D (Vanilla `SoundEngine`)
// `set_listener(pos, yaw)` + `play_at(ev, pos)` :
//   - **atténuation** linéaire sur 16 blocs (`1 - d/16` bornée, c'est
//     `attenuation_distance` de `sounds.json`) — au-delà, le son n'est pas créé ;
//   - **panoramique** gauche/droite selon la direction relative
//     (`pan = sin(angle)`, `spatial.rs`) ;
//   - **pitch** appliqué tel quel (`SoundEngine.play` n'ajoute aucune
//     variation ; le hasard éventuel vient de l'appelant) ;
//   - les sons « relatifs » (`play_ui`) ne sont pas spatialisés, comme
//     `SimpleSoundInstance.forUI`.
//
// ## Volumes
// Les 10 curseurs `soundCategory.*` sont appliqués réellement
// (`CategoryVolumes::apply_options`, appelé par `App::apply_options`) : chaque
// son est routé vers sa catégorie (`SoundSpec::category`) et reçoit
// `volume(Vanilla) × catégorie × maître`. La musique suit
// `soundCategory_music` × maître (`MusicManager::set_volume`).
//
// ## Eau et lave
// `update_water(was, now, fast, pos)` joue l'éclaboussure, la sortie d'eau et
// met à jour l'état immergé ; `tick_ambient(world, …)` pilote, à 20 Hz, les
// sons d'ambiance Vanilla : `ambient.underwater.{enter,exit}` + boucle fondue
// sur 40 ticks + `.loop.additions[.rare|.ultra_rare]`, `ambient.cave`
// (`mood_sound` de biome), `additions_sound` et boucles `ambient_sound` en
// fondu croisé. La pluie (`weather.rain`/`.above`, `rainSoundTime`) est
// calculée par `render::weather::tick_rain_world_full` (état côté rendu) puis
// jouée via `AudioEngine::play_rain_sound`.
// Sous l'eau, tous les sons subissent un **filtre passe-bas** (1 500 Hz) —
// substitut documenté au filtre d'occlusion global d'OpenAL, `rodio` n'exposant
// pas de filtre par auditeur.
// La lave (`lava_ambient_at`, `lava_pop_at`, `lava_extinguish_at`) est
// **étouffée** par la synthèse (passe-bas très bas).
//
// ## Musique
// `tick_music(dt, in_menu)` avance le `MusicManager` (`music.rs`, port de
// `MusicManager` 1.20.1 : pistes aléatoires, silences Vanilla, coupe nette
// via `SoundManager.stop`, aucun fondu) ; `stop_music()` arrête immédiatement
// la piste en cours, `stop_music_now()` coupe et réinitialise le délai.
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

mod ambient;
mod footsteps;
mod music;
mod registry;
mod rng;
mod sound_type;
mod spatial;
mod synth;

pub use ambient::{
    AdditionsSettings, BiomeAmbient, BiomeAmbientActions, BiomeLoopTick, MoodPlay, MoodSettings,
    RainSoundKind, RainSoundPlay, RainSoundState, UnderwaterAddition, UnderwaterAmbient,
    UnderwaterTick, AMBIENT_FADE_TICKS, MAX_LIGHT_LEVEL, UNDERWATER_CHANCE,
    UNDERWATER_RARE_CHANCE, UNDERWATER_ULTRA_RARE_CHANCE,
};

pub use footsteps::{
    break_pitch, break_volume, fall_pitch, fall_volume, fluid, hit_pitch, hit_volume,
    player_hurt_sound,
    jukebox_disc_key, mob_event, place_pitch, place_volume, step_pitch, step_volume,
    water_transition, Fluid, MobSound, MobSoundAction, SoundEvent, SoundName, SoundSpec,
};
pub use music::{
    MusicCmd, MusicManager, MusicSituation, END_SILENCE_TICKS, GAME_SILENCE_TICKS,
    INITIAL_DELAY_TICKS, MENU_SILENCE_TICKS, MIN_VOLUME, TICKS_PER_SECOND,
};
pub use sound_type::{for_block as sound_type_for_block, for_name as sound_type_for_name};
pub use sound_type::{BlockAction, SoundType};
pub use registry::{sound_entries, sound_exists, sound_names, SoundEntry};
pub use spatial::{Listener, SpatialGain};
// Types publics référencés par les `SoundSpec` (synthèse de secours).
pub use synth::{Action as SynthAction, Material, Synth, SYNTH_SR};

use rng::Rng;
use spatial::PanSource;

/// Dossier des sons Vanilla (relatif au répertoire de travail, comme les
/// textures extraites par `assets.rs`).
pub const SOUNDS_DIR: &str = "./assets/minecraft/sounds";

/// Fréquence du filtre passe-bas appliqué quand l'oreille est sous l'eau.
pub const UNDERWATER_LOW_PASS_HZ: u32 = 1_500;

/// Gain effectif d'un son : `volume(catégorie) × volume(sons.json)`, borné à
/// `1.0` comme `SoundEngine.calculateVolume` (les sons à volume > 1, tonnerre
/// et explosion, ne saturent donc jamais).
pub fn sound_gain(category_gain: f32, volume: f32) -> f32 {
    (category_gain * volume).clamp(0.0, 1.0)
}

/// `SoundEngine.calculatePitch` : pitch effectif borné à `[0.5, 2.0]`.
pub fn clamp_pitch(pitch: f32) -> f32 {
    pitch.clamp(0.5, 2.0)
}

/// Ancienne famille de matériau (API conservée pour les appelants existants).
///
/// Depuis la table `SoundType`, préférer `sound_type_for_block(id)` et
/// `step_at`/`dig_at`/`place_at` : `SoundKind` ne distingue que quatre
/// familles approximatives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundKind {
    Grass,
    Stone,
    Wood,
    Generic,
}

impl SoundKind {
    /// Famille approximative équivalente d'un `SoundType` Vanilla.
    pub fn of(ty: SoundType) -> SoundKind {
        use synth::Material as M;
        match ty.synth {
            M::Plant | M::Water | M::Slime => SoundKind::Grass,
            M::Wood => SoundKind::Wood,
            M::Stone | M::Glass | M::Metal => SoundKind::Stone,
            // « Generic » correspond aux fichiers `dig/cloth*.ogg` (laine).
            _ => SoundKind::Generic,
        }
    }

    /// `SoundType` utilisé par l'API historique (`step`/`dig`/`place`).
    pub fn sound_type(self) -> SoundType {
        use sound_type as st;
        match self {
            SoundKind::Grass => st::GRASS,
            SoundKind::Stone => st::STONE,
            SoundKind::Wood => st::WOOD,
            SoundKind::Generic => st::WOOL, // fichiers `dig/cloth*` (Vanilla)
        }
    }
}

/// Détermine la famille sonore d'un bloc (API historique).
pub fn kind_for_block(id: u16) -> SoundKind {
    SoundKind::of(sound_type_for_block(id))
}

/// Catégories de son Vanilla (`SoundSource`) : chaque son est routé vers la
/// sienne et reçoit `gain × volume(catégorie) × volume(maître)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundCategory {
    Master,
    Music,
    Records,
    Weather,
    Blocks,
    Hostile,
    Neutral,
    Player,
    Ambient,
    Voice,
}

impl SoundCategory {
    /// Nom Vanilla (`SoundSource.getName`) : `record` (pas `records`).
    pub fn name(self) -> &'static str {
        match self {
            SoundCategory::Master => "master",
            SoundCategory::Music => "music",
            SoundCategory::Records => "record",
            SoundCategory::Weather => "weather",
            SoundCategory::Blocks => "block",
            SoundCategory::Hostile => "hostile",
            SoundCategory::Neutral => "neutral",
            SoundCategory::Player => "player",
            SoundCategory::Ambient => "ambient",
            SoundCategory::Voice => "voice",
        }
    }

    /// Catégorie d'un nom Vanilla (`SoundSource.values()`).
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "master" => SoundCategory::Master,
            "music" => SoundCategory::Music,
            "record" => SoundCategory::Records,
            "weather" => SoundCategory::Weather,
            "block" => SoundCategory::Blocks,
            "hostile" => SoundCategory::Hostile,
            "neutral" => SoundCategory::Neutral,
            "player" => SoundCategory::Player,
            "ambient" => SoundCategory::Ambient,
            "voice" => SoundCategory::Voice,
            _ => return None,
        })
    }

    /// Toutes les catégories, dans l'ordre de `SoundSource.values()`.
    pub const ALL: [SoundCategory; 10] = [
        SoundCategory::Master,
        SoundCategory::Music,
        SoundCategory::Records,
        SoundCategory::Weather,
        SoundCategory::Blocks,
        SoundCategory::Hostile,
        SoundCategory::Neutral,
        SoundCategory::Player,
        SoundCategory::Ambient,
        SoundCategory::Voice,
    ];
}

/// Volumes 0..1 des 10 catégories Vanilla (`soundCategory.*`), lus depuis les
/// options par `apply_options` (défauts Vanilla : 1.0 partout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategoryVolumes {
    master: f32,
    music: f32,
    records: f32,
    weather: f32,
    blocks: f32,
    hostile: f32,
    neutral: f32,
    player: f32,
    ambient: f32,
    voice: f32,
}

impl Default for CategoryVolumes {
    fn default() -> Self {
        Self {
            master: 1.0,
            music: 1.0,
            records: 1.0,
            weather: 1.0,
            blocks: 1.0,
            hostile: 1.0,
            neutral: 1.0,
            player: 1.0,
            ambient: 1.0,
            voice: 1.0,
        }
    }
}

impl CategoryVolumes {
    /// Lit les 10 curseurs de volume des options (`Opt::MasterVol`…`Opt::VoiceVol`).
    pub fn apply_options(&mut self, opts: &crate::options::OptionsState) {
        use crate::options::Opt;
        self.master = opts.get(Opt::MasterVol) as f32;
        self.music = opts.get(Opt::MusicVol) as f32;
        self.records = opts.get(Opt::RecordsVol) as f32;
        self.weather = opts.get(Opt::WeatherVol) as f32;
        self.blocks = opts.get(Opt::BlocksVol) as f32;
        self.hostile = opts.get(Opt::HostileVol) as f32;
        self.neutral = opts.get(Opt::NeutralVol) as f32;
        self.player = opts.get(Opt::PlayerVol) as f32;
        self.ambient = opts.get(Opt::AmbientVol) as f32;
        self.voice = opts.get(Opt::VoiceVol) as f32;
    }

    /// Volume de la catégorie (sans le maître ; maître = le maître lui-même).
    pub fn volume(&self, cat: SoundCategory) -> f32 {
        match cat {
            SoundCategory::Master => self.master,
            SoundCategory::Music => self.music,
            SoundCategory::Records => self.records,
            SoundCategory::Weather => self.weather,
            SoundCategory::Blocks => self.blocks,
            SoundCategory::Hostile => self.hostile,
            SoundCategory::Neutral => self.neutral,
            SoundCategory::Player => self.player,
            SoundCategory::Ambient => self.ambient,
            SoundCategory::Voice => self.voice,
        }
    }

    /// Volume effectif d'un son : catégorie × maître (Vanilla `SoundSource`).
    pub fn gain(&self, cat: SoundCategory) -> f32 {
        match cat {
            SoundCategory::Master => self.master,
            _ => self.volume(cat) * self.master,
        }
    }
}

/// Boucle nommée d'ambiance de biome (`BiomeAmbientSoundsHandler.LoopSoundInstance`).
/// Relative (non spatialisée), volume `gain(catégorie) × entry.volume × fade`.
struct NamedLoopSink {
    sink: Sink,
    entry_volume: f32,
    fade_volume: f32,
}

/// Son one-shot/continu suivi pour `/stopsound` (`SoundEngine` garde les
/// instances actives pour pouvoir couper par nom/catégorie).
struct TrackedSound {
    /// Identifiant sans namespace (`entity.cow.ambient`, `block.stone.break`).
    name: String,
    category: SoundCategory,
    sink: Sink,
}

/// Comparaison `/stopsound` (`SoundManager.stop` : `ResourceLocation` normalisé
/// `minecraft:` par défaut, catégorie optionnelle).
pub fn sound_matches_stop(
    stored_name: &str,
    stored_category: SoundCategory,
    category: Option<SoundCategory>,
    name: Option<&str>,
) -> bool {
    let cat_ok = category.is_none_or(|c| c == stored_category);
    let name_ok = match name {
        Some(wanted) => {
            let wanted = wanted.strip_prefix("minecraft:").unwrap_or(wanted);
            stored_name.strip_prefix("minecraft:").unwrap_or(stored_name) == wanted
        }
        None => true,
    };
    cat_ok && name_ok
}

fn normalize_sound_name(name: &str) -> String {
    name.strip_prefix("minecraft:").unwrap_or(name).to_string()
}

/// Échantillons PCM décodés partagés entre lectures (`Arc` : aucun décodage
/// Vorbis ni lecture disque sur le thread de jeu lors des relectures).
#[derive(Clone)]
struct CachedSamples {
    data: Arc<Vec<f32>>,
    channels: u16,
    sample_rate: u32,
}

impl CachedSamples {
    fn into_source(&self) -> SharedSamples {
        SharedSamples {
            data: Arc::clone(&self.data),
            pos: 0,
            channels: self.channels,
            sample_rate: self.sample_rate,
        }
    }
}

/// `Source` rodio lisant un tampon décodé partagé sans copie.
struct SharedSamples {
    data: Arc<Vec<f32>>,
    pos: usize,
    channels: u16,
    sample_rate: u32,
}

impl Iterator for SharedSamples {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        let sample = self.data.get(self.pos).copied()?;
        self.pos += 1;
        Some(sample)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.data.len().saturating_sub(self.pos);
        (remaining, Some(remaining))
    }
}

impl Source for SharedSamples {
    #[inline]
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    #[inline]
    fn channels(&self) -> u16 {
        self.channels
    }

    #[inline]
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        let remaining = self.data.len().saturating_sub(self.pos) as f64;
        let rate = self.sample_rate.max(1) as f64 * self.channels.max(1) as f64;
        Some(Duration::from_secs_f64(remaining / rate))
    }
}

/// Cache borné des sons d'effets décodés (~32 Mo d'échantillons f32 max).
/// Les gros fichiers dépassant le plafond restent décodés à la demande.
struct SampleCache {
    entries: HashMap<String, CachedSamples>,
    elems: usize,
}

const SAMPLE_CACHE_MAX_ELEMS: usize = 8_000_000;

impl SampleCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            elems: 0,
        }
    }

    /// Charge (ou relit) `SOUNDS_DIR/<rel>.ogg` en PCM f32. `None` si le
    /// fichier est absent ou illisible (l'appelant bascule sur la synthèse).
    fn get(&mut self, rel: &str) -> Option<CachedSamples> {
        if let Some(cached) = self.entries.get(rel) {
            return Some(cached.clone());
        }
        let path = Path::new(SOUNDS_DIR).join(format!("{rel}.ogg"));
        let file = File::open(path).ok()?;
        let decoder = Decoder::new(BufReader::new(file)).ok()?;
        let channels = decoder.channels();
        let sample_rate = decoder.sample_rate();
        if channels == 0 || sample_rate == 0 {
            return None;
        }
        let data: Vec<f32> = decoder.convert_samples::<f32>().collect();
        if data.is_empty() {
            return None;
        }
        let cached = CachedSamples {
            data: Arc::new(data),
            channels,
            sample_rate,
        };
        let len = cached.data.len();
        if len <= SAMPLE_CACHE_MAX_ELEMS {
            if self.elems + len > SAMPLE_CACHE_MAX_ELEMS {
                self.entries.clear();
                self.elems = 0;
            }
            self.elems += len;
            self.entries.insert(rel.to_string(), cached.clone());
        }
        Some(cached)
    }
}

/// Moteur audio. Créé par `new()` ; `None` (moteur absent) si aucun
/// périphérique n'est disponible.
pub struct AudioEngine {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    /// Volumes des catégories (`soundCategory.*`), mis à jour par `apply_options`.
    volumes: CategoryVolumes,
    /// Position/orientation de l'auditeur (joueur).
    listener: Listener,
    /// PRNG : variantes de fichiers, pistes de musique.
    rng: Rng,
    /// Oreille sous l'eau (`update_water`) : filtre passe-bas + ambiance.
    underwater: bool,
    /// Ambiance sous l'eau (boucle), pilotée par `set_underwater`.
    underwater_sink: Option<Sink>,
    /// Volume de fondu courant de la boucle sous-marine (`fade / 40`).
    underwater_loop_volume: f32,
    /// `UnderwaterAmbientSoundHandler` (additions + fondu de la boucle).
    underwater_ambient: ambient::UnderwaterAmbient,
    /// `BiomeAmbientSoundsHandler` (mood, additions, boucles de biome).
    biome_ambient: ambient::BiomeAmbient,
    /// Boucles d'ambiance de biome actives, une par `BiomeId` (fondu croisé).
    biome_loop_sinks: HashMap<crate::world::gen::biome::BiomeId, NamedLoopSink>,
    /// Musique (logique Vanilla, `music.rs`).
    music: MusicManager,
    /// Sink de la piste de musique en cours.
    music_sink: Option<Sink>,
    /// Sink du disque joué par un juke-box (`records/*`) : permet l'arrêt net
    /// à l'éjection ou en fin de morceau (`stop_jukebox`).
    jukebox_sink: Option<Sink>,
    /// Sons d'effets décodés mis en cache (évite les micro-freezes de
    /// décodage Vorbis sur le thread de jeu).
    samples: SampleCache,
    /// Compteur de sons joués (graine de synthèse).
    played: u32,
    /// Instances actives suivies (hors musique/jukebox/boucles d'ambiance),
    /// pour `/stopsound` ; purgées au fil de l'eau.
    tracked_sounds: Vec<TrackedSound>,
}

impl AudioEngine {
    /// Tente d'ouvrir le périphérique audio. Renvoie None en cas d'échec
    /// (pas de carte son, pas de serveur audio…) — le jeu ne doit pas planter.
    pub fn new() -> Option<Self> {
        // En tests/CI sans serveur audio, ALSA/PipeWire peut bloquer
        // indéfiniment dans `snd_pcm_prepare` (cf. dump gdb) au lieu de
        // renvoyer une erreur. Aucun test n'a besoin d'une vraie sortie :
        // on reste silencieux, comme le ferait `try_default() -> Err`.
        // `MC_NO_AUDIO` est posé par `.cargo/config.toml [env]` : il couvre
        // aussi les tests d'intégration, où `cfg!(test)` est faux dans la
        // crate compilée comme dépendance. `MC_AUDIO_TESTS=1` reste le seul
        // moyen de forcer une vraie sortie pendant les tests.
        if std::env::var("MC_AUDIO_TESTS").is_err()
            && (cfg!(test) || std::env::var("MC_NO_AUDIO").is_ok())
        {
            return None;
        }
        match OutputStream::try_default() {
            Ok((stream, handle)) => Some(Self {
                _stream: stream,
                handle,
                volumes: CategoryVolumes::default(),
                listener: Listener::default(),
                rng: Rng::new(0x51ED_2701),
                underwater: false,
                underwater_sink: None,
                underwater_loop_volume: 0.0,
                underwater_ambient: ambient::UnderwaterAmbient::new(),
                biome_ambient: ambient::BiomeAmbient::new(),
                biome_loop_sinks: HashMap::new(),
                music: MusicManager::discover(Path::new(SOUNDS_DIR)),
                music_sink: None,
                jukebox_sink: None,
                samples: SampleCache::new(),
                played: 0,
                tracked_sounds: Vec::new(),
            }),
            Err(_) => None,
        }
    }

    /// Applique les 10 curseurs de volume des options (appelé par
    /// `App::apply_options`) — la musique suit `soundCategory_music` × maître.
    pub fn apply_options(&mut self, opts: &crate::options::OptionsState) {
        self.volumes.apply_options(opts);
        self.set_music_volume(self.volumes.gain(SoundCategory::Music));
    }

    /// Règle le volume effectif de la musique (`soundCategory_music` × maître)
    /// et l'applique immédiatement à la piste en cours.
    pub fn set_music_volume(&mut self, volume: f32) {
        self.music.set_volume(volume);
        if let Some(sink) = &self.music_sink {
            sink.set_volume(self.music.volume() * self.music.current_volume());
        }
        if let Some(sink) = &self.underwater_sink {
            let spec = SoundEvent::UnderwaterLoop.spec();
            sink.set_volume(
                sound_gain(self.volumes.gain(spec.category), spec.volume)
                    * self.underwater_loop_volume,
            );
        }
        let ambient_gain = self.volumes.gain(SoundCategory::Ambient);
        for loop_sink in self.biome_loop_sinks.values() {
            loop_sink
                .sink
                .set_volume(ambient_gain * loop_sink.entry_volume * loop_sink.fade_volume);
        }
    }

    // ── Auditeur et lecture spatialisée ──────────────────────────────────────

    /// Position/orientation de l'auditeur (`pos` = yeux, `yaw` en degrés,
    /// convention caméra : `avant = (cos yaw, 0, sin yaw)`).
    pub fn set_listener(&mut self, pos: [f32; 3], yaw: f32) {
        self.listener = Listener { pos, yaw };
    }

    /// Auditeur courant (position + yaw).
    pub fn listener(&self) -> Listener {
        self.listener
    }

    /// Oreille sous l'eau (`update_water`) : filtre passe-bas + ambiance.
    pub fn is_underwater(&self) -> bool {
        self.underwater
    }

    /// Joue un son **spatialisé** à `pos` (atténuation 16 blocs + panoramique).
    ///
    /// Les sons relatifs (UI) sont joués par [`AudioEngine::play_ui`].
    pub fn play_at(&mut self, ev: SoundEvent, pos: [f32; 3]) {
        self.play_varied(ev, Some(pos), 1.0, 1.0);
    }

    /// Joue un son spatialisé avec les **multiplicateurs d'instance** Vanilla
    /// (`SoundInstance.getVolume()` / `getPitch()`) : `volume` s'ajoute au
    /// volume de l'entrée `sounds.json` et `pitch` multiplie son pitch.
    ///
    /// Utilisé par `FishingRodItem.use` (lancer volume 0,5, remontée 1,0, pitch
    /// `0,4 / (rand × 0,4 + 0,8)`).
    pub fn play_at_varied(
        &mut self,
        ev: SoundEvent,
        pos: [f32; 3],
        volume: f32,
        pitch: f32,
    ) {
        self.play_varied(ev, Some(pos), volume, pitch);
    }

    /// Compteur de sons réellement joués (`SoundEngine`), utile aux tests et
    /// au diagnostic.
    pub fn played_count(&self) -> u32 {
        self.played
    }

    /// Joue un son **non spatialisé** (menus, sons relatifs Vanilla
    /// `Attenuation.NONE`), au plein volume de sa catégorie.
    pub fn play_ui(&mut self, ev: SoundEvent) {
        self.play_varied(ev, None, 1.0, 1.0);
    }

    /// Pas d'un bloc (`SoundType` résolu par l'appelant).
    pub fn step_at(&mut self, ty: SoundType, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_type(ty, BlockAction::Step), pos);
    }

    /// Joue une action de bloc par **id** (casse, coup, pas, pose) : raccourci
    /// de `play_at(SoundEvent::of_block(id, action), pos)`.
    pub fn play_block(&mut self, id: u16, action: BlockAction, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_block(id, action), pos);
    }

    /// Purge les instances terminées de la liste suivie.
    fn prune_tracked_sounds(&mut self) {
        self.tracked_sounds.retain(|s| !s.sink.empty());
    }

    /// `/stopsound <targets> [<source>] [<sound>]` : coupe les sons actifs
    /// correspondant à la catégorie et/ou au nom (`SoundManager.stop`), y
    /// compris musique, disque et boucles d'ambiance. Renvoie le nombre
    /// d'instances suivies effectivement coupées.
    pub fn stop_sounds(
        &mut self,
        category: Option<SoundCategory>,
        name: Option<&str>,
    ) -> usize {
        self.prune_tracked_sounds();
        let mut stopped = 0usize;
        let mut kept = Vec::new();
        for sound in self.tracked_sounds.drain(..) {
            if sound_matches_stop(&sound.name, sound.category, category, name) {
                sound.sink.stop();
                stopped += 1;
            } else {
                kept.push(sound);
            }
        }
        self.tracked_sounds = kept;
        let name_ok = |prefixes: &[&str]| match name {
            None => true,
            Some(n) => {
                let n = n.strip_prefix("minecraft:").unwrap_or(n);
                prefixes.iter().any(|p| n == *p || n.starts_with(p))
            }
        };
        if category.is_none() || category == Some(SoundCategory::Music) {
            if name_ok(&["music.", "music"]) {
                self.stop_music();
                stopped += 1;
            }
        }
        if category.is_none() || category == Some(SoundCategory::Records) {
            if name_ok(&["music_disc.", "records.", "record."]) {
                self.stop_jukebox();
                stopped += 1;
            }
        }
        if category.is_none() || category == Some(SoundCategory::Ambient) {
            if name.is_none() {
                for (_, loop_sink) in self.biome_loop_sinks.drain() {
                    loop_sink.sink.stop();
                    stopped += 1;
                }
                if let Some(sink) = self.underwater_sink.take() {
                    sink.stop();
                    stopped += 1;
                }
                self.underwater_loop_volume = 0.0;
            }
        }
        stopped
    }

    /// Nombre d'instances suivies encore actives (diagnostic/tests).
    pub fn tracked_sound_count(&mut self) -> usize {
        self.prune_tracked_sounds();
        self.tracked_sounds.len()
    }

    /// Joue un son **nommé** du registre `sounds.json` (`/playsound`).
    ///
    /// Vanilla envoie un `ClientboundSoundPacket` ; le client résout l'événement
    /// via `sounds.json` puis applique le volume/pitch de la commande. Ici :
    ///   - variante tirée au poids parmi les fichiers de l'entrée ;
    ///   - volume effectif = `volume(catégorie) × packet.volume × entry.volume`
    ///     borné à 1 (`SoundEngine.calculateVolume`) ;
    ///   - atténuation linéaire sur `16 × max(volume, 1)` blocs (Vanilla
    ///     `SoundEvent.getRange`) + panoramique ;
    ///   - pitch = `packet.pitch × entry.pitch` (aucune variation ajoutée par
    ///     le moteur, comme `SoundEngine.play`).
    ///
    /// Renvoie `false` si l'événement est inconnu, hors de portée, muet ou si
    /// aucun fichier `.ogg` n'est présent.
    pub fn play_named(
        &mut self,
        name: &str,
        category: SoundCategory,
        pos: [f32; 3],
        volume: f32,
        pitch: f32,
    ) -> bool {
        let entries = registry::sound_entries(name);
        if entries.is_empty() {
            return false;
        }

        // Tirage pondéré de la variante (`sounds.json` `weight`).
        let total: usize = entries.iter().map(|e| e.weight.max(1) as usize).sum();
        let mut pick = self.rng.below(total.max(1));
        let mut chosen = &entries[0];
        for entry in entries {
            let weight = entry.weight.max(1) as usize;
            if pick < weight {
                chosen = entry;
                break;
            }
            pick -= weight;
        }

        // `SoundEngine.play` : `f1 = max(volume_instance, 1) ×
        // attenuation_distance`, atténuation linéaire sur `f1`.
        let instance_volume = volume * chosen.volume;
        let range = chosen.attenuation_distance * instance_volume.max(1.0);
        let distance = spatial::distance(self.listener.pos, pos);
        if distance >= range {
            return false;
        }
        let attenuation = (1.0 - distance / range).clamp(0.0, 1.0);
        let (left, right) = spatial::stereo_gains(spatial::pan(self.listener, pos));
        let (left, right) = (left * attenuation, right * attenuation);

        let gain = sound_gain(self.volumes.gain(category), instance_volume);
        if gain <= 0.0 {
            return false;
        }
        // Vanilla (`SoundEngine.play`) borne le pitch final à `[0.5, 2.0]`.
        let pitch = clamp_pitch(pitch * chosen.pitch);
        let Some(cached) = self.samples.get(&chosen.name) else {
            return false;
        };
        let source: Box<dyn Source<Item = f32> + Send> = Box::new(cached.into_source());
        let source: Box<dyn Source<Item = f32> + Send> = Box::new(source.speed(pitch));
        let source: Box<dyn Source<Item = f32> + Send> = if self.underwater {
            Box::new(source.low_pass(UNDERWATER_LOW_PASS_HZ))
        } else {
            source
        };
        let source = PanSource::new(source, left, right);
        let Ok(sink) = Sink::try_new(&self.handle) else {
            return false;
        };
        sink.set_volume(gain);
        sink.append(source);
        self.prune_tracked_sounds();
        self.tracked_sounds.push(TrackedSound {
            name: normalize_sound_name(name),
            category,
            sink,
        });
        true
    }

    /// Joue un son **nommé** non spatialisé (`Attenuation.NONE`), variante
    /// tirée au poids dans `sounds.json`. Utilisé par les `SubSound` sous-marins
    /// et `SimpleSoundInstance.forLocalAmbience` (additions de biome).
    pub fn play_named_relative(
        &mut self,
        name: &str,
        category: SoundCategory,
        volume: f32,
        pitch: f32,
    ) -> bool {
        let entries = registry::sound_entries(name);
        if entries.is_empty() {
            return false;
        }
        let total: usize = entries.iter().map(|e| e.weight.max(1) as usize).sum();
        let mut pick = self.rng.below(total.max(1));
        let mut chosen = &entries[0];
        for entry in entries {
            let weight = entry.weight.max(1) as usize;
            if pick < weight {
                chosen = entry;
                break;
            }
            pick -= weight;
        }
        let gain = sound_gain(self.volumes.gain(category), volume * chosen.volume);
        if gain <= 0.0 {
            return false;
        }
        let Some(cached) = self.samples.get(&chosen.name) else {
            return false;
        };
        let source: Box<dyn Source<Item = f32> + Send> = Box::new(cached.into_source());
        let source: Box<dyn Source<Item = f32> + Send> =
            Box::new(source.speed(clamp_pitch(pitch * chosen.pitch)));
        let source: Box<dyn Source<Item = f32> + Send> = if self.underwater {
            Box::new(source.low_pass(UNDERWATER_LOW_PASS_HZ))
        } else {
            source
        };
        let Ok(sink) = Sink::try_new(&self.handle) else {
            return false;
        };
        sink.set_volume(gain);
        sink.append(source);
        self.prune_tracked_sounds();
        self.tracked_sounds.push(TrackedSound {
            name: normalize_sound_name(name),
            category,
            sink,
        });
        true
    }

    /// Démarre une boucle nommée relative (`ambient_sound` de biome), variante
    /// tirée au poids dans `sounds.json`. Volume initial 0 : l'appelant applique
    /// le fondu (`fade / 40`).
    fn start_named_loop(&mut self, name: &str) -> Option<NamedLoopSink> {
        let entries = registry::sound_entries(name);
        if entries.is_empty() {
            return None;
        }
        let total: usize = entries.iter().map(|e| e.weight.max(1) as usize).sum();
        let mut pick = self.rng.below(total.max(1));
        let mut chosen = &entries[0];
        for entry in entries {
            let weight = entry.weight.max(1) as usize;
            if pick < weight {
                chosen = entry;
                break;
            }
            pick -= weight;
        }
        let cached = self.samples.get(&chosen.name)?;
        let source: Box<dyn Source<Item = f32> + Send> = Box::new(cached.into_source());
        let source: Box<dyn Source<Item = f32> + Send> =
            Box::new(source.speed(clamp_pitch(chosen.pitch)));
        let source: Box<dyn Source<Item = f32> + Send> = if self.underwater {
            Box::new(source.low_pass(UNDERWATER_LOW_PASS_HZ))
        } else {
            source
        };
        let sink = Sink::try_new(&self.handle).ok()?;
        sink.set_volume(0.0);
        sink.append(source.repeat_infinite());
        Some(NamedLoopSink {
            sink,
            entry_volume: chosen.volume,
            fade_volume: 0.0,
        })
    }

    /// Pas sur le bloc `id` (résolution du `SoundType` incluse).
    pub fn step_block(&mut self, id: u16, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_block(id, BlockAction::Step), pos);
    }

    /// Coup pendant le minage (mêmes fichiers que les pas, Vanilla
    /// `block.<type>.hit`).
    pub fn hit_at(&mut self, ty: SoundType, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_type(ty, BlockAction::Hit), pos);
    }

    /// Coup de minage sur le bloc `id`.
    pub fn hit_block(&mut self, id: u16, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_block(id, BlockAction::Hit), pos);
    }

    /// Casse d'un bloc (`SoundType` résolu par l'appelant).
    pub fn dig_at(&mut self, ty: SoundType, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_type(ty, BlockAction::Break), pos);
    }

    /// Casse du bloc `id`.
    pub fn dig_block(&mut self, id: u16, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_block(id, BlockAction::Break), pos);
    }

    /// Pose d'un bloc (`SoundType` résolu par l'appelant).
    pub fn place_at(&mut self, ty: SoundType, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_type(ty, BlockAction::Place), pos);
    }

    /// Pose du bloc `id`.
    pub fn place_block(&mut self, id: u16, pos: [f32; 3]) {
        self.play_at(SoundEvent::of_block(id, BlockAction::Place), pos);
    }

    // ── Eau et lave ─────────────────────────────────────────────────────────

    /// Éclaboussure (`fast` = variante « grande vitesse », Vanilla
    /// `entity.player.splash.high_speed`).
    pub fn splash_at(&mut self, pos: [f32; 3], fast: bool) {
        let ev = if fast {
            SoundEvent::HeavySplash
        } else {
            SoundEvent::Splash
        };
        self.play_at(ev, pos);
    }

    /// Nage (jouée à répétition pendant la nage, `entity.player.swim`).
    pub fn swim_at(&mut self, pos: [f32; 3]) {
        self.play_at(SoundEvent::Swim, pos);
    }

    /// Entrée/sortie d'eau : joue l'éclaboussure ou la sortie puis met à jour
    /// l'ambiance sous l'eau (`set_underwater`).
    pub fn update_water(&mut self, was_in_water: bool, in_water: bool, fast: bool, pos: [f32; 3]) {
        if let Some(ev) = water_transition(was_in_water, in_water, fast) {
            self.play_at(ev, pos);
        }
        self.set_underwater(in_water);
    }

    /// Active/désactive l'oreille sous l'eau : filtre passe-bas des sons et
    /// boucle `ambient.underwater.loop`. Le fondu de 40 ticks et les sons
    /// `.enter`/`.exit` sont pilotés par [`AudioEngine::tick_ambient`] (comme
    /// `LocalPlayer.updateIsUnderwater` + `UnderwaterAmbientSoundInstance`).
    pub fn set_underwater(&mut self, on: bool) {
        self.underwater = on;
    }

    /// Joue un son produit par `LevelRenderer.tickRain`
    /// (`render::weather::tick_rain_world_full`) : `weather.rain` (0.2, pitch
    /// 1.0) ou `weather.rain.above` (0.1, pitch 0.5), catégorie `WEATHER`,
    /// `playLocalSound` au centre du bloc (`BlockPos + 0.5`).
    pub fn play_rain_sound(&mut self, play: ambient::RainSoundPlay) {
        self.play_named(
            play.name(),
            SoundCategory::Weather,
            [
                play.pos[0] as f32 + 0.5,
                play.pos[1] as f32 + 0.5,
                play.pos[2] as f32 + 0.5,
            ],
            play.volume(),
            play.pitch(),
        );
    }

    /// Tick des **sons d'ambiance Vanilla** (20 Hz), à appeler une fois par
    /// tick de jeu quand le monde est chargé.
    ///
    /// - sous l'eau : entrée/sortie, boucle fondue sur 40 ticks, additions
    ///   (`ambient.underwater.loop.additions[.rare|.ultra_rare]`) ;
    /// - biome : boucle `ambient_sound` en fondu croisé, `mood_sound`
    ///   (`ambient.cave`) et `additions_sound`.
    ///
    /// `feet`/`eye` = position du joueur (pieds pour
    /// `BiomeAmbientSoundsHandler`/`playLocalSound`, yeux pour le test
    /// `isEyeInFluid(WATER)`).
    pub fn tick_ambient(
        &mut self,
        world: &crate::world::world::World,
        feet: [f32; 3],
        eye: [f32; 3],
    ) {
        use crate::world::gen::dimension::Dimension;

        // ── Sous l'eau (`LocalPlayer.isUnderWater` = œil dans l'eau) ───────
        let eye_state = world.get_state_world(
            eye[0].floor() as i32,
            eye[1].floor() as i32,
            eye[2].floor() as i32,
        );
        let underwater = crate::world::fluid::fluid_of_state(eye_state)
            == Some(crate::world::fluid::FluidKind::Water);
        let roll = self.rng.next_f32();
        let under = self.underwater_ambient.tick(underwater, roll);
        self.underwater = underwater;
        if under.enter {
            self.play_named(
                "ambient.underwater.enter",
                SoundCategory::Ambient,
                feet,
                1.0,
                1.0,
            );
        }
        if under.exit {
            self.play_named(
                "ambient.underwater.exit",
                SoundCategory::Ambient,
                feet,
                1.0,
                1.0,
            );
        }
        if let Some(addition) = under.addition {
            let name = match addition {
                ambient::UnderwaterAddition::Normal => "ambient.underwater.loop.additions",
                ambient::UnderwaterAddition::Rare => "ambient.underwater.loop.additions.rare",
                ambient::UnderwaterAddition::UltraRare => {
                    "ambient.underwater.loop.additions.ultra_rare"
                }
            };
            self.play_named_relative(name, SoundCategory::Ambient, 1.0, 1.0);
        }
        if under.loop_start && self.underwater_sink.is_none() {
            let spec = SoundEvent::UnderwaterLoop.spec();
            if let Ok(sink) = Sink::try_new(&self.handle) {
                let src = match self.open_sample(spec.files) {
                    Some(file) => file,
                    None => Box::new(synth::render(spec.synth, 0x5EED_1234)),
                };
                let src = src.low_pass(UNDERWATER_LOW_PASS_HZ).repeat_infinite();
                sink.set_volume(0.0);
                sink.append(src);
                self.underwater_sink = Some(sink);
            }
        }
        self.underwater_loop_volume = under.loop_volume;
        if let Some(sink) = &self.underwater_sink {
            let spec = SoundEvent::UnderwaterLoop.spec();
            sink.set_volume(
                sound_gain(self.volumes.gain(spec.category), spec.volume) * under.loop_volume,
            );
        }
        if under.loop_stop {
            if let Some(sink) = self.underwater_sink.take() {
                sink.stop();
            }
        }

        // ── Biome (`BiomeAmbientSoundsHandler`) ────────────────────────────
        let seed = world.generator.seed();
        let bx = feet[0].floor() as i32;
        let by = feet[1].floor() as i32;
        let bz = feet[2].floor() as i32;
        let Some(biome_id) = crate::world::gen::worldgen_biome_at_fiddled(seed, bx, by, bz)
        else {
            return;
        };
        let Some(biome) = crate::world::gen::biome::biome(biome_id) else {
            return;
        };
        let mood = biome
            .effects
            .mood_sound
            .as_ref()
            .and_then(ambient::MoodSettings::from_json);
        let additions = biome
            .effects
            .additions_sound
            .as_ref()
            .and_then(ambient::AdditionsSettings::from_json);

        // Tirages audio (le `level.random` partagé de Vanilla n'est pas exposé).
        let rng = std::cell::Cell::new(self.rng);
        let mut rand_f = || {
            let mut r = rng.get();
            let v = r.next_f32();
            rng.set(r);
            v
        };
        let mut rand_int = |n: i32| {
            if n <= 0 {
                return 0;
            }
            let mut r = rng.get();
            let v = (r.next_u32() % n as u32) as i32;
            rng.set(r);
            v
        };
        let mut light = |x: i32, y: i32, z: i32| {
            let packed = world.get_light_world(x, y, z);
            (
                crate::world::chunk::light::sky_light_of(packed),
                crate::world::chunk::light::block_light_of(packed),
            )
        };
        let actions = self.biome_ambient.tick(
            biome_id,
            biome.effects.ambient_sound.as_deref(),
            mood.as_ref(),
            additions.as_ref(),
            &mut rand_f,
            &mut rand_int,
            &mut light,
            [feet[0] as f64, feet[1] as f64, feet[2] as f64],
            eye[1] as f64,
        );
        self.rng = rng.get();

        for loop_tick in actions.loops {
            if loop_tick.start && !self.biome_loop_sinks.contains_key(&loop_tick.biome) {
                let name = crate::world::gen::biome::biome(loop_tick.biome)
                    .and_then(|b| b.effects.ambient_sound.as_deref());
                if let Some(name) = name {
                    if let Some(sink) = self.start_named_loop(name) {
                        self.biome_loop_sinks.insert(loop_tick.biome, sink);
                    }
                }
            }
            if let Some(sink) = self.biome_loop_sinks.get_mut(&loop_tick.biome) {
                sink.fade_volume = loop_tick.volume;
                let gain = self.volumes.gain(SoundCategory::Ambient);
                sink.sink
                    .set_volume(gain * sink.entry_volume * loop_tick.volume);
            }
            if loop_tick.stop {
                if let Some(sink) = self.biome_loop_sinks.remove(&loop_tick.biome) {
                    sink.sink.stop();
                }
            }
        }
        if let Some(addition) = actions.addition {
            self.play_named_relative(&addition, SoundCategory::Ambient, 1.0, 1.0);
        }
        if let Some(mood) = actions.mood {
            self.play_named(&mood.sound, SoundCategory::Ambient, mood.position, 1.0, 1.0);
        }
    }

    /// Ambiance d'eau (`block.water.ambient`, jouée ponctuellement comme
    /// `LiquidBlock.animateTick` en Vanilla).
    pub fn water_ambient_at(&mut self, pos: [f32; 3]) {
        self.play_at(SoundEvent::WaterAmbient, pos);
    }

    /// Ambiance de lave (`block.lava.ambient`, étouffée).
    pub fn lava_ambient_at(&mut self, pos: [f32; 3]) {
        self.play_at(SoundEvent::LavaAmbient, pos);
    }

    /// Pop de lave (`block.lava.pop`).
    pub fn lava_pop_at(&mut self, pos: [f32; 3]) {
        self.play_at(SoundEvent::LavaPop, pos);
    }

    /// Extinction de lave (`block.lava.extinguish` → `random/fizz`).
    pub fn lava_extinguish_at(&mut self, pos: [f32; 3]) {
        self.play_at(SoundEvent::LavaExtinguish, pos);
    }

    // ── API historique (sons de blocs sans position) ─────────────────────────

    /// Bruit de pas au niveau de l'auditeur (API historique).
    pub fn step(&mut self, kind: SoundKind) {
        let pos = self.listener.pos;
        self.step_at(kind.sound_type(), pos);
    }

    /// Casse de bloc (API historique).
    pub fn dig(&mut self, kind: SoundKind) {
        let pos = self.listener.pos;
        self.dig_at(kind.sound_type(), pos);
    }

    /// Pose de bloc (API historique).
    pub fn place(&mut self, kind: SoundKind) {
        let pos = self.listener.pos;
        self.place_at(kind.sound_type(), pos);
    }

    // ── Musique ─────────────────────────────────────────────────────────────

    /// `MusicManager.isPlayingMusic` : une piste de cet événement `sounds.json`
    /// est en cours (`music.under_water`, `music.dragon`…).
    pub fn is_playing_music_event(&self, event: &str) -> bool {
        self.music.is_playing_event(event)
    }

    /// Avance la musique de `dt` secondes : `MusicManager::tick` puis
    /// exécution de la commande (`music.rs`). À appeler une fois par frame.
    /// Musique situationnelle (`MusicSituations` : menu, jeu, créatif,
    /// sous l'eau, End).
    pub fn tick_music_situation(
        &mut self,
        dt: f32,
        situation: MusicSituation,
    ) {
        match self.music.tick_situation(dt, situation) {
            MusicCmd::None => {}
            MusicCmd::Play(path, track_volume) => self.start_music(&path, track_volume),
            // `SoundManager.stop(currentMusic)` : coupe immédiate, aucun fondu
            // en 1.20.1.
            MusicCmd::Stop => {
                if let Some(sink) = self.music_sink.take() {
                    sink.stop();
                }
            }
        }
        if let Some(sink) = &self.music_sink {
            if sink.empty() {
                self.music_sink = None;
                self.music.notify_finished();
            }
        }
    }

    pub fn tick_music(&mut self, dt: f32, in_menu: bool) {
        match self.music.tick(dt, in_menu) {
            MusicCmd::None => {}
            MusicCmd::Play(path, track_volume) => self.start_music(&path, track_volume),
            // `SoundManager.stop(currentMusic)` : coupe immédiate (1.20.1).
            MusicCmd::Stop => {
                if let Some(sink) = self.music_sink.take() {
                    sink.stop();
                }
            }
        }
        // Piste terminée (sink vidé) : retour au silence avant la suivante.
        if let Some(sink) = &self.music_sink {
            if sink.empty() {
                self.music_sink = None;
                self.music.notify_finished();
            }
        }
    }

    /// Arrête la musique immédiatement (`MusicManager.stopPlaying()` :
    /// `SoundManager.stop` coupe le canal, aucun fondu en 1.20.1).
    pub fn stop_music(&mut self) {
        if self.music.stop() == MusicCmd::Stop {
            if let Some(sink) = self.music_sink.take() {
                sink.stop();
            }
        }
    }

    /// Coupe le disque en cours du juke-box (`levelEvent 1011` / fin de
    /// morceau).
    pub fn stop_jukebox(&mut self) {
        if let Some(sink) = self.jukebox_sink.take() {
            sink.stop();
        }
    }

    /// Coupe **tous** les sons (musique, boucles de biome, sous-marin, disque,
    /// one-shots) lors d'un retour au titre ou d'un changement de monde.
    /// Les one-shots ne sont pas suivis par sink : recréer la sortie audio
    /// les coupe tous proprement.
    pub fn stop_all(&mut self) {
        self.stop_music_now();
        self.stop_jukebox();
        for sound in self.tracked_sounds.drain(..) {
            sound.sink.stop();
        }
        for (_, named) in self.biome_loop_sinks.drain() {
            named.sink.stop();
        }
        if let Some(sink) = self.underwater_sink.take() {
            sink.stop();
        }
        self.underwater = false;
        self.underwater_loop_volume = 0.0;
        self.underwater_ambient = ambient::UnderwaterAmbient::default();
        if let Ok((stream, handle)) = OutputStream::try_default() {
            self._stream = stream;
            self.handle = handle;
        }
    }

    /// Coupe la musique immédiatement (sans fondu) et repart au silence
    /// initial (changement de monde, menu principal…).
    pub fn stop_music_now(&mut self) {
        if let Some(sink) = self.music_sink.take() {
            sink.stop();
        }
        self.music.reset();
    }

    /// Gestionnaire de musique (diagnostic : pistes en cours, silence restant).
    pub fn music(&self) -> &MusicManager {
        &self.music
    }

    // ── Interne ─────────────────────────────────────────────────────────────

    /// Joue un événement : catégorie, atténuation, panoramique, pitch,
    /// fichier réel ou synthèse.
    fn play_varied(
        &mut self,
        ev: SoundEvent,
        pos: Option<[f32; 3]>,
        volume_scale: f32,
        pitch_scale: f32,
    ) {
        let spec = ev.spec();
        if spec.files.is_empty() && spec.synth.is_silent() {
            return;
        }
        let is_jukebox_disc = matches!(ev, SoundEvent::JukeboxDisc(_));
        // Variation Vanilla de l'appelant (`SoundInstance.getVolume/Pitch`) :
        // plages tirées avant le gain (les portes/coffres, voix, explosions…).
        let volume = self
            .rng
            .range(spec.volume_range.0, spec.volume_range.1)
            * volume_scale;
        let gain = sound_gain(self.volumes.gain(spec.category), volume);
        if gain <= 0.0 {
            return;
        }

        // Atténuation + panoramique (sons relatifs : plein volume, centrés).
        // `SoundEngine.play` : portée `max(volume, 1) × attenuation_distance`.
        let (left, right) = match pos {
            Some(p) if spec.positional => {
                let range = spec.attenuation_distance * volume.max(1.0);
                let g = spatial::spatial_gain_with(self.listener, p, range);
                if g.is_inaudible() {
                    return; // hors de portée (Vanilla : aucun son créé)
                }
                (g.left, g.right)
            }
            _ => (1.0, 1.0),
        };

        // `SoundEngine.calculatePitch` borne le pitch final à `[0.5, 2.0]`.
        let pitch = clamp_pitch(self.rng.range(spec.pitch_range.0, spec.pitch_range.1) * pitch_scale);

        self.played = self.played.wrapping_add(1);
        let seed = self.played.wrapping_mul(2_654_435_761);
        let source: Box<dyn Source<Item = f32> + Send> = match self.open_sample(spec.files) {
            Some(file) => file,
            None => Box::new(synth::render(spec.synth, seed)),
        };
        let source: Box<dyn Source<Item = f32> + Send> = Box::new(source.speed(pitch));
        // Oreille sous l'eau : passe-bas (Vanilla filtre la sortie complète).
        let source: Box<dyn Source<Item = f32> + Send> = if self.underwater {
            Box::new(source.low_pass(UNDERWATER_LOW_PASS_HZ))
        } else {
            source
        };
        let source = PanSource::new(source, left, right);

        let Ok(sink) = Sink::try_new(&self.handle) else {
            return;
        };
        sink.set_volume(gain);
        if spec.looping {
            sink.append(source.repeat_infinite());
        } else {
            sink.append(source);
        }
        if is_jukebox_disc {
            if let Some(old) = self.jukebox_sink.take() {
                old.stop();
            }
            self.jukebox_sink = Some(sink);
        } else {
            self.prune_tracked_sounds();
            self.tracked_sounds.push(TrackedSound {
                name: normalize_sound_name(&spec.name.to_string()),
                category: spec.category,
                sink,
            });
        }
    }

    /// Ouvre un fichier `.ogg` réel : variante aléatoire parmi celles de
    /// `sounds.json` (`dig/stone1`…`dig/stone4`). `None` si le dossier
    /// `assets/minecraft/sounds/` ne contient pas le fichier (→ synthèse).
    fn open_sample(
        &mut self,
        files: &'static [&'static str],
    ) -> Option<Box<dyn Source<Item = f32> + Send>> {
        if files.is_empty() {
            return None;
        }
        let pick = self.rng.below(files.len());
        let cached = self.samples.get(files[pick])?;
        Some(Box::new(cached.into_source()))
    }

    /// Ouvre une piste de musique (volume et fondu gérés par l'appelant).
    fn start_music(&mut self, path: &Path, track_volume: f32) {
        // Remplace la piste en cours sans toucher à l'état du gestionnaire.
        if let Some(sink) = self.music_sink.take() {
            sink.stop();
        }
        let Ok(file) = File::open(path) else {
            self.music.notify_finished();
            return;
        };
        let Ok(decoder) = Decoder::new(BufReader::new(file)) else {
            self.music.notify_finished();
            return;
        };
        let Ok(sink) = Sink::try_new(&self.handle) else {
            self.music.notify_finished();
            return;
        };
        // Volume effectif × volume de l'entrée `sounds.json` (0.4 pour
        // certaines pistes de `music.game`).
        sink.set_volume(self.music.volume() * track_volume.clamp(0.0, 1.0));
        sink.append(decoder.convert_samples::<f32>());
        self.music_sink = Some(sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::synth::Material;
    use crate::options::{Opt, OptionsState};

    /// Les 10 curseurs de volume sont réellement lus depuis les options et
    /// routés vers la bonne catégorie ; le gain effectif = catégorie × maître.
    #[test]
    fn volumes_des_dix_curseurs() {
        let mut s = OptionsState::default();
        s.set(Opt::MasterVol, 0.5);
        s.set(Opt::MusicVol, 0.1);
        s.set(Opt::RecordsVol, 0.2);
        s.set(Opt::WeatherVol, 0.3);
        s.set(Opt::BlocksVol, 0.4);
        s.set(Opt::HostileVol, 0.6);
        s.set(Opt::NeutralVol, 0.7);
        s.set(Opt::PlayerVol, 0.8);
        s.set(Opt::AmbientVol, 0.9);
        s.set(Opt::VoiceVol, 0.25);

        let mut v = CategoryVolumes::default();
        v.apply_options(&s);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(close(v.volume(SoundCategory::Master), 0.5));
        assert!(close(v.volume(SoundCategory::Music), 0.1));
        assert!(close(v.volume(SoundCategory::Records), 0.2));
        assert!(close(v.volume(SoundCategory::Weather), 0.3));
        assert!(close(v.volume(SoundCategory::Blocks), 0.4));
        assert!(close(v.volume(SoundCategory::Hostile), 0.6));
        assert!(close(v.volume(SoundCategory::Neutral), 0.7));
        assert!(close(v.volume(SoundCategory::Player), 0.8));
        assert!(close(v.volume(SoundCategory::Ambient), 0.9));
        assert!(close(v.volume(SoundCategory::Voice), 0.25));

        // Le maître multiplie toutes les catégories (sons de blocs : pas/casse/pose).
        assert!(close(v.gain(SoundCategory::Blocks), 0.2));
        assert!(close(v.gain(SoundCategory::Music), 0.05));
        assert!(close(v.gain(SoundCategory::Master), 0.5));
    }

    /// Un curseur à 0 coupe sa catégorie sans toucher aux autres.
    #[test]
    fn volume_nul_coupe_la_categorie() {
        let mut s = OptionsState::default();
        s.set(Opt::BlocksVol, 0.0);
        let mut v = CategoryVolumes::default();
        v.apply_options(&s);
        assert_eq!(v.gain(SoundCategory::Blocks), 0.0);
        assert_eq!(v.gain(SoundCategory::Music), 1.0);
    }

    /// `SoundEngine.calculateVolume` borne le gain à 1.0 : le tonnerre
    /// (`volume: 10000`) et l'explosion (`volume: 4.0`) ne saturent pas.
    #[test]
    fn gain_borne_a_un() {
        assert!((sound_gain(1.0, 4.0) - 1.0).abs() < 1e-6);
        assert!((sound_gain(1.0, 10_000.0) - 1.0).abs() < 1e-6);
        assert!((sound_gain(0.5, 0.5) - 0.25).abs() < 1e-6);
        assert_eq!(sound_gain(0.0, 10.0), 0.0);
    }

    /// L'API historique `kind_for_block` reste cohérente : les familles
    /// « pierre/bois/herbe » correspondent au `SoundType` Vanilla du bloc.
    #[test]
    fn familles_historiques() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::chunk::*;
        assert_eq!(kind_for_block(BLOCK_STONE), SoundKind::Stone);
        assert_eq!(kind_for_block(BLOCK_OAK_PLANKS), SoundKind::Wood);
        assert_eq!(kind_for_block(BLOCK_GRASS_BLOCK), SoundKind::Grass);
        assert_eq!(
            SoundKind::of(sound_type_for_name("white_wool")),
            SoundKind::Generic
        );
        // Les `SoundKind` correspondent aux fichiers Vanilla `cloth` (laine).
        assert_eq!(SoundKind::Generic.sound_type().name, "wool");
        assert_eq!(SoundKind::Grass.sound_type().name, "grass");
        assert_eq!(SoundKind::Stone.sound_type().name, "stone");
        assert_eq!(SoundKind::Wood.sound_type().name, "wood");
    }

    /// Sans périphérique, tout devient une no-op silencieuse (le jeu ne
    /// panique jamais) ; avec un périphérique, on vérifie que les chemins
    /// fichier/synthèse/spatialisation ne paniquent pas et que l'ambiance
    /// sous l'eau s'active/se coupe.
    #[test]
    fn moteur_sans_peripherique_ne_panique_pas() {
        let Some(mut audio) = AudioEngine::new() else {
            return; // pas de carte son : comportement couvert par `new() == None`
        };
        audio.set_listener([0.0, 64.0, 0.0], 45.0);
        assert_eq!(audio.listener().yaw, 45.0);
        audio.play_ui(SoundEvent::UiClick);
        audio.play_at(SoundEvent::of_block(1, BlockAction::Step), [1.0, 64.0, 0.0]);
        audio.play_at(SoundEvent::Splash, [100.0, 64.0, 100.0]); // hors de portée
        audio.step_at(sound_type::WOOD, [0.5, 64.0, 0.0]);
        audio.dig_at(sound_type::GLASS, [0.5, 64.0, 0.0]);
        audio.place_at(sound_type::STONE, [0.5, 64.0, 0.0]);
        audio.hit_at(sound_type::METAL, [0.5, 64.0, 0.0]);
        audio.swim_at([0.0, 64.0, 0.0]);
        audio.update_water(false, true, true, [0.0, 64.0, 0.0]);
        assert!(audio.is_underwater());
        audio.update_water(true, false, false, [0.0, 64.0, 0.0]);
        assert!(!audio.is_underwater());
        audio.lava_ambient_at([0.0, 64.0, 0.0]);
        audio.lava_pop_at([0.0, 64.0, 0.0]);
        audio.tick_music(0.1, false);
        audio.tick_music(0.1, true);
        audio.stop_music();
        audio.tick_music(0.1, false);
        audio.stop_music_now();
        audio.apply_options(&OptionsState::default());
    }

    /// Cache des sons décodés : même tampon partagé à la relecture, canaux et
    /// fréquence conservés, `Source` relit tous les échantillons.
    #[test]
    fn cache_des_sons_decodes_partage_le_tampon() {
        if !Path::new(SOUNDS_DIR).join("random/click_stereo.ogg").is_file() {
            return; // assets absents (checkout sans sons)
        }
        let mut cache = SampleCache::new();
        let first = cache.get("random/click_stereo").expect("son décodé");
        let second = cache.get("random/click_stereo").expect("cache hit");
        assert_eq!(first.data.len(), second.data.len());
        assert!(
            Arc::ptr_eq(&first.data, &second.data),
            "la seconde lecture réutilise le tampon décodé"
        );
        assert!(first.channels > 0 && first.sample_rate > 0);
        let source = first.into_source();
        assert_eq!(source.channels(), first.channels);
        assert_eq!(source.sample_rate(), first.sample_rate);
        assert!(source.total_duration().is_some());
        assert_eq!(source.count(), first.data.len());
        assert!(cache.get("chemin/inexistant").is_none());
    }

    /// La synthèse de secours utilise bien le matériau du `SoundType`
    /// (pierre nette, herbe étouffée) via `SoundEvent::spec`.
    #[test]
    fn synthese_par_materiau() {
        let stone = SoundEvent::of_type(sound_type::STONE, BlockAction::Break)
            .spec()
            .synth;
        let grass = SoundEvent::of_type(sound_type::GRASS, BlockAction::Break)
            .spec()
            .synth;
        assert_eq!(sound_type::STONE.synth, Material::Stone);
        assert_eq!(sound_type::GRASS.synth, Material::Plant);
        assert!(
            stone.lp > grass.lp,
            "la pierre doit être plus nette que l'herbe"
        );
    }

    /// `/stopsound` : correspondance nom (namespace `minecraft:` implicite) +
    /// catégorie optionnelle.
    #[test]
    fn stopsound_correspondances_nom_et_categorie() {
        assert!(sound_matches_stop(
            "entity.cow.ambient",
            SoundCategory::Neutral,
            None,
            None
        ));
        assert!(sound_matches_stop(
            "entity.cow.ambient",
            SoundCategory::Neutral,
            Some(SoundCategory::Neutral),
            Some("minecraft:entity.cow.ambient")
        ));
        assert!(!sound_matches_stop(
            "entity.cow.ambient",
            SoundCategory::Neutral,
            Some(SoundCategory::Hostile),
            None
        ));
        assert!(!sound_matches_stop(
            "entity.cow.ambient",
            SoundCategory::Neutral,
            None,
            Some("entity.cow.hurt")
        ));
    }
}
