//! Câblage runtime des modules Java **lecture seule** (M2).
//!
//! Les modules `java_ticks` et `java_biomes` décodent les données Anvil brutes
//! conservées par [`JavaChunkData`] (via [`crate::world::chunk::Chunk::java_data`]). Ce module est le
//! seul point où ces vues typées rencontrent le **moteur** :
//!
//! 1. [`schedule_java_ticks`] convertit les ticks planifiés Java
//!    (`block_ticks` / `fluid_ticks`) en entrées de la file unifiée du monde
//!    ([`World::ticks`]) — blocs via [`World::schedule_block_tick`], fluides via
//!    [`World::schedule_fluid_tick`]. Aucun monde natif n'est touché : la
//!    fonction ne fait rien si [`World::java_world`] est `None`, et chaque chunk
//!    doit porter des données Java (`java_data()`).
//! 2. [`chunk_biomes`] / [`dominant_biome`] exposent les biomes décodés sans
//!    toucher au stockage du `Chunk` ni au mesher (hors périmètre M2).
//!
//! ## Horloge du monde
//!
//! Le champ NBT `t` de `SavedTick` est un **délai restant** en ticks
//! (`triggerTick − gameTime` à la sauvegarde, cf. `java_ticks`) : il est
//! planifié tel quel dans la file unifiée ([`World::ticks`]) à partir de son
//! horloge courante (`TickScheduler::schedule` ajoute `delay` à `now`), comme
//! `SavedTick.unpack(gameTime)` au chargement Vanilla. Aucune horloge de
//! `day_time` n'est nécessaire ; les ticks échus dans la sauvegarde (délai
//! négatif ou nul) sont servis au prochain tick moteur.

use std::collections::{HashMap, HashSet};

use crate::world::fluid::FluidKind;
use crate::world::java_biomes::{self, JavaBiomeSection};
use crate::world::java_chunk::JavaChunkData;
use crate::world::java_ticks::{self, JavaTick, JavaTickKind};
use crate::world::tick::TickPriority;
use crate::world::world::World;

/// Statistiques de [`schedule_java_ticks`] (diagnostic/tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JavaScheduleStats {
    /// Entrées acceptées par la file unifiée.
    pub scheduled: usize,
    /// Parmi elles, ticks de blocs.
    pub block: usize,
    /// Parmi elles, ticks de fluides.
    pub fluid: usize,
    /// Id inconnu du registre Prismarine (et bloc au sol illisible) : ignorés.
    pub skipped_unknown: usize,
    /// `(position, nature)` dupliqué (Java autorise les doublons, pas la file).
    pub skipped_duplicate: usize,
}

/// Biomes décodés d'un chunk (passthrough typé de
/// [`crate::world::java_biomes::parse_biomes`], pour éviter aux appelants
/// moteur de dépendre directement du module de décodage).
pub fn chunk_biomes(data: &JavaChunkData) -> Vec<JavaBiomeSection> {
    java_biomes::parse_biomes(data)
}

/// Biome **dominant** d'un chunk : clé de palette la plus fréquente sur les
/// 64 valeurs de chaque section décodée (volume 3D complet). `None` si le chunk
/// n'a aucune section de biome. Égalité de fréquence : la clé
/// lexicographiquement la plus petite gagne (déterminisme).
pub fn dominant_biome(data: &JavaChunkData) -> Option<String> {
    let sections = chunk_biomes(data);
    let mut counts: HashMap<&str, u64> = HashMap::new();
    for section in &sections {
        for &value in &section.values {
            if let Some(name) = section.palette.get(value as usize) {
                *counts.entry(name.as_str()).or_insert(0) += 1;
            }
        }
    }
    counts
        .into_iter()
        // Fréquence décroissante ; à égalité, nom croissant (le plus petit
        // devient le maximum du comparateur).
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(name, _)| name.to_string())
}

/// `minecraft:water` → [`FluidKind`] ; `None` pour tout autre id. Tolère le
/// nom sans préfixe et les anciens ids `flowing_*` (données < 1.13).
fn fluid_kind_of(id: &str) -> Option<FluidKind> {
    let name = id.strip_prefix("minecraft:").unwrap_or(id);
    match name {
        "water" | "flowing_water" => Some(FluidKind::Water),
        "lava" | "flowing_lava" => Some(FluidKind::Lava),
        _ => None,
    }
}

/// Résout l'id de bloc Prismarine d'un id Java (`minecraft:fire` → `fire`).
/// `None` si le registre ne connaît pas le nom (ou n'est pas chargé).
fn block_id_of(id: &str) -> Option<u16> {
    let name = id.strip_prefix("minecraft:").unwrap_or(id);
    crate::minecraft_data::id_by_name(name)
}

/// Délai moteur d'un tick Java (`t` est déjà un délai restant en ticks).
/// Borné à `0..=i32::MAX` : un tick échu est servi au prochain tick.
fn delay_of(delay: i64) -> u32 {
    delay.clamp(0, i32::MAX as i64) as u32
}

/// Priorité moteur d'un tick Java. Le champ `p` est la valeur Vanilla
/// `TickPriority.getValue()` (`-3..=3`) ; le moteur ne modélise que
/// [`TickPriority::High`] (`-1`) et [`TickPriority::Normal`] (`0`) : les
/// priorités négatives (`EXTREMELY_HIGH`/`VERY_HIGH`/`HIGH`) passent en
/// `High`, les positives (`LOW`…) en `Normal` (écart documenté).
fn priority_of(java_priority: i32) -> TickPriority {
    if java_priority < 0 {
        TickPriority::High
    } else {
        TickPriority::Normal
    }
}

/// Position **moteur** d'un tick Java : `y_local = y_vanilla − min_y`
/// (`Dimension::to_local_y` : +64 en Overworld, identique dans le Nether et
/// l'End où `min_y = 0`). Le NBT `block_ticks`/`fluid_ticks` stocke le Y
/// monde, comme les entités.
fn engine_tick_pos(tick: &JavaTick, dimension: crate::world::gen::dimension::Dimension) -> (i32, i32, i32) {
    (tick.x, dimension.to_local_y(tick.y), tick.z)
}

/// Planifie les ticks Java de **tous les chunks Java chargés** du monde.
///
/// Sans effet (statistiques nulles) si `world.java_world` est `None` : les
/// mondes natifs/générés sont strictement inchangés. Ne lit que les chunks
/// portant [`JavaChunkData`] ; les chunks générés à la bordure (données Java
/// absentes) sont ignorés.
///
/// Déduplication `(position, nature)` : Java autorise plusieurs ticks à la même
/// position, la file unifiée du moteur non (elle déduplique par
/// `(position, kind)`). Les échéances identiques gardent la **première**
/// rencontrée dans l'ordre trié des chunks.
pub fn schedule_java_ticks(world: &mut World) -> JavaScheduleStats {
    let mut stats = JavaScheduleStats::default();
    if world.java_world.is_none() {
        return stats;
    }

    // Collecte déterministe des ticks (clés de chunks triées) puis
    // planification : les verrous de chunk sont relâchés entre les deux phases.
    let mut keys: Vec<_> = world.chunks.keys().copied().collect();
    keys.sort_unstable();
    let mut seen: HashSet<((i32, i32, i32), bool)> = HashSet::new();
    let mut ticks: Vec<JavaTick> = Vec::new();
    for key in keys {
        let Some(arc) = world.chunks.get(&key).cloned() else {
            continue;
        };
        let Ok(guard) = arc.lock() else { continue };
        let Some(data) = guard.java_data() else {
            continue;
        };
        for tick in java_ticks::parse_ticks(data) {
            let is_fluid = tick.kind == JavaTickKind::Fluid;
            if seen.insert(((tick.x, tick.y, tick.z), is_fluid)) {
                ticks.push(tick);
            } else {
                stats.skipped_duplicate += 1;
            }
        }
    }

    let dimension = world.dimension;
    for tick in ticks {
        // Les ticks Java sont en coordonnées **monde** ; le moteur stocke
        // `y_local = y_vanilla − min_y` (`Dimension::to_local_y`).
        let pos = engine_tick_pos(&tick, dimension);
        let delay = delay_of(tick.delay);

        // Fluides : `fluid_ticks` (et tout id de fluide rencontré dans
        // `block_ticks`) passe par la file fluide de la file unifiée.
        if let Some(kind) = fluid_kind_of(&tick.id) {
            if world.schedule_fluid_tick(pos, kind, delay) {
                stats.scheduled += 1;
                stats.fluid += 1;
            }
            continue;
        }

        // Blocs : id du registre Prismarine, sinon bloc réellement présent à la
        // position (chunk importé). Un `block_ticks` fantôme (bloc absent) est
        // ignoré, comme le moteur ignore ses propres ticks orphelins.
        let block = block_id_of(&tick.id).or_else(|| {
            let state = world.get_state_world(pos.0, pos.1, pos.2);
            let block = crate::world::block::block_of_state(state);
            (block != crate::world::chunk::BLOCK_AIR).then_some(block)
        });
        let Some(block) = block else {
            stats.skipped_unknown += 1;
            continue;
        };
        if world.schedule_block_tick(pos, block, delay, priority_of(tick.priority)) {
            stats.scheduled += 1;
            stats.block += 1;
        }
    }

    stats
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::world::gen::dimension::Dimension;
    use crate::world::java::JavaWorld;
    use crate::world::world::ChunkKey;

    fn corpus_dir() -> Option<PathBuf> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_worlds")
            .join("Minecraft_Rust");
        dir.join("level.dat").is_file().then_some(dir)
    }

    /// Biome dominant du chunk (0,0) du corpus : océan froid/glacé.
    #[test]
    fn corpus_chunk_0_0_dominant_biome() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let java = JavaWorld::open(&dir).expect("ouverture du monde Java");
        let chunk = java
            .load_chunk(0, 0, Dimension::Overworld)
            .expect("chunk (0,0)");
        let data = chunk.java_data().expect("données Java attachées");

        let sections = chunk_biomes(data);
        assert_eq!(sections.len(), 24, "24 sections de biomes (-4..19)");
        let dominant = dominant_biome(data).expect("biome dominant");
        assert!(
            dominant == "minecraft:frozen_ocean" || dominant == "minecraft:cold_ocean",
            "biome dominant = {dominant}"
        );
    }

    #[test]
    fn dominant_biome_empty_chunk_is_none() {
        assert!(dominant_biome(&JavaChunkData::default()).is_none());
        assert!(chunk_biomes(&JavaChunkData::default()).is_empty());
    }

    /// Chargement du corpus Overworld : les ticks planifiés Java sont
    /// effectivement injectés dans la file unifiée du monde.
    #[test]
    fn corpus_overworld_schedules_java_ticks() {
        let Some(dir) = corpus_dir() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let java = JavaWorld::open(&dir).expect("ouverture du monde Java");
        let seed = java.level.seed;
        let mut world = World::with_seed_and_dimension_i64(seed, Dimension::Overworld);
        world.java_world = Some(std::sync::Arc::new(java));
        // Zone du corpus réellement peuplée (6 régions, x/z négatifs).
        for cx in -24..=8 {
            for cz in -16..=8 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        let stats = schedule_java_ticks(&mut world);
        eprintln!(
            "[JAVA-TEST] chunks = {}, ticks planifiés = {stats:?}",
            world.chunks.len()
        );
        assert!(
            stats.scheduled > 0,
            "aucun tick Java planifié (chunks = {}, stats = {stats:?})",
            world.chunks.len()
        );
        // Borné par le nombre total de ticks du corpus (19 531) : « raisonnable ».
        assert!(stats.scheduled <= 20_000, "trop de ticks : {stats:?}");
        assert_eq!(
            stats.scheduled,
            world.ticks.len(),
            "toutes les entrées acceptées sont dans la file"
        );
    }

    /// La planification ne touche pas un monde **natif** : aucun tick, aucun
    /// chunk Java.
    #[test]
    fn native_world_is_untouched() {
        let mut world = World::with_seed(1);
        world.get_or_create_chunk(0, 0);
        let before: Vec<ChunkKey> = world.chunks.keys().copied().collect();
        let stats = schedule_java_ticks(&mut world);
        assert_eq!(stats, JavaScheduleStats::default());
        assert!(
            world.ticks.is_empty(),
            "aucun tick planifié sur un monde natif"
        );
        let after: Vec<ChunkKey> = world.chunks.keys().copied().collect();
        assert_eq!(before, after, "aucun chunk créé");
    }

    /// Délai borné, y compris pour un délai négatif ou colossal.
    #[test]
    fn delay_is_clamped() {
        assert_eq!(delay_of(-5), 0);
        assert_eq!(delay_of(10), 10);
        assert_eq!(delay_of(i64::MAX), i32::MAX as u32);
    }

    /// `t` est un délai (pas une échéance absolue) et `p` mappe les
    /// priorités Vanilla négatives sur `High`.
    #[test]
    fn delay_and_priority_mapping() {
        assert_eq!(priority_of(-3), TickPriority::High);
        assert_eq!(priority_of(-1), TickPriority::High);
        assert_eq!(priority_of(0), TickPriority::Normal);
        assert_eq!(priority_of(3), TickPriority::Normal);
    }

    /// Le tick NBT est en Y monde : la file moteur attend `to_local_y`
    /// (+64 en Overworld, identique en Nether/End).
    #[test]
    fn tick_y_is_converted_to_engine_space() {
        let tick = JavaTick {
            kind: JavaTickKind::Block,
            x: 3,
            y: -60,
            z: 7,
            id: "minecraft:fire".to_string(),
            delay: 10,
            priority: 0,
            raw: mc_anvil::nbt::Tag::Compound(Vec::new()),
        };
        use crate::world::gen::dimension::Dimension;
        assert_eq!(engine_tick_pos(&tick, Dimension::Overworld), (3, 4, 7));
        let end_tick = JavaTick { y: 50, ..tick };
        assert_eq!(engine_tick_pos(&end_tick, Dimension::End), (3, 50, 7));
        assert_eq!(engine_tick_pos(&end_tick, Dimension::Nether), (3, 50, 7));
    }
}
