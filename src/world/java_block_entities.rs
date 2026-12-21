//! Block entities Java décodées (M2, lecture seule).
//!
//! Les chunks importés conservent le NBT brut des block entities
//! ([`JavaChunkData::block_entities`]). Ce module en extrait une vue typée et
//! **indépendante du moteur** : il ne touche pas au registre global des block
//! entities, se contente de décoder les champs utiles et garde toujours le tag
//! d'origine pour un export lossless.
//!
//! Types décodés :
//!   - [`JavaBeKind::Chest`] (`minecraft:chest`, `minecraft:barrel`) ;
//!   - [`JavaBeKind::Spawner`] (`minecraft:mob_spawner`) ;
//!   - [`JavaBeKind::Container`] (`furnace`, `blast_furnace`, `smoker`,
//!     `hopper`, `dispenser`, `dropper`) ;
//!   - [`JavaBeKind::Campfire`] (`minecraft:campfire` / `soul_campfire` :
//!     `Items`, `CookingTimes`, `CookingTotalTimes`) ;
//!   - [`JavaBeKind::BrewingStand`] (`minecraft:brewing_stand` : 5 `Items`,
//!     `BrewTime`, `Fuel`) ;
//!   - [`JavaBeKind::ChiseledBookShelf`], [`JavaBeKind::DecoratedPot`],
//!     [`JavaBeKind::Lectern`], [`JavaBeKind::ShulkerBox`],
//!     [`JavaBeKind::Brushable`], [`JavaBeKind::Skull`],
//!     [`JavaBeKind::Jukebox`], [`JavaBeKind::EnchantingTable`],
//!     [`JavaBeKind::Jigsaw`] et [`JavaBeKind::CommandBlock`].
//!
//! Les autres block entities 1.20.1 (`sign`, `hanging_sign`, `banner`,
//! `beehive`/`bee_nest`, `end_gateway`, `bell`, `beacon`, `conduit`,
//! `structure_block`, `sculk_sensor`/`calibrated_sculk_sensor`,
//! `sculk_shrieker`, `sculk_catalyst`, `comparator`, `daylight_detector`,
//! `piston`, `ender_chest`, `bed`, `end_portal`, `trapped_chest` — ce dernier
//! n'ayant pas été importé comme `ChestState` par le moteur) restent
//! [`JavaBeKind::Other`] avec leur NBT intact : l'import/export Java les relit
//! ou les réémet depuis ce compound brut (`app/java_import.rs`).

use mc_anvil::nbt::Tag;

use crate::world::java_chunk::JavaChunkData;
use crate::world::java_item::{parse_item_stack, parse_items, JavaItemStack};

/// Block entity Java typée.
#[derive(Clone, Debug, PartialEq)]
pub struct JavaBlockEntity {
    /// Position **monde** Java (`x`, `y`, `z` du NBT).
    pub pos: (i32, i32, i32),
    /// Identifiant vanilla complet, ex. `minecraft:mob_spawner`.
    pub id: String,
    /// Vue décodée des champs connus.
    pub kind: JavaBeKind,
    /// Compound NBT brut, conservé tel quel.
    pub raw: Tag,
}

/// Entrée de `SpawnPotentials` d'un générateur Java 1.20.1
/// (`WeightedEntry.Wrapper<SpawnData>` : `{ data: { entity: { id } }, weight }`).
/// Les clés NBT du codec Mojang sont en minuscules (`data`/`weight`) ; les
/// variantes historiques `Data`/`Weight` sont aussi acceptées à la lecture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaSpawnPotential {
    /// `data.entity.id` (ex. `minecraft:zombie`), préfixe conservé.
    pub entity: Option<String>,
    /// Poids Vanilla (`Weight`, >= 0).
    pub weight: i32,
}

/// Champs décodés d'une block entity Java.
#[derive(Clone, Debug, PartialEq)]
pub enum JavaBeKind {
    /// Coffre ou tonneau : inventaire éventuel + table de butin.
    Chest {
        items: Vec<JavaItemStack>,
        loot_table: Option<String>,
    },
    /// Générateur de monstres.
    Spawner {
        /// `SpawnData.entity.id`, préfixe `minecraft:` conservé.
        entity: Option<String>,
        /// Liste `SpawnPotentials` (vide si clé absente ou liste vide).
        potentials: Vec<JavaSpawnPotential>,
        spawn_delay: i32,
        min_spawn_delay: i32,
        max_spawn_delay: i32,
        spawn_count: i32,
        max_nearby_entities: i32,
        required_player_range: i32,
        spawn_range: i32,
    },
    /// Conteneur à inventaire simple (four, hopper, distributeur…).
    Container { items: Vec<JavaItemStack> },
    /// Feu de camp (`CampfireBlockEntity`, `minecraft:campfire` ou
    /// `minecraft:soul_campfire`) : `Items` (4 slots), `CookingTimes` et
    /// `CookingTotalTimes`. Vanilla écrit ces deux tableaux en `IntArray`
    /// (`putIntArray`) ; un `List` d'Int est toléré à la lecture.
    Campfire {
        items: Vec<JavaItemStack>,
        cooking_times: Vec<i32>,
        cooking_total_times: Vec<i32>,
    },
    /// Alambic (`BrewingStandBlockEntity`) : `Items` (5 slots : `0..=2`
    /// fioles, `3` ingrédient, `4` carburant), `BrewTime` (Short) et `Fuel`
    /// (Byte).
    BrewingStand {
        items: Vec<JavaItemStack>,
        brew_time: i32,
        fuel: i32,
    },
    /// Bibliothèque sculptée : 6 livres + `last_interacted_slot`.
    ChiseledBookShelf {
        items: Vec<JavaItemStack>,
        last_interacted_slot: i32,
    },
    /// Pot décoré : liste NBT `sherds` brute (ordre back, left, right, front).
    DecoratedPot { sherds: Vec<String> },
    /// Bureau de lecture : compound `Book` (pile Java complète, `tag` inclus)
    /// et page courante `Page`.
    Lectern {
        book: Option<JavaItemStack>,
        page: i32,
    },
    /// Boîte de shulker (toutes variantes de couleur partagent l'id Java
    /// `minecraft:shulker_box`) : `Items` (27 slots), `LootTable` et
    /// `CustomName` (composant JSON 1.20).
    ShulkerBox {
        items: Vec<JavaItemStack>,
        loot_table: Option<String>,
        custom_name: Option<String>,
    },
    /// Bloc suspect à brosser (`BrushableBlockEntity`) : `LootTable`,
    /// `LootTableSeed`, `item` (ignoré si `LootTable` présent, comme
    /// `load` Vanilla) et `hit_direction` (ordinal `Direction` 0..=5).
    Brushable {
        loot_table: Option<String>,
        loot_table_seed: i64,
        item: Option<JavaItemStack>,
        hit_direction: Option<u8>,
    },
    /// Crâne ou tête (`SkullBlockEntity`, id Java `minecraft:skull`) :
    /// `SkullOwner` (compound GameProfile ou legacy `ExtraType` normalisé) et
    /// `note_block_sound`.
    Skull {
        owner: Option<Tag>,
        note_block_sound: Option<String>,
    },
    /// Juke-box (`JukeboxBlockEntity`) : disque `RecordItem`, `IsPlaying`,
    /// `RecordStartTick` et `TickCount`.
    Jukebox {
        record: Option<JavaItemStack>,
        is_playing: bool,
        record_started_tick: i64,
        tick_count: i64,
    },
    /// Table d'enchantement (`EnchantmentTableBlockEntity`) : `CustomName`
    /// (composant JSON 1.20) ; l'animation du livre est cliente et non
    /// persistée.
    EnchantingTable { custom_name: Option<String> },
    /// Bloc jigsaw (`JigsawBlockEntity`, id Java `minecraft:jigsaw`) :
    /// `name`, `target`, `pool`, `final_state` et `joint`.
    Jigsaw {
        name: Option<String>,
        target: Option<String>,
        pool: Option<String>,
        final_state: Option<String>,
        joint: Option<String>,
    },
    /// Bloc de commande (`CommandBlockEntity` : impulse, chaîne ou
    /// répétition) : champs `BaseCommandBlock` + `powered`/`conditionMet`/
    /// `auto`.
    CommandBlock {
        command: Option<String>,
        success_count: i32,
        custom_name: Option<String>,
        track_output: Option<bool>,
        last_output: Option<String>,
        update_last_execution: Option<bool>,
        last_execution: i64,
        powered: bool,
        condition_met: Option<bool>,
        auto: bool,
    },
    /// Tout le reste : NBT brut uniquement.
    Other,
}

/// Lit un entier NBT en acceptant `Byte`, `Short` et `Int` (Vanilla mélange
/// les trois selon les versions et les champs).
fn tag_i32(tag: &Tag) -> Option<i32> {
    tag.as_i32()
        .or_else(|| tag.as_i16().map(i32::from))
        .or_else(|| tag.as_i8().map(i32::from))
}

fn int_field(tag: &Tag, key: &str, default: i32) -> i32 {
    tag.get(key).and_then(tag_i32).unwrap_or(default)
}

fn items_of(tag: &Tag) -> Vec<JavaItemStack> {
    tag.get("Items")
        .and_then(|t| t.as_list())
        .map(parse_items)
        .unwrap_or_default()
}

/// Tableau d'entiers NBT : `IntArray` (forme Vanilla `putIntArray`) ou
/// `List` d'entiers (tolérance des outils/anciennes écritures).
fn ints_of(tag: &Tag, key: &str) -> Vec<i32> {
    match tag.get(key) {
        Some(Tag::IntArray(values)) => values.clone(),
        Some(Tag::List { items, .. }) => items.iter().filter_map(tag_i32).collect(),
        _ => Vec::new(),
    }
}

fn loot_table_of(tag: &Tag) -> Option<String> {
    tag.get("LootTable")
        .and_then(|t| t.as_str())
        .map(str::to_string)
}

fn tag_bool(tag: &Tag) -> Option<bool> {
    tag.as_i8()
        .map(|v| v != 0)
        .or_else(|| tag.as_i32().map(|v| v != 0))
}

fn tag_i64(tag: &Tag) -> Option<i64> {
    tag.as_i64()
        .or_else(|| tag.as_i32().map(i64::from))
        .or_else(|| tag.as_i16().map(i64::from))
        .or_else(|| tag.as_i8().map(i64::from))
}

/// Liste NBT de chaînes (`sherds` d'un pot décoré).
fn strings_of(tag: &Tag, key: &str) -> Vec<String> {
    tag.get(key)
        .and_then(|t| t.as_list())
        .map(|items| {
            items
                .iter()
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `entity.id` d'une `SpawnData` (`{ entity: { id: "minecraft:…" } }`).
fn spawn_data_entity_id(spawn_data: &Tag) -> Option<String> {
    spawn_data
        .get("entity")
        .and_then(|entity| entity.get("id"))
        .and_then(|id| id.as_str())
        .map(str::to_string)
}

/// Décode la liste `SpawnPotentials` (`[{ data: {...}, weight: N }, …]`).
/// Tolère les clés capitalisées `Data`/`Weight` (formats antérieurs). Les
/// entrées sans compound `data` exploitable sont ignorées.
fn parse_spawn_potentials(tag: &Tag) -> Vec<JavaSpawnPotential> {
    tag.get("SpawnPotentials")
        .and_then(|t| t.as_list())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let data = item.get("data").or_else(|| item.get("Data"))?;
                    let weight = item
                        .get("weight")
                        .or_else(|| item.get("Weight"))
                        .and_then(tag_i32)
                        .unwrap_or(1)
                        .max(0);
                    Some(JavaSpawnPotential {
                        entity: spawn_data_entity_id(data),
                        weight,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_spawner(tag: &Tag) -> JavaBeKind {
    let entity = tag
        .get("SpawnData")
        .and_then(spawn_data_entity_id);

    JavaBeKind::Spawner {
        entity,
        potentials: parse_spawn_potentials(tag),
        spawn_delay: int_field(tag, "Delay", 20),
        min_spawn_delay: int_field(tag, "MinSpawnDelay", 200),
        max_spawn_delay: int_field(tag, "MaxSpawnDelay", 800),
        spawn_count: int_field(tag, "SpawnCount", 4),
        max_nearby_entities: int_field(tag, "MaxNearbyEntities", 6),
        required_player_range: int_field(tag, "RequiredPlayerRange", 16),
        spawn_range: int_field(tag, "SpawnRange", 4),
    }
}

/// Décode une block entity brute. `None` si `id`, `x`, `y` ou `z` manque.
pub fn parse_block_entity(tag: &Tag) -> Option<JavaBlockEntity> {
    let id = tag.get("id")?.as_str()?.to_string();
    let x = tag.get("x")?.as_i32()?;
    let y = tag.get("y")?.as_i32()?;
    let z = tag.get("z")?.as_i32()?;

    let kind = match id.as_str() {
        "minecraft:chest" | "minecraft:barrel" => JavaBeKind::Chest {
            items: items_of(tag),
            loot_table: loot_table_of(tag),
        },
        "minecraft:mob_spawner" => parse_spawner(tag),
        "minecraft:campfire" | "minecraft:soul_campfire" => JavaBeKind::Campfire {
            items: items_of(tag),
            cooking_times: ints_of(tag, "CookingTimes"),
            cooking_total_times: ints_of(tag, "CookingTotalTimes"),
        },
        "minecraft:brewing_stand" => JavaBeKind::BrewingStand {
            items: items_of(tag),
            brew_time: int_field(tag, "BrewTime", 0),
            fuel: int_field(tag, "Fuel", 0),
        },
        "minecraft:chiseled_bookshelf" => JavaBeKind::ChiseledBookShelf {
            items: items_of(tag),
            last_interacted_slot: int_field(tag, "last_interacted_slot", -1),
        },
        "minecraft:decorated_pot" => JavaBeKind::DecoratedPot {
            sherds: strings_of(tag, "sherds"),
        },
        "minecraft:lectern" => JavaBeKind::Lectern {
            book: tag.get("Book").and_then(parse_item_stack),
            page: int_field(tag, "Page", 0),
        },
        "minecraft:shulker_box" => JavaBeKind::ShulkerBox {
            items: items_of(tag),
            loot_table: loot_table_of(tag),
            custom_name: tag
                .get("CustomName")
                .and_then(|t| t.as_str())
                .map(crate::minecraft_data::component_plain_text),
        },
        "minecraft:brushable_block" => {
            let loot_table = loot_table_of(tag);
            // `BrushableBlockEntity.load` : `tryLoadLootTable` l'emporte et
            // `item` n'est lu que si aucune `LootTable` n'est présente.
            let item = if loot_table.is_none() {
                tag.get("item").and_then(parse_item_stack)
            } else {
                None
            };
            let hit_direction = tag
                .get("hit_direction")
                .and_then(tag_i32)
                .and_then(|v| u8::try_from(v).ok())
                .filter(|&v| v < 6);
            JavaBeKind::Brushable {
                loot_table,
                loot_table_seed: tag
                    .get("LootTableSeed")
                    .and_then(tag_i64)
                    .unwrap_or(0),
                item,
                hit_direction,
            }
        }
        "minecraft:skull" => {
            let state = crate::world::block_entity::skull::SkullState::from_nbt(tag);
            JavaBeKind::Skull {
                owner: state.owner,
                note_block_sound: state.note_block_sound,
            }
        }
        "minecraft:jukebox" => JavaBeKind::Jukebox {
            record: tag.get("RecordItem").and_then(parse_item_stack),
            is_playing: tag.get("IsPlaying").and_then(tag_bool).unwrap_or(false),
            record_started_tick: tag
                .get("RecordStartTick")
                .and_then(tag_i64)
                .unwrap_or(0),
            tick_count: tag.get("TickCount").and_then(tag_i64).unwrap_or(0),
        },
        "minecraft:enchanting_table" => JavaBeKind::EnchantingTable {
            custom_name: tag
                .get("CustomName")
                .and_then(|t| t.as_str())
                .map(crate::minecraft_data::component_plain_text),
        },
        "minecraft:jigsaw" => JavaBeKind::Jigsaw {
            name: tag.get("name").and_then(|t| t.as_str()).map(str::to_string),
            target: tag
                .get("target")
                .and_then(|t| t.as_str())
                .map(str::to_string),
            pool: tag.get("pool").and_then(|t| t.as_str()).map(str::to_string),
            final_state: tag
                .get("final_state")
                .and_then(|t| t.as_str())
                .map(str::to_string),
            joint: tag
                .get("joint")
                .and_then(|t| t.as_str())
                .map(str::to_string),
        },
        "minecraft:command_block"
        | "minecraft:chain_command_block"
        | "minecraft:repeating_command_block" => JavaBeKind::CommandBlock {
            command: tag
                .get("Command")
                .and_then(|t| t.as_str())
                .map(str::to_string),
            success_count: int_field(tag, "SuccessCount", 0),
            custom_name: tag
                .get("CustomName")
                .and_then(|t| t.as_str())
                .map(crate::minecraft_data::component_plain_text)
                .filter(|name| name != "@"),
            track_output: tag.get("TrackOutput").and_then(tag_bool),
            last_output: tag
                .get("LastOutput")
                .and_then(|t| t.as_str())
                .map(crate::minecraft_data::component_plain_text),
            update_last_execution: tag
                .get("UpdateLastExecution")
                .and_then(tag_bool),
            last_execution: tag.get("LastExecution").and_then(tag_i64).unwrap_or(-1),
            powered: tag.get("powered").and_then(tag_bool).unwrap_or(false),
            condition_met: tag.get("conditionMet").and_then(tag_bool),
            auto: tag.get("auto").and_then(tag_bool).unwrap_or(false),
        },
        "minecraft:furnace"
        | "minecraft:blast_furnace"
        | "minecraft:smoker"
        | "minecraft:hopper"
        | "minecraft:dispenser"
        | "minecraft:dropper" => JavaBeKind::Container {
            items: items_of(tag),
        },
        // ender_chest, signs, banners, campfires…
        _ => JavaBeKind::Other,
    };

    Some(JavaBlockEntity {
        pos: (x, y, z),
        id,
        kind,
        raw: tag.clone(),
    })
}

/// Décode toutes les block entities d'un chunk. Les entrées invalides (sans
/// `id` ou sans coordonnées) sont ignorées sans paniquer.
pub fn parse_block_entities(data: &JavaChunkData) -> Vec<JavaBlockEntity> {
    data.block_entities
        .iter()
        .filter_map(parse_block_entity)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::PathBuf;

    use mc_anvil::region::RegionFile;

    use crate::world::java_chunk::JavaChunkSource;

    fn corpus_dir() -> Option<PathBuf> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_worlds")
            .join("Minecraft_Rust");
        if dir.join("level.dat").is_file() {
            Some(dir)
        } else {
            None
        }
    }

    /// Décode toutes les block entities des régions du monde de test.
    fn corpus_block_entities(dir: &std::path::Path) -> Vec<JavaBlockEntity> {
        let region_dir = dir.join("region");
        let Ok(entries) = std::fs::read_dir(&region_dir) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().map(|e| e == "mca").unwrap_or(false))
            .collect();
        paths.sort();

        let mut out = Vec::new();
        for path in paths {
            let Ok(region) = RegionFile::open(&path) else {
                continue;
            };
            let Ok(records) = region.read_all() else {
                continue;
            };
            for record in records {
                let data = JavaChunkData::from_root(&record.nbt.tag, JavaChunkSource::default());
                out.extend(parse_block_entities(&data));
            }
        }
        out
    }

    #[test]
    fn corpus_block_entities_are_typed() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let entities = corpus_block_entities(&dir);

        let spawners = entities
            .iter()
            .filter(|e| matches!(e.kind, JavaBeKind::Spawner { .. }))
            .count();
        let chests = entities
            .iter()
            .filter(|e| matches!(e.kind, JavaBeKind::Chest { .. }))
            .count();
        let brushables = entities
            .iter()
            .filter(|e| matches!(e.kind, JavaBeKind::Brushable { .. }))
            .count();
        let others = entities
            .iter()
            .filter(|e| e.kind == JavaBeKind::Other)
            .count();

        assert_eq!(entities.len(), 215, "block entities du corpus");
        assert_eq!(spawners, 58, "spawners");
        assert_eq!(chests, 45, "coffres");
        assert_eq!(brushables, 112, "blocs suspects (brushable_block)");
        assert_eq!(others, 0, "aucun autre type dans le corpus");
    }

    #[test]
    fn corpus_spawner_has_entity() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let entities = corpus_block_entities(&dir);
        let spawner = entities
            .iter()
            .find(|e| e.pos == (-40, -28, -303) && e.id == "minecraft:mob_spawner")
            .expect("spawner à (-40,-28,-303)");
        match &spawner.kind {
            JavaBeKind::Spawner { entity, .. } => {
                assert_eq!(entity.as_deref(), Some("minecraft:cave_spider"));
            }
            other => panic!("spawner attendu, obtenu {other:?}"),
        }
    }

    #[test]
    fn corpus_chest_keeps_loot_table() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let entities = corpus_block_entities(&dir);
        let loot = entities.iter().filter_map(|e| match &e.kind {
            JavaBeKind::Chest { loot_table, .. } => loot_table.as_deref(),
            _ => None,
        });
        assert!(
            loot.into_iter().any(|table| table.contains("chests/")),
            "au moins un coffre doit conserver sa LootTable brute"
        );
    }

    #[test]
    fn corpus_brushable_block_is_typed_with_raw_loot() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let entities = corpus_block_entities(&dir);
        let brushable = entities
            .iter()
            .find(|e| e.id == "minecraft:brushable_block")
            .expect("brushable_block du corpus");
        match &brushable.kind {
            JavaBeKind::Brushable { loot_table, .. } => {
                assert!(loot_table.is_some(), "LootTable décodée");
            }
            other => panic!("brushable typé attendu, obtenu {other:?}"),
        }
        assert!(
            brushable
                .raw
                .get("LootTable")
                .and_then(|t| t.as_str())
                .is_some(),
            "le NBT brut doit conserver LootTable"
        );
    }

    #[test]
    fn brushable_parse_item_seed_hit_direction_et_champs_inconnus() {
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brushable_block".into()),
            ),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            ("LootTable".to_string(), Tag::String("minecraft:archaeology/desert_pyramid".into())),
            ("LootTableSeed".to_string(), Tag::Long(1234567890123)),
            ("hit_direction".to_string(), Tag::Int(4)),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let be = parse_block_entity(&raw).expect("brushable");
        match &be.kind {
            JavaBeKind::Brushable {
                loot_table,
                loot_table_seed,
                item,
                hit_direction,
            } => {
                assert_eq!(loot_table.as_deref(), Some("minecraft:archaeology/desert_pyramid"));
                assert_eq!(*loot_table_seed, 1234567890123);
                assert!(item.is_none());
                assert_eq!(*hit_direction, Some(4));
            }
            other => panic!("brushable attendu, obtenu {other:?}"),
        }
        assert_eq!(
            be.raw.get("UnknownKeep").and_then(|t| t.as_str()),
            Some("ok"),
            "champs inconnus conservés dans le NBT brut"
        );

        // Sans LootTable : `item` est lu ; une `LootTable` rend `item` ignoré.
        let with_item = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brushable_block".into()),
            ),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            (
                "item".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:diamond".into())),
                    ("Count".to_string(), Tag::Byte(1)),
                ]),
            ),
        ]);
        match parse_block_entity(&with_item).unwrap().kind {
            JavaBeKind::Brushable { item, loot_table, .. } => {
                assert!(loot_table.is_none());
                let item = item.expect("item");
                assert_eq!(item.id, "minecraft:diamond");
                assert_eq!(item.count, 1);
            }
            other => panic!("brushable attendu, obtenu {other:?}"),
        }
        let both = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brushable_block".into()),
            ),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            ("LootTable".to_string(), Tag::String("minecraft:archaeology/desert_well".into())),
            (
                "item".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:diamond".into())),
                    ("Count".to_string(), Tag::Byte(1)),
                ]),
            ),
        ]);
        match parse_block_entity(&both).unwrap().kind {
            JavaBeKind::Brushable { item, loot_table, .. } => {
                assert!(loot_table.is_some());
                assert!(item.is_none(), "LootTable prime sur item (load Vanilla)");
            }
            other => panic!("brushable attendu, obtenu {other:?}"),
        }
    }

    #[test]
    fn chiseled_bookshelf_and_pot_are_typed() {
        let bookshelf = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:chiseled_bookshelf".into())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            ("last_interacted_slot".to_string(), Tag::Int(4)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(4)),
                        ("id".to_string(), Tag::String("minecraft:book".into())),
                        ("Count".to_string(), Tag::Byte(1)),
                    ])],
                },
            ),
        ]);
        let be = parse_block_entity(&bookshelf).expect("bibliothèque");
        match be.kind {
            JavaBeKind::ChiseledBookShelf {
                items,
                last_interacted_slot,
            } => {
                assert_eq!(last_interacted_slot, 4);
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].slot, 4);
            }
            other => panic!("bibliothèque attendue, obtenu {other:?}"),
        }

        let pot = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:decorated_pot".into())),
            ("x".to_string(), Tag::Int(4)),
            ("y".to_string(), Tag::Int(5)),
            ("z".to_string(), Tag::Int(6)),
            (
                "sherds".to_string(),
                Tag::List {
                    elem_type: 8,
                    items: vec![
                        Tag::String("minecraft:heart_pottery_sherd".into()),
                        Tag::String("minecraft:brick".into()),
                        Tag::String("minecraft:skull_pottery_sherd".into()),
                        Tag::String("minecraft:brick".into()),
                    ],
                },
            ),
        ]);
        let be = parse_block_entity(&pot).expect("pot");
        assert_eq!(
            be.kind,
            JavaBeKind::DecoratedPot {
                sherds: vec![
                    "minecraft:heart_pottery_sherd".into(),
                    "minecraft:brick".into(),
                    "minecraft:skull_pottery_sherd".into(),
                    "minecraft:brick".into(),
                ],
            }
        );
    }

    #[test]
    fn lectern_est_type_avec_livre_et_page() {
        let mut book = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:written_book".into())),
            ("Count".to_string(), Tag::Byte(1)),
        ]);
        let mut book_tag = Tag::Compound(Vec::new());
        book_tag.set(
            "pages",
            Tag::List {
                elem_type: 8,
                items: vec![Tag::String("bonjour".into())],
            },
        );
        book_tag.set("title", Tag::String("Titre".into()));
        book_tag.set("author", Tag::String("Steve".into()));
        book.set("tag", book_tag);
        let tag = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:lectern".into())),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(3)),
            ("z".to_string(), Tag::Int(4)),
            ("Book".to_string(), book),
            ("Page".to_string(), Tag::Int(1)),
        ]);
        let be = parse_block_entity(&tag).expect("bureau");
        match be.kind {
            JavaBeKind::Lectern { book, page } => {
                assert_eq!(page, 1);
                let book = book.expect("livre");
                assert_eq!(book.id, "minecraft:written_book");
                assert_eq!(book.count, 1);
                assert_eq!(
                    book.raw
                        .get("tag")
                        .and_then(|t| t.get("title"))
                        .and_then(Tag::as_str),
                    Some("Titre")
                );
            }
            other => panic!("bureau attendu, obtenu {other:?}"),
        }
    }

    #[test]
    fn invalid_entries_are_skipped() {
        let data = JavaChunkData {
            block_entities: vec![
                Tag::Compound(Vec::new()),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:chest".into())),
                    ("x".to_string(), Tag::Int(1)),
                    ("y".to_string(), Tag::Int(2)),
                    // `z` manquant : doit être ignoré.
                ]),
                Tag::Compound(vec![
                    ("x".to_string(), Tag::Int(1)),
                    ("y".to_string(), Tag::Int(2)),
                    ("z".to_string(), Tag::Int(3)),
                    // `id` manquant : doit être ignoré.
                ]),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:chest".into())),
                    ("x".to_string(), Tag::Int(4)),
                    ("y".to_string(), Tag::Int(5)),
                    ("z".to_string(), Tag::Int(6)),
                    (
                        "LootTable".to_string(),
                        Tag::String("minecraft:chests/simple_dungeon".into()),
                    ),
                ]),
            ],
            ..Default::default()
        };

        let parsed = parse_block_entities(&data);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].pos, (4, 5, 6));
        assert_eq!(
            parsed[0].kind,
            JavaBeKind::Chest {
                items: Vec::new(),
                loot_table: Some("minecraft:chests/simple_dungeon".into()),
            }
        );
    }

    /// Feu de camp : `CookingTimes`/`CookingTotalTimes` en `IntArray`
    /// (Vanilla `putIntArray`) ou `List` d'Int (tolérance), `Items` et champs
    /// inconnus conservés dans le NBT brut.
    #[test]
    fn campfire_parse_times_et_items() {
        let tag = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:campfire".into())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(0)),
                        ("id".to_string(), Tag::String("minecraft:beef".into())),
                        ("Count".to_string(), Tag::Byte(2)),
                    ])],
                },
            ),
            ("CookingTimes".to_string(), Tag::IntArray(vec![11, 22, 33, 44])),
            (
                "CookingTotalTimes".to_string(),
                Tag::List {
                    elem_type: 3,
                    items: vec![Tag::Int(600), Tag::Int(300)],
                },
            ),
            ("Keep".to_string(), Tag::String("oui".into())),
        ]);
        let be = parse_block_entity(&tag).expect("campfire");
        match be.kind {
            JavaBeKind::Campfire {
                items,
                cooking_times,
                cooking_total_times,
            } => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].id, "minecraft:beef");
                assert_eq!(cooking_times, vec![11, 22, 33, 44]);
                assert_eq!(cooking_total_times, vec![600, 300]);
            }
            other => panic!("campfire attendu, obtenu {other:?}"),
        }
        assert_eq!(be.raw.get("Keep").and_then(Tag::as_str), Some("oui"));

        let soul = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:soul_campfire".into())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
        ]);
        assert!(matches!(
            parse_block_entity(&soul).expect("soul campfire").kind,
            JavaBeKind::Campfire { .. }
        ));
    }

    /// Alambic : 5 `Items`, `BrewTime` (Short) et `Fuel` (Byte) décodés,
    /// `Damage`/tag brut conservés par `JavaItemStack`.
    #[test]
    fn brewing_stand_parse_champs() {
        let tag = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brewing_stand".into()),
            ),
            ("x".to_string(), Tag::Int(4)),
            ("y".to_string(), Tag::Int(5)),
            ("z".to_string(), Tag::Int(6)),
            ("BrewTime".to_string(), Tag::Short(123)),
            ("Fuel".to_string(), Tag::Byte(7)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![
                            ("Slot".to_string(), Tag::Byte(0)),
                            ("id".to_string(), Tag::String("minecraft:potion".into())),
                            ("Count".to_string(), Tag::Byte(1)),
                            (
                                "tag".to_string(),
                                Tag::Compound(vec![(
                                    "Potion".to_string(),
                                    Tag::String("minecraft:strong_swiftness".into()),
                                )]),
                            ),
                        ]),
                        Tag::Compound(vec![
                            ("Slot".to_string(), Tag::Byte(4)),
                            (
                                "id".to_string(),
                                Tag::String("minecraft:blaze_powder".into()),
                            ),
                            ("Count".to_string(), Tag::Byte(2)),
                        ]),
                    ],
                },
            ),
        ]);
        let be = parse_block_entity(&tag).expect("brewing_stand");
        match be.kind {
            JavaBeKind::BrewingStand {
                items,
                brew_time,
                fuel,
            } => {
                assert_eq!(brew_time, 123);
                assert_eq!(fuel, 7);
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].raw, tag.get("Items").unwrap().as_list().unwrap()[0]);
            }
            other => panic!("brewing_stand attendu, obtenu {other:?}"),
        }
    }

    /// `SpawnPotentials` d'un générateur : clés codec 1.20.1
    /// (`data`/`weight`) et variantes capitalisées, entrée sans id.
    #[test]
    fn spawner_spawn_potentials_are_parsed() {
        let tag = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:mob_spawner".into())),
            ("x".to_string(), Tag::Int(1)),
            ("y".to_string(), Tag::Int(2)),
            ("z".to_string(), Tag::Int(3)),
            (
                "SpawnData".to_string(),
                Tag::Compound(vec![(
                    "entity".to_string(),
                    Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("minecraft:zombie".into()),
                    )]),
                )]),
            ),
            (
                "SpawnPotentials".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![
                            (
                                "data".to_string(),
                                Tag::Compound(vec![(
                                    "entity".to_string(),
                                    Tag::Compound(vec![(
                                        "id".to_string(),
                                        Tag::String("minecraft:skeleton".into()),
                                    )]),
                                )]),
                            ),
                            ("weight".to_string(), Tag::Int(3)),
                        ]),
                        Tag::Compound(vec![
                            (
                                "Data".to_string(),
                                Tag::Compound(vec![(
                                    "entity".to_string(),
                                    Tag::Compound(vec![(
                                        "id".to_string(),
                                        Tag::String("minecraft:cave_spider".into()),
                                    )]),
                                )]),
                            ),
                            ("Weight".to_string(), Tag::Int(2)),
                        ]),
                        // `data` sans id : entrée conservée avec entity = None.
                        Tag::Compound(vec![
                            ("data".to_string(), Tag::Compound(vec![])),
                            ("weight".to_string(), Tag::Int(1)),
                        ]),
                    ],
                },
            ),
        ]);
        let be = parse_block_entity(&tag).expect("spawner");
        match be.kind {
            JavaBeKind::Spawner {
                entity, potentials, ..
            } => {
                assert_eq!(entity.as_deref(), Some("minecraft:zombie"));
                assert_eq!(
                    potentials,
                    vec![
                        JavaSpawnPotential {
                            entity: Some("minecraft:skeleton".into()),
                            weight: 3,
                        },
                        JavaSpawnPotential {
                            entity: Some("minecraft:cave_spider".into()),
                            weight: 2,
                        },
                        JavaSpawnPotential {
                            entity: None,
                            weight: 1,
                        },
                    ]
                );
            }
            other => panic!("spawner attendu, obtenu {other:?}"),
        }
    }
}
