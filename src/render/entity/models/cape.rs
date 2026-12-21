// render/entity/models/cape.rs - Cape du joueur (`PlayerModel.cloak` + `CapeLayer`).
//
// Port exact de :
//   - `PlayerModel.createMesh` (l.55) : partie `cloak`, `texOffs(0,0)`,
//     `addBox(-5, 0, -1, 10, 16, 1, deformation, 1.0F, 0.5F)` — les deux
//     derniers arguments sont l'**échelle UV** (`vScale = 0.5`), pas un
//     gonflement : sur une texture 64×32, `v` est divisé par 32 × 0.5 = 16,
//     donc la cape occupe la moitié haute du fichier. On modélise cela en
//     normalisant les UV sur une texture de 64×16 ([`CAPE_TEX_SIZE`]), ce qui
//     donne exactement les mêmes coordonnées sans toucher `model.rs` ;
//   - `PlayerModel.setupAnim` (l.101-115) : décalage du pivot `cloak.y/z`
//     selon l'objet de torse et l'accroupissement ;
//   - `CapeLayer.render` (l.21-52) : ondulation
//     `f1 += sin(walkDist × 6) × 32 × bob`, `T(0,0,0.125)` puis rotations
//     `XP(6 + f2/2 + f1)`, `ZP(f3/2)`, `YP(180 − f3/2)`.
//
// La texture de cape est un asset de **skin joueur** (`textures/entity/cape/…`)
// absent de l'extraction locale ; [`CAPE_TEXTURE`] est le chemin attendu et
// l'appelant fournit la clé réellement chargée. Sans cape, Vanilla n'affiche
// rien ([`super::super::equipment`] ne crée alors aucune couche).
use crate::render::entity::model::ModelPart;

/// Texture de cape Vanilla (`AbstractClientPlayer.getCloakTextureLocation`,
/// `textures/entity/cape/cape.png`). Non livrée avec les assets locaux.
pub const CAPE_TEXTURE: &str = "minecraft/textures/entity/cape/cape.png";

/// Taille UV effective de la cape : 64×32 × `vScale 0.5` = 64×16.
pub const CAPE_TEX_SIZE: [u32; 2] = [64, 16];

/// `PlayerModel.cloak` : cube 10×16×1, `texOffs(0,0)`, pivot `(0,0,0)`.
pub fn create_mesh() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0]).child(
        "cloak",
        ModelPart::new([0.0, 0.0, 0.0]).add_box(
            [0, 0],
            [-5.0, 0.0, -1.0],
            [10.0, 16.0, 1.0],
        ),
    )
}

/// `PlayerModel.setupAnim` : `(y, z)` du pivot de la cape (unités modèle).
///
/// - torse vide, debout → `(0, 0)` ;
/// - torse vide, accroupi → `(1.85, 1.4)` ;
/// - torse occupé, accroupi → `(0.8, 0.3)` ;
/// - torse occupé, debout → `(-0.85, -1.1)`.
pub fn cloak_offset(chest_occupied: bool, crouching: bool) -> [f32; 2] {
    match (chest_occupied, crouching) {
        (false, false) => [0.0, 0.0],
        (false, true) => [1.85, 1.4],
        (true, true) => [0.8, 0.3],
        (true, false) => [-0.85, -1.1],
    }
}

/// Entrées de l'ondulation de `CapeLayer` (toutes déjà interpolées par
/// l'appelant avec `partialTick`, comme `Mth.lerp`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CapeMotion {
    /// `d0, d1, d2` : `lerp(xCloakO, xCloak) − lerp(xo, x)` etc. (blocs).
    pub cloak_delta: [f32; 3],
    /// `f = Mth.rotLerp(partial, yBodyRotO, yBodyRot)` (degrés).
    pub body_yaw: f32,
    /// `f4 = Mth.lerp(partial, oBob, bob)`.
    pub bob: f32,
    /// `Mth.lerp(partial, walkDistO, walkDist)` (distance parcourue, blocs).
    pub walk_dist: f32,
}

/// Rotations de la cape, dans l'**ordre d'application Vanilla**
/// (`XP` puis `ZP` puis `YP` → `Rx · Rz · Ry`) et en degrés.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapeAnim {
    pub rot_x: f32,
    pub rot_z: f32,
    pub rot_y: f32,
    /// `PoseStack.translate(0, 0, 0.125)` (blocs).
    pub translate_z: f32,
}

/// `CapeLayer.render` (l.31-46) : ondulation et rotations exactes.
pub fn cape_animation(motion: &CapeMotion, crouching: bool) -> CapeAnim {
    let [d0, d1, d2] = motion.cloak_delta;
    let f = motion.body_yaw.to_radians();
    let d3 = f.sin();
    let d4 = -f.cos();
    let mut f1 = (d1 * 10.0).clamp(-6.0, 32.0);
    let mut f2 = ((d0 * d3 + d2 * d4) as f32 * 100.0).clamp(0.0, 150.0);
    let f3 = ((d0 * d4 - d2 * d3) as f32 * 100.0).clamp(-20.0, 20.0);
    if f2 < 0.0 {
        f2 = 0.0;
    }
    f1 += (motion.walk_dist * 6.0).sin() * 32.0 * motion.bob;
    if crouching {
        f1 += 25.0;
    }
    CapeAnim {
        rot_x: 6.0 + f2 / 2.0 + f1,
        rot_z: f3 / 2.0,
        rot_y: 180.0 - f3 / 2.0,
        translate_z: 0.125,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::model::Face;

    /// Géométrie : cube 10×16×1 à `texOffs(0,0)`, UV dans 64×16.
    #[test]
    fn geometrie_cape() {
        let model = create_mesh();
        let cloak = model.get("cloak").expect("cloak");
        assert_eq!(cloak.cubes.len(), 1);
        let cube = &cloak.cubes[0];
        assert_eq!(cube.tex_offs, [0, 0]);
        assert_eq!(cube.min, [-5.0, 0.0, -1.0]);
        assert_eq!(cube.size(), [10.0, 16.0, 1.0]);
        assert_eq!(cube.inflate, 0.0);
        assert!(!cube.mirror);
        // La face sud (dos) couvre u 0..10 / 64 ; `v` va de `d=1` à `d+h=17`
        // divisé par 16 (`vScale 0.5`) — Vanilla échantillonne donc jusqu'à
        // 17/16, le dernier texel étant répété par `ClampToEdge`.
        let (min, max) = cube.face_uv_rect(Face::South, CAPE_TEX_SIZE);
        assert!(min[0] >= 0.0 && max[0] <= 1.0);
        assert!((max[1] - 17.0 / 16.0).abs() < 1e-6, "v max = {}", max[1]);
    }

    /// Décalages du pivot (`PlayerModel.setupAnim`).
    #[test]
    fn decalages_pivot() {
        assert_eq!(cloak_offset(false, false), [0.0, 0.0]);
        assert_eq!(cloak_offset(false, true), [1.85, 1.4]);
        assert_eq!(cloak_offset(true, true), [0.8, 0.3]);
        assert_eq!(cloak_offset(true, false), [-0.85, -1.1]);
    }

    /// Au repos (aucun déplacement, pas de marche) : `f1 = f2 = f3 = 0` →
    /// rotations `(6, 0, 180)` et translation Z 0.125.
    #[test]
    fn repos() {
        let anim = cape_animation(&CapeMotion::default(), false);
        assert!((anim.rot_x - 6.0).abs() < 1e-6);
        assert_eq!(anim.rot_z, 0.0);
        assert!((anim.rot_y - 180.0).abs() < 1e-6);
        assert!((anim.translate_z - 0.125).abs() < 1e-6);
    }

    /// Marche sans déplacement de cape : `sin(walkDist × 6) × 32 × bob`.
    /// À `walkDist = π/12` (0.2618), `sin(π/2) = 1` → `+32 × bob`.
    #[test]
    fn ondulation_de_marche() {
        let motion = CapeMotion {
            walk_dist: std::f32::consts::FRAC_PI_2 / 6.0,
            bob: 0.5,
            ..CapeMotion::default()
        };
        let anim = cape_animation(&motion, false);
        assert!((anim.rot_x - (6.0 + 16.0)).abs() < 1e-4, "{}", anim.rot_x);
    }

    /// Accroupi : `f1 += 25`, donc `rot_x = 31`.
    #[test]
    fn accroupi_ajoute_25_degres() {
        let anim = cape_animation(&CapeMotion::default(), true);
        assert!((anim.rot_x - 31.0).abs() < 1e-6);
    }

    /// Déplacement arrière (d1 < 0) : `f1` borné à −6 ; déplacement vers
    /// l'avant (d1 > 0) borné à 32.
    #[test]
    fn bornes_de_f1() {
        let back = CapeMotion {
            cloak_delta: [0.0, -5.0, 0.0],
            ..CapeMotion::default()
        };
        assert!((cape_animation(&back, false).rot_x - 0.0).abs() < 1e-6);
        let front = CapeMotion {
            cloak_delta: [0.0, 5.0, 0.0],
            ..CapeMotion::default()
        };
        assert!((cape_animation(&front, false).rot_x - (6.0 + 32.0)).abs() < 1e-5);
    }

    /// Lacet du corps à 90° : un déplacement +X devient une projection
    /// `d0·sin(90°) = d0` dans `f2` (×100), `f3` reste nul.
    #[test]
    fn projection_du_deplacement() {
        let motion = CapeMotion {
            cloak_delta: [1.0, 0.0, 0.0],
            body_yaw: 90.0,
            ..CapeMotion::default()
        };
        let anim = cape_animation(&motion, false);
        // f2 = clamp(100, 0, 150) = 100 ; f3 ≈ 0 (cos 90° non exact en f32).
        assert!((anim.rot_x - (6.0 + 50.0)).abs() < 1e-4);
        assert!(anim.rot_z.abs() < 1e-4);
        assert!((anim.rot_y - 180.0).abs() < 1e-4);
    }
}
