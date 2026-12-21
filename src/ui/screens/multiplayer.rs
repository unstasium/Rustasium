// ui/screens/multiplayer.rs — JoinMultiplayerScreen, EditServerScreen, DirectJoinServerScreen.
//
// Portage de Minecraft 1.20.1 (client/gui/screens/multiplayer/JoinMultiplayerScreen.java +
// client/gui/screens/EditServerScreen.java + DirectJoinServerScreen.java) :
//   · liste des serveurs enregistrés + **en-tête LAN** (`LANHeader`, toujours présent) +
//     serveurs LAN détectés (`NetworkServerEntry`) — cf. `listentry/server.rs` ;
//   · statuts réels par serveur (`servers::status_text` / `ping_frame`, ping TCP en
//     arrière-plan, rafraîchi toutes les 30 s) ;
//   · scroll de liste (`getScrollAmount`/`getMaxScroll`/`getScrollbarPosition`) : la valeur
//     est publiée par `frame.rs` via [`set_multiplayer_scroll`] (le dessin est appelé par
//     `gui.rs` avec `scroll = 0.0`) — molette :
//     `menu::multiplayer_scroll_wheel(scroll, menu::multiplayer_row_count(n), gh)` ;
//   · libellés issus de `language.json` (`multiplayer.title`, `selectServer.*`, `addServer.*`,
//     `gui.cancel`).
use crate::render::gui::GuiRenderer;
use crate::servers::{self, Status};
use crate::ui::screens::select_world::draw_edit_box;
use crate::ui::{
    draw_button_labeled, draw_dirt_background, draw_list_area, hit, lang_or, option_value, WHITE,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// `10526880` (0xA0A0A0) — libellés d'`EditServerScreen` / `DirectJoinServerScreen`.
const LABEL_GRAY: [f32; 4] = [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0];

/// Base d'encodage de la sélection d'une entrée **LAN** dans `App::server_selected`
/// (`usize` partagé avec les index de serveurs enregistrés — `main.rs` hors périmètre).
pub const LAN_SELECTION_BASE: usize = usize::MAX / 2;

/// Encode la sélection de la j-ième entrée LAN.
pub fn lan_selection(index: usize) -> usize {
    LAN_SELECTION_BASE.wrapping_add(index)
}

/// Index LAN d'une sélection, si elle désigne une entrée LAN.
pub fn selected_lan(selected: Option<usize>) -> Option<usize> {
    selected.and_then(|s| (s >= LAN_SELECTION_BASE).then(|| s - LAN_SELECTION_BASE))
}

/// Layout de `JoinMultiplayerScreen` (pied de page en 2 rangées `LinearLayout`).
pub struct MultiplayerLayout {
    pub title_y: f32,
    pub list: [f32; 4],
    pub join: [f32; 4],
    pub direct: [f32; 4],
    pub add: [f32; 4],
    pub edit: [f32; 4],
    pub delete: [f32; 4],
    pub refresh: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn multiplayer_layout(gw: f32, gh: f32, scale: f32) -> MultiplayerLayout {
    use crate::gui_layout::{Element, Linear};
    let width = gw as i32;
    let height = gh as i32;
    let (grid_w, grid_h) = (308, 44);
    let gx = (width - grid_w) / 2;
    let gy = (height - 64) + (64 - grid_h) / 2; // height − 54

    let mut row0 = Linear::new(true);
    for _ in 0..3 {
        row0.add(Element::new(100, 20));
    }
    let p0 = row0.arrange(gx, gy, grid_w, 20);

    let mut row1 = Linear::new(true);
    for _ in 0..4 {
        row1.add(Element::new(74, 20));
    }
    let p1 = row1.arrange(gx, gy + 24, grid_w, 20);

    let rect = |p: (i32, i32), w: i32| {
        [
            p.0 as f32 * scale,
            p.1 as f32 * scale,
            w as f32 * scale,
            20.0 * scale,
        ]
    };
    MultiplayerLayout {
        title_y: 20.0 * scale,
        list: [0.0, 32.0 * scale, gw * scale, (gh - 64.0 - 32.0) * scale],
        join: rect(p0[0], 100),
        direct: rect(p0[1], 100),
        add: rect(p0[2], 100),
        edit: rect(p1[0], 74),
        delete: rect(p1[1], 74),
        refresh: rect(p1[2], 74),
        cancel: rect(p1[3], 74),
    }
}

/// Rectangle d'une entrée serveur (pas de 36, largeur **305**, `rowLeft = w/2−150`).
pub fn multiplayer_entry_rect(gw: f32, scale: f32, i: usize, scroll: f64) -> [f32; 4] {
    let x = gw / 2.0 - 150.0;
    let y = 36.0 - scroll as f32 + i as f32 * 36.0;
    [x * scale, y * scale, 305.0 * scale, 36.0 * scale]
}

// ──────────────────────────── Scroll de la liste ─────────────────────────────

/// Scroll de la liste, poussé par l'App (`frame.rs`) — le dessin (`gui.rs`) reçoit `0.0`.
static MP_SCROLL: AtomicU64 = AtomicU64::new(0);
static MP_SCROLL_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Sérialise les tests qui manipulent le scroll publié (état global).
#[cfg(test)]
pub(crate) static SCROLL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Publie le scroll réel de la liste (bits de `f64`) pour le prochain dessin
/// (`AbstractSelectionList.setScrollAmount`, borné à [`multiplayer_max_scroll`]).
pub fn set_multiplayer_scroll(scroll: f64) {
    MP_SCROLL.store(scroll.to_bits(), Ordering::Relaxed);
    MP_SCROLL_ACTIVE.store(true, Ordering::Relaxed);
}

/// Scroll courant de la liste (`getScrollAmount`).
pub fn multiplayer_scroll_amount() -> f64 {
    f64::from_bits(MP_SCROLL.load(Ordering::Relaxed))
}

/// Pixels par cran de molette (`AbstractSelectionList.mouseScrolled` : `itemHeight / 2`).
pub fn multiplayer_scroll_step() -> f64 {
    crate::listentry::ROW_HEIGHT as f64 / 2.0
}

/// Scroll maximal (`getMaxScroll`) : `max(0, n·itemHeight − (y1 − y0 − 4))`,
/// avec `y0 = 32` (`JoinMultiplayerScreen`) et `y1 = height − 64`.
pub fn multiplayer_max_scroll(rows: usize, gh: f32) -> f64 {
    let max_position = rows as f64 * crate::listentry::ROW_HEIGHT as f64;
    let inner =
        (gh - crate::listentry::LIST_BOTTOM_MARGIN) - crate::listentry::SERVER_LIST_Y0 - 4.0;
    (max_position - inner as f64).max(0.0)
}

/// Nombre de rangées de la liste : serveurs enregistrés + **en-tête LAN** (toujours
/// présent, `refreshEntries`) + serveurs LAN détectés (`getItemCount`).
pub fn multiplayer_row_count(n_servers: usize) -> usize {
    n_servers + 1 + servers::lan_servers().len()
}

/// Molette : `scroll − wheel × itemHeight/2`, borné (`setScrollAmount`). Retourne le
/// nouveau scroll (déjà publié). `rows` = [`multiplayer_row_count`].
pub fn multiplayer_scroll_wheel(wheel: f32, rows: usize, gh: f32) -> f64 {
    let next = (multiplayer_scroll_amount() - wheel as f64 * multiplayer_scroll_step())
        .clamp(0.0, multiplayer_max_scroll(rows, gh));
    set_multiplayer_scroll(next);
    next
}

/// Scroll effectif : la valeur publiée par l'App si elle existe, sinon le paramètre.
fn effective_scroll(scroll: f64) -> f64 {
    if MP_SCROLL_ACTIVE.load(Ordering::Relaxed) {
        multiplayer_scroll_amount()
    } else {
        scroll
    }
}

/// `AbstractSelectionList.renderScrollbar` : piste noire (`−16777216`), poignée grise
/// (`−8355712`) et liseré clair (`−4144960`), à `getScrollbarPosition() = width/2 + 124 + 30`.
fn draw_scrollbar(
    gui: &mut GuiRenderer,
    scale: f32,
    gw: f32,
    l: &MultiplayerLayout,
    rows: usize,
    scroll: f64,
) {
    let y0 = l.list[1] / scale;
    let y1 = (l.list[1] + l.list[3]) / scale;
    let inner = y1 - y0;
    let max_position = rows as f64 * crate::listentry::ROW_HEIGHT as f64;
    let max_scroll = (max_position - (inner - 4.0) as f64).max(0.0);
    if max_scroll <= 0.0 || max_position <= 0.0 {
        return;
    }
    let thumb = (inner * inner / max_position as f32).clamp(32.0, (inner - 8.0).max(32.0));
    let k = (scroll.max(0.0) as f32 * (inner - thumb) / max_scroll as f32 + y0).max(y0);
    let i = (gw / 2.0 + 124.0 + 30.0) * scale;
    let j = i + 6.0 * scale;
    gui.draw_rect([i, y0 * scale, j - i, inner * scale], [0.0, 0.0, 0.0, 1.0]);
    gui.draw_rect(
        [i, k * scale, j - i, thumb * scale],
        [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0],
    );
    gui.draw_rect(
        [i, k * scale, j - scale - i, (thumb - 1.0) * scale],
        [192.0 / 255.0, 192.0 / 255.0, 192.0 / 255.0, 1.0],
    );
}

/// Dessine `JoinMultiplayerScreen`.
///
/// `entries` = `(index dans servers.json, nom, MOTD/adresse)` (`App::server_entries`) ;
/// `selected` = index de serveur enregistré **ou** [`lan_selection`] ; `scroll` =
/// `getScrollAmount()` (surchargé par [`set_multiplayer_scroll`]).
pub fn draw_multiplayer(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &MultiplayerLayout,
    entries: &[(usize, String, String)],
    selected: Option<usize>,
    scroll: f64,
    mouse: (f32, f32),
) {
    let (sw, sh) = gui.screen;
    let (gw, gh) = (sw / scale, sh / scale);
    // Ping (thread « Server Pinger », 30 s) + détection LAN : jamais bloquant.
    servers::tick();
    let lan = servers::lan_servers();
    let rows = multiplayer_row_count(entries.len());
    // `getScrollAmount` borné (`setScrollAmount`) : une liste qui rétrécit ne laisse
    // pas la vue dans le vide.
    let scroll = effective_scroll(scroll).clamp(0.0, multiplayer_max_scroll(rows, gh));
    if MP_SCROLL_ACTIVE.load(Ordering::Relaxed) && multiplayer_scroll_amount() != scroll {
        set_multiplayer_scroll(scroll);
    }

    draw_dirt_background(gui, scale, 0.0);
    draw_list_area(gui, scale, l.list);
    let title = lang_or("multiplayer.title", "Play Multiplayer");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(&title, (sw - tw) / 2.0, l.title_y, scale, WHITE);

    // Serveurs enregistrés (`OnlineServerEntry`) : statut réel + pastille de ping.
    for (i, (orig, name, info)) in entries.iter().enumerate() {
        let r = multiplayer_entry_rect(gw, scale, i, scroll);
        if !crate::listentry::row_visible(r[1], l.list[1], l.list[1] + l.list[3]) {
            continue;
        }
        let hovered = hit(r, mouse.0, mouse.1);
        let status = servers::status_at(*orig);
        let (status_text, status_color) = servers::status_text(status);
        let known_motd = servers::entry_at(*orig)
            .map(|e| e.motd.is_some())
            .unwrap_or(false);
        let cannot_connect = matches!(status, Status::NoConnection) && !known_motd;
        // Vanilla : `motd = CANT_CONNECT_TEXT` (rouge) quand le ping échoue ; l'adresse
        // reste visible en 3ᵉ ligne (la MOTD n'est pas connue).
        let (motd, motd_color, motd2) = if cannot_connect {
            (
                lang_or(
                    "multiplayer.status.cannot_connect",
                    "Can't connect to server",
                ),
                servers::COLOR_OFFLINE,
                Some(info.as_str()),
            )
        } else {
            (info.clone(), crate::listentry::COLOR_INFO, None)
        };
        let view = crate::listentry::ServerEntryView {
            name,
            motd: &motd,
            motd_color,
            motd2,
            motd2_color: crate::listentry::COLOR_INFO,
            status: &status_text,
            status_color,
            ping_frame: servers::ping_frame(status, servers::now_millis(), i),
            ping_pinging: matches!(status, Status::Pinging),
        };
        crate::listentry::draw_server_entry_view(
            gui,
            scale,
            r,
            &view,
            selected == Some(*orig),
            hovered,
        );
    }

    // `LANHeader` (toujours présent) puis serveurs LAN détectés.
    let header = multiplayer_entry_rect(gw, scale, entries.len(), scroll);
    if crate::listentry::row_visible(header[1], l.list[1], l.list[1] + l.list[3]) {
        crate::listentry::draw_lan_header(gui, scale, header);
    }
    let sel_lan = selected_lan(selected);
    for (j, srv) in lan.iter().enumerate() {
        let r = multiplayer_entry_rect(gw, scale, entries.len() + 1 + j, scroll);
        if !crate::listentry::row_visible(r[1], l.list[1], l.list[1] + l.list[3]) {
            continue;
        }
        let hovered = hit(r, mouse.0, mouse.1);
        crate::listentry::draw_lan_entry(
            gui,
            scale,
            r,
            &srv.motd,
            &srv.address,
            sel_lan == Some(j),
            hovered,
        );
    }

    crate::listentry::draw_list_overline(gui, scale, 0.0, l.list[1]);
    crate::listentry::draw_list_bottom_fade(gui, scale, 0.0, l.list[1] + l.list[3]);
    draw_scrollbar(gui, scale, gw, l, rows, scroll);

    // `onSelectedChange` : Join actif pour toute entrée (sauf l'en-tête LAN),
    // Edit/Delete seulement pour un serveur enregistré.
    let online_sel = selected.filter(|s| *s < LAN_SELECTION_BASE).is_some();
    let has_sel = online_sel || sel_lan.is_some();
    draw_button_labeled(
        gui,
        l.join,
        &lang_or("selectServer.select", "Join Server"),
        hit(l.join, mouse.0, mouse.1),
        !has_sel,
        scale,
    );
    draw_button_labeled(
        gui,
        l.direct,
        &lang_or("selectServer.direct", "Direct Connect"),
        hit(l.direct, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.add,
        &lang_or("selectServer.add", "Add server"),
        hit(l.add, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.edit,
        &lang_or("selectServer.edit", "Edit"),
        hit(l.edit, mouse.0, mouse.1),
        !online_sel,
        scale,
    );
    draw_button_labeled(
        gui,
        l.delete,
        &lang_or("selectServer.delete", "Delete"),
        hit(l.delete, mouse.0, mouse.1),
        !online_sel,
        scale,
    );
    draw_button_labeled(
        gui,
        l.refresh,
        &lang_or("selectServer.refresh", "Refresh"),
        hit(l.refresh, mouse.0, mouse.1),
        false,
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

// ─────────────────── Multiplayer : EditServer / DirectJoin ───────────────────

/// Layout de `EditServerScreen`.
pub struct EditServerLayout {
    pub title_y: f32,
    pub name_label_y: f32,
    pub ip_label_y: f32,
    pub name: [f32; 4],
    pub ip: [f32; 4],
    pub pack: [f32; 4],
    pub done: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn edit_server_layout(gw: f32, gh: f32, scale: f32) -> EditServerLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    EditServerLayout {
        title_y: 17.0 * scale,
        name_label_y: 53.0 * scale,
        ip_label_y: 94.0 * scale,
        name: r(gw / 2.0 - 100.0, 66.0, 200.0, 20.0),
        ip: r(gw / 2.0 - 100.0, 106.0, 200.0, 20.0),
        pack: r(gw / 2.0 - 100.0, gh / 4.0 + 72.0, 200.0, 20.0),
        done: r(gw / 2.0 - 100.0, gh / 4.0 + 96.0 + 18.0, 200.0, 20.0),
        cancel: r(gw / 2.0 - 100.0, gh / 4.0 + 120.0 + 18.0, 200.0, 20.0),
    }
}

pub fn draw_edit_server(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &EditServerLayout,
    name: &str,
    ip: &str,
    pack: usize,
    focus: u8,
    mouse: (f32, f32),
) {
    let (sw, _) = gui.screen;
    draw_dirt_background(gui, scale, 0.0);
    let title = lang_or("addServer.title", "Edit Server Info");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(&title, (sw - tw) / 2.0, l.title_y, scale, WHITE);
    let gray = LABEL_GRAY;
    let name_label = lang_or("addServer.enterName", "Server Name");
    let ip_label = lang_or("addServer.enterIp", "Server Address");
    gui.draw_text(&name_label, l.name[0], l.name_label_y, scale, gray);
    gui.draw_text(&ip_label, l.ip[0], l.ip_label_y, scale, gray);
    draw_edit_box(gui, scale, l.name, name, &name_label, focus == 1);
    draw_edit_box(gui, scale, l.ip, ip, &ip_label, focus == 2);
    // CycleButton : « libellé: valeur » (`CommonComponents.optionNameValue`).
    let pack_text = option_value(
        &lang_or("addServer.resourcePack", "Server Resource Packs"),
        &servers::pack_label(pack),
    );
    draw_button_labeled(
        gui,
        l.pack,
        &pack_text,
        hit(l.pack, mouse.0, mouse.1),
        false,
        scale,
    );
    let ok = !name.trim().is_empty() && !ip.trim().is_empty();
    draw_button_labeled(
        gui,
        l.done,
        &lang_or("addServer.add", "Done"),
        hit(l.done, mouse.0, mouse.1),
        !ok,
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

/// Layout de `DirectJoinServerScreen`.
pub struct DirectJoinLayout {
    pub title_y: f32,
    pub label_y: f32,
    pub ip: [f32; 4],
    pub join: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn direct_join_layout(gw: f32, gh: f32, scale: f32) -> DirectJoinLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    DirectJoinLayout {
        title_y: 20.0 * scale,
        label_y: 100.0 * scale,
        ip: r(gw / 2.0 - 100.0, 116.0, 200.0, 20.0),
        join: r(gw / 2.0 - 100.0, gh / 4.0 + 96.0 + 12.0, 200.0, 20.0),
        cancel: r(gw / 2.0 - 100.0, gh / 4.0 + 120.0 + 12.0, 200.0, 20.0),
    }
}

pub fn draw_direct_join(
    gui: &mut GuiRenderer,
    scale: f32,
    l: &DirectJoinLayout,
    ip: &str,
    mouse: (f32, f32),
) {
    let (sw, _) = gui.screen;
    draw_dirt_background(gui, scale, 0.0);
    let title = lang_or("selectServer.direct", "Direct Connect");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(&title, (sw - tw) / 2.0, l.title_y, scale, WHITE);
    let label = lang_or("addServer.enterIp", "Server Address");
    gui.draw_text(&label, l.ip[0], l.label_y, scale, LABEL_GRAY);
    draw_edit_box(gui, scale, l.ip, ip, &label, true);
    let ok = !ip.trim().is_empty();
    draw_button_labeled(
        gui,
        l.join,
        &lang_or("selectServer.select", "Join Server"),
        hit(l.join, mouse.0, mouse.1),
        !ok,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `getMaxScroll` : n·36 − (y1 − y0 − 4), borné à 0 (y0 = 32, y1 = height − 64).
    #[test]
    fn max_scroll_vanilla() {
        assert_eq!(multiplayer_max_scroll(0, 240.0), 0.0);
        assert_eq!(multiplayer_max_scroll(3, 240.0), 0.0, "3·36 < 140 → borné");
        assert_eq!(multiplayer_max_scroll(4, 240.0), 4.0 * 36.0 - 140.0);
        assert_eq!(multiplayer_max_scroll(10, 360.0), 360.0 - 260.0);
    }

    /// Molette bornée (`setScrollAmount`) : un cran = 18 px, jamais hors bornes ;
    /// le scroll publié surcharge le paramètre de dessin.
    #[test]
    fn molette_bornee_et_scroll_publie() {
        let _g = SCROLL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_multiplayer_scroll(0.0);
        assert_eq!(multiplayer_scroll_amount(), 0.0);
        assert_eq!(
            effective_scroll(3.0),
            0.0,
            "publié = 0 → 0, pas le paramètre"
        );
        assert_eq!(multiplayer_scroll_wheel(-1.0, 10, 240.0), 18.0);
        assert_eq!(multiplayer_scroll_amount(), 18.0);
        // Vers le haut : borné à 0.
        assert_eq!(multiplayer_scroll_wheel(5.0, 10, 240.0), 0.0);
        // Vers le bas : borné à max_scroll.
        let max = multiplayer_max_scroll(10, 240.0);
        assert_eq!(multiplayer_scroll_wheel(-100.0, 10, 240.0), max);
        // Liste courte : pas de scroll possible.
        set_multiplayer_scroll(0.0);
        assert_eq!(multiplayer_scroll_wheel(-1.0, 2, 240.0), 0.0);
        // Le dessin (gui.rs passe 0.0) utilise la valeur publiée.
        set_multiplayer_scroll(72.0);
        assert_eq!(effective_scroll(0.0), 72.0);
        assert_eq!(effective_scroll(5.0), 72.0);
        set_multiplayer_scroll(0.0);
    }

    /// Nombre de rangées : serveurs + en-tête LAN (+ LAN détectés) — l'en-tête est
    /// toujours présent, même sans aucun serveur.
    #[test]
    fn rangees_de_la_liste() {
        assert!(
            multiplayer_row_count(0) >= 1,
            "en-tête LAN toujours présent"
        );
        assert!(multiplayer_row_count(3) >= 4);
        // Le scroll dépend du nombre de rangées (l'en-tête compte, `getItemCount`).
        assert!(multiplayer_max_scroll(multiplayer_row_count(0), 240.0) == 0.0);
    }

    /// Sélection LAN : encodage/décodage dans `server_selected` (`usize`).
    #[test]
    fn selection_lan() {
        assert_eq!(selected_lan(None), None);
        assert_eq!(selected_lan(Some(2)), None);
        assert_eq!(selected_lan(Some(lan_selection(0))), Some(0));
        assert_eq!(selected_lan(Some(lan_selection(7))), Some(7));
        assert_eq!(lan_selection(0), LAN_SELECTION_BASE);
        assert!(lan_selection(1) > LAN_SELECTION_BASE);
        // Aucun index de serveur enregistré n'atteint la base (liste minuscule).
        assert!(selected_lan(Some(usize::MAX / 4)).is_none());
    }
}
