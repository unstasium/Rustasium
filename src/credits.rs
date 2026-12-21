// credits.rs — façade de compatibilité : le chargement des textes de crédits vit
// dans `crate::data::credits_text` et le layout/rendu dans
// `crate::ui::screens::credits`. Ces ré-exports gardent `crate::credits::*`
// fonctionnel pour `src/app/**` (`load_credits`, `credits_layout`, `draw_credits`,
// `end_scroll`, `SCROLL_SPEED`, `content_height`).
pub use crate::data::credits_text::*;
pub use crate::ui::screens::credits::*;
