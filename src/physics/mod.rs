// physics/mod.rs - Façade de la physique : constantes, joueur/caméra et collisions
pub mod collision;
pub mod fluid;
pub mod player;

pub use collision::*;
pub use fluid::*;
pub use player::*;

/// Dimensions du joueur (AABB) en blocs — valeurs Vanilla
pub const PLAYER_WIDTH: f32 = 0.6; // demi-largeur 0.3
pub const PLAYER_HEIGHT: f32 = 1.8;
/// `Player.POSES` : `CROUCHING` 1.5, `SWIMMING/FALL_FLYING` 0.6.
pub const PLAYER_HEIGHT_CROUCHING: f32 = 1.5;
pub const PLAYER_HEIGHT_SWIMMING: f32 = 0.6;
pub const PLAYER_EYE_HEIGHT: f32 = 1.62;
/// `Player.getStandingEyeHeight(Pose.CROUCHING)`.
pub const PLAYER_EYE_HEIGHT_CROUCHING: f32 = 1.27;
/// `Player.getStandingEyeHeight(Pose.SWIMMING/FALL_FLYING)`.
pub const PLAYER_EYE_HEIGHT_SWIMMING: f32 = 0.4;

/// Tampon par thread réutilisé pour les grilles d'états de collision/fluides
/// (`World::fill_states_box`). Évite de zéro-initialiser 2–4 Kio sur la pile à
/// chaque balayage ; `World::fill_states_box` réécrit entièrement les
/// `cells` premières entrées. Repli sur un `Vec` si le tampon est déjà
/// emprunté (réentrance).
pub(crate) fn with_state_scratch<R>(
    cells: usize,
    f: impl FnOnce(&mut [u16]) -> R,
) -> R {
    use std::cell::RefCell;
    thread_local! {
        static STATE_SCRATCH: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
    }
    STATE_SCRATCH.with(|cell| match cell.try_borrow_mut() {
        Ok(mut buf) => {
            if buf.len() < cells {
                buf.resize(cells, 0);
            }
            f(&mut buf[..cells])
        }
        Err(_) => {
            let mut buf = vec![0u16; cells];
            f(&mut buf)
        }
    })
}

/// Epsilon anti-arrondi flottant pour les contacts de surface
pub const EPSILON: f32 = 0.0001;
/// Hauteur de marche franchissable sans sauter (dalles, escaliers)
pub const STEP_HEIGHT: f32 = 0.6;

/// Seuil Vanilla `LivingEntity.MIN_MOVEMENT_DISTANCE` : toute composante de
/// vitesse inférieure à 0.003 est annulée en fin de tick (évite la dérive).
pub const MIN_MOVEMENT_DISTANCE: f32 = 0.003;

/// Vitesses de mouvement en **blocs par tick** (1 tick = 1/20 s), valeurs Vanilla :
///   marche 4.317 m/s, sprint 5.612 m/s, sneak 1.295 m/s
pub const WALK_SPEED: f32 = 4.317 / 20.0; // 0.21585
pub const SPRINT_SPEED: f32 = 5.612 / 20.0; // 0.2806
pub const SNEAK_SPEED: f32 = 1.295 / 20.0; // 0.06475

/// Physique verticale **par tick** (valeurs Vanilla exactes) :
///   saut 0.42 bloc/tick, gravité 0.08 bloc/tick², drag vertical 0.98,
///   vitesse terminale 3.92 bloc/tick
pub const JUMP_VELOCITY: f32 = 0.42;
pub const GRAVITY: f32 = 0.08;
pub const VERTICAL_DRAG: f32 = 0.98;
pub const TERMINAL_VELOCITY: f32 = -3.92;

/// Durée d'un tick Minecraft en secondes (20 TPS)
pub const TICK_SECONDS: f32 = 1.0 / 20.0;

/// Seuil de téléportation de l'interpolation de rendu : au-delà de cette
/// distance parcourue en un tick (320 blocs/seconde), l'écart n'est pas une
/// trajectoire mais un `setPos` (téléport / changement de dimension). Vanilla
/// recale alors `xo/yo/zo` (`setOldPosAndRot`) au lieu de balayer le monde.
pub const RENDER_TELEPORT_SNAP_DISTANCE: f32 = 16.0;
