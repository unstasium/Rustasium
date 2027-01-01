// app/click_multiplayer.rs - clics des ecrans Multiplayer / EditServer / DirectJoinServer.
//
// `JoinMultiplayerScreen` : double-clic sur une entrée = Join Server (Vanilla
// `OnlineServerEntry.mouseClicked` / `NetworkServerEntry.mouseClicked`,
// `Util.getMillis() - lastClickTime < 250L`), entrées LAN sélectionnables,
// Refresh toujours actif, Direct Connect qui n'ajoute **pas** le serveur à la
// liste visible (`ServerList.add(server, true)` = liste cachée).
use crate::ui::screens::multiplayer::{
    lan_selection, multiplayer_entry_rect, multiplayer_scroll_amount, selected_lan,
    LAN_SELECTION_BASE,
};
use crate::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `JoinMultiplayerScreen` : délai maximal entre deux clics sur la même entrée.
const DOUBLE_CLICK_MS: u64 = 250;

/// Dernier clic (identifiant d'entrée, instant) — partagé entre les clics.
static LAST_CLICK: Mutex<Option<(usize, Instant)>> = Mutex::new(None);

/// Vrai si le clic sur `id` est le second d'un double-clic (< 250 ms).
fn double_click(id: usize) -> bool {
    let now = Instant::now();
    let mut last = LAST_CLICK.lock().unwrap_or_else(|e| e.into_inner());
    let doubled = matches!(*last, Some((prev, t)) if prev == id && now.duration_since(t) < Duration::from_millis(DOUBLE_CLICK_MS));
    *last = Some((id, now));
    doubled
}

/// Rect de la i-ème rangée de la liste (serveurs, en-tête LAN puis serveurs LAN),
/// au scroll courant de l'écran (`getScrollAmount`).
fn mp_row_rect(gw: f32, scale: f32, i: usize) -> [f32; 4] {
    multiplayer_entry_rect(gw, scale, i, multiplayer_scroll_amount())
}

impl App {
    /// Clics des ecrans multijoueur (liste, edition, connexion directe).
    pub fn on_click_multiplayer(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        match self.game_state {
            GameState::Multiplayer => {
                let l = menu::multiplayer_layout(gw, gh, scale);
                if menu::hit(l.cancel, mx, my) {
                    if let Some(a) = &mut self.audio {
                        a.stop_all();
                    }
                    self.game_state = GameState::MainMenu;
                    return;
                }
                if menu::hit(l.add, mx, my) {
                    self.edit_index = None;
                    self.edit_name =
                        crate::ui::lang_or("selectServer.defaultName", "Minecraft Server");
                    self.edit_ip.clear();
                    self.edit_pack = 1;
                    self.edit_focus = 1;
                    self.game_state = GameState::EditServer;
                    return;
                }
                if menu::hit(l.direct, mx, my) {
                    self.direct_ip.clear();
                    self.game_state = GameState::DirectJoinServer;
                    return;
                }
                if menu::hit(l.refresh, mx, my) {
                    // Vanilla : `refreshServerList` recharge la liste et relance les pings.
                    self.servers = servers::list();
                    self.server_selected = None;
                    servers::refresh(&self.servers);
                    return;
                }
                // Serveurs enregistrés (`OnlineServerEntry.mouseClicked`) : sélection puis
                // Join au double-clic.
                for i in 0..self.server_entries.len() {
                    let r = mp_row_rect(gw, scale, i);
                    if menu::hit(r, mx, my) {
                        let id = self.server_entries[i].0;
                        self.server_selected = Some(id);
                        if double_click(id) {
                            self.mp_join_selected();
                        }
                        return;
                    }
                }
                // Serveurs LAN (`NetworkServerEntry.mouseClicked`) : même double-clic ;
                // l'en-tête LAN n'est jamais sélectionnable (`onSelectedChange`).
                let lan = servers::lan_servers();
                for j in 0..lan.len() {
                    let r = mp_row_rect(gw, scale, self.server_entries.len() + 1 + j);
                    if menu::hit(r, mx, my) {
                        let id = lan_selection(j);
                        self.server_selected = Some(id);
                        if double_click(id) {
                            self.mp_join_selected();
                        }
                        return;
                    }
                }
                if menu::hit(l.join, mx, my) {
                    self.mp_join_selected();
                    return;
                }
                if menu::hit(l.edit, mx, my) {
                    // `editButton` : seulement un serveur enregistré (`OnlineServerEntry`).
                    let Some(orig) = self.server_selected.filter(|s| *s < LAN_SELECTION_BASE)
                    else {
                        return;
                    };
                    if let Some(s) = self.servers.get(orig) {
                        self.edit_index = Some(orig);
                        self.edit_name = s.name.clone();
                        self.edit_ip = s.ip.clone();
                        self.edit_pack = s.pack;
                        self.edit_focus = 1;
                        self.game_state = GameState::EditServer;
                    }
                    return;
                }
                if menu::hit(l.delete, mx, my) {
                    let Some(orig) = self.server_selected.filter(|s| *s < LAN_SELECTION_BASE)
                    else {
                        return;
                    };
                    if let Some(s) = self.servers.get(orig) {
                        let name = s.name.clone();
                        self.confirm_title =
                            crate::minecraft_data::lang("selectServer.deleteQuestion").to_string();
                        self.confirm_lines =
                            vec![crate::minecraft_data::lang("selectServer.deleteWarning")
                                .replace("%s", &name)];
                        self.confirm_yes =
                            crate::minecraft_data::lang("selectServer.deleteButton").to_string();
                        self.confirm_no = crate::ui::lang_or("gui.cancel", "Cancel");
                        self.confirm_action = ConfirmAction::DeleteServer(orig);
                        self.confirm_link_url = None;
                        self.confirm_link_trusted = false;
                        self.confirm_prev = Some(GameState::Multiplayer);
                        self.game_state = GameState::Confirm;
                    }
                }
            }
            GameState::EditServer => {
                let l = menu::edit_server_layout(gw, gh, scale);
                if menu::hit(l.name, mx, my) {
                    self.edit_focus = 1;
                } else if menu::hit(l.ip, mx, my) {
                    self.edit_focus = 2;
                } else if menu::hit(l.pack, mx, my) {
                    self.edit_pack = (self.edit_pack + 1) % 3;
                    self.edit_focus = 0;
                } else if menu::hit(l.cancel, mx, my) {
                    self.game_state = GameState::Multiplayer;
                } else if menu::hit(l.done, mx, my) {
                    if !self.edit_name.trim().is_empty() && !self.edit_ip.trim().is_empty() {
                        let name = self.edit_name.trim().to_string();
                        let ip = self.edit_ip.trim().to_string();
                        match self.edit_index {
                            // `editServerCallback` : nom/adresse/pack copiés dans l'entrée.
                            Some(i) if i < self.servers.len() => {
                                self.servers[i].name = name;
                                self.servers[i].ip = ip;
                                self.servers[i].pack = self.edit_pack;
                            }
                            // `addServerCallback` : `unhide(ip)` sinon ajout en fin de liste.
                            _ => {
                                if servers::unhide(&ip).is_some() {
                                    self.servers = servers::list();
                                    if let Some(e) = self.servers.iter_mut().find(|e| e.ip == ip) {
                                        e.name = name;
                                        e.pack = self.edit_pack;
                                    }
                                } else {
                                    self.servers.push(servers::ServerEntry {
                                        name,
                                        ip,
                                        pack: self.edit_pack,
                                        ..Default::default()
                                    });
                                }
                            }
                        }
                        servers::save(&self.servers);
                        servers::refresh(&self.servers);
                        self.game_state = GameState::Multiplayer;
                    }
                }
            }
            GameState::DirectJoinServer => {
                let l = menu::direct_join_layout(gw, gh, scale);
                if menu::hit(l.cancel, mx, my) {
                    self.game_state = GameState::Multiplayer;
                } else if menu::hit(l.join, mx, my) {
                    let ip = self.direct_ip.trim().to_string();
                    if !ip.is_empty() {
                        // `popup_prev` = Multiplayer : le bouton OK revient à la liste.
                        self.game_state = GameState::Multiplayer;
                        // `directJoinCallback` : serveur connu → on le joint, sinon ajout
                        // **caché** (`ServerList.add(server, true)`) : jamais affiché.
                        match servers::get(&ip) {
                            Some(s) => self.mp_join_message(&s.name, &s.ip),
                            None => {
                                servers::add_hidden(servers::ServerEntry {
                                    name: ip.clone(),
                                    ip: ip.clone(),
                                    pack: 1,
                                    ..Default::default()
                                });
                                self.mp_join_message(&ip, &ip);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// `JoinMultiplayerScreen.joinSelectedServer` : joint le serveur sélectionné
    /// (enregistré ou LAN). Le moteur n'a pas de réseau : la connexion est annoncée.
    fn mp_join_selected(&mut self) {
        let Some(sel) = self.server_selected else {
            return;
        };
        if let Some(j) = selected_lan(Some(sel)) {
            if let Some(s) = servers::lan_servers().get(j) {
                let (motd, address) = (s.motd.clone(), s.address.clone());
                self.mp_join_message(&motd, &address);
            }
        } else if let Some(s) = self.servers.get(sel) {
            let (name, ip) = (s.name.clone(), s.ip.clone());
            self.mp_join_message(&name, &ip);
        }
    }

    /// Popup d'information « connexion impossible » (pas de réseau dans le moteur).
    fn mp_join_message(&mut self, name: &str, ip: &str) {
        let title = crate::ui::lang_or(
            "multiplayer.status.cannot_connect",
            "Can't connect to server",
        );
        let message = if crate::minecraft_data::active_locale().starts_with("fr") {
            format!("Le multijoueur réseau n'est pas disponible dans cette version ({name} - {ip}).")
        } else {
            format!("Multiplayer networking is not available in this build ({name} - {ip}).")
        };
        self.open_message(&title, &message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Double-clic : deux clics sur la même entrée à moins de 250 ms, jamais entre
    /// deux entrées différentes.
    #[test]
    fn double_clic_meme_entree_seulement() {
        assert!(!double_click(0), "1er clic : jamais un double-clic");
        assert!(double_click(0), "2e clic immédiat sur la même entrée");
        assert!(!double_click(1), "entrée différente → nouveau compteur");
        assert!(double_click(1), "2e clic immédiat sur la même entrée");
        std::thread::sleep(Duration::from_millis(DOUBLE_CLICK_MS + 20));
        assert!(!double_click(1), "délai dépassé → pas de double-clic");
    }

    /// Le rect de rangée suit le scroll publié (comme le dessin).
    #[test]
    fn rect_de_rangee_suit_le_scroll() {
        let _g = crate::ui::screens::multiplayer::SCROLL_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::ui::screens::multiplayer::set_multiplayer_scroll(0.0);
        assert_eq!(mp_row_rect(320.0, 1.0, 0), [10.0, 36.0, 305.0, 36.0]);
        crate::ui::screens::multiplayer::set_multiplayer_scroll(36.0);
        assert_eq!(mp_row_rect(320.0, 1.0, 0), [10.0, 0.0, 305.0, 36.0]);
        assert_eq!(mp_row_rect(320.0, 1.0, 1), [10.0, 36.0, 305.0, 36.0]);
        crate::ui::screens::multiplayer::set_multiplayer_scroll(0.0);
    }
}
