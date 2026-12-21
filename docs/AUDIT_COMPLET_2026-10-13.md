# Audit complet — 13 octobre 2026 (post-correctifs)

Re-audit **intégral** du dépôt : 235 fichiers du moteur, 42 fichiers du launcher,
outillage et pipeline de données. Réalisé par **21 sous-agents spécialisés**
(« very thorough »), chacun sur un périmètre clos, avec obligation de preuves
`chemin:ligne`, puis synthèse et recoupements.

## Méthode

| Vague | Périmètre |
|---|---|
| app ×2 | noyau (main, events, frame, settings, gui, keyboard) · gameplay (gameplay, containers, mobs, session, clics) |
| monde ×5 | noyau (world, chunk, tick) · mesher · blocs/états · block entities + fluides |
| worldgen ×4 | moteur de densité (Xoroshiro/routeur/splines/aquifères) · surface/biomes/carvers + tests Java · features · structures |
| rendu ×2 | noyau (passes, pipelines, atlas, draw) · entités + GUI |
| UI ×2 | écrans `ui/**` · menus racine (options, chat, keybinds, mort…) |
| données ×3 | Prismarine/registre/inventaire · sauvegardes/stats/avancements · entités/physique |
| gameplay ×2 | redstone + commandes · conteneurs + audio |
| hors moteur ×2 | launcher complet · outillage/pipeline/docs |

## État vérifié en direct (avant synthèse)

- `cargo test` : **987 verts, 0 échec** (29 s, suite complète).
- `cargo check --all-targets` : 0 erreur / 0 warning ; `cargo build --release` OK.
- Git : 3 commits (`8bb7305` import initial → `31832c0` correctifs → `d97ef59`
  vie du joueur), arbre propre.
- `dist/minecraft_rs-portable-0.1.0-linux-x86_64.zip` (20:18) **antérieur** au
  binaire release (22:42) : paquet à regénérer.

## Synthèse — constats confirmés (recoupés par vérification directe)

**P0 — pertes de données / blocages**
1. **Voyage de portail** : `modified_blocks` est vidé **sans réinjection** des états de la dimension d'arrivée (`app/session.rs:259`) ; `save_world` réécrit le fichier entier → **les constructions de la dimension d'arrivée sont effacées au prochain sauvegarde** (vérifié).
2. **Block entities inter-dimensions** : registre global jamais rechargé par dimension (`load_block_entities_dim` sans appelant) → contenus qui fuient entre dimensions et fichier d'arrivée écrasé (confirmé par 2 périmètres).
3. **Fermeture de fenêtre sans sauvegarde** : `CloseRequested` → `exit()` sans `save_world` (`app/events.rs:285-289`) → modifications depuis la dernière sauvegarde perdues.
4. **Fourneau cassé** : contenu perdu (`app/gameplay.rs:1232-1237`).
5. **Reproductibilité** : bootstrap assets cassé (`scripts/fetch_assets.py`), données 1.20.1 non poussées, `dist/` obsolète.
6. **Rendu** : `POLYGON_MODE_LINE` exigée sans repli (`render/init.rs:50-56`) — démarrage impossible sur certains adapters.

**P1 — boucles de jeu incomplètes (confirmés)**
- **Le joueur ne peut pas attaquer les mobs** : `Mob::hurt` n'est appelé que par les tests (grep direct) — les mobs blessent le joueur mais sont invulnérables en jeu.
- **Cycle jour/nuit et fin de météo figés** : `world_time`/`weather_time` ne sont écrits que par `/time` et `/weather`.
- **Faim factice** (HUD `20.0` en dur, pas de simulation).
- **États non persistés hors casse/pose** : portes, leviers, redstone, fluides ne passent pas par `modified_blocks` → retour au défaut après rechargement.
- **Craft d'items purs impossible** (bâtons), **27 recettes de fonte manquantes**, **hopper/fourneau posés inertes** jusqu'à première ouverture.
- **Textes non-ASCII cassés** (police CP437) ; binds et langue largement inertes.
- **Mesher** : AO absente des modèles, `cullface` jamais lu.
- **Comparateurs inertes sur conteneurs** ; `/setblock`/`/fill` sans notification redstone.
- **Test flake** `raycast` (global `LAST_HIT`) ; cross-validation biomes silencieusement sautée si la référence `/tmp` manque.

Détails complets par périmètre ci-dessous (21 sections).

---

## Worldgen — surface, biomes, carvers

**Périmètre** : `biome.rs` (2749 l.), `chunk_gen.rs`, `surface.rs`, `carver.rs`, providers/prédicats/tags + 7 fichiers de tests — **116 `#[test]`**.

**Points forts** : ports très fidèles (Climate/RTree par code, surface rules avec caches lazy identiques à Java, carvers récursifs), cross-validations bit-à-bit inlinées, décorations testées sur données réelles, replis documentés.

**Constats**
- **P1** — Tests non hermétiques : dépendent du CWD et de `minecraft_data_json` (`router.rs:24`, `tests_chunk.rs:16-18`…) ; la comparaison ligne à ligne des 7 593 biomes est **silencieusement sautée** si la référence `/tmp` manque (`tests_chunk.rs:273-285`) ; le hash FNV inline reste le seul garde-fou.
- **P1** — `RuleBased::get_state` renvoie l'air sans erreur (`state_provider.rs:73-79`, latent) ; `ClampedNormal` non implémenté (moyenne, `value_providers.rs:94-105/204-214`).
- **P2** — `carver.rs:326` utilise `CHUNK_SIZE_X` pour `chunk_z` (même valeur 16 aujourd'hui) ; constante `j1 = 7` non justifiée (`carver.rs:389`) ; `Heightmaps::prime` parcourt 384 niveaux même en Nether/End (`chunk_gen.rs:386`) ; tests dépendants de la charge machine (horloge murale) ; un test écrit dans `saves/` (`tests_end.rs:711-723`) ; tests diagnostiques sans assertion (`tests_chunk.rs:111`, `tests_features.rs:573`).
- Refgen Java (`/tmp/opencode/refgen*`) absents → cross-validation exhaustive non exécutable telle quelle ; valeurs de référence inlinées dans les tests (donc pas d'échec silencieux, sauf le point ci-dessus).

---

## UI — écrans et HUD

**Périmètre** : `src/ui/**` (~28 fichiers) — **52 `#[test]`** (+3 `gui_layout`). Géométrie Vanilla testée au pixel (320×240), popup à géométrie unique dessin/clic (régression OK/Cancel testée).

**Constats**
- **P1** — **Faim HUD figée à 20.0** (`src/app/gui.rs:198,201`) : `PlayerHealth` n'a pas de champ food ; le HUD affiche une barre pleine permanente. (Cohérent avec « faim non implémentée », mais l'UI prétend l'inverse.)
- **P1** — `AlertScreen` mort : `alert_layout`/`draw_alert`/`alert_button_rect`/`alert_ok_label` (`ui/screens/alert.rs:51,74,88,119`) jamais appelés (Confirm utilise `confirm.rs`).
- **P1** — Data Packs inachevé : entrées non cliquables, pas de transfert colonnes, « Open Pack Folder » sans action (`app/click_worlds.rs:229-241`), liste sans scroll (`packs.rs:59-63`).
- **P1** — EditWorld réutilise `App::world_search` pour le champ nom (`ui/screens/edit_world.rs:25-28`, `click_worlds.rs:264-277`).
- **P2** — API mortes (`ui/mod.rs:143,148`, `popup.rs:126-235`, listentry/work/server…), duplications de wrap/centrage/géométrie, statiques non isolées entre tests (`select_world.rs:190`), fidélité : panneau popup non Vanilla, narrateur non cliquable, `Linear` ignore l'alignement secondaire (`gui_layout.rs:293-296`).
- Écrans non testés : `title.rs`, `hud.rs`, `packs.rs`, `game_rules.rs`.

---

## Rendu — noyau (passes, pipelines, atlas, draw)

**Périmètre** : 15 fichiers + 10 shaders — **51 `#[test]`**. Sync GPU incrémental par révision (plan pur testé), u16 sous 65 536 sommets, culling frustum sans allocation, caches ciel/nuages/météo.

**Constats**
- **P0 potentiel** — **`POLYGON_MODE_LINE` exigée sans repli** (`render/init.rs:50-56`, `expect` si absente) alors que l'outline est déjà en `LineList` (`pipelines.rs:376-380`) : échec de démarrage sur un adapter sans cette feature ; backends limités à `PRIMARY` (`init.rs:28`).
- **P1** — Textures **animées figées** sur la 1ʳᵉ frame (`atlas_dynamic.rs:190-195`) : eau/lave/feu/portail statiques.
- **P1** — Reconstructions à ~20 Hz (ciel, colonnes de pluie réallouées, nuages) sans allocation par frame ailleurs ; features non câblées (`MC_SKY_DEMO*`, `weather_columns`, `day_fraction`).
- **P2** — Legacy : `render/atlas.rs` entier mort, `world/chunk.rs:504 get_atlas_uvs` (IDs codés en dur) mort, deux `UvRect` homonymes, `update_chunk_mesh` non appelé ; shaders morts (`shader.wgsl:67-85`) ; crosshair = barre horizontale seule (`pipelines.rs:227-231`) ; bind group d'atlas créé jamais utilisé ; pipeline panorama construit puis jeté ; startup : `sort_by_key` rouvre les PNG O(n log n) (`atlas_dynamic.rs:150-155`) ; docs incohérentes 1024/2048/4096.
- Atlas réel : **4096²** RGBA8 (64 Mio), row-packing de 2 476 PNG, sampler Nearest, pas de mipmaps.

---

## App — noyau (main, events, frame, settings, gui, keyboard)

**Périmètre** : 7 fichiers — **9 `#[test]`** seulement (dont 6 dans keyboard.rs ; **0 pour frame.rs/events.rs**). Le câblage santé récent est jugé cohérent et testé (`mod.rs:254-279`).

**Constats**
- **P1** — **Respawn codé en dur `(8,8)`** sans dimension (`app/mod.rs:213-218`) : au **Nether** → au-dessus du toit de bedrock (y=127) ; dans l'**End** → chute dans le vide ; **superflat** → chute ~65 blocs. Le vrai point de spawn (`find_spawn`) n'est jamais réutilisé.
- **P1** — **Souris** : après `/kill` par le chat, `chat_submit`→`close_chat` **re-capture** la souris (`keyboard.rs:481-508`) alors que `check_player_death` venait de la libérer → clics Respawn/Title Screen inopérants ; idem `Focused(true)` re-capture sans exclusion `dead`/`chat_open`/conteneur (`events.rs:299-305`).
- **P1** — **Monde gelé pendant `dead`** : la boucle de tick est sautée entièrement (`frame.rs:237`), alors que `death.rs:29-30` documente le contraire ; seuls les fourneaux tournent.
- **P2** — `death_ticks` incrémenté par frame puis écrasé par `tick_clock` (code mort) ; crosshair/main/HUD dessinés quand mort ; score/cause de mort codés en dur (`frame.rs:415-424`) ; dégâts multi-mobs **sommés** avant invulnérabilité (`frame.rs:246-248`, 10 ticks vs 20 Vanilla) ; **aucun dégât de chute/noyade/feu/void** ; **`world_time` et `weather_time` jamais avancés naturellement** — confirmé par grep direct : seuls `/time` (`commands.rs:455,465`) et `/weather` (`commands.rs:478`) écrivent ces champs → **cycle jour/nuit et fin de météo figés en jeu normal** ; `finish_world_load` ne remet pas `dead`/`world_time`/météo à zéro (`session.rs:151`) ; champs morts masqués par les `allow` (`needs_rebuild`, `last_rebuild_time`, `targeted_face`, `spawn_pos`).
- Allocations par frame : `filtered_saves()`+`server_entries` reconstruits chaque frame (`settings.rs:63-70`), clones `InputState`/confirm/credits.

---

## Données Prismarine, registre, inventaire

**Périmètre** : 17 fichiers — **73 `#[test]`** (recipes 20, inventory 8, access 7, items 7, loot 7, advancements 7, binds 7…) ; compteurs exacts testés (1 003 blocs, 1 255 items, 1 174 recettes Vanilla + 2 409 Prismarine, 1 271 advancements, 1 091 tables de butin) ; auto-test recettes au démarrage.

**Constats**
- **P1** — **Dépendance CWD** : tous les chemins de données sont relatifs (`load.rs:11`, `items.rs:41`, `recipes.rs:41`, `loot.rs:57`, `advancements.rs:32-34`) → lancé d'un autre répertoire, **repli total silencieux** (seul `MC_STATS` journalise).
- **P1** — **Échecs de chargement partiels silencieux** : `init()` renvoie `true` inconditionnellement (`load.rs:344`), pas de compteur d'échec (`items.rs:147-153`, `recipes.rs:925-931`, `loot.rs:311-316`, `advancements.rs:399-408`).
- **P1** — **Butin : conditions ignorées** dans les fonctions (`loot.rs:684-698, 512-523`) : 145 `set_count` conditionnés dans 82 tables → dalles `type=double` **toujours ×2** (ex. `blocks/stone_brick_slab.json`) ; impact limité car les dalles ne passent pas par `vanilla_table_block` (`app/gameplay.rs:154-177`). `match_tool` toujours faux, `killed_by_player`/`entity_properties` permissifs (`loot.rs:546, 563, 787-789`).
- **P1** — **Ordre d'init du registre de butin** : construit paresseusement sans garde ; s'il est construit avant `minecraft_data::init`, les entrées `tag` restent **vides à vie** (`loot.rs:336-339, 472`).
- **P2** — `registry.rs` (rendu) sans test ; accesseurs à replis silencieux (`access.rs:129-145`) ; `add_items` ignore l'identité item/bloc (`inventory.rs:200-233`) ; doc d'en-tête inventory obsolète ; quantités de butin plafonnées à 64 (`loot.rs:532`) ; README loot_tables 45/959 vs 43/925 réels.

---

## Conteneurs et audio

**Périmètre** : 12 fichiers (container 5, audio 7) — **93 `#[test]`** (container 49, audio 44). Géométries Vanilla exactes, fourneau 200 ticks, livre de recettes complet, spatialisation 16 blocs, musique (silences Vanilla), synthèse de secours.

**Constats**
- **P1** — **Craft d'items purs impossible** : `recipe.rs:52-61` exige un bloc homonyme (`to_block_result`) → **2 planches verticales ne donnent pas de bâtons** (le livre, lui, sait les crafter : `recipes.rs:60-68`).
- **P1** — **Fonte : deux sources de vérité** : table en dur de 43 entrées (`furnace.rs:51-98`) vs 70 recettes `smelting` JSON du livre → **27 recettes absentes** (16 terracotta, briques craquelées, 4 *smooth*, 2 outils) : fantôme affiché mais fonte refusée.
- **P1** — **Contenu du fourneau perdu à la casse** : `gameplay.rs:1233-1237` ne déverse que coffre/hopper (alors que `drop_at` gère `Furnace`, `block_entity/mod.rs:509-535`).
- **P1** — **`return_grid` altère les items purs** : réinjection en `ItemStack::new(id,1)` (bloc) (`container/mod.rs:553-564`), reliquat perdu si inventaire plein — appelé à la fermeture et au shift-craft.
- **P1** — **Audio non câblé** : `update_water`/`set_underwater`, `splash/swim`, ambiances, `play_ui` (**0 appel** hors `audio/`) ; filtre sous l'eau jamais actif en jeu (l'état est calculé `physics/player.rs:247-285`).
- **P1** — **Aucun `.ogg` présent** (`assets/minecraft/sounds` vide) → tout passe par `synth.rs`, **musique silencieuse** (`discover` → 0 piste).
- **P2** — `recipe_book_reset` jamais appelé (livre conservé entre mondes) ; types Blast/Smoker/Stonecutter/Smithing inatteignables ; 6 `SoundType` jamais retournés (repli STONE) ; pas de son de minage (`hit`) ; musique non tickée hors Playing/MainMenu ; auditeur sans pitch.

---

## Mesher

**Périmètre** : 6 fichiers — **41 `#[test]`** (layout 32 o vérifié, bordures, fusion par état, fluides, multipart, océan réel). Clé de fusion (état, teinte, AO), teinte biome exhaustive validée.

**Constats**
- **P1** — **AO absente des modèles** : `is_cutout` vrai pour tout `Kind::Model` → `ao = 1.0` (`models.rs:78,133`) : escaliers/dalles/murets/portes/sans AO ; un seul coin AO appliqué aux 4 sommets.
- **P1** — **`cullface` jamais lu** (`block_model.rs:51`) : toutes les faces émises → géométrie cachée et z-fighting.
- **P1** — **États des voisins perdus en bordure de fluide** : `ctx.state` hors chunk → état par défaut (`greedy.rs:253-263`, `fluid.rs:106-109`) → niveau 1-15 traité comme source.
- **P2** — Branche transparente morte (`is_transparent` = fluide déjà exclu) ; 3 balayages complets par chunk sans pré-filtre palette ; `_slice_coord`/`quad_count` incomplets ; duplication atlas legacy ; caches irréversibles (colormap ratée figée) ; `.first()` sur variantes multi-modèles (34 blockstates) → variété aléatoire perdue.

---

## Rendu entités + GUI

**Périmètre** : 11 fichiers — **31 `#[test]`** (UV Vanilla vérifiés contre `ModelPart.java`, boîtes/pivots conformes, transform `LivingEntityRenderer` exacte) ; **0 test dans `gui/`**.

**Constats**
- **P1** — **Texte non-ASCII cassé** : glyphes ≥ 256 ignorés sans avance ; cellules 128-255 indexées en Unicode alors que `ascii.png` suit CP437 (`é/à/ç` vides, `ô`→« ⌠ ») ; `accented.png`/`nonlatin_european.png` présents **jamais utilisés** (`gui/text.rs:81-91`) → « Français », « Türkçe » cassés.
- **P1** — Aucune **ombre** sous les entités ; aucune **interpolation** de mobs (saccade 20 Hz, `frame.rs:518-524`) ; **modèles stand-in** (araignée→creeper, enderman→squelette, poulet→cochon, lapin→mouton, `entity/registry.rs:126-190`) ; pas de **skin joueur** ni d'animation ; flash de dégâts absent.
- **P1** — **Pas de clipping GUI** : aucun `set_scissor` dans `src` → listes/scroll/tooltips non bornés.
- **P2** — Rotation de corps quadrupède inventée (`animate.rs:22-24` vs Vanilla) ; mouton sans laine ; bébés ×3 non appliqué ; empreinte entité 64 bits (collision→frame figée) ; `draw_rect` assombrit ×0,81 (échantillon gris 206) ; nine-slice général étiré.

---

## Outillage, pipeline, docs

**Vérifié exact** : 987 `#[test]` dans `src/`, 1 174 recettes vanilla, 99 tags, 1 255 items, 1 271 advancements, 1 091 tables, 1 010 NBT, 24 135 états, ZIP 57,9 Mio, « aucun unsafe ». **Launcher : 107/107 tests exécutés et verts** (59+31+9+6+2).

**Constats**
- **P0** — **Bootstrap assets cassé** : `scripts/fetch_assets.py` échoue systématiquement (index jamais téléchargé, `fetch_assets.py:101-104`) ; la sortie ne correspond à aucun chemin lu par `src/` ; pas de vérif SHA-1. Le seul outil documenté ne remplit pas les assets.
- **P0** — **Données 1.20.1 uniquement en commit local non poussé** (`minecraft_data_json` : `master...origin/master [devant 1]`) : un clone ne peut pas reconstruire le jeu ; aucun remote sur le dépôt principal.
- **P0** — **`dist/` embarque un moteur obsolète** (SHA ZIP ≠ binaire release ; ZIP 20:18, binaire 22:42).
- **P1** — `target-cpu=native` : ~100 k instructions AVX2 dans le binaire → SIGILL possible sur CPU antérieur ; symlink ALSA absolu `/lib/x86_64-linux-gnu` ; **flux launcher↔moteur déconnecté** (`~/.minecraft` vs `mcrs-launcher`) : l'extraction d'assets ne se déclenche jamais via le launcher ; **licences** : aucun LICENSE, MCP-Reborn (« cannot publish ») + assets Mojang redistribués.
- **P2** — ZIP non déterministe ; `--with-assets` no-op ; docs : `MINECRAFT_ENGINE.md` « 2409 recettes » vs 729+1 174 réels ; `ROADMAP` cite `models.json` inexistant ; chemins `/home/eliott/mcp_reborn` obsolètes ; `saves/New_World` versionné.

---

## Worldgen — features et décorations

**Périmètre** : 4 fichiers (7 307 l.) — **26 tests externes** (`tests_features` 10, `tests_end` 16). 15/15 placement modifiers couverts, arbres complets, End 4/4 features, piliers cross-validés Java.

**Constats**
- **P1** — **`lake` gèle hors de l'eau** (glace flottante possible) : Java exige un fluide (`types.rs:614` vs `Biome.shouldFreeze`).
- **P1** — **`multiface_growth`** : flags `can_place_on_*` jamais lus → faces interdites tentées + RNG différent (`types.rs:1390, 1464-1477`).
- **P1** — **`FeatureSorter` inversé** : tri `(feature_index, step)` au lieu de `(step, featureIndex)` Java → ordre topologique et graines par feature ≠ Vanilla (`mod.rs:1209-1213`).
- **P1** — **Aucune géode** (`amethyst_geode` référencée par tous les biomes, `Unsupported`) ; **iceberg no-op** (`mod.rs:2032`) ; **un seul JSON fautif = tout le worldgen en repli** (`mod.rs:596-660`).
- **P2** — RNG non bit-exact (documenté) ; `monster_room` 1 coffre vs 2 ; `bamboo` conditionné ; décorateurs triés vs HashSet ; `Unsupported` sans diagnostic.

---

## Redstone et commandes

**Périmètre** : 19 fichiers — **87 `#[test]`** (redstone 21, commandes 66). Chaîne `/kill` → santé → mort vérifiée cohérente ; `/setblock`/`/fill` insèrent bien des états.

**Constats**
- **P1** — `/setblock` et `/fill` **ne notifient pas la redstone** (`commands.rs:537, 600`) : poudre/torches/pistons incohérents après commande.
- **P1** — **`ContainerSignal` jamais fourni** par l'adaptateur réel (`integration.rs:34-55`) → **comparateurs inertes sur les conteneurs en jeu** (seuls les tests les couvrent).
- **P1** — `/kill` : early-return créatif/spectateur **contredit Vanilla** (`generic_kill` bypass l'invulnérabilité) ; `/fill` : volume `i32` → débordement possible (boucle massive/gel) ; block entities non gérées par setblock/fill (coffre remplacé par air garde son contenu).
- **P2** — `WorldRedstone::set_state` renvoie `true` inconditionnellement ; bornes « greater than » vs « more than » ; rétraction piston écrase sans vérifier la tête ; `/give` succès mensonger ; `/seed` placeholder ; pas de modes fill.

---

## Blocs et portails

**Périmètre** : 5 fichiers — **24 `#[test]`** (round-trip des 24 135 états, saturation cultures, 21×21, ÷8/×8, End). Encodage Prismarine répliqué hors ligne : **0 écart sur 24 135 états**.

**Constats**
- **P1** — `calculate_bottom_left` perd la limite « −21 blocs » Java → descente jusqu'à y=0 (`portal.rs:235`) ; `portal_blocks` jamais accumulé (test vide, cadres partiels réactivables) ; `updateShape` non porté (casser un bloc laisse le portail) ; **délai d'entrée 80 ticks / ré-armement cooldown absents** (téléport au contact) ; tiges sans fruit à l'âge 7 (contredit le doc).
- **P2** — Cultures absentes : `nether_wart`, `sweet_berry_bush`, `cocoa`, `torchflower_crop`, `pitcher_crop` ; activation sans test de dimension ; spirale/`round` vs Java ; axe du portail figé X ; recherche limitée aux chunks chargés.

---

## Monde — noyau (chunk, tick, mesher async)

**Périmètre** : 6 fichiers — **46 `#[test]`**. Anti-deadlock réellement appliqué (un verrou chunk à la fois), `dirty` unique source de vérité, rejet par révision.

**Constats**
- **P1** — Test `raycast.rs:518-536` dépend du **global `LAST_HIT`** sans sérialisation → **flake possible** (course entre tests).
- **P1** — Re-maillage **purement implicite** : `set_state_world` salit mais ne demande jamais de mesh (`world.rs:421-471`) ; l'élargissement du coordinateur couvre la diagonale — un futur écrivain qui oublie l'appariement = mesh périmé silencieux.
- **P1** — Course « mesh fantôme » : un mesh fini après déchargement recrée une clé → upload GPU d'un chunk absent pendant une frame (`world.rs:974-984`).
- **P2** — `contains_block` annoncé O(256) mais O(65 536) en mode 16 bits ; écriture idempotente = churn de re-maillage (pas de no-op comme Vanilla) ; `edit_revision` **global** rejette tous les meshes en vol ; ordre des phases ≠ Vanilla (random avant fluides) ; `extend_unique` O(n²) ; **`lock().unwrap()` en prod** (`world.rs:655, 966, 969, 993`) ; `AsyncMesher::new` sur verrou empoisonné → re-maillage infini ; palette 16 bits jamais compactée ; `block_model.rs` chemins relatifs + modèles non rechargeables.

---

## Block entities et fluides

**Périmètre** : 6 fichiers — **38 `#[test]`** (hopper 8 ticks, faces fourneau, coffre double canonique, butin paresseux, source infinie, mélanges, déterminisme).

**Constats**
- **P1** — **Aucun enregistrement à la pose** : un hopper/fourneau posé par le joueur reste **inerte** (pas de transfert/cuisson) jusqu'à sa première ouverture (`app/gameplay.rs:1297-1390`).
- **P1** — **Contenu du fourneau perdu à la casse** (`gameplay.rs:1232-1237`).
- **P1** — **Chaînes de hoppers trop rapides** : pas de cooldown sur le receveur (`hopper.rs:216-239` vs `tryMoveInItem`).
- **P1** — Coffre **ouvert puis cassé** : contenu perdu (`containers.rs:91-113` + `mod.rs:509-543`).
- **P2** — Tick des BE non déterministe (itération HashMap) ; `MAX_STACK` 64 global au lieu de `max_stack()` (œufs/outils) ; `unpack_loot` consomme la table avant le test `is_empty` (butin perdu) ; `clear_pending_chest_loot` jamais appelé ; source de fluide 0,875 vs `8/9` Vanilla (`MAX_FLUID_HEIGHT` défini inutilisé) ; `waterSourceConversion`/`lavaSourceConversion` ignorées ; basalte absent.

---

## Entités et physique

**Périmètre** : 11 fichiers — **87 `#[test]`** (vitesses terminales mesurées ±1e-3, vol, nage, A*, butin rare 20 000 tirages). Câblage santé récent vérifié effectif.

**Constats**
- **P1** — **Attaque joueur non câblée** : `Mob::hurt` jamais appelé depuis `app/**` → **les mobs sont invulnérables en jeu** (tout `drops.rs` inatteignable hors tests).
- **P1** — **Rebond des items mort** : test `velocity.y < 0` après remise à 0 (`entity/mod.rs:148-150`) — jamais exécuté, contredit le commentaire Vanilla.
- **P1** — Items sans physique aquatique (`in_water` sans appelant).
- **P2** — Nage : garde Vanilla absente (`player.rs:305-309`) ; step-up exige `on_ground` ; friction unique 0,6 (ni glace ni slime) ; spawn ne vérifie que 2 blocs d'air en colonne centrale (enderman tête dans un bloc possible) ; pas de spawn en grotte ; `truncate(MAX_PATH_NODES)` coupe la destination ; iframes 10 vs 20 ; multi-coups sommés par tick.

---

## Worldgen — moteur de densité

**Périmètre** : 12 fichiers — 140 tests dans `src/world/gen` (dont tests*.rs). Ports vérifiés sur sources décompilées (arithmétique non signée, `getSeed`, caches NoiseChunk, aquifères, filons, legacy Nether/End).

**Constats**
- **P1** — `XoroshiroRandomSource::next_boolean` utilise le bit **fort** au lieu du bit faible Java (`rng.rs:361-363`) → impacte `Rng::Xoroshiro` (features, documentées non bit-exactes).
- **P1** — `Rng::Worldgen::next_long` sans extension de signe (`rng.rs:778-783`) — latent (valeurs jetées aujourd'hui).
- **P1** — Cache worldgen thread-local **sans éviction** (`mod.rs:56-99`) : un générateur complet par worker rayon ; échecs mémoïsés silencieusement.
- **P2** — `skipOctave` remplacé par rejet (~1e-5, désync legacy rare) ; constantes f32 Java élargies en f64 (ULP) ; marqueur `beardifier` JSON non remappé (sans effet) ; `DEFAULT_DATA_ROOT` relatif au CWD → repli FBM silencieux ; refgen 1/2/3 **non régénérables** (absents de `/tmp`), refgen_end/nether présents.

---

## App — gameplay et interactions

**Périmètre** : 22 fichiers — **112 `#[test]`** (gameplay 34, containers 30, session 16…), 0 dans les dispatchs `click.rs`/`click_options.rs`/`click_misc/**`. Correctif états/blocs confirmé cohérent ; vie du joueur réellement branchée.

**Constats**
- **P0** — (voir synthèse) voyage de portail sans réinjection d'états ; block entities inter-dimensions ; fourneau cassé.
- **P1** — **États hors casse/pose non persistés** : bascules `use_block` (portes/leviers), redstone, fluides ne passent pas par `modified_blocks` (`gameplay.rs:1452-1577`) → retour au défaut après rechargement.
- **P1** — Fermeture de fenêtre sans sauvegarde (`events.rs:286-289`).
- **P1** — `App::spawn_pos` jamais réassigné ; `respawn_player` ignore la dimension → respawn Nether/End à (8,8) possiblement dans le vide/bedrock/lave.
- **P1** — Livre de recettes jamais réinitialisé entre mondes (`recipe_book_reset` sans appelant).
- **P1** — `keepInventory`/`naturalRegeneration` exposés mais ignorés (mort ne lâche pas l'inventaire ; régénération toujours active).
- **P2** — Langue jamais appliquée ; hardcore écrasé en Survie ; advancements toujours vides ; Espace non accepté au respawn ; drops/mobs effacés au voyage ; `/give` d'items purs pose des blocs visuels ; docs « à câbler » périmées ; dispatchs de clics sans couverture.

---

## Structures

**Périmètre** : 15 fichiers (7 462 l.) — **12 `#[test]`** internes + 15 d'intégration. Beardifier bit-à-bit et réellement injecté ; NBT/palettes/processeurs fidèles ; loot différé ; 5 structures fonctionnellement complètes.

**Constats**
- **P1** — `LegacyType2` utilise `next_double` au lieu de `next_float` (`placement.rs:79-84`) → **chunks de trésor enterré ≠ Vanilla**.
- **P1** — `step_index` calculé après filtrage biome (`mod.rs:274-308`) vs registre complet Java → graines `postProcess` décalées (−1 à −3) pour igloo/ocean_ruin/ruined_portal/shipwreck.
- **P1** — `legacy_positional_at` ne reproduit pas le fork Xoroshiro (`template.rs:469-478`) → CappedProcessor (ruines/portails) ≠ Vanilla.
- **P1** — Completude multi-chunks : Y calculés hors chunk selon le chunk poseur (`shipwreck/igloo/desert_pyramid`) → coutures possibles.
- **P1** — Sable suspect absent (pyramide) : `randomCollapsedRoofPos` calculé puis jeté, pas d'`afterPlace`.
- **P2** — Variante mesa −1 ; `nextLong` de `setLootTable` non consommé ; `BlackstoneReplaceProcessor` manquant ; `has_structure_chunk_in_range` ignore fréquence/exclusion ; 17 JSON `Unsupported` (villages/jigsaw, stronghold, monuments…).

---

## Reste à faire (proposé — aucun correctif appliqué pendant l'audit)

1. **P0 données** : réinjecter `loaded.modified_blocks` au voyage de portail (+ test) ; charger/installer les block entities **par dimension** (`load_block_entities_dim` + `import_all` remplace déjà le registre) ; `save_world()` sur `CloseRequested`.
2. **P0 gameplay** : déverser le fourneau cassé (`drop_at` gère déjà `Furnace`) ; enregistrer un block entity par défaut à la pose (fourneau/hopper posés inertes).
3. **P1 gameplay** : attaque joueur sur les mobs (clic gauche → `Mob::hurt` + butin) ; cycle jour/nuit naturel (`world_time` avancé au tick, météo décrémentée) ; persistance des bascules/redstone/fluides.
4. **P1 fidélité** : textes non-ASCII (police CP437/accented), AO des modèles + `cullface`, 27 recettes de fonte manquantes, craft d'items purs, formateurs de statistiques Vanilla.
5. **P1 robustesse** : `POLYGON_MODE_LINE` avec repli, test flake `LAST_HIT`, `lock().unwrap()` en prod (`world.rs`), `fetch_assets.py` réparé ou supprimé, données poussées, `dist/` repackagé.
6. **P2** : faim/armure/air, villages (jigsaw), stronghold, End city, voyage de portail asynchrone.

---

## Menus racine (options, chat, binds, game rules, écrans)

**Périmètre** : 19 fichiers — **60 `#[test]`** (dont 24 options, 15 chat). `options.txt` conforme 83 options + binds, debounce + `Drop`, test fichier de référence exact ; chat réellement piloté par les options (visibilité, opacités, délai, scroll) ; 45 game rules complètes.

**Constats**
- **P1** — **Binds largement inertes** : seuls ~11 binds sont lus ; `drop/chat/playerlist/pickItem/command/socialInteractions/screenshot/togglePerspective/fullscreen/swapOffhand/…` n'ont **aucun consommateur** hors persistance ; touches en dur : Tab (`app/keyboard.rs:111`), F3 (120), F5 (121), E (153), T (163), `/` (167). Le rebind persiste mais n'agit pas.
- **P1** — **Langue inerte** : clic = sélection visuelle seulement (`app/click_misc/language.rs:19`), `set_language` jamais appelé, `lang()` figé en `en_us` (`minecraft_data/load.rs:271-272`) ; 27 langues déclarées mais 1 seule livrée ; `force_unicode` sans effet.
- **P1** — `src/social.rs` (387 l.) compilé mais **jamais appelé** (pas de `GameState::SocialInteractions`).
- **P2** — ~25 options sans effet moteur (liste : Brightness, MaxFramerate, Particles, ViewBobbing, AttackIndicator, EntityShadows, SimulationDistance, Narrator, AutoJump, ToggleCrouch/Sprint…) ; `pauseOnLostFocus` jamais appliqué ; `soundDevice` toujours réécrit `""` ; hardcore jamais activé malgré le code mort associé ; `onboarding.rs:7` référence une option inexistante ; `social.rs:210` clamp min>max (panic latent) ; `gui_layout::Linear` ignore l'alignement secondaire (`gui_layout.rs:293-296`) ; chat : historique non borné façon `allMessages`, message LAN masqué en `Commands Only` (`click_title.rs:217`).

---

## Sauvegardes, stats, avancements, assets

**Périmètre** : 6 fichiers (saves 1201 l., servers, statistics, advancements, tree, assets) — **50 `#[test]`**, dont valeurs JVM figées, migration legacy, dimensions, ping TCP réel, LAN multicast ; `assets.rs` sans test.

**Constats**
- **P1** — **Block entities multi-dimensions non restaurées** : `load_block_entities_dim` n'a **aucun appelant** (`saves.rs:719`) ; registre **global** → les coffres de l'Overworld apparaissent dans le Nether, et `write_block_entities_dim` exporte tout le registre (`app/session.rs:313-315`) → fichiers de dimensions pollués.
- **P1** — **Formateurs Statistiques non conformes 1.20.1** (`statistics.rs:149-186`) : seuils >0,5 vs >1,0, unités `min` vs `m`, secondes à 2 décimales, `DIVIDE_BY_TEN` « 1.5 » vs « 1.50 », `DEFAULT` « 1234 » vs « 1,234 » — les tests verrouillent les valeurs fausses. Onglets General/Items/Mobs divergents de `StatsScreen` (19 lignes vs 76 stats ; Items = tout le registre 1 colonne).
- **P1** — **Stats non persistées** et globales inter-mondes (`statistics.rs:242-243`) ; **progression des avancements absente** (aucun état obtenu ni persistance, `advancements.rs:41-46`).
- **P2** — `states.json` : `format` non validé, tableau brut lu comme états ; `write_atomic` Windows supprime la destination avant retry (risque résiduel) ; backup zip non atomique (nom à la seconde, UTC, `session.lock` non exclu) ; `servers.json` non atomique (corrompu → liste vide, puis écrasé) ; `resolve_address` plus permissif que Guava ; `assets.rs` : `expect()` au démarrage (home/JAR), ré-extraction par taille seulement ; `TREES` OnceLock fige l'absence si appelé trop tôt (`advancements.rs:415-425`).
