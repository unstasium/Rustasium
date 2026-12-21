//! Lecture, préservation et écriture du fichier `options.txt` de Minecraft.
//!
//! Ce module fournit le cœur (sans interface) de l'éditeur d'options de jeu
//! d'une instance, comparable à celui de Prism Launcher. Il travaille sur le
//! fichier `options.txt` situé dans le dossier de jeu (`minecraft/` pour une
//! instance Prism).
//!
//! # Format et préservation
//!
//! Le format Vanilla ([`Options.load`] / [`Options.save`]) est une suite de
//! lignes `clé:valeur` encodées en UTF-8 :
//!
//! * le **premier** `:` sépare la clé de la valeur ; la valeur peut donc
//!   contenir d'autres `:` (`lastServer:play.example.net:25565`) ;
//! * une clé peut avoir une valeur vide (`lastServer:`), et les espaces
//!   autour de la clé ou de la valeur sont conservés tels quels ;
//! * Vanilla ne définit pas de commentaires : toute ligne vide, commençant
//!   par `#`, sans `:`, ou dont la clé est vide (`:valeur`) est considérée
//!   comme une ligne brute et **conservée à l'identique** ;
//! * l'ordre des lignes est préservé ;
//! * un BOM UTF-8 en tête de fichier est ignoré à la lecture (jamais réécrit) ;
//! * les fins de ligne LF et CRLF sont acceptées à la lecture (le `\r` final
//!   n'est jamais inclus dans la valeur). L'écriture utilise toujours LF et
//!   termine un fichier non vide par un `\n` ; un fichier CRLF est donc
//!   normalisé en LF, et un fichier sans `\n` final en reçoit un ;
//! * un fichier absent donne des options vides ; un fichier non UTF-8 produit
//!   une erreur d'E/S lisible (aucune panique, aucun remplacement silencieux).
//!
//! # Doublons
//!
//! Vanilla lit les lignes dans un `CompoundTag` (la **dernière** valeur d'une
//! clé gagne) puis réécrit toutes les options connues. Pour un éditeur
//! générique qui préserve aussi les options inconnues, [`GameOptions::parse`]
//! normalise les doublons : la position de la **première** occurrence est
//! conservée, sa valeur est remplacée par celle de la **dernière** occurrence,
//! et les occurrences suivantes sont supprimées. [`GameOptions::set`] remplace
//! la ligne existante sur place (ou ajoute en fin de fichier), [`GameOptions::remove`]
//! supprime toutes les occurrences. Les options inconnues et les lignes
//! brutes ne sont jamais perdues lors d'un `set`/`remove` sur une autre clé.
//!
//! # Écriture atomique
//!
//! [`GameOptions::save`] écrit dans un fichier temporaire caché créé dans le
//! même dossier, force son écriture sur disque, recopie les permissions du
//! fichier existant s'il y en a un, puis le renomme sur la cible. En cas
//! d'erreur, le fichier temporaire est supprimé et la cible n'est pas
//! modifiée. Le dossier parent n'est pas créé automatiquement.
//!
//! # Helpers typés
//!
//! Les helpers (`language`, `render_distance`, `graphics_mode`, `fov`,
//! `resource_packs`, etc.) suivent les clés, valeurs et valeurs par défaut de
//! `net.minecraft.client.Options` (Minecraft 1.20.x) documentées méthode par
//! méthode. La difficulté (`difficulty`) n'est pas stockée dans `options.txt`
//! (elle appartient au `level.dat` du monde) et n'a donc pas de helper ici.
//! Les listes de packs sont des tableaux JSON (`["vanilla","fichier.zip"]`)
//! et sont sérialisées/désérialisées avec `serde_json`, compatible Gson.
//!
//! [`Options.load`]: https://minecraft.wiki/w/Options.txt
//! [`Options.save`]: https://minecraft.wiki/w/Options.txt

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use crate::error::{Error, Result};

/// Langue par défaut de Vanilla (`languageCode = "en_us"` dans `Options.java`).
pub const DEFAULT_LANGUAGE: &str = "en_us";

/// Distance de rendu minimale acceptée par Vanilla (`IntRange(2, …)`).
pub const MIN_RENDER_DISTANCE: u32 = 2;
/// Distance de rendu maximale retenue par cet éditeur (Vanilla monte à 32).
pub const MAX_RENDER_DISTANCE: u32 = 32;
/// Distance de rendu par défaut sur un client 64 bits (Vanilla : 12).
pub const DEFAULT_RENDER_DISTANCE: u32 = 12;

/// Distance de simulation minimale acceptée par Vanilla (`IntRange(5, …)`).
pub const MIN_SIMULATION_DISTANCE: u32 = 5;
/// Distance de simulation maximale retenue par cet éditeur (Vanilla monte à 32).
pub const MAX_SIMULATION_DISTANCE: u32 = 32;
/// Distance de simulation par défaut sur un client 64 bits (Vanilla : 12).
pub const DEFAULT_SIMULATION_DISTANCE: u32 = 12;

/// Limite haute de `maxFps` : 260 signifie « illimité » dans Vanilla.
pub const MAX_MAX_FPS: u32 = 260;
/// Limite basse de `maxFps` (`Codec.intRange(10, 260)` dans Vanilla).
pub const MIN_MAX_FPS: u32 = 10;
/// Limite de images par seconde par défaut dans Vanilla.
pub const DEFAULT_MAX_FPS: u32 = 120;

/// Champ de vision minimal en degrés (`IntRange(30, 110)` dans Vanilla).
pub const MIN_FOV: u32 = 30;
/// Champ de vision maximal en degrés.
pub const MAX_FOV: u32 = 110;
/// Champ de vision par défaut en degrés (Vanilla : 70, stocké `0.0`).
pub const DEFAULT_FOV: u32 = 70;

/// Échelle d'interface `0` = automatique (valeur par défaut Vanilla).
pub const DEFAULT_GUI_SCALE: u32 = 0;
/// Échelle d'interface maximale raisonnable retenue par cet éditeur.
/// Vanilla accepte jusqu'à `2147483646` mais l'échelle utile reste petite.
pub const MAX_GUI_SCALE: u32 = 16;

/// Clé Vanilla de la langue.
const KEY_LANGUAGE: &str = "lang";
/// Clé Vanilla de la distance de rendu.
const KEY_RENDER_DISTANCE: &str = "renderDistance";
/// Clé Vanilla de la distance de simulation.
const KEY_SIMULATION_DISTANCE: &str = "simulationDistance";
/// Clé Vanilla du mode graphique.
const KEY_GRAPHICS_MODE: &str = "graphicsMode";
/// Clé Vanilla du plein écran.
const KEY_FULLSCREEN: &str = "fullscreen";
/// Clé Vanilla de la limite de FPS.
const KEY_MAX_FPS: &str = "maxFps";
/// Clé Vanilla du champ de vision (valeur normalisée `-1.0..=1.0`).
const KEY_FOV: &str = "fov";
/// Clé Vanilla de l'échelle de l'interface.
const KEY_GUI_SCALE: &str = "guiScale";
/// Clé Vanilla de la pause quand la fenêtre perd le focus.
const KEY_PAUSE_ON_LOST_FOCUS: &str = "pauseOnLostFocus";
/// Clé Vanilla du saut automatique.
const KEY_AUTO_JUMP: &str = "autoJump";
/// Clé Vanilla de la visibilité du chat.
const KEY_CHAT_VISIBILITY: &str = "chatVisibility";
/// Clé Vanilla de la liste des packs de ressources sélectionnés.
const KEY_RESOURCE_PACKS: &str = "resourcePacks";
/// Clé Vanilla des packs de ressources marqués incompatibles.
const KEY_INCOMPATIBLE_RESOURCE_PACKS: &str = "incompatibleResourcePacks";

/// Statut graphique de Minecraft (`net.minecraft.client.GraphicsStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphicsMode {
    /// Graphismes rapides (identifiant `0`).
    Fast,
    /// Graphismes détaillés (identifiant `1`, valeur par défaut Vanilla).
    Fancy,
    /// Graphismes fabuleux (identifiant `2`).
    Fabulous,
}

impl GraphicsMode {
    /// Convertit un identifiant Vanilla (`0`, `1`, `2`) en mode graphique.
    ///
    /// Retourne `None` pour toute autre valeur.
    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Fast),
            1 => Some(Self::Fancy),
            2 => Some(Self::Fabulous),
            _ => None,
        }
    }

    /// Identifiant Vanilla du mode graphique (`0`, `1` ou `2`).
    pub fn id(self) -> i32 {
        match self {
            Self::Fast => 0,
            Self::Fancy => 1,
            Self::Fabulous => 2,
        }
    }
}

impl Default for GraphicsMode {
    fn default() -> Self {
        Self::Fancy
    }
}

/// Visibilité du chat (`net.minecraft.world.entity.player.ChatVisiblity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChatVisibility {
    /// Chat complet (identifiant `0`, valeur par défaut Vanilla).
    Full,
    /// Commandes système uniquement (identifiant `1`).
    System,
    /// Chat masqué (identifiant `2`).
    Hidden,
}

impl ChatVisibility {
    /// Convertit un identifiant Vanilla (`0`, `1`, `2`) en visibilité du chat.
    ///
    /// Retourne `None` pour toute autre valeur.
    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Full),
            1 => Some(Self::System),
            2 => Some(Self::Hidden),
            _ => None,
        }
    }

    /// Identifiant Vanilla de la visibilité du chat (`0`, `1` ou `2`).
    pub fn id(self) -> i32 {
        match self {
            Self::Full => 0,
            Self::System => 1,
            Self::Hidden => 2,
        }
    }
}

impl Default for ChatVisibility {
    fn default() -> Self {
        Self::Full
    }
}

/// Ligne interne du fichier : soit une option `clé:valeur`, soit une ligne
/// brute (vide, commentaire `#`, ligne sans `:` ou clé vide) conservée telle
/// quelle.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
    Option { key: String, value: String },
    Raw(String),
}

/// Contenu éditable d'un fichier `options.txt`.
///
/// L'ordre des lignes, les lignes brutes (vides, commentaires `#`,
/// malformées) et les options inconnues sont préservés. Les clés sont uniques
/// en mémoire : voir la documentation du module pour la gestion des doublons.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameOptions {
    lines: Vec<Line>,
}

impl GameOptions {
    /// Lit et analyse un fichier `options.txt`.
    ///
    /// Un fichier absent retourne des options vides. Un contenu non UTF-8,
    /// un dossier ou une erreur de permission retournent une erreur d'E/S
    /// annotée du chemin. Le BOM UTF-8 éventuel est ignoré et les fins de
    /// ligne LF/CRLF sont acceptées.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).map_err(|err| {
                    let invalid_at = err.valid_up_to();
                    Error::io(
                        path,
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "contenu non UTF-8 (octet invalide à la position {invalid_at})"
                            ),
                        ),
                    )
                })?;
                Ok(Self::parse(text))
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(Error::io(path, err)),
        }
    }

    /// Analyse le texte d'un fichier `options.txt`.
    ///
    /// Le BOM UTF-8 initial est ignoré, les fins de ligne LF et CRLF sont
    /// acceptées, les lignes brutes sont conservées à l'identique et les
    /// doublons de clé sont normalisés (position de la première occurrence,
    /// valeur de la dernière).
    pub fn parse(text: &str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut options = Self::default();
        if text.is_empty() {
            return options;
        }

        let mut parts: Vec<&str> = text.split('\n').collect();
        if text.ends_with('\n') {
            // Retire la ligne vide fantôme produite par le `\n` final ; le
            // `to_text` la rajoute systématiquement.
            parts.pop();
        }

        for part in parts {
            let line = part.strip_suffix('\r').unwrap_or(part);
            if line.is_empty() || line.starts_with('#') {
                options.lines.push(Line::Raw(line.to_string()));
                continue;
            }
            match line.split_once(':') {
                Some((key, value)) if !key.is_empty() => {
                    options.upsert_parsed(key, value);
                }
                _ => options.lines.push(Line::Raw(line.to_string())),
            }
        }
        options
    }

    /// Enregistre une option lue dans un fichier en respectant la règle des
    /// doublons : position de la première occurrence, dernière valeur gagnante.
    fn upsert_parsed(&mut self, key: &str, value: &str) {
        for line in &mut self.lines {
            if let Line::Option {
                key: existing_key,
                value: existing_value,
            } = line
            {
                if existing_key == key {
                    *existing_value = value.to_string();
                    return;
                }
            }
        }
        self.lines.push(Line::Option {
            key: key.to_string(),
            value: value.to_string(),
        });
    }

    /// Écrit de façon atomique les options dans `path`.
    ///
    /// Le texte produit est celui de [`GameOptions::to_text`] (UTF-8 sans BOM,
    /// fins de ligne LF). L'écriture passe par un fichier temporaire caché du
    /// même dossier, synchronisé puis renommé sur la cible ; les permissions
    /// de la cible existante sont recopiées. Le fichier temporaire est
    /// supprimé si une étape échoue et le dossier parent n'est pas créé.
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = self.to_text();
        atomic_write(path, text.as_bytes())
    }

    /// Sérialise les options au format `options.txt` (UTF-8, fins de ligne LF).
    ///
    /// Les lignes sont jointes par `\n` et un fichier non vide se termine par
    /// un `\n`. Un fichier vide produit une chaîne vide.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            match line {
                Line::Raw(raw) => out.push_str(raw),
                Line::Option { key, value } => {
                    out.push_str(key);
                    out.push(':');
                    out.push_str(value);
                }
            }
        }
        if !self.lines.is_empty() {
            out.push('\n');
        }
        out
    }

    /// Retourne la valeur brute de `key`, ou `None` si la clé est absente.
    ///
    /// La valeur est retournée telle quelle (sans rognage des espaces). Si le
    /// fichier d'origine contenait des doublons, c'est la dernière valeur qui
    /// a été conservée, conformément à Vanilla.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().find_map(|line| match line {
            Line::Option {
                key: existing_key,
                value,
            } if existing_key == key => Some(value.as_str()),
            _ => None,
        })
    }

    /// Définit `key` à `value`, en remplaçant la ligne existante sur place ou
    /// en ajoutant une nouvelle ligne en fin de fichier.
    ///
    /// Les retours à la ligne (`\r`, `\n`, `\r\n`) dans la clé ou la valeur
    /// sont remplacés par une espace pour ne jamais casser le format. Une clé
    /// vide, commençant par `#` ou contenant `:` est ignorée (le fichier
    /// resterait illisible après réanalyse) ; les autres lignes, options
    /// inconnues et lignes brutes sont préservées.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = single_line(&key.into());
        if key.is_empty() || key.starts_with('#') || key.contains(':') {
            return;
        }
        let value = single_line(&value.into());

        let mut existing_index = None;
        for (index, line) in self.lines.iter().enumerate() {
            if matches!(line, Line::Option { key: k, .. } if k == &key) {
                existing_index = Some(index);
                break;
            }
        }

        if let Some(index) = existing_index {
            if let Some(Line::Option {
                value: existing_value,
                ..
            }) = self.lines.get_mut(index)
            {
                *existing_value = value;
            }
            // Supprime d'éventuels doublons résiduels après la première ligne.
            let mut cursor = index + 1;
            while cursor < self.lines.len() {
                let is_duplicate =
                    matches!(&self.lines[cursor], Line::Option { key: k, .. } if k == &key);
                if is_duplicate {
                    self.lines.remove(cursor);
                } else {
                    cursor += 1;
                }
            }
        } else {
            self.lines.push(Line::Option { key, value });
        }
    }

    /// Supprime la clé `key` (toutes ses occurrences) et retourne `true` si au
    /// moins une ligne d'option a été retirée.
    ///
    /// Les lignes brutes et les autres options restent dans le même ordre.
    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.lines.len();
        self.lines
            .retain(|line| !matches!(line, Line::Option { key: k, .. } if k == key));
        self.lines.len() != before
    }

    /// Indique si `key` est présente.
    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Nombre d'options (hors lignes brutes).
    pub fn len(&self) -> usize {
        self.lines
            .iter()
            .filter(|line| matches!(line, Line::Option { .. }))
            .count()
    }

    /// Indique si aucune option n'est présente (les lignes brutes seules ne
    /// comptent pas).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Itère sur les clés des options dans l'ordre du fichier.
    pub fn keys(&self) -> impl Iterator<Item = &str> + '_ {
        self.lines.iter().filter_map(|line| match line {
            Line::Option { key, .. } => Some(key.as_str()),
            Line::Raw(_) => None,
        })
    }

    /// Itère sur les couples `(clé, valeur)` dans l'ordre du fichier.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> + '_ {
        self.lines.iter().filter_map(|line| match line {
            Line::Option { key, value } => Some((key.as_str(), value.as_str())),
            Line::Raw(_) => None,
        })
    }

    /// Itère sur les lignes brutes conservées telles quelles (lignes vides,
    /// commentaires `#`, lignes malformées).
    pub fn raw_lines(&self) -> impl Iterator<Item = &str> + '_ {
        self.lines.iter().filter_map(|line| match line {
            Line::Raw(raw) => Some(raw.as_str()),
            Line::Option { .. } => None,
        })
    }

    /// Lit une option booléenne de façon tolérante.
    ///
    /// Vanilla n'accepte que `true` et `false` exacts en minuscules ; ce
    /// helper accepte `true`/`false` sans tenir compte de la casse et en
    /// ignorant les espaces ASCII autour. Toute autre valeur retourne `None`.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(parse_bool)
    }

    /// Écrit une option booléenne au format Vanilla (`true` ou `false` en
    /// minuscules).
    pub fn set_bool(&mut self, key: impl Into<String>, value: bool) {
        self.set(key, if value { "true" } else { "false" });
    }

    /// Langue du jeu (`lang`), `en_us` par défaut.
    ///
    /// Si la clé est présente avec une valeur vide, une chaîne vide est
    /// retournée (comme Vanilla, qui ne distingue que l'absence de la clé).
    pub fn language(&self) -> &str {
        self.get(KEY_LANGUAGE).unwrap_or(DEFAULT_LANGUAGE)
    }

    /// Définit la langue du jeu (`lang`).
    pub fn set_language(&mut self, language: impl Into<String>) {
        self.set(KEY_LANGUAGE, language);
    }

    /// Distance de rendu en chunks (`renderDistance`).
    ///
    /// Valeur par défaut : [`DEFAULT_RENDER_DISTANCE`] (12). Une valeur
    /// absente, illisible ou hors bornes est ramenée dans
    /// [`MIN_RENDER_DISTANCE`]..=[`MAX_RENDER_DISTANCE`].
    pub fn render_distance(&self) -> u32 {
        self.get_i64(KEY_RENDER_DISTANCE)
            .map(|value| clamp_u32(value, MIN_RENDER_DISTANCE, MAX_RENDER_DISTANCE))
            .unwrap_or(DEFAULT_RENDER_DISTANCE)
    }

    /// Définit la distance de rendu en chunks (`renderDistance`), bornée à
    /// [`MIN_RENDER_DISTANCE`]..=[`MAX_RENDER_DISTANCE`].
    pub fn set_render_distance(&mut self, chunks: u32) {
        let chunks = chunks.clamp(MIN_RENDER_DISTANCE, MAX_RENDER_DISTANCE);
        self.set(KEY_RENDER_DISTANCE, chunks.to_string());
    }

    /// Distance de simulation en chunks (`simulationDistance`).
    ///
    /// Valeur par défaut : [`DEFAULT_SIMULATION_DISTANCE`] (12). Une valeur
    /// absente ou illisible donne le défaut ; une valeur numérique est bornée
    /// à [`MIN_SIMULATION_DISTANCE`]..=[`MAX_SIMULATION_DISTANCE`].
    pub fn simulation_distance(&self) -> u32 {
        self.get_i64(KEY_SIMULATION_DISTANCE)
            .map(|value| clamp_u32(value, MIN_SIMULATION_DISTANCE, MAX_SIMULATION_DISTANCE))
            .unwrap_or(DEFAULT_SIMULATION_DISTANCE)
    }

    /// Définit la distance de simulation en chunks (`simulationDistance`),
    /// bornée à [`MIN_SIMULATION_DISTANCE`]..=[`MAX_SIMULATION_DISTANCE`].
    pub fn set_simulation_distance(&mut self, chunks: u32) {
        let chunks = chunks.clamp(MIN_SIMULATION_DISTANCE, MAX_SIMULATION_DISTANCE);
        self.set(KEY_SIMULATION_DISTANCE, chunks.to_string());
    }

    /// Mode graphique (`graphicsMode`).
    ///
    /// `0` = [`GraphicsMode::Fast`], `1` = [`GraphicsMode::Fancy`],
    /// `2` = [`GraphicsMode::Fabulous`]. Valeur par défaut Vanilla :
    /// [`GraphicsMode::Fancy`]. Une valeur absente ou invalide donne le défaut.
    pub fn graphics_mode(&self) -> GraphicsMode {
        self.get_i64(KEY_GRAPHICS_MODE)
            .and_then(|value| i32::try_from(value).ok())
            .and_then(GraphicsMode::from_id)
            .unwrap_or_default()
    }

    /// Définit le mode graphique (`graphicsMode`).
    pub fn set_graphics_mode(&mut self, mode: GraphicsMode) {
        self.set(KEY_GRAPHICS_MODE, mode.id().to_string());
    }

    /// Plein écran (`fullscreen`), `false` par défaut dans Vanilla.
    ///
    /// Une valeur booléenne invalide retombe sur `false`.
    pub fn fullscreen(&self) -> bool {
        self.get_bool(KEY_FULLSCREEN).unwrap_or(false)
    }

    /// Définit le plein écran (`fullscreen`).
    pub fn set_fullscreen(&mut self, enabled: bool) {
        self.set_bool(KEY_FULLSCREEN, enabled);
    }

    /// Limite de FPS (`maxFps`), 260 signifiant « illimité ».
    ///
    /// Valeur par défaut : [`DEFAULT_MAX_FPS`] (120). Une valeur absente ou
    /// illisible donne le défaut ; une valeur numérique est bornée à
    /// [`MIN_MAX_FPS`]..=[`MAX_MAX_FPS`].
    pub fn max_fps(&self) -> u32 {
        self.get_i64(KEY_MAX_FPS)
            .map(|value| clamp_u32(value, MIN_MAX_FPS, MAX_MAX_FPS))
            .unwrap_or(DEFAULT_MAX_FPS)
    }

    /// Définit la limite de FPS (`maxFps`), bornée à
    /// [`MIN_MAX_FPS`]..=[`MAX_MAX_FPS`] (260 = illimité).
    pub fn set_max_fps(&mut self, max_fps: u32) {
        let max_fps = max_fps.clamp(MIN_MAX_FPS, MAX_MAX_FPS);
        self.set(KEY_MAX_FPS, max_fps.to_string());
    }

    /// Champ de vision en degrés (`fov`), entre 30 et 110, 70 par défaut.
    ///
    /// Vanilla stocke dans `options.txt` une valeur normalisée
    /// `double` égale à `(degrés - 70) / 40` (ainsi `0.0` = 70° et `1.0` =
    /// 110°, voir le codec de `fov` dans `Options.java`). Ce helper expose et
    /// accepte des degrés et convertit automatiquement à la lecture comme à
    /// l'écriture. Une valeur absente ou illisible donne [`DEFAULT_FOV`].
    pub fn fov(&self) -> u32 {
        match self
            .get(KEY_FOV)
            .and_then(|raw| raw.trim().parse::<f64>().ok())
        {
            Some(normalized) if normalized.is_finite() => {
                let degrees = (normalized * 40.0 + 70.0).round();
                degrees.clamp(f64::from(MIN_FOV), f64::from(MAX_FOV)) as u32
            }
            _ => DEFAULT_FOV,
        }
    }

    /// Définit le champ de vision en degrés (`fov`), borné à
    /// [`MIN_FOV`]..=[`MAX_FOV`], en écrivant la valeur normalisée Vanilla
    /// `(degrés - 70) / 40` (par exemple `0.0` pour 70°).
    pub fn set_fov(&mut self, degrees: u32) {
        let degrees = degrees.clamp(MIN_FOV, MAX_FOV);
        let normalized = (f64::from(degrees) - 70.0) / 40.0;
        self.set(KEY_FOV, format_decimal_double(normalized));
    }

    /// Échelle de l'interface (`guiScale`), `0` = automatique.
    ///
    /// Valeur par défaut : [`DEFAULT_GUI_SCALE`] (0). Une valeur absente ou
    /// illisible donne le défaut ; une valeur numérique est bornée à
    /// `0..=`[`MAX_GUI_SCALE`].
    pub fn gui_scale(&self) -> u32 {
        self.get_i64(KEY_GUI_SCALE)
            .map(|value| clamp_u32(value, 0, MAX_GUI_SCALE))
            .unwrap_or(DEFAULT_GUI_SCALE)
    }

    /// Définit l'échelle de l'interface (`guiScale`), bornée à
    /// `0..=`[`MAX_GUI_SCALE`] (0 = automatique).
    pub fn set_gui_scale(&mut self, scale: u32) {
        let scale = scale.min(MAX_GUI_SCALE);
        self.set(KEY_GUI_SCALE, scale.to_string());
    }

    /// Pause lorsque la fenêtre perd le focus (`pauseOnLostFocus`), `true`
    /// par défaut dans Vanilla.
    pub fn pause_on_lost_focus(&self) -> bool {
        self.get_bool(KEY_PAUSE_ON_LOST_FOCUS).unwrap_or(true)
    }

    /// Définit la pause lorsque la fenêtre perd le focus
    /// (`pauseOnLostFocus`).
    pub fn set_pause_on_lost_focus(&mut self, enabled: bool) {
        self.set_bool(KEY_PAUSE_ON_LOST_FOCUS, enabled);
    }

    /// Saut automatique (`autoJump`), `false` par défaut dans Vanilla.
    pub fn auto_jump(&self) -> bool {
        self.get_bool(KEY_AUTO_JUMP).unwrap_or(false)
    }

    /// Définit le saut automatique (`autoJump`).
    pub fn set_auto_jump(&mut self, enabled: bool) {
        self.set_bool(KEY_AUTO_JUMP, enabled);
    }

    /// Visibilité du chat (`chatVisibility`).
    ///
    /// `0` = [`ChatVisibility::Full`], `1` = [`ChatVisibility::System`],
    /// `2` = [`ChatVisibility::Hidden`]. Valeur par défaut Vanilla :
    /// [`ChatVisibility::Full`]. Une valeur absente ou invalide donne le défaut.
    pub fn chat_visibility(&self) -> ChatVisibility {
        self.get_i64(KEY_CHAT_VISIBILITY)
            .and_then(|value| i32::try_from(value).ok())
            .and_then(ChatVisibility::from_id)
            .unwrap_or_default()
    }

    /// Définit la visibilité du chat (`chatVisibility`).
    pub fn set_chat_visibility(&mut self, visibility: ChatVisibility) {
        self.set(KEY_CHAT_VISIBILITY, visibility.id().to_string());
    }

    /// Liste des packs de ressources sélectionnés (`resourcePacks`).
    ///
    /// La valeur Vanilla est un tableau JSON de chaînes, par exemple
    /// `["vanilla","file/BeauPack.zip"]`. Retourne les entrées dans l'ordre du
    /// fichier (doublons éventuels compris) ; une clé absente ou une valeur
    /// JSON invalide donne une liste vide (liste initiale de `Options.java`).
    pub fn resource_packs(&self) -> Vec<String> {
        self.pack_list(KEY_RESOURCE_PACKS)
    }

    /// Définit la liste des packs de ressources sélectionnés
    /// (`resourcePacks`) au format JSON compact Vanilla.
    ///
    /// L'ordre fourni est conservé ; les doublons sont supprimés en gardant
    /// la première occurrence (côté jeu, la sélection est un ensemble de
    /// packs). Les noms accentués sont écrits en UTF-8 et les guillemets,
    /// antislashs et virgules sont échappés correctement par `serde_json`.
    pub fn set_resource_packs(&mut self, packs: &[String]) {
        self.set_pack_list(KEY_RESOURCE_PACKS, packs);
    }

    /// Liste des packs de ressources marqués incompatibles
    /// (`incompatibleResourcePacks`), même format que [`Self::resource_packs`].
    pub fn incompatible_resource_packs(&self) -> Vec<String> {
        self.pack_list(KEY_INCOMPATIBLE_RESOURCE_PACKS)
    }

    /// Définit la liste des packs de ressources incompatibles
    /// (`incompatibleResourcePacks`), avec la même sémantique d'ordre et de
    /// dédoublonnage que [`Self::set_resource_packs`].
    pub fn set_incompatible_resource_packs(&mut self, packs: &[String]) {
        self.set_pack_list(KEY_INCOMPATIBLE_RESOURCE_PACKS, packs);
    }

    /// Lit une option entière en tolérant les espaces ASCII autour.
    fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key)?.trim().parse::<i64>().ok()
    }

    /// Lit une liste de packs (tableau JSON de chaînes) depuis `key`.
    fn pack_list(&self, key: &str) -> Vec<String> {
        let Some(raw) = self.get(key) else {
            return Vec::new();
        };
        let Ok(value) = serde_json::from_str::<Value>(raw.trim()) else {
            return Vec::new();
        };
        match value {
            Value::Array(items) => items
                .into_iter()
                .map(|item| match item {
                    Value::String(text) => Some(text),
                    _ => None,
                })
                .collect::<Option<Vec<String>>>()
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Écrit une liste de packs au format JSON compact Vanilla, en
    /// dédoublonnant dans l'ordre fourni.
    fn set_pack_list(&mut self, key: &str, packs: &[String]) {
        let mut seen = HashSet::new();
        let unique: Vec<&str> = packs
            .iter()
            .map(String::as_str)
            .filter(|pack| seen.insert(*pack))
            .collect();
        match serde_json::to_string(&unique) {
            Ok(json) => self.set(key, json),
            Err(_) => self.set(key, "[]"),
        }
    }
}

/// Remplace les retours à la ligne par une espace (séquence `\r\n` traitée
/// comme un seul saut de ligne).
fn single_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// Analyse tolérante d'une valeur booléenne Vanilla (`true`/`false`, casse et
/// espaces ASCII ignorés).
fn parse_bool(raw: &str) -> Option<bool> {
    let trimmed = raw.trim_matches(|ch: char| ch.is_ascii_whitespace());
    if trimmed.eq_ignore_ascii_case("true") {
        Some(true)
    } else if trimmed.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// Borne une valeur entière (éventuellement négative ou trop grande) dans un
/// intervalle `u32` valide.
fn clamp_u32(value: i64, min: u32, max: u32) -> u32 {
    value.clamp(i64::from(min), i64::from(max)) as u32
}

/// Formate un flottant comme Gson pour un `double` : garde toujours une partie
/// décimale (`0.0`, `1.0`) au lieu de `0`/`1`.
fn format_decimal_double(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

/// Compteur de noms temporaires pour éviter toute collision dans un même
/// processus.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Écrit `contents` dans `path` via un fichier temporaire du même dossier puis
/// un `rename`, en nettoyant le temporaire en cas d'échec.
fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let file_name = path.file_name().ok_or_else(|| {
        Error::io(
            path,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "chemin sans nom de fichier pour options.txt",
            ),
        )
    })?;

    // Conserve les permissions de la cible existante (par exemple 0600).
    let existing_permissions = std::fs::metadata(path).ok().map(|meta| meta.permissions());

    let mut last_collision = None;
    for _ in 0..100 {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_name = format!(
            ".{}.mcrs-tmp-{}-{}",
            file_name.to_string_lossy(),
            std::process::id(),
            id
        );
        let temp_path = parent.join(temp_name);

        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_collision = Some(err);
                continue;
            }
            Err(err) => return Err(Error::io(path, err)),
        };

        let write_result = (|| -> io::Result<()> {
            file.write_all(contents)?;
            file.sync_all()
        })();
        drop(file);

        let final_result = match write_result {
            Ok(()) => match existing_permissions.as_ref() {
                Some(permissions) => std::fs::set_permissions(&temp_path, permissions.clone())
                    .and_then(|()| std::fs::rename(&temp_path, path)),
                None => std::fs::rename(&temp_path, path),
            },
            Err(err) => Err(err),
        };

        match final_result {
            Ok(()) => return Ok(()),
            Err(err) => {
                let _ = std::fs::remove_file(&temp_path);
                return Err(Error::io(path, err));
            }
        }
    }

    let collision_error = last_collision.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "nom de fichier temporaire déjà utilisé",
        )
    });
    Err(Error::io(path, collision_error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::tempdir;

    /// Fixture réaliste : options connues, options inconnues, lignes brutes,
    /// valeur contenant `:`, listes de packs avec espaces/accents/guillemets.
    const FIXTURE: &str = concat!(
        "version:3465\n",
        "ao:true\n",
        "lang:fr_fr\n",
        "lastServer:play.example.net:25565\n",
        "# commentaire: conservé\n",
        "\n",
        "ligne-malformee\n",
        "resourcePacks:[\"vanilla\",\"file/Beau Pack, été.zip\",\"file/a\\\"b.zip\"]\n",
        "incompatibleResourcePacks:[]\n",
        "construction:Not a boolean\n",
        "graphicsMode:2\n",
        "renderDistance:16\n",
        "simulationDistance:8\n",
        "maxFps:260\n",
        "fov:0.5\n",
        "guiScale:2\n",
        "pauseOnLostFocus:false\n",
        "autoJump:true\n",
        "fullscreen:true\n",
        "chatVisibility:1\n",
    );

    /// Analyse complète de la fixture, accès génériques et aller-retour exact.
    #[test]
    fn parse_et_roundtrip_fixture() {
        let options = GameOptions::parse(FIXTURE);
        assert_eq!(options.get("version"), Some("3465"));
        assert_eq!(options.get("ao"), Some("true"));
        assert_eq!(options.get("lastServer"), Some("play.example.net:25565"));
        assert_eq!(options.get("construction"), Some("Not a boolean"));
        assert!(options.contains("incompatibleResourcePacks"));
        assert!(!options.contains("inconnue"));
        assert_eq!(options.get("inconnue"), None);

        assert_eq!(
            options.raw_lines().collect::<Vec<_>>(),
            vec!["# commentaire: conservé", "", "ligne-malformee"]
        );
        assert_eq!(options.to_text(), FIXTURE);

        let keys: Vec<&str> = options.keys().collect();
        assert_eq!(keys[0], "version");
        assert!(keys.contains(&"construction"));
        assert!(!keys.contains(&"# commentaire: conservé"));
        assert_eq!(options.len(), 17);
        assert!(!options.is_empty());

        let couples: Vec<(&str, &str)> = options.iter().collect();
        assert_eq!(couples[2], ("lang", "fr_fr"));
    }

    /// Aller-retour via un fichier réel sur disque.
    #[test]
    fn load_save_roundtrip_disque() {
        let dir = tempdir().expect("dossier temporaire");
        let path = dir.path().join("options.txt");
        fs::write(&path, FIXTURE).expect("écriture fixture");

        let options = GameOptions::load(&path).expect("chargement");
        assert_eq!(options.to_text(), FIXTURE);
        assert_eq!(options.language(), "fr_fr");

        let target = dir.path().join("copie.txt");
        options.save(&target).expect("sauvegarde");
        let reloaded = GameOptions::load(&target).expect("rechargement");
        assert_eq!(reloaded, options);
        assert_eq!(fs::read_to_string(&target).expect("lecture"), FIXTURE);
    }

    /// Un fichier absent donne des options vides ; `save` crée le fichier.
    #[test]
    fn fichier_absent_puis_creation() {
        let dir = tempdir().expect("dossier temporaire");
        let path = dir.path().join("absent.txt");
        let options = GameOptions::load(&path).expect("fichier absent toléré");
        assert!(options.is_empty());
        assert_eq!(options.to_text(), "");
        assert_eq!(options.keys().count(), 0);

        options.save(&path).expect("sauvegarde");
        assert_eq!(fs::read_to_string(&path).expect("lecture"), "");
        let reloaded = GameOptions::load(&path).expect("rechargement");
        assert_eq!(reloaded, options);
    }

    /// `set` remplace sur place ou ajoute en fin, `remove` retire la clé sans
    /// perdre les lignes brutes ni les options inconnues.
    #[test]
    fn set_remove_preserve_inconnues_et_brutes() {
        let mut options = GameOptions::parse(
            "version:3465\n# note\ninconnue:abc\n\nlang:en_us\n",
        );
        options.set("inconnue", "def");
        options.set("nouvelle", "x:y");
        assert!(options.remove("version"));
        assert!(!options.remove("absente"));
        assert_eq!(
            options.to_text(),
            "# note\ninconnue:def\n\nlang:en_us\nnouvelle:x:y\n"
        );
        assert_eq!(options.get("inconnue"), Some("def"));
        assert_eq!(options.get("nouvelle"), Some("x:y"));
        assert_eq!(options.get("lang"), Some("en_us"));
    }

    /// Les touchers de valeur spéciaux (`:`, vide, malformé) sont préservés.
    #[test]
    fn valeurs_avec_deux_points_et_lignes_malformees() {
        let text = "lastServer:play.example.net:25565\nvide:\n:cle_vide\nsans_deux_points\n";
        let mut options = GameOptions::parse(text);
        assert_eq!(options.get("lastServer"), Some("play.example.net:25565"));
        assert_eq!(options.get("vide"), Some(""));
        assert_eq!(options.get(""), None);
        assert_eq!(
            options.raw_lines().collect::<Vec<_>>(),
            vec![":cle_vide", "sans_deux_points"]
        );
        assert_eq!(options.to_text(), text);

        options.set("lastServer", "autre:port");
        assert_eq!(options.get("lastServer"), Some("autre:port"));
        assert_eq!(options.get("vide"), Some(""));
    }

    /// Doublons : dernière valeur gagnante à la lecture, position de la
    /// première occurrence conservée, occurrences suivantes supprimées.
    #[test]
    fn doublons_derniere_valeur_gagnante() {
        let options = GameOptions::parse("version:1\na:premier\n# c\na:dernier\nb:x\na:troisieme\n");
        assert_eq!(options.get("a"), Some("troisieme"));
        assert_eq!(options.keys().collect::<Vec<_>>(), vec!["version", "a", "b"]);
        assert_eq!(
            options.to_text(),
            "version:1\na:troisieme\n# c\nb:x\n"
        );
        assert_eq!(options.len(), 3);

        let mut modified = GameOptions::parse("a:1\na:2\n");
        modified.set("a", "3");
        assert_eq!(modified.to_text(), "a:3\n");
        assert_eq!(modified.get("a"), Some("3"));
    }

    /// BOM ignoré et CRLF accepté à la lecture ; sortie LF sans BOM.
    #[test]
    fn bom_et_crlf() {
        let options = GameOptions::parse("\u{feff}lang:fr_fr\r\na:1\r\n");
        assert_eq!(options.language(), "fr_fr");
        assert_eq!(options.get("a"), Some("1"));
        assert_eq!(options.to_text(), "lang:fr_fr\na:1\n");

        let dir = tempdir().expect("dossier temporaire");
        let path = dir.path().join("options.txt");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"version:1\r\nlang:en_us\r\n");
        fs::write(&path, &bytes).expect("écriture");
        let loaded = GameOptions::load(&path).expect("chargement");
        assert_eq!(loaded.get("version"), Some("1"));
        assert_eq!(loaded.language(), "en_us");

        let saved = dir.path().join("sans_bom.txt");
        loaded.save(&saved).expect("sauvegarde");
        assert_eq!(
            fs::read(&saved).expect("lecture"),
            b"version:1\nlang:en_us\n"
        );
    }

    /// Fins de ligne : fichier sans `\n` final normalisé, fichier vide vide,
    /// ligne vide seule conservée.
    #[test]
    fn fins_de_ligne_et_fichier_vide() {
        assert_eq!(GameOptions::parse("a:1").to_text(), "a:1\n");
        assert_eq!(GameOptions::parse("").to_text(), "");
        assert_eq!(GameOptions::parse("\n").to_text(), "\n");
        assert_eq!(GameOptions::parse("a:1\n\n").to_text(), "a:1\n\n");
    }

    /// Un fichier non UTF-8 produit une erreur lisible sans panique.
    #[test]
    fn fichier_non_utf8_erreur_lisible() {
        let dir = tempdir().expect("dossier temporaire");
        let path = dir.path().join("corrompu.txt");
        fs::write(&path, [b'l', b'a', 0xFF, b'\n']).expect("écriture");

        let err = GameOptions::load(&path).expect_err("doit échouer");
        let message = err.to_string();
        assert!(message.contains("UTF-8"), "message inattendu : {message}");
        assert!(
            message.contains("corrompu.txt"),
            "chemin absent du message : {message}"
        );
        assert!(matches!(err, Error::Io { .. }));
        // Le fichier d'origine n'a pas été modifié par la lecture en échec.
        assert_eq!(fs::read(&path).expect("lecture"), [b'l', b'a', 0xFF, b'\n']);
    }

    /// `save` n'émet aucun fichier temporaire résiduel et remplace le contenu.
    #[test]
    fn ecriture_atomique_sans_residu() {
        let dir = tempdir().expect("dossier temporaire");
        let path = dir.path().join("options.txt");
        fs::write(&path, "ancien:contenu\n").expect("écriture initiale");

        let options = GameOptions::parse("lang:fr_fr\n");
        options.save(&path).expect("sauvegarde");
        assert_eq!(fs::read_to_string(&path).expect("lecture"), "lang:fr_fr\n");

        let noms: Vec<String> = fs::read_dir(dir.path())
            .expect("listing")
            .map(|entry| {
                entry
                    .expect("entrée")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(noms, vec!["options.txt".to_string()]);
    }

    /// Si le renommage final échoue, le temporaire est nettoyé.
    #[test]
    fn echec_rename_nettoie_le_temporaire() {
        let dir = tempdir().expect("dossier temporaire");
        let cible = dir.path().join("cible");
        fs::create_dir(&cible).expect("dossier cible");

        let options = GameOptions::parse("lang:fr_fr\n");
        let err = options.save(&cible).expect_err("renommer sur un dossier échoue");
        let message = err.to_string();
        assert!(message.contains("cible"), "message inattendu : {message}");

        let restants: Vec<PathBuf> = fs::read_dir(dir.path())
            .expect("listing")
            .map(|entry| entry.expect("entrée").path())
            .collect();
        assert_eq!(restants, vec![cible]);
    }

    /// Dossier parent absent : erreur lisible, rien n'est créé.
    #[test]
    fn dossier_parent_absent_erreur() {
        let dir = tempdir().expect("dossier temporaire");
        let path = dir.path().join("absent").join("options.txt");
        let options = GameOptions::parse("lang:fr_fr\n");
        let err = options.save(&path).expect_err("le dossier parent manque");
        assert!(err.to_string().contains("options.txt"));
        assert!(!dir.path().join("absent").exists());
    }

    /// Les permissions du fichier existant sont recopiées lors du remplacement.
    #[cfg(unix)]
    #[test]
    fn permissions_conservees() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().expect("dossier temporaire");
        let path = dir.path().join("options.txt");
        fs::write(&path, "lang:en_us\n").expect("écriture");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");

        let options = GameOptions::parse("lang:fr_fr\n");
        options.save(&path).expect("sauvegarde");
        let mode = fs::metadata(&path)
            .expect("métadonnées")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    /// Valeurs par défaut des helpers sur un fichier vide, alignées sur
    /// `Options.java`.
    #[test]
    fn defaults_helpers() {
        for options in [GameOptions::parse(""), GameOptions::default()] {
            assert_eq!(options.language(), "en_us");
            assert_eq!(options.render_distance(), 12);
            assert_eq!(options.simulation_distance(), 12);
            assert_eq!(options.graphics_mode(), GraphicsMode::Fancy);
            assert!(!options.fullscreen());
            assert_eq!(options.max_fps(), 120);
            assert_eq!(options.fov(), 70);
            assert_eq!(options.gui_scale(), 0);
            assert!(options.pause_on_lost_focus());
            assert!(!options.auto_jump());
            assert_eq!(options.chat_visibility(), ChatVisibility::Full);
            assert!(options.resource_packs().is_empty());
            assert!(options.incompatible_resource_packs().is_empty());
            assert_eq!(options.get_bool("absente"), None);
        }
    }

    /// Écriture et relecture des helpers typiques, avec bornes et casse.
    #[test]
    fn helpers_ecriture_bornes_et_tolerance() {
        let mut options = GameOptions::default();
        options.set_language("fr_fr");
        assert_eq!(options.get("lang"), Some("fr_fr"));

        options.set_render_distance(0);
        assert_eq!(options.get("renderDistance"), Some("2"));
        options.set_render_distance(99);
        assert_eq!(options.get("renderDistance"), Some("32"));
        assert_eq!(options.render_distance(), 32);

        options.set_simulation_distance(1);
        assert_eq!(options.get("simulationDistance"), Some("5"));
        options.set_simulation_distance(64);
        assert_eq!(options.get("simulationDistance"), Some("32"));
        assert_eq!(options.simulation_distance(), 32);

        options.set_graphics_mode(GraphicsMode::Fast);
        assert_eq!(options.get("graphicsMode"), Some("0"));
        assert_eq!(options.graphics_mode(), GraphicsMode::Fast);
        options.set_graphics_mode(GraphicsMode::Fabulous);
        assert_eq!(options.get("graphicsMode"), Some("2"));
        assert_eq!(options.graphics_mode(), GraphicsMode::Fabulous);

        options.set_fullscreen(true);
        assert_eq!(options.get("fullscreen"), Some("true"));
        assert!(options.fullscreen());
        options.set_fullscreen(false);
        assert!(!options.fullscreen());

        options.set_max_fps(5);
        assert_eq!(options.get("maxFps"), Some("10"));
        options.set_max_fps(999);
        assert_eq!(options.get("maxFps"), Some("260"));
        assert_eq!(options.max_fps(), 260);

        options.set_fov(70);
        assert_eq!(options.get("fov"), Some("0.0"));
        assert_eq!(options.fov(), 70);
        options.set_fov(110);
        assert_eq!(options.get("fov"), Some("1.0"));
        assert_eq!(options.fov(), 110);
        options.set_fov(500);
        assert_eq!(options.get("fov"), Some("1.0"));
        options.set_fov(30);
        assert_eq!(options.get("fov"), Some("-1.0"));
        assert_eq!(options.fov(), 30);

        options.set_gui_scale(100);
        assert_eq!(options.get("guiScale"), Some("16"));
        assert_eq!(options.gui_scale(), 16);
        options.set_gui_scale(0);
        assert_eq!(options.gui_scale(), 0);

        options.set_pause_on_lost_focus(false);
        assert_eq!(options.get("pauseOnLostFocus"), Some("false"));
        assert!(!options.pause_on_lost_focus());
        options.set_auto_jump(true);
        assert_eq!(options.get("autoJump"), Some("true"));
        assert!(options.auto_jump());

        options.set_chat_visibility(ChatVisibility::Hidden);
        assert_eq!(options.get("chatVisibility"), Some("2"));
        assert_eq!(options.chat_visibility(), ChatVisibility::Hidden);

        options.set_bool("flag", true);
        assert_eq!(options.get("flag"), Some("true"));
        options.set_bool("flag", false);
        assert_eq!(options.get("flag"), Some("false"));
    }

    /// Valeurs invalides et hors bornes : défauts ou bornage, jamais de panique.
    #[test]
    fn helpers_valeurs_invalides_et_hors_bornes() {
        let options = GameOptions::parse(
            "renderDistance:abc\nsimulationDistance:-4\ngraphicsMode:9\n\
             fullscreen:OUI\nmaxFps:0\nfov:abc\nguiScale:-2\n\
             pauseOnLostFocus:TRUE\nautoJump:False\nchatVisibility:99\n",
        );
        assert_eq!(options.render_distance(), 12);
        assert_eq!(options.simulation_distance(), 5);
        assert_eq!(options.graphics_mode(), GraphicsMode::Fancy);
        assert!(!options.fullscreen());
        assert_eq!(options.max_fps(), 10);
        assert_eq!(options.fov(), 70);
        assert_eq!(options.gui_scale(), 0);
        assert!(options.pause_on_lost_focus());
        assert!(!options.auto_jump());
        assert_eq!(options.chat_visibility(), ChatVisibility::Full);

        let extremes = GameOptions::parse(
            "renderDistance:-7\nsimulationDistance:99\nmaxFps:999\n\
             guiScale:100\nfov:12.5\n",
        );
        assert_eq!(extremes.render_distance(), 2);
        assert_eq!(extremes.simulation_distance(), 32);
        assert_eq!(extremes.max_fps(), 260);
        assert_eq!(extremes.gui_scale(), 16);
        assert_eq!(extremes.fov(), 110);

        let bools = GameOptions::parse("a:true\nb:FALSE\nc: true \nd:oui\n");
        assert_eq!(bools.get_bool("a"), Some(true));
        assert_eq!(bools.get_bool("b"), Some(false));
        assert_eq!(bools.get_bool("c"), Some(true));
        assert_eq!(bools.get_bool("d"), None);
    }

    /// Listes de packs : JSON Vanilla, guillemets/antislashs/virgules/accents,
    /// ordre, dédoublonnage à l'écriture, tolérance aux valeurs invalides.
    #[test]
    fn listes_de_packs_json() {
        let raw = concat!(
            "resourcePacks:[\"vanilla\",\"file/Beau Pack, été.zip\",",
            "\"file/a\\\"b.zip\",\"dossier\\\\épée\"]\n",
            "incompatibleResourcePacks:[]\n",
        );
        let mut options = GameOptions::parse(raw);
        assert_eq!(
            options.resource_packs(),
            vec![
                "vanilla",
                "file/Beau Pack, été.zip",
                "file/a\"b.zip",
                "dossier\\épée",
            ]
        );
        assert!(options.incompatible_resource_packs().is_empty());

        options.set_resource_packs(&[
            "file/Mon Pack.zip".to_string(),
            "vanilla".to_string(),
            "file/Mon Pack.zip".to_string(),
            "dossier/épée".to_string(),
        ]);
        assert_eq!(
            options.get("resourcePacks"),
            Some(r#"["file/Mon Pack.zip","vanilla","dossier/épée"]"#)
        );
        options.set_incompatible_resource_packs(&[
            "file/\"spécial\", été.zip".to_string(),
            "file/\"spécial\", été.zip".to_string(),
        ]);
        assert_eq!(
            options.get("incompatibleResourcePacks"),
            Some(r#"["file/\"spécial\", été.zip"]"#)
        );

        let reparsed = GameOptions::parse(&options.to_text());
        assert_eq!(
            reparsed.resource_packs(),
            vec!["file/Mon Pack.zip", "vanilla", "dossier/épée"]
        );
        assert_eq!(
            reparsed.incompatible_resource_packs(),
            vec!["file/\"spécial\", été.zip"]
        );

        options.set_resource_packs(&[]);
        assert_eq!(options.get("resourcePacks"), Some("[]"));
        assert!(options.resource_packs().is_empty());

        let invalides = GameOptions::parse(
            "resourcePacks:[\"a\",\nincompatibleResourcePacks:pas du json\n",
        );
        assert!(invalides.resource_packs().is_empty());
        assert!(invalides.incompatible_resource_packs().is_empty());

        let non_chaines = GameOptions::parse("resourcePacks:[\"a\",1,\"b\"]\n");
        assert!(non_chaines.resource_packs().is_empty());

        let doublons_lus = GameOptions::parse("resourcePacks:[\"a\",\"a\",\"b\"]\n");
        assert_eq!(doublons_lus.resource_packs(), vec!["a", "a", "b"]);
    }

    /// Clés/valeurs invalides pour `set` : clés ignorées, retours à la ligne
    /// remplacés par des espaces pour garder un fichier réanalysable.
    #[test]
    fn set_sanitise_les_retours_a_la_ligne() {
        let mut options = GameOptions::default();
        options.set("", "x");
        options.set("a:b", "x");
        options.set("#commentaire", "x");
        assert!(options.is_empty());
        assert_eq!(options.to_text(), "");

        options.set("lang", "fr\r\nfr");
        assert_eq!(options.get("lang"), Some("fr fr"));
        assert_eq!(options.to_text(), "lang:fr fr\n");

        options.set("cle\nmulti", "valeur\rsimple");
        assert_eq!(options.get("cle multi"), Some("valeur simple"));

        let reparsed = GameOptions::parse(&options.to_text());
        assert_eq!(reparsed, options);
    }

    /// Un chemin pointant sur un dossier ne panique pas et renvoie une erreur.
    #[cfg(unix)]
    #[test]
    fn load_dossier_renvoie_erreur() {
        let dir = tempdir().expect("dossier temporaire");
        let err = GameOptions::load(dir.path()).expect_err("un dossier n'est pas un fichier");
        assert!(matches!(err, Error::Io { .. }));
        let message = err.to_string();
        assert!(
            message.contains(&dir.path().display().to_string()),
            "chemin absent du message : {message}"
        );
    }
}
