//! CLI du launcher MCRS : installation, vérification, comptes et lancement
//! de Minecraft.
//!
//! ```text
//! launcher install [--verify] [--version <version>] [--concurrency <n>]
//! launcher verify  [--version <version>] [--concurrency <n>]
//! launcher accounts list|login|logout
//! launcher run [--instance <id>] [--offline | --offline-user <pseudo>] [--memory <Mo>]
//! launcher instances list|create|rename|duplicate|delete|import|export
//! launcher update check|apply [--url <url>]
//! launcher java [--mcrs-java <chemin>] info|import|export …
//! ```
//!
//! Le lancement suit le même flux que l'interface : loader vérifié/installé,
//! version de base installée, Java propre à l'instance (repli réglages/JRE
//! local/PATH) et compte Microsoft enregistré si activé (sauf `--offline` ou
//! `--offline-user`). Les sous-commandes `java` délèguent à l'outil autonome
//! `mcrs-java` ; le launcher ne réimplémente aucune copie de monde.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use indicatif::{ProgressBar, ProgressStyle};
use launcher_core::auth::microsoft::{self, MicrosoftAuth};
use launcher_core::download::{DownloadOutcome, Downloader, Progress};
use launcher_core::install::{install_version, InstallOptions, InstallReport};
use launcher_core::instance::Instance;
use launcher_core::instances::{InstanceManager, NewInstance};
use launcher_core::launch::{prepare_instance_launch, resolve_session_auth, run_game};
use launcher_core::paths::{validate_username, LauncherPaths};
use launcher_core::prism::{PrismBulkReport, PrismInstallation};
use launcher_core::settings::LauncherSettings;
use launcher_core::update;
use launcher_core::SUPPORTED_VERSION;

/// Launcher Minecraft MCRS (multi-instances, loaders, mods et auto-update).
#[derive(Debug, Parser)]
#[command(name = "launcher", version, about, long_about = None)]
struct Cli {
    /// Surcharge la racine de données (défaut : MCRS_LAUNCHER_DIR ou dossier utilisateur).
    #[arg(long, global = true, value_name = "DOSSIER")]
    dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Installe (ou répare) Minecraft 1.20.1 : client.jar, bibliothèques et assets.
    Install(InstallArgs),
    /// Revérifie tous les SHA-1 et répare les fichiers manquants ou corrompus.
    Verify(VerifyArgs),
    /// Gère le compte Microsoft et le pseudo hors ligne.
    Accounts {
        #[command(subcommand)]
        command: AccountsCommand,
    },
    /// Lance Minecraft (installe si nécessaire).
    Run(RunArgs),
    /// Gère les instances (Prism/MultiMC compatible).
    Instances(InstancesArgs),
    /// Vérifie et applique les mises à jour du launcher.
    Update(UpdateArgs),
    /// Importe, exporte ou inspecte un monde Minecraft Java (via mcrs-java).
    Java(JavaArgs),
}

#[derive(Debug, Args)]
struct InstallArgs {
    /// Revérifie tous les SHA-1 et répare les fichiers manquants/corrompus.
    #[arg(long)]
    verify: bool,
    /// Version Minecraft à installer (défaut : 1.20.1).
    #[arg(long, value_name = "VERSION")]
    version: Option<String>,
    /// Nombre de téléchargements simultanés.
    #[arg(long, default_value_t = 16)]
    concurrency: usize,
}

#[derive(Debug, Args)]
struct VerifyArgs {
    /// Version Minecraft à vérifier (défaut : 1.20.1).
    #[arg(long, value_name = "VERSION")]
    version: Option<String>,
    /// Nombre de téléchargements simultanés.
    #[arg(long, default_value_t = 16)]
    concurrency: usize,
}

#[derive(Debug, Subcommand)]
enum AccountsCommand {
    /// Affiche le compte Microsoft enregistré et le pseudo hors ligne.
    List,
    /// Se connecte à Microsoft (device code OAuth).
    Login {
        /// Client ID OAuth (défaut : celui des réglages).
        #[arg(long)]
        client_id: Option<String>,
    },
    /// Supprime le compte Microsoft enregistré.
    Logout,
}

#[derive(Debug, Args)]
struct RunArgs {
    /// Identifiant d'instance (défaut : instance historique `1.20.1`).
    #[arg(long, short = 'i', value_name = "ID")]
    instance: Option<String>,
    /// Force le lancement hors ligne (ignore le compte Microsoft enregistré).
    #[arg(long)]
    offline: bool,
    /// Pseudo hors ligne (remplace celui de l'instance pour cette session et
    /// force le mode hors ligne).
    #[arg(long)]
    offline_user: Option<String>,
    /// Mémoire maximale en Mo (remplace celle de l'instance).
    #[arg(long)]
    memory: Option<u32>,
}

#[derive(Debug, Args)]
struct InstancesArgs {
    #[command(subcommand)]
    command: InstancesCommand,
}

#[derive(Debug, Subcommand)]
enum InstancesCommand {
    /// Liste les instances.
    List,
    /// Crée une instance.
    Create {
        /// Nom affiché.
        #[arg(value_name = "NOM")]
        name: String,
        /// Identifiant slug (défaut : dérivé du nom).
        #[arg(long, value_name = "ID")]
        id: Option<String>,
        /// Version Minecraft (défaut : 1.20.1).
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
        /// Loader (vanilla, « fabric 0.16.9 », forge…).
        #[arg(long, value_name = "LOADER")]
        loader: Option<String>,
        /// Mémoire maximale en Mo.
        #[arg(long)]
        memory: Option<u32>,
        /// Groupe d'organisation.
        #[arg(long)]
        group: Option<String>,
        /// Icône (chemin relatif ou identifiant).
        #[arg(long)]
        icon: Option<String>,
        /// Notes libres.
        #[arg(long)]
        notes: Option<String>,
    },
    /// Renomme le nom affiché d'une instance.
    Rename {
        /// Identifiant de l'instance.
        #[arg(value_name = "ID")]
        id: String,
        /// Nouveau nom.
        #[arg(value_name = "NOM")]
        name: String,
    },
    /// Duplique une instance (dossier de jeu compris).
    Duplicate {
        /// Identifiant de l'instance source.
        #[arg(value_name = "ID")]
        id: String,
        /// Nom de la copie (défaut : « <nom> copie »).
        #[arg(long, value_name = "NOM")]
        name: Option<String>,
    },
    /// Supprime définitivement une instance.
    Delete {
        /// Identifiant de l'instance.
        #[arg(value_name = "ID")]
        id: String,
        /// Supprime sans demander de confirmation.
        #[arg(long)]
        force: bool,
    },
    /// Importe une installation Prism Launcher complète, une instance
    /// Prism/MultiMC, un `.minecraft` ou une archive ZIP.
    Import {
        /// Racine Prism Launcher (ou parent contenant `PrismLauncher/instances`),
        /// dossier d'instance Prism, dossier `.minecraft`, ou archive `.zip`.
        #[arg(value_name = "SOURCE")]
        source: PathBuf,
        /// Nom affiché de la nouvelle instance (instance unique uniquement).
        #[arg(long, value_name = "NOM")]
        name: Option<String>,
        /// Force le type : prism, vanilla ou zip.
        #[arg(long, value_name = "TYPE")]
        kind: Option<String>,
        /// Version Minecraft pour un import vanilla (défaut : 1.20.1).
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
    },
    /// Exporte une instance dans une archive ZIP portable (sans credentials).
    Export {
        /// Identifiant de l'instance.
        #[arg(value_name = "ID")]
        id: String,
        /// Archive `.zip` ou dossier de destination.
        #[arg(value_name = "DESTINATION")]
        dest: PathBuf,
    },
}

#[derive(Debug, Args)]
struct UpdateArgs {
    /// URL du manifeste `latest.json` (défaut : MCRS_UPDATE_URL, sinon l'URL
    /// compilée avec MCRS_RELEASE_MANIFEST_URL, sinon la dernière release
    /// GitHub du projet).
    #[arg(long, global = true, value_name = "URL")]
    url: Option<String>,

    #[command(subcommand)]
    command: UpdateCommand,
}

#[derive(Debug, Subcommand)]
enum UpdateCommand {
    /// Interroge le manifeste et affiche la version disponible.
    Check,
    /// Télécharge, vérifie (SHA-256) et applique la mise à jour.
    Apply {
        /// Dossier à mettre à jour (défaut : dossier de l'exécutable).
        #[arg(long, value_name = "DOSSIER")]
        dest: Option<PathBuf>,
        /// Applique même si la version distante n'est pas plus récente.
        #[arg(long)]
        force: bool,
    },
}

/// Options communes aux sous-commandes `java`.
#[derive(Debug, Args)]
struct JavaArgs {
    /// Chemin du binaire `mcrs-java` (défaut : MCRS_JAVA_BIN, puis à côté du
    /// launcher).
    #[arg(long, global = true, value_name = "CHEMIN")]
    mcrs_java: Option<PathBuf>,

    #[command(subcommand)]
    command: JavaCommand,
}

/// Sous-commandes `java` : délèguent au binaire autonome `mcrs-java`.
#[derive(Debug, Subcommand)]
enum JavaCommand {
    /// Affiche le nom, la DataVersion, la seed et les dimensions d'un monde.
    Info {
        /// Dossier du monde Java à inspecter.
        #[arg(value_name = "MONDE")]
        world: PathBuf,
    },
    /// Importe un monde (dossier ou archive ZIP) dans un dossier de sauvegardes.
    Import {
        /// Dossier de monde ou archive `.zip` à importer.
        #[arg(value_name = "SOURCE")]
        source: PathBuf,
        /// Dossier de sauvegardes cible (défaut de mcrs-java : ./saves).
        #[arg(long, value_name = "DOSSIER")]
        saves: Option<PathBuf>,
    },
    /// Exporte un monde vers un dossier de destination (copie, jamais d'écrasement).
    Export {
        /// Dossier du monde Java à exporter.
        #[arg(value_name = "MONDE")]
        world: PathBuf,
        /// Dossier où créer `<monde>_rustexport[_N]`.
        #[arg(value_name = "DESTINATION")]
        dest: PathBuf,
    },
}

/// Progression console : une barre globale + un message de statut.
struct CliProgress {
    bar: ProgressBar,
    status: ProgressBar,
    downloaded: AtomicU64,
    label: Mutex<String>,
}

impl CliProgress {
    fn new() -> Arc<Self> {
        let bar = ProgressBar::new(0);
        bar.set_style(
            ProgressStyle::with_template(
                "{spinner} [{elapsed_precise}] [{bar:36}] {pos}/{len} fichiers — {msg}",
            )
            .unwrap()
            .progress_chars("=> "),
        );
        let status = ProgressBar::new_spinner();
        status.set_style(
            ProgressStyle::with_template("{spinner} {msg}")
                .unwrap()
                .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"),
        );
        status.enable_steady_tick(std::time::Duration::from_millis(120));
        Arc::new(Self {
            bar,
            status,
            downloaded: AtomicU64::new(0),
            label: Mutex::new(String::new()),
        })
    }

    fn bytes_human(bytes: u64) -> String {
        const MIB: f64 = 1024.0 * 1024.0;
        if bytes < 1024 {
            format!("{bytes} octets")
        } else if bytes as f64 >= MIB {
            format!("{:.1} Mio", bytes as f64 / MIB)
        } else {
            format!("{:.0} Kio", bytes as f64 / 1024.0)
        }
    }
}

impl Progress for CliProgress {
    fn start(&self, files_total: usize, bytes_expected: u64) {
        self.bar.set_length(files_total as u64);
        self.bar
            .set_message(format!("{} à vérifier", Self::bytes_human(bytes_expected)));
    }

    fn file_started(&self, label: &str) {
        if let Ok(mut l) = self.label.lock() {
            *l = label.to_string();
        }
        self.status.set_message(format!("→ {label}"));
    }

    fn file_done(&self, label: &str, bytes: u64, outcome: DownloadOutcome) {
        self.bar.inc(1);
        let total = self.downloaded.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.bar
            .set_message(format!("{} téléchargés", Self::bytes_human(total)));
        if outcome != DownloadOutcome::AlreadyPresent {
            self.status.set_message(format!("✔ {label}"));
        }
    }

    fn file_failed(&self, label: &str, error: &str) {
        self.status.set_message(format!("✘ {label} : {error}"));
    }

    fn message(&self, message: &str) {
        self.status.set_message(message.to_string());
    }

    fn finish(&self) {
        self.bar.finish_and_clear();
        self.status.finish_and_clear();
    }
}

/// Construit les chemins depuis `--dir`, l'environnement ou les réglages.
///
/// Priorité alignée sur l'UI : `--dir` > `MCRS_LAUNCHER_DIR` > `data_dir` des
/// réglages (`MCRS_LAUNCHER_CONFIG` ou fichier utilisateur) > dossier de
/// données par défaut. Si le fichier de réglages est illisible, un
/// avertissement est affiché et la résolution retombe sur `MCRS_LAUNCHER_DIR`
/// puis le défaut.
fn paths_from(cli: &Cli) -> Result<LauncherPaths> {
    if let Some(dir) = &cli.dir {
        return Ok(LauncherPaths::new(dir));
    }
    if LauncherSettings::data_dir_forced_by_env() {
        return Ok(LauncherPaths::from_env()?);
    }
    match LauncherSettings::load() {
        Ok(settings) => Ok(settings.resolve_paths()?),
        Err(e) => {
            eprintln!(
                "avertissement : réglages illisibles ({e}) : dossier de données par défaut ou MCRS_LAUNCHER_DIR"
            );
            Ok(LauncherPaths::from_env()?)
        }
    }
}

/// Charge les réglages en repli sur les valeurs par défaut avec avertissement.
fn load_settings_lenient() -> LauncherSettings {
    match LauncherSettings::load() {
        Ok(settings) => settings,
        Err(e) => {
            eprintln!("avertissement : réglages illisibles ({e}) : valeurs par défaut utilisées");
            LauncherSettings::default()
        }
    }
}

/// Affiche un bilan d'installation.
fn print_report(report: &InstallReport) {
    println!();
    println!("Installation de {} terminée :", report.version_id);
    println!(
        "  bibliothèques : {:>5} fichiers ({})",
        report.libraries,
        CliProgress::bytes_human(report.libraries_bytes)
    );
    if report.client_jar > 0 {
        println!(
            "  client.jar    :      1 fichier  ({})",
            CliProgress::bytes_human(report.client_jar_bytes)
        );
    }
    println!(
        "  assets        : {:>5} fichiers ({})",
        report.assets,
        CliProgress::bytes_human(report.assets_bytes)
    );
    println!(
        "  TOTAL         : {:>5} fichiers téléchargés, {}",
        report.files_downloaded,
        CliProgress::bytes_human(report.bytes_downloaded)
    );
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("erreur : {e:#}");
        std::process::exit(1);
    }
    Ok(())
}

async fn run(cli: Cli) -> Result<()> {
    // `java` est indépendant des chemins de données du launcher : on le traite
    // avant toute résolution de dossier (et avant toute écriture locale).
    if let Commands::Java(args) = &cli.command {
        return java_command(args);
    }
    let paths = paths_from(&cli)?;
    match &cli.command {
        Commands::Install(args) => {
            let version = args.version.as_deref().unwrap_or(SUPPORTED_VERSION);
            let report = install(&paths, version, args.verify, args.concurrency).await?;
            print_report(&report);
            Ok(())
        }
        Commands::Verify(args) => {
            let version = args.version.as_deref().unwrap_or(SUPPORTED_VERSION);
            println!("Mode vérification : tous les SHA-1 seront recalculés.");
            let report = install(&paths, version, true, args.concurrency).await?;
            print_report(&report);
            Ok(())
        }
        Commands::Accounts { command } => accounts_command(&paths, command).await,
        Commands::Run(args) => run_command(&paths, args).await,
        Commands::Instances(args) => instances_command(&paths, &args.command),
        Commands::Update(args) => update_command(args).await,
        Commands::Java(_) => unreachable!("java est traité avant la résolution des chemins"),
    }
}

/// Installe (ou vérifie) une version Minecraft (1.20.1 par défaut).
async fn install(
    paths: &LauncherPaths,
    version_id: &str,
    verify: bool,
    concurrency: usize,
) -> Result<InstallReport> {
    let progress = CliProgress::new();
    let downloader = Downloader::new(concurrency, progress.clone())?;
    let opts = InstallOptions {
        verify,
        concurrency,
        progress: progress.clone(),
    };
    let report = install_version(paths, &downloader, version_id, &opts).await?;
    progress.finish();
    Ok(report)
}

/// Sous-commandes `accounts`.
async fn accounts_command(paths: &LauncherPaths, command: &AccountsCommand) -> Result<()> {
    match command {
        AccountsCommand::List => {
            let instance = Instance::load_or_create(paths)?;
            println!("Pseudo hors ligne : {}", instance.offline_username);
            match microsoft::load_account(paths.root())? {
                Some((account, location)) => {
                    println!("Compte Microsoft  : {} ({})", account.name, account.uuid);
                    if let Some(xuid) = &account.xuid {
                        println!("  XUID            : {xuid}");
                    }
                    println!("  refresh token   : {}", location.label());
                }
                None => println!("Aucun compte Microsoft connecté."),
            }
            Ok(())
        }
        AccountsCommand::Login { client_id } => {
            let settings = load_settings_lenient();
            let client_id = client_id
                .clone()
                .or_else(|| {
                    settings
                        .microsoft_enabled()
                        .then(|| settings.microsoft_client_id.clone())
                })
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "aucun client ID Microsoft : utilisez --client-id ou renseignez-le dans les réglages"
                    )
                })?;
            let auth = MicrosoftAuth::new(client_id)?;
            let code = auth.request_device_code().await?;
            println!(
                "Ouvrez {} et saisissez le code : {}",
                code.verification_uri, code.user_code
            );
            if let Some(complete) = &code.verification_uri_complete {
                println!("Lien direct : {complete}");
            }
            if let Some(message) = &code.message {
                println!("{message}");
            }
            println!("En attente de validation…");
            let account = auth.complete_login(&code).await?;

            let root = paths.root().to_path_buf();
            let stored_account = account.clone();
            let (location, warning) = tokio::task::spawn_blocking(move || {
                microsoft::save_account(&root, &stored_account)
            })
            .await
            .context("tâche de stockage interrompue")??;
            println!("Connecté : {} ({})", account.name, account.uuid);
            println!("Refresh token : {}", location.label());
            if let Some(warning) = warning {
                eprintln!("avertissement : {warning}");
            }
            Ok(())
        }
        AccountsCommand::Logout => {
            microsoft::delete_account(paths.root())?;
            println!("Compte Microsoft supprimé.");
            Ok(())
        }
    }
}

/// Lance le jeu : même flux que l'interface (loader, installation de la
/// version de base, Java par instance/réglages, compte Microsoft enregistré
/// sauf `--offline`/`--offline-user`, puis plan et exécution).
async fn run_command(paths: &LauncherPaths, args: &RunArgs) -> Result<()> {
    let mut instance = match &args.instance {
        Some(id) => InstanceManager::new(paths.clone()).load(id)?,
        None => Instance::load_or_create(paths)?,
    };
    if let Some(user) = &args.offline_user {
        validate_username(user)?;
        instance.offline_username = user.clone();
    }
    if let Some(memory) = args.memory {
        instance.memory_mb = memory;
    }
    // Les réglages ont déjà été lus par `paths_from` (avertissement éventuel) :
    // on retombe silencieusement sur les valeurs par défaut s'ils sont illisibles.
    let settings = LauncherSettings::load().unwrap_or_default();

    // Identité : compte Microsoft enregistré si activé et non forcé hors ligne,
    // sinon mode hors ligne (comme l'UI, avec repli sûr et documenté).
    let force_offline = args.offline || args.offline_user.is_some();
    let (session_auth, auth_warnings) = resolve_session_auth(paths, &settings, force_offline).await;
    for warning in &auth_warnings {
        eprintln!("avertissement : {warning}");
    }
    if let Some(auth) = &session_auth {
        println!("Compte Microsoft : {} ({})", auth.username, auth.uuid);
    }

    let progress = CliProgress::new();
    let downloader = Downloader::new(16, progress.clone())?;
    let prepared = prepare_instance_launch(
        paths,
        &instance,
        &settings,
        &downloader,
        progress.clone(),
        session_auth.as_ref(),
    )
    .await?;
    progress.finish();

    if prepared.install_report.files_downloaded > 0 {
        print_report(&prepared.install_report);
    }
    if let Some(report) = &prepared.loader_report {
        println!(
            "Loader {} {} installé pour Minecraft {} ({}).",
            report.kind.display_name(),
            report.loader_version,
            report.mc_version,
            report.version_json.display()
        );
    }
    for warning in &prepared.java.warnings {
        eprintln!("avertissement : {warning}");
    }
    for warning in &prepared.plan.warnings {
        eprintln!("avertissement : {warning}");
    }
    for warning in &prepared.warnings {
        eprintln!("avertissement : {warning}");
    }

    let plan = &prepared.plan;
    println!(
        "Lancement de {} (pseudo {}, {} Mo)…",
        plan.version_id, plan.username, instance.memory_mb
    );
    println!("Commande : {}", plan.command_line());
    println!("Journal   : {}", plan.log_path.display());
    println!("(Ctrl-C pour arrêter proprement le jeu)");
    println!();

    let code = run_game(plan, |line| println!("{line}")).await?;
    println!();
    println!("Jeu terminé avec le code {code}.");
    Ok(())
}

/// Affiche une instance créée ou importée.
fn print_instance(instance: &Instance, paths: &LauncherPaths) {
    println!(
        "Instance « {} » ({})",
        instance.name,
        instance.effective_id()
    );
    println!("  Minecraft : {}", instance.effective_version());
    println!("  Loader    : {}", instance.loader);
    println!("  Mémoire   : {} Mo", instance.memory_mb);
    if !instance.group.is_empty() {
        println!("  Groupe    : {}", instance.group);
    }
    println!("  Jeu       : {}", instance.game_dir(paths).display());
}

/// Affiche le bilan d'un import en masse d'une installation Prism Launcher.
fn print_prism_bulk_report(report: &PrismBulkReport) {
    println!(
        "Import Prism Launcher : {} instance(s) importée(s), {} ignorée(s).",
        report.imported.len(),
        report.skipped.len()
    );
    if !report.imported.is_empty() {
        println!("Importées :");
        for entry in &report.imported {
            let group = if entry.group.trim().is_empty() {
                String::new()
            } else {
                format!("  [{}]", entry.group)
            };
            println!(
                "  - {} ({}) : Minecraft {}, {}{}",
                entry.name, entry.id, entry.mc_version, entry.loader, group
            );
        }
    }
    if !report.skipped.is_empty() {
        println!("Ignorées :");
        for skip in &report.skipped {
            println!(
                "  - {} ({}) : {}",
                skip.name,
                skip.source.display(),
                skip.reason
            );
        }
    }
}

/// Sous-commandes `instances`.
fn instances_command(paths: &LauncherPaths, command: &InstancesCommand) -> Result<()> {
    let manager = InstanceManager::new(paths.clone());
    match command {
        InstancesCommand::List => {
            let instances = manager.list()?;
            if instances.is_empty() {
                println!("Aucune instance dans {}.", manager.base_dir().display());
                return Ok(());
            }
            println!(
                "{:<24} {:<12} {:<20} {:>7}  {}",
                "ID", "MINECRAFT", "LOADER", "MÉMOIRE", "NOM"
            );
            for instance in instances {
                println!(
                    "{:<24} {:<12} {:<20} {:>5} Mo  {}{}",
                    instance.id,
                    instance.mc_version,
                    instance.loader,
                    instance.memory_mb,
                    instance.name,
                    if instance.group.is_empty() {
                        String::new()
                    } else {
                        format!("  [{}]", instance.group)
                    }
                );
            }
            Ok(())
        }
        InstancesCommand::Create {
            name,
            id,
            version,
            loader,
            memory,
            group,
            icon,
            notes,
        } => {
            let instance = manager.create(NewInstance {
                id: id.clone(),
                name: Some(name.clone()),
                mc_version: version.clone(),
                loader: loader.clone(),
                memory_mb: *memory,
                group: group.clone(),
                icon: icon.clone(),
                notes: notes.clone(),
                dir: None,
            })?;
            print_instance(&instance, paths);
            Ok(())
        }
        InstancesCommand::Rename { id, name } => {
            let instance = manager.rename(id, name)?;
            println!("Instance {} renommée en « {} ».", id, instance.name);
            Ok(())
        }
        InstancesCommand::Duplicate { id, name } => {
            let instance = manager.duplicate(id, name.as_deref())?;
            print_instance(&instance, paths);
            Ok(())
        }
        InstancesCommand::Delete { id, force } => {
            if !force {
                return Err(anyhow::anyhow!(
                    "suppression refusée : relancez avec --force pour supprimer définitivement « {id} »"
                ));
            }
            manager.delete(id)?;
            println!("Instance « {id} » supprimée.");
            Ok(())
        }
        InstancesCommand::Import {
            source,
            name,
            kind,
            version,
        } => {
            let normalized_kind = kind
                .as_deref()
                .map(|k| k.trim().to_ascii_lowercase())
                .filter(|k| !k.is_empty());
            // Détection automatique d'une racine d'installation Prism complète.
            let bulk_prism = matches!(normalized_kind.as_deref(), None | Some("prism"))
                && PrismInstallation::detect(source).is_ok();
            if bulk_prism {
                if name.as_deref().is_some_and(|n| !n.trim().is_empty()) {
                    eprintln!(
                        "avertissement : --name est ignoré pour l'import d'une installation Prism complète"
                    );
                }
                if version.as_deref().is_some_and(|v| !v.trim().is_empty()) {
                    eprintln!(
                        "avertissement : --version est ignoré pour l'import d'une installation Prism complète"
                    );
                }
                let report = manager.import_prism_installation(source)?;
                print_prism_bulk_report(&report);
                return Ok(());
            }
            let kind = normalized_kind.unwrap_or_else(|| {
                if source
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("zip"))
                    .unwrap_or(false)
                {
                    "zip".to_string()
                } else if source.join("instance.cfg").is_file()
                    || source.join("mmc-pack.json").is_file()
                {
                    "prism".to_string()
                } else {
                    "vanilla".to_string()
                }
            });
            let instance = match kind.as_str() {
                "zip" => manager.import_zip(source, name.as_deref())?,
                "prism" => manager.import_prism(source, name.as_deref())?,
                "vanilla" => manager.import_vanilla(source, name.as_deref(), version.as_deref())?,
                other => {
                    return Err(anyhow::anyhow!(
                        "type d'import inconnu « {other} » (attendu : prism, vanilla ou zip)"
                    ))
                }
            };
            print_instance(&instance, paths);
            Ok(())
        }
        InstancesCommand::Export { id, dest } => {
            let archive = manager.export_zip(id, dest)?;
            println!("Instance « {id} » exportée vers {}", archive.display());
            Ok(())
        }
    }
}

/// Sous-commandes `java` : délègue au binaire autonome `mcrs-java`.
///
/// Aucune copie de monde n'est faite ici : les arguments, la sortie standard,
/// la sortie d'erreur et le code de sortie du binaire sont transmis tels quels.
fn java_command(args: &JavaArgs) -> Result<()> {
    let binary = resolve_mcrs_java(args.mcrs_java.as_deref())?;

    let mut command = Command::new(&binary);
    match &args.command {
        JavaCommand::Info { world } => {
            command.arg("info").arg(world);
        }
        JavaCommand::Import { source, saves } => {
            command.arg("import").arg(source);
            if let Some(saves) = saves {
                command.arg("--saves").arg(saves);
            }
        }
        JavaCommand::Export { world, dest } => {
            command.arg("export").arg(world).arg(dest);
        }
    }

    let status = command
        .status()
        .with_context(|| format!("échec du lancement de {}", binary.display()))?;
    if !status.success() {
        // Transmet exactement le code de sortie de mcrs-java (1 = erreur,
        // 2 = usage) ; 1 si le processus a été tué par un signal.
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

/// Nom du binaire `mcrs-java` sur la plateforme courante.
fn mcrs_java_binary_name() -> String {
    format!("mcrs-java{}", std::env::consts::EXE_SUFFIX)
}

/// Résout le binaire `mcrs-java` dans cet ordre :
/// 1. `--mcrs-java <chemin>` ;
/// 2. variable d'environnement `MCRS_JAVA_BIN` ;
/// 3. à côté de l'exécutable du launcher (`mcrs-java[.exe]`).
fn resolve_mcrs_java(explicit: Option<&Path>) -> Result<PathBuf> {
    let mut looked_at: Vec<String> = Vec::new();

    if let Some(path) = explicit {
        if path.is_file() {
            return Ok(path.to_path_buf());
        }
        looked_at.push(format!("--mcrs-java {}", path.display()));
    }

    if explicit.is_none() {
        if let Some(value) = std::env::var_os("MCRS_JAVA_BIN") {
            if !value.is_empty() {
                let path = PathBuf::from(value);
                if path.is_file() {
                    return Ok(path);
                }
                looked_at.push(format!("MCRS_JAVA_BIN={}", path.display()));
            }
        }
    }

    if explicit.is_none() {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join(mcrs_java_binary_name());
                if candidate.is_file() {
                    return Ok(candidate);
                }
                looked_at.push(candidate.display().to_string());
            }
        }
    }

    let searched = if looked_at.is_empty() {
        "aucun emplacement n'a pu être vérifié".to_string()
    } else {
        looked_at.join(", ")
    };
    Err(anyhow::anyhow!(
        "binaire mcrs-java introuvable (recherché : {searched}).\n\
         Construisez-le puis indiquez son chemin :\n    \
         cd tools/mcrs-java && cargo build --release -p mcrs-java\n    \
         launcher java --mcrs-java tools/mcrs-java/target/release/{} …\n\
         ou définissez MCRS_JAVA_BIN, ou placez {} à côté du launcher.",
        mcrs_java_binary_name(),
        mcrs_java_binary_name()
    ))
}

/// Sous-commandes `update` : vérification et application des mises à jour.
async fn update_command(args: &UpdateArgs) -> Result<()> {
    let url = args.url.clone().or_else(update::manifest_url).context(
        "aucune URL de manifeste : passez --url ou définissez MCRS_UPDATE_URL \
             (ou compilez avec MCRS_RELEASE_MANIFEST_URL)",
    )?;
    let current = env!("CARGO_PKG_VERSION");

    match &args.command {
        UpdateCommand::Check => {
            match update::check_for_update(current, &url).await? {
                Some(info) => {
                    println!("Version actuelle   : {current}");
                    println!("Version disponible : {}", info.manifest.version);
                    if let Some(date) = &info.manifest.date {
                        println!("Date               : {date}");
                    }
                    if let Some(size) = info.manifest.size {
                        println!("Taille              : {}", CliProgress::bytes_human(size));
                    }
                    if let Some(notes) = &info.manifest.notes {
                        println!("Notes :");
                        println!("{notes}");
                    }
                    println!("Archive            : {}", info.manifest.url);
                }
                None => println!("Le launcher est à jour (version {current})."),
            }
            Ok(())
        }
        UpdateCommand::Apply { dest, force } => {
            let dest = match dest {
                Some(dir) => dir.clone(),
                None => executable_dir()?,
            };
            let info = if *force {
                update::fetch_update(&url).await?
            } else {
                match update::check_for_update(current, &url).await? {
                    Some(info) => info,
                    None => {
                        println!("Le launcher est à jour (version {current}) — rien à faire.");
                        return Ok(());
                    }
                }
            };

            println!(
                "Application de la version {} dans {}…",
                info.manifest.version,
                dest.display()
            );
            let progress = CliProgress::new();
            update::apply_update_with_progress(&info, &dest, progress.clone()).await?;
            progress.finish();
            println!("Mise à jour appliquée. Redémarrez le launcher pour l'utiliser.");
            Ok(())
        }
    }
}

/// Dossier de l'exécutable courant (installation à mettre à jour).
fn executable_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("chemin de l'exécutable introuvable")?;
    exe.parent()
        .map(PathBuf::from)
        .context("dossier de l'exécutable introuvable")
}
