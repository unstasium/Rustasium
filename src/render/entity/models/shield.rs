// render/entity/models/shield.rs - `ShieldModel` (1.20.1).
//
// Port exact de `net.minecraft.client.model.ShieldModel` :
//   - `createLayer()` : racine vide + `plate` (`texOffs(0,0)`, boîte
//     `(-6,-11,-2)` de taille `12×22×1`) + `handle` (`texOffs(26,0)`, boîte
//     `(-1,-3,-1)` de taille `2×6×6`), les deux à `PartPose.ZERO` ;
//   - `LayerDefinition.create(mesh, 64, 64)` : texture 64×64
//     (`textures/entity/shield_base.png` / `shield_base_nopattern.png`) ;
//   - rendu `BlockEntityWithoutLevelRenderer.renderByItem` : `handle` puis
//     `plate` (ou `BannerRenderer.renderPatterns` qui rend la plaque avec
//     `entitySolid`, puis une passe `entityNoOutline` par motif).
//
// Les motifs ne sont plus des quads plats empilés : chaque couche réutilise
// **la géométrie 3D exacte de `plate`** avec la texture du motif
// (`textures/entity/shield/<motif>.png`) et la teinte `DyeColor`, exactement
// comme `BannerRenderer.renderPatterns`.
//
// **Écart documenté** : l'icône d'inventaire passe encore par l'atlas 2D
// (`textures/entity/shield_base.png`), alors que `shield.json` a pour parent
// `builtin/entity` et que Vanilla rend le modèle 3D avec le display `gui`
// (`ItemRenderer` → `BlockEntityWithoutLevelRenderer`). Le chemin GUI de ce
// moteur ne dessine que des sprites d'atlas ; aucune infrastructure de rendu
// 3D d'item en GUI n'existe, donc l'icône reste plate.
use crate::render::entity::equipment::ShieldDecoration;
use crate::render::entity::model::{model_vertices, ModelPart};
use crate::render::entity::EntityLayer;

/// `LayerDefinition.create(mesh, 64, 64)`.
pub const SHIELD_TEX_SIZE: [u32; 2] = [64, 64];

/// `ModelBakery.SHIELD_BASE` (`entity/shield_base.png`), utilisé dès que la
/// pile possède un `BlockEntityTag` (même sans motif).
pub const SHIELD_BASE_TEXTURE: &str = "minecraft/textures/entity/shield_base.png";
/// `ModelBakery.NO_PATTERN_SHIELD` (`entity/shield_base_nopattern.png`) pour un
/// bouclier sans `BlockEntityTag`.
pub const SHIELD_NO_PATTERN_TEXTURE: &str = "minecraft/textures/entity/shield_base_nopattern.png";

/// `ShieldModel.createLayer()` : racine portant `plate` et `handle`.
pub fn create_mesh() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "plate",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 0], [-6.0, -11.0, -2.0], [12.0, 22.0, 1.0]),
        )
        .child(
            "handle",
            ModelPart::new([0.0, 0.0, 0.0]).add_box([26, 0], [-1.0, -3.0, -1.0], [2.0, 6.0, 6.0]),
        )
}

/// Chemin `assets/` de la texture d'un motif de bouclier
/// (`Sheets.getShieldMaterial` : `entity/shield/<motif>.png`).
///
/// Le hashname est résolu via le registre de motifs existant
/// (`container::loom::pattern_registry_name`), sans table inventée.
pub fn pattern_texture_path(hash: &str) -> Option<String> {
    let name = crate::container::loom::pattern_registry_name(hash)?;
    Some(format!("minecraft/textures/entity/shield/{name}.png"))
}

/// Rend une partie du modèle (`plate`/`handle`) avec ses UV 64×64.
/// L'ordre des sommets est celui de `ModelPart.Cube` (6 faces × 4 sommets).
pub fn render_part(
    part: &str,
    transform: crate::render::entity::model::Mat4,
) -> Option<(Vec<crate::render::entity::EntityVertex>, Vec<u32>)> {
    let model = create_mesh();
    let part = model.get(part)?;
    Some(model_vertices(
        part,
        SHIELD_TEX_SIZE,
        transform,
        &|_, base| base,
    ))
}

/// Couches de base : `handle` puis `plate` avec `entitySolid`.
///
/// `decorated` = `BlockItem.getBlockEntityData(stack) != null` : la texture est
/// alors `SHIELD_BASE`, sinon `NO_PATTERN_SHIELD`.
pub fn base_layers(
    transform: crate::render::entity::model::Mat4,
    decorated: bool,
) -> Vec<EntityLayer> {
    let texture = if decorated {
        SHIELD_BASE_TEXTURE
    } else {
        SHIELD_NO_PATTERN_TEXTURE
    };
    let mut layers = Vec::with_capacity(2);
    // BEWLR : `this.shieldModel.handle().render(...)` avant la plaque.
    for part in ["handle", "plate"] {
        if let Some((vertices, indices)) = render_part(part, transform) {
            layers.push(EntityLayer {
                texture_path: texture.to_string(),
                tint: [1.0; 4],
                vertices,
                indices,
                item_atlas: false,
                emissive: false,
                energy_swirl: false,
                explosion: false,
                decal: false,
            });
        }
    }
    layers
}

/// Couches de motifs (`BannerRenderer.renderPatterns`) : la liste Vanilla
/// contient la base teintée puis les motifs, rendue sur `plate` en
/// `entityNoOutline`. Une couche par entrée, texture `entity/shield/<motif>`.
pub fn pattern_layers(
    transform: crate::render::entity::model::Mat4,
    decoration: &ShieldDecoration,
) -> Vec<EntityLayer> {
    let mut layers = Vec::new();
    // `for (int i = 0; i < 17 && i < list.size(); ++i)` : 16 motifs + base.
    for (hash, color) in decoration.all_layers().take(17) {
        let Some(texture) = pattern_texture_path(hash) else {
            continue;
        };
        let Some((vertices, indices)) = render_part("plate", transform) else {
            continue;
        };
        layers.push(EntityLayer {
            texture_path: texture,
            tint: crate::container::loom::dye_rgb(color),
            vertices,
            indices,
            item_atlas: false,
            emissive: false,
            energy_swirl: false,
            explosion: false,
            decal: false,
        });
    }
    layers
}

/// Couches complètes d'un bouclier tenu : base (poignée + plaque) puis motifs.
///
/// `decoration == None` = bouclier uni (`NO_PATTERN_SHIELD`, aucune couche de
/// motif) ; sinon `SHIELD_BASE` + une couche 3D par motif.
pub fn layers(
    transform: crate::render::entity::model::Mat4,
    decoration: Option<&ShieldDecoration>,
) -> Vec<EntityLayer> {
    let mut layers = base_layers(transform, decoration.is_some());
    if let Some(decoration) = decoration {
        layers.extend(pattern_layers(transform, decoration));
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::model::{Cube, Face, ModelPart, UNITS_PER_BLOCK};
    use cgmath::{Matrix4, Transform};

    /// `ShieldModel.createLayer()` : exactement deux cubes, un par partie.
    #[test]
    fn geometrie_deux_cubes_exacte() {
        let model = create_mesh();
        assert_eq!(model.children.len(), 2);
        let plate = model.get("plate").expect("plate");
        let handle = model.get("handle").expect("handle");
        assert_eq!(plate.cubes.len(), 1);
        assert_eq!(handle.cubes.len(), 1);
        assert_eq!(plate.origin, [0.0; 3]);
        assert_eq!(handle.origin, [0.0; 3]);
        assert_eq!(
            plate.cubes[0],
            Cube::new([0, 0], [-6.0, -11.0, -2.0], [12.0, 22.0, 1.0])
        );
        assert_eq!(
            handle.cubes[0],
            Cube::new([26, 0], [-1.0, -3.0, -1.0], [2.0, 6.0, 6.0])
        );

        let (vertices, indices) =
            model_vertices(&model, SHIELD_TEX_SIZE, Matrix4::from_scale(1.0), &|_, b| b);
        assert_eq!(vertices.len(), 2 * 6 * 4, "2 cubes × 6 faces × 4 sommets");
        assert_eq!(indices.len(), 2 * 6 * 6, "2 cubes × 6 faces × 2 triangles");
        assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));

        // Bornes en blocs : plaque 12×22×1, poignée 2×6×6 autour de l'origine.
        let xs: Vec<f32> = vertices.iter().map(|v| v.position[0]).collect();
        let ys: Vec<f32> = vertices.iter().map(|v| v.position[1]).collect();
        let zs: Vec<f32> = vertices.iter().map(|v| v.position[2]).collect();
        let (x0, x1) = (
            xs.iter().cloned().fold(f32::INFINITY, f32::min),
            xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
        );
        let (y0, y1) = (
            ys.iter().cloned().fold(f32::INFINITY, f32::min),
            ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
        );
        let (z0, z1) = (
            zs.iter().cloned().fold(f32::INFINITY, f32::min),
            zs.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
        );
        // Poignée en z jusqu'à 5, plaque en z −2..−1.
        assert!((x0 + 6.0 / UNITS_PER_BLOCK).abs() < 1e-6);
        assert!((x1 - 6.0 / UNITS_PER_BLOCK).abs() < 1e-6);
        assert!((y0 + 11.0 / UNITS_PER_BLOCK).abs() < 1e-6);
        assert!((y1 - 11.0 / UNITS_PER_BLOCK).abs() < 1e-6);
        assert!((z0 + 2.0 / UNITS_PER_BLOCK).abs() < 1e-6);
        assert!((z1 - 5.0 / UNITS_PER_BLOCK).abs() < 1e-6);
    }

    /// Dépliage UV `ModelPart.Cube` pour `texOffs(0,0)` / `texOffs(26,0)`.
    #[test]
    fn uv_des_deux_cubes() {
        let plate = Cube::new([0, 0], [-6.0, -11.0, -2.0], [12.0, 22.0, 1.0]);
        let handle = Cube::new([26, 0], [-1.0, -3.0, -1.0], [2.0, 6.0, 6.0]);

        // plaque w=12 h=22 d=1.
        assert_uv(&plate, Face::Down, [1.0, 13.0, 0.0, 1.0]);
        assert_uv(&plate, Face::Up, [13.0, 25.0, 0.0, 1.0]);
        assert_uv(&plate, Face::West, [0.0, 1.0, 1.0, 23.0]);
        assert_uv(&plate, Face::North, [1.0, 13.0, 1.0, 23.0]);
        assert_uv(&plate, Face::East, [13.0, 14.0, 1.0, 23.0]);
        assert_uv(&plate, Face::South, [14.0, 26.0, 1.0, 23.0]);

        // poignée w=2 h=6 d=6.
        assert_uv(&handle, Face::Down, [32.0, 34.0, 0.0, 6.0]);
        assert_uv(&handle, Face::Up, [34.0, 36.0, 0.0, 6.0]);
        assert_uv(&handle, Face::West, [26.0, 32.0, 6.0, 12.0]);
        assert_uv(&handle, Face::North, [32.0, 34.0, 6.0, 12.0]);
        assert_uv(&handle, Face::East, [34.0, 40.0, 6.0, 12.0]);
        assert_uv(&handle, Face::South, [40.0, 42.0, 6.0, 12.0]);
    }

    fn assert_uv(cube: &Cube, face: Face, expected: [f32; 4]) {
        let (min, max) = cube.face_uv_rect(face, SHIELD_TEX_SIZE);
        let got = [min[0] * 64.0, max[0] * 64.0, min[1] * 64.0, max[1] * 64.0];
        for (a, b) in got.iter().zip(expected.iter()) {
            assert!(
                (a - b).abs() < 1e-4,
                "face {face:?} : {got:?} != {expected:?}"
            );
        }
    }

    /// Les deux textures de base existent réellement dans les assets.
    #[test]
    fn textures_de_base_presentes() {
        for path in [SHIELD_BASE_TEXTURE, SHIELD_NO_PATTERN_TEXTURE] {
            let file = std::path::Path::new("./assets").join(path);
            assert!(file.is_file(), "texture manquante : {}", file.display());
        }
        // Tous les motifs du registre ont leur texture `entity/shield/<nom>.png`.
        for def in crate::container::loom::pattern_def("cre")
            .into_iter()
            .chain(crate::container::loom::pattern_def("b"))
            .chain(crate::container::loom::pattern_def("bo"))
        {
            let path = pattern_texture_path(def.hash).expect("chemin motif");
            let file = std::path::Path::new("./assets").join(&path);
            assert!(file.is_file(), "motif manquant : {}", file.display());
        }
    }

    /// Bouclier uni : poignée + plaque, aucune couche de motif.
    /// Bouclier décoré : les mêmes + base teintée + motifs, sur la plaque 3D.
    #[test]
    fn couches_uni_et_decore() {
        use crate::render::entity::equipment::{ShieldDecoration, ShieldLayer};
        let transform = Matrix4::from_translation(cgmath::vec3(0.0, 0.0, 0.0));

        let plain = layers(transform, None);
        assert_eq!(plain.len(), 2);
        assert_eq!(plain[0].texture_path, SHIELD_NO_PATTERN_TEXTURE);
        assert_eq!(plain[1].texture_path, SHIELD_NO_PATTERN_TEXTURE);
        assert_eq!(plain[0].vertices.len(), 24); // poignée
        assert_eq!(plain[1].vertices.len(), 24); // plaque

        let mut decoration = ShieldDecoration {
            base: 14,
            layers: [None; crate::render::entity::equipment::MAX_SHIELD_PATTERNS],
            count: 1,
        };
        decoration.layers[0] = Some(ShieldLayer {
            hash: "cre",
            color: 15,
        });
        let decorated = layers(transform, Some(&decoration));
        // poignée + plaque + base + creeper.
        assert_eq!(decorated.len(), 4);
        assert_eq!(decorated[0].texture_path, SHIELD_BASE_TEXTURE);
        assert_eq!(decorated[1].texture_path, SHIELD_BASE_TEXTURE);
        assert_eq!(
            decorated[2].texture_path,
            "minecraft/textures/entity/shield/base.png"
        );
        assert_eq!(
            decorated[3].texture_path,
            "minecraft/textures/entity/shield/creeper.png"
        );
        // La base est teintée avec `Base`, le motif avec sa couleur.
        assert_eq!(decorated[2].tint, crate::container::loom::dye_rgb(14));
        assert_eq!(decorated[3].tint, crate::container::loom::dye_rgb(15));
        // Toutes les couches de motif reprennent exactement la plaque.
        assert_eq!(decorated[2].vertices, decorated[1].vertices);
        assert_eq!(decorated[3].vertices, decorated[1].vertices);
        assert_eq!(decorated[2].indices, decorated[1].indices);
    }

    /// Transformation d'une pose donnée : la plaque, centrée en `(-0.5,0.5,0)`
    /// dans `ModelPart`, suit `T·S(1,-1,-1)` comme `BEWLR`.
    #[test]
    fn transformation_pose_donnee() {
        let transform = Matrix4::from_translation(cgmath::vec3(1.0, 2.0, 3.0))
            * Matrix4::from_nonuniform_scale(1.0, -1.0, -1.0);
        let (vertices, _) = render_part("plate", transform).unwrap();
        // Le cube va de (-6,-11,-2) à (6,11,-1) en unités modèle.
        let p =
            transform.transform_point(cgmath::Point3::new(-6.0 / 16.0, -11.0 / 16.0, -2.0 / 16.0));
        assert!((p.x - (1.0 - 6.0 / 16.0)).abs() < 1e-6);
        assert!((p.y - (2.0 + 11.0 / 16.0)).abs() < 1e-6);
        assert!((p.z - (3.0 + 2.0 / 16.0)).abs() < 1e-6);
        assert!(vertices.iter().any(|v| {
            (v.position[0] - p.x).abs() < 1e-6
                && (v.position[1] - p.y).abs() < 1e-6
                && (v.position[2] - p.z).abs() < 1e-6
        }));
        // Aucune coordonnée NaN, UV dans la texture.
        assert!(vertices
            .iter()
            .all(|v| v.uv[0] >= 0.0 && v.uv[0] <= 1.0 && v.uv[1] >= 0.0 && v.uv[1] <= 1.0));
    }

    /// La racine `ShieldModel` rend les deux parties dans l'ordre Vanilla
    /// (`plate` puis `handle` selon l'ordre de création — ici `plate` d'abord).
    #[test]
    fn ordre_des_parties() {
        let model: ModelPart = create_mesh();
        let names: Vec<&str> = model.children.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["plate", "handle"]);
    }
}
