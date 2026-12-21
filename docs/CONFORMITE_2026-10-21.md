# Matrice de conformité — mondes Java 1.20.1 (21 octobre 2026)

Objectif de référence : un client Rust qui **importe et exporte un monde Java
1.20.1 sans perte**, y compris un monde venant d'un autre joueur, et dont le
résultat s'ouvre dans Minecraft Java. Ce document mesure l'écart réel entre cet
objectif et le code au 21/10 (working tree, modules `java_*` M2 inclus mais non
branchés pour certains).

Les chiffres de tests sont ceux de la campagne courante : **1 509 tests
moteur verts**, **21 tests `mc-anvil`**, **1 test ignoré** (diagnostic
décoration M4) et **1 test filtré** (perf flaky). Aucun chiffre n'est extrapolé.

## 1. Résumé exécutif

Le cœur « format » est solide : les chunks importés sont lus depuis Anvil,
les blocs Vanilla font l'aller-retour, et `mc-anvil` réécrit le NBT original au
lieu de reconstruire le monde. Le corpus passe `verify` (2 806 chunks, 0 erreur)
et `roundtrip` (2 922 chunks + 7 fichiers NBT identiques). La sauvegarde en
place est protégée par backup zip, écriture atomique et `session.lock`.

En revanche, l'objectif « **sans perte** » n'est pas atteint dès qu'on joue :
les slots armure/offhand du joueur sont mal convertis (P0), les chunks générés
par le client ne sont jamais sérialisés (une édition dedans fait échouer tout
l'export), les block entities supprimées laissent leur NBT, les bascules
portes/leviers/redstone ne sont pas persistées, et XP/effets/ender chest ne
sont pas simulés. Le monde reste **ouvrable** dans Java, mais l'état joué par
le client Rust n'est pas intégralement retrouvé.

| Domaine | % estimé | Justification courte |
|---|---:|---|
| Blocs / states | **90 %** | 24 135 états Prismarine, conversion et retour testés ; inconnus/modés → air au runtime (disque préservé si le chunk n'est pas édité). |
| Items / recettes / loot | **75 %** | 1 255 items, 1 174 recettes Vanilla, matcher et tables réelles ; NBT d'item non modélisé, pile déplacée perd ses enchantements. |
| Mobs (registre/IA/modèles) | **65 %** | 79 mobs, 60 familles de modèles, 16 goals ; équipement non rendu, nouveaux mobs et drops non exportés. |
| Block entities | **40 %** | 8 types runtime, 103/215 BE du corpus importées ; 112 `brushable_block` opaques, panneaux/feux de camp non réécrits, type fourneau variable perdu. |
| Playerdata | **55 %** | Vie/faim/saturation/inventaire/orientation appliqués ; armure/offhand cassés, XP/effets/ender chest non appliqués ni exportés. |
| Dimensions | **70 %** | Overworld, Nether `DIM-1`, End `DIM1` lus/écrits ; dimensions custom et génération End native absentes. |
| Structures | **60 %** | 33 JSON / 19 sets, jigsaw + 5 villages, 5 kinds encore `Unsupported` ; structures importées conservées, POI non recalculés. |
| Rendu / UI / audio | **60 %** | Modèles de mobs et 128 blocs rendus, 3 416 `.ogg` ; pas d'UI d'import/export, LOD absent, quelques blocs encore non rendus. |
| Sauvegarde / format | **75 %** | NBT lossless, backup/lock/atomique, DataVersion stricte ; chunks générés, ticks, POI, temps/gamerules non exportés. |
| Performance | **45 %** | Chargement initial en worker et mesher async ; génération en jeu synchrone, portail 2–4 s, pas de LOD. |

**Global : ~65 %.** La note est pondérée par le risque de compatibilité, pas
par le nombre de fonctionnalités : le format et les chunks importés sont
excellents, mais deux chemins de perte P0 (slots joueur, chunks générés) et
plusieurs écarts P1 structurels (block entities, actions non persistées)
empêchent de qualifier l'ensemble de « sans perte ». Une fois ces chemins
fermés, le global passerait realisticment à ~80 %.

## 2. Matrice par domaine

| Domaine | État | Preuves (fichier:ligne / test) | Risque | Prochaine action |
|---|---|---|---|---|
| **Blocs / states — import** | **fait** | `src/world/java.rs:389-501` (palette `Name`+`Properties`, indices bit-packés, `SkyLight`/`BlockLight`) ; `src/world/java_state.rs:33-61` (repli air/propriétés filtrées) ; test `java::tests::import_portal_chunk` (`java.rs:711`). | **P1** : bloc modé/inconnu → air au runtime ; propriété inconnue → état par défaut. Le NBT source reste intact tant que le chunk n'est pas réécrit. | Compter et journaliser `unmapped_palette` par chunk ; test « bloc inconnu conservé à l'export ». |
| **Blocs / states — export** | **fait** | `src/world/java_state.rs:68-82` (`state_to_anvil`) ; test aller-retour `export_state_to_anvil_est_inverse` (`java_state.rs:195`) ; `mc-anvil` repart du NBT original (`tools/mc-anvil/src/world.rs:577-598`). | **P1** : un state interne sans équivalent Anvil est ignoré (`skipped`, `java_import.rs:592-602`) ; édition d'un bloc à propriétés exotiques peut perdre ces propriétés. | Refuser explicitement l'édition non convertible au lieu de la compter « skipped » ; test de non-régression. |
| **Items / recettes** | **fait (registre) / partiel (runtime)** | 1 255 items, 1 174 recettes Vanilla ; `src/minecraft_data/recipes.rs:758` (`match_any_crafting`) ; `src/inventory.rs:119-124` (`max_stack`) ; `src/entity/drops.rs:314` (butin réel) ; ETAT 14/10 §3. | **P1** : `ItemStack` ne porte pas le NBT (enchantements/nom/lore) ; une pile déplacée ou remplacée est réécrite sans NBT (`java_import.rs:605-636`). | Ajouter un NBT opaque par pile (ou préserver le raw au déplacement) ; test « épée enchantée déplacée puis exportée ». |
| **Loot** | **fait** | Tables réelles blocs/entités (`src/minecraft_data/loot.rs:367-405`, `entity/drops.rs`) ; 925 tables de blocs + 79 d'entités (ETAT 14/10 §3). | **P2** : butin de coffre tiré avec le RNG moteur, pas la graine Java ; `LootTableSeed` conservé mais non utilisé pour le tirage. | Documenter comme écart de fidélité ; option « tirage Java » plus tard. |
| **Mobs — registre / IA / modèles** | **fait** | 79 mobs (`src/entity/registry.rs`), 60 familles de modèles, 16 goals (ETAT 14/10 §1) ; import `java.rs:240-249`, spawn `session.rs:190-205` ; 167 mobs + 14 items du corpus. | **P1** : équipement (`HandItems`/`ArmorItems`) conservé dans le raw mais non rendu/simulé ; mobs créés ou élevés en Rust sans UUID Java non exportés. | Lire l'équipement pour le rendu et l'export ; exporter les nouveaux mobs (UUID généré) en M3 v3. |
| **Mobs — drops / mort** | **partiel** | `src/app/java_import.rs:425-527` (maj `Pos`/`Health`/`Motion`, retrait des morts par UUID) ; `src/entity/drops.rs` (tables). | **P1** : les drops d'un mob tué ne sont pas écrits dans `entities/` ; les items au sol importés ne sont ni suivis ni retirés → ramasser un item Java le **duplique** (il reste dans le monde). | Suivre les items Java (UUID) et les retirer à la prise ; exporter les drops ou les laisser au moteur avec un item entity sérialisé. |
| **Block entities** | **partiel** | 8 types runtime (`src/world/block_entity/mod.rs:166-180`) ; décodage `java_block_entities.rs:102-134` ; import `java_import.rs:742-829` (103 BE) ; export fusionné `java_import.rs:164-285` ; test `import_block_entities_du_corpus` (`java_import.rs:922`). | **P1** : `blast_furnace`/`smoker` réécrits en `minecraft:furnace` (`java_import.rs:268-274`) ; BE supprimée = NBT orphelin (`mc-anvil/src/world.rs:1005-1076` ne fait qu'upsert) ; panneaux/feux de camp non réécrits (`return None`) ; double coffre non réapparié. | Stocker l'id Java d'origine dans l'état runtime ; ajouter `BlockEntityRemove` ; sérialiser panneaux/feux de camp ; test « blast furnace + coffre cassé + panneau édité ». |
| **Playerdata** | **partiel** | `src/world/java_player.rs:146-202` (vie, faim, saturation, exhaustion, inventaire, XP/effets lus) ; `java_import.rs:833-868` (application) ; `java_import.rs:609-656` (export). | **P0** : `fill_slots` écrit `item.slot` brut (`java_import.rs:42-51`) alors que Java utilise 100–103 pour l'armure et −106 pour l'offhand → armure perdue, offhand écrase la hotbar 0 ; à l'export, les slots 36–40 sont écrits tels quels. **P1** : XP/effets/ender chest non appliqués ; XP gagné en Rust non exporté (`xp_*: None`, `java_import.rs:650-653`). | Table de correspondance Java↔moteur (`0..35` → `0..35`, `100..103` → `36..39`, `-106` → `40`) + test avec armure/offhand ; brancher XP/effets/ender chest. |
| **Dimensions** | **partiel** | `src/world/java.rs:158-209` (`region`, `DIM-1`, `DIM1`, `entities`) ; `src/app/session.rs:638-729` (import par dimension) ; tests `importe_nether_et_end` (`java.rs:639`), `load_java_nether_et_end_blocking` (`session.rs:1077`). | **P1** : seules les 3 dimensions vanilla sont reconnues ; une dimension de datapack est ignorée et son écriture est refusée (`mc-anvil/src/world.rs:666-700`). **P2** : l'End n'est pas généré nativement, seulement importé. | Refus explicite « dimension custom non supportée » ; détecter `WorldGenSettings.dimensions` ; documenter la portée v1. |
| **Structures** | **partiel** | Import : NBT `structures` conservé brut (`java_chunk.rs:31`) ; génération : jigsaw + villages/bastion/ancient city/trail ruins/outpost (ETAT 15 §5) ; `manager.rs:285` saute les `Unsupported`. | **P2** : 5 kinds encore absents (jungle_pyramid, mansion, monument, stronghold, swamp_hut) ; POI non mis à jour après édition ; structures importées non simulées. | Recenser les NBT orphelins restants ; mettre à jour les POI des portails/workstations édités. |
| **Rendu / UI / audio** | **partiel** | 60 familles de modèles + Steve skiné (ETAT 14/10 §1-2) ; 128 blocs visibles (ETAT 14/10 §3) ; 3 416 `.ogg` (ETAT 15 §6) ; liste Java `[Java]` et édition en lecture seule (`click_worlds.rs:256-322`). | **P2** : pas d'écran d'import/export ni de progression ; LOD absent ; quelques blocs non rendus ; ambiances/eau partiellement câblées. | Ajouter un bouton « Importer un monde Java » + écran de progression ; LOD en chantier séparé. |
| **Sauvegarde / format** | **partiel** | `mc-anvil` : `export_with_edits` (copie + patch, `world.rs:577-598`), `apply_full_state_in_place` (`world.rs:627-648`), `patch_player` (`world.rs:1219-1278`) ; `save_java_in_place` avec backup + lock (`java_import.rs:378-421`) ; roundtrip 2 922 chunks + 7 NBT. | **P0** : un chunk généré par le client n'existe pas dans la région source → `patched_regions` échoue (`world.rs:654-710`) et **tout l'export est refusé** dès qu'on édite un chunk de bordure. **P1** : ticks planifiés, POI, temps, météo, gamerules et spawn non exportés ; `.mcc` en lecture seule. | Pour la v1 : bloquer l'édition hors chunks importés avec message clair + test. Pour M4 : sérialiser les chunks générés. |
| **Performance** | **partiel** | Chargement initial en worker (`session.rs:61-69`) ; `update_around_player` génère en synchrone sous verrou (`world.rs:740-763`) ; portail synchrone 2–4 s (`session.rs:211-219`) ; smoke 1 225 chunks / ~1 800 FPS / 684 Mo (ETAT 14/10 §7). | **P1** : pics de génération en jeu et gel au portail ; **P2** : pas de LOD, cible 128 chunks non tenue en full-détail. | Chargeur asynchrone à file de priorité (plan 128 chunks) ; écran « Generating world… ». |

### Points bloquants à retenir (preuves)

1. **Armure/offhand (P0).** `src/inventory.rs:385-390` documente les slots
   moteur `[0..9] [9..36] [36..40] [40]`, alors que Java sérialise l'armure en
   `100..103` et l'offhand en `-106`. `java_import.rs:42-51` fait
   `item.slot.max(0) as usize` : `-106` devient `0` (écrase la hotbar) et
   `100..103` est hors bornes (armure perdue). L'export (`java_import.rs:609-636`)
   écrit les indices moteur `36..40` sans traduction.
2. **Chunks générés non sérialisés (P0).** L'import ne lit que les chunks
   `full` ; les autres sont générés localement (`world.rs:231-251`). L'export
   ne patche que les chunks présents dans la région source
   (`mc-anvil/src/world.rs:654-710`) : une édition dans un chunk généré fait
   échouer l'export complet, et l'exploration hors corpus n'est pas écrite.
3. **Block entities (P1).** Le type `blast_furnace`/`smoker` est perdu à
   l'export, une BE cassée laisse son NBT, et les panneaux/feux de camp ne sont
   pas réécrits (`java_import.rs:268-285`).
4. **Actions non persistées (P1).** Seuls casser/poser alimentent
   `modified_blocks` (`gameplay.rs:1814, 1967, 1975`). Portes, trappes, leviers,
   boutons, redstone et fluides changent l'état runtime
   (`gameplay.rs:2036-2130`) mais ne sont jamais exportés : au rechargement
   Java, ils reviennent à l'état d'origine.
5. **Items au sol (P1).** Les items Java sont instanciés mais absents de
   `java_entity_raw` (mobs uniquement, `session.rs:190-197`) : les ramasser
   ajoute une pile à l'inventaire **sans retirer l'entité** du monde Java
   (duplication à la réouverture).

## 3. Écarts restants, classés par impact compatibilité

### P0 — perte/altération de données ou export impossible

| # | Écart | Impact | Correctif |
|---|---|---|---|
| P0-1 | Slots armure/offhand Java non traduits | Armure perdue, offhand écrase la hotbar 0 ; export en slots invalides | Table de mapping + test avec `playerdata` contenant armure/offhand |
| P0-2 | Chunks générés non écrits ; édition dedans → `chunk absent de la région` | Tout l'export échoue (aucune écriture partielle), aggravation en bordure de monde | v1 : interdire l'édition hors chunks importés + message ; M4 : écrire les chunks générés |
| P0-3 | `DataVersion` non 1.20.1 | Refus volontaire (bon), mais aucun message UI ni migration | Conserver le refus ; afficher la version attendue dans l'UI |

### P1 — état joueur/monde non retrouvé, doublons, incohérences Java

| # | Écart | Impact | Correctif |
|---|---|---|---|
| P1-1 | BE : type fourneau, suppression, panneaux/feux de camp, doubles coffres | Contenu perdu ou réapparu, type de bloc incohérent | Id Java d'origine, `BlockEntityRemove`, sérialisation sign/campfire, appariement double coffre |
| P1-2 | Portes/leviers/redstone/fluides non persistés | Actions du joueur perdues au reload | Alimenter `modified_blocks` depuis `set_state_world` avec un marquage « édition joueur » (ne pas marquer worldgen/ticks) + test de reload |
| P1-3 | XP/effets/ender chest non appliqués ; XP gagné non exporté | Progression du joueur perdue | Étendre `PlayerEdit`/`apply_java_player` (XP, `ActiveEffects`, `EnderItems`) |
| P1-4 | Items au sol non suivis (duplication) ; drops de mobs non exportés | Duplication d'items, butin perdu | Suivi par UUID des item entities ; export des items/drops |
| P1-5 | Blocs inconnus/modés → air au runtime | Trous visuels/collisions dans les mondes d'autres joueurs (disque préservé) | Compter/afficher `unmapped_palette` ; mode « bloc de remplacement » explicite |
| P1-6 | POI non recalculés après édition | Villagers/portails/workstations incohérents dans Java | Patcher `poi/` pour les portails/workstations, ou invalider la zone |
| P1-7 | Temps, météo, gamerules, spawn non exportés | Monde rechargé à une autre heure, règles modifiées perdues | Écrire `DayTime`/`Time`/`raining`/`GameRules`/`SpawnX/Y/Z` dans `level.dat` |
| P1-8 | Dimensions custom ignorées | Datapack worlds ouverts partiellement, écriture refusée | Détection + refus clair ; support en M6 |
| P1-9 | Items avec NBT déplacés | Enchantements/nom/lore perdus | NBT opaque par pile ou conservation du raw par identité |

### P2 — fidélité, confort, performance

| # | Écart | Impact |
|---|---|---|
| P2-1 | LOD absent, génération en jeu synchrone, portail 2–4 s | Confort, tenue des 128 chunks |
| P2-2 | Pas d'UI d'import/export (seulement liste `[Java]` + `/savejava`) | Découvrabilité |
| P2-3 | Stats/advancements lus (modules `java_stats.rs`) mais non branchés | Progression Rust non persistée ; l'original reste intact |
| P2-4 | Biomes/heightmaps décodés (`java_biomes.rs`) mais non appliqués au chunk | Teinte biome/heightmaps runtime, spawn/lumière |
| P2-5 | Ticks planifiés décodés (`java_ticks.rs`) mais non replanifiés | Feu/fluides/redstone planifiés non repris |
| P2-6 | 5 structures encore `Unsupported` | Génération incomplète hors chunks importés |
| P2-7 | `.mcc` en lecture seule, pas de migration DataVersion | Mondes > 255 secteurs non réécrits ; versions futures refusées |
| P2-8 | Message « lecture seule » obsolète (`session.rs:134-137`) alors que la sauvegarde existe | UX trompeuse |

## 4. Corpus et harnais de validation

### Corpus actuel

| Corpus | Contenu vérifié | Usage |
|---|---|---|
| `test_worlds/Minecraft_Rust` (18 Mo, 11 `.mca`) | `DataVersion` 3465, seed `2283676330622849061`, 2 806 chunks dont 958 `full`, 215 BE (112 brushable, 58 spawners, 45 coffres), 215 entités / 25 types, 15 194 ticks blocs + 4 337 fluides, 8 POI, stats/advancements, `playerdata` | Référence principale import/export |
| `test_worlds/Minecraft_Rust_Multidim` (24 Mo, 28 `.mca`) | Nether/End générés par le serveur Vanilla, `DIM-1/region` et `DIM1/region` | Import/écriture multi-dimensions |
| Serveur Vanilla 1.20.1 (jar officiel, Java 17) | Ouverture du monde ré-encodé `Done (3.3s)`, `execute if block -132 67 -34 minecraft:glass` → `GLASS_OK` | Oracle de compatibilité |

### Commandes / tests existants

- `cargo run -p mc-anvil -- verify test_worlds/Minecraft_Rust` : 2 806 chunks,
  958 `full`, 67 344 sections, 0 erreur.
- `roundtrip` : 2 922 chunks NBT identiques + 7 fichiers NBT (level.dat,
  playerdata, data), ~1,5 s.
- `patch` : glowstone → glass, heightmaps invalidés, `isLightOn = 0`.
- `tools/mc-anvil/validate_server.sh` : validation par le serveur officiel.
- Tests moteur : `java::*` (import portail, préservation BE/ticks/entités,
  parité terrain chunk (0,0)), `saves::*` (détection `[Java]`, garde-fous),
  `app::session::*` (chargement Overworld/Nether/End), `app::java_import::*`
  (103 BE, joueur, export, backup, lock).
- Campagne : **1 509 passed / 21 mc-anvil / 1 ignored / 1 filtered (perf flaky)**.

### Ce qui manque au harnais

- **Corpus joueur réel** : un monde avec armure + offhand remplis (le corpus a
  un inventaire vide), redstone active, doubles coffres, panneaux, feux de camp.
- **Corpus « autre joueur »** : monde modé/datapack, `DataVersion` différente,
  dimensions custom, chunks `.mcc`, clés NBT inconnues.
- **Corpus structures/POI** : village habité, portails reliés, workstation.
- **Diff automatique de bout en bout** : après une session Rust, comparer
  chaque région à la source (blocs, BE, entités, POI, `level.dat`) et pas
  seulement un bloc témoin. Aujourd'hui `roundtrip` prouve le format, pas les
  éditions de jeu.
- **Validation Vanilla automatisée** : un script qui lance le serveur, exécute
  une liste de `execute if block/entity/data` et vérifie les sorties.
- **Fuzzing** NBT/régions et test de refus propre (fichier tronqué, palette
  invalide, `DataVersion` inconnue).
- **Seuil de perf** : test filtré à stabiliser (le flaky perf est connu).

## 5. Plan proposé (24 h → M2 reste / M3 v3 / M4)

### Bloc A — fermer les P0 (0–8 h)

1. **Mapping des slots joueur** (`0..35`, `100..103`, `-106`) à l'import et à
   l'export. Test de sortie : `playerdata` synthétique avec armure complète +
   offhand ; après export, les quatre pièces et l'offhand sont aux slots Java
   100–103/−106, la hotbar 0 est intacte.
2. **Garde-fou chunks générés** : refuser l'édition hors chunk importé avec un
   message explicite (ou sérialiser, voir M4). Test de sortie : poser un bloc
   dans un chunk de bordure est refusé au moment de l'édition (ou ignoré avec
   avertissement), et l'export des chunks importés reste possible.
3. **DataVersion/UI** : afficher la version refusée et la version attendue.

### Bloc B — M2 reste (8–20 h)

4. **Playerdata complet** : XP (`XpLevel`, `XpP`, `XpTotal`), `ActiveEffects`,
   `EnderItems`. Test : joueur avec 30 niveaux + speed + ender chest, aller-retour
   Java → Rust → Java, valeurs identiques.
5. **Items au sol** : suivre les item entities Java par UUID, les retirer à la
   prise, exporter les items déposés. Test : ramasser un item du corpus puis
   exporter → une seule copie (inventaire), plus d'entité dans `entities/`.
6. **Block entities** : id Java d'origine (blast furnace/smoker), suppression
   (`BlockEntityRemove`), panneaux et feux de camp. Test : casser un coffre,
   éditer un panneau, exporter, vérifier `block_entities` et `Items`.
7. **Ticks/biomes/heightmaps** : brancher `java_ticks::parse_ticks` sur le
   planificateur et `java_biomes` sur le chunk (teinte/spawn). Test : les
   15 194 + 4 337 ticks du corpus sont replanifiés ; heightmaps du chunk (0,0)
   identiques à Java.
8. **Stats/advancements** : brancher `java_stats` en lecture et réécriture.
   Test : `minecraft:jump` et `story/form_obsidian` conservés après export.

### Bloc C — M3 v3 (20–32 h)

9. **Persistance des actions** : centraliser `modified_blocks` dans
   `World::set_state_world` avec un marquage « édition joueur » (portes, leviers,
   redstone, fluides ; exclure worldgen/ticks) ; test de rechargement Java
   (pas seulement Rust).
10. **POI + `level.dat`** : patcher les POI des portails/workstations ; écrire
    temps, météo, gamerules, spawn. Test : portail allumé + `/time set night`
    + gamerule modifiée, relus par le serveur Vanilla.
11. **Équipement/drops/nouveaux mobs** : rendu de l'équipement, export des
    nouveaux mobs (UUID généré) et des drops. Test : poule tuée → plumes dans
    `entities/` ; zombie équipé → équipement visible et réexporté.

### Bloc D — M4 (à partir de 32 h, derrière un flag)

12. **Sérialisation des chunks générés** : écrire les chunks `full` du moteur
    dans les régions (format sections 16³, palettes, biomes, heightmaps,
    lumière). Test de sortie : explorer 3 chunks de bordure, placer un bloc,
    sauvegarder, ouvrir dans Vanilla, `execute if block` sur le bloc posé.
13. **Parité décoration** : RNG `worldgen_seed`, ordre `FeatureSorter`
    `(step, feature_index)`, placement aquifères. Test existant
    `features_diagnostic_sur_chunk_0_0` (aujourd'hui ignoré) doit passer sous un
    seuil documenté, puis devenir bloquant.
14. **Perf/LOD** : chargeur asynchrone à file de priorité, budget par frame,
    puis LOD 2×2×2 / 4×4×4. Test de sortie : 128 chunks sans gel > 50 ms,
    mémoire < 2 Go, FPS stable.

## 6. Limites connues (à assumer dans la v1)

- **Mobs — équipement/drops.** L'équipement des mobs importés reste dans le NBT
  brut et est réécrit tel quel si le mob ne change pas, mais il n'est ni rendu
  ni simulé. Les drops et les mobs créés en Rust ne sont pas exportés.
- **Block entities supprimées.** `patch_block_entities` ne fait qu'upsert : une
  BE cassée laisse son compound dans le chunk ; un bloc de même type posé plus
  tard peut hériter du contenu.
- **Doubles coffres.** Chaque moitié est importée comme un coffre simple ; le
  réappariement Java repose sur l'adjacence, pas sur un état explicite. Les
  butins/`LootTable` des deux moitiés ne sont pas fusionnés.
- **Panneaux / feux de camp.** Le NBT d'origine est conservé, mais les
  modifications faites dans le client Rust ne sont pas réécrites
  (`block_entity_nbt` renvoie `None`).
- **DataVersion.** 1.20.1 (3465) uniquement ; toute autre version est refusée
  à l'ouverture (`java.rs:93-98`), sans migration ni message UI dédié.
- **Dimensions custom.** Seules `region`, `DIM-1/region`, `DIM1/region` sont
  lues/écrites. Une dimension de datapack n'est pas importée et son écriture
  est rejetée.
- **Chunks générés.** Le client génère les chunks absents/partiels, mais ne les
  sérialise pas : exploration et éditions hors chunks importés ne survivent pas
  à la sauvegarde (et une édition y fait échouer l'export).
- **Ticks / POI / temps.** Les ticks et POI sont préservés dans le NBT des
  chunks non touchés, mais ne sont ni simulés ni mis à jour ; temps, météo,
  gamerules et spawn ne sont pas exportés.
- **LOD.** Absent : le rendu reste en full-détail ; la cible « 128 chunks »
  dépend du chargeur asynchrone et du LOD, non livrés.
- **`.mcc`.** Lecture seule ; un chunk externe de plus de 255 secteurs ne peut
  pas être réécrit (erreur explicite).
