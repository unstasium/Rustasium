// menu.rs — façade de compatibilité : le code vit dans `crate::ui` (ui/mod.rs,
// ui/hud.rs, ui/container.rs, ui/screens/*). Ces ré-exports gardent `crate::menu::*`
// fonctionnel pour le reste du crate (main.rs, app/*, pause.rs, …).
pub use crate::ui::container::*;
pub use crate::ui::hud::*;
pub use crate::ui::screens::create_world::*;
pub use crate::ui::screens::game_rules::*;
pub use crate::ui::screens::multiplayer::*;
pub use crate::ui::screens::options::*;
pub use crate::ui::screens::packs::*;
pub use crate::ui::screens::select_world::*;
pub use crate::ui::screens::title::*;
pub use crate::ui::*;
