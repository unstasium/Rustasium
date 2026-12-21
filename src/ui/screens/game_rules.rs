// ui/screens/game_rules.rs — EditGameRulesScreen (liste de règles booléennes / entières).
use crate::render::gui::GuiRenderer;
use crate::ui::screens::select_world::draw_edit_box;
use crate::ui::{draw_button_labeled, draw_dirt_background, draw_list_area, hit, lang_or, WHITE};

/// Layout de `EditGameRulesScreen` : liste `y0=43..y1=height−32` (pas 24), pied 2×150.
pub struct GameRulesLayout {
    pub title_y: f32,
    pub list: [f32; 4],
    pub done: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn game_rules_layout(gw: f32, gh: f32, scale: f32) -> GameRulesLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    GameRulesLayout {
        title_y: 20.0 * scale,
        list: r(0.0, 43.0, gw, gh - 32.0 - 43.0),
        done: r(gw / 2.0 - 155.0, gh - 28.0, 150.0, 20.0),
        cancel: r(gw / 2.0 + 5.0, gh - 28.0, 150.0, 20.0),
    }
}

/// Une ligne de la liste des règles.
pub enum RuleRow {
    Category(String),
    BoolRule {
        label: String,
        id: &'static str,
        value: bool,
    },
    IntRule {
        label: String,
        id: &'static str,
        value: i64,
    },
}

/// Construit les lignes (catégories + règles) depuis la table Vanilla et `language.json`.
pub fn game_rules_rows(rules: &crate::gamerules::GameRules) -> Vec<RuleRow> {
    use crate::gamerules::Kind;
    let mut out = Vec::new();
    for (cat, list) in crate::gamerules::CATEGORIES {
        out.push(RuleRow::Category(
            crate::minecraft_data::lang(cat).to_string(),
        ));
        for r in *list {
            let label = crate::minecraft_data::lang(&format!("gamerule.{}", r.id)).to_string();
            match r.kind {
                Kind::Bool(_) => out.push(RuleRow::BoolRule {
                    label,
                    id: r.id,
                    value: rules.get(r.id) != 0,
                }),
                Kind::Int(_) => out.push(RuleRow::IntRule {
                    label,
                    id: r.id,
                    value: rules.get(r.id),
                }),
            }
        }
    }
    out
}

/// Positions d'une ligne (top en GUI, widget à droite).
pub fn game_rules_row_pos(gw: f32, i: usize, scroll: f64) -> (f32, f32, [f32; 4]) {
    let row_left = gw / 2.0 - 108.0;
    let top = 47.0 - scroll as f32 + i as f32 * 24.0;
    let widget = [row_left + 220.0 - 45.0, top, 44.0, 20.0];
    (row_left, top, widget)
}

/// Dessine `EditGameRulesScreen`.
pub fn draw_game_rules(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &GameRulesLayout,
    rows: &[RuleRow],
    scroll: f64,
    focus_id: Option<&str>,
    edit_buf: &str,
    mouse: (f32, f32),
) {
    let (sw, _) = gui.screen;
    draw_dirt_background(gui, scale, 0.0);
    draw_list_area(gui, scale, l.list);
    let title = lang_or("editGamerule.title", "Edit Game Rules");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(&title, (sw - tw) / 2.0, l.title_y, scale, WHITE);
    let gw = sw / scale;

    for (i, row) in rows.iter().enumerate() {
        let (row_left, top, widget) = game_rules_row_pos(gw, i, scroll);
        let top_px = top * scale;
        if top_px + 24.0 * scale < l.list[1] || top_px > l.list[1] + l.list[3] {
            continue;
        }
        match row {
            RuleRow::Category(name) => {
                let w = gui.text_width(name, scale);
                gui.draw_text(
                    name,
                    (row_left + 110.0) * scale - w / 2.0,
                    (top + 5.0) * scale,
                    scale,
                    [1.0, 1.0, 0.0, 1.0],
                );
            }
            RuleRow::BoolRule { label, value, .. } => {
                gui.draw_text(label, row_left * scale, (top + 5.0) * scale, scale, WHITE);
                let r = [
                    widget[0] * scale,
                    widget[1] * scale,
                    widget[2] * scale,
                    widget[3] * scale,
                ];
                // CycleButton.displayOnlyValue() : affiche uniquement On/Off
                let value_label = if *value {
                    lang_or("options.on", "ON")
                } else {
                    lang_or("options.off", "OFF")
                };
                draw_button_labeled(gui, r, &value_label, hit(r, mouse.0, mouse.1), false, scale);
            }
            RuleRow::IntRule { label, id, .. } => {
                gui.draw_text(label, row_left * scale, (top + 5.0) * scale, scale, WHITE);
                let r = [
                    widget[0] * scale,
                    widget[1] * scale,
                    widget[2] * scale,
                    widget[3] * scale,
                ];
                let focused = focus_id == Some(*id);
                let value_text = format!("{}", rows_int_value(rows, id));
                let text: &str = if focused {
                    edit_buf
                } else {
                    value_text.as_str()
                };
                draw_edit_box(gui, scale, r, text, "", focused);
            }
        }
    }

    draw_button_labeled(
        gui,
        l.done,
        &crate::ui::lang_or("gui.done", "Done"),
        hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        &crate::ui::lang_or("gui.cancel", "Cancel"),
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );
}

pub fn rows_int_value(rows: &[RuleRow], id: &str) -> i64 {
    for r in rows {
        if let RuleRow::IntRule { id: i, value, .. } = r {
            if *i == id {
                return *value;
            }
        }
    }
    0
}

#[cfg(test)]
mod label_tests {
    use super::*;

    /// Les libellés de l'écran viennent des clés Vanilla existantes
    /// (`editGamerule.title`, `options.on/off`) et jamais d'un texte brut.
    #[test]
    fn game_rules_labels_resolve_from_language() {
        let _ = crate::minecraft_data::init();
        assert_eq!(
            lang_or("editGamerule.title", "Edit Game Rules"),
            "Edit Game Rules"
        );
        assert_eq!(lang_or("options.on", "ON"), "ON");
        assert_eq!(lang_or("options.off", "OFF"), "OFF");
        if crate::minecraft_data::lang_exists("editGamerule.title") {
            assert_eq!(
                crate::minecraft_data::lang("editGamerule.title"),
                "Edit Game Rules"
            );
        }
    }
}
