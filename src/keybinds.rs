// keybinds.rs — Façade de compatibilité de l'écran « Key Binds ».
//
// Le contenu est réparti en deux modules :
//   - `crate::data::binds`           : table des binds, catégories, libellés,
//                                      lignes de liste et état runtime des touches ;
//   - `crate::ui::screens::keybinds` : géométrie, layout et rendu de l'écran.
//
// Tous les chemins historiques `crate::keybinds::*` restent disponibles via les
// ré-exports ci-dessous (utilisés par `src/app/**` et `src/main.rs`).

pub use crate::data::binds::*;
pub use crate::ui::screens::keybinds::*;

#[cfg(test)]
mod tests {
    //! Garde-fou : tous les chemins historiques `crate::keybinds::*` doivent
    //! rester résolvables (API utilisée par `src/app/**` et `src/main.rs`).
    use crate::render::gui::GuiRenderer;

    #[test]
    fn facade_public_paths() {
        let _: &[(&str, &str)] = crate::keybinds::BINDINGS;
        let _: &[&str] = crate::keybinds::CATEGORY_ORDER;
        let _: fn(&str) -> &'static str = crate::keybinds::category_of;
        let _: fn() -> &'static str = crate::keybinds::screen_title;
        let _: fn() -> &'static str = crate::keybinds::reset_all_label;
        let _: fn() -> &'static str = crate::keybinds::reset_label;
        let _: fn() -> &'static str = crate::keybinds::done_label;
        let _: fn(usize) -> &'static str = crate::keybinds::binding_label;
        let _: fn(&str) -> &'static str = crate::keybinds::category_label;
        let _: fn() -> Vec<crate::keybinds::KeyRow> = crate::keybinds::keybinds_rows;
        let _: fn() -> usize = crate::keybinds::row_count;
        let _: fn(usize) -> Option<usize> = crate::keybinds::binding_at_row;
        let _: fn(usize) -> String = crate::keybinds::key_of;
        let _: fn(usize) -> bool = crate::keybinds::is_default;
        let _: fn(usize, &str) = crate::keybinds::set_key;
        let _: fn() = crate::keybinds::reset_keys;
        let _: fn() -> bool = crate::keybinds::any_non_default;
        let _: fn(usize) -> bool = crate::keybinds::has_collision;
        // Identité des touches (GLFW/Vanilla ↔ winit) et persistance.
        let _: fn(i32) -> Option<winit::keyboard::KeyCode> = crate::keybinds::winit_key;
        let _: fn(winit::keyboard::KeyCode) -> Option<i32> = crate::keybinds::code_of_winit;
        let _: fn(usize) -> crate::keybinds::BoundKey = crate::keybinds::bound_key;
        let _: fn(&str) -> Option<crate::keybinds::BoundKey> = crate::keybinds::parse_key;
        let _: fn(crate::keybinds::BoundKey) -> String = crate::keybinds::name_of;
        let _: fn(crate::keybinds::BoundKey) -> String = crate::keybinds::display_of;
        let _: fn(usize) -> Option<winit::keyboard::KeyCode> = crate::keybinds::bind_key_code;
        let _: fn(usize) -> Option<winit::event::MouseButton> = crate::keybinds::bind_mouse;
        let _: fn(&str) -> Option<usize> = crate::keybinds::bind_index;
        let _: fn() -> Vec<(String, String)> = crate::keybinds::option_lines;
        let _: fn(&str, &str) -> bool = crate::keybinds::apply_option;
        let _: fn() -> Vec<usize> = crate::keybinds::vanilla_order;
        let _: fn() -> bool = crate::keybinds::is_dirty;
        let _: fn() = crate::keybinds::clear_dirty;
        let _: i32 = crate::keybinds::ROW_WIDTH;
        let _: i32 = crate::keybinds::ITEM_HEIGHT;
        let _: fn() -> i32 = crate::keybinds::list_y0;
        let _: fn(i32) -> i32 = crate::keybinds::list_y1;
        let _: fn(f32) -> i32 = crate::keybinds::row_left;
        let _: fn(f64, usize, i32) -> i32 = crate::keybinds::row_top;
        let _: fn(usize, i32) -> f64 = crate::keybinds::max_scroll;
        let _: fn(f32) -> i32 = crate::keybinds::scrollbar_x;
        let _: fn(f32, f32, i32) -> [f32; 4] = crate::keybinds::change_rect;
        let _: fn(f32, f32, i32) -> [f32; 4] = crate::keybinds::reset_rect;
        let _: fn(f32, f32, f32) -> crate::keybinds::KeyBindsLayout =
            crate::keybinds::keybinds_layout;
        let _: fn(
            &mut GuiRenderer,
            f32,
            &crate::keybinds::KeyBindsLayout,
            f64,
            Option<usize>,
            (f32, f32),
        ) = crate::keybinds::draw_keybinds;
    }
}
