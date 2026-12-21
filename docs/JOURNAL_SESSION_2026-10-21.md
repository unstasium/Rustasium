# Journal de session — 2026-10-21 (run autonome)

Objectif : avancer « l'intégralité » vers un client Rust compatible avec les
mondes Java 1.20.1 (import/export sans perte, puis parité de gameplay), en
lançant des sous-agents en parallèle et en corrigeant les risques de perte de
données avant tout.

Aucun commit n'a été fait : le worktree mêle des modifications de l'utilisateur
(redstone, dispenser, TNT, souffle…) et celles de cette session. Le corpus
`test_worlds/` reste en lecture seule.

## 1. Sûreté des données (P0 corrigés)

| Risque (audit) | Correction | Test |
|---|---|---|
| Repli worldgen silencieux sur un monde Java → sauvegarde dans la source | `LoadedWorld::java_error` : retour menu, `world_dir=None`, aucune écriture | `data_version_non_supportee_est_refusee` |
| Confusion `dir` (nom) vs `save.path` (externe) | `saves::save_source_path` + `is_under_saves` (canonisé) partout (in-place, backup, export) | — |
| Pas de gate de version en écriture | `saves::java_write_allowed` (DV 3465, `WasModded=0`, packs vanilla) | `java_write_allowed_refuse_version_et_modde` |
| Chunk non-1.20.1 réécrit | `mc-anvil` refuse tout chunk `DataVersion != 3465` (blocs/BE/entités) | `mc-anvil` 21 tests |
| Région d'entités illisible écrasée | `read_region_or_empty` : absente = vide, illisible = erreur | — |
| Mauvais `playerdata` patché | UUID issu de `JavaPlayerState` ; sans UUID + plusieurs `.dat` → aucun patch | — |

## 2. Entités (M3 v3, partiel)

- **Items** : UUID stable dès la création (`ItemEntity::spawn_item`), items
  importés gardent leur UUID Java ; export `Pos/Motion/Age/PickupDelay/
  OnGround/Rotation/Item` (pile d'origine préservée à id constant) et retrait
  au ramassage/expiration. **Fin de la duplication d'items** ; les drops
  (mobs tués, blocs cassés) sont sauvegardés.
- **Mobs importés** : plus purgés par `doMobSpawning=false`
  (`retain(java_uuid.is_some())`), plus déséspawnés. `Motion`, `Rotation`
  (+90° import / −90° export), `OnGround`, `Age` (bébé/cooldown), `InLove`,
  `Size` aller-retour.
- **NBT d'origine rafraîchi après sauvegarde** (`java_entity_raw`,
  `java_block_entity_raw`) : plus de ghost/duplication après déplacement de
  chunk, un coffre ouvert ne ressuscite plus son loot.
- **Équipement à la mort** : `equipment_drops` suit `Mob.dropCustomDeathLoot`
  (ordre des slots, chances, drop garanti >1, malédiction de disparition) ; les
  `ItemStack` d'origine sont recréés **à l'identique** (`tag`/`Damage`).
- **Passagers imbriqués** : lors du retrait d'un véhicule, chaque passager est
  réémis comme entité de premier niveau (UUID + NBT conservés) avant le
  retrait du véhicule.
- **Nouveaux mobs** (`/summon`, reproduction, œufs) : UUID v4 + template
  `new_mob_nbt` attribués uniquement dans un monde Java, donc exportés ; les
  mondes natifs ne changent pas (désépawn intact).

## 3. Modules M2 ajoutés (purs, testés)

- `world::java_ticks` : 15 194 ticks blocs + 4 337 fluides (corpus).
- `world::java_biomes` : biomes par section + 4 heightmaps.
- `world::java_stats` : stats + 9 advancements ; exposés par
  `JavaWorld::player_stats` / `player_advancements`.
- `entity::experience` / `entity::effect` : formules XP Vanilla + effets actifs ;
  `JavaPlayerState::experience()` / `active_effects()` les alimentent depuis
  `XpLevel/XpP/XpTotal` et `ActiveEffects`.
- `world::java_entity` : conversions NBT mob/item (UUID, yaw ±90, équipement
  préservé, templates nouveaux mobs) ; utilisé par l'export des mobs.
- `world::java_runtime` : `schedule_java_ticks` branche les ticks Anvil dans
  `World::ticks` après chargement (dédupliqués, blocs/fluides), et expose
  `dominant_biome`. Mesures : 7 386 ticks sur le corpus chargé, 1 173 via un
  chargement rayon 8.
- **Teintes de biomes Java** : `ChunkBiomeTints` lit désormais la palette
  `sections[].biomes` du chunk importé (herbe/feuillage/eau), avec repli
  worldgen pour les chunks natifs. Mapping vérifié Overworld (24 sections,
  `-4..19`) et Nether (16 sections, `0..15`) ; `parse_biomes_from_sections`
  utilise le `Y` NBT réel quand il est disponible.
- Intégration restante : HUD XP/effets, écran stats/advancements, ticks des
  chunks chargés après l'import (hook `update_around_player`).

## 4. M4 — features (partiel)

- RNG de décoration et de feature : `Rng::worldgen_seed` (sémantique
  `XoroshiroRandomSource`/`WorldgenRandom`) ; `FeatureData` trié par
  `(step, feature_index)` comme `FeatureSorter` de Java.
- Chunk (0,0) décoré vs Java : **7523 → 6088** cases divergentes / 98 304
  (**−19,1 %**).
- Invariant minerai/fluide corrigé (`ores_never_replace_fluid`) ; l'ancien test
  « aucun minerai immergé » était trop strict (un minerai entouré d'eau est
  légal en Vanilla).
- **`region_biomes` vérifié** : un scan fidèle 3×3 chunks × toutes les sections
  reproduit exactement les palettes Java (il retrouve `lush_caves` que
  l'approximation manquait). Mais pour le chunk (0,0) l'union des features est
  identique et le diagnostic reste à 6088 ; le scan coûte 19× plus cher. Il a
  donc été **reverté**.
- **Audit terrain** : le terrain noyau est **exact** (0 mismatch sur
  stone/deepslate/bedrock/eau niveau 0). Les ~5 470 écarts du diagnostic sans
  décoration sont à **4 353 cellules des features de minerai** (`tuff`,
  `granite`, `diorite`, `andesite`) : le générateur de terrain est correct,
  c'est le placement exact des features qui diverge.
- Le diagnostic décore désormais les **8 voisins** (RD 2, sémantique Vanilla).
- **Cause racine trouvée** : Java construit un `Stream` **paresseux** de
  positions et place la feature dès que chaque position sort ; le moteur
  collectait toutes les positions puis plaçait. Avec `count: 2` (tous les
  `ore_*`), le RNG consommé par la première feature décalait les origines
  suivantes. Corrigé par un `sink` immédiat dans `apply_modifiers`
  (`PlacedFeature.java:38-55`). Corrigé aussi `setDecorationSeed` :
  `(x*i + z*j) ^ seed` (et non `(x*i) ^ (z*j) ^ seed`,
  `WorldgenRandom.java:48`) et l'arrondi **float** de `OreFeature.doPlace`.
- **Deuxième cause racine** : `Rng::Worldgen::next_long` zéro-étendait les
  deux moitiés 32 bits. Java les traite comme des `int` **signés**
  (`BitRandomSource.nextLong`). Pour `(0,0)`, `x=z=0` masquait le bug ; tous
  les **voisins** étaient décalés de `2^32`, d'où l'andalousite en trop et le
  granite/diorite manquants. Corrigé globalement dans `rng.rs` (+ oracle Java
  de 6 valeurs de seed).
- Diagnostic final : **274 / 98 304**, dont **35 hors artefacts de tick**
  (eau/obsidienne). Les quatre familles `tuff`/`granite`/`diorite`/`andesite`
  sont **exactes cellule par cellule** (1 248 / 980 / 1 050 / 826 communs).
  Tests non ignorés : `ore_tuff_matches_java_chunk_0_0`,
  `decoration_seed_matches_java_oracle_neighbours`.
- Reste : 239 cellules d'artefacts de tick (eau qui coule/obsidienne dans le
  chunk Java), `moss_block`/`glow_lichen`/`cave_vines` (végétation non portée),
  quelques échanges secondaires minerai/état. `region_biomes` fidèle retesté :
  aucun gain, 16,7× plus cher → reverté.

## 5. Tests

- Suite principale : **1 618 réussis, 0 échec, 5 ignorés** (perf dépendantes
  de la charge, à lancer avec `--ignored`) ; le diagnostic features est devenu
  un **garde-fou non ignoré** (≤ 300 brut, ≤ 40 normalisé).
- `mc-anvil` : **22 tests lib + 1 test corpus**, 0 échec.
- Nouveaux tests : ticks (parse + runtime), biomes/heightmaps, stats/advancements,
  expérience/effets, `java_entity`, items persistés/retirés, équipement droppé,
  passagers réémis, nouveaux mobs, UI (géométrie pixel + copie/import/export),
  gate d'écriture, version refusée, lock de session.

## 5 quinquies. Bilingue EN/FR, effets actifs, import .zip

- **Langues** : `assets/minecraft/lang/fr_fr.json` (Vanilla 1.20.1, 6 225
  clés) est livré ; `minecraft_data::set_locale` charge la langue choisie avec
  **repli clé par clé sur l'anglais**, `Options.language` est appliqué au
  démarrage et l'écran Language persiste le choix (`options.txt`). Les clés
  propres à l'UI Java (import/export, save in place) sont traduites EN/FR.
  Les messages de chat/système restent en français (à i18n plus tard).
- **Effets actifs** : vitesse/lenteur (multiplicateur), jump boost, apnée,
  résistance au feu (feu/lave/magma), poison/wither (intervalles Vanilla),
  régénération ; les durées se décrémentent à 20 TPS et sont effacées à la
  mort. Effets non couverts : night vision, invisibilité, haste, lévitation…
- **Import `.zip`** : `copy_java_world` détecte une archive, trouve le
  `level.dat` le plus haut, refuse les chemins `..`/absolus, ignore
  `session.lock`, extrait dans `saves/` et valide la copie.
- **Stats** : `StatFormatter` Vanilla (temps, distance, dégâts) appliqué aux
  valeurs Java.
- **Commande `/lang en_us|fr_fr`** : bascule immédiate + persistance ;
  `README.md` bilingue ajouté.

## 5 quater. Block entities, stats/advancements, budget temps

- **Block entities supprimées** : `mc-anvil` expose `BlockEntityRemove` et
  `patch_block_entities_with_removals` (validation avant écriture) ; le moteur
  retire de la source les BE connues cassées (coffres, spawners, hoppers,
  fourneaux, distributeurs/droppers), préserve les doubles coffres et ne touche
  jamais aux BE inconnues (panneaux, feux de camp, brushable). Les nouvelles BE
  moteur sont exportées avec template.
- **Stats/Advancements** : les écrans existants affichent les catégories Java
  (Custom/Used/Mined/…) avec les vraies valeurs (`jump 14`, `obsidian 19`) et
  les advancements (`form_obsidian ✓`), triés, avec scroll ; rendu natif
  inchangé.
- **Budget temps** : `generation_budget_ms = 6 ms` en plus du budget de 16
  chunks ; premier lot mesuré 978 ms → 47 ms (rayon 8, debug sous charge),
  soit ~12–21× moins de blocage ; un chunk est toujours tenté (plancher).
- Perf : suppression du clone O(chunks) et de la double passe de lumière.

## 5 ter. HUD, streaming, joueur

- **HUD** : barre d'XP Vanilla (182×5, niveau, progression) et panneau d'effets
  actifs (`Speed II 2:30`, `∞`), alimentés par le `playerdata` Java ;
  affichage seul (pas de gain/consommation d'XP, durées non décrémentées).
- **Streaming** : `World::chunk_budget = Some(16)` en jeu (défaut `None` pour
  les tests) → génération nearest-first étalée sur les frames ; fast-path si
  le centre ne bouge pas ; distance de rendu **1..128**. Gain mesuré (debug,
  sous charge) : 8,9 s → 385 ms pour le premier lot au rayon 8.
- **Inventaire joueur** : mapping corrigé des slots Java armure `100..103` →
  moteur `36..39` et off-hand `150`/`-106` → `40` (import **et** export) ;
  `SelectedItemSlot` importé/exporté (`PlayerEdit.selected_slot`). Sans ce
  correctif, l'armure et l'off-hand étaient perdus à l'aller-retour.
- Les deux tests de perf worldgen sont `#[ignore]` (mesures dépendantes de la
  charge) ; ils restent exécutables avec `--ignored`.

## 5 bis. UI import/export (livrée)

- Écran `SelectWorld` : bouton **Import World…** (haut-droite), modale de
  chemin (`saves/…` ou absolu/`~`), validation `level.dat`, copie dans
  `saves/` sans jamais écrire la source ; `session.lock` n'est pas recopié ;
  les fichiers copiés redeviennent inscriptibles (le corpus est en lecture
  seule).
- `EditWorld` : **Save in Place** et **Export Copy** sur la ligne libre
  `y0+125`, sans déplacer les rectangles existants (test pixel vert).
- Statut via toast, overlay `java_busy`, clavier capturé par la modale.
- `copy_tree` refuse désormais un lien symbolique et propage les erreurs de
  parcours (pas de perte silencieuse).

## 5 sexies. Décision UI 1:1 Vanilla (2026-10-26)

Contrainte utilisateur : **rien ne doit être ajouté** à l'UI du jeu (boutons,
textes, toasts, commandes). Le client doit ressembler trait pour trait à
Minecraft Java 1.20.1.

Conséquences :
- L'UI d'import/export Java (bouton SelectWorld, modale, Save in Place / Export
  Copy, toasts, suffixe `[Java]`) est **retirée** du jeu.
- Les commandes `/savejava`, `/exportjava`, `/lang` sont **retirées** ; la
  sauvegarde Java reste automatique à la sauvegarde du monde, et la langue
  passe par l'écran **Options → Language**.
- L'import/export Java est déplacé dans le **launcher/CLI** (`mcrs-java`).
- Stats Java : onglets Vanilla General/Items/Mobs, sans en-têtes custom.
- Advancements Java : arbre Vanilla, done-state Java.
- Effets : icônes Vanilla `mob_effect/*.png` + durée, pas de libellés.
- Aucun nouvel asset/texte/écran custom.

## 5 septies. Audits indépendants (2026-10-26)

- **Gameplay vs Java** : ~62–65 % de parité solo. Plus gros écarts :
  chunks générés non sérialisés/décorés, XP mort (aucun gain), enchantement/
  brewing/anvil/stonecutter absents, villages sans villageois/trades, lits sans
  sommeil/spawn, structures manquantes (stronghold, forteresse, monument,
  mansion, end city), drops sans outil correct, waterlogging/fluides, blocs
  qui tombent, particules. Estimation : UI 1:1 6–10 pw, compatibilité monde
  10–16 pw, gameplay 35–55 pw, parité complète 70–100 pw.
- **Conteneurs** : layouts très fidèles (inventaire, crafting, four, coffre,
  hopper, créatif). P1 : slot poubelle créatif actif partout, onglets créatif
  incomplets/décalés, bouton recipe-book mal placé (crafting/four), pas
  d'aperçu joueur, distributeur non ouvrable, pas de surbrillance de slot,
  tooltip pendant le port d'objet.
- **Audio** : blocs/musique OK, mais **mobs, UI, eau, météo, portails,
  portes/coffres, objets silencieux** ; `sounds.json` non lu ; 30 SoundTypes
  manquants ; volumes/pitchs de pas/break non Vanilla.
- **Assets/rendu/structures** : audits en cours (voir agents).

## 6. Prochaines étapes recommandées

1. **M3 v3 (suite)** : équipement/drop chances à la mort, nouveaux mobs
   (`/summon`, reproduction), passagers/laisse, `PersistenceRequired`,
   block entities supprimées / doubles coffres / panneaux.
2. **M2 runtime** : brancher ticks planifiés, biomes de teinte, HUD XP/effets,
   écran stats/advancements.
3. **M4** : `region_biomes` exact, ordre d'index des features, carving.
4. **UI** : écrans Import/Export (plan détaillé dans l'audit UI : bouton
   « Import World… », « Save in Place », « Export Copy », sans changer
   `GameState`).
5. **Perf** : streaming asynchrone budgété + stockage par sections + LOD
   (plan détaillé dans `docs/CONFORMITE_2026-10-21.md` / audit perf).
