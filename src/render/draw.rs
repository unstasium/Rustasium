// render/draw.rs - Buffers de chunks, depth texture, état et uniforms du Renderer
use super::{ChunkRenderData, ChunkSync, Renderer};
use crate::render::models::{
    build_item_vertices, build_item_vertices_lit, create_hand_item_mesh, create_hand_mesh,
};
use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use crate::world::mesher::{GreedyMesh, GreedyMesher, GreedyVertex};
use crate::world::world::{NeighborBorders, SectionKey, SectionValueMap, World};
use cgmath::Matrix4;
use std::collections::HashMap;
use std::hash::BuildHasher;
use wgpu::util::DeviceExt;

/// Plage verticale de l'AABB d'un chunk. Le monde vanilla s'étend de -64 à 319
/// (base -64, CHUNK_SIZE_Y blocs), mais le mesher émet ses sommets avec un `y`
/// local 0-based (0..384) : on prend l'union [-64, 384] pour être strictement
/// conservateur et ne jamais rejeter un chunk contenant de la géométrie visible.
const WORLD_MIN_Y: f32 = -64.0;
const WORLD_MAX_Y: f32 = CHUNK_SIZE_Y as f32;

/// Les 6 plans du frustum extraits de la matrice view-projection
/// (méthode Gribb-Hartmann). Convention : un point est à l'intérieur si
/// `dot(plan, point) >= 0` pour les 6 plans ; normaux normalisés.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frustum {
    planes: [[f32; 4]; 6],
}

impl Frustum {
    /// Extrait les plans depuis `mvp` (stockage colonne-major : `mvp[colonne][ligne]`).
    /// wgpu utilise une profondeur clip dans [0, w] → plan proche = ligne 2.
    pub(crate) fn from_mvp(mvp: &[[f32; 4]; 4]) -> Self {
        // Lignes de la matrice.
        let row = |i: usize| [mvp[0][i], mvp[1][i], mvp[2][i], mvp[3][i]];
        let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
        let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
        let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];

        let mut planes = [
            add(r3, r0), // gauche   : x_clip >= -w
            sub(r3, r0), // droite   : x_clip <=  w
            add(r3, r1), // bas      : y_clip >= -w
            sub(r3, r1), // haut     : y_clip <=  w
            r2,          // proche   : z_clip >= 0 (profondeur [0, 1])
            sub(r3, r2), // lointain : z_clip <=  w
        ];
        // Normaliser pour que `d` soit une distance signée en unités monde.
        for p in &mut planes {
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            if len > 1e-6 {
                for v in p.iter_mut() {
                    *v /= len;
                }
            }
        }
        Self { planes }
    }

    /// Vrai si l'AABB `[min, max]` intersecte le frustum (test centre + rayon).
    /// Conservateur : jamais de faux négatif (un AABB partiellement visible passe).
    pub(crate) fn intersects_aabb(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        let c = [
            (min[0] + max[0]) * 0.5,
            (min[1] + max[1]) * 0.5,
            (min[2] + max[2]) * 0.5,
        ];
        let e = [
            (max[0] - min[0]) * 0.5,
            (max[1] - min[1]) * 0.5,
            (max[2] - min[2]) * 0.5,
        ];
        for p in &self.planes {
            let dist = p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3];
            let radius = p[0].abs() * e[0] + p[1].abs() * e[1] + p[2].abs() * e[2];
            if dist + radius < 0.0 {
                return false; // entièrement derrière ce plan
            }
        }
        true
    }

    /// Vrai si la sphère `(center, radius)` intersecte le frustum. Utilisé pour
    /// le culling des entités / block entities (test sphère/plan conservateur :
    /// jamais de faux négatif pour une sphère englobant la géométrie).
    pub(crate) fn intersects_sphere(&self, center: [f32; 3], radius: f32) -> bool {
        for p in &self.planes {
            let dist = p[0] * center[0] + p[1] * center[1] + p[2] * center[2] + p[3];
            if dist + radius < 0.0 {
                return false;
            }
        }
        true
    }
}

/// Distance au carré (XZ) entre le centre d'un chunk et la caméra.
#[inline]
fn chunk_cam_dist2(chunk_pos: SectionKey, cam: [f32; 3]) -> f32 {
    let cx = chunk_pos.cx as f32 * CHUNK_SIZE_X as f32 + CHUNK_SIZE_X as f32 * 0.5;
    let cz = chunk_pos.cz as f32 * CHUNK_SIZE_Z as f32 + CHUNK_SIZE_Z as f32 * 0.5;
    let dx = cx - cam[0];
    let dz = cz - cam[2];
    dx * dx + dz * dz
}

/// Chunk (coordonnées chunk) contenant la caméra : sert de clé au cache de
/// l'ordre de dessin (il ne change qu'en traversant une frontière de chunk).
#[inline]
fn chunk_center_of(cam: [f32; 3]) -> (i32, i32) {
    (
        (cam[0] / CHUNK_SIZE_X as f32).floor() as i32,
        (cam[2] / CHUNK_SIZE_Z as f32).floor() as i32,
    )
}

/// Budget d'upload GPU par frame : borne le nombre de chunks et les octets
/// envoyés. Le reliquat reste en file (`Renderer::pending_uploads`) et est
/// traité aux frames suivantes : une vague de streaming ne bloque plus une
/// frame sur des centaines de créations de buffers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct UploadBudget {
    pub max_chunks: usize,
    pub max_bytes: u64,
    /// Budget **temps** : au-delà, la passe s'arrête et le reliquat attend la
    /// frame suivante. Une frame de streaming reste ainsi bornée (~4 ms) au
    /// lieu de dépasser 30 ms en enchaînant des milliers d'uploads.
    pub max_ms: u32,
}

/// Budget par défaut : 24 chunks, 4 Mio ou 2 ms par frame (le premier chunk
/// est toujours accepté, même s'il dépasse à lui seul un des budgets : sinon
/// la file ne progresserait jamais). Le temps borne réellement la frame ; les
/// octets et le nombre de chunks bornent la mémoire et la taille du staging.
///
/// Le reliquat reste dans `pending_uploads` (aucune perte). Passer de 16
/// sections / 1 ms à 24 / 2 ms double le débit d'upload lors d'un déplacement
/// rapide (une rangée de chunks = ~150 sections) tout en restant borné à 2 ms
/// sur une frame de 6,9 ms (144 Hz) ; au-delà, 4 ms + streaming faisait
/// tomber le jeu à 30–60 FPS.
pub(crate) const DEFAULT_UPLOAD_BUDGET: UploadBudget = UploadBudget {
    max_chunks: 24,
    max_bytes: 4 * 1024 * 1024,
    max_ms: 2,
};

impl UploadBudget {
    /// `chosen` chunks (et `bytes` octets) déjà acceptés cette frame : le
    /// suivant (`next_bytes`) passe-t-il encore côté compte/octets ?
    pub(crate) fn allows(&self, chosen: usize, bytes: u64, next_bytes: u64) -> bool {
        if chosen >= self.max_chunks {
            return false;
        }
        // Toujours faire progresser la file, même si un chunk exceptionnel
        // dépasse le budget à lui seul (sinon il ne serait jamais uploadé).
        chosen == 0 || bytes.saturating_add(next_bytes) <= self.max_bytes
    }

    /// Variante avec budget **temps** : `elapsed` est le temps déjà consommé
    /// par la passe d'upload courante. Le premier chunk est toujours accepté
    /// (progression garantie), les suivants seulement si le temps restant le
    /// permet.
    pub(crate) fn allows_at(
        &self,
        chosen: usize,
        bytes: u64,
        next_bytes: u64,
        elapsed: std::time::Duration,
    ) -> bool {
        if !self.allows(chosen, bytes, next_bytes) {
            return false;
        }
        chosen == 0 || elapsed.as_millis() < self.max_ms as u128
    }
}

/// Cache de l'ordre de dessin (chunks triés du plus loin au plus proche).
///
/// Le tri par distance est le coût dominant du culling à grande distance de
/// rendu. On ne le refait que lorsque `chunk_data` change (révision) ou que la
/// caméra traverse une frontière de chunk ; le filtrage distance/brouillard et
/// le test de frustum restent faits chaque frame (ils dépendent de
/// l'orientation de la caméra).
#[derive(Default, Debug)]
pub(crate) struct ChunkOrderCache {
    order: Vec<usize>,
    revision: u64,
    center: (i32, i32),
    built: bool,
    rebuilds: u64,
}

impl ChunkOrderCache {
    pub(crate) fn order(&self) -> &[usize] {
        &self.order
    }

    /// Nombre de reconstructions depuis la création (diagnostic PERF).
    pub(crate) fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// Reconstruit l'ordre si la révision de `chunk_data` ou le chunk de la
    /// caméra a changé. Retourne `true` si un tri a eu lieu.
    pub(crate) fn ensure<F>(
        &mut self,
        revision: u64,
        cam: [f32; 3],
        count: usize,
        position: F,
    ) -> bool
    where
        F: Fn(usize) -> SectionKey,
    {
        let center = chunk_center_of(cam);
        if self.built && self.revision == revision && self.center == center {
            return false;
        }
        self.order.clear();
        self.order.extend(0..count);
        self.order.sort_unstable_by(|&a, &b| {
            let da = chunk_cam_dist2(position(a), cam);
            let db = chunk_cam_dist2(position(b), cam);
            // Arrière → avant (transparence correcte, remplissage opaque).
            db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
        });
        self.revision = revision;
        self.center = center;
        self.built = true;
        self.rebuilds += 1;
        true
    }
}

/// Retire `list[index]` par `swap_remove` et met à jour `map` (`clé → index`) :
/// l'élément déplacé depuis la fin récupère sa nouvelle position en O(1).
pub(crate) fn indexed_swap_remove<T>(
    list: &mut Vec<T>,
    map: &mut SectionValueMap<usize>,
    index: usize,
    key_of: impl Fn(&T) -> SectionKey,
) -> T {
    let last = list.len() - 1;
    let removed = list.swap_remove(index);
    map.remove(&key_of(&removed));
    if index != last {
        let moved_key = key_of(&list[index]);
        map.insert(moved_key, index);
    }
    removed
}

/// Variante indexée de [`push_restoring_index`] : réinsère `data` à l'index
/// laissé libre par un `apply_swap_remove` juste avant (ou en fin si `None`)
/// et met à jour `map` pour la nouvelle clé et l'élément éventuellement déplacé.
pub(crate) fn indexed_push_restoring<T>(
    list: &mut Vec<T>,
    map: &mut SectionValueMap<usize>,
    index: Option<usize>,
    data: T,
    key_of: impl Fn(&T) -> SectionKey,
) -> bool {
    let key = key_of(&data);
    match index {
        Some(i) => {
            let last = list.len();
            list.push(data);
            if i != last {
                let moved_key = key_of(&list[i]);
                list.swap(i, last);
                map.insert(moved_key, last);
                map.insert(key, i);
            } else {
                map.insert(key, last);
            }
            false
        }
        None => {
            let i = list.len();
            list.push(data);
            map.insert(key, i);
            true
        }
    }
}

/// Bornes verticales exactes d'un mesh (coordonnées `y` des sommets, 0-based
/// comme le mesher). Repli sur la plage monde complète si le mesh est vide.
pub(crate) fn mesh_y_bounds(mesh: &GreedyMesh) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for vertex in mesh
        .opaque_vertices
        .iter()
        .chain(mesh.cutout_vertices.iter())
        .chain(mesh.transparent_vertices.iter())
    {
        let y = vertex.world_position(mesh.origin)[1];
        if y < min {
            min = y;
        }
        if y > max {
            max = y;
        }
    }
    if min.is_finite() && max.is_finite() {
        (min, max)
    } else {
        (WORLD_MIN_Y, WORLD_MAX_Y)
    }
}

/// Vrai si le chunk possède au moins une géométrie à dessiner (opaque ou
/// transparente). Un chunk de pur air (mesh vide) est ignoré par le culling.
#[inline]
pub(crate) fn chunk_has_geometry(
    opaque_index_count: u32,
    cutout_index_count: u32,
    transparent_index_count: u32,
) -> bool {
    opaque_index_count > 0 || cutout_index_count > 0 || transparent_index_count > 0
}

/// AABB monde d'un chunk, bornée verticalement aux sommets réellement présents.
pub(crate) fn chunk_world_aabb(
    chunk_pos: SectionKey,
    y_min: f32,
    y_max: f32,
) -> ([f32; 3], [f32; 3]) {
    let min = [
        chunk_pos.cx as f32 * CHUNK_SIZE_X as f32,
        y_min.max(WORLD_MIN_Y),
        chunk_pos.cz as f32 * CHUNK_SIZE_Z as f32,
    ];
    let max = [
        min[0] + CHUNK_SIZE_X as f32,
        y_max.min(WORLD_MAX_Y).max(min[1]),
        min[2] + CHUNK_SIZE_Z as f32,
    ];
    (min, max)
}

/// Vrai si l'AABB est entièrement au-delà de la fin du brouillard linéaire :
/// tous ses fragments auraient un facteur de brouillard = 1 (invisible).
pub(crate) fn chunk_culled_by_distance(
    min: [f32; 3],
    max: [f32; 3],
    cam: [f32; 3],
    fog_end: f32,
) -> bool {
    let dx = (min[0] - cam[0]).max(0.0).max(cam[0] - max[0]);
    let dy = (min[1] - cam[1]).max(0.0).max(cam[1] - max[1]);
    let dz = (min[2] - cam[2]).max(0.0).max(cam[2] - max[2]);
    dx * dx + dy * dy + dz * dz > fog_end * fog_end
}

/// Rayon conservateur englobant la géométrie d'une entité articulée (blocs).
///
/// Les modèles Vanilla les plus grands (dragon de l'End, wither, ravager) et
/// leurs animations restent largement sous ce rayon : aucune entité visible ne
/// peut être rejetée par erreur (le culling doit rester **sans changement
/// visuel**). Un rayon plus serré demanderait la boîte englobante du modèle
/// posé, recalculée à chaque animation — inutile ici.
pub(crate) const ENTITY_CULL_RADIUS: f32 = 16.0;

/// Vrai si une entité (sphère `center`/`radius`) peut être rejetée : hors
/// frustum, ou entièrement au-delà de la fin du brouillard linéaire. `fog_cut`
/// est faux pour le brouillard exponentiel (sous l'eau), qui n'atteint jamais 1.
pub(crate) fn sphere_culled(
    frustum: Option<&Frustum>,
    center: [f32; 3],
    radius: f32,
    cam: [f32; 3],
    fog_end: f32,
    fog_cut: bool,
) -> bool {
    if fog_cut {
        let dx = center[0] - cam[0];
        let dy = center[1] - cam[1];
        let dz = center[2] - cam[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt() - radius;
        if dist > fog_end {
            return true;
        }
    }
    match frustum {
        Some(frustum) => !frustum.intersects_sphere(center, radius),
        None => false,
    }
}

/// Rayon englobant d'une block entity (blocs), d'après son type : un faisceau
/// de beacon peut monter haut, les autres modèles tiennent dans ~2 blocs.
pub(crate) fn block_entity_cull_radius(kind: &crate::render::block_entity::BlockEntityKind) -> f32 {
    use crate::render::block_entity::BlockEntityKind;
    match kind {
        BlockEntityKind::Beacon { beam_height, .. } => 2.0 + beam_height.max(0.0),
        BlockEntityKind::EndGateway { .. } | BlockEntityKind::EndPortal { .. } => 8.0,
        _ => 3.0,
    }
}

/// Fusionne des plages d'indices `(premier, nombre)` triées par premier index.
///
/// Toutes les plages vivent dans **le même index buffer** (arène) : quand deux
/// plages sont adjacentes (`a.first + a.count == b.first`), un seul
/// `draw_indexed` couvre les deux. Depuis les indices `u16` **locaux à la
/// section**, la fusion n'est plus utilisée pour l'opaque (chaque section a son
/// `base_vertex` et son origine) ; la fonction reste testée et utilisable pour
/// des plages de même base. Les plages vides sont ignorées.
pub(crate) fn merge_index_ranges(ranges: &mut Vec<(u32, u32)>) {
    ranges.retain(|&(_, count)| count > 0);
    ranges.sort_unstable_by_key(|&(first, _)| first);
    let mut out = 0usize;
    for i in 1..ranges.len() {
        let (first, count) = ranges[i];
        let (prev_first, prev_count) = ranges[out];
        if prev_first.saturating_add(prev_count) == first {
            ranges[out] = (prev_first, prev_count + count);
        } else {
            out += 1;
            ranges[out] = (first, count);
        }
    }
    ranges.truncate(out + usize::from(!ranges.is_empty()));
}

/// Résultat de la création des buffers GPU d'un chunk.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum UploadOutcome {
    /// Buffers créés (mesh non vide).
    Uploaded,
    /// Mesh CPU présent mais **vide** (`vertex_count == 0`) : un chunk sans
    /// géométrie est légitime — rien à uploader et rien à redemander
    /// (re-demander ferait boucler le maillage).
    Empty,
    /// Mesh CPU **absent** (libéré après upload, ou jamais produit) : un
    /// maillage doit être (re)demandé (`ChunkSync::needs_mesh`).
    MissingCpu,
}

/// Ce qu'il y a à faire du mesh CPU d'un chunk (pur, testable sans GPU).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum UploadDecision {
    /// Mesh présent et non vide → créer les buffers.
    Upload,
    /// Rien à faire (mesh **vide** : chunk sans géométrie ; verrou empoisonné :
    /// exceptionnel — ne pas boucler sur un re-maillage inutile).
    SkipEmpty,
    /// Mesh absent → re-demander un maillage.
    NeedsMesh,
}

/// Décide du sort d'un chunk à (re)uploader, d'après l'état de son mesh CPU.
///
/// Un chunk **jamais maillé** (`meshes` sans la clé) ou dont le mesh a été
/// **libéré** (`Some(None)`, cf. `World::release_cpu_mesh`) demande un
/// re-maillage ; un mesh **vide** est un état stable (pas de boucle).
pub(crate) fn upload_decision(world: &World, key: SectionKey) -> UploadDecision {
    let Some(mesh_arc) = world.section_meshes.get(&key) else {
        return UploadDecision::NeedsMesh;
    };
    match mesh_arc.lock() {
        Ok(guard) => match guard.as_ref() {
            None => UploadDecision::NeedsMesh,
            Some(mesh) if mesh.vertex_count == 0 => UploadDecision::SkipEmpty,
            Some(_) => UploadDecision::Upload,
        },
        Err(_) => UploadDecision::SkipEmpty,
    }
}

/// Indices d'un sous-mesh prêts pour l'upload.
pub(crate) enum PackedIndices<'a> {
    /// Tous les indices tiennent sur 16 bits : 2 octets par indice.
    U16(Vec<u16>),
    /// Repli 32 bits (chunk exceptionnel : plus de 65 536 sommets).
    U32(&'a [u32]),
}

impl PackedIndices<'_> {
    /// Format wgpu correspondant, à passer à `set_index_buffer`.
    pub(crate) fn format(&self) -> wgpu::IndexFormat {
        match self {
            PackedIndices::U16(_) => wgpu::IndexFormat::Uint16,
            PackedIndices::U32(_) => wgpu::IndexFormat::Uint32,
        }
    }

    /// Octets à copier dans l'index buffer.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        match self {
            PackedIndices::U16(v) => bytemuck::cast_slice(v),
            PackedIndices::U32(v) => bytemuck::cast_slice(v),
        }
    }

    /// Nombre d'indices.
    pub(crate) fn len(&self) -> usize {
        match self {
            PackedIndices::U16(v) => v.len(),
            PackedIndices::U32(v) => v.len(),
        }
    }
}

/// Nombre de sommets au-delà duquel les indices passent en 32 bits : l'indice
/// maximal vaut `vertex_count - 1`, donc `vertex_count <= u16::MAX + 1` tient
/// exactement sur 16 bits.
pub(crate) const U16_VERTEX_LIMIT: usize = u16::MAX as usize + 1;

/// Une plage de `draw_indexed` de la géométrie opaque d'une section.
///
/// Les indices uploadés dans l'arène sont toujours des `u16` **locaux à la
/// plage** : `base_vertex` est la position absolue (dans le vertex buffer de
/// l'arène) du premier sommet de la plage. Une section normale n'a qu'une
/// plage ; une section dépassant [`U16_VERTEX_LIMIT`] sommets est découpée en
/// plusieurs plages rebasées (cf. [`rebase_opaque_indices`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OpaqueDrawRange {
    /// Premier indice de la plage, relatif au début de l'allocation d'indices.
    pub first_index: u32,
    pub index_count: u32,
    /// Premier sommet de la plage dans l'arène (déjà additionné à la base de
    /// la section).
    pub base_vertex: i32,
}

/// Découpe et rebase les indices opaques d'une section pour qu'ils tiennent
/// tous sur 16 bits, **sans jamais dépasser la limite u16** même quand la
/// section compte plus de 65 536 sommets.
///
/// Choix de repli : plutôt que d'ajouter un second pipeline/index buffer u32
/// pour les rares sections pathologiques, on conserve l'arène unique et les
/// draws indirects. Les triangles sont regroupés en fenêtres de sommets dont
/// l'amplitude (`max - min`) tient sur 16 bits ; chaque fenêtre devient une
/// plage de draw avec son propre `base_vertex`. Les indices restent donc des
/// `u16` locaux, et la somme des `index_count` couvre exactement la liste
/// d'origine.
///
/// Invariant mesher : les 4 sommets d'un quad sont émis consécutivement, donc
/// l'amplitude d'un triangle est toujours <= 3 et ne franchit jamais une
/// fenêtre. Le `debug_assert` ci-dessous documente cette hypothèse (il ne peut
/// être déclenché par un mesh du mesher, seulement par un mesh synthétique
/// volontairement mal formé).
pub(crate) fn rebase_opaque_indices(
    indices: &[u32],
    section_base_vertex: i32,
    rebased: &mut Vec<u16>,
    ranges: &mut Vec<OpaqueDrawRange>,
) {
    rebased.clear();
    ranges.clear();
    debug_assert_eq!(
        indices.len() % 3,
        0,
        "la liste d'indices opaque doit être un multiple de 3 (triangles)"
    );

    let mut tri = 0usize;
    while tri + 3 <= indices.len() {
        let group_first = tri;
        let mut group_min = u32::MAX;
        let mut group_max = 0u32;
        while tri + 3 <= indices.len() {
            let t = &indices[tri..tri + 3];
            let t_min = t.iter().copied().min().unwrap();
            let t_max = t.iter().copied().max().unwrap();
            if tri == group_first {
                debug_assert!(
                    t_max - t_min <= u16::MAX as u32,
                    "triangle opaque s'étendant sur plus de 65 536 sommets (impossible via le mesher)"
                );
            } else if t_max.max(group_max) - t_min.min(group_min) > u16::MAX as u32 {
                // Ajouter ce triangle dépasserait la fenêtre u16 : nouvelle plage.
                break;
            }
            group_min = group_min.min(t_min);
            group_max = group_max.max(t_max);
            tri += 3;
        }

        let base = group_min;
        let first = rebased.len() as u32;
        for &index in &indices[group_first..tri] {
            debug_assert!(index >= base && index - base <= u16::MAX as u32);
            rebased.push((index - base) as u16);
        }
        ranges.push(OpaqueDrawRange {
            first_index: first,
            index_count: (tri - group_first) as u32,
            base_vertex: section_base_vertex + base as i32,
        });
    }
    // Un reliquat non multiple de 3 n'est possible qu'avec un mesh mal formé ;
    // il est ignoré en release (le debug_assert ci-dessus le signale en debug).
}

/// Convertit les indices `u32` du mesher vers le plus petit format accepté par
/// wgpu : `Uint16` quand `vertex_count <= U16_VERTEX_LIMIT` (la quasi-totalité
/// des chunks — les indices sont construits par sous-mesh, base 0), `Uint32`
/// sinon. Les valeurs d'indices sont identiques : seul l'index buffer est deux
/// fois plus petit (mémoire GPU, partagée avec la RAM sur iGPU).
pub(crate) fn pack_indices(indices: &[u32], vertex_count: usize) -> PackedIndices<'_> {
    if vertex_count <= U16_VERTEX_LIMIT {
        PackedIndices::U16(indices.iter().map(|&i| i as u16).collect())
    } else {
        PackedIndices::U32(indices)
    }
}

/// Statistiques de compactage des index des buffers GPU (diagnostic mémoire).
///
/// Les sous-meshs **transparents** passent par `pack_indices` ; les indices
/// opaques sont compactés en `u16` locaux à la section (2 o/indice) et la base
/// vertex est fournie au draw.
#[derive(Default, Debug, Clone, Copy)]
pub(crate) struct IndexPackingStats {
    /// Octets économisés par les index buffers `Uint16` (2 o/indice au lieu de 4).
    pub saved_bytes: u64,
    /// Nombre d'index buffers transparents uploadés en `Uint16`.
    pub u16_buffers: u64,
    /// Nombre d'index buffers transparents retombés en `Uint32`
    /// (chunk > 65 536 sommets).
    pub u32_buffers: u64,
}

/// Capacité réservée pour `bytes` utiles : marge de 25 % (+4 o) pour que les
/// petites modifications de bloc tiennent dans l'allocation existante et
/// soient réécrites **en place** (`queue.write_buffer`) au lieu de déplacer le
/// chunk dans l'arène.
pub(crate) fn arena_capacity_for(bytes: u64) -> u64 {
    let padded = bytes.saturating_add(bytes / 4).saturating_add(4);
    // Alignement 4 o : les allocations suivantes restent contiguës (fusion des
    // plages de dessin) et `write_buffer`/`set_index_buffer` sont valides.
    padded.div_ceil(4) * 4
}

/// Capacité d'une allocation d'**indices** : exacte (alignée sur 4 octets),
/// sans réserve. La réserve de [`arena_capacity_for`] créait des trous entre
/// les plages et empêchait `merge_index_ranges` de fusionner les draws.
pub(crate) fn arena_index_capacity_for(bytes: u64) -> u64 {
    bytes.div_ceil(4) * 4
}

/// Une allocation dans une arène GPU : `offset`/`capacity` en octets,
/// `used` = octets réellement écrits (les mises à jour en place peuvent
/// conserver une capacité plus grande, d'où la distinction).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ArenaAlloc {
    pub offset: u64,
    pub capacity: u64,
    pub used: u64,
}

impl ArenaAlloc {
    /// Cette allocation peut-elle accueillir `bytes` sans déplacement ?
    pub(crate) fn can_hold(&self, bytes: u64) -> bool {
        self.capacity >= bytes
    }

    /// Réutilise l'allocation pour `bytes` octets (même offset).
    pub(crate) fn reuse_for(self, bytes: u64) -> Self {
        Self {
            used: bytes,
            ..self
        }
    }
}

/// Allocateur d'arène à free-list (pur, testable sans GPU).
///
/// Politique : premier ajustement dans les plages libres (réutilisation après
/// déchargement de chunk), sinon ajout en fin de zone utilisée. La croissance
/// (nouveau buffer + copie GPU) est décidée par [`OpaqueArena`].
#[derive(Default, Debug, Clone)]
pub(crate) struct ArenaAllocator {
    capacity: u64,
    used: u64,
    /// Plages libres `(offset, len)`, triées et fusionnées.
    free: Vec<(u64, u64)>,
    reuses: u64,
}

impl ArenaAllocator {
    pub(crate) fn capacity(&self) -> u64 {
        self.capacity
    }

    pub(crate) fn used(&self) -> u64 {
        self.used
    }

    pub(crate) fn free_bytes(&self) -> u64 {
        self.free.iter().map(|&(_, len)| len).sum()
    }

    pub(crate) fn largest_free(&self) -> u64 {
        self.free.iter().map(|&(_, len)| len).max().unwrap_or(0)
    }

    /// Réutilisations d'une plage libre depuis la création (diagnostic).
    pub(crate) fn reuses(&self) -> u64 {
        self.reuses
    }

    /// Remet l'arène à zéro **sans changer sa capacité** (rechargement de monde :
    /// les buffers GPU restent alloués).
    pub(crate) fn reset(&mut self) {
        self.used = 0;
        self.free.clear();
    }

    pub(crate) fn set_capacity(&mut self, capacity: u64) {
        self.capacity = capacity;
    }

    /// Alloue `len` octets alignés sur `align`. `None` si la capacité ne suffit
    /// pas **et** qu'aucune plage libre ne convient (l'appelant agrandit).
    pub(crate) fn allocate(&mut self, len: u64, align: u64) -> Option<ArenaAlloc> {
        if len == 0 {
            return None;
        }
        let align = align.max(1);
        let align_up = |value: u64| value.div_ceil(align) * align;

        // Premier ajustement dans les plages libres.
        let mut chosen = None;
        for (index, &(offset, free_len)) in self.free.iter().enumerate() {
            let start = align_up(offset);
            let padding = start - offset;
            if free_len >= padding + len {
                chosen = Some((index, start, free_len));
                break;
            }
        }
        if let Some((index, start, free_len)) = chosen {
            let (offset, _) = self.free.remove(index);
            let end = offset + free_len;
            let alloc_end = start + len;
            if start > offset {
                self.insert_free(offset, start - offset);
            }
            if end > alloc_end {
                self.insert_free(alloc_end, end - alloc_end);
            }
            self.reuses += 1;
            return Some(ArenaAlloc {
                offset: start,
                capacity: len,
                used: len,
            });
        }

        // Ajout en fin de zone utilisée.
        let start = align_up(self.used);
        if start + len > self.capacity {
            return None;
        }
        self.used = start + len;
        Some(ArenaAlloc {
            offset: start,
            capacity: len,
            used: len,
        })
    }

    /// Libère une allocation (fusionnée avec ses voisines immédiates).
    pub(crate) fn free(&mut self, alloc: ArenaAlloc) {
        if alloc.capacity == 0 {
            return;
        }
        self.insert_free(alloc.offset, alloc.capacity);
    }

    fn insert_free(&mut self, offset: u64, len: u64) {
        if len == 0 {
            return;
        }
        let index = self.free.partition_point(|&(start, _)| start < offset);
        self.free.insert(index, (offset, len));
        // Fusion avec la plage précédente.
        if index > 0 {
            let (prev_start, prev_len) = self.free[index - 1];
            if prev_start + prev_len == offset {
                self.free[index - 1] = (prev_start, prev_len + len);
                self.free.remove(index);
            }
        }
        // Fusion avec la plage suivante.
        let index = self.free.partition_point(|&(start, _)| start <= offset);
        if index < self.free.len() {
            let (this_start, this_len) = self.free[index - 1];
            let (next_start, next_len) = self.free[index];
            if this_start + this_len == next_start {
                self.free[index - 1] = (this_start, this_len + next_len);
                self.free.remove(index);
            }
        }
    }

    /// Capacité nécessaire pour ajouter `len` octets en fin de zone utilisée.
    pub(crate) fn required_capacity(&self, len: u64, align: u64) -> u64 {
        let align = align.max(1);
        self.used.div_ceil(align) * align + len
    }
}

/// Arène GPU partagée par la géométrie **opaque** de tous les chunks.
///
/// Un seul vertex buffer + un seul index buffer, agrandis par doublement
/// (`next_power_of_two`) et copiés intégralement lors d'une croissance (rare :
/// le contenu existant est copié par `copy_buffer_to_buffer`). Les uploads
/// passent par le [`GpuStagingRing`] : les meshes d'une frame sont copiés dans
/// les pages du ring puis recopiés en bloc vers l'arène (`copy_buffer_to_buffer`),
/// au lieu d'un `queue.write_buffer` par sous-mesh.
pub(crate) struct OpaqueArena {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    vertices: ArenaAllocator,
    indices: ArenaAllocator,
    growths: u64,
}

/// Capacités initiales (octets) : petites pour ne pas gaspiller avant le
/// premier chunk, agrandies à la demande.
const OPAQUE_ARENA_INITIAL_VERTEX_BYTES: u64 = 1 << 20;
const OPAQUE_ARENA_INITIAL_INDEX_BYTES: u64 = 1 << 19;

impl OpaqueArena {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let vertex_buffer = Self::create_buffer(
            device,
            "Opaque Chunk Vertex Arena",
            OPAQUE_ARENA_INITIAL_VERTEX_BYTES,
            wgpu::BufferUsages::VERTEX,
        );
        let index_buffer = Self::create_buffer(
            device,
            "Opaque Chunk Index Arena",
            OPAQUE_ARENA_INITIAL_INDEX_BYTES,
            wgpu::BufferUsages::INDEX,
        );
        let mut vertices = ArenaAllocator::default();
        vertices.set_capacity(OPAQUE_ARENA_INITIAL_VERTEX_BYTES);
        let mut indices = ArenaAllocator::default();
        indices.set_capacity(OPAQUE_ARENA_INITIAL_INDEX_BYTES);
        Self {
            vertex_buffer,
            index_buffer,
            vertices,
            indices,
            growths: 0,
        }
    }

    fn create_buffer(
        device: &wgpu::Device,
        label: &str,
        size: u64,
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size.max(4),
            usage: usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    }

    pub(crate) fn vertex_buffer(&self) -> &wgpu::Buffer {
        &self.vertex_buffer
    }

    pub(crate) fn index_buffer(&self) -> &wgpu::Buffer {
        &self.index_buffer
    }

    /// Nombre d'agrandissements GPU (diagnostic PERF).
    pub(crate) fn growths(&self) -> u64 {
        self.growths
    }

    /// Octets utilisés / capacité (diagnostic PERF).
    pub(crate) fn bytes(&self) -> (u64, u64, u64, u64) {
        (
            self.vertices.used(),
            self.vertices.capacity(),
            self.indices.used(),
            self.indices.capacity(),
        )
    }

    /// Remet les allocateurs à zéro en conservant les buffers GPU.
    pub(crate) fn reset(&mut self) {
        self.vertices.reset();
        self.indices.reset();
    }

    pub(crate) fn free_vertex(&mut self, alloc: ArenaAlloc) {
        self.vertices.free(alloc);
    }

    pub(crate) fn free_index(&mut self, alloc: ArenaAlloc) {
        self.indices.free(alloc);
    }

    /// Réserve `len` octets de sommets (croît si nécessaire) ; l'écriture passe
    /// ensuite par le staging ring (`GpuStagingRing::stage`).
    fn alloc_vertex(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, len: u64) -> ArenaAlloc {
        // L'offset d'allocation doit rester un multiple exact de la taille du
        // sommet (16 o) : `base_vertex` en est déduit sans division perdue.
        let align = std::mem::size_of::<GreedyVertex>() as u64;
        loop {
            if let Some(alloc) = self.vertices.allocate(len, align) {
                return alloc;
            }
            let required = self.vertices.required_capacity(len, align);
            let capacity = required
                .max(self.vertices.capacity().saturating_mul(2))
                .next_power_of_two();
            self.grow_vertex(device, queue, capacity);
        }
    }

    fn alloc_index(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, len: u64) -> ArenaAlloc {
        loop {
            if let Some(alloc) = self.indices.allocate(len, 4) {
                return alloc;
            }
            let required = self.indices.required_capacity(len, 4);
            let capacity = required
                .max(self.indices.capacity().saturating_mul(2))
                .next_power_of_two();
            self.grow_index(device, queue, capacity);
        }
    }

    fn grow_vertex(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, capacity: u64) {
        let new_buffer = Self::create_buffer(
            device,
            "Opaque Chunk Vertex Arena (grown)",
            capacity,
            wgpu::BufferUsages::VERTEX,
        );
        Self::copy_growth(
            device,
            queue,
            &self.vertex_buffer,
            &new_buffer,
            self.vertices.used(),
        );
        self.vertex_buffer = new_buffer;
        self.vertices.set_capacity(capacity);
        self.growths += 1;
    }

    fn grow_index(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, capacity: u64) {
        let new_buffer = Self::create_buffer(
            device,
            "Opaque Chunk Index Arena (grown)",
            capacity,
            wgpu::BufferUsages::INDEX,
        );
        Self::copy_growth(
            device,
            queue,
            &self.index_buffer,
            &new_buffer,
            self.indices.used(),
        );
        self.index_buffer = new_buffer;
        self.indices.set_capacity(capacity);
        self.growths += 1;
    }

    /// Copie le contenu utilisé vers le nouveau buffer. Soumise **immédiatement**
    /// pour que les `write_buffer` des chunks de cette frame (appliqués au
    /// prochain submit) ne soient jamais écrasés par la copie.
    fn copy_growth(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        old: &wgpu::Buffer,
        new: &wgpu::Buffer,
        bytes: u64,
    ) {
        if bytes == 0 {
            return;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Opaque Arena Growth Copy"),
        });
        encoder.copy_buffer_to_buffer(old, 0, new, 0, bytes);
        queue.submit(std::iter::once(encoder.finish()));
    }
}

// ── Staging ring buffer (uploads groupés CPU → GPU) ──────────────────────────
//
// Les meshes d'une frame sont copiés dans un petit anneau de pages CPU
// persistantes ; au lieu d'un `queue.write_buffer` par sous-mesh (qui alloue
// une staging wgpu à chaque appel), on écrit **une page entière** en une seule
// fois puis on émet des `copy_buffer_to_buffer` vers l'arène/les buffers
// persistants. Le nombre d'appels CPU→wgpu passe de ~2 par chunk à ~1 par page.

/// Plage réservée dans une page du ring : page, offset et longueur en octets.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct StagingSpan {
    pub page: u32,
    pub offset: u64,
    pub len: u64,
}

/// Comptabilité **pure** du ring (testable sans GPU) : pages de taille fixe,
/// curseur séquentiel, réutilisation des pages d'une frame à l'autre.
#[derive(Debug)]
pub(crate) struct StagingRing {
    page_size: u64,
    pages: usize,
    cursor_page: usize,
    cursor_offset: u64,
    /// Octets utilisés dans chaque page pour la frame courante.
    page_used: Vec<u64>,
    wraps: u64,
    grows: u64,
}

impl StagingRing {
    pub(crate) fn new(page_size: u64, pages: usize) -> Self {
        let page_size = page_size.max(4);
        let pages = pages.max(1);
        Self {
            page_size,
            pages,
            cursor_page: 0,
            cursor_offset: 0,
            page_used: vec![0; pages],
            wraps: 0,
            grows: 0,
        }
    }

    pub(crate) fn page_size(&self) -> u64 {
        self.page_size
    }

    pub(crate) fn pages(&self) -> usize {
        self.pages
    }

    pub(crate) fn page_used(&self, page: usize) -> u64 {
        self.page_used.get(page).copied().unwrap_or(0)
    }

    /// Nombre de retours au début du ring (fin de la dernière page).
    pub(crate) fn wraps(&self) -> u64 {
        self.wraps
    }

    /// Nombre de pages ajoutées parce que la frame courante remplissait le ring.
    pub(crate) fn grows(&self) -> u64 {
        self.grows
    }

    /// Début d'une frame : le curseur revient au début, les pages redeviennent
    /// libres (leurs buffers GPU persistent, seul le contenu est réécrit).
    pub(crate) fn begin_frame(&mut self) {
        self.cursor_page = 0;
        self.cursor_offset = 0;
        self.page_used.fill(0);
    }

    /// Réserve `len` octets (≤ `page_size`) alignés sur `align`. Si la fin de
    /// page ne suffit pas, passe à la suivante ; après la dernière page, le
    /// curseur revient au début (wrap). Une page déjà utilisée par la frame
    /// courante n'est jamais écrasée : on ajoute alors une page.
    fn reserve(&mut self, len: u64, align: u64) -> StagingSpan {
        debug_assert!(len <= self.page_size);
        let align = align.max(1).min(self.page_size);
        loop {
            let start = self.cursor_offset.div_ceil(align) * align;
            if start + len <= self.page_size {
                self.page_used[self.cursor_page] = start + len;
                self.cursor_offset = start + len;
                return StagingSpan {
                    page: self.cursor_page as u32,
                    offset: start,
                    len,
                };
            }
            let mut next = self.cursor_page + 1;
            if next >= self.pages {
                next = 0;
                self.wraps += 1;
            }
            if self.page_used[next] > 0 {
                // Page encore occupée cette frame : croissance logique.
                next = self.pages;
                self.pages += 1;
                self.page_used.push(0);
                self.grows += 1;
            }
            self.cursor_page = next;
            self.cursor_offset = 0;
        }
    }
}

/// Découpe `len` octets en plages de page (`len` peut dépasser une page : un
/// mesh exceptionnel est alors copié en plusieurs `copy_buffer_to_buffer`).
pub(crate) fn stage_spans(
    ring: &mut StagingRing,
    len: u64,
    align: u64,
    out: &mut Vec<StagingSpan>,
) {
    let mut remaining = len;
    while remaining > 0 {
        let take = remaining.min(ring.page_size());
        let span = ring.reserve(take, align);
        out.push(span);
        remaining -= take;
    }
}

/// Destination d'une copie staging → GPU. Les cibles d'arène sont résolues au
/// flush (l'arène peut avoir grandi pendant la frame : les offsets, eux, sont
/// stables, le contenu déjà écrit ayant été recopié).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum StagingTarget {
    ArenaVertex,
    ArenaIndex,
    /// Index dans `GpuStagingRing::buffer_targets` (buffers transparents).
    Buffer(u32),
}

/// Une copie staging → GPU (une plage d'une page vers une destination).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct StagedCopy {
    pub target: StagingTarget,
    pub dst_offset: u64,
    pub page: u32,
    pub src_offset: u64,
    pub len: u64,
}

/// Deux copies consécutives peuvent-elles être fusionnées en une seule
/// commande ? Même destination, même page, source et destination contiguës.
pub(crate) fn copies_contiguous(a: &StagedCopy, b: &StagedCopy) -> bool {
    a.target == b.target
        && a.page == b.page
        && a.src_offset + a.len == b.src_offset
        && a.dst_offset + a.len == b.dst_offset
}

/// Taille d'une page de staging : 4 Mio (bornée par `max_buffer_size`).
pub(crate) const STAGING_PAGE_BYTES: u64 = 4 * 1024 * 1024;
/// Pages allouées d'emblée (le ring peut grandir si la frame les remplit).
const STAGING_INITIAL_PAGES: usize = 2;

/// Ring buffer GPU persistant : pages `COPY_DST | COPY_SRC` réutilisées à
/// chaque frame, avec leur miroir CPU. `flush` écrit une page en un seul
/// `queue.write_buffer` puis soumet les copies groupées.
pub(crate) struct GpuStagingRing {
    ring: StagingRing,
    pages: Vec<wgpu::Buffer>,
    cpu: Vec<Vec<u8>>,
    copies: Vec<StagedCopy>,
    span_scratch: Vec<StagingSpan>,
    buffer_targets: Vec<std::sync::Arc<wgpu::Buffer>>,
    page_writes_last_flush: u64,
    copies_last_flush: u64,
    bytes_last_flush: u64,
}

impl GpuStagingRing {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let page_size = STAGING_PAGE_BYTES
            .min(device.limits().max_buffer_size)
            .max(4);
        Self {
            ring: StagingRing::new(page_size, STAGING_INITIAL_PAGES),
            pages: Vec::new(),
            cpu: Vec::new(),
            copies: Vec::new(),
            span_scratch: Vec::new(),
            buffer_targets: Vec::new(),
            page_writes_last_flush: 0,
            copies_last_flush: 0,
            bytes_last_flush: 0,
        }
    }

    pub(crate) fn page_size(&self) -> u64 {
        self.ring.page_size()
    }

    pub(crate) fn wraps(&self) -> u64 {
        self.ring.wraps()
    }

    pub(crate) fn page_writes_last_flush(&self) -> u64 {
        self.page_writes_last_flush
    }

    pub(crate) fn copies_last_flush(&self) -> u64 {
        self.copies_last_flush
    }

    pub(crate) fn bytes_last_flush(&self) -> u64 {
        self.bytes_last_flush
    }

    fn ensure_pages(&mut self, device: &wgpu::Device, count: usize) {
        while self.pages.len() < count {
            let size = self.ring.page_size().max(4);
            self.pages
                .push(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Chunk Upload Staging Page"),
                    size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }));
            self.cpu.push(vec![0u8; size as usize]);
        }
    }

    /// Déclare un buffer persistant (transparent) comme destination de staging.
    /// Le buffer doit rester vivant jusqu'au flush (il l'est via
    /// `ChunkRenderData`) ; l'index n'est valide que pour la frame courante.
    pub(crate) fn register_buffer(
        &mut self,
        buffer: std::sync::Arc<wgpu::Buffer>,
    ) -> StagingTarget {
        let index = self.buffer_targets.len() as u32;
        self.buffer_targets.push(buffer);
        StagingTarget::Buffer(index)
    }

    /// Copie `bytes` dans le ring pour une copie différée vers `dst_offset`.
    /// Les écritures CPU sont immédiates (mémoire du ring), le GPU ne voit
    /// qu'une page par flush.
    pub(crate) fn stage(
        &mut self,
        device: &wgpu::Device,
        target: StagingTarget,
        dst_offset: u64,
        bytes: &[u8],
    ) {
        if bytes.is_empty() {
            return;
        }
        // `copy_buffer_to_buffer` exige des tailles/offsets multiples de 4 :
        // on arrondit la copie (l'octet de bourrage n'est jamais dessiné) et
        // les capacités des buffers (arène, `next_power_of_two`) le permettent.
        let len = (bytes.len() as u64).div_ceil(4) * 4;
        let mut spans = std::mem::take(&mut self.span_scratch);
        spans.clear();
        stage_spans(&mut self.ring, len, 4, &mut spans);
        let max_page = spans.iter().map(|s| s.page).max().unwrap_or(0);
        self.ensure_pages(device, max_page as usize + 1);

        let mut written = 0usize;
        for span in spans.iter().copied() {
            let dst = &mut self.cpu[span.page as usize]
                [span.offset as usize..(span.offset + span.len) as usize];
            let n = (bytes.len() - written).min(span.len as usize);
            dst[..n].copy_from_slice(&bytes[written..written + n]);
            if n < dst.len() {
                dst[n..].fill(0);
            }
            self.copies.push(StagedCopy {
                target,
                // `written` est encore l'offset du début de cette tranche.
                dst_offset: dst_offset + written as u64,
                page: span.page,
                src_offset: span.offset,
                len: span.len,
            });
            written += n;
            if written >= bytes.len() {
                break;
            }
        }
        self.span_scratch = spans;
    }

    /// Écrit chaque page utilisée (un `queue.write_buffer` par page) puis
    /// soumet les copies fusionnées. Sans copie, ne soumet rien.
    pub(crate) fn flush(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        arena_vertex: &wgpu::Buffer,
        arena_index: &wgpu::Buffer,
    ) {
        self.page_writes_last_flush = 0;
        self.copies_last_flush = 0;
        self.bytes_last_flush = 0;
        if self.copies.is_empty() {
            self.buffer_targets.clear();
            self.ring.begin_frame();
            return;
        }

        // Une seule écriture CPU→GPU par page utilisée.
        for (page, buffer) in self.pages.iter().enumerate() {
            let used = self.ring.page_used(page) as usize;
            if used > 0 {
                queue.write_buffer(buffer, 0, &self.cpu[page][..used]);
                self.page_writes_last_flush += 1;
                self.bytes_last_flush += used as u64;
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Chunk Upload Staging Copy"),
        });
        let mut index = 0usize;
        while index < self.copies.len() {
            let first = self.copies[index];
            let mut len = first.len;
            let mut next = index + 1;
            while next < self.copies.len()
                && copies_contiguous(&self.copies[next - 1], &self.copies[next])
            {
                len += self.copies[next].len;
                next += 1;
            }
            let source = &self.pages[first.page as usize];
            let destination = match first.target {
                StagingTarget::ArenaVertex => arena_vertex,
                StagingTarget::ArenaIndex => arena_index,
                StagingTarget::Buffer(i) => &self.buffer_targets[i as usize],
            };
            encoder.copy_buffer_to_buffer(
                source,
                first.src_offset,
                destination,
                first.dst_offset,
                len,
            );
            self.copies_last_flush += 1;
            index = next;
        }
        queue.submit(std::iter::once(encoder.finish()));

        self.copies.clear();
        self.buffer_targets.clear();
        self.ring.begin_frame();
    }
}

/// Octets CPU du mesh d'un chunk (taille des buffers GPU qui vont être créés),
/// sans effectuer aucun upload. `None` si le mesh manque/est vide.
fn mesh_upload_bytes(world: &World, key: SectionKey) -> Option<u64> {
    let mesh_arc = world.section_meshes.get(&key)?;
    let guard = mesh_arc.lock().ok()?;
    let mesh = guard.as_ref()?;
    if mesh.vertex_count == 0 {
        return None;
    }
    Some(mesh.byte_size() as u64)
}

/// Uniformes de 112 octets attendus par `shader.wgsl` (et les shaders
/// d'entités qui partagent la même disposition) : MVP, brouillard linéaire,
/// caméra et lumière du jour.
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct SceneUniforms {
    pub mvp: [[f32; 4]; 4],
    pub fog_color: [f32; 4],
    pub fog_start: f32,
    pub fog_end: f32,
    pub fog_kind: u32,
    pub fog_param: f32,
    pub camera_pos: [f32; 3],
    pub day_light: f32,
}

impl Renderer {
    /// Reconstruit les buffers GPU des chunks maillés du monde **sous budget**.
    ///
    /// Réservé au démarrage (chargement initial / reprise d'un monde sauvegardé) :
    /// pendant le jeu, utiliser `sync_chunk_meshes` qui ne retouche que les
    /// chunks dont la révision de mesh a changé.
    ///
    /// Le rebuild initial **ne bloque plus** : toutes les clés maillées sont
    /// mises en file (`pending_uploads`) puis seules celles qui tiennent dans
    /// [`DEFAULT_UPLOAD_BUDGET`] (temps + octets + nombre) sont uploadées dans
    /// cet appel ; le reliquat est traité par les `sync_chunk_meshes` suivantes,
    /// sans trou visuel. Reçoit `&World` (appelants au démarrage, hors module) :
    /// les meshes CPU uploadés sont **empilés** pour libération
    /// (`pending_cpu_release`), effective à la prochaine `sync_chunk_meshes` ou
    /// immédiatement via [`Self::release_uploaded_cpu_meshes`] quand l'appelant a
    /// un `&mut World`. Les chunks dont le mesh CPU manque partent dans
    /// `ChunkSync::needs_mesh`.
    pub fn rebuild_chunk_meshes(&mut self, world: &World) -> ChunkSync {
        let upload_start = std::time::Instant::now();
        self.chunk_data.clear();
        self.chunk_index.clear();
        // Les buffers GPU de l'arène restent alloués : on remet seulement les
        // allocateurs à zéro (aucune allocation GPU pour un rechargement).
        self.opaque_arena.reset();
        self.visible_chunks.clear();
        self.sync_scratch.clear();
        self.pending_uploads.clear();
        self.upload_scratch.clear();
        self.chunk_data_revision = self.chunk_data_revision.wrapping_add(1);
        // Ordre trié : `chunk_data` déterministe (l'ordre HashMap variait d'un
        // run à l'autre) — le rendu est identique, tri par distance par frame.
        let mut keys: Vec<SectionKey> = world.section_mesh_revisions.keys().copied().collect();
        keys.sort_unstable();
        self.upload_scratch = keys;

        let mut sync = ChunkSync::default();
        let (chosen, bytes) = self.upload_candidates(world, &mut sync);
        self.flush_staging();
        self.uploads_last_frame = chosen;
        self.upload_bytes_last_frame = bytes;
        self.upload_ms_last_frame = upload_start.elapsed().as_secs_f32() * 1000.0;
        sync
    }

    /// Libère les meshes CPU des chunks uploadés depuis la dernière passe
    /// (dont ceux empilés par `rebuild_chunk_meshes`), **si leur révision n'a
    /// pas bougé** depuis l'upload (un mesh plus récent attend encore ses
    /// buffers GPU). Retourne les clés libérées. Les données CPU sont déjà
    /// copiées dans les buffers GPU (`create_buffer_init` copie immédiatement) :
    /// la libération est sûre.
    pub fn release_uploaded_cpu_meshes(&mut self, world: &mut World) -> Vec<SectionKey> {
        let pending = std::mem::take(&mut self.pending_cpu_release);
        let mut released = Vec::with_capacity(pending.len());
        for (key, revision) in pending {
            world.release_section_cpu_mesh_if_revision(key, revision);
            released.push(key);
        }
        released
    }

    /// Traite les candidats de `upload_scratch` sous [`DEFAULT_UPLOAD_BUDGET`]
    /// (temps mur, octets, nombre de chunks). Le reliquat retourne dans
    /// `pending_uploads` ; les meshes vides/absents sont traités hors budget
    /// (aucun travail GPU) pour ne pas retarder un re-maillage.
    ///
    /// Retourne `(chunks uploadés, octets de mesh uploadés)`.
    fn upload_candidates(&mut self, world: &World, sync: &mut ChunkSync) -> (usize, u64) {
        let start = std::time::Instant::now();
        let candidates = std::mem::take(&mut self.upload_scratch);
        let mut chosen = 0usize;
        let mut bytes = 0u64;
        for key in candidates.iter().copied() {
            // Les meshes vides/missing ne consomment aucun budget GPU : on les
            // traite tout de suite pour ne pas retarder un re-maillage.
            match upload_decision(world, key) {
                UploadDecision::NeedsMesh => {
                    sync.needs_mesh.push(key);
                    continue;
                }
                UploadDecision::SkipEmpty => {
                    // Mesh présent mais vide (tous les blocs retirés) : la
                    // nouvelle révision ne doit plus laisser l'ancienne
                    // géométrie affichée.
                    if self.remove_chunk_data(key) {
                        self.chunk_data_revision = self.chunk_data_revision.wrapping_add(1);
                        self.visible_chunks.clear();
                    }
                    continue;
                }
                UploadDecision::Upload => {}
            }
            let Some(size) = mesh_upload_bytes(world, key) else {
                // Le mesh a disparu entre la décision et la mesure : le plan
                // suivant le renverra dans `needs_mesh`.
                self.pending_uploads.push(key);
                continue;
            };
            if !DEFAULT_UPLOAD_BUDGET.allows_at(chosen, bytes, size, start.elapsed()) {
                self.pending_uploads.push(key);
                continue;
            }
            match self.upload_chunk_mesh(world, key) {
                UploadOutcome::Uploaded => {
                    chosen += 1;
                    bytes = bytes.saturating_add(size);
                    sync.uploaded.push(key);
                    let revision = world.section_mesh_revisions.get(&key).copied().unwrap_or(0);
                    self.pending_cpu_release.push((key, revision));
                }
                UploadOutcome::MissingCpu => sync.needs_mesh.push(key),
                UploadOutcome::Empty => {
                    // Le mesh est devenu vide entre la décision et l'upload :
                    // retirer l'ancienne version (même raison que SkipEmpty).
                    if self.remove_chunk_data(key) {
                        self.chunk_data_revision = self.chunk_data_revision.wrapping_add(1);
                        self.visible_chunks.clear();
                    }
                }
            }
        }
        // Réutilise le scratch (aucune allocation par frame).
        self.upload_scratch = candidates;
        self.upload_scratch.clear();
        (chosen, bytes)
    }

    /// Vide le staging ring vers l'arène opaque (une écriture par page + copies
    /// groupées). À appeler après toute passe qui a pu construire des meshes.
    fn flush_staging(&mut self) {
        self.staging.flush(
            &self.device,
            &self.queue,
            self.opaque_arena.vertex_buffer(),
            self.opaque_arena.index_buffer(),
        );
    }

    /// Synchronise les buffers GPU avec les meshes du monde, de façon incrémentale.
    ///
    /// - retire les chunks déchargés (clé absente de `world.chunks`) ou dont le
    ///   mesh a disparu (clé absente de `world.section_mesh_revisions`) ;
    /// - (re)crée les buffers uniquement pour les chunks dont la révision de
    ///   mesh diffère de celle actuellement uploadée, dans la limite du
    ///   [`DEFAULT_UPLOAD_BUDGET`] (**temps ~4 ms**, 8 Mio et 64 chunks par
    ///   frame) ; le reliquat attend dans `pending_uploads` sans créer de
    ///   buffers ;
    /// - une mise à jour différée conserve son ancienne version affichée
    ///   (aucun trou visuel), remplacée seulement au succès du nouvel upload ;
    /// - les chunks inchangés conservent leurs buffers → **aucun travail GPU**
    ///   quand rien n'a bougé, et **aucune allocation** par frame (le scratch
    ///   `sync_scratch` est réutilisé ; les vecteurs de `plan_chunk_sync` restent
    ///   vides tant qu'il n'y a rien à faire) ;
    /// - **libère le mesh CPU** de chaque chunk uploadé (`World::release_cpu_mesh`) :
    ///   il n'est jamais réutilisé (tout nouvel upload vient d'une nouvelle
    ///   révision) et doublerait sinon la mémoire du mesh déjà sur le GPU ;
    /// - un chunk dont la révision change mais dont le mesh CPU manque est
    ///   renvoyé dans `ChunkSync::needs_mesh` (l'appelant le re-maillera via
    ///   `World::prepare_remesh` + `AsyncMesher::request_mesh`) au lieu d'être
    ///   silencieusement laissé invisible.
    ///
    /// Coût CPU : O(nb chunks) sans la moindre commande GPU. Appelée à chaque
    /// frame en jeu (voir `app/frame.rs`).
    pub fn sync_chunk_meshes(&mut self, world: &mut World) -> ChunkSync {
        let upload_start = std::time::Instant::now();
        // Libère d'abord les meshes CPU des uploads d'une passe précédente
        // (typiquement le rebuild initial, qui n'a qu'un `&World`).
        self.release_uploaded_cpu_meshes(world);
        // Fast path : aucune nouvelle révision de section et file vide.
        if world.section_mesh_generation == self.last_section_mesh_generation
            && self.pending_uploads.is_empty()
        {
            self.uploads_last_frame = 0;
            self.upload_bytes_last_frame = 0;
            self.upload_ms_last_frame = upload_start.elapsed().as_secs_f32() * 1000.0;
            return ChunkSync::default();
        }
        self.last_section_mesh_generation = world.section_mesh_generation;
        self.uploads_last_frame = 0;
        self.upload_bytes_last_frame = 0;

        // Photo triée par clé des (clé, révision) actuellement uploadés.
        self.sync_scratch.clear();
        self.sync_scratch
            .extend(self.chunk_data.iter().map(|d| (d.chunk_pos, d.revision)));
        self.sync_scratch.sort_unstable_by_key(|&(key, _)| key);

        let mut add = std::mem::take(&mut self.sync_add);
        let mut update = std::mem::take(&mut self.sync_update);
        let mut remove = std::mem::take(&mut self.sync_remove);
        plan_chunk_sync_into(
            &world.section_mesh_revisions,
            &self.sync_scratch,
            &mut add,
            &mut update,
            &mut remove,
        );
        let removed_any = !remove.is_empty();

        // Retraits uniquement : les mises à jour gardent leur **ancienne**
        // version affichée tant que la nouvelle n'a pas été uploadée (le budget
        // peut différer l'upload de plusieurs frames : aucun trou visuel).
        if !remove.is_empty() {
            let before = self.chunk_data.len();
            for key in &remove {
                self.remove_chunk_data(*key);
            }
            if self.chunk_data.len() != before {
                self.chunk_data_revision = self.chunk_data_revision.wrapping_add(1);
            }
        }

        // File d'attente : on garde les clés encore maillées dont la révision
        // n'est pas déjà celle des buffers GPU. `sync_scratch` est trié par clé :
        // recherche binaire O(log C) au lieu d'un parcours de `chunk_data` par
        // clé en attente (O(P × C) : des dizaines de millions de comparaisons
        // lors d'un téléport avec des milliers de sections en file).
        self.pending_uploads.retain(|key| {
            !pending_upload_is_current(&self.sync_scratch, &world.section_mesh_revisions, key)
        });

        // Candidats de cette frame : le reliquat d'abord (FIFO), puis les
        // ajouts/mises à jour du plan (sans doublon). L'ensemble des clés déjà
        // mises en file évite le `contains` linéaire par candidat (O(n²) sur
        // une vague de streaming).
        self.upload_scratch.clear();
        self.upload_queued.clear();
        for key in self.pending_uploads.drain(..) {
            if self.upload_queued.insert(key) {
                self.upload_scratch.push(key);
            }
        }
        for key in add.drain(..).chain(update.drain(..)) {
            if self.upload_queued.insert(key) {
                self.upload_scratch.push(key);
            }
        }
        // Rend les tampons au renderer (capacité conservée d'une frame à
        // l'autre : aucune allocation pendant le streaming).
        self.sync_add = add;
        self.sync_update = update;
        self.sync_remove = remove;

        let mut sync = ChunkSync::default();
        let (chosen, bytes) = self.upload_candidates(world, &mut sync);
        // Les copies staging → arène/buffers persistants sont soumises en bloc.
        self.flush_staging();
        self.uploads_last_frame = chosen;
        self.upload_bytes_last_frame = bytes;

        // `chunk_data` a changé de taille/ordre : les indices de `visible_chunks`
        // (recalculés par `cull_chunks` au début de chaque rendu) sont périmés.
        if removed_any || !sync.uploaded.is_empty() || !self.pending_uploads.is_empty() {
            self.visible_chunks.clear();
        }

        // Les données sont dans le staging (copie GPU soumise) : le mesh CPU de
        // cette passe est libéré dans la foulée.
        self.release_uploaded_cpu_meshes(world);
        self.upload_ms_last_frame = upload_start.elapsed().as_secs_f32() * 1000.0;
        sync
    }

    /// Crée/actualise les données GPU d'un chunk : réutilise l'arène opaque et
    /// les buffers transparents de son ancienne version quand leur capacité
    /// suffit (`queue.write_buffer`), sinon n'agrandit que ce qui manque.
    ///
    /// Décision déléguée à [`upload_decision`] : mesh absent → `MissingCpu`
    /// (re-maillage à demander), vide → `Empty`, sinon upload.
    fn upload_chunk_mesh(&mut self, world: &World, key: SectionKey) -> UploadOutcome {
        match upload_decision(world, key) {
            UploadDecision::NeedsMesh => return UploadOutcome::MissingCpu,
            UploadDecision::SkipEmpty => return UploadOutcome::Empty,
            UploadDecision::Upload => {}
        }
        let Some(mesh_arc) = world.section_meshes.get(&key) else {
            return UploadOutcome::MissingCpu;
        };
        let Ok(mesh_guard) = mesh_arc.lock() else {
            return UploadOutcome::Empty;
        };
        let Some(mesh) = mesh_guard.as_ref() else {
            return UploadOutcome::MissingCpu;
        };
        let revision = world.section_mesh_revisions.get(&key).copied().unwrap_or(0);
        // L'ancienne version est retirée mais ses buffers/allocations sont
        // réutilisés par `build_chunk_render_data` (**remplacement en place** :
        // l'index de la section dans `chunk_data` est restauré après
        // `swap_remove`, la disposition ne change donc pas et le cache d'ordre
        // n'est pas invalidé à chaque re-maillage).
        let index = self.chunk_index.get(&key).copied();
        let old = index.map(|i| {
            indexed_swap_remove(
                &mut self.chunk_data,
                &mut self.chunk_index,
                i,
                |d| d.chunk_pos,
            )
        });
        let had_old = old.is_some();
        let Some(data) = self.build_chunk_render_data(key, mesh, revision, old) else {
            if had_old {
                self.chunk_data_revision = self.chunk_data_revision.wrapping_add(1);
                self.chunk_layout_revision =
                    self.chunk_layout_revision.wrapping_add(1);
                self.visible_chunks.clear();
            }
            return UploadOutcome::Empty;
        };
        drop(mesh_guard);
        let added = indexed_push_restoring(
            &mut self.chunk_data,
            &mut self.chunk_index,
            index,
            data,
            |d| d.chunk_pos,
        );
        if added {
            self.chunk_layout_revision = self.chunk_layout_revision.wrapping_add(1);
        }
        self.chunk_data_revision = self.chunk_data_revision.wrapping_add(1);
        self.mesh_upload_count += 1;
        UploadOutcome::Uploaded
    }

    /// Construit les données GPU d'un chunk depuis son mesh CPU, en réutilisant
    /// `old` (allocations d'arène + buffers transparents) dès que possible.
    fn build_chunk_render_data(
        &mut self,
        key: SectionKey,
        mesh: &GreedyMesh,
        revision: u64,
        old: Option<ChunkRenderData>,
    ) -> Option<ChunkRenderData> {
        let (
            old_vertex_alloc,
            old_index_alloc,
            mut old_cutout_vertex,
            old_cutout_vertex_capacity,
            mut old_cutout_index,
            old_cutout_index_capacity,
            mut old_transparent_vertex,
            old_transparent_vertex_capacity,
            mut old_transparent_index,
            old_transparent_index_capacity,
        ) = match old {
            Some(old) => (
                old.opaque_vertex_alloc,
                old.opaque_index_alloc,
                old.cutout_vertex_buffer,
                old.cutout_vertex_capacity,
                old.cutout_index_buffer,
                old.cutout_index_capacity,
                old.transparent_vertex_buffer,
                old.transparent_vertex_capacity,
                old.transparent_index_buffer,
                old.transparent_index_capacity,
            ),
            None => (
                ArenaAlloc::default(),
                ArenaAlloc::default(),
                None,
                0,
                None,
                0,
                None,
                0,
                None,
                0,
            ),
        };
        // `old` est consommé : libère les allocations qu'on ne réutilisera pas.
        let mut release_old = |arena: &mut OpaqueArena, reuse_vertex: bool, reuse_index: bool| {
            if !reuse_vertex {
                arena.free_vertex(old_vertex_alloc);
            }
            if !reuse_index {
                arena.free_index(old_index_alloc);
            }
        };

        if mesh.vertex_count == 0 {
            release_old(&mut self.opaque_arena, false, false);
            return None;
        }

        let vertex_stride = std::mem::size_of::<GreedyVertex>() as u64;
        let (y_min, y_max) = mesh_y_bounds(mesh);

        // ---- Opaque : arène partagée, indices u16 locaux + base_vertex ----
        let mut opaque_vertex_alloc = ArenaAlloc::default();
        let mut opaque_index_alloc = ArenaAlloc::default();
        let mut opaque_first_index = 0u32;
        let mut opaque_index_count = 0u32;
        let mut opaque_base_vertex = 0i32;
        let mut opaque_extra_ranges: Vec<OpaqueDrawRange> = Vec::new();
        if !mesh.opaque_indices.is_empty() {
            // Indices `u16` **locaux à la section** (base 0). L'arène reste
            // partagée ; chaque draw fournit `base_vertex` (premier sommet de
            // la section) et les indices ne grossissent plus avec l'arène.
            // Au-delà de 65 536 sommets, `rebase_opaque_indices` découpe la
            // section en plusieurs plages rebasées (aucun indice tronqué).
            let vertex_bytes = mesh.opaque_vertices.len() as u64 * vertex_stride;
            let index_bytes = mesh.opaque_indices.len() as u64 * 2;
            let reuse_vertex = old_vertex_alloc.can_hold(vertex_bytes);
            let reuse_index = old_index_alloc.can_hold(index_bytes);
            release_old(&mut self.opaque_arena, reuse_vertex, reuse_index);

            opaque_vertex_alloc = if reuse_vertex {
                old_vertex_alloc.reuse_for(vertex_bytes)
            } else {
                self.opaque_arena.alloc_vertex(
                    &self.device,
                    &self.queue,
                    arena_capacity_for(vertex_bytes),
                )
            };
            opaque_index_alloc = if reuse_index {
                old_index_alloc.reuse_for(index_bytes)
            } else {
                self.opaque_arena.alloc_index(
                    &self.device,
                    &self.queue,
                    arena_index_capacity_for(index_bytes),
                )
            };
            let section_base_vertex = (opaque_vertex_alloc.offset / vertex_stride) as i32;
            rebase_opaque_indices(
                &mesh.opaque_indices,
                section_base_vertex,
                &mut self.opaque_index_scratch,
                &mut self.opaque_range_scratch,
            );
            let primary = self.opaque_range_scratch[0];
            opaque_base_vertex = primary.base_vertex;
            let arena_first_index = (opaque_index_alloc.offset / 2) as u32;
            opaque_first_index = arena_first_index + primary.first_index;
            opaque_index_count = primary.index_count;
            if self.opaque_range_scratch.len() > 1 {
                opaque_extra_ranges.extend(
                    self.opaque_range_scratch[1..]
                        .iter()
                        .map(|range| OpaqueDrawRange {
                            first_index: arena_first_index + range.first_index,
                            ..*range
                        }),
                );
            }
            self.staging.stage(
                &self.device,
                StagingTarget::ArenaVertex,
                opaque_vertex_alloc.offset,
                bytemuck::cast_slice(&mesh.opaque_vertices),
            );
            self.staging.stage(
                &self.device,
                StagingTarget::ArenaIndex,
                opaque_index_alloc.offset,
                bytemuck::cast_slice(&self.opaque_index_scratch),
            );
            opaque_first_index = (opaque_index_alloc.offset / 2) as u32;
            opaque_index_count = self.opaque_index_scratch.len() as u32;
        } else {
            release_old(&mut self.opaque_arena, false, false);
        }

        // ---- Cutout (LOD 0) : buffers persistants par chunk ----
        let mut cutout_vertex_capacity = 0u64;
        let mut cutout_index_capacity = 0u64;
        let mut cutout_index_count = 0u32;
        let mut cutout_index_format = wgpu::IndexFormat::Uint16;
        let mut cutout_vertex_buffer = None;
        let mut cutout_index_buffer = None;
        if mesh.cutout_vertex_count > 0 && !mesh.cutout_indices.is_empty() {
            let vertex_bytes = mesh.cutout_vertices.len() as u64 * vertex_stride;
            let packed = pack_indices(&mesh.cutout_indices, mesh.cutout_vertex_count);
            match &packed {
                PackedIndices::U16(values) => {
                    self.index_stats.saved_bytes += values.len() as u64 * 2;
                    self.index_stats.u16_buffers += 1;
                }
                PackedIndices::U32(_) => self.index_stats.u32_buffers += 1,
            }
            let index_bytes = packed.as_bytes().len() as u64;
            let (vertex_buffer, vertex_capacity) = match old_cutout_vertex.take() {
                Some(buffer) if old_cutout_vertex_capacity >= vertex_bytes => {
                    (buffer, old_cutout_vertex_capacity)
                }
                _ => (
                    self.create_persistent_buffer(
                        "Cutout Vertex Buffer",
                        vertex_bytes,
                        wgpu::BufferUsages::VERTEX,
                    ),
                    vertex_bytes.next_power_of_two().max(4),
                ),
            };
            let (index_buffer, index_capacity) = match old_cutout_index.take() {
                Some(buffer) if old_cutout_index_capacity >= index_bytes => {
                    (buffer, old_cutout_index_capacity)
                }
                _ => (
                    self.create_persistent_buffer(
                        "Cutout Index Buffer",
                        index_bytes,
                        wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    ),
                    index_bytes.next_power_of_two().max(4),
                ),
            };
            let vertex_target = self.staging.register_buffer(vertex_buffer.clone());
            let index_target = self.staging.register_buffer(index_buffer.clone());
            self.staging.stage(
                &self.device,
                vertex_target,
                0,
                bytemuck::cast_slice(&mesh.cutout_vertices),
            );
            self.staging
                .stage(&self.device, index_target, 0, packed.as_bytes());
            cutout_vertex_buffer = Some(vertex_buffer);
            cutout_index_buffer = Some(index_buffer);
            cutout_vertex_capacity = vertex_capacity;
            cutout_index_capacity = index_capacity;
            cutout_index_count = packed.len() as u32;
            cutout_index_format = packed.format();
        }

        // ---- Transparent : buffers persistants par chunk (ordre arrière→avant) ----
        let mut transparent_vertex_capacity = 0u64;
        let mut transparent_index_capacity = 0u64;
        let mut transparent_index_count = 0u32;
        let mut transparent_index_format = wgpu::IndexFormat::Uint16;
        let mut transparent_vertex_buffer = None;
        let mut transparent_index_buffer = None;
        let mut transparent_quad_centroids: Option<Vec<[f32; 3]>> = None;
        let mut transparent_quad_indices: Option<Vec<u32>> = None;
        if mesh.transparent_vertex_count > 0 && !mesh.transparent_indices.is_empty() {
            let vertex_bytes = mesh.transparent_vertices.len() as u64 * vertex_stride;
            let packed = pack_indices(&mesh.transparent_indices, mesh.transparent_vertex_count);
            match &packed {
                PackedIndices::U16(values) => {
                    self.index_stats.saved_bytes += values.len() as u64 * 2;
                    self.index_stats.u16_buffers += 1;
                }
                PackedIndices::U32(_) => self.index_stats.u32_buffers += 1,
            }
            let index_bytes = packed.as_bytes().len() as u64;

            let (vertex_buffer, vertex_capacity) = match old_transparent_vertex.take() {
                Some(buffer) if old_transparent_vertex_capacity >= vertex_bytes => {
                    (buffer, old_transparent_vertex_capacity)
                }
                _ => (
                    self.create_persistent_buffer(
                        "Transparent Vertex Buffer",
                        vertex_bytes,
                        wgpu::BufferUsages::VERTEX,
                    ),
                    vertex_bytes.next_power_of_two().max(4),
                ),
            };
            let (index_buffer, index_capacity) = match old_transparent_index.take() {
                Some(buffer) if old_transparent_index_capacity >= index_bytes => {
                    (buffer, old_transparent_index_capacity)
                }
                _ => (
                    self.create_persistent_buffer(
                        "Transparent Index Buffer",
                        index_bytes,
                        wgpu::BufferUsages::INDEX,
                    ),
                    index_bytes.next_power_of_two().max(4),
                ),
            };
            let vertex_target = self.staging.register_buffer(vertex_buffer.clone());
            let index_target = self.staging.register_buffer(index_buffer.clone());
            self.staging.stage(
                &self.device,
                vertex_target,
                0,
                bytemuck::cast_slice(&mesh.transparent_vertices),
            );
            self.staging
                .stage(&self.device, index_target, 0, packed.as_bytes());
            transparent_vertex_buffer = Some(vertex_buffer);
            transparent_index_buffer = Some(index_buffer);
            transparent_vertex_capacity = vertex_capacity;
            transparent_index_capacity = index_capacity;
            transparent_index_count = packed.len() as u32;
            transparent_index_format = packed.format();
            // Tri par quad des sections proches : centroïdes + indices
            // d'origine (6 par quad). Coût mémoire borné aux sections
            // translucides (fluides/glace/verre teinté).
            if mesh.transparent_indices.len() % 6 == 0 && mesh.transparent_indices.len() >= 12 {
                let quads = mesh.transparent_indices.len() / 6;
                let mut centroids = Vec::with_capacity(quads);
                for g in 0..quads {
                    let mut sum = [0.0f32; 3];
                    for k in 0..4 {
                        let vi = mesh.transparent_indices[g * 6 + k] as usize;
                        let p = mesh.transparent_vertices[vi].world_position(mesh.origin);
                        sum[0] += p[0];
                        sum[1] += p[1];
                        sum[2] += p[2];
                    }
                    centroids.push([sum[0] / 4.0, sum[1] / 4.0, sum[2] / 4.0]);
                }
                transparent_quad_centroids = Some(centroids);
                transparent_quad_indices = Some(mesh.transparent_indices.clone());
            }
            // Nouveaux buffers : forcer un re-tri des sections proches.
            self.translucent_sort_center = None;
        }

        Some(ChunkRenderData {
            opaque_first_index,
            opaque_index_count,
            opaque_base_vertex,
            opaque_extra_ranges,
            opaque_vertex_alloc,
            opaque_index_alloc,
            cutout_vertex_buffer,
            cutout_vertex_capacity,
            cutout_index_buffer,
            cutout_index_capacity,
            cutout_index_count,
            cutout_index_format,
            transparent_vertex_buffer,
            transparent_vertex_capacity,
            transparent_index_buffer,
            transparent_index_capacity,
            transparent_index_count,
            transparent_index_format,
            transparent_quad_centroids,
            transparent_quad_indices,
            chunk_pos: key,
            revision,
            y_min,
            y_max,
        })
    }

    /// Garantit la capacité d'un buffer d'arguments indirects (20 o par draw).
    /// Fonction libre : dans `passes`, `render_pass` emprunte déjà les buffers de
    /// l'arène, un `&mut self` global serait refusé par le borrow checker.
    pub(crate) fn reserve_indirect_args(
        device: &wgpu::Device,
        buffer: &mut wgpu::Buffer,
        draws: usize,
    ) {
        let needed = (draws.max(1) as u64) * 20;
        if buffer.size() >= needed {
            return;
        }
        let size = needed.next_power_of_two().max(20 * 1024);
        *buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Opaque Indirect Args (grown)"),
            size,
            usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
    }

    /// Crée un buffer persistant `COPY_DST` de capacité `next_power_of_two(bytes)`.
    fn create_persistent_buffer(
        &self,
        label: &str,
        bytes: u64,
        usage: wgpu::BufferUsages,
    ) -> std::sync::Arc<wgpu::Buffer> {
        std::sync::Arc::new(self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes.next_power_of_two().max(4),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }))
    }

    /// Retire l'entrée d'un chunk sans libérer ses buffers (réutilisation).
    fn take_chunk_data(&mut self, key: SectionKey) -> Option<ChunkRenderData> {
        let index = *self.chunk_index.get(&key)?;
        Some(indexed_swap_remove(
            &mut self.chunk_data,
            &mut self.chunk_index,
            index,
            |d| d.chunk_pos,
        ))
    }

    /// Libère les allocations d'arène d'une entrée retirée du GPU.
    fn release_chunk_buffers(&mut self, data: ChunkRenderData) {
        self.opaque_arena.free_vertex(data.opaque_vertex_alloc);
        self.opaque_arena.free_index(data.opaque_index_alloc);
    }

    /// Retire un chunk de `chunk_data` et libère son espace dans l'arène.
    fn remove_chunk_data(&mut self, key: SectionKey) -> bool {
        match self.take_chunk_data(key) {
            Some(data) => {
                self.release_chunk_buffers(data);
                self.chunk_layout_revision = self.chunk_layout_revision.wrapping_add(1);
                true
            }
            None => false,
        }
    }

    /// Nombre total d'entrées de chunk (re)créées sur le GPU depuis le
    /// démarrage (diagnostic perf : doit se stabiliser une fois le streaming fini).
    pub fn mesh_upload_count(&self) -> u64 {
        self.mesh_upload_count
    }

    /// Octets d'index économisés par les index buffers `Uint16` depuis le
    /// démarrage (diagnostic mémoire : 2 octets/indice au lieu de 4).
    pub fn chunk_index_bytes_saved(&self) -> u64 {
        self.index_stats.saved_bytes
    }

    /// Nombre d'index buffers uploadés en `Uint16` (transparents).
    pub fn chunk_index_u16_buffers(&self) -> u64 {
        self.index_stats.u16_buffers
    }

    /// Nombre d'index buffers retombés en `Uint32` (> 65 536 sommets,
    /// transparents).
    pub fn chunk_index_u32_buffers(&self) -> u64 {
        self.index_stats.u32_buffers
    }

    /// Met à jour un chunk spécifique (après modification de bloc)
    pub fn update_chunk_mesh(&mut self, world: &World, chunk_key: SectionKey) {
        // Retirer l'ancien (ses buffers/allocations seront réutilisés) en
        // mémorisant son index pour restaurer la disposition en cas de
        // remplacement (pas de tri d'ordre superflu).
        let index = self.chunk_index.get(&chunk_key).copied();
        let mut old = index.map(|i| {
            indexed_swap_remove(
                &mut self.chunk_data,
                &mut self.chunk_index,
                i,
                |d| d.chunk_pos,
            )
        });
        let had_old = old.is_some();
        let mut replaced = false;

        // Ajouter le nouveau si existe
        if let Some(chunk_arc) = world.chunks.get(&chunk_key.chunk_key()) {
            if let Ok(chunk) = chunk_arc.lock() {
                if chunk.dirty {
                    let nb = world.neighbor_borders_band(chunk_key.chunk_key(), chunk_key.sy);
                    let mesh = GreedyMesher::mesh_section_with_borders(&chunk, &nb, chunk_key.sy);
                    let revision = world
                        .section_mesh_revisions
                        .get(&chunk_key)
                        .copied()
                        .unwrap_or(0);
                    let previous = old.take();
                    if let Some(data) =
                        self.build_chunk_render_data(chunk_key, &mesh, revision, previous)
                    {
                        let added = indexed_push_restoring(
                            &mut self.chunk_data,
                            &mut self.chunk_index,
                            index,
                            data,
                            |d| d.chunk_pos,
                        );
                        if added || !had_old {
                            self.chunk_layout_revision =
                                self.chunk_layout_revision.wrapping_add(1);
                        }
                        self.mesh_upload_count += 1;
                        replaced = true;
                    }
                }
            }
        }
        // Version précédente non réutilisée (chunk absent/propre) : libérer.
        if let Some(previous) = old {
            self.release_chunk_buffers(previous);
            // L'entrée a été retirée sans remplacement : disposition changée.
            self.chunk_layout_revision = self.chunk_layout_revision.wrapping_add(1);
        }
        // L'édition de bloc est visible immédiatement : staging soumis dans la
        // foulée (une page + copies groupées, pas une écriture par sous-mesh).
        self.flush_staging();

        if had_old || replaced {
            self.chunk_data_revision = self.chunk_data_revision.wrapping_add(1);
            self.visible_chunks.clear();
        }
    }

    pub(super) fn create_depth_texture(
        device: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
        label: &str,
    ) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    }

    pub fn resize(&mut self, new_size: winit::dpi::PhysicalSize<u32>) {
        if new_size.width > 0 && new_size.height > 0 {
            self.size = new_size;
            self.config.width = new_size.width;
            self.config.height = new_size.height;
            self.surface.configure(&self.device, &self.config);
            self.depth_texture = std::sync::Arc::new(
                Self::create_depth_texture(&self.device, &self.config, "Depth Texture")
                    .create_view(&wgpu::TextureViewDescriptor::default()),
            );
            self.gui
                .set_screen(&self.queue, new_size.width, new_size.height);
        }
    }

    /// Accès à la taille de la fenêtre
    pub fn screen_size(&self) -> (u32, u32) {
        (self.size.width, self.size.height)
    }

    /// Frustum culling : remplit `visible_chunks` avec les indices des chunks
    /// réellement dessinables dont l'AABB monde intersecte le frustum, triés du
    /// plus loin au plus proche.
    ///
    /// - l'ordre distance est **mis en cache** (`ChunkOrderCache`) : trié
    ///   seulement quand `chunk_data` change ou que la caméra change de chunk ;
    /// - la coupe distance/brouillard passe **avant** le test de frustum (moins
    ///   de tests de plans pour les chunks lointains) ;
    /// - l'AABB vertical utilise les bornes réelles des sommets du mesh, plus la
    ///   plage conservatrice `[-64, 384]` ;
    /// - les entrées sans géométrie (mesh vide) ne sont jamais dessinées.
    pub(super) fn cull_chunks(&mut self, mvp: &[[f32; 4]; 4]) {
        self.visible_chunks.clear();
        let frustum = Frustum::from_mvp(mvp);
        let cam = self.camera_pos;
        let count = self.chunk_data.len();

        // Cache d'ordre : reconstruit seulement quand la **disposition** change
        // (ajout/retrait de section, comptée par `chunk_layout_revision`) ou
        // que le chunk caméra change. Un remplacement de mesh en place ne
        // touche ni l'ordre ni la révision de disposition : plus aucun parcours
        // O(sections) + hachage par frame.
        let layout = self.chunk_layout_revision;
        self.chunk_order
            .ensure(layout, cam, count, |i| self.chunk_data[i].chunk_pos);

        // Coupe brouillard : uniquement pour le brouillard **linéaire** (kind
        // 0/2/3/4), où le facteur vaut exactement 1 à `fog_end`. Le kind 1
        // (sous l'eau) est exponentiel et n'atteint pas 1 à `fog_end`.
        let (_, fog_end, fog_kind, _) = self.fog_parameters();
        let fog_cut = fog_kind != 1;

        let mut culled = 0usize;
        for &i in self.chunk_order.order() {
            let chunk = &self.chunk_data[i];
            if !chunk_has_geometry(
                chunk.opaque_index_count,
                chunk.cutout_index_count,
                chunk.transparent_index_count,
            ) {
                culled += 1;
                continue;
            }
            let (min, max) = chunk_world_aabb(chunk.chunk_pos, chunk.y_min, chunk.y_max);
            if fog_cut && chunk_culled_by_distance(min, max, cam, fog_end) {
                culled += 1;
                continue;
            }
            if frustum.intersects_aabb(min, max) {
                self.visible_chunks.push(i);
            } else {
                culled += 1;
            }
        }

        self.culled_chunks_last_frame = culled;
        self.chunks_drawn_last_frame = self.visible_chunks.len();
    }

    /// Nombre de chunks effectivement dessinés lors du dernier rendu (stats F3).
    pub fn chunks_drawn(&self) -> usize {
        self.chunks_drawn_last_frame
    }

    /// Chunks écartés au dernier culling (brouillard, frustum, mesh vide).
    pub fn culled_chunks(&self) -> usize {
        self.culled_chunks_last_frame
    }

    /// Entités articulées écartées au dernier culling spatial (frustum/distance).
    pub fn culled_entities(&self) -> usize {
        self.culled_entities_last_frame
    }

    /// Block entities écartées au dernier culling spatial (frustum/distance).
    pub fn culled_block_entities(&self) -> usize {
        self.culled_block_entities_last_frame
    }

    /// Nombre de `draw_indexed` opaques après fusion (diagnostic PERF).
    pub fn opaque_draws(&self) -> usize {
        self.opaque_draws_last_frame
    }

    pub fn transparent_draws(&self) -> usize {
        self.transparent_draws_last_frame
    }

    pub fn transparent_sections(&self) -> usize {
        self.transparent_sections_last_frame
    }

    pub fn render_sections(&self) -> usize {
        self.chunk_data.len()
    }

    /// Timings CPU de la dernière frame en ms : `(culling, passes terrain,
    /// passes entités)`. Repli documenté : la feature wgpu `TIMESTAMP_QUERY`
    /// n'est pas demandée à la création du device, donc pas de timestamps GPU.
    pub fn perf_phases(&self) -> (f32, f32, f32, f32, f32, f32) {
        (
            self.acquire_ms_last_frame,
            self.drawlists_ms_last_frame,
            self.encode_ms_last_frame,
            self.submit_ms_last_frame,
            self.present_ms_last_frame,
            self.gpu_ms_last_frame,
        )
    }

    pub fn atlas_tick_ms(&self) -> f32 {
        self.atlas_ms_last_frame
    }

    pub fn present_mode(&self) -> wgpu::PresentMode {
        self.config.present_mode
    }

    pub fn frame_encode_ms(&self) -> (f32, f32, f32) {
        (
            self.cull_ms_last_frame,
            self.terrain_ms_last_frame,
            self.entity_ms_last_frame,
        )
    }

    /// Temps CPU de la dernière synchronisation GPU des chunks (ms).
    pub fn upload_ms_last_frame(&self) -> f32 {
        self.upload_ms_last_frame
    }

    /// Occupation de l'arène opaque `(octets sommets utilisés, capacité sommets,
    /// octets indices utilisés, capacité indices)` — diagnostic mémoire.
    pub fn opaque_arena_bytes(&self) -> (u64, u64, u64, u64) {
        self.opaque_arena.bytes()
    }

    /// Nombre d'agrandissements GPU de l'arène opaque depuis le démarrage.
    pub fn opaque_arena_growths(&self) -> u64 {
        self.opaque_arena.growths()
    }

    /// Chunks uploadés sur le GPU lors de la dernière synchronisation.
    pub fn uploads_last_frame(&self) -> usize {
        self.uploads_last_frame
    }

    /// Octets de mesh uploadés lors de la dernière synchronisation.
    pub fn upload_bytes_last_frame(&self) -> u64 {
        self.upload_bytes_last_frame
    }

    /// Diagnostic du dernier flush staging :
    /// `(écritures de page, copies GPU, octets de staging, wraps du ring)`.
    /// Une frame de N chunks doit produire ~1 écriture par page (≤ 2-3) et
    /// nettement moins de copies GPU que de sous-meshs.
    pub fn upload_staging_stats(&self) -> (u64, u64, u64, u64) {
        (
            self.staging.page_writes_last_flush(),
            self.staging.copies_last_flush(),
            self.staging.bytes_last_flush(),
            self.staging.wraps(),
        )
    }

    /// Chunks en attente d'upload (reliquat du budget par frame).
    pub fn pending_uploads(&self) -> usize {
        self.pending_uploads.len()
    }

    /// Nombre de reconstructions du cache d'ordre de dessin (diagnostic PERF).
    pub fn chunk_order_rebuilds(&self) -> u64 {
        self.chunk_order.rebuilds()
    }

    /// Nombre total de chunks disposant de buffers GPU (chargés et maillés).
    pub fn chunks_total(&self) -> usize {
        self.chunk_data.len()
    }

    /// Synchronise les métadonnées du vertex 16 o avant les draws :
    /// - table des rectangles d'atlas (si le mesher a enregistré de nouvelles
    ///   couches) ;
    /// - origine de chaque section, indexée par la position dans `chunk_data`
    ///   (donc par `instance_index` des draws).
    pub(crate) fn sync_vertex_metadata(&mut self) {
        // Chemin chaud : la génération de la table d'atlas ne change que
        // lorsqu'un nouveau couple `(bloc, rectangle UV)` est enregistré par le
        // mesher. Vérifier la génération (atomique) avant de verrouiller la
        // table et de recopier tous les rectangles évite un verrou + memcpy
        // par frame quand rien n'a changé.
        let generation = crate::world::mesher::greedy::atlas_layer_generation();
        if generation != self.atlas_layers_generation {
            let generation = crate::world::mesher::greedy::snapshot_atlas_layers(
                &mut self.atlas_layers_scratch,
            );
            if self.atlas_layers_scratch.len() as u64 > super::init::MAX_ATLAS_LAYERS {
                eprintln!(
                    "[RENDU] table d'atlas tronquée : {} couches (max {})",
                    self.atlas_layers_scratch.len(),
                    super::init::MAX_ATLAS_LAYERS
                );
                self.atlas_layers_scratch
                    .truncate(super::init::MAX_ATLAS_LAYERS as usize);
            }
            if !self.atlas_layers_scratch.is_empty() {
                self.queue.write_buffer(
                    &self.atlas_layers_buffer,
                    0,
                    bytemuck::cast_slice(&self.atlas_layers_scratch),
                );
            }
            self.atlas_layers_generation = generation;
        }

        if self.origins_revision != self.chunk_data_revision {
            self.origin_scratch.clear();
            self.origin_scratch.reserve(self.chunk_data.len());
            for data in &self.chunk_data {
                let key = data.chunk_pos;
                self.origin_scratch.push([
                    key.cx as f32 * 16.0,
                    key.sy as f32 * 16.0,
                    key.cz as f32 * 16.0,
                    1.0,
                ]);
            }
            if self.origin_scratch.len() as u64 > super::init::MAX_SECTION_ORIGINS {
                eprintln!(
                    "[RENDU] origines de section tronquées : {} (max {})",
                    self.origin_scratch.len(),
                    super::init::MAX_SECTION_ORIGINS
                );
                self.origin_scratch
                    .truncate(super::init::MAX_SECTION_ORIGINS as usize);
            }
            if !self.origin_scratch.is_empty() {
                self.queue.write_buffer(
                    &self.section_origins_buffer,
                    0,
                    bytemuck::cast_slice(&self.origin_scratch),
                );
            }
            self.origins_revision = self.chunk_data_revision;
        }
    }

    /// Écrit l'origine d'un slot auxiliaire (0 = main, 1 = items au sol).
    pub(crate) fn write_aux_origin(&self, slot: u32, origin: [f32; 3]) {
        let value = [origin[0], origin[1], origin[2], 1.0];
        self.queue.write_buffer(
            &self.aux_origins_buffer,
            slot as u64 * 16,
            bytemuck::bytes_of(&value),
        );
    }

    /// Vrai si une sphère monde `(center, radius)` est visible cette frame
    /// (intersection du frustum courant et pas entièrement au-delà du
    /// brouillard). Reprend exactement le critère du culling des entités
    /// (`set_entities_layers`) pour que l'app puisse écarter les entités
    /// lointaines **avant** de construire leurs données/visuels coûteux.
    pub fn sphere_visible(&self, center: [f32; 3], radius: f32) -> bool {
        let (_, fog_end, fog_kind, _) = self.fog_parameters();
        !sphere_culled(
            self.view_frustum.as_ref(),
            center,
            radius,
            self.camera_pos,
            fog_end,
            fog_kind != 1,
        )
    }

    pub fn update_uniforms(&mut self, mvp: &[[f32; 4]; 4], camera_pos: [f32; 3]) {
        self.camera_pos = camera_pos;
        // Frustum de la frame : réutilisé par le culling spatial des entités et
        // block entities (avant leur upload, cf. `set_entities_layers`).
        self.view_frustum = Some(Frustum::from_mvp(mvp));
        // Couleur du ciel/brouillard du biome sous la caméra
        // (`ClientLevel.getSkyColor` / `FogRenderer.setupColor`) : recalculée
        // seulement quand la caméra a bougé de 4 blocs.
        self.sky.update_biome(camera_pos);
        let uniforms = self.scene_uniforms(mvp);
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
    }

    /// Uniformes partagés par les passes qui utilisent `shader.wgsl` (terrain,
    /// items au sol, main) : MVP + brouillard + caméra + lumière du jour.
    ///
    /// Les UBO dédiés (items, main) faisaient auparavant un `write_buffer` du
    /// seul MVP : le reste du buffer restait à zéro, donc `fog_start =
    /// fog_end = 0` rendait `fog = 1` et peignait tout en **noir**. Ils doivent
    /// recevoir la structure complète de 112 octets.
    pub(crate) fn scene_uniforms(&self, mvp: &[[f32; 4]; 4]) -> SceneUniforms {
        let fog = self.effective_fog_color();
        // Lumière du jour (Vanilla `ClientLevel.getSkyDarken`) : module le
        // skylight par sommet dans `shader.wgsl` (nuit → sombre, orage → sombre).
        let (rain, thunder) = self.sky.levels();
        let day_light = sky_darken(self.sky.time_of_day(), rain, thunder);
        let (fog_start, fog_end, fog_kind, fog_param) = self.fog_parameters();
        SceneUniforms {
            mvp: *mvp,
            fog_color: [fog[0], fog[1], fog[2], 1.0],
            fog_start,
            fog_end,
            fog_kind,
            fog_param,
            camera_pos: self.camera_pos,
            day_light,
        }
    }

    /// Uniformes de la main en première personne : espace **caméra** (origine
    /// `HAND_ORIGIN`), pas de brouillard et pleine lumière — la main ne doit
    /// jamais être assombrie par le brouillard du monde ni par la nuit.
    pub(crate) fn hand_uniforms(&self, mvp: &[[f32; 4]; 4]) -> SceneUniforms {
        SceneUniforms {
            mvp: *mvp,
            fog_color: [0.0, 0.0, 0.0, 1.0],
            fog_start: 0.0,
            fog_end: 1.0e9,
            fog_kind: 0,
            fog_param: 0.0,
            camera_pos: crate::render::models::HAND_ORIGIN,
            day_light: 1.0,
        }
    }

    /// Définit la matrice de projection utilisée pour le bloc en main (espace caméra).
    pub fn set_hand_mvp(&mut self, mvp: [[f32; 4]; 4]) {
        self.hand_mvp = mvp;
    }

    /// Pose d'animation de la main (`ItemInHandRenderer`), appliquée dans
    /// l'espace caméra avant la projection. Identité = repos.
    pub fn set_hand_transform(&mut self, transform: [[f32; 4]; 4]) {
        self.hand_transform = transform;
    }

    /// `GameRenderer.displayItemActivation(ItemStack)` : déclenche l'animation
    /// d'objet activé (totem) pendant 40 ticks. Le mesh est le quad d'icône
    /// `FIXED` centré ; la pose est recalculée chaque frame.
    pub fn display_item_activation(&mut self, item_id: u16) {
        let key = crate::minecraft_data::item_icon(item_id);
        let Some(uv) = self.atlas.entries.get(&key).map(|e| e.uv) else {
            return;
        };
        let (v, i) =
            crate::render::models::create_item_activation_mesh(item_id, uv);
        self.activation_vertex_buffer =
            Some(self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Item Activation Vertex Buffer"),
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }));
        self.activation_index_buffer =
            Some(self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Item Activation Index Buffer"),
                contents: bytemuck::cast_slice(&i),
                usage: wgpu::BufferUsages::INDEX,
            }));
        self.activation_index_count = i.len() as u32;
        self.activation_start_time = self.animation_time;
        // `displayItemActivation` : `random.nextFloat() * 2 - 1`.
        let hash = |salt: f32| {
            ((self.animation_time * 12.9898 + item_id as f32 * 0.37 + salt)
                .sin()
                .mul_add(43758.547, 0.0))
            .fract()
            .abs()
                * 2.0
                - 1.0
        };
        self.activation_off = [hash(0.0), hash(1.2345)];
    }

    /// MVP de l'objet d'activation pour la frame courante, `None` si l'animation
    /// est terminée (40 ticks) ou non déclenchée.
    pub(crate) fn item_activation_mvp(&self) -> Option<[[f32; 4]; 4]> {
        if self.activation_index_count == 0 || self.activation_start_time < 0.0 {
            return None;
        }
        let elapsed = self.animation_time - self.activation_start_time;
        if !(0.0..2.0).contains(&elapsed) {
            return None;
        }
        let tick_f = elapsed * 20.0;
        let ticks = 40 - tick_f.floor() as i32;
        let partial = tick_f.fract();
        let (w, h) = (self.size.width as f32, self.size.height as f32);
        let pose = crate::render::hand::item_activation_matrix(
            ticks,
            partial,
            self.activation_off[0],
            self.activation_off[1],
            w,
            h,
        ) * Matrix4::from_angle_y(cgmath::Deg(180.0));
        Some((crate::render::hand::gui_ortho(w, h) * pose).into())
    }

    /// Définit le bloc tenu en main (vue 1ère personne) ; reconstruit le mesh si besoin.
    /// `light` = lumière packée (`sky << 4 | blocklight`) à la position du joueur.
    pub fn set_hand(&mut self, block_id: u16, visible: bool, light: u8) {
        self.hand_visible = visible;
        if !visible {
            return;
        }
        if block_id != 0 {
            // Un bloc tenu remplace une éventuelle carte.
            self.hand_map_active = false;
        }
        if block_id == 0 {
            // Main vide ou item pur : la géométrie d'item est gérée par
            // `set_hand_item` (appelé après par `app/frame.rs`, cf. hook).
            // Toujours remettre le compteur à zéro : le buffer initial de
            // `create_hand_resources` contient un bloc de démonstration, qui
            // restait affiché en main vide (grand polygone blanc). Une carte
            // déjà construite par `set_hand_map` est conservée (son mesh est
            // réutilisé tel quel tant que son empreinte ne change pas).
            self.hand_block = 0;
            if !self.hand_map_active {
                self.hand_index_count = 0;
            }
            return;
        }
        if block_id == self.hand_block
            && self.hand_item == 0
            && self.hand_index_count > 0
            && self.hand_light == light
        {
            return;
        }
        self.hand_block = block_id;
        self.hand_item = 0;
        self.hand_item_key = None;
        self.hand_light = light;
        // Un bloc tenu n'est jamais enchanté : pas de reflet résiduel.
        self.clear_hand_glint();
        let (mut v, i) = create_hand_mesh(block_id);
        for vert in &mut v {
            vert.set_light(light);
        }
        self.upload_hand_mesh(&v, &i);
    }

    /// Définit l'**item pur** tenu en main (épée, outil, nourriture…) : un quad
    /// plat 16×16 à l'icône `textures/item/*.png`, comme « item/generated » en
    /// vue première personne. `item_id == 0` ou icône absente → main vide.
    ///
    /// **Hook d'intégration** (`app/frame.rs`, après `renderer.set_hand(...)`) :
    /// `renderer.set_hand_item(self.inventory.held_item_icon().unwrap_or(0), hand_visible, light, foil);`
    pub fn set_hand_item(&mut self, item_id: u16, visible: bool, light: u8, foil: bool) {
        let key = crate::minecraft_data::item_icon(item_id);
        self.set_hand_item_key(item_id, &key, visible, light, foil);
    }

    /// Variante de [`Renderer::set_hand_item`] avec la clé d'atlas résolue
    /// selon l'état (`ItemProperties` : arbalète `pulling/charged`, arc
    /// `pulling`) et le vrai modèle en main (`trident_in_hand` → modèle 3D).
    ///
    /// L'appelant fournit `key` (`item_atlas::item_icon_for_state`) ; le mesh
    /// est reconstruit dès que la clé change, même si l'id d'item est le même.
    pub fn set_hand_item_key(
        &mut self,
        item_id: u16,
        key: &str,
        visible: bool,
        light: u8,
        foil: bool,
    ) {
        self.set_hand_item_key_decorated(item_id, key, None, false, visible, light, foil);
    }

    /// Variante bouclier décoré (`ShieldItem` : `BlockEntityTag.Base` +
    /// `Patterns`) : `ShieldModel` 3D (poignée + plaque) puis une passe par
    /// motif, comme `BannerRenderer.renderPatterns` sur `ShieldModel.plate`.
    /// `blocking` choisit le display `firstperson_*` de `shield_blocking`
    /// (`ArmPose.BLOCK`).
    pub fn set_hand_item_key_shield(
        &mut self,
        item_id: u16,
        key: &str,
        shield: Option<&crate::render::entity::equipment::ShieldDecoration>,
        blocking: bool,
        visible: bool,
        light: u8,
        foil: bool,
    ) {
        self.set_hand_item_key_decorated(item_id, key, shield, blocking, visible, light, foil);
    }

    fn set_hand_item_key_decorated(
        &mut self,
        item_id: u16,
        key: &str,
        shield: Option<&crate::render::entity::equipment::ShieldDecoration>,
        blocking: bool,
        visible: bool,
        light: u8,
        foil: bool,
    ) {
        // Empreinte FNV-1a de `Base` + couches (hashname + couleur) + état
        // bloquant (le display firstperson et le mesh en dépendent).
        let shield_key = shield.map_or(if blocking { 1 } else { 0 }, |s| {
            let mut h: u64 = 0xcbf29ce484222325;
            let mut eat = |b: u8| {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            };
            eat(s.base);
            eat(if blocking { 1 } else { 0 });
            for (hash, color) in s.all_layers() {
                for b in hash.bytes() {
                    eat(b);
                }
                eat(color);
            }
            h
        });
        self.hand_visible = visible;
        if !visible {
            return;
        }
        if item_id == 0 {
            self.hand_item = 0;
            self.hand_item_key = None;
            self.hand_shield_key = 0;
            self.hand_index_count = 0;
            self.hand_map_active = false;
            self.clear_hand_glint();
            return;
        }
        let is_trident =
            crate::minecraft_data::item_name_by_id(item_id as u32) == Some("trident");
        let is_shield = crate::minecraft_data::item_name_by_id(item_id as u32) == Some("shield");
        // `ModelBakery.NO_PATTERN_SHIELD` pour un bouclier uni.
        let key = if is_shield && shield.is_none() {
            "minecraft_textures_entity_shield_base_nopattern"
        } else if is_trident {
            crate::render::models::TRIDENT_TEXTURE_KEY
        } else {
            key
        };
        if item_id == self.hand_item
            && self.hand_item_key.as_deref() == Some(key)
            && self.hand_shield_key == shield_key
            && self.hand_block == 0
            && self.hand_index_count > 0
            && self.hand_light == light
            && self.hand_foil == foil
        {
            return;
        }
        let Some(uv) = self.atlas.entries.get(key).map(|e| e.uv) else {
            // Icône absente de l'atlas : ne pas casser la main d'un item pur.
            self.hand_item = 0;
            self.hand_item_key = None;
            self.hand_shield_key = 0;
            self.hand_index_count = 0;
            self.clear_hand_glint();
            return;
        };
        // Couches de motif (`Sheets.getShieldMaterial`).
        let overlays: Vec<_> = shield
            .map(|s| {
                s.all_layers()
                    .filter_map(|(hash, color)| {
                        let key = crate::container::loom::shield_texture(hash)?;
                        let uv = self.atlas.entries.get(&key)?.uv;
                        let rgb = crate::container::loom::dye_rgb(color);
                        Some((uv, [rgb[0], rgb[1], rgb[2]]))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (mut v, i) = if is_trident {
            crate::render::models::create_hand_trident_mesh(uv)
        } else if is_shield {
            crate::render::models::create_hand_shield_mesh(uv, &overlays, blocking)
        } else if overlays.is_empty() {
            create_hand_item_mesh(item_id, uv)
        } else {
            crate::render::models::create_hand_item_mesh_layered(item_id, uv, &overlays)
        };
        for vert in &mut v {
            vert.set_light(light);
        }
        // Reflet d'enchantement (`ItemInHandRenderer` → `ItemRenderer.
        // getFoilBufferDirect` → `RenderType.glintDirect`) : même quad que
        // l'item tenu, texture `enchanted_glint_item.png`, échelle 8.0.
        let glint_mesh = if foil {
            let glint_uv = self
                .atlas
                .entries
                .get(crate::render::entity::glint::GLINT_ITEM_TEXTURE)
                .map(|e| e.uv);
            match glint_uv {
                Some(g) => {
                    let layer = crate::world::mesher::greedy::register_atlas_layer(
                        crate::render::entity::glint::GLINT_ATLAS_ID,
                        [g.u_min, g.v_min],
                        [g.u_max, g.v_max],
                    ) as u32;
                    crate::render::entity::glint::mesh_from_greedy_vertices(
                        &v,
                        &i,
                        crate::render::models::HAND_ORIGIN,
                        layer,
                        crate::render::entity::glint::GLINT_SCALE_ITEM,
                    )
                }
                None => crate::render::entity::glint::GlintMesh::default(),
            }
        } else {
            crate::render::entity::glint::GlintMesh::default()
        };
        self.hand_block = 0;
        self.hand_item = item_id;
        self.hand_item_key = Some(key.to_string());
        self.hand_shield_key = shield_key;
        self.hand_light = light;
        self.hand_foil = foil;
        self.hand_map_active = false;
        self.glint.set_hand(&self.device, &self.queue, &glint_mesh);
        self.upload_hand_mesh(&v, &i);
    }

    /// Carte remplie tenue en main (`ItemInHandRenderer.renderMap` +
    /// `MapRenderer` + `MapItemDecorations`).
    ///
    /// L'image 142×142 (damier + contenu + icônes) est construite côté CPU
    /// (`models::build_hand_map_image`) puis publiée dans l'atlas dynamique
    /// comme texture (`MapRenderer.MapInstance.updateTexture`) ; seuls les mips
    /// de cette région sont ré-uploadés quand la carte change. Le mesh est un
    /// unique quad `-7..135` placé par [`crate::render::hand::hand_map_matrix`].
    pub fn set_hand_map(
        &mut self,
        map_id: i32,
        colors: &[u8],
        decorations: &[crate::world::map::MapDecoration],
        visible: bool,
        light: u8,
    ) {
        self.hand_visible = visible;
        if !visible || colors.len() != crate::world::map::MAP_PIXELS {
            return;
        }
        let fingerprint = hand_map_fingerprint(map_id, colors, decorations);
        if self.hand_map_active && fingerprint == self.hand_map_fingerprint {
            return;
        }
        let image = crate::render::models::build_hand_map_image(colors, decorations);
        let Some(uv) = self
            .atlas
            .set_dynamic_texture(
                &self.queue,
                "minecraft_dynamic_hand_map",
                crate::render::models::HAND_MAP_IMAGE_SIDE,
                crate::render::models::HAND_MAP_IMAGE_SIDE,
                &image,
            )
            .ok()
        else {
            return;
        };
        let (mut v, i) = crate::render::models::create_hand_map_mesh(uv);
        for vert in &mut v {
            vert.set_light(light);
        }
        self.hand_block = 0;
        self.hand_item = 0;
        self.hand_item_key = None;
        self.hand_light = light;
        self.hand_foil = false;
        self.hand_map_active = true;
        self.hand_map_fingerprint = fingerprint;
        self.clear_hand_glint();
        self.upload_hand_mesh(&v, &i);
    }

    /// Vrai si la main courante est une carte (`hand_map_matrix`).
    pub fn hand_map_active(&self) -> bool {
        self.hand_map_active
    }

    /// Vide la passe de reflet de la main (main vide, item non enchanté).
    fn clear_hand_glint(&mut self) {
        self.hand_foil = false;
        self.glint
            .set_hand(&self.device, &self.queue, &crate::render::entity::glint::GlintMesh::default());
    }

    /// Ré-uploade le mesh de la main (bloc ou icône d'item).
    fn upload_hand_mesh(&mut self, v: &[crate::world::mesher::GreedyVertex], i: &[u32]) {
        self.hand_vertex_buffer =
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Hand Vertex Buffer"),
                    contents: bytemuck::cast_slice(v),
                    usage: wgpu::BufferUsages::VERTEX,
                });
        self.hand_index_buffer =
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Hand Index Buffer"),
                    contents: bytemuck::cast_slice(i),
                    usage: wgpu::BufferUsages::INDEX,
                });
        self.hand_index_count = i.len() as u32;
        // La main est packée avec une origine fixe (cf. `models::HAND_ORIGIN`).
        self.write_aux_origin(0, crate::render::models::HAND_ORIGIN);
    }

    /// Définit les piles d'items au sol à rendre (cubes texturés en espace monde).
    pub fn set_items(&mut self, items: &[crate::entity::ItemEntity], partial: f32) {
        self.set_items_lit(items, partial, &[]);
    }

    /// Comme [`Self::set_items`], avec la lumière du monde par item
    /// (`sky << 4 | blocklight`) pour la lightmap.
    pub fn set_items_lit(
        &mut self,
        items: &[crate::entity::ItemEntity],
        partial: f32,
        lights: &[u8],
    ) {
        // Origine de packing des items **centrée** sur la caméra : x/z sur
        // 9 bits à 1/16 (32 blocs), y sur 15 bits à 1/64 (512 blocs). Une
        // origine décalée de −2 en x/y/z (ancien `camera − 2`) écrêtait tout
        // item à plus de 2 blocs derrière/bas : il restait collé à la caméra.
        self.item_origin = packed_entity_origin(self.camera_pos);
        // Empreinte légère : si la liste, l'interpolation, l'origine et la
        // lumière n'ont pas changé depuis le dernier upload, la géométrie GPU
        // est déjà à jour.
        let fingerprint = item_fingerprint_lit(items, partial, self.item_origin, lights);
        if fingerprint == self.item_fingerprint {
            return;
        }
        self.item_fingerprint = fingerprint;
        self.write_aux_origin(1, self.item_origin);

        // UV d'atlas des icônes d'items purs (quad plat, cf. `build_item_vertices`).
        // Les quatre tampons de travail sont empruntés puis remis en place :
        // aucune allocation de `Vec` par reconstruction d'items/reflet.
        let mut v = std::mem::take(&mut self.item_vertex_scratch);
        let mut i = std::mem::take(&mut self.item_index_scratch);
        let mut gv = std::mem::take(&mut self.item_glint_vertex_scratch);
        let mut gi = std::mem::take(&mut self.item_glint_index_scratch);
        {
            let lookup = |name: &str| self.atlas.entries.get(name).map(|e| e.uv);
            crate::render::models::build_item_vertices_lit_into(
                items,
                partial,
                &lookup,
                self.item_origin,
                lights,
                &mut v,
                &mut i,
            );
            let glint_uv = self
                .atlas
                .entries
                .get(crate::render::entity::glint::GLINT_ITEM_TEXTURE)
                .map(|e| e.uv);
            crate::render::models::build_item_glint_vertices_lit_into(
                items,
                partial,
                &lookup,
                glint_uv,
                self.item_origin,
                &mut gv,
                &mut gi,
            );
        }
        self.item_index_count = i.len() as u32;
        self.glint
            .set_items_slices(&self.device, &self.queue, &gv, &gi);
        if v.is_empty() {
            self.item_vertex_scratch = v;
            self.item_index_scratch = i;
            self.item_glint_vertex_scratch = gv;
            self.item_glint_index_scratch = gi;
            return;
        }
        if v.len() > self.item_vertex_capacity {
            self.item_vertex_capacity = (v.len() * 2).next_power_of_two();
            self.item_vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Item Vertex Buffer (grown)"),
                size: (self.item_vertex_capacity * std::mem::size_of::<GreedyVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if i.len() > self.item_index_capacity {
            self.item_index_capacity = (i.len() * 2).next_power_of_two();
            self.item_index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Item Index Buffer (grown)"),
                size: (self.item_index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.queue
            .write_buffer(&self.item_vertex_buffer, 0, bytemuck::cast_slice(&v));
        self.queue
            .write_buffer(&self.item_index_buffer, 0, bytemuck::cast_slice(&i));
        self.item_vertex_scratch = v;
        self.item_index_scratch = i;
        self.item_glint_vertex_scratch = gv;
        self.item_glint_index_scratch = gi;
    }

    /// Remplace les quads d'ombre portée de toutes les entités de la frame
    /// (géométrie construite par `render::shadows::build_shadow_quads`).
    pub fn set_entity_shadows(&mut self, quads: &[crate::render::shadows::ShadowQuad]) {
        self.shadows.set_quads(&self.device, &self.queue, quads);
    }

    /// Définit les entités non-vivantes à rendre : projectiles (flèches,
    /// spectrales, œufs/boules de neige/perles/potions…), TNT amorcé et blocs
    /// tombants. Géométrie packée comme les items au sol (atlas dynamique,
    /// lightmap, brouillard) et dessinée par le même pipeline.
    ///
    /// `frame.camera` oriente les quads billboard des items lancés
    /// (`ThrownItemRenderer` : `cameraOrientation`).
    pub fn set_projectiles(
        &mut self,
        frame: &crate::render::entity::projectile::ProjectileFrame<'_>,
    ) {
        if frame.projectiles.is_empty()
            && frame.primed_tnt.is_empty()
            && frame.falling_blocks.is_empty()
            && frame.experience_orbs.is_empty()
            && frame.boats.is_empty()
            && frame.minecarts.is_empty()
            && frame.fishing.is_none()
            && frame.leashes.is_empty()
            && frame.guardian_beams.is_empty()
            && frame.mooshrooms.is_empty()
        {
            self.projectile_index_count = 0;
            self.glint.set_projectile(
                &self.device,
                &self.queue,
                &crate::render::entity::glint::GlintMesh::default(),
            );
            return;
        }
        // Même origine centrée que les items au sol (fenêtre du vertex).
        let origin = packed_entity_origin(self.camera_pos);
        let (v, i) = {
            let lookup = |name: &str| self.atlas.entries.get(name).map(|e| e.uv);
            crate::render::entity::projectile::build_projectile_geometry_with_beams(
                frame,
                frame.guardian_beams,
                &lookup,
                origin,
            )
        };
        self.projectile_index_count = i.len() as u32;
        // Reflet des items lancés (`experience_bottle` : `isFoil` sans NBT).
        let projectile_glint = {
            let glint_uv = self
                .atlas
                .entries
                .get(crate::render::entity::glint::GLINT_ITEM_TEXTURE)
                .map(|e| e.uv);
            match glint_uv {
                Some(g) => {
                    let layer = crate::world::mesher::greedy::register_atlas_layer(
                        crate::render::entity::glint::GLINT_ATLAS_ID,
                        [g.u_min, g.v_min],
                        [g.u_max, g.v_max],
                    ) as u32;
                    crate::render::entity::projectile::build_projectile_glint_mesh(
                        frame, layer,
                    )
                }
                None => crate::render::entity::glint::GlintMesh::default(),
            }
        };
        self.glint
            .set_projectile(&self.device, &self.queue, &projectile_glint);
        if v.is_empty() || i.is_empty() {
            return;
        }
        // Slot d'origine auxiliaire 2 = entités non-vivantes.
        self.write_aux_origin(2, origin);
        if v.len() > self.projectile_vertex_capacity {
            self.projectile_vertex_capacity = (v.len() * 2).next_power_of_two();
            self.projectile_vertex_buffer =
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Projectile Vertex Buffer (grown)"),
                    size: (self.projectile_vertex_capacity
                        * std::mem::size_of::<crate::world::mesher::GreedyVertex>())
                        as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
        }
        if i.len() > self.projectile_index_capacity {
            self.projectile_index_capacity = (i.len() * 2).next_power_of_two();
            self.projectile_index_buffer =
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Projectile Index Buffer (grown)"),
                    size: (self.projectile_index_capacity * std::mem::size_of::<u32>()) as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
        }
        self.queue.write_buffer(
            &self.projectile_vertex_buffer,
            0,
            bytemuck::cast_slice(&v),
        );
        self.queue.write_buffer(
            &self.projectile_index_buffer,
            0,
            bytemuck::cast_slice(&i),
        );
    }

    /// Définit les entités articulées à rendre (modèles Vanilla texturés).
    ///
    /// Même philosophie que `set_items` : une empreinte (FNV-1a) de la liste et
    /// des poses évite tout ré-upload GPU quand rien n'a changé. La géométrie est
    /// **groupée par `ModelKind`** dans un seul vertex/index buffer réutilisé
    /// (agrandi en `next_power_of_two`), pour qu'un seul bind group (texture)
    /// suffise par famille.
    pub fn set_entities(&mut self, entities: &[crate::render::entity::EntityRenderData]) {
        let visuals = vec![crate::render::entity::EntityVisualData::default(); entities.len()];
        self.set_entities_with_visuals(entities, &visuals);
    }

    /// Variante étendue de [`Renderer::set_entities`] : applique les visuels
    /// optionnels (variante/équipement/animation) tout en gardant une texture
    /// par famille. `EntityVisualData::default()` étant sans effet sur la
    /// géométrie, l'ancien appelant reste strictement compatible.
    pub fn set_entities_with_visuals(
        &mut self,
        entities: &[crate::render::entity::EntityRenderData],
        visuals: &[crate::render::entity::EntityVisualData],
    ) {
        let fingerprint = entity_fingerprint(entities, visuals);
        if fingerprint == self.entity_fingerprint {
            return;
        }
        self.entity_fingerprint = fingerprint;

        let (v, i, ranges) = crate::render::entity::entities_vertices_ext(entities, visuals);
        self.entity_draw_ranges = ranges;
        if v.is_empty() || i.is_empty() {
            return;
        }
        if v.len() > self.entity_vertex_capacity {
            self.entity_vertex_capacity = (v.len() * 2).next_power_of_two();
            self.entity_vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Entity Vertex Buffer (grown)"),
                size: (self.entity_vertex_capacity
                    * std::mem::size_of::<crate::render::entity::EntityVertex>())
                    as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if i.len() > self.entity_index_capacity {
            self.entity_index_capacity = (i.len() * 2).next_power_of_two();
            self.entity_index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Entity Index Buffer (grown)"),
                size: (self.entity_index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.queue
            .write_buffer(&self.entity_vertex_buffer, 0, bytemuck::cast_slice(&v));
        self.queue
            .write_buffer(&self.entity_index_buffer, 0, bytemuck::cast_slice(&i));
    }

    /// Active/désactive le fond panorama (menu principal).
    ///
    /// En entrant dans le panorama (retour au menu), les lots d'entités du
    /// monde précédent sont vidés : ils ne peuvent plus être dessinés par
    /// erreur et la prochaine partie repart d'un fingerprint neuf.
    pub fn set_panorama(&mut self, visible: bool) {
        if visible && !self.panorama_visible {
            self.entity_layer_batches.clear();
            self.entity_glow_batches.clear();
            self.entity_layer_fingerprint = 0;
            self.armor_stands.clear();
            self.armor_stands_rendered = false;
            self.player_visible = false;
            self.player_index_count = 0;
            self.glint.set_armor(
                &self.device,
                &self.queue,
                &crate::render::entity::glint::GlintMesh::default(),
            );
            self.glint.set_player(
                &self.device,
                &self.queue,
                &crate::render::entity::glint::GlintMesh::default(),
            );
        }
        self.panorama_visible = visible;
    }

    /// Définit le bloc ciblé pour le rendu du contour
    pub fn set_targeted_block(&mut self, block: Option<(i32, i32, i32)>) {
        self.targeted_block = block;
    }

    /// Définit la cible et la progression de l'overlay de minage Vanilla
    /// (`destroy_stage_0..9`), appelé chaque frame par `app/frame.rs`.
    ///
    /// `target = Some((x, y, z, block_id))` et `progress > 0` → fissures du stade
    /// courant dessinées par-dessus le bloc ; sinon l'overlay n'est jamais dessiné.
    pub fn set_destroy_overlay(&mut self, target: Option<(i32, i32, i32, u16)>, progress: f32) {
        self.destroy_target = target;
        self.destroy_progress = progress;
    }

    // ── Aides de débogage F3 ────────────────────────────────────────────────

    /// F3+B : bascule les hitboxes et renvoie le nouvel état.
    pub fn toggle_debug_hitboxes(&mut self) -> bool {
        self.debug_toggles.toggle_hitboxes()
    }

    /// F3+G : bascule les bordures de chunks et renvoie le nouvel état.
    pub fn toggle_debug_chunk_borders(&mut self) -> bool {
        self.debug_toggles.toggle_chunk_borders()
    }

    /// `renderFpsChart` = F3 + Alt maintenus (`KeyboardHandler.java:395`).
    pub fn set_debug_fps_chart(&mut self, on: bool) {
        self.debug_toggles.set_fps_chart(on);
    }

    pub fn debug_hitboxes_enabled(&self) -> bool {
        self.debug_toggles.hitboxes
    }

    pub fn debug_chunk_borders_enabled(&self) -> bool {
        self.debug_toggles.chunk_borders
    }

    pub fn debug_fps_chart_enabled(&self) -> bool {
        self.debug_toggles.fps_chart
    }

    /// Reconstruit et uploade la géométrie des lignes de débogage de la frame.
    /// Les toggles filtrent la construction : tout désactivé → aucun sommet.
    pub fn set_debug_geometry(
        &mut self,
        hitboxes: &[super::debug::EntityHitbox],
        chunk: Option<&super::debug::ChunkBorderParams>,
    ) {
        let lines = super::debug::build_lines(&self.debug_toggles, hitboxes, chunk);
        self.debug_lines.upload(&self.device, &self.queue, &lines);
    }

    /// Efface la géométrie de débogage (aucune passe dessinée).
    pub fn clear_debug_geometry(&mut self) {
        self.debug_lines.upload(&self.device, &self.queue, &[]);
    }

    /// Échantillon de durée de frame (ms) pour le graphe F3+2
    /// (`FrameTimer` : fenêtre glissante de 240 valeurs).
    pub fn record_debug_frame(&mut self, ms: f32) {
        self.debug_fps.push(ms);
    }

    /// `DebugScreenOverlay.drawChart` : graphe des durées de frame.
    pub fn draw_debug_fps_chart(&mut self, scale: f32, max_framerate: i32) {
        super::debug::draw_fps_chart(&mut self.gui, scale, &self.debug_fps, max_framerate);
    }
}

/// **Lumière du jour** (Vanilla `ClientLevel.getSkyDarken(float)`) : 1.0 à
/// midi, 0.2 à minuit, encore assombrie par la pluie et l'orage
/// (`× (1 - level·5/16)`). `time_of_day` est le temps Vanilla
/// (`SkyRenderer::time_of_day`, 0 = midi, 0.5 = minuit).
///
/// C'est le facteur qui module le skylight par sommet dans `shader.wgsl` :
/// à 1.0 la lumière du ciel est pleine, à 0.2 (nuit) elle n'éclaire presque
/// plus ; les grottes (skylight 0) restent noires quelle que soit l'heure.
pub(crate) fn sky_darken(time_of_day: f32, rain: f32, thunder: f32) -> f32 {
    let f = time_of_day;
    let mut f1 = 1.0 - ((f * std::f32::consts::TAU).cos() * 2.0 + 0.2);
    f1 = f1.clamp(0.0, 1.0);
    f1 = 1.0 - f1;
    f1 *= 1.0 - rain * 5.0 / 16.0;
    f1 *= 1.0 - thunder * 5.0 / 16.0;
    f1 * 0.8 + 0.2
}

/// Origine de packing des entités en coordonnées relatives (items au sol,
/// projectiles, blocs tombants, TNT, orbes) : centrée sur la caméra dans la
/// fenêtre du vertex (32 blocs x/z, 512 blocs y). Une origine centrée évite
/// que les positions négatives soient écrêtées à 0 et que l'entité reste
/// collée à la caméra (« bloc de feuillage qui suit le joueur »).
///
/// Conséquence assumée de la fenêtre de 32 blocs : une entité auxiliaire
/// située à plus de 16 blocs en x/z est **ignorée** (jamais écrêtée) jusqu'à
/// ce que le joueur s'en approche ; les mobs, eux, ont des sommets monde f32
/// et ne sont pas concernés.
fn packed_entity_origin(camera: [f32; 3]) -> [f32; 3] {
    [
        camera[0].floor() - 16.0,
        camera[1].floor() - 256.0,
        camera[2].floor() - 16.0,
    ]
}

/// Empreinte FNV-1a de l'état visuel d'une liste d'items (id d'item, bloc,
/// position, âge, phase, interpolation). Deux empreintes égales ⇒ mêmes
/// sommets monde.
fn item_fingerprint(
    items: &[crate::entity::ItemEntity],
    partial: f32,
    origin: [f32; 3],
) -> u64 {
    item_fingerprint_lit(items, partial, origin, &[])
}

/// Comme [`item_fingerprint`], avec la lumière par item dans l'empreinte (sinon
/// un changement de torche ne ré-uploaderait pas les sommets).
fn item_fingerprint_lit(
    items: &[crate::entity::ItemEntity],
    partial: f32,
    origin: [f32; 3],
    lights: &[u8],
) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    mix(&mut h, items.len() as u64);
    mix(&mut h, partial.to_bits() as u64);
    for v in origin {
        mix(&mut h, v.to_bits() as u64);
    }
    for (index, it) in items.iter().enumerate() {
        mix(&mut h, it.item_id as u64);
        mix(&mut h, it.block_id as u64);
        mix(&mut h, it.position.x.to_bits() as u64);
        mix(&mut h, it.position.y.to_bits() as u64);
        mix(&mut h, it.position.z.to_bits() as u64);
        mix(&mut h, it.prev_position.x.to_bits() as u64);
        mix(&mut h, it.prev_position.y.to_bits() as u64);
        mix(&mut h, it.prev_position.z.to_bits() as u64);
        mix(&mut h, it.age as u64);
        mix(&mut h, it.bob_offs.to_bits() as u64);
        // Le reflet dépend des enchantements (`is_foil`) : re-uploader quand
        // la métadonnée change (objet enchanté/désenchanté).
        if let Some(meta) = &it.meta {
            mix(&mut h, 1);
            mix(&mut h, meta.enchantments.len() as u64);
            for e in &meta.enchantments {
                for b in e.id.bytes() {
                    mix(&mut h, b as u64);
                }
                mix(&mut h, e.level as u64);
            }
        }
        mix(
            &mut h,
            lights.get(index).copied().unwrap_or(0xFF) as u64,
        );
    }
    h
}

/// Empreinte FNV-1a de l'état visuel d'une liste d'entités articulées (famille,
/// position, lacets, tangage, marche, échelle) et de leurs visuels étendus.
/// Deux empreintes égales ⇒ mêmes sommets monde, donc aucun ré-upload GPU.
fn entity_fingerprint(
    entities: &[crate::render::entity::EntityRenderData],
    visuals: &[crate::render::entity::EntityVisualData],
) -> u64 {
    use std::hash::{Hash, Hasher};

    fn mix_str(h: &mut u64, text: &str) {
        mix(h, text.len() as u64);
        for byte in text.bytes() {
            mix(h, byte as u64);
        }
    }

    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    mix(&mut h, entities.len() as u64);
    for (index, e) in entities.iter().enumerate() {
        mix(&mut h, e.model.index() as u64);
        for v in e.position {
            mix(&mut h, v.to_bits() as u64);
        }
        for v in [
            e.yaw,
            e.head_yaw,
            e.head_pitch,
            e.limb_swing,
            e.limb_swing_amount,
            e.scale,
        ] {
            mix(&mut h, v.to_bits() as u64);
        }
        for v in e.renderer_scale {
            mix(&mut h, v.to_bits() as u64);
        }

        let visual = visuals
            .get(index)
            .copied()
            .unwrap_or(crate::render::entity::EntityVisualData::default());
        // Variante : chemins de texture (avec repli sur `None`).
        match visual.variant.texture_path() {
            Some(path) => mix_str(&mut h, path),
            None => mix(&mut h, 0),
        }
        for (path, _) in visual.variant.overlay_entries() {
            mix_str(&mut h, path);
        }
        // Équipement (dérive `Hash`) : pièces et objets tenus.
        let mut equipment = std::collections::hash_map::DefaultHasher::new();
        visual.equipment.hash(&mut equipment);
        mix(&mut h, equipment.finish());
        // Transformation monde supplémentaire (entité affichée d'un block
        // entity, ex. rotation du mob de spawner) : matrice en colonnes.
        match visual.render_transform {
            Some(m) => {
                mix(&mut h, 1);
                for column in [m.x, m.y, m.z, m.w] {
                    for v in [column.x, column.y, column.z, column.w] {
                        mix(&mut h, v.to_bits() as u64);
                    }
                }
            }
            None => mix(&mut h, 0),
        }
        // Animation : toutes les valeurs influencent `pose_ext`.
        let a = visual.animation;
        for v in [
            a.attack_ticks,
            a.hurt_time,
            a.death_time,
            a.creeper_swell,
            a.shulker_peek,
            a.age_in_ticks,
            a.eat_animation_ticks,
        ] {
            mix(&mut h, v.to_bits() as u64);
        }
        for flag in [
            a.sitting,
            a.sleeping,
            a.eating,
            a.using_item,
            a.swimming,
            a.elytra_flying,
            a.angry,
        ] {
            mix(&mut h, flag as u64);
        }
        // Lightmap : la lumière par entité influence les sommets.
        mix(&mut h, visual.light.map_or(u64::MAX, |l| l as u64));
    }
    h
}

/// Mélange FNV-1a (64 bits) d'une valeur dans une empreinte.
#[inline]
fn mix(h: &mut u64, x: u64) {
    *h ^= x;
    *h = h.wrapping_mul(0x0000_0100_0000_01b3);
}

/// Une clé de la file d'upload est-elle déjà à la révision actuellement sur le
/// GPU ?
///
/// `existing_sorted` est la photo `(clé, révision)` des buffers GPU triée par
/// clé (celle que produit `sync_chunk_meshes`) : la recherche est
/// **O(log n)** au lieu d'un parcours complet par clé en attente. Une clé sans
/// mesh (`revisions` absent) n'est jamais « à jour » (elle doit sortir de la
/// file).
pub(crate) fn pending_upload_is_current<K, S>(
    existing_sorted: &[(K, u64)],
    revisions: &HashMap<K, u64, S>,
    key: &K,
) -> bool
where
    K: Copy + Ord + std::hash::Hash + Eq,
    S: BuildHasher,
{
    let Some(&revision) = revisions.get(key) else {
        return false;
    };
    match existing_sorted.binary_search_by_key(key, |&(k, _)| k) {
        Ok(index) => existing_sorted[index].1 == revision,
        Err(_) => false,
    }
}

/// Décision pure de synchronisation entre les révisions de mesh du monde et les
/// entrées actuellement uploadées sur le GPU.
///
/// `existing` doit être **trié par clé** et sans doublon (c'est le cas de la
/// photo de `chunk_data` produite par `sync_chunk_meshes`, ce qui permet une
/// recherche binaire sans allocation).
///
/// Retourne `(add, update, remove)`, chacun trié par clé :
/// - `add`    : chunks présents dans `revisions` mais absents des buffers ;
/// - `update` : chunks présents des deux côtés avec une révision différente ;
/// - `remove` : chunks uploadés qui n'ont plus de mesh (déchargés ou supprimés).
pub(crate) fn plan_chunk_sync<K, S>(
    revisions: &HashMap<K, u64, S>,
    existing: &[(K, u64)],
) -> (Vec<K>, Vec<K>, Vec<K>)
where
    K: Copy + Ord + std::hash::Hash + Eq,
    S: BuildHasher,
{
    let mut add = Vec::new();
    let mut update = Vec::new();
    let mut remove = Vec::new();
    plan_chunk_sync_into(revisions, existing, &mut add, &mut update, &mut remove);
    (add, update, remove)
}

/// Variante sans allocation de [`plan_chunk_sync`] : vide puis remplit les
/// trois tampons fournis (réutilisés par `Renderer::sync_chunk_meshes` à
/// chaque frame de streaming).
pub(crate) fn plan_chunk_sync_into<K, S>(
    revisions: &HashMap<K, u64, S>,
    existing: &[(K, u64)],
    add: &mut Vec<K>,
    update: &mut Vec<K>,
    remove: &mut Vec<K>,
) where
    K: Copy + Ord + std::hash::Hash + Eq,
    S: BuildHasher,
{
    add.clear();
    update.clear();
    remove.clear();

    for &(key, uploaded_revision) in existing {
        match revisions.get(&key) {
            Some(&revision) if revision == uploaded_revision => {} // déjà à jour
            Some(_) => update.push(key),
            None => remove.push(key),
        }
    }
    for &key in revisions.keys() {
        if existing.binary_search_by_key(&key, |&(k, _)| k).is_err() {
            add.push(key);
        }
    }

    add.sort_unstable();
    update.sort_unstable();
    remove.sort_unstable();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sk(x: i32, z: i32) -> SectionKey {
        SectionKey::at(x, z, 0)
    }

    /// La lumière du jour suit `ClientLevel.getSkyDarken` : 1.0 à midi, 0.2 à
    /// minuit, assombrie par la pluie/l'orage (bornes et monotonie).
    #[test]
    fn sky_darken_jour_nuit_pluie() {
        // Midi (time_of_day = 0) : plein jour.
        assert!((sky_darken(0.0, 0.0, 0.0) - 1.0).abs() < 1e-5);
        // Minuit (time_of_day = 0.5) : 0.2 (minimum Vanilla).
        assert!((sky_darken(0.5, 0.0, 0.0) - 0.2).abs() < 1e-5);
        // Toujours dans [0.2, 1.0].
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            let v = sky_darken(t, 0.0, 0.0);
            assert!((0.2..=1.0).contains(&v), "t={t} → {v}");
        }
        // Pluie et orage assombrissent (à midi).
        let rain = sky_darken(0.0, 1.0, 0.0);
        let storm = sky_darken(0.0, 1.0, 1.0);
        assert!(rain < 1.0 && storm < rain, "pluie {rain}, orage {storm}");
    }

    /// L'allocateur d'arène réutilise une plage libérée (pas de croissance) et
    /// conserve le reliquat libre.
    #[test]
    fn arena_index_capacity_is_exact_and_four_aligned() {
        for bytes in [1u64, 4, 5, 6, 4097, 65_536] {
            let cap = arena_index_capacity_for(bytes);
            assert_eq!(cap % 4, 0, "alignement 4 octets");
            assert_eq!(cap, bytes.next_multiple_of(4), "aucune réserve");
        }
    }

    #[test]
    fn arena_vertex_offsets_are_stride_aligned() {
        // `first_vertex = offset / size_of::<GreedyVertex>()` : un offset non
        // aligné rebase les indices au milieu d'un sommet (géométrie bruitée).
        let stride = std::mem::size_of::<GreedyVertex>() as u64;
        let mut arena = ArenaAllocator::default();
        arena.set_capacity(1 << 20);
        for len in [100u64, 37, 4097, 5, 8191] {
            let alloc = arena.allocate(len, stride).expect("allocation");
            assert_eq!(alloc.offset % stride, 0, "offset aligné sur {stride}");
        }
    }

    #[test]
    fn arena_allocator_reuses_freed_ranges() {
        let mut arena = ArenaAllocator::default();
        arena.set_capacity(1024);
        let a = arena.allocate(100, 4).expect("première allocation");
        let b = arena.allocate(100, 4).expect("seconde allocation");
        assert_eq!((a.offset, b.offset), (0, 100));
        assert_eq!(arena.used(), 200);

        // Libère la première plage : la suivante doit la réutiliser.
        arena.free(a);
        assert_eq!(arena.free_bytes(), 100);
        let c = arena.allocate(80, 4).expect("réutilisation");
        assert_eq!(c.offset, 0, "premier ajustement dans la plage libre");
        assert_eq!(arena.reuses(), 1);
        assert_eq!(arena.used(), 200, "aucune croissance de la zone utilisée");
        assert_eq!(arena.free_bytes(), 20, "reliquat conservé");
    }

    /// Deux libérations adjacentes fusionnent : une grosse allocation passe
    /// là où deux petites viennent d'être libérées.
    #[test]
    fn arena_allocator_coalesces_adjacent_frees() {
        let mut arena = ArenaAllocator::default();
        arena.set_capacity(1024);
        let a = arena.allocate(100, 4).unwrap();
        let b = arena.allocate(100, 4).unwrap();
        let _c = arena.allocate(100, 4).unwrap();
        arena.free(b);
        arena.free(a);
        assert_eq!(arena.free_bytes(), 200);
        assert_eq!(arena.largest_free(), 200, "plages adjacentes fusionnées");
        let large = arena.allocate(200, 4).expect("plage fusionnée réutilisée");
        assert_eq!(large.offset, 0);
    }

    /// Sans plage libre assez grande, l'allocateur signale le besoin de
    /// croissance (`None`) au lieu d'écrire hors capacité.
    #[test]
    fn arena_allocator_reports_when_growth_is_needed() {
        let mut arena = ArenaAllocator::default();
        arena.set_capacity(256);
        assert_eq!(arena.allocate(100, 4).unwrap().offset, 0);
        assert_eq!(arena.allocate(100, 4).unwrap().offset, 100);
        assert!(arena.allocate(100, 4).is_none(), "capacité insuffisante");
        // La libération rend l'espace disponible sans agrandir.
        arena.free(ArenaAlloc {
            offset: 0,
            capacity: 100,
            used: 100,
        });
        assert_eq!(arena.allocate(100, 4).unwrap().offset, 0);
    }

    /// La marge de capacité permet de réécrire un chunk légèrement modifié
    /// dans sa plage existante (aucun déplacement dans l'arène).
    #[test]
    fn arena_headroom_absorbs_small_growth() {
        let capacity = arena_capacity_for(100);
        assert!(capacity >= 120, "marge de 25 %");
        assert_eq!(capacity % 4, 0, "allocations contiguës/alignées");
        let alloc = ArenaAlloc {
            offset: 64,
            capacity,
            used: 100,
        };
        let grown = alloc.reuse_for(120);
        assert_eq!(grown.offset, 64, "réécriture en place");
        assert!(grown.can_hold(120));
    }

    /// Le ring de staging réutilise ses pages frame après frame, passe à la
    /// page suivante quand la fin de page ne suffit pas, et revient au début
    /// (wrap) sans jamais écraser une page déjà utilisée dans la même frame.
    #[test]
    fn staging_ring_reuses_pages_and_wraps() {
        let mut ring = StagingRing::new(64, 2);
        ring.begin_frame();
        let mut spans = Vec::new();

        stage_spans(&mut ring, 64, 4, &mut spans);
        assert_eq!(spans[0].page, 0);
        assert_eq!(spans[0].offset, 0);
        assert_eq!(ring.page_used(0), 64);

        // Fin de page 0 : passage à la page 1.
        spans.clear();
        stage_spans(&mut ring, 64, 4, &mut spans);
        assert_eq!(spans[0].page, 1);
        assert_eq!(spans[0].offset, 0);
        assert_eq!(ring.wraps(), 0);

        // Après la dernière page : wrap ; page 0 étant déjà utilisée cette
        // frame, le ring grandit au lieu de l'écraser.
        spans.clear();
        stage_spans(&mut ring, 64, 4, &mut spans);
        assert_eq!(spans[0].page, 2);
        assert_eq!(ring.wraps(), 1);
        assert_eq!(ring.grows(), 1);
        assert_eq!(ring.pages(), 3);

        // Frame suivante : reuse complet depuis la page 0/offset 0.
        ring.begin_frame();
        assert_eq!(ring.page_used(0), 0);
        spans.clear();
        stage_spans(&mut ring, 64, 4, &mut spans);
        assert_eq!((spans[0].page, spans[0].offset), (0, 0), "page réutilisée");
    }

    /// Une écriture plus grande qu'une page est découpée en une plage par page
    /// (une commande `copy_buffer_to_buffer` par plage, offsets alignés).
    #[test]
    fn staging_ring_splits_large_writes_per_page() {
        let mut ring = StagingRing::new(64, 3);
        ring.begin_frame();
        let mut spans = Vec::new();
        stage_spans(&mut ring, 150, 4, &mut spans);
        assert_eq!(
            spans
                .iter()
                .map(|s| (s.page, s.offset, s.len))
                .collect::<Vec<_>>(),
            vec![(0, 0, 64), (1, 0, 64), (2, 0, 22)],
            "une plage contiguë par page"
        );
        assert_eq!(spans.iter().map(|s| s.len).sum::<u64>(), 150);
        for span in &spans {
            assert_eq!(span.offset % 4, 0, "offset de copie aligné sur 4 octets");
        }
    }

    /// Le budget temporel borne la frame : une fois `max_ms` consommé, seul le
    /// premier chunk est encore accepté (progression garantie de la file).
    #[test]
    fn upload_budget_respects_time_slice() {
        let budget = UploadBudget {
            max_chunks: 10,
            max_bytes: 1000,
            max_ms: 4,
        };
        use std::time::Duration;
        // Premier chunk : toujours accepté, même si la frame a déjà dépassé.
        assert!(budget.allows_at(0, 900, 10_000, Duration::from_millis(100)));
        // Sous le budget temps : accepté ; à/au-delà : différé.
        assert!(budget.allows_at(1, 100, 100, Duration::from_millis(3)));
        assert!(!budget.allows_at(1, 100, 100, Duration::from_millis(4)));
        // Les autres budgets restent appliqués.
        assert!(!budget.allows_at(1, 900, 200, Duration::ZERO));
        assert!(!budget.allows_at(10, 0, 1, Duration::ZERO));
        // Non-régression : le budget par défaut ne peut plus coûter 32 ms.
        assert!(DEFAULT_UPLOAD_BUDGET.max_ms <= 8);
    }

    /// Deux copies staging ne fusionnent que si destination, page, source et
    /// destination contiguës coïncident (aucune géométrie réordonnée).
    #[test]
    fn staged_copies_merge_only_contiguous_runs() {
        let a = StagedCopy {
            target: StagingTarget::ArenaVertex,
            dst_offset: 0,
            page: 0,
            src_offset: 0,
            len: 36,
        };
        let b = StagedCopy {
            dst_offset: 36,
            src_offset: 36,
            ..a
        };
        assert!(copies_contiguous(&a, &b));

        let gap = StagedCopy {
            src_offset: 40,
            ..b
        };
        assert!(!copies_contiguous(&a, &gap), "source trouée");
        let other_page = StagedCopy { page: 1, ..b };
        assert!(!copies_contiguous(&a, &other_page), "page différente");
        let other_target = StagedCopy {
            target: StagingTarget::ArenaIndex,
            ..b
        };
        assert!(!copies_contiguous(&a, &other_target), "cible différente");
    }

    /// Un reset (rechargement de monde) conserve la capacité GPU et libère
    /// toute la zone utilisée.
    #[test]
    fn arena_allocator_reset_keeps_capacity() {
        let mut arena = ArenaAllocator::default();
        arena.set_capacity(512);
        let a = arena.allocate(100, 4).unwrap();
        arena.free(a);
        arena.reset();
        assert_eq!(arena.used(), 0);
        assert_eq!(arena.free_bytes(), 0);
        assert_eq!(arena.capacity(), 512);
        assert_eq!(arena.allocate(512, 4).unwrap().offset, 0);
    }

    /// Les allocations sont alignées (indispensable pour `write_buffer` et
    /// `set_vertex_buffer`).
    #[test]
    fn arena_allocator_aligns_allocations() {
        let mut arena = ArenaAllocator::default();
        arena.set_capacity(1024);
        let a = arena.allocate(2, 4).unwrap();
        assert_eq!(a.offset % 4, 0);
        // `used` vaut 2 : une allocation alignée sur 8 doit démarrer à 8.
        let b = arena.allocate(2, 8).unwrap();
        assert_eq!(b.offset, 8);
        arena.free(a);
        let c = arena.allocate(4, 4).unwrap();
        assert_eq!(c.offset % 4, 0);
    }

    /// La fusion des plages conserve **tous** les indices dessinés et réduit le
    /// nombre de draws aux seules plages contiguës.
    #[test]
    fn merge_index_ranges_preserves_all_chunks() {
        let mut ranges = vec![(300, 60), (0, 60), (60, 60), (500, 0), (120, 30)];
        let total_before: u32 = ranges.iter().map(|&(_, count)| count).sum();
        merge_index_ranges(&mut ranges);
        let total_after: u32 = ranges.iter().map(|&(_, count)| count).sum();
        assert_eq!(total_before, total_after, "aucun indice perdu");
        assert_eq!(
            ranges,
            vec![(0, 150), (300, 60)],
            "plages 0/60/120 fusionnées"
        );
        // Aucune plage vide conservée.
        assert!(ranges.iter().all(|&(_, count)| count > 0));
    }

    /// L'origine de packing est **centrée** sur la caméra : les positions
    /// négatives (entités derrière/en dessous) ne sont plus écrêtées à 0 et ne
    /// restent donc pas collées à la caméra.
    #[test]
    fn packed_entity_origin_is_centred_on_the_camera() {
        let origin = packed_entity_origin([100.7, 64.2, -3.2]);
        assert_eq!(origin, [84.0, -192.0, -20.0]);
        // 10 blocs derrière la caméra en x et 30 sous elle : dans la fenêtre.
        let behind = [90.0, 34.0, -3.0];
        let rx = behind[0] - origin[0];
        let ry = behind[1] - origin[1];
        let rz = behind[2] - origin[2];
        assert!((0.0..32.0).contains(&rx));
        assert!((0.0..512.0).contains(&ry));
        assert!((0.0..32.0).contains(&rz));
    }

    /// Les UBO des passes items/main font exactement 112 octets : écrire une
    /// structure partielle (MVP seul) laissait `fog_end = 0`, donc un brouillard
    /// total noir (bloc tenu en main et drops invisibles).
    #[test]
    fn scene_uniforms_are_full_112_bytes_and_hand_has_no_fog() {
        assert_eq!(std::mem::size_of::<super::SceneUniforms>(), 112);
        let mvp = [[0.0f32; 4]; 4];
        let hand = super::SceneUniforms {
            mvp,
            fog_color: [0.0, 0.0, 0.0, 1.0],
            fog_start: 0.0,
            fog_end: 1.0e9,
            fog_kind: 0,
            fog_param: 0.0,
            camera_pos: crate::render::models::HAND_ORIGIN,
            day_light: 1.0,
        };
        assert!(hand.fog_end > hand.fog_start, "pas de brouillard sur la main");
        assert_eq!(hand.day_light, 1.0, "main en pleine lumière");
    }

    /// Une seule plage (ou aucune) reste inchangée.
    #[test]
    fn merge_index_ranges_handles_empty_and_single() {
        let mut empty: Vec<(u32, u32)> = Vec::new();
        merge_index_ranges(&mut empty);
        assert!(empty.is_empty());
        let mut single = vec![(42, 6)];
        merge_index_ranges(&mut single);
        assert_eq!(single, vec![(42, 6)]);
    }

    /// Culling des entités/BE : sphère hors frustum ou entièrement au-delà du
    /// brouillard rejetée ; sphère visible ou proche conservée.
    #[test]
    fn sphere_culled_by_frustum_and_fog() {
        let mvp = [
            [0.001, 0.0, 0.0, 0.0],
            [0.0, 0.1, 0.0, 0.0],
            [0.0, 0.0, 0.001, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let frustum = Frustum::from_mvp(&mvp);
        let cam = [0.0, 4.0, 0.0];
        // Loin derrière la caméra (le frustum va vers +z) : rejetée.
        assert!(sphere_culled(
            Some(&frustum),
            [0.0, 4.0, -500.0],
            ENTITY_CULL_RADIUS,
            cam,
            1000.0,
            true
        ));
        // Devant la caméra : conservée.
        assert!(!sphere_culled(
            Some(&frustum),
            [0.0, 4.0, 100.0],
            ENTITY_CULL_RADIUS,
            cam,
            1000.0,
            true
        ));
        // Entièrement au-delà de la fin du brouillard linéaire : rejetée.
        assert!(sphere_culled(
            None,
            [0.0, 4.0, 300.0],
            2.0,
            cam,
            100.0,
            true
        ));
        // Mais le brouillard exponentiel (sous l'eau) ne coupe pas à `fog_end`.
        assert!(!sphere_culled(
            None,
            [0.0, 4.0, 300.0],
            2.0,
            cam,
            100.0,
            false
        ));
        // Sans frustum connu, aucun rejet par orientation.
        assert!(!sphere_culled(None, [0.0, 4.0, 0.0], 2.0, cam, 100.0, true));
    }

    /// Frustum réaliste (projection 70°, `look_at_rh`) : une entité devant la
    /// caméra n'est pas rejetée, une entité derrière ou très latérale l'est.
    /// Le test historique (`sphere_culled_by_frustum_and_fog`) utilise une
    /// matrice diagonale, insensible à une inversion lignes/colonnes.
    #[test]
    fn frustum_realiste_ne_cull_pas_devant_la_camera() {
        use cgmath::{perspective, Deg, Matrix4, Point3, Vector3};
        let proj = perspective(Deg(70.0), 16.0 / 9.0, 0.1, 1024.0);
        // Caméra à l'origine, regard vers -Z (convention `look_at_rh`).
        let view = Matrix4::look_at_rh(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, -1.0),
            Vector3::new(0.0, 1.0, 0.0),
        );
        let mvp: [[f32; 4]; 4] = (proj * view).into();
        let frustum = Frustum::from_mvp(&mvp);
        // Devant (visible), derrière, sur le côté : seuls les deux derniers
        // doivent être rejetés avec un rayon raisonnable.
        assert!(
            frustum.intersects_sphere([0.0, 0.0, -10.0], 1.0),
            "un point à 10 blocs devant doit être dans le frustum"
        );
        assert!(
            !frustum.intersects_sphere([0.0, 0.0, 10.0], 1.0),
            "un point derrière la caméra ne doit pas intersecter"
        );
        assert!(
            frustum.intersects_sphere([5.0, 0.0, -10.0], 0.5),
            "un mob proche du bord reste visible (rayon 0.5)"
        );
        // Hors champ latéral très large : rejeté.
        assert!(!frustum.intersects_sphere([100.0, 0.0, -10.0], 1.0));
    }

    #[test]
    fn block_entity_radius_covers_beacon_beam() {
        use crate::render::block_entity::BlockEntityKind;
        let beacon = BlockEntityKind::Beacon {
            beam_height: 200.0,
            color: [1.0, 1.0, 1.0],
            sections: Vec::new(),
        };
        assert!(block_entity_cull_radius(&beacon) >= 200.0);
        let chest = BlockEntityKind::Chest {
            variant: crate::render::block_entity::ChestVariant::Normal,
            lid_open: 0.0,
        };
        assert!(block_entity_cull_radius(&chest) >= 2.0);
    }

    /// L'empreinte des items au sol couvre l'**identité d'item** (deux piles de
    /// même bloc visuel mais d'item différent ne partagent pas la géométrie).
    #[test]
    fn item_fingerprint_tracks_item_identity() {
        let mut rng = 3u32;
        let mut items = vec![crate::entity::ItemEntity::spawn_item(
            762, 495, 1, 0, 0, 0, &mut rng,
        )];
        let before = item_fingerprint(&items, 0.0, [0.0; 3]);
        assert_eq!(
            before,
            item_fingerprint(&items, 0.0, [0.0; 3]),
            "stable"
        );
        items[0].item_id = 763;
        assert_ne!(
            before,
            item_fingerprint(&items, 0.0, [0.0; 3]),
            "id d'item suivi"
        );
        items[0].item_id = 762;
        items[0].position.x += 1.0;
        assert_ne!(
            before,
            item_fingerprint(&items, 0.0, [0.0; 3]),
            "position suivie"
        );
        assert_ne!(
            before,
            item_fingerprint(&items, 0.0, [1.0, 0.0, 0.0]),
            "origine suivie"
        );
    }

    /// Construit un mesh factice dont seuls les sommets (et donc les bornes Y)
    /// comptent pour le culling.
    fn fake_mesh_with_ys(ys: &[f32]) -> GreedyMesh {
        let vertices: Vec<GreedyVertex> = ys
            .iter()
            .map(|&y| {
                GreedyVertex::new_packed(
                    [0.0, y, 0.0],
                    [0.0, 0.0],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    [1.0, 1.0, 1.0],
                    1.0,
                    1,
                    0,
                    [1, 1],
                )
            })
            .collect();
        GreedyMesh {
            origin: [0.0; 3],
            opaque_vertices: vertices,
            opaque_indices: Vec::new(),
            opaque_vertex_count: ys.len(),
            opaque_triangle_count: 0,
            cutout_vertices: Vec::new(),
            cutout_indices: Vec::new(),
            cutout_vertex_count: 0,
            cutout_triangle_count: 0,
            transparent_vertices: Vec::new(),
            transparent_indices: Vec::new(),
            transparent_vertex_count: 0,
            transparent_triangle_count: 0,
            vertex_count: ys.len(),
            triangle_count: 0,
            quad_count: 0,
        }
    }

    /// Le budget par défaut reste dans les bornes **moteur** (≤ 64 chunks,
    /// ≤ 8 Mio, ≤ 4 ms) et accepte toujours le premier chunk même s'il dépasse
    /// à lui seul le budget d'octets (progression garantie). Les valeurs
    /// exactes sont un réglage perf (`DEFAULT_UPLOAD_BUDGET`), pas une valeur de
    /// gameplay : le test vérifie les invariants, pas une constante figée.
    #[test]
    fn upload_budget_caps_chunks_and_bytes() {
        let budget = DEFAULT_UPLOAD_BUDGET;
        assert!((1..=64).contains(&budget.max_chunks));
        assert!((1..=8 * 1024 * 1024).contains(&budget.max_bytes));
        assert!(budget.max_ms <= 4);

        // Premier chunk : toujours accepté, même énorme.
        assert!(budget.allows(0, 0, 64 * 1024 * 1024));
        // Tant qu'on reste sous les deux plafonds.
        assert!(budget.allows(1, 0, budget.max_bytes));
        assert!(budget.allows(1, budget.max_bytes - 1, 1));
        // Dépassement d'un octet → différé.
        assert!(!budget.allows(1, 1, budget.max_bytes));
        // Plafond de chunks atteint.
        assert!(!budget.allows(budget.max_chunks, 0, 0));
    }

    /// Les bornes Y viennent des sommets réels (plus la plage `[-64, 384]`) et
    /// un AABB de chunk hors de la projection est bien rejeté.
    #[test]
    fn y_bounds_cull_chunks_outside_frustum() {
        let mesh = fake_mesh_with_ys(&[12.0, 64.5, 300.0]);
        assert_eq!(mesh_y_bounds(&mesh), (12.0, 300.0));
        // Mesh vide : repli conservateur sur la plage monde complète.
        assert_eq!(
            mesh_y_bounds(&fake_mesh_with_ys(&[])),
            (WORLD_MIN_Y, WORLD_MAX_Y)
        );

        // Projection orthographique : x/z sur ~1000 blocs, y sur 0..10.
        let mvp = [
            [0.001, 0.0, 0.0, 0.0],
            [0.0, 0.1, 0.0, 0.0],
            [0.0, 0.0, 0.001, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let frustum = Frustum::from_mvp(&mvp);

        // Chunk de surface (y 0..8) : visible.
        let (min, max) = chunk_world_aabb(sk(0, 0), 0.0, 8.0);
        assert!(frustum.intersects_aabb(min, max));
        // Chunk à y 300..308 : la projection s'arrête à y=10 → éliminé.
        let (min, max) = chunk_world_aabb(sk(0, 0), 300.0, 308.0);
        assert!(!frustum.intersects_aabb(min, max));
        // La plage conservatrice [-64, 384] contient y=0..10 : elle serait
        // restée visible, d'où le gain du culling vertical resserré.
        let (min, max) = chunk_world_aabb(sk(0, 0), WORLD_MIN_Y, WORLD_MAX_Y);
        assert!(frustum.intersects_aabb(min, max));
    }

    /// Le cache d'ordre ne retrie que si la révision de `chunk_data` ou le
    /// chunk de la caméra change ; l'ordre reste arrière → avant.
    #[test]
    fn chunk_order_cache_invalidates_on_revision_or_center() {
        let mut cache = ChunkOrderCache::default();
        let positions = [sk(0, 0), sk(2, 0), sk(1, 0), sk(3, 0)];
        let pos = |i: usize| positions[i];
        let cam = [0.0, 0.0, 0.0];

        assert!(cache.ensure(1, cam, positions.len(), pos));
        assert_eq!(cache.order(), &[3, 1, 2, 0]);
        assert_eq!(cache.rebuilds(), 1);
        // Même révision + même chunk caméra : aucun tri.
        assert!(!cache.ensure(1, cam, positions.len(), pos));
        assert_eq!(cache.rebuilds(), 1);
        // Nouvelle révision de `chunk_data` : retri.
        assert!(cache.ensure(2, cam, positions.len(), pos));
        assert_eq!(cache.rebuilds(), 2);
        // Traversée de frontière de chunk (x 16 → chunk 1) : retri.
        assert!(cache.ensure(2, [16.0, 0.0, 0.0], positions.len(), pos));
        assert_eq!(cache.rebuilds(), 3);
    }

    /// Remplacement en place : `indexed_push_restoring` après un
    /// `indexed_swap_remove` restaure exactement la disposition (aucun re-tri
    /// d'ordre), met à jour la carte des positions et signale seulement un
    /// ajout de nouvelle clé.
    #[test]
    fn remplacement_en_place_conserve_l_ordre_de_chunk_data() {
        use super::{indexed_push_restoring, indexed_swap_remove};
        use crate::world::world::{SectionKey, SectionValueMap};
        let key = |v: u32| SectionKey::at(v as i32, 0, 0);
        let mut list: Vec<u32> = vec![10, 20, 30, 40];
        let mut map: SectionValueMap<usize> = list
            .iter()
            .enumerate()
            .map(|(i, &v)| (key(v), i))
            .collect();
        let index = map.get(&key(20)).copied();
        let old = index.map(|i| indexed_swap_remove(&mut list, &mut map, i, |&v| key(v)));
        assert_eq!(old, Some(20));
        assert_eq!(list, vec![10, 40, 30]);
        let added = indexed_push_restoring(&mut list, &mut map, index, 25, |&v| key(v));
        assert!(!added, "remplacement d'une clé existante");
        assert_eq!(list, vec![10, 25, 30, 40], "ordre d'origine restauré");
        // Même pour la dernière entrée.
        let index = Some(list.len() - 1);
        let _ = indexed_swap_remove(&mut list, &mut map, index.unwrap(), |&v| key(v));
        assert!(!indexed_push_restoring(&mut list, &mut map, index, 99, |&v| key(v)));
        assert_eq!(list, vec![10, 25, 30, 99]);
        // Nouvelle clé : ajout en fin, disposition changée (true).
        assert!(indexed_push_restoring(&mut list, &mut map, None, 50, |&v| key(v)));
        assert_eq!(list, vec![10, 25, 30, 99, 50]);
        for (i, &v) in list.iter().enumerate() {
            assert_eq!(map.get(&key(v)), Some(&i));
        }
    }

    /// Un chunk sans géométrie (pur air) est ignoré par le culling.
    #[test]
    fn empty_chunk_is_skipped() {
        assert!(!chunk_has_geometry(0, 0, 0));
        assert!(chunk_has_geometry(6, 0, 0));
        assert!(chunk_has_geometry(0, 0, 6));
        assert!(chunk_has_geometry(0, 6, 0));
    }

    /// Distance/brouillard : un AABB entièrement au-delà de `fog_end` est
    /// éliminé ; celui qui touche encore la zone visible est conservé.
    #[test]
    fn fog_distance_cut_is_conservative() {
        let (min, max) = chunk_world_aabb(sk(10, 0), 0.0, 8.0); // x 160..176
        let cam = [0.0, 0.0, 0.0];
        assert!(chunk_culled_by_distance(min, max, cam, 100.0));
        assert!(!chunk_culled_by_distance(min, max, cam, 200.0));
        // Un AABB qui contient la caméra n'est jamais éliminé.
        let (min, max) = chunk_world_aabb(sk(0, 0), 0.0, 8.0);
        assert!(!chunk_culled_by_distance(min, max, cam, 0.0));
    }

    /// Construit une carte de révisions à partir de couples (clé, révision).
    fn revisions(pairs: &[(SectionKey, u64)]) -> HashMap<SectionKey, u64> {
        pairs.iter().copied().collect()
    }

    /// Cas 1 : un chunk maillé qui n'a pas encore de buffers → ajout.
    #[test]
    fn plan_chunk_sync_adds_new_chunks() {
        let revs = revisions(&[(sk(0, 0), 1), (sk(1, 0), 2)]);
        let (add, update, remove) = plan_chunk_sync(&revs, &[]);
        assert_eq!(add, vec![sk(0, 0), sk(1, 0)]);
        assert!(update.is_empty());
        assert!(remove.is_empty());
    }

    /// Cas 2 : mesh re-maillé (révision plus récente) → mise à jour.
    #[test]
    fn plan_chunk_sync_updates_changed_revision() {
        let revs = revisions(&[(sk(0, 0), 7)]);
        let (add, update, remove) = plan_chunk_sync(&revs, &[(sk(0, 0), 3)]);
        assert!(add.is_empty());
        assert_eq!(update, vec![sk(0, 0)]);
        assert!(remove.is_empty());
    }

    /// Cas 3 : chunk déchargé / mesh disparu → retrait.
    #[test]
    fn plan_chunk_sync_removes_unloaded_chunks() {
        let revs = revisions(&[]);
        let (add, update, remove) = plan_chunk_sync(&revs, &[(sk(-2, 3), 1)]);
        assert!(add.is_empty());
        assert!(update.is_empty());
        assert_eq!(remove, vec![sk(-2, 3)]);
    }

    /// Cas 4 : rien n'a changé → aucune opération.
    #[test]
    fn plan_chunk_sync_keeps_unchanged_chunks() {
        let revs = revisions(&[(sk(0, 0), 5), (sk(2, -1), 9)]);
        let existing = [(sk(0, 0), 5), (sk(2, -1), 9)];
        let (add, update, remove) = plan_chunk_sync(&revs, &existing);
        assert!(add.is_empty() && update.is_empty() && remove.is_empty());
    }

    /// Cas 5 : mélange des trois opérations sur une même passe.
    #[test]
    fn plan_chunk_sync_mixed_operations() {
        // A : révision périmée → update ; B : plus de mesh → remove ;
        // C : nouveau → add ; D : inchangé → rien.
        let revs = revisions(&[(sk(0, 0), 10), (sk(2, 0), 1), (sk(3, 0), 2)]);
        let existing = [(sk(-1, 0), 4), (sk(0, 0), 9), (sk(3, 0), 2)];
        let (add, update, remove) = plan_chunk_sync(&revs, &existing);
        assert_eq!(add, vec![sk(2, 0)]);
        assert_eq!(update, vec![sk(0, 0)]);
        assert_eq!(remove, vec![sk(-1, 0)]);
    }

    /// La purge de la file d'upload utilise l'instantané trié (recherche
    /// binaire) : une clé n'est « à jour » que si la révision GPU est exactement
    /// celle du monde. Une clé sans mesh n'est jamais à jour.
    #[test]
    fn pending_upload_is_current_uses_sorted_snapshot() {
        let revs = revisions(&[(sk(0, 0), 5), (sk(1, 0), 9)]);
        let existing = [(sk(0, 0), 5), (sk(1, 0), 8), (sk(2, 0), 1)];
        assert!(pending_upload_is_current(&existing, &revs, &sk(0, 0)));
        assert!(!pending_upload_is_current(&existing, &revs, &sk(1, 0)));
        // Absent de l'instantané GPU → pas encore uploadé.
        assert!(!pending_upload_is_current(&existing, &revs, &sk(3, 0)));
        // Absent des révisions → mesh disparu.
        let empty = revisions(&[]);
        assert!(!pending_upload_is_current(&existing, &empty, &sk(2, 0)));
    }

    /// Reconstruit les indices globaux depuis les plages rebasées (utilitaire
    /// de test) : vérifie que le découpage ne perd ni ne décale aucun indice.
    fn rebuild_from_ranges(
        rebased: &[u16],
        ranges: &[OpaqueDrawRange],
        section_base_vertex: i32,
    ) -> Vec<u32> {
        let mut out = Vec::with_capacity(rebased.len());
        for range in ranges {
            let first = range.first_index as usize;
            let end = first + range.index_count as usize;
            let base = (range.base_vertex - section_base_vertex) as u32;
            for &local in &rebased[first..end] {
                out.push(base + local as u32);
            }
        }
        out
    }

    /// Section normale : une seule plage, indices inchangés (base 0 relative),
    /// aucune régression pour les 99,99 % de chunks sous la limite.
    #[test]
    fn rebase_opaque_indices_section_normale_une_plage() {
        let indices = [0u32, 1, 2, 0, 2, 3, 4, 5, 6];
        let mut rebased = Vec::new();
        let mut ranges = Vec::new();
        rebase_opaque_indices(&indices, 1000, &mut rebased, &mut ranges);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0].first_index, 0);
        assert_eq!(ranges[0].index_count, indices.len() as u32);
        assert_eq!(ranges[0].base_vertex, 1000);
        assert_eq!(rebased, vec![0u16, 1, 2, 0, 2, 3, 4, 5, 6]);
        assert_eq!(rebuild_from_ranges(&rebased, &ranges, 1000), indices);
    }

    /// **Damier pathologique** : 120 000 sommets (30 000 quads contigus) dans
    /// une seule section. Sans repli, la conversion `as u16` tronquerait les
    /// indices et le rendu serait corrompu. La section doit être découpée en
    /// plusieurs plages u16 valides dont la concaténation restitue exactement
    /// les indices d'origine, sans panic.
    #[test]
    fn rebase_opaque_indices_section_pathologique_decoupee_sans_panic() {
        let mut indices = Vec::with_capacity(30_000 * 6);
        let mut next_vertex = 0u32;
        for _ in 0..30_000 {
            let b = next_vertex;
            indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            next_vertex += 4;
        }
        assert!(next_vertex as usize > U16_VERTEX_LIMIT);

        let section_base_vertex = 12_345;
        let mut rebased = Vec::new();
        let mut ranges = Vec::new();
        rebase_opaque_indices(
            &indices,
            section_base_vertex,
            &mut rebased,
            &mut ranges,
        );

        assert!(
            ranges.len() > 1,
            "une section de 120 000 sommets doit produire plusieurs plages"
        );
        assert_eq!(rebased.len(), indices.len(), "aucun indice perdu");
        assert_eq!(
            ranges.iter().map(|r| r.index_count as usize).sum::<usize>(),
            indices.len(),
            "les plages couvrent exactement la liste d'origine"
        );
        for range in &ranges {
            assert!(range.index_count > 0);
            // Chaque plage tient dans une fenêtre de 65 536 sommets : tous ses
            // indices locaux sont représentables sur 16 bits.
            let first = range.first_index as usize;
            let end = first + range.index_count as usize;
            assert!(rebased[first..end].len() <= indices.len());
            let local_max = rebased[first..end].iter().copied().max().unwrap();
            assert!(
                local_max as usize <= u16::MAX as usize,
                "indice local {local_max} hors u16"
            );
        }
        // Valeurs globales identiques à l'entrée : le rebasage est sans perte.
        assert_eq!(
            rebuild_from_ranges(&rebased, &ranges, section_base_vertex),
            indices
        );
    }

    /// **Damier réel produit par le mesher** : une section de 64 couches en
    /// damier de pierre/air expose toutes les faces (aucun voisin opaque ne
    /// masque), soit bien plus de 65 536 sommets. Vérifie que le mesh réel est
    /// découpé en plages u16 valides sans panic et sans perte d'indice.
    #[test]
    fn mesher_damier_pathologique_rebase_sans_panic() {
        use crate::world::chunk::{Chunk, BLOCK_STONE};
        use crate::world::mesher::greedy::init_test_registry;
        use crate::world::mesher::GreedyMesher;

        init_test_registry();
        // Damier 3D sur 64 couches : chaque bloc de pierre est isolé, ses 6
        // faces sont donc toutes émises (16×16×64/2 × 6 = 49 152 quads).
        let mut chunk = Chunk::new(0, 0);
        for y in 0..64 {
            for x in 0..16 {
                for z in 0..16 {
                    if (x + y + z) % 2 == 0 {
                        chunk.set_block(x, y, z, BLOCK_STONE);
                    }
                }
            }
        }
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        assert!(
            mesh.opaque_vertices.len() > U16_VERTEX_LIMIT,
            "le damier doit dépasser la limite u16 ({} sommets)",
            mesh.opaque_vertices.len()
        );

        let section_base_vertex = 42;
        let mut rebased = Vec::new();
        let mut ranges = Vec::new();
        rebase_opaque_indices(
            &mesh.opaque_indices,
            section_base_vertex,
            &mut rebased,
            &mut ranges,
        );
        assert!(!ranges.is_empty());
        assert_eq!(rebased.len(), mesh.opaque_indices.len());
        assert_eq!(
            rebuild_from_ranges(&rebased, &ranges, section_base_vertex),
            mesh.opaque_indices,
            "le découpage du mesh réel doit restituer exactement les indices"
        );
        // Chaque triangle est contigu (quad du mesher) : toutes les plages
        // doivent être de vraies fenêtres u16.
        for range in &ranges {
            let first = range.first_index as usize;
            let end = first + range.index_count as usize;
            assert!(rebased[first..end].iter().all(|&i| i <= u16::MAX));
        }
    }

    /// Triplets non contigus (saut de plus de 65 536 sommets) : une nouvelle
    /// plage est ouverte avant le saut, jamais d'indice local négatif/tronqué.
    #[test]
    fn rebase_opaque_indices_sauts_ouvrent_de_nouvelles_plages() {
        let indices = [
            0u32, 1, 2, // fenêtre 0
            70_000, 70_001, 70_002, // saut → nouvelle fenêtre
            3, 4, 5, // retour en arrière → nouvelle fenêtre
            140_000, 140_001, 140_002,
        ];
        let mut rebased = Vec::new();
        let mut ranges = Vec::new();
        rebase_opaque_indices(&indices, 0, &mut rebased, &mut ranges);
        assert!(ranges.len() >= 3);
        assert_eq!(rebuild_from_ranges(&rebased, &ranges, 0), indices);
    }

    /// Les indices passent en **u16** tant que le mesh tient sur 16 bits
    /// (mêmes valeurs, 2 octets/indice) et retombent en u32 au-delà.
    #[test]
    fn pack_indices_u16_sous_la_limite_u32_au_dessus() {
        // 4 sommets (2 triangles) : indices représentables sur 16 bits.
        let small: Vec<u32> = vec![0, 1, 2, 0, 2, 3];
        match pack_indices(&small, 4) {
            PackedIndices::U16(v) => {
                assert_eq!(v, vec![0u16, 1, 2, 0, 2, 3], "valeurs d'indices inchangées");
                let packed = PackedIndices::U16(v);
                assert_eq!(packed.format(), wgpu::IndexFormat::Uint16);
                assert_eq!(packed.as_bytes().len(), small.len() * 2, "2 octets/indice");
                assert_eq!(packed.len(), small.len());
            }
            PackedIndices::U32(_) => panic!("4 sommets doivent tenir sur 16 bits"),
        }

        // Limite exacte : 65 536 sommets → indice max 65 535 = u16::MAX → u16.
        match pack_indices(&[0, u16::MAX as u32], U16_VERTEX_LIMIT) {
            PackedIndices::U16(v) => assert_eq!(v, vec![0, u16::MAX]),
            PackedIndices::U32(_) => panic!("65 536 sommets tiennent sur 16 bits"),
        }
        // Un sommet de plus → u32, valeurs intactes.
        match pack_indices(&[0, 65_536, 70_000], U16_VERTEX_LIMIT + 1) {
            PackedIndices::U32(v) => {
                assert_eq!(v, &[0, 65_536, 70_000]);
                let packed = PackedIndices::U32(v);
                assert_eq!(packed.format(), wgpu::IndexFormat::Uint32);
                assert_eq!(packed.as_bytes().len(), 3 * 4, "4 octets/indice");
            }
            PackedIndices::U16(_) => panic!("au-delà de 16 bits → u32"),
        }
    }

    /// Décision d'upload : mesh présent → `Upload`, mesh **libéré** (ou jamais
    /// produit) → `NeedsMesh` (re-demande à l'`AsyncMesher`), mesh vide →
    /// `SkipEmpty` (un chunk de pur air ne boucle pas).
    #[test]
    fn upload_decision_mesh_present_libere_ou_vide() {
        crate::world::mesher::greedy::init_test_registry();
        let key = sk(0, 0);
        let mut world = World::with_seed(1);

        // Jamais maillé : `meshes` sans la clé → re-demande (le rendu
        // afficherait du vide sinon).
        assert_eq!(upload_decision(&world, key), UploadDecision::NeedsMesh);

        // Chunk d'air : mesh vide → état stable, aucune re-demande en boucle.
        let arc = std::sync::Arc::new(std::sync::Mutex::new(crate::world::chunk::Chunk::new(0, 0)));
        world.chunks.insert(key.chunk_key(), arc.clone());
        {
            let chunk = arc.lock().unwrap();
            let mesh =
                GreedyMesher::mesh_section_with_borders(&chunk, &NeighborBorders::default(), 0);
            assert_eq!(mesh.vertex_count, 0, "section d'air : mesh vide");
            drop(chunk);
            world.store_section_mesh(key, mesh);
        }
        assert!(world.meshed_sections.contains(&key), "section vide marquée");
        assert!(
            !world.section_mesh_revisions.contains_key(&key),
            "aucune révision GPU pour une section vide"
        );

        // Mesh non vide → upload ; après libération → re-demande, révision intacte.
        let mesh = {
            let mut chunk = arc.lock().unwrap();
            chunk.set_block(0, 4, 0, crate::world::chunk::BLOCK_STONE);
            GreedyMesher::mesh_section_with_borders(&chunk, &NeighborBorders::default(), 0)
        };
        assert!(
            mesh.vertex_count > 0,
            "un bloc de pierre produit des sommets"
        );
        world.store_section_mesh(key, mesh);
        let revision = world.section_mesh_revisions[&key];
        assert_eq!(upload_decision(&world, key), UploadDecision::Upload);

        world.release_section_cpu_mesh(key);
        assert_eq!(upload_decision(&world, key), UploadDecision::NeedsMesh);
        assert_eq!(
            world.section_mesh_revisions[&key], revision,
            "la libération du mesh CPU ne touche pas la révision"
        );

        // `prepare_remesh` remet le chunk sale pour que l'`AsyncMesher` accepte
        // la requête ; un chunk non chargé est refusé.
        assert!(world.prepare_section_remesh(key));
        assert_eq!(upload_decision(&world, key), UploadDecision::NeedsMesh);
        assert!(!world.prepare_section_remesh(sk(9, 9)), "chunk non chargé");
    }
}

/// Ordre des quads translucides back-to-front (`VertexSorting.byDistance` :
/// plus loin d'abord), tie-break déterministe sur l'index d'origine.
///
/// Variante avec tampons réutilisés : les distances² sont calculées **une
/// seule fois** par quad dans `keys` (au lieu d'être recalculées à chaque
/// comparaison par le comparateur, en `O(n log n)`), puis triées et
/// recopiées dans `order`. Les distances nulles/NaN retombent sur
/// `Ordering::Equal` comme la version historique, avec le même tie-break
/// `index` croissant.
pub(crate) fn sort_quad_order_into(
    centroids: &[[f32; 3]],
    cam: [f32; 3],
    keys: &mut Vec<(f32, usize)>,
    order: &mut Vec<usize>,
) {
    keys.clear();
    keys.reserve(centroids.len());
    for (i, p) in centroids.iter().enumerate() {
        let dx = p[0] - cam[0];
        let dy = p[1] - cam[1];
        let dz = p[2] - cam[2];
        keys.push((dx * dx + dy * dy + dz * dz, i));
    }
    keys.sort_unstable_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    order.clear();
    order.extend(keys.iter().map(|&(_, i)| i));
}

/// Version allouante conservée pour les tests et les appelants ponctuels.
pub(crate) fn sort_quad_order(centroids: &[[f32; 3]], cam: [f32; 3]) -> Vec<usize> {
    let mut keys = Vec::new();
    let mut order = Vec::new();
    sort_quad_order_into(centroids, cam, &mut keys, &mut order);
    order
}

impl Renderer {
    /// `LevelRenderer.resortTransparency` (1.20.1) : trie les quads translucides
    /// des sections proches de la caméra (rayon ≤ 2 sections, 15 sections max)
    /// quand la section caméra change. Seul l'index buffer est ré-uploadé ; les
    /// sommets et les centroïdes d'origine ne changent pas.
    pub(crate) fn resort_nearby_translucent(&mut self) {
        let cam = self.camera_pos;
        let center = (
            (cam[0] / 16.0).floor() as i32,
            (cam[1] / 16.0).floor() as i32,
            (cam[2] / 16.0).floor() as i32,
        );
        if self.translucent_sort_center == Some(center) {
            return;
        }
        self.translucent_sort_center = Some(center);

        let dist2 = |p: [f32; 3]| {
            (p[0] - cam[0]).powi(2) + (p[1] - cam[1]).powi(2) + (p[2] - cam[2]).powi(2)
        };

        let mut candidates: Vec<(f32, usize)> = Vec::new();
        for (i, c) in self.chunk_data.iter().enumerate() {
            let Some(centroids) = &c.transparent_quad_centroids else {
                continue;
            };
            if centroids.len() < 2 {
                continue;
            }
            let sk = c.chunk_pos;
            if (sk.cx - center.0).abs() > 2
                || (sk.cz - center.2).abs() > 2
                || (sk.sy as i32 - center.1).abs() > 2
            {
                continue;
            }
            let p = [
                sk.cx as f32 * 16.0 + 8.0,
                sk.sy as f32 * 16.0 + 8.0,
                sk.cz as f32 * 16.0 + 8.0,
            ];
            candidates.push((dist2(p), i));
        }
        candidates.sort_unstable_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });

        let queue = std::sync::Arc::clone(&self.queue);
        for (_, i) in candidates.into_iter().take(15) {
            let c = &mut self.chunk_data[i];
            let (Some(centroids), Some(indices)) =
                (&c.transparent_quad_centroids, &c.transparent_quad_indices)
            else {
                continue;
            };
            if indices.len() != centroids.len() * 6 {
                continue;
            }
            sort_quad_order_into(
                centroids,
                cam,
                &mut self.translucent_sort_keys,
                &mut self.translucent_sort_order,
            );
            let reordered = &mut self.translucent_sort_indices;
            reordered.clear();
            reordered.reserve(indices.len());
            for &g in &self.translucent_sort_order {
                reordered.extend_from_slice(&indices[g * 6..g * 6 + 6]);
            }
            let vertex_count = indices.iter().copied().max().unwrap_or(0) as usize + 1;
            let packed = pack_indices(reordered, vertex_count);
            if let Some(index_buffer) = &c.transparent_index_buffer {
                queue.write_buffer(index_buffer, 0, packed.as_bytes());
                c.transparent_index_format = packed.format();
                c.transparent_index_count = packed.len() as u32;
            }
        }
    }
}

/// FNV-1a de la carte tenue (id, couleurs, décorations) : évite de reconstruire
/// l'image et de ré-uploader l'atlas à chaque frame quand rien n'a changé.
fn hand_map_fingerprint(
    map_id: i32,
    colors: &[u8],
    decorations: &[crate::world::map::MapDecoration],
) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    let mut eat = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    };
    for byte in map_id.to_le_bytes() {
        eat(byte);
    }
    for &color in colors {
        eat(color);
    }
    for decoration in decorations {
        eat(decoration.kind.icon());
        eat(decoration.x as u8);
        eat(decoration.y as u8);
        eat(decoration.rot as u8);
        for byte in decoration.name.as_deref().unwrap_or("").bytes() {
            eat(byte);
        }
        eat(0xFF);
    }
    hash
}

#[cfg(test)]
mod translucent_sort_tests {
    use super::sort_quad_order;

    #[test]
    fn tri_quads_loin_vers_proche() {
        let centroids = [[0.0, 0.0, 10.0], [0.0, 0.0, 0.0], [0.0, 0.0, 5.0]];
        assert_eq!(sort_quad_order(&centroids, [0.0, 0.0, 0.0]), vec![0, 2, 1]);
    }

    #[test]
    fn tri_quads_egalite_deterministe() {
        let centroids = [[1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(sort_quad_order(&centroids, [0.0, 0.0, 0.0]), vec![0, 1, 2]);
    }

    /// La version à distances précalculées donne exactement le même ordre
    /// (distance décroissante, puis index croissant) que le comparateur
    /// historique qui recalcule `dist2` à chaque comparaison.
    #[test]
    fn tri_quads_precalcule_egale_reference() {
        use super::sort_quad_order_into;
        let mut centroids = Vec::new();
        let mut state = 0x9E37_79B9u32;
        for _ in 0..500 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (state >> 8) as f32 / 16_777_216.0 * 40.0 - 20.0;
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let y = (state >> 8) as f32 / 16_777_216.0 * 20.0 - 10.0;
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let z = (state >> 8) as f32 / 16_777_216.0 * 40.0 - 20.0;
            // Quelques doublons exacts pour exercer le tie-break.
            if centroids.len() % 37 == 0 && !centroids.is_empty() {
                centroids.push(centroids[centroids.len() - 1]);
            } else {
                centroids.push([x.round() / 2.0, y.round() / 2.0, z.round() / 2.0]);
            }
        }
        let dist2 = |p: [f32; 3], cam: [f32; 3]| {
            (p[0] - cam[0]).powi(2) + (p[1] - cam[1]).powi(2) + (p[2] - cam[2]).powi(2)
        };
        for cam in [[0.0, 0.0, 0.0], [8.5, 4.25, -3.75], [-17.0, 12.0, 9.0]] {
            let mut reference: Vec<usize> = (0..centroids.len()).collect();
            reference.sort_unstable_by(|&a, &b| {
                dist2(centroids[b], cam)
                    .partial_cmp(&dist2(centroids[a], cam))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.cmp(&b))
            });
            let mut keys = Vec::new();
            let mut order = Vec::new();
            sort_quad_order_into(&centroids, cam, &mut keys, &mut order);
            assert_eq!(order, reference);
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : tri back-to-front de 15
    /// sections × 512 quads (cas maximal de `resort_nearby_translucent`),
    /// comparateur historique recalculant `dist2` contre `sort_quad_order_into`
    /// avec distances précalculées et tampons réutilisés.
    #[test]
    #[ignore]
    fn bench_tri_quads_translucides() {
        use super::sort_quad_order_into;
        let mut centroids = Vec::with_capacity(512);
        let mut state = 0x1234_5678u32;
        for i in 0..512 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (state >> 8) as f32 / 16_777_216.0 * 16.0 + (i % 16) as f32;
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let y = (state >> 8) as f32 / 16_777_216.0 * 16.0;
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let z = (state >> 8) as f32 / 16_777_216.0 * 16.0;
            centroids.push([x, y, z]);
        }
        let cam = [8.3, 22.7, -4.1];
        let dist2 = |p: [f32; 3]| {
            (p[0] - cam[0]).powi(2) + (p[1] - cam[1]).powi(2) + (p[2] - cam[2]).powi(2)
        };
        let rounds = 200usize;
        let sections = 15usize;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            for _ in 0..sections {
                let mut order: Vec<usize> = (0..centroids.len()).collect();
                order.sort_unstable_by(|&a, &b| {
                    dist2(centroids[b])
                        .partial_cmp(&dist2(centroids[a]))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.cmp(&b))
                });
                std::hint::black_box(&order);
            }
        }
        let naive_ms = start.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        let mut keys: Vec<(f32, usize)> = Vec::new();
        let mut order: Vec<usize> = Vec::new();
        let mut best = f64::INFINITY;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for _ in 0..rounds {
                for _ in 0..sections {
                    sort_quad_order_into(&centroids, cam, &mut keys, &mut order);
                    std::hint::black_box(&order);
                }
            }
            best = best.min(start.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
        }
        assert_eq!(order.len(), centroids.len());
        println!(
            "bench_tri_quads_translucides (15×512 quads) : comparateur historique {:.4} ms → précalcul + tampons réutilisés {:.4} ms (×{:.2})",
            naive_ms,
            best,
            naive_ms / best
        );
    }

    /// Mesure reproductible de `plan_chunk_sync` (allocations) contre
    /// `plan_chunk_sync_into` (tampons réutilisés) sur 4 000 sections avec
    /// 32 modifications par frame, et comparaison du hachage par défaut
    /// (SipHash) contre `ChunkHasher` (type `SectionValueMap` du `World`).
    /// Ignoré par défaut.
    #[test]
    #[ignore]
    fn bench_plan_chunk_sync_4000() {
        use super::{plan_chunk_sync, plan_chunk_sync_into, SectionKey};
        use crate::world::world::SectionValueMap;
        use std::collections::HashMap;
        let mut revisions: HashMap<SectionKey, u64> = HashMap::new();
        let mut fast_revisions: SectionValueMap<u64> = SectionValueMap::default();
        let mut existing: Vec<(SectionKey, u64)> = Vec::new();
        for i in 0..4000i32 {
            let key = SectionKey::at(i % 40, i / 40, 0);
            revisions.insert(key, 1);
            fast_revisions.insert(key, 1);
            existing.push((key, 1));
        }
        existing.sort_unstable_by_key(|&(k, _)| k);
        let mut add = Vec::new();
        let mut update = Vec::new();
        let mut remove = Vec::new();
        // 32 sections modifiées + 8 retirées + 8 ajoutées.
        for i in 0..32 {
            let key = SectionKey::at(i, 0, 0);
            revisions.insert(key, 2);
            fast_revisions.insert(key, 2);
        }
        for i in 0..8 {
            let key = SectionKey::at(i, 90, 0);
            revisions.remove(&key);
            fast_revisions.remove(&key);
        }
        for i in 0..8 {
            let key = SectionKey::at(200 + i, 100, 0);
            revisions.insert(key, 1);
            fast_revisions.insert(key, 1);
        }
        let rounds = 200;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            let (a, u, r) = plan_chunk_sync(&revisions, &existing);
            std::hint::black_box((&a, &u, &r));
        }
        let old_ms = start.elapsed().as_secs_f64() * 1000.0 / rounds as f64;
        let mut best = f64::INFINITY;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for _ in 0..rounds {
                plan_chunk_sync_into(&revisions, &existing, &mut add, &mut update, &mut remove);
                std::hint::black_box((&add, &update, &remove));
            }
            best = best.min(start.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
        }
        let mut best_fast = f64::INFINITY;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for _ in 0..rounds {
                plan_chunk_sync_into(
                    &fast_revisions,
                    &existing,
                    &mut add,
                    &mut update,
                    &mut remove,
                );
                std::hint::black_box((&add, &update, &remove));
            }
            best_fast =
                best_fast.min(start.elapsed().as_secs_f64() * 1000.0 / rounds as f64);
        }
        assert_eq!(add.len(), 8);
        assert_eq!(update.len(), 32);
        assert_eq!(remove.len(), 8);
        println!(
            "bench_plan_chunk_sync_4000 : avec allocation {:.3} ms → tampons réutilisés SipHash {:.3} ms (×{:.2}) ; ChunkHasher {:.3} ms (×{:.2} vs SipHash)",
            old_ms,
            best,
            old_ms / best,
            best_fast,
            best / best_fast
        );
    }

    /// Les helpers indexés maintiennent `map` exactement synchronisé avec la
    /// liste à travers ajouts, remplacements en place et `swap_remove`.
    #[test]
    fn indexed_chunk_data_maintient_la_carte_des_positions() {
        use super::{indexed_push_restoring, indexed_swap_remove};
        use crate::world::world::{SectionKey, SectionValueMap};
        let key = |n: i32| SectionKey::at(n, 0, 0);
        let mut list: Vec<(SectionKey, i32)> = Vec::new();
        let mut map: SectionValueMap<usize> = SectionValueMap::default();
        for i in 0..8 {
            assert!(indexed_push_restoring(
                &mut list,
                &mut map,
                None,
                (key(i), i),
                |e| e.0,
            ));
        }
        // Retrait au milieu (élément déplacé depuis la fin) puis restauration.
        let removed = indexed_swap_remove(&mut list, &mut map, 2, |e| e.0);
        assert_eq!(removed, (key(2), 2));
        assert!(!indexed_push_restoring(
            &mut list,
            &mut map,
            Some(2),
            (key(2), 22),
            |e| e.0,
        ));
        // Remplacement de la dernière entrée (index == len après retrait).
        let last = list.len() - 1;
        let _ = indexed_swap_remove(&mut list, &mut map, last, |e| e.0);
        assert!(!indexed_push_restoring(
            &mut list,
            &mut map,
            Some(last),
            (key(9), 9),
            |e| e.0,
        ));
        assert_eq!(list.len(), 8);
        assert_eq!(map.len(), list.len());
        for (i, e) in list.iter().enumerate() {
            assert_eq!(map.get(&e.0), Some(&i), "position de {:?}", e.0);
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : retrait en lot de la moitié de
    /// 6000 sections, ancien parcours linéaire (`iter().position`) contre
    /// carte d'index O(1).
    /// `cargo test --bin minecraft_rs --profile test bench_chunk_data_removal -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_chunk_data_removal() {
        use super::indexed_swap_remove;
        use crate::world::world::{SectionKey, SectionValueMap};
        let n = 6000i32;
        let keys: Vec<SectionKey> = (0..n).map(|i| SectionKey::at(i, 0, 0)).collect();
        let mut remove: Vec<SectionKey> = keys.iter().copied().step_by(2).collect();
        remove.sort_unstable();
        let mut best_old = f64::INFINITY;
        for _ in 0..5 {
            let mut list: Vec<(SectionKey, i32)> = keys.iter().map(|&k| (k, 0)).collect();
            let start = std::time::Instant::now();
            for key in &remove {
                if let Some(i) = list.iter().position(|e| e.0 == *key) {
                    list.swap_remove(i);
                }
            }
            best_old = best_old.min(start.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(list.len());
        }
        let mut best_new = f64::INFINITY;
        for _ in 0..5 {
            let mut list: Vec<(SectionKey, i32)> = keys.iter().map(|&k| (k, 0)).collect();
            let mut map: SectionValueMap<usize> = SectionValueMap::default();
            for (i, e) in list.iter().enumerate() {
                map.insert(e.0, i);
            }
            let start = std::time::Instant::now();
            for key in &remove {
                if let Some(&i) = map.get(key) {
                    indexed_swap_remove(&mut list, &mut map, i, |e| e.0);
                }
            }
            best_new = best_new.min(start.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(list.len());
        }
        println!(
            "bench_chunk_data_removal ({} retraits / {n}) : linéaire {:.3} ms → indexé {:.3} ms (×{:.1})",
            remove.len(),
            best_old,
            best_new,
            best_old / best_new
        );
    }
}

#[cfg(test)]
mod bench_sync_atlas_metadata {
    use crate::world::mesher::greedy::{
        atlas_layer_generation, register_atlas_layer, snapshot_atlas_layers,
    };

    /// **Mesure reproductible** (`#[ignore]`) : coût par frame de
    /// `sync_vertex_metadata` avant/après le saut par génération. L'ancien
    /// chemin verrouillait la table globale et recopiait tous les rectangles à
    /// chaque frame ; le nouveau lit une génération atomique et ne recopie que
    /// si le mesher a ajouté une couche.
    /// `cargo test --bin minecraft_rs --profile test bench_sync_atlas_metadata -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_sync_atlas_metadata() {
        // Table réaliste : 1 024 rectangles (blocs/faces/états variés).
        for i in 0..1024u32 {
            register_atlas_layer(
                60_000 + (i % 64) as u16,
                [i as f32 * 0.0001, 0.0],
                [i as f32 * 0.0001 + 0.01, 0.01],
            );
        }
        let mut scratch = Vec::new();
        let _ = snapshot_atlas_layers(&mut scratch);
        let layers = scratch.len();
        let iterations = 100_000usize;

        let t = std::time::Instant::now();
        let mut acc = 0usize;
        for _ in 0..iterations {
            let g = snapshot_atlas_layers(&mut scratch);
            acc ^= g as usize ^ scratch.len();
        }
        let old_ms = t.elapsed().as_secs_f64() * 1000.0;

        let t = std::time::Instant::now();
        let mut acc2 = 0usize;
        let mut current = 0u64;
        for _ in 0..iterations {
            let g = atlas_layer_generation();
            if g != current {
                current = snapshot_atlas_layers(&mut scratch);
                acc2 ^= scratch.len();
            }
        }
        let new_ms = t.elapsed().as_secs_f64() * 1000.0;
        std::hint::black_box((acc, acc2, current));
        assert!(new_ms > 0.0);
        println!(
            "[RENDU] sync_vertex_metadata ({layers} couches, {iterations} frames) : snapshot à chaque frame {old_ms:.2} ms → saut par génération {new_ms:.2} ms (×{:.1})",
            old_ms / new_ms.max(1e-6)
        );
    }
}
