//! `EndCityStructure` + `EndCityPieces` — constructeur autonome branché dans
//! [`super::StructureKind::EndCity`] (fichier Vanilla `end_city.json`).
//!
//! Version simplifiée mais reconnaissable de la cité de l'End Vanilla
//! (`structures/EndCityPieces*.java`) : une tour en trois tronçons
//! (`Base` → `Middle` → `Top`) surmontée d'une flèche, plus le **vaisseau**
//! latéral avec son mât et la salle de l'élytre.
//!
//! - tour : emprise 9 × 9, murs de purpur, piliers de purpur, sols en
//!   `end_stone_bricks`, vitres de verre teinté magenta, end rods ;
//! - tronçon haut effilé (9 → 7 → 5) puis toit en gradins ;
//! - vaisseau : coque en purpur/end stone, pont, mât, cabine et coffres
//!   (`chests/end_city_treasure`) ;
//! - repères : shulkers (entités) et élytre (objet) — l'intégration les
//!   matérialisera.
//!
//! Aucun fichier partagé n'est modifié : [`build`] renvoie un
//! [`EndCityLayout`] (pièces, blocs [`BlockUpdate`] triés, coffres, entités,
//! objets, boîte englobante). L'intégration (propriétaire de
//! `structures/mod.rs`) pourra l'envelopper dans une `Piece`.
//!
//! Convention d'`origin` : **centre** de la tour au niveau de son sol
//! (`origin.1` = première couche). La tour occupe `x/z = origin ± 4` ; le
//! vaisseau s'étend vers `+X`.

use std::collections::BTreeMap;

use crate::world::block::growth::BlockUpdate;
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;

/// Demi-largeur de la tour (emprise 9 × 9).
pub const TOWER_HALF: i32 = 4;
/// Hauteur du tronçon `Base`.
pub const BASE_HEIGHT: i32 = 12;
/// Hauteur du tronçon `Middle`.
pub const MIDDLE_HEIGHT: i32 = 12;
/// Hauteur du tronçon `Top` (toit et flèche compris).
pub const TOP_HEIGHT: i32 = 18;
/// Hauteur totale de la tour.
pub const TOWER_HEIGHT: i32 = BASE_HEIGHT + MIDDLE_HEIGHT + TOP_HEIGHT; // 42
/// Table de butin des coffres de la cité.
pub const LOOT_TABLE: &str = "chests/end_city_treasure";

/// Type de pièce de la cité.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndCityPieceKind {
    Base,
    Middle,
    Top,
    Ship,
}

/// Entité repère.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndCityEntitySpawn {
    pub pos: (i32, i32, i32),
    /// `"shulker"` (placeholder d'entité).
    pub kind: &'static str,
}

/// Objet repère (l'élytre du vaisseau).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndCityItemSpawn {
    pub pos: (i32, i32, i32),
    /// `"elytra"`.
    pub item: &'static str,
}

/// Coffre posé par la cité.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndCityChest {
    pub pos: (i32, i32, i32),
    pub loot_table: &'static str,
}

/// Une pièce de la cité (blocs bornés par `bounds`).
#[derive(Clone, Debug)]
pub struct EndCityPiece {
    pub kind: EndCityPieceKind,
    pub bounds: BoundingBox,
    pub blocks: Vec<BlockUpdate>,
}

/// Résultat de [`build`].
#[derive(Clone, Debug)]
pub struct EndCityLayout {
    /// Boîte englobante de toutes les pièces.
    pub bounds: BoundingBox,
    /// Pièces dans l'ordre : base, middle, top, ship.
    pub pieces: Vec<EndCityPiece>,
    /// Blocs de toutes les pièces, concaténés (tri par pièce puis position).
    pub blocks: Vec<BlockUpdate>,
    pub chests: Vec<EndCityChest>,
    pub entities: Vec<EndCityEntitySpawn>,
    pub items: Vec<EndCityItemSpawn>,
    /// Origine reçue par [`build`].
    pub origin: (i32, i32, i32),
}

impl EndCityLayout {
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

    /// Pièce d'un type donné.
    pub fn piece(&self, kind: EndCityPieceKind) -> Option<&EndCityPiece> {
        self.pieces.iter().find(|p| p.kind == kind)
    }
}

struct Palette {
    purpur: u16,
    pillar: u16,
    slab: u16,
    end_stone: u16,
    end_stone_bricks: u16,
    glass: u16,
    end_rod: u16,
    chest: u16,
    air: u16,
}

fn palette() -> Palette {
    let _ = crate::minecraft_data::init();
    let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap_or(0);
    let pillar = default_state(id("purpur_pillar"));
    Palette {
        purpur: default_state(id("purpur_block")),
        pillar: state_with(pillar, &[("axis", "y")]).unwrap_or(pillar),
        slab: default_state(id("purpur_slab")),
        end_stone: default_state(id("end_stone")),
        end_stone_bricks: default_state(id("end_stone_bricks")),
        glass: default_state(id("magenta_stained_glass")),
        end_rod: default_state(id("end_rod")),
        chest: default_state(id("chest")),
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

/// Coque carrée d'un tronçon : sol, murs, plafond et fenêtres.
#[allow(clippy::too_many_arguments)]
fn tower_shell(c: &mut Canvas, cx: i32, cz: i32, y0: i32, height: i32, half: i32, p: &Palette) {
    let (x1, x2) = (cx - half, cx + half);
    let (z1, z2) = (cz - half, cz + half);
    // Sol et plafond.
    c.fill(x1, y0, z1, x2, y0, z2, p.end_stone_bricks);
    c.fill(x1, y0 + height - 1, z1, x2, y0 + height - 1, z2, p.purpur);
    // Murs.
    for y in y0 + 1..y0 + height - 1 {
        c.fill(x1, y, z1, x2, y, z1, p.purpur);
        c.fill(x1, y, z2, x2, y, z2, p.purpur);
        c.fill(x1, y, z1, x1, y, z2, p.purpur);
        c.fill(x2, y, z1, x2, y, z2, p.purpur);
    }
    // Piliers aux angles.
    for (x, z) in [(x1, z1), (x2, z1), (x1, z2), (x2, z2)] {
        for y in y0 + 1..y0 + height - 1 {
            c.set(x, y, z, p.pillar);
        }
    }
    // Intérieur vide.
    c.fill(
        x1 + 1,
        y0 + 1,
        z1 + 1,
        x2 - 1,
        y0 + height - 2,
        z2 - 1,
        p.air,
    );
    // Fenêtres (deux niveaux, centres de faces).
    for y in [y0 + 4, y0 + height - 4] {
        if y > y0 && y < y0 + height - 1 {
            c.set(cx, y, z1, p.glass);
            c.set(cx, y, z2, p.glass);
            c.set(x1, y, cz, p.glass);
            c.set(x2, y, cz, p.glass);
            c.set(cx - 2, y, z1, p.glass);
            c.set(cx + 2, y, z1, p.glass);
            c.set(cx - 2, y, z2, p.glass);
            c.set(cx + 2, y, z2, p.glass);
        }
    }
}

fn new_piece(kind: EndCityPieceKind, bounds: BoundingBox, canvas: Canvas) -> EndCityPiece {
    EndCityPiece {
        kind,
        bounds,
        blocks: canvas.into_blocks(),
    }
}

/// Construit une cité de l'End déterministe.
///
/// `origin` est le centre de la tour au niveau du sol ; `seed` pilote les
/// coffres, les shulkers et quelques variations de vitres.
pub fn build(origin: (i32, i32, i32), seed: i64) -> EndCityLayout {
    let (ox, oy, oz) = origin;
    let p = palette();
    let mut rng = Rng::legacy_seed(seed ^ 0xE4D_C17A_0000_0001u64 as i64);
    let mut pieces = Vec::with_capacity(4);
    let mut chests = Vec::new();
    let mut entities = Vec::new();
    let mut items = Vec::new();

    // ── Base (y 0..11) ──────────────────────────────────────────────────────
    let base_bounds = BoundingBox::new(
        ox - TOWER_HALF,
        oy,
        oz - TOWER_HALF,
        ox + TOWER_HALF,
        oy + BASE_HEIGHT - 1,
        oz + TOWER_HALF,
    );
    let mut c = Canvas::new(base_bounds);
    tower_shell(&mut c, ox, oz, oy, BASE_HEIGHT, TOWER_HALF, &p);
    // Variation déterministe des vitres de la base (pilotée par la graine).
    let vy = oy + 2 + rng.next_int_bounded(3);
    let vx = ox - 2 + rng.next_int_bounded(5);
    let vz = oz - 2 + rng.next_int_bounded(5);
    c.set(vx, vy, oz - TOWER_HALF, p.glass);
    c.set(ox - TOWER_HALF, vy, vz, p.glass);
    // Coffres contre les murs, positions symétriques déterministes.
    for (dx, dz) in [(-2, -2), (2, 2)] {
        let pos = (ox + dx, oy + 1, oz + dz);
        c.set(pos.0, pos.1, pos.2, p.chest);
        chests.push(EndCityChest {
            pos,
            loot_table: LOOT_TABLE,
        });
    }
    // Shulkers.
    for (dx, dz) in [(-2, 2), (2, -2)] {
        entities.push(EndCityEntitySpawn {
            pos: (ox + dx, oy + 1, oz + dz),
            kind: "shulker",
        });
    }
    pieces.push(new_piece(EndCityPieceKind::Base, base_bounds, c));

    // ── Middle (y 12..23) + balcons ─────────────────────────────────────────
    let mid_y = oy + BASE_HEIGHT;
    let balcony = TOWER_HALF + 2;
    let middle_bounds = BoundingBox::new(
        ox - balcony,
        mid_y,
        oz - balcony,
        ox + balcony,
        mid_y + MIDDLE_HEIGHT - 1,
        oz + balcony,
    );
    let mut c = Canvas::new(middle_bounds);
    tower_shell(&mut c, ox, oz, mid_y, MIDDLE_HEIGHT, TOWER_HALF, &p);
    // Balcons : anneau de slabs à mi-hauteur, poteaux aux angles.
    for (dx, dz) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
        let x = ox + dx * balcony;
        let z = oz + dz * balcony;
        c.fill(x, mid_y + 5, z, x, mid_y + 7, z, p.pillar);
        c.set(x, mid_y + 8, z, p.end_rod);
    }
    for x in ox - balcony..=ox + balcony {
        c.set(x, mid_y + 5, oz - balcony, p.slab);
        c.set(x, mid_y + 5, oz + balcony, p.slab);
    }
    for z in oz - balcony..=oz + balcony {
        c.set(ox - balcony, mid_y + 5, z, p.slab);
        c.set(ox + balcony, mid_y + 5, z, p.slab);
    }
    // Shulkers sur le palier.
    for (dx, dz) in [(-2, 2), (2, -2), (0, 0)] {
        entities.push(EndCityEntitySpawn {
            pos: (ox + dx, mid_y + 1, oz + dz),
            kind: "shulker",
        });
    }
    chests.push(EndCityChest {
        pos: (ox + 2, mid_y + 1, oz - 2),
        loot_table: LOOT_TABLE,
    });
    c.set(ox + 2, mid_y + 1, oz - 2, p.chest);
    pieces.push(new_piece(EndCityPieceKind::Middle, middle_bounds, c));

    // ── Top (y 24..41) : 9 → 7 → 5 puis toit ───────────────────────────────
    let top_y = oy + BASE_HEIGHT + MIDDLE_HEIGHT;
    let top_bounds = BoundingBox::new(
        ox - TOWER_HALF,
        top_y,
        oz - TOWER_HALF,
        ox + TOWER_HALF,
        top_y + TOP_HEIGHT - 1,
        oz + TOWER_HALF,
    );
    let mut c = Canvas::new(top_bounds);
    // Sections (début relatif, fin relative, demi-largeur).
    for &(start, end, half) in &[(0, 4, 4), (5, 9, 3), (10, 13, 2)] {
        let y0 = top_y + start;
        let height = end - start + 1;
        tower_shell(&mut c, ox, oz, y0, height, half, &p);
        // Ouverture de circulation entre sections.
        c.fill(ox - 1, y0, oz - 1, ox + 1, y0, oz + 1, p.air);
    }
    // Toit en gradins et flèche.
    c.fill(
        ox - 2,
        top_y + 14,
        oz - 2,
        ox + 2,
        top_y + 14,
        oz + 2,
        p.purpur,
    );
    c.fill(
        ox - 1,
        top_y + 15,
        oz - 1,
        ox + 1,
        top_y + 15,
        oz + 1,
        p.slab,
    );
    c.set(ox, top_y + 16, oz, p.purpur);
    c.set(ox, top_y + 17, oz, p.end_rod);
    // Passage vers le vaisseau (+X), à la hauteur du pont.
    c.fill(ox + 3, top_y + 5, oz - 1, ox + 4, top_y + 7, oz + 1, p.air);
    // Coffre et shulkers du sommet.
    chests.push(EndCityChest {
        pos: (ox - 2, top_y + 1, oz - 2),
        loot_table: LOOT_TABLE,
    });
    c.set(ox - 2, top_y + 1, oz - 2, p.chest);
    for (dx, dz) in [(-2, 2), (2, -2)] {
        entities.push(EndCityEntitySpawn {
            pos: (ox + dx, top_y + 1, oz + dz),
            kind: "shulker",
        });
    }
    pieces.push(new_piece(EndCityPieceKind::Top, top_bounds, c));

    // ── Vaisseau (+X), pont à `top_y + 5` ──────────────────────────────────
    let ship_y = top_y + 5; // = oy + 29
    let ship_bounds = BoundingBox::new(ox + 5, ship_y, oz - 4, ox + 24, ship_y + 12, oz + 4);
    let mut c = Canvas::new(ship_bounds);
    // Coque : fond + flancs, effilée vers la proue (+X).
    let width_at = |x: i32| -> i32 {
        let dx = x - (ox + 5);
        if dx >= 19 {
            2
        } else if dx >= 16 {
            3
        } else {
            4
        }
    };
    for x in ox + 5..=ox + 24 {
        let w = width_at(x);
        c.fill(x, ship_y, oz - w, x, ship_y, oz + w, p.end_stone);
        for y in ship_y + 1..=ship_y + 3 {
            c.fill(x, y, oz - w, x, y, oz - w, p.purpur);
            c.fill(x, y, oz + w, x, y, oz + w, p.purpur);
            // Le pont est couvert plus bas.
            c.fill(x, y, oz - w + 1, x, y, oz + w - 1, p.air);
        }
        // Pont en slabs.
        c.fill(x, ship_y + 4, oz - w, x, ship_y + 4, oz + w, p.slab);
    }
    // Proue et poupe fermées.
    for (x, dir) in [(ox + 5, -1), (ox + 24, 1)] {
        let _ = dir;
        let w = width_at(x);
        c.fill(x, ship_y, oz - w, x, ship_y + 4, oz - w, p.purpur);
        c.fill(x, ship_y, oz + w, x, ship_y + 4, oz + w, p.purpur);
    }
    // Mât central.
    c.fill(ox + 12, ship_y + 5, oz, ox + 12, ship_y + 11, oz, p.pillar);
    c.set(ox + 12, ship_y + 12, oz, p.end_rod);
    // Vergue.
    c.fill(ox + 10, ship_y + 9, oz, ox + 14, ship_y + 9, oz, p.purpur);
    // Cabine de poupe (salle de l'élytre).
    let cabin_x1 = ox + 17;
    let cabin_x2 = ox + 21;
    c.fill(
        cabin_x1,
        ship_y + 4,
        oz - 2,
        cabin_x2,
        ship_y + 4,
        oz + 2,
        p.purpur,
    );
    c.fill(
        cabin_x1,
        ship_y + 8,
        oz - 2,
        cabin_x2,
        ship_y + 8,
        oz + 2,
        p.purpur,
    );
    for y in ship_y + 5..=ship_y + 7 {
        c.fill(cabin_x1, y, oz - 2, cabin_x2, y, oz - 2, p.purpur);
        c.fill(cabin_x1, y, oz + 2, cabin_x2, y, oz + 2, p.purpur);
        c.fill(cabin_x1, y, oz - 2, cabin_x1, y, oz + 2, p.purpur);
        c.fill(cabin_x2, y, oz - 2, cabin_x2, y, oz + 2, p.purpur);
        c.fill(cabin_x1 + 1, y, oz - 1, cabin_x2 - 1, y, oz + 1, p.air);
    }
    // Porte de cabine côté tour.
    c.fill(cabin_x1, ship_y + 5, oz, cabin_x1, ship_y + 6, oz, p.air);
    // Élytre (objet repère) + coffre du trésor.
    items.push(EndCityItemSpawn {
        pos: (ox + 19, ship_y + 5, oz),
        item: "elytra",
    });
    chests.push(EndCityChest {
        pos: (ox + 20, ship_y + 5, oz + 1),
        loot_table: LOOT_TABLE,
    });
    c.set(ox + 20, ship_y + 5, oz + 1, p.chest);
    // Shulkers sur le pont.
    for (dx, dz) in [(8, -3), (8, 3), (15, 0)] {
        entities.push(EndCityEntitySpawn {
            pos: (ox + dx, ship_y + 5, oz + dz),
            kind: "shulker",
        });
    }
    // Passerelle tour → vaisseau.
    c.fill(ox + 5, ship_y, oz - 1, ox + 8, ship_y, oz + 1, p.purpur);
    c.fill(
        ox + 5,
        ship_y + 1,
        oz - 1,
        ox + 8,
        ship_y + 1,
        oz + 1,
        p.air,
    );
    pieces.push(new_piece(EndCityPieceKind::Ship, ship_bounds, c));

    let bounds = BoundingBox::encapsulating(&pieces.iter().map(|p| p.bounds).collect::<Vec<_>>())
        .unwrap_or_else(|| BoundingBox::of_block(ox, oy, oz));
    let blocks = pieces
        .iter()
        .flat_map(|p| p.blocks.iter().copied())
        .collect();

    EndCityLayout {
        bounds,
        pieces,
        blocks,
        chests,
        entities,
        items,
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
    fn deterministic_layout() {
        data();
        let a = build((200, 90, -50), 77);
        let b = build((200, 90, -50), 77);
        assert_eq!(a.bounds, b.bounds);
        assert_eq!(a.blocks, b.blocks);
        assert_eq!(a.chests, b.chests);
        assert_eq!(a.entities, b.entities);
        assert_eq!(a.items, b.items);
        // Trois tronçons + vaisseau, dans l'ordre.
        assert_eq!(a.pieces.len(), 4);
        assert_eq!(
            a.piece(EndCityPieceKind::Base).map(|p| p.kind),
            Some(EndCityPieceKind::Base)
        );
        assert_eq!(
            a.piece(EndCityPieceKind::Ship).map(|p| p.kind),
            Some(EndCityPieceKind::Ship)
        );
    }

    #[test]
    fn expected_key_blocks() {
        data();
        let layout = build((0, 80, 0), 3);
        assert!(layout.count_block("purpur_block") > 500);
        assert!(layout.count_block("end_stone_bricks") > 100);
        assert!(layout.count_block("end_stone") > 50);
        assert!(layout.count_block("end_rod") >= 4);
        assert!(layout.count_block("magenta_stained_glass") > 20);
        assert!(!layout.chests.is_empty());
        assert!(layout.chests.iter().all(|ch| ch.loot_table == LOOT_TABLE));
        // Au moins un shulker par tronçon, et l'élytre du vaisseau.
        assert!(layout.entities.len() >= 8);
        assert!(layout.entities.iter().all(|e| e.kind == "shulker"));
        assert_eq!(layout.items.len(), 1);
        assert_eq!(layout.items[0].item, "elytra");
    }

    #[test]
    fn piece_and_global_bounds() {
        data();
        for (origin, seed) in [
            ((0, 0, 0), 0),
            ((-1234, 64, 4321), -42),
            ((i32::MAX / 2, 40, i32::MIN / 2), i64::MIN),
        ] {
            let layout = build(origin, seed);
            assert_eq!(layout.bounds.y_span(), TOWER_HEIGHT);
            for piece in &layout.pieces {
                for u in &piece.blocks {
                    assert!(
                        piece.bounds.is_inside(u.pos.0, u.pos.1, u.pos.2),
                        "bloc {:?} hors de la pièce {:?}",
                        u.pos,
                        piece.kind
                    );
                    assert!(layout.bounds.is_inside(u.pos.0, u.pos.1, u.pos.2));
                }
            }
            for ch in &layout.chests {
                assert!(layout.bounds.is_inside(ch.pos.0, ch.pos.1, ch.pos.2));
                let state = layout.block_at(ch.pos).expect("coffre posé");
                assert_eq!(
                    crate::minecraft_data::block_name(block_of_state(state)),
                    "chest"
                );
            }
            for e in &layout.entities {
                assert!(layout.bounds.is_inside(e.pos.0, e.pos.1, e.pos.2));
            }
            for it in &layout.items {
                assert!(layout.bounds.is_inside(it.pos.0, it.pos.1, it.pos.2));
            }
        }
    }

    #[test]
    fn no_panic_and_tower_stack() {
        data();
        // Graines variées, y compris négatives : la tour reste empilée.
        for seed in [0, 1, -1, i64::MAX, i64::MIN] {
            let layout = build((5, 60, 5), seed);
            let base = layout.piece(EndCityPieceKind::Base).expect("base");
            let middle = layout.piece(EndCityPieceKind::Middle).expect("middle");
            let top = layout.piece(EndCityPieceKind::Top).expect("top");
            assert_eq!(base.bounds.max_y + 1, middle.bounds.min_y);
            assert_eq!(middle.bounds.max_y + 1, top.bounds.min_y);
            // Le vaisseau est accroché au tronçon haut.
            let ship = layout.piece(EndCityPieceKind::Ship).expect("ship");
            assert!(ship.bounds.min_x > top.bounds.max_x);
            assert_eq!(
                ship.blocks.iter().filter(|u| u.state != 0).count() > 0,
                true
            );
        }
    }
}
