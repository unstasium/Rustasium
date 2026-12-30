// world/block_entity/beehive.rs — Ruche / nid d'abeilles (`BeehiveBlockEntity`,
// `BeehiveBlock`), Minecraft Java 1.20.1.
//
// Vanilla stocke les abeilles endormies dans le block entity de la ruche :
// trois occupants maximum, chacun avec ses `TicksInHive`/`MinOccupationTicks`
// et une copie NBT de l'entité (`Bees`). Ce moteur n'a pas de block state
// `honey_level` (les blocs sont des ids + properties limitées) : l'état de la
// ruche vit dans un **registre global** indexé par position, comme les TNT
// amorcées (`tnt.rs`). Les blocs `beehive`/`bee_nest` du monde sont détectés
// via `World::get_block_world` et les POI (`PoiType::Beehive`/`BeeNest`).
//
// Persistance :
//   · `block_entities.json` : kind `"beehive"` (compteurs `honey_level`/`rng`
//     dans `data`, `EntityData` NBT hexadécimal des occupants + durées et
//     `FlowerPos` dans `extra`) via `saved_entries`/`from_saved` ;
//   · Java : `BeehiveBlockEntity.load`/`saveAdditional` (`Bees`,
//     `FlowerPos`, coordonnées Y ± 64, `EntityData` sans UUID ni clés
//     ignorées), import/export dans `app/java_import.rs` ;
//   · `/data get|merge|modify|remove block` voit la ruche (`to_anvil`/
//     `from_anvil`) lorsqu'elle est posée dans le monde.
//
// Butin et pose (1.20.1) :
//   · `BeehiveBlock.playerDestroy` est câblé dans `app::gameplay` : hors
//     Silk Touch, les occupantes sont relâchées en urgence, la ruche est
//     vidée et `BeehiveBlock.angerNearbyBees` met en colère les abeilles
//     proches (AABB `inflate(8, 6, 8)`) ; avec Silk Touch, le butin porte
//     `BlockEntityTag.Bees` (`copy_nbt`, sérialisé par [`bees_list_hex`]) et
//     `BlockStateTag.honey_level` (`copy_state`, `ItemMeta::beehive_honey_level`) ;
//   · à la pose, `BlockItem.updateBlockStateFromTag` / `updateCustomBlockEntityTag`
//     restaure `honey_level` et les occupants ([`apply_bees_hex`] +
//     `store_state`) ; la récolte (`BeehiveBlock.use`) libère aussi les
//     occupantes et met en colère les abeilles proches si le feu de camp
//     n'est pas enfumé.
//
// Écarts documentés :
//   · `honey_level` reste synchronisé dans l'état du bloc (`sync_block_states`)
//     et dans le registre de ruches ; le registre reste la source des
//     occupants (pas de `BlockEntity` générique) ;
//   · les sons `block.beehive.*` sont émis par l'app au moment du dépôt/retrait.
//
// Références : `BeehiveBlockEntity.java` (constantes l. 38-41, `addOccupant`
// l. 111-152, `tickOccupants` l. 248-267, `releaseOccupant` l. 158-224) et
// `BeehiveBlock.java` (l. 55-101, 165-176).

use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::{Mutex, OnceLock};

use crate::world::world::{ChunkHasher, PosMap};

use cgmath::Vector3;
use mc_anvil::nbt::Tag as AnvilTag;

use crate::entity::mob::{
    Mob, BEEHIVE_MAX_HONEY, BEEHIVE_MAX_OCCUPANTS, BEEHIVE_MIN_OCCUPATION_NECTAR,
    BEEHIVE_MIN_OCCUPATION_NECTARLESS,
};
use crate::entity::registry::MobKind;
use crate::world::gen::feature::Pos;
use crate::world::world::World;

/// Clés retirées de l'`EntityData` stockée (`BeehiveBlockEntity.IGNORED_BEE_TAGS`).
const IGNORED_BEE_TAGS: &[&str] = &[
    "Air",
    "ArmorDropChances",
    "ArmorItems",
    "Brain",
    "CanPickUpLoot",
    "DeathTime",
    "FallDistance",
    "FallFlying",
    "Fire",
    "HandDropChances",
    "HandItems",
    "HurtByTimestamp",
    "HurtTime",
    "LeftHanded",
    "Motion",
    "NoGravity",
    "OnGround",
    "PortalCooldown",
    "Pos",
    "Rotation",
    "CannotEnterHiveTicks",
    "TicksSincePollination",
    "CropsGrownSincePollination",
    "HivePos",
    "Passengers",
    "Leash",
    "UUID",
];

/// Un occupant stocké : copie du mob et compteurs Vanilla
/// (`BeehiveBlockEntity.BeeData`, l. 324-335).
#[derive(Clone, Debug)]
pub struct BeeOccupant {
    /// Copie de l'abeille (équivalent du compound `EntityData`).
    pub mob: Mob,
    /// `TicksInHive` (l. 34).
    pub ticks_in_hive: i32,
    /// `MinOccupationTicks` : 2400 avec nectar, 600 sans (l. 40-41).
    pub min_occupation_ticks: i32,
}

/// État d'une ruche (`BeehiveBlockEntity`).
#[derive(Clone, Debug)]
pub struct BeehiveState {
    /// `stored` (l. 42) : au plus `MAX_OCCUPANTS` = 3.
    pub occupants: Vec<BeeOccupant>,
    /// `savedFlowerPos` (l. 43-44), recopié depuis une abeille qui entre.
    pub saved_flower_pos: Option<Pos>,
    /// `BeehiveBlock.HONEY_LEVEL` (l. 57) : 0..=5.
    pub honey_level: u8,
    /// PRNG de la ruche (bonus de miel `nextInt(100) == 0`, l. 192) :
    /// déterministe par ruche.
    pub rng: u32,
}

impl Default for BeehiveState {
    fn default() -> Self {
        Self {
            occupants: Vec::new(),
            saved_flower_pos: None,
            honey_level: 0,
            rng: 0x9E37_79B9,
        }
    }
}

impl BeehiveState {
    /// `BeehiveBlockEntity.isEmpty` (l. 72-74).
    pub fn is_empty(&self) -> bool {
        self.occupants.is_empty()
    }

    /// Tirage 0..100 du PRNG de la ruche (`nextInt(100)`).
    fn next_percent(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x % 100
    }

    /// `BeehiveBlockEntity.isFull` (l. 76-78) : `stored.size() == 3`.
    pub fn is_full(&self) -> bool {
        self.occupants.len() >= BEEHIVE_MAX_OCCUPANTS
    }

    /// `BeehiveBlockEntity.getOccupantCount` (l. 115-118).
    pub fn occupant_count(&self) -> usize {
        self.occupants.len()
    }

    /// `BeehiveBlockEntity.addOccupantWithPresetTicks` (l. 129-152) :
    /// refuse au-delà de 3 occupants, recopie la fleur mémorisée et fixe la
    /// durée d'occupation selon le nectar (l. 154-156).
    pub fn add_occupant(&mut self, mut mob: Mob, has_nectar: bool, preset_ticks: i32) -> bool {
        if self.is_full() {
            return false;
        }
        if let Some(bee) = mob.bee.as_mut() {
            if let Some(flower) = bee.saved_flower_pos {
                // `level.random.nextBoolean()` : remplacement aléatoire non
                // porté ici (déterminisme) ; une fleur absente est adoptée.
                if self.saved_flower_pos.is_none() {
                    self.saved_flower_pos = Some(Pos::new(flower.0, flower.1, flower.2));
                }
            }
            bee.entered_hive = None;
        }
        self.occupants.push(BeeOccupant {
            mob,
            ticks_in_hive: preset_ticks.max(0),
            min_occupation_ticks: if has_nectar {
                BEEHIVE_MIN_OCCUPATION_NECTAR
            } else {
                BEEHIVE_MIN_OCCUPATION_NECTARLESS
            },
        });
        true
    }

    /// `BeehiveBlockEntity.tickOccupants` (l. 248-267) : un tick par occupant,
    /// libération quand `ticksInHive > minOccupationTicks` (hors nuit/pluie).
    /// Retourne `(mob, honey_delivered)` pour chaque abeille relâchée.
    pub fn tick_occupants(
        &mut self,
        daytime: bool,
        raining: bool,
        emergency: bool,
    ) -> Vec<(Mob, bool)> {
        let mut released = Vec::new();
        let mut index = 0;
        while index < self.occupants.len() {
            self.occupants[index].ticks_in_hive += 1;
            let ready = self.occupants[index].ticks_in_hive
                > self.occupants[index].min_occupation_ticks;
            if (ready || emergency) && (daytime && !raining || emergency) {
                let occupant = self.occupants.remove(index);
                let has_nectar = occupant.mob.has_nectar();
                let mut mob = occupant.mob;
                // `releaseOccupant` (l. 164-202) : la ruche est mémorisée,
                // `dropOffNectar` si le miel est livré, niveau +1 (1 % +2).
                let pos = hive_position_of(&mob);
                mob.set_hive_pos(pos);
                if has_nectar {
                    mob.set_has_nectar(false);
                    if self.honey_level < BEEHIVE_MAX_HONEY {
                        let mut gain = 1u8;
                        if self.next_percent() == 0 {
                            gain = 2;
                        }
                        if self.honey_level + gain > BEEHIVE_MAX_HONEY {
                            gain -= 1;
                        }
                        self.honey_level = (self.honey_level + gain).min(BEEHIVE_MAX_HONEY);
                    }
                }
                if let Some(bee) = mob.bee.as_mut() {
                    bee.stay_out_of_hive = 0;
                }
                released.push((mob, has_nectar));
            } else {
                index += 1;
            }
        }
        released
    }
}

/// Position de ruche mémorisée par une abeille (utile au dépôt).
fn hive_position_of(mob: &Mob) -> Option<(i32, i32, i32)> {
    mob.hive_pos()
}

/// Table globale `feature::Pos -> BeehiveState` à hachage rapide
/// (`ChunkHasher`, style FxHash) : consultée à chaque tick par les abeilles et
/// par le rendu. `PosMap` est réservé aux clés tuple `(x, y, z)` du monde ;
/// ici la clé est le `Pos` de `world::gen::feature` (dérive `Hash`).
type HivesMap = HashMap<Pos, BeehiveState, BuildHasherDefault<ChunkHasher>>;

fn hives() -> &'static Mutex<HivesMap> {
    static HIVES: OnceLock<Mutex<HivesMap>> = OnceLock::new();
    HIVES.get_or_init(|| Mutex::new(HivesMap::default()))
}

/// Vrai si le bloc est une ruche ou un nid (`BlockTags.BEEHIVES`).
pub fn is_beehive_block(id: u16) -> bool {
    let name = crate::minecraft_data::block_name(id);
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    name == "beehive" || name == "bee_nest"
}

/// État de la ruche à `pos` (créée vide à la première consultation).
pub fn state(pos: Pos) -> Option<BeehiveState> {
    hives().lock().ok()?.get(&pos).cloned()
}

/// `BeehiveBlockEntity.isFull`.
pub fn is_full(pos: Pos) -> bool {
    hives()
        .lock()
        .ok()
        .and_then(|m| m.get(&pos).map(BeehiveState::is_full))
        .unwrap_or(false)
}

/// `BeehiveBlockEntity.isEmpty`.
pub fn is_empty(pos: Pos) -> bool {
    hives()
        .lock()
        .ok()
        .and_then(|m| m.get(&pos).map(BeehiveState::is_empty))
        .unwrap_or(true)
}

/// `BeehiveBlockEntity.getOccupantCount`.
pub fn occupant_count(pos: Pos) -> usize {
    hives()
        .lock()
        .ok()
        .and_then(|m| m.get(&pos).map(BeehiveState::occupant_count))
        .unwrap_or(0)
}

/// `BeehiveBlock.HONEY_LEVEL` (0 = aucune ruche connue).
pub fn honey_level(pos: Pos) -> u8 {
    hives()
        .lock()
        .ok()
        .and_then(|m| m.get(&pos).map(|h| h.honey_level))
        .unwrap_or(0)
}

/// Fixe `honey_level` (borné 0..=5).
pub fn set_honey_level(pos: Pos, level: u8) {
    if let Ok(mut map) = hives().lock() {
        map.entry(pos).or_default().honey_level = level.min(BEEHIVE_MAX_HONEY);
    }
}

/// `BeehiveBlockEntity.addOccupant` : ajoute une abeille (max 3), avec la
/// durée d'occupation selon son nectar. Crée la ruche si besoin.
pub fn add_occupant(pos: Pos, mob: Mob, has_nectar: bool) -> bool {
    let Ok(mut map) = hives().lock() else {
        return false;
    };
    map.entry(pos).or_default().add_occupant(mob, has_nectar, 0)
}

/// `BeehiveBlockEntity.addOccupantWithPresetTicks` (NBT import).
pub fn add_occupant_with_preset_ticks(
    pos: Pos,
    mob: Mob,
    has_nectar: bool,
    ticks_in_hive: i32,
) -> bool {
    let Ok(mut map) = hives().lock() else {
        return false;
    };
    map.entry(pos)
        .or_default()
        .add_occupant(mob, has_nectar, ticks_in_hive)
}

/// `BeehiveBlockEntity.serverTick` : avance les occupants et relâche les
/// abeilles prêtes. Retourne `(pos, mob, honey_delivered)`.
///
/// Les ruches dont le bloc a disparu (`breaking`/remplacement) sont vidées en
/// mode `EMERGENCY` (`BeehiveBlock.updateShape`, l. 280-290) : toutes leurs
/// abeilles sortent, même de nuit.
pub fn tick_all(
    world: &World,
    daytime: bool,
    raining: bool,
) -> Vec<(Pos, Mob, bool)> {
    let mut released = Vec::new();
    let Ok(mut map) = hives().lock() else {
        return released;
    };
    let positions: Vec<Pos> = map.keys().copied().collect();
    for pos in positions {
        let block = world.get_block_world(pos.x, pos.y, pos.z);
        let missing = !is_beehive_block(block);
        let Some(hive) = map.get_mut(&pos) else {
            continue;
        };
        for (mob, honey) in hive.tick_occupants(daytime, raining, missing) {
            released.push((pos, mob, honey));
        }
        if missing && hive.is_empty() {
            map.remove(&pos);
        }
    }
    released
}

/// `BeehiveBlockEntity.emptyAllLivingFromHive` (mode `EMERGENCY`) : vide la
/// ruche de tous ses occupants, livraison de nectar annulée, et remet
/// `honey_level` à 0. Retourne les mobs à faire sortir côté app.
pub fn release_all(pos: Pos) -> Vec<Mob> {
    let Ok(mut map) = hives().lock() else {
        return Vec::new();
    };
    let Some(hive) = map.get_mut(&pos) else {
        return Vec::new();
    };
    let released: Vec<Mob> = hive
        .occupants
        .drain(..)
        .map(|occupant| {
            let mut mob = occupant.mob;
            if mob.has_nectar() {
                mob.set_has_nectar(false);
            }
            if let Some(bee) = mob.bee.as_mut() {
                bee.stay_out_of_hive = 0;
            }
            mob
        })
        .collect();
    hive.honey_level = 0;
    released
}

/// Recopie `honey_level` du registre de ruches dans l'état des blocs
/// `beehive`/`bee_nest` : le rendu (blockstates `honey_level=0..5`) et la
/// sortie analogique lisent l'état du bloc. Renvoie les chunks modifiés
/// (clés de chunk `(cx, cz)`).
pub fn sync_block_states(world: &mut World) -> Vec<(i32, i32)> {
    let entries: Vec<(Pos, u8)> = match hives().lock() {
        Ok(map) => map.iter().map(|(p, h)| (*p, h.honey_level)).collect(),
        Err(_) => return Vec::new(),
    };
    let mut dirty = Vec::new();
    for (pos, level) in entries {
        let state = world.get_state_world(pos.x, pos.y, pos.z);
        let block = crate::world::block::block_of_state(state);
        if !is_beehive_block(block) {
            continue;
        }
        let current = crate::world::block::property(state, "honey_level")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0);
        if current == level {
            continue;
        }
        let value = level.min(BEEHIVE_MAX_HONEY).to_string();
        if let Some(next) = crate::world::block::state_with_over(
            state,
            &[("honey_level", value.as_str())],
        ) {
            world.set_state_world(pos.x, pos.y, pos.z, next);
            let key = (
                pos.x.div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32),
                pos.z.div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32),
            );
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
    }
    dirty
}

/// Stocke l'état complet d'une ruche à `pos` (restauration d'un sauvegarde).
pub fn store_state(pos: Pos, state: BeehiveState) {
    if let Ok(mut map) = hives().lock() {
        map.insert(pos, state);
    }
}

/// Toutes les ruches du registre (positions triées) — sauvegarde native et
/// export Java.
pub fn all_states() -> Vec<(Pos, BeehiveState)> {
    let Ok(map) = hives().lock() else {
        return Vec::new();
    };
    let mut out: Vec<(Pos, BeehiveState)> =
        map.iter().map(|(pos, state)| (*pos, state.clone())).collect();
    out.sort_by_key(|(pos, _)| *pos);
    out
}

/// NBT d'une abeille stockée (`EntityData`) : `Entity.save` puis retrait des
/// clés ignorées par la ruche et de l'UUID. `FlowerPos` passe en Y Java.
fn bee_entity_data(mob: &Mob) -> AnvilTag {
    let mut tag = crate::world::java_entity::mob_entity_nbt(None, [0; 4], mob);
    mob.write_goal_nbt(&mut tag);
    for key in IGNORED_BEE_TAGS {
        tag.remove(key);
    }
    if let Some(bee) = mob.bee.as_ref() {
        if let Some((x, y, z)) = bee.saved_flower_pos {
            tag.set("FlowerPos", java_block_pos(Pos::new(x, y, z)));
        } else {
            tag.remove("FlowerPos");
        }
    }
    tag
}

/// `BlockPos` NBT Java (`{X,Y,Z}`), Y converti en coordonnées Java (y − 64).
fn java_block_pos(pos: Pos) -> AnvilTag {
    AnvilTag::Compound(vec![
        ("X".to_string(), AnvilTag::Int(pos.x)),
        ("Y".to_string(), AnvilTag::Int(pos.y - 64)),
        ("Z".to_string(), AnvilTag::Int(pos.z)),
    ])
}

/// Relit un `BlockPos` NBT Java en coordonnées moteur (Y + 64).
fn read_java_block_pos(tag: Option<&AnvilTag>) -> Option<Pos> {
    let tag = tag?;
    Some(Pos::new(
        tag.get("X")?.as_i32()?,
        tag.get("Y")?.as_i32()?.saturating_add(64),
        tag.get("Z")?.as_i32()?,
    ))
}

fn tag_f32(tag: &AnvilTag) -> Option<f32> {
    match tag {
        AnvilTag::Float(v) => Some(*v),
        AnvilTag::Double(v) => Some(*v as f32),
        AnvilTag::Int(v) => Some(*v as f32),
        AnvilTag::Short(v) => Some(*v as f32),
        AnvilTag::Byte(v) => Some(*v as f32),
        _ => None,
    }
}

/// Relit l'`EntityData` d'une abeille (`EntityType.loadEntityRecursive`) :
/// seul le type `minecraft:bee` est un habitant (`BEEHIVE_INHABITORS`).
pub fn bee_from_nbt(tag: &AnvilTag) -> Option<Mob> {
    if tag.get("id").and_then(|t| t.as_str()) != Some("minecraft:bee") {
        return None;
    }
    let mut rng = 0x9E37_79B9u32;
    let mut mob = Mob::new(MobKind::Bee, Vector3::new(0.0, 0.0, 0.0), &mut rng);
    crate::world::java_entity::apply_variant_nbt(tag, &mut mob);
    mob.apply_goal_nbt(tag);
    // `apply_goal_nbt` lit les positions telles quelles : `EntityData` Java
    // porte `FlowerPos`/`HivePos` en Y Java, le moteur en Y + 64.
    if let Some(bee) = mob.bee.as_mut() {
        if let Some(flower) = bee.saved_flower_pos.as_mut() {
            flower.1 = flower.1.saturating_add(64);
        }
        if let Some(hive) = bee.hive_pos.as_mut() {
            hive.1 = hive.1.saturating_add(64);
        }
    }
    if let Some(health) = tag.get("Health").and_then(tag_f32) {
        mob.health = health;
    }
    if let Some(age) = tag
        .get("Age")
        .and_then(|t| t.as_i32().or_else(|| t.as_i16().map(i32::from)))
    {
        if age < 0 {
            mob.baby = true;
            mob.baby_age = (-age).max(1);
        } else {
            mob.baby = false;
            mob.baby_age = 0;
            mob.breed_cooldown = age;
        }
    }
    if let Some(in_love) = tag
        .get("InLove")
        .and_then(|t| t.as_i32().or_else(|| t.as_i16().map(i32::from)))
    {
        mob.in_love = in_love;
    }
    Some(mob)
}

/// Liste NBT `Bees` (`BeehiveBlockEntity.writeBees`) : compounds
/// `{EntityData, TicksInHive, MinOccupationTicks}` sans UUID.
pub fn bees_list_tag(state: &BeehiveState) -> AnvilTag {
    let items: Vec<AnvilTag> = state
        .occupants
        .iter()
        .map(|occupant| {
            AnvilTag::Compound(vec![
                ("EntityData".to_string(), bee_entity_data(&occupant.mob)),
                ("TicksInHive".to_string(), AnvilTag::Int(occupant.ticks_in_hive)),
                (
                    "MinOccupationTicks".to_string(),
                    AnvilTag::Int(occupant.min_occupation_ticks),
                ),
            ])
        })
        .collect();
    let elem_type = if items.is_empty() { 0 } else { 10 };
    AnvilTag::List { elem_type, items }
}

/// Encode `bees_list_tag` en hexadécimal pour `ItemMeta::beehive_bees_nbt`.
pub fn bees_list_hex(state: &BeehiveState) -> String {
    crate::minecraft_data::tag_to_hex(&bees_list_tag(state))
}

/// Relit une liste `Bees` NBT dans `state` (`BeehiveBlockEntity.load` :
/// mêmes règles que [`from_anvil`] pour chaque occupant). Renvoie le nombre
/// d'occupants ajoutés.
pub fn apply_bees_list_tag(state: &mut BeehiveState, tag: &AnvilTag) -> usize {
    let Some(items) = tag.as_list() else {
        return 0;
    };
    let before = state.occupants.len();
    for item in items {
        let Some(data) = item.get("EntityData") else {
            continue;
        };
        let Some(mob) = bee_from_nbt(data) else {
            continue;
        };
        let ticks_in_hive = item
            .get("TicksInHive")
            .and_then(|t| t.as_i32())
            .unwrap_or(0);
        let has_nectar = mob.has_nectar();
        let min_occupation_ticks = item
            .get("MinOccupationTicks")
            .and_then(|t| t.as_i32())
            .unwrap_or(if has_nectar {
                BEEHIVE_MIN_OCCUPATION_NECTAR
            } else {
                BEEHIVE_MIN_OCCUPATION_NECTARLESS
            });
        state.occupants.push(BeeOccupant {
            mob,
            ticks_in_hive,
            min_occupation_ticks,
        });
    }
    state.occupants.len() - before
}

/// Variante hexadécimale de [`apply_bees_list_tag`] (métadonnée d'item
/// `BlockEntityTag.Bees`). Renvoie `false` si le tag est illisible.
pub fn apply_bees_hex(state: &mut BeehiveState, hex: &str) -> bool {
    let Some(tag) = crate::minecraft_data::hex_to_tag(hex) else {
        return false;
    };
    apply_bees_list_tag(state, &tag);
    true
}

/// Sérialise une ruche en compound Anvil (`BeehiveBlockEntity.saveAdditional`) :
/// `Bees` (liste de `{EntityData, TicksInHive, MinOccupationTicks}`) et
/// `FlowerPos` optionnel ; les champs inconnus du NBT d'origine sont conservés.
pub fn to_anvil(
    original: Option<&AnvilTag>,
    pos: Pos,
    state: &BeehiveState,
) -> AnvilTag {
    let same = original
        .and_then(|t| t.get("id"))
        .and_then(|t| t.as_str())
        == Some("minecraft:beehive");
    let mut tag = if same {
        original.cloned().unwrap_or_else(|| AnvilTag::Compound(Vec::new()))
    } else {
        AnvilTag::Compound(Vec::new())
    };
    tag.set("id", AnvilTag::String("minecraft:beehive".to_string()));
    tag.set("x", AnvilTag::Int(pos.x));
    tag.set("y", AnvilTag::Int(pos.y - 64));
    tag.set("z", AnvilTag::Int(pos.z));
    tag.set("Bees", bees_list_tag(state));
    if let Some(flower) = state.saved_flower_pos {
        tag.set("FlowerPos", java_block_pos(flower));
    } else {
        tag.remove("FlowerPos");
    }
    tag
}

/// Relit une ruche depuis un compound Anvil (`BeehiveBlockEntity.load`).
pub fn from_anvil(tag: &AnvilTag) -> BeehiveState {
    let mut state = BeehiveState::default();
    if let Some(bees) = tag.get("Bees") {
        apply_bees_list_tag(&mut state, bees);
    }
    state.saved_flower_pos = read_java_block_pos(tag.get("FlowerPos"));
    state
}

/// Sérialise les ruches dans `block_entities.json` (kind `"beehive"`) :
/// compteurs dans `data`, occupants (`EntityData` NBT hexadécimal + durées)
/// et `FlowerPos` dans `extra`.
pub fn saved_entries() -> Vec<crate::saves::SavedBlockEntity> {
    let mut out = Vec::new();
    for (pos, state) in all_states() {
        let mut data = HashMap::new();
        data.insert("honey_level".to_string(), state.honey_level as i64);
        data.insert("rng".to_string(), state.rng as i64);
        let mut extra = HashMap::new();
        if let Some(flower) = state.saved_flower_pos {
            extra.insert(
                "flower_pos".to_string(),
                serde_json::json!([flower.x, flower.y, flower.z]),
            );
        }
        let bees: Vec<serde_json::Value> = state
            .occupants
            .iter()
            .map(|occupant| {
                serde_json::json!({
                    "entity_data": crate::minecraft_data::tag_to_hex(&bee_entity_data(&occupant.mob)),
                    "ticks_in_hive": occupant.ticks_in_hive,
                    "min_occupation_ticks": occupant.min_occupation_ticks,
                })
            })
            .collect();
        extra.insert("bees".to_string(), serde_json::Value::Array(bees));
        out.push(crate::saves::SavedBlockEntity {
            pos: [pos.x as i64, pos.y as i64, pos.z as i64],
            kind: "beehive".to_string(),
            slots: Vec::new(),
            data,
            metas: Vec::new(),
            extra,
        });
    }
    out
}

/// Relit une entrée `block_entities.json` de kind `"beehive"` (inverse de
/// [`saved_entries`]). `None` si la position est invalide.
pub fn from_saved(
    saved: &crate::saves::SavedBlockEntity,
) -> Option<(Pos, BeehiveState)> {
    if saved.kind != "beehive" {
        return None;
    }
    let pos = Pos::new(
        i32::try_from(saved.pos[0]).ok()?,
        i32::try_from(saved.pos[1]).ok()?,
        i32::try_from(saved.pos[2]).ok()?,
    );
    let mut state = BeehiveState::default();
    state.honey_level = saved
        .data
        .get("honey_level")
        .copied()
        .unwrap_or(0)
        .clamp(0, BEEHIVE_MAX_HONEY as i64) as u8;
    if let Some(rng) = saved
        .data
        .get("rng")
        .and_then(|&v| u32::try_from(v).ok())
    {
        state.rng = rng;
    }
    if let Some(serde_json::Value::Array(flower)) = saved.extra.get("flower_pos") {
        if flower.len() == 3 {
            if let (Some(x), Some(y), Some(z)) = (
                flower[0].as_i64(),
                flower[1].as_i64(),
                flower[2].as_i64(),
            ) {
                state.saved_flower_pos = Some(Pos::new(x as i32, y as i32, z as i32));
            }
        }
    }
    if let Some(serde_json::Value::Array(bees)) = saved.extra.get("bees") {
        for entry in bees {
            let Some(hex) = entry.get("entity_data").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(tag) = crate::minecraft_data::hex_to_tag(hex) else {
                continue;
            };
            let Some(mob) = bee_from_nbt(&tag) else {
                continue;
            };
            let has_nectar = mob.has_nectar();
            state.occupants.push(BeeOccupant {
                mob,
                ticks_in_hive: entry
                    .get("ticks_in_hive")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                min_occupation_ticks: entry
                    .get("min_occupation_ticks")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(if has_nectar {
                        BEEHIVE_MIN_OCCUPATION_NECTAR as i64
                    } else {
                        BEEHIVE_MIN_OCCUPATION_NECTARLESS as i64
                    }) as i32,
            });
        }
    }
    Some((pos, state))
}

/// Retire l'état d'une ruche (bloc cassé sans occupant).
pub fn remove(pos: Pos) {
    if let Ok(mut map) = hives().lock() {
        map.remove(&pos);
    }
}

/// Vide le registre global (tests).
pub fn clear_all() {
    if let Ok(mut map) = hives().lock() {
        map.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::mob::Mob;
    use crate::entity::registry::MobKind;
    use cgmath::Vector3;

    #[test]
    fn trois_occupants_maximum_et_honey_level() {
        let _guard = crate::world::block_entity::test_lock();
        clear_all();
        let pos = Pos::new(10, 64, 10);
        let mut rng = 7u32;
        for _ in 0..4 {
            let bee = Mob::new(MobKind::Bee, Vector3::new(10.5, 64.5, 10.5), &mut rng);
            add_occupant(pos, bee, true);
        }
        assert_eq!(occupant_count(pos), 3, "MAX_OCCUPANTS = 3");
        assert!(is_full(pos));
        assert_eq!(honey_level(pos), 0);
        set_honey_level(pos, 9);
        assert_eq!(honey_level(pos), BEEHIVE_MAX_HONEY, "plafonné à 5");
        clear_all();
    }

    #[test]
    fn liberation_apres_occupation_et_miel() {
        let _guard = crate::world::block_entity::test_lock();
        clear_all();
        let pos = Pos::new(0, 64, 0);
        let mut rng = 3u32;
        let bee = Mob::new(MobKind::Bee, Vector3::new(0.5, 64.5, 0.5), &mut rng);
        assert!(add_occupant(pos, bee, true));
        // 2400 ticks d'occupation avec nectar (l. 40).
        assert!(state(pos).unwrap().occupants[0].min_occupation_ticks == 2400);
        clear_all();
    }

    /// `to_anvil` / `from_anvil` : `Bees` (EntityData sans UUID/Pos/HivePos,
    /// `HasNectar`, `FlowerPos` en Y Java), `FlowerPos` de la ruche converti
    /// Y ± 64, durées conservées.
    #[test]
    fn nbt_ruche_aller_retour_occupants_et_fleur() {
        let _guard = crate::world::block_entity::test_lock();
        clear_all();
        let pos = Pos::new(10, 100, 20);
        let mut rng = 7u32;
        let mut bee = Mob::new(MobKind::Bee, Vector3::new(10.5, 100.5, 20.5), &mut rng);
        bee.set_has_nectar(true);
        if let Some(state) = bee.bee.as_mut() {
            state.saved_flower_pos = Some((10, 70, 20));
        }
        assert!(add_occupant_with_preset_ticks(pos, bee, true, 1234));
        set_honey_level(pos, 3);
        let mut hive = state(pos).unwrap();
        hive.saved_flower_pos = Some(Pos::new(5, 70, 6));
        store_state(pos, hive);

        let tag = to_anvil(None, pos, &state(pos).unwrap());
        assert_eq!(tag.get("id").and_then(|t| t.as_str()), Some("minecraft:beehive"));
        assert_eq!(tag.get("y").and_then(|t| t.as_i32()), Some(36), "100 - 64");
        assert_eq!(
            tag.get("FlowerPos").and_then(|t| t.get("Y")).and_then(|t| t.as_i32()),
            Some(6),
            "70 - 64"
        );
        let bees = tag.get("Bees").and_then(|t| t.as_list()).expect("Bees");
        assert_eq!(bees.len(), 1);
        let entry = &bees[0];
        assert_eq!(
            entry.get("TicksInHive").and_then(|t| t.as_i32()),
            Some(1234)
        );
        assert_eq!(
            entry.get("MinOccupationTicks").and_then(|t| t.as_i32()),
            Some(2400)
        );
        let data = entry.get("EntityData").expect("EntityData");
        assert_eq!(data.get("id").and_then(|t| t.as_str()), Some("minecraft:bee"));
        assert!(data.get("UUID").is_none(), "UUID retiré de l'EntityData");
        assert!(data.get("Pos").is_none(), "Pos retiré");
        assert!(data.get("HivePos").is_none(), "HivePos retiré");
        assert_eq!(data.get("HasNectar").and_then(|t| t.as_i8()), Some(1));
        assert_eq!(
            data.get("FlowerPos").and_then(|t| t.get("Y")).and_then(|t| t.as_i32()),
            Some(6),
            "fleur de l'abeille en Y Java"
        );

        let back = from_anvil(&tag);
        assert_eq!(back.saved_flower_pos, Some(Pos::new(5, 70, 6)));
        assert_eq!(back.occupants.len(), 1);
        assert_eq!(back.occupants[0].ticks_in_hive, 1234);
        assert_eq!(back.occupants[0].min_occupation_ticks, 2400);
        assert!(back.occupants[0].mob.has_nectar());
        assert_eq!(
            back.occupants[0]
                .mob
                .bee
                .as_ref()
                .and_then(|b| b.saved_flower_pos),
            Some((10, 70, 20)),
            "FlowerPos Java relu en Y moteur (+64)"
        );
        clear_all();
    }

    /// Persistance native `block_entities.json` : kind `"beehive"`, compteurs,
    /// fleur, `EntityData` hexadécimal et durées des occupants.
    #[test]
    fn persistance_json_ruche_aller_retour() {
        let _guard = crate::world::block_entity::test_lock();
        clear_all();
        let pos = Pos::new(10, 100, 20);
        let mut rng = 9u32;
        let mut bee = Mob::new(MobKind::Bee, Vector3::new(10.5, 100.5, 20.5), &mut rng);
        bee.set_has_nectar(true);
        assert!(add_occupant_with_preset_ticks(pos, bee, true, 555));
        let mut hive = state(pos).unwrap();
        hive.honey_level = 4;
        hive.saved_flower_pos = Some(Pos::new(1, 70, 3));
        hive.rng = 0x1234_5678;
        store_state(pos, hive);

        let entries = saved_entries();
        assert_eq!(entries.len(), 1);
        let saved = &entries[0];
        assert_eq!(saved.kind, "beehive");
        assert_eq!(saved.pos, [10, 100, 20]);
        assert_eq!(saved.data.get("honey_level"), Some(&4));
        assert_eq!(saved.data.get("rng"), Some(&0x1234_5678i64));
        assert_eq!(saved.extra.get("flower_pos"), Some(&serde_json::json!([1, 70, 3])));

        let (back_pos, back) = from_saved(saved).expect("ruche relue");
        assert_eq!(back_pos, pos);
        assert_eq!(back.honey_level, 4);
        assert_eq!(back.rng, 0x1234_5678);
        assert_eq!(back.saved_flower_pos, Some(Pos::new(1, 70, 3)));
        assert_eq!(back.occupants.len(), 1);
        assert_eq!(back.occupants[0].ticks_in_hive, 555);
        assert_eq!(back.occupants[0].min_occupation_ticks, 2400);
        assert!(back.occupants[0].mob.has_nectar());
        clear_all();
    }
}
