//! Ticks planifiés Java décodés (M2, lecture seule).
//!
//! Les chunks importés conservent les listes NBT brutes `block_ticks` et
//! `fluid_ticks` ([`JavaChunkData`]). Ce module en extrait une vue typée et
//! **indépendante du moteur**, sans toucher au planificateur du monde : il se
//! contente de décoder les champs utiles et garde toujours le tag d'origine
//! pour un export lossless.
//!
//! Le format vanilla (1.20.1) d'une entrée est un compound :
//! `i` (String, identifiant), `x`/`y`/`z` (Int, position monde), `t` (Int,
//! **délai restant** en ticks) et `p` (Int, priorité `-3..=3`).
//!
//! `t` est un délai, pas une échéance absolue : `ChunkSerializer.saveTicks`
//! passe le `gameTime` du niveau à `LevelChunkTicks.save(gameTime)`, qui
//! appelle `SavedTick.saveTick(type, pos, (int)(triggerTick - gameTime),
//! priority)` ; au chargement, `SavedTick.unpack(gameTime)` ajoute le délai au
//! `gameTime` courant (`loadTick` lit `t` avec `getInt`). Les anciennes
//! données produites à la main avec un Long sont tolérées.

use mc_anvil::nbt::Tag;

use crate::world::java_chunk::JavaChunkData;

/// Origine d'un tick planifié.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JavaTickKind {
    Block,
    Fluid,
}

/// Tick planifié Java typé.
#[derive(Clone, Debug, PartialEq)]
pub struct JavaTick {
    pub kind: JavaTickKind,
    pub x: i32,
    pub y: i32, // y MONDE (-64..319)
    pub z: i32,
    /// `i` : "minecraft:fire", "minecraft:water"…
    pub id: String,
    /// `t` : délai restant en ticks depuis la sauvegarde
    /// (`triggerTick − gameTime`, comme `SavedTick`).
    pub delay: i64,
    /// `p` : priorité 0..3.
    pub priority: i32,
    /// Compound NBT brut, conservé tel quel.
    pub raw: Tag,
}

/// `t` peut être un Long (format 1.20.1) ou un Int (données anciennes /
/// produites à la main).
fn due_of(tag: &Tag) -> i64 {
    tag.as_i64()
        .or_else(|| tag.as_i32().map(i64::from))
        .unwrap_or(0)
}

fn priority_of(tag: &Tag) -> i32 {
    tag.as_i32()
        .or_else(|| tag.as_i16().map(i32::from))
        .or_else(|| tag.as_i8().map(i32::from))
        .unwrap_or(0)
}

/// Décode une entrée de `block_ticks` / `fluid_ticks`.
///
/// `None` si `i`, `x`, `y` ou `z` manque : l'entrée est alors ignorée sans
/// paniquer. `t` et `p` sont facultatifs (valeurs par défaut `0` / `0`).
fn parse_tick(tag: &Tag, kind: JavaTickKind) -> Option<JavaTick> {
    let id = tag.get("i")?.as_str()?.to_string();
    let x = tag.get("x")?.as_i32()?;
    let y = tag.get("y")?.as_i32()?;
    let z = tag.get("z")?.as_i32()?;

    Some(JavaTick {
        kind,
        x,
        y,
        z,
        id,
        delay: tag.get("t").map(due_of).unwrap_or(0),
        priority: tag.get("p").map(priority_of).unwrap_or(0),
        raw: tag.clone(),
    })
}

/// Décode tous les ticks planifiés d'un chunk : d'abord les ticks de blocs,
/// puis les ticks de fluides, dans l'ordre du NBT.
pub fn parse_ticks(data: &JavaChunkData) -> Vec<JavaTick> {
    let mut out = Vec::with_capacity(data.block_ticks.len() + data.fluid_ticks.len());
    out.extend(
        data.block_ticks
            .iter()
            .filter_map(|tag| parse_tick(tag, JavaTickKind::Block)),
    );
    out.extend(
        data.fluid_ticks
            .iter()
            .filter_map(|tag| parse_tick(tag, JavaTickKind::Fluid)),
    );
    out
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

    /// Décode tous les ticks des régions du monde de test.
    fn corpus_ticks(dir: &std::path::Path) -> Vec<JavaTick> {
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
                out.extend(parse_ticks(&data));
            }
        }
        out
    }

    #[test]
    fn corpus_tick_counts() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let ticks = corpus_ticks(&dir);

        let block = ticks
            .iter()
            .filter(|t| t.kind == JavaTickKind::Block)
            .count();
        let fluid = ticks
            .iter()
            .filter(|t| t.kind == JavaTickKind::Fluid)
            .count();

        assert_eq!(block, 15_194, "ticks de blocs du corpus");
        assert_eq!(fluid, 4_337, "ticks de fluides du corpus");
    }

    #[test]
    fn corpus_first_tick_is_typed() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let ticks = corpus_ticks(&dir);
        let first = ticks
            .first()
            .expect("au moins un tick planifié dans le corpus");

        assert!(first.id.starts_with("minecraft:"), "id = {:?}", first.id);
        assert!(
            (-64..=319).contains(&first.y),
            "y monde hors bornes : {}",
            first.y
        );
        assert!(first.delay >= 0, "délai négatif : {}", first.delay);
        assert!(
            (0..=3).contains(&first.priority),
            "priorité hors 0..3 : {}",
            first.priority
        );
    }

    #[test]
    fn empty_chunk_yields_no_tick() {
        let data = JavaChunkData::default();
        assert!(parse_ticks(&data).is_empty());
    }

    #[test]
    fn accepts_int_due_and_defaults() {
        let data = JavaChunkData {
            block_ticks: vec![
                Tag::Compound(vec![
                    ("i".to_string(), Tag::String("minecraft:fire".into())),
                    ("x".to_string(), Tag::Int(1)),
                    ("y".to_string(), Tag::Int(-60)),
                    ("z".to_string(), Tag::Int(3)),
                    ("t".to_string(), Tag::Int(42)),
                ]),
                Tag::Compound(vec![
                    ("i".to_string(), Tag::String("minecraft:water".into())),
                    ("x".to_string(), Tag::Int(4)),
                    ("y".to_string(), Tag::Int(5)),
                    ("z".to_string(), Tag::Int(6)),
                ]),
                // `i` manquant : ignoré.
                Tag::Compound(vec![("x".to_string(), Tag::Int(7))]),
            ],
            fluid_ticks: vec![Tag::Compound(vec![
                ("i".to_string(), Tag::String("minecraft:lava".into())),
                ("x".to_string(), Tag::Int(8)),
                ("y".to_string(), Tag::Int(9)),
                ("z".to_string(), Tag::Int(10)),
                ("t".to_string(), Tag::Long(7_000)),
                ("p".to_string(), Tag::Int(3)),
            ])],
            ..Default::default()
        };

        let ticks = parse_ticks(&data);
        assert_eq!(ticks.len(), 3);

        assert_eq!(ticks[0].delay, 42);
        assert_eq!(ticks[0].priority, 0);
        assert_eq!(ticks[0].kind, JavaTickKind::Block);

        assert_eq!(ticks[1].id, "minecraft:water");
        assert_eq!(ticks[1].delay, 0);
        assert_eq!(ticks[1].priority, 0);

        assert_eq!(ticks[2].kind, JavaTickKind::Fluid);
        assert_eq!(ticks[2].delay, 7_000);
        assert_eq!(ticks[2].priority, 3);
        assert_eq!(
            ticks[2].raw.get("i").and_then(|t| t.as_str()),
            Some("minecraft:lava")
        );
    }
}
