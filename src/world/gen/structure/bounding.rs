//! `BoundingBox` (port de `world/level/levelgen/structure/BoundingBox.java`).
//!
//! Boîte **inclusive** sur les trois axes ; `encapsulate`/`move` sont les
//! mutateurs utilisés par les pièces (`StructurePiece.boundingBox` est mutable
//! pendant la génération).

/// Boîte englobante inclusive (min ≤ max sur chaque axe).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundingBox {
    pub min_x: i32,
    pub min_y: i32,
    pub min_z: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_z: i32,
}

impl BoundingBox {
    pub fn new(min_x: i32, min_y: i32, min_z: i32, max_x: i32, max_y: i32, max_z: i32) -> Self {
        if max_x < min_x || max_y < min_y || max_z < min_z {
            // `BoundingBox` Java corrige les bornes inversées (jamais de panic).
            return Self {
                min_x: min_x.min(max_x),
                min_y: min_y.min(max_y),
                min_z: min_z.min(max_z),
                max_x: min_x.max(max_x),
                max_y: min_y.max(max_y),
                max_z: min_z.max(max_z),
            };
        }
        Self {
            min_x,
            min_y,
            min_z,
            max_x,
            max_y,
            max_z,
        }
    }

    /// `BoundingBox(BlockPos)` (boîte d'un seul bloc).
    pub fn of_block(x: i32, y: i32, z: i32) -> Self {
        Self::new(x, y, z, x, y, z)
    }

    /// `BoundingBox.fromCorners`.
    pub fn from_corners(a: (i32, i32, i32), b: (i32, i32, i32)) -> Self {
        Self::new(
            a.0.min(b.0),
            a.1.min(b.1),
            a.2.min(b.2),
            a.0.max(b.0),
            a.1.max(b.1),
            a.2.max(b.2),
        )
    }

    /// `BoundingBox.orientBox` (boîte locale → boîte monde selon l'orientation).
    pub fn orient_box(
        x: i32,
        y: i32,
        z: i32,
        offset_x: i32,
        offset_y: i32,
        offset_z: i32,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        dir: super::super::block_predicate::Dir,
    ) -> Self {
        use super::super::block_predicate::Dir;
        match dir {
            Dir::North => Self::new(
                x + offset_x,
                y + offset_y,
                z - size_z + 1 + offset_z,
                x + size_x - 1 + offset_x,
                y + size_y - 1 + offset_y,
                z + offset_z,
            ),
            Dir::West => Self::new(
                x - size_z + 1 + offset_z,
                y + offset_y,
                z + offset_x,
                x + offset_z,
                y + size_y - 1 + offset_y,
                z + size_x - 1 + offset_x,
            ),
            Dir::East => Self::new(
                x + offset_z,
                y + offset_y,
                z + offset_x,
                x + size_z - 1 + offset_z,
                y + size_y - 1 + offset_y,
                z + size_x - 1 + offset_x,
            ),
            // SOUTH et repli vertical (jamais utilisé par les pièces portées).
            _ => Self::new(
                x + offset_x,
                y + offset_y,
                z + offset_z,
                x + size_x - 1 + offset_x,
                y + size_y - 1 + offset_y,
                z + size_z - 1 + offset_z,
            ),
        }
    }

    /// `BoundingBox.intersects` (3D).
    pub fn intersects(&self, other: &BoundingBox) -> bool {
        self.max_x >= other.min_x
            && self.min_x <= other.max_x
            && self.max_z >= other.min_z
            && self.min_z <= other.max_z
            && self.max_y >= other.min_y
            && self.min_y <= other.max_y
    }

    /// `BoundingBox.intersects(x1, z1, x2, z2)` (2D, utilisé par les
    /// « structure references » et `StructurePiece.isCloseToChunk`).
    pub fn intersects_xz(&self, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> bool {
        self.max_x >= min_x && self.min_x <= max_x && self.max_z >= min_z && self.min_z <= max_z
    }

    /// `BoundingBox.isInside(Vec3i)`.
    pub fn is_inside(&self, x: i32, y: i32, z: i32) -> bool {
        x >= self.min_x
            && x <= self.max_x
            && z >= self.min_z
            && z <= self.max_z
            && y >= self.min_y
            && y <= self.max_y
    }

    /// `BoundingBox.encapsulate` (mutation : la pièce agrandit la zone
    /// inscriptible passée par `placeInChunk`, cf. `RuinedPortalPiece`).
    pub fn encapsulate(&mut self, other: &BoundingBox) {
        self.min_x = self.min_x.min(other.min_x);
        self.min_y = self.min_y.min(other.min_y);
        self.min_z = self.min_z.min(other.min_z);
        self.max_x = self.max_x.max(other.max_x);
        self.max_y = self.max_y.max(other.max_y);
        self.max_z = self.max_z.max(other.max_z);
    }

    /// `BoundingBox.move`.
    pub fn moved(mut self, dx: i32, dy: i32, dz: i32) -> Self {
        self.min_x += dx;
        self.min_y += dy;
        self.min_z += dz;
        self.max_x += dx;
        self.max_y += dy;
        self.max_z += dz;
        self
    }

    /// `BoundingBox.inflatedBy`.
    pub fn inflated_by(&self, amount: i32) -> Self {
        Self::new(
            self.min_x - amount,
            self.min_y - amount,
            self.min_z - amount,
            self.max_x + amount,
            self.max_y + amount,
            self.max_z + amount,
        )
    }

    /// `BoundingBox.getCenter` (entier, division par 2 arrondie vers le bas).
    pub fn center(&self) -> (i32, i32, i32) {
        (
            self.min_x + (self.max_x - self.min_x + 1) / 2,
            self.min_y + (self.max_y - self.min_y + 1) / 2,
            self.min_z + (self.max_z - self.min_z + 1) / 2,
        )
    }

    pub fn x_span(&self) -> i32 {
        self.max_x - self.min_x + 1
    }

    pub fn y_span(&self) -> i32 {
        self.max_y - self.min_y + 1
    }

    pub fn z_span(&self) -> i32 {
        self.max_z - self.min_z + 1
    }

    /// `StructurePiece.createBoundingBox` : plus petite boîte contenant toutes
    /// les pièces (`None` si la liste est vide).
    pub fn encapsulating(boxes: &[BoundingBox]) -> Option<BoundingBox> {
        let mut iter = boxes.iter();
        let first = *iter.next()?;
        let mut out = first;
        for b in iter {
            out.encapsulate(b);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersect_and_inside() {
        let a = BoundingBox::new(0, 60, 0, 15, 80, 15);
        let b = BoundingBox::new(16, 60, 0, 31, 80, 15);
        assert!(!a.intersects(&b));
        assert!(a.intersects(&BoundingBox::new(15, 60, 15, 30, 80, 30)));
        // 2D : la référence d'un start ignore y.
        assert!(a.intersects_xz(16, 0, 31, 15) == false);
        assert!(a.intersects_xz(15, 15, 30, 30));
        assert!(a.is_inside(0, 60, 0));
        assert!(!a.is_inside(0, 59, 0));
    }

    #[test]
    fn inverted_bounds_are_normalized() {
        let b = BoundingBox::new(10, 10, 10, 0, 0, 0);
        assert_eq!(b, BoundingBox::new(0, 0, 0, 10, 10, 10));
    }

    #[test]
    fn center_matches_java_floor_division() {
        // 21×15×21 en (0, 64, 0) : centre Java = (10, 71, 10).
        let b = BoundingBox::new(0, 64, 0, 20, 78, 20);
        assert_eq!(b.center(), (10, 71, 10));
        // Span pair : min + span/2.
        let b = BoundingBox::new(0, 0, 0, 15, 0, 15);
        assert_eq!(b.center(), (8, 0, 8));
    }
}
