// telemetry.rs - Façade de l'écran « Telemetry Data Collection » (portage fidèle 1.20.1
// de `client/gui/screens/telemetry/TelemetryInfoScreen.java` + `TelemetryEventWidget.java`).
//
// Le code est désormais réparti entre :
//   * `crate::data::telemetry_events` : données des événements (`TelemetryEvent`,
//     `EVENTS`) et construction des lignes du panneau (`WidgetLine`, helpers de contenu) ;
//   * `crate::ui::screens::telemetry` : géométrie (`TelemetryLayout`, `telemetry_layout`,
//     `telemetry_layout_sized`), découpe de texte (`gui_text_width`, `wrap_text`) et
//     dessin (`draw_telemetry`, `draw_event_widget`).
//
// Les chemins publics historiques sont conservés :
//   `crate::telemetry::telemetry_layout`, `draw_telemetry`, `TelemetryLayout`,
//   `wrap_text`, `gui_text_width` (utilisés par `src/app/**`).

pub use crate::data::telemetry_events::*;
pub use crate::ui::screens::telemetry::*;
