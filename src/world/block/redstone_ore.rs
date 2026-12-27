// world/block/redstone_ore.rs — Minerai de redstone (`RedStoneOreBlock`, 1.20.1).
//
// Portage fidèle de `net/minecraft/world/level/block/RedStoneOreBlock.java` :
//   · `attack` / `use` / `stepOn` appellent `interact(state, level, pos)` :
//     poussière rouge (`DustParticleOptions.REDSTONE` = `0xFF0000`) sur chacune
//     des 6 faces dont le voisin n'est pas `isSolidRender`, puis passage de
//     `lit` à `true` (`setBlock(..., 3)`) s'il était faux ;
//   · `use` renvoie `PASS` si l'objet tenu est un `BlockItem` plaçable sur la
//     face cliquée (`RedStoneOreBlock.use`), `SUCCESS` sinon — l'app gère le
//     retour `PASS` (pose de bloc) et le compteur `ITEM_USED` ;
//   · `randomTick` : si `lit=true`, repasse à `lit=false` ;
//   · `animateTick` (poussière tant que `lit=true`) est déjà porté dans
//     `render/particles_ambient.rs` ;
//   · le butin d'expérience `spawnAfterBreak` (1..5 sans Silk Touch) reste
//     porté par `app::gameplay::roll_block_mining_xp`.
//
// La poussière est mise en file dans `World::pending_dust_particles` (drainée
// par `App` → `ParticleSystem::spawn_dust`), car `interact` est appelé depuis
// le tick monde (pas de renderer sous le verrou).
//
// Écart documenté : le `RandomSource` de `nextFloat` est le xorshift du moteur
// (`entity::rand01`) et non le LCG Java : mêmes bornes et mêmes faces, valeurs
// de décalage différentes.

use super::{block_of_state, property, state_with_over};
use crate::minecraft_data::block_name;
use crate::world::gen::shape_update::is_solid_render_state;
use crate::world::world::{ChunkKey, World};
use crate::world::tick::Pos;

/// Couleur de la poussière de redstone (`DustParticleOptions.REDSTONE` :
/// `new Vector3f(1.0F, 0.0F, 0.0F)`).
pub const REDSTONE_DUST_RGB: u32 = 0xFF_0000;

/// Ordre de `Direction.values()` : DOWN, UP, NORTH, SOUTH, WEST, EAST.
const DIRECTIONS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// Vrai pour `redstone_ore` et `deepslate_redstone_ore`.
pub fn is_block(block: u16) -> bool {
    matches!(block_name(block), "redstone_ore" | "deepslate_redstone_ore")
}

/// Vrai si l'état est un minerai de redstone allumé (`lit=true`).
pub fn is_lit_state(state: u16) -> bool {
    is_block(block_of_state(state)) && property(state, "lit") == Some("true")
}

/// `RedStoneOreBlock.spawnParticles` : pour chacune des six directions, si le
/// voisin n'est pas un bloc plein (`isSolidRender`), émet une poussière rouge
/// sur la face correspondante avec les tirages `nextFloat` de Vanilla.
pub fn spawn_particles(world: &mut World, pos: Pos, rng: &mut u32) {
    let (x, y, z) = pos;
    for (dx, dy, dz) in DIRECTIONS {
        let neighbor = world.get_state_world(x + dx, y + dy, z + dz);
        if is_solid_render_state(neighbor) {
            continue;
        }
        // `d1`/`d2`/`d3` : coordonnée constante 0.5 + 0.5625·step sur l'axe
        // de la face, `nextFloat()` sur les deux autres axes (2 tirages).
        let d1 = if dx != 0 {
            0.5 + 0.5625 * f64::from(dx)
        } else {
            f64::from(crate::entity::rand01(rng))
        };
        let d2 = if dy != 0 {
            0.5 + 0.5625 * f64::from(dy)
        } else {
            f64::from(crate::entity::rand01(rng))
        };
        let d3 = if dz != 0 {
            0.5 + 0.5625 * f64::from(dz)
        } else {
            f64::from(crate::entity::rand01(rng))
        };
        world.pending_dust_particles.push((
            [
                (x as f64 + d1) as f32,
                (y as f64 + d2) as f32,
                (z as f64 + d3) as f32,
            ],
            REDSTONE_DUST_RGB,
        ));
    }
}

/// `RedStoneOreBlock.interact` : poussière + `lit=true` si l'état était
/// éteint. Renvoie les chunks modifiés (vide si déjà allumé).
pub fn interact(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    spawn_particles(world, pos, rng);
    let mut dirty = Vec::new();
    if is_block(block_of_state(state)) && property(state, "lit") != Some("true") {
        if let Some(next) = state_with_over(state, &[("lit", "true")]) {
            super::edit_world(world, pos, next, &mut dirty);
        }
    }
    dirty
}

/// `RedStoneOreBlock.randomTick` : un minerai allumé s'éteint.
pub fn random_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_lit_state(state) {
        return Vec::new();
    }
    let mut dirty = Vec::new();
    if let Some(next) = state_with_over(state, &[("lit", "false")]) {
        super::edit_world(world, pos, next, &mut dirty);
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;
    use crate::world::chunk::{Chunk, BLOCK_STONE};
        use crate::world::world::World;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn world_with_ore() -> World {
        let mut world = World::with_seed(7);
        world.chunks.insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let ore = crate::minecraft_data::id_by_name("redstone_ore").unwrap();
        world.set_state_world(8, 300, 8, default_state(ore));
        world
    }

    #[test]
    fn interact_allume_et_emet_la_poussiere_rouge() {
        data();
        let mut world = world_with_ore();
        let mut rng = 42u32;
        let dirty = interact(&mut world, (8, 300, 8), &mut rng);
        assert!(!dirty.is_empty(), "changement d'état → chunk sale");
        let state = world.get_state_world(8, 300, 8);
        assert!(is_lit_state(state), "lit=true");
        let particles = world.take_dust_particles();
        // 6 faces moins celles obstruées par des voisins pleins (aucun ici).
        assert_eq!(particles.len(), 6, "une poussière par face libre");
        assert!(particles.iter().all(|(_, rgb)| *rgb == REDSTONE_DUST_RGB));
        // Face du bas : y = 300 - 1 + 0.5625 = 299.5625.
        assert!(
            particles.iter().any(|(p, _)| (p[1] - 299.9375).abs() < 1e-4),
            "{particles:?}"
        );
        // Déjà allumé : pas de changement d'état mais poussière réémise.
        let dirty = interact(&mut world, (8, 300, 8), &mut rng);
        assert!(dirty.is_empty());
        assert_eq!(world.take_dust_particles().len(), 6);
    }

    #[test]
    fn random_tick_eteint_le_minerai_allume() {
        data();
        let ore = crate::minecraft_data::id_by_name("redstone_ore").unwrap();
        let mut world = world_with_ore();
        // Non allumé : rien.
        assert!(random_tick(&mut world, (8, 300, 8)).is_empty());
        let lit = state_with_over(default_state(ore), &[("lit", "true")]).unwrap();
        world.set_state_world(8, 300, 8, lit);
        let dirty = random_tick(&mut world, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert_eq!(world.get_state_world(8, 300, 8), default_state(ore));
        // Minerai des abîmes.
        let deep = crate::minecraft_data::id_by_name("deepslate_redstone_ore").unwrap();
        let lit_deep = state_with_over(default_state(deep), &[("lit", "true")]).unwrap();
        world.set_state_world(9, 300, 8, lit_deep);
        assert!(!random_tick(&mut world, (9, 300, 8)).is_empty());
        assert_eq!(world.get_state_world(9, 300, 8), default_state(deep));
    }

    #[test]
    fn voisin_plein_occulte_la_face_de_poussiere() {
        data();
        let mut world = world_with_ore();
        world.set_state_world(8, 301, 8, BLOCK_STONE);
        let mut rng = 3u32;
        spawn_particles(&mut world, (8, 300, 8), &mut rng);
        let particles = world.take_dust_particles();
        assert_eq!(particles.len(), 5, "face du haut obstruée par la pierre");
        assert!(
            !particles.iter().any(|(p, _)| (p[1] - 301.5).abs() < 1e-4),
            "aucune poussière au-dessus du voisin plein"
        );
    }

    #[test]
    fn dispatch_random_tick_reconnait_seulement_les_etats_allumes() {
        data();
        let ore = crate::minecraft_data::id_by_name("redstone_ore").unwrap();
        let off = default_state(ore);
        let lit = state_with_over(off, &[("lit", "true")]).unwrap();
        assert_eq!(
            crate::world::block::random_tick_dispatch(off),
            crate::world::block::RandomTickKind::None
        );
        assert_eq!(
            crate::world::block::random_tick_dispatch(lit),
            crate::world::block::RandomTickKind::World
        );
        assert!(crate::world::block::random_tick_candidate_blocks()
            .contains(&ore));
    }
}
