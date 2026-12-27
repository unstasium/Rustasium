//! Port de `OreVeinifier.java` (1.20.1) : filons de cuivre (y 0..50) et de fer
//! (y -60..-8) dans la pierre, pilotés par `vein_toggle` / `vein_ridged` /
//! `vein_gap` du routeur et par l'aléa positionnel `minecraft:ore`.
//!
//! Cuivre : `granite` en remplissage, `copper_ore`, 2 % `raw_copper_block`.
//! Fer : `tuff` en remplissage, `deepslate_iron_ore`, 2 % `raw_iron_block`.

use super::blocks::{
    BLOCK_AIR, BLOCK_COPPER_ORE, BLOCK_DEEPSLATE_IRON_ORE, BLOCK_GRANITE, BLOCK_RAW_COPPER_BLOCK,
    BLOCK_RAW_IRON_BLOCK, BLOCK_TUFF,
};
use super::density::{DfRef, Point};
use super::rng::PositionalFactory;

const VEININESS_THRESHOLD: f64 = 0.4;
const EDGE_ROUNDOFF_BEGIN: f64 = 20.0;
const MAX_EDGE_ROUNDOFF: f64 = 0.2;
const VEIN_SOLIDNESS: f32 = 0.7;
const MIN_RICHNESS: f64 = 0.1;
const MAX_RICHNESS: f64 = 0.3;
const MAX_RICHNESS_THRESHOLD: f64 = 0.6;
const CHANCE_OF_RAW_ORE_BLOCK: f32 = 0.02;
const SKIP_ORE_IF_GAP_NOISE_IS_BELOW: f64 = -0.3;

/// `OreVeinifier.VeinType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VeinType {
    Copper,
    Iron,
}

impl VeinType {
    pub fn min_y(self) -> i32 {
        match self {
            VeinType::Copper => 0,
            VeinType::Iron => -60,
        }
    }

    pub fn max_y(self) -> i32 {
        match self {
            VeinType::Copper => 50,
            VeinType::Iron => -8,
        }
    }

    pub fn ore(self) -> u16 {
        match self {
            VeinType::Copper => BLOCK_COPPER_ORE,
            VeinType::Iron => BLOCK_DEEPSLATE_IRON_ORE,
        }
    }

    pub fn raw_ore_block(self) -> u16 {
        match self {
            VeinType::Copper => BLOCK_RAW_COPPER_BLOCK,
            VeinType::Iron => BLOCK_RAW_IRON_BLOCK,
        }
    }

    pub fn filler(self) -> u16 {
        match self {
            VeinType::Copper => BLOCK_GRANITE,
            VeinType::Iron => BLOCK_TUFF,
        }
    }
}

/// `OreVeinifier` (les trois fonctions sont les champs mappés du `NoiseChunk`).
pub struct OreVeinifier {
    vein_toggle: DfRef,
    vein_ridged: DfRef,
    vein_gap: DfRef,
    ore_random: PositionalFactory,
}

impl OreVeinifier {
    pub fn new(
        vein_toggle: DfRef,
        vein_ridged: DfRef,
        vein_gap: DfRef,
        ore_random: PositionalFactory,
    ) -> Self {
        Self {
            vein_toggle,
            vein_ridged,
            vein_gap,
            ore_random,
        }
    }

    /// `OreVeinifier.create(...)` appliqué à un point du chunk courant.
    /// `None` = pas de filon (le bloc reste le bloc par défaut).
    pub fn compute(&self, p: Point) -> Option<u16> {
        // Garde de plage équivalente à Java : cuivre y ∈ [0, 50], fer
        // y ∈ [-60, -8]. Hors de [-60, 50], `k >= 0 && j >= 0` est faux pour
        // les deux types quel que soit le signe de `vein_toggle`, donc le
        // résultat est `None` sans consommer d'aléa. Évite l'évaluation du
        // bruit `vein_toggle` (71 % du monde vertical).
        if !(-60..=50).contains(&p.y) {
            return None;
        }
        let d0 = self.vein_toggle.compute_ctx(p, true);
        let i = p.y;
        let vein_type = if d0 > 0.0 {
            VeinType::Copper
        } else {
            VeinType::Iron
        };
        let d1 = d0.abs();
        let j = vein_type.max_y() - i;
        let k = i - vein_type.min_y();
        if k >= 0 && j >= 0 {
            let l = j.min(k);
            let d2 = clamped_map(l as f64, 0.0, EDGE_ROUNDOFF_BEGIN, -MAX_EDGE_ROUNDOFF, 0.0);
            if d1 + d2 < VEININESS_THRESHOLD {
                return None;
            }
            let mut randomsource = self.ore_random.at(p.x, i, p.z);
            if randomsource.next_float() > VEIN_SOLIDNESS {
                return None;
            }
            if self.vein_ridged.compute_ctx(p, true) >= 0.0 {
                return None;
            }
            let d3 = clamped_map(
                d1,
                VEININESS_THRESHOLD,
                MAX_RICHNESS_THRESHOLD,
                MIN_RICHNESS,
                MAX_RICHNESS,
            );
            if (randomsource.next_float() as f64) < d3
                && self.vein_gap.compute_ctx(p, true) > SKIP_ORE_IF_GAP_NOISE_IS_BELOW
            {
                return Some(if randomsource.next_float() < CHANCE_OF_RAW_ORE_BLOCK {
                    vein_type.raw_ore_block()
                } else {
                    vein_type.ore()
                });
            }
            Some(vein_type.filler())
        } else {
            None
        }
    }
}

/// `Mth.clampedMap`.
fn clamped_map(v: f64, from: f64, to: f64, from_value: f64, to_value: f64) -> f64 {
    let t = (v - from) / (to - from);
    if t < 0.0 {
        from_value
    } else if t > 1.0 {
        to_value
    } else {
        from_value + t * (to_value - from_value)
    }
}
