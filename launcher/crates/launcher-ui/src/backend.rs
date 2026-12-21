//! Backend asynchrone de l'interface.
//!
//! Toute opération bloquante ou réseau tourne dans un runtime tokio dédié ;
//! l'interface ne fait que **drainer** un canal `std::sync::mpsc` dans sa
//! boucle de rendu (jamais de `block_on` dans `update`). Chaque envoi de
//! message réveille egui via `Context::request_repaint`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use launcher_core::auth::microsoft::{self, MicrosoftAccount, MicrosoftAuth, TokenLocation};
use launcher_core::download::{DownloadOutcome, Downloader, Progress};
use launcher_core::error::Error;
use launcher_core::game_options::{ChatVisibility, GameOptions, GraphicsMode};
use launcher_core::install::{
    ensure_manifest, install_version, prepare_natives_for, resolve_version, InstallOptions,
    InstallReport,
};
use launcher_core::instance::Instance;
use launcher_core::instances::{
    InstanceManager, InstanceSummary as CoreInstanceSummary, NewInstance,
};
use launcher_core::jre::{ensure_java_with_instance, JavaResolution};
use launcher_core::launch::{build_launch_plan, spawn_game, GameControl, GameEvent, SessionAuth};
use launcher_core::loader::{self, LoaderInstallOptions, LoaderInstallReport, LoaderKind};
use launcher_core::meta::rules::{Features, OsEnv};
use launcher_core::mods::{
    CurseForgeClient, CurseSearchQuery, CurseVersionFilter, Loader, ModInstallOptions,
    ModrinthClient, ModrinthSearchQuery, ModrinthVersionFilter, ModsManager, PackKind,
    ReleaseChannel,
};
use launcher_core::paths::LauncherPaths;
use launcher_core::settings::LauncherSettings;
use launcher_core::update::{self, UpdateInfo};

use crate::state::{
    DeviceCodeView, GameOptionsForm, JavaView, LocalModView, LocalModsSnapshot, LocalPackView,
    ModSearchItem, ModVersionItem, ModsKind, ModsSource,
};

/// Étape de lancement affichée dans l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Manifeste Mojang.
    Manifest,
    /// JSON de version.
    Version,
    /// Installation (libs + assets).
    Install,
    /// Installation du mod loader.
    Loader,
    /// Résolution/téléchargement du JRE.
    Java,
    /// Extraction des natives.
    Natives,
    /// Lancement du jeu.
    Launch,
}

impl Stage {
    /// Clé de traduction.
    pub fn key(self) -> &'static str {
        match self {
            Stage::Manifest => "stage_manifest",
            Stage::Version => "stage_version",
            Stage::Install => "stage_install",
            Stage::Loader => "stage_loader",
            Stage::Java => "stage_java",
            Stage::Natives => "stage_natives",
            Stage::Launch => "stage_launch",
        }
    }
}

/// Instantané de progression (envoyé à chaque événement).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgressEvent {
    /// Fichiers attendus.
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

/// Instantané de progression d'une mise à jour du launcher.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateProgressEvent {
    /// Fichiers attendus.
    pub files_total: u64,
    /// Fichiers traités.
    pub files_done: u64,
    /// Octets attendus.
    pub bytes_expected: u64,
    /// Octets téléchargés.
    pub bytes_downloaded: u64,
    /// Message de statut.
    pub message: String,
}

/// Instantané du contenu local d'une instance (mondes, captures, serveurs).
///
/// Chaque partie porte sa propre erreur afin qu'un `servers.dat` corrompu ou
/// un dossier illisible ne masque pas le reste de la page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContentSnapshot {
    /// Identifiant de l'instance dont provient l'instantané.
    pub instance_id: String,
    /// Mondes détectés dans `saves/`, avec leurs sauvegardes ZIP.
    pub worlds: Vec<ContentWorld>,
    /// Erreur de scan des mondes (le cas échéant).
    pub worlds_error: Option<String>,
    /// Captures d'écran détectées dans `screenshots/`.
    pub screenshots: Vec<ContentScreenshot>,
    /// Erreur de scan des captures (le cas échéant).
    pub screenshots_error: Option<String>,
    /// Serveurs visibles lus depuis `servers.dat`.
    pub servers: Vec<ContentServer>,
    /// Erreur de lecture de `servers.dat` (fichier corrompu, etc.).
    pub servers_error: Option<String>,
}

/// Monde d'une instance avec la liste séparée de ses sauvegardes ZIP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentWorld {
    /// Nom du dossier du monde sous `saves/`.
    pub name: String,
    /// Taille récursive en octets.
    pub size_bytes: u64,
    /// Date de modification la plus récente (secondes Unix).
    pub modified: u64,
    /// Icône `icon.png` du monde si présente.
    pub icon_path: Option<PathBuf>,
    /// Sauvegardes ZIP listées pour ce monde.
    pub backups: Vec<ContentBackup>,
    /// Erreur de listage propre à ce monde.
    pub backups_error: Option<String>,
}

/// Sauvegarde ZIP d'un monde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentBackup {
    /// Nom du monde sauvegardé.
    pub world: String,
    /// Nom de fichier de l'archive.
    pub file_name: String,
    /// Chemin complet de l'archive.
    pub path: PathBuf,
    /// Taille de l'archive en octets.
    pub size_bytes: u64,
    /// Date de modification de l'archive (secondes Unix).
    pub modified: u64,
}

/// Capture d'écran d'une instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentScreenshot {
    /// Nom de fichier simple sous `screenshots/`.
    pub name: String,
    /// Chemin complet du fichier.
    pub path: PathBuf,
    /// Taille du fichier en octets.
    pub size_bytes: u64,
    /// Date de modification (secondes Unix).
    pub modified: u64,
}

/// Serveur visible lu depuis `servers.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentServer {
    /// Index dans la liste visible (pour la suppression).
    pub index: usize,
    /// Nom affiché.
    pub name: String,
    /// Adresse (`hôte` ou `hôte:port`).
    pub ip: String,
}

/// Instantané des options du jeu lu depuis `options.txt`.
///
/// Seules les valeurs éditables par l'interface sont transportées. Lors d'un
/// enregistrement, le backend relit toujours le fichier complet puis applique
/// le formulaire via les setters du cœur : les options inconnues et les lignes
/// brutes ne transitent donc pas par l'interface et restent préservées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameOptionsSnapshot {
    /// Chemin du fichier `options.txt`.
    pub path: PathBuf,
    /// Vrai si le fichier existait au chargement (sinon : valeurs par défaut).
    pub exists: bool,
    /// Langue du jeu (`lang`).
    pub language: String,
    /// Distance de rendu en chunks (`renderDistance`).
    pub render_distance: u32,
    /// Distance de simulation en chunks (`simulationDistance`).
    pub simulation_distance: u32,
    /// Mode graphique (`graphicsMode`).
    pub graphics_mode: GraphicsMode,
    /// Plein écran (`fullscreen`).
    pub fullscreen: bool,
    /// Limite de FPS (`maxFps`, `260` = illimité).
    pub max_fps: u32,
    /// Champ de vision en degrés (`fov`).
    pub fov: u32,
    /// Échelle de l'interface (`guiScale`, `0` = automatique).
    pub gui_scale: u32,
    /// Pause quand la fenêtre perd le focus (`pauseOnLostFocus`).
    pub pause_on_lost_focus: bool,
    /// Saut automatique (`autoJump`).
    pub auto_jump: bool,
    /// Visibilité du chat (`chatVisibility`).
    pub chat_visibility: ChatVisibility,
    /// Packs de ressources sélectionnés (`resourcePacks`).
    pub resource_packs: Vec<String>,
    /// Packs marqués incompatibles (`incompatibleResourcePacks`).
    pub incompatible_resource_packs: Vec<String>,
    /// Nombre d'options `clé:valeur` présentes dans le fichier.
    pub option_count: usize,
    /// Nombre de lignes brutes conservées telles quelles (vides, `#`, malformées).
    pub raw_lines: usize,
}

/// Message du backend vers l'interface.
#[derive(Debug)]
pub enum UiMessage {
    /// Étape de lancement en cours.
    Stage(Stage),
    /// Progression d'un lot de téléchargements.
    Progress(ProgressEvent),
    /// Installation terminée.
    InstallDone(Result<InstallReport, String>),
    /// Le jeu a démarré (PID).
    GameStarted(u32),
    /// Événement de la session de jeu (lignes, fin, erreur).
    Game(GameEvent),
    /// Java résolu.
    JavaReady(Result<JavaView, String>),
    /// Lancement en échec.
    LaunchFailed(String),
    /// Device code Microsoft à afficher.
    MsDeviceCode(Result<DeviceCodeView, String>),
    /// Connexion Microsoft réussie.
    MsSignedIn(Box<MicrosoftAccount>),
    /// Compte Microsoft chargé au démarrage.
    AccountLoaded(Option<Box<MicrosoftAccount>>, Option<TokenLocation>),
    /// Compte enregistré (emplacement + avertissement).
    MsStorage(TokenLocation, Option<String>),
    /// Erreur Microsoft.
    MsError(String),
    /// Liste multi-instances rechargée.
    InstancesLoaded(Result<Vec<CoreInstanceSummary>, String>),
    /// Instance chargée (sélection).
    InstanceOpened(Result<Instance, String>),
    /// Instance créée (loader éventuellement installé).
    InstanceCreated(Result<Instance, String>),
    /// Instance modifiée (réglages ou loader).
    InstanceUpdated(Result<Instance, String>),
    /// Instance renommée (identifiant).
    InstanceRenamed(Result<String, String>),
    /// Instance supprimée (identifiant).
    InstanceDeleted(Result<String, String>),
    /// Instance exportée (chemin de l'archive).
    InstanceExported(Result<PathBuf, String>),
    /// Instance importée.
    InstanceImported(Result<Instance, String>),
    /// Import en masse d'une installation Prism Launcher terminé.
    PrismImported(Result<launcher_core::prism::PrismBulkReport, String>),
    /// Résultat d'une recherche de mods/packs.
    ModSearch(Result<Vec<ModSearchItem>, String>),
    /// Versions compatibles d'un projet.
    ModVersions(String, Result<Vec<ModVersionItem>, String>),
    /// Contenu local rescanné.
    LocalMods(Result<LocalModsSnapshot, String>),
    /// Installation/suppression locale terminée.
    ModAction(Result<String, String>),
    /// Contenu de l'instance rechargé (mondes, captures, serveurs).
    ContentLoaded(Result<ContentSnapshot, String>),
    /// Action de contenu terminée (sauvegarde, restauration, suppression…).
    ContentActionDone(Result<String, String>),
    /// Options du jeu (`options.txt`) chargées pour une instance.
    GameOptionsLoaded(Result<GameOptionsSnapshot, String>),
    /// Options du jeu enregistrées (message de succès ou erreur).
    GameOptionsSaved(Result<String, String>),
    /// Mise à jour des mods suivis terminée.
    ModsUpdated(Result<String, String>),
    /// Instance enregistrée.
    InstanceSaved(Result<(), String>),
    /// Réglages enregistrés.
    SettingsSaved(Result<(), String>),
    /// Résultat d'une vérification de mise à jour (version disponible).
    UpdateChecked(Result<Option<Box<UpdateInfo>>, String>),
    /// Progression d'une mise à jour.
    UpdateProgress(UpdateProgressEvent),
    /// Mise à jour appliquée (ou échec).
    UpdateApplied(Result<(), String>),
}

/// Implémentation [`Progress`] qui pousse des instantanés vers l'interface.
pub struct UiProgress {
    tx: Sender<UiMessage>,
    ctx: Option<egui::Context>,
    files_total: AtomicU64,
    files_done: AtomicU64,
    bytes_expected: AtomicU64,
    bytes_downloaded: AtomicU64,
    current: Mutex<String>,
    message: Mutex<String>,
    finished: AtomicBool,
}

impl UiProgress {
    /// Progression branchée sur le canal de l'interface.
    pub fn new(tx: Sender<UiMessage>, ctx: Option<egui::Context>) -> Self {
        Self {
            tx,
            ctx,
            files_total: AtomicU64::new(0),
            files_done: AtomicU64::new(0),
            bytes_expected: AtomicU64::new(0),
            bytes_downloaded: AtomicU64::new(0),
            current: Mutex::new(String::new()),
            message: Mutex::new(String::new()),
            finished: AtomicBool::new(false),
        }
    }

    fn send(&self) {
        let event = ProgressEvent {
            files_total: self.files_total.load(Ordering::Relaxed),
            files_done: self.files_done.load(Ordering::Relaxed),
            bytes_expected: self.bytes_expected.load(Ordering::Relaxed),
            bytes_downloaded: self.bytes_downloaded.load(Ordering::Relaxed),
            current: self.current.lock().map(|s| s.clone()).unwrap_or_default(),
            message: self.message.lock().map(|s| s.clone()).unwrap_or_default(),
            finished: self.finished.load(Ordering::Relaxed),
        };
        let _ = self.tx.send(UiMessage::Progress(event));
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }
}

impl Progress for UiProgress {
    fn start(&self, files_total: usize, bytes_expected: u64) {
        self.files_total
            .store(files_total as u64, Ordering::Relaxed);
        self.files_done.store(0, Ordering::Relaxed);
        self.bytes_expected.store(bytes_expected, Ordering::Relaxed);
        self.bytes_downloaded.store(0, Ordering::Relaxed);
        self.finished.store(false, Ordering::Relaxed);
        self.send();
    }

    fn file_started(&self, label: &str) {
        if let Ok(mut current) = self.current.lock() {
            *current = label.to_string();
        }
        self.send();
    }

    fn file_done(&self, label: &str, bytes: u64, _outcome: DownloadOutcome) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
        self.bytes_downloaded.fetch_add(bytes, Ordering::Relaxed);
        if let Ok(mut current) = self.current.lock() {
            *current = label.to_string();
        }
        self.send();
    }

    fn file_failed(&self, label: &str, error: &str) {
        if let Ok(mut message) = self.message.lock() {
            *message = format!("échec {label} : {error}");
        }
        self.send();
    }

    fn message(&self, message: &str) {
        if let Ok(mut current) = self.message.lock() {
            *current = message.to_string();
        }
        self.send();
    }

    fn finish(&self) {
        self.finished.store(true, Ordering::Relaxed);
        self.send();
    }
}

/// Progression dédiée aux mises à jour.
///
/// N'écrit pas dans [`UiProgress`] : la progression d'installation de
/// l'onglet Jouer n'est pas écrasée par une mise à jour du launcher.
pub struct UpdateReporter {
    tx: Sender<UiMessage>,
    ctx: Option<egui::Context>,
    files_total: AtomicU64,
    files_done: AtomicU64,
    bytes_expected: AtomicU64,
    bytes_downloaded: AtomicU64,
    message: Mutex<String>,
}

impl UpdateReporter {
    /// Rapporteur branché sur le canal de l'interface.
    pub fn new(tx: Sender<UiMessage>, ctx: Option<egui::Context>) -> Self {
        Self {
            tx,
            ctx,
            files_total: AtomicU64::new(0),
            files_done: AtomicU64::new(0),
            bytes_expected: AtomicU64::new(0),
            bytes_downloaded: AtomicU64::new(0),
            message: Mutex::new(String::new()),
        }
    }

    fn send(&self) {
        let event = UpdateProgressEvent {
            files_total: self.files_total.load(Ordering::Relaxed),
            files_done: self.files_done.load(Ordering::Relaxed),
            bytes_expected: self.bytes_expected.load(Ordering::Relaxed),
            bytes_downloaded: self.bytes_downloaded.load(Ordering::Relaxed),
            message: self.message.lock().map(|s| s.clone()).unwrap_or_default(),
        };
        let _ = self.tx.send(UiMessage::UpdateProgress(event));
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }
}

impl Progress for UpdateReporter {
    fn start(&self, files_total: usize, bytes_expected: u64) {
        self.files_total
            .store(files_total as u64, Ordering::Relaxed);
        self.files_done.store(0, Ordering::Relaxed);
        self.bytes_expected.store(bytes_expected, Ordering::Relaxed);
        self.bytes_downloaded.store(0, Ordering::Relaxed);
        self.send();
    }

    fn file_started(&self, label: &str) {
        if let Ok(mut message) = self.message.lock() {
            *message = label.to_string();
        }
        self.send();
    }

    fn file_done(&self, label: &str, bytes: u64, _outcome: DownloadOutcome) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
        self.bytes_downloaded.fetch_add(bytes, Ordering::Relaxed);
        if let Ok(mut message) = self.message.lock() {
            *message = label.to_string();
        }
        self.send();
    }

    fn file_failed(&self, label: &str, error: &str) {
        if let Ok(mut message) = self.message.lock() {
            *message = format!("échec {label} : {error}");
        }
        self.send();
    }

    fn message(&self, message: &str) {
        if let Ok(mut current) = self.message.lock() {
            *current = message.to_string();
        }
        self.send();
    }

    fn finish(&self) {
        self.send();
    }
}

/// Backend de l'application.
pub struct Backend {
    runtime: tokio::runtime::Runtime,
    tx: Sender<UiMessage>,
    rx: Receiver<UiMessage>,
    ctx: Option<egui::Context>,
    game_slot: Arc<Mutex<Option<GameControl>>>,
    ms_task: Option<tokio::task::JoinHandle<()>>,
}

impl Backend {
    /// Crée le runtime tokio et le canal de messages.
    pub fn new(ctx: egui::Context) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("mcrs-backend")
            .enable_all()
            .build()?;
        let (tx, rx) = std::sync::mpsc::channel();
        Ok(Self {
            runtime,
            tx,
            rx,
            ctx: Some(ctx),
            game_slot: Arc::new(Mutex::new(None)),
            ms_task: None,
        })
    }

    /// Récupère les messages en attente sans bloquer.
    pub fn drain(&mut self) -> Vec<UiMessage> {
        let mut messages = Vec::new();
        while let Ok(message) = self.rx.try_recv() {
            messages.push(message);
        }
        messages
    }

    /// Arrête proprement le jeu et la connexion Microsoft en cours.
    pub fn shutdown(&mut self) {
        self.stop_game();
        if let Some(task) = self.ms_task.take() {
            task.abort();
        }
    }

    /// Arrête le jeu (SIGTERM puis SIGKILL après 10 s).
    pub fn stop_game(&self) {
        if let Ok(mut slot) = self.game_slot.lock() {
            if let Some(control) = slot.as_mut() {
                control.stop();
            }
        }
    }

    /// Enregistre les réglages et l'instance (puis relit les réglages).
    pub fn save_settings_and_instance(
        &self,
        settings: LauncherSettings,
        settings_path: Option<PathBuf>,
        instance: Instance,
        paths: LauncherPaths,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let settings_result = match &settings_path {
                Some(path) => settings.save_to(path).map_err(|e| e.to_string()),
                None => settings.save().map_err(|e| e.to_string()),
            };
            let instance_result = instance
                .save(&paths)
                .and_then(|()| instance.ensure_game_dirs(&paths))
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::SettingsSaved(settings_result));
            let _ = tx.send(UiMessage::InstanceSaved(instance_result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Enregistre une instance puis crée son arborescence de jeu.
    pub fn save_instance(&self, paths: LauncherPaths, instance: Instance) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = instance
                .save(&paths)
                .and_then(|()| instance.ensure_game_dirs(&paths))
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceSaved(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Recharge la liste des instances via le gestionnaire.
    pub fn load_instances(&self, paths: LauncherPaths) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = InstanceManager::new(paths)
                .list()
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstancesLoaded(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Charge une instance précise (sélection dans la liste latérale).
    pub fn open_instance(&self, paths: LauncherPaths, id: String) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = InstanceManager::new(paths)
                .load(&id)
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceOpened(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Crée une instance, installe le loader choisi puis renvoie l'instance.
    ///
    /// `loader` contient le type et la version demandée (`""` ou `latest` pour
    /// la version stable la plus récente).
    pub fn create_instance(
        &self,
        paths: LauncherPaths,
        request: NewInstance,
        loader: Option<(LoaderKind, String)>,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let send = |message: UiMessage| {
                let _ = tx.send(message);
                if let Some(ctx) = &ctx {
                    ctx.request_repaint();
                }
            };
            let manager = InstanceManager::new(paths.clone());
            let result = create_instance_flow(&paths, &manager, request, loader, &tx, &ctx).await;
            match result {
                Ok(instance) => send(UiMessage::InstanceCreated(Ok(instance))),
                Err(error) => send(UiMessage::InstanceCreated(Err(error))),
            }
        });
    }

    /// Enregistre les champs éditables d'une instance existante.
    pub fn update_instance(&self, paths: LauncherPaths, instance: Instance) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let id = instance.effective_id();
            let result = InstanceManager::new(paths.clone())
                .update(&id, |current| {
                    current.name = instance.name.clone();
                    current.memory_mb = instance.memory_mb;
                    current.width = instance.width;
                    current.height = instance.height;
                    current.jvm_args = instance.jvm_args.clone();
                    current.game_args = instance.game_args.clone();
                    current.offline_username = instance.offline_username.clone();
                    current.notes = instance.notes.clone();
                    current.group = instance.group.clone();
                })
                .and_then(|updated| {
                    updated.ensure_game_dirs(&paths)?;
                    Ok(updated)
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceUpdated(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Installe (ou réinstalle) un loader sur une instance existante.
    pub fn install_instance_loader(
        &self,
        paths: LauncherPaths,
        id: String,
        kind: LoaderKind,
        version: String,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let send = |message: UiMessage| {
                let _ = tx.send(message);
                if let Some(ctx) = &ctx {
                    ctx.request_repaint();
                }
            };
            let result = install_instance_loader_flow(&paths, &id, kind, &version, &tx, &ctx).await;
            match result {
                Ok(instance) => send(UiMessage::InstanceUpdated(Ok(instance))),
                Err(error) => send(UiMessage::InstanceUpdated(Err(error))),
            }
        });
    }

    /// Renomme une instance.
    pub fn rename_instance(&self, paths: LauncherPaths, id: String, name: String) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = InstanceManager::new(paths)
                .rename(&id, &name)
                .map(|_| ())
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceRenamed(result.map(|()| id)));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Duplique une instance.
    pub fn duplicate_instance(&self, paths: LauncherPaths, id: String) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = InstanceManager::new(paths)
                .duplicate(&id, None)
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceCreated(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Supprime une instance.
    pub fn delete_instance(&self, paths: LauncherPaths, id: String) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = InstanceManager::new(paths)
                .delete(&id)
                .map(|()| id)
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceDeleted(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Exporte une instance dans une archive ZIP.
    pub fn export_instance(&self, paths: LauncherPaths, id: String, dest: PathBuf) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = InstanceManager::new(paths)
                .export_zip(&id, &dest)
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceExported(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Importe une instance (ZIP, Prism/MultiMC ou `.minecraft`).
    pub fn import_instance(
        &self,
        paths: LauncherPaths,
        kind: crate::state::ImportKind,
        source: PathBuf,
        name: Option<String>,
        mc_version: Option<String>,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let manager = InstanceManager::new(paths);
            // Une racine Prism complète (contenant instances/) est importée en
            // masse ; un dossier d'instance isolé garde l'import unitaire.
            let bulk = kind == crate::state::ImportKind::Prism
                && launcher_core::prism::PrismInstallation::detect(&source).is_ok();
            let result = match kind {
                crate::state::ImportKind::Zip => manager.import_zip(&source, name.as_deref()),
                crate::state::ImportKind::Prism if bulk => {
                    match manager.import_prism_installation(&source) {
                        Ok(report) => {
                            let _ = tx.send(UiMessage::PrismImported(Ok(report)));
                            if let Some(ctx) = &ctx {
                                ctx.request_repaint();
                            }
                            return;
                        }
                        Err(e) => Err(e),
                    }
                }
                crate::state::ImportKind::Prism => manager.import_prism(&source, name.as_deref()),
                crate::state::ImportKind::Vanilla => {
                    manager.import_vanilla(&source, name.as_deref(), mc_version.as_deref())
                }
            }
            .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::InstanceImported(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Recherche des mods/packs compatibles.
    #[allow(clippy::too_many_arguments)]
    pub fn search_mods(
        &self,
        game_version: String,
        source: ModsSource,
        kind: ModsKind,
        query: String,
        loader: Option<Loader>,
        api_key: String,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let result = search_mods_flow(game_version, source, kind, query, loader, api_key).await;
            let _ = tx.send(UiMessage::ModSearch(result));
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Liste les versions compatibles d'un projet.
    #[allow(clippy::too_many_arguments)]
    pub fn load_mod_versions(
        &self,
        project_id: String,
        game_version: String,
        source: ModsSource,
        kind: ModsKind,
        loader: Option<Loader>,
        api_key: String,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let result =
                mod_versions_flow(&project_id, game_version, source, kind, loader, api_key).await;
            let _ = tx.send(UiMessage::ModVersions(project_id, result));
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Installe un mod/pack depuis Modrinth ou CurseForge.
    #[allow(clippy::too_many_arguments)]
    pub fn install_mod(
        &self,
        game_dir: PathBuf,
        game_version: String,
        source: ModsSource,
        kind: ModsKind,
        project_id: String,
        version_id: Option<String>,
        loader: Option<Loader>,
        api_key: String,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let result = install_mod_flow(
                game_dir,
                game_version,
                source,
                kind,
                &project_id,
                version_id.as_deref(),
                loader,
                api_key,
            )
            .await;
            let _ = tx.send(UiMessage::ModAction(result));
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Met à jour tous les projets Modrinth suivis (lockfile).
    pub fn update_mods(&self, game_dir: PathBuf, game_version: String, loader: Loader) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let result = (|| async {
                let manager = ModsManager::new(&game_dir);
                let client = ModrinthClient::new()?;
                let options = ModInstallOptions {
                    game_version,
                    loader,
                    channel: ReleaseChannel::Release,
                    install_optional_dependencies: false,
                };
                let report = manager.update_modrinth(&client, &options).await?;
                let failures = report.failures();
                let mut text = format!("{} mod(s) mis à jour", report.updated_count());
                if !failures.is_empty() {
                    text.push_str(&format!(
                        " ; {} échec(s) : {}",
                        failures.len(),
                        failures.join(" | ")
                    ));
                }
                Ok::<_, launcher_core::Error>(text)
            })()
            .await
            .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::ModsUpdated(result));
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Rescanne les mods et packs locaux d'une instance.
    pub fn scan_local_mods(&self, game_dir: PathBuf) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = scan_local_snapshot(&game_dir).map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::LocalMods(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Charge en arrière-plan les mondes, sauvegardes, captures et serveurs.
    ///
    /// `backup_root` est la racine des archives ZIP de mondes (voir
    /// [`world_backup_root`]). Le résultat contient un instantané par partie
    /// avec ses erreurs éventuelles ; l'interface n'est jamais bloquée.
    pub fn load_content(&self, instance_id: String, game_dir: PathBuf, backup_root: PathBuf) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let snapshot = scan_content_snapshot(&instance_id, &game_dir, &backup_root);
            let _ = tx.send(UiMessage::ContentLoaded(Ok(snapshot)));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Charge les options du jeu (`game_dir/options.txt`) en arrière-plan.
    ///
    /// Un fichier absent renvoie un instantané avec les valeurs par défaut
    /// Vanilla et `exists = false` ; un fichier non UTF-8 ou illisible renvoie
    /// une erreur lisible sans paniquer.
    pub fn load_game_options(&self, game_dir: PathBuf) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = load_game_options_from(&game_dir);
            let _ = tx.send(UiMessage::GameOptionsLoaded(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Enregistre les options du jeu en préservant les options inconnues.
    ///
    /// Le fichier existant est toujours relu juste avant d'appliquer le
    /// formulaire via les setters du cœur, puis réécrit atomiquement par
    /// [`GameOptions::save`]. Un fichier absent est créé ; un fichier illisible
    /// (non UTF-8) provoque une erreur sans être écrasé.
    pub fn save_game_options(&self, game_dir: PathBuf, form: GameOptionsForm) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = save_game_options_to(&game_dir, &form);
            let _ = tx.send(UiMessage::GameOptionsSaved(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Sauvegarde un monde en archive ZIP dans `backup_root`.
    pub fn backup_world(&self, game_dir: PathBuf, backup_root: PathBuf, world: String) {
        self.spawn_content_action(move || {
            let backup = launcher_core::content::backup_world(&game_dir, &world, &backup_root)
                .map_err(|e| e.to_string())?;
            Ok(format!(
                "Monde « {world} » sauvegardé ({}).",
                crate::state::human_file_size(backup.size_bytes)
            ))
        });
    }

    /// Restaure une sauvegarde ZIP dans `saves/<world>`.
    pub fn restore_world_backup(&self, game_dir: PathBuf, backup_path: PathBuf, world: String) {
        self.spawn_content_action(move || {
            let outcome =
                launcher_core::content::restore_world_backup(&game_dir, &backup_path, &world)
                    .map_err(|e| e.to_string())?;
            Ok(match outcome.previous {
                Some(previous) => format!(
                    "Monde « {world} » restauré ({} fichier(s)) ; ancien monde conservé dans {}.",
                    outcome.files_restored,
                    previous.display()
                ),
                None => format!(
                    "Monde « {world} » restauré ({} fichier(s)).",
                    outcome.files_restored
                ),
            })
        });
    }

    /// Supprime définitivement un monde sous `saves/`.
    pub fn delete_world(&self, game_dir: PathBuf, world: String) {
        self.spawn_content_action(move || {
            launcher_core::content::delete_world(&game_dir, &world).map_err(|e| e.to_string())?;
            Ok(format!("Monde « {world} » supprimé."))
        });
    }

    /// Supprime une sauvegarde ZIP de monde.
    pub fn delete_world_backup(&self, backup_path: PathBuf, backup_root: PathBuf) {
        self.spawn_content_action(move || {
            launcher_core::content::delete_world_backup(&backup_path, &backup_root)
                .map_err(|e| e.to_string())?;
            Ok("Sauvegarde supprimée.".to_string())
        });
    }

    /// Supprime une capture d'écran de `screenshots/`.
    pub fn delete_screenshot(&self, game_dir: PathBuf, file_name: String) {
        self.spawn_content_action(move || {
            launcher_core::content::delete_screenshot(&game_dir, &file_name)
                .map_err(|e| e.to_string())?;
            Ok(format!("Capture « {file_name} » supprimée."))
        });
    }

    /// Ajoute un serveur dans `servers.dat` en relisant puis réécrivant le
    /// fichier (les champs inconnus et serveurs masqués sont préservés).
    pub fn add_server(&self, game_dir: PathBuf, name: String, ip: String) {
        self.spawn_content_action(move || {
            let name = name.trim().to_string();
            let ip = ip.trim().to_string();
            if name.is_empty() {
                return Err("nom de serveur vide".to_string());
            }
            if ip.is_empty() {
                return Err("adresse de serveur vide".to_string());
            }
            if ip.chars().any(char::is_whitespace) {
                return Err("l'adresse du serveur ne doit pas contenir d'espaces".to_string());
            }
            let path = game_dir.join("servers.dat");
            let mut servers =
                launcher_core::servers::read_servers(&path).map_err(|e| e.to_string())?;
            servers.add(launcher_core::servers::ServerEntry::new(name.clone(), ip));
            launcher_core::servers::write_servers(&path, &servers)
                .map_err(|e| e.to_string())?;
            Ok(format!("Serveur « {name} » ajouté."))
        });
    }

    /// Supprime le serveur visible à l'index `index` de `servers.dat`.
    pub fn remove_server(&self, game_dir: PathBuf, index: usize) {
        self.spawn_content_action(move || {
            let path = game_dir.join("servers.dat");
            let mut servers =
                launcher_core::servers::read_servers(&path).map_err(|e| e.to_string())?;
            let removed = servers
                .remove(index)
                .ok_or_else(|| format!("serveur introuvable (index {index})"))?;
            launcher_core::servers::write_servers(&path, &servers)
                .map_err(|e| e.to_string())?;
            let label = if removed.name.trim().is_empty() {
                removed.ip
            } else {
                removed.name
            };
            Ok(format!("Serveur « {label} » supprimé."))
        });
    }

    /// Exécute une action de contenu dans `spawn_blocking` et envoie
    /// [`UiMessage::ContentActionDone`].
    fn spawn_content_action<F>(&self, action: F)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = action();
            let _ = tx.send(UiMessage::ContentActionDone(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Active/désactive ou supprime une entrée locale.
    pub fn local_mod_action(
        &self,
        game_dir: PathBuf,
        kind: ModsKind,
        file_name: String,
        enabled: Option<bool>,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let manager = ModsManager::new(&game_dir);
            let result = (|| {
                if let Some(enabled) = enabled {
                    match kind {
                        ModsKind::Mod => manager.set_mod_enabled(&file_name, enabled)?,
                        ModsKind::ResourcePack => {
                            manager.set_resourcepack_enabled(&file_name, enabled)?
                        }
                        ModsKind::Shader => manager.set_shaderpack_enabled(&file_name, enabled)?,
                    };
                } else {
                    match kind {
                        ModsKind::Mod => manager.delete_local_mod(&file_name)?,
                        ModsKind::ResourcePack => {
                            manager.delete_pack(PackKind::ResourcePack, &file_name)?
                        }
                        ModsKind::Shader => {
                            manager.delete_pack(PackKind::ShaderPack, &file_name)?
                        }
                    };
                }
                Ok::<_, launcher_core::Error>(())
            })()
            .map(|()| {
                if enabled.is_some() {
                    "Entrée mise à jour".to_string()
                } else {
                    "Entrée supprimée".to_string()
                }
            })
            .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::ModAction(result));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Charge le compte Microsoft enregistré.
    pub fn load_account(&self, root: PathBuf) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            match microsoft::load_account(&root) {
                Ok(Some((account, location))) => {
                    let _ = tx.send(UiMessage::AccountLoaded(
                        Some(Box::new(account)),
                        Some(location),
                    ));
                }
                Ok(None) => {
                    let _ = tx.send(UiMessage::AccountLoaded(None, None));
                }
                Err(e) => {
                    let _ = tx.send(UiMessage::MsError(e.to_string()));
                }
            }
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Déconnecte le compte Microsoft.
    pub fn logout_account(&self, root: PathBuf) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn_blocking(move || {
            let result = microsoft::delete_account(&root);
            match result {
                Ok(()) => {
                    let _ = tx.send(UiMessage::AccountLoaded(None, None));
                }
                Err(e) => {
                    let _ = tx.send(UiMessage::MsError(e.to_string()));
                }
            }
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Interroge le manifeste et remonte la version disponible, s'il y en a une.
    pub fn check_update(&self, current_version: String, manifest_url: String) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let result = update::check_for_update(&current_version, &manifest_url)
                .await
                .map(|option| option.map(Box::new))
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::UpdateChecked(result));
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Télécharge et applique une mise à jour dans `dest`.
    pub fn apply_update(&self, info: UpdateInfo, dest: PathBuf) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.runtime.spawn(async move {
            let reporter = Arc::new(UpdateReporter::new(tx.clone(), ctx.clone()));
            let result = update::apply_update_with_progress(&info, &dest, reporter)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::UpdateApplied(result));
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
    }

    /// Démarre la connexion Microsoft (device code + chaîne complète).
    pub fn ms_start(&mut self, client_id: String, root: PathBuf) {
        self.ms_cancel();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let task = self.runtime.spawn(async move {
            let send = |message: UiMessage| {
                let _ = tx.send(message);
                if let Some(ctx) = &ctx {
                    ctx.request_repaint();
                }
            };
            let auth = match MicrosoftAuth::new(&client_id) {
                Ok(auth) => auth,
                Err(e) => {
                    send(UiMessage::MsDeviceCode(Err(e.to_string())));
                    return;
                }
            };
            let code = match auth.request_device_code().await {
                Ok(code) => code,
                Err(e) => {
                    send(UiMessage::MsDeviceCode(Err(e.to_string())));
                    return;
                }
            };
            send(UiMessage::MsDeviceCode(Ok(DeviceCodeView {
                user_code: code.user_code.clone(),
                verification_uri: code.verification_uri.clone(),
                verification_uri_complete: code.verification_uri_complete.clone(),
                message: code.message.clone(),
            })));
            let account = match auth.complete_login(&code).await {
                Ok(account) => account,
                Err(e) => {
                    send(UiMessage::MsError(e.to_string()));
                    return;
                }
            };
            // Stockage du refresh token : bloquant (DBus/secret service).
            let account_for_storage = account.clone();
            let stored = tokio::task::spawn_blocking(move || {
                microsoft::save_account(&root, &account_for_storage)
            })
            .await;
            match stored {
                Ok(Ok((location, warning))) => {
                    send(UiMessage::MsStorage(location, warning));
                    send(UiMessage::MsSignedIn(Box::new(account)));
                }
                Ok(Err(e)) => {
                    send(UiMessage::MsError(format!(
                        "connexion réussie mais enregistrement impossible : {e}"
                    )));
                    send(UiMessage::MsSignedIn(Box::new(account)));
                }
                Err(e) => {
                    send(UiMessage::MsError(format!(
                        "tâche de stockage interrompue : {e}"
                    )));
                    send(UiMessage::MsSignedIn(Box::new(account)));
                }
            }
        });
        self.ms_task = Some(task);
    }

    /// Annule la connexion Microsoft en cours.
    pub fn ms_cancel(&mut self) {
        if let Some(task) = self.ms_task.take() {
            task.abort();
        }
    }

    /// Lance le jeu : installation si besoin, JRE, natives, session.
    pub fn launch(
        &mut self,
        paths: LauncherPaths,
        instance: Instance,
        settings: LauncherSettings,
        account: Option<MicrosoftAccount>,
    ) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let handle = self.runtime.handle().clone();
        if let Ok(mut slot) = self.game_slot.lock() {
            *slot = None;
        }
        let slot = Arc::clone(&self.game_slot);
        self.runtime.spawn(async move {
            if let Err(e) = launch_flow(
                &tx, &ctx, &handle, &paths, &instance, &settings, account, slot,
            )
            .await
            {
                let _ = tx.send(UiMessage::LaunchFailed(e.to_string()));
                if let Some(ctx) = &ctx {
                    ctx.request_repaint();
                }
            }
        });
    }
}

/// Crée une instance et installe le loader demandé.
async fn create_instance_flow(
    paths: &LauncherPaths,
    manager: &InstanceManager,
    request: NewInstance,
    loader: Option<(LoaderKind, String)>,
    tx: &Sender<UiMessage>,
    ctx: &Option<egui::Context>,
) -> Result<Instance, String> {
    let mut instance = manager.create(request).map_err(|e| e.to_string())?;
    let Some((kind, requested)) = loader else {
        return Ok(instance);
    };
    let progress = Arc::new(UiProgress::new(tx.clone(), ctx.clone()));
    let result =
        install_loader_into(paths, &mut instance, kind, &requested, progress, tx, ctx).await;
    if let Err(error) = &result {
        let _ = manager.delete(&instance.effective_id());
        return Err(error.clone());
    }
    result?;
    Ok(instance)
}

/// Installe un loader dans une instance existante et persiste son champ.
async fn install_instance_loader_flow(
    paths: &LauncherPaths,
    id: &str,
    kind: LoaderKind,
    requested: &str,
    tx: &Sender<UiMessage>,
    ctx: &Option<egui::Context>,
) -> Result<Instance, String> {
    let manager = InstanceManager::new(paths.clone());
    let mut instance = manager.load(id).map_err(|e| e.to_string())?;
    let progress = Arc::new(UiProgress::new(tx.clone(), ctx.clone()));
    install_loader_into(paths, &mut instance, kind, requested, progress, tx, ctx).await?;
    manager
        .update(id, |current| current.loader = instance.loader.clone())
        .map_err(|e| e.to_string())
}

/// Cœur commun de l'installation d'un loader (création et édition).
async fn install_loader_into(
    paths: &LauncherPaths,
    instance: &mut Instance,
    kind: LoaderKind,
    requested: &str,
    progress: Arc<UiProgress>,
    tx: &Sender<UiMessage>,
    ctx: &Option<egui::Context>,
) -> Result<LoaderInstallReport, String> {
    let send = |message: UiMessage| {
        let _ = tx.send(message);
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    };
    send(UiMessage::Stage(Stage::Loader));
    let downloader = Downloader::new(16, progress.clone()).map_err(|e| e.to_string())?;
    let requested = requested.trim();
    let requested = if requested.is_empty() {
        None
    } else {
        Some(requested)
    };
    let mc_version = instance.effective_version();
    let resolved = loader::resolve_loader_version(&downloader, &mc_version, kind, requested)
        .await
        .map_err(|e| e.to_string())?;
    let profile = loader::loader_profile_id(&mc_version, kind, &resolved.version);
    progress.message(&format!(
        "installation de {} {}…",
        kind.display_name(),
        resolved.version
    ));
    let report = loader::install_loader(
        paths,
        &profile,
        &mc_version,
        kind,
        Some(&resolved.version),
        progress,
    )
    .await
    .map_err(|e| e.to_string())?;
    instance.loader = format!("{} {}", kind.as_str(), report.loader_version);
    Ok(report)
}

/// Recherche Modrinth ou CurseForge selon la source.
async fn search_mods_flow(
    game_version: String,
    source: ModsSource,
    kind: ModsKind,
    query: String,
    loader: Option<Loader>,
    api_key: String,
) -> Result<Vec<ModSearchItem>, String> {
    let loader = if kind == ModsKind::Mod { loader } else { None };
    match source {
        ModsSource::Modrinth => {
            let client = ModrinthClient::new().map_err(|e| e.to_string())?;
            let query = ModrinthSearchQuery {
                query,
                game_version: Some(game_version),
                loader,
                project_kind: kind.project_kind(),
                limit: 30,
                offset: 0,
            };
            let results = client.search(&query).await.map_err(|e| e.to_string())?;
            Ok(results
                .hits
                .into_iter()
                .map(|hit| ModSearchItem {
                    id: hit.project_id,
                    slug: hit.slug,
                    title: hit.title,
                    description: hit.description,
                    downloads: hit.downloads,
                    versions: hit.versions,
                    loaders: hit.loaders,
                    source,
                })
                .collect())
        }
        ModsSource::CurseForge => {
            let client = curseforge_client(&api_key)?;
            let query = CurseSearchQuery {
                search: query,
                game_version: Some(game_version),
                loader,
                class_id: curse_class_id(kind),
                index: 0,
                page_size: 30,
            };
            let results = client.search(&query).await.map_err(|e| e.to_string())?;
            Ok(results
                .data
                .into_iter()
                .map(|project| {
                    let mut versions: Vec<String> = project
                        .latest_files
                        .iter()
                        .flat_map(|file| file.game_versions.clone())
                        .collect();
                    versions.sort();
                    versions.dedup();
                    let mut loaders: Vec<String> = versions
                        .iter()
                        .filter_map(|value| Loader::parse(value).map(|l| l.as_str().to_string()))
                        .collect();
                    loaders.sort();
                    loaders.dedup();
                    ModSearchItem {
                        id: project.id.to_string(),
                        slug: project.slug,
                        title: project.name,
                        description: project.summary,
                        downloads: project.download_count,
                        versions,
                        loaders,
                        source,
                    }
                })
                .collect())
        }
    }
}

/// Liste les versions compatibles d'un projet.
async fn mod_versions_flow(
    project_id: &str,
    game_version: String,
    source: ModsSource,
    kind: ModsKind,
    loader: Option<Loader>,
    api_key: String,
) -> Result<Vec<ModVersionItem>, String> {
    match source {
        ModsSource::Modrinth => {
            let client = ModrinthClient::new().map_err(|e| e.to_string())?;
            let mut filter = ModrinthVersionFilter::default();
            filter.game_versions = vec![game_version];
            if let Some(loader) = loader {
                filter.loaders = vec![loader];
            }
            let versions = client
                .versions(project_id, &filter)
                .await
                .map_err(|e| e.to_string())?;
            Ok(versions
                .into_iter()
                .map(|version| {
                    let channel = version.channel().as_str().to_string();
                    ModVersionItem {
                        id: version.id,
                        name: version.name,
                        version_number: version.version_number,
                        channel,
                        date: version.date_published,
                    }
                })
                .collect())
        }
        ModsSource::CurseForge => {
            let loader = if kind == ModsKind::Mod { loader } else { None };
            let client = curseforge_client(&api_key)?;
            let mod_id: u64 = project_id
                .parse()
                .map_err(|_| format!("identifiant CurseForge invalide « {project_id} »"))?;
            let filter = CurseVersionFilter {
                game_version: Some(game_version),
                loader,
                channel: None,
            };
            let files = client
                .versions(mod_id, &filter)
                .await
                .map_err(|e| e.to_string())?;
            let _ = kind;
            Ok(files
                .into_iter()
                .map(|file| ModVersionItem {
                    id: file.id.to_string(),
                    name: file.display_name.clone(),
                    version_number: file.file_name.clone(),
                    channel: file.channel().as_str().to_string(),
                    date: file.file_date,
                })
                .collect())
        }
    }
}

/// Installe un mod ou un pack depuis la source choisie.
#[allow(clippy::too_many_arguments)]
async fn install_mod_flow(
    game_dir: PathBuf,
    game_version: String,
    source: ModsSource,
    kind: ModsKind,
    project_id: &str,
    version_id: Option<&str>,
    loader: Option<Loader>,
    api_key: String,
) -> Result<String, String> {
    let manager = ModsManager::new(&game_dir);
    let loader = if kind == ModsKind::Mod { loader } else { None };
    match source {
        ModsSource::Modrinth => {
            let client = ModrinthClient::new().map_err(|e| e.to_string())?;
            let options = ModInstallOptions {
                game_version: game_version.clone(),
                loader: loader.unwrap_or(Loader::Fabric),
                channel: ReleaseChannel::Release,
                install_optional_dependencies: false,
            };
            if let Some(pack_kind) = kind.pack_kind() {
                let version = match version_id {
                    Some(id) => client.version(id).await.map_err(|e| e.to_string())?,
                    None => {
                        let mut filter = ModrinthVersionFilter::default();
                        filter.game_versions = vec![game_version];
                        let versions = client
                            .versions(project_id, &filter)
                            .await
                            .map_err(|e| e.to_string())?;
                        client
                            .latest_version(&versions, ReleaseChannel::Release)
                            .ok_or_else(|| {
                                "aucune version compatible de ce pack pour cette instance"
                                    .to_string()
                            })?
                    }
                };
                let path = manager
                    .install_modrinth_pack(&client, &version, pack_kind)
                    .await
                    .map_err(|e| e.to_string())?;
                return Ok(format!("Pack installé : {}", path.display()));
            }
            let report = match version_id {
                Some(id) => {
                    let version = client.version(id).await.map_err(|e| e.to_string())?;
                    manager
                        .install_modrinth_version(&client, &version, &options)
                        .await
                }
                None => {
                    manager
                        .install_modrinth_project(&client, project_id, &options)
                        .await
                }
            }
            .map_err(|e| e.to_string())?;
            let mut text = format!("{} fichier(s) installé(s)", report.installed.len());
            if !report.warnings.is_empty() {
                text.push_str(&format!(" ; {}", report.warnings.join(" | ")));
            }
            Ok(text)
        }
        ModsSource::CurseForge => {
            let client = curseforge_client(&api_key)?;
            let mod_id: u64 = project_id
                .parse()
                .map_err(|_| format!("identifiant CurseForge invalide « {project_id} »"))?;
            let filter = CurseVersionFilter {
                game_version: Some(game_version),
                loader,
                channel: if version_id.is_some() {
                    None
                } else {
                    Some(ReleaseChannel::Release)
                },
            };
            let file = if let Some(version_id) = version_id {
                let files = client
                    .versions(mod_id, &filter)
                    .await
                    .map_err(|e| e.to_string())?;
                files
                    .into_iter()
                    .find(|file| file.id.to_string() == version_id)
                    .ok_or_else(|| "fichier CurseForge introuvable".to_string())?
            } else if let Some(pack_kind) = kind.pack_kind() {
                let project = client.project(mod_id).await.map_err(|e| e.to_string())?;
                let files = client
                    .versions(project.id, &filter)
                    .await
                    .map_err(|e| e.to_string())?;
                let file = client
                    .latest_file(&files, ReleaseChannel::Release)
                    .ok_or_else(|| "aucun fichier CurseForge compatible".to_string())?;
                let path = manager
                    .install_curseforge_pack(&client, &file, pack_kind)
                    .await
                    .map_err(|e| e.to_string())?;
                return Ok(format!("Pack installé : {}", path.display()));
            } else {
                let project = client.project(mod_id).await.map_err(|e| e.to_string())?;
                let installed = manager
                    .install_curseforge_latest(&client, &project, &filter)
                    .await
                    .map_err(|e| e.to_string())?;
                return Ok(format!("Mod installé : {}", installed.file_name));
            };
            if let Some(pack_kind) = kind.pack_kind() {
                let path = manager
                    .install_curseforge_pack(&client, &file, pack_kind)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(format!("Pack installé : {}", path.display()))
            } else {
                let installed = manager
                    .install_curseforge_file(&client, None, &file)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(format!("Mod installé : {}", installed.file_name))
            }
        }
    }
}

/// Construit un client CurseForge depuis les réglages ou l'environnement.
fn curseforge_client(api_key: &str) -> Result<CurseForgeClient, String> {
    let result = if api_key.trim().is_empty() {
        CurseForgeClient::from_env()
    } else {
        CurseForgeClient::new(api_key)
    };
    result.map_err(|e| e.to_string())
}

/// Identifiant de classe CurseForge pour un type de projet.
fn curse_class_id(kind: ModsKind) -> u32 {
    match kind {
        ModsKind::Mod => launcher_core::mods::curseforge::CURSEFORGE_MODS_CLASS_ID,
        ModsKind::ResourcePack => 12,
        ModsKind::Shader => 6552,
    }
}

/// Racine des sauvegardes ZIP de mondes d'une instance.
///
/// Choix MCRS : `<racine données launcher>/backups/worlds/<id_instance>`.
/// Les archives sont ainsi hors du dossier de jeu de l'instance, donc non
/// incluses dans les exports/imports d'instance et non supprimées avec elle.
pub fn world_backup_root(paths: &LauncherPaths, instance_id: &str) -> PathBuf {
    paths
        .root()
        .join("backups")
        .join("worlds")
        .join(instance_id)
}

/// Lit `game_dir/options.txt` et construit l'instantané éditable.
fn load_game_options_from(game_dir: &Path) -> Result<GameOptionsSnapshot, String> {
    let path = game_dir.join("options.txt");
    let exists = path.is_file();
    let options = GameOptions::load(&path).map_err(|error| error.to_string())?;
    Ok(game_options_snapshot(path, exists, &options))
}

/// Relit le fichier existant, applique le formulaire puis l'enregistre
/// atomiquement. Retourne un message lisible pour l'interface.
fn save_game_options_to(game_dir: &Path, form: &GameOptionsForm) -> Result<String, String> {
    let path = game_dir.join("options.txt");
    let mut options = GameOptions::load(&path).map_err(|error| error.to_string())?;
    form.apply_to(&mut options).map_err(|key| match key {
        "game_options_err_language" => {
            "langue invalide (code non vide, sans espace ni « : »)".to_string()
        }
        other => other.to_string(),
    })?;
    options.save(&path).map_err(|error| error.to_string())?;
    Ok("Options du jeu enregistrées.".to_string())
}

/// Convertit les options du cœur en instantané pour l'interface.
fn game_options_snapshot(
    path: PathBuf,
    exists: bool,
    options: &GameOptions,
) -> GameOptionsSnapshot {
    GameOptionsSnapshot {
        path,
        exists,
        language: options.language().to_string(),
        render_distance: options.render_distance(),
        simulation_distance: options.simulation_distance(),
        graphics_mode: options.graphics_mode(),
        fullscreen: options.fullscreen(),
        max_fps: options.max_fps(),
        fov: options.fov(),
        gui_scale: options.gui_scale(),
        pause_on_lost_focus: options.pause_on_lost_focus(),
        auto_jump: options.auto_jump(),
        chat_visibility: options.chat_visibility(),
        resource_packs: options.resource_packs(),
        incompatible_resource_packs: options.incompatible_resource_packs(),
        option_count: options.len(),
        raw_lines: options.raw_lines().count(),
    }
}

/// Construit un instantané de contenu sans bloquer ni paniquer.
fn scan_content_snapshot(
    instance_id: &str,
    game_dir: &Path,
    backup_root: &Path,
) -> ContentSnapshot {
    let mut snapshot = ContentSnapshot {
        instance_id: instance_id.to_string(),
        ..Default::default()
    };
    match launcher_core::content::scan_worlds(game_dir) {
        Ok(worlds) => {
            for world in worlds {
                let (backups, backups_error) =
                    match launcher_core::content::list_world_backups(backup_root, &world.name) {
                        Ok(list) => (
                            list.into_iter()
                                .map(|backup| ContentBackup {
                                    world: backup.world,
                                    file_name: backup
                                        .path
                                        .file_name()
                                        .map(|name| name.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| backup.path.display().to_string()),
                                    path: backup.path,
                                    size_bytes: backup.size_bytes,
                                    modified: backup.modified,
                                })
                                .collect(),
                            None,
                        ),
                        Err(error) => (Vec::new(), Some(error.to_string())),
                    };
                snapshot.worlds.push(ContentWorld {
                    name: world.name,
                    size_bytes: world.size_bytes,
                    modified: world.modified,
                    icon_path: world.icon_path,
                    backups,
                    backups_error,
                });
            }
        }
        Err(error) => snapshot.worlds_error = Some(error.to_string()),
    }
    match launcher_core::content::scan_screenshots(game_dir) {
        Ok(screenshots) => {
            snapshot.screenshots = screenshots
                .into_iter()
                .map(|shot| ContentScreenshot {
                    name: shot.name,
                    path: shot.path,
                    size_bytes: shot.size_bytes,
                    modified: shot.modified,
                })
                .collect();
        }
        Err(error) => snapshot.screenshots_error = Some(error.to_string()),
    }
    match launcher_core::servers::read_servers(&game_dir.join("servers.dat")) {
        Ok(servers) => {
            snapshot.servers = servers
                .servers()
                .iter()
                .enumerate()
                .map(|(index, server)| ContentServer {
                    index,
                    name: server.name.clone(),
                    ip: server.ip.clone(),
                })
                .collect();
        }
        Err(error) => snapshot.servers_error = Some(error.to_string()),
    }
    snapshot
}

/// Scanne mods et packs locaux d'un dossier de jeu.
fn scan_local_snapshot(game_dir: &std::path::Path) -> launcher_core::Result<LocalModsSnapshot> {
    let manager = ModsManager::new(game_dir);
    let mods = manager
        .scan_mods()?
        .into_iter()
        .map(|item| {
            let name = item.display_name().to_string();
            let id = item.id().map(str::to_string);
            let version = item.metadata.version.clone();
            LocalModView {
                file_name: item.file_name,
                name,
                id,
                version,
                enabled: item.enabled,
            }
        })
        .collect();
    let packs = |items: Vec<launcher_core::mods::LocalPack>| {
        items
            .into_iter()
            .map(|pack| LocalPackView {
                name: pack.name,
                enabled: pack.enabled,
            })
            .collect::<Vec<_>>()
    };
    Ok(LocalModsSnapshot {
        mods,
        resourcepacks: packs(manager.scan_resourcepacks()?),
        shaderpacks: packs(manager.scan_shaderpacks()?),
    })
}

/// Identifiant de version à résoudre pour lancer une instance.
fn instance_version_id(instance: &Instance) -> (String, Option<(LoaderKind, String)>) {
    match loader::parse_instance_loader(&instance.loader) {
        Some((kind, version)) => (
            loader::loader_profile_id(&instance.effective_version(), kind, &version),
            Some((kind, version)),
        ),
        None => (instance.effective_version(), None),
    }
}

/// Convertit une résolution Java du cœur en vue d'interface.
fn java_view(resolution: &JavaResolution) -> JavaView {
    JavaView {
        path: resolution.path.to_string_lossy().to_string(),
        major: resolution.major,
        source: resolution.source.label().to_string(),
        warnings: resolution.warnings.clone(),
    }
}

/// Déroulé complet d'un lancement (exécuté dans le runtime tokio).
#[allow(clippy::too_many_arguments)]
async fn launch_flow(
    tx: &Sender<UiMessage>,
    ctx: &Option<egui::Context>,
    handle: &tokio::runtime::Handle,
    paths: &LauncherPaths,
    instance: &Instance,
    settings: &LauncherSettings,
    account: Option<MicrosoftAccount>,
    game_slot: Arc<Mutex<Option<GameControl>>>,
) -> Result<(), Error> {
    let send = |message: UiMessage| {
        let _ = tx.send(message);
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    };

    let progress = Arc::new(UiProgress::new(tx.clone(), ctx.clone()));
    let downloader = Downloader::new(16, progress.clone())?;

    let (version_id, loader_info) = instance_version_id(instance);
    let base_version = instance.effective_version();

    // 0. Loader : installe le profil manquant (import Prism, instance éditée).
    if let Some((kind, loader_version)) = &loader_info {
        let installed = loader::verify_loader(paths, &version_id)
            .map(|verification| verification.is_complete())
            .unwrap_or(false);
        if !installed {
            send(UiMessage::Stage(Stage::Loader));
            // Le Java d'instance (souvent un JRE Prism) sert aussi aux
            // installateurs Forge/NeoForge ; les réglages/PATH restent en repli.
            let mut loader_options = LoaderInstallOptions::default();
            if let Some(path) = instance.java_path.as_deref() {
                if let Some(java) = launcher_core::prism_java::DetectedJava::resolve_from_path(
                    path,
                    launcher_core::prism_java::PrismJavaSource::PrismOverride,
                ) {
                    loader_options.java = Some(java.path);
                }
            }
            loader::install_loader_with_options(
                paths,
                &version_id,
                &base_version,
                *kind,
                Some(loader_version),
                &loader_options,
                progress.clone(),
            )
            .await?;
        }
    }

    // 1. Manifeste et JSON de version.
    send(UiMessage::Stage(Stage::Manifest));
    let manifest = ensure_manifest(paths, &downloader, false).await?;
    send(UiMessage::Stage(Stage::Version));
    let mut version = resolve_version(paths, &downloader, &manifest, &version_id, false).await?;
    if loader_info.is_some() && version.inherits_from.is_none() {
        // La fusion `inheritsFrom` efface le champ : on restaure l'id de base
        // pour que le classpath prenne le client.jar de la version de base.
        version.inherits_from = Some(base_version.clone());
    }

    // 2. Installation idempotente (libs, client.jar, assets) de la version de
    // base : le profil loader hérite ses bibliothèques et son client.jar.
    send(UiMessage::Stage(Stage::Install));
    let options = InstallOptions {
        verify: false,
        concurrency: 16,
        progress: progress.clone(),
    };
    match install_version(paths, &downloader, &base_version, &options).await {
        Ok(report) => send(UiMessage::InstallDone(Ok(report))),
        Err(e) => {
            send(UiMessage::InstallDone(Err(e.to_string())));
            return Err(e);
        }
    }

    // 3. JRE : chemin de l'instance (JRE Prism), chemin forcé des réglages,
    // JRE local ou téléchargement Mojang, sinon PATH.
    send(UiMessage::Stage(Stage::Java));
    let resolution = ensure_java_with_instance(
        paths,
        &downloader,
        &version,
        settings,
        instance.java_path.as_deref(),
        progress.as_ref(),
    )
    .await?;
    send(UiMessage::JavaReady(Ok(java_view(&resolution))));

    // 4. Natives et dossier de jeu.
    send(UiMessage::Stage(Stage::Natives));
    let env = OsEnv::current();
    prepare_natives_for(paths, instance, &version, &env)?;
    instance.ensure_game_dirs(paths)?;
    let _ = InstanceManager::new(paths.clone()).touch(&instance.effective_id());

    // 5. Identité : rafraîchit le jeton Microsoft si nécessaire.
    send(UiMessage::Stage(Stage::Launch));
    let account = match account {
        Some(account) if settings.microsoft_enabled() => {
            let auth = MicrosoftAuth::new(settings.microsoft_client_id.trim())?;
            match auth.refresh_account(&account).await {
                Ok(refreshed) => Some(refreshed),
                Err(e) if account.mc_access_token.is_some() => {
                    send(UiMessage::Game(GameEvent::Line(format!(
                        "[launcher] rafraîchissement du compte impossible ({e}) : \
                         jeton existant réutilisé"
                    ))));
                    Some(account)
                }
                Err(e) => return Err(e),
            }
        }
        _ => None,
    };
    let auth = match &account {
        Some(account) => Some(SessionAuth::microsoft(
            account,
            settings.microsoft_client_id.trim(),
        )?),
        None => None,
    };
    let features = Features {
        has_custom_resolution: instance.width > 0 && instance.height > 0,
        ..Features::default()
    };
    let plan = build_launch_plan(
        paths,
        instance,
        &version,
        &env,
        &features,
        &resolution.path,
        auth.as_ref(),
    )?;
    for warning in &plan.warnings {
        send(UiMessage::Game(GameEvent::Line(format!(
            "[launcher] avertissement : {warning}"
        ))));
    }
    let (control, mut events) = spawn_game(handle, plan, 8192);
    // Le PID est renseigné juste après le spawn du processus.
    for _ in 0..100 {
        if control.pid() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    send(UiMessage::GameStarted(control.pid()));
    if let Ok(mut slot) = game_slot.lock() {
        *slot = Some(control);
    }

    // 6. Relais des lignes jusqu'à la fin de la session.
    loop {
        match events.recv().await {
            Ok(event) => {
                let terminal = matches!(event, GameEvent::Exited(_) | GameEvent::Error(_));
                send(UiMessage::Game(event));
                if terminal {
                    break;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
    if let Ok(mut slot) = game_slot.lock() {
        *slot = None;
    }
    Ok(())
}
