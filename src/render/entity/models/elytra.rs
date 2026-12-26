// render/entity/models/elytra.rs - `ElytraModel` (1.20.1).
//
// Port exact de `net.minecraft.client.model.ElytraModel` :
//   - géométrie `createLayer()` : deux ailes `left_wing`/`right_wing`,
//     `texOffs(22,0)`, boîte 10×20×2 gonflée de 1.0, pivots
//     `(±5, 0, 0)` et rotations de base `(0.2617994, 0, ∓0.2617994)` ;
//     la texture est `textures/entity/elytra.png` (64×32) ;
//   - animation `setupAnim()` : `f` (xRot), `f1` (zRot), `f2` (y
//     d'un décalage d'aile), `f3` (yRot) ; en vol (`isFallFlying`) les valeurs
//     sont interpolées par `f4 = 1 − (−ŷ)^1.5` (`ŷ` = composante Y normalisée de
//     `getDeltaMovement`), accroupi elles prennent la pose pliée.
//
// **Lissage joueur** : Vanilla lisse les rotations du joueur
// (`AbstractClientPlayer.elytraRotX/Y/Z += (cible − courant) × 0.1F` par
// frame). [`setup_anim_player`] porte exactement cette étape (état
// `elytraRotX/Y/Z` fourni par l'appelant, retourné mis à jour) ; le rendu
// 3ᵉ personne du joueur passe par `player_extra_layers_smoothed` /
// `player_elytra_layer_smoothed` (`App::player_elytra_rot`, réinitialisé au
// chargement du monde et à la réapparition). `player_elytra_layer` reste la
// cible non lissée pour l'aperçu d'inventaire et les tests de pose.
//
// Écarts documentés : aucun sur le lissage du joueur en 3ᵉ personne ; un mob
// non-joueur utilise [`setup_anim`] (pas de lissage `AbstractClientPlayer`).
use crate::render::entity::model::{Cube, ModelPart};
use std::f32::consts::PI;

/// Taille de `textures/entity/elytra.png` (`LayerDefinition.create(..., 64, 32)`).
pub const ELYTRA_TEX_SIZE: [u32; 2] = [64, 32];

/// Chemin `assets/` de la texture, `ElytraLayer.WINGS_LOCATION`
/// (`textures/entity/elytra.png`).
pub const ELYTRA_TEXTURE: &str = "minecraft/textures/entity/elytra.png";

/// `ElytraModel.createLayer()` : racine portant `left_wing` et `right_wing`.
pub fn create_mesh() -> ModelPart {
    // `PartPose.offsetAndRotation(±5, 0, 0, 0.2617994, 0, ∓0.2617994)` : les
    // rotations du builder sont en degrés dans `ModelPart`.
    let base = 0.261_799_4f32.to_degrees();
    // `CubeListBuilder.create().texOffs(22,0).mirror().addBox(..., CubeDeformation(1.0))`
    // (aile droite) : cube gonflé **et** mirroité (`ModelPart` n'a pas de
    // combinaison dédiée, on construit le cube directement).
    let mut right_wing = ModelPart::new([-5.0, 0.0, 0.0]).rotated([base, 0.0, base]);
    right_wing.cubes.push(
        Cube::inflated([22, 0], [0.0, 0.0, 0.0], [10.0, 20.0, 2.0], 1.0).mirrored(),
    );
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "left_wing",
            ModelPart::new([5.0, 0.0, 0.0])
                .rotated([base, 0.0, -base])
                .add_box_inflated([22, 0], [-10.0, 0.0, 0.0], [10.0, 20.0, 2.0], 1.0),
        )
        .child("right_wing", right_wing)
}

/// Pose d'une aile : rotation `(xRot, yRot, zRot)` en radians + décalage du
/// pivot `y` (`leftWing.y = f2`, unités modèle).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElytraWingPose {
    pub rotation: [f32; 3],
    /// `ModelPart.y` (unités modèle, y vers le bas).
    pub offset_y: f32,
}

/// Pose des deux ailes (`setupAnim`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElytraPose {
    pub left: ElytraWingPose,
    pub right: ElytraWingPose,
}

/// Cibles `(f, f1, f2, f3)` de `ElytraModel.setupAnim` avant lissage/pose des
/// ailes : `f` = xRot, `f1` = zRot, `f2` = décalage y, `f3` = yRot.
fn setup_targets(fall_flying: bool, delta_movement: [f32; 3], crouching: bool) -> (f32, f32, f32, f32) {
    let mut f = 0.261_799_4f32;
    let mut f1 = -0.261_799_4f32;
    let mut f2 = 0.0f32;
    let mut f3 = 0.0f32;
    if fall_flying {
        let mut f4 = 1.0f32;
        let dy = delta_movement[1];
        if dy < 0.0 {
            let len = (delta_movement[0] * delta_movement[0]
                + dy * dy
                + delta_movement[2] * delta_movement[2])
                .sqrt();
            if len > 0.0 {
                // `Vec3.normalize()` puis `(1 − (−ŷ)^1.5)`.
                f4 = 1.0 - (-(dy / len)).powf(1.5);
            }
        }
        f = f4 * 0.349_065_84 + (1.0 - f4) * f;
        f1 = f4 * (-PI / 2.0) + (1.0 - f4) * f1;
    } else if crouching {
        f = 0.698_131_7;
        f1 = -PI / 4.0;
        f2 = 3.0;
        f3 = 0.087_266_46;
    }
    (f, f1, f2, f3)
}

fn wings_from_left(left_rot: [f32; 3], offset_y: f32) -> ElytraPose {
    // `rightWing.yRot = −left.yRot ; y = left.y ; xRot = left.xRot ;
    //  zRot = −left.zRot`.
    ElytraPose {
        left: ElytraWingPose {
            rotation: left_rot,
            offset_y,
        },
        right: ElytraWingPose {
            rotation: [left_rot[0], -left_rot[1], -left_rot[2]],
            offset_y,
        },
    }
}

/// `ElytraModel.setupAnim` (l.44-81), branche mob (non lissée).
///
/// `delta_movement` = `LivingEntity.getDeltaMovement()` (blocs/tick) ;
/// seule sa composante Y et sa longueur sont utilisées.
pub fn setup_anim(fall_flying: bool, delta_movement: [f32; 3], crouching: bool) -> ElytraPose {
    let (f, f1, f2, f3) = setup_targets(fall_flying, delta_movement, crouching);
    // `leftWing.xRot = f ; yRot = f3 ; zRot = f1 ; y = f2`.
    wings_from_left([f, f3, f1], f2)
}

/// `ElytraModel.setupAnim` pour un joueur : lissage exact
/// `elytraRotX += (f − elytraRotX) × 0.1` (idem Y avec `f3`, Z avec `f1`).
///
/// `prev_rot` = `[elytraRotX, elytraRotY, elytraRotZ]` courants de
/// `AbstractClientPlayer` ; retourne `(pose des ailes, nouvelles rotations)`.
pub fn setup_anim_player(
    prev_rot: [f32; 3],
    fall_flying: bool,
    delta_movement: [f32; 3],
    crouching: bool,
) -> (ElytraPose, [f32; 3]) {
    let (f, f1, f2, f3) = setup_targets(fall_flying, delta_movement, crouching);
    let rx = prev_rot[0] + (f - prev_rot[0]) * 0.1;
    let ry = prev_rot[1] + (f3 - prev_rot[1]) * 0.1;
    let rz = prev_rot[2] + (f1 - prev_rot[2]) * 0.1;
    let rot = [rx, ry, rz];
    (wings_from_left(rot, f2), rot)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Repos : rotations de base, aucun décalage.
    #[test]
    fn repos_rotations_de_base() {
        let pose = setup_anim(false, [0.0; 3], false);
        assert!((pose.left.rotation[0] - 0.261_799_4).abs() < 1e-6);
        assert!((pose.left.rotation[2] + 0.261_799_4).abs() < 1e-6);
        assert_eq!(pose.left.rotation[1], 0.0);
        assert_eq!(pose.left.offset_y, 0.0);
        // Les deux ailes sont symétriques en Y/Z.
        assert_eq!(pose.right.rotation[0], pose.left.rotation[0]);
        assert_eq!(pose.right.rotation[1], -pose.left.rotation[1]);
        assert_eq!(pose.right.rotation[2], -pose.left.rotation[2]);
    }

    /// Accroupi : `f = 0.6981317`, `f1 = −π/4`, `f2 = 3.0`, `f3 = 0.08726646`.
    #[test]
    fn accroupi_pose_pliee() {
        let pose = setup_anim(false, [0.0; 3], true);
        assert!((pose.left.rotation[0] - 0.698_131_7).abs() < 1e-6);
        assert!((pose.left.rotation[2] + PI / 4.0).abs() < 1e-6);
        assert!((pose.left.offset_y - 3.0).abs() < 1e-6);
        assert!((pose.left.rotation[1] - 0.087_266_46).abs() < 1e-6);
        assert_eq!(pose.right.offset_y, 3.0);
    }

    /// En vol, chute verticale : `ŷ = −1` → `f4 = 1 − 1^1.5 = 0`, donc la pose
    /// de **base** (`0.2617994`, −0.2617994) est conservée.
    #[test]
    fn vol_chute_verticale() {
        let pose = setup_anim(true, [0.0, -1.0, 0.0], false);
        assert!((pose.left.rotation[0] - 0.261_799_4).abs() < 1e-6);
        assert!((pose.left.rotation[2] + 0.261_799_4).abs() < 1e-6);
        // L'accroupi est ignoré pendant le vol.
        let crouched = setup_anim(true, [0.0, -1.0, 0.0], true);
        assert_eq!(crouched, pose);
    }

    /// En vol, mouvement vertical nul ou positif : `f4 = 1`, cible de vol
    /// (`0.34906584`, −π/2).
    #[test]
    fn vol_ascendant_cible_de_vol() {
        let pose = setup_anim(true, [0.3, 0.2, 0.0], false);
        assert!((pose.left.rotation[0] - 0.349_065_84).abs() < 1e-6);
        assert!((pose.left.rotation[2] + PI / 2.0).abs() < 1e-6);
        let horizontal = setup_anim(true, [0.6, 0.0, 0.0], false);
        assert!((horizontal.left.rotation[0] - 0.349_065_84).abs() < 1e-6);
    }

    /// Lissage joueur : premier pas depuis 0 = 10 % de la cible, puis
    /// convergence `elytraRot += (cible − courant) × 0.1`.
    #[test]
    fn lissage_joueur_elytra() {
        // En vol horizontal : f = 0.34906584, f3 = 0, f1 = −π/2.
        let (pose, rot) = setup_anim_player([0.0; 3], true, [0.6, 0.0, 0.0], false);
        assert!((rot[0] - 0.349_065_84 * 0.1).abs() < 1e-6);
        assert_eq!(rot[1], 0.0);
        assert!((rot[2] - (-PI / 2.0) * 0.1).abs() < 1e-6);
        assert_eq!(pose.left.rotation, rot);
        assert_eq!(pose.right.rotation, [rot[0], -rot[1], -rot[2]]);
        // Deuxième pas : 10 % du reste.
        let (_, rot2) = setup_anim_player(rot, true, [0.6, 0.0, 0.0], false);
        let target_x = 0.349_065_84;
        assert!((rot2[0] - (rot[0] + (target_x - rot[0]) * 0.1)).abs() < 1e-6);
        assert!((rot2[2] - (-PI / 2.0 * 0.19)).abs() < 1e-6);
        // Accroupi : cibles f = 0.6981317, f1 = −π/4, f3 = 0.08726646, y = 3.
        let (pose, rot) = setup_anim_player([0.0; 3], false, [0.0; 3], true);
        assert!((rot[0] - 0.698_131_7 * 0.1).abs() < 1e-6);
        assert!((rot[1] - 0.087_266_46 * 0.1).abs() < 1e-6);
        assert!((rot[2] + PI / 4.0 * 0.1).abs() < 1e-6);
        assert_eq!(pose.left.offset_y, 3.0);
        // Déjà stabilisé : le lissage reproduit exactement la cible.
        let target = setup_anim(true, [0.6, 0.0, 0.0], false).left.rotation;
        let (smooth, _) = setup_anim_player(target, true, [0.6, 0.0, 0.0], false);
        assert_eq!(smooth.left.rotation, target);
    }

    /// Géométrie : deux ailes de 10×20×2 gonflées de 1.0, UV (22,0), texture
    /// 64×32 ; le miroir de l'aile droite inverse l'ordre des sommets.
    #[test]
    fn geometrie_elytra() {
        let model = create_mesh();
        let left = model.get("left_wing").expect("left_wing");
        let right = model.get("right_wing").expect("right_wing");
        assert_eq!(left.origin, [5.0, 0.0, 0.0]);
        assert_eq!(right.origin, [-5.0, 0.0, 0.0]);
        assert_eq!(left.cubes.len(), 1);
        assert_eq!(right.cubes.len(), 1);
        let cube = &left.cubes[0];
        assert_eq!(cube.tex_offs, [22, 0]);
        assert_eq!(cube.size(), [10.0, 20.0, 2.0]);
        assert!((cube.inflate - 1.0).abs() < 1e-6);
        assert!(!cube.mirror);
        let rcube = &right.cubes[0];
        assert_eq!(rcube.tex_offs, [22, 0]);
        assert!(rcube.mirror);
        // Les UV restent dans la texture 64×32.
        for face in crate::render::entity::model::Face::ALL {
            let (min, max) = cube.face_uv_rect(face, ELYTRA_TEX_SIZE);
            assert!(min[0] >= 0.0 && max[0] <= 1.0);
            assert!(min[1] >= 0.0 && max[1] <= 1.0);
        }
        // La texture Vanilla existe dans l'extraction locale.
        let path = std::path::Path::new("./assets").join(ELYTRA_TEXTURE);
        assert!(path.is_file(), "élytre manquante : {}", path.display());
    }
}
