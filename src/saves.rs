// saves.rs - Sauvegardes de mondes (dossier ./saves).
//
// Chaque monde est un sous-dossier de `./saves` contenant un `level.json` —
// format simplifié s'inspirant de `level.dat`/`LevelSettings` + `WorldOptions` :
//   nom, graine, mode de jeu, dernière partie (historique), puis les réglages
//   de CreateWorld persistés depuis l'audit :
//   `difficulty` (Difficulty.values(), défaut 2 = Normal), `allow_cheats`
//   (`LevelSettings.allowCommands`), `generate_structures` / `bonus_chest`
//   (`WorldOptions`), `world_type` (index du tag NORMAL des world presets),
//   `game_rules` (`GameRules` de `level.dat`), `data_packs` (`DataPackConfig`),
//   `experiments` (`FeatureFlags`), `flat_settings`
//   (`FlatLevelGeneratorSettings` : `structure_overrides`/`layers`/`lakes`/
//   `features`/`biome`, appliqué à la génération superflat native) et
//   `single_biome` (biome fixe du preset `single_biome_surface`, branché sur
//   `FixedBiomeSource`) et `initialized` (`PrimaryLevelData.isInitialized`,
//   défaut vrai : c'est lui qui déclenche la pose unique du coffre bonus à la
//   première ouverture d'un monde neuf). Tous ont des `serde(default)` aux
//   défauts Vanilla : les anciens `level.json` restent lisibles.
//
// Modifications de blocs :
//   - format 2 (`states.json`) : `{"format": 2, "blocks": [[x, y, z, state_id], …]}`
//     où `state_id` est un ID d'état global Prismarine (`world::block`) ;
//   - format 1 (legacy, `blocks.json`) : tableau `[[x, y, z, block_id], …]`.
//     Au chargement, s'il n'y a pas de `states.json`, les ids de blocs sont
//     convertis en états par défaut → aucune sauvegarde existante n'est cassée.
//
// Joueur et progression natifs (`player.json` + `progress.json`, format 1) :
//   · `player.json` (racine du monde, monde natif uniquement) — équivalent de
//     `playerdata/<uuid>.dat` : `dimension` (clé `minecraft:overworld` /
//     `minecraft:the_nether` / `minecraft:the_end`), `position` moteur
//     optionnelle `{x,y,z}`, `yaw`/`pitch`, santé (`SavedPlayerHealth` : PV,
//     absorption + amplificateur d'effet, invulnérabilité, feu, cooldowns,
//     air/gel), faim (`SavedFood` : `food_level`, `saturation`, `exhaustion`,
//     `tick_timer`, `last_food_level`), expérience (`SavedExperience` :
//     `level`, `progress` = XpP, `total` = XpTotal, `xp_seed` optionnel),
//     effets de statut (`effects_nbt` : NBT hexadécimal de
//     `ActiveEffects::to_nbt`, donc `HiddenEffect` chaîné et `FactorData`),
//     inventaire (`SavedInventory` : 41 slots `SavedVehicleStack` avec
//     `SavedItemMeta` — durabilité, enchantements, nom, trim, NBT complet —
//     `selected_slot`, et `cursor` = pile du curseur d'une fenêtre ouverte).
//     Le mode de jeu n'est pas dupliqué : il reste dans `level.json`
//     (`WorldSave.game_mode`), déjà réécrit par `App::save_world`.
//   · `progress.json` (racine du monde, monde natif uniquement) :
//     `SavedAdvancement` (id, done, critères horodatés),
//     `SavedStatistics` (tous les compteurs `statistics::Statistics`, champs
//     transitoires de session exclus), `SavedRecipeBook` (recettes connues
//     `SavedRecipeRef` type/index/source + ouverture/onglet/page/filtre des
//     6 types, recherche, focalisation, amorçage).
//   Tous les structs sont `#[serde(default)]` (anciens fichiers / champs
//   absents → défauts Vanilla). Les clés inconnues de premier niveau d'un
//   fichier existant sont fusionnées à la réécriture (`merge_unknown_fields`,
//   y compris par advancement identifié par `id`) : un fichier d'une version
//   future n'est pas amputé. Les mondes Java n'ont jamais ces sidecars
//   (import/export Anvil et `stats/`/`advancements/` inchangés).
//   `entities.json` porte aussi les projectiles vivants (`SavedProjectile` :
//   flèches/tridents/potions/boules de feu/… et leurs champs Vanilla par
//   espèce ; les files transitoires d'un tick ne sont pas persistées, comme
//   les paquets client d'un redémarrage serveur).
//   Écarts résiduels : `XpSeed` n'existe pas dans `entity::experience` (le
//   champ `xp_seed` est conservé tel quel) et un curseur restauré sans fenêtre
//   ouverte retombe dans le premier emplacement libre de l'inventaire. L'usage
//   d'item en cours (`ItemUse`), les compteurs d'effets périodiques
//   (`EffectTimers` : poison/wither/régénération) et le `tickCount` de
//   `Breath` sont désormais persistés (`player.json`, `serde(default)` pour
//   les anciens fichiers).
//
// Écarts de persistance natifs (vérifiés dans ce module) :
//   · `SavedStack` (slots de block entities) porte désormais `damage`
//     (`Option<u16>`, durabilité `Damage`) et `meta` (`Option<SavedItemMeta>` :
//     enchantements, nom, trim, champs inconnus via le compound NBT complet).
//     Les deux champs sont `serde(default, skip_serializing_if)` : les anciens
//     fichiers sans eux restent lisibles. `SavedBlockEntity.metas` (table
//     latérale par slot) reste écrit en **miroir** pour les anciens lecteurs,
//     mais à la lecture `slots[i].meta` prime sur `metas[i]` et
//     `slots[i].damage` prime sur les deux (la métadonnée effective est
//     réalignée sur ce `damage`) : aucune double source incohérente ;
//   · `SavedVehicleStack` porte `meta`/`raw` optionnels (format rétrocompatible
//     `serde(default)`) et les structures runtime `Boat`/`Minecart` exposent
//     désormais `inventory_meta`/`inventory_raw` : `from_boat`/`from_minecart`
//     et `to_boat`/`to_minecart` préservent durabilité, enchantements, nom et
//     compound NBT inconnu par slot ; `MinecartFurnace` persiste aussi
//     `PushX`/`PushZ`/`Fuel` ;
//   · `SavedMob.horse_storage`/`inventory` partagent `SavedVehicleStack`
//     (leurs métadonnées par slot restent portées par le compound brut du
//     cheval, pas par `SavedMob`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use mc_anvil::nbt::{self, Tag};

use crate::world::block::{block_of_state, default_state};
use crate::world::gen::dimension::Dimension;

const SAVES_DIR: &str = "./saves";
/// Dossier des sauvegardes (`LevelStorageSource.getBackupPath()`).
const BACKUPS_DIR: &str = "./backups";

/// Types de monde, dans l'ordre du tag `world_preset` **NORMAL** de 1.20.1
/// (`normal`, `flat`, `large_biomes`, `amplified`, `single_biome_surface`).
pub const WORLD_TYPES: [&str; 5] = [
    "normal",
    "flat",
    "large_biomes",
    "amplified",
    "single_biome_surface",
];

/// Clés de traduction des types de monde (`WorldPreset` → `generator.minecraft.*`).
pub const WORLD_TYPE_KEYS: [&str; 5] = [
    "generator.minecraft.normal",
    "generator.minecraft.flat",
    "generator.minecraft.large_biomes",
    "generator.minecraft.amplified",
    "generator.minecraft.single_biome_surface",
];

/// Replis si `language.json` est absent (`generator.minecraft.*` d'en_us.json).
pub const WORLD_TYPE_FALLBACKS: [&str; 5] = [
    "Default",
    "Superflat",
    "Large Biomes",
    "AMPLIFIED",
    "Single Biome",
];

/// Index du type `flat` (seul type réellement généré, cf. `fill_flat_chunk`).
pub const WORLD_TYPE_FLAT: usize = 1;

/// Nom anglais d'un type de monde (`generator.minecraft.*`).
pub fn world_type_name(i: usize) -> &'static str {
    let i = i.min(WORLD_TYPES.len() - 1);
    let s = crate::minecraft_data::lang(WORLD_TYPE_KEYS[i]);
    if s.is_empty() {
        WORLD_TYPE_FALLBACKS[i]
    } else {
        s
    }
}

/// Format d'origine d'un monde.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorldFormat {
    /// Monde du moteur (`level.json` + sidecars JSON).
    #[default]
    Native,
    /// Monde Minecraft Java 1.20.1 (`level.dat` + régions Anvil), **lecture
    /// seule** dans cette version.
    Java,
}

/// Barre de boss personnalisée persistée (`CustomBossEvent.save`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedBossBar {
    pub id: String,
    pub name: String,
    /// `BossBarColor.getName` (`white` par défaut).
    pub color: String,
    /// `BossBarOverlay.getName` (`progress` par défaut).
    pub overlay: String,
    pub value: i32,
    pub max: i32,
    pub visible: bool,
    /// Destinataires : pseudos (JSON natif) ou UUID texte canoniques (import
    /// Java, remappés sur le joueur local au chargement).
    pub players: Vec<String>,
    pub darken_screen: bool,
    pub play_boss_music: bool,
    pub create_world_fog: bool,
}

impl SavedBossBar {
    /// Capture depuis le registre runtime (`CustomBossBar`).
    pub fn from_custom(bar: &crate::world::bossbar::CustomBossBar) -> Self {
        Self {
            id: bar.id.clone(),
            name: bar.name.clone(),
            color: bar.color.name().to_string(),
            overlay: bar.overlay.name().to_string(),
            value: bar.value,
            max: bar.max,
            visible: bar.visible,
            players: bar.player_names(),
            darken_screen: bar.darken_screen,
            play_boss_music: bar.play_boss_music,
            create_world_fog: bar.create_world_fog,
        }
    }

    /// Reconstruit une `CustomBossBar` ; `local_uuid`/`player_name` remappent
    /// l'UUID Java du joueur local vers son pseudo (les UUID distants sont
    /// ignorés, écart documenté). Les noms qui ne sont pas des UUID (sauvegarde
    /// native) sont conservés tels quels.
    pub fn to_custom(&self, local_uuid: Option<[i32; 4]>, player_name: &str) -> crate::world::bossbar::CustomBossBar {
        use crate::entity::boss::{BossBarColor, BossBarOverlay};
        use crate::world::bossbar::{parse_uuid_string, CustomBossBar};
        let mut bar = CustomBossBar::new(self.id.clone(), self.name.clone());
        bar.color = BossBarColor::by_name(&self.color);
        bar.overlay = BossBarOverlay::by_name(&self.overlay);
        bar.max = self.max;
        bar.set_value(self.value);
        bar.visible = self.visible;
        bar.darken_screen = self.darken_screen;
        bar.play_boss_music = self.play_boss_music;
        bar.create_world_fog = self.create_world_fog;
        for player in &self.players {
            if let Some(uuid) = parse_uuid_string(player) {
                if Some(uuid) == local_uuid {
                    bar.players.insert(player_name.to_string());
                }
            } else {
                bar.players.insert(player.clone());
            }
        }
        bar
    }
}

/// Relit `Data.CustomBossEvents` (`CustomBossEvents.load`) en barres
/// persistées.
pub fn saved_bossbars_from_nbt(tag: &Tag) -> Vec<SavedBossBar> {
    crate::world::bossbar::CustomBossBars::from_anvil_tag(tag)
        .iter()
        .map(SavedBossBar::from_custom)
        .collect()
}

/// Un monde sauvegardé (`level.json` ou `level.dat`).
///
/// Les champs ajoutés après coup ont des **défauts Vanilla** (`serde(default)`),
/// donc un ancien `level.json` reste lisible sans migration : les valeurs
/// manquantes retombent sur `LevelSettings`/`WorldOptions` par défaut.
#[derive(Clone, Serialize, Deserialize)]
pub struct WorldSave {
    pub name: String,
    pub seed: i64,
    /// 0 = Survie, 1 = Créatif, 2 = Aventure, 3 = Spectateur.
    pub game_mode: usize,
    #[serde(default)]
    pub last_played: u64,
    /// Difficulté : 0 = Paisible, 1 = Facile, 2 = Normal, 3 = Difficile
    /// (`Difficulty.values()`, défaut Vanilla = Normal).
    #[serde(default = "default_difficulty")]
    pub difficulty: usize,
    /// `LevelSettings.allowCommands()` (défaut Vanilla : false).
    #[serde(default)]
    pub allow_cheats: bool,
    /// `WorldOptions.generateStructures()` (défaut Vanilla : true).
    #[serde(default = "default_true")]
    pub generate_structures: bool,
    /// `WorldOptions.generateBonusChest()` (défaut Vanilla : false).
    #[serde(default)]
    pub bonus_chest: bool,
    /// `PrimaryLevelData.isInitialized` (défaut vrai pour les anciens
    /// `level.json` et les mondes Java) : un monde natif neuf le porte à faux
    /// jusqu'à son premier chargement, où le spawn initial et le coffre bonus
    /// éventuel sont posés puis le drapeau repasse à vrai.
    #[serde(default = "default_true")]
    pub initialized: bool,
    /// Type de monde (index de [`WORLD_TYPES`] ; défaut = `normal`).
    #[serde(default)]
    pub world_type: usize,
    /// Réglages superflat (`FlatLevelGeneratorSettings`, format JSON Vanilla :
    /// `structure_overrides`, `layers`, `lakes`, `features`, `biome`) pour
    /// `world_type == WORLD_TYPE_FLAT`. `None` = preset par défaut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flat_settings: Option<crate::ui::screens::flat_world::FlatGeneratorSettings>,
    /// Biome fixe (`FixedBiomeSource`) pour `world_type == single_biome_surface`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single_biome: Option<String>,
    /// Règles de jeu du monde (`GameRules` de `level.dat`) ; vide = défauts.
    #[serde(default)]
    pub game_rules: HashMap<String, i64>,
    /// Data packs activés (`DataPackConfig` ; défaut = pack vanilla).
    #[serde(default = "default_data_packs")]
    pub data_packs: Vec<String>,
    /// Expériences activées (`FeatureFlags` ; ids des packs expérimentaux).
    #[serde(default)]
    pub experiments: Vec<String>,
    /// Bordure du monde (`WorldBorder.Settings` de `level.dat` : clés
    /// `BorderCenterX/Z`, `BorderSize`, `BorderSafeZone`, …).
    #[serde(default)]
    pub border: crate::world::world_border::WorldBorderSettings,
    /// Heure du monde en ticks (`PrimaryLevelData` : `DayTime`/`Time` ;
    /// 0 = début du jour, 6000 = midi, 13000 = nuit). Défaut 0.
    #[serde(default)]
    pub world_time: i64,
    /// Météo courante : 0 = clair, 1 = pluie, 2 = orage (`raining`/
    /// `thundering` de `level.dat`). Défaut 0.
    #[serde(default)]
    pub weather: u8,
    /// Durée restante de la météo en ticks (`rainTime`/`thunderTime` ;
    /// -1 = durée par défaut Vanilla). Défaut -1.
    #[serde(default = "default_weather_time")]
    pub weather_time: i64,
    /// Point de réapparition / spawn du monde en coordonnées **moteur**
    /// (`SpawnX/Y/Z` + 64 en Y ; lit, ancre, `/setworldspawn`). `None` =
    /// spawn calculé à la génération.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn: Option<[f32; 3]>,
    /// Barres de boss personnalisées (`CustomBossEvents` de `level.dat`,
    /// persistées en JSON natif ; `skip_serializing_if` vide garde les anciens
    /// `level.json` inchangés).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_bossbars: Vec<SavedBossBar>,
    /// Format d'origine (défaut `Native` : anciens `level.json` lisibles).
    #[serde(default)]
    pub format: WorldFormat,
    /// `DataVersion` Java (0 pour un monde natif).
    #[serde(default)]
    pub data_version: i32,
    /// Chemin résolu du dossier (non sérialisé ; rempli par [`list_in`]).
    #[serde(skip)]
    pub path: PathBuf,
    /// Nom du dossier (non sérialisé).
    #[serde(skip)]
    pub dir: String,
}

fn default_difficulty() -> usize {
    2
}
fn default_true() -> bool {
    true
}
fn default_data_packs() -> Vec<String> {
    vec!["vanilla".to_string()]
}
fn default_weather_time() -> i64 {
    -1
}

impl Default for WorldSave {
    /// Défauts Vanilla (utilisé par les tests et `Re-Create`).
    fn default() -> Self {
        Self {
            name: "New World".to_string(),
            seed: 0,
            game_mode: 0,
            last_played: 0,
            difficulty: 2,
            allow_cheats: false,
            generate_structures: true,
            bonus_chest: false,
            initialized: true,
            world_type: 0,
            flat_settings: None,
            single_biome: None,
            game_rules: HashMap::new(),
            data_packs: default_data_packs(),
            experiments: Vec::new(),
            border: crate::world::world_border::WorldBorderSettings::default(),
            world_time: 0,
            weather: 0,
            weather_time: -1,
            spawn: None,
            custom_bossbars: Vec::new(),
            format: WorldFormat::Native,
            data_version: 0,
            path: PathBuf::new(),
            dir: String::new(),
        }
    }
}

impl WorldSave {
    pub fn game_mode_name(&self) -> &'static str {
        match self.game_mode {
            1 => "Creative",
            2 => "Adventure",
            3 => "Spectator",
            _ => "Survival",
        }
    }
    /// Ligne d'info secondaire (mode + graine).
    pub fn info(&self) -> String {
        format!("{} - seed {}", self.game_mode_name(), self.seed)
    }

    /// Monde Java (Anvil) en lecture seule.
    pub fn is_java(&self) -> bool {
        self.format == WorldFormat::Java
    }
}

/// Options de création d'un monde (CreateWorldScreen → `level.json`).
#[derive(Clone)]
pub struct WorldCreation {
    pub name: String,
    pub seed: i64,
    pub game_mode: usize,
    pub difficulty: usize,
    pub allow_cheats: bool,
    pub generate_structures: bool,
    pub bonus_chest: bool,
    pub world_type: usize,
    pub game_rules: HashMap<String, i64>,
    pub data_packs: Vec<String>,
    pub experiments: Vec<String>,
    /// Réglages superflat appliqués dans CreateWorld (cf.
    /// [`WorldSave::flat_settings`]).
    pub flat_settings: Option<crate::ui::screens::flat_world::FlatGeneratorSettings>,
    /// Biome fixe appliqué dans CreateWorld (cf. [`WorldSave::single_biome`]).
    pub single_biome: Option<String>,
}

impl Default for WorldCreation {
    fn default() -> Self {
        let save = WorldSave::default();
        Self {
            name: save.name,
            seed: save.seed,
            game_mode: save.game_mode,
            difficulty: save.difficulty,
            allow_cheats: save.allow_cheats,
            generate_structures: save.generate_structures,
            bonus_chest: save.bonus_chest,
            world_type: save.world_type,
            game_rules: save.game_rules,
            data_packs: save.data_packs,
            experiments: save.experiments,
            flat_settings: None,
            single_biome: None,
        }
    }
}

/// Remplit `out` à partir d'un `WorldSave` (Re-Create : mêmes réglages).
pub fn creation_from_save(save: &WorldSave) -> WorldCreation {
    WorldCreation {
        name: save.name.clone(),
        seed: save.seed,
        game_mode: save.game_mode,
        difficulty: save.difficulty,
        allow_cheats: save.allow_cheats,
        generate_structures: save.generate_structures,
        bonus_chest: save.bonus_chest,
        world_type: save.world_type,
        game_rules: save.game_rules.clone(),
        data_packs: save.data_packs.clone(),
        experiments: save.experiments.clone(),
        flat_settings: save.flat_settings.clone(),
        single_biome: save.single_biome.clone(),
    }
}

// ─────────────────────────── Graine (`WorldOptions`) ────────────────────────

/// Hachage Java `String.hashCode()` : `h = 31·h + c` sur les **unités UTF-16**
/// (les caractères hors BMP comptent donc comme leur paire de substituts).
pub fn java_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(unit as i32);
    }
    h
}

/// `WorldOptions.parseSeed` : chaîne vide → graine aléatoire ; décimale signée
/// → valeur ; sinon `String.hashCode()` (le Java retombe sur le hachage dès que
/// `Long.parseLong` échoue, y compris sur un débordement).
pub fn parse_seed(s: &str) -> i64 {
    let t = s.trim();
    if t.is_empty() {
        return random_seed();
    }
    match t.parse::<i64>() {
        Ok(v) => v,
        Err(_) => java_hash_code(t) as i64,
    }
}

/// `WorldOptions.randomSeed()` (`RandomSource.create().nextLong()`) — équivalent
/// pratique : hachage du temps courant.
pub fn random_seed() -> i64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = nanos as u64 ^ 0x9E37_79B9_7F4A_7C15;
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h as i64
}

/// Transforme un nom en nom de dossier sûr.
pub fn slugify(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.trim_matches('_').is_empty() {
        s = "world".to_string();
    }
    s
}

pub fn saves_root() -> PathBuf {
    PathBuf::from(SAVES_DIR)
}

/// Liste les mondes sauvegardés (triés par dernier joué décroissant).
pub fn list() -> Vec<WorldSave> {
    list_in(&saves_root())
}

/// Liste les mondes d'un dossier : natifs (`level.json`) **et** Java
/// (`level.dat`). Les mondes Java sont en lecture seule.
pub fn list_in(root: &Path) -> Vec<WorldSave> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let dir = e.file_name().to_string_lossy().to_string();

        // Monde natif : `level.json` prioritaire.
        if let Ok(txt) = std::fs::read_to_string(path.join("level.json")) {
            if let Ok(mut save) = serde_json::from_str::<WorldSave>(&txt) {
                save.dir = dir;
                save.path = path.clone();
                out.push(save);
                continue;
            }
        }

        // Monde Java : `level.dat` (NBT gzip).
        if path.join("level.dat").is_file() {
            if let Some(save) = parse_java_save(&path, &dir) {
                out.push(save);
            }
        }
    }
    out.sort_by(|a, b| b.last_played.cmp(&a.last_played));
    out
}

/// Ouvre un monde Java par son chemin (import direct, hors `./saves`).
pub fn java_save_at(path: &Path) -> Option<WorldSave> {
    if !path.join("level.dat").is_file() {
        return None;
    }
    let dir = path.file_name()?.to_string_lossy().to_string();
    parse_java_save(path, &dir)
}

/// Vrai si `dir` (relatif à `./saves`) est un monde Java.
pub fn is_java_world(dir: &str) -> bool {
    let path = saves_root().join(dir);
    path.join("level.dat").is_file() && !path.join("level.json").is_file()
}

/// Lit les métadonnées d'un monde Java (`level.dat`) pour l'écran de
/// sélection. Les champs non couverts retombent sur les défauts natifs.
fn parse_java_save(path: &Path, dir: &str) -> Option<WorldSave> {
    // Repli sur `level.dat_old` si `level.dat` est tronqué (crash).
    let root = std::fs::read(path.join("level.dat"))
        .ok()
        .and_then(|bytes| nbt::read_gzip(&bytes).ok())
        .or_else(|| {
            std::fs::read(path.join("level.dat_old"))
                .ok()
                .and_then(|bytes| nbt::read_gzip(&bytes).ok())
        })?;
    let data = root.tag.get("Data").unwrap_or(&root.tag);

    let name = data
        .get("LevelName")
        .and_then(|t| t.as_str())
        .unwrap_or(dir)
        .to_string();
    let seed = data
        .get("WorldGenSettings")
        .and_then(|w| w.get("seed"))
        .and_then(|t| t.as_i64())
        .unwrap_or(0);
    let data_version = data
        .get("DataVersion")
        .and_then(|t| t.as_i32())
        .unwrap_or(0);
    let game_mode = data
        .get("GameType")
        .and_then(|t| t.as_i32())
        .unwrap_or(0)
        .clamp(0, 3) as usize;
    let difficulty = data
        .get("Difficulty")
        .and_then(|t| t.as_i8())
        .unwrap_or(2)
        .clamp(0, 3) as usize;
    let allow_cheats = data
        .get("allowCommands")
        .and_then(|t| t.as_i8())
        .unwrap_or(0)
        != 0;
    let last_played = data
        .get("LastPlayed")
        .and_then(|t| t.as_i64())
        .unwrap_or(0)
        .max(0) as u64
        / 1000;

    let world_type = if data
        .get("WorldGenSettings")
        .and_then(|w| w.get("dimensions"))
        .and_then(|d| d.get("minecraft:overworld"))
        .and_then(|o| o.get("generator"))
        .and_then(|g| g.get("type"))
        .and_then(|t| t.as_str())
        == Some("minecraft:flat")
    {
        WORLD_TYPE_FLAT
    } else {
        0
    };

    let generate_structures = data
        .get("WorldGenSettings")
        .and_then(|w| w.get("generate_features"))
        .and_then(|t| t.as_i8())
        .map(|v| v != 0)
        .unwrap_or(true);
    let bonus_chest = data
        .get("WorldGenSettings")
        .and_then(|w| w.get("bonus_chest"))
        .and_then(|t| t.as_i8())
        .map(|v| v != 0)
        .unwrap_or(false);

    let game_rules = parse_game_rules(data.get("GameRules"));
    let data_packs = data
        .get("DataPacks")
        .and_then(|d| d.get("Enabled"))
        .and_then(|t| t.as_list())
        .map(|list| {
            list.iter()
                .filter_map(|t| t.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_else(default_data_packs);

    // `WorldDataConfiguration` (Data racine) : `enabled_features` est un
    // frère de `DataPacks`, pas un champ de `WorldGenSettings`.
    let experiments = data
        .get("enabled_features")
        .and_then(|t| t.as_list())
        .map(|list| {
            list.iter()
                .filter_map(|t| t.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    // Bordure du monde (`WorldBorder.Settings.read`, `PrimaryLevelData`) :
    // champs absents → défauts Vanilla.
    let border = crate::world::world_border::WorldBorderSettings::default()
        .with_nbt(|key| border_number(data, key));

    // Heure et météo (`PrimaryLevelData` : `DayTime`/`Time`, `raining`,
    // `thundering`, `rainTime`, `thunderTime`). Un monde Java est en lecture
    // seule : ces valeurs sont importées pour l'affichage, jamais réécrites.
    let world_time = data
        .get("DayTime")
        .and_then(|t| t.as_i64())
        .or_else(|| data.get("Time").and_then(|t| t.as_i64()))
        .unwrap_or(0);
    let raining = data
        .get("raining")
        .and_then(|t| t.as_i8())
        .map(|v| v != 0)
        .unwrap_or(false);
    let thundering = data
        .get("thundering")
        .and_then(|t| t.as_i8())
        .map(|v| v != 0)
        .unwrap_or(false);
    let weather = if thundering {
        2
    } else if raining {
        1
    } else {
        0
    };
    let weather_time = if thundering {
        data.get("thunderTime").and_then(|t| t.as_i32())
    } else if raining {
        data.get("rainTime").and_then(|t| t.as_i32())
    } else {
        None
    }
    .map(|v| v as i64)
    .unwrap_or(-1);
    // `SpawnX/Y/Z` (monde) → coordonnées moteur (`y + 64`, centre du bloc).
    let spawn = match (
        data.get("SpawnX").and_then(|t| t.as_i32()),
        data.get("SpawnY").and_then(|t| t.as_i32()),
        data.get("SpawnZ").and_then(|t| t.as_i32()),
    ) {
        (Some(x), Some(y), Some(z)) => Some([x as f32 + 0.5, (y + 64) as f32, z as f32 + 0.5]),
        _ => None,
    };

    Some(WorldSave {
        name,
        seed,
        game_mode,
        last_played,
        difficulty,
        allow_cheats,
        generate_structures,
        bonus_chest,
        initialized: true,
        world_type,
        flat_settings: None,
        single_biome: None,
        game_rules,
        data_packs,
        experiments,
        border,
        world_time,
        weather,
        weather_time,
        spawn,
        custom_bossbars: data
            .get("CustomBossEvents")
            .map(saved_bossbars_from_nbt)
            .unwrap_or_default(),
        format: WorldFormat::Java,
        data_version,
        path: path.to_path_buf(),
        dir: dir.to_string(),
    })
}

/// Lit `Data.DragonFight` d'un `level.dat` Java (lecture seule).
///
/// Champs Vanilla relus : `DragonKilled`, `PreviouslyKilled`, `DragonUUID`
/// (ou `Dragon`), `Gateways`, `ExitPortalLocation`. Les cristaux ne sont pas
/// dans `level.dat` : ils sont importés des entités `minecraft:end_crystal`
/// de l'End Java (`DIM1/entities`, `Pos`/`BeamTarget`/`ShowBottom`/`UUID`),
/// avec repli sur les piliers de la graine
/// (`SpikeFeature.getSpikesForLevel`, tous vivants) quand la sauvegarde ne
/// contient aucune entité cristal (compatibilité).
pub fn load_java_dragon_fight(world_path: &Path, seed: i64) -> Option<SavedDragonFight> {
    let root = std::fs::read(world_path.join("level.dat"))
        .ok()
        .and_then(|bytes| nbt::read_gzip(&bytes).ok())
        .or_else(|| {
            std::fs::read(world_path.join("level.dat_old"))
                .ok()
                .and_then(|bytes| nbt::read_gzip(&bytes).ok())
        })?;
    let data = root.tag.get("Data").unwrap_or(&root.tag);
    let fight = data.get("DragonFight")?;

    let flag = |key: &str| {
        fight
            .get(key)
            .and_then(|tag| tag.as_i8())
            .map(|value| value != 0)
            .unwrap_or(false)
    };
    let uuid = fight
        .get("Dragon")
        .or_else(|| fight.get("DragonUUID"))
        .and_then(|tag| match tag {
            Tag::IntArray(values) if values.len() == 4 => {
                Some([values[0], values[1], values[2], values[3]])
            }
            _ => None,
        });
    let exit_portal_location = fight
        .get("ExitPortalLocation")
        .and_then(|tag| match tag {
            Tag::IntArray(values) if values.len() == 3 => {
                Some([values[0], values[1], values[2]])
            }
            Tag::List { items, .. } if items.len() == 3 => Some([
                items[0].as_i32().unwrap_or(0),
                items[1].as_i32().unwrap_or(0),
                items[2].as_i32().unwrap_or(0),
            ]),
            _ => None,
        });
    let gateways = fight
        .get("Gateways")
        .and_then(|tag| tag.as_list())
        .map(|list| list.iter().filter_map(|tag| tag.as_i32()).collect())
        .unwrap_or_else(|| (0..20).collect());

    let spikes: Vec<SavedFightSpike> = crate::world::gen::chunk_gen::end_spikes(seed)
        .into_iter()
        .map(|spike| SavedFightSpike {
            center_x: spike.center_x,
            center_z: spike.center_z,
            height: spike.height,
            radius: spike.radius,
            guarded: spike.guarded,
        })
        .collect();
    let mut crystals = spikes
        .iter()
        .map(|spike| SavedDragonCrystal {
            position: SavedVec3::new(
                spike.center_x as f32 + 0.5,
                (spike.height + 1) as f32,
                spike.center_z as f32 + 0.5,
            ),
            alive: true,
            beam_target: None,
            show_bottom: true,
            time: 0,
            invulnerable: false,
            removed: false,
            uuid: None,
        })
        .collect::<Vec<_>>();
    // Entités `EndCrystal` réellement présentes dans l'End Java : elles font
    // foi (un cristal de pilier détruit a disparu de `DIM1/entities`). Repli
    // sur les piliers seulement si aucune entité cristal n'est présente.
    let imported = java_dragon_crystals(world_path);
    if !imported.is_empty() {
        crystals = imported;
    }

    Some(SavedDragonFight {
        origin: [0, 0, 0],
        exit_portal_location,
        dragon_killed: flag("DragonKilled"),
        previously_killed: flag("PreviouslyKilled"),
        needs_state_scanning: false,
        dragon_uuid: uuid,
        gateways,
        crystals,
        spikes,
        respawn_stage: None,
        respawn_time: 0,
        respawn_crystals: Vec::new(),
        seed,
    })
}

/// Entités brutes de l'End Java (`DIM1/entities/*.mca`), ordre stable (régions
/// triées). Lecture seule, silencieuse si le dossier ou les régions manquent.
fn java_end_entity_tags(world_path: &Path) -> Vec<Tag> {
    let dir = world_path.join("DIM1").join("entities");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().map(|ext| ext == "mca").unwrap_or(false))
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let Ok(region) = mc_anvil::region::RegionFile::open(&path) else {
            continue;
        };
        let Ok(records) = region.read_all() else {
            continue;
        };
        for record in records {
            if let Some(entities) = record.nbt.tag.get("Entities").and_then(|t| t.as_list()) {
                out.extend(entities.iter().cloned());
            }
        }
    }
    out
}

/// Importe les entités `minecraft:end_crystal` de l'End Java en cristaux
/// persistés (`EndCrystal.java` : `Pos`, `BeamTarget`, `ShowBottom`, UUID).
fn java_dragon_crystals(world_path: &Path) -> Vec<SavedDragonCrystal> {
    java_end_entity_tags(world_path)
        .iter()
        .filter_map(crate::world::java::parse_entity)
        .filter_map(|entity| {
            let crystal = crate::world::java_entity::end_crystal_from_java(&entity)?;
            Some((entity.uuid, crystal))
        })
        .map(|(uuid, crystal)| SavedDragonCrystal {
            position: SavedVec3::new(
                crystal.position.x,
                crystal.position.y,
                crystal.position.z,
            ),
            alive: crystal.alive,
            beam_target: crystal.beam_target,
            show_bottom: crystal.show_bottom,
            time: crystal.time,
            invulnerable: crystal.invulnerable,
            removed: crystal.removed,
            uuid,
        })
        .collect()
}

/// Lit une clé numérique de bordure (`Double`/`Float`/`Int`/`Long`) dans le
/// compound `Data` de `level.dat`.
fn border_number(data: &Tag, key: &str) -> Option<f64> {
    match data.get(key)? {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(*v as f64),
        Tag::Int(v) => Some(*v as f64),
        Tag::Long(v) => Some(*v as f64),
        _ => None,
    }
}

fn parse_game_rules(tag: Option<&Tag>) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    let Some(Tag::Compound(entries)) = tag else {
        return out;
    };
    for (key, value) in entries {
        let parsed = match value {
            Tag::String(s) => s.parse::<i64>().ok().or_else(|| match s.as_str() {
                "true" => Some(1),
                "false" => Some(0),
                _ => None,
            }),
            Tag::Byte(v) => Some(*v as i64),
            Tag::Int(v) => Some(*v as i64),
            Tag::Long(v) => Some(*v),
            _ => None,
        };
        if let Some(v) = parsed {
            out.insert(key.clone(), v);
        }
    }
    out
}

/// Nom de dossier libre (`FileUtil.findAvailableName`) : « X », puis « X (1) »,
/// « X (2) »… Le nom est d'abord `slugify`é (le portage remplace déjà tous les
/// caractères non alphanumériques, donc la reprise du compteur Java sur
/// « X (n) » ne s'applique pas ici).
pub fn find_available_dir(name: &str) -> Option<String> {
    find_available_dir_in(&saves_root(), name)
}

fn find_available_dir_in(root: &Path, name: &str) -> Option<String> {
    let base = slugify(name);
    for i in 0..1000 {
        let candidate = if i == 0 {
            base.clone()
        } else {
            format!("{} ({})", base, i)
        };
        if !root.join(&candidate).exists() {
            return Some(candidate);
        }
    }
    None
}

/// Crée un monde sur le disque à partir des réglages de `CreateWorldScreen`.
///
/// Le dossier est **choisi libre** (`find_available_dir`) : créer un monde qui
/// porte le nom d'un monde existant ne l'écrase plus (comportement Vanilla de
/// « Re-Create », qui produit « X (1) »).
pub fn create_from(c: &WorldCreation) -> Option<WorldSave> {
    let dir = find_available_dir(&c.name)?;
    let path = saves_root().join(&dir);
    std::fs::create_dir_all(&path).ok()?;
    let save = WorldSave {
        name: c.name.clone(),
        seed: c.seed,
        game_mode: c.game_mode.min(3),
        last_played: now_secs(),
        difficulty: c.difficulty.min(3),
        allow_cheats: c.allow_cheats,
        generate_structures: c.generate_structures,
        bonus_chest: c.bonus_chest,
        initialized: false,
        world_type: c.world_type.min(WORLD_TYPES.len() - 1),
        flat_settings: c.flat_settings.clone(),
        single_biome: c.single_biome.clone(),
        game_rules: c.game_rules.clone(),
        data_packs: c.data_packs.clone(),
        experiments: c.experiments.clone(),
        border: crate::world::world_border::WorldBorderSettings::default(),
        world_time: 0,
        weather: 0,
        weather_time: -1,
        spawn: None,
        custom_bossbars: Vec::new(),
        format: WorldFormat::Native,
        data_version: 0,
        path,
        dir,
    };
    write(&save).ok()?;
    Some(save)
}

/// Crée (ou écrase) un monde sur le disque — raccourci de [`create_from`].
pub fn create(name: &str, seed: i64, game_mode: usize) -> Option<WorldSave> {
    create_from(&WorldCreation {
        name: name.to_string(),
        seed,
        game_mode,
        ..WorldCreation::default()
    })
}

/// Renomme un monde : dossier renommé (si le nom change) puis `level.json`
/// réécrit (`LevelStorageAccess.renameLevel`). `None` en cas de collision de
/// dossier ou d'échec disque (l'appelant garde l'ancien nom).
pub fn rename(save: &WorldSave, new_name: &str) -> Option<WorldSave> {
    rename_in(&saves_root(), save, new_name)
}

fn rename_in(root: &Path, save: &WorldSave, new_name: &str) -> Option<WorldSave> {
    // Monde Java : lecture seule (pas de renommage de dossier).
    if save.format == WorldFormat::Java {
        return None;
    }
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return None;
    }
    let new_dir = slugify(new_name);
    let mut updated = save.clone();
    if new_dir != save.dir {
        let old_path = root.join(&save.dir);
        let new_path = root.join(&new_dir);
        if new_path.exists() {
            return None;
        }
        std::fs::rename(&old_path, &new_path).ok()?;
        updated.dir = new_dir;
    }
    updated.name = new_name.to_string();
    write_in(root, &updated).ok()?;
    Some(updated)
}

/// Chemin du dossier des sauvegardes d'un monde.
pub fn world_path(dir: &str) -> PathBuf {
    saves_root().join(dir)
}

/// Dossier des sauvegardes (`./backups`).
pub fn backups_root() -> PathBuf {
    PathBuf::from(BACKUPS_DIR)
}

/// `EditWorldScreen.makeBackupAndShowToast` : archive zip du dossier du monde
/// dans `./backups/<dossier>-<horodatage>.zip`. Renvoie (chemin, taille en o).
pub fn backup(save: &WorldSave) -> Option<(PathBuf, u64)> {
    // Un monde ouvert hors de `./saves` doit être sauvegardé depuis son vrai
    // chemin, pas depuis `./saves/<basename>` (qui peut être un autre monde).
    let dir = if save.path.as_os_str().is_empty() {
        saves_root().join(&save.dir)
    } else {
        save.path.clone()
    };
    backup_dir(&dir, &backups_root(), &save.dir)
}

fn backup_in(saves: &Path, backups: &Path, save: &WorldSave) -> Option<(PathBuf, u64)> {
    backup_dir(&saves.join(&save.dir), backups, &save.dir)
}

fn backup_dir(dir: &Path, backups: &Path, name: &str) -> Option<(PathBuf, u64)> {
    if !dir.is_dir() {
        return None;
    }
    std::fs::create_dir_all(backups).ok()?;
    let stamp = timestamp();
    let mut zip_path = backups.join(format!("{name}-{stamp}.zip"));
    let mut suffix = 1u32;
    while zip_path.exists() {
        zip_path = backups.join(format!("{name}-{stamp}-{suffix}.zip"));
        suffix += 1;
        if suffix > 1000 {
            return None;
        }
    }
    let tmp = zip_path.with_extension("zip.tmp");
    let _ = std::fs::remove_file(&tmp);
    let file = std::fs::File::create(&tmp).ok()?;
    let mut zip = zip::ZipWriter::new(file);
    let opts =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for entry in walkdir::WalkDir::new(dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        // Le verrou de session n'a rien à faire dans une archive.
        if entry.file_name() == "session.lock" {
            continue;
        }
        let rel = entry.path().strip_prefix(dir).ok()?;
        let entry_name = rel.to_string_lossy().replace('\\', "/");
        zip.start_file(entry_name, opts).ok()?;
        let bytes = std::fs::read(entry.path()).ok()?;
        use std::io::Write;
        zip.write_all(&bytes).ok()?;
    }
    zip.finish().ok()?;
    if std::fs::rename(&tmp, &zip_path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    let size = std::fs::metadata(&zip_path).ok()?.len();
    Some((zip_path, size))
}

/// Chemin réel d'un monde (`save.path` s'il est connu, sinon `./saves/<dir>`).
pub fn save_source_path(save: &WorldSave) -> PathBuf {
    if save.path.as_os_str().is_empty() {
        world_path(&save.dir)
    } else {
        save.path.clone()
    }
}

/// Autorise une écriture **en place** seulement pour un monde 1.20.1 vanilla
/// non moddé et sans datapack non-vanilla.
pub fn java_write_allowed(path: &Path) -> Result<(), String> {
    let level = path.join("level.dat");
    let bytes = std::fs::read(&level).map_err(|e| format!("{} : {e}", level.display()))?;
    let root = nbt::read_gzip(&bytes).map_err(|e| format!("level.dat : {e}"))?;
    let data = root.tag.get("Data").unwrap_or(&root.tag);
    let dv = data
        .get("DataVersion")
        .and_then(|t| t.as_i32())
        .unwrap_or(0);
    if dv != 3465 {
        return Err(format!(
            "DataVersion {dv} non supportée pour l'écriture (attendu 3465)"
        ));
    }
    if data.get("WasModded").and_then(|t| t.as_i8()) == Some(1) {
        return Err("monde marqué moddé (WasModded=1) : sauvegarde en place refusée".into());
    }
    if let Some(Tag::List { items, .. }) =
        data.get("DataPacks").and_then(|packs| packs.get("Enabled"))
    {
        for pack in items {
            if pack.as_str() != Some("vanilla") {
                return Err(format!(
                    "datapack non-vanilla activé ({:?}) : sauvegarde en place refusée",
                    pack.as_str()
                ));
            }
        }
    }
    Ok(())
}

/// Vrai si `path` est sous `./saves` (chemins canonisés, composants).
pub fn is_under_saves(path: &Path) -> bool {
    let root = std::fs::canonicalize(saves_root()).unwrap_or_else(|_| saves_root());
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    path.starts_with(&root)
}

// ───────────────────── Import / export Java (UI) ────────────────────────────

/// Résout un chemin saisi par l'utilisateur (import/export de mondes Java).
///
/// Règles : espaces et guillemets (`"` / `'`) retirés, `~` / `~/…` développé
/// vers le dossier personnel, chemin absolu conservé tel quel, sinon
/// `base.join(input)` s'il existe, avec repli sur le chemin relatif au
/// répertoire courant. Ne vérifie **pas** l'existence : [`copy_java_world`] le
/// fait (message d'erreur explicite).
pub fn resolve_world_path(input: &str, base: &Path) -> Result<PathBuf, String> {
    let trimmed = input.trim();
    let unquoted = trimmed.trim_matches(|c| c == '"' || c == '\'').trim();
    if unquoted.is_empty() {
        return Err("chemin vide".to_string());
    }
    let expanded = if unquoted == "~" {
        home_dir().ok_or_else(|| "dossier personnel introuvable".to_string())?
    } else if let Some(rest) = unquoted.strip_prefix("~/") {
        home_dir()
            .ok_or_else(|| "dossier personnel introuvable".to_string())?
            .join(rest)
    } else {
        PathBuf::from(unquoted)
    };
    if expanded.is_absolute() {
        return Ok(expanded);
    }
    let joined = base.join(&expanded);
    if joined.exists() {
        Ok(joined)
    } else {
        // Repli : chemin relatif au répertoire courant.
        Ok(expanded)
    }
}

/// Dossier personnel (`HOME`, puis `USERPROFILE` sous Windows).
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Rend un fichier copié inscriptible (le corpus est souvent en lecture seule).
fn make_writable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o200);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Copie récursive d'un dossier de monde, en **sautant `session.lock`** (le
/// verrou d'une session Java ne doit jamais être recopié).
fn copy_tree(src: &Path, dest: &Path) -> Result<(), String> {
    // Ne jamais ignorer silencieusement une erreur de parcours ou un lien
    // symbolique : ce serait une perte de données silencieuse à l'import.
    for entry in walkdir::WalkDir::new(src) {
        let entry = entry.map_err(|e| format!("parcours de {} : {e}", src.display()))?;
        let rel = entry.path().strip_prefix(src).map_err(|e| e.to_string())?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        if entry.file_name() == "session.lock" {
            continue;
        }
        let target = dest.join(rel);
        if entry.file_type().is_symlink() {
            return Err(format!(
                "lien symbolique non supporté dans le monde : {}",
                entry.path().display()
            ));
        }
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(entry.path(), &target).map_err(|e| e.to_string())?;
            // `fs::copy` conserve le mode du corpus (souvent lecture seule) :
            // la copie importée doit rester modifiable pour la sauvegarde en place.
            make_writable(&target);
        }
    }
    Ok(())
}

/// Importe un monde Java **externe** dans `saves_root` (jamais d'écriture dans
/// la source) : valide un `level.dat` lisible, choisit un dossier unique
/// (`find_available_dir_in`), puis copie l'arborescence en sautant
/// `session.lock`. Refuse une destination à l'intérieur de la source.
pub fn copy_java_world(src: &Path, saves_root: &Path) -> Result<WorldSave, String> {
    if src.is_file() {
        return copy_java_archive(src, saves_root);
    }
    if !src.is_dir() {
        return Err(format!("dossier introuvable : {}", src.display()));
    }
    let level = src.join("level.dat");
    let bytes = std::fs::read(&level).map_err(|e| format!("{} : {e}", level.display()))?;
    nbt::read_gzip(&bytes).map_err(|e| format!("level.dat illisible : {e}"))?;

    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Java World".to_string());
    let dest_name = find_available_dir_in(saves_root, &name)
        .ok_or_else(|| "aucun nom de dossier disponible".to_string())?;
    let dest = saves_root.join(&dest_name);

    // Refuse une destination située à l'intérieur de la source (copie infinie).
    let src_canon = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    let dest_canon = std::fs::canonicalize(saves_root)
        .map(|r| r.join(&dest_name))
        .unwrap_or_else(|_| dest.clone());
    if dest_canon.starts_with(&src_canon) {
        return Err("la destination serait à l'intérieur de la source".to_string());
    }

    std::fs::create_dir_all(saves_root).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    if let Err(e) = copy_tree(src, &dest) {
        let _ = std::fs::remove_dir_all(&dest);
        return Err(e);
    }
    parse_java_save(&dest, &dest_name)
        .ok_or_else(|| "la copie n'est pas un monde Java lisible".to_string())
}

/// Importe un monde Java depuis une archive `.zip` (téléchargement courant) :
/// trouve le `level.dat` le plus haut, extrait son dossier en refusant les
/// chemins `..`/absolus et `session.lock`, puis valide la copie.
fn copy_java_archive(src: &Path, saves_root: &Path) -> Result<WorldSave, String> {
    use std::io::Read;
    use std::path::Component;

    let file = std::fs::File::open(src).map_err(|e| format!("{} : {e}", src.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("archive illisible : {e}"))?;

    // Racine = préfixe le plus court menant à un `level.dat`.
    let mut root_prefix: Option<String> = None;
    for i in 0..archive.len() {
        let name = archive
            .by_index(i)
            .map_err(|e| format!("archive : {e}"))?
            .name()
            .replace('\\', "/");
        if let Some(prefix) = name.strip_suffix("level.dat") {
            if !prefix.is_empty() && !prefix.ends_with('/') {
                continue;
            }
            if root_prefix
                .as_ref()
                .map(|p| prefix.len() < p.len())
                .unwrap_or(true)
            {
                root_prefix = Some(prefix.to_string());
            }
        }
    }
    let prefix =
        root_prefix.ok_or_else(|| format!("{} : aucun level.dat dans l'archive", src.display()))?;

    let name = src
        .file_stem()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Java World".to_string());
    let dest_name = find_available_dir_in(saves_root, &name)
        .ok_or_else(|| "aucun nom de dossier disponible".to_string())?;
    let dest = saves_root.join(&dest_name);
    std::fs::create_dir_all(saves_root).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;

    let mut extract = || -> Result<(), String> {
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| format!("archive : {e}"))?;
            if entry.is_dir() {
                continue;
            }
            let raw = entry.name().replace('\\', "/");
            let Some(rel) = raw.strip_prefix(&prefix) else {
                continue;
            };
            if rel.is_empty() || rel == "session.lock" {
                continue;
            }
            let rel_path = Path::new(rel);
            if rel_path.is_absolute()
                || rel_path.components().any(|c| {
                    matches!(
                        c,
                        Component::ParentDir | Component::RootDir | Component::Prefix(_)
                    )
                })
            {
                return Err(format!("chemin d'archive refusé : {rel}"));
            }
            let target = dest.join(rel_path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .map_err(|e| format!("lecture de {rel} : {e}"))?;
            std::fs::write(&target, bytes).map_err(|e| format!("{} : {e}", target.display()))?;
            make_writable(&target);
        }
        Ok(())
    };
    if let Err(e) = extract() {
        let _ = std::fs::remove_dir_all(&dest);
        return Err(e);
    }
    match parse_java_save(&dest, &dest_name) {
        Some(save) => Ok(save),
        None => {
            let _ = std::fs::remove_dir_all(&dest);
            Err("l'archive ne contient pas un monde Java lisible".to_string())
        }
    }
}

/// Exporte une **copie** d'un monde vers `dest_dir` sous le nom
/// `<dossier>_rustexport` (jamais d'écrasement : suffixes `_1`, `_2`…). La
/// source n'est jamais modifiée.
pub fn export_copy(save: &WorldSave, dest_dir: &Path) -> Result<PathBuf, String> {
    let src = save_source_path(save);
    if !src.is_dir() {
        return Err(format!("dossier source introuvable : {}", src.display()));
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let base = format!("{}_rustexport", save.dir);
    let mut dest = dest_dir.join(&base);
    let mut n = 1u32;
    while dest.exists() {
        dest = dest_dir.join(format!("{base}_{n}"));
        n += 1;
        if n > 1000 {
            return Err("trop de copies d'export".to_string());
        }
    }
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    if let Err(e) = copy_tree(&src, &dest) {
        let _ = std::fs::remove_dir_all(&dest);
        return Err(e);
    }
    Ok(dest)
}

/// Horodatage `yyyy-MM-dd_HH-mm-ss` (nom des sauvegardes Vanilla).
fn timestamp() -> String {
    let secs = now_secs();
    // Conversion calendaire simple (UTC) sans dépendance.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, mo, d) = civil_from_days(days);
    format!("{y:04}-{mo:02}-{d:02}_{h:02}-{m:02}-{s:02}")
}

/// `LocalDate.ofEpochDay` (algorithme de Howard Hinnant) : jours → (année, mois, jour).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Écrit un fichier JSON de façon **atomique** : contenu écrit dans un
/// temporaire `*.json.tmp` puis `rename` par-dessus la destination. Un crash en
/// cours d'écriture ne peut donc jamais tronquer un fichier existant.
///
/// Windows : `rename` refuse d'écraser une destination existante → on la
/// supprime d'abord. Linux : `rename` écrase atomiquement, aucun cas spécial.
fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, content)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            if cfg!(windows) && path.exists() {
                let _ = std::fs::remove_file(path);
                if std::fs::rename(&tmp, path).is_ok() {
                    return Ok(());
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Réécrit le `level.json` d'un monde.
pub fn write(save: &WorldSave) -> std::io::Result<()> {
    write_in(&saves_root(), save)
}

fn write_in(root: &Path, save: &WorldSave) -> std::io::Result<()> {
    write_to_dir(save, &root.join(&save.dir))
}

/// Réécrit `level.json` dans un dossier de monde explicite (utilisé par le
/// chargement d'un monde neuf, qui résout déjà `save.path`). Les mondes Java
/// restent protégés : rien n'est jamais écrit chez eux.
pub fn write_to_dir(save: &WorldSave, world_dir: &Path) -> std::io::Result<()> {
    if save.format == WorldFormat::Java {
        return Ok(());
    }
    let path = world_dir.join("level.json");
    let txt = serde_json::to_string_pretty(save).unwrap_or_default();
    write_atomic(&path, &txt)
}

/// Supprime un monde. Les mondes Java sont protégés (lecture seule).
pub fn delete(save: &WorldSave) {
    if save.format == WorldFormat::Java {
        return;
    }
    let _ = std::fs::remove_dir_all(saves_root().join(&save.dir));
}

// ─────────────────── Stockage par dimension (P7/P8) ─────────────────────────
//
// Chaque dimension a son propre dossier de données :
//   · Overworld : la **racine** du monde (`saves/<monde>/states.json`, …) —
//     compatibilité totale avec les sauvegardes existantes (migration
//     implicite : les fichiers racine *sont* l'Overworld) ;
//   · Nether : `saves/<monde>/dimensions/nether/{states.json,
//     block_entities.json}` (comme le dossier `dimensions/` de Vanilla) ;
//   · End : `saves/<monde>/dimensions/end/{states.json,
//     block_entities.json}`.

/// Dossier des données de `dim` dans le dossier de monde résolu `base`.
fn dimension_dir_in(base: &Path, dim: Dimension) -> PathBuf {
    match dim {
        Dimension::Overworld => base.to_path_buf(),
        Dimension::Nether | Dimension::End => base.join("dimensions").join(dim.dir_name()),
    }
}

/// Dossier des données d'une dimension d'un monde (`saves/<dir>/…` ou
/// `saves/<dir>/dimensions/nether/`).
pub fn dimension_path(dir: &str, dim: Dimension) -> PathBuf {
    dimension_dir_in(&world_path(dir), dim)
}

/// Chemin du fichier des états modifiés (format 2) d'un dossier de dimension.
fn states_path_at(base: &Path) -> PathBuf {
    base.join("states.json")
}

/// Chemin de l'ancien fichier des blocs modifiés (format 1, ids de blocs).
fn blocks_path_at(base: &Path) -> PathBuf {
    base.join("blocks.json")
}

/// Format 2 de `states.json`.
#[derive(Serialize, Deserialize)]
struct StatesFile {
    format: u32,
    blocks: Vec<[i64; 4]>,
}

/// Lit `states.json` d'un dossier de dimension : format 2 structuré, ou
/// tableau brut toléré.
fn read_states_file_at(base: &Path) -> Option<Vec<[i64; 4]>> {
    let txt = std::fs::read_to_string(states_path_at(base)).ok()?;
    if let Ok(file) = serde_json::from_str::<StatesFile>(&txt) {
        return Some(file.blocks);
    }
    serde_json::from_str::<Vec<[i64; 4]>>(&txt).ok()
}

/// Lit l'ancien `blocks.json` (format 1, ids de blocs).
fn read_legacy_blocks_at(base: &Path) -> Vec<[i64; 4]> {
    std::fs::read_to_string(blocks_path_at(base))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<[i64; 4]>>(&t).ok())
        .unwrap_or_default()
}

/// Charge les états d'un dossier de dimension (format 2, sinon migration
/// format 1 → états par défaut).
fn load_states_from(base: &Path) -> Vec<[i64; 4]> {
    if let Some(states) = read_states_file_at(base) {
        return states;
    }
    read_legacy_blocks_at(base)
        .into_iter()
        .map(|[x, y, z, block]| [x, y, z, default_state(block as u16) as i64])
        .collect()
}

fn write_states_to(base: &Path, states: &[[i64; 4]]) {
    let file = StatesFile {
        format: 2,
        blocks: states.to_vec(),
    };
    if let Ok(t) = serde_json::to_string(&file) {
        if let Some(parent) = base.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::create_dir_all(base);
        let _ = write_atomic(&states_path_at(base), &t);
    }
}

/// Charge les **états** modifiés d'une dimension : `states.json` (format 2)
/// s'il existe, sinon migration de `blocks.json` (ids de blocs → états par
/// défaut). Un dossier absent (Nether jamais visité) donne une liste vide.
pub fn load_states_dim(dir: &str, dim: Dimension) -> Vec<[i64; 4]> {
    load_states_from(&dimension_path(dir, dim))
}

/// Écrit les **états** modifiés d'une dimension (`states.json`, format 2).
pub fn write_states_dim(dir: &str, dim: Dimension, states: &[[i64; 4]]) {
    write_states_to(&dimension_path(dir, dim), states);
}

/// Charge les **blocs** modifiés d'une dimension (niveau bloc, compatibilité).
pub fn load_blocks_dim(dir: &str, dim: Dimension) -> Vec<[i64; 4]> {
    load_states_dim(dir, dim)
        .into_iter()
        .map(|[x, y, z, state]| [x, y, z, block_of_state(state as u16) as i64])
        .collect()
}

/// Écrit les blocs modifiés d'une dimension (convertis en états par défaut).
pub fn write_blocks_dim(dir: &str, dim: Dimension, blocks: &[[i64; 4]]) {
    let states: Vec<[i64; 4]> = blocks
        .iter()
        .map(|&[x, y, z, block]| [x, y, z, default_state(block as u16) as i64])
        .collect();
    write_states_dim(dir, dim, &states);
}

/// Charge les **états** modifiés de l'Overworld (`states.json` racine du
/// monde, format 2 ; sinon migration de `blocks.json`).
pub fn load_states(dir: &str) -> Vec<[i64; 4]> {
    load_states_in(&saves_root(), dir)
}

fn load_states_in(root: &Path, dir: &str) -> Vec<[i64; 4]> {
    load_states_from(&root.join(dir))
}

/// Écrit les **états** modifiés de l'Overworld (`states.json`, format 2).
pub fn write_states(dir: &str, states: &[[i64; 4]]) {
    write_states_in(&saves_root(), dir, states);
}

fn write_states_in(root: &Path, dir: &str, states: &[[i64; 4]]) {
    write_states_to(&root.join(dir), states);
}

/// Charge les **blocs** modifiés de l'Overworld (niveau bloc, compatibilité) :
/// chaque état est ramené à son ID de bloc.
pub fn load_blocks(dir: &str) -> Vec<[i64; 4]> {
    load_blocks_in(&saves_root(), dir)
}

fn load_blocks_in(root: &Path, dir: &str) -> Vec<[i64; 4]> {
    load_states_in(root, dir)
        .into_iter()
        .map(|[x, y, z, state]| [x, y, z, block_of_state(state as u16) as i64])
        .collect()
}

/// Écrit les blocs modifiés d'un monde : convertis en états par défaut et
/// enregistrés au format 2 (`states.json`).
pub fn write_blocks(dir: &str, blocks: &[[i64; 4]]) {
    let states: Vec<[i64; 4]> = blocks
        .iter()
        .map(|&[x, y, z, block]| [x, y, z, default_state(block as u16) as i64])
        .collect();
    write_states(dir, &states);
}

// ─────────────────────── Cache de lumière (`light.bin`) ─────────────────────
//
// La lumière n'est pas stockée dans `states.json` (elle est dérivée des états
// et du level). Recalculer 6 000 chunks au démarrage coûte ~150 s ; le cache
// `light.bin` (zlib, un blob compressé par chunk) rend le chargement chaud
// quasi gratuit. Format **versionné** et **auto-invalidant** :
//
//   magic `MCRLGT01` (8) | version u32 | empreinte u64 | count u32
//   count × { cx i32, cz i32, comp_len u32, raw_len u32 }
//   puis les blobs zlib concaténés (un par chunk, dans l'ordre de l'index).
//
// L'empreinte (FNV-1a 64) couvre la graine, la dimension, le type de monde,
// `generateStructures` et l'intégralité de `states.json` trié : toute
// modification d'état ou du level invalide le cache (recalcul complet).

/// Nom du fichier de cache de lumière dans le dossier d'une dimension.
pub const LIGHT_CACHE_FILE: &str = "light.bin";
const LIGHT_CACHE_MAGIC: &[u8; 8] = b"MCRLGT01";
/// Version 1 : entrée d'index `{cx, cz, comp_len, raw_len}` (16 o).
/// Version 2 : ajoute `revision u64` (24 o) pour réutiliser les blobs des
/// chunks dont la lumière n'a pas changé (sauvegarde incrémentale).
const LIGHT_CACHE_VERSION: u32 = 2;
/// Version historique relue (révision 0 : aucun blob réutilisable mais le
/// contenu reste valide).
const LIGHT_CACHE_VERSION_V1: u32 = 1;

/// FNV-1a 64 bits (stable, sans dépendance).
fn fnv1a64(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

/// Empreinte d'identité d'un cache de lumière : graine, dimension, type de
/// monde, structures et **états modifiés** (triés pour être indépendants de
/// l'ordre d'écriture). Toute différence ⇒ cache rejeté.
pub fn light_cache_fingerprint(
    seed: i64,
    world_type: usize,
    generate_structures: bool,
    dim: Dimension,
    states: &[[i64; 4]],
) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    fnv1a64(&mut h, &seed.to_le_bytes());
    fnv1a64(&mut h, &(world_type as u64).to_le_bytes());
    fnv1a64(&mut h, &[generate_structures as u8]);
    fnv1a64(&mut h, dim.dir_name().as_bytes());
    let mut sorted: Vec<[i64; 4]> = states.to_vec();
    sorted.sort_unstable();
    fnv1a64(&mut h, &(sorted.len() as u64).to_le_bytes());
    for s in &sorted {
        for v in s {
            fnv1a64(&mut h, &v.to_le_bytes());
        }
    }
    h
}

/// Index immuable d'un cache de lumière : les blobs restent compressés en
/// mémoire et ne sont décompressés qu'au moment d'appliquer le chunk.
pub struct LightCache {
    /// Empreinte de l'état du monde ayant produit le cache.
    pub fingerprint: u64,
    /// `(offset, longueur compressée, révision de lumière du chunk)`.
    index: HashMap<(i32, i32), (u32, u32, u64)>,
    data: Vec<u8>,
}

impl LightCache {
    /// Nombre de chunks présents dans le cache.
    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    /// Lumière packée d'un chunk (98 304 octets), décompressée à la demande.
    /// `None` si absent ou corrompu (le chunk sera simplement recalculé).
    pub fn chunk(&self, key: (i32, i32)) -> Option<Vec<u8>> {
        self.chunk_with_revision(key).map(|(light, _)| light)
    }
    /// Comme [`LightCache::chunk`], avec la révision de lumière enregistrée
    /// lors de l'écriture du cache.
    pub fn chunk_with_revision(&self, key: (i32, i32)) -> Option<(Vec<u8>, u64)> {
        let &(off, comp_len, revision) = self.index.get(&key)?;
        let start = off as usize;
        let end = start.checked_add(comp_len as usize)?;
        let slice = self.data.get(start..end)?;
        let mut out = Vec::new();
        let mut dec = flate2::read::ZlibDecoder::new(slice);
        std::io::Read::read_to_end(&mut dec, &mut out).ok()?;
        if out.len() == crate::world::chunk::Chunk::block_count() {
            Some((out, revision))
        } else {
            None
        }
    }
    /// Blob zlib brut d'un chunk (pour réutilisation sans recompression) et
    /// sa révision de lumière.
    pub fn compressed_chunk(&self, key: (i32, i32)) -> Option<(u64, &[u8])> {
        let &(off, comp_len, revision) = self.index.get(&key)?;
        let start = off as usize;
        let end = start.checked_add(comp_len as usize)?;
        self.data.get(start..end).map(|slice| (revision, slice))
    }
}

/// Chemin du cache de lumière d'une dimension.
pub fn light_cache_path_at(base: &Path) -> PathBuf {
    base.join(LIGHT_CACHE_FILE)
}

/// Lit un cache de lumière sans vérifier l'empreinte (pour réutiliser les
/// blobs des chunks inchangés lors d'une sauvegarde incrémentale). `None` si
/// absent, d'une version inconnue ou mal formé.
pub fn load_light_cache_unchecked_at(base: &Path) -> Option<LightCache> {
    let bytes = std::fs::read(light_cache_path_at(base)).ok()?;
    if bytes.len() < 24 || &bytes[..8] != LIGHT_CACHE_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if version != LIGHT_CACHE_VERSION && version != LIGHT_CACHE_VERSION_V1 {
        return None;
    }
    let fp = u64::from_le_bytes(bytes[12..20].try_into().ok()?);
    let count = u32::from_le_bytes(bytes[20..24].try_into().ok()?) as usize;
    let entry_size = if version == LIGHT_CACHE_VERSION_V1 { 16 } else { 24 };
    let index_end = 24usize.checked_add(count.checked_mul(entry_size)?)?;
    if index_end > bytes.len() {
        return None;
    }
    let mut index = HashMap::with_capacity(count);
    let mut off = 0u32;
    for i in 0..count {
        let p = 24 + i * entry_size;
        let cx = i32::from_le_bytes(bytes[p..p + 4].try_into().ok()?);
        let cz = i32::from_le_bytes(bytes[p + 4..p + 8].try_into().ok()?);
        let comp_len = u32::from_le_bytes(bytes[p + 8..p + 12].try_into().ok()?);
        let raw_len = u32::from_le_bytes(bytes[p + 12..p + 16].try_into().ok()?);
        if raw_len as usize != crate::world::chunk::Chunk::block_count() {
            return None;
        }
        let revision = if version == LIGHT_CACHE_VERSION_V1 {
            0
        } else {
            u64::from_le_bytes(bytes[p + 16..p + 24].try_into().ok()?)
        };
        index.insert((cx, cz), (off, comp_len, revision));
        off = off.checked_add(comp_len)?;
    }
    if index_end.checked_add(off as usize)? > bytes.len() {
        return None;
    }
    Some(LightCache {
        fingerprint: fp,
        index,
        data: bytes[index_end..].to_vec(),
    })
}

/// Lit et valide le cache de lumière d'un dossier de dimension. `None` si le
/// fichier est absent, d'une autre version, ou si l'empreinte ne correspond
/// pas au monde courant (cache invalidé).
pub fn load_light_cache_at(base: &Path, fingerprint: u64) -> Option<LightCache> {
    let cache = load_light_cache_unchecked_at(base)?;
    if cache.fingerprint != fingerprint {
        return None;
    }
    Some(cache)
}

/// Cache de lumière d'une dimension (`saves/<dir>/…`).
pub fn load_light_cache(dir: &str, dim: Dimension, fingerprint: u64) -> Option<LightCache> {
    load_light_cache_at(&dimension_path(dir, dim), fingerprint)
}

/// Cache de lumière d'une dimension sans validation d'empreinte (réutilisation
/// des blobs inchangés à la sauvegarde).
pub fn load_light_cache_unchecked(dir: &str, dim: Dimension) -> Option<LightCache> {
    load_light_cache_unchecked_at(&dimension_path(dir, dim))
}

/// Constructeur incrémental du cache : les chunks sont compressés au fil de
/// l'eau (pas de copie globale des 600 Mo de lumière).
pub struct LightCacheWriter {
    fingerprint: u64,
    /// `(cx, cz, longueur_compressée, révision)` — les blobs sont concaténés
    /// dans cet ordre, l'offset est donc cumulatif (calculé à la lecture).
    index: Vec<(i32, i32, u32, u64)>,
    data: Vec<u8>,
    /// Blobs réutilisés tels quels (sans recompression) depuis le cache
    /// précédent (diagnostic/tests).
    reused: usize,
}

impl LightCacheWriter {
    pub fn new(fingerprint: u64) -> Self {
        Self {
            fingerprint,
            index: Vec::new(),
            data: Vec::new(),
            reused: 0,
        }
    }

    /// Ajoute la lumière packée d'un chunk (`VOXEL_COUNT` octets) avec une
    /// révision de lumière nulle.
    pub fn add(&mut self, key: (i32, i32), light: &[u8]) {
        self.add_with_revision(key, light, 0);
    }

    /// Ajoute la lumière packée d'un chunk (`VOXEL_COUNT` octets) et sa
    /// révision (`Chunk::light_revision`).
    pub fn add_with_revision(&mut self, key: (i32, i32), light: &[u8], revision: u64) {
        if light.len() != crate::world::chunk::Chunk::block_count() {
            return;
        }
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        if std::io::Write::write_all(&mut enc, light).is_err() {
            return;
        }
        let Ok(comp) = enc.finish() else { return };
        let comp_len = comp.len() as u32;
        self.data.extend_from_slice(&comp);
        self.index.push((key.0, key.1, comp_len, revision));
    }

    /// Ajoute un blob zlib déjà compressé (réutilisation d'un chunk dont la
    /// révision de lumière n'a pas changé : aucune recompression).
    pub fn add_precompressed(&mut self, key: (i32, i32), comp: &[u8], revision: u64) {
        if comp.is_empty() {
            return;
        }
        let comp_len = comp.len() as u32;
        self.data.extend_from_slice(comp);
        self.index.push((key.0, key.1, comp_len, revision));
        self.reused += 1;
    }

    /// Nombre de blobs réutilisés sans recompression.
    pub fn reused(&self) -> usize {
        self.reused
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Sérialise (header + index + blobs) et écrit de façon atomique
    /// (`light.bin.tmp` puis rename). Renvoie la taille du fichier.
    pub fn write_at(self, base: &Path) -> std::io::Result<usize> {
        let mut out = Vec::with_capacity(24 + self.index.len() * 24 + self.data.len());
        out.extend_from_slice(LIGHT_CACHE_MAGIC);
        out.extend_from_slice(&LIGHT_CACHE_VERSION.to_le_bytes());
        out.extend_from_slice(&self.fingerprint.to_le_bytes());
        out.extend_from_slice(&(self.index.len() as u32).to_le_bytes());
        for &(cx, cz, comp_len, revision) in &self.index {
            out.extend_from_slice(&cx.to_le_bytes());
            out.extend_from_slice(&cz.to_le_bytes());
            out.extend_from_slice(&comp_len.to_le_bytes());
            out.extend_from_slice(
                &(crate::world::chunk::Chunk::block_count() as u32).to_le_bytes(),
            );
            out.extend_from_slice(&revision.to_le_bytes());
        }
        out.extend_from_slice(&self.data);
        std::fs::create_dir_all(base)?;
        let path = light_cache_path_at(base);
        let tmp = base.join(format!("{LIGHT_CACHE_FILE}.tmp"));
        std::fs::write(&tmp, &out)?;
        match std::fs::rename(&tmp, &path) {
            Ok(()) => Ok(out.len()),
            Err(e) => {
                // Windows : remplacement atomique via suppression préalable.
                if cfg!(windows) && path.exists() {
                    let _ = std::fs::remove_file(&path);
                    if std::fs::rename(&tmp, &path).is_ok() {
                        return Ok(out.len());
                    }
                }
                let _ = std::fs::remove_file(&tmp);
                Err(e)
            }
        }
    }
}

// ─────────────────────── Block entities (`block_entities.json`) ──────────────
//
// Format 1 : `{"format": 1, "block_entities": [{pos, kind, slots, data, metas, …}, …]}`.
// `slots[i]` est `null` (slot vide) ou `{"id", "count", "item",
// "damage"?, "meta"?}` — l'index du tableau est l'index du slot ; `data` porte
// les compteurs propres au type (`lit_time`, `cooking_progress`, `cooldown`,
// `powered`, `double`…). `metas[i]` reste la table latérale historique
// (`SavedItemMeta`) en miroir ; `slots[i].meta` (inline) prime à la lecture.
// `extra.lock_key` porte le `LockCode` d'un conteneur (absent/vide = `NO_LOCK`).
//
// **Migration** : un fichier absent (ou illisible) donne une liste vide —
// jamais d'erreur, les mondes d'avant les block entities restent lisibles.

/// Pile sauvegardée d'un slot de block entity.
///
/// Champs ajoutés (rétrocompatibles, absents des anciens fichiers) :
///   · `damage` : durabilité `Damage` de la pile (`None` = 0 / absent) ;
///   · `meta` : métadonnées complètes (`SavedItemMeta`), source prioritaire
///     sur la table latérale historique `SavedBlockEntity.metas`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SavedStack {
    /// Id de bloc, ou id d'item pur quand `item` est vrai.
    pub id: u16,
    pub count: u8,
    /// `true` si `id` est un id d'item (`items.json`, cf. `ItemStack.item`).
    #[serde(default)]
    pub item: bool,
    /// Durabilité `Damage` de la pile (absent = 0 / ancien format).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<u16>,
    /// Métadonnées d'item complètes (`ItemMeta` : enchantements, nom,
    /// durabilité, trim, compound NBT inconnu). Prioritaire sur
    /// `SavedBlockEntity.metas[i]` à la lecture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<SavedItemMeta>,
}

impl SavedStack {
    /// Construit la pile persistée d'une pile moteur (`None` si vide), en
    /// conservant `meta` et le compound brut `raw` s'ils sont fournis.
    ///
    /// La durabilité écrite dans `damage` est alignée sur `meta.damage` (la
    /// métadonnée gagne si elle existe), sinon sur `stack.damage`.
    pub fn from_stack_with_meta(
        stack: crate::inventory::ItemStack,
        meta: Option<&crate::minecraft_data::ItemMeta>,
        raw: Option<&Tag>,
    ) -> Option<Self> {
        if stack.is_empty() {
            return None;
        }
        let raw_present = raw
            .and_then(Tag::as_compound)
            .is_some_and(|entries| !entries.is_empty());
        let mut effective = meta.cloned().unwrap_or_default();
        if effective.damage == 0 && stack.damage != 0 {
            effective.damage = stack.damage as i32;
        }
        let has_meta = meta.is_some_and(|m| !m.is_empty()) || raw_present;
        let damage = if meta.is_some() || raw_present {
            effective.damage.clamp(0, u16::MAX as i32) as u16
        } else {
            stack.damage
        };
        Some(Self {
            id: stack.id,
            count: stack.count,
            item: stack.item,
            damage: (damage != 0).then_some(damage),
            meta: has_meta.then(|| SavedItemMeta::from_meta_preserving(&effective, raw)),
        })
    }

    /// Variante sans métadonnées latérales (durabilité seule).
    pub fn from_stack(stack: crate::inventory::ItemStack) -> Option<Self> {
        Self::from_stack_with_meta(stack, None, None)
    }

    /// Durabilité effective : `damage` inline prioritaire, sinon `Damage` de
    /// `meta` (compound NBT complet prioritaire sur le champ en clair).
    pub fn damage_value(&self) -> u16 {
        if let Some(damage) = self.damage {
            damage
        } else if let Some(meta) = &self.meta {
            meta.to_meta().damage.clamp(0, u16::MAX as i32) as u16
        } else {
            0
        }
    }

    /// Pile moteur correspondante (`EMPTY` si compte nul / id d'air).
    pub fn to_stack(&self) -> crate::inventory::ItemStack {
        if self.count == 0 || self.id == crate::world::chunk::BLOCK_AIR {
            return crate::inventory::ItemStack::EMPTY;
        }
        crate::inventory::ItemStack {
            id: self.id,
            count: self.count,
            item: self.item,
            damage: self.damage_value(),
        }
    }

    /// Métadonnées relues (`None` si absentes), réalignées sur le `damage`
    /// inline s'il est présent.
    pub fn to_meta(&self) -> Option<crate::minecraft_data::ItemMeta> {
        let mut meta = self.meta.as_ref()?.to_meta();
        if let Some(damage) = self.damage {
            meta.damage = damage as i32;
        }
        Some(meta)
    }
}

/// Un block entity persisté (`block_entities.json`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct SavedBlockEntity {
    /// Position du bloc `[x, y, z]`.
    pub pos: [i64; 3],
    /// `"chest"`, `"hopper"` ou `"furnace"` (type inconnu → entrée ignorée).
    pub kind: String,
    /// Un slot par index (`null` = vide) ; absent = tous vides.
    #[serde(default)]
    pub slots: Vec<Option<SavedStack>>,
    /// Compteurs propres au type (absents = défauts du type).
    #[serde(default)]
    pub data: HashMap<String, i64>,
    /// Métadonnées d'item par slot (`ItemMeta` : enchantements, nom, dégâts,
    /// trim, incassable), indexées comme `slots`. Absent = aucune métadonnée.
    /// Miroir rétrocompatible : à la lecture, `slots[i].meta` est prioritaire.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub metas: Vec<Option<SavedItemMeta>>,
    /// Champs JSON inconnus d'une version future : conservés à l'aller-retour.
    /// Contient aussi `lock_key` (`LockCode.key`, absent/vide = `NO_LOCK`) pour
    /// les conteneurs dont l'état runtime ne porte pas le verrou.
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Métadonnée effective d'un slot à partir des entrées inline (`slots[i].meta`)
/// et de l'ancienne table latérale (`metas[i]`). Priorité : `slots[i].meta`
/// d'abord, `metas[i]` en repli ; `slots[i].damage` réaligne ensuite la
/// durabilité (champ en clair + compound NBT) pour rester cohérent.
pub fn effective_saved_meta_at(
    slots: &[Option<SavedStack>],
    legacy_metas: &[Option<SavedItemMeta>],
    slot: usize,
) -> Option<SavedItemMeta> {
    let inline = slots.get(slot).and_then(Option::as_ref);
    let mut meta = match inline.and_then(|s| s.meta.as_ref()) {
        Some(meta) => meta.clone(),
        None => legacy_metas.get(slot).and_then(|m| m.as_ref())?.clone(),
    };
    if let Some(damage) = inline.and_then(|s| s.damage) {
        meta.set_damage(damage);
    }
    Some(meta)
}

impl SavedBlockEntity {
    /// Entrée de slot inline (`slots[slot]`), `None` si vide/absent.
    pub fn inline_stack(&self, slot: usize) -> Option<&SavedStack> {
        self.slots.get(slot).and_then(Option::as_ref)
    }

    /// Métadonnée effective d'un slot :
    ///   1. `slots[slot].meta` (nouveau format, prioritaire) ;
    ///   2. `metas[slot]` (ancien format, rétrocompatible).
    ///
    /// Si `slots[slot].damage` est présent, la durabilité de la métadonnée
    /// (champ en clair et compound NBT) est réalignée dessus pour ne jamais
    /// laisser deux sources incohérentes.
    pub fn effective_meta_at(&self, slot: usize) -> Option<SavedItemMeta> {
        effective_saved_meta_at(&self.slots, &self.metas, slot)
    }

    /// Durabilité effective d'un slot : `slots[slot].damage` prioritaire, puis
    /// la métadonnée effective (inline ou ancienne `metas`), sinon 0.
    pub fn slot_damage_at(&self, slot: usize) -> u16 {
        if let Some(damage) = self.inline_stack(slot).and_then(|s| s.damage) {
            return damage;
        }
        self.effective_meta_at(slot)
            .map(|meta| meta.to_meta().damage.clamp(0, u16::MAX as i32) as u16)
            .unwrap_or(0)
    }
}

/// Métadonnées d'item persistées (`ItemMeta` + champs NBT inconnus).
///
/// Les champs connus sont écrits en clair (JSON lisible, compatible avec
/// `minecraft_data::ItemMeta`) ; `nbt` conserve le **compound NBT complet**
/// encodé en hexadécimal, ce qui préserve les champs non modélisés (`lore`,
/// `AttributeModifiers`, `CustomModelData`…) à l'aller-retour.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct SavedItemMeta {
    /// `(id court, niveau)` des enchantements.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enchantments: Vec<(String, i32)>,
    /// Nom personnalisé (`display.Name`, texte brut du composant).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    /// Dégâts accumulés (`Damage`).
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub damage: i32,
    /// Pénalité de travail (`RepairCost`).
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub repair_cost: i32,
    /// Ornementation (`Trim`) : `(pattern, material)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<(String, String)>,
    /// `Unbreakable`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unbreakable: bool,
    /// Compound NBT complet (hex) : préserve les champs inconnus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nbt: Option<String>,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl SavedItemMeta {
    /// Convertit un `ItemMeta` en forme persistée (champs connus + NBT).
    pub fn from_meta(meta: &crate::minecraft_data::ItemMeta) -> Self {
        Self::from_meta_preserving(meta, None)
    }

    /// Variante qui repart d'un compound NBT existant : les champs connus sont
    /// réécrits et les champs inconnus conservés (`ItemMeta::write_to_nbt`).
    pub fn from_meta_preserving(
        meta: &crate::minecraft_data::ItemMeta,
        base: Option<&Tag>,
    ) -> Self {
        let tag = match base {
            Some(base) => meta.to_nbt_preserving(base),
            None => meta.to_nbt(),
        };
        Self {
            enchantments: meta
                .enchantments
                .iter()
                .map(|e| (e.id.clone(), e.level))
                .collect(),
            custom_name: meta.custom_name.clone(),
            damage: meta.damage,
            repair_cost: meta.repair_cost,
            trim: meta
                .trim
                .as_ref()
                .map(|t| (t.pattern.clone(), t.material.clone())),
            unbreakable: meta.unbreakable,
            nbt: Some(hex_encode(&nbt::write(&nbt::Root::new(tag)))),
        }
    }

    /// Relit le compound NBT préservé (`None` si absent/illisible).
    pub fn raw_tag(&self) -> Option<Tag> {
        let bytes = hex_decode(self.nbt.as_deref()?)?;
        nbt::parse(&bytes).ok().map(|root| root.tag)
    }

    /// Aligne la durabilité (`Damage`) dans le champ en clair **et** dans le
    /// compound NBT complet (s'il est présent) pour garder une seule source.
    pub fn set_damage(&mut self, damage: u16) {
        let damage_i32 = damage as i32;
        self.damage = damage_i32;
        let Some(mut tag) = self.raw_tag() else {
            return;
        };
        if tag.as_compound().is_none() {
            return;
        }
        let current = tag.get("Damage").and_then(Tag::as_i32);
        let expected = (damage_i32 != 0).then_some(damage_i32);
        if current == expected {
            return;
        }
        if damage_i32 != 0 {
            tag.set("Damage", Tag::Int(damage_i32));
        } else {
            tag.remove("Damage");
        }
        self.nbt = Some(hex_encode(&nbt::write(&nbt::Root::new(tag))));
    }

    /// Reconstruit le `ItemMeta` : le NBT complet prime (champs inconnus
    /// ignorés par `from_nbt`), puis les champs en clair servent de repli.
    pub fn to_meta(&self) -> crate::minecraft_data::ItemMeta {
        let mut meta = match self.raw_tag() {
            Some(tag) if tag.as_compound().is_some() => {
                crate::minecraft_data::ItemMeta::from_nbt(&tag)
            }
            _ => crate::minecraft_data::ItemMeta::default(),
        };
        if meta.enchantments.is_empty() && !self.enchantments.is_empty() {
            meta.enchantments = self
                .enchantments
                .iter()
                .map(|(id, level)| crate::minecraft_data::EnchantmentInstance::new(id, *level))
                .collect();
        }
        if meta.custom_name.is_none() {
            meta.custom_name = self.custom_name.clone();
        }
        if meta.damage == 0 {
            meta.damage = self.damage;
        }
        if meta.repair_cost == 0 {
            meta.repair_cost = self.repair_cost;
        }
        if meta.trim.is_none() {
            meta.trim =
                self.trim
                    .as_ref()
                    .map(|(pattern, material)| crate::minecraft_data::ArmorTrim {
                        pattern: pattern.clone(),
                        material: material.clone(),
                    });
        }
        meta.unbreakable |= self.unbreakable;
        meta
    }
}

/// Encode des octets en hexadécimal minuscule (sans dépendance externe).
fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Décode une chaîne hexadécimale (`None` si longueur impaire ou caractère
/// invalide).
fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Some(out)
}

/// Format 1 de `block_entities.json`.
#[derive(Serialize, Deserialize)]
struct BlockEntitiesFile {
    #[serde(default = "default_format_1")]
    format: u32,
    #[serde(default)]
    block_entities: Vec<SavedBlockEntity>,
}

fn default_format_1() -> u32 {
    1
}

/// Chemin du fichier des block entities d'un dossier de dimension.
fn block_entities_path_at(base: &Path) -> PathBuf {
    base.join("block_entities.json")
}

/// Lit les block entities d'un dossier de dimension : `block_entities.json`
/// (format 1, ou tableau brut toléré). Fichier absent ou illisible → vide.
fn load_block_entities_from(base: &Path) -> Vec<SavedBlockEntity> {
    let Ok(txt) = std::fs::read_to_string(block_entities_path_at(base)) else {
        return Vec::new();
    };
    if let Ok(file) = serde_json::from_str::<BlockEntitiesFile>(&txt) {
        return file.block_entities;
    }
    serde_json::from_str::<Vec<SavedBlockEntity>>(&txt).unwrap_or_default()
}

fn write_block_entities_to(base: &Path, list: &[SavedBlockEntity]) {
    let file = BlockEntitiesFile {
        format: 1,
        block_entities: list.to_vec(),
    };
    if let Ok(t) = serde_json::to_string(&file) {
        if let Some(parent) = base.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::create_dir_all(base);
        let _ = write_atomic(&block_entities_path_at(base), &t);
    }
}

/// Lit les block entities d'une dimension (`block_entities.json`, format 1).
pub fn load_block_entities_dim(dir: &str, dim: Dimension) -> Vec<SavedBlockEntity> {
    load_block_entities_from(&dimension_path(dir, dim))
}

/// Écrit les block entities d'une dimension (`block_entities.json`, format 1).
pub fn write_block_entities_dim(dir: &str, dim: Dimension, list: &[SavedBlockEntity]) {
    write_block_entities_to(&dimension_path(dir, dim), list);
}

/// Lit les block entities de l'Overworld (racine du monde).
pub fn load_block_entities(dir: &str) -> Vec<SavedBlockEntity> {
    load_block_entities_in(&saves_root(), dir)
}

fn load_block_entities_in(root: &Path, dir: &str) -> Vec<SavedBlockEntity> {
    load_block_entities_from(&root.join(dir))
}

/// Écrit les block entities de l'Overworld (`block_entities.json`, format 1).
pub fn write_block_entities(dir: &str, list: &[SavedBlockEntity]) {
    write_block_entities_in(&saves_root(), dir, list);
}

fn write_block_entities_in(root: &Path, dir: &str, list: &[SavedBlockEntity]) {
    write_block_entities_to(&root.join(dir), list);
}

// ─────────────── Entités dynamiques (`entities.json`, format 1) ──────────────
//
// Format 1 : `{"format": 1, "mobs": [...], "items": [...], "boats": [...],
// "minecarts": [...], "bosses": [...], "primed_tnt": [...], "xp_orbs": [...],
// "falling_blocks": [...], "raids": {...}, "fishing": {...}}`.
//
// **Monde natif uniquement** : les mondes Java utilisent l'export Anvil
// (`level.dat`/région) et ces sidecars ne sont jamais lus ni écrits pour eux.
// Fichier absent/illisible → état vide (mondes d'avant cette fonctionnalité
// toujours lisibles). Écriture atomique (`.json.tmp` → rename).
//
// Champs inconnus : chaque enregistrement porte un `extra` (`serde(flatten)`)
// et l'écriture fusionne les clés inconnues de l'ancien fichier (niveau
// supérieur et par enregistrement, identifié par `kind`/uuid) pour ne jamais
// perdre un champ d'une version future.

/// Un vecteur 3D sérialisé (`f32`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct SavedVec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl SavedVec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn from_vec(v: cgmath::Vector3<f32>) -> Self {
        Self::new(v.x, v.y, v.z)
    }

    pub fn to_vec(self) -> cgmath::Vector3<f32> {
        cgmath::Vector3::new(self.x, self.y, self.z)
    }
}

/// Variantes d'apparence d'un mob (toutes optionnelles).
///
/// Les valeurs sont les noms `Debug` stables des énumérations de
/// `render::entity::variants` ; une valeur inconnue est ignorée au chargement
/// (le rendu garde la texture de famille) au lieu de faire échouer le monde.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedMobVariants {
    pub cat: Option<String>,
    pub cat_collar: Option<String>,
    pub horse_color: Option<String>,
    pub horse_marking: Option<String>,
    pub horse_armor: Option<String>,
    pub sheep_color: Option<String>,
    pub sheep_sheared: Option<bool>,
    pub parrot: Option<String>,
    pub villager_type: Option<String>,
    pub villager_profession: Option<String>,
    pub villager_level: Option<String>,
    pub axolotl: Option<String>,
    pub tropical_fish: Option<SavedTropicalFish>,
    pub fox: Option<String>,
    pub fox_sleeping: Option<bool>,
    pub rabbit: Option<String>,
    pub llama_color: Option<String>,
    pub llama_decor: Option<String>,
    pub llama_trader: Option<bool>,
    pub wolf_collar: Option<String>,
    pub mooshroom: Option<String>,
    /// `MushroomCow.effect` : id numérique `MobEffect` (`EffectId` NBT).
    pub mooshroom_effect_id: Option<i32>,
    /// `MushroomCow.effectDuration` en ticks (`EffectDuration` NBT).
    pub mooshroom_effect_duration: Option<i32>,
    pub snow_golem_pumpkin: Option<bool>,
    /// Panda : gènes `MainGene`/`HiddenGene` (noms Vanilla).
    pub panda_main_gene: Option<String>,
    pub panda_hidden_gene: Option<String>,
    /// Grenouille : `Frog.Variant` (`temperate`/`cold`/`warm`).
    pub frog: Option<String>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Poisson tropical persisté (forme + motif + couleurs).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedTropicalFish {
    pub shape: String,
    pub pattern: String,
    pub base_color: String,
    pub pattern_color: String,
}

/// État du dauphin persisté (`Dolphin.addAdditionalSaveData`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedDolphin {
    pub moistness: i32,
    pub got_fish: bool,
    pub treasure_pos: [i32; 3],
}

/// État villageois persisté (métier, niveau, XP, réservations POI).
///
/// Les `offers` ne sont pas écrites : elles sont **déterministes** à partir de
/// `(profession, level, seed)` et sont régénérées par `trades_for` ; seuls les
/// compteurs `uses` (utilisations déjà consommées) sont conservés.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedVillager {
    pub profession: String,
    pub level: u8,
    pub xp: u32,
    pub seed: u64,
    pub uses: Vec<u32>,
    pub home: Option<[i32; 3]>,
    pub job_site: Option<[i32; 3]>,
    pub meeting: Option<[i32; 3]>,
    pub anchor: SavedVec3,
    pub activity: String,
    pub target: Option<SavedVec3>,
    pub target_ticks: i32,
    pub wander_pause: i32,
    pub night: bool,
    pub sleeping: bool,
    pub biome: Option<String>,
    pub villager_type: String,
    /// `Gossips` complet encodé en NBT hexadécimal (`GossipContainer.store`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gossips_nbt: Option<String>,
    /// `Offers` complet (`MerchantOffers.createTag`) en NBT hexadécimal :
    /// préserve les offres exactes (usages, prix, tags d'item inconnus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offers_nbt: Option<String>,
    /// `Villager.lastGossipDecayTime` / `lastGossipTime` / horloge de jeu.
    pub last_gossip_decay_time: i64,
    pub last_gossip_time: i64,
    pub game_time: i64,
    /// `AbstractVillager.lastRestockGameTime` / `numberOfRestocksToday` /
    /// `lastRestockCheckDayTime` (`Villager.restock`).
    pub last_restock_game_time: i64,
    pub number_of_restocks_today: i32,
    pub last_restock_check_day_time: i64,
    /// `Villager.updateMerchantTimer` et le drapeau de montée de niveau.
    pub update_merchant_timer: i32,
    pub increase_profession_level_on_update: bool,
    /// `Villager.foodLevel` (NBT `FoodLevel`, octet) : points digérés.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub food_level: i32,
    /// `AbstractVillager.inventory` (8 slots).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inventory: Vec<SavedVehicleStack>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// État de tortue persisté (`Turtle` : `HasEgg`, `HomePos`, `TravelPos`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedTurtle {
    pub has_egg: bool,
    pub home_pos: [i32; 3],
    pub travel_pos: [i32; 3],
}

/// État Shulker persisté (`AttachFace`, `Peek`, `Color` — `Shulker.java:158-176`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedShulker {
    /// Face d'attache (`down`/`up`/`north`/`south`/`west`/`east`).
    pub attach_face: String,
    /// `DATA_PEEK_ID` (0..=100).
    pub raw_peek: i32,
    /// Couleur `DyeColor` (`None` = incolore, byte 16 en NBT Java).
    pub color: Option<String>,
}

/// Laisse persistée (`Mob.leash`, NBT `Leash` : UUID joueur/mob ou nœud).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedLeash {
    /// `Leash.UUID` (UUID Java en quatre entiers) pour un joueur ou un mob.
    pub uuid: Option<[i32; 4]>,
    /// Uid moteur du mob support (`Some` = `LeashHolder::Mob`, `None` +
    /// `uuid` = joueur).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mob_uid: Option<u64>,
    /// `Leash.X/Y/Z` en coordonnées **moteur** (`Y` monde + 64) si c'est un
    /// nœud de clôture.
    pub pos: Option<[i32; 3]>,
}

/// Un emplacement d'équipement de mob persisté (`ArmorItems`/`HandItems`).
///
/// `meta` porte les métadonnées connues (`ItemMeta`) ; `raw` le compound
/// `ItemStack` Java complet en NBT hexadécimal (champs inconnus préservés) ;
/// `damage` la durabilité restante.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedEquipmentSlot {
    pub id: u16,
    pub count: u8,
    pub item: bool,
    pub damage: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<SavedItemMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

/// Un mob persisté.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedMob {
    pub kind: String,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub yaw: f32,
    pub head_yaw: f32,
    pub head_pitch: f32,
    pub health: f32,
    pub on_ground: bool,
    pub baby: bool,
    pub baby_age: i32,
    /// `Tadpole.Age` (0..24000) ; 0 pour les autres espèces/anciens saves.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub tadpole_age: i32,
    /// `Bucketable.fromBucket()` (NBT `FromBucket`) — poissons, axolotl,
    /// têtard (toujours vrai).
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_bucket: bool,
    pub age_ticks: i32,
    pub size: i32,
    pub rng: u32,
    pub in_love: i32,
    pub breed_cooldown: i32,
    /// `Animal.loveCause` (UUID Java) et `AgeableMob.forcedAge`.
    pub love_cause: Option<[i32; 4]>,
    pub forced_age: i32,
    /// `Fox.Trusted` (Fox.java:369-376) : UUID Java des joueurs de confiance
    /// (au plus deux), ajoutés à la reproduction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fox_trusted: Vec<[i32; 4]>,
    /// `TamableAnimal` (loup/chat/perroquet) : `Tame`/`Owner`/`Sitting`.
    pub tame: bool,
    pub owner: Option<[i32; 4]>,
    pub sitting: bool,
    /// `Ocelot.Trusting`.
    pub trusting: bool,
    /// `AbstractHorse.Temper`.
    pub horse_temper: i32,
    /// Uid moteur stable (`Mob::uid`) : persisté pour que les laisses entre
    /// mobs (`LeashHolder::Mob`) survivent au rechargement ; absent des
    /// anciennes sauvegardes (nouvel uid alloué).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<u64>,
    pub java_uuid: Option<[i32; 4]>,
    /// `Entity`/`Mob` : `CustomName`, `CustomNameVisible`, `Silent`,
    /// `LeftHanded`, `NoAI`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    /// `Vindicator.isJohnny` (NBT `Johnny`) : persiste même si le nom change.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_johnny: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_name_visible: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub silent: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub left_handed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_ai: bool,
    /// `Entity.Glowing` / `Entity.Invulnerable` (drapeaux communs).
    #[serde(default, skip_serializing_if = "is_false")]
    pub glowing: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub invulnerable: bool,
    pub boss_id: Option<u32>,
    pub raid: bool,
    pub variants: SavedMobVariants,
    /// Chèvre : `Goat.IsScreamingGoat` (`GoatState::screaming`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goat_screaming: Option<bool>,
    /// Chameau : `Camel.LAST_POSE_CHANGE_TICK` (NBT `LastPoseTick`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camel_last_pose_tick: Option<i64>,
    /// Shulker : `AttachFace`/`Peek`/`Color`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shulker: Option<SavedShulker>,
    pub turtle: Option<SavedTurtle>,
    /// `Dolphin` : `Moistness`, `GotFish`, `TreasurePosX/Y/Z`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dolphin: Option<SavedDolphin>,
    pub villager: Option<SavedVillager>,
    // ── Cheval (`AbstractHorse` / `AbstractChestedHorse`) ────────────────
    /// Attributs de base du cheval (`Attributes.MOVEMENT_SPEED`,
    /// `JUMP_STRENGTH`, `MAX_HEALTH`). `0.0` = ancien save, la valeur de
    /// naissance est conservée.
    pub horse_movement_speed: f32,
    pub horse_jump_strength: f32,
    pub horse_max_health: f32,
    /// `Tame` (booléen, `AbstractHorse.java:806`).
    pub horse_tamed: bool,
    /// `SkeletonHorse.SkeletonTrap` / `SkeletonTrapTime`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub skeleton_trap: bool,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub skeleton_trap_time: i32,
    /// `Owner` (UUID Java en 4 `i32`, `AbstractHorse.java:807-808`).
    pub horse_owner: Option<[i32; 4]>,
    /// Slot 0 `SaddleItem` (`AbstractHorse.java:810-813`).
    pub horse_saddle: Option<SavedVehicleStack>,
    /// Slot 1 `ArmorItem` (`Horse.java:57-60`).
    pub horse_armor_item: Option<SavedVehicleStack>,
    /// `ChestedHorse` (`AbstractChestedHorse.java:74`).
    pub horse_chest: bool,
    /// `Items` : 15 slots de stockage (slots Java 2..16), index 0..14.
    pub horse_storage: Vec<SavedVehicleStack>,
    /// `Llama.Strength` (`1..=5`) — `None` pour les autres espèces/anciens
    /// saves (défaut de naissance conservé).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llama_strength: Option<i32>,
    /// Laisse (`Leash`) : joueur ou nœud (`None` = pas de laisse).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leash: Option<SavedLeash>,
    /// `LivingEntity.absorptionAmount`.
    pub absorption: f32,
    /// `LivingEntity.hurtTime` / `deathTime` (Short en NBT).
    pub hurt_time: i32,
    pub death_time: i32,
    /// Butin du cadavre déjà crédité (évite un double drop au rechargement).
    pub death_loot_dropped: bool,
    /// `Entity.remainingFireTicks` (`Fire`).
    pub fire_ticks: i32,
    /// `Entity.getTicksFrozen()` (`TicksFrozen`, 0..=140) : progression du gel
    /// en poudreuse, persistée comme Vanilla (`Entity.addAdditionalSaveData`
    /// n'écrit la clé que si > 0).
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub ticks_frozen: i32,
    /// `Entity.getAirSupply()` (`Air`, 300 par défaut, 6000 axolotl, 4800
    /// dauphin). `None` = ancien fichier sans clé : `to_mob` garde la valeur
    /// maximale de l'espèce.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air_supply: Option<i32>,
    /// `Entity.fallDistance` (blocs de chute en cours, NBT Java
    /// `FallDistance`). `serde(default)` : anciens fichiers = 0.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub fall_distance: f32,
    /// `WanderingTrader.despawnDelay` (NBT Java `DespawnDelay`) : 48000 au
    /// spawn par le spawner, décrémenté hors commerce.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub despawn_delay: i32,
    /// Lapin : `Rabbit.moreCarrotTicks` (NBT Java `MoreCarrotTicks`),
    /// délai avant de vouloir à nouveau manger des carottes.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub more_carrot_ticks: i32,
    /// `WanderingTrader.wanderTarget` (NBT Java `WanderTarget`) : cible de
    /// `WanderToPositionGoal`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wander_target: Option<[i32; 3]>,
    /// `ActiveEffects` complet encodé en NBT hexadécimal
    /// (`ActiveEffects::to_nbt`/`from_nbt` : chaînes `hiddenEffect` et
    /// `FactorCalculationData` incluses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_effects_nbt: Option<String>,
    /// Attributs modifiés/lus (`LivingEntity.attributes` : liste NBT
    /// `Attributes` avec `Name`/`Base`/`Modifiers`, encodée en hexadécimal),
    /// vide si aucune instance n'a été créée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attributes_nbt: Option<String>,
    /// Timers d'IA persistants Vanilla (`AngerTime`, `Fuse`/`ignited`,
    /// `PlayerCreated`, `HivePos`/`FlowerPos`, `carriedBlockState`…) encodés
    /// via `Mob::write_goal_nbt`/`apply_goal_nbt` (compound NBT hex).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_nbt: Option<String>,
    /// Équipement : 6 slots `[pieds, jambes, torse, tête, main, secondaire]`
    /// (`ArmorItems` + `HandItems`). Vide = aucun équipement (ancien fichier).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equipment: Vec<SavedEquipmentSlot>,
    /// `ArmorDropChances` / `HandDropChances` (défaut 0.085 Vanilla).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub armor_drop_chances: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hand_drop_chances: Vec<f32>,
    /// `Mob.canPickUpLoot` / `Mob.persistenceRequired` (`NBT
    /// CanPickUpLoot`/`PersistenceRequired`) — `None` pour les anciennes
    /// sauvegardes (défaut de l'espèce conservé).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_pick_up_loot: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistence_required: Option<bool>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Une entité item persistée (pile + métadonnées complètes).
fn default_item_health() -> i32 {
    crate::entity::ITEM_DEFAULT_HEALTH
}

/// Expéditeur persistant d'une entité item (`ItemEntity.thrower`,
/// `SavedEntity` natif) : joueur local ou mob (espèce + uid + bébé).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SavedItemOwner {
    /// `"player"` ou nom d'espèce (`minecraft:allay`, `minecraft:piglin`…).
    pub kind: String,
    #[serde(default)]
    pub uid: u64,
    #[serde(default)]
    pub baby: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SavedItemEntity {
    pub item_id: u16,
    pub block_id: u16,
    pub count: u32,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub on_ground: bool,
    pub age: i32,
    pub pickup_delay: i32,
    /// `ItemEntity.health` (`Health` Short, défaut 5).
    #[serde(default = "default_item_health")]
    pub health: i32,
    pub bob_offs: f32,
    pub yaw: f32,
    pub java_uuid: Option<[i32; 4]>,
    pub meta: Option<SavedItemMeta>,
    /// `ItemEntity.thrower` (absent = pas d'expéditeur).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<SavedItemOwner>,
    /// `ItemEntity.target` (NBT `Owner`, UUID Java de la cible de fusion et de
    /// ramassage ; absent = aucune cible).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<[i32; 4]>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for SavedItemEntity {
    fn default() -> Self {
        Self {
            item_id: 0,
            block_id: 0,
            count: 0,
            position: SavedVec3::default(),
            velocity: SavedVec3::default(),
            on_ground: false,
            age: 0,
            pickup_delay: 0,
            health: default_item_health(),
            bob_offs: 0.0,
            yaw: 0.0,
            java_uuid: None,
            meta: None,
            owner: None,
            target: None,
            extra: HashMap::new(),
        }
    }
}

/// Pile d'inventaire de véhicule persistée (durabilité incluse).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedVehicleStack {
    pub id: u16,
    pub count: u8,
    pub item: bool,
    pub damage: u16,
    /// Métadonnées d'item (`ItemMeta`) si le véhicule en expose : même schéma
    /// que `SavedBlockEntity.metas` (rétrocompatible, absent = aucune).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<SavedItemMeta>,
    /// Compound `ItemStack` Java brut en NBT hexadécimal (champs inconnus
    /// préservés) ; absent = pas de compound conservé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

/// Pile d'équipement d'un armor stand persisté (sans NBT Java).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedStandItem {
    pub id: u16,
    pub count: u8,
    pub item: bool,
    pub damage: u16,
}

/// Armor stand persisté (`entities.json` natif).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedArmorStand {
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub no_gravity: bool,
    pub health: f32,
    pub invisible: bool,
    pub small: bool,
    pub show_arms: bool,
    pub no_base_plate: bool,
    pub marker: bool,
    pub disabled_slots: i32,
    /// `[Head, Body, LeftArm, RightArm, LeftLeg, RightLeg]` (degrés).
    pub poses: [[f32; 3]; 6],
    /// `ArmorItems` : pieds, jambes, torse, tête.
    pub armor: [SavedStandItem; 4],
    /// `HandItems` : main, secondaire.
    pub hands: [SavedStandItem; 2],
    /// Métadonnées connues par slot (`armor` 4 puis `hands` 2), alignées sur
    /// `armor`/`hands`. Absent = aucune métadonnée.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub armor_meta: Vec<Option<SavedItemMeta>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hands_meta: Vec<Option<SavedItemMeta>>,
    /// Compounds `ItemStack` Java bruts par slot (NBT hexadécimal) pour
    /// préserver les champs inconnus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub armor_raw: Vec<Option<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hands_raw: Vec<Option<String>>,
    pub uuid: Option<[i32; 4]>,
    /// `Entity.hasCustomName()` / `CustomName` (`None` = nom par défaut).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Cadre d'objet ou tableau persisté (`entities.json` natif).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedDecoration {
    /// `item_frame`, `glow_item_frame` ou `painting`.
    pub kind: String,
    /// `BlockPos` ancre (Y moteur).
    pub tile: [i32; 3],
    /// `Direction.get3DDataValue()`.
    pub direction: i8,
    pub rotation: u8,
    pub item_id: u16,
    pub item: bool,
    pub item_count: u8,
    /// Métadonnées de l'item exposé (`Item.tag` du cadre) : enchantements,
    /// `Damage`, nom, champs inconnus via `SavedItemMeta::nbt`. Absent = cadre
    /// vide ou item sans métadonnée (ou ancienne sauvegarde).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_meta: Option<SavedItemMeta>,
    pub variant: String,
    pub uuid: Option<[i32; 4]>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Bateau persisté (sièges, variante coffre, état de flottaison).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedBoat {
    pub kind: String,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub yaw: f32,
    pub passengers: [Option<u32>; 2],
    pub chest: bool,
    /// `ChestBoat` : 27 slots (vide pour un bateau ordinaire).
    pub inventory: Vec<SavedVehicleStack>,
    pub water_ticks: u32,
    pub water_surface: Option<f32>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Wagonnet persisté (siège, inventaire, mèche TNT).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedMinecart {
    pub kind: String,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub on_rail: bool,
    pub passengers: [Option<u32>; 1],
    pub inventory: Vec<SavedVehicleStack>,
    pub detector_powered: bool,
    pub activator_powered: bool,
    pub fuse: Option<u8>,
    /// `AbstractMinecartContainer.lootTable` (nom court `chests/…`).
    pub loot_table: Option<String>,
    /// `AbstractMinecartContainer.lootTableSeed` (`0` = aléatoire).
    pub loot_table_seed: i64,
    /// `MinecartFurnace.xPush` / `zPush` (`PushX`/`PushZ`, Double) et `fuel`
    /// (`Fuel`, Short) : défauts Vanilla `0.0`/`0.0`/`0` (rétrocompatible).
    #[serde(default)]
    pub push_x: f64,
    #[serde(default)]
    pub push_z: f64,
    #[serde(default)]
    pub fuel: i16,
    /// `Entity.hasCustomName()` / `CustomName` (`None` = nom par défaut).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    /// `MinecartHopper.enabled` (`Enabled`, défaut `true`).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// `MinecartSpawner` : champs `BaseSpawner` (encodage `spawner::save_data`
    /// dans `data` ; vide pour les autres wagonnets ou anciens fichiers).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub spawner: HashMap<String, i64>,
    /// `MinecartCommandBlock` : champs `BaseCommandBlock`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_block: Option<SavedMinecartCommand>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// `BaseCommandBlock` d'un wagonnet de bloc de commande persisté.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedMinecartCommand {
    pub command: String,
    pub success_count: i32,
    pub track_output: bool,
    pub last_output: Option<String>,
    pub custom_name: Option<String>,
    pub update_last_execution: bool,
    pub last_execution: i64,
}

/// Partie de pêche active (aucune écriture si `fishing` est `null`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedFishing {
    pub cast: bool,
    pub wait_ticks: u32,
    pub bite_ticks: u32,
    /// Fenêtre de touche restante (`FishingHook.nibble`, `20..=40`).
    pub nibble_ticks: u32,
    /// Niveau de Lure utilisé pour l'attente en cours.
    pub wait_lure: u8,
    pub bobber_pos: SavedVec3,
    pub lure: u8,
    pub luck: u8,
    pub in_open_water: bool,
    pub rod_damage: u16,
    pub rod_max_damage: u16,
    pub rod_broken: bool,
    pub rng: u32,
    /// `FishingHook.fishAngle` (degrés) : direction de l'approche du poisson.
    /// Absent des anciennes sauvegardes → 0.0 (`serde(default)`).
    pub fish_angle: f32,
    pub last_category: Option<String>,
    /// Vitesse courante du bouchon (`deltaMovement`).
    pub bobber_velocity: SavedVec3,
    /// Physique active (lancer joueur) / état `BOBBING` / compteurs d'eau.
    pub bobber_physics: bool,
    pub bobber_bobbing: bool,
    pub bobber_out_of_water: u8,
    pub bobber_life: u32,
    /// `Player.getLuck()` synchronisé au dernier tick.
    pub player_luck: f32,
    /// Entité ferrée (`FishingHook.hookedIn`) : `"item"` ou `"mob"`.
    pub hooked_entity: Option<String>,
    /// PRNG du flux visuel séparé ; `None` (ancienne sauvegarde) → dérivé de
    /// la graine du bouchon par `FishingState::new`.
    pub fx_rng: Option<u32>,
    /// Pitch du dernier son d'éclaboussure ; `None` → 1.0.
    pub bite_sound_pitch: Option<f32>,
    /// Particules de pêche en attente d'injection au rendu.
    pub particles: Vec<SavedFishingParticle>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Particule de pêche persistée (`FishingParticle`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedFishingParticle {
    /// `"bubble"`, `"fishing"` ou `"splash"`.
    pub kind: String,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
}

/// Un illager de raid encore vivant.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedRaidSpawn {
    pub kind: String,
    pub pos: [i32; 3],
    pub wave: u32,
    /// `RaidSpawn.captain` (`Raid.setLeader`), absent des anciennes sauvegardes.
    pub captain: bool,
}

/// Un raid persisté.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedRaid {
    pub center: [i32; 3],
    pub bad_omen_level: u8,
    pub wave: u32,
    pub ticks: u32,
    pub status: String,
    pub heroes: Vec<u64>,
    pub spawned: Vec<SavedRaidSpawn>,
    pub seed: u64,
    pub started: bool,
    /// `Raid.raidCooldownTicks` (pré-raid ou délai entre vagues). Absent des
    /// anciennes sauvegardes (`None`).
    pub pre_raid_ticks: Option<u32>,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Bad Omen / Héros du village / raids.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedRaidState {
    pub bad_omen: u8,
    pub hero: Option<SavedHero>,
    pub raids: Vec<SavedRaid>,
    pub raid_seed: u64,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Effet Héros du village persisté.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedHero {
    pub level: u8,
    pub remaining_ticks: u32,
}

/// Boss runtime persisté (phase et PV).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedBoss {
    pub id: u32,
    pub kind: String,
    pub health: f32,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub phase: String,
    pub phase_ticks: i32,
    pub seed: u32,
    pub last_phase: String,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Cristal de l'End persisté (état du combat du dragon).
///
/// `uuid` : UUID Java de l'entité `minecraft:end_crystal` d'origine (import
/// Java uniquement ; absent des sauvegardes natives et des cristaux
/// reconstruits depuis les piliers).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedDragonCrystal {
    pub position: SavedVec3,
    pub alive: bool,
    pub beam_target: Option<[i32; 3]>,
    pub show_bottom: bool,
    pub time: i32,
    pub invulnerable: bool,
    pub removed: bool,
    #[serde(default)]
    pub uuid: Option<[i32; 4]>,
}

/// Pilier de l'End persisté (`SpikeFeature.EndSpike`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedFightSpike {
    pub center_x: i32,
    pub center_z: i32,
    pub height: i32,
    pub radius: i32,
    pub guarded: bool,
}

/// Combat du dragon de l'End persisté (`EndDragonFight.Data` + état de
/// `DragonRespawnAnimation`).
///
/// Équivalent natif du compound `Data.DragonFight` de `level.dat`
/// (`DragonKilled`, `PreviouslyKilled`, `DragonUUID`, `Gateways`,
/// `ExitPortalLocation`) ; les cristaux, piliers et l'étape de respawn sont des
/// compléments propres au moteur pour reconstruire exactement l'arène.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedDragonFight {
    /// `EndDragonFight.origin` (toujours `(0, 0, 0)` pour l'île centrale).
    pub origin: [i32; 3],
    /// `ExitPortalLocation` (`Option` tant que le podium n'est pas localisé).
    pub exit_portal_location: Option<[i32; 3]>,
    pub dragon_killed: bool,
    pub previously_killed: bool,
    pub needs_state_scanning: bool,
    /// `DragonUUID` (UUID Java en quatre entiers).
    pub dragon_uuid: Option<[i32; 4]>,
    /// Indices de passerelles **restants** (`Gateways` Vanilla).
    pub gateways: Vec<i32>,
    pub crystals: Vec<SavedDragonCrystal>,
    pub spikes: Vec<SavedFightSpike>,
    /// `DragonRespawnAnimation.name()` en cours (`None` hors séquence).
    pub respawn_stage: Option<String>,
    pub respawn_time: i32,
    pub respawn_crystals: Vec<usize>,
    /// Graine du niveau (utilisée pour reconstruire passerelles/piliers d'un
    /// monde Java, dont `DragonFight` ne stocke pas ces données).
    pub seed: i64,
}

impl SavedDragonFight {
    /// Capture l'état pur du combat (les blocs — podium, œuf, passerelles —
    /// restent dans `states.json`).
    pub fn from_fight(fight: &crate::entity::boss::DragonFight) -> Self {
        Self {
            origin: fight.origin,
            exit_portal_location: fight.portal_location,
            dragon_killed: fight.dragon_killed,
            previously_killed: fight.previously_killed,
            needs_state_scanning: fight.needs_state_scanning,
            dragon_uuid: fight.dragon_uuid,
            gateways: fight.gateways.clone(),
            crystals: fight
                .crystals
                .iter()
                .map(|crystal| SavedDragonCrystal {
                    position: SavedVec3::from_vec(crystal.position),
                    alive: crystal.alive,
                    beam_target: crystal.beam_target,
                    show_bottom: crystal.show_bottom,
                    time: crystal.time,
                    invulnerable: crystal.invulnerable,
                    removed: crystal.removed,
                    uuid: None,
                })
                .collect(),
            spikes: fight
                .spikes
                .iter()
                .map(|spike| SavedFightSpike {
                    center_x: spike.center_x,
                    center_z: spike.center_z,
                    height: spike.height,
                    radius: spike.radius,
                    guarded: spike.guarded,
                })
                .collect(),
            respawn_stage: fight.respawn_stage.map(|stage| stage.name().to_string()),
            respawn_time: fight.respawn_time,
            respawn_crystals: fight.respawn_crystals.clone(),
            seed: fight.seed,
        }
    }

    /// Reconstruit le combat pur relu de `entities.json`/`level.dat`.
    pub fn to_fight(&self) -> crate::entity::boss::DragonFight {
        use crate::entity::boss::{
            DragonFight, DragonRespawnAnimation, EndCrystal, FightSpike,
        };
        let crystal = |saved: &SavedDragonCrystal| EndCrystal {
            position: saved.position.to_vec(),
            alive: saved.alive,
            beam_target: saved.beam_target,
            show_bottom: saved.show_bottom,
            time: saved.time,
            invulnerable: saved.invulnerable,
            removed: saved.removed,
        };
        let crystals: Vec<EndCrystal> = self.crystals.iter().map(crystal).collect();
        let spikes: Vec<FightSpike> = self
            .spikes
            .iter()
            .map(|spike| {
                FightSpike::new(
                    spike.center_x,
                    spike.center_z,
                    spike.height,
                    spike.radius,
                    spike.guarded,
                )
            })
            .collect();
        let crystals_alive = crystals.iter().filter(|crystal| crystal.alive).count() as i32;
        DragonFight {
            origin: self.origin,
            portal_location: self.exit_portal_location,
            crystals,
            spikes,
            gateways: self.gateways.clone(),
            previously_killed: self.previously_killed,
            dragon_killed: self.dragon_killed,
            respawn_stage: self
                .respawn_stage
                .as_deref()
                .and_then(DragonRespawnAnimation::from_name),
            respawn_time: self.respawn_time,
            respawn_crystals: self.respawn_crystals.clone(),
            needs_state_scanning: self.needs_state_scanning,
            dragon_uuid: self.dragon_uuid,
            crystals_alive,
            ticks_since_crystal_scan: 0,
            ticks_since_dragon_seen: 0,
            seed: self.seed,
        }
    }
}

/// Spawner du marchand errant (`WanderingTraderSpawner`) : délai avant le
/// prochain cycle (24000 par défaut) et chance courante (25..=75). Les deux à
/// 0 (fichier absent/ancien) redeviennent `24000`/`25` au chargement, règle du
/// constructeur Vanilla.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedWanderingTrader {
    pub spawn_delay: i32,
    pub spawn_chance: i32,
}

/// TNT amorcé persisté (`PrimedTnt`, entité `minecraft:tnt`).
///
/// Champs de `PrimedTnt.addAdditionalSaveData` + base `Entity` : `Fuse`,
/// `Pos`, `Motion`, `OnGround`. `owner` n'est **pas** écrit par Vanilla
/// (`PrimedTnt.addAdditionalSaveData` n'écrit que `Fuse`), donc `None` après
/// rechargement.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SavedPrimedTnt {
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    #[serde(default = "default_primed_tnt_fuse")]
    pub fuse: i32,
    pub on_ground: bool,
}

fn default_primed_tnt_fuse() -> i32 {
    crate::world::block_entity::tnt::TNT_FUSE
}

impl Default for SavedPrimedTnt {
    fn default() -> Self {
        Self {
            position: SavedVec3::default(),
            velocity: SavedVec3::default(),
            fuse: default_primed_tnt_fuse(),
            on_ground: false,
        }
    }
}

impl SavedPrimedTnt {
    /// Capture l'état d'un [`crate::world::block_entity::tnt::PrimedTnt`].
    pub fn from_primed(tnt: &crate::world::block_entity::tnt::PrimedTnt) -> Self {
        Self {
            position: SavedVec3::from_vec(tnt.position),
            velocity: SavedVec3::from_vec(tnt.velocity),
            fuse: tnt.fuse,
            on_ground: tnt.on_ground,
        }
    }

    /// Reconstruit le TNT amorcé (propriétaire `None`, comme Vanilla).
    pub fn to_primed(&self) -> crate::world::block_entity::tnt::PrimedTnt {
        crate::world::block_entity::tnt::PrimedTnt {
            position: self.position.to_vec(),
            prev_position: self.position.to_vec(),
            velocity: self.velocity.to_vec(),
            fuse: self.fuse,
            on_ground: self.on_ground,
            owner: None,
        }
    }
}

/// Orbe d'expérience persistée (`entities.json` natif).
///
/// Champs Vanilla `ExperienceOrb.addAdditionalSaveData` (`Value`, `Count`,
/// `Health`, `Age`) + position/vélocité d'entité ; `Count`/`Health` ont les
/// défauts Vanilla (1 et 5) pour relire un ancien fichier ou un JSON partiel.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SavedXpOrb {
    pub value: i32,
    pub count: i32,
    pub health: i32,
    pub age: i32,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub on_ground: bool,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for SavedXpOrb {
    fn default() -> Self {
        Self {
            value: 0,
            count: 1,
            health: crate::entity::xp_orb::XP_ORB_DEFAULT_HEALTH,
            age: 0,
            position: SavedVec3::default(),
            velocity: SavedVec3::default(),
            on_ground: false,
            extra: HashMap::new(),
        }
    }
}

impl SavedXpOrb {
    pub fn from_orb(orb: &crate::entity::xp_orb::XpOrb) -> Self {
        Self {
            value: orb.value,
            count: orb.count.max(1),
            health: orb.health,
            age: orb.age,
            position: SavedVec3::from_vec(orb.position),
            velocity: SavedVec3::from_vec(orb.velocity),
            on_ground: orb.on_ground,
            extra: HashMap::new(),
        }
    }

    pub fn to_orb(&self) -> crate::entity::xp_orb::XpOrb {
        let position = self.position.to_vec();
        crate::entity::xp_orb::XpOrb {
            value: self.value,
            position,
            prev_position: position,
            velocity: self.velocity.to_vec(),
            age: self.age,
            health: self.health,
            count: self.count.max(1),
            on_ground: self.on_ground,
        }
    }
}

/// Bloc tombant persisté (`entities.json` natif).
///
/// Champs Vanilla `FallingBlockEntity.addAdditionalSaveData` (`BlockState`,
/// `Time`, `DropItem`/`cancelDrop`, `HurtEntities`,
/// `FallDamagePerDistance`, `FallDamageMax`) + position/vélocité.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SavedFallingBlock {
    pub block_id: u16,
    pub block_state: u16,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub age: i32,
    pub fall_distance: f32,
    pub hurts_entities: bool,
    pub fall_damage_per_distance: f32,
    pub fall_damage_max: i32,
    pub cancel_drop: bool,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for SavedFallingBlock {
    fn default() -> Self {
        Self {
            block_id: 0,
            block_state: 0,
            position: SavedVec3::default(),
            velocity: SavedVec3::default(),
            age: 0,
            fall_distance: 0.0,
            hurts_entities: false,
            fall_damage_per_distance: 0.0,
            fall_damage_max: 40,
            cancel_drop: false,
            extra: HashMap::new(),
        }
    }
}

impl SavedFallingBlock {
    pub fn from_falling(falling: &crate::entity::falling_block::FallingBlock) -> Self {
        Self {
            block_id: falling.block_id,
            block_state: falling.block_state,
            position: SavedVec3::from_vec(falling.position),
            velocity: SavedVec3::from_vec(falling.velocity),
            age: falling.age,
            fall_distance: falling.fall_distance,
            hurts_entities: falling.hurts_entities,
            fall_damage_per_distance: falling.fall_damage_per_distance,
            fall_damage_max: falling.fall_damage_max,
            cancel_drop: falling.cancel_drop,
            extra: HashMap::new(),
        }
    }

    pub fn to_falling(&self) -> crate::entity::falling_block::FallingBlock {
        let position = self.position.to_vec();
        crate::entity::falling_block::FallingBlock {
            block_id: self.block_id,
            block_state: self.block_state,
            position,
            prev_position: position,
            velocity: self.velocity.to_vec(),
            age: self.age,
            fall_distance: self.fall_distance,
            hurts_entities: self.hurts_entities,
            fall_damage_per_distance: self.fall_damage_per_distance,
            fall_damage_max: self.fall_damage_max,
            cancel_drop: self.cancel_drop,
        }
    }
}

/// Effet d'un nuage persisté (`CloudEffect` de `entity::boss`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SavedCloudEffect {
    pub id: String,
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub visible: bool,
    pub instant: bool,
    pub color: u32,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for SavedCloudEffect {
    fn default() -> Self {
        Self {
            id: String::new(),
            amplifier: 0,
            duration: 0,
            ambient: false,
            visible: true,
            instant: false,
            color: 0,
            extra: HashMap::new(),
        }
    }
}

impl SavedCloudEffect {
    pub fn from_cloud(effect: &crate::entity::boss::CloudEffect) -> Self {
        Self {
            id: effect.id.clone(),
            amplifier: effect.amplifier,
            duration: effect.duration,
            ambient: effect.ambient,
            visible: effect.visible,
            instant: effect.instant,
            color: effect.color,
            extra: HashMap::new(),
        }
    }

    pub fn to_cloud(&self) -> crate::entity::boss::CloudEffect {
        crate::entity::boss::CloudEffect {
            id: self.id.clone(),
            amplifier: self.amplifier,
            duration: self.duration,
            ambient: self.ambient,
            visible: self.visible,
            instant: self.instant,
            color: self.color,
        }
    }
}

fn default_cloud_particle() -> String {
    "minecraft:entity_effect".to_string()
}

/// Nuage d'effet persisté (`AreaEffectCloud`, entité `minecraft:area_effect_cloud`).
///
/// Champs de `AreaEffectCloud.addAdditionalSaveData` (`Age`, `Duration`,
/// `WaitTime`, `ReapplicationDelay`, `DurationOnUse`, `RadiusOnUse`,
/// `RadiusPerTick`, `Radius`, `Particle`, `Color` si fixée, `Potion`,
/// `Effects`) + position. Champs propres au moteur : `rng_state` (flux de
/// particules déterministe) et `breath_cloud` (nuage du souffle du dragon,
/// détruit par `DragonSittingFlamingPhase.end()`). Les victimes déjà touchées
/// (`victims`) ne sont pas sauvées par Vanilla (transitoires).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SavedAreaEffectCloud {
    pub position: SavedVec3,
    pub radius: f32,
    pub radius_on_use: f32,
    pub radius_per_tick: f32,
    pub duration: i32,
    pub wait_time: i32,
    pub reapplication_delay: i32,
    pub duration_on_use: i32,
    pub tick_count: i32,
    pub color: u32,
    pub fixed_color: bool,
    pub particle: String,
    pub potion: Option<String>,
    pub effects: Vec<SavedCloudEffect>,
    pub rng_state: u32,
    pub breath_cloud: bool,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for SavedAreaEffectCloud {
    fn default() -> Self {
        Self {
            position: SavedVec3::default(),
            radius: crate::entity::boss::CLOUD_DEFAULT_RADIUS,
            radius_on_use: 0.0,
            radius_per_tick: 0.0,
            duration: crate::entity::boss::CLOUD_DEFAULT_DURATION,
            wait_time: crate::entity::boss::CLOUD_DEFAULT_WAIT_TIME,
            reapplication_delay: crate::entity::boss::CLOUD_REAPPLICATION_DELAY,
            duration_on_use: 0,
            tick_count: 0,
            color: 0,
            fixed_color: false,
            particle: default_cloud_particle(),
            potion: None,
            effects: Vec::new(),
            rng_state: 1,
            breath_cloud: false,
            extra: HashMap::new(),
        }
    }
}

impl SavedAreaEffectCloud {
    pub fn from_cloud(cloud: &crate::entity::boss::AreaEffectCloud) -> Self {
        use crate::entity::boss::CloudParticle;
        let particle = match cloud.particle() {
            CloudParticle::EntityEffect => "minecraft:entity_effect",
            CloudParticle::DragonBreath => "minecraft:dragon_breath",
        };
        Self {
            position: SavedVec3::from_vec(cloud.position()),
            radius: cloud.radius(),
            radius_on_use: cloud.radius_on_use(),
            radius_per_tick: cloud.radius_per_tick(),
            duration: cloud.duration(),
            wait_time: cloud.wait_time(),
            reapplication_delay: cloud.reapplication_delay(),
            duration_on_use: cloud.duration_on_use(),
            tick_count: cloud.tick_count(),
            color: cloud.color(),
            fixed_color: cloud.is_fixed_color(),
            particle: particle.to_string(),
            potion: cloud.potion().map(str::to_string),
            effects: cloud
                .effects()
                .iter()
                .map(SavedCloudEffect::from_cloud)
                .collect(),
            rng_state: cloud.rng_state(),
            breath_cloud: cloud.is_breath_cloud(),
            extra: HashMap::new(),
        }
    }

    pub fn to_cloud(&self) -> crate::entity::boss::AreaEffectCloud {
        use crate::entity::boss::{AreaEffectCloud, CloudParticle};
        let position = self.position.to_vec();
        let mut cloud = AreaEffectCloud::new(position, self.rng_state);
        cloud.set_radius(self.radius);
        cloud.set_radius_on_use(self.radius_on_use);
        cloud.set_radius_per_tick(self.radius_per_tick);
        cloud.set_duration(self.duration);
        cloud.set_wait_time(self.wait_time);
        cloud.set_reapplication_delay(self.reapplication_delay);
        cloud.set_duration_on_use(self.duration_on_use);
        cloud.set_tick_count(self.tick_count);
        cloud.set_particle(match self.particle.as_str() {
            "minecraft:dragon_breath" | "dragon_breath" => CloudParticle::DragonBreath,
            _ => CloudParticle::EntityEffect,
        });
        if self.fixed_color {
            cloud.set_fixed_color(self.color);
        }
        cloud.set_potion(self.potion.as_deref());
        for effect in &self.effects {
            cloud.add_effect(effect.to_cloud());
        }
        cloud.set_rng_state(self.rng_state);
        cloud.set_breath_cloud(self.breath_cloud);
        // Couleur non fixée : `updateColor` l'a recalculée depuis la potion et
        // les effets ; si un ancien fichier porte une couleur divergente,
        // la valeur recalculée (règle Vanilla) fait foi.
        cloud
    }
}

/// Effet de potion d'un projectile persisté.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedPotionEffectInstance {
    pub effect_id: i32,
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub show_particles: bool,
    pub show_icon: bool,
}

impl SavedPotionEffectInstance {
    pub fn from_effect(e: &crate::minecraft_data::PotionEffectInstance) -> Self {
        Self {
            effect_id: e.effect_id,
            amplifier: e.amplifier,
            duration: e.duration,
            ambient: e.ambient,
            show_particles: e.show_particles,
            show_icon: e.show_icon,
        }
    }

    pub fn to_effect(&self) -> crate::minecraft_data::PotionEffectInstance {
        crate::minecraft_data::PotionEffectInstance {
            effect_id: self.effect_id,
            amplifier: self.amplifier,
            duration: self.duration,
            ambient: self.ambient,
            show_particles: self.show_particles,
            show_icon: self.show_icon,
        }
    }
}

/// Contenu de potion d'un projectile (`ThrownPotion.getItem` / flèche trempée).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedPotionContents {
    pub potion: String,
    pub custom_effects: Vec<SavedPotionEffectInstance>,
    pub custom_color: Option<i32>,
    pub lingering: bool,
}

impl SavedPotionContents {
    pub fn from_contents(c: &crate::entity::mob::projectile::PotionContents) -> Self {
        Self {
            potion: c.potion.clone(),
            custom_effects: c
                .custom_effects
                .iter()
                .map(SavedPotionEffectInstance::from_effect)
                .collect(),
            custom_color: c.custom_color,
            lingering: c.lingering,
        }
    }

    pub fn to_contents(&self) -> crate::entity::mob::projectile::PotionContents {
        crate::entity::mob::projectile::PotionContents {
            potion: self.potion.clone(),
            custom_effects: self
                .custom_effects
                .iter()
                .map(SavedPotionEffectInstance::to_effect)
                .collect(),
            custom_color: self.custom_color,
            lingering: self.lingering,
        }
    }
}

/// Explosion d'un feu d'artifice persisté (`FireworkExplosion`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedFireworkExplosion {
    pub shape: u8,
    pub colors: Vec<i32>,
    pub fade_colors: Vec<i32>,
    pub trail: bool,
    pub flicker: bool,
}

impl SavedFireworkExplosion {
    pub fn from_explosion(e: &crate::minecraft_data::FireworkExplosion) -> Self {
        Self {
            shape: e.shape,
            colors: e.colors.clone(),
            fade_colors: e.fade_colors.clone(),
            trail: e.trail,
            flicker: e.flicker,
        }
    }

    pub fn to_explosion(&self) -> crate::minecraft_data::FireworkExplosion {
        crate::minecraft_data::FireworkExplosion {
            shape: self.shape,
            colors: self.colors.clone(),
            fade_colors: self.fade_colors.clone(),
            trail: self.trail,
            flicker: self.flicker,
        }
    }
}

/// Feux d'artifice d'une `FireworkRocket` persistée (`Fireworks`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedFireworks {
    pub flight: i8,
    pub explosions: Vec<SavedFireworkExplosion>,
}

impl SavedFireworks {
    pub fn from_fireworks(f: &crate::minecraft_data::Fireworks) -> Self {
        Self {
            flight: f.flight,
            explosions: f
                .explosions
                .iter()
                .map(SavedFireworkExplosion::from_explosion)
                .collect(),
        }
    }

    pub fn to_fireworks(&self) -> crate::minecraft_data::Fireworks {
        crate::minecraft_data::Fireworks {
            flight: self.flight,
            explosions: self
                .explosions
                .iter()
                .map(SavedFireworkExplosion::to_explosion)
                .collect(),
        }
    }
}

/// Projectile vivant persisté (`entities.json` natif).
///
/// Champs communs `Projectile`/`Entity` (`Pos`, `Motion`, `Rotation`,
/// `Owner`, `Pickup`, `life`, `inGround`, `shake`, `crit`, `PierceLevel`,
/// `Fire`, `damage`, `knockback`, `ShotFromCrossbow`, `shotAtAngle`,
/// `lifeTime`, `loyalty`, `impaling`, `dealtDamage`, `noPhysics`, etc.) et
/// champs propres à chaque `ProjectileKind`. Les files transitoires
/// (`ProjectileParticle`, impacts d'un tick, événements en attente) ne sont
/// jamais persistées : elles sont perdues au rechargement comme les paquets
/// client d'un redémarrage de serveur Vanilla.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SavedProjectile {
    pub kind: String,
    pub owner: String,
    pub pickup: String,
    pub position: SavedVec3,
    pub velocity: SavedVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub owner_pos: SavedVec3,
    pub owner_index: Option<usize>,
    pub owner_kind: Option<String>,
    pub in_ground: bool,
    pub in_ground_time: i32,
    pub shake_time: i32,
    pub life: i32,
    pub base_damage: f32,
    pub knockback: i32,
    pub fire_ticks: i32,
    pub pierce_level: i32,
    pub crit: bool,
    pub age: i32,
    pub last_block_state: Option<u16>,
    pub rng: u32,
    pub loyalty: i32,
    pub impaling: i32,
    pub channeling: bool,
    pub dealt_damage: bool,
    pub no_physics: bool,
    pub trident_item_id: u16,
    pub return_ticks: i32,
    pub lifetime: i32,
    pub fireworks: Option<SavedFireworks>,
    pub shot_at_angle: bool,
    pub shot_from_crossbow: bool,
    pub attached_to_player: bool,
    pub potion: Option<SavedPotionContents>,
    pub arrow_potion: Option<SavedPotionContents>,
    pub spectral_duration: i32,
    pub warmup: i32,
    pub fang_spike_sent: bool,
    pub eye_target_x: f64,
    pub eye_target_y: f64,
    pub eye_target_z: f64,
    pub eye_survive: bool,
    pub eye_item_meta: Option<SavedItemMeta>,
    pub fireball_power: SavedVec3,
    pub explosion_power: i32,
    pub shulker_move_direction: Option<String>,
    pub flight_steps: i32,
    pub target_delta: SavedVec3,
    pub shulker_target_uid: Option<u64>,
    pub fx_rng: u32,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for SavedProjectile {
    fn default() -> Self {
        Self {
            kind: "arrow".to_string(),
            owner: "player".to_string(),
            pickup: "disallowed".to_string(),
            position: SavedVec3::default(),
            velocity: SavedVec3::default(),
            yaw: 0.0,
            pitch: 0.0,
            owner_pos: SavedVec3::default(),
            owner_index: None,
            owner_kind: None,
            in_ground: false,
            in_ground_time: 0,
            shake_time: 0,
            life: 0,
            base_damage: crate::entity::mob::projectile::ARROW_BASE_DAMAGE,
            knockback: 0,
            fire_ticks: 0,
            pierce_level: 0,
            crit: false,
            age: 0,
            last_block_state: None,
            rng: 1,
            loyalty: 0,
            impaling: 0,
            channeling: false,
            dealt_damage: false,
            no_physics: false,
            trident_item_id: 0,
            return_ticks: 0,
            lifetime: 0,
            fireworks: None,
            shot_at_angle: false,
            shot_from_crossbow: false,
            attached_to_player: false,
            potion: None,
            arrow_potion: None,
            spectral_duration: crate::entity::mob::projectile::SPECTRAL_ARROW_GLOWING_DURATION,
            warmup: 0,
            fang_spike_sent: false,
            eye_target_x: 0.0,
            eye_target_y: 0.0,
            eye_target_z: 0.0,
            eye_survive: false,
            eye_item_meta: None,
            fireball_power: SavedVec3::default(),
            explosion_power: 0,
            shulker_move_direction: None,
            flight_steps: 0,
            target_delta: SavedVec3::default(),
            shulker_target_uid: None,
            fx_rng: 1,
            extra: HashMap::new(),
        }
    }
}

/// État dynamique complet d'une dimension native (`entities.json`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct SavedEntities {
    pub mobs: Vec<SavedMob>,
    pub items: Vec<SavedItemEntity>,
    pub decorations: Vec<SavedDecoration>,
    pub armor_stands: Vec<SavedArmorStand>,
    pub boats: Vec<SavedBoat>,
    pub minecarts: Vec<SavedMinecart>,
    pub primed_tnt: Vec<SavedPrimedTnt>,
    /// Orbes d'expérience vivantes (`ExperienceOrb` du registre thread-local).
    pub xp_orbs: Vec<SavedXpOrb>,
    /// Blocs tombants vivants (`FallingBlock` du registre thread-local).
    pub falling_blocks: Vec<SavedFallingBlock>,
    /// Nuages d'effet vivants (`AreaEffectCloud` du registre thread-local).
    pub area_effect_clouds: Vec<SavedAreaEffectCloud>,
    /// Projectiles vivants (`entity::projectile`, registre historique).
    pub projectiles: Vec<SavedProjectile>,
    pub bosses: Vec<SavedBoss>,
    pub next_boss_id: u32,
    pub raids: SavedRaidState,
    /// État du spawner du marchand errant (Overworld). Vanilla le range dans
    /// `level.dat` (`WanderingTraderSpawnDelay`/`WanderingTraderSpawnChance`) ;
    /// le moteur natif le range ici avec les autres systèmes dynamiques
    /// (écart de localisation documenté, mêmes champs et mêmes défauts).
    pub wandering_trader: SavedWanderingTrader,
    pub fishing: Option<SavedFishing>,
    pub fishing_xp: u32,
    /// Combat du dragon de l'End (`None` hors de l'End).
    pub dragon_fight: Option<SavedDragonFight>,
}

/// Format 1 de `entities.json`.
#[derive(Serialize, Deserialize)]
struct EntitiesFile {
    #[serde(default = "default_format_1")]
    format: u32,
    #[serde(flatten)]
    data: SavedEntities,
}

fn entities_path_at(base: &Path) -> PathBuf {
    base.join("entities.json")
}

fn read_json_value(path: &Path) -> Option<serde_json::Value> {
    let txt = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&txt).ok()
}

/// Fusionne les clés **inconnues** de l'ancien fichier dans le nouveau document.
///
/// Niveau supérieur : toute clé absente du nouveau document est recopiée.
/// Tableaux (`mobs`, `items`, …) : pour chaque nouvel enregistrement, un ancien
/// enregistrement est retrouvé par ses champs d'identité (`kind`, `java_uuid`,
/// `id`, `center`), sinon par index quand le `kind` coïncide ; ses clés
/// inconnues sont recopiées. Le fichier reste ainsi lisible par une version
/// plus récente sans perdre ses champs.
fn merge_unknown_fields(
    old: &serde_json::Value,
    new: &mut serde_json::Value,
    arrays: &[(&str, &[&str])],
) {
    let (Some(old_obj), Some(new_obj)) = (old.as_object(), new.as_object_mut()) else {
        return;
    };
    for (key, value) in old_obj {
        if !new_obj.contains_key(key) {
            new_obj.insert(key.clone(), value.clone());
        }
    }
    for (key, identity) in arrays {
        let (Some(old_arr), Some(new_arr)) = (
            old_obj.get(*key).and_then(|v| v.as_array()),
            new_obj.get_mut(*key).and_then(|v| v.as_array_mut()),
        ) else {
            continue;
        };
        let mut used = vec![false; old_arr.len()];
        for (index, new_rec) in new_arr.iter_mut().enumerate() {
            let Some(new_obj_rec) = new_rec.as_object_mut() else {
                continue;
            };
            // 1) même identité (premier candidat libre).
            let mut candidate = None;
            for (i, old_rec) in old_arr.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let Some(old_obj_rec) = old_rec.as_object() else {
                    continue;
                };
                if identity
                    .iter()
                    .all(|field| old_obj_rec.get(*field) == new_obj_rec.get(*field))
                {
                    candidate = Some(i);
                    break;
                }
            }
            // 2) repli par index si le `kind` (1er champ d'identité) coïncide.
            if candidate.is_none() {
                if let Some(old_rec) =
                    old_arr
                        .get(index)
                        .and_then(|v| v.as_object())
                        .filter(|old_rec| {
                            identity
                                .first()
                                .is_none_or(|field| old_rec.get(*field) == new_obj_rec.get(*field))
                        })
                {
                    let _ = old_rec;
                    candidate = Some(index);
                }
            }
            let Some(i) = candidate else { continue };
            used[i] = true;
            let Some(old_obj_rec) = old_arr[i].as_object() else {
                continue;
            };
            for (field, value) in old_obj_rec {
                if !new_obj_rec.contains_key(field) {
                    new_obj_rec.insert(field.clone(), value.clone());
                }
            }
        }
    }
}

/// Lit `entities.json` d'un dossier de dimension (absent/illisible → vide).
fn load_entities_from(base: &Path) -> SavedEntities {
    let Some(value) = read_json_value(&entities_path_at(base)) else {
        return SavedEntities::default();
    };
    serde_json::from_value::<EntitiesFile>(value)
        .map(|file| file.data)
        .unwrap_or_default()
}

fn write_entities_to(base: &Path, data: &SavedEntities) {
    let path = entities_path_at(base);
    let file = EntitiesFile {
        format: 1,
        data: data.clone(),
    };
    let Ok(mut value) = serde_json::to_value(&file) else {
        return;
    };
    if let Some(old) = read_json_value(&path) {
        merge_unknown_fields(
            &old,
            &mut value,
            &[
                ("mobs", &["kind", "java_uuid"]),
                ("items", &["java_uuid"]),
                ("decorations", &["kind", "uuid"]),
                ("armor_stands", &["uuid"]),
                ("boats", &["kind"]),
                ("minecarts", &["kind"]),
                ("bosses", &["id"]),
            ],
        );
    }
    if let Ok(text) = serde_json::to_string(&value) {
        if let Some(parent) = base.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::create_dir_all(base);
        let _ = write_atomic(&path, &text);
    }
}

/// Lit les entités dynamiques d'une dimension native (`entities.json`).
pub fn load_entities_dim(dir: &str, dim: Dimension) -> SavedEntities {
    load_entities_from(&dimension_path(dir, dim))
}

/// Écrit les entités dynamiques d'une dimension native (`entities.json`).
pub fn write_entities_dim(dir: &str, dim: Dimension, data: &SavedEntities) {
    write_entities_to(&dimension_path(dir, dim), data);
}

/// Lit les entités dynamiques de l'Overworld (`entities.json`).
pub fn load_entities(dir: &str) -> SavedEntities {
    load_entities_from(&saves_root().join(dir))
}

/// Écrit les entités dynamiques de l'Overworld (`entities.json`).
pub fn write_entities(dir: &str, data: &SavedEntities) {
    write_entities_to(&saves_root().join(dir), data);
}

// ─────────────────────────── POI (`poi.json`, format 1) ─────────────────────

/// Un point d'intérêt persisté (état des tickets inclus).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedPoi {
    pub pos: [i32; 3],
    pub kind: String,
    pub free_tickets: u8,
    pub max_tickets: u8,
    #[serde(flatten, default)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// Format 1 de `poi.json`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct SavedPoiFile {
    pub pois: Vec<SavedPoi>,
}

#[derive(Serialize, Deserialize)]
struct PoiDiskFile {
    #[serde(default = "default_format_1")]
    format: u32,
    #[serde(flatten)]
    data: SavedPoiFile,
}

fn poi_path_at(base: &Path) -> PathBuf {
    base.join("poi.json")
}

fn load_pois_from(base: &Path) -> Vec<SavedPoi> {
    let Some(value) = read_json_value(&poi_path_at(base)) else {
        return Vec::new();
    };
    serde_json::from_value::<PoiDiskFile>(value)
        .map(|file| file.data.pois)
        .unwrap_or_default()
}

fn write_pois_to(base: &Path, pois: &[SavedPoi]) {
    let path = poi_path_at(base);
    let file = PoiDiskFile {
        format: 1,
        data: SavedPoiFile {
            pois: pois.to_vec(),
        },
    };
    let Ok(mut value) = serde_json::to_value(&file) else {
        return;
    };
    if let Some(old) = read_json_value(&path) {
        merge_unknown_fields(&old, &mut value, &[("pois", &["pos", "kind"])]);
    }
    if let Ok(text) = serde_json::to_string(&value) {
        if let Some(parent) = base.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::create_dir_all(base);
        let _ = write_atomic(&path, &text);
    }
}

/// Lit les POI d'une dimension native (`poi.json`).
pub fn load_pois_dim(dir: &str, dim: Dimension) -> Vec<SavedPoi> {
    load_pois_from(&dimension_path(dir, dim))
}

/// Écrit les POI d'une dimension native (`poi.json`).
pub fn write_pois_dim(dir: &str, dim: Dimension, pois: &[SavedPoi]) {
    write_pois_to(&dimension_path(dir, dim), pois);
}

/// Lit les POI de l'Overworld (`poi.json`).
pub fn load_pois(dir: &str) -> Vec<SavedPoi> {
    load_pois_from(&saves_root().join(dir))
}

/// Écrit les POI de l'Overworld (`poi.json`).
pub fn write_pois(dir: &str, pois: &[SavedPoi]) {
    write_pois_to(&saves_root().join(dir), pois);
}

// ─────────── Conversions runtime ↔ formes persistées ─────────────────────────

fn debug_name<T: std::fmt::Debug>(value: T) -> String {
    format!("{value:?}")
}

fn debug_from_all<T: Copy + PartialEq + std::fmt::Debug>(all: &[T], name: &str) -> Option<T> {
    all.iter()
        .copied()
        .find(|candidate| debug_name(*candidate) == name)
}

fn sheep_color_name(c: crate::render::entity::variants::SheepColor) -> String {
    debug_name(c)
}

fn sheep_color_from(name: &str) -> Option<crate::render::entity::variants::SheepColor> {
    use crate::render::entity::variants::SheepColor;
    debug_from_all(&SheepColor::ALL, name)
}

/// Nom persisté d'une face d'attache du shulker.
fn shulker_face_name(face: crate::world::chunk::Face) -> &'static str {
    use crate::world::chunk::Face;
    match face {
        Face::Down => "down",
        Face::Up => "up",
        Face::North => "north",
        Face::South => "south",
        Face::West => "west",
        Face::East => "east",
    }
}

/// Relit une face d'attache persistée.
fn shulker_face_from_name(name: &str) -> Option<crate::world::chunk::Face> {
    use crate::world::chunk::Face;
    Some(match name {
        "down" => Face::Down,
        "up" => Face::Up,
        "north" => Face::North,
        "south" => Face::South,
        "west" => Face::West,
        "east" => Face::East,
        _ => return None,
    })
}

impl SavedMobVariants {
    /// Extrait les variantes d'un mob.
    pub fn from_variants(v: &crate::entity::mob::MobVariantData) -> Self {
        use crate::render::entity::variants as rv;
        Self {
            cat: v.cat.map(debug_name),
            cat_collar: v.cat_collar.map(sheep_color_name),
            horse_color: v.horse_color.map(debug_name),
            horse_marking: v.horse_marking.map(debug_name),
            horse_armor: v.horse_armor.map(debug_name),
            sheep_color: v.sheep_color.map(sheep_color_name),
            sheep_sheared: v.sheep_sheared,
            parrot: v.parrot.map(debug_name),
            villager_type: v.villager_type.map(debug_name),
            villager_profession: v.villager_profession.map(debug_name),
            villager_level: v.villager_level.map(debug_name),
            axolotl: v.axolotl.map(debug_name),
            tropical_fish: v.tropical_fish.map(|fish| SavedTropicalFish {
                shape: debug_name(fish.shape),
                pattern: debug_name(fish.pattern),
                base_color: sheep_color_name(fish.base_color),
                pattern_color: sheep_color_name(fish.pattern_color),
            }),
            fox: v.fox.map(debug_name),
            fox_sleeping: v.fox_sleeping,
            rabbit: v.rabbit.map(debug_name),
            llama_color: v.llama_color.map(debug_name),
            llama_decor: v.llama_decor.map(debug_name),
            llama_trader: v.llama_trader,
            wolf_collar: v.wolf_collar.map(sheep_color_name),
            mooshroom: v.mooshroom.map(|m| m.name().to_string()),
            mooshroom_effect_id: v.mooshroom_effect_id,
            mooshroom_effect_duration: v
                .mooshroom_effect_id
                .map(|_| v.mooshroom_effect_duration),
            snow_golem_pumpkin: v.snow_golem_pumpkin,
            panda_main_gene: v.panda_main_gene.map(|g| g.name().to_string()),
            panda_hidden_gene: v.panda_hidden_gene.map(|g| g.name().to_string()),
            frog: None,
            extra: HashMap::new(),
        }
    }

    /// Reconstruit les variantes (valeurs inconnues ignorées).
    pub fn to_variants(&self) -> crate::entity::mob::MobVariantData {
        use crate::entity::mob::MooshroomVariant;
        use crate::render::entity::variants as rv;
        let mut out = crate::entity::mob::MobVariantData::default();
        out.cat = self
            .cat
            .as_deref()
            .and_then(|s| debug_from_all(&rv::CatVariant::ALL, s));
        out.cat_collar = self.cat_collar.as_deref().and_then(sheep_color_from);
        out.horse_color = self
            .horse_color
            .as_deref()
            .and_then(|s| debug_from_all(&rv::HorseColor::ALL, s));
        out.horse_marking = self
            .horse_marking
            .as_deref()
            .and_then(|s| debug_from_all(&rv::HorseMarking::ALL, s));
        out.horse_armor = self
            .horse_armor
            .as_deref()
            .and_then(|s| debug_from_all(&rv::HorseArmor::ALL, s));
        out.sheep_color = self.sheep_color.as_deref().and_then(sheep_color_from);
        out.sheep_sheared = self.sheep_sheared;
        out.parrot = self
            .parrot
            .as_deref()
            .and_then(|s| debug_from_all(&rv::ParrotVariant::ALL, s));
        out.villager_type = self
            .villager_type
            .as_deref()
            .and_then(|s| debug_from_all(&rv::VillagerType::ALL, s));
        out.villager_profession = self
            .villager_profession
            .as_deref()
            .and_then(|s| debug_from_all(&rv::VillagerProfession::ALL, s));
        out.villager_level = self
            .villager_level
            .as_deref()
            .and_then(|s| debug_from_all(&rv::VillagerLevel::ALL, s));
        out.axolotl = self
            .axolotl
            .as_deref()
            .and_then(|s| debug_from_all(&rv::AxolotlVariant::ALL, s));
        out.tropical_fish = self.tropical_fish.as_ref().and_then(|fish| {
            let shape = match fish.shape.as_str() {
                "Small" => rv::TropicalFishShape::Small,
                "Large" => rv::TropicalFishShape::Large,
                _ => return None,
            };
            let pattern = debug_from_all(&rv::TropicalFishPattern::ALL, &fish.pattern)?;
            let base_color = sheep_color_from(&fish.base_color)?;
            let pattern_color = sheep_color_from(&fish.pattern_color)?;
            Some(rv::TropicalFishVariant {
                shape,
                pattern,
                base_color,
                pattern_color,
            })
        });
        out.fox = match self.fox.as_deref() {
            Some("Red") => Some(rv::FoxVariant::Red),
            Some("Snow") => Some(rv::FoxVariant::Snow),
            _ => None,
        };
        out.fox_sleeping = self.fox_sleeping;
        out.rabbit = self
            .rabbit
            .as_deref()
            .and_then(|s| debug_from_all(&rv::RabbitVariant::ALL, s));
        out.llama_color = self
            .llama_color
            .as_deref()
            .and_then(|s| debug_from_all(&rv::LlamaColor::ALL, s));
        out.llama_decor = self.llama_decor.as_deref().and_then(|name| {
            if name == "None" {
                Some(rv::LlamaDecor::None)
            } else if name == "Trader" {
                Some(rv::LlamaDecor::Trader)
            } else if let Some(color) = name
                .strip_prefix("Carpet(")
                .and_then(|rest| rest.strip_suffix(')'))
            {
                sheep_color_from(color).map(rv::LlamaDecor::Carpet)
            } else {
                None
            }
        });
        out.llama_trader = self.llama_trader;
        out.wolf_collar = self.wolf_collar.as_deref().and_then(sheep_color_from);
        out.mooshroom = self.mooshroom.as_deref().map(MooshroomVariant::from_name);
        out.mooshroom_effect_id = self.mooshroom_effect_id;
        out.mooshroom_effect_duration = self.mooshroom_effect_duration.unwrap_or(0);
        out.snow_golem_pumpkin = self.snow_golem_pumpkin;
        out.panda_main_gene = self
            .panda_main_gene
            .as_deref()
            .map(crate::entity::mob::PandaGene::by_name);
        out.panda_hidden_gene = self
            .panda_hidden_gene
            .as_deref()
            .map(crate::entity::mob::PandaGene::by_name);
        out
    }
}

fn pos_to_array(pos: crate::world::gen::feature::Pos) -> [i32; 3] {
    [pos.x, pos.y, pos.z]
}

fn pos_from_array(pos: [i32; 3]) -> crate::world::gen::feature::Pos {
    crate::world::gen::feature::Pos::new(pos[0], pos[1], pos[2])
}

impl SavedVillager {
    /// Capture l'état complet d'un villageois.
    pub fn from_state(state: &crate::entity::villager::VillagerState) -> Self {
        let activity = match state.activity {
            crate::entity::villager::VillagerActivity::Idle => "idle",
            crate::entity::villager::VillagerActivity::Wander => "wander",
            crate::entity::villager::VillagerActivity::GoToBed => "go_to_bed",
            crate::entity::villager::VillagerActivity::GoToWork => "go_to_work",
            crate::entity::villager::VillagerActivity::Restock => "restock",
            crate::entity::villager::VillagerActivity::Panic => "panic",
            crate::entity::villager::VillagerActivity::Trade => "trade",
            crate::entity::villager::VillagerActivity::PreRaid => "pre_raid",
            crate::entity::villager::VillagerActivity::Raid => "raid",
            crate::entity::villager::VillagerActivity::Hide => "hide",
        };
        Self {
            profession: state.data.profession.id().to_string(),
            level: state.data.level,
            xp: state.data.xp,
            seed: state.seed,
            uses: state.uses.clone(),
            home: state.home.map(pos_to_array),
            job_site: state.job_site.map(pos_to_array),
            meeting: state.meeting.map(pos_to_array),
            anchor: SavedVec3::from_vec(state.anchor),
            activity: activity.to_string(),
            target: state.target.map(SavedVec3::from_vec),
            target_ticks: state.target_ticks,
            wander_pause: state.wander_pause,
            night: state.night,
            sleeping: state.sleeping,
            biome: state.biome.clone(),
            villager_type: state.villager_type.clone(),
            gossips_nbt: {
                let tag = state.gossips.store();
                let has = tag.as_list().is_some_and(|list| !list.is_empty());
                has.then(|| crate::minecraft_data::tag_to_hex(&tag))
            },
            offers_nbt: {
                if state.offers.is_empty() {
                    None
                } else {
                    let tag = crate::minecraft_data::merchant_offers_to_nbt(
                        &state.offers,
                        &state.uses,
                        &state.offer_raw,
                    );
                    Some(crate::minecraft_data::tag_to_hex(&tag))
                }
            },
            last_gossip_decay_time: state.last_gossip_decay_time,
            last_gossip_time: state.last_gossip_time,
            game_time: state.game_time,
            last_restock_game_time: state.last_restock_game_time,
            number_of_restocks_today: state.number_of_restocks_today,
            last_restock_check_day_time: state.last_restock_check_day_time,
            update_merchant_timer: state.update_merchant_timer,
            increase_profession_level_on_update: state.increase_profession_level_on_update,
            food_level: state.food_level,
            inventory: state
                .inventory
                .iter()
                .copied()
                .map(SavedVehicleStack::from_stack)
                .collect(),
            extra: HashMap::new(),
        }
    }

    /// Reconstruit l'état (`None` si la profession est inconnue).
    pub fn to_state(&self) -> Option<crate::entity::villager::VillagerState> {
        use crate::entity::villager::VillagerActivity;
        let profession = crate::minecraft_data::Profession::from_id(&self.profession)?;
        let mut state = crate::entity::villager::VillagerState::new(profession, self.seed);
        state.data.level = self
            .level
            .clamp(1, crate::minecraft_data::MAX_VILLAGER_LEVEL);
        state.data.xp = self.xp;
        // Offres : NBT complet s'il est présent (offres importées/altérées,
        // usages et compounds inconnus), sinon régénération déterministe.
        if let Some(tag) = self
            .offers_nbt
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag)
        {
            state.load_offers_nbt(&tag);
        } else {
            state.offers =
                crate::minecraft_data::trades_for(profession, state.data.level, self.seed);
            state.uses = vec![0; state.offers.len()];
        }
        if state.uses.len() < self.uses.len() {
            state.uses.resize(self.uses.len(), 0);
        }
        for (slot, used) in state.uses.iter_mut().zip(self.uses.iter()) {
            *slot = *used;
        }
        if let Some(tag) = self
            .gossips_nbt
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag)
        {
            state.gossips = crate::entity::villager::GossipContainer::new();
            state.gossips.update(&tag);
        }
        state.last_gossip_decay_time = self.last_gossip_decay_time;
        state.last_gossip_time = self.last_gossip_time;
        state.game_time = self.game_time;
        state.last_restock_game_time = self.last_restock_game_time;
        state.number_of_restocks_today = self.number_of_restocks_today;
        state.last_restock_check_day_time = self.last_restock_check_day_time;
        state.update_merchant_timer = self.update_merchant_timer;
        state.increase_profession_level_on_update = self.increase_profession_level_on_update;
        state.food_level = self.food_level;
        if !self.inventory.is_empty() {
            state.inventory = vec![crate::inventory::ItemStack::EMPTY; self.inventory.len()];
            for (dst, src) in state.inventory.iter_mut().zip(self.inventory.iter()) {
                *dst = src.clone().to_stack();
            }
        }
        state.home = self.home.map(pos_from_array);
        state.job_site = self.job_site.map(pos_from_array);
        state.meeting = self.meeting.map(pos_from_array);
        state.anchor = self.anchor.to_vec();
        state.activity = match self.activity.as_str() {
            "wander" => VillagerActivity::Wander,
            "go_to_bed" => VillagerActivity::GoToBed,
            "go_to_work" => VillagerActivity::GoToWork,
            "restock" => VillagerActivity::Restock,
            "panic" => VillagerActivity::Panic,
            "trade" => VillagerActivity::Trade,
            "pre_raid" => VillagerActivity::PreRaid,
            "raid" => VillagerActivity::Raid,
            "hide" => VillagerActivity::Hide,
            _ => VillagerActivity::Idle,
        };
        state.target = self.target.map(SavedVec3::to_vec);
        state.target_ticks = self.target_ticks;
        state.wander_pause = self.wander_pause;
        state.night = self.night;
        state.sleeping = self.sleeping;
        state.biome = self.biome.clone();
        state.villager_type = self.villager_type.clone();
        Some(state)
    }
}

/// Pile d'un item Vanilla par nom (`saddle`, `iron_horse_armor`…).
fn horse_item_stack(name: &str) -> Option<SavedVehicleStack> {
    let id = crate::minecraft_data::item_id_by_name(name)?;
    Some(SavedVehicleStack {
        id: u16::try_from(id).ok()?,
        count: 1,
        item: true,
        damage: 0,
        meta: None,
        raw: None,
    })
}

/// Nom Vanilla d'une pile persistée (item ou bloc).
fn horse_item_name(stack: &SavedVehicleStack) -> &'static str {
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
    } else {
        crate::minecraft_data::block_name(stack.id)
    }
}

/// Nom d'item de l'armure de cheval (`Horse.getArmor`).
fn horse_armor_item_name(armor: crate::render::entity::variants::HorseArmor) -> &'static str {
    use crate::render::entity::variants::HorseArmor;
    match armor {
        HorseArmor::Leather => "leather_horse_armor",
        HorseArmor::Iron => "iron_horse_armor",
        HorseArmor::Gold => "golden_horse_armor",
        HorseArmor::Diamond => "diamond_horse_armor",
    }
}

/// `Horse.isArmor(ItemStack)` : seules les quatre armures de cheval.
fn horse_armor_from_item_name(
    name: &str,
) -> Option<crate::render::entity::variants::HorseArmor> {
    use crate::render::entity::variants::HorseArmor;
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "leather_horse_armor" => Some(HorseArmor::Leather),
        "iron_horse_armor" => Some(HorseArmor::Iron),
        "golden_horse_armor" | "gold_horse_armor" => Some(HorseArmor::Gold),
        "diamond_horse_armor" => Some(HorseArmor::Diamond),
        _ => None,
    }
}

fn saved_leash(holder: Option<&crate::entity::leash::LeashHolder>) -> Option<SavedLeash> {
    match holder {
        Some(crate::entity::leash::LeashHolder::Player { uuid: Some(uuid) }) => Some(SavedLeash {
            uuid: Some(*uuid),
            mob_uid: None,
            pos: None,
        }),
        Some(crate::entity::leash::LeashHolder::Mob { uid, uuid }) => Some(SavedLeash {
            uuid: *uuid,
            mob_uid: Some(*uid),
            pos: None,
        }),
        Some(crate::entity::leash::LeashHolder::Knot { x, y, z }) => Some(SavedLeash {
            uuid: None,
            mob_uid: None,
            pos: Some([*x, *y, *z]),
        }),
        // `Player { uuid: None }` n'est pas persistable sans inventer d'UUID.
        _ => None,
    }
}

fn leash_from_saved(saved: &SavedLeash) -> Option<crate::entity::leash::LeashHolder> {
    if let Some(uid) = saved.mob_uid {
        Some(crate::entity::leash::LeashHolder::Mob {
            uid,
            uuid: saved.uuid,
        })
    } else if let Some(uuid) = saved.uuid {
        Some(crate::entity::leash::LeashHolder::Player { uuid: Some(uuid) })
    } else {
        saved.pos.map(|[x, y, z]| crate::entity::leash::LeashHolder::Knot { x, y, z })
    }
}

fn saved_equipment_slot(eq: &crate::entity::mob::EquippedItem) -> SavedEquipmentSlot {
    SavedEquipmentSlot {
        id: eq.stack.id,
        count: eq.stack.count,
        item: eq.stack.item,
        damage: eq.stack.damage,
        meta: eq.meta.as_ref().map(SavedItemMeta::from_meta),
        raw: eq
            .raw
            .as_ref()
            .map(crate::minecraft_data::tag_to_hex),
    }
}

fn equipment_slot_from_saved(
    saved: &SavedEquipmentSlot,
    drop_chance: f32,
) -> crate::entity::mob::EquippedItem {
    crate::entity::mob::EquippedItem {
        stack: crate::inventory::ItemStack {
            id: saved.id,
            count: saved.count,
            item: saved.item,
            damage: saved.damage,
            ..Default::default()
        },
        meta: saved.meta.as_ref().map(SavedItemMeta::to_meta),
        raw: saved
            .raw
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag),
        drop_chance,
    }
}

impl SavedMob {
    /// Capture un mob vivant.
    pub fn from_mob(mob: &crate::entity::mob::Mob) -> Self {
        let mut variants = SavedMobVariants::from_variants(&mob.variants);
        variants.frog = mob
            .frog
            .as_ref()
            .map(|st| st.variant.name().to_string());
        Self {
            kind: mob.kind.info().name.to_string(),
            position: SavedVec3::from_vec(mob.position),
            velocity: SavedVec3::from_vec(mob.velocity),
            yaw: mob.yaw,
            head_yaw: mob.head_yaw,
            head_pitch: mob.head_pitch,
            health: mob.health,
            on_ground: mob.on_ground,
            baby: mob.baby,
            baby_age: mob.baby_age,
            tadpole_age: mob.tadpole_age,
            from_bucket: mob.from_bucket,
            age_ticks: mob.age_ticks,
            size: mob.size,
            rng: mob.rng,
            in_love: mob.in_love,
            breed_cooldown: mob.breed_cooldown,
            love_cause: mob.love_cause,
            forced_age: mob.forced_age,
            fox_trusted: mob.fox_trusted_uuids(),
            tame: mob.tame,
            owner: mob.owner,
            sitting: mob.sitting,
            trusting: mob.trusting,
            horse_temper: mob.horse_temper,
            uid: (mob.uid != 0).then_some(mob.uid),
            java_uuid: mob.java_uuid,
            custom_name: mob.custom_name.clone(),
            is_johnny: mob.is_johnny,
            custom_name_visible: mob.custom_name_visible,
            silent: mob.silent,
            left_handed: mob.left_handed,
            no_ai: mob.no_ai,
            glowing: mob.glowing,
            invulnerable: mob.invulnerable,
            boss_id: mob.boss_id,
            raid: mob.raid,
            variants,
            goat_screaming: mob.goat.as_ref().map(|g| g.screaming),
            camel_last_pose_tick: mob
                .camel
                .as_ref()
                .map(|st| st.last_pose_change_tick),
            shulker: mob.shulker.as_ref().map(|st| SavedShulker {
                attach_face: shulker_face_name(st.attach_face).to_string(),
                raw_peek: st.raw_peek,
                color: st.color.map(sheep_color_name),
            }),
            turtle: mob.turtle.as_ref().map(|st| SavedTurtle {
                has_egg: st.has_egg,
                home_pos: st.home_pos,
                travel_pos: st.travel_pos,
            }),
            dolphin: mob.dolphin.as_ref().map(|d| SavedDolphin {
                moistness: d.moistness_level,
                got_fish: d.got_fish,
                treasure_pos: d.treasure_pos,
            }),
            villager: mob.villager.as_ref().map(SavedVillager::from_state),
            horse_movement_speed: mob.horse_movement_speed,
            horse_jump_strength: mob.horse_jump_strength,
            horse_max_health: mob.horse_max_health,
            horse_tamed: mob.horse_tamed,
            skeleton_trap: mob.skeleton_trap,
            skeleton_trap_time: mob.skeleton_trap_time,
            horse_owner: mob.horse_owner,
            horse_saddle: mob
                .horse_saddled
                .then(|| horse_item_stack("saddle"))
                .flatten(),
            horse_armor_item: mob
                .variants
                .horse_armor
                .and_then(|a| horse_item_stack(horse_armor_item_name(a))),
            horse_chest: mob.horse_chest,
            horse_storage: mob
                .horse_storage
                .iter()
                .copied()
                .map(SavedVehicleStack::from_stack)
                .collect(),
            llama_strength: matches!(mob.kind, crate::entity::registry::MobKind::Llama | crate::entity::registry::MobKind::TraderLlama)
                .then(|| mob.llama_strength()),
            leash: saved_leash(mob.leash.as_ref()),
            absorption: mob.absorption,
            hurt_time: mob.hurt_time,
            death_time: mob.death_time,
            death_loot_dropped: mob.death_loot_dropped,
            fire_ticks: mob.fire_ticks,
            ticks_frozen: mob.ticks_frozen,
            air_supply: Some(mob.air_supply),
            fall_distance: mob.fall_distance,
            despawn_delay: mob.despawn_delay,
            more_carrot_ticks: mob.more_carrot_ticks,
            wander_target: mob.ai.wander_target,
            active_effects_nbt: {
                let tag = mob.effects.to_nbt();
                let has = tag.as_list().is_some_and(|list| !list.is_empty());
                has.then(|| crate::minecraft_data::tag_to_hex(&tag))
            },
            attributes_nbt: {
                let tag = mob.attributes.to_nbt();
                let has = tag.as_list().is_some_and(|list| !list.is_empty());
                has.then(|| crate::minecraft_data::tag_to_hex(&tag))
            },
            goal_nbt: {
                let mut tag = Tag::Compound(Vec::new());
                mob.write_goal_nbt(&mut tag);
                let has = tag
                    .as_compound()
                    .is_some_and(|entries| !entries.is_empty());
                has.then(|| crate::minecraft_data::tag_to_hex(&tag))
            },
            equipment: {
                let e = &mob.equipment;
                let slots = [
                    saved_equipment_slot(&e.feet),
                    saved_equipment_slot(&e.legs),
                    saved_equipment_slot(&e.chest),
                    saved_equipment_slot(&e.head),
                    saved_equipment_slot(&e.main_hand),
                    saved_equipment_slot(&e.off_hand),
                ];
                if e.is_empty() {
                    Vec::new()
                } else {
                    slots.to_vec()
                }
            },
            armor_drop_chances: mob.equipment.armor_drop_chances.to_vec(),
            hand_drop_chances: mob.equipment.hand_drop_chances.to_vec(),
            can_pick_up_loot: Some(mob.can_pick_up_loot),
            persistence_required: Some(mob.persistence_required),
            extra: HashMap::new(),
        }
    }

    /// Reconstruit le mob (`None` si le `kind` est inconnu du registre).
    pub fn to_mob(&self, rng: &mut u32) -> Option<crate::entity::mob::Mob> {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        let kind = MobKind::from_name(&self.kind)?;
        let mut mob = Mob::new(kind, self.position.to_vec(), rng);
        if let Some(uid) = self.uid {
            mob.uid = uid;
            crate::entity::ai::entity_view::reserve_mob_uid(uid);
        }
        mob.velocity = self.velocity.to_vec();
        mob.yaw = self.yaw;
        mob.head_yaw = self.head_yaw;
        mob.head_pitch = self.head_pitch;
        // Nouvelle entité chargée : aucun balayage d'interpolation.
        mob.prev_position = mob.position;
        mob.prev_yaw = mob.yaw;
        mob.prev_head_yaw = mob.head_yaw;
        mob.prev_head_pitch = mob.head_pitch;
        mob.health = self.health.max(0.0);
        mob.on_ground = self.on_ground;
        mob.baby = self.baby;
        mob.baby_age = self.baby_age;
        mob.tadpole_age = self.tadpole_age.clamp(0, crate::entity::mob::TADPOLE_TICKS_TO_FROG);
        mob.from_bucket = self.from_bucket || kind == MobKind::Tadpole;
        mob.age_ticks = self.age_ticks;
        mob.size = self.size.max(1);
        mob.rng = if self.rng == 0 { mob.rng } else { self.rng };
        mob.in_love = self.in_love;
        mob.breed_cooldown = self.breed_cooldown;
        mob.love_cause = self.love_cause;
        mob.forced_age = self.forced_age;
        mob.fox_trusted = [None, None];
        for uuid in &self.fox_trusted {
            if mob.fox_trusted[0].is_none() || mob.fox_trusted[1].is_none() {
                mob.fox_add_trusted(*uuid);
            }
        }
        mob.tame = self.tame;
        mob.owner = self.owner;
        mob.sitting = self.sitting;
        // `TamableAnimal.readAdditionalSaveData` : `setInSittingPose(orderedToSit)`.
        mob.in_sitting_pose = self.sitting;
        mob.trusting = self.trusting;
        mob.horse_temper = self.horse_temper;
        mob.java_uuid = self.java_uuid;
        mob.set_custom_name(self.custom_name.clone());
        mob.is_johnny = self.is_johnny;
        mob.custom_name_visible = self.custom_name_visible;
        mob.silent = self.silent;
        mob.left_handed = self.left_handed;
        mob.no_ai = self.no_ai;
        mob.glowing = self.glowing;
        mob.invulnerable = self.invulnerable;
        mob.boss_id = self.boss_id;
        mob.raid = self.raid;
        mob.variants = self.variants.to_variants();
        mob.fox_refresh_target_selector();
        mob.rabbit_refresh_variant_goals();
        if let Some(variant) = self
            .variants
            .frog
            .as_deref()
            .and_then(crate::entity::drops::FrogVariant::from_name)
        {
            if let Some(st) = mob.frog.as_mut() {
                st.variant = variant;
            }
        }
        if let (Some(screaming), Some(goat)) = (self.goat_screaming, mob.goat.as_mut()) {
            goat.screaming = screaming;
        }
        if let (Some(tick), Some(camel)) = (self.camel_last_pose_tick, mob.camel.as_mut()) {
            camel.last_pose_change_tick = tick;
        }
        if let Some(saved) = self.dolphin.as_ref() {
            if let Some(st) = mob.dolphin.as_mut() {
                st.moistness_level = saved.moistness;
                st.got_fish = saved.got_fish;
                st.treasure_pos = saved.treasure_pos;
            }
        }
        if let Some(saved) = self.shulker.as_ref() {
            if let Some(st) = mob.shulker.as_mut() {
                st.attach_face = shulker_face_from_name(&saved.attach_face)
                    .unwrap_or(crate::world::chunk::Face::Down);
                st.raw_peek = saved.raw_peek.clamp(0, 100);
                st.color = saved.color.as_deref().and_then(sheep_color_from);
            }
        }
        if let (Some(saved), Some(st)) = (self.turtle.as_ref(), mob.turtle.as_mut()) {
            st.has_egg = saved.has_egg;
            st.home_pos = saved.home_pos;
            st.travel_pos = saved.travel_pos;
        }
        mob.villager = self.villager.as_ref().and_then(SavedVillager::to_state);
        if self.horse_max_health > 0.0 {
            mob.horse_max_health = self.horse_max_health;
        }
        if self.horse_movement_speed > 0.0 {
            mob.horse_movement_speed = self.horse_movement_speed;
        }
        if self.horse_jump_strength > 0.0 {
            mob.horse_jump_strength = self.horse_jump_strength;
        }
        mob.horse_tamed = self.horse_tamed;
        mob.skeleton_trap = self.skeleton_trap;
        mob.skeleton_trap_time = self.skeleton_trap_time;
        mob.horse_owner = self.horse_owner;
        mob.horse_saddled = self.horse_saddle.is_some();
        if let Some(armor) = self
            .horse_armor_item
            .as_ref()
            .and_then(|stack| horse_armor_from_item_name(horse_item_name(stack)))
        {
            mob.variants.horse_armor = Some(armor);
        }
        mob.horse_chest = self.horse_chest;
        if let Some(strength) = self.llama_strength {
            mob.set_llama_strength(strength);
        }
        if crate::entity::mob::is_horse_like(kind) && !self.horse_storage.is_empty() {
            let n = mob.horse_storage_slots();
            mob.horse_storage = vec![crate::inventory::ItemStack::EMPTY; n];
            for (dst, src) in mob.horse_storage.iter_mut().zip(self.horse_storage.iter()) {
                *dst = src.clone().to_stack();
            }
        }
        mob.leash = self.leash.as_ref().and_then(leash_from_saved);
        mob.absorption = self.absorption;
        mob.hurt_time = self.hurt_time;
        mob.death_time = self.death_time;
        mob.death_loot_dropped = self.death_loot_dropped;
        if let Some(v) = self.can_pick_up_loot {
            mob.can_pick_up_loot = v;
        }
        if let Some(v) = self.persistence_required {
            mob.persistence_required = v;
        }
        mob.fire_ticks = self.fire_ticks;
        mob.ticks_frozen = self
            .ticks_frozen
            .clamp(0, crate::entity::breath::TICKS_REQUIRED_TO_FREEZE);
        if let Some(air) = self.air_supply {
            mob.air_supply = air.clamp(i16::MIN as i32, i16::MAX as i32);
        }
        mob.fall_distance = self.fall_distance.max(0.0);
        mob.despawn_delay = self.despawn_delay;
        mob.more_carrot_ticks = self.more_carrot_ticks.max(0);
        mob.ai.wander_target = self.wander_target;
        if let Some(tag) = self
            .active_effects_nbt
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag)
        {
            mob.effects = crate::entity::effect::ActiveEffects::from_nbt(&tag);
        }
        if let Some(tag) = self
            .attributes_nbt
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag)
        {
            mob.load_attributes_nbt(&tag);
        }
        if let Some(tag) = self
            .goal_nbt
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag)
        {
            mob.apply_goal_nbt(&tag);
        }
        // Le chargement des attributs peut avoir réécrit le modificateur
        // d'armure couvert : on le resynchronise sur `raw_peek` (fermé = +20).
        if kind == crate::entity::registry::MobKind::Shulker {
            mob.resync_shulker_covered_armor();
        }
        let default_chance = crate::world::java_entity::DEFAULT_EQUIPMENT_DROP_CHANCE;
        let armor_chance = |i: usize| {
            self.armor_drop_chances
                .get(i)
                .copied()
                .unwrap_or(default_chance)
        };
        let hand_chance = |i: usize| {
            self.hand_drop_chances
                .get(i)
                .copied()
                .unwrap_or(default_chance)
        };
        mob.equipment.armor_drop_chances =
            [armor_chance(0), armor_chance(1), armor_chance(2), armor_chance(3)];
        mob.equipment.hand_drop_chances = [hand_chance(0), hand_chance(1)];
        if !self.equipment.is_empty() {
            let slot = |i: usize, chance: f32| {
                self.equipment
                    .get(i)
                    .map(|saved| equipment_slot_from_saved(saved, chance))
                    .unwrap_or_else(|| crate::entity::mob::EquippedItem {
                        drop_chance: chance,
                        ..Default::default()
                    })
            };
            mob.equipment.feet = slot(0, armor_chance(0));
            mob.equipment.legs = slot(1, armor_chance(1));
            mob.equipment.chest = slot(2, armor_chance(2));
            mob.equipment.head = slot(3, armor_chance(3));
            mob.equipment.main_hand = slot(4, hand_chance(0));
            mob.equipment.off_hand = slot(5, hand_chance(1));
            mob.equipment.from_java = true;
        }
        // Borne les PV sur la santé max effective (loup apprivoisé = 20,
        // attributs de cheval restaurés, Health Boost éventuel).
        mob.health = mob.health.min(mob.max_health());
        Some(mob)
    }
}

impl SavedItemEntity {
    /// Capture une entité item (pile + `ItemMeta`, jamais perdue).
    pub fn from_item(item: &crate::entity::ItemEntity) -> Self {
        Self {
            item_id: item.item_id,
            block_id: item.block_id,
            count: item.count,
            position: SavedVec3::from_vec(item.position),
            velocity: SavedVec3::from_vec(item.velocity),
            on_ground: item.on_ground,
            age: item.age,
            pickup_delay: item.pickup_delay,
            health: item.health,
            bob_offs: item.bob_offs,
            yaw: item.yaw,
            java_uuid: item.java_uuid,
            meta: item.meta.as_ref().map(SavedItemMeta::from_meta),
            target: item.target,
            owner: item.owner.map(|owner| match owner {
                crate::entity::ItemOwner::Player => SavedItemOwner {
                    kind: "player".to_string(),
                    uid: 0,
                    baby: false,
                },
                crate::entity::ItemOwner::Mob {
                    uid,
                    kind,
                    baby,
                    ..
                } => SavedItemOwner {
                    kind: kind.path().to_string(),
                    uid,
                    baby,
                },
            }),
            extra: HashMap::new(),
        }
    }

    /// Reconstruit l'entité item.
    pub fn to_item(&self, rng: &mut u32) -> crate::entity::ItemEntity {
        let mut item = crate::entity::ItemEntity::spawn_item(
            self.item_id,
            self.block_id,
            self.count,
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
            rng,
        );
        item.position = self.position.to_vec();
        item.prev_position = self.position.to_vec();
        item.velocity = self.velocity.to_vec();
        item.on_ground = self.on_ground;
        item.age = self.age;
        item.pickup_delay = self.pickup_delay;
        item.health = self.health;
        item.bob_offs = self.bob_offs;
        item.yaw = self.yaw;
        item.java_uuid = self.java_uuid;
        item.meta = self.meta.as_ref().map(SavedItemMeta::to_meta);
        item.target = self.target;
        item.owner = self.owner.as_ref().and_then(|owner| {
            if owner.kind == "player" {
                Some(crate::entity::ItemOwner::Player)
            } else {
                crate::entity::registry::MobKind::from_name(&owner.kind).map(|kind| {
                    crate::entity::ItemOwner::Mob {
                        uid: owner.uid,
                        kind,
                        baby: owner.baby,
                        java_uuid: None,
                    }
                })
            }
        });
        item
    }
}

impl SavedArmorStand {
    fn item_from(item: &crate::entity::mob::EquippedItem) -> SavedStandItem {
        SavedStandItem {
            id: item.stack.id,
            count: item.stack.count,
            item: item.stack.item,
            damage: item.stack.damage,
        }
    }

    fn item_to(saved: SavedStandItem) -> crate::entity::mob::EquippedItem {
        if saved.count == 0 || saved.id == 0 {
            return crate::entity::mob::EquippedItem::default();
        }
        crate::entity::mob::EquippedItem {
            stack: crate::inventory::ItemStack {
                id: saved.id,
                count: saved.count,
                item: saved.item,
                damage: saved.damage,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub fn from_armor_stand(stand: &crate::entity::armor_stand::ArmorStand) -> Self {
        use crate::entity::armor_stand::PosePart;
        let pose = |part: PosePart| {
            let r = stand.pose(part);
            [r.x, r.y, r.z]
        };
        Self {
            position: SavedVec3::from_vec(stand.position),
            velocity: SavedVec3::from_vec(stand.velocity),
            yaw: stand.yaw,
            pitch: stand.pitch,
            on_ground: stand.on_ground,
            no_gravity: stand.no_gravity,
            health: stand.health,
            invisible: stand.invisible,
            small: stand.small,
            show_arms: stand.show_arms,
            no_base_plate: stand.no_base_plate,
            marker: stand.marker,
            disabled_slots: stand.disabled_slots,
            poses: [
                pose(PosePart::Head),
                pose(PosePart::Body),
                pose(PosePart::LeftArm),
                pose(PosePart::RightArm),
                pose(PosePart::LeftLeg),
                pose(PosePart::RightLeg),
            ],
            armor: [
                Self::item_from(&stand.equipment.feet),
                Self::item_from(&stand.equipment.legs),
                Self::item_from(&stand.equipment.chest),
                Self::item_from(&stand.equipment.head),
            ],
            hands: [
                Self::item_from(&stand.equipment.main_hand),
                Self::item_from(&stand.equipment.off_hand),
            ],
            armor_meta: {
                let metas: Vec<Option<SavedItemMeta>> = [
                    &stand.equipment.feet,
                    &stand.equipment.legs,
                    &stand.equipment.chest,
                    &stand.equipment.head,
                ]
                .iter()
                .map(|eq| eq.meta.as_ref().map(SavedItemMeta::from_meta))
                .collect();
                if metas.iter().all(Option::is_none) {
                    Vec::new()
                } else {
                    metas
                }
            },
            hands_meta: {
                let metas: Vec<Option<SavedItemMeta>> =
                    [&stand.equipment.main_hand, &stand.equipment.off_hand]
                        .iter()
                        .map(|eq| eq.meta.as_ref().map(SavedItemMeta::from_meta))
                        .collect();
                if metas.iter().all(Option::is_none) {
                    Vec::new()
                } else {
                    metas
                }
            },
            armor_raw: {
                let raws: Vec<Option<String>> = [
                    &stand.equipment.feet,
                    &stand.equipment.legs,
                    &stand.equipment.chest,
                    &stand.equipment.head,
                ]
                .iter()
                .map(|eq| eq.raw.as_ref().map(crate::minecraft_data::tag_to_hex))
                .collect();
                if raws.iter().all(Option::is_none) {
                    Vec::new()
                } else {
                    raws
                }
            },
            hands_raw: {
                let raws: Vec<Option<String>> =
                    [&stand.equipment.main_hand, &stand.equipment.off_hand]
                        .iter()
                        .map(|eq| eq.raw.as_ref().map(crate::minecraft_data::tag_to_hex))
                        .collect();
                if raws.iter().all(Option::is_none) {
                    Vec::new()
                } else {
                    raws
                }
            },
            uuid: stand.uuid,
            custom_name: stand.custom_name.clone(),
            extra: HashMap::new(),
        }
    }

    pub fn to_armor_stand(&self) -> crate::entity::armor_stand::ArmorStand {
        use crate::entity::armor_stand::{ArmorStand, PosePart, Rotations};
        let mut stand = ArmorStand::new(self.position.to_vec(), self.yaw, self.uuid);
        stand.velocity = self.velocity.to_vec();
        stand.pitch = self.pitch;
        stand.on_ground = self.on_ground;
        stand.no_gravity = self.no_gravity;
        stand.health = if self.health > 0.0 { self.health } else { 20.0 };
        stand.invisible = self.invisible;
        stand.small = self.small;
        stand.show_arms = self.show_arms;
        stand.no_base_plate = self.no_base_plate;
        stand.marker = self.marker;
        stand.disabled_slots = self.disabled_slots;
        stand.custom_name = self.custom_name.clone();
        for (part, rot) in PosePart::ALL.iter().zip(self.poses) {
            stand.set_pose(*part, Rotations::new(rot[0], rot[1], rot[2]));
        }
        let restore_slot = |item: SavedStandItem,
                            meta: Option<&SavedItemMeta>,
                            raw: Option<&String>| {
            let mut eq = Self::item_to(item);
            eq.meta = meta.map(SavedItemMeta::to_meta);
            eq.raw = raw
                .map(String::as_str)
                .and_then(crate::minecraft_data::hex_to_tag);
            eq
        };
        stand.equipment.feet = restore_slot(
            self.armor[0],
            self.armor_meta.get(0).and_then(Option::as_ref),
            self.armor_raw.get(0).and_then(Option::as_ref),
        );
        stand.equipment.legs = restore_slot(
            self.armor[1],
            self.armor_meta.get(1).and_then(Option::as_ref),
            self.armor_raw.get(1).and_then(Option::as_ref),
        );
        stand.equipment.chest = restore_slot(
            self.armor[2],
            self.armor_meta.get(2).and_then(Option::as_ref),
            self.armor_raw.get(2).and_then(Option::as_ref),
        );
        stand.equipment.head = restore_slot(
            self.armor[3],
            self.armor_meta.get(3).and_then(Option::as_ref),
            self.armor_raw.get(3).and_then(Option::as_ref),
        );
        stand.equipment.main_hand = restore_slot(
            self.hands[0],
            self.hands_meta.get(0).and_then(Option::as_ref),
            self.hands_raw.get(0).and_then(Option::as_ref),
        );
        stand.equipment.off_hand = restore_slot(
            self.hands[1],
            self.hands_meta.get(1).and_then(Option::as_ref),
            self.hands_raw.get(1).and_then(Option::as_ref),
        );
        stand.equipment.from_java = self
            .armor_meta
            .iter()
            .any(Option::is_some)
            || self.hands_meta.iter().any(Option::is_some)
            || self.armor_raw.iter().any(Option::is_some)
            || self.hands_raw.iter().any(Option::is_some);
        stand
    }
}

/// `Item.tag` d'un cadre (`ItemFrame.item_raw` est le compound `Item`).
///
/// Le compound complet est conservé (`SavedItemMeta::nbt`), donc les champs
/// non modélisés (`map`, `display`, `AttributeModifiers`…) survivent à
/// l'aller-retour natif, pas seulement les enchantements et `Damage`.
fn frame_item_meta(
    frame: &crate::entity::decoration::ItemFrame,
) -> Option<SavedItemMeta> {
    let tag = frame.item_raw.as_ref()?.get("tag")?;
    if tag.as_compound().is_none() {
        return None;
    }
    let meta = crate::minecraft_data::ItemMeta::from_nbt(tag);
    Some(SavedItemMeta::from_meta_preserving(&meta, Some(tag)))
}

impl SavedDecoration {
    pub fn from_decoration(
        decoration: &crate::entity::decoration::Decoration,
    ) -> Self {
        use crate::entity::decoration::Decoration;
        match decoration {
            Decoration::Frame(frame) => Self {
                kind: if frame.glow {
                    "glow_item_frame".to_string()
                } else {
                    "item_frame".to_string()
                },
                tile: frame.tile,
                direction: crate::entity::decoration::face_3d_data(frame.direction),
                rotation: frame.rotation,
                item_id: frame.item.id,
                item: frame.item.item,
                item_count: frame.item.count,
                item_meta: frame_item_meta(frame),
                variant: String::new(),
                uuid: frame.uuid,
                extra: HashMap::new(),
            },
            Decoration::Painting(painting) => Self {
                kind: "painting".to_string(),
                tile: painting.tile,
                direction: crate::entity::decoration::face_3d_data(painting.direction),
                rotation: 0,
                item_id: 0,
                item: false,
                item_count: 0,
                item_meta: None,
                variant: painting.variant.clone(),
                uuid: painting.uuid,
                extra: HashMap::new(),
            },
        }
    }

    pub fn to_decoration(&self) -> Option<crate::entity::decoration::Decoration> {
        use crate::entity::decoration::{Decoration, ItemFrame, Painting};
        let direction = crate::entity::decoration::face_from_3d_data(self.direction);
        match self.kind.as_str() {
            "item_frame" | "glow_item_frame" => {
                let mut frame =
                    ItemFrame::new(self.tile, direction, self.kind == "glow_item_frame", self.uuid);
                frame.set_rotation(self.rotation);
                if self.item_id != 0 && self.item_count != 0 {
                    frame.item = crate::inventory::ItemStack {
                        id: self.item_id,
                        count: self.item_count,
                        item: self.item,
                        ..Default::default()
                    };
                    if let Some(saved_meta) = &self.item_meta {
                        // Reconstruit `id`/`Count`/`tag` comme `ItemFrame.set_item_meta`,
                        // puis réécrit `tag` avec le compound exact sauvegardé
                        // (aucun champ inconnu perdu).
                        frame.set_item_meta(&saved_meta.to_meta());
                        if let (Some(tag), Some(raw)) =
                            (saved_meta.raw_tag(), frame.item_raw.as_mut())
                        {
                            raw.set("tag", tag);
                        }
                    }
                }
                Some(Decoration::Frame(frame))
            }
            "painting" => Painting::new(self.tile, direction, &self.variant, self.uuid)
                .map(Decoration::Painting),
            _ => None,
        }
    }
}

/// Nom Java (`minecraft:…`) d'une pile moteur, pour vérifier qu'un compound
/// brut/métadonnée de slot appartient toujours à la pile courante.
fn stack_java_id(stack: crate::inventory::ItemStack) -> Option<String> {
    if stack.is_empty() {
        return None;
    }
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "?").then_some(name)
    }?;
    Some(if name.starts_with("minecraft:") {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    })
}

/// `SavedVehicleStack` d'un slot runtime en ignorant métadonnées/compound brut
/// devenus orphelins (pile remplacée par un autre item dans le même slot).
fn saved_vehicle_stack(
    stack: crate::inventory::ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    raw: Option<&mc_anvil::nbt::Tag>,
) -> SavedVehicleStack {
    let matches = match raw.and_then(|tag| tag.get("id")).and_then(Tag::as_str) {
        Some(id) => stack_java_id(stack).as_deref() == Some(id),
        None => true,
    };
    if matches {
        SavedVehicleStack::from_stack_with_meta(stack, meta, raw)
    } else {
        SavedVehicleStack::from_stack(stack)
    }
}

impl SavedVehicleStack {
    fn from_stack(stack: crate::inventory::ItemStack) -> Self {
        Self {
            id: stack.id,
            count: stack.count,
            item: stack.item,
            damage: stack.damage,
            meta: None,
            raw: None,
        }
    }

    /// Variante conservant les métadonnées et le compound brut d'une pile
    /// (quand l'appelant les possède : inventaires importés/édités).
    pub fn from_stack_with_meta(
        stack: crate::inventory::ItemStack,
        meta: Option<&crate::minecraft_data::ItemMeta>,
        raw: Option<&Tag>,
    ) -> Self {
        // La durabilité de la pile est le miroir de `ItemMeta.damage` ; si la
        // métadonnée n'en porte pas (0) mais que la pile est endommagée, on la
        // reporte pour ne jamais perdre le `Damage`.
        let effective_meta = meta.map(|m| {
            let mut m = m.clone();
            if m.damage == 0 && stack.damage != 0 {
                m.damage = stack.damage as i32;
            }
            m
        });
        Self {
            id: stack.id,
            count: stack.count,
            item: stack.item,
            damage: effective_meta.as_ref().map_or(stack.damage, |m| {
                m.damage.clamp(0, u16::MAX as i32) as u16
            }),
            meta: effective_meta
                .as_ref()
                .map(|m| SavedItemMeta::from_meta_preserving(m, raw)),
            raw: raw.map(crate::minecraft_data::tag_to_hex),
        }
    }

    /// Pile moteur relue (`ItemStack.damage` recopié depuis la métadonnée).
    pub fn to_stack(self) -> crate::inventory::ItemStack {
        crate::inventory::ItemStack {
            id: self.id,
            count: self.count,
            item: self.item,
            damage: self
                .meta
                .as_ref()
                .map_or(self.damage, |meta| {
                    let damage = meta.to_meta().damage;
                    if damage != 0 {
                        damage.clamp(0, u16::MAX as i32) as u16
                    } else {
                        self.damage
                    }
                }),
        }
    }

    /// Métadonnées relues (`None` si absentes).
    pub fn to_meta(&self) -> Option<crate::minecraft_data::ItemMeta> {
        self.meta.as_ref().map(|saved| {
            let mut meta = saved.to_meta();
            if meta.damage == 0 && self.damage != 0 {
                meta.damage = self.damage as i32;
            }
            meta
        })
    }

    /// Compound brut relu (`None` si absent/illisible).
    pub fn raw_tag(&self) -> Option<Tag> {
        self.raw
            .as_deref()
            .and_then(crate::minecraft_data::hex_to_tag)
    }
}

impl SavedBoat {
    /// Capture un bateau.
    pub fn from_boat(boat: &crate::world::vehicle::Boat) -> Self {
        Self {
            kind: boat.kind.item_name().to_string(),
            position: SavedVec3::from_vec(boat.position),
            velocity: SavedVec3::from_vec(boat.velocity),
            yaw: boat.yaw,
            passengers: boat.passengers,
            chest: boat.chest,
            inventory: boat
                .inventory
                .iter()
                .enumerate()
                .map(|(slot, stack)| {
                    saved_vehicle_stack(
                        *stack,
                        boat.inventory_meta
                            .get(slot)
                            .and_then(|meta| meta.as_ref()),
                        boat.inventory_raw
                            .get(slot)
                            .and_then(|raw| raw.as_ref()),
                    )
                })
                .collect(),
            water_ticks: boat.water_ticks,
            water_surface: boat.water_surface,
            extra: HashMap::new(),
        }
    }

    /// Reconstruit un bateau (`None` si l'essence est inconnue).
    pub fn to_boat(&self) -> Option<crate::world::vehicle::Boat> {
        use crate::world::vehicle::{Boat, BoatKind};
        let kind = BoatKind::ALL
            .into_iter()
            .find(|k| k.item_name() == self.kind)?;
        let mut boat = Boat::new(kind, self.position.to_vec());
        boat.velocity = self.velocity.to_vec();
        boat.yaw = self.yaw;
        boat.passengers = self.passengers;
        boat.chest = self.chest;
        if self.chest {
            boat.inventory = vec![crate::inventory::ItemStack::EMPTY; 27];
            boat.inventory_meta = vec![None; 27];
            boat.inventory_raw = vec![None; 27];
            for (slot, src) in self.inventory.iter().enumerate().take(27) {
                boat.inventory[slot] = src.clone().to_stack();
                boat.inventory_meta[slot] = src.to_meta();
                boat.inventory_raw[slot] = src.raw_tag();
            }
        }
        boat.water_ticks = self.water_ticks;
        boat.water_surface = self.water_surface;
        Some(boat)
    }
}

impl SavedMinecart {
    /// Capture un wagonnet (inventaire + mèche).
    pub fn from_minecart(cart: &crate::world::vehicle::Minecart) -> Self {
        Self {
            kind: cart.kind.entity_name().to_string(),
            position: SavedVec3::from_vec(cart.position),
            velocity: SavedVec3::from_vec(cart.velocity),
            on_rail: cart.on_rail,
            passengers: cart.passengers,
            inventory: cart
                .inventory
                .iter()
                .enumerate()
                .map(|(slot, stack)| {
                    saved_vehicle_stack(
                        *stack,
                        cart.inventory_meta
                            .get(slot)
                            .and_then(|meta| meta.as_ref()),
                        cart.inventory_raw
                            .get(slot)
                            .and_then(|raw| raw.as_ref()),
                    )
                })
                .collect(),
            detector_powered: cart.detector_powered,
            activator_powered: cart.activator_powered,
            fuse: cart.fuse,
            loot_table: cart.loot_table.clone(),
            loot_table_seed: cart.loot_table_seed,
            push_x: cart.push_x,
            push_z: cart.push_z,
            fuel: cart.fuel,
            custom_name: cart.custom_name.clone(),
            enabled: cart.enabled,
            spawner: {
                let mut map = HashMap::new();
                if let Some(state) = &cart.spawner {
                    crate::world::block_entity::spawner::save_data(state, &mut map);
                }
                map
            },
            command_block: cart.command_block.as_ref().map(|data| SavedMinecartCommand {
                command: data.command.clone(),
                success_count: data.success_count,
                track_output: data.track_output,
                last_output: data.last_output.clone(),
                custom_name: data.custom_name.clone(),
                update_last_execution: data.update_last_execution,
                last_execution: data.last_execution,
            }),
            extra: HashMap::new(),
        }
    }

    /// Reconstruit un wagonnet (`None` si le type est inconnu).
    pub fn to_minecart(&self) -> Option<crate::world::vehicle::Minecart> {
        use crate::world::vehicle::{Minecart, MinecartKind};
        const KINDS: [MinecartKind; 7] = [
            MinecartKind::Rideable,
            MinecartKind::Chest,
            MinecartKind::Furnace,
            MinecartKind::Hopper,
            MinecartKind::Tnt,
            MinecartKind::Spawner,
            MinecartKind::CommandBlock,
        ];
        let kind = KINDS.into_iter().find(|k| k.entity_name() == self.kind)?;
        let mut cart = Minecart::new(kind, self.position.to_vec());
        cart.velocity = self.velocity.to_vec();
        cart.on_rail = self.on_rail;
        cart.passengers = self.passengers;
        if cart.inventory.len() == self.inventory.len() {
            cart.inventory = self
                .inventory
                .iter()
                .map(|s| s.clone().to_stack())
                .collect();
            cart.inventory_meta = self
                .inventory
                .iter()
                .map(|entry| entry.to_meta())
                .collect();
            cart.inventory_raw = self
                .inventory
                .iter()
                .map(|entry| entry.raw_tag())
                .collect();
        } else {
            cart.inventory_meta = vec![None; cart.inventory.len()];
            cart.inventory_raw = vec![None; cart.inventory.len()];
        }
        cart.detector_powered = self.detector_powered;
        cart.activator_powered = self.activator_powered;
        cart.fuse = self.fuse;
        cart.loot_table = self.loot_table.clone();
        cart.loot_table_seed = self.loot_table_seed;
        cart.push_x = self.push_x;
        cart.push_z = self.push_z;
        cart.fuel = self.fuel;
        cart.custom_name = self.custom_name.clone();
        cart.enabled = self.enabled;
        if kind == MinecartKind::Spawner {
            cart.spawner =
                Some(crate::world::block_entity::spawner::load_data(&self.spawner));
        }
        if kind == MinecartKind::CommandBlock {
            let mut data = crate::world::command_block::CommandBlockData::default();
            if let Some(saved) = &self.command_block {
                data.command = saved.command.clone();
                data.success_count = saved.success_count;
                data.track_output = saved.track_output;
                data.last_output = saved.last_output.clone();
                data.custom_name = saved.custom_name.clone();
                data.update_last_execution = saved.update_last_execution;
                data.last_execution = saved.last_execution;
            }
            cart.command_block = Some(data);
        }
        Some(cart)
    }
}

impl SavedFishing {
    fn category_name(category: crate::world::fishing::FishingCategory) -> &'static str {
        use crate::world::fishing::FishingCategory;
        match category {
            FishingCategory::Fish => "fish",
            FishingCategory::Treasure => "treasure",
            FishingCategory::Junk => "junk",
        }
    }

    fn category_from(name: &str) -> Option<crate::world::fishing::FishingCategory> {
        use crate::world::fishing::FishingCategory;
        Some(match name {
            "fish" => FishingCategory::Fish,
            "treasure" => FishingCategory::Treasure,
            "junk" => FishingCategory::Junk,
            _ => return None,
        })
    }

    fn particle_kind_name(
        kind: crate::world::fishing::FishingParticleKind,
    ) -> &'static str {
        use crate::world::fishing::FishingParticleKind;
        match kind {
            FishingParticleKind::Bubble => "bubble",
            FishingParticleKind::Fishing => "fishing",
            FishingParticleKind::Splash => "splash",
        }
    }

    fn particle_kind_from(
        name: &str,
    ) -> Option<crate::world::fishing::FishingParticleKind> {
        use crate::world::fishing::FishingParticleKind;
        Some(match name {
            "bubble" => FishingParticleKind::Bubble,
            "fishing" => FishingParticleKind::Fishing,
            "splash" => FishingParticleKind::Splash,
            _ => return None,
        })
    }

    /// Capture la partie de pêche (seulement si une ligne est lancée ou cassée).
    pub fn from_state(state: &crate::world::fishing::FishingState) -> Option<Self> {
        if !state.cast && !state.rod_broken {
            return None;
        }
        Some(Self {
            cast: state.cast,
            wait_ticks: state.wait_ticks,
            bite_ticks: state.bite_ticks,
            nibble_ticks: state.nibble_ticks,
            wait_lure: state.wait_lure,
            bobber_pos: SavedVec3::from_vec(state.bobber_pos),
            lure: state.lure,
            luck: state.luck,
            in_open_water: state.in_open_water,
            rod_damage: state.rod_damage,
            rod_max_damage: state.rod_max_damage,
            rod_broken: state.rod_broken,
            rng: state.rng,
            fish_angle: state.fish_angle,
            last_category: state
                .last_category
                .map(|c| Self::category_name(c).to_string()),
            bobber_velocity: SavedVec3::from_vec(state.bobber_velocity),
            bobber_physics: state.bobber_physics,
            bobber_bobbing: state.bobber_bobbing,
            bobber_out_of_water: state.bobber_out_of_water,
            bobber_life: state.bobber_life,
            player_luck: state.player_luck,
            hooked_entity: state.hooked_entity.map(|k| {
                use crate::world::fishing::HookedEntityKind;
                match k {
                    HookedEntityKind::Item => "item".to_string(),
                    HookedEntityKind::Mob => "mob".to_string(),
                }
            }),
            fx_rng: Some(state.visual_rng()),
            bite_sound_pitch: Some(state.bite_sound_pitch()),
            particles: state
                .particles_snapshot()
                .iter()
                .map(|p| SavedFishingParticle {
                    kind: Self::particle_kind_name(p.kind).to_string(),
                    position: SavedVec3::from_vec(p.position),
                    velocity: SavedVec3::from_vec(p.velocity),
                })
                .collect(),
            extra: HashMap::new(),
        })
    }

    /// Reconstruit la partie de pêche.
    pub fn to_state(&self) -> crate::world::fishing::FishingState {
        let mut state = crate::world::fishing::FishingState::new(self.lure, self.luck, self.rng);
        state.cast = self.cast;
        state.wait_ticks = self.wait_ticks;
        state.bite_ticks = self.bite_ticks;
        state.nibble_ticks = self.nibble_ticks;
        state.wait_lure = self.wait_lure;
        state.bobber_pos = self.bobber_pos.to_vec();
        state.bobber_prev_pos = state.bobber_pos;
        state.bobber_velocity = self.bobber_velocity.to_vec();
        state.bobber_physics = self.bobber_physics;
        state.bobber_bobbing = self.bobber_bobbing;
        state.bobber_out_of_water = self.bobber_out_of_water;
        state.bobber_life = self.bobber_life;
        state.player_luck = self.player_luck;
        state.in_open_water = self.in_open_water;
        state.rod_damage = self.rod_damage;
        state.rod_max_damage = self.rod_max_damage.max(1);
        state.rod_broken = self.rod_broken;
        state.fish_angle = self.fish_angle;
        state.last_category = self.last_category.as_deref().and_then(Self::category_from);
        state.hooked_entity = self.hooked_entity.as_deref().and_then(|k| {
            use crate::world::fishing::HookedEntityKind;
            match k {
                "item" => Some(HookedEntityKind::Item),
                "mob" => Some(HookedEntityKind::Mob),
                _ => None,
            }
        });
        if let Some(rng) = self.fx_rng {
            state.set_visual_rng(rng);
        }
        if let Some(pitch) = self.bite_sound_pitch {
            state.set_bite_sound_pitch(pitch);
        }
        let particles = self
            .particles
            .iter()
            .filter_map(|p| {
                Some(crate::world::fishing::FishingParticle {
                    kind: Self::particle_kind_from(&p.kind)?,
                    position: p.position.to_vec(),
                    velocity: p.velocity.to_vec(),
                })
            })
            .collect();
        state.restore_particles(particles);
        state
    }
}

impl SavedRaid {
    fn status_name(status: crate::world::raid::RaidStatus) -> &'static str {
        use crate::world::raid::RaidStatus;
        match status {
            RaidStatus::Ongoing => "ongoing",
            RaidStatus::Victory => "victory",
            RaidStatus::Loss => "loss",
        }
    }

    fn status_from(name: &str) -> crate::world::raid::RaidStatus {
        use crate::world::raid::RaidStatus;
        match name {
            "victory" => RaidStatus::Victory,
            "loss" => RaidStatus::Loss,
            _ => RaidStatus::Ongoing,
        }
    }

    /// Capture un raid.
    pub fn from_raid(raid: &crate::world::raid::Raid) -> Self {
        Self {
            center: pos_to_array(raid.center),
            bad_omen_level: raid.bad_omen_level,
            wave: raid.wave,
            ticks: raid.ticks,
            status: Self::status_name(raid.status).to_string(),
            heroes: raid.heroes.clone(),
            spawned: raid
                .spawned
                .iter()
                .map(|s| SavedRaidSpawn {
                    kind: s.kind.clone(),
                    pos: pos_to_array(s.pos),
                    wave: s.wave,
                    captain: s.captain,
                })
                .collect(),
            seed: raid.seed(),
            started: raid.started(),
            pre_raid_ticks: Some(raid.pre_raid_ticks()),
            extra: HashMap::new(),
        }
    }

    /// Reconstruit un raid dans `manager`.
    ///
    /// Le compteur `Raid.raidCooldownTicks` (pré-raid de 300 ticks ou délai
    /// entre vagues) est persisté (`PreRaidTicks`, `None` pour les anciennes
    /// sauvegardes : le raid reprend alors sans délai). Le raid est réinséré
    /// par [`RaidManager::begin_raid_with_difficulty`] (aucune vague
    /// synthétique n'est apparue, le RNG repart de la graine comme Vanilla) ;
    /// seuls les raiders sauvés sont restaurés. Les raids jamais démarrés sont
    /// ignorés.
    pub fn apply(&self, manager: &mut crate::world::raid::RaidManager) -> bool {
        use crate::world::raid::RaidStatus;
        if !self.started {
            return false;
        }
        let center = pos_from_array(self.center);
        if manager
            .begin_raid_with_difficulty(
                center,
                self.bad_omen_level,
                crate::world::raid::Difficulty::Normal,
                self.seed,
            )
            .is_none()
        {
            return false;
        }
        let Some(raid) = manager.raid_at_mut(center) else {
            return false;
        };
        raid.center = center;
        raid.bad_omen_level = self.bad_omen_level;
        raid.wave = self.wave;
        raid.ticks = self.ticks;
        raid.status = Self::status_from(&self.status);
        raid.heroes = self.heroes.clone();
        raid.spawned = self
            .spawned
            .iter()
            .map(|s| crate::world::raid::RaidSpawn {
                kind: s.kind.clone(),
                pos: pos_from_array(s.pos),
                wave: s.wave,
                captain: s.captain,
            })
            .collect();
        if raid.status != RaidStatus::Ongoing {
            raid.spawned.clear();
            // Une fin déjà produite avant la sauvegarde ne doit pas rejouer
            // victoire/défaite (ni l'effet Héros du village) au rechargement.
            raid.mark_finished_announced();
        }
        raid.set_pre_raid_ticks(self.pre_raid_ticks.unwrap_or(0));
        true
    }
}

impl SavedRaidState {
    /// Capture l'état raids/Bad Omen/Héros.
    pub fn from_app(
        bad_omen: u8,
        hero: Option<crate::world::raid::HeroOfTheVillage>,
        raids: &crate::world::raid::RaidManager,
        raid_seed: u64,
    ) -> Self {
        let mut list: Vec<SavedRaid> = raids.raids().values().map(SavedRaid::from_raid).collect();
        list.sort_by_key(|raid| (raid.center[0], raid.center[1], raid.center[2]));
        Self {
            bad_omen,
            hero: hero.map(|h| SavedHero {
                level: h.level,
                remaining_ticks: h.remaining_ticks,
            }),
            raids: list,
            raid_seed,
            extra: HashMap::new(),
        }
    }

    /// Reconstruit le gestionnaire de raids.
    pub fn to_manager(&self) -> crate::world::raid::RaidManager {
        let mut manager = crate::world::raid::RaidManager::new();
        for raid in &self.raids {
            raid.apply(&mut manager);
        }
        manager
    }

    /// Effet Héros reconstruit (`None` si expiré).
    pub fn hero_state(&self) -> Option<crate::world::raid::HeroOfTheVillage> {
        let hero = self.hero?;
        if hero.remaining_ticks == 0 {
            return None;
        }
        Some(crate::world::raid::HeroOfTheVillage {
            level: hero.level.min(crate::world::raid::MAX_BAD_OMEN_LEVEL),
            remaining_ticks: hero.remaining_ticks,
        })
    }
}

/// Capture les POI d'un monde.
pub fn snapshot_pois(pois: &crate::world::poi::PoiManager) -> Vec<SavedPoi> {
    use crate::world::poi::PoiType;
    let mut out: Vec<SavedPoi> = pois
        .iter()
        .filter(|record| PoiType::ALL.contains(&record.kind))
        .map(|record| SavedPoi {
            pos: [record.pos.x, record.pos.y, record.pos.z],
            kind: record.kind.id().to_string(),
            free_tickets: record.free_tickets,
            max_tickets: record.max_tickets,
            extra: HashMap::new(),
        })
        .collect();
    out.sort_by_key(|poi| (poi.pos[0], poi.pos[1], poi.pos[2], poi.kind.clone()));
    out
}

/// Restaure les POI dans un registre (réutilise le registre existant, sans
/// doublon : `restore` remplace l'entrée de même position).
pub fn restore_pois(pois: &mut crate::world::poi::PoiManager, saved: &[SavedPoi]) -> usize {
    use crate::world::poi::{PoiRecord, PoiType};
    let mut restored = 0;
    for poi in saved {
        let Some(kind) = PoiType::from_id(&poi.kind) else {
            continue;
        };
        let record = PoiRecord {
            pos: pos_from_array(poi.pos),
            kind,
            free_tickets: poi.free_tickets.min(kind.max_tickets()),
            max_tickets: poi.max_tickets.clamp(1, kind.max_tickets()),
        };
        if pois.restore(record).is_ok() {
            restored += 1;
        }
    }
    restored
}

// ─────────────── Joueur et progression (`player.json`, `progress.json`) ──────
//
// Format détaillé en tête de module. Ces sidecars ne concernent que les mondes
// natifs : l'import/export Java (Anvil, `stats/`, `advancements/`) reste
// inchangé et un monde Java n'écrit jamais ces fichiers.

/// Nom du fichier d'état du joueur à la racine d'un monde natif.
pub const PLAYER_SAVE_FILE: &str = "player.json";
/// Nom du fichier de progression à la racine d'un monde natif.
pub const PROGRESS_SAVE_FILE: &str = "progress.json";
/// Version du format `player.json` / `progress.json`.
pub const PLAYER_SAVE_FORMAT: u32 = 1;

/// Santé et compteurs de survie persistés (`player.json`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedPlayerHealth {
    pub health: f32,
    pub absorption: f32,
    pub invulnerable: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub absorption_effect_amplifier: Option<i32>,
    pub fire_ticks: i32,
    pub shield_cooldown: i32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub item_cooldowns: Vec<(u16, i32)>,
    pub breath_air: i32,
    pub breath_ticks_frozen: i32,
    /// `Entity.tickCount` du joueur (`Breath::tick_count`, cadence des dégâts
    /// de gel et de la régénération en Paix).
    #[serde(default)]
    pub breath_tick_count: u64,
    /// Consommation en cours (`LivingEntity.useItem` / `useItemRemaining`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_item: Option<SavedItemUse>,
    /// Compteurs des effets à tick périodique (`EffectTimers`).
    #[serde(default)]
    pub effect_timers: SavedEffectTimers,
}

/// Consommation en cours persistée (`ItemUse` : item tenu, ticks restants,
/// durée totale d'usage).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SavedItemUse {
    pub item_id: u16,
    pub is_item: bool,
    pub remaining: i32,
    pub duration: i32,
}

/// Compteurs des effets à tick périodique (`EffectTimers` : poison,
/// wither, régénération).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SavedEffectTimers {
    pub poison: i32,
    pub wither: i32,
    pub regeneration: i32,
}

impl Default for SavedPlayerHealth {
    fn default() -> Self {
        Self {
            health: crate::entity::health::PLAYER_MAX_HEALTH,
            absorption: 0.0,
            invulnerable: 0,
            absorption_effect_amplifier: None,
            fire_ticks: -crate::entity::health::FIRE_IMMUNE_TICKS,
            shield_cooldown: 0,
            item_cooldowns: Vec::new(),
            breath_air: crate::entity::breath::MAX_AIR_SUPPLY,
            breath_ticks_frozen: 0,
            breath_tick_count: 0,
            use_item: None,
            effect_timers: SavedEffectTimers::default(),
        }
    }
}

/// Faim persistée (`FoodData` : `foodLevel`, `saturationLevel`,
/// `exhaustionLevel`, `tickTimer`, `lastFoodLevel`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedFood {
    pub food_level: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub tick_timer: i32,
    pub last_food_level: i32,
}

impl Default for SavedFood {
    fn default() -> Self {
        Self {
            food_level: crate::entity::hunger::MAX_FOOD,
            saturation: crate::entity::hunger::START_SATURATION,
            exhaustion: 0.0,
            tick_timer: 0,
            last_food_level: crate::entity::hunger::MAX_FOOD,
        }
    }
}

/// Expérience persistée (`XpLevel`, `XpP`, `XpTotal` ; `XpSeed` optionnel).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct SavedExperience {
    pub level: i32,
    pub progress: f32,
    pub total: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xp_seed: Option<i32>,
}

/// Inventaire joueur persisté (41 slots + slot sélectionné + curseur).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct SavedInventory {
    /// Un emplacement par slot moteur (`[hotbar 0..9][sac 9..36][armure
    /// 36..40][off-hand 40]`), `null` = vide.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<Option<SavedVehicleStack>>,
    /// `SelectedItemSlot` (0..=8).
    pub selected_slot: usize,
    /// Pile tenue par le curseur d'une fenêtre ouverte au moment de la
    /// sauvegarde (`AbstractContainerMenu.carried`), si non vide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<SavedVehicleStack>,
}

/// Position globale persistée (`GlobalPos` Java : dimension + position de
/// bloc, coordonnées **moteur** pour `y`). Utilisée par
/// `Player.LastDeathLocation` (boussole de récupération).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SavedGlobalPos {
    /// Clé de dimension (`minecraft:overworld`, `minecraft:the_nether`…).
    pub dimension: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// État complet du joueur natif (`player.json`, format 1).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PlayerSave {
    #[serde(default = "default_format_1")]
    pub format: u32,
    /// Clé de dimension, ex. `minecraft:the_nether`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dimension: Option<String>,
    /// Position moteur (`y` interne) ; absente = spawn du monde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<SavedVec3>,
    pub yaw: f32,
    pub pitch: f32,
    pub health: SavedPlayerHealth,
    pub food: SavedFood,
    pub experience: SavedExperience,
    /// `ActiveEffects::to_nbt()` encodé en NBT hexadécimal (liste
    /// `ActiveEffects` avec `HiddenEffect` récursif).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects_nbt: Option<String>,
    /// `Attributes` du joueur (liste NBT `Name`/`Base`/`Modifiers`) encodée
    /// en NBT hexadécimal ; vide s'il n'y a que les valeurs par défaut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes_nbt: Option<String>,
    /// Perroquet sur l'épaule gauche (`ShoulderEntityLeft`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shoulder_left: Option<crate::entity::shoulder::SavedShoulderParrot>,
    /// Perroquet sur l'épaule droite (`ShoulderEntityRight`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shoulder_right: Option<crate::entity::shoulder::SavedShoulderParrot>,
    /// `ServerPlayer.wardenSpawnTracker` (`ticks_since_last_warning`,
    /// `warning_level`, `cooldown_ticks`) : partagé entre tous les hurleurs
    /// sculk, persisté aussi en NBT Java `warden_spawn_tracker`.
    pub warden_spawn_tracker:
        crate::world::block_entity::sculk_shrieker::WardenSpawnTracker,
    /// `Player.LastDeathLocation` (`GlobalPos` : dimension + bloc, y moteur).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_death_location: Option<SavedGlobalPos>,
    pub inventory: SavedInventory,
}

impl Default for PlayerSave {
    fn default() -> Self {
        Self {
            format: PLAYER_SAVE_FORMAT,
            dimension: None,
            position: None,
            yaw: 0.0,
            pitch: 0.0,
            health: SavedPlayerHealth::default(),
            food: SavedFood::default(),
            experience: SavedExperience::default(),
            effects_nbt: None,
            attributes_nbt: None,
            shoulder_left: None,
            shoulder_right: None,
            warden_spawn_tracker: Default::default(),
            last_death_location: None,
            inventory: SavedInventory::default(),
        }
    }
}

/// Un advancement persisté (même forme que l'entrée Java `advancements`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SavedAdvancement {
    pub id: String,
    pub done: bool,
    pub criteria: BTreeMap<String, String>,
}

/// Conversion `JavaAdvancement` → forme persistée.
pub fn saved_advancements(
    list: &[crate::world::java_stats::JavaAdvancement],
) -> Vec<SavedAdvancement> {
    list.iter()
        .map(|a| SavedAdvancement {
            id: a.id.clone(),
            done: a.done,
            criteria: a.criteria.clone(),
        })
        .collect()
}

/// Conversion forme persistée → `JavaAdvancement` (triée par id, comme
/// `java_stats::parse_advancements`).
pub fn to_java_advancements(
    saved: &[SavedAdvancement],
) -> Vec<crate::world::java_stats::JavaAdvancement> {
    let mut out: Vec<crate::world::java_stats::JavaAdvancement> = saved
        .iter()
        .filter(|a| !a.id.is_empty() && a.id != "DataVersion")
        .map(|a| crate::world::java_stats::JavaAdvancement {
            id: a.id.clone(),
            done: a.done,
            criteria: a.criteria.clone(),
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Compteurs de statistiques persistés (`progress.json`).
///
/// Miroir de [`crate::statistics::Statistics`] : les champs transitoires de
/// session (`was_dead`, `craft_watch`) ne sont pas écrits ; la table des mobs
/// est indexée par nom de registre (`String`) au lieu de `&'static str`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedStatistics {
    pub play_ticks: u64,
    pub time_since_rest: u64,
    pub deaths: u64,
    pub mob_kills: u64,
    pub player_kills: u64,
    pub animals_bred: u64,
    pub fish_caught: u64,
    pub damage_dealt_tenths: u64,
    pub damage_taken_tenths: u64,
    pub walk_cm: u64,
    pub crouch_cm: u64,
    pub sprint_cm: u64,
    pub swim_cm: u64,
    pub fly_cm: u64,
    pub jumps: u64,
    pub sneak_ticks: u64,
    pub interact_with_crafting_table: u64,
    pub interact_with_furnace: u64,
    pub interact_with_blast_furnace: u64,
    pub interact_with_smoker: u64,
    pub interact_with_anvil: u64,
    pub interact_with_beacon: u64,
    pub interact_with_brewingstand: u64,
    pub interact_with_campfire: u64,
    pub interact_with_cartography_table: u64,
    pub interact_with_grindstone: u64,
    pub interact_with_lectern: u64,
    pub interact_with_loom: u64,
    pub interact_with_smithing_table: u64,
    pub interact_with_stonecutter: u64,
    pub inspect_dropper: u64,
    pub inspect_hopper: u64,
    pub inspect_dispenser: u64,
    pub open_barrel: u64,
    pub open_chest: u64,
    pub open_enderchest: u64,
    pub open_shulker_box: u64,
    pub trigger_trapped_chest: u64,
    pub play_record: u64,
    pub sleep_in_bed: u64,
    pub bell_ring: u64,
    pub target_hit: u64,
    pub eat_cake_slice: u64,
    pub fill_cauldron: u64,
    pub use_cauldron: u64,
    pub clean_armor: u64,
    pub clean_banner: u64,
    pub clean_shulker_box: u64,
    pub pot_flower: u64,
    pub talked_to_villager: u64,
    pub traded_with_villager: u64,
    pub enchant_item: u64,
    pub raid_trigger: u64,
    pub raid_win: u64,
    pub tune_noteblock: u64,
    pub play_noteblock: u64,
    pub items_crafted: u64,
    pub blocks_mined: u64,
    pub items_picked: u64,
    pub items_dropped: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub picked_items: BTreeMap<u16, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub crafted_items: BTreeMap<u16, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub crafted_items_pure: BTreeMap<u16, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub used_items: BTreeMap<u16, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub mob_kills_by_kind: BTreeMap<String, u64>,
}

/// Référence de recette persistée : type + index de registre (+ fichier
/// source pour repli si l'index change avec un datapack).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SavedRecipeRef {
    pub kind: String,
    pub index: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Livre de recettes persisté (`ServerRecipeBook.known` + `RecipeBookSettings`
/// et état d'ouverture de la fenêtre de session).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SavedRecipeBook {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub known: Vec<SavedRecipeRef>,
    /// Ouverture des 6 `RecipeBookType` (ordre `RecipeBookType::ALL`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<bool>,
    /// Onglet sélectionné par type (noms stables, ex. `crafting_search`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tab: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub page: Vec<usize>,
    /// Filtre « fabricable » (`RecipeBookSettings`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filter: Vec<bool>,
    pub search: String,
    pub search_focused: bool,
    /// Amorce depuis l'inventaire déjà effectuée (évite un re-seed au
    /// chargement d'un livre sauvegardé).
    pub seeded: bool,
}

/// Progression du joueur natif (`progress.json`, format 1).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ProgressSave {
    #[serde(default = "default_format_1")]
    pub format: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub advancements: Vec<SavedAdvancement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statistics: Option<SavedStatistics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe_book: Option<SavedRecipeBook>,
}

impl Default for ProgressSave {
    fn default() -> Self {
        Self {
            format: PLAYER_SAVE_FORMAT,
            advancements: Vec::new(),
            statistics: None,
            recipe_book: None,
        }
    }
}

/// Chemin de `player.json` dans le dossier d'un monde.
pub fn player_save_path(root: &Path) -> PathBuf {
    root.join(PLAYER_SAVE_FILE)
}

/// Chemin de `progress.json` dans le dossier d'un monde.
pub fn progress_save_path(root: &Path) -> PathBuf {
    root.join(PROGRESS_SAVE_FILE)
}

/// Lit `player.json` (absent/illisible → `None` : le monde repart des défauts).
pub fn load_player_save(root: &Path) -> Option<PlayerSave> {
    let value = read_json_value(&player_save_path(root))?;
    serde_json::from_value::<PlayerSave>(value).ok()
}

/// Lit `progress.json` (absent/illisible → `None`).
pub fn load_progress_save(root: &Path) -> Option<ProgressSave> {
    let value = read_json_value(&progress_save_path(root))?;
    serde_json::from_value::<ProgressSave>(value).ok()
}

/// Écrit un sidecar JSON en préservant les clés inconnues du fichier existant
/// (fusion en profondeur des objets connus, listes identifiées par `arrays`).
fn write_sidecar_value(
    path: &Path,
    value: &serde_json::Value,
    arrays: &[(&str, &[&str])],
) -> std::io::Result<()> {
    let mut value = value.clone();
    if let Some(old) = read_json_value(path) {
        merge_unknown_fields(&old, &mut value, arrays);
    }
    let text = serde_json::to_string_pretty(&value).map_err(std::io::Error::other)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomic(path, &text)
}

/// Écrit `player.json` de façon atomique (clés inconnues de premier niveau
/// conservées).
pub fn write_player_save(root: &Path, save: &PlayerSave) -> std::io::Result<()> {
    let value = serde_json::to_value(save).map_err(std::io::Error::other)?;
    write_sidecar_value(&player_save_path(root), &value, &[])
}

/// Écrit `progress.json` de façon atomique (clés inconnues de premier niveau
/// et par advancement identifié par `id` conservées).
pub fn write_progress_save(root: &Path, progress: &ProgressSave) -> std::io::Result<()> {
    let value = serde_json::to_value(progress).map_err(std::io::Error::other)?;
    write_sidecar_value(
        &progress_save_path(root),
        &value,
        &[("advancements", &["id"])],
    )
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};

    #[test]
    fn slug_and_info() {
        assert_eq!(slugify("My World!"), "My_World_");
        assert_eq!(slugify("///"), "world");
        let s = WorldSave {
            name: "W".into(),
            seed: 42,
            game_mode: 1,
            dir: "w".into(),
            ..WorldSave::default()
        };
        assert_eq!(s.game_mode_name(), "Creative");
        assert!(s.info().contains("seed 42"));
    }

    /// L'écriture en place est refusée hors 1.20.1 ou monde moddé.
    #[test]
    fn java_write_allowed_refuse_version_et_modde() {
        let src = Path::new("test_worlds/Minecraft_Rust/level.dat");
        if !src.is_file() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "mc-java-write-gate-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // `fs::copy` conserve le mode lecture seule du corpus : on récrit.
        std::fs::write(dir.join("level.dat"), std::fs::read(src).unwrap()).unwrap();
        assert!(java_write_allowed(&dir).is_ok());

        let bytes = std::fs::read(dir.join("level.dat")).unwrap();
        let mut root = nbt::read_gzip(&bytes).unwrap();
        if let Some(data) = root.tag.get_mut("Data") {
            data.set("DataVersion", Tag::Int(3464));
        }
        std::fs::write(dir.join("level.dat"), nbt::write_gzip(&root).unwrap()).unwrap();
        assert!(java_write_allowed(&dir).is_err());

        if let Ok(back) = nbt::read_gzip(&std::fs::read(dir.join("level.dat")).unwrap()) {
            let mut root = back;
            if let Some(data) = root.tag.get_mut("Data") {
                data.set("DataVersion", Tag::Int(3465));
                data.set("WasModded", Tag::Byte(1));
            }
            std::fs::write(dir.join("level.dat"), nbt::write_gzip(&root).unwrap()).unwrap();
        }
        assert!(java_write_allowed(&dir).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `parse_java_save` retombe sur `level.dat_old` si le principal est corrompu.
    #[test]
    fn parse_java_save_replie_sur_level_dat_old() {
        let src = Path::new("test_worlds/Minecraft_Rust/level.dat");
        if !src.is_file() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "mc-java-save-old-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("level.dat"), b"tronque").unwrap();
        std::fs::write(dir.join("level.dat_old"), std::fs::read(src).unwrap()).unwrap();
        let save = parse_java_save(&dir, "repli").expect("repli level.dat_old");
        assert_eq!(save.name, "Minecraft_Rust");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Les `enabled_features` de `WorldGenSettings` sont exposés (experiments).
    #[test]
    fn parse_java_save_lit_les_experiments() {
        let dir = std::env::temp_dir().join(format!(
            "mc-java-experiments-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let data = Tag::Compound(vec![
            ("LevelName".to_string(), Tag::String("Exp".into())),
            ("DataVersion".to_string(), Tag::Int(3465)),
            (
                "WorldGenSettings".to_string(),
                Tag::Compound(vec![("seed".to_string(), Tag::Long(1))]),
            ),
            (
                "enabled_features".to_string(),
                Tag::List {
                    elem_type: 8,
                    items: vec![
                        Tag::String("minecraft:vanilla".into()),
                        Tag::String("minecraft:bundle".into()),
                    ],
                },
            ),
        ]);
        let root = Tag::Compound(vec![("Data".to_string(), data)]);
        std::fs::write(
            dir.join("level.dat"),
            nbt::write_gzip(&nbt::Root::new(root)).unwrap(),
        )
        .unwrap();
        let save = parse_java_save(&dir, "exp").expect("level.dat lisible");
        assert_eq!(
            save.experiments,
            vec![
                "minecraft:vanilla".to_string(),
                "minecraft:bundle".to_string()
            ]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Un monde Java ne doit jamais recevoir de `level.json`.
    #[test]
    fn write_java_ne_cree_pas_level_json() {
        let root = std::env::temp_dir().join(format!(
            "mc-java-write-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("w")).unwrap();
        let save = WorldSave {
            dir: "w".into(),
            format: WorldFormat::Java,
            ..WorldSave::default()
        };
        write_in(&root, &save).unwrap();
        assert!(!root.join("w/level.json").exists());
        std::fs::remove_dir_all(&root).ok();
    }

    /// `rename` et `delete` refusent un monde Java.
    #[test]
    fn java_rename_et_delete_sont_refuses() {
        let dir = format!("__test_java_guard_{}", std::process::id());
        let path = world_path(&dir);
        std::fs::create_dir_all(&path).unwrap();
        let save = WorldSave {
            dir: dir.clone(),
            format: WorldFormat::Java,
            ..WorldSave::default()
        };
        assert!(rename(&save, "AutreNom").is_none());
        delete(&save);
        assert!(path.exists(), "le dossier Java doit rester intact");
        std::fs::remove_dir_all(&path).ok();
    }

    /// `MC_OPEN_WORLD` passe par `java_save_at` (chemin direct, hors `./saves`).
    #[test]
    fn java_save_at_ouvre_le_corpus() {
        let path = Path::new("test_worlds/Minecraft_Rust");
        if !path.join("level.dat").is_file() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        let save = java_save_at(path).expect("monde Java");
        assert!(save.is_java());
        assert_eq!(save.name, "Minecraft_Rust");
        assert_eq!(save.seed, 2283676330622849061);
        assert_eq!(save.path, path);
    }

    /// Un dossier `level.dat` est listé comme monde Java, en lecture seule.
    #[test]
    fn list_detects_java_world() {
        let root = Path::new("test_worlds");
        if !root.join("Minecraft_Rust/level.dat").is_file() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        let saves = list_in(root);
        let java = saves
            .iter()
            .find(|s| s.dir == "Minecraft_Rust")
            .expect("monde Java listé");
        assert_eq!(java.format, WorldFormat::Java);
        assert!(java.is_java());
        assert_eq!(java.name, "Minecraft_Rust");
        assert_eq!(java.seed, 2283676330622849061);
        assert_eq!(java.data_version, 3465);
        assert_eq!(java.game_mode, 1);
        assert!(!java.info().contains("[Java]"));
        assert!(java.path.ends_with("Minecraft_Rust"));
    }

    /// Les **4 modes de jeu** (`GameType.getId` : 0 survie … 3 spectateur)
    /// survivent à l'aller-retour `level.json` et s'affichent dans la liste.
    #[test]
    fn game_mode_roundtrip_et_noms() {
        for (i, name) in [
            (0usize, "Survival"),
            (1, "Creative"),
            (2, "Adventure"),
            (3, "Spectator"),
        ] {
            let save = WorldSave {
                game_mode: i,
                ..WorldSave::default()
            };
            assert_eq!(save.game_mode_name(), name);
            let txt = serde_json::to_string(&save).unwrap();
            let back: WorldSave = serde_json::from_str(&txt).unwrap();
            assert_eq!(back.game_mode, i);
            assert!(back.info().starts_with(name), "info = {}", back.info());
        }
    }

    /// `WorldOptions.parseSeed` : numérique → valeur, sinon `String.hashCode()`.
    #[test]
    fn seed_parsing_matches_java() {
        // Valeurs vérifiées avec `String.hashCode()` de la JVM.
        assert_eq!(java_hash_code(""), 0);
        assert_eq!(java_hash_code("a"), 97);
        assert_eq!(java_hash_code("A"), 65);
        assert_eq!(java_hash_code("hello"), 99162322);
        assert_eq!(java_hash_code("test"), 3556498);
        assert_eq!(java_hash_code("North Carolina"), -343522682);
        assert_eq!(java_hash_code("é"), 233);
        // Hors BMP : paire de substituts UTF-16 (D83D DE00).
        assert_eq!(java_hash_code("\u{1F600}"), 1772899);
        assert_eq!(java_hash_code("minecraft"), 695073197);
        assert_eq!(java_hash_code("Glacier"), 1772835215);
        assert_eq!(java_hash_code("Blep"), 2073237);

        // parseSeed : décimal signé accepté, espaces ignorés.
        assert_eq!(parse_seed("42"), 42);
        assert_eq!(parse_seed("-7"), -7);
        assert_eq!(parse_seed("+7"), 7);
        assert_eq!(parse_seed("  42  "), 42);
        // Non numérique (ou débordement i64) → hachage de la chaîne *trimmée*.
        assert_eq!(parse_seed("hello"), 99162322);
        assert_eq!(parse_seed(" hello "), 99162322);
        assert_eq!(parse_seed("Glacier"), java_hash_code("Glacier") as i64);
        assert_eq!(
            parse_seed("99999999999999999999"),
            java_hash_code("99999999999999999999") as i64
        );
        // Chaîne vide → graine aléatoire (deux tirages consécutifs diffèrent).
        let a = parse_seed("");
        let b = parse_seed("");
        assert_ne!(a, b, "une graine vide doit être aléatoire");
    }

    /// Création avec réglages étendus : `level.json` les relit à l'identique.
    #[test]
    fn extended_settings_roundtrip() {
        let root = tmp_root("settings");
        let creation = WorldCreation {
            name: "Settings".into(),
            seed: 1234,
            game_mode: 1,
            difficulty: 3,
            allow_cheats: true,
            generate_structures: false,
            bonus_chest: true,
            world_type: WORLD_TYPE_FLAT,
            game_rules: HashMap::from([
                ("keepInventory".to_string(), 1),
                ("randomTickSpeed".to_string(), 0),
            ]),
            data_packs: vec!["vanilla".into(), "bundle".into()],
            experiments: vec!["bundle".into()],
            flat_settings: None,
            single_biome: None,
        };
        let dir = find_available_dir_in(&root, &creation.name).unwrap();
        std::fs::create_dir_all(root.join(&dir)).unwrap();
        let mut save = WorldSave {
            name: creation.name.clone(),
            seed: creation.seed,
            game_mode: creation.game_mode,
            difficulty: creation.difficulty,
            allow_cheats: creation.allow_cheats,
            generate_structures: creation.generate_structures,
            bonus_chest: creation.bonus_chest,
            world_type: creation.world_type,
            game_rules: creation.game_rules.clone(),
            data_packs: creation.data_packs.clone(),
            experiments: creation.experiments.clone(),
            dir: dir.clone(),
            ..WorldSave::default()
        };
        save.last_played = 99;
        write_in(&root, &save).unwrap();
        // Le monde est bien listable depuis ce root (`list` lit `saves_root()`).
        assert_eq!(
            find_available_dir_in(&root, "Settings").unwrap(),
            "Settings (1)"
        );

        // Relecture JSON brute (aucune valeur perdue).
        let txt = std::fs::read_to_string(root.join(&dir).join("level.json")).unwrap();
        let back: WorldSave = serde_json::from_str(&txt).unwrap();
        assert_eq!(back.name, "Settings");
        assert_eq!(back.seed, 1234);
        assert_eq!(back.game_mode, 1);
        assert_eq!(back.difficulty, 3);
        assert!(back.allow_cheats);
        assert!(!back.generate_structures);
        assert!(back.bonus_chest);
        assert_eq!(back.world_type, WORLD_TYPE_FLAT);
        assert_eq!(back.game_rules.get("keepInventory"), Some(&1));
        assert_eq!(back.game_rules.get("randomTickSpeed"), Some(&0));
        assert_eq!(
            back.data_packs,
            vec!["vanilla".to_string(), "bundle".to_string()]
        );
        assert_eq!(back.experiments, vec!["bundle".to_string()]);

        // Ancien `level.json` (champs absents) → défauts Vanilla.
        let legacy = r#"{"name":"Old","seed":5,"game_mode":0,"last_played":0}"#;
        let old: WorldSave = serde_json::from_str(legacy).unwrap();
        assert_eq!(old.difficulty, 2, "défaut Vanilla = Normal");
        assert!(!old.allow_cheats);
        assert!(old.generate_structures);
        assert!(!old.bonus_chest);
        assert_eq!(old.world_type, 0, "défaut = normal");
        assert!(old.game_rules.is_empty());
        assert_eq!(old.data_packs, vec!["vanilla".to_string()]);
        assert!(old.experiments.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Réglages de personnalisation (`flat_settings` au format
    /// `FlatLevelGeneratorSettings` + `single_biome`) : sérialisés dans
    /// `level.json` et relus ; absents des anciens fichiers → `None`.
    #[test]
    fn world_customization_settings_roundtrip() {
        use crate::ui::screens::flat_world::{FlatGeneratorSettings, FlatLayerInfo};
        let flat = FlatGeneratorSettings {
            structure_overrides: Some(vec!["minecraft:villages".to_string()]),
            layers: vec![
                FlatLayerInfo::new(1, "minecraft:bedrock"),
                FlatLayerInfo::new(4, "minecraft:sand"),
            ],
            lakes: false,
            features: true,
            biome: "minecraft:desert".to_string(),
        };
        let save = WorldSave {
            name: "FlatCfg".into(),
            world_type: WORLD_TYPE_FLAT,
            flat_settings: Some(flat.clone()),
            single_biome: Some("minecraft:desert".to_string()),
            ..WorldSave::default()
        };
        let txt = serde_json::to_string(&save).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&txt).unwrap();
        assert_eq!(raw["flat_settings"]["biome"], "minecraft:desert");
        assert_eq!(raw["flat_settings"]["layers"][0]["height"], 1);
        assert_eq!(raw["flat_settings"]["layers"][0]["block"], "minecraft:bedrock");
        assert_eq!(raw["flat_settings"]["structure_overrides"][0], "minecraft:villages");
        assert_eq!(raw["single_biome"], "minecraft:desert");
        let back: WorldSave = serde_json::from_str(&txt).unwrap();
        assert_eq!(back.flat_settings, Some(flat));
        assert_eq!(back.single_biome.as_deref(), Some("minecraft:desert"));
        // `creation_from_save` (Re-Create) transporte les personnalisations.
        let c = creation_from_save(&back);
        assert_eq!(c.flat_settings, back.flat_settings);
        assert_eq!(c.single_biome, back.single_biome);
        // `structure_overrides` accepte la forme chaîne unique (JSON 1.20.1)
        // comme la forme liste.
        let one = r#"{"name":"X","seed":1,"game_mode":0,"flat_settings":{"structure_overrides":"minecraft:villages","layers":[{"height":1,"block":"minecraft:stone"}],"biome":"minecraft:plains"}}"#;
        let parsed: WorldSave = serde_json::from_str(one).unwrap();
        let fs = parsed.flat_settings.unwrap();
        assert_eq!(fs.structure_overrides, Some(vec!["minecraft:villages".to_string()]));
        assert!(!fs.features && !fs.lakes);
        assert_eq!(fs.layers[0].height, 1);
    }

    /// `findAvailableName` : « X », puis « X (1) », « X (2) »…
    #[test]
    fn available_dir_names() {
        let root = tmp_root("avail");
        assert_eq!(find_available_dir_in(&root, "World").unwrap(), "World");
        std::fs::create_dir_all(root.join("World")).unwrap();
        assert_eq!(find_available_dir_in(&root, "World").unwrap(), "World (1)");
        std::fs::create_dir_all(root.join("World (1)")).unwrap();
        assert_eq!(find_available_dir_in(&root, "World").unwrap(), "World (2)");
        // Le nom passe par `slugify` (les caractères illégaux deviennent `_`).
        assert_eq!(
            find_available_dir_in(&root, "World (1)").unwrap(),
            "World__1_"
        );
        // Nom vide → « world ».
        assert_eq!(find_available_dir_in(&root, "///").unwrap(), "world");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Renommage : dossier déplacé, `level.json` réécrit, collision refusée.
    #[test]
    fn rename_moves_folder() {
        let root = tmp_root("rename");
        let mut save = WorldSave {
            name: "Alpha".into(),
            seed: 7,
            dir: "Alpha".into(),
            ..WorldSave::default()
        };
        std::fs::create_dir_all(root.join("Alpha")).unwrap();
        write_in(&root, &save).unwrap();
        std::fs::write(root.join("Alpha").join("states.json"), "[]").unwrap();

        let renamed = rename_in(&root, &save, "Beta World!").unwrap();
        assert_eq!(renamed.name, "Beta World!");
        assert_eq!(renamed.dir, "Beta_World_");
        assert!(!root.join("Alpha").exists());
        assert!(root.join("Beta_World_").join("level.json").exists());
        assert!(
            root.join("Beta_World_").join("states.json").exists(),
            "les données du monde suivent le renommage"
        );
        let back: WorldSave = serde_json::from_str(
            &std::fs::read_to_string(root.join("Beta_World_").join("level.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(back.name, "Beta World!");

        // Collision : un dossier cible existant refuse le renommage.
        std::fs::create_dir_all(root.join("Gamma")).unwrap();
        save.dir = "Beta_World_".into();
        save.name = "Beta World!".into();
        assert!(rename_in(&root, &save, "Gamma").is_none());
        // Nom vide refusé.
        assert!(rename_in(&root, &save, "   ").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Sauvegarde zip (`EditWorldScreen.makeBackupAndShowToast`).
    #[test]
    fn backup_creates_zip() {
        let root = tmp_root("backup");
        let save = WorldSave {
            name: "Zip".into(),
            seed: 3,
            dir: "Zip".into(),
            ..WorldSave::default()
        };
        std::fs::create_dir_all(root.join("Zip")).unwrap();
        write_in(&root, &save).unwrap();
        std::fs::write(root.join("Zip").join("states.json"), "[[1,2,3,1]]").unwrap();
        // Le verrou de session ne doit jamais être archivé.
        std::fs::write(root.join("Zip").join("session.lock"), "123").unwrap();

        let (zip_path, size) = backup_in(&root, &root.join("backups"), &save).unwrap();
        assert!(zip_path.exists());
        assert!(size > 0);
        // L'archive contient bien level.json et states.json.
        let file = std::fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.iter().any(|n| n == "level.json"), "{names:?}");
        assert!(names.iter().any(|n| n == "states.json"), "{names:?}");
        assert!(!names.iter().any(|n| n == "session.lock"), "{names:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn load_missing_blocks_is_empty() {
        assert!(load_blocks("__nonexistent_world__").is_empty());
        assert!(load_states("__nonexistent_world__").is_empty());
        assert!(load_block_entities("__nonexistent_world__").is_empty());
    }

    /// Block entities : écriture/relecture fidèle (slots + compteurs), fichier
    /// absent → vide, fichier corrompu toléré, tableau brut accepté.
    #[test]
    fn block_entities_round_trip() {
        let root = tmp_root("be");
        let dir = "w";
        std::fs::create_dir_all(root.join(dir)).unwrap();
        // Fichier absent : liste vide, jamais d'erreur (migration).
        assert!(load_block_entities_in(&root, dir).is_empty());

        let list = vec![
            SavedBlockEntity {
                pos: [8, 64, 8],
                kind: "chest".into(),
                slots: vec![
                    Some(SavedStack {
                        id: 1,
                        count: 64,
                        item: false,
                        damage: None,
                        meta: None,
                    }),
                    None,
                ],
                data: HashMap::from([("double".to_string(), 1)]),
                metas: Vec::new(),
                extra: HashMap::new(),
            },
            SavedBlockEntity {
                pos: [9, 64, 8],
                kind: "hopper".into(),
                slots: vec![
                    None,
                    Some(SavedStack {
                        id: 762,
                        count: 3,
                        item: true,
                        damage: None,
                        meta: None,
                    }),
                ],
                data: HashMap::from([("cooldown".to_string(), 5), ("powered".to_string(), 0)]),
                metas: Vec::new(),
                extra: HashMap::new(),
            },
            SavedBlockEntity {
                pos: [10, 64, 8],
                kind: "furnace".into(),
                slots: vec![Some(SavedStack {
                    id: 41,
                    count: 1,
                    item: false,
                    damage: None,
                    meta: None,
                })],
                data: HashMap::from([
                    ("lit_time".to_string(), 1600),
                    ("cooking_progress".to_string(), 42),
                ]),
                metas: Vec::new(),
                extra: HashMap::new(),
            },
        ];
        write_block_entities_in(&root, dir, &list);
        let back = load_block_entities_in(&root, dir);
        assert_eq!(back, list, "contenu et compteurs conservés");

        // Le fichier est bien le format 1 structuré.
        let raw = std::fs::read_to_string(root.join(dir).join("block_entities.json")).unwrap();
        let file: BlockEntitiesFile = serde_json::from_str(&raw).unwrap();
        assert_eq!(file.format, 1);
        assert_eq!(file.block_entities.len(), 3);

        // Fichier corrompu → liste vide (jamais d'erreur).
        std::fs::write(root.join(dir).join("block_entities.json"), "{oops").unwrap();
        assert!(load_block_entities_in(&root, dir).is_empty());

        // Tableau brut toléré (comme `states.json`).
        std::fs::write(
            root.join(dir).join("block_entities.json"),
            r#"[{"pos":[1,2,3],"kind":"chest"}]"#,
        )
        .unwrap();
        let raw_back = load_block_entities_in(&root, dir);
        assert_eq!(raw_back.len(), 1);
        assert_eq!(raw_back[0].kind, "chest");
        assert!(raw_back[0].slots.is_empty(), "slots absents = tous vides");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Métadonnées d'item (`ItemMeta`) dans `block_entities.json` : écriture,
    /// relecture et compatibilité d'un ancien fichier sans `metas`.
    #[test]
    fn block_entities_preserve_item_meta() {
        let root = tmp_root("bemeta");
        let dir = "w";
        std::fs::create_dir_all(root.join(dir)).unwrap();

        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        meta.custom_name = Some("Lame".into());
        meta.damage = 12;
        meta.repair_cost = 2;
        meta.unbreakable = true;
        let saved_meta = SavedItemMeta::from_meta(&meta);
        assert_eq!(saved_meta.to_meta(), meta, "ItemMeta JSON fidèle");
        assert_eq!(
            saved_meta.raw_tag().and_then(|t| t
                .as_compound()
                .map(|c| { c.iter().any(|(k, _)| k == "Enchantments") })),
            Some(true),
            "le NBT complet est conservé"
        );

        let list = vec![SavedBlockEntity {
            pos: [1, 2, 3],
            kind: "chest".into(),
            slots: vec![Some(SavedStack {
                id: 1,
                count: 1,
                item: true,
                damage: None,
                meta: None,
            })],
            data: HashMap::new(),
            metas: vec![Some(saved_meta.clone())],
            extra: HashMap::new(),
        }];
        write_block_entities_in(&root, dir, &list);
        assert_eq!(load_block_entities_in(&root, dir), list);

        // Champ inconnu au niveau de l'entrée : conservé à la relecture.
        let raw = std::fs::read_to_string(root.join(dir).join("block_entities.json")).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        value["block_entities"][0]["unknown_future_field"] = serde_json::json!("gardé");
        std::fs::write(
            root.join(dir).join("block_entities.json"),
            serde_json::to_string(&value).unwrap(),
        )
        .unwrap();
        let back = load_block_entities_in(&root, dir);
        assert_eq!(back[0].metas[0].as_ref(), Some(&saved_meta));
        assert_eq!(
            back[0].extra.get("unknown_future_field"),
            Some(&serde_json::json!("gardé"))
        );
        write_block_entities_in(&root, dir, &back);
        let raw = std::fs::read_to_string(root.join(dir).join("block_entities.json")).unwrap();
        assert!(raw.contains("unknown_future_field"), "{raw}");
        assert!(raw.contains("gardé"), "{raw}");

        // Ancien fichier (sans `metas` ni `slots`) : toujours lisible.
        std::fs::write(
            root.join(dir).join("block_entities.json"),
            r#"{"format":1,"block_entities":[{"pos":[4,5,6],"kind":"hopper"}]}"#,
        )
        .unwrap();
        let old = load_block_entities_in(&root, dir);
        assert_eq!(old.len(), 1);
        assert!(old[0].metas.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `SavedStack` : rétrocompatibilité des anciens JSON (sans `damage`/
    /// `meta`), round-trip des nouveaux champs, et priorité inline >
    /// `SavedBlockEntity.metas` legacy.
    #[test]
    fn saved_stack_damage_meta_json_retrocompatible_et_prioritaire() {
        let old: SavedStack = serde_json::from_str(r#"{"id":5,"count":2,"item":true}"#).unwrap();
        assert_eq!(old.damage, None);
        assert_eq!(old.meta, None);
        assert_eq!(old.damage_value(), 0);
        let json_old = serde_json::to_string(&old).unwrap();
        assert!(!json_old.contains("damage"), "{json_old}");
        assert!(!json_old.contains("meta"), "{json_old}");

        let mut item_meta = crate::minecraft_data::ItemMeta::new();
        assert!(item_meta.add("sharpness", 4));
        item_meta.custom_name = Some("Lame".into());
        item_meta.damage = 9;
        let stack = SavedStack {
            id: 42,
            count: 1,
            item: true,
            damage: Some(9),
            meta: Some(SavedItemMeta::from_meta(&item_meta)),
        };
        let json = serde_json::to_string(&stack).unwrap();
        assert!(json.contains("\"damage\":9"), "{json}");
        assert!(json.contains("\"meta\""), "{json}");
        let back: SavedStack = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stack);
        assert_eq!(back.damage_value(), 9);
        let meta = back.to_meta().unwrap();
        assert_eq!(meta.level("sharpness"), 4);
        assert_eq!(meta.custom_name.as_deref(), Some("Lame"));
        assert_eq!(back.to_stack().damage, 9);

        // Priorité : inline `meta` > `metas[i]`, `damage` inline réaligne la
        // durabilité (champ + compound NBT).
        let mut legacy_meta = crate::minecraft_data::ItemMeta::new();
        assert!(legacy_meta.add("unbreaking", 2));
        legacy_meta.custom_name = Some("Ancienne".into());
        legacy_meta.damage = 3;
        let entry = SavedBlockEntity {
            pos: [1, 2, 3],
            kind: "chest".into(),
            slots: vec![Some(SavedStack {
                id: 42,
                count: 1,
                item: true,
                damage: Some(17),
                meta: Some(SavedItemMeta::from_meta(&item_meta)),
            })],
            data: HashMap::new(),
            metas: vec![Some(SavedItemMeta::from_meta(&legacy_meta))],
            extra: HashMap::new(),
        };
        let effective = entry.effective_meta_at(0).unwrap();
        assert_eq!(effective.custom_name.as_deref(), Some("Lame"));
        assert_eq!(effective.damage, 17, "damage inline prime");
        assert_eq!(effective.to_meta().damage, 17);
        assert_eq!(entry.slot_damage_at(0), 17);

        // Ancien format seul (`metas` sans inline) : repli conservé.
        let legacy = SavedBlockEntity {
            pos: [1, 2, 3],
            kind: "chest".into(),
            slots: vec![Some(SavedStack {
                id: 42,
                count: 1,
                item: true,
                damage: None,
                meta: None,
            })],
            data: HashMap::new(),
            metas: vec![Some(SavedItemMeta::from_meta(&legacy_meta))],
            extra: HashMap::new(),
        };
        assert_eq!(
            legacy.effective_meta_at(0).unwrap().custom_name.as_deref(),
            Some("Ancienne")
        );
        assert_eq!(legacy.slot_damage_at(0), 3);
    }

    /// Dossier temporaire unique (les tests tournent en parallèle).
    fn tmp_root(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root =
            std::env::temp_dir().join(format!("mc_saves_{tag}_{}_{nanos}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// Migration : une sauvegarde legacy (`blocks.json`, ids de blocs) est relue
    /// en **états par défaut** ; le niveau bloc reste identique.
    #[test]
    fn legacy_blocks_migrate_to_default_states() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let root = tmp_root("legacy");
        let dir = "w";
        std::fs::create_dir_all(root.join(dir)).unwrap();
        // Format 1 : pierre, bûche, escalier en chêne (ids de blocs).
        std::fs::write(
            root.join(dir).join("blocks.json"),
            "[[1,70,2,1],[3,70,4,46],[5,70,6,176]]",
        )
        .unwrap();

        let states = load_states_in(&root, dir);
        assert_eq!(
            states,
            vec![
                [1, 70, 2, default_state(1) as i64],
                [3, 70, 4, default_state(46) as i64],
                [5, 70, 6, default_state(176) as i64],
            ],
            "les ids de blocs legacy doivent devenir des états par défaut"
        );
        // L'escalier migré est bien l'état par défaut réel (facing=north).
        assert_eq!(
            crate::world::block::property(states[2][3] as u16, "facing"),
            Some("north")
        );
        // Niveau bloc : exactement les ids d'origine.
        assert_eq!(
            load_blocks_in(&root, dir),
            vec![[1, 70, 2, 1], [3, 70, 4, 46], [5, 70, 6, 176]]
        );

        // Écriture au format 2 puis relecture fidèle des états.
        write_states_in(&root, dir, &states);
        let raw = std::fs::read_to_string(root.join(dir).join("states.json")).unwrap();
        let file: StatesFile = serde_json::from_str(&raw).unwrap();
        assert_eq!(file.format, 2);
        assert_eq!(load_states_in(&root, dir), states);
        assert_eq!(
            load_blocks_in(&root, dir),
            vec![[1, 70, 2, 1], [3, 70, 4, 46], [5, 70, 6, 176]]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `write_blocks` (API bloc utilisée par la session) écrit `states.json`
    /// au format 2 avec les états par défaut.
    #[test]
    fn write_blocks_writes_state_format() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let root = tmp_root("write");
        let dir = "w";
        std::fs::create_dir_all(root.join(dir)).unwrap();

        write_states_in(&root, dir, &[[8, 64, 8, default_state(176) as i64]]);
        assert!(root.join(dir).join("states.json").exists());
        assert_eq!(
            load_states_in(&root, dir),
            vec![[8, 64, 8, default_state(176) as i64]]
        );
        assert_eq!(load_blocks_in(&root, dir), vec![[8, 64, 8, 176]]);

        // Un état explicite (escalier facing=east) survit au format 2.
        let east = state_with(176, &[("facing", "east")]).unwrap() as i64;
        assert_ne!(east, default_state(176) as i64);
        write_states_in(&root, dir, &[[1, 2, 3, east]]);
        assert_eq!(load_states_in(&root, dir), vec![[1, 2, 3, east]]);
        assert_eq!(load_blocks_in(&root, dir), vec![[1, 2, 3, 176]]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// **Stockage par dimension** (P7) : `dimensions/nether/{states.json,
    /// block_entities.json}` ; l'Overworld reste à la racine du monde
    /// (migration implicite : les fichiers racine *sont* l'Overworld).
    #[test]
    fn dimension_storage_is_separate_with_migration() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = format!(
            "__test_dim_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        std::fs::create_dir_all(world_path(&dir)).unwrap();

        // Dossier du Nether : `saves/<monde>/dimensions/nether`.
        let nether = dimension_path(&dir, Dimension::Nether);
        assert!(
            nether.ends_with("dimensions/nether"),
            "{}",
            nether.display()
        );
        assert_eq!(dimension_path(&dir, Dimension::Overworld), world_path(&dir));
        // Dossier de l'End (P8) : `saves/<monde>/dimensions/end`.
        let end = dimension_path(&dir, Dimension::End);
        assert!(end.ends_with("dimensions/end"), "{}", end.display());

        // Un monde sans données : aucune dimension n'a d'état.
        assert!(load_states_dim(&dir, Dimension::Overworld).is_empty());
        assert!(load_states_dim(&dir, Dimension::Nether).is_empty());
        assert!(load_states_dim(&dir, Dimension::End).is_empty());
        assert!(load_block_entities_dim(&dir, Dimension::Nether).is_empty());
        assert!(load_block_entities_dim(&dir, Dimension::End).is_empty());

        // Écriture par dimension : chacune chez elle.
        write_blocks_dim(&dir, Dimension::Overworld, &[[1, 64, 2, 1]]);
        write_blocks_dim(&dir, Dimension::Nether, &[[3, 70, 4, 256]]);
        write_blocks_dim(&dir, Dimension::End, &[[5, 64, 6, 337]]);
        assert_eq!(
            load_blocks_dim(&dir, Dimension::Overworld),
            vec![[1, 64, 2, 1]]
        );
        assert_eq!(
            load_blocks_dim(&dir, Dimension::Nether),
            vec![[3, 70, 4, 256]]
        );
        assert_eq!(load_blocks_dim(&dir, Dimension::End), vec![[5, 64, 6, 337]]);
        assert!(
            world_path(&dir).join("states.json").exists(),
            "Overworld à la racine"
        );
        assert!(
            nether.join("states.json").exists(),
            "Nether dans dimensions/"
        );
        assert!(end.join("states.json").exists(), "End dans dimensions/");
        // Les trois dimensions sont bien séparées (aucun écrasement).
        assert_ne!(
            world_path(&dir).join("states.json"),
            end.join("states.json")
        );

        // **Migration** : un `states.json` racine (sauvegarde d'avant P7) est
        // lu comme l'Overworld et laisse le Nether vide ; le Nether déjà écrit
        // n'affecte pas la lecture de l'Overworld.
        assert_eq!(load_states_dim(&dir, Dimension::Overworld).len(), 1);
        assert_eq!(load_states_dim(&dir, Dimension::Nether).len(), 1);
        // Un second monde (racine seule, format d'avant P7) : Nether vide.
        let legacy_dir = format!("{dir}_legacy");
        std::fs::create_dir_all(world_path(&legacy_dir)).unwrap();
        std::fs::write(
            world_path(&legacy_dir).join("states.json"),
            r#"{"format":2,"blocks":[[9,9,9,1]]}"#,
        )
        .unwrap();
        assert_eq!(load_states_dim(&legacy_dir, Dimension::Overworld).len(), 1);
        assert!(load_states_dim(&legacy_dir, Dimension::Nether).is_empty());
        let _ = std::fs::remove_dir_all(world_path(&legacy_dir));

        // Block entities par dimension (format 1, fichier absent → vide).
        let entities = vec![SavedBlockEntity {
            pos: [4, 70, 4],
            kind: "chest".into(),
            slots: vec![Some(SavedStack {
                id: 1,
                count: 3,
                item: false,
                damage: None,
                meta: None,
            })],
            data: HashMap::new(),
            metas: Vec::new(),
            extra: HashMap::new(),
        }];
        write_block_entities_dim(&dir, Dimension::Nether, &entities);
        assert_eq!(load_block_entities_dim(&dir, Dimension::Nether), entities);
        assert!(load_block_entities_dim(&dir, Dimension::Overworld).is_empty());
        assert!(nether.join("block_entities.json").exists());

        let _ = std::fs::remove_dir_all(world_path(&dir));
    }

    /// Écrit un faux `level.dat` (NBT gzip minimal) : un monde Java lisible.
    fn write_fake_java(dir: &Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let data = Tag::Compound(vec![
            ("LevelName".to_string(), Tag::String(name.to_string())),
            ("DataVersion".to_string(), Tag::Int(3465)),
        ]);
        let root = nbt::Root::new(Tag::Compound(vec![("Data".to_string(), data)]));
        std::fs::write(dir.join("level.dat"), nbt::write_gzip(&root).unwrap()).unwrap();
    }

    /// `resolve_world_path` : guillemets, `~`, absolu, base, repli cwd.
    #[test]
    fn resolve_world_path_regles() {
        let root = tmp_root("resolve");
        std::fs::create_dir_all(root.join("Sub")).unwrap();
        // Guillemets et espaces retirés.
        assert_eq!(
            resolve_world_path("  \"Sub\"  ", &root).unwrap(),
            root.join("Sub")
        );
        assert_eq!(
            resolve_world_path("'Sub'", &root).unwrap(),
            root.join("Sub")
        );
        // Chemin absolu conservé tel quel.
        let abs = root.join("Sub");
        assert_eq!(
            resolve_world_path(abs.to_str().unwrap(), &root).unwrap(),
            abs
        );
        // Vide refusé.
        assert!(resolve_world_path("   ", &root).is_err());
        // Repli relatif au cwd quand `base` ne contient pas le chemin.
        assert_eq!(
            resolve_world_path("no_such_dir_xyz", &root).unwrap(),
            PathBuf::from("no_such_dir_xyz")
        );
        // `~` développé (dossier personnel absolu) si HOME est défini.
        if std::env::var_os("HOME").is_some() {
            assert!(resolve_world_path("~", &root).unwrap().is_absolute());
            assert!(resolve_world_path("~/x", &root).unwrap().is_absolute());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Import : copie dans `saves`, ignore `session.lock`, dossier unique,
    /// source jamais modifiée.
    #[test]
    fn copy_java_world_importe_et_ignore_session_lock() {
        let root = tmp_root("javacopy");
        let saves = root.join("saves");
        let src = root.join("ExternalWorld");
        write_fake_java(&src, "External");
        std::fs::write(src.join("session.lock"), b"lock").unwrap();
        std::fs::create_dir_all(src.join("region")).unwrap();
        std::fs::write(src.join("region/r.0.0.mca"), b"mca").unwrap();

        let save = copy_java_world(&src, &saves).unwrap();
        assert!(save.is_java());
        assert_eq!(save.dir, "ExternalWorld");
        assert_eq!(save.name, "External");
        assert_eq!(save.data_version, 3465);
        assert!(saves.join(&save.dir).join("level.dat").is_file());
        assert!(saves.join(&save.dir).join("region/r.0.0.mca").is_file());
        assert!(
            !saves.join(&save.dir).join("session.lock").exists(),
            "session.lock ignoré à la copie"
        );
        // La source n'est jamais écrite : son verrou reste en place.
        assert!(src.join("session.lock").exists());
        assert!(src.join("region/r.0.0.mca").exists());

        // Second import : le dossier reçoit un nom unique.
        let save2 = copy_java_world(&src, &saves).unwrap();
        assert_eq!(save2.dir, "ExternalWorld (1)");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Import depuis une archive `.zip` (dossier racine détecté, `session.lock`
    /// ignoré, nom issu du fichier zip).
    #[test]
    fn copy_java_world_depuis_zip() {
        use std::io::Write;
        let root = tmp_root("javazip");
        let saves = root.join("saves");
        let src = root.join("ZipWorld");
        write_fake_java(&src, "Zippy");
        std::fs::write(src.join("session.lock"), b"lock").unwrap();

        let zip_path = root.join("MyDownload.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("MyDownload/level.dat", opts).unwrap();
            zw.write_all(&std::fs::read(src.join("level.dat")).unwrap())
                .unwrap();
            zw.start_file("MyDownload/session.lock", opts).unwrap();
            zw.write_all(b"lock").unwrap();
            zw.finish().unwrap();
        }

        let save = copy_java_world(&zip_path, &saves).unwrap();
        assert_eq!(save.dir, "MyDownload");
        assert_eq!(save.name, "Zippy");
        assert!(saves.join(&save.dir).join("level.dat").is_file());
        assert!(
            !saves.join(&save.dir).join("session.lock").exists(),
            "session.lock de l'archive ignoré"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Import : source sans `level.dat` refusée ; destination dans la source
    /// refusée.
    #[test]
    fn copy_java_world_refuse_source_invalide_et_destination_interne() {
        let root = tmp_root("javabad");
        let saves = root.join("saves");
        let src = root.join("NotAWorld");
        std::fs::create_dir_all(&src).unwrap();
        assert!(copy_java_world(&src, &saves).is_err(), "level.dat requis");

        // Destination à l'intérieur de la source (copie infinie).
        write_fake_java(&src, "Inside");
        let inside = src.join("saves");
        let err = match copy_java_world(&src, &inside) {
            Err(e) => e,
            Ok(_) => panic!("destination à l'intérieur de la source acceptée"),
        };
        assert!(err.contains("intérieur"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Export : copie vers `<dossier>_rustexport`, jamais d'écrasement.
    #[test]
    fn export_copy_n_ecrase_pas() {
        let root = tmp_root("exportcopy");
        let saves = root.join("saves");
        let src = saves.join("MyWorld");
        write_fake_java(&src, "MyWorld");
        let save = WorldSave {
            dir: "MyWorld".into(),
            path: src.clone(),
            format: WorldFormat::Java,
            ..WorldSave::default()
        };
        let backups = root.join("backups");
        let p1 = export_copy(&save, &backups).unwrap();
        assert_eq!(p1.file_name().unwrap(), "MyWorld_rustexport");
        assert!(p1.join("level.dat").is_file());
        let p2 = export_copy(&save, &backups).unwrap();
        assert_eq!(p2.file_name().unwrap(), "MyWorld_rustexport_1");
        assert!(p2.join("level.dat").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nuage d'effet natif : tous les champs `AreaEffectCloud` (potion de
    /// base, effets ajoutés, couleur fixée, RNG, marqueur de souffle) font
    /// l'aller-retour `entities.json` sans perte.
    #[test]
    fn saved_area_effect_cloud_round_trip() {
        use crate::entity::boss::{AreaEffectCloud, CloudEffect, CloudParticle};
        let mut cloud = AreaEffectCloud::new(cgmath::Vector3::new(4.5, 70.25, -2.5), 0xC0FF_EE11);
        cloud.set_radius(4.25);
        cloud.set_radius_on_use(-0.5);
        cloud.set_radius_per_tick(-0.005);
        cloud.set_duration(420);
        cloud.set_wait_time(15);
        cloud.set_reapplication_delay(7);
        cloud.set_duration_on_use(-5);
        cloud.set_tick_count(33);
        cloud.set_particle(CloudParticle::DragonBreath);
        cloud.set_potion(Some("strong_harming"));
        cloud.add_effect(CloudEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 2,
            duration: 180,
            ambient: true,
            visible: false,
            instant: false,
            color: crate::minecraft_data::mob_effect_color(19),
        });
        cloud.set_breath_cloud(true);
        // Avance le RNG visuel puis vérifie sa persistance exacte.
        let _ = cloud.tick(&[]);
        let saved = SavedAreaEffectCloud::from_cloud(&cloud);
        assert_eq!(saved.potion.as_deref(), Some("minecraft:strong_harming"));
        assert_eq!(saved.effects.len(), 1);
        assert_eq!(saved.effects[0].id, "minecraft:poison");
        assert_eq!(saved.effects[0].amplifier, 2);
        assert_eq!(saved.effects[0].duration, 180);
        assert!(saved.effects[0].ambient);
        assert!(!saved.effects[0].visible);

        let json = serde_json::to_string(&saved).unwrap();
        let reread: SavedAreaEffectCloud = serde_json::from_str(&json).unwrap();
        assert_eq!(reread, saved);

        let back = reread.to_cloud();
        assert_eq!(back.position(), cgmath::Vector3::new(4.5, 70.25, -2.5));
        assert!((back.radius() - 4.245).abs() < 1e-6, "4,25 − radiusPerTick au tick");
        assert_eq!(back.radius_on_use(), -0.5);
        assert_eq!(back.radius_per_tick(), -0.005);
        assert_eq!(back.duration(), 420);
        assert_eq!(back.wait_time(), 15);
        assert_eq!(back.reapplication_delay(), 7);
        assert_eq!(back.duration_on_use(), -5);
        assert_eq!(back.tick_count(), 34, "tick_count avancé par le tick");
        assert_eq!(back.particle(), CloudParticle::DragonBreath);
        assert_eq!(back.potion(), Some("minecraft:strong_harming"));
        assert!(back.is_breath_cloud());
        assert_eq!(back.rng_state(), cloud.rng_state());
        assert_eq!(back.effects(), cloud.effects());
        assert_eq!(back.color(), cloud.color());

        // Couleur fixée : `fixed_color` et `Color` persistent.
        let mut fixed = AreaEffectCloud::new(cgmath::Vector3::new(0.0, 64.0, 0.0), 9);
        fixed.set_fixed_color(0x11_2233);
        let saved = SavedAreaEffectCloud::from_cloud(&fixed);
        assert!(saved.fixed_color);
        assert_eq!(saved.color, 0x11_2233);
        let back = saved.to_cloud();
        assert!(back.is_fixed_color());
        assert_eq!(back.color(), 0x11_2233);

        // Fichier natif complet : le nuage survit à `entities.json`.
        let base = tmp_root("cloud").join("w");
        let entities = SavedEntities {
            area_effect_clouds: vec![saved],
            ..Default::default()
        };
        write_entities_to(&base, &entities);
        let from_disk = load_entities_from(&base);
        assert_eq!(from_disk.area_effect_clouds, entities.area_effect_clouds);
        let _ = std::fs::remove_dir_all(tmp_root("cloud"));
    }

    /// Aller-retour `entities.json` : villageois (métier/niveau/XP), item
    /// enchanté (ItemMeta), bateau, boss (phase/PV), raid, pêche.
    #[test]
    fn entities_round_trip_villager_item_boat_boss() {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        use crate::entity::villager::VillagerState;
        use crate::entity::ItemEntity;
        use crate::minecraft_data::{ItemMeta, Profession};
        use crate::world::vehicle::{Boat, BoatKind};

        assert!(
            crate::minecraft_data::init(),
            "données Prismarine requises pour régénérer les offres"
        );

        let base = tmp_root("entities").join("w");
        std::fs::create_dir_all(&base).unwrap();

        let mut rng = 0x1234_5678u32;
        let mut villager = Mob::new(
            MobKind::Villager,
            cgmath::Vector3::new(4.5, 70.0, -2.5),
            &mut rng,
        );
        villager.health = 17.0;
        villager.baby = true;
        villager.baby_age = 1234;
        villager.variants.villager_type =
            Some(crate::render::entity::variants::VillagerType::Desert);
        let mut state = VillagerState::new(Profession::Librarian, 0xDEAD_BEEF);
        state.data.level = 3;
        state.data.xp = 42;
        state.uses = vec![1, 0, 2];
        state.home = Some(crate::world::gen::feature::Pos::new(1, 64, 2));
        villager.villager = Some(state);

        let mut item = ItemEntity::spawn_item(764, 764, 1, 3, 70, 3, &mut rng);
        let mut meta = ItemMeta::default();
        assert!(meta.add("sharpness", 5));
        meta.custom_name = Some("Épée test".to_string());
        meta.damage = 7;
        meta.unbreakable = true;
        item.meta = Some(meta.clone());
        item.pickup_delay = 5;
        item.health = 3;
        item.owner = Some(crate::entity::ItemOwner::Mob {
            uid: 77,
            kind: crate::entity::registry::MobKind::Allay,
            baby: false,
            java_uuid: None,
        });

        let mut boat = Boat::with_chest(BoatKind::Bamboo, cgmath::Vector3::new(1.0, 62.0, 5.0));
        boat.passengers[0] = Some(9);
        boat.yaw = 91.0;

        let entities = SavedEntities {
            mobs: vec![SavedMob::from_mob(&villager)],
            items: vec![SavedItemEntity::from_item(&item)],
            decorations: Vec::new(),
            armor_stands: Vec::new(),
            boats: vec![SavedBoat::from_boat(&boat)],
            minecarts: Vec::new(),
            bosses: vec![SavedBoss {
                id: 3,
                kind: "wither".into(),
                health: 150.0,
                position: SavedVec3::new(0.0, 80.0, 0.0),
                velocity: SavedVec3::new(0.1, 0.0, 0.2),
                phase: "Flee".into(),
                phase_ticks: 12,
                seed: 77,
                last_phase: "Flee".into(),
                extra: HashMap::new(),
            }],
            primed_tnt: vec![SavedPrimedTnt {
                position: SavedVec3::new(2.5, 70.0, -3.5),
                velocity: SavedVec3::new(-0.04, 0.2, 0.01),
                fuse: 67,
                on_ground: false,
            }],
            xp_orbs: Vec::new(),
            falling_blocks: Vec::new(),
            area_effect_clouds: Vec::new(),
            projectiles: Vec::new(),
            next_boss_id: 4,
            raids: SavedRaidState {
                bad_omen: 3,
                hero: Some(SavedHero {
                    level: 2,
                    remaining_ticks: 900,
                }),
                raids: Vec::new(),
                raid_seed: 0xFEED,
                extra: HashMap::new(),
            },
            wandering_trader: SavedWanderingTrader {
                spawn_delay: 1200,
                spawn_chance: 50,
            },
            fishing: Some(SavedFishing {
                cast: true,
                wait_ticks: 40,
                bite_ticks: 0,
                nibble_ticks: 25,
                wait_lure: 2,
                bobber_pos: SavedVec3::new(8.0, 61.0, 8.0),
                lure: 2,
                luck: 1,
                in_open_water: true,
                rod_damage: 13,
                rod_max_damage: 64,
                rod_broken: false,
                rng: 123,
                fish_angle: 42.5,
                last_category: Some("treasure".into()),
                bobber_velocity: SavedVec3::new(0.15, -0.03, -0.2),
                bobber_physics: true,
                bobber_bobbing: true,
                bobber_out_of_water: 3,
                bobber_life: 17,
                player_luck: 1.5,
                hooked_entity: Some("mob".into()),
                fx_rng: Some(0x1234_5678),
                bite_sound_pitch: Some(1.13),
                particles: vec![SavedFishingParticle {
                    kind: "bubble".into(),
                    position: SavedVec3::new(8.25, 61.5, 8.75),
                    velocity: SavedVec3::new(0.01, 0.02, -0.01),
                }],
                extra: HashMap::new(),
            }),
            fishing_xp: 9,
            dragon_fight: None,
        };
        write_entities_to(&base, &entities);
        let back = load_entities_from(&base);
        assert_eq!(back, entities, "aller-retour exact (hors extras)");

        // Métadonnées d'item : enchantement, nom, dégâts et incassable.
        let restored_item = back.items[0].to_item(&mut rng);
        let restored_meta = restored_item.meta.as_ref().expect("ItemMeta conservée");
        assert_eq!(restored_meta.level("sharpness"), 5);
        assert_eq!(restored_meta.custom_name.as_deref(), Some("Épée test"));
        assert_eq!(restored_meta.damage, 7);
        assert!(restored_meta.unbreakable);
        assert_eq!(restored_item.health, 3, "santé de pile conservée");
        assert_eq!(
            restored_item.owner,
            Some(crate::entity::ItemOwner::Mob {
                uid: 77,
                kind: crate::entity::registry::MobKind::Allay,
                baby: false,
                java_uuid: None,
            }),
            "expéditeur `ItemEntity.thrower` conservé"
        );

        // Villageois : profession, niveau, XP et POI.
        let restored_villager = back.mobs[0].to_mob(&mut rng).expect("mob relu");
        let state = restored_villager
            .villager
            .as_ref()
            .expect("villageois relu");
        assert_eq!(state.data.profession, Profession::Librarian);
        assert_eq!(state.level(), 3);
        assert_eq!(state.xp(), 42);
        assert_eq!(
            state.home,
            Some(crate::world::gen::feature::Pos::new(1, 64, 2))
        );
        // Offres accumulées par niveau (Vanilla `updateTrades` : 2 par niveau) :
        // les trois compteurs sauvegardés sont conservés en tête de liste.
        assert_eq!(&state.uses[..3], &[1, 0, 2]);
        assert!(state.uses[3..].iter().all(|used| *used == 0));

        let restored_boat = back.boats[0].to_boat().expect("bateau relu");
        assert_eq!(restored_boat.kind, BoatKind::Bamboo);
        assert!(restored_boat.chest);
        assert_eq!(restored_boat.passengers[0], Some(9));

        assert_eq!(back.bosses[0].phase, "Flee");
        assert_eq!(back.bosses[0].health, 150.0);
        assert_eq!(back.raids.bad_omen, 3);
        assert_eq!(back.fishing.as_ref().unwrap().rod_damage, 13);
        assert_eq!(back.fishing.as_ref().unwrap().fish_angle, 42.5);
        let fishing = back.fishing.as_ref().unwrap().to_state();
        assert_eq!(fishing.fish_angle, 42.5, "fishAngle restauré dans l'état");
        assert_eq!(fishing.bobber_velocity, cgmath::Vector3::new(0.15, -0.03, -0.2));
        assert!(fishing.bobber_physics);
        assert!(fishing.bobber_bobbing);
        assert_eq!(fishing.bobber_out_of_water, 3);
        assert_eq!(fishing.bobber_life, 17);
        assert_eq!(fishing.player_luck, 1.5);
        assert_eq!(
            fishing.hooked_entity,
            Some(crate::world::fishing::HookedEntityKind::Mob)
        );
        assert_eq!(fishing.visual_rng(), 0x1234_5678);
        assert_eq!(fishing.bite_sound_pitch(), 1.13);
        let particles = fishing.particles_snapshot();
        assert_eq!(particles.len(), 1);
        assert_eq!(particles[0].kind, crate::world::fishing::FishingParticleKind::Bubble);
        assert_eq!(particles[0].position, cgmath::Vector3::new(8.25, 61.5, 8.75));
        assert_eq!(particles[0].velocity, cgmath::Vector3::new(0.01, 0.02, -0.01));
        assert_eq!(back.primed_tnt.len(), 1);
        let primed = back.primed_tnt[0].to_primed();
        assert_eq!(primed.fuse, 67);
        assert_eq!(primed.position, cgmath::Vector3::new(2.5, 70.0, -3.5));
        assert_eq!(primed.velocity, cgmath::Vector3::new(-0.04, 0.2, 0.01));
        assert!(primed.owner.is_none());
        std::fs::remove_dir_all(base.parent().unwrap().parent().unwrap()).ok();
    }

    /// `ItemEntity.target` (`Owner` NBT) : aller-retour natif `SavedItemEntity`
    /// et rétrocompatibilité (ancien JSON sans `target` → `None`).
    #[test]
    fn item_entity_target_roundtrip_natif() {
        let mut rng = 0x5151u32;
        let mut item = crate::entity::ItemEntity::spawn_item(1, 1, 1, 0, 70, 0, &mut rng);
        item.target = Some([11, 22, 33, 44]);
        let saved = SavedItemEntity::from_item(&item);
        assert_eq!(saved.target, Some([11, 22, 33, 44]));
        let back = saved.to_item(&mut rng);
        assert_eq!(back.target, Some([11, 22, 33, 44]));
        // JSON : le champ n'apparaît que s'il est présent.
        let json = serde_json::to_string(&saved).unwrap();
        assert!(json.contains("\"target\""), "target sérialisé : {json}");
        let old: SavedItemEntity = serde_json::from_str(
            r#"{"item_id":1,"block_id":1,"count":1,"position":{"x":0.0,"y":70.0,"z":0.0},"velocity":{"x":0.0,"y":0.0,"z":0.0}}"#,
        )
        .unwrap();
        assert_eq!(old.target, None, "ancien JSON rétrocompatible");
        let mut no_target = saved.clone();
        no_target.target = None;
        assert!(!serde_json::to_string(&no_target).unwrap().contains("\"target\""));
    }

    /// Cheval-squelette piégé : `skeleton_trap`/`skeleton_trap_time` font
    /// l'aller-retour `SavedMob` (sauvegarde native `entities.json`).
    #[test]
    fn skeleton_horse_trap_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 17u32;
        let mut horse = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::SkeletonHorse,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        horse.skeleton_trap = true;
        horse.skeleton_trap_time = 18_000;
        let saved = SavedMob::from_mob(&horse);
        assert!(saved.skeleton_trap);
        assert_eq!(saved.skeleton_trap_time, 18_000);
        let back = saved.to_mob(&mut rng).expect("cheval-squelette relu");
        assert!(back.skeleton_trap);
        assert_eq!(back.skeleton_trap_time, 18_000);
        // Ancien JSON sans champs : valeurs par défaut.
        let old: SavedMob = serde_json::from_str("{}").unwrap();
        assert!(!old.skeleton_trap);
        assert_eq!(old.skeleton_trap_time, 0);
    }

    /// Vindicator Johnny : `is_johnny` persiste dans la sauvegarde native même
    /// si le nom personnalisé change ensuite (`Vindicator.java:148`).
    #[test]
    fn vindicator_johnny_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 23u32;
        let mut mob = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Vindicator,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        mob.set_custom_name(Some("Johnny".to_string()));
        assert!(mob.is_johnny);
        let saved = SavedMob::from_mob(&mob);
        assert!(saved.is_johnny);
        let back = saved.to_mob(&mut rng).expect("vindicator relu");
        assert!(back.is_johnny);
        assert_eq!(back.custom_name.as_deref(), Some("Johnny"));
        // Ancien JSON sans `is_johnny` : défaut faux.
        let old: SavedMob = serde_json::from_str("{}").unwrap();
        assert!(!old.is_johnny);
    }

    /// Cheval : `Tame`, `Owner`, selle, armure et coffre 15 slots font
    /// l'aller-retour `SavedMob`.
    #[test]
    fn horse_equipment_roundtrip_native() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 5u32;
        let mut horse = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Donkey,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        horse.horse_tamed = true;
        horse.horse_owner = Some([1, -2, 3, -4]);
        horse.horse_max_health = 23.0;
        horse.horse_movement_speed = 0.2814;
        horse.horse_jump_strength = 0.7351;
        horse.horse_saddled = true;
        horse.horse_chest = true;
        horse.variants.horse_armor =
            Some(crate::render::entity::variants::HorseArmor::Diamond);
        let stone = crate::minecraft_data::id_by_name("stone").unwrap() as u16;
        horse.horse_storage[0] = crate::inventory::ItemStack::new(stone, 32);
        horse.horse_storage[14] = crate::inventory::ItemStack::new(stone, 7);

        let saved = SavedMob::from_mob(&horse);
        assert_eq!(saved.horse_owner, Some([1, -2, 3, -4]));
        assert!((saved.horse_movement_speed - 0.2814).abs() < 1e-6);
        assert!(saved.horse_saddle.is_some());
        assert!(saved.horse_armor_item.is_some());
        assert_eq!(saved.horse_storage.len(), 15);
        assert_eq!(saved.horse_storage[14].count, 7);

        let back = saved.to_mob(&mut rng).expect("cheval relu");
        assert!(back.horse_tamed);
        assert_eq!(back.horse_owner, Some([1, -2, 3, -4]));
        assert!((back.horse_max_health - 23.0).abs() < 1e-6);
        assert!((back.horse_movement_speed - 0.2814).abs() < 1e-6);
        assert!((back.horse_jump_strength - 0.7351).abs() < 1e-6);
        assert!(back.horse_saddled);
        assert!(back.horse_chest);
        assert_eq!(
            back.variants.horse_armor,
            Some(crate::render::entity::variants::HorseArmor::Diamond)
        );
        assert_eq!(back.horse_storage[0].count, 32);
        assert_eq!(back.horse_storage[14].count, 7);
        assert!(back.horse_storage[1].is_empty(), "slots vides conservés");
    }

    /// Champs de reproduction/apprivoisement : `SavedMob` JSON aller-retour
    /// (love_cause, forced_age, tame/owner/sitting, trusting, horse_temper),
    /// y compris 20 PV du loup apprivoisé.
    #[test]
    fn breeding_tamable_fields_roundtrip_native() {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        let mut rng = 31u32;
        let owner = [11, -22, 33, -44];
        let cause = [1, 2, 3, 4];
        let mut wolf = Mob::new(MobKind::Wolf, cgmath::Vector3::new(1.0, 64.0, 2.0), &mut rng);
        wolf.tame = true;
        wolf.owner = Some(owner);
        wolf.sitting = true;
        wolf.health = 20.0;
        wolf.in_love = 123;
        wolf.love_cause = Some(cause);
        wolf.forced_age = 2400;
        let saved = SavedMob::from_mob(&wolf);
        assert_eq!(saved.love_cause, Some(cause));
        assert_eq!(saved.forced_age, 2400);
        assert!(saved.tame);
        assert_eq!(saved.owner, Some(owner));
        assert!(saved.sitting);
        // Aller-retour JSON texte (serde) puis reconstruction.
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMob = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, saved);
        let back = parsed.to_mob(&mut rng).expect("loup relu");
        assert!(back.tame);
        assert_eq!(back.owner, Some(owner));
        assert!(back.sitting);
        assert_eq!(back.health, 20.0, "santé max du loup apprivoisé");
        assert_eq!(back.in_love, 123);
        assert_eq!(back.love_cause, Some(cause));
        assert_eq!(back.forced_age, 2400);

        let mut ocelot = Mob::new(MobKind::Ocelot, cgmath::Vector3::new(1.0, 64.0, 2.0), &mut rng);
        ocelot.trusting = true;
        let back = SavedMob::from_mob(&ocelot).to_mob(&mut rng).unwrap();
        assert!(back.trusting);

        let mut horse = Mob::new(MobKind::Horse, cgmath::Vector3::new(1.0, 64.0, 2.0), &mut rng);
        horse.horse_tamed = true;
        horse.horse_owner = Some(owner);
        horse.horse_temper = 77;
        let back = SavedMob::from_mob(&horse).to_mob(&mut rng).unwrap();
        assert!(back.horse_tamed);
        assert_eq!(back.horse_owner, Some(owner));
        assert_eq!(back.horse_temper, 77);
    }

    /// Ancienne sauvegarde de pêche sans les champs ajoutés : valeurs par
    /// défaut (pitch 1.0, PRNG visuel dérivé de la graine, aucune particule,
    /// aucune entité ferrée), sans perdre les champs historiques.
    #[test]
    fn saved_fishing_old_json_defaults_and_state_roundtrip() {
        let old: SavedFishing = serde_json::from_value(serde_json::json!({
            "cast": true,
            "wait_ticks": 40,
            "bite_ticks": 0,
            "nibble_ticks": 25,
            "wait_lure": 2,
            "bobber_pos": {"x": 8.0, "y": 61.0, "z": 8.0},
            "lure": 2,
            "luck": 1,
            "in_open_water": true,
            "rod_damage": 13,
            "rod_max_damage": 64,
            "rod_broken": false,
            "rng": 123,
            "fish_angle": 42.5,
            "last_category": "treasure"
        }))
        .unwrap();
        let state = old.to_state();
        assert!(state.cast);
        assert_eq!(state.fish_angle, 42.5);
        assert_eq!(state.bobber_velocity, cgmath::Vector3::new(0.0, 0.0, 0.0));
        assert!(!state.bobber_physics);
        assert!(!state.bobber_bobbing);
        assert_eq!(state.hooked_entity, None);
        assert_eq!(state.bite_sound_pitch(), 1.0);
        assert_eq!(state.visual_rng(), 123 ^ 0x85EB_CA6B);
        assert!(state.particles_snapshot().is_empty());

        // Aller-retour complet depuis l'état (particules et PRNG visuels
        // compris, sans consommer le PRNG de jeu).
        let mut source = crate::world::fishing::FishingState::new(3, 2, 777);
        source.cast = true;
        source.bobber_velocity = cgmath::Vector3::new(0.2, -0.04, 0.1);
        source.bobber_physics = true;
        source.bobber_bobbing = true;
        source.bobber_out_of_water = 4;
        source.bobber_life = 9;
        source.player_luck = 2.0;
        source.hooked_entity = Some(crate::world::fishing::HookedEntityKind::Item);
        source.set_visual_rng(0xDEAD_BEEF);
        source.set_bite_sound_pitch(0.87);
        source.restore_particles(vec![
            crate::world::fishing::FishingParticle {
                kind: crate::world::fishing::FishingParticleKind::Fishing,
                position: cgmath::Vector3::new(1.0, 2.0, 3.0),
                velocity: cgmath::Vector3::new(0.1, 0.0, -0.1),
            },
            crate::world::fishing::FishingParticle {
                kind: crate::world::fishing::FishingParticleKind::Splash,
                position: cgmath::Vector3::new(4.0, 5.0, 6.0),
                velocity: cgmath::Vector3::new(0.0, 0.2, 0.0),
            },
        ]);
        let back = SavedFishing::from_state(&source).unwrap().to_state();
        assert_eq!(back.bobber_velocity, source.bobber_velocity);
        assert_eq!(back.bobber_life, 9);
        assert_eq!(back.player_luck, 2.0);
        assert_eq!(back.hooked_entity, source.hooked_entity);
        assert_eq!(back.visual_rng(), 0xDEAD_BEEF);
        assert_eq!(back.bite_sound_pitch(), 0.87);
        assert_eq!(back.particles_snapshot(), source.particles_snapshot());
        assert_eq!(back.rng, 777);
    }

    /// Les champs JSON inconnus (fichier et enregistrements) survivent à un
    /// chargement puis réécriture.
    #[test]
    fn entities_preserve_unknown_fields() {
        let base = tmp_root("entities_extra").join("w");
        std::fs::create_dir_all(&base).unwrap();
        let raw = serde_json::json!({
            "format": 1,
            "future_top": {"x": 1},
            "mobs": [{
                "kind": "minecraft:pig",
                "position": {"x": 1.0, "y": 2.0, "z": 3.0},
                "velocity": {"x": 0.0, "y": 0.0, "z": 0.0},
                "yaw": 0.0,
                "head_yaw": 0.0,
                "head_pitch": 0.0,
                "health": 10.0,
                "future_mob_field": [1, 2, 3]
            }],
            "items": [],
            "decorations": [{
                "kind": "item_frame",
                "uuid": [1, 2, 3, 4],
                "future_deco_field": {"a": 1}
            }],
            "armor_stands": [{
                "uuid": [5, 6, 7, 8],
                "future_stand_field": "gardé"
            }],
            "boats": [],
            "minecarts": [],
            "bosses": [],
            "raids": {},
            "fishing": null
        });
        std::fs::write(base.join("entities.json"), raw.to_string()).unwrap();
        let loaded = load_entities_from(&base);
        assert_eq!(loaded.mobs.len(), 1);
        write_entities_to(&base, &loaded);
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(base.join("entities.json")).unwrap())
                .unwrap();
        assert_eq!(value["future_top"]["x"], 1);
        assert_eq!(
            value["mobs"][0]["future_mob_field"],
            serde_json::json!([1, 2, 3])
        );
        assert_eq!(
            value["decorations"][0]["future_deco_field"],
            serde_json::json!({"a": 1})
        );
        assert_eq!(
            value["armor_stands"][0]["future_stand_field"],
            "gardé"
        );

        // POI : même garantie.
        let raw = serde_json::json!({
            "format": 1,
            "future_poi_top": true,
            "pois": [{
                "pos": [0, 64, 0],
                "kind": "home",
                "free_tickets": 0,
                "max_tickets": 1,
                "future_poi_field": "gardé"
            }]
        });
        std::fs::write(base.join("poi.json"), raw.to_string()).unwrap();
        let pois = load_pois_from(&base);
        assert_eq!(pois.len(), 1);
        write_pois_to(&base, &pois);
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(base.join("poi.json")).unwrap()).unwrap();
        assert_eq!(value["future_poi_top"], true);
        assert_eq!(value["pois"][0]["future_poi_field"], "gardé");
        std::fs::remove_dir_all(base.parent().unwrap().parent().unwrap()).ok();
    }

    /// POI : aller-retour des tickets et restauration idempotente (aucun
    /// doublon quand un chunk régénère les mêmes POI).
    #[test]
    fn poi_round_trip_and_restore_is_idempotent() {
        use crate::world::gen::feature::Pos;
        use crate::world::poi::{PoiManager, PoiType};

        let base = tmp_root("poi").join("w");
        let mut manager = PoiManager::new();
        manager
            .add_default(Pos::new(3, 64, 4), PoiType::Home)
            .unwrap();
        manager
            .add(Pos::new(5, 64, 5), PoiType::Meeting, 10)
            .unwrap();
        manager.reserve(Pos::new(3, 64, 4)).unwrap();
        let saved = snapshot_pois(&manager);
        write_pois_to(&base, &saved);
        let back = load_pois_from(&base);
        assert_eq!(back, saved);
        let mut restored = PoiManager::new();
        restore_pois(&mut restored, &back);
        restore_pois(&mut restored, &back);
        assert_eq!(restored.len(), manager.len(), "aucun doublon");
        assert_eq!(
            restored.get(Pos::new(3, 64, 4)).unwrap().free_tickets,
            0,
            "tickets réservés conservés"
        );
        assert_eq!(restored.get(Pos::new(5, 64, 5)).unwrap().free_tickets, 10);
        std::fs::remove_dir_all(base.parent().unwrap().parent().unwrap()).ok();
    }

    /// Cache de lumière : aller-retour zlib, atomicité et invalidation par
    /// empreinte (états/level) ou version.
    #[test]
    fn light_cache_round_trip_and_invalidation() {
        let count = crate::world::chunk::Chunk::block_count();
        let states = vec![[1i64, 64, 2, 3], [-5, 70, 9, 12]];
        let fp = light_cache_fingerprint(42, 0, true, Dimension::Overworld, &states);
        // Toute variation de level ou d'état change l'empreinte.
        assert_ne!(
            fp,
            light_cache_fingerprint(43, 0, true, Dimension::Overworld, &states)
        );
        assert_ne!(
            fp,
            light_cache_fingerprint(42, 1, true, Dimension::Overworld, &states)
        );
        assert_ne!(
            fp,
            light_cache_fingerprint(42, 0, false, Dimension::Overworld, &states)
        );
        assert_ne!(
            fp,
            light_cache_fingerprint(42, 0, true, Dimension::Nether, &states)
        );
        assert_ne!(
            fp,
            light_cache_fingerprint(
                42,
                0,
                true,
                Dimension::Overworld,
                &[[1, 64, 2, 4], [-5, 70, 9, 12]]
            )
        );

        let a = vec![0x5Au8; count];
        let b = vec![0xA5u8; count];
        let base = tmp_root("lightcache");
        let mut writer = LightCacheWriter::new(fp);
        writer.add((0, 0), &a);
        writer.add((-3, 7), &b);
        let size = writer.write_at(&base).unwrap();
        assert!(size > 0);
        assert!(light_cache_path_at(&base).is_file());
        assert!(!base.join("light.bin.tmp").exists(), "écriture atomique");

        let cache = load_light_cache_at(&base, fp).expect("cache valide");
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.chunk((0, 0)).unwrap(), a);
        assert_eq!(cache.chunk((-3, 7)).unwrap(), b);
        assert!(cache.chunk((99, 99)).is_none());
        // Empreinte différente (états/level modifiés) : cache rejeté.
        assert!(load_light_cache_at(&base, fp ^ 1).is_none());
        // Version inconnue : cache rejeté.
        let path = light_cache_path_at(&base);
        let mut raw = std::fs::read(&path).unwrap();
        raw[8] = 0xFF;
        std::fs::write(&path, &raw).unwrap();
        assert!(load_light_cache_at(&base, fp).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Cache incrémental : un blob dont la révision de lumière n'a pas changé
    /// est réutilisé tel quel (`add_precompressed`, aucune recompression) ; le
    /// nouveau fichier porte la nouvelle empreinte et les révisions à jour.
    #[test]
    fn light_cache_incremental_reutilise_les_blobs_inchanges() {
        let count = crate::world::chunk::Chunk::block_count();
        let a = vec![0x11u8; count];
        let b = vec![0x22u8; count];
        let c = vec![0x33u8; count];
        let base = tmp_root("lightcache_inc");

        let fp1 = 0xABCDu64;
        let mut w = LightCacheWriter::new(fp1);
        w.add_with_revision((0, 0), &a, 7);
        w.add_with_revision((1, 0), &b, 9);
        assert_eq!(w.reused(), 0);
        w.write_at(&base).unwrap();

        let old = load_light_cache_unchecked_at(&base).expect("cache lisible");
        let (rev_a, comp_a) = old.compressed_chunk((0, 0)).expect("blob A");
        assert_eq!(rev_a, 7);
        assert_eq!(old.chunk_with_revision((0, 0)).unwrap(), (a.clone(), 7));
        assert_eq!(old.chunk_with_revision((1, 0)).unwrap(), (b.clone(), 9));

        // Empreinte changée + B modifié : A est réutilisé sans recompression.
        let fp2 = fp1 ^ 0xFF;
        let mut w2 = LightCacheWriter::new(fp2);
        w2.add_precompressed((0, 0), comp_a, rev_a);
        w2.add_with_revision((1, 0), &c, 10);
        assert_eq!(w2.reused(), 1);
        w2.write_at(&base).unwrap();

        let loaded = load_light_cache_at(&base, fp2).expect("nouvelle empreinte");
        assert_eq!(loaded.fingerprint, fp2);
        assert_eq!(loaded.chunk_with_revision((0, 0)).unwrap(), (a.clone(), 7));
        assert_eq!(loaded.chunk_with_revision((1, 0)).unwrap(), (c, 10));
        assert!(load_light_cache_at(&base, fp1).is_none());

        // Ça reste lisible sans empreinte pour la sauvegarde suivante.
        let raw = load_light_cache_unchecked_at(&base).expect("lecture brute");
        assert_eq!(raw.fingerprint, fp2);
        assert_eq!(raw.len(), 2);

        // Format v1 (sans révision) : relu avec révision 0 (pas de réutilisation).
        let mut v1 = Vec::new();
        v1.extend_from_slice(&super::LIGHT_CACHE_MAGIC[..]);
        v1.extend_from_slice(&super::LIGHT_CACHE_VERSION_V1.to_le_bytes());
        v1.extend_from_slice(&55u64.to_le_bytes());
        v1.extend_from_slice(&1u32.to_le_bytes());
        v1.extend_from_slice(&0i32.to_le_bytes());
        v1.extend_from_slice(&0i32.to_le_bytes());
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut enc, &a).unwrap();
        let comp = enc.finish().unwrap();
        v1.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        v1.extend_from_slice(&(count as u32).to_le_bytes());
        v1.extend_from_slice(&comp);
        std::fs::write(light_cache_path_at(&base), &v1).unwrap();
        let legacy = load_light_cache_unchecked_at(&base).expect("v1 lisible");
        assert_eq!(legacy.chunk_with_revision((0, 0)).unwrap(), (a, 0));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// **Mesure reproductible** (`#[ignore]`) : écriture complète vs incrémentale
    /// d'un cache `light.bin` de 200 chunks (un seul chunk modifié).
    #[test]
    #[ignore = "benchmark long"]
    fn bench_light_cache_incremental() {
        use std::time::Instant;
        let count = crate::world::chunk::Chunk::block_count();
        let chunks: Vec<(i32, i32, Vec<u8>)> = (0..200)
            .map(|i| {
                let mut v = vec![0u8; count];
                // Motif de lumière réaliste : ciel constant + quelques sources.
                for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
                    let val = if y > 100 { (15u8 << 4) | 0x0F } else { 0x0F };
                    let start = y * 256;
                    v[start..start + 256].fill(val);
                }
                v[(i as usize * 977) % count] = (i as u8).wrapping_mul(13) | 1;
                v
            })
            .map(|v| (i32::default(), 0, v))
            .collect();

        let full_start = Instant::now();
        let mut full = LightCacheWriter::new(1);
        for (i, (_, _, data)) in chunks.iter().enumerate() {
            full.add_with_revision((i as i32, 0), data, 7);
        }
        let full_bytes: usize = full.data.iter().len();
        let full_ms = full_start.elapsed().as_secs_f64() * 1e3;

        // « Ancien » cache sérialisé en mémoire pour réutilisation.
        let base = tmp_root("lightcache_bench");
        full.write_at(&base).unwrap();
        let old = load_light_cache_unchecked_at(&base).expect("cache");
        let inc_start = Instant::now();
        let mut inc = LightCacheWriter::new(2);
        for (i, (_, _, data)) in chunks.iter().enumerate() {
            let key = (i as i32, 0);
            if i == 0 {
                inc.add_with_revision(key, data, 8);
            } else if let Some((rev, comp)) = old.compressed_chunk(key) {
                inc.add_precompressed(key, comp, rev);
            }
        }
        let inc_ms = inc_start.elapsed().as_secs_f64() * 1e3;
        assert_eq!(inc.reused(), 199);
        assert_eq!(inc.len(), 200);
        let _ = full_bytes;
        eprintln!(
            "[BENCH] light.bin 200 chunks : complet {full_ms:.2} ms vs incrémental (199 réutilisés) {inc_ms:.2} ms"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Cadre/tableau natif : capture JSON → reconstruction identique.
    #[test]
    fn saved_decoration_round_trip() {
        use crate::entity::decoration::{Decoration, ItemFrame, Painting};
        use crate::world::chunk::Face;
        let mut frame = ItemFrame::new([1, 70, 2], Face::East, true, Some([1, 2, 3, 4]));
        frame.rotation = 3;
        frame.item = crate::inventory::ItemStack {
            id: 264,
            count: 1,
            item: true,
            ..Default::default()
        };
        let decoration = Decoration::Frame(frame.clone());
        let saved = SavedDecoration::from_decoration(&decoration);
        assert_eq!(saved.kind, "glow_item_frame");
        assert_eq!(saved.to_decoration(), Some(decoration));

        let painting =
            Painting::new([4, 64, 4], Face::North, "bust", None).expect("variante");
        let decoration = Decoration::Painting(painting);
        let saved = SavedDecoration::from_decoration(&decoration);
        assert_eq!(saved.kind, "painting");
        assert_eq!(saved.to_decoration(), Some(decoration));
    }

    /// `Item.tag` d'un cadre : enchantement, `Damage` et champ inconnu
    /// conservés à l'aller-retour JSON, fichier natif et ancien format.
    #[test]
    fn saved_decoration_conserve_item_tag() {
        use crate::entity::decoration::{Decoration, ItemFrame};
        use crate::minecraft_data::{EnchantmentInstance, ItemMeta};
        use crate::world::chunk::Face;
        let mut frame = ItemFrame::new([1, 70, 2], Face::North, false, Some([5, 6, 7, 8]));
        frame.item = crate::inventory::ItemStack {
            id: 264,
            count: 1,
            item: true,
            ..Default::default()
        };
        let mut meta = ItemMeta::default();
        meta.enchantments
            .push(EnchantmentInstance::new("minecraft:sharpness", 3));
        meta.damage = 42;
        frame.set_item_meta(&meta);
        // Champ non modélisé (`CustomModelData`) : doit survivre aussi.
        if let Some(Tag::Compound(outer)) = frame.item_raw.as_mut() {
            if let Some(Tag::Compound(tag)) =
                outer.iter_mut().find(|(k, _)| k == "tag").map(|(_, v)| v)
            {
                tag.push(("CustomModelData".to_string(), Tag::Int(1234)));
            }
        }
        let decoration = Decoration::Frame(frame.clone());
        let saved = SavedDecoration::from_decoration(&decoration);
        let saved_meta = saved.item_meta.as_ref().expect("tag conservé");
        assert_eq!(saved_meta.damage, 42);
        assert!(saved_meta
            .enchantments
            .iter()
            .any(|(id, level)| id.contains("sharpness") && *level == 3));
        assert!(saved_meta.nbt.is_some(), "compound complet encodé");

        // JSON : le champ est écrit et relu.
        let json = serde_json::to_string(&saved).unwrap();
        assert!(json.contains("item_meta"), "{json}");
        let reread: SavedDecoration = serde_json::from_str(&json).unwrap();
        assert_eq!(reread, saved);

        // Fichier natif réel (`entities.json`).
        let base = tmp_root("decoration_tag");
        let entities = SavedEntities {
            decorations: vec![saved.clone()],
            ..Default::default()
        };
        write_entities_to(&base, &entities);
        let from_disk = load_entities_from(&base);
        assert_eq!(from_disk.decorations, vec![saved.clone()]);
        let _ = std::fs::remove_dir_all(&base);

        // Reconstruction : `item_raw` et `ItemMeta` restaurés à l'identique.
        let Some(Decoration::Frame(back)) = saved.to_decoration() else {
            panic!("cadre attendu");
        };
        let back_meta = back.item_meta().expect("métadonnée restaurée");
        assert_eq!(back_meta.damage, 42);
        assert_eq!(back_meta.enchantments, meta.enchantments);
        assert_eq!(back, frame, "compound `Item` identique");

        // Ancien format (sans `item_meta`) : lisible, cadre intact.
        let old: SavedDecoration = serde_json::from_str(
            r#"{"kind":"item_frame","tile":[1,70,2],"direction":2,"rotation":0,
                "item_id":264,"item":true,"item_count":1,"variant":"","uuid":null}"#,
        )
        .unwrap();
        assert!(old.item_meta.is_none());
        let Some(Decoration::Frame(old_frame)) = old.to_decoration() else {
            panic!("ancien cadre relu");
        };
        assert_eq!(old_frame.item.id, 264);
        assert!(old_frame.item_raw.is_none());
    }

    /// `DragonFight` natif : état complet relu à l'identique, et absence du
    /// champ (ancien `entities.json`) sans erreur.
    #[test]
    fn dragon_fight_native_round_trip() {
        use crate::entity::boss::{
            DragonFight, DragonRespawnAnimation, FightSpike,
        };
        let spikes = (0..10)
            .map(|i| FightSpike::new(40 - i * 5, i * 6 - 20, 80 + i, 2 + i, i == 1))
            .collect();
        let mut fight = DragonFight::new(0x1234_5678, [0, 0, 0], [0, 61, 0], spikes);
        fight.set_dragon_killed();
        fight.dragon_killed = true;
        fight.dragon_uuid = Some([1, 2, 3, 4]);
        fight.needs_state_scanning = false;
        fight.crystals[0].alive = false;
        fight.update_crystal_count();
        fight.crystals[1].beam_target = Some([10, 90, -4]);
        fight.crystals[1].time = 321;
        fight.respawn_stage = Some(DragonRespawnAnimation::SummoningPillars);
        fight.respawn_time = 37;
        fight.respawn_crystals = vec![1, 2, 3, 4];
        fight.gateways.truncate(17);

        let saved = SavedDragonFight::from_fight(&fight);
        assert_eq!(saved.dragon_killed, fight.dragon_killed);
        assert_eq!(saved.previously_killed, fight.previously_killed);
        assert_eq!(saved.dragon_uuid, Some([1, 2, 3, 4]));
        assert_eq!(saved.gateways.len(), 17);
        assert_eq!(saved.respawn_stage.as_deref(), Some("SUMMONING_PILLARS"));
        assert_eq!(saved.crystals.len(), 10);
        assert!(!saved.crystals[0].alive);

        let back = saved.to_fight();
        assert_eq!(back, fight, "état pur du combat identique");

        // `entities.json` : sérialisation complète (nouveau champ).
        let entities = SavedEntities {
            dragon_fight: Some(saved.clone()),
            ..Default::default()
        };
        let json = serde_json::to_string(&entities).unwrap();
        assert!(json.contains("dragon_fight"), "{json}");
        let reread: SavedEntities = serde_json::from_str(&json).unwrap();
        assert_eq!(reread.dragon_fight, Some(saved.clone()));
        assert_eq!(reread.dragon_fight.unwrap().to_fight(), fight);

        // Fichier natif réel (`entities.json`) : même état après écriture.
        let base = tmp_root("dragon_fight_entities");
        write_entities_to(&base, &entities);
        let from_disk = load_entities_from(&base);
        assert_eq!(from_disk.dragon_fight, Some(saved));
        let _ = std::fs::remove_dir_all(&base);

        // Non-régression : ancien fichier sans `dragon_fight`.
        let old: SavedEntities = serde_json::from_str("{}").unwrap();
        assert!(old.dragon_fight.is_none());
    }

    /// `Data.DragonFight` d'un `level.dat` Java : champs Vanilla relus,
    /// cristaux/piliers reconstruits depuis la graine (lecture seule).
    #[test]
    fn java_dragon_fight_is_read_from_level_dat() {
        let dir = tmp_root("java_dragon_fight");
        std::fs::create_dir_all(&dir).unwrap();
        let dragon_fight = Tag::Compound(vec![
            ("DragonKilled".to_string(), Tag::Byte(1)),
            ("PreviouslyKilled".to_string(), Tag::Byte(1)),
            ("Dragon".to_string(), Tag::IntArray(vec![11, 22, 33, 44])),
            (
                "Gateways".to_string(),
                Tag::List {
                    elem_type: 3,
                    items: vec![Tag::Int(3), Tag::Int(7), Tag::Int(19)],
                },
            ),
            (
                "ExitPortalLocation".to_string(),
                Tag::IntArray(vec![0, 61, 0]),
            ),
        ]);
        let data = Tag::Compound(vec![
            ("LevelName".to_string(), Tag::String("java".to_string())),
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("DragonFight".to_string(), dragon_fight),
        ]);
        let root = nbt::Root::new(Tag::Compound(vec![("Data".to_string(), data)]));
        std::fs::write(dir.join("level.dat"), nbt::write_gzip(&root).unwrap()).unwrap();

        let saved = load_java_dragon_fight(&dir, 42).expect("DragonFight lu");
        assert!(saved.dragon_killed);
        assert!(saved.previously_killed);
        assert_eq!(saved.dragon_uuid, Some([11, 22, 33, 44]));
        assert_eq!(saved.gateways, vec![3, 7, 19]);
        assert_eq!(saved.exit_portal_location, Some([0, 61, 0]));
        assert_eq!(saved.crystals.len(), 10, "cristaux reconstruits");
        assert_eq!(saved.spikes.len(), 10);
        assert!(saved.crystals.iter().all(|crystal| crystal.alive));
        assert!(!saved.needs_state_scanning);

        // Monde sans compound : `None` (pas de combat inventé).
        let other = tmp_root("java_no_dragon_fight");
        write_fake_java(&other, "plain");
        assert!(load_java_dragon_fight(&other, 42).is_none());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// Monde Java avec des entités `minecraft:end_crystal` dans `DIM1/entities`
    /// : 9 cristaux importés quand un pilier a été détruit (pas 10 reconstruits),
    /// `Pos`/`BeamTarget`/`ShowBottom`/UUID relus ; sans entité cristal, repli
    /// sur les 10 piliers de la graine (compatibilité).
    #[test]
    fn java_dragon_fight_imports_end_crystal_entities() {
        let dir = tmp_root("java_dragon_crystals");
        std::fs::create_dir_all(&dir).unwrap();
        let dragon_fight = Tag::Compound(vec![
            ("DragonKilled".to_string(), Tag::Byte(0)),
            (
                "ExitPortalLocation".to_string(),
                Tag::IntArray(vec![0, 61, 0]),
            ),
        ]);
        let data = Tag::Compound(vec![
            ("LevelName".to_string(), Tag::String("java".to_string())),
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("DragonFight".to_string(), dragon_fight),
        ]);
        let root = nbt::Root::new(Tag::Compound(vec![("Data".to_string(), data)]));
        let level_bytes = nbt::write_gzip(&root).unwrap();
        std::fs::write(dir.join("level.dat"), &level_bytes).unwrap();

        let spikes = crate::world::gen::chunk_gen::end_spikes(42);
        let entities_dir = dir.join("DIM1").join("entities");
        std::fs::create_dir_all(&entities_dir).unwrap();
        let mut entities = Vec::new();
        for (index, spike) in spikes.iter().take(9).enumerate() {
            let engine_x = spike.center_x as f32 + 0.5;
            let engine_y = (spike.height + 1) as f32;
            let engine_z = spike.center_z as f32 + 0.5;
            let mut fields: Vec<(String, Tag)> = vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:end_crystal".to_string()),
                ),
                (
                    "UUID".to_string(),
                    Tag::IntArray(vec![100 + index as i32, 2, 3, 4]),
                ),
                (
                    "Pos".to_string(),
                    Tag::List {
                        elem_type: 6,
                        items: vec![
                            Tag::Double(engine_x as f64),
                            // `Pos` Java = y moteur − 64 (convention entités).
                            Tag::Double((engine_y - 64.0) as f64),
                            Tag::Double(engine_z as f64),
                        ],
                    },
                ),
                (
                    "ShowBottom".to_string(),
                    Tag::Byte(if index == 0 { 0 } else { 1 }),
                ),
            ];
            if index == 0 {
                // `BeamTarget` Java y=80 → moteur 144.
                fields.push((
                    "BeamTarget".to_string(),
                    Tag::Compound(vec![
                        ("X".to_string(), Tag::Int(3)),
                        ("Y".to_string(), Tag::Int(80)),
                        ("Z".to_string(), Tag::Int(-7)),
                    ]),
                ));
            }
            entities.push(Tag::Compound(fields));
        }
        // Entité d'un autre type : ignorée.
        entities.push(Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:zombie".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(vec![9, 9, 9, 9])),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![
                        Tag::Double(0.0),
                        Tag::Double(64.0),
                        Tag::Double(0.0),
                    ],
                },
            ),
        ]));
        mc_anvil::region::write_region(
            entities_dir.join("r.0.0.mca"),
            &[mc_anvil::region::ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 1,
                nbt: nbt::Root::new(Tag::Compound(vec![
                    ("DataVersion".to_string(), Tag::Int(3465)),
                    ("Position".to_string(), Tag::IntArray(vec![0, 0])),
                    (
                        "Entities".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: entities,
                        },
                    ),
                ])),
            }],
        )
        .unwrap();

        let saved = load_java_dragon_fight(&dir, 42).expect("DragonFight lu");
        assert_eq!(
            saved.crystals.len(),
            9,
            "9 cristaux importés (un pilier détruit), pas 10 reconstruits"
        );
        assert!(saved.crystals.iter().all(|crystal| crystal.alive));
        assert!(
            saved.crystals.iter().all(|crystal| crystal.uuid.is_some()),
            "UUID relu"
        );
        let first = &saved.crystals[0];
        assert_eq!(first.beam_target, Some([3, 144, -7]), "BeamTarget relu");
        assert!(!first.show_bottom, "ShowBottom relu");
        assert_eq!(first.uuid, Some([100, 2, 3, 4]));
        assert!((first.position.x - (spikes[0].center_x as f32 + 0.5)).abs() < 1e-3);
        assert!((first.position.y - (spikes[0].height + 1) as f32).abs() < 1e-3);
        assert!((first.position.z - (spikes[0].center_z as f32 + 0.5)).abs() < 1e-3);
        assert!(saved.crystals[1].beam_target.is_none());
        assert!(saved.crystals[1].show_bottom);
        assert_eq!(saved.crystals[1].uuid, Some([101, 2, 3, 4]));
        assert_eq!(saved.spikes.len(), 10, "piliers de la graine toujours présents");

        // Repli : seule une entité non-cristal est présente → 10 piliers.
        let fallback = tmp_root("java_dragon_crystals_fallback");
        std::fs::create_dir_all(&fallback).unwrap();
        std::fs::write(fallback.join("level.dat"), &level_bytes).unwrap();
        let fb_entities = fallback.join("DIM1").join("entities");
        std::fs::create_dir_all(&fb_entities).unwrap();
        mc_anvil::region::write_region(
            fb_entities.join("r.0.0.mca"),
            &[mc_anvil::region::ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 1,
                nbt: nbt::Root::new(Tag::Compound(vec![
                    ("DataVersion".to_string(), Tag::Int(3465)),
                    (
                        "Entities".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![
                                (
                                    "id".to_string(),
                                    Tag::String("minecraft:zombie".to_string()),
                                ),
                                (
                                    "Pos".to_string(),
                                    Tag::List {
                                        elem_type: 6,
                                        items: vec![
                                            Tag::Double(0.0),
                                            Tag::Double(64.0),
                                            Tag::Double(0.0),
                                        ],
                                    },
                                ),
                            ])],
                        },
                    ),
                ])),
            }],
        )
        .unwrap();
        let fallback_saved =
            load_java_dragon_fight(&fallback, 42).expect("DragonFight repli");
        assert_eq!(fallback_saved.crystals.len(), 10, "repli sur les piliers");
        assert!(fallback_saved.crystals.iter().all(|crystal| {
            crystal.alive
                && crystal.uuid.is_none()
                && crystal.beam_target.is_none()
                && crystal.show_bottom
        }));

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fallback);
    }

    #[test]
    fn armor_stand_sauvegarde_native() {
        use crate::entity::armor_stand::{ArmorStand, EquipSlot, PosePart, Rotations};
        let mut stand = ArmorStand::new(cgmath::Vector3::new(1.5, 70.0, 2.5), 180.0, Some([9, 8, 7, 6]));
        stand.small = true;
        stand.show_arms = true;
        stand.disabled_slots = 1 << 9;
        stand.custom_name = Some("Sentinelle".to_string());
        stand.set_pose(PosePart::Head, Rotations::new(1.0, 2.0, 3.0));
        stand.set_item(
            EquipSlot::Head,
            crate::inventory::ItemStack::new_item(42, 1),
        );
        let saved = SavedArmorStand::from_armor_stand(&stand);
        let back = saved.to_armor_stand();
        assert_eq!(back, stand);
    }
    /// Mob natif : laisse, effets actifs, absorption, timers de combat/feu,
    /// `goal_nbt` (creeper/anger), équipement (pile + `ItemMeta` + compound
    /// brut + chances de drop) et butin de mort survivent au JSON.
    #[test]
    fn saved_mob_persistance_etendue() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::effect::ActiveEffect;
        use crate::entity::leash::LeashHolder;
        use crate::entity::mob::{EquippedItem, Mob};
        use crate::entity::registry::MobKind;
        let mut rng = 0x1234_5678u32;
        let mut mob = Mob::new(
            MobKind::Creeper,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        mob.absorption = 4.5;
        mob.hurt_time = 7;
        mob.death_time = 3;
        mob.death_loot_dropped = true;
        mob.fire_ticks = 40;
        mob.ticks_frozen = 73;
        mob.air_supply = 222;
        mob.fall_distance = 6.5;
        mob.leash = Some(LeashHolder::Knot { x: 5, y: 70, z: -2 });
        mob.effects.add(ActiveEffect {
            id: "minecraft:weakness".into(),
            amplifier: 1,
            duration: 200,
            ambient: true,
            show_particles: true,
            show_icon: false,
        });
        mob.ai.anger_ticks = 123;
        mob.ai.swell = 12;
        mob.ai.swell_dir = 1;
        // Creeper allumé (`ignited`) : la lecture de `Fuse` rétablit
        // `swell_dir = 1` (sinon `-1`, Creeper.java l.128-132).
        mob.creeper_ignited = true;
        mob.powered = true;
        mob.explosion_radius = 5.0;

        let sword = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("diamond_sword").unwrap(),
            1,
        );
        let stack = crate::inventory::ItemStack {
            damage: 7,
            ..sword
        };
        let mut meta = crate::minecraft_data::ItemMeta::new();
        meta.custom_name = Some("Lame".into());
        meta.damage = 7;
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("CustomUnknown".to_string(), Tag::Int(4))]),
            ),
        ]);
        mob.equipment.main_hand = EquippedItem {
            stack,
            meta: Some(meta),
            raw: Some(raw.clone()),
            drop_chance: 1.0,
        };
        mob.equipment.armor_drop_chances = [1.0, 0.5, 0.3, 0.2];
        mob.equipment.hand_drop_chances = [1.0, 0.25];

        let saved = SavedMob::from_mob(&mob);
        assert_eq!(saved.leash.as_ref().and_then(|l| l.pos), Some([5, 70, -2]));
        assert_eq!(saved.uid, Some(mob.uid), "uid moteur persisté");
        assert!(saved.active_effects_nbt.is_some());
        assert!(saved.goal_nbt.is_some());
        assert_eq!(saved.equipment.len(), 6);
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMob = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, saved, "JSON mobile identique");

        let back = parsed.to_mob(&mut rng).unwrap();
        assert_eq!(back.absorption, 4.5);
        assert_eq!(back.hurt_time, 7);
        assert_eq!(back.death_time, 3);
        assert!(back.death_loot_dropped);
        assert_eq!(back.fire_ticks, 40);
        assert_eq!(back.ticks_frozen, 73, "TicksFrozen persistant");
        assert_eq!(back.air_supply, 222, "Air persistant");
        assert_eq!(back.fall_distance, 6.5, "FallDistance persistant");
        assert_eq!(back.leash, Some(LeashHolder::Knot { x: 5, y: 70, z: -2 }));
        let weakness = back.effects.get("minecraft:weakness").expect("effet relu");
        assert_eq!(weakness.amplifier, 1);
        assert_eq!(weakness.duration, 200);
        assert!(weakness.ambient);
        assert_eq!(back.ai.anger_ticks, 123);
        assert_eq!(back.ai.swell, 12);
        assert!(back.creeper_ignited);
        assert_eq!(back.ai.swell_dir, 1);
        assert!(back.powered);
        assert!((back.explosion_radius - 5.0).abs() < 1e-4);
        let hand = &back.equipment.main_hand;
        assert_eq!(hand.stack.id, saved.equipment[4].id);
        assert_eq!(hand.stack.damage, 7);
        assert_eq!(
            hand.meta.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Lame")
        );
        assert_eq!(hand.raw.as_ref(), Some(&raw));
        assert_eq!(hand.drop_chance, 1.0);
        assert_eq!(back.equipment.armor_drop_chances, [1.0, 0.5, 0.3, 0.2]);
        assert_eq!(back.equipment.hand_drop_chances, [1.0, 0.25]);

        // Laisse joueur (UUID) : même persistance.
        let mut player_leash = saved.clone();
        player_leash.leash = Some(SavedLeash {
            uuid: Some([1, 2, 3, 4]),
            mob_uid: None,
            pos: None,
        });
        let back = player_leash.to_mob(&mut rng).unwrap();
        assert_eq!(
            back.leash,
            Some(LeashHolder::Player {
                uuid: Some([1, 2, 3, 4])
            })
        );
        assert_eq!(back.uid, mob.uid, "uid restauré à l'identique");

        // Laisse vers un mob support (lama marchand → marchand errant).
        let mut mob_leash = saved.clone();
        mob_leash.leash = Some(SavedLeash {
            uuid: Some([9, 8, 7, 6]),
            mob_uid: Some(4242),
            pos: None,
        });
        let back = mob_leash.to_mob(&mut rng).unwrap();
        assert_eq!(
            back.leash,
            Some(LeashHolder::Mob {
                uid: 4242,
                uuid: Some([9, 8, 7, 6])
            })
        );
    }

    /// Armor stand natif : `ItemMeta` et compound brut d'équipement
    /// préservés par slot (`armor`/`hands`).
    #[test]
    fn armor_stand_meta_et_raw_roundtrip() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::armor_stand::{ArmorStand, EquipSlot};
        use crate::entity::mob::EquippedItem;
        let mut stand =
            ArmorStand::new(cgmath::Vector3::new(1.5, 70.0, 2.5), 180.0, Some([9, 8, 7, 6]));
        let helmet = crate::inventory::ItemStack {
            id: crate::minecraft_data::item_id_u16("iron_helmet").unwrap(),
            count: 1,
            item: true,
            damage: 4,
            ..Default::default()
        };
        let mut meta = crate::minecraft_data::ItemMeta::new();
        meta.custom_name = Some("Casque".into());
        meta.damage = 4;
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:iron_helmet".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("UnknownKeep".to_string(), Tag::Int(8))]),
            ),
        ]);
        stand.equipment.head = EquippedItem {
            stack: helmet,
            meta: Some(meta),
            raw: Some(raw.clone()),
            drop_chance: 0.085,
        };
        stand.equipment.from_java = true;
        let saved = SavedArmorStand::from_armor_stand(&stand);
        assert_eq!(saved.armor_meta.len(), 4);
        assert_eq!(saved.armor_raw.len(), 4);
        assert!(saved.armor_meta[3].is_some());
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedArmorStand = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, saved);
        let back = parsed.to_armor_stand();
        let head = &back.equipment.head;
        assert_eq!(head.stack.damage, 4);
        assert_eq!(
            head.meta.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some("Casque")
        );
        assert_eq!(head.raw.as_ref(), Some(&raw));
        assert_eq!(back, stand);
        let _ = EquipSlot::Head;
    }

    /// `SavedVehicleStack` : `meta`/`raw` optionnels (sérialisés seulement si
    /// présents), ancien JSON sans ces clés lisible, `Damage` préservé.
    #[test]
    fn saved_vehicle_stack_meta_raw_et_compat() {
        use crate::minecraft_data::ItemMeta;
        let mut meta = ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        meta.custom_name = Some("Lame".into());
        meta.damage = 9;
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:iron_sword".into())),
            ("Count".to_string(), Tag::Byte(2)),
            (
                "tag".to_string(),
                Tag::Compound(vec![(
                    "ModData".to_string(),
                    Tag::String("keep".into()),
                )]),
            ),
        ]);
        let stack = crate::inventory::ItemStack {
            id: 1,
            count: 2,
            item: true,
            damage: 9,
        };
        let saved = SavedVehicleStack::from_stack_with_meta(stack, Some(&meta), Some(&raw));
        assert_eq!(saved.damage, 9);
        let json = serde_json::to_string(&saved).unwrap();
        assert!(json.contains("\"meta\""), "{json}");
        assert!(json.contains("\"raw\""), "{json}");
        let back: SavedVehicleStack = serde_json::from_str(&json).unwrap();
        assert_eq!(back, saved);
        let restored_meta = back.to_meta().expect("ItemMeta relue");
        assert_eq!(restored_meta.level("sharpness"), 5);
        assert_eq!(restored_meta.custom_name.as_deref(), Some("Lame"));
        assert_eq!(restored_meta.damage, 9);
        assert_eq!(back.raw_tag(), Some(raw));
        assert_eq!(back.clone().to_stack().damage, 9);

        // Sans métadonnées : champs omis du JSON, ancien format compatible.
        let plain = SavedVehicleStack::from_stack(stack);
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("\"meta\""), "{json}");
        assert!(!json.contains("\"raw\""), "{json}");
        let old: SavedVehicleStack =
            serde_json::from_str(r#"{"id":1,"count":3,"item":false,"damage":7}"#).unwrap();
        assert!(old.meta.is_none());
        assert!(old.raw.is_none());
        assert_eq!(old.count, 3);
        assert_eq!(old.to_stack().damage, 7);
    }

    /// Bateau-coffre natif : `SavedVehicleStack.meta`/`raw` sont alimentés
    /// depuis le runtime (`Boat::inventory_meta`/`inventory_raw`) et restaurés
    /// (enchantements, nom, durabilité, champs inconnus).
    #[test]
    fn saved_boat_meta_raw_roundtrip() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::minecraft_data::ItemMeta;
        use crate::world::vehicle::{Boat, BoatKind};
        let mut boat = Boat::with_chest(BoatKind::Spruce, cgmath::Vector3::new(1.0, 64.0, 2.0));
        boat.inventory[0] = crate::inventory::ItemStack {
            id: crate::minecraft_data::item_id_u16("diamond_sword").unwrap(),
            count: 1,
            item: true,
            damage: 6,
        };
        let mut meta = ItemMeta::new();
        meta.custom_name = Some("Lame".into());
        meta.damage = 6;
        assert!(meta.add("sharpness", 4));
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:diamond_sword".into())),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![
                    ("ModData".to_string(), Tag::String("gardé".into())),
                    (
                        "Enchantments".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![
                                ("id".to_string(), Tag::String("minecraft:sharpness".into())),
                                ("lvl".to_string(), Tag::Short(4)),
                            ])],
                        },
                    ),
                    ("Damage".to_string(), Tag::Int(6)),
                ]),
            ),
        ]);
        boat.inventory_meta[0] = Some(meta.clone());
        boat.inventory_raw[0] = Some(raw.clone());

        let saved = SavedBoat::from_boat(&boat);
        assert_eq!(saved.inventory[0].damage, 6);
        let saved_meta = saved.inventory[0].meta.as_ref().expect("meta persistée");
        assert_eq!(saved_meta.damage, 6);
        assert_eq!(saved_meta.custom_name.as_deref(), Some("Lame"));
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedBoat = serde_json::from_str(&json).unwrap();
        let back = parsed.to_boat().expect("bateau relu");
        assert_eq!(back.inventory[0].damage, 6);
        let back_meta = back.inventory_meta[0].as_ref().expect("ItemMeta restaurée");
        assert_eq!(back_meta.level("sharpness"), 4);
        assert_eq!(back_meta.custom_name.as_deref(), Some("Lame"));
        assert_eq!(back.inventory_raw[0], Some(raw));
    }

    /// Wagonnet-fourneau natif : `PushX`/`PushZ`/`Fuel` et métadonnées par
    /// slot persistent ; ancien JSON sans ces champs relu avec défauts.
    #[test]
    fn saved_minecart_furnace_et_meta_roundtrip() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::minecraft_data::ItemMeta;
        use crate::world::vehicle::{Minecart, MinecartKind};
        let mut cart = Minecart::new(
            MinecartKind::Furnace,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
        );
        cart.push_x = 0.75;
        cart.push_z = -0.25;
        cart.fuel = 12;
        cart.inventory[0] = crate::inventory::ItemStack {
            id: crate::minecraft_data::item_id_u16("diamond_pickaxe").unwrap(),
            count: 1,
            item: true,
            damage: 3,
        };
        let mut meta = ItemMeta::new();
        meta.custom_name = Some("Pioche".into());
        meta.damage = 3;
        assert!(meta.add("efficiency", 2));
        let raw = Tag::Compound(vec![
            (
                "tag".to_string(),
                Tag::Compound(vec![("CustomModelData".to_string(), Tag::Int(4))]),
            ),
        ]);
        cart.inventory_meta[0] = Some(meta.clone());
        cart.inventory_raw[0] = Some(raw.clone());
        let saved = SavedMinecart::from_minecart(&cart);
        assert_eq!(saved.push_x, 0.75);
        assert_eq!(saved.push_z, -0.25);
        assert_eq!(saved.fuel, 12);
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMinecart = serde_json::from_str(&json).unwrap();
        let back = parsed.to_minecart().expect("wagonnet relu");
        assert_eq!(back.push_x, 0.75);
        assert_eq!(back.push_z, -0.25);
        assert_eq!(back.fuel, 12);
        assert_eq!(back.inventory[0].damage, 3);
        assert_eq!(
            back.inventory_meta[0]
                .as_ref()
                .map(|m| m.level("efficiency")),
            Some(2)
        );
        assert_eq!(back.inventory_raw[0], Some(raw));

        // Ancien JSON : champs absents → défauts Vanilla.
        let old: SavedMinecart = serde_json::from_str(
            r#"{"kind":"furnace_minecart","position":{"x":0.0,"y":64.0,"z":0.0}}"#,
        )
        .unwrap();
        assert_eq!(old.push_x, 0.0);
        assert_eq!(old.push_z, 0.0);
        assert_eq!(old.fuel, 0);
        let old_back = old.to_minecart().unwrap();
        assert_eq!(old_back.push_x, 0.0);
        assert_eq!(old_back.fuel, 0);
    }

    /// Barres de boss personnalisées : JSON `level.json` rétrocompatible et
    /// restructuration avec remappage de l'UUID Java du joueur local.
    #[test]
    fn saved_bossbars_json_et_remap_uuid_local() {
        use crate::world::bossbar::CustomBossBar;
        use crate::world::bossbar::parse_uuid_string;
        let mut bar = CustomBossBar::new("demo:bar", "Monstre");
        bar.set_value(3);
        bar.set_max(10);
        bar.set_darken_screen(true);
        bar.add_player("Player");
        let saved = SavedBossBar::from_custom(&bar);
        let mut save = WorldSave::default();
        save.custom_bossbars = vec![saved.clone()];
        let json = serde_json::to_string(&save).unwrap();
        let parsed: WorldSave = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.custom_bossbars, vec![saved.clone()]);
        // Ancien JSON sans champ : liste vide.
        let old: WorldSave =
            serde_json::from_str(r#"{"name":"Old","seed":1,"game_mode":0}"#).unwrap();
        assert!(old.custom_bossbars.is_empty());

        let local_uuid = [1, 2, 3, 4];
        let uuid_text = crate::world::bossbar::uuid_to_string(local_uuid);
        let mut java_saved = saved.clone();
        java_saved.players = vec![uuid_text.clone(), "00000000-0000-0000-0000-000000000000".into()];
        let back = java_saved.to_custom(Some(local_uuid), "Player");
        assert!(back.players.contains("Player"), "UUID local remappé");
        assert_eq!(back.players.len(), 1, "UUID distant ignoré");
        assert_eq!(back.value, 3);
        assert_eq!(back.max, 10);
        assert!(back.darken_screen);
        // UUID non local : aucun destinataire.
        let other = java_saved.to_custom(Some([9, 9, 9, 9]), "Player");
        assert!(other.players.is_empty());
        // Noms natifs conservés.
        let native = saved.to_custom(None, "Player");
        assert!(native.players.contains("Player"));
        let _ = parse_uuid_string(&uuid_text);
    }

    /// Wagonnet natif : `CustomName` persisté.
    #[test]
    fn saved_minecart_custom_name_roundtrip() {
        let mut cart = crate::world::vehicle::Minecart::new(
            crate::world::vehicle::MinecartKind::Rideable,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
        );
        cart.custom_name = Some("Express".into());
        let saved = SavedMinecart::from_minecart(&cart);
        assert_eq!(saved.custom_name.as_deref(), Some("Express"));
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMinecart = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, saved);
        let back = parsed.to_minecart().unwrap();
        assert_eq!(back.custom_name.as_deref(), Some("Express"));
    }

    /// Wagonnets générateur et bloc de commande : `BaseSpawner` et
    /// `BaseCommandBlock` persistent en JSON natif (rétrocompatible : ancien
    /// JSON sans ces champs relu avec les défauts Vanilla).
    #[test]
    fn saved_minecart_spawner_et_command_block_roundtrip() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::registry::MobKind;
        use crate::world::vehicle::{Minecart, MinecartKind};
        let mut spawner = Minecart::new(
            MinecartKind::Spawner,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
        );
        {
            let st = spawner.spawner.as_mut().unwrap();
            st.entity = Some(MobKind::Zombie);
            st.spawn_delay = 321;
            st.spawn_count = 3;
            st.max_nearby_entities = 9;
            st.set_potentials(vec![
                crate::world::block_entity::spawner::SpawnPotential {
                    entity: Some(MobKind::Skeleton),
                    weight: 2,
                },
                crate::world::block_entity::spawner::SpawnPotential {
                    entity: None,
                    weight: 1,
                },
            ]);
        }
        let saved = SavedMinecart::from_minecart(&spawner);
        assert!(!saved.spawner.is_empty());
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMinecart = serde_json::from_str(&json).unwrap();
        let back = parsed.to_minecart().unwrap();
        let st = back.spawner.as_ref().unwrap();
        assert_eq!(st.entity, Some(MobKind::Zombie));
        assert_eq!(st.spawn_delay, 321);
        assert_eq!(st.spawn_count, 3);
        assert_eq!(st.max_nearby_entities, 9);
        assert_eq!(st.potentials.len(), 2);
        assert_eq!(st.potentials[0].entity, Some(MobKind::Skeleton));
        assert_eq!(st.potentials[0].weight, 2);
        assert_eq!(st.potentials[1].entity, None);

        // Ancien JSON sans état de générateur : générateur inerte par défaut.
        let old: SavedMinecart = serde_json::from_str(
            r#"{"kind":"spawner_minecart","position":{"x":0.0,"y":64.0,"z":0.0}}"#,
        )
        .unwrap();
        let old_back = old.to_minecart().unwrap();
        assert!(old_back.spawner.as_ref().unwrap().entity.is_none());

        let mut cmd = Minecart::new(
            MinecartKind::CommandBlock,
            cgmath::Vector3::new(3.0, 64.0, 4.0),
        );
        {
            let data = cmd.command_block.as_mut().unwrap();
            data.command = "say persiste".into();
            data.success_count = 2;
            data.last_output = Some("ok".into());
            data.custom_name = Some("W".into());
            data.track_output = false;
            data.update_last_execution = true;
            data.last_execution = 777;
        }
        let saved_cmd = SavedMinecart::from_minecart(&cmd);
        let json = serde_json::to_string(&saved_cmd).unwrap();
        let parsed_cmd: SavedMinecart = serde_json::from_str(&json).unwrap();
        let back_cmd = parsed_cmd.to_minecart().unwrap();
        let data = back_cmd.command_block.as_ref().unwrap();
        assert_eq!(data.command, "say persiste");
        assert_eq!(data.success_count, 2);
        assert_eq!(data.last_output.as_deref(), Some("ok"));
        assert_eq!(data.custom_name.as_deref(), Some("W"));
        assert!(!data.track_output);
        assert_eq!(data.last_execution, 777);
        assert_ne!(back_cmd.command_block_id, 0);
    }

    /// Villageois natif : `Gossips`, `Offers` complets (usages et tags
    /// d'item), compteurs de restock et inventaire survivent au JSON.
    #[test]
    fn saved_villager_gossips_offers_et_inventaire() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::villager::VillagerState;
        use crate::minecraft_data::Profession;
        let mut state = VillagerState::new(Profession::Librarian, 42);
        state.gossips.update(&Tag::List {
            elem_type: 10,
            items: vec![Tag::Compound(vec![
                ("Target".to_string(), Tag::IntArray(vec![1, 2, 3, 4])),
                ("Type".to_string(), Tag::String("major_positive".into())),
                ("Value".to_string(), Tag::Int(23)),
            ])],
        });
        state.last_gossip_decay_time = 111;
        state.last_gossip_time = 222;
        state.game_time = 333;
        state.last_restock_game_time = 444;
        state.number_of_restocks_today = 2;
        state.last_restock_check_day_time = 555;
        state.update_merchant_timer = 17;
        state.increase_profession_level_on_update = true;
        state.food_level = 7;
        if !state.uses.is_empty() {
            state.uses[0] = 3;
        }
        state.inventory[2] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("emerald").unwrap(),
            5,
        );
        let saved = SavedVillager::from_state(&state);
        assert!(saved.gossips_nbt.is_some());
        assert!(saved.offers_nbt.is_some());
        assert_eq!(saved.inventory.len(), state.inventory.len());
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedVillager = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, saved);
        let back = parsed.to_state().expect("villageois relu");
        assert_eq!(back.gossips.store(), state.gossips.store());
        assert_eq!(back.offers, state.offers);
        assert_eq!(back.uses, state.uses);
        assert_eq!(back.inventory, state.inventory);
        assert_eq!(back.last_gossip_decay_time, 111);
        assert_eq!(back.last_gossip_time, 222);
        assert_eq!(back.game_time, 333);
        assert_eq!(back.last_restock_game_time, 444);
        assert_eq!(back.number_of_restocks_today, 2);
        assert_eq!(back.last_restock_check_day_time, 555);
        assert_eq!(back.update_merchant_timer, 17);
        assert!(back.increase_profession_level_on_update);
        assert_eq!(back.food_level, 7);
    }

    /// `player.json` : aller-retour complet (position, rotation, dimension,
    /// santé/faim/XP, effets NBT avec `hiddenEffect`, inventaire + ItemMeta +
    /// curseur), défauts Vanilla sur `{}` et préservation d'une clé inconnue.
    #[test]
    fn saved_player_roundtrip_defaults_and_unknown_keys() {
        use crate::entity::effect::{ActiveEffect, ActiveEffects};
        use crate::inventory::ItemStack;
        use crate::minecraft_data::ItemMeta;

        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sword_id = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let mut meta = ItemMeta::new();
        meta.add("sharpness", 3);
        meta.custom_name = Some("Lame".into());
        meta.damage = 7;
        meta.unbreakable = true;
        let sword = ItemStack {
            id: sword_id,
            count: 1,
            item: true,
            damage: 7,
        };
        let saved_sword =
            SavedVehicleStack::from_stack_with_meta(sword, Some(&meta), None);

        let mut effects = ActiveEffects::default();
        effects.add(ActiveEffect {
            id: "minecraft:speed".into(),
            amplifier: 0,
            duration: 100,
            ambient: true,
            show_particles: false,
            show_icon: false,
        });
        effects.add(ActiveEffect {
            id: "minecraft:speed".into(),
            amplifier: 1,
            duration: 50,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        let effects_tag = effects.to_nbt();
        let effects_hex = crate::minecraft_data::tag_to_hex(&effects_tag);
        let effects_back = ActiveEffects::from_nbt(
            &crate::minecraft_data::hex_to_tag(&effects_hex).expect("NBT effets"),
        );
        assert_eq!(effects_back, effects);
        assert_eq!(effects_back.hidden_count("minecraft:speed"), 1);

        let mut slots: Vec<Option<SavedVehicleStack>> = vec![None; 41];
        slots[15] = Some(saved_sword.clone());
        let save = PlayerSave {
            format: PLAYER_SAVE_FORMAT,
            dimension: Some("minecraft:the_nether".into()),
            position: Some(SavedVec3::new(3.25, 80.5, -12.75)),
            yaw: 123.5,
            pitch: -21.25,
            health: SavedPlayerHealth {
                health: 13.5,
                absorption: 4.5,
                invulnerable: 7,
                absorption_effect_amplifier: Some(1),
                fire_ticks: 33,
                shield_cooldown: 12,
                item_cooldowns: vec![(10, 15)],
                breath_air: 120,
                breath_ticks_frozen: 9,
                breath_tick_count: 1234,
                use_item: Some(SavedItemUse {
                    item_id: 10,
                    is_item: true,
                    remaining: 17,
                    duration: 32,
                }),
                effect_timers: SavedEffectTimers {
                    poison: 5,
                    wither: 6,
                    regeneration: 7,
                },
            },
            food: SavedFood {
                food_level: 12,
                saturation: 3.5,
                exhaustion: 2.25,
                tick_timer: 17,
                last_food_level: 13,
            },
            experience: SavedExperience {
                level: 17,
                progress: 0.25,
                total: 420,
                xp_seed: Some(987_654),
            },
            attributes_nbt: None,
            shoulder_left: Some(crate::entity::shoulder::SavedShoulderParrot {
                variant: "gray".into(),
                silent: false,
                custom_name: Some("Poli".into()),
            }),
            shoulder_right: None,
            warden_spawn_tracker: crate::world::block_entity::sculk_shrieker::WardenSpawnTracker::new(
                120, 3, 77,
            ),
            last_death_location: None,
            effects_nbt: Some(effects_hex),
            inventory: SavedInventory {
                slots,
                selected_slot: 2,
                cursor: Some(saved_sword),
            },
        };
        let json = serde_json::to_string(&save).unwrap();
        let back: PlayerSave = serde_json::from_str(&json).unwrap();
        assert_eq!(back, save);
        let meta_back = back.inventory.slots[15]
            .clone()
            .unwrap()
            .to_meta()
            .expect("ItemMeta relue");
        assert_eq!(meta_back, meta, "ItemMeta complet préservé");
        assert_eq!(
            back.inventory.slots[15].clone().unwrap().to_stack().damage,
            7
        );

        // Ancien/absent : `{}` retombe sur les défauts Vanilla.
        let empty: PlayerSave = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.format, PLAYER_SAVE_FORMAT);
        assert!(empty.dimension.is_none() && empty.position.is_none());
        assert_eq!(empty.health.health, crate::entity::health::PLAYER_MAX_HEALTH);
        assert_eq!(empty.health.breath_air, crate::entity::breath::MAX_AIR_SUPPLY);
        assert_eq!(empty.food.food_level, crate::entity::hunger::MAX_FOOD);
        assert_eq!(empty.food.saturation, crate::entity::hunger::START_SATURATION);
        assert_eq!(empty.experience, SavedExperience::default());
        assert_eq!(
            empty.warden_spawn_tracker,
            crate::world::block_entity::sculk_shrieker::WardenSpawnTracker::default()
        );
        assert!(empty.inventory.slots.is_empty());
        assert!(empty.effects_nbt.is_none());

        // Fichier disque + clé inconnue d'une version future conservée.
        let root = tmp_root("player_json");
        write_player_save(&root, &save).unwrap();
        assert_eq!(load_player_save(&root), Some(save.clone()));
        let path = player_save_path(&root);
        let mut raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        raw.as_object_mut().unwrap().insert(
            "future_player_field".into(),
            serde_json::Value::String("keep".into()),
        );
        std::fs::write(&path, serde_json::to_string_pretty(&raw).unwrap()).unwrap();
        write_player_save(&root, &save).unwrap();
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            after.get("future_player_field").and_then(|v| v.as_str()),
            Some("keep")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `player.json` : `last_death_location` (`GlobalPos`) sérialisé et relu,
    /// défaut `None` sur un ancien fichier sans le champ.
    #[test]
    fn player_save_derniere_mort_aller_retour() {
        let mut save = PlayerSave::default();
        assert!(save.last_death_location.is_none());
        save.last_death_location = Some(SavedGlobalPos {
            dimension: "minecraft:the_nether".into(),
            x: 12,
            y: 59,
            z: -34,
        });
        let json = serde_json::to_string(&save).unwrap();
        let back: PlayerSave = serde_json::from_str(&json).unwrap();
        assert_eq!(back.last_death_location, save.last_death_location);
        let legacy: PlayerSave = serde_json::from_str("{}").unwrap();
        assert!(legacy.last_death_location.is_none());
    }

    /// `progress.json` : stats/advancements/livre, défauts sur `{}`, clés
    /// inconnues préservées (y compris par advancement identifié par `id`), et
    /// ancien `level.json` sans sidecar toujours lisible.
    #[test]
    fn saved_progress_roundtrip_and_legacy_level_json() {
        let mut stats = SavedStatistics {
            play_ticks: 4321,
            deaths: 2,
            jumps: 9,
            mob_kills_by_kind: BTreeMap::from([("minecraft:zombie".to_string(), 4)]),
            ..SavedStatistics::default()
        };
        stats.picked_items.insert(1, 7);
        stats.crafted_items_pure.insert(42, 3);
        let mut criteria = BTreeMap::new();
        criteria.insert(
            "crafting_table".to_string(),
            "2026-01-02 03:04:05 +0000".to_string(),
        );
        let progress = ProgressSave {
            format: PLAYER_SAVE_FORMAT,
            advancements: vec![
                SavedAdvancement {
                    id: "minecraft:story/root".into(),
                    done: true,
                    criteria,
                },
                SavedAdvancement {
                    id: "minecraft:adventure/root".into(),
                    done: false,
                    criteria: BTreeMap::new(),
                },
            ],
            statistics: Some(stats),
            recipe_book: Some(SavedRecipeBook {
                known: vec![SavedRecipeRef {
                    kind: "shaped".into(),
                    index: 3,
                    source: Some("stick.json".into()),
                }],
                open: vec![true, false, false, false, false, false],
                tab: vec!["crafting_search".into()],
                page: vec![1, 0, 0, 0, 0, 0],
                filter: vec![true, false, false, false, false, false],
                search: "stick".into(),
                search_focused: true,
                seeded: true,
            }),
        };
        let json = serde_json::to_string(&progress).unwrap();
        let back: ProgressSave = serde_json::from_str(&json).unwrap();
        assert_eq!(back, progress);

        let empty: ProgressSave = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.format, PLAYER_SAVE_FORMAT);
        assert!(empty.advancements.is_empty());
        assert!(empty.statistics.is_none() && empty.recipe_book.is_none());

        let root = tmp_root("progress_json");
        write_progress_save(&root, &progress).unwrap();
        assert_eq!(load_progress_save(&root), Some(progress.clone()));
        let path = progress_save_path(&root);
        let mut raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        raw.as_object_mut().unwrap().insert(
            "future_progress_field".into(),
            serde_json::Value::from(99),
        );
        raw["advancements"][0]
            .as_object_mut()
            .unwrap()
            .insert("future_adv".into(), serde_json::Value::Bool(true));
        std::fs::write(&path, serde_json::to_string_pretty(&raw).unwrap()).unwrap();
        write_progress_save(&root, &progress).unwrap();
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            after.get("future_progress_field").and_then(|v| v.as_i64()),
            Some(99)
        );
        assert_eq!(
            after["advancements"][0]
                .get("future_adv")
                .and_then(|v| v.as_bool()),
            Some(true)
        );
        let _ = std::fs::remove_dir_all(&root);

        // Ancien `level.json` minimal toujours lisible, sans sidecar.
        let legacy: WorldSave =
            serde_json::from_str(r#"{"name":"Legacy","seed":7,"game_mode":0}"#).unwrap();
        assert_eq!(legacy.name, "Legacy");
        assert_eq!(legacy.difficulty, 2);
        assert_eq!(legacy.data_packs, vec!["vanilla".to_string()]);
        let legacy_root = tmp_root("legacy_no_sidecar");
        assert!(load_player_save(&legacy_root).is_none());
        assert!(load_progress_save(&legacy_root).is_none());
        let _ = std::fs::remove_dir_all(&legacy_root);
    }


    /// Lama : `Strength` et stockage `3 × force` conservés au rechargement
    /// natif (slots au-delà de la force recalculée ignorés).
    #[test]
    fn llama_strength_et_stockage_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 17u32;
        let mut llama = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Llama,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        llama.set_llama_strength(4);
        llama.horse_chest = true;
        let stone = crate::minecraft_data::id_by_name("stone").unwrap() as u16;
        llama.horse_storage[0] = crate::inventory::ItemStack::new(stone, 12);
        llama.horse_storage[11] = crate::inventory::ItemStack::new(stone, 5);
        let saved = SavedMob::from_mob(&llama);
        assert_eq!(saved.llama_strength, Some(4));
        assert_eq!(saved.horse_storage.len(), 12);
        let back = saved.to_mob(&mut rng).expect("lama relu");
        assert_eq!(back.kind, crate::entity::registry::MobKind::Llama);
        assert_eq!(back.llama_strength(), 4);
        assert_eq!(back.horse_storage.len(), 12);
        assert_eq!(back.horse_storage[0].count, 12);
        assert_eq!(back.horse_storage[11].count, 5);
    }

    /// Chameau : selle, attributs fixes et `LastPoseTick` conservés au
    /// rechargement natif.
    #[test]
    fn camel_selle_attributs_et_pose_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 29u32;
        let mut camel = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Camel,
            cgmath::Vector3::new(2.0, 64.0, 3.0),
            &mut rng,
        );
        camel.horse_saddled = true;
        camel.camel.as_mut().unwrap().last_pose_change_tick = -77;
        let saved = SavedMob::from_mob(&camel);
        assert_eq!(saved.camel_last_pose_tick, Some(-77));
        assert!(saved.horse_saddle.is_some());
        assert!((saved.horse_movement_speed - 0.09).abs() < 1e-6);
        assert!((saved.horse_jump_strength - 0.42).abs() < 1e-6);
        let back = saved.to_mob(&mut rng).expect("chameau relu");
        assert!(back.horse_saddled);
        assert!(back.horse_tamed);
        assert!((back.horse_movement_speed - 0.09).abs() < 1e-6);
        assert_eq!(back.camel.as_ref().unwrap().last_pose_change_tick, -77);
        assert!(back.camel.as_ref().unwrap().is_sitting());
    }

    /// Grenouille : variante `cold` et âge de têtard conservés au rechargement
    /// natif (`SavedMobVariants::frog`, `SavedMob::tadpole_age`).
    #[test]
    fn grenouille_variante_et_tetard_age_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 23u32;
        let mut frog = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Frog,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        frog.frog.as_mut().unwrap().variant = crate::entity::drops::FrogVariant::Warm;
        let saved = SavedMob::from_mob(&frog);
        assert_eq!(saved.variants.frog.as_deref(), Some("warm"));
        let back = saved.to_mob(&mut rng).expect("grenouille relue");
        assert_eq!(
            back.frog.as_ref().unwrap().variant,
            crate::entity::drops::FrogVariant::Warm
        );

        let mut tadpole = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Tadpole,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        tadpole.tadpole_age = 9_000;
        let saved = SavedMob::from_mob(&tadpole);
        assert_eq!(saved.tadpole_age, 9_000);
        let back = saved.to_mob(&mut rng).expect("têtard relu");
        assert_eq!(back.tadpole_age, 9_000);
    }


    /// `Dolphin` : humidité, `GotFish` et position du trésor persistent dans
    /// `SavedMob` (JSON natif) et reviennent au rechargement.
    #[test]
    fn dauphin_etat_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 37u32;
        let mut dolphin = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Dolphin,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        {
            let st = dolphin.dolphin.as_mut().unwrap();
            st.moistness_level = 777;
            st.got_fish = true;
            st.treasure_pos = [10, 55, -20];
        }
        let saved = SavedMob::from_mob(&dolphin);
        let d = saved.dolphin.as_ref().expect("état du dauphin");
        assert_eq!(d.moistness, 777);
        assert!(d.got_fish);
        assert_eq!(d.treasure_pos, [10, 55, -20]);
        let back = saved.to_mob(&mut rng).expect("dauphin relu");
        let st = back.dolphin.as_ref().unwrap();
        assert_eq!(st.moistness_level, 777);
        assert!(st.got_fish);
        assert_eq!(st.treasure_pos, [10, 55, -20]);
    }

    /// `FromBucket` persiste dans `SavedMob` (poissons/axolotl/têtard).
    #[test]
    fn mob_from_bucket_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 31u32;
        let mut cod = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Cod,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        cod.from_bucket = true;
        let saved = SavedMob::from_mob(&cod);
        assert!(saved.from_bucket);
        let back = saved.to_mob(&mut rng).expect("morue relue");
        assert!(back.from_bucket);
        let tadpole = SavedMob::from_mob(&crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Tadpole,
            cgmath::Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        ));
        assert!(tadpole.from_bucket, "Tadpole.fromBucket() → toujours vrai");
        let old: SavedMob = serde_json::from_str("{}").unwrap();
        assert!(!old.from_bucket, "ancien save rétrocompatible");
    }

    /// `CustomName`/`CustomNameVisible`/`Silent`/`LeftHanded`/`NoAI` :
    /// persistance native `SavedMob` JSON et rétrocompatibilité.
    #[test]
    fn mobs_champs_communs_persistent_nativement() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        let mut rng = 77u32;
        let mut mob = Mob::new(MobKind::Zombie, cgmath::Vector3::new(1.0, 64.0, 2.0), &mut rng);
        mob.custom_name = Some("Gérard".to_string());
        mob.custom_name_visible = true;
        mob.silent = true;
        mob.left_handed = true;
        mob.no_ai = true;
        mob.glowing = true;
        mob.invulnerable = true;
        let saved = SavedMob::from_mob(&mob);
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMob = serde_json::from_str(&json).unwrap();
        let back = parsed.to_mob(&mut rng).expect("zombie relu");
        assert_eq!(back.custom_name.as_deref(), Some("Gérard"));
        assert!(back.custom_name_visible);
        assert!(back.silent);
        assert!(back.left_handed);
        assert!(back.no_ai);
        assert!(back.glowing);
        assert!(back.invulnerable);
        // Ancien save sans ces clés : valeurs par défaut.
        let old: SavedMob = serde_json::from_str("{}").unwrap();
        assert!(old.custom_name.is_none());
        assert!(!old.silent && !old.no_ai && !old.left_handed && !old.custom_name_visible);
        assert!(!old.glowing && !old.invulnerable);
    }

    /// `ItemBasedSteering` cochon/strider : la selle (`Saddle`) persiste via
    /// `goal_nbt` dans `SavedMob` (JSON natif) et se relit dans le mob.
    #[test]
    fn mob_selle_cochon_et_strider_roundtrip_natif() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        let mut rng = 41u32;
        for kind in [MobKind::Pig, MobKind::Strider] {
            let mut mob = Mob::new(kind, cgmath::Vector3::new(1.0, 64.0, 2.0), &mut rng);
            assert!(!mob.is_saddled());
            let saved = SavedMob::from_mob(&mob);
            assert!(saved.goal_nbt.is_some(), "Saddle booléen écrit");
            let back = saved.to_mob(&mut rng).expect("mob relu");
            assert!(!back.is_saddled());

            mob.equip_saddle();
            assert!(mob.is_saddled());
            let saved = SavedMob::from_mob(&mob);
            let json = serde_json::to_string(&saved).unwrap();
            let parsed: SavedMob = serde_json::from_str(&json).unwrap();
            let back = parsed.to_mob(&mut rng).expect("mob sellé relu");
            assert!(back.is_saddled(), "{kind:?} sellé après sauvegarde");
        }
    }
    /// Raid en pré-raid : `pre_raid_ticks` (`raidCooldownTicks`) persiste
    /// dans `SavedRaid` et reprend au tick exact au rechargement ; les
    /// sauvegardes antérieures (champ absent) restent lisibles.
    #[test]
    fn raid_pre_raid_persiste_et_reprend_au_meme_tick() {
        use crate::world::gen::feature::Pos;
        use crate::world::raid::{Difficulty, PRE_RAID_TICKS, RaidManager};
        let mut manager = RaidManager::new();
        let center = Pos::new(16, 64, -32);
        assert_eq!(
            manager.begin_raid_with_difficulty(center, 2, Difficulty::Normal, 0xABCD),
            Some(6)
        );
        for _ in 0..100 {
            manager.tick_all();
        }
        let raid = manager.raid_at(center).unwrap();
        assert_eq!(raid.wave, 0);
        assert_eq!(raid.pre_raid_ticks(), PRE_RAID_TICKS - 100);
        let saved = SavedRaidState::from_app(0, None, &manager, 0);
        assert_eq!(saved.raids.len(), 1);
        assert_eq!(saved.raids[0].pre_raid_ticks, Some(PRE_RAID_TICKS - 100));
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedRaidState = serde_json::from_str(&json).unwrap();
        let mut restored = parsed.to_manager();
        let raid = restored.raid_at(center).expect("raid restauré");
        assert_eq!(raid.pre_raid_ticks(), PRE_RAID_TICKS - 100);
        assert_eq!(raid.wave, 0);
        assert!(raid.spawned.is_empty());
        // Il reste exactement 200 ticks avant la vague 1.
        let mut spawned_at = None;
        for i in 1..=PRE_RAID_TICKS {
            if !restored.tick_all().is_empty() {
                spawned_at = Some(i);
                break;
            }
        }
        assert_eq!(spawned_at, Some(PRE_RAID_TICKS - 100));
        let raid = restored.raid_at(center).unwrap();
        assert_eq!(raid.wave, 1);

        // Rétrocompatibilité : JSON sans `pre_raid_ticks`.
        let legacy: SavedRaid = serde_json::from_str(
            r#"{"center":[16,64,-32],"bad_omen_level":1,"wave":2,"ticks":10,"status":"ongoing","heroes":[],"spawned":[],"seed":1,"started":true}"#,
        )
        .unwrap();
        assert_eq!(legacy.pre_raid_ticks, None);
    }

    /// Orbes d'expérience et blocs tombants persistés : aller-retour JSON
    /// complet et rétrocompatibilité d'un `entities.json` sans ces champs.
    #[test]
    fn xp_orbs_et_blocs_tombants_serialises_et_retrocompatibles() {
        use crate::entity::falling_block::FallingBlock;
        use crate::entity::xp_orb::XpOrb;
        let orb = XpOrb {
            value: 17,
            position: SavedVec3::new(1.5, 70.0, -2.5).to_vec(),
            prev_position: SavedVec3::new(1.5, 70.0, -2.5).to_vec(),
            velocity: SavedVec3::new(0.1, -0.2, 0.3).to_vec(),
            age: 42,
            health: 3,
            count: 5,
            on_ground: true,
        };
        let saved = SavedXpOrb::from_orb(&orb);
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedXpOrb = serde_json::from_str(&json).unwrap();
        let restored = back.to_orb();
        assert_eq!(restored.value, 17);
        assert_eq!(restored.count, 5);
        assert_eq!(restored.health, 3);
        assert_eq!(restored.age, 42);
        assert!(restored.on_ground);
        assert_eq!(restored.velocity, orb.velocity);

        let mut falling = FallingBlock::from_block(crate::world::chunk::BLOCK_SAND, 3, 72, 5);
        falling.velocity = SavedVec3::new(0.05, -0.4, 0.0).to_vec();
        falling.age = 9;
        falling.fall_distance = 1.75;
        falling.set_hurts_entities(0.5, 20);
        falling.disable_drop();
        let saved = SavedFallingBlock::from_falling(&falling);
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedFallingBlock = serde_json::from_str(&json).unwrap();
        let restored = back.to_falling();
        assert_eq!(restored.block_id, falling.block_id);
        assert_eq!(restored.block_state, falling.block_state);
        assert_eq!(restored.age, 9);
        assert_eq!(restored.fall_distance, 1.75);
        assert!(restored.hurts_entities);
        assert_eq!(restored.fall_damage_per_distance, 0.5);
        assert_eq!(restored.fall_damage_max, 20);
        assert!(restored.cancel_drop);
        assert_eq!(restored.velocity, falling.velocity);

        // Ancien fichier : champs absents → valeurs par défaut, puis défauts
        // Vanilla après reconstruction (`Count` 1, `Health` 5, `FallDamageMax` 40).
        let legacy: SavedEntities = serde_json::from_str("{}").unwrap();
        assert!(legacy.xp_orbs.is_empty());
        assert!(legacy.falling_blocks.is_empty());
        let orb_default = SavedXpOrb::default().to_orb();
        assert_eq!(orb_default.count, 1);
        assert_eq!(orb_default.health, 5);
        assert_eq!(SavedFallingBlock::default().fall_damage_max, 40);
    }

    /// Shulker persisté : `AttachFace`, `Peek`, `Color` aller-retour JSON et
    /// resynchronisation de l'armure couverte au chargement.
    #[test]
    fn shulker_persiste_face_peek_couleur_et_armure() {
        assert!(crate::minecraft_data::init(), "données requises");
        use crate::world::chunk::Face;
        let mut rng = 0x5711u32;
        let mut shulker = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Shulker,
            cgmath::Vector3::new(8.5, 300.0, 8.5),
            &mut rng,
        );
        {
            let st = shulker.shulker.as_mut().unwrap();
            st.attach_face = Face::East;
            st.raw_peek = 30;
            st.color = Some(crate::render::entity::variants::SheepColor::Blue);
        }
        let saved = SavedMob::from_mob(&shulker);
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMob = serde_json::from_str(&json).unwrap();
        let restored = parsed.to_mob(&mut rng).unwrap();
        let st = restored.shulker.as_ref().expect("état shulker");
        assert_eq!(st.attach_face, Face::East);
        assert_eq!(st.raw_peek, 30);
        assert_eq!(
            st.color,
            Some(crate::render::entity::variants::SheepColor::Blue)
        );
        assert_eq!(restored.armor_defense(), (0.0, 0.0));

        // Fermé : le chargement repose le bonus d'armure couvert (+20).
        let mut closed = shulker.clone();
        closed.shulker.as_mut().unwrap().raw_peek = 0;
        let closed_saved = SavedMob::from_mob(&closed);
        let closed_restored = closed_saved.to_mob(&mut rng).unwrap();
        assert_eq!(closed_restored.armor_defense(), (20.0, 0.0));
    }
    /// Lapin : `MoreCarrotTicks` (délai avant de vouloir des carottes) est
    /// conservé dans `SavedMob` (JSON natif), avec défaut 0 pour les anciens
    /// fichiers.
    #[test]
    fn lapin_more_carrot_ticks_roundtrip_natif() {
        let mut rng = 41u32;
        let mut rabbit = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Rabbit,
            cgmath::Vector3::new(2.0, 64.0, 3.0),
            &mut rng,
        );
        rabbit.more_carrot_ticks = 40;
        let saved = SavedMob::from_mob(&rabbit);
        assert_eq!(saved.more_carrot_ticks, 40);
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: SavedMob = serde_json::from_str(&json).unwrap();
        let restored = parsed.to_mob(&mut rng).expect("lapin relu");
        assert_eq!(restored.more_carrot_ticks, 40);
        let legacy: SavedMob = serde_json::from_str(&{
            let mut value: serde_json::Value = serde_json::to_value(&saved).unwrap();
            value.as_object_mut().unwrap().remove("more_carrot_ticks");
            value.to_string()
        })
        .unwrap();
        assert_eq!(legacy.more_carrot_ticks, 0);
    }

    /// Projectiles vivants : aller-retour JSON natif (`SavedProjectile`),
    /// champs par espèce (flèche trempée, trident Loyalty, potion persistante,
    /// fusée de feu d'artifice, projectile de shulker, œil de l'Ender) et
    /// rejet d'une espèce inconnue sans panique.
    #[test]
    fn projectiles_persistes_roundtrip_natif() {
        use crate::entity::mob::projectile::{
            PotionContents, Projectile, ProjectileKind, ProjectileOwner,
        };
        use crate::minecraft_data::{FireworkExplosion, Fireworks, PotionEffectInstance};
        let mut rng = 0x1234_5678u32;
        let eye = cgmath::Point3::new(1.0, 65.0, 2.0);
        let mut arrow = Projectile::arrow_from_player(
            eye,
            cgmath::Vector3::new(0.0, 0.1, 1.0),
            0.85,
            false,
            cgmath::Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        arrow.arrow_potion = Some(PotionContents {
            potion: "poison".to_string(),
            custom_effects: vec![PotionEffectInstance::new(19, 300, 1, false, true)],
            custom_color: Some(0x123456),
            lingering: false,
        });
        arrow.fire_ticks = 2000;
        arrow.pierce_level = 2;
        arrow.crit = true;
        arrow.shot_from_crossbow = true;
        arrow.in_ground = true;
        arrow.in_ground_time = 7;

        let mut trident = Projectile::trident_from_player(
            eye,
            cgmath::Vector3::new(1.0, 0.0, 0.0),
            false,
            cgmath::Vector3::new(0.0, 0.0, 0.0),
            true,
            3,
            2,
            true,
            4242,
            &mut rng,
        );
        trident.dealt_damage = true;
        trident.no_physics = true;

        let mut rocket = arrow.clone();
        rocket.kind = ProjectileKind::FireworkRocket;
        rocket.fireworks = Some(Fireworks::new(
            2,
            vec![FireworkExplosion::new(
                crate::minecraft_data::FireworkShape::Star,
                vec![0xFF0000, 0x00FF00],
                vec![0x0000FF],
                true,
                true,
            )],
        ));
        rocket.lifetime = 31;
        rocket.attached_to_player = true;

        let mut shulker = arrow.clone();
        shulker.kind = ProjectileKind::ShulkerBullet;
        shulker.shulker_move_direction = Some(crate::world::chunk::Face::East);
        shulker.flight_steps = 30;
        shulker.target_delta = cgmath::Vector3::new(0.15, -0.1, 0.05);
        shulker.shulker_target_uid = Some(99);

        let eye = Projectile::eye_of_ender(
            cgmath::Vector3::new(1.0, 65.5, 2.5),
            (1200, 70, -800),
            None,
            &mut rng,
        );

        let mut potion = arrow.clone();
        potion.kind = ProjectileKind::Potion;
        potion.potion = Some(PotionContents {
            potion: "healing".to_string(),
            custom_effects: Vec::new(),
            custom_color: None,
            lingering: true,
        });

        let mut dangerous = arrow.clone();
        dangerous.kind = ProjectileKind::WitherSkullDangerous;
        dangerous.explosion_power = 2;
        dangerous.fireball_power = cgmath::Vector3::new(0.1, 0.0, -0.1);
        dangerous.owner = ProjectileOwner::Mob;

        let all = [arrow, trident, rocket, shulker, eye, potion, dangerous];
        let saved: Vec<SavedProjectile> = all
            .iter()
            .map(SavedProjectile::from_projectile)
            .collect();
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: Vec<SavedProjectile> = serde_json::from_str(&json).unwrap();
        let restored: Vec<Projectile> = parsed
            .iter()
            .map(|s| s.to_projectile().expect("projectile relu"))
            .collect();
        assert_eq!(restored.len(), all.len());
        for (i, (orig, back)) in all.iter().zip(restored.iter()).enumerate() {
            assert_eq!(back.kind, orig.kind, "espèce {i}");
            assert_eq!(back.position, orig.position, "position {i}");
            assert_eq!(back.velocity, orig.velocity, "vitesse {i}");
            assert_eq!(back.yaw, orig.yaw, "lacet {i}");
            assert_eq!(back.pitch, orig.pitch, "tangage {i}");
            assert_eq!(back.rng, orig.rng, "rng {i}");
            assert_eq!(saved[i].fx_rng, parsed[i].fx_rng, "fx_rng {i}");
            assert_eq!(back.in_ground, orig.in_ground);
            assert_eq!(back.in_ground_time, orig.in_ground_time);
            assert!(!back.is_removed());
        }
        let r_arrow = &restored[0];
        assert_eq!(r_arrow.arrow_potion, all[0].arrow_potion);
        assert_eq!(r_arrow.fire_ticks, 2000);
        assert_eq!(r_arrow.pierce_level, 2);
        assert!(r_arrow.shot_from_crossbow);
        assert!(r_arrow.crit);
        let r_trident = &restored[1];
        assert_eq!(r_trident.loyalty, 3);
        assert_eq!(r_trident.impaling, 2);
        assert!(r_trident.channeling);
        assert!(r_trident.dealt_damage && r_trident.no_physics);
        assert_eq!(r_trident.trident_item_id, 4242);
        let r_rocket = &restored[2];
        assert_eq!(r_rocket.fireworks, all[2].fireworks);
        assert_eq!(r_rocket.lifetime, 31);
        assert!(r_rocket.attached_to_player);
        let r_shulker = &restored[3];
        assert_eq!(
            r_shulker.shulker_move_direction,
            Some(crate::world::chunk::Face::East)
        );
        assert_eq!(r_shulker.flight_steps, 30);
        assert_eq!(r_shulker.target_delta, all[3].target_delta);
        assert_eq!(r_shulker.shulker_target_uid, Some(99));
        let r_eye = &restored[4];
        assert_eq!(r_eye.eye_target, all[4].eye_target);
        assert_eq!(parsed[4].eye_survive, saved[4].eye_survive);
        let r_potion = &restored[5];
        assert_eq!(r_potion.potion, all[5].potion);
        assert!(r_potion.potion.as_ref().unwrap().lingering);
        let r_dangerous = &restored[6];
        assert_eq!(r_dangerous.kind, ProjectileKind::WitherSkullDangerous);
        assert_eq!(r_dangerous.explosion_power, 2);
        assert_eq!(r_dangerous.fireball_power, all[6].fireball_power);
        assert_eq!(r_dangerous.owner, ProjectileOwner::Mob);

        // Espèce inconnue : ignorée au chargement (aucun panic).
        let mut bad = parsed[0].clone();
        bad.kind = "minecraft:unknown_projectile".to_string();
        assert!(bad.to_projectile().is_none());
        // Ancien fichier sans champ `projectiles` : liste vide par défaut.
        let empty: SavedEntities = serde_json::from_str("{}").unwrap();
        assert!(empty.projectiles.is_empty());
    }

}
