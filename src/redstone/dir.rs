// redstone/dir.rs - Directions du monde (repère Vanilla).
//
// Convention d'axes Vanilla : north = -Z, south = +Z, west = -X, east = +X,
// up = +Y, down = -Y.
//
// Convention de puissance (identique à `Direction` dans `getSignal`) :
// les fonctions de `power.rs` reçoivent `dir = du récepteur vers l'émetteur`.
// Autrement dit, l'émetteur à `pos` émet vers `pos + dir.getOpposite()`.
use super::Pos;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Dir {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl Dir {
    /// Les 6 directions, dans l'ordre Vanilla (`Direction.values()`).
    pub const ALL: [Dir; 6] = [
        Dir::Down,
        Dir::Up,
        Dir::North,
        Dir::South,
        Dir::West,
        Dir::East,
    ];
    /// Directions horizontales (`Direction.Type.HORIZONTAL`).
    pub const HORIZONTAL: [Dir; 4] = [Dir::North, Dir::South, Dir::West, Dir::East];
    /// Directions verticales (`Direction.Type.VERTICAL`).
    pub const VERTICAL: [Dir; 2] = [Dir::Down, Dir::Up];

    /// Vecteur de déplacement (`Direction.getNormal`).
    pub fn offset(self) -> Pos {
        match self {
            Dir::Down => (0, -1, 0),
            Dir::Up => (0, 1, 0),
            Dir::North => (0, 0, -1),
            Dir::South => (0, 0, 1),
            Dir::West => (-1, 0, 0),
            Dir::East => (1, 0, 0),
        }
    }

    /// `Direction.getOpposite`.
    pub fn opposite(self) -> Dir {
        match self {
            Dir::Down => Dir::Up,
            Dir::Up => Dir::Down,
            Dir::North => Dir::South,
            Dir::South => Dir::North,
            Dir::West => Dir::East,
            Dir::East => Dir::West,
        }
    }

    /// Nom de propriété (`facing`, connexions de poudre…).
    pub fn name(self) -> &'static str {
        match self {
            Dir::Down => "down",
            Dir::Up => "up",
            Dir::North => "north",
            Dir::South => "south",
            Dir::West => "west",
            Dir::East => "east",
        }
    }

    /// Inverse de [`Dir::name`].
    pub fn from_name(name: &str) -> Option<Dir> {
        Dir::ALL.iter().copied().find(|d| d.name() == name)
    }

    /// `Direction.rotateYClockwise` : nord → est → sud → ouest (les verticales
    /// sont inchangées).
    pub fn rotate_cw(self) -> Dir {
        match self {
            Dir::North => Dir::East,
            Dir::East => Dir::South,
            Dir::South => Dir::West,
            Dir::West => Dir::North,
            other => other,
        }
    }

    /// `Direction.rotateYCounterclockwise` : nord → ouest.
    pub fn rotate_ccw(self) -> Dir {
        match self {
            Dir::North => Dir::West,
            Dir::West => Dir::South,
            Dir::South => Dir::East,
            Dir::East => Dir::North,
            other => other,
        }
    }

    /// Vrai pour les directions horizontales.
    pub fn is_horizontal(self) -> bool {
        matches!(self, Dir::North | Dir::South | Dir::West | Dir::East)
    }
}

/// `pos + dir`.
pub fn offset(pos: Pos, dir: Dir) -> Pos {
    let (dx, dy, dz) = dir.offset();
    (pos.0 + dx, pos.1 + dy, pos.2 + dz)
}

/// Direction telle que `from + dir == to`, si `to` est un voisin direct.
pub fn dir_to(from: Pos, to: Pos) -> Option<Dir> {
    let d = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    Dir::ALL.iter().copied().find(|dir| dir.offset() == d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_vanilla() {
        assert_eq!(offset((1, 2, 3), Dir::North), (1, 2, 2));
        assert_eq!(offset((1, 2, 3), Dir::South), (1, 2, 4));
        assert_eq!(offset((1, 2, 3), Dir::West), (0, 2, 3));
        assert_eq!(offset((1, 2, 3), Dir::East), (2, 2, 3));
        assert_eq!(offset((1, 2, 3), Dir::Up), (1, 3, 3));
        assert_eq!(offset((1, 2, 3), Dir::Down), (1, 1, 3));

        for d in Dir::ALL {
            assert_eq!(d.opposite().opposite(), d);
            assert_eq!(dir_to((0, 0, 0), d.offset()), Some(d));
        }
        assert_eq!(Dir::North.rotate_cw(), Dir::East);
        assert_eq!(Dir::East.rotate_cw(), Dir::South);
        assert_eq!(Dir::Up.rotate_cw(), Dir::Up);
        assert_eq!(Dir::North.rotate_ccw(), Dir::West);
        assert_eq!(Dir::from_name("south"), Some(Dir::South));
        assert_eq!(Dir::from_name("up"), Some(Dir::Up));
        assert_eq!(Dir::from_name("centre"), None);
    }
}
