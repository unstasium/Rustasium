// tests.rs - Tests de l'écran « Telemetry Data Collection » : découpe de texte
// (`wrap_text`), géométrie (`telemetry_layout_sized`) et contenu du panneau.

use super::*;
use crate::data::telemetry_events::widget_content_tr;

/// Découpe de la vraie description (`telemetry_info.screen.description`) à
/// `largeur - 16` = 304 pour un écran 320 : 4 lignes, plus large ligne = 289.
#[test]
fn description_wraps_like_java() {
    let desc = "Collecting this data helps us improve Minecraft by guiding us in directions \
                that are relevant to our players.\nYou can also send in additional feedback \
                to help us keep improving Minecraft.";
    let lines = wrap_text(desc, 320.0 - MAX_WIDTH_MARGIN);
    assert_eq!(lines.len(), 4);
    assert_eq!(gui_text_width(&lines[0]), 289.0);
    assert_eq!(gui_text_width(&lines[1]), 245.0);
    assert_eq!(gui_text_width(&lines[2]), 285.0);
    assert_eq!(gui_text_width(&lines[3]), 101.0);
    // La description fait 4 × 9 = 36 de haut, le titre 125 de large.
    assert_eq!(gui_text_width("Telemetry Data Collection"), 125.0);
}

/// Positions 320×240 (métriques de l'écran réel ; `lang` n'est pas chargé en test).
#[test]
fn telemetry_layout_positions_320x240() {
    let l = telemetry_layout_sized(320.0, 240.0, 1.0, 125.0, 289.0, 36.0);
    // grid_x = 8 + (int)((320-332)/2)×... = 8 - 6 = 2 ; colonne de 316.
    assert_eq!(l.title_x, 97.0); // 2 + (int)((316-125)/2) = 2 + 95
    assert_eq!(l.title_y, 8.0);
    assert_eq!(l.description_y, 25.0);
    assert_eq!(l.description_cx, 159.0); // 2 + 13 + 144
    assert_eq!(l.give_feedback, [6.0, 69.0, 150.0, 20.0]); // 2+4 ; 25+36+8
    assert_eq!(l.open_data, [164.0, 69.0, 150.0, 20.0]);
    assert_eq!(l.widget, [20.0, 97.0, 280.0, 107.0]); // 2+18 ; 61+36 ; 240-97-36
    assert_eq!(l.privacy, [6.0, 212.0, 150.0, 20.0]); // 240-28
    assert_eq!(l.done, [164.0, 212.0, 150.0, 20.0]);

    // Échelle ×2 : toutes les positions en pixels sont doublées.
    let s2 = telemetry_layout_sized(320.0, 240.0, 2.0, 125.0, 289.0, 36.0);
    assert_eq!(s2.title_x, 194.0);
    assert_eq!(s2.title_y, 16.0);
    assert_eq!(s2.description_cx, 318.0);
    assert_eq!(s2.give_feedback, [12.0, 138.0, 300.0, 40.0]);
    assert_eq!(s2.open_data, [328.0, 138.0, 300.0, 40.0]);
    assert_eq!(s2.widget, [40.0, 194.0, 560.0, 214.0]);
    assert_eq!(s2.done, [328.0, 424.0, 300.0, 40.0]);
}

/// Une description plus large que la rangée de boutons élargit la colonne :
/// les boutons restent centrés sur la colonne (et non sur l'écran).
#[test]
fn telemetry_layout_wide_screen() {
    let l = telemetry_layout_sized(640.0, 240.0, 1.0, 125.0, 600.0, 18.0);
    // col_w = 600 → frame_w = 616 ; grid_x = 8 + (640-616)/2 = 20.
    assert_eq!(l.title_x, 257.0); // 20 + (int)((600-125)/2) = 20 + 237
                                  // row_x = 20 + (int)((600-316)/2) = 162 → 1er bouton à 166.
    assert_eq!(l.give_feedback, [166.0, 51.0, 150.0, 20.0]); // y = 25+18+8
    assert_eq!(l.open_data, [324.0, 51.0, 150.0, 20.0]);
    // widget : y = 51+20+8 = 79, h = 240-97-18 = 125.
    assert_eq!(l.widget, [20.0, 79.0, 600.0, 125.0]);
    assert_eq!(l.privacy, [166.0, 212.0, 150.0, 20.0]);
}

/// Contenu du panneau (niveau minimal) : seuls les événements requis sont listés,
/// avec en-têtes « (Required) » et la ligne « Included Data » soulignée.
#[test]
fn widget_content_required_only() {
    let tr = |key: &str| match key {
        "telemetry.event.required" => "%s (Required)".to_string(),
        "telemetry.event.optional" => "%s (Optional)".to_string(),
        _ => key.to_string(),
    };
    let (lines, h) = widget_content_tr(272.0, false, &tr);
    assert!(h > 107.0); // contenu plus haut que le panneau 320×240 → barre visible
    let required = lines
        .iter()
        .filter(|l| l.text.contains("(Required)"))
        .count();
    let optional = lines
        .iter()
        .filter(|l| l.text.contains("(Optional)"))
        .count();
    assert_eq!(required, 2); // world_loaded + world_unloaded
    assert_eq!(optional, 0);
    assert!(lines[0].text.contains("world_loaded"));
    assert!(lines
        .iter()
        .any(|l| l.underline && l.text == "telemetry_info.property_title"));

    // Niveau étendu : les 4 événements optionnels sont ajoutés.
    let (lines_all, h_all) = widget_content_tr(272.0, true, &tr);
    assert_eq!(
        lines_all
            .iter()
            .filter(|l| l.text.contains("(Required)"))
            .count(),
        2
    );
    assert_eq!(
        lines_all
            .iter()
            .filter(|l| l.text.contains("(Optional)"))
            .count(),
        4
    );
    assert!(h_all > h);
}
