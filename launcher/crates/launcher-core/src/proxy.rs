//! Proxy réseau global du launcher (page Paramètres → Proxy, `ProxyType`
//! Prism). Appliqué aux clients `reqwest` des téléchargements et de
//! l'authentification Microsoft.
//!
//! Comme Prism, ce réglage ne concerne que le launcher (le moteur Rust du jeu
//! n'accepte pas de proxy).

use std::sync::{Mutex, OnceLock};

use crate::settings::{LauncherSettings, ProxyType};

#[derive(Debug, Clone, Default)]
struct ProxyConfig {
    kind: ProxyType,
    host: String,
    port: u16,
    user: String,
    pass: String,
}

fn cell() -> &'static Mutex<ProxyConfig> {
    static CELL: OnceLock<Mutex<ProxyConfig>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(ProxyConfig::default()))
}

/// Met à jour la configuration proxy à partir des réglages enregistrés.
pub fn configure(settings: &LauncherSettings) {
    if let Ok(mut cfg) = cell().lock() {
        *cfg = ProxyConfig {
            kind: settings.proxy_type,
            host: settings.proxy_host.trim().to_string(),
            port: settings.proxy_port,
            user: settings.proxy_user.trim().to_string(),
            pass: settings.proxy_pass.clone(),
        };
    }
}

/// Construit le proxy `reqwest` correspondant à la configuration active.
pub fn reqwest_proxy() -> Option<reqwest::Proxy> {
    let cfg = cell().lock().ok()?.clone();
    if !matches!(cfg.kind, ProxyType::Socks5 | ProxyType::Http) {
        return None;
    }
    let host = if cfg.host.is_empty() {
        "127.0.0.1".to_string()
    } else {
        cfg.host
    };
    let scheme = if cfg.kind == ProxyType::Socks5 {
        "socks5h"
    } else {
        "http"
    };
    let url = format!("{scheme}://{host}:{}", cfg.port);
    let mut proxy = reqwest::Proxy::all(url).ok()?;
    if !cfg.user.is_empty() {
        proxy = proxy.basic_auth(&cfg.user, &cfg.pass);
    }
    Some(proxy)
}

/// Applique la politique proxy (None → aucun proxy, System → variables
/// d'environnement par défaut, SOCKS5/HTTP → proxy configuré).
pub fn apply(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let kind = cell()
        .lock()
        .map(|c| c.kind)
        .unwrap_or(ProxyType::None);
    match kind {
        ProxyType::None => builder.no_proxy(),
        ProxyType::System => builder,
        ProxyType::Socks5 | ProxyType::Http => match reqwest_proxy() {
            Some(proxy) => builder.proxy(proxy),
            None => builder,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_et_url_proxy() {
        let settings = LauncherSettings {
            proxy_type: ProxyType::Http,
            proxy_host: "10.0.0.2".into(),
            proxy_port: 3128,
            proxy_user: "u".into(),
            proxy_pass: "p".into(),
            ..Default::default()
        };
        configure(&settings);
        assert!(reqwest_proxy().is_some());
        configure(&LauncherSettings::default());
        assert!(reqwest_proxy().is_none());
    }
}
