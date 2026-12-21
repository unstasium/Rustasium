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
}
