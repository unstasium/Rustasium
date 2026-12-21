//! Application egui : état global, boucle de messages backend et thème.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use launcher_core::auth::microsoft::MicrosoftAccount;
use launcher_core::instance::Instance;
use launcher_core::instances::{InstanceManager, NewInstance};
use launcher_core::paths::LauncherPaths;
use launcher_core::settings::LauncherSettings;
use launcher_core::update::{self, UpdateInfo};

use crate::backend::{world_backup_root, Backend, Stage, UiMessage};
use crate::i18n::Tr;
use crate::state::{
    AccountView, AddInstanceForm, AddInstanceTab, AppState, DeleteInstanceForm,
    GroupForm, ImportInstanceForm, ImportKind, InstanceAction, InstanceSummary, LoaderChoice,
    Page, PlaySession, RenameInstanceForm, SettingsTab, ToastKind, UpdateView,
};
use crate::ui;

/// Application MCRS.
pub struct LauncherApp {
    /// Backend tokio.
    pub backend: Backend,
    /// Contexte egui (fermeture/redémarrage demandés depuis l'UI).
    pub ctx: egui::Context,
    /// Traducteur courant.
    pub tr: Tr,
    /// Réglages actifs.
    pub settings: LauncherSettings,
    /// Brouillon des réglages édité dans la page Réglages.
    pub settings_draft: LauncherSettings,
    /// Chemin du fichier de réglages.
    pub settings_path: Option<PathBuf>,
    /// Chemins de données résolus.
    pub paths: LauncherPaths,
    /// Gestionnaire multi-instances.
    pub manager: InstanceManager,
    /// État d'interface.
    pub state: AppState,
    /// Instance sélectionnée (courante).
    pub instance: Instance,
    /// Brouillon de l'instance édité dans les pages Réglages/Comptes.
    pub instance_draft: Instance,
    /// Loader choisi dans les réglages d'instance.
    pub loader_choice: LoaderChoice,
    /// Version de loader demandée (`""` = stable la plus récente).
    pub loader_version_draft: String,
    /// Installation du loader en cours.
    pub loader_busy: bool,
    /// Brouillon des arguments JVM de l'instance (texte multiligne).
    pub jvm_args_draft: String,
    /// Brouillon des arguments de jeu (texte multiligne).
    pub game_args_draft: String,
    /// Surcharge `--dir` éventuelle (transmise lors d'un redémarrage).
    pub dir_override: Option<PathBuf>,
    /// Compte Microsoft complet (jeton de rafraîchissement inclus).
    pub ms_account: Option<MicrosoftAccount>,
    /// Avertissements du démarrage.
    pub startup_warnings: Vec<String>,
    /// Instant de la dernière notification.
    pub toast_at: Option<Instant>,
    /// URL du manifeste de mise à jour (`MCRS_UPDATE_URL` ou build).
    pub update_manifest_url: Option<String>,
    /// Mise à jour détectée (avec URL et SHA-256 pour l'application).
    pub update_info: Option<UpdateInfo>,
    /// Vérification demandée par l'utilisateur (notifiée en fin de course).
    pub manual_update_check: bool,
    /// Cache des textures d'icônes d'instances (chargées à la demande).
    pub icon_textures: std::collections::HashMap<PathBuf, Option<egui::TextureHandle>>,
    /// Logo MCRS (icône du projet, embarquée) pour la barre latérale et la
    /// page À propos.
    pub logo: Option<egui::TextureHandle>,
    /// Session de jeu en cours (compteur de temps de jeu).
    pub play_session: Option<PlaySession>,
    /// Instance ciblée par le lancement en cours (avant `GameStarted`).
    pub pending_launch_id: Option<String>,
    /// Fenêtre modale « Paramètres » ouverte (PageDialog Prism).
    pub settings_open: bool,
    /// Catégorie active de la fenêtre Paramètres.
    pub settings_tab: SettingsTab,
    /// Fenêtre « À propos de Prism Launcher » ouverte.
    pub about_open: bool,
    /// Fenêtre d'édition d'instance (`InstanceWindow` Prism) ouverte.
    pub instance_window_open: bool,
    /// Onglet actif du dialogue « Nouvelle instance ».
    pub new_instance_tab: AddInstanceTab,
    /// Filtre de recherche de la console (page Journal).
    pub log_search: String,
    /// Retour à la ligne des lignes du journal (`LogPage` Prism).
    pub log_wrap: bool,
    /// Coloration des lignes du journal par niveau (`LogPage` Prism).
    pub log_colorize: bool,
    /// Filtre local des pages Mods / packs de ressources / shaders.
    pub resource_filter: String,
    /// Fichier sélectionné dans ces pages.
    pub resource_selected: Option<(crate::state::ModsKind, String)>,
    /// Journal sélectionné dans « Autres journaux ».
    pub selected_log_file: Option<String>,
    /// Relancer après l'arrêt demandé depuis la fenêtre d'instance.
    pub restart_after_stop: bool,
    /// Brouillon de version Minecraft (page Version).
    pub version_draft: String,
}

impl LauncherApp {
    /// Construit l'application (réglages, chemins, instance, backend).
    pub fn new(cc: &eframe::CreationContext<'_>, dir_override: Option<PathBuf>) -> Self {
        let mut warnings = Vec::new();
        let settings = LauncherSettings::load().unwrap_or_else(|e| {
            warnings.push(format!("réglages illisibles ({e}) : valeurs par défaut"));
            LauncherSettings::default()
        });
        ui::theme::apply(&cc.egui_ctx, settings.ui_theme);
        launcher_core::proxy::configure(&settings);
        let paths = resolve_paths(&settings, dir_override.as_deref(), &mut warnings);
        let manager = InstanceManager::new(paths.clone());
        let mut summaries = match manager.list() {
            Ok(mut list) => {
                sort_core_summaries(&settings, &mut list);
                list
            }
            Err(e) => {
                warnings.push(format!("liste des instances illisible ({e})"));
                Vec::new()
            }
        };
        if summaries.is_empty() {
            // Compatibilité : crée l'instance historique au premier lancement.
            match Instance::load_or_create(&paths) {
                Ok(_) => match manager.list() {
                    Ok(list) => summaries = list,
                    Err(e) => warnings.push(format!("liste des instances illisible ({e})")),
                },
                Err(e) => warnings.push(format!(
                    "instance indisponible ({e}) : valeurs par défaut en mémoire"
                )),
            }
        }
        let selected_id = summaries.first().map(|summary| summary.id.clone());
        let instance = selected_id
            .as_deref()
            .and_then(|id| manager.load(id).ok())
            .unwrap_or_else(|| {
                warnings.push("aucune instance lisible : valeurs par défaut".to_string());
                Instance::default()
            });
        let backend = match Backend::new(cc.egui_ctx.clone()) {
            Ok(backend) => backend,
            Err(e) => {
                // Sans runtime tokio, l'interface reste utilisable en lecture.
                panic!("impossible de démarrer le runtime du launcher : {e}");
            }
        };

        let instance_draft_version = instance.effective_version();
        let mut state = AppState::default();
        state.set_instances(summaries.iter().map(InstanceSummary::from_core).collect());
        state.selected_instance = selected_id;
        state.instance_notes = instance.notes.clone();

        let mut app = Self {
            backend,
            ctx: cc.egui_ctx.clone(),
            tr: Tr::new(settings.language),
            settings_draft: settings.clone(),
            settings,
            settings_path: LauncherSettings::default_path(),
            paths,
            manager,
            state,
            loader_choice: LoaderChoice::from_instance(&instance.loader),
            loader_version_draft: launcher_core::loader::parse_instance_loader(&instance.loader)
                .map(|(_, version)| version)
                .unwrap_or_default(),
            loader_busy: false,
            jvm_args_draft: instance.jvm_args.join("\n"),
            game_args_draft: instance.game_args.join("\n"),
            dir_override,
            instance_draft: instance.clone(),
            instance,
            ms_account: None,
            startup_warnings: warnings,
            toast_at: None,
            update_manifest_url: update::manifest_url(),
            update_info: None,
            manual_update_check: false,
            icon_textures: std::collections::HashMap::new(),
            logo: load_logo_texture(&cc.egui_ctx),
            play_session: None,
            pending_launch_id: None,
            settings_open: false,
            settings_tab: SettingsTab::Accounts,
            about_open: false,
            instance_window_open: false,
            new_instance_tab: AddInstanceTab::Custom,
            log_search: String::new(),
            log_wrap: true,
            log_colorize: true,
            resource_filter: String::new(),
            resource_selected: None,
            selected_log_file: None,
            restart_after_stop: false,
            version_draft: instance_draft_version,
        };
        app.backend.load_account(app.paths.root().to_path_buf());
        if app.update_manifest_url.is_some() {
            app.check_update(false);
        }
        app.scan_local_mods();
        app.load_content();
        app
    }

    /// Envoie une notification et arme son expiration.
    pub fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.state.toast(kind, text);
        self.toast_at = Some(Instant::now());
    }

    /// Ouvre le dialogue « Nouvelle instance » (page Personnalisé).
    pub fn request_add_instance(&mut self) {
        self.state.add_form = Some(AddInstanceForm::default());
        self.state.import_form = None;
        self.new_instance_tab = AddInstanceTab::Custom;
    }

    /// Ouvre le dialogue « Nouvelle instance » directement sur la page Importer.
    pub fn request_import_instance(&mut self, kind: ImportKind) {
        if self.state.add_form.is_none() {
            self.state.add_form = Some(AddInstanceForm::default());
        }
        self.new_instance_tab = AddInstanceTab::Import;
        self.state.import_form = Some(ImportInstanceForm {
            kind,
            ..ImportInstanceForm::default()
        });
    }

    /// Crée l'instance décrite dans le dialogue (loader compris).
    pub fn submit_add_instance(&mut self) {
        let Some(form) = self.state.add_form.clone() else {
            return;
        };
        if form.busy {
            return;
        }
        if form.mc_version.trim().is_empty() {
            if let Some(form) = &mut self.state.add_form {
                form.error = Some("version Minecraft vide".to_string());
            }
            return;
        }
        let loader = form
            .loader
            .kind()
            .map(|kind| (kind, form.loader_version.clone()));
        let request = NewInstance {
            name: Some(form.suggested_name()),
            mc_version: Some(form.mc_version.trim().to_string()),
            memory_mb: Some(form.memory_mb),
            group: Some(form.group.clone()).filter(|g| !g.trim().is_empty()),
            ..Default::default()
        };
        if let Some(form) = &mut self.state.add_form {
            form.busy = true;
            form.error = None;
        }
        self.backend
            .create_instance(self.paths.clone(), request, loader);
    }

    /// Lance l'import décrit dans le dialogue.
    pub fn submit_import_instance(&mut self) {
        let Some(form) = self.state.import_form.clone() else {
            return;
        };
        if form.busy {
            return;
        }
        let path = form.path.trim();
        if path.is_empty() {
            if let Some(form) = &mut self.state.import_form {
                form.error = Some("chemin source vide".to_string());
            }
            return;
        }
        if let Some(form) = &mut self.state.import_form {
            form.busy = true;
            form.error = None;
        }
        let name = Some(form.name.trim().to_string()).filter(|name| !name.is_empty());
        let mc_version =
            Some(form.mc_version.trim().to_string()).filter(|version| !version.is_empty());
        self.backend.import_instance(
            self.paths.clone(),
            form.kind,
            PathBuf::from(path),
            name,
            mc_version,
        );
    }

    /// Ouvre le dialogue de renommage de l'instance sélectionnée.
    pub fn request_rename_instance(&mut self, id: String) {
        let name = self
            .state
            .instances
            .iter()
            .find(|summary| summary.id == id)
            .map(|summary| summary.name.clone())
            .unwrap_or_default();
        self.state.rename_form = Some(RenameInstanceForm {
            id,
            name,
            error: None,
        });
    }

    /// Valide le renommage.
    pub fn submit_rename_instance(&mut self) {
        let Some(form) = self.state.rename_form.clone() else {
            return;
        };
        if form.name.trim().is_empty() {
            if let Some(form) = &mut self.state.rename_form {
                form.error = Some("nom vide".to_string());
            }
            return;
        }
        self.backend
            .rename_instance(self.paths.clone(), form.id, form.name.trim().to_string());
    }

    /// Demande confirmation avant suppression.
    pub fn request_delete_instance(&mut self, id: String) {
        let name = self
            .state
            .instances
            .iter()
            .find(|summary| summary.id == id)
            .map(|summary| summary.name.clone())
            .unwrap_or_else(|| id.clone());
        self.state.delete_form = Some(DeleteInstanceForm {
            id,
            name,
            error: None,
        });
    }

    /// Supprime définitivement l'instance confirmée.
    pub fn confirm_delete_instance(&mut self) {
        let Some(form) = self.state.delete_form.clone() else {
            return;
        };
        self.backend.delete_instance(self.paths.clone(), form.id);
    }

    /// Duplique une instance (nom « copie »).
    pub fn duplicate_instance(&mut self, id: String) {
        self.backend.duplicate_instance(self.paths.clone(), id);
    }

    /// Exporte l'instance sélectionnée dans `<données>/exports/<id>.zip`.
    pub fn export_instance(&mut self) {
        let Some(id) = self.state.selected_instance.clone() else {
            return;
        };
        self.export_instance_id(id);
    }

    /// Exporte une instance donnée dans `<données>/exports/<id>.zip`.
    pub fn export_instance_id(&mut self, id: String) {
        let dest = self.paths.root().join("exports").join(format!("{id}.zip"));
        self.state.backups_status = self
            .tr
            .t("export_started")
            .replace("{path}", &dest.display().to_string());
        self.backend.export_instance(self.paths.clone(), id, dest);
    }

    /// Exécute une action d'instance (menu contextuel, panneau droit ou
    /// double-clic). Chaque action réutilise le chemin existant.
    pub fn perform_instance_action(&mut self, action: InstanceAction, id: &str) {
        match action {
            InstanceAction::Launch => {
                if self.state.selected_instance.as_deref() != Some(id) {
                    self.select_instance(id);
                }
                self.launch();
            }
            InstanceAction::Stop => {
                self.backend.stop_game();
                self.state.set_stopping();
            }
            InstanceAction::Edit => {
                self.open_instance_window(id);
            }
            InstanceAction::OpenFolder => self.open_instance_folder_for(id),
            InstanceAction::Duplicate => self.duplicate_instance(id.to_string()),
            InstanceAction::Export => self.export_instance_id(id.to_string()),
            InstanceAction::Rename => self.request_rename_instance(id.to_string()),
            InstanceAction::Delete => self.request_delete_instance(id.to_string()),
        }
    }

    /// Ouvre la fenêtre d'édition Prism (`InstanceWindow`) sur le journal.
    pub fn open_instance_window(&mut self, id: &str) {
        if self.state.selected_instance.as_deref() != Some(id) {
            self.select_instance(id);
        }
        if self.state.selected_instance.is_none() {
            return;
        }
        self.instance_window_open = true;
        self.state.page = Page::Logs;
        self.log_search.clear();
        self.load_game_options();
    }

    /// Ferme la fenêtre d'édition en enregistrant les brouillons modifiés.
    pub fn close_instance_window(&mut self) {
        self.instance_window_open = false;
        if self.instance_draft != self.instance || self.instance_draft.notes != self.instance.notes {
            self.instance_draft.notes = self.state.instance_notes.clone();
            self.save_instance_quiet();
        }
    }

    /// Enregistre l'instance sans toast (fermeture de fenêtre).
    pub(crate) fn save_instance_quiet(&mut self) {
        let mut draft = self.instance_draft.clone();
        draft.jvm_args = crate::state::parse_lines(&self.jvm_args_draft);
        draft.game_args = crate::state::parse_lines(&self.game_args_draft);
        draft.notes = self.state.instance_notes.clone();
        if self.state.selected_instance.is_some() {
            draft.id = self.instance.effective_id();
        }
        self.instance_draft = draft.clone();
        self.backend.save_instance(self.paths.clone(), draft);
    }

    /// Ouvre la fenêtre « Paramètres » sur la catégorie demandée.
    pub fn open_settings(&mut self, tab: SettingsTab) {
        self.settings_draft = self.settings.clone();
        self.settings_tab = tab;
        self.settings_open = true;
    }

    /// Annule la fenêtre Paramètres sans appliquer.
    pub fn cancel_settings(&mut self) {
        self.settings_draft = self.settings.clone();
        self.settings_open = false;
    }

    /// Enregistre uniquement les réglages globaux (bouton OK de Prism).
    pub fn save_settings_only(&mut self) {
        let paths = match self.settings_draft.resolve_paths() {
            Ok(paths) => paths,
            Err(e) => {
                self.toast(
                    ToastKind::Error,
                    format!("{} : {e}", self.tr.t("err_settings")),
                );
                return;
            }
        };
        self.paths = paths;
        self.backend
            .save_settings(self.settings_draft.clone(), self.settings_path.clone());
    }

    /// Ouvre le dialogue « Changer le groupe ».
    pub fn request_change_group(&mut self, id: String) {
        let Some(summary) = self.state.instances.iter().find(|s| s.id == id) else {
            return;
        };
        self.state.group_form = Some(GroupForm {
            id,
            instance_name: summary.name.clone(),
            group: summary.group.clone(),
            error: None,
        });
    }

    /// Applique le nouveau groupe à l'instance (écriture instance.json).
    pub fn submit_change_group(&mut self) {
        let Some(form) = self.state.group_form.clone() else {
            return;
        };
        let group = form.group.trim().to_string();
        match self
            .manager
            .update(&form.id, |instance| instance.group = group.clone())
        {
            Ok(instance) => {
                self.state.group_form = None;
                if self.instance.effective_id() == form.id {
                    self.set_current_instance(instance);
                }
                self.refresh_instances();
                self.toast(ToastKind::Success, self.tr.t("prism_group_changed"));
            }
            Err(e) => {
                if let Some(form) = &mut self.state.group_form {
                    form.error = Some(e.to_string());
                }
            }
        }
    }

    /// Crée un raccourci `.desktop` pour lancer l'instance (CLI `launcher`).
    pub fn create_instance_shortcut(&mut self, id: &str) {
        let name = self
            .state
            .instances
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| id.to_string());
        let Some(applications) = std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".local/share/applications"))
        else {
            self.toast(ToastKind::Error, self.tr.t("prism_shortcut_failed"));
            return;
        };
        let _ = std::fs::create_dir_all(&applications);
        let cli = std::env::current_exe()
            .ok()
            .and_then(|exe| {
                let dir = exe.parent()?;
                let candidate = dir.join(if cfg!(windows) { "launcher.exe" } else { "launcher" });
                candidate.is_file().then_some(candidate)
            })
            .unwrap_or_else(|| PathBuf::from("launcher"));
        let exec = format!(
            "{} --dir {} run --instance {} --offline",
            shell_quote(&cli.display().to_string()),
            shell_quote(&self.paths.root().display().to_string()),
            shell_quote(id)
        );
        let safe_id: String = id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nComment=Launch {name}\nExec={exec}\nTerminal=false\nCategories=Game;\n"
        );
        let path = applications.join(format!("prism-{safe_id}.desktop"));
        match std::fs::write(&path, desktop) {
            Ok(()) => self.toast(ToastKind::Success, self.tr.t("prism_shortcut_created")),
            Err(_) => self.toast(ToastKind::Error, self.tr.t("prism_shortcut_failed")),
        }
    }

    /// Ouvre le dossier racine d'une instance (action « Dossier » Prism).
    pub fn open_instance_folder_for(&mut self, id: &str) {
        if self.manager.load(id).is_err() {
            self.toast(
                ToastKind::Error,
                format!("instance « {id} » introuvable"),
            );
            return;
        }
        self.open_folder(self.paths.instance_dir_for(id));
    }

    /// Démarre le compteur de temps de jeu pour l'instance lancée.
    fn start_play_session(&mut self, id: String) {
        let base = self
            .state
            .play_seconds(&id)
            .unwrap_or_else(|| {
                if self.instance.effective_id() == id {
                    self.instance.play_seconds
                } else {
                    0
                }
            });
        self.play_session = Some(PlaySession::new(id, base, Instant::now()));
    }

    /// Enregistre le total de temps de jeu dans l'état, l'instance en mémoire
    /// et `instance.json`.
    fn persist_play_total(&mut self, id: &str, total: u64) {
        self.state.set_play_seconds(id, total);
        if self.instance.effective_id() == id {
            self.instance.play_seconds = total;
            self.instance_draft.play_seconds = total;
        }
        let _ = self
            .manager
            .update(id, |instance| instance.play_seconds = total);
    }

    /// Persiste la session en cours (périodiquement tant que le moteur
    /// tourne, et toujours lors de `force`).
    fn flush_play_session(&mut self, force: bool) {
        let Some(session) = self.play_session.as_ref() else {
            return;
        };
        let now = Instant::now();
        let total = session.live_total(now);
        let should_flush = force
            || (total != session.last_saved_seconds
                && now.saturating_duration_since(session.last_flush) >= Duration::from_secs(30));
        if !should_flush {
            return;
        }
        let id = session.instance_id.clone();
        if let Some(session) = self.play_session.as_mut() {
            session.last_saved_seconds = total;
            session.last_flush = now;
        }
        self.persist_play_total(&id, total);
    }

    /// Termine la session de jeu et enregistre définitivement son temps,
    /// la date du dernier lancement et la durée de la session (Prism).
    fn finish_play_session(&mut self) {
        self.flush_play_session(true);
        let Some(session) = self.play_session.take() else {
            return;
        };
        let now = Instant::now();
        let total = session.live_total(now);
        let session_secs = total.saturating_sub(session.base_seconds);
        let id = session.instance_id;
        let timestamp = launcher_core::instance::now_unix();
        self.state.set_play_seconds(&id, total);
        if self.instance.effective_id() == id {
            self.instance.play_seconds = total;
            self.instance.last_played = timestamp;
            self.instance.last_session_seconds = session_secs;
            self.instance_draft.play_seconds = total;
        }
        let _ = self.manager.update(&id, |instance| {
            instance.play_seconds = total;
            instance.last_played = timestamp;
            instance.last_session_seconds = session_secs;
        });
    }

    /// Temps de jeu affiché pour une instance (inclut la session en cours).
    pub fn displayed_play_seconds(&self, id: &str) -> u64 {
        if let Some(session) = &self.play_session {
            if session.instance_id == id {
                return session.live_total(Instant::now());
            }
        }
        self.state.play_seconds(id).unwrap_or_else(|| {
            if self.instance.effective_id() == id {
                self.instance.play_seconds
            } else {
                0
            }
        })
    }

    /// Sélectionne une instance et recharge ses données.
    pub fn select_instance(&mut self, id: &str) {
        let changed = self.state.selected_instance.as_deref() != Some(id);
        if !self.state.select_instance(id) {
            return;
        }
        match self.manager.load(id) {
            Ok(instance) => {
                self.set_current_instance(instance);
                if changed {
                    self.state.game_options.reset_for_instance();
                    self.reset_content_and_load();
                } else {
                    self.load_content();
                }
                self.scan_local_mods();
            }
            Err(e) => self.toast(ToastKind::Error, e.to_string()),
        }
    }

    /// Installe le loader choisi dans les réglages de l'instance.
    pub fn apply_loader_change(&mut self) {
        if self.loader_busy {
            return;
        }
        let id = self.instance.effective_id();
        match self.loader_choice.kind() {
            Some(kind) => {
                self.loader_busy = true;
                self.backend.install_instance_loader(
                    self.paths.clone(),
                    id,
                    kind,
                    self.loader_version_draft.clone(),
                );
            }
            None => {
                self.instance_draft.loader = "vanilla".to_string();
                self.backend
                    .update_instance(self.paths.clone(), self.instance_draft.clone());
            }
        }
    }

    /// Remplace l'instance courante et synchronise tous les brouillons.
    pub fn set_current_instance(&mut self, instance: Instance) {
        self.state.selected_instance = Some(instance.effective_id());
        self.state.instance_notes = instance.notes.clone();
        self.loader_choice = LoaderChoice::from_instance(&instance.loader);
        self.loader_version_draft = launcher_core::loader::parse_instance_loader(&instance.loader)
            .map(|(_, version)| version)
            .unwrap_or_default();
        self.jvm_args_draft = instance.jvm_args.join("\n");
        self.game_args_draft = instance.game_args.join("\n");
        self.version_draft = instance.effective_version();
        self.instance_draft = instance.clone();
        self.instance = instance;
    }

    /// Applique les réglages enregistrés et recharge ce qui en dépend.
    pub fn apply_saved_settings(&mut self) {
        self.settings = self.settings_draft.clone();
        launcher_core::proxy::configure(&self.settings);
        self.tr = Tr::new(self.settings.language);
        let mut warnings = Vec::new();
        self.paths = resolve_paths(&self.settings, None, &mut warnings);
        self.manager = InstanceManager::new(self.paths.clone());
        self.refresh_instances();
        for warning in warnings {
            self.toast(ToastKind::Warning, warning);
        }
        self.backend.load_account(self.paths.root().to_path_buf());
        self.scan_local_mods();
    }

    /// Reconstruit la liste d'instances depuis le gestionnaire et recharge
    /// l'instance sélectionnée.
    pub fn refresh_instances(&mut self) {
        let previous_selected = self.state.selected_instance.clone();
        match self.manager.list() {
            Ok(mut list) => {
                sort_core_summaries(&self.settings, &mut list);
                self.state
                    .set_instances(list.iter().map(InstanceSummary::from_core).collect());
                if let Some(id) = self.state.selected_instance.clone() {
                    match self.manager.load(&id) {
                        Ok(instance) => self.set_current_instance(instance),
                        Err(e) => self.state.instance_error = Some(e.to_string()),
                    }
                }
            }
            Err(e) => {
                self.state.instance_error = Some(e.to_string());
                self.toast(ToastKind::Error, e.to_string());
            }
        }
        if self.state.selected_instance.is_none() {
            self.state.content.reset_for_instance();
            self.state.game_options.reset_for_instance();
        } else if previous_selected != self.state.selected_instance {
            self.state.game_options.reset_for_instance();
            self.reset_content_and_load();
        } else {
            self.load_content();
        }
    }

    /// Rescanne mods et packs de l'instance courante.
    pub fn scan_local_mods(&mut self) {
        self.state.mods.local_busy = true;
        self.backend
            .scan_local_mods(self.instance.game_dir(&self.paths));
    }

    /// Charge (et met en cache) la texture d'icône d'une instance.
    ///
    /// Retourne `None` si le fichier est absent, illisible ou n'est pas une
    /// image décodable (PNG/JPEG/WebP) : l'interface retombe alors sur les
    /// initiales.
    pub fn icon_texture(
        &mut self,
        ctx: &egui::Context,
        path: &std::path::Path,
    ) -> Option<egui::TextureHandle> {
        if let Some(cached) = self.icon_textures.get(path) {
            return cached.clone();
        }
        let texture = load_icon_texture(ctx, path);
        self.icon_textures
            .insert(path.to_path_buf(), texture.clone());
        texture
    }

    /// Recharge en arrière-plan le contenu de l'instance sélectionnée
    /// (mondes, sauvegardes ZIP, captures d'écran et serveurs).
    pub fn load_content(&mut self) {
        let Some(id) = self.state.selected_instance.clone() else {
            self.state.content.reset_for_instance();
            return;
        };
        self.state.content.begin_load();
        let game_dir = self.instance.game_dir(&self.paths);
        let backup_root = world_backup_root(&self.paths, &id);
        self.backend.load_content(id, game_dir, backup_root);
    }

    /// Réinitialise l'état de contenu (changement d'instance) puis recharge.
    pub fn reset_content_and_load(&mut self) {
        self.state.content.reset_for_instance();
        self.load_content();
    }

    /// Rafraîchit le contenu depuis les boutons « Actualiser » des pages.
    pub fn refresh_content(&mut self) {
        self.state.content.action_error = None;
        self.state.content.status.clear();
        self.load_content();
    }

    /// Chemin du fichier `options.txt` de l'instance courante.
    pub fn game_options_path(&self) -> PathBuf {
        self.instance.game_dir(&self.paths).join("options.txt")
    }

    /// Charge en arrière-plan les options du jeu de l'instance courante.
    pub fn load_game_options(&mut self) {
        if self.state.selected_instance.is_none() {
            self.state.game_options.reset_for_instance();
            return;
        }
        let path = self.game_options_path();
        self.state.game_options.begin_load(path);
        let game_dir = self.instance.game_dir(&self.paths);
        self.backend.load_game_options(game_dir);
    }

    /// Recharge les options du jeu depuis le bouton « Actualiser ».
    pub fn refresh_game_options(&mut self) {
        self.state.game_options.status.clear();
        self.state.game_options.error = None;
        self.load_game_options();
    }

    /// Valide et envoie l'enregistrement des options du jeu.
    ///
    /// Le backend relit toujours `options.txt` avant d'appliquer le
    /// formulaire : les options inconnues et lignes brutes sont préservées.
    pub fn save_game_options(&mut self) {
        if self.state.game_options.is_busy() || self.state.selected_instance.is_none() {
            return;
        }
        let form = self.state.game_options.form.clone();
        if let Err(key) = form.validate() {
            self.state.game_options.error = Some(self.tr.t(key).to_string());
            return;
        }
        self.state.game_options.begin_save();
        let game_dir = self.instance.game_dir(&self.paths);
        self.backend.save_game_options(game_dir, form);
    }

    /// Sauvegarde un monde de l'instance courante en archive ZIP.
    pub fn backup_world(&mut self, world: String) {
        self.state.content.status.clear();
        self.state.content.action_error = None;
        self.state.content.loading = true;
        let game_dir = self.instance.game_dir(&self.paths);
        let backup_root = world_backup_root(&self.paths, &self.instance.effective_id());
        self.backend.backup_world(game_dir, backup_root, world);
    }

    /// Restaure une sauvegarde ZIP dans le monde correspondant.
    pub fn restore_world_backup(&mut self, world: String, backup_path: PathBuf) {
        self.state.content.status.clear();
        self.state.content.action_error = None;
        self.state.content.loading = true;
        let game_dir = self.instance.game_dir(&self.paths);
        self.backend.restore_world_backup(game_dir, backup_path, world);
    }

    /// Supprime définitivement un monde (après confirmation).
    pub fn delete_world(&mut self, world: String) {
        self.state.content.status.clear();
        self.state.content.action_error = None;
        self.state.content.loading = true;
        let game_dir = self.instance.game_dir(&self.paths);
        self.backend.delete_world(game_dir, world);
    }

    /// Supprime une sauvegarde ZIP de monde (après confirmation).
    pub fn delete_world_backup(&mut self, backup_path: PathBuf) {
        self.state.content.status.clear();
        self.state.content.action_error = None;
        self.state.content.loading = true;
        let backup_root = world_backup_root(&self.paths, &self.instance.effective_id());
        self.backend.delete_world_backup(backup_path, backup_root);
    }

    /// Supprime une capture d'écran.
    pub fn delete_screenshot(&mut self, file_name: String) {
        self.state.content.status.clear();
        self.state.content.action_error = None;
        self.state.content.loading = true;
        let game_dir = self.instance.game_dir(&self.paths);
        self.backend.delete_screenshot(game_dir, file_name);
    }

    /// Valide et envoie l'ajout d'un serveur depuis le formulaire.
    pub fn submit_add_server(&mut self) {
        match self.state.content.add_server_form.validate() {
            Ok((name, ip)) => {
                self.state.content.add_server_form.error = None;
                self.state.content.add_server_pending = true;
                self.state.content.status.clear();
                self.state.content.action_error = None;
                self.state.content.loading = true;
                let game_dir = self.instance.game_dir(&self.paths);
                self.backend.add_server(game_dir, name, ip);
            }
            Err(key) => {
                self.state.content.add_server_form.error = Some(self.tr.t(key).to_string());
            }
        }
    }

    /// Supprime le serveur visible à l'index donné.
    pub fn delete_server(&mut self, index: usize) {
        self.state.content.status.clear();
        self.state.content.action_error = None;
        self.state.content.loading = true;
        let game_dir = self.instance.game_dir(&self.paths);
        self.backend.remove_server(game_dir, index);
    }

    /// Enregistre les réglages et l'instance (brouillons).
    pub fn save_all(&mut self) {
        self.instance_draft.jvm_args = crate::state::parse_lines(&self.jvm_args_draft);
        self.instance_draft.game_args = crate::state::parse_lines(&self.game_args_draft);
        self.instance_draft.notes = self.state.instance_notes.clone();
        if self.state.selected_instance.is_some() {
            self.instance_draft.id = self.instance.effective_id();
        }
        let paths = match self.settings_draft.resolve_paths() {
            Ok(paths) => paths,
            Err(e) => {
                self.toast(
                    ToastKind::Error,
                    format!("{} : {e}", self.tr.t("err_settings")),
                );
                return;
            }
        };
        self.backend.save_settings_and_instance(
            self.settings_draft.clone(),
            self.settings_path.clone(),
            self.instance_draft.clone(),
            paths,
        );
    }

    /// Enregistre le pseudo hors ligne de l'instance (page Comptes).
    pub fn save_instance(&mut self) {
        self.backend
            .save_instance(self.paths.clone(), self.instance_draft.clone());
    }

    /// Ouvre un dossier dans le gestionnaire de fichiers du système.
    pub fn open_folder(&mut self, path: PathBuf) {
        #[cfg(target_os = "windows")]
        let result = std::process::Command::new("explorer").arg(&path).spawn();
        #[cfg(target_os = "macos")]
        let result = std::process::Command::new("open").arg(&path).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let result = std::process::Command::new("xdg-open").arg(&path).spawn();

        match result {
            Ok(_) => self.toast(ToastKind::Info, self.tr.t("folder_opened")),
            Err(e) => self.toast(
                ToastKind::Error,
                format!("{} : {e}", self.tr.t("folder_open_failed")),
            ),
        }
    }

    /// Ouvre le dossier de jeu de l'instance courante.
    pub fn open_instance_folder(&mut self) {
        let dir = self.instance.game_dir(&self.paths);
        self.open_folder(dir);
    }

    /// Redémarre le launcher après application d'une mise à jour.
    pub fn restart_launcher(&mut self) {
        let Ok(exe) = std::env::current_exe() else {
            self.toast(ToastKind::Error, self.tr.t("folder_open_failed"));
            return;
        };
        let mut command = std::process::Command::new(exe);
        if let Some(dir) = &self.dir_override {
            command.arg("--dir").arg(dir);
        }
        match command.spawn() {
            Ok(_) => {
                self.backend.shutdown();
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => self.toast(
                ToastKind::Error,
                format!("{} : {e}", self.tr.t("err_launch")),
            ),
        }
    }

    /// Vérifie les mises à jour ; `manual` affiche un retour à l'utilisateur.
    pub fn check_update(&mut self, manual: bool) {
        let Some(url) = self.update_manifest_url.clone() else {
            if manual {
                self.toast(ToastKind::Warning, self.tr.t("update_no_url"));
            }
            return;
        };
        self.manual_update_check = manual;
        self.state.update_busy = true;
        self.state.update_error = None;
        self.backend
            .check_update(env!("CARGO_PKG_VERSION").to_string(), url);
    }

    /// Applique la mise à jour détectée dans le dossier de l'exécutable.
    pub fn apply_update(&mut self) {
        let Some(info) = self.update_info.take() else {
            return;
        };
        self.state.update_busy = true;
        self.state.update_progress.reset();
        self.state.update_error = None;
        self.state.update_applied = false;
        self.backend
            .apply_update(info, update_destination(&self.paths));
    }

    /// Bandeau de mise à jour affiché sous la barre d'outils.
    pub fn update_banner(&self, ui: &mut egui::Ui, apply: &mut bool) {
        let tr = self.tr;
        if let Some(view) = &self.state.update_available {
            ui.horizontal(|ui| {
                let text = tr.t("update_available").replace("{version}", &view.version);
                ui.colored_label(ui::WARNING(), text)
                    .on_hover_text(view.notes.clone().unwrap_or_default());
                if let Some(size) = view.size {
                    ui.label(
                        egui::RichText::new(crate::state::InstallProgress::human_bytes(size))
                            .small()
                            .weak(),
                    );
                }
                if self.state.update_busy {
                    let progress = &self.state.update_progress;
                    ui.add(
                        egui::ProgressBar::new(progress.fraction())
                            .desired_width(180.0)
                            .show_percentage(),
                    );
                    let message = if progress.message.is_empty() {
                        tr.t("update_downloading").to_string()
                    } else {
                        progress.message.clone()
                    };
                    ui.label(egui::RichText::new(message).small().weak());
                } else {
                    if ui.button(tr.t("btn_update")).clicked() {
                        *apply = true;
                    }
                    if let Some(date) = &view.date {
                        ui.label(egui::RichText::new(date).small().weak());
                    }
                }
            });
        } else if self.state.update_busy {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(tr.t("update_checking"));
            });
        }

        if self.state.update_applied {
            ui.colored_label(ui::SUCCESS(), tr.t("update_restart"));
        } else if let Some(error) = &self.state.update_error {
            if !self.state.update_busy && self.update_info.is_some() {
                ui.colored_label(ui::ERROR(), format!("{} : {error}", tr.t("err_update")));
            }
        }
    }

    /// Lance le moteur Rust `minecraft_rs` pour l'instance courante.
    pub fn launch(&mut self) {
        if self.state.phase.is_active() {
            return;
        }
        if self.state.selected_instance.is_none() {
            self.toast(ToastKind::Warning, self.tr.t("no_instance_selected"));
            return;
        }
        self.state.progress.reset();
        self.state.launch_warnings.clear();
        self.state.console.push_system(format!(
            "=== lancement du moteur Rust pour {} ({} · {}) ===",
            self.instance.name,
            self.instance.effective_version(),
            self.instance.loader
        ));
        self.state.set_stage(Stage::Launch.key());
        self.state.page = Page::Logs;
        if self.settings.show_console {
            self.instance_window_open = true;
        }
        self.pending_launch_id = Some(self.instance.effective_id());
        // Le moteur Rust n'utilise ni compte Microsoft, ni JRE, ni manifeste.
        self.backend.launch(
            self.paths.clone(),
            self.instance.clone(),
            self.settings.clone(),
            None,
        );
    }

    /// Zone centrale : uniquement la grille d'instances Prism. Les pages
    /// d'instance s'ouvrent dans la fenêtre d'édition et les pages globales
    /// dans des fenêtres modales, comme dans Prism Launcher.
    pub fn main_panel(&mut self, ui: &mut egui::Ui) {
        self.instances_page(ui);
    }

    /// Raccourcis clavier Prism : Ctrl+N, Ctrl+I, Ctrl+K, Ctrl+G, Ctrl+D,
    /// Ctrl+, Suppr, F5, Échap.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut add = false;
        let mut edit = false;
        let mut kill = false;
        let mut group = false;
        let mut copy = false;
        let mut delete = false;
        let mut settings = false;
        let mut update = false;
        let mut escape = false;
        ctx.input(|input| {
            let command = input.modifiers.command;
            add = command && input.key_pressed(egui::Key::N);
            edit = command && input.key_pressed(egui::Key::I);
            kill = command && input.key_pressed(egui::Key::K);
            group = command && input.key_pressed(egui::Key::G);
            copy = command && input.key_pressed(egui::Key::D);
            delete = input.key_pressed(egui::Key::Delete)
                || input.key_pressed(egui::Key::Backspace);
            settings = command && input.key_pressed(egui::Key::Comma);
            update = input.key_pressed(egui::Key::F5);
            escape = input.key_pressed(egui::Key::Escape);
        });
        let selected = self.state.selected_instance.clone();
        if add {
            self.request_add_instance();
        }
        if edit {
            if let Some(id) = &selected {
                self.open_instance_window(id);
            }
        }
        if kill && self.state.phase.is_active() {
            self.backend.stop_game();
            self.state.set_stopping();
        }
        if group {
            if let Some(id) = selected.clone() {
                self.request_change_group(id);
            }
        }
        if copy {
            if let Some(id) = selected.clone() {
                self.duplicate_instance(id);
            }
        }
        if delete
            && selected.is_some()
            && self.state.add_form.is_none()
            && self.state.rename_form.is_none()
            && self.state.group_form.is_none()
        {
            if let Some(id) = selected.clone() {
                self.request_delete_instance(id);
            }
        }
        if settings {
            self.open_settings(SettingsTab::Launcher);
        }
        if update {
            self.check_update(true);
        }
        if escape {
            if self.state.add_form.is_some() {
                self.state.add_form = None;
                self.state.import_form = None;
            } else if self.settings_open {
                self.cancel_settings();
            } else if self.state.rename_form.is_some() {
                self.state.rename_form = None;
            } else if self.state.group_form.is_some() {
                self.state.group_form = None;
            } else if self.state.icon_form.is_some() {
                self.state.icon_form = None;
            } else if self.instance_window_open {
                self.close_instance_window();
            } else {
                self.state.instance_search.clear();
            }
        }
    }

    /// Traite les messages du backend.
    pub fn poll(&mut self) {
        for message in self.backend.drain() {
            self.apply_message(message);
        }
    }

    fn apply_message(&mut self, message: UiMessage) {
        match message {
            UiMessage::Stage(stage) => {
                self.state.set_stage(stage.key());
            }
            UiMessage::Progress(event) => {
                self.state.apply_progress(&event);
            }
            UiMessage::InstallDone(Ok(report)) => {
                let text = self
                    .tr
                    .t("install_done")
                    .replace("{files}", &report.files_downloaded.to_string())
                    .replace(
                        "{size}",
                        &crate::state::InstallProgress::human_bytes(report.bytes_downloaded),
                    );
                self.state.console.push_system(text.clone());
                self.toast(ToastKind::Success, text);
            }
            UiMessage::InstallDone(Err(e)) => {
                self.state.set_failed(e.clone());
                self.toast(ToastKind::Error, e);
            }
            UiMessage::GameStarted(pid) => {
                self.state.set_running(pid);
                let id = self
                    .pending_launch_id
                    .take()
                    .unwrap_or_else(|| self.instance.effective_id());
                self.start_play_session(id);
                let text = self.tr.t("game_started").replace("{pid}", &pid.to_string());
                self.state.console.push_system(text);
            }
            UiMessage::Game(event) => match event {
                launcher_core::launch::GameEvent::Line(line) => {
                    self.state.console.push(line);
                }
                launcher_core::launch::GameEvent::Exited(code) => {
                    self.finish_play_session();
                    self.state.set_finished(code);
                    let text = self
                        .tr
                        .t("game_exited")
                        .replace("{code}", &code.to_string());
                    self.state.console.push_system(text.clone());
                    if self.restart_after_stop {
                        self.restart_after_stop = false;
                        self.launch();
                    } else {
                        self.toast(ToastKind::Info, text);
                    }
                }
                launcher_core::launch::GameEvent::Error(e) => {
                    self.finish_play_session();
                    self.state.set_failed(e.clone());
                    self.toast(ToastKind::Error, e);
                }
            },
            UiMessage::JavaReady(Ok(view)) => {
                self.state.java = Some(view);
            }
            UiMessage::JavaReady(Err(e)) => {
                self.toast(ToastKind::Warning, e);
            }
            UiMessage::LaunchFailed(e) => {
                self.pending_launch_id = None;
                self.finish_play_session();
                self.state.set_failed(e.clone());
                self.toast(
                    ToastKind::Error,
                    format!("{} : {e}", self.tr.t("err_launch")),
                );
            }
            UiMessage::MsDeviceCode(Ok(view)) => {
                self.state.ms_device = Some(view);
                self.state.ms_busy = true;
                self.state.ms_error = None;
            }
            UiMessage::MsDeviceCode(Err(e)) => {
                self.state.ms_busy = false;
                self.state.ms_error = Some(e);
            }
            UiMessage::MsSignedIn(account) => {
                self.state.account = Some(AccountView {
                    name: account.name.clone(),
                    uuid: account.uuid.clone(),
                    xuid: account.xuid.clone(),
                });
                self.ms_account = Some(*account);
                self.state.ms_busy = false;
                self.state.ms_device = None;
                self.state.use_microsoft = true;
                let name = self
                    .state
                    .account
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                let text = self.tr.t("connected_as").replace("{name}", &name);
                self.toast(ToastKind::Success, text);
            }
            UiMessage::AccountLoaded(account, location) => {
                self.state.account = account.as_ref().map(|account| AccountView {
                    name: account.name.clone(),
                    uuid: account.uuid.clone(),
                    xuid: account.xuid.clone(),
                });
                self.ms_account = account.map(|account| *account);
                self.state.account_storage = location.map(|l| l.label().to_string());
                if self.state.account.is_none() {
                    self.state.use_microsoft = false;
                }
            }
            UiMessage::MsStorage(location, warning) => {
                self.state.account_storage = Some(location.label().to_string());
                self.state.account_warning = warning.clone();
                if let Some(warning) = warning {
                    self.toast(ToastKind::Warning, warning);
                }
            }
            UiMessage::MsError(e) => {
                self.state.ms_busy = false;
                self.state.ms_device = None;
                self.state.ms_error = Some(e.clone());
                self.toast(
                    ToastKind::Error,
                    format!("{} : {e}", self.tr.t("err_account")),
                );
            }
            UiMessage::InstancesLoaded(Ok(list)) => {
                self.state.instances_busy = false;
                self.state
                    .set_instances(list.iter().map(InstanceSummary::from_core).collect());
                self.refresh_instances();
            }
            UiMessage::InstancesLoaded(Err(e)) => {
                self.state.instances_busy = false;
                self.state.instance_error = Some(e.clone());
                self.toast(ToastKind::Error, e);
            }
            UiMessage::InstanceOpened(Ok(instance)) => {
                self.set_current_instance(instance);
                self.state.game_options.reset_for_instance();
                self.reset_content_and_load();
                self.scan_local_mods();
            }
            UiMessage::InstanceOpened(Err(e)) => {
                self.state.instance_error = Some(e.clone());
                self.toast(ToastKind::Error, e);
            }
            UiMessage::InstanceCreated(Ok(instance)) => {
                let is_add = self.state.add_form.take().is_some();
                self.state.import_form = None;
                self.state.instances_busy = false;
                self.state.content.reset_for_instance();
                self.state.game_options.reset_for_instance();
                self.state.selected_instance = Some(instance.effective_id());
                self.refresh_instances();
                self.set_current_instance(instance);
                self.scan_local_mods();
                let text = if is_add {
                    self.tr.t("instance_created")
                } else {
                    self.tr.t("instance_duplicated")
                };
                self.toast(ToastKind::Success, text);
            }
            UiMessage::InstanceCreated(Err(e)) => {
                self.state.instances_busy = false;
                if let Some(form) = &mut self.state.add_form {
                    form.busy = false;
                    form.error = Some(e.clone());
                }
                self.toast(ToastKind::Error, e);
            }
            UiMessage::InstanceUpdated(Ok(instance)) => {
                self.loader_busy = false;
                let same = instance.effective_id() == self.instance.effective_id();
                self.refresh_instances();
                if same {
                    self.set_current_instance(instance);
                }
                self.toast(ToastKind::Success, self.tr.t("instance_saved"));
            }
            UiMessage::InstanceUpdated(Err(e)) => {
                self.loader_busy = false;
                self.toast(ToastKind::Error, e);
            }
            UiMessage::InstanceRenamed(Ok(id)) => {
                self.state.rename_form = None;
                self.refresh_instances();
                if let Some(instance) = self.manager.load(&id).ok() {
                    self.set_current_instance(instance);
                }
                self.toast(ToastKind::Success, self.tr.t("instance_renamed"));
            }
            UiMessage::InstanceRenamed(Err(e)) => {
                if let Some(form) = &mut self.state.rename_form {
                    form.error = Some(e.clone());
                }
                self.toast(ToastKind::Error, e);
            }
            UiMessage::InstanceDeleted(Ok(id)) => {
                self.state.delete_form = None;
                if self.state.selected_instance.as_deref() == Some(id.as_str()) {
                    self.state.selected_instance = None;
                }
                if self
                    .play_session
                    .as_ref()
                    .is_some_and(|session| session.instance_id == id)
                {
                    self.play_session = None;
                }
                self.refresh_instances();
                self.toast(ToastKind::Success, self.tr.t("instance_deleted"));
            }
            UiMessage::InstanceDeleted(Err(e)) => {
                if let Some(form) = &mut self.state.delete_form {
                    form.error = Some(e.clone());
                }
                self.toast(ToastKind::Error, e);
            }
            UiMessage::InstanceExported(Ok(path)) => {
                self.state.backups_status =
                    format!("{} : {}", self.tr.t("instance_exported"), path.display());
                let text = self
                    .tr
                    .t("exported_to")
                    .replace("{path}", &path.display().to_string());
                self.toast(ToastKind::Success, text);
            }
            UiMessage::InstanceExported(Err(e)) => {
                self.state.backups_status = self.tr.t("export_failed").replace("{error}", &e);
                self.toast(ToastKind::Error, e);
            }
            UiMessage::InstanceImported(Ok(instance)) => {
                self.state.import_form = None;
                self.state.add_form = None;
                self.state.content.reset_for_instance();
                self.state.game_options.reset_for_instance();
                self.state.selected_instance = Some(instance.effective_id());
                self.refresh_instances();
                self.set_current_instance(instance);
                self.scan_local_mods();
                self.toast(ToastKind::Success, self.tr.t("instance_imported"));
            }
            UiMessage::InstanceImported(Err(e)) => {
                if let Some(form) = &mut self.state.import_form {
                    form.busy = false;
                    form.error = Some(e.clone());
                }
                if let Some(form) = &mut self.state.add_form {
                    form.busy = false;
                    form.error = Some(e.clone());
                }
                self.toast(ToastKind::Error, e);
            }
            UiMessage::PrismImported(Ok(report)) => {
                self.state.import_form = None;
                self.state.add_form = None;
                let imported = report.imported.len();
                let skipped = report.skipped.len();
                let details = report
                    .skipped
                    .iter()
                    .take(4)
                    .map(|skip| format!("{} : {}", skip.name, skip.reason))
                    .collect::<Vec<_>>()
                    .join(" · ");
                if let Some(first) = report.imported.first() {
                    self.state.content.reset_for_instance();
                    self.state.game_options.reset_for_instance();
                    self.state.selected_instance = Some(first.id.clone());
                }
                self.refresh_instances();
                self.scan_local_mods();
                let text = self
                    .tr
                    .t("import_bulk_done")
                    .replace("{count}", &imported.to_string())
                    .replace("{skipped}", &skipped.to_string());
                if !details.is_empty() {
                    self.state.backups_status = format!("{text} — {details}");
                }
                let kind = if skipped > 0 {
                    ToastKind::Warning
                } else {
                    ToastKind::Success
                };
                self.toast(kind, text);
            }
            UiMessage::PrismImported(Err(e)) => {
                if let Some(form) = &mut self.state.import_form {
                    form.busy = false;
                    form.error = Some(e.clone());
                }
                if let Some(form) = &mut self.state.add_form {
                    form.busy = false;
                    form.error = Some(e.clone());
                }
                self.toast(ToastKind::Error, e);
            }
            UiMessage::ModSearch(result) => {
                self.state.mods.busy = false;
                match result {
                    Ok(items) => {
                        self.state.mods.results = items;
                        self.state.mods.error = None;
                    }
                    Err(e) => {
                        self.state.mods.error = Some(e.clone());
                        self.toast(ToastKind::Error, e);
                    }
                }
            }
            UiMessage::ModVersions(project_id, result) => {
                self.state.mods.busy = false;
                match result {
                    Ok(versions) => {
                        self.state.mods.versions_for = Some(project_id);
                        self.state.mods.versions = versions;
                        self.state.mods.error = None;
                    }
                    Err(e) => {
                        self.state.mods.error = Some(e.clone());
                        self.toast(ToastKind::Error, e);
                    }
                }
            }
            UiMessage::LocalMods(result) => {
                self.state.mods.local_busy = false;
                match result {
                    Ok(snapshot) => {
                        self.state.mods.local = snapshot;
                    }
                    Err(e) => {
                        self.state.mods.error = Some(e.clone());
                    }
                }
            }
            UiMessage::ModAction(result) => {
                self.state.mods.busy = false;
                match result {
                    Ok(text) => {
                        self.state.mods.status = text.clone();
                        self.state.mods.error = None;
                        self.toast(ToastKind::Success, text);
                    }
                    Err(e) => {
                        self.state.mods.error = Some(e.clone());
                        self.toast(ToastKind::Error, e);
                    }
                }
                self.scan_local_mods();
            }
            UiMessage::ModsUpdated(result) => {
                self.state.mods.busy = false;
                match result {
                    Ok(text) => {
                        self.state.mods.status = text.clone();
                        self.state.mods.error = None;
                        self.toast(ToastKind::Success, text);
                    }
                    Err(e) => {
                        self.state.mods.error = Some(e.clone());
                        self.toast(ToastKind::Error, e);
                    }
                }
                self.scan_local_mods();
            }
            UiMessage::ContentLoaded(result) => match result {
                Ok(snapshot) => {
                    let current = self.state.selected_instance.as_deref();
                    if snapshot.instance_id.is_empty()
                        || current == Some(snapshot.instance_id.as_str())
                    {
                        self.state.content.apply_loaded(Ok(snapshot));
                    }
                }
                Err(e) => {
                    self.state.content.apply_loaded(Err(e.clone()));
                    self.toast(ToastKind::Error, e);
                }
            },
            UiMessage::ContentActionDone(result) => {
                match result {
                    Ok(text) => {
                        self.state.content.apply_action(Ok(text.clone()));
                        self.toast(ToastKind::Success, text);
                    }
                    Err(e) => {
                        self.state.content.apply_action(Err(e.clone()));
                        self.toast(ToastKind::Error, e);
                    }
                }
                self.load_content();
            }
            UiMessage::GameOptionsLoaded(result) => match result {
                Ok(snapshot) => {
                    // Ignore une réponse obsolète (instance changée entre-temps).
                    if snapshot.path == self.game_options_path() {
                        self.state.game_options.apply_loaded(Ok(snapshot));
                    }
                }
                Err(e) => {
                    if self.state.game_options.loading {
                        self.state.game_options.apply_loaded(Err(e));
                    }
                }
            },
            UiMessage::GameOptionsSaved(result) => match result {
                Ok(text) => {
                    self.state.game_options.apply_saved(Ok(text.clone()));
                    self.toast(ToastKind::Success, text);
                    // Relecture pour confirmer le disque (existence, compteurs).
                    self.load_game_options();
                }
                Err(e) => {
                    self.state.game_options.apply_saved(Err(e.clone()));
                    self.toast(ToastKind::Error, e);
                }
            },
            UiMessage::InstanceSaved(Ok(())) => {
                self.instance = self.instance_draft.clone();
                self.refresh_instances();
                self.toast(ToastKind::Success, self.tr.t("instance_saved"));
            }
            UiMessage::InstanceSaved(Err(e)) => {
                self.toast(ToastKind::Error, e);
            }
            UiMessage::SettingsSaved(Ok(())) => {
                self.settings_open = false;
                self.apply_saved_settings();
                self.toast(ToastKind::Success, self.tr.t("settings_saved"));
            }
            UiMessage::SettingsSaved(Err(e)) => {
                self.settings_open = true;
                self.toast(
                    ToastKind::Error,
                    format!("{} : {e}", self.tr.t("err_settings")),
                );
            }
            UiMessage::UpdateChecked(Ok(Some(info))) => {
                self.state.update_busy = false;
                self.state.update_error = None;
                self.state.update_available = Some(UpdateView {
                    version: info.manifest.version.clone(),
                    date: info.manifest.date.clone(),
                    notes: info.manifest.notes.clone(),
                    size: info.manifest.size,
                });
                let text = self
                    .tr
                    .t("update_available")
                    .replace("{version}", &info.manifest.version);
                self.update_info = Some(*info);
                if self.manual_update_check {
                    self.toast(ToastKind::Info, text);
                }
                self.manual_update_check = false;
            }
            UiMessage::UpdateChecked(Ok(None)) => {
                self.state.update_busy = false;
                self.state.update_error = None;
                self.state.update_available = None;
                self.update_info = None;
                if self.manual_update_check {
                    let text = self
                        .tr
                        .t("update_up_to_date")
                        .replace("{version}", env!("CARGO_PKG_VERSION"));
                    self.toast(ToastKind::Success, text);
                }
                self.manual_update_check = false;
            }
            UiMessage::UpdateChecked(Err(e)) => {
                self.state.update_busy = false;
                self.state.update_error = Some(e.clone());
                if self.manual_update_check {
                    self.toast(
                        ToastKind::Error,
                        format!("{} : {e}", self.tr.t("err_update")),
                    );
                }
                self.manual_update_check = false;
            }
            UiMessage::UpdateProgress(event) => {
                self.state.apply_update_progress(&event);
            }
            UiMessage::UpdateApplied(Ok(())) => {
                self.state.update_busy = false;
                self.state.update_applied = true;
                self.state.update_available = None;
                self.state.update_error = None;
                self.update_info = None;
                self.state
                    .console
                    .push_system(self.tr.t("update_restart").to_string());
                self.toast(ToastKind::Success, self.tr.t("update_restart"));
            }
            UiMessage::UpdateApplied(Err(e)) => {
                self.state.update_busy = false;
                self.state.update_error = Some(e.clone());
                self.toast(
                    ToastKind::Error,
                    format!("{} : {e}", self.tr.t("err_update")),
                );
            }
        }
    }
}

impl eframe::App for LauncherApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        let ctx = ui.ctx().clone();
        // Repeint toute l'interface si le thème Système/Sombre/Clair change.
        ui::theme::apply(&ctx, self.settings.ui_theme);
        self.handle_shortcuts(&ctx);
        self.flush_play_session(false);

        egui::Panel::top("prism-main-toolbar")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui::PANEL())
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .stroke(egui::Stroke::new(1.0, ui::BORDER())),
            )
            .show(ui, |ui| {
                if self.settings.menu_bar_instead_of_toolbar {
                    self.menu_bar(ui);
                } else {
                    self.toolbar(ui);
                }
            });

        egui::Panel::bottom("prism-status-bar")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui::PANEL())
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .stroke(egui::Stroke::new(1.0, ui::BORDER())),
            )
            .show(ui, |ui| self.status_bar(ui));

        egui::Panel::bottom("prism-news-bar")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui::PANEL())
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .stroke(egui::Stroke::new(1.0, ui::BORDER())),
            )
            .show(ui, |ui| self.news_bar(ui));

        egui::Panel::right("prism-instance-toolbar")
            .resizable(true)
            .default_size(172.0)
            .min_size(156.0)
            .frame(
                egui::Frame::new()
                    .fill(ui::PANEL())
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .stroke(egui::Stroke::new(1.0, ui::BORDER())),
            )
            .show(ui, |ui| self.right_panel(ui));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ui::BASE())
                    .inner_margin(egui::Margin::same(4)),
            )
            .show(ui, |ui| {
                if self.settings.show_cat {
                    paint_cat_background(ui);
                }
                self.main_panel(ui);
            });

        self.instance_window(&ctx);
        self.settings_dialog(&ctx);
        ui::toast_area(&ctx, &mut self.state, &mut self.toast_at);
        self.dialogs(&ctx);

        if self.state.phase.is_active() || self.play_session.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn on_exit(&mut self) {
        self.finish_play_session();
        self.backend.shutdown();
    }
}

/// Chat d'arrière-plan discret (option `Miaou` de Prism) derrière la grille.
fn paint_cat_background(ui: &egui::Ui) {
    let rect = ui.max_rect();
    let p = ui.painter().clone();
    let size = 90.0;
    let base = egui::pos2(rect.right() - size * 1.3, rect.bottom() - size * 1.1);
    let color = egui::Color32::from_rgba_unmultiplied(150, 150, 150, 26);
    // Silhouette très discrète : tête + oreilles + corps.
    p.circle_filled(base, size * 0.42, color);
    p.add(egui::Shape::convex_polygon(
        vec![
            base + egui::vec2(-size * 0.42, -size * 0.1),
            base + egui::vec2(-size * 0.35, -size * 0.62),
            base + egui::vec2(-size * 0.08, -size * 0.32),
        ],
        color,
        egui::Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        vec![
            base + egui::vec2(size * 0.42, -size * 0.1),
            base + egui::vec2(size * 0.35, -size * 0.62),
            base + egui::vec2(size * 0.08, -size * 0.32),
        ],
        color,
        egui::Stroke::NONE,
    ));
    p.text(
        base + egui::vec2(0.0, -size * 0.05),
        egui::Align2::CENTER_CENTER,
        "=^.^=",
        egui::FontId::monospace(14.0),
        egui::Color32::from_rgba_unmultiplied(180, 180, 180, 40),
    );
}

/// Trie les instances selon le mode Prism (`InstSortMode`).
fn sort_core_summaries(
    settings: &LauncherSettings,
    list: &mut Vec<launcher_core::instances::InstanceSummary>,
) {
    use launcher_core::settings::InstanceSort;
    match settings.sort_mode {
        InstanceSort::Name => list.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        }),
        InstanceSort::LastLaunched => list.sort_by(|a, b| {
            b.last_played
                .max(b.last_used)
                .cmp(&a.last_played.max(a.last_used))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        }),
        InstanceSort::Playtime => list.sort_by(|a, b| {
            b.play_seconds
                .cmp(&a.play_seconds)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        }),
    }
}

/// Échappe une chaîne pour une ligne `Exec=` de fichier `.desktop`.
fn shell_quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\\\""))
}

/// Décode et téléverse le logo MCRS embarqué (`LOGO_PNG`, 256×256).
fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let image = image::load_from_memory(crate::LOGO_PNG).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture("mcrs-logo", color, egui::TextureOptions::LINEAR))
}

/// Décode et téléverse une icône d'instance (PNG/JPEG/WebP) en texture egui.
fn load_icon_texture(ctx: &egui::Context, path: &std::path::Path) -> Option<egui::TextureHandle> {
    let image = image::open(path).ok()?;
    let resized = image.resize(64, 64, image::imageops::FilterType::Lanczos3);
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(
        format!("instance-icon:{}", path.display()),
        color,
        egui::TextureOptions::LINEAR,
    ))
}

/// Résout les chemins de données (surcharge CLI > réglages).
fn resolve_paths(
    settings: &LauncherSettings,
    dir_override: Option<&std::path::Path>,
    warnings: &mut Vec<String>,
) -> LauncherPaths {
    match dir_override {
        Some(dir) => LauncherPaths::new(dir),
        None => settings.resolve_paths().unwrap_or_else(|e| {
            warnings.push(format!(
                "dossier de données introuvable ({e}) : repli temporaire"
            ));
            LauncherPaths::new(std::env::temp_dir().join("mcrs-launcher"))
        }),
    }
}

/// Dossier remplacé par une mise à jour : celui de l'exécutable courant,
/// sinon la racine de données (cas des environnements sans exécutable).
fn update_destination(paths: &LauncherPaths) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| paths.root().to_path_buf())
}
