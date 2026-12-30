// world/block/crops.rs - Croissance des cultures par **random ticks**.
//
// Vanilla fait pousser les cultures par random ticks (3 par section de 16³ et
// par tick) : `CropBlock.randomTick` exige une lumière brute ≥ 9, calcule
// `getGrowthSpeed` (ferme humide, densité de la même culture sur les 8
// voisins — `farmland` humide = 3, sec = 1, voisins ÷ 4, puis ÷ 2 si la même
// culture borde les deux axes ou un coin) et tire
// `nextInt(25 / speed + 1) == 0` pour avancer `age` d'un stade.
//
// Le passage de random ticks vit dans `world::tick` (`World::random_tick_pass`,
// alimenté par `World::tick` / `World::tick_random`) ; ce module porte le
// **comportement des cultures** :
//   - [`random_tick_crop_in_chunk`] : `CropBlock.randomTick` complet (lumière,
//     vitesse de croissance, tirage) pour le passage de random ticks ;
//   - [`random_tick_crop`] : variante locale sans monde du dispatch de
//     compatibilité `random_tick_state` (âge +1 sans lumière) ;
//   - [`neighbor_update`] : `BushBlock.updateShape`/`canSurvive` (support
//     `farmland` et lumière brute ≥ 8 ou `canSeeSky`, comme
//     `CropBlock.canSurvive`) ;
//   - [`random_tick_stem`] : `StemBlock.randomTick` complet (lumière,
//     `CropBlock.getGrowthSpeed`, âge < 7 → +1 ; âge 7 → fruit `pumpkin`/
//     `melon` sur une case d'air horizontale au-dessus de `farmland`/`#dirt`,
//     tige remplacée par `attached_pumpkin_stem`/`attached_melon_stem` avec
//     `facing` vers le fruit, ordre `Plane.HORIZONTAL` NORTH/EAST/SOUTH/WEST) ;
//   - [`crop_blocks`] : pré-filtre par palette (Vanilla `maybeHas`) ;
//   - [`crop_max_age`] : âge maximal par culture.
//
// `World::tick_crops` / `World::tick_crops_seeded` restent des wrappers de
// compatibilité (l'ancien tick planifié 1/100 est remplacé par les random
// ticks) : random ticks **restreints aux cultures**, sur tous les chunks
// chargés — pour la boucle de jeu pas encore recâblée sur `World::tick`.
use std::sync::OnceLock;

use crate::world::block::{
    block_of_state, default_state, edit_world, is_air_state, property, state_with,
};
use crate::world::block_entity::Pos;
use crate::world::world::{ChunkKey, World};

/// Cultures à propriété `age` : nom du bloc → âge maximal.
///
/// Vanilla `CropBlock` (blé 7, carottes/potatoes 7, betteraves 3) et
/// `StemBlock` (tiges de citrouille/melon 7). Les cannes à sucre et cactus
/// (`age` 0..15) poussent en **hauteur** (bloc au-dessus) : hors de ces random
/// ticks.
pub fn crop_max_age(block_name: &str) -> Option<u32> {
    match block_name {
        "wheat" | "carrots" | "potatoes" | "pumpkin_stem" | "melon_stem" => Some(7),
        "beetroots" => Some(3),
        "torchflower_crop" => Some(2),
        _ => None,
    }
}

/// `CropBlock.entityInside` / `PitcherCropBlock.entityInside` : un Ravager
/// (avec `mobGriefing`) détruit les cultures qu'il traverse. Les
/// `CropBlock` de 1.20.1 sont `wheat`, `carrots`, `potatoes`, `beetroots` et
/// `torchflower_crop` ; `pitcher_crop` a sa propre surcharge. Les tiges
/// (`StemBlock`), tiges attachées et `nether_wart` n'en font pas partie.
pub fn ravager_tramples(block: u16) -> bool {
    if !crate::world::block::is_installed() {
        return false;
    }
    matches!(
        crate::minecraft_data::block_name(block),
        "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop" | "pitcher_crop"
    )
}

/// Vrai si `block` est une tige de citrouille ou de melon (`StemBlock`).
pub fn is_stem_block(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "pumpkin_stem" | "melon_stem"
    )
}

/// Couple `(fruit, tige attachée)` d'une tige (`StemBlock.getFruit` /
/// `getAttachedStem`).
fn stem_fruit_blocks(block: u16) -> Option<(&'static str, &'static str)> {
    match crate::minecraft_data::block_name(block) {
        "pumpkin_stem" => Some(("pumpkin", "attached_pumpkin_stem")),
        "melon_stem" => Some(("melon", "attached_melon_stem")),
        _ => None,
    }
}

/// `Level.getRawBrightness(pos, 0)` : lumière brute ciel/bloc du chunk.
fn stem_light(world: &World, pos: Pos) -> u8 {
    let Some(chunk) = world.get_chunk(
        pos.0.div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32),
        pos.2.div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32),
    ) else {
        return 0;
    };
    if pos.1 < 0 || pos.1 >= crate::world::chunk::CHUNK_SIZE_Y as i32 {
        return 0;
    }
    let Ok(chunk) = chunk.lock() else {
        return 0;
    };
    let x = pos.0.rem_euclid(crate::world::chunk::CHUNK_SIZE_X as i32) as usize;
    let z = pos.2.rem_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32) as usize;
    let y = pos.1 as usize;
    chunk.sky_light(x, y, z).max(chunk.block_light(x, y, z))
}

/// `StemBlock.randomTick` (1.20.1) : lumière ≥ 9, tirage
/// `nextInt(25 / growth + 1) == 0` ; âge < 7 → +1 ; âge 7 → fruit sur une
/// direction horizontale tirée (`Plane.HORIZONTAL` : NORTH, EAST, SOUTH,
/// WEST) si la case est de l'air et le dessous `farmland` ou `#minecraft:dirt` ;
/// la tige devient `attached_*_stem` avec `facing` vers le fruit.
pub fn random_tick_stem(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    let Some((fruit, attached)) = stem_fruit_blocks(block) else {
        return dirty;
    };
    if stem_light(world, pos) < 9 {
        return dirty;
    }
    let speed = {
        let get = |dx: i32, dy: i32, dz: i32| {
            world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz)
        };
        crop_growth_speed(state, &get)
    };
    let bound = ((25.0 / speed) as u32).saturating_add(1).max(1);
    if crate::entity::rand_int(rng, bound) != 0 {
        return dirty;
    }
    let age = property(state, "age")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if age < 7 {
        let next_age = (age + 1).to_string();
        if let Some(next) = state_with(block, &[("age", next_age.as_str())]) {
            edit_world(world, pos, next, &mut dirty);
        }
        return dirty;
    }

    // `Direction.Plane.HORIZONTAL.getRandomDirection(random)`.
    const HORIZONTAL: [(&str, i32, i32); 4] = [
        ("north", 0, -1),
        ("east", 1, 0),
        ("south", 0, 1),
        ("west", -1, 0),
    ];
    let (facing, dx, dz) = HORIZONTAL[crate::entity::rand_int(rng, 4) as usize];
    let target = (pos.0 + dx, pos.1, pos.2 + dz);
    if !is_air_state(world.get_state_world(target.0, target.1, target.2)) {
        return dirty;
    }
    let below_state = world.get_state_world(target.0, target.1 - 1, target.2);
    let below = block_of_state(below_state);
    let below_ok = crate::minecraft_data::block_name(below) == "farmland"
        || crate::world::gen::tags::is_in_tag("minecraft:dirt", below);
    if !below_ok {
        return dirty;
    }
    let (Some(fruit_id), Some(attached_id)) = (
        crate::minecraft_data::id_by_name(fruit),
        crate::minecraft_data::id_by_name(attached),
    ) else {
        return dirty;
    };
    let Some(attached_state) = state_with(attached_id, &[("facing", facing)]) else {
        return dirty;
    };
    edit_world(world, target, default_state(fruit_id), &mut dirty);
    edit_world(world, pos, attached_state, &mut dirty);
    dirty
}

/// Bloc `id` est-il une culture à `age` ? (`None` si ce n'est pas une culture).
pub fn crop_of(block_id: u16) -> Option<u32> {
    crop_max_age(crate::minecraft_data::block_name(block_id))
}

/// Ensemble des blocs de culture, pour le **pré-filtre par palette** du
/// passage de random ticks (aucun bloc de cette liste → chunk ignoré en
/// O(palette), Vanilla `LevelChunkSection.maybeHas`).
pub(crate) fn crop_blocks() -> &'static [u16] {
    static BLOCKS: OnceLock<Vec<u16>> = OnceLock::new();
    BLOCKS.get_or_init(|| {
        let mut blocks: Vec<u16> = [
            "wheat",
            "carrots",
            "potatoes",
            "beetroots",
            "torchflower_crop",
            "pumpkin_stem",
            "melon_stem",
        ]
        .iter()
        .filter_map(|n| crate::minecraft_data::id_by_name(n))
        .collect();
        // Trié pour `Chunk::contains_any_block_sorted` (pré-filtre par palette).
        blocks.sort_unstable();
        blocks
    })
}

/// Random tick d'une **culture** (Vanilla `CropBlock.randomTick`) : `age` + 1
/// tant que l'âge maximal n'est pas atteint.
///
/// Renvoie le nouvel état, ou `None` si l'état n'est pas une culture ou est
/// déjà à l'âge maximal (saturation). Appelé par le dispatch
/// [`crate::world::block::random_tick_state`].
/// `CropBlock.getGrowthSpeed` (1.20.1) : humidité des fermes voisines
/// (`1.0`, `3.0` si `moisture > 0`) et densité de la même culture (÷2 par axe).
/// `get(dx, dy, dz)` renvoie l'état voisin (air hors chunk).
pub fn crop_growth_speed(state: u16, get: &dyn Fn(i32, i32, i32) -> u16) -> f32 {
    let block = block_of_state(state);
    let farmland = crate::minecraft_data::id_by_name("farmland");
    let mut f = 1.0f32;
    for i in -1..=1 {
        for j in -1..=1 {
            let s = get(i, -1, j);
            let mut f1 = 0.0;
            if Some(block_of_state(s)) == farmland {
                f1 = 1.0;
                if property(s, "moisture")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0)
                    > 0
                {
                    f1 = 3.0;
                }
            }
            if i != 0 || j != 0 {
                f1 /= 4.0;
            }
            f += f1;
        }
    }
    let same = |s: u16| block_of_state(s) == block;
    let flag = same(get(-1, 0, 0)) || same(get(1, 0, 0));
    let flag1 = same(get(0, 0, -1)) || same(get(0, 0, 1));
    if flag && flag1 {
        f /= 2.0;
    } else {
        let diagonal = same(get(-1, 0, -1))
            || same(get(1, 0, -1))
            || same(get(1, 0, 1))
            || same(get(-1, 0, 1));
        if diagonal {
            f /= 2.0;
        }
    }
    f
}

/// `CropBlock.randomTick` complet : lumière ≥ 9 et tirage
/// `nextInt(25 / growth + 1) == 0`. Les voisins hors chunk comptent comme de
/// l'air (le random tick ne verrouille qu'un chunk à la fois — limite moteur
/// documentée, les cultures intérieures sont exactes).
pub fn random_tick_crop_in_chunk(
    state: u16,
    x: usize,
    y: usize,
    z: usize,
    chunk: &crate::world::chunk::Chunk,
    rng: &mut u32,
) -> Option<u16> {
    let block = block_of_state(state);
    let max_age = crop_of(block)?;
    let age = property(state, "age")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if age >= max_age {
        return None;
    }
    // `TorchflowerCropBlock.randomTick` : `if (random.nextInt(3) != 0) super.randomTick(...)`
    // (un tirage sur 3 annule la croissance avant tout autre tirage).
    let is_torchflower = name_is_torchflower(block);
    if is_torchflower && crate::entity::rand_int(rng, 3) == 0 {
        return None;
    }
    // `level.getRawBrightness(pos, 0) >= 9` (sans l'obscurité nocturne
    // temporelle : lumière brute ciel/bloc du chunk).
    let light = chunk.sky_light(x, y, z).max(chunk.block_light(x, y, z));
    if light < 9 {
        return None;
    }
    let get = |dx: i32, dy: i32, dz: i32| -> u16 {
        let nx = x as i32 + dx;
        let ny = y as i32 + dy;
        let nz = z as i32 + dz;
        if !(0..crate::world::chunk::CHUNK_SIZE_X as i32).contains(&nx)
            || !(0..crate::world::chunk::CHUNK_SIZE_Z as i32).contains(&nz)
            || ny < 0
            || ny >= crate::world::chunk::CHUNK_SIZE_Y as i32
        {
            return 0;
        }
        chunk.get_state(nx as usize, ny as usize, nz as usize)
    };
    let speed = crop_growth_speed(state, &get);
    let bound = (25.0 / speed) as u32 + 1;
    if crate::entity::rand_int(rng, bound.max(1)) != 0 {
        return None;
    }
    let next_age = age + 1;
    if is_torchflower && next_age >= 2 {
        return crate::minecraft_data::id_by_name("torchflower").map(default_state);
    }
    let next_age = next_age.to_string();
    state_with(block, &[("age", next_age.as_str())])
}

/// Vrai si `block` est la culture `torchflower_crop` (`TorchflowerCropBlock`).
fn name_is_torchflower(block: u16) -> bool {
    crate::minecraft_data::block_name(block) == "torchflower_crop"
}

pub fn random_tick_crop(state: u16) -> Option<u16> {
    let block = block_of_state(state);
    let max_age = crop_of(block)?;
    let age = property(state, "age")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if age >= max_age {
        return None;
    }
    let next_age = age + 1;
    if name_is_torchflower(block) && next_age >= 2 {
        return crate::minecraft_data::id_by_name("torchflower").map(default_state);
    }
    let next_age = next_age.to_string();
    state_with(block, &[("age", next_age.as_str())])
}

/// Vrai si `block` est une culture ou une tige attachée (`AttachedStemBlock`),
/// toutes soumises à `BushBlock.canSurvive` sur `farmland`.
fn is_tended_crop(block: u16) -> bool {
    crop_of(block).is_some()
        || matches!(
            crate::minecraft_data::block_name(block),
            "attached_pumpkin_stem" | "attached_melon_stem"
        )
}

/// `CropBlock.canSurvive` (l.134-135) : `getRawBrightness(pos, 0) >= 8 ||
/// canSeeSky(pos)`. Convention du moteur (comme `PitcherCropBlock`) : le
/// maximum lumière ciel/bloc du chunk (`get_light_world`) et `ciel == 15`
/// pour `canSeeSky`.
fn sufficient_light(world: &World, pos: Pos) -> bool {
    let packed = world.get_light_world(pos.0, pos.1, pos.2);
    let sky = packed >> 4;
    let block = packed & 0x0F;
    sky.max(block) >= 8 || sky == 15
}

/// `BushBlock.canSurvive`/`updateShape` des cultures : support `farmland`
/// exact (`CropBlock.mayPlaceOn` / `StemBlock` / `AttachedStemBlock`) **et**
/// lumière suffisante (`CropBlock.canSurvive` : lumière brute ≥ 8 ou
/// `canSeeSky`). Retire la culture si l'une des conditions manque : poser un
/// toit au-dessus d'un blé le fait désormais arracher au `updateShape` du
/// voisin, comme Vanilla.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_tended_crop(block) {
        return dirty;
    }
    let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
    let below_ok =
        crate::minecraft_data::block_name(block_of_state(below)) == "farmland";
    if !below_ok || !sufficient_light(world, pos) {
        // `updateOrDestroy` → `destroyBlock(pos, true)` : la culture arrachée
        // laisse son butin (graines + récolte selon l'âge).
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, crate::world::chunk::BLOCK_AIR, &mut dirty);
    }
    dirty
}

impl World {
    /// Compatibilité : un tick de croissance des cultures (à appeler à 20 Hz
    /// par la boucle de jeu avant son recâblage sur [`World::tick`]).
    ///
    /// **Random ticks restreints aux cultures** (`random_tick_speed` positions
    /// par section de 16³ et par tick), sur **tous** les chunks chargés (le
    /// rayon de simulation ne s'applique pas à ce wrapper). Renvoie les chunks
    /// dont au moins une culture a grandi, à re-mailler (le modèle dépend de
    /// `age`).
    pub fn tick_crops(&mut self) -> Vec<ChunkKey> {
        let mut rng = self.random_tick_rng;
        let grown = self.random_tick_pass(&mut rng, true);
        self.random_tick_rng = rng;
        grown
    }

    /// Variante **déterministe** de [`World::tick_crops`] : `rng` est le PRNG
    /// xorshift de l'appelant (`entity::rand01`), ce qui rend les tests
    /// reproductibles (mêmes positions tirées, mêmes stades gagnés).
    pub fn tick_crops_seeded(&mut self, rng: &mut u32) -> Vec<ChunkKey> {
        self.random_tick_pass(rng, true)
    }
}

/// Vérifie que le pré-filtre par palette couvre bien toutes les cultures
/// (`crop_blocks` ↔ `crop_max_age`) et que la croissance par random tick
/// sature à l'âge maximal.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};
    use crate::world::chunk::{BLOCK_STONE, BLOCK_WHEAT, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Remplit la section 0 (y 0..16) du chunk `(0, 0)` avec `state`.
    fn fill_section(world: &World, state: u16) {
        let arc = world.chunks[&(0, 0)].clone();
        let mut chunk = arc.lock().unwrap();
        for y in 0..16 {
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    chunk.set_state(x, y, z, state);
                    // Croissance : `getRawBrightness >= 9` (plein ciel).
                    chunk.set_light(x, y, z, crate::world::chunk::light::FULL_SKY);
                }
            }
        }
    }

    /// (nombre de tiges à 6, nombre de tiges à 7) dans le chunk `(0, 0)`.
    fn count_ages(world: &World) -> (u64, u64) {
        let arc = world.chunks[&(0, 0)].clone();
        let chunk = arc.lock().unwrap();
        let (mut six, mut seven) = (0u64, 0u64);
        for y in 0..CHUNK_SIZE_Y {
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    match property(chunk.get_state(x, y, z), "age") {
                        Some("6") => six += 1,
                        Some("7") => seven += 1,
                        _ => {}
                    }
                }
            }
        }
        (six, seven)
    }

    /// Âges maximaux Vanilla et blocs de culture résolus depuis les données.
    #[test]
    fn cultures_et_ages_maximaux() {
        data();
        assert_eq!(crop_max_age("wheat"), Some(7));
        assert_eq!(crop_max_age("carrots"), Some(7));
        assert_eq!(crop_max_age("potatoes"), Some(7));
        assert_eq!(crop_max_age("beetroots"), Some(3));
        assert_eq!(crop_max_age("stone"), None);
        // Toutes les cultures ont un bloc dans les données.
        for id in crop_blocks() {
            assert!(crop_of(*id).is_some(), "bloc {id} sans âge maximal");
        }
        assert!(crop_blocks().contains(&BLOCK_WHEAT));
    }

    /// `random_tick_crop` : +1 stade, `None` à l'âge maximal et pour un
    /// non-culture (dispatch `random_tick_state`).
    #[test]
    fn random_tick_crop_avance_et_sature() {
        data();
        let age0 = state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        let age1 = crate::world::block::random_tick_state(age0).expect("la culture avance");
        assert_eq!(property(age1, "age"), Some("1"));
        assert_eq!(block_of_state(age1), BLOCK_WHEAT);

        let max = state_with(BLOCK_WHEAT, &[("age", "7")]).unwrap();
        assert_eq!(crate::world::block::random_tick_state(max), None, "saturée");
        assert_eq!(
            crate::world::block::random_tick_state(default_state(BLOCK_STONE)),
            None
        );
        // Pas de culture dans les candidats du pré-filtre.
        assert!(!crop_blocks().contains(&BLOCK_STONE));
    }

    /// Le blé gagne des stades par random ticks et **sature** à l'âge max ; un
    /// chunk sans culture n'est pas touché (et ne renvoie rien).
    #[test]
    fn ble_grandit_par_random_tick_et_sature() {
        data();
        let mut world = World::with_seed(3);
        world.get_or_create_chunk(0, 0);
        // Section pleine de blé à l'avant-dernier stade : chaque random tick
        // qui tombe dedans mûrit une tige.
        let almost = state_with(BLOCK_WHEAT, &[("age", "6")]).unwrap();
        fill_section(&world, almost);
        world.set_random_tick_speed(3);

        let mut rng = 0x1234_5678u32;
        let mut grown_chunks = 0usize;
        // ~600 random ticks dans la section (3/tick) : des centaines de tiges
        // mûrissent sans jamais dépasser l'âge max.
        for _ in 0..200 {
            grown_chunks += world.tick_crops_seeded(&mut rng).len();
        }
        assert!(grown_chunks > 0, "des cultures doivent pousser");
        let (six, seven) = count_ages(&world);
        // `CropBlock.getGrowthSpeed` : culture entourée de cultures → 0.25,
        // donc `nextInt(100 + 1) == 0` (~1 % par random tick).
        assert!(seven >= 1, "{seven} tiges mûres après 600 random ticks");
        assert_eq!(six + seven, 4096, "aucune tige au-delà de l'âge max (7)");
        // Le chunk a été marqué sale (re-maillage du modèle de culture).
        assert!(world.chunks[&(0, 0)].lock().unwrap().dirty);
    }

    /// Culture déjà à l'âge maximal : plus aucun random tick (aucun chunk
    /// renvoyé, l'âge ne bouge pas).
    #[test]
    fn cultures_saturees_ne_poussent_plus() {
        data();
        let mut world = World::with_seed(4);
        world.get_or_create_chunk(0, 0);
        let ripe = state_with(BLOCK_WHEAT, &[("age", "7")]).unwrap();
        let farmland = crate::minecraft_data::id_by_name("farmland").unwrap();
        world.set_block_world(4, 299, 4, farmland);
        world.set_block_world(5, 299, 4, farmland);
        world.set_state_world(4, 300, 4, ripe);
        world.set_state_world(5, 300, 4, ripe);
        let mut rng = 42u32;
        for _ in 0..50 {
            assert!(
                world.tick_crops_seeded(&mut rng).is_empty(),
                "âge max = plus de random tick"
            );
        }
        assert_eq!(property(world.get_state_world(4, 300, 4), "age"), Some("7"));
    }

    /// Un chunk **sans** culture ne renvoie aucun chunk à re-mailler (et ne
    /// tire aucun échantillon : pré-filtre par palette).
    #[test]
    fn chunk_sans_culture_ignore() {
        data();
        let mut world = World::with_seed(5);
        world.get_or_create_chunk(0, 0);
        world.set_block_world(4, 300, 4, BLOCK_STONE);
        let mut rng = 42u32;
        let samples = world.random_tick_samples;
        assert!(world.tick_crops_seeded(&mut rng).is_empty());
        assert_eq!(world.random_tick_samples, samples, "chunk ignoré (palette)");
    }

    /// Sans lumière (`getRawBrightness < 9`), aucune croissance même avec un
    /// grand nombre de random ticks (`CropBlock.randomTick`).
    #[test]
    fn culture_sans_lumiere_ne_pousse_pas() {
        data();
        let mut world = World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        let almost = state_with(BLOCK_WHEAT, &[("age", "6")]).unwrap();
        let farmland = crate::minecraft_data::id_by_name("farmland").unwrap();
        world.set_block_world(4, 299, 4, farmland);
        world.set_state_world(4, 300, 4, almost);
        // Le chunk neuf est initialisé à `FULL_SKY` : force l'obscurité.
        {
            let arc = world.chunks[&(0, 0)].clone();
            let mut chunk = arc.lock().unwrap();
            chunk.set_light(4, 300, 4, 0);
        }
        let mut rng = 0xDEAD_BEEFu32;
        for _ in 0..1000 {
            assert!(
                world.tick_crops_seeded(&mut rng).is_empty(),
                "pas de croissance dans l'obscurité"
            );
        }
        assert_eq!(property(world.get_state_world(4, 300, 4), "age"), Some("6"));
    }

    /// `tick_crops` (non déterministe) fait mûrir une culture.
    #[test]
    fn tick_crops_global_fait_pousser() {
        data();
        let mut world = World::with_seed(6);
        world.get_or_create_chunk(0, 0);
        let almost = state_with(BLOCK_WHEAT, &[("age", "6")]).unwrap();
        fill_section(&world, almost);
        let mut grew = false;
        // ~1 % par random tick : 1000 passages suffisent largement.
        for _ in 0..1000 {
            if !world.tick_crops().is_empty() {
                grew = true;
                break;
            }
        }
        assert!(grew, "une culture doit mûrir avec la lumière et le tirage");
    }

    /// `StemBlock.randomTick` : âge 0 → 1, puis à 7 pose une citrouille sur
    /// une case d'air horizontale au-dessus de `#dirt` et remplace la tige par
    /// `attached_pumpkin_stem[facing]` ; l'obscurité bloque tout.
    #[test]
    fn tige_de_citrouille_pousse_puis_donne_fruit_attache() {
        data();
        let stem_id = crate::minecraft_data::id_by_name("pumpkin_stem").unwrap();
        let age0 = state_with(stem_id, &[("age", "0")]).unwrap();
        assert_eq!(
            crate::world::block::random_tick_dispatch(age0),
            crate::world::block::RandomTickKind::World
        );
        let farmland = crate::minecraft_data::id_by_name("farmland").unwrap();
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();

        let mut world = World::with_seed(8);
        world.get_or_create_chunk(0, 0);
        world.set_block_world(4, 299, 4, farmland);
        world.set_state_world(4, 300, 4, age0);
        let mut rng = 0x1234_5678u32;
        let mut grew = false;
        for _ in 0..5_000 {
            let dirty = random_tick_stem(&mut world, (4, 300, 4), &mut rng);
            let state = world.get_state_world(4, 300, 4);
            if property(state, "age") == Some("1") {
                assert!(!dirty.is_empty());
                assert_eq!(block_of_state(state), stem_id);
                grew = true;
                break;
            }
        }
        assert!(grew, "la tige doit gagner un stade");

        // Tige mûre : les quatre voisins sont de l'air sur de la terre.
        let ripe = state_with(stem_id, &[("age", "7")]).unwrap();
        world.set_state_world(4, 300, 4, ripe);
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            world.set_block_world(4 + dx, 299, 4 + dz, dirt);
        }
        let mut facing = None;
        for _ in 0..20_000 {
            let _ = random_tick_stem(&mut world, (4, 300, 4), &mut rng);
            let state = world.get_state_world(4, 300, 4);
            if crate::minecraft_data::block_name(block_of_state(state))
                == "attached_pumpkin_stem"
            {
                facing = property(state, "facing").map(str::to_string);
                break;
            }
        }
        let facing = facing.expect("fruit attendu");
        let (dx, dz) = match facing.as_str() {
            "north" => (0, -1),
            "east" => (1, 0),
            "south" => (0, 1),
            "west" => (-1, 0),
            other => panic!("facing inattendu : {other}"),
        };
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(
                world.get_state_world(4 + dx, 300, 4 + dz)
            )),
            "pumpkin",
            "le fruit est posé dans la direction de facing"
        );

        // Obscurité : la tige mûre ne donne aucun fruit.
        let mut dark = World::with_seed(9);
        dark.get_or_create_chunk(0, 0);
        dark.set_block_world(4, 299, 4, farmland);
        dark.set_state_world(4, 300, 4, ripe);
        {
            let arc = dark.chunks[&(0, 0)].clone();
            arc.lock().unwrap().set_light(4, 300, 4, 0);
        }
        for _ in 0..1_000 {
            assert!(random_tick_stem(&mut dark, (4, 300, 4), &mut rng).is_empty());
        }
        assert_eq!(
            block_of_state(dark.get_state_world(4, 300, 4)),
            stem_id,
            "tige inchangée dans le noir"
        );
    }
    /// `CropBlock.getGrowthSpeed` : humidité du farmland, densité de la même
    /// culture (÷2 une fois si les deux axes ou une diagonale sont bordés).
    #[test]
    fn vitesse_de_croissance_formule_vanilla() {
        data();
        let wheat = crate::world::block::state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        let farmland_block = crate::minecraft_data::id_by_name("farmland").unwrap();
        let dry_farmland =
            crate::world::block::state_with(farmland_block, &[("moisture", "0")]).unwrap();
        let air = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("air").unwrap(),
        );
        let speed = |neighbors: &[(i32, i32)]| {
            let get = |dx: i32, dy: i32, dz: i32| -> u16 {
                if dy == -1 {
                    if dx >= -1 && dx <= 1 && dz >= -1 && dz <= 1 {
                        return dry_farmland;
                    }
                    return air;
                }
                if dy == 0 && neighbors.contains(&(dx, dz)) {
                    wheat
                } else {
                    air
                }
            };
            crop_growth_speed(wheat, &get)
        };
        // 9 farmlands sèches : centre 1 + 8 × (1/4) = 4.
        assert!((speed(&[]) - 4.0).abs() < 1e-6);
        // Même culture à l'est et au nord (deux axes) : ÷2 une seule fois.
        assert!((speed(&[(1, 0), (0, -1)]) - 2.0).abs() < 1e-6);
        // Même culture uniquement en diagonale nord-est : ÷2 (ancien code : 4).
        assert!((speed(&[(1, -1)]) - 2.0).abs() < 1e-6);
        // Une seule direction bordée sans diagonale : pas de division.
        assert!((speed(&[(1, 0)]) - 4.0).abs() < 1e-6);
    }

    /// `CropBlock.canSurvive`/`updateShape` : le retrait par hook de voisinage
    /// exige un `farmland` en dessous ; avec support, la culture reste.
    #[test]
    fn culture_supprimee_sans_farmland_et_conservee_avec() {
        data();
        let wheat = crate::world::block::state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        let mut world = World::with_seed(11);
        world.get_or_create_chunk(0, 0);
        // Sans farmland : le hook la retire.
        world.set_state_world(4, 300, 4, wheat);
        assert_eq!(world.get_block_world(4, 300, 4), crate::world::chunk::BLOCK_AIR);
        // Avec farmland : elle survit.
        world.set_block_world(5, 299, 4, crate::minecraft_data::id_by_name("farmland").unwrap());
        world.set_state_world(5, 300, 4, wheat);
        assert_eq!(
            property(world.get_state_world(5, 300, 4), "age"),
            Some("0")
        );
        // Retrait du farmland : le tick de voisinage retire la culture et
        // met son état en file de butin (`destroyBlock(pos, true)`).
        world.set_block_world(5, 299, 4, BLOCK_STONE);
        assert_eq!(world.get_block_world(5, 300, 4), crate::world::chunk::BLOCK_AIR);
        assert!(
            world
                .take_piston_drops()
                .iter()
                .any(|&(p, s)| p == (5, 300, 4) && s == wheat),
            "butin de la culture en file"
        );
    }

    /// `CropBlock.canSurvive` : lumière brute < 8 sans `canSeeSky` (toit posé
    /// au-dessus) → la culture est arrachée par le hook de voisinage ; une
    /// lumière de bloc ≥ 8 la maintient.
    #[test]
    fn culture_supprimee_dans_l_obscurite_et_conservee_avec_lumiere() {
        data();
        let wheat = crate::world::block::state_with(BLOCK_WHEAT, &[("age", "0")]).unwrap();
        let mut world = World::with_seed(12);
        world.get_or_create_chunk(0, 0);
        let farmland = crate::minecraft_data::id_by_name("farmland").unwrap();
        world.set_block_world(4, 299, 4, farmland);
        world.set_state_world(4, 300, 4, wheat);
        // Obscurité totale (ciel 0, bloc 0) : plus de « canSeeSky » (ciel 15).
        {
            let arc = world.chunks[&(0, 0)].clone();
            let mut chunk = arc.lock().unwrap();
            chunk.set_light(4, 300, 4, 0);
        }
        let dirty = neighbor_update(&mut world, (4, 300, 4));
        assert!(!dirty.is_empty(), "retrait sale le chunk");
        assert_eq!(world.get_block_world(4, 300, 4), crate::world::chunk::BLOCK_AIR);

        // Lumière de bloc 8 : `getRawBrightness >= 8` suffit sans ciel.
        {
            let arc = world.chunks[&(0, 0)].clone();
            let mut chunk = arc.lock().unwrap();
            chunk.set_light(
                4,
                300,
                4,
                crate::world::chunk::light::pack_light(0, 8),
            );
        }
        world.set_state_world(4, 300, 4, wheat);
        assert!(neighbor_update(&mut world, (4, 300, 4)).is_empty());
        assert_eq!(
            property(world.get_state_world(4, 300, 4), "age"),
            Some("0"),
            "culture conservée"
        );
    }

    /// `TorchflowerCropBlock` : âge max 2, `random_tick_crop` transforme
    /// l'âge 1 en bloc `torchflower`, pré-filtre et `crop_of` cohérents.
    #[test]
    fn fleur_de_torche_age_et_transition() {
        data();
        assert_eq!(crop_max_age("torchflower_crop"), Some(2));
        let id = crate::minecraft_data::id_by_name("torchflower_crop").unwrap();
        assert!(crop_blocks().contains(&id));
        assert_eq!(crop_of(id), Some(2));
        let age0 = state_with(id, &[("age", "0")]).unwrap();
        let age1 = state_with(id, &[("age", "1")]).unwrap();
        let next = random_tick_crop(age0).expect("âge 1");
        assert_eq!(block_of_state(next), id);
        assert_eq!(property(next, "age"), Some("1"));
        let torchflower = random_tick_crop(age1).expect("fleur de torche");
        assert_eq!(
            block_of_state(torchflower),
            crate::minecraft_data::id_by_name("torchflower").unwrap()
        );
    }

    /// `CropBlock.entityInside` / `PitcherCropBlock.entityInside` : les
    /// cultures (dont pitcher) sont piétinées par un Ravager, pas les tiges
    /// ni la verrue du Nether.
    #[test]
    fn ravager_detruit_les_cultures_mais_pas_les_tiges() {
        data();
        for name in [
            "wheat",
            "carrots",
            "potatoes",
            "beetroots",
            "torchflower_crop",
            "pitcher_crop",
        ] {
            let id = crate::minecraft_data::id_by_name(name).expect(name);
            assert!(ravager_tramples(id), "{name} doit être détruit");
        }
        for name in ["pumpkin_stem", "melon_stem", "nether_wart"] {
            let id = crate::minecraft_data::id_by_name(name).expect(name);
            assert!(!ravager_tramples(id), "{name} ne doit pas être détruit");
        }
    }
}
