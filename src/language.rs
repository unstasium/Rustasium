// language.rs - Écran « Language... » (LanguageSelectScreen) — portage fidèle 1.20.1
//
// Géométrie extraite de `LanguageSelectScreen.java` / `AbstractSelectionList.java`
// (unités GUI, multipliées par `scale` pour obtenir des pixels) :
//   - titre centré en (width/2, 16), blanc
//   - avertissement centré en (width/2, height − 56), gris 0x808080 :
//     « (options.languageWarning) »
//   - liste : x0=0, y0=32, y1=height−65+4=height−61, pas 18 ;
//     ligne : largeur 220+50=270, texte centré en width/2 à y+1
//   - sélection : cadre 0x808080 (liste non focalisée) puis fond noir
//   - scrollbar : x = width/2+124+20, largeur 6
//   - boutons (init()) : « Force Unicode Font: ON/OFF » puis « Done »,
//     tous deux en (…, height−38, 150×20)
use crate::minecraft_data::lang;
use crate::render::gui::GuiRenderer;
use crate::statistics::ScreenBackground;
use std::sync::atomic::{AtomicBool, Ordering};

/// Texture de fond des listes/menus (options_background.png).
const BG: &str = "minecraft_textures_gui_options_background";

/// État du bouton « Force Unicode Font » (`Options.forceUnicodeFont`, défaut OFF).
static FORCE_UNICODE: AtomicBool = AtomicBool::new(false);

/// `Options.forceUnicodeFont().get()`.
pub fn force_unicode() -> bool {
    FORCE_UNICODE.load(Ordering::Relaxed)
}

/// `Options.forceUnicodeFont().set(v)`.
pub fn set_force_unicode(v: bool) {
    FORCE_UNICODE.store(v, Ordering::Relaxed);
}

/// Traduction en_us avec repli si `language.json` n'est pas chargé.
fn tr(key: &str, fallback: &str) -> String {
    let s = lang(key);
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

/// Layout de `LanguageSelectScreen` : rects exacts en pixels (= GUI × `scale`).
pub struct LanguageSelectLayout {
    /// y du titre : 16.
    pub title_y: f32,
    /// y de l'avertissement : height − 56.
    pub warning_y: f32,
    /// Zone de liste [0, 32, width, height−61−32].
    pub list: [f32; 4],
    /// Largeur d'une ligne : 220 + 50 = 270.
    pub row_width: f32,
    /// x du texte/ligne : width/2 − 133 (`getRowLeft`, x0 + width/2 − 270/2 + 2).
    pub row_left: f32,
    /// Hauteur d'une ligne : 18.
    pub item_height: f32,
    /// x de la scrollbar : width/2 + 124 + 20 (largeur 6).
    pub scrollbar_x: f32,
    /// Bouton « Force Unicode Font » : (width/2 − 155, height − 38, 150×20).
    /// NB : la 2e entrée de `init()` de 1.20.1 est Force Unicode, pas « Open Folder ».
    pub force_unicode: [f32; 4],
    /// Bouton « Done » : (width/2 − 155 + 160, height − 38, 150×20).
    pub done: [f32; 4],
}

/// Reproduit `LanguageSelectScreen.init()` + le constructeur de
/// `LanguageSelectionList` (y0=32, y1=height−65+4, pas 18).
pub fn language_select_layout(gw: f32, gh: f32, scale: f32) -> LanguageSelectLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    LanguageSelectLayout {
        title_y: 16.0 * scale,
        warning_y: (gh - 56.0) * scale,
        list: r(0.0, 32.0, gw, gh - 61.0 - 32.0),
        row_width: 270.0 * scale,             // getRowWidth() = 220 + 50
        row_left: (gw / 2.0 - 133.0) * scale, // getRowLeft()
        item_height: 18.0 * scale,
        scrollbar_x: (gw / 2.0 + 144.0) * scale, // getScrollbarPosition() + 20
        force_unicode: r(gw / 2.0 - 155.0, gh - 38.0, 150.0, 20.0),
        done: r(gw / 2.0 - 155.0 + 160.0, gh - 38.0, 150.0, 20.0),
    }
}

/// Rectangle cliquable (pixels) d'une entrée de la liste, façon
/// `AbstractSelectionList.getEntryAtPosition` : x = width/2 − 135, pas 18.
pub fn language_entry_rect(gw: f32, scale: f32, i: usize, scroll: f64) -> [f32; 4] {
    let x = gw / 2.0 - 135.0;
    let y = 36.0 - scroll.max(0.0) as f32 + i as f32 * 18.0;
    [x * scale, y * scale, 270.0 * scale, 18.0 * scale]
}

/// Langues connues (nom, région) telles que déclarées par le pack vanilla
/// (`pack.mcmeta` → LanguageInfo.toComponent() = « Nom (Région) »).
const KNOWN_LANGUAGES: &[(&str, &str, &str)] = &[
    ("en_us", "English", "US"),
    ("en_gb", "English", "United Kingdom"),
    ("de_de", "Deutsch", "Deutschland"),
    ("fr_fr", "Français", "France"),
    ("fr_ca", "Français", "Canada"),
    ("es_es", "Español", "España"),
    ("es_mx", "Español", "México"),
    ("es_ar", "Español", "Argentina"),
    ("it_it", "Italiano", "Italia"),
    ("pt_br", "Português", "Brasil"),
    ("pt_pt", "Português", "Portugal"),
    ("nl_nl", "Nederlands", "Nederland"),
    ("pl_pl", "Polski", "Polska"),
    ("ru_ru", "Русский", "Россия"),
    ("uk_ua", "Українська", "Україна"),
    ("tr_tr", "Türkçe", "Türkiye"),
    ("sv_se", "Svenska", "Sverige"),
    ("cs_cz", "Čeština", "Česko"),
    ("da_dk", "Dansk", "Danmark"),
    ("fi_fi", "Suomi", "Suomi"),
    ("nb_no", "Norsk bokmål", "Norge"),
    ("hu_hu", "Magyar", "Magyarország"),
    ("ro_ro", "Română", "România"),
    ("ja_jp", "日本語", "日本"),
    ("ko_kr", "한국어", "대한민국"),
    ("zh_cn", "简体中文", "中国大陆"),
    ("zh_tw", "繁體中文", "台灣"),
];

/// Libellé d'une langue au format `LanguageInfo.toComponent()` : « Nom (Région) ».
pub fn language_display_name(code: &str) -> String {
    if let Some((_, name, region)) = KNOWN_LANGUAGES.iter().find(|(c, _, _)| *c == code) {
        return format!("{} ({})", name, region);
    }
    // Inconnue : « Xx (YY) » dérivé du code (vanilla ne listerait pas ce code).
    let mut parts = code.split('_');
    let name = parts.next().unwrap_or(code);
    let region = parts.next().unwrap_or("");
    let mut name = name.to_string();
    if let Some(first) = name.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    if region.is_empty() {
        name
    } else {
        format!("{} ({})", name, region.to_ascii_uppercase())
    }
}

/// Nom natif d'une langue lu dans son fichier (`language.name` / `language.region`),
/// comme `LanguageInfo.toComponent()` du pack Vanilla.
fn language_own_name(code: &str) -> Option<String> {
    let text =
        std::fs::read_to_string(format!("assets/minecraft/lang/{code}.json")).ok()?;
    let map: std::collections::HashMap<String, String> = serde_json::from_str(&text).ok()?;
    let name = map.get("language.name")?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let region = map
        .get("language.region")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    Some(match region {
        Some(region) => format!("{name} ({region})"),
        None => name,
    })
}

/// Langues disponibles, façon `LanguageManager.getLanguages()` (TreeMap trié
/// par code) : `(code, libellé « Nom (Région) »)`.
/// Scanne `assets/minecraft/lang/*.json` ; si seul `en_us` est présent ou si le
/// dossier est vide/absent, « English (US) » (en_us) est exposée.
/// Le résultat est mis en cache (les JSON de langue pèsent ~100 Mo au total).
pub fn available_languages() -> Vec<(String, String)> {
    static CACHE: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut codes: Vec<String> = std::fs::read_dir("assets/minecraft/lang")
                .map(|rd| {
                    rd.filter_map(|e| {
                        let p = e.ok()?.path();
                        let name = p.file_name()?.to_str()?.to_owned();
                        name.strip_suffix(".json").map(str::to_owned)
                    })
                    .collect()
                })
                .unwrap_or_default();
            codes.sort();
            codes.dedup();
            if codes.is_empty() {
                codes.push("en_us".to_string());
            }
            codes
                .into_iter()
                .map(|code| {
                    let display =
                        language_own_name(&code).unwrap_or_else(|| language_display_name(&code));
                    (code, display)
                })
                .collect()
        })
        .clone()
}

/// Dessine `LanguageSelectScreen` (fond dirt : ouverture depuis le titre).
///
/// Wrapper historique ; les appelants qui connaissent l'origine de l'écran
/// utilisent [`draw_language_select_with_background`].
pub fn draw_language_select(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &LanguageSelectLayout,
    languages: &[(String, String)],
    selected: usize,
    scroll: f64,
    mouse: (f32, f32),
) {
    draw_language_select_with_background(gui, scale, l, languages, selected, scroll, mouse, false);
}

/// Dessine `LanguageSelectScreen` :
/// fond Vanilla (`Screen.renderBackground`), zone de liste teintée 0.125 +
/// entrées (sélection surlignée), dégradés haut/bas, scrollbar, titre,
/// avertissement, puis les deux boutons.
///
/// `in_game` = écran ouvert depuis le menu pause : dégradé translucide
/// `#C0101010 → #D0101010` au lieu de la dirt.
pub fn draw_language_select_with_background(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &LanguageSelectLayout,
    languages: &[(String, String)],
    selected: usize,
    scroll: f64,
    mouse: (f32, f32),
    in_game: bool,
) {
    let (sw, sh) = gui.screen;
    let y0 = l.list[1];
    let y1 = l.list[1] + l.list[3];

    // Fond : Screen.renderBackground (dégradé en jeu, dirt sinon).
    ScreenBackground::for_in_game(in_game).draw(gui, scale);
    // Zone de liste : AbstractSelectionList.renderBackground (teinte 0.125).
    gui.draw_tiled_region(BG, l.list, 32.0 * scale, [0.125, 0.125, 0.125, 1.0]);

    // Entrées : getRowTop(i) = y0 + 4 − (int)scrollAmount + i·itemHeight.
    let sc = scroll.max(0.0) as i32 as f32;
    let mut max_bottom = y0;
    for (i, (_code, name)) in languages.iter().enumerate() {
        let top = y0 + (4.0 - sc) * scale + i as f32 * l.item_height;
        let bottom = top + l.item_height;
        if bottom < y0 || top > y1 {
            continue; // scissor [x0,y0..x1,y1] : entièrement hors liste.
        }
        if bottom > y1 {
            max_bottom = max_bottom.max(bottom);
        }
        if i == selected {
            // AbstractSelectionList.renderSelection(liste non focalisée) :
            // cadre 0xFF808080 puis intérieur 0xFF000000, hauteur = itemHeight.
            let x0 = sw / 2.0 - 135.0 * scale;
            let x1 = sw / 2.0 + 135.0 * scale;
            let rh = l.item_height - 4.0 * scale; // itemHeight − 4
            let gray = 128.0 / 255.0;
            gui.draw_rect(
                [x0, top - 2.0 * scale, x1 - x0, rh + 4.0 * scale],
                [gray, gray, gray, 1.0],
            );
            gui.draw_rect(
                [
                    x0 + scale,
                    top - scale,
                    (x1 - x0) - 2.0 * scale,
                    rh + 2.0 * scale,
                ],
                [0.0, 0.0, 0.0, 1.0],
            );
        }
        // Entry.render : drawCenteredString(font, language, width/2, y+1, blanc).
        let tw = gui.text_width(name, scale);
        gui.draw_text(
            name,
            (sw - tw) / 2.0,
            top + scale,
            scale,
            [1.0, 1.0, 1.0, 1.0],
        );
    }

    // renderTopAndBottom : dirt teinte 0.25 hors liste. Redessinée après les
    // entrées pour recouvrir leur débordement (l'API n'a pas de scissor).
    let dirt = [0.25, 0.25, 0.25, 1.0];
    if y0 > 0.0 {
        gui.draw_tiled_region(BG, [0.0, 0.0, sw, y0], 32.0 * scale, dirt);
    }
    if max_bottom > y1 {
        let h = (max_bottom - y1).min(sh - y1);
        if h > 0.0 {
            gui.draw_tiled_region(BG, [0.0, y1, sw, h], 32.0 * scale, dirt);
        }
    }

    // Dégradés 4 px (fillGradient noir opaque → transparent) en haut et en bas
    // de la liste, quantifiés en 4 bandes de 1 px GUI.
    for k in 0..4 {
        let y = k as f32 * scale;
        gui.draw_rect(
            [0.0, y0 + y, sw, scale],
            [0.0, 0.0, 0.0, 1.0 - (k as f32 + 0.5) / 4.0],
        );
        gui.draw_rect(
            [0.0, y1 - 4.0 * scale + y, sw, scale],
            [0.0, 0.0, 0.0, (k as f32 + 0.5) / 4.0],
        );
    }

    // Scrollbar (AbstractSelectionList.render) : piste noire 6 px + curseur.
    let n = languages.len() as f32;
    let inner = (l.list[3] / scale).max(1.0); // y1 − y0
    let max_pos = n * 18.0;
    let max_scroll = (max_pos - (inner - 4.0)).max(0.0);
    if max_scroll > 0.0 {
        let mut thumb = (inner * inner) / max_pos.max(1.0);
        thumb = thumb.max(32.0).min((inner - 8.0).max(32.0));
        let k = (sc * (inner - thumb) / max_scroll + l.list[1] / scale).max(l.list[1] / scale);
        let sbx = l.scrollbar_x;
        let sbw = 6.0 * scale;
        gui.draw_rect([sbx, y0, sbw, l.list[3]], [0.0, 0.0, 0.0, 1.0]);
        gui.draw_rect(
            [sbx, k * scale, sbw, thumb * scale],
            [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0],
        );
        gui.draw_rect(
            [sbx, k * scale, sbw - scale, (thumb - 1.0).max(0.0) * scale],
            [192.0 / 255.0, 192.0 / 255.0, 192.0 / 255.0, 1.0],
        );
    }

    // Titre (width/2, 16) puis avertissement « (…) » (width/2, height−56, gris).
    let title = tr("options.language", "Language...");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(
        &title,
        (sw - tw) / 2.0,
        l.title_y,
        scale,
        [1.0, 1.0, 1.0, 1.0],
    );

    let warn = format!(
        "({})",
        tr(
            "options.languageWarning",
            "Language translations may not be 100% accurate"
        )
    );
    let ww = gui.text_width(&warn, scale);
    let gray = 128.0 / 255.0;
    gui.draw_text(
        &warn,
        (sw - ww) / 2.0,
        l.warning_y,
        scale,
        [gray, gray, gray, 1.0],
    );

    // Boutons, dans l'ordre d'`init()` : Force Unicode Font, puis Done.
    let onoff = if force_unicode() {
        tr("options.on", "ON")
    } else {
        tr("options.off", "OFF")
    };
    let uf_label = format!(
        "{}: {}",
        tr("options.forceUnicodeFont", "Force Unicode Font"),
        onoff
    );
    crate::menu::draw_button_labeled(
        gui,
        l.force_unicode,
        &uf_label,
        crate::menu::hit(l.force_unicode, mouse.0, mouse.1),
        false,
        scale,
    );
    let done = tr("gui.done", "Done");
    crate::menu::draw_button_labeled(
        gui,
        l.done,
        &done,
        crate::menu::hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fenêtre 320×240 (scale 1) : positions Vanilla exactes.
    #[test]
    fn language_select_layout_320x240() {
        let l = language_select_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 16.0);
        assert_eq!(l.warning_y, 184.0); // height − 56
                                        // Liste : y0=32, y1=240−65+4=179 → hauteur 147.
        assert_eq!(l.list, [0.0, 32.0, 320.0, 147.0]);
        assert_eq!(l.row_width, 270.0); // 220 + 50
        assert_eq!(l.row_left, 27.0); // width/2 − 133
        assert_eq!(l.item_height, 18.0);
        assert_eq!(l.scrollbar_x, 304.0); // width/2 + 144
        assert_eq!(l.force_unicode, [5.0, 202.0, 150.0, 20.0]); // width/2 − 155
        assert_eq!(l.done, [165.0, 202.0, 150.0, 20.0]); // width/2 + 5
                                                         // Première entrée : x = width/2 − 135, y = y0 + 4.
        assert_eq!(
            language_entry_rect(320.0, 1.0, 0, 0.0),
            [25.0, 36.0, 270.0, 18.0]
        );
        // Décalage par le scroll (1 ligne = 18 px).
        assert_eq!(
            language_entry_rect(320.0, 1.0, 1, 18.0),
            [25.0, 36.0, 270.0, 18.0]
        );

        let l2 = language_select_layout(320.0, 240.0, 2.0);
        assert_eq!(l2.list, [0.0, 64.0, 640.0, 294.0]);
        assert_eq!(l2.force_unicode, [10.0, 404.0, 300.0, 40.0]);
        assert_eq!(l2.done, [330.0, 404.0, 300.0, 40.0]);
    }

    /// Fond de l'écran : dégradé translucide depuis le jeu, dirt sinon.
    #[test]
    fn language_background_selection() {
        assert_eq!(
            ScreenBackground::for_in_game(true),
            ScreenBackground::InGameGradient
        );
        assert_eq!(ScreenBackground::for_in_game(false), ScreenBackground::Dirt);
    }

    /// Le fichier français est valide et ne contient plus de clés d'UI custom.
    #[test]
    fn french_file_is_valid() {
        let text =
            std::fs::read_to_string("assets/minecraft/lang/fr_fr.json").expect("fr_fr.json livré");
        let map: std::collections::HashMap<String, String> =
            serde_json::from_str(&text).expect("JSON valide");
        assert!(map.contains_key("selectWorld.title"), "Vanilla présent");
        assert!(
            !map.keys().any(|k| k.starts_with("selectWorld.importJava")
                || k.starts_with("selectWorld.exportJava")),
            "aucune clé d'UI custom"
        );
    }

    /// `en_us` et `fr_fr` sont livrés (d'autres fichiers sont acceptés).
    #[test]
    fn available_languages_count() {
        let langs = available_languages();
        // Avec les assets réels, la liste est triée par code (af_za d'abord).
        let en = langs
            .iter()
            .find(|(code, _)| code == "en_us")
            .expect("en_us livré");
        assert_eq!(en.1, "English (United States)");
        assert!(
            langs.iter().any(|(code, label)| code == "fr_fr" && label == "Français (France)"),
            "français livré : {langs:?}"
        );
        assert_eq!(language_display_name("en_us"), "English (US)");
        assert_eq!(language_display_name("fr_fr"), "Français (France)");
        assert_eq!(language_display_name("xx_yy"), "Xx (YY)");
    }
}
