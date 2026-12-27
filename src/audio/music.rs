// audio/music.rs - Port de `MusicManager` (Vanilla 1.20.1) : pistes aléatoires + silences
//
// Vanilla (`net.minecraft.client.sounds.MusicManager`, `net.minecraft.sounds.Music`
// / `Musics`) :
//   - `Musics.GAME` / `Musics.UNDER_WATER` (`createGameMusic`) : 12 000 à
//     24 000 tics, `replaceCurrentMusic = false` ;
//   - `Musics.MENU` : 20 à 600 tics, `replaceCurrentMusic = true` ;
//   - `Musics.CREATIVE` : 12 000 à 24 000 tics, `replaceCurrentMusic = false` ;
//   - `Musics.END` : 6 000 à 24 000 tics, `replaceCurrentMusic = true` ;
//   - `MusicManager.tick()` : si une piste joue et que la nouvelle situation
//     porte un événement de lieu différent avec `replaceCurrentMusic()`, la
//     piste est arrêtée **immédiatement** (`SoundManager.stop` →
//     `SoundEngine.stop` → `Channel.stop`, aucun fondu en 1.20.1) et
//     `nextSongDelay = Mth.nextInt(random, 0, minDelay / 2)` ; si la piste
//     n'est plus active, `nextSongDelay = min(nextSongDelay,
//     nextInt(minDelay, maxDelay))` ; `nextSongDelay` est plafonné à
//     `maxDelay` et décrémenté d'un tic par tick ; quand il est `<= 0`, une
//     piste démarre et `nextSongDelay` repasse à `Integer.MAX_VALUE` ;
//   - `MusicManager.stopPlaying()` ajoute 100 tics à `nextSongDelay` ;
//   - le volume suit `soundCategory_music` (`getMusicVolume()`), multiplié par
//     le volume éventuel de l'entrée `sounds.json` (`volume: 0.4` sur
//     certaines pistes) ; un volume nul fait arrêter le canal par
//     `SoundEngine.updateCategoryVolume`, puis `MusicManager` constate
//     `!isActive` et retire la piste ;
//   - la première piste attend 100 tics (5 s) après l'ouverture du monde.
//
// Note de portage : contrairement à des versions ultérieures, `MusicManager`
// 1.20.1 n'a ni `fadeOut` ni `LinearFloat`/`MUSIC_FADE_OUT_SECONDS` : `stop()`
// coupe net le canal. Ce module reproduit cette coupe immédiate.
//
// Ce module est la **logique** (sélection, silences, arrêt) : il ne touche pas
// à `rodio` et n'ouvre aucun fichier, ce qui le rend testable sans périphérique
// audio. `AudioEngine::tick_music` exécute les [`MusicCmd`] renvoyées sur un
// sink dédié et prévient le gestionnaire quand une piste se termine
// (`notify_finished`).
//
// Écarts documentés :
//   - le PRNG Vanilla est `RandomSource.create()` (`LegacyRandomSource` 48
//     bits) ; ici `Rng` xorshift32 : mêmes bornes inclusives et même évitement
//     de répétition, mais séquences tirées différentes ;
//   - les listes viennent de `sounds.json` (`music.game`, `music.menu`,
//     `music.creative`, `music.under_water`, `music.end`, `music.dragon` et
//     les événements de biome `music.overworld.*`/`music.nether.*`), comme
//     `Biome.getBackgroundMusic` et `Musics.END_BOSS` ;
//   - le temps est avancé par `dt` (secondes) alors que Vanilla compte en tics
//     entiers (`nextSongDelay--`) ; le compte à rebours et les seuils sont les
//     mêmes mais un très grand `dt` peut franchir plusieurs tics d'un coup.
use crate::audio::rng::Rng;
use std::path::{Path, PathBuf};

/// Tics Vanilla par seconde (le compte à rebours des silences est en tics).
pub const TICKS_PER_SECOND: f32 = 20.0;
/// Silence entre deux pistes **en jeu** (`Music` : 12 000 à 24 000 tics).
pub const GAME_SILENCE_TICKS: (u32, u32) = (12_000, 24_000);
/// Silence entre deux pistes **dans les menus** (20 à 600 tics).
pub const MENU_SILENCE_TICKS: (u32, u32) = (20, 600);
/// Silence entre deux pistes **dans l'End** (`Musics.END` : 6 000 à 24 000).
pub const END_SILENCE_TICKS: (u32, u32) = (6_000, 24_000);
/// Délai avant la première piste (Vanilla `nextSongDelay = 100` tics).
pub const INITIAL_DELAY_TICKS: u32 = 100;
/// Sous ce volume (`soundCategory_music` × maître), la musique est coupée
/// (Vanilla `SoundEngine` : `calculateVolume == 0.0`).
pub const MIN_VOLUME: f32 = 1.0e-4;

/// Commande renvoyée par [`MusicManager::tick`] et exécutée par le moteur.
#[derive(Debug, Clone, PartialEq)]
pub enum MusicCmd {
    /// Rien à faire.
    None,
    /// Démarrer cette piste (nouveau sink, volume de l'entrée `sounds.json`).
    Play(PathBuf, f32),
    /// Arrêter le sink de musique immédiatement (`SoundManager.stop`).
    Stop,
}

/// Piste de musique : fichier `.ogg` et volume de l'entrée `sounds.json`
/// (certaines pistes sont à `volume: 0.4`, cf. `music.game`).
#[derive(Debug, Clone, PartialEq)]
struct MusicTrack {
    path: PathBuf,
    volume: f32,
}

impl MusicTrack {
    fn new(path: PathBuf, volume: f32) -> Self {
        Self {
            path,
            volume: volume.clamp(0.0, 1.0),
        }
    }
}

/// Piste en cours de lecture.
#[derive(Debug, Clone, PartialEq)]
struct Track {
    path: PathBuf,
    /// Volume de l'entrée `sounds.json` (0.4 pour certaines pistes).
    volume: f32,
    /// Emplacement de l'événement sonore (`SoundEvent.getLocation()`) de la
    /// situation qui a lancé cette piste : `MusicManager.tick` compare ce lieu
    /// à celui de la nouvelle musique situationnelle.
    event: &'static str,
}

/// Situation de musique (`MusicSituations`, 1.20.1) : menu, jeu, créatif,
/// sous l'eau, End (le Nether utilise `music.game`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicSituation {
    Menu,
    Game,
    Creative,
    UnderWater,
    End,
    /// `Musics.END_BOSS` (`music.dragon`, 0..0 ticks, `replaceCurrentMusic`).
    EndBoss,
    /// `Biome.getBackgroundMusic` : événement `sounds.json` du biome
    /// (`music.overworld.badlands`, `music.nether.crimson_forest`…).
    Biome(&'static str),
}

/// Emplacement de l'événement sonore de la musique situationnelle
/// (`Music.getEvent().value().getLocation()`).
fn situation_event(situation: MusicSituation) -> &'static str {
    match situation {
        MusicSituation::Menu => "music.menu",
        MusicSituation::Game => "music.game",
        MusicSituation::Creative => "music.creative",
        MusicSituation::UnderWater => "music.under_water",
        MusicSituation::End => "music.end",
        MusicSituation::EndBoss => "music.dragon",
        MusicSituation::Biome(event) => event,
    }
}

/// `Music.replaceCurrentMusic()` (`Musics.java` / JSON des biomes).
fn situation_replace_current(situation: MusicSituation) -> bool {
    match situation {
        MusicSituation::Menu | MusicSituation::End | MusicSituation::EndBoss => true,
        MusicSituation::Game
        | MusicSituation::Creative
        | MusicSituation::UnderWater
        | MusicSituation::Biome(_) => false,
    }
}

/// `(music.getMinDelay(), music.getMaxDelay())` (`Musics.java` / JSON des
/// biomes).
fn situation_silence_bounds(situation: MusicSituation) -> (u32, u32) {
    match situation {
        MusicSituation::Menu => MENU_SILENCE_TICKS,
        MusicSituation::End => END_SILENCE_TICKS,
        MusicSituation::EndBoss => (0, 0),
        MusicSituation::Game
        | MusicSituation::Creative
        | MusicSituation::UnderWater
        | MusicSituation::Biome(_) => GAME_SILENCE_TICKS,
    }
}

/// Gestionnaire de musique (port de `MusicManager`).
#[derive(Debug)]
pub struct MusicManager {
    /// Pistes de jeu (`sounds.json` → `music.game`, sans les pistes de biome,
    /// du Nether, de l'End, créatives ou aquatiques).
    game_tracks: Vec<MusicTrack>,
    /// Pistes de menu (`sounds.json` → `music.menu`).
    menu_tracks: Vec<MusicTrack>,
    /// `music.creative`, `music.under_water`, `music.end`.
    creative_tracks: Vec<MusicTrack>,
    underwater_tracks: Vec<MusicTrack>,
    end_tracks: Vec<MusicTrack>,
    /// Événements supplémentaires de `sounds.json` (musiques de biome
    /// `music.overworld.*`/`music.nether.*`, `music.dragon`), indexés par nom
    /// d'événement complet sans namespace (`music.overworld.badlands`).
    event_tracks: std::collections::HashMap<String, Vec<MusicTrack>>,
    /// Volume effectif (`soundCategory_music` × maître), réglé par le moteur.
    volume: f32,
    /// Situation courante, mise à jour par `tick_situation`.
    situation: MusicSituation,
    /// Silence restant avant la prochaine piste (tics).
    delay: f32,
    /// Piste en cours (`None` = silence).
    playing: Option<Track>,
    /// PRNG des choix de pistes et des durées de silence.
    rng: Rng,
    /// Dernière piste jouée en jeu / en menu (pour ne pas la rejouer juste
    /// après, comme `MusicManager.getNextMusic` en Vanilla).
    last_game: Option<usize>,
    last_menu: Option<usize>,
    /// Dernière piste jouée par événement `event_tracks` (évite la répétition
    /// immédiate, comme `last_game`).
    last_event: std::collections::HashMap<&'static str, usize>,
    /// Nombre de pistes démarrées (diagnostic/tests).
    started: u32,
}

impl MusicManager {
    /// Nouveau gestionnaire avec des listes de pistes explicites (tests,
    /// ressources personnalisées) ; volume `1.0` pour chaque piste.
    pub fn new(game_tracks: Vec<PathBuf>, menu_tracks: Vec<PathBuf>) -> Self {
        Self::from_tracks(
            game_tracks
                .into_iter()
                .map(|p| MusicTrack::new(p, 1.0))
                .collect(),
            menu_tracks
                .into_iter()
                .map(|p| MusicTrack::new(p, 1.0))
                .collect(),
        )
    }

    fn from_tracks(game_tracks: Vec<MusicTrack>, menu_tracks: Vec<MusicTrack>) -> Self {
        Self {
            game_tracks,
            menu_tracks,
            creative_tracks: Vec::new(),
            underwater_tracks: Vec::new(),
            end_tracks: Vec::new(),
            event_tracks: std::collections::HashMap::new(),
            volume: 1.0,
            situation: MusicSituation::Game,
            delay: INITIAL_DELAY_TICKS as f32,
            playing: None,
            rng: Rng::new(0x9E37_79B9),
            last_game: None,
            last_menu: None,
            last_event: std::collections::HashMap::new(),
            started: 0,
        }
    }

    /// Découvre les pistes sous `sounds_root` (`assets/minecraft/sounds`) :
    /// `sounds.json` (`music.game` / `music.menu`) est la référence Vanilla
    /// (variantes, poids et volumes par entrée) ; si le fichier est absent
    /// (assets non extraits), on retombe sur l'ancien scan récursif
    /// `music/game/**` + `music/menu/**`.
    pub fn discover(sounds_root: &Path) -> Self {
        let json = json_path(sounds_root).and_then(|p| std::fs::read(p).ok());
        if let Some(json) = json {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&json) {
                let game = event_tracks(&value, sounds_root, "music.game");
                let menu = event_tracks(&value, sounds_root, "music.menu");
                let creative = event_tracks(&value, sounds_root, "music.creative");
                let underwater = event_tracks(&value, sounds_root, "music.under_water");
                let end = event_tracks(&value, sounds_root, "music.end");
                if !game.is_empty() || !menu.is_empty() {
                    let mut manager = Self::from_tracks(game, menu);
                    manager.creative_tracks = creative;
                    manager.underwater_tracks = underwater;
                    manager.end_tracks = end;
                    // Tous les événements `music.*` (musiques de biome,
                    // `music.dragon`, etc.) référencés par `sounds.json`.
                    if let Some(object) = value.as_object() {
                        for key in object.keys() {
                            if key.starts_with("music.") {
                                manager.event_tracks.insert(
                                    key.clone(),
                                    event_tracks(&value, sounds_root, key),
                                );
                            }
                        }
                    }
                    return manager;
                }
            }
        }
        Self::new(
            scan_ogg(&sounds_root.join("music/game")),
            scan_ogg(&sounds_root.join("music/menu")),
        )
    }

    /// Volume effectif de la musique (`soundCategory_music` × maître).
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    /// Volume effectif courant.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Une piste est en cours.
    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Piste en cours, si elle existe (diagnostic).
    pub fn current_track(&self) -> Option<&Path> {
        self.playing.as_ref().map(|t| t.path.as_path())
    }

    /// `MusicManager.isPlayingMusic(Music)` : une piste de cet événement est
    /// en cours (`music.dragon`, `music.under_water`, `music.game`…).
    pub fn is_playing_event(&self, event: &str) -> bool {
        self.playing.as_ref().is_some_and(|t| t.event == event)
    }

    /// Volume de l'entrée `sounds.json` de la piste en cours (`1.0` au repos).
    pub fn current_volume(&self) -> f32 {
        self.playing.as_ref().map(|t| t.volume).unwrap_or(1.0)
    }

    /// Nombre de pistes démarrées depuis la création.
    pub fn started_tracks(&self) -> u32 {
        self.started
    }

    /// Silence restant avant la prochaine piste (tics).
    pub fn silence_ticks(&self) -> f32 {
        self.delay
    }

    /// Toutes les pistes connues (jeu, menu) — diagnostic.
    pub fn track_counts(&self) -> (usize, usize) {
        (self.game_tracks.len(), self.menu_tracks.len())
    }

    /// Avance le temps de `dt` secondes et renvoie la commande à exécuter.
    ///
    /// `in_menu` : musique `Musics.MENU` (`replaceCurrentMusic = true`) ; le
    /// passage en menu arrête donc la piste en cours si son événement diffère,
    /// tandis que le retour en jeu (`Musics.GAME`, `replaceCurrentMusic =
    /// false`) laisse la piste de menu finir (comportement Vanilla).
    pub fn tick(&mut self, dt: f32, in_menu: bool) -> MusicCmd {
        self.tick_situation(
            dt,
            if in_menu {
                MusicSituation::Menu
            } else {
                MusicSituation::Game
            },
        )
    }

    /// Variante situationnelle (`Minecraft.getSituationalMusic` +
    /// `MusicManager.tick`).
    pub fn tick_situation(&mut self, dt: f32, situation: MusicSituation) -> MusicCmd {
        // `MusicManager.tick` :
        //   if (!music.event.location.equals(currentMusic.getLocation()) &&
        //       music.replaceCurrentMusic()) {
        //      soundManager.stop(currentMusic);
        //      nextSongDelay = Mth.nextInt(random, 0, music.minDelay / 2);
        //   }
        if situation != self.situation {
            self.situation = situation;
            if let Some(track) = &self.playing {
                if track.event != situation_event(situation)
                    && situation_replace_current(situation)
                {
                    self.playing = None;
                    let half = (situation_silence_bounds(situation).0 / 2) as usize;
                    // `Mth.nextInt(random, 0, minDelay / 2)` : bornes incluses.
                    self.delay = if half > 0 {
                        self.rng.below(half + 1) as f32
                    } else {
                        0.0
                    };
                    return MusicCmd::Stop;
                }
            }
        }

        // `this.nextSongDelay = Math.min(this.nextSongDelay, music.getMaxDelay())`.
        let (_, max_delay) = situation_silence_bounds(self.situation);
        if self.delay > max_delay as f32 {
            self.delay = max_delay as f32;
        }

        if self.playing.is_some() {
            // Volume nul : `SoundEngine.updateCategoryVolume` arrête le canal,
            // puis `!soundManager.isActive(currentMusic)` retire la piste et
            // tire un nouveau silence (`nextInt(minDelay, maxDelay)`).
            if self.volume <= MIN_VOLUME {
                self.playing = None;
                self.delay = self.pick_delay();
                return MusicCmd::Stop;
            }
            return MusicCmd::None;
        }

        // Silence : `nextSongDelay-- <= 0` est évalué en tics Vanilla (le
        // démarrage a lieu quand la valeur courante est `<= 0`). Avec `dt` en
        // secondes on déclenche quand le compte à rebours atteint 0 ou le
        // dépasse (un grand `dt` peut franchir plusieurs tics).
        let was_due = self.delay <= 0.0;
        self.delay -= dt * TICKS_PER_SECOND;
        if !was_due && self.delay >= 0.0 {
            return MusicCmd::None;
        }
        // Volume nul (`soundCategory_music` = 0) : Vanilla appelle
        // `startPlaying` (le son est ignoré par `SoundEngine`, `isActive` est
        // faux au tick suivant → nouveau silence `nextInt(min, max)`).
        if self.volume <= MIN_VOLUME {
            self.delay = self.pick_delay();
            return MusicCmd::None;
        }

        // Liste effective : événements dédiés (`music.dragon`, musiques de
        // biome) puis `MusicSituations`, repli sur `music.game` quand la
        // situation n'a pas de piste dédiée.
        let extra_key: Option<&'static str> = match self.situation {
            MusicSituation::EndBoss => Some("music.dragon"),
            MusicSituation::Biome(event) => Some(event),
            _ => None,
        };
        let (len, last) = if let Some(event) = extra_key {
            let pool = self
                .event_tracks
                .get(event)
                .filter(|tracks| !tracks.is_empty())
                .map_or(self.game_tracks.as_slice(), |tracks| tracks.as_slice());
            (pool.len(), self.last_event.get(event).copied())
        } else {
            match self.situation {
                MusicSituation::Menu => (self.menu_tracks.len(), self.last_menu),
                MusicSituation::Creative if !self.creative_tracks.is_empty() => {
                    (self.creative_tracks.len(), self.last_game)
                }
                MusicSituation::UnderWater if !self.underwater_tracks.is_empty() => {
                    (self.underwater_tracks.len(), self.last_game)
                }
                MusicSituation::End if !self.end_tracks.is_empty() => {
                    (self.end_tracks.len(), self.last_game)
                }
                _ => (self.game_tracks.len(), self.last_game),
            }
        };
        if len == 0 {
            self.delay = self.pick_delay();
            return MusicCmd::None;
        }
        // Vanilla (`MusicManager.getNextMusic`) ne rejoue pas immédiatement la
        // même piste quand la liste en propose plusieurs.
        let index = self.pick_index(len, last);
        if let Some(event) = extra_key {
            self.last_event.insert(event, index);
        } else if self.situation == MusicSituation::Menu {
            self.last_menu = Some(index);
        } else {
            self.last_game = Some(index);
        }
        let pool: &[MusicTrack] = if let Some(event) = extra_key {
            self.event_tracks
                .get(event)
                .filter(|tracks| !tracks.is_empty())
                .map_or(self.game_tracks.as_slice(), |tracks| tracks.as_slice())
        } else {
            match self.situation {
                MusicSituation::Menu => &self.menu_tracks,
                MusicSituation::Creative if !self.creative_tracks.is_empty() => {
                    &self.creative_tracks
                }
                MusicSituation::UnderWater if !self.underwater_tracks.is_empty() => {
                    &self.underwater_tracks
                }
                MusicSituation::End if !self.end_tracks.is_empty() => &self.end_tracks,
                _ => &self.game_tracks,
            }
        };
        let track = pool[index].clone();
        let path = track.path.clone();
        self.playing = Some(Track {
            path: path.clone(),
            volume: track.volume,
            event: situation_event(self.situation),
        });
        // `startPlaying` : `this.nextSongDelay = Integer.MAX_VALUE` (remplacé
        // par un tirage `nextInt(minDelay, maxDelay)` à la fin de la piste, cf.
        // `notify_finished`). On garde 0 ici pour que `stop()` ajoute 100 tics.
        self.delay = 0.0;
        self.started = self.started.saturating_add(1);
        MusicCmd::Play(path, track.volume)
    }

    /// Remplace les listes situationnelles (tests / ressources locales).
    pub fn set_situation_tracks(
        &mut self,
        creative: Vec<std::path::PathBuf>,
        underwater: Vec<std::path::PathBuf>,
        end: Vec<std::path::PathBuf>,
    ) {
        self.creative_tracks = creative
            .into_iter()
            .map(|p| MusicTrack::new(p, 1.0))
            .collect();
        self.underwater_tracks = underwater
            .into_iter()
            .map(|p| MusicTrack::new(p, 1.0))
            .collect();
        self.end_tracks = end
            .into_iter()
            .map(|p| MusicTrack::new(p, 1.0))
            .collect();
    }

    /// Remplace les pistes d'un événement `sounds.json` (`music.dragon`,
    /// `music.overworld.badlands`…), pour les tests/ressources locales.
    pub fn set_event_tracks(&mut self, event: &str, tracks: Vec<std::path::PathBuf>) {
        self.event_tracks.insert(
            event.to_string(),
            tracks.into_iter().map(|p| MusicTrack::new(p, 1.0)).collect(),
        );
    }

    /// Prévient que la piste en cours s'est terminée (sink vidé) ou n'a pas pu
    /// démarrer : on repart sur un silence.
    pub fn notify_finished(&mut self) {
        if self.playing.take().is_some() {
            self.delay = self.pick_delay();
        }
    }

    /// `MusicManager.stopPlaying()` : coupe la piste en cours **immédiatement**
    /// (`SoundManager.stop`, aucun fondu en 1.20.1) et ajoute 100 tics à
    /// `nextSongDelay`. Renvoie `Stop` si un sink doit être arrêté.
    pub fn stop(&mut self) -> MusicCmd {
        // `MusicManager.stopPlaying()` : `nextSongDelay += 100` dans tous les
        // cas, arrêt du son seulement s'il y a une piste en cours.
        self.delay += 100.0;
        if self.playing.take().is_some() {
            MusicCmd::Stop
        } else {
            MusicCmd::None
        }
    }

    /// Arrêt immédiat (`stopMusicNow` côté moteur) : silence, délai initial.
    pub fn reset(&mut self) {
        self.playing = None;
        self.delay = INITIAL_DELAY_TICKS as f32;
    }

    /// Indice tiré au hasard dans `0..len`, en évitant `last` (Vanilla évite la
    /// répétition immédiate ; le garde-fou borne le nombre de tirages).
    fn pick_index(&mut self, len: usize, last: Option<usize>) -> usize {
        if len <= 1 {
            return 0;
        }
        let mut index = self.rng.below(len);
        let mut guard = 0;
        while Some(index) == last && guard < 8 {
            index = self.rng.below(len);
            guard += 1;
        }
        index
    }

    /// Silence aléatoire avant la prochaine piste, selon la situation
    /// (`Mth.nextInt(random, minDelay, maxDelay)`, bornes incluses).
    fn pick_delay(&mut self) -> f32 {
        let (min, max) = situation_silence_bounds(self.situation);
        let span = (max.saturating_sub(min).saturating_add(1)).max(1) as usize;
        min as f32 + self.rng.below(span) as f32
    }
}

/// Chemin de `sounds.json` : le dossier `sounds/` est sous `minecraft/`, donc
/// le fichier est soit dedans (`sounds/sounds.json`), soit à côté.
fn json_path(sounds_root: &Path) -> Option<PathBuf> {
    let direct = sounds_root.join("sounds.json");
    if direct.is_file() {
        return Some(direct);
    }
    let parent = sounds_root.parent()?.join("sounds.json");
    parent.is_file().then_some(parent)
}

/// Pistes d'un événement `sounds.json` (`music.game`, `music.menu`) : les
/// entrées `type: "event"` sont développées, les poids dupliquent les pistes
/// et les volumes par entrée sont conservés.
fn event_tracks(value: &serde_json::Value, root: &Path, key: &str) -> Vec<MusicTrack> {
    let mut out = Vec::new();
    push_event(value, root, key, 1.0, &mut out, 0);
    out
}

fn push_event(
    value: &serde_json::Value,
    root: &Path,
    key: &str,
    volume: f32,
    out: &mut Vec<MusicTrack>,
    depth: u8,
) {
    if depth > 8 {
        return; // garde-fou contre les événements cycliques
    }
    let Some(sounds) = value
        .get(key)
        .and_then(|e| e.get("sounds"))
        .and_then(|s| s.as_array())
    else {
        return;
    };
    for entry in sounds {
        match entry {
            serde_json::Value::String(name) => push_file(root, name, volume, 1, out),
            serde_json::Value::Object(map) => {
                let Some(name) = map.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let weight = map
                    .get("weight")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1)
                    .clamp(1, 64) as usize;
                let entry_volume = map.get("volume").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                let is_event = map.get("type").and_then(|v| v.as_str()) == Some("event");
                if is_event {
                    for _ in 0..weight {
                        push_event(value, root, name, volume * entry_volume, out, depth + 1);
                    }
                } else {
                    push_file(root, name, volume * entry_volume, weight, out);
                }
            }
            _ => {}
        }
    }
}

fn push_file(root: &Path, name: &str, volume: f32, weight: usize, out: &mut Vec<MusicTrack>) {
    let path = root.join(format!("{name}.ogg"));
    if path.is_file() {
        for _ in 0..weight {
            out.push(MusicTrack::new(path.clone(), volume));
        }
    }
}

/// Liste **récursive** et triée des `.ogg` d'un dossier (vide si absent).
fn scan_ogg(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    scan_ogg_into(dir, &mut out);
    out.sort();
    out
}

fn scan_ogg_into(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_ogg_into(&path, out);
        } else if path.extension().map(|e| e == "ogg").unwrap_or(false) {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gestionnaire() -> MusicManager {
        MusicManager::new(
            vec![
                PathBuf::from("music/game/calm1.ogg"),
                PathBuf::from("music/game/hal1.ogg"),
            ],
            vec![PathBuf::from("music/menu/menu1.ogg")],
        )
    }

    /// La première piste attend `INITIAL_DELAY_TICKS` (Vanilla : 5 s).
    #[test]
    fn situations_choisissent_la_bonne_liste() {
        let game = PathBuf::from("game.ogg");
        let menu = PathBuf::from("menu.ogg");
        let underwater = PathBuf::from("underwater.ogg");
        let creative = PathBuf::from("creative.ogg");
        let end = PathBuf::from("end.ogg");
        let mut m = MusicManager::new(vec![game.clone()], vec![menu.clone()]);
        m.set_situation_tracks(vec![creative.clone()], vec![underwater.clone()], vec![end.clone()]);
        let big = (INITIAL_DELAY_TICKS + 10) as f32 / TICKS_PER_SECOND;
        // Sous l'eau : `music.under_water`.
        assert_eq!(
            m.tick_situation(big, MusicSituation::UnderWater),
            MusicCmd::Play(underwater, 1.0)
        );
        // Reset puis situation End (piste dédiée, silence initial de 100 tics).
        m.reset();
        let big = (INITIAL_DELAY_TICKS + 10) as f32 / TICKS_PER_SECOND;
        assert_eq!(
            m.tick_situation(big, MusicSituation::End),
            MusicCmd::Play(end, 1.0)
        );
        // `Musics.END` : silence 6 000..24 000 tics après la piste.
        m.notify_finished();
        let d = m.silence_ticks();
        assert!(
            (END_SILENCE_TICKS.0 as f32..=END_SILENCE_TICKS.1 as f32).contains(&d),
            "silence de l'End hors bornes : {d}"
        );
    }

    /// Musique de biome (`Biome.getBackgroundMusic`) et `Musics.END_BOSS` :
    /// listes d'événements dédiées, silences et remplacement courants.
    #[test]
    fn musique_de_biome_et_boss_de_l_end() {
        let game = PathBuf::from("music/game/calm1.ogg");
        let biome = PathBuf::from("music/game/crescent_dunes.ogg");
        let boss = PathBuf::from("music/game/end/boss.ogg");
        let mut m = MusicManager::new(vec![game.clone()], vec![]);
        m.set_event_tracks("music.overworld.badlands", vec![biome.clone()]);
        m.set_event_tracks("music.dragon", vec![boss.clone()]);
        let big = (INITIAL_DELAY_TICKS + 10) as f32 / TICKS_PER_SECOND;
        assert_eq!(
            m.tick_situation(big, MusicSituation::Biome("music.overworld.badlands")),
            MusicCmd::Play(biome.clone(), 1.0)
        );
        assert!(m.is_playing_event("music.overworld.badlands"));
        // La musique de biome ne remplace pas la piste en cours (JSON
        // `replace_current_music: false`).
        assert_eq!(
            m.tick_situation(0.1, MusicSituation::Biome("music.overworld.desert")),
            MusicCmd::None
        );
        assert!(m.is_playing_event("music.overworld.badlands"));
        // Silence de jeu après une piste de biome.
        m.notify_finished();
        let d = m.silence_ticks();
        assert!(
            (GAME_SILENCE_TICKS.0 as f32..=GAME_SILENCE_TICKS.1 as f32).contains(&d),
            "silence de biome hors bornes : {d}"
        );
        // `Musics.END_BOSS` remplace la musique courante (true) et boucle sans
        // silence (0..0 tics).
        m.reset();
        assert_eq!(
            m.tick_situation(big, MusicSituation::End),
            MusicCmd::Play(game.clone(), 1.0)
        );
        assert_eq!(
            m.tick_situation(0.05, MusicSituation::EndBoss),
            MusicCmd::Stop
        );
        assert!(!m.is_playing());
        m.reset();
        assert_eq!(
            m.tick_situation(big, MusicSituation::EndBoss),
            MusicCmd::Play(boss.clone(), 1.0)
        );
        m.notify_finished();
        assert_eq!(m.silence_ticks(), 0.0);
        assert_eq!(
            m.tick_situation(0.0, MusicSituation::EndBoss),
            MusicCmd::Play(boss, 1.0),
            "silence 0..0 : piste suivante immédiate"
        );
    }

    #[test]
    fn delai_initial_de_cinq_secondes() {
        let mut m = gestionnaire();
        assert_eq!(m.silence_ticks(), 100.0);
        // 4 s = 80 tics : toujours rien.
        assert_eq!(m.tick(4.0, false), MusicCmd::None);
        assert!(!m.is_playing());
        // 2 s plus tard (120 tics au total) : la piste démarre.
        match m.tick(2.0, false) {
            MusicCmd::Play(p, _) => assert!(p.to_string_lossy().starts_with("music/game/")),
            other => panic!("piste attendue, obtenu {:?}", other),
        }
        assert!(m.is_playing());
        assert_eq!(m.started_tracks(), 1);

        // Compte à rebours Vanilla (`nextSongDelay-- <= 0`) : exactement 100
        // tics (5 s) ne suffisent pas, le 101ᵉ tic déclenche.
        let mut m = gestionnaire();
        for _ in 0..100 {
            assert_eq!(m.tick(0.05, false), MusicCmd::None);
        }
        assert!(!m.is_playing(), "Vanilla démarre au 101ᵉ tic");
        assert!(matches!(m.tick(0.05, false), MusicCmd::Play(..)));
    }

    /// Alternance jeu/menu (`MusicManager.tick` + `Musics`) :
    ///   - retour en jeu (`Musics.GAME`, `replaceCurrentMusic = false`) : la
    ///     musique de menu continue jusqu'à sa fin ;
    ///   - passage en menu (`Musics.MENU`, `replaceCurrentMusic = true`) :
    ///     coupe immédiate (`Stop`) et nouveau délai `nextInt(0, 20/2)`.
    #[test]
    fn alternance_jeu_menu() {
        let mut m = gestionnaire();
        // Menu : piste de menu.
        let p = joue_une_piste(&mut m, true);
        assert!(p.to_string_lossy().starts_with("music/menu/"), "{:?}", p);
        // Retour en jeu : `Musics.GAME` ne remplace pas la piste en cours.
        assert_eq!(m.tick(0.1, false), MusicCmd::None);
        assert!(m.is_playing(), "la piste de menu continue en jeu");
        // Retour au menu avec une piste de jeu en cours : coupe immédiate.
        m.notify_finished();
        let p = joue_une_piste(&mut m, false);
        assert!(p.to_string_lossy().starts_with("music/game/"), "{:?}", p);
        assert_eq!(m.tick(0.05, true), MusicCmd::Stop);
        assert!(!m.is_playing());
        let d = m.silence_ticks();
        assert!(
            (0.0..=10.0).contains(&d),
            "délai après remplacement menu : {d} (attendu 0..=10)"
        );
    }

    /// Vanilla ne rejoue pas immédiatement la même piste quand la liste en
    /// propose plusieurs (`MusicManager.getNextMusic`).
    #[test]
    fn pas_de_repetition_immediate() {
        let mut m = gestionnaire(); // deux pistes de jeu
        assert_eq!(m.track_counts().0, 2);
        let mut previous: Option<PathBuf> = None;
        for _ in 0..200 {
            let path = joue_une_piste(&mut m, false);
            if let Some(prev) = &previous {
                assert_ne!(&path, prev, "la même piste est rejouée juste après");
            }
            previous = Some(path);
            m.notify_finished();
        }
    }

    /// Bornes des silences : en jeu 12 000–24 000 tics, en menu 20–600.
    #[test]
    fn bornes_des_silences() {
        let mut m = gestionnaire();
        // Jeu : on termine la piste puis on vérifie le silence tiré.
        joue_une_piste(&mut m, false);
        for _ in 0..2_000 {
            m.notify_finished();
            let d = m.silence_ticks();
            assert!(
                (GAME_SILENCE_TICKS.0 as f32..=GAME_SILENCE_TICKS.1 as f32).contains(&d),
                "silence de jeu hors bornes : {} tics",
                d
            );
        }
        // Menu : mêmes vérifications.
        joue_une_piste(&mut m, true);
        for _ in 0..2_000 {
            m.notify_finished();
            let d = m.silence_ticks();
            assert!(
                (MENU_SILENCE_TICKS.0 as f32..=MENU_SILENCE_TICKS.1 as f32).contains(&d),
                "silence de menu hors bornes : {} tics",
                d
            );
        }
    }

    /// Le volume `soundCategory_music` est respecté : à zéro, aucune piste ne
    /// démarre et la lecture en cours s'arrête (`SoundEngine.updateCategoryVolume`
    /// + `!isActive` → nouveau silence).
    #[test]
    fn respect_du_volume() {
        let mut m = gestionnaire();
        m.set_volume(0.0);
        for _ in 0..1_000 {
            assert_eq!(m.tick(1.0, false), MusicCmd::None);
        }
        assert!(
            !m.is_playing(),
            "aucune piste ne doit démarrer à volume nul"
        );

        // Volume partiel : la piste démarre.
        m.set_volume(0.4);
        let _ = joue_une_piste(&mut m, false);
        assert!((m.volume() - 0.4).abs() < 1e-6);
        // Pendant la lecture, rien à faire…
        assert_eq!(m.tick(0.05, false), MusicCmd::None);
        // …sauf si le volume tombe à zéro : arrêt immédiat et nouveau silence.
        m.set_volume(0.0);
        assert_eq!(m.tick(0.1, false), MusicCmd::Stop);
        assert!(!m.is_playing());
        let d = m.silence_ticks();
        assert!(
            (GAME_SILENCE_TICKS.0 as f32..=GAME_SILENCE_TICKS.1 as f32).contains(&d),
            "silence après coupure volume : {d}"
        );

        // Le volume est borné à [0, 1].
        m.set_volume(3.0);
        assert_eq!(m.volume(), 1.0);
        m.set_volume(-1.0);
        assert_eq!(m.volume(), 0.0);
    }

    /// `MusicManager.stopPlaying()` : coupe net (aucun fondu en 1.20.1) et
    /// ajoute 100 tics à `nextSongDelay`.
    #[test]
    fn arret_net_vanilla() {
        let mut m = gestionnaire();
        m.set_volume(1.0);
        joue_une_piste(&mut m, false);
        assert_eq!(m.stop(), MusicCmd::Stop);
        assert!(!m.is_playing(), "la piste doit être coupée immédiatement");
        assert_eq!(m.silence_ticks(), 100.0);
        // Tick suivant : commande None, pas de second Stop.
        assert_eq!(m.tick(0.05, false), MusicCmd::None);
        // Sans piste en cours : None mais +100 tics comme `stopPlaying()`.
        let before = m.silence_ticks();
        assert_eq!(m.stop(), MusicCmd::None);
        assert_eq!(m.silence_ticks(), before + 100.0);
    }

    /// La fin naturelle d'une piste (sink vidé) repart sur un silence.
    #[test]
    fn fin_de_piste_repasse_par_un_silence() {
        let mut m = gestionnaire();
        joue_une_piste(&mut m, false);
        m.notify_finished();
        assert!(!m.is_playing());
        let d = m.silence_ticks();
        assert!((GAME_SILENCE_TICKS.0 as f32..=GAME_SILENCE_TICKS.1 as f32).contains(&d));
    }

    /// `reset()` coupe immédiatement et rétablit le délai initial.
    #[test]
    fn reset_immediat() {
        let mut m = gestionnaire();
        joue_une_piste(&mut m, false);
        m.reset();
        assert!(!m.is_playing());
        assert_eq!(m.silence_ticks(), INITIAL_DELAY_TICKS as f32);
    }

    /// Sans fichier (assets non extraits) : aucune piste, aucun `Play`,
    /// et aucun blocage du compte à rebours.
    #[test]
    fn aucune_piste_disponible() {
        let mut m = MusicManager::new(Vec::new(), Vec::new());
        assert_eq!(m.track_counts(), (0, 0));
        for _ in 0..100 {
            assert_eq!(m.tick(1.0, false), MusicCmd::None);
            assert_eq!(m.tick(1.0, true), MusicCmd::None);
        }
        assert_eq!(m.started_tracks(), 0);
        // Le compte à rebours reste borné (le silence est retiré).
        let d = m.silence_ticks();
        assert!(
            (MENU_SILENCE_TICKS.0 as f32..=GAME_SILENCE_TICKS.1 as f32).contains(&d),
            "silence hors bornes : {}",
            d
        );
    }

    /// Découverte des pistes : `music/game/**` et `music/menu/**`, récursif,
    /// `.ogg` seulement.
    #[test]
    fn decouverte_recursive_des_pistes() {
        let root = std::env::temp_dir().join(format!("mcrs_music_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dirs = [
            root.join("music/game/nether"),
            root.join("music/menu"),
            root.join("music/game"),
        ];
        for d in &dirs {
            std::fs::create_dir_all(d).expect("création du dossier de test");
        }
        for f in [
            root.join("music/game/calm1.ogg"),
            root.join("music/game/nether/nether1.ogg"),
            root.join("music/menu/menu1.ogg"),
            root.join("music/game/README.md"), // ignoré (pas un .ogg)
        ] {
            std::fs::write(&f, b"x").expect("écriture du fichier de test");
        }

        let m = MusicManager::discover(&root);
        assert_eq!(
            m.track_counts(),
            (2, 1),
            "pistes trouvées : {:?}",
            m.track_counts()
        );
        // Les pistes de jeu sont triées (déterminisme).
        assert!(m.game_tracks[0].path.ends_with("calm1.ogg"));
        assert!(m.game_tracks[1].path.ends_with("nether1.ogg"));
        // Dossier absent : listes vides, pas d'erreur.
        let vide = MusicManager::discover(&root.join("absent"));
        assert_eq!(vide.track_counts(), (0, 0));

        std::fs::remove_dir_all(&root).ok();
    }

    /// `sounds.json` est la référence : seules les pistes de `music.game` /
    /// `music.menu` sont retenues (pas le Nether/l'End), avec leurs volumes et
    /// leurs poids. Les entrées `type: "event"` sont développées.
    #[test]
    fn decouverte_par_sounds_json() {
        let root = std::env::temp_dir().join(format!("mcrs_music_json_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in [
            root.join("music/game/nether"),
            root.join("music/menu"),
            root.join("music/game"),
        ] {
            std::fs::create_dir_all(&d).expect("création du dossier de test");
        }
        for f in [
            root.join("music/game/calm1.ogg"),
            root.join("music/game/a_familiar_room.ogg"),
            root.join("music/game/nether/nether1.ogg"),
            root.join("music/menu/menu1.ogg"),
        ] {
            std::fs::write(&f, b"x").expect("écriture du fichier de test");
        }
        let json = r#"{
            "music.game": {"sounds": [
                {"name": "music/game/calm1", "stream": true},
                {"name": "music/game/a_familiar_room", "stream": true, "volume": 0.4}
            ]},
            "music.menu": {"sounds": [
                {"name": "music.menu.base", "type": "event", "weight": 2}
            ]},
            "music.menu.base": {"sounds": [{"name": "music/menu/menu1", "stream": true}]}
        }"#;
        std::fs::write(root.join("sounds.json"), json).expect("sounds.json de test");

        let m = MusicManager::discover(&root);
        assert_eq!(m.track_counts(), (2, 2), "pistes : {:?}", m.track_counts());
        assert_eq!(m.game_tracks[0].path, root.join("music/game/calm1.ogg"));
        assert_eq!(m.game_tracks[1].volume, 0.4);
        assert!(
            m.game_tracks
                .iter()
                .all(|t| !t.path.to_string_lossy().contains("nether")),
            "les pistes du Nether ne font pas partie de `music.game`"
        );
        assert!(m
            .menu_tracks
            .iter()
            .all(|t| t.path == root.join("music/menu/menu1.ogg")));

        std::fs::remove_dir_all(&root).ok();
    }

    /// Joue une piste en sautant le silence initial (boucle de ticks courts).
    fn joue_une_piste(m: &mut MusicManager, in_menu: bool) -> PathBuf {
        for _ in 0..400_000 {
            if let MusicCmd::Play(p, _) = m.tick(0.5, in_menu) {
                return p;
            }
        }
        panic!("aucune piste démarrée");
    }
}
