// render/passes.rs - Passe de rendu principale (render)
use super::Renderer;

/// Uniformes de l'aperçu du joueur : même layout de 112 octets que
/// `player.wgsl` (MVP + brouillard partagés), mais un UBO **dédié** (un seul
/// `write_buffer` par buffer et par frame, cf. `render`).
#[repr(C, align(16))]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct PlayerPreviewUniforms {
    mvp: [[f32; 4]; 4],
    fog_color: [f32; 4],
    fog_start: f32,
    fog_end: f32,
    fog_kind: u32,
    fog_param: f32,
    camera_pos: [f32; 3],
    day_light: f32,
}

/// Plan de dessin du GUI autour de l'aperçu du joueur : la couche de fond
/// (texture de conteneur + libellés) est dessinée avant le modèle, la couche
/// avant (slots, icônes, textes, tooltips) après. `split = None` signifie
/// « pas d'aperçu » : tout le GUI est dessiné d'un bloc.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GuiPreviewDrawPlan {
    background: std::ops::Range<usize>,
    foreground: std::ops::Range<usize>,
}

/// Découpe les sommets GUI à `split`, en l'alignant sur un multiple de 6
/// (une quad/triangle-list complète) pour ne jamais couper un sprite.
fn gui_preview_draw_plan(total: usize, split: Option<usize>) -> GuiPreviewDrawPlan {
    let split = split
        .map(|s| s.min(total))
        .map(|s| s - s % 6)
        .unwrap_or(total);
    GuiPreviewDrawPlan {
        background: 0..split,
        foreground: split..total,
    }
}

/// Scissor du cadre de l'aperçu, borné à l'écran. `None` si le rectangle est
/// vide après bornage (aucun dessin).
fn preview_scissor_rect(rect: [f32; 4], screen: [f32; 2]) -> Option<[u32; 4]> {
    let x0 = rect[0].max(0.0).floor() as u32;
    let y0 = rect[1].max(0.0).floor() as u32;
    let x1 = (rect[0] + rect[2]).min(screen[0]).ceil().max(0.0) as u32;
    let y1 = (rect[1] + rect[3]).min(screen[1]).ceil().max(0.0) as u32;
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some([x0, y0, x1 - x0, y1 - y0])
    }
}

impl Renderer {
    /// Avance l'animation du panorama (temps + rapport d'aspect) quand il est visible.
    /// Appelé chaque frame depuis `src/app/frame.rs` (le `dt` n'est pas disponible ici).
    pub fn tick_panorama(&mut self, dt: f32, aspect: f32) {
        if self.panorama_visible {
            self.panorama.update(&self.queue, dt, aspect);
        }
    }

    /// Définit la pose du joueur (skin + animation Vanilla) : modèle 3ᵉ
    /// personne complet, ou bras droit en espace caméra en vue subjective.
    ///
    /// La géométrie **monde** est reconstruite par `render::models::player_vertices`
    /// (`PlayerModel` + `HumanoidModel.setupAnim` + `LivingEntityRenderer`) puis
    /// écrite dans le vertex buffer. La topologie varie entre les deux vues
    /// (corps entier / bras seul) : le nombre d'indices est donc mis à jour ici,
    /// le buffer d'indices initial étant dimensionné pour le corps complet.
    pub fn set_player_pose(
        &mut self,
        visible: bool,
        data: &crate::render::models::PlayerRenderData,
        light: u8,
    ) {
        self.player_visible = visible;
        self.player_first_person = data.first_person;
        // Le bras 1ʳᵉ personne ne projette pas l'ombre du joueur (il est à la
        // caméra, pas aux pieds).
        if !visible {
            return;
        }
        let (mut vertices, indices) = crate::render::models::player_vertices(data);
        let block = crate::world::chunk::light::block_light_of(light) as f32;
        let sky = crate::world::chunk::light::sky_light_of(light) as f32;
        for v in &mut vertices {
            v.light = [block, sky];
        }
        self.player_index_count = indices.len() as u32;
        self.queue.write_buffer(
            &self.player_vertex_buffer,
            0,
            bytemuck::cast_slice(&vertices),
        );
        // La topologie change entre la 3ᵉ personne (corps complet) et la 1ʳᵉ
        // (bras seul) : le buffer d'indices initial est dimensionné pour le
        // corps, on réécrit donc les indices à chaque pose. Sans cela, le bras
        // 1ʳᵉ personne était dessiné avec les indices du corps et produisait des
        // triangles géants (polygone blanc / membres détachés).
        self.queue.write_buffer(
            &self.player_index_buffer,
            0,
            bytemuck::cast_slice(&indices),
        );
    }

    /// Définit l'objet tenu en **3ᵉ personne** (géométrie monde attachée à la
    /// main principale par `ItemInHandLayer` + display
    /// `THIRD_PERSON_RIGHT_HAND`, `None` = aucun objet visible).
    ///
    /// Plusieurs couches (armure + main principale + main secondaire) sont
    /// combinées dans un seul buffer ; chaque plage garde sa texture, comme
    /// les `RenderLayer` de `HumanoidArmorLayer`/`ItemInHandLayer`.
    pub fn set_player_layers(
        &mut self,
        layers: Vec<crate::render::entity::EntityLayer>,
    ) {
        self.player_held_segments.clear();
        let mut vertices: Vec<crate::render::entity::EntityVertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for mut layer in layers {
            if layer.vertices.is_empty() || layer.indices.is_empty() {
                continue;
            }
            // Les UV du quad d'icône sont locales 0..1 ; le bind group item_atlas
            // échantillonne l'atlas complet : les remapper dans la région.
            if layer.item_atlas {
                if let Some(uv) = self.atlas.get_uv(&layer.texture_path) {
                    for v in &mut layer.vertices {
                        v.uv = [
                            uv.u_min + v.uv[0] * (uv.u_max - uv.u_min),
                            uv.v_min + v.uv[1] * (uv.v_max - uv.v_min),
                        ];
                    }
                }
            }
            self.ensure_entity_layer_bind_group(&layer.texture_path, layer.item_atlas, false);
            let first_index = indices.len() as u32;
            let base = vertices.len() as u32;
            vertices.extend(layer.vertices.iter().copied());
            indices.extend(layer.indices.iter().map(|i| i + base));
            self.player_held_segments.push(
                crate::render::PlayerLayerSegment {
                    first_index,
                    index_count: indices.len() as u32 - first_index,
                    texture_path: layer.texture_path,
                    item_atlas: layer.item_atlas,
                },
            );
        }
        if vertices.is_empty() || indices.is_empty() {
            return;
        }

        if self.player_held_vertex_capacity < vertices.len() {
            let cap = vertices.len().next_power_of_two();
            self.player_held_vertex_buffer = Some(self.device.create_buffer(
                &wgpu::BufferDescriptor {
                    label: Some("Player Equipment Vertex Buffer"),
                    size: cap as u64
                        * std::mem::size_of::<crate::render::entity::EntityVertex>() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            ));
            self.player_held_vertex_capacity = cap;
        }
        if self.player_held_index_capacity < indices.len() {
            let cap = indices.len().next_power_of_two();
            self.player_held_index_buffer = Some(self.device.create_buffer(
                &wgpu::BufferDescriptor {
                    label: Some("Player Equipment Index Buffer"),
                    size: cap as u64 * std::mem::size_of::<u32>() as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            ));
            self.player_held_index_capacity = cap;
        }
        if let (Some(vb), Some(ib)) = (
            &self.player_held_vertex_buffer,
            &self.player_held_index_buffer,
        ) {
            self.queue.write_buffer(vb, 0, bytemuck::cast_slice(&vertices));
            self.queue.write_buffer(ib, 0, bytemuck::cast_slice(&indices));
        }
    }

    /// Définit l'aperçu du joueur dans l'inventaire (`None` = masqué).
    ///
    /// `rect` est le cadre `[x, y, largeur, hauteur]` en pixels physiques
    /// (Vanilla `left+51, top+75`, 30 px) ; `equipment` vient de l'inventaire
    /// (armure + objet tenu) sans invention de données.
    pub fn set_player_preview(
        &mut self,
        rect: Option<[f32; 4]>,
        equipment: crate::render::entity::EntityEquipment,
        gui_vertex_split: Option<usize>,
    ) {
        self.player_preview_rect = rect;
        self.player_preview_equipment = equipment;
        self.player_preview_gui_split = if rect.is_some() {
            gui_vertex_split
        } else {
            None
        };
    }

    /// Perroquets sur les épaules affichés dans l'aperçu d'inventaire
    /// (`ParrotOnShoulderLayer` inclus dans `InventoryScreen.renderEntityInInventory`).
    pub fn set_player_preview_shoulders(
        &mut self,
        left: Option<crate::render::entity::variants::ParrotVariant>,
        right: Option<crate::render::entity::variants::ParrotVariant>,
    ) {
        self.player_preview_shoulders = (left, right);
    }

    /// Position souris (pixels physiques) pour l'aperçu d'inventaire : le
    /// modèle suit la souris comme `renderEntityInInventoryFollowsMouse`.
    pub fn set_player_preview_mouse(&mut self, mouse: (f32, f32)) {
        self.player_preview_mouse = Some(mouse);
    }

    /// Définit les armor stands à rendre (couches ajoutées au chemin entités).
    pub fn set_armor_stands(
        &mut self,
        stands: &[crate::render::entity::armor_stand::ArmorStandRenderData],
    ) {
        // Même court-circuit par valeur que `set_entities_layers` : l'app
        // reconstruit la liste chaque frame ; identique → aucune copie.
        if self.armor_stands.as_slice() == stands {
            return;
        }
        self.armor_stands.clear();
        self.armor_stands.extend_from_slice(stands);
    }

    /// Définit les entités articulées avec **une texture par couche** (variante
    /// + overlays + équipement), groupées par texture.
    ///
    /// Remplace le bind group unique par `ModelKind` du chemin historique : les
    /// chats/chevaux/moutons/perroquets/villageois/axolotls/poissons/renards/
    /// lapins/lamas et les armures/objets tenus sont réellement dessinés. Une
    /// empreinte évite tout ré-upload quand rien n'a changé.
    pub fn set_entities_layers(
        &mut self,
        entities: &[crate::render::entity::EntityRenderData],
        visuals: &[crate::render::entity::EntityVisualData],
    ) {
        // Culling spatial **avant** l'upload : une entité hors frustum ou
        // entièrement au-delà du brouillard n'ajoute aucun sommet, n'étend pas
        // les buffers et ne coûte aucun draw. Rayon conservateur (aucun pop).
        let (_, fog_end, fog_kind, _) = self.fog_parameters();
        let fog_cut = fog_kind != 1;
        let frustum = self.view_frustum;
        let cam = self.camera_pos;
        self.entity_cull_scratch.clear();
        self.entity_visual_cull_scratch.clear();
        let mut culled = 0usize;
        for (index, entity) in entities.iter().enumerate() {
            let visual = visuals.get(index).copied().unwrap_or_default();
            if crate::render::draw::sphere_culled(
                frustum.as_ref(),
                entity.position,
                crate::render::draw::ENTITY_CULL_RADIUS,
                cam,
                fog_end,
                fog_cut,
            ) {
                culled += 1;
                continue;
            }
            self.entity_cull_scratch.push(*entity);
            self.entity_visual_cull_scratch.push(visual);
        }
        self.culled_entities_last_frame = culled;

        let fingerprint =
            entity_layers_fingerprint(&self.entity_cull_scratch, &self.entity_visual_cull_scratch);
        if fingerprint == self.entity_layer_fingerprint
            && self.armor_stands.is_empty()
            && !self.armor_stands_rendered
        {
            return;
        }
        self.entity_layer_fingerprint = fingerprint;
        self.armor_stands_rendered = !self.armor_stands.is_empty();

        // Reflet des armures enchantées (`HumanoidArmorLayer.renderGlint`) :
        // même géométrie monde que les couches d'armure, texture
        // `misc/enchanted_glint_entity.png` (pas de PNG `armor` en 1.20.1).
        let armor_glint = {
            let register = |key: &str| {
                self.atlas.get_uv(key).map(|uv| {
                    crate::world::mesher::greedy::register_atlas_layer(
                        crate::render::entity::glint::GLINT_ATLAS_ID,
                        [uv.u_min, uv.v_min],
                        [uv.u_max, uv.v_max],
                    ) as u32
                })
            };
            let entity_layer =
                register(crate::render::entity::glint::GLINT_ENTITY_TEXTURE);
            let item_layer = register(crate::render::entity::glint::GLINT_ITEM_TEXTURE);
            let mut mesh = crate::render::entity::glint::GlintMesh::default();
            for (data, visual) in self
                .entity_cull_scratch
                .iter()
                .zip(self.entity_visual_cull_scratch.iter())
            {
                if let Some(layer) = entity_layer {
                    mesh.append(
                        &crate::render::entity::equipment::armor_glint_mesh(
                            data,
                            &visual.equipment,
                            layer,
                        ),
                    );
                }
                if let Some(layer) = item_layer {
                    mesh.append(
                        &crate::render::entity::equipment::held_items_glint_mesh(
                            data,
                            &visual.equipment,
                            layer,
                        ),
                    );
                }
            }
            // Reflet des armures et objets tenus des armor stands
            // (`ArmorStandRenderer` → `LivingEntityRenderer` + couches).
            for stand in &self.armor_stands {
                if let Some(layer) = entity_layer {
                    mesh.append(
                        &crate::render::entity::armor_stand::glint_mesh_with_layer(
                            stand, layer,
                        ),
                    );
                }
                if let Some(layer) = item_layer {
                    mesh.append(
                        &crate::render::entity::armor_stand::glint_item_mesh(stand, layer),
                    );
                }
            }
            mesh
        };
        self.glint
            .set_armor(&self.device, &self.queue, &armor_glint);

        self.entity_batch_scratch
            .build(&self.entity_cull_scratch, &self.entity_visual_cull_scratch);

        // Armor stands : couches construites à part (poses 6 parties), puis
        // concaténées aux lots d'entités avec le même atlas/pipeline.
        let extra = crate::render::entity::armor_stand::all_layers(&self.armor_stands);
        if !extra.is_empty() {
            let (extra_vertices, extra_indices, extra_batches) =
                crate::render::entity::batch_entity_layers(extra);
            let vertex_base = self.entity_batch_scratch.vertices.len() as u32;
            let index_base = self.entity_batch_scratch.indices.len() as u32;
            self.entity_batch_scratch.vertices.extend(extra_vertices);
            self.entity_batch_scratch
                .indices
                .extend(extra_indices.into_iter().map(|i| i + vertex_base));
            for mut batch in extra_batches {
                batch.first_vertex += vertex_base;
                batch.first_index += index_base;
                self.entity_batch_scratch.batches.push(batch);
            }
        }

        // Objets tenus : UV locales 0..1 → région de l'atlas GUI.
        for batch in &self.entity_batch_scratch.batches {
            if !batch.item_atlas {
                continue;
            }
            let Some(uv) = self.atlas.get_uv(&batch.texture_path) else {
                continue;
            };
            let start = batch.first_vertex as usize;
            let end = start + batch.vertex_count as usize;
            for vertex in &mut self.entity_batch_scratch.vertices[start..end] {
                vertex.uv = [
                    uv.u_min + vertex.uv[0] * (uv.u_max - uv.u_min),
                    uv.v_min + vertex.uv[1] * (uv.v_max - uv.v_min),
                ];
            }
        }

        // Silhouette lumineuse (`Glowing`) : mêmes couches que les entités,
        // filtrées sur `visual.glowing` et teintées de la couleur d'équipe
        // (UV d'atlas remappées comme les lots ordinaires pour l'alpha-cutout).
        self.entity_glow_scratch
            .build_glowing(&self.entity_cull_scratch, &self.entity_visual_cull_scratch);
        for batch in &self.entity_glow_scratch.batches {
            if !batch.item_atlas {
                continue;
            }
            let Some(uv) = self.atlas.get_uv(&batch.texture_path) else {
                continue;
            };
            let start = batch.first_vertex as usize;
            let end = start + batch.vertex_count as usize;
            for vertex in &mut self.entity_glow_scratch.vertices[start..end] {
                vertex.uv = [
                    uv.u_min + vertex.uv[0] * (uv.u_max - uv.u_min),
                    uv.v_min + vertex.uv[1] * (uv.v_max - uv.v_min),
                ];
            }
        }
        std::mem::swap(
            &mut self.entity_glow_batches,
            &mut self.entity_glow_scratch.batches,
        );
        let glow_layers: Vec<(String, bool)> = self
            .entity_glow_batches
            .iter()
            .map(|batch| (batch.texture_path.clone(), batch.item_atlas))
            .collect();
        for (path, item_atlas) in &glow_layers {
            self.ensure_entity_layer_bind_group(path, *item_atlas, false);
        }
        let glow_vertices = &self.entity_glow_scratch.vertices;
        let glow_indices = &self.entity_glow_scratch.indices;
        if !glow_vertices.is_empty() && !glow_indices.is_empty() {
            if glow_vertices.len() > self.entity_glow_vertex_capacity {
                self.entity_glow_vertex_capacity =
                    (glow_vertices.len() * 2).next_power_of_two();
                self.entity_glow_vertex_buffer =
                    self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("Entity Glow Vertex Buffer (grown)"),
                        size: (self.entity_glow_vertex_capacity
                            * std::mem::size_of::<crate::render::entity::EntityVertex>())
                            as u64,
                        usage: wgpu::BufferUsages::VERTEX
                            | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
            }
            if glow_indices.len() > self.entity_glow_index_capacity {
                self.entity_glow_index_capacity =
                    (glow_indices.len() * 2).next_power_of_two();
                self.entity_glow_index_buffer =
                    self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("Entity Glow Index Buffer (grown)"),
                        size: (self.entity_glow_index_capacity
                            * std::mem::size_of::<u32>())
                            as u64,
                        usage: wgpu::BufferUsages::INDEX
                            | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
            }
            self.queue.write_buffer(
                &self.entity_glow_vertex_buffer,
                0,
                bytemuck::cast_slice(glow_vertices),
            );
            self.queue.write_buffer(
                &self.entity_glow_index_buffer,
                0,
                bytemuck::cast_slice(glow_indices),
            );
        }

        // Le scratch garde ses tampons de vertices/indices (réutilisés à la
        // frame suivante) ; seules les plages de lots basculent vers le champ
        // persistant du renderer, tandis que l'ancienne liste revient au
        // scratch pour être vidée/réutilisée.
        std::mem::swap(
            &mut self.entity_layer_batches,
            &mut self.entity_batch_scratch.batches,
        );
        // Bind groups garantis **à la reconstruction des lots** (et non à chaque
        // frame) : le cache par chemin est réutilisé, aucun `create_bind_group`
        // tant que les textures ne changent pas.
        let layers: Vec<(String, bool, bool)> = self
            .entity_layer_batches
            .iter()
            .map(|batch| {
                (
                    batch.texture_path.clone(),
                    batch.item_atlas,
                    batch.energy_swirl,
                )
            })
            .collect();
        for (path, item_atlas, energy_swirl) in &layers {
            self.ensure_entity_layer_bind_group(path, *item_atlas, *energy_swirl);
        }
        let vertices = &self.entity_batch_scratch.vertices;
        let indices = &self.entity_batch_scratch.indices;
        if vertices.is_empty() || indices.is_empty() {
            return;
        }
        if vertices.len() > self.entity_vertex_capacity {
            self.entity_vertex_capacity = (vertices.len() * 2).next_power_of_two();
            self.entity_vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Entity Vertex Buffer (grown)"),
                size: (self.entity_vertex_capacity
                    * std::mem::size_of::<crate::render::entity::EntityVertex>())
                    as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if indices.len() > self.entity_index_capacity {
            self.entity_index_capacity = (indices.len() * 2).next_power_of_two();
            self.entity_index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Entity Index Buffer (grown)"),
                size: (self.entity_index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.queue.write_buffer(
            &self.entity_vertex_buffer,
            0,
            bytemuck::cast_slice(&vertices),
        );
        self.queue
            .write_buffer(&self.entity_index_buffer, 0, bytemuck::cast_slice(&indices));
    }

    /// Garantit qu'un bind group `(texture de couche, sampler, UBO caméra)`
    /// existe pour un chemin `assets/` ou une clé d'atlas GUI. Créé à la
    /// demande et mis en cache ; une texture absente utilise le repli unié de
    /// `entity::texture` (jamais de panic).
    fn ensure_entity_layer_bind_group(
        &mut self,
        path: &str,
        item_atlas: bool,
        energy_swirl: bool,
    ) {
        let key = entity_layer_cache_key(path, item_atlas, energy_swirl);
        if self.entity_texture_cache.contains_key(&key) {
            return;
        }
        let bind_group = if item_atlas {
            self.create_atlas_bind_group(
                &self.uniform_buffer,
                &self.section_origins_buffer,
                "Entity Item Atlas Bind Group",
            )
        } else {
            let texture = crate::render::entity::texture::create_entity_texture_path(
                &self.device,
                &self.queue,
                std::path::Path::new("./assets"),
                path,
                [255, 255, 255, 255],
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let sampler = if energy_swirl {
                crate::render::entity::texture::create_entity_swirl_sampler(&self.device)
            } else {
                crate::render::entity::texture::create_entity_sampler(&self.device)
            };
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Entity Layer Bind Group"),
                layout: &self.bind_group_layout,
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
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.atlas_layers_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.section_origins_buffer.as_entire_binding(),
                    },
                ],
            })
        };
        self.entity_texture_cache.insert(key, bind_group);
    }

    /// Bind group déjà créé (appelé après [`Self::ensure_entity_layer_bind_group`]).
    fn entity_layer_bind_group(
        &self,
        path: &str,
        item_atlas: bool,
        energy_swirl: bool,
    ) -> &wgpu::BindGroup {
        let key = entity_layer_cache_key(path, item_atlas, energy_swirl);
        self.entity_texture_cache
            .get(&key)
            .expect("bind group de couche garanti par ensure_entity_layer_bind_group")
    }

    /// Lacet/tangage caméra (`Camera.getYRot`/`getXRot`, degrés Vanilla) :
    /// seule l'orientation de l'œil du conduit en dépend. Appelé chaque frame
    /// par l'app en même temps que `update_uniforms`.
    pub fn set_camera_view(&mut self, yaw_deg: f32, pitch_deg: f32) {
        self.camera_view_yaw = yaw_deg;
        self.camera_view_pitch = pitch_deg;
    }

    /// Définit les block entities dynamiques à rendre (coffres, panneaux,
    /// bannières, beacon, conduit, livre, cloche, shulker, feu de camp,
    /// spawner, portail/passerelle de l'End).
    ///
    /// **API app** : les données sont seulement stockées ; la conversion en
    /// instances (`BlockEntityInstance`) et la géométrie sont refaites à chaque
    /// `prepare`, sans accès au monde. Par défaut la liste est vide (aucun
    /// dessin, aucun coût GPU).
    pub fn set_block_entities(
        &mut self,
        entities: &[crate::render::block_entity::BlockEntityRenderData],
    ) {
        // Culling spatial avant conversion/upload (faisceaux de beacon, portails).
        let (_, fog_end, fog_kind, _) = self.fog_parameters();
        let fog_cut = fog_kind != 1;
        let frustum = self.view_frustum;
        let cam = self.camera_pos;
        self.block_entity_cull_scratch.clear();
        let mut culled = 0usize;
        for entity in entities {
            let radius = crate::render::draw::block_entity_cull_radius(&entity.kind);
            if crate::render::draw::sphere_culled(
                frustum.as_ref(),
                entity.position,
                radius,
                cam,
                fog_end,
                fog_cut,
            ) {
                culled += 1;
                continue;
            }
            self.block_entity_cull_scratch.push(entity.clone());
        }
        self.culled_block_entities_last_frame = culled;
        self.block_entities
            .set_data(&self.block_entity_cull_scratch);
    }

    /// Définit les entités décoratives à rendre : cadres d'objet (normaux et
    /// luminescents) et tableaux. Elles partagent l'atlas dynamique et le
    /// pipeline des block entities ; la géométrie est construite à chaque
    /// `prepare` par `render::entity::decoration` (aucun accès au monde ici).
    pub fn set_decorations(
        &mut self,
        decorations: &[crate::render::entity::decoration::DecorationRenderData],
    ) {
        self.block_entities.set_decorations(decorations);
    }

    /// Nombre d'instances de block entity de la dernière préparation
    /// (diagnostic/tests).
    pub fn block_entity_count(&self) -> usize {
        self.block_entities.instances().len()
    }

    /// Dessine le GUI en deux couches autour de l'aperçu du joueur : fond
    /// (texture + libellés) → modèle 3D → slots/icônes/textes/tooltips. Cela
    /// reproduit `InventoryScreen.renderBg` de Vanilla, où le modèle est dessiné
    /// **avant** `super.render` (slots/items) et les tooltips.
    ///
    /// Le renderer GUI n'expose qu'un tableau de sommets et un `render` global
    /// qui réécrit le même vertex buffer. Les deux plages sont donc séparées par
    /// un `submit` : sinon le second `write_buffer` écraserait le fond avant que
    /// la première passe ne s'exécute (les écritures sont appliquées au submit).
    /// Sans frontière connue, on retombe sur l'ancien ordre (GUI complet puis
    /// aperçu) pour ne rien faire disparaître.
    fn render_gui_with_preview(
        &mut self,
        mut encoder: wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> wgpu::CommandEncoder {
        let Some(split) = self.player_preview_gui_split else {
            self.gui
                .render(&self.device, &self.queue, &mut encoder, view);
            self.render_player_preview(&mut encoder, view);
            return encoder;
        };
        let total = self.gui.vertices.len();
        let plan = gui_preview_draw_plan(total, Some(split));

        let all = std::mem::take(&mut self.gui.vertices);
        self.gui
            .vertices
            .extend_from_slice(&all[plan.background.clone()]);
        self.gui
            .render(&self.device, &self.queue, &mut encoder, view);
        self.render_player_preview(&mut encoder, view);

        if plan.foreground.is_empty() {
            // Rien après l'aperçu : une seule soumission suffit.
            self.gui.vertices = all;
            return encoder;
        }

        // Le buffer GUI va être réécrit pour la couche avant : soumettre d'abord
        // le fond + l'aperçu, puis repartir d'un encoder vierge.
        self.queue.submit(std::iter::once(encoder.finish()));
        self.gui.vertices.clear();
        self.gui
            .vertices
            .extend_from_slice(&all[plan.foreground.clone()]);
        encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("GUI Foreground Encoder"),
            });
        self.gui
            .render(&self.device, &self.queue, &mut encoder, view);
        // Restaure le contenu complet (diagnostics/tests et `begin()` suivant).
        self.gui.vertices = all;
        encoder
    }

    /// Dessine l'aperçu du joueur par-dessus l'interface (inventaire), dans un
    /// cadre `30 px` avec scissor et profondeur réinitialisée. Le modèle tourne
    /// lentement (`InventoryScreen.renderEntityInInventoryFollowsMouse` sans
    /// souris → rotation douce), armure/objet tenu compris.
    fn render_player_preview(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        let Some(rect) = self.player_preview_rect else {
            self.player_preview_index_count = 0;
            return;
        };
        let screen = [self.size.width as f32, self.size.height as f32];
        let Some([x0, y0, w, h]) = preview_scissor_rect(rect, screen) else {
            self.player_preview_index_count = 0;
            return;
        };

        // `InventoryScreen.renderEntityInInventoryFollowsMouse` : centre
        // (left+51, top+75), référence Y (top+25), atan(dx/40).
        let mut data = crate::render::models::PlayerRenderData::default();
        data.shoulder_left = self.player_preview_shoulders.0;
        data.shoulder_right = self.player_preview_shoulders.1;
        if let Some((mx, my)) = self.player_preview_mouse {
            let gui = (rect[2] / 49.0).max(1.0);
            let center_x = rect[0] + 25.0 * gui;
            let ref_y = rect[1] + 17.0 * gui;
            // `InventoryScreen.renderEntityInInventoryFollowsMouse` :
            // f/f1 sont des **radians** (`Math.atan`) mais Vanilla les
            // multiplie directement par 20 pour obtenir des degrés (f*20°).
            // Les convertir d'abord en degrés puis ×20 faisait tourner le
            // modèle de plusieurs centaines de degrés sur quelques pixels.
            let f = ((center_x - mx) / (40.0 * gui)).atan();
            let f1 = ((ref_y - my) / (40.0 * gui)).atan();
            data.yaw = 180.0 + f * 20.0;
            data.head_yaw = f * 20.0;
            data.head_pitch = -(f1 * 20.0);
        }
        let layers =
            crate::render::models::player_preview_layers(&data, &self.player_preview_equipment);
        let (mut vertices, indices, batches) = crate::render::entity::batch_entity_layers(layers);

        for batch in &batches {
            if !batch.item_atlas {
                continue;
            }
            let Some(uv) = self.atlas.get_uv(&batch.texture_path) else {
                continue;
            };
            let start = batch.first_vertex as usize;
            let end = start + batch.vertex_count as usize;
            for vertex in &mut vertices[start..end] {
                vertex.uv = [
                    uv.u_min + vertex.uv[0] * (uv.u_max - uv.u_min),
                    uv.v_min + vertex.uv[1] * (uv.v_max - uv.v_min),
                ];
            }
        }
        // Aperçu d'inventaire : `InventoryScreen.renderEntityInInventory` est
        // éclairé en plein bright (lightmap 240/240), même la nuit.
        for vertex in &mut vertices {
            vertex.light = [15.0, 15.0];
        }
        if vertices.is_empty() || indices.is_empty() {
            self.player_preview_index_count = 0;
            return;
        }

        if vertices.len() > self.player_preview_vertex_capacity {
            self.player_preview_vertex_capacity = (vertices.len() * 2).next_power_of_two();
            self.player_preview_vertex_buffer =
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Player Preview Vertex Buffer (grown)"),
                    size: (self.player_preview_vertex_capacity
                        * std::mem::size_of::<crate::render::entity::EntityVertex>())
                        as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
        }
        if indices.len() > self.player_preview_index_capacity {
            self.player_preview_index_capacity = (indices.len() * 2).next_power_of_two();
            self.player_preview_index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Player Preview Index Buffer (grown)"),
                size: (self.player_preview_index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.queue.write_buffer(
            &self.player_preview_vertex_buffer,
            0,
            bytemuck::cast_slice(&vertices),
        );
        self.queue.write_buffer(
            &self.player_preview_index_buffer,
            0,
            bytemuck::cast_slice(&indices),
        );
        self.player_preview_index_count = indices.len() as u32;

        let uniforms = PlayerPreviewUniforms {
            mvp: crate::render::models::player_preview_mvp(rect, screen),
            fog_color: [0.0, 0.0, 0.0, 0.0],
            fog_start: 0.0,
            fog_end: 1.0e9,
            fog_kind: 0,
            fog_param: 0.0,
            camera_pos: [0.0, 0.0, 0.0],
            day_light: 1.0,
        };
        self.queue
            .write_buffer(&self.player_preview_ubo, 0, bytemuck::bytes_of(&uniforms));

        let player_tex = crate::render::models::player_skin_texture_path();
        for batch in &batches {
            if batch.item_atlas || batch.texture_path != player_tex {
                self.ensure_entity_layer_bind_group(
                    &batch.texture_path,
                    batch.item_atlas,
                    batch.energy_swirl,
                );
            }
        }
        let draws: Vec<(&wgpu::BindGroup, u32, u32)> = batches
            .iter()
            .map(|batch| {
                let bind_group = if !batch.item_atlas && batch.texture_path == player_tex {
                    &self.player_preview_bind_group
                } else {
                    self.entity_layer_bind_group(
                        &batch.texture_path,
                        batch.item_atlas,
                        batch.energy_swirl,
                    )
                };
                (bind_group, batch.first_index, batch.index_count)
            })
            .collect();

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Player Preview Render Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth_texture,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_scissor_rect(x0, y0, w, h);
        pass.set_pipeline(&self.player_pipeline);
        pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
        pass.set_vertex_buffer(0, self.player_preview_vertex_buffer.slice(..));
        pass.set_index_buffer(
            self.player_preview_index_buffer.slice(..),
            wgpu::IndexFormat::Uint32,
        );
        for (bind_group, first, count) in draws {
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw_indexed(first..first + count, 0, 0..1);
        }
    }

    pub fn render(&mut self, mvp: &[[f32; 4]; 4]) -> Result<(), wgpu::SurfaceError> {
        // Textures animées de l'atlas (eau, lave, feu, portail…) : horloge
        // interne (`Instant`) → avance les frames selon leur `frametime` et ne
        // ré-uploade que les régions dont la frame a changé. Le clone d'`Arc`
        // évite le conflit d'emprunt entre `self` (mutable) et `self.queue`.
        let now = std::time::Instant::now();
        let atlas_dt = now
            .duration_since(self.last_atlas_tick_instant)
            .as_secs_f32()
            .min(0.25);
        self.last_atlas_tick_instant = now;
        let t_atlas = std::time::Instant::now();
        let queue = std::sync::Arc::clone(&self.queue);
        self.tick_animated_textures(&queue, atlas_dt);
        self.atlas_ms_last_frame = t_atlas.elapsed().as_secs_f32() * 1000.0;

        let t_acquire = std::time::Instant::now();
        let output = self.surface.get_current_texture()?;
        self.acquire_ms_last_frame = t_acquire.elapsed().as_secs_f32() * 1000.0;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // Horloge d'animation (nuages, pluie) + cycle jour/nuit du mode démo.
        self.tick_sky();
        // Lightmap 16×16 (`LightTexture`) : heure/météo/dimension/gamma et
        // scintillement du blocklight (20 TPS).
        self.update_lightmap(atlas_dt);

        // Métadonnées du vertex 16 o (table d'atlas + origines de section) :
        // uploadées avant les draws, indexées par `layer`/`instance_index`.
        self.sync_vertex_metadata();

        // Frustum culling : calcule une fois par frame la liste des chunks visibles
        // (triée arrière→avant). En mode panorama, aucun chunk n'est dessiné.
        let cull_start = std::time::Instant::now();
        if self.panorama_visible {
            self.visible_chunks.clear();
            self.chunks_drawn_last_frame = 0;
            self.lod_layer.clear_visible();
        } else {
            self.cull_chunks(mvp);
            // `LevelRenderer.resortTransparency` : tri par quad des sections
            // translucides proches quand la section caméra change.
            self.resort_nearby_translucent();
            let (_, lod_fog_end, lod_fog_kind, _) = self.fog_parameters();
            self.lod_layer
                .cull(mvp, self.camera_pos, lod_fog_end, lod_fog_kind);
        }
        self.cull_ms_last_frame = cull_start.elapsed().as_secs_f32() * 1000.0;
        let mut terrain_encode = std::time::Duration::ZERO;
        let mut entity_encode = std::time::Duration::ZERO;

        // Ciel, nuages et météo : préparation CPU/GPU (uniforms + géométrie)
        // avant l'ouverture des passes.
        let fog = self.effective_fog_color();
        let (fog_start, fog_end, _fog_kind, _fog_param) = self.fog_parameters();
        // Reflet d'enchantement : `setupGlintTexturing` avance à l'horloge
        // murale (`Util.getMillis`), pas au tick. `animation_time` est la
        // seconde accumulée de la frame.
        self.glint.prepare(
            &self.queue,
            mvp,
            self.animation_time as f64 * 1000.0,
            self.glint_speed,
            self.glint_strength,
            fog_start,
            fog_end,
            self.camera_pos,
            [fog[0], fog[1], fog[2], 1.0],
        );
        if !self.panorama_visible {
            self.sky.prepare(&self.queue, mvp, self.camera_pos);
            self.lightning
                .prepare(&self.device, &self.queue, mvp);
            let (rain_level, _) = self.sky.levels();
            if self.dimension == crate::world::gen::dimension::Dimension::Overworld {
                self.clouds.prepare(
                    &self.device,
                    &self.queue,
                    mvp,
                    self.camera_pos,
                    crate::render::sky::srgb_to_linear3(self.sky.cloud_color()),
                    fog,
                    fog_start,
                    fog_end,
                    self.animation_time,
                );
                self.weather.prepare(
                    &self.device,
                    &self.queue,
                    mvp,
                    self.camera_pos,
                    rain_level,
                    fog,
                    fog_start,
                    fog_end,
                    self.animation_time,
                );
            }
            // Bordure du monde (`LevelRenderer.renderWorldBorder`) : toutes
            // dimensions, découpée autour de la caméra par la distance de rendu.
            self.world_border.prepare(
                &self.device,
                &self.queue,
                mvp,
                self.camera_pos,
                self.render_distance,
                self.animation_time,
            );
            self.particles.render_data_into(&mut self.particle_scratch);
            self.particle_renderer.prepare(
                &self.device,
                &self.queue,
                mvp,
                self.camera_pos,
                &self.particle_scratch,
                fog,
                fog_start,
                fog_end,
            );
            self.shadows.prepare(&self.queue, mvp);
            self.overlay.prepare(
                &self.device,
                &self.queue,
                self.size.width,
                self.size.height,
                self.environment,
            );
            // Block entities : conversion données → instances → géométrie.
            // `GameTime` du shader `rendertype_end_portal` = fraction de journée
            // (`RenderSystem.setShaderGameTime(gameTime, partialTick)`).
            // `set_time_of_day` reçoit déjà la fraction (sans `partialTick`,
            // écart < 1/24000 par tick, sans effet visible).
            let game_time = self.sky.day_fraction();
            self.block_entities
                .set_camera(self.camera_view_yaw, self.camera_view_pitch);
            self.block_entities
                .prepare(&self.device, &self.queue, self.animation_time, game_time);
            // Reflet des items de cadres (décorations, même passe).
            self.glint.set_decorations(
                &self.device,
                &self.queue,
                self.block_entities.decoration_glint(),
            );
        }

        let t_encode = std::time::Instant::now();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });
        if let Some(q) = &self.gpu_query {
            encoder.write_timestamp(q, 0);
        }

        // Pass 1: Chunks 3D - Opaque (le ciel est dessiné dans la même passe,
        // avant le terrain, comme `LevelRenderer.renderLevel`).
        let terrain_pass_start = std::time::Instant::now();
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Chunk Render Pass (Opaque)"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // Couleur de clear = couleur de brouillard Vanilla
                        // (`FogRenderer.setupColor` → `RenderSystem.clearColor`).
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: fog[0] as f64,
                            g: fog[1] as f64,
                            b: fog[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            if self.panorama_visible {
                // Fond : cubemap panorama (menu principal)
                self.panorama.draw(&mut render_pass);
            } else {
                // Ciel : disque clair, bande d'horizon, soleil/lune, étoiles,
                // disque sombre (`LevelRenderer.renderSky`).
                self.sky.draw(&mut render_pass);
                render_pass.set_pipeline(&self.render_pipeline);
                render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                // Lightmap 16×16 (`LightTexture`, shader `@group(1)`).
                render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);

                // Tous les chunks opaques vivent dans une seule arène, mais les
                // indices sont **u16 locaux à la section** : un draw par section
                // avec son `base_vertex` et son origine (`instance_index`). Le
                // multi-draw indirect reste utilisé quand la feature
                // `INDIRECT_FIRST_INSTANCE` est disponible.
                self.opaque_draw_scratch.clear();
                let no_terrain = std::env::var("MC_NO_TERRAIN").is_ok();
                if !no_terrain {
                    for &i in &self.visible_chunks {
                        let chunk_data = &self.chunk_data[i];
                        if chunk_data.opaque_index_count > 0 {
                            self.opaque_draw_scratch.push((
                                chunk_data.opaque_first_index,
                                chunk_data.opaque_index_count,
                                chunk_data.opaque_base_vertex,
                                i as u32,
                            ));
                            // Section > 65 536 sommets : plages rebasées
                            // supplémentaires, dessinées avec le même buffer
                            // d'arène et la même origine d'instance.
                            for range in &chunk_data.opaque_extra_ranges {
                                self.opaque_draw_scratch.push((
                                    range.first_index,
                                    range.index_count,
                                    range.base_vertex,
                                    i as u32,
                                ));
                            }
                        }
                    }
                }
                let t_drawlists = std::time::Instant::now();
                self.drawlists_ms_last_frame = t_drawlists.elapsed().as_secs_f32() * 1000.0;
                self.opaque_draws_last_frame = self.opaque_draw_scratch.len();
                if !self.opaque_draw_scratch.is_empty() {
                    render_pass.set_vertex_buffer(0, self.opaque_arena.vertex_buffer().slice(..));
                    render_pass.set_index_buffer(
                        self.opaque_arena.index_buffer().slice(..),
                        wgpu::IndexFormat::Uint16,
                    );
                    if self.multi_draw_indirect {
                        self.opaque_indirect_args.clear();
                        self.opaque_indirect_args
                            .extend(self.opaque_draw_scratch.iter().map(
                                |&(first, count, base, origin)| {
                                    [count, 1, first, base as u32, origin]
                                },
                            ));
                        Renderer::reserve_indirect_args(
                            &self.device,
                            &mut self.opaque_indirect_buffer,
                            self.opaque_indirect_args.len(),
                        );
                        self.queue.write_buffer(
                            &self.opaque_indirect_buffer,
                            0,
                            bytemuck::cast_slice(&self.opaque_indirect_args),
                        );
                        render_pass.multi_draw_indexed_indirect(
                            &self.opaque_indirect_buffer,
                            0,
                            self.opaque_indirect_args.len() as u32,
                        );
                        self.opaque_draws_last_frame = 1;
                    } else {
                        for &(first, count, base, origin) in &self.opaque_draw_scratch {
                            render_pass.draw_indexed(
                                first..first + count,
                                base,
                                origin..origin + 1,
                            );
                        }
                    }
                }

                // Couche `cutout` Vanilla (`RenderType.cutout`) : après le
                // solide/cutoutMipped, mêmes pipeline/profondeur, sampler GUI
                // sans mip (LOD 0) pour ne pas faire disparaître les pixels fins.
                if self
                    .visible_chunks
                    .iter()
                    .any(|&i| self.chunk_data[i].cutout_index_count > 0)
                {
                    render_pass.set_bind_group(0, &self.cutout_bind_group, &[]);
                    for &i in &self.visible_chunks {
                        let chunk = &self.chunk_data[i];
                        if chunk.cutout_index_count == 0 {
                            continue;
                        }
                        let (Some(vb), Some(ib)) =
                            (&chunk.cutout_vertex_buffer, &chunk.cutout_index_buffer)
                        else {
                            continue;
                        };
                        render_pass.set_vertex_buffer(0, vb.slice(..));
                        render_pass.set_index_buffer(ib.slice(..), chunk.cutout_index_format);
                        let slot = i as u32;
                        render_pass.draw_indexed(
                            0..chunk.cutout_index_count,
                            0,
                            slot..slot + 1,
                        );
                    }
                }

                // Couche LOD lointaine : après les chunks pleine résolution
                // (et le cutout), même passe de profondeur, pipeline opaque
                // dédié. Chaque colonne porte son origine dans le buffer
                // storage via `instance_index = index d'ordre`.
                if !self.lod_layer.visible().is_empty() {
                    if let Some((lod_vb, lod_ib)) = self.lod_layer.arena_buffers() {
                        render_pass.set_pipeline(&self.lod_pipeline);
                        render_pass.set_bind_group(0, &self.lod_bind_group, &[]);
                        render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
                        render_pass.set_vertex_buffer(0, lod_vb.slice(..));
                        render_pass
                            .set_index_buffer(lod_ib.slice(..), super::lod_render::LOD_INDEX_FORMAT);
                        if self.multi_draw_indirect {
                            self.lod_layer.build_indirect_args(&mut self.lod_indirect_args);
                            if !self.lod_indirect_args.is_empty() {
                                Renderer::reserve_indirect_args(
                                    &self.device,
                                    &mut self.lod_indirect_buffer,
                                    self.lod_indirect_args.len(),
                                );
                                self.queue.write_buffer(
                                    &self.lod_indirect_buffer,
                                    0,
                                    bytemuck::cast_slice(&self.lod_indirect_args),
                                );
                                render_pass.multi_draw_indexed_indirect(
                                    &self.lod_indirect_buffer,
                                    0,
                                    self.lod_indirect_args.len() as u32,
                                );
                                self.lod_draws_last_frame = 1;
                            } else {
                                self.lod_draws_last_frame = 0;
                            }
                        } else {
                            let mut calls = 0usize;
                            for &order_index in self.lod_layer.visible() {
                                let Some(range) = self.lod_layer.range_at(order_index) else {
                                    continue;
                                };
                                let instance = order_index as u32;
                                render_pass.draw_indexed(
                                    range.first_index
                                        ..range.first_index + range.index_count,
                                    range.base_vertex,
                                    instance..instance + 1,
                                );
                                calls += 1;
                            }
                            self.lod_draws_last_frame = calls;
                        }
                    }
                }
            }
        }
        terrain_encode += terrain_pass_start.elapsed();

        // Pass 1b: Entités d'items au sol (drops), cubes texturés en espace monde
        let entity_pass_start = std::time::Instant::now();
        if self.item_index_count > 0 {
            // Structure complète (MVP + brouillard + caméra + lumière) : un
            // write du seul MVP laissait fog_start/fog_end à 0 → items noirs.
            let uniforms = self.scene_uniforms(mvp);
            self.queue
                .write_buffer(&self.item_ubo, 0, bytemuck::bytes_of(&uniforms));
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Item Entity Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_pipeline(&self.render_pipeline);
            render_pass.set_bind_group(0, &self.item_bind_group, &[]);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.item_vertex_buffer.slice(..));
            render_pass
                .set_index_buffer(self.item_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            // Slot d'origine auxiliaire 1 = items au sol.
            render_pass.draw_indexed(0..self.item_index_count, 0, 1..2);
            // Reflet d'enchantement (`RenderType.glintDirect`) : seconde passe
            // additive sur les mêmes pixels (profondeur `EQUAL`).
            if self.glint.item_index_count() > 0 {
                self.glint.draw_items(&mut render_pass);
            }
        }

        // Pass 1b2: Entités non-vivantes (flèches, items lancés, TNT, blocs
        // tombants). Même pipeline/atlas/UBO que les items, origine auxiliaire 2.
        if self.projectile_index_count > 0 {
            let uniforms = self.scene_uniforms(mvp);
            self.queue
                .write_buffer(&self.item_ubo, 0, bytemuck::bytes_of(&uniforms));
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Projectile Entity Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_pipeline(&self.render_pipeline);
            render_pass.set_bind_group(0, &self.item_bind_group, &[]);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.projectile_vertex_buffer.slice(..));
            render_pass.set_index_buffer(
                self.projectile_index_buffer.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            // Slot d'origine auxiliaire 2 = projectiles/TNT/blocs tombants.
            render_pass.draw_indexed(0..self.projectile_index_count, 0, 2..3);
            // Reflet des items lancés (`RenderType.glintDirect`).
            if self.glint.projectile_index_count() > 0 {
                self.glint.draw_projectile(&mut render_pass);
            }
        }

        // Pass 1b2t: Silhouettes lumineuses (`Glowing`, `isCurrentlyGlowing`).
        // Dessinées avant la passe des entités, à travers les murs (profondeur
        // `Always`, sans écriture) : la couleur vient de `Entity.getTeamColor()`
        // portée par la teinte des sommets ; la passe texturée qui suit recouvre
        // la silhouette là où l'entité est visible.
        let glow_index_total: u32 = self
            .entity_glow_batches
            .iter()
            .filter(|batch| batch.index_count > 0)
            .map(|batch| batch.index_count)
            .sum();
        if glow_index_total > 0 {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Entity Glow Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_pipeline(&self.entity_glow_pipeline);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.entity_glow_vertex_buffer.slice(..));
            render_pass.set_index_buffer(
                self.entity_glow_index_buffer.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            for batch in &self.entity_glow_batches {
                if batch.index_count == 0 {
                    continue;
                }
                render_pass.set_bind_group(
                    0,
                    self.entity_layer_bind_group(
                        &batch.texture_path,
                        batch.item_atlas,
                        batch.energy_swirl,
                    ),
                    &[],
                );
                render_pass.draw_indexed(
                    batch.first_index..batch.first_index + batch.index_count,
                    0,
                    0..1,
                );
            }
        }

        // Pass 1b3: Entités articulées (modèles Vanilla texturés, espace monde).
        // Dessinées après les chunks et les items, avant l'outline/GUI, avec le
        // même UBO caméra/brouillard que les chunks. **Une texture par plage** :
        // variante de base + overlays + équipement, groupés par chemin.
        let entity_index_total: u32 = self
            .entity_layer_batches
            .iter()
            .filter(|batch| batch.index_count > 0)
            .map(|batch| batch.index_count)
            .sum();
        if entity_index_total > 0 {
            // Bind groups déjà garantis par `set_entities_layers` (créés
            // uniquement quand les lots changent) : aucun clone ni mutation du
            // cache par frame.
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Entity Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_pipeline(&self.entity_pipeline);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.entity_vertex_buffer.slice(..));
            render_pass.set_index_buffer(
                self.entity_index_buffer.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            for batch in self
                .entity_layer_batches
                .iter()
                .filter(|b| !b.emissive && !b.energy_swirl)
            {
                // Lots vides (entité sans géométrie après filtrage) : aucun draw.
                if batch.index_count == 0 {
                    continue;
                }
                render_pass.set_bind_group(
                    0,
                    self.entity_layer_bind_group(&batch.texture_path, batch.item_atlas, false),
                    &[],
                );
                render_pass.draw_indexed(
                    batch.first_index..batch.first_index + batch.index_count,
                    0,
                    0..1,
                );
            }
            // Couches émissives (`WardenEmissiveLayer`, `entityTranslucentEmissive`) :
            // par-dessus le modèle de base, sans écriture de profondeur, mélange
            // alpha et alpha `tint.a` (pulsations, tentacules, cœur).
            if self.entity_layer_batches.iter().any(|b| b.emissive && b.index_count > 0) {
                render_pass.set_pipeline(&self.entity_emissive_pipeline);
                for batch in self.entity_layer_batches.iter().filter(|b| b.emissive) {
                    if batch.index_count == 0 {
                        continue;
                    }
                    render_pass.set_bind_group(
                        0,
                        self.entity_layer_bind_group(&batch.texture_path, batch.item_atlas, false),
                        &[],
                    );
                    render_pass.draw_indexed(
                        batch.first_index..batch.first_index + batch.index_count,
                        0,
                        0..1,
                    );
                }
                render_pass.set_pipeline(&self.entity_pipeline);
            }
            // Couches « énergie swirl » (`CreeperPowerLayer`, `WitherArmorLayer`,
            // `RenderType.energySwirl`) : additif `ONE/ONE`, sans culling ni
            // écriture de profondeur, sans lightmap.
            if self
                .entity_layer_batches
                .iter()
                .any(|b| b.energy_swirl && b.index_count > 0)
            {
                render_pass.set_pipeline(&self.entity_swirl_pipeline);
                for batch in self.entity_layer_batches.iter().filter(|b| b.energy_swirl) {
                    if batch.index_count == 0 {
                        continue;
                    }
                    render_pass.set_bind_group(
                        0,
                        self.entity_layer_bind_group(
                            &batch.texture_path,
                            batch.item_atlas,
                            true,
                        ),
                        &[],
                    );
                    render_pass.draw_indexed(
                        batch.first_index..batch.first_index + batch.index_count,
                        0,
                        0..1,
                    );
                }
                render_pass.set_pipeline(&self.entity_pipeline);
            }
            // Armures enchantées (`HumanoidArmorLayer.renderGlint`) : reflet
            // additif sur les mêmes pixels (profondeur `EQUAL`).
            if self.glint.armor_index_count() > 0 {
                self.glint.draw_armor(&mut render_pass);
            }
        }

        // Pass 1b3b: Block entities dynamiques (coffres animés, panneaux,
        // bannières, beacon, conduit, livre, cloche, shulker, feu de camp,
        // spawner, portail de l'End). Même UBO caméra/brouillard et même atlas
        // que les chunks ; mélange alpha pour les plans translucides.
        if !self.panorama_visible && self.block_entities.index_count() > 0 {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Block Entity Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_pipeline(self.block_entities.pipeline());
            render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            self.block_entities.draw(&mut render_pass);
            // Reflet d'enchantement des items de cadres
            // (`ItemFrameRenderer` → `getFoilBufferDirect`) : seconde passe
            // additive à profondeur `EQUAL`.
            if self.glint.decoration_index_count() > 0 {
                self.glint.draw_decorations(&mut render_pass);
            }
        }

        // Pass 1b3a: Modèle de joueur 3ᵉ personne (skin `steve.png` + animation
        // Vanilla), rendu avec les entités **avant** la couche translucide
        // (`LevelRenderer.renderLevel`) pour que l'eau le teinte comme les
        // autres entités. Géométrie monde reconstruite chaque frame par
        // `set_player_pose` ; le bind group porte le skin et l'UBO
        // caméra/brouillard partagé avec les chunks.
        if self.player_visible && !self.player_first_person && self.player_index_count > 0 {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Player Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_pipeline(&self.player_pipeline);
            render_pass.set_bind_group(0, &self.player_bind_group, &[]);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.player_vertex_buffer.slice(..));
            render_pass.set_index_buffer(
                self.player_index_buffer.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            render_pass.draw_indexed(0..self.player_index_count, 0, 0..1);

            // Équipement du joueur (armure + deux mains) : même passe et
            // profondeur, pipeline des entités, une plage par texture.
            if !self.player_held_segments.is_empty() {
                if let (Some(vb), Some(ib)) = (
                    &self.player_held_vertex_buffer,
                    &self.player_held_index_buffer,
                ) {
                    render_pass.set_pipeline(&self.entity_pipeline);
                    render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
                    render_pass.set_vertex_buffer(0, vb.slice(..));
                    render_pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    for segment in &self.player_held_segments {
                        render_pass.set_bind_group(
                            0,
                            self.entity_layer_bind_group(
                                &segment.texture_path,
                                segment.item_atlas,
                                false,
                            ),
                            &[],
                        );
                        render_pass.draw_indexed(
                            segment.first_index..segment.first_index + segment.index_count,
                            0,
                            0..1,
                        );
                    }
                }
            }
        }

        // Reflet de l'armure du joueur : seconde passe additive sur la même
        // profondeur (`armorEntityGlint`), après le modèle et l'équipement.
        if self.player_visible
            && !self.player_first_person
            && self.player_index_count > 0
            && self.glint.player_index_count() > 0
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Player Glint Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            self.glint.draw_player(&mut render_pass);
        }

        // Pass 1b3a2: Ombres portées des entités (`misc/shadow.png`) — quads au
        // sol, test de profondeur actif, pas d'écriture (décalque).
        if !self.panorama_visible && self.shadows.count() > 0 {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Entity Shadow Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            self.shadows.draw(&mut render_pass);
        }

        // Pass 1b3a3: Particules (quads instanciés, `ParticleSystem::render_data`).
        if !self.panorama_visible && self.particle_renderer.count() > 0 {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Particle Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            self.particle_renderer.draw(&mut render_pass);
        }
        entity_encode += entity_pass_start.elapsed();

        // Pass 1b3b: Chunks 3D - Transparent (eau, verre). Dessinés **après**
        // les entités (Vanilla `LevelRenderer.renderLevel` : la couche
        // `translucent` vient après `renderEntity`), pour que l'eau teinte les
        // entités qu'elle recouvre. Le test de profondeur reste actif : l'eau
        // derrière une entité est rejetée, l'eau devant la teinte.
        let transparent_pass_start = std::time::Instant::now();
        if !self.panorama_visible && std::env::var("MC_NO_TERRAIN").is_err() {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Chunk Render Pass (Transparent)"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            render_pass.set_pipeline(&self.transparent_pipeline);
            render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);

            let mut tdraws = 0usize;
            for &i in &self.visible_chunks {
                let chunk_data = &self.chunk_data[i];
                if let (Some(ref transparent_vb), Some(ref transparent_ib)) = (
                    &chunk_data.transparent_vertex_buffer,
                    &chunk_data.transparent_index_buffer,
                ) {
                    if chunk_data.transparent_index_count > 0 {
                        render_pass.set_vertex_buffer(0, transparent_vb.slice(..));
                        render_pass.set_index_buffer(
                            transparent_ib.slice(..),
                            chunk_data.transparent_index_format,
                        );
                        // Origine de section via `instance_index` (même table
                        // que l'opaque), buffer transparent local à la section.
                        let slot = i as u32;
                        render_pass.draw_indexed(
                            0..chunk_data.transparent_index_count,
                            0,
                            slot..slot + 1,
                        );
                        tdraws += 1;
                    }
                }
            }
            self.transparent_draws_last_frame = tdraws;
            self.transparent_sections_last_frame = self
                .chunk_data
                .iter()
                .filter(|c| c.transparent_index_count > 0)
                .count();
        }
        terrain_encode += transparent_pass_start.elapsed();

        // Pass 1b4: Nuages (`LevelRenderer.renderClouds`) — dessinés après le
        // terrain et les entités comme Vanilla, avec écriture de profondeur et
        // alpha blending (option « Clouds » : Off/Fast/Fancy).
        if !self.panorama_visible
            && self.dimension == crate::world::gen::dimension::Dimension::Overworld
            && self.clouds.mode() != super::clouds::CLOUD_OFF
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Clouds Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            self.clouds.draw(&mut render_pass);
        }

        // Pass 1b5: Pluie / neige (`LevelRenderer.renderSnowAndRain`) — colonnes
        // de particules autour du joueur, sans écriture de profondeur.
        if !self.panorama_visible
            && self.dimension == crate::world::gen::dimension::Dimension::Overworld
            && self.sky.levels().0 > 0.0
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Weather Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            self.weather.draw(&mut render_pass);
        }

        // Pass 1b5b: Bordure du monde (`LevelRenderer.renderWorldBorder`) —
        // juste après la pluie/neige, sans écriture de profondeur, en toutes
        // dimensions (`prepare` a vidé la géométrie si la caméra est loin).
        if !self.panorama_visible && self.world_border.quad_count() > 0 {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("World Border Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            self.world_border.draw(&mut render_pass);
        }

        // Pass 1b6: Éclairs (`RenderType.lightning`) — quads additifs, après
        // la pluie/neige, avec écriture de profondeur (`COLOR_DEPTH_WRITE`).
        if !self.panorama_visible
            && self.dimension == crate::world::gen::dimension::Dimension::Overworld
            && self.lightning.bolt_count() > 0
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Lightning Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            self.lightning.draw(&mut render_pass);
        }

        // Pass 1c: Overlay de minage + contour du bloc visé (même passe, même
        // depth buffer). Les sommets sont en coordonnées monde dans des vertex
        // buffers uniques, réécrits seulement quand la cible change. Surtout pas
        // un `write_buffer` par boîte : plusieurs écritures du même UBO dans une
        // frame ne laisseraient que la dernière avant l'exécution des passes.
        //
        // Ordre : overlay de fissures AVANT le contour. C'est l'ordre Vanilla :
        // les quads `RenderType.crumbling` sont dessinés avec les chunks, puis
        // `LevelRenderer.renderHitOutline` passe par-dessus.
        self.sync_outline_geometry();
        self.sync_destroy_geometry();
        let draw_outline = self.targeted_block.is_some() && self.outline_vertex_count > 0;
        let draw_destroy = self.destroy_vertex_count > 0 && self.destroy_index_count > 0;
        // Aides F3 (hitboxes / bordures de chunks) : lignes monde, même MVP
        // caméra. Aucun sommet si les toggles sont désactivés.
        let draw_debug = self.debug_lines.vertex_count() > 0;
        if draw_outline || draw_destroy || draw_debug {
            // MVP caméra tel quel (les sommets sont déjà en espace monde) :
            // une seule écriture de chaque UBO par frame.
            if draw_outline {
                self.queue
                    .write_buffer(&self.outline_ubo, 0, bytemuck::cast_slice(mvp));
            }
            if draw_debug {
                self.queue
                    .write_buffer(self.debug_lines.ubo(), 0, bytemuck::cast_slice(mvp));
            }
            if draw_destroy {
                // MVP + bord gauche du stade courant dans l'atlas 160x16.
                let stage = super::destroy::destroy_stage(self.destroy_progress).unwrap_or(0);
                let uniforms = super::destroy::DestroyUniforms {
                    mvp: *mvp,
                    uv_min: [super::destroy::destroy_uv_min(stage), 0.0],
                    _pad: [0.0; 2],
                };
                self.queue
                    .write_buffer(&self.destroy_ubo, 0, bytemuck::bytes_of(&uniforms));
            }

            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Block Overlay Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            // Fissures du minage d'abord (sous le contour, cf. Vanilla).
            if draw_destroy {
                render_pass.set_pipeline(&self.destroy_pipeline);
                render_pass.set_bind_group(0, &self.destroy_bind_group, &[]);
                render_pass.set_vertex_buffer(0, self.destroy_vertex_buffer.slice(..));
                render_pass.set_index_buffer(
                    self.destroy_index_buffer.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                render_pass.draw_indexed(0..self.destroy_index_count, 0, 0..1);
            }

            if draw_outline {
                render_pass.set_pipeline(&self.outline_pipeline);
                render_pass.set_bind_group(0, &self.outline_bind_group, &[]);
                render_pass.set_vertex_buffer(0, self.outline_vertex_buffer.slice(..));
                render_pass.draw(0..self.outline_vertex_count, 0..1);
            }

            // Hitboxes / bordures de chunks : sous le contour de bloc, après
            // les entités (ordre Vanilla `renderDebug`).
            if draw_debug {
                self.debug_lines.draw(&mut render_pass);
            }
        }

        // Pass 1e: Bloc tenu en main (vue 1ère personne, espace caméra, profondeur réinitialisée)
        // + objet d'activation (totem) : même passe, MVP GUI séparé.
        let activation = self.item_activation_mvp();
        let has_arm = self.hand_visible
            && self.player_visible
            && self.player_first_person
            && self.player_index_count > 0;
        let has_hand = self.hand_visible && self.hand_index_count > 0;
        if has_arm || has_hand || activation.is_some() {
            // Même correctif que les items : UBO complet, sans brouillard et
            // en pleine lumière (la main vit dans l'espace caméra). La pose
            // d'animation (`hand_transform`) est appliquée avant la projection.
            if has_arm {
                // Bras nu : géométrie déjà en espace caméra (avec son coup),
                // projection FOV fixe 70° + bob, sans `hand_transform` (qui
                // anime l'objet tenu).
                let arm_uniforms = self.hand_uniforms(&self.hand_mvp);
                self.queue.write_buffer(
                    &self.player_hand_ubo,
                    0,
                    bytemuck::bytes_of(&arm_uniforms),
                );
            }
            let mvp = crate::render::mat4_mul(&self.hand_mvp, &self.hand_transform);
            let uniforms = self.hand_uniforms(if has_hand {
                &mvp
            } else {
                &crate::render::MAT4_IDENTITY
            });
            self.queue
                .write_buffer(&self.hand_ubo, 0, bytemuck::bytes_of(&uniforms));
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Hand Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            render_pass.set_pipeline(&self.render_pipeline);
            if has_arm {
                render_pass.set_pipeline(&self.player_pipeline);
                render_pass.set_bind_group(0, &self.player_hand_bind_group, &[]);
                render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
                render_pass.set_vertex_buffer(0, self.player_vertex_buffer.slice(..));
                render_pass.set_index_buffer(
                    self.player_index_buffer.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                render_pass.draw_indexed(0..self.player_index_count, 0, 0..1);
            }
            render_pass.set_pipeline(&self.render_pipeline);
            render_pass.set_bind_group(0, &self.hand_bind_group, &[]);
            render_pass.set_bind_group(1, &self.lightmap.bind_group, &[]);
            if has_hand {
                render_pass.set_vertex_buffer(0, self.hand_vertex_buffer.slice(..));
                render_pass
                    .set_index_buffer(self.hand_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..self.hand_index_count, 0, 0..1);
                // Reflet d'enchantement de l'item tenu (`ItemInHandRenderer` →
                // `RenderType.glintDirect`) : UBO main dédié (MVP caméra + pose,
                // sans brouillard), profondeur `EQUAL`.
                if self.glint.hand_index_count() > 0 {
                    self.glint.prepare_hand(
                        &self.queue,
                        &mvp,
                        self.animation_time as f64 * 1000.0,
                        self.glint_speed,
                        self.glint_strength,
                    );
                    self.glint.draw_hand(&mut render_pass);
                }
            }
            // `GameRenderer.renderItemActivationAnimation` : objet FIXED au
            // centre de l'écran (projection GUI orthographique).
            if let (Some(amvp), Some(vb), Some(ib)) = (
                activation,
                self.activation_vertex_buffer.as_ref(),
                self.activation_index_buffer.as_ref(),
            ) {
                let uniforms = self.hand_uniforms(&amvp);
                self.queue
                    .write_buffer(&self.hand_ubo, 0, bytemuck::bytes_of(&uniforms));
                render_pass.set_vertex_buffer(0, vb.slice(..));
                render_pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..self.activation_index_count, 0, 0..1);
            }
        }

        // Pass 2: Crosshair (2D, no depth)
        if self.crosshair_visible {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Crosshair Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            // Le viseur est un plus Vanilla de 9×9 pixels GUI : la géométrie
            // dépend de la taille de la fenêtre et de l'échelle GUI, donc elle
            // est recalculée puis réécrite ici (12 sommets, 2 quads).
            let gui_scale = crate::ui::gui_scale(self.size.width, self.size.height);
            let vertices = super::pipelines::crosshair_vertices(
                self.size.width as f32,
                self.size.height as f32,
                gui_scale,
            );
            self.queue.write_buffer(
                &self.crosshair_vertex_buffer,
                0,
                bytemuck::cast_slice(&vertices),
            );

            render_pass.set_pipeline(&self.crosshair_pipeline);
            render_pass.set_vertex_buffer(0, self.crosshair_vertex_buffer.slice(..));
            render_pass.draw(0..super::pipelines::CROSSHAIR_VERTEX_COUNT, 0..1);
        }

        // Pass 2b: Overlays plein écran Vanilla (`GameRenderer.renderScreenEffect` :
        // eau, lave, poudre de neige, portail, vignette), après le viseur et
        // avant le HUD, sans profondeur.
        if !self.panorama_visible && self.overlay.count() > 0 {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Screen Overlay Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            self.overlay.draw(&mut render_pass);
        }

        // Pass 3: Interface 2D (menus, HUD, texte). L'aperçu du joueur de
        // l'inventaire s'insère entre le fond de conteneur et les slots
        // (Vanilla `InventoryScreen.renderBg`), pas après tout le GUI.
        if self.player_preview_rect.is_some() && self.player_preview_gui_split.is_some() {
            encoder = self.render_gui_with_preview(encoder, &view);
        } else {
            self.gui
                .render(&self.device, &self.queue, &mut encoder, &view);
            self.render_player_preview(&mut encoder, &view);
        }

        self.terrain_ms_last_frame = terrain_encode.as_secs_f32() * 1000.0;
        self.entity_ms_last_frame = entity_encode.as_secs_f32() * 1000.0;

        if let (Some(q), Some(buf), Some(readback)) =
            (&self.gpu_query, &self.gpu_resolve, &self.gpu_readback)
        {
            encoder.write_timestamp(q, 1);
            encoder.resolve_query_set(q, 0..2, buf, 0);
            encoder.copy_buffer_to_buffer(buf, 0, readback, 0, 16);
        }
        self.encode_ms_last_frame = t_encode.elapsed().as_secs_f32() * 1000.0;
        let t_submit = std::time::Instant::now();
        self.queue.submit(std::iter::once(encoder.finish()));
        self.submit_ms_last_frame = t_submit.elapsed().as_secs_f32() * 1000.0;
        if let (Some(_), Some(buf)) = (&self.gpu_query, &self.gpu_readback) {
            let slice = buf.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::Maintain::Wait);
            let mapped = slice.get_mapped_range();
            if mapped.len() >= 16 {
                let start = u64::from_le_bytes(mapped[0..8].try_into().unwrap());
                let end = u64::from_le_bytes(mapped[8..16].try_into().unwrap());
                let period = self.queue.get_timestamp_period() as f64;
                self.gpu_ms_last_frame = ((end.saturating_sub(start)) as f64 * period / 1e6) as f32;
            }
            drop(mapped);
            buf.unmap();
        }
        let t_present = std::time::Instant::now();
        output.present();
        self.present_ms_last_frame = t_present.elapsed().as_secs_f32() * 1000.0;

        Ok(())
    }

    /// Met à jour le vertex buffer du contour quand le bloc visé (position ou
    /// shape) change ; sans cible, le dessin est désactivé (`count = 0`).
    ///
    /// Les sommets sont construits en **coordonnées monde** (position du bloc +
    /// boîtes de collision locales de l'**état**) : un seul `draw`, MVP caméra
    /// inchangé, et aucun `write_buffer` par boîte (cf. le piège des écritures
    /// multiples d'un même UBO dans une frame).
    fn sync_outline_geometry(&mut self) {
        let Some(pos) = self.targeted_block else {
            self.outline_shape_key = None;
            self.outline_vertex_count = 0;
            return;
        };

        // L'état du bloc vient du side-channel du raycast (`app/frame.rs` ne
        // passe que la position à `set_targeted_block`). À défaut (cache périmé),
        // repli sur l'état d'air (shape vide → cube plein dans le constructeur).
        let state =
            crate::world::raycast::last_hit_state(pos).unwrap_or(crate::world::chunk::BLOCK_AIR);
        let key = (pos, state);
        if self.outline_shape_key == Some(key) {
            return; // rien n'a changé : aucun upload GPU
        }

        let vertices = super::pipelines::outline_line_vertices_for_state(state, pos);
        if vertices.len() > self.outline_vertex_capacity {
            let capacity = vertices.len().next_power_of_two();
            self.outline_vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Outline Vertex Buffer (grown)"),
                size: (capacity * std::mem::size_of::<[f32; 3]>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.outline_vertex_capacity = capacity;
        }
        self.queue.write_buffer(
            &self.outline_vertex_buffer,
            0,
            bytemuck::cast_slice(&vertices),
        );
        self.outline_vertex_count = vertices.len() as u32;
        self.outline_shape_key = Some(key);
    }

    /// Met à jour les buffers GPU (vertex + index) de l'overlay de minage quand
    /// la cible (position, ID) change ; sans cible ou sans progression, le
    /// dessin est désactivé (`count = 0`).
    ///
    /// Le **stade** n'entre pas dans la clé : la géométrie ne dépend que du bloc
    /// (position + boîtes de collision), le stade est porté par l'UBO, réécrit à
    /// chaque frame où l'overlay est visible. Les buffers ne sont donc jamais
    /// recréés/réécrits tant que `(position, block_id)` ne bouge pas.
    fn sync_destroy_geometry(&mut self) {
        let key = super::destroy::destroy_geometry_key(self.destroy_target, self.destroy_progress);
        if key == self.destroy_key {
            return; // rien n'a changé : aucun upload GPU
        }
        self.destroy_key = key;

        let Some(((x, y, z), block_id)) = key else {
            // Cible absente ou progression nulle : overlay masqué.
            self.destroy_vertex_count = 0;
            self.destroy_index_count = 0;
            return;
        };

        let vertices = super::destroy::destroy_vertices(block_id, (x, y, z));
        let indices = super::destroy::destroy_indices(vertices.len());
        if vertices.len() > self.destroy_vertex_capacity {
            let capacity = vertices.len().next_power_of_two();
            self.destroy_vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Destroy Vertex Buffer (grown)"),
                size: (capacity * std::mem::size_of::<super::destroy::DestroyVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.destroy_vertex_capacity = capacity;
        }
        if indices.len() > self.destroy_index_capacity {
            let capacity = indices.len().next_power_of_two();
            self.destroy_index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Destroy Index Buffer (grown)"),
                size: (capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.destroy_index_capacity = capacity;
        }
        self.queue.write_buffer(
            &self.destroy_vertex_buffer,
            0,
            bytemuck::cast_slice(&vertices),
        );
        self.queue.write_buffer(
            &self.destroy_index_buffer,
            0,
            bytemuck::cast_slice(&indices),
        );
        self.destroy_vertex_count = vertices.len() as u32;
        self.destroy_index_count = indices.len() as u32;
    }
}

/// Empreinte FNV-1a du chemin multi-couches (famille, pose, variante, équipement
/// et animation). Deux empreintes égales ⇒ mêmes sommets/textures, donc aucun
/// ré-upload GPU.
fn entity_layers_fingerprint(
    entities: &[crate::render::entity::EntityRenderData],
    visuals: &[crate::render::entity::EntityVisualData],
) -> u64 {
    use std::hash::{Hash, Hasher};

    fn mix(h: &mut u64, value: u64) {
        *h ^= value;
        *h = h.wrapping_mul(0x100_0000_01b3);
    }

    fn mix_str(h: &mut u64, text: &str) {
        mix(h, text.len() as u64);
        for byte in text.bytes() {
            mix(h, byte as u64);
        }
    }

    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    mix(&mut h, entities.len() as u64);
    for (index, entity) in entities.iter().enumerate() {
        mix(&mut h, entity.model.index() as u64);
        for value in entity.position {
            mix(&mut h, value.to_bits() as u64);
        }
        for value in [
            entity.yaw,
            entity.head_yaw,
            entity.head_pitch,
            entity.limb_swing,
            entity.limb_swing_amount,
            entity.scale,
        ] {
            mix(&mut h, value.to_bits() as u64);
        }
        for value in entity.renderer_scale {
            mix(&mut h, value.to_bits() as u64);
        }

        let visual = visuals.get(index).copied().unwrap_or_default();
        if let Some(path) = visual.variant.texture_path() {
            mix_str(&mut h, path);
        }
        for (path, tint) in visual.variant.overlay_entries() {
            mix_str(&mut h, path);
            for value in tint {
                mix(&mut h, value.to_bits() as u64);
            }
        }
        let mut equipment = std::collections::hash_map::DefaultHasher::new();
        visual.equipment.hash(&mut equipment);
        mix(&mut h, equipment.finish());

        let animation = visual.animation;
        for value in [
            animation.attack_ticks,
            animation.hurt_time,
            animation.death_time,
            animation.creeper_swell,
            animation.shulker_peek,
            animation.age_in_ticks,
            animation.warden_tendril_animation,
            animation.warden_heart_animation,
        ] {
            mix(&mut h, value.to_bits() as u64);
        }
        for flag in [
            animation.sitting,
            animation.sleeping,
            animation.eating,
            animation.using_item,
            animation.swimming,
            animation.elytra_flying,
        ] {
            mix(&mut h, flag as u64);
        }
        // Lightmap : un changement de torche/lampe doit ré-uploader les sommets.
        mix(&mut h, visual.light.map_or(u64::MAX, |l| l as u64));
        // Silhouette lumineuse (`Glowing`) : la couleur d'équipe change la passe.
        match visual.glowing {
            None => mix(&mut h, 0),
            Some(color) => {
                mix(&mut h, 1);
                for value in color {
                    mix(&mut h, value.to_bits() as u64);
                }
            }
        }
    }
    h
}

/// Clé du cache de textures de couches (un objet tenu vit dans l'atlas GUI).
fn entity_layer_cache_key(path: &str, item_atlas: bool, energy_swirl: bool) -> String {
    match (item_atlas, energy_swirl) {
        (true, _) => format!("atlas:{path}"),
        (false, true) => format!("swirl:{path}"),
        (false, false) => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ordre Vanilla : fond GUI → aperçu joueur → slots/items/textes/tooltips.
    #[test]
    fn preview_draw_plan_splits_background_before_foreground() {
        let plan = gui_preview_draw_plan(120, Some(42));
        assert_eq!(plan.background, 0..42);
        assert_eq!(plan.foreground, 42..120);
        assert_eq!(plan.background.end, plan.foreground.start);
        assert!(plan.background.is_empty() == false);
        assert!(plan.foreground.is_empty() == false);
    }

    /// La frontière est alignée sur une quad complète (6 sommets) et bornée au
    /// nombre réel de sommets : aucun sprite n'est coupé.
    #[test]
    fn preview_draw_plan_aligns_and_clamps_split() {
        let plan = gui_preview_draw_plan(120, Some(44));
        assert_eq!(plan.background, 0..42);
        assert_eq!(plan.foreground, 42..120);

        let plan = gui_preview_draw_plan(120, Some(9999));
        assert_eq!(plan.background, 0..120);
        assert!(plan.foreground.is_empty());

        // Sans frontière (aucun aperçu) : le GUI est dessiné d'un seul bloc.
        let plan = gui_preview_draw_plan(120, None);
        assert_eq!(plan.background, 0..120);
        assert_eq!(plan.foreground, 120..120);
    }

    /// Le scissor de l'aperçu reste exactement son cadre 30×30 (× échelle GUI)
    /// et est borné à l'écran.
    #[test]
    fn preview_scissor_is_the_30px_frame_clamped_to_screen() {
        // Échelle 1 : (left+51, top+75) = (123, 112) sur 320×240.
        assert_eq!(
            preview_scissor_rect([123.0, 112.0, 30.0, 30.0], [320.0, 240.0]),
            Some([123, 112, 30, 30])
        );
        // Échelle 2 : cadre 60×60, toujours dans le panneau.
        assert_eq!(
            preview_scissor_rect([246.0, 224.0, 60.0, 60.0], [640.0, 480.0]),
            Some([246, 224, 60, 60])
        );
        // Débordement : bornage aux pixels de l'écran.
        assert_eq!(
            preview_scissor_rect([310.0, 230.0, 30.0, 30.0], [320.0, 240.0]),
            Some([310, 230, 10, 10])
        );
        // Entièrement hors écran / rectangle vide : aucun dessin.
        assert_eq!(
            preview_scissor_rect([340.0, 250.0, 30.0, 30.0], [320.0, 240.0]),
            None
        );
        assert_eq!(
            preview_scissor_rect([10.0, 10.0, 0.0, 30.0], [320.0, 240.0]),
            None
        );
    }
}
