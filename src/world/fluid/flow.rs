// world/fluid/flow.rs — `FlowingFluid.getFlow` (Vanilla 1.20.1).
//
// Port fidèle de `net.minecraft.world.level.material.FlowingFluid#getFlow`
// (lignes 50-95) : vecteur d'écoulement horizontal **normalisé**, dérivé des
// hauteurs propres des voisins horizontaux (et, pour un voisin vide, du fluide
// de la cellule du dessous). Utilisé par :
//   - la **poussée des entités**
//     (`Entity.updateFluidHeightAndDoFluidPushing`, force 0.014 eau /
//     0.0023333 lave / 0.007 lave ultra-chaude) ;
//   - les **UV animées** de la surface (`LiquidBlockRenderer.tesselate`) :
//     l'angle des UV vaut `atan2(flow.z, flow.x) - π/2`.
//
// Le calcul est paramétré par un accès d'état (`Fn(i32, i32, i32) -> u16`) afin
// d'être partagé par le monde (`World`) et le mesher (`MeshCtx`, bordures de
// chunks comprises). Aucune valeur n'est inventée : les constantes et l'ordre
// des opérations reproduisent le Java.

use crate::physics::collision::block_collision_boxes_for_state;
use crate::world::block::block_of_state;

use super::sim::collision_covers_face;
use super::{
    fluid_of_state_or_waterlogged, fluid_own_height_or_waterlogged, state_is_falling, FluidKind,
};

/// Maximum d'une hauteur de fluide (`FlowingFluid.getOwnHeight` / 8/9 pour une
/// source) : constante du terme `f - 0.8888889` du voisin vide.
const MAX_FLUID_HEIGHT: f32 = 8.0 / 9.0;

/// `Vec3.normalize` : un vecteur de longueur < 1e-4 devient le vecteur nul.
#[inline]
pub fn normalize(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1.0e-4 {
        [0.0, 0.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

/// Vrai si le bloc de `state` bloque le mouvement (`BlockState.blocksMotion`,
/// i.e. forme de collision non vide).
#[inline]
fn blocks_motion(state: u16) -> bool {
    !block_collision_boxes_for_state(state).is_empty()
}

/// `Block instanceof IceBlock` : les glaces ne sont pas des faces solides pour
/// `isSolidFace` (l'eau glisse dessus).
#[inline]
fn is_ice(state: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "ice" | "packed_ice" | "blue_ice" | "frosted_ice"
    )
}

/// `FlowingFluid.isSolidFace` (lignes 101-111) : une face bloquante pour le
/// fluide en chute.
///
/// `UP` est toujours solide (sauf même fluide) ; sinon la face de collision doit
/// couvrir la direction (approximation de `isFaceSturdy` par la forme de
/// collision, cohérente avec `sim::can_pass_through_wall`).
fn is_solid_face<F>(state_at: &F, pos: (i32, i32, i32), dir: (i32, i32, i32), kind: FluidKind) -> bool
where
    F: Fn(i32, i32, i32) -> u16,
{
    let state = state_at(pos.0, pos.1, pos.2);
    if fluid_of_state_or_waterlogged(state) == Some(kind) {
        return false;
    }
    if dir == (0, 1, 0) {
        return true;
    }
    if is_ice(state) {
        return false;
    }
    collision_covers_face(&block_collision_boxes_for_state(state), dir)
}

/// Hauteur **visible** d'un fluide à `pos` (`FlowingFluid.getHeight`) : 1.0 si
/// le même fluide est au-dessus, sinon sa hauteur propre.
pub fn fluid_height<F>(
    state_at: &F,
    pos: (i32, i32, i32),
    kind: FluidKind,
) -> f32
where
    F: Fn(i32, i32, i32) -> u16,
{
    let state = state_at(pos.0, pos.1, pos.2);
    if fluid_of_state_or_waterlogged(state) != Some(kind) {
        return 0.0;
    }
    let above = state_at(pos.0, pos.1 + 1, pos.2);
    if fluid_of_state_or_waterlogged(above) == Some(kind) {
        1.0
    } else {
        fluid_own_height_or_waterlogged(state)
    }
}

/// `FlowingFluid.getFlow(BlockGetter, BlockPos, FluidState)` (lignes 50-95).
///
/// `state_at` lit l'état d'un bloc ; `pos` est la cellule du fluide et `state`
/// son état (porteur du `FALLING`). Renvoie le vecteur `(x, y, z)` normalisé
/// (`[0, 0, 0]` si immobile, `[0, -1, 0]` pour une chute contre une paroi).
pub fn get_flow<F>(
    state_at: F,
    pos: (i32, i32, i32),
    kind: FluidKind,
    state: u16,
) -> [f64; 3]
where
    F: Fn(i32, i32, i32) -> u16,
{
    let own_height = fluid_own_height_or_waterlogged(state);
    // `Direction.Plane.HORIZONTAL` : north (0,-1), east (1,0), south (0,1),
    // west (-1,0) — l'ordre n'influe pas sur la somme.
    const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

    let mut d0 = 0.0f64;
    let mut d1 = 0.0f64;

    for (dx, dz) in HORIZONTAL {
        let neighbor = (pos.0 + dx, pos.1, pos.2 + dz);
        let neighbor_state = state_at(neighbor.0, neighbor.1, neighbor.2);
        let neighbor_fluid = fluid_of_state_or_waterlogged(neighbor_state);
        // `affectsFlow` : vide ou même fluide.
        let affects = neighbor_fluid.is_none() || neighbor_fluid == Some(kind);
        if !affects {
            continue;
        }

        let mut f = if neighbor_fluid == Some(kind) {
            fluid_own_height_or_waterlogged(neighbor_state)
        } else {
            0.0
        };
        let mut f1 = 0.0f32;

        if f == 0.0 {
            // Voisin vide : le fluide peut venir de la cellule du dessous.
            if !blocks_motion(neighbor_state) {
                let below = (neighbor.0, neighbor.1 - 1, neighbor.2);
                let below_state = state_at(below.0, below.1, below.2);
                let below_fluid = fluid_of_state_or_waterlogged(below_state);
                if below_fluid.is_none() || below_fluid == Some(kind) {
                    f = if below_fluid == Some(kind) {
                        fluid_own_height_or_waterlogged(below_state)
                    } else {
                        0.0
                    };
                    if f > 0.0 {
                        f1 = own_height - (f - MAX_FLUID_HEIGHT);
                    }
                }
            }
        } else if f > 0.0 {
            f1 = own_height - f;
        }

        if f1 != 0.0 {
            d0 += dx as f64 * f1 as f64;
            d1 += dz as f64 * f1 as f64;
        }
    }

    let mut flow = [d0, 0.0, d1];

    // `FluidState.getValue(FALLING)` : une chute contre une face solide ajoute
    // -6 en Y avant la normalisation finale.
    if state_is_falling(state) {
        for (dx, dz) in HORIZONTAL {
            let neighbor = (pos.0 + dx, pos.1, pos.2 + dz);
            let above = (neighbor.0, neighbor.1 + 1, neighbor.2);
            if is_solid_face(&state_at, neighbor, (dx, 0, dz), kind)
                || is_solid_face(&state_at, above, (dx, 0, dz), kind)
            {
                let horiz = normalize(flow);
                flow = [horiz[0], horiz[1] - 6.0, horiz[2]];
                break;
            }
        }
    }

    normalize(flow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_STONE};
    use crate::world::fluid::{
        fluid_falling_state, fluid_source_state, fluid_state, SOURCE_HEIGHT,
    };
    use std::collections::HashMap;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Grille creuse indexée par position : `get_flow` n'a besoin que d'un
    /// accès d'état (pas de worldgen).
    #[derive(Default)]
    struct Grid(HashMap<(i32, i32, i32), u16>);

    impl Grid {
        fn set(&mut self, pos: (i32, i32, i32), state: u16) {
            self.0.insert(pos, state);
        }
        fn state_at(&self, x: i32, y: i32, z: i32) -> u16 {
            self.0.get(&(x, y, z)).copied().unwrap_or(BLOCK_AIR)
        }
    }

    fn nearly(a: [f64; 3], b: [f64; 3]) {
        for i in 0..3 {
            assert!(
                (a[i] - b[i]).abs() < 1e-6,
                "composante {i} : {} vs {}",
                a[i],
                b[i]
            );
        }
    }

    /// Eau plate (source + voisins de même niveau) : aucun écoulement.
    #[test]
    fn eau_plate_flow_nul() {
        data();
        let mut grid = Grid::default();
        let source = fluid_source_state(FluidKind::Water);
        for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            grid.set((dx, 300, dz), source);
        }
        let flow = get_flow(|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water, source);
        nearly(flow, [0.0, 0.0, 0.0]);
    }

    /// Pente vers l'est (voisin `level=1` plus bas) : vecteur +X normalisé.
    #[test]
    fn pente_vers_est() {
        data();
        let mut grid = Grid::default();
        let source = fluid_source_state(FluidKind::Water);
        grid.set((0, 300, 0), source);
        grid.set((1, 300, 0), fluid_state(FluidKind::Water, 1));
        let flow = get_flow(|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water, source);
        nearly(flow, [1.0, 0.0, 0.0]);
    }

    /// Pente vers le nord (voisin `z-1` plus bas) : vecteur -Z normalisé.
    #[test]
    fn pente_vers_nord() {
        data();
        let mut grid = Grid::default();
        let source = fluid_source_state(FluidKind::Water);
        grid.set((0, 300, 0), source);
        grid.set((0, 300, -1), fluid_state(FluidKind::Water, 1));
        let flow = get_flow(|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water, source);
        nearly(flow, [0.0, 0.0, -1.0]);
    }

    /// Deux pentes opposées égales s'annulent (moyenne vectorielle).
    #[test]
    fn pentes_opposees_s_annulent() {
        data();
        let mut grid = Grid::default();
        let source = fluid_source_state(FluidKind::Water);
        grid.set((0, 300, 0), source);
        grid.set((1, 300, 0), fluid_state(FluidKind::Water, 1));
        grid.set((-1, 300, 0), fluid_state(FluidKind::Water, 1));
        let flow = get_flow(|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water, source);
        nearly(flow, [0.0, 0.0, 0.0]);
    }

    /// Voisin vide dont le dessous porte du fluide : le terme
    /// `own - (f - 0.8888889)` entre dans le calcul (Vanilla lignes 61-70).
    #[test]
    fn voisin_vide_fluide_dessous() {
        data();
        let mut grid = Grid::default();
        let source = fluid_source_state(FluidKind::Water);
        grid.set((0, 300, 0), source);
        // Est vide au niveau 300, mais de l'eau au niveau 299 juste en dessous.
        grid.set((1, 299, 0), fluid_state(FluidKind::Water, 2));
        let flow = get_flow(|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water, source);
        // own = 8/9 ; f = 6/9 ; f1 = 8/9 - (6/9 - 8/9) = 10/9 > 0 → +X.
        nearly(flow, [1.0, 0.0, 0.0]);
        assert!((SOURCE_HEIGHT - 8.0 / 9.0).abs() < 1e-9);
    }

    /// Fluide en **chute** contre une paroi solide : `(0, -1, 0)`.
    #[test]
    fn chute_contre_paroi() {
        data();
        let mut grid = Grid::default();
        let falling = fluid_falling_state(FluidKind::Water);
        grid.set((0, 300, 0), falling);
        grid.set((1, 300, 0), default_state(BLOCK_STONE));
        let flow = get_flow(|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water, falling);
        nearly(flow, [0.0, -1.0, 0.0]);
    }

    /// `getHeight` : 1.0 si le même fluide est au-dessus, sinon 8/9.
    #[test]
    fn hauteur_visible_et_propre() {
        data();
        let mut grid = Grid::default();
        let source = fluid_source_state(FluidKind::Water);
        grid.set((0, 300, 0), source);
        let h = fluid_height(&|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water);
        assert!((h - 8.0 / 9.0).abs() < 1e-6);
        grid.set((0, 301, 0), source);
        let h = fluid_height(&|x, y, z| grid.state_at(x, y, z), (0, 300, 0), FluidKind::Water);
        assert_eq!(h, 1.0);
    }
}
