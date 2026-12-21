# Audit performance du moteur voxel — 28/10/2026

Périmètre : génération, meshing, mémoire, rendu wgpu, culling, parallélisme.
Mesures de référence : monde natif en **32 chunks** (4 225 chunks rendus,
6 561 préchargés avec marge), RTX 3060, release `opt-level=3`, LTO thin.

---

## 1. Résumé exécutif

Le moteur a déjà une base solide : greedy meshing, occlusion de faces,
palette de blocs, lumière par voxel, arène GPU opaque, budget d'upload,
frustum culling, génération et maillage asynchrones.

Les trois vrais plafonds ne sont pas le rendu GPU mais :

1. **le maillage est encore au niveau d'une colonne 16×384×16**, pas d'une
   section 16³. Une édition de bloc remaillé 98 304 voxels.
2. **le mesher alloue un masque temporaire par tranche** (`vec![…]` dans
   `greedy_2d_slice`). Pour un chunk, cela représente environ **20–25 Mo
   d'allocations temporaires** et ~832 allocations. Sur 4 225 chunks, c'est
   ~100 Go de churn d'allocateur au chargement. C'est le gros du démarrage
   de 4 minutes, avant même le GPU.
3. **le batching opaque est inefficace en pratique** : les allocations
   d'indices ont de la réserve, donc les plages ne sont presque jamais
   contiguës. Observé en 32 chunks : `odraws=1475` pour ~1475 chunks dessinés.
   L'arène de 2 Go ne réduit donc pas le nombre de draw calls.

Le rendu CPU est déjà bon (`cull_ms≈0.2–0.4`, `terrain_ms≈0.7–3.6`), mais
le streaming et la mémoire ne passent pas à l'échelle.

---

## 2. Flux actuel

```text
AsyncGenerator (threads dédiés)
    └─ génération terrain (rayon par lot)
         └─ World::update_around_player (thread principal)
              ├─ insertion chunks (budget 8/frame)
              ├─ décoration (1 chunk/frame, 20–40 ms/chunk)
              ├─ lumière
              └─ demandes de mesh

AsyncMesher (thread coordinateur + rayon)
    ├─ copie des bordures 4 voisins sous verrou World
    ├─ GreedyMesher::mesh_chunk_with_borders (colonne entière)
    └─ résultat mpsc

Thread principal
    ├─ sync_chunk_meshes : upload budget 8 chunks / 4 Mio par frame
    ├─ cull_chunks : distance + frustum, ordre mis en cache
    └─ passes wgpu : arène opaque + transparents par chunk
```

---

## 3. Ce qui est déjà implémenté

| Domaine | État |
|---|---|
| Greedy meshing | Oui, fusion par état + bloc + teinte biome + AO + lumière |
| Occlusion de faces | Oui : même bloc ou voisin opaque plein masque la face |
| AO / lumière par sommet | Oui, séparées opaque/transparent |
| Vertex packé | 36 octets (`GreedyVertex`), atlas UV + méta + lumière |
| Palette de blocs | Oui, 8 bits puis 16 bits si >256 états |
| Lumière | 1 octet/voxel, skylight + blocklight |
| Arène GPU opaque | Une arène vertex/index partagée, `write_buffer` |
| Transparents | Buffers persistants par chunk, ordre arrière→avant |
| Upload budget | 8 chunks / 4 Mio par frame |
| Frustum culling | CPU, plans Gribb-Hartmann, AABB avec Y réel |
| Cache d'ordre | Tri distance seulement au changement de chunk caméra |
| Culling entités/BE | Avant génération/upload, sphère + brouillard |
| Génération async | Pool dédié + rayon, backpressure `2×threads` |
| Meshing async | Coordinateur + rayon, bordures copiées hors verrou de chunk |
| Préchargement | Distance de rendu + marge 8, maillage de la zone rendue |
| Maillage initial | Vient d'être parallélisé (rayon) ; pas encore benchmarké |

---

## 4. Goulots d'étranglement

### P0 — mesher : allocations de masque par tranche

`greedy_2d_slice` fait :

```rust
let mut mask = vec![(0u16, 0u16, [1.0f32; 3], false, [1.0f32; 4], [0u8; 4]);
                    dim_u * dim_v];
```

- faces Nord/Sud : 16 tranches de 16×384 cellules ;
- faces Est/Ouest : 16 tranches de 16×384 ;
- faces Bas/Haut : 384 tranches de 16×16.

Soit ~832 allocations par chunk, avec des masques de ~240 Kio pour les
faces verticales. Le contenu du masque (~40 octets/cellule) est jeté après
chaque tranche. En plus, `extract_quads` crée un `Vec` par face et
`mesh_chunk_with_seed` part de `Vec::new()` pour les 4 sorties.

**Correctif** : scratch par thread rayon, capacité maximale réutilisée,
`clear()` + `resize()` ; sortie du mesher via `&mut MeshOutput` ou pool de
buffers. Gain attendu : **2–5×** sur le meshing et suppression d'une grande
partie de la pression allocateur.

### P0 — granularité : colonne entière au lieu de sections 16³

Chaque chunk est une colonne de 16×384×16 = 98 304 voxels. Une édition de
bloc marque `chunk.dirty` et relance le greedy sur les 6 faces de la colonne.
La lumière, les bordures et le mesh complet sont recalculés.

**Correctif** : découper en sections de rendu 16³ (24 sections par colonne),
avec une section vide = aucun stockage/mesh. Une édition ne salit que la
section touchée + les sections adjacentes sur les bords (et les sections
diagonales si l'AO les lit). Gain attendu : **10–50×** sur les éditions,
mémoire divisée pour les sections d'air/sous-sol.

### P0 — décoration sur le thread de rendu

`decorate_pending_limited(1)` reste sur le thread principal. Mesuré :
20–40 ms/chunk. Une frame à 60 FPS dure 16,6 ms. Même à 1 chunk/frame, cela
produit des chutes à 5–15 FPS quand on approche d'une bordure.

**Correctif** : thread serveur dédié (génération + décoration + lumière +
tick) ou queue de décoration découpée en micro-tâches avec deadline. La marge
de 8 chunks masque le cas courant, pas le cas “je vole vers l'infini”.

### P0 — batching opaque non effectif

`merge_index_ranges` ne fusionne que si
`prev_first + prev_count == next_first`. Or `arena_capacity_for` ajoute 25 %
de réserve, donc les plages d'indices ne sont pas contiguës. Résultat :
`odraws` ≈ nombre de chunks visibles.

**Correctifs** :
- allouer les indices **exactement** (pas de réserve) et déplacer le chunk
  au prochain remesh si la taille change ;
- ou pages de 64 Mio avec un tableau d'indices compacté par page ;
- ou dessin indirect par chunk (le GPU ne se soucie plus du CPU), avec
  `draw_indexed_indirect` et un buffer d'arguments.

### P1 — mémoire GPU et upload de tout le monde

À 32 chunks : arène ~2 Go, 6 561 chunks préchargés, ~1 475 dessinés,
~3 000 culled. On uploade donc beaucoup de géométrie jamais dessinée.

**Correctifs** :
- upload à la demande (frustum + distance) et libération des chunks hors
  champ ;
- culling GPU avec buffer d'arguments indirect ;
- arène paginée (pas un buffer de 2 Go qui doit être recopié à la croissance) ;
- staging ring + un seul `copy_buffer_to_buffer` par page et par frame.

### P1 — vertex 36 octets et indices u32

36 octets/sommet, position monde en f32, indices opaques en u32 alors que
beaucoup de chunks tiennent en u16. Une section locale permet :
- position 3×u16 (ou 3×u8 pour 16³) ;
- UV locales u8×2 + couche de texture ;
- teinte u8×3, AO/face/light packés.

Cible : **16–20 octets/sommet**, indices u16 par section. Gain mémoire et
bande passante GPU ~2×.

### P1 — verrous et canaux

- `Arc<Mutex<Chunk>>` par chunk ;
- `World` verrouillé pendant la copie des bordures (quatre colonnes + lumière
  par chunk) ;
- `AsyncMesher` : `std::sync::mpsc` + `Arc<Mutex<HashSet<ChunkKey>>>` ;
- `AsyncGenerator` : `Mutex<Receiver>` partagé entre workers ;
- deux pools (generator dédié + rayon global) qui se disputent les cœurs.

**Correctifs** : snapshots/epochs au lieu de verrous de chunk, bordures
pré-copiées en section 16×16, `crossbeam-channel`/`ArrayQueue`, bitset
atomique pour les clés en attente, un seul pool rayon dimensionné à
`cores - 1`.

### P1 — données de chunk

98 304 octets d'indices + 98 304 octets de lumière par colonne, plus palette
et `HashMap`. 6 561 colonnes ≈ 1,3 Go rien qu'en indices + lumière.
Pistes : sections, lumière en nibbles (2 voxels/octet), palette linéaire
pour les petites palettes, sections vides `None`.

---

## 5. Réponses point par point

### 5.1 Génération et meshing

- **Greedy** : oui, et il inclut l'état, la teinte biome, l'AO et la lumière.
- **Occlusion de faces** : oui, au niveau bloc, y compris les voisins
  horizontaux via `NeighborBorders`.
- **Redondance de vertex** : un quad greedy = 4 sommets, c'est le minimum
  avec des attributs par coin (UV/AO/lumière). La duplication restante vient
  des quads voisins qui ne partagent pas les mêmes attributs. Ne pas faire de
  déduplication par hash (coût > gain) ; compresser le format et utiliser des
  indices u16 par section.
- **Reconstruction** : passer au maillage de section 16³ + scratch réutilisé.
  C'est le levier n°1.

### 5.2 Mémoire et allocation

- `Vec` préalloués : partiellement (palette 32, buffers de sortie non).
- Arènes : oui pour l'opaque, mais une seule grande arène.
- Lock-free : non. `mpsc` + mutex. À remplacer par `crossbeam`/`ArrayQueue`.
- `Arc<Mutex>` : oui, sur les chunks et les meshes CPU. Pour le rendu, les
  meshes CPU sont libérés après upload, mais le verrou reste sur le chemin
  de collecte et de bordure.
- Cible : sections SoA, pool de buffers par worker, staging ring, pages GPU.

### 5.3 Pipeline wgpu

- Aujourd'hui : arène opaque, transparents par chunk, `write_buffer` par
  chunk, atlas 2D, un bind group, draws indexés fusionnés (mais peu efficaces).
- À faire :
  - staging ring + copies groupées ;
  - vertex 16–20 o, indices u16 par section ;
  - culling GPU + `draw_indexed_indirect` ;
  - texture array pour les matériaux (évite l'atlas et le bleeding) ;
  - SSBO pour les métadonnées de chunks et les arguments de draw ;
  - LOD par anneaux de distance.

Les textures 3D/SSBO de voxels sont intéressantes pour le **GPU meshing** ou
l'occlusion, pas pour remplacer le rendu de surface : le greedy produit déjà
les surfaces visibles, alors qu'un raymarch 3D payerait chaque pixel dans la
profondeur.

### 5.4 Culling et parallélisme

- CPU : frustum + distance + AABB Y, ordre caché, culling entités/BE. Bon.
- Manque : occlusion culling (grottes), culling GPU, LOD.
- Parallélisme : AsyncMesher + AsyncGenerator + rayon, mais deux pools et des
  verrous. Un seul pool, files lock-free, budget temps strict.
- Pour le 60+ FPS : réserver un cœur au render, budget meshing ~2 ms/frame,
  upload ~1 ms, décoration hors thread principal.

---

## 6. Plan de refactorisation

### Phase 0 — gains immédiats (1–3 jours)

1. Scratch de masque par worker + buffers de sortie préalloués.
2. Maillage initial parallèle (déjà ajouté).
3. Bordures de section pré-copiées, plus de `Box` par remesh.
4. Fixer le batching : indices exacts ou indirect draws.
5. Instrumenter allocations/mesh et temps par étape.

### Phase 1 — sections (1–2 semaines)

1. `SectionKey { cx, cz, sy }`, sections 16³, `dirty_sections`.
2. Mesh par section + bordures 18³, recalcul des sections adjacentes.
3. Lumière et données par section, sections vides sans allocation.
4. Culling et AABB par section.

### Phase 2 — GPU (2–4 semaines)

1. Vertex 16–20 o + indices u16.
2. Arène paginée + staging ring.
3. Culling GPU compute + indirect.
4. Upload des chunks visibles seulement, libération hors champ.
5. Timestamp queries et profiling GPU.

### Phase 3 — “turfu” (plus long)

1. LOD : 32 chunks pleine résolution, 64 en demi-résolution, 128 en
   imposteurs/merged columns.
2. Occlusion HiZ (depth pyramid de la frame précédente).
3. Meshlets/clusters + visibility buffer.
4. GPU meshing des éditions (compute + append atomique) pour supprimer le
   remesh CPU.

---

## 7. Extraits de code

### 7.1 Sections et dirty tracking

```rust
#[derive(Copy, Clone, Eq, PartialEq, Hash)]
pub struct SectionKey {
    pub cx: i32,
    pub cz: i32,
    pub sy: u8, // 0..24 pour -64..319
}

impl World {
    pub fn mark_block_dirty(&mut self, wx: i32, wy: i32, wz: i32) {
        let cx = wx.div_euclid(16);
        let cz = wz.div_euclid(16);
        let sy = (wy.div_euclid(16) + 4) as u8;

        let lx = wx.rem_euclid(16);
        let ly = wy.rem_euclid(16);
        let lz = wz.rem_euclid(16);

        // La section touchée.
        self.dirty_sections.insert(SectionKey { cx, cz, sy });

        // Les voisines de face : la bordure du mesh change.
        if lx == 0 { self.dirty_sections.insert(SectionKey { cx: cx - 1, cz, sy }); }
        if lx == 15 { self.dirty_sections.insert(SectionKey { cx: cx + 1, cz, sy }); }
        if lz == 0 { self.dirty_sections.insert(SectionKey { cx, cz: cz - 1, sy }); }
        if lz == 15 { self.dirty_sections.insert(SectionKey { cx, cz: cz + 1, sy }); }

        // AO : les diagonales et les sections verticales lisent aussi.
        if ly == 0 { self.dirty_sections.insert(SectionKey { cx, cz, sy: sy.saturating_sub(1) }); }
        if ly == 15 { self.dirty_sections.insert(SectionKey { cx, cz, sy: sy + 1 }); }
    }
}
```

### 7.2 Scratch de mesher réutilisé

```rust
struct MeshScratch {
    mask: Vec<MaskCell>,
    quads: Vec<GreedyQuad>,
    vertices: Vec<GreedyVertex>,
    indices: Vec<u32>,
}

thread_local! {
    static MESH_SCRATCH: std::cell::RefCell<MeshScratch> =
        std::cell::RefCell::new(MeshScratch::default());
}

fn greedy_slice(ctx: &MeshCtx, face: Face, /* ... */) {
    MESH_SCRATCH.with(|cell| {
        let mut s = cell.borrow_mut();
        s.mask.clear();
        s.mask.resize(dim_u * dim_v, MaskCell::EMPTY);
        // ... remplir/consommer sans réallouer ...
    });
}
```

Pour les sorties, utiliser un pool de `GreedyMesh` ou `std::mem::take` avec
remise en pool après upload, plutôt qu'un `Vec::new` par chunk.

### 7.3 Vertex compact (16 octets)

```rust
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PackedVertex {
    pub pos: [u16; 3],   // local section, 1/16 de bloc
    pub uv: [u8; 2],     // 0..=16 dans la texture
    pub layer: u16,      // couche de texture array (bloc + face)
    pub tint: [u8; 3],   // teinte biome
    pub ao_face: u8,     // 2 bits AO + 3 bits face
    pub light: u8,       // skylight << 4 | blocklight
}
const _: () = assert!(std::mem::size_of::<PackedVertex>() == 16);
```

Le shader ajoute l'origine de section :

```wgsl
let origin = section_origin; // storage buffer indexé par draw/instance
let world = origin + vec3<f32>(v.pos) / 16.0;
let uv = vec2<f32>(v.uv) / 16.0; // + fract(quad_size * uv)
let color = textureSample(atlas, samp, vec3(uv, f32(v.layer)));
```

### 7.4 Upload groupé (staging ring)

```rust
// Au lieu de N write_buffer par frame :
// 1) remplir un staging buffer unique avec tous les meshes du lot
// 2) une seule commande de copie par page GPU
encoder.copy_buffer_to_buffer(&staging, src_offset, &arena_vertex, dst_offset, len);
encoder.copy_buffer_to_buffer(&staging, src_offset, &arena_index, dst_offset, len);
```

### 7.5 Culling GPU + draw indirect

```wgsl
struct ChunkDraw {
    aabb_min: vec3<f32>,
    aabb_max: vec3<f32>,
    first_index: u32,
    index_count: u32,
};

@group(0) @binding(0) var<storage, read> chunks: array<ChunkDraw>;
@group(0) @binding(1) var<storage, read_write> draws: array<DrawIndexedIndirect>;
@group(0) @binding(2) var<storage, read_write> counter: atomic<u32>;

@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= arrayLength(&chunks)) { return; }
    if (!frustum_aabb(chunks[i].aabb_min, chunks[i].aabb_max)) { return; }
    // + test HiZ éventuel
    let slot = atomicAdd(&counter, 1u);
    draws[slot] = DrawIndexedIndirect(
        chunks[i].index_count, 1u, chunks[i].first_index, 0, 0u
    );
}
```

Côté Rust : `pass.draw_indexed_indirect(&indirect_buffer, 0)` (ou multi-draw
si la feature est disponible), avec un buffer d'arguments persistant.

### 7.6 File lock-free

```rust
use crossbeam_queue::ArrayQueue;
use std::sync::Arc;

let queue: Arc<ArrayQueue<ChunkKey>> = Arc::new(ArrayQueue::new(4096));
// producteurs : queue.push(key)
// workers     : while let Some(key) = queue.pop() { mesh(key) }
```

Pour le set des clés en attente, préférer un bitset atomique indexé par
position de chunk (ou `dashmap`) à `Mutex<HashSet>`.

---

## 8. Protocole de mesure

- `MC_PERF=1` : `cull_ms`, `terrain_ms`, `entity_ms`, `up_ms`, `odraws`,
  `ecull`, `becull`, `arena_v/i`, `uploads`, `pending`.
- `cargo flamegraph` sur le chargement et sur une édition de bloc.
- `heaptrack`/`dhat` pour compter les allocations du mesher.
- Timestamp queries GPU (à activer dans `init.rs`).
- Scénarios : chargement 32, marche 8 chunks, traversée de frontière,
  édition d'un bloc, ouverture d'inventaire.

Objectif mesurable après Phase 0/1 :
- chargement 32 : **< 60 s** ;
- édition d'un bloc : **< 2 ms** CPU hors upload ;
- 32 chunks : **< 60 draws opaques**, arène **< 1 Go** ;
- streaming en marche : **aucune frame > 20 ms**.
