// world/block/dragon_egg.rs — Œuf de dragon (`DragonEggBlock`, 1.20.1).
//
// Portage fidèle de `net/minecraft/world/level/block/DragonEggBlock.java` :
//   · `use` et `attack` (clic droit / clic gauche) appellent `teleport` ;
//   · `teleport` : jusqu'à 1000 tentatives, décalage
//     `(nextInt(16) − nextInt(16), nextInt(8) − nextInt(8),
//     nextInt(16) − nextInt(16))`, cible dans la bordure du monde et de l'air ;
//     succès : `setBlock(cible, state, 2)` puis `removeBlock(origine, false)`
//     (drapeau 3, notifications de voisinage), et 128 particules `PORTAL`
//     côté client avec les 9 tirages Java par particule ;
//   · `getDelayAfterPlace` = 5 ticks est déjà porté par
//     `entity::falling_block::fall_delay`.
//
// La chute de l'œuf (bloc `FallingBlock`) reste gérée par
// `entity::falling_block` et `App`. Les particules sont mises en file dans
// `World::pending_portal_particles` (drainées par l'app → `ParticleSystem`).
//
// Écarts documentés : le `RandomSource` de Vanilla (`nextInt`/`nextFloat`/
// `nextDouble`) est remplacé par le xorshift du moteur (`entity::rand_int` et
// `next_f64` local, même flot de bits pour les entiers et les réels) — la
// distribution et les plages sont identiques, les valeurs différent.

use super::{block_of_state, is_air_state};
use crate::minecraft_data::block_name;
use crate::world::chunk::BLOCK_AIR;
use crate::world::tick::Pos;
use crate::world::world::World;

/// Nombre maximal de positions testées (`DragonEggBlock.teleport`).
pub const TELEPORT_ATTEMPTS: usize = 1000;
/// Nombre de particules `PORTAL` émises (`DragonEggBlock.teleport`).
pub const TELEPORT_PARTICLES: usize = 128;

/// Vrai pour le bloc `dragon_egg`.
pub fn is_block(block: u16) -> bool {
    block_name(block) == "dragon_egg"
}

/// Tirage réel `[0, 1)` sur le même xorshift que `entity::rand01` (précision
/// f64 pour `nextDouble`).
#[inline]
fn next_f64(rng: &mut u32) -> f64 {
    let mut x = *rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    f64::from(x) / (f64::from(u32::MAX) + 1.0)
}

/// `BlockPos.offset(nextInt(16) − nextInt(16), nextInt(8) − nextInt(8),
/// nextInt(16) − nextInt(16))` avec le PRNG du moteur.
#[inline]
fn random_offset(rng: &mut u32) -> (i32, i32, i32) {
    let dx = crate::entity::rand_int(rng, 16) as i32
        - crate::entity::rand_int(rng, 16) as i32;
    let dy = crate::entity::rand_int(rng, 8) as i32
        - crate::entity::rand_int(rng, 8) as i32;
    let dz = crate::entity::rand_int(rng, 16) as i32
        - crate::entity::rand_int(rng, 16) as i32;
    (dx, dy, dz)
}

/// `DragonEggBlock.teleport` : cherche une case d'air dans un cube 16×8×16
/// (1000 essais) satisfaisant `border_ok(x, z)`, déplace l'état de l'œuf et
/// émet 128 particules `PORTAL`. Renvoie `Some((origine, destination))` si le
/// bloc a été déplacé.
pub fn teleport<F: Fn(i32, i32) -> bool>(
    world: &mut World,
    pos: Pos,
    rng: &mut u32,
    border_ok: F,
) -> Option<(Pos, Pos)> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_block(block_of_state(state)) {
        return None;
    }
    let mut destination = None;
    for _ in 0..TELEPORT_ATTEMPTS {
        let (dx, dy, dz) = random_offset(rng);
        let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if is_air_state(world.get_state_world(target.0, target.1, target.2))
            && border_ok(target.0, target.2)
        {
            destination = Some(target);
            break;
        }
    }
    let target = destination?;

    // `if (level.isClientSide) { 128 × ParticleTypes.PORTAL } else { setBlock;
    // removeBlock; }` : dans ce moteur mono-processus, les deux effets sont
    // appliqués (état déplacé côté serveur + particules côté client).
    for _ in 0..TELEPORT_PARTICLES {
        let d0 = next_f64(rng);
        let f = (crate::entity::rand01(rng) - 0.5) * 0.2;
        let f1 = (crate::entity::rand01(rng) - 0.5) * 0.2;
        let f2 = (crate::entity::rand01(rng) - 0.5) * 0.2;
        let lerp = |a: f64, b: f64| a + d0 * (b - a);
        let d1 = lerp(target.0 as f64, pos.0 as f64) + (next_f64(rng) - 0.5) + 0.5;
        let d2 = lerp(target.1 as f64, pos.1 as f64) + next_f64(rng) - 0.5;
        let d3 = lerp(target.2 as f64, pos.2 as f64) + (next_f64(rng) - 0.5) + 0.5;
        world.pending_portal_particles.push((
            [d1 as f32, d2 as f32, d3 as f32],
            [f, f1, f2],
        ));
    }

    world.set_state_world_no_update(target.0, target.1, target.2, state);
    world.set_state_world(pos.0, pos.1, pos.2, BLOCK_AIR);
    Some((pos, target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, property};
    use crate::world::chunk::Chunk;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn world_with_egg() -> (World, u16) {
        let mut world = World::with_seed(11);
        for cx in -1..=1 {
            for cz in -1..=1 {
                world
                    .chunks
                    .insert((cx, cz), Arc::new(Mutex::new(Chunk::new(cx, cz))));
            }
        }
        // Chunk (0,0) couvre x/z 0..15 : place l'œuf au centre pour que le
        // cube 16×8×16 reste dans le même chunk chargé.
        let egg = crate::minecraft_data::id_by_name("dragon_egg").unwrap();
        let state = default_state(egg);
        world.set_state_world(8, 300, 8, state);
        (world, state)
    }

    #[test]
    fn teleport_deplace_l_oeuf_vers_une_case_d_air_et_emet_128_particules() {
        data();
        let (mut world, state) = world_with_egg();
        let mut rng = 99u32;
        let (from, to) =
            teleport(&mut world, (8, 300, 8), &mut rng, |_, _| true).expect("téléportation");
        assert_eq!(from, (8, 300, 8));
        assert_eq!(world.get_state_world(8, 300, 8), BLOCK_AIR);
        assert_eq!(world.get_state_world(to.0, to.1, to.2), state);
        assert!((to.0 - from.0).abs() <= 15);
        assert!((to.1 - from.1).abs() <= 7);
        assert!((to.2 - from.2).abs() <= 15);
        let particles = world.take_portal_particles();
        assert_eq!(particles.len(), TELEPORT_PARTICLES);
        assert!(particles.iter().all(|(p, v)| {
            p.iter().all(|c| c.is_finite()) && v.iter().all(|c| c.is_finite())
        }));
        // Drainé une seule fois.
        assert!(world.take_portal_particles().is_empty());
    }

    #[test]
    fn teleport_respecte_la_bordure_et_echoue_si_aucune_case() {
        data();
        let (mut world, state) = world_with_egg();
        let mut rng = 5u32;
        // Bordure refusée partout : 1000 essais sans succès, aucun déplacement.
        assert!(teleport(&mut world, (8, 300, 8), &mut rng, |_, _| false).is_none());
        assert_eq!(world.get_state_world(8, 300, 8), state);
        assert!(world.take_portal_particles().is_empty());

        // Bordure acceptant uniquement x >= 8 : la destination reste dans la
        // moitié droite du cube.
        let mut rng = 6u32;
        let (_, to) = teleport(&mut world, (8, 300, 8), &mut rng, |x, _| x >= 8).unwrap();
        assert!(to.0 >= 8, "destination {to:?}");
        let egg = crate::minecraft_data::id_by_name("dragon_egg").unwrap();
        assert_eq!(
            crate::world::block::block_of_state(world.get_state_world(to.0, to.1, to.2)),
            egg
        );
        assert!(property(world.get_state_world(to.0, to.1, to.2), "lit").is_none());
    }

    #[test]
    fn teleport_refuse_un_bloc_qui_n_est_pas_un_oeuf() {
        data();
        let mut world = World::with_seed(1);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        world.set_state_world(8, 300, 8, default_state(stone));
        let mut rng = 1u32;
        assert!(teleport(&mut world, (8, 300, 8), &mut rng, |_, _| true).is_none());
        assert_eq!(
            world.get_state_world(8, 300, 8),
            default_state(stone)
        );
    }
}
