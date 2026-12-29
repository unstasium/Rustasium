//! Patch pur des champs de `level.dat` (racine `Data`) pour Minecraft Java
//! 1.20.1.
//!
//! Aucune entrée/sortie : on modifie un [`Tag`] déjà lu (typiquement via
//! [`crate::nbt::read_gzip`]) et on réécrit seulement les champs demandés.
//! Tout le reste de l'arbre (champs inconnus, autres champs de `Data`, ordre
//! des compounds) est conservé tel quel.
//!
//! Types Vanilla 1.20.1 utilisés :
//! - `Time`, `DayTime`, `LastPlayed` : `Long` ;
//! - `raining`, `thundering`, `Difficulty`, `DifficultyLocked` : `Byte` ;
//! - `rainTime`, `thunderTime`, `clearWeatherTime`, `SpawnX/Y/Z` : `Int` ;
//! - `GameRules` : `Compound` de `String`.

use std::collections::BTreeMap;

use crate::nbt::Tag;

/// `DataVersion` de Minecraft Java 1.20.1, attendue pour toute écriture.
pub const DATA_VERSION: i32 = 3465;

/// Champs de `level.dat` à réécrire. `None` (ou `GameRules` vide) laisse le
/// champ existant intact ; les champs absents du fichier ne sont pas créés.
#[derive(Clone, Debug, Default)]
pub struct LevelEdit {
    /// `Data.Time` (temps de jeu).
    pub time: Option<i64>,
    /// `Data.DayTime` (heure du jour).
    pub day_time: Option<i64>,
    /// `Data.raining`.
    pub raining: Option<bool>,
    /// `Data.thundering`.
    pub thundering: Option<bool>,
    /// `Data.rainTime`.
    pub rain_time: Option<i32>,
    /// `Data.thunderTime`.
    pub thunder_time: Option<i32>,
    /// `Data.clearWeatherTime`.
    pub clear_weather_time: Option<i32>,
    /// `Data.Difficulty` (borné à `0..=3`).
    pub difficulty: Option<u8>,
    /// `Data.DifficultyLocked`.
    pub difficulty_locked: Option<bool>,
    /// `Data.SpawnX/Y/Z` (coordonnées monde).
    pub spawn: Option<(i32, i32, i32)>,
    /// Règles de jeu à fusionner dans `Data.GameRules`.
    pub game_rules: BTreeMap<String, String>,
    /// `Data.LastPlayed` (millisecondes epoch).
    pub last_played: Option<i64>,
    /// `Data.CustomBossEvents` : compound brut `{ "<id>": { ... } }` écrit tel
    /// quel (l'application construit le format `CustomBossEvents.save`).
    pub custom_boss_events: Option<Tag>,
}

/// Applique `edit` à la racine d'un `level.dat` (compound contenant `Data`).
///
/// Retourne `false` si `root` n'est pas un compound ou si son champ `Data`
/// n'est pas un compound ; dans ce cas rien n'est modifié.
pub fn patch_level(root: &mut Tag, edit: &LevelEdit) -> bool {
    let Some(data) = root.get_mut("Data") else {
        return false;
    };
    if data.as_compound().is_none() {
        return false;
    }

    if let Some(time) = edit.time {
        data.set("Time", Tag::Long(time));
    }
    if let Some(day_time) = edit.day_time {
        data.set("DayTime", Tag::Long(day_time));
    }
    if let Some(raining) = edit.raining {
        data.set("raining", Tag::Byte(byte_of(raining)));
    }
    if let Some(thundering) = edit.thundering {
        data.set("thundering", Tag::Byte(byte_of(thundering)));
    }
    if let Some(rain_time) = edit.rain_time {
        data.set("rainTime", Tag::Int(rain_time));
    }
    if let Some(thunder_time) = edit.thunder_time {
        data.set("thunderTime", Tag::Int(thunder_time));
    }
    if let Some(clear_weather_time) = edit.clear_weather_time {
        data.set("clearWeatherTime", Tag::Int(clear_weather_time));
    }
    if let Some(difficulty) = edit.difficulty {
        data.set("Difficulty", Tag::Byte(difficulty.min(3) as i8));
    }
    if let Some(difficulty_locked) = edit.difficulty_locked {
        data.set("DifficultyLocked", Tag::Byte(byte_of(difficulty_locked)));
    }
    if let Some((x, y, z)) = edit.spawn {
        data.set("SpawnX", Tag::Int(x));
        data.set("SpawnY", Tag::Int(y));
        data.set("SpawnZ", Tag::Int(z));
    }
    if let Some(last_played) = edit.last_played {
        data.set("LastPlayed", Tag::Long(last_played));
    }
    if let Some(events) = &edit.custom_boss_events {
        data.set("CustomBossEvents", events.clone());
    }

    // Fusion des règles : on conserve celles déjà présentes et on ne remplace
    // que les clés fournies. Un `LevelEdit` sans règle ne crée pas le compound.
    if !edit.game_rules.is_empty() {
        if data.get("GameRules").and_then(Tag::as_compound).is_none() {
            data.set("GameRules", Tag::Compound(Vec::new()));
        }
        if let Some(rules) = data.get_mut("GameRules").and_then(Tag::as_compound_mut) {
            for (name, value) in &edit.game_rules {
                if let Some((_, slot)) = rules.iter_mut().find(|(k, _)| k == name) {
                    *slot = Tag::String(value.clone());
                } else {
                    rules.push((name.clone(), Tag::String(value.clone())));
                }
            }
        }
    }

    true
}

fn byte_of(value: bool) -> i8 {
    if value {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt;

    /// Racine synthétique minimale, avec un champ inconnu dans `Data` et des
    /// règles de jeu déjà présentes.
    fn sample_root() -> Tag {
        Tag::Compound(vec![
            (
                "Data".to_string(),
                Tag::Compound(vec![
                    (
                        "LevelName".to_string(),
                        Tag::String("Monde test".to_string()),
                    ),
                    ("DataVersion".to_string(), Tag::Int(3465)),
                    ("Time".to_string(), Tag::Long(1)),
                    ("DayTime".to_string(), Tag::Long(2)),
                    ("raining".to_string(), Tag::Byte(0)),
                    ("thundering".to_string(), Tag::Byte(0)),
                    ("rainTime".to_string(), Tag::Int(10)),
                    ("thunderTime".to_string(), Tag::Int(20)),
                    ("clearWeatherTime".to_string(), Tag::Int(30)),
                    ("Difficulty".to_string(), Tag::Byte(2)),
                    ("DifficultyLocked".to_string(), Tag::Byte(0)),
                    ("SpawnX".to_string(), Tag::Int(0)),
                    ("SpawnY".to_string(), Tag::Int(64)),
                    ("SpawnZ".to_string(), Tag::Int(0)),
                    ("LastPlayed".to_string(), Tag::Long(1000)),
                    (
                        "GameRules".to_string(),
                        Tag::Compound(vec![
                            (
                                "doDaylightCycle".to_string(),
                                Tag::String("true".to_string()),
                            ),
                            (
                                "keepInventory".to_string(),
                                Tag::String("false".to_string()),
                            ),
                        ]),
                    ),
                    (
                        "UnknownData".to_string(),
                        Tag::Compound(vec![
                            ("nested".to_string(), Tag::Long(77)),
                            (
                                "list".to_string(),
                                Tag::List {
                                    elem_type: 3,
                                    items: vec![Tag::Int(1), Tag::Int(2)],
                                },
                            ),
                        ]),
                    ),
                ]),
            ),
            (
                "UnknownTop".to_string(),
                Tag::String("garde-moi".to_string()),
            ),
        ])
    }

    fn data(root: &Tag) -> &Tag {
        root.get("Data").unwrap()
    }

    #[test]
    fn patch_writes_exact_types_and_preserves_unknown() {
        let mut root = sample_root();
        let mut game_rules = BTreeMap::new();
        game_rules.insert("doDaylightCycle".to_string(), "false".to_string());
        game_rules.insert("doMobSpawning".to_string(), "false".to_string());
        let edit = LevelEdit {
            time: Some(6_000),
            day_time: Some(1_000),
            raining: Some(true),
            thundering: Some(false),
            rain_time: Some(12_000),
            thunder_time: Some(3_000),
            clear_weather_time: Some(500),
            difficulty: Some(3),
            difficulty_locked: Some(true),
            spawn: Some((10, 70, -20)),
            game_rules,
            last_played: Some(1_700_000_000_000),
            ..LevelEdit::default()
        };

        assert!(patch_level(&mut root, &edit));
        let data = data(&root);

        assert_eq!(data.get("Time"), Some(&Tag::Long(6_000)));
        assert_eq!(data.get("DayTime"), Some(&Tag::Long(1_000)));
        assert_eq!(data.get("raining"), Some(&Tag::Byte(1)));
        assert_eq!(data.get("thundering"), Some(&Tag::Byte(0)));
        assert_eq!(data.get("rainTime"), Some(&Tag::Int(12_000)));
        assert_eq!(data.get("thunderTime"), Some(&Tag::Int(3_000)));
        assert_eq!(data.get("clearWeatherTime"), Some(&Tag::Int(500)));
        assert_eq!(data.get("Difficulty"), Some(&Tag::Byte(3)));
        assert_eq!(data.get("DifficultyLocked"), Some(&Tag::Byte(1)));
        assert_eq!(data.get("SpawnX"), Some(&Tag::Int(10)));
        assert_eq!(data.get("SpawnY"), Some(&Tag::Int(70)));
        assert_eq!(data.get("SpawnZ"), Some(&Tag::Int(-20)));
        assert_eq!(data.get("LastPlayed"), Some(&Tag::Long(1_700_000_000_000)));

        // Champs non concernés conservés.
        assert_eq!(
            data.get("LevelName").and_then(Tag::as_str),
            Some("Monde test")
        );
        assert_eq!(data.get("DataVersion"), Some(&Tag::Int(3465)));
        let unknown = data.get("UnknownData").unwrap();
        assert_eq!(unknown.get("nested"), Some(&Tag::Long(77)));
        assert_eq!(
            unknown.get("list"),
            Some(&Tag::List {
                elem_type: 3,
                items: vec![Tag::Int(1), Tag::Int(2)],
            })
        );
        assert_eq!(
            root.get("UnknownTop").and_then(Tag::as_str),
            Some("garde-moi")
        );

        // GameRules fusionnées : existantes conservées/surchargées, nouvelles
        // ajoutées, autres non touchées.
        let rules = data.get("GameRules").unwrap().as_compound().unwrap();
        let get = |key: &str| rules.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        assert_eq!(
            get("doDaylightCycle"),
            Some(Tag::String("false".to_string()))
        );
        assert_eq!(get("keepInventory"), Some(Tag::String("false".to_string())));
        assert_eq!(get("doMobSpawning"), Some(Tag::String("false".to_string())));
        assert_eq!(rules.len(), 3);
    }

    #[test]
    fn absent_options_leave_fields_untouched() {
        let mut root = sample_root();
        let before = root.clone();

        assert!(patch_level(&mut root, &LevelEdit::default()));

        // Rien n'a bougé, y compris l'ordre et les règles existantes.
        assert_eq!(root, before);
    }

    #[test]
    fn game_rules_created_when_missing_and_values_kept_as_strings() {
        let mut root = Tag::Compound(vec![(
            "Data".to_string(),
            Tag::Compound(vec![(
                "LevelName".to_string(),
                Tag::String("x".to_string()),
            )]),
        )]);
        let mut game_rules = BTreeMap::new();
        game_rules.insert("randomTickSpeed".to_string(), "0".to_string());
        game_rules.insert("doFireTick".to_string(), "false".to_string());

        assert!(patch_level(
            &mut root,
            &LevelEdit {
                game_rules,
                ..LevelEdit::default()
            }
        ));

        let rules = root
            .get("Data")
            .and_then(|d| d.get("GameRules"))
            .and_then(Tag::as_compound)
            .unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().all(|(_, v)| matches!(v, Tag::String(_))));
        assert_eq!(
            rules
                .iter()
                .find(|(k, _)| k == "randomTickSpeed")
                .map(|(_, v)| v.clone()),
            Some(Tag::String("0".to_string()))
        );
    }

    #[test]
    fn difficulty_is_clamped_and_wrong_types_are_replaced() {
        let mut root = Tag::Compound(vec![(
            "Data".to_string(),
            Tag::Compound(vec![
                // Types volontairement faux : le patch doit les corriger.
                ("Difficulty".to_string(), Tag::Byte(-5)),
                ("Time".to_string(), Tag::Int(0)),
                ("raining".to_string(), Tag::Long(0)),
            ]),
        )]);

        assert!(patch_level(
            &mut root,
            &LevelEdit {
                difficulty: Some(9),
                time: Some(42),
                raining: Some(false),
                ..LevelEdit::default()
            }
        ));
        let data = root.get("Data").unwrap();
        assert_eq!(data.get("Difficulty"), Some(&Tag::Byte(3)));
        assert_eq!(data.get("Time"), Some(&Tag::Long(42)));
        assert_eq!(data.get("raining"), Some(&Tag::Byte(0)));
    }

    #[test]
    fn invalid_root_is_rejected_without_change() {
        // Pas de compound racine.
        let mut not_compound = Tag::Int(1);
        assert!(!patch_level(
            &mut not_compound,
            &LevelEdit {
                time: Some(1),
                ..LevelEdit::default()
            }
        ));
        assert_eq!(not_compound, Tag::Int(1));

        // Compound sans `Data`.
        let mut no_data = Tag::Compound(vec![("Other".to_string(), Tag::Int(1))]);
        let before = no_data.clone();
        assert!(!patch_level(
            &mut no_data,
            &LevelEdit {
                time: Some(1),
                ..LevelEdit::default()
            }
        ));
        assert_eq!(no_data, before);

        // `Data` présent mais pas un compound.
        let mut bad_data =
            Tag::Compound(vec![("Data".to_string(), Tag::String("nope".to_string()))]);
        let before = bad_data.clone();
        assert!(!patch_level(
            &mut bad_data,
            &LevelEdit {
                difficulty: Some(1),
                ..LevelEdit::default()
            }
        ));
        assert_eq!(bad_data, before);
    }

    #[test]
    fn patch_survives_nbt_roundtrip() {
        let mut root = sample_root();
        let mut game_rules = BTreeMap::new();
        game_rules.insert("doMobSpawning".to_string(), "false".to_string());
        assert!(patch_level(
            &mut root,
            &LevelEdit {
                day_time: Some(18_000),
                raining: Some(true),
                spawn: Some((-3, 80, 4)),
                game_rules,
                ..LevelEdit::default()
            }
        ));

        let bytes = nbt::write(&nbt::Root::new(root.clone()));
        let back = nbt::parse(&bytes).unwrap();
        assert_eq!(back.tag, root);
        assert_eq!(
            back.tag.get("Data").and_then(|d| d.get("DayTime")),
            Some(&Tag::Long(18_000))
        );
    }
}
