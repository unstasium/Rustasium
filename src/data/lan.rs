// data/lan.rs — données et état de l'écran « Open to LAN » (`ShareToLanScreen.java` 1.20.1).
//
// Contenu :
//   - libellés de langue (`lanServer.*`, `selectWorld.gameMode.*`, `commands.publish.*`) ;
//   - bornes + validation / disponibilité du port (`tryParsePort`, `INVALID_PORT`, `PORT_UNAVAILABLE`) ;
//   - `ShareToLanState` (champs `gameMode`, `commands`, `port`, `portEdit`) + saisie
//     du port (focus, chiffres uniquement, 5 caractères max, Backspace).
//
// Le rendu (géométrie + dessin) vit dans `crate::ui::screens::sharetolan` ; la façade
// publique `crate::sharetolan` ré-exporte les deux modules.

use crate::minecraft_data::lang;

/// `PORT_LOWER_BOUND`.
pub const PORT_LOWER_BOUND: u16 = 1024;
/// `PORT_HIGHER_BOUND`.
pub const PORT_HIGHER_BOUND: u16 = 65535;
/// Longueur maximale du champ port (5 chiffres : 65535).
pub const PORT_MAX_DIGITS: usize = 5;

// ─────────────────────────── Libellés (lang) ─────────────────────────────────

/// Traduction avec repli (les données de langue peuvent ne pas être chargées).
fn tr(key: &str, fallback: &'static str) -> &'static str {
    let s = lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// Substitue les `%s` d'un texte de langue, comme `Component.translatable(...)`.
fn fmt_s(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut it = args.iter();
    while let Some(pos) = rest.find("%s") {
        out.push_str(&rest[..pos]);
        if let Some(a) = it.next() {
            out.push_str(a);
        }
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

/// Titre de l'écran (`ShareToLanScreen` → `lanServer.title`).
pub fn screen_title() -> &'static str {
    tr("lanServer.title", "LAN World")
}

/// Info « Settings for Other Players » (`INFO_TEXT` → `lanServer.otherPlayers`).
pub fn info_text() -> &'static str {
    tr("lanServer.otherPlayers", "Settings for Other Players")
}

/// Libellé du champ port (`PORT_INFO_TEXT` → `lanServer.port`).
pub fn port_label() -> &'static str {
    tr("lanServer.port", "Port Number")
}

/// Bouton « Start LAN World » (`lanServer.start`).
pub fn start_label() -> &'static str {
    tr("lanServer.start", "Start LAN World")
}

/// Bouton « Cancel » (`CommonComponents.GUI_CANCEL` → `gui.cancel`).
pub fn cancel_label() -> &'static str {
    tr("gui.cancel", "Cancel")
}

/// Message d'échec de publication (`commands.publish.failed`).
pub fn publish_failed_label() -> &'static str {
    tr("commands.publish.failed", "Unable to host local game")
}

/// Valeurs du CycleButton « Game Mode », dans l'ordre Vanilla :
/// `CycleButton.withValues(GameType.SURVIVAL, GameType.SPECTATOR, GameType.CREATIVE, GameType.ADVENTURE)`.
pub const GAME_MODES: [&str; 4] = ["survival", "spectator", "creative", "adventure"];

/// Replis des noms courts (`GameType.getShortDisplayName`).
const GAME_MODE_FALLBACKS: [&str; 4] = ["Survival", "Spectator", "Creative", "Adventure"];

/// Nom court traduit du mode `i` (`selectWorld.gameMode.<name>`).
pub fn game_mode_name(i: usize) -> &'static str {
    let k = i.min(GAME_MODES.len() - 1);
    let key = format!("selectWorld.gameMode.{}", GAME_MODES[k]);
    tr(&key, GAME_MODE_FALLBACKS[k])
}

/// Libellé complet du CycleButton mode de jeu : « Game Mode: Survival »
/// (`createFullName` → `options.generic_value` = « %s: %s »).
pub fn game_mode_cycle_label(i: usize) -> String {
    format!(
        "{}: {}",
        tr("selectWorld.gameMode", "Game Mode"),
        game_mode_name(i)
    )
}

/// Libellé complet du CycleButton « Allow Cheats: ON/OFF »
/// (`onOffBuilder` → `options.on` / `options.off`).
pub fn allow_commands_cycle_label(allow_commands: bool) -> String {
    format!(
        "{}: {}",
        tr("selectWorld.allowCommands", "Allow Cheats"),
        if allow_commands {
            tr("options.on", "ON")
        } else {
            tr("options.off", "OFF")
        }
    )
}

/// Ligne de chat « Local game hosted on port <port> » (`PublishCommand.getSuccessMessage`,
/// clé `commands.publish.started`). Remarque : 1.20.1 n'a **pas** de clé `lanServer.hostPort`.
pub fn host_port_line(port: u16) -> String {
    let template = tr("commands.publish.started", "Local game hosted on port %s");
    fmt_s(template, &[&port.to_string()])
}

// ─────────────────────── Validation / disponibilité du port ───────────────────

/// Erreur de port (`tryParsePort` → `INVALID_PORT` / `PORT_UNAVAILABLE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortError {
    /// `lanServer.port.invalid.new` : hors bornes / non numérique.
    Invalid,
    /// `lanServer.port.unavailable.new` : dans les bornes mais déjà utilisé.
    Unavailable,
}

/// Message d'erreur traduit, bornes 1024/65535 substituées dans les `%s`.
pub fn port_error_message(err: PortError) -> String {
    let (key, fallback) = match err {
        PortError::Invalid => (
            "lanServer.port.invalid.new",
            "Not a valid port.\nLeave the edit box empty or enter a number between %s and %s.",
        ),
        PortError::Unavailable => (
            "lanServer.port.unavailable.new",
            "Port not available.\nLeave the edit box empty or enter a different number between %s and %s.",
        ),
    };
    fmt_s(
        tr(key, fallback),
        &[
            &PORT_LOWER_BOUND.to_string(),
            &PORT_HIGHER_BOUND.to_string(),
        ],
    )
}

/// `HttpUtil.getAvailablePort()` : port libre attribué par l'OS (bind sur le port 0).
pub fn available_port() -> u16 {
    std::net::TcpListener::bind(("0.0.0.0", 0))
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
        .unwrap_or(25564)
}

/// `HttpUtil.isPortAvailable(port)` : peut-on se lier au port ?
pub fn is_port_available(port: u16) -> bool {
    std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
}

/// `ShareToLanScreen.tryParsePort` : renvoie `(port à mémoriser, erreur éventuelle)`.
///
/// - champ vide → nouveau port auto, pas d'erreur ;
/// - 1024..=65535 → ce port, erreur `Unavailable` s'il est déjà pris ;
/// - hors bornes / non numérique → erreur `Invalid` (port régénéré si non numérique,
///   comme `NumberFormatException`).
pub fn try_parse_port(text: &str, current: u16) -> (u16, Option<PortError>) {
    if text.trim().is_empty() {
        return (available_port(), None);
    }
    match text.trim().parse::<i32>() {
        Ok(p) if (PORT_LOWER_BOUND as i32..=PORT_HIGHER_BOUND as i32).contains(&p) => {
            let p = p as u16;
            (
                p,
                if is_port_available(p) {
                    None
                } else {
                    Some(PortError::Unavailable)
                },
            )
        }
        Ok(_) => (current, Some(PortError::Invalid)),
        Err(_) => (available_port(), Some(PortError::Invalid)),
    }
}

// ─────────────────────────────── État de l'écran ─────────────────────────────

/// État de `ShareToLanScreen` (champs `gameMode`, `commands`, `port`, `portEdit`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareToLanState {
    /// Index dans `GAME_MODES` (`GameType` sélectionné).
    pub game_mode: usize,
    /// `CycleButton.onOffBuilder(this.commands)`.
    pub allow_commands: bool,
    /// Contenu de l'EditBox du port (vide → port auto).
    pub port_text: String,
    /// Port réellement utilisé (`this.port`).
    pub port: u16,
    /// Dernière validation (`tryParsePort`), pour l'état rouge/tooltip.
    pub port_error: Option<PortError>,
    /// `portEdit.isFocused()` : le champ est-il sélectionné (curseur visible,
    /// saisie clavier active) ?
    pub port_focused: bool,
}

impl Default for ShareToLanState {
    /// `init()` sans serveur intégré : mode = Survival, cheats désactivés.
    fn default() -> Self {
        Self::new(0, false)
    }
}

impl ShareToLanState {
    /// `init()` : `getDefaultGameType()` + `getWorldData().getAllowCommands()`.
    /// `game_mode` = index dans `GAME_MODES` (GameType.SURVIVAL → 0).
    pub fn new(game_mode: usize, allow_commands: bool) -> Self {
        Self {
            game_mode: game_mode.min(GAME_MODES.len() - 1),
            allow_commands,
            port_text: String::new(),
            port: available_port(),
            port_error: None,
            port_focused: false,
        }
    }

    /// `CycleButton.onPress` / `mouseScrolled` : avance (+1) ou recule (−1) avec bouclage
    /// (`Mth.positiveModulo`).
    pub fn cycle_game_mode(&mut self, forward: bool) {
        let n = GAME_MODES.len();
        self.game_mode = if forward {
            (self.game_mode + 1) % n
        } else {
            (self.game_mode + n - 1) % n
        };
    }

    /// `onOffBuilder` = `withValues(true, false)` : presser permute ON/OFF.
    pub fn toggle_allow_commands(&mut self) {
        self.allow_commands = !self.allow_commands;
    }

    /// `portEdit.setFocused(true)` : clic sur le champ → focus + curseur.
    pub fn focus_port(&mut self) {
        self.port_focused = true;
    }

    /// Clic ailleurs / fermeture de l'écran : `portEdit.setFocused(false)`.
    pub fn blur_port(&mut self) {
        self.port_focused = false;
    }

    /// Saisie clavier du champ port : chiffres uniquement, 5 caractères max,
    /// puis revalidation (responder `tryParsePort`). Ignorée sans focus.
    pub fn port_push_str(&mut self, text: &str) {
        if !self.port_focused {
            return;
        }
        for ch in text.chars() {
            if ch.is_ascii_digit() && self.port_text.chars().count() < PORT_MAX_DIGITS {
                self.port_text.push(ch);
            }
        }
        self.revalidate_port();
    }

    /// Backspace dans le champ port (`EditBox.deleteText(-1)`), puis revalidation.
    /// Ignoré sans focus.
    pub fn port_backspace(&mut self) {
        if !self.port_focused {
            return;
        }
        self.port_text.pop();
        self.revalidate_port();
    }

    /// Rejoue le responder `tryParsePort` sur le texte courant.
    fn revalidate_port(&mut self) {
        let text = self.port_text.clone();
        self.set_port_text(&text);
    }

    /// `portEdit.setResponder` → `tryParsePort` : mémorise texte, port et erreur.
    pub fn set_port_text(&mut self, text: &str) {
        self.port_text = text.to_string();
        let (port, err) = try_parse_port(text, self.port);
        self.port = port;
        self.port_error = err;
    }

    /// `button.active` : Start actif tant que le port est valide.
    pub fn start_enabled(&self) -> bool {
        self.port_error.is_none()
    }
}

// ─────────────────────────────── Tests ──────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn try_parse_port_bounds_and_availability() {
        // Hors bornes → erreur `Invalid`, port courant conservé.
        assert_eq!(
            try_parse_port("80", 25565),
            (25565, Some(PortError::Invalid))
        );
        assert_eq!(
            try_parse_port("999999", 25565),
            (25565, Some(PortError::Invalid))
        );
        // Non numérique → port régénéré + erreur `Invalid`.
        let (_, err) = try_parse_port("abc", 25565);
        assert_eq!(err, Some(PortError::Invalid));
        // Champ vide → nouveau port auto, pas d'erreur.
        let (port, err) = try_parse_port("   ", 25565);
        assert_eq!(err, None);
        assert!(port > 0);

        // Port dans les bornes déjà occupé → erreur `Unavailable`.
        let listener = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let busy = listener.local_addr().unwrap().port();
        if busy >= PORT_LOWER_BOUND {
            assert!(!is_port_available(busy));
            let (p, err) = try_parse_port(&busy.to_string(), 25565);
            assert_eq!(p, busy);
            assert_eq!(err, Some(PortError::Unavailable));
        }
    }

    #[test]
    fn state_cycles_and_port_text() {
        let mut st = ShareToLanState::default();
        assert_eq!(st.game_mode, 0);
        st.cycle_game_mode(false);
        assert_eq!(st.game_mode, GAME_MODES.len() - 1);
        st.cycle_game_mode(true);
        assert_eq!(st.game_mode, 0);
        st.toggle_allow_commands();
        assert!(st.allow_commands);
        // Saisie invalide → Start désactivé + message d'erreur non vide.
        st.set_port_text("42");
        assert!(!st.start_enabled());
        assert!(!port_error_message(st.port_error.unwrap()).is_empty());
    }

    /// Bornes Vanilla `tryParsePort` : 0 et 1 (< 1024) invalides, 65535 valide,
    /// 65536 (> 65535) invalide, non numérique invalide, champ vide = port auto.
    #[test]
    fn port_validation_bounds_0_1_65535_65536_abc() {
        assert_eq!(
            try_parse_port("0", 25565),
            (25565, Some(PortError::Invalid))
        );
        assert_eq!(
            try_parse_port("1", 25565),
            (25565, Some(PortError::Invalid))
        );
        // 65535 : dans les bornes ; seule l'indisponibilité (rare) est tolérée ici.
        let (p, err) = try_parse_port("65535", 25565);
        assert_eq!(p, 65535);
        assert_ne!(err, Some(PortError::Invalid));
        assert_eq!(
            try_parse_port("65536", 25565),
            (25565, Some(PortError::Invalid))
        );
        assert_eq!(try_parse_port("abc", 25565).1, Some(PortError::Invalid));
        assert_eq!(try_parse_port("", 25565).1, None);
    }

    /// Champ port : focus requis, chiffres uniquement, plafond 5 caractères,
    /// Backspace revalide (champ vide → port auto, Start actif).
    #[test]
    fn port_input_digits_only_capped_and_backspace() {
        let mut st = ShareToLanState::default();
        assert!(!st.port_focused);
        // Sans focus, la saisie est ignorée (clic requis sur le champ).
        st.port_push_str("123");
        assert_eq!(st.port_text, "");
        assert_eq!(st.port_error, None);

        st.focus_port();
        assert!(st.port_focused);
        // Lettres ignorées, chiffres conservés ; 123 < 1024 → invalide.
        st.port_push_str("12ab3");
        assert_eq!(st.port_text, "123");
        assert_eq!(st.port_error, Some(PortError::Invalid));
        assert!(!st.start_enabled());
        // Plafond 5 caractères.
        st.port_push_str("456789");
        assert_eq!(st.port_text, "12345");
        assert_ne!(
            st.port_error,
            Some(PortError::Invalid),
            "12345 est dans les bornes"
        );
        // Start suit exactement l'erreur (indisponibilité possible sur machine chargée).
        assert_eq!(st.start_enabled(), st.port_error.is_none());
        // Backspace revalide : 1234 (dans les bornes).
        st.port_backspace();
        assert_eq!(st.port_text, "1234");
        assert_ne!(st.port_error, Some(PortError::Invalid));
        // Champ vidé → nouveau port auto, plus d'erreur.
        for _ in 0..4 {
            st.port_backspace();
        }
        assert_eq!(st.port_text, "");
        assert_eq!(st.port_error, None);
        assert!(st.port > 0);
        assert!(st.start_enabled());
        // Défocus : la saisie ne passe plus.
        st.blur_port();
        st.port_push_str("9");
        assert_eq!(st.port_text, "");
    }
}
