// app/frame.rs - traitement d'une frame de rendu (WindowEvent::RedrawRequested).
use crate::*;

/// Drapeaux d'environnement lus **une seule fois** (évite `std::env::var` +
/// allocation + verrou d'environnement à chaque frame ou à chaque tick).
fn env_no_sync_mesh() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_NO_SYNC_MESH").is_err())
}

fn env_perf() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_PERF").is_ok())
}

fn env_stats() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_STATS").is_ok())
}

thread_local! {
    /// Tampons d'ombres portées réutilisés d'une frame à l'autre (évite les
    /// allocations de requêtes/positions/quads à chaque frame).
    static FRAME_SHADOW_SCRATCH: std::cell::RefCell<
        crate::render::shadows::ShadowScratch,
    > = std::cell::RefCell::new(crate::render::shadows::ShadowScratch::default());
}

/// Tampons de la préparation de rendu des entités réutilisés d'une frame à
/// l'autre (capacités conservées : plus d'allocation de gros `Vec` par frame).
#[derive(Default)]
struct FrameRenderScratch {
    shadow_casters: Vec<crate::render::shadows::ShadowCaster>,
    visible_mobs: Vec<usize>,
    render_instances: Vec<(usize, Option<[f32; 3]>)>,
    entity_data: Vec<crate::render::entity::EntityRenderData>,
    entity_visuals: Vec<crate::render::entity::EntityVisualData>,
    carried_blocks: Vec<crate::render::entity::projectile::CarriedBlockRenderData>,
    mooshrooms: Vec<crate::render::entity::projectile::MooshroomMushroomRenderData>,
}

thread_local! {
    static FRAME_RENDER_SCRATCH: std::cell::RefCell<FrameRenderScratch> =
        std::cell::RefCell::new(FrameRenderScratch::default());
}

fn take_frame_render_scratch() -> FrameRenderScratch {
    FRAME_RENDER_SCRATCH.with(|cell| std::mem::take(&mut *cell.borrow_mut()))
}

fn restore_frame_render_scratch(scratch: FrameRenderScratch) {
    FRAME_RENDER_SCRATCH.with(|cell| *cell.borrow_mut() = scratch);
}

/// Vrai si l'état de jeu affiche les entités/objets du monde (le menu
/// d'accueil et l'onboarding n'affichent que le panorama : les entités du
/// monde précédent ne doivent jamais y être soumises au rendu).
fn game_shows_world_layers(game_state: GameState) -> bool {
    !matches!(game_state, GameState::MainMenu | GameState::Onboarding)
}

/// Essence d'un panneau depuis le nom de bloc (`oak_sign`, `oak_wall_sign`,
/// `oak_hanging_sign`, `oak_wall_hanging_sign`…).
/// Inconnue → `Oak` (repli documenté, jamais de panic).
fn sign_wood_from_block(name: &str) -> crate::render::block_entity::SignWood {
    use crate::render::block_entity::SignWood;
    let base = name
        .strip_suffix("_wall_hanging_sign")
        .or_else(|| name.strip_suffix("_hanging_sign"))
        .or_else(|| name.strip_suffix("_wall_sign"))
        .or_else(|| name.strip_suffix("_sign"))
        .unwrap_or(name);
    match base {
        "spruce" => SignWood::Spruce,
        "birch" => SignWood::Birch,
        "acacia" => SignWood::Acacia,
        "jungle" => SignWood::Jungle,
        "dark_oak" => SignWood::DarkOak,
        "mangrove" => SignWood::Mangrove,
        "cherry" => SignWood::Cherry,
        "bamboo" => SignWood::Bamboo,
        "crimson" => SignWood::Crimson,
        "warped" => SignWood::Warped,
        _ => SignWood::Oak,
    }
}

/// Lacet de rendu (modèle face +Z) pour une direction Vanilla `facing`.
fn facing_yaw_degrees(facing: &str) -> f32 {
    match facing {
        // +Z (sud) = 0°, +X (est) = 90°, −Z (nord) = 180°, −X (ouest) = 270°.
        "east" => 90.0,
        "north" => 180.0,
        "west" => 270.0,
        _ => 0.0,
    }
}

/// Lacet du pot décoré : `DecoratedPotRenderer` applique
/// `180 - facing.toYRot()` ; `facing_yaw_degrees` renvoie `toYRot`.
fn pot_yaw_degrees(facing: &str) -> f32 {
    (facing_yaw_degrees(facing) + 180.0).rem_euclid(360.0)
}

/// Lacet du livre d'un bureau de lecture : `LecternRenderer` applique
/// `Axis.YP.rotationDegrees(-f)` avec `f = facing.getClockWise().toYRot()`.
fn lectern_book_yaw(facing: &str) -> f32 {
    let clockwise = match facing {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        "west" => "north",
        _ => "north",
    };
    let to_y_rot: f32 = match clockwise {
        "south" => 0.0,
        "west" => 90.0,
        "north" => 180.0,
        "east" => 270.0,
        _ => 0.0,
    };
    (-to_y_rot).rem_euclid(360.0)
}

/// Lacet d'un panneau : `rotation` (0..15 × 22,5°) pour un panneau droit ou
/// suspendu de plafond, `facing` pour un panneau mural (droit ou suspendu,
/// même convention que le modèle, face +Z).
fn sign_yaw_degrees(name: &str, state: u16) -> f32 {
    if name.ends_with("_wall_sign") || name.ends_with("_wall_hanging_sign") {
        let facing = crate::world::block::property(state, "facing").unwrap_or("south");
        facing_yaw_degrees(facing)
    } else {
        crate::world::block::property(state, "rotation")
            .and_then(|r| r.parse::<f32>().ok())
            .map(|r| (r * 22.5).rem_euclid(360.0))
            .unwrap_or(0.0)
    }
}

/// Lacet d'une bannière : `rotation` (0..15 × 22,5°) pour une bannière
/// debout, `facing` pour une bannière murale (même convention que le modèle).
fn banner_yaw_degrees(name: &str, state: u16) -> f32 {
    if name.ends_with("_wall_banner") {
        let facing = crate::world::block::property(state, "facing").unwrap_or("south");
        facing_yaw_degrees(facing)
    } else {
        crate::world::block::property(state, "rotation")
            .and_then(|r| r.parse::<f32>().ok())
            .map(|r| (r * 22.5).rem_euclid(360.0))
            .unwrap_or(0.0)
    }
}

/// Résout le hashname NBT (`cre`) vers le motif de rendu : le hashname est
/// relié à sa texture par `container::loom`, puis la texture à l'enum de
/// rendu. Un hashname inconnu (datapack) est ignoré, sans panique.
fn banner_pattern_kind(
    hash: &str,
) -> Option<crate::render::block_entity::BannerPatternKind> {
    use crate::render::block_entity::BannerPatternKind;
    let def = crate::container::loom::pattern_def(hash)?;
    BannerPatternKind::ALL
        .into_iter()
        .find(|kind| kind.texture_name() == def.texture)
}

/// Copie les 4 lignes d'un panneau vers l'interface de rendu, avec la couleur
/// et le `glow` exposés par [`crate::world::block_entity::SignState`].
fn render_sign_text(
    lines: &[String; crate::world::block_entity::SIGN_LINES],
    color: [f32; 4],
    glow: bool,
) -> crate::render::block_entity::SignText {
    crate::render::block_entity::SignText {
        lines: (*lines).clone(),
        color,
        glow,
    }
}

/// `SpawnerRenderer.render` : entité affichée d'un générateur de monstres.
///
/// Vanilla charge une entité par défaut depuis `SpawnData.id`
/// (`BaseSpawner.getOrCreateDisplayEntity`, soit `state.entity` ici), la place
/// au centre du bloc avec la transformation exacte :
/// `T(bloc) · T(0.5, 0, 0.5) · T(0, 0.4, 0) · Ry(spin × 10°) ·
///  T(0, −0.2, 0) · Rx(−30°) · S(f)`, où `f = 0.53125` puis
/// `f /= max(bbWidth, bbHeight)` si cette taille dépasse 1
/// (« `renderEntityInBox` »). La rotation interpolée vient de
/// `spawner::spin_degrees_at(pos, partial)`. La lumière est celle du bloc du
/// spawner (`LevelRenderer.getLightColor`).
fn build_spawner_display_entities(
    partial: f32,
    world: Option<&World>,
) -> Vec<(
    crate::render::entity::EntityRenderData,
    crate::render::entity::EntityVisualData,
)> {
    use crate::render::entity::{EntityRenderData, EntityVisualData};
    use crate::world::block_entity::{spawner, BlockEntity, BlockEntityKind};
    use cgmath::{Matrix4, Rad, Vector3};

    let mut out = Vec::new();
    for pos in crate::world::block_entity::positions_of(BlockEntityKind::Spawner) {
        let Some(BlockEntity::Spawner(state)) = crate::world::block_entity::get(pos) else {
            continue;
        };
        let Some(kind) = state.entity else {
            continue;
        };
        let angle = spawner::spin_degrees_at(pos, partial).unwrap_or(0.0);
        let f1 = kind.width().max(kind.height());
        let mut f = 0.53125f32;
        if f1 > 1.0 {
            f /= f1;
        }
        let m = Matrix4::from_translation(Vector3::new(pos.0 as f32, pos.1 as f32, pos.2 as f32))
            * Matrix4::from_translation(Vector3::new(0.5, 0.0, 0.5))
            * Matrix4::from_translation(Vector3::new(0.0, 0.4, 0.0))
            * Matrix4::from_angle_y(Rad(angle.to_radians()))
            * Matrix4::from_translation(Vector3::new(0.0, -0.2, 0.0))
            * Matrix4::from_angle_x(Rad((-30.0f32).to_radians()))
            * Matrix4::from_scale(f);
        let scale = if kind == crate::entity::registry::MobKind::Giant {
            6.0
        } else {
            1.0
        };
        let data = EntityRenderData {
            model: kind.model(),
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale,
            renderer_scale: crate::entity::mob::default_renderer_scale(kind),
        };
        let light = world
            .map(|w| w.get_light_world(pos.0, pos.1, pos.2))
            .unwrap_or(crate::world::chunk::light::FULL_SKY);
        let visual = EntityVisualData {
            light: Some(light),
            render_transform: Some(m),
            ..Default::default()
        };
        out.push((data, visual));
    }
    out
}

/// Construit les données de rendu des entités décoratives (cadres d'objet,
/// tableaux) : lumière packée échantillonnée à la position de chaque entité,
/// item/rotation/variante tels quels. `world` absent → plein ciel.
fn build_decoration_render_data(
    decorations: &[crate::entity::decoration::Decoration],
    world: Option<&World>,
) -> Vec<crate::render::entity::decoration::DecorationRenderData> {
    use crate::entity::decoration::Decoration;
    use crate::render::entity::decoration as rd;

    decorations
        .iter()
        .map(|decoration| {
            let position = decoration.position();
            let light = world
                .map(|w| {
                    w.get_light_world(
                        position.x.floor() as i32,
                        position.y.floor() as i32,
                        position.z.floor() as i32,
                    )
                })
                .unwrap_or(crate::world::chunk::light::FULL_SKY);
            match decoration {
                Decoration::Frame(frame) => {
                    let item = (!frame.item.is_empty()).then_some(frame.item);
                    let item_name = item
                        .map(|stack| {
                            if stack.item {
                                crate::minecraft_data::item_name_by_id(stack.id as u32)
                                    .unwrap_or("")
                            } else {
                                crate::minecraft_data::block_name(stack.id)
                            }
                        })
                        .unwrap_or("");
                    let map = item_name == "filled_map";
                    // `ItemStack.hasFoil()` : métadonnées `tag` de la pile
                    // préservées dans `ItemFrame.item_raw` (import Java ou
                    // insertion joueur), plus les items toujours foil.
                    let foil = item.is_some_and(|_| {
                        let meta = frame.item_meta();
                        crate::render::entity::glint::is_foil(
                            Some(item_name),
                            meta.as_ref(),
                        )
                    });
                    // `ItemFrame.getFramedMapId()` → `MapItemSavedData.colors`
                    // et `decorations` (`MapRenderer.renderOnFrame = true`).
                    let map_data = if map {
                        crate::world::map::map_id_from_nbt(frame.item_raw.as_ref())
                            .and_then(crate::world::map::map_data)
                    } else {
                        None
                    };
                    let map_colors = map_data.as_ref().map(|data| data.colors.clone());
                    let map_decorations = map_data
                        .as_ref()
                        .map(|data| data.decorations.values().cloned().collect())
                        .unwrap_or_default();
                    let item_meta = frame.item_meta();
                    rd::DecorationRenderData::Frame(rd::ItemFrameRenderData {
                        position: [position.x, position.y, position.z],
                        direction: frame.direction,
                        rotation: frame.rotation,
                        item,
                        item_meta,
                        foil,
                        glow: frame.glow,
                        map,
                        map_texture: None,
                        map_colors,
                        map_decorations,
                        light,
                    })
                }
                Decoration::Painting(painting) => {
                    rd::DecorationRenderData::Painting(rd::PaintingRenderData {
                        position: [position.x, position.y, position.z],
                        direction: painting.direction,
                        variant: painting.variant.clone(),
                        width: painting.width,
                        height: painting.height,
                        light,
                    })
                }
            }
        })
        .collect()
}

/// Construit les données de rendu des armor stands : poses, flags, équipement
/// et lumière packée à la position de chaque entité. `world` absent → plein ciel.
fn build_armor_stand_render_data(
    stands: &[crate::entity::armor_stand::ArmorStand],
    world: Option<&World>,
    partial: f32,
) -> Vec<crate::render::entity::armor_stand::ArmorStandRenderData> {
    use crate::render::entity::armor_stand as rd;
    stands
        .iter()
        .map(|stand| {
            let light = world
                .map(|w| {
                    w.get_light_world(
                        stand.position.x.floor() as i32,
                        (stand.position.y + 1.0).floor() as i32,
                        stand.position.z.floor() as i32,
                    )
                })
                .unwrap_or(crate::world::chunk::light::FULL_SKY);
            let elapsed = (crate::entity::armor_stand::WOBBLE_TIME - stand.hit_ticks) as f32;
            let wobble = if stand.hit_ticks > 0 && elapsed < 5.0 {
                (elapsed / 1.5 * std::f32::consts::PI).sin() * 3.0
            } else {
                0.0
            };
            let equipment = rd::equipment_from_equipped(&stand.equipment);
            let position = crate::render::models::lerp_render_position(
                [
                    stand.prev_position.x,
                    stand.prev_position.y,
                    stand.prev_position.z,
                ],
                [stand.position.x, stand.position.y, stand.position.z],
                partial,
            );
            rd::ArmorStandRenderData {
                position,
                // `ArmorStand.yRotO` → `Mth.rotLerp` : `LivingEntityRenderer`
                // interpole le corps (le stand n'a pas de tête articulée).
                yaw: crate::render::models::lerp_render_yaw(
                    stand.yaw_prev,
                    stand.yaw,
                    partial,
                ),
                wobble_degrees: wobble,
                small: stand.small,
                show_arms: stand.show_arms,
                no_base_plate: stand.no_base_plate,
                invisible: stand.invisible,
                marker: stand.marker,
                poses: stand.poses,
                equipment,
                light: Some(light),
            }
        })
        .collect()
}

/// Blocs `end_portal` / `end_gateway` : le portail n'a pas de block entity
/// dans le registre générique ; la passerelle porte son état dans
/// `World::end_gateways` (`world::block_entity::end_gateway`). Seuls les
/// chunks indexés dans `World::portal_chunks` (mis à jour à l'insertion et
/// sur les éditions) sont verrouillés puis parcourus (`for_each_block`).
/// Les faces de la passerelle
/// viennent de `Chunk::should_render_face` (`Block.shouldRenderFace`) et
/// l'âge et le refroidissement réels (`TheEndGatewayBlockEntity.age` /
/// `teleportCooldown`) sont transmis pour le faisceau de spawn/cooldown.
fn build_end_portal_render_data(
    world: &World,
) -> Vec<crate::render::block_entity::BlockEntityRenderData> {
    use crate::render::block_entity as rb;
    use crate::world::chunk::Face;

    // Aucun chunk connu ne contient de portail/passerelle : sortie immédiate
    // sans allocation ni lecture de tables de blocs.
    if world.portal_chunks.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    // Seuls les chunks indexés (palette contenant `end_portal`/`end_gateway`)
    // sont verrouillés : plus de scan O(chunks) verrouillé à chaque frame.
    let mut keys: Vec<crate::world::world::ChunkKey> =
        world.portal_chunks.iter().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let Some(chunk_arc) = world.chunks.get(&key) else {
            continue;
        };
        let Ok(mut chunk) = chunk_arc.lock() else {
            continue;
        };
        // Positions en cache dans le chunk (invalidées quand un portail ou
        // une passerelle est posé/retiré) : plus de balayage de 98 304 voxels
        // par chunk et par frame. La copie est minuscule (quelques portails
        // par chunk) et rend le verrou de chunk immuable pendant la boucle.
        let positions = chunk.portal_positions().to_vec();
        for (x, y, z, kind_tag) in positions {
            let (xu, yu, zu) = (x as usize, y as usize, z as usize);
            let kind = if kind_tag == 0 {
                rb::BlockEntityKind::EndPortal {
                    layers: rb::END_PORTAL_LAYERS,
                }
            } else {
                let mut faces = 0u8;
                for (face, bit) in [
                    (Face::Down, rb::END_GATEWAY_FACE_DOWN),
                    (Face::Up, rb::END_GATEWAY_FACE_UP),
                    (Face::North, rb::END_GATEWAY_FACE_NORTH),
                    (Face::South, rb::END_GATEWAY_FACE_SOUTH),
                    (Face::West, rb::END_GATEWAY_FACE_WEST),
                    (Face::East, rb::END_GATEWAY_FACE_EAST),
                ] {
                    if chunk.should_render_face(xu, yu, zu, face) {
                        faces |= bit;
                    }
                }
                let wx = chunk.chunk_x * 16 + x as i32;
                let wz = chunk.chunk_z * 16 + z as i32;
                // `TheEndGatewayRenderer` : âge et cooldown réels pour le
                // faisceau de spawn/refroidissement ; sans état tické, seul le
                // cube est rendu (`age = 200` hors spawn).
                let (age, cooldown) =
                    crate::world::block_entity::end_gateway::render_state_at(
                        world,
                        (wx, y as i32, wz),
                    )
                    .unwrap_or((
                        crate::world::block_entity::end_gateway::SPAWN_TIME,
                        0,
                    ));
                rb::BlockEntityKind::EndGatewayFaces {
                    age: age as f32,
                    teleport_cooldown: cooldown,
                    faces,
                }
            };
            out.push(rb::BlockEntityRenderData {
                kind,
                position: [
                    (chunk.chunk_x * 16 + x as i32) as f32,
                    y as f32,
                    (chunk.chunk_z * 16 + z as i32) as f32,
                ],
                yaw: 0.0,
                light: chunk.get_light(xu, yu, zu),
            });
        }
    }
    out
}

/// Construit les données de rendu des block entities depuis un **snapshot**
/// lecture seule du registre. `world` (facultatif) affine variante/orientation
/// et élague les entrées dont le bloc a disparu. Toute donnée absente est
/// ignorée : aucun accès destructeur, aucune panique.
///
/// Variante historique sans fraction de tick (`partial = 0.0`).
#[cfg(test)]
fn build_block_entity_render_data(
    snapshot: &[(
        crate::world::block_entity::Pos,
        crate::world::block_entity::BlockEntity,
    )],
    world: Option<&World>,
) -> Vec<crate::render::block_entity::BlockEntityRenderData> {
    build_block_entity_render_data_partial(snapshot, world, 0.0)
}

/// Comme [`build_block_entity_render_data`], avec `partial` pour
/// `ChestLidController.getOpenness(partial)` et
/// `SkullBlockEntity.getAnimation(partial)`.
fn build_block_entity_render_data_partial(
    snapshot: &[(
        crate::world::block_entity::Pos,
        crate::world::block_entity::BlockEntity,
    )],
    world: Option<&World>,
    partial: f32,
) -> Vec<crate::render::block_entity::BlockEntityRenderData> {
    let mut out = Vec::new();
    let mut positions = Vec::with_capacity(snapshot.len());
    let mut lookups = Vec::with_capacity(snapshot.len());
    build_block_entity_render_data_partial_into(
        snapshot,
        world,
        partial,
        &mut out,
        &mut positions,
        &mut lookups,
    );
    out
}

/// Variante réutilisable : `out`, `positions` et `lookups` sont vidés puis
/// remplis (capacités conservées) pour éviter trois allocations par frame.
fn build_block_entity_render_data_partial_into(
    snapshot: &[(
        crate::world::block_entity::Pos,
        crate::world::block_entity::BlockEntity,
    )],
    world: Option<&World>,
    partial: f32,
    out: &mut Vec<crate::render::block_entity::BlockEntityRenderData>,
    positions: &mut Vec<(i32, i32, i32)>,
    lookups: &mut Vec<(u16, u16, u8)>,
) {
    use crate::render::block_entity as rb;
    use crate::world::block_entity as wb;

    // Bloc + état + lumière groupés par chunk : un seul verrou de chunk pour
    // toutes les block entities d'un même chunk (au lieu d'un verrou et d'un
    // hachage par entrée et par frame).
    positions.clear();
    positions.extend(snapshot.iter().map(|(p, _)| *p));
    match world {
        Some(w) => w.block_state_light_world_batch_into(positions, lookups),
        None => {
            lookups.clear();
            lookups.resize(
                positions.len(),
                (
                    crate::world::chunk::BLOCK_AIR,
                    0,
                    crate::world::chunk::light::FULL_SKY,
                ),
            );
        }
    }
    out.clear();
    for (index, (pos, be)) in snapshot.iter().enumerate() {
        let (x, y, z) = *pos;
        let (block, state, mut light) = match world {
            Some(_) => {
                let (id, st, li) = lookups[index];
                (Some(id), st, li)
            }
            None => (None, 0, crate::world::chunk::light::FULL_SKY),
        };
        let name = block
            .map(crate::minecraft_data::block_name)
            .unwrap_or_default();

        // Entrée périmée (bloc cassé/remplacé) : ne rien dessiner. Les coffres
        // piégés/de l'End restent des coffres pour le rendu même si le registre
        // ne modélise que le coffre normal.
        if let Some(id) = block {
            if id == crate::world::chunk::BLOCK_AIR {
                continue;
            }
            let chest_like = matches!(be, wb::BlockEntity::Chest(_))
                && matches!(name, "chest" | "trapped_chest" | "ender_chest");
            if !be.kind().matches_block(id) && !chest_like {
                continue;
            }
        }

        let position = [x as f32, y as f32, z as f32];
        let (kind, yaw) = match be {
            wb::BlockEntity::Chest(c) => {
                let variant = match name {
                    "trapped_chest" => rb::ChestVariant::Trapped,
                    "ender_chest" => rb::ChestVariant::Ender,
                    _ => rb::ChestVariant::Normal,
                };
                let facing = crate::world::block::property(state, "facing").unwrap_or("north");
                let yaw = facing_yaw_degrees(facing);
                // Double coffre : Vanilla rend deux moitiés (`DoubleChestRenderer`)
                // orientées par le même `facing`. On n'émet le couple qu'une
                // fois, depuis la moitié canonique (min x, puis z) ; l'autre
                // entrée du registre est ignorée.
                // Même règle que `block_entity::chest::find_partner` : la paire
                // se forme uniquement sur l'axe X (les tonneaux/coffres
                // voisins en Z ne doivent pas être fusionnés au rendu).
                let chest_id = block.unwrap_or(0);
                let partner = world.and_then(|w| {
                    [(1, 0), (-1, 0)]
                        .into_iter()
                        .map(|(dx, dz)| (x + dx, y, z + dz))
                        .find(|(px, py, pz)| w.get_block_world(*px, *py, *pz) == chest_id)
                });
                if let Some(p) = partner {
                    if (x, z) < (p.0, p.2) {
                        for (pp, side) in [
                            ((x, y, z), rb::ChestSide::Left),
                            (p, rb::ChestSide::Right),
                        ] {
                            out.push(rb::BlockEntityRenderData {
                                kind: rb::BlockEntityKind::DoubleChest {
                                    variant,
                                    lid_open: c.lid_open_at(partial),
                                    side,
                                },
                                position: [pp.0 as f32, pp.1 as f32, pp.2 as f32],
                                yaw,
                                light: world
                                    .map(|w| w.block_state_light_world(pp.0, pp.1, pp.2).2)
                                    .unwrap_or(
                                        crate::world::chunk::light::FULL_SKY,
                                    ),
                            });
                        }
                    }
                    continue;
                }
                (
                    rb::BlockEntityKind::Chest {
                        variant,
                        lid_open: c.lid_open_at(partial),
                    },
                    yaw,
                )
            }
            wb::BlockEntity::Sign(s) => {
                let wood = sign_wood_from_block(&name);
                let front = render_sign_text(&s.front, s.text_color(), s.is_glowing());
                let back = render_sign_text(
                    &s.back,
                    s.back_text_color(),
                    s.is_back_glowing(),
                );
                let kind = if name.ends_with("_hanging_sign") {
                    let wall = name.ends_with("_wall_hanging_sign");
                    let attached =
                        crate::world::block::property(state, "attached") == Some("true");
                    rb::BlockEntityKind::HangingSign {
                        wood,
                        front,
                        back,
                        wall,
                        attached,
                    }
                } else if name.ends_with("_wall_sign") {
                    // `*_wall_sign` : planche sans poteau (`SignRenderer` murale).
                    rb::BlockEntityKind::WallSign { wood, front, back }
                } else {
                    rb::BlockEntityKind::Sign { wood, front, back }
                };
                (kind, sign_yaw_degrees(&name, state))
            }
            wb::BlockEntity::Campfire(c) => {
                // `CampfireRenderer` lit `CampfireBlock.FACING` pour orienter
                // les 4 emplacements d'items ; le lacet du renderer est le
                // même que celui des autres blocks horizontaux (`facing`).
                let facing = crate::world::block::property(state, "facing")
                    .unwrap_or("north");
                (
                    rb::BlockEntityKind::Campfire {
                        soul: name == "soul_campfire",
                        lit: c.is_lit(),
                        items: c.slots,
                    },
                    facing_yaw_degrees(facing),
                )
            }
            wb::BlockEntity::Spawner(_) => (
                rb::BlockEntityKind::Spawner {
                    spin: crate::world::block_entity::spawner::spin_degrees_at(
                        (x, y, z),
                        partial,
                    )
                    .map(|deg| deg.to_radians())
                    .unwrap_or(0.0),
                },
                0.0,
            ),
            wb::BlockEntity::Beacon(b) => {
                // `getBeamSections` : aucun faisceau à niveau 0 (ou bloqué).
                if !b.beam_active() {
                    continue;
                }
                (
                    rb::BlockEntityKind::Beacon {
                        beam_height: b.render_height(),
                        color: b.beam_color(),
                        // `getBeamSections` : une section par verre, hauteur
                        // scannée et couleur `getTextureDiffuseColors`.
                        sections: b
                            .beam_sections
                            .iter()
                            .map(|s| rb::BeaconBeamSection {
                                height: s.height as f32,
                                color: s.color,
                            })
                            .collect(),
                    },
                    0.0,
                )
            }
            wb::BlockEntity::Conduit(c) => {
                // `ConduitRenderer` : `isActive()` choisit la coquille ou la
                // cage + vent + œil ; `isHunting()` ouvre l'œil.
                (
                    rb::BlockEntityKind::Conduit {
                        active: c.is_active,
                        eye_open: if c.is_hunting { 1.0 } else { 0.0 },
                        tick_count: c.tick_count,
                        active_rotation: c.active_rotation,
                    },
                    0.0,
                )
            }
            wb::BlockEntity::Banner(b) => {
                // `BannerRenderer.renderPatterns` : base teintée puis une
                // couche par motif ; la couleur vient de `DyeColor`.
                let patterns = b
                    .patterns
                    .iter()
                    .filter_map(|p| {
                        banner_pattern_kind(&p.pattern).map(|pattern| rb::BannerPatternLayer {
                            pattern,
                            color: crate::container::loom::dye_rgb(p.color),
                        })
                    })
                    .collect();
                (
                    rb::BlockEntityKind::Banner {
                        base_color: crate::container::loom::dye_rgb(b.base_color),
                        patterns,
                        standing: !name.ends_with("_wall_banner"),
                    },
                    banner_yaw_degrees(&name, state),
                )
            }
            // Crâne / tête (`SkullBlockRenderer`) : `getAnimation(partialTick)`
            // pour la mâchoire du dragon et les oreilles du piglin ; les autres
            // têtes gardent le modèle humanoïde. L'animation est l'état client
            // suivi par `skull::animation_at` (ticker 20 Hz).
            wb::BlockEntity::Skull(_) => {
                let id = block.unwrap_or(0);
                let Some(skull_kind) =
                    crate::world::block_entity::skull::kind_of_block(id)
                else {
                    continue;
                };
                let kind = match skull_kind {
                    crate::world::block_entity::skull::SkullKind::Skeleton => {
                        rb::SkullType::Skeleton
                    }
                    crate::world::block_entity::skull::SkullKind::WitherSkeleton => {
                        rb::SkullType::WitherSkeleton
                    }
                    crate::world::block_entity::skull::SkullKind::Zombie => {
                        rb::SkullType::Zombie
                    }
                    crate::world::block_entity::skull::SkullKind::Player => {
                        rb::SkullType::Player
                    }
                    crate::world::block_entity::skull::SkullKind::Creeper => {
                        rb::SkullType::Creeper
                    }
                    crate::world::block_entity::skull::SkullKind::Dragon => {
                        rb::SkullType::Dragon
                    }
                    crate::world::block_entity::skull::SkullKind::Piglin => {
                        rb::SkullType::Piglin
                    }
                };
                let wall =
                    crate::world::block_entity::skull::is_wall_skull_block(id);
                let yaw = if wall {
                    facing_yaw_degrees(
                        crate::world::block::property(state, "facing").unwrap_or("north"),
                    )
                } else {
                    crate::world::block::property(state, "rotation")
                        .and_then(|r| r.parse::<f32>().ok())
                        .map(|r| (r * 22.5).rem_euclid(360.0))
                        .unwrap_or(0.0)
                };
                let animation =
                    crate::world::block_entity::skull::animation_at((x, y, z), partial);
                (
                    rb::BlockEntityKind::Skull {
                        kind,
                        wall,
                        animation,
                    },
                    yaw,
                )
            }
            // Bloc de structure : indicateur de mode + boîte englobante
            // (`StructureBlockRenderer`).
            wb::BlockEntity::Structure(s) => {
                let mode = match s.mode {
                    crate::world::block_entity::StructureMode::Save => {
                        rb::StructureModeRender::Save
                    }
                    crate::world::block_entity::StructureMode::Load => {
                        rb::StructureModeRender::Load
                    }
                    crate::world::block_entity::StructureMode::Corner => {
                        rb::StructureModeRender::Corner
                    }
                    crate::world::block_entity::StructureMode::Data => {
                        rb::StructureModeRender::Data
                    }
                };
                (
                    rb::BlockEntityKind::Structure {
                        mode,
                        offset: [s.pos.0, s.pos.1, s.pos.2],
                        size: [s.size.0, s.size.1, s.size.2],
                        show_bounding_box: s.show_bounding_box,
                    },
                    0.0,
                )
            }
            // Pot décoré : `DecoratedPotRenderer` rend la base puis une texture
            // de motif par face. La base (col/plans/faces briques) vient du
            // modèle de bloc ; ce BER ne superpose que les faces non-briques.
            wb::BlockEntity::DecoratedPot(p) => {
                let facing = crate::world::block::property(state, "facing").unwrap_or("north");
                let suffix = crate::world::block_entity::decorated_pot::pattern_texture;
                (
                    rb::BlockEntityKind::DecoratedPot {
                        back: suffix(&p.back).to_string(),
                        left: suffix(&p.left).to_string(),
                        right: suffix(&p.right).to_string(),
                        front: suffix(&p.front).to_string(),
                    },
                    pot_yaw_degrees(facing),
                )
            }
            // Cloche : `BellRenderer` (BER) dessine le corps suspendu ; le
            // modèle de bloc ne porte que le support/barre. `swing` = `f3`
            // exact (`ticks + partial` non interpolé ici).
            wb::BlockEntity::Bell(b) => {
                let axis = match b.click_direction {
                    Some(crate::world::chunk::Face::East)
                    | Some(crate::world::chunk::Face::West) => rb::BellAxis::Z,
                    _ => rb::BellAxis::X,
                };
                (
                    rb::BlockEntityKind::Bell {
                        swing: b.swing_radians(),
                        axis,
                    },
                    0.0,
                )
            }
            // Table d'enchantement : `EnchantTableRenderer` (`BookModel`)
            // dessine le livre flottant ; l'état d'animation complet est
            // exposé pour reproduire `rot/oRot`, `flip/oFlip` et `open/oOpen`.
            wb::BlockEntity::EnchantingTable(e) => (
                rb::BlockEntityKind::EnchantingTableBook {
                    time: e.time,
                    rot: e.rot,
                    o_rot: e.o_rot,
                    flip: e.flip,
                    o_flip: e.o_flip,
                    open: e.open,
                    o_open: e.o_open,
                },
                0.0,
            ),
            // Boîte de shulker : `ShulkerBoxRenderer` (couleur du bloc,
            // `FACING` six directions, animation `progressOld`→`progress`
            // interpolée par le renderer).
            wb::BlockEntity::ShulkerBox(s) => {
                let color = rb::ShulkerColor::from_block_name(&name)
                    .unwrap_or(rb::ShulkerColor::Default);
                let facing = rb::ShulkerFacing::from_property(
                    crate::world::block::property(state, "facing").unwrap_or("up"),
                );
                (
                    rb::BlockEntityKind::Shulker {
                        color,
                        facing,
                        progress: s.progress,
                        progress_old: s.progress_old,
                    },
                    0.0,
                )
            }
            // Bureau de lecture : `LecternRenderer` ne rend le livre que si
            // la propriété de bloc `has_book` est vraie (le bloc seul suffit
            // sinon).
            wb::BlockEntity::Lectern(l) => {
                let has_book = if world.is_some() {
                    crate::world::block::property(state, "has_book") == Some("true")
                } else {
                    l.has_book()
                };
                if !has_book {
                    continue;
                }
                let facing =
                    crate::world::block::property(state, "facing").unwrap_or("north");
                (rb::BlockEntityKind::LecternBook, lectern_book_yaw(facing))
            }
            // Bloc suspect : `BrushableBlockRenderer` dessine l'item en
            // attente qui dépasse du sable/gravier dès que `dusted > 0` ; la
            // lumière est celle du bloc voisin dans la direction brossée
            // (`getLightColor(..., pos.relative(direction))`).
            wb::BlockEntity::Brushable(b) => {
                let dusted = crate::world::block::property(state, "dusted")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or_else(|| b.completion_state());
                if dusted == 0 || b.item.is_empty() {
                    continue;
                }
                let direction = b.hit_direction.unwrap_or(crate::world::chunk::Face::Up);
                if let Some(w) = world {
                    let (dx, dy, dz) = direction.normal();
                    light = w.block_state_light_world(x + dx, y + dy, z + dz).2;
                }
                (
                    rb::BlockEntityKind::Brushable {
                        item: b.item,
                        dusted,
                        hit_direction: direction,
                    },
                    0.0,
                )
            }
            // Hopper, fourneau, tonneau et distributeur n'ont pas de
            // `BlockEntityRenderer` propre dans cette passe (le bloc suffit) ;
            // le feu de camp suit son modèle de bloc.
            _ => continue,
        };
        out.push(rb::BlockEntityRenderData {
            kind,
            position,
            yaw,
            // Lightmap : lumière du bloc de la block entity (même lecture
            // groupée que bloc/état ci-dessus).
            light,
        });
    }
    // `end_portal`/`end_gateway` n'ont pas d'entrée dans le registre générique
    // de block entities du port (l'état de la passerelle est dans
    // `World::end_gateways`) : on les scanne par palette (cf. helper).
    if let Some(world) = world {
        out.extend(build_end_portal_render_data(world));
    }
}

/// Données de rendu des blocs **déplacés par piston** pendant les 2 ticks de
/// `moving_piston` (`PistonMovingBlockEntity` + `PistonHeadRenderer`).
///
/// `redstone::ticks` porte déjà l'état final, le sens et la direction ; la
/// progression est reconstruite depuis le tick de création (`progress` /
/// `progressO`) et interpolée par `partialTick` (`Mth.lerp`). La position
/// renvoyée est le coin de la cellule **interpolée** ; le renderer de block
/// entity y dessine le cube texturé du bloc (ou la tête).
fn build_piston_render_data(
    world: &World,
    partial: f32,
) -> Vec<crate::render::block_entity::BlockEntityRenderData> {
    use crate::render::block_entity as rb;
    use crate::render::piston as rp;

    let ticks = &world.redstone_ticks;
    let now = ticks.now();
    let mut out = Vec::new();
    for (pos, moving) in ticks.moving_snapshot() {
        let progress = rp::render_progress(&moving, now, partial);
        let position =
            rp::render_position(pos, moving.facing, moving.extending, moving.head, progress);
        let (_, state, light) = world.block_state_light_world(pos.0, pos.1, pos.2);
        // `moving_piston[facing, type]` : le type (collant) n'est porté que par
        // l'état du bloc temporaire, la tête rétractée étant résolue en air.
        let sticky = crate::world::block::property(state, "type") == Some("sticky");
        let block_id = if moving.head {
            crate::minecraft_data::id_by_name("piston_head").unwrap_or(0)
        } else {
            crate::world::block::block_of_state(moving.final_state)
        };
        out.push(rb::BlockEntityRenderData {
            kind: rb::BlockEntityKind::MovingPiston {
                block_id,
                head: moving.head,
                sticky,
                short: moving.head && rp::head_short(moving.extending, progress),
            },
            position,
            yaw: if moving.head { rp::head_yaw(moving.facing) } else { 0.0 },
            light,
        });
        // Rétraction avec bloc tiré : le module pose **un seul**
        // `moving_piston` à `front` (le bloc tiré), alors que Vanilla anime
        // aussi la tête depuis `front` vers la base (`PistonMovingBlockEntity`
        // source sur la base). On ajoute la tête dérivée de la même
        // progression ; le cas sans bloc tiré porte déjà `head = true`.
        if !moving.head && !moving.extending {
            let base = moving.piston;
            let (base_id, _, base_light) =
                world.block_state_light_world(base.0, base.1, base.2);
            let base_name = crate::minecraft_data::block_name(base_id);
            if matches!(base_name, "piston" | "sticky_piston") {
                let head_pos = rp::render_position(pos, moving.facing, false, true, progress);
                out.push(rb::BlockEntityRenderData {
                    kind: rb::BlockEntityKind::MovingPiston {
                        block_id: crate::minecraft_data::id_by_name("piston_head").unwrap_or(0),
                        head: true,
                        sticky,
                        short: rp::head_short(false, progress),
                    },
                    position: head_pos,
                    yaw: rp::head_yaw(moving.facing),
                    light: base_light,
                });
            }
        }
    }
    out
}

impl App {
    /// Traite une frame : chat, actions, physique, camera, GUI, rendu, FPS.
    pub fn on_redraw(&mut self) {
        // Durée de frame réelle (pour le rendu/visuel + l'accumulateur de ticks)
        let now = Instant::now();
        let frame_dt = (now - self.last_frame_time).as_secs_f32().clamp(0.0, 0.25);
        self.last_frame_time = now;
        // F3+Maj : pie chart (`shouldRenderFpsPie` = renderDebug &&
        // renderDebugCharts && !hideGui ; `renderDebugCharts` = Maj tenu).
        // Tant que c'est actif, le profileur n'est pas réinitialisé (entrées
        // cumulées) ; les résultats affichés sont ceux de la frame précédente
        // (`fpsPieResults` mis à jour par `finishProfilers` en fin de frame).
        let shift_held = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
            || self.input_state.is_key_pressed(KeyCode::ShiftRight);
        let pie_on = self.debug_open && shift_held;
        if pie_on {
            if !self.pie_profiler_enabled {
                self.pie_profiler = crate::render::profiler::ActiveProfiler::new();
                self.pie_profiler_enabled = true;
            }
            self.pie_profiler.start_tick();
        } else if self.pie_profiler_enabled {
            self.pie_profiler_enabled = false;
            self.pie_results = None;
        }
        // Échantillon du graphe F3+2 (même horloge que la boucle de rendu).
        if let Some(renderer) = &mut self.renderer {
            renderer.record_debug_frame(frame_dt * 1000.0);
        }
        if env_perf() {
            self.perf_frames.push_back((now, frame_dt * 1000.0));
            while self
                .perf_frames
                .front()
                .is_some_and(|(t, _)| now.duration_since(*t).as_secs_f32() > 30.0)
            {
                self.perf_frames.pop_front();
            }
        }

        // Messages de chat : décroissance du temps d'affichage + délai
        // (`chatDelay` : les messages récents attendent avant d'apparaître).
        let chat_opts = chatscreen::ChatOptions::from_options(&self.opts);
        self.chat_messages.set_chat_delay(chat_opts.delay);
        self.chat_messages.tick(frame_dt);
        for line in self.chat_messages.iter_mut() {
            line.time -= frame_dt;
        }
        self.chat_messages.retain(|l| l.time > 0.0);

        // Écran de mort : délai des boutons (compté en frames, cf. death.rs).
        if self.dead {
            self.death_ticks = self.death_ticks.saturating_add(1);
            // `LocalPlayer.tick` : `++deathTime` plafonné à 20 (animation).
            self.death_time = (self.death_time + 1).min(20);
            // `LivingEntity.die` : les effets de statut sont retirés à la mort
            // (couvre aussi `/kill`, qui n'appelle pas la boucle de ticks).
            self.clear_active_effects();
        }

        // Fourneaux : la cuisson continue même quand un écran de conteneur gèle
        // la boucle de ticks 20 Hz (fourneau ouvert → tick par frame, sans cumul).
        if self.worlds.loading.is_none()
            && matches!(
                self.game_state,
                GameState::Playing
                    | GameState::Inventory
                    | GameState::Crafting
                    | GameState::Furnace
            )
        {
            self.tick_furnaces_frame(frame_dt);
        }

        // Bibliothèque sculptée : `ChiseledBookShelfBlockEntity.updateState`
        // reporte l'occupation des 6 slots sur les propriétés `slot_N_occupied`
        // (le modèle multipart dessine alors les livres). Les hoppers modifient
        // les piles sans passer par `Level.setBlock` : cette passe réaligne
        // l'état après le tick des block entities et remaaille les sections
        // touchées.
        if self.worlds.loading.is_none()
            && matches!(
                self.game_state,
                GameState::Playing
                    | GameState::Inventory
                    | GameState::Crafting
                    | GameState::Furnace
            )
        {
            if self.mesher.is_some() {
                if let Ok(mut world) = self.world.lock() {
                    crate::world::block_entity::chiseled_bookshelf::sync_block_states(
                        &mut world,
                    );
                    // Les sections salies ici sont demandées par le budget de
                    // maillage de la frame (`take_dirty_sections_prioritized`
                    // ci-dessous/au tick), jamais toutes d'un coup.
                }
            }
        }

        // Écrans de mondes : snapshot GameRules, annulation EditWorld, écran de
        // chargement (monde prêt récupéré par canal, sans bloquer la frame).
        self.update_world_screens();

        // Mode test : exécute `MC_AUTOPLAY_CMDS` (commandes séparées par `;`)
        // dès la première frame en jeu — utile pour tester sans interaction.
        self.maybe_run_autoplay_commands();

        // Musique des menus (`MusicManager` : pistes aléatoires + silences).
        if let Some(a) = &mut self.audio {
            if matches!(self.game_state, GameState::MainMenu | GameState::Onboarding) {
                a.tick_music_situation(
                    frame_dt,
                    crate::audio::MusicSituation::Menu,
                );
            }
        }

        // Crédits : défilement continu (0.75 px/frame comme Vanilla)
        if self.game_state == GameState::Credits {
            let (sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(sw, sh);
            let gh = sh as f32 / scale;
            let end = credits::end_scroll(&self.credits_lines, gh);
            self.credits_scroll =
                (self.credits_scroll + frame_dt as f64 * credits::SCROLL_SPEED as f64).min(end);
        }

        // Handle input actions when playing OR in inventory
        let actions = if (self.game_state == GameState::Playing
            || self.game_state == GameState::Inventory)
            && !self.chat_open
            && !self.dead
            && self.worlds.loading.is_none()
        {
            let actions = input_to_actions(&self.input_state, &self.prev_input_state);
            self.prev_input_state = self.input_state.clone();
            actions
        } else {
            vec![]
        };

        // Scroll hotbar (toujours actif quand on joue ou dans l'inventaire)
        // Défilement du chat (molette ±1 ligne, `ChatScreen.mouseScrolled`) —
        // prioritaire sur la hotbar quand le chat est ouvert.
        if self.chat_open {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (total, page) = match &self.renderer {
                    Some(r) => {
                        let (sw, sh) = r.screen_size();
                        let scale = menu::gui_scale(sw, sh);
                        let gh = sh as f32 / scale;
                        let opts = chatscreen::ChatOptions::from_options(&self.opts);
                        chatscreen::chat_scroll_bounds(
                            &r.gui,
                            self.chat_messages.lines(),
                            gh,
                            &opts,
                        )
                    }
                    None => (0, 1),
                };
                chatscreen::scroll_chat(
                    &mut self.chat_scroll,
                    &mut self.chat_unread,
                    scroll as i32,
                    total,
                    page,
                );
            }
        }

        // Inventaire créatif : molette = défilement de la grille (1 ligne par
        // cran) ; le glissement de la barre suit la souris tant qu'elle est
        // maintenue (pas d'événement `CursorMoved` dédié dans ce module).
        if self.creative_open() {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                self.on_creative_scroll(scroll);
            }
            let pressed = self
                .input_state
                .is_mouse_pressed(winit::event::MouseButton::Left);
            let my = self.input_state.mouse_position.1 as f32;
            let (tab, has_search) = match self.container.as_ref().and_then(|c| c.creative.as_ref())
            {
                Some(state) => (state.tab, !state.search.is_empty()),
                None => (crate::container::CreativeTab::AllItems, false),
            };
            let (sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(sw, sh);
            let layout = menu::creative::creative_layout(
                tab,
                has_search,
                sw as f32 / scale,
                sh as f32 / scale,
                scale,
            );
            if let Some(state) = self.container.as_mut().and_then(|c| c.creative.as_mut()) {
                if state.dragging_scrollbar && !pressed {
                    state.dragging_scrollbar = false;
                }
                if state.dragging_scrollbar {
                    if let Some(track) = layout.scrollbar {
                        let travel = crate::ui::creative::scroll_travel(track);
                        let fraction = ((my - track[1]) / travel).clamp(0.0, 1.0);
                        state.scroll_to_fraction(fraction);
                    }
                }
            }
        }

        if (self.game_state == GameState::Playing || self.game_state == GameState::Inventory)
            && !self.chat_open
            && self.worlds.loading.is_none()
        {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                // Commerce villageois (liste d'offres) ; sinon hotbar.
                if !self.on_container_scroll(scroll) {
                    self.inventory.scroll(-scroll); // -scroll : scroll bas → slot suivant
                }
            }
        }

        // Scroll de la liste d'options (sous-écrans Options)
        if self.game_state == GameState::OptionsSub {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(sw, sh);
                let height = (sh as f32 / scale) as i32;
                let n = options::build(self.options_sub, &self.opts).len();
                let ms = options::max_scroll(n, height);
                self.options_scroll = (self.options_scroll
                    - scroll as f64 * options::ITEM_HEIGHT as f64 / 2.0)
                    .clamp(0.0, ms);
            }
        }

        // Scroll de la liste sociale (`SocialInteractionsScreen` →
        // `AbstractSelectionList.mouseScrolled`, itemHeight/2 = 18 px).
        if self.game_state == GameState::SocialInteractions {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (_sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(_sw, sh);
                self.social_scroll_wheel(scroll, sh as f32 / scale);
            }
        }

        // Scroll de la liste des mondes (SelectWorld) : molette de `itemHeight/2`
        // = 18 px par cran, borné à `AbstractSelectionList.getMaxScroll`.
        if self.game_state == GameState::SelectWorld && self.worlds.edit_world.is_none() {
            let scroll = self.input_state.consume_scroll();
            let (_sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(_sw, sh);
            let gh = sh as f32 / scale;
            let max = menu::select_world_max_scroll(self.world_entries.len(), gh);
            if scroll != 0.0 {
                self.worlds.scroll -= scroll as f64 * menu::scroll_step();
            }
            self.worlds.scroll = self.worlds.scroll.clamp(0.0, max);
        }

        // Scroll des listes de personnalisation CreateWorld (superflat /
        // presets / biome unique) : `itemHeight / 2` par cran, borné à
        // `AbstractSelectionList.getMaxScroll`.
        if self.game_state == GameState::CreateWorld {
            let scroll = self.input_state.consume_scroll();
            let (_sw, sh) = self
                .renderer
                .as_ref()
                .map(|r| r.screen_size())
                .unwrap_or((1280, 720));
            let scale = menu::gui_scale(_sw, sh);
            let gh = sh as f32 / scale;
            if let Some(state) = self.worlds.create_flat_presets.as_mut() {
                if scroll != 0.0 {
                    state.scroll_by(scroll, gh);
                } else {
                    let max = state.max_scroll(gh);
                    state.scroll = state.scroll.clamp(0.0, max);
                }
            } else if let Some(state) = self.worlds.create_flat_editor.as_mut() {
                if scroll != 0.0 {
                    state.scroll_by(scroll, gh);
                } else {
                    let max = state.max_scroll(gh);
                    state.scroll = state.scroll.clamp(0.0, max);
                }
            } else if let Some(state) = self.worlds.create_biome_editor.as_mut() {
                if scroll != 0.0 {
                    state.scroll_by(scroll, gh);
                } else {
                    let max = state.max_scroll(gh);
                    state.scroll = state.scroll.clamp(0.0, max);
                }
            }
        }

        // Scroll des listes Resource/Data Packs (`itemHeight / 2` par cran,
        // `AbstractSelectionList.mouseScrolled`).
        if self.game_state == GameState::DataPacks {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(sw, sh);
                let (mx, my) = self.input_state.mouse_position;
                menu::scroll_pack_selection(
                    mx as f32,
                    my as f32,
                    scroll,
                    scale,
                    sw as f32 / scale,
                    sh as f32 / scale,
                );
            }
        }

        // Scroll de l'écran Statistiques (pas de 5 px, `StatsScreen`).
        if self.game_state == GameState::Statistics {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(sw, sh);
                let gh = sh as f32 / scale;
                self.statistics_scroll_wheel(scroll, gh);
            }
        }

        // Scroll de l'arbre de l'onglet courant (molette : `delta · 12.0`,
        // `AdvancementTab.mouseScrolled`).
        if self.game_state == GameState::Advancements {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                if let Some(root) = advancements::tab_roots().get(self.adv_tab) {
                    advancements::scroll_tab(root, 0.0, scroll as f64 * 12.0);
                }
            }
        }

        // Scroll de la liste des serveurs (molette, `AbstractSelectionList`).
        if self.game_state == GameState::Multiplayer {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(sw, sh);
                let gh = sh as f32 / scale;
                let rows = menu::multiplayer_row_count(self.server_entries.len());
                menu::multiplayer_scroll_wheel(scroll, rows, gh);
            }
        }

        // Scroll de la liste des règles de jeu (pas de 24)
        if self.game_state == GameState::GameRules {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(sw, sh);
                let height = (sh as f32 / scale) as i32;
                let n = menu::game_rules_rows(&self.game_rules).len();
                let inner = (height - 32 - 43) - 4;
                let ms = ((n as i32) * 24 - inner).max(0) as f64;
                self.rules_scroll = (self.rules_scroll - scroll as f64 * 12.0).clamp(0.0, ms);
            }
        }

        // Scroll des touches (pas de 20 → molette 10) et des langues (pas de 18 → 9)
        if self.game_state == GameState::KeyBinds || self.game_state == GameState::Language {
            let scroll = self.input_state.consume_scroll();
            if scroll != 0.0 {
                let (sw, sh) = self
                    .renderer
                    .as_ref()
                    .map(|r| r.screen_size())
                    .unwrap_or((1280, 720));
                let scale = menu::gui_scale(sw, sh);
                let height = (sh as f32 / scale) as i32;
                if self.game_state == GameState::KeyBinds {
                    let ms = keybinds::max_scroll(keybinds::row_count(), height);
                    self.keybinds_scroll =
                        (self.keybinds_scroll - scroll as f64 * 10.0).clamp(0.0, ms);
                } else {
                    let n = language::available_languages().len();
                    let inner = (height - 61 - 32) - 4;
                    let ms = ((n as i32) * 18 - inner).max(0) as f64;
                    self.language_scroll =
                        (self.language_scroll - scroll as f64 * 9.0).clamp(0.0, ms);
                }
            }
        }

        // Traitement des actions inventaire (communes Playing + Inventory)
        for action in &actions {
            match action {
                Action::HotbarSlot(i) => {
                    self.on_hotbar_slot_action(*i);
                }
                // L'ouverture de l'inventaire (E) est gérée dans les événements clavier.
                _ => {}
            }
        }

        if self.game_state == GameState::Playing
            && !self.dead
            && self.worlds.loading.is_none()
        {
            // ===== Physique à TICK FIXE (20 TPS, comme Minecraft) =====
            self.tick_accumulator += frame_dt;
            let mut steps = 0;
            self.pie_profiler.push("tick");
            while self.tick_accumulator >= physics::TICK_SECONDS && steps < 5 {
                // `GameRenderer.tick` → `tickFov` : lissage 20 Hz du FOV.
                self.tick_fov();
                self.update_physics(&actions);
                // `LocalPlayer.handleNetherPortalClient` : warp nausée /
                // portail (intensité lue par `camera_spinning_matrix`).
                self.update_spinning_effect();
                // Animation de marche : distance parcourue ce tick
                // (`LivingEntity.calculateEntityAnimation` → `updateWalkAnimation` :
                // `min(distance × 4, 1)` lissé à 0.4). Le joueur n'est pas un
                // `FlyingAnimal` : seul le déplacement horizontal compte
                // (`calculateEntityAnimation(false)`).
                if let Some(p) = &self.player {
                    let dx = p.position.x - p.prev_position.x;
                    let dz = p.position.z - p.prev_position.z;
                    self.player_walk.update((dx * dx + dz * dz).sqrt());
                }
                // `LivingEntity.hurt` : compare le compteur de coups encaissés
                // avant les dégâts environnementaux pour émettre le son de
                // blessure (ou de mort via `check_player_death`) du bon type.
                let prev_hurt_events = self.player_health.hurt_events;
                // Dégâts environnementaux + air/noyade (`LivingEntity.baseTick`
                // + `Entity.checkInsideBlocks`) : chute, feu, lave, cactus,
                // vide, apnée — armure/résistance et règles de jeu incluses.
                self.update_environment();
                self.update_items(); // physique + ramassage des drops
                // `MapItem.inventoryTick` : cartes portées (main/secondaire).
                self.tick_held_maps();
                // `CompassItem.inventoryTick` : vérification des boussoles
                // magnétisées (retrait de `LodestonePos` si la magnétite a
                // disparu).
                self.tick_lodestone_compasses();
                // Blocs qui tombent (`FallingBlockEntity`) : contrôles
                // planifiés (sable/gravier sans support) puis physique.
                self.update_falling_blocks();
                // Orbes d'expérience (`ExperienceOrb`) : attraction, physique
                // et ramassage par le joueur.
                self.update_experience_orbs();
                                     // Projectiles (flèches, œufs, boules de neige) : physique,
                                     // impacts (mobs/joueur), ramassage, ponte des œufs — avant les
                                     // mobs pour qu'une flèche qui tue laisse butin/stats au même tick.
                self.update_projectiles();
                // Dégâts des mobs → vie du joueur (P5b) : le créatif/spectateur
                // est invulnérable en amont (`update_mobs` renvoie `None`).
                crate::entity::breeding::begin_advancement_capture();
                let mob_damage = self.update_mobs();
                // Fumée des wagonnets-fourneaux allumés (`MinecartFurnace.tick` :
                // `LARGE_SMOKE` à `(x, y + 0.8, z)`), sortie dans les événements
                // de véhicule puis consommée ici.
                if self
                    .worlds
                    .vehicle_events
                    .iter()
                    .any(|e| matches!(e, crate::world::vehicle::VehicleEvent::Smoke { .. }))
                {
                    let smokes: Vec<cgmath::Vector3<f32>> = self
                        .worlds
                        .vehicle_events
                        .iter()
                        .filter_map(|e| match e {
                            crate::world::vehicle::VehicleEvent::Smoke { position } => {
                                Some(*position)
                            }
                            _ => None,
                        })
                        .collect();
                    self.worlds
                        .vehicle_events
                        .retain(|e| !matches!(e, crate::world::vehicle::VehicleEvent::Smoke { .. }));
                    if let Some(renderer) = &mut self.renderer {
                        for position in smokes {
                            renderer.particles_mut().spawn_with_velocity(
                                crate::render::particles::ParticleKind::LargeSmoke,
                                position,
                                cgmath::Vector3::new(0.0, 0.0, 0.0),
                            );
                        }
                    }
                }
                // `HoneyBlock.maybeDoSlideEffects` des bateaux et wagonnets :
                // son `block.honey_block.slide` (1/5) et 5 particules `BLOCK`
                // de miel (1/5), événements consommés comme la fumée des
                // wagonnets-fourneaux.
                if self
                    .worlds
                    .vehicle_events
                    .iter()
                    .any(|e| matches!(e, crate::world::vehicle::VehicleEvent::HoneySlide { .. }))
                {
                    let slides: Vec<(cgmath::Vector3<f32>, bool, bool)> = self
                        .worlds
                        .vehicle_events
                        .iter()
                        .filter_map(|e| match e {
                            crate::world::vehicle::VehicleEvent::HoneySlide {
                                position,
                                sound,
                                particles,
                            } => Some((*position, *sound, *particles)),
                            _ => None,
                        })
                        .collect();
                    self.worlds.vehicle_events.retain(|e| {
                        !matches!(
                            e,
                            crate::world::vehicle::VehicleEvent::HoneySlide { .. }
                        )
                    });
                    let honey = crate::minecraft_data::id_by_name("honey_block");
                    for (position, sound, particles) in slides {
                        if sound {
                            if let Some(a) = &mut self.audio {
                                a.play_named(
                                    "block.honey_block.slide",
                                    crate::audio::SoundCategory::Neutral,
                                    [position.x, position.y, position.z],
                                    1.0,
                                    1.0,
                                );
                            }
                        }
                        if particles {
                            if let (Some(renderer), Some(block)) =
                                (&mut self.renderer, honey)
                            {
                                renderer.particles_mut().spawn_block_particles(
                                    block, position, 5,
                                );
                            }
                        }
                    }
                }
                self.apply_breeding_advancements();
                if let Some(dmg) = mob_damage {
                    let applied = self.player_health.apply_damage(dmg);
                    if applied {
                        if let Some(source) = self.pending_mob_damage_source.take() {
                            self.player_health.record_damage_source(source);
                        }
                    }
                }
                self.pending_mob_damage_source = None;
                self.advance_lightning_advancements();
                // Effets de statut (1.20.1) : Poison/Wither/Régénération se
                // déclenchent une fois par tick de jeu (`tickEffects`), puis
                // les durées finies décrémentent (une durée Vanilla est en
                // ticks, 20/s) ; les effets infinis restent.
                self.player_health.set_max_health_base(
                    match self
                        .player_attributes
                        .instances
                        .get(&crate::entity::attributes::Attribute::MaxHealth)
                    {
                        Some(inst) => inst.value() as f32,
                        None => crate::entity::health::PLAYER_MAX_HEALTH,
                    },
                );
                self.player_health.tick_effects(&self.worlds.effects);
                self.worlds.effects.tick();
                // `LivingEntity.tickEffects` (côté client) : particule
                // `ENTITY_EFFECT` / `AMBIENT_ENTITY_EFFECT` autour du joueur,
                // couleur moyennée des effets visibles et mode ambiant.
                {
                    let color = entity::effect::living_entity_effect_color(&self.worlds.effects);
                    if color != 0 {
                        if let Some(p) = &self.player {
                            let ambient = entity::effect::all_effects_ambient(&self.worlds.effects);
                            let invisible = entity::effect::is_invisible(&self.worlds.effects);
                            let pos = cgmath::Vector3::new(p.position.x, p.position.y, p.position.z);
                            let height = p.player_height();
                            if let Some(renderer) = &mut self.renderer {
                                renderer
                                    .particles_mut()
                                    .spawn_living_entity_effect_particle(
                                        pos,
                                        physics::PLAYER_WIDTH,
                                        height,
                                        color,
                                        ambient,
                                        invisible,
                                    );
                            }
                        }
                    }
                }
                // `LivingEntity.tickEffects` : un effet expiré dans
                // `MobEffectInstance.tick` déclenche `onEffectRemoved` au même
                // tick (retrait de l'absorption d'`AbsoptionMobEffect`).
                self.player_health
                    .sync_absorption_effect(&self.worlds.effects);
                // Faim + régénération Vanilla (`FoodData.tick`) : invulnérabilité,
                // effet de l'exhaustion, régén rapide (saturation) / lente
                // (faim ≥ 18), famine — difficulté du monde et règle
                // `naturalRegeneration` lues ici (l'App n'est pas modifiable
                // par ce lot).
                let difficulty = entity::hunger::Difficulty::from_index(self.worlds.difficulty);
                let natural_regen = self.game_rules.get("naturalRegeneration") != 0;
                let can_starve = !self.game_mode.is_invulnerable();
                self.player_health
                    .tick_survival(difficulty, natural_regen, can_starve);
                // `ServerPlayer.doTick` : critères scoreboard dynamiques
                // (santé, faim, air, armure, XP, niveau) après le tick du
                // joueur, avant la mort comme Vanilla.
                self.update_scoreboard_criteria();
                // `LivingEntity.hurt` : le tilt de dégâts suit les coups
                // réellement encaissés ce tick (mobs, environnement, famine).
                {
                    let events = self.player_health.hurt_events;
                    if let Some(p) = &mut self.player {
                        p.sync_hurt(events);
                    }
                }
                // `LivingEntity.checkTotemDeathProtection` : un totem en main
                // (principale ou secondaire) annule la mort et relève à 1 PV.
                let totem_saved = self.check_totem_death_protection();
                if totem_saved {
                    // `ClientPacketListener.handleEntityEvent(35)` →
                    // `GameRenderer.displayItemActivation(totem)` (40 ticks).
                    if let Some(renderer) = &mut self.renderer {
                        if let Some(id) =
                            crate::minecraft_data::item_id_by_name("totem_of_undying")
                        {
                            renderer.display_item_activation(id as u16);
                        }
                    }
                }
                let was_dead = self.dead;
                self.check_player_death(); // 0 PV → écran de mort (comme /kill)
                // `LivingEntity.hurt` : `playHurtSound` seulement si le joueur
                // survit (le totem supprime le son, `check_player_death` joue
                // `entity.player.death` pour les coups mortels).
                if self.player_health.hurt_events != prev_hurt_events
                    && !self.dead
                    && !totem_saved
                {
                    self.play_player_hurt_sound();
                }
                if !was_dead && self.dead {
                    // `ServerPlayer.die` : message de mort filtré par
                    // `Team.deathMessageVisibility`.
                    self.announce_player_death();
                    // `ServerPlayer.die` : `getCombatTracker().recheckStatus()`
                    // après lecture du message (`!isAlive` purge le journal).
                    self.player_health.combat_tracker.recheck_status(false);
                }
                if self.dead {
                    // `LivingEntity.die` : les effets de statut sont retirés à
                    // la mort (le respawn repart donc sans effet).
                    self.clear_active_effects();
                    self.tick_accumulator = 0.0;
                    break; // mort : tick interrompu, l'écran de mort prend la main
                }
                // `ChestBlockEntity.lidAnimateTick` / `skull::tick_animations`
                // sont avancés à 20 Hz par le tick des block entities
                // (`tick_block_entity_step`), pas dans la boucle de physique.
                // `Gui.tick` : compte à rebours du nom d'item tenu (20 Hz).
                self.tick_tool_highlight();
                self.tick_world_clock(); // heure du monde + fin de météo
                // `LivingEntity.baseTick` : `CombatTracker.recheckStatus`
                // toutes les 20 ticks (purge 100/300 ticks, `mob.tickCount`
                // = horloge de tick indépendante de `doDaylightCycle`).
                self.player_health
                    .tick_combat_tracker(self.level_render_ticks as i32);
                // `MinecraftServer.tickServer` : autosave toutes les 6000
                // ticks (`saveEverything(true, false, false)`) + `Gui.tick`
                // de l'indicateur (`tickAutosaveIndicator`).
                self.tick_autosave();
                // Critères automatiques (`ServerPlayer.tick`/`doTick`) :
                // `tick` à chaque tick, `location` (20 ticks), `enter_block`.
                self.tick_advancement_triggers();
                // Sommeil (`Player.tick` / `ServerLevel.tick`) : compteur,
                // réveil au jour, saut de nuit et fondu de sortie.
                self.tick_sleep();
                // `GameRenderer.tick` → `LevelRenderer.tickRain` : éclaboussures
                // de pluie au sol (20 Hz ; la neige n'a pas de particule sol).
                self.tick_rain_particles();
                // `ClientLevel.animateTick` : flammes/fumées des torches,
                // feux de camp, bougies, portails, lave, tables d'enchantement.
                self.tick_ambient_particles();
                // `LevelRenderer.tickRain` (sons) + `UnderwaterAmbientSoundHandler`
                // + `BiomeAmbientSoundsHandler` (20 Hz).
                self.tick_ambient_sounds();
                // `AreaEffectCloud` (tick client) + traînée `DRAGON_BREATH`
                // des boules de feu du dragon (`AbstractHurtingProjectile`).
                self.tick_boss_cloud_particles();
                                         // Portail : le joueur dans un bloc de portail voyage (÷8 / ×8).
                if self.try_portal_travel() {
                    self.tick_accumulator = 0.0;
                    break; // le monde a changé : tick interrompu
                }
                // Entités ciblables pour les explosions (`Explosion.explode`
                // lit cette liste : TNT, lit du Nether/End).
                {
                    use crate::world::block_entity::explosion::{
                        DamageTarget, ExplosionTarget,
                    };
                    let mut targets =
                        Vec::with_capacity(self.mobs.len() + self.items.len() + 1);
                    for (i, m) in self.mobs.iter().enumerate() {
                        let aabb = m.aabb();
                        targets.push(ExplosionTarget {
                            target: DamageTarget::Mob(i),
                            position: [m.position.x, m.position.y, m.position.z],
                            eye_height: m.eye_position().y - m.position.y,
                            aabb_min: [aabb.min.x, aabb.min.y, aabb.min.z],
                            aabb_max: [aabb.max.x, aabb.max.y, aabb.max.z],
                        });
                    }
                    for (i, it) in self.items.iter().enumerate() {
                        let aabb = it.aabb();
                        targets.push(ExplosionTarget {
                            target: DamageTarget::Item(i),
                            position: [it.position.x, it.position.y, it.position.z],
                            eye_height: crate::entity::ITEM_HEIGHT * 0.85,
                            aabb_min: [aabb.min.x, aabb.min.y, aabb.min.z],
                            aabb_max: [aabb.max.x, aabb.max.y, aabb.max.z],
                        });
                    }
                    if let Some(p) = &self.player {
                        let aabb = p.aabb();
                        targets.push(ExplosionTarget {
                            target: DamageTarget::Player,
                            position: [p.position.x, p.position.y, p.position.z],
                            eye_height: p.eye_position().y - p.position.y,
                            aabb_min: [aabb.min.x, aabb.min.y, aabb.min.z],
                            aabb_max: [aabb.max.x, aabb.max.y, aabb.max.z],
                        });
                    }
                    crate::world::block_entity::explosion::set_targets(targets);
                }
                // Ticks unifiés (Vanilla) : planifiés → voisins → random ticks →
                // fluides → redstone ; renvoie l'union des chunks à re-mailler.
                let mut fluid_drops = Vec::new();
                let mut entity_pushes = Vec::new();
                let mut piston_drops = Vec::new();
                let mut scaffolding_drops = Vec::new();
                let mut leaf_drops = Vec::new();
                let mut fluid_fizz = Vec::new();
                let mut scheduled_block_sounds: Vec<(
                    (i32, i32, i32),
                    &'static str,
                    f32,
                    f32,
                )> = Vec::new();
                let mut piston_sounds: Vec<((i32, i32, i32), bool)> = Vec::new();
                let mut dispenser_mobs: Vec<((i32, i32, i32), crate::entity::mob::Mob)> =
                    Vec::new();
                let mut dispenser_egg_mobs: Vec<crate::entity::mob::Mob> = Vec::new();
                let mut dispenser_sounds:
                    Vec<((i32, i32, i32), &'static str, f32, f32)> = Vec::new();
                let mut dispenser_shears: Vec<
                    crate::world::block_entity::dispenser::DispenserShearRequest,
                > = Vec::new();
                let mut dispenser_boats: Vec<crate::world::vehicle::Boat> = Vec::new();
                let mut dispenser_minecarts: Vec<crate::world::vehicle::Minecart> =
                    Vec::new();
                let mut dispenser_armor_stands: Vec<
                    crate::entity::armor_stand::ArmorStand,
                > = Vec::new();
                let mut dispenser_pattern_mobs: Vec<crate::entity::mob::Mob> = Vec::new();
                let mut dispenser_armor: Vec<
                    crate::world::block_entity::dispenser::DispenserArmorRequest,
                > = Vec::new();
                let mut dispenser_mob_equip: Vec<
                    crate::world::block_entity::dispenser::DispenserMobEquipRequest,
                > = Vec::new();
                let mut portal_particles: Vec<([f32; 3], [f32; 3])> = Vec::new();
                let mut dust_particles: Vec<([f32; 3], u32)> = Vec::new();
                let mut sculk_charge_events = Vec::new();
                let mut egg_crack_events = Vec::new();
                let mut sculk_charge_sounds: Vec<([f32; 3], f32, f32)> = Vec::new();
                // `GameRules.RULE_LIMITED_CRAFTING` : lu par `Container::refresh`.
                crate::container::set_limited_crafting(
                    self.game_rules.get("doLimitedCrafting") != 0,
                );
                let local_player_position = self.player.as_ref().map(|p| {
                    [
                        p.position.x as f64,
                        p.position.y as f64,
                        p.position.z as f64,
                    ]
                });
                let local_player_alive = !self.dead && !self.player_health.is_dead();
                let local_player_spectator =
                    self.game_mode == crate::gamerules::GameMode::Spectator;
                if let Ok(mut world) = self.world.lock() {
                    // Conditions du joueur local lues par
                    // `WardenSpawnTracker.tryWarn` (`world.local_player.tracker`
                    // est porté et tické par le monde, persisté par l'app).
                    world.local_player.position = local_player_position;
                    world.local_player.alive = local_player_alive;
                    world.local_player.spectator = local_player_spectator;
                    // `randomTickSpeed` (règle de jeu) → random ticks par section 16³.
                    let speed = self.game_rules.get("randomTickSpeed").clamp(0, 4096) as u32;
                    world.set_random_tick_speed(speed);
                    world.snow_accumulation_height =
                        self.game_rules.get("snowAccumulationHeight").clamp(0, 8) as i32;
                    // `GameRules.RULE_DOFIRETICK` (feu + `LavaFluid.randomTick`).
                    world.do_fire_tick = self.game_rules.get("doFireTick") != 0;
                    // `WaterFluid`/`LavaFluid.canConvertToSource`.
                    world.water_source_conversion =
                        self.game_rules.get("waterSourceConversion") != 0;
                    world.lava_source_conversion =
                        self.game_rules.get("lavaSourceConversion") != 0;
                    // `GameRules.RULE_DOVINESSPREAD` (`VineBlock.randomTick`).
                    crate::world::block::growth::set_do_vines_spread(
                        self.game_rules.get("doVinesSpread") != 0,
                    );
                    // `GameRules.RULE_TNT_EXPLOSION_DROP_DECAY` (TNT amorcée et
                    // wagonnet de TNT, tickés dans le monde).
                    world.tnt_explosion_drop_decay =
                        self.game_rules.get("tntExplosionDropDecay") != 0;
                    // `SculkShriekerBlockEntity.canRespond` : difficulté et
                    // `doWardenSpawning`.
                    world.difficulty = self.worlds.difficulty.min(3) as u8;
                    world.do_warden_spawning =
                        self.game_rules.get("doWardenSpawning") != 0;
                    world.do_mob_spawning = self.game_rules.get("doMobSpawning") != 0;
                    // `GameRules.RULE_MAX_COMMAND_CHAIN_LENGTH` (défaut 65 536) :
                    // plafond des chaînes de blocs de commande et des fonctions.
                    world.max_command_chain_length = self
                        .game_rules
                        .get("maxCommandChainLength")
                        .clamp(0, i64::from(u32::MAX))
                        as usize;
                    // `Entity.checkInsideBlocks` / `DetectorRailBlock` : publie les
                    // entités de l'app dans les instantanés thread-local lus par
                    // `WorldRedstone` pendant le tick du monde (plaques, fils de
                    // déclenchement, wagonnets sur rails).
                    self.publish_redstone_entity_snapshots();
                    // `WardenSpawnTracker.hasNearbyWarden` : boîtes des
                    // Wardens vivants pour le hurleur sculk (rayon 48).
                    world.warden_boxes = self
                        .mobs
                        .iter()
                        .filter(|m| {
                            m.kind == crate::entity::registry::MobKind::Warden
                                && !m.is_dead()
                        })
                        .map(|m| {
                            let b = m.aabb();
                            (
                                [b.min.x as f64, b.min.y as f64, b.min.z as f64],
                                [b.max.x as f64, b.max.y as f64, b.max.z as f64],
                            )
                        })
                        .collect();
                    let t_tick = std::time::Instant::now();
                    let keys = world.tick();
                    crate::redstone::integration::clear_extra_trigger_entities();
                    crate::redstone::integration::clear_minecart_probes();
                    self.perf_tick_max_ms = self
                        .perf_tick_max_ms
                        .max(t_tick.elapsed().as_secs_f32() * 1000.0);
                    if let Some(mesher) = &self.mesher {
                        // Sections marquées **précisément** par une édition
                        // (toutes les écritures de blocs passent par
                        // `mark_block_sections_dirty`). Budget par tick : un
                        // tick de fluides/random ticks peut en salir des
                        // centaines ; les demander toutes d'un coup créait un
                        // lot géant dans l'AsyncMesher (verrou du monde tenu
                        // pendant la copie des bordures). Le reliquat reste en
                        // file et sort aux ticks/frames suivants.
                        let center = world
                            .streaming_center()
                            .unwrap_or((0, 0));
                        // Ne collecte les clés de chunks sales que si le tick
                        // en a signalé (évite un `HashSet` + un parcours de
                        // toute la file à chaque tick au repos).
                        let dirty_keys: Vec<crate::world::world::ChunkKey> =
                            if keys.is_empty() {
                                Vec::new()
                            } else {
                                world
                                    .dirty_sections
                                    .iter()
                                    .map(|s| s.chunk_key())
                                    .filter(|k| keys.contains(k))
                                    .collect()
                            };
                        let precise = world.take_dirty_sections_prioritized(
                            center,
                            crate::world::streaming::MESH_REQUESTS_PER_FRAME,
                        );
                        // Repli : un chunk signalé par le tick **sans** section
                        // précise (écriture directe dans le chunk) doit être
                        // remaillé sur toute la colonne déjà maillée, sinon il
                        // resterait visuellement figé. On teste la file
                        // **entière** (pas seulement le lot prélevé) : une
                        // section précise encore en attente suffit à éviter le
                        // re-maillage massif de la colonne.
                        for key in &keys {
                            if dirty_keys.contains(key) {
                                continue;
                            }
                            for section in world.prepare_changed_sections(*key) {
                                mesher.request_mesh(section);
                            }
                        }
                        for section in precise {
                            mesher.request_mesh(section);
                        }
                    }
                    // Audio redstone : blocs de note (`NoteBlock.playNote`,
                    // instrument + pitch) et cloches (`BellBlock.attemptToRing`).
                    let notes = world.take_note_block_events();
                    let custom_notes = world.take_note_block_custom_events();
                    let bells = world.take_bell_events();
                    scheduled_block_sounds = world.take_block_sounds();
                    piston_sounds = world.take_piston_events();
                    // Distributeurs/goutteurs : sons (`levelEvent` 1000/1001/
                    // 1002, cire, ruche, ancre) et abeilles libérées.
                    dispenser_sounds = world.take_dispenser_sounds();
                    dispenser_shears = world.take_dispenser_shears();
                    dispenser_boats = world.take_dispenser_boats();
                    dispenser_minecarts = world.take_dispenser_minecarts();
                    dispenser_armor_stands = world.take_dispenser_armor_stands();
                    dispenser_pattern_mobs = world.take_dispenser_pattern_mobs();
                    dispenser_armor = world.take_dispenser_armor();
                    dispenser_mob_equip = world.take_dispenser_mob_equip();
                    dispenser_mobs = world.take_dispenser_mobs();
                    dispenser_egg_mobs = world.take_dispenser_spawn_eggs();
                    // Effets différés du module distributeur : particules
                    // (`HAPPY_VILLAGER`/`LARGE_SMOKE`) et `levelEvent`
                    // 2000/2001 (animation de fumée, casse de bloc).
                    let dispenser_particles =
                        crate::world::block_entity::dispenser::take_dispenser_particles();
                    let dispenser_level_events =
                        crate::world::block_entity::dispenser::take_dispenser_level_events();
                    // Capteurs sculk : clics (`block.sculk_sensor.clicking[_stop]`)
                    // et particules `vibration` (trajet vers le capteur).
                    let sculk_clicks = world.take_sculk_clicks();
                    let vibration_particles = world.take_vibration_particles();
                    let shrieker_effects = world.take_sculk_shrieker_effects();
                    let shrieker_darkness = world.take_sculk_shrieker_darkness();
                    let shriek_particles = world.take_sculk_shriek_particles();
                    let catalyst_effects = world.take_sculk_catalyst_effects();
                    let catalyst_particles = world.take_sculk_catalyst_particles();
                    sculk_charge_events = world.take_sculk_charge_events();
                    egg_crack_events = world.take_egg_crack_events();
                    // Particules d'interaction : `PORTAL` (œuf de dragon) et
                    // `DUST` rouge (minerai de redstone, `RedStoneOreBlock`).
                    portal_particles = world.take_portal_particles();
                    dust_particles = world.take_dust_particles();
                    if let Some(renderer) = &mut self.renderer {
                        for p in vibration_particles {
                            renderer.particles_mut().spawn_vibration(
                                cgmath::Vector3::new(p.from[0], p.from[1], p.from[2]),
                                cgmath::Vector3::new(p.to[0], p.to[1], p.to[2]),
                                p.arrival_ticks,
                                p.frequency,
                            );
                        }
                        // Hurlement sculk : `ShriekParticle` à
                        // `(x+0.5, y+0.5, z+0.5)` (événement 3007).
                        for p in shriek_particles {
                            renderer.particles_mut().spawn_shriek(cgmath::Vector3::new(
                                p.pos.0 as f32 + 0.5,
                                p.pos.1 as f32 + 0.5,
                                p.pos.2 as f32 + 0.5,
                            ));
                        }
                        // Bloom du catalyseur sculk : 2 particules
                        // `SCULK_SOUL` à `(x+0.5, y+1.15, z+0.5)`.
                        for p in catalyst_particles {
                            renderer.particles_mut().spawn_with_velocity(
                                crate::render::particles::ParticleKind::SculkSoul,
                                cgmath::Vector3::new(p.pos[0], p.pos[1], p.pos[2]),
                                cgmath::Vector3::new(0.0, 0.0, 0.0),
                            );
                        }
                        // `DragonEggBlock.teleport` : 128 particules `PORTAL`
                        // par téléportation (position + vélocité initiales).
                        for (pos, vel) in portal_particles {
                            renderer.particles_mut().spawn_with_velocity(
                                crate::render::particles::ParticleKind::Portal,
                                cgmath::Vector3::new(pos[0], pos[1], pos[2]),
                                cgmath::Vector3::new(vel[0], vel[1], vel[2]),
                            );
                        }
                        // `RedStoneOreBlock.spawnParticles` : poussière `DUST`
                        // rouge (`DustParticleOptions.REDSTONE`).
                        for (pos, rgb) in dust_particles {
                            renderer.particles_mut().spawn_dust(
                                cgmath::Vector3::new(pos[0], pos[1], pos[2]),
                                rgb,
                            );
                        }
                        // `LevelRenderer.levelEvent(3006)` : charge/pop sculk
                        // depuis les curseurs du `SculkSpreader` (son local
                        // `block.sculk.charge` tiré par le même aléa).
                        for ev in &sculk_charge_events {
                            let pos = ev.pos;
                            if let Some((volume, pitch)) = renderer
                                .particles_mut()
                                .spawn_sculk_charge_event(pos, ev.value, ev.full_block)
                            {
                                sculk_charge_sounds.push((
                                    [
                                        pos.0 as f32 + 0.5,
                                        pos.1 as f32 + 0.5,
                                        pos.2 as f32 + 0.5,
                                    ],
                                    volume,
                                    pitch,
                                ));
                            }
                        }
                        // `LevelRenderer.levelEvent(3009)` : fissures d'œuf
                        // (`EGG_CRACK`) sur les six faces de l'œuf de Sniffer.
                        for pos in &egg_crack_events {
                            renderer.particles_mut().spawn_egg_crack_faces(*pos);
                        }
                        // Particules différées des distributeurs
                        // (`DispenserParticle` : poudre d'os, eau au Nether).
                        for p in dispenser_particles {
                            let kind = match p.kind {
                                crate::world::block_entity::dispenser::DispenserParticleKind::HappyVillager => {
                                    crate::render::particles::ParticleKind::HappyVillager
                                }
                                crate::world::block_entity::dispenser::DispenserParticleKind::LargeSmoke => {
                                    crate::render::particles::ParticleKind::LargeSmoke
                                }
                            };
                            renderer.particles_mut().spawn_with_velocity(
                                kind,
                                cgmath::Vector3::new(p.position[0], p.position[1], p.position[2]),
                                cgmath::Vector3::new(p.velocity[0], p.velocity[1], p.velocity[2]),
                            );
                        }
                        // `LevelRenderer.levelEvent` 2000 (`DispenserAnimation`)
                        // et 2001 (`BlockBreak`) : fumée du distributeur (10
                        // `SMOKE`) et particules de destruction du bloc.
                        for ev in &dispenser_level_events {
                            match ev {
                                crate::world::block_entity::dispenser::DispenserLevelEvent::DispenserAnimation {
                                    pos,
                                    facing,
                                } => {
                                    let (j, i1, k1) = facing.offset();
                                    let (j, i1, k1) = (j as f64, i1 as f64, k1 as f64);
                                    let d10 = pos.0 as f64 + j * 0.6 + 0.5;
                                    let d14 = pos.1 as f64 + i1 * 0.6 + 0.5;
                                    let d20 = pos.2 as f64 + k1 * 0.6 + 0.5;
                                    let mut vrng = ((pos.0 as u32)
                                        .wrapping_mul(73_856_093)
                                        ^ (pos.1 as u32).wrapping_mul(19_349_663)
                                        ^ (pos.2 as u32).wrapping_mul(83_492_791)
                                        ^ 0x9E37_79B9)
                                        | 1;
                                    let mut next_gaussian = |rng: &mut u32| {
                                        let u1 = (crate::entity::rand01(rng) as f64).max(1e-7);
                                        let u2 = crate::entity::rand01(rng) as f64;
                                        (-2.0 * u1.ln()).sqrt()
                                            * (std::f64::consts::TAU * u2).cos()
                                    };
                                    for _ in 0..10 {
                                        let d28 = crate::entity::rand01(&mut vrng) as f64 * 0.2 + 0.01;
                                        let d2 = d10
                                            + j * 0.01
                                            + (crate::entity::rand01(&mut vrng) as f64 - 0.5) * k1 * 0.5;
                                        let d3 = d14
                                            + i1 * 0.01
                                            + (crate::entity::rand01(&mut vrng) as f64 - 0.5) * i1 * 0.5;
                                        let d32 = d20
                                            + k1 * 0.01
                                            + (crate::entity::rand01(&mut vrng) as f64 - 0.5) * j * 0.5;
                                        let d4 = j * d28 + next_gaussian(&mut vrng) * 0.01;
                                        let d5 = i1 * d28 + next_gaussian(&mut vrng) * 0.01;
                                        let d6 = k1 * d28 + next_gaussian(&mut vrng) * 0.01;
                                        renderer.particles_mut().spawn_with_velocity(
                                            crate::render::particles::ParticleKind::Smoke,
                                            cgmath::Vector3::new(d2 as f32, d3 as f32, d32 as f32),
                                            cgmath::Vector3::new(d4 as f32, d5 as f32, d6 as f32),
                                        );
                                    }
                                }
                                crate::world::block_entity::dispenser::DispenserLevelEvent::BlockBreak {
                                    pos,
                                    state,
                                } => {
                                    let block = crate::world::block::block_of_state(*state);
                                    if crate::minecraft_data::block_name(block) != "air" {
                                        let tint = super::gameplay::block_break_tint(
                                            &world, block, pos.0, pos.2,
                                        );
                                        renderer.particles_mut().spawn_block_break_tinted(
                                            block,
                                            cgmath::Vector3::new(
                                                pos.0 as f32 + 0.5,
                                                pos.1 as f32 + 0.5,
                                                pos.2 as f32 + 0.5,
                                            ),
                                            tint,
                                        );
                                    }
                                }
                                // `levelEvent(2009)` : 8 particules `CLOUD` à
                                // `(x + rand, y + 1.2, z + rand)` vitesse nulle
                                // (`WetSpongeBlock.onPlace` au Nether).
                                crate::world::block_entity::dispenser::DispenserLevelEvent::WetSpongeDry {
                                    pos,
                                } => {
                                    for _ in 0..8 {
                                        let dx = crate::entity::rand01(&mut self.rng) as f32;
                                        let dz = crate::entity::rand01(&mut self.rng) as f32;
                                        renderer.particles_mut().spawn_with_velocity(
                                            crate::render::particles::ParticleKind::Cloud,
                                            cgmath::Vector3::new(
                                                pos.0 as f32 + dx,
                                                pos.1 as f32 + 1.2,
                                                pos.2 as f32 + dz,
                                            ),
                                            cgmath::Vector3::new(0.0, 0.0, 0.0),
                                        );
                                    }
                                }
                                // `levelEvent(1504)` : `spawnDripParticle` sur la
                                // pointe de la stalactite — position Vanilla
                                // `(x+0.5, (y+1)-0.6875-0.0625, z+0.5)` = y+0.25.
                                crate::world::block_entity::dispenser::DispenserLevelEvent::DripstoneDrip {
                                    pos,
                                    lava,
                                } => {
                                    let kind = if *lava {
                                        crate::render::particles::ParticleKind::DrippingDripstoneLava
                                    } else {
                                        crate::render::particles::ParticleKind::DrippingDripstoneWater
                                    };
                                    renderer.particles_mut().spawn_with_velocity(
                                        kind,
                                        cgmath::Vector3::new(
                                            pos.0 as f32 + 0.5,
                                            pos.1 as f32 + 0.25,
                                            pos.2 as f32 + 0.5,
                                        ),
                                        cgmath::Vector3::new(0.0, 0.0, 0.0),
                                    );
                                }
                                // 1045/1046/1047 : sons locaux traités dans le
                                // bloc audio ci-dessous.
                                crate::world::block_entity::dispenser::DispenserLevelEvent::PointedDripstoneLand { .. }
                                | crate::world::block_entity::dispenser::DispenserLevelEvent::CauldronDrip { .. } => {}
                            }
                        }
                    }
                    // `SculkShriekerBlockEntity.tryRespond` →
                    // `Warden.applyDarknessAround(..., 40)` : demandes publiées
                    // à la fin des 90 ticks de hurlement. L'effet s'applique au
                    // joueur en survie/aventure (`MobEffectUtil.
                    // addEffectToPlayersAround`), à moins de 40 blocs du centre
                    // du bloc, si l'instance restante est ≤ 199 ticks.
                    if let Some(player) = &self.player {
                        let survival = matches!(
                            self.game_mode,
                            crate::gamerules::GameMode::Survival
                                | crate::gamerules::GameMode::Adventure
                        );
                        if survival {
                            for request in &shrieker_darkness {
                                let dx =
                                    player.position.x - (request.center.0 as f32 + 0.5);
                                let dy =
                                    player.position.y - (request.center.1 as f32 + 0.5);
                                let dz =
                                    player.position.z - (request.center.2 as f32 + 0.5);
                                let r = crate::entity::effect::SCULK_SHRIEKER_DARKNESS_RADIUS;
                                if dx * dx + dy * dy + dz * dz < r * r
                                    && self.worlds.effects.should_refresh_darkness()
                                {
                                    self.worlds
                                        .effects
                                        .add(crate::entity::effect::darkness_instance());
                                }
                            }
                        }
                    }
                    if let Some(a) = &mut self.audio {
                        for (pos, volume, pitch) in sculk_charge_sounds.drain(..) {
                            a.play_at_varied(
                                crate::audio::SoundEvent::SculkBlockCharge,
                                pos,
                                volume,
                                pitch,
                            );
                        }
                        for click in sculk_clicks {
                            let event = if click.stop {
                                crate::audio::SoundEvent::SculkSensorClickingStop
                            } else {
                                crate::audio::SoundEvent::SculkSensorClicking
                            };
                            a.play_at(
                                event,
                                [
                                    click.pos.0 as f32 + 0.5,
                                    click.pos.1 as f32 + 0.5,
                                    click.pos.2 as f32 + 0.5,
                                ],
                            );
                        }
                        // Hurleurs sculk : `block.sculk_shrieker.shriek`,
                        // réponses de Warden (`entity.warden.nearby_*`,
                        // `listening_angry`) et émergence (`entity.warden.emerge`).
                        for effect in shrieker_effects {
                            let category = if effect.sound.starts_with("block.") {
                                crate::audio::SoundCategory::Blocks
                            } else {
                                crate::audio::SoundCategory::Hostile
                            };
                            a.play_named(
                                effect.sound,
                                category,
                                [
                                    effect.pos.0 as f32 + 0.5,
                                    effect.pos.1 as f32 + 0.5,
                                    effect.pos.2 as f32 + 0.5,
                                ],
                                effect.volume,
                                effect.pitch,
                            );
                        }
                        // Catalyseurs sculk : `block.sculk_catalyst.bloom`,
                        // `block.sculk.spread`, poses de pousses sculk.
                        for effect in catalyst_effects {
                            a.play_named(
                                effect.sound,
                                crate::audio::SoundCategory::Blocks,
                                [
                                    effect.pos.0 as f32 + 0.5,
                                    effect.pos.1 as f32 + 0.5,
                                    effect.pos.2 as f32 + 0.5,
                                ],
                                effect.volume,
                                effect.pitch,
                            );
                        }
                    }
                    // `NoteBlock.triggerEvent` : `NoteParticle` à
                    // `(x+0.5, y+1.2, z+0.5)` pour les instruments accordables
                    // (seuls les `BASE_BLOCK` en émettent).
                    for (pos, instrument, note) in &notes {
                        if crate::render::particles_ambient::note_block_is_tunable(instrument) {
                            if let Some(renderer) = &mut self.renderer {
                                renderer.particles_mut().spawn_note(
                                    cgmath::Vector3::new(
                                        pos.0 as f32 + 0.5,
                                        pos.1 as f32 + 1.2,
                                        pos.2 as f32 + 0.5,
                                    ),
                                    *note,
                                    cgmath::Vector3::new(*note as f32 / 24.0, 0.0, 0.0),
                                );
                            }
                        }
                    }
                    if let Some(a) = &mut self.audio {
                        for (pos, instrument, note) in notes {
                            a.play_at(
                                crate::audio::SoundEvent::NoteBlockInstrument {
                                    instrument,
                                    note,
                                },
                                [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                            );
                        }
                        // `NoteBlock.triggerEvent` : tête personnalisée
                        // (`note_block_sound`), source RECORDS, volume 3.0,
                        // pitch 1.0 (`CUSTOM_HEAD` non accordable).
                        for (pos, sound) in custom_notes {
                            a.play_named(
                                &sound,
                                crate::audio::SoundCategory::Records,
                                [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                                3.0,
                                1.0,
                            );
                        }
                        for pos in bells {
                            a.play_at(
                                crate::audio::SoundEvent::BellUse,
                                [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                            );
                        }
                        for (pos, name, volume, pitch) in scheduled_block_sounds.drain(..) {
                            a.play_named(
                                name,
                                crate::audio::SoundCategory::Blocks,
                                [
                                    pos.0 as f32 + 0.5,
                                    pos.1 as f32 + 0.5,
                                    pos.2 as f32 + 0.5,
                                ],
                                volume,
                                pitch,
                            );
                        }
                        // `PistonBaseBlock.triggerEvent` : `block.piston.extend`
                        // (pitch 0.6..0.85) / `block.piston.contract` (0.6..0.75),
                        // volume 0.5, à la base du piston.
                        for (pos, extending) in piston_sounds.drain(..) {
                            a.play_at(
                                if extending {
                                    crate::audio::SoundEvent::PistonExtend
                                } else {
                                    crate::audio::SoundEvent::PistonRetract
                                },
                                [
                                    pos.0 as f32 + 0.5,
                                    pos.1 as f32 + 0.5,
                                    pos.2 as f32 + 0.5,
                                ],
                            );
                        }
                        // `levelEvent` 2001 : son de casse du `SoundType`
                        // (`playLocalSound(..., (volume + 1) / 2, pitch * 0.8)`).
                        // `levelEvent` 1045/1046/1047 : sons locaux de dripstone
                        // (volume 2.0, pitch `random × 0.1 + 0.9`).
                        for ev in &dispenser_level_events {
                            match ev {
                                crate::world::block_entity::dispenser::DispenserLevelEvent::BlockBreak {
                                    pos,
                                    state,
                                } => {
                                    let block = crate::world::block::block_of_state(*state);
                                    if crate::minecraft_data::block_name(block) != "air" {
                                        a.play_block(
                                            block,
                                            crate::audio::BlockAction::Break,
                                            [
                                                pos.0 as f32 + 0.5,
                                                pos.1 as f32 + 0.5,
                                                pos.2 as f32 + 0.5,
                                            ],
                                        );
                                    }
                                }
                                crate::world::block_entity::dispenser::DispenserLevelEvent::PointedDripstoneLand {
                                    pos,
                                } => {
                                    let pitch = 0.9
                                        + crate::entity::rand01(&mut self.rng) * 0.1;
                                    a.play_at_varied(
                                        crate::audio::SoundEvent::PointedDripstoneLand,
                                        [
                                            pos.0 as f32 + 0.5,
                                            pos.1 as f32 + 0.5,
                                            pos.2 as f32 + 0.5,
                                        ],
                                        2.0,
                                        pitch,
                                    );
                                }
                                crate::world::block_entity::dispenser::DispenserLevelEvent::CauldronDrip {
                                    pos,
                                    lava,
                                } => {
                                    let pitch = 0.9
                                        + crate::entity::rand01(&mut self.rng) * 0.1;
                                    let event = if *lava {
                                        crate::audio::SoundEvent::PointedDripstoneDripLavaIntoCauldron
                                    } else {
                                        crate::audio::SoundEvent::PointedDripstoneDripWaterIntoCauldron
                                    };
                                    a.play_at_varied(
                                        event,
                                        [
                                            pos.0 as f32 + 0.5,
                                            pos.1 as f32 + 0.5,
                                            pos.2 as f32 + 0.5,
                                        ],
                                        2.0,
                                        pitch,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                    // Blocs détruits par un fluide (`WaterFluid.beforeDestroyingBlock`)
                    // et fizz de la lave (`levelEvent(1501)`) : traités hors verrou.
                    fluid_drops = world.take_fluid_drops();
                    entity_pushes = world.take_pending_entity_pushes();
                    piston_drops = world.take_piston_drops();
                    scaffolding_drops = world.take_scaffolding_drops();
                    leaf_drops = world.take_leaf_drops();
                    fluid_fizz = world.take_fluid_fizz();
                }
                // `Block.pushEntitiesUp` du tick monde : soulève joueur/mobs
                // immédiatement (avant le tick de physique suivant).
                self.apply_entity_pushes(entity_pushes);
                // Abeilles relâchées par un distributeur (ruche vidée par une
                // bouteille ou des cisailles) : sortie sur la face +X.
                for (pos, mut mob) in dispenser_mobs {
                    let width = mob.width();
                    mob.position = cgmath::Vector3::new(
                        pos.0 as f32 + 1.0 + 0.55 + width / 2.0,
                        pos.1 as f32 + 0.5 - mob.height() / 2.0,
                        pos.2 as f32 + 0.5,
                    );
                    self.mobs.push(mob);
                    if let Some(a) = &mut self.audio {
                        a.play_named(
                            "block.beehive.exit",
                            crate::audio::SoundCategory::Blocks,
                            [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                            1.0,
                            1.0,
                        );
                    }
                }
                // Entités posées/invoquées par les distributeurs : bateaux,
                // wagonnets, armor stands et golems/withers des motifs
                // (`CarvedPumpkinBlock`/`WitherSkullBlock`).
                self.apply_dispenser_spawns(
                    dispenser_boats,
                    dispenser_minecarts,
                    dispenser_armor_stands,
                    dispenser_pattern_mobs,
                );
                // Équipements différés (armor stands, montures) : résolus
                // avant la lecture des sons pour permettre le remplacement
                // `block.dispenser.fail` → `block.dispenser.dispense`.
                self.resolve_dispenser_armor(dispenser_armor, &mut dispenser_sounds);
                self.resolve_dispenser_mob_equip(dispenser_mob_equip, &mut dispenser_sounds);
                // Cisailles distribuées : la demande de tonte est résolue ici
                // (les mobs vivent dans `App::mobs`) ; un succès corrige le son
                // d'échec en `block.dispenser.dispense` avant lecture audio.
                self.resolve_dispenser_shears(dispenser_shears, &mut dispenser_sounds);
                if let Some(a) = &mut self.audio {
                    for (pos, name, volume, pitch) in dispenser_sounds {
                        a.play_named(
                            name,
                            crate::audio::SoundCategory::Blocks,
                            [pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5],
                            volume,
                            pitch,
                        );
                    }
                }
                // Œufs de spawn distribués (`DispenseItemBehavior` des
                // `SpawnEggItem`) : le mob est déjà positionné au centre du
                // bloc devant (`EntityType.spawn`), on l'ajoute tel quel et on
                // joue son ambiance (`Mob.playAmbientSound` dans
                // `EntityType.create`).
                for mob in dispenser_egg_mobs {
                    let center = [
                        mob.position.x,
                        mob.position.y + mob.height() * 0.5,
                        mob.position.z,
                    ];
                    let kind = mob.kind;
                    self.mobs.push(mob);
                    if let Some(a) = &mut self.audio {
                        let ev = crate::audio::mob_event(
                            kind.path(),
                            crate::audio::MobSoundAction::Ambient,
                        )
                        .unwrap_or(crate::audio::SoundEvent::MobAmbient);
                        a.play_at(ev, center);
                    }
                }
                // `WaterFluid.beforeDestroyingBlock` → `Block.dropResources` :
                // items réels du bloc remplacé, comme une casse.
                for (pos, state) in fluid_drops {
                    let id = crate::world::block::block_of_state(state);
                    self.spawn_drops_state(id, state, None, pos.0, pos.1, pos.2);
                }
                // `PistonBaseBlock.moveBlocks` → `Block.dropResources` des
                // blocs `DESTROY` (plantes, torches…) : items réels au sol.
                for (pos, state) in piston_drops {
                    let id = crate::world::block::block_of_state(state);
                    self.spawn_drops_state(id, state, None, pos.0, pos.1, pos.2);
                }
                // `ScaffoldingBlock.tick` → `destroyBlock(pos, true)` :
                // butin de l'échafaudage instable cassé.
                for (pos, state) in scaffolding_drops {
                    let id = crate::world::block::block_of_state(state);
                    self.spawn_drops_state(id, state, None, pos.0, pos.1, pos.2);
                }
                // `LeavesBlock.randomTick` → `dropResources` + `removeBlock` :
                // butin des feuilles décomposées (pousse, bâton, pomme…).
                for (pos, state) in leaf_drops {
                    let id = crate::world::block::block_of_state(state);
                    self.spawn_drops_state(id, state, None, pos.0, pos.1, pos.2);
                }
                // `levelEvent(1501)` : quelques `LargeSmoke` + `block.lava.extinguish`.
                for pos in fluid_fizz {
                    let center = cgmath::Vector3::new(
                        pos.0 as f32 + 0.5,
                        pos.1 as f32 + 0.5,
                        pos.2 as f32 + 0.5,
                    );
                    if let Some(renderer) = &mut self.renderer {
                        for _ in 0..8 {
                            let vx = crate::entity::rand01(&mut self.rng) as f32 - 0.5;
                            let vy = crate::entity::rand01(&mut self.rng) as f32 - 0.5;
                            let vz = crate::entity::rand01(&mut self.rng) as f32 - 0.5;
                            renderer.particles_mut().spawn_with_velocity(
                                crate::render::particles::ParticleKind::LargeSmoke,
                                center,
                                cgmath::Vector3::new(vx, vy, vz),
                            );
                        }
                    }
                    if let Some(a) = &mut self.audio {
                        a.lava_extinguish_at([center.x, center.y, center.z]);
                    }
                }
                // Dégâts/recul des explosions (TNT, lit) puis butin des blocs
                // détruits — appliqués hors du verrou du monde.
                let mut destroyed_bundle_drops: Vec<(
                    crate::inventory::ItemStack,
                    Option<crate::minecraft_data::ItemMeta>,
                    cgmath::Vector3<f32>,
                )> = Vec::new();
                for dmg in
                    crate::world::block_entity::explosion::take_pending_entity_damage()
                {
                    let kb = cgmath::Vector3::new(
                        dmg.knockback[0],
                        dmg.knockback[1],
                        dmg.knockback[2],
                    );
                    match dmg.target {
                        crate::world::block_entity::explosion::DamageTarget::Player => {
                            // `Explosion.hurt` : la source est le centre de
                            // l'explosion. Le recul pointe du centre vers le
                            // joueur, on reconstruit la direction opposée.
                            let player_pos = self
                                .player
                                .map(|p| [p.position.x, p.position.y, p.position.z]);
                            let len = (kb.x * kb.x + kb.z * kb.z).sqrt();
                            let blocked = match player_pos {
                                Some(pos) if len > 1.0e-6 => {
                                    let source = [
                                        pos[0] - kb.x / len * 10.0,
                                        pos[1],
                                        pos[2] - kb.z / len * 10.0,
                                    ];
                                    self.try_block_damage(dmg.damage, source, false, false)
                                }
                                _ => false,
                            };
                            if !blocked {
                                if self.player_health.apply_damage(dmg.damage) {
                                    let source = match dmg.source {
                                        Some(crate::world::block_entity::tnt::TntOwner::Player) => {
                                            crate::entity::damage_source::DamageSource::new(
                                                crate::entity::damage_source::DamageCause::PlayerExplosion,
                                            )
                                            .with_attacker(self.player_name.clone())
                                        }
                                        Some(crate::world::block_entity::tnt::TntOwner::Mob(kind)) => {
                                            crate::entity::damage_source::DamageSource::new(
                                                crate::entity::damage_source::DamageCause::PlayerExplosion,
                                            )
                                            .with_attacker(kind.display_name())
                                        }
                                        None => crate::entity::damage_source::DamageSource::new(
                                            crate::entity::damage_source::DamageCause::Explosion,
                                        ),
                                    };
                                    self.player_health.record_damage_source(source);
                                }
                                // `ProtectionEnchantment.getExplosionKnockbackAfterDampener`
                                // (niveau max sur l'équipement, Protection contre
                                // les explosions : ×(1 − 0,15 × niveau)).
                                let blast = self
                                    .inventory
                                    .armor_max_enchant_level("blast_protection");
                                let factor = crate::entity::enchant_effects::explosion_knockback_after_dampener(
                                    1.0, blast,
                                );
                                if let Some(p) = self.player.as_mut() {
                                    p.velocity += kb * factor;
                                    p.on_ground = false;
                                }
                            }
                        }
                        crate::world::block_entity::explosion::DamageTarget::Mob(i) => {
                            if let Some(m) = self.mobs.get_mut(i) {
                                if let Some(skulls) = dmg.creeper_skulls.clone() {
                                    m.hurt_from_charged_creeper_explosion(
                                        dmg.damage,
                                        skulls,
                                    );
                                } else {
                                    m.hurt_from_explosion(dmg.damage, dmg.source);
                                }
                                let blast = m.equipment_max_enchant_level("blast_protection");
                                let factor = crate::entity::enchant_effects::explosion_knockback_after_dampener(
                                    1.0, blast,
                                );
                                m.velocity += kb * factor;
                            }
                        }
                        crate::world::block_entity::explosion::DamageTarget::Item(i) => {
                            if let Some(it) = self.items.get_mut(i) {
                                if it.hurt_by_explosion(dmg.damage) && it.health <= 0 {
                                    for (stack, meta) in
                                        crate::container::bundle::destroyed_drops(
                                            it.item_id,
                                            it.meta.as_ref(),
                                        )
                                    {
                                        destroyed_bundle_drops.push((stack, meta, it.position));
                                    }
                                    it.count = 0;
                                }
                                it.velocity += kb;
                            }
                        }
                    }
                }
                // Les piles détruites par une explosion (`ItemEntity.hurt` →
                // `discard`) sont retirées après application des index publiés.
                self.items.retain(|it| it.count > 0);
                for (stack, meta, position) in destroyed_bundle_drops {
                    self.spawn_item_stack_at(stack, meta, position);
                }
                let tile_drops = self.game_rules.get("doTileDrops") != 0;
                for drop in
                    crate::world::block_entity::explosion::take_explosion_drops()
                {
                    // `Block.popResource` (drops de table, contenus de
                    // conteneurs, shulker) est conditionné par `doTileDrops`.
                    if !tile_drops && !drop.bypasses_do_tile_drops {
                        continue;
                    }
                    let stack = drop.stack;
                    let (item_id, block_id) = if stack.item {
                        let name = crate::minecraft_data::item_name_by_id(stack.id as u32)
                            .unwrap_or("");
                        (stack.id, crate::container::furnace::visual_block(name))
                    } else {
                        (
                            crate::minecraft_data::item_for_block(stack.id).unwrap_or(stack.id),
                            stack.id,
                        )
                    };
                    let mut ent = crate::entity::ItemEntity::spawn_item(
                        item_id,
                        block_id,
                        stack.count as u32,
                        drop.pos.0,
                        drop.pos.1,
                        drop.pos.2,
                        &mut self.rng,
                    );
                    ent.meta = drop.meta;
                    self.items.push(ent);
                }
                // `Explosion.finalizeExplosion` : `EXPLOSION_EMITTER`
                // (rayon >= 2, TNT/lit) ou `EXPLOSION` directe.
                for ev in
                    crate::world::block_entity::explosion::take_pending_explosion_particles()
                {
                    if let Some(renderer) = &mut self.renderer {
                        renderer.particles_mut().spawn_explosion(
                            cgmath::Vector3::new(
                                ev.center[0] as f32,
                                ev.center[1] as f32,
                                ev.center[2] as f32,
                            ),
                            ev.emitter,
                        );
                    }
                }
                // `TntBlock.explode` (`entity.tnt.primed`, BLOCKS) et
                // `PrimedTnt.tick` (fumée `SMOKE` à `(x, y + 0.5, z)`).
                for fx in crate::world::block_entity::tnt::take_pending_fx() {
                    match fx {
                        crate::world::block_entity::tnt::TntFx::Primed { pos } => {
                            if let Some(a) = &mut self.audio {
                                a.play_named(
                                    "entity.tnt.primed",
                                    crate::audio::SoundCategory::Blocks,
                                    [pos[0] as f32, pos[1] as f32, pos[2] as f32],
                                    1.0,
                                    1.0,
                                );
                            }
                        }
                        crate::world::block_entity::tnt::TntFx::Smoke { pos } => {
                            if let Some(renderer) = &mut self.renderer {
                                renderer.particles_mut().spawn_with_velocity(
                                    crate::render::particles::ParticleKind::Smoke,
                                    cgmath::Vector3::new(
                                        pos[0] as f32,
                                        pos[1] as f32,
                                        pos[2] as f32,
                                    ),
                                    cgmath::Vector3::new(0.0, 0.0, 0.0),
                                );
                            }
                        }
                        crate::world::block_entity::tnt::TntFx::HoneySlide {
                            pos,
                            sound,
                            particles,
                        } => {
                            if sound {
                                if let Some(a) = &mut self.audio {
                                    a.play_named(
                                        "block.honey_block.slide",
                                        crate::audio::SoundCategory::Neutral,
                                        [pos[0] as f32, pos[1] as f32, pos[2] as f32],
                                        1.0,
                                        1.0,
                                    );
                                }
                            }
                            if particles {
                                if let (Some(renderer), Some(block)) = (
                                    &mut self.renderer,
                                    crate::minecraft_data::id_by_name("honey_block"),
                                ) {
                                    renderer.particles_mut().spawn_block_particles(
                                        block,
                                        cgmath::Vector3::new(
                                            pos[0] as f32,
                                            pos[1] as f32,
                                            pos[2] as f32,
                                        ),
                                        5,
                                    );
                                }
                            }
                        }
                    }
                }
                // Blocs de commande et fonctions de data packs : le tick a
                // collecté les commandes, on les exécute hors du verrou (une
                // seule fois par pas de simulation).
                self.run_pending_world_commands();
                // Particules : un tick Vanilla (spawns câblés côté gameplay).
                if let Some(renderer) = &mut self.renderer {
                    renderer.tick_particles(1);
                    // Sons locaux émis par le tick des particules (atterrissage
                    // des gouttes de dripstone / miel : `playLocalSound`).
                    let particle_sounds = renderer.particles_mut().take_sounds();
                    if let Some(audio) = &mut self.audio {
                        for ev in particle_sounds {
                            use crate::render::particles::ParticleSoundKind;
                            let sound = match ev.kind {
                                ParticleSoundKind::PointedDripstoneDripWater => {
                                    crate::audio::SoundEvent::PointedDripstoneDripWater
                                }
                                ParticleSoundKind::PointedDripstoneDripLava => {
                                    crate::audio::SoundEvent::PointedDripstoneDripLava
                                }
                                ParticleSoundKind::BeehiveDrip => {
                                    crate::audio::SoundEvent::BeehiveDrip
                                }
                            };
                            audio.play_at(sound, ev.position);
                        }
                    }
                }
                // `GameRenderer.tick` : `darkenWorldAmount` des barres de boss.
                let darken = self.boss_overlay_darkens_screen();
                if let Some(renderer) = &mut self.renderer {
                    renderer.tick_darken_world(darken);
                }
                self.tick_accumulator -= physics::TICK_SECONDS;
                steps += 1;
            }
            self.pie_profiler.pop();

            // Audio : auditeur = yeux du joueur (sons spatialisés) + musique de
            // jeu (`Minecraft.getSituationalMusic` : End/boss, sous-l'eau par
            // biome, créatif, musique de biome ou `Musics.GAME`).
            if let (Some(a), Some(p)) = (&mut self.audio, &self.player) {
                let e = p.eye_position();
                a.set_listener([e.x, e.y, e.z], p.camera.yaw);
                use crate::world::gen::dimension::Dimension;
                let player_pos =
                    cgmath::Vector3::new(p.position.x, p.position.y, p.position.z);
                let is_underwater = p.in_water && p.eye_in_water;
                let (dimension, biome_music, underwater_biome) = {
                    let world = self.world.lock().ok();
                    let dimension = world
                        .as_ref()
                        .map(|w| w.dimension)
                        .unwrap_or(Dimension::Overworld);
                    let biome = world.as_ref().and_then(|w| {
                        w.biome_id_at(
                            player_pos.x.floor() as i32,
                            player_pos.y.floor() as i32,
                            player_pos.z.floor() as i32,
                        )
                    });
                    (
                        dimension,
                        biome.and_then(crate::world::gen::biome::background_music_event),
                        biome.is_some_and(crate::world::gen::biome::plays_underwater_music),
                    )
                };
                let boss_music = collect_hud_boss_bars(
                    Some(player_pos),
                    &self.worlds.bosses,
                    self.worlds.end_fight.as_ref(),
                    &self.worlds.raids,
                    &[],
                )
                .iter()
                .any(|bar| bar.play_boss_music);
                let playing_underwater = a.is_playing_music_event("music.under_water");
                let situation = situational_music(
                    dimension,
                    self.game_mode,
                    is_underwater,
                    underwater_biome,
                    playing_underwater,
                    biome_music,
                    boss_music,
                );
                a.tick_music_situation(frame_dt, situation);
            }

            // Ciel : heure du monde, phase de lune, météo, nuages, graine et
            // distance de rendu (jour/nuit, soleil/lune/étoiles, pluie/neige).
            if let Some(renderer) = &mut self.renderer {
                // `LightTexture` : échelle de vision nocturne de la frame.
                let partial = (self.tick_accumulator / physics::TICK_SECONDS)
                    .clamp(0.0, 1.0);
                let nv_duration = self
                    .worlds
                    .effects
                    .get("minecraft:night_vision")
                    .map(|e| if e.is_infinite() { 400 } else { e.duration });
                let has_conduit = self
                    .worlds
                    .effects
                    .get("minecraft:conduit_power")
                    .is_some();
                let eye_in_water = self
                    .player
                    .as_ref()
                    .is_some_and(|p| p.eye_in_water);
                let water_vision = crate::render::lightmap::water_vision_scale(
                    self.player_water_vision_time,
                    eye_in_water,
                );
                let nv = crate::render::lightmap::effective_light_vision(
                    nv_duration,
                    has_conduit,
                    self.player_water_vision_time,
                    eye_in_water,
                    partial,
                );
                renderer.set_night_vision(nv);
                renderer.set_water_vision(water_vision);
                // Darkness : `FogRenderer` (facteur interpolé) + `LightTexture`
                // (`f3 = factor × darknessEffectScale`,
                // `f4 = calculateDarknessScale(...) × scale`).
                let darkness_factor = self.worlds.effects.darkness_factor(partial);
                let darkness_option =
                    self.opts.get(options::Opt::DarknessEffectScale) as f32;
                let darkness_gamma = darkness_factor * darkness_option;
                let darkness_scale = (((self.player_walk.age_ticks - partial)
                    * std::f32::consts::PI
                    * 0.025)
                    .cos()
                    .max(0.0))
                    * 0.45
                    * darkness_gamma
                    * darkness_option;
                renderer.set_darkness(darkness_factor, darkness_gamma, darkness_scale);
                renderer.set_blindness(
                    self.worlds
                        .effects
                        .get("minecraft:blindness")
                        .map(|e| e.duration),
                );
                renderer.set_time_of_day(self.world_time.rem_euclid(24000) as f32 / 24000.0);
                renderer.set_moon_phase(self.world_time.div_euclid(24000).rem_euclid(8) as u8);
                renderer.set_weather_mode(self.weather);
                // `ClientLevel.getRainLevel(partialTick)` / `getThunderLevel` :
                // niveaux interpolés (`WeatherLevels`) pour le ciel, le
                // brouillard et `renderSnowAndRain`.
                let rain_level = self.weather_levels.get_rain_level(partial);
                let thunder_level = self.weather_levels.get_thunder_level(partial);
                renderer.set_weather_levels(rain_level, thunder_level);
                renderer.set_sky_flash_time(self.worlds.sky_flash_time);
                renderer.set_lightning_bolts(&self.worlds.lightnings);
                renderer.set_clouds(self.opts.index(options::Opt::Clouds) as u8);
                // `WorldBorder.getSize()` interpole au temps mural ; l'app
                // publie l'état rendu chaque frame (`LevelRenderer`).
                let border_now = crate::world::world_border::now_ms();
                renderer.set_world_border(
                    self.world_border.center_x(),
                    self.world_border.center_z(),
                    self.world_border.size(border_now),
                    self.world_border.status().color(),
                );
                if let Ok(world) = self.world.lock() {
                    renderer.set_world_seed(world.generator.seed() as i64);
                    renderer.set_render_distance(world.render_distance);
                    renderer.set_dimension(world.dimension);
                }
                // Éclairage des colonnes de pluie/neige (`getLightColor`) : le
                // `Renderer` ne porte pas le `World`, on publie donc le handle.
                crate::render::weather::bind_world(&self.world);
                crate::render::particles::bind_world(&self.world);
            }

            // `ScreenEffectRenderer.renderScreenEffect` n'est appelé que par
            // `GameRenderer.renderItemInHand` : `renderFire` exige la 1ʳᵉ
            // personne et un joueur non spectateur (`!isSpectator`).
            // (`underwater` pilote aussi le brouillard : il n'est pas gaté ici,
            // comme `FogRenderer` qui s'applique dans toutes les caméras.)
            let first_person = self.camera_mode == 0;
            let on_fire = first_person
                && self.game_mode != gamerules::GameMode::Spectator
                && self.player_health.is_on_fire();
            // `getViewBlockingState` : `!player.noPhysics` (`Player.noPhysics =
            // isSpectator()`), donc jamais en spectateur.
            let seek_head_block = first_person && self.game_mode != gamerules::GameMode::Spectator;
            // `getFov(camera, partialTick, false)` : projection de la main et des
            // overlays de `renderScreenEffect` (bloc dans la tête, feu) — base
            // fixe 70°, modificateurs mort/fluide.
            let effect_fov = if first_person {
                let partial = (self.tick_accumulator / physics::TICK_SECONDS).clamp(0.0, 1.0);
                self.screen_effect_fov(partial)
            } else {
                70.0
            };
            // `Player.isScoping` : longue-vue utilisée en 1ʳᵉ personne (même
            // condition que `tick_fov`, donc que le zoom du FOV).
            let scoping = first_person
                && self.player_health.use_item.is_some_and(|u| {
                    u.is_item
                        && crate::minecraft_data::item_name_by_id(u.item_id as u32)
                            == Some("spyglass")
                });
            // `Gui.render` : `getInventory().getArmor(3)` = citrouille sculptée,
            // 1ʳᵉ personne et **pas** en longue-vue (`else` du `isScoping`).
            let pumpkin_blur = first_person
                && !scoping
                && {
                    let stack = self.inventory.slots
                        [crate::inventory::Inventory::armor_slot(3)];
                    !stack.is_empty()
                        && if stack.item {
                            crate::minecraft_data::item_name_by_id(stack.id as u32)
                                == Some("carved_pumpkin")
                        } else {
                            crate::minecraft_data::block_name(stack.id) == "carved_pumpkin"
                        }
                };

            // Environnement (fluides/portail/vignette/feu/longue-vue) : mêmes
            // conditions que `FogRenderer` / `Gui.render`.
            if let (Some(renderer), Some(p)) = (&mut self.renderer, &self.player) {
                if let Ok(world) = self.world.lock() {
                    let eye = p.eye_position();
                    let b = world.get_block_world(
                        eye.x.floor() as i32,
                        eye.y.floor() as i32,
                        eye.z.floor() as i32,
                    );
                    let light = world.get_light_world(
                        eye.x.floor() as i32,
                        eye.y.floor() as i32,
                        eye.z.floor() as i32,
                    );
                    let sky_level = (crate::world::chunk::light::sky_light_of(light) as f32
                        * renderer.sky_darken())
                    .round() as u8;
                    let level = crate::world::chunk::light::block_light_of(light).max(sky_level);
                    let under_light = crate::render::lightmap::get_brightness(
                        world.dimension.ambient_light(),
                        level,
                    );
                    // `Gui.tick` : `vignetteBrightness` suit la lumière locale
                    // (0.1/tick), et la vignette n'existe qu'en Fancy.
                    let fancy = crate::world::mesher::fancy_graphics();
                    let target = if fancy { under_light } else { 0.0 };
                    let k = (0.1 * (frame_dt * 20.0)).clamp(0.0, 1.0);
                    self.vignette_brightness +=
                        (target - self.vignette_brightness) * k;
                    // `getViewBlockingState` : bloc `isViewBlocking` autour de la
                    // tête (échantillons aux positions de tick, comme Vanilla).
                    let head_block = if seek_head_block {
                        super::gameplay::view_blocking_state(
                            &world,
                            p.position.x,
                            p.eye_position().y,
                            p.position.z,
                            physics::PLAYER_WIDTH,
                        )
                    } else {
                        None
                    };
                    renderer.set_environment(crate::render::EnvironmentOverlay {
                        underwater: b == crate::world::chunk::BLOCK_WATER,
                        lava: crate::world::block::fire::is_lava(b),
                        powder_snow: b == crate::world::gen::blocks::BLOCK_POWDER_SNOW,
                        // `Gui.render` : overlay poudreuse si `getTicksFrozen > 0`.
                        ticks_frozen: self.player_health.breath.ticks_frozen(),
                        // `Mth.lerp(partialTick, oSpinning, spinning)` puis
                        // `!hasEffect(CONFUSION)` (`Gui.render`).
                        portal_intensity: if self
                            .worlds
                            .effects
                            .get("minecraft:nausea")
                            .is_some()
                        {
                            0.0
                        } else {
                            let partial = (self.tick_accumulator / physics::TICK_SECONDS)
                                .clamp(0.0, 1.0);
                            p.render_spinning_intensity(partial)
                        },
                        head_block,
                        on_fire,
                        effect_fov,
                        scoping,
                        pumpkin_blur,
                        frame_dt,
                        vignette: self.vignette_brightness,
                        underwater_scroll: [-p.camera.yaw / 64.0, p.camera.pitch / 64.0],
                        underwater_light: under_light,
                    });
                }
            }

            // Bruits de pas (déclenchés par `Entity.move` en distance :
            // `moveDist > nextStep`, file `PlayerPhysics::pending_step`).
            self.update_footsteps();

            // Génération de terrain hors du thread principal : workers dédiés,
            // le thread principal n'insère que les chunks terminés (budgets de
            // `update_world`). Activé uniquement ici (jamais dans `World::new`)
            // pour que tests et appels directs gardent le chemin synchrone.
            if let Ok(mut world) = self.world.lock() {
                world.set_async_generation(true);
            }

            // Mise à jour monde (chargement/déchargement chunks)
            self.update_world();

            // Demander le maillage des sections (sections vides incluses : elles
            // sont marquées maillées sans allocation).
            if let Some(mesher) = &self.mesher {
                if let Ok(mut world) = self.world.lock() {
                    // Budget **par frame** : les sections sont maillées par
                    // l'AsyncMesher, puis uploadées sous budget par frame.
                    // Backpressure : sans plafond, un rendu à 400 FPS demandait
                    // 128 sections/frame (≈ 50 000/s) alors que le maillage en
                    // produit ~1 000/s : la file atteignait 35 000 sections et
                    // le coordinateur constituait des lots géants qui
                    // bloquaient le verrou du monde (frames de 100–200 ms).
                    // Second étage : l'upload GPU est budgété ; produire plus
                    // vite accumulerait des meshes CPU en attente et ferait
                    // exploser le coût de `sync_chunk_meshes`.
                    //
                    // Priorité (Vanilla `LevelRenderer.compileChunks` trie par
                    // distance) : sections **sales** d'abord (édition,
                    // décoration, lumière), puis sections jamais maillées, les
                    // plus proches du joueur d'abord. Le reliquat reste en
                    // file, jamais perdu.
                    let upload_backlog = self
                        .renderer
                        .as_ref()
                        .map(|r| r.pending_uploads())
                        .unwrap_or(0);
                    // Backpressure serrée (cible 144 Hz) : 48 sections en vol et
                    // 48 en attente d'upload suffisent (aligné sur le budget
                    // d'upload de 24 sections/frame). À 512/256, un
                    // téléport/déplacement rapide empilait des milliers de
                    // sections et faisait tomber le jeu à 10–30 FPS.
                    if mesher.in_flight() < 48 && upload_backlog < 48 {
                        let center = world.streaming_center().unwrap_or((0, 0));
                        let mut budget = crate::world::streaming::MESH_REQUESTS_PER_FRAME;
                        for section in world.take_dirty_sections_prioritized(center, budget) {
                            mesher.request_mesh(section);
                            budget = budget.saturating_sub(1);
                        }
                        if budget > 0 {
                            for section in world.sections_without_mesh_limited(budget) {
                                mesher.request_mesh(section);
                            }
                        }
                    }
                }
            }

            // Raycasting pour le bloc visé
            self.update_targeted_block();

            // Minage à maintien (durée selon la dureté). Le clic d'attaque
            // (front montant) vient des actions calculées avant la copie de
            // `prev_input_state`, comme `Minecraft.startAttack`.
            let attack_just = actions.contains(&Action::BreakBlock);
            self.update_mining_input(frame_dt, attack_just);

            // Traiter les actions (poser bloc)
            self.process_actions(&actions);
            // Commandes `run_command` des panneaux cliqués (exécutées hors du
            // verrou du monde, une fois `process_actions` terminé).
            self.run_pending_sign_commands();

            // Traiter les meshes asynchrones terminés : `collect_finished` les
            // stocke dans le monde avec une nouvelle révision de mesh.
            if let Some(mesher) = &self.mesher {
                if let Ok(mut world) = self.world.lock() {
                    mesher.collect_finished_limited(&mut world, 128);
                }
            }

            // Synchronisation INCRÉMENTALE des buffers GPU (remplace l'ancien
            // rebuild global à chaque vague de maillage) : seuls les chunks dont
            // la révision de mesh a changé sont (re)uploadés, et les chunks
            // déchargés libèrent leurs buffers. Les meshes **CPU** des chunks
            // uploadés sont libérés au passage (le GPU en garde une copie — iGPU
            // → même RAM : ~380 Ko/chunk économisés). Un chunk dont le mesh CPU
            // manquerait (libéré, puis re-upload demandé) est signalé par
            // `needs_mesh` : il est re-maillé au lieu de rester invisible.
            // Appelée à chaque frame en jeu : `update_world` ci-dessus peut
            // décharger des chunks n'importe quand et le parcours est O(chunks
            // chargés) sans le moindre travail GPU quand rien n'a bougé.
            if env_no_sync_mesh() {
                if let (Some(renderer), Ok(mut world)) = (&mut self.renderer, self.world.lock()) {
                    let sync = renderer.sync_chunk_meshes(&mut world);
                    renderer.sync_lod_meshes(&world);
                    if !sync.needs_mesh.is_empty() {
                        if let Some(mesher) = &self.mesher {
                            for key in sync.needs_mesh {
                                // `dirty` est requis : le coordinateur de
                                // l'AsyncMesher ignore les chunks propres.
                                if world.prepare_section_remesh(key) {
                                    mesher.request_mesh(key);
                                }
                            }
                        }
                    }
                }
            }

            // Mise à jour matrice MVP (caméra = yeux du joueur) — visuel, frame_dt
            self.update_camera(frame_dt);
        }

        // Appliquer les options des menus au moteur
        self.apply_options();

        // Publier les valeurs des écrans de mondes dont le dessin est appelé par
        // `gui.rs` avec des paramètres figés (fichier hors périmètre) : scroll
        // de la liste SelectWorld et type de monde de CreateWorld.
        crate::ui::screens::select_world::set_world_scroll(self.worlds.scroll);
        crate::ui::screens::create_world::set_world_type_index(self.worlds.create_world_type);

        // Propriétés d'items client (`ItemProperties` : horloge, boussoles) :
        // contexte monde/joueur publié avant le dessin GUI et des entités.
        self.publish_item_property_context();

        // Construire l'interface 2D (menus / HUD)
        self.pie_profiler.push("gui");
        self.build_gui();
        self.pie_profiler.pop();

        // Aperçu du joueur de l'inventaire (Vanilla `InventoryScreen.renderBg`) :
        // cadre (left+51, top+75, 30) et équipement réel de l'inventaire. Aucun
        // nouveau texte/bouton ; le renderer projette le modèle 3D dans le GUI.
        // `take_player_preview_split` est la frontière fond/avant enregistrée par
        // `draw_container` : l'aperçu s'insère entre les deux couches GUI.
        let preview_split = crate::ui::container::take_player_preview_split();
        if let Some(renderer) = &mut self.renderer {
            let (sw, sh) = renderer.screen_size();
            let scale = menu::gui_scale(sw, sh);
            let preview = if matches!(
                self.game_state,
                GameState::Inventory | GameState::Crafting | GameState::Furnace
            ) {
                self.container.as_ref().and_then(|c| {
                    crate::ui::container::player_preview_rect(c, sw as f32, sh as f32, scale)
                })
            } else {
                None
            };
            renderer.set_player_preview_mouse((
                self.input_state.mouse_position.0 as f32,
                self.input_state.mouse_position.1 as f32,
            ));
            if preview.is_some() {
                renderer.set_player_preview(
                    preview,
                    player_preview_equipment(&self.inventory),
                    preview_split,
                );
            } else {
                renderer.set_player_preview(None, Default::default(), None);
            }
            renderer.set_player_preview_shoulders(
                self.worlds.shoulder_left.as_ref().map(|p| p.variant),
                self.worlds.shoulder_right.as_ref().map(|p| p.variant),
            );
        }

        // XP + effets de statut par-dessus le HUD, **uniquement en jeu** : Vanilla
        // masque le HUD complet (hotbar, cœurs, faim, XP, effets) derrière un
        // écran de conteneur. L'XP importée est affichée telle quelle.
        if self.game_state == GameState::Playing {
            let xp = self.worlds.experience;
            // Barres personnalisées (`/bossbar`) : diffusées au joueur local
            // s'il est dans `players` et que la barre est visible.
            let custom_bars = self
                .world
                .lock()
                .map(|world| {
                    if world.custom_bossbars.is_empty() {
                        Vec::new()
                    } else {
                        world
                            .custom_bossbars
                            .states_for_player(&self.player_name)
                    }
                })
                .unwrap_or_default();
            let player_pos = self.player.as_ref().map(|p| {
                cgmath::Vector3::new(p.position.x, p.position.y, p.position.z)
            });
            let boss_bars = collect_hud_boss_bars(
                player_pos,
                &self.worlds.bosses,
                self.worlds.end_fight.as_ref(),
                &self.worlds.raids,
                &custom_bars,
            );
            if let Some(renderer) = &mut self.renderer {
                let (sw, sh) = renderer.screen_size();
                let scale = menu::gui_scale(sw, sh);
                if !self.game_mode.is_creative_like()
                    && self.game_mode != gamerules::GameMode::Spectator
                {
                    crate::ui::hud::draw_xp_bar(&mut renderer.gui, scale, &xp);
                }
                // Effets empruntés directement (aucun clone de la liste à
                // chaque frame).
                crate::ui::hud::draw_active_effects(
                    &mut renderer.gui,
                    scale,
                    &self.worlds.effects,
                );
                crate::ui::hud::draw_boss_bars(&mut renderer.gui, scale, &boss_bars);
            }
        }

        // Écran de mort (`/kill`) : dessiné par-dessus le HUD via `death.rs`.
        // Les clics souris ne sont pas câblés (app/events.rs hors périmètre) :
        // Entrée/R = respawn, Échap = Title Screen (cf. app/keyboard.rs).
        if self.dead {
            if let Some(renderer) = &mut self.renderer {
                let (sw, sh) = renderer.screen_size();
                let scale = menu::gui_scale(sw, sh);
                let layout = death::death_layout(sw as f32 / scale, sh as f32 / scale, scale);
                let mouse = (
                    self.input_state.mouse_position.0 as f32,
                    self.input_state.mouse_position.1 as f32,
                );
                death::draw_death(
                    &mut renderer.gui,
                    scale,
                    &layout,
                    false,
                    // `DeathScreen` lit `player.getScore()` : dans le moteur,
                    // le score suit l'XP totale gagnée (`worlds.experience`).
                    self.worlds.experience.total.max(0),
                    self.death_cause.as_deref(),
                    self.death_ticks >= death::BUTTON_DELAY,
                    mouse,
                );
            }
        }

        // Écrans de mondes modaux, dessinés par-dessus (même mécanisme que le
        // DeathScreen) : GenericDirtMessageScreen pendant le chargement, puis
        // EditWorldScreen. `gui.rs` (hors périmètre) ne les connaît pas.
        if let Some(title) = self.worlds.loading.as_ref().map(|l| l.title.clone()) {
            if let Some(renderer) = &mut self.renderer {
                let (sw, sh) = renderer.screen_size();
                let scale = menu::gui_scale(sw, sh);
                menu::draw_generic_dirt_message(&mut renderer.gui, scale, &title);
            }
        } else if self.worlds.edit_world.is_some() {
            let status = self
                .worlds
                .edit_world
                .as_ref()
                .and_then(|s| s.visible_status())
                .map(|s| s.to_string());
            let name = self.world_search.clone();
            let save_active = !name.trim().is_empty();
            if let Some(renderer) = &mut self.renderer {
                let (sw, sh) = renderer.screen_size();
                let scale = menu::gui_scale(sw, sh);
                let (gw, gh) = (sw as f32 / scale, sh as f32 / scale);
                let l = crate::ui::screens::edit_world::edit_world_layout(gw, gh, scale);
                let mouse = (
                    self.input_state.mouse_position.0 as f32,
                    self.input_state.mouse_position.1 as f32,
                );
                let reset_icon_active = self
                    .worlds
                    .edit_world
                    .as_ref()
                    .is_some_and(|s| s.reset_icon_active);
                crate::ui::screens::edit_world::draw_edit_world(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &name,
                    save_active,
                    status.as_deref(),
                    reset_icon_active,
                    mouse,
                );
            }
        }

        // Écrans de personnalisation CreateWorld modaux (superflat / presets /
        // biome unique), dessinés par-dessus CreateWorld comme EditWorld.
        if self.game_state == GameState::CreateWorld && self.worlds.loading.is_none() {
            if let Some(renderer) = &mut self.renderer {
                let (sw, sh) = renderer.screen_size();
                let scale = menu::gui_scale(sw, sh);
                let (gw, gh) = (sw as f32 / scale, sh as f32 / scale);
                let mouse = (
                    self.input_state.mouse_position.0 as f32,
                    self.input_state.mouse_position.1 as f32,
                );
                if let Some(state) = self.worlds.create_flat_presets.as_ref() {
                    let l =
                        crate::ui::screens::flat_world::flat_preset_layout(gw, gh, scale);
                    crate::ui::screens::flat_world::draw_flat_presets(
                        &mut renderer.gui,
                        scale,
                        gw,
                        &l,
                        state,
                        mouse,
                    );
                } else if let Some(state) = self.worlds.create_flat_editor.as_ref() {
                    let l =
                        crate::ui::screens::flat_world::flat_world_layout(gw, gh, scale);
                    crate::ui::screens::flat_world::draw_flat_world(
                        &mut renderer.gui,
                        scale,
                        gw,
                        gh,
                        &l,
                        state,
                        mouse,
                    );
                } else if let Some(state) = self.worlds.create_biome_editor.as_ref() {
                    let l = crate::ui::screens::single_biome::single_biome_layout(
                        gw, gh, scale,
                    );
                    crate::ui::screens::single_biome::draw_single_biome(
                        &mut renderer.gui,
                        scale,
                        gw,
                        &l,
                        state,
                        mouse,
                    );
                }
            }
        }

        // Rendu : fraction de tick commune à la caméra, aux entités et à la
        // main (`GameRenderer.renderLevel` / `renderItemInHand`).
        let partial = (self.tick_accumulator / physics::TICK_SECONDS).clamp(0.0, 1.0);
        let camera_pos = self
            .sleeping_camera()
            .map(|(p, _)| p)
            .or_else(|| {
                self.player
                    .as_ref()
                    .map(|p| p.render_eye_position(partial))
            })
            .unwrap_or(Point3::new(0.0, 0.0, 0.0));
        let (camera_view_yaw, camera_view_pitch) = if let Some((_, yaw)) = self.sleeping_camera() {
            (yaw - 90.0, 0.0)
        } else {
            self.player
                .as_ref()
                .map(|p| (p.camera.yaw - 90.0, p.camera.pitch))
                .unwrap_or((0.0, 0.0))
        };
        // Ombres portées des entités de la frame (`EntityRenderDispatcher`
        // `renderShadow`) : casters collectés puis résolus dans le monde.
        // Tous les gros tampons de préparation sont pris au scratch TLS et
        // restitués en fin de frame (aucune allocation récurrente).
        let mut frame_render_scratch = take_frame_render_scratch();
        let mut shadow_casters = std::mem::take(&mut frame_render_scratch.shadow_casters);
        let mut visible_mobs = std::mem::take(&mut frame_render_scratch.visible_mobs);
        let mut render_instances = std::mem::take(&mut frame_render_scratch.render_instances);
        let mut entity_data = std::mem::take(&mut frame_render_scratch.entity_data);
        let mut entity_visuals = std::mem::take(&mut frame_render_scratch.entity_visuals);
        let mut carried_blocks = std::mem::take(&mut frame_render_scratch.carried_blocks);
        let mut mooshrooms = std::mem::take(&mut frame_render_scratch.mooshrooms);
        shadow_casters.clear();
        visible_mobs.clear();
        render_instances.clear();
        entity_data.clear();
        entity_visuals.clear();
        carried_blocks.clear();
        mooshrooms.clear();
        // L'état du conteneur ouvert vit dans la fenêtre, pas dans le
        // registre : le replier avant le snapshot, sinon le bloc disparaît
        // dès l'ouverture (coffre, fourneau, tonneau, hopper, panneau).
        // Appelé hors de l'emprunt `&mut self.renderer` (méthode `&mut self`).
        if self.renderer.is_some() {
            self.flush_open_block_entity();
        }
        self.pie_profiler.push("render");
        // Tampons de lecture de lumière réutilisés pendant toute la frame.
        let mut frame_positions = std::mem::take(&mut self.frame_scratch_positions);
        let mut frame_lights = std::mem::take(&mut self.frame_scratch_lights);
        let mut frame_block_rows = std::mem::take(&mut self.frame_scratch_block_rows);
        // `showOnlyReducedInfo()` masque hitboxes et bordures de chunks
        // (`EntityRenderDispatcher.render` / `DebugRenderer.render`), les
        // bascules F3+B / F3+G restant mémorisées indépendamment.
        let reduced_info = self.show_only_reduced_info();
        let show_world_layers = game_shows_world_layers(self.game_state);
        if let Some(renderer) = &mut self.renderer {
            renderer.set_partial_tick(partial);
            renderer.update_uniforms(&self.mvp_matrix, [camera_pos.x, camera_pos.y, camera_pos.z]);
            renderer.set_camera_view(camera_view_yaw, camera_view_pitch);

            // Contour uniquement en jeu
            renderer.set_targeted_block(if self.game_state == GameState::Playing
                && !self.sleep.sleeping
            {
                self.targeted_block
            } else {
                None
            });

            // Overlay de minage (destroy_stage_0..9) : cible + progression.
            // L'ID du bloc vient du monde (verrou bref) ; repli sur le
            // side-channel du raycast si le verrou est empoisonné (l'overlay
            // n'est jamais dessiné sans cible ni sans progression).
            let destroy_target = if self.game_state == GameState::Playing {
                self.mining_target.map(|(x, y, z)| {
                    let id = self
                        .world
                        .lock()
                        .map(|world| world.get_block_world(x, y, z))
                        .unwrap_or_else(|_| {
                            crate::world::raycast::last_hit_block_id((x, y, z))
                                .unwrap_or(crate::world::chunk::BLOCK_AIR)
                        });
                    (x, y, z, id)
                })
            } else {
                None
            };
            renderer.set_destroy_overlay(destroy_target, self.mining_progress);

            // Modèle de joueur visible en vue 3ème personne (skin + animation
            // Vanilla) : position interpolée (`render_position`, fraction de
            // tick), phase de marche `walkAnimation.position/speed(partialTick)`
            // (`LivingEntityRenderer`), tête alignée sur le regard interpolé
            // (`getViewYRot/X`).
            // `LivingEntity.hurtTime` (10 ticks, remis par `sync_hurt`) :
            // teinte rouge du modèle (`LivingEntityRenderer.getOverlayProgress`).
            let hurt_time = self.player.as_ref().map_or(0.0, |p| p.render_hurt(partial));
            let holding_item = self.inventory.held_block_id() != 0
                || self.inventory.held_item_icon().is_some();
            let (pvis, player_pose) = match &self.player {
                // `PlayerRenderer.render` : le joueur spectateur n'est jamais
                // dessiné (corps ET bras première personne).
                Some(p)
                    if self.game_state == GameState::Playing
                        && self.game_mode != gamerules::GameMode::Spectator =>
                {
                    let body_yaw = p.render_body_yaw(partial);
                    let eye = p.render_eye_position(partial);
                    if self.camera_mode != 0 {
                        let pos = p.render_position(partial);
                        (
                            true,
                            crate::render::models::PlayerRenderData {
                                position: [pos.x, pos.y, pos.z],
                                // Convention Vanilla du modèle : yaw 0 = +Z (le
                                // lacet caméra Rust vaut 0 = +X). Le corps suit
                                // la caméra avec un léger retard, la tête mène
                                // le virage (`head_yaw` relatif, écrêté).
                                yaw: body_yaw - 90.0,
                                head_yaw: crate::render::models::wrap_degrees(
                                    p.render_view_yaw(partial) - body_yaw,
                                ),
                                head_pitch: p.render_view_pitch(partial),
                                limb_swing: self.player_walk.position(partial),
                                limb_swing_amount: self.player_walk.speed(partial),
                                sneaking: p.is_crouching(),
                                swim_amount: p.render_swim_amount(partial),
                                visually_swimming: p.is_visually_swimming(),
                                in_water: p.in_water,
                                age_in_ticks: self.player_walk.age_ticks + partial,
                                attack_time: p.render_attack(partial),
                                hurt_time,
                                airborne: p.render_airborne(partial),
                                first_person: false,
                                holding_item,
                                using_shield: self.player_health.is_using_shield(),
                                using_item: self.player_health.use_item.is_some(),
                                riding: p.riding.is_some(),
                                // `getFallFlyingTicks() + partialTick`, drapeau 7
                                // et `getDeltaMovement()` pour la pose de vol.
                                fall_flying: p.fall_flying,
                                fall_fly_ticks: p.fall_fly_ticks as f32 + partial,
                                delta_movement: [p.velocity.x, p.velocity.y, p.velocity.z],
                                auto_spin_attack: super::gameplay::riptide_spin_active(),
                                shoulder_left: self.worlds.shoulder_left.as_ref().map(|s| s.variant),
                                shoulder_right: self.worlds.shoulder_right.as_ref().map(|s| s.variant),
                                arrow_count: self.player_health.arrow_count,
                                stinger_count: self.player_health.stinger_count,
                            },
                        )
                    } else {
                        // 1ʳᵉ personne : bras droit en espace caméra (skin),
                        // position = yeux ; le corps n'est pas émis.
                        (
                            true,
                            crate::render::models::PlayerRenderData {
                                position: [eye.x, eye.y, eye.z],
                                yaw: p.render_view_yaw(partial),
                                head_yaw: 0.0,
                                head_pitch: p.render_view_pitch(partial),
                                limb_swing: self.player_walk.position(partial),
                                limb_swing_amount: self.player_walk.speed(partial),
                                sneaking: p.is_crouching(),
                                swim_amount: p.render_swim_amount(partial),
                                visually_swimming: p.is_visually_swimming(),
                                in_water: p.in_water,
                                age_in_ticks: self.player_walk.age_ticks + partial,
                                attack_time: p.render_attack(partial),
                                hurt_time,
                                airborne: p.render_airborne(partial),
                                first_person: true,
                                holding_item,
                                using_shield: self.player_health.is_using_shield(),
                                using_item: self.player_health.use_item.is_some(),
                                riding: p.riding.is_some(),
                                fall_flying: p.fall_flying,
                                fall_fly_ticks: p.fall_fly_ticks as f32 + partial,
                                delta_movement: [p.velocity.x, p.velocity.y, p.velocity.z],
                                auto_spin_attack: super::gameplay::riptide_spin_active(),
                                shoulder_left: self.worlds.shoulder_left.as_ref().map(|s| s.variant),
                                shoulder_right: self.worlds.shoulder_right.as_ref().map(|s| s.variant),
                                arrow_count: self.player_health.arrow_count,
                                stinger_count: self.player_health.stinger_count,
                            },
                        )
                    }
                }
                _ => (false, crate::render::models::PlayerRenderData::default()),
            };
            // Lightmap du joueur : échantillonnée aux yeux (main + modèle 3ᵉ).
            let player_light = match &self.player {
                Some(p) if self.game_state == GameState::Playing => {
                    let eye = p.render_eye_position(partial);
                    match self.world.lock() {
                        Ok(world) => world.get_light_world(
                            eye.x.floor() as i32,
                            eye.y.floor() as i32,
                            eye.z.floor() as i32,
                        ),
                        Err(_) => crate::world::chunk::light::FULL_SKY,
                    }
                }
                _ => crate::world::chunk::light::FULL_SKY,
            };
            renderer.set_player_pose(pvis, &player_pose, player_light);
            if pvis && !player_pose.first_person {
                // `PlayerRenderer` : `shadowRadius = 0.5`, force 1.0.
                shadow_casters.push(crate::render::shadows::ShadowCaster {
                    position: player_pose.position,
                    radius: 0.5,
                    baby: false,
                    strength: crate::render::shadows::DEFAULT_SHADOW_STRENGTH,
                });
            }
            // Équipement visible sur le modèle 3ᵉ personne : armure réelle +
            // objets tenus main principale/secondaire (`HumanoidArmorLayer`,
            // `ItemInHandLayer`).
            let player_equipment = if self.game_state == GameState::Playing
                && self.camera_mode != 0
            {
                player_preview_equipment(&self.inventory)
            } else {
                crate::render::entity::EntityEquipment::default()
            };
            let equipment_layers = if self.game_state == GameState::Playing
                && self.camera_mode != 0
            {
                crate::render::models::player_extra_layers_smoothed(
                    &player_pose,
                    &player_equipment,
                    player_light,
                    &mut self.player_elytra_rot,
                )
            } else {
                Vec::new()
            };
            renderer.set_player_layers(equipment_layers);
            // Reflet d'enchantement des pièces d'armure du joueur.
            renderer.set_player_glint(&player_pose, &player_equipment);

            // Bloc/item tenu en main (1ère personne) + animations Vanilla
            // (`ItemInHandRenderer` : coup, équipement, manger/boire, arc,
            // arbalète, bouclier, carte, longue-vue).
            let hand_pose = hand_pose_for(
                &self.inventory,
                &self.player_health,
                self.player.as_ref(),
                self.camera_mode,
                partial,
                self.hand_o_main_height,
                self.hand_main_height,
            );
            let hand_hidden = hand_pose.scoping;
            // `MapItem.getMapId` → `MapItemSavedData` : une carte tenue a sa
            // propre pose (`renderMap`, mesh en pixels) et son propre contenu.
            let hand_map = self
                .inventory
                .held_meta()
                .and_then(|meta| meta.map_id)
                .and_then(|id| crate::world::map::map_data(id).map(|data| (id, data)));
            let hand_anim = match &hand_map {
                Some(_) => crate::render::hand::hand_map_array(&hand_pose),
                None => crate::render::hand::hand_pose_array(&hand_pose),
            }
            .unwrap_or(crate::render::MAT4_IDENTITY);
            let hand_visible = self.game_state == GameState::Playing
                && self.game_mode != gamerules::GameMode::Spectator
                && self.camera_mode == 0
                && !self.chat_open
                && !hand_hidden
                // `GameRenderer.renderItemInHand` : pas de main si
                // `cameraEntity.isSleeping()` ni sur une monture
                // (`LocalPlayer.isHandsBusy` / bateau aux rames).
                && !self.sleep.sleeping
                && !self.player.as_ref().is_some_and(|p| p.riding.is_some());
            renderer.set_hand_mvp(self.hand_proj_matrix);
            renderer.set_hand_transform(hand_anim);
            renderer.set_hand(self.inventory.held_block_id(), hand_visible, player_light);
            let hand_foil = self.inventory.held_item_icon().is_some_and(|id| {
                crate::render::entity::glint::is_foil(
                    crate::minecraft_data::item_name_by_id(id as u32),
                    self.inventory.held_meta(),
                )
            });
            if let Some((map_id, data)) = &hand_map {
                let decorations: Vec<crate::world::map::MapDecoration> =
                    data.decorations.values().cloned().collect();
                renderer.set_hand_map(
                    *map_id,
                    &data.colors,
                    &decorations,
                    hand_visible,
                    player_light,
                );
            } else {
                if let Some(item_id) = self.inventory.held_item_icon() {
                    // Overrides d'état (`ItemProperties`) : arbalète en cours
                    // d'armement / chargée (flèche ou fusée), arc tendu.
                    let icon = crate::render::item_atlas::stack_icon_for_state(
                        self.inventory.selected_stack(),
                        self.inventory.held_meta(),
                        hand_pose.using,
                        hand_pose.use_remaining,
                        hand_pose.use_duration,
                        hand_pose.crossbow_charge_duration,
                    )
                    .unwrap_or_else(|| crate::minecraft_data::item_icon(item_id));
                    let is_shield =
                        crate::minecraft_data::item_name_by_id(item_id as u32) == Some("shield");
                    let shield = if is_shield {
                        crate::render::entity::equipment::ShieldDecoration::from_meta(
                            self.inventory.held_meta(),
                        )
                    } else {
                        None
                    };
                    if is_shield {
                        // `UseAnim.BLOCK` → modèle `item/shield_blocking`.
                        let blocking = hand_pose.using
                            && hand_pose.use_anim == crate::render::hand::UseAnim::Block;
                        renderer.set_hand_item_key_shield(
                            item_id,
                            &icon,
                            shield.as_ref(),
                            blocking,
                            hand_visible,
                            player_light,
                            hand_foil,
                        );
                    } else {
                        renderer.set_hand_item_key(
                            item_id,
                            &icon,
                            hand_visible,
                            player_light,
                            hand_foil,
                        );
                    }
                } else {
                    renderer.set_hand_item(0, hand_visible, player_light, hand_foil);
                }
            }

            // Entités d'items au sol (drops) — même fraction de tick que le joueur.
            // Lightmap : lumière du bloc à la position de chaque pile, lue par
            // lots (un verrou par chunk touché).
            if show_world_layers {
                if let Ok(world) = self.world.lock() {
                    frame_positions.clear();
                    frame_positions.extend(self.items.iter().map(|it| {
                        (
                            it.position.x.floor() as i32,
                            (it.position.y + 0.25).floor() as i32,
                            it.position.z.floor() as i32,
                        )
                    }));
                    world.get_light_world_batch_into(&frame_positions, &mut frame_lights);
                } else {
                    frame_lights.clear();
                }
                renderer.set_items_lit(&self.items, partial, &frame_lights);
                // `ItemEntityRenderer` : rayon 0.15, force 0.75.
                for it in &self.items {
                    let p = crate::render::models::lerp_render_position(
                        [it.prev_position.x, it.prev_position.y, it.prev_position.z],
                        [it.position.x, it.position.y, it.position.z],
                        partial,
                    );
                    shadow_casters.push(crate::render::shadows::ShadowCaster {
                        position: p,
                        radius: 0.15,
                        baby: false,
                        strength: 0.75,
                    });
                }
            } else {
                renderer.set_items_lit(&[], partial, &[]);
            }

            if show_world_layers {
                // Mobs vivants (P5a) : pose du tick interpolée
                // (`Entity.getPosition(partialTick)` + `Mth.rotLerp` de
                // `LivingEntityRenderer`) → modèles (`render::entity`).
                // `LivingEntityRenderer.isBodyVisible` : une entité invisible
                // (`Entity.isInvisibleTo(joueur)`) est retirée de la passe modèles
                // sauf si l'équipe du spectateur voit ses invisibles alliés
                // (`Team.seeFriendlyInvisibles`, cf. `Scoreboard::entity_visible_to`).
                // `IllusionerRenderer.isBodyVisible` renvoie toujours `true` : un
                // Illusioner invisible est rendu en **quatre copies** aux offsets
                // de `Illusioner.getIllusionOffsets(partialTick)` (son sort miroir).
                visible_mobs.clear();
                {
                    let world = self.world.lock().ok();
                    visible_mobs.extend(
                        self.mobs
                            .iter()
                            .enumerate()
                            .filter(|(_, mob)| {
                                // Culling précoce identique à celui de
                                // `set_entities_layers` (sphère frustum/brouillard) :
                                // une entité hors champ n'a ni données de pose, ni
                                // visuels, ni échantillonnage de lumière, ni ombre.
                                let cull_pos = crate::render::models::lerp_render_position(
                                    [
                                        mob.prev_position.x,
                                        mob.prev_position.y,
                                        mob.prev_position.z,
                                    ],
                                    [mob.position.x, mob.position.y, mob.position.z],
                                    partial,
                                );
                                if !renderer.sphere_visible(
                                    cull_pos,
                                    crate::render::draw::ENTITY_CULL_RADIUS,
                                ) {
                                    return false;
                                }
                                let invisible =
                                    crate::entity::effect::is_invisible(&mob.effects);
                                if !invisible {
                                    return true;
                                }
                                if mob.kind == crate::entity::registry::MobKind::Illusioner {
                                    return true;
                                }
                                match (world.as_deref(), mob.java_uuid) {
                                    (Some(world), Some(uuid)) => {
                                        let name =
                                            crate::world::java_stats::java_uuid_string(uuid);
                                        world.scoreboard.entity_visible_to(
                                            &name,
                                            &self.player_name,
                                            true,
                                        )
                                    }
                                    // Entité sans UUID/équipe : `isInvisibleTo` vrai.
                                    _ => false,
                                }
                            })
                            .map(|(index, _)| index),
                    );
                }
                // Instances de rendu : `(index du mob, offset monde éventuel)`.
                // Un Illusioner invisible produit 4 copies (offsets nulls avant le
                // premier déplacement, comme Vanilla) ; tout autre mob une seule.
                render_instances.clear();
                render_instances.reserve(visible_mobs.len());
                for &mob_index in &visible_mobs {
                    let mob = &self.mobs[mob_index];
                    if mob.kind == crate::entity::registry::MobKind::Illusioner
                        && crate::entity::effect::is_invisible(&mob.effects)
                    {
                        let offsets = mob
                            .illusioner_illusion_offsets(partial)
                            .unwrap_or([[0.0; 3]; 4]);
                        for offset in offsets {
                            render_instances.push((mob_index, Some(offset)));
                        }
                    } else {
                        render_instances.push((mob_index, None));
                    }
                }
                entity_data.clear();
                entity_data.extend(render_instances.iter().map(|&(mob_index, offset)| {
                    let mut data = self.mobs[mob_index].render_data_at(partial);
                    if let Some(off) = offset {
                        for k in 0..3 {
                            data.position[k] += off[k];
                        }
                    }
                    data
                }));
                for (slot, &(mob_index, _)) in render_instances.iter().enumerate() {
                    let mob = &self.mobs[mob_index];
                    let radius = crate::render::shadows::mob_shadow_radius(mob);
                    if radius > 0.0 {
                        shadow_casters.push(crate::render::shadows::ShadowCaster {
                            position: entity_data[slot].position,
                            radius,
                            baby: mob.baby,
                            strength: crate::render::shadows::DEFAULT_SHADOW_STRENGTH,
                        });
                    }
                }
                // Variantes/animation étendues (villageois, creeper, nage, repas…)
                // sans changer `EntityRenderData` : `EntityVisualData::default()`
                // reproduit exactement l'ancienne géométrie pour les autres mobs.
                entity_visuals.clear();
                entity_visuals.extend(
                    render_instances
                        .iter()
                        .map(|&(index, _)| self.mobs[index].render_visuals_at(partial)),
                );
                // `Entity.isVehicle()` pour le rendu : un mob monté par le joueur
                // local (équidés/chameau/cochon/strider via `PlayerPhysics.riding`)
                // ou portant un cavalier mob (`Ravager`/`ai.ravager_rider`) est un
                // véhicule (rênes du chameau, `vehicle` des animations).
                for (visual, &(mob_index, _)) in
                    entity_visuals.iter_mut().zip(render_instances.iter())
                {
                    let mob = &self.mobs[mob_index];
                    let player_rides = self
                        .player
                        .as_ref()
                        .and_then(|p| p.riding)
                        == Some(crate::world::vehicle::VehicleRef::Horse(mob_index));
                    if player_rides || mob.ai.ravager_rider.is_some() {
                        visual.animation.vehicle = true;
                    }
                }
                // `EnderDragonRenderer` : échantillons d'animation
                // (`getLatencyPos`, `getHeadPartYOffset`, lerp `oFlapTime` →
                // `flapTime`) depuis le runtime `EnderDragon` du boss lié.
                for (visual, &(mob_index, _)) in
                    entity_visuals.iter_mut().zip(render_instances.iter())
                {
                    let mob = &self.mobs[mob_index];
                    if mob.kind != crate::entity::registry::MobKind::EnderDragon {
                        continue;
                    }
                    let Some(boss_id) = mob.boss_id else { continue };
                    let Some(runtime) =
                        self.worlds.bosses.iter().find(|rt| rt.id == boss_id)
                    else {
                        continue;
                    };
                    if let crate::entity::boss::Boss::Dragon(dragon) = &runtime.boss {
                        let a = partial.clamp(0.0, 1.0);
                        let samples = dragon.render_samples(a);
                        visual.dragon = Some(Box::new(
                            crate::render::entity::animation::DragonRenderState {
                                latency: samples.latency,
                                head_y_offsets: samples.head_y_offsets,
                                flap: samples.flap,
                                death_time: dragon.death_ticks(),
                                hurt_overlay: mob.hurt_time > 0,
                                partial_tick: a,
                            },
                        ));
                    }
                }
                // `EnderDragonRenderer.render` : rayons `RenderType.lightning()`
                // pendant `dragonDeathTime > 0`, en espace monde (même
                // transformée que le modèle), publiés au `LightningRenderer`.
                {
                    let mut rays = Vec::new();
                    for slot in 0..render_instances.len() {
                        let Some(state) = entity_visuals[slot].dragon.as_deref() else {
                            continue;
                        };
                        if state.death_time > 0 {
                            rays.extend(
                                crate::render::entity::models::ender_dragon::build_death_lightning(
                                    &entity_data[slot],
                                    Some(state),
                                ),
                            );
                        }
                    }
                    renderer.set_dragon_death_rays(&rays);
                }
                // `GuardianModel.setupAnim` : sans cible d'attaque active,
                // l'œil suit la caméra (`Minecraft.getCameraEntity()` = joueur
                // local). `AxolotlModel.saveAnimationValues` : mémoire
                // `LerpingModel` par entité mise à jour à chaque frame rendue.
                {
                    let camera_eye = self.player.as_ref().map(|p| {
                        let e = p.eye_position();
                        cgmath::Vector3::new(e.x, e.y, e.z)
                    });
                    let mut axolotl_updates = Vec::new();
                    for (slot, &(mob_index, _)) in render_instances.iter().enumerate() {
                        let mob = &self.mobs[mob_index];
                        if mob.guardian.is_some() {
                            mob.update_guardian_eye_for_camera(
                                &mut entity_visuals[slot],
                                camera_eye,
                            );
                        }
                        if mob.kind == crate::entity::registry::MobKind::Axolotl {
                            if let Some(values) =
                                crate::render::entity::models::axolotl_save_rotation_values(
                                    &entity_data[slot],
                                    &entity_visuals[slot].animation,
                                )
                            {
                                axolotl_updates.push((mob_index, values));
                            }
                        }
                    }
                    for (mob_index, values) in axolotl_updates {
                        self.mobs[mob_index].axolotl_render_values = Some(values);
                    }
                }
                // Lightmap : un échantillon par mob visible (corps, pas les pieds),
                // à la position interpolée (`getLightProbePosition(partialTick)`),
                // lu par lots (un verrou par chunk touché).
                if let Ok(world) = self.world.lock() {
                    frame_positions.clear();
                    frame_positions.extend(entity_data.iter().map(|data| {
                        let p = data.position;
                        (
                            p[0].floor() as i32,
                            (p[1] + 1.0).floor() as i32,
                            p[2].floor() as i32,
                        )
                    }));
                    world.get_light_world_batch_into(&frame_positions, &mut frame_lights);
                    for (visual, light) in entity_visuals.iter_mut().zip(frame_lights.iter().copied()) {
                        visual.light = Some(light);
                    }
                    // `Entity.getTeamColor()` : couleur de l'équipe scoreboard du
                    // mob (`getScoreboardName()` = UUID Java ; un mob natif sans
                    // UUID n'appartient à aucune équipe, écart documenté), blanc
                    // `16777215` par défaut comme Vanilla.
                    for (visual, &(mob_index, _)) in
                        entity_visuals.iter_mut().zip(render_instances.iter())
                    {
                        if visual.glowing.is_some() {
                            let color = self.mobs[mob_index]
                                .java_uuid
                                .map(crate::world::java_stats::java_uuid_string)
                                .and_then(|name| {
                                    world
                                        .scoreboard
                                        .player_team(&name)
                                        .map(|team| team.color.as_str())
                                })
                                .map(crate::world::scoreboard::team_color_rgb)
                                .unwrap_or([1.0, 1.0, 1.0]);
                            visual.glowing = Some(color);
                        }
                    }
                }
                // `CarriedBlockLayer` : bloc porté au-dessus de la tête des
                // Endermans visibles (position/lacet interpolés, lumière du corps).
                carried_blocks.clear();
                carried_blocks.extend(
                    render_instances
                        .iter()
                        .enumerate()
                        .filter_map(|(slot, &(mob_index, _))| {
                            let mob = &self.mobs[mob_index];
                            if mob.kind != crate::entity::registry::MobKind::Enderman {
                                return None;
                            }
                            let block_id = mob.carried_block()?;
                            let rd = &entity_data[slot];
                            Some(
                                crate::render::entity::projectile::CarriedBlockRenderData {
                                    position: rd.position,
                                    yaw: rd.yaw,
                                    scale: rd.scale * rd.renderer_scale[0],
                                    block_id,
                                    light: entity_visuals[slot]
                                        .light
                                        .unwrap_or(crate::world::chunk::light::FULL_SKY),
                                },
                            )
                        }),
                );
                // `MushroomCowMushroomLayer` : champignons des vaches champignon
                // adultes visibles (position/lacet/tête interpolés, lumière du
                // corps), texte rouge ou brun selon la variante.
                mooshrooms.clear();
                mooshrooms.extend(
                    render_instances
                        .iter()
                        .enumerate()
                        .filter_map(|(slot, &(mob_index, _))| {
                            let mob = &self.mobs[mob_index];
                            if mob.kind != crate::entity::registry::MobKind::Mooshroom || mob.baby {
                                return None;
                            }
                            let rd = &entity_data[slot];
                            Some(
                                crate::render::entity::projectile::MooshroomMushroomRenderData {
                                    position: rd.position,
                                    yaw: rd.yaw,
                                    scale: rd.scale,
                                    renderer_scale: rd.renderer_scale,
                                    brown: mob.variants.mooshroom.unwrap_or_default()
                                        == crate::entity::mob::MooshroomVariant::Brown,
                                    head_yaw: crate::render::entity::models::clamp_head_yaw(
                                        rd.head_yaw,
                                    ),
                                    head_pitch: rd.head_pitch,
                                    light: entity_visuals[slot]
                                        .light
                                        .unwrap_or(crate::world::chunk::light::FULL_SKY),
                                },
                            )
                        })
                );
                let armor_stand_data = {
                    let world = self.world.lock().ok();
                    build_armor_stand_render_data(
                        &self.worlds.armor_stands,
                        world.as_deref(),
                        partial,
                    )
                };
                renderer.set_armor_stands(&armor_stand_data);
                // `SpawnerRenderer` : entités affichées des générateurs (même
                // passe entités, transformation `render_transform`).
                {
                    let world = self.world.lock().ok();
                    for (data, visual) in
                        build_spawner_display_entities(partial, world.as_deref())
                    {
                        entity_data.push(data);
                        entity_visuals.push(visual);
                    }
                }
                renderer.set_entities_layers(&entity_data, &entity_visuals);
            } else {
                renderer.set_armor_stands(&[]);
                renderer.set_entities_layers(&[], &[]);
                renderer.set_dragon_death_rays(&[]);
            }

            // Aides de débogage F3 : hitboxes (F3+B) et bordures de chunks
            // (F3+G). Géométrie en coordonnées monde ; construite uniquement
            // quand le toggle correspondant est actif.
            let show_hitboxes =
                show_world_layers && !reduced_info && renderer.debug_hitboxes_enabled();
            let show_chunk_borders =
                show_world_layers && !reduced_info && renderer.debug_chunk_borders_enabled();
            if show_hitboxes || show_chunk_borders {
                let mut hitboxes: Vec<crate::render::debug::EntityHitbox> = Vec::new();
                if show_hitboxes {
                    for mob in &self.mobs {
                        let aabb = mob.aabb();
                        hitboxes.push(crate::render::debug::EntityHitbox {
                            min: [aabb.min.x, aabb.min.y, aabb.min.z],
                            max: [aabb.max.x, aabb.max.y, aabb.max.z],
                            eye_height: mob.height() * 0.85,
                            view: crate::render::debug::view_vector(
                                mob.head_yaw,
                                mob.head_pitch,
                            ),
                            living: true,
                            invisible: crate::entity::effect::is_invisible(&mob.effects),
                        });
                    }
                    // Joueur local : seulement en 3ᵉ personne (l'entité caméra
                    // n'est pas rendue en 1ʳᵉ personne, cf. `LevelRenderer`).
                    if self.camera_mode != 0 && self.game_state == GameState::Playing {
                        if let Some(p) = &self.player {
                            let aabb = p.aabb();
                            let v = p.camera.forward_vector();
                            hitboxes.push(crate::render::debug::EntityHitbox {
                                min: [aabb.min.x, aabb.min.y, aabb.min.z],
                                max: [aabb.max.x, aabb.max.y, aabb.max.z],
                                eye_height: p.eye_height(),
                                view: [v.x, v.y, v.z],
                                living: true,
                                invisible: crate::entity::effect::is_invisible(
                                    &self.worlds.effects,
                                ),
                            });
                        }
                    }
                }
                let chunk = if show_chunk_borders {
                    self.player.as_ref().map(|p| {
                        let (min_y, height) = match self.world.lock() {
                            Ok(world) => (world.dimension.min_y(), world.dimension.height()),
                            Err(_) => (-64, 384),
                        };
                        crate::render::debug::ChunkBorderParams {
                            chunk_min_x: (p.position.x.floor() as i32).div_euclid(16) * 16,
                            chunk_min_z: (p.position.z.floor() as i32).div_euclid(16) * 16,
                            min_y,
                            max_y: min_y + height,
                        }
                    })
                } else {
                    None
                };
                renderer.set_debug_geometry(&hitboxes, chunk.as_ref());
            } else {
                renderer.clear_debug_geometry();
            }

            // L'état du conteneur ouvert est replié avant le snapshot (cf.
            // appel hors emprunt du renderer, avant cette boucle).
            // Block entities dynamiques : snapshot lecture seule du registre
            // (coffres, panneaux, feux de camp, générateurs). Le verrou du monde
            // n'est pris que pour lire l'état/orientation des blocs.
            if show_world_layers {
                let block_entities = crate::world::block_entity::snapshot_all_shared();
                let mut block_entity_data = {
                    let world = self.world.lock().ok();
                    let mut data = Vec::new();
                    build_block_entity_render_data_partial_into(
                        block_entities.as_slice(),
                        world.as_deref(),
                        partial,
                        &mut data,
                        &mut frame_positions,
                        &mut frame_block_rows,
                    );
                    // Blocs déplacés par piston : même passe (atlas dynamique),
                    // position interpolée par `partialTick`.
                    if let Some(world) = world.as_deref() {
                        data.extend(build_piston_render_data(world, partial));
                        // Coffre de l'Ender : `EnderChestBlockEntity.getOpenNess`
                        // (couvercle suivi hors registre, cf. `ender_chest.rs`).
                        for pos in crate::world::block_entity::ender_chest::lid_positions() {
                            let (id, state, light) =
                                world.block_state_light_world(pos.0, pos.1, pos.2);
                            if !crate::world::block_entity::ender_chest::is_ender_chest_block(id)
                            {
                                continue;
                            }
                            let lid_open =
                                crate::world::block_entity::ender_chest::lid_open_at(pos, partial);
                            let yaw = facing_yaw_degrees(
                                crate::world::block::property(state, "facing").unwrap_or("north"),
                            );
                            let position = [pos.0 as f32, pos.1 as f32, pos.2 as f32];
                            if let Some(existing) =
                                data.iter_mut().find(|d| d.position == position)
                            {
                                match &mut existing.kind {
                                    crate::render::block_entity::BlockEntityKind::Chest {
                                        lid_open: l,
                                        ..
                                    }
                                    | crate::render::block_entity::BlockEntityKind::DoubleChest {
                                        lid_open: l,
                                        ..
                                    } => *l = lid_open,
                                    _ => {}
                                }
                                continue;
                            }
                            data.push(crate::render::block_entity::BlockEntityRenderData {
                                kind: crate::render::block_entity::BlockEntityKind::Chest {
                                    variant: crate::render::block_entity::ChestVariant::Ender,
                                    lid_open,
                                },
                                position,
                                yaw,
                                light,
                            });
                        }
                    }
                    data
                };
                renderer.set_block_entities(&block_entity_data);
            } else {
                renderer.set_block_entities(&[]);
            }

            // Cadres d'objet et tableaux (état monde `WorldsUi`) : même passe
            // que les block entities, lumière échantillonnée à leur position.
            if show_world_layers {
                let mut decoration_data = {
                    let world = self.world.lock().ok();
                    build_decoration_render_data(&self.worlds.decorations, world.as_deref())
                };
                // Cristaux de l'End (`EndCrystalRenderer` + faisceau) : état du
                // combat (`WorldsUi::end_fight`), rendu via la passe décorative.
                if let Some(fight) = &self.worlds.end_fight {
                    if let Ok(world) = self.world.lock() {
                        for crystal in fight.crystals.iter().filter(|c| c.alive) {
                            let light = world.get_light_world(
                                crystal.position.x.floor() as i32,
                                (crystal.position.y + 1.0).floor() as i32,
                                crystal.position.z.floor() as i32,
                            );
                            decoration_data.push(
                                crate::render::entity::decoration::DecorationRenderData::EndCrystal(
                                    crate::render::entity::decoration::EndCrystalRenderData {
                                        position: [
                                            crystal.position.x,
                                            crystal.position.y,
                                            crystal.position.z,
                                        ],
                                        beam_target: crystal.beam_target.map(|b| {
                                            [b[0] as f32 + 0.5, b[1] as f32 + 0.5, b[2] as f32 + 0.5]
                                        }),
                                        show_bottom: crystal.show_bottom,
                                        time: crystal.time,
                                        light,
                                    },
                                ),
                            );
                        }
                        // `EnderDragonRenderer` : faisceau du dragon vers son
                        // `nearestCrystal` (distinct du `BeamTarget` du cristal).
                        for runtime in &self.worlds.bosses {
                            let crate::entity::boss::Boss::Dragon(_) = &runtime.boss else {
                                continue;
                            };
                            let dragon_pos = runtime.boss.position();
                            let Some(index) = fight.nearest_crystal(dragon_pos) else {
                                continue;
                            };
                            let crystal = &fight.crystals[index];
                            let light = world.get_light_world(
                                dragon_pos.x.floor() as i32,
                                (dragon_pos.y + 2.0).floor() as i32,
                                dragon_pos.z.floor() as i32,
                            );
                            decoration_data.push(
                                crate::render::entity::decoration::DecorationRenderData::EndCrystalBeam(
                                    crate::render::entity::decoration::EndCrystalBeamRenderData {
                                        start: [dragon_pos.x, dragon_pos.y + 2.0, dragon_pos.z],
                                        end: [
                                            crystal.position.x,
                                            crystal.position.y
                                                + crate::render::entity::decoration::end_crystal_y(
                                                    crystal.time as f32,
                                                ),
                                            crystal.position.z,
                                        ],
                                        time: crystal.time as f32,
                                        light,
                                    },
                                ),
                            );
                        }
                    }
                }
                renderer.set_decorations(&decoration_data);
            } else {
                renderer.set_decorations(&[]);
            }

            // Entités non-vivantes : projectiles (flèches/spectrales, œufs,
            // boules de neige, perles, potions…), TNT amorcé et blocs tombants.
            // `Projectile::render_data()` porte la pose Vanilla (position,
            // yaw/pitch, secousse d'impact) ; la position et les rotations du
            // tick sont interpolées comme `LevelRenderer.renderEntity`
            // (`Mth.lerp(partial, xOld, getX())`, `yRotO`/`xRotO`).
            let mut projectile_data: Vec<crate::entity::mob::projectile::ProjectileRenderData> =
                crate::entity::mob::projectile::with_projectiles(|list| {
                    list.iter()
                        .map(|p| {
                            let mut data = p.render_data();
                            // Avant le premier tick, `prev_*` n'est pas encore
                            // posé : la pose de spawn est exacte.
                            if p.age > 0 {
                                data.position = crate::render::models::lerp_render_position(
                                    [
                                        p.prev_position.x,
                                        p.prev_position.y,
                                        p.prev_position.z,
                                    ],
                                    [p.position.x, p.position.y, p.position.z],
                                    partial,
                                );
                                data.yaw = crate::render::models::lerp_render_yaw(
                                    p.prev_yaw,
                                    p.yaw,
                                    partial,
                                );
                                data.pitch = p.prev_pitch
                                    + (p.pitch - p.prev_pitch) * partial.clamp(0.0, 1.0);
                            }
                            data
                        })
                        .collect()
                });
            // Projectiles de boss (dragon, wither) : runtime `app::mobs`, pas le
            // registre `entity::projectile`. `DragonFireballRenderer` et
            // `WitherSkullRenderer` consomment la même pose (position + yaw/pitch).
            for bp in &self.worlds.boss_projectiles {
                use crate::entity::boss::BossProjectile;
                use crate::entity::mob::projectile::ProjectileKind;
                let kind = match bp.kind {
                    BossProjectile::DragonFireball => ProjectileKind::DragonFireball,
                    BossProjectile::WitherSkull => ProjectileKind::WitherSkull,
                    BossProjectile::BlueWitherSkull => ProjectileKind::WitherSkullDangerous,
                };
                let horiz = (bp.direction.x * bp.direction.x
                    + bp.direction.z * bp.direction.z)
                    .sqrt();
                let pos = crate::render::models::lerp_render_position(
                    [bp.prev_position.x, bp.prev_position.y, bp.prev_position.z],
                    [bp.position.x, bp.position.y, bp.position.z],
                    partial,
                );
                projectile_data.push(
                    crate::entity::mob::projectile::ProjectileRenderData {
                        kind,
                        position: pos,
                        yaw: bp.direction.x.atan2(bp.direction.z).to_degrees(),
                        pitch: bp.direction.y.atan2(horiz).to_degrees(),
                        shake_time: 0.0,
                        crit: false,
                        fang_started: false,
                        fang_life: 0,
                        age: 0.0,
                    },
                );
            }
            // Faisceaux des gardiens (`GuardianRenderer` - un `Guardian` avec
            // cible d'attaque active porte le faisceau pendant
            // `clientSideAttackTime` ticks, `getAttackDuration()` 80/60).
            let guardian_beams = build_guardian_beam_data(
                &self.mobs,
                self.player.as_ref(),
                partial,
            );
            // Fil de pêche (`FishingHookRenderer`) : flotteur + ligne si la
            // canne est lancée. Les positions joueur sont interpolées ici.
            let fishing_cast = self.worlds.fishing.cast;
            let bobber_pos = self.worlds.fishing.bobber_pos;
            let camera_mode = self.camera_mode;
            let (screen_w, screen_h) = renderer.screen_size();
            let fishing_aspect = screen_w as f32 / screen_h.max(1) as f32;
            // `getFov` sans effets de sprint/visée : le FOV de base de la
            // caméra (les effets ne déplacent pas le fil de façon perceptible).
            let fishing_fov = self
                .player
                .as_ref()
                .map(|p| p.camera.settings.fov_base as f32)
                .unwrap_or(70.0);
            let fishing_data = if fishing_cast {
                self.player.as_ref().map(|p| {
                    let feet = p.render_position(partial);
                    crate::render::entity::projectile::FishingRenderData {
                        bobber: [bobber_pos.x, bobber_pos.y, bobber_pos.z],
                        player_feet: [feet.x, feet.y, feet.z],
                        eye_height: p.eye_height(),
                        // `EntityRenderData` utilise `body_yaw − 90` : même
                        // conversion vers la convention Vanilla (0 = +Z).
                        body_yaw: p.render_body_yaw(partial) - 90.0,
                        attack: p.render_attack(partial),
                        sneaking: p.is_crouching(),
                        first_person: camera_mode == 0,
                        fov: fishing_fov,
                        aspect: fishing_aspect,
                    }
                })
            } else {
                None
            };
            // TNT amorcé (`TntRenderer`) : registre lecture seule (`World::tick`).
            // Position interpolée par `partialTick` (`xOld/yOld/zOld` →
            // position, `LevelRenderer.renderEntity`).
            let primed_tnt: Vec<crate::world::block_entity::tnt::PrimedTnt> =
                crate::world::block_entity::tnt::with_primed(|list| {
                    list.iter()
                        .cloned()
                        .map(|mut tnt| {
                            tnt.position = tnt.render_position(partial);
                            tnt
                        })
                        .collect()
                });
            // Blocs tombants (`FallingBlockRenderer`) : registre tické par
            // `app::gameplay::update_falling_blocks`.
            let falling_blocks: Vec<crate::entity::falling_block::FallingBlock> =
                crate::entity::falling_block::with_falling_blocks(|list| {
                    list.iter()
                        .cloned()
                        .map(|mut falling| {
                            let p = crate::render::models::lerp_render_position(
                                [
                                    falling.prev_position.x,
                                    falling.prev_position.y,
                                    falling.prev_position.z,
                                ],
                                [
                                    falling.position.x,
                                    falling.position.y,
                                    falling.position.z,
                                ],
                                partial,
                            );
                            falling.position = cgmath::Vector3::new(p[0], p[1], p[2]);
                            falling
                        })
                        .collect()
                });
            // Orbes d'expérience (`ExperienceOrbRenderer`) : registre tické par
            // `app::gameplay::update_experience_orbs`.
            let xp_orbs: Vec<crate::entity::xp_orb::XpOrb> =
                crate::entity::xp_orb::with_xp_orbs(|list| {
                    list.iter()
                        .cloned()
                        .map(|mut orb| {
                            let p = crate::render::models::lerp_render_position(
                                [
                                    orb.prev_position.x,
                                    orb.prev_position.y,
                                    orb.prev_position.z,
                                ],
                                [orb.position.x, orb.position.y, orb.position.z],
                                partial,
                            );
                            orb.position = cgmath::Vector3::new(p[0], p[1], p[2]);
                            orb
                        })
                        .collect()
                });
            let mut projectile_lights = Vec::with_capacity(projectile_data.len());
            let mut tnt_lights = Vec::with_capacity(primed_tnt.len());
            let mut falling_lights = Vec::with_capacity(falling_blocks.len());
            let mut xp_orb_lights = Vec::with_capacity(xp_orbs.len());
            let mut boat_lights = Vec::with_capacity(self.worlds.boats.len());
            let mut minecart_lights = Vec::with_capacity(self.worlds.minecarts.len());
            // Laisses : corde depuis `leashOffset(partial)` du mob tourné par
            // le `yBodyRot` interpolé vers le point de corde du support
            // (`getRopeHoldPosition`). Positions de mobs et du joueur
            // interpolées par `partialTick`.
            let mut leash_data: Vec<crate::render::entity::leash::LeashRenderData> = Vec::new();
            for mob in &self.mobs {
                let Some(holder) = mob.leash.as_ref() else {
                    continue;
                };
                let (holder_pos, knot) = match holder {
                    crate::entity::leash::LeashHolder::Player { .. } => {
                        let Some(p) = self.player.as_ref() else {
                            continue;
                        };
                        let input = crate::render::entity::leash::PlayerRopeInput {
                            prev_position: [
                                p.prev_position.x,
                                p.prev_position.y,
                                p.prev_position.z,
                            ],
                            position: [p.position.x, p.position.y, p.position.z],
                            prev_yaw: p.prev_yaw,
                            yaw: p.camera.yaw,
                            prev_pitch: p.prev_pitch,
                            pitch: p.camera.pitch,
                            prev_body_yaw: p.prev_body_yaw,
                            body_yaw: p.body_yaw,
                            height: p.player_height(),
                            eye_height: p.eye_height(),
                            crouching: p.is_crouching(),
                            visually_swimming: p.is_visually_swimming(),
                            fall_flying: p.fall_flying,
                            auto_spin_attack: p.auto_spin_attack,
                            velocity: [p.velocity.x, p.velocity.y, p.velocity.z],
                            first_person: camera_mode == 0,
                            partial,
                        };
                        (crate::render::entity::leash::player_rope_hold(&input), false)
                    }
                    crate::entity::leash::LeashHolder::Mob { uid, .. } => {
                        // `AbstractVillager.getRopeHoldPosition` (marchand
                        // errant) : `(0, bbHeight - 1, 0.2)` tourné par le
                        // lacet du corps interpolé.
                        let Some(holder_mob) = self.mobs.iter().find(|m| m.uid == *uid) else {
                            continue;
                        };
                        let lp = holder_mob.prev_position;
                        let cp = holder_mob.position;
                        (
                            crate::render::entity::leash::villager_rope_hold(
                                [lp.x, lp.y, lp.z],
                                [cp.x, cp.y, cp.z],
                                holder_mob.prev_yaw,
                                holder_mob.yaw,
                                holder_mob.height(),
                                partial,
                            ),
                            false,
                        )
                    }
                    crate::entity::leash::LeashHolder::Knot { .. } => {
                        let Some(anchor) = holder.rope_hold(None) else {
                            continue;
                        };
                        ([anchor.x, anchor.y, anchor.z], true)
                    }
                };
                let attached = mob.leash_attached_position_at(partial);
                leash_data.push(crate::render::entity::leash::LeashRenderData {
                    attached: [attached.x, attached.y, attached.z],
                    holder: holder_pos,
                    knot,
                    light_attached: 0xF0,
                    light_holder: 0xF0,
                });
            }
            // Positions à échantillonner (lightmap) regroupées en une seule
            // passe `get_light_world_batch` : un verrou par chunk touché au
            // lieu d'un hachage + verrou par entité/segment.
            frame_positions.clear();
            for p in &projectile_data {
                frame_positions.push((
                    p.position[0].floor() as i32,
                    p.position[1].floor() as i32,
                    p.position[2].floor() as i32,
                ));
            }
            let leash_light_start = frame_positions.len();
            for rope in &leash_data {
                frame_positions.push((
                    rope.attached[0].floor() as i32,
                    rope.attached[1].floor() as i32,
                    rope.attached[2].floor() as i32,
                ));
                frame_positions.push((
                    rope.holder[0].floor() as i32,
                    rope.holder[1].floor() as i32,
                    rope.holder[2].floor() as i32,
                ));
            }
            let tnt_light_start = frame_positions.len();
            for tnt in &primed_tnt {
                frame_positions.push((
                    tnt.position.x.floor() as i32,
                    (tnt.position.y + 0.5).floor() as i32,
                    tnt.position.z.floor() as i32,
                ));
            }
            let falling_light_start = frame_positions.len();
            for falling in &falling_blocks {
                frame_positions.push((
                    falling.position.x.floor() as i32,
                    (falling.position.y + 0.5).floor() as i32,
                    falling.position.z.floor() as i32,
                ));
            }
            let orb_light_start = frame_positions.len();
            for orb in &xp_orbs {
                frame_positions.push((
                    orb.position.x.floor() as i32,
                    (orb.position.y + 0.25).floor() as i32,
                    orb.position.z.floor() as i32,
                ));
            }
            let boat_light_start = frame_positions.len();
            for boat in &self.worlds.boats {
                let p = crate::render::models::lerp_render_position(
                    [
                        boat.prev_position.x,
                        boat.prev_position.y,
                        boat.prev_position.z,
                    ],
                    [boat.position.x, boat.position.y, boat.position.z],
                    partial,
                );
                frame_positions.push((
                    p[0].floor() as i32,
                    (p[1] + 0.5).floor() as i32,
                    p[2].floor() as i32,
                ));
            }
            let cart_light_start = frame_positions.len();
            for cart in &self.worlds.minecarts {
                let p = crate::render::models::lerp_render_position(
                    [
                        cart.prev_position.x,
                        cart.prev_position.y,
                        cart.prev_position.z,
                    ],
                    [cart.position.x, cart.position.y, cart.position.z],
                    partial,
                );
                frame_positions.push((
                    p[0].floor() as i32,
                    (p[1] + 0.5).floor() as i32,
                    p[2].floor() as i32,
                ));
            }
            if let Ok(world) = self.world.lock() {
                world.get_light_world_batch_into(&frame_positions, &mut frame_lights);
                let lights = &frame_lights;
                projectile_lights.extend_from_slice(&lights[..leash_light_start]);
                for (i, rope) in leash_data.iter_mut().enumerate() {
                    rope.light_attached = lights[leash_light_start + i * 2];
                    rope.light_holder = lights[leash_light_start + i * 2 + 1];
                }
                tnt_lights
                    .extend_from_slice(&lights[tnt_light_start..falling_light_start]);
                falling_lights
                    .extend_from_slice(&lights[falling_light_start..orb_light_start]);
                xp_orb_lights
                    .extend_from_slice(&lights[orb_light_start..boat_light_start]);
                boat_lights
                    .extend_from_slice(&lights[boat_light_start..cart_light_start]);
                minecart_lights.extend_from_slice(&lights[cart_light_start..]);
            }
            let camera = self
                .player
                .as_ref()
                .map(|p| {
                    let f = p.camera.forward_vector();
                    crate::render::entity::projectile::CameraBasis::from_forward([f.x, f.y, f.z])
                })
                .unwrap_or_default();
            // Casters d'ombres des entités non-vivantes :
            // `TntRenderer`/`FallingBlockRenderer` 0.5, `ExperienceOrbRenderer`
            // 0.15 (force 0.75), `BoatRenderer` 0.8, `MinecartRenderer` 0.7.
            for tnt in &primed_tnt {
                shadow_casters.push(crate::render::shadows::ShadowCaster {
                    position: [tnt.position.x, tnt.position.y, tnt.position.z],
                    radius: 0.5,
                    baby: false,
                    strength: crate::render::shadows::DEFAULT_SHADOW_STRENGTH,
                });
            }
            for falling in &falling_blocks {
                shadow_casters.push(crate::render::shadows::ShadowCaster {
                    position: [falling.position.x, falling.position.y, falling.position.z],
                    radius: 0.5,
                    baby: false,
                    strength: crate::render::shadows::DEFAULT_SHADOW_STRENGTH,
                });
            }
            for orb in &xp_orbs {
                shadow_casters.push(crate::render::shadows::ShadowCaster {
                    position: [orb.position.x, orb.position.y, orb.position.z],
                    radius: 0.15,
                    baby: false,
                    strength: 0.75,
                });
            }
            for boat in &self.worlds.boats {
                let p = crate::render::models::lerp_render_position(
                    [
                        boat.prev_position.x,
                        boat.prev_position.y,
                        boat.prev_position.z,
                    ],
                    [boat.position.x, boat.position.y, boat.position.z],
                    partial,
                );
                shadow_casters.push(crate::render::shadows::ShadowCaster {
                    position: p,
                    radius: crate::render::entity::vehicle::BOAT_SHADOW_RADIUS,
                    baby: false,
                    strength: crate::render::shadows::DEFAULT_SHADOW_STRENGTH,
                });
            }
            for cart in &self.worlds.minecarts {
                let p = crate::render::models::lerp_render_position(
                    [
                        cart.prev_position.x,
                        cart.prev_position.y,
                        cart.prev_position.z,
                    ],
                    [cart.position.x, cart.position.y, cart.position.z],
                    partial,
                );
                shadow_casters.push(crate::render::shadows::ShadowCaster {
                    position: p,
                    radius: crate::render::entity::vehicle::MINECART_SHADOW_RADIUS,
                    baby: false,
                    strength: crate::render::shadows::DEFAULT_SHADOW_STRENGTH,
                });
            }
            // Géométrie des ombres (option `entityShadows`, atténuation
            // distance/lumière, projection sur les blocs pleins).
            if show_world_layers
                && renderer.entity_shadows_enabled()
                && !shadow_casters.is_empty()
            {
                match self.world.lock() {
                    Ok(world) => {
                        FRAME_SHADOW_SCRATCH.with(|cell| {
                            let mut scratch = cell.borrow_mut();
                            crate::render::shadows::build_shadow_quads_into(
                                &world,
                                [camera_pos.x, camera_pos.y, camera_pos.z],
                                renderer.sky_darken(),
                                &shadow_casters,
                                &mut scratch,
                            );
                            renderer.set_entity_shadows(scratch.quads());
                        });
                    }
                    Err(_) => renderer.set_entity_shadows(&[]),
                }
            } else {
                renderer.set_entity_shadows(&[]);
            }
            if show_world_layers {
                renderer.set_projectiles(
                    &crate::render::entity::projectile::ProjectileFrame {
                        projectiles: &projectile_data,
                        primed_tnt: &primed_tnt,
                        falling_blocks: &falling_blocks,
                        experience_orbs: &xp_orbs,
                        projectile_lights: &projectile_lights,
                        tnt_lights: &tnt_lights,
                        falling_lights: &falling_lights,
                        carried_blocks: &carried_blocks,
                        mooshrooms: &mooshrooms,
                        xp_orb_lights: &xp_orb_lights,
                        boats: &self.worlds.boats,
                        boat_lights: &boat_lights,
                        minecarts: &self.worlds.minecarts,
                        minecart_lights: &minecart_lights,
                        fishing: fishing_data,
                        leashes: &leash_data,
                        guardian_beams: &guardian_beams,
                        partial,
                        camera,
                    },
                );
            } else {
                renderer.set_projectiles(
                    &crate::render::entity::projectile::ProjectileFrame {
                        projectiles: &[],
                        primed_tnt: &[],
                        falling_blocks: &[],
                        experience_orbs: &[],
                        projectile_lights: &[],
                        tnt_lights: &[],
                        falling_lights: &[],
                        carried_blocks: &[],
                        mooshrooms: &[],
                        xp_orb_lights: &[],
                        boats: &[],
                        boat_lights: &[],
                        minecarts: &[],
                        minecart_lights: &[],
                        fishing: None,
                        leashes: &[],
                        guardian_beams: &[],
                        partial,
                        camera,
                    },
                );
            }

            // Fond panorama dans le menu principal
            renderer.set_panorama(matches!(
                self.game_state,
                GameState::MainMenu | GameState::Onboarding
            ));

            // Animation du panorama : temps de frame + rapport d'aspect
            let (screen_w, screen_h) = renderer.screen_size();
            renderer.tick_panorama(frame_dt, screen_w as f32 / screen_h.max(1) as f32);

            // Rendu principal (inclut le contour + l'interface)
            self.pie_profiler.push("world");
            if let Err(e) = renderer.render(&self.mvp_matrix) {
                eprintln!("Erreur rendu: {:?}", e);
            }
            self.pie_profiler.pop();
        }
        self.pie_profiler.pop();

        // FPS counter (écran F3 ouvert, ou mesure MC_PERF=1 pour les benchmarks)
        self.frame_count += 1;
        if self.last_fps_time.elapsed().as_secs_f32() >= 1.0 {
            let perf = env_perf();
            // Console silencieuse par défaut : le FPS périodique n'est écrit
            // que pour les benchmarks (`MC_PERF`) ou en mode verbeux
            // (`--verbose`/`MC_VERBOSE`/`RUST_LOG=debug`). L'overlay F3 à
            // l'écran reste indépendant.
            if perf || crate::verbose::enabled() {
                let fps = self.frame_count as f32 / self.last_fps_time.elapsed().as_secs_f32();
                if let (Some(player), Ok(world)) = (&self.player, self.world.lock()) {
                    let chunk_count = world.loaded_chunk_count();
                    if perf {
                        let rss_kb = std::fs::read_to_string("/proc/self/status")
                            .ok()
                            .and_then(|s| {
                                s.lines()
                                    .find(|l| l.starts_with("VmRSS:"))
                                    .map(|l| l.to_string())
                            })
                            .and_then(|l| {
                                l.split_whitespace()
                                    .nth(1)
                                    .and_then(|v| v.parse::<u64>().ok())
                            })
                            .unwrap_or(0);
                        let drawn = self
                            .renderer
                            .as_ref()
                            .map(|r| r.chunks_drawn())
                            .unwrap_or(0);
                        let uploads = self
                            .renderer
                            .as_ref()
                            .map(|r| r.mesh_upload_count())
                            .unwrap_or(0);
                        // Budget d'upload/culling de la dernière frame (PERF).
                        let (up_frame, up_bytes, pending, culled, order_rebuilds) = self
                            .renderer
                            .as_ref()
                            .map(|r| {
                                (
                                    r.uploads_last_frame(),
                                    r.upload_bytes_last_frame(),
                                    r.pending_uploads(),
                                    r.culled_chunks(),
                                    r.chunk_order_rebuilds(),
                                )
                            })
                            .unwrap_or((0, 0, 0, 0, 0));
                        let (meshed, inflight) = self
                            .mesher
                            .as_ref()
                            .map(|m| (m.meshed_count(), m.in_flight()))
                            .unwrap_or((0, 0));
                        // Culling spatial, batching et timings CPU de la frame.
                        let (ecull, becull, odraws, cull_ms, terrain_ms, entity_ms, up_ms) = self
                            .renderer
                            .as_ref()
                            .map(|r| {
                                let (cull_ms, terrain_ms, entity_ms) = r.frame_encode_ms();
                                (
                                    r.culled_entities(),
                                    r.culled_block_entities(),
                                    r.opaque_draws(),
                                    cull_ms,
                                    terrain_ms,
                                    entity_ms,
                                    r.upload_ms_last_frame(),
                                )
                            })
                            .unwrap_or((0, 0, 0, 0.0, 0.0, 0.0, 0.0));
                        // Occupation de l'arène opaque (Mo utilisés / capacité).
                        let (arena_v, arena_vcap, arena_i, arena_icap) = self
                            .renderer
                            .as_ref()
                            .map(|r| r.opaque_arena_bytes())
                            .unwrap_or((0, 0, 0, 0));
                        // Sommets des meshes **CPU** encore conservés : doit
                        // rester proche de 0 une fois le streaming terminé
                        // (les meshes sont libérés après upload GPU).
                        let cpu_verts = world.cpu_mesh_vertex_count();
                        let released_mb = world.cpu_mesh_bytes_released() / (1024 * 1024);
                        let (idx_saved_kb, idx16, idx32) = self
                            .renderer
                            .as_ref()
                            .map(|r| {
                                (
                                    r.chunk_index_bytes_saved() / 1024,
                                    r.chunk_index_u16_buffers(),
                                    r.chunk_index_u32_buffers(),
                                )
                            })
                            .unwrap_or((0, 0, 0));
                        // Origine des temps : premier échantillon PERF (≈ démarrage de la boucle).
                        static PERF_START: std::sync::OnceLock<Instant> =
                            std::sync::OnceLock::new();
                        static PERF_STREAM_DONE: std::sync::atomic::AtomicBool =
                            std::sync::atomic::AtomicBool::new(false);
                        let t0 = *PERF_START.get_or_init(Instant::now);
                        let t = t0.elapsed().as_secs_f32();
                        let mut ft: Vec<f32> = self.perf_frames.iter().map(|(_, ms)| *ms).collect();
                        let ft50 = if ft.is_empty() {
                            0.0
                        } else {
                            let n = ft.len();
                            *ft.select_nth_unstable_by(n / 2, f32::total_cmp).1
                        };
                        let ft99 = if ft.is_empty() {
                            0.0
                        } else {
                            let n = ft.len();
                            *ft.select_nth_unstable_by((n * 99 / 100).min(n - 1), f32::total_cmp)
                                .1
                        };
                        let atlas_ms = self
                            .renderer
                            .as_ref()
                            .map(|r| r.atlas_tick_ms())
                            .unwrap_or(0.0);
                        let present_mode = self
                            .renderer
                            .as_ref()
                            .map(|r| format!("{:?}", r.present_mode()))
                            .unwrap_or_default();
                        let tick_max_ms = self.perf_tick_max_ms;
                        self.perf_tick_max_ms = 0.0;
                        let (acquire_ms, drawlists_ms, encode_ms, submit_ms, present_ms, gpu_ms) =
                            self.renderer
                                .as_ref()
                                .map(|r| r.perf_phases())
                                .unwrap_or((0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
                        let (tdraws, tsections, rsections) = self
                            .renderer
                            .as_ref()
                            .map(|r| {
                                (
                                    r.transparent_draws(),
                                    r.transparent_sections(),
                                    r.render_sections(),
                                )
                            })
                            .unwrap_or((0, 0, 0));
                        println!(
                            "[PERF] t={:.0}s fps={:.1} chunks={} drawn={} rss={}MB meshed={} inflight={} uploads={} up_frame={} up_kb={} pending={} culled={} order_rebuilds={} mobs={} cpuverts={} released={}MB idx_save={}KB idx16={} idx32={} pos={:.1},{:.1},{:.1} | cull_ms={:.2} terrain_ms={:.2} entity_ms={:.2} up_ms={:.2} odraws={} ecull={} becull={} arena_v={}/{}KB arena_i={}/{}KB ft50={:.2} ft99={:.2} tdraws={} tsections={} sections={} upd_ms={:.2} acq_ms={:.2} dl_ms={:.2} enc_ms={:.2} subm_ms={:.2} pres_ms={:.2} gpu_ms={:.2} tick_max_ms={:.2} atlas_ms={:.2} pmode={}",
                            t, fps, chunk_count, drawn, rss_kb / 1024, meshed, inflight, uploads,
                            up_frame, up_bytes / 1024, pending, culled, order_rebuilds,
                            self.mobs.len(), cpu_verts, released_mb, idx_saved_kb, idx16, idx32,
                            player.position.x, player.position.y, player.position.z,
                            cull_ms, terrain_ms, entity_ms, up_ms, odraws, ecull, becull,
                            arena_v / 1024, arena_vcap / 1024, arena_i / 1024, arena_icap / 1024,
                            ft50, ft99, tdraws, tsections, rsections,
                            self.perf_update_ms, acquire_ms, drawlists_ms, encode_ms,
                            submit_ms, present_ms, gpu_ms, tick_max_ms, atlas_ms, present_mode
                        );
                        if inflight == 0
                            && meshed > 0
                            && !PERF_STREAM_DONE.swap(true, std::sync::atomic::Ordering::Relaxed)
                        {
                            println!("[PERF] stream_done t={:.1}s meshed={}", t, meshed);
                        }
                    } else {
                        println!(
                            "🎮 FPS: {:.1} | Chunks: {} | Mobs: {} | Pos: ({:.1}, {:.1}, {:.1})",
                            fps,
                            chunk_count,
                            self.mobs.len(),
                            player.position.x,
                            player.position.y,
                            player.position.z
                        );
                    }
                }
            }
            self.frame_count = 0;
            self.last_fps_time = Instant::now();
        }

        // `finishProfilers` : instantané des entrées cumulées pour la prochaine
        // frame (Vanilla affiche `fpsPieResults`, celui de la frame précédente).
        if self.pie_profiler_enabled {
            self.pie_profiler.end_tick();
            self.pie_results = Some(self.pie_profiler.results());
        }

        // Demander la prochaine frame. Limite de framerate Vanilla :
        // `Minecraft.getFramerateLimit()` utilise `options.framerateLimit`
        // quand un monde est chargé, sinon 60 (menus/écrans) ; 260 = Unlimited.
        // Sans limite, on redemande tout de suite (`Poll`) ; sinon `events::about_to_wait`
        // programme `WaitUntil(next_redraw_at)`.
        let limit = if self.world_dir.is_some() {
            self.opts.get(options::Opt::MaxFramerate) as i32
        } else {
            60
        };
        match crate::app::events::framerate_interval(limit) {
            Some(interval) => {
                self.next_redraw_at = Some(Instant::now() + interval);
            }
            None => {
                self.next_redraw_at = None;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
        }
        frame_render_scratch.shadow_casters = shadow_casters;
        frame_render_scratch.visible_mobs = visible_mobs;
        frame_render_scratch.render_instances = render_instances;
        frame_render_scratch.entity_data = entity_data;
        frame_render_scratch.entity_visuals = entity_visuals;
        frame_render_scratch.carried_blocks = carried_blocks;
        frame_render_scratch.mooshrooms = mooshrooms;
        restore_frame_render_scratch(frame_render_scratch);
        self.frame_scratch_positions = frame_positions;
        self.frame_scratch_lights = frame_lights;
        self.frame_scratch_block_rows = frame_block_rows;
    }

    /// Retire tous les effets de statut (`ActiveEffects` n'expose pas de
    /// `clear`, on retire par identifiant). Utilisé à la mort
    /// (`LivingEntity.die` : `removeAllEffects`).
    fn clear_active_effects(&mut self) {
        if self.worlds.effects.iter().next().is_none() {
            return;
        }
        self.worlds.effects.clear();
        // `AbsoptionMobEffect.removeAttributeModifiers` : plus d'absorption.
        self.player_health
            .sync_absorption_effect(&self.worlds.effects);
        self.player_health.set_absorption(0.0);
        // Retrait de Health Boost / Résistance (`removeAttributeModifiers`).
        self.sync_player_max_health();
        self.player_health.set_resistance_multiplier(1.0);
        // `LocalPlayer.removeEffectNoUpdate(CONFUSION)` : le warp retombe
        // immédiatement (mort, lait, `/effect clear`).
        if let Some(player) = &mut self.player {
            player.reset_spinning_effect();
        }
    }

    /// Gestion par frame des écrans de mondes (hors `gui.rs`, hors périmètre) :
    ///   · `EditGameRulesScreen` édite une **copie** : sortir autrement que par
    ///     « Done » (Échap, géré par `keyboard.rs`) annule les modifications ;
    ///   · EditWorld est modal : Échap (→ MainMenu) l'annule et revient à
    ///     SelectWorld (`EditWorldScreen.onClose`) ;
    ///   · GenericDirtMessageScreen : `shouldCloseOnEsc() = false` (l'état
    ///     d'origine est réimposé) et le monde prêt est récupéré sans bloquer.
    pub fn update_world_screens(&mut self) {
        if self.game_state != GameState::GameRules {
            if let Some(snapshot) = self.worlds.rules_snapshot.take() {
                self.game_rules = snapshot;
            }
        }
        if self.worlds.edit_world.is_some() && self.game_state != GameState::SelectWorld {
            self.close_edit_world();
            self.game_state = GameState::SelectWorld;
        }
        if self.game_state != GameState::CreateWorld {
            self.close_create_customize_screens();
        }
        if let Some(origin) = self.worlds.loading.as_ref().map(|l| l.origin) {
            if self.game_state != origin {
                self.game_state = origin;
            }
            match self.worlds.loading.as_ref().map(|l| l.rx.try_recv()) {
                Some(Ok(loaded)) => {
                    let elapsed = self.worlds.loading.take().map(|l| l.started.elapsed());
                    if let Some(portal) = self.worlds.portal_load.take() {
                        if env_perf() || env_stats() {
                            eprintln!(
                                "[PORTAL] dimension prête en {:?} (arrière-plan)",
                                elapsed.unwrap_or_default()
                            );
                        }
                        if self.finish_portal_load(loaded, portal) {
                            self.grab_mouse();
                        }
                    } else {
                        if env_perf() || env_stats() {
                            eprintln!(
                                "[LOAD] monde prêt en {:?} (écran de chargement)",
                                elapsed.unwrap_or_default()
                            );
                        }
                        self.finish_world_load(loaded);
                    }
                }
                Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                    eprintln!("[LOAD] échec : le worker de génération s'est arrêté");
                    let was_portal = self.worlds.portal_load.take().is_some();
                    self.worlds.loading = None;
                    self.game_state = if was_portal {
                        GameState::Playing
                    } else {
                        GameState::MainMenu
                    };
                    if was_portal {
                        self.grab_mouse();
                    }
                }
                _ => {}
            }
        }
    }

    /// `BossOverlay.shouldDarkenScreen` : au moins une barre de boss visible
    /// (dragon, wither, raid ou `/bossbar` personnalisée) demande l'assombrissement.
    fn boss_overlay_darkens_screen(&self) -> bool {
        let player_pos = self.player.as_ref().map(|p| {
            cgmath::Vector3::new(p.position.x, p.position.y, p.position.z)
        });
        let custom_bars = self
            .world
            .lock()
            .map(|world| {
                if world.custom_bossbars.is_empty() {
                    Vec::new()
                } else {
                    world.custom_bossbars.states_for_player(&self.player_name)
                }
            })
            .unwrap_or_default();
        collect_hud_boss_bars(
            player_pos,
            &self.worlds.bosses,
            self.worlds.end_fight.as_ref(),
            &self.worlds.raids,
            &custom_bars,
        )
        .iter()
        .any(|bar| bar.visible && bar.darken_screen)
    }

    /// Exécute une fois `MC_AUTOPLAY_CMDS` (commandes séparées par `;`) dès que
    /// le jeu est en cours — bonus de test sans interaction.
    ///
    /// Exécute les commandes différées du monde (blocs de commande, fonctions
    /// de data packs) **hors** du verrou, puis renvoie le résultat aux blocs
    /// pour propager les chaînes conditionnelles. Plafond Vanilla
    /// `maxCommandChainLength` (65 536 commandes par tick).
    fn run_pending_world_commands(&mut self) {
        // `GameRules.RULE_MAX_COMMAND_CHAIN_LENGTH` (défaut Vanilla 65 536).
        let max_commands_per_tick = self
            .game_rules
            .get("maxCommandChainLength")
            .clamp(0, i64::from(u32::MAX)) as usize;
        // Fonctions récompense d'advancements différées (mutex du monde tenu
        // au moment de l'obtention) : à planifier avant de drainer les
        // commandes du tick.
        self.flush_pending_advancement_functions();
        let mut executed = 0usize;
        while executed < max_commands_per_tick {
            let batch = match self.world.lock() {
                Ok(mut world) => {
                    world.drain_pending_commands(max_commands_per_tick - executed)
                }
                Err(_) => return,
            };
            if batch.is_empty() {
                break;
            }
            executed += batch.len();
            self.execute_pending_batch(batch);
        }
    }

    /// Exécute un lot de commandes différées (blocs de commande + fonctions).
    /// Un `/return` dans une fonction abandonne les commandes restantes du même
    /// appel à profondeur `>=` celle du `return` (y compris dans ce lot local,
    /// que `World::abort_function` ne peut pas retirer).
    pub(crate) fn execute_pending_batch(
        &mut self,
        batch: Vec<crate::world::command_block::PendingCommand>,
    ) -> usize {
        use crate::world::command_block::CommandSource;
        let mut executed = 0usize;
        self.function_return_abort = None;
        for pending in batch {
            if let (Some((call, depth)), CommandSource::Function) =
                (self.function_return_abort, pending.source)
            {
                if pending.function_call == call && pending.function_depth >= depth {
                    continue;
                }
            }
            let is_function = pending.source == CommandSource::Function;
            if is_function {
                self.command_function_call = Some(pending.function_call);
                self.command_function_depth = Some(pending.function_depth);
            } else {
                self.command_function_call = None;
                self.command_function_depth = None;
            }
            // Exécution : seules les commandes de bloc de commande (bloc ou
            // wagonnet) peuvent publier leur retour (`commandBlockOutput`/
            // `sendCommandFeedback` et `trackOutput` → `last_output`) ; les
            // fonctions restent muettes.
            let (count, lines) = crate::command::run_command_outcome(self, &pending.command);
            let success = count > 0;
            self.command_function_call = None;
            self.command_function_depth = None;
            executed += 1;
            let last_line = lines.iter().map(|l| l.text.clone()).next_back();
            match pending.source {
                CommandSource::CommandBlock(pos) => {
                    let show_feedback = self.game_rules.get("sendCommandFeedback") != 0;
                    let block_output = self.game_rules.get("commandBlockOutput") != 0;
                    let (track_output, custom_name) = match self.world.lock() {
                        Ok(mut world) => {
                            world.report_command_result(pos, success);
                            let data = world.command_blocks.get(&pos).cloned();
                            match data {
                                Some(d) => {
                                    if show_feedback && d.track_output {
                                        let _ = world
                                            .command_blocks
                                            .set_last_output(pos, last_line.clone());
                                    }
                                    (d.track_output, d.custom_name)
                                }
                                None => (false, None),
                            }
                        }
                        Err(_) => (false, None),
                    };
                    let _ = track_output;
                    // `CommandSourceStack.sendSuccess` → `broadcastToAdmins`
                    // (`BaseCommandBlock.shouldInformAdmins` = `commandBlockOutput`,
                    // `sendCommandFeedback` requis par `broadcastToAdmins`) :
                    // dans ce moteur mono-joueur, le joueur local reçoit la ligne
                    // `chat.type.admin` en gris italique.
                    if block_output && show_feedback {
                        let name = custom_name.unwrap_or_else(|| "@".to_string());
                        for line in &lines {
                            let text = format!("[{}: {}]", name, line.text);
                            self.chat_messages.push(crate::chatscreen::ChatLine::colored(
                                text,
                                Some([170.0 / 255.0, 170.0 / 255.0, 170.0 / 255.0]),
                            ));
                        }
                    }
                }
                CommandSource::MinecartCommandBlock(id) => {
                    let show_feedback = self.game_rules.get("sendCommandFeedback") != 0;
                    let block_output = self.game_rules.get("commandBlockOutput") != 0;
                    let mut custom_name = None;
                    let mut inform = false;
                    if let Some(cart) = self
                        .worlds
                        .minecarts
                        .iter_mut()
                        .find(|c| c.command_block_id == id)
                    {
                        if let Some(data) = cart.command_block.as_mut() {
                            data.executions += 1;
                            data.last_success = success;
                            if success {
                                data.success_count += 1;
                            }
                            if show_feedback && data.track_output {
                                data.last_output = last_line.clone();
                            }
                            inform = data.track_output;
                            custom_name = data.custom_name.clone();
                        }
                    }
                    let _ = inform;
                    if block_output && show_feedback {
                        let name = custom_name.unwrap_or_else(|| "@".to_string());
                        for line in &lines {
                            let text = format!("[{}: {}]", name, line.text);
                            self.chat_messages.push(crate::chatscreen::ChatLine::colored(
                                text,
                                Some([170.0 / 255.0, 170.0 / 255.0, 170.0 / 255.0]),
                            ));
                        }
                    }
                }
                CommandSource::Function => {}
            }
        }
        self.function_return_abort = None;
        executed
    }

    /// `MC_AUTOPLAY_CREATIVE=1` (outil de test, comme `MC_AUTOPLAY`) passe le
    /// joueur en créatif et ouvre l'**inventaire créatif** dès la première frame
    /// en jeu : le smoke test de release exerce ainsi le rendu du picker
    /// (onglets `tabs.png`, icônes d'items de l'atlas, grille) sans interaction.
    fn maybe_run_autoplay_commands(&mut self) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static DONE: AtomicBool = AtomicBool::new(false);
        if DONE.load(Ordering::Relaxed)
            || self.game_state != GameState::Playing
            || self.worlds.loading.is_some()
        {
            return;
        }
        if let Ok(script) = std::env::var("MC_AUTOPLAY_CMDS") {
            for command in script.split(';') {
                let command = command.trim();
                if command.is_empty() {
                    continue;
                }
                let messages = crate::command::run_command(self, command);
                self.chat_messages.extend(messages);
            }
        }
        if std::env::var("MC_AUTOPLAY_CREATIVE").is_ok() {
            self.set_game_mode(gamerules::GameMode::Creative);
            self.open_creative_inventory();
        }
        DONE.store(true, Ordering::Relaxed);
    }

    /// `ClientLevel.animateTick` (667 × 2 positions aléatoires autour des
    /// yeux) : particules de flammes/fumées, portails, lave, enchantement,
    /// feux de camp et bougies. Les sons locaux existants (`LAVA_POP`,
    /// `PORTAL_AMBIENT`, `CAMPFIRE_CRACKLE`…) sont joués par l'audio.
    fn tick_ambient_particles(&mut self) {
        let camera = match &self.player {
            Some(p) => {
                let eye = p.eye_position();
                cgmath::Vector3::new(eye.x, eye.y, eye.z)
            }
            None => return,
        };
        let mut sounds = Vec::new();
        if let Ok(world) = self.world.lock() {
            if let Some(renderer) = &mut self.renderer {
                let weather = crate::render::particles_ambient::AmbientWeather {
                    thundering: self.weather >= 2,
                    game_time: world.ticks.now() as i64,
                };
                sounds = crate::render::particles_ambient::tick_with_weather(
                    &world,
                    renderer.particles_mut(),
                    camera,
                    weather,
                );
            }
            // `EnderChestBlock.animateTick` : balayage `ClientLevel.animateTick`
            // rejoué pour les coffres de l'Ender (3 particules `PORTAL` par
            // évaluation du bloc dans le rayon 16/32).
            if let Some(renderer) = &mut self.renderer {
                let particles = renderer.particles_mut();
                let mut rng = particles.ambient_rng;
                let spawns = crate::world::block_entity::ender_chest::client_animate_tick(
                    &world,
                    [camera.x, camera.y, camera.z],
                    &mut rng,
                );
                particles.ambient_rng = rng;
                for p in spawns {
                    particles.spawn_with_velocity(
                        crate::render::particles::ParticleKind::Portal,
                        cgmath::Vector3::new(
                            p.position[0] as f32,
                            p.position[1] as f32,
                            p.position[2] as f32,
                        ),
                        cgmath::Vector3::new(
                            p.velocity[0] as f32,
                            p.velocity[1] as f32,
                            p.velocity[2] as f32,
                        ),
                    );
                }
            }
        }
        if let Some(audio) = &mut self.audio {
            use crate::render::particles_ambient::AmbientSound;
            for ev in sounds {
                let event = match ev.sound {
                    AmbientSound::LavaPop => crate::audio::SoundEvent::LavaPop,
                    AmbientSound::LavaAmbient => crate::audio::SoundEvent::LavaAmbient,
                    AmbientSound::PortalAmbient => crate::audio::SoundEvent::PortalAmbient,
                    AmbientSound::CampfireCrackle => crate::audio::SoundEvent::CampfireCrackle,
                    AmbientSound::FurnaceFireCrackle => {
                        crate::audio::SoundEvent::FurnaceFireCrackle
                    }
                    AmbientSound::BlastFurnaceFireCrackle => {
                        crate::audio::SoundEvent::BlastFurnaceFireCrackle
                    }
                    AmbientSound::SmokerSmoke => crate::audio::SoundEvent::SmokerSmoke,
                    AmbientSound::FireAmbient => crate::audio::SoundEvent::FireAmbient,
                    AmbientSound::CandleAmbient => crate::audio::SoundEvent::CandleAmbient,
                    AmbientSound::RespawnAnchorAmbient => {
                        crate::audio::SoundEvent::RespawnAnchorAmbient
                    }
                    AmbientSound::BubbleColumnUpwardsAmbient => {
                        crate::audio::SoundEvent::BubbleColumnUpwardsAmbient
                    }
                    AmbientSound::BubbleColumnWhirlpoolAmbient => {
                        crate::audio::SoundEvent::BubbleColumnWhirlpoolAmbient
                    }
                };
                audio.play_at_varied(event, ev.position, ev.volume, ev.pitch);
            }
        }
    }

    /// `AreaEffectCloud` : particules du tick client (file produite par
    /// `entity::boss`) et traînée `DRAGON_BREATH` des boules de feu du dragon
    /// (`AbstractHurtingProjectile.tick` : une particule par tick à
    /// `y + 0.5`, vitesse nulle).
    fn tick_boss_cloud_particles(&mut self) {
        use crate::entity::boss::{BossProjectile, CloudParticle};
        use crate::render::particles::ParticleKind;

        let cloud_particles = crate::entity::boss::take_cloud_particles();
        let fireballs: Vec<cgmath::Vector3<f32>> = self
            .worlds
            .boss_projectiles
            .iter()
            .filter(|p| p.kind == BossProjectile::DragonFireball)
            .map(|p| p.position)
            .collect();
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let particles = renderer.particles_mut();
        for p in cloud_particles {
            match p.particle {
                // `AreaEffectCloud.tick` (client) : `ENTITY_EFFECT` reçoit sa
                // couleur en arguments de vitesse (`SpellParticle`).
                CloudParticle::EntityEffect => {
                    particles.spawn_spell_particle(p.position, p.color, false);
                }
                CloudParticle::DragonBreath => {
                    particles.spawn_with_velocity(
                        ParticleKind::DragonBreath,
                        p.position,
                        p.velocity,
                    );
                }
            }
        }
        for pos in fireballs {
            particles.spawn_with_velocity(
                ParticleKind::DragonBreath,
                cgmath::Vector3::new(pos.x, pos.y + 0.5, pos.z),
                cgmath::Vector3::new(0.0, 0.0, 0.0),
            );
        }
    }

    /// `UnderwaterAmbientSoundHandler` et `BiomeAmbientSoundsHandler` : un tick
    /// 20 Hz. Le moteur audio contient les compteurs (fondus de 40 ticks,
    /// moodiness) ; cette méthode ne fournit que le contexte (données du monde
    /// déjà verrouillées). La pluie (`LevelRenderer.tickRain`) est traitée par
    /// [`Self::tick_rain_particles`] avec l'état de rendu `rainSoundTime`.
    fn tick_ambient_sounds(&mut self) {
        let Some(p) = &self.player else {
            return;
        };
        let eye = p.eye_position();
        let feet = p.position;
        let Ok(world) = self.world.lock() else {
            return;
        };
        if let Some(audio) = &mut self.audio {
            audio.tick_ambient(&world, [feet.x, feet.y, feet.z], [eye.x, eye.y, eye.z]);
        }
    }

    /// `GameRenderer.tick` → `LevelRenderer.tickRain` : éclaboussures
    /// `ParticleTypes.RAIN` (ou `SMOKE`) sur les colonnes de pluie, et son
    /// `weather.rain` / `weather.rain.above` (via `rainSoundTime`). Aucune
    /// particule sol pour la neige (Vanilla `tickRain` ne traite que `RAIN`) ;
    /// les colonnes de neige restent rendues par `renderSnowAndRain`.
    ///
    /// La position caméra est celle des yeux (`Camera.getPosition`), le niveau
    /// de pluie `getRainLevel(1.0F)` (`WeatherLevels`), la graine
    /// `LevelRenderer.ticks` (`App::level_render_ticks`), et le statut
    /// `Options.particles` divise le compte par deux (`DECREASED`) ou coupe
    /// après la première colonne trouvée (`MINIMAL`).
    fn tick_rain_particles(&mut self) {
        let Some(p) = &self.player else {
            return;
        };
        let eye = p.eye_position();
        let camera = [eye.x, eye.y, eye.z];
        let fancy = crate::world::mesher::fancy_graphics();
        let status = self.opts.index(options::Opt::Particles);
        let rain_level = self.weather_levels.rain_level();
        if rain_level <= 0.0 {
            return;
        }
        let outcome = {
            let Ok(world) = self.world.lock() else {
                return;
            };
            if world.dimension != crate::world::gen::dimension::Dimension::Overworld {
                return;
            }
            crate::render::weather::tick_rain_world_full(
                &world,
                &mut self.rain_sound,
                self.level_render_ticks,
                camera,
                rain_level,
                fancy,
                status == 1,
                status == 2,
            )
        };
        if let Some(play) = outcome.sound {
            if let Some(audio) = &mut self.audio {
                audio.play_rain_sound(play);
            }
        }
        let splashes = outcome.splashes;
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let particles = renderer.particles_mut();
        for splash in splashes {
            let pos = cgmath::Vector3::new(
                splash.position[0],
                splash.position[1],
                splash.position[2],
            );
            match splash.kind {
                crate::render::weather::SplashKind::Rain => particles.spawn_water_drop(pos),
                crate::render::weather::SplashKind::Smoke => particles.spawn(
                    crate::render::particles::ParticleKind::Smoke,
                    pos,
                    1,
                    0.0,
                    0.0,
                ),
            }
        }
    }

}

/// Entrées de pose de la main 1ʳᵉ personne (`ItemInHandRenderer`).
/// Aucune valeur inventée : `attackAnim`, `useItemRemaining`, durée d'usage et
/// hauteur d'équipement viennent des états Vanilla déjà portés. Fonction libre
/// pour ne pas emprunter tout `App` pendant le `&mut self.renderer`.
fn hand_pose_for(
    inventory: &crate::inventory::Inventory,
    health: &crate::entity::health::PlayerHealth,
    player: Option<&crate::physics::player::PlayerPhysics>,
    camera_mode: u8,
    partial: f32,
    o_height: f32,
    height: f32,
) -> crate::render::hand::HandPose {
    let stack = inventory.selected_stack();
    let (name, is_item) = if stack.is_empty() {
        ("", false)
    } else if stack.item {
        (
            crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or(""),
            true,
        )
    } else {
        (crate::minecraft_data::block_name(stack.id), false)
    };
    let use_anim = crate::render::hand::UseAnim::of_item(name, is_item);
    let item_meta = inventory.held_meta();
    let quick_charge = item_meta.map_or(0, |m| m.level("quick_charge"));
    let use_state = health
        .use_item
        .filter(|u| u.remaining > 0 && u.item_id == stack.id && u.is_item == stack.item);
    let mut pose = crate::render::hand::HandPose {
        partial,
        equip: 1.0 - crate::render::hand::lerp(partial, o_height, height),
        using: use_state.is_some(),
        use_anim,
        use_remaining: use_state.map_or(0, |u| u.remaining),
        use_duration: use_state.map_or(0, |u| u.duration),
        crossbow_charge_duration:
            crate::render::hand::crossbow_charge_duration_with_quick_charge(quick_charge),
        crossbow_charged: is_item
            && name == "crossbow"
            && item_meta.is_some_and(|m| m.crossbow_charged()),
        auto_spin: super::gameplay::riptide_spin_active(),
        // `AbstractClientPlayer.isScoping` : longue-vue utilisée en 1ʳᵉ
        // personne → aucune main rendue.
        scoping: is_item && name == "spyglass" && use_state.is_some() && camera_mode == 0,
        map_in_hand: is_item && name == "filled_map",
        two_handed_map: is_item
            && name == "filled_map"
            && inventory.slots[crate::inventory::OFFHAND_SLOT].is_empty(),
        ..Default::default()
    };
    if let Some(p) = player {
        pose.attack = p.render_attack(partial);
        // `ItemInHandRenderer.renderHandsWithItems` (l. 307-312) :
        // `getViewXRot(partialTick)` / `getViewYRot(partialTick)` (yRotO→yRot),
        // pas la rotation courante de la souris.
        pose.view_pitch = p.render_view_pitch(partial);
        // Convention Rust (0 = +X) : le delta avec `y_bob` (même convention)
        // est identique au delta Vanilla.
        pose.view_yaw = p.render_view_yaw(partial);
        pose.x_bob = p.render_x_bob(partial);
        pose.y_bob = p.render_y_bob(partial);
    }
    pose
}

/// Équipement porté lu dans l'inventaire (pas d'invention) : les 4 emplacements
/// d'armure (`armor_info`) et les objets tenus (main/off-hand) quand ce sont
/// réellement des items. Sert uniquement à l'aperçu de l'inventaire.
fn player_preview_equipment(
    inv: &crate::inventory::Inventory,
) -> crate::render::entity::EntityEquipment {
    use crate::render::entity::equipment::{
        ArmorPiece, ArmorSlot, EntityEquipment, HeldItem,
    };

    let mut equipment = EntityEquipment::default();
    for index in 0..4 {
        let stack = inv.slots[crate::inventory::Inventory::armor_slot(index)];
        if stack.is_empty() {
            continue;
        }
        let Some(info) = crate::inventory::armor_info(stack) else {
            continue;
        };
        let meta = inv.meta(crate::inventory::Inventory::armor_slot(index));
        let Some(armor) = ArmorPiece::from_stack_with_meta(stack, meta) else {
            continue;
        };
        let slot = match info.slot {
            0 => ArmorSlot::Boots,
            1 => ArmorSlot::Leggings,
            2 => ArmorSlot::Chestplate,
            _ => ArmorSlot::Helmet,
        };
        let piece = Some(armor);
        match slot {
            ArmorSlot::Boots => equipment.boots = piece,
            ArmorSlot::Leggings => equipment.leggings = piece,
            ArmorSlot::Chestplate => equipment.chestplate = piece,
            ArmorSlot::Helmet => equipment.helmet = piece,
        }
    }

    let main = inv.selected_stack();
    if !main.is_empty() && main.item {
        equipment.main_hand = HeldItem::from_stack_with_meta(main, inv.held_meta());
    }
    let off = inv.slots[40];
    if !off.is_empty() && off.item {
        equipment.off_hand = HeldItem::from_stack_with_meta(off, inv.meta(40));
    }
    // `ElytraLayer` (torse `elytra`) et `CustomHeadLayer` (tête/crâne, y
    // compris les piles de **bloc** que `armor_info` ignore).
    equipment.elytra = crate::render::entity::equipment::is_elytra(
        inv.slots[crate::inventory::Inventory::armor_slot(2)],
    );
    let head_slot = crate::inventory::Inventory::armor_slot(3);
    let head_stack = inv.slots[head_slot];
    equipment.head_skull =
        crate::render::entity::equipment::skull_from_stack(head_stack);
    equipment.head_item = crate::render::entity::equipment::head_item_from_stack_with_meta(
        head_stack,
        inv.meta(head_slot),
    );
    equipment
}

/// Données de rendu des faisceaux de gardiens (`GuardianRenderer`) : chaque
/// `Guardian`/`ElderGuardian` dont `GuardianAttackGoal` a une cible active
/// (`GuardianState::active_target`) porte un faisceau vers celle-ci.
fn build_guardian_beam_data(
    mobs: &[crate::entity::mob::Mob],
    player: Option<&crate::physics::PlayerPhysics>,
    partial: f32,
) -> Vec<crate::render::entity::guardian_beam::GuardianBeamRenderData> {
    use crate::render::entity::guardian_beam::{
        GuardianBeamRenderData, GuardianKind,
    };
    let mut beams = Vec::new();
    for mob in mobs {
        let Some(st) = mob.guardian.as_ref() else {
            continue;
        };
        let Some(target_id) = st.active_target else {
            continue;
        };
        let kind = match mob.kind {
            crate::entity::registry::MobKind::Guardian => GuardianKind::Guardian,
            crate::entity::registry::MobKind::ElderGuardian => {
                GuardianKind::ElderGuardian
            }
            _ => continue,
        };
        let target = if target_id.is_player() {
            player.map(|p| {
                (
                    [p.prev_position.x, p.prev_position.y, p.prev_position.z],
                    [p.position.x, p.position.y, p.position.z],
                    p.player_height(),
                )
            })
        } else {
            mobs.iter()
                .find(|m| crate::entity::ai::EntityId::mob(m.uid) == target_id)
                .map(|t| {
                    (
                        [t.prev_position.x, t.prev_position.y, t.prev_position.z],
                        [t.position.x, t.position.y, t.position.z],
                        t.height(),
                    )
                })
        };
        let Some((target_prev, target_pos, target_height)) = target else {
            continue;
        };
        beams.push(GuardianBeamRenderData {
            guardian_prev_position: [
                mob.prev_position.x,
                mob.prev_position.y,
                mob.prev_position.z,
            ],
            guardian_position: [mob.position.x, mob.position.y, mob.position.z],
            guardian_eye_height: mob.eye_position().y - mob.position.y,
            target_prev_position: target_prev,
            target_position: target_pos,
            target_height,
            client_side_attack_time: st.client_attack_time,
            attack_duration: kind.attack_duration(),
            tick_count: mob.age_ticks,
            partial_tick: partial,
        });
    }
    beams
}

/// Résout le nom d'un composant de barre de boss intégrée : clé de traduction
/// Vanilla (`entity.minecraft.ender_dragon`, `entity.minecraft.wither`) dans
/// la langue active, repli sur la clé brute.
fn boss_bar_component_name(name: &str) -> String {
    let translated = crate::minecraft_data::lang(name);
    if translated.is_empty() {
        name.to_string()
    } else {
        translated.to_string()
    }
}

/// Barres de boss affichées par le HUD (`BossHealthOverlay.events`) :
///   · bosses runtime (`WorldsUi::bosses`) : dragon `EndDragonFight.dragonEvent`
///     (rose `PROGRESS`, visible si `!dragonKilled` et joueur à ≤ 192 blocs de
///     `(origin.x, 128 + origin.y, origin.z)`) et wither `WitherBoss.bossEvent`
///     (violet `PROGRESS`, `darkenScreen`) ;
///   · raids en cours (`Raid.raidEvent` : rouge `NOTCHED_10`) ;
///   · barres personnalisées (`CustomBossEvents`) diffusées au joueur local
///     (`visible` + `players`), déjà filtrées par l'appelant.
///
/// `App::boss_health_bars` (`app/mobs.rs`) reste inchangé pour ses appelants
/// existants ; ce helper alimente le HUD unifié avec les champs complets.
pub(crate) fn collect_hud_boss_bars(
    player_pos: Option<cgmath::Vector3<f32>>,
    bosses: &[BossRuntime],
    end_fight: Option<&crate::entity::boss::DragonFight>,
    raids: &crate::world::raid::RaidManager,
    custom_bars: &[crate::entity::boss::BossBarState],
) -> Vec<crate::entity::boss::BossBarState> {
    use crate::entity::boss::{Boss, BossBarColor, BossBarOverlay, BossBarState};
    let mut bars = Vec::new();
    for runtime in bosses {
        match &runtime.boss {
            Boss::Dragon(dragon) => {
                if end_fight.is_some_and(|fight| fight.dragon_killed) {
                    continue;
                }
                let Some(pos) = player_pos else {
                    continue;
                };
                let origin = end_fight.map(|fight| fight.origin).unwrap_or([0, 0, 0]);
                if !BossBarState::player_in_range(origin, pos) {
                    continue;
                }
                let mut state = dragon.boss_bar_state(true);
                state.name = boss_bar_component_name(&state.name);
                bars.push(state);
            }
            Boss::Wither(wither) => {
                let max = wither.max_health();
                let progress = if max > 0.0 {
                    (wither.health() / max).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let mut state = BossBarState::wither(progress, true);
                state.name = boss_bar_component_name(&state.name);
                bars.push(state);
            }
        }
    }
    for raid in raids.active() {
        let bar = raid.boss_bar();
        if !bar.visible {
            continue;
        }
        bars.push(BossBarState {
            name: bar.name,
            progress: bar.progress,
            color: BossBarColor::by_name(bar.color),
            overlay: BossBarOverlay::by_name(bar.overlay),
            darken_screen: false,
            play_boss_music: false,
            create_world_fog: false,
            visible: bar.visible,
        });
    }
    bars.extend(custom_bars.iter().cloned());
    bars
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::block_entity::{BlockEntityKind, ChestVariant};
    use crate::world::block_entity::{BlockEntity, CampfireState, ChestState, Pos, SignState};

    /// Coffre (couvercle fermé), panneau (texte recto/verso) et feu de camp
    /// (allumé) sont convertis en données de rendu, sans monde (données
    /// absentes → valeurs Vanilla par défaut).
    #[test]
    fn block_entity_render_data_maps_chest_sign_and_campfire() {
        let chest_pos = (1300, 64, 0);
        let sign_pos = (1301, 64, 0);
        let fire_pos = (1302, 64, 0);
        let mut sign = SignState::default();
        sign.set_line(true, 0, "avant");
        sign.set_line(false, 1, "arriere");
        let mut fire = CampfireState::new(true);
        fire.slots[0] = crate::inventory::ItemStack::new_item(1, 1);
        let snapshot = vec![
            (chest_pos, BlockEntity::Chest(ChestState::single())),
            (sign_pos, BlockEntity::Sign(sign)),
            (fire_pos, BlockEntity::Campfire(fire)),
        ];

        let data = build_block_entity_render_data(&snapshot, None);
        assert_eq!(data.len(), 3);

        match &data[0].kind {
            BlockEntityKind::Chest { variant, lid_open } => {
                assert_eq!(*variant, ChestVariant::Normal);
                assert_eq!(*lid_open, 0.0, "couvercle fermé (ChestLidController à 0)");
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        assert_eq!(data[0].position, [1300.0, 64.0, 0.0]);

        match &data[1].kind {
            BlockEntityKind::Sign { wood, front, back } => {
                assert_eq!(*wood, crate::render::block_entity::SignWood::Oak);
                assert_eq!(front.lines[0], "avant");
                assert_eq!(back.lines[1], "arriere");
                assert_eq!(front.color, [0.0, 0.0, 0.0, 1.0]);
                assert!(!front.glow && !back.glow);
            }
            other => panic!("panneau attendu, obtenu {other:?}"),
        }

        match &data[2].kind {
            BlockEntityKind::Campfire { soul, lit, items } => {
                assert!(!soul);
                assert!(*lit, "feu allumé conservé");
                assert!(!items[0].is_empty(), "item du slot 0 transmis au rendu");
                assert!(items[1..].iter().all(|s| s.is_empty()));
            }
            other => panic!("feu de camp attendu, obtenu {other:?}"),
        }
        assert_eq!(data[2].yaw, 180.0, "facing par défaut north");
    }

    /// Panneau suspendu : genre `HangingSign` (plafond `attached`/mural
    /// `wall`), essence, couleur/glow distincts avant/arrière, lacet rotation
    /// ou facing.
    #[test]
    fn brushable_render_data_expose_item_dusted_et_direction() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::world::block_entity::brushable::BrushableState;
        let mut state = BrushableState::new();
        state.item = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("beef").expect("beef"),
            1,
        );
        state.brush_count = 4; // completion_state = 2
        state.hit_direction = Some(crate::world::chunk::Face::East);
        let pos = (5, 64, 7);
        let data = build_block_entity_render_data(
            &[(pos, BlockEntity::Brushable(state.clone()))],
            None,
        );
        assert_eq!(data.len(), 1);
        match &data[0].kind {
            BlockEntityKind::Brushable {
                item,
                dusted,
                hit_direction,
            } => {
                assert_eq!(item.id, state.item.id);
                assert_eq!(*dusted, 2, "dusted depuis completion_state sans monde");
                assert_eq!(*hit_direction, crate::world::chunk::Face::East);
            }
            other => panic!("brushable attendu, obtenu {other:?}"),
        }
        // Sans item : aucune donnée de rendu (comme `BrushableBlockRenderer`).
        let mut empty = BrushableState::new();
        empty.brush_count = 1;
        assert!(build_block_entity_render_data(
            &[(pos, BlockEntity::Brushable(empty))],
            None,
        )
        .is_empty());
    }

    #[test]
    fn block_entity_render_data_maps_hanging_sign() {
        let mut world = World::with_seed(3);
        world.get_or_create_chunk(0, 0);
        let ceiling_id = crate::minecraft_data::id_by_name("oak_hanging_sign").unwrap();
        let wall_id = crate::minecraft_data::id_by_name("oak_wall_hanging_sign").unwrap();
        let ceiling_pos: Pos = (5, 64, 5);
        let wall_pos: Pos = (6, 64, 5);
        let ceiling_state = crate::world::block::state_with(
            ceiling_id,
            &[("attached", "true"), ("rotation", "4"), ("waterlogged", "false")],
        )
        .unwrap();
        let wall_state = crate::world::block::state_with(
            wall_id,
            &[("facing", "west"), ("waterlogged", "false")],
        )
        .unwrap();
        world.set_state_world(ceiling_pos.0, ceiling_pos.1, ceiling_pos.2, ceiling_state);
        world.set_state_world(wall_pos.0, wall_pos.1, wall_pos.2, wall_state);
        let mut sign = SignState::default();
        sign.hanging = true;
        sign.set_line(true, 0, "Haut");
        sign.set_line(false, 0, "Bas");
        sign.front_color = "red".into();
        sign.front_glowing = true;
        sign.back_color = "blue".into();
        sign.back_glowing = true;
        let data = build_block_entity_render_data(
            &[
                (ceiling_pos, BlockEntity::Sign(sign.clone())),
                (wall_pos, BlockEntity::Sign(sign)),
            ],
            Some(&world),
        );
        assert_eq!(data.len(), 2);
        match &data[0].kind {
            BlockEntityKind::HangingSign {
                wood,
                front,
                back,
                wall,
                attached,
            } => {
                assert_eq!(*wood, crate::render::block_entity::SignWood::Oak);
                assert_eq!(front.lines[0], "Haut");
                assert_eq!(front.color, crate::world::block_entity::sign::color_rgba("red"));
                assert!(front.glow);
                assert_eq!(back.lines[0], "Bas");
                assert_eq!(back.color, crate::world::block_entity::sign::color_rgba("blue"));
                assert!(back.glow);
                assert!(!*wall);
                assert!(*attached);
            }
            other => panic!("panneau suspendu attendu, obtenu {other:?}"),
        }
        assert_eq!(data[0].yaw, 90.0, "rotation 4 × 22,5°");
        match &data[1].kind {
            BlockEntityKind::HangingSign { wall, attached, .. } => {
                assert!(*wall);
                assert!(!*attached);
            }
            other => panic!("suspendu mural attendu, obtenu {other:?}"),
        }
        assert_eq!(data[1].yaw, 270.0, "facing west");
    }

    /// Pot décoré : quatre textures de motif et lacet `180 - toYRot(facing)`.
    #[test]
    fn block_entity_render_data_maps_decorated_pot() {
        let pos: Pos = (1320, 64, 0);
        let pot = crate::world::block_entity::PotDecorations {
            back: "skull_pottery_sherd".into(),
            left: "brick".into(),
            right: "angler_pottery_sherd".into(),
            front: "heart_pottery_sherd".into(),
        };
        let data = build_block_entity_render_data(&[(pos, BlockEntity::DecoratedPot(pot))], None);
        assert_eq!(data.len(), 1);
        match &data[0].kind {
            BlockEntityKind::DecoratedPot {
                back,
                left,
                right,
                front,
            } => {
                assert_eq!(back, "skull_pottery_pattern");
                assert_eq!(left, "decorated_pot_side");
                assert_eq!(right, "angler_pottery_pattern");
                assert_eq!(front, "heart_pottery_pattern");
            }
            other => panic!("pot attendu, obtenu {other:?}"),
        }
        // Sans monde, l'état vaut 0 : `facing` absent → nord → lacet 0.
        assert_eq!(data[0].yaw, 0.0);
    }

    /// Bureau de lecture : livre rendu (`LecternBook`) seulement s'il est
    /// posé, orientation `-getClockWise().toYRot()`.
    #[test]
    fn block_entity_render_data_maps_lectern_book() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let pos: Pos = (1330, 64, 0);
        let written = crate::minecraft_data::item_id_by_name("written_book").unwrap() as u16;
        let state = crate::world::block_entity::LecternState::with_book(
            crate::inventory::ItemStack::new_item(written, 1),
            None,
        );
        let data = build_block_entity_render_data(
            &[(pos, BlockEntity::Lectern(state))],
            None,
        );
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].kind, BlockEntityKind::LecternBook);
        // Sans monde : facing absent → nord → -toYRot(east) = -270 = 90°.
        assert_eq!(data[0].yaw, 90.0);
        assert_eq!(lectern_book_yaw("south"), 270.0);
        assert_eq!(lectern_book_yaw("west"), 180.0);
        assert_eq!(lectern_book_yaw("east"), 0.0);

        // Bureau vide : aucune géométrie.
        let empty = crate::world::block_entity::LecternState::new();
        assert!(build_block_entity_render_data(
            &[(pos, BlockEntity::Lectern(empty))],
            None
        )
        .is_empty());
    }

    /// Cloche : le BER est émis (le modèle de bloc ne porte que le support),
    /// avec l'angle signé et l'axe dérivés de `clickDirection`.
    #[test]
    fn block_entity_render_data_maps_bell() {
        let pos: Pos = (1320, 64, 0);
        let state = crate::world::block_entity::BellState {
            ticks: 7,
            shaking: true,
            click_direction: Some(crate::world::chunk::Face::South),
            resonating: false,
            resonation_ticks: 0,
        };
        let data = build_block_entity_render_data(&[(pos, BlockEntity::Bell(state.clone()))], None);
        assert_eq!(data.len(), 1);
        match &data[0].kind {
            BlockEntityKind::Bell { swing, axis } => {
                let f = 7.0f32;
                let expected = (f / std::f32::consts::PI).sin() / (4.0 + f / 3.0);
                assert!((*swing - expected).abs() < 1e-6);
                assert_eq!(*axis, crate::render::block_entity::BellAxis::X);
            }
            other => panic!("Bell attendu, obtenu {other:?}"),
        }
        let east = crate::world::block_entity::BellState {
            click_direction: Some(crate::world::chunk::Face::West),
            ..state
        };
        let data = build_block_entity_render_data(&[(pos, BlockEntity::Bell(east))], None);
        assert!(matches!(
            data[0].kind,
            BlockEntityKind::Bell {
                axis: crate::render::block_entity::BellAxis::Z,
                ..
            }
        ));
    }

    /// Table d'enchantement : le BER émet l'état complet du livre (compteur,
    /// orientation et pages interpolées par le renderer).
    #[test]
    fn block_entity_render_data_maps_enchanting_table_book() {
        let pos: Pos = (1325, 64, 0);
        let state = crate::world::block_entity::EnchantingTableState {
            time: 7,
            rot: 0.4,
            o_rot: 0.2,
            flip: 0.3,
            flip_t: 0.4,
            flip_a: 0.05,
            o_flip: 0.1,
            open: 0.8,
            o_open: 0.6,
            t_rot: 0.25,
            custom_name: None,
        };
        let data = build_block_entity_render_data(
            &[(pos, BlockEntity::EnchantingTable(state))],
            None,
        );
        assert_eq!(data.len(), 1);
        match &data[0].kind {
            BlockEntityKind::EnchantingTableBook {
                time,
                rot,
                o_rot,
                flip,
                o_flip,
                open,
                o_open,
            } => {
                assert_eq!(*time, 7);
                assert_eq!(*rot, 0.4);
                assert_eq!(*o_rot, 0.2);
                assert_eq!(*flip, 0.3);
                assert_eq!(*o_flip, 0.1);
                assert_eq!(*open, 0.8);
                assert_eq!(*o_open, 0.6);
            }
            other => panic!("EnchantingTableBook attendu, obtenu {other:?}"),
        }
    }

    /// Boîte de shulker : couleur du bloc (`light_blue_shulker_box`),
    /// orientation `facing` et progression d'animation transmises au BER.
    #[test]
    fn block_entity_render_data_maps_shulker_color_facing_progress() {
        let mut world = World::with_seed(4);
        world.get_or_create_chunk(0, 0);
        let pos: Pos = (3, 64, 3);
        let block = crate::minecraft_data::id_by_name("light_blue_shulker_box").unwrap();
        world.set_state_world(
            pos.0,
            pos.1,
            pos.2,
            crate::world::block::state_with(block, &[("facing", "east")]).unwrap(),
        );
        let mut state = crate::world::block_entity::ShulkerBoxState::new();
        state.progress_old = 0.2;
        state.progress = 0.4;
        let data = build_block_entity_render_data(
            &[(pos, BlockEntity::ShulkerBox(state))],
            Some(&world),
        );
        assert_eq!(data.len(), 1);
        match &data[0].kind {
            BlockEntityKind::Shulker {
                color,
                facing,
                progress,
                progress_old,
            } => {
                assert_eq!(*color, crate::render::block_entity::ShulkerColor::LightBlue);
                assert_eq!(*facing, crate::render::block_entity::ShulkerFacing::East);
                assert!((*progress - 0.4).abs() < 1e-6);
                assert!((*progress_old - 0.2).abs() < 1e-6);
            }
            other => panic!("Shulker attendu, obtenu {other:?}"),
        }
        // Sans monde (tests/aperçu) : type par défaut, `facing = up`.
        let data = build_block_entity_render_data(
            &[(pos, BlockEntity::ShulkerBox(
                crate::world::block_entity::ShulkerBoxState::new(),
            ))],
            None,
        );
        assert!(matches!(
            data[0].kind,
            BlockEntityKind::Shulker {
                color: crate::render::block_entity::ShulkerColor::Default,
                facing: crate::render::block_entity::ShulkerFacing::Up,
                progress: 0.0,
                progress_old: 0.0,
            }
        ));
    }

    /// Bannière : base teintée + une couche par motif, dans l'ordre du NBT.
    #[test]
    fn block_entity_render_data_maps_banner_layers() {
        let pos: Pos = (1310, 64, 0);
        let state = crate::world::block_entity::BannerState {
            base_color: 14,
            patterns: vec![
                crate::minecraft_data::BannerPatternInstance::new("cre", 14),
                crate::minecraft_data::BannerPatternInstance::new("bo", 1),
            ],
            custom_name: None,
        };
        let data = build_block_entity_render_data(&[(pos, BlockEntity::Banner(state))], None);
        assert_eq!(data.len(), 1);
        match &data[0].kind {
            BlockEntityKind::Banner {
                base_color,
                patterns,
                standing,
            } => {
                let red = crate::container::loom::dye_rgb(14);
                assert_eq!(*base_color, red);
                assert!(*standing);
                assert_eq!(patterns.len(), 2);
                assert_eq!(
                    patterns[0].pattern,
                    crate::render::block_entity::BannerPatternKind::Creeper
                );
                assert_eq!(patterns[0].color, red);
                assert_eq!(
                    patterns[1].pattern,
                    crate::render::block_entity::BannerPatternKind::Border
                );
                assert_eq!(patterns[1].color, crate::container::loom::dye_rgb(1));
            }
            other => panic!("bannière attendue, obtenue {other:?}"),
        }
    }

    /// Registre vide : aucune donnée, aucun panic.
    #[test]
    fn empty_block_entity_registry_is_a_noop() {
        assert!(build_block_entity_render_data(&[], None).is_empty());
    }

    /// `ItemStack.hasFoil()` d'un cadre : métadonnées NBT importées/insérées
    /// propagées jusqu'à `ItemFrameRenderData.foil` ; un item ordinaire reste
    /// sans reflet.
    #[test]
    fn cadre_propage_foil_depuis_les_metadonnees() {
        use crate::entity::decoration::{Decoration, ItemFrame};
        use crate::inventory::ItemStack;
        use crate::world::chunk::Face;
        let _ = crate::minecraft_data::init();
        let Some(sword) = crate::minecraft_data::item_id_by_name("diamond_sword") else {
            return;
        };
        let stack = ItemStack {
            id: sword as u16,
            count: 1,
            item: true,
            ..Default::default()
        };
        let mut enchanted = ItemFrame::new([1, 64, 1], Face::South, false, None);
        assert!(enchanted.insert_item(stack));
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.enchantments.push(
            crate::minecraft_data::EnchantmentInstance::new("sharpness", 5),
        );
        enchanted.set_item_meta(&meta);
        let data = build_decoration_render_data(&[Decoration::Frame(enchanted)], None);
        match &data[0] {
            crate::render::entity::decoration::DecorationRenderData::Frame(frame) => {
                assert!(frame.foil, "enchantement → reflet")
            }
            other => panic!("cadre attendu, obtenu {other:?}"),
        }

        let mut ordinary = ItemFrame::new([2, 64, 1], Face::South, false, None);
        assert!(ordinary.insert_item(stack));
        let data = build_decoration_render_data(&[Decoration::Frame(ordinary)], None);
        match &data[0] {
            crate::render::entity::decoration::DecorationRenderData::Frame(frame) => {
                assert!(!frame.foil, "item ordinaire → aucun reflet")
            }
            other => panic!("cadre attendu, obtenu {other:?}"),
        }
    }

    /// Entrée sans monde/bloc (données manquantes) : repli documénté, jamais
    /// de panic, et les types sans `BlockEntityRenderer` sont ignorés.
    #[test]
    fn missing_block_data_is_skipped_without_panic() {
        let pos: Pos = (1303, 64, 0);
        let snapshot = vec![
            (pos, BlockEntity::Sign(SignState::default())),
            (
                (1304, 64, 0),
                BlockEntity::Campfire(CampfireState::new(false)),
            ),
            ((1305, 64, 0), BlockEntity::Hopper(Default::default())),
        ];
        let data = build_block_entity_render_data(&snapshot, None);
        // Panneau vide et feu éteint restent des instances valides ; le hopper
        // (aucun rendu propre) est ignoré.
        assert_eq!(data.len(), 2);
        assert!(matches!(&data[0].kind, BlockEntityKind::Sign { .. }));
        assert!(matches!(
            &data[1].kind,
            BlockEntityKind::Campfire { lit: false, .. }
        ));
    }

    /// L'aperçu lit l'équipement réel : armure + item tenu, sans donnée
    /// inventée pour un slot vide.
    #[test]
    fn apercu_equipement_depuis_inventaire() {
        use crate::render::entity::equipment::ArmorMaterial;
        let _ = crate::minecraft_data::init();
        let mut inv = crate::inventory::Inventory::default();
        assert_eq!(
            player_preview_equipment(&inv),
            crate::render::entity::EntityEquipment::default()
        );

        let Some(helmet) = crate::minecraft_data::item_id_by_name("diamond_helmet") else {
            return; // registre partiel : rien à vérifier
        };
        inv.slots[crate::inventory::Inventory::armor_slot(3)] =
            crate::inventory::ItemStack::new_item(helmet as u16, 1);
        inv.slots[0] = crate::inventory::ItemStack::new_item(helmet as u16, 1);
        let equipment = player_preview_equipment(&inv);
        let helmet_piece = equipment.helmet.expect("casque lu");
        assert_eq!(helmet_piece.material, ArmorMaterial::Diamond);
        assert_eq!(equipment.main_hand.item_id, helmet as u16);
        assert!(equipment.chestplate.is_none());
    }

    /// Piston en mouvement : données de rendu interpolées, et aucune donnée
    /// quand aucun `moving_piston` n'est en cours (non-régression).
    #[test]
    fn piston_en_mouvement_donnees_interpolees() {
        use crate::redstone::{Dir, MovingPiston};
        let _ = crate::minecraft_data::init();
        let mut world = World::new();
        assert!(build_piston_render_data(&world, 0.5).is_empty());

        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap_or(1),
        );
        world.redstone_ticks.set_moving(
            (5, 0, 0),
            MovingPiston {
                final_state: stone,
                piston: (4, 0, 0),
                head: false,
                extending: true,
                facing: Dir::East,
                started: 0,
            },
        );
        // Premier tick : le bloc part de (4,0,0) et atteint (4,5,0) à partial=1.
        let start = build_piston_render_data(&world, 0.0);
        assert_eq!(start.len(), 1);
        assert_eq!(start[0].position, [4.0, 0.0, 0.0]);
        assert!(matches!(
            start[0].kind,
            BlockEntityKind::MovingPiston {
                head: false,
                sticky: false,
                ..
            }
        ));
        let half = build_piston_render_data(&world, 1.0);
        assert_eq!(half[0].position, [4.5, 0.0, 0.0]);

        // Tick suivant : 0,5 → 1,0 (destination).
        world.redstone_ticks.take_due();
        let end = build_piston_render_data(&world, 1.0);
        assert_eq!(end[0].position, [5.0, 0.0, 0.0]);
    }

    /// `build_guardian_beam_data` : un gardien dont `GuardianAttackGoal` a une
    /// cible active produit un `GuardianBeamRenderData` (positions
    /// précédente/courante du gardien et de la cible, yeux, durée 80/60,
    /// `clientSideAttackTime`, tickCount) ; sans cible active, aucun faisceau.
    #[test]
    fn faisceau_gardien_depuis_etat_d_attaque_actif() {
        use crate::entity::ai::EntityId;
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        use crate::physics::PlayerPhysics;
        use cgmath::{Point3, Vector3};
        let mut rng = 0x5404u32;
        let mut guardian = Mob::new(
            MobKind::Guardian,
            Vector3::new(4.5, 300.0, 8.5),
            &mut rng,
        );
        guardian.prev_position = guardian.position;
        guardian.age_ticks = 42;
        let eye_height = guardian.eye_position().y - guardian.position.y;
        let mut player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        player.prev_position = Point3::new(11.5, 300.0, 8.5);

        // Sans cible active : pas de faisceau.
        assert!(build_guardian_beam_data(&[guardian.clone()], Some(&player), 0.5).is_empty());

        guardian.guardian.as_mut().unwrap().active_target = Some(EntityId::PLAYER);
        guardian.guardian.as_mut().unwrap().client_attack_time = 30;
        let beams = build_guardian_beam_data(&[guardian.clone()], Some(&player), 0.5);
        assert_eq!(beams.len(), 1);
        let beam = &beams[0];
        assert_eq!(beam.attack_duration, 80, "Guardian.getAttackDuration");
        assert_eq!(beam.client_side_attack_time, 30);
        assert_eq!(beam.tick_count, 42);
        assert!((beam.guardian_eye_height - eye_height).abs() < 1e-5);
        assert!(
            (beam.guardian_eye_height - guardian.height() * 0.5).abs() < 1e-4,
            "beam eye {} height {}",
            beam.guardian_eye_height,
            guardian.height()
        );
        assert_eq!(beam.target_height, player.player_height());
        assert_eq!(beam.guardian_position, [4.5, 300.0, 8.5]);
        assert_eq!(beam.target_position, [12.5, 300.0, 8.5]);
        assert_eq!(beam.target_prev_position, [11.5, 300.0, 8.5]);
        assert!((beam.start()[0] - 4.5).abs() < 1e-4);
        assert!((beam.end()[0] - 12.0).abs() < 1e-4, "interpolation à 0.5");
        assert!(
            (beam.attack_animation_scale() - 30.5 / 80.0).abs() < 1e-5
        );

        // Ancien gardien : durée 60.
        let mut elder = Mob::new(
            MobKind::ElderGuardian,
            Vector3::new(4.5, 300.0, 8.5),
            &mut rng,
        );
        elder.guardian.as_mut().unwrap().active_target = Some(EntityId::PLAYER);
        elder.guardian.as_mut().unwrap().client_attack_time = 60;
        let beams = build_guardian_beam_data(&[elder], Some(&player), 0.0);
        assert_eq!(beams.len(), 1);
        assert_eq!(beams[0].attack_duration, 60);
    }
}

/// `Minecraft.getSituationalMusic` (1.20.1) hors écran/menu : End (boss ou
/// non), sous-l'eau (tag `#plays_underwater_music` ou piste déjà en cours),
/// créatif hors Nether, musique de biome (`Biome.getBackgroundMusic`) ou
/// `Musics.GAME` par défaut.
fn situational_music(
    dimension: crate::world::gen::dimension::Dimension,
    game_mode: crate::gamerules::GameMode,
    is_underwater: bool,
    underwater_biome: bool,
    playing_underwater: bool,
    biome_music: Option<&'static str>,
    boss_music: bool,
) -> crate::audio::MusicSituation {
    use crate::audio::MusicSituation;
    use crate::world::gen::dimension::Dimension;
    if dimension == Dimension::End {
        return if boss_music {
            MusicSituation::EndBoss
        } else {
            MusicSituation::End
        };
    }
    if playing_underwater || (is_underwater && underwater_biome) {
        return MusicSituation::UnderWater;
    }
    if dimension != Dimension::Nether && game_mode.is_creative_like() {
        return MusicSituation::Creative;
    }
    match biome_music {
        Some(event) => MusicSituation::Biome(event),
        None => MusicSituation::Game,
    }
}

#[cfg(test)]
mod boss_bar_frame_tests {
    use super::*;
    use crate::entity::boss::{
        Boss, BossBarColor, BossBarOverlay, BossPhase, DragonFight, DragonPhase, EnderDragon,
        Wither, WitherPhase,
    };
    use crate::world::bossbar::CustomBossBars;
    use crate::world::gen::feature::Pos;
    use crate::world::raid::RaidManager;
    use cgmath::Vector3;

    fn dragon_runtime() -> BossRuntime {
        BossRuntime {
            id: 1,
            boss: Boss::Dragon(EnderDragon::new(Vector3::new(0.0, 128.0, 0.0), 7)),
            last_phase: BossPhase::Dragon(DragonPhase::HoldingPattern),
        }
    }

    fn wither_runtime() -> BossRuntime {
        BossRuntime {
            id: 2,
            boss: Boss::Wither(Wither::new(Vector3::new(3.0, 128.0, 0.0), 9)),
            last_phase: BossPhase::Wither(WitherPhase::Hover),
        }
    }

    /// Dragon rose `PROGRESS` (sous conditions `EndDragonFight.validPlayer` et
    /// `!dragonKilled`) et wither violet `PROGRESS` (`darkenScreen`).
    #[test]
    fn bosses_runtime_dragon_rose_et_wither_violet() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let player = Some(Vector3::new(0.0, 128.0, 0.0));
        let raids = RaidManager::new();

        let bars = collect_hud_boss_bars(
            player,
            &[dragon_runtime(), wither_runtime()],
            None,
            &raids,
            &[],
        );
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].name, "Ender Dragon");
        assert_eq!(bars[0].color, BossBarColor::Pink);
        assert_eq!(bars[0].overlay, BossBarOverlay::Progress);
        assert!(bars[0].visible);
        assert!((bars[0].progress - 1.0).abs() < 1e-5);
        assert_eq!(bars[1].name, "Wither");
        assert_eq!(bars[1].color, BossBarColor::Purple);
        assert_eq!(bars[1].overlay, BossBarOverlay::Progress);
        assert!(bars[1].darken_screen);
        assert!(bars[1].visible);

        // Hors des 192 blocs de `(origin.x, 128 + origin.y, origin.z)` : le
        // dragon disparaît, le wither reste.
        let far = Some(Vector3::new(300.0, 128.0, 0.0));
        let bars = collect_hud_boss_bars(
            far,
            &[dragon_runtime(), wither_runtime()],
            None,
            &raids,
            &[],
        );
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].name, "Wither");

        // Sans joueur : le dragon (condition `getPlayers`) est masqué.
        let bars = collect_hud_boss_bars(
            None,
            &[dragon_runtime(), wither_runtime()],
            None,
            &raids,
            &[],
        );
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].name, "Wither");

        // `dragonKilled` : `EndDragonFight.dragonEvent.setVisible(false)`.
        let mut fight = DragonFight::new(1, [0, 0, 0], [0, 0, 0], Vec::new());
        fight.dragon_killed = true;
        let bars = collect_hud_boss_bars(
            player,
            &[dragon_runtime()],
            Some(&fight),
            &raids,
            &[],
        );
        assert!(bars.is_empty());
    }

    /// Raid actif : rouge `NOTCHED_10` ; barres personnalisées : nom/couleur/
    /// style/progression et filtre `visible` + `players`.
    #[test]
    fn raids_et_barres_personnalisees() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut raids = RaidManager::new();
        assert!(raids.start_raid(Pos::new(0, 64, 0), 1, 42).is_some());
        let bars = collect_hud_boss_bars(None, &[], None, &raids, &[]);
        assert_eq!(bars.len(), 1);
        assert!(bars[0].name.starts_with("Raid"));
        assert_eq!(bars[0].color, BossBarColor::Red);
        assert_eq!(bars[0].overlay, BossBarOverlay::Notched10);
        assert!(bars[0].visible);

        let mut custom = CustomBossBars::new();
        assert!(custom.create("demo:bar", "Boss perso"));
        {
            let bar = custom.get_mut("demo:bar").unwrap();
            bar.set_color(BossBarColor::Blue);
            bar.set_overlay(BossBarOverlay::Notched6);
            bar.set_value(40);
            bar.add_player("Player");
        }
        let states = custom.states_for_player("Player");
        let bars = collect_hud_boss_bars(None, &[], None, &RaidManager::new(), &states);
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].name, "Boss perso");
        assert_eq!(bars[0].color, BossBarColor::Blue);
        assert_eq!(bars[0].overlay, BossBarOverlay::Notched6);
        assert!((bars[0].progress - 0.4).abs() < 1e-5);
        assert!(bars[0].visible);

        // Joueur absent de `players` : pas de diffusion.
        assert!(custom.states_for_player("Alex").is_empty());
        // `visible=false` masque la barre même pour un destinataire présent.
        custom.get_mut("demo:bar").unwrap().set_visible(false);
        assert!(custom.states_for_player("Player").is_empty());
    }

    /// L'index `World::portal_chunks` suit les poses/retraits de
    /// `end_portal`/`end_gateway` et `build_end_portal_render_data` ne rend
    /// que les chunks concernés.
    #[test]
    fn rendu_des_portails_end_utilise_l_index_des_chunks() {
        use crate::render::block_entity::BlockEntityKind;
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        // Monde généré sans portail dans ces deux chunks (Overworld).
        assert!(!world.portal_chunks.contains(&(0, 0)) || {
            // Fort improbable : on nettoie pour le test.
            let air = crate::world::block::default_state(crate::world::chunk::BLOCK_AIR);
            world.set_state_world(8, 100, 8, air);
            world.set_state_world(24, 100, 8, air);
            !world.portal_chunks.contains(&(0, 0))
        });
        let portal_id = crate::world::block::portal::end_portal_block_id();
        let gateway_id = crate::world::block::portal::end_gateway_block_id();
        let portal = crate::world::block::default_state(portal_id);
        let gateway = crate::world::block::default_state(gateway_id);
        world.set_state_world(8, 100, 8, portal);
        world.set_state_world(24, 100, 8, gateway);
        assert!(world.portal_chunks.contains(&(0, 0)));
        assert!(world.portal_chunks.contains(&(1, 0)));
        let data = build_end_portal_render_data(&world);
        let portals = data
            .iter()
            .filter(|d| matches!(d.kind, BlockEntityKind::EndPortal { .. }))
            .count();
        let gateways = data
            .iter()
            .filter(|d| matches!(d.kind, BlockEntityKind::EndGatewayFaces { .. }))
            .count();
        assert_eq!(portals, 1);
        assert_eq!(gateways, 1);
        // Retrait du portail : chunk 0 quitte l'index, plus de donnée rendue.
        world.set_state_world(8, 100, 8, crate::world::block::default_state(0));
        assert!(!world.portal_chunks.contains(&(0, 0)));
        let data = build_end_portal_render_data(&world);
        assert!(!data
            .iter()
            .any(|d| matches!(d.kind, BlockEntityKind::EndPortal { .. })));
        assert_eq!(
            data.iter()
                .filter(|d| matches!(d.kind, BlockEntityKind::EndGatewayFaces { .. }))
                .count(),
            1
        );
        // Un second portail dans le même chunk que la passerelle : retirer
        // l'un conserve l'index tant que l'autre est présent.
        let other_portal = crate::world::block::default_state(portal_id);
        world.set_state_world(26, 100, 8, other_portal);
        world.set_state_world(24, 100, 8, crate::world::block::default_state(0));
        assert!(world.portal_chunks.contains(&(1, 0)));
        world.set_state_world(26, 100, 8, crate::world::block::default_state(0));
        assert!(!world.portal_chunks.contains(&(1, 0)));
    }

    /// **Bench (ignoré)** : lecture groupée bloc+état+lumière par block
    /// entity (1 verrou de chunk) vs trois accesseurs séparés (3 verrous).
    /// `cargo test --bin minecraft_rs --profile test bench_block_entity_lookup_groupe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_block_entity_lookup_groupe() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = World::with_seed(11);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        let positions: Vec<(i32, i32, i32)> = (0..1024)
            .map(|i| ((i % 31) as i32, 64 + (i % 5) as i32, ((i / 31) % 31) as i32))
            .collect();
        let rounds = 200usize;
        let mut acc = 0usize;
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            for &(x, y, z) in &positions {
                acc += world.get_block_world(x, y, z) as usize;
                acc += world.get_state_world(x, y, z) as usize;
                acc += world.get_light_world(x, y, z) as usize;
            }
        }
        let sep_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            for &(x, y, z) in &positions {
                let (b, st, li) = world.block_state_light_world(x, y, z);
                acc += b as usize + st as usize + li as usize;
            }
        }
        let grp_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        println!(
            "[BE-LOOKUP] 1024 lectures : séparé {sep_ms:.3} ms, groupé {grp_ms:.3} ms              (gain ×{:.2}, acc={acc})",
            sep_ms / grp_ms.max(1e-6)
        );
        assert!(grp_ms < sep_ms);
    }

    /// **Bench (ignoré)** : coût du rendu des portails dans un chunk contenant
    /// réellement un portail : ancien balayage `for_each_block` (98 304 voxels)
    /// contre cache `portal_positions` (`build_end_portal_render_data`).
    /// `cargo test --bin minecraft_rs --profile test bench_end_portal_chunk_portail -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_end_portal_chunk_portail() {
        use std::sync::{Arc, Mutex};
        assert!(crate::minecraft_data::init(), "données requises");
        let portal_id = crate::world::block::portal::end_portal_block_id();
        let portal = crate::world::block::default_state(portal_id);
        let mut chunk = crate::world::chunk::Chunk::new(0, 0);
        chunk.set_state(4, 100, 4, portal);
        let mut world = World::with_seed(9);
        world.chunks.insert((0, 0), Arc::new(Mutex::new(chunk)));
        world.portal_chunks.insert((0, 0));
        let rounds = 2_000usize;
        let mut acc = 0usize;
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            let arc = world.chunks.get(&(0, 0)).unwrap();
            let chunk = arc.lock().unwrap();
            chunk.for_each_block(|x, y, z, block| {
                if block == portal_id {
                    acc += x + y + z;
                }
            });
        }
        let legacy_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        // Cache chaud (le premier appel remplit `portal_cache`).
        let _ = build_end_portal_render_data(&world);
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            acc += build_end_portal_render_data(&world).len();
        }
        let cached_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        eprintln!(
            "[PORTAILS-CHUNK] 1 portail / chunk : ancien balayage {legacy_ms:.4} ms/frame, cache {cached_ms:.4} ms/frame (×{:.1}, acc={acc})",
            legacy_ms / cached_ms.max(1e-9)
        );
        assert!(cached_ms < legacy_ms, "le cache doit être plus rapide");
    }

    /// **Bench (ignoré)** : coût de `build_end_portal_render_data` sur 3 025
    /// chunks chargés sans portail (rayon 27 typique de rendu étendu) :
    /// ancien balayage verrouillé de tous les chunks vs index `portal_chunks`.
    /// `cargo test --bin minecraft_rs --profile test bench_end_portal_render -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_end_portal_render_data() {
        use std::sync::{Arc, Mutex};
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = World::with_seed(9);
        for cx in -27..=27 {
            for cz in -27..=27 {
                let mut chunk = crate::world::chunk::Chunk::new(cx, cz);
                chunk.set_block(0, 300, 0, crate::world::chunk::BLOCK_STONE);
                world.chunks.insert((cx, cz), Arc::new(Mutex::new(chunk)));
            }
        }
        let legacy = |world: &World| -> usize {
            let portal_id = crate::world::block::portal::end_portal_block_id();
            let gateway_id = crate::world::block::portal::end_gateway_block_id();
            let mut n = 0usize;
            for chunk_arc in world.chunks.values() {
                let Ok(chunk) = chunk_arc.lock() else {
                    continue;
                };
                if chunk.contains_block(portal_id) || chunk.contains_block(gateway_id) {
                    n += 1;
                }
            }
            n
        };
        let rounds = 200usize;
        let t = std::time::Instant::now();
        let mut acc = 0usize;
        for _ in 0..rounds {
            acc += legacy(&world);
        }
        let legacy_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        let t = std::time::Instant::now();
        for _ in 0..rounds {
            acc += build_end_portal_render_data(&world).len();
        }
        let indexed_ms = t.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        println!(
            "[PORTAILS-END] 3025 chunks : ancien balayage {legacy_ms:.3} ms/frame, \
             indexé {indexed_ms:.3} ms/frame (acc={acc})"
        );
        assert!(indexed_ms < legacy_ms, "l'index doit être plus rapide");
    }
}


#[cfg(test)]
mod situational_music_tests {
    use super::situational_music;
    use crate::audio::MusicSituation;
    use crate::gamerules::GameMode;
    use crate::world::gen::dimension::Dimension;

    #[test]
    fn selection_de_la_musique_situationnelle_vanilla() {
        // End sans boss → Musics.END ; avec boss → Musics.END_BOSS.
        assert_eq!(
            situational_music(Dimension::End, GameMode::Survival, false, false, false, None, false),
            MusicSituation::End
        );
        assert_eq!(
            situational_music(Dimension::End, GameMode::Survival, true, true, true, Some("music.x"), true),
            MusicSituation::EndBoss
        );
        // Sous l'eau uniquement dans un biome du tag `plays_underwater_music`
        // (ou si la piste d'eau est déjà en cours, comme Vanilla).
        assert_eq!(
            situational_music(Dimension::Overworld, GameMode::Survival, true, true, false, None, false),
            MusicSituation::UnderWater
        );
        assert_eq!(
            situational_music(Dimension::Overworld, GameMode::Survival, true, false, false, None, false),
            MusicSituation::Game
        );
        assert_eq!(
            situational_music(Dimension::Overworld, GameMode::Survival, false, false, true, None, false),
            MusicSituation::UnderWater
        );
        // Créatif hors Nether → Musics.CREATIVE, même en biome à musique.
        assert_eq!(
            situational_music(
                Dimension::Overworld,
                GameMode::Creative,
                false,
                false,
                false,
                Some("music.overworld.badlands"),
                false
            ),
            MusicSituation::Creative
        );
        // Nether en créatif : musique de biome (`Basalt Deltas`…).
        assert_eq!(
            situational_music(
                Dimension::Nether,
                GameMode::Creative,
                false,
                false,
                false,
                Some("music.nether.crimson_forest"),
                false
            ),
            MusicSituation::Biome("music.nether.crimson_forest")
        );
        // Biome avec musique → `Biome(event)` ; sinon `Musics.GAME`.
        assert_eq!(
            situational_music(
                Dimension::Overworld,
                GameMode::Survival,
                false,
                false,
                false,
                Some("music.overworld.badlands"),
                false
            ),
            MusicSituation::Biome("music.overworld.badlands")
        );
        assert_eq!(
            situational_music(Dimension::Overworld, GameMode::Survival, false, false, false, None, false),
            MusicSituation::Game
        );
    }
}

#[cfg(test)]
mod spawner_display_tests {
    use super::build_spawner_display_entities;
    use crate::entity::registry::MobKind;
    use crate::render::entity::ModelKind;
    use crate::world::block_entity as wb;

    /// `SpawnerRenderer.render` : l'entité affichée est bien créée avec la
    /// transformation Vanilla `T(bloc) · T(0.5,0,0.5) · T(0,0.4,0) · Ry ·
    /// T(0,-0.2,0) · Rx(-30°) · S(0.53125 / max(w,h))` et la lumière du bloc.
    #[test]
    fn entite_affichee_du_spawner_transformation_vanilla() {
        let pos = (9100, 64, 9100);
        wb::forget(pos);
        wb::spawner::remove_client_spin(pos);
        let mut state = wb::SpawnerState::default();
        state.set_entity(MobKind::Zombie);
        wb::store(pos, wb::BlockEntity::Spawner(state));
        let near = Some([pos.0 as f64 + 0.5, pos.1 as f64 + 0.5, pos.2 as f64 + 0.5]);
        assert!(wb::spawner::client_tick_all(near).contains(&pos));

        let out = build_spawner_display_entities(1.0, None);
        let (data, visual) = out
            .iter()
            .find(|(d, v)| {
                d.model == ModelKind::Zombie
                    && v.render_transform.is_some_and(|m| {
                        let p = m * cgmath::Vector4::new(0.0, 0.0, 0.0, 1.0);
                        (p.x - (pos.0 as f32 + 0.5)).abs() < 1e-4
                            && (p.y - (pos.1 as f32 + 0.2)).abs() < 1e-4
                            && (p.z - (pos.2 as f32 + 0.5)).abs() < 1e-4
                    })
            })
            .expect("entité affichée du spawner");
        assert_eq!(data.scale, 1.0);
        assert_eq!(data.renderer_scale, [1.0, 1.0, 1.0]);
        assert_eq!(
            visual.light,
            Some(crate::world::chunk::light::FULL_SKY),
            "sans monde : plein ciel"
        );
        // Zombie : largeur 0,6, hauteur 1,95 → f = 0,53125 / 1,95.
        let m = visual.render_transform.unwrap();
        let f = 0.53125 / 1.95;
        assert!((m.x.x.hypot(m.x.y).hypot(m.x.z) - f).abs() < 1e-4);
        // Inclinaison -30° : la colonne Y est tournée vers le bas/arrière.
        assert!(m.y.y > 0.0 && m.y.y < 1.0);

        // Retrait du bloc : plus aucune entité affichée pour cette position.
        wb::forget(pos);
        wb::spawner::remove_client_spin(pos);
    }
}

#[cfg(test)]
mod block_entity_batch_lookup_tests {
    use crate::world::chunk::CHUNK_SIZE_Y;
    use crate::world::world::World;

    /// La lecture groupée des block entities donne exactement le même résultat
    /// que l'accesseur unitaire, y compris hors hauteur et chunk absent.
    #[test]
    fn batch_lookup_identique_au_lookup_unitaire() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = World::with_seed(17);
        for (cx, cz) in [(0, 0), (1, 0), (0, 1)] {
            world.get_or_create_chunk(cx, cz);
        }
        let positions: Vec<(i32, i32, i32)> = vec![
            (0, 64, 0),
            (8, 70, 8),
            (16 + 3, 80, 5),
            (2, 90, 16 + 7),
            (31, 0, 31),
            (4, -1, 4),
            (4, CHUNK_SIZE_Y as i32, 4),
            (100, 64, 100),
        ];
        let batch = world.block_state_light_world_batch(&positions);
        assert_eq!(batch.len(), positions.len());
        for (i, &(x, y, z)) in positions.iter().enumerate() {
            assert_eq!(batch[i], world.block_state_light_world(x, y, z), "pos {x},{y},{z}");
        }
        assert!(world.block_state_light_world_batch(&[]).is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 2048 lectures bloc+état+lumière
    /// réparties sur 4×4 chunks — boucle unitaire (1 verrou/hachage par
    /// position) vs lot groupé par chunk (1 verrou par chunk).
    /// `cargo test --bin minecraft_rs --profile test bench_be_lookup_batch -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_be_lookup_batch() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = World::with_seed(23);
        for cx in 0..4 {
            for cz in 0..4 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        let positions: Vec<(i32, i32, i32)> = (0..2048)
            .map(|i| {
                (
                    (i % 64) as i32,
                    40 + ((i / 64) % 40) as i32,
                    ((i * 7) % 64) as i32,
                )
            })
            .collect();
        let rounds = 100usize;
        let mut acc = 0usize;
        let mut best_sep = f64::MAX;
        let mut best_batch = f64::MAX;
        let mut out = Vec::new();
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for _ in 0..rounds {
                for &(x, y, z) in &positions {
                    let (b, st, li) = world.block_state_light_world(x, y, z);
                    acc += b as usize + st as usize + li as usize;
                }
            }
            best_sep = best_sep.min(t.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
            let t = std::time::Instant::now();
            for _ in 0..rounds {
                world.block_state_light_world_batch_into(&positions, &mut out);
                for &(b, st, li) in &out {
                    acc += b as usize + st as usize + li as usize;
                }
            }
            best_batch = best_batch.min(t.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
        }
        println!(
            "[BE-BATCH] 2048 lectures : unitaire {best_sep:.3} ms, groupé {best_batch:.3} ms (×{:.1}, acc={acc})",
            best_sep / best_batch.max(1e-6)
        );
        assert!(best_batch < best_sep);
    }
    /// Le menu d'accueil et l'onboarding ne soumettent aucune entité/objet du
    /// monde au renderer : les entités du monde précédent ne peuvent plus y
    /// apparaître, seul le panorama est dessiné.
    #[test]
    fn menu_doit_masquer_les_couches_du_monde() {
        use super::game_shows_world_layers;
        use crate::GameState;
        assert!(!game_shows_world_layers(GameState::MainMenu));
        assert!(!game_shows_world_layers(GameState::Onboarding));
        for state in [
            GameState::Playing,
            GameState::Inventory,
            GameState::Crafting,
            GameState::Furnace,
            GameState::Paused,
        ] {
            assert!(game_shows_world_layers(state), "état {state:?}");
        }
    }

}
