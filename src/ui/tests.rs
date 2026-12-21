// ui/tests.rs — tests de layout (déplacés depuis src/menu.rs).
use crate::ui::screens::create_world::create_world_layout;
use crate::ui::screens::multiplayer::{
    direct_join_layout, edit_server_layout, multiplayer_entry_rect, multiplayer_layout,
};
use crate::ui::screens::options::{direct_layout, options_layout};
use crate::ui::screens::select_world::select_world_layout;

#[test]
fn options_layout_320x240_scale1() {
    // Vérifie les positions de l'écran Options pour une fenêtre 320×240 (scale 1).
    let l = options_layout(320.0, 240.0, 1.0);
    assert_eq!(l.fov, [5.0, 28.0, 150.0, 20.0]);
    assert_eq!(l.online, [165.0, 28.0, 150.0, 20.0]);
    // Premier bouton d'écran (Skin) en ligne suivante après le spacer de 26 (+ padding bas 4).
    assert_eq!(l.buttons[0], [5.0, 82.0, 150.0, 20.0]);
    assert_eq!(l.buttons[1], [165.0, 82.0, 150.0, 20.0]);
    assert_eq!(l.done, [60.0, 208.0, 200.0, 20.0]);
    assert_eq!(l.title_y, 15.0);
}

#[test]
fn skin_and_controls_direct_layouts() {
    let s = crate::options::OptionsState::default();

    let skin = direct_layout(crate::options::SubScreen::Skin, 320.0, 240.0, 1.0, &s);
    assert_eq!(skin.widgets.len(), 8); // 7 parties + Main Hand
    assert_eq!(skin.widgets[0].rect, [5.0, 40.0, 150.0, 20.0]); // (w/2−155, h/6)
    assert_eq!(skin.widgets[1].rect, [165.0, 40.0, 150.0, 20.0]);
    assert_eq!(skin.widgets[2].rect, [5.0, 64.0, 150.0, 20.0]); // +24
    assert_eq!(skin.widgets[7].rect, [165.0, 112.0, 150.0, 20.0]); // Main Hand
    assert_eq!(skin.done, [60.0, 136.0, 200.0, 20.0]); // h/6 + 96
    assert_eq!(skin.title_y, 20.0);

    let c = direct_layout(crate::options::SubScreen::Controls, 320.0, 240.0, 1.0, &s);
    assert_eq!(c.nav.len(), 2);
    assert_eq!(c.nav[0].0, [5.0, 28.0, 150.0, 20.0]); // h/6−12
    assert_eq!(c.nav[1].0, [165.0, 28.0, 150.0, 20.0]);
    assert_eq!(c.widgets[0].rect, [5.0, 52.0, 150.0, 20.0]); // +24
    assert_eq!(c.widgets[2].rect, [5.0, 76.0, 150.0, 20.0]); // +48
    assert_eq!(c.done, [60.0, 100.0, 200.0, 20.0]); // +72
    assert_eq!(c.title_y, 15.0);
}

#[test]
fn select_world_layout_320x240() {
    let l = select_world_layout(320.0, 240.0, 1.0);
    assert_eq!(l.title_y, 8.0);
    assert_eq!(l.search, [60.0, 22.0, 200.0, 20.0]);
    assert_eq!(l.select, [6.0, 188.0, 150.0, 20.0]);
    assert_eq!(l.create, [164.0, 188.0, 150.0, 20.0]);
    assert_eq!(l.edit, [6.0, 212.0, 72.0, 20.0]);
    assert_eq!(l.delete, [84.0, 212.0, 72.0, 20.0]);
    assert_eq!(l.recreate, [164.0, 212.0, 72.0, 20.0]);
    assert_eq!(l.cancel, [242.0, 212.0, 72.0, 20.0]);
}

#[test]
fn multiplayer_layout_320x240() {
    let l = multiplayer_layout(320.0, 240.0, 1.0);
    assert_eq!(l.title_y, 20.0);
    assert_eq!(l.list, [0.0, 32.0, 320.0, 144.0]);
    // Rangée 1 : 3×100 px à gx=6 (offsets 0,104,208)
    assert_eq!(l.join, [6.0, 186.0, 100.0, 20.0]);
    assert_eq!(l.direct, [110.0, 186.0, 100.0, 20.0]);
    assert_eq!(l.add, [214.0, 186.0, 100.0, 20.0]);
    // Rangée 2 : 4×74 px (offsets 0,78,156,234) à y=gy+24
    assert_eq!(l.edit, [6.0, 210.0, 74.0, 20.0]);
    assert_eq!(l.delete, [84.0, 210.0, 74.0, 20.0]);
    assert_eq!(l.refresh, [162.0, 210.0, 74.0, 20.0]);
    assert_eq!(l.cancel, [240.0, 210.0, 74.0, 20.0]);
}

#[test]
fn multiplayer_entry_and_server_layouts() {
    assert_eq!(
        multiplayer_entry_rect(320.0, 1.0, 0, 0.0),
        [10.0, 36.0, 305.0, 36.0]
    );
    let e = edit_server_layout(320.0, 240.0, 1.0);
    assert_eq!(e.name, [60.0, 66.0, 200.0, 20.0]);
    assert_eq!(e.ip, [60.0, 106.0, 200.0, 20.0]);
    assert_eq!(e.pack, [60.0, 132.0, 200.0, 20.0]);
    assert_eq!(e.done, [60.0, 174.0, 200.0, 20.0]);
    assert_eq!(e.cancel, [60.0, 198.0, 200.0, 20.0]);
    let d = direct_join_layout(320.0, 240.0, 1.0);
    assert_eq!(d.ip, [60.0, 116.0, 200.0, 20.0]);
    assert_eq!(d.join, [60.0, 168.0, 200.0, 20.0]);
    assert_eq!(d.cancel, [60.0, 192.0, 200.0, 20.0]);
}

#[test]
fn create_world_tabs_layout_640x360() {
    let l = create_world_layout(640.0, 360.0, 1.0);
    // Barre d'onglets : 3 onglets de 124 px centrés
    assert_eq!(l.tabs[0], [134.0, 0.0, 124.0, 24.0]);
    assert_eq!(l.tabs[1], [258.0, 0.0, 124.0, 24.0]);
    assert_eq!(l.tabs[2], [382.0, 0.0, 124.0, 24.0]);
    // Pied de page
    assert_eq!(l.create, [165.0, 332.0, 150.0, 20.0]);
    assert_eq!(l.cancel, [325.0, 332.0, 150.0, 20.0]);
    // Game tab
    assert_eq!(l.name, [216.0, 69.0, 208.0, 20.0]);
    assert_eq!(l.game_mode, [215.0, 98.0, 210.0, 20.0]);
    assert_eq!(l.difficulty, [215.0, 126.0, 210.0, 20.0]);
    assert_eq!(l.allow_cheats, [215.0, 154.0, 210.0, 20.0]);
    // World tab (largeur 310 → x = 165)
    assert_eq!(l.world_type, [165.0, 56.0, 150.0, 20.0]);
    assert_eq!(l.customize, [325.0, 56.0, 150.0, 20.0]);
    assert_eq!(l.seed, [166.0, 98.0, 308.0, 20.0]);
    assert_eq!(l.structures, [431.0, 127.0, 44.0, 20.0]);
    assert_eq!(l.bonus, [431.0, 151.0, 44.0, 20.0]);
    // More tab
    assert_eq!(l.game_rules, [215.0, 62.0, 210.0, 20.0]);
    assert_eq!(l.experiments, [215.0, 90.0, 210.0, 20.0]);
    assert_eq!(l.data_packs, [215.0, 118.0, 210.0, 20.0]);
}
