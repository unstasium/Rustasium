//! Traductions minimales français/anglais de l'interface.
//!
//! La langue est choisie dans les réglages (`Language` du cœur). Toute clé
//! absente est affichée telle quelle : impossible d'avoir un libellé vide.

use launcher_core::settings::Language;

/// Langue de l'interface (alias du réglage du cœur).
pub type Lang = Language;

/// Traducteur sans état.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tr {
    /// Langue active.
    pub lang: Lang,
}

impl Default for Tr {
    fn default() -> Self {
        Self { lang: Lang::Fr }
    }
}

impl Tr {
    /// Traducteur pour une langue.
    pub fn new(lang: Lang) -> Self {
        Self { lang }
    }

    /// Traduit une clé (retourne la clé si inconnue).
    pub fn t(&self, key: &'static str) -> &'static str {
        lookup(self.lang, key).unwrap_or(key)
    }
}

macro_rules! dict {
    ($($key:literal => $fr:literal / $en:literal),+ $(,)?) => {
        fn lookup(lang: Lang, key: &str) -> Option<&'static str> {
            match (lang, key) {
                $( (Lang::Fr, $key) => Some($fr), (Lang::En, $key) => Some($en), )+
                _ => None,
            }
        }
    };
}

dict! {
    // --- Général ---
    "app_title" => "Rustasium Launcher" / "Rustasium Launcher",
    "tab_play" => "Jouer" / "Play",
    "tab_mods" => "Mods" / "Mods",
    "tab_console" => "Console" / "Console",
    "tab_settings" => "Réglages" / "Settings",
    "tab_accounts" => "Comptes" / "Accounts",
    "btn_save" => "Enregistrer" / "Save",
    "btn_launch" => "Lancer" / "Launch",
    "btn_stop" => "Arrêter" / "Stop",
    "btn_clear" => "Effacer" / "Clear",
    "btn_copy" => "Copier" / "Copy",
    "btn_cancel" => "Annuler" / "Cancel",
    "btn_sign_in" => "Se connecter avec Microsoft" / "Sign in with Microsoft",
    "btn_sign_out" => "Se déconnecter" / "Sign out",
    "btn_open_link" => "Ouvrir la page" / "Open page",
    "btn_open_folder" => "Ouvrir" / "Open",
    "btn_create" => "Créer" / "Create",
    "btn_import" => "Importer" / "Import",
    "btn_apply" => "Appliquer" / "Apply",
    // --- Instances ---
    "add_instance_title" => "Ajouter une instance" / "Add instance",
    "add_instance_hint" => "Comme Prism : nom, version, loader puis installation automatique." / "Prism-style: name, version, loader and automatic installation.",
    "instance_name" => "Nom" / "Name",
    "instance_rename" => "Renommer" / "Rename",
    "instance_duplicate" => "Dupliquer" / "Duplicate",
    "instance_copy" => "Copier (dupliquer)" / "Copy (duplicate)",
    "instance_delete" => "Supprimer" / "Delete",
    "instance_export" => "Exporter (ZIP)" / "Export (ZIP)",
    "instance_created" => "Instance créée" / "Instance created",
    "instance_duplicated" => "Instance dupliquée" / "Instance duplicated",
    "instance_renamed" => "Instance renommée" / "Instance renamed",
    "instance_deleted" => "Instance supprimée" / "Instance deleted",
    "instance_exported" => "Instance exportée" / "Instance exported",
    "instance_imported" => "Instance importée" / "Instance imported",
    "export_started" => "Export en cours : {path}" / "Export in progress: {path}",
    "export_failed" => "Export impossible : {error}" / "Export failed: {error}",
    "exported_to" => "Exportée : {path}" / "Exported: {path}",
    "instance_delete_confirm" => "Supprimer définitivement « {name} » et tout son dossier de jeu ?" / "Permanently delete \"{name}\" and its whole game folder?",
    "import_instance_title" => "Importer une instance" / "Import instance",
    "import_source" => "Source" / "Source",
    "import_source_hint" => "Archive ZIP ou dossier" / "ZIP archive or folder",
    "import_name_hint" => "Vide = nom d'origine" / "Empty = original name",
    "import_hint" => "ZIP Rustasium, instance Prism/MultiMC ou dossier .minecraft." / "Rustasium ZIP, Prism/MultiMC instance or .minecraft folder.",
    "import_hint_prism" => "Dossier d'une instance Prism/MultiMC, ou racine PrismLauncher complète (contenant instances/) pour tout importer d'un coup." / "A Prism/MultiMC instance folder, or a full PrismLauncher root (containing instances/) to import everything at once.",
    "import_bulk_done" => "{count} instance(s) Prism importée(s), {skipped} ignorée(s)." / "{count} Prism instance(s) imported, {skipped} skipped.",
    "import_in_progress" => "Import en cours…" / "Importing…",
    "install_in_progress" => "Installation en cours…" / "Installing…",
    "loader_version" => "Version du loader" / "Loader version",
    "loader_version_hint" => "latest / stable / version exacte" / "latest / stable / exact version",
    "toolbar_import" => "⇩ Importer" / "⇩ Import",
    "no_instance_selected" => "Aucune instance sélectionnée." / "No instance selected.",
    "instance_edit" => "Éditer" / "Edit",
    "instance_open_folder" => "Ouvrir le dossier" / "Open folder",
    "instances_hint" => "Clic : sélectionner · Double-clic : lancer · Clic droit : actions" / "Click: select · Double-click: launch · Right-click: actions",
    "instances_ungrouped" => "Sans groupe" / "Ungrouped",
    // --- Jouer ---
    "memory" => "Mémoire" / "Memory",
    "resolution" => "Résolution" / "Resolution",
    "account" => "Compte" / "Account",
    "account_offline" => "Hors ligne" / "Offline",
    "account_microsoft" => "Microsoft" / "Microsoft",
    "username" => "Pseudo" / "Username",
    "java" => "Java" / "Java",
    "java_auto" => "Automatique (JRE Mojang / PATH)" / "Automatic (Mojang JRE / PATH)",
    "java_source" => "Source Java" / "Java source",
    "files" => "fichiers" / "files",
    "phase_idle" => "Prêt" / "Ready",
    "phase_running" => "En cours" / "Running",
    "phase_stopping" => "Arrêt…" / "Stopping…",
    "phase_finished" => "Terminé, code" / "Exited, code",
    "phase_failed" => "Échec" / "Failed",
    "stage_manifest" => "Manifeste Mojang…" / "Mojang manifest…",
    "stage_version" => "Version du jeu…" / "Game version…",
    "stage_install" => "Installation (bibliothèques + assets)…" / "Installing (libraries + assets)…",
    "stage_loader" => "Installation du mod loader…" / "Installing mod loader…",
    "stage_java" => "Résolution du JRE…" / "Resolving JRE…",
    "stage_natives" => "Extraction des natives…" / "Extracting natives…",
    "stage_launch" => "Lancement du moteur Rust…" / "Launching Rust engine…",
    // --- Console ---
    "console_empty" => "La sortie du jeu apparaîtra ici." / "Game output will appear here.",
    "console_autoscroll" => "Défilement auto" / "Auto-scroll",
    "log_file" => "Journal" / "Log",
    "logs_lines" => "{count} lignes" / "{count} lines",
    // --- Réglages ---
    "settings_data_dir" => "Dossier de données" / "Data folder",
    "settings_data_dir_env" => "Imposé par MCRS_LAUNCHER_DIR" / "Forced by MCRS_LAUNCHER_DIR",
    "settings_java_path" => "Chemin Java forcé" / "Forced Java path",
    "settings_java_hint" => "Vide = JRE Mojang automatique, puis java du PATH." / "Empty = automatic Mojang JRE, then PATH java.",
    "settings_instance_java" => "Java de l'instance" / "Instance Java",
    "settings_instance_java_hint" => "Vide = Java global / JRE local / téléchargement auto (ex. .../java-runtime-gamma/bin/java)" / "Empty = global Java / local JRE / automatic download (e.g. .../java-runtime-gamma/bin/java)",
    "settings_jvm_args" => "Arguments JVM (un par ligne)" / "JVM args (one per line)",
    "settings_game_dir" => "Dossier de jeu" / "Game folder",
    "settings_language" => "Langue" / "Language",
    "settings_ms_client_id" => "Client ID Microsoft (OAuth)" / "Microsoft client ID (OAuth)",
    "settings_ms_hint" => "Laissez vide pour désactiver la connexion Microsoft." / "Leave empty to disable Microsoft sign-in.",
    "settings_curseforge_key" => "Clé API CurseForge" / "CurseForge API key",
    "settings_curseforge_hint" => "Vide = CurseForge désactivé. MCRS_CURSEFORGE_API_KEY est aussi lu." / "Empty = CurseForge disabled. MCRS_CURSEFORGE_API_KEY is also read.",
    "settings_saved" => "Réglages enregistrés" / "Settings saved",
    // --- Comptes ---
    "accounts_offline_title" => "Compte hors ligne" / "Offline account",
    "accounts_offline_hint" => "Pseudo utilisé quand aucun compte Microsoft n'est choisi." / "Username used when no Microsoft account is selected.",
    "accounts_ms_title" => "Compte Microsoft" / "Microsoft account",
    "accounts_ms_disabled" => "Connexion Microsoft désactivée : renseignez un client ID dans les réglages." / "Microsoft sign-in disabled: set a client ID in settings.",
    "accounts_not_signed_in" => "Aucun compte Microsoft connecté." / "No Microsoft account signed in.",
    "accounts_signed_in" => "Connecté" / "Signed in",
    "accounts_device_hint" => "Ouvrez la page ci-dessous et saisissez ce code :" / "Open the page below and enter this code:",
    "accounts_waiting" => "En attente de validation…" / "Waiting for authorization…",
    "accounts_uuid" => "UUID" / "UUID",
    "code_copied" => "Code copié" / "Code copied",
    "connected_as" => "Connecté : {name}" / "Signed in: {name}",
    // --- Mods ---
    "mods_future" => "Les mods Rust arriveront plus tard." / "Rust mods will arrive later.",
    "mods_dir_label" => "Dossier des mods" / "Mods folder",
    "mods_tab_search" => "Rechercher" / "Search",
    "mods_tab_local" => "Installés" / "Installed",
    "mods_search_hint" => "Rechercher un projet…" / "Search a project…",
    "mods_search" => "Rechercher" / "Search",
    "mods_kind" => "Type" / "Type",
    "mods_source" => "Source" / "Source",
    "mods_empty_results" => "Aucun résultat. Lancez une recherche." / "No results. Run a search.",
    "mods_install" => "Installer" / "Install",
    "mods_versions" => "Versions" / "Versions",
    "mods_install_version" => "Installer cette version" / "Install this version",
    "mods_hide_versions" => "Masquer les versions" / "Hide versions",
    "mods_update_all" => "Mettre à jour les mods suivis" / "Update tracked mods",
    "mods_local_mods" => "Mods" / "Mods",
    "mods_local_resourcepacks" => "Packs de ressources" / "Resource packs",
    "mods_local_shaderpacks" => "Shaders" / "Shaders",
    "mods_local_empty" => "Aucun fichier pour le moment." / "No file yet.",
    "mods_enable" => "Activer" / "Enable",
    "mods_disable" => "Désactiver" / "Disable",
    "mods_delete" => "Supprimer" / "Delete",
    "mods_curseforge_disabled" => "CurseForge désactivé : renseignez une clé API dans les réglages (ou MCRS_CURSEFORGE_API_KEY)." / "CurseForge disabled: set an API key in settings (or MCRS_CURSEFORGE_API_KEY).",
    "mods_scanning" => "Analyse du contenu local…" / "Scanning local content…",
    "mods_no_instance" => "Sélectionnez une instance pour gérer ses mods." / "Select an instance to manage its mods.",
    "mods_refresh" => "Actualiser" / "Refresh",
    "mods_searching" => "Recherche…" / "Searching…",
    "mods_compatible_versions" => "Versions compatibles" / "Compatible versions",
    "mods_no_compatible_version" => "Aucune version compatible trouvée." / "No compatible version found.",
    "mods_no_loader" => "Cette instance n'a pas de chargeur de mods. Ajoutez Fabric, Quilt, Forge ou NeoForge dans ses réglages." / "This instance has no mod loader. Add Fabric, Quilt, Forge or NeoForge in its settings.",
    "mods_downloads" => "{count} téléchargements" / "{count} downloads",
    "mods_mc_versions" => "Minecraft : {versions}" / "Minecraft: {versions}",
    "mods_disabled" => "désactivé" / "disabled",
    // --- Erreurs / notifications ---
    "err_launch" => "Lancement impossible" / "Launch failed",
    "err_settings" => "Enregistrement des réglages impossible" / "Failed to save settings",
    "err_account" => "Compte Microsoft" / "Microsoft account",
    "install_done" => "Installation terminée : {files} fichiers ({size})" / "Install complete: {files} files ({size})",
    "game_exited" => "Le jeu s'est terminé (code {code})" / "Game exited (code {code})",
    "game_started" => "Jeu lancé (pid {pid})" / "Game started (pid {pid})",
    "instance_saved" => "Instance enregistrée" / "Instance saved",
    // --- Mises à jour ---
    "update_available" => "Mise à jour disponible ({version})" / "Update available ({version})",
    "btn_update" => "Mettre à jour" / "Update",
    "btn_check_update" => "Vérifier les mises à jour" / "Check for updates",
    "update_check" => "Vérifier les mises à jour" / "Check for updates",
    "update_busy" => "Mise à jour…" / "Updating…",
    "update_restart_now" => "Redémarrer" / "Restart",
    "update_downloading" => "Téléchargement de la mise à jour…" / "Downloading update…",
    "update_checking" => "Recherche de mise à jour…" / "Checking for updates…",
    "update_up_to_date" => "Launcher à jour ({version})" / "Launcher up to date ({version})",
    "update_restart" => "Mise à jour appliquée : redémarrez le launcher." / "Update applied: restart the launcher.",
    "update_no_url" => "Aucune URL de mise à jour configurée (MCRS_UPDATE_URL)." / "No update URL configured (MCRS_UPDATE_URL).",
    "err_update" => "Mise à jour" / "Update",
    "update_notes" => "Notes de version" / "Release notes",
    "update_none" => "Aucune mise à jour détectée." / "No update found.",
    "update_current" => "Version actuelle" / "Current version",
    // --- Barre d'outils ---
    "toolbar_add_instance" => "+ Ajouter une instance" / "+ Add instance",
    "toolbar_launch" => "▶ Lancer" / "▶ Launch",
    "toolbar_stop" => "■ Arrêter" / "■ Stop",
    "toolbar_folder" => "📁 Dossier" / "📁 Folder",
    "toolbar_accounts" => "👤 Comptes" / "👤 Accounts",
    "toolbar_settings" => "⚙ Réglages" / "⚙ Settings",
    "toolbar_update" => "⟳ Mettre à jour" / "⟳ Update",
    "toolbar_java" => "Java" / "Java",
    "toolbar_about" => "À propos" / "About",
    "toolbar_help" => "ℹ Aide" / "ℹ Help",
    "toolbar_folder_hint" => "Ouvrir le dossier des instances" / "Open the instances folder",
    "add_instance_pending" => "La gestion multi-instances arrivera dans une prochaine version." / "Multi-instance management is coming in a future version.",
    "folder_opened" => "Dossier ouvert" / "Folder opened",
    "folder_open_failed" => "Impossible d'ouvrir le dossier" / "Could not open folder",
    // --- Liste latérale ---
    "sidebar_instances" => "Instances" / "Instances",
    "sidebar_search_hint" => "Rechercher une instance…" / "Search instances…",
    "sidebar_all_groups" => "Tous les groupes" / "All groups",
    "sidebar_no_results" => "Aucune instance ne correspond." / "No matching instance.",
    "sidebar_empty" => "Aucune instance. Créez-en une avec +." / "No instance yet. Create one with +.",
    "sidebar_global" => "Launcher" / "Launcher",
    // --- Pages ---
    "page_instances" => "Instances" / "Instances",
    "page_overview" => "Vue d'ensemble" / "Overview",
    "page_mods" => "Mods" / "Mods",
    "page_logs" => "Journaux" / "Logs",
    "page_instance_settings" => "Réglages" / "Settings",
    "page_backups" => "Mondes" / "Worlds",
    "page_screenshots" => "Captures" / "Screenshots",
    "page_servers" => "Serveurs" / "Servers",
    "page_game_options" => "Options du jeu" / "Game options",
    "page_accounts" => "Comptes" / "Accounts",
    "page_settings" => "Réglages" / "Settings",
    "page_java" => "Java" / "Java",
    "page_about" => "À propos" / "About",
    // --- Vue d'ensemble ---
    "overview_version" => "Version" / "Version",
    "overview_loader" => "Chargeur" / "Loader",
    "overview_group" => "Groupe" / "Group",
    "overview_managed_pack" => "Modpack géré" / "Managed modpack",
    "overview_folder" => "Dossier de jeu" / "Game folder",
    "overview_notes" => "Notes" / "Notes",
    "overview_notes_hint" => "Notes libres sur cette instance…" / "Free-form notes about this instance…",
    "overview_notes_pending" => "Les notes seront persistées avec le gestionnaire multi-instances." / "Notes will be persisted with the multi-instance manager.",
    "overview_account" => "Compte de lancement" / "Launch account",
    // --- Réglages d'instance ---
    "settings_game_args" => "Arguments de jeu (un par ligne)" / "Game args (one per line)",
    "settings_instance_title" => "Réglages de l'instance" / "Instance settings",
    "settings_loader_section" => "Chargeur de mods" / "Mod loader",
    "settings_loader_apply" => "Installer / appliquer le loader" / "Install / apply loader",
    "settings_loader_reinstall" => "Réinstaller le loader" / "Reinstall loader",
    "settings_instance_name" => "Nom de l'instance" / "Instance name",
    "overview_notes_saved" => "Enregistrez pour conserver les notes." / "Save to keep the notes.",
    // --- Sauvegardes ---
    "backups_title" => "Mondes et sauvegardes" / "Worlds and backups",
    "backups_saves" => "Mondes sauvegardés" / "Saved worlds",
    "backups_empty" => "Aucune sauvegarde pour le moment." / "No backups yet.",
    "backups_open" => "Ouvrir le dossier des mondes" / "Open worlds folder",
    "backups_import" => "Importer une instance…" / "Import instance…",
    "backups_export" => "Exporter l'instance (ZIP)" / "Export instance (ZIP)",
    "backups_pending" => "Import/export sera branché avec le gestionnaire d'instances." / "Import/export will be wired with the instance manager.",
    "backups_worlds" => "Mondes de l'instance" / "Instance worlds",
    "backups_world_folder" => "(dossier de sauvegarde)" / "(save folder)",
    "backups_instance" => "Archive de l'instance" / "Instance archive",
    "backups_export_hint" => "L'archive ZIP contient l'instance et son dossier de jeu, sans credentials." / "The ZIP contains the instance and its game folder, without credentials.",
    "btn_refresh" => "Actualiser" / "Refresh",
    "content_action_failed" => "Action impossible" / "Action failed",
    "worlds_empty" => "Aucun monde détecté dans ce dossier de jeu." / "No world found in this game folder.",
    "worlds_scan_failed" => "Lecture des mondes impossible" / "Failed to read worlds",
    "worlds_modified" => "Modifié {date}" / "Modified {date}",
    "worlds_backup" => "Sauvegarder (ZIP)" / "Back up (ZIP)",
    "worlds_delete_title" => "Supprimer le monde" / "Delete world",
    "worlds_delete_confirm" => "Supprimer définitivement le monde « {name} » et tout son contenu ?" / "Permanently delete world \"{name}\" and all its content?",
    "worlds_backups" => "Sauvegardes ZIP" / "ZIP backups",
    "worlds_backups_empty" => "Aucune sauvegarde ZIP pour ce monde." / "No ZIP backup for this world.",
    "worlds_backups_failed" => "Lecture des sauvegardes impossible" / "Failed to list backups",
    "worlds_restore" => "Restaurer" / "Restore",
    "worlds_delete" => "Supprimer" / "Delete",
    "backups_delete_title" => "Supprimer la sauvegarde" / "Delete backup",
    "backups_delete_confirm" => "Supprimer définitivement la sauvegarde « {name} » ?" / "Permanently delete backup \"{name}\"?",
    // --- Captures d'écran ---
    "screenshots_open" => "Ouvrir le dossier des captures" / "Open screenshots folder",
    "screenshots_empty" => "Aucune capture d'écran." / "No screenshots.",
    "screenshots_scan_failed" => "Lecture des captures impossible" / "Failed to read screenshots",
    "screenshots_delete" => "Supprimer" / "Delete",
    "screenshots_modified" => "Modifié {date}" / "Modified {date}",
    // --- Serveurs ---
    "servers_hint" => "Les champs inconnus et les serveurs masqués de servers.dat sont préservés." / "Unknown fields and hidden servers in servers.dat are preserved.",
    "servers_add_title" => "Ajouter un serveur" / "Add a server",
    "servers_add_name" => "Nom" / "Name",
    "servers_add_ip" => "Adresse" / "Address",
    "servers_name_hint" => "Nom affiché" / "Display name",
    "servers_ip_hint" => "Adresse (ex. play.exemple.net)" / "Address (e.g. play.example.net)",
    "servers_add" => "Ajouter" / "Add",
    "servers_empty" => "Aucun serveur enregistré." / "No saved server.",
    "servers_scan_failed" => "Lecture de servers.dat impossible" / "Failed to read servers.dat",
    "servers_delete" => "Supprimer" / "Delete",
    "servers_err_name" => "Le nom ne doit pas être vide." / "Name must not be empty.",
    "servers_err_ip" => "L'adresse ne doit pas être vide." / "Address must not be empty.",
    "servers_err_ip_spaces" => "L'adresse ne doit pas contenir d'espaces." / "Address must not contain spaces.",
    // --- Options du jeu ---
    "err_game_options" => "Options du jeu" / "Game options",
    "game_options_file" => "Fichier" / "File",
    "game_options_hint" => "Les options inconnues et les lignes brutes sont préservées à l'enregistrement." / "Unknown options and raw lines are preserved when saving.",
    "game_options_summary" => "{options} option(s) lue(s), {raw} ligne(s) brute(s) conservée(s)." / "{options} option(s) read, {raw} raw line(s) preserved.",
    "game_options_missing" => "Fichier absent : il sera créé à l'enregistrement." / "File missing: it will be created on save.",
    "game_options_loading" => "Chargement…" / "Loading…",
    "game_options_saving" => "Enregistrement…" / "Saving…",
    "game_options_dirty" => "Modifications non enregistrées" / "Unsaved changes",
    "game_options_display" => "Affichage et jeu" / "Display and gameplay",
    "game_options_language" => "Langue" / "Language",
    "game_options_language_common" => "Communes" / "Common",
    "game_options_render_distance" => "Distance de rendu" / "Render distance",
    "game_options_simulation_distance" => "Distance de simulation" / "Simulation distance",
    "game_options_graphics_mode" => "Mode graphique" / "Graphics mode",
    "game_options_graphics_fast" => "Rapide (Fast)" / "Fast",
    "game_options_graphics_fancy" => "Détaillé (Fancy)" / "Fancy",
    "game_options_graphics_fabulous" => "Fabuleux (Fabulous)" / "Fabulous",
    "game_options_fullscreen" => "Plein écran" / "Fullscreen",
    "game_options_max_fps" => "FPS maximum" / "Max FPS",
    "game_options_unlimited" => "Illimité" / "Unlimited",
    "game_options_fov" => "Champ de vision (FOV)" / "Field of view (FOV)",
    "game_options_gui_scale" => "Échelle de l'interface" / "GUI scale",
    "game_options_gui_scale_hint" => "0 = automatique" / "0 = automatic",
    "game_options_pause_on_lost_focus" => "Pause sur perte de focus" / "Pause on lost focus",
    "game_options_auto_jump" => "Saut automatique" / "Auto jump",
    "game_options_chat_visibility" => "Visibilité du chat" / "Chat visibility",
    "game_options_chat_full" => "Complet" / "Full",
    "game_options_chat_system" => "Système uniquement" / "System only",
    "game_options_chat_hidden" => "Masqué" / "Hidden",
    "game_options_packs" => "Packs de ressources" / "Resource packs",
    "game_options_resource_packs" => "Packs sélectionnés" / "Selected packs",
    "game_options_incompatible_packs" => "Packs incompatibles" / "Incompatible packs",
    "game_options_packs_hint" => "Un pack par ligne ou séparé par des virgules ; vide = aucun pack." / "One pack per line or comma-separated; empty = no pack.",
    "game_options_err_language" => "Langue invalide : code non vide sans espace ni « : »." / "Invalid language: non-empty code without spaces or ':'.",
    // --- Java ---
    "java_title" => "Java" / "Java",
    "java_status" => "État de Java" / "Java status",
    "java_detected" => "Java détecté" / "Detected Java",
    "java_not_detected" => "Java sera résolu automatiquement au lancement." / "Java will be resolved automatically at launch.",
    "java_warnings" => "Avertissements" / "Warnings",
    "java_page_hint" => "Chemin forcé, sinon JRE Mojang puis java du PATH." / "Forced path, otherwise Mojang JRE then PATH java.",
    "java_open_dir" => "Ouvrir le dossier Java" / "Open Java folder",
    "settings_java_legacy" => "Page Java (hérité)" / "Java page (legacy)",
    // --- Panneau droit / barre de statut ---
    "right_panel_title" => "Instance sélectionnée" / "Selected instance",
    "right_panel_no_selection" => "Sélectionnez une instance dans la grille." / "Select an instance in the grid.",
    "right_panel_actions" => "Actions" / "Actions",
    "right_panel_pages" => "Pages de l'instance" / "Instance pages",
    "playtime" => "Temps de jeu" / "Play time",
    "status_instances" => "{count} instance(s)" / "{count} instance(s)",
    "status_selected" => "Sélection : {name}" / "Selected: {name}",
    "status_no_selection" => "Aucune sélection" / "No selection",
    "status_version" => "Rustasium v{version}" / "Rustasium v{version}",
    "status_progress" => "{done} / {total} fichiers" / "{done} / {total} files",
    // --- À propos ---
    "about_title" => "À propos" / "About",
    "about_tagline" => "Launcher Minecraft expérimental en Rust." / "Experimental Minecraft launcher in Rust.",
    "about_minecraft" => "Version Minecraft" / "Minecraft version",
    "about_update_section" => "Mises à jour" / "Updates",
    "about_paths" => "Chemins de données" / "Data paths",
    "about_shortcuts" => "Raccourcis" / "Shortcuts",
    "about_shortcuts_hint" => "Ctrl+1…8 pages d'instance · Ctrl+, réglages · F5 mise à jour · double-clic lance l'instance" / "Ctrl+1…8 instance pages · Ctrl+, settings · F5 update · double-click launches the instance",
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cles_connues_et_inconnues() {
        let fr = Tr::new(Lang::Fr);
        let en = Tr::new(Lang::En);
        assert_eq!(fr.t("tab_play"), "Jouer");
        assert_eq!(en.t("tab_play"), "Play");
        assert_eq!(fr.t("page_backups"), "Mondes");
        assert_eq!(en.t("page_backups"), "Worlds");
        assert_eq!(fr.t("cle_inexistante"), "cle_inexistante");
    }

    #[test]
    fn dictionnaires_complets() {
        // Toutes les clés ont une traduction dans les deux langues.
        let keys = [
            "tab_play",
            "btn_launch",
            "mods_future",
            "settings_ms_client_id",
            "page_backups",
            "page_screenshots",
            "page_servers",
            "page_game_options",
            "worlds_delete_confirm",
            "backups_delete_confirm",
            "screenshots_open",
            "servers_err_ip_spaces",
            "game_options_err_language",
            "game_options_packs_hint",
            "page_instances",
            "toolbar_help",
            "instance_edit",
            "instance_open_folder",
            "instance_copy",
            "right_panel_title",
            "playtime",
            "status_instances",
            "status_selected",
            "status_progress",
        ];
        for key in keys {
            assert!(lookup(Lang::Fr, key).is_some(), "clé fr manquante : {key}");
            assert!(lookup(Lang::En, key).is_some(), "clé en manquante : {key}");
        }
        assert!(lookup(Lang::Fr, "inconnu").is_none());
    }
}
