// command/spreadplayers.rs — Algorithme pur de `/spreadplayers`
// (`SpreadPlayersCommand`, Minecraft Java 1.20.1).
//
// Portage de `createInitialPositions`, `spreadPositions`, `Position` et
// `getSpawnY`/`isSafe`. L'algorithme tire des positions dans le carré
// `[centre ± maxRange]`, itère jusqu'à 10 000 fois pour écarter les positions
// distantes de moins de `spreadDistance`, puis vérifie que chaque position est
// « sûre » (bloc de spawn ni liquide ni feu, sous `maxHeight`). Les tirages
// utilisent `LegacyRandomSource` (même LCG 48 bits que Java `RandomSource`).
//
// Écarts documentés :
//   - les coordonnées sont celles du monde moteur (y local 0..384 pour
//     l'Overworld), comme les autres commandes du portage ;
//   - `World::getBlock` hors chunks chargés renvoie l'air (comme un chunk non
//     chargé côté Vanilla) ; aucun chargement de chunk n'est déclenché.

use crate::world::gen::rng::LegacyRandomSource;
use crate::world::world::World;

/// Une position 2D de l'algorithme (`SpreadPlayersCommand.Position`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpreadPosition {
    pub x: f64,
    pub z: f64,
}

impl SpreadPosition {
    pub fn dist(self, other: SpreadPosition) -> f64 {
        let dx = self.x - other.x;
        let dz = self.z - other.z;
        (dx * dx + dz * dz).sqrt()
    }

    fn length(self) -> f64 {
        (self.x * self.x + self.z * self.z).sqrt()
    }

    fn move_away(&mut self, other: SpreadPosition) {
        self.x -= other.x;
        self.z -= other.z;
    }

    fn normalize(&mut self) {
        let len = self.length();
        self.x /= len;
        self.z /= len;
    }

    /// Borne la position dans `[min_x, max_x] × [min_z, max_z]`.
    /// Renvoie vrai si une borne a modifié la position.
    fn clamp(&mut self, min_x: f64, min_z: f64, max_x: f64, max_z: f64) -> bool {
        let mut changed = false;
        if self.x < min_x {
            self.x = min_x;
            changed = true;
        } else if self.x > max_x {
            self.x = max_x;
            changed = true;
        }
        if self.z < min_z {
            self.z = min_z;
            changed = true;
        } else if self.z > max_z {
            self.z = max_z;
            changed = true;
        }
        changed
    }

    /// `Mth.nextDouble(random, min, max)`.
    fn randomize(
        &mut self,
        rng: &mut LegacyRandomSource,
        min_x: f64,
        min_z: f64,
        max_x: f64,
        max_z: f64,
    ) {
        self.x = min_x + rng.next_double() * (max_x - min_x);
        self.z = min_z + rng.next_double() * (max_z - min_z);
    }

    /// `SpreadPlayersCommand.Position.getSpawnY` : cherche du haut
    /// (`max_height + 1`) une poche d'air au-dessus d'un bloc solide.
    pub fn spawn_y(self, world: &World, max_height: i32, min_height: i32) -> i32 {
        let bx = self.x.floor() as i32;
        let bz = self.z.floor() as i32;
        let is_air = |y: i32| crate::world::block::is_air_state(world.get_state_world(bx, y, bz));
        let mut y = max_height + 1;
        let mut flag = is_air(y);
        y -= 1;
        let mut flag1 = is_air(y);
        while y > min_height {
            y -= 1;
            let flag2 = is_air(y);
            if !flag2 && flag1 && flag {
                return y + 1;
            }
            flag = flag1;
            flag1 = flag2;
        }
        max_height + 1
    }

    /// `SpreadPlayersCommand.Position.isSafe` : bloc sous le spawn ni
    /// liquide ni feu, et sous `max_height`.
    pub fn is_safe(self, world: &World, max_height: i32, min_height: i32) -> bool {
        let spawn_y = self.spawn_y(world, max_height, min_height);
        let bx = self.x.floor() as i32;
        let by = spawn_y - 1;
        let bz = self.z.floor() as i32;
        let state = world.get_state_world(bx, by, bz);
        let block = crate::world::block::block_of_state(state);
        let liquid = crate::world::fluid::fluid_of_state(state).is_some();
        by < max_height && !liquid && !crate::world::block::fire::is_fire(block)
    }
}

/// `SpreadPlayersCommand.createInitialPositions`.
pub fn create_initial_positions(
    rng: &mut LegacyRandomSource,
    count: usize,
    min_x: f64,
    min_z: f64,
    max_x: f64,
    max_z: f64,
) -> Vec<SpreadPosition> {
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let mut pos = SpreadPosition { x: 0.0, z: 0.0 };
        pos.randomize(rng, min_x, min_z, max_x, max_z);
        out.push(pos);
    }
    out
}

/// `SpreadPlayersCommand.spreadPositions` : écarte les positions jusqu'à
/// stabilisation. Renvoie la distance minimale observée (`d0`), ou `Err(d0)`
/// si les 10 000 itérations s'épuisent.
pub fn spread_positions(
    world: &World,
    center: (f64, f64),
    max_range: f64,
    spread_distance: f64,
    min_height: i32,
    max_height: i32,
    rng: &mut LegacyRandomSource,
    positions: &mut [SpreadPosition],
) -> Result<f64, f64> {
    let (cx, cz) = center;
    let min_x = cx - max_range;
    let min_z = cz - max_range;
    let max_x = cx + max_range;
    let max_z = cz + max_range;
    let mut flag = true;
    let mut d0 = f32::MAX as f64;
    let mut iterations = 0usize;
    while iterations < 10_000 && flag {
        flag = false;
        d0 = f32::MAX as f64;
        for j in 0..positions.len() {
            let mut sum_x = 0.0;
            let mut sum_z = 0.0;
            let mut k = 0i32;
            let current = positions[j];
            for l in 0..positions.len() {
                if j == l {
                    continue;
                }
                let other = positions[l];
                let dist = current.dist(other);
                d0 = d0.min(dist);
                if dist < spread_distance {
                    k += 1;
                    sum_x += other.x - current.x;
                    sum_z += other.z - current.z;
                }
            }
            if k > 0 {
                sum_x /= k as f64;
                sum_z /= k as f64;
                let mut away = SpreadPosition { x: sum_x, z: sum_z };
                let len = away.length();
                if len > 0.0 {
                    away.normalize();
                    positions[j].move_away(away);
                } else {
                    positions[j].randomize(rng, min_x, min_z, max_x, max_z);
                }
                flag = true;
            }
            if positions[j].clamp(min_x, min_z, max_x, max_z) {
                flag = true;
            }
        }
        if !flag {
            for j in 0..positions.len() {
                if !positions[j].is_safe(world, max_height, min_height) {
                    positions[j].randomize(rng, min_x, min_z, max_x, max_z);
                    flag = true;
                }
            }
        }
        iterations += 1;
    }
    if d0 == f32::MAX as f64 {
        d0 = 0.0;
    }
    if iterations >= 10_000 {
        return Err(d0);
    }
    Ok(d0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_initiales_dans_les_bornes_et_deterministes() {
        let mut r1 = LegacyRandomSource::new(42);
        let mut r2 = LegacyRandomSource::new(42);
        let a = create_initial_positions(&mut r1, 4, -8.0, -4.0, 8.0, 4.0);
        let b = create_initial_positions(&mut r2, 4, -8.0, -4.0, 8.0, 4.0);
        assert_eq!(a, b);
        for p in a {
            assert!((p.x >= -8.0 && p.x <= 8.0) && (p.z >= -4.0 && p.z <= 4.0));
        }
    }

    #[test]
    fn distance_et_clamp() {
        let a = SpreadPosition { x: 0.0, z: 0.0 };
        let b = SpreadPosition { x: 3.0, z: 4.0 };
        assert_eq!(a.dist(b), 5.0);
        let mut p = SpreadPosition { x: -20.0, z: 30.0 };
        assert!(p.clamp(-5.0, -2.0, 5.0, 2.0));
        assert_eq!((p.x, p.z), (-5.0, 2.0));
        assert!(!p.clamp(-5.0, -2.0, 5.0, 2.0));
    }
}
