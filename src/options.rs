// options.rs - État persistant des options + liste défilante (portage OptionsList /
// AbstractSelectionList / OptionInstance de Minecraft 1.20.1).
//
// Les écrans ne sont que des tables d'options, ce qui rend l'ajout d'un
// sous-écran trivial. La description des options (identifiants `Opt`, specs,
// captions, widgets, cellules/lignes) vit dans `crate::data::options_spec`,
// réexportée ici pour la compatibilité des chemins existants.
//
// ── Persistance `options.txt` ────────────────────────────────────────────────
// Portage de `Options.load()` / `Options.save()` : une ligne `clé:valeur` par
// option, dans l'ordre exact d'`Options.processOptions` (`WRITE_ORDER`), en
// tête `version:3465` (data version 1.20.1). Les clés et les valeurs sont
// celles de Vanilla (`vanilla_key`, `CycleCodec`), les keybinds viennent de
// `crate::data::binds` (`key_key.forward:key.keyboard.w`). Le chargement est
// tolérant : clé inconnue ignorée, valeur invalide clampée ou laissée par
// défaut, fichier absent → défauts puis écriture. L'écriture se fait 1 s après
// la dernière modification (`save_if_dirty`, débouncé) et à la fermeture
// (`Drop`).
//
// Géométrie exacte (OptionsList) :
//   y0 = 32, y1 = height − 32, itemHeight = 25, rowWidth = 400,
//   rowTop(i) = y0 + 4 − scroll + i*itemHeight,
//   big   = 1 widget 310×20 à x = width/2 − 155,
//   small = 2 widgets 150×20 à x = width/2 − 155 et +160,
//   scrollbar à x = width/2 + 156, Done (200×20) à (width/2 − 100, height − 27).

pub use crate::data::options_spec::*;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::data::binds;

/// Version de données 1.20.1 (`SharedConstants.getCurrentVersion()`), écrite en
/// première ligne d'`options.txt` (`Options.save`).
pub const DATA_VERSION: &str = "3465";

/// Nom du fichier de persistance, à la racine du jeu (comme `.minecraft/options.txt`).
pub const OPTIONS_FILE: &str = "options.txt";

/// Délai entre la dernière modification et l'écriture (`save_if_dirty`).
pub const SAVE_DEBOUNCE: Duration = Duration::from_secs(1);

/// État persistant des options.
pub struct OptionsState {
    num: HashMap<Opt, f64>,
    idx: HashMap<Opt, usize>,
    /// Modes vidéo du moniteur courant (`options.fullscreen.resolution`) :
    /// index 0 = « Current », puis les modes réels (`window.video_modes()`).
    video_modes: Vec<String>,
    /// Les modes ont-ils déjà été lus (évite une requête moniteur par frame) ?
    video_modes_loaded: bool,
    // ── Persistance (`options.txt`) ──
    /// Chemin du fichier (racine du jeu par défaut).
    path: PathBuf,
    /// Le fichier a-t-il été lu (ou considéré absent) ? Tant que non, l'état
    /// reste purement en mémoire (tests) et n'écrit rien.
    loaded: bool,
    /// Modifications non encore écrites.
    dirty: bool,
    /// Instant de la dernière modification (debounce).
    last_change: Instant,
    /// `lang` (code de langue, ex. `en_us`).
    language: String,
    /// `lastServer` (dernière adresse de connexion directe).
    last_server: String,
    /// `pauseOnLostFocus` (pause quand la fenêtre perd le focus).
    pause_on_lost_focus: bool,
    /// `advancedItemTooltips` (bascule `F3+H`) : infobulles avancées.
    advanced_item_tooltips: bool,
    /// `fullscreenResolution` (mode vidéo préféré), écrit en fin de fichier.
    fullscreen_resolution: Option<String>,
    // ── Champs `Options` hors OptionInstance / hors widget (`processOptions`) ──
    /// `resourcePacks` (`List<String>`, JSON, défaut `[]`).
    resource_packs: Vec<String>,
    /// `incompatibleResourcePacks` (`List<String>`, JSON, défaut `[]`).
    incompatible_resource_packs: Vec<String>,
    /// `hideServerAddress` (booléen brut, défaut `false`).
    hide_server_address: bool,
    /// `overrideWidth` / `overrideHeight` (entiers bruts, défaut `0`).
    override_width: i32,
    override_height: i32,
    /// `useNativeTransport` (booléen brut, défaut `true`).
    use_native_transport: bool,
    /// `tutorialStep` (`TutorialSteps.getName()`, défaut `movement`).
    tutorial_step: String,
    /// `glDebugVerbosity` (entier brut, défaut `1`).
    gl_debug_verbosity: i32,
    /// `skipMultiplayerWarning`, `skipRealms32bitWarning`, `joinedFirstServer`,
    /// `hideBundleTutorial` (booléens bruts, défaut `false`).
    skip_multiplayer_warning: bool,
    skip_realms32bit_warning: bool,
    joined_first_server: bool,
    hide_bundle_tutorial: bool,
    /// `syncChunkWrites` (booléen brut, défaut `Util.getPlatform() == WINDOWS`).
    sync_chunk_writes: bool,
    /// `telemetryOptInExtra` (`OptionInstance<Boolean>`, défaut `false`).
    telemetry_opt_in_extra: bool,
    /// `onboardAccessibility` (booléen brut, défaut `true`).
    onboard_accessibility: bool,
}

impl Default for OptionsState {
    fn default() -> Self {
        Self {
            num: HashMap::new(),
            idx: HashMap::new(),
            video_modes: Vec::new(),
            video_modes_loaded: false,
            path: PathBuf::from(OPTIONS_FILE),
            loaded: false,
            dirty: false,
            last_change: Instant::now(),
            language: "en_us".to_string(),
            last_server: String::new(),
            pause_on_lost_focus: true,
            advanced_item_tooltips: false,
            fullscreen_resolution: None,
            resource_packs: Vec::new(),
            incompatible_resource_packs: Vec::new(),
            hide_server_address: false,
            override_width: 0,
            override_height: 0,
            use_native_transport: true,
            tutorial_step: "movement".to_string(),
            gl_debug_verbosity: 1,
            skip_multiplayer_warning: false,
            skip_realms32bit_warning: false,
            joined_first_server: false,
            hide_bundle_tutorial: false,
            // `Options.syncWrites = Util.getPlatform() == Util.OS.WINDOWS`.
            sync_chunk_writes: cfg!(target_os = "windows"),
            telemetry_opt_in_extra: false,
            onboard_accessibility: true,
        }
    }
}

impl OptionsState {
    pub fn get(&self, opt: Opt) -> f64 {
        match self.num.get(&opt) {
            Some(v) => *v,
            None => spec_default_num(opt),
        }
    }
    pub fn index(&self, opt: Opt) -> usize {
        match self.idx.get(&opt) {
            Some(v) => *v,
            None => spec_default_idx(opt),
        }
    }
    /// Modifie une valeur (slider). Marque l'état à sauvegarder si elle change.
    pub fn set(&mut self, opt: Opt, v: f64) {
        let changed = self.get(opt) != v;
        self.num.insert(opt, v);
        if changed {
            self.mark_dirty();
        }
    }
    /// Modifie l'index d'un cycle. Marque l'état à sauvegarder si elle change.
    pub fn set_index(&mut self, opt: Opt, v: usize) {
        let changed = self.index(opt) != v;
        self.idx.insert(opt, v);
        if changed {
            if opt == Opt::FullscreenRes {
                self.sync_fullscreen_resolution();
            }
            if opt == Opt::ForceUnicodeFont {
                crate::language::set_force_unicode(v == 1);
            }
            self.mark_dirty();
        }
    }
    /// Accès moteur utiles.
    pub fn render_distance(&self) -> i32 {
        (self.get(Opt::RenderDistance).round() as i32).clamp(2, 32)
    }
    /// Modes vidéo réels du moniteur (`options.fullscreen.resolution`).
    pub fn video_modes(&self) -> &[String] {
        &self.video_modes
    }
    /// Vrai après la première lecture des modes du moniteur.
    pub fn video_modes_loaded(&self) -> bool {
        self.video_modes_loaded
    }
    pub fn set_video_modes(&mut self, modes: Vec<String>) {
        self.video_modes = modes;
        self.video_modes_loaded = true;
        // Résout la résolution préférée lue dans `options.txt` (les modes du
        // moniteur n'étaient pas encore connus au chargement).
        if let Some(mode) = self.fullscreen_resolution.clone() {
            if let Some(pos) = self.video_modes.iter().position(|m| *m == mode) {
                self.idx.insert(Opt::FullscreenRes, pos + 1);
            }
        }
    }

    // ─────────────────────────── Persistance ────────────────────────────────

    /// Chemin du fichier `options.txt` utilisé par cet état.
    pub fn options_path(&self) -> &Path {
        &self.path
    }

    /// L'état a-t-il été initialisé depuis `options.txt` (`load`/`ensure_loaded`) ?
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Y a-t-il des modifications non écrites (options ou keybinds) ?
    pub fn is_dirty(&self) -> bool {
        self.dirty || binds::is_dirty()
    }

    /// Modifications locales non écrites, hors keybinds (état des touches) — tests.
    pub fn has_pending_changes(&self) -> bool {
        self.dirty
    }

    /// Charge `options.txt` une seule fois (au premier appel).
    pub fn ensure_loaded(&mut self) {
        if !self.loaded {
            self.load();
        }
    }

    /// Charge `options.txt` depuis le chemin par défaut.
    pub fn load(&mut self) {
        self.load_from(self.path.clone());
    }

    /// Charge un fichier donné (`Options.load`) : tolérant aux clés inconnues,
    /// valeurs invalides clampées, fichier absent → défauts. Un fichier absent
    /// programme une écriture (le fichier par défaut est créé).
    pub fn load_from(&mut self, path: impl Into<PathBuf>) {
        self.path = path.into();
        self.loaded = true;
        self.dirty = false;
        self.last_change = Instant::now();
        binds::clear_dirty();
        let debug = std::env::var_os("MC_OPTIONS_DEBUG").is_some();
        match std::fs::read_to_string(&self.path) {
            Ok(text) => {
                let lines = self.apply_file(&text);
                if debug {
                    let fwd = binds::bind_index("key.forward")
                        .map(binds::key_of)
                        .unwrap_or_default();
                    eprintln!(
                        "[OPTIONS] lu {} ({} ligne(s)) : renderDistance={} fov={} lang={} lastServer={:?} key.forward={}",
                        self.path.display(), lines, self.render_distance(), self.get(Opt::Fov),
                        self.language, self.last_server, fwd
                    );
                }
            }
            Err(_) => {
                // Fichier absent (ou illisible) : défauts Vanilla, à écrire.
                self.dirty = true;
                if debug {
                    eprintln!(
                        "[OPTIONS] {} absent — défauts puis écriture",
                        self.path.display()
                    );
                }
            }
        }
    }

    /// Écrit `options.txt` (`Options.save`) et acquitte les modifications.
    /// Sans `load`/`load_from` préalable, ne fait rien (état de test en mémoire).
    pub fn save(&mut self) {
        if !self.loaded {
            return;
        }
        if self.write_file().is_ok() {
            self.dirty = false;
            binds::clear_dirty();
            if std::env::var_os("MC_OPTIONS_DEBUG").is_some() {
                eprintln!("[OPTIONS] écrit {}", self.path.display());
            }
        }
    }

    /// Écrit si nécessaire, au plus tôt `SAVE_DEBOUNCE` après la dernière
    /// modification (à appeler chaque frame). Retourne `true` si écrit.
    pub fn save_if_dirty(&mut self) -> bool {
        if !self.loaded || !self.is_dirty() {
            return false;
        }
        let mut wait = self.last_change.elapsed();
        if binds::is_dirty() {
            wait = wait.min(binds::last_change_elapsed());
        }
        if wait < SAVE_DEBOUNCE {
            return false;
        }
        self.save();
        true
    }

    /// Contenu exact d'`options.txt` pour l'état courant (en-tête `version`,
    /// options dans l'ordre Vanilla, keybinds, `fullscreenResolution` en fin).
    pub fn file_contents(&self) -> String {
        self.file_contents_with(&binds::option_lines())
    }

    /// Variante avec les lignes de binds fournies (test du fichier de référence,
    /// sans dépendre de l'état global des touches).
    pub(crate) fn file_contents_with(&self, bind_lines: &[(String, String)]) -> String {
        let mut out = String::new();
        out.push_str("version:");
        out.push_str(DATA_VERSION);
        out.push('\n');
        for entry in WRITE_ORDER {
            match entry {
                VanillaEntry::Opt(opt) => {
                    out.push_str(vanilla_key(*opt));
                    out.push(':');
                    out.push_str(&self.value_string(*opt));
                    out.push('\n');
                }
                VanillaEntry::Lang => {
                    out.push_str("lang:");
                    out.push_str(&self.language);
                    out.push('\n');
                }
                VanillaEntry::LastServer => {
                    out.push_str("lastServer:");
                    out.push_str(&self.last_server);
                    out.push('\n');
                }
                VanillaEntry::ResourcePacks => {
                    out.push_str("resourcePacks:");
                    out.push_str(&json_string_list(&self.resource_packs));
                    out.push('\n');
                }
                VanillaEntry::IncompatibleResourcePacks => {
                    out.push_str("incompatibleResourcePacks:");
                    out.push_str(&json_string_list(&self.incompatible_resource_packs));
                    out.push('\n');
                }
                VanillaEntry::HideServerAddress => {
                    push_bool_line(&mut out, "hideServerAddress", self.hide_server_address);
                }
                VanillaEntry::AdvancedItemTooltips => {
                    push_bool_line(&mut out, "advancedItemTooltips", self.advanced_item_tooltips);
                }
                VanillaEntry::PauseOnLostFocus => {
                    push_bool_line(&mut out, "pauseOnLostFocus", self.pause_on_lost_focus);
                }
                VanillaEntry::OverrideWidth => {
                    out.push_str("overrideWidth:");
                    out.push_str(&self.override_width.to_string());
                    out.push('\n');
                }
                VanillaEntry::OverrideHeight => {
                    out.push_str("overrideHeight:");
                    out.push_str(&self.override_height.to_string());
                    out.push('\n');
                }
                VanillaEntry::UseNativeTransport => {
                    push_bool_line(&mut out, "useNativeTransport", self.use_native_transport);
                }
                VanillaEntry::TutorialStep => {
                    out.push_str("tutorialStep:");
                    out.push_str(&self.tutorial_step);
                    out.push('\n');
                }
                VanillaEntry::GlDebugVerbosity => {
                    out.push_str("glDebugVerbosity:");
                    out.push_str(&self.gl_debug_verbosity.to_string());
                    out.push('\n');
                }
                VanillaEntry::SkipMultiplayerWarning => {
                    push_bool_line(&mut out, "skipMultiplayerWarning", self.skip_multiplayer_warning);
                }
                VanillaEntry::SkipRealms32bitWarning => {
                    push_bool_line(
                        &mut out,
                        "skipRealms32bitWarning",
                        self.skip_realms32bit_warning,
                    );
                }
                VanillaEntry::JoinedFirstServer => {
                    push_bool_line(&mut out, "joinedFirstServer", self.joined_first_server);
                }
                VanillaEntry::HideBundleTutorial => {
                    push_bool_line(&mut out, "hideBundleTutorial", self.hide_bundle_tutorial);
                }
                VanillaEntry::SyncChunkWrites => {
                    push_bool_line(&mut out, "syncChunkWrites", self.sync_chunk_writes);
                }
                VanillaEntry::TelemetryOptInExtra => {
                    push_bool_line(&mut out, "telemetryOptInExtra", self.telemetry_opt_in_extra);
                }
                VanillaEntry::OnboardAccessibility => {
                    push_bool_line(&mut out, "onboardAccessibility", self.onboard_accessibility);
                }
                VanillaEntry::Binds => {
                    for (key, value) in bind_lines {
                        out.push_str(key);
                        out.push(':');
                        out.push_str(value);
                        out.push('\n');
                    }
                }
                VanillaEntry::FullscreenResolution => {
                    if let Some(mode) = &self.fullscreen_resolution {
                        out.push_str("fullscreenResolution:");
                        out.push_str(mode);
                        out.push('\n');
                    }
                }
            }
        }
        out
    }

    /// Applique une ligne `clé:valeur` (`Options.processOptions`). Retourne
    /// `false` pour une clé inconnue (ignorée).
    pub fn apply_line(&mut self, key: &str, value: &str) -> bool {
        if key == "version" {
            return true;
        }
        if binds::apply_option(key, value) {
            return true;
        }
        match key {
            "lang" => {
                self.language = value.to_string();
                return true;
            }
            "lastServer" => {
                self.last_server = value.to_string();
                return true;
            }
            // `Options.isTrue` : toute valeur autre que « true » vaut false.
            "advancedItemTooltips" => {
                self.advanced_item_tooltips = value == "true";
                return true;
            }
            "pauseOnLostFocus" => {
                self.pause_on_lost_focus = value == "true";
                return true;
            }
            "fullscreenResolution" => {
                self.set_fullscreen_resolution(value);
                return true;
            }
            // `resourcePacks` / `incompatibleResourcePacks` : GSON
            // `List<String>` (`Options.readPackList`), tolérance : valeur
            // illisible → liste vide (défaut Vanilla).
            "resourcePacks" => {
                self.resource_packs = parse_pack_list(value).unwrap_or_default();
                return true;
            }
            "incompatibleResourcePacks" => {
                self.incompatible_resource_packs = parse_pack_list(value).unwrap_or_default();
                return true;
            }
            // Booléens bruts : `Options.isTrue` (`"true".equals(s)`).
            "hideServerAddress" => {
                self.hide_server_address = value == "true";
                return true;
            }
            // Entiers bruts : `Integer.parseInt` ; invalide → défaut conservé.
            "overrideWidth" => {
                if let Ok(v) = value.trim().parse::<i32>() {
                    self.override_width = v;
                }
                return true;
            }
            "overrideHeight" => {
                if let Ok(v) = value.trim().parse::<i32>() {
                    self.override_height = v;
                }
                return true;
            }
            "useNativeTransport" => {
                self.use_native_transport = value == "true";
                return true;
            }
            // `TutorialSteps.getByName` : nom inconnu → `none`.
            "tutorialStep" => {
                self.tutorial_step = tutorial_step_by_name(value).to_string();
                return true;
            }
            "glDebugVerbosity" => {
                if let Ok(v) = value.trim().parse::<i32>() {
                    self.gl_debug_verbosity = v;
                }
                return true;
            }
            "skipMultiplayerWarning" => {
                self.skip_multiplayer_warning = value == "true";
                return true;
            }
            "skipRealms32bitWarning" => {
                self.skip_realms32bit_warning = value == "true";
                return true;
            }
            "joinedFirstServer" => {
                self.joined_first_server = value == "true";
                return true;
            }
            "hideBundleTutorial" => {
                self.hide_bundle_tutorial = value == "true";
                return true;
            }
            "syncChunkWrites" => {
                self.sync_chunk_writes = value == "true";
                return true;
            }
            // `OptionInstance<Boolean>` : codec JSON booléen strict ; valeur
            // invalide → défaut conservé (`DataResult.error` côté Java).
            "telemetryOptInExtra" => {
                match value.trim() {
                    "true" => self.telemetry_opt_in_extra = true,
                    "false" => self.telemetry_opt_in_extra = false,
                    _ => {}
                }
                return true;
            }
            "onboardAccessibility" => {
                self.onboard_accessibility = value == "true";
                return true;
            }
            _ => {}
        }
        match opt_of_vanilla_key(key) {
            Some(opt) => {
                self.apply_opt_value(opt, value);
                if opt == Opt::ForceUnicodeFont {
                    crate::language::set_force_unicode(self.index(opt) == 1);
                }
                true
            }
            None => false,
        }
    }

    /// Valeur `options.txt` d'une option (codec Vanilla : booléen, entier,
    /// double, JSON pour `renderClouds`/`mainHand`/`soundDevice`).
    fn value_string(&self, opt: Opt) -> String {
        match spec(opt) {
            Spec::Slider { .. } => {
                let v = self.get(opt);
                if opt == Opt::Fov {
                    // `Codec.DOUBLE.xmap` : (fov − 70) / 40 (70 → 0.0, 110 → 1.0).
                    fmt_double((v - 70.0) / 40.0)
                } else if is_int_codec(opt) {
                    format!("{}", v.round() as i64)
                } else {
                    fmt_double(v)
                }
            }
            Spec::Cycle { labels, .. } => {
                let idx = self.index(opt).min(labels.len().saturating_sub(1));
                match cycle_codec(opt) {
                    Some(CycleCodec::Bool) => if idx == 0 { "false" } else { "true" }.to_string(),
                    Some(CycleCodec::BoolChat) => {
                        if idx == 0 { "true" } else { "false" }.to_string()
                    }
                    Some(CycleCodec::Int) => idx.to_string(),
                    Some(CycleCodec::Cloud) => ["\"false\"", "\"fast\"", "\"true\""]
                        .get(idx)
                        .copied()
                        .unwrap_or("\"false\"")
                        .to_string(),
                    Some(CycleCodec::MainHand) => {
                        if idx == 0 { "\"right\"" } else { "\"left\"" }.to_string()
                    }
                    Some(CycleCodec::SoundDevice) => "\"\"".to_string(),
                    // `FullscreenRes` est écrit par `fullscreenResolution`.
                    None => String::new(),
                }
            }
            Spec::Plain => String::new(),
        }
    }

    /// Applique la valeur d'une option avec la tolérance de `Options.load` :
    /// valeur illisible → défaut conservé ; hors bornes → clampée.
    fn apply_opt_value(&mut self, opt: Opt, value: &str) {
        match spec(opt) {
            Spec::Slider { min, max, .. } => {
                if opt == Opt::Fov {
                    if let Ok(norm) = value.parse::<f64>() {
                        if norm.is_finite() {
                            let v = (norm.clamp(-1.0, 1.0) * 40.0 + 70.0)
                                .round()
                                .clamp(min, max);
                            self.put_num(opt, v);
                        }
                    }
                    return;
                }
                let Ok(v) = value.parse::<f64>() else { return };
                if !v.is_finite() {
                    return;
                }
                let v = if is_int_codec(opt) { v.round() } else { v };
                self.put_num(opt, v.clamp(min, max));
            }
            Spec::Cycle { labels, .. } => {
                if opt == Opt::FullscreenRes {
                    return; // porté par `fullscreenResolution`
                }
                if let Some(idx) = parse_cycle_value(opt, value, labels.len()) {
                    self.put_idx(opt, idx.min(labels.len().saturating_sub(1)));
                }
            }
            Spec::Plain => {}
        }
    }

    /// Écrit une valeur sans marquer de modification (chargement).
    fn put_num(&mut self, opt: Opt, v: f64) {
        self.num.insert(opt, v);
    }

    /// Écrit un index sans marquer de modification (chargement).
    fn put_idx(&mut self, opt: Opt, v: usize) {
        self.idx.insert(opt, v);
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
        self.last_change = Instant::now();
    }

    /// Répercute l'index du cycle `FullscreenRes` sur `fullscreenResolution`
    /// (« Current » = aucun mode préféré, comme `Window.getPreferredFullscreenVideoMode`).
    fn sync_fullscreen_resolution(&mut self) {
        let i = self.index(Opt::FullscreenRes);
        self.fullscreen_resolution = if i == 0 {
            None
        } else {
            self.video_modes.get(i - 1).cloned()
        };
    }

    fn set_fullscreen_resolution(&mut self, value: &str) {
        let v = value.trim();
        if v.is_empty() {
            self.fullscreen_resolution = None;
            return;
        }
        self.fullscreen_resolution = Some(v.to_string());
        if self.video_modes_loaded {
            if let Some(pos) = self.video_modes.iter().position(|m| m == v) {
                self.put_idx(Opt::FullscreenRes, pos + 1);
            }
        }
    }

    /// Applique tout le fichier ; retourne le nombre de lignes lues.
    fn apply_file(&mut self, text: &str) -> usize {
        let mut n = 0;
        for line in text.lines() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.is_empty() {
                continue;
            }
            n += 1;
            // `OPTION_SPLITTER` (`Splitter.on(':').limit(2)`) : la valeur peut
            // contenir des `:` ; une ligne sans `:` est ignorée.
            if let Some((key, value)) = line.split_once(':') {
                self.apply_line(key, value);
            }
        }
        n
    }

    fn write_file(&self) -> std::io::Result<()> {
        std::fs::write(&self.path, self.file_contents())
    }

    /// `lang` (code de langue persisté).
    pub fn language(&self) -> &str {
        &self.language
    }
    pub fn set_language(&mut self, code: &str) {
        if self.language != code {
            self.language = code.to_string();
            self.mark_dirty();
        }
    }

    /// `lastServer` (dernière adresse de connexion directe).
    pub fn last_server(&self) -> &str {
        &self.last_server
    }
    pub fn set_last_server(&mut self, address: &str) {
        if self.last_server != address {
            self.last_server = address.to_string();
            self.mark_dirty();
        }
    }

    /// `advancedItemTooltips` (`Options.advancedItemTooltips`).
    pub fn advanced_item_tooltips(&self) -> bool {
        self.advanced_item_tooltips
    }
    pub fn set_advanced_item_tooltips(&mut self, advanced: bool) {
        if self.advanced_item_tooltips != advanced {
            self.advanced_item_tooltips = advanced;
            self.mark_dirty();
        }
    }

    /// `pauseOnLostFocus`.
    pub fn pause_on_lost_focus(&self) -> bool {
        self.pause_on_lost_focus
    }
    pub fn set_pause_on_lost_focus(&mut self, pause: bool) {
        if self.pause_on_lost_focus != pause {
            self.pause_on_lost_focus = pause;
            self.mark_dirty();
        }
    }

    /// Mode vidéo préféré (`fullscreenResolution`).
    pub fn fullscreen_resolution(&self) -> Option<&str> {
        self.fullscreen_resolution.as_deref()
    }

    // ── Champs `Options` hors widgets (`options.txt`) ────────────────────────

    /// `Options.forceUnicodeFont` (bouton de l'écran Langue).
    pub fn force_unicode_font(&self) -> bool {
        self.index(Opt::ForceUnicodeFont) == 1
    }
    pub fn set_force_unicode_font(&mut self, on: bool) {
        self.set_index(Opt::ForceUnicodeFont, usize::from(on));
    }

    /// `resourcePacks` (`List<String>` du fichier `options.txt`).
    pub fn resource_packs(&self) -> &[String] {
        &self.resource_packs
    }
    pub fn set_resource_packs(&mut self, packs: Vec<String>) {
        if self.resource_packs != packs {
            self.resource_packs = packs;
            self.mark_dirty();
        }
    }

    /// `incompatibleResourcePacks`.
    pub fn incompatible_resource_packs(&self) -> &[String] {
        &self.incompatible_resource_packs
    }
    pub fn set_incompatible_resource_packs(&mut self, packs: Vec<String>) {
        if self.incompatible_resource_packs != packs {
            self.incompatible_resource_packs = packs;
            self.mark_dirty();
        }
    }

    /// `hideServerAddress` (masque l'adresse dans la liste des serveurs).
    pub fn hide_server_address(&self) -> bool {
        self.hide_server_address
    }
    pub fn set_hide_server_address(&mut self, hide: bool) {
        if self.hide_server_address != hide {
            self.hide_server_address = hide;
            self.mark_dirty();
        }
    }

    /// `overrideWidth` / `overrideHeight` (0 = taille automatique).
    pub fn override_width(&self) -> i32 {
        self.override_width
    }
    pub fn set_override_width(&mut self, width: i32) {
        if self.override_width != width {
            self.override_width = width;
            self.mark_dirty();
        }
    }
    pub fn override_height(&self) -> i32 {
        self.override_height
    }
    pub fn set_override_height(&mut self, height: i32) {
        if self.override_height != height {
            self.override_height = height;
            self.mark_dirty();
        }
    }

    /// `useNativeTransport` (Netty natif sur Linux).
    pub fn use_native_transport(&self) -> bool {
        self.use_native_transport
    }
    pub fn set_use_native_transport(&mut self, on: bool) {
        if self.use_native_transport != on {
            self.use_native_transport = on;
            self.mark_dirty();
        }
    }

    /// `tutorialStep` (`TutorialSteps.getName()`).
    pub fn tutorial_step(&self) -> &str {
        &self.tutorial_step
    }
    /// `TutorialSteps.getByName` : nom inconnu → `none`.
    pub fn set_tutorial_step(&mut self, step: &str) {
        let step = tutorial_step_by_name(step).to_string();
        if self.tutorial_step != step {
            self.tutorial_step = step;
            self.mark_dirty();
        }
    }

    /// `glDebugVerbosity`.
    pub fn gl_debug_verbosity(&self) -> i32 {
        self.gl_debug_verbosity
    }
    pub fn set_gl_debug_verbosity(&mut self, level: i32) {
        if self.gl_debug_verbosity != level {
            self.gl_debug_verbosity = level;
            self.mark_dirty();
        }
    }

    /// `skipMultiplayerWarning`.
    pub fn skip_multiplayer_warning(&self) -> bool {
        self.skip_multiplayer_warning
    }
    pub fn set_skip_multiplayer_warning(&mut self, skip: bool) {
        if self.skip_multiplayer_warning != skip {
            self.skip_multiplayer_warning = skip;
            self.mark_dirty();
        }
    }

    /// `skipRealms32bitWarning`.
    pub fn skip_realms32bit_warning(&self) -> bool {
        self.skip_realms32bit_warning
    }
    pub fn set_skip_realms32bit_warning(&mut self, skip: bool) {
        if self.skip_realms32bit_warning != skip {
            self.skip_realms32bit_warning = skip;
            self.mark_dirty();
        }
    }

    /// `joinedFirstServer`.
    pub fn joined_first_server(&self) -> bool {
        self.joined_first_server
    }
    pub fn set_joined_first_server(&mut self, joined: bool) {
        if self.joined_first_server != joined {
            self.joined_first_server = joined;
            self.mark_dirty();
        }
    }

    /// `hideBundleTutorial`.
    pub fn hide_bundle_tutorial(&self) -> bool {
        self.hide_bundle_tutorial
    }
    pub fn set_hide_bundle_tutorial(&mut self, hide: bool) {
        if self.hide_bundle_tutorial != hide {
            self.hide_bundle_tutorial = hide;
            self.mark_dirty();
        }
    }

    /// `syncChunkWrites` (défaut `Util.getPlatform() == WINDOWS`).
    pub fn sync_chunk_writes(&self) -> bool {
        self.sync_chunk_writes
    }
    pub fn set_sync_chunk_writes(&mut self, sync: bool) {
        if self.sync_chunk_writes != sync {
            self.sync_chunk_writes = sync;
            self.mark_dirty();
        }
    }

    /// `telemetryOptInExtra` (`OptionInstance<Boolean>`).
    pub fn telemetry_opt_in_extra(&self) -> bool {
        self.telemetry_opt_in_extra
    }
    pub fn set_telemetry_opt_in_extra(&mut self, on: bool) {
        if self.telemetry_opt_in_extra != on {
            self.telemetry_opt_in_extra = on;
            self.mark_dirty();
        }
    }

    /// `onboardAccessibility` (écran d'accueil Accessibilité au démarrage).
    pub fn onboard_accessibility(&self) -> bool {
        self.onboard_accessibility
    }
    pub fn set_onboard_accessibility(&mut self, on: bool) {
        if self.onboard_accessibility != on {
            self.onboard_accessibility = on;
            self.mark_dirty();
        }
    }
}

impl Drop for OptionsState {
    /// À la fermeture (`Options.save` implicite) : écrit les modifications en
    /// attente. Les états jamais chargés (tests) n'écrivent rien.
    fn drop(&mut self) {
        if self.loaded && self.is_dirty() {
            let _ = self.write_file();
        }
    }
}

/// Sérialise une liste de chaînes comme `GSON.toJson(List<String>)` :
/// `[]` ou `["a","b"]` (sans espaces, guillemets échappés par serde_json).
fn json_string_list(list: &[String]) -> String {
    serde_json::to_string(list).unwrap_or_else(|_| "[]".to_string())
}

/// Relit `Options.readPackList` : tableau JSON de chaînes ; `null` → liste
/// vide ; JSON invalide ou type incorrect → `None` (l'appelant ignore).
fn parse_pack_list(value: &str) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(value.trim()).ok()?;
    match v {
        serde_json::Value::Null => Some(Vec::new()),
        serde_json::Value::Array(items) => items
            .into_iter()
            .map(|item| match item {
                serde_json::Value::String(s) => Some(s),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

fn push_bool_line(out: &mut String, key: &str, value: bool) {
    out.push_str(key);
    out.push(':');
    out.push_str(if value { "true" } else { "false" });
    out.push('\n');
}

/// Formate un double comme Java (`Double.toString` / GSON) : « 1.0 » et non
/// « 1 », « 0.4375 », « 1.0E-4 » toléré.
fn fmt_double(v: f64) -> String {
    if !v.is_finite() {
        return "0.0".to_string();
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

/// Analyse la valeur d'un cycle (`OptionInstance` codec) : booléens `true`/
/// `false` (et 1/0), entiers clampés, chaînes JSON de `renderClouds`/`mainHand`.
/// `None` : valeur invalide → défaut conservé.
fn parse_cycle_value(opt: Opt, value: &str, len: usize) -> Option<usize> {
    let v = value.trim();
    let unquoted = v
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v);
    let clamp = |i: i64| Some(i.clamp(0, len.saturating_sub(1) as i64) as usize);
    match cycle_codec(opt)? {
        CycleCodec::Bool => match v {
            "true" => Some(1),
            "false" => Some(0),
            _ => v.parse::<i64>().ok().and_then(clamp),
        },
        CycleCodec::BoolChat => match v {
            "true" => Some(0),
            "false" => Some(1),
            _ => v.parse::<i64>().ok().and_then(clamp),
        },
        CycleCodec::Int => v.parse::<i64>().ok().and_then(clamp),
        CycleCodec::Cloud => match unquoted {
            "true" => Some(2),
            "fast" => Some(1),
            "false" => Some(0),
            _ => v.parse::<i64>().ok().and_then(clamp),
        },
        CycleCodec::MainHand => match unquoted {
            "right" => Some(0),
            "left" => Some(1),
            _ => v.parse::<i64>().ok().and_then(clamp),
        },
        // Une seule entrée : « System Default » (chaîne quelconque → défaut).
        CycleCodec::SoundDevice => Some(0),
    }
}

/// Libellés d'un cycle : modes réels du moniteur pour `FullscreenRes`
/// (« Current » + `video_modes`), libellés statiques sinon.
fn cycle_labels(opt: Opt, s: &OptionsState) -> Vec<Cow<'static, str>> {
    if opt == Opt::FullscreenRes {
        let mut v = vec![Cow::Borrowed(label(
            "options.fullscreen.current",
            "Current",
        ))];
        v.extend(s.video_modes().iter().map(|m| Cow::Owned(m.clone())));
        v
    } else if let Spec::Cycle { labels, .. } = spec(opt) {
        labels.iter().map(|l| Cow::Borrowed(*l)).collect()
    } else {
        Vec::new()
    }
}

fn cycle_len(opt: Opt, s: &OptionsState) -> usize {
    if opt == Opt::FullscreenRes {
        1 + s.video_modes().len()
    } else if let Spec::Cycle { labels, .. } = spec(opt) {
        labels.len()
    } else {
        0
    }
}

/// Construit le widget d'une option à partir de l'état.
pub fn widget(opt: Opt, s: &OptionsState) -> Widget {
    match spec(opt) {
        Spec::Slider {
            min,
            max,
            step,
            percent,
            int,
            ..
        } => Widget::Slider {
            value: s.get(opt),
            min,
            max,
            step,
            percent,
            int,
        },
        Spec::Cycle { .. } => Widget::Cycle {
            labels: cycle_labels(opt, s),
            index: s.index(opt),
        },
        Spec::Plain => Widget::Plain,
    }
}

/// Applique une fraction de slider [0,1].
pub fn set_slider(opt: Opt, s: &mut OptionsState, t: f64) {
    if let Spec::Slider { min, max, step, .. } = spec(opt) {
        let mut v = min + t.clamp(0.0, 1.0) * (max - min);
        if step > 0.0 {
            v = (v / step).round() * step;
        }
        s.set(opt, v.clamp(min, max));
    }
}

/// Fait avancer (forward) ou reculer un bouton cyclique.
pub fn cycle(opt: Opt, s: &mut OptionsState, forward: bool) {
    if !option_enabled(opt) {
        return;
    }
    let n = cycle_len(opt, s).max(1);
    let cur = s.index(opt);
    let next = if forward {
        (cur + 1) % n
    } else {
        (cur + n - 1) % n
    };
    s.set_index(opt, next);
}

/// Écran de sous-options (liste défilante).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SubScreen {
    Sound,
    Video,
    Chat,
    Accessibility,
    Mouse,
    Skin,
    Controls,
    Online,
}

impl SubScreen {
    /// Clé de traduction Vanilla du titre (`OptionsSubScreen`).
    pub fn title_key(self) -> &'static str {
        match self {
            SubScreen::Sound => "options.sounds.title",
            SubScreen::Video => "options.videoTitle",
            SubScreen::Chat => "options.chat.title",
            SubScreen::Accessibility => "options.accessibility.title",
            SubScreen::Mouse => "options.mouse_settings.title",
            SubScreen::Skin => "options.skinCustomisation.title",
            SubScreen::Controls => "controls.title",
            SubScreen::Online => "options.online.title",
        }
    }
    /// Repli anglais exact (`assets/minecraft/lang/en_us.json` 1.20.1).
    fn title_fallback(self) -> &'static str {
        match self {
            SubScreen::Sound => "Music & Sound Options",
            SubScreen::Video => "Video Settings",
            SubScreen::Chat => "Chat Settings...",
            SubScreen::Accessibility => "Accessibility Settings...",
            SubScreen::Mouse => "Mouse Settings",
            SubScreen::Skin => "Skin Customization",
            SubScreen::Controls => "Controls",
            SubScreen::Online => "Online Options",
        }
    }
    /// Titre affiché (traduction `language.json`, repli anglais sinon).
    pub fn title(self) -> &'static str {
        let key = self.title_key();
        let s = crate::minecraft_data::lang(key);
        if s.is_empty() {
            self.title_fallback()
        } else {
            s
        }
    }
    /// Position verticale du titre (MouseSettings l'affiche en y=5 ; Controls en y=15).
    pub fn title_y(self) -> f32 {
        match self {
            SubScreen::Mouse => 5.0,
            SubScreen::Controls => 15.0,
            _ => 20.0,
        }
    }
    /// Sous-écran avec un pied de page à deux boutons (Accessibility).
    pub fn double_footer(self) -> bool {
        matches!(self, SubScreen::Accessibility)
    }
    /// Vrai si l'écran est une liste défilante (sinon layout direct).
    pub fn uses_list(self) -> bool {
        !matches!(self, SubScreen::Skin | SubScreen::Controls)
    }
}

fn entry_from(opt: Opt, s: &OptionsState) -> Cell {
    Cell {
        opt,
        caption: caption(opt),
        widget: widget(opt, s),
    }
}

/// Construit la liste d'entrées d'un sous-écran (ordre Vanilla).
pub fn build(sub: SubScreen, s: &OptionsState) -> Vec<Entry> {
    let small_pairs = |opts: &[Opt]| -> Vec<Entry> {
        let mut v = Vec::new();
        let mut i = 0;
        while i < opts.len() {
            let a = entry_from(opts[i], s);
            let b = if i + 1 < opts.len() {
                Some(entry_from(opts[i + 1], s))
            } else {
                None
            };
            v.push(Entry::Small(a, b));
            i += 2;
        }
        v
    };
    match sub {
        SubScreen::Sound => vec![
            Entry::Big(entry_from(Opt::MasterVol, s)),
            Entry::Small(
                entry_from(Opt::MusicVol, s),
                Some(entry_from(Opt::RecordsVol, s)),
            ),
            Entry::Small(
                entry_from(Opt::WeatherVol, s),
                Some(entry_from(Opt::BlocksVol, s)),
            ),
            Entry::Small(
                entry_from(Opt::HostileVol, s),
                Some(entry_from(Opt::NeutralVol, s)),
            ),
            Entry::Small(
                entry_from(Opt::PlayerVol, s),
                Some(entry_from(Opt::AmbientVol, s)),
            ),
            Entry::Small(entry_from(Opt::VoiceVol, s), None),
            Entry::Big(entry_from(Opt::SoundDevice, s)),
            Entry::Small(
                entry_from(Opt::ShowSubtitles, s),
                Some(entry_from(Opt::DirectionalAudio, s)),
            ),
        ],
        SubScreen::Video => {
            let opts = [
                Opt::Graphics,
                Opt::RenderDistance,
                Opt::PrioritizeChunks,
                Opt::SimulationDistance,
                Opt::SmoothLighting,
                Opt::MaxFramerate,
                Opt::VSync,
                Opt::ViewBobbing,
                Opt::GuiScale,
                Opt::AttackIndicator,
                Opt::Brightness,
                Opt::Clouds,
                Opt::Fullscreen,
                Opt::Particles,
                Opt::Mipmaps,
                Opt::EntityShadows,
                Opt::ScreenEffectScale,
                Opt::EntityDistance,
                Opt::FovEffects,
                Opt::ShowAutosave,
                Opt::GlintSpeed,
                Opt::GlintStrength,
            ];
            let mut v = vec![
                Entry::Big(entry_from(Opt::FullscreenRes, s)),
                Entry::Big(entry_from(Opt::BiomeBlend, s)),
            ];
            v.extend(small_pairs(&opts));
            v
        }
        SubScreen::Chat => small_pairs(&[
            Opt::ChatVisibility,
            Opt::ChatColors,
            Opt::ChatLinks,
            Opt::ChatLinksPrompt,
            Opt::ChatOpacity,
            Opt::TextBackgroundOpacity,
            Opt::ChatScale,
            Opt::ChatLineSpacing,
            Opt::ChatDelay,
            Opt::ChatWidth,
            Opt::ChatHeightFocused,
            Opt::ChatHeightUnfocused,
            Opt::Narrator,
            Opt::AutoSuggestions,
            Opt::HideMatchedNames,
            Opt::ReducedDebugInfo,
            Opt::OnlyShowSecureChat,
        ]),
        SubScreen::Accessibility => small_pairs(&[
            Opt::Narrator,
            Opt::ShowSubtitles,
            Opt::HighContrast,
            Opt::AutoJump,
            Opt::TextBackgroundOpacity,
            Opt::BackgroundForChatOnly,
            Opt::ChatOpacity,
            Opt::ChatLineSpacing,
            Opt::ChatDelay,
            Opt::NotificationDisplayTime,
            Opt::ToggleCrouch,
            Opt::ToggleSprint,
            Opt::ScreenEffectScale,
            Opt::FovEffects,
            Opt::DarknessEffectScale,
            Opt::DamageTiltStrength,
            Opt::GlintSpeed,
            Opt::GlintStrength,
            Opt::HideLightningFlash,
            Opt::DarkMojangStudiosBackground,
            Opt::PanoramaSpeed,
        ]),
        SubScreen::Mouse => small_pairs(&[
            Opt::Sensitivity,
            Opt::InvertYMouse,
            Opt::MouseWheelSensitivity,
            Opt::DiscreteMouseScroll,
            Opt::Touchscreen,
            Opt::RawMouseInput,
        ]),
        SubScreen::Online => small_pairs(&[Opt::RealmsNotifications, Opt::AllowServerListing]),
        // Écrans à layout direct (pas de liste).
        SubScreen::Skin | SubScreen::Controls => Vec::new(),
    }
}

// ─────────────────────────── Géométrie de la liste ───────────────────────────

/// `OptionsList` : région comprise entre y0 = 32 et y1 = height − 32, pas de 25.
pub const ITEM_HEIGHT: i32 = 25;

pub fn list_y0() -> i32 {
    32
}
pub fn list_y1(height: i32) -> i32 {
    height - 32
}

pub fn max_scroll(n: usize, height: i32) -> f64 {
    let content = (n as i32) * ITEM_HEIGHT;
    let inner = (list_y1(height) - list_y0()) - 4;
    (content - inner).max(0) as f64
}

pub fn row_top(scroll: f64, i: usize, height: i32) -> i32 {
    let _ = height;
    list_y0() + 4 - scroll as i32 + (i as i32) * ITEM_HEIGHT
}

pub fn scrollbar_x(width: i32) -> i32 {
    width / 2 + 156
}

pub fn widget_rects(entry: &Entry, width: i32, top: i32) -> Vec<[f32; 4]> {
    let x = (width / 2 - 155) as f32;
    let y = top as f32;
    match entry {
        Entry::Big(_) => vec![[x, y, 310.0, 20.0]],
        Entry::Small(_, Some(_)) => vec![[x, y, 150.0, 20.0], [x + 160.0, y, 150.0, 20.0]],
        Entry::Small(_, None) => vec![[x, y, 150.0, 20.0]],
    }
}

pub fn cell_at_ref(entry: &Entry, i: usize) -> Option<&Cell> {
    match entry {
        Entry::Big(c) => (i == 0).then_some(c),
        Entry::Small(a, b) => match i {
            0 => Some(a),
            1 => b.as_ref(),
            _ => None,
        },
    }
}

/// Applique une modification à toutes les cellules (utilisé pour resynchroniser).
pub fn refresh(entry: &mut Entry, s: &OptionsState) {
    entry.map(|c| {
        c.caption = caption(c.opt);
        c.widget = widget(c.opt, s);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_counts() {
        let s = OptionsState::default();
        assert_eq!(build(SubScreen::Sound, &s).len(), 8);
        assert_eq!(build(SubScreen::Video, &s).len(), 2 + 11);
        assert_eq!(build(SubScreen::Chat, &s).len(), 9); // 17 options → 9 lignes
        assert_eq!(build(SubScreen::Accessibility, &s).len(), 11); // 21 → 11
        assert_eq!(build(SubScreen::Mouse, &s).len(), 3); // 6 → 3
        assert_eq!(build(SubScreen::Online, &s).len(), 1); // 2 → 1
    }

    #[test]
    fn widget_positions_and_row_top() {
        let s = OptionsState::default();
        let e = build(SubScreen::Sound, &s);
        assert_eq!(widget_rects(&e[0], 320, 36), vec![[5.0, 36.0, 310.0, 20.0]]);
        assert_eq!(
            widget_rects(&e[1], 320, 61),
            vec![[5.0, 61.0, 150.0, 20.0], [165.0, 61.0, 150.0, 20.0]]
        );
        assert_eq!(row_top(0.0, 0, 240), 36);
        assert_eq!(row_top(0.0, 1, 240), 61);
        assert_eq!(scrollbar_x(320), 316);
    }

    #[test]
    fn slider_fraction_and_cycle() {
        let mut s = OptionsState::default();
        set_slider(Opt::MasterVol, &mut s, 1.0);
        assert!((s.get(Opt::MasterVol) - 1.0).abs() < 1e-9);
        set_slider(Opt::Brightness, &mut s, 0.0);
        assert!((s.get(Opt::Brightness) - 0.0).abs() < 1e-9);

        let before = s.index(Opt::ShowSubtitles);
        cycle(Opt::ShowSubtitles, &mut s, true);
        assert_eq!(s.index(Opt::ShowSubtitles), 1 - before);
        cycle(Opt::ShowSubtitles, &mut s, true);
        assert_eq!(s.index(Opt::ShowSubtitles), before);
    }

    #[test]
    fn labels() {
        let s = OptionsState::default();
        assert_eq!(
            entry_from(Opt::MasterVol, &s).label(),
            "Master Volume: 100%"
        );
        assert_eq!(
            entry_from(Opt::ShowSubtitles, &s).label(),
            "Show Subtitles: OFF"
        );
        assert_eq!(entry_from(Opt::Fov, &s).label(), "FOV: 70");
    }

    /// Titres des sous-écrans : clés Vanilla + repli anglais exact (sans
    /// `language.json` chargé en test).
    #[test]
    fn titres_vanilla() {
        let cases = [
            (
                SubScreen::Sound,
                "options.sounds.title",
                "Music & Sound Options",
            ),
            (SubScreen::Video, "options.videoTitle", "Video Settings"),
            (SubScreen::Chat, "options.chat.title", "Chat Settings..."),
            (
                SubScreen::Accessibility,
                "options.accessibility.title",
                "Accessibility Settings...",
            ),
            (
                SubScreen::Mouse,
                "options.mouse_settings.title",
                "Mouse Settings",
            ),
            (
                SubScreen::Skin,
                "options.skinCustomisation.title",
                "Skin Customization",
            ),
            (SubScreen::Controls, "controls.title", "Controls"),
            (SubScreen::Online, "options.online.title", "Online Options"),
        ];
        for (sub, key, fallback) in cases {
            assert_eq!(sub.title_key(), key);
            assert_eq!(sub.title(), fallback);
        }
    }

    /// Captions corrigées d'après `assets/minecraft/lang/en_us.json` (1.20.1).
    #[test]
    fn captions_conformes() {
        assert_eq!(caption(Opt::ChatOpacity), "Chat Text Opacity");
        assert_eq!(caption(Opt::ChatScale), "Chat Text Size");
        assert_eq!(caption(Opt::ChatHeightFocused), "Focused Height");
        assert_eq!(caption(Opt::ChatHeightUnfocused), "Unfocused Height");
        assert_eq!(caption(Opt::MouseWheelSensitivity), "Scroll Sensitivity");
        assert_eq!(caption(Opt::RealmsNotifications), "Realms News & Invites");
        assert_eq!(caption(Opt::NotificationDisplayTime), "Notification Time");
        assert_eq!(
            caption(Opt::TextBackgroundOpacity),
            "Text Background Opacity"
        );
        assert_eq!(caption(Opt::ShowAutosave), "Autosave Indicator");
        assert_eq!(caption(Opt::AutoSuggestions), "Command Suggestions");
        assert_eq!(caption(Opt::BackgroundForChatOnly), "Text Background");
        assert_eq!(caption(Opt::DarkMojangStudiosBackground), "Monochrome Logo");
        assert_eq!(caption(Opt::PanoramaSpeed), "Panorama Scroll Speed");
        assert_eq!(caption(Opt::SoundDevice), "Device");
        assert_eq!(caption(Opt::ToggleCrouch), "Sneak");
    }

    /// `options.chunks` : suffixe « chunks » sur Render/Simulation Distance.
    #[test]
    fn suffixe_chunks() {
        let s = OptionsState::default();
        assert_eq!(
            entry_from(Opt::RenderDistance, &s).label(),
            "Render Distance: 12 chunks"
        );
        assert_eq!(
            entry_from(Opt::SimulationDistance, &s).label(),
            "Simulation Distance: 12 chunks"
        );
        let mut m = OptionsState::default();
        set_slider(Opt::RenderDistance, &mut m, 0.0);
        assert_eq!(
            entry_from(Opt::RenderDistance, &m).label(),
            "Render Distance: 2 chunks"
        );
    }

    /// `options.framerate` (« %s fps ») et `options.framerateLimit.max` (« Unlimited »).
    #[test]
    fn suffixe_fps_et_unlimited() {
        let mut s = OptionsState::default();
        assert_eq!(
            entry_from(Opt::MaxFramerate, &s).label(),
            "Max Framerate: 120 fps"
        );
        set_slider(Opt::MaxFramerate, &mut s, 0.0);
        assert_eq!(
            entry_from(Opt::MaxFramerate, &s).label(),
            "Max Framerate: 10 fps"
        );
        set_slider(Opt::MaxFramerate, &mut s, 1.0);
        assert_eq!(
            entry_from(Opt::MaxFramerate, &s).label(),
            "Max Framerate: Unlimited"
        );
    }

    /// `options.chat.delay` : « None » à 0 s, sinon « %s seconds ».
    #[test]
    fn delai_de_chat() {
        let mut s = OptionsState::default();
        assert_eq!(entry_from(Opt::ChatDelay, &s).label(), "Chat Delay: None");
        s.set(Opt::ChatDelay, 2.5);
        assert_eq!(
            entry_from(Opt::ChatDelay, &s).label(),
            "Chat Delay: 2.5 seconds"
        );
    }

    /// Valeurs du narrateur (`options.narrator.*`).
    #[test]
    fn valeurs_narrateur() {
        let mut s = OptionsState::default();
        assert_eq!(entry_from(Opt::Narrator, &s).label(), "Narrator: OFF");
        cycle(Opt::Narrator, &mut s, true);
        assert_eq!(
            entry_from(Opt::Narrator, &s).label(),
            "Narrator: Narrates All"
        );
        cycle(Opt::Narrator, &mut s, true);
        assert_eq!(
            entry_from(Opt::Narrator, &s).label(),
            "Narrator: Narrates Chat"
        );
        cycle(Opt::Narrator, &mut s, true);
        assert_eq!(
            entry_from(Opt::Narrator, &s).label(),
            "Narrator: Narrates System"
        );
        cycle(Opt::Narrator, &mut s, true);
        assert_eq!(entry_from(Opt::Narrator, &s).label(), "Narrator: OFF");
    }

    /// `options.chat.visibility.full` = « Shown » (et non « Fully Visible »).
    #[test]
    fn valeurs_visibilite_chat() {
        let s = OptionsState::default();
        assert_eq!(entry_from(Opt::ChatVisibility, &s).label(), "Chat: Shown");
    }

    /// High Contrast est grisé : le pack `high_contrast` est absent
    /// (`AccessibilityOptionsScreen.init`) et un clic ne change pas la valeur.
    #[test]
    fn high_contrast_grise() {
        assert!(!option_enabled(Opt::HighContrast));
        assert!(option_enabled(Opt::AutoJump));
        let mut s = OptionsState::default();
        let before = s.index(Opt::HighContrast);
        cycle(Opt::HighContrast, &mut s, true);
        assert_eq!(
            s.index(Opt::HighContrast),
            before,
            "option grisée : pas de cycle"
        );
    }

    /// Fullscreen Resolution : liste les modes réels du moniteur fournis par
    /// l'application (« Current » en tête), et le cycle parcourt ces modes.
    #[test]
    fn liste_modes_video() {
        let mut s = OptionsState::default();
        s.set_video_modes(vec![
            "1920x1080@60 (24bit)".to_string(),
            "1280x720@60 (24bit)".to_string(),
        ]);
        let w = widget(Opt::FullscreenRes, &s);
        match w {
            Widget::Cycle { labels, index } => {
                assert_eq!(index, 0);
                assert_eq!(
                    labels.iter().map(|c| c.as_ref()).collect::<Vec<_>>(),
                    vec!["Current", "1920x1080@60 (24bit)", "1280x720@60 (24bit)"]
                );
            }
            _ => panic!("FullscreenRes doit être un cycle"),
        }
        cycle(Opt::FullscreenRes, &mut s, true);
        cycle(Opt::FullscreenRes, &mut s, true);
        assert_eq!(s.index(Opt::FullscreenRes), 2);
        assert_eq!(
            entry_from(Opt::FullscreenRes, &s).label(),
            "Fullscreen Resolution: 1280x720@60 (24bit)"
        );
        cycle(Opt::FullscreenRes, &mut s, true);
        assert_eq!(s.index(Opt::FullscreenRes), 0, "retour à « Current »");
        assert_eq!(
            entry_from(Opt::FullscreenRes, &s).label(),
            "Fullscreen Resolution: Current"
        );
    }

    // ─────────────────────────── Persistance ────────────────────────────────

    /// Fichier par défaut complet, écrit puis relu tel quel : mêmes clés et
    /// mêmes valeurs que Vanilla 1.20.1 (data version 3465) pour toutes les
    /// options portées. Référence : options.txt réel de 1.20.1 (mêmes lignes,
    /// options Java non portées retirées).
    const REFERENCE_DEFAUT: &str = "\
version:3465
autoJump:false
operatorItemsTab:false
autoSuggestions:true
chatColors:true
chatLinks:true
chatLinksPrompt:true
enableVsync:true
entityShadows:true
forceUnicodeFont:false
discrete_mouse_scroll:false
invertYMouse:false
realmsNotifications:true
reducedDebugInfo:false
showSubtitles:false
directionalAudio:false
touchscreen:false
fullscreen:false
bobView:true
toggleCrouch:false
toggleSprint:false
darkMojangStudiosBackground:false
hideLightningFlashes:false
mouseSensitivity:0.5
fov:0.0
screenEffectScale:1.0
fovEffectScale:1.0
darknessEffectScale:1.0
glintSpeed:0.5
glintStrength:0.75
damageTiltStrength:1.0
highContrast:false
gamma:0.5
renderDistance:12
simulationDistance:12
entityDistanceScaling:1.0
guiScale:0
particles:0
maxFps:120
graphicsMode:1
ao:true
prioritizeChunkUpdates:0
biomeBlendRadius:2
renderClouds:\"true\"
resourcePacks:[]
incompatibleResourcePacks:[]
lastServer:
lang:en_us
soundDevice:\"\"
chatVisibility:0
chatOpacity:1.0
chatLineSpacing:0.0
textBackgroundOpacity:0.5
backgroundForChatOnly:true
hideServerAddress:false
advancedItemTooltips:false
pauseOnLostFocus:true
overrideWidth:0
overrideHeight:0
chatHeightFocused:1.0
chatDelay:0.0
chatHeightUnfocused:0.4375
chatScale:1.0
chatWidth:1.0
notificationDisplayTime:1.0
mipmapLevels:4
useNativeTransport:true
mainHand:\"right\"
attackIndicator:1
narrator:0
tutorialStep:movement
mouseWheelSensitivity:1.0
rawMouseInput:true
glDebugVerbosity:1
skipMultiplayerWarning:false
skipRealms32bitWarning:false
hideMatchedNames:true
joinedFirstServer:false
hideBundleTutorial:false
syncChunkWrites:false
showAutosaveIndicator:true
allowServerListing:true
onlyShowSecureChat:false
panoramaScrollSpeed:1.0
telemetryOptInExtra:false
onboardAccessibility:true
key_key.attack:key.mouse.left
key_key.use:key.mouse.right
key_key.forward:key.keyboard.w
key_key.left:key.keyboard.a
key_key.back:key.keyboard.s
key_key.right:key.keyboard.d
key_key.jump:key.keyboard.space
key_key.sneak:key.keyboard.left.shift
key_key.sprint:key.keyboard.left.control
key_key.drop:key.keyboard.q
key_key.inventory:key.keyboard.e
key_key.chat:key.keyboard.t
key_key.playerlist:key.keyboard.tab
key_key.pickItem:key.mouse.middle
key_key.command:key.keyboard.slash
key_key.socialInteractions:key.keyboard.p
key_key.screenshot:key.keyboard.f2
key_key.togglePerspective:key.keyboard.f5
key_key.fullscreen:key.keyboard.f11
key_key.swapOffhand:key.keyboard.f
key_key.saveToolbarActivator:key.keyboard.c
key_key.loadToolbarActivator:key.keyboard.x
key_key.advancements:key.keyboard.l
key_key.hotbar.1:key.keyboard.1
key_key.hotbar.2:key.keyboard.2
key_key.hotbar.3:key.keyboard.3
key_key.hotbar.4:key.keyboard.4
key_key.hotbar.5:key.keyboard.5
key_key.hotbar.6:key.keyboard.6
key_key.hotbar.7:key.keyboard.7
key_key.hotbar.8:key.keyboard.8
key_key.hotbar.9:key.keyboard.9
soundCategory_master:1.0
soundCategory_music:1.0
soundCategory_record:1.0
soundCategory_weather:1.0
soundCategory_block:1.0
soundCategory_hostile:1.0
soundCategory_neutral:1.0
soundCategory_player:1.0
soundCategory_ambient:1.0
soundCategory_voice:1.0
modelPart_cape:true
modelPart_jacket:true
modelPart_left_sleeve:true
modelPart_right_sleeve:true
modelPart_left_pants_leg:true
modelPart_right_pants_leg:true
modelPart_hat:true
";

    /// Lignes `key_*` par défaut, dérivées de `BINDINGS` (sans état global).
    fn lignes_binds_defaut() -> Vec<(String, String)> {
        binds::vanilla_order()
            .into_iter()
            .map(|i| {
                let (id, display) = binds::BINDINGS[i];
                let bound = binds::parse_key(display).expect("touche par défaut analysable");
                (format!("key_{id}"), binds::name_of(bound))
            })
            .collect()
    }

    /// Le fichier par défaut est exactement la référence Vanilla (clés, ordre,
    /// valeurs, format des nombres/booléens/JSON).
    #[test]
    fn fichier_de_reference_par_defaut() {
        let s = OptionsState::default();
        assert_eq!(
            s.file_contents_with(&lignes_binds_defaut()),
            REFERENCE_DEFAUT
        );
    }

    /// `fov` est normalisé comme Vanilla : (fov − 70) / 40.
    #[test]
    fn fov_normalise() {
        let mut s = OptionsState::default();
        s.set(Opt::Fov, 90.0);
        assert!(s.file_contents().contains("\nfov:0.5\n"));
        s.set(Opt::Fov, 30.0);
        assert!(s.file_contents().contains("\nfov:-1.0\n"));
        s.set(Opt::Fov, 110.0);
        assert!(s.file_contents().contains("\nfov:1.0\n"));
    }

    fn chemin_temporaire(nom: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "minecraft_rs_{}_{}_{}.txt",
            nom,
            std::process::id(),
            nanos
        ))
    }

    /// Aller-retour complet : écriture → relecture → mêmes valeurs, et une
    /// réécriture du fichier relu est identique (stabilité).
    #[test]
    fn aller_retour_complet() {
        binds::reset_keys();
        let path = chemin_temporaire("roundtrip");

        let mut a = OptionsState::default();
        a.load_from(&path);
        a.set(Opt::RenderDistance, 6.0);
        a.set(Opt::Fov, 95.0);
        a.set(Opt::Sensitivity, 0.25);
        a.set_index(Opt::Clouds, 0);
        a.set_index(Opt::MainHand, 1);
        a.set_index(Opt::BackgroundForChatOnly, 1);
        a.set_language("fr_fr");
        a.set_last_server("localhost:25565");
        a.set_pause_on_lost_focus(false);
        a.set_advanced_item_tooltips(true);
        binds::set_key(binds::bind_index("key.forward").unwrap(), "KeyZ");
        a.save();
        let texte = std::fs::read_to_string(&path).unwrap();
        assert!(texte.contains("renderDistance:6\n"));
        assert!(texte.contains("fov:0.625\n"));
        assert!(texte.contains("lang:fr_fr\n"));
        assert!(texte.contains("lastServer:localhost:25565\n"));
        assert!(texte.contains("advancedItemTooltips:true\n"));
        assert!(texte.contains("key_key.forward:key.keyboard.z\n"));

        let mut b = OptionsState::default();
        b.load_from(&path);
        assert_eq!(b.render_distance(), 6);
        assert_eq!(b.get(Opt::Fov), 95.0);
        assert_eq!(b.get(Opt::Sensitivity), 0.25);
        assert_eq!(b.index(Opt::Clouds), 0);
        assert_eq!(b.index(Opt::MainHand), 1);
        assert_eq!(b.index(Opt::BackgroundForChatOnly), 1);
        assert_eq!(b.language(), "fr_fr");
        assert_eq!(b.last_server(), "localhost:25565");
        assert!(!b.pause_on_lost_focus());
        assert!(b.advanced_item_tooltips());
        assert_eq!(
            binds::key_of(binds::bind_index("key.forward").unwrap()),
            "Z"
        );

        // Réécriture stable (aucune modification → même fichier).
        b.save();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), texte);

        let _ = std::fs::remove_file(&path);
        binds::reset_keys();
    }

    /// Une clé inconnue est ignorée, sans casser le reste du fichier.
    #[test]
    fn cle_inconnue_ignoree() {
        binds::clear_dirty();
        let path = chemin_temporaire("inconnue");
        std::fs::write(
            &path,
            "version:3465\noptionInconnue:42\nrenderDistance:6\nkey_key.inconnu:key.keyboard.w\nlang:fr_fr\n",
        )
        .unwrap();
        let mut s = OptionsState::default();
        s.load_from(&path);
        assert_eq!(s.render_distance(), 6);
        assert_eq!(s.language(), "fr_fr");
        assert!(!s.has_pending_changes(), "fichier existant : rien à écrire");
        let _ = std::fs::remove_file(&path);
    }

    /// Valeur invalide : illisible → défaut conservé ; hors bornes → clampée.
    #[test]
    fn valeur_invalide_clamp_ou_defaut() {
        binds::clear_dirty();
        let path = chemin_temporaire("invalide");
        std::fs::write(
            &path,
            "renderDistance:999\nsimulationDistance:1\nfov:99\ngamma:-5\nchatVisibility:99\n\
             glintStrength:abc\nrenderClouds:\"pizza\"\nnarrator:7\nmainHand:\"up\"\nmouseSensitivity:2\n\
             guiScale:999\n",
        )
        .unwrap();
        let mut s = OptionsState::default();
        s.load_from(&path);
        assert_eq!(
            s.render_distance(),
            32,
            "renderDistance clampé à 32 (Vanilla)"
        );
        assert_eq!(
            s.get(Opt::SimulationDistance),
            5.0,
            "simulationDistance clampé à 5"
        );
        assert_eq!(s.get(Opt::Fov), 110.0, "fov clampé à 110");
        assert_eq!(s.get(Opt::Brightness), 0.0, "gamma clampé à 0");
        assert_eq!(
            s.index(Opt::ChatVisibility),
            2,
            "index clampé au dernier mode"
        );
        assert_eq!(s.get(Opt::GlintStrength), 0.75, "valeur illisible → défaut");
        assert_eq!(s.index(Opt::Clouds), 2, "chaîne inconnue → défaut");
        assert_eq!(s.index(Opt::Narrator), 3, "index clampé");
        assert_eq!(s.index(Opt::MainHand), 0, "chaîne inconnue → défaut");
        assert_eq!(s.get(Opt::Sensitivity), 1.0, "clampé à 1");
        assert_eq!(s.index(Opt::GuiScale), 4, "clampé au dernier mode");
        let _ = std::fs::remove_file(&path);
    }

    /// Fichier absent : défauts Vanilla, état marqué à écrire.
    #[test]
    fn fichier_absent_ecrit_les_defauts() {
        binds::reset_keys();
        let path = chemin_temporaire("absent");
        let _ = std::fs::remove_file(&path);
        let mut s = OptionsState::default();
        s.load_from(&path);
        assert_eq!(s.render_distance(), 12);
        assert_eq!(s.get(Opt::Fov), 70.0);
        assert!(
            s.has_pending_changes(),
            "fichier absent → écriture programmée"
        );
        assert!(!s.save_if_dirty(), "debounce : pas d'écriture immédiate");
        assert!(!path.exists());
        s.save();
        assert!(path.exists());
        let relu = std::fs::read_to_string(&path).unwrap();
        assert!(relu.starts_with("version:3465\n"));
        let _ = std::fs::remove_file(&path);
    }

    /// `save_if_dirty` n'écrit qu'après le debounce (1 s après la modification).
    #[test]
    fn sauvegarde_debounce() {
        binds::reset_keys();
        let path = chemin_temporaire("debounce");
        let mut s = OptionsState::default();
        s.load_from(&path);
        s.set(Opt::RenderDistance, 7.0);
        assert!(!s.save_if_dirty(), "trop tôt");
        assert!(!path.exists());
        std::thread::sleep(SAVE_DEBOUNCE + Duration::from_millis(50));
        assert!(s.save_if_dirty(), "après le délai");
        assert!(path.exists());
        assert!(!s.is_dirty());
        let _ = std::fs::remove_file(&path);
    }

    /// Un fichier par défaut relu puis réécrit est identique (aller-retour
    /// stable, y compris les binds).
    #[test]
    fn defauts_stables() {
        binds::reset_keys();
        let path = chemin_temporaire("stable");
        let s = OptionsState::default();
        std::fs::write(&path, s.file_contents()).unwrap();
        let mut t = OptionsState::default();
        t.load_from(&path);
        assert_eq!(t.file_contents(), s.file_contents());
        let _ = std::fs::remove_file(&path);
    }

    /// Les keybinds sont relus depuis `options.txt` (mêmes noms que Vanilla) et
    /// s'appliquent à l'état global lu par `input.rs`.
    #[test]
    fn binds_relus_et_appliques() {
        binds::reset_keys();
        let path = chemin_temporaire("binds");
        std::fs::write(
            &path,
            "key_key.forward:key.keyboard.z\nkey_key.attack:key.mouse.right\nkey_key.fullscreen:key.keyboard.unknown\n",
        )
        .unwrap();
        let mut s = OptionsState::default();
        s.load_from(&path);
        let fwd = binds::bind_index("key.forward").unwrap();
        let attack = binds::bind_index("key.attack").unwrap();
        let fs = binds::bind_index("key.fullscreen").unwrap();
        assert_eq!(binds::key_of(fwd), "Z");
        assert_eq!(binds::bound_key(attack), binds::BoundKey::Mouse(1));
        assert_eq!(binds::bound_key(fs), binds::BoundKey::Unknown);
        // Le fichier réécrit garde le rebind (nom Vanilla).
        assert!(s
            .file_contents()
            .contains("key_key.forward:key.keyboard.z\n"));
        let _ = std::fs::remove_file(&path);
        binds::reset_keys();
    }

    /// `fullscreenResolution` : écrit en fin de fichier seulement si un mode est
    /// choisi, et relu dans l'ordre du cycle une fois les modes connus.
    #[test]
    fn fullscreen_resolution_aller_retour() {
        let path = chemin_temporaire("fullscreen");
        let mut a = OptionsState::default();
        a.load_from(&path);
        a.set_video_modes(vec![
            "1920x1080@60 (24bit)".to_string(),
            "1280x720@60 (24bit)".to_string(),
        ]);
        assert!(!a.file_contents().contains("fullscreenResolution:"));
        a.set_index(Opt::FullscreenRes, 2);
        assert!(a
            .file_contents()
            .ends_with("fullscreenResolution:1280x720@60 (24bit)\n"));
        a.save();

        // Relecture avant que les modes soient connus, puis résolution.
        let mut b = OptionsState::default();
        b.load_from(&path);
        assert_eq!(b.index(Opt::FullscreenRes), 0, "modes pas encore connus");
        assert_eq!(b.fullscreen_resolution(), Some("1280x720@60 (24bit)"));
        b.set_video_modes(vec![
            "1920x1080@60 (24bit)".to_string(),
            "1280x720@60 (24bit)".to_string(),
        ]);
        assert_eq!(b.index(Opt::FullscreenRes), 2);
        // « Current » efface le mode préféré.
        b.set_index(Opt::FullscreenRes, 0);
        assert!(!b.file_contents().contains("fullscreenResolution:"));
        let _ = std::fs::remove_file(&path);
    }

    /// Champs `Options` hors widgets : écrits avec les valeurs par défaut
    /// Vanilla, aller-retour, tolérance des valeurs invalides.
    #[test]
    fn options_hors_widgets_aller_retour() {
        binds::clear_dirty();
        let path = chemin_temporaire("hors_widgets");
        std::fs::write(
            &path,
            "forceUnicodeFont:true\nresourcePacks:[\"vanilla\",\"fabric\"]\n\
             incompatibleResourcePacks:[\"old_pack\"]\nhideServerAddress:true\n\
             overrideWidth:1280\noverrideHeight:720\nuseNativeTransport:false\n\
             tutorialStep:punch_tree\nglDebugVerbosity:3\nskipMultiplayerWarning:true\n\
             skipRealms32bitWarning:true\njoinedFirstServer:true\nhideBundleTutorial:true\n\
             syncChunkWrites:true\ntelemetryOptInExtra:true\nonboardAccessibility:false\n",
        )
        .unwrap();
        let mut s = OptionsState::default();
        s.load_from(&path);
        assert!(s.force_unicode_font());
        assert_eq!(s.resource_packs(), ["vanilla", "fabric"]);
        assert_eq!(s.incompatible_resource_packs(), ["old_pack"]);
        assert!(s.hide_server_address());
        assert_eq!(s.override_width(), 1280);
        assert_eq!(s.override_height(), 720);
        assert!(!s.use_native_transport());
        assert_eq!(s.tutorial_step(), "punch_tree");
        assert_eq!(s.gl_debug_verbosity(), 3);
        assert!(s.skip_multiplayer_warning());
        assert!(s.skip_realms32bit_warning());
        assert!(s.joined_first_server());
        assert!(s.hide_bundle_tutorial());
        assert!(s.sync_chunk_writes());
        assert!(s.telemetry_opt_in_extra());
        assert!(!s.onboard_accessibility());
        let texte = s.file_contents();
        assert!(texte.contains("forceUnicodeFont:true\n"));
        assert!(texte.contains("resourcePacks:[\"vanilla\",\"fabric\"]\n"));
        assert!(texte.contains("incompatibleResourcePacks:[\"old_pack\"]\n"));
        assert!(texte.contains("tutorialStep:punch_tree\n"));
        assert!(texte.contains("overrideWidth:1280\n"));
        assert!(texte.contains("telemetryOptInExtra:true\n"));
        assert!(texte.contains("onboardAccessibility:false\n"));

        // Valeurs invalides : défauts Vanilla conservés / `none` pour
        // `tutorialStep`, tableaux invalides → liste vide.
        let path2 = chemin_temporaire("hors_widgets_invalide");
        std::fs::write(
            &path2,
            "resourcePacks:pasdujson\nincompatibleResourcePacks:{\"a\":1}\n\
             overrideWidth:abc\noverrideHeight:xyz\nglDebugVerbosity:nope\n\
             tutorialStep:inconnu\ntelemetryOptInExtra:1\nforceUnicodeFont:peutetre\n",
        )
        .unwrap();
        let mut t = OptionsState::default();
        t.load_from(&path2);
        assert!(t.resource_packs().is_empty());
        assert!(t.incompatible_resource_packs().is_empty());
        assert_eq!(t.override_width(), 0);
        assert_eq!(t.override_height(), 0);
        assert_eq!(t.gl_debug_verbosity(), 1);
        assert_eq!(t.tutorial_step(), "none", "getByName inconnu → none");
        assert!(!t.telemetry_opt_in_extra(), "JSON booléen strict");
        assert!(!t.force_unicode_font(), "valeur illisible → défaut");
        assert!(t.use_native_transport(), "défaut true");
        assert!(t.onboard_accessibility(), "défaut true");
        assert_eq!(
            t.sync_chunk_writes(),
            cfg!(target_os = "windows"),
            "défaut dépendant de l'OS"
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&path2);
    }

    /// `version:3465` en tête et clés uniques (format `clé:valeur`).
    #[test]
    fn entete_et_format_du_fichier() {
        let s = OptionsState::default();
        let texte = s.file_contents_with(&lignes_binds_defaut());
        assert!(texte.starts_with("version:3465\n"));
        let mut cles: Vec<&str> = Vec::new();
        for ligne in texte.lines() {
            let (k, v) = ligne.split_once(':').expect("chaque ligne a un ':'");
            assert!(!k.is_empty());
            assert!(!v.is_empty() || k == "lastServer", "valeur vide : {ligne}");
            cles.push(k);
        }
        let n = cles.len();
        cles.sort_unstable();
        cles.dedup();
        assert_eq!(cles.len(), n, "clé dupliquée");
    }
}
