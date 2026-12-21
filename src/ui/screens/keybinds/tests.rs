// ui/screens/keybinds/tests.rs — Tests de la géométrie et des lignes de l'écran.

use super::*;
use crate::data::binds::{
    any_non_default, binding_at_row, category_of, has_collision, is_default, key_of, keybinds_rows,
    reset_keys, row_count, set_key, KeyRow, BINDINGS,
};

#[test]
fn layout_320x240() {
    let l = keybinds_layout(320.0, 240.0, 1.0);
    assert_eq!(l.title_y, 8.0);
    // x0..x1 = 0..width+45 ; y0 = 20, y1 = height − 32.
    assert_eq!(l.list, [0.0, 20.0, 365.0, 188.0]);
    // Reset Keys / Done en bas (height − 29).
    assert_eq!(l.reset, [5.0, 211.0, 150.0, 20.0]);
    assert_eq!(l.done, [165.0, 211.0, 150.0, 20.0]);

    assert_eq!(list_y0(), 20);
    assert_eq!(list_y1(240), 208);
    // rowLeft = (320+45)/2 − 126 + 2 = 58 ; première ligne à y0 + 4 = 24.
    assert_eq!(row_left(320.0), 58);
    assert_eq!(row_top(0.0, 0, 240), 24);
    assert_eq!(row_top(0.0, 1, 240), 44);
    assert_eq!(change_rect(1.0, 320.0, 24), [163.0, 24.0, 75.0, 20.0]);
    assert_eq!(reset_rect(1.0, 320.0, 24), [248.0, 24.0, 50.0, 20.0]);
    // Scrollbar : (320+45)/2 + 124 + 15 = 321 (hors écran à 320, comme Vanilla).
    assert_eq!(scrollbar_x(320.0), 321);
    // 38 lignes (32 binds + 6 catégories) → contenu 760, fenêtre 184.
    assert_eq!(row_count(), BINDINGS.len() + 6);
    assert_eq!(row_count(), 38);
    assert_eq!(max_scroll(row_count(), 240), 576.0);

    // Mêmes points avec scale = 2 (tous les rects doublent).
    let s2 = keybinds_layout(320.0, 240.0, 2.0);
    assert_eq!(s2.reset, [10.0, 422.0, 300.0, 40.0]);
    assert_eq!(change_rect(2.0, 320.0, 44), [326.0, 88.0, 150.0, 40.0]);
}

#[test]
fn binds_presence_and_rows() {
    // Nos contrôles moteur (src/input.rs) doivent être présents.
    for (id, key) in [
        ("key.forward", "W"),
        ("key.left", "A"),
        ("key.back", "S"),
        ("key.right", "D"),
        ("key.jump", "Space"),
        ("key.sneak", "Left Shift"),
        ("key.sprint", "Left Control"),
        ("key.attack", "Left Button"),
        ("key.use", "Right Button"),
        ("key.inventory", "E"),
        ("key.hotbar.1", "1"),
        ("key.hotbar.9", "9"),
    ] {
        assert!(
            BINDINGS.contains(&(id, key)),
            "bind manquant : {id} = {key}"
        );
    }
    // Ids uniques, touches renseignées.
    let mut ids: Vec<&str> = BINDINGS.iter().map(|b| b.0).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n);
    assert!(BINDINGS
        .iter()
        .all(|(id, k)| !id.is_empty() && !k.is_empty() && *k == k.trim()));

    // Lignes : 6 catégories Vanilla dans l'ordre + chaque bind une seule fois.
    let rows = keybinds_rows();
    assert_eq!(rows.len(), n + 6);
    let cats: Vec<&str> = rows
        .iter()
        .filter_map(|r| match r {
            KeyRow::Category(c) => Some(*c),
            _ => None,
        })
        .collect();
    assert_eq!(
        cats,
        [
            "key.categories.movement",
            "key.categories.gameplay",
            "key.categories.inventory",
            "key.categories.creative",
            "key.categories.multiplayer",
            "key.categories.misc",
        ]
    );
    let mut seen = vec![false; n];
    let mut current = "";
    for row in &rows {
        match row {
            KeyRow::Category(c) => current = *c,
            KeyRow::Binding(i) => {
                assert!(!seen[*i], "bind {i} affiché deux fois");
                seen[*i] = true;
                assert_eq!(category_of(BINDINGS[*i].0), current);
            }
        }
    }
    assert!(seen.iter().all(|s| *s));

    // `binding_at_row` (hit-test : ligne → index de bind).
    assert_eq!(binding_at_row(0), None);
    let first = match rows[1] {
        KeyRow::Binding(i) => i,
        _ => panic!("la 2e ligne doit être un bind"),
    };
    assert_eq!(binding_at_row(1), Some(first));

    // État runtime : défauts, modification, Reset.
    assert!(!any_non_default());
    assert!(is_default(first));
    set_key(first, "Z");
    assert_eq!(key_of(first), "Z");
    assert!(any_non_default());
    assert!(!has_collision(first)); // « Z » n'est utilisé par aucun autre bind
    set_key(first, "E"); // touche déjà utilisée par key.inventory
    assert!(has_collision(first));
    reset_keys();
    assert_eq!(key_of(first), BINDINGS[first].1);
    assert!(!any_non_default());
}
