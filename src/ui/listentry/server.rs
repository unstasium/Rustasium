// listentry/server.rs — Entrées de la liste des serveurs (`ServerSelectionList`) :
// `OnlineServerEntry.render` (statut réel + pastille de ping + MOTD), `NetworkServerEntry.render`
// (entrée LAN) et `LANHeader.render` (en-tête « Scanning for games on your local network »).
//
// Statuts (`servers::Status`) : « Online (12 ms) » vert (`multiplayer.status.online` +
// `multiplayer.status.ping`), « (no connection) » rouge (`multiplayer.status.no_connection`),
// « Pinging... » gris animé (`multiplayer.status.pinging`). La pastille reprend
// `blit(icons.png, x + rowWidth − 15, y, k*10, 176 + l*8, 10, 8, 256, 256)` avec `l` de
// `servers::ping_frame` (0 = meilleur ping … 5 = croix rouge, animation pendant le ping).

use crate::render::gui::{GuiRenderer, WHITE};
use crate::servers;

use super::world::draw_thumbnail;
use super::{
    draw_icon_overlay, draw_selection_box, COLOR_ADDRESS, COLOR_INFO, COLOR_NAME, LINE2_DY,
    LINE_HEIGHT, NAME_DY, PING_RIGHT, PING_SIZE, STATUS_TEXT_RIGHT, TEXT_LEFT, TEX_ICONS,
    TEX_SERVER_SELECTION,
};

/// Contenu d'une entrée serveur (statut + pastille résolus par l'appelant).
pub struct ServerEntryView<'a> {
    pub name: &'a str,
    /// Ligne(s) d'info : MOTD connue, sinon adresse (`ServerEntry::info`).
    pub motd: &'a str,
    /// Couleur de la ligne d'info (gris 0x808080 ; rouge pour « Can't connect… »).
    pub motd_color: [f32; 4],
    /// Ligne d'info supplémentaire (adresse quand la MOTD est inconnue et le ping en
    /// échec — la ligne 2 reste alors le message d'erreur Vanilla).
    pub motd2: Option<&'a str>,
    pub motd2_color: [f32; 4],
    /// Statut aligné à droite (`servers::status_text`).
    pub status: &'a str,
    pub status_color: [f32; 4],
    /// `l` de la pastille (`176 + l×8`) ; 5 = croix rouge.
    pub ping_frame: i32,
    /// `k` : 1 pendant le ping (sprite `u = 10`), 0 sinon.
    pub ping_pinging: bool,
}

/// Tronque `text` pour qu'il tienne dans `max_px` (le Java découpe avec `font.split`, la
/// coupure moteur se fait ici sur les bords — on suffixe « ... » pour rester lisible).
fn truncate_to_width(gui: &GuiRenderer, text: &str, max_px: f32, scale: f32) -> String {
    if gui.text_width(text, scale) <= max_px {
        return text.to_string();
    }
    let suffix = "...";
    let mut out = String::new();
    for ch in text.chars() {
        let mut test = out.clone();
        test.push(ch);
        test.push_str(suffix);
        if gui.text_width(&test, scale) > max_px {
            break;
        }
        out.push(ch);
    }
    out.push_str(suffix);
    out
}

/// `font.split(motd, rowWidth − 32 − 2)` puis `Math.min(size, 2)` : au plus 2 lignes de MOTD.
fn wrap_two_lines(gui: &GuiRenderer, text: &str, max_px: f32, scale: f32) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::with_capacity(2);
    let mut current = String::new();
    for word in text.split(' ') {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{} {}", current, word)
        };
        // Un mot seul plus large que la ligne est conservé puis tronqué ci-dessous.
        if gui.text_width(&candidate, scale) <= max_px || current.is_empty() {
            current = candidate;
        } else {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        }
        if lines.len() == 2 {
            break;
        }
    }
    if lines.len() < 2 && !current.is_empty() {
        lines.push(current);
    }
    lines.truncate(2);
    for l in lines.iter_mut() {
        *l = truncate_to_width(gui, l, max_px, scale);
    }
    lines
}

/// Statut aligné à droite : `drawString(component, x + rowWidth − j − 15 − 2, y + 1, couleur)`.
fn draw_status(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], status: &str, color: [f32; 4]) {
    let sw = gui.text_width(status, scale);
    gui.draw_text(
        status,
        rect[0] + rect[2] - STATUS_TEXT_RIGHT * scale - sw,
        rect[1] + NAME_DY * scale,
        scale,
        color,
    );
}

/// `blit(icons.png, x + rowWidth − 15, y, k*10, 176 + l*8, 10, 8, 256, 256)` : pastille de ping
/// (`l = 0` meilleur ping, `l = 5` croix rouge quand le serveur est hors ligne).
fn draw_ping(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4], frame: i32, pinging: bool) {
    let [x, y, w, _h] = rect;
    let u = if pinging { PING_SIZE[0] } else { 0.0 };
    gui.draw_region(
        TEX_ICONS,
        [
            x + w - PING_RIGHT * scale,
            y,
            PING_SIZE[0] * scale,
            PING_SIZE[1] * scale,
        ],
        [
            u,
            176.0 + frame as f32 * PING_SIZE[1],
            PING_SIZE[0],
            PING_SIZE[1],
        ],
        WHITE,
    );
}

/// Entrée de la liste des serveurs avec statut réel (`OnlineServerEntry.render`).
///
/// `rect` = `(rowLeft, rowTop, rowWidth, itemHeight)` (`multiplayer_entry_rect`) ; `selected`
/// dessine la barre blanche, `hovered` le voile + la flèche sur la vignette.
pub fn draw_server_entry_view(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    view: &ServerEntryView,
    selected: bool,
    hovered: bool,
) {
    let [x, y, w, _h] = rect;
    if selected {
        draw_selection_box(gui, scale, rect, true);
    }
    draw_thumbnail(gui, scale, rect, None);

    let tx = x + TEXT_LEFT * scale;
    gui.draw_text(view.name, tx, y + NAME_DY * scale, scale, COLOR_NAME);

    // `font.split(this.serverData.motd, rowWidth − 32 − 2)` puis `Math.min(size, 2)` lignes.
    let motd = view.motd.replace('\n', " ");
    let max_px = (w - 34.0 * scale).max(1.0);
    let lines = wrap_two_lines(gui, &motd, max_px, scale);
    for (i, line) in lines.iter().enumerate() {
        gui.draw_text(
            line,
            tx,
            y + (LINE2_DY + i as f32 * LINE_HEIGHT) * scale,
            scale,
            view.motd_color,
        );
    }
    // Ligne 3 : adresse d'un serveur injoignable dont la MOTD est inconnue.
    if let Some(motd2) = view.motd2 {
        if lines.len() < 2 {
            let text = truncate_to_width(gui, motd2, max_px, scale);
            gui.draw_text(
                &text,
                tx,
                y + (LINE2_DY + lines.len() as f32 * LINE_HEIGHT) * scale,
                scale,
                view.motd2_color,
            );
        }
    }

    draw_status(gui, scale, rect, view.status, view.status_color);
    draw_ping(gui, scale, rect, view.ping_frame, view.ping_pinging);

    if hovered {
        draw_icon_overlay(gui, scale, rect, TEX_SERVER_SELECTION, false);
    }
}

/// Entrée de la liste des serveurs (signature historique conservée) : `online` choisit le
/// statut `multiplayer.status.online` (vert) ou `multiplayer.status.no_connection` (rouge).
#[allow(clippy::too_many_arguments)]
pub fn draw_server_entry(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    name: &str,
    info: &str,
    selected: bool,
    hovered: bool,
    online: bool,
) {
    let (status, color, frame) = if online {
        (
            crate::ui::lang_or("multiplayer.status.online", "Online"),
            servers::COLOR_ONLINE,
            0,
        )
    } else {
        (
            crate::ui::lang_or("multiplayer.status.no_connection", "(no connection)"),
            servers::COLOR_OFFLINE,
            5,
        )
    };
    let view = ServerEntryView {
        name,
        motd: info,
        motd_color: COLOR_INFO,
        motd2: None,
        motd2_color: COLOR_INFO,
        status: &status,
        status_color: color,
        ping_frame: frame,
        ping_pinging: false,
    };
    draw_server_entry_view(gui, scale, rect, &view, selected, hovered);
}

/// `LANHeader.render` : `lanServer.scanning` centré sur la **largeur de l'écran** à
/// `rowTop + itemHeight/2 − 9/2` (= +14, divisions entières Java), puis
/// `LoadingDotsText.get(millis)` à `+9` en gris 0x808080.
pub fn draw_lan_header(gui: &mut GuiRenderer, scale: f32, rect: [f32; 4]) {
    let (sw, _sh) = gui.screen;
    let label = crate::ui::lang_or(
        "lanServer.scanning",
        "Scanning for games on your local network",
    );
    let dots = servers::loading_dots(servers::now_millis());
    let item_h = rect[3] / scale;
    let y = rect[1] + ((item_h / 2.0).floor() - (LINE_HEIGHT / 2.0).floor()) * scale;
    let lw = gui.text_width(&label, scale);
    gui.draw_text(&label, (sw - lw) / 2.0, y, scale, COLOR_NAME);
    let dw = gui.text_width(dots, scale);
    gui.draw_text(
        dots,
        (sw - dw) / 2.0,
        y + LINE_HEIGHT * scale,
        scale,
        COLOR_INFO,
    );
}

/// Entrée LAN (`ServerSelectionList.NetworkServerEntry.render`) : titre « LAN World » (0xFFFFFF),
/// MOTD (0x808080) et adresse en 0x303030 (`x + 32 + 3, y + 12 + 11`).
pub fn draw_lan_entry(
    gui: &mut GuiRenderer,
    scale: f32,
    rect: [f32; 4],
    motd: &str,
    address: &str,
    selected: bool,
    hovered: bool,
) {
    let _ = hovered; // l'entrée LAN ne dessine aucune flèche de survol
    let (x, y) = (rect[0], rect[1]);
    if selected {
        draw_selection_box(gui, scale, rect, true);
    }
    let tx = x + TEXT_LEFT * scale;
    let title = crate::ui::lang_or("lanServer.title", "LAN World");
    gui.draw_text(&title, tx, y + NAME_DY * scale, scale, COLOR_NAME);
    gui.draw_text(motd, tx, y + LINE2_DY * scale, scale, COLOR_INFO);
    gui.draw_text(
        address,
        tx,
        y + (LINE2_DY + LINE_HEIGHT + 2.0) * scale, // y + 12 + 11 = 23
        scale,
        COLOR_ADDRESS,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::Status;

    /// Le statut réel est bien celui de `servers::status_text` (clés `multiplayer.status.*`).
    #[test]
    fn statuts_et_pastilles() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let (online, color) = servers::status_text(Status::Online { rtt_ms: 12 });
        assert_eq!(online, "Online (12 ms)");
        assert_eq!(color, servers::COLOR_ONLINE);
        assert_eq!(servers::ping_frame(Status::Online { rtt_ms: 12 }, 0, 0), 0);
        let (off, color) = servers::status_text(Status::NoConnection);
        assert_eq!(off, "(no connection)");
        assert_eq!(color, servers::COLOR_OFFLINE);
        assert_eq!(servers::ping_frame(Status::NoConnection, 0, 0), 5);
        let (pinging, color) = servers::status_text(Status::Pinging);
        assert_eq!(pinging, "Pinging...");
        assert_eq!(color, servers::COLOR_PINGING);
    }

    /// L'en-tête LAN utilise `lanServer.scanning` + les points animés de `LoadingDotsText`.
    #[test]
    fn en_tete_lan() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        assert_eq!(
            crate::ui::lang_or("lanServer.scanning", "?"),
            "Scanning for games on your local network"
        );
        assert_eq!(servers::loading_dots(0), "O o o");
        assert_eq!(crate::ui::lang_or("lanServer.title", "?"), "LAN World");
    }
}
