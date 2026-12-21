// ui/screens/advancements.rs — façade de l'écran « Advancements ».
//
// L'implémentation complète (géométrie Vanilla `AdvancementsScreen` /
// `AdvancementTab` / `AdvancementWidget`, arbres réels, onglets `tabs.png`,
// cadres `widgets.png`, défilement, tooltips) vit dans `crate::advancements` :
// c'est le module historique appelé par `app/gui.rs`, `app/keyboard.rs` et
// `app/events.rs`. Ce fichier ne duplique rien : il expose la même API sous le
// chemin `ui::screens::advancements`, conformément à l'organisation
// « un fichier par écran » de `ui::screens`.
//
// Référence Java : `client/gui/screens/advancements/AdvancementsScreen.java`
// (voir l'en-tête de `src/advancements.rs` pour le détail des constantes et des
// écarts assumés).

pub use crate::advancements::*;
