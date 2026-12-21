//! État et logique **pure** de l'interface (testable sans affichage).
//!
//! Contient : onglets, journal console borné, progression d'installation et
//! phase de jeu. Aucune dépendance à egui ici : les tests valident les états
//! et transitions.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

use launcher_core::game_options::{
    ChatVisibility, GameOptions, GraphicsMode, DEFAULT_FOV, DEFAULT_GUI_SCALE, DEFAULT_LANGUAGE,
    DEFAULT_MAX_FPS, DEFAULT_RENDER_DISTANCE, DEFAULT_SIMULATION_DISTANCE,
};

use crate::backend::{ContentSnapshot, GameOptionsSnapshot};

/// Page affichée dans la zone principale.
///
/// Les pages `Overview`..`Servers` décrivent l'instance sélectionnée ; les
/// autres sont globales au launcher. Le gestionnaire multi-instances ne change
/// que la sélection, pas les pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Grille principale des instances (vue par défaut, façon Prism).
    #[default]
    Instances,
    /// Résumé de l'instance (nom, version, dossier, notes).
    Overview,
    /// Mods de l'instance (recherche Modrinth/CurseForge et contenu local).
    Mods,
    /// Journaux et console live.
    Logs,
    /// Réglages de l'instance (mémoire, JVM, résolution).
    InstanceSettings,
    /// Mondes, sauvegardes ZIP, import/export de l'instance.
    Backups,
    /// Captures d'écran de l'instance.
    Screenshots,
    /// Serveurs enregistrés dans `servers.dat`.
    Servers,
    /// Options du jeu (`options.txt` de l'instance).
    GameOptions,
    /// Packs de ressources de l'instance.
    ResourcePacks,
    /// Packs de shaders de l'instance.
    ShaderPacks,
    /// Notes libres de l'instance.
    Notes,
    /// Page « Pack géré » (Modrinth/CurseForge) d'une instance importée.
    ManagedPack,
    /// Autres journaux de l'instance.
    OtherLogs,
    /// Comptes hors ligne / Microsoft (global).
    Accounts,
    /// Réglages globaux du launcher.
    Settings,
    /// Résolution et chemin Java (global).
    Java,
    /// À propos et mises à jour (global).
    About,
}

impl Page {
    /// Vrai si la page dépend de l'instance sélectionnée.
    pub fn is_instance(self) -> bool {
        matches!(
            self,
            Page::Overview
                | Page::Mods
                | Page::Logs
                | Page::InstanceSettings
                | Page::Backups
                | Page::Screenshots
                | Page::Servers
                | Page::GameOptions
                | Page::ResourcePacks
                | Page::ShaderPacks
                | Page::Notes
                | Page::ManagedPack
                | Page::OtherLogs
        )
    }

    /// Clé de traduction du libellé de la page.
    pub fn label_key(self) -> &'static str {
        match self {
            Page::Instances => "page_instances",
            Page::Overview => "page_overview",
            Page::Mods => "page_mods",
            Page::Logs => "page_logs",
            Page::InstanceSettings => "page_instance_settings",
            Page::Backups => "page_backups",
            Page::Screenshots => "page_screenshots",
            Page::Servers => "page_servers",
            Page::GameOptions => "page_game_options",
            Page::ResourcePacks => "page_resource_packs",
            Page::ShaderPacks => "page_shader_packs",
            Page::Notes => "page_notes",
            Page::ManagedPack => "page_managed_pack",
            Page::OtherLogs => "page_other_logs",
            Page::Accounts => "page_accounts",
            Page::Settings => "page_settings",
            Page::Java => "page_java",
            Page::About => "page_about",
        }
    }

    /// Page d'accueil des instances (grille principale).
    pub fn instance_home() -> Self {
        Page::Instances
    }

    /// Clé i18n du libellé dans la fenêtre d'édition Prism (`PageContainer`).
    pub fn prism_label_key(self) -> &'static str {
        match self {
            Page::Overview => "prism_page_version",
            Page::Mods => "prism_page_mods",
            Page::Logs => "prism_page_log",
            Page::InstanceSettings => "prism_page_settings",
            Page::Backups => "prism_page_worlds",
            Page::Screenshots => "prism_page_screenshots",
            Page::Servers => "prism_page_servers",
            Page::GameOptions => "prism_page_game_options",
            Page::ResourcePacks => "prism_page_resource_packs",
            Page::ShaderPacks => "prism_page_shader_packs",
            Page::Notes => "prism_page_notes",
            Page::ManagedPack => "prism_page_managed_pack",
            Page::OtherLogs => "prism_page_other_logs",
            Page::Accounts => "prism_cat_accounts",
            Page::Settings => "prism_settings_title",
            Page::Java => "prism_cat_java",
            Page::About => "prism_about_title",
            Page::Instances => "page_instances",
        }
    }
}

/// Catégories de la fenêtre « Paramètres » façon Prism (`PageDialog`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    /// Comptes Microsoft / hors ligne.
    #[default]
    Accounts,
    /// Apparence (thème, Miaou, temps de jeu).
    Appearance,
    /// Langue de l'interface.
    Language,
    /// Java global et options de téléchargement.
    Java,
    /// Options Minecraft globales (mémoire min/max…).
    Minecraft,
    /// Options du launcher (tri, double-clic, dossier de données).
    Launcher,
    /// Clés API (Microsoft, CurseForge, Modrinth).
    Api,
    /// Proxy réseau.
    Proxy,
    /// Outils externes.
    Tools,
}

impl SettingsTab {
    /// Toutes les catégories dans l'ordre de Prism.
    pub const ALL: [SettingsTab; 9] = [
        SettingsTab::Accounts,
        SettingsTab::Appearance,
        SettingsTab::Language,
        SettingsTab::Java,
        SettingsTab::Minecraft,
        SettingsTab::Launcher,
        SettingsTab::Api,
        SettingsTab::Proxy,
        SettingsTab::Tools,
    ];

    /// Clé i18n du libellé.
    pub fn label_key(self) -> &'static str {
        match self {
            SettingsTab::Accounts => "prism_cat_accounts",
            SettingsTab::Appearance => "prism_cat_appearance",
            SettingsTab::Language => "prism_cat_language",
            SettingsTab::Java => "prism_cat_java",
            SettingsTab::Minecraft => "prism_cat_minecraft",
            SettingsTab::Launcher => "prism_cat_launcher",
            SettingsTab::Api => "prism_cat_api",
            SettingsTab::Proxy => "prism_cat_proxy",
            SettingsTab::Tools => "prism_cat_tools",
        }
    }
}

/// Page active du dialogue « Nouvelle instance ».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AddInstanceTab {
    /// Instance personnalisée (version, loader, mémoire).
    #[default]
    Custom,
    /// Importer un ZIP, une instance Prism/MultiMC ou un `.minecraft`.
    Import,
}

/// Résumé d'une instance affiché dans la liste latérale.
///
/// Construit depuis le manifeste du gestionnaire multi-instances ; la liste
/// complète alimente [`AppState::instances`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceSummary {
    /// Identifiant stable (nom de dossier ou UUID côté manager).
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Version Minecraft.
    pub version: String,
    /// Chargeur (`Vanilla`, `Fabric`…).
    pub loader: String,
    /// Groupe libre (affiché comme badge).
    pub group: String,
    /// Temps de jeu cumulé en secondes.
    pub play_seconds: u64,
    /// Chemin absolu de l'icône locale de l'instance, si un fichier image
    /// valide est associé (`icon.webp`, `icon.png`…).
    pub icon_path: Option<PathBuf>,
}

impl InstanceSummary {
    /// Résumé de l'instance unique actuelle.
    pub fn single(version: &str, loader: &str) -> Self {
        Self {
            id: "1.20.1".to_string(),
            name: format!("Minecraft {version}"),
            version: version.to_string(),
            loader: loader.to_string(),
            group: "Rustasium".to_string(),
            play_seconds: 0,
            icon_path: None,
        }
    }

    /// Convertit un résumé du gestionnaire multi-instances.
    pub fn from_core(summary: &launcher_core::instances::InstanceSummary) -> Self {
        // L'icône est stockée dans le dossier de l'instance (parent de `game/`) :
        // `icon.webp` / `icon.png` importé depuis Prism, ou un chemin relatif.
        let instance_dir = summary.game_dir.parent();
        let mut icon_path = None;
        if let Some(dir) = instance_dir {
            if let Some(icon) = summary.icon.as_deref() {
                let path = std::path::Path::new(icon);
                let safe = !path.is_absolute()
                    && !path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir));
                if safe {
                    let candidate = dir.join(path);
                    if candidate.is_file() {
                        icon_path = Some(candidate);
                    }
                }
            }
            if icon_path.is_none() {
                for name in ["icon.png", "icon.webp", "icon.jpg", "icon.jpeg"] {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        icon_path = Some(candidate);
                        break;
                    }
                }
            }
        }
        Self {
            id: summary.id.clone(),
            name: summary.name.clone(),
            version: summary.mc_version.clone(),
            loader: summary.loader.clone(),
            group: summary.group.clone(),
            play_seconds: summary.play_seconds,
            icon_path,
        }
    }

    /// Ligne secondaire `version · loader`.
    pub fn subtitle(&self) -> String {
        format!("{} · {}", self.version, self.loader)
    }

    /// Vrai si tous les mots de `query` apparaissent dans le nom, la version,
    /// le chargeur ou le groupe (insensible à la casse).
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim();
        if query.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {} {}",
            self.name, self.version, self.loader, self.group
        )
        .to_lowercase();
        query
            .split_whitespace()
            .all(|token| haystack.contains(&token.to_lowercase()))
    }
}

/// Filtre une liste d'instances selon une recherche libre.
pub fn filter_instances<'a>(
    instances: &'a [InstanceSummary],
    query: &str,
) -> Vec<&'a InstanceSummary> {
    instances
        .iter()
        .filter(|instance| instance.matches(query))
        .collect()
}

/// Nombre de colonnes d'une grille responsive de cartes.
///
/// Au moins une colonne, même si la largeur disponible est très faible.
pub fn grid_columns(available_width: f32, card_min_width: f32, spacing: f32) -> usize {
    if !available_width.is_finite() || available_width <= 0.0 {
        return 1;
    }
    let min_width = card_min_width.max(1.0);
    let gap = spacing.max(0.0);
    (((available_width + gap) / (min_width + gap)).floor() as usize).max(1)
}

/// Formate un temps de jeu en secondes (`45 s`, `12 min`, `2 h 05 min`).
pub fn format_play_time(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else if seconds < 3600 {
        format!("{} min", seconds / 60)
    } else {
        format!("{} h {:02} min", seconds / 3600, (seconds % 3600) / 60)
    }
}

/// Action applicable à une instance (menu contextuel ou panneau latéral).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceAction {
    /// Lancer l'instance avec le moteur Rust.
    Launch,
    /// Arrêter la session en cours.
    Stop,
    /// Ouvrir les réglages de l'instance.
    Edit,
    /// Ouvrir le dossier de jeu de l'instance.
    OpenFolder,
    /// Dupliquer l'instance.
    Duplicate,
    /// Exporter l'instance en ZIP.
    Export,
    /// Renommer l'instance.
    Rename,
    /// Supprimer l'instance (avec confirmation).
    Delete,
}

impl InstanceAction {
    /// Actions du panneau latéral droit (hors arrêt dynamique).
    pub const PANEL: [InstanceAction; 5] = [
        InstanceAction::Launch,
        InstanceAction::Edit,
        InstanceAction::OpenFolder,
        InstanceAction::Duplicate,
        InstanceAction::Delete,
    ];

    /// Actions du menu contextuel d'une carte d'instance.
    pub const CONTEXT_MENU: [InstanceAction; 7] = [
        InstanceAction::Launch,
        InstanceAction::Edit,
        InstanceAction::Duplicate,
        InstanceAction::Export,
        InstanceAction::OpenFolder,
        InstanceAction::Rename,
        InstanceAction::Delete,
    ];

    /// Clé i18n du libellé.
    pub fn label_key(self) -> &'static str {
        match self {
            InstanceAction::Launch => "btn_launch",
            InstanceAction::Stop => "btn_stop",
            InstanceAction::Edit => "instance_edit",
            InstanceAction::OpenFolder => "instance_open_folder",
            InstanceAction::Duplicate => "instance_copy",
            InstanceAction::Export => "instance_export",
            InstanceAction::Rename => "instance_rename",
            InstanceAction::Delete => "instance_delete",
        }
    }

    /// Glyphe/emoji affiché devant le libellé.
    pub fn icon(self) -> &'static str {
        match self {
            InstanceAction::Launch => "▶",
            InstanceAction::Stop => "■",
            InstanceAction::Edit => "✎",
            InstanceAction::OpenFolder => "📂",
            InstanceAction::Duplicate => "⧉",
            InstanceAction::Export => "📦",
            InstanceAction::Rename => "✎",
            InstanceAction::Delete => "🗑",
        }
    }
}

/// Actions verticales du panneau droit selon l'état de la session.
///
/// Le premier bouton devient « Arrêter » lorsqu'un lancement est actif.
pub fn panel_actions(active: bool) -> Vec<InstanceAction> {
    InstanceAction::PANEL
        .iter()
        .map(|action| match action {
            InstanceAction::Launch if active => InstanceAction::Stop,
            other => *other,
        })
        .collect()
}

/// Actions du menu contextuel selon l'état de la session.
pub fn context_menu_actions(active: bool) -> Vec<InstanceAction> {
    InstanceAction::CONTEXT_MENU
        .iter()
        .map(|action| match action {
            InstanceAction::Launch if active => InstanceAction::Stop,
            other => *other,
        })
        .collect()
}

/// Session de jeu en cours pour le compteur de temps de jeu.
#[derive(Debug, Clone)]
pub struct PlaySession {
    /// Instance lancée.
    pub instance_id: String,
    /// Instant de démarrage du compteur.
    pub started_at: Instant,
    /// Temps de jeu déjà enregistré avant cette session (secondes).
    pub base_seconds: u64,
    /// Dernière valeur totale persistée (secondes).
    pub last_saved_seconds: u64,
    /// Dernière écriture disque/summary.
    pub last_flush: Instant,
}

impl PlaySession {
    /// Démarre une session à partir du total déjà enregistré.
    pub fn new(instance_id: impl Into<String>, base_seconds: u64, now: Instant) -> Self {
        Self {
            instance_id: instance_id.into(),
            started_at: now,
            base_seconds,
            last_saved_seconds: base_seconds,
            last_flush: now,
        }
    }

    /// Secondes écoulées depuis le début de la session.
    pub fn elapsed_seconds(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.started_at).as_secs()
    }

    /// Total courant (base + session en cours).
    pub fn live_total(&self, now: Instant) -> u64 {
        self.base_seconds + self.elapsed_seconds(now)
    }
}

/// Action déclenchée par le bouton « Mettre à jour » de la barre d'outils.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateAction {
    /// Aucune mise à jour connue : vérifier le manifeste.
    Check,
    /// Une mise à jour est disponible : télécharger puis appliquer.
    Apply,
    /// Mise à jour appliquée : redémarrer le launcher.
    Restart,
    /// Opération en cours : bouton désactivé.
    Wait,
}

impl UpdateAction {
    /// Choix de l'action selon l'état de l'interface.
    pub fn for_state(available: bool, busy: bool, applied: bool) -> Self {
        if applied {
            Self::Restart
        } else if busy {
            Self::Wait
        } else if available {
            Self::Apply
        } else {
            Self::Check
        }
    }

    /// Clé de traduction du libellé du bouton.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Check => "toolbar_update",
            Self::Apply => "btn_update",
            Self::Restart => "update_restart_now",
            Self::Wait => "update_busy",
        }
    }

    /// Le bouton est-il cliquable ?
    pub fn enabled(self) -> bool {
        !matches!(self, Self::Wait)
    }
}

/// Page ciblée par un raccourci clavier standard.
///
/// `command` correspond à Ctrl (Linux/Windows) ou Cmd (macOS). Les chiffres
/// 1 à 8 ouvrent les pages d'instance ; Ctrl+, ouvre les réglages globaux.
pub fn shortcut_page(command: bool, digit: Option<u8>, comma: bool) -> Option<Page> {
    if !command {
        return None;
    }
    match digit {
        Some(1) => Some(Page::Overview),
        Some(2) => Some(Page::Mods),
        Some(3) => Some(Page::Logs),
        Some(4) => Some(Page::InstanceSettings),
        Some(5) => Some(Page::Backups),
        Some(6) => Some(Page::Screenshots),
        Some(7) => Some(Page::Servers),
        Some(8) => Some(Page::GameOptions),
        _ if comma => Some(Page::Settings),
        _ => None,
    }
}

/// Niveau d'une ligne de console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    /// Information standard.
    Info,
    /// Avertissement.
    Warn,
    /// Erreur.
    Error,
    /// Message du launcher lui-même.
    System,
}

/// Classe une ligne de log Minecraft.
pub fn classify_line(line: &str) -> LogLevel {
    let upper = line.to_ascii_uppercase();
    if upper.contains("/ERROR")
        || upper.contains("[ERROR")
        || upper.contains("EXCEPTION")
        || upper.contains("FATAL")
    {
        LogLevel::Error
    } else if upper.contains("/WARN") || upper.contains("[WARN") {
        LogLevel::Warn
    } else {
        LogLevel::Info
    }
}

/// Une ligne de console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleLine {
    /// Texte brut.
    pub text: String,
    /// Niveau.
    pub level: LogLevel,
}

/// Journal de console borné (ring buffer).
#[derive(Debug, Clone)]
pub struct ConsoleState {
    lines: VecDeque<ConsoleLine>,
    max: usize,
    /// Défilement automatique vers le bas.
    pub autoscroll: bool,
}

impl ConsoleState {
    /// Journal de capacité donnée (minimum 32).
    pub fn new(max: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            max: max.max(32),
            autoscroll: true,
        }
    }

    /// Ajoute une ligne classée automatiquement.
    pub fn push(&mut self, text: impl Into<String>) {
        let text = text.into();
        let level = classify_line(&text);
        self.push_level(text, level);
    }

    /// Ajoute une ligne avec un niveau explicite.
    pub fn push_level(&mut self, text: impl Into<String>, level: LogLevel) {
        if self.lines.len() >= self.max {
            self.lines.pop_front();
        }
        self.lines.push_back(ConsoleLine {
            text: text.into(),
            level,
        });
    }

    /// Ajoute un message système du launcher.
    pub fn push_system(&mut self, text: impl Into<String>) {
        self.push_level(text, LogLevel::System);
    }

    /// Vide le journal.
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Nombre de lignes.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Journal vide ?
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Itère sur les lignes, de la plus ancienne à la plus récente.
    pub fn iter(&self) -> impl Iterator<Item = &ConsoleLine> {
        self.lines.iter()
    }
}

impl Default for ConsoleState {
    fn default() -> Self {
        Self::new(2000)
    }
}

/// État de progression d'un téléchargement/installation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InstallProgress {
    /// Fichiers attendus au total.
    pub files_total: u64,
    /// Fichiers traités.
    pub files_done: u64,
    /// Octets attendus.
    pub bytes_expected: u64,
    /// Octets téléchargés.
    pub bytes_downloaded: u64,
    /// Fichier courant.
    pub current: String,
    /// Message de statut.
    pub message: String,
    /// Lot terminé.
    pub finished: bool,
}

impl InstallProgress {
    /// Fraction entre 0 et 1.
    pub fn fraction(&self) -> f32 {
        if self.files_total == 0 {
            0.0
        } else {
            (self.files_done as f32 / self.files_total as f32).clamp(0.0, 1.0)
        }
    }

    /// Remet à zéro pour un nouveau lot.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Formate une taille en octets lisible (Mio/Kio).
    pub fn human_bytes(bytes: u64) -> String {
        const MIB: f64 = 1024.0 * 1024.0;
        if bytes as f64 >= MIB {
            format!("{:.1} Mio", bytes as f64 / MIB)
        } else {
            format!("{:.0} Kio", bytes as f64 / 1024.0)
        }
    }
}

/// Phase de la session de jeu.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GamePhase {
    /// Rien en cours.
    #[default]
    Idle,
    /// Préparation (étape en cours).
    Preparing(&'static str),
    /// Jeu lancé.
    Running {
        /// PID du processus Java.
        pid: u32,
    },
    /// Arrêt demandé.
    Stopping,
    /// Terminé avec un code de sortie.
    Finished(i32),
    /// Échec.
    Failed(String),
}

impl GamePhase {
    /// Vrai si une session est active (bouton Arrêter pertinent).
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            GamePhase::Preparing(_) | GamePhase::Running { .. } | GamePhase::Stopping
        )
    }

    /// Vrai si le jeu tourne (PID connu).
    pub fn is_running(&self) -> bool {
        matches!(self, GamePhase::Running { .. })
    }
}

/// Clé i18n et détail optionnel décrivant une phase de jeu.
pub fn phase_status(phase: &GamePhase) -> (&'static str, Option<String>) {
    match phase {
        GamePhase::Idle => ("phase_idle", None),
        GamePhase::Preparing(stage) => (stage, None),
        GamePhase::Running { pid } => ("phase_running", Some(pid.to_string())),
        GamePhase::Stopping => ("phase_stopping", None),
        GamePhase::Finished(code) => ("phase_finished", Some(code.to_string())),
        GamePhase::Failed(message) => ("phase_failed", Some(message.clone())),
    }
}

/// Instantané testable de la barre de statut (bas de fenêtre).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusBarSnapshot {
    /// Clé i18n de l'état courant (`phase_idle`, étape de préparation, etc.).
    pub phase_key: &'static str,
    /// Détail (PID, code de sortie, message d'erreur).
    pub phase_detail: Option<String>,
    /// Une session est-elle active (préparation, jeu, arrêt) ?
    pub active: bool,
    /// Progression `(faits, total)` si un lot est en cours.
    pub progress: Option<(u64, u64)>,
    /// Nombre total d'instances.
    pub instances: usize,
    /// Instance sélectionnée (nom affiché).
    pub selected: Option<String>,
}

/// Notification éphémère.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    /// Texte affiché.
    pub text: String,
    /// Catégorie.
    pub kind: ToastKind,
}

/// Catégorie de notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    /// Information.
    Info,
    /// Succès.
    Success,
    /// Avertissement.
    Warning,
    /// Erreur.
    Error,
}

/// Vue d'un device code Microsoft (sans le code interne).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCodeView {
    /// Code utilisateur.
    pub user_code: String,
    /// Page de saisie.
    pub verification_uri: String,
    /// URL avec code pré-rempli.
    pub verification_uri_complete: Option<String>,
    /// Message Microsoft.
    pub message: Option<String>,
}

/// Vue d'un compte Microsoft connecté.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountView {
    /// Pseudo Minecraft.
    pub name: String,
    /// UUID Minecraft.
    pub uuid: String,
    /// XUID Xbox.
    pub xuid: Option<String>,
}

/// Vue de la résolution Java.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaView {
    /// Chemin retenu.
    pub path: String,
    /// Version majeure détectée.
    pub major: Option<u32>,
    /// Source (« JRE local », « PATH »…).
    pub source: String,
    /// Avertissements.
    pub warnings: Vec<String>,
}

/// Mise à jour disponible (vue d'interface).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateView {
    /// Version proposée.
    pub version: String,
    /// Date de publication (informative).
    pub date: Option<String>,
    /// Notes de version.
    pub notes: Option<String>,
    /// Taille de l'archive en octets.
    pub size: Option<u64>,
}

/// Progression d'une mise à jour du launcher.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateProgress {
    /// Fichiers traités.
    pub files_done: u64,
    /// Fichiers attendus.
    pub files_total: u64,
    /// Octets téléchargés.
    pub bytes_done: u64,
    /// Octets attendus.
    pub bytes_total: u64,
    /// Message de statut.
    pub message: String,
}

impl UpdateProgress {
    /// Fraction entre 0 et 1 (octets, sinon fichiers).
    pub fn fraction(&self) -> f32 {
        if self.bytes_total > 0 {
            (self.bytes_done as f32 / self.bytes_total as f32).clamp(0.0, 1.0)
        } else if self.files_total > 0 {
            (self.files_done as f32 / self.files_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Remet à zéro pour une nouvelle mise à jour.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Chargeur choisi dans le dialogue de création/édition d'instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoaderChoice {
    /// Minecraft sans mod loader.
    #[default]
    Vanilla,
    /// Fabric.
    Fabric,
    /// Quilt.
    Quilt,
    /// Forge.
    Forge,
    /// NeoForge.
    NeoForge,
}

impl LoaderChoice {
    /// Toutes les valeurs proposées dans l'interface.
    pub const ALL: [LoaderChoice; 5] = [
        LoaderChoice::Vanilla,
        LoaderChoice::Fabric,
        LoaderChoice::Quilt,
        LoaderChoice::Forge,
        LoaderChoice::NeoForge,
    ];

    /// Libellé affiché.
    pub fn label(self) -> &'static str {
        match self {
            LoaderChoice::Vanilla => "Vanilla",
            LoaderChoice::Fabric => "Fabric",
            LoaderChoice::Quilt => "Quilt",
            LoaderChoice::Forge => "Forge",
            LoaderChoice::NeoForge => "NeoForge",
        }
    }

    /// Loader du cœur, ou `None` pour Vanilla.
    pub fn kind(self) -> Option<launcher_core::loader::LoaderKind> {
        match self {
            LoaderChoice::Vanilla => None,
            LoaderChoice::Fabric => Some(launcher_core::loader::LoaderKind::Fabric),
            LoaderChoice::Quilt => Some(launcher_core::loader::LoaderKind::Quilt),
            LoaderChoice::Forge => Some(launcher_core::loader::LoaderKind::Forge),
            LoaderChoice::NeoForge => Some(launcher_core::loader::LoaderKind::NeoForge),
        }
    }

    /// Loader des API de mods, ou `None` pour Vanilla.
    pub fn mods_loader(self) -> Option<launcher_core::mods::Loader> {
        match self.kind()? {
            launcher_core::loader::LoaderKind::Fabric => Some(launcher_core::mods::Loader::Fabric),
            launcher_core::loader::LoaderKind::Quilt => Some(launcher_core::mods::Loader::Quilt),
            launcher_core::loader::LoaderKind::Forge => Some(launcher_core::mods::Loader::Forge),
            launcher_core::loader::LoaderKind::NeoForge => {
                Some(launcher_core::mods::Loader::NeoForge)
            }
        }
    }

    /// Déduit le choix depuis le champ `loader` d'une instance.
    pub fn from_instance(loader: &str) -> Self {
        use launcher_core::loader::LoaderKind;
        match launcher_core::loader::parse_instance_loader(loader).map(|(kind, _)| kind) {
            Some(LoaderKind::Fabric) => LoaderChoice::Fabric,
            Some(LoaderKind::Quilt) => LoaderChoice::Quilt,
            Some(LoaderKind::Forge) => LoaderChoice::Forge,
            Some(LoaderKind::NeoForge) => LoaderChoice::NeoForge,
            None => LoaderChoice::Vanilla,
        }
    }
}

/// Formulaire « Ajouter une instance » (dialogue façon Prism).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddInstanceForm {
    /// Nom affiché.
    pub name: String,
    /// Groupe d'organisation (vide = aucun groupe).
    pub group: String,
    /// Version Minecraft.
    pub mc_version: String,
    /// Loader choisi.
    pub loader: LoaderChoice,
    /// Version du loader (vide = stable la plus récente, `latest` accepté).
    pub loader_version: String,
    /// Mémoire maximale en Mo.
    pub memory_mb: u32,
    /// Création en cours.
    pub busy: bool,
    /// Dernière erreur.
    pub error: Option<String>,
    /// Le focus initial a déjà été demandé sur le champ du nom.
    pub focus_requested: bool,
}

impl Default for AddInstanceForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            group: String::new(),
            mc_version: launcher_core::SUPPORTED_VERSION.to_string(),
            loader: LoaderChoice::Vanilla,
            loader_version: String::new(),
            memory_mb: 2048,
            busy: false,
            error: None,
            focus_requested: false,
        }
    }
}

impl AddInstanceForm {
    /// Nom par défaut proposé par le dialogue.
    pub fn suggested_name(&self) -> String {
        if self.name.trim().is_empty() {
            format!("Minecraft {}", self.mc_version)
        } else {
            self.name.trim().to_string()
        }
    }
}

/// Type d'import proposé dans l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImportKind {
    /// Archive ZIP exportée par le launcher.
    #[default]
    Zip,
    /// Instance Prism Launcher / MultiMC (`instance.cfg`).
    Prism,
    /// Dossier `.minecraft` vanilla.
    Vanilla,
}

impl ImportKind {
    /// Toutes les valeurs proposées.
    pub const ALL: [ImportKind; 3] = [ImportKind::Zip, ImportKind::Prism, ImportKind::Vanilla];

    /// Libellé.
    pub fn label(self) -> &'static str {
        match self {
            ImportKind::Zip => "Archive ZIP",
            ImportKind::Prism => "Prism / MultiMC",
            ImportKind::Vanilla => ".minecraft",
        }
    }
}

/// Formulaire d'import d'instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportInstanceForm {
    /// Type d'import.
    pub kind: ImportKind,
    /// Chemin de l'archive ou du dossier source.
    pub path: String,
    /// Nouveau nom (vide = nom d'origine).
    pub name: String,
    /// Version Minecraft (import `.minecraft` uniquement).
    pub mc_version: String,
    /// Import en cours.
    pub busy: bool,
    /// Dernière erreur.
    pub error: Option<String>,
}

impl Default for ImportInstanceForm {
    fn default() -> Self {
        Self {
            kind: ImportKind::Zip,
            path: String::new(),
            name: String::new(),
            mc_version: launcher_core::SUPPORTED_VERSION.to_string(),
            busy: false,
            error: None,
        }
    }
}

/// Formulaire de renommage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameInstanceForm {
    /// Identifiant ciblé.
    pub id: String,
    /// Nouveau nom.
    pub name: String,
    /// Erreur éventuelle.
    pub error: Option<String>,
}

/// Confirmation de suppression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteInstanceForm {
    /// Identifiant ciblé.
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Erreur éventuelle.
    pub error: Option<String>,
}

/// Dialogue « Changer l'icône » (Prism `IconPickerDialog`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconForm {
    /// Identifiant de l'instance ciblée.
    pub id: String,
    /// Chemin d'icône saisi (vide = icône par défaut).
    pub path: String,
    /// Erreur éventuelle.
    pub error: Option<String>,
}

/// Dialogue « Changer le groupe » (`Group name` de Prism).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupForm {
    /// Identifiant ciblé.
    pub id: String,
    /// Nom affiché de l'instance (titre informatif).
    pub instance_name: String,
    /// Groupe saisi (vide = aucun groupe).
    pub group: String,
    /// Erreur éventuelle.
    pub error: Option<String>,
}

/// Type de projet recherché dans l'onglet Mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModsKind {
    /// Mod.
    #[default]
    Mod,
    /// Pack de ressources.
    ResourcePack,
    /// Shader.
    Shader,
}

impl ModsKind {
    /// Toutes les valeurs proposées.
    pub const ALL: [ModsKind; 3] = [ModsKind::Mod, ModsKind::ResourcePack, ModsKind::Shader];

    /// Libellé.
    pub fn label(self) -> &'static str {
        match self {
            ModsKind::Mod => "Mods",
            ModsKind::ResourcePack => "Resource packs",
            ModsKind::Shader => "Shaders",
        }
    }

    /// Type de projet Modrinth.
    pub fn project_kind(self) -> launcher_core::mods::ProjectKind {
        match self {
            ModsKind::Mod => launcher_core::mods::ProjectKind::Mod,
            ModsKind::ResourcePack => launcher_core::mods::ProjectKind::ResourcePack,
            ModsKind::Shader => launcher_core::mods::ProjectKind::Shader,
        }
    }

    /// Type de pack local.
    pub fn pack_kind(self) -> Option<launcher_core::mods::PackKind> {
        match self {
            ModsKind::Mod => None,
            ModsKind::ResourcePack => Some(launcher_core::mods::PackKind::ResourcePack),
            ModsKind::Shader => Some(launcher_core::mods::PackKind::ShaderPack),
        }
    }
}

/// Source d'une recherche de mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModsSource {
    /// Modrinth (aucune clé requise).
    #[default]
    Modrinth,
    /// CurseForge (clé API requise).
    CurseForge,
}

impl ModsSource {
    /// Libellé.
    pub fn label(self) -> &'static str {
        match self {
            ModsSource::Modrinth => "Modrinth",
            ModsSource::CurseForge => "CurseForge",
        }
    }
}

/// Onglet de la page Mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModsTab {
    /// Recherche en ligne.
    #[default]
    Search,
    /// Contenu local.
    Local,
}

/// Résultat de recherche normalisé (Modrinth ou CurseForge).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSearchItem {
    /// Identifiant du projet chez la source.
    pub id: String,
    /// Slug éventuel.
    pub slug: String,
    /// Nom.
    pub title: String,
    /// Description courte.
    pub description: String,
    /// Téléchargements.
    pub downloads: u64,
    /// Versions de jeu déclarées.
    pub versions: Vec<String>,
    /// Chargeurs déclarés.
    pub loaders: Vec<String>,
    /// Source.
    pub source: ModsSource,
}

/// Version installable d'un projet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModVersionItem {
    /// Identifiant de version (Modrinth) ou de fichier (CurseForge).
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Numéro de version.
    pub version_number: String,
    /// Canal (`release`, `beta`, `alpha`).
    pub channel: String,
    /// Date de publication.
    pub date: Option<String>,
}

/// Mod local (vue d'interface).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModView {
    /// Nom de fichier effectif.
    pub file_name: String,
    /// Nom lisible.
    pub name: String,
    /// Identifiant déclaré.
    pub id: Option<String>,
    /// Version déclarée.
    pub version: Option<String>,
    /// Actif ?
    pub enabled: bool,
}

/// Pack local (vue d'interface).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPackView {
    /// Nom de fichier effectif.
    pub name: String,
    /// Actif ?
    pub enabled: bool,
}

/// Instantané du contenu local d'une instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalModsSnapshot {
    /// Mods.
    pub mods: Vec<LocalModView>,
    /// Resource packs.
    pub resourcepacks: Vec<LocalPackView>,
    /// Shader packs.
    pub shaderpacks: Vec<LocalPackView>,
}

/// État de l'onglet Mods.
#[derive(Debug, Clone)]
pub struct ModsState {
    /// Onglet actif.
    pub tab: ModsTab,
    /// Source de recherche.
    pub source: ModsSource,
    /// Type recherché.
    pub kind: ModsKind,
    /// Texte recherché.
    pub search: String,
    /// Résultats.
    pub results: Vec<ModSearchItem>,
    /// Projet dont les versions sont affichées.
    pub versions_for: Option<String>,
    /// Versions compatibles du projet sélectionné.
    pub versions: Vec<ModVersionItem>,
    /// Recherche/installation en cours.
    pub busy: bool,
    /// Erreur de la dernière opération.
    pub error: Option<String>,
    /// Dernier message de succès.
    pub status: String,
    /// Contenu local.
    pub local: LocalModsSnapshot,
    /// Scan local en cours.
    pub local_busy: bool,
}

impl Default for ModsState {
    fn default() -> Self {
        Self {
            tab: ModsTab::Search,
            source: ModsSource::Modrinth,
            kind: ModsKind::Mod,
            search: String::new(),
            results: Vec::new(),
            versions_for: None,
            versions: Vec::new(),
            busy: false,
            error: None,
            status: String::new(),
            local: LocalModsSnapshot::default(),
            local_busy: false,
        }
    }
}

/// Brouillon du formulaire d'ajout d'un serveur (`servers.dat`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AddServerForm {
    /// Nom affiché du serveur.
    pub name: String,
    /// Adresse du serveur (`hôte` ou `hôte:port`).
    pub ip: String,
    /// Dernière erreur affichée sous le formulaire.
    pub error: Option<String>,
}

impl AddServerForm {
    /// Valide le brouillon et renvoie `(nom, adresse)` nettoyés.
    ///
    /// En cas d'échec, renvoie la clé i18n du message d'erreur.
    pub fn validate(&self) -> Result<(String, String), &'static str> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("servers_err_name");
        }
        let ip = self.ip.trim();
        if ip.is_empty() {
            return Err("servers_err_ip");
        }
        if ip.chars().any(char::is_whitespace) {
            return Err("servers_err_ip_spaces");
        }
        Ok((name.to_string(), ip.to_string()))
    }

    /// Vide le formulaire et son erreur.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Sauvegarde ZIP en attente de confirmation avant suppression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingBackupDelete {
    /// Nom du monde propriétaire de l'archive.
    pub world: String,
    /// Nom de fichier de l'archive.
    pub file_name: String,
    /// Chemin complet de l'archive.
    pub path: PathBuf,
}

/// État des pages « Mondes », « Captures » et « Serveurs ».
#[derive(Debug, Clone, Default)]
pub struct ContentState {
    /// Dernier instantané du contenu de l'instance sélectionnée.
    pub snapshot: ContentSnapshot,
    /// Chargement ou action de contenu en cours.
    pub loading: bool,
    /// Dernier message de succès d'une action.
    pub status: String,
    /// Dernière erreur d'action ou de chargement.
    pub action_error: Option<String>,
    /// Brouillon du formulaire d'ajout de serveur.
    pub add_server_form: AddServerForm,
    /// Ajout de serveur en attente de réponse du backend.
    pub add_server_pending: bool,
    /// Monde dont la suppression attend confirmation.
    pub delete_world_confirm: Option<String>,
    /// Sauvegarde dont la suppression attend confirmation.
    pub delete_backup_confirm: Option<PendingBackupDelete>,
}

impl ContentState {
    /// Réinitialise l'état au changement d'instance.
    pub fn reset_for_instance(&mut self) {
        *self = Self::default();
    }

    /// Marque un chargement de contenu comme démarré.
    pub fn begin_load(&mut self) {
        self.loading = true;
    }

    /// Applique un instantané chargé (ou une erreur de chargement globale).
    pub fn apply_loaded(&mut self, result: Result<ContentSnapshot, String>) {
        self.loading = false;
        match result {
            Ok(snapshot) => {
                // Ne pas effacer une erreur d'action : le rechargement qui suit
                // une action garde son message visible sur la page.
                self.snapshot = snapshot;
            }
            Err(error) => {
                self.action_error = Some(error);
            }
        }
    }

    /// Applique le résultat d'une action de contenu.
    ///
    /// En cas de succès, les confirmations en attente sont effacées et le
    /// formulaire d'ajout de serveur est vidé si un ajout était en cours.
    pub fn apply_action(&mut self, result: Result<String, String>) {
        let pending_add = std::mem::take(&mut self.add_server_pending);
        match result {
            Ok(text) => {
                self.status = text;
                self.action_error = None;
                self.delete_world_confirm = None;
                self.delete_backup_confirm = None;
                if pending_add {
                    self.add_server_form.clear();
                }
            }
            Err(error) => {
                self.action_error = Some(error.clone());
                if pending_add {
                    self.add_server_form.error = Some(error);
                }
            }
        }
    }

    /// Demande confirmation pour supprimer un monde.
    pub fn request_delete_world(&mut self, world: impl Into<String>) {
        self.delete_world_confirm = Some(world.into());
    }

    /// Demande confirmation pour supprimer une sauvegarde ZIP.
    pub fn request_delete_backup(&mut self, pending: PendingBackupDelete) {
        self.delete_backup_confirm = Some(pending);
    }

    /// Consomme la confirmation de suppression de monde (si présente).
    pub fn take_delete_world(&mut self) -> Option<String> {
        self.delete_world_confirm.take()
    }

    /// Consomme la confirmation de suppression de sauvegarde (si présente).
    pub fn take_delete_backup(&mut self) -> Option<PendingBackupDelete> {
        self.delete_backup_confirm.take()
    }
}

/// Formulaire éditable des options du jeu (`options.txt`).
///
/// Seules les options exposées par l'interface sont présentes : le backend
/// relit toujours le fichier complet au moment d'enregistrer puis applique
/// ces valeurs via les setters du cœur, ce qui préserve les options inconnues
/// et les lignes brutes.
///
/// Les listes de packs sont saisies en texte libre : chaque pack est séparé
/// par une fin de ligne ou une virgule, les espaces autour de chaque entrée
/// sont ignorés et les entrées vides écartées (texte vide = liste vide).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameOptionsForm {
    /// Langue du jeu (`fr_fr`, `en_us`…).
    pub language: String,
    /// Distance de rendu en chunks.
    pub render_distance: u32,
    /// Distance de simulation en chunks.
    pub simulation_distance: u32,
    /// Mode graphique.
    pub graphics_mode: GraphicsMode,
    /// Plein écran.
    pub fullscreen: bool,
    /// Limite de FPS (`260` = illimité).
    pub max_fps: u32,
    /// Champ de vision en degrés.
    pub fov: u32,
    /// Échelle de l'interface (`0` = automatique).
    pub gui_scale: u32,
    /// Pause quand la fenêtre perd le focus.
    pub pause_on_lost_focus: bool,
    /// Saut automatique.
    pub auto_jump: bool,
    /// Visibilité du chat.
    pub chat_visibility: ChatVisibility,
    /// Packs de ressources (un par ligne ou séparés par des virgules).
    pub resource_packs: String,
    /// Packs de ressources marqués incompatibles (même format).
    pub incompatible_resource_packs: String,
}

impl Default for GameOptionsForm {
    fn default() -> Self {
        Self {
            language: DEFAULT_LANGUAGE.to_string(),
            render_distance: DEFAULT_RENDER_DISTANCE,
            simulation_distance: DEFAULT_SIMULATION_DISTANCE,
            graphics_mode: GraphicsMode::default(),
            fullscreen: false,
            max_fps: DEFAULT_MAX_FPS,
            fov: DEFAULT_FOV,
            gui_scale: DEFAULT_GUI_SCALE,
            pause_on_lost_focus: true,
            auto_jump: false,
            chat_visibility: ChatVisibility::default(),
            resource_packs: String::new(),
            incompatible_resource_packs: String::new(),
        }
    }
}

impl GameOptionsForm {
    /// Construit le formulaire depuis un instantané lu sur disque.
    pub fn from_snapshot(snapshot: &GameOptionsSnapshot) -> Self {
        Self {
            language: snapshot.language.clone(),
            render_distance: snapshot.render_distance,
            simulation_distance: snapshot.simulation_distance,
            graphics_mode: snapshot.graphics_mode,
            fullscreen: snapshot.fullscreen,
            max_fps: snapshot.max_fps,
            fov: snapshot.fov,
            gui_scale: snapshot.gui_scale,
            pause_on_lost_focus: snapshot.pause_on_lost_focus,
            auto_jump: snapshot.auto_jump,
            chat_visibility: snapshot.chat_visibility,
            resource_packs: snapshot.resource_packs.join("\n"),
            incompatible_resource_packs: snapshot.incompatible_resource_packs.join("\n"),
        }
    }

    /// Valide la langue et renvoie le code nettoyé (sans espaces autour).
    ///
    /// Un code de langue doit être non vide, sans espace, sans caractère de
    /// contrôle et sans `:` (exemple : `fr_fr`, `en_us`).
    pub fn validated_language(&self) -> Result<&str, &'static str> {
        let language = self.language.trim();
        if language.is_empty()
            || language
                .chars()
                .any(|ch| ch.is_whitespace() || ch == ':' || ch.is_control())
        {
            return Err("game_options_err_language");
        }
        Ok(language)
    }

    /// Valide les champs texte du formulaire (langue).
    ///
    /// Retourne la clé i18n du message d'erreur en cas d'échec.
    pub fn validate(&self) -> Result<(), &'static str> {
        self.validated_language().map(|_| ())
    }

    /// Découpe un texte de packs en liste ordonnée unique.
    ///
    /// Séparateurs acceptés : fins de ligne (`\n`, `\r`) et virgules. Chaque
    /// entrée est nettoyée de ses espaces autour ; les entrées vides sont
    /// ignorées. Le dédoublonnage reste fait par le cœur à l'écriture.
    pub fn parse_packs(text: &str) -> Vec<String> {
        text.split(|ch| matches!(ch, '\n' | '\r' | ','))
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// Applique le formulaire à un [`GameOptions`] existant via les setters
    /// typés du cœur (langue validée, distances bornées par le cœur).
    ///
    /// Les options inconnues, les lignes brutes et l'ordre des lignes déjà
    /// présentes sont conservés. En cas de langue invalide, rien n'est modifié
    /// et la clé i18n de l'erreur est retournée.
    pub fn apply_to(&self, options: &mut GameOptions) -> Result<(), &'static str> {
        let language = self.validated_language()?;
        options.set_language(language);
        options.set_render_distance(self.render_distance);
        options.set_simulation_distance(self.simulation_distance);
        options.set_graphics_mode(self.graphics_mode);
        options.set_fullscreen(self.fullscreen);
        options.set_max_fps(self.max_fps);
        options.set_fov(self.fov);
        options.set_gui_scale(self.gui_scale);
        options.set_pause_on_lost_focus(self.pause_on_lost_focus);
        options.set_auto_jump(self.auto_jump);
        options.set_chat_visibility(self.chat_visibility);
        options.set_resource_packs(&Self::parse_packs(&self.resource_packs));
        options
            .set_incompatible_resource_packs(&Self::parse_packs(&self.incompatible_resource_packs));
        Ok(())
    }
}

/// État de la page « Options du jeu ».
#[derive(Debug, Clone, Default)]
pub struct GameOptionsState {
    /// Formulaire éditable.
    pub form: GameOptionsForm,
    /// Chemin `options.txt` ciblé par le dernier chargement ou chargement en cours.
    pub path: Option<PathBuf>,
    /// Dernier chargement réussi pour le chemin courant.
    pub loaded: bool,
    /// Fichier présent sur disque lors du dernier chargement réussi.
    pub exists: bool,
    /// Le formulaire a été modifié depuis le dernier chargement/enregistrement.
    pub dirty: bool,
    /// Chargement en cours.
    pub loading: bool,
    /// Enregistrement en cours.
    pub saving: bool,
    /// Dernière erreur de chargement ou d'enregistrement.
    pub error: Option<String>,
    /// Dernier message de succès.
    pub status: String,
    /// Nombre d'options `clé:valeur` lues dans le fichier.
    pub option_count: usize,
    /// Nombre de lignes brutes conservées telles quelles.
    pub raw_lines: usize,
}

impl GameOptionsState {
    /// Réinitialise l'état au changement d'instance.
    pub fn reset_for_instance(&mut self) {
        *self = Self::default();
    }

    /// Vrai si un chargement ou un enregistrement est en cours.
    pub fn is_busy(&self) -> bool {
        self.loading || self.saving
    }

    /// Vrai si le fichier `expected` doit être chargé (page ouverte ou
    /// changement d'instance).
    pub fn needs_load(&self, expected: &Path) -> bool {
        self.path.as_deref() != Some(expected) && !self.loading && !self.saving
    }

    /// Marque le début d'un chargement du fichier `path` (efface l'erreur).
    ///
    /// Le message de statut précédent est conservé : le rechargement qui suit
    /// un enregistrement réussi garde ainsi sa confirmation visible.
    pub fn begin_load(&mut self, path: PathBuf) {
        self.path = Some(path);
        self.loaded = false;
        self.loading = true;
        self.error = None;
    }

    /// Applique un chargement terminé (instantané ou erreur lisible).
    pub fn apply_loaded(&mut self, result: Result<GameOptionsSnapshot, String>) {
        self.loading = false;
        match result {
            Ok(snapshot) => {
                self.path = Some(snapshot.path.clone());
                self.loaded = true;
                self.exists = snapshot.exists;
                self.form = GameOptionsForm::from_snapshot(&snapshot);
                self.option_count = snapshot.option_count;
                self.raw_lines = snapshot.raw_lines;
                self.dirty = false;
                self.error = None;
            }
            Err(error) => {
                self.error = Some(error);
            }
        }
    }

    /// Marque le début d'un enregistrement (efface statut et erreur).
    pub fn begin_save(&mut self) {
        self.saving = true;
        self.error = None;
        self.status.clear();
    }

    /// Applique un enregistrement terminé (message de succès ou erreur).
    pub fn apply_saved(&mut self, result: Result<String, String>) {
        self.saving = false;
        match result {
            Ok(text) => {
                self.status = text;
                self.error = None;
                self.dirty = false;
            }
            Err(error) => {
                self.error = Some(error);
            }
        }
    }

    /// Signale que l'utilisateur a modifié le formulaire.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }
}

/// Formate un horodatage Unix en date simple UTC `AAAA-MM-JJ HH:MM`.
///
/// Le formatage est volontairement pur (sans dépendance de fuseau horaire) et
/// déterministe pour les tests.
pub fn format_unix_time(timestamp: u64) -> String {
    const SECS_PER_DAY: u64 = 86_400;
    let days = (timestamp / SECS_PER_DAY) as i64;
    let secs = timestamp % SECS_PER_DAY;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60
    )
}

/// Conversion jours depuis l'époque Unix vers (année, mois, jour) grégoriens.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = year + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

/// Formate une taille de fichier en octets lisibles.
pub fn human_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} o")
    } else {
        InstallProgress::human_bytes(bytes)
    }
}

/// État global de l'interface (hors données du cœur).
#[derive(Debug, Default)]
pub struct AppState {
    /// Page active.
    pub page: Page,
    /// Instances connues du gestionnaire multi-instances.
    pub instances: Vec<InstanceSummary>,
    /// Identifiant de l'instance sélectionnée.
    pub selected_instance: Option<String>,
    /// Recherche de la liste latérale.
    pub instance_search: String,
    /// Filtre par groupe (`None` = tous les groupes).
    pub group_filter: Option<String>,
    /// Notes libres de l'instance sélectionnée.
    pub instance_notes: String,
    /// Liste d'instances en cours de rechargement.
    pub instances_busy: bool,
    /// Dernière erreur du gestionnaire d'instances.
    pub instance_error: Option<String>,
    /// Dialogue « Ajouter une instance ».
    pub add_form: Option<AddInstanceForm>,
    /// Dialogue d'import.
    pub import_form: Option<ImportInstanceForm>,
    /// Dialogue de renommage.
    pub rename_form: Option<RenameInstanceForm>,
    /// Confirmation de suppression.
    pub delete_form: Option<DeleteInstanceForm>,
    /// Dialogue de changement de groupe.
    pub group_form: Option<GroupForm>,
    /// Dialogue de changement d'icône.
    pub icon_form: Option<IconForm>,
    /// Groupes repliés dans la grille (noms de groupes).
    pub collapsed_groups: Vec<String>,
    /// État de l'onglet Mods.
    pub mods: ModsState,
    /// État des pages Mondes / Captures / Serveurs.
    pub content: ContentState,
    /// État de la page Options du jeu.
    pub game_options: GameOptionsState,
    /// Dernier message de sauvegarde/import/export.
    pub backups_status: String,
    /// Journal console.
    pub console: ConsoleState,
    /// Phase de jeu.
    pub phase: GamePhase,
    /// Progression courante.
    pub progress: InstallProgress,
    /// Message de statut.
    pub status: String,
    /// Notification.
    pub toast: Option<Toast>,
    /// Device code Microsoft en attente.
    pub ms_device: Option<DeviceCodeView>,
    /// Connexion Microsoft en cours.
    pub ms_busy: bool,
    /// Erreur Microsoft.
    pub ms_error: Option<String>,
    /// Compte Microsoft connecté.
    pub account: Option<AccountView>,
    /// Emplacement du refresh token.
    pub account_storage: Option<String>,
    /// Avertissement de stockage du compte.
    pub account_warning: Option<String>,
    /// Utiliser le compte Microsoft au prochain lancement.
    pub use_microsoft: bool,
    /// Résolution Java courante.
    pub java: Option<JavaView>,
    /// Avertissements du dernier lancement.
    pub launch_warnings: Vec<String>,
    /// Mise à jour disponible, si une vérification en a trouvé une.
    pub update_available: Option<UpdateView>,
    /// Vérification ou application d'une mise à jour en cours.
    pub update_busy: bool,
    /// Progression de la mise à jour en cours.
    pub update_progress: UpdateProgress,
    /// Dernière erreur de mise à jour.
    pub update_error: Option<String>,
    /// Mise à jour appliquée : redémarrage nécessaire.
    pub update_applied: bool,
}

impl AppState {
    /// Remplace la liste d'instances et garantit une sélection valide.
    ///
    /// Point de branchement du futur gestionnaire : il appellera cette méthode
    /// avec la liste complète, sans toucher aux pages ni au reste de l'UI.
    pub fn set_instances(&mut self, instances: Vec<InstanceSummary>) {
        self.instances = instances;
        if let Some(group) = self.group_filter.clone() {
            if !self
                .instances
                .iter()
                .any(|instance| instance.group == group)
            {
                self.group_filter = None;
            }
        }
        let still_valid = self
            .selected_instance
            .as_deref()
            .is_some_and(|id| self.instances.iter().any(|instance| instance.id == id));
        if !still_valid {
            self.selected_instance = self.instances.first().map(|instance| instance.id.clone());
        }
    }

    /// Sélectionne une instance sans quitter la page courante.
    ///
    /// Renvoie `false` si l'identifiant est inconnu.
    pub fn select_instance(&mut self, id: &str) -> bool {
        if !self.instances.iter().any(|instance| instance.id == id) {
            return false;
        }
        self.selected_instance = Some(id.to_string());
        true
    }

    /// Instance sélectionnée, si elle existe.
    pub fn selected_instance(&self) -> Option<&InstanceSummary> {
        let id = self.selected_instance.as_deref()?;
        self.instances.iter().find(|instance| instance.id == id)
    }

    /// Instances visibles après filtrage par groupe et par recherche.
    pub fn visible_instances(&self) -> Vec<&InstanceSummary> {
        self.instances
            .iter()
            .filter(|instance| {
                self.group_filter
                    .as_deref()
                    .map(|group| instance.group == group)
                    .unwrap_or(true)
            })
            .filter(|instance| instance.matches(&self.instance_search))
            .collect()
    }

    /// Groupes non vides présents dans le catalogue, triés alphabétiquement.
    pub fn groups(&self) -> Vec<String> {
        let mut groups: Vec<String> = self
            .instances
            .iter()
            .map(|instance| instance.group.trim().to_string())
            .filter(|group| !group.is_empty())
            .collect();
        groups.sort_by_key(|group| group.to_lowercase());
        groups.dedup();
        groups
    }

    /// Instances visibles regroupées pour la grille, groupes triés
    /// alphabétiquement puis instances sans groupe en dernier (`None`).
    pub fn grouped_visible_instances(&self) -> Vec<(Option<String>, Vec<&InstanceSummary>)> {
        let mut named: Vec<(String, Vec<&InstanceSummary>)> = Vec::new();
        let mut ungrouped: Vec<&InstanceSummary> = Vec::new();
        for instance in self.visible_instances() {
            let group = instance.group.trim();
            if group.is_empty() {
                ungrouped.push(instance);
                continue;
            }
            if let Some((_, list)) = named.iter_mut().find(|(name, _)| name == group) {
                list.push(instance);
            } else {
                named.push((group.to_string(), vec![instance]));
            }
        }
        named.sort_by_key(|(name, _)| name.to_lowercase());
        let mut out: Vec<(Option<String>, Vec<&InstanceSummary>)> = named
            .into_iter()
            .map(|(name, list)| (Some(name), list))
            .collect();
        if !ungrouped.is_empty() {
            out.push((None, ungrouped));
        }
        out
    }

    /// Groupe replié dans la vue des instances (`instgroups.json`/Prism).
    pub fn is_group_collapsed(&self, group: Option<&str>) -> bool {
        let Some(group) = group else { return false };
        self.collapsed_groups.iter().any(|g| g == group)
    }

    /// Bascule l'état replié/déplié d'un groupe.
    pub fn toggle_group_collapsed(&mut self, group: Option<&str>) {
        let Some(group) = group else { return };
        if let Some(pos) = self.collapsed_groups.iter().position(|g| g == group) {
            self.collapsed_groups.remove(pos);
        } else {
            self.collapsed_groups.push(group.to_string());
        }
    }

    /// Temps de jeu enregistré d'une instance (secondes).
    pub fn play_seconds(&self, id: &str) -> Option<u64> {
        self.instances
            .iter()
            .find(|instance| instance.id == id)
            .map(|instance| instance.play_seconds)
    }

    /// Remplace le temps de jeu d'une instance dans les résumés.
    pub fn set_play_seconds(&mut self, id: &str, seconds: u64) -> bool {
        if let Some(instance) = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)
        {
            instance.play_seconds = seconds;
            true
        } else {
            false
        }
    }

    /// Ajoute des secondes au temps de jeu d'une instance.
    pub fn add_play_seconds(&mut self, id: &str, delta: u64) -> bool {
        if let Some(instance) = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)
        {
            instance.play_seconds = instance.play_seconds.saturating_add(delta);
            true
        } else {
            false
        }
    }

    /// Instantané de la barre de statut.
    pub fn status_bar_snapshot(&self) -> StatusBarSnapshot {
        let (phase_key, phase_detail) = phase_status(&self.phase);
        let active = self.phase.is_active();
        let progress = if self.progress.files_total > 0
            && (active || !self.progress.finished)
        {
            Some((self.progress.files_done, self.progress.files_total))
        } else {
            None
        };
        StatusBarSnapshot {
            phase_key,
            phase_detail,
            active,
            progress,
            instances: self.instances.len(),
            selected: self.selected_instance().map(|instance| instance.name.clone()),
        }
    }

    /// Ouvre une page ; une page d'instance sans sélection retombe sur la
    /// grille des instances.
    pub fn open_page(&mut self, page: Page) {
        if page.is_instance() && self.selected_instance.is_none() {
            self.page = Page::Instances;
        } else {
            self.page = page;
        }
    }

    /// Action courante du bouton « Mettre à jour ».
    pub fn update_action(&self) -> UpdateAction {
        UpdateAction::for_state(
            self.update_available.is_some(),
            self.update_busy,
            self.update_applied,
        )
    }

    /// Applique un événement de progression.
    pub fn apply_progress(&mut self, event: &crate::backend::ProgressEvent) {
        self.progress.files_total = event.files_total;
        self.progress.files_done = event.files_done;
        self.progress.bytes_expected = event.bytes_expected;
        self.progress.bytes_downloaded = event.bytes_downloaded;
        if !event.current.is_empty() {
            self.progress.current = event.current.clone();
        }
        if !event.message.is_empty() {
            self.progress.message = event.message.clone();
        }
        self.progress.finished = event.finished;
    }

    /// Applique un événement de progression de mise à jour.
    pub fn apply_update_progress(&mut self, event: &crate::backend::UpdateProgressEvent) {
        self.update_progress.files_done = event.files_done;
        self.update_progress.files_total = event.files_total;
        self.update_progress.bytes_done = event.bytes_downloaded;
        self.update_progress.bytes_total = event.bytes_expected;
        if !event.message.is_empty() {
            self.update_progress.message = event.message.clone();
        }
    }

    /// Passe à l'étape de préparation donnée.
    pub fn set_stage(&mut self, stage: &'static str) {
        self.phase = GamePhase::Preparing(stage);
        self.status = stage.to_string();
    }

    /// Passe en phase d'exécution.
    pub fn set_running(&mut self, pid: u32) {
        self.phase = GamePhase::Running { pid };
        self.status = format!("pid {pid}");
    }

    /// Passe en phase d'arrêt.
    pub fn set_stopping(&mut self) {
        if self.phase.is_active() {
            self.phase = GamePhase::Stopping;
        }
    }

    /// Passe en phase terminée.
    pub fn set_finished(&mut self, code: i32) {
        self.phase = GamePhase::Finished(code);
        self.status = format!("code {code}");
        self.progress.finished = true;
    }

    /// Passe en phase d'échec.
    pub fn set_failed(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.console.push_system(format!("ERREUR : {message}"));
        self.phase = GamePhase::Failed(message.clone());
        self.status = message;
        self.progress.finished = true;
    }

    /// Affiche une notification.
    pub fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            kind,
        });
    }
}

/// Découpe un texte multiligne en lignes non vides (arguments JVM).
pub fn parse_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lignes_jvm_analysees() {
        assert_eq!(
            parse_lines("-XX:+UseG1GC\n\n  -Dfoo=bar  "),
            vec!["-XX:+UseG1GC".to_string(), "-Dfoo=bar".to_string()]
        );
        assert!(parse_lines("   \n ").is_empty());
    }

    #[test]
    fn classification_des_lignes() {
        assert_eq!(
            classify_line("[12:00:00] [Render thread/INFO]: Salut"),
            LogLevel::Info
        );
        assert_eq!(
            classify_line("[12:00:00] [Render thread/WARN]: lent"),
            LogLevel::Warn
        );
        assert_eq!(
            classify_line("[12:00:00] [main/ERROR]: boom"),
            LogLevel::Error
        );
        assert_eq!(
            classify_line("java.lang.NullPointerException: null"),
            LogLevel::Error
        );
    }

    #[test]
    fn console_bornee() {
        let mut console = ConsoleState::new(32);
        for i in 0..100 {
            console.push(format!("ligne {i}"));
        }
        assert_eq!(console.len(), 32);
        // Les plus anciennes ont été évincées.
        assert!(console.iter().next().unwrap().text.contains("ligne 68"));
        assert!(console.iter().last().unwrap().text.contains("ligne 99"));
        console.clear();
        assert!(console.is_empty());
    }

    #[test]
    fn progression() {
        let mut progress = InstallProgress::default();
        assert_eq!(progress.fraction(), 0.0);
        progress.files_total = 100;
        progress.files_done = 25;
        assert!((progress.fraction() - 0.25).abs() < f32::EPSILON);
        assert_eq!(InstallProgress::human_bytes(1536), "2 Kio");
        assert_eq!(InstallProgress::human_bytes(2 * 1024 * 1024), "2.0 Mio");
        progress.reset();
        assert_eq!(progress.files_done, 0);
    }

    #[test]
    fn phases_de_jeu() {
        let mut state = AppState::default();
        assert_eq!(state.phase, GamePhase::Idle);
        assert!(!state.phase.is_active());
        state.set_stage("stage_install");
        assert!(state.phase.is_active());
        assert!(!state.phase.is_running());
        state.set_running(1234);
        assert!(state.phase.is_running());
        state.set_stopping();
        assert_eq!(state.phase, GamePhase::Stopping);
        state.set_finished(0);
        assert_eq!(state.phase, GamePhase::Finished(0));
        assert!(!state.phase.is_active());
        state.set_failed("boom");
        assert!(matches!(state.phase, GamePhase::Failed(_)));
        assert!(!state.console.is_empty());
    }

    #[test]
    fn progression_appliquee() {
        let mut state = AppState::default();
        let event = crate::backend::ProgressEvent {
            files_total: 10,
            files_done: 5,
            bytes_expected: 1000,
            bytes_downloaded: 500,
            current: "lib.jar".into(),
            message: "téléchargement".into(),
            finished: false,
        };
        state.apply_progress(&event);
        assert!((state.progress.fraction() - 0.5).abs() < f32::EPSILON);
        assert_eq!(state.progress.current, "lib.jar");
        assert!(!state.progress.finished);
    }

    fn example_instances() -> Vec<InstanceSummary> {
        vec![
            InstanceSummary {
                id: "vanilla".into(),
                name: "Vanilla 1.20.1".into(),
                version: "1.20.1".into(),
                loader: "Vanilla".into(),
                group: "Survie".into(),
                play_seconds: 0,
                icon_path: None,
            },
            InstanceSummary {
                id: "fabric".into(),
                name: "Fabric créatif".into(),
                version: "1.20.1".into(),
                loader: "Fabric".into(),
                group: "Tests".into(),
                play_seconds: 0,
                icon_path: None,
            },
        ]
    }

    #[test]
    fn selection_et_recherche() {
        let mut state = AppState::default();
        state.set_instances(example_instances());
        assert_eq!(state.selected_instance.as_deref(), Some("vanilla"));
        assert_eq!(state.selected_instance().unwrap().name, "Vanilla 1.20.1");

        // Sélection par identifiant.
        assert!(state.select_instance("fabric"));
        assert_eq!(state.selected_instance.as_deref(), Some("fabric"));
        assert!(!state.select_instance("inconnue"));
        assert_eq!(state.selected_instance.as_deref(), Some("fabric"));

        // Recherche multi-mots, insensible à la casse.
        state.instance_search = "fabric  TEST".into();
        let visible = state.visible_instances();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "fabric");
        state.instance_search = "1.20.1".into();
        assert_eq!(state.visible_instances().len(), 2);
        state.instance_search = "  ".into();
        assert_eq!(state.visible_instances().len(), 2);
        state.instance_search = "aucun".into();
        assert!(state.visible_instances().is_empty());
    }

    #[test]
    fn selection_invalide_est_remplacee() {
        let mut state = AppState::default();
        state.set_instances(example_instances());
        state.selected_instance = Some("disparue".into());
        state.set_instances(example_instances());
        assert_eq!(state.selected_instance.as_deref(), Some("vanilla"));
        state.set_instances(Vec::new());
        assert!(state.selected_instance.is_none());
    }

    #[test]
    fn pages_et_selection_d_instance() {
        let mut state = AppState::default();
        assert_eq!(state.page, Page::Instances);
        state.set_instances(example_instances());
        assert_eq!(state.page, Page::Instances);

        state.page = Page::Mods;
        // Même instance : la page est conservée.
        assert!(state.select_instance("vanilla"));
        assert_eq!(state.page, Page::Mods);
        // Un simple clic de sélection ne quitte pas la page courante.
        assert!(state.select_instance("fabric"));
        assert_eq!(state.page, Page::Mods);
        assert_eq!(state.selected_instance.as_deref(), Some("fabric"));

        // Les pages globales restent accessibles sans sélection.
        state.selected_instance = None;
        state.open_page(Page::Settings);
        assert_eq!(state.page, Page::Settings);
        state.open_page(Page::Mods);
        assert_eq!(state.page, Page::Instances);

        assert!(!Page::Instances.is_instance());
        assert!(Page::Overview.is_instance());
        assert!(Page::Backups.is_instance());
        assert!(Page::Screenshots.is_instance());
        assert!(Page::Servers.is_instance());
        assert!(Page::GameOptions.is_instance());
        assert!(!Page::Accounts.is_instance());
        assert_eq!(Page::Instances.label_key(), "page_instances");
        assert_eq!(Page::About.label_key(), "page_about");
        assert_eq!(Page::Backups.label_key(), "page_backups");
        assert_eq!(Page::Screenshots.label_key(), "page_screenshots");
        assert_eq!(Page::Servers.label_key(), "page_servers");
        assert_eq!(Page::GameOptions.label_key(), "page_game_options");
    }

    #[test]
    fn bouton_mise_a_jour() {
        assert_eq!(
            UpdateAction::for_state(false, false, false),
            UpdateAction::Check
        );
        assert_eq!(
            UpdateAction::for_state(true, false, false),
            UpdateAction::Apply
        );
        assert_eq!(
            UpdateAction::for_state(true, false, true),
            UpdateAction::Restart
        );
        assert_eq!(
            UpdateAction::for_state(false, true, false),
            UpdateAction::Wait
        );
        assert_eq!(UpdateAction::Wait.label_key(), "update_busy");
        assert!(!UpdateAction::Wait.enabled());
        assert!(UpdateAction::Apply.enabled());

        let mut state = AppState::default();
        assert_eq!(state.update_action(), UpdateAction::Check);
        state.update_available = Some(UpdateView {
            version: "9.9.9".into(),
            date: None,
            notes: None,
            size: None,
        });
        assert_eq!(state.update_action(), UpdateAction::Apply);
        state.update_busy = true;
        assert_eq!(state.update_action(), UpdateAction::Wait);
        state.update_busy = false;
        state.update_applied = true;
        assert_eq!(state.update_action(), UpdateAction::Restart);
    }

    #[test]
    fn raccourcis_de_pages() {
        assert_eq!(shortcut_page(true, Some(1), false), Some(Page::Overview));
        assert_eq!(shortcut_page(true, Some(2), false), Some(Page::Mods));
        assert_eq!(shortcut_page(true, Some(3), false), Some(Page::Logs));
        assert_eq!(
            shortcut_page(true, Some(4), false),
            Some(Page::InstanceSettings)
        );
        assert_eq!(shortcut_page(true, Some(5), false), Some(Page::Backups));
        assert_eq!(shortcut_page(true, Some(6), false), Some(Page::Screenshots));
        assert_eq!(shortcut_page(true, Some(7), false), Some(Page::Servers));
        assert_eq!(shortcut_page(true, Some(8), false), Some(Page::GameOptions));
        assert_eq!(shortcut_page(true, None, true), Some(Page::Settings));
        assert_eq!(shortcut_page(false, Some(1), false), None);
        assert_eq!(shortcut_page(true, Some(9), false), None);
    }

    #[test]
    fn progression_de_mise_a_jour() {
        let mut state = AppState::default();
        let event = crate::backend::UpdateProgressEvent {
            files_total: 1,
            files_done: 1,
            bytes_expected: 4096,
            bytes_downloaded: 1024,
            message: "téléchargement".into(),
        };
        state.apply_update_progress(&event);
        assert!((state.update_progress.fraction() - 0.25).abs() < f32::EPSILON);
        assert_eq!(state.update_progress.files_done, 1);
        assert_eq!(state.update_progress.message, "téléchargement");
        state.update_progress.reset();
        assert_eq!(state.update_progress.fraction(), 0.0);
        assert!(state.update_progress.message.is_empty());
    }

    #[test]
    fn formulaires_instances_et_mods() {
        assert_eq!(
            LoaderChoice::from_instance("vanilla"),
            LoaderChoice::Vanilla
        );
        assert_eq!(
            LoaderChoice::from_instance("fabric 0.16.9"),
            LoaderChoice::Fabric
        );
        assert_eq!(
            LoaderChoice::from_instance("neoforge 20.2.93"),
            LoaderChoice::NeoForge
        );
        assert_eq!(
            LoaderChoice::Fabric.mods_loader(),
            Some(launcher_core::mods::Loader::Fabric)
        );
        assert_eq!(LoaderChoice::Vanilla.mods_loader(), None);

        let mut form = AddInstanceForm::default();
        assert_eq!(form.suggested_name(), "Minecraft 1.20.1");
        form.name = "Pack test".into();
        assert_eq!(form.suggested_name(), "Pack test");

        let mods = ModsState::default();
        assert_eq!(mods.tab, ModsTab::Search);
        assert_eq!(mods.source, ModsSource::Modrinth);
        assert_eq!(mods.kind, ModsKind::Mod);
        assert!(mods.results.is_empty());

        let core = launcher_core::instances::InstanceSummary {
            id: "pack".into(),
            name: "Pack".into(),
            mc_version: "1.20.1".into(),
            loader: "fabric 0.16.9".into(),
            group: "Tests".into(),
            icon: None,
            memory_mb: 4096,
            last_used: 0,
            play_seconds: 0,
            last_played: 0,
            last_session_seconds: 0,
            game_dir: std::path::PathBuf::from("/tmp/pack"),
        };
        let summary = InstanceSummary::from_core(&core);
        assert_eq!(summary.id, "pack");
        assert_eq!(summary.subtitle(), "1.20.1 · fabric 0.16.9");
        assert_eq!(summary.play_seconds, 0);

        let mut state = AppState::default();
        state.add_form = Some(AddInstanceForm::default());
        state.import_form = Some(ImportInstanceForm::default());
        assert!(state.add_form.is_some());
        assert!(state.import_form.is_some());
    }

    #[test]
    fn formulaire_serveur_valide_et_nettoie() {
        let mut form = AddServerForm::default();
        assert_eq!(form.validate(), Err("servers_err_name"));
        form.name = "  Serveur  ".into();
        assert_eq!(form.validate(), Err("servers_err_ip"));
        form.ip = "play.exemple.net  ".into();
        assert_eq!(
            form.validate(),
            Ok(("Serveur".to_string(), "play.exemple.net".to_string()))
        );
        form.ip = "play exemple.net".into();
        assert_eq!(form.validate(), Err("servers_err_ip_spaces"));
        form.clear();
        assert!(form.name.is_empty() && form.ip.is_empty() && form.error.is_none());
    }

    #[test]
    fn etat_contenu_charge_et_actions() {
        let mut content = ContentState::default();
        content.begin_load();
        assert!(content.loading);
        let snapshot = crate::backend::ContentSnapshot {
            instance_id: "i1".into(),
            ..Default::default()
        };
        content.apply_loaded(Ok(snapshot.clone()));
        assert!(!content.loading);
        assert_eq!(content.snapshot, snapshot);

        content.add_server_form.name = "Test".into();
        content.add_server_form.ip = "localhost".into();
        content.add_server_pending = true;
        content.apply_action(Err("boom".into()));
        assert_eq!(content.action_error.as_deref(), Some("boom"));
        assert_eq!(content.add_server_form.error.as_deref(), Some("boom"));
        // Le brouillon est conservé en cas d'échec.
        assert_eq!(content.add_server_form.name, "Test");

        content.add_server_pending = true;
        content.apply_action(Ok("Serveur ajouté".into()));
        assert_eq!(content.status, "Serveur ajouté");
        assert!(content.action_error.is_none());
        assert!(content.add_server_form.name.is_empty());
        assert!(content.add_server_form.ip.is_empty());
        // Un rechargement réussi ne masque pas une erreur d'action précédente.
        content.apply_action(Err("échec".into()));
        content.apply_loaded(Ok(snapshot));
        assert_eq!(content.action_error.as_deref(), Some("échec"));
    }

    #[test]
    fn confirmations_de_suppression_de_contenu() {
        let mut content = ContentState::default();
        content.request_delete_world("Monde");
        assert_eq!(content.take_delete_world().as_deref(), Some("Monde"));
        assert!(content.delete_world_confirm.is_none());

        let pending = PendingBackupDelete {
            world: "Monde".into(),
            file_name: "Monde-1.zip".into(),
            path: PathBuf::from("/tmp/Monde-1.zip"),
        };
        content.request_delete_backup(pending.clone());
        assert_eq!(content.delete_backup_confirm.as_ref(), Some(&pending));
        // Un succès d'action efface les confirmations en attente.
        content.apply_action(Ok("ok".into()));
        assert!(content.delete_backup_confirm.is_none());
    }

    #[test]
    fn formatage_des_dates_et_tailles() {
        assert_eq!(format_unix_time(0), "1970-01-01 00:00");
        assert_eq!(format_unix_time(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(human_file_size(512), "512 o");
        assert_eq!(human_file_size(1536), "2 Kio");
        assert_eq!(human_file_size(2 * 1024 * 1024), "2.0 Mio");
    }

    #[test]
    fn formulaire_options_jeu_valeurs_par_defaut() {
        let form = GameOptionsForm::default();
        assert_eq!(form.language, "en_us");
        assert_eq!(form.render_distance, 12);
        assert_eq!(form.simulation_distance, 12);
        assert_eq!(form.graphics_mode, GraphicsMode::Fancy);
        assert!(!form.fullscreen);
        assert_eq!(form.max_fps, 120);
        assert_eq!(form.fov, 70);
        assert_eq!(form.gui_scale, 0);
        assert!(form.pause_on_lost_focus);
        assert!(!form.auto_jump);
        assert_eq!(form.chat_visibility, ChatVisibility::Full);
        assert!(form.resource_packs.is_empty());
        assert!(form.incompatible_resource_packs.is_empty());
        assert!(form.validate().is_ok());
    }

    #[test]
    fn formulaire_options_jeu_conversion_et_validation() {
        let snapshot = GameOptionsSnapshot {
            path: PathBuf::from("/jeu/options.txt"),
            exists: true,
            language: "fr_fr".into(),
            render_distance: 16,
            simulation_distance: 8,
            graphics_mode: GraphicsMode::Fabulous,
            fullscreen: true,
            max_fps: 144,
            fov: 90,
            gui_scale: 3,
            pause_on_lost_focus: false,
            auto_jump: true,
            chat_visibility: ChatVisibility::System,
            resource_packs: vec!["vanilla".into(), "file/Mon Pack.zip".into()],
            incompatible_resource_packs: vec!["file/Old Pack.zip".into()],
            option_count: 12,
            raw_lines: 2,
        };
        let form = GameOptionsForm::from_snapshot(&snapshot);
        assert_eq!(form.language, "fr_fr");
        assert_eq!(form.render_distance, 16);
        assert_eq!(form.graphics_mode, GraphicsMode::Fabulous);
        assert!(form.fullscreen);
        assert_eq!(form.max_fps, 144);
        assert_eq!(form.fov, 90);
        assert_eq!(form.gui_scale, 3);
        assert!(!form.pause_on_lost_focus);
        assert!(form.auto_jump);
        assert_eq!(form.chat_visibility, ChatVisibility::System);
        assert_eq!(form.resource_packs, "vanilla\nfile/Mon Pack.zip");
        assert_eq!(form.incompatible_resource_packs, "file/Old Pack.zip");

        // Langue : espaces autour tolérés, code nettoyé.
        assert_eq!(form.validated_language(), Ok("fr_fr"));
        let mut invalid = form.clone();
        invalid.language = "  ".into();
        assert_eq!(
            invalid.validated_language(),
            Err("game_options_err_language")
        );
        invalid.language = "fr fr".into();
        assert_eq!(invalid.validate(), Err("game_options_err_language"));
        invalid.language = "fr:fr".into();
        assert_eq!(invalid.validate(), Err("game_options_err_language"));
        invalid.language = " fr_fr ".into();
        assert_eq!(invalid.validated_language(), Ok("fr_fr"));

        // Packs : lignes et virgules, espaces ignorés, entrées vides écartées.
        assert_eq!(
            GameOptionsForm::parse_packs(" vanilla , file/A.zip\n\n file/Mon Pack.zip,\r\n"),
            vec![
                "vanilla".to_string(),
                "file/A.zip".to_string(),
                "file/Mon Pack.zip".to_string()
            ]
        );
        assert!(GameOptionsForm::parse_packs("  , \n ").is_empty());
        assert!(GameOptionsForm::parse_packs("").is_empty());
    }

    #[test]
    fn formulaire_options_jeu_applique_et_preserve() {
        let mut options = GameOptions::parse(
            "# commentaire conservé\n\
             statut:inconnu\n\
             lastServer:play.exemple.net:25565\n\
             lang:en_us\n\
             renderDistance:8\n",
        );
        let mut form = GameOptionsForm::default();
        form.language = " fr_fr ".into();
        form.render_distance = 99; // borné par le setter du cœur
        form.simulation_distance = 1; // borné par le setter du cœur
        form.graphics_mode = GraphicsMode::Fast;
        form.fullscreen = true;
        form.max_fps = 144;
        form.fov = 90;
        form.gui_scale = 2;
        form.pause_on_lost_focus = false;
        form.auto_jump = true;
        form.chat_visibility = ChatVisibility::Hidden;
        form.resource_packs = "vanilla, file/Mon Pack.zip".into();
        form.incompatible_resource_packs = "file/Old Pack.zip".into();
        form.apply_to(&mut options).unwrap();

        // Inconnues, lignes brutes et ordre conservés.
        assert_eq!(options.get("statut"), Some("inconnu"));
        assert_eq!(options.get("lastServer"), Some("play.exemple.net:25565"));
        assert_eq!(
            options.raw_lines().collect::<Vec<_>>(),
            vec!["# commentaire conservé"]
        );
        let text = options.to_text();
        assert!(text.starts_with("# commentaire conservé\nstatut:inconnu\n"));
        assert!(text.contains("lastServer:play.exemple.net:25565\n"));
        // Valeurs connues mises à jour.
        assert_eq!(options.language(), "fr_fr");
        assert_eq!(options.render_distance(), 32);
        assert_eq!(options.simulation_distance(), 5);
        assert_eq!(options.graphics_mode(), GraphicsMode::Fast);
        assert!(options.fullscreen());
        assert_eq!(options.max_fps(), 144);
        assert_eq!(options.fov(), 90);
        assert_eq!(options.gui_scale(), 2);
        assert!(!options.pause_on_lost_focus());
        assert!(options.auto_jump());
        assert_eq!(options.chat_visibility(), ChatVisibility::Hidden);
        assert_eq!(
            options.resource_packs(),
            vec!["vanilla".to_string(), "file/Mon Pack.zip".to_string()]
        );
        assert_eq!(
            options.incompatible_resource_packs(),
            vec!["file/Old Pack.zip".to_string()]
        );

        // Langue invalide : aucune mutation.
        let mut unchanged = options.clone();
        let mut invalid = form.clone();
        invalid.language = "fr fr".into();
        assert_eq!(
            invalid.apply_to(&mut unchanged),
            Err("game_options_err_language")
        );
        assert_eq!(unchanged, options);
    }

    #[test]
    fn etat_options_jeu_charge_et_enregistre() {
        let expected = PathBuf::from("/jeu/options.txt");
        let mut state = GameOptionsState::default();
        assert!(state.needs_load(&expected));
        assert!(!state.is_busy());

        state.begin_load(expected.clone());
        assert!(state.loading);
        assert!(!state.needs_load(&expected));

        let snapshot = GameOptionsSnapshot {
            path: expected.clone(),
            exists: true,
            language: "fr_fr".into(),
            render_distance: 10,
            simulation_distance: 10,
            graphics_mode: GraphicsMode::Fast,
            fullscreen: false,
            max_fps: 60,
            fov: 80,
            gui_scale: 1,
            pause_on_lost_focus: true,
            auto_jump: false,
            chat_visibility: ChatVisibility::Full,
            resource_packs: vec!["vanilla".into()],
            incompatible_resource_packs: Vec::new(),
            option_count: 5,
            raw_lines: 1,
        };
        state.apply_loaded(Ok(snapshot));
        assert!(!state.loading && !state.is_busy());
        assert!(state.loaded);
        assert!(state.exists);
        assert_eq!(state.form.language, "fr_fr");
        assert_eq!(state.form.resource_packs, "vanilla");
        assert_eq!(state.option_count, 5);
        assert_eq!(state.raw_lines, 1);
        assert!(!state.dirty);
        assert!(state.error.is_none());
        // Un autre chemin (instance changée) redemande un chargement.
        assert!(state.needs_load(Path::new("/autre/options.txt")));

        state.mark_dirty();
        state.begin_save();
        assert!(state.saving && state.is_busy());
        state.apply_saved(Err("disque plein".into()));
        assert!(!state.saving);
        assert_eq!(state.error.as_deref(), Some("disque plein"));
        // Les modifications restent marquées comme non enregistrées.
        assert!(state.dirty);

        state.begin_save();
        state.apply_saved(Ok("Options du jeu enregistrées.".into()));
        assert_eq!(state.status, "Options du jeu enregistrées.");
        assert!(state.error.is_none());
        assert!(!state.dirty);

        state.begin_load(expected.clone());
        state.apply_loaded(Err("non UTF-8".into()));
        assert!(!state.loading);
        assert!(!state.loaded);
        assert_eq!(state.error.as_deref(), Some("non UTF-8"));

        state.reset_for_instance();
        assert!(state.path.is_none());
        assert!(!state.loaded);
        assert!(!state.exists);
        assert_eq!(state.form, GameOptionsForm::default());
    }

    #[test]
    fn grille_responsive_et_groupes() {
        assert_eq!(grid_columns(600.0, 180.0, 12.0), 3);
        assert_eq!(grid_columns(300.0, 180.0, 12.0), 1);
        assert_eq!(grid_columns(0.0, 180.0, 12.0), 1);

        let make = |id: &str, name: &str, group: &str| InstanceSummary {
            id: id.into(),
            name: name.into(),
            version: "1.20.1".into(),
            loader: "Vanilla".into(),
            group: group.into(),
            play_seconds: 0,
            icon_path: None,
        };
        let mut state = AppState::default();
        state.set_instances(vec![
            make("b", "Beta", "Zeta"),
            make("u", "Sans groupe", ""),
            make("a", "Alpha", "Alpha"),
            make("a2", "Alpha bis", "Alpha"),
            make("z", "Zeta 2", "Zeta"),
        ]);
        let groups = state.grouped_visible_instances();
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].0.as_deref(), Some("Alpha"));
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[1].0.as_deref(), Some("Zeta"));
        assert_eq!(groups[1].1.len(), 2);
        assert_eq!(groups[2].0, None);
        assert_eq!(groups[2].1[0].id, "u");

        // Filtre par groupe puis recherche conservés dans la grille.
        state.group_filter = Some("Alpha".into());
        let groups = state.grouped_visible_instances();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].1.len(), 2);
        state.instance_search = "alpha bis".into();
        let groups = state.grouped_visible_instances();
        assert_eq!(groups[0].1.len(), 1);
        assert_eq!(groups[0].1[0].id, "a2");
    }

    #[test]
    fn actions_du_panneau_droit_et_du_menu() {
        let idle = panel_actions(false);
        assert_eq!(idle[0], InstanceAction::Launch);
        for required in [
            InstanceAction::Launch,
            InstanceAction::Edit,
            InstanceAction::OpenFolder,
            InstanceAction::Duplicate,
            InstanceAction::Delete,
        ] {
            assert!(idle.contains(&required), "action manquante : {required:?}");
        }
        let active = panel_actions(true);
        assert_eq!(active[0], InstanceAction::Stop);
        assert!(!active.contains(&InstanceAction::Launch));
        assert_eq!(active[1], InstanceAction::Edit);

        let menu = context_menu_actions(false);
        for required in [
            InstanceAction::Launch,
            InstanceAction::Edit,
            InstanceAction::Duplicate,
            InstanceAction::Export,
            InstanceAction::OpenFolder,
            InstanceAction::Rename,
            InstanceAction::Delete,
        ] {
            assert!(menu.contains(&required), "action manquante : {required:?}");
        }
        assert_eq!(context_menu_actions(true)[0], InstanceAction::Stop);
        assert_eq!(InstanceAction::Launch.icon(), "▶");
        assert_eq!(InstanceAction::Stop.icon(), "■");
        assert_eq!(InstanceAction::Edit.label_key(), "instance_edit");
        assert_eq!(InstanceAction::OpenFolder.label_key(), "instance_open_folder");
    }

    #[test]
    fn etat_de_la_barre_de_statut() {
        let mut state = AppState::default();
        let snapshot = state.status_bar_snapshot();
        assert_eq!(snapshot.phase_key, "phase_idle");
        assert!(snapshot.phase_detail.is_none());
        assert!(!snapshot.active);
        assert!(snapshot.progress.is_none());
        assert_eq!(snapshot.instances, 0);
        assert!(snapshot.selected.is_none());

        state.set_instances(example_instances());
        let snapshot = state.status_bar_snapshot();
        assert_eq!(snapshot.instances, 2);
        assert_eq!(snapshot.selected.as_deref(), Some("Vanilla 1.20.1"));

        state.set_stage("stage_launch");
        state.apply_progress(&crate::backend::ProgressEvent {
            files_total: 10,
            files_done: 4,
            bytes_expected: 1000,
            bytes_downloaded: 400,
            current: "x".into(),
            message: String::new(),
            finished: false,
        });
        let snapshot = state.status_bar_snapshot();
        assert_eq!(snapshot.phase_key, "stage_launch");
        assert!(snapshot.active);
        assert_eq!(snapshot.progress, Some((4, 10)));

        state.set_running(4242);
        let snapshot = state.status_bar_snapshot();
        assert_eq!(snapshot.phase_key, "phase_running");
        assert_eq!(snapshot.phase_detail.as_deref(), Some("4242"));
        assert!(snapshot.active);

        state.set_finished(0);
        state.apply_progress(&crate::backend::ProgressEvent {
            files_total: 10,
            files_done: 10,
            bytes_expected: 1000,
            bytes_downloaded: 1000,
            current: String::new(),
            message: String::new(),
            finished: true,
        });
        let snapshot = state.status_bar_snapshot();
        assert_eq!(snapshot.phase_key, "phase_finished");
        assert_eq!(snapshot.phase_detail.as_deref(), Some("0"));
        assert!(!snapshot.active);
        assert!(snapshot.progress.is_none());

        state.set_failed("moteur introuvable");
        let snapshot = state.status_bar_snapshot();
        assert_eq!(snapshot.phase_key, "phase_failed");
        assert_eq!(snapshot.phase_detail.as_deref(), Some("moteur introuvable"));
    }

    #[test]
    fn temps_de_jeu_et_session() {
        assert_eq!(format_play_time(0), "0 s");
        assert_eq!(format_play_time(45), "45 s");
        assert_eq!(format_play_time(60), "1 min");
        assert_eq!(format_play_time(3600 + 5 * 60), "1 h 05 min");

        let mut state = AppState::default();
        state.set_instances(example_instances());
        assert_eq!(state.play_seconds("vanilla"), Some(0));
        assert!(state.add_play_seconds("vanilla", 125));
        assert_eq!(state.play_seconds("vanilla"), Some(125));
        assert!(state.set_play_seconds("vanilla", 3600));
        assert_eq!(state.play_seconds("vanilla"), Some(3600));
        assert!(!state.set_play_seconds("inconnue", 10));

        let start = Instant::now();
        let session = PlaySession::new("vanilla", 3600, start);
        assert_eq!(session.live_total(start), 3600);
        assert_eq!(
            session.live_total(start + std::time::Duration::from_secs(65)),
            3665
        );
        assert_eq!(
            session.elapsed_seconds(start + std::time::Duration::from_secs(65)),
            65
        );
    }
    #[test]
    fn prism_pages_et_groupes_replies() {
        let mut state = AppState::default();
        assert!(Page::ResourcePacks.is_instance());
        assert!(Page::ShaderPacks.is_instance());
        assert!(Page::Notes.is_instance());
        assert!(Page::ManagedPack.is_instance());
        assert!(Page::OtherLogs.is_instance());
        assert_eq!(Page::ResourcePacks.prism_label_key(), "prism_page_resource_packs");
        assert_eq!(Page::ShaderPacks.prism_label_key(), "prism_page_shader_packs");
        assert_eq!(Page::Notes.prism_label_key(), "prism_page_notes");
        assert_eq!(Page::ManagedPack.prism_label_key(), "prism_page_managed_pack");
        assert_eq!(Page::OtherLogs.prism_label_key(), "prism_page_other_logs");
        assert_eq!(Page::Overview.prism_label_key(), "prism_page_version");
        assert_eq!(SettingsTab::ALL.len(), 9);
        assert_eq!(SettingsTab::Appearance.label_key(), "prism_cat_appearance");
        assert!(!state.is_group_collapsed(Some("Survie")));
        assert!(!state.is_group_collapsed(None));
        state.toggle_group_collapsed(Some("Survie"));
        assert!(state.is_group_collapsed(Some("Survie")));
        state.toggle_group_collapsed(Some("Survie"));
        assert!(!state.is_group_collapsed(Some("Survie")));
        state.toggle_group_collapsed(None);
        assert!(!state.is_group_collapsed(None));
    }

}
