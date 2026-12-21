# Benchmark Phase 1 — sections 16³

But : mesurer le chargement **32 chunks** froid puis chaud, la mémoire et la
fluidité après les vagues Lumière / Mesh / Staging.

## Pré-requis

```bash
cd /media/eliott/FICHIERS/Projets/Minecraft_Rust
git branch --show-current          # phase1-sections-wip
grep '^renderDistance' options.txt # 32
cargo build --release -p minecraft_rs
```

## Lancement

```bash
pkill -x minecraft_rs || true
MC_OPEN_SAVE=New_World MC_PERF=1 \
  ./target/release/minecraft_rs > /tmp/opencode/bench_phase1.log 2>&1 &
echo $! > /tmp/opencode/bench_phase1.pid
```

## Points de mesure

- `[PRELOAD] rayon … : N chunks prêts en T` : génération + décoration + lumière
  + éventuel maillage initial.
- `[WORLDGEN]` : terrain et décoration.
- `[LOAD] monde prêt en T` : temps perçu par l'utilisateur.
- `[PERF]` : `fps`, `chunks`, `drawn`, `rss`, `meshed`, `uploads`, `pending`,
  `up_frame`, `up_kb`, `cull_ms`, `terrain_ms`, `odraws`, `arena_v/i`.
- Cache lumière : taille de `saves/New_World/light.bin` (ou dimension).
- Nombre de sections : `chunks` dans `[PERF]` (sections non vides) et
  `section_meshes.len()` via logs/tests.

## Scénarios

1. **Froid** : supprimer le cache lumière (s'il existe), lancer, noter
   `[PRELOAD]`, RSS max, `[LOAD]`, puis attendre `pending=0`.
2. **Chaud** : relancer sans supprimer le cache, comparer `[LOAD]`.
3. **Marche** : tenir `W` 8 s, vérifier qu'aucune frame ne dépasse ~20 ms et
   que `pending` reste borné.
4. **Édition** : casser/poser un bloc, vérifier le nombre de sections
   remaillées (`meshed`/`uploads`) et l'absence de remaillage de colonne.

## Critères

- chargement froid 32 : < 120 s (idéal < 60 s) ;
- chargement chaud : < 30 s ;
- rendu stable : > 60 FPS après convergence ;
- aucune frame > 50 ms pendant l'upload ;
- RSS stable < 8 Go.
