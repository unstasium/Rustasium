// world/block/registry.rs - Registre global des états de blocs.
//
// Construit une fois depuis `blocks.json` (via `minecraft_data::init`) :
//   - `state → bloc`            (`block_of_state`) ;
//   - `bloc → état par défaut`  (`default_state`) ;
//   - `état → propriétés`       (`state_properties` / `property`) ;
//   - `bloc + propriétés → état`(`state_with`).
//
// Repli sûr : sans données chargées (ou pour un état inconnu), un état est
// traité comme un ID de bloc et aucune fonction ne panique.
use std::sync::OnceLock;

use super::state::{BlockStatesDef, StatePropertyDef};

/// Sentinelle « pas d'état » : les trous éventuels de la table retombent sur
/// l'identité (état inconnu → traité comme bloc).
const UNKNOWN_BLOCK: u16 = u16::MAX;

/// Tables immuables du registre (construites une seule fois).
struct StateRegistry {
    /// état → bloc (`UNKNOWN_BLOCK` = état absent des données).
    block_of_state: Vec<u16>,
    /// état → propriétés (nom, valeur), dans l'ordre de `blocks.json`.
    props_of_state: Vec<Vec<(String, String)>>,
    /// bloc → état par défaut (`UNKNOWN_BLOCK` = bloc absent). Table dense
    /// pour `default_state` (chemin chaud de la génération : un appel par voxel
    /// non-air).
    default_state_of_block: Vec<u16>,
    /// bloc → définition complète de ses états.
    blocks_by_id: Vec<Option<BlockStatesDef>>,
    /// Nombre d'états couverts (maxStateId + 1).
    state_count: usize,
}

static REGISTRY: OnceLock<StateRegistry> = OnceLock::new();

/// Installe le registre depuis les définitions de `blocks.json`.
///
/// Idempotent : seul le premier appel gagne (les suivants renvoient `false`).
/// Renvoie `true` si le registre vient d'être construit.
pub fn install(blocks: Vec<BlockStatesDef>) -> bool {
    if blocks.is_empty() {
        return false;
    }
    let max_state = blocks
        .iter()
        .map(|b| b.max_state as usize)
        .max()
        .unwrap_or(0);
    let max_block = blocks
        .iter()
        .map(|b| b.block_id as usize)
        .max()
        .unwrap_or(0);
    let mut reg = StateRegistry {
        block_of_state: vec![UNKNOWN_BLOCK; max_state + 1],
        props_of_state: vec![Vec::new(); max_state + 1],
        default_state_of_block: vec![UNKNOWN_BLOCK; max_block + 1],
        blocks_by_id: (0..=max_block).map(|_| None).collect(),
        state_count: max_state + 1,
    };
    for def in blocks {
        // Remplit chaque état de la plage [minStateId, maxStateId].
        for state in (def.min_state as u32)..=(def.max_state as u32) {
            let i = state as usize;
            if let Some(slot) = reg.block_of_state.get_mut(i) {
                *slot = def.block_id;
            }
            if let Some(slot) = reg.props_of_state.get_mut(i) {
                *slot = def.decode(state as u16);
            }
        }
        if let Some(slot) = reg.default_state_of_block.get_mut(def.block_id as usize) {
            *slot = def.default_state;
        }
        if let Some(slot) = reg.blocks_by_id.get_mut(def.block_id as usize) {
            *slot = Some(def);
        }
    }
    REGISTRY.set(reg).is_ok()
}

/// Vrai si les données d'états ont été chargées.
pub fn is_installed() -> bool {
    REGISTRY.get().is_some()
}

/// Nombre d'états connus (0 sans données).
pub fn state_count() -> usize {
    REGISTRY.get().map(|r| r.state_count).unwrap_or(0)
}

/// Vrai si le bloc est une **porte** (`DoorBlock` 1.20.1) : toutes les
/// essences de bois et le fer. Le nom Prismarine se termine par `_door` ;
/// repli sur `BLOCK_OAK_DOOR` quand les données ne sont pas chargées (tests).
///
/// Chemin chaud (pathfinding, IA, redstone) : lit le drapeau précalculé par
/// bloc dans [`BLOCK_FLAGS`] au lieu de appeler `block_name` + suffixe.
pub fn is_door(block: u16) -> bool {
    if let Some(&flags) = block_flags().and_then(|t| t.get(block as usize)) {
        return flags & FLAG_DOOR != 0;
    }
    is_door_direct(block)
}

/// Vrai si le bloc est une porte **en bois** (`BlockTags.WOODEN_DOORS`) :
/// cassable par un zombie en difficulté hard (`BreakDoorGoal`) et ouvrable par
/// un villageois/vindicator (`OpenDoorGoal`). Les portes en fer, qui exigent
/// un signal de redstone, sont exclues.
pub fn is_wooden_door(block: u16) -> bool {
    if let Some(&flags) = block_flags().and_then(|t| t.get(block as usize)) {
        return flags & FLAG_WOODEN_DOOR != 0;
    }
    is_wooden_door_direct(block)
}

/// Drapeau dense par **bloc** : porte, porte en bois. Construit une fois après
/// chargement des données Prismarine ; repli direct hors registre.
const FLAG_DOOR: u8 = 1 << 0;
const FLAG_WOODEN_DOOR: u8 = 1 << 1;

static BLOCK_FLAGS: OnceLock<Vec<u8>> = OnceLock::new();

fn is_door_direct(block: u16) -> bool {
    block == crate::world::chunk::BLOCK_OAK_DOOR
        || crate::minecraft_data::block_name(block).ends_with("_door")
}

fn is_wooden_door_direct(block: u16) -> bool {
    is_door_direct(block) && crate::minecraft_data::block_name(block) != "iron_door"
}

#[inline]
fn block_flags() -> Option<&'static [u8]> {
    if let Some(table) = BLOCK_FLAGS.get() {
        return Some(table.as_slice());
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return None;
    }
    let table = BLOCK_FLAGS.get_or_init(|| {
        (0..count as u16)
            .map(|block| {
                let mut flags = 0u8;
                if is_door_direct(block) {
                    flags |= FLAG_DOOR;
                }
                if is_wooden_door_direct(block) {
                    flags |= FLAG_WOODEN_DOOR;
                }
                flags
            })
            .collect()
    });
    (table.len() == count).then_some(table.as_slice())
}

/// Bloc auquel appartient un état.
///
/// État inconnu ou registre absent → l'état est traité comme un ID de bloc
/// (repli sûr, jamais de panic).
pub fn block_of_state(state: u16) -> u16 {
    match REGISTRY
        .get()
        .and_then(|r| r.block_of_state.get(state as usize))
    {
        Some(&block) if block != UNKNOWN_BLOCK => block,
        _ => state,
    }
}

/// État par défaut d'un bloc.
///
/// Bloc inconnu ou registre absent → l'ID de bloc est renvoyé tel quel.
pub fn default_state(block_id: u16) -> u16 {
    match REGISTRY
        .get()
        .and_then(|r| r.default_state_of_block.get(block_id as usize))
    {
        Some(&state) if state != UNKNOWN_BLOCK => state,
        _ => block_id,
    }
}

// ── Résolution dense des propriétés pour `state_with_over` ──────────────────
//
// `state_with_over` est appelée des centaines de milliers de fois par tick
// (redstone, connexions, portes, fluides, physique, IA) et cherchait le nom de
// la propriété puis sa valeur par comparaisons de chaînes sur les `Vec<String>`
// du registre. Les 81 noms de propriétés et 125 valeurs textuelles des données
// 1.20.1 sont internés en identifiants compacts ; une table dense construite
// une seule fois associe `(bloc, nom) → index de propriété` et
// `(propriété du bloc, valeur) → index interne Prismarine`, puis l'état est
// dérivé par delta d'index × poids sans décoder ni encoder toutes les
// propriétés. Tout nom inconnu, valeur exotique ou hors registre retombe sur le
// balayage historique (résultat strictement identique).

const STATE_PROP_COUNT: usize = 81;
const STATE_VALUE_COUNT: usize = 125;
const STATE_SLOT_NONE: u8 = u8::MAX;

/// Noms de propriétés des états de blocs 1.20.1 (81), index = identifiant.
const STATE_PROP_NAMES: &[&str] = &[
    "age",
    "attached",
    "attachment",
    "axis",
    "berries",
    "bites",
    "bloom",
    "bottom",
    "can_summon",
    "candles",
    "charges",
    "conditional",
    "cracked",
    "delay",
    "disarmed",
    "distance",
    "down",
    "drag",
    "dusted",
    "east",
    "eggs",
    "enabled",
    "extended",
    "eye",
    "face",
    "facing",
    "flower_amount",
    "half",
    "hanging",
    "has_book",
    "has_bottle_0",
    "has_bottle_1",
    "has_bottle_2",
    "has_record",
    "hatch",
    "hinge",
    "honey_level",
    "in_wall",
    "instrument",
    "inverted",
    "layers",
    "leaves",
    "level",
    "lit",
    "locked",
    "mode",
    "moisture",
    "north",
    "note",
    "occupied",
    "open",
    "orientation",
    "part",
    "persistent",
    "pickles",
    "power",
    "powered",
    "rotation",
    "sculk_sensor_phase",
    "shape",
    "short",
    "shrieking",
    "signal_fire",
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
    "snowy",
    "south",
    "stage",
    "thickness",
    "tilt",
    "triggered",
    "type",
    "unstable",
    "up",
    "vertical_direction",
    "waterlogged",
    "west",
];

/// Valeurs textuelles des propriétés 1.20.1 (125), index = identifiant.
const STATE_VALUE_NAMES: &[&str] = &[
    "0",
    "1",
    "10",
    "11",
    "12",
    "13",
    "14",
    "15",
    "16",
    "17",
    "18",
    "19",
    "2",
    "20",
    "21",
    "22",
    "23",
    "24",
    "25",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "active",
    "ascending_east",
    "ascending_north",
    "ascending_south",
    "ascending_west",
    "banjo",
    "base",
    "basedrum",
    "bass",
    "bell",
    "bit",
    "bottom",
    "ceiling",
    "chime",
    "compare",
    "cooldown",
    "corner",
    "cow_bell",
    "creeper",
    "custom_head",
    "data",
    "didgeridoo",
    "double",
    "double_wall",
    "down",
    "down_east",
    "down_north",
    "down_south",
    "down_west",
    "dragon",
    "east",
    "east_up",
    "east_west",
    "floor",
    "flute",
    "foot",
    "frustum",
    "full",
    "guitar",
    "harp",
    "hat",
    "head",
    "inactive",
    "inner_left",
    "inner_right",
    "iron_xylophone",
    "large",
    "left",
    "load",
    "low",
    "lower",
    "middle",
    "none",
    "normal",
    "north",
    "north_east",
    "north_south",
    "north_up",
    "north_west",
    "outer_left",
    "outer_right",
    "partial",
    "piglin",
    "pling",
    "right",
    "save",
    "side",
    "single",
    "single_wall",
    "skeleton",
    "small",
    "snare",
    "south",
    "south_east",
    "south_up",
    "south_west",
    "sticky",
    "straight",
    "subtract",
    "tall",
    "tip",
    "tip_merge",
    "top",
    "unstable",
    "up",
    "up_east",
    "up_north",
    "up_south",
    "up_west",
    "upper",
    "wall",
    "west",
    "west_up",
    "wither_skeleton",
    "x",
    "xylophone",
    "y",
    "z",
    "zombie",
];

/// Table d'internement de chaînes courtes : hachage FNV-1a + sondage linéaire.
struct StrIdTable {
    slots: Vec<(&'static str, u16)>,
    mask: usize,
}

impl StrIdTable {
    fn new(entries: &[&'static str]) -> Self {
        let cap = (entries.len() * 4).next_power_of_two().max(8);
        let mut slots = vec![("", 0u16); cap];
        for (i, &text) in entries.iter().enumerate() {
            let mut idx = (str_hash(text) as usize) & (cap - 1);
            while !slots[idx].0.is_empty() {
                idx = (idx + 1) & (cap - 1);
            }
            slots[idx] = (text, i as u16);
        }
        Self {
            slots,
            mask: cap - 1,
        }
    }

    #[inline]
    fn lookup(&self, text: &str) -> Option<u16> {
        let mut idx = (str_hash(text) as usize) & self.mask;
        loop {
            let (key, id) = self.slots[idx];
            if key.is_empty() {
                return None;
            }
            if key == text {
                return Some(id);
            }
            idx = (idx + 1) & self.mask;
        }
    }
}

/// Hachage bon marché pour chaînes courtes : longueur + premiers/derniers
/// octets (les collisions restantes sont résolues par le sondage linéaire).
#[inline]
fn str_hash(text: &str) -> u32 {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut hash = (n as u32).wrapping_mul(0x9E37_79B1);
    if n > 0 {
        hash ^= (bytes[0] as u32).wrapping_mul(0x85EB_CA6B);
        hash = hash.rotate_left(13);
        hash ^= (bytes[n - 1] as u32).wrapping_mul(0xC2B2_AE35);
    }
    if n > 2 {
        hash ^= (bytes[n / 2] as u32).wrapping_mul(0x27D4_EB2F);
    }
    hash ^ (hash >> 15)
}

static STATE_PROP_TABLE: OnceLock<StrIdTable> = OnceLock::new();
static STATE_VALUE_TABLE: OnceLock<StrIdTable> = OnceLock::new();

struct StatePropFast {
    /// Tables d'internement des noms/valeurs (références `'static` : un seul
    /// test `OnceLock` par appel de `state_with`/`state_with_over`).
    names: &'static StrIdTable,
    values: &'static StrIdTable,
    /// `bloc * STATE_PROP_COUNT + id de nom` → index de propriété dans le bloc
    /// (`STATE_SLOT_NONE` si le bloc n'a pas cette propriété).
    prop_slot: Vec<u8>,
    /// Base des slots de valeurs par bloc (préfixe des nombres de propriétés).
    slot_base: Vec<u32>,
    /// `slot * STATE_VALUE_COUNT + id de valeur` → index interne Prismarine
    /// (`STATE_SLOT_NONE` si la propriété n'accepte pas cette valeur).
    value_index: Vec<u8>,
    /// Poids Prismarine de chaque slot de propriété.
    multipliers: Vec<u32>,
}

static STATE_PROP_FAST: OnceLock<StatePropFast> = OnceLock::new();

#[inline]
fn state_prop_fast() -> Option<&'static StatePropFast> {
    if let Some(table) = STATE_PROP_FAST.get() {
        return Some(table);
    }
    let reg = REGISTRY.get()?;
    let names = STATE_PROP_TABLE.get_or_init(|| StrIdTable::new(STATE_PROP_NAMES));
    let values = STATE_VALUE_TABLE.get_or_init(|| StrIdTable::new(STATE_VALUE_NAMES));
    let block_count = reg.blocks_by_id.len();
    let mut prop_slot = vec![STATE_SLOT_NONE; block_count * STATE_PROP_COUNT];
    let mut slot_base = Vec::with_capacity(block_count + 1);
    let mut total_slots = 0u32;
    for block in 0..block_count {
        slot_base.push(total_slots);
        if let Some(def) = reg.blocks_by_id[block].as_ref() {
            for (i, prop) in def.properties.iter().enumerate() {
                if i >= STATE_SLOT_NONE as usize {
                    continue;
                }
                if let Some(pid) = names.lookup(&prop.name) {
                    prop_slot[block * STATE_PROP_COUNT + pid as usize] = i as u8;
                }
            }
            total_slots += def.properties.len() as u32;
        }
    }
    slot_base.push(total_slots);
    let mut value_index = vec![STATE_SLOT_NONE; total_slots as usize * STATE_VALUE_COUNT];
    let mut multipliers = vec![1u32; total_slots as usize];
    let mut slot = 0usize;
    for block in 0..block_count {
        let Some(def) = reg.blocks_by_id[block].as_ref() else {
            continue;
        };
        let n = def.properties.len();
        let mut mult = 1u32;
        for i in (0..n).rev() {
            let prop = &def.properties[i];
            multipliers[slot + i] = mult;
            let num = prop.num_values.max(1) as u32;
            for idx in 0..num as usize {
                let text = prop.value_of(idx);
                if let Some(vid) = values.lookup(&text) {
                    value_index[(slot + i) * STATE_VALUE_COUNT + vid as usize] =
                        idx as u8;
                }
            }
            mult *= num;
        }
        slot += n;
    }
    Some(STATE_PROP_FAST.get_or_init(|| StatePropFast {
        names,
        values,
        prop_slot,
        slot_base,
        value_index,
        multipliers,
    }))
}

#[inline]
fn fast_value_index(
    fast: &StatePropFast,
    def: &BlockStatesDef,
    rel: usize,
    slot: usize,
    value: &str,
) -> Option<usize> {
    if let Some(vid) = fast.values.lookup(value) {
        if let Some(&idx) = fast
            .value_index
            .get(slot * STATE_VALUE_COUNT + vid as usize)
        {
            if idx != STATE_SLOT_NONE {
                return Some(idx as usize);
            }
        }
    }
    // Valeur exotique (ex. « 05 ») ou absente de la table : balayage exact.
    def.properties.get(rel)?.index_of(value)
}

/// État du bloc `block_id` avec les propriétés demandées appliquées **par
/// dessus** son état par défaut.
///
/// Renvoie `None` si le bloc est inconnu ou si une propriété (nom ou valeur)
/// n'existe pas pour ce bloc. Registre absent : `Some(block_id)` si aucune
/// propriété n'est demandée, `None` sinon.
pub fn state_with(block_id: u16, props: &[(&str, &str)]) -> Option<u16> {
    let Some(def) = REGISTRY
        .get()
        .and_then(|r| r.blocks_by_id.get(block_id as usize))
        .and_then(|def| def.as_ref())
    else {
        return if props.is_empty() {
            Some(block_id)
        } else {
            None
        };
    };

    // Chemin dense : part de l'état par défaut du bloc et applique chaque
    // propriété par delta d'index Prismarine, sans décoder les autres
    // propriétés ni balayer les chaînes. Même résultat que le balayage
    // historique (repli ci-dessous si la table n'est pas disponible).
    if !props.is_empty() {
        if let Some(fast) = state_prop_fast() {
            if let Some(&slot_base) = fast.slot_base.get(block_id as usize) {
                let mut next = def.default_state;
                let mut ok = true;
                for &(name, value) in props {
                    let Some(pid) = fast.names.lookup(name) else {
                        ok = false;
                        break;
                    };
                    let rel = fast
                        .prop_slot
                        .get(block_id as usize * STATE_PROP_COUNT + pid as usize)
                        .copied()
                        .unwrap_or(STATE_SLOT_NONE);
                    if rel == STATE_SLOT_NONE {
                        return None;
                    }
                    let rel = rel as usize;
                    let slot = (slot_base + rel as u32) as usize;
                    let mult = *fast.multipliers.get(slot)?;
                    let num = def.properties.get(rel)?.num_values.max(1) as u32;
                    let cur = ((next - def.min_state) as u32 / mult) % num;
                    let new_idx = fast_value_index(fast, def, rel, slot, value)?;
                    next = (next as i32 + (new_idx as i32 - cur as i32) * mult as i32) as u16;
                }
                if ok {
                    return Some(next);
                }
            }
        }
    }

    // Indices de l'état par défaut sur la pile : zéro allocation dans le
    // chemin chaud (worldgen, templates, mises à jour de forme) ; les blocs
    // Vanilla ont au plus 7 propriétés. Repli alloué au-delà de 16.
    let prop_count = def.properties.len();
    let mut stack = [0usize; 16];
    if prop_count <= stack.len() {
        let indices = &mut stack[..prop_count];
        indices.copy_from_slice(&def.default_indices[..prop_count]);
        for (name, value) in props {
            let i = def.properties.iter().position(|p| p.name == *name)?;
            indices[i] = def.properties[i].index_of(value)?;
        }
        Some(def.encode(indices))
    } else {
        let mut indices = def.default_indices.clone();
        for (name, value) in props {
            let i = def.properties.iter().position(|p| p.name == *name)?;
            indices[i] = def.properties[i].index_of(value)?;
        }
        Some(def.encode(&indices))
    }
}

/// Définitions des propriétés d'un bloc, dans l'ordre de `blocks.json`
/// (même ordre que les valeurs possibles de `Property.getPossibleValues` en
/// 1.20.1 : `true`/`false`, énumérations et entiers croissants). Vide si le
/// bloc est inconnu ou sans propriété.
pub fn block_properties(block_id: u16) -> &'static [StatePropertyDef] {
    REGISTRY
        .get()
        .and_then(|r| r.blocks_by_id.get(block_id as usize))
        .and_then(|def| def.as_ref())
        .map(|def| def.properties.as_slice())
        .unwrap_or(&[])
}

/// `Util.findNextInIterable`/`findPreviousInIterable` sur les propriétés d'un
/// bloc (`DebugStickItem.handleInteraction`, clic gauche) : `current` est la
/// propriété sélectionnée dans le NBT `DebugProperty` (`None` si inconnue).
/// Suivant d'une propriété inconnue → première ; précédent d'une propriété
/// inconnue → dernière (comportement exact de `findPreviousInIterable`).
pub fn relative_block_property(
    block_id: u16,
    current: Option<&str>,
    backward: bool,
) -> Option<&'static str> {
    let props = block_properties(block_id);
    if props.is_empty() {
        return None;
    }
    let index = current.and_then(|name| props.iter().position(|p| p.name == name));
    let next = match (index, backward) {
        (None, false) => 0,
        (None, true) => props.len() - 1,
        (Some(i), false) => (i + 1) % props.len(),
        (Some(i), true) => (i + props.len() - 1) % props.len(),
    };
    Some(props[next].name.as_str())
}

/// `BlockState.cycle` (`DebugStickItem.cycleState`) : fait tourner la
/// propriété `name` de `state` vers la valeur suivante/précédente dans l'ordre
/// de ses valeurs possibles. Renvoie `(nouvel état, nouvelle valeur textuelle)`.
pub fn cycle_state_property(state: u16, name: &str, backward: bool) -> Option<(u16, String)> {
    let block = block_of_state(state);
    let reg = REGISTRY.get()?;
    let def = reg.blocks_by_id.get(block as usize)?.as_ref()?;
    let prop_index = def.properties.iter().position(|p| p.name == name)?;
    let prop_count = def.properties.len();
    if prop_count == 0 || prop_count > 16 {
        // Repli hors borne (aucun bloc Vanilla n'a plus de 16 propriétés, mais
        // on reste tolérant comme `state_with_over`).
        let current = property(state, name)?;
        let props = &def.properties[prop_index];
        let n = props.num_values.max(1) as usize;
        let mut idx = props.index_of(current)?;
        idx = if backward { (idx + n - 1) % n } else { (idx + 1) % n };
        let value = props.value_of(idx);
        let next = state_with_over(state, &[(name, value.as_str())])?;
        return Some((next, value));
    }
    let mut indices = [0usize; 16];
    let clamped = state.clamp(def.min_state, def.max_state);
    let mut data = (clamped - def.min_state) as u32;
    for i in (0..prop_count).rev() {
        let n = def.properties[i].num_values.max(1) as u32;
        indices[i] = (data % n) as usize;
        data /= n;
    }
    let prop = &def.properties[prop_index];
    let n = prop.num_values.max(1) as usize;
    let current = indices[prop_index].min(n - 1);
    let next = if backward { (current + n - 1) % n } else { (current + 1) % n };
    indices[prop_index] = next;
    let new_state = def.encode(&indices[..prop_count]);
    Some((new_state, prop.value_of(next)))
}

/// Noms de propriétés les plus consultés par les chemins chauds (tick de
/// blocs, redstone, fluides, entités, physique) : le cache dense ci-dessous
/// ne couvre que cette liste, les autres noms retombent sur le balayage de
/// [`state_properties`].
const FAST_PROPERTY_NAMES: &[&str] = &[
    "facing",
    "waterlogged",
    "age",
    "lit",
    "half",
    "open",
    "powered",
    "level",
    "rotation",
    "distance",
    "up",
    "east",
    "attachment",
    "shape",
    "honey_level",
    "berries",
    "stage",
    "north",
    "layers",
    "hanging",
    "axis",
    "signal_fire",
    "part",
    "has_book",
    "face",
    "dusted",
    "type",
    "drag",
    "west",
    "thickness",
    "hinge",
    "charges",
    "attached",
    "south",
    "persistent",
];

/// Numéro de propriété dans [`FAST_PROPERTY_NAMES`] (`None` si non couverte).
#[inline]
fn fast_property_id(name: &str) -> Option<usize> {
    Some(match name {
        "facing" => 0,
        "waterlogged" => 1,
        "age" => 2,
        "lit" => 3,
        "half" => 4,
        "open" => 5,
        "powered" => 6,
        "level" => 7,
        "rotation" => 8,
        "distance" => 9,
        "up" => 10,
        "east" => 11,
        "attachment" => 12,
        "shape" => 13,
        "honey_level" => 14,
        "berries" => 15,
        "stage" => 16,
        "north" => 17,
        "layers" => 18,
        "hanging" => 19,
        "axis" => 20,
        "signal_fire" => 21,
        "part" => 22,
        "has_book" => 23,
        "face" => 24,
        "dusted" => 25,
        "type" => 26,
        "drag" => 27,
        "west" => 28,
        "thickness" => 29,
        "hinge" => 30,
        "charges" => 31,
        "attached" => 32,
        "south" => 33,
        "persistent" => 34,
        _ => return None,
    })
}

/// Cache dense `(état, propriété couverte) → index de valeur`.
///
/// `property()` était appelé des centaines de milliers de fois par tick
/// (redstone, portes, fluides, cultures, physique) et parcourait à chaque
/// fois le `Vec<(String, String)>` de l'état avec des comparaisons de chaînes.
/// La table est construite une seule fois après l'installation du registre :
/// une entrée `u16` par couple état × nom couvert (`u16::MAX` = propriété
/// absente) et une table de valeurs internées (`&'static str`, comme le
/// renvoi historique de `property`). Hors registre ou état inconnu, repli
/// sur le balayage d'origine (résultat strictement identique).
struct FastPropertyTable {
    /// `values[id]` = chaînes internées de la propriété `id`.
    values: Vec<Vec<&'static str>>,
    /// `table[state * FAST_PROPERTY_NAMES.len() + id]` = index dans
    /// `values[id]`, ou `u16::MAX` si l'état n'a pas cette propriété.
    table: Vec<u16>,
}

static FAST_PROPERTY_TABLE: OnceLock<FastPropertyTable> = OnceLock::new();

#[inline]
fn fast_property_table() -> Option<&'static FastPropertyTable> {
    // Sans registre installé, aucune table (le repli historique renvoie None).
    REGISTRY.get()?;
    if let Some(table) = FAST_PROPERTY_TABLE.get() {
        return Some(table);
    }
    let reg = REGISTRY.get()?;
    let n = FAST_PROPERTY_NAMES.len();
    let states = reg.state_count;
    let mut values: Vec<Vec<&'static str>> = vec![Vec::new(); n];
    let mut table = vec![u16::MAX; states * n];
    for (state, props) in reg.props_of_state.iter().enumerate() {
        for (name, value) in props {
            let Some(id) = fast_property_id(name) else {
                continue;
            };
            let vals = &mut values[id];
            let idx = match vals.iter().position(|v| *v == value.as_str()) {
                Some(i) => i,
                None => {
                    let leaked: &'static str = Box::leak(value.clone().into_boxed_str());
                    vals.push(leaked);
                    vals.len() - 1
                }
            };
            table[state * n + id] = idx as u16;
        }
    }
    Some(FAST_PROPERTY_TABLE.get_or_init(|| FastPropertyTable { values, table }))
}

/// Balayage historique de `state_properties` (repli et référence des tests).
fn property_by_scan(state: u16, name: &str) -> Option<&'static str> {
    state_properties(state)
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, value)| value.as_str())
}

/// Valeur textuelle d'une propriété d'un état (`None` si absente).
pub fn property(state: u16, name: &str) -> Option<&'static str> {
    if let Some(id) = fast_property_id(name) {
        if let Some(table) = fast_property_table() {
            let n = FAST_PROPERTY_NAMES.len();
            if let Some(&idx) = table.table.get(state as usize * n + id) {
                if idx == u16::MAX {
                    return None;
                }
                return table.values[id].get(idx as usize).copied();
            }
        }
    }
    property_by_scan(state, name)
}

/// État dérivé d'un état **existant** avec des propriétés surchargées : les
/// autres propriétés sont conservées (contrairement à [`state_with`], qui part
/// de l'état par défaut du bloc).
///
/// Indispensable pour les bascules de comportement : ouvrir une porte
/// (`open=true`) doit garder son `facing`/`half`/`hinge`, une trappe son
/// `facing`/`half`, etc.
///
/// Renvoie `None` si le bloc est inconnu ou si une propriété demandée n'existe
/// pas pour ce bloc.
pub fn state_with_over(state: u16, props: &[(&str, &str)]) -> Option<u16> {
    let block = block_of_state(state);
    let Some(reg) = REGISTRY.get() else {
        return state_with(block, props);
    };
    let Some(def) = reg.blocks_by_id.get(block as usize).and_then(|d| d.as_ref()) else {
        return state_with(block, props);
    };
    if def.properties.is_empty() {
        return state_with(block, props);
    }
    if state < def.min_state || state > def.max_state {
        return state_with(block, props);
    }

    // Chemin dense : lecture de l'index courant par division (poids Prismarine),
    // remplacement par delta, sans décoder ni allouer les chaînes.
    if let Some(fast) = state_prop_fast() {
        if let Some(&slot_base) = fast.slot_base.get(block as usize) {
            let mut next = state;
            let mut ok = true;
            for &(name, value) in props {
                let Some(pid) = fast.names.lookup(name) else {
                    ok = false;
                    break;
                };
                let rel = fast
                    .prop_slot
                    .get(block as usize * STATE_PROP_COUNT + pid as usize)
                    .copied()
                    .unwrap_or(STATE_SLOT_NONE);
                if rel == STATE_SLOT_NONE {
                    return None;
                }
                let rel = rel as usize;
                let slot = (slot_base + rel as u32) as usize;
                let mult = *fast.multipliers.get(slot)?;
                let num = def.properties.get(rel)?.num_values.max(1) as u32;
                let cur = ((next - def.min_state) as u32 / mult) % num;
                let new_idx = fast_value_index(fast, def, rel, slot, value)?;
                next = (next as i32
                    + (new_idx as i32 - cur as i32) * mult as i32)
                    as u16;
            }
            if ok {
                return Some(next);
            }
        }
    }

    // Balayage historique (repli) : décode les indices courants depuis l'offset
    // d'état (encodage mixte Prismarine), sans passer par les chaînes de
    // propriétés. Les blocs Vanilla ont au plus 7 propriétés : tableau sur la
    // pile (zéro allocation dans le chemin chaud des connexions/collisions).
    let prop_count = def.properties.len();
    let mut stack = [0usize; 16];
    if prop_count <= stack.len() {
        let indices = &mut stack[..prop_count];
        let mut data = (state - def.min_state) as u32;
        for i in (0..prop_count).rev() {
            let n = def.properties[i].num_values.max(1) as u32;
            indices[i] = (data % n) as usize;
            data /= n;
        }
        for (name, value) in props {
            let i = def.properties.iter().position(|p| p.name == *name)?;
            indices[i] = def.properties[i].index_of(value)?;
        }
        Some(def.encode(indices))
    } else {
        let mut indices = vec![0usize; prop_count];
        let mut data = (state - def.min_state) as u32;
        for i in (0..prop_count).rev() {
            let n = def.properties[i].num_values.max(1) as u32;
            indices[i] = (data % n) as usize;
            data /= n;
        }
        for (name, value) in props {
            let i = def.properties.iter().position(|p| p.name == *name)?;
            indices[i] = def.properties[i].index_of(value)?;
        }
        Some(def.encode(&indices))
    }
}

/// Toutes les propriétés d'un état : `&[(nom, valeur)]` dans l'ordre de
/// `blocks.json`. Tranche vide si l'état est inconnu ou sans propriétés.
pub fn state_properties(state: u16) -> &'static [(String, String)] {
    match REGISTRY.get() {
        Some(reg) => reg
            .props_of_state
            .get(state as usize)
            .map(|v| v.as_slice())
            .unwrap_or(&[]),
        None => &[],
    }
}

/// Nom technique d'un état (debug) :
/// `minecraft:oak_stairs[facing=east,half=bottom]`.
pub fn state_name(state: u16) -> String {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    let props = state_properties(state);
    if props.is_empty() {
        format!("minecraft:{name}")
    } else {
        let joined: Vec<String> = props.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!("minecraft:{name}[{}]", joined.join(","))
    }
}

/// Vrai si l'état est de l'air (`air`, `cave_air`, `void_air`).
///
/// Chemin chaud (mesher, pathfinding, ticks d'entités, physique) : table
/// dense `état → drapeau` construite une fois ; repli direct hors registre.
pub fn is_air_state(state: u16) -> bool {
    if let Some(&flags) = state_flags().and_then(|t| t.get(state as usize)) {
        return flags & FLAG_AIR != 0;
    }
    is_air_state_direct(state)
}

/// Drapeaux d'état : air (+ porte/porte en bois, dérivés du bloc).
const FLAG_AIR: u8 = 1 << 0;

static STATE_FLAGS: OnceLock<Vec<u8>> = OnceLock::new();

fn is_air_state_direct(state: u16) -> bool {
    // État d'air historique (`BLOCK_AIR` = 0, état par défaut 0) : cas le plus
    // fréquent des balayages de surface, sans passer par le registre.
    if state == 0 {
        return true;
    }
    let block = block_of_state(state);
    block == crate::world::chunk::BLOCK_AIR
        || matches!(
            crate::minecraft_data::block_name(block),
            "air" | "cave_air" | "void_air"
        )
}

#[inline]
fn state_flags() -> Option<&'static [u8]> {
    if let Some(table) = STATE_FLAGS.get() {
        return Some(table.as_slice());
    }
    let count = state_count();
    if count == 0 {
        return None;
    }
    let table = STATE_FLAGS.get_or_init(|| {
        (0..count as u16)
            .map(|state| if is_air_state_direct(state) { FLAG_AIR } else { 0 })
            .collect()
    });
    (table.len() == count).then_some(table.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        BLOCK_AIR, BLOCK_OAK_LOG, BLOCK_OAK_STAIRS, BLOCK_STONE, BLOCK_WATER,
    };

    fn data() {
        // Charge blocks.json (idempotent) — installe le registre d'états.
        assert!(
            crate::minecraft_data::init(),
            "minecraft_data_json/data/pc/1.20 absent"
        );
        assert!(is_installed());
    }

    /// État → bloc → état par défaut, sur des cas réels.
    #[test]
    fn round_trip_state_block_default() {
        data();

        // Escalier en chêne : l'état par défaut est facing=north, half=bottom.
        let stairs = default_state(BLOCK_OAK_STAIRS);
        assert_eq!(stairs, 2885);
        assert_eq!(block_of_state(stairs), BLOCK_OAK_STAIRS);
        assert_eq!(property(stairs, "facing"), Some("north"));
        assert_eq!(property(stairs, "half"), Some("bottom"));
        assert_eq!(property(stairs, "shape"), Some("straight"));
        assert_eq!(property(stairs, "waterlogged"), Some("false"));

        // Bûche : axe Y par défaut.
        let log = default_state(BLOCK_OAK_LOG);
        assert_eq!(block_of_state(log), BLOCK_OAK_LOG);
        assert_eq!(property(log, "axis"), Some("y"));

        // Eau : niveau 0 par défaut.
        let water = default_state(BLOCK_WATER);
        assert_eq!(water, 80);
        assert_eq!(block_of_state(water), BLOCK_WATER);
        assert_eq!(property(water, "level"), Some("0"));

        // Pierre : bloc sans propriétés, un seul état.
        let stone = default_state(BLOCK_STONE);
        assert_eq!(block_of_state(stone), BLOCK_STONE);
        assert_eq!(state_properties(stone), &[]);
        assert_eq!(property(stone, "facing"), None);
    }

    /// `state_with` applique les propriétés par-dessus l'état par défaut.
    #[test]
    fn state_with_builds_real_states() {
        data();

        // Escalier facing=east : half reste bottom (défaut), pas top.
        let east = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        assert_eq!(block_of_state(east), BLOCK_OAK_STAIRS);
        assert_eq!(property(east, "facing"), Some("east"));
        assert_eq!(property(east, "half"), Some("bottom"));
        assert_eq!(property(east, "shape"), Some("straight"));

        // Escalier facing=east + half=top : état complet demandé.
        let east_top =
            state_with(BLOCK_OAK_STAIRS, &[("facing", "east"), ("half", "top")]).unwrap();
        assert_eq!(block_of_state(east_top), BLOCK_OAK_STAIRS);
        assert_eq!(property(east_top, "facing"), Some("east"));
        assert_eq!(property(east_top, "half"), Some("top"));

        // Bûche axis=x.
        let x_log = state_with(BLOCK_OAK_LOG, &[("axis", "x")]).unwrap();
        assert_eq!(block_of_state(x_log), BLOCK_OAK_LOG);
        assert_eq!(property(x_log, "axis"), Some("x"));

        // Eau level=5.
        let water5 = state_with(BLOCK_WATER, &[("level", "5")]).unwrap();
        assert_eq!(block_of_state(water5), BLOCK_WATER);
        assert_eq!(property(water5, "level"), Some("5"));

        // Aucune propriété : renvoie l'état par défaut.
        assert_eq!(
            state_with(BLOCK_OAK_STAIRS, &[]),
            Some(default_state(BLOCK_OAK_STAIRS))
        );

        // Propriété ou valeur inconnue → None (jamais de panic).
        assert_eq!(state_with(BLOCK_OAK_STAIRS, &[("couleur", "bleu")]), None);
        assert_eq!(state_with(BLOCK_OAK_STAIRS, &[("facing", "up")]), None);
        assert_eq!(state_with(BLOCK_OAK_LOG, &[("level", "3")]), None);
        assert_eq!(state_with(9999, &[("facing", "east")]), None);
    }

    /// Aller-retour complet sur **tous** les états : décodage → ré-encodage.
    #[test]
    fn all_states_decode_encode_round_trip() {
        data();
        let count = state_count();
        assert!(count > 20_000, "les données 1.20.1 ont ~24 000 états");

        for state in 0..count as u32 {
            let state = state as u16;
            let block = block_of_state(state);
            let props = state_properties(state);
            let pairs: Vec<(&str, &str)> = props
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            assert_eq!(
                state_with(block, &pairs),
                Some(state),
                "état {state} ({}) ne se ré-encode pas à l'identique",
                state_name(state)
            );
        }
    }

    /// `state_with_over` conserve les propriétés de l'état existant (ouvrir une
    /// porte garde `facing`/`half`/`hinge`) ; `state_with` repart du défaut.
    #[test]
    fn state_with_over_conserve_les_autres_proprietes() {
        data();
        use crate::world::chunk::BLOCK_OAK_DOOR;

        // Porte haute `facing=south`, `hinge=right` : ouvrir ne doit changer
        // que `open`.
        let door = state_with(
            BLOCK_OAK_DOOR,
            &[
                ("facing", "south"),
                ("half", "upper"),
                ("hinge", "right"),
                ("open", "false"),
            ],
        )
        .unwrap();
        let opened = state_with_over(door, &[("open", "true")]).expect("bascule open");
        assert_eq!(property(opened, "open"), Some("true"));
        assert_eq!(property(opened, "facing"), Some("south"), "facing conservé");
        assert_eq!(property(opened, "half"), Some("upper"), "half conservé");
        assert_eq!(property(opened, "hinge"), Some("right"), "hinge conservé");
        // `state_with` (base = état par défaut) aurait remis facing=north/half=lower.
        let naive = state_with(BLOCK_OAK_DOOR, &[("open", "true")]).unwrap();
        assert_eq!(property(naive, "half"), Some("lower"));

        // Aller-retour : re-basculer rend l'état initial.
        assert_eq!(state_with_over(opened, &[("open", "false")]), Some(door));

        // Propriété inconnue du bloc → None (jamais de panic).
        assert_eq!(state_with_over(door, &[("couleur", "bleu")]), None);
    }

    /// `default_state` est idempotent et cohérent avec `block_of_state`.
    #[test]
    fn default_state_is_idempotent() {
        data();
        for block in 0..crate::minecraft_data::block_count() as u16 {
            let state = default_state(block);
            assert_eq!(block_of_state(state), block, "bloc {block}");
            assert_eq!(default_state(block_of_state(state)), state, "bloc {block}");
            assert_eq!(state_with(block, &[]), Some(state), "bloc {block}");
        }
    }

    /// Noms de debug et air.
    #[test]
    fn state_name_and_air_detection() {
        data();
        assert_eq!(
            state_name(default_state(BLOCK_OAK_STAIRS)),
            "minecraft:oak_stairs[facing=north,half=bottom,shape=straight,waterlogged=false]"
        );
        assert_eq!(state_name(default_state(BLOCK_STONE)), "minecraft:stone");

        assert!(is_air_state(default_state(BLOCK_AIR)));
        assert!(is_air_state(0));
        assert!(!is_air_state(default_state(BLOCK_STONE)));
        // cave_air / void_air sont de l'air au sens Vanilla.
        let cave_air = crate::minecraft_data::id_by_name("cave_air").expect("cave_air");
        assert!(is_air_state(default_state(cave_air)));
    }

    /// Sans données, tout retombe proprement sur l'identité — testé sur une
    /// copie du registre non installée (le registre global peut déjà l'être).
    #[test]
    fn fallback_is_identity_when_unknown() {
        // Un état au-delà des données est traité comme un bloc.
        let beyond = if is_installed() {
            state_count() as u16 + 10
        } else {
            1234
        };
        assert_eq!(block_of_state(beyond), beyond);
        assert_eq!(state_properties(beyond), &[]);
        assert_eq!(property(beyond, "facing"), None);
        // Un bloc inconnu garde son ID.
        assert_eq!(default_state(9999), 9999);
    }

    /// Tables denses `is_air_state` / `is_door` / `is_wooden_door` égales au
    /// calcul direct sur **tous** les états et **tous** les blocs.
    #[test]
    fn tables_denses_air_et_portes_egales_au_calcul_direct() {
        data();
        for state in 0..state_count() as u16 {
            assert_eq!(
                is_air_state(state),
                is_air_state_direct(state),
                "is_air_state état {state}"
            );
        }
        for block in 0..crate::minecraft_data::block_count() as u16 {
            assert_eq!(is_door(block), is_door_direct(block), "is_door bloc {block}");
            assert_eq!(
                is_wooden_door(block),
                is_wooden_door_direct(block),
                "is_wooden_door bloc {block}"
            );
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 1 000 000 classements
    /// `is_air_state` sur des états courants (air, pierre, eau, herbe,
    /// feuilles, terre…) — nom + `matches!` vs table dense octet.
    /// `cargo test --bin minecraft_rs --profile test bench_is_air_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_is_air_dense() {
        data();
        let noms = [
            "air", "stone", "water", "grass_block", "oak_leaves", "dirt", "oak_log",
            "deepslate", "sand", "gravel", "lava", "cave_air", "bedrock", "oak_planks",
            "glass", "oak_stairs", "oak_door", "iron_door", "torch", "short_grass", "iron_ore",
            "coal_ore", "diamond_ore", "oak_slab", "spruce_leaves",
        ];
        let etats: Vec<u16> = noms
            .iter()
            .filter_map(|n| crate::minecraft_data::id_by_name(n))
            .map(default_state)
            .collect();
        let n = 1_000_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        let total = etats.len();
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                if is_air_state_direct(etats[(i * 7919) % total]) {
                    acc_slow += 1;
                }
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                if is_air_state(etats[(i * 7919) % total]) {
                    acc_fast += 1;
                }
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[IS-AIR-DENSE] {n} classements ({} états) : direct {best_slow:.3} ms → dense {best_fast:.3} ms (×{:.2})",
            etats.len(),
            best_slow / best_fast.max(1e-9)
        );
    }

    /// Référence historique de `state_with` (pile d'indices + balayage de
    /// chaînes, sans allocation, exactement l'ancienne implémentation).
    fn state_with_slow(block_id: u16, props: &[(&str, &str)]) -> Option<u16> {
        let Some(def) = REGISTRY
            .get()
            .and_then(|r| r.blocks_by_id.get(block_id as usize))
            .and_then(|def| def.as_ref())
        else {
            return if props.is_empty() {
                Some(block_id)
            } else {
                None
            };
        };
        let prop_count = def.properties.len();
        let mut stack = [0usize; 16];
        if prop_count <= stack.len() {
            let indices = &mut stack[..prop_count];
            indices.copy_from_slice(&def.default_indices[..prop_count]);
            for (name, value) in props {
                let i = def.properties.iter().position(|p| p.name == *name)?;
                indices[i] = def.properties[i].index_of(value)?;
            }
            Some(def.encode(indices))
        } else {
            let mut indices = def.default_indices.clone();
            for (name, value) in props {
                let i = def.properties.iter().position(|p| p.name == *name)?;
                indices[i] = def.properties[i].index_of(value)?;
            }
            Some(def.encode(&indices))
        }
    }

    /// Référence historique de `state_with_over` (décodage sur pile + balayage
    /// de chaînes, exactement l'ancienne implémentation).
    fn state_with_over_slow(state: u16, props: &[(&str, &str)]) -> Option<u16> {
        let block = block_of_state(state);
        let Some(reg) = REGISTRY.get() else {
            return state_with_slow(block, props);
        };
        let Some(def) = reg.blocks_by_id.get(block as usize).and_then(|d| d.as_ref()) else {
            return state_with_slow(block, props);
        };
        if def.properties.is_empty() {
            return state_with_slow(block, props);
        }
        if state < def.min_state || state > def.max_state {
            return state_with_slow(block, props);
        }
        let prop_count = def.properties.len();
        let mut stack = [0usize; 16];
        if prop_count <= stack.len() {
            let indices = &mut stack[..prop_count];
            let mut data = (state - def.min_state) as u32;
            for i in (0..prop_count).rev() {
                let n = def.properties[i].num_values.max(1) as u32;
                indices[i] = (data % n) as usize;
                data /= n;
            }
            for (name, value) in props {
                let i = def.properties.iter().position(|p| p.name == *name)?;
                indices[i] = def.properties[i].index_of(value)?;
            }
            Some(def.encode(indices))
        } else {
            let mut indices = vec![0usize; prop_count];
            let mut data = (state - def.min_state) as u32;
            for i in (0..prop_count).rev() {
                let n = def.properties[i].num_values.max(1) as u32;
                indices[i] = (data % n) as usize;
                data /= n;
            }
            for (name, value) in props {
                let i = def.properties.iter().position(|p| p.name == *name)?;
                indices[i] = def.properties[i].index_of(value)?;
            }
            Some(def.encode(&indices))
        }
    }

    /// Équivalence exhaustive des tables denses `state_with` / `state_with_over`
    /// avec le balayage historique : tous les blocs, toutes leurs propriétés et
    /// toutes leurs valeurs, combinaisons, noms/valeurs invalides, blocs et
    /// états inconnus.
    #[test]
    fn tables_denses_state_with_et_over_equivalentes() {
        data();
        let mut checked = 0usize;
        for block in 0..crate::minecraft_data::block_count() as u16 {
            let def = REGISTRY
                .get()
                .and_then(|r| r.blocks_by_id.get(block as usize))
                .and_then(|d| d.as_ref())
                .cloned();
            let Some(def) = def else { continue };
            assert_eq!(state_with(block, &[]), state_with_slow(block, &[]));
            assert_eq!(
                state_with_over(def.default_state, &[]),
                state_with_over_slow(def.default_state, &[])
            );
            for prop in &def.properties {
                let n = prop.num_values.max(1) as u32;
                for idx in 0..n {
                    let value = prop.value_of(idx as usize);
                    let props = [(prop.name.as_str(), value.as_str())];
                    assert_eq!(
                        state_with(block, &props),
                        state_with_slow(block, &props),
                        "state_with bloc {} {}={}",
                        def.name, prop.name, value
                    );
                    assert_eq!(
                        state_with_over(def.default_state, &props),
                        state_with_over_slow(def.default_state, &props),
                        "state_with_over défaut bloc {} {}={}",
                        def.name, prop.name, value
                    );
                    assert_eq!(
                        state_with_over(def.max_state, &props),
                        state_with_over_slow(def.max_state, &props),
                        "state_with_over max bloc {} {}={}",
                        def.name, prop.name, value
                    );
                    checked += 3;
                }
            }
            if def.properties.len() >= 2 {
                let p0 = &def.properties[0];
                let p1 = &def.properties[def.properties.len() - 1];
                let v0 = p0.value_of((p0.num_values.max(1) as usize) - 1);
                let v1 = p1.value_of(0);
                let props = [
                    (p0.name.as_str(), v0.as_str()),
                    (p1.name.as_str(), v1.as_str()),
                ];
                let mid = def.min_state + (def.max_state - def.min_state) / 2;
                assert_eq!(state_with(block, &props), state_with_slow(block, &props));
                assert_eq!(
                    state_with_over(mid, &props),
                    state_with_over_slow(mid, &props)
                );
                // Propriété répétée : la dernière valeur gagne.
                let dup_v0 = p0.value_of(0);
                let dup_v1 = p0.value_of(1);
                let dup = [
                    (p0.name.as_str(), dup_v0.as_str()),
                    (p0.name.as_str(), dup_v1.as_str()),
                ];
                assert_eq!(state_with(block, &dup), state_with_slow(block, &dup));
                assert_eq!(
                    state_with_over(mid, &dup),
                    state_with_over_slow(mid, &dup)
                );
                checked += 4;
            }
            let bad_name = [("__inconnue", "x")];
            assert_eq!(state_with(block, &bad_name), state_with_slow(block, &bad_name));
            assert_eq!(
                state_with_over(def.default_state, &bad_name),
                state_with_over_slow(def.default_state, &bad_name)
            );
            if let Some(p) = def.properties.first() {
                let bad_val = [(p.name.as_str(), "__valeur_inconnue")];
                assert_eq!(state_with(block, &bad_val), state_with_slow(block, &bad_val));
                assert_eq!(
                    state_with_over(def.default_state, &bad_val),
                    state_with_over_slow(def.default_state, &bad_val)
                );
                // Valeur numérique exotique : `parse::<usize>` l'accepte.
                if p.kind == crate::world::block::state::PropertyKind::Int
                    && p.values.is_empty()
                {
                    let exotic = [(p.name.as_str(), "01")];
                    assert_eq!(state_with(block, &exotic), state_with_slow(block, &exotic));
                    assert_eq!(
                        state_with_over(def.default_state, &exotic),
                        state_with_over_slow(def.default_state, &exotic)
                    );
                }
            }
        }
        assert!(checked > 4000, "cas vérifiés : {checked}");
        // Bloc inconnu et états hors bornes : repli identique.
        assert_eq!(
            state_with(9999, &[("facing", "north")]),
            state_with_slow(9999, &[("facing", "north")])
        );
        assert_eq!(state_with(9999, &[]), state_with_slow(9999, &[]));
        let beyond = state_count() as u16 + 5;
        assert_eq!(
            state_with_over(beyond, &[("facing", "north")]),
            state_with_over_slow(beyond, &[("facing", "north")])
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : 300 000 appels `state_with`
    /// sur des blocs variés — balayage de chaînes + encodage complet vs delta
    /// d'index dense depuis l'état par défaut.
    /// `cargo test --bin minecraft_rs --profile test bench_state_with_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_state_with_dense() {
        data();
        let cases: Vec<(u16, &[(&str, &str)])> = vec![
            (BLOCK_OAK_STAIRS, &[("facing", "east")]),
            (BLOCK_OAK_STAIRS, &[("facing", "west"), ("half", "top")]),
            (BLOCK_OAK_LOG, &[("axis", "x")]),
            (BLOCK_WATER, &[("level", "7")]),
            (crate::minecraft_data::id_by_name("wheat").unwrap(), &[("age", "5")]),
            (
                crate::minecraft_data::id_by_name("oak_fence").unwrap(),
                &[("north", "true"), ("east", "true")],
            ),
            (
                crate::minecraft_data::id_by_name("cobblestone_wall").unwrap(),
                &[("up", "true"), ("south", "low")],
            ),
        ];
        let n = 300_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        let _ = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]);
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let (b, p) = cases[i % cases.len()];
                acc_slow += state_with_slow(b, p).unwrap_or(0) as u64;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let (b, p) = cases[i % cases.len()];
                acc_fast += state_with(b, p).unwrap_or(0) as u64;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[STATE-WITH-DENSE] {n} appels : chaînes+encode {best_slow:.3} ms → delta dense {best_fast:.3} ms (×{:.2})",
            best_slow / best_fast.max(1e-9)
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : 300 000 appels
    /// `state_with_over` sur des blocs variés — décodage complet + balayage de
    /// chaînes vs delta d'index dense.
    /// `cargo test --bin minecraft_rs --profile test bench_state_props_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_state_props_dense() {
        data();
        let cases: Vec<(u16, &[(&str, &str)])> = vec![
            (BLOCK_OAK_STAIRS, &[("facing", "east")]),
            (BLOCK_OAK_STAIRS, &[("facing", "west"), ("half", "top")]),
            (BLOCK_OAK_LOG, &[("axis", "x")]),
            (BLOCK_WATER, &[("level", "7")]),
            (crate::minecraft_data::id_by_name("wheat").unwrap(), &[("age", "5")]),
            (
                crate::minecraft_data::id_by_name("oak_fence").unwrap(),
                &[("north", "true"), ("east", "true")],
            ),
            (
                crate::minecraft_data::id_by_name("cobblestone_wall").unwrap(),
                &[("up", "true"), ("south", "low")],
            ),
        ];
        let states: Vec<u16> = cases.iter().map(|(b, _)| default_state(*b)).collect();
        let n = 300_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        // Échauffement (construction des tables).
        let _ = state_with_over(states[0], &[("facing", "east")]);
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let (_, p) = cases[i % cases.len()];
                acc_slow += state_with_over_slow(states[i % states.len()], p).unwrap_or(0) as u64;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let (_, p) = cases[i % cases.len()];
                acc_fast += state_with_over(states[i % states.len()], p).unwrap_or(0) as u64;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[STATE-WITH-OVER-DENSE] {n} appels : décodage+chaînes {best_slow:.3} ms → delta dense {best_fast:.3} ms (×{:.2})",
            best_slow / best_fast.max(1e-9)
        );
    }

}
