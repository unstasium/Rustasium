// render/atlas.rs - Texture Atlas pour blocs
use image::{Rgba, RgbaImage};
use std::collections::HashMap;
use std::path::Path;

/// Taille d'une texture de bloc dans l'atlas (Vanilla = 16x16)
pub const BLOCK_TEX_SIZE: u32 = 16;

/// Coordonnées UV normalisées pour une face dans l'atlas
#[derive(Debug, Clone, Copy)]
pub struct UvRect {
    pub u_min: f32,
    pub v_min: f32,
    pub u_max: f32,
    pub v_max: f32,
}

impl UvRect {
    pub fn new(atlas_x: u32, atlas_y: u32, atlas_width: u32, atlas_height: u32) -> Self {
        let u_min = atlas_x as f32 / atlas_width as f32;
        let v_min = atlas_y as f32 / atlas_height as f32;
        let u_max = (atlas_x + BLOCK_TEX_SIZE) as f32 / atlas_width as f32;
        let v_max = (atlas_y + BLOCK_TEX_SIZE) as f32 / atlas_height as f32;
        Self {
            u_min,
            v_min,
            u_max,
            v_max,
        }
    }

    /// Retourne les 4 coins UV pour un quad (dans l'ordre: bottom-left, bottom-right, top-right, top-left)
    /// Si width/height > 1, les UVs sont étendus pour tiling (nécessite sampler Repeat)
    pub fn quad_uvs(&self) -> [[f32; 2]; 4] {
        self.quad_uvs_tiled(1, 1)
    }

    /// Retourne les 4 coins UV pour un quad avec tiling
    /// width/height en nombre de blocs (1 = texture 1x1, 2 = 2x2 blocs, etc.)
    pub fn quad_uvs_tiled(&self, width: u32, height: u32) -> [[f32; 2]; 4] {
        let u_step = self.u_max - self.u_min;
        let v_step = self.v_max - self.v_min;
        [
            [self.u_min, self.v_max + (height - 1) as f32 * v_step], // bottom-left
            [
                self.u_max + (width - 1) as f32 * u_step,
                self.v_max + (height - 1) as f32 * v_step,
            ], // bottom-right
            [self.u_max + (width - 1) as f32 * u_step, self.v_min],  // top-right
            [self.u_min, self.v_min],                                // top-left
        ]
    }
}

/// Texture Atlas - contient toutes les textures de blocs dans une seule texture
pub struct TextureAtlas {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub size: (u32, u32),
    /// Mapping: block_id -> (face_name -> UvRect)
    pub uvs: HashMap<u16, HashMap<String, UvRect>>,
}

impl TextureAtlas {
    /// Crée l'atlas depuis le dossier ./assets/block/
    pub fn from_assets_dir(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets_dir: &Path,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        // Définir les blocs et leurs faces attendues
        let block_faces: HashMap<u16, Vec<(&str, &str)>> = [
            (1, vec![("all", "dirt")]), // Dirt - toutes faces
            (
                2,
                vec![
                    ("top", "grass_block_top"), // Grass - top, side, bottom
                    ("side", "grass_block_side"),
                    ("bottom", "dirt"),
                ],
            ),
            (3, vec![("all", "stone")]), // Stone - toutes faces
            (4, vec![("all", "water")]), // Water - toutes faces
        ]
        .into_iter()
        .collect();

        // Charger toutes les textures uniques nécessaires
        let mut unique_textures: HashMap<&str, RgbaImage> = HashMap::new();
        for (_, faces) in &block_faces {
            for (_, tex_name) in faces {
                if !unique_textures.contains_key(*tex_name) {
                    let path = assets_dir.join(format!("{}.png", tex_name));
                    if path.exists() {
                        let img = image::open(&path)?.to_rgba8();
                        unique_textures.insert(*tex_name, img);
                    } else {
                        // Fallback: générer une texture procédurale
                        unique_textures.insert(*tex_name, generate_fallback_texture(tex_name));
                    }
                }
            }
        }

        // Calculer la taille de l'atlas (grille carrée)
        let tex_count = unique_textures.len() as u32;
        let grid_size = (tex_count as f32).sqrt().ceil() as u32;
        let atlas_width = grid_size * BLOCK_TEX_SIZE;
        let atlas_height = grid_size * BLOCK_TEX_SIZE;

        // Créer l'image atlas
        let mut atlas_img = RgbaImage::new(atlas_width, atlas_height);

        // Remplir l'atlas et construire les UVs
        let mut uvs: HashMap<u16, HashMap<String, UvRect>> = HashMap::new();
        let mut tex_index = 0;

        for (block_id, faces) in &block_faces {
            let mut block_uvs: HashMap<String, UvRect> = HashMap::new();

            for (face_name, tex_name) in faces {
                if let Some(tex_img) = unique_textures.get(*tex_name) {
                    let atlas_x = (tex_index % grid_size) * BLOCK_TEX_SIZE;
                    let atlas_y = (tex_index / grid_size) * BLOCK_TEX_SIZE;

                    // Copier la texture dans l'atlas
                    image::imageops::overlay(
                        &mut atlas_img,
                        tex_img,
                        atlas_x as i64,
                        atlas_y as i64,
                    );

                    // Enregistrer les UVs pour cette face
                    let uv_rect = UvRect::new(atlas_x, atlas_y, atlas_width, atlas_height);
                    block_uvs.insert(face_name.to_string(), uv_rect);
                }
            }

            // Si "all" est défini, appliquer à toutes les faces non définies
            if let Some(all_uv) = block_uvs.get("all").cloned() {
                for face in ["north", "south", "west", "east", "up", "down"] {
                    block_uvs.entry(face.to_string()).or_insert(all_uv);
                }
                block_uvs.remove("all");
            }

            // Pour grass: bottom = dirt si pas défini
            if block_id == &2 && !block_uvs.contains_key("down") {
                if let Some(dirt_uv) = uvs.get(&1).and_then(|m| m.get("north")) {
                    block_uvs.insert("down".to_string(), *dirt_uv);
                }
            }

            uvs.insert(*block_id, block_uvs);
            tex_index += faces.iter().filter(|(f, _)| *f != "all").count() as u32;
        }

        // Créer la texture GPU
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Texture Atlas"),
            size: wgpu::Extent3d {
                width: atlas_width,
                height: atlas_height,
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
            &atlas_img,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * atlas_width),
                rows_per_image: Some(atlas_height),
            },
            wgpu::Extent3d {
                width: atlas_width,
                height: atlas_height,
                depth_or_array_layers: 1,
            },
        );

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Atlas Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        Ok(Self {
            texture,
            view,
            sampler,
            size: (atlas_width, atlas_height),
            uvs,
        })
    }

    /// Récupère les UVs pour un bloc et une face
    pub fn get_uvs(&self, block_id: u16, face: &str) -> UvRect {
        self.uvs
            .get(&block_id)
            .and_then(|faces| faces.get(face))
            .copied()
            .unwrap_or_else(|| {
                // Fallback: première texture de l'atlas
                UvRect::new(0, 0, self.size.0, self.size.1)
            })
    }
}

/// Génère une texture de fallback procédurale
fn generate_fallback_texture(name: &str) -> RgbaImage {
    let mut img = RgbaImage::new(BLOCK_TEX_SIZE, BLOCK_TEX_SIZE);

    let (color1, color2) = match name {
        "dirt" => (Rgba([140, 108, 80, 255]), Rgba([120, 90, 65, 255])),
        "grass_block_top" => (Rgba([100, 160, 55, 255]), Rgba([85, 140, 45, 255])),
        "grass_block_side" => (Rgba([140, 108, 80, 255]), Rgba([100, 160, 55, 255])),
        "stone" => (Rgba([128, 128, 128, 255]), Rgba([112, 112, 112, 255])),
        "water" => (Rgba([64, 164, 223, 180]), Rgba([32, 128, 200, 200])), // Bleu semi-transparent
        _ => (Rgba([255, 0, 255, 255]), Rgba([0, 0, 0, 255])), // Magenta/Noir checkerboard
    };

    for y in 0..BLOCK_TEX_SIZE {
        for x in 0..BLOCK_TEX_SIZE {
            let tile_x = x / 4;
            let tile_y = y / 4;
            let color = if (tile_x + tile_y) % 2 == 0 {
                color1
            } else {
                color2
            };
            img.put_pixel(x, y, color);
        }
    }

    img
}
