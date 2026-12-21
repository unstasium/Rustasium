// render/panorama.rs - Fond cubemap du menu principal.
//
// **Port direct de `CubeMap.render` (1.20.1)** : les 6 PNG `panorama_k.png` sont
// chargés tels quels (1024×1024, aucun flou — Vanilla n'en applique pas) dans un
// tableau de textures 2D, puis rendus comme 6 quads avec les **positions et UV
// exacts du MCP** :
//   k=0 +Z, 1 +X, 2 -Z, 3 -X, 4 -Y, 5 +Y.
// La caméra applique `P(85°) · Rx(180°) · T(δx,δy,0) · Rx(10°) · Ry(-spin)`,
// soit exactement `CubeMap.render` (inclinaison 10° vers le haut, lacet -spin).
//
// Toute face manquante/illisible est remplacée par une face unie (98,111,113) :
// le panorama ne panique jamais.

use cgmath::{perspective, vec3, Deg, Matrix4, SquareMatrix};
use image::{imageops::FilterType, RgbaImage};
use std::path::{Path, PathBuf};

/// Taille (carrée) de chaque face. Les panoramas Vanilla sont en 1024×1024.
const FACE_SIZE: u32 = 1024;

/// Couleur de repli si une face est introuvable (gris-bleu brumeux).
const FALLBACK_COLOR: [u8; 4] = [98, 111, 113, 255];

/// Inclinaison constante passée à `CubeMap.render` par `PanoramaRenderer`.
const PANORAMA_TILT_DEG: f32 = 10.0;

/// `PanoramaRenderer.render` : `spin = wrap(spin + f·0.1, 360)` par frame, où
/// `f = partialTick · panoramaSpeed`. La somme des `partialTick` sur une
/// seconde vaut 20 × 0.5 = 10 à 60 FPS, soit **3°/s**. La formule Vanilla
/// dépend du framerate ; on la normalise en temps pour que le menu tourne à
/// la même vitesse perçue quel que soit le rafraîchissement.
const PANORAMA_SPIN_DEG_PER_SEC: f32 = 3.0;

/// Uniform : matrice modèle-vue-projection (WebGPU, z dans 0..1).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct PanoramaUniforms {
    mvp: [[f32; 4]; 4],
}

/// Un sommet de face (`CubeMap.render` : position cube + UV + couche).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct PanVertex {
    position: [f32; 3],
    uv: [f32; 2],
    layer: f32,
}

impl PanVertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        use wgpu::{VertexAttribute, VertexBufferLayout, VertexFormat, VertexStepMode};
        VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: VertexStepMode::Vertex,
            attributes: &[
                VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: VertexFormat::Float32x3,
                },
                VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: VertexFormat::Float32x2,
                },
                VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: VertexFormat::Float32,
                },
            ],
        }
    }
}

/// Sommets/indices des 6 quads, dans l'ordre exact de `CubeMap.render`.
fn face_geometry() -> (Vec<PanVertex>, Vec<u32>) {
    // (position, uv) de chaque face, k = 0..5.
    let quads: [[([f32; 3], [f32; 2]); 4]; 6] = [
        // k=0, +Z
        [
            ([-1.0, -1.0, 1.0], [0.0, 0.0]),
            ([-1.0, 1.0, 1.0], [0.0, 1.0]),
            ([1.0, 1.0, 1.0], [1.0, 1.0]),
            ([1.0, -1.0, 1.0], [1.0, 0.0]),
        ],
        // k=1, +X
        [
            ([1.0, -1.0, 1.0], [0.0, 0.0]),
            ([1.0, 1.0, 1.0], [0.0, 1.0]),
            ([1.0, 1.0, -1.0], [1.0, 1.0]),
            ([1.0, -1.0, -1.0], [1.0, 0.0]),
        ],
        // k=2, -Z
        [
            ([1.0, -1.0, -1.0], [0.0, 0.0]),
            ([1.0, 1.0, -1.0], [0.0, 1.0]),
            ([-1.0, 1.0, -1.0], [1.0, 1.0]),
            ([-1.0, -1.0, -1.0], [1.0, 0.0]),
        ],
        // k=3, -X
        [
            ([-1.0, -1.0, -1.0], [0.0, 0.0]),
            ([-1.0, 1.0, -1.0], [0.0, 1.0]),
            ([-1.0, 1.0, 1.0], [1.0, 1.0]),
            ([-1.0, -1.0, 1.0], [1.0, 0.0]),
        ],
        // k=4, -Y
        [
            ([-1.0, -1.0, -1.0], [0.0, 0.0]),
            ([-1.0, -1.0, 1.0], [0.0, 1.0]),
            ([1.0, -1.0, 1.0], [1.0, 1.0]),
            ([1.0, -1.0, -1.0], [1.0, 0.0]),
        ],
        // k=5, +Y
        [
            ([-1.0, 1.0, 1.0], [0.0, 0.0]),
            ([-1.0, 1.0, -1.0], [0.0, 1.0]),
            ([1.0, 1.0, -1.0], [1.0, 1.0]),
            ([1.0, 1.0, 1.0], [1.0, 0.0]),
        ],
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (layer, quad) in quads.iter().enumerate() {
        let base = vertices.len() as u32;
        for (pos, uv) in quad {
            vertices.push(PanVertex {
                position: *pos,
                uv: *uv,
                layer: layer as f32,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (vertices, indices)
}

/// Remap de la profondeur OpenGL (-1..1) vers WebGPU (0..1) :
/// `z' = 0.5·z + 0.5·w`.
fn to_wgpu_depth() -> Matrix4<f32> {
    Matrix4::new(
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 0.5, 0.0, //
        0.0, 0.0, 0.5, 1.0,
    )
}

/// `P · Rx(180°) · T(δx,δy,0) · Rx(10°) · Ry(-spin)` (matrices du MCP).
fn panorama_mvp(aspect: f32, spin_deg: f32, dx: f32, dy: f32) -> Matrix4<f32> {
    let proj = to_wgpu_depth() * perspective(Deg(85.0), aspect.max(0.01), 0.05, 10.0);
    let flip = Matrix4::from_angle_x(Deg(180.0));
    let translate = Matrix4::from_translation(vec3(dx, dy, 0.0));
    let tilt = Matrix4::from_angle_x(Deg(PANORAMA_TILT_DEG));
    let spin = Matrix4::from_angle_y(Deg(-spin_deg));
    proj * flip * translate * tilt * spin
}

/// Fond du menu principal : 6 faces + pipeline dédié.
pub struct Panorama {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    /// Vue tableau 2D des 6 faces (conservée pour la ressource GPU).
    #[allow(dead_code)]
    view: wgpu::TextureView,
    /// Temps accumulé (secondes), sert à reconstituer la fraction de tick.
    time: f32,
    /// `PanoramaRenderer.spin` (degrés, cumulé frame par frame).
    spin: f32,
}

impl Panorama {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        use wgpu::util::DeviceExt;

        let faces: Vec<RgbaImage> = (0..6).map(load_face).collect();

        // Texture 2D à 6 couches (`panorama_0..5`, ordre k du MCP).
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Panorama Faces"),
            size: wgpu::Extent3d {
                width: FACE_SIZE,
                height: FACE_SIZE,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (i, face) in faces.iter().enumerate() {
            queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: i as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                face.as_raw(),
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * FACE_SIZE),
                    rows_per_image: Some(FACE_SIZE),
                },
                wgpu::Extent3d {
                    width: FACE_SIZE,
                    height: FACE_SIZE,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Panorama Array View"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        // Vanilla : filtrage par défaut de `TextureManager` (linéaire), clamp.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Panorama Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Panorama Uniform Buffer"),
            contents: bytemuck::bytes_of(&PanoramaUniforms {
                mvp: Matrix4::identity().into(),
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Panorama Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<PanoramaUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Panorama Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Panorama Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Panorama Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("panorama.wgsl").into()),
        });

        let (vertices, indices) = face_geometry();
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Panorama Vertex Buffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Panorama Index Buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Panorama Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[PanVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Vanilla : `RenderSystem.enableBlend()` (alpha normal).
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                // `RenderSystem.disableCull()`.
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            // Passe de fond : depth attachment présent mais jamais écrit/testé
            // (`depthMask(false)`).
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        Self {
            pipeline,
            bind_group,
            uniform_buffer,
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            view,
            time: 0.0,
            spin: 0.0,
        }
    }

    /// Avance le temps et met à jour la matrice de la caméra.
    pub fn update(&mut self, queue: &wgpu::Queue, dt: f32, aspect: f32) {
        self.time += dt;
        // 3°/s = vitesse Vanilla à 60 FPS (cf. constante ci-dessus).
        self.spin = (self.spin + dt * PANORAMA_SPIN_DEG_PER_SEC).rem_euclid(360.0);
        let spin = self.spin;
        // `PanoramaRenderer.render` utilise 4 passes `j = 0..3` avec de minuscules
        // translations et alpha 255/(j+1) : ce dithering sert au fondu du titre.
        // Sans fondu dans ce port, une seule passe pleine opacité suffit ; la
        // position/rotation reste identique au MCP.
        let mvp = panorama_mvp(aspect, spin, 0.0, 0.0);
        queue.write_buffer(
            &self.uniform_buffer,
            0,
            bytemuck::bytes_of(&PanoramaUniforms { mvp: mvp.into() }),
        );
    }

    /// Dessine les 6 faces dans la passe de fond.
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

/// Face de repli : carré uni de couleur `FALLBACK_COLOR`.
fn fallback_face() -> RgbaImage {
    RgbaImage::from_pixel(FACE_SIZE, FACE_SIZE, image::Rgba(FALLBACK_COLOR))
}

/// Une image est un placeholder 1×1 factice (faces panorama du JAR 1.20.1)
/// quand ses deux dimensions tiennent dans 16 px.
fn placeholder_too_small(width: u32, height: u32) -> bool {
    width <= 16 && height <= 16
}

/// Charge une face depuis un chemin donné et la redimensionne en 1024×1024 si
/// besoin ; un fichier absent/illisible ou un placeholder 1×1 renvoie la face
/// de repli.
fn load_face_from(path: &Path, index: usize) -> RgbaImage {
    let mut img = match image::open(path) {
        Ok(img) => {
            let (w, h) = (img.width(), img.height());
            if placeholder_too_small(w, h) {
                eprintln!(
                    "[PANORAMA] fichier factice (placeholder {w}×{h}) ignoré : {} — fond uni de repli",
                    path.display()
                );
                return fallback_face();
            }
            img.to_rgba8()
        }
        Err(err) => {
            eprintln!(
                "[PANORAMA] fichier manquant : {} (face {index}, {err}) — fond uni de repli",
                path.display()
            );
            return fallback_face();
        }
    };
    if img.width() != FACE_SIZE || img.height() != FACE_SIZE {
        img = image::imageops::resize(&img, FACE_SIZE, FACE_SIZE, FilterType::Triangle);
    }
    img
}

/// Charge `panorama_<index>.png` et le redimensionne en 1024×1024 si besoin.
fn load_face(index: usize) -> RgbaImage {
    let path = PathBuf::from(format!(
        "./assets/minecraft/textures/gui/title/background/panorama_{}.png",
        index
    ));
    load_face_from(&path, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_face_has_expected_color() {
        let face = fallback_face();
        assert_eq!(face.dimensions(), (FACE_SIZE, FACE_SIZE));
        assert_eq!(face.get_pixel(0, 0).0, FALLBACK_COLOR);
    }

    /// Géométrie : 6 quads, 24 sommets, 36 indices, une couche par face.
    #[test]
    fn geometrie_six_faces() {
        let (v, i) = face_geometry();
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 36);
        for face in 0..6 {
            assert!(v[face * 4..face * 4 + 4]
                .iter()
                .all(|vert| (vert.layer - face as f32).abs() < 1e-6));
        }
        // k=0 (+Z) : UV MCP (0,0) en bas-gauche, (1,1) en haut-droite.
        assert_eq!(v[0].uv, [0.0, 0.0]);
        assert_eq!(v[0].position, [-1.0, -1.0, 1.0]);
        assert_eq!(v[2].uv, [1.0, 1.0]);
        assert_eq!(v[2].position, [1.0, 1.0, 1.0]);
    }

    /// À `spin = 0`, la face +Z est **au-dessus** du centre (le rayon MCP pointe
    /// vers +Y : `Rx(180°)·Rx(10°)·(0,0,1) = (0, sin10°, -cos10°)`).
    #[test]
    fn matrice_mcp_incline_vers_le_haut() {
        let m = panorama_mvp(1.0, 0.0, 0.0, 0.0);
        let p = m * cgmath::vec4(0.0, 0.0, 1.0, 1.0);
        assert!(p.w > 0.0);
        assert!(p.y / p.w > 0.0, "face +Z au-dessus du centre : {p:?}");
    }

    fn write_test_png(tag: &str, width: u32, height: u32, color: [u8; 4]) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "mcrs-panorama-{tag}-{}.png",
            std::process::id()
        ));
        let img = RgbaImage::from_pixel(width, height, image::Rgba(color));
        img.save(&path).expect("écriture PNG temporaire");
        path
    }

    #[test]
    fn placeholder_too_small_detects_tiny_images() {
        assert!(placeholder_too_small(1, 1));
        assert!(placeholder_too_small(16, 16));
        assert!(!placeholder_too_small(17, 17));
        assert!(!placeholder_too_small(1024, 1024));
    }

    #[test]
    fn load_face_from_ignores_placeholder_png() {
        let path = write_test_png("placeholder", 1, 1, [255, 0, 0, 255]);
        let face = load_face_from(&path, 0);
        assert_eq!(face.dimensions(), (FACE_SIZE, FACE_SIZE));
        assert_eq!(face.get_pixel(0, 0).0, FALLBACK_COLOR);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn load_face_from_loads_valid_panorama() {
        let path = write_test_png("valid", 1024, 1024, [10, 20, 30, 255]);
        let face = load_face_from(&path, 1);
        assert_eq!(face.dimensions(), (FACE_SIZE, FACE_SIZE));
        assert_eq!(face.get_pixel(0, 0).0, [10, 20, 30, 255]);
        let _ = std::fs::remove_file(&path);

        // > 16×16 mais pas 1024×1024 : redimensionné (pas de repli).
        let small_valid = write_test_png("valid-small", 32, 32, [40, 50, 60, 255]);
        let face = load_face_from(&small_valid, 2);
        assert_eq!(face.dimensions(), (FACE_SIZE, FACE_SIZE));
        assert_eq!(
            face.get_pixel(FACE_SIZE / 2, FACE_SIZE / 2).0,
            [40, 50, 60, 255]
        );
        let _ = std::fs::remove_file(small_valid);
    }
}
