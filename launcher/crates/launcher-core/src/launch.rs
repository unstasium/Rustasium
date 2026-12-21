//! Construction de la ligne de commande et exécution du jeu.
//!
//! **Lancement Java désactivé** : le launcher (interface et CLI) lance
//! exclusivement le moteur Rust `minecraft_rs` via [`crate::engine`]. Ce
//! module conserve le flux Java historique (`build_launch_plan`, `spawn_game`,
//! `run_game`, JRE, manifeste Mojang) pour compatibilité et tests, mais il
//! n'est plus appelé par `launcher run` ni par le bouton « Lancer ».
//!
//! La substitution des variables `${…}` reproduit exactement celle du
//! launcher officiel. Le mode hors ligne utilise `user_type=legacy`, un
//! jeton `"0"` et un UUID v3 dérivé du pseudo.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::auth::microsoft::{self, MicrosoftAccount, MicrosoftAuth};
use crate::auth::offline_uuid_compact;
use crate::download::{Downloader, Progress};
use crate::error::{Error, Result};
use crate::install::{
    ensure_manifest, install_version, prepare_natives_for, resolve_version, InstallOptions,
    InstallReport,
};
use crate::instance::Instance;
use crate::instances::InstanceManager;
use crate::jre::{ensure_java_with_instance, JavaResolution};
use crate::loader::{self, LoaderInstallOptions, LoaderInstallReport};
use crate::meta::rules::{rules_allow, Features, OsEnv};
use crate::meta::{Argument, VersionJson};
use crate::paths::LauncherPaths;
use crate::settings::LauncherSettings;

/// Nom du launcher transmis au jeu.
pub const LAUNCHER_NAME: &str = "mcrs-launcher";

/// Identité utilisée pour construire la ligne de commande.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionAuth {
    /// Pseudo du joueur.
    pub username: String,
    /// UUID sans tirets.
    pub uuid: String,
    /// Jeton d'accès (`"0"` hors ligne).
    pub access_token: String,
    /// `msa` ou `legacy`.
    pub user_type: String,
    /// XUID Xbox Live, si connu.
    pub xuid: Option<String>,
    /// Client ID OAuth, si connecté en Microsoft.
    pub client_id: Option<String>,
}

impl SessionAuth {
    /// Identité hors ligne dérivée du pseudo de l'instance.
    pub fn offline(instance: &Instance) -> Self {
        Self {
            username: instance.offline_username.clone(),
            uuid: offline_uuid_compact(&instance.offline_username),
            access_token: "0".into(),
            user_type: "legacy".into(),
            xuid: None,
            client_id: None,
        }
    }

    /// Identité Microsoft à partir d'un compte fraîchement rafraîchi.
    pub fn microsoft(account: &MicrosoftAccount, client_id: &str) -> Result<Self> {
        let access_token = account.mc_access_token.clone().ok_or_else(|| {
            Error::msg("jeton Minecraft absent : reconnectez le compte Microsoft")
        })?;
        Ok(Self {
            username: account.name.clone(),
            uuid: account.uuid.clone(),
            access_token,
            user_type: "msa".into(),
            xuid: account.xuid.clone(),
            client_id: Some(client_id.to_string()),
        })
    }
}

/// Plan de lancement prêt à exécuter.
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    /// Exécutable Java.
    pub java: PathBuf,
    /// Arguments (sans l'exécutable).
    pub args: Vec<String>,
    /// Entrées du classpath (bibliothèques + client.jar).
    pub classpath: Vec<PathBuf>,
    /// Répertoire de travail.
    pub cwd: PathBuf,
    /// Journal `game/logs/latest.log`.
    pub log_path: PathBuf,
    /// Version lancée.
    pub version_id: String,
    /// Pseudo utilisé.
    pub username: String,
    /// Avertissements (variables inconnues…).
    pub warnings: Vec<String>,
}

impl LaunchPlan {
    /// Représentation shell approximative (pour les logs).
    pub fn command_line(&self) -> String {
        let mut parts = vec![quote(&self.java.to_string_lossy())];
        parts.extend(self.args.iter().map(|a| quote(a)));
        parts.join(" ")
    }
}

/// Échappe un argument pour l'affichage.
fn quote(arg: &str) -> String {
    if arg.is_empty() {
        "\"\"".to_string()
    } else if arg.chars().any(|c| c.is_whitespace() || c == '"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

/// Substitue toutes les occurrences de `${clé}`.
///
/// Renvoie le texte substitué et la liste des clés inconnues rencontrées.
pub fn substitute(input: &str, vars: &HashMap<String, String>) -> (String, Vec<String>) {
    let mut out = String::with_capacity(input.len());
    let mut unknown = Vec::new();
    let mut rest = input;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('}') {
            let key = &after[..end];
            match vars.get(key) {
                Some(value) => out.push_str(value),
                None => {
                    out.push_str(&rest[start..start + 2 + end + 1]);
                    if !unknown.iter().any(|k| k == key) {
                        unknown.push(key.to_string());
                    }
                }
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    (out, unknown)
}

/// Résout la liste des arguments structurés d'un JSON (règles + features).
fn resolve_arguments(
    args: &[Argument],
    env: &OsEnv,
    features: &HashMap<String, bool>,
) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Argument::Plain(s) => out.push(s.clone()),
            Argument::Conditional { rules, value } => {
                if rules_allow(Some(rules), env, features) {
                    out.extend(value.as_slice().iter().map(|s| s.to_string()));
                }
            }
        }
    }
    out
}

/// Chemin du classpath d'une bibliothèque (artefact principal).
fn library_classpath_entry(paths: &LauncherPaths, lib: &crate::meta::Library) -> Option<PathBuf> {
    if let Some(artifact) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
        if let Some(path) = artifact.path.clone() {
            return Some(paths.libraries_dir().join(path));
        }
    }
    if lib.url.is_some() {
        if let Some(path) = crate::install::maven_path(&lib.name) {
            return Some(paths.libraries_dir().join(path));
        }
    }
    None
}

/// Construit le plan de lancement complet.
///
/// `version` doit être un JSON **résolu** (chaîne `inheritsFrom` fusionnée).
/// `java` est l'exécutable Java retenu par la résolution JRE ; `auth` porte
/// l'identité (compte Microsoft) ou `None` pour le mode hors ligne.
pub fn build_launch_plan(
    paths: &LauncherPaths,
    instance: &Instance,
    version: &VersionJson,
    env: &OsEnv,
    features: &Features,
    java: &Path,
    auth: Option<&SessionAuth>,
) -> Result<LaunchPlan> {
    let version_id = version
        .id
        .clone()
        .unwrap_or_else(|| crate::SUPPORTED_VERSION.to_string());
    let main_class = version
        .main_class
        .clone()
        .ok_or_else(|| Error::MissingField {
            version: version_id.clone(),
            field: "mainClass",
        })?;
    let features_map = features.to_map();

    // --- Classpath : bibliothèques applicables puis client.jar ---
    let mut classpath: Vec<PathBuf> = Vec::new();
    for lib in &version.libraries {
        if !rules_allow(lib.rules.as_deref(), env, &features_map) {
            continue;
        }
        if let Some(path) = library_classpath_entry(paths, lib) {
            if !classpath.contains(&path) {
                classpath.push(path);
            }
        }
    }
    let client_version_id = version
        .inherits_from
        .clone()
        .unwrap_or_else(|| version_id.clone());
    let client = paths.client_jar(&client_version_id);
    classpath.push(client);
    let separator = if cfg!(windows) { ";" } else { ":" };
    let classpath_str = classpath
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(separator);
    // --- Variables de substitution ---
    let game_dir = instance.game_dir(paths);
    let assets_root = paths.assets_dir();
    let natives_dir = instance.natives_dir(paths);
    let width = instance.width.to_string();
    let height = instance.height.to_string();
    let assets_index = version.assets.clone().unwrap_or_else(|| "legacy".into());
    let version_type = version
        .version_type
        .clone()
        .unwrap_or_else(|| "release".into());

    let mut vars: HashMap<String, String> = HashMap::new();
    // Identité : compte Microsoft si fourni, sinon mode hors ligne.
    let offline_auth = SessionAuth::offline(instance);
    let auth = auth.unwrap_or(&offline_auth);
    vars.insert("auth_player_name".into(), auth.username.clone());
    vars.insert("version_name".into(), version_id.clone());
    vars.insert("game_directory".into(), game_dir.to_string_lossy().into());
    vars.insert("assets_root".into(), assets_root.to_string_lossy().into());
    vars.insert("game_assets".into(), assets_root.to_string_lossy().into());
    vars.insert("assets_index_name".into(), assets_index);
    vars.insert("auth_uuid".into(), auth.uuid.clone());
    vars.insert("auth_access_token".into(), auth.access_token.clone());
    vars.insert(
        "auth_session".into(),
        if auth.user_type == "msa" {
            auth.access_token.clone()
        } else {
            "0".into()
        },
    );
    vars.insert("user_type".into(), auth.user_type.clone());
    vars.insert("version_type".into(), version_type);
    vars.insert(
        "natives_directory".into(),
        natives_dir.to_string_lossy().into(),
    );
    vars.insert("launcher_name".into(), LAUNCHER_NAME.into());
    vars.insert("launcher_version".into(), env!("CARGO_PKG_VERSION").into());
    vars.insert("classpath".into(), classpath_str);
    vars.insert("resolution_width".into(), width);
    vars.insert("resolution_height".into(), height);
    // Variables attendues par les versions modernes.
    vars.insert(
        "clientid".into(),
        auth.client_id.clone().unwrap_or_default(),
    );
    vars.insert("auth_xuid".into(), auth.xuid.clone().unwrap_or_default());
    vars.insert("user_properties".into(), "{}".into());
    vars.insert("quickPlayPath".into(), String::new());
    vars.insert("quickPlaySingleplayer".into(), String::new());
    vars.insert("quickPlayMultiplayer".into(), String::new());
    vars.insert("quickPlayRealms".into(), String::new());

    // --- Arguments JVM ---
    let mut args: Vec<String> = Vec::new();
    // Mémoire : maximum demandé, minimum raisonnable (512 Mo plafond).
    let min_memory = instance.memory_mb.min(512);
    args.push(format!("-Xmx{}M", instance.memory_mb));
    args.push(format!("-Xms{min_memory}M"));

    let mut warnings = Vec::new();
    if let Some(arguments) = &version.arguments {
        for raw in resolve_arguments(&arguments.jvm, env, &features_map) {
            let (value, unknown) = substitute(&raw, &vars);
            warnings.extend(unknown);
            args.push(value);
        }
    }
    // Arguments JVM supplémentaires de l'instance (non substitués : ce sont
    // des valeurs littérales de l'utilisateur).
    args.extend(instance.jvm_args.iter().cloned());

    args.push(main_class);

    // --- Arguments de jeu ---
    if let Some(arguments) = &version.arguments {
        for raw in resolve_arguments(&arguments.game, env, &features_map) {
            let (value, unknown) = substitute(&raw, &vars);
            warnings.extend(unknown);
            args.push(value);
        }
    }
    args.extend(instance.game_args.iter().cloned());

    warnings.sort();
    warnings.dedup();
    if !warnings.is_empty() {
        warnings = warnings
            .into_iter()
            .map(|w| format!("variable inconnue laissée telle quelle : ${{{w}}}"))
            .collect();
    }

    Ok(LaunchPlan {
        java: java.to_path_buf(),
        args,
        classpath,
        cwd: game_dir,
        log_path: instance.log_path(paths),
        version_id,
        username: auth.username.clone(),
        warnings,
    })
}

/// Résultat de la préparation complète d'un lancement (jusqu'au plan prêt à
/// exécuter, sans spawner le jeu).
#[derive(Debug)]
pub struct PreparedLaunch {
    /// Plan de lancement prêt pour [`run_game`] / [`spawn_game`].
    pub plan: LaunchPlan,
    /// Identifiant effectif lancé (profil loader ou version de base).
    pub version_id: String,
    /// Version Minecraft de base installée (`1.20.1`, `1.21.1`…).
    pub base_version: String,
    /// Résolution Java retenue (instance > réglages > JRE local > PATH).
    pub java: JavaResolution,
    /// Installation du loader effectuée pendant la préparation, le cas
    /// échéant (`None` si Vanilla ou déjà installé/complet).
    pub loader_report: Option<LoaderInstallReport>,
    /// Bilan de l'installation idempotente de la version de base.
    pub install_report: InstallReport,
    /// Avertissements non liés au plan (réparation automatique…).
    pub warnings: Vec<String>,
}

/// Prépare un lancement d'instance en suivant le flux de l'interface :
/// vérification/installation du loader, manifeste et JSON de version du
/// profil (ou de la version de base), installation idempotente de la version
/// de base, natives, Java par instance/réglages/JRE local, puis construction
/// et contrôle du plan de lancement.
///
/// Aucun jeton n'est journalisé ; `auth` provient de [`resolve_session_auth`]
/// ou d'un appelant qui gère l'identité (`None` = mode hors ligne).
///
/// Si le plan échoue au contrôle [`check_launch_ready`], la version de base
/// est réinstallée et le plan reconstruit (avertissement dans
/// [`PreparedLaunch::warnings`]).
pub async fn prepare_instance_launch(
    paths: &LauncherPaths,
    instance: &Instance,
    settings: &LauncherSettings,
    downloader: &Downloader,
    progress: Arc<dyn Progress>,
    auth: Option<&SessionAuth>,
) -> Result<PreparedLaunch> {
    let target = loader::instance_launch_target(instance);
    let mut warnings = Vec::new();

    // 0. Loader : installe le profil manquant ou incomplet (comme l'UI).
    let mut loader_options = LoaderInstallOptions::default();
    if let Some(path) = instance.java_path.as_deref() {
        if let Some(java) = crate::prism_java::DetectedJava::resolve_from_path(
            path,
            crate::prism_java::PrismJavaSource::PrismOverride,
        ) {
            loader_options.java = Some(java.path);
        }
    }
    let loader_report = loader::ensure_instance_loader(
        paths,
        downloader,
        instance,
        &loader_options,
        progress.as_ref(),
    )
    .await?;

    // 1. Manifeste et JSON de version (profil loader ou version de base).
    let manifest = ensure_manifest(paths, downloader, false).await?;
    let mut version =
        resolve_version(paths, downloader, &manifest, &target.version_id, false).await?;
    if target.has_loader() && version.inherits_from.is_none() {
        // La fusion `inheritsFrom` efface le champ : on restaure l'id de la
        // version de base pour que `build_launch_plan` place son client.jar
        // dans le classpath (et non celui, absent, du profil loader).
        version.inherits_from = Some(target.base_version.clone());
    }

    // 2. Installation idempotente de la version de base : le profil loader
    // hérite de ses bibliothèques et de son client.jar.
    let install_options = InstallOptions {
        verify: false,
        concurrency: crate::download::DEFAULT_CONCURRENCY,
        progress: progress.clone(),
    };
    progress.message(&format!(
        "version de base {} : vérification…",
        target.base_version
    ));
    let mut install_report =
        install_version(paths, downloader, &target.base_version, &install_options).await?;

    // 3. Natives, dossier de jeu et marqueur d'utilisation.
    let env = OsEnv::current();
    prepare_natives_for(paths, instance, &version, &env)?;
    instance.ensure_game_dirs(paths)?;
    let _ = InstanceManager::new(paths.clone()).touch(&instance.effective_id());

    // 4. Java : chemin d'instance → réglages → JRE local → téléchargement → PATH.
    let java = ensure_java_with_instance(
        paths,
        downloader,
        &version,
        settings,
        instance.java_path.as_deref(),
        progress.as_ref(),
    )
    .await?;

    // 5. Plan de lancement et contrôle des fichiers du classpath.
    let features = Features {
        has_custom_resolution: instance.width > 0 && instance.height > 0,
        ..Features::default()
    };
    let mut plan = build_launch_plan(paths, instance, &version, &env, &features, &java.path, auth)?;
    if let Err(e) = check_launch_ready(&plan) {
        warnings.push(format!(
            "réparation automatique après contrôle du lancement : {e}"
        ));
        progress.message(&format!("réparation nécessaire : {e}"));
        let repaired =
            install_version(paths, downloader, &target.base_version, &install_options).await?;
        if repaired.files_downloaded > 0 {
            install_report = repaired;
        }
        plan = build_launch_plan(paths, instance, &version, &env, &features, &java.path, auth)?;
        check_launch_ready(&plan)?;
    }

    Ok(PreparedLaunch {
        plan,
        version_id: target.version_id,
        base_version: target.base_version,
        java,
        loader_report,
        install_report,
        warnings,
    })
}

/// Politique de sélection d'identité Microsoft, testable sans réseau.
///
/// Règles (alignées sur l'UI `launch_backend::launch_flow`) :
/// * `force_offline` ou Microsoft désactivé dans les réglages ou aucun compte
///   stocké ⇒ mode hors ligne silencieux ;
/// * rafraîchissement réussi ⇒ [`SessionAuth::microsoft`] ;
/// * rafraîchissement en échec mais jeton Minecraft en mémoire présent ⇒ le
///   jeton existant est réutilisé avec un avertissement ;
/// * rafraîchissement en échec sans jeton ⇒ repli hors ligne avec un
///   avertissement actionnable (relancer `launcher accounts login`).
///
/// Les avertissements ne contiennent jamais de jeton.
pub async fn resolve_microsoft_session<F, Fut>(
    stored: Option<MicrosoftAccount>,
    settings: &LauncherSettings,
    force_offline: bool,
    refresh: F,
) -> (Option<SessionAuth>, Vec<String>)
where
    F: FnOnce(MicrosoftAccount) -> Fut,
    Fut: std::future::Future<Output = Result<MicrosoftAccount>>,
{
    let mut warnings = Vec::new();
    if force_offline || !settings.microsoft_enabled() {
        return (None, warnings);
    }
    let client_id = settings.microsoft_client_id.trim().to_string();
    let Some(account) = stored else {
        return (None, warnings);
    };
    let candidate = match refresh(account.clone()).await {
        Ok(refreshed) => refreshed,
        Err(e) if account.mc_access_token.is_some() => {
            warnings.push(format!(
                "rafraîchissement du compte Microsoft impossible ({e}) : \
                 jeton Minecraft existant réutilisé"
            ));
            account
        }
        Err(e) => {
            warnings.push(format!(
                "rafraîchissement du compte Microsoft impossible ({e}) : \
                 lancement hors ligne (relancez `launcher accounts login`)"
            ));
            return (None, warnings);
        }
    };
    match SessionAuth::microsoft(&candidate, &client_id) {
        Ok(auth) => (Some(auth), warnings),
        Err(e) => {
            warnings.push(format!(
                "compte Microsoft inutilisable ({e}) : lancement hors ligne"
            ));
            (None, warnings)
        }
    }
}

/// Charge le compte Microsoft enregistré et produit l'identité de session.
///
/// Renvoie `(None, avertissements)` pour un lancement hors ligne (drapeau
/// `force_offline`, Microsoft désactivé dans les réglages, aucun compte, ou
/// compte inutilisable). Ne renvoie jamais les jetons dans les messages.
pub async fn resolve_session_auth(
    paths: &LauncherPaths,
    settings: &LauncherSettings,
    force_offline: bool,
) -> (Option<SessionAuth>, Vec<String>) {
    if force_offline || !settings.microsoft_enabled() {
        return (None, Vec::new());
    }
    let root = paths.root().to_path_buf();
    let loaded = tokio::task::spawn_blocking(move || microsoft::load_account(&root)).await;
    let account = match loaded {
        Ok(Ok(Some((account, _location)))) => Some(account),
        Ok(Ok(None)) => None,
        Ok(Err(e)) => {
            return (
                None,
                vec![format!(
                    "compte Microsoft illisible ({e}) : lancement hors ligne"
                )],
            )
        }
        Err(e) => {
            return (
                None,
                vec![format!(
                    "lecture du compte Microsoft interrompue ({e}) : lancement hors ligne"
                )],
            )
        }
    };
    let client_id = settings.microsoft_client_id.trim().to_string();
    resolve_microsoft_session(account, settings, false, move |account| {
        let client_id = client_id.clone();
        async move {
            let auth = MicrosoftAuth::new(client_id)?;
            auth.refresh_account(&account).await
        }
    })
    .await
}

/// Origine d'un processus enfant lancé par le launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProcessKind {
    /// Processus Java historique (désactivé pour le lancement du launcher).
    Java,
    /// Moteur Rust `minecraft_rs`.
    Engine,
}

/// Description complète d'un processus enfant à lancer.
#[derive(Debug, Clone)]
pub(crate) struct ProcessSpec {
    /// Exécutable à lancer.
    pub program: PathBuf,
    /// Arguments (sans l'exécutable).
    pub args: Vec<String>,
    /// Répertoire de travail.
    pub cwd: PathBuf,
    /// Fichier de journal (`latest.log`).
    pub log_path: PathBuf,
    /// Variables d'environnement ajoutées au processus.
    pub envs: Vec<(String, String)>,
    /// En-tête écrit au début du journal.
    pub header: String,
}

/// Pompe les lignes d'un flux enfant vers un canal (stdout ou stderr).
async fn pump_lines<R>(stream: R, tx: mpsc::Sender<String>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if tx.send(line).await.is_err() {
            break;
        }
    }
}

/// Arrête proprement un processus : SIGTERM, puis SIGKILL après 10 secondes.
async fn terminate_process(child: &mut tokio::process::Child, pid: u32) {
    eprintln!("Arrêt demandé : envoi de SIGTERM au processus (pid {pid})…");
    if pid > 0 {
        let _ = tokio::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .await;
    }
    // Laisse 10 secondes au processus pour sauvegarder proprement.
    let graceful = tokio::time::timeout(std::time::Duration::from_secs(10), child.wait()).await;
    if graceful.is_err() {
        eprintln!("Le processus ne répond pas : SIGKILL.");
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

/// Événement d'une session de jeu (console live de l'interface).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameEvent {
    /// Ligne de sortie du jeu (stdout ou stderr).
    Line(String),
    /// Le jeu s'est terminé avec ce code de sortie.
    Exited(i32),
    /// Le lancement ou le déroulement a échoué.
    Error(String),
}

/// Poignée de contrôle d'un jeu lancé en arrière-plan.
#[derive(Debug)]
pub struct GameControl {
    stop_tx: Option<oneshot::Sender<()>>,
    pid: Arc<AtomicU32>,
}

impl GameControl {
    /// Demande l'arrêt propre (SIGTERM puis SIGKILL après 10 s).
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }

    /// PID du processus lancé (moteur Rust ou jeu Java historique ; 0 tant
    /// qu'il n'est pas lancé).
    pub fn pid(&self) -> u32 {
        self.pid.load(Ordering::Relaxed)
    }

    /// `true` si un arrêt a déjà été demandé.
    pub fn stop_requested(&self) -> bool {
        self.stop_tx.is_none()
    }
}

/// Construit la spécification de processus correspondant à un plan Java.
fn process_spec_from_plan(plan: &LaunchPlan) -> ProcessSpec {
    ProcessSpec {
        program: plan.java.clone(),
        args: plan.args.clone(),
        cwd: plan.cwd.clone(),
        log_path: plan.log_path.clone(),
        envs: Vec::new(),
        header: format!(
            "=== {} {} — lancement de {} (pseudo {}) ===\n{}\n\n",
            LAUNCHER_NAME,
            env!("CARGO_PKG_VERSION"),
            plan.version_id,
            plan.username,
            plan.command_line()
        ),
    }
}

/// Lance un processus enfant en arrière-plan avec journalisation et arrêt.
pub(crate) fn spawn_process(
    handle: &tokio::runtime::Handle,
    spec: ProcessSpec,
    kind: ProcessKind,
    capacity: usize,
) -> (GameControl, broadcast::Receiver<GameEvent>) {
    let (tx, rx) = broadcast::channel(capacity.max(16));
    let (stop_tx, stop_rx) = oneshot::channel();
    let pid = Arc::new(AtomicU32::new(0));
    let control = GameControl {
        stop_tx: Some(stop_tx),
        pid: pid.clone(),
    };
    handle.spawn(async move {
        let lines = tx.clone();
        let result = run_process_internal(
            &spec,
            kind,
            move |line: &str| {
                let _ = lines.send(GameEvent::Line(line.to_string()));
            },
            Some(stop_rx),
            Some(&pid),
        )
        .await;
        match result {
            Ok(code) => {
                let _ = tx.send(GameEvent::Exited(code));
            }
            Err(e) => {
                let _ = tx.send(GameEvent::Error(e.to_string()));
            }
        }
    });
    (control, rx)
}

/// Lance le jeu en arrière-plan et renvoie sa poignée + un flux d'événements.
///
/// L'interface appelle [`GameControl::stop`] pour arrêter le jeu ; les lignes
/// arrivent sur le récepteur [`broadcast`] (l'historique est aussi écrit dans
/// `game/logs/latest.log`).
pub fn spawn_game(
    handle: &tokio::runtime::Handle,
    plan: LaunchPlan,
    capacity: usize,
) -> (GameControl, broadcast::Receiver<GameEvent>) {
    let spec = process_spec_from_plan(&plan);
    spawn_process(handle, spec, ProcessKind::Java, capacity)
}

/// Lance le jeu et attend sa fin.
///
/// * stdout/stderr sont redirigés vers la console (via `on_line`) **et** vers
///   `game/logs/latest.log` ;
/// * Ctrl-C envoie `SIGTERM` (arrêt propre, sauvegarde des mondes), puis
///   `SIGKILL` après 10 s ;
/// * un code de sortie non nul produit [`Error::GameCrashed`].
pub async fn run_game<F>(plan: &LaunchPlan, on_line: F) -> Result<i32>
where
    F: FnMut(&str) + Send + 'static,
{
    run_game_internal(plan, on_line, None, None).await
}

/// Variante arrêtable : `stop` déclenche le même arrêt propre que Ctrl-C.
pub async fn run_game_controlled<F>(
    plan: &LaunchPlan,
    on_line: F,
    stop: oneshot::Receiver<()>,
) -> Result<i32>
where
    F: FnMut(&str) + Send + 'static,
{
    run_game_internal(plan, on_line, Some(stop), None).await
}

/// Cœur du lancement : journalisation, spawn, arrêt, attente.
async fn run_game_internal<F>(
    plan: &LaunchPlan,
    on_line: F,
    stop: Option<oneshot::Receiver<()>>,
    pid_out: Option<&Arc<AtomicU32>>,
) -> Result<i32>
where
    F: FnMut(&str) + Send + 'static,
{
    let spec = process_spec_from_plan(plan);
    run_process_internal(&spec, ProcessKind::Java, on_line, stop, pid_out).await
}

/// Cœur générique de lancement d'un processus enfant (Java historique ou
/// moteur Rust) : journalisation, fusion stdout/stderr, arrêt, attente.
async fn run_process_internal<F>(
    spec: &ProcessSpec,
    kind: ProcessKind,
    mut on_line: F,
    stop: Option<oneshot::Receiver<()>>,
    pid_out: Option<&Arc<AtomicU32>>,
) -> Result<i32>
where
    F: FnMut(&str) + Send + 'static,
{
    if let Some(parent) = spec.log_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| Error::io(parent, e))?;
    }
    tokio::fs::create_dir_all(&spec.cwd)
        .await
        .map_err(|e| Error::io(&spec.cwd, e))?;

    let mut log_file = tokio::fs::File::create(&spec.log_path)
        .await
        .map_err(|e| Error::io(&spec.log_path, e))?;
    log_file
        .write_all(spec.header.as_bytes())
        .await
        .map_err(|e| Error::io(&spec.log_path, e))?;

    let mut command = tokio::process::Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .envs(spec.envs.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = command.spawn().map_err(|source| match kind {
        ProcessKind::Java => Error::JavaSpawn {
            java: spec.program.clone(),
            source,
        },
        ProcessKind::Engine => Error::EngineSpawn {
            engine: spec.program.clone(),
            source,
        },
    })?;
    let pid = child.id().unwrap_or(0);
    if let Some(out) = pid_out {
        out.store(pid, Ordering::Relaxed);
    }

    // Fusion stdout/stderr vers un canal unique, consommé par le journal.
    let (tx, mut rx) = mpsc::channel::<String>(2048);
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(pump_lines(stdout, tx.clone())));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(pump_lines(stderr, tx.clone())));
    }
    drop(tx);

    let log_task = tokio::spawn(async move {
        let mut file = log_file;
        while let Some(line) = rx.recv().await {
            let _ = file.write_all(line.as_bytes()).await;
            let _ = file.write_all(b"\n").await;
            on_line(&line);
        }
        let _ = file.flush().await;
    });

    let stop_future = async move {
        match stop {
            Some(rx) => {
                let _ = rx.await;
            }
            None => std::future::pending::<()>().await,
        }
    };

    let interrupted = tokio::select! {
        status = child.wait() => {
            let status = status.map_err(|e| Error::msg(format!("attente du processus échouée : {e}")))?;
            let code = status.code().unwrap_or(-1);
            for reader in readers { let _ = reader.await; }
            let _ = log_task.await;
            if code != 0 {
                return Err(Error::GameCrashed(code));
            }
            return Ok(code);
        }
        _ = tokio::signal::ctrl_c() => {
            terminate_process(&mut child, pid).await;
            true
        }
        _ = stop_future => {
            eprintln!("Arrêt demandé par l'interface.");
            terminate_process(&mut child, pid).await;
            true
        }
    };

    for reader in readers {
        let _ = reader.await;
    }
    let _ = log_task.await;
    if interrupted {
        eprintln!("Processus interrompu par l'utilisateur.");
    }
    Ok(130)
}

/// Vérifie que les fichiers nécessaires au lancement existent (avant de spawner).
///
/// Renvoie une erreur actionnable pointant vers `launcher install`.
pub fn check_launch_ready(plan: &LaunchPlan) -> Result<()> {
    if !plan.cwd.exists() {
        return Err(Error::msg(format!(
            "dossier de jeu absent : {}",
            plan.cwd.display()
        )));
    }
    for entry in &plan.classpath {
        if !entry.exists() {
            return Err(Error::msg(format!(
                "fichier du classpath manquant : {} (lancez `launcher install {}`)",
                entry.display(),
                plan.version_id
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn substitution_complete() {
        let mut vars = HashMap::new();
        vars.insert("a".into(), "1".into());
        vars.insert("b".into(), "deux".into());
        let (out, unknown) = substitute("x=${a} y=${b} z=${c}", &vars);
        assert_eq!(out, "x=1 y=deux z=${c}");
        assert_eq!(unknown, vec!["c"]);
    }

    #[test]
    fn substitution_sans_accolade_fermante() {
        let vars = HashMap::new();
        let (out, unknown) = substitute("abc ${tronque", &vars);
        assert_eq!(out, "abc ${tronque");
        assert!(unknown.is_empty());
    }

    #[test]
    fn arguments_conditionnels() {
        use crate::meta::Argument;
        let args: Vec<Argument> = serde_json::from_str(
            r#"["--toujours",{"rules":[{"action":"allow","features":{"has_custom_resolution":true}}],"value":["--width","1280"]}]"#,
        )
        .unwrap();
        let env = OsEnv::new("linux", "x86_64", None);
        let mut features = Features::default().to_map();
        assert_eq!(
            resolve_arguments(&args, &env, &features),
            vec!["--toujours"]
        );
        features.insert("has_custom_resolution".into(), true);
        assert_eq!(
            resolve_arguments(&args, &env, &features),
            vec!["--toujours", "--width", "1280"]
        );
    }

    #[test]
    fn chemin_journal() {
        let plan = LaunchPlan {
            java: PathBuf::from("java"),
            args: vec![],
            classpath: vec![],
            cwd: PathBuf::from("/tmp"),
            log_path: PathBuf::from("/tmp/latest.log"),
            version_id: "1.20.1".into(),
            username: "Steve".into(),
            warnings: vec![],
        };
        assert!(plan.command_line().contains("java"));
    }

    #[test]
    fn auth_microsoft_dans_la_commande() {
        let version: VersionJson = serde_json::from_str(
            r#"{
                "id":"1.20.1","mainClass":"net.minecraft.client.main.Main","assets":"5",
                "arguments":{"game":["--username","${auth_player_name}","--uuid","${auth_uuid}",
                    "--accessToken","${auth_access_token}","--userType","${user_type}",
                    "--xuid","${auth_xuid}","--clientId","${clientid}"]}
            }"#,
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let instance = Instance::default();
        let env = OsEnv::new("linux", "x86_64", None);
        let features = Features::default();

        let account = MicrosoftAccount {
            uuid: "069a79f444e94726a5befca90e38aaf5".into(),
            name: "Notch".into(),
            xuid: Some("UHASH123".into()),
            refresh_token: None,
            mc_access_token: Some("JETON_MC".into()),
        };
        let auth = SessionAuth::microsoft(&account, "client-abc").unwrap();
        let plan = build_launch_plan(
            &paths,
            &instance,
            &version,
            &env,
            &features,
            Path::new("java"),
            Some(&auth),
        )
        .unwrap();
        let command = plan.args.join(" ");
        assert!(command.contains("--username Notch"));
        assert!(command.contains("--accessToken JETON_MC"));
        assert!(command.contains("--userType msa"));
        assert!(command.contains("--xuid UHASH123"));
        assert!(command.contains("--clientId client-abc"));
        assert_eq!(plan.username, "Notch");

        // Sans jeton Minecraft en mémoire, l'identité est refusée.
        let mut no_token = account.clone();
        no_token.mc_access_token = None;
        assert!(SessionAuth::microsoft(&no_token, "client-abc").is_err());
    }

    #[test]
    fn auth_hors_ligne_par_defaut() {
        let version: VersionJson = serde_json::from_str(
            r#"{"id":"1.20.1","mainClass":"X","assets":"5","arguments":{"game":["--username","${auth_player_name}","--uuid","${auth_uuid}","--userType","${user_type}","--accessToken","${auth_access_token}"]}}"#,
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let instance = Instance {
            offline_username: "Steve".into(),
            ..Instance::default()
        };
        let env = OsEnv::new("linux", "x86_64", None);
        let plan = build_launch_plan(
            &paths,
            &instance,
            &version,
            &env,
            &Features::default(),
            Path::new("java"),
            None,
        )
        .unwrap();
        let command = plan.args.join(" ");
        assert!(command.contains("--username Steve"));
        assert!(command.contains("--userType legacy"));
        assert!(command.contains("--accessToken 0"));
        assert_eq!(plan.username, "Steve");
        // UUID v3 hors ligne, sans tirets.
        assert!(command.contains("5627dd98e6be3c21b8a8e92344183641"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_game_flux_et_arret_propre() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("faux-java");
        std::fs::write(
            &script,
            "#!/bin/sh\necho 'bonjour depuis le faux jeu'\ntrap 'exit 0' TERM\nwhile true; do sleep 1; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let plan = LaunchPlan {
            java: script,
            args: vec![],
            classpath: vec![],
            cwd: dir.path().join("jeu"),
            log_path: dir.path().join("logs/latest.log"),
            version_id: "1.20.1".into(),
            username: "Steve".into(),
            warnings: vec![],
        };
        let handle = tokio::runtime::Handle::current();
        let (mut control, mut rx) = spawn_game(&handle, plan, 64);
        let mut line_seen = false;
        while let Ok(event) = rx.recv().await {
            match event {
                GameEvent::Line(line) if line.contains("bonjour") => {
                    line_seen = true;
                    break;
                }
                GameEvent::Error(e) => panic!("erreur de session : {e}"),
                _ => {}
            }
        }
        assert!(line_seen);
        assert!(control.pid() > 0);
        control.stop();
        assert!(control.stop_requested());
        let mut exit_code = None;
        while let Ok(event) = rx.recv().await {
            match event {
                GameEvent::Exited(code) => {
                    exit_code = Some(code);
                    break;
                }
                GameEvent::Error(e) => panic!("erreur de session : {e}"),
                _ => {}
            }
        }
        assert_eq!(exit_code, Some(130));
        let log = std::fs::read_to_string(dir.path().join("logs/latest.log")).unwrap();
        assert!(log.contains("bonjour depuis le faux jeu"));
    }

    fn settings_microsoft() -> LauncherSettings {
        LauncherSettings {
            microsoft_client_id: "client-test".into(),
            ..Default::default()
        }
    }

    fn compte_test(nom: &str, token: Option<&str>) -> MicrosoftAccount {
        MicrosoftAccount {
            uuid: "069a79f444e94726a5befca90e38aaf5".into(),
            name: nom.into(),
            xuid: Some("UHASH123".into()),
            refresh_token: Some("REFRESH_SECRET".into()),
            mc_access_token: token.map(str::to_string),
        }
    }

    #[tokio::test]
    async fn selection_compte_microsoft_et_replis() {
        let settings = settings_microsoft();
        let mut appels = 0usize;

        // Aucun compte stocké : hors ligne silencieux.
        let (auth, warnings) = resolve_microsoft_session(None, &settings, false, |_| async {
            Ok(compte_test("Jamais", Some("JETON")))
        })
        .await;
        assert!(auth.is_none());
        assert!(warnings.is_empty());

        // Microsoft désactivé : hors ligne même avec un compte stocké.
        let desactive = LauncherSettings::default();
        let (auth, warnings) = resolve_microsoft_session(
            Some(compte_test("Steve", None)),
            &desactive,
            false,
            |_| async { Ok(compte_test("Jamais", Some("JETON"))) },
        )
        .await;
        assert!(auth.is_none());
        assert!(warnings.is_empty());

        // Mode hors ligne forcé (--offline ou --offline-user).
        let (auth, warnings) = resolve_microsoft_session(
            Some(compte_test("Steve", None)),
            &settings,
            true,
            |_| async { Ok(compte_test("Jamais", Some("JETON"))) },
        )
        .await;
        assert!(auth.is_none());
        assert!(warnings.is_empty());

        // Rafraîchissement réussi : identité Microsoft.
        let (auth, warnings) = resolve_microsoft_session(
            Some(compte_test("Ancien", None)),
            &settings,
            false,
            |compte| {
                appels += 1;
                async move {
                    assert_eq!(compte.name, "Ancien");
                    Ok(compte_test("Notch", Some("JETON_SECRET")))
                }
            },
        )
        .await;
        assert_eq!(appels, 1);
        assert!(warnings.is_empty());
        let auth = auth.expect("identité Microsoft attendue");
        assert_eq!(auth.username, "Notch");
        assert_eq!(auth.user_type, "msa");
        assert_eq!(auth.access_token, "JETON_SECRET");
        assert_eq!(auth.client_id.as_deref(), Some("client-test"));
        assert_eq!(auth.xuid.as_deref(), Some("UHASH123"));

        // Rafraîchissement en échec mais jeton MC existant : réutilisation
        // avec avertissement, sans jamais exposer le jeton.
        let (auth, warnings) = resolve_microsoft_session(
            Some(compte_test("Steve", Some("JETON_EXISTANT"))),
            &settings,
            false,
            |_| async { Err(Error::msg("réseau indisponible")) },
        )
        .await;
        let auth = auth.expect("jeton existant réutilisé");
        assert_eq!(auth.username, "Steve");
        assert_eq!(auth.access_token, "JETON_EXISTANT");
        assert!(
            warnings.iter().any(|w| w.contains("réutilisé")),
            "avertissements : {warnings:?}"
        );
        assert!(!warnings.join(" ").contains("JETON_EXISTANT"));
        assert!(!warnings.join(" ").contains("REFRESH_SECRET"));

        // Rafraîchissement en échec sans jeton : repli hors ligne avec
        // avertissement actionnable.
        let (auth, warnings) = resolve_microsoft_session(
            Some(compte_test("Steve", None)),
            &settings,
            false,
            |_| async { Err(Error::msg("refresh refusé")) },
        )
        .await;
        assert!(auth.is_none());
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("hors ligne") && w.contains("accounts login")),
            "avertissements : {warnings:?}"
        );
        assert!(!warnings.join(" ").contains("REFRESH_SECRET"));
    }

    /// Écrit un manifeste local, la version de base et un profil loader
    /// factices (sans aucune URL joignable) pour tester la préparation hors
    /// ligne.
    async fn write_offline_version_fixture(paths: &LauncherPaths, base: &str, profile_id: &str) {
        let client_bytes = b"fake-client-jar";
        let client_path = paths.client_jar(base);
        std::fs::create_dir_all(client_path.parent().unwrap()).unwrap();
        std::fs::write(&client_path, client_bytes).unwrap();
        let client_sha1 = crate::download::sha1_file(&client_path).await.unwrap();

        let index_path = paths.assets_indexes_dir().join("test.json");
        std::fs::create_dir_all(index_path.parent().unwrap()).unwrap();
        let index_bytes = br#"{"objects":{}}"#;
        std::fs::write(&index_path, index_bytes).unwrap();
        let index_sha1 = crate::download::sha1_file(&index_path).await.unwrap();

        let base_json = serde_json::json!({
            "id": base,
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "test",
            "assetIndex": {
                "id": "test",
                "sha1": index_sha1,
                "size": index_bytes.len(),
                "url": "https://example.invalid/index.json"
            },
            "downloads": {
                "client": {
                    "sha1": client_sha1,
                    "size": client_bytes.len(),
                    "url": "https://example.invalid/client.jar"
                }
            },
            "libraries": [],
            "arguments": {
                "jvm": [],
                "game": [
                    "--username", "${auth_player_name}",
                    "--version", "${version_name}"
                ]
            }
        });
        let manifest = serde_json::json!({
            "latest": { "release": base, "snapshot": base },
            "versions": [{
                "id": base,
                "type": "release",
                "url": "https://example.invalid/version.json"
            }]
        });
        let versions_dir = paths.versions_meta_dir();
        std::fs::create_dir_all(&versions_dir).unwrap();
        std::fs::write(
            paths.version_manifest(),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(
            paths.version_json(base),
            serde_json::to_string(&base_json).unwrap(),
        )
        .unwrap();

        let profile_json = serde_json::json!({
            "id": profile_id,
            "inheritsFrom": base,
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": []
        });
        std::fs::write(
            paths.version_json(profile_id),
            serde_json::to_string(&profile_json).unwrap(),
        )
        .unwrap();
    }

    fn fake_instance_java(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
        let runtime = dir.join(name);
        let bin = crate::jre::jre_binary(&runtime);
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(
            runtime.join("release"),
            "JAVA_VERSION=\"17.0.15\"\nIMPLEMENTOR=\"Test\"\nOS_ARCH=\"amd64\"\n",
        )
        .unwrap();
        (runtime, bin)
    }

    #[tokio::test]
    async fn preparation_hors_ligne_profil_fabric_et_client_de_base() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path().join("data"));
        let base = "1.20.1";
        let profile_id = "1.20.1-fabric-0.15.11";
        write_offline_version_fixture(&paths, base, profile_id).await;

        let (runtime, java_bin) = fake_instance_java(dir.path(), "jre-instance");
        let instance = Instance {
            id: "pack-fabric".into(),
            name: "Pack Fabric".into(),
            mc_version: base.into(),
            loader: "fabric 0.15.11".into(),
            java_path: Some(runtime),
            ..Instance::default()
        };
        instance.save(&paths).unwrap();

        // Le chemin des réglages pointe ailleurs : l'instance l'emporte.
        let settings = LauncherSettings {
            java_path: Some(dir.path().join("java-reglages-absent")),
            ..Default::default()
        };
        let downloader = Downloader::new(1, Arc::new(crate::download::NoProgress)).unwrap();
        let prepared = prepare_instance_launch(
            &paths,
            &instance,
            &settings,
            &downloader,
            Arc::new(crate::download::NoProgress),
            None,
        )
        .await
        .unwrap();

        assert_eq!(prepared.version_id, profile_id);
        assert_eq!(prepared.base_version, base);
        assert!(prepared.loader_report.is_none());
        assert_eq!(prepared.install_report.files_downloaded, 0);
        assert_eq!(prepared.java.source, crate::jre::JavaSource::InstancePath);
        assert_eq!(
            prepared.java.path,
            std::fs::canonicalize(&java_bin).unwrap()
        );
        assert_eq!(prepared.plan.version_id, profile_id);
        assert_eq!(prepared.plan.java, prepared.java.path);
        assert_eq!(
            prepared.plan.classpath.last().unwrap(),
            &paths.client_jar(base),
            "le client.jar du profil loader doit être celui de la version de base"
        );
        let version_pos = prepared
            .plan
            .args
            .iter()
            .position(|a| a == "--version")
            .unwrap();
        assert_eq!(prepared.plan.args[version_pos + 1], profile_id);
        assert!(
            prepared.warnings.is_empty(),
            "avertissements : {:?}",
            prepared.warnings
        );
        assert!(instance.game_dir(&paths).is_dir());
    }

    #[tokio::test]
    async fn preparation_hors_ligne_vanilla_inchangee() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path().join("data"));
        let base = "1.20.1";
        write_offline_version_fixture(&paths, base, "1.20.1-fabric-0.15.11").await;

        let settings_bin = dir.path().join("java-reglages");
        std::fs::write(
            &settings_bin,
            b"#!/bin/sh\necho 'openjdk version \"17.0.15\"' >&2\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&settings_bin, std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        let settings = LauncherSettings {
            java_path: Some(settings_bin.clone()),
            ..Default::default()
        };
        let instance = Instance {
            id: "vanilla".into(),
            name: "Vanilla".into(),
            mc_version: base.into(),
            loader: "vanilla".into(),
            ..Instance::default()
        };
        instance.save(&paths).unwrap();
        let downloader = Downloader::new(1, Arc::new(crate::download::NoProgress)).unwrap();
        let prepared = prepare_instance_launch(
            &paths,
            &instance,
            &settings,
            &downloader,
            Arc::new(crate::download::NoProgress),
            None,
        )
        .await
        .unwrap();

        assert_eq!(prepared.version_id, base);
        assert_eq!(prepared.base_version, base);
        assert!(prepared.loader_report.is_none());
        assert_eq!(prepared.java.source, crate::jre::JavaSource::SettingsPath);
        assert_eq!(prepared.java.path, settings_bin);
        assert_eq!(prepared.plan.version_id, base);
        assert_eq!(
            prepared.plan.classpath.last().unwrap(),
            &paths.client_jar(base)
        );
        let version_pos = prepared
            .plan
            .args
            .iter()
            .position(|a| a == "--version")
            .unwrap();
        assert_eq!(prepared.plan.args[version_pos + 1], base);
        assert!(prepared.warnings.is_empty());
    }
}
