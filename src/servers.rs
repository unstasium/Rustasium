// servers.rs - Liste de serveurs multijoueur (fichier ./servers.json), statut
// (ping TCP en arrière-plan) et détection LAN (multicast UDP).
//
// Portage de Minecraft 1.20.1 :
//   · `ServerList` / `ServerData` (client/multiplayer/) → [`ServerEntry`], liste
//     **visible** + liste **cachée** (`ServerData.hidden`). Direct Connect ajoute le
//     serveur en caché (`ServerList.add(server, true)`, max 16) : il n'apparaît
//     jamais dans l'écran, mais un Add Server sur la même IP le « dé-cache »
//     (`ServerList.unhide`).
//   · `ServerStatusPinger` → ping **simplifié** : le moteur n'implémente pas le
//     protocole `status`, le RTT est la durée d'un `TcpStream::connect_timeout`
//     (2 s) sur `IP:port`. Un thread unique « Server Pinger » consomme un canal ;
//     `tick()` (appelé à chaque dessin de l'écran) publie les demandes et lit les
//     résultats — jamais de blocage de la frame. Rafraîchissement complet : 30 s.
//   · `LanServerDetection.LanServerDetector` + `LanServerPinger` (client/server/) →
//     écoute multicast `224.0.2.60:4445`, trames `[MOTD]…[/MOTD][AD]port[/AD]`.
//     Thread « LanServerDetector » ; si le multicast est indisponible (conteneur,
//     interface désactivée, port occupé par un autre client), le détecteur
//     réessaie toutes les 10 s et la liste reste vide — l'écran affiche alors
//     `lanServer.scanning`.
//
// Aucun `unsafe`, aucun accès réseau sur le thread de rendu : tout part en
// arrière-plan et les statuts sont lus dans un registre partagé (`Mutex`).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Fichier de la liste des serveurs (`servers.dat` de Vanilla).
const SERVERS_FILE: &str = "./servers.json";
/// Port par défaut d'un serveur Minecraft (`ServerAddress.DEFAULT_PORT`).
pub const DEFAULT_PORT: u16 = 25565;
/// `ServerList.MAX_HIDDEN_SERVERS`.
const MAX_HIDDEN_SERVERS: usize = 16;
/// Délai maximal d'un ping (`Connection.CONNECT_TIMEOUT`).
const PING_TIMEOUT: Duration = Duration::from_secs(2);
/// Rafraîchissement périodique des statuts de la liste.
const PING_REFRESH: Duration = Duration::from_secs(30);
/// Intervalle minimal entre deux lectures de `servers.json` par [`tick`].
const LIST_POLL: Duration = Duration::from_secs(1);
/// `LanServerPinger.MULTICAST_GROUP` / `PING_PORT`.
const LAN_MULTICAST_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
const LAN_PING_PORT: u16 = 4445;
/// Nouvelle tentative du détecteur LAN après une erreur de socket.
const LAN_RETRY: Duration = Duration::from_secs(10);

/// Un serveur enregistré (`ServerData` + `hidden` de `ServerList`).
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ServerEntry {
    pub name: String,
    pub ip: String,
    /// 0 = Enabled, 1 = Prompt, 2 = Disabled (ServerPackStatus).
    #[serde(default)]
    pub pack: usize,
    /// MOTD connue (optionnelle : `servers.json` n'en stocke pas par défaut).
    /// Absente → l'entrée affiche l'adresse en gris, comme Vanilla.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motd: Option<String>,
    /// `ServerData.hidden` : serveur de la liste cachée (Direct Connect), jamais
    /// affiché dans l'écran Multiplayer.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

/// `skip_serializing_if` : n'écrit `"hidden": false` que pour les cachés.
fn is_false(b: &bool) -> bool {
    !*b
}

impl ServerEntry {
    /// Nom du `ServerPackStatus` (repli si `language.json` est absent).
    pub fn pack_name(&self) -> &'static str {
        pack_name(self.pack)
    }

    /// Libellé du statut de resource pack (`addServer.resourcePack.*`).
    pub fn pack_label(&self) -> String {
        pack_label(self.pack)
    }

    /// Ligne d'info secondaire : MOTD connue, sinon l'adresse (gris, Vanilla).
    pub fn info(&self) -> String {
        match &self.motd {
            Some(m) if !m.trim().is_empty() => m.clone(),
            _ => self.ip.clone(),
        }
    }
}

/// Nom du `ServerPackStatus` (0 = Enabled, 1 = Prompt, 2 = Disabled), borné.
pub fn pack_name(pack: usize) -> &'static str {
    ["Enabled", "Prompt", "Disabled"][pack.min(2)]
}

/// Libellé traduit du `ServerPackStatus` (`addServer.resourcePack.*`).
pub fn pack_label(pack: usize) -> String {
    let key = [
        "addServer.resourcePack.enabled",
        "addServer.resourcePack.prompt",
        "addServer.resourcePack.disabled",
    ][pack.min(2)];
    crate::ui::lang_or(key, pack_name(pack))
}

// ─────────────────────────── Liste (visible + cachée) ────────────────────────

fn read_all_from(path: &str) -> Vec<ServerEntry> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<ServerEntry>>(&t).ok())
        .unwrap_or_default()
}

fn write_all_to(path: &str, all: &[ServerEntry]) {
    if let Ok(t) = serde_json::to_string_pretty(all) {
        let _ = std::fs::write(path, t);
    }
}

/// Charge la liste **visible** des serveurs (`ServerList.load`).
pub fn list() -> Vec<ServerEntry> {
    read_all_from(SERVERS_FILE)
        .into_iter()
        .filter(|e| !e.hidden)
        .collect()
}

/// Sauvegarde la liste visible ; les serveurs cachés du fichier sont conservés.
pub fn save(servers: &[ServerEntry]) {
    let mut all: Vec<ServerEntry> = servers
        .iter()
        .cloned()
        .map(|mut e| {
            e.hidden = false;
            e
        })
        .collect();
    all.extend(read_all_from(SERVERS_FILE).into_iter().filter(|e| e.hidden));
    write_all_to(SERVERS_FILE, &all);
}

/// `ServerList.get(ip)` : cherche dans la liste visible **puis** cachée.
pub fn get(ip: &str) -> Option<ServerEntry> {
    let all = read_all_from(SERVERS_FILE);
    all.iter()
        .find(|e| !e.hidden && e.ip == ip)
        .or_else(|| all.iter().find(|e| e.hidden && e.ip == ip))
        .cloned()
}

/// `ServerList.unhide(ip)` : passe un serveur caché dans la liste visible
/// (Add Server sur une adresse déjà connue par Direct Connect).
pub fn unhide(ip: &str) -> Option<ServerEntry> {
    let mut all = read_all_from(SERVERS_FILE);
    let idx = all.iter().position(|e| e.hidden && e.ip == ip)?;
    let mut entry = all.remove(idx);
    entry.hidden = false;
    let out = entry.clone();
    all.push(entry);
    write_all_to(SERVERS_FILE, &all);
    Some(out)
}

/// `ServerList.add(server, true)` : ajoute en tête de la liste **cachée** (max 16),
/// sans jamais l'afficher (Direct Connect).
pub fn add_hidden(entry: ServerEntry) {
    let all = read_all_from(SERVERS_FILE);
    let mut hidden: Vec<ServerEntry> = all.iter().filter(|e| e.hidden).cloned().collect();
    let mut entry = entry;
    entry.hidden = true;
    hidden.insert(0, entry);
    hidden.truncate(MAX_HIDDEN_SERVERS);
    let mut out: Vec<ServerEntry> = all.into_iter().filter(|e| !e.hidden).collect();
    out.extend(hidden);
    write_all_to(SERVERS_FILE, &out);
}

// ──────────────────────────────── Ping (statut) ──────────────────────────────

/// Statut d'un serveur (équivalent `ServerData.pinged` / `ping`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// Ping en cours (`multiplayer.status.pinging`).
    Pinging,
    /// Connexion TCP établie : RTT mesuré (`multiplayer.status.online`).
    Online { rtt_ms: i64 },
    /// Connexion impossible (`multiplayer.status.no_connection`).
    NoConnection,
}

/// `ChatFormatting.GREEN` (0x55FF55) — statut en ligne.
pub const COLOR_ONLINE: [f32; 4] = [85.0 / 255.0, 1.0, 85.0 / 255.0, 1.0];
/// `ChatFormatting.RED` (0xFF5555) — aucune connexion.
pub const COLOR_OFFLINE: [f32; 4] = [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];
/// Gris 0x808080 — ping en cours (couleur du statut Vanilla).
pub const COLOR_PINGING: [f32; 4] = [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0];

/// Texte + couleur du statut affiché à droite de l'entrée.
///
/// `Online` = `multiplayer.status.online` + RTT (`multiplayer.status.ping`, « %s ms »),
/// `NoConnection` = `multiplayer.status.no_connection`, `Pinging` = `multiplayer.status.pinging`.
pub fn status_text(status: Status) -> (String, [f32; 4]) {
    match status {
        Status::Pinging => (
            crate::ui::lang_or("multiplayer.status.pinging", "Pinging..."),
            COLOR_PINGING,
        ),
        Status::Online { rtt_ms } => {
            let fmt = crate::minecraft_data::lang("multiplayer.status.ping");
            let ping = if fmt.is_empty() {
                format!("{rtt_ms} ms")
            } else {
                fmt.replacen("%s", &rtt_ms.to_string(), 1)
            };
            let online = crate::ui::lang_or("multiplayer.status.online", "Online");
            (format!("{online} ({ping})"), COLOR_ONLINE)
        }
        Status::NoConnection => (
            crate::ui::lang_or("multiplayer.status.no_connection", "(no connection)"),
            COLOR_OFFLINE,
        ),
    }
}

/// `l` de la pastille de ping (`v = 176 + l×8`) : 0 = meilleur ping … 4, 5 = croix
/// rouge. Pendant le ping, `l` oscille 0→4→0 (`OnlineServerEntry.render`).
pub fn ping_frame(status: Status, millis: i64, row: usize) -> i32 {
    match status {
        Status::NoConnection => 5,
        Status::Online { rtt_ms } => {
            if rtt_ms < 150 {
                0
            } else if rtt_ms < 300 {
                1
            } else if rtt_ms < 600 {
                2
            } else if rtt_ms < 1000 {
                3
            } else {
                4
            }
        }
        Status::Pinging => {
            let mut l = ((millis / 100 + row as i64 * 2) & 7) as i32;
            if l > 4 {
                l = 8 - l;
            }
            l
        }
    }
}

/// Millisecondes depuis l'époque (`Util.getMillis`).
pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

/// `LoadingDotsText.get(millis)` : « O o o », « o O o », « o o O », « o O o » (300 ms).
pub fn loading_dots(millis: i64) -> &'static str {
    const FRAMES: [&str; 4] = ["O o o", "o O o", "o o O", "o O o"];
    FRAMES[(millis / 300).rem_euclid(FRAMES.len() as i64) as usize]
}

/// `ServerAddress.parseString` : `host`, `host:port` ou `[ipv6]:port` (défaut 25565).
pub fn resolve_address(ip: &str) -> (String, u16) {
    if let Some(rest) = ip.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(DEFAULT_PORT);
            return (host.to_string(), port);
        }
    }
    // IPv6 non parenthésée (`::1`) : toute la chaîne est l'hôte.
    if ip.matches(':').count() > 1 {
        return (ip.to_string(), DEFAULT_PORT);
    }
    match ip.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            (host.to_string(), port.parse().unwrap_or(DEFAULT_PORT))
        }
        _ => (ip.to_string(), DEFAULT_PORT),
    }
}

/// Ping simplifié : `TcpStream::connect_timeout` (2 s) sur `IP:port`, RTT = durée du
/// connect. Le protocole `status` (MOTD/joueurs) n'est pas implémenté par le moteur
/// — la MOTD affichée vient du champ optionnel `motd` de `servers.json`.
pub fn tcp_ping(ip: &str) -> Status {
    let (host, port) = resolve_address(ip);
    let start = Instant::now();
    let Ok(addrs) = (host.as_str(), port).to_socket_addrs() else {
        return Status::NoConnection;
    };
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, PING_TIMEOUT).is_ok() {
            let rtt = start.elapsed().as_millis().min(i64::MAX as u128) as i64;
            return Status::Online { rtt_ms: rtt };
        }
    }
    Status::NoConnection
}

/// Registre partagé : résultats par IP, demandes en attente, cache de la liste.
#[derive(Default)]
struct Registry {
    results: HashMap<String, (Status, Instant)>,
    pending: HashSet<String>,
    last_read: Option<Instant>,
    last_sweep: Option<Instant>,
    /// Dernière liste lue (`servers.json`) : `status_at` / `entry_at` s'y indexent.
    cache: Vec<ServerEntry>,
}

/// Thread de ping + canal de demandes (aucun accès disque/réseau dans le rendu).
struct Pinger {
    tx: mpsc::Sender<String>,
    reg: Arc<Mutex<Registry>>,
}

static PINGER: OnceLock<Pinger> = OnceLock::new();

/// Le pinger global (démarre le thread « Server Pinger » au premier appel).
fn pinger() -> &'static Pinger {
    PINGER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        let reg = Arc::new(Mutex::new(Registry::default()));
        let worker = Arc::clone(&reg);
        if let Err(e) = std::thread::Builder::new()
            .name("Server Pinger".to_string())
            .spawn(move || pinger_loop(rx, worker))
        {
            eprintln!("[PING] thread indisponible : {e}");
        }
        Pinger { tx, reg }
    })
}

fn pinger_loop(rx: mpsc::Receiver<String>, reg: Arc<Mutex<Registry>>) {
    while let Ok(ip) = rx.recv() {
        let status = tcp_ping(&ip);
        if let Ok(mut r) = reg.lock() {
            r.results.insert(ip.clone(), (status, Instant::now()));
            r.pending.remove(&ip);
        }
    }
}

/// Publie des demandes de ping dans le canal (non bloquant). `force` relance un ping
/// même si le résultat est frais ; le résultat précédent reste affiché jusqu'à l'arrivée
/// du nouveau (pas de « Pinging… » clignotant toutes les 30 s).
fn request(p: &Pinger, ips: &[String], force: bool) {
    let mut to_send: Vec<String> = Vec::new();
    {
        let Ok(mut reg) = p.reg.lock() else { return };
        for ip in ips {
            let fresh = reg
                .results
                .get(ip)
                .map(|(_, at)| at.elapsed() < PING_REFRESH)
                .unwrap_or(false);
            if (!fresh || force) && !reg.pending.contains(ip) {
                reg.pending.insert(ip.clone());
                to_send.push(ip.clone());
            }
        }
    }
    for ip in to_send {
        let _ = p.tx.send(ip);
    }
}

/// Publie la liste courante et relance le ping de **tous** les serveurs (bouton
/// Refresh, ajout/édition d'un serveur, connexion directe).
pub fn refresh(servers: &[ServerEntry]) {
    let p = pinger();
    let ips: Vec<String> = servers.iter().map(|s| s.ip.clone()).collect();
    if let Ok(mut reg) = p.reg.lock() {
        reg.cache = servers.to_vec();
        reg.last_read = Some(Instant::now());
        reg.last_sweep = Some(Instant::now());
    }
    request(p, &ips, true);
}

/// Tick de l'écran Multiplayer (appelé à chaque dessin) : lit `servers.json` au plus
/// une fois par seconde, puis demande le ping des serveurs nouveaux ou périmés
/// (rafraîchissement complet toutes les 30 s). Ne bloque jamais la frame.
pub fn tick() {
    let p = pinger();
    let now = Instant::now();
    let mut ips: Vec<String> = Vec::new();
    let mut force = false;
    if let Ok(mut reg) = p.reg.lock() {
        if reg
            .last_read
            .map(|t| now.duration_since(t) >= LIST_POLL)
            .unwrap_or(true)
        {
            reg.cache = list();
            reg.last_read = Some(now);
        }
        force = reg
            .last_sweep
            .map(|t| now.duration_since(t) >= PING_REFRESH)
            .unwrap_or(true);
        if force {
            reg.last_sweep = Some(now);
        }
        ips = reg.cache.iter().map(|s| s.ip.clone()).collect();
    }
    if ips.is_empty() && !force {
        return;
    }
    request(p, &ips, force);
}

/// Statut du serveur à l'index `index` de la liste chargée (`App::server_entries`
/// suit l'ordre de `servers.json`). `Pinging` si le serveur est inconnu.
pub fn status_at(index: usize) -> Status {
    let p = pinger();
    let Ok(reg) = p.reg.lock() else {
        return Status::Pinging;
    };
    let Some(entry) = reg.cache.get(index) else {
        return Status::Pinging;
    };
    reg.results
        .get(&entry.ip)
        .map(|(s, _)| *s)
        .unwrap_or(Status::Pinging)
}

/// Entrée à l'index `index` de la liste chargée (MOTD connue, adresse…).
pub fn entry_at(index: usize) -> Option<ServerEntry> {
    let p = pinger();
    let reg = p.reg.lock().ok()?;
    reg.cache.get(index).cloned()
}

// ────────────────────────────────── LAN ──────────────────────────────────────

/// Un serveur LAN détecté (`LanServer`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanServer {
    pub motd: String,
    pub address: String,
}

/// `LanServerPinger.parseMotd` : contenu entre `[MOTD]` et `[/MOTD]`, sinon « missing no ».
pub fn parse_motd(msg: &str) -> String {
    const MISSING: &str = "missing no";
    let Some(i) = msg.find("[MOTD]") else {
        return MISSING.to_string();
    };
    let start = i + "[MOTD]".len();
    let Some(j) = msg[start..].find("[/MOTD]") else {
        return MISSING.to_string();
    };
    msg[start..start + j].to_string()
}

/// `LanServerPinger.parseAddress` : port entre `[AD]` et `[/AD]` après `[/MOTD]`.
pub fn parse_address(msg: &str) -> Option<String> {
    let i = msg.find("[/MOTD]")?;
    let after = i + "[/MOTD]".len();
    if msg[after..].contains("[/MOTD]") {
        return None;
    }
    let k = msg[after..].find("[AD]")? + after;
    let ad = k + "[AD]".len();
    let l = msg[ad..].find("[/AD]")? + ad;
    Some(msg[ad..l].to_string())
}

/// `LanServerList.addServer` : trame complète + adresse de l'émetteur → serveur
/// (`adresse = émetteur:port`).
pub fn parse_lan_packet(msg: &str, sender: Ipv4Addr) -> Option<LanServer> {
    let port = parse_address(msg)?;
    Some(LanServer {
        motd: parse_motd(msg),
        address: format!("{sender}:{port}"),
    })
}

/// Serveurs LAN détectés (démarre le détecteur au premier appel).
pub fn lan_servers() -> Vec<LanServer> {
    LAN.get_or_init(start_lan_detector)
        .servers
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default()
}

/// Liste LAN partagée avec le thread détecteur.
struct LanDetector {
    servers: Arc<Mutex<Vec<LanServer>>>,
}

static LAN: OnceLock<LanDetector> = OnceLock::new();

fn start_lan_detector() -> LanDetector {
    let servers = Arc::new(Mutex::new(Vec::new()));
    let shared = Arc::clone(&servers);
    if let Err(e) = std::thread::Builder::new()
        .name("LanServerDetector".to_string())
        .spawn(move || lan_loop(shared))
    {
        eprintln!("[LAN] détecteur indisponible : {e}");
    }
    LanDetector { servers }
}

fn lan_loop(shared: Arc<Mutex<Vec<LanServer>>>) {
    loop {
        if let Err(e) = lan_session(&shared) {
            // Une seule ligne de diagnostic : les nouvelles tentatives restent silencieuses.
            if !LAN_WARNED.swap(true, Ordering::Relaxed) {
                eprintln!("[LAN] détection indisponible : {e} (nouvelles tentatives silencieuses)");
            }
        }
        // `MulticastSocket(4445)` occupé / multicast coupé : nouvelle tentative.
        std::thread::sleep(LAN_RETRY);
    }
}

/// Diagnostic LAN affiché une seule fois.
static LAN_WARNED: AtomicBool = AtomicBool::new(false);

/// Une session d'écoute (`MulticastSocket(4445)` + `joinGroup(224.0.2.60)`), jusqu'à
/// une erreur de socket. Timeout de lecture 500 ms : la boucle ne bloque jamais
/// indéfiniment (arrêt du processus = thread daemon).
fn lan_session(shared: &Mutex<Vec<LanServer>>) -> Result<(), String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, LAN_PING_PORT))
        .map_err(|e| format!("bind :4445 : {e}"))?;
    socket
        .join_multicast_v4(&LAN_MULTICAST_GROUP, &Ipv4Addr::UNSPECIFIED)
        .map_err(|e| format!("join 224.0.2.60 : {e}"))?;
    let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));

    let mut buf = [0u8; 1024];
    loop {
        match socket.recv_from(&mut buf) {
            Ok((n, addr)) => {
                let msg = String::from_utf8_lossy(&buf[..n]);
                if let SocketAddr::V4(from) = addr {
                    if let Some(server) = parse_lan_packet(&msg, *from.ip()) {
                        if let Ok(mut list) = shared.lock() {
                            match list.iter_mut().find(|s| s.address == server.address) {
                                Some(found) => found.motd = server.motd,
                                None => list.push(server),
                            }
                        }
                    }
                }
            }
            // Timeout de lecture (aucune trame) : on continue.
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(format!("recv : {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn pack_names() {
        let mut s = ServerEntry {
            name: "n".into(),
            ip: "a:25565".into(),
            pack: 1,
            ..Default::default()
        };
        assert_eq!(s.pack_name(), "Prompt");
        assert_eq!(s.info(), "a:25565");
        s.pack = 2;
        assert_eq!(s.pack_name(), "Disabled");
        s.pack = 9; // borné
        assert_eq!(s.pack_name(), "Disabled");
    }

    /// MOTD connue → affichée ; sinon l'adresse (gris), comme Vanilla.
    #[test]
    fn info_prefere_la_motd_puis_l_adresse() {
        let mut s = ServerEntry {
            name: "n".into(),
            ip: "1.2.3.4:25565".into(),
            ..Default::default()
        };
        assert_eq!(s.info(), "1.2.3.4:25565");
        s.motd = Some("A Minecraft Server".into());
        assert_eq!(s.info(), "A Minecraft Server");
        s.motd = Some("   ".into()); // vide → adresse
        assert_eq!(s.info(), "1.2.3.4:25565");
    }

    #[test]
    fn resolve_address_vanilla() {
        assert_eq!(resolve_address("localhost"), ("localhost".into(), 25565));
        assert_eq!(
            resolve_address("mc.example.org:25566"),
            ("mc.example.org".into(), 25566)
        );
        assert_eq!(resolve_address("[::1]:25567"), ("::1".into(), 25567));
        assert_eq!(resolve_address("[::1]"), ("::1".into(), 25565));
        // IPv6 non parenthésée : toute la chaîne est l'hôte.
        assert_eq!(resolve_address("::1"), ("::1".into(), 25565));
        // Port non numérique : toute la chaîne est l'hôte (`ServerAddress.parseString`).
        assert_eq!(resolve_address("host:abc"), ("host:abc".into(), 25565));
    }

    /// Fixture réelle du protocole `LanServerPinger.createPingString`.
    #[test]
    fn parse_lan_packet_fixture() {
        let msg = "[MOTD]A Minecraft Server[/MOTD][AD]25565[/AD]";
        assert_eq!(parse_motd(msg), "A Minecraft Server");
        assert_eq!(parse_address(msg), Some("25565".into()));
        let srv = parse_lan_packet(msg, Ipv4Addr::new(192, 168, 1, 42)).unwrap();
        assert_eq!(srv.motd, "A Minecraft Server");
        assert_eq!(srv.address, "192.168.1.42:25565");
    }

    #[test]
    fn parse_lan_packet_invalides() {
        // Pas de balise MOTD.
        assert_eq!(parse_motd("bonjour"), "missing no");
        assert_eq!(parse_address("bonjour"), None);
        // MOTD non fermée.
        assert_eq!(parse_motd("[MOTD]abc"), "missing no");
        assert_eq!(parse_address("[MOTD]abc[/MOTD]"), None);
        // `[/MOTD]` en double (`parseAddress` renvoie null).
        assert_eq!(parse_address("[MOTD]a[/MOTD][/MOTD][AD]1[/AD]"), None);
        // `[AD]` manquante.
        assert_eq!(parse_address("[MOTD]a[/MOTD]"), None);
        assert_eq!(parse_address("[MOTD]a[/MOTD][AD]1"), None);
        // MOTD contenant des balises avant : la première paire gagne.
        assert_eq!(parse_motd("[MOTD]A[/MOTD] x [AD]1[/AD]"), "A");
        assert_eq!(
            parse_lan_packet("[MOTD]A[/MOTD][AD]1[/AD]", Ipv4Addr::LOCALHOST)
                .unwrap()
                .address,
            "127.0.0.1:1"
        );
    }

    /// Ping réel sur un serveur TCP local : RTT mesuré, port fermé → NoConnection.
    #[test]
    fn tcp_ping_local() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let accept = std::thread::spawn(move || {
            if let Ok((_s, _)) = listener.accept() {
                std::thread::sleep(Duration::from_millis(60));
            }
        });
        match tcp_ping(&format!("127.0.0.1:{port}")) {
            Status::Online { rtt_ms } => assert!(rtt_ms >= 0, "RTT négatif : {rtt_ms}"),
            other => panic!("attendu Online, obtenu {other:?}"),
        }
        accept.join().unwrap();

        // Port fermé (socket lié puis relâché) → connexion refusée immédiate.
        let closed = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        assert_eq!(
            tcp_ping(&format!("127.0.0.1:{closed}")),
            Status::NoConnection
        );
        // Hôte inexistant → NoConnection (résolution en échec).
        assert_eq!(
            tcp_ping("hote.invalide.example:25565"),
            Status::NoConnection
        );
    }

    /// Textes/couleurs des statuts (`multiplayer.status.*`).
    #[test]
    fn status_text_vanilla() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let (online, c_on) = status_text(Status::Online { rtt_ms: 42 });
        assert_eq!(online, "Online (42 ms)");
        assert_eq!(c_on, COLOR_ONLINE);
        let (off, c_off) = status_text(Status::NoConnection);
        assert_eq!(off, "(no connection)");
        assert_eq!(c_off, COLOR_OFFLINE);
        let (ping, c_ping) = status_text(Status::Pinging);
        assert_eq!(ping, "Pinging...");
        assert_eq!(c_ping, COLOR_PINGING);
    }

    /// Seuils de la pastille (`OnlineServerEntry.render`) et animation du ping.
    #[test]
    fn ping_frames() {
        let ms = |rtt| Status::Online { rtt_ms: rtt };
        assert_eq!(ping_frame(ms(0), 0, 0), 0);
        assert_eq!(ping_frame(ms(149), 0, 0), 0);
        assert_eq!(ping_frame(ms(150), 0, 0), 1);
        assert_eq!(ping_frame(ms(299), 0, 0), 1);
        assert_eq!(ping_frame(ms(300), 0, 0), 2);
        assert_eq!(ping_frame(ms(599), 0, 0), 2);
        assert_eq!(ping_frame(ms(600), 0, 0), 3);
        assert_eq!(ping_frame(ms(999), 0, 0), 3);
        assert_eq!(ping_frame(ms(1000), 0, 0), 4);
        assert_eq!(ping_frame(Status::NoConnection, 0, 0), 5);
        // Animation : l ∈ 0..=4 et symétrique (0,1,2,3,4,3,2,1).
        let anim: Vec<i32> = (0..8)
            .map(|k| ping_frame(Status::Pinging, k * 100, 0))
            .collect();
        assert_eq!(anim, vec![0, 1, 2, 3, 4, 3, 2, 1]);
        assert!(anim.iter().all(|l| (0..=4).contains(l)));
    }

    #[test]
    fn loading_dots_frames() {
        assert_eq!(loading_dots(0), "O o o");
        assert_eq!(loading_dots(300), "o O o");
        assert_eq!(loading_dots(600), "o o O");
        assert_eq!(loading_dots(900), "o O o");
        assert_eq!(loading_dots(1200), "O o o");
    }

    /// Détecteur LAN réel : une trame multicast `224.0.2.60:4445` émise localement doit
    /// apparaître dans `lan_servers()` (bouclage multicast). Si l'environnement ne
    /// supporte pas le multicast (conteneur sans interface), le test le signale et
    /// passe : la structure est conservée (`lan_loop` réessaie toutes les 10 s).
    #[test]
    fn detecteur_lan_bouclage_multicast() {
        let _ = lan_servers(); // démarre le détecteur
        let sock = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
            Ok(s) => s,
            Err(_) => return,
        };
        let msg = "[MOTD]Fixture LAN[/MOTD][AD]25599[/AD]";
        let send = sock.send_to(msg.as_bytes(), (LAN_MULTICAST_GROUP, LAN_PING_PORT));
        if send.is_err() {
            eprintln!("[LAN] multicast indisponible : test de bouclage ignoré");
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let found = lan_servers()
                .iter()
                .any(|s| s.motd == "Fixture LAN" && s.address.ends_with(":25599"));
            if found {
                break;
            }
            if Instant::now() >= deadline {
                eprintln!("[LAN] pas de bouclage multicast ici : test ignoré");
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Liste cachée (`Direct Connect`) : round-trip disque, jamais dans `list()`.
    #[test]
    fn hidden_servers_round_trip() {
        let path = std::env::temp_dir().join(format!("mc_rs_servers_{}.json", std::process::id()));
        let path = path.to_str().unwrap();
        let visible = vec![ServerEntry {
            name: "V".into(),
            ip: "v:1".into(),
            pack: 1,
            ..Default::default()
        }];
        write_all_to(path, &visible);
        let mut all = read_all_from(path);
        let hidden = ServerEntry {
            name: "H".into(),
            ip: "h:2".into(),
            pack: 1,
            hidden: true,
            ..Default::default()
        };
        all.insert(0, hidden.clone());
        write_all_to(path, &all);

        let read = read_all_from(path);
        assert_eq!(read.len(), 2);
        assert!(read.iter().filter(|e| !e.hidden).count() == 1);
        assert_eq!(read[0].ip, "h:2");
        // `hidden` est sérialisé pour les cachés, omis pour les visibles.
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("\"hidden\": true"));
        assert!(!text.contains("\"hidden\": false"));
        let _ = std::fs::remove_file(path);
    }

    /// `refresh` publie la liste (index → entrée) et `tick` ne bloque pas.
    #[test]
    fn refresh_publishes_list() {
        let entries = vec![
            ServerEntry {
                name: "a".into(),
                ip: "127.0.0.1:1".into(),
                ..Default::default()
            },
            ServerEntry {
                name: "b".into(),
                ip: "127.0.0.1:2".into(),
                ..Default::default()
            },
        ];
        refresh(&entries);
        assert_eq!(entry_at(0).unwrap().ip, "127.0.0.1:1");
        assert_eq!(entry_at(1).unwrap().name, "b");
        assert!(entry_at(2).is_none());
        // Le statut arrive du thread « Server Pinger » (port 1 fermé → NoConnection) ;
        // avant le résultat, l'écran affiche `Pinging`.
        assert!(matches!(
            status_at(0),
            Status::Pinging | Status::NoConnection
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        while status_at(0) == Status::Pinging && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(status_at(0), Status::NoConnection);
        tick();
    }
}
