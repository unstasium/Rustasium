// render/shadows.rs - Ombres portées des entités (`misc/shadow.png`).
//
// Portage fidèle de `EntityRenderDispatcher.renderShadow` /
// `renderBlockShadow` (1.20.1) :
//   · atténuation par distance à la caméra :
//     `f = (1 - d²/256) * shadowStrength` (0 = aucune ombre) ;
//   · rayon `shadowRadius` du renderer (table `mob_shadow_radius`), réduit de
//     moitié pour un bébé (`Mob.isBaby()`) ;
//   · une ombre par **colonne de blocs** dans un disque de rayon `r` et sur
//     les couches `floor(y - min(f/0.5, r))..=floor(y)` : bloc du dessous en
//     collision pleine (`isCollisionShapeFullBlock` approché par
//     `is_full_cube`), lumière locale > 3
//     (`max(blockLight, skyLight - skyDarken)`), atténuation verticale
//     `f2 = f - (y - couche) * 0.5` ;
//   · alpha du sommet = `clamp(f2 * 0.5 * brightness, 0, 1)` où `brightness`
//     est `LightTexture.getBrightness(ambientLight, rawBrightness)` ;
//   · UV projetées autour de l'entité : `-Δ/(2r) + 0.5`, quad au sommet du
//     bloc (y de la couche, X/Z du bloc entier), couleur noire × alpha.
//
// La géométrie est construite sur CPU en espace monde par
// [`build_shadow_quads`] : les cellules de tous les casters sont regroupées
// par chunk (`World::shadow_cells_world_batch`, un verrou de chunk par chunk
// au lieu d'un par cellule) et le prédicat de bloc d'ombre lit une table
// dense par état (`SHADOW_STATE_TABLE`), puis le tout est uploadé dans un
// unique draw indexé.
// Écart documenté : le `RenderShape.INVISIBLE` de quelques blocs pleins sans
// rendu (barrière, structure void, lumière) est filtré par nom ; l'ordre des
// blocs suit z → x → y comme la boucle Java.

use std::sync::OnceLock;

/// `EntityRenderDispatcher` : portée de base de l'atténuation (`d² < 256`).
pub const SHADOW_DISTANCE_SQR: f32 = 256.0;
/// `EntityRenderer.shadowStrength` par défaut.
pub const DEFAULT_SHADOW_STRENGTH: f32 = 1.0;

/// Une entité projetant une ombre (position des pieds interpolée).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowCaster {
    /// Pieds de l'entité en espace monde (`Entity.getPosition(partialTick)`).
    pub position: [f32; 3],
    /// `EntityRenderer.shadowRadius` (0 = pas d'ombre).
    pub radius: f32,
    /// `Mob.isBaby()` : le rayon est réduit de moitié dans `renderShadow`.
    pub baby: bool,
    /// `EntityRenderer.shadowStrength` (1.0 par défaut, 0.75 items/orbes).
    pub strength: f32,
}

/// Un quad d'ombre (4 sommets monde, UV et alpha Vanilla).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowQuad {
    /// Sommets dans l'ordre de `renderBlockShadow` : (x0,z0), (x0,z1),
    /// (x1,z1), (x1,z0), tous au Y de la couche.
    pub positions: [[f32; 3]; 4],
    /// UV `-Δ/(2r)+0.5` correspondantes.
    pub uvs: [[f32; 2]; 4],
    /// Alpha de sommet (`f2 * 0.5 * brightness`, borné à 1).
    pub alpha: f32,
}

/// `EntityRenderer.shadowRadius` des renderers de mobs (1.20.1).
///
/// Source : constructeurs `LivingEntityRenderer`/`MobRenderer` des renderers
/// (`mob_shadow_radius`), valeur dynamique pour Slime/MagmaCube
/// (`0.25 * size`) et Pufferfish (`0.1 + 0.1 * puffState`). Le bébé est
/// appliqué ensuite par [`build_shadow_quads`].
pub fn mob_shadow_radius(mob: &crate::entity::mob::Mob) -> f32 {
    use crate::entity::registry::MobKind::*;
    match mob.kind {
        Allay => 0.4,
        Axolotl => 0.5,
        Bat => 0.25,
        Bee => 0.4,
        Blaze => 0.5,
        Camel => 0.7,
        Cat => 0.4,
        CaveSpider => 0.8,
        Chicken => 0.3,
        Cod => 0.3,
        Cow => 0.7,
        Creeper => 0.5,
        Dolphin => 0.7,
        Donkey => 0.87,
        Drowned => 0.5,
        ElderGuardian => 1.2,
        EnderDragon => 0.5,
        Enderman => 0.5,
        Endermite => 0.3,
        Evoker => 0.5,
        Fox => 0.4,
        Frog => 0.3,
        Ghast => 1.5,
        Giant => 3.0,
        GlowSquid => 0.7,
        Goat => 0.7,
        Guardian => 0.5,
        Hoglin => 0.7,
        Horse => 1.1,
        Husk => 0.5,
        Illusioner => 0.5,
        IronGolem => 0.7,
        Llama => 0.7,
        MagmaCube => 0.25 * mob.size as f32,
        Mooshroom => 0.7,
        Mule => 0.92,
        Ocelot => 0.4,
        Panda => 0.9,
        Parrot => 0.3,
        Phantom => 0.75,
        Pig => 0.7,
        Piglin => 0.5,
        PiglinBrute => 0.5,
        Pillager => 0.5,
        PolarBear => 0.9,
        Pufferfish => {
            0.1 + 0.1 * mob.puffer.as_ref().map_or(0, |p| p.puff_state) as f32
        }
        Rabbit => 0.3,
        Ravager => 1.1,
        Salmon => 0.4,
        Sheep => 0.7,
        Shulker => 0.0,
        Silverfish => 0.3,
        Skeleton => 0.5,
        SkeletonHorse => 1.0,
        Slime => 0.25 * mob.size as f32,
        Sniffer => 1.1,
        SnowGolem => 0.5,
        Spider => 0.8,
        Squid => 0.7,
        Stray => 0.5,
        Strider => 0.5,
        Tadpole => 0.14,
        TraderLlama => 0.7,
        TropicalFish => 0.15,
        Turtle => 0.7,
        Vex => 0.3,
        Villager => 0.5,
        Vindicator => 0.5,
        WanderingTrader => 0.5,
        Warden => 0.9,
        Witch => 0.5,
        Wither => 1.0,
        WitherSkeleton => 0.5,
        Wolf => 0.5,
        Zoglin => 0.7,
        Zombie => 0.5,
        ZombieHorse => 1.0,
        ZombieVillager => 0.5,
        ZombifiedPiglin => 0.5,
    }
}

/// `Level.skyDarken` entier (0..11) dérivé de `sky_darken` (0.2..1.0) :
/// `(1 - sky_darken) * 11` (nuit 0.2 → 8, midi 1.0 → 0).
pub fn sky_darken_int(sky_darken: f32) -> i32 {
    ((1.0 - sky_darken.clamp(0.0, 1.0)) * 11.0) as i32
}

/// `LevelLightEngine.getRawBrightness(pos, skyDarken)` : lumière brute 0..15
/// à partir de la lumière packée (`sky << 4 | block`).
pub fn raw_brightness(light: u8, sky_darken: f32) -> u8 {
    let sky = i32::from(light >> 4);
    let block = i32::from(light & 0x0F);
    let darken = sky_darken_int(sky_darken);
    let sky_part = if darken > 0 { (sky - darken).max(0) } else { sky };
    block.max(sky_part).clamp(0, 15) as u8
}

/// `RenderShape.INVISIBLE` de quelques blocs pleins (sinon exclus par
/// `is_full_cube`).
fn has_invisible_render_shape(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "barrier" | "structure_void" | "light" | "air" | "cave_air" | "void_air"
    )
}

/// Prédicat d'ombre direct d'un **état** : collision pleine (une seule boîte
/// `[0,0,0..1,1,1]`) et pas `RenderShape.INVISIBLE`.
fn shadow_state_is_solid_direct(state: u16) -> bool {
    let block = crate::world::block::block_of_state(state);
    if has_invisible_render_shape(block) {
        return false;
    }
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    boxes.len() == 1
        && boxes[0]
            .iter()
            .zip([0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
            .all(|(a, b)| (*a - b).abs() < 1e-4)
}

/// Table dense `état → bloc d'ombre ?` (un octet par état), construite une
/// fois : `build_shadow_quads` l'interrogeait sinon pour chaque cellule de
/// chaque caster avec `block_name` + `matches!` + `block_collision_boxes_for_state`.
static SHADOW_STATE_TABLE: OnceLock<Box<[u8]>> = OnceLock::new();

#[inline]
fn shadow_state_is_solid(state: u16) -> bool {
    if let Some(table) = SHADOW_STATE_TABLE.get() {
        if let Some(&v) = table.get(state as usize) {
            return v != 0;
        }
    }
    let count = crate::world::block::state_count();
    if count > 0 && crate::world::block::is_installed() {
        let table = SHADOW_STATE_TABLE.get_or_init(|| {
            (0..count)
                .map(|s| u8::from(shadow_state_is_solid_direct(s as u16)))
                .collect()
        });
        if let Some(&v) = table.get(state as usize) {
            return v != 0;
        }
    }
    shadow_state_is_solid_direct(state)
}

struct ShadowQuery {
    bx: i32,
    by: i32,
    bz: i32,
    pos_x: f32,
    pos_y: f32,
    pos_z: f32,
    radius: f32,
    f: f32,
}

/// Tampons réutilisables de [`build_shadow_quads_into`] : évite quatre
/// allocations par frame (requêtes, positions, cellules lues, quads générés)
/// quand beaucoup d'entités projettent une ombre.
#[derive(Default)]
pub struct ShadowScratch {
    queries: Vec<ShadowQuery>,
    positions: Vec<(i32, i32, i32)>,
    cells: Vec<Option<(u16, u8)>>,
    quads: Vec<ShadowQuad>,
}

impl ShadowScratch {
    /// Quads construits par le dernier [`build_shadow_quads_into`].
    pub fn quads(&self) -> &[ShadowQuad] {
        &self.quads
    }
}

/// Construit les quads d'ombre de toutes les entités pour `world`.
///
/// Équivalent CPU de `EntityRenderDispatcher.renderShadow` /
/// `renderBlockShadow` : boucles z → x → y, atténuation distance/verticale,
/// filtre de bloc plein, lumière > 3 puis brightness lightmap.
pub fn build_shadow_quads(
    world: &crate::world::world::World,
    camera: [f32; 3],
    sky_darken: f32,
    casters: &[ShadowCaster],
) -> Vec<ShadowQuad> {
    let mut scratch = ShadowScratch::default();
    build_shadow_quads_into(world, camera, sky_darken, casters, &mut scratch);
    scratch.quads
}

/// Variante sans allocation de [`build_shadow_quads`] : remplit `scratch`
/// (tampons vidés puis réutilisés d'une frame à l'autre).
pub fn build_shadow_quads_into(
    world: &crate::world::world::World,
    camera: [f32; 3],
    sky_darken: f32,
    casters: &[ShadowCaster],
    scratch: &mut ShadowScratch,
) {
    use crate::render::lightmap::get_brightness;
    // `DimensionType.ambientLight` (LightTexture) : 0.1 au Nether, 0.0 ailleurs
    // (distinct de `Dimension::ambient_light` du moteur, qui vaut 1.0 pour
    // `constantAmbientLight` de l'Overworld/End).
    let ambient = match world.dimension {
        crate::world::gen::dimension::Dimension::Nether => 0.1,
        _ => 0.0,
    };
    let ShadowScratch {
        queries,
        positions,
        cells,
        quads,
    } = scratch;
    queries.clear();
    positions.clear();
    quads.clear();
    // Première passe : énumère les cellules des casters dans l'ordre Vanilla
    // z → x → y et les regroupe pour un verrou de chunk unique par chunk.
    for caster in casters {
        let pos = caster.position;
        let dx = f64::from(pos[0] - camera[0]);
        let dy = f64::from(pos[1] - camera[1]);
        let dz = f64::from(pos[2] - camera[2]);
        let f = ((1.0 - (dx * dx + dy * dy + dz * dz) / 256.0) as f32)
            * caster.strength;
        if f <= 0.0 || caster.radius <= 0.0 {
            continue;
        }
        let radius = if caster.baby {
            caster.radius * 0.5
        } else {
            caster.radius
        };
        if radius <= 0.0 {
            continue;
        }
        let f1 = (f / 0.5).min(radius);
        let x_min = (pos[0] - radius).floor() as i32;
        let x_max = (pos[0] + radius).floor() as i32;
        let y_min = (pos[1] - f1).floor() as i32;
        let y_max = pos[1].floor() as i32;
        let z_min = (pos[2] - radius).floor() as i32;
        let z_max = (pos[2] + radius).floor() as i32;
        for bz in z_min..=z_max {
            for bx in x_min..=x_max {
                for by in y_min..=y_max {
                    queries.push(ShadowQuery {
                        bx,
                        by,
                        bz,
                        pos_x: pos[0],
                        pos_y: pos[1],
                        pos_z: pos[2],
                        radius,
                        f,
                    });
                    positions.push((bx, by, bz));
                }
            }
        }
    }
    world.shadow_cells_world_batch_into(positions, cells);
    for (q, cell) in queries.iter().zip(cells.iter()) {
        let Some((state_below, light)) = *cell else {
            continue;
        };
        if !shadow_state_is_solid(state_below) {
            continue;
        }
        let f2 = q.f - (q.pos_y - q.by as f32) * 0.5;
        let raw = raw_brightness(light, sky_darken);
        if raw <= 3 {
            continue;
        }
        let brightness = get_brightness(ambient, raw);
        let mut alpha = f2 * 0.5 * brightness;
        if alpha < 0.0 {
            continue;
        }
        if alpha > 1.0 {
            alpha = 1.0;
        }
        let x0 = q.bx as f32;
        let x1 = x0 + 1.0;
        let z0 = q.bz as f32;
        let z1 = z0 + 1.0;
        let y = q.by as f32;
        let u0 = -(x0 - q.pos_x) / (2.0 * q.radius) + 0.5;
        let u1 = -(x1 - q.pos_x) / (2.0 * q.radius) + 0.5;
        let v0 = -(z0 - q.pos_z) / (2.0 * q.radius) + 0.5;
        let v1 = -(z1 - q.pos_z) / (2.0 * q.radius) + 0.5;
        quads.push(ShadowQuad {
            positions: [
                [x0, y, z0],
                [x0, y, z1],
                [x1, y, z1],
                [x1, y, z0],
            ],
            uvs: [[u0, v0], [u0, v1], [u1, v1], [u1, v0]],
            alpha,
        });
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ShadowVertex {
    position: [f32; 3],
    uv: [f32; 2],
    alpha: f32,
}

impl ShadowVertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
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
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ShadowUniforms {
    mvp: [[f32; 4]; 4],
}

/// Rendu des ombres d'entités (un seul draw indexé pour toutes les ombres).
pub struct ShadowRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    ubo: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    index_buffer: wgpu::Buffer,
    index_capacity: usize,
    index_count: u32,
    /// Quads d'ombre de la frame (géométrie monde).
    quads: Vec<ShadowQuad>,
}

impl ShadowRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets_root: &std::path::Path,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Shadow Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shadow.wgsl").into()),
        });

        let path = assets_root.join("minecraft/textures/misc/shadow.png");
        let image = match image::open(&path) {
            Ok(img) => img.to_rgba8(),
            Err(err) => {
                crate::vlog!(
                    "[OMBRES] {} introuvable ou illisible ({}) : ombres désactivées",
                    path.display(),
                    err
                );
                image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]))
            }
        };
        let (w, h) = image.dimensions();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Shadow Texture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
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
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // `shadow.png` : alpha doux → filtrage linéaire.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Shadow Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Shadow Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<ShadowUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Shadow Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });
        let ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shadow UBO"),
            size: std::mem::size_of::<ShadowUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Shadow Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: ubo.as_entire_binding(),
                },
            ],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Shadow Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[ShadowVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                // `RenderType.entityShadow` : test de profondeur, pas d'écriture.
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shadow Vertex Buffer"),
            size: (256 * std::mem::size_of::<ShadowVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shadow Index Buffer"),
            size: (384 * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bind_group,
            ubo,
            vertex_buffer,
            vertex_capacity: 256,
            index_buffer,
            index_capacity: 384,
            index_count: 0,
            quads: Vec::new(),
        }
    }

    /// Remplace les quads d'ombre de la frame (empreinte : aucun upload si
    /// identique à la frame précédente).
    pub fn set_quads(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        quads: &[ShadowQuad],
    ) {
        if self.quads == quads {
            return;
        }
        self.quads.clear();
        self.quads.extend_from_slice(quads);
        self.rebuild(device, queue);
    }

    /// Nombre d'ombres (quads) à dessiner.
    pub fn count(&self) -> u32 {
        self.index_count / 6
    }

    fn rebuild(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut verts: Vec<ShadowVertex> = Vec::with_capacity(self.quads.len() * 4);
        let mut indices: Vec<u32> = Vec::with_capacity(self.quads.len() * 6);
        for quad in &self.quads {
            let base = verts.len() as u32;
            for (p, uv) in quad.positions.iter().zip(quad.uvs.iter()) {
                verts.push(ShadowVertex {
                    position: *p,
                    uv: *uv,
                    alpha: quad.alpha,
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        self.index_count = indices.len() as u32;
        if verts.is_empty() {
            return;
        }
        if verts.len() > self.vertex_capacity {
            self.vertex_capacity = verts.len().next_power_of_two();
            self.vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Shadow Vertex Buffer (grown)"),
                size: (self.vertex_capacity * std::mem::size_of::<ShadowVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if indices.len() > self.index_capacity {
            self.index_capacity = indices.len().next_power_of_two();
            self.index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Shadow Index Buffer (grown)"),
                size: (self.index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&verts));
        queue.write_buffer(&self.index_buffer, 0, bytemuck::cast_slice(&indices));
    }

    /// Met à jour la matrice caméra de la frame.
    pub fn prepare(&mut self, queue: &wgpu::Queue, mvp: &[[f32; 4]; 4]) {
        let uniforms = ShadowUniforms { mvp: *mvp };
        queue.write_buffer(&self.ubo, 0, bytemuck::bytes_of(&uniforms));
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.index_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_world() -> crate::world::world::World {
        let mut world = crate::world::world::World::with_seed(41);
        for cx in -2..=2 {
            for cz in -2..=2 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..=16 {
            for z in 0..=16 {
                for y in 151..crate::world::chunk::CHUNK_SIZE_Y as i32 {
                    world.set_block_world(x, y, z, 0);
                }
                world.set_block_world(x, 150, z, crate::world::chunk::BLOCK_STONE);
            }
        }
        world.flush_light();
        world
    }

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    /// La table dense `état → bloc d'ombre` équivaut au calcul direct
    /// (collision pleine + `RenderShape.INVISIBLE` exclu) sur tout le registre.
    #[test]
    fn table_dense_ombre_equivaut_au_calcul_direct() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let count = crate::world::block::state_count();
        assert!(count > 0);
        for s in 0..count as u16 {
            assert_eq!(
                shadow_state_is_solid(s),
                shadow_state_is_solid_direct(s),
                "état {s}"
            );
        }
        // Hors registre : repli direct.
        assert_eq!(
            shadow_state_is_solid(u16::MAX),
            shadow_state_is_solid_direct(u16::MAX)
        );
    }

    /// Le lot `shadow_cells_world_batch` équivaut à `shadow_cell_world`
    /// (ordre conservé, cellules hors hauteur/chunk absent → `None`).
    #[test]
    fn batch_ombres_equivaut_shadow_cell_world() {
        let world = flat_world();
        let positions = [
            (0, 0, 0),
            (8, 151, 8),
            (8, 150, 8),
            (8, 400, 8),
            (-8, 151, 8),
            (40, 150, 8),
            (-8, 151, -8),
            (8, 151, 8),
        ];
        let got = world.shadow_cells_world_batch(&positions);
        for (i, pos) in positions.iter().enumerate() {
            assert_eq!(got[i], world.shadow_cell_world(pos.0, pos.1, pos.2), "{pos:?}");
        }
        let mut reused = vec![Some((1, 1)); 3];
        world.shadow_cells_world_batch_into(&positions, &mut reused);
        assert_eq!(reused, got);
    }

    /// Reconstruction naïve (ancien chemin) pour la mesure avant/après.
    fn naive_shadow_quads(
        world: &crate::world::world::World,
        camera: [f32; 3],
        sky_darken: f32,
        casters: &[ShadowCaster],
    ) -> Vec<ShadowQuad> {
        use crate::render::lightmap::get_brightness;
        let ambient = match world.dimension {
            crate::world::gen::dimension::Dimension::Nether => 0.1,
            _ => 0.0,
        };
        let mut quads = Vec::new();
        for caster in casters {
            let pos = caster.position;
            let dx = f64::from(pos[0] - camera[0]);
            let dy = f64::from(pos[1] - camera[1]);
            let dz = f64::from(pos[2] - camera[2]);
            let f = ((1.0 - (dx * dx + dy * dy + dz * dz) / 256.0) as f32)
                * caster.strength;
            if f <= 0.0 || caster.radius <= 0.0 {
                continue;
            }
            let radius = if caster.baby { caster.radius * 0.5 } else { caster.radius };
            if radius <= 0.0 {
                continue;
            }
            let f1 = (f / 0.5).min(radius);
            let x_min = (pos[0] - radius).floor() as i32;
            let x_max = (pos[0] + radius).floor() as i32;
            let y_min = (pos[1] - f1).floor() as i32;
            let y_max = pos[1].floor() as i32;
            let z_min = (pos[2] - radius).floor() as i32;
            let z_max = (pos[2] + radius).floor() as i32;
            for bz in z_min..=z_max {
                for bx in x_min..=x_max {
                    for by in y_min..=y_max {
                        let f2 = f - (pos[1] - by as f32) * 0.5;
                        let Some((state_below, light)) =
                            world.shadow_cell_world(bx, by, bz)
                        else {
                            continue;
                        };
                        if !shadow_state_is_solid_direct(state_below) {
                            continue;
                        }
                        let raw = raw_brightness(light, sky_darken);
                        if raw <= 3 {
                            continue;
                        }
                        let brightness = get_brightness(ambient, raw);
                        let mut alpha = f2 * 0.5 * brightness;
                        if alpha < 0.0 {
                            continue;
                        }
                        if alpha > 1.0 {
                            alpha = 1.0;
                        }
                        let x0 = bx as f32;
                        let x1 = x0 + 1.0;
                        let z0 = bz as f32;
                        let z1 = z0 + 1.0;
                        let y = by as f32;
                        let u0 = -(x0 - pos[0]) / (2.0 * radius) + 0.5;
                        let u1 = -(x1 - pos[0]) / (2.0 * radius) + 0.5;
                        let v0 = -(z0 - pos[2]) / (2.0 * radius) + 0.5;
                        let v1 = -(z1 - pos[2]) / (2.0 * radius) + 0.5;
                        quads.push(ShadowQuad {
                            positions: [
                                [x0, y, z0],
                                [x0, y, z1],
                                [x1, y, z1],
                                [x1, y, z0],
                            ],
                            uvs: [[u0, v0], [u0, v1], [u1, v1], [u1, v0]],
                            alpha,
                        });
                    }
                }
            }
        }
        quads
    }

    /// **Mesure reproductible** (`#[ignore]`, comme les autres benches) :
    /// 256 casters (rayon 1,5) sur un monde plat, 3 passes. Avant : un verrou
    /// + hachage de chunk et un `block_name`/`matches!` par cellule ; après :
    /// un verrou par chunk et une lecture indexée de la table dense.
    #[test]
    #[ignore]
    fn bench_ombres_lot_et_table() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let camera = [8.5, 151.0, 8.5];
        let casters: Vec<ShadowCaster> = (0..256)
            .map(|i| {
                let gx = (i % 16) as f32;
                let gz = (i / 16) as f32;
                ShadowCaster {
                    position: [1.5 + gx * 0.8, 151.0, 1.5 + gz * 0.8],
                    radius: 1.5,
                    baby: i % 7 == 0,
                    strength: 1.0,
                }
            })
            .collect();
        let mut best_new = std::time::Duration::MAX;
        let mut best_old = std::time::Duration::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let new = build_shadow_quads(&world, camera, 1.0, &casters);
            best_new = best_new.min(t.elapsed());
            std::hint::black_box(&new);
            let t = std::time::Instant::now();
            let old = naive_shadow_quads(&world, camera, 1.0, &casters);
            best_old = best_old.min(t.elapsed());
            std::hint::black_box(&old);
            assert_eq!(new.len(), old.len());
        }
        eprintln!(
            "bench_ombres_lot_et_table : naïf={best_old:?} lot+table={best_new:?} gain=×{:.2}",
            best_old.as_secs_f64() / best_new.as_secs_f64().max(1e-9)
        );
    }

    #[test]
    fn ombre_projetee_sur_blocs_pleins_avec_uv_et_alpha_vanilla() {
        let world = flat_world();
        let caster = ShadowCaster {
            position: [8.5, 151.0, 8.5],
            radius: 0.5,
            baby: false,
            strength: 1.0,
        };
        let quads = build_shadow_quads(&world, [8.5, 151.0, 8.5], 1.0, &[caster]);
        assert_eq!(quads.len(), 4, "rayon 0.5 → 2×2 colonnes au soleil");
        for q in &quads {
            assert_eq!(q.positions[0][1], 151.0, "quad au sommet du bloc de sol");
            approx(q.alpha, 0.5);
        }
        // Colonne (8, 8) : UV `-Δ/(2r)+0.5` (u décroît avec x).
        let q = quads
            .iter()
            .find(|q| q.positions[0][0] == 8.0 && q.positions[0][2] == 8.0)
            .expect("quad (8,8)");
        assert_eq!(
            q.positions,
            [
                [8.0, 151.0, 8.0],
                [8.0, 151.0, 9.0],
                [9.0, 151.0, 9.0],
                [9.0, 151.0, 8.0]
            ]
        );
        approx(q.uvs[0][0], 1.0);
        approx(q.uvs[0][1], 1.0);
        approx(q.uvs[2][0], 0.0);
        approx(q.uvs[2][1], 0.0);
    }

    /// Le chemin lot + table dense produit exactement les mêmes quads que
    /// l'ancien balayage par cellule (y compris sur des états non cubes).
    #[test]
    fn quads_ombres_lot_identiques_au_chemin_naif() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        // Dalle (non pleine, pas d'ombre) et bloc invisibles au milieu.
        let stone = crate::world::chunk::BLOCK_STONE;
        let barrier = crate::minecraft_data::id_by_name("barrier").unwrap();
        for x in 4..=10 {
            for z in 4..=10 {
                if (x + z) % 2 == 0 {
                    world.set_block_world(x, 150, z, barrier);
                }
            }
        }
        world.set_block_world(8, 150, 8, stone);
        world.flush_light();
        let casters = [
            ShadowCaster { position: [8.5, 151.0, 8.5], radius: 1.5, baby: false, strength: 1.0 },
            ShadowCaster { position: [5.5, 151.0, 6.5], radius: 0.5, baby: true, strength: 0.75 },
        ];
        let new = build_shadow_quads(&world, [8.5, 151.0, 8.5], 0.7, &casters);
        let old = naive_shadow_quads(&world, [8.5, 151.0, 8.5], 0.7, &casters);
        assert_eq!(new, old);
    }

    #[test]
    fn ombre_atténuée_par_distance_bébé_et_lumière() {
        let world = flat_world();
        let caster = ShadowCaster {
            position: [8.5, 151.0, 8.5],
            radius: 0.5,
            baby: false,
            strength: 1.0,
        };
        // À 8 blocs : `f = 1 - 64/256 = 0.75` → alpha 0.375.
        let quads = build_shadow_quads(&world, [16.5, 151.0, 8.5], 1.0, &[caster]);
        assert!(!quads.is_empty());
        assert!(quads.iter().all(|q| (q.alpha - 0.375).abs() < 1e-4));
        // À 16 blocs : `f = 0`, aucune ombre.
        assert!(build_shadow_quads(&world, [24.5, 151.0, 8.5], 1.0, &[caster]).is_empty());

        // Bébé : rayon 0.5 × 0.5 = 0.25 → une seule colonne (x=8, z=8).
        let baby = ShadowCaster { baby: true, ..caster };
        let quads = build_shadow_quads(&world, [8.5, 151.0, 8.5], 1.0, &[baby]);
        assert_eq!(quads.len(), 1);

        // Force 0.75 (items/orbes) : alpha 0.375 au plein jour.
        let item = ShadowCaster { strength: 0.75, ..caster };
        let quads = build_shadow_quads(&world, [8.5, 151.0, 8.5], 1.0, &[item]);
        assert!(quads.iter().all(|q| (q.alpha - 0.375).abs() < 1e-4));

        // Nuit (`sky_darken = 0.2` → skyDarken 8) : lumière brute 7.
        assert_eq!(raw_brightness(15 << 4, 0.2), 7);
        assert_eq!(raw_brightness(15 << 4, 1.0), 15);
        assert_eq!(raw_brightness(4 << 4, 0.2), 0, "ciel 4 - 8 borné à 0");
        assert_eq!(raw_brightness((12 << 4) | 5, 0.2), 5);
        let night = build_shadow_quads(&world, [8.5, 151.0, 8.5], 0.2, &[caster]);
        assert!(!night.is_empty());
        let expected = 0.5 * crate::render::lightmap::get_brightness(0.0, 7);
        assert!(
            night.iter().all(|q| (q.alpha - expected).abs() < 1e-4),
            "night alphas={:?} expected={expected}",
            night.iter().map(|q| q.alpha).collect::<Vec<_>>()
        );
        // Lumière brute ≤ 3 : pas d'ombre (`getMaxLocalRawBrightness > 3`).
        assert!(raw_brightness(3 << 4, 1.0) <= 3);
        assert_eq!(sky_darken_int(1.0), 0);
        assert_eq!(sky_darken_int(0.2), 8);
    }
    /// La variante `_into` réutilise le scratch et produit exactement les
    /// mêmes quads que `build_shadow_quads` (plus aucune allocation par frame
    /// une fois les tampons chauds).
    #[test]
    fn build_shadow_quads_into_reutilise_et_equivaut() {
        let world = flat_world();
        let casters: Vec<ShadowCaster> = (0..32)
            .map(|i| ShadowCaster {
                position: [2.5 + (i % 8) as f32, 151.0, 2.5 + (i / 8) as f32],
                radius: 0.8,
                baby: i % 5 == 0,
                strength: 1.0,
            })
            .collect();
        let expected = build_shadow_quads(&world, [8.5, 151.0, 8.5], 1.0, &casters);
        let mut scratch = ShadowScratch::default();
        build_shadow_quads_into(&world, [8.5, 151.0, 8.5], 1.0, &casters, &mut scratch);
        assert_eq!(scratch.quads(), expected.as_slice());
        let cap = scratch.positions.capacity();
        build_shadow_quads_into(&world, [8.5, 151.0, 8.5], 1.0, &casters, &mut scratch);
        assert_eq!(scratch.quads(), expected.as_slice());
        assert!(scratch.positions.capacity() >= cap);
        build_shadow_quads_into(&world, [8.5, 151.0, 8.5], 0.2, &[], &mut scratch);
        assert!(scratch.quads().is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 256 casters, 50 frames
    /// successives — allocation d'un scratch par frame (`build_shadow_quads`)
    /// contre réutilisation de `ShadowScratch`.
    #[test]
    #[ignore]
    fn bench_shadow_quads_scratch_reuse() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let camera = [8.5, 151.0, 8.5];
        let casters: Vec<ShadowCaster> = (0..256)
            .map(|i| {
                let gx = (i % 16) as f32;
                let gz = (i / 16) as f32;
                ShadowCaster {
                    position: [1.5 + gx * 0.8, 151.0, 1.5 + gz * 0.8],
                    radius: 1.5,
                    baby: i % 7 == 0,
                    strength: 1.0,
                }
            })
            .collect();
        let frames = 50usize;
        let mut best_alloc = f64::MAX;
        let mut best_reuse = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for _ in 0..frames {
                let q = build_shadow_quads(&world, camera, 1.0, &casters);
                std::hint::black_box(&q);
            }
            best_alloc = best_alloc.min(t.elapsed().as_secs_f64() * 1000.0 / frames as f64);
            let mut scratch = ShadowScratch::default();
            let t = std::time::Instant::now();
            for _ in 0..frames {
                build_shadow_quads_into(&world, camera, 1.0, &casters, &mut scratch);
                std::hint::black_box(scratch.quads());
            }
            best_reuse = best_reuse.min(t.elapsed().as_secs_f64() * 1000.0 / frames as f64);
        }
        println!(
            "[OMBRES] 256 casters : scratch alloué {best_alloc:.3} ms/frame → réutilisé {best_reuse:.3} ms/frame (×{:.2})",
            best_alloc / best_reuse.max(1e-9)
        );
        assert!(best_reuse < best_alloc);
    }

}
