// world/lightning_strike.rs — Effets blocs d'un impact de foudre
// (`LightningBolt.powerLightningRod` + `clearCopperOnLightningStrike`,
// Minecraft Java 1.20.1).
//
// Portage fidèle :
//   - `powerLightningRod()` : si le bloc à `strikePos` est un paratonnerre,
//     `LightningRodBlock.onLightningStrike` → `powered=true`, notification du
//     voisin opposé à `facing`, tick planifié à 8 ticks (`redstone::lightning_strike`,
//     qui porte déjà la règle et la décroissance) ;
//   - `clearCopperOnLightningStrike` : si le bloc touché est un paratonnerre,
//     la cible du nettoyage est le bloc derrière lui (`facing.getOpposite()`) ;
//     sinon le bloc touché lui-même. Si c'est un `WeatheringCopper` :
//       · remplacement par `WeatheringCopper.getFirst(state)` (propriétés
//         conservées) ;
//       · `i = random.nextInt(3) + 3` itérations, chacune tirant
//         `k = random.nextInt(8) + 1` ;
//       · `randomWalkCleaningCopper(level, blockpos, mutable, k)` : remet
//         `mutable = blockpos`, puis `k` fois `randomStepCleaningCopper` :
//         10 tirages `BlockPos.randomInCube(random, 10, mutable, 1)` (décalage
//         uniforme −1..=1 sur chaque axe), premier candidat `WeatheringCopper`
//         → remplacement par `getPrevious(state)` (une étape d'oxydation en
//         moins) et arrêt du pas ; aucun candidat → arrêt de la marche.
//
// Écarts documentés :
//   - le PRNG est le xorshift `&mut u32` du moteur (`entity::rand_int`), pas
//     `LegacyRandomSource` : pour une même graine, la séquence diffère de Java ;
//   - `LevelEvent 3002` (particules `ELECTRIC_SPARK`) est publié dans
//     [`LightningStrikeOutcome::sparks`] pour l'application (qui émet les
//     particules `ParticleKind::ElectricSpark`) ;
//   - `Level.setBlockAndUpdate` (flags 3) est rendu par `edit_world` (écriture
//     + notification de voisinage), comme les autres ticks monde ;
//   - `LightningBolt.gameEvent(LIGHTNING_STRIKE)` n'est pas émis ici (le
//     câblage `GameEvent` du tick des éclairs est hors de ce module).

use crate::entity::rand_int;
use crate::world::block::{
    block_of_state, edit_world, property,
};
use crate::world::tick::{chunk_key_of, Pos};
use crate::world::world::{ChunkKey, World};

/// Rayon de `randomInCube` (`BlockPos.randomInCube(..., 10, pos, 1)`).
pub const COPPER_STEP_RADIUS: i32 = 1;
/// Nombre de tirages de `randomInCube` par pas de nettoyage.
pub const COPPER_STEP_ATTEMPTS: u32 = 10;
/// Nombre minimal/maximal d'itérations de `randomWalkCleaningCopper`
/// (`nextInt(3) + 3`).
pub const COPPER_WALKS_MIN: u32 = 3;
pub const COPPER_WALKS_SPAN: u32 = 3;
/// Nombre minimal/maximal de pas par marche (`nextInt(8) + 1`).
pub const COPPER_STEPS_MIN: u32 = 1;
pub const COPPER_STEPS_SPAN: u32 = 8;

/// Événement de particules `levelEvent(3002, pos, data)`.
///
/// `data >= 0` : axe (`0` = X, `1` = Y, `2` = Z) de la dispersion le long de
/// l'axe (paratonnerre frappé) ; `data = -1` : faces aléatoires du bloc
/// (nettoyage du cuivre).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SparkEvent {
    pub pos: Pos,
    pub data: i32,
}

/// Résultat d'un impact de foudre sur les blocs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightningStrikeOutcome {
    pub dirty: Vec<ChunkKey>,
    /// Le paratonnerre touché a été alimenté (`onLightningStrike`).
    pub rod_powered: bool,
    /// Blocs de cuivre désoxydés (premier + pas de marche).
    pub copper_cleaned: Vec<Pos>,
    /// Événements `levelEvent 3002` (`ELECTRIC_SPARK`).
    pub sparks: Vec<SparkEvent>,
}

fn axis_index(facing: &str) -> i32 {
    match facing {
        "east" | "west" => 0,
        "north" | "south" => 2,
        _ => 1,
    }
}

/// `LightningBolt.randomStepCleaningCopper(Level, BlockPos)` : 10 tirages dans
/// le cube ±1 autour de `center`; premier bloc `WeatheringCopper` →
/// `getPrevious(state)` (une étape) et renvoie sa position. `None` si aucun
/// candidat.
pub fn random_step_cleaning_copper(
    world: &mut World,
    center: Pos,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> Option<Pos> {
    let side = 2 * COPPER_STEP_RADIUS + 1;
    for _ in 0..COPPER_STEP_ATTEMPTS {
        let dx = rand_int(rng, side as u32) as i32 - COPPER_STEP_RADIUS;
        let dy = rand_int(rng, side as u32) as i32 - COPPER_STEP_RADIUS;
        let dz = rand_int(rng, side as u32) as i32 - COPPER_STEP_RADIUS;
        let candidate = (center.0 + dx, center.1 + dy, center.2 + dz);
        let state = world.get_state_world(candidate.0, candidate.1, candidate.2);
        let block = block_of_state(state);
        if !crate::world::block::copper::is_weathering_copper(block) {
            continue;
        }
        if let Some(prev) = crate::world::block::copper::previous_state(state) {
            edit_world(world, candidate, prev, dirty);
        }
        return Some(candidate);
    }
    None
}

/// `LightningBolt.randomWalkCleaningCopper(Level, BlockPos start, MutableBlockPos
/// cursor, int steps)` : `cursor = start`, puis jusqu'à `steps` pas
/// `randomStepCleaningCopper` depuis le curseur (arrêt au premier échec).
pub fn random_walk_cleaning_copper(
    world: &mut World,
    start: Pos,
    steps: u32,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> Vec<Pos> {
    let mut cleaned = Vec::new();
    let mut cursor = start;
    for _ in 0..steps {
        match random_step_cleaning_copper(world, cursor, rng, dirty) {
            Some(found) => {
                cleaned.push(found);
                cursor = found;
            }
            None => break,
        }
    }
    cleaned
}

/// `LightningBolt.powerLightningRod` + `clearCopperOnLightningStrike` pour la
/// position de frappe `strike_pos` (`LightningBolt.getStrikePosition`).
pub fn on_lightning_strike(
    world: &mut World,
    strike_pos: Pos,
    rng: &mut u32,
) -> LightningStrikeOutcome {
    let mut out = LightningStrikeOutcome::default();
    if !crate::world::block::is_installed() {
        return out;
    }
    let strike_state = world.get_state_world(strike_pos.0, strike_pos.1, strike_pos.2);
    let strike_block = block_of_state(strike_state);
    let is_rod = crate::minecraft_data::block_name(strike_block) == "lightning_rod";
    let (target_pos, target_state) = if is_rod {
        // Équivalent de `LightningRodBlock.onLightningStrike` : alimente le
        // paratonnerre (redstone::lightning_strike porte `powered`, la
        // notification du voisin derrière `facing` et le tick à 8).
        let mut ticks = std::mem::take(&mut world.redstone_ticks);
        let powered = {
            let mut adapter = crate::redstone::integration::WorldRedstone::new(world);
            let powered = crate::redstone::lightning_strike(
                &mut adapter,
                &mut ticks,
                strike_pos,
            );
            out.dirty.extend(std::mem::take(&mut adapter.dirty));
            powered
        };
        world.redstone_ticks = ticks;
        out.rod_powered = powered;
        let facing = property(strike_state, "facing").unwrap_or("up");
        out.sparks.push(SparkEvent {
            pos: strike_pos,
            data: axis_index(facing),
        });
        // `getOpposite()` : voisin derrière `facing`.
        let behind = match facing {
            "up" => (strike_pos.0, strike_pos.1 - 1, strike_pos.2),
            "down" => (strike_pos.0, strike_pos.1 + 1, strike_pos.2),
            "north" => (strike_pos.0, strike_pos.1, strike_pos.2 + 1),
            "south" => (strike_pos.0, strike_pos.1, strike_pos.2 - 1),
            "west" => (strike_pos.0 + 1, strike_pos.1, strike_pos.2),
            "east" => (strike_pos.0 - 1, strike_pos.1, strike_pos.2),
            _ => strike_pos,
        };
        (
            behind,
            world.get_state_world(behind.0, behind.1, behind.2),
        )
    } else {
        (strike_pos, strike_state)
    };

    let target_block = block_of_state(target_state);
    if crate::world::block::copper::is_weathering_copper(target_block) {
        if let Some(first) = crate::world::block::copper::first_state(target_state) {
            edit_world(world, target_pos, first, &mut out.dirty);
            out.copper_cleaned.push(target_pos);
        }
        let walks = COPPER_WALKS_MIN + rand_int(rng, COPPER_WALKS_SPAN);
        for _ in 0..walks {
            let steps = COPPER_STEPS_MIN + rand_int(rng, COPPER_STEPS_SPAN);
            let cleaned =
                random_walk_cleaning_copper(world, target_pos, steps, rng, &mut out.dirty);
            for pos in cleaned {
                out.copper_cleaned.push(pos);
                out.sparks.push(SparkEvent { pos, data: -1 });
            }
        }
    }
    out.dirty.sort_unstable();
    out.dirty.dedup();
    out.copper_cleaned.sort_unstable();
    out.copper_cleaned.dedup();
    let _ = chunk_key_of;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name} absent"))
    }

    fn world() -> World {
        let mut w = World::with_seed(21);
        w.chunks.insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        w
    }

    fn place(w: &mut World, pos: Pos, name: &str, props: &[(&str, &str)]) {
        let state = state_with(id(name), props).unwrap_or_else(|| default_state(id(name)));
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state);
    }

    fn install_redstone() {
        let _ = crate::redstone::install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let _ = crate::redstone::install_state_accessors(
            crate::world::block::property,
            crate::world::block::state_with_over,
            crate::world::block::default_state,
        );
    }

    #[test]
    fn paratonnerre_alimente_et_cuivre_derriere_desoxyde() {
        data();
        install_redstone();
        let mut w = world();
        let rod = (8, 300, 8);
        place(
            &mut w,
            rod,
            "lightning_rod",
            &[("facing", "up"), ("powered", "false"), ("waterlogged", "false")],
        );
        // Bloc de cuivre oxydé sous le paratonnerre (facing up → opposé down).
        place(&mut w, (8, 299, 8), "oxidized_copper", &[]);
        let mut rng = 7u32;
        let out = on_lightning_strike(&mut w, rod, &mut rng);
        assert!(out.rod_powered);
        assert_eq!(property(w.get_state_world(8, 300, 8), "powered"), Some("true"));
        assert!(!w.redstone_ticks.is_empty(), "tick d'extinction planifié à 8");
        assert_eq!(
            crate::minecraft_data::block_name(w.get_block_world(8, 299, 8)),
            "copper_block"
        );
        assert!(out.copper_cleaned.contains(&(8, 299, 8)));
        assert!(out
            .sparks
            .iter()
            .any(|s| s.pos == rod && s.data == 1));
        assert!(out.sparks.iter().any(|s| s.pos == (8, 299, 8) && s.data == -1));
    }

    #[test]
    fn foudre_sur_cuivre_direct_remet_a_l_etat_neuf_et_marche() {
        data();
        let mut w = world();
        let pos = (8, 300, 8);
        place(&mut w, pos, "oxidized_cut_copper_stairs", &[("facing", "east"), ("half", "top"), ("shape", "straight"), ("waterlogged", "false")]);
        // Quelques voisins oxydés pour la marche.
        for dx in -1..=1 {
            for dz in -1..=1 {
                if dx != 0 || dz != 0 {
                    place(&mut w, (8 + dx, 300, 8 + dz), "weathered_copper", &[]);
                }
            }
        }
        let mut rng = 99u32;
        let out = on_lightning_strike(&mut w, pos, &mut rng);
        assert!(!out.rod_powered);
        assert_eq!(
            crate::minecraft_data::block_name(w.get_block_world(8, 300, 8)),
            "cut_copper_stairs"
        );
        // Propriétés conservées par `getFirst` (`withPropertiesOf`).
        let state = w.get_state_world(8, 300, 8);
        assert_eq!(property(state, "facing"), Some("east"));
        assert_eq!(property(state, "half"), Some("top"));
        assert_eq!(property(state, "shape"), Some("straight"));
        // La marche nettoie au moins un voisin (il y en a 8 autour).
        assert!(out.copper_cleaned.contains(&pos));
        assert!(out.copper_cleaned.len() > 1, "des voisins nettoyés");
        assert!(out
            .copper_cleaned
            .iter()
            .filter(|&&p| p != pos)
            .all(|&p| matches!(
                crate::minecraft_data::block_name(w.get_block_world(p.0, p.1, p.2)),
                "exposed_copper" | "copper_block"
            )));
    }

    #[test]
    fn cuivre_non_concerne_aucun_effet() {
        data();
        let mut w = world();
        let pos = (8, 300, 8);
        place(&mut w, pos, "stone", &[]);
        let mut rng = 3u32;
        let out = on_lightning_strike(&mut w, pos, &mut rng);
        assert!(!out.rod_powered);
        assert!(out.copper_cleaned.is_empty());
        assert!(out.sparks.is_empty());
        assert_eq!(w.get_block_world(8, 300, 8), id("stone"));
    }

    #[test]
    fn cuivre_cire_jamais_desoxyde() {
        data();
        let mut w = world();
        let pos = (8, 300, 8);
        place(&mut w, pos, "waxed_oxidized_copper", &[]);
        let mut rng = 3u32;
        let out = on_lightning_strike(&mut w, pos, &mut rng);
        assert!(out.copper_cleaned.is_empty());
        assert_eq!(
            crate::minecraft_data::block_name(w.get_block_world(8, 300, 8)),
            "waxed_oxidized_copper"
        );
    }

    #[test]
    fn random_step_trouve_un_cuivre_dans_le_cube() {
        data();
        let mut w = world();
        // Tout le cube ±1 est du cuivre exposé : le premier tirage trouve donc
        // forcément un bloc et le ramène à `copper_block` (une étape).
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    place(&mut w, (8 + dx, 300 + dy, 8 + dz), "exposed_copper", &[]);
                }
            }
        }
        let mut rng = 1u32;
        let mut dirty = Vec::new();
        let found = random_step_cleaning_copper(&mut w, (8, 300, 8), &mut rng, &mut dirty);
        let pos = found.expect("cuivre trouvé dans le cube");
        assert_eq!(
            crate::minecraft_data::block_name(w.get_block_world(pos.0, pos.1, pos.2)),
            "copper_block"
        );
        // Monde sans cuivre : aucun candidat après 10 tirages → None.
        let mut empty = world();
        let mut dirty2 = Vec::new();
        let found = random_step_cleaning_copper(&mut empty, (8, 300, 8), &mut rng, &mut dirty2);
        assert!(found.is_none());
    }
}
