# Plan — parité Mobs / Items / Blocs / Structures (14/10/2026)

Objectif : se rapprocher de la parité Vanilla 1.20.1 sur les **mobs** (tous),
puis **inventaires, structures, blocs, items, modèle du joueur, animations**.

## Règle de vérité (non négociable)

- **`mcp_reborn/` (Minecraft 1.20.1 décompilé) est la seule vérité** pour les
  valeurs et comportements ; `minecraft_data_json/` pour les données extraites.
- **Ne rien inventer** : toute valeur (PV, vitesse, dimensions, catégorie, XP,
  butin, modèle, animation) doit être citée à sa source Java ou JSON en
  commentaire. Un manque se documente, ne se devine pas.
- Discipline du projet : `cargo check --all-targets` 0 erreur/0 warning,
  `cargo test` vert, tests ajoutés, **un seul écrivain par fichier** à un
  instant donné.

## Vague 1 — fondations (en cours)

| Agent | Périmètre | Sortie |
|---|---|---|
| Registre complet | `entity/registry.rs` (10 → ~70 mobs), `render/entity/mod.rs` (ModelKind), fallout compile (`drops/spawn/breeding/mob/models/resources`) | registre fidèle + tests |
| Vérif items/inventaires | lecture seule | liste des écarts P0/P1/P2 |
| Vérif blocs | lecture seule | liste des blocs/BE manquants |
| Vérif structures | lecture seule | liste des structures manquantes |

## Vague 2 — implémentation (après le registre, un écrivain par fichier)

1. **Modèles** (`render/entity/models/<famille>.rs`) : un agent par groupe de
   familles, portage mécanique des boîtes/pivots depuis `*Model.java`
   (mcp_reborn `client/renderer/entity/model/`). Groupes prévus :
   arachnides (spider/cave_spider/endermite/silverfish), enderman,
   aviaires (chicken/parrot/bat/allay/bee/vex/phantom), rongeurs/canidés
   (rabbit/wolf/fox/cat/ocelot), troupeaux (sheep/goat/cow/mooshroom/pig/
   panda/polar_bear), villageois (villager/wandering_trader/iron_golem/
   snow_golem/illagers), slimes (slime/magma_cube/shulker), aquatiques
   (squid/glow_squid/dolphin/turtle/axolotl/frog/tadpole/poissons),
   équidés (horse/donkey/mule/llama/camel), Nether (ghast/blaze/hoglin/
   zoglin/piglin/strider/magma_cube/wither_skeleton/zombified_piglin),
   boss (ender_dragon/wither/guardian/elder_guardian/warden?).
2. **IA** (`entity/ai/<mob>.rs` + hooks dans `entity/mob.rs`) : un agent par
   groupe (goals Vanilla par mob depuis `*Entity.registerGoals` + `ai/goal/**`).
3. **Animations** (`render/entity/animate.rs`) : un agent (portage
   `AnimationUtils` + `setupAnim` par famille).
4. **Butin** (`entity/drops.rs`) : un agent — bascule sur les **vraies tables**
   `minecraft_data_json/loot_tables/entities/*.json` via `minecraft_data::loot`
   (fin des tables codées en dur).
5. **Spawn** (`entity/spawn.rs`) : un agent — `NaturalSpawner` (groupes,
   lumières, biomes, caps par catégorie).
6. **Reproduction** (`entity/breeding.rs`) : un agent — items Vanilla par mob.
7. **Joueur** (`render/models.rs` + ressources) : un agent — skin
   (`steve.png`), animation de marche, main.

## Vague 3 — corrections issues des vérifications

Par lots P0 → P1 → P2 : items manquants (potions/aliments/outils/armures/œufs
d'apparition), blocs/block entities manquants, structures manquantes
(villages, stronghold, ancient city, bastion, fortress, end city, mansion…),
classement des onglets créatifs, formateurs de statistiques, etc.

## Vérifications (résultats)

### Blocs (rapport du 14/10)

- **P0 — 137 blocs invisibles** (`Kind::Model` à géométrie vide) : 16 lits,
  22 panneaux + 22 suspendus, 32 bannières, 17 shulkers, 14 têtes/crânes,
  **coffre** (+ piégé/ender), conduit, pot décoré, barrier/light/structure_void,
  moving_piston, end_portal/gateway, cave_air/void_air/bubble_column
  (`render/init.rs:315-333`, `block_model.rs:405-432`).
- **P0 — drops à 50 %** : l'encodage Prismarine `dropChance: 0.5` (silk/noSilk)
  est interprété comme probabilité → **45 blocs** (stone→cobblestone, toutes
  les minerais, grass→dirt, clay, bookshelf, glowstone, melon, corail…)
  tombent une fois sur deux sans soie (`minecraft_data/load.rs:308-342`,
  `app/gameplay.rs:305-310`).
- **P1 — 160 block entities manquantes** (3 portées / 41 types Vanilla) :
  bannières, panneaux, shulkers, lits, crânes, campfire, beehive, barrel,
  beacon, bell, blast_furnace, brewing_stand, comparateur, dispenser,
  dropper, enchanting_table, ender_chest, jukebox, lectern, spawner…
- **P1** — drops dépendants de l'âge (`blockAge` absent, 7 cultures) ;
  cisailles/états (nether_sprouts, seagrass, cave_vines, cobweb, composter) ;
  **~130 fences/murets/vitres sans connexions** (aucun `updateShape`).
- **P2** — collisions statiques (composter, scaffolding) ; boîtes multiples
  écrasées en cube (beacon, slime/honey) ; blocs inertes (dispenser, dropper,
  jukebox, note_block, beacon, brewing_stand, enchanting_table, TNT, fire,
  farmland, dirt_path, sponge, ice).
- **Q1** : 0 bloc sans blockstate, 0 modèle introuvable ; 374 cubes / 490
  modèles / 138 modèles vides / 1 air ; cave_air/void_air classés Model.

### Structures (rapport du 14/10)

- **33 structures JSON / 19 structure_set** ; **7 kinds portés** (16 JSON) ;
  **17 `Unsupported`** : `ancient_city`, `bastion_remnant`, `end_city`,
  `fortress`, `jungle_pyramid`, `mansion`, `monument`, `nether_fossil`,
  `pillager_outpost`, `stronghold`, `swamp_hut`, `trail_ruins`,
  `village_{desert,plains,savanna,snowy,taiga}`.
- Jigsaw non porté (9 JSON, `start_pool`) : villages, bastion, ancient_city,
  trail_ruins, pillager_outpost.
- **926 NBT orphelins** sur 1 010 (village 483, bastion 167, trail_ruins 84,
  mansion 73, ancient_city 58, end_city 20, fossil 16, nether_fossils 14,
  outpost 11) — les 84 utilisés couvrent igloo/épave/ruines/portail.
- Écarts de fidélité sur les portées : sable suspect pyramide (afterPlace),
  `BlackstoneReplaceProcessor` portail, RNG CappedProcessor (fork Xoroshiro),
  `step_index` après filtre biome, rings sans biome préféré,
  `nextLong` de `setLootTable` non consommé, mesa mineshaft −1.

### Items / inventaires (rapport du 14/10)

- **P0 — Recettes UI** : `Container::refresh` (`container/mod.rs:336-350`)
  utilise l'ancien registre Prismarine + `to_block_result` → **319/1174
  recettes Vanilla incraftables** (résultat item pur) ; le registre complet
  `match_any_crafting` (`minecraft_data/recipes.rs:758`) n'est appelé nulle
  part hors tests ; ordre HashMap non déterministe.
- **P0 — `/give`** : les items purs sont stockés en **blocs visuels**
  (coal→coal_block, apple→redstone_block… ; `commands.rs:366-370`,
  `gameplay.rs:57-103`, `inventory.rs:208-233`).
- **P1** : 77 œufs d'apparition sans système (`SpawnEggItem` non porté) ;
  potions sans brassage/effets ; 13 items posables traités purs (graines,
  carotte, pomme de terre, poudre de redstone, ficelle…) ; onglets créatifs :
  **477/1254 items mal classés** vs `CreativeModeTabs.java`, OP_BLOCKS absent,
  SpawnEggs vide ; nourriture sans faim/consommation.
- **P2** : pas d'auto-équipement armure/offhand au shift-clic, pas de
  durabilité/NBT/enchantements ; 14 recettes spéciales non simulées ;
  `self_check` recettes ≈ 10 cas manuels seulement.
- Icônes : **1 seul item sans icône (`air`)** ; max_stack conforme partout.

## Passe d'intégration modèles (données collectées)

À corriger en une passe par le propriétaire de `render/entity/mod.rs` +
`models/mod.rs` quand les 8 agents modèles auront rendu :
- table `nombre_de_sommets_par_modele` (comptes réels par famille) ;
- `tex_size(kind)` : parrot/cod/salmon/pufferfish/tropical → [32,32],
  tadpole [16,16], frog [48,48], fox [48,32] ;
- `Cube.tex_offs: [u32;2]` → `[i32;2]` (4 texOffs négatifs documentés) ;
- test `familles_completes` (Bee : cubes attendus par l'agent insectes).

Comptes de cubes collectés :
| Famille | Cubes |
|---|---|
| chicken | 8 |
| parrot | 11 |
| tadpole | 2 |
| frog | 16 |
| axolotl | 11 |
| cod | 7 |
| salmon | 8 |
| pufferfish_big | 13 |
| tropical_fish_a | 5 |
| slime | 5 |
| magma cube (lava_slime) | 9 |
| guardian/elder | 22 |
| ravager | 12 |
| shulker | 3 |
| enderman | 7 |
| wolf | 11 |
| fox | 10 |
| cat/ocelot | 11 |
| panda | 9 |
| polar_bear | 10 |
| goat | 12 |

## Vague 4 — survie, monde vivant, son (en cours)

- [x] **Faim & nourriture** : `FoodData` exact (régén rapide/lente, famine,
  exhaustion par action), 40 aliments Vanilla, manger 32 ticks, HUD faim réel
  + secousse, gamerule `naturalRegeneration` (22 tests).
- [x] **Barrières/murets/vitres connectés** : état virtuel calculé depuis les
  voisins (`FenceBlock`/`WallBlock`/`PaneBlock`/`IronBarsBlock` exacts) —
  rendu **et** collisions (13 tests).
- [x] **Textures animées** : 51 spritesheets (eau, lave, feu, portail,
  prismarine…) avec `.mcmeta`, avancement par tick, upload des seules
  régions changées (8 tests).
- [x] **Monde vivant** : feu (propagation/pluie/lave/âge), feuilles (distance
  BFS 7, décomposition), glace/neige (fonte), farmland (hydratation),
  herbe (propagation), pousses (croissance → features d'arbres) — 44 tests.
- [ ] **Projectiles** (arc joueur, flèches de squelette, œufs/boules de neige)
- [ ] **Block entities lot 1** (panneau, tonneau, spawner, feu de camp)
- [ ] **Jigsaw + villages** (moteur + 5 villages, puis bastion/ancient city…)
- [x] **Sons réels** : client.jar 1.20.1 vérifié SHA-1 + `scripts/fetch_sounds.py`
  (index d'assets Mojang) → `assets/minecraft/sounds/*.ogg`

## Vague 6 — priorités (dont chargeur de chunks asynchrone)

1. **Chargeur de chunks asynchrone** (rapport utilisateur : « calvaire en
   32 chunks »). Cause : `update_around_player` génère les chunks manquants
   **sur le thread principal sous verrou** (`world/world.rs`, appelé chaque
   frame par `app/frame.rs`) — seul le maillage est asynchrone
   (`AsyncMesher`). À faire : coordinateur de génération (rayon) + file de
   priorité par distance + drain non bloquant par frame + insertion
   (chunk prêt → maillage demandé), sur le modèle exact d'`AsyncMesher` ;
   écran « Generating world… » pendant les grandes vagues ; budget par frame.
2. Écrans de chargement des dimensions (voyage de portail synchrone 2-4 s).
3. Finitions vague 5 restantes (selon rapports agents).

## Programme « 128 chunks » (demande utilisateur)

Objectif : tenir **128 chunks tranquillement** (fog + LOD + streaming),
là où Vanilla plafonne à 32 en full-détail.

1. **Chargeur asynchrone** (fondation) : génération/décoration hors verrou
   (rayon), file de priorité par distance, budget par frame (~4 ms), écran
   « Generating world… » pour les vagues initiales, insertion rapide + demande
   de maillage.
2. **LOD** (mesher + draw) :
   - L0 (0-16) : greedy complet ;
   - L1 (16-32) : fusion 2×2×2, ½ résolution ;
   - L2 (32-64) : fusion 4×4×4 ;
   - L3 (64-128) : 8×8×8 (heightmap + teinte biome).
   Re-mesh asynchrone au changement de niveau, brouillard progressif.
3. **Mémoire** : sections 16³ sparses (saut air/plein) + représentation
   grossière des chunks lointains — cible < 2 Go à 128 chunks.
4. **GPU** : uploads bornés par frame, éviction des meshes lointains, pool de
   buffers.

Ordre : (1) → (2)+(3) en parallèle → intégration + mesures FPS/RAM.

## État d'avancement

- [x] Audit intégral (21 périmètres) — `docs/AUDIT_COMPLET_2026-10-13.md`
- [x] P0 données + combat + horloge — commit `37c432a`
- [x] Police CP437 + flake + outline — commit `2eb693d`
- [x] P0 recettes (matcher Vanilla, items purs craftables) — commit `51eac03`
- [x] Vague 1 : **registre complet 79 mobs** — commit `c941057` ; vérifs
      items/blocs/structures reçues (listes ci-dessus)
- [x] P0 drops (vraies loot tables) — commit `4b37f69`
- [x] P0 `/give` items purs
- [x] Vague 2 : architecture modèles (60 familles) · **modèles exacts ×8
      groupes** · IA (16 goals, table 79 mobs) · spawn · reproduction ·
      joueur (Steve + marche) · 128 blocs visibles · onglets créatifs/œufs
- [x] Passe d'intégration : table des sommets, `tex_size`, tests récursifs,
      `assign_parents` — **1220 verts, 0 échec**
- [ ] Vague 3 (corrections vérifs) : projectiles, block entities (160),
      jigsaw/structures manquantes, couches de modèles, faim/armure/air,
      connexions fences, blocs restants
