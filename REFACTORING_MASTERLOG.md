# Refactoring masterlog — audit performance voxel

Date : 28/10/2026
Branche : `main`
Objectif immédiat : Phase 0 de l'audit (churn allocateur + batching), avant
la bascule complète en sections 16³.

---

## Phase 0 — terminée

### 1. Scratch de mesher thread-local

Fichiers : `src/world/mesher/greedy.rs`, `src/world/mesher/mod.rs`

- Ajout de `MeshScratch { mask: Vec<MaskCell>, quads: Vec<GreedyQuad> }`
  dans un `thread_local!`.
- `greedy_2d_slice` ne fait plus `vec![…; dim_u * dim_v]` à chaque tranche :
  il reçoit un slice de masque réutilisé et fait `fill(EMPTY_MASK_CELL)`.
- `extract_quads` remplit un `Vec<GreedyQuad>` pris au scratch puis rendu à la
  fin de la boucle des six faces (`take_quads_scratch` / `return_quads_scratch`).
- La capacité du masque (jusqu'à 16×384 cellules) et des quads est conservée
  entre les tranches et entre les chunks du même thread rayon.

Impact : suppression d'environ **832 allocations par chunk** (les masques
représentaient ~20–25 Mo d'allocations temporaires par chunk). Le coût
d'allocateur du chargement et des remeshs est supprimé ; la mémoire de scratch
est bornée par thread.

### 2. Batching opaque : indices exacts

Fichier : `src/render/draw.rs`

- Ajout de `arena_index_capacity_for(bytes) = round_up_4(bytes)`, sans la
  réserve de 25 % de `arena_capacity_for`.
- Les allocations d'indices opaques utilisent cette capacité exacte.
- Conséquence : lors d'un upload initial dans l'ordre trié, les plages
  d'indices sont contiguës et `merge_index_ranges` peut réellement les
  fusionner. La réserve précédente laissait un trou entre chaque chunk
  (`odraws` observé ≈ nombre de chunks).

Limite connue : après des éditions qui changent la taille d'un mesh, une
plage peut être réallouée en fin d'arène et fragmenter à nouveau. La solution
définitive est l'arène paginée + draw indirect (Phase 3).

### 3. Maillage initial parallèle

Fichier : `src/app/session.rs`

- `mesh_chunk_keys` copie les bordures séquentiellement puis maille les chunks
  avec `rayon` (`into_par_iter`), au lieu d'une boucle séquentielle.
- Le maillage est `Send` : chaque worker verrouille uniquement son chunk ;
  les bordures sont déjà copiées.

Impact attendu : suppression du plafond séquentiel qui faisait ~244 s de
chargement à 32 chunks. À benchmarker sur une prochaine session (le monde de
test n'était plus lancé).

---

## Validation

- `cargo check -p minecraft_rs` : OK.
- `cargo test -p minecraft_rs world::mesher` : **56 passed**.
- Test ajouté : `arena_index_capacity_is_exact_and_four_aligned`.
- Suite complète : à relancer avant le prochain lancement.

---

## Phases suivantes (non commencées)

### Phase 1 — sections 16³

- `SectionKey { cx, cz, sy }`, `dirty_sections`.
- Mesh par section (18³ avec bordures), sections vides sans allocation.
- `World.meshes`, `mesh_revisions`, `ChunkRenderData`, culling et upload
  passent de la colonne à la section.
- Décoration hors thread principal, un seul pool de threads.

### Phase 2 — GPU

- `PackedVertex` 16 octets, indices u16 par section.
- Texture array, staging ring, copies groupées.
- Upload des sections visibles seulement.

### Phase 3 — culling GPU

- Compute shader de frustum/HiZ, `draw_indexed_indirect`.
- LOD 32/64/128.

---

## Portage commandes / data packs / scoreboard — terminé le 23/11

Le lot WIP (`command_block`, `data_pack`, `scoreboard`, `structure_block`,
`network`) compilait mais restait des coquilles (TODOs, commandes jamais
exécutées). Les parties fonctionnelles sont désormais câblées :

### Blocs de commande (`src/world/command_block.rs`)

- `facing` (directions Vanilla), `success_count`, `last_success`, `executions`.
- `due_executions` : blocs `repeating` « Always Active » + file redstone,
  ordre déterministe et dédoublonné (`on_impulse_signal` n'arme que les
  `impulse`, comme Vanilla).
- `next_chain_block` : propagation dans la direction du bloc, condition
  `conditional` respectée.
- Les commandes ne s'exécutent plus sous le verrou du monde : `World::tick`
  les collecte dans `World::pending_commands`, `App::run_pending_world_commands`
  les exécute hors verrou puis `World::report_command_result` renvoie le
  résultat (`successCount`) et propage la chaîne dans le même tick.
- Plafond `maxCommandChainLength` (65 536 commandes/tick).

### Data packs (`src/world/data_pack.rs`)

- La découverte repasse par `minecraft_data::datapack` : dossiers **et ZIP**,
  `pack.mcmeta`, chemins validés — le TODO ZIP et le chargeur maison sont
  supprimés.
- Fonctions `data/<ns>/functions|function/**.mcfunction` fusionnées par
  identifiant namespacé (dernier pack gagnant), tags `data/<ns>/tags/**`
  fusionnés avec sémantique `replace`.
- File de fonctions avec reprise exacte (`QueuedFunction.offset`) : une
  fonction plus longue que le plafond d'un tick ne rejoue pas ses premières
  lignes ; `/function` sans namespace → `minecraft:`.
- Chargement au chargement d'un monde natif (`load_dimension_key_blocking`).

### Scoreboard (`src/world/scoreboard.rs`, `/scoreboard`)

- Critères Vanilla (`dummy`, `trigger`, `deathCount`, `health`, `teamkill.*`…),
  emplacements (`list`, `sidebar`, `below_name`, `sidebar.team.*`).
- `objectives add|remove|list|setdisplay`, `players set|get|add|remove|reset|list`.
  `@p`/`@s`/`@a`/`@r` visent le joueur local.

### Parseur Brigadier (`src/command/types.rs`)

- `word()`/`string()` refusent `:` et `@` (fidèle à Brigadier) : `/function`
  et les cibles scoreboard utilisent deux nouveaux types d'arguments,
  `ResourceLocation` (`read_resource_location_checked`) et `ScoreHolder`
  (jusqu'à l'espace, sélecteurs acceptés). Suggestions Tab associées.

### Réseau (`src/network/protocol.rs`)

- Couverture de tests du codec : VarInt/VarLong (bornes, troncature, taille),
  chaînes UTF-8 > 127 octets, encode/decode, paquet incomplet non consommé,
  gros paquet, `PROTOCOL_VERSION == 763`.

### Reste à faire

- Rendu HUD du scoreboard (sidebar/list/below_name) et GUI des blocs de
  commande ; persistance NBT des registres ; import des datapacks des mondes
  Java (seuls les mondes natifs les chargent) ; `structure_block` (registre
  seul, pas encore d'exécution SAVE/LOAD).

### Validation

- `cargo check -p minecraft_rs` : OK.
- `cargo test -p minecraft_rs` : **2366 verts**, 0 échec, 8 ignorés.

---

## Notes

- Aucun changement de format de sauvegarde ni de NBT Java.
- Les assets Mojang ne sont pas touchés.
- Le PC sera éteint à la fin de cette session, comme demandé.

---

## Phase 1 — sections 16³ (fusionnée le 01/11)

- `SectionKey { cx, cz, sy }`, meshes par section, sections vides non allouées.
- Vertex 16 o, indices u16 locaux + repli en plages pour >65 535 sommets.
- Lumière parallèle + cache `light.bin`, staging ring, draws indirects.
- Worldgen async déterministe + golden 27 chunks (seed 91).
- Décoration batchée (~3,5 ms/chunk à chaud), cache biomes.
- Suite complète : 2259 tests verts.
- Benchmark final 32 chunks : ft50 ~5,3 ms, ft99 ~13,7 ms, LOAD ~86 s,
  RSS ~2,1 Go, arène vertex ~979 Mo (+ indices ~1,07 Gio).
- Fonctionnalités Vanilla : blitz mobs/block entities/redstone/End/UI,
  œufs de spawn, yeux/gateway, moving_piston, NBT hoppers/alambics.

---

## Correctifs perf en jeu — 23/11

Symptômes signalés : « ça lag de ouf et il manque des chunks affichés ».

Mesures avant (release, rendu 16, monde `New_World`, 1521 chunks) :
fps 250–317, `tick_max_ms` 35–38 ms, `ft99` 38 ms, `meshed` ~1 270/s.

### 1. Double tick de simulation (`src/app/frame.rs`)

Le câblage des blocs de commande avait ajouté un `World::tick()` en tête de la
boucle à pas fixe, alors que le tick existait déjà plus bas : la simulation
tournait à **40 Hz** et tout le re-maillage piloté par le tick était doublé.
Le `run_pending_world_commands()` est replacé **après** le tick unique.

### 2. Re-maillage amplifié par les random ticks (`src/world/tick.rs`, `frame.rs`)

Les écritures `InPlace` des random ticks (cultures, herbe, âge des blocs)
écrivent directement dans le chunk, sans marquer la section : l'appelant
remaillait **toute la colonne** (~24 sections) pour un seul bloc.
`random_tick_pass` marque désormais la section exacte via
`mark_block_sections_dirty`, et `frame.rs` ne retombe sur le re-maillage de la
colonne que pour un chunk signalé par le tick **sans** section précise.

### 3. `minecraft_data::init()` non idempotent (`src/minecraft_data/load.rs`)

Appelé à chaque `load_dimension` (une fois par dimension **et** par thread de
génération) : chaque appel relisait tous les JSON, réinstallait le registre de
recettes et relançait son auto-test, d'où **30 lignes `[RECETTES]`** au
démarrage. Garde `AtomicBool` (mémorisée seulement en cas de succès).

### Résultat

Après (même monde, mêmes options) : fps **813–857**, `tick_max_ms` **0,6 ms**,
`ft99` **4,7 ms**, une seule ligne `[RECETTES]`, `PRELOAD` 1521 chunks en 25 s.
`cargo test -p minecraft_rs world::tick::` : 17 tests verts.

---

## Fidélité visuelle Vanilla 1.20.1 — 24/11

Ports fidèles (références `mcp_reborn/.../client/...`) :

### Smooth lighting & `shade`
- `GreedyVertex` reste **16 o** : flag `no_shade` sur le bit 5 de `uv_ao[2]`.
- `shader.wgsl` dépacke `sky<<4|block` en deux varyings `f32` **interpolés**
  (centres de texels `(l+0.5)/16`), remplace `light: vec4<u32>` flat.
- `elements[].shade == false` propagé depuis `block_model.rs` (torches, croix,
  chaînes, tripwire…) : face shading forcé à 1.0.
- Les modèles non cubiques échantillonnent désormais la lumière par coin
  (`GreedyMesher::face_light`) au lieu de `FULL_SKY`.

### Lightmap 16×16 (`LightTexture`)
- `src/render/lightmap.rs` : `getBrightness` (`f/(4-3f)` + ambient de
  dimension), `skyDarken`, teinte ciel `(f,f,1).lerp(white,0.35)`, blocklight
  chaud + scintillement 20 TPS, gamma, `forceBrightLightmap` End, Nether 0.1.
- Texture `Rgba8Unorm` 16×16 (table de multiplication linéaire, déviation
  documentée du request sRGB), sampler Linear/ClampToEdge, **groupe 1** du
  pipeline layout. Régénérée quand heure/météo/dimension/gamma changent.
- Échantillonnée par terrain, entités, items, main, joueur et block entities
  (`World::get_light_world`). L'aperçu d'inventaire est fullbright (240/240).

### Modèles JSON, plantes, fluides
- `faces[].rotation` (0/90/180/270) parsé et appliqué (`getShiftedIndex`).
- `uvlock` : port de `FaceBakery.recomputeUVs` + `BlockMath.getUVLockTransform`
  (matrices cgmath) ; appliqué aux variantes `uvlock: true`.
- Offsets `OffsetType` XZ/XYZ (`Mth.getSeed(x,0,z)`, X/Z ±0.25, Y [-0.2,0]),
  table 1.20.1 des 33 blocs, surcharges `pointed_dripstone`/`small_dripleaf`.
- Fluides : `FlowingFluid.getFlow` (hauteurs voisines, cellule du dessous),
  rotation UV du dessus (`atan2(flow.z, flow.x) - π/2`, texture « flow »).
  Limites restantes : hauteurs 0.875 / `(8-n)/9` non corrigées, offset V des
  côtés et `shouldRenderBackwardUpFace` non portés.

### Biomes & couches de rendu
- `biomeBlendRadius` = 2 : moyenne 5×5 par canal (`calculateBlockTint`),
  désactivée pour les chunks Java (palettes voisines indisponibles) — documenté.
- `registry::RenderLayer` (`ItemBlockRenderTypes`) : `Solid`, `Cutout` (LOD 0,
  sampler GUI), `CutoutMipped` (mips, passe opaque), `Translucent`.
- `GreedyMesh` gagne un bucket `cutout_*` (buffers GPU persistants par section,
  passe après l'opaque avec le pipeline opaque + sampler sans mip).
- `Translucent` inclut désormais glace/verre teinté/portails (lave conservée
  translucide : écart documenté).
- Tri des quads translucides par section proche (rayon 2 sections, 15 max,
  `sort_quad_order`) : ré-upload de l'index buffer seul au changement de
  section caméra (`LevelRenderer.resortTransparency`).

### Validation
- `cargo test -j2 -p minecraft_rs` : **2388 verts**, 0 échec, 8 ignorés.
- `cargo build --release -j2` : OK (3 min 31 s).
- `src/shader_validation.rs` : parse + validation naga 0.20 des 15 WGSL
  (dev-dependency `naga`), y compris les shaders embarqués block entity.
- Compteurs de référence du mesher mis à jour (verre/plante → `cutout`).

---

## Fidélité joueur & inventaire — 24/11 (suite)

### Bug d'unités des animations (global)
- `ModelPart.rotation` (builder) reste en **degrés**, mais `part_rotation`/`PartPose`
  renvoient des **radians** (angles Java). Le renderer convertissait les radians comme
  des degrés : **toutes les animations d'entités étaient ~57× trop faibles** (presque
  figées). Corrigé :
  - `render_named`/`render_named_extended` passent `base` en radians ;
  - `local_transform_pose` et le chemin rotation-only interprètent les radians ;
  - `local_transform` (statique) convertit les degrés du builder ;
  - `apply_pose` écrit des degrés après la pose.
- Tests mis à jour (parrot/pufferfish/chicken/axolotl, hiérarchie, pieds zombie).

### Joueur (`render/models.rs`, `app/frame.rs`, `physics/player.rs`)
- `setupAttackAnimation` exact (body yaw, offsets d'épaules ±5, `f1*1.2+f2`,
  `yRot += bodyYaw*2`, `zRot −0.4`), pose `ITEM` (`xRot*0.5 − π/10`), clamp tête ±85.
- Suppression des ajouts maison : respiration idle, écartement en l'air, tuck,
  roll/flinch de dégâts.
- Couches externes animées : `jacket/right_sleeve/left_sleeve/pants` copient
  rotation **et** offset de leur partie de base (`PlayerModel.setupAnim`).
- Overlay de dégâts Vanilla constant (G/B ≈ 0.698), jamais sur le bras 1ʳᵉ personne.
- `tickHeadTurn` : corps cible la direction de déplacement (ou la vue en attaque),
  lissage 0.3 + écrêtage tête−corps 50° ; plus de suivi caméra permanent.
- Aperçu inventaire : modèle **Skeleton** (bras au repos), échelle 0.9375,
  projection Vanilla `scale 30`, pieds `top+75`, centre `left+51`, orientation
  qui suit la souris (`atan(dx/40)`, body 180+20f, tête 20f, pitch −20f1).

### Inventaire (`ui/container.rs`, `app/gui.rs`, `app/containers.rs`)
- Fond dégradé `#C0101010→#D0101010` (au lieu d'un aplat 0.5).
- Pas de libellé « Inventory » sur l'écran inventaire joueur
  (`InventoryScreen.renderLabels`), titres/libellés sans ombre.
- Hitbox des slots 18×18 (`isHovering(...,16,16)` + 1 px), surlignage de tout slot
  survolé (même vide, même avec une pile portée).
- Compteur de pile à `x+17−width, y+9` (`renderItemDecorations`).
- Tooltip ancré à `mouse+12/−12` : fond à l'ancre −3, texte à l'ancre.
- Créatif : clic gauche = 1 (puis +1), droit = 1/−1, shift = pile max **sur le
  curseur**, curseur d'un autre item vidé/décrémenté (plus d'ajout automatique
  à l'inventaire).

### Validation
- `render::models` 19, `render::entity` 218, `physics::player` 27,
  `ui::container` 23, `ui::creative` 4, `app::containers` 58, shaders WGSL OK.
- Suite complète à relancer après ces changements.

## Session 2026-11-25 — lag, main 1ʳᵉ personne, couleurs, eau/nuages

### Rendu / GPU
- **Main 1ʳᵉ personne** : le buffer d'indices du joueur était créé une fois pour
  le corps complet et jamais réécrit ; le bras (topologie différente) était dessiné
  avec les indices du corps → triangles géants « polygone blanc ». Les indices sont
  maintenant réécrits à chaque pose. Le mesh initial de la main (bloc de démo) est
  vidé (`hand_index_count = 0`) et `set_hand(0)`/`set_hand_item(0)` remettent
  toujours le compteur à zéro : plus de bloc blanc en main vide.
- **Bras 1ʳᵉ personne** : port exact de `ItemInHandRenderer.renderPlayerArm`
  (pivot d'épaule Vanilla, translations/rotations, échelle 1/16) + couche externe
  `rightSleeve` ; avec une pile en main, seul l'objet est rendu (pas le bras nu),
  transforms `firstperson_righthand` pour blocs/items.
- **Couleurs** : les couleurs GUI (constantes hex sRGB) sont converties en linéaire
  avant le shader ; le ciel, le brouillard, le lever/coucher et les nuages aussi.
  Corrige le HUD/menus délavés (un gris `0x404040` sortait à ~0x898989), le ciel
  pâle et le brouillard trop blanc.
- **Filtrage atlas monde** : `min_filter = Nearest` + mips linéaires
  (`GL_NEAREST_MIPMAP_LINEAR`, Vanilla `setFilter(false, true)`) au lieu de
  `Linear` : textures nettes, disparition des lignes de sprite (grille sur l'eau).
- **Plan lointain** : `renderDistance · 64` (Vanilla) au lieu de `·16` ; le dôme
  céleste (rayon 100) et les nuages ne sont plus rasés. Nuages en `Nearest`.
- **Caméra 3ᵉ personne** : raycast de clip (`Camera.getMaxZoom`) pour ne plus
  traverser les murs.
- **Feuilles** : alpha-cutout 0.1 (Vanilla) au lieu de 0.5 ; les mips ne font plus
  disparaître les feuilles à distance.
- **HUD** : vie/faim/armure/air/XP masqués en créatif, HUD absent en spectateur.

### Streaming / performance
- **Décoration hors frame** : `AsyncDecorator` dédié ; les features (8–40 ms/chunk)
  ne bloquent plus la frame. Backpressure 4 chunks en vol.
- **Re-maillage après décoration** : les sections non vides des chunks écrits sont
  salies (`dirty_sections`) ; les arbres n'apparaissent plus uniquement autour du
  joueur (chunks maillés avant décoration).
- VSync par défaut et `options.txt` à `enableVsync:true` (déjà en place).
- Mesures : 144 FPS stables à 20 chunks (VSync), 136–145 FPS en sprint, compteurs
  `meshed/uploads/order_rebuilds` stables au repos.

### F3 / modes
- F3 enrichi : sections dessinées/culled, entités/particules, chunks/upload,
  lumière bloc/ciel, biome, heure/jour, mode, bloc visé.
- **F3+F4** : cycle des 4 modes de jeu (`GameMode::from_index`) avec message chat.
- Aperçu créatif : icônes de blocs réduites de 8 % (marge 1 px Vanilla).

### Validation
- `cargo test -j2 -p minecraft_rs` : **2389 passés, 0 échec, 8 ignorés**.
- Build release OK.

- **Échantillonnage des textures** : le shader terrain et le GUI échantillonnent le
  **centre des texels** (`(local·(size−1)+0.5)/size`) au lieu des bords 0/1 ; plus
  de couture d'un pixel ni de grille sur les surfaces plates (eau, herbe).
- **HUD modes** : créatif = hotbar seule (pas de vie/faim/armure/air/XP) ;
  spectateur = aucun HUD.

## Session 2026-11-25 (suite) — retours utilisateur

- **Objet tenu 3ᵉ personne** : couche `ItemInHandLayer` réutilisée (avatar
  humanoïde), quad monde attaché à la main droite, double-face, UV remappées
  dans l'atlas, dessinée dans la passe joueur.
- **Bras 1ʳᵉ personne** : `camera_transform` reconstruit sur la **même base que
  `look_at_rh`** (right/up/forward) ; l'ancien `Ry·Rx` inversait l'ordre et
  déformait/décalait le bras et l'objet dès qu'on regardait en haut/bas.
- **Eau** : voile `underwater.png` alpha **0.1** (Vanilla) au lieu de 0.55.
- **Cassure de blocs** : sampler des fissures en **Nearest** (Vanilla
  `crumbling` sans blur).
- **Nuages** : hauteur Java 192 + offset monde 64 = **256** (ils étaient 64
  blocs trop bas, donc énormes) ; discard des texels transparents pour éviter
  les trous/cartes opaques.
- **Streaming** : budget upload 2 ms / 32 sections, requêtes de maillage
  16/frame avec backpressure 64/64, insertions 4 chunks/frame, lumière locale
  au chunk maillé. Évite l'effondrement à 10–30 FPS sur téléport/déplacement.

- **Bras 1ʳᵉ personne (retour)** : échelle locale `[1.15, 0.72, 1.15]` (raccourci
  d'environ 28 %, épaissi) car le rendu perspectif le faisait paraître étiré.
- **Voile sous-marin** : 0.04 (texture plein écran au lieu du motif répété 4× de
  Vanilla).
- **Fissures de minage** : fond blanc alpha 1/255 rejeté (`discard`), sampler
  Nearest.

## Audit parallèle 2026-11-26 — 16 agents, zones disjointes

Règle appliquée : MCP Reborn (`mcp_reborn/src/main/java`) est la seule source de
vérité ; aucune valeur visuelle inventée. Chaque agent a une liste de fichiers
exclusive pour éviter les collisions.

1. Joueur : `swimAmount` lissé, objet/armure 3ᵉ personne exacts, `renderPlayerArm`.
2. UI : panneau d'effets, `DebugScreenOverlay` exact, souris F3+F4, clics conteneurs.
3. Structures : jigsaw/template/villages/temples, palettes, conversion Y +64.
4. Nuages + cassure de blocs : `renderClouds`/`buildClouds`, `renderBreakingTexture`.
5. Graphics Fast/Fancy : `ItemBlockRenderTypes.setFancy` (feuilles solid/cutoutMipped).
6. Streaming : déchargement, flush lumière, budgets maillage/upload, verrous.
7. Audio : `sounds.json`, variantes, pitch/volume, catégories, musique.
8. Block entities : coffres, panneaux, bannières, lits, cloches, shulkers, têtes.
9. Commandes : `/locate`, syntaxe/messages Vanilla.
10. Inventaire créatif : onglets, scrollbar, recherche, hitboxes, clics.
11. Particules/météo : types, physique, textures, pluie/neige/tonnerre.
12. Nether/End/portails : voyage, forteresses/bastions, End city.
13. Modèles d'entités : boîtes/pivots/UV/animations/variantes.
14. Redstone/fluides/random ticks.
15. Sauvegardes Java : Anvil/NBT, palettes, biomes, entités.
16. Ciel/lightmap/panorama : `renderSky`, `LightTexture`, panorama menu.

## Résultats de l'audit parallèle (16 agents)

### Joueur — src/physics/player.rs, src/render/models.rs, src/render/entity/equipment.rs, src/app/frame.rs
- `swimAmount`/`swimAmountO` ±0.09/tick, `render_swim_amount(partial)` (`LivingEntity.updateSwimAmount`,
  `HumanoidModel.setupAnim`, `PlayerRenderer.setupRotations`).
- Objet tenu 3e personne : ancien avatar Skeleton supprimé ; `ItemInHandLayer.renderArmWithItem` +
  `display.thirdperson_*` des JSON + `PlayerModel.translateToHand`.
- Bras 1re personne : `bobModelPart` du bras droit = +0.1 (et non −0.1).
- Armure : ordre `HumanoidArmorLayer.render` = torse, jambes, pieds, tête.
- Reste : armure/offhand non rendues dans la passe monde (mono-couche), BlockItems tenus invisibles.

### UI/inventaire/F3 — src/ui/{hud,container,creative}.rs, src/app/{gui,keyboard,events}.rs, src/container/creative.rs
- Panneau d'effets `EffectRenderingInventoryScreen` (fonds 120x32 / 32x32, icônes 18x18, tri `MobEffectInstance.compareTo`).
- F3 = `DebugScreenOverlay.getGameInformation` (ordre exact ; bloc visé dans la colonne système).
- F3+F4 = `GameModeSwitcherScreen` (26x26, pas 31, souris, F4 cyclique, Échap sans appliquer).
- Créatif : `getTabY` pour les hitbox, scrollbar 14x112/curseur 12x15/course 95, EditBox sans cadre.
- Écarts restants (app/containers.rs) : Q dans conteneur (THROW), double-clic `<=250ms`, PICKUP_ALL au
  relâchement, Shift+curseur non vide, note_click hors slot, shift sur poubelle.

### Structures — src/world/gen/structure/**
- `BlockRotProcessor` était inversé (ruines océaniques vidaient ~90 % des blocs).
- `RuleProcessor` : `default_state(...)` au lieu d'un id de bloc ; idem `LavaSubmergedBlockProcessor`.
- `CappedProcessor` des ruines océaniques réellement appliqué (limite 5, ordre RNG positionnel).
- `BlockAgeProcessor` : tableaux construits avant `nextFloat()` (ordre RNG Vanilla).
- `StairBlock.mirror` : formes internes/externes transformées.
- `getLowestY` : largeur/profondeur entières (pyramide du désert 21x21, temple 12x15).
- Reste : `FeaturePoolElement` (décor villages), entités/POI des templates, archéologie, monument/manoir/End city.

### Nuages + cassure — src/render/{clouds,destroy}.rs, *.wgsl, pipelines.rs
- Nuages : `buildClouds` exact (grille 12 blocs, flancs k>-1/k<=1, UV demi-texel soustrait,
  epsilon face haute, passe profondeur Fancy, couverture 768).
- Cassure : modèle visuel réel + inflation 0.002 par normale + UV decal Vanilla
  (`SheetedDecalTextureGenerator`), blend `CRUMBLING_TRANSPARENCY`, polygon offset (-1,-10).
- Reste : pas de blockstate (variantes d'état), cubes pleins via collision, UV monde absolues.

### Graphics Fast/Fancy — src/world/mesher/**, src/shader.wgsl, src/app/settings.rs
- `ItemBlockRenderTypes.getChunkRenderType` : feuilles `cutoutMipped` (Fancy) / `solid` (Fast).
- Bit 6 `alpha_test` dans le vertex packé ; discard 0.1 uniquement pour cutout.
- `apply_graphics_mode` invalide les sections maillées (`LevelRenderer.allChanged`).
- Reste : pluie Fancy, vignette GUI, Fabulous (shader transparency).

### Streaming/perf — src/world/{world,light,streaming}.rs, src/render/draw.rs
- Déchargement : une passe par map + HashSet (téléport ~2000x moins d'opérations).
- Zone asynchrone alignée sur la zone de soumission (fin de la régénération jetée des 528 chunks de marge).
- Lumière : <=8 chunks / <=2 ms par frame, reliquat conservé.
- `sync_chunk_meshes` : recherche binaire + HashSet ; curseur de sections rembobiné ; décoration 1/frame.
- Rétention bornée à `(rd + marge + 2)²` = 2601 à rd 20 (pas une fuite).

### Audio — src/audio/**
- Volumes/pitch Vanilla (casse/pose/minage/pas), variantes réelles, catégories eau/lave, gain borné,
  musique lue depuis `sounds.json`, multi-groupes de blocs.
- Reste : plages de randomisation par appel (valeur de base + ±10 %), attenuation_distance,
  musique situationnelle, note block/jukebox génériques.

### Block entities — src/render/block_entity.rs
- Coffres simple/double, panneaux debout/mural (24x12x2, poteau 2x14x2), bannières, cloche,
  shulker, livre, lit, têtes/crânes, beacon (sans fausse base), conduit, portail End, gateway.
- Reste : câblage app (double coffre, mural, bannière, lit, crâne, shulker, cloche, conduit),
  `ChestState::lid_open` toujours 0, pas de culling des faces de portail, texte de panneau non rastérisé.

### Commandes — src/command/{commands,types}.rs
- `/locate structure|biome` (`LocateCommand`, spirales 100/6400, messages Vanilla).
- `/give <targets>`, `/time query`, `/gamemode` sans message si identique, `/tp <targets>`,
  `/weather` durées par défaut, `/setblock`, `/fill`, `/clone`, `/effect give|clear`, `/seed`, `/summon`.
- Reste : `/locate poi`, tags de structures, `/fill replace <filter>`, drops destroy,
  `/clone` inter-dimensions, `/tp` rotation/facing, effets instantanés non appliqués.

### Particules/météo — src/render/{particles,weather}.rs, weather.wgsl
- Tailles = 2*quadSize, gravité/friction/durée/textures par type, animation par âge.
- Casse de bloc : 64 particules (4x4x4).
- Météo : colonne `max(camY±10, sol)` (elle était sous le sol), UV croisés, alpha borné.
- Reste : pas de collision/`getLightColor`, palette par nom, éclairs hors renderSnowAndRain.

### Nether/End/portails — src/world/block/portal.rs, src/world/gen/dimension.rs, src/app/session.rs
- `Dimension::to_local_y/to_vanilla_y`, conversion de portail -64/+64, clamp build height.
- `PortalShape` : descente 21, spirale exacte, refus dans l'End, axe d'arrivée, `l+4 > max`.
- Bug bloquant corrigé : `PortalTravelState::tick` n'était jamais appelé (cooldown 300 infini).
- End : forme réelle du portail, gateway sans écraser la plateforme, son `block.portal.travel`.

### Modèles d'entités — src/render/entity/**
- Suppression du body-follow inventé des quadrupèdes ; laine de mouton (pattes 4x6x4 gonflées 0.5) ;
  mapping creeper inversé ; badge villageois ; armure cheval +0.1 / décor lama +0.5.
- Reste : proportions bébé inventées, base villageois (4 couches), teinte laine (peau non teintée),
  collier de chat, visibilité par partie, états d'animation (mouton qui broute, loup assis...), couche yeux.

### Redstone/fluides/tick — src/redstone/**, src/world/block/fire.rs, src/world/fluid/**
- Priorités répéteur/comparateur (`DiodeBlock`, `ComparatorBlock`), `setPlacedBy`.
- 183 blocs `PushReaction.DESTROY` (`Blocks.java`) pour les pistons.
- Feu : âge avant tirage (`FireBlock`).
- Lave ultra-chaude Nether 10/1/4 (`LavaFluid`).
- Reste : SOURCE_HEIGHT 0.875 vs 8/9, croissance cultures, distance feuilles, glace/neige,
  précipitation chaudrons, cadres d'objets, règles de jeu, notifications redstone des éditions non-joueur.

### Sauvegardes Java — src/world/java*.rs, src/saves.rs
- Export Y `section_y*16+64`, heightmaps relatifs à `min_y`, SkyLight/BlockLight en nibbles.
- Biomes : Y réel conservé, palette sans déduplication ; ticks Y +64 ; Nether height 256.
- `playerdata`/stats ne lisent plus le fichier d'un autre joueur ; `experiments` depuis `enabled_features`.
- Reste : dimension custom exportée en layout Overworld, ticks planifiés non exportés, `LastUpdate`/`InhabitedTime` à 0.

### Ciel/lightmap/panorama — src/render/{sky,lightmap,panorama}.rs, sky.wgsl
- End : teinte 40/255, UV 16, sampler Repeat.
- Brouillard d'aube directionnel exact (sans poids 0.35 inventé), `fog_distance` cylindrique.
- Panorama : ordre des faces -Y/+Y corrigé (`[1,3,5,4,0,2]`), 1024 px, tan(85/2), lacet 2°/s.

## Intégration et corrections (post-audit, suite verte 2484)

### Corrections de tests/unités
- Block entities : rotations `rotate_y/rotate_x` recevaient des **degrés**
  alors qu'elles attendent des radians (cloche, panneau debout, bannière, lit,
  crâne, beacon, conduit) — corrigé.
- Cassure de blocs : UV decal calculées sur les coins **non gonflés**
  (`SheetedDecalTextureGenerator`), l'inflation 0.002 ne touche que la position.
- `/tp` : `Vec3Argument` centre les entiers absolus (+0.5), test corrigé.
- Portail Nether : `Dimension::Nether.height() = 256` (`DimensionType`),
  clamp à 0..254.
- Miroir d'escalier : `FRONT_BACK` ne retourne que les `outer_*` (Java).
- `DebugScreenOverlay` : contexte d'erreur tronqué aux 10 derniers caractères.
- Créatif : Combat est en colonne 1 (x = 27) ; test aligné sur `getTabX`.

### Fonctionnalités portées
- **Main 1ʳᵉ personne** : projection séparée à FOV **fixe 70°**
  (`GameRenderer.renderItemInHand` → `getFov(camera, partial, false)`),
  indépendante du FOV du monde (sprint, réglage, eau).
- **Équipement joueur en monde** : `player_extra_layers` (armure
  `HumanoidArmorLayer` + deux mains `ItemInHandLayer`), passe joueur multi-textures
  (`PlayerLayerSegment`).
- **Villageois** : peau commune `villager/villager.png` + couches
  `type/`, `profession/`, `profession_level/` (`VillagerProfessionLayer`).
- **Mouton** : seule `sheep_fur.png` est teintée ; la peau reste blanche.
- **Chat** : collier uniquement si apprivoisé, teinté par `getCollarColor()`
  (`EntityVariant::Cat { variant, collar }`).
- **Eau** : hauteur de source 8/9 (`FlowingFluid.getOwnHeight`), plus 0.875.
- **Lits** : `BedBlock.use` — Overworld : tentative de sommeil (non câblée),
  plus d'inversion inventée de `occupied` ; Nether/End : suppression des deux
  moitiés + explosion puissance 5.
- **Explosions** : câblage app complet (`set_targets` avant `World::tick`,
  `take_pending_entity_damage` → joueur/mobs + recul, `take_explosion_drops`
  → entités item). TNT et lits en bénéficient.
- **Q / Ctrl+Q en conteneur** : `ClickType.THROW` sur le slot survolé
  (`Container::throw_slot`), métadonnées conservées.
- **Shift + curseur non vide** : Vanilla ignore Shift et démarre `QUICK_CRAFT`.

### Restant prioritaire
1. PICKUP_ALL au relâchement, double-clic `< 250 ms`, `note_click` hors slot.
2. `FeaturePoolElement` (décor villages) et entités/POI des templates.
3. Croissance des cultures (`CropBlock.getGrowthSpeed` + lumière ≥ 9).
4. Visibilité par partie des modèles (selle, coffre de lama, armure cheval).
5. Notifications redstone pour les éditions non-joueur.
6. `/locate poi`, tags de structures.
7. Ciel : branches d'effets `LightTexture` (darkness, night vision).

### Cultures (CropBlock.randomTick)
- `crops::random_tick_crop_in_chunk` : lumière brute `>= 9`
  (`getRawBrightness`) puis `nextInt(25 / getGrowthSpeed + 1) == 0`.
- `crops::crop_growth_speed` : humidité des fermes voisines (1.0 / 3.0) et
  densité de la même culture (÷2 par axe) — voisins hors chunk = air
  (limite moteur documentée).
- `RandomTickKind::Crop` : le tick lit la lumière et le RNG du chunk.
- Tests mis à jour (croissance stochastique) + test « obscurité = pas de
  croissance ».

### Conteneurs (compléments)
- Double-clic : comparaison stricte `< 250 ms` (`AbstractContainerScreen`).
- Clic hors slot dans la fenêtre : réinitialise `lastClickSlot` (pas de faux
  double-clic au clic suivant).

### État au redémarrage
- `cargo check -j2` OK ; suite complète à revalider après les changements de
  cultures (dernier run vert avant : 2484 tests).
- Le PC a été éteint/redémarré avant la validation finale ; rien n'est perdu.

### Vague suivante (MCP 1.20.1)
- **PICKUP_ALL au relâchement** : `Container.pending_pickup_all` armé à l'appui,
  joué dans `on_container_release` (`AbstractContainerScreen.mouseReleased`).
- **`/locate poi <type>`** : registre `PoiType`, rayon horizontal 256,
  distance XZ, messages `commands.locate.poi.*` (y affiché `~`).
- **Notifications redstone des éditions non-joueur** : `World::tick` active
  `tick_redstone_notify` ; `set_state_world` appelle
  `redstone_neighbor_changed` (garde anti-récursion `in_redstone_notify`).
  Couvre pistons, interactions eau/lave, etc. (les explosions utilisent
  `set_state_world_no_update` + `queue_neighbor_update`).
- **Vision nocturne** : `LightmapParams.night_vision` + boost
  `LightTexture.updateLightTexture` ; `night_vision_scale` corrigé
  (`0.7 + sin((duration − partial)·π·0.2)·0.3`) ; publié chaque frame depuis
  `ActiveEffects`.
- **Couvercle de coffre** : `ChestLidController` (10 %/tick vers la cible
  quand `container.chest_pos` est ouvert), appliqué aux données de rendu.

### Coffres de structure et doubles coffres
- `World::register_pending_containers` (appelé à l'insertion des chunks) :
  crée le `ChestState`/`DispenserState` avec sa `loot_table` dès le chargement.
  Avant, un coffre de structure n'existait qu'à la première ouverture et
  n'était donc **jamais rendu** (bloc `ENTITYBLOCK_ANIMATED` sans modèle).
- La moitié partenaire d'un double coffre sans table NBT est enregistrée aussi.
- Rendu : `DoubleChest` émis une seule fois depuis la moitié canonique (min x,
  puis z), deux moitiés `ChestSide::Left/Right` avec le même `yaw`.
- La carte de tables en attente est conservée (tests/drop), pas consommée à
  l'enregistrement ; l'ouverture lit la table du `ChestState`.

### Pluie et vignette (Graphics)
- `weather::rain_radius(fancy)` : 10 (Fancy) / 5 (Fast)
  (`LevelRenderer.renderSnowAndRain`), géométrie et cache invalidés au
  changement ; `build_columns_with_height_radius`.
- Vignette `Gui.render` : dessinée uniquement en Fancy.

### Panneaux muraux et effets instantanés
- `build_block_entity_render_data` : `*_wall_sign` → `BlockEntityKind::WallSign`
  (planche sans poteau) au lieu du panneau debout.
- `/effect give` instantané : `MobEffect.applyInstantenousEffect` —
  `instant_health` soigne `4 << amplifier`, `instant_damage` inflige
  `6 << amplifier`, `saturation` `eat(amplifier+1, 1.0)` ; l'effet n'est pas
  conservé dans `ActiveEffects`.

### Musique situationnelle
- `MusicSituation` (`MusicSituations` 1.20.1) : Menu, Game, Creative,
  UnderWater, End ; listes `music.creative`, `music.under_water`, `music.end`
  lues depuis `sounds.json` (repli `music.game` si liste vide).
- Changement de situation → fondu de la piste en cours
  (`MusicManager.stopPlaying`), silences menu/jeu conservés.
- App : sous l'eau > End > créatif > jeu ; menu inchangé.

### `/tp` rotation/facing et drops destroy
- `/tp <targets> <location> <rotation>` (`Vec2Argument.vec2(false)`, `~`
  relatif au yaw/pitch courants) et `/tp <targets> <location> facing <pos>`,
  `/tp <targets> facing <pos>` (direction yeux → point, `pitch` Vanilla positif
  vers le bas).
- `/setblock ... destroy` et `/fill ... destroy` : `ServerLevel.destroyBlock(
  pos, true)` — l'ancien bloc est jeté (`spawn_drops_state`) avant la pose.

### Vignette exacte (Gui.renderVignette)
- Pipeline overlay **multiplicatif** dédié (`BlendFactor::Zero` /
  `OneMinusSrc`, alpha `One/Zero`) : la texture `misc/vignette.png` (blanche
  sur les bords, noire au centre) assombrit les bords comme Vanilla, au lieu
  d'un blending alpha qui éclaircissait en blanc.
- `EnvironmentOverlay.vignette` devient une intensité 0..1 =
  `Gui.vignetteBrightness`, suivi lissé (0.1/tick) de la lumière locale à
  l'œil ; désactivé en Graphics Fast.

## Checkpoint vert — 2491 tests, 0 échec
Tout ce qui précède est compilé et validé (dont vignette multiplicative,
`/tp` rotation/facing, drops `/setblock`/`/fill destroy`, musique
situationnelle, coffres de structure/doubles, vision nocturne, cultures).

Prochains chantiers (par ordre d'impact) :
1. `FeaturePoolElement` : décor de villages (arbres/fleurs dans les parcelles).
2. Bébés : `AgeableListModel` exact (headParts/bodyParts, 6 paramètres/modèle).
3. BlockItems tenus en 3ᵉ personne (modèle de bloc + display `block/block`).
4. Éclairs (`LightningBolt`), `EndDragonFight`.
5. `ServerLevel.tickChunk` glace/neige (congélation, accumulation).
6. Note block/jukebox, cadres d'objets (sortie comparateur).
7. Lumière : `darkenWorldAmount` (boss), `skyFlashTime`.

### `ServerLevel.tickChunk` — glace/neige
- `environment::ice_and_snow_tick` : échantillon 1/16 par chunk, sommet
  `MOTION_BLOCKING` (premier air au-dessus du bloc le plus haut), biome
  `worldgen_biome_at_fiddled` :
  - `shouldFreeze` : biome froid, block light < 10, eau au sol → glace ;
  - `shouldSnow` : règle `snowAccumulationHeight` (0..8, défaut 1) → couche
    ou incrément des `layers` ; `isRainingAt` (ciel ouvert).
- `World.snow_accumulation_height` publié depuis la règle de jeu ;
  phase appelée après `tick_precipitation`.

### Filtres `/fill` et `/clone`
- `/fill <from> <to> <block> replace <filter>` : `BlockPredicateArgument`
  restreint à un bloc (tags/états hors périmètre documenté) ; seuls les blocs
  correspondants sont remplacés.
- `/clone ... filtered <filter> [force|move|normal]` : `Mode.FILTERED`, ne
  remplace que les blocs de **destination** correspondant au filtre ; le
  compte renvoyé est celui des blocs réellement placés.

### Audio redstone : bloc de note et cloche
- `World.pending_note_blocks` / `pending_bells` alimentés par
  `WorldRedstone::note_block_play` / `bell_ring` ; drainés par l'app chaque
  tick.
- `SoundEvent::NoteBlockInstrument { instrument, note }` :
  `block.note_block.<instrument>` (16 instruments réels de `sounds.json`),
  volume 3.0 (borné au mixage), pitch `2^((note−12)/12)`, catégorie RECORDS.
- `SoundEvent::BellUse` : `block.bell.use` (bell_use01/02), volume 2.0,
  catégorie BLOCKS (`BellBlock.attemptToRing`).

### Jukebox et ciel cubique
- **Jukebox** (`JukeboxBlock.use`) : insertion du disque tenu (consommé hors
  créatif), lecture `music_disc.<nom>` (`records/<nom>`, 16 disques 1.20.1),
  éjection au clic suivant (item au-dessus du bloc) ; le disque tombe aussi à
  la casse du bloc. État de session `App.jukebox_records` (pas encore de
  `JukeboxBlockEntity` persisté).
- **Ciel** : `ClientLevel.getSkyColor` échantillonne désormais le biome via
  `CubicSampler.gaussianSampleVec3` (noyau `{0,1,4,6,4,1,0}` sur
  `(pos−2)×0.25` en coordonnées **quart**, 6³=216 échantillons
  `biome_at_quart`) au lieu d'un seul biome ; le brouillard reste au biome
  central (gaussian de `FogRenderer.setupColor` encore à porter).

- Brouillard : `FogRenderer.setupColor` utilise le **même** gaussian 6³
  (`getNoiseBiomeAtQuart`, `fog_color` des biomes) ; la teinte de luminosité
  `f11` est appliquée après (linéaire, donc équivalent au Vanilla par-sample).

### Collier de loup
- `EntityVariant::Wolf { collar }` : texture `wolf_tame.png` si collier,
  sinon `wolf.png` ; couche `wolf_collar.png` teintée (`WolfCollarLayer`) ;
  construit depuis `EntityVisualData.wolf_collar` dans `Mob::render_visuals`.

### F3 système : Display/GPU
- Nom de l'adaptateur wgpu mémorisé à l'init (`render::set_gpu_name`) ;
  `debug_system_information` émet `Display: <w>x<h>` puis `GPU: <nom>` avant
  la ligne vide + `Targeted Block` (ordre `DebugScreenOverlay`).

### Mooshroom rouge/brun
- `EntityVariant::Mooshroom(MooshroomVariant)` : textures réelles
  `red_mooshroom.png` / `brown_mooshroom.png`, construit depuis
  `EntityVisualData.mooshroom` (`MushroomCow.MushroomType`).

### Police GUI : glyphes pleine cellule et mapping UV exact
- **Cause racine** : le shader GUI (`src/gui.wgsl`) appliquait à *tous* les
  quads un recentrage demi-texel
  `texel_local = (local·(N−1)+0.5)/N`. Avec un sampler `Nearest`, ce n'est pas
  une identité : les frontières de texels tombent entre les pixels et les
  glyphes 8 px étirés ×4 donnent des blocs irréguliers (2/3/5 px), d'où des
  lettres « tordues » et un texte ~2 px trop bas.
- **Correctif** : le recentrage ne s'applique plus que par axe aux sprites
  réellement répétés (`repeat > 1`) ; sinon `texel_local = local` (le mapping
  `uv_min..uv_max` couvre déjà pile la sous-région).
- **Glyphes** : `draw_text_raw`/`draw_text_rotated` dessinent désormais la
  **cellule complète de 8 px** (`BakedGlyph.right` = `pixelWidth/oversample`
  = 8, `BakedGlyph.render` : `left=0`, `right=8`, `up=3` ⇒ `up−3=0`), et
  n'avancent que de `advance` = largeur d'encre + 1 (`BitmapProvider.Glyph`).
  Avant, le quad était découpé à la largeur d'encre, ce qui décalait les
  texels.
- Vérifié à l'écran (échelle 4) : glyphes en blocs de 4 px réguliers, texte
  haut de 32 px, « S » = 16 px de barre comme `ascii.png`.

## Vague de portages (29/11/2026)

### HUD — indicateur d'attaque
- `AttackIndicatorState` (`Options.attackIndicator` : OFF/CROSSHAIR/HOTBAR, défaut
  CROSSHAIR), `Gui.renderCrosshair`/`renderHotbar` : viseur 16×16 (`icons.png`
  68,94), barre `(36,94,16,4)` + progression `(52,94,l,4)`, hotbar `(0,94,18,18)`
  / `(18,112−l,18,l)`.
- Cooldown d'attaque ajouté (`attack_strength_ticker`,
  `getCurrentItemAttackStrengthDelay` = `20 / attackSpeed`) et vitesses d'outils
  exactes (`Items.java`).

### Caméra — bobView / bobHurt / FOV
- `GameRenderer.bobView` (translation `sin(f1π)·f2·0.5`, `−|cos(f1π)·f2|`,
  `RotZ(sin·f2·3)`, `RotX(|cos(f1π−0.2)·f2|·5)`), `bobHurt`
  (`−f·14·damageTiltStrength`, `sin(f⁴π)`), tilt de mort
  `40 − 8000/(min(deathTime,20)+200)`.
- `AbstractClientPlayer.getFieldOfViewModifier` (vol ×1.1, sprint
  `(speed/0.1+1)/2`, arc `1−f1·0.15`, lunette 0.1) + lissage `tickFov`
  (×0.5, bornes 0.1..1.5) et `getFov` (mort, eau/lave).
- Appliqué en 1ʳᵉ et 3ᵉ personne ; `walkDist`/`bob` alimentés par le
  déplacement réel.

### Caméra — warp nausée / portail
- `LocalPlayer.handleNetherPortalClient` : portail `+0.0125`, nausée (non
  `endsWithin(60)`) `+0.006666667`, décroissance `−0.05`, clamp [0,1].
- `GameRenderer.renderLevel` : `R(+a)·S(1/f2,1,1)·R(−a)` autour de
  `(0,√2/2,√2/2)`, `a=(tick+partial)·(nausée?7:20)`,
  `f2=(5/(f1²+5)−f1·0.04)²`, `f1=intensity·screenEffectScale²`.

### HUD — cœurs
- `Gui.renderHearts` complet : `HeartType` (Container/Normal/Poisoned/Withered/
  Absorbing/Frozen) avec UV exactes, secousse `health+absorption ≤ 4`
  (`nextInt(2)`), absorption, clignotement `displayHealth`, régénération
  surélevée, rangées multiples. Vignette grise (`renderVignette`) : aucun voile
  rouge n'existe en 1.20.1 (vérifié dans le Java).

### Monde — RootPlacer mangrove
- `MangroveRootPlacer`/`RootSystem` : `trunk_offset_y`, racines
  `mangrove_roots`/`muddy_mangrove_roots`, `potentialRootPositions`,
  `randomSkewChance`, ordre RNG exact, waterlogging conservé.

### Monde — waterlogging
- Un état `waterlogged=true` est une **source d'eau** pour `FlowingFluid`
  (propagation, source infinie, pente, `canPassThroughWall` via les boîtes du
  bloc hôte) ; `placeLiquid`/`pickupBlock` ; lave→pierre exclut les blocs
  waterloggés ; surface d'eau rendue par le mesher.

### Monde — fossiles
- `FossilFeature` : templates `structures/fossil/*`, processors
  `fossil_rot`/`fossil_coal`/`fossil_diamonds`, rotation, `countEmptyCorners`,
  overlay. Registre : 175 placed features, 0 type non porté.

### Rendu — éclair
- `LightningBolt` (vie 2..8, flashs 1..3, seed, feu, dégâts 5, sons), rendu
  `POSITION_COLOR` sans texture (comme `LightningBoltRenderer` 1.20.1),
  `skyFlashTime`, lightmap ciel forcée.

### Rendu — projectiles et entités non-vivantes
- Flèches/spectrales, items lancés, TNT, blocs tombants, items au sol (+ombres),
  boules de feu (icône `fire_charge`, échelles 3.0/0.75), dragon fireball,
  ShulkerBullet (modèle 3 boîtes), WitherSkull, LlamaSpit, FishingHook
  (flotteur + fil parabolique 17 points), EyeOfEnder.

### Conteneurs — meule / métier à tisser / cartographie
- `GrindstoneMenu` (réparation, fusion puis retrait des non-maudits, XP),
  `LoomMenu` (41 motifs, tags, 6 max), `CartographyTableMenu` (zoom/verrou/
  copie), layouts et textures exacts ; ouverture au clic droit câblée.

### Main 1ʳᵉ personne
- `ItemInHandRenderer` : swing, équipement (`mainHandHeight`), manger/boire,
  arc, arbalète, bouclier, carte, longue-vue, rotation de tête ; matrices
  Vanilla exactes appliquées au MVP main.

## Vague de portages (30/11 → 01/12/2026)

### Rendu / entités
- **Laisse** : `Leashable`/`LeashFenceKnotEntity` (rupture >10, tirage >6, courbe 24 segments,
  nœud `lead_knot.png`, NBT UUID/BlockPos, attache clic droit, sons).
- **Reflet d'enchantement** : `enchanted_glint_item/entity` (blending `SRC_COLOR/ONE`,
  UV `millis·speed·8`, alpha `glintStrength` 0.75) pour items au sol, main 1ʳᵉ/3ᵉ,
  armure, projectiles ; `is_foil` (enchantements + items toujours foil).
- **Équipement** : élytre (animation Vanilla), cape, cuir teinté, têtes personnalisées,
  teintes d'items (77 œufs, potions, flèches, cartes).
- **Armor stand** : entité + NBT (`Pose`, `ArmorItems`, `HandItems`, flags), rendu
  `ArmorStandModel`, interactions `swapItem`/`getClickedSlot`, dégâts.
- **Armes/outils** : bouclier (blocage total, hémisphère avant, durabilité, hache →
  cooldown 100, ralentissement ×0.2), balayage (dégâts de zone + recul + son).
- **Cadres d'objet / tableaux** : entités monde + pose/interaction/NBT + rendu
  (31 variantes de tableaux, orientations 6 faces, cartes).
- **Projectiles** : flèches/spectrales, items lancés, boules de feu (icône
  `fire_charge`), dragon fireball, shulker bullet, wither skull, llama spit,
  fishing hook + fil, TNT, blocs tombants, orbes d'XP.
- **Bateaux / wagonnets** : 9 essences + coffres, rames animées, wagonnets
  (+ coffre/fourneau/hopper/TNT/spawner), orientation rail.
- **Blocs tombants / orbes XP** : câblage complet (chute, atterrissage, ramassage,
  11 icônes Vanilla, vélocité corrigée).
- **Piston en mouvement** : bloc déplacé interpolé (`progress`/`progressO`), tête
  longue/courte, plus de cube `moving_piston`.
- **Éclair** : entité (vie 2..8, flashs 1..3, feu, dégâts 5, sons), rendu
  `POSITION_COLOR`, `skyFlashTime`, lightmap.
- **Overlays** : feu (`fire_1`, UV miroir + `uvShrinkRatio`), longue-vue,
  bloc-dans-la-tête (`isViewBlocking`), ordre Vanilla des 8 couches ; bug de la
  passe eau corrigé.
- **Météo** : éclairage pluie/neige, éclaboussures `tickRain` (RAIN/SMOKE seulement),
  pas de flocon au sol (extension retirée).
- **Particules** : émetteurs `animateTick` (torches, feu, campfire, bougies, portail,
  lave, enchantement, note), critique, explosions, SweepAttack, dust redstone,
  particules d'item (manger), sons d'ambiance.
- **Debug F3** : F3+B hitboxes (blanc/yeux rouge/regard bleu), F3+G bordures de
  chunks, F3+2 graphe FPS.

### HUD / UI
- **Cœurs** : `HeartType` complet, secousse `health+absorption ≤ 4`, absorption,
  clignotement, régénération, rangées multiples.
- **Infobulles** : raretés, enchantements/malédictions, durabilité, incassable,
  fond/bordures 1.20.1, survol inventaire/créatif/conteneurs.
- **Nom de l'item tenu** (`renderSelectedItemName`, timer/alpha Vanilla).
- **Ateliers** : meule, métier à tisser, table de cartographie (logique + écrans).
- **Balise** : pyramide, effets, paiement, UI, faisceau (verre teinté).
- **Menu spectateur** : clic molette, molette, 1..9, géométrie 1.20.1.
- **Écran des progrès** : déjà porté ; infobulle d'onglet ajoutée.

### Monde / gameplay
- **Waterlogging** : source d'eau virtuelle, propagation, mesher.
- **RootPlacer mangrove** : racines + `RootSystem`.
- **Fossiles** : templates NBT, processors, registre 0 type non porté.
- **Cartes** : `MapItemSavedData` (16 384 couleurs, `MapColor` exacte générée depuis
  `Blocks.java`), échantillonnage, NBT gzip, persistance `data/map_*.dat`, table.
- **Sommeil** : conditions Vanilla, saut de nuit, caméra couchée, fondu, réveil.
- **Bordure du monde** : modèle interpolé, `/worldborder`, rendu `forcefield.png`.
- **Commandes** : `/xp`, `/enchant`, `/title`, `/playsound`, `/execute`
  (as/at/positioned/rotated/facing/align/anchored/run/if/unless/store score),
  `/particle`, `/tag`, `/data get`.

### Police
- Correctif shader (mapping UV exact hors tiling) + glyphes pleine cellule 8 px.

## Vague de portages (02/12/2026)

- **Montures** : attache/détache (cheval, bateau, wagonnet), `controlBoat` exact,
  `getRiddenInput`/`tickRidden`/saut chargé (`onPlayerJump`), offsets
  `positionRider`, caméra sur la monture, inventaire cheval 2+15 slots
  (`horse.png`).
- **Dragon de l'End** : `EndCrystal` (AABB 2×2, explosion 6, dégâts de tête,
  soin du dragon), `DragonFight` (10 piliers, `setDragonKilled`, œuf/portail/
  passerelle, `tryRespawn` 4 cristaux, `DragonRespawnAnimation` 100/10×40/100,
  XP 12 000 puis 500), rendu cristal + faisceau 8 pans.
- **Cartes en main/décorations** : `MapItemDecorations`/`map_icons.png` (UV,
  rotation 0..15, échelle 4×), contenu 128×128 + damier en main 1ʳᵉ personne
  (texture dynamique), marqueurs bannières/cadres NBT (`banners`/`frames`),
  `tickCarriedBy`/`tickFramedBy`.
- **Commandes** : `/advancement`, `/loot`, `/place` (feature/structure/jigsaw/
  template), `/setworldspawn`, `/spawnpoint`, `/difficulty`, `/forceload`.

## Vague de portages (02/12/2026, suite)

- **Dragon** : persistance `dimensions/end/entities.json` (`dragon_killed`,
  `previously_killed`, UUID, passerelles, portail, cristaux, piliers, étape de
  respawn), scan `needs_state_scanning`, lecture `Data.DragonFight` Java.
- **Montures** : persistance `Tame`/`Owner`/`SaddleItem`/`ArmorItem`/`ChestedHorse`/
  `Items` 2..16, bateau-coffre 27 slots, touche E (cheval, bateau-coffre,
  wagonnet de stockage).
- **Bannières** : `ItemMeta.patterns`, NBT `BlockEntityTag.Patterns`, block
  entity, rendu couche par couche, métier à tisser qui persiste, tooltip.
- **Conduit** : `ConduitState` (3×3×3/5×5×5, 42 blocs), Conduit Power 260 ticks
  portée 32..96, `updateHunt`/`updateDestroyTarget` (4 dégâts / 40 ticks),
  sons, rendu piloté par `active_rotation`/`tick_count`.

## Vague de portages (03/12/2026)

- **Capteur sculk** : `GameEvent` complet (fréquences 1..15), vibrations rayon 8,
  occlusion laine/tapis, `IGNORE_VIBRATIONS_SNEAKING`, phases active 30 / cooldown
  10 ticks, sortie analogique, signal fort vers le haut, particule `vibration`,
  sons `block.sculk_sensor.*`.
- **Raid** : capitaine unique par vague, bannière funeste (8 motifs + HideFlags 32),
  drop garanti, Bad Omen (durée 120 000, niveau `ampl.+1`, clamp 5), déclenchement
  du raid, 6 % de chefs en spawn naturel.
- **Rendu main** : icônes arbalète/arc selon l'état (`pulling_0/1/2`, `arrow`,
  `firework`), trident 3D `TridentModel` en 1ʳᵉ/3ᵉ personne, animation d'activation
  du totem (`displayItemActivation`, 40 ticks).
- **Bouclier décoré** : recette bannière + bouclier, NBT `BlockEntityTag.Base` +
  `Patterns`, couches de motifs en 1ʳᵉ/3ᵉ personne, clé d'atlas `shield/` corrigée.

## Audit anti-invention (03/12/2026)

Audit exhaustif des 4 zones contre `mcp_reborn`, corrections des valeurs inventées :

- **render** : overlay lave supprimé (inexistant en 1.20.1), portail/poudre de neige
  (alpha fixe inventé) retirés, couche générique d'animations et proportions de
  bébé inventées supprimées, teintes d'armure par matériau → blanc, cristal de
  l'End (géométrie exacte), particules (tirages réels), laisse (2ᵉ passe inversée),
  flash TNT (alpha 63/255), teintes herbe/sapin/bouleau, panorama
  (`spin += partial·0.1`), F3 graphe = F3+Alt maintenus.
- **world/redstone** : `rendered_on_frame` des cartes, `updateColor`/force de
  colonne, hauteur de teinte d'eau, borne de portée balise, `arrival_ticks`
  sculk `floor`, friction wagonnet `0.997/0.96`, scan du bloc de structure.
- **app/entités/physique** : Wither 220 ticks / portée 20 / crânes 40+rand(20),
  dragon fireball sans dégât direct, recul `knockback(0.4)` exact, déspawn bloc
  tombant, tableaux `PLACEABLE`, amplifier Wither.
- **commandes/UI/données** : couleurs de bordure d'infobulle, `HideFlags`, XP
  jaune/`0`, durées d'effet `MM:SS`, icônes d'effets en deux lignes, ordre HUD,
  modes `/advancement`, `dust` rouge inventé, `count=0`, `/data get` flottants,
  XP de meule `minCost`, pénalité d'enclume `RepairCost`, effets de nourriture,
  `DyeColor` hors bornes, statistiques (seuils/unités/séparateurs), titres de
  conteneurs, pitch audio ±10 % supprimé.

Écarts restants : **non portés** (listés dans les rapports), pas des inventions.

## Vague de portages (04/12/2026)

- **Animations** : par famille (`setupAnim` réels : poulet, mouton, loup, creeper,
  shulker), proportions de bébé par famille (`AgeableListModel`), mort/dégâts des
  mobs (`hurtTime`/`deathTime`, bascule `sqrt(t)·90°`), vol en élytre.
- **Rendu** : overlays portail (`f⁴·0.8+0.2`), poudre de neige (`min(ticks,140)/140`),
  citrouille ; bouclier `ShieldModel` 3D (plaque 12×22×1 + poignée, motifs sur la
  plaque) ; cuir teinté `display.color` ; F3+Alt pour le graphe FPS.
- **Entités/blocs** : souffle du dragon + `AreaEffectCloud` (HARM I/II), capitaine
  de raid/bannière funeste, raids par difficulté, échanges villageois (13×5 +
  marchand errant), enchantement réel (coûts/tirages/RNG LCG), bloc de structure
  (capture NBT + redstone), sculk shrieker/Warden + persistance capteur,
  moment de mort du dragon persisté.
- **Monde** : fluides (`getFlow`, poussée, UV animées, drops/fizz), physique bateau
  (`floatBoat`) et TNT wagonnet (`4+rand·1.5·min(v,5)`), collision de bordure,
  cartes (waterlogged, clés de cadre, verrou), bébé/cuir.
- **UI/commandes** : `/execute positioned over`, `/data` storage, `/clear` complet,
  `/tag` 1024, infobulles avancées F3+H.

### Compléments (04/12/2026)
- **Élytre** : `isFallFlying` exact (portance, piqué, alignement, `0.99/0.98`),
  démarrage/arrêt Vanilla, usure 1/s, `flyIntoWall`, pose 0,6×0,6.
- **Raids** : tableaux `RaiderType` exacts, 3/5/7 vagues + bonus, cavaliers,
  positions Java, barre de boss, Héros, Bad Omen, `disableRaids`.
- **F3+H** : `advancedItemTooltips` persisté, Durability/ID/NBT.
- **Mobs** : `hurtTime`/`deathTime`, bascule `sqrt(t)·90°`, butin une fois.

### Derniers compléments (04/12/2026)
- **Élytre (rendu)** : `PlayerRenderData.fall_flying/fall_fly_ticks/delta_movement`,
  pose `HumanoidModel` de vol, inclinaison `setupRotations`, ailes déployées
  seulement en vol.
- **Cadres** : métadonnées d'item conservées (`tag`), reflet d'enchantement sur
  l'item du cadre (cartes exclues).
- **Table d'enchantement** : `EnchantmentNames` (62 mots, police SGA
  `ascii_sga.png`), nom aléatoire tronqué, infobulle `container.enchant.clue`
  + coûts lapis/niveaux, couleurs Vanilla.

## Vague de portages (05/12/2026)

- **Export/import Java** : bateaux-coffres, wagonnets, `tag` des slots cheval,
  cadres vidés, `listener` sculk, NBT block entities complets.
- **End** : portail/passerelle exacts (2 quads Y, shader 15/16 couches,
  couleurs Vanilla, masque de faces) ; faisceau inventé supprimé.
- **Villageois** : `GossipContainer` (types/poids/décroissance/partage, NBT,
  prix) ; guérison zombie (3600–6000 ticks, lits/barreaux, potins, NBT).
- **UI** : Social Interactions complet ; UI cheval/stockage.
- **Rendu** : block entities (conduit billboard, shulker box, livre, cloche).
- **Gameplay** : feux d'artifice ; déclencheurs de progrès automatiques.
- **Outillage** : `run_game.sh` (--build/--save, variables MC_*).

### Compléments (05/12/2026)
- **Villageois** : `Offers` NBT réel (parse/écrit, montée incrémentale, zombie),
  `GossipContainer`, guérison zombie.
- **Progrès** : critères automatiques (`inventory_changed`, `consume_item`,
  `player_killed_entity`, `placed_block`, `enter_block`, `location`, `tick`,
  `impossible`), requirements/parents, toasts + chat.
- **Potions** : jetables/persistantes (`ThrownPotion`, zone 4, durée selon
  distance, instantanés, eau, morts-vivants, nuage), NBT/couleur complets.
- **Balise** : faisceau multi-sections (verres empilés, `+1024`, raccords).
- **Sons** : pluie (`rainSoundTime`), grottes (`mood_sound`), sous-marin
  (fondu 40 ticks), sans cumul de boucles.
- **Feux d'artifice** : NBT, vol, explosion/dégâts/particules, boost élytre.
- **Social Interactions** complet, UI cheval/stockage, block entities exacts.

## Vague de portages (05/12/2026, suite)

- **Progrès** : prédicats complets (Item/Location/State/Entity), `recipe_unlocked`,
  `placed_block` any_of/all_of, dimension ; les advancements réels se déclenchent.
- **Warden** : états Vanilla (134/100/84/84/60), colère (`CALM/40/80/150`),
  vibrations (+35/+10), sonic boom (10, recul 2.5), mêlée 30, sons, journal.
- **Enderman** : téléportations (aléatoire/cible/fuite), colère/creepy, bloc porté,
  eau/soleil, sons/particules ; **Piglin** : troc table exacte, colère/armure d'or,
  bébés, danse de victoire, sons.
- **Commandes** : `/execute in <dimension>`, `on vehicle/passengers/controller/leasher`.

## Vague de portages (06/12/2026)

- **Darkness** : effet 260 ticks (`FactorData` 22), brouillard `lerp(f,far,15)`,
  couleur `(1−f)²`, lightmap `f3/f4`, Warden rayon 20 / hurleur 40.
- **Illagers** : Evoker (crocs 16/couronne, 3 Vex, WOLOLO), Vex (vol/famine),
  Witch (potions/boisson), Ravager (charge/stun/rugissement), `EvokerFangs`.
- **Mobs** : Creeper chargé (rayon ×2, NBT, couche), Phantom (CIRCLE/SWOOP,
  taille, brûlure), Abeille (nectar/ruche/miel/colère/piqûre), Enderman, Piglin.
- **Pêche** : attente `nextInt(100,600)−Lure·100`, eau libre, catégories
  fish/junk/treasure, Luck, butin réel avec métadonnées, sons, persistance.
- **Warden** : états, colère, vibrations, sonic boom.

### Compléments (07/12/2026)
- **Warden (rendu)** : lecteur de keyframes (linéaire/Catmull-Rom), 5 animations
  `WardenAnimation` (298 keyframes), tentacules, câblage état → rendu.
- **Cadres** : persistance native du `tag` d'item (`item_raw`).
- **Java** : bannières et blocs de structure réellement instanciés (motifs,
  mode/enum majuscules, champs inconnus préservés).
- **Golem de fer** : dégâts 7,5–21,5, ciblage monstres/colère, réparation 25,
  offre de fleur 400, golem de village, NBT.
