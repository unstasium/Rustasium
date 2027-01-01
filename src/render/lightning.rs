// render/lightning.rs — Éclair (`LightningBoltRenderer`, Minecraft Java 1.20.1).
//
// Port fidèle de `net.minecraft.client.renderer.entity.LightningBoltRenderer` :
//   - `RandomSource.create(bolt.seed)` (LegacyRandomSource, graine 64 bits) ;
//   - 8 points de départ (`afloat`/`afloat1`), puis 4 rotations (`j` = 0..3),
//     3 segments (`k` = 0..3) et jusqu'à 8 quads par segment ; chaque quad est
//     doublé/retourné pour être visible des deux côtés ;
//   - couleur constante `(0.45, 0.45, 0.5, 0.3)` et mélange **additif**
//     `SRC_ALPHA / ONE` (`RenderStateShard.LIGHTNING_TRANSPARENCY`) ;
//   - hauteur des segments `j1 * 16` blocs au-dessus du pied de l'éclair.
//
// Le même pipeline sert les rayons de mort de l'Ender Dragon
// (`EnderDragonRenderer.render`, `RenderType.lightning()`, couleur/alpha par
// sommet, `SRC_ALPHA / ONE`) : sommets supplémentaires produits par
// `render/entity/models/ender_dragon.rs::build_death_lightning` et publiés par
// `Renderer::set_dragon_death_rays`.
//
// Écart documenté : en 1.20.1 `RenderType.lightning()` est un format
// `POSITION_COLOR` **sans texture** (le shader `rendertype_lightning` ne
// prélève rien ; `LightningBoltRenderer.getTextureLocation` renvoie l'atlas de
// blocs, ignoré par ce type de rendu). On ne texture donc pas les quads : les
// couleurs/alpha Vanilla suffisent. Aucune ressource `lightning.png` n'existe
// dans les assets 1.20.1 extraits du projet.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::entity::lightning::LightningBolt;
use crate::world::gen::rng::LegacyRandomSource;

/// `LightningBoltRenderer.quad` : couleur des sommets (RGB) et alpha 0.3.
pub const LIGHTNING_RGB: [f32; 3] = [0.45, 0.45, 0.5];
pub const LIGHTNING_ALPHA: f32 = 0.3;

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct LightningVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

impl LightningVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LightningVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// Construit la géométrie de tous les éclairs (`render` de
/// `LightningBoltRenderer`, appliqué à chaque entité).
pub fn build_vertices(bolts: &[LightningBolt]) -> Vec<LightningVertex> {
    let mut out = Vec::with_capacity(bolts.len() * 1344);
    for bolt in bolts {
        build_bolt(bolt, &mut out);
    }
    out
}

fn build_bolt(bolt: &LightningBolt, out: &mut Vec<LightningVertex>) {
    let mut afloat = [0.0f32; 8];
    let mut afloat1 = [0.0f32; 8];
    let mut f = 0.0f32;
    let mut f1 = 0.0f32;
    let mut randomsource = LegacyRandomSource::new(bolt.seed);

    for i in (0..8).rev() {
        afloat[i] = f;
        afloat1[i] = f1;
        f += (randomsource.next_int_bounded(11) - 5) as f32;
        f1 += (randomsource.next_int_bounded(11) - 5) as f32;
    }

    let (bx, by, bz) = (bolt.position.x, bolt.position.y, bolt.position.z);

    for j in 0..4 {
        let mut randomsource1 = LegacyRandomSource::new(bolt.seed);

        for k in 0..3 {
            let mut l = 7usize;
            let mut i1 = 0usize;
            if k > 0 {
                l = 7 - k as usize;
            }
            if k > 0 {
                i1 = l - 2;
            }

            let mut f2 = afloat[l] - f;
            let mut f3 = afloat1[l] - f1;

            let mut j1 = l as i32;
            while j1 >= i1 as i32 {
                let f4 = f2;
                let f5 = f3;
                if k == 0 {
                    f2 += (randomsource1.next_int_bounded(11) - 5) as f32;
                    f3 += (randomsource1.next_int_bounded(11) - 5) as f32;
                } else {
                    f2 += (randomsource1.next_int_bounded(31) - 15) as f32;
                    f3 += (randomsource1.next_int_bounded(31) - 15) as f32;
                }

                let f10 = 0.1f32 + j as f32 * 0.2;
                let f10 = if k == 0 {
                    f10 * (j1 as f32 * 0.1 + 1.0)
                } else {
                    f10
                };
                let f11 = 0.1f32 + j as f32 * 0.2;
                let f11 = if k == 0 {
                    f11 * ((j1 as f32 - 1.0) * 0.1 + 1.0)
                } else {
                    f11
                };

                // Les 4 appels `quad(...)` Vanilla, avec leurs booléens exacts
                // (côté bas/haut de chaque extrémité du segment).
                for (b0, b1, b2, b3) in [
                    (false, false, true, false),
                    (true, false, true, true),
                    (true, true, false, true),
                    (false, true, false, false),
                ] {
                    push_quad(
                        out, bx, by, bz, f2, f3, j1, f4, f5, f11, f10, b0, b1, b2, b3,
                    );
                }

                j1 -= 1;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_quad(
    out: &mut Vec<LightningVertex>,
    bx: f32,
    by: f32,
    bz: f32,
    x0: f32,
    z0: f32,
    y: i32,
    x1: f32,
    z1: f32,
    r_bottom: f32,
    r_top: f32,
    b0: bool,
    b1: bool,
    b2: bool,
    b3: bool,
) {
    let color = [
        LIGHTNING_RGB[0],
        LIGHTNING_RGB[1],
        LIGHTNING_RGB[2],
        LIGHTNING_ALPHA,
    ];
    // `quad(Matrix4f, ..., f2, f3, j1, f4, f5, ..., f10, f11, b0..b3)` :
    // le bas du segment utilise f11 (`r_bottom`), le haut f10 (`r_top`).
    let v = |x: f32, z: f32, y: f32, r: f32, bx_flag: bool, bz_flag: bool| LightningVertex {
        position: [
            bx + x + if bx_flag { r } else { -r },
            by + y,
            bz + z + if bz_flag { r } else { -r },
        ],
        color,
    };
    let a = v(x0, z0, (y * 16) as f32, r_bottom, b0, b1);
    let b = v(x1, z1, ((y + 1) * 16) as f32, r_top, b0, b1);
    let c = v(x1, z1, ((y + 1) * 16) as f32, r_top, b2, b3);
    let d = v(x0, z0, (y * 16) as f32, r_bottom, b2, b3);
    // `PrimitiveTopology::TriangleList` : deux triangles par quad.
    out.extend_from_slice(&[a, b, c, a, c, d]);
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct LightningUniforms {
    mvp: [[f32; 4]; 4],
}

pub struct LightningRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    vertex_count: u32,
    bolts: Vec<LightningBolt>,
    /// Sommets `RenderType.lightning()` des dragons en mort (espace monde).
    dragon_rays: Vec<LightningVertex>,
}

impl LightningRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Lightning Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lightning.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Lightning Bind Group Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<LightningUniforms>() as u64,
                    ),
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Lightning Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Lightning UBO"),
            size: std::mem::size_of::<LightningUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Lightning Bind Group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Lightning Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[LightningVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // `LIGHTNING_TRANSPARENCY` : SRC_ALPHA, ONE (additif).
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                // `RenderType.lightning` ne désactive pas le culling, mais les
                // quads sont déjà dessinés dans les deux sens ; `None` évite
                // qu'un enroulement dégénéré fasse disparaître un éclair.
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `COLOR_DEPTH_WRITE` : l'éclair écrit la profondeur.
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let vertex_capacity = 4096;
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Lightning Vertex Buffer"),
            size: (vertex_capacity * std::mem::size_of::<LightningVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bind_group,
            uniform_buffer,
            vertex_buffer,
            vertex_capacity,
            vertex_count: 0,
            bolts: Vec::new(),
            dragon_rays: Vec::new(),
        }
    }

    /// Copie les éclairs actifs pour la frame (`LevelRenderer` itère
    /// `level.entitiesForRendering()`).
    pub fn set_bolts(&mut self, bolts: &[LightningBolt]) {
        self.bolts.clear();
        self.bolts.extend_from_slice(bolts);
    }

    /// Nombre d'éclairs de la dernière frame (diagnostic/tests).
    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    /// Publie les rayons de mort des dragons (`EnderDragonRenderer`,
    /// `RenderType.lightning()`), en espace monde. Vide hors des dragons en
    /// `tickDeath`.
    pub fn set_dragon_rays(&mut self, rays: &[LightningVertex]) {
        self.dragon_rays.clear();
        self.dragon_rays.extend_from_slice(rays);
    }

    /// Nombre de sommets de rayons de dragon (diagnostic/tests).
    pub fn dragon_ray_count(&self) -> usize {
        self.dragon_rays.len()
    }

    /// Reconstruit la géométrie et upload les uniforms avant les passes.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mvp: &[[f32; 4]; 4]) {
        let mut vertices = build_vertices(&self.bolts);
        if !self.dragon_rays.is_empty() {
            vertices.extend_from_slice(&self.dragon_rays);
        }
        self.vertex_count = vertices.len() as u32;
        if vertices.is_empty() {
            return;
        }
        if vertices.len() > self.vertex_capacity {
            self.vertex_capacity = vertices.len().next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Lightning Vertex Buffer"),
                size: (self.vertex_capacity * std::mem::size_of::<LightningVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&LightningUniforms {
            mvp: *mvp,
        }));
        queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&vertices));
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.vertex_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..self.vertex_count, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::Vector3;

    fn bolt(seed: i64) -> LightningBolt {
        LightningBolt {
            position: Vector3::new(0.0, 64.0, 0.0),
            life: 2,
            seed,
            flashes: 2,
            visual_only: false,
            blocks_set_on_fire: 0,
            hit_done: false,
        }
    }

    #[test]
    fn geometrie_deterministe_pour_une_graine() {
        let a = build_vertices(&[bolt(123456789)]);
        let b = build_vertices(&[bolt(123456789)]);
        assert_eq!(a, b, "même graine → mêmes quads");
        assert_eq!(a.len() % 6, 0, "deux triangles par quad");
        // 4 rotations × (8 + 3 + 3) segments × 4 quads Vanilla × 6 sommets.
        assert_eq!(a.len(), 4 * 14 * 4 * 6);
    }

    #[test]
    fn graines_differentes_geometries_differentes() {
        let a = build_vertices(&[bolt(1)]);
        let b = build_vertices(&[bolt(2)]);
        assert_ne!(a, b);
    }

    #[test]
    fn aucune_entite_aucune_geometrie() {
        assert!(build_vertices(&[]).is_empty());
    }
}
