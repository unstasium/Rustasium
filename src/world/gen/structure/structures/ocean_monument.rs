//! `OceanMonumentStructure` + `OceanMonumentPieces` — constructeur autonome
//! branché dans [`super::StructureKind::OceanMonument`]
//! (fichier Vanilla `monument.json`).
//!
//! Port simplifié mais reconnaissable du monument océanique Vanilla
//! (`structures/OceanMonumentPieces*.java`) :
//! - emprise de **58 × 58** blocs sur **23** de haut (base au niveau
//!   `origin.1` ; l'intégration Vanilla passe `y = 39`, voir [`VANILLA_Y`]) ;
//! - enceinte extérieure en prismarine, toit, quatre ailes (N/E/S/O) creuses
//!   avec poches d'eau et d'air, tours d'angle ;
//! - cœur central en prismarine scellé autour d'un bloc d'or de 4×4×4,
//!   chambre à éponges (éponges humides/sèches), sea lanterns ;
//! - repères d'entités : 3 elder guardians et des guardians ordinaires
//!   (posés par l'intégration, pas par ce module).
//!
//! Ce module ne modifie **aucun** fichier partagé : il expose
//! [`build`] -> [`OceanMonumentLayout`], qui contient une liste
//! [`BlockUpdate`] triée et déterministe, des spawns d'entités et la
//! [`BoundingBox`] englobante. L'intégration (propriétaire de
//! `structures/mod.rs`) pourra l'envelopper dans une `Piece` et projeter les
//! updates via `StructureWorld::set_state`.
//!
//! Convention d'`origin` : **coin minimal** de l'emprise (x, z) au niveau du
//! sol (`origin.1` = `y` de la première couche). Toutes les écritures sont
//! comprises dans `origin ..= origin + (57, 22, 57)`.

use std::collections::BTreeMap;

use crate::world::block::growth::BlockUpdate;
use crate::world::block::{block_of_state, default_state};
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;

/// Largeur de l'emprise (axe X).
pub const WIDTH: i32 = 58;
/// Profondeur de l'emprise (axe Z).
pub const DEPTH: i32 = 58;
/// Hauteur totale (couche 0 = sol, couche 22 = toit).
pub const HEIGHT: i32 = 23;
/// Demi-largeur, utilisée par les intégrations centrées sur un chunk.
pub const HALF_WIDTH: i32 = WIDTH / 2;
/// `MonumentBuilding` : `origin.y` Vanilla est **fixe** (39), pas le fond
/// océanique du chunk (`m_163541_(x, 39, z, ...)`).
pub const VANILLA_Y: i32 = 39;

/// Type d'entité à faire apparaître dans le monument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonumentEntityKind {
    /// Les trois gardiens anciens du monument Vanilla.
    ElderGuardian,
    /// Gardiens ordinaires des ailes/couloirs.
    Guardian,
}

/// Spawn d'entité (position monde absolue).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonumentEntitySpawn {
    pub pos: (i32, i32, i32),
    pub kind: MonumentEntityKind,
}

/// Résultat de [`build`] : blocs, entités et boîte englobante.
#[derive(Clone, Debug)]
pub struct OceanMonumentLayout {
    /// Boîte inclusive de l'emprise (58 × 23 × 58).
    pub bounds: BoundingBox,
    /// Écritures uniques, triées par `(x, y, z)` (aucun doublon).
    pub blocks: Vec<BlockUpdate>,
    /// Entités repères (elder guardians + guardians).
    pub entities: Vec<MonumentEntitySpawn>,
    /// Origine reçue par [`build`].
    pub origin: (i32, i32, i32),
}

impl OceanMonumentLayout {
    /// État posé en `pos`, s'il existe (les airs explicites sont conservés).
    pub fn block_at(&self, pos: (i32, i32, i32)) -> Option<u16> {
        self.blocks.iter().find(|u| u.pos == pos).map(|u| u.state)
    }

    /// Nombre d'écritures dont le **bloc** porte ce nom (`strip_prefix
    /// "minecraft:"` accepté).
    pub fn count_block(&self, name: &str) -> usize {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        self.blocks
            .iter()
            .filter(|u| crate::minecraft_data::block_name(block_of_state(u.state)) == name)
            .count()
    }

    /// Nombre d'entités d'un type donné.
    pub fn count_entity(&self, kind: MonumentEntityKind) -> usize {
        self.entities.iter().filter(|e| e.kind == kind).count()
    }
}

/// Palettes d'états (résolues à l'appel : `minecraft_data` doit être chargé).
struct Palette {
    prismarine: u16,
    prismarine_bricks: u16,
    dark_prismarine: u16,
    sea_lantern: u16,
    sponge: u16,
    wet_sponge: u16,
    gold_block: u16,
    water: u16,
}

fn palette() -> Palette {
    let _ = crate::minecraft_data::init();
    let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap_or(0);
    Palette {
        prismarine: default_state(id("prismarine")),
        prismarine_bricks: default_state(id("prismarine_bricks")),
        dark_prismarine: default_state(id("dark_prismarine")),
        sea_lantern: default_state(id("sea_lantern")),
        sponge: default_state(id("sponge")),
        wet_sponge: default_state(id("wet_sponge")),
        gold_block: default_state(id("gold_block")),
        water: default_state(crate::world::chunk::BLOCK_WATER),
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

    /// Remplit une boîte inclusive (bornes inversées tolérées).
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

    /// Coque creuse : bords `edge`, intérieur `fill` (`None` = ne pas toucher).
    #[allow(clippy::too_many_arguments)]
    fn hollow(
        &mut self,
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
        edge: u16,
        fill: Option<u16>,
    ) {
        let (x1, x2) = (x1.min(x2), x1.max(x2));
        let (y1, y2) = (y1.min(y2), y1.max(y2));
        let (z1, z2) = (z1.min(z2), z1.max(z2));
        for y in y1..=y2 {
            for x in x1..=x2 {
                for z in z1..=z2 {
                    let border = x == x1 || x == x2 || y == y1 || y == y2 || z == z1 || z == z2;
                    match (border, fill) {
                        (true, _) => self.set(x, y, z, edge),
                        (false, Some(state)) => self.set(x, y, z, state),
                        (false, None) => {}
                    }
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

/// Construit un monument océanique déterministe.
///
/// `origin` est le **coin minimal** (x, y, z) ; `seed` pilote uniquement les
/// variations cosmétiques (éponges, poches d'eau, lanternes, guardians).
pub fn build(origin: (i32, i32, i32), seed: i64) -> OceanMonumentLayout {
    let (ox, oy, oz) = origin;
    let p = palette();
    let air = 0u16;
    let mut rng = Rng::legacy_seed(seed ^ 0x0CE4_4A11_7E57_0001u64 as i64);
    let bounds = BoundingBox::new(ox, oy, oz, ox + WIDTH - 1, oy + HEIGHT - 1, oz + DEPTH - 1);
    let mut c = Canvas::new(bounds);

    // ── Socle & toit ─────────────────────────────────────────────────────────
    c.fill(ox, oy, oz, ox + 57, oy, oz + 57, p.dark_prismarine);
    c.fill(
        ox + 2,
        oy,
        oz + 2,
        ox + 55,
        oy,
        oz + 55,
        p.prismarine_bricks,
    );

    c.fill(ox, oy + 22, oz, ox + 57, oy + 22, oz + 57, p.prismarine);
    // Bordure de toit + lanternes régulières.
    for i in 0..WIDTH {
        for (x, z) in [
            (ox + i, oz),
            (ox + i, oz + 57),
            (ox, oz + i),
            (ox + 57, oz + i),
        ] {
            c.set(x, oy + 22, z, p.dark_prismarine);
        }
    }
    for i in (4..WIDTH - 4).step_by(8) {
        c.set(ox + i, oy + 22, oz, p.sea_lantern);
        c.set(ox + i, oy + 22, oz + 57, p.sea_lantern);
        c.set(ox, oy + 22, oz + i, p.sea_lantern);
        c.set(ox + 57, oy + 22, oz + i, p.sea_lantern);
    }

    // ── Enceinte extérieure (2 blocs d'épaisseur, 21 de haut) ───────────────
    for y in oy + 1..=oy + 21 {
        let state = if y % 5 == 0 {
            p.prismarine
        } else {
            p.prismarine_bricks
        };
        c.fill(ox, y, oz, ox + 57, y, oz + 1, state);
        c.fill(ox, y, oz + 56, ox + 57, y, oz + 57, state);
        c.fill(ox, y, oz, ox + 1, y, oz + 57, state);
        c.fill(ox + 56, y, oz, ox + 57, y, oz + 57, state);
    }
    // Fenêtres/meurtrières en sea lantern sur les quatre faces.
    for y in [oy + 7, oy + 14] {
        for i in (ox + 4..ox + 54).step_by(6) {
            c.set(i, y, oz, p.sea_lantern);
            c.set(i, y, oz + 57, p.sea_lantern);
            c.set(ox, y, oz + (i - ox), p.sea_lantern);
            c.set(ox + 57, y, oz + (i - ox), p.sea_lantern);
        }
    }

    // ── Ailes (N/E/S/O) ─────────────────────────────────────────────────────
    // Chaque aile : sol en prismarine bricks, murs de 1, intérieur eau (bas)
    // puis air (haut), plafond, garnitures d'or et lanternes.
    let wings = [
        (ox + 14, oz + 2, ox + 43, oz + 16),  // nord
        (ox + 14, oz + 41, ox + 43, oz + 55), // sud
        (ox + 2, oz + 14, ox + 16, oz + 43),  // ouest
        (ox + 41, oz + 14, ox + 55, oz + 43), // est
    ];
    for &(x1, z1, x2, z2) in &wings {
        c.fill(x1, oy + 1, z1, x2, oy + 1, z2, p.prismarine_bricks);
        c.hollow(x1, oy + 2, z1, x2, oy + 11, z2, p.prismarine, None);
        // Poche d'eau basse + air au-dessus.
        c.fill(x1 + 1, oy + 2, z1 + 1, x2 - 1, oy + 5, z2 - 1, p.water);
        c.fill(x1 + 1, oy + 6, z1 + 1, x2 - 1, oy + 11, z2 - 1, air);
        // Plafond de l'aile.
        c.fill(x1, oy + 12, z1, x2, oy + 12, z2, p.prismarine_bricks);

        // Garniture d'or aux quatre coins intérieurs.
        for (x, z) in [
            (x1 + 2, z1 + 2),
            (x2 - 2, z1 + 2),
            (x1 + 2, z2 - 2),
            (x2 - 2, z2 - 2),
        ] {
            c.fill(x, oy + 2, z, x, oy + 4, z, p.gold_block);
        }
        // Lanternes centrales (sol + plafond).
        let (mx, mz) = (x1 + (x2 - x1) / 2, z1 + (z2 - z1) / 2);
        c.set(mx, oy + 1, mz, p.sea_lantern);
        c.set(mx, oy + 12, mz, p.sea_lantern);
        // Éponges décoratives (mélange humide/sec déterministe).
        for _ in 0..4 {
            let x = x1 + 2 + rng.next_int_bounded((x2 - x1 - 3).max(1));
            let z = z1 + 2 + rng.next_int_bounded((z2 - z1 - 3).max(1));
            let y = oy + 7 + rng.next_int_bounded(4);
            let state = if rng.next_boolean() {
                p.wet_sponge
            } else {
                p.sponge
            };
            c.set(x, y, z, state);
        }
    }

    // ── Tours d'angle ───────────────────────────────────────────────────────
    let corners = [(ox, oz), (ox + 44, oz), (ox, oz + 44), (ox + 44, oz + 44)];
    for &(x, z) in &corners {
        c.fill(x, oy + 1, z, x + 13, oy + 6, z + 13, p.prismarine_bricks);
        c.fill(x + 4, oy + 7, z + 4, x + 9, oy + 10, z + 9, p.prismarine);
        c.fill(x + 5, oy + 7, z + 5, x + 8, oy + 9, z + 8, air);
        c.fill(
            x + 6,
            oy + 11,
            z + 6,
            x + 7,
            oy + 11,
            z + 7,
            p.dark_prismarine,
        );
        c.set(x + 6, oy + 12, z + 6, p.sea_lantern);
        // Colonne d'angle.
        c.fill(x, oy + 7, z, x, oy + 13, z, p.dark_prismarine);
        c.set(x, oy + 14, z, p.sea_lantern);
    }

    // ── Cœur central (24 × 24, murs de 2) ───────────────────────────────────
    let (c1x, c1z) = (ox + 17, oz + 17);
    let (c2x, c2z) = (ox + 40, oz + 40);
    for y in oy + 1..=oy + 21 {
        let state = if y % 4 == 0 {
            p.prismarine_bricks
        } else {
            p.prismarine
        };
        c.fill(c1x, y, c1z, c2x, y, c1z + 1, state);
        c.fill(c1x, y, c2z - 1, c2x, y, c2z, state);
        c.fill(c1x, y, c1z, c1x + 1, y, c2z, state);
        c.fill(c2x - 1, y, c1z, c2x, y, c2z, state);
    }
    // Sol, plafond et volume intérieur du cœur.
    c.fill(
        c1x + 2,
        oy + 1,
        c1z + 2,
        c2x - 2,
        oy + 1,
        c2z - 2,
        p.prismarine_bricks,
    );
    c.fill(
        c1x + 2,
        oy + 21,
        c1z + 2,
        c2x - 2,
        oy + 21,
        c2z - 2,
        p.prismarine,
    );
    c.fill(c1x + 2, oy + 2, c1z + 2, c2x - 2, oy + 3, c2z - 2, p.water);
    c.fill(c1x + 2, oy + 4, c1z + 2, c2x - 2, oy + 20, c2z - 2, air);

    // Cœur d'or 4×4×4, enveloppé de dark prismarine.
    let (kx, kz) = (ox + 29, oz + 29);
    c.fill(
        kx - 3,
        oy + 8,
        kz - 3,
        kx + 2,
        oy + 13,
        kz + 2,
        p.dark_prismarine,
    );
    c.fill(
        kx - 2,
        oy + 9,
        kz - 2,
        kx + 1,
        oy + 12,
        kz + 1,
        p.gold_block,
    );

    // Lanternes du cœur (murs intérieurs + plafond).
    for i in (c1x + 3..c2x - 2).step_by(5) {
        c.set(i, oy + 6, c1z + 2, p.sea_lantern);
        c.set(i, oy + 6, c2z - 2, p.sea_lantern);
        c.set(i, oy + 16, c1z + 2, p.sea_lantern);
        c.set(i, oy + 16, c2z - 2, p.sea_lantern);
    }
    for i in (c1z + 3..c2z - 2).step_by(5) {
        c.set(c1x + 2, oy + 11, i, p.sea_lantern);
        c.set(c2x - 2, oy + 11, i, p.sea_lantern);
    }

    // Chambre à éponges (côté nord du cœur) : 9 × 5 × 4.
    let sx1 = kx - 4;
    let sz1 = oz + 20;
    c.hollow(
        sx1,
        oy + 4,
        sz1,
        sx1 + 8,
        oy + 7,
        sz1 + 4,
        p.prismarine,
        None,
    );
    c.fill(sx1 + 1, oy + 5, sz1 + 1, sx1 + 7, oy + 6, sz1 + 3, p.sponge);
    for _ in 0..6 {
        let x = sx1 + 1 + rng.next_int_bounded(7);
        let z = sz1 + 1 + rng.next_int_bounded(3);
        let y = oy + 5 + rng.next_int_bounded(2);
        c.set(x, y, z, p.wet_sponge);
    }

    // ── Passages entre le cœur et les quatre ailes ─────────────────────────
    let (mx, mz) = (ox + 29, oz + 29);
    c.fill(mx - 1, oy + 2, oz + 14, mx + 1, oy + 6, oz + 20, air); // nord
    c.fill(mx - 1, oy + 2, oz + 37, mx + 1, oy + 6, oz + 43, air); // sud
    c.fill(ox + 14, oy + 2, mz - 1, ox + 20, oy + 6, mz + 1, air); // ouest
    c.fill(ox + 37, oy + 2, mz - 1, ox + 43, oy + 6, mz + 1, air); // est
    for i in (ox + 15..ox + 43).step_by(6) {
        c.set(i, oy + 6, mz, p.sea_lantern);
        c.set(mx, oy + 6, oz + (i - ox), p.sea_lantern);
    }

    // ── Entités repères ─────────────────────────────────────────────────────
    let mut entities = vec![
        MonumentEntitySpawn {
            pos: (mx, oy + 7, mz),
            kind: MonumentEntityKind::ElderGuardian,
        },
        MonumentEntitySpawn {
            pos: (
                wings[0].0 + (wings[0].2 - wings[0].0) / 2,
                oy + 5,
                wings[0].1 + (wings[0].3 - wings[0].1) / 2,
            ),
            kind: MonumentEntityKind::ElderGuardian,
        },
        MonumentEntitySpawn {
            pos: (
                wings[1].0 + (wings[1].2 - wings[1].0) / 2,
                oy + 5,
                wings[1].1 + (wings[1].3 - wings[1].1) / 2,
            ),
            kind: MonumentEntityKind::ElderGuardian,
        },
    ];
    // Guardians ordinaires, positions tirées dans les ailes.
    let guardian_count = 6 + rng.next_int_bounded(4);
    for i in 0..guardian_count {
        let wing = &wings[(i as usize) % wings.len()];
        let x = wing.0 + 2 + rng.next_int_bounded((wing.2 - wing.0 - 3).max(1));
        let z = wing.1 + 2 + rng.next_int_bounded((wing.3 - wing.1 - 3).max(1));
        let y = oy + 3 + rng.next_int_bounded(7);
        entities.push(MonumentEntitySpawn {
            pos: (x, y, z),
            kind: MonumentEntityKind::Guardian,
        });
    }

    OceanMonumentLayout {
        bounds,
        blocks: c.into_blocks(),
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
    fn deterministic_layout() {
        data();
        let a = build((100, 40, -200), 12345);
        let b = build((100, 40, -200), 12345);
        assert_eq!(a.bounds, b.bounds);
        assert_eq!(a.blocks, b.blocks);
        assert_eq!(a.entities, b.entities);
        // Une graine différente change les variations cosmétiques.
        let c = build((100, 40, -200), 12346);
        assert_ne!(a.blocks, c.blocks);
    }

    #[test]
    fn expected_key_blocks() {
        data();
        let layout = build((0, 63, 0), 7);
        // Structure massivement en prismarine.
        assert!(
            layout.count_block("prismarine")
                + layout.count_block("prismarine_bricks")
                + layout.count_block("dark_prismarine")
                > 2_000,
            "prismarine attendue en grande quantité"
        );
        // Cœur d'or (4×4×4) + garnitures des ailes et des tours.
        assert!(layout.count_block("gold_block") >= 4 * 4 * 4);
        assert!(layout.count_block("sponge") + layout.count_block("wet_sponge") >= 8);
        // Éclairage et poches d'eau.
        assert!(layout.count_block("sea_lantern") >= 20);
        assert!(layout.count_block("water") > 100);
        // Les trois elder guardians Vanilla + des guardians.
        assert_eq!(layout.count_entity(MonumentEntityKind::ElderGuardian), 3);
        assert!(layout.count_entity(MonumentEntityKind::Guardian) >= 6);
    }

    #[test]
    fn bounds_and_no_panic() {
        data();
        for (origin, seed) in [
            ((0, 0, 0), 0),
            ((-37, 6, 91), -1),
            ((i32::MAX / 2, 20, i32::MIN / 2), i64::MIN),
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
            for e in &layout.entities {
                assert!(
                    layout.bounds.is_inside(e.pos.0, e.pos.1, e.pos.2),
                    "entité hors bornes : {:?}",
                    e.pos
                );
            }
        }
    }

    #[test]
    fn unique_writes_and_core_reachable() {
        data();
        let layout = build((10, 50, 10), 99);
        // Aucune position en double (dernière écriture gagnante).
        let mut positions: Vec<_> = layout.blocks.iter().map(|u| u.pos).collect();
        let len = positions.len();
        positions.sort_unstable();
        positions.dedup();
        assert_eq!(positions.len(), len);

        // Le bloc d'or central est bien encadré par du dark prismarine.
        let (ox, oy, oz) = layout.origin;
        let gold = layout
            .block_at((ox + 29, oy + 10, oz + 29))
            .expect("cœur d'or");
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(gold)),
            "gold_block"
        );
        let shell = layout
            .block_at((ox + 29, oy + 8, oz + 29))
            .expect("coque du cœur");
        assert_eq!(
            crate::minecraft_data::block_name(block_of_state(shell)),
            "dark_prismarine"
        );
    }
}
