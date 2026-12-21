// data/telemetry_events.rs - Données et contenu du `TelemetryEventWidget`
// (portage fidèle 1.20.1 de `TelemetryEventType` + `TelemetryEventWidget.ContentBuilder`).
//
// Ce module ne contient que les données (`TelemetryEvent`, `EVENTS`) et la
// construction des lignes du panneau (`WidgetLine`, en-têtes, propriétés).
// La géométrie du layout et le dessin vivent dans `crate::ui::screens::telemetry`.

use crate::minecraft_data::lang;
use crate::ui::screens::telemetry::{
    gui_text_width, jint, wrap_text, COLOR_GRAY, COLOR_WHITE, HEADER_PAD, LINE_HEIGHT,
};

/// Un type d'événement télémétrique (`TelemetryEventType`).
struct TelemetryEvent {
    /// Clé `telemetry.event.<id>.title` / `.description`.
    id: &'static str,
    /// `isOptIn()` (événement optionnel, listé seulement si la télémétrie étendue est active).
    opt_in: bool,
    /// `properties()` dans l'ordre de déclaration.
    properties: &'static [&'static str],
}

/// `TelemetryEventType.values()` trié par `Comparator.comparing(isOptIn)` (tri stable) :
/// requis (world_loaded, world_unloaded) puis optionnels (performance_metrics,
/// world_load_times, advancement_made, game_load_times).
/// Les listes reprennent GLOBAL_PROPERTIES (10) et WORLD_SESSION_PROPERTIES (GLOBAL + 3).
const EVENTS: [TelemetryEvent; 6] = [
    TelemetryEvent {
        id: "world_loaded",
        opt_in: false,
        // WORLD_SESSION + game_mode + realms_map_content
        properties: &[
            "user_id",
            "client_id",
            "minecraft_session_id",
            "game_version",
            "operating_system",
            "platform",
            "client_modded",
            "launcher_name",
            "event_timestamp_utc",
            "opt_in",
            "world_session_id",
            "server_modded",
            "server_type",
            "game_mode",
            "realms_map_content",
        ],
    },
    TelemetryEvent {
        id: "world_unloaded",
        opt_in: false,
        // WORLD_SESSION + seconds_since_load + ticks_since_load
        properties: &[
            "user_id",
            "client_id",
            "minecraft_session_id",
            "game_version",
            "operating_system",
            "platform",
            "client_modded",
            "launcher_name",
            "event_timestamp_utc",
            "opt_in",
            "world_session_id",
            "server_modded",
            "server_type",
            "seconds_since_load",
            "ticks_since_load",
        ],
    },
    TelemetryEvent {
        id: "performance_metrics",
        opt_in: true,
        // WORLD_SESSION + frame_rate_samples, render_time_samples, used_memory_samples,
        // number_of_samples, render_distance, dedicated_memory_kb
        properties: &[
            "user_id",
            "client_id",
            "minecraft_session_id",
            "game_version",
            "operating_system",
            "platform",
            "client_modded",
            "launcher_name",
            "event_timestamp_utc",
            "opt_in",
            "world_session_id",
            "server_modded",
            "server_type",
            "frame_rate_samples",
            "render_time_samples",
            "used_memory_samples",
            "number_of_samples",
            "render_distance",
            "dedicated_memory_kb",
        ],
    },
    TelemetryEvent {
        id: "world_load_times",
        opt_in: true,
        // WORLD_SESSION + world_load_time_ms + new_world
        properties: &[
            "user_id",
            "client_id",
            "minecraft_session_id",
            "game_version",
            "operating_system",
            "platform",
            "client_modded",
            "launcher_name",
            "event_timestamp_utc",
            "opt_in",
            "world_session_id",
            "server_modded",
            "server_type",
            "world_load_time_ms",
            "new_world",
        ],
    },
    TelemetryEvent {
        id: "advancement_made",
        opt_in: true,
        // WORLD_SESSION + advancement_id + advancement_game_time
        properties: &[
            "user_id",
            "client_id",
            "minecraft_session_id",
            "game_version",
            "operating_system",
            "platform",
            "client_modded",
            "launcher_name",
            "event_timestamp_utc",
            "opt_in",
            "world_session_id",
            "server_modded",
            "server_type",
            "advancement_id",
            "advancement_game_time",
        ],
    },
    TelemetryEvent {
        id: "game_load_times",
        opt_in: true,
        // GLOBAL + load_time_total_time_ms, load_time_pre_window_ms, load_time_bootstrap_ms,
        // load_time_loading_overlay_ms
        properties: &[
            "user_id",
            "client_id",
            "minecraft_session_id",
            "game_version",
            "operating_system",
            "platform",
            "client_modded",
            "launcher_name",
            "event_timestamp_utc",
            "opt_in",
            "load_time_total_time_ms",
            "load_time_pre_window_ms",
            "load_time_bootstrap_ms",
            "load_time_loading_overlay_ms",
        ],
    },
];

/// Une ligne prête à dessiner dans le panneau (coordonnées relatives au contenu :
/// origine = widget + padding intérieur 4, avant défilement).
pub(crate) struct WidgetLine {
    pub(crate) text: String,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) color: [f32; 4],
    pub(crate) underline: bool,
}

/// `ContentBuilder.addHeader` : MultiLineTextWidget centré, paddingHorizontal 32.
fn push_centered(
    lines: &mut Vec<WidgetLine>,
    text: &str,
    mut y: f32,
    inner_w: f32,
    max_w: f32,
    color: [f32; 4],
) -> f32 {
    let wrapped = wrap_text(text, max_w);
    let child_w = wrapped
        .iter()
        .map(|l| gui_text_width(l))
        .fold(0.0f32, f32::max);
    // Cellule de largeur inner_w, xAlign 0.5, paddingHorizontal 32 (troncature Java).
    let x = jint(HEADER_PAD + (inner_w - child_w - 2.0 * HEADER_PAD) * 0.5);
    // `renderCentered(x + getWidth()/2)` : le centre divise par 2 en entier.
    let cx = x + (child_w * 0.5).floor();
    for line in wrapped {
        let lw = gui_text_width(&line);
        lines.push(WidgetLine {
            text: line,
            x: cx - (lw * 0.5).floor(),
            y,
            color,
            underline: false,
        });
        y += LINE_HEIGHT;
    }
    y
}

/// `ContentBuilder.addLine` : MultiLineTextWidget aligné à gauche, maxWidth = inner_w,
/// `pad_bottom` = `paddingBottom` de la cellule (2 pour « Included Data »).
fn push_left(
    lines: &mut Vec<WidgetLine>,
    text: &str,
    mut y: f32,
    inner_w: f32,
    pad_bottom: f32,
    underline: bool,
) -> f32 {
    let wrapped = wrap_text(text, inner_w);
    let count = wrapped.len();
    if count == 0 {
        // MultiLineLabel.EMPTY : hauteur nulle, mais la cellule garde son paddingBottom.
        return y + pad_bottom;
    }
    for (i, line) in wrapped.into_iter().enumerate() {
        lines.push(WidgetLine {
            text: line,
            x: 0.0,
            y,
            color: COLOR_WHITE,
            underline,
        });
        y += LINE_HEIGHT + if i + 1 == count { pad_bottom } else { 0.0 };
    }
    y
}

/// Contenu complet du panneau (ordre d'insertion de `ContentBuilder.build()`).
/// Retourne les lignes et la hauteur intérieure (`getInnerHeight`).
pub(crate) fn widget_content(inner_w: f32, include_opt_in: bool) -> (Vec<WidgetLine>, f32) {
    widget_content_tr(inner_w, include_opt_in, &|key| lang(key).to_string())
}

/// Idem `widget_content` mais avec une table de traduction injectable (tests sans `lang`).
pub(crate) fn widget_content_tr(
    inner_w: f32,
    include_opt_in: bool,
    tr: &dyn Fn(&str) -> String,
) -> (Vec<WidgetLine>, f32) {
    let header_max = (inner_w - 2.0 * HEADER_PAD).max(1.0);
    let mut lines: Vec<WidgetLine> = Vec::new();
    let mut y = 0.0f32;
    let mut first = true;
    for ev in EVENTS.iter() {
        if ev.opt_in && !include_opt_in {
            continue;
        }
        if !first {
            y += LINE_HEIGHT; // ContentBuilder.addSpacer(9) entre deux événements.
        }
        first = false;
        // En-tête : "World Loaded (Required)" / "(Optional)".
        let header_key = if ev.opt_in {
            "telemetry.event.optional"
        } else {
            "telemetry.event.required"
        };
        let title = tr(header_key).replace("%s", &tr(&format!("telemetry.event.{}.title", ev.id)));
        y = push_centered(&mut lines, &title, y, inner_w, header_max, COLOR_WHITE);
        // En-tête 2 : description (GRAY).
        let desc_key = format!("telemetry.event.{}.description", ev.id);
        y = push_centered(
            &mut lines,
            &tr(&desc_key),
            y,
            inner_w,
            header_max,
            COLOR_GRAY,
        );
        // addSpacer(9 / 2) = 4.
        y += 4.0;
        // « Included Data » (souligné, paddingBottom 2).
        y = push_left(
            &mut lines,
            &tr("telemetry_info.property_title"),
            y,
            inner_w,
            2.0,
            true,
        );
        // Propriétés (`TelemetryProperty.title()`).
        for prop in ev.properties {
            let key = format!("telemetry.property.{}.title", prop);
            y = push_left(&mut lines, &tr(&key), y, inner_w, 0.0, false);
        }
    }
    (lines, y)
}
