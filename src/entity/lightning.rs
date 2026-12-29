// entity/lightning.rs — Éclair (`LightningBolt`, Minecraft Java 1.20.1).
//
// Port de `net.minecraft.world.entity.LightningBolt` :
//   - `START_LIFE = 2`, `life` décrémenté à chaque tick ; sous 0, les
//     « flashs » restants (`flashes = random.nextInt(3) + 1`, soit 1..3)
//     relancent l'entité (`life = 1`, nouvelle graine) tant que
//     `life < -random.nextInt(10)` — en pratique 1 chance sur 10 par tick ;
//   - `seed` tirée au constructeur (`random.nextLong()`) et retirée à chaque
//     reprise : le rendu est **entièrement déterministe** pour une graine
//     donnée (`LightningBoltRenderer`, `RandomSource.create(seed)`) ;
//   - `tick` : `life == 2` → feu ×4 en difficulté Normal/Hard (côté serveur),
//     son tonnerre + impact (côté client), puis à chaque tick `life >= 0` :
//     `setSkyFlashTime(2)` côté client et dégâts (`thunderHit`, 5.0) aux
//     entités dans `±3` horizontal / `-3..+9` vertical ;
//   - dégâts Vanilla : `Entity.thunderHit` → `hurt(DamageSource.LIGHTNING_BOLT,
//     5.0F)` ; la boîte serveur est `[x−3, y−3, z−3] .. [x+3, y+6+3, z+3]`
//     (l'AABB Java part de la position de l'entité, à son **pied**).
//
// Apparition (`ServerLevel.tickChunk`, branche `thunder`) :
//   - uniquement si `isRaining() && isThundering()` ;
//   - `random.nextInt(100000) == 0` **par chunk** et par tick ;
//   - cible = `findLightningTargetAround(getBlockRandomPos(...))` : colonne
//     au hasard dans le chunk, hauteur `MOTION_BLOCKING`, puis
//     `isRainingAt` (ciel visible + précipitation `RAIN`, donc pas de neige).
//
// Le moteur n'ayant pas de liste de chunks tickés, le tirage agrégé est fait
// une fois par tick avec la probabilité `chunks_simulés / 100000` (même débit
// moyen qu'un tirage par chunk) puis un chunk est choisi uniformément dans le
// carré de simulation.
//
// `findLightningTargetAround` + `findLightningRod` : la cible est la colonne
// `MOTION_BLOCKING` (blocs réellement chargés, repli heightmap worldgen) ; le
// paratonnerre POI le plus proche à ≤ 128 blocs dont le `y` est la surface
// `WORLD_SURFACE - 1` (bloc le plus haut non-air de sa colonne) est frappé à
// `rod.above(1)`. Les POI `LIGHTNING_ROD` sont tenus à jour par
// `World::set_state_world_no_update`. Le paratonnerre est ensuite alimenté au
// premier tick de l'éclair par `world::lightning_strike`
// (`app::mobs::tick_lightning`), avec le nettoyage du cuivre.
//
// `findLightningTargetAround` sélectionne aussi une entité vivante à ciel
// ouvert : après le paratonnerre, une AABB `(colonne .. maxBuildHeight)`
// gonflée de 3 blocs autour de la colonne `MOTION_BLOCKING` collecte les
// entités vivantes (AABB d'entité, `canSeeSky(blockPosition)`) et l'une d'elles
// est tirée par `random.nextInt(list.size())` ; sa `blockPosition()` devient la
// cible. `app::mobs::tick_lightning` fournit les candidats (joueur vivant +
// mobs vivants) via [`LightningTargetCandidate`]. **Écart documenté** : la
// hauteur maximale est fixée au haut du stockage moteur (383) et l'AABB est
// approchée par l'AABB d'entité fournie par l'appelant (pas de tableau
// d'entités dans `World`).
//
// Le test de visibilité du ciel de `isRainingAt` est approché par la hauteur de
// surface. Le piège à squelettes (`ServerLevel.tickChunk` : `doMobSpawning` +
// tirage `nextDouble() < difficulté × 0,01` + sol non-paratonnerre, éclair
// `visualOnly` et cheval `SkeletonTrap`) est câblé dans
// `app::mobs::tick_lightning` (tirage `rand01` f32, difficulté locale
// `difficulty_instance` avec l'`InhabitedTime` du chunk du joueur).

use cgmath::Vector3;

use crate::world::block::place_fire_at;
use crate::world::gen::dimension::Dimension;
use crate::world::world::World;

/// `LightningBolt.START_LIFE`.
pub const START_LIFE: i32 = 2;
/// `LightningBolt.DAMAGE_RADIUS`.
pub const DAMAGE_RADIUS: f32 = 3.0;
/// `LightningBolt.DETECTION_RADIUS`.
pub const DETECTION_RADIUS: f32 = 15.0;
/// `DamageSource.LIGHTNING_BOLT` inflige 5.0 PV (`Entity.thunderHit`).
pub const LIGHTNING_DAMAGE: f32 = 5.0;

/// Un éclair actif. `position` = pied de l'entité (comme `Entity.position`,
/// Y local 0..383 : les Y Java absolus sont décalés de +64 par l'appelant).
#[derive(Clone, Debug, PartialEq)]
pub struct LightningBolt {
    pub position: Vector3<f32>,
    /// `LightningBolt.life` (2 au départ, décroît à chaque tick).
    pub life: i32,
    /// `LightningBolt.seed` : graine du rendu procédural.
    pub seed: i64,
    /// `LightningBolt.flashes` : nombre de reprises (1..3).
    pub flashes: i32,
    /// `LightningBolt.visualOnly` : pas de feu ni de dégâts.
    pub visual_only: bool,
    /// Blocs enflammés par cet éclair (`getBlocksSetOnFire`).
    pub blocks_set_on_fire: u32,
    /// Dégâts déjà appliqués (l'invulnérabilité Vanilla de 10 ticks fait que
    /// `thunderHit` ne frappe qu'une fois par entité).
    pub hit_done: bool,
}

/// Résultat d'un tick, consommé par l'app (effets monde/son/dégâts).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightningTick {
    /// `life == 2` avant décrément : premier tick (son, feu ×4).
    pub first_tick: bool,
    /// `life >= 0` après décrément : `setSkyFlashTime(2)` + dégâts.
    pub flash: bool,
    /// Nombre de feux supplémentaires à tirer (`spawnFire(n)`), `None` sinon.
    /// Le feu central est toujours tenté quand `Some`.
    pub fire: Option<u32>,
    /// L'éclair s'est rejoué (`flashes--`, nouvelle graine, `life = 1`).
    pub restarted: bool,
    /// `life < 0 && flashes == 0` : `discard()`, l'entité peut être retirée.
    pub finished: bool,
    /// Dégâts applicables ce tick (une seule fois par éclair).
    pub damage: bool,
}

impl LightningBolt {
    /// `new LightningBolt(EntityType, Level)` : `life = 2`,
    /// `seed = random.nextLong()`, `flashes = random.nextInt(3) + 1`.
    ///
    /// `rng` est le PRNG du monde (`App::rng`, xorshift u32) ; l'ordre des
    /// tirages suit exactement le constructeur Java (graine puis flashs).
    pub fn new(position: Vector3<f32>, visual_only: bool, rng: &mut u32) -> Self {
        let seed = next_long(rng);
        let flashes = crate::entity::rand_int(rng, 3) as i32 + 1;
        Self {
            position,
            life: START_LIFE,
            seed,
            flashes,
            visual_only,
            blocks_set_on_fire: 0,
            hit_done: false,
        }
    }

    /// Un tick de `LightningBolt.tick` (partie état ; les effets sont rendus
    /// par [`Self::tick`] via [`LightningTick`]).
    pub fn tick(&mut self, rng: &mut u32) -> LightningTick {
        let mut out = LightningTick::default();

        if self.life == START_LIFE {
            out.first_tick = true;
            if !self.visual_only {
                out.fire = Some(4);
            }
        }

        self.life -= 1;
        if self.life < 0 {
            if self.flashes == 0 {
                out.finished = true;
            } else if self.life < -(crate::entity::rand_int(rng, 10) as i32) {
                self.flashes -= 1;
                self.life = 1;
                self.seed = next_long(rng);
                out.restarted = true;
                // `spawnFire(0)` : seule la case centrale est retentée.
                if !self.visual_only {
                    out.fire = Some(0);
                }
            }
        }

        if self.life >= 0 {
            out.flash = true;
            if !self.hit_done && !self.visual_only {
                out.damage = true;
                self.hit_done = true;
            }
        }

        out
    }

    /// Position de frappe (`getStrikePosition`) : bloc contenant
    /// `(x, y − 1e-6, z)`, soit le bloc sous le pied de l'éclair.
    pub fn strike_block(&self) -> (i32, i32, i32) {
        (
            self.position.x.floor() as i32,
            // `BlockPos.containing(x, y − 1e-6, z)` est calculé en **double**
            // chez Vanilla : en f32, 64.0 − 1e-6 arrondit à 64.0.
            (self.position.y as f64 - 1.0e-6).floor() as i32,
            self.position.z.floor() as i32,
        )
    }

    /// `LightningBolt.spawnFire` : feu central (si la case est vide et peut
    /// survivre) puis `count` essais dans un cube ±1 autour du bloc.
    ///
    /// `BaseFireBlock.getState` + `canSurvive` sont assurés par
    /// [`place_fire_at`] (même chemin que le briquet). Retourne le nombre de
    /// blocs effectivement enflammés.
    pub fn spawn_fire(&mut self, world: &mut World, count: u32, rng: &mut u32) -> u32 {
        if self.visual_only {
            return 0;
        }
        let (bx, by, bz) = self.strike_block();
        let mut placed = 0;
        if place_fire_at(world, (bx, by, bz)) {
            placed += 1;
        }
        for _ in 0..count {
            let dx = crate::entity::rand_int(rng, 3) as i32 - 1;
            let dy = crate::entity::rand_int(rng, 3) as i32 - 1;
            let dz = crate::entity::rand_int(rng, 3) as i32 - 1;
            if place_fire_at(world, (bx + dx, by + dy, bz + dz)) {
                placed += 1;
            }
        }
        self.blocks_set_on_fire += placed;
        placed
    }

    /// L'AABB de dégâts Vanilla : `[x−3, y−3, z−3] .. [x+3, y+9, z+3]`.
    pub fn damage_bounds(&self) -> (Vector3<f32>, Vector3<f32>) {
        let min = Vector3::new(
            self.position.x - DAMAGE_RADIUS,
            self.position.y - DAMAGE_RADIUS,
            self.position.z - DAMAGE_RADIUS,
        );
        let max = Vector3::new(
            self.position.x + DAMAGE_RADIUS,
            self.position.y + 6.0 + DAMAGE_RADIUS,
            self.position.z + DAMAGE_RADIUS,
        );
        (min, max)
    }

    /// Point touché par `entity.thunderHit` (centre de l'entité).
    pub fn hits(&self, pos: Vector3<f32>) -> bool {
        let (min, max) = self.damage_bounds();
        pos.x >= min.x
            && pos.x <= max.x
            && pos.y >= min.y
            && pos.y <= max.y
            && pos.z >= min.z
            && pos.z <= max.z
    }
}

/// `RandomSource.nextLong()` depuis le PRNG xorshift du monde : deux tirages
/// 32 bits concaténés (aucune valeur inventée, seulement l'adaptation au RNG
/// du moteur, qui n'est pas un `LegacyRandomSource`).
fn next_long(rng: &mut u32) -> i64 {
    let hi = next_u32(rng) as u64;
    let lo = next_u32(rng) as u64;
    ((hi << 32) | lo) as i64
}

fn next_u32(rng: &mut u32) -> u32 {
    let mut x = *rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    x
}

/// `ClientLevel.tick` : `if (skyFlashTime > 0) skyFlashTime--`.
pub fn tick_sky_flash(time: &mut i32) {
    if *time > 0 {
        *time -= 1;
    }
}

/// Garde d'apparition : `isRaining() && isThundering()`.
pub fn storm_allows_lightning(raining: bool, thundering: bool) -> bool {
    raining && thundering
}

/// Hauteur `Heightmap.Types.MOTION_BLOCKING` d'une colonne (premier `y`
/// libre au-dessus du bloc le plus haut solide/fluide). Les chunks chargés
/// font foi ; un chunk absent retombe sur la heightmap du générateur.
fn motion_blocking_height(world: &World, x: i32, z: i32) -> i32 {
    use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
    let cx = x.div_euclid(CHUNK_SIZE_X as i32);
    let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
    let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    if let Some(chunk_arc) = world.get_chunk(cx, cz) {
        if let Ok(chunk) = chunk_arc.lock() {
            for y in (0..CHUNK_SIZE_Y).rev() {
                let state = chunk.get_state(lx, y, lz);
                let block = crate::world::block::block_of_state(state);
                if crate::world::gen::chunk_gen::is_motion_blocking_state(state)
                    || crate::world::gen::blocks::is_fluid_block(block)
                {
                    return y as i32 + 1;
                }
            }
            return 0;
        }
    }
    world.get_height(x as f32 + 0.5, z as f32 + 0.5)
}

/// `Heightmap.Types.WORLD_SURFACE` - 1 : `y` du bloc non-air le plus haut de
/// la colonne (`-1` si la colonne est vide).
fn world_surface_top(world: &World, x: i32, z: i32) -> i32 {
    use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
    let cx = x.div_euclid(CHUNK_SIZE_X as i32);
    let cz = z.div_euclid(CHUNK_SIZE_Z as i32);
    let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    if let Some(chunk_arc) = world.get_chunk(cx, cz) {
        if let Ok(chunk) = chunk_arc.lock() {
            for y in (0..CHUNK_SIZE_Y).rev() {
                let state = chunk.get_state(lx, y, lz);
                if !crate::world::block::is_air_state(state) {
                    return y as i32;
                }
            }
            return -1;
        }
    }
    motion_blocking_height(world, x, z) - 1
}

/// `ServerLevel.findLightningRod(pos)` : POI `LIGHTNING_ROD` le plus proche
/// dans 128 blocs dont le `y` est la surface `WORLD_SURFACE - 1` de sa
/// colonne (un paratonnerre recouvert n'attire pas la foudre). Renvoie
/// `rod.above(1)`.
pub fn find_lightning_rod(world: &World, pos: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
    const SEARCH_RADIUS: f64 = 128.0;
    let max_sq = (SEARCH_RADIUS * SEARCH_RADIUS) as i64;
    let mut best: Option<((i32, i32, i32), i64)> = None;
    for record in world.pois().iter() {
        if record.kind != crate::world::poi::PoiType::LightningRod {
            continue;
        }
        let (rx, ry, rz) = (record.pos.x, record.pos.y, record.pos.z);
        let dx = (rx as i64) - (pos.0 as i64);
        let dy = (ry as i64) - (pos.1 as i64);
        let dz = (rz as i64) - (pos.2 as i64);
        let dist_sq = dx * dx + dy * dy + dz * dz;
        if dist_sq > max_sq {
            continue;
        }
        let state = world.get_state_world(rx, ry, rz);
        let block = crate::world::block::block_of_state(state);
        if crate::minecraft_data::block_name(block) != "lightning_rod" {
            continue;
        }
        if ry != world_surface_top(world, rx, rz) {
            continue;
        }
        match best {
            None => best = Some(((rx, ry, rz), dist_sq)),
            Some((bpos, bdist)) => {
                if dist_sq < bdist || (dist_sq == bdist && (rx, ry, rz) < bpos) {
                    best = Some(((rx, ry, rz), dist_sq));
                }
            }
        }
    }
    best.map(|((x, y, z), _)| (x, y + 1, z))
}

/// Candidat `LivingEntity` pour `ServerLevel.findLightningTargetAround` :
/// `blockPosition()` (pieds arrondis) et AABB d'entité (coordonnées moteur).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningTargetCandidate {
    pub block_pos: (i32, i32, i32),
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
}

/// `ServerLevel.findLightningTargetAround(pos)` : hauteur `MOTION_BLOCKING` de
/// la colonne, redirection vers le paratonnerre POI le plus proche s'il
/// existe, sinon entité vivante à ciel ouvert dans l'AABB de la colonne
/// gonflée de 3 (`LivingEntity` fourni par l'appelant) ; sans entité, la
/// colonne elle-même.
pub fn find_lightning_target_around_with_candidates(
    world: &World,
    pos: (i32, i32, i32),
    candidates: &[LightningTargetCandidate],
    rng: &mut u32,
) -> (i32, i32, i32) {
    let blockpos = (
        pos.0,
        motion_blocking_height(world, pos.0, pos.2),
        pos.2,
    );
    if let Some(rod) = find_lightning_rod(world, blockpos) {
        return rod;
    }
    // AABB `(blockpos, (x, maxBuildHeight, z)).inflate(3.0)` : hauteur max =
    // 384 blocs moteur (y local 0..=383).
    let min_x = blockpos.0 as f32 - 3.0;
    let max_x = blockpos.0 as f32 + 3.0;
    let min_y = blockpos.1 as f32 - 3.0;
    let max_y = 383.0 + 3.0;
    let min_z = blockpos.2 as f32 - 3.0;
    let max_z = blockpos.2 as f32 + 3.0;
    let mut eligible: Vec<(i32, i32, i32)> = Vec::new();
    for candidate in candidates {
        // Intersection AABB d'entité / boîte de recherche (inclusive comme
        // `AABB.intersects`).
        if candidate.aabb_max[0] < min_x
            || candidate.aabb_min[0] > max_x
            || candidate.aabb_max[1] < min_y
            || candidate.aabb_min[1] > max_y
            || candidate.aabb_max[2] < min_z
            || candidate.aabb_min[2] > max_z
        {
            continue;
        }
        // `canSeeSky(entity.blockPosition())`.
        if !crate::world::block::environment::sky_open(world, candidate.block_pos) {
            continue;
        }
        eligible.push(candidate.block_pos);
    }
    if !eligible.is_empty() {
        let index = crate::entity::rand_int(rng, eligible.len() as u32) as usize;
        return eligible[index.min(eligible.len() - 1)];
    }
    // `if (blockpos.getY() == getMinBuildHeight() - 1) blockpos = blockpos.above(2)` :
    // en coordonnées moteur, le bas du monde est `y = 0` (repli documenté).
    if blockpos.1 <= 0 {
        return (blockpos.0, blockpos.1 + 2, blockpos.2);
    }
    blockpos
}

/// Variante sans entité (API historique / tests) :
/// [`find_lightning_target_around_with_candidates`] avec une liste vide.
pub fn find_lightning_target_around(world: &World, pos: (i32, i32, i32)) -> (i32, i32, i32) {
    let mut rng = 0u32;
    find_lightning_target_around_with_candidates(world, pos, &[], &mut rng)
}

/// Tente l'apparition d'un éclair (`ServerLevel.tickChunk`, branche thunder).
///
/// `weather` est la météo du moteur (0 clair, 1 pluie, 2 orage). Retourne
/// `None` hors orage (aucun tirage), sinon un éclair positionné sur la cible
/// de `findLightningTargetAround` (colonne `MOTION_BLOCKING` ou paratonnerre
/// POI redirigé). `isRainingAt` exige une précipitation `RAIN` du biome et une
/// position au-dessus de la heightmap de surface.
pub fn try_spawn(
    world: &World,
    player: Vector3<f32>,
    weather: u8,
    rng: &mut u32,
) -> Option<LightningBolt> {
    try_spawn_with_candidates(world, player, weather, rng, &[])
}

/// Variante de [`try_spawn`] avec les entités vivantes candidates à
/// `findLightningTargetAround` (joueur + mobs vivants fournis par l'app).
pub fn try_spawn_with_candidates(
    world: &World,
    player: Vector3<f32>,
    weather: u8,
    rng: &mut u32,
    candidates: &[LightningTargetCandidate],
) -> Option<LightningBolt> {
    if !storm_allows_lightning(weather >= 1, weather >= 2)
        || world.dimension != Dimension::Overworld
    {
        return None;
    }

    // Débit agrégé : `1/100000` par chunk tické ; on approxime le nombre de
    // chunks par le carré de `simulationDistance` autour du joueur.
    let radius = world.simulation_distance.clamp(1, 32);
    let side = (2 * radius + 1) as u32;
    let chunks = side * side;
    if crate::entity::rand_int(rng, 100_000) >= chunks {
        return None;
    }

    let chunk_x = (player.x.floor() as i32 >> 4)
        + crate::entity::rand_int(rng, side) as i32
        - radius;
    let chunk_z = (player.z.floor() as i32 >> 4)
        + crate::entity::rand_int(rng, side) as i32
        - radius;
    let x = (chunk_x << 4) + crate::entity::rand_int(rng, 16) as i32;
    let z = (chunk_z << 4) + crate::entity::rand_int(rng, 16) as i32;

    // `findLightningTargetAround` : heightmap `MOTION_BLOCKING` réelle des
    // chunks chargés (repli générateur), redirection paratonnerre POI puis
    // entité vivante à ciel ouvert dans l'AABB gonflée de 3.
    let (tx, y, tz) =
        find_lightning_target_around_with_candidates(world, (x, 0, z), candidates, rng);
    if !(0..=383).contains(&y) {
        return None;
    }

    // `isRainingAt` : ciel visible (y au-dessus de la heightmap de surface) +
    // biome dont la précipitation est `RAIN` (pas de neige).
    if !is_raining_at(world, tx, y, tz) {
        return None;
    }

    Some(LightningBolt::new(
        Vector3::new(tx as f32 + 0.5, y as f32, tz as f32 + 0.5),
        false,
        rng,
    ))
}

/// `Level.isRainingAt` (sous-ensemble moteur) : précipitation `RAIN` du biome
/// et position à ciel ouvert (au-dessus de la heightmap de surface).
fn is_raining_at(world: &World, x: i32, y: i32, z: i32) -> bool {
    let surface = motion_blocking_height(world, x, z);
    if surface > y {
        return false;
    }
    crate::world::gen::with_world_gen(world.generator.seed(), |g| {
        let id = g.biome_at(x, y, z);
        crate::world::gen::biome::biome(id)
            .map(|b| b.has_precipitation && !b.cold_enough_to_snow(x, y, z))
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructeur_deterministe_et_flashs_vanilla() {
        let mut a = 42u32;
        let mut b = 42u32;
        let p = Vector3::new(8.5, 70.0, 8.5);
        let l1 = LightningBolt::new(p, false, &mut a);
        let l2 = LightningBolt::new(p, false, &mut b);
        assert_eq!(l1.seed, l2.seed, "même RNG → même graine");
        assert_eq!(l1.flashes, l2.flashes);
        assert_eq!(l1.life, START_LIFE);
        assert!((1..=3).contains(&l1.flashes), "flashes = nextInt(3)+1");
        assert!(!l1.visual_only);
    }

    #[test]
    fn duree_de_vie_et_damage_une_seule_fois() {
        let mut rng = 7u32;
        let mut bolt = LightningBolt::new(Vector3::new(0.0, 64.0, 0.0), false, &mut rng);

        let t1 = bolt.tick(&mut rng);
        assert!(t1.first_tick);
        assert_eq!(bolt.life, 1);
        assert!(t1.flash);
        assert!(t1.damage, "premier tick : dégâts");
        assert_eq!(t1.fire, Some(4), "difficulté normale : feu ×4");

        let t2 = bolt.tick(&mut rng);
        assert!(!t2.first_tick);
        assert_eq!(bolt.life, 0);
        assert!(t2.flash);
        assert!(!t2.damage, "invulnérabilité : pas de second coup");

        let t3 = bolt.tick(&mut rng);
        assert_eq!(t3.flash, bolt.life >= 0);
        // Une reprise éventuelle remet `life = 1` et change la graine.
        if t3.restarted {
            assert_eq!(bolt.life, 1);
            assert!(bolt.hit_done, "les dégâts ne sont pas réappliqués");
        } else {
            assert_eq!(bolt.life, -1);
        }
    }

    #[test]
    fn eclair_finit_par_disparaitre_et_ne_depasse_pas_ses_flashs() {
        let mut rng = 99u32;
        let mut bolt = LightningBolt::new(Vector3::new(0.0, 64.0, 0.0), false, &mut rng);
        let flashes0 = bolt.flashes;
        let mut ticks = 0;
        loop {
            let t = bolt.tick(&mut rng);
            ticks += 1;
            if t.finished {
                break;
            }
            assert!(ticks < 10_000, "l'éclair doit finir par disparaître");
        }
        assert!(ticks >= START_LIFE as usize + 1);
        assert_eq!(bolt.life, -1);
        assert_eq!(bolt.flashes, 0);
        assert!(bolt.flashes <= flashes0);
    }

    #[test]
    fn visual_only_ni_feu_ni_degats() {
        let mut rng = 3u32;
        let mut bolt = LightningBolt::new(Vector3::new(0.0, 64.0, 0.0), true, &mut rng);
        let t = bolt.tick(&mut rng);
        assert_eq!(t.fire, None);
        assert!(!t.damage);
        assert!(t.flash, "le flash client reste actif");
    }

    #[test]
    fn flash_de_ciel_decroit_jusqua_zero() {
        let mut t = 2;
        tick_sky_flash(&mut t);
        assert_eq!(t, 1);
        tick_sky_flash(&mut t);
        assert_eq!(t, 0);
        tick_sky_flash(&mut t);
        assert_eq!(t, 0, "jamais négatif");
    }

    #[test]
    fn pas_d_eclair_sans_orage() {
        assert!(!storm_allows_lightning(false, false));
        assert!(!storm_allows_lightning(true, false));
        assert!(!storm_allows_lightning(false, true));
        assert!(storm_allows_lightning(true, true));
    }

    fn world_with_chunk() -> (World, i32) {
        let mut w = World::new();
        w.get_or_create_chunk(0, 0);
        let mut top = 383;
        while top > 0
            && crate::world::block::is_air_state(w.get_state_world(8, top, 8))
        {
            top -= 1;
        }
        (w, top)
    }

    #[test]
    fn paratonnerre_poi_redirige_la_cible_de_la_foudre() {
        let (mut world, top) = world_with_chunk();
        let rod = crate::minecraft_data::id_by_name("lightning_rod").unwrap();
        let pos = crate::world::gen::feature::Pos::new(8, top, 8);
        world.set_block_world(8, top, 8, rod);
        assert!(
            world
                .pois()
                .get(pos)
                .is_some_and(|r| r.kind == crate::world::poi::PoiType::LightningRod),
            "POI LIGHTNING_ROD créé à la pose"
        );
        assert_eq!(
            find_lightning_rod(&world, (8, top + 1, 8)),
            Some((8, top + 1, 8)),
            "paratonnerre en surface : renvoie rod.above(1)"
        );
        assert_eq!(
            find_lightning_target_around(&world, (8, 0, 8)),
            (8, top + 1, 8),
            "la colonne ciblée est redirigée sur le paratonnerre"
        );
        // Hors de 128 blocs : ignoré par findLightningRod.
        assert_eq!(find_lightning_rod(&world, (8, top + 1, 8 + 200)), None);
        // Recouvert d'un bloc : sa surface n'est plus WORLD_SURFACE - 1.
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        world.set_block_world(8, top + 1, 8, stone);
        assert_eq!(find_lightning_rod(&world, (8, top + 2, 8)), None);
        // Retrait du bloc : POI supprimé.
        let air = crate::world::chunk::BLOCK_AIR;
        world.set_block_world(8, top, 8, air);
        assert!(world.pois().get(pos).is_none(), "POI retiré à la casse");
    }

    #[test]
    fn cible_entite_vivante_a_ciel_ouvert_dans_l_aabb_gonflee_de_3() {
        let (mut world, top) = world_with_chunk();
        let air = crate::world::chunk::BLOCK_AIR;
        // Dégage la colonne x=10 au-dessus de la surface.
        for y in (top + 1)..384 {
            world.set_block_world(10, y, 8, air);
        }
        let y = top + 1;
        let candidate = LightningTargetCandidate {
            block_pos: (10, y, 8),
            aabb_min: [10.0, y as f32, 8.0],
            aabb_max: [10.6, y as f32 + 1.8, 8.6],
        };
        // Colonne (8, 8) : hauteur MOTION_BLOCKING = top + 1.
        let mut rng = 5u32;
        assert_eq!(
            find_lightning_target_around_with_candidates(
                &world,
                (8, 0, 8),
                &[candidate],
                &mut rng
            ),
            (10, y, 8),
            "entité vivante à ciel ouvert à ≤ 3 blocs : ciblée"
        );
        // Hors de l'AABB gonflée de 3 (x = 12) : ignorée.
        let far = LightningTargetCandidate {
            block_pos: (12, y, 8),
            aabb_min: [12.0, y as f32, 8.0],
            aabb_max: [12.6, y as f32 + 1.8, 8.6],
        };
        for yy in (y + 1)..384 {
            world.set_block_world(12, yy, 8, air);
        }
        let mut rng = 5u32;
        assert_eq!(
            find_lightning_target_around_with_candidates(
                &world,
                (8, 0, 8),
                &[far],
                &mut rng
            ),
            (8, y, 8),
            "hors AABB : repli sur la colonne"
        );
        // Candidat recouvert (canSeeSky faux) : ignoré.
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        world.set_block_world(10, y + 5, 8, stone);
        let mut rng = 5u32;
        assert_eq!(
            find_lightning_target_around_with_candidates(
                &world,
                (8, 0, 8),
                &[candidate],
                &mut rng
            ),
            (8, y, 8),
            "entité sous plafond : canSeeSky faux, repli colonne"
        );
        // Plusieurs candidats : tirage uniforme dans le RNG fourni.
        world.set_block_world(10, y + 5, 8, air);
        for yy in (y + 1)..384 {
            world.set_block_world(11, yy, 8, air);
        }
        let c2 = LightningTargetCandidate {
            block_pos: (11, y, 8),
            aabb_min: [11.0, y as f32, 8.0],
            aabb_max: [11.6, y as f32 + 1.8, 8.6],
        };
        let mut seen = std::collections::HashSet::new();
        for i in 0..32u32 {
            // États xorshift bien mélangés (les petites graines restent
            // proches de 0 sous xorshift).
            let mut rng = 0x9E37_79B9u32.wrapping_mul(i + 1);
            seen.insert(find_lightning_target_around_with_candidates(
                &world,
                (8, 0, 8),
                &[candidate, c2],
                &mut rng,
            ));
        }
        assert!(seen.contains(&(10, y, 8)), "candidat 1 atteignable");
        assert!(seen.contains(&(11, y, 8)), "candidat 2 atteignable");
        assert!(
            seen.iter().all(|p| *p == (10, y, 8) || *p == (11, y, 8)),
            "seuls les candidats valides sont choisis"
        );
    }

    #[test]
    fn aucun_eclair_par_temps_clair_sans_consommer_le_rng() {
        let world = World::new();
        let mut rng = 123_456u32;
        let before = rng;
        assert!(try_spawn(
            &world,
            Vector3::new(8.0, 70.0, 8.0),
            0, // clair
            &mut rng
        )
        .is_none());
        assert!(try_spawn(
            &world,
            Vector3::new(8.0, 70.0, 8.0),
            1, // pluie sans orage
            &mut rng
        )
        .is_none());
        assert_eq!(rng, before, "hors orage : aucun tirage");
    }

    #[test]
    fn boite_de_degats_vanilla() {
        let bolt = LightningBolt {
            position: Vector3::new(10.0, 64.0, 20.0),
            life: 2,
            seed: 0,
            flashes: 1,
            visual_only: false,
            blocks_set_on_fire: 0,
            hit_done: false,
        };
        let (min, max) = bolt.damage_bounds();
        assert_eq!(min, Vector3::new(7.0, 61.0, 17.0));
        assert_eq!(max, Vector3::new(13.0, 73.0, 23.0));
        assert!(bolt.hits(Vector3::new(10.0, 64.0, 20.0)));
        assert!(!bolt.hits(Vector3::new(10.0, 74.0, 20.0)));
        assert_eq!(bolt.strike_block(), (10, 63, 20));
    }
}
