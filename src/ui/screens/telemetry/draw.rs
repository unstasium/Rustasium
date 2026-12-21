// draw.rs - Dessin de l'écran « Telemetry Data Collection » (fond dirt, titre,
// description, boutons et panneau `TelemetryEventWidget`).
//
// Extrait de `telemetry.rs` : la géométrie, les constantes et les helpers de
// texte vivent dans `mod.rs`.

use super::{
    gui_text_width, jint, wrap_text, TelemetryLayout, COLOR_GRAY, COLOR_WHITE, LINE_HEIGHT,
    MAX_WIDTH_MARGIN, WIDGET_INNER_PADDING,
};
use crate::data::telemetry_events::widget_content;
use crate::menu::{draw_button_labeled, draw_dirt_background, hit};
use crate::minecraft_data::lang;
use crate::render::gui::GuiRenderer;

// Couleurs du widget (ARGB Vanilla) -----------------------------------------
/// Bordure du widget centré : `BORDER_COLOR_FOCUSED` = 0xFFFFFFFF (focus initial).
const BORDER_FOCUSED: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Fond du widget : `BACKGROUND_COLOR` = 0xFF000000.
const BACKGROUND_BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// Barre de défilement : 0xFF808080 puis 0xFFC0C0C0.
const SCROLLBAR: [f32; 4] = [0.501_960_8, 0.501_960_8, 0.501_960_8, 1.0];
/// Intérieur de la barre de défilement : 0xFFC0C0C0.
const SCROLLBAR_INNER: [f32; 4] = [0.752_941_2, 0.752_941_2, 0.752_941_2, 1.0];

/// Dessine le `TelemetryEventWidget` : `renderBackground` (bordure + fond noir),
/// contenu (traduit de `x + 4, y + 4 - scroll`, ici scroll = 0) et `renderDecorations`
/// (barre de défilement). La bordure est blanche : le widget a le focus initial
/// (`setInitialFocus`). Le contenu est réputé découpé (`enableScissor(x+1, y+1,
/// x+width-1, y+height-1)`) : faute de scissor dans `GuiRenderer`, on saute les
/// lignes qui ne tiennent pas entièrement dans la zone intérieure.
fn draw_event_widget(gui: &mut GuiRenderer, scale: f32, widget: [f32; 4], telemetry_level: usize) {
    let [wx, wy, ww, wh] = widget;
    if ww <= 0.0 || wh <= 0.0 {
        return;
    }
    // renderBorder : bordure puis fond noir intérieur (fill(x+1, y+1, x+w-1, y+h-1)).
    gui.draw_rect(widget, BORDER_FOCUSED);
    gui.draw_rect(
        [wx + scale, wy + scale, ww - 2.0 * scale, wh - 2.0 * scale],
        BACKGROUND_BLACK,
    );

    // Contenu : containerWidth = width - totalInnerPadding (8).
    let inner_w = ww / scale - 2.0 * WIDGET_INNER_PADDING;
    let (lines, inner_h) = widget_content(inner_w, telemetry_level >= 2);

    let origin_x = wx + WIDGET_INNER_PADDING * scale;
    let origin_y = wy + WIDGET_INNER_PADDING * scale;
    let clip_top = wy + scale;
    let clip_bottom = wy + wh - scale;
    for line in &lines {
        let x = origin_x + line.x * scale;
        let y = origin_y + line.y * scale;
        if y < clip_top || y + LINE_HEIGHT * scale > clip_bottom {
            continue;
        }
        gui.draw_text(&line.text, x, y, scale, line.color);
        if line.underline {
            // `Font` : segment [x + f7 - 1, x + f7 + largeur] à y + 9 (ombre f7 = 1).
            let lw = gui_text_width(&line.text);
            gui.draw_rect(
                [x, y + LINE_HEIGHT * scale, (lw + 1.0) * scale, scale],
                line.color,
            );
        }
    }

    // renderDecorations → renderScrollBar (scrollAmount = 0 : poignée en haut).
    if inner_h > wh / scale {
        let content_h = inner_h + 4.0;
        // getScrollBarHeight = clamp((int)(height² / getContentHeight()), 32, height).
        let hg = wh / scale;
        let bar_h_g = jint(hg * hg / content_h).max(32.0).min(hg);
        let bar_h = bar_h_g * scale;
        let bx = wx + ww;
        gui.draw_rect([bx, wy, 8.0 * scale, bar_h], SCROLLBAR);
        gui.draw_rect(
            [bx, wy, 7.0 * scale, (bar_h_g - 1.0) * scale],
            SCROLLBAR_INNER,
        );
    }
}

/// Dessine l'écran complet : fond dirt, titre, description, boutons, panneau d'événements.
///
/// `telemetry_level` : 0 = télémétrie désactivée (« None », bascule inactive),
/// 1 = minimale (« Minimal », événements requis), ≥ 2 = étendue (« All », + optionnels).
pub fn draw_telemetry(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &TelemetryLayout,
    telemetry_level: usize,
    mouse: (f32, f32),
) {
    let (sw, _sh) = gui.screen;
    let gw = sw / scale;

    // `Screen.renderBackground` → `renderDirtBackground`.
    draw_dirt_background(gui, scale, 0.0);

    // Titre : StringWidget blanc (avec ombre).
    gui.draw_text(
        lang("telemetry_info.screen.title"),
        l.title_x,
        l.title_y,
        scale,
        COLOR_WHITE,
    );

    // Description : MultiLineTextWidget centré, style GRAY, largeur max = gw - 16.
    let desc_lines = wrap_text(
        lang("telemetry_info.screen.description"),
        gw - MAX_WIDTH_MARGIN,
    );
    let mut y = l.description_y;
    for line in &desc_lines {
        let lw = gui_text_width(line);
        let x = l.description_cx - (lw * 0.5).floor() * scale;
        gui.draw_text(line, x, y, scale, COLOR_GRAY);
        y += LINE_HEIGHT * scale;
    }

    // Rangée du haut : « Give Feedback » / « Open My Data ».
    let fb_hover = hit(l.give_feedback, mouse.0, mouse.1);
    let od_hover = hit(l.open_data, mouse.0, mouse.1);
    draw_button_labeled(
        gui,
        l.give_feedback,
        lang("telemetry_info.button.give_feedback"),
        fb_hover,
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.open_data,
        lang("telemetry_info.button.show_data"),
        od_hover,
        false,
        scale,
    );

    // Panneau d'événements (`TelemetryEventWidget`), dessiné avant les boutons du bas.
    draw_event_widget(gui, scale, l.widget, telemetry_level);

    // Rangée du bas : bascule « Data Collection : None/Minimal/All » puis « Done ».
    let disabled = telemetry_level == 0;
    let state = match telemetry_level {
        0 => lang("options.telemetry.state.none"),
        1 => lang("options.telemetry.state.minimal"),
        _ => lang("options.telemetry.state.all"),
    };
    // CycleButton : `CommonComponents.optionNameValue(name, valeur)` = "options.generic_value".
    let toggle_label = lang("options.generic_value")
        .replacen("%s", lang("options.telemetry.button"), 1)
        .replace("%s", state);
    let pt_hover = !disabled && hit(l.privacy, mouse.0, mouse.1);
    draw_button_labeled(gui, l.privacy, &toggle_label, pt_hover, disabled, scale);
    let done_hover = hit(l.done, mouse.0, mouse.1);
    draw_button_labeled(gui, l.done, lang("gui.done"), done_hover, false, scale);
}
