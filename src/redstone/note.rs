// redstone/note.rs - Bloc de note (`NoteBlock`, 1.20.1).
//
// Comportement porté :
//   - `instrument` est choisi d'après le bloc **au-dessus** s'il s'agit d'une
//     tête (instrument `worksAboveNoteBlock`), sinon d'après le bloc
//     **en dessous** ; une tête en dessous est ignorée (harp). Le bloc de
//     note est recalculé à chaque changement de voisinage vertical (comme
//     `updateShape`) ;
//   - `powered` suit `hasNeighborSignal` ; sur **front montant**, l'événement
//     `playNote` est émis (seulement si le bloc au-dessus est de l'air, ou si
//     l'instrument est une tête/custom — `NoteBlock.playNote`) ;
//   - `note` (0-24) et `instrument` sont des propriétés d'état existantes
//     (`blocks.json`), aucune propriété nouvelle.
//
// Pas de câblage audio : l'événement est exposé via
// [`RedstoneWorld::note_block_play`] (instrument + note) pour que l'intégration
// audio le consomme. Le pitch Vanilla est `2^((note-12)/12)`.
//
// L'instrument est approché **par nom de bloc** (le module redstone ne connaît
// pas `BlockBehaviour.Properties.instrument`) ; les familles courantes
// (bois → bass, laine → guitar, verre → hat, sable/gravier → snare, blocs de
// pierre → basedrum, têtes → imitation) sont reconnues, le reste retombe sur
// `harp`.
use super::props::{prop_bool, with_bool, with_str};
use super::registry::{self, Kind};
use super::{set_state_notify, Pending, Pos, RedstoneWorld};

/// `NoteBlockInstrument.worksAboveNoteBlock` : seules les têtes et les têtes
/// personnalisées se jouent au-dessus du bloc de note.
pub fn instrument_works_above(instrument: &str) -> bool {
    matches!(
        instrument,
        "zombie" | "skeleton" | "creeper" | "dragon" | "wither_skeleton" | "piglin" | "custom_head"
    )
}

fn head_instrument(name: &str) -> Option<&'static str> {
    Some(match name {
        "zombie_head" => "zombie",
        "skeleton_skull" | "skeleton_head" => "skeleton",
        "wither_skeleton_skull" | "wither_skeleton_head" => "wither_skeleton",
        "creeper_head" => "creeper",
        "dragon_head" => "dragon",
        "piglin_head" => "piglin",
        "player_head" => "custom_head",
        _ => return None,
    })
}

/// Instrument Vanilla approximé d'un bloc (cf. en-tête).
pub fn instrument_of_name(name: &str) -> &'static str {
    if let Some(head) = head_instrument(name) {
        return head;
    }
    match name {
        "gold_block" => return "bell",
        "emerald_block" => return "bit",
        "packed_ice" => return "chime",
        "soul_sand" => return "cow_bell",
        "pumpkin" => return "didgeridoo",
        "clay" => return "flute",
        "iron_block" => return "iron_xylophone",
        "glowstone" => return "pling",
        "bone_block" => return "xylophone",
        "hay_block" => return "banjo",
        _ => {}
    }
    // Laine.
    if name.ends_with("_wool") {
        return "guitar";
    }
    // Verre / blocs lumineux.
    if name.contains("glass") || matches!(name, "beacon" | "sea_lantern" | "conduit") {
        return "hat";
    }
    // Sable, gravier, poudre de béton.
    if name == "sand"
        || name == "red_sand"
        || name.ends_with("_sand")
        || name == "gravel"
        || name.contains("suspicious_")
        || name.ends_with("_concrete_powder")
    {
        return "snare";
    }
    // Famille bois (bass).
    if is_wooden(name) {
        return "bass";
    }
    // Famille pierre (basedrum).
    if is_stone_like(name) {
        return "basedrum";
    }
    "harp"
}

fn is_wooden(name: &str) -> bool {
    const WOOD_BLOCKS: &[&str] = &[
        "note_block",
        "bookshelf",
        "chiseled_bookshelf",
        "chest",
        "trapped_chest",
        "crafting_table",
        "jukebox",
        "daylight_detector",
        "composter",
        "barrel",
        "bee_nest",
        "beehive",
        "loom",
        "cartography_table",
        "fletching_table",
        "lectern",
        "smithing_table",
        "campfire",
        "soul_campfire",
        "mangrove_roots",
        "brown_mushroom_block",
        "red_mushroom_block",
        "mushroom_stem",
        "bamboo_mosaic",
        "bamboo_mosaic_slab",
        "bamboo_mosaic_stairs",
    ];
    if WOOD_BLOCKS.contains(&name) {
        return true;
    }
    // Espèces de bois (y compris bambou, cerisier, crimson/warped).
    const SPECIES: &[&str] = &[
        "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "mangrove", "bamboo",
        "crimson", "warped",
    ];
    if SPECIES.iter().any(|s| name.starts_with(&format!("{s}_"))) {
        return true;
    }
    // Familles génériques seulement quand elles sont en bois.
    name.ends_with("_sign")
        || name.ends_with("_hanging_sign")
        || name.ends_with("_banner")
        || name.ends_with("_wall_banner")
        || name.ends_with("_fence_gate")
        || name.ends_with("_door")
        || name.ends_with("_trapdoor")
}

fn is_stone_like(name: &str) -> bool {
    if name == "nether_brick_fence" {
        return true;
    }
    const STONE_BLOCKS: &[&str] = &[
        "stone",
        "cobblestone",
        "bedrock",
        "obsidian",
        "crying_obsidian",
        "respawn_anchor",
        "netherrack",
        "basalt",
        "blackstone",
        "deepslate",
        "tuff",
        "calcite",
        "dripstone_block",
        "pointed_dripstone",
        "furnace",
        "dispenser",
        "dropper",
        "smoker",
        "blast_furnace",
        "stonecutter",
        "observer",
        "piston",
        "sticky_piston",
        "spawner",
        "enchanting_table",
        "end_portal_frame",
        "end_stone",
        "ender_chest",
        "magma_block",
        "sandstone",
        "red_sandstone",
        "smooth_stone",
        "quartz_block",
        "prismarine",
        "purpur_block",
    ];
    if STONE_BLOCKS.contains(&name) {
        return true;
    }
    name.ends_with("_terracotta")
        || name.ends_with("_concrete")
        || name.ends_with("_glazed_terracotta")
        || name.ends_with("_stone")
        || name.ends_with("_stone_bricks")
        || name.ends_with("_bricks")
        || name.ends_with("_coral_block")
        || name.ends_with("_coral")
        || name.ends_with("_coral_fan")
        || name.ends_with("_slab")
        || name.ends_with("_stairs")
        || name.ends_with("_wall")
        || name.ends_with("nylium")
}

/// Instrument effectif du bloc de note à `pos` (`setInstrument`).
pub(crate) fn instrument_at(world: &impl RedstoneWorld, pos: Pos) -> &'static str {
    let above = world.get_state((pos.0, pos.1 + 1, pos.2));
    let above_inst = instrument_of_name(registry::name_of(world.block_id(above)));
    if instrument_works_above(above_inst) {
        return above_inst;
    }
    let below = world.get_state((pos.0, pos.1 - 1, pos.2));
    let below_inst = instrument_of_name(registry::name_of(world.block_id(below)));
    if instrument_works_above(below_inst) {
        "harp"
    } else {
        below_inst
    }
}

/// `NoteBlock.neighborChanged` (+ `updateShape` pour l'instrument).
pub(crate) fn neighbor_update(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    state: u16,
) {
    if registry::kind(world.block_id(state)) != Kind::NoteBlock {
        return;
    }
    let instrument = instrument_at(world, pos);
    let mut state = state;
    if super::props::prop(state, "instrument") != Some(instrument) {
        if let Some(next) = with_str(state, "instrument", instrument) {
            set_state_notify(world, pending, pos, next);
            state = next;
        } else {
            return;
        }
    }

    let powered = prop_bool(state, "powered").unwrap_or(false);
    let receiving = super::power::is_receiving_power(world, pos);
    if receiving != powered {
        if receiving
            && (instrument_works_above(instrument)
                || registry::is_air(world.block_id(world.get_state((pos.0, pos.1 + 1, pos.2)))))
        {
            let note = super::props::prop_u8(state, "note").unwrap_or(0).min(24);
            world.note_block_play(pos, instrument, note);
        }
        if let Some(next) = with_bool(state, "powered", receiving) {
            set_state_notify(world, pending, pos, next);
        }
    }
}

/// Interaction manuelle d'un bloc de note (`NoteBlock.use` / `attack`) :
/// recalcule l'instrument (`setInstrument`), cycle `note` 0→1→…→24→0 si
/// `cycle` (clic droit ; `attack` rejoue sans cycler), écrit l'état puis émet
/// `playNote` (`pending_note_blocks`). Renvoie `None` si ce n'est pas un bloc
/// de note.
pub(crate) fn manual_use(
    world: &mut impl RedstoneWorld,
    pending: &mut Pending,
    pos: Pos,
    cycle: bool,
) -> Option<(u8, &'static str)> {
    let state = world.get_state(pos);
    if registry::kind(world.block_id(state)) != Kind::NoteBlock {
        return None;
    }
    let instrument = instrument_at(world, pos);
    let mut current = state;
    if super::props::prop(current, "instrument") != Some(instrument) {
        if let Some(next) = with_str(current, "instrument", instrument) {
            set_state_notify(world, pending, pos, next);
            current = next;
        }
    }
    let note = if cycle {
        let next_note = (super::props::prop_u8(current, "note").unwrap_or(0) + 1) % 25;
        if let Some(next) = super::props::with_u8(current, "note", next_note) {
            set_state_notify(world, pending, pos, next);
        }
        next_note
    } else {
        super::props::prop_u8(current, "note").unwrap_or(0).min(24)
    };
    // `NoteBlock.playNote` : joue seulement si le dessus est vide ou si
    // l'instrument est une tête/custom (`worksAboveNoteBlock`).
    let above = world.get_state((pos.0, pos.1 + 1, pos.2));
    if instrument_works_above(instrument) || registry::is_air(world.block_id(above)) {
        world.note_block_play(pos, instrument, note);
    }
    Some((note, instrument))
}

/// Pitch Vanilla (`NoteBlock.getPitchFromNote`) : `2^((note-12)/12)`.
pub fn pitch(note: u8) -> f32 {
    2.0f32.powf((note.min(24) as f32 - 12.0) / 12.0)
}
