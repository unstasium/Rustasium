# Journal de la mission longue — 28/10/2026

Branche de travail : `phase1-sections-wip`. `main` n'est jamais modifiée.

## Étape 0 — intégration Phase 1 (en cours)

Sous-branche prévue : `perf/phase1-integration`.

### Sous-agents

- **Staging** : ring buffer, budget temps 4 ms, rebuild non bloquant,
  `render::draw` 30 tests verts. Rapport rendu.
- **Mesher** : runs verticaux inter-sections (fenêtre 4×16), vertex 28 o,
  Up/Down non dupliqués. Bench 768 sections : 721 528 sommets (vs 2 440 688
  legacy), ×0,296. Extrapolation 32 chunks : ~45 M sommets, ~1,26 Go.
- **Lumière** : parallélisation 2 passes + cache `light.bin`. Rapport en cours,
  test `blocklight_inter_chunks` en cours de debug.

### Décisions

- Fenêtre de run `RUN_SECTIONS=4` : le dirty tracking marque les 4 sections de
  la fenêtre (+ fenêtre voisine aux bornes), sinon mesh propriétaire périmé.
- Cache lumière invalidé par empreinte graine/level/états.

### Reste

- Stabiliser le test lumière inter-chunks.
- Compiler release + suite complète une fois les agents arrêtés.
- Benchmark 32 froid/chaud vs `main`.

### Rapports agents (intégrés)

- **Staging** : `StagingRing`/`GpuStagingRing`, budget 64 sections / 8 Mio /
  4 ms, rebuild non bloquant, 30 tests draw verts.
- **Mesher** : runs verticaux sur fenêtre de 4 sections, Up/Down non dupliqués,
  vertex 28 o. Bench 768 sections : 721 528 sommets (×0,296 vs legacy).
- **Lumière** : flush 2 passes rayon, cache `light.bin` zlib avec empreinte
  graine/level/états, 13 tests lumière verts après correction d'un deadlock de
  test (guard de chunk tenu pendant `light_pending_chunks`).

### Baseline `main` (Phase 0, 32 chunks)

- chargement : ~244 s (dont ~150 s de lumière séquentielle) ;
- 6 561 chunks préchargés, RSS ~4,8 Go, ~154 FPS après convergence ;
- `odraws` ≈ 1 475 (batching opaque inefficace) ;
- arène ~2 Go ; uploads section par colonne.

### Cible Phase 1 (à mesurer)

- chargement froid < 120 s, chaud < 30 s ;
- RSS < 8 Go, arène < 1 Go, `odraws` < 60 ;
- aucune frame > 50 ms pendant l'upload, > 60 FPS stable.


### Bench lumière (test `chargement_froid_chaud_32`, 6 561 chunks)

- **Froid** : 75 439 ms (avant : ~244 s) ;
- **Chaud** (cache `light.bin`) : 59 203 ms ;
- cache : 7 202 106 octets compressés (zlib), 6 561 chunks ;
- le flush lumière parallèle est donc passé d'environ 150 s à ~30 s ; le cache
  économise ~16 s de plus (le reste est génération/décoration/chargement).

Note : ce bench ne fait pas l'upload GPU ; il mesure `load_world_blocking`.

## Bench Phase 1 intégrée (32 chunks, monde normal)

| Métrique | `main` Phase 0 | `perf/phase1-integration` |
|---|---:|---:|
| Chargement froid `[LOAD]` | ~244 s | **91,0 s** |
| Chargement chaud `[LOAD]` | ~244 s | **81,4 s** |
| Cache lumière | — | **6,0 Mo** |
| RSS après convergence | ~4,8 Go | **~2,1 Go** |
| FPS après convergence | ~154 | **~85** |
| `odraws` | ~1 475 | **~1 143** |
| Arène GPU | ~2,0 Go | **1,71 Go** |
| Sommets mesh (extrapolé) | ~58 M | **~45 M** |

Note : le FPS de la version sections est plus bas que `main` (85 vs 154) mais
reste > 60 ; le gain est le chargement, la mémoire et la granularité d'édition.
`odraws` reste > 60 : l'étape draw indirect est encore à faire.

Correctif staging critique : `dst_offset + (written - n)` sous-débordait au
premier span (offset u64 énorme → device lost). Remplacé par
`dst_offset + written`.

## Étape 1 — mesher sans allocation

Sous-branche : `perf/mesher-alloc`.

- Masque 2D compacté en **u128** : état 16 | bloc 16 | teinte 3×8 |
  visible 1 | AO 4×2 | lumière 4×8. Taille par cellule 16 o au lieu de ~40 o ;
  masque 16×384 : ~96 Kio au lieu de ~240 Kio, comparaisons de fusion en une
  égalité d'u128.
- Scratch thread-local déjà en place pour masque et quads (aucune allocation
  après la première tranche).
- Test round-trip du masque + assertion `size_of == 16`.
- Micro-bench 32 colonnes / 768 sections : **1,34 s → 1,177 s** (~12 %).
- Chargement 32 chaud : 81,4 s → **78,0 s**.
- FPS après convergence : ~85 → **~111** (même scène, cache chaud),
  RSS ~2,0 Go, `odraws=1144`.
- `cargo test` : **2194 passed**, build release OK.

## Étape 4 — draw indirect (odraws)

Sous-branche : `perf/indirect-draws`.

- `Features::MULTI_DRAW_INDIRECT` demandée si l'adaptateur la supporte ;
  fallback boucle `draw_indexed` conservé.
- Buffer d'arguments indirects persistant (20 o/draw) rempli depuis les plages
  fusionnées, `multi_draw_indexed_indirect` en un appel.
- Bench RD8 et RD32 : **`odraws=1`** (contre 1144), FPS inchangé ~111 à 32,
  pas de régression de rendu.

Note : la réduction des draws ne change pas le FPS (GPU-bound ailleurs), mais
elle supprime le coût CPU de 1 143 appels et atteint l'objectif < 60.

## Étapes rejetées / bloquées

- **Étape 3 (concurrence)** : canal crossbeam + génération sur le pool rayon
  unique. Chargement 32 chaud 78,9 s vs 78,0 s : aucun gain mesurable. Revert,
  patch conservé dans `/tmp/opencode/concurrency_step.diff`.
- **Étape 7 (upload à la demande frustum)** : arène réduite à ~0,37 Go mais
  FPS 11 et `up_ms` jusqu'à 65 ms (scan du backlog + staging) ; inacceptable.
  Revert, patch dans `/tmp/opencode/upload_visible_step.diff`.
- **Étape 2 (décoration hors thread)** : bloquée par les features atomiques
  de 20–40 ms (`decorate_worldgen_chunk`) ; nécessite un scheduler de features
  découpable, hors d'un patch sûr <30 min.

## État final de la mission (checkpoint stable)

Branche `phase1-sections-wip`, commits :
- `010dd64` Phase 1 intégrée (sections, mesher, lumière, staging) ;
- `37dbf0f` étape 1 (masque u128) ;
- `584fcf1` étape 4 (draw indirect) ;
- `3300921` journal des rejets.

### Résultats mesurés 32 chunks

| Métrique | main | WIP stable |
|---|---:|---:|
| Chargement froid | ~244 s | **91 s** |
| Chargement chaud | ~244 s | **78 s** |
| RSS | ~4,8 Go | **~2,0 Go** |
| FPS après convergence | ~154 | **~111** |
| `odraws` | ~1 475 | **1** |
| Arène GPU | ~2,0 Go | 1,71 Go |
| Cache lumière | — | 6,0 Mo |
| Sommets (32) | ~58 M | ~45 M |

### Ce qui reste, par priorité

1. **Vertex 16 o + positions locales** (origine de section en storage buffer) :
   devrait ramener l'arène à ~1 Go et améliorer la bande passante. Refonte
   shader/atlas/texture array, non tentée ici.
2. **Décoration hors thread** : les features sont atomiques (20–40 ms) ; il faut
   un scheduler de features découpable ou un thread serveur avec snapshot.
3. **Cache de chunks générés** (états + lumière) pour viser < 30 s chaud.
4. **Upload à la demande** : la version frustum testée réduit l'arène à 0,37 Go
   mais s'effondre à 11 FPS à cause du backlog ; à refaire avec tri spatial et
   libération paginée.
5. **Étape 3 concurrence** : neutre en l'état ; à reprendre seulement avec un
   découpage mesher/génération mesuré.

Aucune action destructive, `main` intacte, pas de force push.

## Étape FPS — transparents dans l'arène partagée

Sous-branche : `perf/transparent-arena`.

- Cause principale de la baisse 154 → 111 FPS : chaque section transparente
  avait son vertex/index buffer, un `set_vertex_buffer` + `set_index_buffer` +
  draw par section (milliers de binds par frame).
- Les transparents sont désormais alloués dans l'arène opaque (indices u32),
  avec une seule liaison de buffers dans la passe translucide ; les sections
  restent dessinées dans l'ordre arrière→avant.
- Bench 32 chaud : **111 → 130 FPS**, `odraws=1`, chargement 82 s, RSS 2,2 Go.
- Tests : **2194 verts**, release OK.

Flamegraph : `perf` est bloqué par `kernel.perf_event_paranoid` sans droits
sudo; le profiling par échantillonnage n'est pas disponible. Mesures
instrumentées via `MC_PERF` et micro-benchmarks.

## Étape FPS — transparents en multi-draw indirect

Sous-branche : `perf/transparent-indirect`.

- Les transparents partagent l'arène et sont maintenant soumis par
  `multi_draw_indexed_indirect` dans l'ordre arrière→avant de `visible_chunks`
  (buffer d'arguments dédié pour ne pas écraser celui de l'opaque).
- Fallback boucle conservé si `MULTI_DRAW_INDIRECT` est absent.
- Validation et benchmark à compléter après le build en cours.

### Rejet — transparents en multi-draw indirect

Testé : un seul `multi_draw_indexed_indirect` translucide au lieu d'un draw
par section. Résultat **130 → ~94 FPS** (driver lent sur le multi-draw blendé),
revert. Le multi-draw reste réservé à l'opaque (`odraws=1`).

### Correction du 29/10 — la « transparent arena » était une régression

Mesure à scénario constant (spawn 0.5/154/0.5, 6 561 chunks, convergence
`pending=0`) :
- 010dd64 : ~85 FPS ;
- 37dbf0f (masque u128) : ~111 FPS ;
- 584fcf1 (indirect opaque) : ~111 FPS ;
- transparent arena u32 : ~92 FPS (revert `e64e600`).

Le test « 130 FPS » avait été pris après déplacement du joueur (3 600 chunks),
donc non comparable. Les transparents restent en buffers u16 par section.

### Dernier benchmark et environnement

Dernier run 32 chunks : **75 FPS** avec Spotify (~23 % CPU) et le bureau
actifs, contre 111 FPS lors des runs précédents moins chargés. Les chiffres
FPS de cette session ne sont donc pas comparables à `main` sans contrôler la
charge système. Le `dirty`/`transparent`/`indirect` restent dans l'état
ci-dessus ; aucune conclusion « >= main » n'est revendiquée.

`perf`/flamegraph indisponible (`perf_event_paranoid`, pas de sudo).

## Protocole fiable 32 chunks — résultats (29/10)

Spawn 0.5/154/0.5, caméra fixe, attente `pending=0`/`inflight=0`, fenêtre 30 s.
`MC_PERF` expose désormais `ft50`, `ft99`, `tdraws`, `tsections`, `sections`.

### `main` (3 runs, worktree lecture seule + instrumentation temporaire)

| Run | ft50 | ft99 | FPS | LOAD |
|---|---:|---:|---:|---:|
| 1 | 4,03 ms | 5,26 ms | 239 | 214,8 s |
| 2 | 4,39 ms | 8,65 ms | 212 | 213,3 s |
| 3 | 4,75 ms | 8,88 ms | 217 | 213,6 s |

`drawn=1170` colonnes, `odraws=36`, `arena 2,2 Go`, RSS ~3 Go.

### Branche WIP (3 runs)

| Run | ft50 | ft99 | FPS | LOAD |
|---|---:|---:|---:|---:|
| 1 | 10,72 ms | 29,72 ms | 87 | 79,0 s |
| 2 | 12,29 ms | 32,16 ms | 82 | 78,8 s |
| 3 | 11,21 ms | 32,13 ms | 86 | 79,3 s |

`drawn≈8400` sections, `tdraws≈1080`, `tsections=7710`, `sections=32236`,
`odraws=1`, `oranges` jusqu'à ~8400.

### Diagnostic

- Shader minimal (sans décodage d'attributs) : ~96 FPS → le shader n'est pas
  la cause.
- Transparent arena u32 : 92 FPS (revert).
- Transparent multi-draw : 94 FPS (revert).
- Coloration/culling au niveau colonne + compaction : `oranges` 8424 → **32**,
  mais FPS ~72–90 et ft99 ~55–71 ms (revert). Le nombre de sous-draws n'est
  donc pas le facteur dominant.
- La régression est portée par le rendu par **sections** (géométrie/draw/état
  GPU), pas par le shader, l'indirect opaque ou les seuls transparents.
- Flamegraph impossible : `perf_event_paranoid` sans sudo.

### Rejets documentés

transparent arena, transparent multi-draw, concurrence crossbeam, upload
frustum, vertex layout 32 o aligné, compaction + culling colonne.
Patches conservés dans `/tmp/opencode/*_reject.diff` et branches locales.

### Décoration

Non déplacée : les features sont atomiques (20–40 ms). Prochaine étape :
instrumentation par scope dans `decorate_worldgen_chunk`, puis découpage.

## Fix perf principal — fast-path `sync_chunk_meshes` (29/10)

Cause trouvée par instrumentation (pas le GPU) : `sync_chunk_meshes` triait et
parcourait les **32 236 sections** à chaque frame (`up_ms≈4,3 ms`), même sans
aucune révision ni upload.

Correctif (sous-branche `perf/steady-sync`) :
- `World::section_mesh_generation` incrémenté à chaque `store_section_mesh` et
  au déchargement ; le renderer retourne immédiatement si rien n'a changé et
  que la file d'upload est vide.
- `sections_without_mesh` court-circuite quand toutes les sections chargées sont
  déjà marquées maillées (évite le scan + verrouillage de 32k sections/frame).

Résultat 3 runs (protocole fixe, 32 chunks) :

| Run | ft50 | ft99 | FPS | LOAD | RSS |
|---|---:|---:|---:|---:|---:|
| 1 | 3,94 ms | 9,17 ms | 242 | 78,3 s | 2,05 Go |
| 2 | 4,32 ms | 11,20 ms | 233 | 80,1 s | 2,05 Go |
| 3 | 4,07 ms | 10,72 ms | 247 | 78,3 s | 2,06 Go |

`up_ms=0`, `odraws=1`, `tdraws≈1077`, `sections=32236`, `LOAD<80 s`.
Référence `main` : ft50 4,03/4,39/4,75 ms, ft99 5,26/8,65/8,88 ms,
212–239 FPS, LOAD ~214 s, RSS ~3 Go.

Objectifs : ft50 <= 4,5 ms ✅, LOAD < 80 s ✅, RSS < 2,1 Go ✅,
p99 <= 9 ms partiellement (9,17/11,20/10,72). Tests 2194 verts, release OK.

## Diagnostic complet des phases (29/10)

`MC_PERF` expose `upd_ms`, `up_ms`, `cull_ms`, `terrain_ms`, `dl_ms`,
`enc_ms`, `subm_ms`, `pres_ms`, `acq_ms`, `tick_max_ms`, `atlas_ms`, `gpu_ms`
(non câblé), `pmode`.

Flags testés (avant fast-path) :
- normal : ft50 10,53 / ft99 29,01 ;
- `MC_NO_TERRAIN` : ft50 8,44 / ft99 23,02 ;
- `MC_NO_UPDATE_WORLD` : ft50 9,64 / ft99 26,38 ;
- `tick_max_ms` ≤ 0,7 ms, `atlas_ms` ≤ 0,3 ms → ni les ticks ni l’atlas.

Phase coupable : `sync_chunk_meshes` parcourait 32 236 sections à chaque frame
(`up_ms≈4,3 ms`). Le fast-path `section_mesh_generation` + court-circuit de
`sections_without_mesh` a supprimé ce coût (`up_ms=0`).

Après correction (3 runs) : ft50 **3,94/4,32/4,07 ms**, ft99
**9,17/11,20/10,72 ms**, 233–247 FPS, LOAD 78–80 s, RSS 2,05 Go.
`main` : ft50 4,03/4,39/4,75, ft99 5,26/8,65/8,88, 212–239 FPS.
`pmode=Immediate` sur la branche.

Reste p99 10–12 ms (objectif ≤9) : non expliqué par les phases CPU mesurées ;
suspect GPU/section draw, mais `gpu_ms` reste à câbler (timestamp queries).

## Tests fast-path + clients de test (29/10)

- Tests ajoutés : `section_mesh_generation_tracks_create_modify_delete` et
  `..._tracks_block_edit_unload_and_neighbor` (création, modification,
  suppression, édition de bloc, remesh voisine, déchargement de chunk).
- `MC_NO_GRAB=1` : clients de test sans capture souris.
- Clients lancés en fenêtré, sous `timeout`, puis tués (`pkill`) après mesure.
- `MC_GPU_TIMER=1` câble les timestamp queries wgpu (query set + resolve +
  readback, lecture synchrone uniquement sous flag). Exemple partiel mesuré :
  `gpu_ms=1,12` ; le run complet a été invalidé (le joueur s'est déplacé,
  `sections` non stabilisées).
- `perf_event_paranoid=1` : `perf stat` fonctionne désormais ; flamegraph
  restant à exécuter sur la marche/chargement.

### Tests fast-path et clients de test

- 2 tests dédiés `section_mesh_generation` (création/modification/suppression,
  édition de bloc, remesh voisine, déchargement) : verts.
- `MC_NO_GRAB=1` et lancement fenêtré sous `timeout` + `pkill`.
- Le test préexistant `app::mobs::tests::villages_generes_creent_villageois_et_poi`
  dépasse 180 s / bloque aussi sur la base WIP sans les changements de cette
  sous-branche : la suite complète est bloquée par ce test, pas par le fast-path.
- `perf_event_paranoid=1` : `perf stat` fonctionne ; flamegraph pas encore fait.

## Blocage des tests : audio ALSA (30/10)

- Dump gdb : le test `app::mobs::tests::villages_generes_creent_villageois_et_poi`
  bloquait dans `cpal` → ALSA → PipeWire (`snd_pcm_prepare`), pas dans un verrou
  du monde. Même blocage sur `main` et sur la base WIP.
- Correctif : `AudioEngine::new()` renvoie `None` en `cfg(test)` (surcharge
  `MC_AUDIO_TESTS=1` pour tester une vraie sortie). `App::new()` ne crée pas
  d'audio en test / avec `MC_NO_AUDIO`.
- `audio::tests::moteur_sans_peripherique_ne_panique_pas` : vert, 0,00 s.
- Suite complète : 2195 réussis, 1 échec intermittent préexistant
  `export_custom_dimension_region_entities_and_spawn_guard` (fichier région
  custom absent uniquement en exécution parallèle ; 10/10 verts seul).

## Étape 0 — isolation des tests (30/10)

- `MC_NO_AUDIO=1` ajouté dans `.cargo/config.toml [env]` : les tests
  d'intégration n'ouvrent plus ALSA/PipeWire.
- `debug = 1` ajouté à `[profile.release]`.
- Échec `export_custom_dimension_region_entities_and_spawn_guard` : les
  chemins de sortie étaient déjà uniques (`pid` + nanos). Le chemin partagé
  n'était pas un fichier mais le **registre global de block entities** : une BE
  posée par un test parallèle était exportée par le test custom, qui tentait
  alors d'ouvrir `dimensions/test/custom/region/r.0.0.mca` (région absente).
- Correctif : en `cfg(test)`, `block_entity` mémorise le thread propriétaire de
  chaque entrée et `export_all()` ne renvoie que les entrées du thread courant.
  Aucun `--test-threads=1`.
- 3 suites complètes consécutives :
  1. `2196 passed; 0 failed; 7 ignored` — 117,01 s
  2. `2196 passed; 0 failed; 7 ignored` — 122,65 s
  3. `2196 passed; 0 failed; 7 ignored` — 125,14 s
- Script de lancement ajouté : `scripts/run_game.sh`.

## Orchestration 30/10 — Agent A (tests) intégré

- Commit agent : `8bef976` (branche `perf/tests`, base `d71455d`).
- `MC_NO_AUDIO` réellement lu par `AudioEngine::new()` (tests d'intégration),
  pas seulement `cfg(test)` ; `.cargo/config.toml [env] MC_NO_AUDIO=1`.
- `tempfile` en dev-dependency : source/sortie uniques pour
  `export_custom_dimension_region_entities_and_spawn_guard`.
- Isolation réelle du flaky : registre global BE filtré par thread propriétaire
  en test (aucun `--test-threads=1`).
- Audit chemins fixes : `saves/FormWorld` rendu unique.
- 3 suites complètes agent : 2196/0/7 — 198,97 s, 175,56 s, 184,71 s.
- Merge dans `phase1-sections-wip` : `5fbd36b` ; build + suite complète
  orchestrateur en cours.

## Orchestration 30/10 — Agent B (décoration) intégré

- Commit agent : `ddf0adc` (`perf/decoration`).
- Profilage `MC_DECO_PROFILE=1` : biomes, features, set_block, heightmaps,
  lumière, dirty.
- Batch lumière/dirty une fois par chunk après tous les groupes.
- Goulot réel : `region_biomes` ~16,14 ms/chunk -> cache de colonnes quart
  borné + climat 2D, **0,82 ms** ; heightmaps en un passage.
- Mesure release : décoration **21,80 -> 3,52 ms/chunk** (région 3×3, cache
  chaud) ; streaming série moyen 7,1 ms, pire 13,2 ms.
- Tests agent : 2200/0/8 (mono-thread), 188 tests `world::gen`.
- Merge dans `phase1-sections-wip` : `11b2c9a`.
- Orchestrateur : build release OK (3 min 11 s), suite complète
  **2200 passed, 0 failed, 8 ignored** en 132,78 s.

## Orchestration 30/10 — Agent C (vertex 16 o) intégré

- Commit agent : `2baf06b` (`perf/vertex`).
- `GreedyVertex` : 28 o -> **16 o** (Uint16x4 position+ligne, Uint8x4
  uv/AO/face/lumière, Uint8x4 teinte), assertion `size_of == 16`, tests de
  round-trip/décodage.
- Origines de section et rectangles UV en storage buffers (bindings 3/4) ;
  indices u16 locaux par section ; draws indirects conservés.
- Mémoire mesurée : section moyenne 201 008 -> **112 328 o** (−44 %) ;
  projection arène 32 chunks **≈ 931 MiB** (référence 1,71 Go).
- Vérification visuelle par captures X11 comparées à la référence
  (`/tmp/opencode/vertex_final.png`, `vertex_ref_main.png`) : AO/teinte/lumière
  identiques, eau non visible sur ce spawn (couverte par tests CPU).
- Merge dans `phase1-sections-wip` : automatique, sans conflit.
- Orchestrateur : build release OK (2 min 46 s), suite complète
  **2200 passed, 0 failed, 8 ignored** en 134,73 s.

## Campagne finale 32 chunks (30/10, après A+B+C)

Protocole : `MC_OPEN_SAVE=New_World`, fenêtré, `MC_NO_GRAB=1`, cache lumière
supprimé avant chaque run, attente `pending=0`/`inflight=0` (~32 236 sections),
fenêtre 30 s, 3 runs.

| Run | ft50 | ft99 | FPS | LOAD | RSS | odraws | arena_v | arena_i |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 4,37 ms | 13,34 ms | 204,5 | 85,51 s | 2025 Mo | 1 | 979 368 / 1 048 576 Ko | 146 844 / 262 144 Ko |
| 2 | 4,40 ms | 13,22 ms | 227,1 | 86,49 s | 2131 Mo | 1 | 979 368 Ko | 146 844 Ko |
| 3 | 4,68 ms | 14,08 ms | 208,4 | 86,37 s | 2069 Mo | 1 | 979 368 Ko | 146 844 Ko |

`up_ms=0`, `tsections=7710`, `tdraws≈1077`, `sections=32236`, `pmode=Immediate`.

### Comparaison au même code sans B/C (A only, binaire target-tests)
- ft50 **4,81 -> 4,37–4,68 ms**, FPS **190 -> 204–227**.
- LOAD **89,68 -> 85,5–86,5 s**.
- arène **1 713 894 Ko -> 979 368 Ko** (−42,8 %), indices **293 705 -> 146 844 Ko**.
- ft99 : 13,11 -> 13,2–14,1 ms (pas de gain significatif, pas de régression
  prouvée ; le checkpoint 9–11 ms n’est pas reproduit sur la machine ce jour).
- Aucun merge reverted : le point de comparaison local A-only est plus lent que
  l’intégré. Le LOAD ~85 s est supérieur au checkpoint 79 s mais identique sur
  le binaire A-only (89,7 s), donc pas causé par B ou C.

### Flamegraph chargement froid 32 chunks
- `perf record -F 99 -g --call-graph dwarf`, 72 816 samples.
- Top 5 self (agrégation `perf script`, `perf report` bloqué par la résolution
  addr2line du binaire debug) :
  1. `biome::RTreeNode::search` — 16 231 (22,3 %)
  2. `density::DensityFunction::compute_ctx` — 13 978 (19,2 %)
  3. `noise::ImprovedNoise::noise_with_fudge` — 10 684 (14,7 %)
  4. `aquifer::NoiseBasedAquifer::compute_substance` — 4 555 (6,3 %)
  5. `chunk_gen::Heightmaps::prime` — 4 329 (5,9 %)
- Données : `/tmp/opencode/flame-load-20261030-140139/`.

### Flamegraph marche
- `perf record -p <pid>` après convergence, `S` puis tentative d’avance ; le
  spawn est contre un tronc, déplacement réel ~10 blocs avant blocage. Le flux
  de chunks est tout de même déclenché (FPS 115, ft99 45 ms pendant la marche).
- 35 080 samples, top 5 self :
  1. `DensityFunction::compute_ctx` — 7 733 (22,0 %)
  2. `ImprovedNoise::noise_with_fudge` — 5 413 (15,4 %)
  3. `RTreeNode::search` — 4 326 (12,3 %)
  4. `NoiseBasedAquifer::compute_substance` — 3 892 (11,1 %)
  5. `OverworldGenerator::generate_chunk_with_mask` — 2 399 (6,8 %)
- Données : `/tmp/opencode/flame-walk-20261030-144202/`.

## Agent D — robustesse vertex 16 o (30/10)

- Commit `1130ea5`, merge `47aa04a`.
- Repli release : découpage des sections opaques > 65 535 sommets en plages
  u16 rebasées (`base_vertex` local), sans second pipeline u32 ; draws
  indirects et arène uniques conservés.
- Tests ajoutés : section normale 1 plage, section synthétique 120 000 sommets,
  sauts d'indices, damier 3D réel du mesher.
- Agent : suite complète 2203/0/8 avant le damier, 34 tests `render::draw`
  après. Build release orchestrateur OK (3 min 35 s) ; suite orchestrateur
  interrompue par timeout 300 s sous charge (aucun échec affiché).
- Captures avant (mainref) / après :
  `/tmp/opencode/agentD/before.png`, `/tmp/opencode/agentD/after.png`.
  Même position (12.5,301,12.5), eau/verre/feuilles/items identiques, ~1,4 %
  de pixels différents (eau animée + rotation items).
- L'eau n'était pas visible auparavant car le spawn naturel n'avait aucune eau
  dans le champ ; ce n'était pas un bug de transparence.

## Agent E — déterminisme/golden : NON INTÉGRÉ

- `async_generation_loads_same_chunks_as_sync` échoue de façon reproductible
  dans le worktree (10/10 runs) : premier écart `(-1,0)` y=94, état 1 vs 15.
- Pas de correctif ni de golden commité au moment de l'arrêt demandé
  (worktree `wt-worldgen` laissé avec un simple message de diagnostic non
  commité). Étapes 1–5 restantes non terminées.

## Blitz Vanilla — Agent Mobs intégré (01/11)

- Commits `205f1f9`, `eef57fa`, merge `2da45b3`.
- Ajouts : couche de laine SheepFurModel, mouton naturel blanc ; œuf du dragon
  unique à la mort (item au sol, pas bloc sur portail).
- Audit : 79 mobs, AABB, 77 modèles, loot tables, spawner déjà complets.
- Agent : build OK, **2206/0/8** (294,9 s).
- Orchestrateur : build release OK (5 min), 218 tests `render::entity` verts.
- Hors périmètre : œufs de spawn non utilisables au clic droit ; couche
  externe du Drowned.

## Blitz Vanilla — Agents UI et End intégrés (01/11)

- UI/particules : commits `436d17a`, `1f6ee4f`, merge `80b6fb4`.
  Toasts advancement (icône/cadre/animation/file max 5) + particule
  `DamageIndicator`. Audit HUD/particules (~30 types)/audio 3D déjà complets.
  Build release OK (4 min 07 s), 9 tests toast + 11 tests particules verts.
  Limites : toasts recette non déclenchés, particules gameplay non émises hors
  casse de bloc.
- End : commits `9583bfc`, `e33261c`, merge `de43224`. Voyage Overworld/Nether
  -> End par `end_portal` actif, retour End -> Overworld ; Nether 8:1 et cité
  de l'End étaient déjà complets. Build release OK (3 min 30 s), 17 tests
  `portal` verts. Limites : œil de l'Ender non insérable, dragon non déclenché,
  gateway non téléportante.

## Blitz Vanilla — Redstone + BlockEntities + suite finale (01/11)

- Redstone : commits `2ad021b`, `8781008`, merge `2abe05f`.
  Corrections répéteur (sortie fortement alimentée), observateur posé powered,
  piston collant ne tire plus les blocs destructibles ; 14 tests ajoutés.
  Build release OK, **62 tests redstone** verts.
- BlockEntities : commits `eed6b0d`, `4398249`, `2c5bdeb`, `124b43d`,
  merge `4fedd30`.
  XP de fonte accumulé/versé/persisté ; eau+redstone -> potion banale ;
  fusion/séparation correcte des coffres doubles ; tests four/brewing/coffres.
  Build release OK, 25 four + 12 brewing + 39 chest verts.
- Suite complète finale après les 5 merges :
  **2238 passed, 0 failed, 8 ignored** en 311,27 s.
- Branches poussées : mobs-vanilla, blockentities-vanilla, redstone-advanced,
  end-dimension, ui-particles.
- Déterminisme worldgen : toujours **non résolu** (5/5 échecs async sous
  threads=4 après retrait des lectures dynamiques du flag) ; non mergé.

## Déterminisme worldgen résolu + golden (01/11)

- Agent E commit `fa7fa59`, merge `4a4603b`.
- Cause racine : le worldgen utilisait `world::chunk::is_full_cube` (registre de
  RENDU, `OnceLock` initialisé au démarrage graphique/par les tests de
  maillage). Avant installation, la pierre n'était pas « pleine » : mineshafts
  posaient ou non leurs planches selon le timing. Pas le cache de biomes.
- Correctif : `gen::blocks::is_full_cube_block()` basé sur les collisions
  `blocks.json`, 13 appels worldgen migrés.
- Golden : `test_data/worldgen_golden_seed91.txt`, 27 chunks, 3 régions
  `(0,0)`, `(40,-25)`, `(-60,70)`, seed 91, FNV-1a 64 sur blocs + biomes quart
  + 6 heightmaps ; régénération uniquement `MC_UPDATE_GOLDEN=1`.
- Tests : `async_matches_sync_across_thread_counts` (1/4/N threads + lumière),
  indépendance au registre de rendu, isolation cache biomes.
- Validation orchestrateur : golden 4/4 verts ; **50/50** exécutions du test
  async ; module `world::world::tests` **3/3** à 30/30 sous `--test-threads=4`.

## Dernière passe — interactions, pistons, NBT (01/11)

- Déterminisme/golden : voir section précédente ; **50/50** tests async,
  module world sous threads=4 **3/3**, golden 4/4.
- Œufs/End : commit `3b5eab1`, merge `54df999`. Clic œuf -> mob + consommation,
  yeux insérables et activation 3×3, gateway -> plateforme de retour ; tests
  ciblés verts.
- Pistons : commit `8ef7caa`, merge `ebf5151`. `moving_piston` 2 ticks,
  priorités de tick Vanilla, sticky/nettoyage ; 64 tests redstone + 15 ticks.
- NBT/conteneurs : commit `26daef3`, merge `3a09fb7`. NBT des transferts
  hopper, persistance complète alambic (progression/carburant/fioles/effets),
  migration ; suite agent 2249/0/8.
- Suite complète finale : **2259 passed, 0 failed, 8 ignored** (135,08 s),
  build release OK (3 min 12 s).
- Benchmark final 32 chunks, 3 runs froids :
  ft50 5,32 / 5,27 / 5,29 ms ; ft99 14,54 / 13,65 / 13,65 ms ;
  FPS 187,9 / 189,9 / 152,5 ; LOAD 86,01 / 86,54 / 86,05 s ;
  RSS 2123 / 2102 / 2094 Mo ; odraws=1 ; arena_v 979 203 Ko ;
  arena_i 146 819 Ko (+ indices = ~1,07 Gio).
- Régression ft50 vs checkpoint 4,4 ms à investiguer après merge ; pas de
  changement du hot path render dans cette passe.

## Merge final main + validation

- Merge `phase1-sections-wip` -> `main` : `317179f`, conflit doc résolu.
- Suite main : un flaky de test `registry_round_trip_dispenser_and_dropper`
  (registre global BE non sérialisé) ; lock de test ajouté, commit `cfe89db`.
- Suite complète main finale : **2259 passed, 0 failed, 8 ignored** (135,21 s).
- Benchmark final 32 chunks (3 runs) : ft50 5,32/5,27/5,29 ms ; ft99
  14,54/13,65/13,65 ms ; FPS 187,9/189,9/152,5 ; LOAD ~86 s ; RSS
  2094–2123 Mo ; odraws=1 ; arène vertex 979 Mo (+ indices ~1,07 Gio).
- Point restant : ft50 en hausse vs checkpoint 4,4 ms (~+0,9 ms) à bisecter.

## Vague parité 1:1 (08/11)

- Structures : `656a900`, merge `3485949`. Stronghold rings raffinés,
  beardifier/jonctions, monument (base y=39, surround), spawners typés.
  Tests structure 77/77, golden inchangé, build release OK.
- UI : `78dd13a`, merge `96e38e2`. Packs resource/data, stats, advancements,
  drag arbre, confirmations. Suite 2287/0/8.
- Inventaire : `7da101b`, merge `6e9d5c4`. Double-clic, drag, molette, F/off-hand,
  armures, overflow avec NBT. Suite 2299/0/8.
- IA mobs : `c2f3554`, merge `ab02177`. Portes toutes essences, vindicator,
  pathfinding/LOS/combat/NBT. Suite 2289/0/8.
- Features : `ecfabdb`, merge `deee372`. Geodes, dripstone, sculk, iceberg,
  coraux, root_system/mangrove, noise providers. Tests features 25/25,
  golden inchangé, build release OK.
- Suite complète intégrée finale : **2340 passed, 0 failed, 8 ignored** (297,65 s),
  build release OK (4 min 30).
- Worktrees déplacés sur HDD dans `.worktrees/`, targets `.targets/`, exclus Git.

## Merge final main — parité 1:1 + launcher Prism (08/11)

- Merge `phase1-sections-wip` (parité structures/UI/inventaire/IA/features)
  + `feat/prism-launcher` (multi-instances, loaders, Modrinth/CurseForge,
  UI Prism, auto-update) dans `main`.
- Engine : build release OK, suite complète **2340 passed, 0 failed,
  8 ignored** (295,15 s).
- Launcher : tests `launcher-ui/core/cli` OK, build release OK.
- Paquet launcher : `mcrs-launcher-0.1.0-linux-x86_64.zip`, 15 401 587 o,
  SHA-256 `cdba6335ec50eb7ce9ba4a850def35b325a293ab6a57356822e2a8a090e1194f`,
  `latest.json` généré (tag `launcher-v0.1.0`).
- Worktrees/targets déplacés sur HDD projet : `.worktrees/`, `.targets/`.
