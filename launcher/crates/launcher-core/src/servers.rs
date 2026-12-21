//! Liste des serveurs Minecraft (`servers.dat`).
//!
//! Ce module reproduit le format et le comportement Vanilla de `ServerList`
//! et `ServerData` : un fichier **NBT brut, non compressé**, dont le compound
//! racine contient une liste `servers` de compounds. Chaque entrée porte les
//! clés `name`, `ip`, éventuellement `icon` (PNG en base64), éventuellement
//! `acceptTextures` (octet booléen) et `hidden` (octet booléen). Les serveurs
//! masqués restent dans la même liste avec `hidden=true` ; Vanilla les écrit
//! après les serveurs visibles.
//!
//! Les tags NBT inconnus rencontrés au niveau racine ou dans une entrée sont
//! conservés tels quels lors d'un aller-retour lecture → écriture. La lecture
//! est bornée (taille de fichier, profondeur, nombre de tags) afin qu'un
//! fichier corrompu produise une erreur claire sans allocation abusive ni
//! panique.
//!
//! L'écriture est atomique : le contenu est encodé en mémoire puis écrit dans
//! un fichier temporaire du même dossier avant remplacement, l'ancien
//! `servers.dat` étant au préalable déplacé en `servers.dat_old` comme le fait
//! Vanilla.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Nombre maximal de serveurs masqués conservés (limite Vanilla de
/// `ServerList.MAX_HIDDEN_SERVERS`, appliquée à l'ajout dans la liste cachée).
///
/// La liste des serveurs visibles n'a pas de limite de stockage : la grille de
/// 16 emplacements de l'écran multijoueur relève uniquement de l'interface.
pub const MAX_HIDDEN_SERVERS: usize = 16;

/// Taille maximale acceptée pour un fichier `servers.dat` (16 Mio).
const MAX_SERVERS_FILE_BYTES: usize = 16 * 1024 * 1024;

const SERVERS_KEY: &str = "servers";
const OLD_FILE_SUFFIX: &str = "_old";

/// Compteur utilisé pour nommer les fichiers temporaires d'écriture.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Entrée de serveur dans `servers.dat`.
///
/// Les champs NBT inconnus (par exemple `preventsChatReports` présent dans
/// certains fichiers réels) sont conservés de façon transparente et réécrits
/// à l'identique lors de l'écriture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerEntry {
    /// Nom affiché du serveur (clé NBT `name`).
    pub name: String,
    /// Adresse du serveur, éventuellement `hôte:port` (clé NBT `ip`).
    pub ip: String,
    /// Icône PNG encodée en base64 (clé NBT `icon`, omise quand `None`).
    pub icon: Option<String>,
    /// Préférence pour les packs de ressources (clé NBT `acceptTextures`) :
    /// `Some(true)` activé, `Some(false)` désactivé, `None` absent (demander).
    pub accept_textures: Option<bool>,
    /// `true` si l'entrée est masquée (clé NBT `hidden`).
    pub hidden: bool,
    /// Champs NBT supplémentaires conservés tels quels.
    #[serde(skip)]
    extra: NbtCompound,
}

impl ServerEntry {
    /// Crée une entrée visible, sans icône ni préférence de pack de ressources.
    pub fn new(name: impl Into<String>, ip: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ip: ip.into(),
            icon: None,
            accept_textures: None,
            hidden: false,
            extra: NbtCompound::default(),
        }
    }

    /// Noms des champs NBT inconnus conservés pour cette entrée.
    pub fn extra_keys(&self) -> Vec<&str> {
        self.extra.keys()
    }

    /// Construit une entrée depuis un compound NBT, en retirant les clés
    /// connues et en gardant le reste dans `extra`.
    ///
    /// Les types incohérents sont tolérés comme Vanilla : une clé `name`/`ip`
    /// non textuelle devient une chaîne vide, une icône non textuelle est
    /// ignorée, `acceptTextures` n'est lu que s'il s'agit d'un octet.
    fn from_nbt(mut compound: NbtCompound) -> Self {
        let name = match compound.remove("name") {
            Some(NbtTag::String(value)) => value,
            _ => String::new(),
        };
        let ip = match compound.remove("ip") {
            Some(NbtTag::String(value)) => value,
            _ => String::new(),
        };
        let icon = match compound.remove("icon") {
            Some(NbtTag::String(value)) => Some(value),
            _ => None,
        };
        let accept_textures = match compound.remove("acceptTextures") {
            Some(NbtTag::Byte(value)) => Some(value != 0),
            _ => None,
        };
        let hidden = match compound.remove("hidden") {
            Some(tag) => tag.as_i64().map(|value| value != 0).unwrap_or(false),
            None => false,
        };
        Self {
            name,
            ip,
            icon,
            accept_textures,
            hidden,
            extra: compound,
        }
    }

    /// Sérialise l'entrée en compound NBT. `hidden` est forcé à la valeur de
    /// la liste (visible ou masquée) comme dans `ServerList.save()`.
    fn to_nbt(&self, hidden: bool) -> NbtCompound {
        let mut compound = NbtCompound::default();
        compound.insert("name", NbtTag::String(self.name.clone()));
        compound.insert("ip", NbtTag::String(self.ip.clone()));
        if let Some(icon) = &self.icon {
            compound.insert("icon", NbtTag::String(icon.clone()));
        }
        if let Some(accept) = self.accept_textures {
            compound.insert("acceptTextures", NbtTag::Byte(i8::from(accept)));
        }
        compound.insert("hidden", NbtTag::Byte(i8::from(hidden)));
        for (key, tag) in self.extra.iter() {
            compound.insert(key, tag.clone());
        }
        compound
    }
}

/// Contenu du fichier `servers.dat` : serveurs visibles, serveurs masqués et
/// tags NBT racine inconnus.
///
/// Comme Vanilla, le fichier ne contient qu'une seule liste NBT `servers` ;
/// les entrées masquées y figurent avec `hidden=true`. En mémoire, les deux
/// catégories sont séparées pour préserver leur ordre respectif, et
/// l'écriture place les serveurs visibles avant les masqués.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ServerList {
    servers: Vec<ServerEntry>,
    hidden_servers: Vec<ServerEntry>,
    #[serde(skip)]
    extra: NbtCompound,
}

impl ServerList {
    /// Crée une liste de serveurs vide.
    pub fn new() -> Self {
        Self::default()
    }

    /// Serveurs visibles, dans l'ordre du fichier.
    pub fn servers(&self) -> &[ServerEntry] {
        &self.servers
    }

    /// Serveurs masqués, dans l'ordre du fichier.
    pub fn hidden_servers(&self) -> &[ServerEntry] {
        &self.hidden_servers
    }

    /// Nombre de serveurs visibles.
    pub fn len(&self) -> usize {
        self.servers.len()
    }

    /// `true` si aucun serveur visible n'est enregistré.
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    /// Nombre de serveurs masqués.
    pub fn hidden_len(&self) -> usize {
        self.hidden_servers.len()
    }

    /// Serveur visible à l'index `index`.
    pub fn get(&self, index: usize) -> Option<&ServerEntry> {
        self.servers.get(index)
    }

    /// Serveur (visible d'abord, puis masqué) dont l'adresse vaut exactement
    /// `ip`.
    pub fn get_by_ip(&self, ip: &str) -> Option<&ServerEntry> {
        self.servers
            .iter()
            .find(|server| server.ip == ip)
            .or_else(|| self.hidden_servers.iter().find(|server| server.ip == ip))
    }

    /// Noms des tags NBT racine inconnus conservés.
    pub fn root_extra_keys(&self) -> Vec<&str> {
        self.extra.keys()
    }

    /// Ajoute un serveur visible à la fin de la liste et renvoie son index.
    ///
    /// Le champ `hidden` de l'entrée est forcé à `false`.
    pub fn add(&mut self, mut entry: ServerEntry) -> usize {
        entry.hidden = false;
        let index = self.servers.len();
        self.servers.push(entry);
        index
    }

    /// Ajoute un serveur masqué en tête de liste, en forçant `hidden=true` et
    /// en tronquant la liste à [`MAX_HIDDEN_SERVERS`] (comportement Vanilla).
    pub fn add_hidden(&mut self, mut entry: ServerEntry) {
        entry.hidden = true;
        self.hidden_servers.insert(0, entry);
        self.hidden_servers.truncate(MAX_HIDDEN_SERVERS);
    }

    /// Supprime le serveur visible à l'index `index` et le renvoie.
    pub fn remove(&mut self, index: usize) -> Option<ServerEntry> {
        if index < self.servers.len() {
            Some(self.servers.remove(index))
        } else {
            None
        }
    }

    /// Supprime le serveur masqué à l'index `index` et le renvoie.
    pub fn remove_hidden(&mut self, index: usize) -> Option<ServerEntry> {
        if index < self.hidden_servers.len() {
            Some(self.hidden_servers.remove(index))
        } else {
            None
        }
    }

    /// Supprime le premier serveur dont l'adresse vaut `ip` (visibles d'abord,
    /// puis masqués) et le renvoie.
    pub fn remove_by_ip(&mut self, ip: &str) -> Option<ServerEntry> {
        if let Some(index) = self.servers.iter().position(|server| server.ip == ip) {
            Some(self.servers.remove(index))
        } else if let Some(index) = self
            .hidden_servers
            .iter()
            .position(|server| server.ip == ip)
        {
            Some(self.hidden_servers.remove(index))
        } else {
            None
        }
    }

    /// Accès mutable au serveur visible à l'index `index`, pour éditer ses
    /// champs en conservant ses tags NBT inconnus.
    pub fn server_mut(&mut self, index: usize) -> Option<&mut ServerEntry> {
        self.servers.get_mut(index)
    }

    /// Accès mutable au serveur masqué à l'index `index`.
    pub fn hidden_server_mut(&mut self, index: usize) -> Option<&mut ServerEntry> {
        self.hidden_servers.get_mut(index)
    }

    /// Remplace le serveur visible à l'index `index` et renvoie l'ancien.
    ///
    /// Le champ `hidden` de la nouvelle entrée est forcé à `false`.
    pub fn replace(&mut self, index: usize, mut entry: ServerEntry) -> Option<ServerEntry> {
        let slot = self.servers.get_mut(index)?;
        entry.hidden = false;
        Some(std::mem::replace(slot, entry))
    }

    /// Renomme le serveur visible à l'index `index`.
    pub fn rename(&mut self, index: usize, name: impl Into<String>) -> bool {
        match self.server_mut(index) {
            Some(server) => {
                server.name = name.into();
                true
            }
            None => false,
        }
    }

    /// Modifie l'adresse du serveur visible à l'index `index`.
    pub fn set_ip(&mut self, index: usize, ip: impl Into<String>) -> bool {
        match self.server_mut(index) {
            Some(server) => {
                server.ip = ip.into();
                true
            }
            None => false,
        }
    }

    /// Modifie l'icône base64 du serveur visible à l'index `index`
    /// (`None` efface l'icône).
    pub fn set_icon(&mut self, index: usize, icon: Option<&str>) -> bool {
        match self.server_mut(index) {
            Some(server) => {
                server.icon = icon.map(str::to_owned);
                true
            }
            None => false,
        }
    }

    /// Modifie la préférence de pack de ressources du serveur visible à
    /// l'index `index`.
    pub fn set_accept_textures(&mut self, index: usize, accept_textures: Option<bool>) -> bool {
        match self.server_mut(index) {
            Some(server) => {
                server.accept_textures = accept_textures;
                true
            }
            None => false,
        }
    }

    /// Échange deux serveurs visibles ; renvoie `false` si un index est hors
    /// limites.
    pub fn swap(&mut self, a: usize, b: usize) -> bool {
        if a < self.servers.len() && b < self.servers.len() {
            self.servers.swap(a, b);
            true
        } else {
            false
        }
    }

    /// Déplace le serveur visible à l'index `index` d'une position vers le
    /// haut ; renvoie `false` s'il est déjà en tête ou hors limites.
    pub fn move_up(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.servers.len() {
            return false;
        }
        self.servers.swap(index, index - 1);
        true
    }

    /// Déplace le serveur visible à l'index `index` d'une position vers le
    /// bas ; renvoie `false` s'il est déjà en dernier ou hors limites.
    pub fn move_down(&mut self, index: usize) -> bool {
        match index.checked_add(1) {
            Some(next) if next < self.servers.len() => {
                self.servers.swap(index, next);
                true
            }
            _ => false,
        }
    }

    /// Retire le serveur masqué d'adresse `ip`, le rend visible et l'ajoute à
    /// la fin des serveurs visibles (comportement Vanilla `unhide`). Renvoie
    /// son nouvel index visible.
    pub fn unhide(&mut self, ip: &str) -> Option<usize> {
        let index = self
            .hidden_servers
            .iter()
            .position(|server| server.ip == ip)?;
        let mut entry = self.hidden_servers.remove(index);
        entry.hidden = false;
        let visible_index = self.servers.len();
        self.servers.push(entry);
        Some(visible_index)
    }

    /// Lit `servers.dat` depuis `path` (raccourci de [`read_servers`]).
    pub fn load(path: &Path) -> Result<Self> {
        read_servers(path)
    }

    /// Écrit atomiquement ce contenu dans `path` (raccourci de
    /// [`write_servers`]).
    pub fn save(&self, path: &Path) -> Result<()> {
        write_servers(path, self)
    }
}

/// Lit un fichier `servers.dat` au format NBT brut Vanilla.
///
/// Un fichier absent renvoie une liste vide sans créer de fichier. Un fichier
/// illisible, tronqué, trop volumineux ou de structure NBT invalide renvoie
/// une erreur claire (jamais de panique). Les champs NBT inconnus du compound
/// racine et de chaque entrée sont conservés.
///
/// Le champ racine `servers` absent est toléré comme une liste vide (comme
/// Vanilla) ; s'il est présent avec un type autre qu'une liste de compounds,
/// une erreur est renvoyée.
pub fn read_servers(path: &Path) -> Result<ServerList> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(ServerList::new()),
        Err(error) => return Err(Error::io(path, error)),
    };
    let mut bytes = Vec::new();
    let mut limited = file.take(MAX_SERVERS_FILE_BYTES as u64 + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| Error::io(path, error))?;
    if bytes.len() > MAX_SERVERS_FILE_BYTES {
        return Err(Error::msg(format!(
            "fichier de serveurs trop volumineux « {} » (limite de {} octets)",
            path.display(),
            MAX_SERVERS_FILE_BYTES
        )));
    }
    let root = nbt::decode_root(&bytes).map_err(|reason| {
        Error::msg(format!(
            "fichier de serveurs illisible « {} » : {}",
            path.display(),
            reason
        ))
    })?;

    let mut extra = root;
    let servers_tag = extra.remove(SERVERS_KEY);
    let mut list = ServerList {
        servers: Vec::new(),
        hidden_servers: Vec::new(),
        extra,
    };
    let Some(tag) = servers_tag else {
        return Ok(list);
    };
    match tag {
        NbtTag::List {
            element_type,
            items,
        } => {
            if !items.is_empty() && element_type != nbt::TAG_COMPOUND {
                return Err(Error::msg(format!(
                    "fichier de serveurs illisible « {} » : le champ « servers » n'est pas une liste de compounds (type {})",
                    path.display(),
                    element_type
                )));
            }
            for item in items {
                match item {
                    NbtTag::Compound(compound) => {
                        let entry = ServerEntry::from_nbt(compound);
                        if entry.hidden {
                            list.hidden_servers.push(entry);
                        } else {
                            list.servers.push(entry);
                        }
                    }
                    _ => {
                        return Err(Error::msg(format!(
                            "fichier de serveurs illisible « {} » : entrée de la liste « servers » non compound",
                            path.display()
                        )));
                    }
                }
            }
            Ok(list)
        }
        _ => Err(Error::msg(format!(
            "fichier de serveurs illisible « {} » : le champ « servers » n'est pas une liste NBT",
            path.display()
        ))),
    }
}

/// Écrit un fichier `servers.dat` au format NBT brut Vanilla.
///
/// Le compound racine contient la liste `servers` (visibles puis masqués,
/// chaque entrée portant `hidden` en octet booléen) ainsi que les éventuels
/// tags racine inconnus conservés dans `servers`. Les dossiers parents
/// manquants sont créés.
///
/// L'écriture est atomique : encodage complet en mémoire, écriture et
/// synchronisation dans un fichier temporaire du même dossier, sauvegarde de
/// l'ancien fichier en `<nom>_old` (soit `servers.dat_old`) s'il exists, puis
/// renommage du temporaire à la place du fichier cible. En cas d'échec, le
/// fichier temporaire est supprimé et l'ancien fichier est restauré si
/// possible.
pub fn write_servers(path: &Path, servers: &ServerList) -> Result<()> {
    let bytes = encode_servers(servers).map_err(|reason| {
        Error::msg(format!(
            "impossible d'encoder la liste des serveurs pour « {} » : {}",
            path.display(),
            reason
        ))
    })?;
    write_atomic(path, &bytes)
}

/// Encode la liste complète en NBT brut (non compressé).
fn encode_servers(servers: &ServerList) -> nbt::NbtResult<Vec<u8>> {
    let mut root = servers.extra.clone();
    let total = servers.servers.len() + servers.hidden_servers.len();
    let mut items = Vec::with_capacity(total);
    for entry in &servers.servers {
        items.push(NbtTag::Compound(entry.to_nbt(false)));
    }
    for entry in &servers.hidden_servers {
        items.push(NbtTag::Compound(entry.to_nbt(true)));
    }
    // ListTag.write() de Vanilla écrit le type 0 pour une liste vide.
    let element_type = if items.is_empty() {
        nbt::TAG_END
    } else {
        nbt::TAG_COMPOUND
    };
    root.insert(
        SERVERS_KEY,
        NbtTag::List {
            element_type,
            items,
        },
    );
    nbt::encode_root(&root)
}

/// Chemin de sauvegarde `servers.dat_old` placé à côté du fichier cible.
fn backup_path(path: &Path) -> Result<PathBuf> {
    let file_name = path.file_name().ok_or_else(|| {
        Error::msg(format!(
            "chemin de fichier de serveurs invalide « {} »",
            path.display()
        ))
    })?;
    let mut backup_name = file_name.to_os_string();
    backup_name.push(OLD_FILE_SUFFIX);
    Ok(path.with_file_name(backup_name))
}

/// Dossier parent à utiliser pour le fichier temporaire.
fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// Crée un fichier temporaire unique dans le dossier du fichier cible.
fn create_temp_file(path: &Path) -> Result<(PathBuf, File)> {
    let file_name = path.file_name().ok_or_else(|| {
        Error::msg(format!(
            "chemin de fichier de serveurs invalide « {} »",
            path.display()
        ))
    })?;
    let parent = parent_dir(path);
    for _ in 0..32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut temp_name = file_name.to_os_string();
        temp_name.push(format!(".tmp-{}-{seq}", std::process::id()));
        let temp_path = parent.join(temp_name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(Error::io(temp_path, error)),
        }
    }
    Err(Error::msg(format!(
        "impossible de créer un fichier temporaire pour « {} »",
        path.display()
    )))
}

/// Écrit `bytes` de façon atomique dans `path` avec sauvegarde `_old`.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => {
            return Err(Error::msg(format!(
                "impossible d'écrire la liste des serveurs : « {} » est un dossier",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(Error::io(path, error)),
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| Error::io(parent, error))?;
        }
    }

    let backup = backup_path(path)?;
    let (temp_path, mut file) = create_temp_file(path)?;
    let write_result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(Error::io(path, error));
    }

    let had_old = match fs::metadata(path) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            return Err(Error::io(path, error));
        }
    };
    let mut backup_created = false;
    if had_old {
        if let Err(error) = fs::remove_file(&backup) {
            if error.kind() != std::io::ErrorKind::NotFound {
                let _ = fs::remove_file(&temp_path);
                return Err(Error::io(backup.as_path(), error));
            }
        }
        if let Err(error) = fs::rename(path, &backup) {
            let _ = fs::remove_file(&temp_path);
            return Err(Error::io(path, error));
        }
        backup_created = true;
    }

    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        if backup_created {
            let _ = fs::rename(&backup, path);
        }
        return Err(Error::io(path, error));
    }
    Ok(())
}

/// Sous-module NBT minimal, sûr et sans dépendance externe.
///
/// `servers.dat` n'est **pas** compressé gzip : `NbtIo.read(File)` et
/// `NbtIo.write(CompoundTag, File)` lisent et écrivent le NBT brut. Ce module
/// couvre les douze types de tags, utilise l'UTF-8 modifié de Java
/// (`DataInput.readUTF`) pour les chaînes et borne toutes les allocations.
mod nbt {
    /// Type NBT `End` (0), utilisé notamment pour une liste vide.
    pub(super) const TAG_END: u8 = 0;
    /// Type NBT `Byte` (1).
    pub(super) const TAG_BYTE: u8 = 1;
    const TAG_SHORT: u8 = 2;
    /// Type NBT `Int` (3).
    pub(super) const TAG_INT: u8 = 3;
    const TAG_LONG: u8 = 4;
    const TAG_FLOAT: u8 = 5;
    const TAG_DOUBLE: u8 = 6;
    const TAG_BYTE_ARRAY: u8 = 7;
    /// Type NBT `String` (8).
    pub(super) const TAG_STRING: u8 = 8;
    const TAG_LIST: u8 = 9;
    /// Type NBT `Compound` (10).
    pub(super) const TAG_COMPOUND: u8 = 10;
    const TAG_INT_ARRAY: u8 = 11;
    const TAG_LONG_ARRAY: u8 = 12;

    /// Profondeur maximale d'imbrication, comme Vanilla (`> 512` refusé).
    const MAX_DEPTH: usize = 512;
    /// Nombre maximal de tags lus, borne anti-allocation sur fichier piégé.
    const MAX_TAGS: usize = 1_000_000;

    /// Résultat interne du décodeur/encodeur NBT (message lisible en français).
    pub(super) type NbtResult<T> = std::result::Result<T, String>;

    /// Valeur NBT typée (les douze types, hors `End`).
    #[derive(Debug, Clone, PartialEq)]
    pub(super) enum NbtTag {
        Byte(i8),
        Short(i16),
        Int(i32),
        Long(i64),
        Float(f32),
        Double(f64),
        ByteArray(Vec<u8>),
        String(String),
        List {
            element_type: u8,
            items: Vec<NbtTag>,
        },
        Compound(NbtCompound),
        IntArray(Vec<i32>),
        LongArray(Vec<i64>),
    }

    impl NbtTag {
        /// Identifiant NBT du type de ce tag.
        fn type_id(&self) -> u8 {
            match self {
                NbtTag::Byte(_) => TAG_BYTE,
                NbtTag::Short(_) => TAG_SHORT,
                NbtTag::Int(_) => TAG_INT,
                NbtTag::Long(_) => TAG_LONG,
                NbtTag::Float(_) => TAG_FLOAT,
                NbtTag::Double(_) => TAG_DOUBLE,
                NbtTag::ByteArray(_) => TAG_BYTE_ARRAY,
                NbtTag::String(_) => TAG_STRING,
                NbtTag::List { .. } => TAG_LIST,
                NbtTag::Compound(_) => TAG_COMPOUND,
                NbtTag::IntArray(_) => TAG_INT_ARRAY,
                NbtTag::LongArray(_) => TAG_LONG_ARRAY,
            }
        }

        /// Convertit un tag numérique en entier (comme `NumericTag.getAsByte`
        /// utilisé par `CompoundTag.getBoolean` pour `hidden`).
        pub(super) fn as_i64(&self) -> Option<i64> {
            match self {
                NbtTag::Byte(value) => Some(i64::from(*value)),
                NbtTag::Short(value) => Some(i64::from(*value)),
                NbtTag::Int(value) => Some(i64::from(*value)),
                NbtTag::Long(value) => Some(*value),
                NbtTag::Float(value) => Some(*value as i64),
                NbtTag::Double(value) => Some(*value as i64),
                _ => None,
            }
        }
    }

    /// Compound NBT conservant l'ordre d'insertion et tous ses tags.
    #[derive(Debug, Clone, PartialEq, Default)]
    pub(super) struct NbtCompound {
        entries: Vec<(String, NbtTag)>,
    }

    impl NbtCompound {
        /// Insère ou remplace un tag nommé (comportement `CompoundTag.put`).
        pub(super) fn insert(&mut self, name: impl Into<String>, tag: NbtTag) {
            let name = name.into();
            if let Some((_, existing)) = self.entries.iter_mut().find(|(key, _)| *key == name) {
                *existing = tag;
            } else {
                self.entries.push((name, tag));
            }
        }

        /// Retire un tag nommé et le renvoie s'il existe.
        pub(super) fn remove(&mut self, name: &str) -> Option<NbtTag> {
            let index = self.entries.iter().position(|(key, _)| key == name)?;
            Some(self.entries.remove(index).1)
        }

        /// Itère sur les champs dans l'ordre de lecture/insertion.
        pub(super) fn iter(&self) -> impl Iterator<Item = (&str, &NbtTag)> {
            self.entries.iter().map(|(key, tag)| (key.as_str(), tag))
        }

        /// Noms des champs dans l'ordre.
        pub(super) fn keys(&self) -> Vec<&str> {
            self.entries.iter().map(|(key, _)| key.as_str()).collect()
        }
    }

    /// Décode un fichier NBT brut dont la racine doit être un compound nommé.
    pub(super) fn decode_root(bytes: &[u8]) -> NbtResult<NbtCompound> {
        let mut reader = Reader::new(bytes);
        let id = reader
            .read_u8()
            .map_err(|_| "fichier NBT vide ou tronqué (aucun tag racine)".to_owned())?;
        if id != TAG_COMPOUND {
            return Err(format!(
                "le tag racine NBT doit être un Compound (10), obtenu le type {id}"
            ));
        }
        let _root_name = reader.read_string()?;
        match reader.read_payload(TAG_COMPOUND, 0)? {
            NbtTag::Compound(compound) => Ok(compound),
            _ => Err("le tag racine NBT doit être un Compound (10)".to_owned()),
        }
    }

    /// Encode un compound racine en NBT brut (nom racine vide, comme Vanilla).
    pub(super) fn encode_root(root: &NbtCompound) -> NbtResult<Vec<u8>> {
        let mut out = Vec::new();
        out.push(TAG_COMPOUND);
        write_string(&mut out, "")?;
        write_compound_payload(&mut out, root, 0)?;
        Ok(out)
    }

    /// Lecture bornée d'un flux NBT en mémoire.
    struct Reader<'a> {
        data: &'a [u8],
        pos: usize,
        tags_read: usize,
    }

    impl<'a> Reader<'a> {
        fn new(data: &'a [u8]) -> Self {
            Self {
                data,
                pos: 0,
                tags_read: 0,
            }
        }

        fn remaining(&self) -> usize {
            self.data.len().saturating_sub(self.pos)
        }

        fn read_exact(&mut self, len: usize) -> NbtResult<&'a [u8]> {
            let end = self
                .pos
                .checked_add(len)
                .ok_or_else(|| "dépassement de taille NBT".to_owned())?;
            if end > self.data.len() {
                return Err(format!(
                    "données NBT tronquées : {len} octet(s) attendus à l'offset {}, {} restant(s)",
                    self.pos,
                    self.remaining()
                ));
            }
            let slice = &self.data[self.pos..end];
            self.pos = end;
            Ok(slice)
        }

        fn read_u8(&mut self) -> NbtResult<u8> {
            Ok(self.read_exact(1)?[0])
        }

        fn read_u16(&mut self) -> NbtResult<u16> {
            let bytes = self.read_exact(2)?;
            Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
        }

        fn read_i16(&mut self) -> NbtResult<i16> {
            let bytes = self.read_exact(2)?;
            Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
        }

        fn read_i32(&mut self) -> NbtResult<i32> {
            let bytes = self.read_exact(4)?;
            Ok(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        }

        fn read_i64(&mut self) -> NbtResult<i64> {
            let bytes = self.read_exact(8)?;
            Ok(i64::from_be_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]))
        }

        fn read_f32(&mut self) -> NbtResult<f32> {
            Ok(f32::from_bits(self.read_i32()? as u32))
        }

        fn read_f64(&mut self) -> NbtResult<f64> {
            Ok(f64::from_bits(self.read_i64()? as u64))
        }

        fn read_string(&mut self) -> NbtResult<String> {
            let len = self.read_u16()? as usize;
            let bytes = self.read_exact(len)?;
            decode_modified_utf8(bytes)
        }

        fn read_payload(&mut self, id: u8, depth: usize) -> NbtResult<NbtTag> {
            if depth > MAX_DEPTH {
                return Err(format!(
                    "profondeur NBT excessive (maximum {MAX_DEPTH} niveaux)"
                ));
            }
            self.tags_read += 1;
            if self.tags_read > MAX_TAGS {
                return Err(format!("trop de tags NBT (limite {MAX_TAGS})"));
            }
            match id {
                TAG_BYTE => Ok(NbtTag::Byte(self.read_u8()? as i8)),
                TAG_SHORT => Ok(NbtTag::Short(self.read_i16()?)),
                TAG_INT => Ok(NbtTag::Int(self.read_i32()?)),
                TAG_LONG => Ok(NbtTag::Long(self.read_i64()?)),
                TAG_FLOAT => Ok(NbtTag::Float(self.read_f32()?)),
                TAG_DOUBLE => Ok(NbtTag::Double(self.read_f64()?)),
                TAG_BYTE_ARRAY => {
                    let len = self.read_array_len(1, "tableau d'octets NBT")?;
                    let bytes = self.read_exact(len)?;
                    Ok(NbtTag::ByteArray(bytes.to_vec()))
                }
                TAG_STRING => Ok(NbtTag::String(self.read_string()?)),
                TAG_LIST => self.read_list(depth),
                TAG_COMPOUND => {
                    let mut compound = NbtCompound::default();
                    loop {
                        let child_type = self.read_u8().map_err(|error| {
                            format!("Compound NBT tronqué (fin de tag attendue) : {error}")
                        })?;
                        if child_type == TAG_END {
                            break;
                        }
                        if child_type > TAG_LONG_ARRAY {
                            return Err(format!(
                                "type de tag NBT inconnu {child_type} à l'offset {}",
                                self.pos.saturating_sub(1)
                            ));
                        }
                        let name = self.read_string()?;
                        let tag = self.read_payload(child_type, depth + 1)?;
                        compound.insert(name, tag);
                    }
                    Ok(NbtTag::Compound(compound))
                }
                TAG_INT_ARRAY => {
                    let len = self.read_array_len(4, "tableau d'entiers NBT")?;
                    let mut values = Vec::with_capacity(len.min(1024));
                    for _ in 0..len {
                        values.push(self.read_i32()?);
                    }
                    Ok(NbtTag::IntArray(values))
                }
                TAG_LONG_ARRAY => {
                    let len = self.read_array_len(8, "tableau de longs NBT")?;
                    let mut values = Vec::with_capacity(len.min(1024));
                    for _ in 0..len {
                        values.push(self.read_i64()?);
                    }
                    Ok(NbtTag::LongArray(values))
                }
                other => Err(format!("type de tag NBT inconnu {other}")),
            }
        }

        fn read_list(&mut self, depth: usize) -> NbtResult<NbtTag> {
            let element_type = self.read_u8()?;
            if element_type > TAG_LONG_ARRAY {
                return Err(format!(
                    "type d'élément de liste NBT inconnu {element_type}"
                ));
            }
            let count = self.read_i32()?;
            if count < 0 {
                return Err(format!("longueur de liste NBT négative ({count})"));
            }
            let count = count as usize;
            if element_type == TAG_END && count > 0 {
                return Err("liste NBT non vide avec des éléments de type End (0)".to_owned());
            }
            if count > MAX_TAGS {
                return Err(format!(
                    "liste NBT trop longue ({count} éléments, limite {MAX_TAGS})"
                ));
            }
            if count > self.remaining() {
                return Err(format!(
                    "données NBT tronquées : liste de {count} élément(s) à l'offset {}, {} octet(s) restant(s)",
                    self.pos,
                    self.remaining()
                ));
            }
            let mut items = Vec::with_capacity(count.min(1024));
            for _ in 0..count {
                items.push(self.read_payload(element_type, depth + 1)?);
            }
            Ok(NbtTag::List {
                element_type,
                items,
            })
        }

        fn read_array_len(&mut self, width: usize, label: &str) -> NbtResult<usize> {
            let count = self.read_i32()?;
            if count < 0 {
                return Err(format!("longueur négative pour {label} ({count})"));
            }
            let count = count as usize;
            let needed = count
                .checked_mul(width)
                .ok_or_else(|| format!("{label} trop grand"))?;
            if needed > self.remaining() {
                return Err(format!(
                    "données NBT tronquées : {label} nécessite {needed} octet(s) à l'offset {}, {} restant(s)",
                    self.pos,
                    self.remaining()
                ));
            }
            Ok(count)
        }
    }

    /// Écrit un payload NBT (sans identifiant ni nom).
    fn write_payload(out: &mut Vec<u8>, tag: &NbtTag, depth: usize) -> NbtResult<()> {
        if depth > MAX_DEPTH {
            return Err(format!(
                "profondeur NBT excessive à l'écriture (maximum {MAX_DEPTH} niveaux)"
            ));
        }
        match tag {
            NbtTag::Byte(value) => out.push(*value as u8),
            NbtTag::Short(value) => out.extend_from_slice(&value.to_be_bytes()),
            NbtTag::Int(value) => out.extend_from_slice(&value.to_be_bytes()),
            NbtTag::Long(value) => out.extend_from_slice(&value.to_be_bytes()),
            NbtTag::Float(value) => out.extend_from_slice(&value.to_be_bytes()),
            NbtTag::Double(value) => out.extend_from_slice(&value.to_be_bytes()),
            NbtTag::ByteArray(values) => {
                write_len(out, values.len(), "tableau d'octets NBT")?;
                out.extend_from_slice(values);
            }
            NbtTag::String(value) => write_string(out, value)?,
            NbtTag::List {
                element_type,
                items,
            } => {
                if *element_type > TAG_LONG_ARRAY {
                    return Err(format!(
                        "type d'élément de liste NBT invalide {element_type}"
                    ));
                }
                if !items.is_empty() {
                    if *element_type == TAG_END {
                        return Err(
                            "liste NBT non vide avec des éléments de type End (0)".to_owned()
                        );
                    }
                    for item in items {
                        if item.type_id() != *element_type {
                            return Err(format!(
                                "élément de liste NBT de type {} au lieu de {}",
                                item.type_id(),
                                element_type
                            ));
                        }
                    }
                }
                out.push(*element_type);
                write_len(out, items.len(), "liste NBT")?;
                for item in items {
                    write_payload(out, item, depth + 1)?;
                }
            }
            NbtTag::Compound(compound) => write_compound_payload(out, compound, depth)?,
            NbtTag::IntArray(values) => {
                write_len(out, values.len(), "tableau d'entiers NBT")?;
                for value in values {
                    out.extend_from_slice(&value.to_be_bytes());
                }
            }
            NbtTag::LongArray(values) => {
                write_len(out, values.len(), "tableau de longs NBT")?;
                for value in values {
                    out.extend_from_slice(&value.to_be_bytes());
                }
            }
        }
        Ok(())
    }

    /// Écrit les champs d'un compound puis son octet de fin `End`.
    fn write_compound_payload(
        out: &mut Vec<u8>,
        compound: &NbtCompound,
        depth: usize,
    ) -> NbtResult<()> {
        if depth > MAX_DEPTH {
            return Err(format!(
                "profondeur NBT excessive à l'écriture (maximum {MAX_DEPTH} niveaux)"
            ));
        }
        for (name, tag) in compound.iter() {
            out.push(tag.type_id());
            write_string(out, name)?;
            write_payload(out, tag, depth + 1)?;
        }
        out.push(TAG_END);
        Ok(())
    }

    /// Écrit une chaîne NBT au format UTF-8 modifié Java, préfixée de sa
    /// longueur en octets sur 2 octets big-endian.
    fn write_string(out: &mut Vec<u8>, value: &str) -> NbtResult<()> {
        let encoded = encode_modified_utf8(value)?;
        out.extend_from_slice(&(encoded.len() as u16).to_be_bytes());
        out.extend_from_slice(&encoded);
        Ok(())
    }

    /// Écrit une longueur de liste/tableau sur 4 octets big-endian.
    fn write_len(out: &mut Vec<u8>, len: usize, label: &str) -> NbtResult<()> {
        let len = i32::try_from(len).map_err(|_| format!("{label} trop long ({len} éléments)"))?;
        out.extend_from_slice(&len.to_be_bytes());
        Ok(())
    }

    /// Encode une chaîne en UTF-8 modifié Java (`DataOutput.writeUTF`) :
    /// NUL sur deux octets, caractères supplémentaires en paire de surrogates
    /// UTF-16 encodés sur trois octets chacun.
    pub(super) fn encode_modified_utf8(text: &str) -> NbtResult<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len());
        for character in text.chars() {
            let code = character as u32;
            if code == 0 {
                out.push(0xC0);
                out.push(0x80);
            } else if code <= 0x7F {
                out.push(code as u8);
            } else if code <= 0x7FF {
                out.push(0xC0 | ((code >> 6) as u8));
                out.push(0x80 | ((code & 0x3F) as u8));
            } else if code <= 0xFFFF {
                out.push(0xE0 | ((code >> 12) as u8));
                out.push(0x80 | (((code >> 6) & 0x3F) as u8));
                out.push(0x80 | ((code & 0x3F) as u8));
            } else {
                let mut units = [0u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    let unit = *unit as u32;
                    out.push(0xE0 | ((unit >> 12) as u8));
                    out.push(0x80 | (((unit >> 6) & 0x3F) as u8));
                    out.push(0x80 | ((unit & 0x3F) as u8));
                }
            }
            if out.len() > u16::MAX as usize {
                return Err(format!(
                    "chaîne NBT trop longue (plus de {} octets en UTF-8 modifié)",
                    u16::MAX
                ));
            }
        }
        Ok(out)
    }

    /// Décode une chaîne UTF-8 modifié Java en `String` Rust.
    pub(super) fn decode_modified_utf8(bytes: &[u8]) -> NbtResult<String> {
        let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
        let mut index = 0usize;
        while index < bytes.len() {
            let first = bytes[index];
            if first & 0x80 == 0 {
                units.push(u16::from(first));
                index += 1;
            } else if first & 0xE0 == 0xC0 {
                if index + 1 >= bytes.len() {
                    return Err(format!("séquence UTF-8 modifié tronquée à l'octet {index}"));
                }
                let second = bytes[index + 1];
                if second & 0xC0 != 0x80 {
                    return Err(format!(
                        "octet de continuation invalide à l'octet {}",
                        index + 1
                    ));
                }
                let code = ((u16::from(first & 0x1F)) << 6) | u16::from(second & 0x3F);
                units.push(code);
                index += 2;
            } else if first & 0xF0 == 0xE0 {
                if index + 2 >= bytes.len() {
                    return Err(format!("séquence UTF-8 modifié tronquée à l'octet {index}"));
                }
                let second = bytes[index + 1];
                let third = bytes[index + 2];
                if (second & 0xC0 != 0x80) || (third & 0xC0 != 0x80) {
                    return Err(format!(
                        "octet de continuation invalide à l'octet {}",
                        index + 1
                    ));
                }
                let code = ((u16::from(first & 0x0F)) << 12)
                    | ((u16::from(second & 0x3F)) << 6)
                    | u16::from(third & 0x3F);
                units.push(code);
                index += 3;
            } else {
                return Err(format!(
                    "octet 0x{first:02X} invalide dans une chaîne NBT UTF-8 modifiée (octet {index})"
                ));
            }
        }
        let mut out = String::with_capacity(units.len());
        for decoded in char::decode_utf16(units) {
            match decoded {
                Ok(character) => out.push(character),
                Err(_) => {
                    return Err("surrogate UTF-16 isolé dans une chaîne NBT".to_owned());
                }
            }
        }
        Ok(out)
    }
}

use nbt::{NbtCompound, NbtTag};

#[cfg(test)]
mod tests {
    use super::nbt;
    use super::*;

    /// Échantillon NBT brut au format Vanilla (non gzip) contenant un tag
    /// racine inconnu, un serveur visible avec icône et champs inconnus, et un
    /// serveur masqué avec une liste inconnue.
    const FIXTURE_VANILLA: &[u8] = &[
        0x0a, 0x00, 0x00, 0x03, 0x00, 0x09, 0x65, 0x78, 0x74, 0x72, 0x61, 0x52, 0x6f, 0x6f, 0x74,
        0x00, 0x00, 0x04, 0xd2, 0x09, 0x00, 0x07, 0x73, 0x65, 0x72, 0x76, 0x65, 0x72, 0x73, 0x0a,
        0x00, 0x00, 0x00, 0x02, 0x01, 0x00, 0x06, 0x68, 0x69, 0x64, 0x64, 0x65, 0x6e, 0x00, 0x01,
        0x00, 0x0e, 0x61, 0x63, 0x63, 0x65, 0x70, 0x74, 0x54, 0x65, 0x78, 0x74, 0x75, 0x72, 0x65,
        0x73, 0x01, 0x08, 0x00, 0x04, 0x69, 0x63, 0x6f, 0x6e, 0x00, 0x0c, 0x69, 0x56, 0x42, 0x4f,
        0x52, 0x77, 0x30, 0x4b, 0x47, 0x67, 0x6f, 0x3d, 0x08, 0x00, 0x02, 0x69, 0x70, 0x00, 0x0e,
        0x6a, 0x65, 0x75, 0x2e, 0x65, 0x78, 0x65, 0x6d, 0x70, 0x6c, 0x65, 0x2e, 0x66, 0x72, 0x08,
        0x00, 0x04, 0x6e, 0x61, 0x6d, 0x65, 0x00, 0x11, 0x53, 0x65, 0x72, 0x76, 0x65, 0x75, 0x72,
        0x20, 0x70, 0x72, 0x69, 0x6e, 0x63, 0x69, 0x70, 0x61, 0x6c, 0x01, 0x00, 0x13, 0x70, 0x72,
        0x65, 0x76, 0x65, 0x6e, 0x74, 0x73, 0x43, 0x68, 0x61, 0x74, 0x52, 0x65, 0x70, 0x6f, 0x72,
        0x74, 0x73, 0x01, 0x0a, 0x00, 0x0e, 0x63, 0x75, 0x73, 0x74, 0x6f, 0x6d, 0x43, 0x6f, 0x6d,
        0x70, 0x6f, 0x75, 0x6e, 0x64, 0x03, 0x00, 0x01, 0x6e, 0x00, 0x00, 0x00, 0x07, 0x06, 0x00,
        0x05, 0x72, 0x61, 0x74, 0x69, 0x6f, 0x3f, 0xe0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x01, 0x00, 0x06, 0x68, 0x69, 0x64, 0x64, 0x65, 0x6e, 0x01, 0x08, 0x00, 0x04, 0x6e,
        0x61, 0x6d, 0x65, 0x00, 0x05, 0x43, 0x61, 0x63, 0x68, 0x65, 0x08, 0x00, 0x02, 0x69, 0x70,
        0x00, 0x16, 0x63, 0x61, 0x63, 0x68, 0x65, 0x2e, 0x65, 0x78, 0x65, 0x6d, 0x70, 0x6c, 0x65,
        0x2e, 0x66, 0x72, 0x3a, 0x32, 0x35, 0x35, 0x36, 0x35, 0x01, 0x00, 0x0e, 0x61, 0x63, 0x63,
        0x65, 0x70, 0x74, 0x54, 0x65, 0x78, 0x74, 0x75, 0x72, 0x65, 0x73, 0x00, 0x09, 0x00, 0x0b,
        0x75, 0x6e, 0x6b, 0x6e, 0x6f, 0x77, 0x6e, 0x4c, 0x69, 0x73, 0x74, 0x08, 0x00, 0x00, 0x00,
        0x02, 0x00, 0x01, 0x61, 0x00, 0x01, 0x62, 0x00, 0x00,
    ];

    fn tag<'a>(compound: &'a NbtCompound, key: &str) -> Option<&'a NbtTag> {
        compound
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }

    fn raw_nbt(path: &Path) -> NbtCompound {
        let bytes = fs::read(path).unwrap();
        nbt::decode_root(&bytes).unwrap()
    }

    fn raw_entries(root: &NbtCompound) -> Vec<&NbtCompound> {
        match tag(root, "servers") {
            Some(NbtTag::List {
                element_type,
                items,
            }) => {
                assert_eq!(*element_type, nbt::TAG_COMPOUND);
                items
                    .iter()
                    .map(|item| match item {
                        NbtTag::Compound(compound) => compound,
                        other => panic!("entrée de la liste non compound : {other:?}"),
                    })
                    .collect()
            }
            other => panic!("champ « servers » absent ou invalide : {other:?}"),
        }
    }

    fn noms_dossier(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn fichier_absent_renvoie_liste_vide() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("minecraft/servers.dat");
        let list = read_servers(&path).unwrap();
        assert!(list.is_empty());
        assert_eq!(list.len(), 0);
        assert_eq!(list.hidden_len(), 0);
        assert!(list.root_extra_keys().is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn lecture_echantillon_format_vanille() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.dat");
        fs::write(&path, FIXTURE_VANILLA).unwrap();

        let list = read_servers(&path).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list.hidden_len(), 1);
        assert_eq!(list.root_extra_keys(), vec!["extraRoot"]);

        let visible = list.get(0).unwrap();
        assert_eq!(visible.name, "Serveur principal");
        assert_eq!(visible.ip, "jeu.exemple.fr");
        assert_eq!(visible.icon.as_deref(), Some("iVBORw0KGgo="));
        assert_eq!(visible.accept_textures, Some(true));
        assert!(!visible.hidden);
        assert_eq!(
            visible.extra_keys(),
            vec!["preventsChatReports", "customCompound"]
        );

        let hidden = &list.hidden_servers()[0];
        assert_eq!(hidden.name, "Cache");
        assert_eq!(hidden.ip, "cache.exemple.fr:25565");
        assert_eq!(hidden.icon, None);
        assert_eq!(hidden.accept_textures, Some(false));
        assert!(hidden.hidden);
        assert_eq!(hidden.extra_keys(), vec!["unknownList"]);
    }

    #[test]
    fn aller_retour_preserve_champs_inconnus_et_modifications() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.dat");
        let cible = dir.path().join("minecraft/servers.dat");
        fs::write(&source, FIXTURE_VANILLA).unwrap();

        let mut list = read_servers(&source).unwrap();
        assert!(list.rename(0, "Renommé"));
        assert!(list.set_ip(0, "nouveau.exemple.fr"));
        assert!(list.set_icon(0, Some("aWNvbg==")));
        let source_root = raw_nbt(&source);

        write_servers(&cible, &list).unwrap();
        let written = fs::read(&cible).unwrap();
        // NBT brut non compressé : tag Compound (0x0a), jamais gzip (0x1f 0x8b).
        assert_eq!(written[0], 0x0a);
        assert_ne!(&written[..2], &[0x1f, 0x8b]);

        let root = raw_nbt(&cible);
        // Tag racine inconnu conservé avec son type exact.
        assert_eq!(tag(&root, "extraRoot"), Some(&NbtTag::Int(1234)));
        assert_eq!(tag(&root, "extraRoot"), tag(&source_root, "extraRoot"));
        let entries = raw_entries(&root);
        assert_eq!(entries.len(), 2);

        let premier = entries[0];
        assert_eq!(
            tag(premier, "name"),
            Some(&NbtTag::String("Renommé".to_owned()))
        );
        assert_eq!(
            tag(premier, "ip"),
            Some(&NbtTag::String("nouveau.exemple.fr".to_owned()))
        );
        assert_eq!(
            tag(premier, "icon"),
            Some(&NbtTag::String("aWNvbg==".to_owned()))
        );
        assert_eq!(tag(premier, "acceptTextures"), Some(&NbtTag::Byte(1)));
        assert_eq!(tag(premier, "hidden"), Some(&NbtTag::Byte(0)));
        // Champs inconnus de l'entrée conservés à l'identique.
        assert_eq!(tag(premier, "preventsChatReports"), Some(&NbtTag::Byte(1)));
        match tag(premier, "customCompound") {
            Some(NbtTag::Compound(compound)) => {
                assert_eq!(tag(compound, "n"), Some(&NbtTag::Int(7)));
                assert_eq!(tag(compound, "ratio"), Some(&NbtTag::Double(0.5)));
            }
            other => panic!("customCompound perdu ou altéré : {other:?}"),
        }

        let second = entries[1];
        assert_eq!(
            tag(second, "name"),
            Some(&NbtTag::String("Cache".to_owned()))
        );
        assert_eq!(
            tag(second, "ip"),
            Some(&NbtTag::String("cache.exemple.fr:25565".to_owned()))
        );
        assert_eq!(tag(second, "icon"), None);
        assert_eq!(tag(second, "acceptTextures"), Some(&NbtTag::Byte(0)));
        assert_eq!(tag(second, "hidden"), Some(&NbtTag::Byte(1)));
        assert_eq!(
            tag(second, "unknownList"),
            Some(&NbtTag::List {
                element_type: nbt::TAG_STRING,
                items: vec![
                    NbtTag::String("a".to_owned()),
                    NbtTag::String("b".to_owned())
                ],
            })
        );

        // Relecture fonctionnelle : les champs connus et inconnus survivent.
        let reloaded = read_servers(&cible).unwrap();
        assert_eq!(reloaded.get(0).unwrap().name, "Renommé");
        assert_eq!(reloaded.get(0).unwrap().icon.as_deref(), Some("aWNvbg=="));
        assert_eq!(reloaded.get(0).unwrap().extra_keys().len(), 2);
        assert_eq!(
            reloaded.hidden_servers()[0].extra_keys(),
            vec!["unknownList"]
        );
        assert_eq!(reloaded.root_extra_keys(), vec!["extraRoot"]);
    }

    #[test]
    fn aller_retour_tous_les_types_nbt_et_utf8_modifie() {
        let mut root_extra = NbtCompound::default();
        root_extra.insert("octet", NbtTag::Byte(-5));
        root_extra.insert("court", NbtTag::Short(-1234));
        root_extra.insert("entier", NbtTag::Int(0x1234_5678));
        root_extra.insert("long", NbtTag::Long(-9_000_000_000));
        root_extra.insert("flottant", NbtTag::Float(1.25));
        root_extra.insert("double", NbtTag::Double(-3.5));
        root_extra.insert("octets", NbtTag::ByteArray(vec![0, 1, 255]));
        root_extra.insert("texte", NbtTag::String("azé😀\0fin".to_owned()));
        root_extra.insert(
            "liste_entiers",
            NbtTag::List {
                element_type: nbt::TAG_INT,
                items: vec![NbtTag::Int(1), NbtTag::Int(2)],
            },
        );
        root_extra.insert(
            "liste_vide",
            NbtTag::List {
                element_type: nbt::TAG_STRING,
                items: Vec::new(),
            },
        );
        let mut nested = NbtCompound::default();
        nested.insert("drapeau", NbtTag::Byte(1));
        root_extra.insert("imbrique", NbtTag::Compound(nested));
        root_extra.insert("tableau_entiers", NbtTag::IntArray(vec![-1, 2, 3]));
        root_extra.insert("tableau_longs", NbtTag::LongArray(vec![i64::MIN, 7]));

        let mut entry_extra = NbtCompound::default();
        entry_extra.insert("nom_inconnu", NbtTag::String("valeur 😀".to_owned()));
        entry_extra.insert("short_inconnu", NbtTag::Short(42));
        entry_extra.insert("octets_inconnus", NbtTag::ByteArray(vec![9, 8, 7]));
        entry_extra.insert(
            "liste_compounds",
            NbtTag::List {
                element_type: nbt::TAG_COMPOUND,
                items: vec![{
                    let mut item = NbtCompound::default();
                    item.insert("x", NbtTag::Int(1));
                    NbtTag::Compound(item)
                }],
            },
        );

        let mut list = ServerList::new();
        list.extra = root_extra;
        let mut entry = ServerEntry::new("Types", "types.exemple.fr");
        entry.icon = Some("AAAA".to_owned());
        entry.accept_textures = Some(false);
        entry.extra = entry_extra;
        list.add(entry);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.dat");
        write_servers(&path, &list).unwrap();
        let loaded = read_servers(&path).unwrap();

        assert_eq!(loaded.extra, list.extra);
        assert_eq!(loaded.get(0).unwrap().extra, list.get(0).unwrap().extra);
        assert_eq!(loaded.get(0).unwrap().icon.as_deref(), Some("AAAA"));
        assert_eq!(loaded.get(0).unwrap().accept_textures, Some(false));
        assert_eq!(
            tag(&loaded.extra, "texte"),
            Some(&NbtTag::String("azé😀\0fin".to_owned()))
        );
        assert_eq!(
            tag(&loaded.extra, "octets"),
            Some(&NbtTag::ByteArray(vec![0, 1, 255]))
        );
        assert_eq!(
            tag(&loaded.extra, "tableau_entiers"),
            Some(&NbtTag::IntArray(vec![-1, 2, 3]))
        );
        assert_eq!(
            tag(&loaded.extra, "tableau_longs"),
            Some(&NbtTag::LongArray(vec![i64::MIN, 7]))
        );
        assert_eq!(
            tag(&loaded.extra, "liste_vide"),
            Some(&NbtTag::List {
                element_type: nbt::TAG_STRING,
                items: Vec::new(),
            })
        );
    }

    #[test]
    fn utf8_modifie_compatible_java() {
        // Écriture Java de "a\0😀" en UTF-8 modifié (surrogates sur 3 octets).
        let encode = nbt::encode_modified_utf8("a\0😀").unwrap();
        assert_eq!(
            encode,
            vec![0x61, 0xC0, 0x80, 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80]
        );
        assert_eq!(nbt::decode_modified_utf8(&encode).unwrap(), "a\0😀");
        // Surrogate isolé refusé proprement.
        assert!(nbt::decode_modified_utf8(&[0xED, 0xA0, 0xBD]).is_err());
        // Chaîne dépassant la limite NBT de 65535 octets refusée.
        let trop_long = "a".repeat(u16::MAX as usize + 1);
        assert!(nbt::encode_modified_utf8(&trop_long).is_err());
    }

    #[test]
    fn fichier_vide_ecrit_format_vanille() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.dat");
        write_servers(&path, &ServerList::new()).unwrap();
        let bytes = fs::read(&path).unwrap();
        // Byte pour byte le fichier vide produit par Vanilla/Prism :
        // Compound racine (0x0a) au nom vide, champ « servers » = ListTag
        // vide (type End 0, taille 0), fin du compound racine (0).
        let attendu: Vec<u8> = vec![
            0x0a, 0x00, 0x00, 0x09, 0x00, 0x07, b's', b'e', b'r', b'v', b'e', b'r', b's', 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        assert_eq!(bytes, attendu);
        let loaded = read_servers(&path).unwrap();
        assert!(loaded.is_empty());
        assert_eq!(loaded.hidden_len(), 0);
    }

    #[test]
    fn champs_optionnels_ecrits_et_ordre_preserve() {
        let mut list = ServerList::new();
        let mut a = ServerEntry::new("A", "a.example");
        a.icon = Some("aWNvbg==".to_owned());
        a.accept_textures = Some(true);
        let mut b = ServerEntry::new("B", "b.example");
        b.accept_textures = Some(false);
        let c = ServerEntry::new("C", "c.example");
        assert_eq!(list.add(a), 0);
        assert_eq!(list.add(b), 1);
        assert_eq!(list.add(c), 2);
        assert!(list.move_up(2));
        assert_eq!(
            list.servers()
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            vec!["A", "C", "B"]
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.dat");
        write_servers(&path, &list).unwrap();
        let loaded = read_servers(&path).unwrap();
        assert_eq!(loaded.servers(), list.servers());
        assert_eq!(loaded.get(0).unwrap().icon.as_deref(), Some("aWNvbg=="));
        assert_eq!(loaded.get(0).unwrap().accept_textures, Some(true));
        assert_eq!(loaded.get(1).unwrap().icon, None);
        assert_eq!(loaded.get(1).unwrap().accept_textures, None);
        assert_eq!(loaded.get(2).unwrap().accept_textures, Some(false));

        let root = raw_nbt(&path);
        let entries = raw_entries(&root);
        assert_eq!(entries.len(), 3);
        assert_eq!(tag(entries[0], "acceptTextures"), Some(&NbtTag::Byte(1)));
        assert_eq!(tag(entries[1], "acceptTextures"), None);
        assert_eq!(tag(entries[2], "acceptTextures"), Some(&NbtTag::Byte(0)));
        for entry in entries {
            assert_eq!(tag(entry, "hidden"), Some(&NbtTag::Byte(0)));
        }
    }

    #[test]
    fn manipulation_liste_et_ordre() {
        let mut list = ServerList::new();
        assert!(list.is_empty());
        assert_eq!(list.len(), 0);
        assert_eq!(list.add(ServerEntry::new("Alpha", "alpha.example")), 0);
        let mut beta = ServerEntry::new("Beta", "beta.example");
        beta.icon = Some("QkJC".to_owned());
        beta.accept_textures = Some(false);
        beta.hidden = true;
        assert_eq!(list.add(beta), 1);
        assert!(!list.get(1).unwrap().hidden);
        assert_eq!(list.add(ServerEntry::new("Gamma", "gamma.example")), 2);
        list.server_mut(2).unwrap().accept_textures = Some(true);

        assert!(list.rename(1, "Beta modifié"));
        assert!(list.set_ip(1, "beta2.example"));
        assert!(list.set_icon(1, Some("QkJCQg==")));
        assert!(list.set_accept_textures(1, None));
        assert!(!list.rename(9, "Absent"));
        assert!(!list.set_ip(9, "absent.example"));
        assert!(!list.set_icon(9, Some("x")));
        assert!(!list.set_accept_textures(9, Some(true)));
        assert!(list.server_mut(9).is_none());

        assert!(list.move_up(2));
        assert_eq!(
            list.servers()
                .iter()
                .map(|server| server.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Alpha", "Gamma", "Beta modifié"]
        );
        assert!(!list.move_up(0));
        assert!(list.move_down(0));
        assert!(!list.move_down(2));
        assert!(!list.move_down(usize::MAX));
        assert!(list.swap(0, 2));
        assert!(!list.swap(0, 3));
        assert!(!list.swap(3, 0));

        assert_eq!(list.get_by_ip("alpha.example").unwrap().name, "Alpha");
        assert!(list.get_by_ip("beta.example").is_none());
        assert!(list.get(99).is_none());

        let mut remplacement = ServerEntry::new("Delta", "delta.example");
        remplacement.hidden = true;
        let ancien = list.replace(1, remplacement).unwrap();
        assert_eq!(ancien.name, "Alpha");
        assert!(!list.get(1).unwrap().hidden);
        assert!(list
            .replace(99, ServerEntry::new("X", "x.example"))
            .is_none());

        let supprime = list.remove(0).unwrap();
        assert_eq!(supprime.name, "Beta modifié");
        assert_eq!(supprime.icon.as_deref(), Some("QkJCQg=="));
        assert!(list.remove(99).is_none());
        let par_ip = list.remove_by_ip("delta.example").unwrap();
        assert_eq!(par_ip.name, "Delta");
        assert!(list.remove_by_ip("absent.example").is_none());
        assert!(list.get_by_ip("delta.example").is_none());
        assert_eq!(list.len(), 1);
        assert_eq!(list.get(0).unwrap().name, "Gamma");
        assert_eq!(list.get(0).unwrap().accept_textures, Some(true));
    }

    #[test]
    fn serveurs_masques_et_limite_vanille() {
        let mut list = ServerList::new();
        assert_eq!(list.add(ServerEntry::new("Visible", "visible.example")), 0);
        for index in 0..17 {
            let mut entry =
                ServerEntry::new(format!("Masqué {index}"), format!("h{index}.example"));
            entry.hidden = false;
            list.add_hidden(entry);
        }
        assert_eq!(MAX_HIDDEN_SERVERS, 16);
        assert_eq!(list.hidden_len(), MAX_HIDDEN_SERVERS);
        assert_eq!(list.hidden_servers()[0].name, "Masqué 16");
        assert!(list.hidden_servers().iter().all(|server| server.hidden));
        assert!(list
            .hidden_servers()
            .iter()
            .all(|server| server.name != "Masqué 0"));
        assert_eq!(list.hidden_servers().last().unwrap().name, "Masqué 1");
        assert_eq!(list.len(), 1);

        let index = list.unhide("h16.example").unwrap();
        assert_eq!(index, 1);
        assert_eq!(list.hidden_len(), 15);
        assert_eq!(list.get(1).unwrap().name, "Masqué 16");
        assert!(!list.get(1).unwrap().hidden);
        assert!(list.unhide("inexistant.example").is_none());

        let mut list_masque = list.clone();
        assert_eq!(list_masque.hidden_server_mut(0).unwrap().name, "Masqué 15");
        list_masque.hidden_server_mut(0).unwrap().name = "Renommé caché".to_owned();
        assert_eq!(list_masque.hidden_servers()[0].name, "Renommé caché");
        let retire = list_masque.remove_hidden(0).unwrap();
        assert_eq!(retire.name, "Renommé caché");
        assert!(retire.hidden);
        assert_eq!(list_masque.hidden_len(), 14);
        assert!(list_masque.remove_hidden(999).is_none());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.dat");
        write_servers(&path, &list).unwrap();
        let reloaded = read_servers(&path).unwrap();
        assert_eq!(reloaded.len(), 2);
        assert_eq!(reloaded.hidden_len(), 15);
        assert_eq!(reloaded.get(0).unwrap().name, "Visible");
        assert_eq!(reloaded.get(1).unwrap().name, "Masqué 16");
        assert!(!reloaded.get(1).unwrap().hidden);
        assert_eq!(reloaded.hidden_servers()[0].name, "Masqué 15");
        assert!(reloaded.hidden_servers().iter().all(|server| server.hidden));

        // Les serveurs masqués sont bien écrits après les visibles.
        let raw = raw_nbt(&path);
        let entries = raw_entries(&raw);
        assert_eq!(entries.len(), 17);
        assert_eq!(tag(entries[0], "hidden"), Some(&NbtTag::Byte(0)));
        assert_eq!(tag(entries[1], "hidden"), Some(&NbtTag::Byte(0)));
        for entry in &entries[2..] {
            assert_eq!(tag(entry, "hidden"), Some(&NbtTag::Byte(1)));
        }
    }

    #[test]
    fn fichier_corrompu_ou_tronque_renvoie_une_erreur() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.dat");

        // Fichier vide.
        fs::write(&path, b"").unwrap();
        assert!(read_servers(&path).is_err());

        // Tag racine non compound (chaîne).
        fs::write(&path, [0x08, 0x00, 0x00, 0x00, 0x01, b'a']).unwrap();
        assert!(read_servers(&path).is_err());

        // Identifiant de tag inconnu.
        fs::write(&path, [0x63, 0x00, 0x00, 0x00, 0x00]).unwrap();
        assert!(read_servers(&path).is_err());

        // Troncature à chaque position de l'échantillon.
        for cut in 0..FIXTURE_VANILLA.len() {
            fs::write(&path, &FIXTURE_VANILLA[..cut]).unwrap();
            assert!(
                read_servers(&path).is_err(),
                "troncature à {cut} octet(s) non détectée"
            );
        }

        // Liste « servers » annonçant 2 milliards d'entrées sans données.
        let mut geante = Vec::new();
        geante.extend_from_slice(&[0x0a, 0x00, 0x00, 0x09, 0x00, 0x07]);
        geante.extend_from_slice(b"servers");
        geante.extend_from_slice(&[0x0a, 0x7f, 0xff, 0xff, 0xff]);
        fs::write(&path, &geante).unwrap();
        assert!(read_servers(&path).is_err());

        // Champ « servers » d'un autre type qu'une liste.
        let mauvais_type: &[u8] = &[
            0x0a, 0x00, 0x00, 0x03, 0x00, 0x07, b's', b'e', b'r', b'v', b'e', b'r', b's', 0x00,
            0x00, 0x00, 0x01, 0x00,
        ];
        fs::write(&path, mauvais_type).unwrap();
        assert!(read_servers(&path).is_err());

        // Liste « servers » d'éléments Int au lieu de Compound.
        let mauvais_element: &[u8] = &[
            0x0a, 0x00, 0x00, 0x09, 0x00, 0x07, b's', b'e', b'r', b'v', b'e', b'r', b's', 0x03,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
        ];
        fs::write(&path, mauvais_element).unwrap();
        assert!(read_servers(&path).is_err());

        // Chaîne UTF-8 modifiée invalide dans un nom de serveur.
        let chaine_invalide: Vec<u8> = vec![
            0x0a, 0x00, 0x00, 0x09, 0x00, 0x07, b's', b'e', b'r', b'v', b'e', b'r', b's', 0x0a,
            0x00, 0x00, 0x00, 0x01, 0x08, 0x00, 0x04, b'n', b'a', b'm', b'e', 0x00, 0x01, 0xff,
            0x00, 0x00, 0x00,
        ];
        fs::write(&path, &chaine_invalide).unwrap();
        assert!(read_servers(&path).is_err());

        // Les erreurs restent des messages non vides.
        let error = read_servers(&path).unwrap_err().to_string();
        assert!(!error.is_empty());
    }

    #[test]
    fn profondeur_et_taille_bornees_sans_panique() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers.dat");

        // 520 compounds imbriqués : dépasse la limite Vanilla de 512 niveaux.
        let mut profond = vec![0x0a, 0x00, 0x00];
        for _ in 0..520 {
            profond.extend_from_slice(&[0x0a, 0x00, 0x01, b'a']);
        }
        profond.extend(std::iter::repeat(0u8).take(521));
        fs::write(&path, &profond).unwrap();
        let error = read_servers(&path).unwrap_err().to_string();
        assert!(error.contains("profondeur"), "message inattendu : {error}");

        // Encodage : chaîne trop longue refusée avant toute écriture disque.
        let mut liste = ServerList::new();
        liste.add(ServerEntry::new("x".repeat(70_000), "serveur.example"));
        let cible = dir.path().join("trop_long.dat");
        assert!(write_servers(&cible, &liste).is_err());
        assert!(!cible.exists());
        assert!(!dir.path().join("trop_long.dat_old").exists());

        // Encodage : imbrication trop profonde refusée.
        let mut tag_profond = NbtTag::Int(1);
        for _ in 0..600 {
            let mut compound = NbtCompound::default();
            compound.insert("a", tag_profond);
            tag_profond = NbtTag::Compound(compound);
        }
        let mut racine = NbtCompound::default();
        racine.insert("profond", tag_profond);
        assert!(nbt::encode_root(&racine).is_err());
    }

    #[test]
    fn ecriture_atomique_et_sauvegarde_old() {
        let dir = tempfile::tempdir().unwrap();
        let minecraft = dir.path().join("minecraft");
        let path = minecraft.join("servers.dat");
        let old_path = minecraft.join("servers.dat_old");

        // Première écriture : crée le dossier parent, aucune sauvegarde _old.
        let mut list = ServerList::new();
        list.add(ServerEntry::new("Premier", "premier.example"));
        write_servers(&path, &list).unwrap();
        assert!(path.exists());
        assert!(!old_path.exists());
        let premier_contenu = fs::read(&path).unwrap();
        assert_eq!(noms_dossier(&minecraft), vec!["servers.dat"]);

        // Deuxième écriture : l'ancien contenu passe dans servers.dat_old.
        assert!(list.rename(0, "Deuxième"));
        write_servers(&path, &list).unwrap();
        assert_eq!(fs::read(&old_path).unwrap(), premier_contenu);
        let deuxieme_contenu = fs::read(&path).unwrap();
        assert_ne!(deuxieme_contenu, premier_contenu);
        assert_eq!(
            read_servers(&path).unwrap().get(0).unwrap().name,
            "Deuxième"
        );
        assert_eq!(
            read_servers(&old_path).unwrap().get(0).unwrap().name,
            "Premier"
        );
        assert_eq!(
            noms_dossier(&minecraft),
            vec!["servers.dat", "servers.dat_old"]
        );

        // Troisième écriture : _old contient la version précédente.
        list.add(ServerEntry::new("Troisième", "troisieme.example"));
        write_servers(&path, &list).unwrap();
        assert_eq!(fs::read(&old_path).unwrap(), deuxieme_contenu);
        assert_eq!(read_servers(&path).unwrap().len(), 2);
        assert_eq!(
            noms_dossier(&minecraft),
            vec!["servers.dat", "servers.dat_old"]
        );

        // Échec après création du temporaire (servers.dat_old est un dossier) :
        // erreur, temporaire nettoyé et fichier cible intact.
        fs::remove_file(&old_path).unwrap();
        fs::create_dir(&old_path).unwrap();
        assert!(write_servers(&path, &list).is_err());
        assert_eq!(
            noms_dossier(&minecraft),
            vec!["servers.dat", "servers.dat_old"]
        );
        assert_eq!(read_servers(&path).unwrap().len(), 2);

        // Cible qui est un dossier : erreur claire, aucun temporaire résiduel.
        let dossier_cible = dir.path().join("dossier_cible");
        fs::create_dir(&dossier_cible).unwrap();
        let error = write_servers(&dossier_cible, &list).unwrap_err();
        assert!(error.to_string().contains("dossier"));
        assert!(dossier_cible.is_dir());
        assert_eq!(noms_dossier(dir.path()), vec!["dossier_cible", "minecraft"]);
    }

    #[test]
    fn serde_json_des_entrees_sans_extras() {
        let mut list = ServerList::new();
        let mut entry = ServerEntry::new("JSON", "json.example");
        entry.icon = Some("AAAA".to_owned());
        entry.accept_textures = Some(true);
        list.add(entry);
        let json = serde_json::to_string(&list).unwrap();
        let decoded: ServerList = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, list);
    }
}
