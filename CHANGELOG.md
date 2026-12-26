## [Unreleased]


### Moteur : accès bloc monde accéléré (table de chunks FxHash, lecture sans clone d'Arc, palette unique) (×2,21)
- **Table `World::chunks`** (`world/world.rs::ChunkHasher`/`ChunkMap`) : hasher
  rapide dédié aux clés `(i32, i32)` (mélange par rotation/multiplication +
  finaliseur splitmix) à la place de SipHash pour le chemin d'accès bloc le
  plus chaud (physique, rendu, lumière, LOD, IA).
- **Lecture sans clone d'`Arc`** : `World::get_block_world`,
  `World::get_state_world`, `World::get_light_world` et
  `set_state_world_no_update` consultent directement `chunks.get(&clé)` au
  lieu de cloner l'`Arc` (comptage atomique) sous le verrou ; comportement
  identique (0/`FULL_SKY` hors chunk chargé).
- **Palette homogène** (`world/chunk.rs::Chunk::get_at`) : une section dont la
  palette n'a qu'une entrée (air/stone plein) renvoie l'entrée sans lire
  l'index de voxel.
- **Mesure reproductible** (`bench_acces_bloc_monde`, 2 000 000 appels sur une
  zone 5×5 chunks, même machine) : **54,89 ms → 24,80 ms** en
  `get_state_world` (27,4 → 12,4 ns/appel) et **53,56 ms → 24,87 ms** en
  `get_block_world` (26,8 → 12,4 ns/appel), soit **≈ ×2,21**.
- **Tests** : `chunk_hasher_stable_et_distinct_sur_cles_voisines` ; suites
  `world::world::tests` (39 verts, 2 ignorés), `world::chunk::` (26 verts,
  1 ignoré) et `raid` (37 verts).


