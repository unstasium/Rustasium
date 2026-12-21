//! `Beardifier` (port de `world/level/levelgen/Beardifier.java`) : contribution
//! des structures au `final_density` (`terrain_adaptation`).
//!
//! Chaque pièce « rigide » (`RIGID`) d'une structure à adaptation de terrain
//! ajoute une bosse/creux gaussien autour de sa boîte, évalué sur la grille de
//! cellules du `NoiseChunk` (`cache_all_in_cell(add(finalDensity, beardifier))`)
//! puis interpolé : c'est ce qui aplanit le sol sous un village / une tour de
//! pillards (`beard_thin`), l'enterre (`bury`) ou le creuse (`beard_box`).
//!
//! Le noyau `BEARD_KERNEL` (24³ floats) et `getBeardContribution` sont portés
//! à l'identique. Les `JigsawJunction` sont produits par le moteur jigsaw
//! (villages, pillager outpost, ancient city, trail ruins, bastion) et
//! collectés par `OverworldGenerator::beardifier_for_chunk`
//! (`Beardifier.forStructuresInChunk` : pièces rigides + jonctions dans la
//! fenêtre `±12` du chunk), puis consommés par le `NoiseChunk` du chunk.

use std::sync::OnceLock;

use super::bounding::BoundingBox;

/// `TerrainAdjustment` (`world/level/levelgen/structure/TerrainAdjustment.java`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainAdjustment {
    None,
    Bury,
    BeardThin,
    BeardBox,
}

impl TerrainAdjustment {
    pub fn parse(name: &str) -> Self {
        match name {
            "bury" => TerrainAdjustment::Bury,
            "beard_thin" => TerrainAdjustment::BeardThin,
            "beard_box" => TerrainAdjustment::BeardBox,
            _ => TerrainAdjustment::None,
        }
    }

    /// `Structure.terrainAdaptation() != NONE` → boîte ajustée de ±12.
    pub fn adjusts_terrain(self) -> bool {
        self != TerrainAdjustment::None
    }
}

/// `Beardifier.Rigid` : boîte d'une pièce rigide.
#[derive(Clone, Debug)]
pub struct Rigid {
    pub box_: BoundingBox,
    pub terrain_adjustment: TerrainAdjustment,
    pub ground_level_delta: i32,
}

/// `JigsawJunction` (positions source + niveau du sol).
#[derive(Clone, Debug)]
pub struct JigsawJunction {
    pub source_x: i32,
    pub source_ground_y: i32,
    pub source_z: i32,
}

/// `Beardifier` : liste de pièces rigides + jonctions.
#[derive(Clone, Debug, Default)]
pub struct Beardifier {
    pub rigid: Vec<Rigid>,
    pub junctions: Vec<JigsawJunction>,
}

/// `Beardifier.BEARD_KERNEL_RADIUS`.
pub const BEARD_KERNEL_RADIUS: i32 = 12;
const BEARD_KERNEL_SIZE: i32 = 24;

fn beard_kernel() -> &'static [f32; 13824] {
    static KERNEL: OnceLock<[f32; 13824]> = OnceLock::new();
    KERNEL.get_or_init(|| {
        let mut kernel = [0.0f32; 13824];
        // `computeBeardContribution(j - 12, k - 12, i - 12)` où le y reçoit
        // `(k - 12) + 0.5` (surcharge `(int, double, int)`).
        for i in 0..24i32 {
            for j in 0..24i32 {
                for k in 0..24i32 {
                    kernel[(i * 24 * 24 + j * 24 + k) as usize] =
                        compute_beard_contribution(j - 12, k as f64 - 12.0 + 0.5, i - 12) as f32;
                }
            }
        }
        kernel
    })
}

impl Beardifier {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.rigid.is_empty() && self.junctions.is_empty()
    }

    /// `Beardifier.compute(FunctionContext)`.
    pub fn compute(&self, x: i32, y: i32, z: i32) -> f64 {
        let mut d0 = 0.0f64;
        for rigid in &self.rigid {
            let bbox = &rigid.box_;
            let l = rigid.ground_level_delta;
            let i1 = 0.max((bbox.min_x - x).max(x - bbox.max_x));
            let j1 = 0.max((bbox.min_z - z).max(z - bbox.max_z));
            let k1 = bbox.min_y + l;
            let l1 = y - k1;
            let i3 = match rigid.terrain_adjustment {
                TerrainAdjustment::None => 0,
                TerrainAdjustment::Bury | TerrainAdjustment::BeardThin => l1,
                TerrainAdjustment::BeardBox => 0.max((k1 - y).max(y - bbox.max_y)),
            };
            d0 += match rigid.terrain_adjustment {
                TerrainAdjustment::None => 0.0,
                TerrainAdjustment::Bury => get_bury_contribution(i1, i3, j1),
                TerrainAdjustment::BeardThin | TerrainAdjustment::BeardBox => {
                    get_beard_contribution(i1, i3, j1, l1) * 0.8
                }
            };
        }
        for junction in &self.junctions {
            let j2 = x - junction.source_x;
            let k2 = y - junction.source_ground_y;
            let l2 = z - junction.source_z;
            d0 += get_beard_contribution(j2, k2, l2, k2) * 0.4;
        }
        d0
    }

    /// `Beardifier.minValue` / `maxValue`.
    pub fn min_value(&self) -> f64 {
        f64::NEG_INFINITY
    }

    pub fn max_value(&self) -> f64 {
        f64::INFINITY
    }
}

/// `Beardifier.getBuryContribution`.
fn get_bury_contribution(x: i32, y: i32, z: i32) -> f64 {
    let d0 = ((x * x) as f64 + (y as f64 / 2.0) * (y as f64 / 2.0) + (z * z) as f64).sqrt();
    clamped_map(d0, 0.0, 6.0, 1.0, 0.0)
}

/// `Beardifier.getBeardContribution`.
fn get_beard_contribution(x: i32, y: i32, z: i32, ground_y: i32) -> f64 {
    let i = x + 12;
    let j = y + 12;
    let k = z + 12;
    if (0..BEARD_KERNEL_SIZE).contains(&i)
        && (0..BEARD_KERNEL_SIZE).contains(&j)
        && (0..BEARD_KERNEL_SIZE).contains(&k)
    {
        let d0 = ground_y as f64 + 0.5;
        let d1 = (x * x) as f64 + d0 * d0 + (z * z) as f64;
        let d2 = -d0 * (1.0 / (d1 / 2.0).sqrt()) / 2.0;
        let kernel = beard_kernel();
        return d2 * kernel[(k * 24 * 24 + i * 24 + j) as usize] as f64;
    }
    0.0
}

/// `Beardifier.computeBeardContribution(int, double, int)`.
fn compute_beard_contribution(x: i32, y: f64, z: i32) -> f64 {
    let d0 = (x * x) as f64 + y * y + (z * z) as f64;
    (-d0 / 16.0).exp()
}

/// `Mth.clampedMap`.
fn clamped_map(v: f64, from: f64, to: f64, from_value: f64, to_value: f64) -> f64 {
    let d0 = (v - from) / (to - from);
    if d0 < 0.0 {
        from_value
    } else if d0 > 1.0 {
        to_value
    } else {
        from_value + d0 * (to_value - from_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une pièce `beard_thin` ajoute une contribution positive au-dessus de son
    /// sol et nulle à 12 blocs de distance (rayon du noyau).
    #[test]
    fn beard_thin_kernel_contributions() {
        let b = Beardifier {
            rigid: vec![Rigid {
                box_: BoundingBox::new(0, 64, 0, 15, 68, 15),
                terrain_adjustment: TerrainAdjustment::BeardThin,
                ground_level_delta: 0,
            }],
            junctions: Vec::new(),
        };
        // `beard_thin` : au-dessus du sol de la pièce (y > minY) la
        // contribution est **négative** (le terrain est dégagé) ; en dessous
        // elle est positive (le sol est comblé).
        let above = b.compute(8, 65, 8);
        assert!(above < 0.0, "contribution négative au-dessus ({above})");
        assert!(
            b.compute(8, 63, 8) > 0.0,
            "contribution positive en dessous"
        );
        // Loin verticalement (y = minY + 12) : noyau nul.
        assert_eq!(b.compute(8, 76, 8), 0.0);
        // Latéralement à 12 blocs du bord : noyau nul.
        assert_eq!(b.compute(28, 65, 8), 0.0);
        // `bury` : positif *sous* la pièce, nul au-dessus.
        let bury = Beardifier {
            rigid: vec![Rigid {
                box_: BoundingBox::new(0, 64, 0, 15, 68, 15),
                terrain_adjustment: TerrainAdjustment::Bury,
                ground_level_delta: 0,
            }],
            junctions: Vec::new(),
        };
        assert!(bury.compute(8, 62, 8) > 0.0);
        assert_eq!(bury.compute(8, 80, 8), 0.0);
        // `beard_box` : signes opposés au-dessus et en dessous de la boîte.
        let boxed = Beardifier {
            rigid: vec![Rigid {
                box_: BoundingBox::new(0, 64, 0, 15, 68, 15),
                terrain_adjustment: TerrainAdjustment::BeardBox,
                ground_level_delta: 0,
            }],
            junctions: Vec::new(),
        };
        assert!(boxed.compute(8, 70, 8) < 0.0);
        assert!(boxed.compute(8, 62, 8) > 0.0);
    }

    /// Noyau : maximum au centre de la face supérieure (valeur connue ≈ 1/e).
    #[test]
    fn kernel_center_value() {
        let kernel = beard_kernel();
        // f(0, 0.5, 0) = exp(-0.25/16) ≈ 0.9845.
        let center = kernel[(12 * 24 * 24 + 12 * 24 + 12) as usize];
        assert!((center - 0.984_496_3f32).abs() < 1e-5, "centre = {center}");
    }

    /// **Jonctions jigsaw** (`Beardifier.forStructuresInChunk`) : une jonction
    /// `±` autour de `source_ground_y` creuse au-dessus et comble en dessous,
    /// pondérée par `0.4`, et s'annule hors du noyau (±12 blocs).
    #[test]
    fn junction_contributions() {
        let junction = JigsawJunction {
            source_x: 8,
            source_ground_y: 64,
            source_z: 8,
        };
        let b = Beardifier {
            rigid: Vec::new(),
            junctions: vec![junction.clone()],
        };
        // Au niveau de la source : creux (contribution négative).
        let at = b.compute(8, 64, 8);
        assert!(at < 0.0, "jonction négative à la source ({at})");
        // Au-dessus : toujours un creux ; en dessous : comblement.
        assert!(b.compute(8, 68, 8) < 0.0);
        assert!(b.compute(8, 60, 8) > 0.0);
        // Le facteur est 0.4 : la valeur est exactement `0.4 * getBeard`.
        let raw = get_beard_contribution(0, 0, 0, 0) * 0.4;
        assert!((at - raw).abs() < 1e-12, "poids 0.4 ({at} vs {raw})");
        // Hors du noyau (|dx| > 12 ou |dy| > 12) : contribution nulle.
        assert_eq!(b.compute(20, 64, 8), 0.0);
        assert_eq!(b.compute(8, 64, 20), 0.0);
        assert_eq!(b.compute(8, 77, 8), 0.0);
        // Une liste vide ne contribue pas.
        assert_eq!(Beardifier::empty().compute(8, 64, 8), 0.0);
    }
}
