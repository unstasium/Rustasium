//! État joueur Java 1.20.1 (M2) — `level.dat` → `Data.Player` et
//! `playerdata/<uuid>.dat`.
//!
//! Le module ne fait que **lire** le NBT et exposer un état typé ; il n'est pas
//! encore branché sur `App`/`Inventory`. Le compound brut est conservé dans
//! [`JavaPlayerState::raw`] pour un export lossless ultérieur.
//!
//! Conventions :
//! - la position est convertie en coordonnées **moteur** (`y = y_monde + 64`) ;
//! - les champs absents retombent sur les valeurs par défaut de Vanilla ;
//! - un tag qui n'est pas un `Compound` est le seul cas où le parseur renvoie
//!   `None` (`parse_player`), les autres erreurs étant tolérées.

use std::path::{Path, PathBuf};

use cgmath::Point3;
use mc_anvil::nbt::{self, Tag};

use crate::world::java_item::{parse_items, JavaItemStack};

/// Effet de potion actif (`ActiveEffects`).
#[derive(Clone, Debug, PartialEq)]
pub struct JavaEffect {
    /// `minecraft:speed`, ou `minecraft:effect_<id>` si le NBT ne contient
    /// qu'un identifiant numérique.
    pub id: String,
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub show_particles: bool,
    pub show_icon: bool,
}

/// État complet d'un joueur Java importé.
#[derive(Clone, Debug, PartialEq)]
pub struct JavaPlayerState {
    pub uuid: Option<[i32; 4]>,
    /// Position moteur : `y = y_monde + 64`.
    pub pos: Point3<f32>,
    pub yaw: f32,
    pub pitch: f32,
    pub health: f32,
    pub food: i32,
    /// `SelectedItemSlot` (0..=8), hotbar sélectionnée.
    pub selected_slot: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub xp_level: i32,
    pub xp_progress: f32,
    pub xp_total: i32,
    pub inventory: Vec<JavaItemStack>,
    pub ender_items: Vec<JavaItemStack>,
    pub effects: Vec<JavaEffect>,
    /// NBT brut du Player (ou de `playerdata`) pour un export lossless.
    pub raw: Tag,
}

impl JavaPlayerState {
    /// XP Java (`XpLevel`/`XpP`/`XpTotal`) dans le modèle moteur testé.
    pub fn experience(&self) -> crate::entity::experience::Experience {
        let mut xp = crate::entity::experience::Experience::default();
        xp.set_from_java(self.xp_level, self.xp_progress, self.xp_total);
        xp
    }

    /// Effets actifs Java (`ActiveEffects`) dans le modèle moteur testé.
    pub fn active_effects(&self) -> crate::entity::effect::ActiveEffects {
        let mut effects = crate::entity::effect::ActiveEffects::default();
        for effect in &self.effects {
            effects.add(crate::entity::effect::ActiveEffect {
                id: effect.id.clone(),
                amplifier: effect.amplifier,
                duration: effect.duration,
                ambient: effect.ambient,
                show_particles: effect.show_particles,
                show_icon: effect.show_icon,
            });
        }
        effects
    }
}

// ─────────────────────────────────────────────────────────────── helpers NBT

fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i8().map(i32::from))
        .or_else(|| tag.as_i16().map(i32::from))
        .or_else(|| tag.as_i64().map(|v| v as i32))
}

fn tag_f32(tag: &Tag) -> Option<f32> {
    match tag {
        Tag::Float(v) => Some(*v),
        Tag::Double(v) => Some(*v as f32),
        _ => None,
    }
}

fn tag_f64(tag: &Tag) -> Option<f64> {
    match tag {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(f64::from(*v)),
        _ => None,
    }
}

fn tag_bool(tag: &Tag) -> bool {
    match tag {
        Tag::Byte(v) => *v != 0,
        Tag::Short(v) => *v != 0,
        Tag::Int(v) => *v != 0,
        Tag::Long(v) => *v != 0,
        _ => false,
    }
}

fn uuid(tag: &Tag) -> Option<[i32; 4]> {
    match tag {
        Tag::IntArray(values) if values.len() == 4 => {
            Some([values[0], values[1], values[2], values[3]])
        }
        _ => None,
    }
}

fn parse_effect(tag: &Tag) -> Option<JavaEffect> {
    // 1.20.1 : `Id` (Byte) numérique. Certaines versions/mods exposent aussi
    // `id` sous forme de chaîne de ressource ; on la préfère quand elle existe.
    let id = tag
        .get("id")
        .and_then(Tag::as_str)
        .map(str::to_string)
        .or_else(|| tag.get("Id").and_then(tag_i32).map(effect_name))?;
    let amplifier = tag.get("Amplifier").and_then(tag_i32).unwrap_or(0);
    let duration = tag.get("Duration").and_then(tag_i32).unwrap_or(0);
    let ambient = tag.get("Ambient").map(tag_bool).unwrap_or(false);
    let show_particles = tag.get("ShowParticles").map(tag_bool).unwrap_or(true);
    let show_icon = tag.get("ShowIcon").map(tag_bool).unwrap_or(true);
    Some(JavaEffect {
        id,
        amplifier,
        duration,
        ambient,
        show_particles,
        show_icon,
    })
}

/// Identifiant textuel d'un effet dont le NBT ne fournit que l'ID numérique.
///
/// Le registre d'effets Java n'est pas embarqué ici : on produit un nom
/// synthétique stable (`minecraft:effect_1`), suffisant pour un aller-retour
/// lossless via `raw`. Les IDs < 0 (effets de mods) sont conservés tels quels.
fn effect_name(id: i32) -> String {
    format!("minecraft:effect_{id}")
}

fn list_items(tag: Option<&Tag>) -> Vec<JavaItemStack> {
    tag.and_then(Tag::as_list)
        .map(parse_items)
        .unwrap_or_default()
}

// ─────────────────────────────────────────────────────────────── parsing

/// `Player.LastDeathLocation` (`GlobalPos.CODEC`) : compound
/// `{dimension: "<clé>", pos: [I; x,y,z]}` → `(dimension, position moteur)`
/// avec `y_moteur = y_java + 64`.
pub fn parse_last_death_location(tag: &Tag) -> Option<(String, [i32; 3])> {
    let c = tag.as_compound()?;
    let dimension = c
        .iter()
        .find(|(k, _)| k == "dimension")
        .and_then(|(_, v)| v.as_str())?
        .to_string();
    let pos_tag = c.iter().find(|(k, _)| k == "pos").map(|(_, v)| v)?;
    let coords: Vec<i32> = match pos_tag {
        Tag::IntArray(values) if values.len() == 3 => values.clone(),
        Tag::List { items, .. } if items.len() == 3 => items
            .iter()
            .map(tag_i32)
            .collect::<Option<Vec<i32>>>()?,
        _ => return None,
    };
    Some((
        dimension,
        [
            coords[0],
            coords[1].saturating_add(64),
            coords[2],
        ],
    ))
}

/// `level.dat` → `Data.Player`.
///
/// Renvoie `None` si `player` n'est pas un `Compound`. En revanche un compound
/// sans `Pos` reste valide et retombe sur `(0, 64, 0)` : c'est le cas d'un
/// joueur jamais placé (nouveau monde, données partielles), et il est plus
/// utile de conserver son inventaire/XP que de tout rejeter.
pub fn parse_player(player: &Tag) -> Option<JavaPlayerState> {
    if player.as_compound().is_none() {
        return None;
    }

    let pos = player
        .get("Pos")
        .and_then(Tag::as_list)
        .and_then(|pos| {
            let x = tag_f64(pos.first()?)?;
            let y = tag_f64(pos.get(1)?)?;
            let z = tag_f64(pos.get(2)?)?;
            Some(Point3::new(x as f32, (y + 64.0) as f32, z as f32))
        })
        .unwrap_or(Point3::new(0.0, 64.0, 0.0));

    let (yaw, pitch) = player
        .get("Rotation")
        .and_then(Tag::as_list)
        .map(|rot| {
            (
                rot.first().and_then(tag_f32).unwrap_or(0.0),
                rot.get(1).and_then(tag_f32).unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0));

    let effects = player
        .get("ActiveEffects")
        .and_then(Tag::as_list)
        .map(|effects| effects.iter().filter_map(parse_effect).collect())
        .unwrap_or_default();

    Some(JavaPlayerState {
        uuid: player.get("UUID").and_then(uuid),
        pos,
        yaw,
        pitch,
        health: player.get("Health").and_then(tag_f32).unwrap_or(20.0),
        food: player.get("foodLevel").and_then(tag_i32).unwrap_or(20),
        selected_slot: player
            .get("SelectedItemSlot")
            .and_then(tag_i32)
            .unwrap_or(0)
            .clamp(0, 8),
        saturation: player
            .get("foodSaturationLevel")
            .and_then(tag_f32)
            .unwrap_or(5.0),
        exhaustion: player
            .get("foodExhaustionLevel")
            .and_then(tag_f32)
            .unwrap_or(0.0),
        xp_level: player.get("XpLevel").and_then(tag_i32).unwrap_or(0),
        xp_progress: player.get("XpP").and_then(tag_f32).unwrap_or(0.0),
        xp_total: player.get("XpTotal").and_then(tag_i32).unwrap_or(0),
        inventory: list_items(player.get("Inventory")),
        ender_items: list_items(player.get("EnderItems")),
        effects,
        raw: player.clone(),
    })
}

/// Extrait le compound joueur d'un fichier `playerdata` (généralement la
/// racine elle-même, mais on tolère aussi une enveloppe `Data.Player`).
fn player_root(root: &Tag) -> Option<&Tag> {
    if root.as_compound().is_none() {
        return None;
    }
    if root.get("Pos").is_some() || root.get("UUID").is_some() {
        return Some(root);
    }
    let data = root.get("Data").unwrap_or(root);
    if data.get("Player").is_some() {
        data.get("Player")
    } else {
        Some(root)
    }
}

fn read_playerdata(path: &Path) -> Option<JavaPlayerState> {
    let bytes = std::fs::read(path).ok()?;
    let root = nbt::read_gzip(&bytes).ok()?;
    parse_player(player_root(&root.tag)?)
}

fn dat_files(world_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(world_dir.join("playerdata")) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "dat"))
        .collect();
    // `read_dir` n'a pas d'ordre garanti : on trie pour un « premier » stable.
    paths.sort();
    paths
}

/// `playerdata/<uuid>.dat` (NBT gzip). Prend le premier fichier `.dat`, ou
/// celui dont l'UUID correspond à `preferred_uuid` si fourni.
///
/// Si `preferred_uuid` est fourni mais qu'aucun fichier ne correspond, renvoie
/// `None` : l'appelant retombe sur `level.dat Data.Player`. Choisir un autre
/// joueur au hasard importerait son inventaire/XP dans le mauvais monde. Sans
/// UUID, le premier `.dat` trié est utilisé. Renvoie `None` si le dossier est
/// absent, vide ou si aucun fichier n'est un joueur valide.
pub fn load_playerdata(
    world_dir: &Path,
    preferred_uuid: Option<[i32; 4]>,
) -> Option<JavaPlayerState> {
    let paths = dat_files(world_dir);

    if let Some(wanted) = preferred_uuid {
        return paths
            .iter()
            .find_map(|path| read_playerdata(path).filter(|state| state.uuid == Some(wanted)));
    }

    paths.iter().find_map(|path| read_playerdata(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus() -> Option<PathBuf> {
        let dir = PathBuf::from("test_worlds/Minecraft_Rust");
        if dir.join("level.dat").is_file() {
            Some(dir)
        } else {
            None
        }
    }

    fn corpus_player(dir: &Path) -> Option<Tag> {
        let bytes = std::fs::read(dir.join("level.dat")).ok()?;
        let root = nbt::read_gzip(&bytes).ok()?;
        let player = root
            .tag
            .get("Data")
            .and_then(|data| data.get("Player"))?
            .clone();
        Some(player)
    }

    #[test]
    fn parse_corpus_level_player() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let Some(player) = corpus_player(&dir) else {
            panic!("Data.Player absent du level.dat");
        };
        let state = parse_player(&player).expect("Player est un compound");

        let expected = [-88737165, -2120333825, -1281145790, 1309643132];
        assert_eq!(state.uuid, Some(expected));
        assert!((state.pos.x - (-124.38)).abs() < 0.01);
        assert!((state.pos.y - (66.0 + 64.0)).abs() < 0.01);
        assert!((state.pos.z - (-32.53)).abs() < 0.01);
        assert_eq!(state.health, 20.0);
        assert_eq!(state.food, 20);
        assert_eq!(state.xp_level, 0);
        assert_eq!(state.xp_total, 0);
        assert!(state.inventory.is_empty());
        assert!(state.ender_items.is_empty());
        assert!(state.effects.is_empty());
    }

    #[test]
    fn load_corpus_playerdata_by_uuid() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let uuid = [-88737165, -2120333825, -1281145790, 1309643132];
        let state = load_playerdata(&dir, Some(uuid)).expect("playerdata lisible");
        assert_eq!(state.uuid, Some(uuid));

        let from_level = parse_player(&corpus_player(&dir).unwrap()).unwrap();
        assert_eq!(state.uuid, from_level.uuid);
        assert_eq!(state.pos.x, from_level.pos.x);
        assert_eq!(state.pos.y, from_level.pos.y);
        assert_eq!(state.pos.z, from_level.pos.z);
        assert_eq!(state.health, from_level.health);
        assert_eq!(state.food, from_level.food);
    }

    #[test]
    fn raw_nbt_is_preserved() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let player = corpus_player(&dir).unwrap();
        let state = parse_player(&player).unwrap();
        assert!(state.raw.get("Pos").is_some());
        assert_eq!(state.raw, player, "le compound brut doit être identique");
    }

    #[test]
    fn playerdata_ne_choisit_pas_un_autre_joueur() {
        let dir = std::env::temp_dir().join(format!(
            "mc-java-playerdata-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("playerdata")).unwrap();
        let owner = [-1, -2, -3, -4];
        let player = Tag::Compound(vec![
            ("UUID".to_string(), Tag::IntArray(owner.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(0.0), Tag::Double(64.0), Tag::Double(0.0)],
                },
            ),
        ]);
        std::fs::write(
            dir.join(format!(
                "playerdata/{}.dat",
                java_uuid_string_for_test(owner)
            )),
            nbt::write_gzip(&nbt::Root::new(player)).unwrap(),
        )
        .unwrap();

        // UUID demandé absent : ne pas importer le joueur d'un autre fichier.
        assert!(load_playerdata(&dir, Some([1, 2, 3, 4])).is_none());
        // UUID demandé présent : sélection exacte.
        assert_eq!(
            load_playerdata(&dir, Some(owner)).map(|p| p.uuid),
            Some(Some(owner))
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    fn java_uuid_string_for_test(uuid: [i32; 4]) -> String {
        let [a, b, c, d] = uuid.map(|v| v as u32);
        format!(
            "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}",
            b >> 16,
            b & 0xffff,
            c >> 16,
            c & 0xffff,
        )
    }

    #[test]
    fn synthetic_effects_parse() {
        let effect = Tag::Compound(vec![
            ("Id".to_string(), Tag::Byte(1)),
            ("Amplifier".to_string(), Tag::Byte(2)),
            ("Duration".to_string(), Tag::Int(600)),
            ("Ambient".to_string(), Tag::Byte(1)),
            ("ShowParticles".to_string(), Tag::Byte(0)),
            ("ShowIcon".to_string(), Tag::Byte(0)),
        ]);
        let named = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:night_vision".to_string()),
            ),
            ("Amplifier".to_string(), Tag::Byte(0)),
            ("Duration".to_string(), Tag::Int(200)),
        ]);
        let player = Tag::Compound(vec![
            (
                "ActiveEffects".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![effect, named],
                },
            ),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(1.0), Tag::Double(2.0), Tag::Double(3.0)],
                },
            ),
        ]);
        let state = parse_player(&player).expect("compound");
        assert_eq!(state.effects.len(), 2);
        assert_eq!(state.effects[0].id, "minecraft:effect_1");
        assert_eq!(state.effects[0].amplifier, 2);
        assert_eq!(state.effects[0].duration, 600);
        assert!(state.effects[0].ambient);
        assert!(!state.effects[0].show_particles);
        assert!(!state.effects[0].show_icon);
        assert_eq!(state.effects[1].id, "minecraft:night_vision");
        assert_eq!(state.effects[1].duration, 200);
        // Les défauts Vanilla s'appliquent aux champs absents.
        assert!(state.effects[1].show_particles);
        assert!(state.effects[1].show_icon);
    }

    #[test]
    fn missing_pos_falls_back_to_default() {
        let player = Tag::Compound(vec![
            ("Health".to_string(), Tag::Float(12.0)),
            ("foodLevel".to_string(), Tag::Int(7)),
        ]);
        let state = parse_player(&player).expect("compound valide");
        assert_eq!(state.pos, Point3::new(0.0, 64.0, 0.0));
        assert_eq!(state.health, 12.0);
        assert_eq!(state.food, 7);

        // Un tag non-compound est le seul rejet.
        assert!(parse_player(&Tag::Int(3)).is_none());
    }

    /// XP/effets Java convertis dans les modèles moteur (`entity::experience`,
    /// `entity::effect`) sans perte de valeur.
    #[test]
    fn experience_et_effets_convert() {
        let player = Tag::Compound(vec![
            ("XpLevel".to_string(), Tag::Int(17)),
            ("XpP".to_string(), Tag::Float(0.25)),
            ("XpTotal".to_string(), Tag::Int(420)),
            (
                "ActiveEffects".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("id".to_string(), Tag::String("minecraft:speed".to_string())),
                        ("Amplifier".to_string(), Tag::Byte(2)),
                        ("Duration".to_string(), Tag::Int(300)),
                    ])],
                },
            ),
        ]);
        let state = parse_player(&player).expect("joueur");
        let xp = state.experience();
        assert_eq!(xp.level, 17);
        assert!((xp.progress - 0.25).abs() < 1e-6);
        assert_eq!(xp.total, 420);
        let effects = state.active_effects();
        let speed = effects.get("minecraft:speed").expect("speed");
        assert_eq!(speed.amplifier, 2);
        assert_eq!(speed.duration, 300);
    }

    /// `LastDeathLocation` (`GlobalPos.CODEC`) : dimension + `pos` IntArray en
    /// coordonnées Java, converti en y moteur (`+64`).
    #[test]
    fn derniere_mort_java_convertie_en_coordonnees_moteur() {
        let tag = Tag::Compound(vec![
            (
                "dimension".to_string(),
                Tag::String("minecraft:the_nether".to_string()),
            ),
            ("pos".to_string(), Tag::IntArray(vec![12, -5, 34])),
        ]);
        assert_eq!(
            parse_last_death_location(&tag),
            Some(("minecraft:the_nether".to_string(), [12, 59, 34]))
        );
        // Forme liste tolérée ; clé manquante → None.
        let list = Tag::Compound(vec![
            ("dimension".to_string(), Tag::String("minecraft:overworld".into())),
            (
                "pos".to_string(),
                Tag::List {
                    elem_type: 3,
                    items: vec![Tag::Int(1), Tag::Int(2), Tag::Int(3)],
                },
            ),
        ]);
        assert_eq!(
            parse_last_death_location(&list),
            Some(("minecraft:overworld".to_string(), [1, 66, 3]))
        );
        assert_eq!(parse_last_death_location(&Tag::Compound(vec![])), None);
    }
}
