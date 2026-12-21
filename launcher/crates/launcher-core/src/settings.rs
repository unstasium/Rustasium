//! Réglages globaux du launcher (`settings.json`).
//!
//! Le fichier vit dans le dossier de configuration utilisateur
//! (`dirs::config_dir()/mcrs-launcher/settings.json`, surchargeable par
//! `MCRS_LAUNCHER_CONFIG`) pour que le « dossier de données » puisse lui-même
//! être configuré. Il contient : dossier de données, chemin Java forcé,
//! langue de l'interface et client ID Microsoft.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::paths::{LauncherPaths, DEFAULT_DIR_NAME, ENV_DATA_DIR};

/// Nom de la variable d'environnement qui surcharge le fichier de réglages.
pub const ENV_CONFIG_FILE: &str = "MCRS_LAUNCHER_CONFIG";

/// Nom de dossier de configuration sous `dirs::config_dir()`.
pub const CONFIG_DIR_NAME: &str = "mcrs-launcher";

/// Langue de l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Français (défaut).
    #[default]
    Fr,
    /// Anglais.
    En,
}

impl Language {
    /// Code court (`fr`, `en`).
    pub fn code(self) -> &'static str {
        match self {
            Language::Fr => "fr",
            Language::En => "en",
        }
    }

    /// Analyse un code de langue (inconnu ⇒ français).
    pub fn from_code(code: &str) -> Self {
        match code.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" | "en-gb" => Language::En,
            _ => Language::Fr,
        }
    }
}

/// Thème de l'interface (Prism `ApplicationTheme` : system/dark/bright).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiTheme {
    /// Suit le thème du système (repli sombre).
    #[default]
    System,
    /// Thème sombre Prism.
    Dark,
    /// Thème clair Prism.
    Bright,
}

impl UiTheme {
    /// Identifiant Prism (`system`, `dark`, `bright`).
    pub fn id(self) -> &'static str {
        match self {
            UiTheme::System => "system",
            UiTheme::Dark => "dark",
            UiTheme::Bright => "bright",
        }
    }
}

/// Type de proxy réseau du launcher (`ProxyType` Prism).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyType {
    /// Réglages système / variables d'environnement.
    System,
    /// Pas de proxy.
    #[default]
    None,
    /// Proxy SOCKS5.
    Socks5,
    /// Proxy HTTP.
    Http,
}

impl ProxyType {
    /// Identifiant Prism (`system`, `none`, `socks5`, `http`).
    pub fn id(self) -> &'static str {
        match self {
            ProxyType::System => "system",
            ProxyType::None => "none",
            ProxyType::Socks5 => "socks5",
            ProxyType::Http => "http",
        }
    }
}

/// Mode de tri des instances (Prism `InstSortMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceSort {
    /// Par nom affiché.
    Name,
    /// Par dernière date de lancement.
    LastLaunched,
    /// Par temps de jeu cumulé (défaut Prism).
    #[default]
    Playtime,
}

/// Réglages globaux persistés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    /// Racine de données (`None` = `MCRS_LAUNCHER_DIR` ou défaut utilisateur).
    pub data_dir: Option<PathBuf>,
    /// Chemin Java forcé (`None` = résolution automatique JRE/PATH).
    pub java_path: Option<PathBuf>,
    /// Langue de l'interface.
    pub language: Language,
    /// Client ID OAuth Microsoft (vide = connexion Microsoft désactivée).
    pub microsoft_client_id: String,
    /// Clé API CurseForge (vide = CurseForge désactivé).
    pub curseforge_api_key: String,
    /// Jeton API Modrinth optionnel.
    pub modrinth_token: String,
    /// Thème de l'interface.
    pub ui_theme: UiTheme,
    /// Mémoire minimale globale (`MinMemAlloc`, Mo).
    pub min_memory_mb: u32,
    /// Mémoire maximale globale (`MaxMemAlloc`, Mo).
    pub max_memory_mb: u32,
    /// Ouvrir la fenêtre d'édition au double-clic (au lieu de lancer).
    pub edit_instance_on_double_click: bool,
    /// Tri des instances dans la grille principale.
    pub sort_mode: InstanceSort,
    /// Afficher le temps de jeu dans la barre d'état.
    pub show_game_time: bool,
    /// Chat d'arrière-plan (option `TheCat` de Prism).
    pub show_cat: bool,
    /// Remplacer la barre d'outils par une barre de menus.
    pub menu_bar_instead_of_toolbar: bool,
    /// Afficher la console du jeu au lancement.
    pub show_console: bool,
    /// Télécharger automatiquement les JRE Mojang.
    pub auto_java_download: bool,
    /// Choisir automatiquement un JRE local compatible.
    pub auto_java_switch: bool,
    /// Type de proxy réseau (`ProxyType` Prism).
    #[serde(default)]
    pub proxy_type: ProxyType,
    /// Adresse du proxy (`127.0.0.1` par défaut).
    #[serde(default)]
    pub proxy_host: String,
    /// Port du proxy (`8080` par défaut).
    #[serde(default = "default_proxy_port")]
    pub proxy_port: u16,
    /// Nom d'utilisateur du proxy (optionnel).
    #[serde(default)]
    pub proxy_user: String,
    /// Mot de passe du proxy (optionnel, stocké en clair comme Prism).
    #[serde(default)]
    pub proxy_pass: String,
    /// Éditeur de texte externe (page Outils externes).
    #[serde(default)]
    pub text_editor: Option<PathBuf>,
    /// Chemin de JProfiler (page Outils externes).
    #[serde(default)]
    pub jprofiler_path: Option<PathBuf>,
    /// Chemin de VisualVM (page Outils externes).
    #[serde(default)]
    pub visualvm_path: Option<PathBuf>,
}

fn default_proxy_port() -> u16 {
    8080
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            data_dir: None,
            java_path: None,
            language: Language::Fr,
            microsoft_client_id: String::new(),
            curseforge_api_key: String::new(),
            modrinth_token: String::new(),
            ui_theme: UiTheme::System,
            min_memory_mb: 512,
            max_memory_mb: 4096,
            edit_instance_on_double_click: false,
            sort_mode: InstanceSort::Playtime,
            show_game_time: true,
            show_cat: false,
            menu_bar_instead_of_toolbar: false,
            show_console: false,
            auto_java_download: true,
            auto_java_switch: true,
            proxy_type: ProxyType::None,
            proxy_host: String::new(),
            proxy_port: default_proxy_port(),
            proxy_user: String::new(),
            proxy_pass: String::new(),
            text_editor: None,
            jprofiler_path: None,
            visualvm_path: None,
        }
    }
}

impl LauncherSettings {
    /// Chemin par défaut du fichier de réglages.
    pub fn default_path() -> Option<PathBuf> {
        if let Ok(path) = std::env::var(ENV_CONFIG_FILE) {
            if !path.trim().is_empty() {
                return Some(PathBuf::from(path));
            }
        }
        dirs::config_dir().map(|d| d.join(CONFIG_DIR_NAME).join("settings.json"))
    }

    /// Charge les réglages ; renvoie les valeurs par défaut si le fichier
    /// n'existe pas.
    pub fn load() -> Result<Self> {
        match Self::default_path() {
            Some(path) => Self::load_from(&path),
            None => Ok(Self::default()),
        }
    }

    /// Charge les réglages depuis un chemin explicite.
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = std::fs::read(path).map_err(|e| Error::io(path, e))?;
        let text = String::from_utf8(bytes)
            .map_err(|e| Error::msg(format!("réglages non UTF-8 ({}): {e}", path.display())))?;
        serde_json::from_str(&text).map_err(|source| Error::Json {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Enregistre les réglages (écriture atomique + permissions 0600 sous Unix).
    pub fn save(&self) -> Result<()> {
        let path = Self::default_path().ok_or_else(|| {
            Error::msg("dossier de configuration introuvable ; définissez MCRS_LAUNCHER_CONFIG")
        })?;
        self.save_to(&path)
    }

    /// Enregistre les réglages à un chemin explicite.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| Error::msg(format!("sérialisation des réglages impossible : {e}")))?;
        let tmp = crate::download::tmp_path(path);
        write_private(&tmp, json.as_bytes())?;
        std::fs::rename(&tmp, path).map_err(|e| Error::io(path, e))?;
        Ok(())
    }

    /// Résout la racine de données effective.
    ///
    /// Priorité : `MCRS_LAUNCHER_DIR` > `data_dir` des réglages >
    /// `dirs::data_dir()/mcrs-launcher`.
    pub fn resolve_root(&self) -> Result<PathBuf> {
        if let Ok(dir) = std::env::var(ENV_DATA_DIR) {
            if !dir.trim().is_empty() {
                return Ok(PathBuf::from(dir));
            }
        }
        if let Some(dir) = &self.data_dir {
            if !dir.as_os_str().is_empty() {
                return Ok(dir.clone());
            }
        }
        let data = dirs::data_dir().ok_or_else(|| {
            Error::msg(
                "impossible de déterminer le dossier de données utilisateur ; \
                 définissez MCRS_LAUNCHER_DIR ou data_dir dans les réglages",
            )
        })?;
        Ok(data.join(DEFAULT_DIR_NAME))
    }

    /// Chemins complets.
    pub fn resolve_paths(&self) -> Result<LauncherPaths> {
        Ok(LauncherPaths::new(self.resolve_root()?))
    }

    /// Vrai si `MCRS_LAUNCHER_DIR` impose la racine (les réglages UI ne
    /// peuvent pas la changer).
    pub fn data_dir_forced_by_env() -> bool {
        std::env::var(ENV_DATA_DIR)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
    }

    /// Vrai si un client ID Microsoft est configuré.
    pub fn microsoft_enabled(&self) -> bool {
        !self.microsoft_client_id.trim().is_empty()
    }

    /// Vrai si une clé API CurseForge est configurée dans les réglages.
    pub fn curseforge_enabled(&self) -> bool {
        !self.curseforge_api_key.trim().is_empty()
    }
}

/// Écrit un fichier privé (0600 sous Unix) de façon atomique.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| Error::io(path, e))?;
        file.write_all(bytes).map_err(|e| Error::io(path, e))?;
        file.sync_all().map_err(|e| Error::io(path, e))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes).map_err(|e| Error::io(path, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les tests qui manipulent `MCRS_LAUNCHER_DIR` ne doivent pas se
    /// chevaucher : le processus de test est multi-thread.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn aller_retour_reglages() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg/settings.json");
        let settings = LauncherSettings {
            data_dir: Some(PathBuf::from("/donnees")),
            java_path: Some(PathBuf::from("/usr/bin/java")),
            language: Language::En,
            microsoft_client_id: "abc-123".into(),
            curseforge_api_key: "cf-123".into(),
            ..Default::default()
        };
        settings.save_to(&path).unwrap();

        let loaded = LauncherSettings::load_from(&path).unwrap();
        assert_eq!(loaded, settings);

        // Fichier absent ⇒ valeurs par défaut.
        let missing = LauncherSettings::load_from(&dir.path().join("absent.json")).unwrap();
        assert_eq!(missing, LauncherSettings::default());
    }

    #[test]
    fn priorite_env_sur_data_dir() {
        let _guard = ENV_LOCK.lock().unwrap();
        // Le test manipule l'environnement : on le restaure ensuite.
        let saved = std::env::var(ENV_DATA_DIR).ok();
        std::env::set_var(ENV_DATA_DIR, "/env-dir");
        let settings = LauncherSettings {
            data_dir: Some(PathBuf::from("/reglages-dir")),
            ..Default::default()
        };
        assert_eq!(settings.resolve_root().unwrap(), PathBuf::from("/env-dir"));
        assert!(LauncherSettings::data_dir_forced_by_env());
        match saved {
            Some(v) => std::env::set_var(ENV_DATA_DIR, v),
            None => std::env::remove_var(ENV_DATA_DIR),
        }

        let settings = LauncherSettings {
            data_dir: Some(PathBuf::from("/reglages-dir")),
            ..Default::default()
        };
        assert_eq!(
            settings.resolve_root().unwrap(),
            PathBuf::from("/reglages-dir")
        );
    }

    #[test]
    fn chemins_resolus() {
        let _guard = ENV_LOCK.lock().unwrap();
        let saved = std::env::var(ENV_DATA_DIR).ok();
        std::env::remove_var(ENV_DATA_DIR);
        let settings = LauncherSettings {
            data_dir: Some(PathBuf::from("/donnees")),
            ..Default::default()
        };
        let paths = settings.resolve_paths().unwrap();
        assert_eq!(paths.root(), Path::new("/donnees"));
        assert_eq!(paths.assets_dir(), PathBuf::from("/donnees/assets"));
        assert_eq!(paths.libraries_dir(), PathBuf::from("/donnees/libraries"));
        match saved {
            Some(v) => std::env::set_var(ENV_DATA_DIR, v),
            None => std::env::remove_var(ENV_DATA_DIR),
        }
    }

    #[test]
    fn permissions_privees() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("secret.json");
            write_private(&path, b"{}").unwrap();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn langue_par_code() {
        assert_eq!(Language::from_code("en"), Language::En);
        assert_eq!(Language::from_code("EN"), Language::En);
        assert_eq!(Language::from_code("fr"), Language::Fr);
        assert_eq!(Language::from_code("de"), Language::Fr);
        assert_eq!(Language::default().code(), "fr");
    }
    #[test]
    fn reglages_prism_par_defaut_et_serde() {
        let s = LauncherSettings::default();
        assert_eq!(s.ui_theme, UiTheme::System);
        assert_eq!(s.sort_mode, InstanceSort::Playtime);
        assert_eq!(s.min_memory_mb, 512);
        assert_eq!(s.max_memory_mb, 4096);
        assert!(s.show_game_time);
        assert!(s.auto_java_download);
        assert!(s.auto_java_switch);
        assert!(!s.edit_instance_on_double_click);
        assert!(!s.show_cat);
        assert!(!s.menu_bar_instead_of_toolbar);
        assert!(!s.show_console);
        assert!(s.modrinth_token.is_empty());
        let mut custom = s.clone();
        custom.ui_theme = UiTheme::Bright;
        custom.sort_mode = InstanceSort::Name;
        custom.edit_instance_on_double_click = true;
        custom.max_memory_mb = 8192;
        let json = serde_json::to_string(&custom).unwrap();
        let back: LauncherSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, custom);
        // Ancien fichier sans les nouveaux champs : valeurs par défaut.
        let legacy: LauncherSettings = serde_json::from_str("{\"language\":\"en\"}").unwrap();
        assert_eq!(legacy.language, Language::En);
        assert_eq!(legacy.ui_theme, UiTheme::System);
        assert_eq!(legacy.sort_mode, InstanceSort::Playtime);
    }

}
