# Compatibilité des mondes Java — 20 octobre 2026

Objectif acté : à terme, le client Rust doit **importer et exporter des mondes
Minecraft Java 1.20.1 sans perte**, y compris lorsqu'ils viennent d'un autre
joueur. Un monde ouvert puis sauvegardé par le client doit s'ouvrir dans
Minecraft Java, et inversement.

## Décisions

1. **Version** : Java 1.20.1 uniquement pour la v1 (`DataVersion` 3465).
   Les autres versions sont refusées proprement (pas de migration implicite).
2. **Format canonique** : Anvil (`.mca`), pas le format maison `level.json` /
   `states.json`. Le format maison reste lisible pour les anciens mondes.
3. **Principe** : *patcher, jamais reconstruire*. On garde le NBT original et
   on ne réécrit que les champs modifiés ; le contenu inconnu est préservé.
4. **Sécurité** : lecture seule d'abord, puis écriture sur copie, backups et
   écritures atomiques. Jamais d'écriture dans le monde source.
5. **Multijoueur Java** : hors périmètre de la v1 (projet séparé, protocole).

## Corpus de validation

Monde `test_worlds/Minecraft_Rust` (gitignoré, lecture seule) : monde vanilla
1.20.1 créé et exploré manuellement, 18 Mo.

| Élément | Valeur |
|---|---|
| `DataVersion` / version | 3465 / 1.20.1 |
| Seed | `2283676330622849061` |
| Mode | Créatif, cheats activés |
| Chunks | 2 806, dont 958 `full`, 1 440 `structure_starts`, 144 `biomes`, 136 `carvers`, 128 `initialize_light` |
| Sections | 67 344, palette max 54 états |
| Block entities | 215 (112 `brushable_block`, 58 spawners, 45 coffres) |
| Entités | 215 / 25 types (32 chest minecarts, 24 squelettes, 22 zombies, 20 creepers, elder guardians…) |
| Ticks planifiés | 15 194 blocs + 4 337 fluides |
| POI | 8 (6 portail, 1 cartographer, 1 shepherd) |
| Fichiers annexes | stats, advancements, `raids.dat`, `random_sequences.dat`, playerdata |

Le joueur a construit un portail du Nether à `(-133, 67, -31/-30)` : cadre de
14 obsidiennes, intérieur 2×3 allumé (axe `z`), avec un lampadaire 2×2
`oak_log` + `glowstone` juste à côté. Le Nether n'a pas été généré.

## Livrable : crate `mc-anvil`

`tools/mc-anvil` (membre du workspace, sans dépendance au moteur) :

- NBT lecture/écriture complète, ordre et types préservés, gzip/zlib ;
- régions Anvil lecture/écriture, offsets, timestamps, `.mcc` en lecture ;
- chunks : sections, palettes `Name` + `Properties`, indices bit-packés,
  block entities, ticks, lumière, `Status` ;
- `info`, `verify`, `roundtrip`, `patch`, `block`, `chunk`.

### Validation effectuée

- `verify` : 2 806 chunks, **0 erreur**.
- `roundtrip` : **2 922 chunks NBT identiques** + 7 fichiers NBT identiques,
  en ~1,5 s.
- `patch` : `(-132, 67, -34)` `glowstone` → `glass`, heightmaps invalidés,
  `isLightOn = 0`.
- **Serveur Vanilla 1.20.1** (jar officiel, Java 17) :
  - monde ré-encodé ouvert sans erreur (`Done (3.3s)`) ;
  - `execute if block -132 67 -34 minecraft:glass` → `GLASS_OK` ;
  - monde non patché : `glowstone` toujours présent.

Voir `tools/mc-anvil/README.md` pour les commandes.

## M1 — import lecture seule (fait)

### Ouvrir un monde Java

```bash
# Import direct, hors de `./saves` (lecture seule)
MC_OPEN_WORLD=/chemin/du/monde cargo run --release
```

Ou placer (ou symlinker) le monde sous `saves/` : il apparaît dans la liste
avec le suffixe `[Java]` (`saves::list_in` détecte `level.dat` et renvoie
`WorldFormat::Java`). `MC_OPEN_WORLD` passe par `saves::java_save_at`, qui
accepte n'importe quel chemin.

### Ce qui est importé

- **Chunks `full`** (`Status = minecraft:full` uniquement) : blocs et états,
  palette `Name` + `Properties` convertie en états internes par
  `world::java_state::state_from_anvil` (bloc inconnu → air, propriété inconnue
  filtrée, repli sur l'état par défaut).
- **Lumière Anvil** : `SkyLight` / `BlockLight` par section (nibbles), stockées
  dans le chunk et marquées initialisées — le moteur ne les recalcule pas.
- **Version** : `DataVersion` doit être **3465** (1.20.1) ; toute autre version
  est refusée explicitement par `JavaWorld::open` (pas d'import lossy, pas de
  mise à niveau irréversible). Test `data_version_non_supportee_est_refusee`.
- **Métadonnées `level.dat`** : position du joueur (Y interne = Y monde + 64),
  dimension, spawn, mode de jeu, difficulté, `allowCommands`, gamerules, graine,
  `DataVersion` et type de monde (superflat détecté).
- **Chunks absents ou partiels** : générés par le worldgen du moteur avec la
  même graine (64 bits, plus de troncature `u32`). La décoration est
  **désactivée** dans les mondes Java : aucune feature n'est exécutée (elle
  écrirait dans la région 3×3 et modifierait les chunks importés), donc les
  chunks de bordure restent nus.
  - **Terrain de base validé** : sur le chunk naturel (0,0), `stone`,
    `deepslate`, `bedrock` et l'eau d'aquifère de niveau 0 sont **identiques à
    Java (0 écart)** avec la graine 64 bits. Les aquifères et `OreVeinifier`
    sont bien appelés et utilisent la graine complète.
  - **Écart connu (M4)** : une comparaison brute donne **17,9 %** de blocs
    différents, mais **95,9 %** viennent des **features non exécutées** par
    `get_or_create_chunk` (minerais, diorite/andésite/granite, tuf, glace…) et
    **4,1 %** de fluides **tickés** après génération (eau qui coule, obsidienne
    sur lave). Ce n'est ni un bug de graine ni un aquifère manquant.
    Les chunks **importés** sont exacts.

### Ce qui n'est pas importé

- XP, effets de potion, ender chest (le NBT brut est conservé, mais le moteur
  n'a pas encore de modèle runtime).
- Stats, advancements, `data/*.dat`.
- Biomes dans le chunk (le mesher utilise le worldgen), heightmaps runtime,
  ticks planifiés **simulés**, POI.
- Datapacks / resource packs : les ids de `DataPacks` sont lus dans `level.dat`,
  mais aucun pack n'est appliqué.
- Block entities non modélisées : `brushable_block` (112 dans le corpus),
  signes/bannières/crânes (NBT brut conservé dans `JavaChunkData`).

### Lecture seule

- `save_world` (session) refuse un monde Java : `[JAVA] monde Java : lecture
  seule, sauvegarde ignorée`. Aucun `states.json`, `block_entities.json` ni
  `level.json` n'est écrit ; les modifications en jeu sont perdues à la
  fermeture.
- `saves::rename` renvoie `None`, `saves::delete` ne fait rien et
  `saves::write_in` retourne `Ok` sans écrire (jamais de `level.json` dans un
  monde Java).
- Portail : le Nether est généré **nativement** par le moteur (pas d'import de
  `DIM-1`). Pour un monde Java listé sous `saves/`, le voyage aboutit mais rien
  n'est sauvegardé ; un monde ouvert via `MC_OPEN_WORLD` hors de `saves/` n'est
  pas retrouvé par `saves::list()` et ne voyage pas.

### Validation

- Smoke test : `MC_OPEN_WORLD=test_worlds/Minecraft_Rust cargo run --release` a
  chargé **958 chunks Java + 723 chunks de bordure générés**, joueur à
  `(-124.4, 130.0, -32.5)` en coordonnées moteur, **103 block entities**
  importées (58 spawners, 45 coffres), **167 mobs + 14 items** instanciés,
  **aucun panic** (chargement ~6,4 s en debug).
- Tests unitaires : `world::java::*` (`open_corpus_level`,
  `import_portal_chunk` — portail + glowstone et lumière, `world_loads_java_chunks`,
  `partial_chunks_are_not_imported`), `saves::list_detects_java_world`,
  `app::session::load_java_overworld_blocking` (spawn, chunk du portail,
  meshes initiaux).
- Parité terrain : `terrain_core_64bit_seed_matches_java_chunk_0_0` (actif)
  vérifie **0 écart** sur `stone`/`deepslate`/`bedrock`/eau niveau 0 du chunk
  (0,0). `features_diagnostic_sur_chunk_0_0` (`#[ignore]`) mesure l'écart de
  décoration/fluides tickés et servira de garde-fou à la parité M4.
- `World::get_or_create_chunk` et `generate_missing_chunks` chargent Anvil en
  parallèle (cache de régions partagé) et ne génèrent que les clés restantes.
- Multi-dimensions : `test_worlds/Minecraft_Rust_Multidim` (Nether/End générés
  par le serveur Vanilla) ; tests `importe_nether_et_end`,
  `load_java_nether_et_end_blocking`, `apply_edits_in_nether_region`
  (écriture `DIM-1/region` + `Player.Dimension`).

### M2 — préservation opaque (fait, phase 1)

Avant de décoder quoi que ce soit, le chunk importé conserve les données Anvil
non simulées dans `JavaChunkData` (`src/world/java_chunk.rs`) :

- `block_entities` brutes (spawners, coffres à `LootTable`, `brushable_block`…) ;
- `block_ticks` / `fluid_ticks` bruts (15 194 + 4 337 dans le corpus) ;
- `heightmaps`, `structures`, `PostProcessing`, `blending_data`,
  `below_zero_retrogen`, `InhabitedTime`, `LastUpdate`, `isLightOn` ;
- palettes de biomes par section, entrées de palette non reconnues ;
- entités des régions `entities/` (215 entités / 25 types), lues par
  `JavaWorld::all_entities` / `spawnable_entities`.

Les mobs connus et les items au sol sont instanciés au chargement
(`spawn_java_entities`) dans un rayon de 20 chunks ; les wagons, blocs tombants
et entités inconnues restent opaques. Smoke test : **167 mobs + 14 items**
instanciés, 181 entités retenues sur 215.

Tests : `java_chunk_preserves_block_entities_and_heightmaps`,
`java_chunk_preserves_scheduled_ticks`, `java_entities_are_preserved_raw`,
`java_spawnable_entities_whitelist`, `spawn_java_item_avec_namespace`.

### M2 — block entities et joueur (fait, phases 2/3)

- **Block entities** : `world::java_block_entities` décode les types connus
  (coffre, tonneau, générateur, hopper, fourneau/fumoir, distributeur/goutteur)
  puis `App::import_java_block_entities` les installe dans le registre runtime
  (position convertie `y_monde + 64`). Le corpus importe **103 BE** : 58
  spawners (entité `cave_spider`, délais et caps Vanilla) et 45 coffres avec
  leur `LootTable` (butin tiré à la première ouverture, RNG moteur). Les 112
  `brushable_block` restent opaques.
- **Joueur** : `world::java_player` préfère `playerdata/<uuid>.dat` à
  `level.dat Data.Player`. `App::apply_java_player` applique vie, faim,
  saturation, exhaustion, inventaire (id/count/damage) et orientation ; la
  position vient de `playerdata` si elle est dans la dimension chargée. XP, effets et
  ender chest restent dans le NBT brut (non simulés).
- Tests : `app::java_import::*` (103 BE, spawner cave_spider, coffre à loot
  table, joueur 17 PV / faim 12 / inventaire), `java_player_and_block_entities_exposed`.
- Limites : registre de BE global (Overworld), double coffre importé comme deux
  coffres simples, butin RNG moteur (pas la graine Java), BE non modélisées
  ignorées.

### M3 — sauvegarde/export (fait, v2)

Deux chemins selon l'emplacement du monde :

- **Monde sous `./saves/`** : sauvegarde **en place** au `save_world` (sortie,
  portal). Un **backup zip obligatoire** est créé dans `backups/` avant toute
  écriture ; si le backup échoue, rien n'est écrit. `apply_edits_in_place`
  réécrit chaque région touchée atomiquement (temp + rename), puis
  `level.dat`/`playerdata` atomiquement.
- **Monde hors `./saves/`** (corpus, import direct, dossier en lecture seule) :
  **export** vers `backups/<monde>_rustexport/` (temp + rename), la source
  n'est jamais modifiée.

Dans les deux cas, `mc-anvil` repart du NBT original de chaque chunk, applique
les **éditions de blocs du joueur** (`App.modified_blocks`, y moteur → y monde),
puis invalide lumière/heightmaps des chunks touchés (Java les recalcule). Le
reste du NBT est conservé. Le joueur est réécrit dans `level.dat Data.Player`
**et** `playerdata/<uuid>.dat` : `Pos`, `Rotation`, `Health`, `foodLevel`,
`foodSaturationLevel`, `foodExhaustionLevel`, et l'**inventaire** (id/count/
damage). Une pile inchangée garde son NBT brut (enchantements, nom, lore) ;
une pile déplacée ou remplacée est réécrite sans NBT. XP/effets/ender chest
d'origine sont conservés.
- **Block entities** : coffres, tonneaux, spawners, hoppers, fourneaux et
  distributeurs sont resérialisés dans `block_entities` du chunk. Le compound
  original est **fusionné** (champs inconnus, `CustomName`, `LootTableSeed`
  conservés) ; un coffre à butin **non ouvert** est laissé tel quel ; les items
  inchangés gardent leur NBT (enchantements). Panneaux, feux de camp et doubles
  coffres ne sont pas réécrits.
- **Mobs importés** : mis à jour par UUID (`Pos`, `Health`, `Motion`,
  `Rotation`, `OnGround`) dans `entities/` ; un mob mort/déséspawné est retiré,
  un changement de chunk retire l'ancienne entrée et écrit la nouvelle. Les
  items/véhicules et les mobs natifs ne sont pas réécrits ; équipement, drops
  et nouveaux mobs ne sont pas exportés (M3 v3).

Validation : export du corpus avec deux éditions (glass + air), source intacte ;
sauvegarde en place sur une copie inscriptible avec backup ; le monde produit
s'ouvre dans le serveur Vanilla (même writer NBT que `patch`/`roundtrip`).

Tests : `export_with_edits_patches_copy_only`, `export_patches_player_state`,
`export_java_world_applique_les_edits`,
`apply_edits_in_place_writes_copy_only`,
`save_java_in_place_backup_et_patch`,
`patch_block_entity_in_place` (BE connue), `import_block_entities_du_corpus`
(préservation du coffre non ouvert + réécriture d'un coffre ouvert).

**M3 v2 — toutes dimensions** : les régions `DIM-1/region` (Nether) et
`DIM1/region` (End) sont lues/écrites comme l'Overworld ; `PlayerEdit.Dimension`
suit la dimension courante. Le registre de block entities est vidé avant
d'importer une dimension (il est indexé par position seule). Corpus de test :
`test_worlds/Minecraft_Rust_Multidim` (Nether/End générés par le serveur
Vanilla) ; tests `importe_nether_et_end`, `load_java_nether_et_end_blocking`.

**Verrou et commandes**
- `session.lock` est pris en **exclusif** avant une sauvegarde en place ; si un
  autre client/serveur tient le monde, la sauvegarde est refusée.
- `/savejava` : sauvegarde en place si le monde est sous `./saves`, sinon
  export dans `backups/`. `/exportjava` : export explicite d'une copie.
- Tests : `session_lock_refuse_un_monde_deja_verrouille`,
  `patch_entities_by_uuid`, `java_entity_edits_maj_et_retrait`.

**Limites M3 v2** : seules les éditions de joueur, l'état joueur, l'inventaire,
les block entities **connues** et les mobs **importés** sont écrits (pas les
fluides/redstone/IA, ni panneaux/feux de camp/doubles coffres, ni équipement/
drops/nouveaux mobs) ; une BE supprimée laisse son entrée NBT ; le NBT d'une
pile déplacée est perdu ; XP/effets conservés.

### Suite (M2/M3)

- **M2 (reste)** : biomes/heightmaps dans le chunk, ticks planifiés simulés,
  XP/effets/ender chest, stats/advancements, POI ; stockage interne en sections
  16³ alignées Anvil.
- **M3 (v2)** : écriture en place contrôlée (backup + `session.lock`),
  inventaire/block entities/mobs, tous les dimensions, UI d'import/export.
- **M4** : parité worldgen des chunks générés — exécuter la décoration
  (`FEATURES`) sur les chunks normaux, corriger le RNG de décoration
  (`Rng::legacy_seed` → `Rng::worldgen_seed`), l'ordre `FeatureSorter`
  `(step, feature_index)` et l'approximation `region_biomes`. Le terrain de
  base est déjà exact (0 écart sur le chunk (0,0)).
  - Une première tentative (RNG + ordre) a été **revertée** : elle faisait
    apparaître 4 minerais « immergés » sur 6 280 dans l'invariant
    `world_decoration_integration`. Le correctif RNG est probablement juste
    (Java utilise `WorldgenRandom`/`BitRandomSource`) mais il faut d'abord
    traiter le placement dans les aquifères et ajuster/valider l'invariant
    contre une référence Java. Ne pas mélanger ce chantier avec M3.

## Écarts du moteur (état au 20/10)

État après M1 ; les points résolus sont marqués.

1. ~~`saves::list()` ne détecte que `level.json`~~ : `level.dat` est détecté et
   listé en `WorldFormat::Java` (`[Java]`).
2. ~~Pas de lecteur Anvil~~ : `world::java` lit les régions via `mc-anvil`,
   en lecture seule ; le writer NBT du crate n'est pas encore utilisé par le
   moteur.
3. `Chunk` : pas de biomes, heightmaps, `Status`, ticks planifiés, POI.
4. ~~Lumière recalculée~~ : `SkyLight`/`BlockLight` sont importées et marquées
   initialisées.
5. ~~Entités non importées~~ : 215 entités brutes conservées ; 167 mobs + 14
   items instanciés dans un rayon de 20 chunks (M2).
6. ~~Block entities non importées~~ : 103 BE connues importées (58 spawners,
   45 coffres) ; 112 `brushable_block` restent opaques (M2).
7. ~~Playerdata non lue~~ : `playerdata/<uuid>.dat` prioritaire ; vie, faim,
   inventaire (armure 100..103 et off-hand 150 inclus), slot de hotbar,
   orientation, XP et effets appliqués/affichés. Ender chest reste brute.
8. Stats, advancements, `data/` non importés.
9. Chunks partiels : jamais traités comme `full` ni réécrits ; générés par le
   worldgen, sans décoration.

## Feuille de route

| Étape | Contenu |
|---|---|
| **M1** | **Fait** — `ChunkSource` Anvil en lecture seule : chunks `full`, états, lumière, position/mode/difficulté/gamerules/graine. |
| **M2** | **Fait (phases 1–3)** — préservation opaque, entités (mobs/items), block entities connues, playerdata (vie/faim/inventaire/orientation). Reste : biomes/heightmaps runtime, ticks simulés, XP/effets, stats, POI. |
| **M3** | **Fait (v2)** — sauvegarde en place des mondes de `./saves` avec backup zip + écriture atomique + `session.lock` ; export séparé hors `saves` ; blocs édités, `level.dat`/`playerdata`, block entities connues et mobs importés ; Overworld, Nether et End ; commandes `/savejava`/`/exportjava`. Reste : équipement/drops/nouveaux mobs, panneaux/feux de camp/doubles coffres, UI complète. |
| **M4** | Génération des nouveaux chunks + sérialisation complète ; tests de coutures avec le serveur Vanilla. |
| **M5** | Simulation fidèle des systèmes persistants (ticks, redstone, BE, IA). |
| **M6** | Datapacks / resource packs / politique de versions. |
| **M7** | Multijoueur Java (optionnel, projet séparé). |

## Mise à jour 2026-10-21 — corrections de sûreté (P0) et modules M2/M3

### Sûreté des données

- **Plus de repli worldgen pour un monde Java.** Un échec d'import
  (`JavaWorld::open`, `DataVersion` non supportée, `level.dat` corrompu) ne
  joue plus un monde natif à la place : `LoadedWorld::java_error` renvoie au
  menu avec un message, `world_dir = None`, aucune écriture possible. Test
  `data_version_non_supportee_est_refusee`.
- **Chemin source vs nom de dossier.** `saves::save_source_path` +
  `saves::is_under_saves` : la sauvegarde en place et le backup utilisent le
  vrai `save.path` (canonisé). Un monde externe portant le même nom qu'un monde
  de `./saves` n'est plus jamais écrit/backupé à la place de l'autre.
  `saves::backup` écrit un `.zip.tmp` puis renomme (noms uniques à la seconde).
- **Gate d'écriture.** `saves::java_write_allowed` refuse l'écriture en place
  si `DataVersion != 3465`, `WasModded == 1` ou un datapack non-`vanilla` est
  activé. Test `java_write_allowed_refuse_version_et_modde`.
- **`DataVersion` par chunk.** `mc-anvil` refuse d'écrire un chunk
  (`DataVersion` ≠ 3465) : blocs, block entities et entités (`data_version_ok`).
- **Régions illisibles.** `read_region_or_empty` : une région d'entités
  **absente** vaut vide, mais une région existante corrompue/0 octet fait
  échouer la sauvegarde au lieu d'être réécrite en perdant ses chunks.
- **`playerdata` UUID.** `PlayerEdit.uuid` est renseigné depuis
  `JavaPlayerState` ; sans UUID connu et avec plusieurs fichiers `.dat`, aucun
  fichier n'est modifié (fini le patch du « premier » joueur).

### Entités (M3 v3, partiel)

- **Items persistés.** Tout item reçoit un UUID à la création
  (`ItemEntity::spawn_item`), les items importés conservent leur UUID Java ;
  `java_entity_edits` exporte `Pos/Motion/Age/PickupDelay/OnGround/Rotation/
  Item` (pile d'origine préservée si l'id est identique) et émet un retrait au
  ramassage/expiration. Fini la duplication item (ramassé en jeu mais toujours
  sur disque). Les **drops** de mobs/blocs sont donc sauvegardés.
- **Mobs importés protégés.** `doMobSpawning=false` ne purge plus que les mobs
  natifs (`retain(java_uuid.is_some())`) ; `despawn_far` ne désépawn plus un mob
  importé. `Motion/Rotation` (+90° à l'import, −90° à l'export), `OnGround`,
  `Age` (bébé/cooldown), `InLove`, `Size` sont relus et réécrits.
- **NBT d'origine rafraîchi après sauvegarde** (`java_entity_raw` et
  `java_block_entity_raw`) : un mob qui change de chunk n'est plus dupliqué, un
  coffre ouvert ne ressuscite plus son loot d'origine.
- **Équipement/drops** : à la mort, `ArmorItems`/`HandItems` sont droppés selon
  les chances Java, `ItemStack` d'origine intact ; passagers imbriqués réémis ;
  nouveaux mobs (`/summon`, reproduction, œufs) reçoivent UUID + template et
  sont exportés.
- Reste : laisse, `PersistenceRequired` affiché, `Brain`/attributs simulés,
  dimensions custom.

### Modules M2 ajoutés (purs, testés)

- `world::java_ticks` — 15 194 ticks blocs + 4 337 fluides du corpus.
- `world::java_biomes` — biomes par section + 4 heightmaps.
- `world::java_stats` — stats + advancements (9 advancements, `DataVersion`
  exclu).
- `entity::experience` / `entity::effect` — formules XP Vanilla et effets actifs.
- `world::java_entity` — conversions NBT mob/item (6 tests ; à brancher).
- `world::java_runtime` branche déjà les **ticks planifiés** dans
  `World::ticks` au chargement (dédupliqués, blocs + fluides) et expose le
  biome dominant ; `JavaPlayerState::experience()/active_effects()` alimentent
  les modèles XP/effets.
- Prochaine étape : biomes de teinte dans le mesher, HUD XP/effets, écran
  stats/advancements, ticks des chunks chargés après l'import.

### UI import/export

- `SelectWorld` → bouton **Import World…** (copie dans `saves/`, jamais la
  source, `session.lock` exclu) ; `EditWorld` → **Save in Place** et
  **Export Copy**, sans déplacer les rectangles existants ; toasts/erreurs.
- Import/export synchrones (freeze bref sur très gros monde) ; à passer en
  tâche de fond plus tard.

### M4 — rapprochement des features (partiel)

- `set_decoration_seed` et le RNG de feature utilisent `Rng::worldgen_seed`
  (sémantique `XoroshiroRandomSource`/`WorldgenRandom` de Java) ;
  `FeatureData` est trié par `(step, feature_index)` comme `FeatureSorter`.
- Diagnostic chunk (0,0) décoré vs Java : **7523 → 274** cases divergentes
  sur 98 304, dont **35 seulement hors artefacts de tick** (eau qui coule /
  obsidienne dans le chunk Java). Les blobs `tuff`, `granite`, `diorite` et
  `andesite` sont **exacts cellule par cellule** (causes : flux Java paresseux,
  `setDecorationSeed`, et `next_long` avec moitiés 32 bits signées).
- L'invariant « aucun minerai immergé » a été remplacé par
  `ores_never_replace_fluid` (garantie Java réelle : un minerai ne remplace
  jamais un fluide préexistant) ; l'ancien test était trop strict (un minerai
  solide entouré d'eau est légal).
- Reste : `region_biomes` (scan 3×3×sections), ordre d'index des features
  (ordre d'insertion des biomes Java), carving/aquifères.
- Le test Nether scanne désormais 5×5 chunks : glowstone est rare et le RNG
  corrigé ne le produit plus systématiquement dans 3×3.

## Règles de validation

- Corpus de vrais mondes (survie, redstone, entités, structures, superflat,
  datapacks, chunks partiels).
- Oracle = serveur Vanilla 1.20.1 headless : ouverture sans warning, puis
  commandes `execute if block` pour vérifier le contenu.
- Diff NBT structurel après aller-retour ; aucun fichier inconnu supprimé.
- Fuzzing NBT/régions (fichiers venant d'autres joueurs).
