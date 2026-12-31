// render/resources.rs - Buffers uniformes, bind groups et ressources des items au sol
use crate::render::models::{PLAYER_FALLBACK_COLOR, PLAYER_TEX_SIZE};
use crate::world::mesher::GreedyVertex;
use wgpu::util::DeviceExt;

/// Petit buffer uniforme de MVP (112 octets) dédié à une passe.
fn make_mvp_ubo(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: 112,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Texture du skin du joueur (`player/wide/steve.png`, 64×64), chargée hors
/// atlas (comme les textures d'entités) : `Rgba8UnormSrgb`, redimensionnement
/// « nearest » si la taille diffère, repli couleur unie documenté si le PNG est
/// absent (`PLAYER_FALLBACK_COLOR`).
pub(super) fn create_player_skin_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets_root: &std::path::Path,
) -> wgpu::Texture {
    let [width, height] = PLAYER_TEX_SIZE;
    let path = assets_root.join(crate::render::models::player_skin_texture_path());
    let image = match image::open(&path) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            if rgba.dimensions() != (width, height) {
                crate::vlog!(
                    "[JOUEUR] {} : {}x{} au lieu de {}x{} → redimensionnement",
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
                "[JOUEUR] {} introuvable : repli couleur unie {:?}",
                path.display(),
                PLAYER_FALLBACK_COLOR
            );
            image::RgbaImage::from_pixel(width, height, image::Rgba(PLAYER_FALLBACK_COLOR))
        }
    };

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Player Skin Texture"),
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

/// Buffers uniformes partagés + bind groups des passes (chunks, contour, joueur, main).
///
/// Le bind group du joueur est **dédié au skin** : texture `steve.png` +
/// sampler « nearest » des entités + l'UBO caméra/brouillard **partagé** avec
/// les chunks (les sommets du joueur sont en espace monde, comme les entités).
#[allow(clippy::too_many_arguments)]
pub(super) fn create_uniform_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bind_group_layout: &wgpu::BindGroupLayout,
    outline_bind_group_layout: &wgpu::BindGroupLayout,
    atlas_view: &wgpu::TextureView,
    atlas_sampler: &wgpu::Sampler,
    atlas_layers: &wgpu::Buffer,
    section_origins: &wgpu::Buffer,
    aux_origins: &wgpu::Buffer,
    assets_root: &std::path::Path,
) -> (
    wgpu::Buffer,
    wgpu::BindGroup,
    wgpu::Buffer,
    wgpu::Buffer,
    wgpu::Buffer,
    wgpu::BindGroup,
    wgpu::BindGroup,
    wgpu::BindGroup,
    wgpu::BindGroup,
) {
    // Uniform buffer (MVP + fog + camera)
    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Uniform Buffer"),
        size: 112, // MVP(64) + fog_color(16) + fog_density(4) + fog_gradient(4) + pad(8) + camera_pos(12) + pad(4) = 112
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // Uniform Bind Group
    let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Uniform Bind Group"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(atlas_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: atlas_layers.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: section_origins.as_entire_binding(),
            },
        ],
    });

    // Outline Bind Group (just uniform buffer)
    // Buffers uniformes dédiés par passe (le buffer partagé ne peut pas porter
    // plusieurs MVP dans un même command encoder : seul le dernier write compte).
    let outline_ubo = make_mvp_ubo(device, "Outline MVP Buffer");
    let hand_ubo = make_mvp_ubo(device, "Hand MVP Buffer");
    // Bras nu 1ʳᵉ personne : passe « main » avec la projection fixe 70° et le
    // skin du joueur (UBO dédié pour ne pas écraser celui de l'objet tenu).
    let player_hand_ubo = make_mvp_ubo(device, "Player Hand MVP Buffer");

    let outline_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Outline Bind Group"),
        layout: &outline_bind_group_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: outline_ubo.as_entire_binding(),
        }],
    });
    // Joueur : texture du skin + sampler + UBO caméra/brouillard partagé.
    let player_texture = create_player_skin_texture(device, queue, assets_root);
    let player_view = player_texture.create_view(&wgpu::TextureViewDescriptor::default());
    let player_sampler = crate::render::entity::texture::create_entity_sampler(device);
    let player_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Player Bind Group"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&player_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&player_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: atlas_layers.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: aux_origins.as_entire_binding(),
            },
        ],
    });
    let player_hand_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Player Hand Bind Group"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&player_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&player_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: player_hand_ubo.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: atlas_layers.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: aux_origins.as_entire_binding(),
            },
        ],
    });
    let hand_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Hand Bind Group"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(atlas_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: hand_ubo.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: atlas_layers.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: aux_origins.as_entire_binding(),
            },
        ],
    });

    (
        uniform_buffer,
        uniform_bind_group,
        outline_ubo,
        hand_ubo,
        player_hand_ubo,
        outline_bind_group,
        player_bind_group,
        player_hand_bind_group,
        hand_bind_group,
    )
}

/// Ressources des entités articulées : une texture (bind group) par `ModelKind`,
/// chargée depuis `models::texture_path(kind)` (PNG exact du `*Renderer.java`),
/// l'UBO caméra + brouillard **partagé avec les chunks** et les buffers
/// dynamiques (un seul vertex/index buffer réutilisé, agrandi par `set_entities`).
pub(super) fn create_entity_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bind_group_layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    atlas_layers: &wgpu::Buffer,
    aux_origins: &wgpu::Buffer,
    assets_root: &std::path::Path,
) -> (
    [wgpu::BindGroup; crate::render::entity::ModelKind::COUNT],
    wgpu::Buffer,
    wgpu::Buffer,
) {
    use crate::render::entity::{texture, EntityVertex, ModelKind};

    let sampler = texture::create_entity_sampler(device);
    let bind_groups = ModelKind::ALL.map(|kind| {
        let tex = texture::create_entity_texture(device, queue, assets_root, kind);
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&format!("Entity Bind Group {:?}", kind)),
            layout: bind_group_layout,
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
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: atlas_layers.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: aux_origins.as_entire_binding(),
                },
            ],
        })
    });

    let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Entity Vertex Buffer"),
        size: (super::pipelines::ENTITY_INITIAL_VERTEX_CAPACITY
            * std::mem::size_of::<EntityVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Entity Index Buffer"),
        size: (super::pipelines::ENTITY_INITIAL_INDEX_CAPACITY * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    (bind_groups, vertex_buffer, index_buffer)
}

/// Ressources des piles d'items au sol (drops) : UBO, bind group et buffers
/// dynamiques. Les deux derniers buffers servent aux entités non-vivantes
/// (projectiles, TNT, blocs tombants), dessinées par le même pipeline/UBO.
pub(super) fn create_item_resources(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    atlas_view: &wgpu::TextureView,
    atlas_sampler: &wgpu::Sampler,
    atlas_layers: &wgpu::Buffer,
    aux_origins: &wgpu::Buffer,
) -> (
    wgpu::Buffer,
    wgpu::BindGroup,
    wgpu::Buffer,
    wgpu::Buffer,
    wgpu::Buffer,
    wgpu::Buffer,
) {
    let item_ubo = make_mvp_ubo(device, "Item MVP Buffer");
    let item_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Item Bind Group"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(atlas_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: item_ubo.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: atlas_layers.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: aux_origins.as_entire_binding(),
            },
        ],
    });
    let item_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Item Vertex Buffer"),
        size: (256 * std::mem::size_of::<GreedyVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let item_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Item Index Buffer"),
        size: (384 * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // Entités non-vivantes (projectiles/TNT/blocs tombants) : même pipeline
    // que les items, mais buffers séparés (le pass 1b les dessine après).
    let projectile_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Projectile Vertex Buffer"),
        size: (256 * std::mem::size_of::<GreedyVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let projectile_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Projectile Index Buffer"),
        size: (384 * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    (
        item_ubo,
        item_bind_group,
        item_vertex_buffer,
        item_index_buffer,
        projectile_vertex_buffer,
        projectile_index_buffer,
    )
}
