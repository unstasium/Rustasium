// data/onboarding_text.rs — libellés et état du narrateur de l'écran d'accueil
// « Accessibilité » (façade : `crate::onboarding`). Extrait de l'ancien
// `src/onboarding.rs` ; le layout et le rendu vivent dans
// `crate::ui::screens::onboarding`.
//
// Libellés (`language.json`) : `accessibility.onboarding.screen.title` (texte d'accueil),
// `options.narrator` / `options.narrator.{off,all,chat,system}` / `options.narrator.notavailable`,
// `options.generic_value` (« %s: %s »), `options.accessibility.title`, `options.language`, `gui.continue`.
//
// Le bouton narrateur affiche `CommonComponents.optionNameValue(options.narrator, NarratorStatus.getName())`
// soit « Narrator: OFF / Narrates All / Narrates Chat / Narrates System », ou « Narrator: Not Available »
// (`options.narrator.notavailable`) quand le narrateur est indisponible ; il est alors désactivé.

use crate::minecraft_data::lang;
use crate::render::gui::char_width;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

// ─────────────────────────── État du bouton narrateur ───────────────────────────

/// Narrateur actif (`Minecraft.getNarrator().isActive()`) : bouton actif ou désactivé.
static NARRATOR_AVAILABLE: AtomicBool = AtomicBool::new(false);
/// Index du statut courant dans `NarratorStatus` (OFF, ALL, CHAT, SYSTEM).
static NARRATOR_INDEX: AtomicU32 = AtomicU32::new(0);

/// Renseigne l'état du narrateur (à appeler avant `onboarding_layout` / `draw_onboarding`).
pub fn set_narrator_state(available: bool, index: u32) {
    NARRATOR_AVAILABLE.store(available, Ordering::Relaxed);
    NARRATOR_INDEX.store(index, Ordering::Relaxed);
}

/// État courant du narrateur (disponible ?, index du statut), lu par `onboarding_layout`.
pub(crate) fn narrator_state() -> (bool, u32) {
    (
        NARRATOR_AVAILABLE.load(Ordering::Relaxed),
        NARRATOR_INDEX.load(Ordering::Relaxed),
    )
}

/// Statuts de `NarratorStatus` : clé de traduction + libellé anglais de repli.
pub const NARRATOR_STATUSES: [(&str, &str); 4] = [
    ("options.narrator.off", "OFF"),
    ("options.narrator.all", "Narrates All"),
    ("options.narrator.chat", "Narrates Chat"),
    ("options.narrator.system", "Narrates System"),
];

/// Traduction d'une clé, ou repli anglais si `language.json` n'est pas chargé.
///
/// Partagée avec le rendu des boutons (`crate::ui::screens::onboarding`).
pub(crate) fn label(key: &str, fallback: &'static str) -> &'static str {
    let s = lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// `CommonComponents.optionNameValue` : `options.generic_value` (« %s: %s »).
fn option_name_value(caption: &str, value: &str) -> String {
    let fmt = lang("options.generic_value");
    if fmt.is_empty() {
        format!("{caption}: {value}")
    } else {
        fmt.replacen("%s", caption, 1).replacen("%s", value, 1)
    }
}

/// Libellé du `CycleButton` du narrateur (« Narrator: OFF », « Narrator: Not Available », …).
pub fn narrator_label(available: bool, index: u32) -> String {
    let value = if available {
        let (key, fb) = NARRATOR_STATUSES[(index as usize).min(NARRATOR_STATUSES.len() - 1)];
        label(key, fb)
    } else {
        label("options.narrator.notavailable", "Not Available")
    };
    option_name_value(label("options.narrator", "Narrator"), value)
}

// ──────────────────────────── Texte d'accueil (titre) ───────────────────────────

/// Texte d'accueil de l'écran (c'est aussi `Screen.title` en Java).
const FALLBACK_TEXT: &str = "Welcome to Minecraft!\n\nWould you like to enable the Narrator or visit the Accessibility Settings?";

/// `accessibility.onboarding.screen.title` (repli anglais si les traductions ne sont pas chargées).
pub fn onboarding_text() -> &'static str {
    label("accessibility.onboarding.screen.title", FALLBACK_TEXT)
}

/// Textes de l'accueil découpés comme `MultiLineLabel.create(font, title, width)` :
/// lignes forcées par `\n` (ligne vide conservée), puis retour à la ligne sur `max_gui_w`.
pub fn onboarding_text_lines(max_gui_w: f32) -> Vec<String> {
    let mut out = Vec::new();
    for hard in onboarding_text().split('\n') {
        if hard.is_empty() {
            // `StringSplitter.splitLines` conserve la ligne vide d'un « \n\n ».
            out.push(String::new());
        } else {
            out.extend(wrap_line(hard, max_gui_w));
        }
    }
    out
}

/// Équivalent pratique de `StringSplitter` : coupe aux espaces (l'espace de coupure est consommé),
/// et coupe un mot trop long caractère par caractère (`font.split`).
fn wrap_line(text: &str, max_w: f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if text_width_gui(&candidate) <= max_w {
            current = candidate;
            continue;
        }
        if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
        if text_width_gui(word) > max_w {
            let mut piece = String::new();
            for ch in word.chars() {
                let cand = format!("{piece}{ch}");
                if !piece.is_empty() && text_width_gui(&cand) > max_w {
                    out.push(std::mem::take(&mut piece));
                }
                piece.push(ch);
            }
            current = piece;
        } else {
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Largeur d'un texte en unités GUI, d'après la table de glyphes de la police par défaut
/// (`render::gui::char_width`). Le `GuiRenderer` mesure la police depuis `font/ascii.png` ;
/// cet estimateur en est très proche et rend le layout indépendant du renderer.
///
/// Partagée avec `onboarding_layout` (`crate::ui::screens::onboarding`).
pub(crate) fn text_width_gui(text: &str) -> f32 {
    text.chars().map(|c| char_width(c) as f32).sum()
}
