//! `WoodlandMansionStructure` + `WoodlandMansionPieces` — **constructeur
//! autonome** (pas encore branché dans [`super::StructureKind`]).
//!
//! Version simplifiée mais reconnaissable du manoir de bois sombre Vanilla
//! (`structures/WoodlandMansionPieces*.java`) :
//! - emprise de **66 × 50** blocs, **3 étages** de 6 blocs (sol + murs) et un
//!   toit à gradins ;
//! - grille de **4 × 3 salles** par étage, murs séparateurs, portes, couloirs
//!   centraux en croix et escalier central qui dessert les étages ;
//! - murs extérieurs en dark oak (poteaux aux angles/tous les 6 blocs),
//!   fenêtres en vitres, coffres déterministes (table
//!   `chests/woodland_mansion`), bibliothèques/salles à manger/salles de
//!   stockage choisies par graine.
//!
//! Aucun fichier partagé n'est modifié : [`build`] renvoie un
//! [`WoodlandMansionLayout`] (blocs [`BlockUpdate`] triés, salles, coffres,
//! entités repères, boîte englobante). L'intégration (propriétaire de
//! `structures/mod.rs`) l'enveloppe dans une [`Piece`](super::Piece).
//!
//! Convention d'`origin` : **coin minimal** de l'emprise (x, z) au niveau du
//! sol (`origin.1` = première couche). Écritures bornées par
//! `origin ..= origin + (65, 21, 49)`.

use std::collections::BTreeMap;

use crate::world::block::growth::BlockUpdate;
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;

/// Largeur de l'emprise (axe X).
pub const WIDTH: i32 = 66;
/// Profondeur de l'emprise (axe Z).
pub const DEPTH: i32 = 50;
/// Hauteur d'un étage (sol compris).
pub const FLOOR_HEIGHT: i32 = 6;
/// Nombre d'étages.
pub const FLOORS: i32 = 3;
/// Hauteur totale (3 étages + toit).
pub const HEIGHT: i32 = FLOORS * FLOOR_HEIGHT + 4; // 22
/// Table de butin des coffres du manoir.
pub const LOOT_TABLE: &str = "chests/woodland_mansion";

/// Type de salle choisi de façon déterministe par la graine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MansionRoomKind {
    Empty,
    Chest,
    Library,
    Dining,
    Bedroom,
    Storage,
}

/// Salle d'un étage (boîte intérieure, murs exclus).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MansionRoom {
    /// Étage (0 = rez-de-chaussée).
    pub floor: i32,
    /// Emprise intérieure de la salle.
    pub bounds: BoundingBox,
    pub kind: MansionRoomKind,
}

/// Coffre posé par le manoir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MansionChest {
    pub pos: (i32, i32, i32),
    pub loot_table: &'static str,
}

/// Placeholder d'illager du manoir (Vanilla en fait apparaître dans les
/// salles ; le worldgen n'a pas de pipeline d'entités).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MansionEntityKind {
    Evoker,
    Vindicator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MansionEntitySpawn {
    pub pos: (i32, i32, i32),
    pub kind: MansionEntityKind,
}

/// Résultat de [`build`].
#[derive(Clone, Debug)]
pub struct WoodlandMansionLayout {
    /// Boîte inclusive de l'emprise (66 × 22 × 50).
    pub bounds: BoundingBox,
    /// Écritures uniques, triées par `(x, y, z)`.
    pub blocks: Vec<BlockUpdate>,
    /// Salles générées (ordre déterministe : étage, puis ligne, puis colonne).
    pub rooms: Vec<MansionRoom>,
    /// Coffres, avec leur table de butin.
    pub chests: Vec<MansionChest>,
    /// Illagers repères (evokers/vindicateurs).
    pub entities: Vec<MansionEntitySpawn>,
    /// Origine reçue par [`build`].
    pub origin: (i32, i32, i32),
}

impl WoodlandMansionLayout {
    /// État posé en `pos`, s'il existe.
    pub fn block_at(&self, pos: (i32, i32, i32)) -> Option<u16> {
        self.blocks.iter().find(|u| u.pos == pos).map(|u| u.state)
    }

    /// Nombre d'écritures dont le bloc porte ce nom.
    pub fn count_block(&self, name: &str) -> usize {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        self.blocks
            .iter()
            .filter(|u| crate::minecraft_data::block_name(block_of_state(u.state)) == name)
            .count()
    }

    /// Nombre de salles d'un type donné.
    pub fn count_rooms(&self, kind: MansionRoomKind) -> usize {
        self.rooms.iter().filter(|r| r.kind == kind).count()
    }
}

struct Palette {
    planks: u16,
    log: u16,
    stairs: u16,
    slab: u16,
    glass_pane: u16,
    chest: u16,
    bookshelf: u16,
    fence: u16,
    air: u16,
}

fn palette() -> Palette {
    let _ = crate::minecraft_data::init();
    let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap_or(0);
    Palette {
        planks: default_state(id("dark_oak_planks")),
        log: default_state(id("dark_oak_log")),
        stairs: id("dark_oak_stairs"),
        slab: default_state(id("dark_oak_slab")),
        glass_pane: default_state(id("glass_pane")),
        chest: default_state(id("chest")),
        bookshelf: default_state(id("bookshelf")),
        fence: default_state(id("dark_oak_fence")),
        air: 0,
    }
}

/// Toile bornée : dernières écritures gagnantes, sortie triée.
struct Canvas {
    bounds: BoundingBox,
    map: BTreeMap<(i32, i32, i32), u16>,
}

impl Canvas {
    fn new(bounds: BoundingBox) -> Self {
        Self {
            bounds,
            map: BTreeMap::new(),
        }
    }

    fn set(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if self.bounds.is_inside(x, y, z) {
            self.map.insert((x, y, z), state);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill(&mut self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32, state: u16) {
        let (x1, x2) = (x1.min(x2), x1.max(x2));
        let (y1, y2) = (y1.min(y2), y1.max(y2));
        let (z1, z2) = (z1.min(z2), z1.max(z2));
        for y in y1..=y2 {
            for x in x1..=x2 {
                for z in z1..=z2 {
                    self.set(x, y, z, state);
                }
            }
        }
    }

    fn into_blocks(self) -> Vec<BlockUpdate> {
        self.map
            .into_iter()
            .map(|(pos, state)| BlockUpdate { pos, state })
            .collect()
    }
}

/// Colonnes des salles (début de chaque salle, largeur 15).
const ROOM_X: [i32; 4] = [1, 17, 33, 49];
/// Lignes des salles (début de chaque salle, profondeur 15).
const ROOM_Z: [i32; 3] = [1, 17, 33];
/// Murs séparateurs verticaux (coordonnées locales).
const WALL_X: [i32; 3] = [16, 32, 48];
/// Murs séparateurs horizontaux (coordonnées locales).
const WALL_Z: [i32; 2] = [16, 32];

fn room_kind(roll: i32) -> MansionRoomKind {
    match roll {
        0 => MansionRoomKind::Chest,
        1 => MansionRoomKind::Library,
        2 => MansionRoomKind::Dining,
        3 => MansionRoomKind::Bedroom,
        4 => MansionRoomKind::Storage,
        _ => MansionRoomKind::Empty,
    }
}

/// Construit un manoir de bois sombre déterministe.
///
/// `origin` est le coin minimal ; `seed` détermine les types de salles et
/// l'emplacement des coffres/décors.
pub fn build(origin: (i32, i32, i32), seed: i64) -> WoodlandMansionLayout {
    let (ox, oy, oz) = origin;
    let p = palette();
    let bounds = BoundingBox::new(ox, oy, oz, ox + WIDTH - 1, oy + HEIGHT - 1, oz + DEPTH - 1);
    let mut c = Canvas::new(bounds);
    let mut rooms = Vec::with_capacity((ROOM_X.len() * ROOM_Z.len()) as usize * FLOORS as usize);
    let mut chests = Vec::new();

    // ── Sols (fondation + planchers des étages) ─────────────────────────────
    c.fill(ox, oy, oz, ox + WIDTH - 1, oy, oz + DEPTH - 1, p.planks);
    for f in 1..FLOORS {
        let base = oy + f * FLOOR_HEIGHT;
        c.fill(
            ox + 1,
            base,
            oz + 1,
            ox + WIDTH - 2,
            base,
            oz + DEPTH - 2,
            p.planks,
        );
    }

    // ── Murs extérieurs, poteaux et fenêtres, pour chaque étage ─────────────
    for f in 0..FLOORS {
        let base = oy + f * FLOOR_HEIGHT;
        let (y1, y2) = (base + 1, base + FLOOR_HEIGHT - 1);
        for y in y1..=y2 {
            // Murs en planches.
            c.fill(ox, y, oz, ox + WIDTH - 1, y, oz, p.planks);
            c.fill(
                ox,
                y,
                oz + DEPTH - 1,
                ox + WIDTH - 1,
                y,
                oz + DEPTH - 1,
                p.planks,
            );
            c.fill(ox, y, oz, ox, y, oz + DEPTH - 1, p.planks);
            c.fill(
                ox + WIDTH - 1,
                y,
                oz,
                ox + WIDTH - 1,
                y,
                oz + DEPTH - 1,
                p.planks,
            );
        }
        // Poteaux d'angle et tous les 6 blocs.
        for y in y1..=y2 {
            for x in [
                ox,
                ox + 6,
                ox + 12,
                ox + 18,
                ox + 24,
                ox + 30,
                ox + 36,
                ox + 42,
                ox + 48,
                ox + 54,
                ox + 60,
                ox + WIDTH - 1,
            ] {
                c.set(x, y, oz, p.log);
                c.set(x, y, oz + DEPTH - 1, p.log);
            }
            for z in [
                oz,
                oz + 6,
                oz + 12,
                oz + 18,
                oz + 24,
                oz + 30,
                oz + 36,
                oz + 42,
                oz + DEPTH - 1,
            ] {
                c.set(ox, y, z, p.log);
                c.set(ox + WIDTH - 1, y, z, p.log);
            }
        }
        // Fenêtres (une rangée par étage), sans dépasser sur les poteaux.
        for i in (4..WIDTH - 4).step_by(7) {
            c.set(ox + i, base + 3, oz, p.glass_pane);
            c.set(ox + i, base + 3, oz + DEPTH - 1, p.glass_pane);
        }
        for i in (4..DEPTH - 4).step_by(7) {
            c.set(ox, base + 3, oz + i, p.glass_pane);
            c.set(ox + WIDTH - 1, base + 3, oz + i, p.glass_pane);
        }
    }

    // Porte d'entrée (face nord, rez-de-chaussée).
    let mid_x = ox + WIDTH / 2;
    c.fill(mid_x - 1, oy + 1, oz, mid_x + 1, oy + 3, oz, p.air);

    // ── Murs intérieurs séparateurs (tous les étages) ───────────────────────
    for f in 0..FLOORS {
        let base = oy + f * FLOOR_HEIGHT;
        let (y1, y2) = (base + 1, base + FLOOR_HEIGHT - 1);
        for &wx in &WALL_X {
            c.fill(ox + wx, y1, oz + 1, ox + wx, y2, oz + DEPTH - 2, p.planks);
        }
        for &wz in &WALL_Z {
            c.fill(ox + 1, y1, oz + wz, ox + WIDTH - 2, y2, oz + wz, p.planks);
        }
    }

    // ── Salles : creusement, type déterministe, portes ──────────────────────
    let mut index = 0i32;
    for f in 0..FLOORS {
        let base = oy + f * FLOOR_HEIGHT;
        for &rz in &ROOM_Z {
            for &rx in &ROOM_X {
                let x1 = ox + rx;
                let z1 = oz + rz;
                let x2 = x1 + 14;
                let z2 = z1 + 14;
                // Intérieur vide (murs et sol préservés).
                c.fill(x1, base + 1, z1, x2, base + FLOOR_HEIGHT - 2, z2, p.air);

                let mut rng = Rng::legacy_seed(
                    seed ^ (f as i64).wrapping_mul(0x9E37_79B9)
                        ^ (index as i64).wrapping_mul(0x85EB_CA6B),
                );
                let kind = room_kind(rng.next_int_bounded(6));
                rooms.push(MansionRoom {
                    floor: f,
                    bounds: BoundingBox::new(x1, base + 1, z1, x2, base + FLOOR_HEIGHT - 2, z2),
                    kind,
                });
                index += 1;
            }
        }
    }

    // Couloirs centraux en croix (4 de large), creusés après les salles.
    for f in 0..FLOORS {
        let base = oy + f * FLOOR_HEIGHT;
        c.fill(
            ox + WIDTH / 2 - 2,
            base + 1,
            oz + 1,
            ox + WIDTH / 2 + 1,
            base + FLOOR_HEIGHT - 2,
            oz + DEPTH - 2,
            p.air,
        );
        c.fill(
            ox + 1,
            base + 1,
            oz + DEPTH / 2 - 2,
            ox + WIDTH - 2,
            base + FLOOR_HEIGHT - 2,
            oz + DEPTH / 2 + 1,
            p.air,
        );
    }

    // Portes entre salles et couloirs (2 de large, 3 de haut).
    for f in 0..FLOORS {
        let base = oy + f * FLOOR_HEIGHT;
        for &wx in &WALL_X {
            for &dz in &[8, 40] {
                c.fill(
                    ox + wx,
                    base + 1,
                    oz + dz,
                    ox + wx,
                    base + 3,
                    oz + dz + 1,
                    p.air,
                );
            }
        }
        for &wz in &WALL_Z {
            for &dx in &[8, 56] {
                c.fill(
                    ox + dx,
                    base + 1,
                    oz + wz,
                    ox + dx + 1,
                    base + 3,
                    oz + wz,
                    p.air,
                );
            }
        }
    }

    // ── Escalier central (dessert les trois étages) ─────────────────────────
    let stairs_east = state_with(p.stairs, &[("facing", "east")]).unwrap_or(p.stairs);
    for f in 0..FLOORS - 1 {
        let base = oy + f * FLOOR_HEIGHT;
        for i in 0..FLOOR_HEIGHT {
            let x = ox + 28 + i;
            let y = base + 1 + i;
            c.set(x, y, oz + 24, stairs_east);
            c.set(x, y, oz + 25, stairs_east);
            // Dégagement au-dessus de la marche et trémie dans le plafond.
            for dy in 1..=(FLOOR_HEIGHT - i) {
                c.set(x, y + dy, oz + 24, p.air);
                c.set(x, y + dy, oz + 25, p.air);
            }
        }
        // Trémie d'un bloc de large dans le plancher de l'étage supérieur.
        c.fill(
            ox + 31,
            base + FLOOR_HEIGHT,
            oz + 23,
            ox + 33,
            base + FLOOR_HEIGHT,
            oz + 26,
            p.air,
        );
    }

    // ── Décoration déterministe des salles ──────────────────────────────────
    for (room_index, room) in rooms.iter().enumerate() {
        let b = room.bounds;
        let base = b.min_y;
        let mut rng = Rng::legacy_seed(
            seed ^ (room.floor as i64).wrapping_mul(0x2545_F491)
                ^ (room_index as i64).wrapping_mul(0x9E37_79B9),
        );
        match room.kind {
            MansionRoomKind::Library => {
                for x in (b.min_x + 1..b.max_x).step_by(2) {
                    c.set(x, base, b.min_z + 1, p.bookshelf);
                    c.set(x, base + 1, b.min_z + 1, p.bookshelf);
                }
            }
            MansionRoomKind::Dining => {
                // Table de slab + pieds de fence.
                let cx = b.min_x + b.x_span() / 2;
                let cz = b.min_z + b.z_span() / 2;
                c.fill(cx - 2, base + 1, cz, cx + 2, base + 1, cz, p.slab);
                for x in [cx - 2, cx + 2] {
                    c.set(x, base, cz, p.fence);
                }
            }
            MansionRoomKind::Bedroom => {
                let x = b.min_x + 2;
                let z = b.max_z - 2;
                c.fill(x, base, z - 1, x + 1, base, z, p.slab);
                c.set(x, base + 1, z - 1, p.chest);
                chests.push(MansionChest {
                    pos: (x, base + 1, z - 1),
                    loot_table: LOOT_TABLE,
                });
            }
            MansionRoomKind::Chest | MansionRoomKind::Storage => {
                let n = if room.kind == MansionRoomKind::Storage {
                    2 + rng.next_int_bounded(2)
                } else {
                    1 + rng.next_int_bounded(2)
                };
                for k in 0..n {
                    let x = b.min_x + 2 + rng.next_int_bounded((b.x_span() - 4).max(1));
                    let z = if k % 2 == 0 { b.min_z + 1 } else { b.max_z - 1 };
                    c.set(x, base, z, p.chest);
                    chests.push(MansionChest {
                        pos: (x, base, z),
                        loot_table: LOOT_TABLE,
                    });
                }
            }
            MansionRoomKind::Empty => {}
        }
        // Lanterne de plafond… remplacée par un bloc de planches décoratif :
        // le manoir Vanilla n'éclaire pas toutes les salles.
    }

    // ── Toit à gradins ──────────────────────────────────────────────────────
    let roof_y = oy + FLOORS * FLOOR_HEIGHT;
    for level in 0..4 {
        let inset = level * 2;
        if WIDTH - 1 - inset <= inset || DEPTH - 1 - inset <= inset {
            break;
        }
        c.fill(
            ox + inset,
            roof_y + level,
            oz + inset,
            ox + WIDTH - 1 - inset,
            roof_y + level,
            oz + DEPTH - 1 - inset,
            p.slab,
        );
        // Arête en planches pour la silhouette.
        if level < 3 {
            c.fill(
                ox + inset + 1,
                roof_y + level,
                oz + inset + 1,
                ox + WIDTH - 2 - inset,
                roof_y + level,
                oz + DEPTH - 2 - inset,
                p.planks,
            );
        }
    }

    // ── Illagers repères (placeholders) ──────────────────────────────────────
    // Un evoker par étage dans une salle non vide, plus un vindicateur au
    // rez-de-chaussée. Positions déterministes, bornées par la salle.
    let mut entities = Vec::new();
    let mut illager_rng = Rng::legacy_seed(seed ^ 0x1A1A_6E15_0000_0001u64 as i64);
    for floor in 0..FLOORS {
        let candidates: Vec<&MansionRoom> = rooms
            .iter()
            .filter(|r| r.floor == floor && r.kind != MansionRoomKind::Empty)
            .collect();
        let room = candidates
            .get(illager_rng.next_int_bounded(candidates.len().max(1) as i32) as usize)
            .copied();
        if let Some(room) = room {
            let b = room.bounds;
            entities.push(MansionEntitySpawn {
                pos: (
                    b.min_x + illager_rng.next_int_bounded((b.x_span() - 2).max(1)),
                    b.min_y,
                    b.min_z + illager_rng.next_int_bounded((b.z_span() - 2).max(1)),
                ),
                kind: MansionEntityKind::Evoker,
            });
        }
    }
    if let Some(room) = rooms.first() {
        let b = room.bounds;
        entities.push(MansionEntitySpawn {
            pos: (b.min_x + 1, b.min_y, b.min_z + 1),
            kind: MansionEntityKind::Vindicator,
        });
    }

    WoodlandMansionLayout {
        bounds,
        blocks: c.into_blocks(),
        rooms,
        chests,
        entities,
        origin,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données de blocs requises");
    }

    #[test]
    fn deterministic_rooms_and_layout() {
        data();
        let a = build((0, 70, 0), 4242);
        let b = build((0, 70, 0), 4242);
        assert_eq!(a.blocks, b.blocks);
        assert_eq!(a.rooms, b.rooms);
        assert_eq!(a.chests, b.chests);
        // 3 étages × 4 × 3 salles.
        assert_eq!(a.rooms.len(), (FLOORS * 12) as usize);
        // Une autre graine change les types de salles / coffres.
        let c = build((0, 70, 0), 4243);
        assert_ne!(a.rooms, c.rooms);
    }

    #[test]
    fn expected_key_blocks() {
        data();
        let layout = build((-300, 64, 120), 21);
        assert!(layout.count_block("dark_oak_planks") > 3_000);
        assert!(layout.count_block("dark_oak_log") > 50);
        assert!(layout.count_block("glass_pane") > 10);
        assert!(layout.count_block("dark_oak_stairs") > 10);
        assert!(layout.count_block("bookshelf") > 0);
        assert!(!layout.chests.is_empty());
        assert!(layout.chests.iter().all(|ch| ch.loot_table == LOOT_TABLE));
        // Chaque coffre a bien un bloc coffre à sa position.
        for ch in &layout.chests {
            let state = layout.block_at(ch.pos).expect("coffre posé");
            assert_eq!(
                crate::minecraft_data::block_name(block_of_state(state)),
                "chest"
            );
        }
        // Toutes les salles sont dans les bornes.
        for room in &layout.rooms {
            assert!(layout.bounds.is_inside(
                room.bounds.min_x,
                room.bounds.min_y,
                room.bounds.min_z
            ));
            assert!(layout.bounds.is_inside(
                room.bounds.max_x,
                room.bounds.max_y,
                room.bounds.max_z
            ));
        }
    }

    #[test]
    fn bounds_and_no_panic() {
        data();
        for (origin, seed) in [
            ((0, 0, 0), 0),
            ((12_345, 63, -98_765), i64::MAX),
            ((i32::MIN / 2, 5, i32::MAX / 2), i64::MIN),
        ] {
            let layout = build(origin, seed);
            assert_eq!(layout.bounds.x_span(), WIDTH);
            assert_eq!(layout.bounds.y_span(), HEIGHT);
            assert_eq!(layout.bounds.z_span(), DEPTH);
            for u in &layout.blocks {
                assert!(
                    layout.bounds.is_inside(u.pos.0, u.pos.1, u.pos.2),
                    "bloc hors bornes : {:?}",
                    u.pos
                );
            }
            for ch in &layout.chests {
                assert!(layout.bounds.is_inside(ch.pos.0, ch.pos.1, ch.pos.2));
            }
        }
    }

    #[test]
    fn three_floors_and_stairwell_connected() {
        data();
        let layout = build((0, 64, 0), 5);
        // Une salle par étage au moins, et des planchers aux trois niveaux.
        for f in 0..FLOORS {
            assert!(layout.rooms.iter().any(|r| r.floor == f));
            assert!(layout
                .rooms
                .iter()
                .filter(|r| r.floor == f)
                .all(|r| r.bounds.min_y == 64 + f * FLOOR_HEIGHT + 1));
        }
        // L'escalier est présent aux deux volées.
        assert!(layout.count_block("dark_oak_stairs") >= (2 * FLOOR_HEIGHT) as usize);
        // La trémie de l'étage supérieur est vide (air explicite).
        let open = layout
            .block_at((0 + 31, 64 + FLOOR_HEIGHT, 0 + 24))
            .expect("trémie");
        assert!(crate::world::block::is_air_state(open));
    }
}
