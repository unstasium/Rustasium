// world/block/composter.rs - Composteur (`ComposterBlock`, 1.20.1).
//
// États : `level` 0-7 (rempli progressivement) et 8 = **prêt**.
//   - `use` avec un objet compostable : sous le niveau 7, tirage
//     `random < chance` (0,3 / 0,5 / 0,65 / 0,85 / 1,0) → `level + 1` ; à
//     niveau 0 un objet de chance > 0 monte **toujours** (condition Vanilla
//     `if ((i != 0 || !(f > 0.0F)) && !(random < f))`), aux niveaux 1..6 le
//     tirage peut échouer ; l'objet est consommé même si le tirage échoue
//     (`ComposterBlock.use`) ; au niveau 7, l'objet n'est pas consommé (le
//     bloc passe seul à 8) ;
//   - niveau 7 : `tick` après **20 ticks** → `level = 8` (`cycle(LEVEL)`) ;
//   - niveau 8 : `use` vide le composteur (`level = 0`) et produit un **bone
//     meal** (l'appelant le fait tomber : ce module n'a pas d'entités item) ;
//   - **hopper** (`ComposterBlock.InputContainer`, au-dessus) : niveau < 7 et
//     objet compostable → tirage puis `level + 1` éventuel, mais l'objet
//     poussé est **toujours consommé** (`setChanged` → `removeItemNoUpdate`) ;
//     le `levelEvent(1500)` est mis en file dans `World::pending_composter_fills` ;
//   - sortie comparateur = `level` (lue par `redstone::gate`).
//
// Les compostables couvrent la table Vanilla 1.20.1. L'interaction main/hopper
// est exposée à l'app (hors périmètre : `app::gameplay`, `block_entity::hopper`).
use crate::entity::rand01;
use crate::world::block::{block_of_state, edit_world, is_installed, property, state_with_over};
use crate::world::tick::{Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// Composteur prêt (`ComposterBlock.READY`).
pub const READY: u8 = 8;

/// Délai de maturation 7 → 8 (`ComposterBlock.tick`, 20 ticks).
pub const READY_DELAY: u32 = 20;

/// Résultat d'une interaction à la main (`ComposterBlock.use`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposterUse {
    /// Ce n'est pas un composteur / l'objet n'est pas compostable.
    Pass,
    /// Niveau 7 : le clic est consommé, mais l'objet n'est pas utilisé (le bloc
    /// va passer à 8 tout seul).
    Waiting,
    /// Objet consommé ; `filled` indique si le tirage a fait monter le niveau.
    Consumed { filled: bool },
    /// Niveau 8 vidé : l'appelant doit lâcher un bone meal.
    Harvested,
}

/// Bloc composteur (`0` si les données ne sont pas chargées).
pub fn composter_block() -> u16 {
    crate::minecraft_data::id_by_name("composter").unwrap_or(0)
}

/// Vrai si `block` est le composteur.
pub fn is_composter(block: u16) -> bool {
    is_installed() && block == composter_block()
}

/// Niveau 0-8 d'un état de composteur (`None` si ce n'est pas un composteur).
pub fn level(state: u16) -> Option<u8> {
    if !is_composter(block_of_state(state)) {
        return None;
    }
    property(state, "level")
        .and_then(|v| v.parse::<u8>().ok())
        .map(|v| v.min(READY))
}

/// Chance de compostage d'un objet (`ComposterBlock.COMPOSTABLES`), `None` si
/// l'objet n'est pas compostable. `item` est le nom technique Prismarine
/// (`"wheat"`, `"oak_leaves"`…).
pub fn compost_chance(item: &str) -> Option<f32> {
    const THIRTY: &[&str] = &[
        "jungle_leaves",
        "oak_leaves",
        "spruce_leaves",
        "dark_oak_leaves",
        "acacia_leaves",
        "cherry_leaves",
        "birch_leaves",
        "azalea_leaves",
        "mangrove_leaves",
        "oak_sapling",
        "spruce_sapling",
        "birch_sapling",
        "jungle_sapling",
        "acacia_sapling",
        "cherry_sapling",
        "dark_oak_sapling",
        "mangrove_propagule",
        "beetroot_seeds",
        "dried_kelp",
        "grass",
        "kelp",
        "melon_seeds",
        "pumpkin_seeds",
        "seagrass",
        "sweet_berries",
        "glow_berries",
        "wheat_seeds",
        "moss_carpet",
        "pink_petals",
        "small_dripleaf",
        "hanging_roots",
        "mangrove_roots",
        "torchflower_seeds",
        "pitcher_pod",
    ];
    const FIFTY: &[&str] = &[
        "dried_kelp_block",
        "tall_grass",
        "flowering_azalea_leaves",
        "cactus",
        "sugar_cane",
        "vine",
        "nether_sprouts",
        "weeping_vines",
        "twisting_vines",
        "melon_slice",
        "glow_lichen",
    ];
    const SIXTY_FIVE: &[&str] = &[
        "sea_pickle",
        "lily_pad",
        "pumpkin",
        "carved_pumpkin",
        "melon",
        "apple",
        "beetroot",
        "carrot",
        "cocoa_beans",
        "potato",
        "wheat",
        "brown_mushroom",
        "red_mushroom",
        "mushroom_stem",
        "crimson_fungus",
        "warped_fungus",
        "nether_wart",
        "crimson_roots",
        "warped_roots",
        "shroomlight",
        "dandelion",
        "poppy",
        "blue_orchid",
        "allium",
        "azure_bluet",
        "red_tulip",
        "orange_tulip",
        "white_tulip",
        "pink_tulip",
        "oxeye_daisy",
        "cornflower",
        "lily_of_the_valley",
        "wither_rose",
        "fern",
        "sunflower",
        "lilac",
        "rose_bush",
        "peony",
        "large_fern",
        "spore_blossom",
        "azalea",
        "moss_block",
        "big_dripleaf",
    ];
    const EIGHTY_FIVE: &[&str] = &[
        "hay_block",
        "brown_mushroom_block",
        "red_mushroom_block",
        "nether_wart_block",
        "warped_wart_block",
        "flowering_azalea",
        "bread",
        "baked_potato",
        "cookie",
        "torchflower",
        "pitcher_plant",
    ];
    const HUNDRED: &[&str] = &["cake", "pumpkin_pie"];

    if THIRTY.contains(&item) {
        Some(0.3)
    } else if FIFTY.contains(&item) {
        Some(0.5)
    } else if SIXTY_FIVE.contains(&item) {
        Some(0.65)
    } else if EIGHTY_FIVE.contains(&item) {
        Some(0.85)
    } else if HUNDRED.contains(&item) {
        Some(1.0)
    } else {
        None
    }
}

/// `random.nextDouble()` approché depuis le PRNG du monde (`u32`).
fn unit(rng: &mut u32) -> f32 {
    rand01(rng)
}

/// Écrit `level` et planifie la maturation 7 → 8.
fn set_level(world: &mut World, pos: Pos, state: u16, level: u8, dirty: &mut Vec<ChunkKey>) {
    let value = level.to_string();
    let Some(next) = state_with_over(state, &[("level", value.as_str())]) else {
        return;
    };
    if edit_world(world, pos, next, dirty) && level == 7 {
        world.schedule_block_tick(pos, composter_block(), READY_DELAY, TickPriority::Normal);
    }
}

/// `ComposterBlock.addItem` : tirage puis `level + 1` (max 7). Renvoie `true`
/// si le niveau a monté.
///
/// À niveau 0, Vanilla monte toujours (`if ((i != 0 || !(f > 0.0F)) && !(random
/// < f)) return state;` : le test aléatoire est court-circuité quand `i == 0`
/// et `f > 0`).
fn add_item(world: &mut World, pos: Pos, state: u16, item: &str, rng: &mut u32) -> bool {
    let Some(current) = level(state) else {
        return false;
    };
    if current >= 7 {
        return false;
    }
    let Some(chance) = compost_chance(item) else {
        return false;
    };
    if chance <= 0.0 {
        return false;
    }
    if current != 0 && unit(rng) >= chance {
        return false;
    }
    let mut dirty = Vec::new();
    set_level(world, pos, state, current + 1, &mut dirty);
    if !dirty.is_empty() {
        crate::world::game_event::emit(
            world,
            crate::world::game_event::GameEvent::BlockChange,
            [pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5],
            crate::world::game_event::GameEventContext::new(false, None),
        );
    }
    !dirty.is_empty()
}

/// Interaction à la main (`ComposterBlock.use`).
///
/// À partir de `level == 7`, un objet compostable est **consommé par le clic
/// sans être utilisé** (Vanilla `use` renvoie `SUCCESS` mais ne décrémente la
/// pile que sous le niveau 7) : le retour est [`ComposterUse::Waiting`].
pub fn use_item(world: &mut World, pos: Pos, item: &str, rng: &mut u32) -> ComposterUse {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let Some(current) = level(state) else {
        return ComposterUse::Pass;
    };
    if current == READY {
        let mut dirty = Vec::new();
        set_level(world, pos, state, 0, &mut dirty);
        return ComposterUse::Harvested;
    }
    if current >= 7 {
        return if compost_chance(item).is_some() {
            ComposterUse::Waiting
        } else {
            ComposterUse::Pass
        };
    }
    if compost_chance(item).is_none() {
        return ComposterUse::Pass;
    }
    ComposterUse::Consumed {
        filled: add_item(world, pos, state, item, rng),
    }
}

/// `ComposterBlock.InputContainer.setChanged` (insertion par un hopper
/// au-dessus) : `canPlaceItemThroughFace(UP)` exige un niveau < 7 et un objet
/// compostable. Le tirage décide de la montée de niveau, puis l'objet placé
/// dans le conteneur est **toujours retiré** (`removeItemNoUpdate(0)`), que le
/// tirage ait réussi ou non. Le `levelEvent(1500)` correspondant est empilé
/// dans `World::pending_composter_fills` pour l'app (son + particules).
///
/// Renvoie `true` si l'item a été accepté (donc à retirer du hopper).
pub fn insert_item(world: &mut World, pos: Pos, item: &str, rng: &mut u32) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let Some(current) = level(state) else {
        return false;
    };
    if current >= 7 || compost_chance(item).is_none() {
        return false;
    }
    let filled = add_item(world, pos, state, item, rng);
    world.pending_composter_fills.push((pos, filled));
    true
}

/// `ComposterBlock.extractProduce` : niveau 8 → niveau 0. Renvoie `true` si un
/// bone meal doit être lâché (l'app gère l'entité item).
pub fn harvest(world: &mut World, pos: Pos) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if level(state) != Some(READY) {
        return false;
    }
    let mut dirty = Vec::new();
    set_level(world, pos, state, 0, &mut dirty);
    true
}

/// `ComposterBlock.tick` : niveau 7 → 8 après [`READY_DELAY`], puis
/// `block.composter.ready` (mis en file dans `World::pending_composter_ready`).
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let mut dirty = Vec::new();
    if level(state) == Some(7) {
        set_level(world, pos, state, READY, &mut dirty);
        if !dirty.is_empty() {
            world.pending_composter_ready.push(pos);
        }
    }
    dirty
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

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    fn compost_state(level: u8) -> u16 {
        let text = level.to_string();
        state_with(composter_block(), &[("level", text.as_str())]).expect("état composteur")
    }

    /// Table Vanilla : quelques chances représentatives.
    #[test]
    fn table_des_chances() {
        assert_eq!(compost_chance("oak_leaves"), Some(0.3));
        assert_eq!(compost_chance("cactus"), Some(0.5));
        assert_eq!(compost_chance("wheat"), Some(0.65));
        assert_eq!(compost_chance("hay_block"), Some(0.85));
        assert_eq!(compost_chance("cake"), Some(1.0));
        assert_eq!(compost_chance("diamond"), None);
    }

    /// Niveau 0 + objet garanti (cake) → 1 ; l'objet est consommé même quand
    /// le tirage échoue. Niveau 7 → objet non consommé (`Waiting`), puis
    /// maturation à 8 après 20 ticks ; niveau 8 → bone meal + niveau 0.
    #[test]
    fn remplissage_maturation_et_recolte() {
        data();
        let mut world = empty_world(1);
        let pos = (8, 300, 8);
        world.set_state_world(pos.0, pos.1, pos.2, compost_state(0));
        let mut rng = 0x1234_5678;
        assert_eq!(
            use_item(&mut world, pos, "cake", &mut rng),
            ComposterUse::Consumed { filled: true }
        );
        assert_eq!(
            level(world.get_state_world(8, 300, 8)),
            Some(1),
            "cake remplit à coup sûr"
        );

        // À niveau 0, un objet de chance > 0 monte toujours (Vanilla
        // `!(i != 0 || !(f > 0))` court-circuite le tirage).
        for _ in 0..5 {
            world.set_state_world(8, 300, 8, compost_state(0));
            assert_eq!(
                use_item(&mut world, pos, "oak_leaves", &mut rng),
                ComposterUse::Consumed { filled: true },
                "niveau 0 : montée garantie"
            );
            assert_eq!(level(world.get_state_world(8, 300, 8)), Some(1));
        }
        // Tirage raté (niveau 1, chance 0.3) : objet consommé, niveau inchangé.
        let mut rng = 1;
        let mut failed = false;
        for _ in 0..40 {
            world.set_state_world(8, 300, 8, compost_state(1));
            if use_item(&mut world, pos, "oak_leaves", &mut rng)
                == (ComposterUse::Consumed { filled: false })
            {
                failed = true;
                assert_eq!(level(world.get_state_world(8, 300, 8)), Some(1));
                break;
            }
        }
        assert!(failed, "feuilles : un tirage échoue et consomme l'objet");

        // Niveau 6 + objet garanti → 7 : le tick de maturation (20) est posé ;
        // un nouveau clic au niveau 7 est consommé sans objet.
        world.set_state_world(8, 300, 8, compost_state(6));
        assert_eq!(
            use_item(&mut world, pos, "cake", &mut rng),
            ComposterUse::Consumed { filled: true }
        );
        assert_eq!(level(world.get_state_world(8, 300, 8)), Some(7));
        assert_eq!(
            use_item(&mut world, pos, "cake", &mut rng),
            ComposterUse::Waiting
        );
        assert_eq!(level(world.get_state_world(8, 300, 8)), Some(7));
        assert_eq!(
            world.ticks.len(),
            1,
            "un tick planifié de composteur (transition 7 → 8)"
        );
        for _ in 0..20 {
            world.tick();
        }
        assert_eq!(
            level(world.get_state_world(8, 300, 8)),
            Some(READY),
            "mûr après 20 ticks"
        );

        assert!(harvest(&mut world, pos), "récolte à 8");
        assert_eq!(level(world.get_state_world(8, 300, 8)), Some(0));
        assert!(!harvest(&mut world, pos), "rien à récolter à 0");
    }

    /// Hopper : niveau < 7 accepte un objet compostable et **consomme l'objet
    /// même si le tirage échoue** (`InputContainer.setChanged` retire toujours
    /// l'item du slot 0) ; à 7 le composteur ne prend plus rien ; un
    /// `levelEvent(1500)` est mis en file à chaque acceptation.
    #[test]
    fn insertion_hopper() {
        data();
        let mut world = empty_world(2);
        let pos = (8, 300, 8);
        world.set_state_world(8, 300, 8, compost_state(0));
        let mut rng = 7;
        assert!(
            insert_item(&mut world, pos, "cake", &mut rng),
            "insertion garantie consommée"
        );
        assert_eq!(level(world.get_state_world(8, 300, 8)), Some(1));
        assert_eq!(world.pending_composter_fills.pop(), Some((pos, true)));

        // Tirage raté au niveau 1 : l'objet est quand même accepté/consommé,
        // le niveau ne monte pas et le levelEvent(1500) porte success = false.
        let mut failed = false;
        for _ in 0..40 {
            world.set_state_world(8, 300, 8, compost_state(1));
            if insert_item(&mut world, pos, "oak_leaves", &mut rng) {
                if level(world.get_state_world(8, 300, 8)) == Some(1) {
                    failed = true;
                    assert_eq!(
                        world.pending_composter_fills.pop(),
                        Some((pos, false))
                    );
                    break;
                }
                world.pending_composter_fills.clear();
            }
        }
        assert!(failed, "tirage raté : accepté et consommé sans montée");

        world.set_state_world(8, 300, 8, compost_state(7));
        assert!(
            !insert_item(&mut world, pos, "cake", &mut rng),
            "niveau 7 : le hopper attend la maturation"
        );
        assert!(
            !insert_item(&mut world, pos, "diamond", &mut rng),
            "objet non compostable refusé"
        );
    }

    /// Maturation planifiée : le passage 7 → 8 met `pending_composter_ready`
    /// en file pour le son `block.composter.ready`.
    #[test]
    fn maturation_signale_le_son_ready() {
        data();
        let mut world = empty_world(3);
        let pos = (8, 300, 8);
        world.set_state_world(8, 300, 8, compost_state(7));
        world.schedule_block_tick(pos, composter_block(), READY_DELAY, TickPriority::Normal);
        for _ in 0..READY_DELAY {
            world.tick();
        }
        assert_eq!(level(world.get_state_world(8, 300, 8)), Some(READY));
        assert_eq!(world.pending_composter_ready.pop(), Some(pos));
    }

    /// Sortie analogique : `level` est directement lisible (comparateur).
    #[test]
    fn sortie_analogique() {
        data();
        for value in 0..=READY {
            assert_eq!(level(compost_state(value)), Some(value));
        }
        assert_eq!(level(default_state(composter_block())), Some(0));
        assert_eq!(level(default_state(crate::world::chunk::BLOCK_STONE)), None);
    }
}
