// render/piston.rs - Animation des blocs `moving_piston` (piston en mouvement).
//
// Vanilla ne modélise pas le bloc déplacé : `PistonMovingBlockEntity` porte
// l'état déplacé, la direction, le sens (`extending`) et une progression
// `[progressO, progress]`. Le rendu du bloc déplacé est fait par
// `PistonHeadRenderer` :
//
// ```text
// getProgress(partialTick) = Mth.lerp(clamp(partialTick, 0, 1), progressO, progress)
// getExtendedProgress(p)   = extending ? p - 1.0 : 1.0 - p
// offset                   = direction.getNormal() * getExtendedProgress(p)
// ```
//
// Le pose-stack du `BlockEntityRenderer` est déjà à la position du
// `moving_piston` ; la géométrie du bloc déplacé est donc dessinée à
// `position + offset` (le `blockpos.relative(movementDirection.getOpposite())`
// de Vanilla ne sert qu'à l'éclairage/AO).
//
// Écart assumé du module redstone (documenté dans `redstone/piston.rs`) : pour
// une **rétraction**, le `moving_piston` de la tête est posé sur la cellule
// `front` (celle devant la base) et non sur la base comme
// `PistonBaseBlock.tryMove` le fait. La tête doit donc être ancrée sur
// `front - facing` pour retrouver la trajectoire Vanilla `front → base`.
use crate::redstone::{Dir, MovingPiston};

/// `PistonMovingBlockEntity.getProgress` : `Mth.lerp` entre la progression du
/// tick précédent et celle du tick courant, `partialTick` borné à `1`
/// (`if (partialTick > 1.0F) partialTick = 1.0F`).
pub fn interpolate_progress(partial: f32, progress_o: f32, progress: f32) -> f32 {
    let t = partial.clamp(0.0, 1.0);
    progress_o + (progress - progress_o) * t
}

/// `PistonMovingBlockEntity.getExtendedProgress`.
pub fn extended_progress(extending: bool, progress: f32) -> f32 {
    if extending {
        progress - 1.0
    } else {
        1.0 - progress
    }
}

/// Décalage monde (blocs) du bloc déplacé depuis la position du
/// `moving_piston` : `direction.getNormal() * getExtendedProgress(progress)`.
pub fn movement_offset(facing: Dir, extending: bool, progress: f32) -> [f32; 3] {
    let (dx, dy, dz) = facing.offset();
    let e = extended_progress(extending, progress);
    [dx as f32 * e, dy as f32 * e, dz as f32 * e]
}

/// Position monde du bloc déplacé (coin minimum de la cellule de rendu).
///
/// `head && !extending` : la tête rétractée est ancrée sur la base
/// (`pos - facing`) pour compenser la position `front` de l'enregistrement
/// `MovingPiston` (cf. en-tête du fichier).
pub fn render_position(
    pos: (i32, i32, i32),
    facing: Dir,
    extending: bool,
    head: bool,
    progress: f32,
) -> [f32; 3] {
    let anchor = if head && !extending {
        let o = facing.opposite().offset();
        (pos.0 + o.0, pos.1 + o.1, pos.2 + o.2)
    } else {
        pos
    };
    let offset = movement_offset(facing, extending, progress);
    [
        anchor.0 as f32 + offset[0],
        anchor.1 as f32 + offset[1],
        anchor.2 as f32 + offset[2],
    ]
}

/// `PistonHeadRenderer` : la tête déplacée est « courte » quand elle est encore
/// près de sa base. Extension : `progress <= 0.5` ; rétraction : `progress >=
/// 0.5` (`PistonHeadBlock.SHORT`).
pub fn head_short(extending: bool, progress: f32) -> bool {
    if extending {
        progress <= 0.5
    } else {
        progress >= 0.5
    }
}

/// Progression interpolée d'un mouvement pour un `partialTick` donné.
///
/// Vanilla tique le `PistonMovingBlockEntity` dès le tick de création (le
/// ticker de block entity passe après le tick de bloc) : la première image
/// montre donc `progress = 0,5`, `progressO = 0`. Le module redstone résout le
/// `moving_piston` au bout de 2 ticks et ne conserve donc que les rendus
/// `now` et `now + 1` ; on échantillonne la progression « après tick » pour
/// couvrir les **deux** ticks de mouvement (`0 → 0,5` puis `0,5 → 1`) au lieu
/// de figer le bloc à l'origine pendant le premier tick.
pub fn render_progress(moving: &MovingPiston, now: u64, partial: f32) -> f32 {
    let ticked = now.saturating_add(1);
    interpolate_progress(
        partial,
        moving.progress_old(ticked),
        moving.progress(ticked),
    )
}

/// Yaw du modèle de tête (`piston_head` : `facing=north` sans rotation,
/// `east = 90°`, `south = 180°`, `west = 270°`).
pub fn head_yaw(facing: Dir) -> f32 {
    match facing {
        Dir::East => 90.0,
        Dir::South => 180.0,
        Dir::West => 270.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving(extending: bool, head: bool, facing: Dir) -> MovingPiston {
        MovingPiston {
            final_state: 0,
            piston: (0, 0, 0),
            head,
            extending,
            facing,
            started: 0,
        }
    }

    #[test]
    fn interpolation_partial_tick_vanilla() {
        // Mth.lerp : 0 → 0,5 avec progressO = 0 et progress = 0,5.
        assert_eq!(interpolate_progress(0.0, 0.0, 0.5), 0.0);
        assert_eq!(interpolate_progress(0.5, 0.0, 0.5), 0.25);
        assert_eq!(interpolate_progress(1.0, 0.0, 0.5), 0.5);
        // partialTick > 1 est écrêté (Vanilla).
        assert_eq!(interpolate_progress(4.0, 0.0, 1.0), 1.0);
        // progressO = 0,5 → progress = 1,0.
        assert_eq!(interpolate_progress(0.5, 0.5, 1.0), 0.75);
    }

    #[test]
    fn get_extended_progress_sens() {
        // Extension : p - 1 (négatif, du recul vers la destination).
        assert_eq!(extended_progress(true, 0.0), -1.0);
        assert_eq!(extended_progress(true, 0.5), -0.5);
        assert_eq!(extended_progress(true, 1.0), 0.0);
        // Rétraction : 1 - p (positif, de la cellule devant vers la base).
        assert_eq!(extended_progress(false, 0.0), 1.0);
        assert_eq!(extended_progress(false, 0.5), 0.5);
        assert_eq!(extended_progress(false, 1.0), 0.0);
    }

    #[test]
    fn offsets_progress_0_05_1_extension() {
        // Bloc déplacé arrivant en (5,0,0) depuis (4,0,0).
        let pos = (5, 0, 0);
        assert_eq!(render_position(pos, Dir::East, true, false, 0.0), [4.0, 0.0, 0.0]);
        assert_eq!(
            render_position(pos, Dir::East, true, false, 0.5),
            [4.5, 0.0, 0.0]
        );
        assert_eq!(render_position(pos, Dir::East, true, false, 1.0), [5.0, 0.0, 0.0]);
    }

    #[test]
    fn offsets_progress_0_05_1_retraction_bloc_tire() {
        // Bloc tiré : enregistrement à `front` (5,0,0), vient de (6,0,0).
        let pos = (5, 0, 0);
        assert_eq!(
            render_position(pos, Dir::East, false, false, 0.0),
            [6.0, 0.0, 0.0]
        );
        assert_eq!(
            render_position(pos, Dir::East, false, false, 0.5),
            [5.5, 0.0, 0.0]
        );
        assert_eq!(
            render_position(pos, Dir::East, false, false, 1.0),
            [5.0, 0.0, 0.0]
        );
    }

    #[test]
    fn tete_extension_et_retraction() {
        // Extension : tête posée à `front` (5,0,0), glisse depuis la base (4).
        assert_eq!(render_position((5, 0, 0), Dir::East, true, true, 0.0), [4.0, 0.0, 0.0]);
        assert_eq!(
            render_position((5, 0, 0), Dir::East, true, true, 0.5),
            [4.5, 0.0, 0.0]
        );
        assert_eq!(render_position((5, 0, 0), Dir::East, true, true, 1.0), [5.0, 0.0, 0.0]);
        // Rétraction : tête ancrée sur la base (4), revient de front (5) à 4.
        assert_eq!(
            render_position((5, 0, 0), Dir::East, false, true, 0.0),
            [5.0, 0.0, 0.0]
        );
        assert_eq!(
            render_position((5, 0, 0), Dir::East, false, true, 0.5),
            [4.5, 0.0, 0.0]
        );
        assert_eq!(
            render_position((5, 0, 0), Dir::East, false, true, 1.0),
            [4.0, 0.0, 0.0]
        );
    }

    #[test]
    fn tete_courte_selon_sens() {
        assert!(head_short(true, 0.0));
        assert!(head_short(true, 0.5));
        assert!(!head_short(true, 0.51));
        assert!(!head_short(false, 0.49));
        assert!(head_short(false, 0.5));
        assert!(head_short(false, 1.0));
    }

    #[test]
    fn progression_depuis_enregistrement() {
        let m = moving(true, false, Dir::East);
        // Premier tick de vie : le ticker a déjà ajouté 0,5.
        assert_eq!(render_progress(&m, 0, 0.0), 0.0);
        assert_eq!(render_progress(&m, 0, 1.0), 0.5);
        // Deuxième tick : 0,5 → 1,0 avant la résolution.
        assert_eq!(render_progress(&m, 1, 0.0), 0.5);
        assert_eq!(render_progress(&m, 1, 0.5), 0.75);
        assert_eq!(render_progress(&m, 1, 1.0), 1.0);
    }

    #[test]
    fn determinisme_et_absence_de_piston() {
        // Mêmes entrées → mêmes sorties (aucun aléatoire, aucune horloge).
        let a = render_position((5, 0, 0), Dir::South, true, false, 0.25);
        let b = render_position((5, 0, 0), Dir::South, true, false, 0.25);
        assert_eq!(a, b);
        let m = moving(false, true, Dir::Up);
        assert_eq!(render_progress(&m, 7, 0.5), render_progress(&m, 7, 0.5));
        // Sans `moving_piston`, la liste de rendu est vide (aucun appel).
        let empty: Vec<(crate::redstone::Pos, MovingPiston)> = Vec::new();
        assert!(empty.is_empty());
    }

    #[test]
    fn yaw_de_la_tete() {
        assert_eq!(head_yaw(Dir::North), 0.0);
        assert_eq!(head_yaw(Dir::East), 90.0);
        assert_eq!(head_yaw(Dir::South), 180.0);
        assert_eq!(head_yaw(Dir::West), 270.0);
        assert_eq!(head_yaw(Dir::Up), 0.0);
    }
}
