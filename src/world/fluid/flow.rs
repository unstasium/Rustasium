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

/// Infos pré-résolues d'un état pour le chemin chaud de `get_flow` : hauteur
/// propre (waterlogging compris), boîtes de collision, fluide (0 aucun, 1 eau,
/// 2 lave), glace et drapeau `FALLING`. Sans cette table, chaque appel de
/// `get_flow` refaisait `OnceLock` fluides + table de collision + `block_name`
/// (`is_ice`) pour le bloc et chacun de ses voisins.
#[derive(Clone, Copy)]
struct FlowStateInfo {
    height: f32,
    boxes: &'static [[f32; 6]],
    fluid: u8,
    falling: bool,
    ice: bool,
    blocks_motion: bool,
}

static FLOW_STATE_TABLE: std::sync::OnceLock<Vec<FlowStateInfo>> =
    std::sync::OnceLock::new();

#[inline]
fn is_ice_direct(state: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "ice" | "packed_ice" | "blue_ice" | "frosted_ice"
    )
}

fn flow_state_info_direct(state: u16) -> FlowStateInfo {
    let fluid = match fluid_of_state_or_waterlogged(state) {
        Some(FluidKind::Water) => 1,
        Some(FluidKind::Lava) => 2,
        None => 0,
    };
    let boxes = block_collision_boxes_for_state(state);
    FlowStateInfo {
        height: fluid_own_height_or_waterlogged(state),
        boxes,
        fluid,
        falling: state_is_falling(state),
        ice: is_ice_direct(state),
        blocks_motion: !boxes.is_empty(),
    }
}

#[inline]
fn flow_state_info(state: u16) -> FlowStateInfo {
    if let Some(table) = FLOW_STATE_TABLE.get() {
        if let Some(&info) = table.get(state as usize) {
            return info;
        }
    }
    let count = crate::world::block::state_count();
    if count > 0 && crate::world::block::is_installed() {
        let table = FLOW_STATE_TABLE.get_or_init(|| {
            (0..count)
                .map(|s| flow_state_info_direct(s as u16))
                .collect()
        });
        if let Some(&info) = table.get(state as usize) {
            return info;
        }
    }
    flow_state_info_direct(state)
}

#[inline]
fn fluid_code(kind: FluidKind) -> u8 {
    match kind {
        FluidKind::Water => 1,
        FluidKind::Lava => 2,
    }
}

#[inline]
fn is_solid_face_info(info: FlowStateInfo, dir: (i32, i32, i32), kind_code: u8) -> bool {
    if info.fluid == kind_code {
        return false;
    }
    if dir == (0, 1, 0) {
        return true;
    }
    if info.ice {
        return false;
    }
    collision_covers_face(info.boxes, dir)
}

/// `FlowingFluid.isSolidFace` (lignes 101-111) : une face bloquante pour le
/// fluide en chute.
///
/// `UP` est toujours solide (sauf même fluide) ; sinon la face de collision doit
/// couvrir la direction (approximation de `isFaceSturdy` par la forme de
/// collision, cohérente avec `sim::can_pass_through_wall`). Les infos d'état
/// sont pré-résolues par la table dense `FlowStateInfo` (`is_solid_face_info`).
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
    let kind_code = fluid_code(kind);
    let own_height = flow_state_info(state).height;
    // `Direction.Plane.HORIZONTAL` : north (0,-1), east (1,0), south (0,1),
    // west (-1,0) — l'ordre n'influe pas sur la somme.
    const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

    let mut d0 = 0.0f64;
    let mut d1 = 0.0f64;

    for (dx, dz) in HORIZONTAL {
        let neighbor = (pos.0 + dx, pos.1, pos.2 + dz);
        let neighbor_state = state_at(neighbor.0, neighbor.1, neighbor.2);
        let neighbor_info = flow_state_info(neighbor_state);
        // `affectsFlow` : vide ou même fluide.
        let affects = neighbor_info.fluid == 0 || neighbor_info.fluid == kind_code;
        if !affects {
            continue;
        }

        let mut f = if neighbor_info.fluid == kind_code {
            neighbor_info.height
        } else {
            0.0
        };
        let mut f1 = 0.0f32;

        if f == 0.0 {
            // Voisin vide : le fluide peut venir de la cellule du dessous.
            if !neighbor_info.blocks_motion {
                let below = (neighbor.0, neighbor.1 - 1, neighbor.2);
                let below_state = state_at(below.0, below.1, below.2);
                let below_info = flow_state_info(below_state);
                if below_info.fluid == 0 || below_info.fluid == kind_code {
                    f = if below_info.fluid == kind_code {
                        below_info.height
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
    if flow_state_info(state).falling {
        for (dx, dz) in HORIZONTAL {
            let neighbor = (pos.0 + dx, pos.1, pos.2 + dz);
            let above = (neighbor.0, neighbor.1 + 1, neighbor.2);
            let neighbor_info = flow_state_info(state_at(neighbor.0, neighbor.1, neighbor.2));
            let above_info = flow_state_info(state_at(above.0, above.1, above.2));
            if is_solid_face_info(neighbor_info, (dx, 0, dz), kind_code)
                || is_solid_face_info(above_info, (dx, 0, dz), kind_code)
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
    /// Table dense `flow_state_info` : égalité stricte avec le calcul direct
    /// (fluide, hauteur propre, collision, glace, falling) sur **tous** les
    /// états du registre.
    #[test]
    fn table_dense_flux_egale_au_calcul_direct() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 0);
        for s in 0..count {
            let state = s as u16;
            let fast = flow_state_info(state);
            let slow = flow_state_info_direct(state);
            assert_eq!(fast.fluid, slow.fluid, "fluide état {state}");
            assert!((fast.height - slow.height).abs() < 1e-7, "hauteur état {state}");
            assert_eq!(fast.falling, slow.falling, "falling état {state}");
            assert_eq!(fast.ice, slow.ice, "glace état {state}");
            assert_eq!(fast.blocks_motion, slow.blocks_motion, "collision état {state}");
            assert_eq!(fast.boxes, slow.boxes, "boîtes état {state}");
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût de `get_flow` sur un motif
    /// d'eau réaliste (source + pente + voisin vide + fluide en chute), 200 000
    /// appels, meilleur de 5 passes. Compare le chemin direct (property +
    /// collision) à la table dense `état → infos de flux`.
    #[test]
    #[ignore]
    fn bench_get_flow() {
        data();
        let source = fluid_source_state(FluidKind::Water);
        let slope = fluid_state(FluidKind::Water, 1);
        let slope2 = fluid_state(FluidKind::Water, 2);
        let falling = fluid_falling_state(FluidKind::Water);
        let stone = default_state(BLOCK_STONE);
        // Petite grille 5×3×5 indexée sans hachage : voisins réalistes.
        let mut grid = [BLOCK_AIR; 75];
        let idx = |x: i32, y: i32, z: i32| -> usize {
            ((x + 2) as usize) + 5 * ((z + 2) as usize) + 25 * ((y + 1) as usize)
        };
        for x in -2..=2 {
            for z in -2..=2 {
                grid[idx(x, 0, z)] = stone;
            }
        }
        grid[idx(0, 1, 0)] = source;
        grid[idx(1, 1, 0)] = slope;
        grid[idx(2, 1, 0)] = slope2;
        grid[idx(0, 1, 1)] = falling;
        grid[idx(-1, 1, 0)] = source;
        grid[idx(0, 1, -1)] = slope;
        let run = |iterations: usize| -> f64 {
            let mut acc = 0.0f64;
            for i in 0..iterations {
                let pos = ((i % 3) as i32 - 1, 1, ((i / 3) % 3) as i32 - 1);
                let st = grid[idx(pos.0, pos.1, pos.2)];
                let f = get_flow(
                    |x, y, z| {
                        let ix = x + 2;
                        let iy = y + 1;
                        let iz = z + 2;
                        if (0..5).contains(&ix) && (0..3).contains(&iy) && (0..5).contains(&iz) {
                            grid[ix as usize + 5 * iz as usize + 25 * iy as usize]
                        } else {
                            BLOCK_AIR
                        }
                    },
                    pos,
                    FluidKind::Water,
                    st,
                );
                acc += f[0] + f[1] + f[2];
            }
            std::hint::black_box(acc);
            0.0
        };
        let iterations = 200_000;
        run(2000);
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            run(iterations);
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("get_flow 200000 appels : {:.2} ms", best);
        assert!(best > 0.0);
    }

}
