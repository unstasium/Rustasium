// render/entity/texture.rs - Textures des modèles d'entités (une par famille).
use super::ModelKind;
use std::path::Path;

/// Sampler des textures d'entités : « nearest » (pixel-art Vanilla) et
/// `ClampToEdge` (les UV des modèles restent dans la texture), partagé par
/// toutes les familles.
pub fn create_entity_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Entity Sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    })
}

/// Sampler `Repeat` des couches « énergie swirl » (`TextureMat` décale les UV
/// au-delà de `[0,1]` ; Vanilla échantillonne en `GL_REPEAT`).
pub fn create_entity_swirl_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Entity Energy Swirl Sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    })
}

/// Crée la texture d'un modèle depuis `assets/<texture_path>`.
///
/// Format `Rgba8UnormSrgb` (comme l'atlas principal). Si le PNG est absent,
/// repli documenté : texture unie à `ModelKind::fallback_color`, jamais de
/// panic. Si la taille diffère de celle du `LayerDefinition` (`models::tex_size`),
/// l'image est redimensionnée au plus proche pour que les UV restent justes.
pub fn create_entity_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets_root: &Path,
    kind: ModelKind,
) -> wgpu::Texture {
    let [width, height] = super::models::tex_size(kind);
    let path = assets_root.join(kind.texture_path());

    let image = match image::open(&path) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            if rgba.dimensions() != (width, height) {
                crate::vlog!(
                    "[ENTITÉ] {} : {}x{} au lieu de {}x{} → redimensionnement",
                    path.display(),
                    rgba.width(),
                    rgba.height(),
                    width,
                    height
                );
                image::imageops::resize(&rgba, width, height, image::imageops::FilterType::Nearest)
            } else {
                rgba
            }
        }
        Err(_) => {
            crate::vlog!(
                "[ENTITÉ] {} introuvable : repli couleur unie {:?}",
                path.display(),
                kind.fallback_color()
            );
            image::RgbaImage::from_pixel(width, height, image::Rgba(kind.fallback_color()))
        }
    };

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&format!("Entity Texture {:?}", kind)),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        image.as_raw(),
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(4 * width),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    texture
}

/// Charge l'image d'une couche d'entité (variante, armure, profession…) sans
/// connaître sa taille à l'avance. Un PNG absent ne panique jamais : repli
/// documenté sur une texture unie 16×16 de `fallback`.
pub fn load_entity_texture_image(
    assets_root: &Path,
    texture_path: &str,
    fallback: [u8; 4],
) -> image::RgbaImage {
    // `micromine` : les textures d'ornementation d'armure (`armor_trims.json`)
    // ne sont pas des PNG du paquet : `PalettedPermutations` les compose à
    // partir du masque du motif et de la palette du matériau.
    if let Some(spec) = parse_trim_texture_path(texture_path) {
        if let Some(image) = load_trim_texture_image(assets_root, spec) {
            return image;
        }
        crate::vlog!(
            "[ENTITÉ] {} : masque/palette d'ornementation introuvable → transparent",
            texture_path
        );
        return image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 0]));
    }
    let path = assets_root.join(texture_path);
    match image::open(&path) {
        Ok(img) => img.to_rgba8(),
        Err(_) => {
            crate::vlog!(
                "[ENTITÉ] {} introuvable : repli couleur unie {:?}",
                path.display(),
                fallback
            );
            image::RgbaImage::from_pixel(16, 16, image::Rgba(fallback))
        }
    }
}

/// Paramètres d'une texture d'ornementation synthétique
/// (`trims/models/armor/<pattern>[_leggings]_<suffix>.png`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimTextureSpec {
    pub pattern: &'static str,
    pub leggings: bool,
    pub palette_suffix: &'static str,
}

/// Suffixes de palettes `color_palettes` (les variantes `*_darker` d'abord
/// pour que `diamond_darker` ne soit pas confondu avec `diamond`).
const TRIM_PALETTE_SUFFIXES: [&str; 14] = [
    "netherite_darker",
    "diamond_darker",
    "gold_darker",
    "iron_darker",
    "netherite",
    "diamond",
    "redstone",
    "amethyst",
    "emerald",
    "quartz",
    "copper",
    "gold",
    "iron",
    "lapis",
];

/// Reconnaît un chemin de texture d'ornementation synthétique.
pub fn parse_trim_texture_path(path: &str) -> Option<TrimTextureSpec> {
    const PREFIX: &str = "minecraft/textures/trims/models/armor/";
    let file = path.strip_prefix(PREFIX)?.strip_suffix(".png")?;
    let (body, leggings) = match file.split_once("_leggings_") {
        Some((body, suffix)) => (body, Some(suffix)),
        None => (file, None),
    };
    let suffix = if let Some(suffix) = leggings {
        TRIM_PALETTE_SUFFIXES.iter().copied().find(|s| *s == suffix)?
    } else {
        TRIM_PALETTE_SUFFIXES
            .iter()
            .copied()
            .find(|s| file.len() > s.len() + 1 && file.ends_with(&format!("_{s}")))?
    };
    let pattern_name = if leggings.is_some() {
        body
    } else {
        body.strip_suffix(&format!("_{suffix}"))?
    };
    let pattern = crate::render::entity::equipment::TRIM_PATTERN_ASSETS
        .iter()
        .copied()
        .find(|p| *p == pattern_name)?;
    Some(TrimTextureSpec {
        pattern,
        leggings: leggings.is_some(),
        palette_suffix: suffix,
    })
}

/// Applique une permutation de palette (`PalettedPermutations.createPaletteMapping`) :
/// chaque pixel non transparent dont le RGB correspond à une entrée de `key`
/// prend le RGB de `target` au même index ; l'alpha est multiplié par celui
/// de la cible (`k * j1 / 255`), les pixels transparents restent inchangés.
pub fn apply_palette_permutation(
    base: &image::RgbaImage,
    key_palette: &image::RgbaImage,
    target_palette: &image::RgbaImage,
) -> Option<image::RgbaImage> {
    let key_pixels: Vec<[u8; 4]> = key_palette.pixels().map(|p| p.0).collect();
    let target_pixels: Vec<[u8; 4]> = target_palette.pixels().map(|p| p.0).collect();
    if key_pixels.len() != target_pixels.len() {
        return None;
    }
    let mut map = std::collections::HashMap::new();
    for (k, t) in key_pixels.iter().zip(target_pixels.iter()) {
        if k[3] != 0 {
            map.insert([k[0], k[1], k[2]], *t);
        }
    }
    let mut out = image::RgbaImage::new(base.width(), base.height());
    for (x, y, pixel) in base.enumerate_pixels() {
        let src = pixel.0;
        let mapped = if src[3] == 0 {
            src
        } else {
            match map.get(&[src[0], src[1], src[2]]) {
                Some(t) => [
                    t[0],
                    t[1],
                    t[2],
                    ((src[3] as u32 * t[3] as u32) / 255) as u8,
                ],
                None => src,
            }
        };
        out.put_pixel(x, y, image::Rgba(mapped));
    }
    Some(out)
}

/// Compose la texture d'ornementation réelle depuis
/// `assets/minecraft/textures/trims/models/armor/` et `color_palettes/`.
pub fn load_trim_texture_image(
    assets_root: &Path,
    spec: TrimTextureSpec,
) -> Option<image::RgbaImage> {
    let mask_name = if spec.leggings {
        format!("{}_leggings.png", spec.pattern)
    } else {
        format!("{}.png", spec.pattern)
    };
    let textures = assets_root.join("minecraft/textures/trims");
    let base = image::open(textures.join("models/armor").join(&mask_name))
        .ok()?
        .to_rgba8();
    let key = image::open(textures.join("color_palettes/trim_palette.png"))
        .ok()?
        .to_rgba8();
    let target = image::open(
        textures
            .join("color_palettes")
            .join(format!("{}.png", spec.palette_suffix)),
    )
    .ok()?
    .to_rgba8();
    apply_palette_permutation(&base, &key, &target)
}

/// Crée une texture GPU pour un chemin de couche arbitraire (variantes,
/// overlays, armures, objets tenus hors atlas). La taille est celle du PNG
/// (les UV Vanilla sont normalisés) ; un PNG absent utilise le repli 16×16.
pub fn create_entity_texture_path(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets_root: &Path,
    texture_path: &str,
    fallback: [u8; 4],
) -> wgpu::Texture {
    let image = load_entity_texture_image(assets_root, texture_path, fallback);
    let width = image.width().max(1);
    let height = image.height().max(1);

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&format!("Entity Layer Texture {}", texture_path)),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        image.as_raw(),
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(4 * width),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chaque famille a bien sa texture Vanilla dans `assets/` (chemin exact de
    /// la consigne : zombie/, skeleton/, creeper/, cow/, pig/, sheep/).
    #[test]
    fn textures_vanilla_presentes() {
        let root = Path::new("./assets");
        for kind in ModelKind::ALL {
            let path = root.join(kind.texture_path());
            assert!(path.is_file(), "texture manquante : {}", path.display());
        }
    }

    /// Un chemin absent renvoie le repli unié documenté, sans panic (les
    /// variantes/armures peuvent manquer dans un pack de ressources partiel).
    #[test]
    fn texture_absente_repli_sans_panic() {
        let img = load_entity_texture_image(
            Path::new("./assets_inexistant"),
            "minecraft/textures/entity/absente.png",
            [10, 20, 30, 255],
        );
        assert_eq!(img.dimensions(), (16, 16));
        assert_eq!(img.get_pixel(0, 0).0, [10, 20, 30, 255]);
    }
    /// `PalettedPermutations` : permutation exacte des couleurs du masque et
    /// multiplication d'alpha ; les pixels transparents restent transparents.
    #[test]
    fn permutation_palette_ornementation() {
        let mut base = image::RgbaImage::new(3, 1);
        base.put_pixel(0, 0, image::Rgba([224, 224, 224, 255]));
        base.put_pixel(1, 0, image::Rgba([0, 0, 0, 128]));
        base.put_pixel(2, 0, image::Rgba([1, 2, 3, 0]));
        let mut key = image::RgbaImage::new(2, 1);
        key.put_pixel(0, 0, image::Rgba([224, 224, 224, 255]));
        key.put_pixel(1, 0, image::Rgba([0, 0, 0, 255]));
        let mut target = image::RgbaImage::new(2, 1);
        target.put_pixel(0, 0, image::Rgba([255, 253, 144, 255]));
        target.put_pixel(1, 0, image::Rgba([10, 20, 30, 255]));
        let out = apply_palette_permutation(&base, &key, &target).unwrap();
        assert_eq!(out.get_pixel(0, 0).0, [255, 253, 144, 255]);
        assert_eq!(out.get_pixel(1, 0).0, [10, 20, 30, 128]);
        assert_eq!(out.get_pixel(2, 0).0, [1, 2, 3, 0]);
        // Tailles de palette différentes : `None` (Java lève une erreur).
        let short = image::RgbaImage::new(1, 1);
        assert!(apply_palette_permutation(&base, &key, &short).is_none());
    }

    /// Chemins synthétiques : `coast_gold` (plastron/casque/bottes) et
    /// `coast_leggings_gold_darker` ; un chemin ordinaire n'est pas intercepté.
    #[test]
    fn chemins_textures_ornementation() {
        let spec = parse_trim_texture_path(
            "minecraft/textures/trims/models/armor/coast_gold.png",
        )
        .unwrap();
        assert_eq!(spec.pattern, "coast");
        assert!(!spec.leggings);
        assert_eq!(spec.palette_suffix, "gold");
        let spec = parse_trim_texture_path(
            "minecraft/textures/trims/models/armor/coast_leggings_gold_darker.png",
        )
        .unwrap();
        assert!(spec.leggings);
        assert_eq!(spec.palette_suffix, "gold_darker");
        assert!(parse_trim_texture_path(
            "minecraft/textures/models/armor/diamond_layer_1.png"
        )
        .is_none());
        assert!(parse_trim_texture_path(
            "minecraft/textures/trims/models/armor/coast.png"
        )
        .is_none());
        let root = Path::new("./assets");
        if root.join("minecraft/textures/trims/models/armor/coast.png").is_file() {
            let img = load_trim_texture_image(
                root,
                parse_trim_texture_path(
                    "minecraft/textures/trims/models/armor/coast_gold.png",
                )
                .unwrap(),
            )
            .expect("masque + palette");
            assert_eq!(img.dimensions(), (64, 32));
            // Un pixel opaque du masque est recoloré avec la palette or.
            assert!(img.pixels().any(|p| p.0[3] > 0));
        }
    }
}
