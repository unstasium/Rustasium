// alert.rs — façade de compatibilité : le code vit dans `crate::ui::screens::alert`
// (AlertScreen) et `crate::ui::screens::popup` (PopupScreen + géométrie/découpe des
// messages). Ces ré-exports gardent `crate::alert::*` fonctionnel pour le reste du crate :
//   alert_layout, draw_alert, alert_button_rect, alert_ok_label,
//   popup_layout, popup_layout_buttons, popup_button_rect, draw_popup, wrap_lines.
pub use crate::ui::screens::alert::*;
pub use crate::ui::screens::popup::*;
