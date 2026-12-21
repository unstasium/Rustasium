// ui/screens/single_biome.rs — Écran de personnalisation **biome unique** :
// porté de `CreateBuffetWorldScreen.java` (client/gui/screens/, 1.20.1), éditeur
// du preset `single_biome_surface` (`FixedBiomeSource`).
//
// Géométrie Vanilla (unités GUI ; `width`/`height` = gw/gh, `scale` px/GUI) :
//   · fond        : `renderDirtBackground` (dirt 0.25)
//   · titre       : (width/2, 8) centré, blanc
//   · info        : « Please select a biome » (`createWorld.customize.buffet.biome`)
//                   (width/2, 28) centré, couleur 10526880 (0xA0A0A0)
//   · liste       : `ObjectSelectionList(width, height, 40, height−37, 16)`,
//                   largeur de rangée 220, barre à `width/2 + 124`
//   · entrées     : tous les biomes du registre triés par nom localisé
//                   (`Collator`), nom dessiné à (rowLeft+5, rowTop+2), blanc,
//                   sans ombre ; clé `biome.<ns>.<path>` si traduite, sinon
//                   l'identifiant `namespace:path` (comme le Java)
//   · Done / Cancel : (width/2 − 155 / +5, height − 28, 150, 20)
//   · Done actif si une entrée est sélectionnée (`list.getSelected() != null`)
//   · sélection initiale : biome courant de la source (`FixedBiomeSource`) ou
//     plains à défaut ; cliquer une entrée met à jour le biome sélectionné
//
// Écarts documentés :
//   · le tri `Collator.getInstance(Locale.getDefault())` est approché par une
//     comparaison insensible à la casse (pas de tables ICU dans le projet) ;
//   · le fond de liste utilise `draw_list_area` du projet (même géométrie et
//     teinte que `AbstractSelectionList.render`).

use std::sync::OnceLock;

use crate::render::gui::GuiRenderer;
use crate::ui::screens::flat_world::{
    all_biome_keys, default_row_left, is_known_biome, list_max_scroll, list_row_at,
    normalize_resource_location, row_top, DEFAULT_BIOME,
};
use crate::ui::{draw_button_labeled, draw_dirt_background, draw_list_area, hit, lang_or, WHITE};

/// Une entrée de la liste des biomes (`CreateBuffetWorldScreen.BiomeList.Entry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiomeEntry {
    /// Clé de registre (`minecraft:plains`).
    pub key: String,
    /// Nom affiché (`Component.translatable("biome.minecraft.<path>")` ou clé).
    pub name: String,
}

fn biome_language_key(key: &str) -> String {
    let (ns, path) = key.split_once(':').unwrap_or(("minecraft", key));
    format!("biome.{}.{}", ns, path.replace('/', "."))
}

fn biome_display_name(key: &str) -> String {
    let lang_key = biome_language_key(key);
    if crate::minecraft_data::lang_exists(&lang_key) {
        let translated = crate::minecraft_data::lang(&lang_key);
        if !translated.is_empty() {
            return translated.to_string();
        }
    }
    key.to_string()
}

fn sort_key(name: &str) -> String {
    // Approximation locale du `Collator` : casse ignorée puis comparaison brute.
    name.to_lowercase()
}

/// Biomes du registre (nom localisé + clé), triés comme `BiomeList`.
pub fn biome_entries() -> &'static [BiomeEntry] {
    static ENTRIES: OnceLock<Vec<BiomeEntry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let mut entries: Vec<BiomeEntry> = all_biome_keys()
            .iter()
            .map(|key| BiomeEntry {
                key: key.clone(),
                name: biome_display_name(key),
            })
            .collect();
        entries.sort_by(|a, b| {
            sort_key(&a.name)
                .cmp(&sort_key(&b.name))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.key.cmp(&b.key))
        });
        entries
    })
}

/// Index de l'entrée correspondant à un biome (clé normalisée).
pub fn biome_index(key: &str) -> Option<usize> {
    let canonical = normalize_resource_location(key)?;
    biome_entries().iter().position(|e| e.key == canonical)
}

/// Layout de `CreateBuffetWorldScreen`.
pub struct SingleBiomeLayout {
    pub title_y: f32,
    pub info_y: f32,
    pub list: [f32; 4],
    pub y0: f32,
    pub y1: f32,
    pub done: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn single_biome_layout(gw: f32, gh: f32, scale: f32) -> SingleBiomeLayout {
    let width = gw as i32;
    let height = gh as i32;
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    let y0 = 40.0;
    let y1 = gh - 37.0;
    SingleBiomeLayout {
        title_y: 8.0 * scale,
        info_y: 28.0 * scale,
        list: [0.0, y0 * scale, gw * scale, (y1 - y0) * scale],
        y0,
        y1,
        done: r((width / 2) as f32 - 155.0, height as f32 - 28.0, 150.0, 20.0),
        cancel: r((width / 2) as f32 + 5.0, height as f32 - 28.0, 150.0, 20.0),
    }
}

/// État de `CreateBuffetWorldScreen`.
#[derive(Clone, Debug)]
pub struct SingleBiomeState {
    /// Biome courant (`CreateBuffetWorldScreen.biome`), clé `minecraft:...`.
    pub biome: String,
    /// Index sélectionné dans `biome_entries()` (`None` = Done grisé).
    pub selected: Option<usize>,
    pub scroll: f64,
}

impl SingleBiomeState {
    /// Initialise sur le biome courant (ou plains si absent/inconnu), puis
    /// sélectionne son entrée dans la liste (`init` → `setSelected`).
    pub fn new(current: Option<&str>) -> Self {
        let biome = current
            .and_then(normalize_resource_location)
            .filter(|key| is_known_biome(key))
            .unwrap_or_else(|| DEFAULT_BIOME.to_string());
        let selected = biome_index(&biome);
        Self {
            biome,
            selected,
            scroll: 0.0,
        }
    }

    pub fn max_scroll(&self, gh: f32) -> f64 {
        list_max_scroll(biome_entries().len(), 40.0, gh - 37.0, 16.0)
    }

    pub fn scroll_by(&mut self, wheel: f32, gh: f32) {
        self.scroll = (self.scroll - wheel as f64 * 8.0).clamp(0.0, self.max_scroll(gh));
    }

    /// `BiomeList.setSelected` : met à jour le biome si une entrée est choisie.
    pub fn select_row(&mut self, row: usize) {
        if let Some(entry) = biome_entries().get(row) {
            self.selected = Some(row);
            self.biome = entry.key.clone();
        }
    }
}

/// Dessine `CreateBuffetWorldScreen`.
pub fn draw_single_biome(
    gui: &mut GuiRenderer,
    scale: f32,
    gw: f32,
    l: &SingleBiomeLayout,
    state: &SingleBiomeState,
    mouse: (f32, f32),
) {
    draw_dirt_background(gui, scale, 0.0);
    draw_list_area(gui, scale, l.list);

    let entries = biome_entries();
    let row_left = default_row_left(gw);
    let content_height = 12.0; // itemHeight 16 − 4
    let width = gw as i32;
    for (i, entry) in entries.iter().enumerate() {
        let top = row_top(l.y0, i, state.scroll, 16.0);
        if top + 16.0 < l.y0 || top > l.y1 {
            continue;
        }
        if state.selected == Some(i) {
            let left = (width - 220) / 2;
            let right = (width + 220) / 2;
            gui.draw_rect(
                [
                    left as f32 * scale,
                    (top - 2.0) * scale,
                    (right - left) as f32 * scale,
                    (content_height + 4.0) * scale,
                ],
                WHITE,
            );
            gui.draw_rect(
                [
                    (left + 1) as f32 * scale,
                    (top - 1.0) * scale,
                    (right - left - 2) as f32 * scale,
                    (content_height + 2.0) * scale,
                ],
                [0.0, 0.0, 0.0, 1.0],
            );
        }
        gui.draw_text_no_shadow(
            &entry.name,
            (row_left + 5.0) * scale,
            (top + 2.0) * scale,
            scale,
            WHITE,
        );
    }

    let title = lang_or(
        "createWorld.customize.buffet.title",
        "Buffet world customization",
    );
    let tw = gui.text_width(&title, scale);
    gui.draw_text(
        &title,
        (width / 2) as f32 * scale - tw / 2.0,
        l.title_y,
        scale,
        WHITE,
    );
    let info = lang_or("createWorld.customize.buffet.biome", "Please select a biome");
    let iw = gui.text_width(&info, scale);
    gui.draw_text(
        &info,
        (width / 2) as f32 * scale - iw / 2.0,
        l.info_y,
        scale,
        [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0],
    );

    draw_button_labeled(
        gui,
        l.done,
        &lang_or("gui.done", "Done"),
        hit(l.done, mouse.0, mouse.1),
        state.selected.is_none(),
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        &lang_or("gui.cancel", "Cancel"),
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );
}

/// Index de la ligne de biome sous `(mx, my)` pixels.
pub fn biome_row_at(
    mx: f32,
    my: f32,
    scale: f32,
    gw: f32,
    gh: f32,
    scroll: f64,
) -> Option<usize> {
    list_row_at(
        mx,
        my,
        scale,
        gw,
        40.0,
        gh - 37.0,
        scroll,
        16.0,
        biome_entries().len(),
        220.0,
        (gw as i32 / 2 + 124) as f32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_vanilla() {
        let l = single_biome_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 8.0);
        assert_eq!(l.info_y, 28.0);
        assert_eq!(l.list, [0.0, 40.0, 320.0, 163.0]);
        assert_eq!(l.done, [5.0, 212.0, 150.0, 20.0]);
        assert_eq!(l.cancel, [165.0, 212.0, 150.0, 20.0]);
        let s = single_biome_layout(320.0, 240.0, 2.0);
        assert_eq!(s.done, [10.0, 424.0, 300.0, 40.0]);
    }

    #[test]
    fn biomes_are_registry_entries_sorted_and_localized() {
        let initialized = crate::minecraft_data::init();
        let entries = biome_entries();
        assert_eq!(entries.len(), 64, "64 biomes dans le registre 1.20.1");
        assert!(entries.iter().any(|e| e.key == "minecraft:plains"));
        assert!(entries.iter().any(|e| e.key == "minecraft:the_void"));
        // Tri approximatif Collator : Badlands avant Bamboo Jungle.
        if initialized {
            let badlands = biome_index("minecraft:badlands").unwrap();
            let bamboo = biome_index("minecraft:bamboo_jungle").unwrap();
            assert!(badlands < bamboo, "Badlands doit précéder Bamboo Jungle");
            assert_eq!(entries[badlands].name, "Badlands");
            assert_eq!(biome_display_name("minecraft:plains"), "Plains");
        }
        for w in entries.windows(2) {
            let a = sort_key(&w[0].name);
            let b = sort_key(&w[1].name);
            assert!(a <= b, "liste non triée : {:?} > {:?}", w[0].name, w[1].name);
        }
        // Clé de langue `biome.<ns>.<path avec / → .>`.
        assert_eq!(
            biome_language_key("minecraft:plains"),
            "biome.minecraft.plains"
        );
        assert_eq!(
            biome_language_key("minecraft:deep_dark"),
            "biome.minecraft.deep_dark"
        );
    }

    #[test]
    fn initial_selection_and_click_update_biome() {
        let st = SingleBiomeState::new(None);
        assert_eq!(st.biome, "minecraft:plains");
        assert_eq!(st.selected, biome_index("minecraft:plains"));
        // Biome courant personnalisé (réouverture) : sélection sur son entrée.
        let st = SingleBiomeState::new(Some("minecraft:desert"));
        assert_eq!(st.biome, "minecraft:desert");
        assert_eq!(st.selected, biome_index("minecraft:desert"));
        // Biome inconnu → repli plains.
        let st = SingleBiomeState::new(Some("minecraft:unknown"));
        assert_eq!(st.biome, "minecraft:plains");
        // Clic sur une autre entrée.
        let mut st = SingleBiomeState::new(None);
        let desert = biome_index("minecraft:desert").unwrap();
        st.select_row(desert);
        assert_eq!(st.selected, Some(desert));
        assert_eq!(st.biome, "minecraft:desert");
    }

    #[test]
    fn hit_testing_and_scroll() {
        // Largeur 220 : k = 320/2 - 110 = 50, l = 270 ; scrollbar = 160+124 = 284.
        // y0 = 40, itemHeight 16 : ligne 0 à 44..60.
        assert_eq!(biome_row_at(60.0, 45.0, 1.0, 320.0, 240.0, 0.0), Some(0));
        assert_eq!(biome_row_at(60.0, 61.0, 1.0, 320.0, 240.0, 0.0), Some(1));
        assert_eq!(biome_row_at(60.0, 39.0, 1.0, 320.0, 240.0, 0.0), None);
        assert_eq!(biome_row_at(40.0, 45.0, 1.0, 320.0, 240.0, 0.0), None);
        // Molette : itemHeight/2 = 8 px par cran, borné.
        let mut st = SingleBiomeState::new(None);
        st.scroll_by(-1.0, 240.0);
        assert_eq!(st.scroll, 8.0);
        st.scroll_by(100.0, 240.0);
        assert_eq!(st.scroll, 0.0);
        let max = st.max_scroll(240.0);
        assert!(max > 0.0);
        st.scroll_by(-10000.0, 240.0);
        assert_eq!(st.scroll, max);
    }
}
