# Moteur de densité Vanilla — P2a (`src/world/gen/`)

Port fidèle du moteur de génération de terrain Vanilla **1.20.1** (aléa, bruits,
splines, fonctions de densité, `NoiseRouter`), dans le but de générer un terrain
identique au Vanilla pour une même graine.

## Origine des données (`minecraft_data_json/worldgen/`)

- Source : **`client.jar` officiel 1.20.1** (`sha1 = 0c3ec587af28e5a785c0b4a7b8a30f9a8f78f838`),
  téléchargé via le manifeste Mojang
  (`https://piston-meta.mojang.com/mc/game/version_manifest_v2.json` → JSON de
  `1.20.1` → `downloads.client.url`).
- Extraction : tout `data/minecraft/worldgen/**` (844 fichiers : `noise_settings/`,
  `density_function/`, `noise/`, `biome/`, `multi_noise_biome_source_parameter_list/`,
  `configured_feature/`, `placed_feature/`, `world_preset/`, `structure*`, …) vers
  `minecraft_data_json/worldgen/worldgen/**`. La structure relative
  `data/minecraft/` est conservée : le dossier racine utilisé par le code est
  `minecraft_data_json/worldgen/worldgen` (constante
  `router::DEFAULT_DATA_ROOT`).
- `dimension/overworld.json` (+ `the_nether`, `the_end`) : les jars 1.20.1 **ne
  contiennent pas** `data/minecraft/dimension/**` — les dimensions sont définies
  en code (`world/level/dimension/LevelStem.java`, `worldgen/presets/WorldPresets.java`).
  Les fichiers `dimension/*.json` fournis ici sont la forme « datapack export » de
  ces définitions, extraite telle quelle de `worldgen/world_preset/normal.json`
  (lui-même livré par le client.jar officiel).
- Usage **local** uniquement, même politique que les assets et données déjà
  utilisés par le projet (aucune redistribution).

## Modules et références Java (décompilé, `/home/eliott/mcp_reborn/src/main/java/net/minecraft/`)

| Module Rust | Source Java de référence |
|---|---|
| `rng.rs` | `world/level/levelgen/RandomSupport.java:17-58` (`mixStafford13`, `upgradeSeedTo128bit`, `seedFromHashOf` MD5), `Xoroshiro128PlusPlus.java:22-40`, `XoroshiroRandomSource.java:19-126`, `BitRandomSource.java:7-45`, `LegacyRandomSource.java:20-80`, `util/Mth.java:276-281` (`getSeed`) |
| `noise.rs` | `world/level/levelgen/synth/ImprovedNoise.java:14-106`, `PerlinNoise.java:42-196`, `NormalNoise.java:31-81`, `BlendedNoise.java:62-122`, `SimplexNoise.java:7-79`, `util/Mth.java:494-516` (`lerp`/`smoothstep`) |
| `spline.rs` | `util/CubicSpline.java:131-263` (`Constant`, `Multipoint.apply/create/linearExtend/findIntervalStart`), `util/Mth.java:469-483` (`binarySearch`) |
| `density.rs` | `world/level/levelgen/DensityFunctions.java` (registre complet : `:105-123` marqueurs, `:125-199` constructeurs, `:245-328` `Ap2`, `:438-492` `Clamp`/`Constant`, `:494-546` `EndIslandDensityFunction`, `:575-718` `Mapped`/`Marker`, `:720-785` `MulOrAdd`, `:787-816` `Noise`, `:837-877` `RangeChoice`, `:879-991` `Shift*`, `:993-1070` `Spline`, `:1190-1240` `WeirdScaledSampler`, `:1242-1263` `YClampedGradient`), `DensityFunction.java:12-97`, `NoiseRouterData.java:300-322` (rarity mappers), `NoiseChunk.java:443-608` (sémantique des caches) |
| `router.rs` | `world/level/levelgen/NoiseRouter.java:7-10` (noms/ordre), `NoiseGeneratorSettings.java:18-41`, `NoiseSettings.java:11-51`, `RandomState.java:35-89` (chaîne d'instanciation des bruits), `Noises.java:76-79`, `synth/BlendedNoise.java` + `RandomState.java:77` (source `"minecraft:terrain"`) |
| `mod.rs` | ancien `src/world/gen.rs` (déplacé tel quel, API `TerrainGenerator` inchangée) |

## Types de fonctions de densité

`overworld.json` référence, transitivement, **27 types** (402 nœuds, 34 bruits,
19 fichiers `density_function/`) — **tous supportés** :

`abs, add, blend_alpha, blend_density, blend_offset, cache_2d, cache_once, clamp,
cube, flat_cache, half_negative, interpolated, max, min, mul, noise,
old_blended_noise, quarter_negative, range_choice, shift_a, shift_b, shifted_noise,
spline, square, squeeze, weird_scaled_sampler, y_clamped_gradient`

Sont également supportés hors `overworld` : `constant`, `shift`, `end_islands`,
`cache_all_in_cell`, `beardifier`. Tout type inconnu (ex. `interval_select`,
`slide`, `invert`, `find_top_surface`, `old_blend_offset`, types 1.21+ absents de
1.20.1) produit une erreur claire listant les types supportés
(`density::SUPPORTED_TYPES`).

## Validation

- **Cross-validation Java bit-à-bit** : `/tmp/opencode/refgen/RefGen.java` réimplémente
  depuis les sources décompilées `Xoroshiro128PlusPlus`, `XoroshiroRandomSource`
  (`nextLong`/`nextInt(bound)`/`nextDouble`), `RandomSupport` (dont MD5),
  `LegacyRandomSource`, `ImprovedNoise`, `PerlinNoise`, `NormalNoise`,
  `BlendedNoise`, `SimplexNoise`, `CubicSpline` et `Mth`. Il imprime des constantes
  rejouées par `tests.rs` (`assert_eq!` pour les entiers, comparaison `to_bits`
  pour les flottants, donc bit-à-bit) : 20 `nextLong`, 20 `nextInt(1000)`,
  `nextDouble`, `hashOf` MD5, `getSeed`, valeurs d'`ImprovedNoise`/`NormalNoise`/
  `BlendedNoise`/`SimplexNoise`, 20 `nextLong` legacy, splines (dont imbriquées),
  et le composite réel `overworld/ridges_folded` (shift_a/shift_b + shifted_noise).
  Régénération : `cd /tmp/opencode/refgen && javac RefGen.java && java RefGen > reference.rs`.
- **Parse réel** : `router_parses_and_evaluates_fifty_points` charge
  `noise_settings/overworld.json` + les 19 fichiers de densité + les 34 bruits et
  évalue les 15 champs du routeur sur 50 points (valeurs finies, `final_density`
  dans une plage plausible, présence de solide et de vide).
- **Déterminisme** : `router_is_deterministic` (deux évaluations et deux routeurs
  de même graine ⇒ bits identiques). Aucun `HashMap` n'est itéré pour l'évaluation
  (uniquement des recherches).

### Exemple d'évaluation du routeur (graine 12345, `noise_settings/overworld.json`)

| (x, y, z) | `final_density` | `initial_density_without_jaggedness` | `continents` | `erosion` | `depth` | `ridges` | `temperature` | `vegetation` |
|---|---|---|---|---|---|---|---|---|
| (0, 64, 0) | -0.18769932651119756 | -1.191937598899008 | -0.3991238799624589 | -0.7294018107953409 | -0.12375002354383469 | 0.1569162240932916 | -0.021587423463115298 | 0.6721376541084151 |
| (100, 64, 100) | -0.1539449886790699 | -1.191937598899008 | -0.23604068466381745 | -0.6753493429672702 | -0.12375002354383469 | 0.3210873238617139 | -0.06652782392171444 | 0.6566272592734328 |
| (-500, 100, 300) | 0.05874088692286737 | 4.614924448801958 | 0.15948796702627202 | -0.7480166106310296 | 0.21103370189666748 | -0.35149954406022543 | 0.11659173827731042 | -0.21407488577526493 |
| (12345, 70, -54321) | 0.004305784352116851 | 7.378817295831141 | 0.700634001572233 | -0.031190974403951233 | 0.4350409507751465 | -0.5725413468652711 | 0.3538655028574812 | 0.21187163980217116 |
| (-1234, -40, 4321) | 0.03223044512284673 | 20.81151153314525 | -0.05821362303373138 | -0.45414903584481336 | 0.8537553921341896 | -0.40997934359514765 | 0.3144288297737994 | -0.24482491100932705 |

(assertions bit-à-bit dans `tests.rs::router_evaluation_snapshot`.)

## Limites connues (P2a)

- `legacy_random_source: true` (nether, end, caves, floating_islands) **est
  supporté depuis P7** pour le Nether (`LegacyRandomSource`, fabriques legacy,
  bruits `createLegacyNetherBiome`/`BlendedNoise` legacy — cf. section P7). Le
  preset de biomes `minecraft:the_end` n'est pas porté.
- `interpolated` est transparent en évaluation ponctuelle, comme
  `NoiseInterpolator.compute` hors boucle de `NoiseChunk`. L'interpolation par
  cellule (`NoiseChunk`) et l'aquifère/filons relèvent de P2b ; `flat_cache` est
  mémoïsé par colonne `(x, z)` (les fonctions enveloppées sont y-indépendantes
  dans les JSON Vanilla).
- `PerlinSimplexNoise` n'est référencé que par `Biome.java` (règles de surface),
  pas par le routeur de densité : non porté en P2a.

---

# P2b — du routeur à un chunk rempli (étape NOISE) + biomes

Port de `ChunkStatus.NOISE` : `NoiseChunk` (échantillonnage par cellules
4×8×4 + interpolation trilinéaire), aquifères, filons de minerai, remplissage
du chunk (pierre/deepslate/bedrock/eau/lave/air) et `MultiNoiseBiomeSource`.

## Modules P2b et références Java

| Module Rust | Source Java de référence |
|---|---|
| `noise_chunk.rs` | `NoiseChunk.java` (caches `FlatCache`/`Cache2D`/`CacheOnce`/`CacheAllInCell`, `NoiseInterpolator.java`, `fillSlice`/`selectCellYZ`/`updateFor*`, `preliminarySurfaceLevel`, `NoiseChunk.wrap`), `DensityFunction.java` (`compute`/`mapAll`), `Mth.lerp/lerp2/lerp3` |
| `aquifer.rs` | `Aquifer.java` (`FluidStatus`, `FluidPicker`, `Aquifer.createDisabled`, `Aquifer.NoiseBasedAquifer`) |
| `ore_veinifier.rs` | `OreVeinifier.java` (cuivre 0..50, fer -60..-8, seuils `0.4`/`0.7`/`0.1..0.3`/`0.02`, `vein_gap > -0.3`) |
| `biome.rs` | `Climate.java` (`Parameter`, `ParameterPoint`, `ParameterList`, `RTree`), `OverworldBiomeBuilder.java`, `MultiNoiseBiomeSource.java`, `MultiNoiseBiomeSourceParameterList.java`, `biome/*.json` |
| `chunk_gen.rs` | `NoiseBasedChunkGenerator.java` (`fillFromNoise`/`doFill`, `getBaseHeight`/`iterateNoiseColumn`, `createFluidPicker`), `NoiseGeneratorSettings.java`, `SurfaceRules.VerticalGradientConditionSource` (règles `bedrock`/`deepslate` de `surface_rule`), `VerticalAnchor.java` |
| `blocks.rs` | IDs Prismarine 1.20.1 manquants dans `world/chunk.rs` (deepslate, bedrock, lave, granite, tuff, minerais) |

### Ce qui est porté

1. **`NoiseChunk`** : `cellWidth × cellHeight × cellWidth` (4×8×4) avec
   `fillSlice` (2 tranches x), `selectCellYZ`, `updateForY/X/Z` et interpolation
   trilinéaire ; les marqueurs du graphe sont remplacés par des nœuds locaux au
   chunk (`ChunkInterpolator`/`ChunkFlatCache`/`ChunkCache2D`/`ChunkCacheOnce`/
   `ChunkCellCache`) via `map_all` + `NoiseChunk.wrap`. `flat_cache` est rempli
   sur la grille quart `(noiseSizeXZ+1)²` ; `cache_all_in_cell` remplit
   `4×8×4` valeurs par cellule (`fillAllDirectly`).
   Le mappage mémoïse par nœud d'origine : les références multiples (`Holder`)
   vers une même fonction nommée partagent un seul wrapper (les valeurs sont
   identiques, la construction passe de ~8,4 ms à ~0,15 ms).
2. **Aquifères** : centres sur la grille 16×12×16 (aléa positionnel
   `minecraft:aquifer`, décalage ±10/±9/±10), 3 plus proches centres, pressions
   `barrier`/`fluid_level_floodedness`/`fluid_level_spread`, niveau de surface
   préliminaire (`NoiseChunk.preliminarySurfaceLevel`), lave sous -54, aquifères
   de lave (`lava` noise, niveau ≤ -10), région deep dark
   (`erosion < -0.225 && depth > 0.9`). Les centres sont **partagés** entre
   chunks (mêmes valeurs aux jointures → océans continus).
3. **Filons de minerai** : `vein_toggle`/`vein_ridged`/`vein_gap`, cuivre
   (granite + copper_ore + 2 % raw_copper_block) et fer (tuff +
   deepslate_iron_ore + 2 % raw_iron_block).
4. **Remplissage** (`doFill`) : `cache_all_in_cell(final_density + beardifier)`
   puis `aquifère` → eau/lave/air si densité ≤ 0, sinon pierre ; bedrock à y=-64
   avec couche aléatoire `minecraft:bedrock_floor` (-64..-59) ; deepslate sous
   y=0 avec transition aléatoire `minecraft:deepslate` (0..8) — les deux règles
   sont extraites du `surface_rule` de `noise_settings/overworld.json`.
   Le `beardifier` est un **no-op documenté** (pas de structures : P2e).
5. **Biomes** : `multi_noise_biome_source_parameter_list/overworld.json`
   (`{"preset": "minecraft:overworld"}`) → liste construite par
   `OverworldBiomeBuilder` (7593 entrées) ; `biome/*.json` parsés
   (température, downfall, `has_precipitation`, `temperature_modifier`, effets,
   `carvers`, `features`, `spawners`/`spawn_costs` bruts) ; recherche du point
   le plus proche par `Climate.RTree` (`biome_at`), `biome_key` →
   `minecraft:plains`.
6. **Intégration** : `World::get_or_create_chunk` appelle
   `gen::generate_worldgen_chunk(chunk, seed)` (cache thread-local par graine) ;
   en cas d'échec de chargement des données, repli documenté sur
   `Chunk::generate_basic_terrain`. Le seed du monde (`TerrainGenerator::seed`)
   alimente `NoiseFactory`/`RandomState` (mêmes bruits que Vanilla pour la même
   graine). `TerrainGenerator::surface_height` délègue à `getBaseHeight`
   (premier bloc non-air en partant du haut, **y local moteur** 0..383) quand
   les données sont disponibles, sinon FBM historique.

### Validation P2b

- **Interpolation bit-à-bit** (`noise_chunk.rs::tests`) : chaque valeur de
  tranche remplie par `fillSlice` est comparée (bits IEEE-754) à l'évaluation
  ponctuelle du nœud interne **et** au routeur brut P2a (lui-même cross-validé
  Java) ; l'indexation `cache_all_in_cell` est vérifiée sur les 128 positions
  d'une cellule.
- **Chaînage P2a → P2b** : aux points du snapshot Java (graine 12345,
  `final_density` bit-à-bit), le chunk généré est solide si densité > 0 et
  fluide/air sinon.
- **Biomes cross-validés Java** (`/tmp/opencode/refgen2/BiomeGen.java`) :
  les 7593 entrées `(biome + 7 paramètres quantifiés)` sont identiques
  (comparaison ligne à ligne + hash FNV-1a 64 `3637503415988503582`) ;
  `spawn_target` identique ; RTree == force brute sur 500 points échantillonnés.
- **Aléa P2b cross-validé Java** (`/tmp/opencode/refgen2/RngPlumbing.java`) :
  `RandomState.random → fromHashOf → forkPositional`, centres d'aquifère
  (`nextInt`), gradients bedrock/deepslate (`nextFloat`, bits) et aléa des
  filons — valeurs identiques.
- **Pression d'aquifère cross-validée Java**
  (`/tmp/opencode/refgen2/AquiferPressure.java` : 12 cas synthétiques dont
  lave/eau, `WAY_BELOW_MIN_Y`, branches `d10`) et **sélection des 3 centres
  les plus proches** (`/tmp/opencode/refgen2/AquiferNearest.java` : 16 cas
  dont égalités) — bits IEEE-754 identiques.
- **Déterminisme** : deux générations du même chunk → états identiques ;
  deux graines → terrains différents.
- **Structure** : bedrock à y=-64 sur les 256 colonnes, transition deepslate
  variable (niveaux 0..7), océans avec eau jusqu'à y=62, lave uniquement sous
  -54, jointures de chunks continues (aquifères partagés), biomes cohérents sur
  une zone (pas de bruit blanc), biome de spawn plausible (`river`/`dark_forest`
  pour la graine 42).

### Performance (release, single-thread)

- **~15 ms/chunk** (mesuré sur 4 chunks, graine 42, `cargo test --release`),
  cible < 50 ms. Répartition : construction du `NoiseChunk` ~0,15 ms,
  remplissage des cellules ~3,4 ms, boucle par bloc (aquifère/filons/écriture)
  ~8,2 ms.
- Démarrage : 625 chunks (distance de rendu 12) ≈ 9-10 s séquentiels ; le
  démarrage est donc plus lent qu'avec l'ancien générateur FBM (la génération
  Vanilla est plus lourde). Piste : paralléliser la génération de chunks
  (aujourd'hui séquentielle et avec des `Rc`).
- Mémoire : ~555 Mio RSS pour 625 chunks + meshes (stockage palette ~96 Kio/chunk).

---

# P2c — règles de surface, spawn et génération parallèle

## Modules P2c et références Java

| Module Rust | Source Java de référence |
|---|---|
| `surface.rs` | `SurfaceSystem.java` (`buildSurface`, `getSurfaceDepth`, `getSurfaceSecondary`, `getBand`/`generateBands`, `erodedBadlandsExtension`, `frozenOceanExtension`), `SurfaceRules.java` (`RuleSource`/`ConditionSource` + `Context` : `updateXZ`/`updateY`, `LazyXZCondition`/`LazyYCondition`, `getMinSurfaceLevel`), `BiomeManager.java` (`getBiome`/`getFiddledDistance`/`getFiddle`), `NoiseChunk.cachedClimateSampler` (biome de surface) |
| `chunk_gen.rs` | `NoiseBasedChunkGenerator.buildSurface` (ordre NOISE → heightmaps → surface), `iterateNoiseColumn` (heightmaps), `Climate.SpawnFinder` (`find_spawn`) |
| `biome.rs` | `Biome.getTemperature`/`getHeightAdjustedTemperature`/`coldEnoughToSnow`/`shouldMeltFrozenOceanIcebergSlightly`, `Biome.TemperatureModifier.FROZEN`, `Climate.SpawnFinder` |
| `noise.rs` | `PerlinSimplexNoise.java` (bruits de température des biomes), `SimplexNoise.getValue(x, y, z)` |
| `rng.rs` | SHA-256 (FIPS 180-4) pour `BiomeManager.obfuscateSeed` (Guava `Hashing.sha256().hashLong().asLong()`), `BitRandomSource.nextBoolean` |
| `world.rs` | génération parallèle des lots de chunks (rayon), cache de générateur par thread |

### Règles de surface (`surface_rule`)

L'arbre n'est **pas recodé en dur** : `SurfaceRuleParser` parse le champ
`surface_rule` de `noise_settings/overworld.json` (forme sérialisée exacte de
`SurfaceRuleData.overworldLike(true, false, true)` : `bedrock_floor`,
`above_preliminary_surface` → matériaux par biome, `deepslate`). Extrait réel
des branches de premier niveau :

```json
{"type": "minecraft:sequence", "sequence": [
  {"type": "minecraft:condition",
   "if_true": {"type": "minecraft:vertical_gradient", "random_name": "minecraft:bedrock_floor",
               "true_at_and_below": {"above_bottom": 0}, "false_at_and_above": {"above_bottom": 5}},
   "then_run": {"type": "minecraft:block", "result_state": {"Name": "minecraft:bedrock"}}},
  {"type": "minecraft:condition",
   "if_true": {"type": "minecraft:above_preliminary_surface"},
   "then_run": { /* arbre des matériaux : 39 conditions biome, 33 noise_threshold,
                   23 stone_depth, 20 water, 10 y_above, 5 steep, 4 not, 3 hole,
                   2 bandlands, 1 temperature, 2 vertical_gradient */ }},
  {"type": "minecraft:condition",
   "if_true": {"type": "minecraft:vertical_gradient", "random_name": "minecraft:deepslate",
               "true_at_and_below": {"absolute": 0}, "false_at_and_above": {"absolute": 8}},
   "then_run": {"type": "minecraft:block", "result_state": {"Name": "minecraft:deepslate", "Properties": {"axis": "y"}}}}
]}
```

- **Règles** : `sequence`, `block` (`result_state` + `Properties` → état
  Prismarine via `state_with`), `condition` (`if_true`/`then_run`), `bandlands`.
- **Conditions** (les 12 de l'overworld) : `above_preliminary_surface`,
  `biome` (`biome_is`), `hole`, `noise_threshold`, `not`, `steep`,
  `stone_depth` (offset/add_surface_depth/secondary_depth_range/floor|ceiling),
  `temperature`, `vertical_gradient`, `water`, `y_above`.
- **Matériaux** : herbe/terre (`grass_block`, `dirt`), sable/grès
  (`sand`, `sandstone`, `red_sand`, `red_sandstone`), gravier, podzol,
  mycelium, mud, neige/glace (`snow_block`, `ice`, `packed_ice`,
  `powder_snow`), terracottas (+ bandes d'argile `generateBands`/`getBand`),
  calcite, bedrock, deepslate.
- **Biome de surface** : `BiomeManager.getBiome` (recherche floue sur les 8
  coins quart, `getFiddledDistance` + `obfuscateSeed` SHA-256) ; échantillon
  `y = hauteur_de_surface + 1` (overworld : `useLegacyRandomSource = false`).
- **Mémoïsation** : comme Java, chaque condition est cachée par colonne
  (`LazyXZCondition`) ou par niveau (`LazyYCondition`) ; un identifiant est
  attribué à chaque nœud au parsing, les caches sont deux tableaux du contexte.
- **Extensions** : `erodedBadlandsExtension` (badlands érodés) et
  `frozenOceanExtension` (icebergs : `snow_block`/`packed_ice`), avec
  `Biome.getTemperature` (modificateur FROZEN + atténuation au-dessus de y=80,
  `PerlinSimplexNoise` graines 1234/3456/2345).

### Heightmaps (`Heightmap.Types`)

`chunk_gen.rs` implémente `WORLD_SURFACE_WG` (premier bloc non-air) et
`OCEAN_FLOOR_WG` (premier bloc `blocksMotion`, fluides exclus), primées après
le remplissage NOISE puis **mises à jour à chaque écriture de la passe de
surface** (comme `ProtoChunk.setBlockState` → `Heightmap.update`) car la
condition `steep` lit les colonnes voisines en cours de passe.
`OverworldGenerator::base_height_of(x, z, kind)` généralise `getBaseHeight`.

### Placement du spawn

`gen::find_spawn(seed: u64) -> (i32, i32)` expose
`Climate.Sampler.findSpawnPosition` : recherche radiale `SpawnFinder`
(2048/512 puis 512/32) sur le `spawn_target` de
`noise_settings/overworld.json`, avec `fitness = distance_au_centre² + fitness
du point de paramètres (depth = 0)`. Le `y` se calcule via la heightmap du
chunk (`TerrainGenerator::surface_height` / `base_height`). Résultats (graine
→ spawn, tous sur terre ferme) :

| graine | spawn (x, z) | biome de surface | bloc |
|---|---|---|---|
| 42 | (-31, 6) | `dark_forest` | `grass_block` (y=72) |
| 12345 | (103, -28) | `dark_forest` | `grass_block` (y=135) |
| 1 | (126, 178) | `beach` | `sand` (y=70) |
| 0 | (-31, 6) | `forest` | `grass_block` (y=64) |
| 7 | (114, 359) | `plains` | `grass_block` (y=65) |

### Parallélisation (`World`)

Les caches du générateur sont **thread-local** (`gen::with_world_gen`,
`RefCell<HashMap<seed, Rc<OverworldGenerator>>>`) : chaque worker rayon charge
son propre générateur (~24 ms, les `Rc` du graphe de densité interdisent le
partage). `World::update_around_player` collecte les chunks manquants et
`generate_missing_chunks` les génère avec `rayon::par_iter` au-delà de 8
chunks ; l'insertion dans la map reste sur le thread appelant. Résultat
identique à la génération série (test `parallel_generation_matches_serial`).

### Validation P2c

- **Cross-validation Java** (`/tmp/opencode/refgen3/SurfaceRef.java`, bits
  IEEE-754) : `obfuscateSeed` (SHA-256 + vecteurs FIPS),
  `BiomeManager.getFiddledDistance` (10 cas, 2 graines) et coin quart choisi,
  `PerlinSimplexNoise` (TEMPERATURE/FROZEN/BIOME_INFO, 4 points × 4 appels),
  `SurfaceSystem.getSurfaceDepth`/`getSurfaceSecondary` (5 points),
  `generateBands`/`getBand` (192 bandes + hash FNV-1a + 4 lookups).
- **Tests ajoutés** (18, `tests_surface.rs` + `surface.rs`) : herbe en
  plaines/forêt (22 721 colonnes, > 95 % avec terre dessous), sable en plage
  (4 248 colonnes) et **aucune herbe sous l'eau** (3 872 colonnes immergées),
  neige/glace en biome froid (`frozen_peaks` : 242 `snow_block` + 6 `ice` +
  8 `packed_ice` ; `ice_spikes` : 253 `snow_block`), bedrock y=-64, deepslate
  sous y=0 sans matériau de surface, heightmaps océan, spawn sur terre pour
  5 graines, déterminisme (dont série == parallèle), performance.
- Suite complète : **322 tests OK** (40 P2a/P2b inchangés + 18 P2c + autres
  modules), `cargo check`/`cargo build --release` verts.

### Performance (release, mesurée)

| | ms/chunk | 49 chunks | 600 chunks (démarrage) |
|---|---|---|---|
| Série (1 thread) | 25,4 | 1,24 s | ~15 s |
| Rayon (16 threads) | 3,0-5,5 | 0,27 s | 1,69 s |

- La passe de surface ajoute ~11 ms/chunk (14,3 → 25,4 ms) : ~4,6 ms de
  lookups de biome (échantillons climat) + le reste (conditions, heightmaps,
  `above_preliminary_surface`).
- **Démarrage mesuré** (même code, `PARALLEL_GEN_THRESHOLD` = 8 vs ∞,
  `MC_AUTOPLAY=1 MC_PERF=1`, 625 chunks) : **3,65 s** avec rayon contre
  **16,6 s** en série (×4,5) ; aucun panic, FPS ~2 400-3 500 en jeu.

### Reste à faire

- **P2d** : carvers (grottes/canyons), décorations (features/placed features :
  arbres, minerais configurés, lacs), puis P2e structures (beardifier non
  no-op, `StructureManager`).
- Autres dimensions : le Nether est porté en **P7** (`legacy_random_source`,
  preset `minecraft:nether`, features, portails) ; le **End** reste à faire
  (`minecraft:the_end` : `end_islands`, îles flottantes).

---

# P2d — carvers (grottes/canyons) et décorations (arbres, minerais, végétation)

Port de `ChunkStatus.CARVERS` et `ChunkStatus.FEATURES` : les mondes ont
désormais **grottes, canyons, arbres, minerais configurés et végétation**
(l'étape suivante, P2e, reste les structures).

## Modules P2d et références Java

| Module Rust | Source Java de référence |
|---|---|
| `carver.rs` | `levelgen/carver/WorldCarver.java` (`carveEllipsoid`, `carveBlock`, `canReplaceBlock`, `getCarveState`, `canReach`), `CaveWorldCarver.java` (`createTunnel` récursif, `createRoom`, `getThickness`), `CanyonWorldCarver.java` (`doCarve`, `initWidthFactors`, `updateVerticalRadius`), `CarverConfiguration`/`CaveCarverConfiguration`/`CanyonCarverConfiguration`, `CarvingMask.java`, `NoiseBasedChunkGenerator.applyCarvers` |
| `value_providers.rs` | `util/valueproviders/*` (`IntProvider`, `FloatProvider`), `levelgen/heightproviders/*` (`HeightProvider`, `VerticalAnchor`) |
| `block_predicate.rs` | `levelgen/blockpredicates/*` (11 types), `BlockState.canSurvive` ciblé (pousses, cactus, canne à sucre, bambou) |
| `state_provider.rs` | `feature/stateproviders/*` (`simple`, `weighted`, `randomized_int`, `rotated`, `rule_based`) |
| `tags.rs` | `data/minecraft/tags/blocks/**` **reconstruits** (le jar/les données Prismarine ne fournissent pas les tags) : `dirt`, `sand`, `base_stone_overworld`, `stone_ore_replaceables`, `deepslate_ore_replaceables`, `overworld_carver_replaceables`, `replaceable_by_trees`, `bamboo_plantable_on`, … |
| `mth.rs` | `util/Mth.java` : table `SIN` (65 536 entrées), `sin`/`cos`, arrondis — **indispensable** aux tunnels de grottes et aux troncs « fancy » (Vanilla n'utilise pas `Math.sin`) |
| `feature/mod.rs` | `ChunkStatus.FEATURES`, `ChunkGenerator.applyBiomeDecoration`, `world/level/biome/FeatureSorter.java` (DFS topologique), `placement/PlacedFeature.java`, `placement/*` (15 modifiers), `FeaturePlaceContext`, `WorldGenRegion` local |
| `feature/tree.rs` | `TreeFeature.java`, `trunkplacers/*` (9), `foliageplacers/*` (11), `treedecorators/*` (6), `featuresize/*` |
| `feature/types.rs` | `OreFeature`, `ScatteredOreFeature`, `RandomPatchFeature`, `SimpleBlockFeature`, `BlockColumnFeature`, `BlockPileFeature`, `BambooFeature`, `LakeFeature`, `SeagrassFeature`, `KelpFeature`, `SnowAndFreezeFeature`, `DiskFeature`, `SpringFeature`, `SeaPickleFeature`, `VinesFeature`, `BlockBlobFeature`, `HugeBrown/RedMushroomFeature`, `DesertWellFeature`, `MonsterRoomFeature`, `UnderwaterMagmaFeature`, `MultifaceGrowthFeature`, `VegetationPatchFeature`, `BlueIceFeature`, `IceSpikeFeature` |
| `feature/iceberg.rs` | `IcebergFeature.java` (dôme émergé/immergé, `placeBlockOrSnow`, nettoyage des glaces) |
| `feature/geode.rs` | `GeodeFeature.java` + `GeodeFeatureConfig` (`GeodeLayerConfig`/`GeodeLayerThicknessConfig`/`GeodeCrackConfig`) |
| `feature/dripstone.rs` | `DripstoneClusterFeature`, `LargeDripstoneFeature`, `SmallDripstoneFeature`, `DripstoneHelper`, `CaveSurface` |
| `feature/sculk.rs` | `SculkPatchFeature`, `SculkSpreadManager` (curseurs, `SculkBlock`, `SculkVeinBlock`/`LichenGrower`) |
| `feature/root_system.rs` | `RootSystemFeature` (arbre inline, colonne de racines, racines suspendues) |
| `feature/corals.rs` | `CoralTreeFeature`, `CoralClawFeature`, `CoralMushroomFeature`, `CoralFeature` |
| `world.rs` | décoration par lots (`decorate_pending`), verrous des 9 chunks de la région 3×3, marquage sale des voisins écrits |

### Ordre Vanilla respecté

`NOISE` → `SURFACE` → **`CARVERS`** → **`FEATURES`** (cf. `ChunkStatus.java` :
`SURFACE` est le parent de `CARVERS`, lui-même parent de `FEATURES`). Les
carvers peuvent donc creuser la surface (et déclencher `SurfaceSystem.topMaterial`
sur la terre sous-jacente), puis les features se posent sur le terrain final.

## Carvers

- **`applyCarvers`** : les **289 chunks voisins** (±8) sont parcourus ; pour
  chaque carver du biome du voisin (`getNoiseBiome(quart(minX), 0, quart(minZ))`),
  `WorldgenRandom.setLargeFeatureSeed(seed + l, cx, cz)` puis `isStartChunk`
  (`nextFloat() <= probability`) ; les systèmes qui démarrent creusent la partie
  recouvrant **le chunk courant uniquement** (`carveEllipsoid` borne les
  écritures), comme Vanilla.
- **Configs parsées** (`configured_carver/*.json`) : `cave` (probabilité 0,15),
  `cave_extra_underground` (0,07), `canyon` (0,01) — `y`/`yScale`, rayons,
  `floor_level`, `lava_level`, `shape` des canyons, tag `replaceable`
  (`overworld_carver_replaceables`).
- **Écritures** : air/eau/lave via l'**aquifère du `NoiseChunk`** du chunk
  (`computeSubstance(point, 0)`) et lave sous `lava_level` ; `CarvingMask`
  (bitset 16×384×16) alimente le placement `carving_mask` (seagrass_simple).
- **Minerais de grotte** : les blobs de `ore_dirt`/`ore_gravel`/`ore_clay`/
  `ore_granite`/`ore_diorite`/`ore_andesite`/`ore_tuff` (taille 33) sont posés
  par la décoration, comme Vanilla.

## Décorations

### Moteur (`feature/mod.rs`)

1. **`FeatureSorter.buildFeaturesPerStep`** porté fidèlement : nœuds
   `(featureIndex, step)` triés par `(step, index)`, arêtes « k précède k+1 »
   de chaque liste de biome, DFS en ordre trié → postordre inversé. L'index
   global `l1` d'une feature dans cette liste entre dans la graine
   (`WorldgenRandom.setFeatureSeed(decorationSeed, l1, k)` →
   `decorationSeed + l1 + 10000*k`) : l'ordre est donc **nécessaire** à la
   fidélité de l'aléa.
2. **`applyBiomeDecoration`** : `setDecorationSeed(levelSeed, minX, minZ)`
   (LCG `|1`), puis pour chaque étape (11) les features des biomes présents
   dans la région 3×3, dans l'ordre trié des indices ; le RNG est un
   **Xoroshiro** par feature.
3. **Placement paresseux** : la chaîne de modifiers est évaluée en récursion
   (un tirage par élément produit, ordre Java) — `count`, `rarity_filter`,
   `in_square`, `heightmap` (4 types), `height_range` (6 HeightProviders),
   `biome`, `block_predicate_filter`, `random_offset`, `carving_mask`,
   `environment_scan`, `surface_water_depth_filter`,
   `surface_relative_threshold_filter`, `noise_based_count`,
   `noise_threshold_count`, `count_on_every_layer` — **15/15** des modifiers
   référencés par les biomes de l'overworld.
4. **`BiomeFilter`** : le biome est lu au point (`BiomeManager.getBiome`,
   recherche floue + `obfuscateSeed`) et la feature doit appartenir à ses
   listes (index globaux par biome). Les cellules quart sont mémoïsées dans la
   région (cache local, résultat identique).

### `WorldGenRegion` local (3×3)

Vanilla écrit dans les chunks voisins via le `WorldGenRegion` (rayon 1) : ici,
la décoration d'un chunk **verrouille les 9 chunks** de la région 3×3 (le
chunk central + ses 8 voisins, déjà générés jusqu'à CARVERS), les features
écrivent dans n'importe lequel des 9 (troncs/feuilles à cheval), et les
heightmaps (6 types, primés à la demande) sont mises à jour à chaque écriture
comme `ProtoChunk.setBlockState`. Les lectures hors région renvoient de l'air
(documenté) ; les chunks effectivement écrits sont marqués sales pour le
re-maillage.

### Types de features portés (39)

`ore`, `scattered_ore`, `tree` (9 trunk placers × 11 foliage placers × 6
décorateurs), `random_patch`, `flower`, `no_bonemeal_flower`, `simple_block`,
`block_column`, `block_pile`, `bamboo`, `lake`, `seagrass`, `kelp`,
`freeze_top_layer`, `disk`, `spring_feature`, `sea_pickle`, `vines`,
`forest_rock`, `huge_red_mushroom`, `huge_brown_mushroom`, `desert_well`,
`monster_room`, `underwater_magma`, `multiface_growth` (glow lichen, propagation
comprise), `vegetation_patch`, `waterlogged_vegetation_patch`, `blue_ice`,
`ice_spike`, `iceberg`, `geode`, `dripstone_cluster`, `large_dripstone`,
`pointed_dripstone`, `sculk_patch`, `root_system`, `coral_tree`, `coral_claw`,
`coral_mushroom`, `random_selector`, `simple_random_selector`,
`random_boolean_selector`, `no_op`.

Les configurations sont **parsées** (`configured_feature/*.json`,
`placed_feature/*.json`), pas recodées : 175 placed features chargées (dont 25
référencées inline par les `random_selector`/`random_patch`). Tous les types
référencés par les biomes de l'overworld sont portés, y compris `fossil`.

Les `BlockStateProvider` à bruit sont portés (`noise_provider`,
`dual_noise_provider`, `noise_threshold_provider`, bruit
`DoublePerlinNoiseSampler` recréé en sémantique `CheckedRandom` legacy) : les
fleurs de `flower_plain`/`flower_meadow`/`flower_flower_forest` et
`moss_vegetation` ne sont plus ignorées.

### Types non portés (ignorés à la pose, listés une fois)

Aucun pour l'overworld : `fossil` est désormais porté (`src/world/gen/feature/fossil.rs`)
à partir des templates `minecraft_data_json/worldgen/structures/fossil/`
(`spine_*`, `skull_*`) et des processor lists `fossil_rot`/`fossil_coal`/
`fossil_diamonds`.

## Intégration (`world.rs`)

- Le terrain (NOISE→SURFACE→CARVERS) reste **parallèle** (rayon) et renvoie le
  `CarvingMask` de chaque chunk.
- La **décoration** (`ChunkStatus.FEATURES`) est appliquée par
  `decorate_pending` aux chunks dont les 8 voisins sont chargés, en **9 groupes
  modulo 3** traités dans un ordre fixe : deux chunks d'un même groupe sont à
  ≥ 3 chunks de distance, donc leurs régions 3×3 sont **disjointes** → les
  chunks d'un groupe sont décorés **en parallèle** (rayon) sans qu'aucun chunk
  ne soit écrit par deux décorateurs, et le résultat est **déterministe**
  (ordre des groupes fixe + écritures disjointes). Les 9 verrous d'une région
  sont pris d'un coup ; les workers de maillage ne tiennent qu'un verrou à la
  fois (aucun interblocage).
- `World::decorate_all()` (tests) applique la même passe ; `get_or_create_chunk`
  ne décore pas (un chunk seul n'a pas de voisins) — la décoration arrive au
  prochain `update_around_player`. `PARALLEL_GEN_THRESHOLD` (8) bascule aussi
  la décoration d'un groupe en rayon au-delà du seuil.
- Déchargement : `decorated` et `carving_masks` suivent le cycle de vie des
  chunks (un chunk rechargé est régénéré puis redécoré).
- Diagnostic : `MC_DECOR_DEBUG=1` imprime ms/feature pour les 8 features les
  plus coûteuses de chaque chunk.

## Validation P2d

22 tests ajoutés (`tests_features.rs` : 10 ; unités `carver`, `value_providers`,
`block_predicate`, `state_provider`, `tags`, `mth` : 12) — la suite `gen::*`
passe de 58 à 80 tests, tous verts, plus les 576 tests du crate.

- **Grottes** : 2 graines, 9 chunks chacune — 1,91 % (graine 42) et 9,39 %
  (graine 12345) de blocs d'air sous y=0 sur la pierre profonde.
- **Arbres** : graine 42, spawn `dark_forest` — 76 troncs + 241 feuilles sur la
  région 3×3 ; dans le `World` (49 chunks) : 2 086 troncs, 8 960 feuilles.
- **Minerais** : fer y ∈ [-13, 33], charbon y ∈ [30, 43] sur 3×3 chunks (graine
  7) ; 6 199 minerais (charbon/fer/cuivre, pierre + deepslate) sur 49 chunks.
- **Déterminisme** : deux décorations du même chunk → états identiques ;
  série (`get_or_create_chunk` + `decorate_all`) == parallèle
  (`update_around_player`) sur 49 chunks.
- **Registre** : 175 placed features chargées, liste des types non portés
  vide. Les features ajoutées
  (`geode`, `dripstone_cluster`, `large_dripstone`, `pointed_dripstone`,
  `sculk_patch`, `root_system`, `iceberg`, `coral_tree/claw/mushroom`,
  `fossil`) ont un test synthétique déterministe dédié dans
  `tests_features.rs`.
- **Performance** (release) :

| | ms/chunk |
|---|---|
| terrain (rayon, 571-625 chunks) | 3,0-3,7 |
| décoration (9 groupes parallèles) | 0,8-1,0 |
| **total (démarrage 625 chunks)** | **~4,3** |

  Répartition par feature (mono-thread, `MC_DECOR_DEBUG=1`) : `ore_dirt`
  ~2,3 ms/chunk (7 filons de taille 33, algorithme Vanilla),
  `classic_vines_cave_feature` ~0,5 ms (256 positions),
  `ore_gravel`/`freeze_top_layer` ~0,4 ms, le reste < 0,25 ms ; la
  parallélisation par groupes ramène la passe à ~0,8-1,0 ms/chunk. Démarrage
  mesuré (`MC_AUTOPLAY=1 MC_PERF=1`, 625 chunks) : **~2,7 s** au total (terrain
  ~2,2 s + décoration ~0,55 s), FPS 144, aucun panic.

## Limites connues (P2d)

- **Biomes de la région** : les 4×4×96 cellules quart des 9 chunks sont
  échantillonnées comme Vanilla (`region_biomes`, 13 824 échantillons, cache
  partagé `biome_quart_column`) ; le filtre `biome` par position reste exact.
- **Décoration par groupes modulo 3** : l'ordre de décoration (groupes puis
  clés triées) n'est pas l'ordre Vanilla chunk-par-chunk (le résultat reste
  déterministe ; les features qui écrivent dans un voisin déjà décoré peuvent
  donc voir un terrain légèrement différent de Vanilla à la marge).
- `updateLeaves` est **porté** (P2k) : la propriété `distance` (1..7) des
  feuilles est calculée depuis les troncs (`#minecraft:logs`), `persistent`
  reste `false` ; `updateShapeAtEdge` est porté (P2l, `shape_update.rs` :
  `StructureTemplate.updateShapeAtEdge` après `updateLeaves` comme
  `TreeFeature.place`).
  `beehive` est posé sans entités ; `root_placer` (mangrove), iceberg, géode,
  dripstone, sculk, coraux et `root_system` sont portés (cf. sections P2d+).
- Pas de **cross-validation Java bit-à-bit** pour les features elles-mêmes
  (blocs posés) : l'ordre (`FeatureSorter`), les graines
  (`decorationSeed`/`setFeatureSeed`) et les formules sont portés depuis les
  sources, mais aucun dump Java de référence n'a été comparé (contrairement à
  P2a/P2b/P2c) ; l'aléa `Rng::Worldgen` des features est lui-même cross-validé
  Java depuis P2l (`rng::tests::worldgen_random_matches_java_oracle`).

---

# P2e — structures (temples, ruines, épaves, portails)

Port de `world/level/levelgen/structure/` : `StructureSet`/`StructurePlacement`,
`StructureStart`/`StructurePiece`, templates NBT, `StructureManager` (quelles
structures sont visibles d'un chunk) et **beardifier** réel (la contribution
des structures au `final_density`).

## Modules P2e et références Java

| Module Rust | Source Java de référence |
|---|---|
| `nbt.rs` | `net/minecraft/nbt/*` (format binaire : Compound, List, Int, String, Byte, ByteArray, IntArray, LongArray…) |
| `structure/placement.rs` | `structure/placement/{StructurePlacement,RandomSpreadStructurePlacement,RandomSpreadType,ConcentricRingsStructurePlacement}.java`, `StructureSet.java`, `ChunkGeneratorStructureState.generateRingPositions` |
| `structure/bounding.rs` | `structure/BoundingBox.java` |
| `structure/piece.rs` | `structure/StructurePiece.java`, `world/level/block/{Rotation,Mirror}.java`, `StairBlock`/`RailBlock`/`VineBlock` (rotation d'états) |
| `structure/template.rs` | `structure/templatesystem/{StructureTemplate,StructurePlaceSettings,BlockIgnoreProcessor,BlockRotProcessor,RuleProcessor,BlockAgeProcessor,ProtectedBlockProcessor,LavaSubmergedBlockProcessor,CappedProcessor}.java` |
| `structure/beardifier.rs` | `world/level/levelgen/Beardifier.java` |
| `structure/manager.rs` | `world/level/StructureManager.java`, `ChunkGenerator.createStructures/createReferences/applyBiomeDecoration`, `Structure.generate`/`placeInChunk` |
| `structure/structures/*.rs` | `structure/structures/{DesertPyramid,Igloo,Shipwreck,OceanRuin,RuinedPortal,BuriedTreasure,Mineshaft}{Structure,Pieces,Piece}.java`, `ScatteredFeaturePiece`, `TemplateStructurePiece`, `SinglePieceStructure` |
| `chunk_gen.rs` | `NoiseChunk` (beardifier), `NoiseBasedChunkGenerator.{fillFromNoise,getBaseColumn}` |

## Lecteur NBT (`nbt.rs`)

Lecteur **pur** du format binaire Java (gros-boutiste) : tags 0..12
(`End`, `Byte`, `Short`, `Int`, `Long`, `Float`, `Double`, `ByteArray`,
`String`, `List`, `Compound`, `IntArray`, `LongArray`), accès typés
(`int`/`string`/`list`/`int_list`…), profondeur bornée et erreurs claires
(jamais de panic). Les `Compound` conservent l'ordre des champs
(`Vec<(String, Tag)>`).

Les fichiers `data/minecraft/structures/**` (**1010 .nbt**) ont été extraits du
`client.jar` 1.20.1 (`sha1 0c3ec587…`) et stockés **décompressés** dans
`minecraft_data_json/worldgen/structures/` ; les tags de biomes
(`data/minecraft/tags/worldgen/biome/**`, 51 fichiers) dans
`minecraft_data_json/worldgen/tags/worldgen/biome/`. Lecture vérifiée par test
(`igloo/top.nbt` : 7×5×8, 152 blocs, 11 états de palette ; shipwreck : 8
palettes, 662 blocs).

## Placement (`StructureSet` / `StructurePlacement`)

- `random_spread` : `potentialChunk = (i·spacing + spread, j·spacing + spread)`
  par `WorldgenRandom(Legacy).setLargeFeatureWithSalt(seed, i, j, salt)` ;
  `spread_type` `linear`/`triangular` ;
- `FrequencyReductionMethod` : `default` (salt), `legacy_type_1` (pillager
  outpost), `legacy_type_2` (buried treasure), `legacy_type_3` (mineshaft) ;
- `exclusion_zone` (pillager outposts hors de `villages` à 10 chunks) ;
- `concentric_rings` (strongholds) : positions de ring calculées à l'identique
  (angle initial, distance `4·d + d·i₁·6`, re-tirages de `k`, `Math.round` =
  `floor(x+0.5)`) puis **raffinées** par `BiomeSource.findBiomeHorizontal`
  (surcharge complète portée dans `placement.rs` : carré quart de rayon 112
  blocs, `increment`/`findClosest`/`y`, réservoir `nextInt(i1+1)` ; cf. P2l) ;
- filtrage `hasBiomesForStructureSet` : les sets nether/end sont écartés
  (biomes impossibles dans la source overworld) ; **16 sets** retenus,
  **28 structures** (dont les non portées, pour que les chunks de départ et la
  graine `l` restent fidèles).

## `StructureManager` et placement multi-chunks

Pour un chunk `C`, les starts **référencés** sont ceux dont le chunk de départ
est à ≤ 8 chunks (`MAX_STRUCTURE_DISTANCE`) et dont la boîte ajustée (`±12` si
`terrain_adaptation`) intersecte la zone 2D de `C` — exactement
`createReferences` + `startsForStructure`. Les chunks de départ candidats sont
énumérés par **cellules de placement** (`potentialChunk` par `spacing`), pas
par balayage : coût ~0,13 ms/chunk mesuré.

Chaque start est généré à la demande (`Structure.generate` : RNG Legacy
`setLargeFeatureSeed(seed, cx, cz)`, `findValidGenerationPoint` + biome quart
du stub) puis **mis en cache** par `(set, chunk)` — fonction pure du seed, donc
identique pour tous les threads/chunks (aucune couture). La sélection pondérée
d'un set multi-structures suit `createStructures` (tirage Legacy, retrait des
entrées en échec).

Le placement (étape `STRUCTURE_STARTS`/`FEATURES` de Vanilla, appliquée ici
**après CARVERS et avant la décoration**) rejoue `applyBiomeDecoration` :
étapes dans l'ordre, structures d'une étape dans l'ordre alphabétique du
registre (ordre du jar), graine `setFeatureSeed(decorationSeed, l, k)` avec
`WorldgenRandom` **sur Xoroshiro** (variant `Rng::Worldgen`, sémantique
`BitRandomSource` — indispensable : `nextFloat`/`nextInt(bound)` diffèrent de
l'API native de `XoroshiroRandomSource`). Chaque chunk pose **sa part** des
starts référencés (`StructureStart.placeInChunk` avec la zone inscriptible du
chunk), donc une structure à cheval sur plusieurs chunks est complète dès que
ses chunks sont générés (vérifié par test : les 4 coins de la pyramide du désert
sont posés depuis des chunks différents).

**Portée et approximations documentées** : les lectures hors du chunk courant
renvoient de l'air (blocs) et les hauteurs passent par `getBaseHeight` (niveau
bruit, **déterministe pour tous les chunks**), ce qui garantit que la position
d'une pièce est identique quelle que soit la part posée (pas de couture) ; les
écritures hors du chunk sont ignorées (leur part est posée par le chunk voisin
lui-même). Les entités (drowned, pillards) ne sont pas simulées ; les
**tables de butin des coffres** sont associées au worldgen
(`StructureWorld::set_chest_loot` → `block_entity` : `ChestState.loot_table`,
persistée par index dans `block_entities.json`) et tirées **à la première
ouverture** (`unpack_loot`, parseur `minecraft_data::loot`). Le tirage
`nextLong` de Vanilla reste consommé quand le port le faisait déjà (pyramide,
ruine, wagonnet de mineshaft) pour garder la séquence d'aléa.

## Beardifier (réel)

`Kind::Beardifier(Rc<Beardifier>)` remplace le no-op : `NoiseChunk` reçoit le
`Beardifier` du chunk (`Beardifier.forStructuresInChunk` : pièces rigides à
≤ 12 blocs, `terrain_adaptation` ≠ `none`) et l'ajoute dans
`cache_all_in_cell(add(finalDensity, beardifier))`. Le noyau 24³
(`computeBeardContribution`), `getBuryContribution` (bury) et les facteurs
`×0,8` (beard_thin/beard_box) sont portés à l'identique ; les jonctions jigsaw
(`JigsawJunction`) sont produites par les structures jigsaw portées (villages,
pillager outpost, ancient city, trail ruins, bastion) et collectées par
`beardifier_for_chunk` dans la fenêtre `±12` du chunk.

## Structures portées

| Structure | Mécanisme | Contenu |
|---|---|---|
| `desert_pyramid` | procédural (`DesertPyramidPiece`, 21×15×21) | pyramide, chambre, cave, 4 coffres, TNT, terracottas |
| `igloo` | NBT (`igloo/top|middle|bottom`) | igloo de surface + laboratoire souterrain 1 fois sur 2 (11 pièces max) |
| `shipwreck` | NBT (20 variantes, 8 palettes) | épave posée au fond (ou plage), coffres |
| `ocean_ruin_cold`/`warm` | NBT + clusters | ruines 3 pièces (froides), grandes chaudes, sable/gravier **suspects** (`CappedProcessor` ≤ 5), noyés posés en blocs |
| `ruined_portal` (+ variantes de biome) | NBT + setups + processeurs | 10 petits + 3 géants, or→air 30 %, lave→netherrack/magma, netherrack→magma 7 %, `BlockAgeProcessor` (mossiness), `ProtectedBlockProcessor`, propagation de netherrack (`spreadNetherrack`), vignes/feuilles |
| `buried_treasure` | procédural | coffre enterré sous un sol dur, blocs de comblement |
| `mineshaft` / `mineshaft_mesa` | procédural (`MineshaftPieces`) | salles, corridors (rails, toiles, coffres, piliers/chaînes), croisements, escaliers ; bois de chêne ou de chêne noir |

Également portés (modules dédiés) : `jungle_pyramid` (`jungle_temple.rs`),
`swamp_hut`, `stronghold` (`concentric_rings` + procédural), `ocean_monument`,
`woodland_mansion`, `nether_fossil`, `end_city`, `nether_fortress`.
Les structures **jigsaw** (`villages` et variantes de biome,
`pillager_outpost`, `bastion`, `ancient_city`, `trail_ruins`) passent par
`structure/jigsaw.rs` (`JigsawPlacement`, pools/templates réels, junctions
Beardifier). Les **chunks de départ** restent identiques à Vanilla
(placement + `l` d'étape).

## Validation P2e

15 tests unitaires (`nbt`, `bounding`, `piece`, `placement`, `beardifier`) +
14 tests d'intégration (`tests_structures.rs`) : lecture NBT réelle,
placement avec rotation/mirror (bornes tournées exactes), pyramide du désert
(graine 42, chunk `(-247,-254)` : 66 terracottas orange, TNT, 4 coffres),
épave (graine 1), igloo (graine 42, 94 neiges + tapis + briques), ruine
océanique (graine 1, cold), portail en ruine (graine 42 : 8 obsidiennes,
386 netherracks, 26 magmas), trésor enterré, mineshaft (graine 42, chunk
`(4,0)` : 76 pièces, 7 667 planches, 1 056 barrières, 17 225 `cave_air`),
déterminisme (chunk et `World`), beardifier == contribution du noyau (delta
bit-à-bit), structure multi-chunks complète (4 coins), performance.

| | ms/chunk |
|---|---|
| starts de structures (balayage 16×16 chunks) | 0,13 |
| terrain + structures (release, 1 thread, 4×4, graine 42) | 22,6 |
| **démarrage 625 chunks** (`MC_AUTOPLAY=1 MC_PERF=1`) | **3,1 terrain + 0,76 décoration ≈ 3,9** |

Aucun panic au smoke test (45 s, 625 chunks, FPS 144).

## Limites connues (P2e)

- Les structures sont posées **pendant le terrain** (avant la décoration),
  alors que Vanilla les entrelace avec les features étape par étape : l'ordre
  d'écriture diffère à la marge (les features voient toutes les structures).
  Structures **et** features P2d utilisent la sémantique exacte
  `WorldgenRandom` sur Xoroshiro (`Rng::Worldgen` = `BitRandomSource` :
  `next(bits)` = bits de poids fort du `nextLong`, moitiés signées pour
  `nextLong`, `nextInt(bound)` par rejet) — cross-validé Java (cf. P2l).
- Lectures cross-chunk approximées (air/blocs bruit) et écritures hors chunk
  ignorées (la part est posée par le chunk voisin) ; les hauteurs de placement
  utilisent `getBaseHeight` (bruit) au lieu de la heightmap post-carvers.
- **Entités de templates** : portées P1/P2l (`StructureTemplate.placeEntities`
  → `StructureWorld::spawn_template_entity` → `Chunk::structure_template_entity_spawns`
  → `App::spawn_pending_structure_entities`, villages/animaux/wagonnets de
  butin compris) ; `finalizeSpawn` (variantes aléatoires `Horse`/`Sheep`/`Cat`,
  `leftHanded`, `Villager.assignProfessionWhenSpawned`) n'est pas rejoué.
  **Block entities** : les conteneurs à butin sont en attente par position
  (`StructureWorld::set_chest_loot` → `pending_loot`,
  `ChestState.loot_table`/`BarrelState`/`DispenserState`/`BrushableState`
  créés à l'insertion du chunk ; `LootTableSeed = random.nextLong()` est
  consommé sur le RNG de `placeInWorld` pour tout NBT de
  `RandomizableContainerBlockEntity`) et, depuis **P2m**, le NBT complet des
  block entities de templates (panneaux, bannières, générateurs, `Items` des
  fourneaux/tonneaux/distributeurs, crânes, cloches, lits, juke-box…) est
  matérialisé à l'insertion du chunk (cf. section P2m). `beehive` est posé
  sans abeilles (`beehive`/`bee_nest` NBT non transféré) ;
  `updateLeaves` est porté (P2k) ; **`updateShapeAtEdge` est porté** (P2l,
  `shape_update.rs`) pour les templates non-jigsaw, les fossils et les arbres
  (`knownShape = true` pour les templates jigsaw comme `SinglePoolElement`).
- Ordre des starts multiples d'une même structure dans un chunk : trié
  (étape, `l`, chunk) au lieu de l'ordre d'itération `LongSet` de Java (le RNG
  est partagé comme Java, mais la séquence diffère si plusieurs starts).
- **historique P2e** : `villages`, `pillager_outpost`, `stronghold` et les
  structures nether/end sont désormais portés (P2j/P7/P8, cf. sections
  suivantes et « Types de structures » ; aucun type Vanilla 1.20.1 ne retombe
  sur `StructureKind::Unsupported`). Pour `mineshaft`, le **wagonnet de butin** n'existe pas :
  un **coffre** (`chests/abandoned_mineshaft`) est posé à sa place (rail
  remplacé, même séquence d'aléa), et l'entité araignée des donjons n'est pas
  posée (blocs seulement) ; les tests de forme
  (`isFaceSturdy`/`canSupportCenter`) sont approximés par « bloc plein ».
- `mineshaft` : `isInInvalidLocation` lit la région du chunk courant (blocs),
  et l'ordre des pièces placées par un chunk est l'ordre de génération.

## Reste à faire

- `jungle_pyramid`, `swamp_hut`.
- Jigsaw : `StructurePoolElement`/`StructureTemplatePool`/`JigsawPlacement`
  (villages, pillager outpost) + `JigsawJunction` → beardifier des jonctions.
- Structures nether/end (nether : fortress/bastion — les chunks de départ
  restent fidèles, aucun bloc posé ; end : `end_city`).
- Pistes de performance : décoration parallèle par groupes, cache d'aquifère
  partagé entre carvers et remplissage, partage inter-threads du
  `StructureRegistry` (chargé une fois par thread aujourd'hui).

---

# P7 — dimension Nether, `legacy_random_source` et portails

Port de la **seconde dimension** : génération du Nether (paramètres
`noise_settings/nether.json`, preset de biomes `minecraft:nether`, carver
`nether_cave`, features du Nether), aléa **Legacy** (`legacy_random_source:
true`) et **portails** (cadre d'obsidienne, activation, voyage ÷8/×8).

## Infrastructure de dimensions

| Module | Rôle |
|---|---|
| `dimension.rs` | `Dimension { Overworld, Nether }` : `dir_name`, `key`, `noise_settings`, `biome_preset`, `carvers`, `has_skylight`, `portal_scale` (1/8 ↔ 8), `ambient_light` (Nether 0.1) ; `nether_fog_color() = [0.2, 0.0314, 0.0314]` (`nether_wastes.fog_color` = `0x330808`) et `nether_clear_color()` |
| `saves.rs` | stockage **par dimension** : l'Overworld reste à la racine (`saves/<monde>/states.json`, compatibilité) ; le Nether vit dans `saves/<monde>/dimensions/nether/{states.json, block_entities.json}` (`dimension_path`, `load_states_dim`, `write_states_dim`, `load_blocks_dim`, `write_blocks_dim`, `load_block_entities_dim`, `write_block_entities_dim`). **Migration implicite** : les fichiers racine *sont* l'Overworld (aucune conversion nécessaire), un dossier de dimension absent donne une liste vide |
| `world.rs` | `World { pub dimension }`, `World::with_seed_and_dimension(seed, dim)` (l'ancien `with_seed` = Overworld) ; génération/décoration via le générateur de la dimension (`gen::world_gen_rc_dim`, `decorate_worldgen_chunk_dim`) ; `World::get_height` interroge la heightmap de la dimension |
| `gen/mod.rs` | cache de générateurs **par (dimension, graine)** : `with_world_gen_dim`, `world_gen_rc_dim`, `generate_worldgen_chunk_with_mask_dim`, `decorate_worldgen_chunk_dim`, `worldgen_surface_height_dim`, `find_spawn_dim` (les entrées historiques sans `_dim` restent l'Overworld) |
| `app/session.rs` | `load_dimension_blocking(save, dim, render_distance)` (worker, 5×5 chunks, maillage, spawn — le Nether cherche une poche d'air sous le toit via `nether_spawn_height`) ; `App::save_world` écrit la dimension du monde chargé |

## Paramètres du Nether (`noise_settings/nether.json`)

| Champ | Valeur |
|---|---|
| `noise.min_y` / `height` | **0** / **128** (cellules 4×8×4, 4×16×4 par chunk) |
| `default_block` / `default_fluid` | `netherrack` / `lava` |
| `sea_level` | 32 (mer de lave sous y=32 via l'aquifère désactivé) |
| `aquifers_enabled` / `ore_veins_enabled` | **false** / **false** |
| `legacy_random_source` | **true** |
| `surface_rule` | `bedrock_floor` (y≤0 + gradient 0..5), `bedrock_roof` (inversé, y≥127 + gradient) → `netherrack`, matériaux par biome (`soul_sand`/`soul_soil`, `crimson_nylium`/`warped_nylium` + `*_wart_block`, `basalt`/`blackstone`/`gravel`), `lava` dans les trous sous y=32 |
| `noise_router` | `final_density = squeeze(0.64 × interpolated(blend_density(2.5 + y_gradient(0..24) × (… + nether/base_3d_noise))))`, `initial_density_without_jaggedness = 0`, `temperature`/`vegetation` = `shifted_noise` (`shift_x`/`shift_z` = `shift_a`/`shift_b` de `minecraft:offset`), seuils de surface `patch`, `netherrack`, `nether_wart`, `soul_sand_layer`, `gravel_layer`, `nether_state_selector` |

**Biomes** : `MultiNoiseBiomeSourceParameterList.Preset.NETHER` (5 entrées de
`Climate.parameters`, valeurs exactes de Java) — `nether_wastes` (0,0),
`soul_sand_valley` (T 0, H -0.5), `crimson_forest` (T 0.4), `warped_forest`
(T 0, H 0.5, offset 0.375), `basalt_deltas` (T -0.5, offset 0.175).
Les biomes du Nether sont y-indépendants (continentalness/erosion/depth nuls).

**Carvers** : `nether_cave` (`configured_carver/nether_cave.json`, probabilité
0.2, `replaceable = #nether_carver_replaceables`, lave sous
`lava_level = above_bottom 10`). Le tag `nether_carver_replaceables`
(#base_stone_nether + #base_stone_overworld + #dirt + #nylium + #wart_blocks +
soul_sand/soul_soil) et `base_stone_nether`/`nylium`/`wart_blocks`/
`soul_fire_base_blocks` ont été ajoutés à `tags.rs` (extraits du client.jar).

## `legacy_random_source` (porté)

`RandomState` (Java) bascule **tout** l'aléa du worldgen sur `LegacyRandomSource`
(LCG 48 bits) quand `legacy_random_source: true` :

| Élément | Mode moderne (Overworld) | Mode Legacy (Nether) |
|---|---|---|
| `RandomState.random` | `XoroshiroRandomSource(seed).forkPositional()` | `LegacyRandomSource(seed).forkPositional()` |
| `fromHashOf(name)` | MD5 de `"minecraft:name"` | `String.hashCode() ^ seed` |
| `at(x,y,z)` | `Mth.getSeed(x,y,z) ^ seed` (Xoroshiro) | `Mth.getSeed(x,y,z) ^ seed` (Legacy) |
| `temperature` / `vegetation` | `NormalNoise.create` (params du JSON) | `NormalNoise.createLegacyNetherBiome(LegacyRandomSource(seed+0/+1), (-7, [1,1]))` |
| `minecraft:shift` | params du JSON | **amplitude 0** (`NoiseParameters(0, [0.0])`) |
| `terrain` (`base_3d_noise`) | `random.fromHashOf("minecraft:terrain")` | `BlendedNoise.withNewRandom(new LegacyRandomSource(seed))` |
| `aquifer`/`ore`/`bedrock_*`/`surface` | fabriques Xoroshiro | fabriques Legacy (`forkPositional`) |

Implémentation Rust : `rng.rs` (`LegacyPositionalRandomFactory`,
`RandomSource { Xoroshiro, Legacy }`, `PositionalFactory`, trait `RngLike`),
`noise.rs` (`PerlinNoise::create_legacy` — branche `p_230517_ = false` avec
`skipOctave` réellement consommé —, `NormalNoise::create_legacy_nether_biome`,
`BlendedNoise` génériques), `router.rs` (`NoiseFactory` legacy : cas spéciaux
`temperature`/`vegetation`/`shift` et `blended_noise`), `chunk_gen.rs`
(fabriques `random`/`aquifer`/`ore`/gradients Legacy), `surface.rs`
(`generate_bands` générique, `SurfaceSystem.noise_random: PositionalFactory`).

**Cross-validation Java bit-à-bit** (`/tmp/opencode/refgen_nether/
RefGenNether.java`, 3 graines 42/12345/-777) : `forkPositional`,
`fromHashOf("minecraft:offset").nextLong`, `aquifer.at(-1,0,2).nextInt(...)`,
`createLegacyNetherBiome` (température + végétation, 4 points), `NormalNoise.create`
sur source Legacy (`minecraft:offset`, 3 points) et `BlendedNoise` legacy
(nether : 0.25/0.375/80/60/8, 3 points) — **bits IEEE-754 identiques**
(`legacy_random_source_matches_java_reference`).

## Features du Nether (9 types portés)

| Type Java | Config JSON | Rôle |
|---|---|---|
| `glowstone_blob` (`GlowstoneFeature`) | `{}` | pierre lumineuse accrochée au plafond (netherrack/basalt/blackstone), 1500 extensions |
| `huge_fungus` (`HugeFungusFeature`) | `valid_base_block`, `stem_state`, `hat_state`, `decor_state`, `replaceable_blocks`, `planted` | champignons géants (crimson : tige `crimson_stem`, chapeau `nether_wart_block`, déco `shroomlight` ; warped), tige 4..13(+×2), chapeau avec gouttes et lianes |
| `nether_forest_vegetation` | `spread_width/height`, `state_provider` | racines/pousses/champignons miniatures sur nylium (`can_survive` : `#nylium` + soul_soil + `#dirt`) |
| `weeping_vines` | `{}` | lianes du toit (netherrack/wart), 200 + 100 tentatives, âge 17..25 |
| `twisting_vines` | `spread_width/height`, `max_height` | lianes du sol (netherrack/warped_nylium/warped_wart_block) |
| `basalt_pillar` | `{}` | piliers de basalte (colonne + excroissances, 7×7) |
| `basalt_columns` | `height`, `reach` (IntProvider) | colonnes (spirale `randomBetweenClosed`, `findSurface`/`findAir`, `CANNOT_PLACE_ON`) |
| `delta_feature` | `contents`, `rim`, `size`, `rim_size` | flaque de lave à anneau de magma (`withinManhattan` trié par distance) |
| `netherrack_replace_blobs` | `target`, `state`, `radius` | blobs de basalte/blackstone (ellipsoïde, `findTarget` vers le bas) |

Déjà portés (P2d) et utilisés tels quels par le Nether : `ore` (quartz, magma,
or, blackstone, gravel, soul_sand), `scattered_ore` (anciens débris),
`random_patch` (feu, feu des âmes, racines carmin, champignons), `spring_feature`
(sources de lave, `valid_blocks = #base_stone_nether`), `simple_block` (feu/soul
fire : `can_survive` ajouté — base solide pour le feu, `#soul_fire_base_blocks`
pour le feu des âmes).

## Portails (`src/world/block/portal.rs`)

Ports de `PortalShape`, `BaseFireBlock` (activation), `PortalForcer`
(`findPortalAround`, `createPortal`) et `Entity.findDimensionEntryPoint`
(coordonnées ÷8/×8, cooldown 300 ticks).

| API | Rôle |
|---|---|
| `portal_block_id()` / `portal_state(axis)` / `is_portal_state` / `axis_of_state` | `nether_portal[axis=x|z]` (`assets/minecraft/blockstates/nether_portal.json` présent : `axis=x → nether_portal_ns`, `axis=z → nether_portal_ew`) |
| `try_ignite_portal(world, pos)` | pos = position du **feu** (air devant l'obsidienne) : obsidienne adjacente + `PortalShape.findEmptyPortalShape` (2×3 … 21×21) → remplit l'intérieur. Renvoie `false` sinon (aucun feu posé : l'API ne porte que les portails) |
| `try_ignite_portal_click(world, clicked, face)` | variante « clic sur l'obsidienne » (`clicked + normale(face)`) — à câbler dans `use_block` quand l'item tenu est un briquet (`is_flint_and_steel_item(ItemStack.id)`) |
| `PortalTravelState` | cooldown 300 ticks (`tick()` par tick de jeu, `in_cooldown`, `mark_travelled`) |
| `portal_travel(&mut state, &from, &mut to, pos)` | Voyage : échelle `from.dimension.portal_scale()` (÷8 vers le Nether, ×8 vers l'Overworld), recherche du portail le plus proche (`find_closest_portal`, rayon 16 si destination Nether sinon 128, chunks **chargés**), sinon `create_portal` (spirale 16, `canHostFrame`, cadre 2×3 d'obsidienne + blocs de portail, plateforme de secours à `clamp(y, 70, max_y-9)`), renvoie `PortalTravel { position, axis }` et pose le cooldown |
| `create_portal` / `find_closest_portal` / `portal_rectangle` / `travel_position` | briques exposées (tests, tooling) |

**Câblage restant (app, hors périmètre)** :
1. `use_block` : si l'item tenu est un briquet et `try_ignite_portal_click(...)`,
   consommer la durabilité (le feu n'est pas posé) ;
2. boucle de jeu : si le bloc aux pieds du joueur est un portail
   (`is_portal_state(world.get_state_world(...))`), appeler
   `portal_travel(&mut portal_state, &overworld, &mut nether, pos)` — le second
   monde doit exister (`World::with_seed_and_dimension(seed, Nether)`, chargé par
   `load_dimension_blocking`) ; à la réponse, déplacer le joueur dans le monde
   cible (`PortalTravel::position`), permuter les `Arc<Mutex<World>>` de l'App et
   recréer l'`AsyncMesher` ;
3. afficher le cooldown (fumée violette) et le brouillard rouge du Nether
   (`nether_fog_color()`, luminosité `Dimension::Nether.ambient_light()`) dans
   `render/` — aucun `set_dimension_effects` n'est requis, les deux valeurs
   constantes sont exposées par `gen::dimension`.

## Validation P7

- **Cross-validation Java legacy** (voir plus haut) : 3 graines × (fork,
  `fromHashOf`, centres d'aquifère, température/végétation legacy, offset legacy,
  BlendedNoise legacy) — bits identiques.
- **Paramètres** : `min_y=0`, `height=128`, `default_block=netherrack`,
  `default_fluid=lava`, aquifères/filons désactivés, mer de lave 32,
  `legacy_random_source`, bedrock **bas et haut** présents.
- **Génération** : netherrack massif (> 16 000 blocs/chunk), bedrock y=0 et
  y=127 sur les 256 colonnes, aucune pierre, vide au-dessus de y=128 ;
  déterminisme (2 générateurs) et deux graines différentes ; biomes cohérents
  (≤ 5 biomes, peu de bascules par zone).
- **Features** : sur 3×3 chunks décorés — glowstone, quartz, magma, lave et
  végétation des forêts (racines, champignons, wart blocks, shroomlight).
- **Portails** : cadre 2×3 activé (axe/cadre vérifiés), cadre percé ou mauvais
  matériau refusé, cadre 21×21 rempli (441 blocs), création puis recherche du
  portail d'arrivée (plateforme d'obsidienne), voyage ÷8 (cible ≈ x/8) et retour
  ×8, cooldown 300 ticks qui bloque le second voyage immédiat.
- **Stockage** : `dimensions/nether/states.json` +
  `block_entities.json` séparés de la racine, migration implicite
  (fichiers racine = Overworld), `save_world` suit la dimension du monde.
- **Performance (release)** : Nether **~5-8 ms/chunk** en mono-thread (terrain
  NOISE→SURFACE→CARVERS ; meilleur lot 5,00 / moyenne 6,31 mesurés — cible
  < 10 ms), et **~3,2 ms/chunk** en parallèle au démarrage (`rayon`, 625 chunks).
  Répartition mesurée : remplissage ~2,5 ms, heightmaps ~0,3 ms, surface
  ~1-1,5 ms (le biome du Nether est y-indépendant : `SurfaceContext` le
  mémoïse tant que la cellule quart de y ne change pas), carvers ~0,45 ms.
  Test : `nether_generation_performance` (temps CPU, meilleur lot).

## Limites connues (P7)

- `create_portal`/`find_portal`: la recherche Vanilla utilise le **POI manager**
  (chargement des chunks de la zone) ; ici la recherche se limite aux chunks
  **déjà chargés** et le repli génère le voisinage de la cible (3×3 chunks) —
  comportement identique en pratique pour un joueur venant d'un portail.
- La spirale de `createPortal` et `BlockPos.withinManhattan` conservent l'ordre
  de Java ; `BlockPos.spiralAround` est réimplémenté (même rayon, ordre de
  parcours approché) et les positions `withinManhattan` sont triées par distance
  de Manhattan (l'ordre intra-distance de Java n'est pas garanti).
- Les **entités** ne traversent pas les portails (seul le joueur est prévu) ;
  le retour Overworld garde la position d'entrée Vanilla (`enteredNetherPosition`
  non suivi, le cooldown suffit).
- Le feu hors cadre n'est **pas** posé par `try_ignite_portal` (l'API ne porte
  que les portails) ; `isFaceSturdy` des conditions reste approximé par « bloc
  plein » (comme P2d/P2e).
- Les biomes de surface du Nether utilisent `BiomeManager.getBiome` avec
  `legacy_random_source = true` (`biome_y = 0`, comme Java) et les bruits de
  surface Legacy ; le `MultiNoiseBiomeSource` du Nether est y-indépendant.

---

# P8 — dimension End (`the_end`)

Port de la **troisième dimension** : génération de l'End
(`noise_settings/end.json`, `TheEndBiomeSource`, île centrale, îles
extérieures), **piliers d'obsidienne** (`SpikeFeature`), features de l'End
(chorus, petites îles, gateway), **portail de sortie** (`EndPodiumFeature`) et
arrivée sur la plateforme d'obsidienne.

## Infrastructure de dimensions (P8)

| Module | Rôle |
|---|---|
| `dimension.rs` | `Dimension { Overworld, Nether, End }` : `dir_name` (`end`), `key` (`minecraft:the_end`), `noise_settings` (`end`), `biome_preset` (`the_end`), `carvers` (**aucun** : `carvers: {}` sur les 5 biomes), `has_skylight` (**false**), `portal_scale` (**1.0**), `portal_destination` (End → Overworld), `ambient_light` (**1.0**, `EndEffects.forceBrightLightmap`), `min_y` 0 / `height` 256 ; `end_fog_color()` = `0xA080A0` × 0.15 = `[0.0941, 0.0753, 0.0941]` (`EndEffects.getBrightnessDependentFogColor`) et `end_clear_color()` |
| `biome.rs` | `TheEndBiomeSource` (`end`/`highlands`/`midlands`/`islands`/`barrens`) + `BiomeSource { MultiNoise, TheEnd }` ; `BiomeSource::load(root, "the_end", …)` construit la source de l'End (aucun fichier `multi_noise_biome_source_parameter_list/the_end.json` n'existe : `dimension/the_end.json` porte `biome_source: minecraft:the_end`) |
| `chunk_gen.rs` | `biome_at`/`biome_at_quart` délèguent à la source ; `end_podium_y`, `place_end_exit_podium` (part locale au chunk) ; `EndSpike` + `end_spikes(seed)` (`SpikeFeature.getSpikesForLevel`) |
| `feature/end.rs` | `chorus_plant` (`ChorusPlantFeature` + `ChorusFlowerBlock.generatePlant`/`growTreeRecursive` + `getStateForPlacement`), `end_island` (`EndIslandFeature`), `end_spike` (`SpikeFeature` : cylindre d'obsidienne, cage de barreaux, bedrock au sommet), `end_gateway` (`EndGatewayFeature`) |
| `world/block/portal.rs` | `is_end_portal_state`, `is_in_end_portal`, `end_portal_travel` (End → Overworld), `make_obsidian_platform` (`ServerLevel.makeObsidianPlatform`), `END_SPAWN_POINT` (100, 50, 0) |
| `saves.rs` | `saves/<monde>/dimensions/end/{states.json, block_entities.json}` (`dimension_dir_in`) |
| `app/session.rs` | `load_dimension_blocking(…, End, …)` : 5×5 chunks de l'île + 3×3 autour de la plateforme, `make_obsidian_platform`, spawn `(100.5, 50.0, 0.5)` ; `try_portal_travel` détecte `nether_portal` **et** `end_portal` |

## Paramètres de l'End (`noise_settings/end.json`)

| Champ | Valeur |
|---|---|
| `noise.min_y` / `height` | **0** / **128** (cellules **8×4×8** : `size_horizontal: 2`, `size_vertical: 1`) — le `DimensionType` fait 256 de haut, rempli jusqu'à 128 |
| `default_block` / `default_fluid` | `end_stone` / `air` |
| `sea_level` | 0 |
| `aquifers_enabled` / `ore_veins_enabled` | **false** / **false** |
| `legacy_random_source` | **true** (mêmes fabriques Legacy que le Nether : `RandomState.random`, `Blender`, `fromHashOf`) |
| `surface_rule` | **`{"type": "block", "result_state": end_stone}`** : aucune règle de surface, aucun bedrock, aucun deepslate |
| `spawn_target` | vide (`find_spawn` → `(0, 0)`) |
| `noise_router` | `final_density = squeeze(0.64 × interpolated(blend_density(slideEnd(sloped_cheese))))` ; `erosion = cache_2d(end_islands)` ; `initial_density_without_jaggedness = slideEnd(add(cache_2d(end_islands), -0.703125))` ; les autres champs sont nuls |
| `end/sloped_cheese` | `add(end_islands, end/base_3d_noise)` — `base_3d_noise` = `old_blended_noise(0.25, 0.25, 80, 160, 4.0)` (Legacy : `LegacyRandomSource(seed)`) |

**Géométrie obtenue** (graine 42, mesurée) : l'île centrale est une **plaque
flottante** d'`end_stone` de y≈12 à y≈61 sur un rayon de ~100 blocs (le
`the_end` du biome couvre, lui, 64 chunks = 1024 blocs : le reste est du vide),
le bord se referme entre x=96 et x=112, puis le vide jusqu'à ~830 blocs où
commencent les **îles extérieures** (petites plaques à y≈30..70, jusqu'à
plusieurs milliers de blocs) ; le fond de la dimension est **ouvert** (aucun
bedrock de sol).

## Biomes (`TheEndBiomeSource`)

`getNoiseBiome(quartX, quartY, quartZ, sampler)` : `l = (x) >> 4`,
`i1 = (z) >> 4` ; si `l² + i1² ≤ 4096` → `the_end` ; sinon `erosion`
(`cache_2d(end_islands)`) évalué au centre du chunk (`((l·2+1)·8, quartY·4,
(i1·2+1)·8)`) : `> 0.25` → `end_highlands`, `≥ -0.0625` → `end_midlands`,
`< -0.21875` → `small_end_islands`, sinon `end_barrens`. Le biome est
**y-indépendant** ; `region_biomes`/`BiomeManager` passent par
`biome_at_quart`, donc le filtre `biome` de la décoration et les règles de
surface restent cohérents.

## Piliers d'obsidienne (`SpikeFeature`)

`end_spikes(seed)` : `LegacyRandomSource(seed).nextLong() & 65535` puis
`Util.toShuffledList(IntStream.range(0, 10), LegacyRandomSource(i))` ; pour
l'index `i` (angle fixe `2·(-π + π/10·i)`) le décalage `l` donne rayon
`2 + l/3`, hauteur `76 + l·3` et cage (`guarded`) pour `l ∈ {1, 2}`. Le pilier
est un **cylindre** d'obsidienne (`dx² + dz² ≤ r² + 1`) de `min_y` à
`height - 1`, **air** au-dessus de y=65 dans la boîte 11×11, **bedrock** à
`height` (l'`EndCrystal` n'est pas simulé) et, si `guarded`, une cage 5×5 de
barreaux de fer sur `height..height+3`. La feature est placée par la
décoration (étape 4 de `the_end`) dans le chunk qui contient le centre
(`isCenterWithinChunk`).

## Portail de sortie (`EndPodiumFeature`)

Le podium est posé **pendant la génération du chunk** (chaque chunk de
`(-1..0, -1..0)` pose sa part, sans région 3×3), à
`getHeightmapPos(MOTION_BLOCKING_NO_LEAVES, (0,0,0)).below()` = sommet de
l'île centrale (~y=61 pour la graine 42) :

- disque de rayon 2.5 (`d² ≤ 6`) au niveau du podium : **`end_portal`** (sauf
  la colonne centrale), anneau 2.5..3.5 (`d² ≤ 12`) : **bedrock** ;
- sous le podium : bedrock (disque) / `end_stone` (anneau) ; au-dessus : air ;
- colonne centrale de bedrock sur 4 blocs et 4 **torches murales** à `+2`.

Vanilla crée le podium **inactif** (`spawnExitPortal(false)`) et ne pose les
`end_portal` qu'à la mort du dragon (`spawnExitPortal(true)`). Le combat du
dragon est porté (`entity/boss.rs`, `app/mobs.rs` : première visite →
`FightEvent::SpawnExitPortal { active: false }`, mort → `active: true`) ;
`chunk_gen::place_end_exit_podium` pose le podium actif à la génération puis
le combat le réinitialise à la première visite (écart de génération
documenté). L'entrée dans un bloc `end_portal` déclenche
`end_portal_travel` : le joueur réapparaît au **spawn du monde** d'arrivée
(`Entity.findDimensionEntryPoint` End → Overworld), échelle ×1 et cooldown
300 ticks. À l'arrivée dans l'End, `make_obsidian_platform` reconstruit la
plateforme d'obsidienne 5×5 (y=48) et la poche d'air 5×5×3 autour de
`END_SPAWN_POINT` (100, 50, 0).

## Features de l'End (4 types portés)

| Type Java | Config JSON | Rôle |
|---|---|---|
| `chorus_plant` (`ChorusPlantFeature`) | `{}` | `generatePlant(…, 8)` : tige verticale (`nextInt(4)+1(+1)`), ramifications horizontales (`nextInt(4)(+1)`) jusqu'à la profondeur 4, fleur `age=5` en pointe ; état de connexion `down/up/north/east/south/west` recalculé à chaque pose |
| `end_island` (`EndIslandFeature`) | `{}` | amas d'`end_stone` (rayon initial `nextInt(3)+4`, couches descendantes `-nextInt(2)-0.5`) |
| `end_spike` (`SpikeFeature`) | `spikes: []` | piliers de la graine (`end_spikes`) ; config explicite acceptée |
| `end_gateway` (`EndGatewayFeature`) | `exact: true, exit: [100, 50, 0]` | cadre de bedrock (croix verticale + axe sur 2 de haut) et bloc `end_gateway` au centre ; le niveau central est dégagé |

Déjà portés et utilisés tels quels : `simple_block`, `random_patch`, `ore`
(aucun dans les biomes de l'End), `no_op`.

## Validation P8

- **Cross-validation Java** (`/tmp/opencode/refgen_end/RefGenEnd.java`) :
  `LegacyRandomSource`, `Util.toShuffledList` (Fisher-Yates `nextInt(j)`),
  `Mth.floor(42·cos/sin)` → les 10 piliers (centre, rayon, hauteur, cage) de
  4 graines sont **identiques** (test `end_spikes_match_java_reference`).
  `EndIslandNoise`/`SimplexNoise` étaient déjà cross-validés bit-à-bit en P2a
  (`simplex_noise_end_islands_reference`).
- **Paramètres** : min_y 0, hauteur 128, cellules 8×4×8, `end_stone`/air,
  legacy, aquifères/filons désactivés, mer 0, **aucun** bedrock/deepslate,
  `surface_rule` = bloc, aucun carver, source `TheEndBiomeSource`.
- **Génération** : île centrale (surface `end_stone` à y≈61, plaque de y≈12,
  vide au-dessus, vide sous l'île, 0 bedrock hors podium), bord de l'île
  (chunk `(5,0)` plein → `(6,0)` bord → `(12,0)` vide), îles extérieures
  (45 685 `end_stone` sur 120..130 × −4..4 à ~2000 blocs), biomes
  (`the_end` dans le disque de 64 chunks, ≥ 3 biomes extérieurs au-delà,
  y-indépendant), déterminisme (2 générateurs bit-à-bit, 2 graines ≠).
- **Piliers** : 10 piliers (positions Vanilla), cylindre d'obsidienne,
  bedrock au sommet, air dégagé au-dessus de 65, cage de barreaux pour les
  piliers `guarded`, aucun débordement hors du rayon.
- **Features** : chorus sur `end_highlands` (83 blocs mesurés chunk `(80,2)`,
  fleurs `age=5`, tiges sur `end_stone`), `end_gateway_return` (forme exacte),
  `end_island` (amas d'`end_stone`).
- **Portail** : `end_portal` + bedrock du podium, `is_in_end_portal` (AABB),
  `end_portal_travel` (spawn de l'Overworld, ×1, cooldown 300 ticks, refus
  depuis l'Overworld), `portal_destination_for` (end_portal → End depuis
  l'Overworld/le Nether), voyage Overworld → End posant le joueur sur la
  plateforme (`overworld_end_portal_travels_to_end_platform`), plateforme
  d'obsidienne 5×5 (y=48) + air.
- **Stockage** : `dimensions/end/states.json` séparé de la racine et du
  Nether ; `load_dimension_blocking(End)` (34 chunks, spawn
  `(100.5, 50.0, 0.5)` sur la plateforme) ; `World::with_seed_and_dimension`
  + décoration → pilier `(42, 0)`.
- **Performance (release)** : **5,0 ms/chunk** (meilleur lot) / 5,4
  (moyenne) sur les îles extérieures (`end_generation_performance`, cible
  < 10 ms ; ~7,0 ms avant la mémoïsation par colonne d'`end_islands`).

## Limites connues (P8)

- **Combat de l'Ender Dragon** porté depuis : `EndDragonFight`
  (`entity/boss.rs`, cristaux, portail de sortie, œuf de dragon, respawn du
  dragon et passerelles de sortie), appliqué par `app/mobs.rs` (tick du
  combat) et câblé à l'arrivée dans l'End ; `end_gateway_delayed` est posé à
  la mort du dragon (`place_fight_gateway`).
- **`end_gateway`** : l'état `TheEndGatewayBlockEntity` est porté
  (`world/block_entity/end_gateway.rs`, carte `World::end_gateways`) : âge,
  cooldown (100 → 40 via `triggerCooldown`, palier de 2400 ticks), sortie
  exacte ou différée (`find_or_create_valid_teleport_pos` + île `end_island`),
  sélection aléatoire des entités (joueur, mobs, items, projectiles), perle de
  l'Ender (propriétaire téléporté, perle retirée) et persistance
  `block_entities.json`/NBT (`Age`, `ExitPortal`, `ExactTeleport`). Le gateway
  « return » (`exit: [100, 50, 0]`, `exact: true`) est généré avec sa config.
- **Cadre `end_portal_frame` d'un stronghold** : les 12 cadres sont générés
  (avec leurs yeux aléatoires, comme Vanilla) et l'**insertion d'un œil de
  l'Ender** est portée (`world::block::portal::try_insert_end_eye`, clic dans
  `app/gameplay.rs`, import/export Java et sauvegarde) : le 12e œil active le
  portail 3×3. Le voyage **Overworld → End** charge l'End et pose le joueur sur
  la plateforme d'obsidienne (`END_SPAWN_POINT`), sans mise à l'échelle ; le
  retour passe par le podium (`end_portal_travel`).
- `end_islands` est mémoïsé par colonne (`Kind::EndIslands`) : Vanilla ne le
  mémoïse que dans `erosion`/`initial_density_without_jaggedness`, mais la
  fonction est pure en (x, z) — **valeurs bit-à-bit identiques**, c'est une
  optimisation (7,0 → 5,0 ms/chunk).
- Les **entités** du worldgen de l'End (cristaux, entités du gateway) ne sont
  pas simulées ; `EndSpikeFeature` place le bedrock du sommet à leur place.

---

# P2k — compléments d'audit worldgen 1.20.1

Audit et comblement des écarts restants dans `src/world/gen/**` (références
Java 1.20.1 décompilées de `mcp_reborn`).

## Fossil

- `feature/fossil.rs` s'appuie désormais sur le moteur commun
  `structure/template.rs` (`StructureTemplate::place_in_world_with_rng`,
  `Processor::process_with_random`) : le RNG de feature
  (`StructurePlaceSettings.setRandom(randomsource)`) est partagé par le choix
  de palette et `BlockRotProcessor`/`BlockAgeProcessor`, tandis que
  `RuleProcessor` garde son RNG positionnel `RandomSource.create(Mth.getSeed(pos))`
  par bloc.
- Les 11 `StructureProcessor` 1.20.1 sont parsés (`block_ignore`, `block_rot`,
  `gravity`, `jigsaw_replacement`, `rule`, `nop`, `block_age`,
  `blackstone_replace`, `lava_submerged_block`, `protected_blocks`, `capped`
  avec `limit` en `IntProvider`).
- Les règles supportent les 6 `RuleTest` Vanilla (`always_true`,
  `block_match`, `blockstate_match`, `tag_match`, `random_block_match`,
  `random_blockstate_match`) pour l'entrée **et** la localisation, ainsi que
  `linear_pos` et `axis_aligned_linear_pos` (distance calculée depuis
  `original_pos`, 2e argument de `placeInWorld`, comme `ProcessorRule`).
  `block_entity_modifier` `append_loot` est parsé et conservé dans
  `JsonRule::loot_table` ; le moteur n'a pas de block entity `brushable`
  (`suspicious_sand`/`suspicious_gravel`), la table reste donc à câbler hors
  périmètre worldgen.
- Note de version : dans `ProcessorRule` 1.20.1, `location_predicate` est un
  `RuleTest`, pas un `LocationPredicate` d'advancement (`location_placed` /
  `location_match` n'existent pas pour les processeurs de structures en
  1.20.1) ; les 6 types réels sont couverts.

## Jigsaw

- `JigsawConfig::start_height` est parsé comme `HeightProvider` complet :
  forme simplifiée `{"absolute": n}` du jeu de données, `constant`,
  `uniform`, `biased_to_bottom`, `very_biased_to_bottom`, `trapezoid`,
  `weighted_list` ; le tirage a lieu dans `find_stub` **avant**
  `Rotation.getRandom`, comme `JigsawStructure.findGenerationPoint`. Le champ
  public `start_height: i32` est conservé (compatibilité `/place jigsaw`), les
  providers non constant-absolu passant par `JigsawConfig::start_height_provider`.
- `parse_processor` couvre les 11 types ; un type inconnu (processor_list ou
  inline) est ajouté au diagnostic `TemplatePoolRegistry::unsupported`
  (`processor:<type>`), de même qu'un `element_type` inconnu.
- `feature_pool_element` (décor des villages : `spruce`/`oak`/`acacia`/
  `pine`, `flower_plain`, `patch_*`, `pile_*` ; `sculk_patch_ancient_city`)
  est **posé** : `PoolElementStructurePiece` appelle
  `StructureWorld::place_feature` → `ChunkStructureWorld` construit une vue
  `WorldGenRegion` mono-chunk (`WorldGenRegion::new_single`) et exécute
  `PlacedFeature.place` (`place_placed_without_biome`, sans `BiomeFilter`),
  avec le RNG de la pièce. Approximation documentée : les écritures hors du
  chunk courant sont ignorées (comme pour les templates de structures).

## Feuilles / arbres

- `TreeFeature.updateLeaves` porté dans `feature/tree.rs` : parcours en largeur
  depuis les troncs (`#minecraft:logs` = distance 0), `distance` 1..6 écrite
  sur les feuilles, plafond 7, blocs des racines/décorateurs pleins bloquant la
  propagation ; `persistent` reste `false` (configs). Tags `logs`/`leaves`
  1.20.1 ajoutés à `tags.rs`.
- `StructureTemplate.updateShapeAtEdge` est appliqué après la pose des arbres
  (P2l) : `TreeFeature.place` transmet le `DiscreteVoxelShape` de `updateLeaves`
  à `shape_update::update_shape_at_edge` (formes d'escaliers/barrières/vignes
  aux bords, comme Vanilla).

## End gateway

- Helpers purs portés dans `feature/end.rs` sur le trait `EndGatewayLevel` :
  `find_tallest_block`, `find_exit_position` (rayon 5, centre et bedrock
  exclus, `.above()`), `find_exit_portal_xz_pos_tentative` (direction
  normalisée ×1024, balayage chunks), `find_valid_spawn_in_chunk`
  (`end_stone` + 2 blocs non pleins, ordre `betweenClosed` x→y→z, distance au
  centre), `find_or_create_valid_teleport_pos` (`Found` / `NeedsIsland`,
  origine d'île `y=75`), `end_island_rng_seed` (`BlockPos.asLong`),
  `resolve_gateway_exit` (`exact` vs `find_exit_position`, téléport
  `(x+0.5, y, z+0.5)`). `EndGatewayConfig::exit_block_entity` expose
  `exit`/`exact` pour `setExitPosition`.
- Intégration : `world/block_entity/end_gateway.rs` porte
  `TheEndGatewayBlockEntity` sur ces helpers (`World::end_gateways`,
  `teleport_entity`, `spawn_gateway_portal`, île `end_island`, persistance
  `block_entities.json`/NBT) ; `app::gameplay::try_end_gateway_travel` tick
  les passerelles chargées (entités, cooldown, bloquevent 1, perle de
  l'Ender).

## Structures

- `StructureKind::Unsupported` n'est utilisé par **aucun** type Vanilla
  1.20.1 : les 33 fichiers `worldgen/structure/*.json` (16 types) sont
  couverts ; la variante reste le repli pour un type de datapack inconnu.
- Beardifier : les jonctions jigsaw sont bien collectées et appliquées.



---

# P2l — finitions worldgen (formes aux bords, `findBiomeHorizontal`, RNG)

## `updateShapeAtEdge` / `updateFromNeighbourShapes` (`shape_update.rs`)

Port de `StructureTemplate.updateShapeAtEdge` (`StructureTemplate.java`),
`Block.updateFromNeighbourShapes` (`Block.java`, ordre
`WEST,EAST,NORTH,SOUTH,DOWN,UP`), `DiscreteVoxelShape.forAllFaces` /
`AxisCycle` (`NONE`/`FORWARD`/`BACKWARD`) et des `BlockState.updateShape`
1.20.1 nécessaires :

- **Templates** : `StructureTemplate::place_in_world` collecte les blocs
  effectivement écrits (`list3`), appelle `updateShapeAtEdge` puis
  `updateFromNeighbourShapes` sur chaque bloc — sauf quand
  `StructurePlaceSettings.known_shape` est vrai. `SinglePoolElement` (templates
  jigsaw : villages, bastion, ancienne cité, avant-poste, trail ruins) pose
  `knownShape = true`, exactement comme Java, donc ces templates ne subissent
  pas ces passes. Les templates non-jigsaw (igloo, épave, ruine océanique,
  portail en ruine, fossile) et `FossilFeature` les subissent.
- **Arbres** : `TreeFeature.place` construit le `DiscreteVoxelShape` depuis
  `updateLeaves` et appelle `updateShapeAtEdge(region, 3, shape, bbox.min)`.
- **Blocs** : barrières/murets/barreaux-vitres (`FenceBlock`, `WallBlock`,
  `IronBarsBlock`), portillons (`in_wall`), escaliers (`shape`), coffres
  doubles (`type`), lits, portes, plantes doubles, `SnowyDirtBlock`,
  `VineBlock`, `MultifaceBlock` (`glow_lichen`/`sculk_vein`), `ChorusPlantBlock`,
  `HugeMushroomBlock`, torches, bannières, panneaux, lanternes, échelles,
  cacao, cloches (simple/double mur), feux de camp (`signal_fire`), neige,
  tapis, `BushBlock` et sous-classes (fleurs, pousses, fougères, champignons,
  racines du Nether, fungus, `dead_bush`, `lily_pad`, cultures/tiges,
  `mangrove_propagule`), `SeaPickleBlock`, plaques de pression, pots de fleurs
  (identité, `canSurvive` hérité `true` en 1.20.1), gâteaux/bougies-gâteaux,
  `big_dripleaf`, racines suspendues, spore blossom, panneaux suspendus.
- **Écarts documentés** : `getBlockSupportShape` n'est pas exposé par les
  données Prismarine ; les tests de support utilisent les boîtes de collision
  avec les exceptions utiles (feuilles → support vide, `soul_sand`/`mud` →
  plein, `snow` → `SHAPE_BY_LAYER[layers]`, `SupportType.CENTER`/`RIGID` via
  `face_slice_contains`). `RedStoneWireBlock`/`RepeaterBlock`/`NoteBlock`
  `updateShape` ne sont pas appelés aux emplacements Vanilla où
  `updateShapeAtEdge` s'exécute (jigsaw en `knownShape = true`, arbres et
  templates non-jigsaw sans ces blocs) ; ils ne sont donc pas dupliqués ici.
- **Tests** : `shape_update::tests` (barrière au bord, escaliers
  perpendiculaires `outer_right`, murets, torche/panneau sans support, vigne,
  ordre des 6 faces) ; `template::tests` (mise à jour au placement,
  `known_shape`, torche retirée, consommation `LootTableSeed`).

## `BiomeSource.findBiomeHorizontal`

`placement::find_biome_horizontal` est un port public complet (8 arguments
Java : `x,y,z,radius,increment,predicate,random,findClosest,sampler`) ;
`concentric_ring_chunks_with_biomes` l'utilise avec `radius = 112`,
`increment = 1`, `findClosest = false`, `y = 0`. `Math.round(double)` est
émulé par `floor(x + 0.5)`. Deux tests golden Java (`BiomeOracle.java`) :
12 cas `findBiomeHorizontal` (4 positions × 3 graines, dont le carré complet
et `findClosest = true`) et `generateRingPositions` (3 graines × 4 anneaux)
sur un biome synthétique. Le rayon `100` chunks de `EnderEyeItem.use` n'est
**pas** appliqué par Java aux placements `ConcentricRings`
(`ChunkGenerator.getNearestGeneratedStructure` parcourt tous les anneaux ;
le rayon ne sert qu'aux `RandomSpreadStructurePlacement`) : le port Rust de
`find_nearest_stronghold` le reflète (documenté dans `chunk_gen.rs`).

## RNG P2d (`Rng::Worldgen`)

Les features et placements utilisent `Rng::Worldgen` =
`WorldgenRandom(new XoroshiroRandomSource(seed))` (sémantique
`BitRandomSource`) : `next(bits)` = bits de poids fort du `nextLong`,
`nextLong` = deux moitiés 32 bits signées, `nextInt(bound)` par rejet,
`setFeatureSeed`/`setLargeFeatureSeed`/`setLargeFeatureWithSalt`/
`setDecorationSeed`. Test golden Java `RngOracle.java`
(`rng::tests::worldgen_random_matches_java_oracle` : `nextInt`,
`nextInt(1000)`, `nextLong`, bits de `nextFloat`/`nextDouble`, `nextBoolean`,
`setFeatureSeed`, `setLargeFeatureSeed`, `setDecorationSeed`,
`setLargeFeatureWithSalt`).

## Block entities / entités de templates

- Entités : `placeEntities` porté (`StructureEntitySpawn` → file par chunk →
  app), NBT `Pos`/`Rotation` réécrits et `UUID` retiré ; `finalizeSpawn`
  reste non rejoué.
- Conteneurs à butin : `LootTable` des templates et pièces procédurales mis en
  attente (`pending_loot`), `LootTableSeed` consommé (`nextLong`) pour tout
  `RandomizableContainerBlockEntity` avec NBT ; le tirage reste paresseux à
  l'ouverture.
- **Block entities NBT des templates** : porté en **P2m** (canal
  `StructureWorld::set_block_entity` → file en attente →
  `World::register_pending_containers` → `block_entity_from_nbt`) ; cf.
  section P2m. Les block entities hors registre moteur (alambic, lit, bloc de
  commande, comparateur, coffre de l'Ender) restent ignorés à la
  matérialisation.
- Portail de l'End : `portal::end_portal_frame_analog_output` porte
  `EndPortalFrameBlock.getAnalogOutputSignal` (15 si œil) ; le brancher dans
  `redstone/gate.rs::block_analog_output` reste hors périmètre de ce module.

---

# P2m — block entities de templates, `FixedBiomeSource`, finitions

## Block entities NBT des templates (`StructureTemplate.placeInWorld`)

Vanilla crée le block entity du bloc posé puis appelle
`blockentity.load(nbt)` avec le compound `StructureBlockInfo.nbt` (panneaux
`front_text`/`back_text`, bannières `Patterns`, générateurs
`SpawnData`/`SpawnPotentials`, `Items` des fourneaux/tonneaux/distributeurs/
hoppers, crânes `SkullOwner`, cloches, lits, juke-box, bureau de lecture,
blocs de structure, bibliothèque sculptée, pot décoré, blocs suspects…).

- **Canal** : `StructureWorld::set_block_entity(x, y, z, nbt)` (défaut sans
  effet pour les vues de test et `/place`, qui appliquent déjà le NBT) est
  implémenté par `ChunkStructureWorld` : la position worldgen est convertie
  en y **local moteur** (`y - min_y`) et le NBT est mis en attente dans
  `structure/template.rs`, clé `(Dimension, graine, (x, y_local, z))`
  (même modèle que `pending_loot`, sans contamination entre dimensions/
  graines). `World::register_pending_containers` consomme la file du chunk à
  son insertion (chemins synchrone, lot parallèle et asynchrone) et appelle
  `materialize_pending_block_entity`.
- **Matérialisation** (`materialize_pending_block_entity`) : l'`id` du block
  entity est déduit de l'état de bloc posé (`BlockEntity.load` crée l'instance
  depuis le bloc ; le champ `id` du NBT est remplacé), le compound est
  converti (`gen_to_anvil`) puis chargé par
  `world::block_entity::structure::block_entity_from_nbt` (réutilise
  `BlockEntity.load` : `ChestState`, `BarrelState`, `HopperState`,
  `FurnaceState`, `SignState`/`HangingSignState`, `CampfireState`,
  `DispenserState`, `SpawnerState`, `BeaconState`, `ConduitState`,
  `SkullState`, `JukeboxState`, `BellState`, `LecternState`,
  `SculkSensorState`/`SculkShriekerState`/`SculkCatalystState`,
  `EnchantingTableState`, `JigsawState`, `StructureState`, `BannerState`,
  `ChiseledBookShelfState`, `DecoratedPot`, `ShulkerBoxState`,
  `BrushableState`). `CampfireBlockEntity.lit` est aligné sur l'état `lit` du
  bloc comme `StructureState::load_structure`. Les blocs hors registre
  `BlockEntity` (`brewing_stand`, `bed`, `comparator`, bloc de commande,
  `ender_chest`) sont ignorés sans erreur.
- **Butin** : `LootTable` des conteneurs est conservé dans l'état (tirage
  paresseux à l'ouverture) et `LootTableSeed = random.nextLong()` reste
  consommé sur le RNG de `placeInWorld` (même pour un NBT sans table) pour
  garder la séquence d'aléa Vanilla.
- **Cohérence `pending_loot`** : les tables des pièces procédurales restent
  stockées en y worldgen (`set_chest_loot`), alors que certains appelants
  passent un y local. `World::resolve_pending_loot_pos` essaie `y - min_y`
  puis `y` tel quel en vérifiant le bloc conteneur du chunk : les coffres de
  structures sont désormais enregistrés à la position moteur correcte (et le
  test synthétique en y local reste valide).
- **Tests** : `template::tests::pending_block_entities_materialize_template_nbt`
  (panneau avant/arrière, générateur, coffre piégé + butin + `Items`,
  fourneau, crâne, bloc hors registre ignoré),
  `template::tests::chunk_structure_world_queues_template_block_entity_nbt`
  (conversion y worldgen → local), et
  `world::world::tests::register_pending_block_entities_materializes_template_nbt_and_loot`
  (insertion : NBT de template + table `pending_loot` en y worldgen).

## `FixedBiomeSource` (`single_biome_surface`)

- `biome.rs` : `FixedBiomeSource` (port de `FixedBiomeSource.java`) +
  variante `BiomeSource::Fixed` : `getNoiseBiome` renvoie toujours le biome,
  `possibleBiomes = {biome}`, `getBiomesWithin = {biome}`, surcharges
  `findBiomeHorizontal` (centre si `findClosest`, sinon
  `x/z ± radius` avec `nextInt(radius * 2 + 1)` ×2 et seulement si le prédicat
  accepte le biome ; aucun tirage sinon) et `findClosestBiome3d` (position
  d'origine si accepté).
- `chunk_gen.rs` : `OverworldGenerator::load_dimension_with_fixed_biome(seed,
  dim, Option<BiomeId>)` (les autres dims gardent leur source) ;
  `set_fixed_biome`/`fixed_biome_for` mémorisent le réglage par
  `(dimension, graine)` comme `generate_structures` (les appelants
  cross-module — rendu, audio, règles de surface, spawn — ne reçoivent que
  graine + dimension). `biome_at_quart` délègue à `FixedBiomeSource` ; les
  caches de colonnes/quart incluent `BiomeSource::cache_tag` (multi-noise 0,
  End 1, fixe 2 + id) pour ne pas mélanger deux sources de même graine.
  `possible_biomes` réduit à `[biome]` filtre features et structures comme
  `ChunkGenerator.createFeatures`/`createStructures` ; le raffinement des
  anneaux de stronghold utilise la surcharge `FixedBiomeSource.
  findBiomeHorizontal` (`placement::concentric_ring_chunks_with_biomes`,
  `fixed_biome: Option<u16>`).
- `gen/mod.rs` : clé du cache thread-local de générateurs
  `(dimension, graine, Option<BiomeId>)` +
  `world_gen_rc_dim_with_fixed_biome`.
- `world/world.rs` : champ `World::fixed_biome`, `World::set_fixed_biome`
  (publie le réglage global, invalide l'époque asynchrone) ; la construction
  d'un `World` sans réglage réinitialise le biome fixe de `(graine,
  dimension)`.
- `app/session.rs` : `load_native_dimension_blocking` branche
  `FixedBiomeSource` pour `world_type == single_biome_surface` (Overworld) avec
  `WorldSave.single_biome` (`minecraft:plains` par défaut comme
  `WorldPresets.SINGLE_BIOME_SURFACE`, repli `plains` si clé inconnue).
- **Tests** : `biome::tests::fixed_biome_source_matches_vanilla_overrides`
  (RNG et surcharges), `tests_single_biome` (générateur : biomes, features,
  structures, surface de désert, cache multi-noise/fixe distinct),
  `app::session::tests::load_world_blocking_single_biome_branche_fixed_biome_source`
  (branchement session + défaut plains).
- **Reste hors périmètre** : `LocateCommand.locateBiome` (commandes) garde sa
  spirale ; en source fixe le premier point testé est trouvé mais la position
  renvoyée peut différer de l'origine exacte de `findClosestBiome3d`. Les
  commentaires « pas encore branché » de `saves.rs`/écran de création sont
  hors de ce module.

## Finitions (`feature/mod.rs`, `fossil.rs`, `tags.rs`, docs)

- `bonus_chest` (`BonusChestFeature`) et `void_start_platform`
  (`VoidStartPlatformFeature`) portés dans `feature/types.rs` : les **55**
  types `configured_feature` du jar 1.20.1 se parsent sans
  `ConfiguredFeature::Unsupported` (test
  `feature::coverage_tests::all_vanilla_configured_features_parse_without_unsupported`).
  Tests de pose : `tests_features::bonus_chest_places_chest_loot_table_and_torches`
  (coffre + table `chests/spawn_bonus_chest` + `nextLong` + 4 torches) et
  `tests_features::void_start_platform_builds_platform_only_near_origin_chunk`
  (rayon 16, cobblestone au centre, stone ailleurs, chunks hors `[-1,1]`
  ignorés).
- Marqueurs « non porté » des commentaires de `feature/mod.rs` et
  `fossil.rs` remplacés par « inconnu (datapack) » : tous les types Vanilla
  1.20.1 (processeurs et features) sont portés ; un type inconnu reste refusé
  explicitement (fossil) ou listé dans `unsupported_types` (features).
- `tags.rs` : commentaire de section mis à jour (les features des grottes
  luxuriantes/géodes/mangrove sont portées ; les tags ne sont plus « parsés
  quand même »).
- `structure/mod.rs` : commentaire `is_badlands` corrigé (le tag est livré
  parmi les 69 fichiers `tags/worldgen/biome`) ; registre complet avant
  filtre de biomes.
- `shape_update.rs` : écart toujours documenté (`getBlockSupportShape` non
  exposé par Prismarine ; `RedStoneWire`/`Repeater`/`NoteBlock.updateShape`
  ne sont pas atteints par `updateShapeAtEdge` au worldgen : jigsaw
  `knownShape = true`, arbres/fossils/templates non-jigsaw sans ces blocs) ;
  `MushroomBlock.canSurvive` approxime la lumière au worldgen.
- `jigsaw.rs` : `TemplatePoolRegistry::unsupported` ne collecte que des types
  d'élément/processeur **inconnus** (datapack) ; les écarts documentés restent
  `feature_pool_element` en vue mono-chunk (écritures hors chunk ignorées) et
  `finalizeSpawn` non rejoué pour les entités de templates.
- `template.rs::from_world` : `fillFromWorld` capture toujours les block
  entities (`block_entity_to_nbt`) ; la liste `entities` reste vide
  (`World` ne possède pas les entités, qui vivent dans l'app).
