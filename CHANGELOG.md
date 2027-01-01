## [Unreleased]

### Correctifs bébés + kelp (captures du 01/01)
- **Bébés enfoncés dans le sol** : suppression de l'échelle globale 0.5
  inventée (Vanilla n'a pas de scale bébé global pour les `AgeableListModel` ;
  seule `T(0,-1.501,0)` est appliquée après `S(-1,-1,1)` et `renderer.scale`).
  Les groupes `AgeableListModel`/`AgeableHierarchicalModel`/`Camel`/`Rabbit`/
  `Llama` appliquent désormais leurs `S(cible)·T(offset)` exacts ;
  `Villager`/`Strider` gardent leur `scale(0.5)` de renderer ; `renders_as_baby`
  respecte `isBaby()` (Giant/Slime/Parrot/Frog exclus) ; équipement/élytre
  bébé suivent la même transformation ; tests de bornes pieds/tête pour
  mouton, vache, cochon, poulet, tortue, villageois, zombie, chameau, sniffer.
- **Kelp sous l'eau** : `KelpBlock`/`KelpPlantBlock` (comme `Seagrass`) sont des
  `LiquidBlockContainer` toujours source d'eau ; le moteur ne les considérait
  pas comme eau → faces d'eau translucides dessinées contre les colonnes de
  kelp (voiles bleus). `world::fluid` les traite comme source d'eau
  (`FLAG_WATER_CONTAINER`) et le mesher fluide utilise la texture du fluide
  hôte ; kelp/kelp_plant = `Cutout`, atlas 16×16 animé 20 frames (frametime 2).
- **Icône item kelp** : vérifiée (`minecraft_textures_item_kelp`, 16×16,
  distincte de `block/kelp.png`) + tests de non-régression.

### Rendu/entités : particules `EXPLOSION` de `EnderDragon.checkWalls` (`levelEvent 2008`)
- **`app/mobs.rs`** : `dragon_check_walls` retourne la position tirée par
  `EnderDragon.checkWalls` (l. 452-454 : `minX + nextInt(maxX - minX + 1)`,
  idem Y/Z, uniquement si au moins un bloc a été détruit sous `mobGriefing`) ;
  le tick des boss publie ces positions et émet `ParticleKind::Explosion`
  (`ParticleTypes.EXPLOSION` → `ExplodeParticle`, `LevelRenderer.levelEvent`
  2008 : particule à `(x + 0.5, y + 0.5, z + 0.5)`, vitesse nulle), au lieu
  d'ignorer l'événement.
- **Tests** : `app::mobs::tests::dragon_check_walls_tags_and_griefing` vérifie
  la position de l'événement (`Some((2, 100, 2))` pour le bloc de pierre cassé,
  `None` sans casse) ; suites `dragon_death*` (4 passés).

### Rendu/entités : passes de mort de l'Ender Dragon (`EnderDragonRenderer.render`)
- **`render/entity/mod.rs`** : `dragonDeathTime > 0` remplace le corps par les
  deux passes Vanilla (`EnderDragonRenderer.java:44-67`) :
  `RenderType.dragonExplosionAlpha` (`dragon_exploding.png`, texture blanche,
  alpha `dragonDeathTime / 200`, shader `entity_alpha` : `discard` si
  `texel.a < vertexColor.a`) puis `DECAL` (`RenderType.entityDecal`, texture
  `dragon.png`, `depth_compare == Equal`, mélange alpha) avant la couche
  d'yeux. L'overlay rouge du corps suit `hurtTime > 0` (entier) et non plus
  `deathTime > 0`, comme `EnderDragonRenderer.render` (`flag = hurtTime > 0`).
- **`render/entity/entity_alpha.wgsl` + `entity_decal.wgsl`** et pipelines
  `entity_alpha_pipeline` / `entity_decal_pipeline` (mélange alpha, sans
  culling, profondeur `LessEqual`/`Equal`) ; drapeaux `explosion`/`decal`
  dans `EntityLayer`/`EntityTextureBatch`.
- **`render/entity/models/ender_dragon.rs`** : `build_death_lightning` porte
  `RenderType.lightning()` de `EnderDragonRenderer.render` (l. 81-110) :
  `f5 = (dragonDeathTime + partialTick) / 200`, `f7`, boucle
  `i < (f5 + f5²) / 2 × 60`, six rotations `RandomSource.create(432L)`,
  longueurs `f3`/`f4`, 3 triangles par rayon, couleurs `(255,255,255,j)` et
  `(255,0,255,0)`.
- **`render/lightning.rs` + `render/mod.rs` + `render/passes.rs`** : le
  `LightningRenderer` accepte les sommets de rayons de dragon
  (`set_dragon_death_rays`) et les dessine avec le même mélange additif
  `SRC_ALPHA / ONE`, en toutes dimensions (l'End).
- **`entity/boss.rs` + `render/entity/animation.rs` + `app/frame.rs`** :
  `DragonRenderState` porte `death_time` (`EnderDragon::death_ticks()`),
  `hurt_overlay` (`mob.hurt_time > 0`) et `partial_tick` ; `app/frame.rs`
  publie les rayons de mort des dragons visibles.
- **Tests** : `ender_dragon::tests::passes_de_mort_exploding_decal_et_yeux`,
  `rayons_de_mort_lightning_fideles_a_enderdragonrenderer` ; suite
  `render::entity::models::ender_dragon::tests` (7 passés),
  `render::entity::tests` (35 passés, 2 ignorés), `render::lightning` (3),
  `shader_validation::tous_les_shaders_wgsl_compilent` et
  `render::` (950 passés, 1 test parallèle connu-flaky repassé seul).


### Moteur/redstone : déduplication O(1) des cellules de déclencheurs d'entités (×7,6)
- **`redstone/mod.rs`** : `process_entity_triggers` remplace le
  `positions.contains(&(x, y, z))` quadratique par un `PosSet`
  (`HashSet` à hachage rapide du monde) tout en conservant le `Vec` dans
  l'ordre exact de première apparition (les `entityInside` de plaques/fils
  planifient des ticks dans cet ordre). Cas visé : beaucoup d'entités
  partageant les mêmes cellules (fermes à mobs, villages) → auparavant
  O(entités × cellules × positions uniques).
- **Mesure reproductible** (`bench_process_entity_triggers_dedup`, `#[ignore]`) :
  4 000 entités serrées sur une grille de 20×20 cellules —
  **1,528 ms → 0,200 ms par appel (×7,6)**. Commande :
  `cargo test --bin minecraft_rs --profile test bench_process_entity_triggers_dedup -- --ignored --nocapture --test-threads=1`.
- **Tests** : `redstone::tests::process_entity_triggers_declenche_plaques_et_fils`
  et suite `redstone::tests` ciblée.


### Rendu/particules : gouttes d'eau/lave sous plafond (`ClientLevel.trySpawnDripParticles`)
- **`render/particles_ambient.rs`** : `doAnimateTick` porte désormais la
  logique de gouttes de fluide de `ClientLevel` (l. 382-391) et
  `trySpawnDripParticles` (l. 416-445) : pour tout état portant un fluide
  (`water`/`lava`/`waterlogged=true`), tirage `nextInt(10) == 0`,
  `Fluid.getDripParticle()` (`DrippingWater`/`DrippingLava`), test
  `blockstate.isFaceSturdy(DOWN)` (forme de collision, `is_face_full`), puis
  les trois branches Vanilla : forme du bloc dessous `maxY < 1` (goutte sous
  le bloc si face inférieure pleine), forme `maxY >= 1` non `#impermeable`
  (verre/verre teinté, `VanillaBlockTagsProvider` l.68) avec `minY > 0`
  (goutte à `y + minY − 0.05`) ou `minY == 0` et bloc en dessous vide sans
  fluide (goutte à `y − 0.05`), position `Mth.lerp(nextDouble, min, max)`
  dans la boîte de collision (`spawnParticle`/`spawnFluidParticle`).
- **`render/particles.rs`** : nouveau `ParticleKind::DrippingLava`
  (`ParticleTypes.DRIPPING_LAVA`, `DripParticle.createLavaHangParticle` :
  `CoolingDripHangParticle` `Fluids.LAVA` → enfant `FallingLava`, même
  refroidissement `gCol = 16/(40-life+16)`, `bCol = 4/(40-life+8)`, durée 40,
  gravité `0.06 × 0.02`, sprite `drip_hang`).
- **`command/commands.rs`** : `/particle dripping_lava` résout désormais vers
  `DrippingLava` (et non plus `DrippingDripstoneLava`).
- **Écart documenté** : les deux tirages `ClientLevel.random` de Vanilla
  (probabilité 1/10 et position) consomment le RNG d'ambiance déterministe du
  moteur, comme le reste du balayage `animateTick`.
- **Tests** : `gouttes_sous_plafond_lave_eau_et_verre_impermeable` (lave sous
  plafond de pierre d'un bloc, dalle basse waterloggée, verre imperméable) ;
  `gouttes_suspendues_relachent_leur_enfant_tombant` étendu à
  `DrippingLava → FallingLava` ; suite
  `render::particles_ambient::tests` (34 passés, 2 ignorés),
  `render::particles::tests::gouttes*` et `command::commands::tests::particle_kind_couvre*`
  vertes.


### Rendu/entités : animation complète de l'Ender Dragon (`DragonModel.renderToBuffer`)
- **`render/entity/models/ender_dragon.rs`** : portage de
  `EnderDragonRenderer.render` (l. 42-50) et `DragonModel.renderToBuffer`
  (l. 247-336, 1.20.1) — transformation monde `T(pos) ·
  Ry(−latency(7)[0]) · Rx((latency(5)[1] − latency(10)[1])×10°) · T(0,0,1) ·
  S(−1,−1,1) · T(0,−1,501,0)`, battement interpolé
  `Mth.lerp(partial, oFlapTime, flapTime)`, mâchoire, 5 segments de cou, tête,
  corps (roulis `−f6×1,5°`), ailes/ailerons, pattes avant/arrière
  (`renderSide`) et 12 segments de queue, soit **65 cubes** émis (au lieu de
  la pose de repos statique 33 cubes), dans l'ordre exact de Java.
- **`entity/boss.rs`** : `EnderDragon` maintient `positions[64][2]` /
  `posPointer` comme `aiStep` (historique `[yRot, y]` enregistré avant le
  déplacement, remplissage initial au premier tick, gel à la mort), et porte
  `getLatencyPos(offset, partialTick)`, `getHeadPartYOffset` (vol, phases
  assises, `Landing`/`Takeoff` via la distance au podium) et `render_samples`
  (24 échantillons de latency + 6 offsets de tête + lerp du battement).
- **`render/entity/mod.rs` + `animation.rs` + `app/frame.rs`** : l'état
  d'animation porte les échantillons du dragon ; le rendu utilise la
  transformée propre d'`EnderDragonRenderer` (pas de bascule de mort
  `LivingEntityRenderer`), la couche d'yeux émissive `dragon_eyes.png`
  (`RenderType.eyes`) et les échantillons du runtime `EnderDragon` lié au mob
  à chaque frame ; `render_with_root_pose` permet de réutiliser les parties
  (`neck`, `head`) avec pivots/rotations surchargés. Les échantillons du
  dragon vivent dans `EntityVisualData::dragon: Option<Box<DragonRenderState>>`
  (hors `EntityAnimationState`) pour ne pas faire grossir les copies par entité
  ni la pile d'`App` dans les tests.
- **Écarts restants documentés** : les passes `dragon_exploding.png` (alpha
  `dragonDeathTime / 200`) et `DECAL` de la mort, ainsi que les éclairs de
  mort `RenderType.lightning()`, ne sont pas encore émises ; le podium de
  `getHeadPartYOffset` utilise le `Vec3` `BossContext::podium` (écart ≤ 0,5
  bloc en y par rapport à `BlockPos.distToCenterSqr`).
- **Tests** : `ender_dragon::tests` (65 cubes, animation ailes/cou/queue,
  transformée monde) ; `entity::boss::tests` (latency/wrap/mort, head offset
  par phase, échantillons par tick) ; suites `render::entity::tests`,
  `entity::boss::tests`, `render::` (948 tests) et filtre `boss` (92 tests)
  vertes.

### Gameplay/créatif : barres d'action sauvegardées (`hotbar.nbt`, onglet Saved Hotbars)
- **`container/creative_hotbars.rs`** (nouveau) : portage de `HotbarManager` /
  `Hotbar` / `CreativeModeInventoryScreen.handleHotbarLoadOrSave` (1.20.1) —
  9 groupes de 9 piles + `ItemMeta`, lecture/écriture NBT `hotbar.nbt` à côté
  d'`options.txt` (`DataVersion: 3465`, clés `"0"`..`"8"` en listes de 9
  compounds `ItemStack.save`, conversion bloc/item fidèle au registre),
  `inventory.hotbarInfo` / `inventory.hotbarSaved` formatés avec les touches
  liées (`key.saveToolbarActivator` / `key.loadToolbarActivator` /
  `key.hotbar.<n>`).
- **`container/creative.rs` + `ui/creative.rs` + `app/containers.rs`** :
  l'onglet **Saved Hotbars** affiche les 9 groupes (9 lignes, défilement
  Vanilla) ; un groupe vide montre le papier verrouillé `CustomCreativeLock`
  (`mayPickup` faux, nom « Save hotbar with … ») en diagonale ; les piles
  sauvegardées sont prélevables avec leur quantité et leurs métadonnées
  (enchantements, nom…), shift/molette donnent la pile maximale, clic sur
  case vide vide/réduit le curseur comme `slotClicked`.
- **`app/frame.rs` + `app/containers.rs` + `input.rs`** : en jeu créatif hors
  écran, `key.hotbar.<n>` avec `Ctrl`/`X` maintenu exécute
  `handleHotbarLoadOrSave` (chargement dans les 9 slots de la barre ou
  sauvegarde + message d'action bar 60 ticks) ; sans modificateur, sélection
  simple du slot. `HotbarManager` est chargé une fois avec `options.txt`
  (`app/settings.rs`, `main.rs`), et encadré (`Box`) pour ne pas alourdir
  `App` sur la pile des tests.
- **Écarts documentés** : `DataVersion` non migré (`DataFixer` absent),
  `isItemEnabled` toujours vrai (pas de `FeatureFlagSet`), pas de synthèse
  vocale ni de `broadcastChanges` réseau (mono-joueur).
- **Tests** : `container::creative_hotbars::tests` (NBT aller-retour Vanilla,
  persistance fichier, messages) ; `saved_hotbars_onglet_puis_sauvegarde_et_chargement`
  (onglet, papier verrouillé, `C+1`/`X+1`, sélection sans modificateur) ;
  filtre `creative` (41 tests) et `app::containers::tests` (109 tests) verts.

### Moteur/biomes : lecture des surcharges `/fillbiome` sans verrou de chunk (×1,47)
- **`world/chunk.rs` + `world/world.rs`** : compteur atomique global des
  `Chunk` vivants portant au moins une surcharge de biome
  (`BIOME_OVERRIDE_CHUNKS`, maintenu par `Chunk::set_biome_override_local` et
  `Drop for Chunk`) ; `World::biome_override_at_quart` sort immédiatement
  `None` sans hacher ni verrouiller le chunk quand aucune surcharge n'existe
  (cas courant : `biome_id_at` / `biome_id_at_quart` appelés des centaines de
  fois par tick par les particules d'ambiance, la météo, les mobs et le
  rendu). Dès qu'un chunk porte une surcharge (`/fillbiome`, tests), le
  chemin verrouillé historique reste utilisé, résultat identique.
- **Mesure reproductible** (`bench_animate_tick_tick_complet`, `#[ignore]`) :
  balayage `ClientLevel.animateTick` complet (1 334 positions, 200 ticks,
  3×3 chunks) — **0,109 ms/tick → 0,074 ms/tick (×1,47)**. Commande :
  `cargo test --bin minecraft_rs --profile test bench_animate_tick_tick_complet -- --ignored --nocapture --test-threads=1`.
- **Tests** : suites `world::chunk::tests` (16 passés, 1 ignoré),
  `render::particles_ambient::tests` (33 passés, 2 ignorés), `fillbiome`
  (`fillbiome_pose_filtre_et_erreurs`,
  `surcharge_fillbiome_change_la_teinte_du_mesher`) vertes.

### Moteur/blocs : table dense du random tick monde (feu, feuilles, herbe, cultures…)
- **`world/block/mod.rs`** : la chaîne de prédicats de `random_tick_world`
  (`crops::is_stem_block`, `fire`, `lava`, `leaves`, `copper`, `redstone_ore`,
  `environment`, `frosted_ice`, `sapling`, `amethyst`, `dripstone`, `growth`,
  `mushroom`, `pitcher`, `chorus`, `turtle_egg`, `portal`) est précalculée une
  fois en table dense `bloc → WorldRandomTickKind` (octet par bloc, priorité
  exacte de l'ancienne chaîne conservée) ; `random_tick_world` lit un octet au
  lieu de relire le nom du bloc dans jusqu'à seize prédicats par random tick.
  Le cas `portal` reste exact : `portal::is_portal_state(state)` ne dépend que
  du bloc.
- **Mesure reproductible** (`bench_dispatch_random_tick_world`, `#[ignore]`) :
  200 000 classements de blocs représentatifs — chaîne de prédicats
  **4,484 ms → table dense 0,340 ms (×13,2)**. Commande :
  `cargo test --bin minecraft_rs --profile test bench_dispatch_random_tick_world -- --ignored --nocapture --test-threads=1`.
- **Tests** : `table_random_tick_world_equivalente_a_la_chaine` (égalité sur
  tous les blocs du registre) ; suites `world::tick::tests` (27 passés,
  6 ignorés) et `world::block::tests` (10 passés, 3 ignorés) vertes.

### Moteur/IA : passes sociales villageoises indexées (`villager_social_tick`, potins)
- **`entity/villager.rs`** : `villager_social_tick` et `villager_breeding_tick`
  précalculent une seule fois par tick la liste croissante des indices
  villageois (`villager_indices`), des chats (`cat_indices`) et la première
  occurrence des UID (`first_uid_indices`) au lieu de rebalayer tous les mobs
  pour chaque villageois : `YieldJobSite`, `TradeWithVillager`, `RunOne`
  (`nearest_visible_type`, partenaire de reproduction), `SocializeAtBell`,
  validation d'`INTERACTION_TARGET` / `EntityTracker`, `PlayTag` et recherche
  du partenaire de `VillagerMakeLove` ne parcourent que les candidats
  pertinents, dans l'ordre croissant d'origine (mêmes paires, mêmes tirages
  RNG). `tick_baby_play` sort immédiatement quand aucun villageois n'a
  d'activité `Play` (cas courant d'un village sans bébé), évitant les
  allocations `uids`/`targets`/`positions`/`visible` sur tous les mobs.
- **`app/mobs.rs`** : `share_villager_gossip` (1 Hz) ne compare plus que les
  paires de villageois (indices croissants, même ordre `(i, j)` et même RNG).
- **Mesure reproductible** (`bench_passes_sociales_index_villageois`,
  `#[ignore]`) : 48 villageois + 2 048 zombies — balayage des paires
  `TradeWithVillager` **0,0554 ms → 0,0027 ms (×20,5)** ; passe sociale
  complète `villager_social_tick` **0,0540 ms/tick**. Commande :
  `cargo test --bin minecraft_rs --profile test bench_passes_sociales_index_villageois -- --ignored --nocapture --test-threads=1`.
- **Tests** : `passe_sociale_independante_des_non_villageois` (mêmes décisions
  et même consommation RNG avec ou sans foule de zombies) ; suite
  `entity::villager::tests` (65 passés, 1 ignoré).

### Tests : référence du mesher mise à jour (croix sans faces arrière dupliquées)
- **`world/world.rs`** : `reference_chunk_vertex_counts_stable` attendait encore
  `cutout_v=52` (avant `a45633e`, qui a supprimé les faces arrière dupliquées des
  croix Vanilla déjà double-face) ; la référence est mise à jour vers les valeurs
  réelles du mesher actuel (`cutout_v=36`, `cutout_i=54`, `cutout_tris=18`,
  `total_v=248`, `total_tris=124`, `byte_size=248×16 + 372×4`) ; `quad_count`
  reste 31 (les modèles de croix ne passent pas par le compteur greedy).
- **Tests** : `reference_chunk_vertex_counts_stable` et
  `reference_chunk_counts_are_coherent` verts ; suite `world::` (1 644 passés,
  96 ignorés) vérifiée après correctif.

### Moteur/tick : blocs de commande resynchronisés sur édition et index `repeating` trié
- **`world/command_block.rs`** : `CommandBlockRegistry` maintient un index trié
  `BTreeSet<Pos>` des seuls blocs `Repeating` (mis à jour par `register`,
  `unregister`, `clear` et `apply_edit`) ; `due_executions` parcourt cet index
  au lieu de balayer tous les blocs de commande et de trier une liste à chaque
  tick, avec l'ordre `(x, y, z)` identique à l'ancien tri.
- **`world/world.rs` + `world/tick.rs`** : `World::command_blocks_dirty`
  (initialement vrai) est levé par `set_state_world_no_update` dès qu'une
  édition touche un bloc de commande (pose/retrait, variante, `facing`,
  `conditional`) ; `tick_command_blocks` ne resynchronise le registre sur les
  états des chunks que lorsque ce drapeau est vrai, au lieu de relire l'état de
  tous les blocs de commande enregistrés à chaque tick (O(N) verrous de chunk
  par tick).
- **Mesure reproductible** (`bench_tick_command_blocks`, `#[ignore]`) : 400
  blocs de commande dans 3 chunks chargés, 2 000 ticks sans édition — ancien
  balayage **0,0102 ms/tick → 0,0002 ms/tick (×63,5)**. Commande :
  `cargo test --bin minecraft_rs --profile test bench_tick_command_blocks --
  --ignored --nocapture --test-threads=1`.
- **Tests** : `index_repeating_suit_register_edit_et_unregister`,
  `tick_command_blocks_ne_resynchronise_que_sur_edition` ; suites
  `world::command_block::tests` (10) et `world::tick::tests` (27) vertes.

### Moteur/météo : index des chunks à chaudron pour la précipitation
- **`world/world.rs`** : nouveaux ensembles `cauldron_chunks` /
  `cauldron_chunks_scanned` (comme `portal_chunks`) alimentés à l'insertion
  d'un chunk (`note_chunk_portals`, qui lit désormais aussi le cache
  `cauldron_positions` du chunk), à la pose d'un chaudron
  (`set_state_world_no_update`), et purgés au déchargement.
- **`world/block/mod.rs`** : `precipitation_tick` ne verrouille plus chaque
  chunk du carré de simulation à chaque tick de pluie : il filtre par l'index
  `cauldron_chunks`, découvre une seule fois les chunks insérés directement
  (`cauldron_chunks_scanned`) et retire un chunk dont la liste de chaudrons
  devient vide. Ordre des clés et tirages RNG inchangés.
- **Mesures reproductibles** (`#[ignore]`, `--ignored --nocapture
  --test-threads=1`) : `bench_precipitation_index_chaudrons` — 961 chunks
  simulés, 1 chaudron, 500 ticks : verrouillage par chunk **0,0119 ms/tick →
  index + traitement 0,0066 ms/tick (×1,8)** ; `bench_meteo_simulation_carre`
  — 65×65 chunks, carré de simulation 289 chunks : **0,006 ms/tick** contre
  **0,211 ms/tick** en balayant tous les chunks (×37,9).
- **Tests** : `index_chaudrons_suit_pose_insertion_et_retrait` ; suite
  `world::block::environment::tests` (25 passés, 6 ignorés) verte.

### Rendu/entités : mémoire `LerpingModel` de l'axolotl et œil du gardien fidèles à Java
- **`entity/mob.rs` + `render/entity/models/axolotl.rs` + `render/entity/models/mod.rs`** :
  la mémoire cliente `LerpingModel.getModelRotationValues()` de l'axolotl
  (`AxolotlModel.setupAnim` l.77-101, `saveAnimationValues` l.106-119) est
  désormais portée par `Mob::axolotl_render_values` (non persistée, comme côté
  client) et exposée dans `EntityAnimationState::axolotl_rotation_values` ; le
  helper `axolotl_save_rotation_values(data, animation)` calcule les rotations
  finales de la frame (`AnimParams` + machine à états du modèle).
- **`app/frame.rs`** : à chaque frame rendue, la mémoire de l'axolotl est
  avancée pour chaque instance visible (mêmes entités cullées que Vanilla, qui
  n'appelle le renderer que pour les entités rendues) via
  `axolotl_save_rotation_values`, puis réutilisée à la frame suivante (lerps
  0,05/0,1/0,2, `wrapDegrees`, pattes miroir, branchies, queue).
- **`entity/mob.rs`** : nouvel helper `guardian_eye_offsets_towards` portant
  exactement `GuardianModel.setupAnim` l.82-116 et `Entity.calculateViewVector`
  l.1472-1480 — le vecteur de vue tronqué à l'horizontale conserve désormais
  le facteur `cos(xRot)` du tangage (`view = (cos(yaw)·cos(pitch),
  sin(yaw)·cos(pitch))`, absent auparavant). `update_guardian_eye_for_camera`
  complète l'œil avec la caméra joueur (`Minecraft.getCameraEntity()` =
  `player.eye_position()`) quand `hasActiveAttackTarget()` est faux ; une cible
  d'attaque active (`look_target`) prime toujours, comme Vanilla.
- **En-têtes** mis à jour (`render/entity/animation.rs`,
  `render/entity/models/axolotl.rs`).
- **Tests** : `memoire_rotations_axolotl_portee_par_le_mob`,
  `oeil_du_gardien_suit_la_camera_et_le_tangage`,
  `render::entity::models::axolotl::tests::helper_rendu_sauvegarde_la_memoire_axolotl` ;
  suites ciblées `axolotl` (17), `render_visuals_*` (4),
  `models::guardian` (4), `models::axolotl` (11) vertes.

### Gameplay/blocs : glissement sur le miel des entités non vivantes (bateaux, wagonnets, TNT, objets, orbes, blocs tombants)
- **`world/block/environment.rs`** : nouveau `entity_inside_honey_slide` —
  équivalent `Entity.checkInsideBlocks` → `HoneyBlock.entityInside` pour une
  entité quelconque : balayage de l'AABB avec l'epsilon `1e-7`, test
  `isSlidingDown` sur chaque cellule `honey_block`, puis `doSlideMovement`
  (`vy = -0.05`, horizontales réduites par `-0.05 / vy` si `vy < -0.13`,
  `fallDistance` remise à 0). En-tête d'écarts mis à jour (projectiles
  toujours non portés).
- **`world/vehicle.rs`** : `VehicleEvent::HoneySlide { position, sound,
  particles }` et `Boat::apply_honey_slide` / `Minecart::apply_honey_slide` :
  `maybeDoSlideEffects` avec les deux tirages `nextInt(5)` (son
  `block.honey_block.slide` volume/ton 1, puis 5 particules `BLOCK` de miel),
  `Boat`/`Minecart` restant des entités éligibles Vanilla
  (`doesEntityDoHoneyBlockSlideEffects`). `onGround` approché par
  `Boat.Status.ON_LAND` / `on_ground_at` (écart documenté).
- **`world/block_entity/tnt.rs`** : `PrimedTnt.tick` applique le glissement
  dans `move` (avant `scale(0.98)`) et publie `TntFx::HoneySlide` (même ordre
  de tirages) ; `app/frame.rs` joue le son et émet les 5 particules.
- **`app/mobs.rs`** : `tick_vehicles` partage `world.random_tick_rng`
  (`Level.random`) pour les bateaux et wagonnets et pousse les événements
  `HoneySlide`, consommés par `app/frame.rs`.
- **`entity/mod.rs` / `entity/xp_orb.rs` / `entity/falling_block.rs`** : les
  objets, orbes d'XP et blocs tombants glissent aussi le long du miel
  (`doSlideMovement` seul, sans effets comme `doesEntityDoHoneyBlockSlideEffects`
  les exclut), au même point d'ordre que `tryCheckInsideBlocks` dans
  `Entity.move`.
- **Tests** : `glissement_miel_balayage_aabb_non_vivant`,
  `bateau_et_wagonnet_glissent_sur_le_miel_avec_effets`,
  `primed_tnt_glisse_sur_le_miel_et_publie_ses_effets` ; suites
  `world::vehicle::tests` (25), `world::block::environment::tests` (24),
  `world::block_entity::tnt::tests` (17), `entity::falling_block` (12),
  `entity::xp_orb` (14) et `item_entity_` (12) vertes.

### Rendu/entités : objets tenus des illagers conditionnés au renderer Vanilla
- **`entity/mob.rs`** : `Mob::render_visuals` masque l'objet tenu (main
  principale et secondaire, ainsi que son reflet) selon `ItemInHandLayer`
  des renderers 1.20.1 : `VindicatorRenderer` seulement si `isAggressive()`
  (pose `Attacking`), `EvokerRenderer` seulement si `isCastingSpell()`
  (pose `Spellcasting`), `IllusionerRenderer` seulement si
  `isCastingSpell() || isAggressive()` (poses `Spellcasting`/`BowAndArrow`),
  `PillagerRenderer` toujours. L'équipement d'armure et la pose des bras
  (`IllagerModel.setupAnim`) restent inchangés.
- **`render/entity/models/illager.rs`** : en-tête d'écarts corrigé
  (`IllagerRenderer` n'ajoute aucune cape en Vanilla, seulement
  `CustomHeadLayer` et `ItemInHandLayer` conditionnel).
- **Tests** : `objets_tenus_des_illagers_conditionnels_au_renderer`
  (vindicateur repos/attaque + casque conservé, évocateur repos/sort,
  illusionniste repos/agression/sort, pillage toujours) ; suites
  `render_visuals` (4) et `illager` (96) vertes.

### Rendu/entités : `limbSwing` brut non modulo pour les animations qui dépendent du nombre de cycles
- **`render/entity/animation.rs` + `entity/mob.rs`** : `EntityAnimationState`
  porte `limb_swing_raw`, la position **brute** `WalkAnimationState.position`
  (non repliée en phase 0..1), interpolée par `render_visuals_at`
  (`lerp(prev_limb_swing, limb_swing, partialTick)`) et exposée par
  `render_visuals`. La phase `limb_swing` existante reste inchangée pour les
  modèles `cos(limbSwing × 0.6662)`.
- **Modèles corrigés** (référence Java citée dans chaque en-tête) :
  - `AllayModel.setupAnim` : `f = ageInTicks·20° + limbSwing` avec le
    `limbSwing` brut (et non `phase × 2π`) ;
  - `CamelModel` / `SnifferModel` / `FrogModel` : `HierarchicalModel.animateWalk`
    calcule `(long)(limbSwing × 50 × speed)` ms puis le temps modulo la durée
    des keyframes ; les cycles de marche ne sont plus perdus (plus de saut de
    phase entre cycles de même phase 0..1) ;
  - `IronGolemModel` : `triangleWave(limbSwing, 13)` sur la position brute
    exacte (jambes/bras) ;
  - `TurtleModel` : `cos(limbSwing × 5)` terrestre sur la position brute.
  - `models::raw_limb_swing` : repli documenté `phase × 2π / 0.6662` pour les
    chemins historiques sans état (`part_rotation`, tests).
- **Tests** : `render_visuals_exposent_le_limb_swing_brut_non_modulo`,
  `allay_limb_swing_brut_non_modulo`, `camel_walk_elapsed_utilise_le_limb_swing_brut`,
  `sniffer_walk_elapsed_utilise_le_limb_swing_brut`,
  `frog_marche_utilise_le_limb_swing_brut`,
  `iron_golem_triangle_wave_limb_swing_brut`,
  `tortue_marche_utilise_le_limb_swing_brut` ; suite
  `render::entity::models::` : 274 verts, `render::entity::animation::` : 5 verts.

### Commandes : `/execute` multi-entités (`fork` Brigadier complet)
- **`command/dispatcher.rs`** : `resolve_sources` applique les `SourceOp` sur
  une **liste** de sources (`CommandSourceStack`) au lieu d'une seule :
  `as`, `at`, `positioned as`, `rotated as`, `facing entity`, `on` et
  `summon` produisent zéro, une ou plusieurs sources par source d'entrée
  (pour chaque entité du sélecteur, comme `CommandContextBuilder.fork` /
  `RedirectModifier` de Brigadier) ; `positioned`, `rotated`, `align`,
  `anchored`, `in` s'appliquent à chaque source. Conditions `if`/`unless`
  évaluées **par source** (une source filtrée n'arrête pas les autres),
  commande exécutée une fois par source et résultats additionnés
  (`ContextChain.executeAll`), `store` appliqué par source.
- **`command/dispatcher.rs`** : `resolve_relations` retourne les entités
  liées en liste ; `on passengers` déploie tous les passagers (sièges `0` =
  joueur local, `index + 1` = mob vivant, y compris pour un cheval monté),
  les relations un-à-un deviennent un fork de zéro ou une source. Un siège
  sans entité correspondante est ignoré (équivalent `isRemoved`).
- **Tests** : `execute_fork_multi_entites_et_passagers` (`as @e at @s`,
  condition par source, somme des forks, un `summon` par source,
  `on passengers` joueur + mob) et mise à jour de
  `execute_positioned_as_et_rotated_as` (fork `@e` = joueur + vache, deux
  blocs posés) ; suite `command::` : 185 verts.

### Correctifs rendu/végétation/spawn/perf/menu titre (2e série de retours en jeu)
- **Herbes/plantes** : suppression des faces arrière dupliquées des croix (les
  modèles Vanilla ont déjà leurs deux faces ; `RenderType.cutout` avec
  backface culling) ; rotation d'élément `rescale` fidèle à `FaceBakery`
  (axes perpendiculaires seulement, facteurs 22,5°/45°) → plus de quads
  coplanaires z-fight ni de croix à 1,414 bloc ; mipmaps réécrits selon
  `MipmapGenerator` (POW22, alphaBlend/gammaBlend, cutoff 96).
- **Feuillages** : faces entre blocs de feuilles rendues
  (`same_block_skips_rendering` : seuls verre/glace/slime/miel/poudreuse/
  racines/fluides se masquent, comme `skipRendering` Vanilla).
- **Bords de lac** : `canSurvive` complété (`lily_pad` sur eau/glace,
  `dead_bush`, champignons, `seagrass`/`kelp` sur sol stable, `spore_blossom`/
  `hanging_roots` sous plafond, `moss_carpet` sur bloc plein) → plus de
  nénuphars/champignons/buissons flottants.
- **Surpopulation de mobs** : `self.mobs.clear()` au chargement, marqueur
  `initial_spawn_chunk`, dédoublonnage des spawns initiaux et file vidée pour
  un monde déjà sauvegardé (le `ChunkStatus.SPAWN` était rejoué à chaque
  rechargement/régénération + mobs de l'ancienne session conservés).
- **Poulets** : ailes pilotées par `ChickenRenderer.getBob`
  (`(sin(lerp(oFlap, flap))+1)×lerp(oFlapSpeed, flapSpeed)`) et
  `Chicken.aiStep` (flap/flapSpeed/chute) au lieu de `ageInTicks` → repos au
  sol, battement en chute.
- **Menu titre** : `unload_world_for_title()`/`leave_world_to_title()` (monde,
  mobs, items, joueur, renderer vidés) sur les sorties vers le titre ; passes
  monde gardées par `!panorama_visible`, buffers entités vidés au panorama,
  plus de couches monde soumises en MainMenu.
- **Perf/FPS** : fusion des 16 passes monde en 1 (19 → 4 passes/frame),
  culling frustum/brouillard AVANT préparation des entités, tampons TLS
  réutilisés, cache d'icônes de blocs, glint/équipement sautés si vide ;
  mesures headless (entités ×1,23, icônes ×2,26).
- **Chargement des chunks** : `preload_margin` ≥ 2/3 (au lieu de 0 pour
  `rd < 16`, qui empêchait la décoration/maillage de toute la bordure
  visible), tri `take_decorate_ready` par distance au joueur, budgets
  d'insertion/maillage/upload relevés (4/frame, 24 req/frame,
  24 sections/4 Mio/2 ms, 48 en vol).

### Correctifs de rendu et gameplay (retours de test en jeu)
- **Plantes/lichens invisibles** : `cutout_bind_group` lié au bon buffer
  d'origines de sections (`section_origins`) — les quads cutout (herbes,
  fleurs, lichens, vitres, torches, rails) s'affichent à leur position ;
  `short_grass` classé `Cutout`.
- **Éclairage** : lightmap en `Rgba8UnormSrgb` + décodage sRGB→linéaire de
  l'AO, de la teinte biome, du face-shading et des teintes (entités,
  particules, block entities, joueur, LOD) → contraste et couleurs fidèles ;
  `emissiveRendering` limité à magma/capteurs sculk actifs et skylight réel
  conservé autour des torches (fini le « plein jour partout » et les blocs
  lumineux aléatoires) ; tests maison fermée, torche, fourneau, redstone ore,
  glow lichen, bordures de chunks.
- **Mobs rouges en permanence** : overlay de dégâts uniquement si
  `hurtTime > 0` ou `deathTime > 0` (entiers) via `damage_overlay` ; plus de
  teinte rouge pour un mob sain.
- **Rotation tête/corps des mobs** : vitesses `getHeadRotSpeed`, écrêtage
  `LookControl` ±`getMaxHeadYRot` (75° par défaut, valeurs par espèce),
  `BodyRotationControl` à l'arrêt, plus de flip de 180° (moutons/quadrupèdes).
- **Particules de mort** : `MobParticleKind::Poof` → `ParticleKind::Poof`
  (sprites `generic_7..0`, gravité/friction/jitter Vanilla) et non `Explosion`.
- **Modèle joueur / attaque** : `setupAttackAnimation` assigne les positions
  absolues Vanilla (bras attachés au corps) ; face DOWN des cubes corrigée
  globalement (`[5,4,0,1]`) → plus de trous ; pose cavalier/nage/vol plané.
- **Mouvement/caméra** : `prev_bob` mis à jour par tick (fin du tremblement
  20 Hz), hauteur des yeux lissée/interpolée (`Camera.tick`) ; tests de
  continuité 60 fps, frames irrégulières, accélération, accroupi.
- **Barre d'XP / lag** : vrais sprites `icons.png` (fond `(0,64,182,5)`,
  remplissage `(0,69,k,5)`, niveau `0x80FF20` ombré) ; optimisations GUI
  (glyphes), HUD (allocations), `frame.rs` (clones/verrous),
  `sync_vertex_metadata` (×838).

### Rendu : fumée de feu de camp, Enderman creepy et contexte entité des boussoles/horloges
- **`render/particles.rs`** : case dédiée au tick de `CampfireSmoke` et
  `CampfireSignalSmoke` (`CampfireSmokeParticle.tick`) : dérive horizontale
  `xd/zd += nextFloat()/5000 × ±1` (un `nextBoolean` par axe, ordre Java),
  gravité **directe** `yd -= 3e-6` (et non `×0,04` du tick générique) et
  **sans friction** (le tick Java ne rappelle pas `super.tick`). La dérive
  consomme le RNG visuel du système (`ParticleSystem::rng`), de façon
  déterministe. Écart documenté dans `render/particles_ambient.rs` retiré.
- **`render/entity`** : `EndermanRenderer.getRenderOffset` (état `isCreepy` :
  `(nextGaussian()×0,02, 0, nextGaussian()×0,02)`) est porté par
  `EntityVisualData::render_offset`, rempli par `Mob::render_visuals_at`
  depuis un xorshift dédié au rendu (`ENDERMAN_RENDER_OFFSET_RNG`, jamais le
  PRNG de jeu) et ajouté aux sommets finaux par `apply_visual_transforms`
  (translation espace monde, hors échelle/rotation, comme
  `EntityRenderDispatcher.render`).
- **`render/item_properties.rs` + `render/item_atlas.rs` + `render/models.rs` +
  `render/entity/decoration.rs` + `app/frame.rs`** : les boussoles/horloges
  au sol (`ItemEntity`) et dans les cadres (`ItemFrame`) résolvent leur texture
  depuis l'entité porteuse (`ItemStack.getEntityRepresentation` :
  position/lacet de l'`ItemEntity` ou de l'`ItemFrame`, métadonnées NBT du
  cadre désormais transmises par `ItemFrameRenderData::item_meta`) au lieu du
  contexte joueur. Le cache des faces d'icônes (`IconFaceKey`) inclut les UV
  résolus pour ne pas réutiliser une texture dynamique périmée.
- **Tests** : `fumee_feu_de_camp_derive_gravite_directe_sans_friction`,
  `render_offset_enderman_creepy_translation_monde`,
  `entity_override_ignore_le_contexte_joueur_pour_boussole`,
  `enderman_colere_creepy_et_vitesse` (offset nul/creepy),
  `caches_tls_faces_items_et_icones_identiques` (clé UV) ; suites `render::`
  (921) et `render::entity::decoration` (14) vertes.

### Gameplay/mobs : argenté — `destroyBlock` (level event 2001 + `BLOCK_DESTROY`) et `spawnAnim`
- **`entity/mob.rs`** : `silverfish_wake_friends_tick` émet désormais, sous
  `mobGriefing`, la particule de casse `MobParticleKind::BlockBreak` portant
  l'état du bloc infesté (`Level.destroyBlock` → `levelEvent(2001, pos,
  Block.getId(state))`) et `GameEvent::BlockDestroy` avec le contexte de
  l'argenté et l'état cassé (`GameEvent.Context.of(silverfish, state)`), dans
  le même ordre que Vanilla (émission avant `setBlock`).
- **`entity/mob.rs`** : `SilverfishMergeWithStoneGoal.start` appelle
  `Mob::spawnAnim` — 20 particules `POOF` différées aux positions
  `getX(1) − d0·10`, `getRandomY() − d1·10`, `getRandomZ(1) − d2·10` et
  vitesses `d = nextGaussian() × 0,02` — puis `discard()`.
- **Tests** : `silverfish_reveille_les_amis_et_fusionne_dans_la_pierre`
  vérifie la particule `BlockBreak` (état conservé), le game event
  `BLOCK_DESTROY` dans le journal de vibrations et les 20 `POOF` de fusion.

### Moteur/rendu : échantillonnage gaussien du ciel et du brouillard en une passe (×2,00)
- **`render/sky.rs`** : `gaussian_sample3_pair` évalue le noyau gaussien 6³ en un
  seul parcours (poids `wx`/`wy`/`wz` précalculés hors boucles, un appel `fetch`
  par point) et accumule simultanément la couleur de ciel et de brouillard ;
  `update_biome` l'utilise pour `ClientLevel.getSkyColor` + `FogRenderer.setupColor`
  (216 évaluations `biome_at_quart` au lieu de 432, résultat bit à bit identique).
- **Mesure reproductible** (`bench_update_biome_gaussien`, `#[ignore]`, 200 positions
  caméra) : **194,61 ms → 97,51 ms (×2,00)** ; tests `render::sky::tests` :
  20 passés, 1 ignoré (nouveau test d'équivalence exacte inclus).

### Moteur/redstone : lectures d'état dédupliquées et propriétés entières sans allocation (×1,5 sur les props, ×1,2 sur `received_power`)
- **`redstone/props.rs`** : `with_u8` utilise une table statique `LazyLock<[String; 256]>`
  (plus de `value.to_string()` alloué à chaque écriture de `power`/`delay`) et `prop_u8`
  analyse les chiffres ASCII directement sans `str::parse` générique ; sémantique
  inchangée (seules les suites de chiffres 0..=255 sont acceptées).
- **`redstone/power.rs`** : variantes internes `weak_power_of_state` /
  `strong_power_of_state` réutilisent l'état déjà lu par `emitted_power`,
  `strong_power` et `control_input` (plus de second `get_state` — verrou de chunk +
  hachage — sur la même cellule).
- **`redstone/wire.rs`** : `neighbor_update` lit le bloc au-dessus une seule fois et
  le passe à `shape` (les 4 `render_connection` ne relisent plus `Up`) et à
  `target_power` ; la puissance d'une poudre voisine est lue depuis l'état déjà lu
  (`wire_power_of_state`).
- **Mesure reproductible** (`bench_redstone_props_et_power`, `#[ignore]`) :
  `with_u8`+`prop_u8` 200 000 appels : **8,58 ms → 5,63 ms (×1,52)** ;
  `received_power` 20 000 appels sur poudre adjacente à une torche :
  **6,29 ms → 5,14 ms (×1,22)**. Suite `redstone::` : 109 passés, 3 ignorés.

### Gameplay/commandes : `/execute on target|attacker` pour les mobs et `/item` `limit_count`/`copy_name`
- **`command/dispatcher.rs`** : `resolve_relation` résout désormais `Relation::Target` et
  `Relation::Attacker` pour une source mob depuis `Mob.ai.target` (`Mob.getTarget`) et
  `Mob.ai.last_hurt_by_mob` (`LivingEntity.getLastAttacker` = `getLastHurtByMob`), via un
  `EntityId` → `SourceEntity` (joueur local ou index de mob vivant ; cible/attaquant
  disparu ou obsolète = fork vide, comme Vanilla). `origin` reste absent pour les mobs
  (pas de `TraceableEntity` côté mob).
- **`command/commands.rs`** : `apply_item_modifier_json` reçoit la source de commande et
  implémente `minecraft:limit_count` (scalaire `IntRange.exact` ou `{min?, max?}` de
  `NumberProvider`, ordre d'évaluation min puis max, bornage `Mth.clamp` puis `u8`) et
  `minecraft:copy_name` (`source: this` : nom personnalisé `Mob.custom_name` du mob
  source recopié dans `ItemMeta::custom_name` ; sans nom personnalisé la pile reste
  inchangée). Écarts documentés : `copy_name` `killer`/`killer_player`/`block_entity`
  absents du contexte de commande, nom personnalisé du joueur non modélisé.
- **Tests** : `execute_on_mob_target_et_attacker`,
  `item_modifiers_limit_count_et_copy_name` verts.

### Gameplay/blocs : effets de glissement du bloc de miel (`HoneyBlock.maybeDoSlideEffects`)
- **`world/block/environment.rs`** : `honey_slide_effect_rolls` porte les deux
  tirages `RandomSource.nextInt(5)` indépendants de `maybeDoSlideEffects`
  (d'abord le son `block.honey_block.slide` volume/pitch 1, puis l'événement
  53 → `showParticles(entity, 5)`) ; la sérialisation avec
  `doSlideMovement` est inchangée.
- **`app/gameplay.rs`** (joueur) et **`entity/mob.rs` + `app/mobs.rs`** (mobs,
  `LivingEntity` donc éligibles) : un glissement actif consomme exactement les
  deux tirages dans l'ordre Java et émet le son / 5 particules `BLOCK` de miel
  à la position de l'entité (nouvelle variante `MobParticleKind::HoneySlide`).
- **`render/particles.rs`** : `ParticleSystem::spawn_block_particles` ajoute
  `n` particules `BLOCK` à vitesse nulle (`Level.addParticle(..., 0, 0, 0)` de
  `HoneyBlock.showParticles`), distinctes de la casse 4×4×4.
- **Écarts restants documentés** : les entités non-`LivingEntity`
  (`AbstractMinecart`, `PrimedTnt`, `Boat`) n'émettent pas encore ces effets ;
  le PRNG est le xorshift déterministe du moteur.
- **Tests** : `glissement_miel_tirages_effets_vanilla`,
  `glissement_bloc_miel_consomme_deux_tirages_effets` ; suites
  `entity::pathfinding` (28), `world::block::environment` (23), `miel` (13)
  vertes.

### Moteur/pathfinding : tampons de recherche réutilisés et `NodeMap` générationnel (×1,7–×1,95)
- **`entity/pathfinding.rs`** : les sondages budgétés `find_path_budget` /
  `find_swim_path_budget` (boucle de `pick_random_target` pour chaque candidat
  d'errance/fuite) ainsi que les recherches volantes et aquatiques réutilisent
  désormais les tampons thread-local `SearchScratch` (tables `NodeMap`, tas
  ouvert `BinaryHeap` compris) au lieu d'allouer et vider leurs tables à
  chaque appel.
- **`entity/pathfinding.rs`** : `NodeMap` porte une **génération** (`u32`
  atomique par table) ; `from_scratch` réutilise le tampon sans remplissage
  O(capacité) et les entrées d'une génération antérieure sont vues comme
  vides (croissance recopie uniquement la génération courante). Résultat strict
  identique (les 28 tests `pathfinding` passent).
- **Mesure reproductible** (`budget_pathfinding_bench`, `#[ignore]`, 1200
  sondes terrestres dont 600 échecs budgétés) : **0,089 ms → 0,0458 ms/sonde
  (×1,95)** ; `pathfinding_bench` (A* complet) : **0,109 ms → 0,064 ms/recherche
  (×1,70)** ; `fly_pathfinding_bench` : **0,686 ms → 0,640 ms (×1,07)** ;
  `swim_pathfinding_bench` : **0,567 ms → 0,488 ms (×1,16)** ; sondes
  aquatiques budgétées : 0,024 ms → 0,0235 ms (≈ inchangé). Commande :
  `cargo test --bin minecraft_rs --profile test pathfinding_bench -- --ignored
  --nocapture --test-threads=1`.
### Gameplay/blocs : glissement sur bloc de miel et nénuphars détruits par les bateaux
- **`world/block/environment.rs`** : `honey_slide_is_sliding_down` et
  `honey_slide_movement` (port de `HoneyBlock.isSlidingDown` /
  `doSlideMovement` : hors sol, sous `by + 0.9375 - 1e-7`, `vy < -0.08`,
  décentrage `> 0.4375 + bbWidth/2` ; vitesse verticale clampée à `-0.05`,
  horizontales × `-0.05/vy` si `vy < -0.13`, `fallDistance` remise à 0) et
  drapeau dense `INSIDE_HONEY` (`honey_block`). Appliqué au joueur
  (`app/gameplay.rs`) et aux mobs (`entity/mob.rs::refresh_inside_blocks`,
  `Mob::width()`).
- **`app/mobs.rs`** : `WaterlilyBlock.entityInside` — un bateau dont l'AABB
  recoupe un `lily_pad` le détruit (`BLOCK_AIR`, butin en file
  `pending_piston_drops`, son `block.big_dripleaf.break` volume/pitch 1,0),
  comme `destroyBlock(pos, true, boat)`.
- **Tests** : `glissement_sur_bloc_de_miel_seuils_vanilla`,
  `glissement_bloc_miel_clampe_la_chute_et_annule_les_degats`,
  `bateau_detruit_les_nenuphars_du_waterlily_entity_inside`.
### Moteur/rendu : glyphes ASCII en table dense et quads d'icônes sans allocation
- **`render/gui/text.rs`**, **`render/gui/mod.rs`** : table dense
  `ascii_glyphs: [FontGlyph; 128]` dérivée de `font_glyphs` (repli `?`
  identique à `glyph_for`) ; `glyph_for` sert le texte ASCII sans hachage
  `HashMap` par caractère, les caractères non ASCII gardant la table complète.
  Mesure reproductible (`bench_lookup_glyphe_ascii`, `#[ignore]`) :
  400 000 résolutions **2,382 ms → 0,792 ms (×3,01)**. Commande :
  `cargo test --bin minecraft_rs --profile test bench_lookup_glyphe_ascii --
  --ignored --nocapture`.
- **`render/gui/shapes.rs`** : `push_quad_uv` (icônes de blocs isométriques)
  construit ses quatre sommets sur la pile au lieu d'allouer une `Vec` par
  quad.
- **Tests** : `table_ascii_equivalente_a_glyph_for` (équivalence exacte
  glyphe par glyphe avec la table partielle et complète),
  `render::gui::text::tests` (4 passés, 1 ignoré).
### UI/liens : écran `ConfirmLinkScreen` et liens cliquables du chat
- **`confirm_link.rs`** (nouveau) : portage fidèle de `ConfirmLinkScreen`
  (1.20.1) — layout `ConfirmScreen` à trois boutons de 100×20
  (`width/2 - 155`, `-50`, `+55`), avertissement `chat.link.warning` à
  `y = 110` en `0xFFCCCC` pour les liens non fiables, boutons « Ouvrir »,
  « Copier dans le presse-papiers » et « Non/Annuler ».
- **`app/click_misc/confirm.rs`**, **`app/gui.rs`**, **`app/keyboard.rs`** :
  `open_confirm_link` (liens de confiance : menu pause, crédits, options,
  télémetrie, blocage social ; liens du chat : `chat.link.confirm` avec
  avertissement), action `ConfirmAction::OpenLink`, retour à l'écran
  précédent (Échap, Oui, Copier, Non), distinction avec la confirmation de
  mort (`death_confirm_open` vérifie aussi l'action et l'absence d'URL).
- **`chatscreen.rs`** : `chat_link_at` / `chat_link_at_with` — détection
  géométrique exacte des mots `http://`/`https://` dans les lignes de chat
  (wraps, défilement, `scale × chatScale`, option `chat.links`), et
  **`app/click.rs`** : `on_chat_click` appelé avant les clics en jeu
  (`ChatScreen.mouseClicked` → `ConfirmLinkScreen` ou `open_url` direct si
  `chat.linksPrompt` désactivé).
- **`app/settings.rs`** : `clipboard_write_commands` et `copy_to_clipboard`
  (best-effort `wl-copy`/`xclip`/`xsel`/`pbcopy`).
- **Tests** : `confirm_link::tests` (layout, hit-test), tests
  `lien_de_confiance_libelles_et_retour`,
  `lien_chat_non_fiable_avertissement_et_non_confusion_mort`,
  `clic_sur_lien_web_dans_le_chat` ; suite `app::` (733 passés, 6 ignorés) et
  `chatscreen::tests` (16) vertes.
### Gameplay/balise : son de désactivation à la casse (`BeaconBlockEntity.setRemoved`)
- **`app/gameplay.rs`** : `block_entity_removed_sound` (son de retrait d'un
  bloc à entité, `beacon` → `block.beacon.deactivate`) ; la casse d'une
  balise joue `block.beacon.deactivate` (catégorie `BLOCKS`, volume 1,
  pitch 1) à sa position comme `BeaconBlockEntity.setRemoved` (1.20.1), pour
  tous les modes de jeu et sans dépendre de `doTileDrops`.
- **Tests** : `son_de_retrait_de_block_entity` (balise → son, pierre/coffre →
  aucun) ; suites `beacon` (17 passés, 1 ignoré) et `world::lod::tests`
  vertes.
### Moteur/LOD : table dense de surface par biome, biomes en cache et murs précalculés
- **`world/lod.rs`** : la palette de surface des colonnes lointaines passe par
  une table dense `biome_id → [Overworld, Nether, End]` construite une fois
  (`distant_material_table`) au lieu de refaire par cellule une
  `to_ascii_lowercase` (allocation), une dizaine de `contains` et des
  `id_by_name` ; les biomes sont échantillonnés via `biome_at_quart_cached`
  (même valeur que `biome_at`, cache thread-local partagé entre cellules et
  colonnes voisines).
- **`world/lod.rs`** : `build_mesh_from_grid` précalcule une fois par
  direction les murs candidats dans un tampon réutilisé (`LodScratch.walls`)
  au lieu de rappeler `wall_for` (accès cellule/voisine + ombrage) à chaque
  comparaison de la fusion gloutonne.
- **Mesure reproductible** : `bench_lod_colonne_accidentee` (`#[ignore]`) —
  stride 1 : **0,0507 ms → 0,0407 ms (×1,25)** ; stride 2 : **0,0135 ms →
  0,0111 ms (×1,22)** ; stride 4 : **0,0038 ms → 0,0031 ms (×1,23)** ;
  stride 8 : **0,0014 ms → 0,0012 ms (×1,17)** ; stride 16 : **0,0008 ms →
  0,0006 ms (×1,33)**. `bench_lod_colonne_lointaine` (nouveau, 9 colonnes
  worldgen) — stride 2 : **5,220 ms → 5,085 ms/colonne (×1,03)** ; stride 4 :
  **4,273 ms → 4,191 ms/colonne (×1,02)** (le coût reste dominé par
  `NoiseChunk`). Commandes : `cargo test --bin minecraft_rs --profile test
  bench_lod_colonne_accidentee -- --ignored --nocapture --test-threads=1` et
  `bench_lod_colonne_lointaine`.
- **Tests** : `world::lod::tests` (18 passés, 8 ignorés), `render::lod_render::tests`
  (13 passés).
### Moteur/LOD : échantillonnage de surface accéléré par table dense de blocs (×1,41)
- **`world/lod.rs`** : `lod_block_class` (table dense `u16 → u8` construite une
  seule fois : air, eau, lave, solide, feuilles, neige/poudreuse, ignoré)
  remplace la combinaison `block_of_state` + `registry::is_opaque` +
  `lod_surface_class` à chaque voxel balayé par `sample_cell`. La lecture
  groupée état + bloc et la lumière passent par les chemins en bornes
  (`state_and_block_in_bounds`, `light_in_bounds`, `FULL_SKY` hors hauteur),
  sans changer la sémantique de surface (premier solide du haut, fluide
  au-dessus, canopée et couche de neige).
- **Mesure reproductible** : `bench_lod_colonne_accidentee` (`#[ignore]`,
  colonne accidentée) — stride 1 : **0,0577 ms → 0,0410 ms (×1,41)** ;
  stride 2 : **0,0154 ms → 0,0109 ms (×1,41)** ; stride 4 : **0,0043 ms →
  0,0031 ms (×1,39)** ; stride 8 : **0,0016 ms → 0,0012 ms** ; stride 16 :
  **0,0008 ms → 0,0006 ms**. Commandes : `cargo test --bin minecraft_rs
  --profile test bench_lod_colonne_accidentee -- --ignored --nocapture
  --test-threads=1`.
- **Tests** : suites `world::lod::tests` (18 passés, 7 ignorés) et
  `render::lod_render::tests` (13) vertes.

### Gameplay/entités : poussée du Shulker avec balayage de collision
- **`app/mobs.rs`** : `Shulker.onPeekAmountChange` applique désormais la
  poussée d'ouverture via `physics::collision::sweep_movement`
  (`Entity.move(MoverType.SHULKER, delta)`), sous un verrou bref du monde,
  pour les mobs (hors shulkers et Vex `noPhysics`) et le joueur, au lieu d'un
  déplacement direct traversant les murs. La position précédente de rendu est
  décalée du déplacement réellement autorisé.
- **`entity/mob.rs`** : en-têtes d'écarts mis à jour (poussée balayée,
  exemptions documentées).
- **Tests** : `app_poussee_shulker_respecte_les_collisions` (mur à l'ouest,
  joueur poussé puis arrêté à `x = 19,3` au lieu de traverser à `18,5`) et
  suite `shulker` (59 tests) verte.

### Gameplay/entités : IDs runtime `Entity.getId()` pour le Warden et les cadres de carte
- **`entity/mob.rs`** : `Warden.applyDarknessAround` utilise
  `(tickCount + Mob::entity_id) % 120 == 0` (ID runtime global) au lieu de
  `tickCount % 120`, ce qui désynchronise les Wardens comme Vanilla.
- **`entity/decoration.rs`** : `ItemFrame::entity_id` (`Entity.getId()`
  runtime, non persisté) alloué par `ItemFrame::ensure_entity_id` à l'entrée
  dans le monde ; `app/gameplay.rs` l'alloue à la pose et à chaque cadre
  chargé/importé (`tick_decorations`), et `frame_marker_entity_id` l'utilise
  en priorité pour `MapItemSavedData.frameMarkers` / `MapFrame.entityId`
  (repli UUID/position conservé pour les tests hors monde). Les cadres des
  structures (élytre des cités de l'End) reçoivent aussi leur ID.
- **Tests** : `warden_darkness_toutes_les_120_ticks_et_rayon_20` étendu au
  décalage par ID (`(100 + 20) % 120`), `id_runtime_de_cadre`,
  `identifiant_marqueur_cadre_utilise_id_runtime` ; suites `decoration`,
  `saved_decoration`, `cadres_tableaux` vertes.

### Gameplay/commandes : source positionnée des `run_command` de panneaux
- **`command/dispatcher.rs`** : `Context::source_override` (source initiale
  imposée) pris en compte par `resolve_source` avant les modificateurs
  `/execute`.
- **`command/commands.rs`** : `run_command_outcome_with_source` (variante
  publique appelée par les panneaux) ; `run_command_outcome` délègue à
  `None`.
- **`world/block_entity/sign.rs`**, **`app/gameplay.rs`** : la file des
  commandes de panneaux transporte la position du panneau
  (`Vec3.atCenterOf`) ; `App::run_pending_sign_commands` construit une
  `CommandSource` au centre du panneau, rotation nulle, entité = joueur
  (`SignBlockEntity.createCommandSourceStack`). Les coordonnées relatives
  (`~ ~ ~`), `positioned` et `rotated` partent donc du panneau.
- **Tests** : `panneau_click_event_run_command_source_au_panneau` vérifie
  qu'un `/setblock ~ ~1 ~` de panneau agit au-dessus du panneau et non du
  joueur ; test historique `/give @s` toujours vert.
### Gameplay/structures : orientation du cadre à élytre des cités de l'End
- **`world/gen/structure/structures/end_city.rs`** : `handleDataMarker("Elytra")`
  conserve désormais `placeSettings.getRotation().rotate(Direction.SOUTH)`
  (nouvelle composante `facing` de `spawned_items`, propagée par le canal
  `structure_item_spawns` / `pending_structure_item_spawns`).
- **`app/mobs.rs`** : le cadre d'objet créé dans le vaisseau reçoit la
  direction tournée (`north`/`east`/`south`/`west`) au lieu de « sud » fixe.
- **Tests** : `marqueurs_sentry_et_elytra_collectes` vérifie le sud en
  rotation nulle et l'ouest à 90° ; `structures_spawn_entites_et_elytre_depuis_les_chunks`
  vérifie la direction du cadre instancié.
### Moteur/mesher : mélange des biomes entre chunks Java importés
- **`world/chunk.rs`** : sections de biomes Anvil décodées une seule fois à
  l'import (`Chunk::set_java_data` → `java_biomes::parse_biomes`) et
  partagées par `Arc` via `Chunk::java_biome_sections` (aucune recopie ni
  redécodage par le mesher).
- **`world/mesher/biome_color.rs`** : `JavaBiomeNeighborhood` (couronne 3×3)
  et `ChunkBiomeTints::with_java_neighborhood` ; `biomeBlendRadius` (0..7,
  défaut 2) s'applique désormais aussi aux chunks importés de Java en lisant
  les palettes des chunks voisins (comme `BiomeManager` côté Vanilla) au lieu
  de désactiver le mélange. Les surcharges `/fillbiome` restent prioritaires,
  et un voisin non chargé retombe sur le biome de la colonne source.
- **`world/world.rs`**, **`world/mesher/mod.rs`**, **`app/session.rs`** :
  `World::java_biome_neighborhood`, `GreedyMesher::mesh_column_sections_with_java`
  et capture du voisinage dans les jobs de l'`AsyncMesher` (verrous de chunk
  toujours pris un à la fois).
- **Tests** : `melange_biomes_java_entre_chunks_voisins` (plains ↔ desert,
  moyenne 5×5 exacte à la frontière) et
  `teintes_biome_java_overworld_utilisent_la_palette` adapté au mélange ;
  suite `biome_color` (14) verte.
### Gameplay/entités : identifiants runtime `Entity.getId()` globaux (mobs et wagonnets)
- **`entity/mod.rs`** : compteur global `Entity.ENTITY_COUNTER` (atomique,
  strictement positif, `next_entity_id`/`reserve_entity_id`, non persisté
  comme Vanilla).
- **`entity/mob.rs`** : `Mob::ensure_entity_id` alloue l'ID au premier passage
  dans le monde (`App::update_mobs` sur chaque mob, après les spawns) ; un
  `Mob::new` isolé garde `0` pour les tests unitaires déterministes. L'ID
  alimente désormais réellement la parité de cadence `serverAiStep`
  (`(tick + id) % 2`), la gigue du phantom (`id × 3`), le nez de la sorcière
  (`(id % 10) × 0,01`), le mouton `jeb_` et les graines visuelles.
- **`world/vehicle.rs`** : les wagonnets partagent le même compteur global
  (plus de compteur séparé).
- **En-têtes** mis à jour (`entity/ai/mod.rs`, `render/entity/stuck.rs`).
- **Tests** : `ids_entite_globaux_positifs_et_distincts` (IDs positifs,
  distincts mobs/wagonnets, `reserve_entity_id`, gigues phantom/sorcière) et
  `app_grand_gardien_applique_mining_fatigue_selon_mode` adapté à un ID
  explicite multiple de 1200 ; suites `entity::mob::tests` (310),
  `entity::ai::` (39), `app::mobs::tests` (142) et `render::entity::vehicle`
  ciblées vertes.
### Gameplay/IA : les loups épargnent les équidés apprivoisés + docs d'écarts à jour
- **`entity/ai/entity_view.rs`** : `EntitySnapshot::horse_tamed` porte
  `Mob::horse_tamed` (`AbstractHorse.isTamed()` : chevaux, ânes, mules, lamas,
  chameaux) ; joueur et snapshots de test à `false`.
- **`entity/ai/targeting.rs`** : `wants_to_attack` renvoie `false` pour toute
  cible `horse_tamed` (parité `Wolf.wantsToAttack` : `instanceof AbstractHorse
  && isTamed()`), au lieu de l'ancien écart qui rendait les équidés apprivoisés
  attaquables.
- **Docs d'écarts obsolètes corrigées** : `LUCK` lu par les tirages de butin et
  la pêche (`entity/attributes.rs`), immunité d'attaque des familiers portée par
  le ciblage (`entity/breeding.rs`), Depth Strider appliqué aux mobs
  (`entity/mob.rs`), `Player.getLuck()` transmis au brossage
  (`world/block_entity/brushable.rs`), barres de boss du dragon consommées par
  `app::frame` (`entity/boss.rs`).
- **Tests** : `loup_epargne_les_equides_apprives` vert ; suite `entity::ai::` (39)
  verte.

### Moteur/rendu : snapshot partagé filtré aux types réellement rendus + brossage suivi
- **`world/block_entity/mod.rs`** : `render_visible_kind` inclut désormais
  `Brushable` (oublié : la progression de brossage d'un bloc suspect ne
  bumpait pas `render_epoch`, l'item dépassant restait figé jusqu'à une autre
  invalidation). `RENDER_VISIBLE_KINDS` liste les 16 types lus par la passe
  block entity de `app/frame.rs` ; `snapshot_all_shared` reconstruit le
  snapshot en parcourant l'index `by_kind` de ces seuls types au lieu de
  cloner/trier tout le registre (fourneaux, hoppers, tonneaux, distributeurs…
  exclus du snapshot). `snapshot_all` reste la lecture complète et fraîche.
- **Mesure reproductible** : `bench_snapshot_filtre_types_rendus` (`#[ignore]`,
  2 000 fourneaux + 100 panneaux, 200 reconstructions) : **147,5 ms** pour
  l'ancien parcours complet contre **6,5 ms** avec l'index filtré (**×22,9**).
- **Tests** : `snapshot_partage_filtre_les_types_non_rendus_et_suit_le_brossage`
  vert (fourneau absent, bloc suspect présent, brossage → nouvel instantané,
  `snapshot_all` exhaustif) ; suite `snapshot_` (8 tests) verte.
### Gameplay/combat : Épines sur les attaques spéciales (boules de feu, projectile de shulker, crâne du Wither, dragon)
- **`entity/projectile.rs`** : `SmallFireball` sur mob appelle
  `mob_thorns_after_projectile_hit` quand `hurt` réussit (comme
  `SmallFireball.onHitEntity`), `LargeFireball` l'appelle sans condition
  (`LargeFireball.onHitEntity`), et `ShulkerBullet` après un impact réussi
  (`ShulkerBullet.onHitEntity`).
- **`app/mobs.rs`** : les impacts **directs** de `Fireball`/`SmallFireball`/
  `ShulkerBullet`/`WitherSkull` de mob sur le joueur déclenchent
  `player_thorns_retaliate` comme les flèches/tridents ; `BossEvent::
  CollisionDamage` (dragon `knockBack`/`hurt`) et le crâne du Wither blessant
  le joueur ripostent aussi par les Épines du joueur (joueur encore vivant).
  Les explosions et potions ne déclenchent pas Épines, comme Vanilla.
- **En-tête** `entity/enchant_effects.rs` mis à jour (source sonore
  `enchant.thorns.hit` déjà jouée via `play_player_hurt_sound`, liste des
  attaques spéciales câblées).
- **Tests** : `petite_boule_de_feu_contre_epines_blesse_le_tireur`,
  `update_projectiles_boule_de_feu_de_mob_riposte_epines_du_joueur` verts ;
  suite `epines` (11 tests) verte.
### Gameplay/véhicules : nom personnalisé des wagonnets posés par le joueur
- **`app/gameplay.rs`** (`MinecartItem.useOn`) : un wagonnet posé depuis un
  item renommé reprend le nom personnalisé de la pile
  (`hasCustomHoverName` → `setCustomName`) sur `Minecart::custom_name` —
  parité avec le comportement déjà porté par le distributeur et l'export NBT.
- **Tests** : `wagonnet_pose_conserve_le_nom_de_l_item` vert ; suite
  `wagonnet` (14) verte.
### Docs : nettoyage des écarts obsolètes (faim, Glowing, poudreuse, advancements, livre de recettes)
- En-têtes mis à jour pour refléter le code réellement câblé : sons/particules
  de fin de consommation (`entity/hunger.rs`), contour `Glowing` et objectifs
  d'apprivoisement perroquet (`entity/breeding.rs`, `entity/ai/mod.rs`),
  particules de flocon de poudreuse joueur et mobs (`app/gameplay.rs`),
  `PlayerLocatedFull`/`EntityKilledFull` (`advancements.rs`), réinitialisation
  du livre de recettes (`app/containers.rs`), verrou de boîte de shulker
  (`world/block_entity/shulker_box.rs`) et `EntityTag` des œufs de spawn au
  distributeur (`world/block_entity/dispenser.rs`).
### Gameplay/objets : `EntityTag` des piles (œufs de spawn, armor stands, distributeur)
- **`minecraft_data/item_meta.rs`** : `ItemMeta::entity_tag_nbt` conserve le
  compound `EntityTag` brut (hexadécimal) de toute pile — œufs de spawn
  (`EntityTag.id`, `CustomName`, `NoAI`, `Age`…), armor stands — hors cas du
  seul `variant` d'un tableau (porté par `painting_variant`). Aller-retour NBT
  complet (champs inconnus préservés), `entity_tag()`/`set_entity_tag()`,
  `is_empty` mis à jour ; la meule conserve le champ.
- **`world/java_entity.rs`** : `entity_tag_mob_kind` (`SpawnEggItem.getType` :
  `EntityTag.id` prioritaire, repli sur l'œuf si inconnu/non-mob),
  `apply_entity_tag_to_mob` (`EntityType.updateCustomEntityTag` : nom,
  drapeaux, âge, variantes, équipement, `Health`, `NoGravity`,
  `PersistenceRequired`) et `apply_armor_stand_entity_tag` (nom, drapeaux,
  `DisabledSlots`, pose, équipement, gravité, santé, mouvement sans écraser la
  position ni le lacet de pose).
- **`app/gameplay.rs`** : `use_spawn_egg` applique `EntityTag.id` avant la
  création du mob puis `apply_entity_tag_to_mob` après `appendCustomNameConfig`
  (l'`EntityTag` surcharge le nom de l'œuf comme Vanilla) ; la pose d'armor
  stand applique le nom de l'item et l'`EntityTag` avant de figer le lacet.
- **`world/block_entity/dispenser.rs`** : le distributeur d'œufs de spawn
  applique de même `EntityTag.id` et l'`EntityTag` au mob craché.
- **Tests** : `entity_tag_brut_roundtrip_et_pose`,
  `entity_tag_sur_oeuf_et_armor_stand`,
  `oeuf_de_spawn_entity_tag_surtype_et_champs`,
  `armor_stand_entity_tag_applique_a_la_pose` verts ; suites
  `minecraft_data::item_meta::tests` (40), `world::java_entity::tests` (63)
  et `world::block_entity::dispenser::tests` (51) vertes.
### Rendu/teintes : teinte `ItemColors` depuis `ItemMeta` (cuir, potion, feu d'artifice) en GUI et en jeu
- **`render/item_tint.rs`** : `ItemTintContext::from_meta` construit le contexte
  Vanilla depuis `ItemMeta` — `display.color` (cuir), `potion_color()`
  (`CustomPotionColor` / potion vide / moyenne pondérée des effets visibles) et
  `FireworkExplosion.Colors` ; `None` conserve les défauts.
- **`render/gui/shapes.rs`** : `GuiRenderer::draw_item_layers_ctx` et
  `GuiRenderer::draw_stack_icon` composent les icônes multi-couches
  (`item/generated`, `item_layers:<id>`) avec le contexte de la pile, au lieu
  du contexte vide précédent ; `draw_item_layers` reste compatible (défauts).
- **`ui/container.rs`, `ui/hud.rs`** : `draw_stack_meta` et la hotbar passent
  par `draw_stack_icon` ; `resolved_stack_icon_meta` utilise
  `ItemTintContext::from_meta` — les armures en cuir teintées, potions et
  étoiles de feu d'artifice affichent leur vraie couleur.
- **`render/models.rs`** : `item_render_faces` (entités item au sol) teinte
  depuis `it.meta`.
- **`render/entity/equipment.rs`** : `HeldItem` mémorise la teinte
  `ItemColors` calculée dans `from_stack_with_meta` (`tint_override`, aucune
  régression pour `from_stack`) : objets tenus/couches portent la couleur du
  cuir teinté.
- **Tests** : `contexte_de_teinte_depuis_item_meta`,
  `objet_tenu_cuir_teinte_depuis_meta` verts ; suites `render::item_tint::` (8),
  `render::entity::equipment::` (23), `render::item_atlas::` (26),
  `render::entity::` (455) et `ui::` (236) vertes.

### Moteur/tick : les block entities des chunks déchargés ne tickent plus (×62)
- **`world/block_entity/mod.rs`** : `tick_filtered` filtre les entités
  sélectionnées (et le voisinage des hoppers) sur les chunks réellement chargés
  du `World` (`chunks.contains_key`, clé `(x >> 4, z >> 4)`), quand un monde non
  vide est fourni — fidélité `ServerLevel.tickBlockEntities`. Les entités des
  chunks déchargés restent dans le registre global (persistance des éditions)
  mais ne cuisent plus, ne transfèrent plus et ne sont plus clonées/écrites à
  chaque tick. Le filtre est inactif pour un `World` sans chunks (tests purs).
- **`app/containers.rs`** : `tick_block_entity_step` fournit désormais toujours
  le monde relâché (verrou court) à `tick_all_with_world_items_and_carts`, plus
  seulement quand un hopper/une boîte de shulker est enregistré ; repli
  `tick_all()` si le verrou est indisponible.
- **Mesure reproductible** : `bench_tick_filtre_chunks_decharges` (`#[ignore]`,
  400 hoppers en chunks déchargés, 2 000 ticks) : **367,2 ms** sans filtre
  contre **5,9 ms** filtré (**×61,8**).
- **Tests** : `tick_avec_monde_ignore_les_block_entities_hors_chunks_charges`
  (hopper/coffre chargés transférés, paire déchargée intacte), suite
  `app::containers::` (108) et `world::block_entity::` ciblées vertes.

### Moteur/rendu : cache par chunk des portails et passerelles de l'End
- **`world/chunk.rs`** : `Chunk::portal_cache` + `portal_positions()` —
  positions locales `(x, y, z, kind)` des blocs `end_portal` (0) et
  `end_gateway` (1), pré-filtrées par palette puis balayées sur les seules
  sections non vides au premier appel ; invalidées par `set_state` quand un
  portail/passerelle est posé ou retiré (`from_states`/`replace_states_from_slice`
  remettent le cache à vide).
- **`app/frame.rs`** : `build_end_portal_render_data` consomme
  `portal_positions()` au lieu de verrouiller chaque chunk de portail et de
  parcourir ses 98 304 voxels avec `for_each_block` à chaque frame ; les faces
  de passerelle (`should_render_face`), l'âge/cooldown et la lumière restent
  calculés comme avant.
- **Mesure reproductible** : `bench_end_portal_chunk_portail` (`#[ignore]`,
  1 portail dans un chunk, 2 000 itérations) : **0,1167 ms/frame** par
  balayage contre **0,0001 ms/frame** avec le cache (**×1 271**).
- **Tests** : `cache_portails_invalide_par_set_state` (les deux natures, cache
  chaud, invalidation ajout/retrait, ordre d'index) et
  `rendu_des_portails_end_utilise_l_index_des_chunks` verts ; suite
  `world::chunk` et `app::frame::boss_bar_frame_tests` ciblées.

### Gameplay/block entities : lit, comparateur, détecteur de lumière et portail de l'End
- **`world/block_entity/bed.rs`, `comparator.rs`, `markers.rs`** : les quatre
  `BlockEntity` 1.20.1 encore absentes du registre sont portées —
  `BedBlockEntity` (`BedState.color`, couleur relue sur le bloc, aucun champ
  NBT Vanilla), `ComparatorBlockEntity` (`ComparatorState.output_signal`,
  clé `OutputSignal`), `DaylightDetectorBlockEntity` et
  `TheEndPortalBlockEntity` (marqueurs sans champ, `should_render_face` d'axe
  Y). Types persistés `"bed"`, `"comparator"`, `"daylight_detector"`,
  `"end_portal"` (`BlockEntityKind`, `block_entities.json`,
  `block_entity_to_nbt`/`block_entity_from_nbt`, templates de structure).
- **`world/block_entity/mod.rs`** : variantes `BlockEntity::{Bed, Comparator,
  DaylightDetector, EndPortal}`, appariement par bloc (`matches_block` :
  seize lits colorés, comparateur, détecteur, portail), sauvegarde/relecture
  native et sérialisation Anvil (`id`/coordonnées, `OutputSignal` toujours
  écrit, champs inconnus conservés).
- **`app/containers.rs` / `command/commands.rs`** : création par défaut à la
  pose (`newBlockEntity`) et dans `/setblock`/`/fill`/`/clone` avec NBT.
- **`app/java_import.rs`** : import des quatre types (plus aucun `skipped`
  pour eux), export `OutputSignal`/`id`/coordonnées, correspondance
  `minecraft:bed` ↔ `*_bed` pour ne pas retirer un lit intact ; le
  comparateur importé réécrit bien `OutputSignal` et conserve ses champs
  inconnus (`Keep`).
- **`redstone/gate.rs`** : les mises à jour de sortie du comparateur
  (`ComparatorBlock.refreshOutputState`) mettent en miroir le block entity
  existant (`comparator::set_output_signal`), sans créer d'entrée dans les
  tests purs de redstone.
- **Tests** : `block_entities_lit_comparateur_daylight_end_portal`,
  `comparateur_nbt_et_sauvegarde`,
  `miroir_redstone_seulement_sur_entree_existante`,
  `block_entities_lit_daylight_end_portal_et_comparateur_import` et
  `block_entities_types_etendus_import_export` verts ; suites
  `world::block_entity::` (366), `app::java_import::` (53) et `redstone::`
  (109) vertes.

### Moteur/persistance : cache de lumière `light.bin` incrémental (révisions par chunk)
- **`world/chunk.rs`** : `Chunk::light_revision` (u64) incrémentée à chaque
  écriture de lumière (`set_light*`, `reset_light`, `set_light_all`), lue par
  `light_revision()` et restaurée depuis le cache (`restore_light_revision`).
  Coût mémoire : 8 octets par chunk.
- **`saves.rs`** : format `light.bin` v2 — chaque entrée d'index porte la
  révision de lumière du chunk (24 o au lieu de 16 o) ; le lecteur relit
  encore le format v1 (révision 0). Nouvelles API `LightCache::chunk_with_revision`,
  `LightCache::compressed_chunk`, `LightCacheWriter::add_with_revision`,
  `LightCacheWriter::add_precompressed`, `LightCacheWriter::reused`,
  `load_light_cache_unchecked_at`/`load_light_cache_unchecked`.
- **`world/light.rs`** : `World::write_light_cache` relit le cache précédent
  sans validation d'empreinte et réutilise tel quel le blob zlib de chaque
  chunk dont la révision de lumière n'a pas changé (même si d'autres chunks
  ou les états du monde ont changé) ; seuls les chunks modifiés/nouveaux sont
  recompressés. La restauration (`restore_light_from_cache`) réapplique la
  révision enregistrée pour que l'autosave suivant sans édition ne recompresse
  rien.
- **Mesure reproductible** : `bench_light_cache_incremental` (`#[ignore]`,
  200 chunks, 1 modifié) : compression de 200 chunks **5,78 ms** contre
  **0,05 ms** en incrémental avec 199 blobs réutilisés (**×115** sur le CPU
  de compression ; l'écriture disque reste proportionnelle au fichier).
- **Tests** : `light_cache_incremental_reutilise_les_blobs_inchanges` (révision
  réutilisée, nouvelle empreinte, format v1 relu) ; suites `light_cache` (2) et
  `cache_light_restaure_sans_recalcul` vertes ; benchmark ignoré ci-dessus.

### Gameplay/blocs : butin sur perte de support (canne, cactus, bambou, tige de grande dripleaf) et `BLOCK_PLACE` du golem de neige
- **`world/block/growth.rs`** : `scheduled_tick` des plantes hautes pousse
  désormais `(pos, état)` dans `World::pending_piston_drops` avant de retirer
  la canne à sucre, le cactus ou le bambou (`destroyBlock(pos, true)` de
  `SugarCaneBlock.java:35-38`, `CactusBlock.java:35-38`,
  `BambooStalkBlock.java:100-103`), au lieu d'une casse sans butin.
- **`world/block/big_dripleaf.rs`** : la tige de grande dripleaf sans support
  (`BigDripleafStemBlock.java:84-87`) lâche aussi son butin via la même file.
- **`entity/mob.rs`** : le golem de neige émet `GameEvent.BLOCK_PLACE`
  (`SnowGolem.java:106-109`, centre du bloc de neige, `affectedState` = état
  posé, entité source `snow_golem` vivante) après chaque couche de neige posée
  quand `mobGriefing` est actif.
- **Tests** : `support_differe_des_plantes_hautes` (butin canne/cactus/bambou),
  `tige_support_perdu_tick_planifie_et_destruction` (butin tige) et
  `golem_de_neige_fond_en_biome_chaud_et_pose_sa_trainee` (vibrations
  `BLOCK_PLACE` des 4 couches) ; suites `growth` (20), `big_dripleaf` (6) et
  golem de neige (3) vertes.

### Gameplay/mobs : bonus générique de portée de poursuite au spawn (`Mob.finalizeSpawn`)
- **`entity/mob.rs`** : `Mob::apply_random_spawn_bonus` porte le modificateur
  permanent générique `"Random spawn bonus"` de `Mob.finalizeSpawn`
  (`Mob.java:1029-1031`) : `AttributeModifier("Random spawn bonus",
  triangle(0.0, 0.11485000000000001), MULTIPLY_BASE)` sur
  `generic.follow_range`. UUID fixe par rôle (comme `Zombie.handleAttributes`)
  ; le tirage utilise le PRNG moteur (`triangle` = `(rand01 − rand01) × écart`).
- **`entity/spawn.rs` / `app/mobs.rs`** : appliqué aux spawns naturels
  (`finalize_natural_spawn`, y compris le squelette jockey d'araignée) et aux
  entités de templates de structures (`finalize_structure_mob`). Le test
  zombie/squelette tient compte du bonus générique
  (`FOLLOW_RANGE ≥ 35 × (1 − 0.11485)`).
- **Écarts documentés** : le tirage générique est effectué avant les tirages
  propres à l'espèce (ordre `super.finalizeSpawn` variable selon les
  sous-classes Vanilla) ; `Mob.finalizeSpawn` `leftHanded` reste tiré dans
  `Mob::new` (séquence RNG déjà documentée).
- **Tests** : `finalize_spawn_bonus_generique_de_portee_de_poursuite` (mouton,
  vache, cochon, poule sur 200 graines : valeur dans la plage Vanilla et
  distribution variée) ; suites `finalize_spawn` (7 passés) vertes.

### Gameplay/mobs : conversions par le milieu (Zombie/Husk → Drowned/Zombie, Skeleton → Stray)
- **`entity/mob.rs`** : port de `Zombie.tick` / `convertToZombieType`,
  `Husk.doUnderWaterConversion` et `Skeleton.tick` / `doFreezeConversion`
  (1.20.1). Un `Zombie` ou `Husk` avec les yeux dans l'eau (fluide d'eau,
  bulles comprises) pendant **600 ticks** démarre une conversion de
  **300 ticks** (`InWaterTime`, `DrownedConversionTime`) ; la conversion
  noyée continue même hors de l'eau une fois lancée. À l'échéance :
  `Zombie` → `Drowned` (son `entity.zombie.converted_to_drowned`, événement
  1040) ou `Husk` → `Zombie` (son `entity.husk.converted_to_zombie`,
  événement 1041), `handle_zombie_spawn_attributes(special)` (difficulté
  locale via `difficulty_instance`, fraction de journée et `inhabitedTime`),
  puis `CanBreakDoors = supportsBreakDoorGoal && ancien` (faux pour Drowned).
  `Drowned`, `ZombieVillager`, `ZombifiedPiglin` ne démarrent jamais de
  conversion (`convertsInWater == false`). `Skeleton` dans la poudreuse
  **140 ticks** → conversion **300 ticks** → `Stray` (son
  `entity.skeleton.converted_to_stray`, événement 1048) ; sortir de la
  poudreuse annule la conversion en cours. Conversion en place fidèle à
  `Mob.convertTo(..., true)` : équipement et chances de drop, bébé,
  `NoAI`, persistance, invulnérabilité et nom conservés ; attributs, effets,
  santé, air, gel et objectifs reconstruits pour la nouvelle espèce.
- **`entity/mob.rs`** : `Skeleton.canFreeze()` est faux (le squelette ne gèle
  plus, il se convertit en Stray) ; `render_visuals` déclenche le
  tremblement `isShaking` (`AbstractZombieRenderer.isUnderWaterConverting`,
  `SkeletonRenderer.isFreezeConverting`) pour Zombie/Husk/Drowned et
  Skeleton. NBT `InWaterTime` / `DrownedConversionTime` (toutes les
  sous-classes de Zombie) et `StrayConversionTime` (Skeleton) écrits/relus
  par `write_goal_nbt`/`apply_goal_nbt` (sauvegardes natives et import/export
  Java).
- **`entity/projectile.rs`** : flèches de `Stray` (`Stray.getArrow`) portant
  `CustomPotionEffects` Lenteur 600 ticks (canal `arrow_potion`, potion de
  base vide), appliquée au joueur (`take_player_arrow_effects`) et aux mobs
  à l'impact.
- **`app/mobs.rs`** : lecture du son `levelEvent` de conversion avec volume
  2,0 et pitch `(rand − rand) × 0,2 + 1` (catégorie Hostile).
- **Écarts documentés** : mutation en place (âge/`tickCount` et UUID moteur
  conservés, passagers/laisse non transférés) ; la difficulté locale de
  `handleAttributes` utilise la fraction de journée `world_time_of_day` au
  lieu du jour absolu ; `Stray` n'émet pas de particules de potion sur sa
  flèche au-delà de la couleur existante.
- **Tests** : `conversion_noyee_zombie_husk_et_nbt` (600+300 ticks, sons,
  équipement/effets/casse-porte, espèces immunisées, NBT),
  `conversion_squelette_en_stray_poudreuse_et_nbt` (140+300 ticks, annulation
  hors poudreuse, tremblement, NBT) et
  `fleche_de_stray_applique_lenteur_600` (joueur et mob, squelette ordinaire
  sans effet).

### Rendu/entités : laisses fidèles (rotation `yBodyRot`, interpolation, Camel animé)
- **`render/entity/leash.rs`** : helpers purs de `Vec3.xRot/yRot/zRot`,
  `mob_leash_attach` (`MobRenderer.renderLeash` : offset local tourné par
  `yBodyRot` interpolé, position interpolée), `villager_rope_hold`
  (`AbstractVillager.getRopeHoldPosition`), `player_rope_hold`
  (`Player.getRopeHoldPosition` complet + branche première personne
  `LocalPlayer` : nage visuelle, accroupi, vol plané/riptide avec angle
  `signum(d4)·acos(d3)` et vue interpolée). Corrige la rotation historique des
  offsets (signe/angle erronés hors yaw 0).
- **`entity/mob.rs`** : `Mob::eye_height` extrait (surcharges Vanilla connues
  + Camel `dimensions.height − 0.1`, assis `− 1,43`), `leash_offset` l'utilise,
  `leash_offset_at(partial)` porte l'ancre animée du Camel
  (`getBodyAnchorAnimationYOffset`), `leash_attached_position_at(partial)`.
- **`app/frame.rs`** : laisses construites avec les helpers interpolés (plus
  d'allocation `HashMap` de supports mobiles) ; support joueur en première
  personne et supports mobiles interpolés.
- **Écarts documentés** : préférence gaucher du joueur non modélisée
  (`getMainArm()` supposé `RIGHT`) ; éclairage de corde échantillonné une fois
  par support puis interpolé.
- **Tests** : `rotations_vec3_vanilla`,
  `attache_mob_tourne_par_y_body_rot_et_interpole`,
  `rope_hold_villageois_et_joueur_vanilla` ; suites `leash::tests` (14 passés)
  et `camel` (9 passés) vertes.

### Rendu/entités : gigue des wagonnets depuis `Entity.getId()` runtime
- **`world/vehicle.rs`** : `Minecart::entity_id` (`i64`, compteur atomique
  runtime non persisté comme l'id Vanilla) attribué à la construction.
- **`render/entity/vehicle.rs`** : `MinecartRenderData::entity_id` transporté
  depuis `Minecart`, `minecart_geometry` applique `minecart_jitter(entity_id)`
  dans `minecart_transform`/`minecart_display_transform` (auparavant jitter
  neutre documenté). Écart documenté : l'amplitude `0.004` reste plus fine
  que la quantification `1/16` des sommets `GreedyVertex`.
- **Tests** : `minecart_gigue_par_entity_id_runtime` (id attribué, transporté,
  transformées distinctes pour deux ids) ; suite
  `render::entity::vehicle::tests` (17 passés) verte.

### Moteur/perf : tick des block entities — filtrage du voisinage des hoppers et repos du couvercle (×30)
- **`world/block_entity/mod.rs`** : `tick_filtered` clonait tous les
  conteneurs du registre dès qu'un seul hopper tickait (coffres, tonneaux,
  fourneaux, distributeurs, boîtes de shulker, jukebox, bibliothèques
  sculptées, même à des centaines de blocs) et clonait chaque coffre à chaque
  tick même couvercle au repos ; `Barrel`/`Dispenser` (dont le `tick` est
  vide) étaient aussi clonés. Désormais :
  - ensemble `hopper_reach` des positions réellement accessibles par les
    hoppers présents (6 voisines + résolution double coffre `resolve_pos` à
    ±1 en X) : seuls ces voisins sont clonés ;
  - `block_entity_tick_noop` : un coffre fermé au repos (`!should_be_open`,
    `openness` et `o_openness` nuls) ou une cloche sans balancement n'est plus
    cloné/tické ; les tonneaux et distributeurs/goutteurs sortent de
    `block_entity_needs_tick` (aucun `serverTick` réel).
- **Mesure reproductible** (profil test, machine au repos,
  `--test-threads=1`) : `bench_tick_grande_base` — 1 hopper + 401 coffres au
  repos + 300 tonneaux + 1000 panneaux sur 100 ticks : **0,212 ms/tick →
  0,007 ms/tick (×30)**.
  Commande : `cargo test --bin minecraft_rs --profile test bench_tick_grande_base -- --ignored --nocapture --test-threads=1`.
- **Tests** : `tick_all_filtre_garde_couvercle_et_voisinage_hopper` (couvercle
  animé, coffre au repos intact, transfert vers coffre double à ±1 en X et
  vers tonneau adjacent) ; suite `world::block_entity::` (361 passés,
  9 ignorés) verte.
- Fixture `advancements_etendus_loot_coffre_et_balise` : balise placée à
  Y=300 au-dessus du relief et tickée jusqu'au commit du faisceau
  (`gameTime % 80 == 0`), conformément au tick fidèle.

### Persistance joueur : usage d'item, compteurs d'effets et `tickCount` de `Breath`
- **`saves.rs`** : `SavedPlayerHealth` porte `use_item`
  (`Option<SavedItemUse>` : `item_id`/`is_item`/`remaining`/`duration`),
  `effect_timers` (`SavedEffectTimers` : `poison`/`wither`/`regeneration`) et
  `breath_tick_count` (`u64`), tous en `serde(default)` (anciens `player.json`
  lisibles, champs absents = défauts Vanilla).
- **`entity/health.rs`** : `PlayerHealth::to_saved`/`restore_from_saved`
  persistent et restaurent l'usage d'item en cours (`ItemUse`), les compteurs
  `EffectTimers` et le compteur `Entity.tickCount` du joueur ; l'en-tête
  « Écarts de persistance » est mis à jour (seuls `XpSeed` et le curseur sans
  fenêtre restent documentés).
- **`entity/breath.rs`** : accesseur `Breath::set_tick_count` pour restaurer
  `tick_count` (cadence des dégâts de gel et de la régénération en Paix).
- **Tests** : `saved_health_roundtrip` (aller-retour `ItemUse`, timers,
  `tick_count`), `saved_player_roundtrip_defaults_and_unknown_keys` (JSON
  complet + défauts des champs absents) ; suites `entity::health::tests`
  (44 passés) et `saves::tests::saved_player` vertes.


### Moteur/balise : tick fidèle (`BeaconBlockEntity.tick`, 10 blocs/tick, 80 ticks) et balayage ×30,5
- **`world/block_entity/beacon.rs`** : nouveau `tick_beacon` (port de
  `BeaconBlockEntity.tick` 1.20.1) remplaçant le recalcul complet du faisceau
  et de la pyramide à chaque tick. `BeaconState::checking_beam_sections`
  (`checkingBeamSections`) est construit par tranches de **10 blocs par tick**
  à partir de `last_check_y` (remis à `min_y - 1` au commit quand
  `last_check_y >= world_surface_y`), publié dans `beam_sections` au commit ;
  le filtre de bloc utilise `BlockState.getLightBlock >= 15`
  (`state_light_filter`, bedrock excepté) et les blocs sont lus par état.
  `update_base` et `apply_effects` ne tournent plus que lorsque
  `gameTime % 80 == 0`, la pyramide seulement si un faisceau est déjà publié
  (`!beamSections.isEmpty()`), `apply_effects` + son `block.beacon.ambient`
  seulement si `levels > 0`. Sons `block.beacon.activate`/`deactivate` sur la
  transition de `levels` au commit, `construct_beacon` publié quand
  `!flag && flag1` (`BeaconTickOutcome` : `sounds`, `apply_effects`,
  `construct_beacon`) ; `effect_timer` devient le compte à rebours du prochain
  multiple de 80.
- **`app/containers.rs`** : `tick_beacons` passe l'horloge du monde, le
  `WORLD_SURFACE` de la colonne (`world_surface_y`) et l'état du monde à
  `tick_beacon`, joue les sons en `SoundCategory::Blocks` (volume 1, pitch 1)
  via `play_named`, applique les effets toutes les 80 ticks et déclenche
  `advancement_construct_beacon` au bon moment ; `beacon_confirm` joue
  `block.beacon.power_select` quand un faisceau est déjà publié.
- **Écarts documentés** : `BeaconBlockEntity.setRemoved`
  (`block.beacon.deactivate` à la casse du bloc) n'est pas émis ;
  `playSound` est publié dans `BeaconTickOutcome` pour l'app.
- **Mesure reproductible** (profil test, machine au repos,
  `--test-threads=1`) : `bench_beacon_scan_incremental` — 64 balises à
  faisceau haut (verre jusqu'à y=300) sur 200 ticks : balayage complet
  **71,513 ms → 2,346 ms (×30,5)**.
  Commande : `cargo test --bin minecraft_rs --profile test bench_beacon_scan_incremental -- --ignored --nocapture`.
- **Tests** : `tick_incremental_beam_and_sounds` (10 blocs/tick, commit à la
  surface, hauteur 91, `update_base`/effets/ambiance à t=80, activation +
  `construct_beacon` sur faisceau court, coupure par bloc opaque, désactivation
  à pyramide détruite) ; suites `world::block_entity::beacon` (11 passés,
  1 ignoré) et `app::containers::tests::beacon_open_confirm_persist_and_tick`
  vertes.


### Gameplay/IA : bancs de poissons (`FollowFlockLeaderGoal`, Cod/Salmon/TropicalFish)
- **`entity/ai/mod.rs` / `entity/ai/tables.rs`** : nouveau but Vanilla
  `Goal::FollowFlockLeader` (priorité 5 d'`AbstractSchoolingFish`, aucun
  drapeau, sans `requiresUpdateEveryTick`) pour Cod, Salmon et TropicalFish
  (le Têtard garde la table `FISH` sans banc, le poisson-globe sans banc comme
  Vanilla). `assign_fish_schools` (appelé par `app::mobs::update_mobs` avant
  les ticks, comme `assign_parents`) porte `FollowFlockLeaderGoal.canUse` :
  minuteur `reducedTickDelay(200 + nextInt(200) % 20)`, recherche des
  congénères de même espèce dans l'AABB gonflée `(8, 8, 8)`, chef préféré
  `canBeFollowed` sinon soi-même, ajout des non-suiveurs dans la limite de
  `getMaxSchoolSize` (5 pour le saumon, 4 pour les autres), validation/rupture
  des liens morts ou d'une autre espèce et entretien de `school_size`.
- **`entity/mob.rs`** : champs `fish_leader`/`fish_school_size`/
  `fish_next_start_tick`/`fish_follow_recalc`, helpers `fish_is_follower`,
  `fish_has_followers`, `fish_can_be_followed`, `fish_in_range_of_leader`,
  `fish_max_school_size` ; `Goal::FollowFlockLeader`
  (`canUse`/`canContinueToUse` d² ≤ 121/`start`/`stop`/`tick` :
  `adjustedTickDelay(10)` puis `navigation.moveTo(leader, 1.0)` via
  `follow_target`) ; `AbstractSchoolingFish.canRandomSwim = !isFollower`
  bloque `Goal::Swim` pour un suiveur ; `AbstractSchoolingFish.tick` :
  compteur `schoolSize` remis à 1 si le tirage `nextInt(200) == 1` ne trouve
  plus qu'un seul congénère vivant dans la boîte gonflée de 8.
- **Écarts documentés** : `AbstractSchoolingFish.finalizeSpawn` (données de
  groupe `SchoolSpawnGroupData`) n'est pas branché à la création d'entité :
  les poissons d'un même banc se regroupent au tick suivant via
  `assign_fish_schools` (≤ 1 tick de décalage) ; `stopFollowing` efface le
  lien côté suiveur et le `schoolSize` du chef est recalculé au passage
  suivant d'`assign_fish_schools` (au tick suivant) ; le compteur de chemin
  est tenu mais `follow_target` est appelé chaque tick du but comme
  `FollowParent` (pas de tick de navigation séparé dans le moteur).
- **Tests** : `assign_fish_schools_forme_et_complete_les_bancs` (formation
  d'un banc de morues, espèce différente ignorée, minuteur, adoption d'un
  nouveau venu, lien cassé, plafond saumon 5), `follow_flock_leader_can_use_tick_et_swim_bloque`
  (canUse/canContinue/tick 5 ticks/hors portée/leader mort/stop, blocage de
  `Swim`) ; suites `entity::ai::` (38 passés, 2 ignorés), filtres `poisson`
  (12 passés), `flags_et_requires_every_tick_vanilla` et
  `tables_couvrent_les_79_mobs` vertes.

### Moteur/rendu : cache de géométrie statique des block entities (scènes mixtes ×3,00)
- **`render/block_entity.rs`** : `BlockEntityRenderer::prepare` re-maillait
  toutes les block entities dès qu'une seule espèce animée (table
  d'enchantement, bannière, beacon, conduit, shulker, portail/passerelle de
  l'End) était présente dans la scène, y compris les centaines de panneaux,
  coffres, crânes, lits et feux de camp statiques. Nouveau
  `BlockEntityStaticCache` (aligné sur `instances`, clé = instance convertie
  complète position/yaw/lumière/état) : seules les instances animées ou
  modifiées sont maillées ; les instances statiques inchangées sont recopiées
  depuis leur géométrie en cache (indices décalés de la base, auxiliaires
  portail recopiés). Toute modification d'un panneau (texte, position,
  lumière…) invalide sa seule entrée ; l'ordre de sortie reste identique.
  Nouveaux accesseurs `static_cache_hit_count()` /
  `BlockEntityStaticCache::hit_count()` (diagnostic).
- **Mesure reproductible** (profil test, machine au repos,
  `--test-threads=1`) : `bench_cache_statique_block_entities` — scène mixte
  200 panneaux + 100 coffres statiques + 50 tables d'enchantement animées sur
  60 frames : construction complète **59,32 ms → 19,76 ms (×3,00)**.
  Commande : `cargo test --bin minecraft_rs --profile test bench_cache_statique_block_entities -- --ignored --nocapture`.
- **Tests** : `cache_statique_geometrie_identique_et_reutilisee` (sortie
  identique octets pour octets à `build_block_entity_mesh_into`, 2
  réutilisations/frame sur 4 instances, invalidation ciblée sur position et
  texte) ; suite `render::block_entity::tests` (42 passés, 3 ignorés) verte.

### Tests : fixtures adaptées aux hooks `onPlace`/`updateShape` du feu
- **`entity/mob.rs`** : `lave_feu_et_soleil_blessent_les_mobs` place désormais
  du sable des âmes sous le feu d'âme testé : `SoulFireBlock.canSurvive`
  (désormais appliqué dès la pose via `updateShape`/`onPlace`) exige
  `#soul_fire_base_blocks` dessous, comme Vanilla.
- **`app/gameplay.rs`** : `seau_d_eau_remplace_un_bloc_remplacable_avec_casse`
  vise la pierre en `(1,201,0)` avec l'œil au-dessus du contour de l'herbe
  (`13/16`) du voisin `(0,201,0)` : le rayon traverse hors du contour, le seau
  remplace bien le voisin remplaçable (butin + `levelEvent 2001`), conforme à
  `BucketItem.use` (`blockpos.relative(face)` → `emptyContents`).
- Suite complète `cargo test --bin minecraft_rs --profile test -j 2 --
  --test-threads=4` : les 2 échecs de fixtures corrigés (5523 passés, 0 échec
  attendu après correction, tests ignorés inchangés).

### Gameplay/physique : contour d'interaction du feu et allumage des portails par `onPlace`
- **`physics/collision.rs`** : `interaction_outline_for_state` porte
  `FireBlock.calculateShape` (plaques de 1 px `up/north/south/east/west`,
  `DOWN_AABB` au sol si aucune face, âge ignoré comme `shapesCache`) et
  `SoulFireBlock.getShape` (`DOWN_AABB`) : le feu et le feu d'âme, à collision
  vide, redeviennent ciblables par le raycast/minage comme dans Vanilla.
  Formes en cache 32 masques (`OnceLock`), aucun calcul par frame.
- **`world/block/portal.rs` / `world/block/fire.rs` / `world/block/mod.rs`** :
  `BaseFireBlock.onPlace` allume un cadre d'obsidienne dès qu'un feu y est posé
  (`try_ignite_portal_from_fire`, accepte `fire`/`soul_fire` comme
  `findEmptyPortalShape`) ; branché sur `write_fire_with_on_place` (propagation,
  `checkBurnOut`, lave, vieillissement n'écrase pas un portail) et sur
  `place_fire_at` (briquet/charge/distributeur). `try_ignite_portal` (clic)
  garde son exigence d'air.
- **Tests** : `contours_interaction_feu_et_feu_d_ame`,
  `ignition_depuis_un_feu_pose_dans_le_cadre` ; suites `physics::collision::`
  (25 passés, 3 ignorés), `world::block::portal::` (18), `world::block::fire::`
  (18) et `world::block::tests::` (9, 2 ignorés) vertes.

### Moteur/worldgen : `Heightmaps::prime` saute les sections vides (décoration ×3,1)
- **`world/gen/chunk_gen.rs`** : `Heightmaps::prime` bornait sa boucle descendante
  au sommet du monde (`min_y + 384`) pour chaque colonne, relisant ~15 sections
  d'air au-dessus du relief (≈ 60 000 états par chunk) ; le coût était payé au
  milieu de la décoration (premier `get_height` d'`ore_dirt` : ~2 ms des 3,2 ms
  du chunk). La borne haute est désormais la dernière section non vide
  (`Chunk::section_non_air` via `section_is_empty`), sans changer aucune des six
  hauteurs (mêmes prédicats et même convention `first_available`).
- **Mesure reproductible** (profil test, machine au repos, `--test-threads=1`) :
  `decoration_substep_performance` -> `prime` **0,29 ms → 0,03 ms** (×9,7) ;
  `decoration_performance` -> décoration d'un chunk **3,24 ms → 1,05 ms** (×3,1).
  Commandes : `cargo test --bin minecraft_rs --profile test decoration_substep_performance -- --nocapture --test-threads=1`
  et `... decoration_performance -- --nocapture --test-threads=1`.
- **Tests** : `heightmaps_prime_saute_sections_vides_et_garde_les_six_types`
  (chunk vide, pierre + eau, pierre + feuilles avec distinction
  `MotionBlockingNoLeaves`, colonne basse) ; suites `world::gen::tests_features::`
  (30 passés, 4 ignorés) et `world::gen::tests_golden::` (4 passés) vertes.

### Gameplay/blocs : feu et feu d'âme fidèles (difficulté, combustion, `updateShape`, `ignitedByLava`)
- **`world/block/fire.rs`** :
  - `FireBlock.tick` suit exactement le flux Java : un feu qui ne survit plus
    est retiré (`removeBlock`) mais le tick **poursuit** (âge, pluie, combustion,
    allumage) au lieu de retourner tôt, ce qui restaure la séquence d'aléa ;
    la chance d'allumage utilise `world.difficulty` réel (`0..3`) et non plus
    `Difficulty.NORMAL` codé en dur ; les écritures de feu (vieillissement,
    `checkBurnOut`, allumage autour) déclenchent `FireBlock.onPlace` : tick
    replanifié à `30 + rand(10)` et tirage RNG consommé à chaque écriture,
    comme `Level.setBlock` ; un TNT consumé par le feu est amorcé même quand
    la branche `age` le remplace par du feu.
  - `neighbor_update` porte `FireBlock.updateShape` / `SoulFireBlock.updateShape`
    (hook `NeighborKind::Fire` dans `world/block/mod.rs`) : retrait immédiat du
    feu sans support, réévaluation de l'état avec conservation de l'âge et
    conversion en `soul_fire` sur `#soul_fire_base_blocks` (`soul_sand`,
    `soul_soil`) ; `BaseFireBlock.getState` est appliqué par `placement_state`
    (feu d'âme sur sable/terre des âmes) et `place_fire_at` ne planifie plus de
    tick de feu ordinaire pour un `soul_fire`.
  - `is_flammable` (allumage par la lave) utilise la table exacte
    `ignitedByLava` de `Blocks.java` (264 blocs : planches, bûches/bois,
    feuilles, lits, panneaux, cloches, tapis, bannières…) au lieu de la table
    de combustibilité du feu ; `ignite_chance` est exposé (formule testée).
  - En-tête mis à jour (écarts restants : particules/sons `animateTick` déjà
    couverts par `render::particles_ambient`, `getShape` du feu non modélisé).
- **Tests** : `world::block::fire::` 18 tests dont `table_ignited_by_lava_vanilla`,
  `update_shape_feu_et_feu_d_ame`, `chance_allumage_difficulte` ; les tests de
  tick existants utilisent `set_state_world_no_update` pour isoler le tick
  planifié (la pose `set_state_world` déclenche désormais `updateShape`/`onPlace`
  comme Vanilla). Suite `world::block::` (262 passés, 10 ignorés) verte.

### Moteur/rendu : index O(1) de `chunk_data` (retraits de sections et mises à jour)
- **`render/mod.rs` / `render/draw.rs`** : `Renderer` maintient un index
  `SectionKey → position` (`SectionValueMap<usize>`, `ChunkHasher`) synchronisé
  avec `chunk_data` par deux helpers (`indexed_swap_remove` /
  `indexed_push_restoring`) utilisés par `upload_chunk_mesh`,
  `update_chunk_mesh` et `take_chunk_data`. Les retraits en lot de
  `sync_chunk_meshes` (téléport/déchargement de milliers de sections) ne font
  plus un `iter().position` linéaire par clé (O(R×C)) mais O(1) par retrait ;
  le remplacement en place conserve l'ordre de `chunk_data` et le cache d'ordre
  de dessin, comme avant. L'ancien helper non indexé `push_restoring_index`
  est remplacé (son test de disposition utilise le helper indexé).
- **Mesure** (`bench_chunk_data_removal`, ignoré) : 3000 retraits sur 6000
  sections 1,453 ms → **0,097 ms** (×15) ; le gain croît quadratiquement avec
  le nombre de sections chargées.
- **Tests** : `indexed_chunk_data_maintient_la_carte_des_positions`,
  `remplacement_en_place_conserve_l_ordre_de_chunk_data` ;
  suite `render::draw::tests` (39 tests) verte.

### Moteur/LOD : cache `LodStore` en LRU O(log n) (index `BTreeMap`)
- **`world/lod.rs`** : l'éviction LRU ne reparcourt plus toute la table avec
  un tri complet à chaque insertion à cache plein (`evict_until_fit` était en
  O(n log n) par éviction, soit O(n² log n) sur un rattrapage de streaming) ;
  `LodStore` maintient un index `BTreeMap<(last_used, clé), ()>` synchronisé
  par `get` (rafraîchissement), `insert`, `remove`, `prune_outside`, `clear`
  et `set_budget`. `pop_first()` donne la victime exacte en O(log n), à ordre
  LRU strictement identique (les ex æquo de `last_used` restent départagés par
  la clé, comme l'ancien tri).
- **Mesure** (`bench_lod_store_eviction`, ignoré) : 2048 remplacements à cache
  plein (1024 colonnes, 1785 évictions) 56,37 ms → **0,39 ms** (×143) ;
  remplissage et `get` restent sous la milliseconde.
- **Tests** : `lru_index_synchronise_avec_les_entrees` (rafraîchissements
  `get`, remplacement sans éviction, victime exacte, `remove`/`prune_outside`/
  `set_budget`) ; suite `world::lod::tests` (18 passés, 7 ignorés).

### Worldgen/blocs : bambou fidèle (`growBamboo` rétrograde les feuilles des deux blocs dessous)
- **`world/block/growth.rs`** : `bamboo_plan` reproduit les écritures
  `BAMBOO_LEAVES` de `BambooStalkBlock.growBamboo` : quand le bloc du dessous
  est un bambou déjà feuillé, la nouvelle pousse est `leaves=large` et, si le
  bloc à −2 est aussi du bambou, celui du dessous passe à `leaves=small` et
  celui à −2 à `leaves=none`, dans l'ordre des `setBlock` Java (champs
  `age`/`stage` conservés). En-tête mis à jour (`doVinesSpread` alimentée par
  l'app, dégâts de cactus des mobs portés).
- **Tests** :
  `bambou_pousse_retrograde_les_feuilles_des_deux_blocs_dessous` (3 écritures
  ordonnées, cas sans feuilles → 1 seule pousse) ; suite
  `world::block::growth::` (20 tests) verte.


### Moteur/perf : déduplication O(1) des chunks sales, explosions et registres sculk
- **`world/tick.rs`** : nouveau `DirtyChunks` (`Vec` ordonné + `ChunkSet` à
  hachage rapide) remplaçant `extend_unique`/`Vec::contains` dans tout le tick
  de monde (phases 1 à 7, ticks servis, neighbor updates, bureau de lecture,
  random ticks) : l'ordre d'insertion et le dédoublonnage sont identiques,
  sans coût quadratique quand un tick touche des centaines de chunks.
- **`world/block_entity/explosion.rs`** : `collect_blocks` déduplique les
  positions touchées via `PosSet` en conservant exactement l'ordre d'insertion
  Vanilla (plus de `Vec::contains` linéaire sur la coquille 16³).
- **`world/block_entity/sculk_{sensor,shrieker,catalyst}.rs`** : fusion des
  positions du cache monde et du registre par `extend` + `sort`/`dedup` au
  lieu d'un `contains` linéaire par entrée.
- **Mesure** (`bench_dirty_chunks_vs_vec_contains`, ignoré) : 768 clés,
  `Vec::contains` 0,1079 ms → `DirtyChunks` 0,0111 ms (×9,7).
- **Tests** : `dirty_chunks_meme_ordre_que_vec_contains` ; suites
  `world::tick::` (26), `world::block_entity::` (359) et `sculk_` (53) vertes.

### Moteur/LOD : itération du périmètre d'anneau en O(8r)` (streaming et colonnes lointaines)
- **`world/streaming.rs`** : `ring_columns` ne balaie plus le carré complet
  `(2r+1)²` pour filtrer le périmètre à chaque anneau (somme en O(R³) sur un
  balayage LOD complet) ; l'itérateur émet directement les `8r` colonnes du
  bord (lignes `dx = ±r` complètes, colonnes intérieures réduites à
  `dz = ±r`) dans **exactement** le même ordre `dx` puis `dz` croissants,
  sans allocation. Gain sur le balayage des anneaux LOD (jusqu'à 90+
  chunks) et le maillage par anneaux.
- **Tests** : `ring_columns_fast_matches_full_square_filter` (équivalence
  exacte de séquence avec le filtrage de référence pour plusieurs centres et
  rayons 0..=5) ; suites `world::streaming::` et `render::lod_render::`
  (13 tests) vertes.

### Persistance/pêche : état complet du bouchon, PRNG visuel, particules et pitch
- **`saves.rs`** : `SavedFishing` persiste désormais aussi la vitesse du
  bouchon, la physique active, `bobbing`, `out_of_water`, `bobber_life`,
  `player_luck`, l'entité ferrée (`item`/`mob`), le PRNG du flux visuel
  (`fx_rng`), le pitch de touche et la file de particules en attente
  (`SavedFishingParticle`), avec rétrocompatibilité : les anciennes
  sauvegardes sans ces clés reprennent les valeurs par défaut (pitch 1.0,
  PRNG visuel dérivé de la graine, aucune particule, aucune entité ferrée).
- **`world/fishing.rs`** : accesseurs bornés pour la persistance
  (`visual_rng`/`set_visual_rng`, `set_bite_sound_pitch`,
  `particles_snapshot`/`restore_particles`) sans toucher au PRNG de jeu ;
  `bobber_prev_pos` est recalé sur la position restaurée.
- **Tests** : `saved_fishing_old_json_defaults_and_state_roundtrip` et
  aller-retour complet de `entities_round_trip_villager_item_boat_boss` ;
  suite `world::fishing::` (24 tests) verte.

### Inventaire créatif : onglet Search agrégé depuis les onglets (`getSearchTabDisplayItems`)
- **`container/creative.rs`** : l'onglet Search n'expose plus tout le registre
  (1254 items dont les 7 hors onglet) mais l'agrégat dédoublonné (item +
  variante) des `getSearchTabDisplayItems()` de tous les autres onglets dans
  l'ordre du registre (`CreativeModeTabs.java` l.1099-1111,
  `ItemStackLinkedSet.createTypeAndTagSet`), soit 1292 piles : les variantes
  de peinture et de `light` sont conservées dans la liste et dans les
  résultats filtrés ; les items hors de tout onglet (`bundle`, œufs de boss,
  `filled_map`, `knowledge_book`, `petrified_oak_slab`, `written_book`) ne
  sont plus accessibles par Search, comme en Vanilla. L'en-tête des œufs
  d'apparition est aligné sur la teinte déjà portée par `render/item_tint`.
- **Tests** : `tab_counts_match_java_accept_lists`,
  `every_item_is_reachable_and_without_tab_are_documented`,
  `grid_pages_and_scroll`, `search_filters_by_name_and_display_name` mis à
  jour (agrégat 1292, exclusions, variantes filtrées) ; suite
  `container::creative` (16 tests) verte.

### Gameplay/UI : restes de recette jetés si l'inventaire est plein et chiffres dans l'éditeur de panneau
- **`container/mod.rs`** : `Container::craft_overflow` / `take_craft_overflow` :
  lorsqu'un reste de recette (`Recipe.getRemainingItems`, ex. bol d'un ragoût
  suspect, seau d'un gâteau) ne peut être rendu ni à la grille ni à
  l'inventaire plein, il est conservé avec ses métadonnées au lieu d'être
  perdu ; `App::finish_container_action` le lâche au sol
  (`ResultSlot.onTake` → `player.drop(remainder, false)`).
- **`app/keyboard.rs` / `app/containers.rs`** : les touches `1-9` sont routées
  via `App::on_container_digit_key` : dans l'éditeur de panneau
  (`SignEditScreen`) le chiffre est saisi dans la ligne active
  (`on_container_text`), ailleurs l'échange hotbar `ClickType.SWAP` reste
  inchangé (limitation documentée supprimée).
- **Tests** : `craft_overflow_conserve_les_restes_quand_l_inventaire_est_plein`,
  `sign_editor_digit_keys_type_instead_of_hotbar_swap`,
  `finish_container_action_drops_craft_overflow` ; suite `container::`
  (261 tests) verte.

### Worldgen/structures : `block_entity_modifier: append_loot` des processeurs JSON (trail ruins)
- **`world/gen/structure/template.rs`** : `Processor::JsonRule` applique
  désormais `AppendLoot.apply` lorsqu'une règle avec `block_entity_modifier
  append_loot` matche : le NBT existant du bloc est copié (ou créé), `LootTable`
  reçoit l'identifiant complet (`minecraft:archaeology/trail_ruins_common` /
  `trail_ruins_rare`, préfixe `minecraft:` ajouté si absent) et `LootTableSeed`
  le `nextLong()` du `RandomSource` positionnel du bloc (`Mth.getSeed(pos)`),
  après les prédicats et dans le même flux RNG qu'en Java. Le NBT est propagé
  par `process_with_nbt` / `process_with_random_and_nbt` (et `CappedDelegate`)
  jusqu'à `processed`, puis au block entity `brushable_block` matérialisé par
  `materialize_block_entity_nbt` : les sables/graviers suspects des ruines de
  sentier portent donc leur table de butin et un tirage déterministe.
- **Tests** : `json_rule_append_loot_ecrit_table_et_graine_dans_le_nbt`
  (table, graine égale au `nextLong` positionnel, conservation du NBT existant,
  préfixe `minecraft:`) ; suites `structure::template` et
  `tests_structures` (58 tests) vertes.

### Moteur/physique : contours d'interaction Vanilla des plantes et petits blocs (`getShape`)
- **`physics/collision.rs`** : `interaction_outline_for_state` porte désormais les
  formes `VoxelShape` exactes de `BlockBehaviour.getShape` (constantes
  `Block.box` Java 1.20.1, en 1/16) pour les blocs à collision vide :
  - torches au sol (`TorchBlock.AABB` 6..10 × 0..10 × 6..10) et torches
    murales (`WallTorchBlock.AABBS` tournées par `facing`, y 3..13/16) ;
  - plaques de pression (1..15/16, hauteur 1/16 ou 1/32 pressée) ;
  - boutons (`ButtonBlock` : 10/16 × 2/16, 1/16 pressé, sol/plafond selon
    l'axe du `facing`, mural) et levier (`LeverBlock` : mur/sol/plafond) ;
  - échelles (`LadderBlock`, 3/16 contre la face), lianes (`VineBlock`, union
    des faces attachées, cube plein si aucune) et lichen lumineux
    (`MultifaceBlock`, 6 faces) ;
  - plantes : herbe/`fern`/buisson mort, fleurs simples (`FlowerBlock`),
    pousses, pot de fleur/`potted_*`, bambou pousse, baie sucrée par âge,
    canne à sucre, nénuphar, herbes marines, spore/blossom, racines
    suspendues, petite dripleaf, lianes des cavernes, pétales roses ;
  - cultures : blé/carottes/pommes de terre/betteraves par âge
    (`CropBlock.SHAPE_BY_AGE`), tige de citrouille/melon + tige attachée
    orientée, nether wart, fleur de torche, pitcher (basse/haute par âge),
    propagule de palétuvier (suspendue ou non) ;
  - coraux : plants, fans et fans muraux orientés ; tige de grande dripleaf.
  Les plantes sont désormais ciblables au réticule et minables comme en
  Vanilla (`ClipContext.Block.OUTLINE`), sans changer les boîtes de collision.
- **`world/raycast.rs`** : test `dalle_et_plante_ciblables` (herbe haute ciblée
  à 0,625 bloc, traversée au-dessus de sa boîte ; soutien par terre pour que
  `updateShape` ne la casse pas) ; nouveaux tests
  `contours_interaction_plantes_et_petits_blocs` et
  `contours_interaction_torche_plaque_bouton_levier` (formes exactes par état).

### Rendu/particules : teinte `TerrainParticle` fidèle, frames `pickSprite` et coffre de l'Ender
- **`render/particles.rs`** : `block_break_color` renvoie le gris neutre Vanilla
  `0,6` (`TerrainParticle` : `rCol = gCol = bCol = 0.6F`, puis `BlockColors ×
  0,6` sauf `grass_block`) au lieu d'une palette par mots-clés inventée ; la
  teinte de biome reste appliquée par `spawn_block_break_tinted`
  (`spawn_block_break` → `0,6` neutre). Les particules `Splash` et
  `CampfireSmoke`/`CampfireSignalSmoke` utilisent leur `pickSprite` complet
  (`splash_0..3`, `big_smoke_0..11`) au lieu de la seule frame 0, avec tirage
  de frame à la naissance comme Vanilla.
- **`render/particles_ambient.rs`** : ajout de `EnderChestBlock.animateTick`
  (`ender_chest` dans la table dense + 3 particules `PORTAL` par tick avec les
  coordonnées/vitesses et l'ordre de tirages Java).
- **Tests** : `block_break_color_is_deterministic`,
  `toutes_les_frames_animees_existent` (frames `pickSprite` et diversité) et
  `coffre_de_l_ender_emet_trois_particules_portail` verts ; suites
  `render::particles` et `render::particles_ambient` vertes.

### Butin : graines des coffres de structures procédurales (sans changer la séquence d'aléa)
- **`desert_pyramid`, `jungle_temple` (coffre + distributeur), `nether_fortress`,
  `stronghold`, `ocean_ruin`** : le `rng.next_long()` déjà consommé par le
  worldgen est désormais capturé et transmis via
  `set_chest_loot_with_seed` (au lieu d'être jeté), donc le conteneur reçoit son
  `LootTableSeed` Java. La consommation RNG reste **identique** (même nombre
  d'appels, même ordre) : aucun golden de worldgen n'est décalé.
- **Écarts restants documentés** : les marqueurs de données des pièces à
  template (`igloo`, `shipwreck`, `end_city`, `woodland_mansion`), le coffre
  enterré et les coffres génériques `LayoutPiece::post_process` ne consomment
  pas encore de graine (tirage au RNG du monde, graine 0) ; `register_pending`
  garde donc 0 pour ces sites.

### Butin : `LootTableSeed` des conteneurs aléatoires (graine Java, templates, persistance, import/export)
- **États conteneurs** (`chest.rs`, `barrel.rs`, `dispenser.rs`, `shulker_box.rs`) :
  nouveau champ `loot_table_seed` (`RandomizableContainerBlockEntity.lootTableSeed`).
  `unpack_loot_*` utilise la graine non nulle via `seed_to_rng` (sans consommer
  le RNG du monde, comme `LootContext.Builder.withOptionalRandomSeed`), puis
  remet la graine à 0 ; une graine nulle garde le RNG ambiant et met à jour
  l'état du RNG appelant. La graine accompagne le tirage dans
  `fill_slots_drops` (mélange/découpage déterministes). Le coffre simple
  n'utilise que ses 27 slots accessibles (`slot_count()`), le double 54
  (`ChestBlock.getContainer`).
- **`world/block_entity/pending_loot.rs`** : la carte d'attente porte
  `PendingLoot { table, seed }` ; nouvelles API `set_pending_chest_loot_with_seed`,
  `take_pending_chest_loot_entry`, `pending_chest_loot_entry` (les anciennes
  restent compatibles, graine 0). Tous les transferts vers coffre, tonneau,
  distributeur, boîte de shulker et bloc suspect conservent la graine
  (`mod.rs`, `explosion.rs`, `dispenser.rs`, `app/containers.rs`,
  `world/world.rs`).
- **Templates / structures** (`gen/structure/template.rs`, `piece.rs`,
  `runtime.rs`, `manager.rs`, `block_entity/structure.rs`) : le
  `LootTableSeed = random.nextLong()` tiré par `StructureTemplate.placeInWorld`
  pour tout `RandomizableContainerBlockEntity` avec NBT est désormais écrit
  dans le compound transmis (`LootTableSeed`) **et** passé au coffre en attente
  (`StructureWorld::set_chest_loot_with_seed`), au lieu d'être jeté ;
  `block_entity_from_nbt` / `block_entity_to_nbt` lisent et réécrivent la
  graine (`write_loot_table`), y compris pour les templates capturés.
- **Persistance native** (`world/block_entity/mod.rs`) : `loot_table_seed` est
  écrit dans `block_entities.json` quand une table est en attente et relu par
  `from_saved` (0 si la table est absente/orpheline) ; les fusions de double
  coffre et la séparation à la casse propagent la graine.
- **Import/export Java** (`world/java_block_entities.rs`, `app/java_import.rs`) :
  `LootTableSeed` est décodé pour coffre/tonneau/coffre piégé/conteneur/boîte de
  shulker (import dans l'état moteur) et réécrit à l'export par
  `write_loot_fields` (retiré quand la graine vaut 0), au lieu d'être conservé
  passivement dans le NBT brut.
- **Tests** :
  `loot_table_seed_persiste_transfere_et_rend_le_tirage_deterministe`
  (persistance JSON, tirage identique à graine égale sans consommation du RNG
  monde, transfert `pending_loot`) ; test template étendu (graine écrite dans
  le NBT et transmise au coffre).

### Butin : répartition `LootTable.fill` fidèle (mélange des cases, découpage des piles)
- **`minecraft_data/loot.rs`** : `fill_slots_drops` prend désormais le RNG et
  reproduit `LootTable.fill` / `getAvailableSlots` / `shuffleAndSplitItems` :
  mélange `Util.shuffle` des cases vides disponibles, découpage aléatoire des
  piles > 1 (`nextInt(0, size-1)`, `split(nextInt(1, count/2))`, arbitrage
  `nextBoolean` sur chaque moitié, arrêt dès qu'il n'y a plus de place), puis
  mélange final des piles et affectation par `list.remove(list.size()-1)`.
  Les métadonnées (`ItemMeta`) suivent chaque moitié découpée. Le générateur
  reste le RNG déterministe du moteur (écart documenté avec le LCG Java).
- **Coffres / tonneaux / distributeurs / boîtes de shulker** : le tirage
  passe le RNG du tirage à `fill_slots_drops` (les cases occupées restent
  intactes).
- **Tests** : `fill_slots_decoupe_melange_et_repartit_comme_vanilla`,
  `fill_slots_respecte_les_slots_occupes` ; suite `minecraft_data::loot::tests`.

### Gameplay/règles : `forgiveDeadPlayers`, `maxCommandChainLength` et `globalSoundEvents` câblées
- **`entity/mob.rs`** : `Mob::on_player_died()` reproduit `NeutralMob.playerDied`
  pour les six espèces `NeutralMob` 1.20.1 (`Wolf`, `EnderMan`, `IronGolem`,
  `Bee`, `PolarBear`, `ZombifiedPiglin`) : colère persistante, cible et
  `lastHurtByMob` effacés. `App::check_player_death` l'appelle sur tous les
  mobs quand `forgiveDeadPlayers` est actif (désactivée : la colère reste).
- **`world/world.rs` / `world/tick.rs` / `app/frame.rs` / `command/commands.rs`** :
  `World::max_command_chain_length` (défaut Vanilla 65 536), synchronisé depuis
  `/gamerule maxCommandChainLength`, borne les commandes de blocs/fonctions en
  attente et dépliées par tick ainsi que les boucles de l'app et le traceur
  `/debug function` ; 0 désactive toute commande, valeurs négatives ramenées à 0.
- **`app/mod.rs`** : `play_level_event_sound` (1023/1028/1038/1503/3000/3001)
  applique le rayon de 64 blocs de `ServerLevel.levelEvent` et la règle
  `globalSoundEvents` pour `globalLevelEvent` (avec noms `sounds.json` exacts :
  `entity.wither.spawn`, `entity.ender_dragon.death`, `block.end_portal.spawn`,
  `block.end_portal_frame.fill`, `block.end_gateway.spawn`,
  `entity.ender_dragon.growl` et leurs volumes/pitches Vanilla).
- **Écarts documentés** (`gamerules.rs`) : `disableElytraMovementCheck`
  (anti-triche réseau) et `spectatorsGenerateChunks` (règle dormante en Java
  1.20.1) restent persistées sans effet moteur.
- **Tests** : `forgive_dead_players_efface_la_colere_des_mobs_neutres`,
  `max_command_chain_length_borne_les_commandes_en_attente`,
  `evenements_de_niveau_borne_64_et_global_sound_events`.

### Audio/End : événements de niveau 3000/3001/1503/1023/1028/1038
- **`entity/boss.rs`** : `EndDragonFight.set_dragon_killed` émet
  `FightEvent::LevelEvent { id: 3000 }` à la position de la passerelle avant
  `SpawnGateway` (`EndDragonFight.spawnNewGateway`).
- **`app/mobs.rs`** : `apply_fight_events` traite désormais `LevelEvent` :
  3000 émet `EXPLOSION_EMITTER` au centre du bloc + `block.end_gateway.spawn`
  (volume 10, pitch `(1 + (r−r)×0,2)×0,7`), 3001 joue
  `entity.ender_dragon.growl` (volume 64, pitch `0,8 + r×0,3`). Les sons de
  boss `WitherSpawn`/`DragonDeath` passent par les événements globaux 1023/1028
  (noms, volumes 1/5 et règle `globalSoundEvents`) au lieu de l'ambiance/de la
  mort générique du mob.
- **`app/gameplay.rs`** : insertion d'un œil de l'Ender dans un cadre de
  portail : `levelEvent 1503` (`block.end_portal_frame.fill` + 16 particules
  `SMOKE` aux coordonnées Vanilla `(5 + r×6)/16`, y + 0,8125) remplace le son
  de pose générique ; activation du portail : `globalLevelEvent 1038`
  (`block.end_portal.spawn` au centre) remplace le repli `block.portal.trigger`.
- **Tests** : `fight_death_spawns_exit_portal_gateway_and_egg_once` vérifie
  l'émission de `LevelEvent(3000)` ; suites `command_block` (22),
  `level_event` (5), `world::tick` et `app::` ciblées vertes.


### Moteur mesher : passe extras pilotée par masque par rangée (×62 sur le balayage)
- **`world/mesher/greedy.rs`** : `MeshGrid` construit en même temps que la
  grille un masque `extras` (`u16` par rangée `(y, z)`, bit `x`) à partir du
  drapeau déjà précalculé par palette (bloc non cubique ou porteur de fluide,
  waterlogging compris), recyclé dans le pool `GridArrays` comme les autres
  tampons. Accesseurs `extras_row_mask` / `grid_row`.
- **`world/mesher/mod.rs`** (`emit_section_extras`) : la passe n'itère plus les
  4 096 cellules de chaque section avec `needs_extras` (index + lecture) mais
  seulement les bits levés du masque, dans le même ordre `y → z → x` ; les
  quads émis sont identiques octet pour octet (tests de non-régression du
  mesher et goldens verts). Sur un chunk généré réel (fenêtre de 4 sections),
  le balayage seul passe de 4,702 ms à 0,075 ms pour 200 fenêtres (×62,7,
  mesure reproductible) ; sur le maillage complet d'une colonne, gain modeste
  (~2 à 5 %, dominé par la grille et les quads greedy).
- **Tests** : `masque_extras_equivaut_a_needs_extras_sur_chunk_genere`
  (équivalence exhaustive sur toutes les fenêtres d'un chunk généré),
  `bench_extras_masque_par_rangee` (mesure `#[ignore]` avant/après) ; suite
  `world::mesher` (91 passés) verte.

### Moteur/physique : pose du joueur (`Player.updatePlayerPose`), rampement et collision à la hauteur de la pose
- **`physics/player.rs`** : nouveau `PlayerPose` (`Standing`/`Crouching`/`Swimming`/
  `FallFlying`/`SpinAttack`) avec hauteurs et eye-heights Vanilla (`Player.POSES`
  0,6×1,8 / 0,6×1,5 / 0,6×0,6, œil 1,62 / 1,27 / 0,4) ; `PlayerPhysics` porte
  `pose` et `auto_spin_attack` (riptide renseigné par l'app), et
  `update_player_pose` reproduit `Player.updatePlayerPose` en fin de tick
  (`canEnterPose` sur l'AABB dégonflée de `1e-7`, pose préférée selon vol
  plané/nage/riptide/accroupi/debout, repli `CROUCHING` puis `SWIMMING` si
  l'espace manque). Le joueur **rampe** donc sous un plafond de 1 bloc (nage
  visuelle hors eau, `is_visually_swimming`/`is_visually_crawling`) et
  s'accroupit automatiquement sous une dalle haute, sans touche accroupi.
  `swim_amount` suit désormais la pose visuelle (`isVisuallySwimming`) et non
  le seul drapeau `isSwimming`, dont la mise à jour suit exactement
  `Entity.updateSwimming` (branche « déjà en nage » vs entrée sous l'eau avec
  bloc d'eau aux pieds). `eye_height`/`player_height`/`aabb` lisent la pose.
- **`physics/collision.rs`** : `resolve_collision_ctx_height`,
  `try_step_up_ctx` et `maybe_back_off_from_edge_height` prennent la hauteur
  d'AABB courante ; la résolution de collision du joueur utilisait auparavant
  `PLAYER_HEIGHT` (1,8) en toutes circonstances, y compris accroupi ou en
  nage. Les enveloppes publiques `resolve_collision*`/`maybe_back_off_from_edge`
  gardent 1,8 (tests existants).
- **`app/gameplay.rs` / `app/frame.rs` / `app/mobs.rs`** : l'app transmet
  `auto_spin_attack`, le visuel joueur lit `is_visually_swimming()` et
  `is_crouching()` (pose) au lieu des entrées brutes, et les AABB joueur
  (ramassage d'items, poussées de blocs, explosions) ainsi que le statut
  d'eau utilisent `player_height()`/`eye_height()` ; balayage d'attaque et
  rayonnements/regards des mobs (`entity/mob.rs`, `entity/xp_orb.rs`,
  `entity/ai/entity_view.rs`) lisent l'eye-height et la hauteur de pose du
  joueur (les quelques constructeurs de projectiles qui ne reçoivent qu'un
  point d'œil gardent le 1,62 documenté).
- **Écarts documentés** : `Pose.SLEEPING` n'est pas posée par la physique (le
  sommeil fige le joueur hors tick) ; `canEnterPose` ne teste que les blocs
  (pas de collision entité-à-entité pour le joueur dans ce moteur) ; le
  passager garde sa pose précédente pendant la monte.
- **Tests** : `rampe_sous_plafond_un_bloc_avec_collision_06`,
  `accroupissement_force_sous_dalle_haute`,
  `plafond_deux_blocs_laisse_debout_et_accroupi_volontaire` ; suites
  `physics::` (104), `entity::ai::` (37), `xp_orb` (15), `witch` (13),
  `goat` (8), `axolotl` (15), `crossbow` (2) vertes.

### Gameplay : sac (`BundleItem`) — contenu, clics, icône, barre et destruction
- **`container/bundle.rs`** (nouveau) : portage fidèle de `BundleItem`
  (1.20.1) : poids Vanilla (`64 / maxStackSize`, sac emboîté `4 + contenu`,
  ruche/nid habité 64), capacité 64, `add` avec fusion `isSameItemSameTags`
  et remontée en tête, `removeOne` (pile de tête entière), `dropContents`
  dans l'ordre de `Items`, refus des boîtes de shulker
  (`Item.canFitInsideContainerItems`), `getFullnessDisplay`, barre
  (`1 + 12 × poids / 64` plafonnée à 13, couleur `Mth.color(0.4,0.4,1)`),
  et `destroyed_drops` (`onDestroyed` au feu/lave/cactus/explosion).
  Le contenu vit dans `ItemMeta::bundle_items` (`BlockEntityItem` sans
  `Slot`) sérialisé dans la liste NBT **racine** `Items` (avec métadonnées
  imbriquées récursives et `Damage`).
- **`minecraft_data/item_meta.rs`** : champ `bundle_items`, lecture/écriture
  `Items` raciné (sans toucher aux `Items` à `Slot` d'un autre item),
  suppression de `Items` quand le sac est vidé, `bundle_content_weight`,
  `beehive_has_bees` (liste `Bees` non vide) ; `grindstone` conserve le
  contenu lors du retrait des enchantements.
- **`container/mod.rs`** : interception `SECONDARY` de
  `AbstractContainerMenu.tryItemClickBehaviourOverride` — sac sur le
  curseur (`overrideStackedOnOther` : vider d'un exemplaire / ranger depuis
  le slot) et sac dans le slot (`overrideOtherStackedOnMe` : ressortir la
  pile de tête / ranger le curseur), avec transfert de `ItemMeta` et sons
  `item.bundle.insert` / `item.bundle.remove_one` (`pending_bundle_sound`
  consommé par `app/containers.rs`, pitch `0.8 + rand × 0.4`).
- **`app/gameplay.rs` / `app/frame.rs` / `app/containers.rs`** :
  `BundleItem.use` vide le sac au sol (`item.bundle.drop_contents`,
  `Stats.ITEM_USED`, sac vide → `fail`) ; un sac détruit par feu/lave/cactus
  (`App::update_items`) ou par explosion (`app/frame.rs`) relâche ses piles
  à sa position avec `pickupDelay = 0` (`ItemUtils.onContainerDestroyed`).
- **`render/item_atlas.rs` / `ui/tooltip.rs` / `ui/hud.rs` / `ui/container.rs`** :
  icône `bundle_filled` quand le sac n'est pas vide (`models/item/bundle.json`
  override `filled`), ligne grise `item.minecraft.bundle.fullness` (`poids/64`),
  et barre de remplissage aux mêmes coordonnées que la durabilité
  (`draw_item_bar`, hotbar et slots).
- **Écarts documentés** : la recette expérimentale (`BundleRecipeProvider`)
  n'est pas dans les données Prismarine par défaut (le sac reste accessible
  par `/give`, l'import Java et le pack expérimental `bundle`) ; un `id`
  inconnu dans un sac importé est ignoré ; les champs NBT imbriqués inconnus
  d'une pile rangée depuis l'inventaire ne sont pas préservés au-delà des
  champs connus d'`ItemMeta` (un `raw_tag` importé l'est) ; le son de sac
  utilise le RNG xorshift du joueur.
- **Tests** : `container::bundle::tests` (9 : poids/capacité, fusion/ordre,
  troncature/shulker, ruche, ordre de vidage, NBT racine imbriqué, icône +
  infobulle, destruction), `container::tests::clic_droit_sac_range_et_ressort`,
  `app::gameplay::tests::use_sac_vide_contenu_au_sol` ; suites
  `container::` (259), `minecraft_data::item_meta` (39),
  `render::item_atlas` (26), `ui::tooltip` (15) vertes.

### Rendu/particules : particules d'ambiance de biome et types simples restants
- **`world/gen/biome.rs`** : `BiomeEffects.ambient_particle`
  (`AmbientParticleSettings` : `option`, `probability`, `can_spawn`) lu depuis
  `effects.particle` des JSON de biome ; les quatre biomes du Nether Vanilla
  (`soul_sand_valley` ash, `basalt_deltas` white_ash, `crimson_forest`
  crimson_spore, `warped_forest` warped_spore) exposent leurs seuils exacts.
- **`render/particles.rs`** : nouveaux `ParticleKind` et constructeurs fidèles
  `Poof` (`ExplodeParticle`, sprites `poof.json`), `EnchantedHit`
  (`CritParticle.MagicProvider`), `Nautilus` (`EnchantmentTableParticle`),
  `InstantEffect` (`SpellParticle.InstantProvider`), `BubblePop`
  (`BubblePopParticle`, `yd -= 0.008` direct), `Underwater`/`CrimsonSpore`/
  `WarpedSpore` (`SuspendedParticle`, `y - 0.125`), `WhiteAsh`
  (`WhiteAshParticle`), `FallingNectar` (`DripParticle`), `GlowSquidInk`
  (`SquidInkParticle.GlowInkProvider`), `Scrape` et `Dolphin`
  (`SuspendedTownParticle`). Correction au passage de `Ash` (`BaseAshSmokeParticle`
  `scale = 1.0`, durée 20..100, largeur 0.15..0.3, gris `r·0.5`).
  `ParticleSystem::spawn_biome_ambient` construit les particules d'ambiance
  sur le RNG d'ambiance fourni, sans toucher au flux `rng` des spawns.
- **`render/particles_ambient.rs`** : `ClientLevel.doAnimateTick` émet la
  particule d'ambiance du biome (`nextFloat() <= probability`, position
  `bloc + (nextDouble, nextDouble, nextDouble)`) sauf si l'état a une forme de
  collision pleine (`block_collision_boxes_for_state`, exacte en headless).
- **`command/commands.rs`** : `/particle` résout désormais tous les types
  simples de `ParticleTypes` ajoutés (`poof`, `enchanted_hit`, `nautilus`,
  `instant_effect`, `bubble_pop`, `underwater`, `crimson_spore`,
  `warped_spore`, `white_ash`, `falling_nectar`, `glow_squid_ink`, `scrape`,
  `dolphin`, `witch`, `flash`) ; `witch`/`flash` passent par le constructeur
  exact (`SpellParticle.WitchProvider` sur le RNG de particule, `OverlayParticle`
  à vitesse nulle).
- **Écarts documentés** : un type d'ambiance de datapack hors des quatre noms
  Vanilla est ignoré ; les RNG restent les xorshift déterministes du moteur ;
  `SpellParticle` hors champ de vision (lunette) n'est pas modélisé comme
  auparavant ; `Scrape`/`EnchantedHit` via `/particle` gardent les tirages
  propres du moteur.
- **Tests** : `particules_simples_complementaires_1_20_1`,
  `particules_ambiance_biome_formules`,
  `biome_ambient_emet_les_particules_du_biome`,
  `biome_ambient_respecte_la_forme_pleine`,
  `particules_ambiance_des_biomes_vanilla`, `particle_kind_couvre_...` ;
  suites `render::particles` (94 passés) et `world::gen::biome` vertes.

### Commandes/rendu : `/particle` couvre tous les types simples portés
- **`command/commands.rs` (`particle_kind`)** : résolution complète des noms
  de `ParticleTypes` 1.20.1 sans option vers leur `ParticleKind` exact :
  `spit`, `end_rod`, `fishing`, `sneeze`, `cloud`, `composter`,
  `bubble_column_up`, `current_down`, `cherry_leaves`, `mycelium`,
  `egg_crack`, `sonic_boom`, `sculk_charge_pop`, `spore_blossom_air`,
  gouttes/chutes/impacts (`dripping_*`, `falling_*`, `landing_*`,
  `falling_spore_blossom`).
- **Corrections de fidélité** : `reverse_portal` produisait `Portal` au lieu
  de `ReversePortal` ; `dripping_dripstone_water` retombait sur
  `DrippingWater` au lieu de `DrippingDripstoneWater` ; `dripping_lava`/
  `dripping_dripstone_lava` sont désormais résolus.
- **Écarts documentés** : les types à options (`vibration`, `shriek`,
  `sculk_charge`, `firework`, `block`, `dust`, `item` — portés par
  `ParticleArg`) et les types sans équivalent moteur (`poof`,
  `enchanted_hit`, `nautilus`, `glow_squid_ink`, `warped_spore`, `scrape`…)
  restent refusés explicitement, sans particule inventée.
- **Test** : `particle_kind_couvre_les_types_portes_et_distingue_les_variantes`.

### Persistance moteur : projectiles vivants dans `entities.json`
- **`saves.rs`** : nouveau `SavedProjectile` (flèches, trident, flèche
  spectrale, œuf, boule de neige, perle de l'Ender, potion, bouteille d'XP,
  œil de l'Ender, crocs d'Évoker, boules de feu, projectile/boule de feu de
  dragon, projectile de shulker, crâne du Wither, crachat de lama, fusée de
  feu d'artifice) avec les champs Vanilla de `Projectile`/`Entity` et les
  données par espèce (`PotionContents`, `Fireworks`, `ItemMeta` de l'œil,
  `Loyalty`/`Impaling`/`Channeling`, `shotFromCrossbow`, `pierce_level`,
  cible et delta du projectile de shulker, cible de l'œil de l'Ender,
  puissance des boules de feu…), plus les sous-structures sérialisées
  (`SavedPotionContents`, `SavedFireworks`, `SavedFireworkExplosion`,
  `SavedPotionEffectInstance`). `SavedEntities::projectiles` est
  `serde(default)` : les anciens `entities.json` restent lisibles.
- **`entity/projectile.rs`** : conversions `SavedProjectile::from_projectile`
  / `to_projectile` (accès aux champs privés, `Face` et `MobKind` par nom,
  espèces inconnues ignorées sans panic) ; les files transitoires
  (particules, impacts/événements d'un tick, entités percées par index,
  `launch_sound_due`, `removed`) sont remises à zéro, `rng`/`fx_rng`,
  `prev_position`/`prev_yaw`/`prev_pitch` et les compteurs sont restaurés.
- **`app/mobs.rs`** : `native_entities_snapshot` capture les projectiles non
  retirés, `restore_native_entities` remplace le registre par les projectiles
  relus, et `reset_native_dynamic_state` vide désormais aussi le registre de
  projectiles au changement de monde.
- **Écarts documentés** : `owner_index` reste un index de la slice `mobs` au
  moment de la sauvegarde (aligné sur l'ordre restauré des mobs vivants) ;
  `pierced_mobs`/`crossbow_killed_mobs` (index transitoires) ne sont pas
  persistés ; les projectiles de boss (`Arrow`/`WitherSkull` hors registre)
  gardent leur persistance propre.
- **Tests** : `saves::tests::projectiles_persistes_roundtrip_natif` (toutes
  les données par espèce, JSON, espèce inconnue, ancien fichier sans clé),
  `app::mobs::tests::projectiles_vivants_traversent_entities_json`
  (snapshot → JSON → reset → restauration).


### Rendu particules : constructeur `SpellParticle` exact (sorts, cloche, nuage) et particules `WITCH`
- **`render/particles.rs`** :
  - nouveau `ParticleKind::Witch` (`ParticleTypes.WITCH`,
    `SpellParticle.WitchProvider`) : sprites `spell_7 → spell_0`, teinte
    `(f, 0, f)` avec `f = rand × 0.5 + 0.35` tirée par particule ;
  - `spawn_spell_particle(position, rgb, ambient)` et
    `spawn_witch_particle` partagent le constructeur exact de
    `SpellParticle` (`xd = 0.5 − rand`, `zd = 0.5 − rand`, `yd = g × 0.2`,
    `xd/zd × 0.1` si `r == 0 && b == 0`, durée `8/(r·0.8+0.2)`, taille
    `0.15..0.30`, gravité `-0.1`, friction `0.96`) précédemment dupliqué
    dans `spawn_living_entity_effect_particle` ;
  - les sorts de `SpellcasterIllager` (Evoker/Illusioner), les particules de
    cloche (`BellBlockEntity.showBellParticles`) et le nuage d'effet
    (`AreaEffectCloud`, `ENTITY_EFFECT` avec la couleur en arguments de
    vitesse) utilisent désormais ce constructeur au lieu d'une vitesse nulle.
- **`app/mobs.rs` / `app/frame.rs` / `app/containers.rs`** : câblage de
  `spawn_spell_particle` / `spawn_witch_particle` pour ces émetteurs.
- **Écarts documentés** : `ParticleTypes.EFFECT` / `INSTANT_EFFECT` (potions
  jetées, `setColor` + `setPower`) restent approchées par `EntityEffect`
  avec une vitesse explicite ; `WitchProvider` conserve le tirage xorshift
  `ambient_rng`.
- **Test** : `spell_particle_sorts_cloche_et_nuage` ; suite
  `render::particles::tests` (60) verte.

### Gameplay/rendu : particules d'effets de statut autour des entités et sprites `effect_*`
- **`entity/effect.rs`** : `living_entity_effect_color` (port de
  `PotionUtils.getColor(Collection<MobEffectInstance>)` utilisé par
  `LivingEntity.updateInvisibilityStatus` : moyenne pondérée par
  `amplifier + 1` des couleurs des effets **visibles**, `0` si aucun effet
  visible) et `all_effects_ambient` (`areAllEffectsAmbient` : tous les effets
  visibles ambiants, effets sans particules ignorés).
- **`render/particles.rs`** :
  - nouveau `ParticleKind::AmbientEntityEffect` (`AMBIENT_ENTITY_EFFECT`,
    `SpellParticle.AmbientMobProvider`) : alpha initial `0.15`, gravité
    `-0.1`, friction `0.96`, taille `0.15..0.30`, durée
    `8 / (r·0.8 + 0.2)`, sans collision, sprites `effect_7 → effect_0` ;
  - `EntityEffect` corrigé vers `effect_7 → effect_0` (les assets 1.20.1
    `entity_effect.json`/`ambient_entity_effect.json` référencent
    `effect_*`, pas `generic_*`) ;
  - `tick` : `SpellParticle.tick` remonte l'alpha vers 1 par
    `alpha += (1 − alpha) × 0.05` pour `EntityEffect` et
    `AmbientEntityEffect` ;
  - `spawn_living_entity_effect_particle` reproduit le tirage client de
    `LivingEntity.tickEffects` (invisible → `nextInt(15) == 0`, sinon
    `nextBoolean` ; ambiant → `& nextInt(5) == 0`, tirage toujours consommé)
    et le constructeur `SpellParticle` (vitesses issues des canaux de couleur,
    `yd × 0.2`, `xd/zd × 0.1` si rouge et bleu nuls, position
    `getRandomX(0.5)`/`getRandomY()`/`getRandomZ(0.5)`) sur le flux visuel
    `ambient_rng` ;
  - `/particle ambient_entity_effect|entity_effect` mappés sur leurs types
    réels au lieu de `Glow`.
- **`app/frame.rs` / `app/mobs.rs`** : émission par tick des particules
  d'effets de statut autour du joueur et des mobs vivants (couleur moyennée
  des effets visibles, mode ambiant et invisibilité).
- **Écarts documentés** : le masquage des particules quand le joueur vise à
  moins de 3 blocs en première personne (`SpellParticle.isCloseToScopingPlayer`)
  n'est pas modélisé ; les schémas `effect`/`instant_effect` restent sans
  type dédié (voir la vague suivante) ; les tirages utilisent le PRNG
  xorshift `ambient_rng` au lieu du `RandomSource` client.
- **Tests** : `couleur_des_particules_d_effet_d_entite`,
  `particules_effet_d_entite_et_ambiant_fideles`,
  `particule_effet_entite_tirage_invisible_et_ambiant` ; suites
  `render::particles::tests` (59), `entity::effect::tests` (25) et
  `particle` (93) vertes.

### Gameplay/mobs/rendu : calmar — nage vectorielle, fuite, encre et clameur
- **`entity/mob.rs` (`SquidState`, `tick_squid_dedicated`)** :
  - portage exact de `Squid.aiStep`/`Squid.travel` : déplacement avec le delta
    du tick (`move(SELF, getDeltaMovement())`, sans friction de bloc ni gravité
    aquatique générique), vecteur de mouvement `tx/ty/tz`, `speed`/`rotateSpeed`
    du cycle des tentacules, rotations `xBodyRot`/`yBodyRot` (`o_` compris)
    et `jump`/gravité hors de l'eau (Lévitation comprise) ;
  - `SquidRandomMovementGoal` (priorité 0) : vecteur aléatoire
    `(cos f·0.2, -0.1 + rand·0.2, sin f·0.2)` tiré 1/25 ticks (ou hors eau/sans
    vecteur), arrêt au-delà de `noActionTime > 100` ;
  - `SquidFleeGoal` (priorité 1) : uniquement **blessé** (dernier attaquant
    vivant), dans l'eau, à d² < 100 ; sonde `air`/eau, vector fuyant à
    `3.0/20` atténué au-delà de 5 blocs, `y = 0` si air, particule `BUBBLE`
    tous les 10 ticks (`fleeTicks % 10 == 5`) ; l'attaquant peut être le
    joueur ou un mob résolu par l'`EntityView` ;
  - `Squid.hurt` : sur blessure par une entité (joueur, créature, projectile),
    `squid_spawn_ink` joue `entity.squid.squirt` (volume 0.4, pitch voix) et
    émet 30 particules `SquidInk` tournées par `xBodyRotO`/`yBodyRotO`
    (blanches pour le calmar, `(204, 31, 102)` pour le calmar lumineux),
    y compris sur le coup fatal ; aucune encre pour les dégâts sans entité ;
  - `SquidFleeGoal.canUse` dans `Goal::Avoid` aligné sur la condition Vanilla
    (dans l'eau, blessé, d² < 100).
- **`render/particles.rs`** : nouveau `ParticleKind::SquidInk` +
  `ParticleSystem::spawn_squid_ink` : sprites `generic_7..0`, largeur 1.0
  (`quadSize 0.5`), friction 0.92, durée exacte `6 / (rand·0.8 + 0.2)`,
  déplacement sans collision puis `yd -= 0.0074` dans l'air, alpha
  `1 − (age − lifetime/2) / lifetime` après la moitié de vie ; commande
  `/particle squid_ink` reconnue.
- **`app/mobs.rs`** : conversion des événements `MobParticleKind::SquidInk`
  (couleur portée) et `Bubble` (bulles de fuite) vers le système de
  particules.
- **Écarts documentés** : PRNG xorshift du moteur à la place du `RandomSource`
  Java ; la sonde de fuite lit le bloc à `floor(pos + vec)` (pas de
  `FluidState` waterloggé distinct de l'état de bloc, comme le reste du
  moteur) ; `move_and_collide` garde le facteur de vitesse de bloc du moteur
  (négligeable en eau) ; l'attaquant mob hors `EntityView` n'est pas résolu.
- **Tests** : `calmar_encre_blessure_et_couleurs`,
  `calmar_deplacement_aleatoire_fuite_et_hors_eau`,
  `calmar_fuit_le_joueur_dans_l_eau` (blessure requise),
  `particule_encre_calmar_fidele` ; suites `render::particles::tests` (57),
  `app::mobs::tests` (140) et tests calmar verts.

### Gameplay/mobs : `entityInside` des mobs (rosier, chaudrons, grande dripleaf)
- **`entity/mob.rs` (`Mob::refresh_inside_blocks`)** :
  - `WitherRoseBlock.entityInside` (l.43-53) : un mob vivant non invulnérable
    dans un rosier reçoit `minecraft:wither` 40 ticks hors Paix, via le nouveau
    champ `world_difficulty` poussé par `tick_ctx_with_view` ;
  - `LayeredCauldronBlock.entityInside` / `PowderSnowCauldronBlock` : un mob en
    feu dont le corps est dans le contenu pousse une demande
    `pending_cauldron_fire` ; `app::mobs::update_mobs` appelle
    `cauldron::handle_entity_on_fire_inside` (baisse d'un niveau d'eau ou
    conversion neige → eau) et éteint le mob ;
  - `LavaCauldronBlock.entityInside` : `lavaHurt` (15 s de feu + 4,0 dégâts)
    appliqué aux mobs non immunisés ;
  - `BigDripleafBlock.entityInside` : une feuille `big_dripleaf[tilt=none]` sous
    un mob au sol pousse `pending_big_dripleaf_tilts`, drainé par l'app via
    `big_dripleaf::entity_inside_tick` (bascule `unstable`, remesh du chunk).
- **Écarts documentés** : le PRNG du feu/chaudron reste celui du moteur ; le
  chaudron de lave utilise `DamageKind::Generic` (le moteur n'a pas de variante
  `Lava` dédiée, la Résistance au feu et l'immunité au feu sont testées).
- **Test** : `inside_blocks_mobs_wither_rose_chaudrons_dripleaf` (rosier
  difficile/Paix, dripleaf et bascule, chaudron d'eau niveau 2 → 1, neige
  niveau 3 → eau niveau 3, lave 15 s + 4 dégâts, mob hors feu sans demande).

### Gameplay/mobs : Depth Strider et traînée aquatique de `LivingEntity.travel`
- **`entity/mob.rs`** : nouveau `Mob::water_travel_factors()` portant la branche
  eau de `LivingEntity.travel` (l.1987-2004) : `f4 = 0.8`, Depth Strider lu sur
  les bottes (`meta.level("depth_strider")`, borné à 3, moitié hors sol) →
  `f4 += (0.54600006 - f4) × f6/3`, `f5 = 0.02 + (getSpeed() - 0.02) × f6/3`,
  Grâce du dauphin `f4 = 0.96`. `apply_physics`, `apply_bat_physics` et
  `apply_flying_control_physics` appliquent la traînée/accélération ; hors eau
  la friction habituelle (bloc × 0,91 / aérienne) reste inchangée.
- **Écarts documentés** : `LivingEntity.isSprinting()` n'est pas modélisé côté
  mob (traînée de base 0.8) ; la vitesse désirée de l'IA tient déjà lieu de
  `moveRelative`, la traînée `f4` est appliquée à la vitesse horizontale.
- **Test** : `depth_strider_des_mobs_trainee_aquatique` (valeurs 0/2/3/9, sol
  vs hors sol, Grâce du dauphin, application dans l'eau et friction hors eau).

### Gameplay/projectiles : pitch aléatoire d'impact des flèches
- **`entity/projectile.rs`** : `arrow_impact_pitch(rng)` =
  `1.2 / (rand × 0.2 + 0.9)` (`AbstractArrow.onHitEntity`/`onHitBlock`) ;
  **`app/mobs.rs`** tire le pitch à l'impact et le transmet à
  `entity.arrow.hit` (`play_at_varied`) et `item.crossbow.hit` (fini le pitch
  fixe 1.0).
- **Écart documenté** : le tirage utilise un flux visuel déterministe dérivé
  de la position d'impact (`x/y/z` + `tickCount`) au lieu du `RandomSource`
  propre à la flèche, pour ne pas consommer le PRNG de jeu (même distribution
  et même plage `[1.0909, 1.3333]`).
- **Test** : `pitch_impact_fleche_formule_et_bornes` (bornes, consommation et
  déterminisme du PRNG).

### Gameplay/projectiles : `killed_by_crossbow`, son `item.crossbow.hit` et destruction des projectiles de shulker
- **`entity/projectile.rs`** :
  - champ `Projectile::shot_from_crossbow` (`AbstractArrow.shotFromCrossbow`) :
    marqué par `crossbow_arrow_from_player` et `crossbow_arrow_from_mob_at`
    (`CrossbowItem.getArrow`), remis à faux au plantage dans un bloc
    (`AbstractArrow.onHitBlock` l. 404) ;
  - `piercedAndKilledEntities` (`crossbow_killed_mobs`) : les mobs tués par une
    flèche perceuse sont cumulés jusqu'au plantage (`resetPiercedEntities`) et
    publiés par `take_crossbow_kill_events` (liste cumulée `Vec<Vec<usize>>`,
    victime seule sans percement) quand `shot_from_crossbow` appartient au
    joueur ;
  - `ShulkerBullet.destroy()` (impact bloc **et** `hurt`) publie désormais
    `GameEvent.ENTITY_DAMAGE` via `take_shulker_destroyed` ; `hurt()` passe par
    `shulker_destroy()` comme Vanilla ;
  - `attack_shulker_bullets(eye, dir, reach)` : attaque joueur d'un projectile
    de shulker le plus proche au rayon (rayon/AABB), `hurt()` → mort + son
    `entity.shulker_bullet.hurt` + 15 particules `CRIT`.
- **`app/mobs.rs` / `app/gameplay.rs`** :
  - `update_projectiles` résout les événements `killed_by_crossbow` avec
    l'instantané complet des victimes (`advancement_mob_snapshot_full`) puis
    appelle `App::advancement_killed_by_crossbow` après relâchement du verrou
    monde (pas de deadlock avec les récompenses/fonctions) ;
  - impact de flèche d'arbalète joué en `item.crossbow.hit` (catégorie joueur)
    au lieu d'`entity.arrow.hit` ;
  - `App::attack_shulker_bullet_with_item` branché dans la chaîne d'attaque
    au clic gauche (`update_mining_input`), portée 3 blocs / 5 en créatif ;
  - `GameEvent::EntityDamage` émis à la position du projectile de shulker
    détruit (vibrations sculk), une fois le verrou monde relâché.
- **Écarts restants documentés** : le pitch d'impact de flèche reste 1.0 fixe
  (Vanilla `1.2 / (rand × 0.2 + 0.9)`) ; `GameEvent.Context` d'`EntityDamage`
  ne porte pas encore l'entité source projectile ; `ShulkerBullet.checkInsideBlocks`
  (portails/feu) reste non modélisé.
- **Tests** : `fleche_d_arbalete_publie_les_victimes_tuees` (événements
  cumulés en percement, flèche d'arc sans événement, plantage qui remet
  `shot_from_crossbow` à faux), `fleche_d_arbalete_du_joueur_tueuse_declenche_killed_by_crossbow`
  (integration `two_birds_one_arrow` ; flèche d'arc ne déclenche pas
  `whos_the_pillager_now`), `projectile_shulker_detruit_par_attaque_et_signal_entity_damage`
  (rayon, son, 15 `CRIT`, signal unique, impact bloc),
  `attaque_joueur_detruit_projectile_shulker` (chaîne app + purge) ;
  suites `entity::mob::projectile::tests` (64) et `app::mobs::tests` (140)
  vertes.

### Moteur mesher : cache d'apparence par quad, drapeaux de palette précalculés et masque sans `fill`
- **`world/mesher/mod.rs`** : nouveau cache direct-mappé par appel de maillage
  (`QuadAppearance`, 64 entrées, clé `(état, face)`) : la couche de rendu, les
  UV d'atlas (variantes tournées comprises), la couche GPU
  (`register_atlas_layer`) et le test d'alpha sont résolus une fois par
  couple état/face au lieu de l'être à chaque quad (pierre/terre/herbe… se
  répètent des centaines de fois par fenêtre). `push_greedy_quad` prend le
  cache ; les deux chemins (`mesh_range_with_tints`, `mesh_window_sections`)
  l'instancient.
- **`world/mesher/greedy.rs` (`MeshGrid::build_impl`)** : les drapeaux
  `opaque` par entrée de palette sont précalculés (`pal_opaque`) une fois par
  fenêtre au lieu d'être recalculés par voxel des boucles intérieures ; la
  boucle uniforme est scindée selon l'émission (constante hissée hors boucle).
  Le `mask.fill(EMPTY_MASK_CELL)` par face est supprimé : `greedy_2d_slice`
  efface intégralement les runs consommés (invariant vérifié par
  `debug_assert!` en debug et par les tests de non-régression fenêtre vs
  sections).
- **Mesure reproductible** (`bench_mesh_column_sections_16`, `#[ignore]`,
  16 colonnes, 84 717 quads) : **29,00 ms → 26,84–27,25 ms** (1,81 → 1,68–1,70
  ms/colonne, gain ≈ ×1,07).
- **Tests** : suite `world::mesher::tests::` (13 verts, dont
  `mesh_window_with_borders_identique_aux_sections_isolees`,
  `mesh_column_sections_identique_aux_sections_isolees`,
  `determinisme_du_maillage_par_section`,
  `extras_fluides_et_modeles_en_un_seul_balayage`,
  `routeur_de_couche_des_feuilles_fancy_vs_fast`),
  `world::mesher::greedy::tests` inchangée ; `cargo check --bin minecraft_rs
  --profile test`.

### Gameplay/advancements : ramasseurs de mobs → `thrown_item_picked_up_by_entity`
- **`app/mobs.rs`** : `Allay.pickUpItem` (`allay_pickup_items`), `Panda.pickUpItem`
  (`panda_pickup_items`), `Fox.pickUpItem` (`fox_pickup_items`, pile d'un
  exemplaire après `split(i - 1)`), `Dolphin.pickUpItem`
  (`dolphin_pickup_items` renvoie ses événements à `update_mobs`) et
  `Raider.pickUpItem` (`raider_pickup_banners`) produisent désormais les
  événements `LivingEntity.onItemPickup` quand la pile ramassée a été jetée
  par le joueur local (`owner == ItemOwner::Player`), avec la **pile d'origine**
  avant mutation et sa `ItemMeta` ; ils sont consommés par
  `advancement_mob_picked_up_thrown_item` (même chemin que le Piglin).
- **`entity/villager.rs`** : nouveau
  `villager_pickup_items_with_events` (`InventoryCarrier.pickUpItem` :
  événement avant `addItem`, pile entière d'origine) ; `villager_pickup_items`
  reste l'enveloppe compatible (retourne le compte).
- **Sonde de test** : `App::take_test_mob_pickup_triggers` (`#[cfg(test)]`)
  enregistre les appels du déclencheur pour vérifier le câblage des ramasseurs
  (l'unique advancement vanilla `nether/distract_piglin` ne vise que le
  piglin).
- **Écart restant documenté** : `Pillager.pickUpItem` de bannière blanche en
  raid (`wantsItem`) hors bannière funeste du chef n'est pas modélisé comme
  ramassage générique ; `Fox.pickUpItem` déclenche bien avec la pile d'un
  exemplaire comme Vanilla (`onItemPickup` après `split`).
- **Tests** : `ramasseurs_emettent_thrown_item_picked_up_by_entity` (Allay,
  Panda, Renard, Dauphin + drop naturel sans déclenchement),
  `pickup_villageois_emet_evenement_pour_item_jete_par_joueur` (villageois,
  méta/pile d'origine, drop naturel), assertion ajoutée à
  `raid_banniere_ramassee_et_celebration_de_defaite` (Raider).

### Moteur entités/items : cible `ItemEntity.target` (`Owner`), fusion et ramassage fidèles
- **`entity/mod.rs`** : port de `ItemEntity.target` (`Owner` NBT, UUID Java) :
  nouveau champ `ItemEntity::target`, `set_target`, et
  `can_be_picked_up_by(uuid)` (`pickupDelay == 0 && (target == null ||
  target.equals(player.getUUID()))`). `ItemEntity.mergeWithNeighbours` /
  `tryToMerge` (chemins naïf et grille spatiale) n'acceptent plus que les
  piles de **même** `target` (`Objects.equals`), en plus de `areMergable`.
- **`app/gameplay.rs`, `command/commands.rs`** : `update_items` filtre le
  ramassage joueur par `can_be_picked_up_by` (UUID local/importé via
  `ender_player_uuid`) ; `/give` (chute au sol quand l'inventaire est plein)
  applique `setNoPickUpDelay()` + `setTarget(player.getUUID())` comme
  `GiveCommand` ; `AdvancementRewards.grant` fait de même sur les piles de
  butin tombées au sol (`pickup_delay = 0`, `target = UUID joueur`, sans
  `Thrower`).
- **`saves.rs`** : `SavedItemEntity.target` (`entities.json`, champ optionnel
  rétrocompatible) aller-retour natif.
- **`world/java_entity.rs`, `app/mobs.rs`** : export `Owner` (IntArray) depuis
  `target` (distinct de `Thrower`), import Java d'`Owner` vers `target`
  (`uuid_from_nbt` exposé `pub(crate)`).
- **Tests** : `item_entity_target_filtre_ramassage_et_fusion` (ramassage ciblé,
  fusion naïve et grille sans mélange de cibles),
  `item_entity_target_roundtrip_natif`,
  `item_entity_target_owner_uuid_java` (aller-retour + `Owner` brut périmé),
  `ramassage_respecte_la_cible_item_target`,
  `give_inventaire_plein_cible_le_joueur_sans_delai`,
  `import_java_item_owner_cible_dans_target` ; suites ciblées (205 verts).

### Gameplay/seaux : butin et casse des blocs remplacés par un seau (`BucketItem.emptyContents`)
- **`world/block_entity/dispenser.rs`** : `place_fluid` émet désormais le
  `destroyBlock(pos, true)` de Vanilla quand un seau d'eau/lave remplace un
  bloc remplaçable non liquide : butin mis en file (`pending_piston_drops` →
  `spawn_drops_state`) et `levelEvent 2001` (`DispenserLevelEvent::BlockBreak`,
  particules/son de casse) ; `SimpleWaterloggedBlock.pickupBlock` documenté :
  aucun bloc `SimpleWaterloggedBlock` 1.20.1 ne fait dépendre `canSurvive` de
  `waterlogged` (écart sans effet).
- **`app/gameplay.rs`** : même `levelEvent 2001` pour le seau rempli utilisé
  par le joueur (`use_filled_bucket`) ; le butin y était déjà lâché.
- **Tests** : `dispenser_water_bucket_replaces_replaceable_block_with_drop`,
  `seau_d_eau_remplace_un_bloc_remplacable_avec_casse` ; suite
  `world::block_entity::dispenser::tests` (51 verts).

### Worldgen/structures : manoir de bois sombre fidèle (`WoodlandMansionPieces` + templates NBT)
- **`world/gen/structure/structures/woodland_mansion.rs`** : remplacement du
  constructeur autonome simplifié par le port 1:1 de `WoodlandMansionPieces`
  (1.20.1) sur les 73 templates `woodland_mansion/*.nbt` :
  `SimpleGrid`/`MansionGrid` (grille 11×11, `recursiveCorridor` avec
  `Direction.from2DDataValue` et court-circuit `nextBoolean` sur `EAST`,
  `cleanEdges`, `setupThirdFloor`, `identifyRooms` avec `Util.shuffle` et
  drapeaux `ROOM_*`), `MansionPiecePlacer` (`createMansion`, entrée, murs
  extérieurs `traverseOuterWalls`/`traverseTurn`/`traverseInnerTurn`/
  `traverseWallPiece`, toits `createRoof`, tapis, murs intérieurs, portes,
  `addRoom1x1`, `addRoom1x2` avec miroirs, `addRoom2x2`, `addRoom2x2Secret`)
  et l'ordre exact des tirages. Chaque pièce est une `WoodlandMansionPiece`
  `TemplateStructurePiece` (`Mirror`+`Rotation`, `ignoreEntities`,
  `BlockIgnoreProcessor.STRUCTURE_BLOCK`, NBT `Template`/`Rot`/`Mi`).
- **Marqueurs et `afterPlace`** : `Chest*` → coffre orienté par
  `rotation.rotate(facing)` avec table `chests/woodland_mansion` ;
  `Mage` → évocateur, `Warrior` → vindicateur, `Group of Allays` →
  `1..=3` allays (`nextInt(3) + 1`), marqueur remis à l'air ;
  `WoodlandMansionStructure.afterPlace` (piliers de cobblestone sous le
  manoir) branché dans `manager.rs` pour le chunk courant.
- **Écarts documentés** : entités exposées via `spawned_entities` (canal
  worldgen moteur, comme les autres structures) ; les coffres des templates
  portent `{Items:[]}` et restent vides, seuls les marqueurs `Chest*`
  reçoivent la table de butin (fidèle aux NBT 1.20.1).
- **Tests** : `grille_manoir_dimensions_et_entree`,
  `grille_simple_bornes_et_edges`, `zero_position_transform_et_rotations`,
  `generate_mansion_deterministe_et_templates_valides`,
  `settings_ignore_structure_block_et_entites`,
  `marqueurs_et_chests_du_manoir`, test d'intégration
  `woodland_mansion_generates_rooms_and_illagers` adapté (multi-pièces,
  bounds réels 79×31×61 pour la graine 42, coffres/évocateurs/vindicateurs) ;
  suites `world::gen::structure::` (56) et `woodland_mansion` (7) vertes.

### Rendu/particules : paratonnerre orageux (`LightningRodBlock.animateTick`)
- **`render/particles_ambient.rs`** : port de l'`animateTick` du paratonnerre :
  sous orage seulement (`isThundering`), tirage `nextInt(200) <=
  getGameTime() % 200` (le tirage est court-circuité hors orage), position
  requise au sommet de la heightmap `WORLD_SURFACE` (`world_surface_y - 1`),
  puis `ParticleUtils.spawnParticlesAlongAxis` : 1 ou 2 `ELECTRIC_SPARK`
  (`UniformInt.of(1,2)`) réparties le long de l'axe de `facing` (`±0,5` sur
  l'axe, `±0,125` sur les autres, vitesse ±1 sur l'axe seulement, ordre exact
  des tirages). `block_may_animate_slow` classe `lightning_rod`.
- **`render/particles_ambient.rs` (`AmbientWeather`, `tick_with_weather`)** :
  nouveau contexte météo/horloge (`thundering`, `game_time`) ; `tick` conserve
  son comportement par défaut (pas d'orage) pour les appels existants ;
  **`app/frame.rs`** publie `self.weather >= 2` et `world.ticks.now()`.
- **Tests** : `paratonnerre_emet_sous_orage_au_sommet` (court-circuit du RNG
  sans orage, 1–2 étincelles bornées sur l'axe Y, rejet hors sommet),
  `table_dense_des_blocs_animes` étendu ; suite
  `render::particles_ambient::tests` (30 verts).

### Moteur lumière : filtre par état pour dalles doubles et neige pleine
- **`world/light.rs`** : le filtre de lumière par état (`state_light_filter`,
  table dense `(filtre, émission)`) ne suivait que `filterLight` par bloc de
  `blocks.json`. Port de `BlockBehaviour.getLightBlock` (`isSolidRender → 15`)
  pour les états dont la forme d'occlusion est un cube plein :
  `*_slab[type=double]` (toutes les dalles simples/doubles : 15, contre 0 pour
  `bottom`/`top`) et `snow[layers=8]` (15, contre 0 pour 1..7 couches). Une
  dalle double ou une couche de neige pleine bloque désormais réellement le
  ciel et la lumière de bloc ; `light_props_differ` détecte le changement et la
  mise à jour incrémentale suit.
- **Tests** : `filtre_par_etat_dalles_doubles_et_neige_pleine` (filtre par
  état, équivalence dalle de pierre/chêne, propagation réelle du skylight sous
  plafond complet) ; suite `world::chunk::light::tests` (23 verts).

### Moteur lumière : émissions par état fidèles à `Blocks.java` 1.20.1
- **`world/light.rs`** : la table dense `(filtre, émission)` par état ne
  reprenait que l'émission par défaut de `blocks.json` (Prismarine) plus les
  états `lit=true` des fourneaux/fumoirs/hauts-fourneaux et de la lampe de
  redstone. Elle corrige désormais **tous** les `lightLevel(...)` variables de
  `Blocks.java` : `litBlockEmission` (minerais de redstone 9, torches de
  redstone 7, feux de camp 15 et âme 10, gâteaux-bougies 3, fourneaux 13,
  lampe 15), bougies et 16 variantes colorées (`lit ? 3 × candles : 0`), bloc
  `light` (`level` 0..15), lichen lumineux (`GlowLichenBlock.emission(7)` si
  au moins une face), lianes des cavernes `cave_vines`/`cave_vines_plant`
  (`berries ? 14 : 0`), ancre de réapparition
  (`floor(charges × 15 / 4)` : 0, 3, 7, 11, 15) et bernicles
  (`waterlogged ? 3 + 3 × pickles : 0`).
  Corrige des écarts visibles : bougies allumées noires, feux de camp éteints
  lumineux, bloc `light` toujours à 15, lichen lumineux sombre ; la lumière
  incrémentale (`set_state_world` / `light_props_differ`) suit automatiquement
  les nouveaux états (allumage/extinction d'une bougie testé).
- **Tests** : `emission_par_etat_vanilla_1_20_1` (toutes les familles et
  toutes les valeurs), `propagation_et_mise_a_jour_des_emissions_par_etat`
  (propagation réelle bougie 3 / `light` level=5 / feu de camp éteint 0 et
  extinction incrémentale) ; suite `world::chunk::light::tests` (22 verts).

### Worldgen/structures : cité de l'End fidèle (`EndCityPieces` + templates NBT)
- **`world/gen/structure/structures/end_city.rs`** : remplacement du
  constructeur simplifié par le port 1:1 de `EndCityPieces.java` (1.20.1) sur
  les 20 templates `end_city/*.nbt` : `startHouseTower` et les quatre
  `SectionGenerator` (`HouseTower`, `Tower`, `TowerBridge`, `FatTower`),
  `addPiece` avec `calculateConnectedPosition` (offset tourné par la rotation
  du parent, pivot `ZERO`), `recursiveChildren` (liste temporaire, `GD` tiré
  par `nextInt()`, rejet si collision avec une pièce de `GD` différent),
  `shipCreated` partagé par la récursion (au plus un vaisseau par cité),
  `makeSettings(OW, rotation)` (`ignoreEntities`, `BlockIgnore`
  `STRUCTURE_BLOCK`/`STRUCTURE_AND_AIR`), `handleDataMarker` (`Chest` → table
  `chests/end_city_treasure` sous le marqueur, `Sentry` → shulker, `Elytra` →
  cadre d'objet), bornes `Level.isInSpawnableBounds`, `Rot`/`OW`/`Template`
  court dans le NBT Java des pièces.
- **`world/gen/structure/piece.rs`** : `Rotation::rotated` (composition des
  rotations Y, addition modulo 4).
- **`world/gen/structure/structures/mod.rs`** : `Piece::EndCity(EndCityPiece)`,
  `post_process` avec RNG/boîte inscriptible, `spawned_entities`/`spawned_items`
  lus sur la pièce, `end_city_generation_point` sur `startHouseTower`.
- **Écarts documentés** : le cadre d'objet de l'élytre est recréé face au sud
  par le canal `spawned_items` (la rotation `Rotation.rotate(SOUTH)` n'est pas
  propagée) ; les entités/objets restent matérialisés via
  `spawned_entities`/`spawned_items` comme les autres structures.
- **Tests** : `rotation_rotated_est_l_addition_modulo_4`,
  `offset_relatif_tourne_autour_de_zero`,
  `start_house_tower_genere_des_pieces_template_deterministes`,
  `coffre_du_marqueur_pose_la_table_de_butin_sous_le_marqueur`,
  `marqueurs_sentry_et_elytra_collectes`,
  `ship_et_bridges_generes_sur_plusieurs_graines`, test d'intégration
  `end_city_generates_tower_and_shulkers` adapté (multi-pièces, coffres/élytre
  conditionnels au template), suites `world::gen::structure::` (54) et
  `world::gen::tests_structures` (46) vertes.

### Gameplay/advancements : expéditeur des entités item (`ItemEntity.thrower`), ramassages d'objets jetés et œil de l'Ender
- **`entity/mod.rs`** : nouvelle piece `ItemEntity.owner: Option<ItemOwner>` (`Player` ou `Mob { uid, kind, baby, java_uuid }`) portant `ItemEntity.thrower`/`getOwner` (1.20.1) : renseigné par le joueur qui jette/ferme un conteneur (`Player.drop(stack, false, true)`), par `BehaviorUtils.throwItem` (drops différés des Brains : troc Piglin, Allay qui donne un objet…) ; les drops naturels (butin, mort, `/give`, récompenses d'advancement) restent sans expéditeur. Écart restant documenté : `ItemEntity.target` (cible de fusion/ramassage) n'est toujours pas modélisé.
- **`saves.rs`, `world/java_entity.rs`** : persistance native `SavedItemOwner` (`entities.json`, rétrocompatible avec les sauvegardes sans champ) et export Java `Thrower` (UUID IntArray) quand l'expéditeur est un mob doté d'un UUID Java ; un joueur local sans UUID exporté n'écrit pas `Thrower` (écart documenté). Import Java de `Thrower` non résolu (pas de registre d'entités à la conversion).
- **`app/gameplay.rs`, `app/containers.rs`, `app/mobs.rs`** : câblage des déclencheurs `thrown_item_picked_up_by_player` (item d'un Allay ramassé par le joueur → `husbandry/allay_deliver_item_to_player`) et `thrown_item_picked_up_by_entity` (item jeté par le joueur ramassé par un Piglin adulte → `nether/distract_piglin`), avec instantanés complets de l'expéditeur et du ramasseur ; `EnderEyeItem.use` déclenche désormais `used_ender_eye` (`distance_sqr = dx² + dz²` horizontal au stronghold visé). Écart documenté : les autres ramasseurs de mobs (Allay/Panda/Renard/Dauphin/Villageois) consomment l'item sans encore déclencher `thrown_item_picked_up_by_entity`.
- **Tests** : `ramassage_item_lance_par_allay_debloque_allay_deliver`, `piglin_ramasse_lingot_du_joueur_debloque_distract_piglin`, `item_entity_thrower_uuid_java`, aller-retour `entities_round_trip_villager_item_boat_boss` étendu à `owner`.
### Rendu entités : shader « énergie swirl » (creeper chargé, armure du Wither) et teintes de couches
- **`render/entity/energy_swirl.wgsl`, `render/pipelines.rs`,
  `render/passes.rs`, `render/mod.rs`** : port de `RenderType.energySwirl`
  (`ADDITIVE_TRANSPARENCY` `ONE/ONE`, sans culling, `depth_compare` `LessEqual`
  sans écriture de profondeur, sans lightmap, `alpha < 0,1` rejeté,
  `linear_fog_fade`) ; pipeline `entity_swirl_pipeline` dédié avec sampler
  `Repeat` (`render/entity/texture.rs`) et bind groups en cache `"swirl:…"`.
- **`render/entity/mod.rs`** : `EnergySwirlLayer.render` / `CreeperPowerLayer` /
  `WitherArmorLayer` : `energy_swirl_uv_offset` (`f = tickCount + partialTick`,
  creeper `f × 0,01`, wither `cos(f × 0,02) × 3`, `y = f × 0,01`, modulo 1) et
  `shift_uv` cuits dans les UV des sommets ; nouvelle catégorie
  `EntityTextureBatch::energy_swirl` (lots séparés des couches opaques et
  émissives, y compris dans `EntityBatchScratch` et `batch_entity_layers`). Les
  anciens écarts « pas de swirl animé » du creeper et du Wither sont retirés.
- **Correctif de fidélité** : les teintes de couche (`RenderLayer.renderToBuffer`
  / `emit(..., tint, ...)`) sont désormais appliquées aux sommets des lots :
  `multiply_tint` sur la couche de base (`base_tint`), les overlays de variante
  (laine de mouton colorée, `jeb_`, colliers, marques/professions…) et les
  cinq couches émissives du Warden (alpha des pulsations/tentacules/cœur). Les
  couches d'équipement/objets tenus, déjà pré-teintées, ne sont pas teintées
  deux fois ; `EntityLayer::energy_swirl` est propagé par `entity_layers_ext`.
- **Tests** : `couche_energy_swirl_creeper_et_wither` (formule des décalages,
  lots `energy_swirl`, UV modulo 1, teinte 0,5), `teintes_des_couches_appliquees_aux_sommets`
  (laine rouge, alpha Warden), + suites `render::entity::tests` (33),
  `render::entity::` (450), `render::models::tests` (39),
  `render::passes::tests` (3), `shader_validation` (18 shaders WGSL).

### Gameplay/audio : sons de blessure et de mort du joueur par type de dégâts
- **`entity/damage_source.rs`** : `DamageEffects` complet (`Hurt`, `Thorns`,
  `Drowning`, `Burning`, `Poking`, `Freezing`, noms Vanilla) et
  `DamageCause::effects()` reproduisant `DamageTypes.bootstrap` (feu/lave/
  boule de feu → `Burning`, noyade → `Drowning`, baies → `Poking`, gel →
  `Freezing`, Épines → `Thorns`, reste → `Hurt`).
- **`audio/footsteps.rs`** : nouveaux `SoundEvent` `PlayerHurtDrown`,
  `PlayerHurtFreeze`, `PlayerHurtOnFire`, `PlayerHurtSweetBerryBush`,
  `ThornsHit` (fichiers `sounds.json` réels, volume 1.0, pitch voix 0.9..1.1,
  catégorie `Player`), helper `player_hurt_sound(DamageEffects)`.
- **`app/frame.rs`, `app/gameplay.rs`, `app/mod.rs`, `app/mobs.rs`** :
  `Player.getHurtSound` émis de façon centralisée d'après la source encaissée
  (`last_damage_source`) quand le joueur survit ; le coup mortel joue
  `entity.player.death` dans `check_player_death` ; le totem supprime le son
  de blessure ; l'ancien son `PlayerHurt` générique codé en dur sur la mêlée
  est retiré (les dégâts environnementaux/mobs/projectiles utilisent enfin
  leur variante). Écart documenté : l'émission suit le tick fixe (une touche
  appliquée hors tick joue au tick suivant).
- **Gameplay/rendu : indicateur de dégâts** — `ParticleSystem::
  spawn_packet_particles` porte `ClientPacketListener.handleParticleEvent`
  (tirage gaussien position/vitesse pour `count > 0`, position exacte +
  vitesse fixe `max_speed × dist` pour `count == 0`) ; `Player.attack` émet
  `DAMAGE_INDICATOR` (`count = (int)(dealt × 0.5)`, dispersion `(0.1,0,0.1)`,
  vitesse `0.2`, `getY(0.5)`) dès que les dégâts effectifs dépassent 2.0.
- **Tests** : `effets_de_degats_vanilla_1_20_1`,
  `variations_vanilla_des_evenements` (variantes de blessure),
  `particules_paquet_gaussiennes_et_count_zero`.

### Gameplay/rendu : particules d'impact des projectiles jetables
- **`render/particles.rs`** : `spawn_thrown_item_break` (éclats `ITEM` avec
  jitter `(nextFloat−0.5)×jitter`), `spawn_ender_pearl_teleport` (32 `PORTAL`
  à `y + rand×2`, vitesse `(gauss,0,gauss)`) et `spawn_experience_bottle_break`
  (événement de niveau 2002 : 8 éclats de potion au centre bas du bloc + 100
  `ENTITY_EFFECT` couleur eau `0x385DC6 × (0.75 + rand×0.25)`, vitesse et
  gravité `SpellParticle`).
- **`app/mobs.rs`** : œuf (8 éclats d'œuf, jitter 0.08), boule de neige
  (8 éclats, vitesse nulle), perle de l'Ender (anneau `PORTAL` avant
  téléportation) et bouteille d'expérience (particules 2002) câblés dans
  `update_projectiles` ; l'éclaboussure de potions 2002 existante reste
  inchangée.
- **Tests** : `impacts_de_projectiles_jetables` (compte/positions/vitesses des
  quatre impacts).

### Gameplay/audio : sons d'extension et de rétraction des pistons
- **`redstone/mod.rs`, `redstone/piston.rs`** : hook `RedstoneWorld::piston_sound`
  appelé dans `extend` après un mouvement réussi et dans `retract` (branche
  contraction), conformément à `PistonBaseBlock.triggerEvent`.
- **`world/world.rs`, `redstone/integration.rs`, `app/frame.rs`** : file
  `World::pending_piston_events` (`take_piston_events`) alimentée par
  l'adaptateur et drainée au tick ; `SoundEvent::PistonExtend`/`PistonRetract`
  (volume 0.5, plages de pitch Vanilla 0.6..0.85 / 0.6..0.75, catégorie
  `Blocks`) joués à la base du piston.
- **Tests** : `piston_bornes_et_butin_dans_le_monde_reel` couvre la file des
  sons en plus du butin.

### Moteur entités : fusion des piles d'objets par grille spatiale
- **`entity/mod.rs` (`ItemEntity::merge_with_neighbours`)** : au-delà de
  `MERGE_GRID_THRESHOLD` (32 piles), les candidates de fusion sont indexées dans
  une grille spatiale 1×1 réutilisée par thread (`MergeGrid` : table ouverte
  maison + listes chaînées d'indices insérés en ordre décroissant pour rester
  croissantes, requête des cellules chevauchant l'AABB gonflée de 0,5 puis tri
  des rares candidats). L'ordre croissant exact des `j` de la boucle Vanilla
  `mergeWithNeighbours` est conservé (même résultat multi-piles, même choix de
  pile absorbante, mêmes `pickup_delay`/`age`) ; `merge_with_neighbours_naive`
  reste la référence (petits lots < 32 piles et tests/bench).
- **Mesure reproductible** : `bench_fusion_items` (2 000 piles, 160×160 quarts
  de bloc, `#[ignore]`) : **2,389 ms → 0,098 ms (×24,4)**.
- **Tests** : `fusion_grille_equivaut_a_la_version_naive` (260 piles mêlant
  clusters, dispersion, piles pleines, méta, `merge_check` partiels, second
  appel avec grille réutilisée) ; suites `item_entity_*` existantes vertes.

### Rendu joueur : Skin Customization et modèle slim (Alex)
- **`render/models.rs`** : `PlayerModel.createMesh(CubeDeformation.NONE, slim)`
  porte désormais les **deux variantes** : wide historique (bras 4 px) et slim
  (bras 3 px : droite `(-2,-2,-2, 3,12,4)`, gauche `(-1,-2,-2, 3,12,4)`, manches
  correspondantes gonflées de 0,25, mêmes UV `40,16`/`40,32`/`32,48`/`48,48`).
  `PlayerModelPart` complet (`CAPE`/`JACKET`/`LEFT_SLEEVE`/`RIGHT_SLEEVE`/
  `LEFT_PANTS_LEG`/`RIGHT_PANTS_LEG`/`HAT`, masque 7 bits, défaut `0x7F`) via
  `PlayerSkinConfig` et `player_vertices_with_config` : chaque couche externe
  masquée n'émet plus sa boîte (3ᵉ personne, aperçu d'inventaire) et la manche
  droite 1ʳᵉ personne suit `RIGHT_SLEEVE` ; le chapeau suit `HAT`.
- **`app/settings.rs`** : `App::apply_options` publie `Options.modelPart_*` vers
  `set_player_skin_config` (les options étaient déjà persistées et affichées
  par l'écran Skin Customization, elles pilotent maintenant le rendu).
- **`render/resources.rs`, `render/mod.rs`, `render/passes.rs`** : texture du
  skin par défaut choisie par `player_skin_texture_path()`
  (`wide/steve.png` ou `slim/steve.png`), aperçu d'inventaire et passe joueur
  cohérents avec le modèle slim.
- **Écarts documentés** : la cape (bit `CAPE`) est stockée mais aucune couche de
  cape n'est câblée par l'app (aucune cape chargée) ; `MainHand` reste sans
  effet (pas de rendu de la main secondaire en 1ʳᵉ personne, donc pas de
  permutation main gauche/droite) ; le modèle slim n'est pas sélectionné
  automatiquement depuis un UUID/skin (skin par défaut wide tant que
  `PlayerSkinConfig::slim` n'est pas activé) ; changer slim après la création
  du renderer ne recharge pas le bind group du joueur.
- **Tests** : `modele_slim_boites_et_uv_vanilla`,
  `skin_customization_masque_les_couches_externes`,
  `premiere_personne_manche_et_bras_slim` + suites `render::models::tests::`
  (39), `options::tests::` (25), `ui::tests::` (14), `cargo check`.

### Gameplay : Épines (Thorns) câblées au combat (mêlée et projectiles)
- **`entity/enchant_effects.rs`** : `thorns_post_hurt` porte exactement
  `EnchantmentHelper.doPostHurtEffects` + `ThornsEnchantment.doPostHurt` :
  parcours `getAllSlots()` (mains puis pieds/jambes/torse/tête), tirage
  `getRandomItemWith(THORNS, hurt)` dans l'ordre des pièces d'armure **avant**
  le jet de chance (`nextFloat < 0,15 × niveau`), dégâts `1..=4` (ou
  `niveau − 10` au-delà de 10), résultat `ThornsProc { armor_slot, damage }` ;
  aucun tirage sans Épines. `THORNS_CHANCE_PER_LEVEL` public.
- **`entity/mob.rs`** : `Mob::thorns_post_hurt` (niveaux des 6 emplacements
  dans l'ordre Vanilla, RNG du mob), `Mob::damage_thorns_armor` et
  `EquippedItem::damage_unbreaking` (`hurtAndBreak(2)` avec Solidité,
  `Unbreakable`, casse effaçant pile/méta/NBT brut).
- **`app/gameplay.rs`** : `player_thorns_levels`, `roll_player_thorns`,
  `damage_player_thorns_armor`, `player_thorns_retaliate` (riposte contre le
  mob attaquant, dégâts `thorns(player)`), `apply_mob_thorns_to_player` et
  `apply_thorns_damage_to_player` (dégâts `thorns` subis par le joueur via
  l'armure/EPF, exhaustion 0,1, source attribuée au mob) ; `roll_thorns`
  réutilise le helper pur. `attack_mob_with_item` déclenche les Épines de
  l'armure du mob touché et use la pièce tirée de 2 points.
- **`app/mobs.rs`** : ripostes d'Épines inter-mobs après un coup de mêlée
  réussi (`Mob.doHurtTarget` → `doEnchantDamageEffects`) ; Épines du joueur
  contre un mob qui le blesse au corps à corps (blocage bouclier exclu,
  invulnérabilité/jeu créatif respectés, y compris les passagers
  `tick_rider`) ; flèches/tridents du joueur blessant un mob → riposte
  publiée par `take_pending_thorns_on_player` puis appliquée au joueur ;
  flèches/tridents de mob blessant le joueur → Épines du joueur contre le
  tireur.
- **`entity/projectile.rs`** : `mob_thorns_after_projectile_hit` sur
  `AbstractArrow.onHitEntity`/`ThrownTrident.onHitEntity` (uniquement si le
  `hurt` réussit) : tireur mob → `hurt_from_mob_entity`, tireur joueur →
  événement différé `(dégâts, espèce)` + `hurtAndBreak(2)` immédiat sur la
  pièce tirée de la victime.
- **Écarts documentés** : son `enchant.thorns.hit` non émis ; attaques
  spéciales hors mêlée/flèche/trident non câblées ; plusieurs déclenchements
  simultanés suivent l'invulnérabilité simple de `PlayerHealth`.
- **Tests** : `thorns_post_hurt_*` (ordre des tirages, mains seules, niveau
  > 10), `epines_du_mob_*` / `epines_du_joueur_*`,
  `update_mobs_epines_du_joueur_*`, `fleche_*_epines_*`,
  `update_projectiles_fleche_*_epines_*` (9 tests verts).

### Moteur ticks/chaudrons : positions de pluie réutilisées et sections sales sans allocation
- **`world/block/mod.rs` (`precipitation_tick`)** : les positions monde des
  chaudrons d'un chunk sont copiées dans un tampon `TickScratch` réutilisé
  (vidé par chunk) au lieu d'un `collect()` par chunk et par tick ; un chunk
  sans chaudron (cas majoritaire sous la pluie) ne fait plus d'allocation
  (~625 allocations × 20 Hz évitées dans un rayon de rendu 16). Même ordre de
  tirage RNG et mêmes mises à jour.
- **`world/world.rs` (`mark_chunk_sections_dirty`)** : insertion directe des
  sections non vides dans `dirty_sections` sous le verrou du chunk cloné, sans
  `Vec` temporaire par appel (décoration/streaming).
- **`registry.rs`** : `is_cutout` passe par un drapeau dense `F_CUTOUT`
  précalculé dans `set_registry` (suppression du `get(id)` haché du chemin
  mesher).
- **Mesure reproductible** : `bench_precipitation_et_neige` (100 ticks, 10×10
  chunks, 25 chaudrons) : `3.682 ms/tick` avant → `0.118 ms/tick` après pour
  la phase de précipitation (bench existant, cache de positions inclus) ;
  neige/glace `0.016 ms/tick`.
- **Tests** : suites `world::block::cauldron::`, `precipitation` et
  `render::weather::tests::precipitation_par_biome` ; `cargo check
  --bin minecraft_rs --profile test`.

### Rendu Wither et orientation des boss : armure, invulnérabilité, têtes et croissance
- **`render/entity/models/wither_boss.rs` + `models/mod.rs`** :
  `build_deformed(deform)` porte `WitherBossModel.createBodyLayer(
  CubeDeformation)` ; `wither_armor_template()` reproduit
  `LayerDefinitions.WITHER_ARMOR` (gonflement 0,5, 64×64).
- **`render/entity/mod.rs`** : `WitherArmorLayer` (`wither_armor.png`, teinte
  EnergySwirl 0,5 comme `EnergySwirlLayer.render`) émise dès que
  `WitherBoss.isPowered()` (`health <= maxHealth / 2`) ; la couche creeper
  reçoit aussi la teinte 0,5 (écart documenté conservé : pas de shader
  EnergySwirl, donc pas de swirl animé ni de transparence additive) ;
  `WitherBossRenderer.getTextureLocation` : `wither_invulnerable.png` pendant
  l'invulnérabilité de naissance (`Invul > 0 && (Invul > 80 || Invul / 5 % 2
  != 1)`).
- **`entity/boss.rs`** : `Wither` porte les rotations des têtes
  (`yRotHeads`/`xRotHeads` absolus + `O`, `rotlerp` 10°/40° comme
  `WitherBoss.aiStep`, tête centrale via le contrôle du regard à 30°/tick vers
  la cible à portée d'attaque puis retour au corps), accesseurs `head_yaws()`
  (relatif au corps, attendu par `WitherBossModel`), `head_pitches()`,
  `center_head_yaw()`/`center_head_pitch()` ; `head_position` utilise le lacet
  Java exact (`yBodyRot = yaw + 180°`). **Écart documenté** : les cibles
  alternatives indépendantes `getAlternativeTarget(1/2)`/`idleHeadUpdates` ne
  sont pas modélisées, les deux têtes latérales suivent la cible principale.
- **`entity/mob.rs`** : miroir runtime `boss_invulnerable_ticks`,
  `boss_head_yaw`/`boss_head_pitch` ; `render_data_at` applique
  `WitherBossRenderer.scale` (`2 − (Invul − partial)/220 × 0,5`) ;
  `render_visuals` alimente `wither_powered`, `wither_invulnerable_ticks` et
  `wither_head_yaw`/`wither_head_pitch`.
- **`app/mobs.rs`** : `tick_bosses` synchronise le lacet du modèle de boss vers
  `Mob::yaw` (convention `yaw − 90°`, dragon et wither) et l'état Wither
  (têtes, invulnérabilité) pour que le rendu interpole l'orientation sans
  dérive.
- **`render/entity/animation.rs`** : champs `wither_powered` et
  `wither_invulnerable_ticks` (neutralité mise à jour).
- **Tests** : `wither_heads_track_target_and_return_to_body`,
  `couche_armure_et_texture_invulnerable_du_wither`,
  `rendu_wither_invulnerabilite_croissance_et_armure`, assertions ajoutées à
  `boss_runtime_tick_from_summoned_dragon_and_wither`.

### Gameplay : laisses entre mobs — lamas marchands liés et défense du marchand errant
- **`entity/leash.rs`** : nouveau support [`LeashHolder::Mob`] (`uid` moteur
  stable + `uuid` Java éventuel) pour les laisses attachées à une autre
  entité (`TraderLlama.setLeashedTo(WanderingTrader)`), en plus du joueur et
  du nœud de clôture. `write_nbt` écrit `Leash.UUID` depuis l'UUID Java du
  support (omis si inconnu, comme pour un joueur natif).
- **`entity/mob.rs`** : `tick_leash` résout le support `Mob` dans la vue
  d'entités du tick (rupture > 10 blocs, tirage > 6, laisse lâchée avec item
  si le support est absent/mort, comme `Mob.tickLeash`/`PathfinderMob`) ;
  `TraderLlamaDefendWanderingTraderGoal` porté (`TargetGoalKind::
  DefendWanderingTrader`, table `T_TRADER_LLAMA` priorité 1) : un lama en
  laisse vers un `WanderingTrader` cible le dernier mob ayant blessé le
  marchand (`getLastHurtByMob` + horodatage, `TargetingConditions.DEFAULT`) ;
  `tick_trader_llama_despawn_with_view` applique exactement
  `maybeDespawn` (`isLeashedToWanderingTrader` → recopie
  `trader.DespawnDelay - 1`, sinon décrément ; lâche la laisse sans item et
  se retire à ≤ 0).
- **`entity/ai/entity_view.rs` + `targeting.rs`** : snapshot enrichi
  (`last_hurt_by_mob`, `last_hurt_by_mob_timestamp`, `despawn_delay`) et
  `reserve_mob_uid` pour des uid stables après rechargement.
- **`app/mobs.rs`** : le spawner du marchand errant attache ses deux lamas
  marchands au marchand (`LeashHolder::Mob`) ; le tick transmet la vue
  d'entités ; `resolve_mob_leash_holders` convertit les `Leash.UUID` Java
  importés en `LeashHolder::Mob` quand l'UUID est celui d'un mob chargé (et
  pas du joueur) et met à jour l'UUID Java des supports natifs d'un monde
  Java ; `assign_java_uuids_to_new_mobs` rafraîchit ces UUID.
- **`saves.rs`** : `SavedMob.uid` (uid moteur persistant) et
  `SavedLeash.mob_uid`/`uuid` : une laisse lama → marchand survit au
  rechargement natif (`reserve_mob_uid` évite toute collision d'uid).
- **`app/mobs.rs` (monte)** : `TraderLlama.doPlayerRide` — un lama marchand
  en laisse vers le `WanderingTrader` consomme l'interaction de monte sans
  placer le joueur sur le lama (`try_interact_nearest_mob` et
  `interact_nearest_horse`), puis redevient montable une fois la laisse
  lâchée.
- **`app/frame.rs`** : corde rendue vers la position interpolée du mob
  support (`AbstractVillager.getRopeHoldPosition`, offset `(0, hauteur − 1,
  0,2)` tourné par le lacet) ; **`command/dispatcher.rs`** : `@e[...]`
  `LeashHolder::Mob` résolu en entité source.
- **Écart documenté** : l'offset de corde du marchand applique le lacet
  interpolé mais pas l'arrondi d'interpolation Vanilla de la position du
  support.
- **Tests** : `lama_marchand_defend_le_marchand_et_synchronise_son_despawn`,
  `lama_marchand_en_laisse_ne_se_monte_pas`,
  `import_java_laisse_lama_vers_marchand_errant`,
  `mob_holder_nbt_and_anchor`, `saved_mob_persistance_etendue` (uid +
  laisse Mob), `marchand_errant_spawn_et_etat_persistant` (lamas attachés) ;
  suites `entity::leash::`, `entity::ai::`, `entity::mob::tests::brain`,
  `saves::tests::`, `command::dispatcher::tests::` et `app::mobs::tests::`
  (210 tests ciblés) vertes.

### Moteur lumière : BFS incrémental par index linéaire et tables hissées
- **`world/chunk.rs`** : nouveaux accesseurs chauds `state_and_light_at_index`
  (état + lumière sans lire `palette_blocks`), `set_light_at_index_in_bounds`
  et `set_light_in_bounds`, utilisés par le BFS de lumière.
- **`world/light.rs`** : `LightGrid::increase`/`decrease` traitent la file
  locale du chunk en **index linéaire** `(u32, u8)` (voisins par décalage
  ±1/±16/±256, plus de recalcul `chunk_key_of`/`local_coords` ni de bornage de
  tableau par voisin) ; `chunk_key_of`/`local_coords` passent aux opérations
  binaires (16 = puissance de deux) ; les tables denses `(filtre, émission)`
  sont hissées une fois par boucle (`table_light_filter`/`table_light_emission`)
  pour `spread_cell`, `decrease_neighbor` et `update_sky_column` ; le
  chargement d'une colonne de ciel utilise les accès directs in-bounds.
- **Mesure reproductible** (`bench_incremental_torch_toggle`, 500 allers-retours
  torche, meilleur de 5 passes) : 71,16 ms → 69,54 ms (**gain ×1,02**) ;
  `bench_light_flush_chunks` (64 chunks) : 84,81 → 83,16 ms (**×1,02**).
- **Tests** : `cles_et_coordonnees_locales_binaires_equivalentes` (équivalence
  exhaustive `div_euclid`/`rem_euclid` sur -64..64) ; suite
  `world::chunk::light::` (20 passés, 3 ignorés) verte.


### Moteur éditions de blocs : bornage et décalages binaires dans `set_state_world_no_update`
- **`world/world.rs`** : `set_state_world_no_update` rejette tôt les `y` hors
  monde, remplace `div_euclid`/`rem_euclid` par les décalages/masques binaires
  (`x >> 4`, `x & 15`, équivalents exacts pour 16, coordonnées négatives
  comprises) et lit l'ancien état via `Chunk::state_in_bounds` (plus de
  rebouclage de bornes sur le chemin chaud des éditions de blocs).
- **Mesure reproductible** (`bench_set_state_world`, 200 000 éditions
  intérieures) : 59 → 58 ns/édition (11,75 → 11,52 ms, **gain ×1,02**) ; bords
  de chunk stables (~138 ns/édition, dominés par le marquage des voisins).
- **Tests** : `world::world::tests::` (53 passés, 9 ignorés) verts.


### Gameplay/moteur : vibrations Vanilla manquantes (note, atterrissage, élytre, interaction)
- **`redstone/integration.rs`** : `WorldRedstone::note_block_play` émet
  `GameEvent.NOTE_BLOCK_PLAY` au centre du bloc avant `triggerEvent`, comme
  `NoteBlock.playNote` (y compris pour un `custom_head` sans tête valide ou en
  échec) ; les capteurs sculk et les Allays le reçoivent désormais.
- **`app/gameplay.rs` + `physics/player.rs`** : `Entity.checkFallDamage` émet
  `GameEvent.HIT_GROUND` à l'atterrissage dès qu'une chute positive se termine
  au sol (même sans dégâts, avec l'état du bloc d'atterrissage comme état
  affecté) ; `LivingEntity.updateFallFlying` pose le drapeau de sortie
  `PlayerPhysics::elytra_glide_event` tous les 10 ticks de vol plané
  (`i = fallFlyTicks + 1`, `i % 10 == 0`) et l'app émet
  `GameEvent.ELYTRA_GLIDE`.
- **`app/mobs.rs`** : `GameEvent.ENTITY_INTERACT` est émis à la position du mob
  pour chaque interaction clic droit consommée (`Mob.interact` /
  `Player.interactOn`) : nourrissage/apprivoisement/teintage/seau/nom, montée
  d'équidé, inventaire accroupi, briquet sur creeper, tonte manuelle
  (`App::try_interact_nearest_mob` et `App::try_shear_nearest_sheep`), au lieu
  d'être seulement déclaré.
- **Tests** : `drapeau_elytra_glide_tous_les_dix_ticks`,
  `note_block_custom_head_lit_note_block_sound_de_la_tete` (assertions
  `NOTE_BLOCK_PLAY`), `clic_droit_nourrir_emet_entity_interact`,
  `atterrissage_sans_degat_emet_hit_ground`,
  `vol_elytre_emet_elytra_glide_tous_les_dix_ticks` ; suites
  `physics::player::` (72 passés, 1 ignoré), `redstone::integration::` (8),
  `app::mobs::tests::` (129 passés, 1 ignoré) et
  `evenements_de_jeu_consommation_et_equipement` vertes.

### Moteur données : table dense id de bloc → nom et hachage rapide nom → id
- **`minecraft_data/load.rs`** : table dense `BLOCK_NAME_DENSE` (`id de bloc →
  &'static str`, chaînes internées une fois comme les noms d'items) alimentée
  au chargement de `blocks.json`, et hachage `FastStrHasher` (mots 8/4/2/1
  octets, style Fx) pour les tables `nom → id` des blocs (`BY_NAME`) et des
  items (`ITEM_ID`), à la place du `HashMap` SipHash par défaut.
- **`minecraft_data/access.rs`** : `block_name` lit la table dense (repli
  `block_by_id` conservé hors chargement) ; tests d'équivalence exhaustive
  (`block_name_dense_equivalent_a_block_by_id`,
  `tables_nom_vers_id_hachage_rapide_equivalentes`) et mesures reproductibles
  `bench_block_name_dense` (2 000 000 lectures : 4,193 → 3,951 ms, **×1,06**)
  et `bench_id_by_name_fast_hasher` (2 000 000 recherches : 39,719 → 33,045 ms,
  **×1,20**).
- **Tests** : `minecraft_data::access::tests::` 10 passés, 3 ignorés.

### Moteur mesher : masque vidé une fois, teintes pré-quantifiées (gain ×1,08)
- **`world/mesher/greedy.rs`** : le masque 2D n'est plus remis à zéro à chaque
  tranche de `greedy_2d_slice` (16 × la taille du masque réécrite par face et
  par fenêtre) : `extract_quads` le vide une seule fois et la fusion efface
  intégralement chaque run consommé (invariant « masque vide en sortie »).
  Nouveaux helpers `pack_tint_rgb`, `pack_mask_cell_packed`,
  `registry_tint_packed` (cache dense `(bloc, face)`) et
  `GreedyVertex::new_packed_light_layer_packed_tint_at` : la teinte du quad
  est quantifiée une seule fois (`pack_tint_rgb`) au lieu de 12 `pack_tint`
  pour ses 4 sommets.
- **`world/mesher/biome_color.rs`** : `PackedColumnTint` / cache paresseux
  `packed_columns` et `ChunkBiomeTints::face_tint_packed` (teintes herbe /
  feuillage / eau quantifiées une fois par colonne, constantes sapin /
  bouleau / nénuphar en `OnceLock`), `pack_tint_rgb_u8`.
- **`world/mesher/mod.rs`** : `MeshBuffers::push_greedy_quad` résout la teinte
  packée une fois par quad et passe par le constructeur pré-quantifié.
- **Mesure reproductible** (`bench_mesh_column_sections_16`, 16 colonnes 4×4,
  3 passes, 84 717 quads) : 1,91 ms/colonne → 1,77 ms/colonne, **gain ×1,08**
  (couche d'atlas par quad et passe extras filtrée : 2,07 → 1,77 ms/colonne,
  ×1,17 cumulé).
- **Tests** : `teinte_packed_egale_teinte_flottante` (équivalence bit à bit
  `face_tint` + `pack_tint` vs `face_tint_packed`, cache compris) ; suite
  `world::mesher::` (91 passés, 13 ignorés) verte.

## [Unreleased]

### Gameplay pêche : arrêt de la ligne sur propriétaire absent ou mort
- **`world/fishing.rs`** : `shouldStopFishing` complété comme
  `FishingHook.shouldStopFishing(Player)` : la ligne est remontée
  silencieusement (sans son ni usure) si `getPlayerOwner() == null`
  (`owner == None`) ou si le propriétaire n'est plus vivant
  (`!isRemoved() && isAlive()`, nouvelle variante
  `should_stop_fishing_alive` / `tick_with_owner_and_rod_alive`, les anciennes
  API restant compatibles). `FishingState::tick` (physique pure de test)
  suppose un propriétaire vivant au bouchon.
- **`app/mobs.rs`** : `tick_fishing` transmet `alive = !self.dead &&
  player_health.health > 0.0` ; à la mort du joueur, le bouchon et l'état de
  touche sont réinitialisés au tick suivant.
- **Tests** : `proprietaire_absent_ou_mort_remonte_la_ligne` ; suite
  `world::fishing::` (24 passés) et tests applicatifs `peche` (8 passés) verts.

## [Unreleased]

### Moteur mesher : couche d'atlas résolue une fois par quad (gain ×1,04)
- **`world/mesher/greedy.rs`** : nouveau `GreedyVertex::new_packed_light_layer_at`
  (couche d'atlas déjà résolue) ; `new_packed_light_at` reste l'enveloppe
  compatible. Le mesher résout `register_atlas_layer` une seule fois par quad
  (`push_greedy_quad`) puis construit les 4 sommets avec cette couche, au lieu
  de refaire la clé UV, le hachage et l'accès thread-local par sommet.
- **`world/mesher/mod.rs`** : `mesh_window_with_borders_identique_aux_sections_isolees`
  compare désormais avec des teintes explicites (`mesh_window_with_borders_and_tints`
  vs `mesh_section_with_tints`) : le test ne dépend plus de la graine globale
  `WORLD_SEED` modifiable par les tests parallèles (supprime une flakiness
  intermittente).
- **Mesure reproductible** (`bench_mesh_column_sections_16`, 16 colonnes, 3
  passes) : meilleur 1,98 ms/colonne → 1,90 ms/colonne, **gain ×1,04** (et
  ×1,09 cumulé avec le drapeau `needs_extras` du commit précédent, 2,07 →
  1,90 ms/colonne).
- **Tests** : suite `world::mesher::` (90 passés, 13 ignorés) verte.

## [Unreleased]

### Moteur mesher : passe extras filtrée par la grille (`needs_extras`)
- **`world/mesher/greedy.rs`** : `MeshGrid::build_impl` précalcule un nouveau
  drapeau par palette/cellule (bit 2 de `opaque`) indiquant si la cellule doit
  passer par `emit_section_extras` (bloc non cubique **ou** porteur d'un fluide,
  waterlogging compris via `fluid_of_state_or_waterlogged`). Le bit 1
  d'exclusion du greedy reste inchangé (les blocs pleins waterloggés comme les
  feuilles restent maillés par le greedy). Nouveau `MeshGrid::needs_extras`.
  Évite pour chaque cube plein du terrain deux lookups de fluide + un test
  `is_non_cube` dans la boucle par section.
- **`world/mesher/mod.rs`** : `emit_section_extras` saute immédiatement les
  cellules sans drapeau extras avant de lire `state_block`.
- **Mesure reproductible** (`bench_mesh_column_sections_16`, 16 colonnes, 3
  passes) : meilleur 2,07 ms/colonne → 1,98 ms/colonne, **gain ×1,05** sur le
  maillage complet d'une colonne (84717 quads identiques).
- **Tests** : `cube_plein_waterlogge_emet_quand_meme_son_eau` (feuilles
  `oak_leaves[waterlogged=true]` : l'eau est toujours émise et le cube reste
  maillé) ; suite `world::mesher::` (89 passés, 13 ignorés) verte.

## [Unreleased]

### Items : lore (`display.Lore`) et fonctions `/item modify` étendues
- **`minecraft_data/item_meta.rs`** : champ `lore` (`display.Lore`, liste de
  composants JSON lus en texte brut, écrits en `{"text":…}`), inclus dans
  `is_empty`, la fusion d'enclume (`combine`) et la préservation NBT ; test
  `lore_nbt_aller_retour_et_fusion`.
- **`ui/tooltip.rs`** : lignes de lore affichées en `DARK_PURPLE`
  (`ItemStack.LORE_STYLE`) après les enchantements et avant `Unbreakable`,
  comme Vanilla ; test
  `lore_affiche_en_violet_apres_enchantements_avant_incassable`.
- **`command/commands.rs`** : `apply_item_modifier_json` supporte désormais
  `set_lore` (`lore`, `replace`), `set_damage` (`damage`, `add`),
  `set_enchantments` (`enchantments`, `add`, livre → `enchanted_book`),
  `enchant_randomly` (liste blanche ou enchantements applicables, livre →
  `enchanted_book`), `enchant_with_levels` (`levels`, `treasure`, réutilise
  `loot::enchant_item_with_levels`), `set_potion` (`id`) et `set_nbt`
  (fusion récursive SNBT des champs connus d'`ItemMeta`) en plus de
  `set_count`/`set_name`. Écarts documentés en tête : `conditions` non
  évaluées (no-op), clés NBT non modélisées par `ItemMeta` perdues pour
  `set_nbt`, styles fins des composants non conservés. Test
  `item_modifiers_lore_degats_enchantements_potion_nbt`.
- **`container/grindstone.rs`** : la meule conserve le lore en retirant les
  enchantements (hors malédictions), comme `GrindstoneMenu`.
- **Tests** : suite complète `minecraft_rs` 5407 passés, 0 échec, 123 ignorés.

## [Unreleased]

### Moteur LOD : falaises Ouest corrigées, eau sous le niveau de la mer, file/robustesse/perf
- **`world/lod.rs`** : ordre des sommets de la face **Ouest** inversé (normale
  -X sortante ; toutes les falaises et jupes Ouest étaient éliminées par le
  back-face culling CCW du pipeline LOD) et face Est simplifiée. Nouveau test
  `normales_flancs_toutes_orientees_vers_exterieur` vérifiant les 4 jupes et
  les 4 falaises d'une bosse.
- **`world/lod.rs`** : une colonne lointaine Overworld sous `sea_level` est
  désormais toujours une surface d'eau teintée par le biome (l'aquifère global
  remplit toutes les colonnes sous la mer, pas seulement `ocean`/`river` :
  plus de sol herbeux dans les cuvettes avant l'arrivée du chunk réel) ; test
  `worldgen_lod_lointain_et_palette_biome` étendu. `World::build_lod_column`
  tolère un mutex de chunk empoisonné (`into_inner`).
- **`world/lod_worker.rs`** : échec de création de thread worker dégradé
  proprement (plus de `expect` qui panique le thread principal).
- **`render/lod_render.rs`** :
  - éviction croisée `Worldgen` ↔ `Loaded` : `forget_pending_job` nettoie la
    bonne table `pending_*` (une colonne chargée évincée n'est plus perdue) ;
  - meshes chargés prêts mais non téléversés faute de budget par frame
    **différés** (`deferred_loaded`) au lieu d'être jetés/recalculés ;
  - meshes lointains refusés par le budget mémoire mémorisés
    (`rejected_distant`, compteur `rejected_oversize`) : fin de la boucle de
    régénération infinie ;
  - `ready_distant_set` (mirroir O(1) du `VecDeque`, balayage lointain plus
    de `contains` linéaire par clé), cache de la victime GPU
    (`farthest_cache`, invalidé aux insertions/retraits/changements de
    centre), élagages `store.prune_outside`/`ready_distant` uniquement au
    changement de centre/réglages/graine ;
  - test `eviction_croisee_nettoie_la_bonne_table_pending_et_cache_victime`.
- **Tests** : suite complète `minecraft_rs` 5404 passés, 0 échec, 123 ignorés.

### Moteur mesher : `MeshGrid` sans zéro-initialisation (gain ×1,17)
- **`world/mesher/greedy.rs`** : `MeshGrid::build` n'initialise plus les quatre
  tableaux denses (`states`, `blocks`, `light`, `opaque`, ~128 Kio par fenêtre
  de 4 sections) avant de les réécrire intégralement : capacité réutilisée
  (`set_len` après `reserve`, types `Copy` sans `Drop`), seules les lignes Y
  hors monde (`y = -1` / `y = 384`, au plus deux) sont remplies avec les
  valeurs de bord Vanilla. `build_impl(prezero)` conserve l'ancien chemin pour
  la mesure.
- **Mesure reproductible** (`bench_meshgrid_sans_zero_init`, 6 fenêtres ×20) :
  12,01 ms → 10,24 ms, **gain ×1,17** sur la construction de grille.
- **Tests** : `meshgrid_sans_zero_init_egal_zero_init` (égalité cellule par
  cellule avec/sans zéro-init, bornes `y = -1` et `y = 384` comprises) ;
  suite `world::mesher::` (88 passés, 13 ignorés) verte.

## [Unreleased]

### Rendu entités : `CustomHeadLayer` complet (têtes dragon/piglin, objets sur la tête)
- **`render/entity/equipment.rs`** : `CustomHeadLayer` fidèle à Vanilla 1.20.1 :
  - modèles dédiés `DragonHeadModel` (256×256, 7 boîtes dont la mâchoire) et
    `PiglinHeadModel` (64×64, 6 boîtes dont les deux oreilles), animés par
    `walkAnimation.position` (`dragon_jaw_angle` / `piglin_ear_rotations`, qui
    utilisaient auparavant le modèle humanoïde 8×8×8 générique avec animation
    nulle) ;
  - chaîne de transformation exacte (`head` · `S(1.1875,-1.1875,-1.1875)` ·
    `T(0, 0.0625, 0)` pour villageois/zombie-villageois · `S(-1,-1,1)` ·
    `yRot=180°`) et pose de tête issue de `layer_part_transform` + état
    d'animation (au lieu de la pose neutre statique) ;
  - règles **bébé** (`T(0,0.03125,0)·S(0.7)·T(0,1,0)` avant le pivot, sauf
    villageois) et garde `supports_head_layer` (les familles sans
    `CustomHeadLayer` — witch, vex, allay, animaux — n'en reçoivent pas) ;
  - **objets non-crânes/non-armures** sur l'emplacement tête (citrouille
    sculptée, bloc via `/item replace`) rendus par `translateToHead` ·
    `T(0,-0.25,0)·Ry(180°)·S(0.625,-0.625,-0.625)` (· `T(0,0.1875,0)` pour
    villageois) · `display.head` (`ItemDisplayContext.HEAD`, nouveau contexte
    dans le résolveur de transforms d'items) · modèle de bloc 3D ou
    `item/generated` ; nouveau champ `EntityEquipment::head_item` alimenté par
    `from_stacks*` et l'aperçu joueur (`app/frame.rs`). Écart documenté :
    bouclier sur la tête via `/item` rendu en icône, pas en `ShieldModel`.
- **`render/models.rs`** : le joueur 3ᵉ personne et l'aperçu d'inventaire
  utilisent `player_custom_head_layer` animé par `limb_swing` et
  `player_head_item_layers` ; pivot de tête factorisé (`player_head_transform`).
- **Tests** : `tetes_dragon_et_piglin_modeles_et_animation`,
  `objet_tete_non_crane_rendu_translate_to_head` ; suites
  `render::entity::` (447) et `render::models::` (48) vertes.

## [Unreleased]

### Rendu entités : couches Vanilla manquantes (yeux émissifs, habits du stray, blocs des golems, Riptide)
- **`render/entity/mod.rs`** : couches `PhantomEyesLayer` (`phantom_eyes.png`) et
  `SpiderEyesLayer` (`spider_eyes.png`, araignée et araignée venimeuse), et
  `EnderEyesLayer` passée en passe **émissive** (`RenderType.eyes` /
  `entityTranslucentEmissive`) ; `StrayClothingLayer` (`stray_overlay.png`)
  rendue sur `HumanoidModel.createMesh(CubeDeformation(0.25), 0)` (64×32,
  même pose de squelette, après l'équipement comme dans `StrayRenderer`).
- **`render/entity/equipment.rs`**, **`render/entity/held.rs`** :
  `block_state_layers` résout le modèle de blockstate (`world::mesher::
  state_variant`, `ModelRotation` et rotation UV `BlockFaceUV`), regroupé par
  texture via `faces_to_layers` ; `SnowGolemHeadLayer` attache la citrouille
  sculptée à `head` (`T(0, −0.34375, 0) · Ry(180°) · S(0.625, −0.625,
  −0.625)`), masquée quand `snow_golem_pumpkin_removed` est vrai ;
  `IronGolemFlowerLayer` place le coquelicot dans `right_arm` pendant
  `iron_golem_offer_flower_tick > 0` (`T(−1.1875, 1.0625, −0.9375) ·
  T(0.5, 0.5, 0.5) · S(0.5) · Rx(−90°)`).
- **`render/entity/variants.rs`**, **`entity/mob.rs`** :
  `EntityVisualData::snow_golem_pumpkin_removed` alimenté par
  `Mob.variants.snow_golem_pumpkin == Some(false)` (tonte aux cisailles).
- **`render/models.rs`** : `SpinAttackEffectLayer` du joueur 3ᵉ personne
  (Riptide) : trois boîtes `16×32×16` (`trident_riptide.png`, 64×64) avec
  `Ry(ageInTicks × −(45 + 5·i)°) · S(0.75·i) · T(0, −0.2 + 0.6·i, 0)`.
  Écart documenté : `Deadmau5EarsLayer` (skin `deadmau5`) non portée faute de
  texture de skin locale ; le roulis `IronGolemRenderer.setupRotations` dépend
  du nombre de cycles de marche complet (perdu par la phase 0..1 gelée du
  rendu) et reste non porté.
- **Tests** : `couches_yeux_emissives_et_habits_stray`,
  `golem_de_neige_citrouille_et_golem_de_fer_fleur`,
  `couche_attaque_tournoyante_riptide` ; suites `render::entity::` (445) et
  `render::` (889 passés, 18 ignorés) vertes.

### Rendu entités : modèles 3D des blocs tenus en main (`BlockItem`/`ItemInHandLayer`)
- **`render/item_atlas.rs`** : nouveau `block_item_faces` (privé au crate) qui
  expose les faces du modèle d'item 3D d'un `BlockItem` (`item/<nom>` +
  chaîne `parent` `block/<nom>`, ou repli `block_model(block_id)`), avec coins
  `0..1` modèle, UV locales du sprite `BlockFaceUV` (rotation 90°/180°/270°
  comprise), clé de texture d'atlas et teinte `BlockColors` (`tintindex`).
  Les modèles plats `builtin/generated` (torche…) et d'entité
  `builtin/entity` (coffre, lit, bannière…) renvoient `None` (repli icône
  plate existant).
- **`render/entity/equipment.rs`** : `block_item_layers` construit une couche
  `EntityLayer` **par texture** (cube de pierre : 1 ; herbe : 4 textures
  terre/côté/dessus/surcouche), avec le `translate(-0.5)` d'`ItemRenderer`,
  les triangles CCW du `FaceBakery` et la lumière `[block, sky]` ; utilisé par
  `ItemInHandLayer` des mobs (`held_item_layers_with_animation`, reflet
  compris), l'aperçu du joueur, les objets portés au sol des couches spéciales
  (`FoxHeldItemLayer`, `PandaHoldsItemLayer`, sorcière/villageois au contexte
  `ground`) et les armor stands. `HeldItem::from_stack` d'un bloc reste
  résolu par `item_block_item_of`.
- **`render/models.rs`**, **`render/entity/armor_stand.rs`**,
  **`render/entity/held.rs`** : `player_item_layers`/`player_held_item_layers`
  et `held_flat_layers` remplacent le refus de rendre les blocs tenus ; un
  `BlockItem` est désormais visible en 3ᵉ personne et dans l'aperçu
  d'inventaire avec son vrai modèle 3D (plusieurs couches possibles).
  Écart documenté : les modèles `builtin/entity` (coffre, lit…) gardent
  l'icône plate ; pas de rendu des couches translucides de blocs tenus
  (verre teinté, glace) au-delà de la passe `entityCutout`.
- **Tests** : `block_item_faces_cube_multi_textures_et_exclusions` (cube,
  herbe multi-textures, exclusions torche/coffre),
  `objet_bloc_tendu_modele_3d_et_textures_multiples` (mob pierre/herbe/torche),
  `panda_assis_porte_un_bloc_en_modele_3d` (couche `ground`),
  `objet_tenu_troisieme_personne_visible` étendu au cube 3D (24 sommets,
  36 indices) et au repli torche/coffre ; suites `render::models::` (47),
  `render::entity::` (443) et `render::item_atlas::` vertes.

### Rendu entités : objets tenus fidèles (`ItemInHandLayer`) et couches portées (renard, panda, sorcière, villageois, dauphin)
- **`render/entity/equipment.rs`** : `ItemInHandLayer` des mobs et des
  armor stands utilise désormais la pose **étendue** du bras (`setupAnim`),
  `translateToHand` + rotations de main (`item_in_hand_transform`), le display
  `thirdperson_righthand`/`lefthand` du modèle JSON (`item_hand_transforms`) et
  la géométrie `item/generated` 3D à deux faces (8 sommets, 24 indices) comme
  le joueur, au lieu d'un quad plat sans transformation d'objet. Bébés :
  `if (model.young) { translate(0, 0.75, 0); scale(0.5) }` exact ; `layer_world_transform`
  / `layer_part_transform` séparent la pile de pose des couches de l'échelle
  globale 0.5 normalisée du moteur. `item_model_display_transform` gère le
  contexte `ground` (`ItemDisplayTransform::GENERATED_GROUND`).
- **`render/entity/held.rs`** (nouveau), **`render/entity/mod.rs`** : portage
  des couches d'objets portés hors main : `FoxHeldItemLayer` (tête posée,
  `getHeadRollAngle`, lacet/tangage, variantes endormie et bébé),
  `PandaHoldsItemLayer` (panda assis non effrayé, oscillation du repas),
  `WitchItemLayer` sur `CrossedArmsItemLayer` (potion devant le nez posé,
  autre objet croisé sur les bras), `CrossedArmsItemLayer` des villageois et
  marchands errants, `DolphinCarryingItemLayer` (décalage selon `getXRot`).
  Gauchers : la main principale d'origine est relue dans `off_hand` après
  l'échange de `Mob::render_visuals`. Écarts documentés : blocs tenus rendus
  par l'icône plate de l'atlas ; dauphin bébé à l'échelle 1 du renderer Java.
- **`render/entity/armor_stand.rs`** : objet tenu en `item/generated` 3D +
  display `thirdperson_*` (mêmes transformations que le joueur et les mobs),
  reflet inchangé.
- **`entity/mob.rs`** : `EntityAnimationState::sitting` alimenté pour le panda
  (`PandaState::is_sitting`).
- **Tests** : `render::entity::held::tests` (7 : renard/endormi/bébé, panda
  assis/effrayé/repas, sorcière potion/objet croisé, villageois/marchand/gaucher,
  dauphin tangage, familles sans couche),
  `objet_tenu_modele_3d_et_bebe` (géométrie 3D, échelle bébé, pose d'arc du
  squelette), tests existants `render::entity::` mis à jour (441 passés) et
  suite `render::` (883 passés, 18 ignorés) verte.

### Gameplay/rendu : flèches et dards d'abeille plantés (`ArrowLayer`/`BeeStingerLayer`)
- **`entity/health.rs`**, **`entity/mob.rs`** : compteurs Vanilla
  `arrow_count`/`remove_arrow_time` et `stinger_count`/`remove_stinger_time`
  (`LivingEntity.DATA_ARROW_COUNT_ID`/`DATA_STINGER_COUNT_ID`, transitoires
  non persistés) ; décroissance fidèle de `LivingEntity.tick`
  (`20 × (30 − count)` ticks avant chaque retrait) sur le joueur et les mobs
  (tick normal et passager).
- **`entity/projectile.rs`**, **`app/mobs.rs`** : `AbstractArrow.onHitEntity`
  incrémente `arrow_count` d'un mob ou du joueur quand une flèche/flèche
  spectrale (jamais un Trident) touche sans PierceLevel ; `Bee.doHurtTarget`
  incrémente `stinger_count` du joueur à la piqûre. Les deux chemins sont
  couverts par les tests existants (`fleche_touche_un_mob_recul_et_degats`,
  `fleche_percante_traverse_les_mobs_et_s_arrete`,
  `fleche_de_squelette_blesse_le_joueur`) et un nouveau test de piqûre.
- **`render/entity/stuck.rs`** (nouveau), **`render/entity/mod.rs`**,
  **`render/models.rs`**, **`app/frame.rs`** : portage de
  `StuckInBodyLayer`/`ArrowLayer`/`BeeStingerLayer` sur le joueur 3ᵉ personne
  (Vanilla n'ajoute ces couches qu'à `PlayerRenderer`) — tirage déterministe
  d'une partie/cube des 14 parties du `PlayerModel` via
  `LegacyRandomSource`, direction `(1 − 2u)`, géométrie de flèche
  `ArrowRenderer` (6 quads, `arrow.png`) et de dard `BeeStingerLayer` (4 quads
  croisés double face, `bee_stinger.png`), transformations réelles du modèle
  (`player_world_transform` + pose `setupAnim`, y compris accroupi).
  Écart documenté : ordre des parties distinct de la `HashMap` Java
  (`PartDefinition.children`) et graine d'entité 0 pour le joueur local.
- **`entity/projectile.rs`** : en-tête « Écarts » mis à jour (distributeur
  `tipped_arrow`/`spectral_arrow` déjà porté, compteur de flèches plantées
  désormais rendu).
- **Tests** : `fleches_et_dards_plantes_decrivent_en_vanilla`,
  `parties_joueur_et_tirage_deterministe`,
  `orientation_des_quads_et_double_face`,
  `couches_fleches_et_dards_plantes_du_joueur`,
  `piqure_d_abeille_ajoute_un_dard_plante_et_empoisonne` ; suites
  `render::models::` (47), `render::entity::` (433), `entity::health::` (44),
  `entity::mob::projectile::` (60) et `app::mobs::tests` (126) vertes.

### Rendu entités : couches émissives du Warden (`WardenEmissiveLayer`)
- **`render/entity/mod.rs`** : `EntityLayer`/`EntityTextureBatch` portent un
  drapeau `emissive` (clé de lot `(texture, item_atlas, emissive)` : la base
  `warden.png` opaque et les tentacules émissifs qui réutilisent la même
  texture restent deux lots distincts). `visit_entity_layers_scratch` émet,
  pour `ModelKind::Warden`, les cinq couches de `WardenRenderer` dans l'ordre
  Vanilla : bioluminescence (tête/bras/jambes, alpha 1), pulsations 1 et 2
  (corps/tête/bras/jambes, `max(0, cos(age_ticks × 0,045 [+ π]) × 0,25)`),
  tentacules (`warden.png`, alpha `getTendrilAnimation`) et cœur
  (`warden_heart.png`, alpha `getHeartAnimation`). Sélection des parties par
  `model::render_posed_parts_indices` (hiérarchie/transformations conservées,
  seuls les cubes des parties choisies sont émis).
- **`render/entity/entity_emissive.wgsl`**, **`render/pipelines.rs`**,
  **`render/mod.rs`**, **`render/passes.rs`** : pipeline et shader émissifs
  dédiés (`entityTranslucentEmissive` : sans échantillonnage de lightmap,
  alpha = `texture.a × tint.a`, brouillard multiplicatif, mélange alpha, sans
  écriture de profondeur ni culling pour les côtes/tentacules plans) ; la
  passe des entités dessine les lots opaques puis les lots émissifs ;
  l'empreinte de reconstruction inclut les animations de tentacules/cœur.
- **`entity/mob.rs`** : commentaire d'écart mis à jour (les animations
  `WardenAnimation` et les couches émissives sont désormais consommées par le
  rendu).
- **Tests** : `couches_emissives_warden_textures_alpha_et_parties` (6 couches,
  chemins, alphas, comptes de sommets par parties, phase inversée des
  pulsations, séparation des lots `warden.png` opaque/émissif) ; suites
  `render::entity::` (431) et `render::models::` (46) vertes.

### Gameplay commandes : block entity par défaut à la pose (`/setblock`, `/fill`, `/clone`)
- **`command/commands.rs`** : `BlockInput.place` crée désormais le block
  entity **par défaut** du bloc dès que l'état change
  (`Level.setBlock` → `EntityBlock.newBlockEntity`) avant de charger le NBT
  (`BlockEntity.load`), pour `/setblock`, `/fill` et `/clone`. Les blocs de
  commande posés par commande enregistrent leur état dans
  `World::command_blocks` (mode/orientation/conditionnel de l'état posé) et
  acceptent `Command` en NBT ; un bloc de commande cloné sans état sérialisé
  est recréé par défaut.
- **`app/containers.rs`** : `App::register_placed_block_entity` complète les
  types manquants (coffre/coffre piégé, tonneau, boîte de shulker colorée,
  bannière, bibliothèque sculptée, pot décoré) — coffres vides, bannières sans
  motif, pots en briques, etc. dès la pose, comme Vanilla.
- **`world/block_entity/spawner.rs`** : en-tête mis à jour (`/setblock …
  spawner{SpawnData:…}` alimente le générateur ; sans NBT il reste inerte
  comme Vanilla).
- **Tests** : nouveau test `setblock_fill_clone_creent_les_block_entities_par_defaut`
  (coffre, fourneau, spawner NBT, bloc de commande NBT + orientation, bannière,
  bibliothèque, pot, boîte de shulker, `/fill … barrel`, `/clone` avec items
  et clone d'un bloc sans block entity source) ; suites
  `command::commands::tests` (116), `app::containers::tests` (106) et
  `world::block_entity::` (357) vertes.

### Moteur blocs : classification dense des états traversés (`Entity.checkInsideBlocks`)
- **`world/block/environment.rs`** : nouvelle table dense `état → drapeaux`
  (`inside_state_flags`, `INSIDE_WATER/BUBBLE_COLUMN/LAVA/FIRE/CACTUS/
  POWDER_SNOW/*_CAULDRON/SWEET_BERRY_AGED/WITHER_ROSE/CAMPFIRE/
  BIG_DRIPLEAF_NONE`) construite une fois depuis le calcul direct
  exhaustif (`inside_state_flags_direct`). Les scans par cellule d'AABB du
  joueur (`app/gameplay.rs::update_environment`) et des mobs
  (`entity/mob.rs::refresh_inside_blocks` + escalade poudreuse) lisent ces
  drapeaux au lieu de refaire `block_name` + `match` + `property` par
  cellule et par tick ; la classification `sweet_berry_bush` tient compte de
  `age > 0` et `big_dripleaf` de `tilt=none`.
- **`world/block/bubble_column.rs`** : `effect_for_state_and_above` réutilise
  l'état déjà lu par le scan (plus de double lecture monde ni de second
  `block_of_state`/`block_name` par cellule de colonne de bulles).
- **Tests** : `drapeaux_etats_traverses_equivalents_au_calcul_direct`
  (exhaustif sur tous les états + hors registre),
  `drapeaux_etats_traverses_familles_vanilla` ; `bench_drapeaux_traverses`
  (`#[ignore]`, 2 000 000 d'appels sur 12 états courants, meilleur de 3
  passes) : **14,84 ms → 3,93 ms (×3,77)**. 258 tests `world::block::`, 302
  tests `entity::mob::tests` et tests ciblés `app::gameplay` verts.

### Gameplay blocs : butin des blocs dépendants d'un support à la perte de support
- **`world/block/coral.rs`**, **`sapling.rs`** (pousses et propagule de
  mangrove), **`crops.rs`**, **`amethyst.rs`** (cristaux), **`chorus.rs`**
  (tige/fleur), **`pitcher.rs`** (les deux moitiés), **`dripstone.rs`**
  (stalagmite non supportée) : la destruction par `updateShape`/`tick`
  (`!canSurvive`) met désormais l'état retiré en file
  `World::pending_piston_drops`, équivalent `Block.updateOrDestroy` →
  `destroyBlock(pos, true)` (et `PointedDripstoneBlock.tick` /
  `ChorusPlantBlock.tick`), au lieu de retirer le bloc sans butin ; l'app
  draine déjà cette file et crée les items au sol (`spawn_drops_state`).
- **`world/block/coral.rs`**, **`pitcher.rs`** : en-têtes « Écarts documentés »
  mis à jour (butin en file ; écrasement par Ravager déjà porté par
  `refresh_inside_blocks`).
- **Tests** : assertions de butin ajoutées aux tests ciblés existants
  (`eventail_mural_choisit_le_support_et_tombe_sans_lui`,
  `culture_supprimee_sans_farmland_et_conservee_avec`,
  `chorus_support_et_tick_planifie`, `pitcher_support_et_moitie_haute`,
  `pousse_classique_survie_support_et_retrait`,
  `cristal_survit_et_tombe_si_support_retire`,
  `chute_stalactite_et_stalagmite_non_supportee`).

### Moteur rendu/ombres : chargement groupé par chunk et table dense des blocs d'ombre
- **`world/world.rs`** : `World::shadow_cells_world_batch` /
  `shadow_cells_world_batch_into` regroupent les cellules par chunk via
  `LightQueryScratch` (table ouverte thread-local réutilisée) et ne verrouillent
  chaque chunk qu'une fois ; `shadow_cell_world` reste l'accesseur unitaire
  équivalent.
- **`render/shadows.rs`** : `build_shadow_quads` énumère les cellules de tous
  les casters (ordre z → x → y conservé), lit `(état du dessous, lumière)` en
  lot, puis filtre les blocs d'ombre via la table dense par état
  `SHADOW_STATE_TABLE` (collision pleine une boîte + `RenderShape.INVISIBLE`
  exclu) au lieu de `block_name` + `matches!` + boîtes à chaque cellule.
- **Tests** : `table_dense_ombre_equivaut_au_calcul_direct` (exhaustif sur
  tous les états + hors registre), `batch_ombres_equivaut_shadow_cell_world`,
  `quads_ombres_lot_identiques_au_chemin_naif` (résultat identique sur monde
  plat, barrières et casters bébé) ; `bench_ombres_lot_et_table` (`#[ignore]`,
  256 casters rayon 1,5, meilleur de 3 passes) : **227,60 µs → 121,35 µs
  (×1,88)**.

### Gameplay/rendu : illusionniste — copies miroir clientes, nuages et son
- **`entity/mob.rs`** : nouvel état client `IllusionerRenderState`
  (`clientSideIllusionTicks` + `clientSideIllusionOffsets[2][4]`) et
  `Mob::tick_illusioner_client_side` (port de `Illusioner.aiStep` côté client
  1.20.1) : quand l'Illusioner est invisible, les copies sont déplacées
  aléatoirement toutes les 1200 ticks ou à `hurtTime == 1`
  (`x/z = (-6 + nextInt(13)) × 0,5`, `y = max(0, nextInt(6) - 4)`), avec
  16 particules `CLOUD` (`getRandomX/Y/Z`) et le son local
  `entity.illusioner.mirror_move` ; au premier tick de dégât
  (`hurtTime == hurtDuration - 1`) les copies reviennent au centre.
  `Mob::illusioner_illusion_offsets(partial)` reproduit
  `Illusioner.getIllusionOffsets` (interpolation `pow((ticks - partial)/3,
  0,25)` sur 3 ticks). Nouveau `MobParticleKind::Cloud` mappé vers
  `ParticleKind::Cloud` dans `app/mobs.rs`.
- **`app/frame.rs`** : `IllusionerRenderer.isBodyVisible` est toujours vrai et
  un Illusioner invisible est rendu en **quatre copies** aux offsets
  interpolés (hombre, ombres, lumieres, coloration d'équipe et couches
  associées comprises), au lieu d'être filtré comme une entité invisible
  ordinaire.
- **Tests** : `illusioner_copies_miroir_et_interpolation` (déplacement
  aléatoire, 16 nuages + son, interpolation des offsets, reset à
  `hurtTime == hurtDuration - 1`, relocalisation à `hurtTime == 1`,
  `None` hors Illusioner) ; les 4 tests `illusioner` existants restent verts.
- **Écart restant** : `getBoundingBoxForCulling` élargie de ±3 blocs côté
  Vanilla n'est pas appliquée (culling par AABB d'entité standard).

### Gameplay/rendu : armor stands — bouclier tenu en `ShieldModel` 3D
- **`render/entity/armor_stand.rs`** : un bouclier tenu par un armor stand
  n'est plus un quad plat d'atlas : il passe par `ShieldModel` (poignée +
  plaque `entity/shield_base_nopattern.png` ou `entity/shield_base.png`, puis
  une passe par motif de `BannerPatternInstance` sur la plaque, teinte
  `DyeColor`), comme `ItemInHandLayer` des joueurs et des mobs. La pose de
  l'objet utilise le bras même quand `ShowArms=false`
  (`ArmorStandModel.translateToHand` rétablit temporairement la visibilité du
  bras côté Vanilla) : les objets tenus restent rendus. Le reflet
  d'enchantement (`glint_item_mesh`) couvre la poignée, la plaque et chaque
  motif, et les objets tenus d'un stand sans bras restent inclus.
- **Tests** : `bouclier_tendu_modele_3d_et_reflet` (bouclier uni, sans bras,
  décoré `base` + `cre` + reflet, comptage des couches et sommets) ;
  28 tests `armor_stand` verts.
- **Écart restant** : l'icône d'inventaire du bouclier reste un sprite d'atlas
  2D (pas d'infrastructure de rendu 3D d'item en GUI).

### Moteur rendu/particules : tables denses des couleurs de casse et de poussière
- **`render/particles.rs`** : `block_break_color` (appelée pour chaque
  particule `BlockBreak`/`BlockDust` d'une casse de bloc, d'une explosion ou de
  `/particle block` : recherche de nom + jusqu'à ~50 tests `contains` de
  mots-clés) et `falling_dust_color` (nom + `MapColor` par défaut par
  particule) lisent désormais des tables denses par id de bloc
  (`BLOCK_BREAK_COLOR_TABLE`, `FALLING_DUST_COLOR_TABLE`), construites une
  fois, avec repli direct inchangé hors registre ou données non chargées.
- **Tests** : `tables_couleurs_particules_equivalentes` (équivalence
  exhaustive sur tous les blocs + ids hors registre) ;
  `bench_couleurs_particules_denses` (`#[ignore]`, 200 000 appels, meilleur de
  5 passes) : casse **32,30 ms → 0,33 ms (×97,6)**, poussière
  **1,06 ms → 0,33 ms (×3,2)**. Les 54 tests `render::particles::tests`
  restent verts.

### Gameplay/rendu : armor stands — `ItemMeta` conservée, ornementations et reflet
- **`entity/armor_stand.rs`** : `swap_equipped_item` / `set_equipped_item`
  échangent des `EquippedItem` complets au lieu de simples `ItemStack` :
  `ItemMeta` (enchantements, `Trim`, teinte cuir, nom) et compound brut sont
  conservés quand un joueur équipe ou retire une pièce (`swap_item` reste un
  wrapper sans métadonnées pour compatibilité).
- **`app/gameplay.rs`** : `try_interact_armor_stand` transmet la `ItemMeta` de
  la main sélectionnée au stand et la restitue sur la main du joueur lors du
  retrait (`Inventory::set_meta`), comme `ArmorStand.swapItem` Vanilla qui
  déplace la pile avec son tag.
- **`render/entity/armor_stand.rs`** : `equipment_from_equipped` propage la
  métadonnée de chaque emplacement (`ArmorPiece::from_stack_with_meta` /
  `HeldItem::from_stack_with_meta`), les pièces ornées émettent leur couche de
  trim (`HumanoidArmorLayer.renderTrim`), et `glint_mesh_with_layer` /
  `glint_item_mesh` produisent les maillages de reflet (armure échelle 0,16,
  objets tenus échelle 8,0) ; `app/frame.rs` et `render/passes.rs` câblent
  l'équipement complet et ajoutent les stands à la passe glint.
- **`world/java_entity.rs`** : test d'aller-retour NBT Java incluant la
  métadonnée (`Protection IV` + trim `coast`/`gold`) du casque d'un stand.
- **Tests** : `swap_equipped_conserve_meta_et_raw`,
  `equipement_meta_trim_et_reflet`,
  `armor_stand_conserve_la_meta_des_pieces`, `armor_stand_nbt_round_trip`
  (métadonnée) ; 27 tests `armor_stand` et 19 `render::entity::equipment`
  verts.
- **Écart restant** : un bouclier tenu par un armor stand est rendu comme un
  quad plat d'atlas (pas de `ShieldModel` 3D) ; la métadonnée typée revient au
  joueur mais le compound brut d'un item Java inconnu ne peut pas être porté
  par l'inventaire moteur.

### Moteur rendu/particules : filtre dense des blocs animables (`animate_tick`)
- **`render/particles_ambient.rs`** : nouvelle table dense
  `bloc → animateTick potentiel ?` (`MAY_ANIMATE_TABLE`, un octet par bloc)
  construite une fois depuis `block_may_animate_slow` : le balayage
  `ClientLevel.animateTick` (1 334 positions aléatoires par tick) testait
  jusqu'ici chaque position non-air via `block_name` + plusieurs parcours de
  chaîne (`_leaves`, blocs tombants/suspects, capteurs sculk, bougies) puis la
  longue table `match name`. Le filtre est géométriquement exhaustif
  (familles + tous les noms traités) et rejette air/pierre/terre/planches/eau
  en une lecture indexée. Équivalence table/calcul direct vérifiée sur tout le
  registre (`table_dense_des_blocs_animes`) ; `bench_animate_tick_blocs_ordinaires`
  (`#[ignore]`, 1 000 000 d'appels sur pierre/terre/planches/eau) :
  25,137 ms → 3,139 ms (**×8,01**). Les 29 tests `particles_ambient` restent
  verts.

### Gameplay/distributeur : selle sur toute entité `Saddleable` + sons
- **`app/containers.rs`** : `resolve_dispenser_mob_equip` (branche `Saddle`)
  suit `DispenseItemBehavior.bootStrap` 1.20.1 : recherche parmi les mobs
  devant le distributeur celui qui vérifie `Saddleable.isSaddleable() &&
  !isSaddled()` (cochon/strider adulte vivant, chameau, équidé apprivoisé
  adulte) via `Mob::is_saddleable`/`is_saddled`, puis appelle
  `Mob::equip_saddle` (au lieu de limiter aux seuls équidés apprivoisés et
  d'écrire directement `horse_saddled`). Le son d'équipement renvoyé par
  `equip_saddle` (`entity.pig.saddle` / `entity.strider.saddle`, volume 0,5,
  pitch 1,0, à la position de l'entité devant) est ajouté aux sons du
  distributeur ; un bébé non sellable reste refusé et la selle est éjectée.
- **`app/frame.rs`** : la file de sons `dispenser_sounds` est transmise à
  `resolve_dispenser_mob_equip`.
- **Tests** : `dispenser_saddle_pig_strider_camel_et_son` (cochon, strider,
  chameau + sons, cochon bébé refusé/éjecté) et les 60 tests `dispenser_`
  verts.

### Moteur rendu/météo et éclairs : heightmap par sections vides et tables denses
- **`world/chunk.rs`** : nouvelle `Chunk::highest_state_y_where(x, z, pred)` qui
  parcourt les sections 16³ de haut en bas en sautant celles entièrement vides
  (`section_is_empty`) au lieu de balayer les ~300 blocs d'air au-dessus du
  relief.
- **`render/weather.rs`** : `motion_blocking_height` s'appuie sur ce parcours
  (boîtes de collision par état lues en tranche dense sans allocation via
  `physics::collision::block_collision_boxes_for_state` + fluide) ;
  `splash_surface` utilise la même tranche non allouante et une table dense
  `état → fumée de pluie` (`STATE_RAIN_SMOKE` : magma ou feu de camp `lit=true`)
  au lieu de relire `block_name`/`property` à chaque goutte. Équivalence
  vérifiée (test dédié comparant le balayage naïf, exhaustif sur les états pour
  la fumée) ; `bench_hauteur_pluie_sections_vides` (`#[ignore]`, 50 000 appels
  sur colonne chargée) : 39,649 ms → 2,713 ms (**×14,62**).
- **`entity/lightning.rs`** : `motion_blocking_height` et `world_surface_top`
  (recherche de paratonnerre, cibles d'éclair, `isRainingAt`) passent aussi par
  le parcours par sections au lieu du balayage complet 0..384 ; mêmes résultats
  (tests éclairs/paratonnerre verts).

### Gameplay/mort : `CombatTracker.recheckStatus` piloté par l'horloge
- **`entity/damage_source.rs`** : `CombatTracker` porte l'état complet de
  Vanilla (`tickCount`, `lastDamageTime`, `combatStartTime`/`combatEndTime`,
  `inCombat`, `takingDamage`), `record_damage_with_status` appelle
  `recheckStatus` avant d'empiler et n'entre en combat que si l'entité est
  vivante et que la source a un auteur (`shouldEnterCombat`),
  `recheck_status` purge le journal après 100 ticks sans dégâts (300 en
  combat) ou dès la mort, et `get_combat_duration` est exposé.
- **`entity/health.rs` / `app/frame.rs`** : `PlayerHealth::tick_combat_tracker`
  met à jour l'horloge de `mob.tickCount` (`level_render_ticks`, indépendante
  de `doDaylightCycle`) et appelle `recheck_status` toutes les 20 ticks comme
  `LivingEntity.baseTick` ; `ServerPlayer.die` purge le tracker après lecture
  du message de mort.
- **Tests** : `combat_tracker_recheck_status_purge_et_combat` (seuils 100/300,
  entrée en combat, purge à la mort, purge avant nouvelle touche) et
  `tick_combat_tracker_purge_le_journal` (intégration joueur).
- **Écart restant** : composants stylés (`bad_respawn_point` avec lien
  cliquable/hover) toujours rendus en texte brut.

### Moteur : tables denses de suffocation, contour d'interaction, fluides et fleurs
- **`physics/collision.rs`** : `is_suffocating` (utilisé par `Entity.isInWall`
  pour le joueur et chaque mob à chaque tick) et `interaction_outline_for_state`
  (raycast de chaque frame) lisent désormais des tables denses par état
  (`STATE_SUFFOCATING`, `STATE_INTERACTION_OUTLINES`), construites une fois,
  avec repli direct inchangé hors registre. Équivalence exhaustive sur tous
  les états ; `bench_suffocation_et_contour` (`#[ignore]`, 1 000 000 paires) :
  26,856 ms → 2,241 ms (**×11,98**).
- **`world/fluid/sim.rs`** : `can_hold_fluid_state` (`FlowingFluid.canHoldFluid`)
  passe par une table dense de drapeaux par état (waterloggable, collision,
  exclusion sans collision) au lieu de relire `property("waterlogged")`, les
  boîtes et le nom à chaque voisin lors d'une diffusion. Équivalence
  exhaustive sur tous les états et combinaisons eau/lave/source ;
  `bench_can_hold_fluid` (`#[ignore]`, 1 000 000 appels) : 2,408 ms →
  1,673 ms (**×1,44**).
- **`entity/mob.rs`** : `is_flower_block` (`BlockTags.FLOWERS`, parcouru par
  `BeePollinateGoal.findNearestBlock` en spirale 5×5×5) lit une table dense
  `bloc → bool` ; équivalence exhaustive sur tous les blocs ;
  `bench_fleurs_dense` (`#[ignore]`, 1 000 000 tests) : 12,458 ms → 1,748 ms
  (**×7,13**).

### Gameplay/entités : désépawn et persistance `DespawnDelay` du lama marchand
- **`entity/mob.rs`** : `TraderLlama.maybeDespawn` (TraderLlama.java:61-79) :
  `TRADER_LLAMA_DESPAWN_DELAY` = 47 999 par défaut pour un `TraderLlama`,
  décrémenté par tick sauf apprivoisé (`horse_tamed`), monté par le joueur ou
  attaché (`LeashHolder` non nul) ; à zéro, `dropLeash(true)` puis `discard`.
  `DespawnDelay` est écrit/relu en NBT Java uniquement pour le lama marchand
  (toujours écrit, relu s'il est présent), en plus de la persistance native
  `entities.json` déjà générique.
- **`app/mobs.rs`** : l'appel `tick_trader_llama_despawn(ridden_here)` est câblé
  dans la boucle des mobs (après le tick, avec l'état de monture joueur).
- **Tests** : `lama_marchand_despawn_delay_et_nbt` (défaut, décrément, blocages
  apprivoisé/monté/attaché, seuil zéro + discard, aller-retour NBT, lama
  ordinaire inchangé).
- **Écart restant** : la laisse lama → `WanderingTrader` n'étant pas
  représentée par `LeashHolder` (joueur ou nœud seulement), le compteur du lama
  avance indépendamment (même échéance que le marchand à 48 000) et n'est pas
  suspendu pendant une session de commerce ; `TraderLlamaDefendWanderingTraderGoal`
  reste non porté pour la même raison.


### Gameplay/entités et conteneurs : hitbox dynamique de l'ours polaire, bonus d'XP de la meule
- **`entity/mob.rs`** : `PolarBear.getDimensions` (`PolarBear.java:189-195`) :
  nouvelle `Mob::polar_bear_dimension_factor()` (`1 + stand_animation / 6`
  quand `stand_animation > 0`, sinon `1`) appliquée à `Mob::height()` et
  `Mob::aabb()` (hauteur jusqu'à ×2 debout, largeur inchangée ; les ours
  autres espèces restent inchangés). La hitbox, la portée des flèches/coups et
  la ligne de vue suivent désormais l'animation ; test
  `animation_ours_polaire_debout_et_avertissement` étendu (hauteur ×7/6, ×2
  puis ×11/6 en redescendant).
- **`container/grindstone.rs` / `container/mod.rs` / `container/stations.rs` /
  `app/containers.rs`** : `GrindstoneMenu.getExperienceAmount` complet :
  la meule expose toujours `i1 = ceil(total / 2)` dans `xp`, crédité dans
  `Container::pending_xp` **et** enregistré dans `Container::pending_xp_rolls` ;
  l'App tire `i1 + nextInt(i1)` (`award_container_xp` via
  `entity::rand_int`) au drainage de la fenêtre (fermeture ou action
  suivante), comme `ResultSlot.onTake`. `take_pending_xp` reste déterministe
  (consomme les bases sans tirage) et `take_pending_xp_with_rolls` sert l'App.
  Test `meule_prise_expose_la_base_du_bonus_aleatoire` + 6 tests meule verts.


### Gameplay/mort : `CombatTracker` complet et `FallLocation` (messages `death.fell.*`)
- **`entity/damage_source.rs`** : port de `CombatTracker.java` et
  `FallLocation.java` 1.20.1 : `CombatEntry` (source, dégâts, localisation et
  distance de chute), `CombatTracker::record_damage`,
  `get_most_significant_fall` (`IS_FALL` = `fall`/`stalagmite`,
  `ALWAYS_MOST_SIGNIFICANT_FALL` = `out_of_world`, seuil `> 5,0`),
  `get_fall_message` / `get_death_message` couvrant
  `death.fell.accident.<ladder|vines|weeping_vines|twisting_vines|scaffolding|other_climbable|water|generic>`,
  `death.fell.assist` / `.item`, `death.fell.finish` / `.item` et
  `death.fell.killer` ; `block_to_fall_location` et `current_fall_location`
  (dernier bloc grimpable, sinon eau, sinon aucune).
- **`entity/health.rs`** : `PlayerHealth` porte `combat_tracker` (plus `Copy`,
  toujours `Clone`/`PartialEq`), la localisation et la distance de chute
  courantes, et les dégâts réellement encaissés (`last_damage_amount`) ;
  `record_damage_source` empile une `CombatEntry` comme
  `CombatTracker.recordDamage` et `apply_damage_sourced` passe par ce chemin.
  Remise à zéro au respawn/chargement (`reset`).
- **`physics/player.rs`** : `PlayerPhysics.last_climbable_pos`
  (`LivingEntity.lastClimbablePos`), non persisté.
- **`app/gameplay.rs`** : `update_environment` mémorise le bloc grimpable aux
  pieds, calcule la `FallLocation` du tick, la joint aux dégâts de chute et
  l'efface à l'atterrissage (`LivingEntity.checkFallDamage`), puis
  `announce_player_death` lit `combat_tracker.get_death_message`.
- **Tests** : `fall_location_classes_vanilla`,
  `combat_tracker_chute_accident_et_assist_depuis_entrees` (accident échelle,
  assist, assist.item, finish.item, killer, chute ≤ 5),
  `combat_tracker_stalagmite_et_chute_hors_monde`,
  `chute_depuis_echelle_localise_la_chute_et_la_nettoie` (capture, nettoyage,
  message), 42 tests `health`, 3 tests visibilité/message de mort verts.
- **Écarts restants** : `CombatTracker.recheckStatus` (purge temporelle après
  100/300 ticks) non pilotée par une horloge ; composants stylés du lien
  `bad_respawn_point` non modélisés (texte brut).


### Moteur blocs/worldgen : `state_with` dense et tables de connexions/neige de `shape_update`
- **`world/block/registry.rs`** : `state_with` passe par la table dense
  `StatePropFast` (état par défaut + delta d'index Prismarine) au lieu de
  balayer les noms/valeurs par chaînes puis réencoder toutes les propriétés ;
  repli historique inchangé hors registre. Équivalence exhaustive vérifiée
  sur tous les blocs/propriétés/valeurs (mêmes résultats, y compris valeurs
  exotiques `"01"`, propriété répétée et blocs inconnus) ;
  `bench_state_with_dense` (`#[ignore]`, 300 000 appels) : 6,286 ms →
  6,123 ms (gain modeste ×1,03, le balayage restant bon marché sur les blocs
  Vanilla à peu de propriétés).
- **`world/gen/shape_update.rs`** : les prédicats de connexions
  (`is_exception_for_connection`, `is_fence_block`, `is_wooden_fence_block`,
  `is_wall_block`, `is_iron_bars_like`, `is_fence_gate_block`,
  `is_wall_post_override`, `is_stairs_block`), `is_jungle_log` et
  `snow_layers` ne refont plus `block_name` + suffixes ni
  `property(...).parse::<i32>()` à chaque voisin : tables denses
  `bloc → drapeaux`, `bloc → bûche de jungle` et `état → couches de neige`
  construites une fois, repli par nom/propriété hors registre. Équivalence
  exhaustive sur tous les blocs/états ; `bench_connexions_denses`
  (`#[ignore]`, 500 000 classifications + 500 000 couches) : 16,776 ms →
  2,459 ms (**×6,8**).


### Correctif stabilité : `Chunk::from_states` calcule `light_stale`
- **`world/chunk.rs`** : `Chunk::from_states` laissait `light_stale = false`
  alors que `replace_states_from_slice` (référence du test d'équivalence
  `replace_states_from_slice_equivaut_a_from_states`) marque la lumière périmée
  dès qu'un état non aérien change filtre/émission (`light_props_differ(0,
  state)`). Le comportement dépendait donc de l'ordre d'initialisation des
  données dans la suite parallèle (échec reproductible en suite complète,
  succès isolé). `from_states` calcule désormais le même drapeau sur les états
  uniques de la palette (coût nul hors création de palette).

### Rendu/entités : silhouette lumineuse `Glowing` (effet, drapeau NBT et couleur d'équipe)
- **`render/entity/variants.rs`** : `EntityVisualData::glowing: Option<[f32; 3]>`
  porte `Entity.isCurrentlyGlowing()` et `Entity.getTeamColor()` (blanc
  `16777215` par défaut).
- **`entity/mob.rs`** : `Mob::is_currently_glowing()` (`LivingEntity` : effet
  `minecraft:glowing` ou `Entity.hasGlowingTag()` porté par `Mob::glowing` /
  NBT `Glowing`), alimenté dans `render_visuals`/`render_visuals_at`.
- **`world/scoreboard.rs`** : `team_color_rgb` convertit la couleur d'équipe
  `ChatFormatting` (vide/`reset` → blanc, inconnue → blanc) en RGB normalisé.
- **`app/frame.rs`** : la couleur d'équipe du mob (nom scoreboard = UUID Java
  importé/assigné ; un mob natif sans UUID reste blanc, écart documenté) est
  appliquée aux visuels lumineux visibles.
- **`render/entity/mod.rs` + `entity_glow.wgsl` + `render/pipelines.rs` +
  `render/mod.rs` + `render/passes.rs`** : `EntityBatchScratch::build_glowing`
  filtre les entités lumineuses et force la teinte des sommets à la couleur
  d'équipe ; nouveau shader/pipeline `Entity Glow Pipeline` (alpha-cutout
  `entityCutout`, couleur unie sans lumière/brouillard, profondeur `Always`
  sans écriture) et buffers dédiés ; passe dessinée avant les entités
  texturées, donc silhouette colorée visible à travers les murs puis recouverte
  par le modèle texturé là où il est visible (`OutlineBufferSource` de
  Vanilla). L'empreinte des lots inclut la couleur de lueur.
- **Tests** : `lots_silhouette_lumineuse_filtrent_et_teintent` (filtrage,
  teinte par couleur d'équipe, deux couleurs, aucun lumineux → vide),
  `lueur_drapeau_ou_effet_glowing_dans_les_visuels` (drapeau, effet, retrait,
  `render_visuals_at`), `couleur_equipe_rgb_pour_silhouette_lumineuse`,
  `shader_validation::tous_les_shaders_wgsl_compilent` et 28 tests
  `render::entity::tests`, 15 `world::scoreboard::tests`, 15
  `app::frame::tests` verts.
- **Écarts restants** : pas de halo flou autour de l'entité visible ni de
  post-traitement `entityEffect` (la silhouette à travers les murs est une
  passe pleine sans flou) ; pas de contour des joueurs spectateurs
  (mono-joueur, aucun autre joueur) ; les mobs natifs sans UUID Java
  n'appartiennent à aucune équipe du scoreboard.


### Moteur blocs : `state_with_over` par delta d'index dense (gain ×1,35)
- **`world/block/registry.rs`** : `state_with_over` décodait toutes les
  propriétés de l'état puis cherchait chaque nom/valeur par comparaisons de
  chaînes sur les `Vec<String>` du registre. Les 81 noms de propriétés et 125
  valeurs textuelles des données 1.20.1 sont internés dans des tables
  d'hachage FNV-1a bon marché ; une table dense construite une fois associe
  `(bloc, nom) → index de propriété`, `(bloc, propriété, valeur) → index
  Prismarine` et les poids d'encodage. L'état dérivé est calculé par
  `état += (nouvel_index − ancien_index) × poids` sans décoder/encoder les
  autres propriétés ; nom inconnu, valeur exotique (ex. `"01"`), bloc ou état
  hors registre retombent sur le balayage historique au résultat identique.
- **Tests** : `tables_denses_state_with_et_over_equivalentes` (tous les blocs,
  toutes les propriétés et valeurs, états par défaut/max/milieu, combinaisons,
  propriété répétée, noms/valeurs invalides, valeur numérique exotique, bloc
  inconnu et état hors bornes : égalité stricte avec la référence) ;
  `bench_state_props_dense` (`#[ignore]`, 300 000 appels sur escaliers,
  bûches, eau, cultures, clôtures, murs) : décodage+chaînes 8,096 ms → delta
  dense 5,981 ms (**×1,35**).


### Gameplay/entités : apnée, noyade, asphyxie aquatique et étouffement des mobs
- **`entity/registry.rs`** : `MobKind::can_breathe_underwater`,
  `MobKind::max_air_supply` (300 ; 6000 axolotl ; 4800 dauphin) et
  `MobKind::is_water_animal` portent `LivingEntity.canBreatheUnderwater`
  (`MobType.UNDEAD` + surcharges `WaterAnimal`/`Guardian`/`Axolotl`/`Turtle`/
  `Frog` ; `Dolphin` reste à `false`), `Entity.getMaxAirSupply` et la
  distinction `WaterAnimal` (`WaterAnimal.java:43-60`, `handleAirSupply`
  asphyxiant hors de l'eau).
- **`entity/mob.rs`** : nouveau champ `Mob.air_supply` (`Air` NBT, max par
  espèce) et `Mob::tick_air_supply` appelé dans `Mob::tick_ctx` :
  - `LivingEntity.baseTick` l.354-378 : yeux dans l'eau (hors colonne de
    bulles) → `-1/tick` sauf créatures aquatiques/mort-vivants, garde
    **Respiration** du casque (`randInt(niveau + 1) == 0`), noyade à `-20`
    (air remis à 0, 2 dégâts `drown`, `DamageKind::Water` = `BYPASSES_ARMOR`)
    ; hors de l'eau `+4/tick` borné au max ;
  - surcharges `WaterAnimal.handleAirSupply` (poissons, calmars, têtards :
    `-1/tick` hors de l'eau puis 2 dégâts `drown` à `-20`, air 300 dans
    l'eau), `Axolotl.handleAirSupply` (dry-out 6000 existant centralisé),
    `Dolphin.canBreatheUnderwater = false`/`increaseAirSupply → 4800`/`noAI`
    (le dauphin se noie désormais comme Vanilla ; `DolphinState.air_supply`
    et `AxolotlState.air_supply` fusionnés dans `Mob.air_supply`) ;
  - **étouffement** `LivingEntity.baseTick` l.342-343 : `isInWall()` →
    1,0 dégât `in_wall` (`DamageKind::Water`, cadence par l'invulnérabilité
    de 20 ticks), Vex exempté (`noPhysics`).
- **`physics/collision.rs` + `app/gameplay.rs`** : `is_suffocating` et
  `is_in_wall_eye` déplacés dans le cœur physique (`physics::collision`,
  réexportés par `app::gameplay`) pour être partagés par le joueur et les
  mobs.
- **Persistance** : `Air` (Short) lu/écrit dans le NBT Java
  (`apply_entity_base_nbt`/`mob_entity_nbt`) et `air_supply` (optionnel,
  défaut max de l'espèce pour les anciens fichiers) dans `SavedMob`.
- **Tests** : `air_supply_et_apnee_par_espece`,
  `air_supply_noyade_terrestre_respiration_et_mort_vivant`,
  `air_supply_aquatiques_axolotl_et_dauphin`,
  `etouffement_des_mobs_dans_un_mur_et_exception_vex` (+ mise à jour du test
  dauphin), `air_supply_java_import_export`, aller-retour `Air` dans
  `saved_mob_persistance_etendue`, et tests existants
  `etouffement_in_wall_1_degat_toutes_les_10_ticks`/`strider_suffocation_*`
  verts.
- **Écarts restants** : `Depth Strider` des bottes des mobs n'est pas lu par
  la physique aquatique simplifiée ; `isEyeInFluid` approxime l'état du bloc
  aux yeux (pas la hauteur fine du fluide) ; les particules de bulles de
  noyade ne sont pas émises côté moteur ; l'axolotl utilise `world_raining`
  + eau aux pieds/mi-hauteur pour `isInWaterRainOrBubble`.

### Moteur données : table dense id d'item → nom (gain ×5,65)
- **`minecraft_data/load.rs` + `access.rs`** : `item_name_by_id` faisait un
  hachage `HashMap<u32, String>` à chaque appel (équipement, main, rendu des
  objets, IA d'interaction — plusieurs centaines d'appels par frame). Les noms
  sont désormais internés une fois dans une table dense `Vec<Option<&'static
  str>>` (`ITEM_NAME_DENSE`), le `HashMap` historique restant le repli avant
  chargement des données et pour `item_id_by_name`/`item_count`.
- **Tests** : `item_name_dense_equivalent_au_hashmap` (tous les ids + trous +
  `u32::MAX` : égalité stricte) ; `bench_item_name_dense` (2 000 000 lectures,
  1 255 ids, 5 passes) : hachage 18,766 ms → dense 3,319 ms (**×5,65**).

### Moteur physique joueur : tables denses de pas, grimpe, âme et poudreuse (gain ×8,2)
- **`physics/player.rs`** : les quatre classifications de pas/bruit
  (`step_state_climbable`, `step_state_inside`, `step_state_combination`,
  `step_state_crystal`) et `Entity.onClimbable` refaisaient `block_name` +
  `matches!`/`ends_with` à chaque bloc traversé ou saut. Elles lisent
  maintenant des tables denses construites une fois (`état → drapeaux 4 bits`,
  `bloc → grimpe`), avec repli direct hors registre ; le bloc d'âme
  (`soul_sand`/`soul_soil`) passe par `is_soul_speed_block` (table dense
  existante) et la poudreuse par l'ID `BLOCK_POWDER_SNOW`.
- **Tests** : `tables_denses_pas_et_grimpe_equivalentes` (tous les états ×
  4 familles + tous les blocs, égalité stricte avec le balayage par nom) ;
  `bench_step_dense` (500 000 itérations, 5 passes) : noms 24,538 ms → tables
  2,998 ms (**×8,19**).

### Moteur blocs : cache dense `property()` état × propriété (gain ×1,69)
- **`world/block/registry.rs`** : `property(state, name)` consultait à chaque
  appel le `Vec<(String, String)>` de l'état avec des comparaisons de chaînes
  (redstone, portes, fluides, cultures, physique…). Les 35 noms de propriétés
  les plus fréquents sont désormais servis par un cache dense construit une
  seule fois après installation du registre (`état × nom → index de valeur
  internée`, `u16::MAX` = absente) ; tout autre nom, un registre absent ou un
  état hors bornes retombe sur le balayage historique, au résultat identique.
- **Tests** : `cache_proprietes_dense_equivalent_au_balayage` (tous les états ×
  noms couverts, noms inconnus et états hors bornes : égalité stricte) ;
  `bench_property_dense` (500 000 lectures, 8 045 états, 5 passes) : balayage
  5,150 ms → cache 3,049 ms (**×1,69**).

### Gameplay/IA : lapin — `RaidGardenGoal`, `moreCarrotTicks` et persistance
- **`entity/ai/mod.rs` + `entity/ai/tables.rs`** : nouveau but `Goal::RaidGarden`
  (`Rabbit.RaidGardenGoal`, `MoveToBlockGoal` 0.7 / portée 16 / verticale 1,
  drapeaux MOVE|JUMP, `requiresUpdateEveryTick`), ajouté en priorité 5 aux
  tables `RABBIT` et `RABBIT_KILLER`.
- **`entity/mob.rs`** : port fidèle de `RaidGardenGoal` : recherche d'une
  parcelle `farmland` surmontée de `carrots` `age=7` dans l'ordre exact des
  boucles `MoveToBlockGoal.findNearestBlock` (restriction du mob comprise),
  `mobGriefing` exigé au début de chaque cycle, `nextStartTick =
  reducedTickDelay(200 + rand(200))`, `maxStayTicks = rand(rand(1200) + 1200)
  + 1200`, regard `LookControl.setLookAt(blockPos.above(), 10)`. À portée
  (`closerToCenterThan` 1.0 stricte) : âge −1 + `levelEvent(2001)`
  (`MobParticleKind::BlockBreak` de l'ancien état) ou bloc retiré à l'âge 0,
  `moreCarrotTicks = 40`, `canRaid = false`, `nextStartTick = 10`.
  `Rabbit.customServerAiStep` décrémente `moreCarrotTicks` de `rand(3)` par
  tick (clampé à 0). Écart fidèle au bytecode 1.20.1 documenté :
  `isValidTarget` exige `!canRaid`, donc `canContinueToUse` retourne faux au
  tick suivant si le lapin n'était pas déjà à portée.
- **`entity/mob.rs` (champs)** : `raid_garden`, `raid_garden_can_raid`,
  `raid_garden_wants_to_raid`, `raid_garden_look`, `more_carrot_ticks`.
- **Persistance** : `more_carrot_ticks` dans `SavedMob` (`entities.json`,
  défaut 0) et dans le NBT Java du lapin (`MoreCarrotTicks`, lecture
  `apply_variant_nbt`, écriture `mob_entity_nbt`).
- **Tests** : `lapin_raid_garden_mange_les_carottes` (cible max-age,
  quirk canContinue, consommation âge 7→6 + particule, âge 0 → air, culture
  non mûre, `mobGriefing=false`, décrément), `variantes_numeriques_et_templates`
  (aller-retour `MoreCarrotTicks`), `lapin_more_carrot_ticks_roundtrip_natif`
  (JSON natif + ancien fichier sans champ), et 37 tests `entity::ai::`,
  10 tests `lapin` restent verts.

### Moteur POI : `sectionsToVillage` borné par l'index de chunks (gain ×11,3)
- **`world/poi.rs`** : `PoiManager::min_village_section_distance` porte le
  calcul de `Level.sectionsToVillage` (distance de Manhattan en sections au POI
  de village occupé le plus proche, plafond 7) en ne parcourant que les chunks
  `(x >> 4, z >> 4)` dans ±6 sections : un POI à moins de 7 sections vérifie
  forcément `|Δx| ≤ 6` et `|Δz| ≤ 6`, donc le résultat est strictement
  identique au balayage global (arrêt anticipé à 0 conservé).
  `PoiManager::for_each_in_chunk_range` expose le parcours borné.
- **`world/world.rs`** : `World::sections_to_village` délègue à l'index borné
  (appelé à chaque tick par les mobs via `is_close_to_village`, `Raider`,
  `StrollThroughVillage`, spawners…) et `nearby_village_section_center` limite
  la recherche aux chunks à ±3 sections du centre (bornes exactes du cube ±2
  sections avec le voisinage ±1 de chaque POI).
- **Tests** : `distance_section_village_bornee_equivaut_au_balayage_global`
  (4 000 POI de 5 types, réservations partielles, 5 000 sections tirées :
  égalité stricte avec le balayage global, y compris négatif) et les tests
  `world::poi::` / villages existants restent verts.
- **Mesure reproductible** (`bench_poi_sections_village`, 20 000 POI,
  50 000 requêtes) : balayage global 1 985 ms → index borné 176 ms,
  **gain ×11,3**.

### Moteur worldgen : balayage des PoI de village borné aux sections non vides et table dense de blocs (gain ×3,7)
- **`world/world.rs`** : `village_poi_type_for_block` lit une table dense
  `bloc → Option<PoiType>` (`VILLAGE_POI_TABLE`) au lieu de comparer les noms
  de blocs (`_bed`, correspondances de chaînes) à chaque cellule ; nouveau
  `scan_village_pois_in_chunk` qui restreint le balayage à l'union x/z des
  boîtes des starts visibles et saute les sections d'air, en conservant
  l'ordre exact `ly → lx → lz` du balayage complet. `register_village_chunk`
  l'utilise.
- **`entity/villager.rs`** : `validate_pois` résout le type de PoI uniquement
  par identifiant de bloc (`village_poi_type_for_block`).
- **En-têtes rafraîchis** : `entity/spawn.rs` (`LocalMobCapCalculator` porté et
  intégré à `SpawnState`) et `entity/ai/mod.rs` (transport de blocs enderman
  `TakeBlock`/`LeaveBlock` porté par `entity/mob.rs`).
- **Tests** : `scan_poi_village_equivaut_au_balayage_complet` (égalité exacte,
  ordre compris, sur tous les chunks d'un village) ; les tests de villages
  existants restent verts.
- **Mesure reproductible** : `bench_scan_poi_village` (20 balayages d'un chunk
  de village contenant 4 PoI) 8,50 ms → 2,27 ms (**×3,7**).

### Moteur mesher : offsets de plantes et UV de faces tournées en tables denses (gain ×1,25 à ×9,3)
- **`world/block_model.rs`** : `plant_offset_for_id` lit une table dense
  `bloc → (OffsetType, maxHorizontal, maxVertical)` construite une fois
  (`PLANT_OFFSET_TABLE`) au lieu de refaire `offset_type`/`max_offsets`
  (correspondances de chaînes) à chaque bloc non cubique émis ; repli sur
  `plant_offset(&str)` avant installation des données.
- **`world/mesher/models.rs`** : cache dense `STATE_FACE_UV`
  (`état → 6 faces`, `OnceLock<Vec<[OnceLock<Option<UvRect>>; 6]>>`) pour
  `state_face_uv` : le greedy appelait la résolution de variante (RefCell +
  clone d'`Arc`) puis le hachage de chaîne `texture_uv` à chaque quad des blocs
  à variante tournée (bûches, fourneaux, escaliers). Seuls les résultats `Some`
  sont mémorisés, et seulement une fois l'atlas de textures installé
  (`atlas::texture_atlas_ready`). `emit_model_part` utilise désormais
  `plant_offset_for_id`.
- **`render/atlas_dynamic.rs`** : `UvRect` dérive `PartialEq` (comparaisons de
  cache/tests).
- **Tests** : `offset_dense_egale_le_par_nom` (tous les blocs × 4 coords) et
  `cache_uv_faces_tournees_egal_au_chemin_direct` (tous les états × 6 faces).
- **Mesures reproductibles** : `bench_emission_modeles_non_cubiques`
  (2 048 blocs non cubiques) 1,854 → ~1,48–1,53 ms/section (×1,25) ;
  `bench_uv_faces_tournees` (300 000 appels) 15,15 → 1,62 ms (**×9,3**).

### Gameplay : ruches/nids — butin Silk Touch (`Bees` + `honey_level`), pose restaurée, libération et colère
- **`minecraft_data/item_meta.rs`** : `ItemMeta` porte `beehive_bees_nbt`
  (`BlockEntityTag.Bees`, liste NBT hexadécimale des occupants avec
  `TicksInHive`/`MinOccupationTicks`/`EntityData`) et `beehive_honey_level`
  (`BlockStateTag.honey_level`, 0..=5), lus/écrits en NBT avec préservation des
  autres champs de `BlockEntityTag`/`BlockStateTag` et conservés par la meule
  (`container/grindstone.rs`).
- **`world/block_entity/beehive.rs`** : `bees_list_tag`/`bees_list_hex`/
  `apply_bees_list_tag`/`apply_bees_hex` factorisent la sérialisation
  `BeehiveBlockEntity.writeBees` et la relecture `load` (réutilisées par
  `to_anvil`/`from_anvil`).
- **`app/gameplay.rs`** : `BeehiveBlock.playerDestroy` : hors Silk Touch,
  `release_all` immédiat (abeilles relâchées au côté de la ruche, son
  `block.beehive.exit`) + `angerNearbyBees` (AABB `inflate(8, 6, 8)`, cible
  le joueur local via `Mob::bee_anger_from_hive_break` : colère
  `400 + nextInt(380)`) ; avec Silk Touch, l'item lâché reçoit `Bees` et
  `honey_level` (`copy_nbt`/`copy_state` de `blocks/beehive`). La pose
  applique `BlockStateTag.honey_level` (`BlockItem.updateBlockStateFromTag`)
  puis restaure les occupants et le miel dans le registre de ruches
  (`store_state`). La récolte (`BeehiveBlock.use`) met aussi en colère les
  abeilles proches lorsqu'elle contenait des occupantes.
- **`entity/mob.rs`** : `Mob::bee_anger_from_hive_break` (`Bee.setTarget` →
  colère persistante et cible joueur).
- **Tests** : `ruche_casse_soie_transporte_abeilles_et_miel_a_la_pose` et
  `ruche_casse_et_recolte_sans_soie_liberent_et_mettent_en_colere` (casse
  Silk Touch, aller-retour NBT, pose restaurée, casse/récolte hors soie avec
  libération et colère immédiates).

### Moteur fluides : table dense `état → infos de flux` (gain ×1,55 sur `get_flow`)
- **`world/fluid/flow.rs`** : `get_flow` (poussée des entités par les courants,
  UV animées du mesher, calculs de `FlowingFluid.getFlow`) dérivait pour chaque
  état lu — bloc et jusqu'à 10 voisins — le fluide waterloggé, la hauteur propre,
  les boîtes de collision, `state_is_falling` et `is_ice` (`block_name` +
  comparaisons de chaînes). Une table dense immuable `état → FlowStateInfo`
  (hauteur, boîtes, code fluide, `falling`, glace, `blocks_motion`) est
  construite une fois après chargement du registre ; `get_flow` et
  `is_solid_face_info` lisent cette entrée unique sans verrou ni allocation.
  Repli direct avant installation des données. `fluid_own_height` ne relit plus
  `state_level` deux fois.
- **Tests** : `table_dense_flux_egale_au_calcul_direct` vérifie l'égalité
  stricte (fluide, hauteur, `falling`, glace, collision, boîtes) avec le calcul
  direct sur **tous** les états du registre ; les 33 tests `world::fluid::`
  restent verts.
- **Mesure reproductible** (`bench_get_flow`, 200 000 appels sur un motif
  source/pente/voisin vide/fluide en chute, meilleur de 5 passes) :
  chemin direct 7,75 ms → table dense 5,01 ms, **gain ×1,55**.


### Feuilles : ticks planifiés `LeavesBlock.updateShape`/`tick`, butin de décomposition et pose persistante
- **`world/block/leaves.rs`** : port fidèle du maintien de `distance` par
  ticks planifiés (Vanilla `LeavesBlock.updateShape` → `scheduleTick(1)` →
  `LeavesBlock.tick` → `updateDistance`) au lieu du recalcul BFS au random
  tick : `neighbor_update` planifie le tick de feuille à 1 tick si
  `getDistanceAt(voisin) + 1 != 1` ou diffère de la `distance` courante (et
  replanifie l'eau si `waterlogged`), `scheduled_tick` recalcule
  `min(getDistanceAt(voisin) + 1, 7)` sur les 6 voisins et écrit l'état via
  `edit_world` (notification de voisinage → cascade anneau par anneau) ;
  `random_tick` suit exactement `LeavesBlock.randomTick` : seule une feuille
  `decaying` (`!persistent && distance == 7`) dépose son butin
  (`pending_leaf_drops`) puis est retirée ; `state_for_placement`
  (`getStateForPlacement`) pose `persistent=true`, `waterlogged` selon l'eau
  de la case et la `distance` calculée depuis les voisins ; `distance_from_logs`
  reste comme utilitaire de vérification.
- **`world/block/mod.rs`** : `ScheduledKind::Leaves` (table dense) et
  `NeighborKind::Leaves` câblés dans `scheduled_tick`/`block_neighbor_update`.
- **`world/world.rs` + `app/frame.rs`** : file `pending_leaf_drops` /
  `take_leaf_drops` drainée hors verrou vers `spawn_drops_state` (butin réel
  `blocks/*_leaves` sans outil : pousse, bâton, pomme, etc.).
- **`app/gameplay.rs`** : `resolve_placement` applique
  `LeavesBlock.getStateForPlacement` aux feuilles tenues (les feuilles posées
  par le joueur ne se décomposent plus et transmettent leur distance aux
  feuilles naturelles voisines).
- **Tests** : 10 tests `world::block::leaves` (décomposition + file de butin,
  persistance, distance par ticks planifiés, borne 7, stabilité, retrait de
  bûche qui planifie, pose persistante/waterlogged, dispatch et tick planifié,
  parcours BFS) + `app::gameplay::tests::pose_feuilles_persistantes_et_distance` ;
  les 255 tests `world::block::`, les 24 tests `world::tick::` et les tests de
  placement restent verts.

### Objets au sol : feu, lave, cactus et résistance au feu (`ItemEntity.hurt`)
- **`entity/mod.rs`** : `ItemEntity.remaining_fire_ticks` (`Entity.Fire` NBT,
  défaut -1) et `Entity.baseTick` : `clearFire` dans l'eau, brûlure `1,0`
  `in_fire` toutes les 20 ticks hors lave, `lavaHurt` (`4,0` + 15 s de feu) ;
  `Entity.move` → `checkInsideBlocks` : `BaseFireBlock.entityInside`
  (`+1` tick, 8 s au passage par 0, `1,0` pour `fire` / `2,0` pour
  `soul_fire`) et `CactusBlock.entityInside` (`1,0` `cactus`) appliqués via
  `ItemEntity.hurt` (troncature `(int)(health − damage)`, destruction
  `count = 0` à ≤ 0, pas de fenêtre d'invulnérabilité) ; immunité au feu des
  objets `ancient_debris` / `netherite_*` (`Item.isFireResistant`,
  `ItemEntity.fireImmune`, `Entity.isInvulnerableTo` pour le feu).
- **`world/java_entity.rs` + `app/mobs.rs`** : `Fire` (Short, écrit seulement
  si > 0 comme `Entity.addAdditionalSaveData`) exporté et relu à l'import.
- **`entity/mod.rs`** : en-tête mis à jour (écart « health/hurt/explosions ne
  sont pas portés » retiré ; son `entity.generic.burn` de `lavaHurt` reste
  documenté comme non émis).
- **Tests** : `item_brûle_et_est_détruit_par_fire_lave_et_cactus` (cactus
  5 ticks, feu, lave 2 ticks, eau qui éteint) et
  `item_resistant_au_feu_survit_lave_et_fire` ; les 8 tests
  `item_entity`/`item_entity_nbt` et les 192 tests `item_` restent verts.

### `/particle` : options de type `block`/`dust`/`dust_color_transition`/`item` fidèles
- **`command/types.rs`** : `ArgValue::Particle` porte désormais `ParticleArg`
  (`ParticleArgument` : nom nu ou option du type). Le parseur consomme, dans
  le même argument comme Java, les options :
  `block`/`block_marker`/`falling_dust <état>` (`BlockStateParser` :
  propriétés validées, NBT consommé, `argument.block.id.invalid` sinon),
  `dust <r> <g> <b> <échelle>` et
  `dust_color_transition <r> <g> <b> <échelle> <r2> <g2> <b2>` (couleurs
  `0..1` quantifiées 8 bits, échelle bornée `0,01..4`), `item <pile>`
  (`ItemParser` : id d'item + NBT optionnel consommé).
- **`render/particles.rs`** : `ParticleKind::BlockDust { block_id }` porte le
  bloc (teinte `0,6 × BlockColors` via `block_break_color`, fin de l'écart
  « sans état de bloc ») ; nouveaux bursts fidèles aux constructeurs Java :
  `spawn_block_dust_burst` (`TerrainParticle`), `spawn_falling_dust_burst`
  (`FallingDustParticle` sans vitesse), `spawn_dust_burst` et
  `spawn_dust_color_transition_burst` (`DustParticleBase` : taille `0,15 ×
  scale`, durée `max(i × scale, 1)`, vitesse ×0,1), `spawn_item_burst`
  (`BreakingItemParticle` : vitesse ×0,1, icône aléatoire 4×4).
  `brush_dust_particles` transmet le bloc brossé.
- **`command/commands.rs`** : `exec_particle` route chaque option vers le
  burst correspondant (`falling_dust` → `FallingDust`, `block`/`block_marker`
  → `BlockDust`, `dust`…), message de succès inchangé ; en-tête mis à jour.
- **Tests** : `execute_arguments_swizzle_anchor_particle` (parse des cinq
  familles d'options, bornes d'échelle, erreurs), `particle_parse_et_registre`
  (commandes complètes acceptées, option manquante/invalide rejetée) et
  `options_de_commande_block_dust_et_item` (tailles, vitesses, durées,
  couleurs, gravités) ; les 81 tests `render::particles` restent verts.

### Slime / magma cube : animation de rebond `squish`, sons et particules d'atterrissage
- **`entity/mob.rs`** : `Slime.tick` porté (`SlimeAnimState` : `squish`,
  `oSquish`, `targetSquish`, `wasOnGround`) — lissage `squish += (target −
  squish) × 0,5` avant le tick, puis après la physique : atterrissage
  (`onGround && !wasOnGround`) → `targetSquish = -0,5`, son
  `entity.slime.squish` / `entity.magma_cube.squish` (petits : `_small`),
  volume `0,4 × taille`, pitch `((rand − rand) × 0,2 + 1) / 0,8`, et
  `taille × 8` particules (`ITEM_SLIME` = item `slime_ball` pour le slime,
  `FLAME` pour le magma cube, distribution `sin/cos(f) × taille × 0,5 × f1`) ;
  décollage → `targetSquish = 1,0` ; `decreaseSquish` ×0,6 (slime) / ×0,9
  (magma cube). `wasOnGround` est persisté dans le NBT Java
  (`mob_entity_nbt` / import `app/mobs.rs`).
- **`entity/mob.rs`** : son de saut `SlimeMoveControl.tick`
  (`entity.slime.jump` / `_small`, `entity.magma_cube.jump`, pitch
  `(rand − rand) × 0,2 + 1` × `1,4` petit / `0,8` adulte, volume `0,4 ×
  taille`).
- **`entity/mob.rs` + `app/mobs.rs`** : `MobParticleKind::Flame` ajouté ;
  `Mob::renderer_scale` applique désormais `SlimeRenderer.scale` anisotrope
  `[0,999·f3, 0,999/f3, 0,999·f3]` où `f3 = 1 / (squish / (taille × 0,5 + 1)
  + 1)` ; `render_visuals`/`render_visuals_at` publient `animation.squish`
  (modèle du magma cube et `lava_slime::part_pose_ext`).
- **Tests** : `slime_squish_atterrissage_son_particules_et_echelle` (chute,
  32 particules `ITEM_SLIME`, son/volume, `targetSquish = -0,3`, échelle
  anisotrope, magma cube `FLAME`/`-0,45`) ; les 22 tests `slime` restent
  verts.

### Moteur worldgen : dispatch dense de `can_survive` (gain ×1,3)
- **`world/gen/block_predicate.rs`** : `can_survive` (appelé pour chaque
  position candidate des features via `would_survive`, arbres, bambou, vigne,
  champignons…) refaisait `block_name` puis une longue chaîne de comparaisons
  de noms à chaque appel. La classification par nom est résolue une seule fois
  par bloc dans une table dense `bloc → SurviveKind` (`SURVIVE_KIND_TABLE`,
  repli par nom hors registre) ; le chemin chaud n'a plus qu'un match
  d'énumération, la logique de chaque règle restant inchangée (tags de sols,
  cactus, canne, bambou, racines du Nether, feux).
- **Tests** : `table_survie_egale_calcul_par_nom` vérifie l'égalité stricte de
  la table avec la classification par nom sur **tous** les blocs du registre ;
  les tests `world::gen::block_predicate` et les 29 tests
  `world::gen::tests_features` restent verts.
- **Mesure reproductible** (`bench_can_survive_dense`, 2 000 000 appels sur
  douze plantes sol/Nether, meilleur de 5 passes) : dispatch par nom
  58,515 ms → table dense 46,245 ms, **gain ×1,3**.

### Moteur worldgen : tags de blocs sans verrou ni allocation, table dense `remplaçable`
- **`world/gen/tags.rs`** : `is_in_tag` (appelé par les prédicats de placement,
  la survie des blocs, les arbres, les carvers, les features et les structures)
  verrouillait un `Mutex<HashMap>`, clonait le `Vec<u16>` du tag puis le
  parcourait linéairement à **chaque** appel. Les 41 tags connus sont désormais
  résolus une seule fois après chargement du registre dans une table immuable
  `(nom court → index)` + **bitset par bloc** (`TagTables`), lus sans verrou,
  sans allocation et testés en O(1). `tag_blocks` garde son ordre et sa
  sémantique (copie de la liste mémoïsée). Un échec de construction avant
  installation complète des données n'est pas mémoïsé (même garde que l'ancien
  cache).
- **`world/gen/tags.rs`** : `is_replaceable` refaisait `block_name` + une
  longue chaîne de comparaisons par position candidate ; une table dense
  `bloc → bool` (construction unique, repli par nom hors registre) remplace ce
  calcul.
- **Tests** : `tous_les_tags_connus_sont_listes`,
  `table_tags_egale_resolution_directe` (égalité stricte avec la résolution
  directe par noms sur **tous** les blocs et les 41 tags, formes `minecraft:` et
  `#minecraft:` comprises) et `table_remplacable_egale_calcul_par_nom` (tous les
  blocs) ; 7 tests `world::gen::tags`, 29 tests `world::gen::tests_features` et
  les tests `block_predicate` restent verts.
- **Mesure reproductible** (`bench_is_in_tag_et_remplacable`, 2 000 000 appels,
  meilleur de 5 passes) : `is_in_tag` 59,654 ms → 48,184 ms (**gain ×1,2**
  mono-thread, sans verrou global ni allocation) ; `is_replaceable`
  8,157 ms → 3,293 ms (**gain ×2,5**).

### Moteur fluides : table dense `état → level` (gain ×2,61)
- **`world/fluid/mod.rs`** : `state_level` (appelé pour chaque voxel fluide par
  la simulation d'écoulement, le mesher, la physique et les entités) relisait
  `property(state, "level")` puis analysait la chaîne (`parse::<u8>`) à chaque
  appel ; une table dense d'un octet par état (`STATE_LEVEL_TABLE`, construite
  une fois après chargement du registre, repli direct avant installation)
  remplace cette lecture + analyse. Les helpers `state_amount`,
  `state_is_source`, `state_is_falling` et `fluid_own_height` en bénéficient.
- **Tests** : `table_dense_level_egale_au_calcul_direct` vérifie l'égalité
  stricte avec le calcul direct sur **tous** les états du registre ; les 32
  tests `world::fluid::`, 22 tests `world::mesher::fluid` et 101 tests
  `physics::` restent verts.
- **Mesure reproductible** (`bench_state_level_dense`, 1 000 000 lectures sur
  eau/lave niveaux 0..15 et blocs ordinaires, meilleur de 5 passes) :
  5,141 ms → 1,972 ms, **gain ×2,61**.

### Moteur blocs : tables denses `état → air` et `bloc → porte` (gain ×1,71)
- **`world/block/registry.rs`** : `is_air_state` (appelé par le mesher, le
  pathfinding, les ticks d'entités, la physique et les projectiles) refaisait
  à chaque appel `block_of_state` + `block_name` + `matches!("air" |
  "cave_air" | "void_air")` ; une table dense d'un octet par état
  (`STATE_FLAGS`, construite une fois après chargement du registre, repli
  direct avant installation) distingue l'air par une lecture indexée.
- **`world/block/registry.rs`** : `is_door` et `is_wooden_door` (pathfinding,
  IA, redstone) lisaient `block_name` + `ends_with("_door")` et une
  comparaison de chaîne à chaque appel ; une table dense par bloc
  (`BLOCK_FLAGS`, drapeaux porte / porte en bois) remplace ces comparaisons,
  avec repli direct hors registre.
- **Tests** : `tables_denses_air_et_portes_egales_au_calcul_direct` compare
  `is_air_state`, `is_door` et `is_wooden_door` au calcul direct sur **tous**
  les états et **tous** les blocs du registre Prismarine ; les 253 tests
  `world::block::` et 28 tests `entity::pathfinding` restent verts.
- **Mesure reproductible** (`bench_is_air_dense`, 1 000 000 classements sur
  24 états courants, meilleur de 5 passes) : 3,381 ms → 1,980 ms, **gain
  ×1,71**.

### Moteur environnement : table dense d'entrave par état et solidité legacy sans allocation
- **`world/block/environment.rs`** : `stuck_multiplier_for_state` (appelé par
  `Entity.checkInsideBlocks` pour chaque cellule de l'AABB du joueur et des
  mobs à chaque tick) lisait jusqu'ici `block_of_state` + `block_name` +
  comparaisons de chaînes ; une table dense `état → StuckKind`
  (`STUCK_KIND_TABLE`, construite après chargement du registre, repli direct
  avant installation) distingue buisson à baies sucrées, poudreuse et toile
  d'araignée par un octet. `stuck_multiplier_in_aabb` résout aussi le bloc aux
  pieds via cette table au lieu d'un `block_name`.
- **`world/block/environment.rs`** : `is_legacy_solid_state` lit directement la
  tranche `'static` de `BlockInfo::state_boxes` (aucune `Vec` par appel) au
  lieu d'allouer la copie de `collision_boxes_for_state` ; seuil `35/48` et
  hauteur `≥ 1` inchangés.
- **Tests** : `table_dense_entrave_egale_le_calcul_direct` vérifie l'égalité
  stricte de la table et des quatre branches de `stuck_multiplier_for_state`
  avec le calcul par nom sur **tous** les états du registre ;
  `legacy_solid_sans_allocation_egale_reference` compare le calcul sans
  allocation à la référence allouée sur tous les états ; les 19 tests
  `world::block::environment` et 22 tests `physics::collision` restent verts.
- **Mesure reproductible** (`bench_entrave_dense`, 1 000 000 cellules, meilleur
  de 5 passes) : 2,538 ms → 1,977 ms, **gain ×1,3**.

### Moteur mesher/collisions : table dense des tags de connexion des blocs (gain ×4,9)
- **`world/block_model.rs`** : `is_exception_for_connection`, `is_fence`,
  `is_wooden_fence`, `is_wall`, `is_iron_bars_like`, `is_fence_gate`,
  `is_wall_post_override` et `connect_family` refaisaient chacun
  `block_name` + test de suffixes (`_fence`, `_wall`, `_pane`,
  `_fence_gate`…) pour chaque voisin de chaque barrière, muret ou vitre dans
  `connected_state` (mesher et collisions). Une table dense
  `id de bloc → ConnectInfo` (`CONNECT_INFO_TABLE`, construite une fois après
  chargement des données, repli direct avant installation) porte tous ces
  drapeaux et la famille en une seule lecture.
- **Tests** : `table_dense_connexions_egale_le_calcul_direct` compare les huit
  classificateurs et la famille au calcul direct par nom sur **tous** les blocs
  du registre Prismarine ; 17 tests `world::block_model` et 87 tests
  `world::mesher` restent verts.
- **Mesure reproductible** (`bench_connexions_blocs_dense`, 400 000
  classifications de 26 blocs, meilleur de 5 passes) : 8,952 ms → 1,832 ms,
  **gain ×4,9**.

### Moteur cartes : tables denses état → couleur/fluide et boîte unique sans allocation (gain ×3,1)
- **`world/map.rs`** : `map_color_of_state` et `fluid_kind_at` lisent désormais
  des tables denses par **état** (`STATE_MAP_COLOR_TABLE`,
  `STATE_MAP_FLUID_TABLE`), construites une fois après chargement du registre
  (repli sur le calcul direct avant chargement ou hors registre) :
  `MapItem.update` échantillonne des milliers de voxels par mise à jour
  (`block_of_state` + `property "axis"/"part"` + `fluid_of_state_or_waterlogged`
  + `block_name` par voxel supprimés du chemin chaud).
- **`world/map.rs`** : l'état par défaut de `bedrock` est résolu une seule fois
  (`OnceLock`) au lieu de refaire `id_by_name` + `default_state` par cellule
  échantillonnée (256 recherches de chaîne par cellule à l'échelle 4) ;
  `is_face_sturdy_up` traite le cas d'une seule boîte sans allouer ni trier.
- **Tests** : `tables_denses_carte_egales_au_calcul_direct` vérifie l'égalité
  stricte des deux tables avec le calcul direct sur **tous** les états du
  registre ; les 27 tests `world::map::` restent verts.
- **Mesure reproductible** (`bench_carte_tables_etat`, 400 000 états,
  meilleur de 5 passes) : 2,434 ms → 0,774 ms, **gain ×3,1**.

### Moteur redstone : cache direct-mappé des classifications de blocs (gain ×3,1)
- **`redstone/registry.rs`** : `kind`, `is_air`, `default_is_solid` et
  `default_is_pushable` refaisaient à chaque appel la chaîne de comparaisons
  de familles et/ou `name_of` + recherche de suffixes (`_stairs`, `glass`,
  `_shulker_box`…) et listes `Vec::contains` ; un cache direct-mappé
  thread-local (512 entrées) mémorise par `(adresse du registre, id de bloc)`
  la famille redstone et les heuristiques de nom. La clé porte l'adresse du
  registre : en production le `OnceLock` est unique, en test chaque
  réinstallation thread-local invalide immédiatement le cache (vérifié par un
  test dédié).
- **Tests** : `cache_block_info_egal_le_calcul_direct_et_sinvalide` compare
  `kind`, `is_air`, `default_is_solid` et `default_is_pushable` au calcul
  direct sur **tous** les blocs du registre Prismarine, puis vérifie
  l'invalidation après réinstallation d'un registre différent ; les 109 tests
  `redstone::` restent verts.
- **Mesure reproductible** (`bench_kind_solid_pushable`, 300 000 triplets
  `kind`/`default_is_solid`/`default_is_pushable` sur 24 blocs, meilleur de
  5 passes) : 27,335 ms → 8,718 ms, **gain ×3,1**.

### Moteur worldgen : dispatch dense de `update_shape` et des supports (gain ×18,3)
- **`world/gen/shape_update.rs`** : `update_shape` classait jusqu'ici chaque
  bloc par `block_name` + chaîne de suffixes/égaliés à chaque appel (six
  voisins par édition de bloc, mises à jour de forme des structures et des
  arbres) ; une table dense `id de bloc → ShapeKind` (construite une fois après
  chargement des données Prismarine, repli sur la classification par nom avant
  chargement ou hors registre) remplace cette chaîne par un `match` direct.
- **`world/gen/shape_update.rs`** : nouvelle table dense `id de bloc →
  SupportClass` (feuilles → support vide, `soul_sand`/`mud` → plein, `snow`
  par couches, `fence_gate` pour `UNSTABLE_BOTTOM_CENTER`) lue par
  `support_face_full`, `support_center_face`, `support_rigid_face` et
  `can_support_center_state` (redstone : torches, rails, boutons, plaques,
  poudre) sans `block_name` par appel.
- **Tests** : `table_dense_shape_kind_et_support_egales_au_calcul_direct`
  vérifie l'égalité stricte avec la classification par nom sur **tous** les
  blocs du registre (et le repli hors registre) ; les 9 tests `shape_update`
  restent verts.
- **Mesure reproductible** (`bench_dispatch_shape_kind`, 500 000
  classifications de 31 blocs, meilleur de 5 passes) : 15,754 ms → 0,863 ms,
  **gain ×18,3**.

### Moteur physique : table dense des propriétés physiques par bloc (gain ×1,42)
- **`world/block/mod.rs`** : `block_friction`, `block_speed_factor` et
  `block_jump_factor` lisent désormais `BLOCK_PHYSICS_PROPS`
  (`OnceLock<Vec<BlockPhysicsProps>>` indexée par id de bloc, construite une
  fois après chargement des données Prismarine) au lieu de refaire `block_name`
  + correspondance de chaînes à chaque appel (ticks de physique du joueur, des
  mobs, des particules et des véhicules) ; repli direct hors registre.
- **`world/block/mod.rs`** : la table porte aussi les drapeaux `waterlike`
  (`water`/`bubble_column`) et `soul_speed_block` (`soul_sand`/`soul_soil`) ;
  `speed_factor_at` évite son `block_name` supplémentaire et
  `block::is_soul_speed_block` sert au chemin Soul Speed des mobs
  (`entity/mob.rs`).
- **Tests** : `world::block::tests::props_physiques_denses_conformes` vérifie
  les 16 blocs à surcharge, les drapeaux et la cohérence sur tout le registre.
- **Mesure reproductible** (`bench_props_physiques_blocs`, 200 000 lectures ×
  3 propriétés sur 16 blocs, meilleur de 5 passes) : 0,795 ms → 0,560 ms,
  **gain ×1,42**.

### Gameplay/entités : Frost Walker et Soul Speed des bottes des mobs (`LivingEntity.onChangedBlock`)
- **`entity/mob.rs`** : nouveau suivi transitoire `last_block_pos` (équivalent
  non sauvegardé d'`Entity.lastPos`) et `soul_speed_boost`, avec
  `Mob::on_changed_block` appelé depuis `tick_ctx_with_view` quand la position
  de bloc des pieds change (même emplacement que `LivingEntity.baseTick`) :
  - **Frost Walker** : lit `frost_walker` sur la meta des bottes équipées et
    appelle la même `world::block::frosted_ice::apply_frost_walker` que le
    joueur (`on_ground` requis, rayon `min(16, 2 + niveau)`, tick de fonte
    planifié) ; les sections salies sont remaillées par le flux normal du
    monde.
  - **Soul Speed** : `removeSoulSpeed`/`tryAddSoulSpeed` fidèles
    (`getBlockStateOnLegacy` y − 0,2 non aérien, bloc sous les pieds
    `getBlockPosBelowThatAffectsMyMovement` y − 0,500001 en
    `soul_sand`/`soul_soil`) ajoutent `0,03 × (1 + 0,35 × niveau)` en
    `ADDITION` à `MOVEMENT_SPEED` (`Mob::movement_speed`) et
    `Mob::move_and_collide` force `getBlockSpeedFactor` à 1,0 sur ces blocs,
    comme `LivingEntity.getBlockSpeedFactor`.
- **`world/block/frosted_ice.rs`** : en-tête actualisé (les mobs créent
  désormais de la glace givrée comme le joueur).
- **Écarts documentés** : Depth Strider et Respiration ne s'appliquent pas aux
  mobs (déplacement aquatique sans `getWaterSlowDown`, pas de réserve d'air
  générique hors Axolotl/Dauphin) ; `lastPos` et le modificateur Soul Speed ne
  sont pas sauvegardés (transitoires comme en Vanilla).
- **Tests** : `entity::mob::tests::frost_walker_des_mobs_gele_l_eau_source`
  (bottes enchantées, sans enchantement, hors sol) et
  `entity::mob::tests::soul_speed_des_mobs_accelere_puis_se_retire` (bonus
  exact, facteur de bloc, retrait en quittant le bloc) ; 9 tests
  `world::block::frosted_ice` verts.

### Moteur mesher : occlusion des fluides sans allocation par face (gain ×3,9)
- **`world/mesher/fluid.rs`** : les quatre prédicats d'occlusion des fluides
  (`state_can_occlude`, `state_shape_is_full_block`,
  `neighbor_uses_water_overlay`, `is_legacy_solid`) lisent désormais une table
  dense d'octets par **état** (`FLUID_STATE_FLAGS`, paresseuse après
  installation du registre et chargement des données Prismarine, repli sur le
  calcul direct avant) au lieu de rejouer `block_name` + `matches!` + les
  boîtes à chaque face ; `neighbor_uses_water_overlay_raw` n'appelle plus
  `block_name` que dans le calcul initial.
- **`world/mesher/fluid.rs`** (`block_occudes`, `rects_cover_rect`) : plus
  aucune `Vec` par face de fluide dans le cas courant — boîtes écrêtées sans
  stockage intermédiaire, rectangles projetés sur pile `[ShapeRect; 16]` (max
  Vanilla pc 1.20 = 15 boîtes), découpes `[f32; 34]`, intervalles
  `[(f32, f32); 16]` réutilisés par intervalle ; repli tas conservé au-delà de
  16 rectangles.
- **Tests** : `table_dense_fluide_egale_le_calcul_direct` vérifie les 4
  prédicats de la table contre le calcul direct sur **tous** les états du
  registre ; les 22 tests `world::mesher::fluid` restent verts (mêmes résultats
  d'occlusion).
- **Mesure reproductible** (`bench_occlusion_fluide`, 80 000 blocs × 5
  directions + 4 prédicats d'état, meilleur de 5 passes) : 26,949 ms →
  6,928 ms, **gain ×3,89**.

### Moteur audio : table dense `id de bloc → SoundType` (gain ×45)
- **`audio/sound_type.rs`** : `for_block` mémoïse le résultat du matching de
  motifs de chaînes dans `SOUND_TYPE_TABLE` (`OnceLock<Box<[SoundType]>>`
  indexée par id de bloc, construite une seule fois après chargement des
  données Prismarine, avec repli sur `for_name(block_name(id))` avant
  chargement ou hors registre). Même résultat pour tous les blocs (vérifié sur
  les 16 blocs du banc et les tests existants du registre complet).
- **Mesure reproductible** (`bench_sound_type_for_block`, 200 000 lookups
  cyclés sur 16 blocs, meilleur de 5 passes) : 48,733 ms (243,7 ns/appel) →
  1,077 ms (5,4 ns/appel), **gain ×45,2**.

### Gameplay/redstone : sortie analogique des cadres d'objet lue par les comparateurs
- **`redstone/mod.rs`** : nouveau `RedstoneWorld::item_frame_analog_output(pos,
  facing)` (défaut `None`) et `redstone::neighbor_changed(world, ticks, pos,
  source)` pour notifier un bloc précis comme `Level.neighborChanged`.
- **`redstone/gate.rs`** : `comparator_input` reproduit `ComparatorBlock.
  getItemFrame` derrière un bloc plein : maximum de la sortie du cadre de même
  direction (`ItemFrame.getAnalogOutput` = 0 si vide, sinon
  `rotation % 8 + 1`) et de la sortie analogique du bloc au-delà, en ignorant
  les absents ; un cadre vide écrase donc bien le signal direct.
- **`redstone/integration.rs`** : sondes thread-local `ItemFrameProbe`
  (`set_item_frame_probes`/`clear_item_frame_probes`) ; l'adaptateur ne
  renvoie la sortie que s'il existe **exactement un** cadre de la direction
  demandée dans la cellule (`list.size() == 1`) ; nouveau
  `World::redstone_output_signal_changed(pos)` reproduisant
  `Level.updateNeighbourForOutputSignal` (comparateur voisin direct ou derrière
  un bloc conducteur, directions horizontales).
- **`app/mobs.rs`** : `publish_redstone_entity_snapshots` publie les cadres des
  décorations (position, direction, sortie).
- **`app/gameplay.rs`** : insertion, rotation, retrait d'item, casse et
  disparition du support d'un cadre notifient immédiatement les comparateurs
  concernés et re-maillent les chunks touchés.
- **Tests** : `redstone::tests::comparateur_lit_cadre_objet_derriere_un_bloc`
  (cadre absent, rotation 3 puis 7, mauvaise direction, cadre vide) et
  `redstone::integration::tests::cadres_objet_exposes_au_comparateur` (sonde,
  cadre unique, notification du comparateur derrière un bloc) ; 108 tests
  `redstone::` verts.

### Gameplay : messages de mort fidèles par source de dégâts et cause sur l'écran de mort
- **`entity/damage_source.rs`** (nouveau) : portage pur de
  `DamageTypes` (`msgId` Vanilla), `DamageSource.getLocalizedDeathMessage` et
  `CombatTracker.getDeathMessage` : `DamageCause` (40 types, correspondance
  `from_vanilla_id` pour `/damage`), `DamageSource` (`Copy`, noms inline
  `FixedName` 64 octets pour rester un champ de `PlayerHealth` `Copy`),
  formatage des gabarits `%1$s`/`%2$s`/`%3$s`/`%s`/`%%`, variantes `.player`
  (crédit de mise à mort), `.item` **uniquement pour une arme renommée**
  (`ItemStack.hasCustomHoverName()`), chutes > 5 blocs
  (`death.fell.accident.*`) et `bad_respawn_point`.
- **`entity/health.rs`** : `PlayerHealth::last_damage_source` (transitoire) +
  `record_damage_source`/`apply_damage_sourced` ; famine (`starve`), Poison
  (`magic`) et Wither (`wither`) enregistrent leur cause lorsqu'ils blessent.
- **`app/gameplay.rs`** : `apply_environment_damage_with_helmet_cause` transmet
  la cause Vanilla exacte de chaque dégât d'environnement (feu, lave, lave au
  chaudron, vide, mur, bordure du monde, cactus, magma, baies sucrées, feu de
  camp, noyade, gel, cramming, chute avec distance, chute sur stalagmite,
  stalactite, énergie cinétique, magie des potions) ; `announce_player_death`
  construit le message depuis la dernière source, l'affiche comme
  `causeOfDeath` de l'écran de mort (`App::death_cause`) et conserve le
  filtrage `Team.deathMessageVisibility`.
- **`app/mobs.rs`** : dégâts de mêlée (nom personnalisé ou nom d'espèce du mob,
  arme renommée), éclairs (`lightningBolt`), projectiles (flèche/trident,
  fireball/onFire non attribué, crâne du Wither, shulker/llama/evoker, fusée,
  lancés), explosions de boss, nuages instantanés et boules de feu enregistrent
  leur source ; `App::pending_mob_damage_source` transporte l'attaquant agrégé
  par `update_mobs` jusqu'à `app/frame.rs`.
- **`app/frame.rs`** : application des dégâts de mobs avec leur source et des
  explosions (`TntOwner::Player`/mob → `explosion.player`, sans propriétaire →
  `explosion`).
- **`command/commands.rs`** : `/kill` (`generic_kill`), `/damage` (type
  Vanilla, `by <entity>`, arme renommée) et `/effect instant_damage` (magie)
  enregistrent la source.
- **Écarts documentés** : le `CombatTracker` complet (liste d'entrées et
  messages `death.fell.assist`/`finish`) n'est pas porté (dernière source
  seulement) ; la localisation de chute reste `generic` ; l'entité directe
  d'une explosion non attribuée (`TNT`) n'est pas nommée ; les composants
  stylés/hover de `death.attack.message_too_long` ne sont pas modélisés ; noms
  tronqués au-delà de 64 octets.
- **Tests** : 5 tests `entity::damage_source` + nouveau test d'intégration
  `app::gameplay::tests::message_de_mort_suit_la_source_de_degats_et_alimente_la_cause`
  (mob, chute, environnement, `/kill`) ; tests existants de visibilité,
  d'environnement, de combat, de commandes et `entity::health` verts.

### Moteur rendu : tri back-to-front des quads translucides sans recalcul par comparaison
- **`render/draw.rs`** (`sort_quad_order_into`, `resort_nearby_translucent`) : les
  distances² des centroïdes sont désormais calculées **une seule fois** dans un
  tampon de clés `(distance², index)` trié, au lieu d'être recalculées à chaque
  comparaison (`O(n log n)` appels à `powi(2)` dans le comparateur historique).
  Nouvelle fonction `sort_quad_order_into` avec ordre/indices réutilisés ;
  `sort_quad_order` reste un wrapper allouant pour les tests. Même ordre exact
  (distance décroissante, tie-break index croissant), vérifié par le nouveau test
  `tri_quads_precalcule_egale_reference` sur 500 quads et 3 caméras.
- **`render/mod.rs`** : trois tampons scratch sur `Renderer`
  (`translucent_sort_keys`, `translucent_sort_order`, `translucent_sort_indices`)
  pour `resort_nearby_translucent` : plus aucune allocation de `Vec` par section
  re-triée lors d'un déplacement de section caméra.
- **Mesure reproductible** (`bench_tri_quads_translucides`, 15 sections ×
  512 quads, meilleur de 5 passes sur 200 tours) : 0,3453 ms → 0,1370 ms,
  **gain ×2,52** sur le tri back-to-front proche.

### Moteur worldgen : remplissage de chunk sans mises à jour inutiles du contexte et heightmaps réutilisées
- **`world/gen/noise_chunk.rs`** : les interpolateurs du chunk sont mis à jour en
  une seule passe (`InterpolatorState::update_xyz`) au lieu de la chaîne
  `update_for_y` + `update_for_x` + `update_for_z`, sans écrire les cellules
  intermédiaires ; le résultat flottant est bit à bit identique (nouveau test
  `update_xyz_egale_la_chaine_des_trois_mises_a_jour`). Nouveau
  `NoiseChunk::set_cell_offset_and_refresh` (décalages dans la cellule connus
  de la boucle de remplissage) évitant de relire `cell_start_*`.
- **`world/gen/chunk_gen.rs`** : `fill_from_noise` n'écrit le contexte par voxel
  (`set_cell_offset`) que lorsqu'un consommateur peut le lire : `density <= 0`
  (aquifère, `cache_once` de profondeur/érosion) ou `vein_y` (filon de minerai) ;
  les voxels pleins hors filons n'y touchent plus. Les heightmaps de la passe
  SURFACE sont transmises telles quelles aux carvers
  (`apply_carvers_with_heightmaps`) : `apply_carvers` refaisait un
  `Heightmaps::prime` complet des 256 colonnes alors que `heightmaps.update`
  les a déjà maintenues à chaque écriture (le wrapper `apply_carvers` reste
  disponible et prime comme avant). Digest du banc inchangé (`165`), 18 tests
  `world::gen::tests_chunk` et 274 tests `world::gen::` verts.
- **Mesure reproductible** (`bench_generation_chunk`, 8 chunks, graine 42,
  meilleur des passes avant : 11,35 ms/chunk) : **11,35 ms/chunk → médiane
  10,89 ms/chunk** sur 7 passes (10,83–11,21 ms/chunk), **gain ≈ 4 %**.


### Gameplay/IA : les phantoms fuient les chats proches (`PhantomSweepAttackGoal`)
- **`entity/mob.rs`** : `Mob::tick_phantom` exécute désormais le balayage
  `PhantomSweepAttackGoal.canContinueToUse` (Phantom.java:446-469) toutes les
  `PHANTOM_CAT_SEARCH_TICKS` (20 ticks) en phase `Swoop` : tout chat vivant
  dont l'AABB intersecte celle du phantom gonflée de 16 blocs déclenche
  `scared_of_cat` (`Cat.hiss` demandé via `PhantomState::cat_hiss_requested`),
  la cible est oubliée et la phase revient à `Circle`
  (`PhantomSweepAttackGoal.stop`) ; un chat mort ou hors de 16 blocs n'a
  aucun effet. `tick_phantom` reçoit la vue d'entités (`EntityView`) depuis
  `tick_ctx`. Écart documenté restant : le tri par Y de
  `PhantomAttackPlayerTargetGoal` est sans objet avec un seul joueur local
  non spectateur, et le filtre créatif/spectateur n'est pas porté ici.
- **`app/mobs.rs`** : les phantoms demandant un sifflement jouent
  `entity.cat.hiss` (volume 1.0, pitch 1.0) à la position de chaque chat
  vivant dans la zone gonflée de 16 blocs (`Cat.hiss()`), via la file
  `mob_sounds` existante.
- **Tests** : nouveau
  `entity::mob::tests::phantom_fuit_les_chats_proches_et_demande_le_sifflement`
  (chat proche, balayage suivant sans nouvelle peur, chat lointain, chat
  mort) ; 9 tests `phantom` et 125 tests `app::mobs::tests` verts.

### Moteur lumière : file BFS du recalcul de chunk empaquetée dans des u32 contigus
- **`world/light.rs`** (`FocusGrid::increase`) : la file de diffusion du recalcul
  complet de chunk stocke désormais chaque cellule dans un `u32` (niveau 4 bits,
  `lx+1`/`lz+1` 5 bits chacun, `y` 9 bits) dans un `Vec` contigu parcouru par
  tête, au lieu d'un `VecDeque<(i32, i32, i32, u8)>` de tuples de 16 octets.
  Les voisins intérieurs se déduisent par décalages et masques sans
  multiplications de coordonnées ; le comportement et le point fixe du BFS
  sont inchangés (aucun changement de file pour l'édition incrémentale, dont
  la file locale en tuples reste plus rapide : mesure ci-dessous).
- **Mesure reproductible** (`bench_light_flush_chunks`, 64 chunks, meilleur de
  5 passes) : 87,63 ms (1,369 ms/chunk) avant → 83,71–84,62 ms
  (1,308–1,322 ms/chunk) après, **gain ≈ 4 %**. Les bancs incrémentaux
  (`bench_incremental_sky_edit` 0,040–0,041 ms/aller-retour,
  `bench_incremental_torch_toggle` 0,141–0,142 ms/aller-retour) sont
  inchangés.
- **Tests** : 19 tests `world::chunk::light::tests` verts (3 benchmarks
  ignorés).

### Moteur pathfinding : table dense état → type de chemin et malus précompensés
- **`entity/pathfinding.rs`** : `FlyAccess` lit désormais le type brut
  (`getBlockPathTypeRaw`) et le danger de voisinage (`checkNeighbourBlocks`)
  dans une table dense par état (`PATH_STATE_TABLE`, construite une fois pour
  tous les états du registre), au lieu de relire `block_name`, les propriétés
  (`open`, `lit`) et les boîtes de collision à chaque cellule. La table porte
  les mêmes règles et le même ordre de priorité que le calcul historique
  (`table_etats_pathfinding_egale_le_calcul_direct` le vérifie pour tous les
  états). Les surcharges de malus par mob sont appliquées une fois dans un
  tableau de 25 entrées (`malus_table`) et `boxed_type` n'itère plus que les
  bits réellement présents (ordre `BlockPathType::ALL` conservé), au lieu de
  parcourir les 25 variantes à chaque cellule. Les collisions du pathfinding
  terrestre comparent directement les bornes de l'AABB sans construire d'AABB
  par boîte.
- **Mesure reproductible** (`fly_pathfinding_bench`, 120 recherches 3D,
  meilleur de 3 exécutions) : 0,887 ms/recherche avant → 0,675–0,696
  ms/recherche après, **gain ≈ 23 %**. `pathfinding_bench` (0,110 ms) et
  `swim_pathfinding_bench` (~0,56 ms) inchangés.
- **Tests** : 28 tests `entity::pathfinding::` verts (3 benchmarks ignorés),
  dont `table_etats_pathfinding_egale_le_calcul_direct` et les tests de
  classification/vol/nage existants.

### Moteur worldgen : `PreliminarySurface` partagé et IDs d'air résolus une fois par chunk
- **`world/gen/noise_chunk.rs`** : `NoiseChunk` expose désormais son instance
  `PreliminarySurface` (`preliminary: Rc<PreliminarySurface>`), la même que
  celle de l'aquifère (`NoiseChunk.preliminarySurfaceLevel` unique et mémoïsé
  par chunk côté Vanilla). Elle est transmise à l'aquifère par clone `Rc`.
- **`world/gen/surface.rs`** : `build_surface` et `top_material` réutilisent
  ce cache au lieu de reconstruire un `PreliminarySurface` (et son `HashMap`
  RefCell) à chaque chunk et à chaque appel de carver ; les IDs d'air
  (`air`/`cave_air`/`void_air`) sont résolus une fois par chunk dans
  `build_surface` au lieu d'un `OnceLock::get_or_init` par voxel. Digest du
  banc inchangé (`165`), tests `world::gen::` inchangés.
### Moteur worldgen : aquifère sans dispatch ni `RefCell` par voxel, plan des gradients et boucle de remplissage contiguë
- **`world/gen/aquifer.rs`** : `NoiseChunk.aquifer` devient l'enum concret
  `ChunkAquifer` (`Disabled`/`Noise`) au lieu de `Rc<dyn Aquifer>` : plus de
  dispatch dynamique ni d'appel indirect par voxel. Le cache d'aquifères
  utilise `Vec<Cell<Option<FluidStatus>>>` (plus de drapeau d'emprunt
  `RefCell`), chaque nœud précalcule l'index de grille de ses 12 centres
  (`candidate_indices`), et `select_three_nearest_slots` renvoie les slots
  choisis avec les mêmes comparaisons `>=` (égalités Vanilla inchangées). Le
  calcul froid `compute_fluid` est sorti dans `compute_status_slot`
  (`#[cold] #[inline(never)]`) pour garder le chemin « cache touché »
  inlinable.
- **`world/gen/chunk_gen.rs`** (`fill_from_noise`) : plan des règles
  `vertical_gradient` par étage `ly` (`gradient_rows` : bloc constant hors
  bande de transition, tirage positionnel par voxel conservé dans les bandes) ;
  boucle interne z→x pour des écritures contiguës du tampon `states` ; mémo
  `last_block`/`last_state` pour éviter `default_state` à chaque voxel d'un
  même run ; `vein_y` hissé hors des boucles x/z et calcul du filon factorisé
  après l'aquifère (même ordre de priorité, aucun tirage déplacé). Le `set_block_pos`
  du contexte reste fidèle aux coordonnées de cellule.
- **Fidélité** : digest du banc inchangé (`165`), 273 tests `world::gen::`
  verts (14 ignorés) dont goldens, aquifères, Nether, End, surface et
  structures.
- **Mesure reproductible** (`bench_generation_chunk`, 8 chunks générés,
  graine 42) : **12,53 ms/chunk → 11,33–11,45 ms/chunk**, **gain ≈ 9 %**.

### Moteur mesher : drapeaux de palette précalculés, AO en codes 2 bits et décalages de face hissés
- **`world/mesher/greedy.rs`** : la grille de fenêtre (`MeshGrid`) précalcule
  désormais un bit « exclu du greedy » (bloc non cubique ou fluide) avec
  l'occultation et l'émission par entrée de palette, au lieu d'appeler
  `is_non_cube`/`FluidKind::of_block` par cellule et par face ; les bords
  voisins gardent les mêmes tests. Le masque 2D stocke directement les codes
  AO (2 bits par coin) produits par `face_ao_light_codes` (plus de conversion
  f32 → code par cellule visible ; la conversion inverse reste une seule fois
  par quad fusionné), et les 9 décalages de voisinage de la face sont calculés
  une fois par passe (`MeshGrid::face_offsets`) au lieu de refaire
  `face.normal()`/`face.uv_axes()` à chaque cellule. `face_ao` public et le
  format `GreedyQuad` sont inchangés.
- **Mesure reproductible** (`bench_mesh_column_sections_16`, 16 colonnes
  générées, meilleur de 3 passes) : 38,10 ms avant → 33,43–33,89 ms après
  (2,09–2,12 ms/colonne), mêmes 84 717 quads, **gain ≈ 12 %**.
- **Tests** : `grille_de_fenetre_egale_les_lectures_mesh_ctx` vérifie aussi le
  drapeau d'exclusion greedy ; les 86 tests `world::mesher::` verts (10
  ignorés).

### Moteur lumière incrémentale : voisins intérieurs sans division par cellule
- **`world/light.rs`** (`LightGrid::increase` / `LightGrid::decrease`) : dans
  le lot BFS par chunk, les coordonnées locales de la cellule sont lues une
  fois (`local_coords`) et chaque voisin intérieur se déduit par `±1` ; seuls
  les voisins sortant du chunk (`nlx`/`nlz` hors `0..16`) passent encore par
  la bordure différée. Élimine `chunk_key_of` + `local_coords` par voisin
  (12 appels de division/modulo par cellule) tout en conservant l'invariant
  « un seul verrou de chunk à la fois » et le même point fixe maximal.
- **Mesure reproductible** (`bench_incremental_torch_toggle`, 500
  allers-retours torche, meilleur de 5 passes, 3 exécutions) : 74,06 ms avant
  → 70,65–70,74 ms après (0,148 → 0,141 ms/allers-retours, **gain ≈ 4,6 %**) ;
  `bench_incremental_sky_edit` inchangé (~20,2–20,4 ms, la colonne de ciel
  passe déjà par un verrou unique par chunk).
- **Tests** : 19 tests `world::chunk::light::` verts (3 mesures ignorées) ;
  pose/casse incrémentale, bordures inter-chunks et recyclage des tampons
  inchangés.

### Gameplay/IA : dauphin — `PlayWithItemsGoal` et `FollowBoatGoal`
- **`entity/mob.rs`** (`Dolphin.java:146-163,459-504`, `FollowBoatGoal.java`) :
  `PlayWithItemsGoal` (priorité 8) est porté : `canUse` =
  `cooldown <= tickCount` et (item `ALLOWED_ITEMS` à ≤ 8 blocs ou objet en
  main), `start` navigue vers le premier item à la vitesse 1,2 et joue
  `entity.dolphin.play`, `tick` relâche l'objet en main (`ItemEntity` à
  `eyeY − 0,3`, délai de ramassage **40**, impulsion `0,3` le long du regard
  + `0,02 × nextFloat`), `stop` avec objet en main relâche et pose
  `cooldown = tickCount + nextInt(100)`. `FollowBoatGoal` (priorité 8) est
  porté : quand le joueur conduit un bateau avec une entrée non nulle, le
  dauphin navigue vers l'arrière du joueur (`blockPosition - direction`,
  `y − 1`, vitesse 1,0), passe à 10 blocs devant lui à moins de 4 blocs et
  revient au bateau au-delà de 12 blocs, avec `timeToRecalcPath`
  `adjustedTickDelay(10)` = 5 ticks ; arrêt dès que l'entrée ou le bateau
  disparaît.
- **`entity/mob.rs` / `entity/ai/mod.rs` / `app/mobs.rs`** :
  `Dolphin.pickUpItem` est câblé dans `update_mobs` (via l'équivalent
  `Mob.aiStep` looting : `mobGriefing`, `canPickUpLoot`, vivant, main
  principale vide, AABB gonflée `(1, 0, 1)`, pile entière en main avec
  `setGuaranteedDrop` chance 2,0) ; `assign_dolphin_context` prépare le
  premier item autorisé (`!pickupDelay`, `touchingWater`, rayon 8) et le
  contexte bateau du joueur local (`DolphinBoatContext`, passager `0`
  conducteur). `ItemEntity.touching_water` suit
  `Entity.wasTouchingWater` (`updateInWaterStateAndDoWaterCurrentPushing` des
  tick d'items) ; `MobItemDrop.pickup_delay` porte le délai explicite des
  relâchements (40 pour le dauphin).
- **Fidélité** : `DolphinSwimToTreasureGoal` tire désormais l'événement 38
  (`HAPPY_VILLAGER`) sur `nextInt(adjustedTickDelay(80))` = `nextInt(40)` et
  non 80 (`Goal.adjustedTickDelay` = `reducedTickDelay` = `ceil(d/2)` quand
  `requiresUpdateEveryTick` est faux).
- **Écarts documentés** : l'impulsion directe `mob.moveRelative(0,015, …)` de
  `FollowBoatGoal.tick` n'est pas cumulée avec la nage du tick (la vélocité
  moteur est remplacée par la navigation) ; le `thrower` de l'item relâché
  n'est pas modélisé dans `ItemEntity`.
- **Tests** : `direction_mouvement_depuis_lacet_et_buts_du_dauphin`,
  `assign_dolphin_context_filtre_items_eau_et_bateau`,
  `app_dauphin_ramasse_puis_relache_item`,
  `app_dauphin_suit_le_bateau_du_joueur`, `dauphin` (13 tests) et
  `entity::mob::` (350), `app::mobs::` (125), `entity::ai::` (37) verts.

### Moteur mesher : plage verticale serrée par fenêtre et lecture directe de palette dans la grille
- **`world/mesher/mod.rs`** : `non_empty_section_span` borne la grille
  `MeshGrid` et l'extraction des 6 faces aux seules sections non vides d'une
  fenêtre de runs (un run vertical ne peut pas traverser une section vide, donc
  les quads émis sont identiques). Les sections vides en tête/fin de fenêtre ne
  sont plus scannées (grille 18 × H × 18 et 6 faces réduites). L'émission est
  bornée à la plage de la grille (corrige aussi un accès hors borne latent
  quand `y_start`/`y_end` dépassaient la plage scannée).
- **`world/mesher/greedy.rs` / `world/chunk.rs`** : le remplissage intérieur de
  `MeshGrid` (x/z 0..16) lit directement les vues de palette/lumière du chunk
  (`palette_indices8`/`palette_indices16`/`palette_blocks`/`light_slice`) et
  des drapeaux par entrée de palette (émission `FULL_BRIGHT`, occultation AO)
  calculés une fois par fenêtre, au lieu de refaire bornes, choix 8/16 bits et
  `state_light_emission`/`is_occluding` par voxel ; seuls les bords passent par
  `MeshCtx`.
- **Mesure reproductible** (`bench_mesh_column_sections_16`, 16 colonnes
  générées, meilleur de 3 passes) : 41,04 ms avant → 37,97–38,09 ms après
  (2,38–2,40 ms/colonne), même nombre de quads (84 717), **gain ≈ 7,4–7,8 %**.
- **Tests** : nouveau `fenetre_serree_garde_les_faces_extremes` (blocs isolés à
  y=0 et y=383, égalité fenêtre/sections isolées, cube complet au sommet) ;
  les 86 tests `world::mesher::` verts (10 ignorés).

### Moteur physique et teintes de biome : tampon de grille réutilisé, zéro ciblé et cache thread-local
- **`physics/mod.rs`, `physics/collision.rs`, `physics/fluid.rs`** : les
  grilles d'états `[u16; 1024]`/`[u16; 2048]` zéro-initialisées sur la pile à
  chaque balayage/fluide sont remplacées par un tampon `thread_local` réutilisé
  (`with_state_scratch`, repli `Vec` en cas de ré-entrance). Les points
  d'appel (`check_aabb_collision`, `sweep_axis_ctx`, `sweep_movement_ctx`,
  `update_fluid_height_and_do_fluid_pushing`) passent le tampon au lieu de
  l'allouer/remettre à zéro.
- **`world/world.rs`** : `fill_states_box` ne fait plus de `fill(0)` complet
  du volume avant de l'écraser ; seules les cellules hors monde (y hors
  0..384), des chunks absents ou non verrouillables sont mises à l'air (zéro
  ciblé par rectangle de chunk). Équivalence vérifiée par
  `fill_states_box_equivaut_get_state_world` et les 101 tests `physics::`.
- **Mesure reproductible** (`bench_collision_marche_et_obstacles`, `#[ignore]`,
  200 000 `resolve_collision`) : 278,68 ms avant → 272,88–276,33 ms après
  (checksum identique 1 287 151,9 ; gain modeste ~1–2 %, le coût dominant
  restant les verrous de chunks et `state_at_index_in_bounds`).
- **`world/mesher/biome_color.rs`** : cache des colonnes natives (graine, x, z,
  y, rayon) passé d'un `Mutex<HashMap>` global à un cache **par thread**
  (comme `BlockTintCache`/`ThreadLocal` de `ClientLevel.calculateBlockTint`),
  invalidé par génération atomique au changement de `biomeBlendRadius`
  (`clear_native_column_cache`). Supprime les 6 144 verrous par chunk pendant le
  maillage parallèle (rayon).
- **Mesure reproductible** (`bench_teintes_froides_16_chunks`, `#[ignore]`,
  16 chunks / 4 096 colonnes) : 46,30 ms avant → 38,63–44,77 ms après
  (meilleur : 38,63 ms, ~2,41 ms/chunk, gain ×1,20 hors contention ; la
  contention multi-workers disparaît avec le cache par thread).
- **Tests** : les 12 tests `world::mesher::biome_color` et les 101 tests
  `physics::` verts ; `app::gameplay::tests::cramming_seuil_24_et_regle_zero`
  place désormais ses sept `App` de scénario sur le tas (`Box`) pour rester sous
  la pile par défaut du thread de test (il débordait auparavant).

### Gameplay : lapin tueur (buts, ciblage, portée, dégâts), butin d'Allay et bureau posé rempli
- **`entity/ai/tables.rs` / `entity/ai/mod.rs` / `entity/mob.rs`** : le lapin
  tueur (`Rabbit.setVariant(EVIL)`, `RabbitType: 99`) reçoit désormais
  `EvilRabbitAttackGoal` 4 (`Goal::MeleeAttack` inséré après `Avoid` 4), ses
  buts de ciblage Vanilla (riposte avec alerte 1, joueur 2 mustSee, loup 2
  mustSee), sa portée d'attaque `4.0 + largeur cible` et des dégâts fixes
  (`8.0` tueur, `3.0` lapin normal, `Rabbit.doHurtTarget`) au lieu du tirage
  générique 2–3. Les sélecteurs sont reconstruits au spawn naturel, à l'import
  NBT, à la naissance, au chargement de sauvegarde et à l'apparition initiale
  (`rabbit_refresh_variant_goals`).
- **`entity/mob.rs` / `entity/breeding.rs` / `entity/ai/mod.rs` / `app/mobs.rs`** :
  `Allay.dropEquipment` : à la mort (avec `doMobLoot`), l'inventaire collecté
  et la main principale tombent au sol avec leurs métadonnées (pages, potion,
  nom…), sauf malédiction de disparition ; `AllayState::inventory_meta` suit
  les métadonnées de la pile collectée et les restitue au dépôt. L'égalité
  d'objets de l'Allay applique `allayConsidersItemEqual`/`hasNonMatchingPotion`
  (une potion de la main n'accepte qu'une potion identique).
- **`minecraft_data/item_meta.rs` / `app/gameplay.rs`** :
  `BlockEntityTag.Book` est analysé/écrit dans `ItemMeta::block_entity_book`.
  En créatif, poser un bureau de lecture portant ce tag le pose déjà rempli
  (`has_book=true`, page 0, livre et métadonnées chargés dans `LecternState`),
  comme `LecternBlock.getStateForPlacement` + `BlockEntity.load`.
- **Tests** : `lapin_tueur_buts_cibles_degats_et_portee`,
  `allay_butin_mort_et_egalite_de_potions`,
  `livre_de_bureau_block_entity_tag_aller_retour`,
  `bureau_de_lecture_pose_depuis_item_avec_book` + tests existants allay,
  bureau de lecture et IA verts.

### Moteur LOD distant : anneaux comblés à chaque déplacement et éviction GPU des colonnes lointaines
- **`render/lod_render.rs`** : le balayage des anneaux lointains repart
  désormais du premier anneau (`near_radius + 1`) à **tout** changement de
  centre (y compris un déplacement d'un chunk, où de nouvelles colonnes
  entrent sur le bord avant de chaque anneau), de réglages, de graine ou de
  dimension (`DistantScanKey` + `next_distant_ring`), au lieu de ne repartir
  que pour un saut > 2 chunks — auparavant les colonnes du bord avant
  restaient définitivement manquantes après un déplacement lent. Le coût du
  balayage reste borné par `LOD_DISTANT_SCAN_BUDGET` clés/frame.
- **`render/lod_render.rs`** : à saturation de `MAX_LOD_COLUMNS`, la colonne
  GPU la plus lointaine (distance de Chebyshev ; colonnes `distant` évincées
  avant les colonnes chargées à distance égale) est évincée au profit d'une
  colonne strictement plus proche (`farthest_gpu_column`,
  `gpu_candidate_admitted`, `LodLayer::make_room_for`), sur les trois chemins
  d'admission (candidats chargés, téléversement chargé, téléversement
  lointain et anneaux). Corrige le blocage définitif du LOD autour du joueur
  une fois le plafond atteint par des colonnes restées derrière lui.
- **Tests** : `anneau_lointain_repart_a_tout_changement_de_centre_ou_reglages`,
  `eviction_gpu_choisit_la_colonne_la_plus_lointaine`,
  `plafond_gpu_evince_les_colonnes_lointaines_au_profit_des_proches` + les
  12 tests `render::lod_render` verts.

### Moteur worldgen : chemin rapide sans division dans `PerlinNoise::wrap`
- **`world/gen/noise.rs`** : `PerlinNoise::wrap` court-circuite le calcul
  `v − floor(v / 2²⁵ + 0,5) × 2²⁵` pour les coordonnées dans
  `[-16 777 200, 16 777 200]` (où le quotient arrondi vaut 0 et `wrap` renvoie
  `v`), avec une marge de 16 autour de la frontière `±16 777 216` pour que les
  cas d'arrondi `f64` restent tranchés par la formule complète. Appelé pour
  chaque octave de `PerlinNoise::get_value` et par `BlendedNoise::compute`
  (terrain, biomes, Nether, End). Égalité bit à bit garantie par test.
- **Mesure reproductible** (`bench_noise_wrap_rapide`, `#[ignore]`, 32 768
  points × 8 répétitions sur un `PerlinNoise` à 5 octaves, meilleur des deux
  passages) : wrap complet 23,25–28,57 ms → chemin rapide 17,39–19,73 ms,
  **gain ×1,34–1,45** (88,7–109,0 → 66,3–75,3 ns/échantillon).
- **Tests** : `wrap_rapide_identique_bit_a_bit` (bornes, voisinage des
  frontières, grandes coordonnées, 20 000 tirages aléatoires) et les 273 tests
  `world::gen::` verts (14 ignorés).

### Gameplay : nom des wagonnets et métadonnées des contenus de véhicules lâchés
- **`app/gameplay.rs`** : à la destruction d'un wagonnet par attaque
  (`AbstractMinecart.destroy`), le nom personnalisé (`CustomName`) est recopié
  dans `ItemMeta::custom_name` de l'item lâché (`setHoverName`). Les contenus
  des bateaux-coffres et wagonnets-coffres/entonnoirs sont désormais lâchés
  avec leurs `ItemMeta` (`Containers.dropContents` → pile complète avec tags),
  au lieu de perdre enchantements/noms/durabilité.
- **Tests** : `attaque_bateau_et_wagonnet_degats_drops_et_tnt` étendu (nom
  conservé sur `chest_minecart`, métadonnées conservées sur les piles de
  contenu de bateau-coffre et de wagonnet-coffre) — vert.

### Moteur chunk : cache direct-mappé `état → index` de palette dans `set_at`
- **`world/chunk.rs`** : cache direct-mappé de 64 entrées (états `u16`, index
  `u16`, masque de validité `u64`, 264 octets par chunk) consulté avant le
  hachage `palette_index` dans `set_at` (mode 8 bits) et mis à jour à
  l'insertion d'un nouvel état ; invalidé à la reconstruction complète de la
  palette (`from_states`, `replace_states_from_slice`, bascule 16 bits).
  `set_state` lit désormais état **et** bloc via un seul index
  (`get_state_block_by_index`) au lieu de relire `indices[i]` deux fois.
- **Mesure reproductible** (`bench_palette_chunk`, `#[ignore]`, 204 800
  `set_state` sur un chunk réel de 20 états) : 3,99 ms (19,5 ns/édition) →
  3,27–3,31 ms (16,0–16,1 ns/édition), **gain ×1,22**.
- **Tests** : `cache_palette_direct_mappe_et_reconstruction` (collisions,
  bascule 16 bits, reconstruction complète) et 15 tests `world::chunk::tests`
  verts ; le test `mesh_window_with_borders_identique_aux_sections_isolees` du
  mesher reste sensible à une course de graine globale en parallèle (repasse
  seul, inchangé).

### Gameplay : explosion d'un creeper chargé — une seule tête partagée (`Creeper.dropCustomDeathLoot`)
- **`entity/drops.rs`** : nouveau compteur atomique `SharedCreeperSkulls`
  (`Arc`, équivalent partageable de `Creeper.droppedSkulls`) et champ
  `MobDeathContext::shared_creeper_skulls` ; `try_claim_skull` vérifie
  `isPowered() && droppedSkulls < 1` et incrémente atomiquement, si bien que
  plusieurs creepers tués par la même explosion ne lâchent qu'une tête.
- **`world/block_entity/explosion.rs`** : `EntityDamage::creeper_skulls`
  (propagé aux seules cibles `Mob`) et `explode_creeper(...)` qui transmet le
  compteur partagé de l'explosion ; les explosions TNT/mob existantes gardent
  `None`.
- **`entity/mob.rs`** : `last_attacker_creeper_skulls` (volatile, effacé au
  prochain coup) et `hurt_from_charged_creeper_explosion`, qui pose
  `last_attacker_charged_creeper = true` + le compteur partagé.
- **`app/mobs.rs` / `app/frame.rs`** : chaque `CreeperExplosionRequest` porte
  `is_powered()` ; un creeper chargé crée un `SharedCreeperSkulls` par
  explosion, transmis via `explode_creeper` puis appliqué aux dégâts mobs, et
  lu par le contexte de butin (`shared_creeper_skulls`). Corrige l'écart où
  l'explosion ne distinguait pas un creeper chargé et ne lâchait aucune tête.
- **Tests** : `creeper_charge_partage_une_seule_tete`,
  `blessure_explosion_creeper_charge_transmet_compteur`,
  `explosion_creeper_partage_le_compteur_aux_mobs` + 21 tests
  `entity::drops`, 12 `explosion` et le test d'intégration
  `butin_creeper_contexte_tueur_et_explosion` verts.

### Moteur registre d'états : `state_with` sans allocation de vecteur
- **`world/block/registry.rs`** : `state_with` copie les indices par défaut dans
  un tableau `[usize; 16]` sur la pile (les blocs Vanilla ont au plus 7
  propriétés) au lieu de cloner `default_indices` à chaque appel ; repli alloué
  conservé au-delà de 16 propriétés. Appelé massivement par le worldgen
  (features, templates, mises à jour de forme).
- **Mesure reproductible** (`bench_state_with_zero_alloc`, `#[ignore]`,
  200 000 constructions sur escaliers/bûches/cultures/eau/clôture/muret,
  meilleur de 5) : clone 7,30 ms → pile 5,03 ms, **gain ×1,45**.
- **Tests** : `all_states_decode_encode_round_trip` (tous les ~24 000 états),
  `state_with_builds_real_states`, `state_with_over_conserve_les_autres_proprietes`
  et les 7 tests `world::block::registry::tests` verts.

### Moteur LOD : table dense `état → couleur RVB` pour le maillage lointain
- **`world/lod.rs`** : `state_rgb` lit désormais une table dense
  `STATE_RGB_TABLE` (~72 Kio pour les ~24 000 états, construite une fois depuis
  le calcul historique `state_rgb_slow` : `block_of_state` +
  `map_color_of_state` + `calculate_rgb_color`). Le maillage LOD échantillonne
  une couleur par cellule (`sample_cell` / `tinted_surface_rgb`) et par colonne
  lointaine (`distant_surface_cell`) : plus de recherche de propriété
  `axis`/`part` ni de `OnceLock` par cellule. Repli sur le calcul direct tant
  que les données ne sont pas installées ou hors table.
- **Mesure reproductible** (`bench_lod_state_rgb`, `#[ignore]`, 100 000
  résolutions sur 64 états mêlant air/pierre/herbe/sable/neige/journaux
  orientés/lits tête-pied, meilleur de 5) : calcul direct 0,675 ms → table
  dense 0,235 ms, **gain ×2,87**. Les benches `bench_lod_colonne_*` restent
  stables (relief et allocations dominants).
- **Tests** : `table_rgb_lod_identique_au_calcul_direct` (égalité bit à bit
  sur tous les états installés + état inconnu) et 16 tests `world::lod::tests`
  verts.

### Moteur ticks de blocs : dispatch dense des random ticks, ticks planifiés et mises à jour de voisinage
- **`world/block/mod.rs`** : trois tables denses construites une seule fois depuis
  les chaînes de prédicats existantes (`random_tick_dispatch_slow`,
  `scheduled_kind_slow`, `neighbor_kind_slow`), indexées par état
  (`RANDOM_TICK_TABLE`) ou par bloc (`SCHEDULED_TABLE`, `NEIGHBOR_TABLE`).
  `random_tick_dispatch`, `scheduled_tick` et `block_neighbor_update` font une
  lecture O(1) au lieu de parcourir ~18 prédicats (`OnceLock` + noms de blocs)
  par position tirée / notification ; repli exact sur la chaîne historique tant
  que les données ne sont pas installées ou hors table.
- **Mesure reproductible** (`bench_dispatch_blocs_dense`, `#[ignore]`,
  200 000 appels sur un mélange réaliste air/pierre/herbe/feuilles/blé/bûche/
  torche/eau, meilleur de 5) : prédicats 10,37 ms → table dense 0,35 ms,
  **gain ×29,9**.
- **Tests** : `dispatch_dense_equivaut_aux_predicats_pour_tous_les_etats_et_blocs`
  (égalité sur tous les états > 20 000 pour le random tick et sur tous les blocs
  pour ticks planifiés/voisinage, plus états/blocs inconnus), 249 tests
  `world::block::` et 24 tests `world::tick::` verts.

### Moteur worldgen : gradients de bruit pré-convertis en `f64`
- **`world/gen/noise.rs`** : table `GRADIENT_F64` (constante calculée à la
  compilation depuis `SimplexNoise.GRADIENT`, valeurs `{−1, 0, 1}` exactes)
  utilisée par `ImprovedNoise::grad_dot` et `SimplexNoise::get_corner_noise3d`.
  Les huit coins de chaque échantillon `ImprovedNoise` évitent 24 conversions
  `i32 → f64` ; arithmétique et bits identiques (test bit à bit).
- **Mesure reproductible** (`bench_noise_gradients_f64`, `#[ignore]`,
  32 768 échantillons `ImprovedNoise` ×8 rounds) : gradients `int` 5,05 ms →
  `GRADIENT_F64` 4,28 ms, **gain ×1,18** (19,3 → 16,3 ns/échantillon).
- **Tests** : `gradients_f64_identiques_bit_a_bit` (égalité `to_bits()` sur
  512 points `ImprovedNoise` + fudge, `SimplexNoise` 2D/3D) et les 146 tests
  `world::gen::tests_*` (goldens Java compris) verts.

### Moteur redstone : file de ticks planifiés en tas min + hachage rapide
- **`redstone/ticks.rs`** : `RedstoneTicks` remplace son `BTreeMap<(échéance,
  priorité, ordre), Pos>` par un tas min `BinaryHeap<Reverse<…>>` et ses
  `HashMap` par défaut (SipHash) par les cartes `PosMap` à `ChunkHasher` du
  monde (`pending`, `comparator_output`, `moving`). Ordre de service Vanilla
  `(échéance, priorité, sous-ordre)` strictement identique, déduplication et
  API inchangées ; aucune allocation par tick.
- **Mesure reproductible** (`bench_redstone_ticks_scheduler`, `#[ignore]`,
  20 000 positions, délais 0..200, priorités mêlées, 8 rounds, meilleur
  couple schedule + drain) : `BTreeMap`+`HashMap` 39,64 ms → `BinaryHeap`+
  `PosMap` 24,65 ms, **gain ×1,61**.
- **Tests** : `tas_min_equivaut_a_l_ancien_btreemap` (2 000 planifications
  avec doublons refusés, drain tick par tick comparé à une file de référence),
  les 5 tests `redstone::ticks` et les 125 tests `redstone` verts.


### Gameplay : piles d'objets — vie `Health` et explosion fidèles (`ItemEntity.hurt`)
- **`entity/mod.rs`** : champ `ItemEntity.health` (défaut `5`, `ITEM_DEFAULT_HEALTH`),
  `hurt_by_explosion` (`ItemEntity.hurt` l. 253-272) : l'étoile du Nether est
  immunisée contre les explosions, les autres piles perdent
  `(int)(health - damage)` (troncature Java) et sont détruites à `health ≤ 0`
  (`discard` → `count = 0`), avec recul `velocity += knockback` appliqué dans
  tous les cas comme `Explosion.explode`.
- **`world/block_entity/explosion.rs`** : nouvelle cible `DamageTarget::Item(usize)`.
- **`app/frame.rs` / `app/mobs.rs`** : les piles de `self.items` sont publiées
  comme cibles d'explosion (`eye_height = 0,25 × 0,85`, AABB de l'entité) ;
  les dégâts/recul sont appliqués après l'explosion (TNT, lit, creeper) et
  les piles détruites retirées après application des index publiés.
- **Persistance** : `SavedItemEntity.health` (`entities.json`, défaut 5 pour
  les anciens fichiers), export Java `ItemEntity` `Health` Short réécrit
  depuis `item.health` (`world/java_entity.rs` + `app/java_import.rs`),
  import Java relit `Health` dans `spawn_java_entities`.
- Écarts documentés : `GameEvent.ENTITY_DAMAGE` de l'item et `Item.onDestroyed`
  (effets propres à un item moddé) ne sont pas émis ; seuls les dégâts
  d'explosion sont câblés (pas d'attaque directe d'un item).
- **Tests** : `item_entity_health_explosion_et_immunite_nether_star`,
  `item_entity_health_reecrit_en_short`,
  `entities_round_trip_villager_item_boat_boss` (santé 3 conservée),
  32 tests `explosion` et `cargo check --profile test` verts.

### Moteur POI : recherche bornée par index de chunks (`PoiManager`)
- **`world/poi.rs`** : `nearest_within` et `nearest_free_within` ne balaient
  plus tous les POI chargés ; elles ne visitent que les chunks du carré de
  rayon `⌊max_distance/16⌋ + 1` autour de l'origine (un POI à distance
  euclidienne ≤ D est forcément dans ce carré), via l'index `chunks` déjà
  maintenu par ajout/retrait/déchargement. Mêmes résultats, même tie-break
  (`distance²` puis `Pos`), mêmes bornes ; repli sur le balayage global exact
  pour les rayons infinis/démesurés. `nearest`/`nearest_free` non bornés
  conservent le balayage global.
- **Mesure reproductible** (`bench_poi_recherche_bornee`, `#[ignore]`,
  20 000 POI sur 100×200 chunks, 200 requêtes rayon 48 = `AcquirePoi.SCAN_RANGE`,
  meilleur de 3) : balayage global 8,507 ms → index de chunks 0,574 ms,
  **gain ×14,81**.
- **Tests** : `recherches_bornees_equivalentes_au_balayage_global` (1 200 POI
  aléatoires + égalités/bords de chunk, 10 rayons, 6 origines, 10 types, avec
  et sans tickets libres), tests `world::poi` existants verts.

### Gameplay : piles d'objets au sol — fusion des voisins, courant et flottement eau/lave
- **`entity/mod.rs`** : port fidèle de `ItemEntity.mergeWithNeighbours` /
  `tryToMerge` / `areMergable` / `merge` (1.20.1) :
  · `tick_count` (`Entity.tickCount`, non persisté comme Vanilla) et
    `merge_check` programmé à `tickCount % (déplacement de bloc ? 2 : 40) == 0`
    quand la pile est fusionnable (`pickupDelay != 32767`, âge `< 6000`,
    compte `< maxStackSize`) ;
  · `merge_with_neighbours` : AABB gonflée `(0,5 ; 0 ; 0,5)`, même id d'item,
    même `ItemMeta` (équivalent `hasTag`/`tag.equals`), total ≤ taille de pile
    (`item_max_stack`), fusion dans la plus grosse pile (à égalité la seconde
    absorbe la première), `pickupDelay = max`, `age = min`, pile vidée retirée ;
  · `tick` : `Entity.updateInWaterStateAndDoFluidPushing`
    (`physics::fluid::do_fluid_pushing`, courants 0,014/0,00233, 0,007 Nether)
    puis `setUnderwaterMovement` (`×0,99`, `+0,0005` si `vy < 0,06`) ou
    `setUnderLavaMovement` (`×0,95`) sous le seuil
    `fluidHeight > eyeHeight - 0,11111111`, sinon gravité `-0,04`.
- **`app/gameplay.rs`** : `update_items` tique toutes les piles puis appelle
  `ItemEntity::merge_with_neighbours` avant le ramassage joueur (ordre Vanilla :
  entités avant `playerTouch`).
- Écarts documentés : `thrower`/`target` (UUID) non modélisés, donc `target`
  n'est pas comparé à la fusion ; `noPhysics`/`moveTowardsClosestSpace`,
  `health`/`hurt`/explosions hors périmètre.
- **Tests** : `item_entity_fusion_neighbors_fidele_vanilla`,
  `item_entity_programme_la_fusion_tous_les_40_ticks`,
  `item_entity_flotte_et_derive_dans_l_eau_et_la_lave`,
  `update_items_fusionne_les_piles_voisines` verts (254 tests `item` verts).

### Gameplay/IA : dauphin (`Dolphin.java`) — humidité, apnée, saut, nage avec le joueur, trésor et poisson
- **`entity/mob.rs`** : nouvel état `DolphinState` (`Moistness` 2400,
  `GotFish`, `TreasurePosX/Y/Z`, `airSupply` 4800, saut, nage avec le joueur,
  cooldown). Tick dédié avant/après physique :
  · `Dolphin.tick` : humidité restaurée à 2400 dans l'eau/la pluie, −1/tick
    hors eau, 1 dégât `dry_out` par tick à ≤ 0, saut de plage (`yd +0,5`,
    dérive ±0,2, lacet aléatoire, `onGround=false`) ;
  · `BreathAirGoal` 0 (sous 140 d'apnée, recherche de poche d'air `x ±1`,
    `y..y+8`, `z ±1`) et `TryFindWaterGoal` 0 (au sol hors eau, eau à ±2) ;
  · `DolphinSwimToTreasureGoal` 1 : après un poisson, localisation de la
    structure `#dolphin_located` la plus proche (`shipwreck`/`ocean_ruin`,
    rayon 50 chunks via `map::find_nearest_mapped_structure_radius`), nage
    vers le trésor (vitesse 1,3, `DefaultRandomPos.getPosTowards` avec repli
    8×4 puis 8×5), particules `HAPPY_VILLAGER` (événement 38), arrêt à < 4
    blocs / blocage / apnée < 100 ;
  · `DolphinSwimWithPlayerGoal` 2 : joueur nageant à ≤ 10 blocs → suit à
    < 2,5 blocs et demande `DOLPHINS_GRACE` 100 ticks (start + 1 tick sur 6) ;
  · `DolphinJumpGoal` 5 : tirage 1/5, vérification eau+air des étapes
    `{0,1,4,5,6,7}`, impulsion `(±0,6 ; +0,7 ; ±0,6)`, tangage et son
    `entity.dolphin.jump` au franchissement ;
  · `DolphinState` branché dans `Mob::new`/`tick_ctx` et
    `Goal::MeleeAttack` 6 ajouté à la table `DOLPHIN`.
- **`entity/breeding.rs`** : interaction `Dolphin.mobInteract` (poissons
  `#fishes` : 6 items) → son `entity.dolphin.eat`, `GotFish=true`,
  consommation hors créatif.
- **`app/mobs.rs`** : `take_pending_player_dolphins_grace` → ajout de
  `DOLPHINS_GRACE` (100 ticks) aux effets du joueur ; particule
  `MobParticleKind::HappyVillager`.
- **`saves.rs` / `world/java_entity.rs`** : persistance `Moistness`,
  `GotFish`, `TreasurePosX/Y/Z` (JSON natif + NBT Java).
- Écarts documentés : `PlayWithItemsGoal`/`FollowBoatGoal` non portés ;
  `dry_out` via `DamageKind::Generic` ; physique de nage commune du moteur.
- **Tests** : `dauphin_humidite_secheresse_et_saut_de_plage`,
  `dauphin_nage_avec_le_joueur_et_grace`,
  `dauphin_mange_un_poisson_et_got_fish`, `dauphin_saute_hors_de_l_eau`,
  `app_dauphin_accorde_dolphins_grace`,
  `dauphin_moistness_gotfish_et_tresor_java_roundtrip`,
  `dauphin_etat_roundtrip_natif` verts.

### Moteur IA/perf : grille spatiale `EntityView` dense CSR
- **`entity/ai/entity_view.rs`** : `EntityGrid` stocke désormais les cases
  16³ dans une grille **dense** compacte en CSR (`offsets` préfixes +
  `entries`, sans hachage ni `Vec` par case) quand l'emprise reste sous
  65 536 cases ; repli sur la table creuse à hachage rapide `ViewBuildHasher`
  au-delà, et `overflow` pour les AABB non finies/démesurées. Ordre des
  candidats (indices triés) et résultats strictement identiques.
- **Mesure reproductible** (`bench_entity_grid_dense_vs_hash`, `#[ignore]`,
  500 entités × 50 tours : construction + 200 requêtes) : table creuse
  `HashMap<Vec>` 0,122 ms/tour → dense CSR 0,074 ms/tour, **gain ×1,66**.
- **Tests** : `index_spatial_equivalent_au_balayage_complet`,
  `index_spatial_repli_creux_et_overflow`,
  `requetes_spatiales_reentrantes_et_tampon_reutilise` verts.

### Moteur météo : cache de précipitation direct-mappé (`environment::precipitation_at`)
- **`world/block/environment.rs`** : remplacement du `HashMap` SipHash
  (clé 5 champs `(graine, dimension, x, y Vanilla, z)`, vidé à 8192 entrées)
  par un cache **direct-mappé** de 4096 slots sans allocation, indexé par
  `ChunkHasher` (recherche/écriture en `RefCell<Vec<Entry>>` réutilisée).
  Mêmes résultats (aucun faux positif : test sur 4608 clés > capacité avec
  collisions et relecture stable), aucune dépendance au vidage périodique.
- **Mesure reproductible** (`bench_precipitation_cache_direct_mappe`,
  `#[ignore]`, 2048 clés chaudes, 50 passes, meilleur de 3) :
  `HashMap` SipHash 0,0419 ms/passe → direct-mappé 0,0118 ms/passe,
  **gain ×3,54**.
- **Tests** : `cache_precipitation_direct_mappe_sans_faux_positif`,
  `precipitations_par_biome_pluie_neige_sec`,
  `precipitation_et_glace_restreints_aux_chunks_ticking`,
  `render::weather::tests::precipitation_par_biome` verts.

### Gameplay/IA : golem de fer — `GolemRandomStrollInVillageGoal` et consentement des villageois
- **`entity/villager.rs`** : `VillagerState` suit désormais
  `MemoryModuleType.LAST_SLEPT` (posé par `startSleeping`), la mémoire
  `GOLEM_DETECTED_RECENTLY` (600 ticks, `GolemSensor.golemDetected`) et la
  sonde `GolemSensor` (cadence 200 ticks, boîte gonflée `(16, 16, 16)` autour
  du villageois). Nouveaux `wants_to_spawn_golem()` fidèle
  (`gameTime - LAST_SLEPT < 24000` et pas de golem détecté),
  `mark_golem_detected()` et `tick_golem_sensor()`.
- **`entity/ai/mod.rs` · `tables.rs`** : nouveau but `Goal::GolemRandomStroll`
  (drapeau `MOVE`, sans `requiresUpdateEveryTick`), priorité 4 du golem de fer
  (`IronGolem.registerGoals`, vitesse 0,6, intervalle 240 réduit = 120,
  `checkNoActionTime = false`).
- **`entity/mob.rs`** : portage fidèle de `GolemRandomStrollInVillageGoal.
  getPosition` — deux tirages `nextFloat` ; `< 0,3` → `LandRandomPos.getPos
  (10, 7)` ; sinon villageois consentant (`wantsToSpawnGolem`, AABB gonflée
  de 32, tirage uniforme) et/ou POI occupé dans une section de village
  (`SectionPos.cube ±2`, `sectionsToVillage == 0`, POI `Occupancy.IS_OCCUPIED`
  à ≤ 8 en X/Z et distance 3D ≤ 64 autour du centre de section), dans l'ordre
  `f < 0,7` villageois puis POI, sinon POI puis villageois, avec repli
  `LandRandomPos(10, 7)`. Cibles `land_random_pos` / `land_random_pos_towards`
  partagées avec `MoveBackToVillageGoal`. Écart documenté : ordre des POI
  trié par position avant le tirage (itération HashMap Java non garantie).
- **`entity/ai/entity_view.rs`** : `EntitySnapshot::wants_golem` expose
  `wantsToSpawnGolem` aux buts du sélecteur.
- **`app/mobs.rs`** : `tick_village_golems` utilise le consentement exact
  (plus d'approximation « possède un lit »), met à jour la sonde
  `GolemSensor` par villageois et marque `golemDetected` (600 ticks) pour
  tous les villageois du `AABB.inflate(10)` après une apparition réussie.
  Écart documenté : la sonde tourne dans la passe à 1 Hz de l'app au lieu du
  tick du Brain.
- **Tests** : `golem_randonne_dans_le_village_et_vers_les_villageois_consentants`,
  `villageois_veut_un_golem_selon_sommeil_et_capteur`,
  `village_golem_apparait_avec_cinq_villageois` (mis à jour avec
  `last_slept`), suites `entity::ai` (35 verts), `golem` (31 verts),
  `village` (112 verts).

### Gameplay/IA : patrouille longue distance des raiders (`PatrollingMonster.LongDistancePatrolGoal`)
- **`entity/ai/mod.rs` · `tables.rs`** : nouveau but `Goal::LongDistancePatrol`
  (drapeau `MOVE`, pas de `requiresUpdateEveryTick`), priorité 4 de
  `PatrollingMonster.registerGoals` ajoutée aux six raiders (pillager,
  vindicator, evoker, illusionniste, sorcière, ravageur) avant
  `RaiderMoveThroughVillage`.
- **`entity/mob.rs`** : portage fidèle du but 1.20.1 — conditions `canUse`
  (`patrolling`, sans cible ni monture, `patrol_target` défini, cooldown
  `gameTime < cooldownUntil` écoulé), quand la navigation est terminée :
  compagnons `canJoinPatrol` dans l'AABB gonflée de 16 (`EntitySnapshot::
  can_join_patrol`, raider hors raid actif) ; sans compagnon
  `patrolling = false` ; chef à ≤ 10 blocs du centre → `findPatrolTarget()`
  (`±500`, deux `nextInt(1000)` X puis Z) ; sinon point tourné à 90° × 0,4
  puis 10 blocs plus loin sur la hauteur `MOTION_BLOCKING_NO_LEAVES` ;
  vitesses 0,7 (membre) et 0,595 (chef) ; échec de navigation → point
  aléatoire ±8 et cooldown 200 ticks ; le chef transmet le point à ses
  compagnons (`pending_patrol_target` appliqué par `app::mobs` après la
  boucle). NBT `PatrolTarget`/`PatrolLeader`/`Patrolling` persistés pour les
  raiders. Écart documenté : `isVehicle` approximé par `ravager_rider`.
- **Tests** : `patrouille_longue_distance_priorite_et_drapeaux`,
  `patrouille_longue_distance_but_et_compagnons`, `patrouille_nbt_aller_retour`,
  `longue_patrouille_chef_recopie_la_cible_aux_compagnons`.


### Gameplay/IA : zombies attaquent et détruisent les œufs de tortue (`ZombieAttackTurtleEggGoal`)
- **`entity/ai/mod.rs` · `tables.rs`** : nouveau but `Goal::RemoveTurtleEgg`
  (drapeaux `MOVE|JUMP`, `requiresUpdateEveryTick`), priorité 4 dans les
  tables zombies (`Zombie`, `Husk`, `ZombieVillager`, `Drowned` et
  `ZombifiedPiglin`, qui héritent tous de `Zombie.registerGoals`).
- **`entity/mob.rs`** : portage fidèle de `RemoveBlockGoal` /
  `ZombieAttackTurtleEggGoal` (1.20.1) — garde `mobGriefing`, délai
  `reducedTickDelay(20)` après recherche, recherche `MoveToBlockGoal`
  (portée 24, verticale 3, `findNearestBlock` en spirale), validation
  `turtle_egg` avec deux blocs d'air au-dessus, suivi de cible et distance
  acceptée 1,14, saut `yd = ±0,3`, 3 particules `ITEM` (`egg`, dispersion
  0,08, vitesse 0,15) par tick, son `entity.zombie.destroy_egg` (0,5, pitch
  `0,9 + rand·0,2`) tous les 6 ticks, retrait du bloc après 60 ticks avec
  20 `POOF` et son `entity.turtle.egg_break` (0,7, même pitch), puis
  `fallDistance = 1,0` à l'arrêt. Écarts documentés : le PRNG visuel est
  celui du mob (les particules sont générées côté client dans Vanilla) et
  les sons passent par `World::pending_block_sounds` (position du bloc).
- **Tests** : `zombie_attaque_et_detruit_les_oeufs_de_tortue`,
  `priorites_vanilla_par_mob` (priorité 4 des cinq espèces héritières),
  `flags_et_requires_every_tick_vanilla` ; suites `entity::mob::tests`
  (279 verts), `entity::ai` (34 verts).

### Moteur IA/perf : grille spatiale des mobs dense CSR (au lieu de `HashMap` + `Vec` par case)
- **`entity/mob.rs`** : `MobSpatialGrid` stocke les cases dans une grille
  **dense** compacte en CSR (`offsets` préfixes + `entries` compactes, sans
  hachage ni allocation par case) quand l'emprise de l'essaim reste sous
  65 536 cases ; repli sur une table creuse à hachage rapide `ChunkHasher`
  (ex-SipHash) au-delà, et balayage complet pour les AABB pathologiques ou
  non finies. Ensemble de candidats et compteurs rigoureusement identiques
  (tri des indices conservé dans les cellules, déduplication `seen`
  inchangée). Grille vide gérée sans allocation massive.
- **Mesure reproductible** (`bench_mob_spatial_grid_dense_vs_hash`,
  `#[ignore]`, 512 vaches × 20 ticks, 512 requêtes par tick) :
  SipHash + `Vec` 12,83 ms (0,64 ms/tick) → dense CSR 2,90 ms (0,14 ms/tick),
  **gain ×4,43**, `candidats=18000` identiques.
- **Tests** : `grille_spatiale_mobs_espaces_et_query_hors_borne`
  (repli creux, grille vide, requête hors bornes),
  `grille_cramming_identique_au_balayage_complet` (app) et benchmark
  ignoré ci-dessus verts.

### Gameplay/world : siège de village (`VillageSiege`) et zombies de siège
- **`world/custom_spawners.rs`** : portage de `VillageSiege` (1.20.1) —
  tirage 1/10 au minuit exact (`getTimeOfDay == 0.5`), mise en place autour
  d'un joueur dans un village (`is_village_at`, hors biome
  `#without_zombie_sieges`), 10 directions à 32 blocs, `WORLD_SURFACE`
  (`world_surface_y` sur la colonne chargée) et 20 zombies tentés un toutes
  les 2 ticks ; nouveau `VillageSiegeState`/`VillageSiegeInput`.
- **`entity/spawn.rs`** : `finalize_event_zombie_spawn` réutilise
  `finalize_natural_spawn` pour le `Zombie.finalizeSpawn(..., EVENT, ...)`
  (bébé/jockey, casse-portes, équipement, Halloween, attributs) et renvoie
  les compagnons éventuels (poule jockey).
- **`app/mobs.rs` / `main.rs`** : `WorldsUi::village_siege` tické dans
  `tick_custom_spawners` après `CatSpawner` (avant le marchand errant),
  création du zombie à la position de siège avec lacet
  `random.nextFloat() * 360°`.
- **Tests** : `village_siege_gate_jour_nuit_et_minuit`,
  `village_siege_mise_en_place_puis_zombies_toutes_les_deux_ticks`,
  `siege_village_spawner_custom_zombies` ; suites `world::custom_spawners`
  (7 verts) et `app::mobs` ciblée.

### Rendu block entities : `BrushableBlockRenderer` (item des blocs suspects)
- **`render/block_entity.rs`** : nouveau `BlockEntityKind::Brushable`/
  instance et `push_brushable` — l'item en attente dépasse du sable/gravier
  dès `dusted > 0` selon `BrushableBlockRenderer.translations` (`(0.5, 0,
  0.5)` décalé de `dusted/10 × 0.75` vers la face), puis `Ry(75°)`,
  `Ry(11° + 90° si est/ouest)`, `S(0.5)` et `display.fixed` ; deux quads
  recto/verso à l'icône d'atlas.
- **`app/frame.rs`** : émission de la donnée `Brushable` depuis
  `BlockEntity::Brushable` (propriété `dusted`, `hit_direction`), avec la
  lumière du bloc voisin dans la direction brossée
  (`getLightColor(..., pos.relative(direction))`) ; aucune géométrie si
  `dusted == 0` ou item vide.
- **Tests** : `brushable_dessine_l_item_selon_dusted_et_direction`,
  `brushable_render_data_expose_item_dusted_et_direction` ; suites
  `render::block_entity` (41 verts) et `app::frame` (15 verts).

### Moteur worldgen : résolution indexée des carvers et tags de biomes sans allocation
- **`world/gen/carver.rs` / `world/gen/chunk_gen.rs`** : `CarverRegistry`
  stocke les carvers dans un `Vec` avec index `by_name` (`ChunkHasher`) ;
  `OverworldGenerator::carver_lists` est résolu en **index de carver** au
  chargement et `apply_carvers` n'effectue plus de recherche
  `HashMap<String, _>` SipHash par biome des 17×17 chunks voisins (accès direct
  `get_by_index`). API conservée `get(nom)`, nouveaux `index_of` et
  `get_by_index`. Benchmark reproductible
  `bench_carver_lookup_name_vs_index` : 1 156 000 résolutions 24,06 ms → 0,07 ms
  (×343).
- **`world/gen/structure/mod.rs`** : `BiomeTags::get` n'alloue plus de clé
  (`&str` emprunté quand le préfixe `minecraft:` est présent, ce qui couvre tous
  les appels internes `blocking_biome`/filtres de placement) et passe sur une
  table `ChunkHasher` ; `by_short`/`set_by_short` également en `ChunkHasher`.
  Benchmark reproductible `bench_biome_tags_lookup` : 500 000 lectures
  37,95 ms → 26,54 ms (×1,43).
- **`world/gen/noise_chunk.rs`** : le mémoïsateur de nœuds du graphe de densité
  (`ChunkWrapVisitor::memo`) passe à `ChunkHasher` ; **`world/chunk.rs`** :
  `biome_overrides` (`/fillbiome`) passe à `StateHasher` ; **`world/block/fire.rs`** :
  la table de combustibilité (`igniteOdds`/`burnOdds`) est densifiée en `Vec`
  indexé par ID de bloc au lieu d'un `HashMap` SipHash consulté à chaque
  voisin.
- **Tests** : `biome_tags_get_sans_allocation_et_prefixes`,
  `carver_registry_index_et_get_par_nom`, sujets `world::gen::carver::tests`
  et `world::gen::structure::tests`.

### Gameplay/UI : `reducedDebugInfo` fidèle (`showOnlyReducedInfo`)
- **`app/mod.rs`** : `App::show_only_reduced_info()` = gamerule
  `reducedDebugInfo` OU option client `options.reducedDebugInfo`
  (`Minecraft.showOnlyReducedInfo` ; en solo le drapeau du joueur reflète la
  gamerule, mise à jour par le callback `GameRules.RULE_REDUCEDDEBUGINFO`).
- **`ui/hud.rs` / `app/gui.rs`** : colonne F3 réduite exacte de
  `DebugScreenOverlay.getGameInformation` (`Chunk-relative: %d %d %d` sur
  `blockPos & 15`, sans coordonnées/biome/difficulté) et colonne système sans
  `Targeted Block` (`showOnlyReducedInfo` court-circuite la collecte de la
  cible).
- **`app/frame.rs`** : `EntityRenderDispatcher.render` et
  `DebugRenderer.render` masquent hitboxes (F3+B) et bordures de chunks (F3+G)
  quand `showOnlyReducedInfo()` est vrai, les bascules restant mémorisées.
  Écart documenté (`render/debug.rs`) : la croix de débogage 3D axis-aligned de
  `Gui.renderCrosshair` n'est pas portée.
- **Tests** : `reduced_debug_info_gamerule_ou_option`,
  `colonne_debug_reduite_vanilla` ; suites `ui::hud::tests` et `app::tests`.


### Moteur : grille de bits dense du `DiscreteVoxelShape`, hachage rapide POI/BFS
- **`world/gen/shape_update.rs`** : `DiscreteVoxelShape` remplace son
  `HashSet<(i32, i32, i32)>` par une grille de bits dense (`Vec<u64>`,
  index local `(x·sy + y)·sz + z`) — `is_full` est un test de bit O(1) sans
  hachage, utilisé pour chaque voxel/face de `for_all_faces`
  (`StructureTemplate.updateShapeAtEdge` / `updateFromNeighbourShapes`).
  Benchmark reproductible `bench_discrete_voxel_shape` : 16³ creux ×200
  `HashSet` 58,97 ms → bitset dense 6,48 ms (×9,10), même nombre de faces.
- **`world/poi.rs`** : `PoiManager` passe ses cartes `records`/`chunks` et son
  ensemble de positions par chunk à `ChunkHasher` (`BuildHasherDefault`) ;
  benchmark `bench_poi_hachage_rapide` : 20 000 POI
  add/reserve/remove 4,10 ms → 2,08 ms (×1,97).
- **`world/block/sponge.rs`** et **`world/block/leaves.rs`** : ensembles
  `visited` des parcours en largeur passés à `PosSet` (`ChunkHasher`) ;
  **`world/block/portal.rs`** : suppression du `HashSet` `seen` inutile dans
  `find_closest_portal` (les clés `(tcx+dcx, tcz+dcz)` sont uniques).
- **Tests** : suites `world::poi::tests` (9 verts), `world::gen::shape_update::tests`
  (8 verts), `world::block::sponge::tests` (9 verts), `world::block::leaves::tests`
  (8 verts), `world::block::portal::tests` (17 verts) et benchmarks ignorés
  ci-dessus verts.

### Gameplay/audio : chute d'enclume fidèle (`AnvilBlock.falling`/`onLand`/`onBrokenAfterFall`)
- **`entity/falling_block.rs`** : les enclumes (`anvil`/`chipped_anvil`/
  `damaged_anvil`, `is_anvil_block`) reçoivent `setHurtsEntities(2.0F, 40)`
  au départ de la chute (`AnvilBlock.falling`, comme Vanilla), blessent donc
  les entités de leur AABB à l'atterrissage ; nouveaux
  `anvil_degrades_on_impact` (`0.05 + i × 0.05` avec `i = ceil(fallDistance −
  1)`) et `apply_anvil_damage` (`AnvilBlock.damage` : `anvil` →
  `chipped_anvil` → `damaged_anvil` en conservant `facing`, puis
  `cancel_drop` sur `damaged_anvil` sans modifier `block_state`).
- **`app/gameplay.rs`** : `update_falling_blocks` consomme le PRNG de jeu
  pour l'usure à l'impact (tirage seulement si dégâts > 0, comme le
  court-circuit Java), distingue l'anclume détruite (`AnvilBlock.damage` →
  `cancelDrop`) des blocs suspects et joue `levelEvent 1031`
  (`SoundEvent::AnvilLand`, volume 0,3) à la pose ou `levelEvent 1029`
  (`SoundEvent::AnvilDestroy`, volume 1,0) à la casse/destruction.
- **Tests** : `anvil_falling_hurts_degrades_keeps_facing_and_breaks_cancel_drop`
  et `anvil_falling_hurts_entities_and_degraded_breaks_without_drop` (dégâts
  joueur/mob, pose sans usure, destruction d'une `damaged_anvil` sans item) ;
  suites `entity::falling_block` (13 verts) et ciblée `app::gameplay`
  (1 vert).

### Moteur block entities : tables globales de tick/rendu à hachage rapide
- **`world/block_entity/{skull,beehive,spawner,ender_chest,pending_loot}.rs`** :
  les cartes globales indexées par position (`animations` des têtes de
  dragon/piglin, `hives` des ruches, `client_spins` des générateurs,
  `lid_table` des coffres de l'End, `pending` du butin en attente) passent de
  `HashMap` SipHash par défaut à `ChunkHasher` (`PosMap` pour les clés tuple,
  `HivesMap` pour la clé `feature::Pos`) — mêmes entrées, même comportement,
  hachage déterministe sans SipHash sur les consultations par tick/frame.
  Benchmark reproductible existant :
  `bench_carte_travail_tick_hachage` ; suites `world::block_entity::` ciblées.

### Gameplay/rendu : baguette de débogage (`DebugStickItem`)
- **`world/block/registry.rs`** : nouveaux helpers fidèles `block_properties`,
  `relative_block_property` (`Util.findNextInIterable`/`findPreviousInIterable`,
  sélection de la première propriété suivante ou de la dernière précédente
  quand aucune n'est choisie) et `cycle_state_property` (`BlockState.cycle` :
  rotation de la valeur dans l'ordre `blocks.json`/`getPossibleValues`, booléen
  `true`/`false`, énumérations et entiers croissants).
- **`minecraft_data/item_meta.rs`** : `DebugProperty` (compound bloc →
  propriété) porté par `ItemMeta::debug_properties` et
  `debug_property`/`set_debug_property`, sérialisé/relu sans perte et préservé
  par la meule ; `is_empty`/`to_nbt_preserving` cohérents.
- **`app/gameplay.rs`** : `DebugStickItem.handleInteraction` porté —
  clic gauche (`canAttackBlock`) sélectionne la propriété suivante/précédente
  dans l'action bar (`item.minecraft.debug_stick.select`) et bloque toujours la
  casse du bloc ; clic droit (`useOn`, après PASS du bloc) fait tourner la
  propriété sélectionnée ou la première (`item.minecraft.debug_stick.update`),
  en arrière si accroupi, écrit l'état sans notification de voisinage (drapeaux
  18) et remaillle ; bloc sans propriétés → message `empty` ; capacité game
  master approchée par le créatif (échelle solo sans niveau de permission,
  même règle que les blocs de commande/jigsaw).
- **`render/entity/glint.rs`** : `debug_stick` ajouté aux items toujours
  refletés (`DebugStickItem.isFoil` = vrai).
- **Tests** : `debug_property_baguette_ecrite_lue_et_preservee` (NBT,
  normalisation de clé, retrait) et
  `baguette_de_debogage_selection_cycle_et_messages_vanilla` (cycle avant/arrière,
  sélection clic gauche, bloc non cassé, refus en survie, message `empty`) ;
  suites `item_meta::tests` (37 verts), `block::registry::tests` (7 verts),
  `render::entity::glint::tests` (6 verts).

### Gameplay/UI : interactions et montabilité des wagonnets fidèles
- **`app/mobs.rs` / `app/gameplay.rs`** : `board_nearest_vehicle` ne monte plus
  que les wagonnets `Rideable` (les wagonnets coffre/entonnoir/fourneau/TNT/
  générateur/bloc de commande ne se montent pas, comme
  `Minecart.interact`/`AbstractMinecart.interact` 1.20.1) ; nouveau
  `interact_nearest_container_minecart` (`AbstractMinecartContainer.interact`/
  `MinecartChest.interact`) qui ouvre directement `ChestMenu` (27 slots) ou
  `HopperMenu` (5 slots) sans monter, avec `GameEvent.CONTAINER_OPEN` pour le
  wagonnet-coffre ; nouveau `interact_nearest_command_block_minecart`
  (`BaseCommandBlock.usedBy`, créatif/op) qui ouvre
  `MinecartCommandBlockEditScreen` (sinon PASS).
- **`app/containers.rs` / `ui/screens/command_block.rs`** :
  `open_minecart_container` extrait du menu de monture, nouvel éditeur de
  wagonnet (`open_minecart_editor` : `getPreviousY() = 150`, sans boutons de
  mode/conditional/autoexec) dont `Done` applique commande + `TrackOutput` au
  `BaseCommandBlock` du wagonnet (reset `successCount`, effacement de
  `LastOutput` si décoché).
- **Tests** : `minecart_interactions_menu_edition_et_montabilite_fideles`
  (menu coffre/entonnoir via clic droit, pas de montée, éditeur créatif
  seulement, types non montables) ; suites `app::mobs::tests` ciblées.

### Commandes : `/data entity` sur les mobs vivants
- **`command/commands.rs`** : `data_entity_access` résout un sélecteur unique
  (`EntityArgument.getEntity` : joueur ou mob vivant) ; `mob_data_nbt` expose
  le NBT `Entity.saveWithoutId` d'un mob (réutilise `mob_entity_nbt`/
  `new_mob_nbt` et complète `Fire`, `Air`, `PortalCooldown`, `Invulnerable`,
  `NoGravity`, `ActiveEffects`). `/data get entity`, `/data merge|modify|remove
  entity` et `/execute if data entity` fonctionnent sur les mobs ;
  `apply_mob_data_nbt` (`EntityDataAccessor.setData`) relit les champs communs,
  variantes/équipement/attributs/effets, position/rotation/motion, santé et
  restaure l'UUID d'origine ; le NBT brut Java du mob est mis à jour pour
  préserver les champs inconnus. Le joueur reste en lecture seule
  (`commands.data.entity.invalid`).
- **`/execute store … entity`** et **`/tellraw` `nbt` `entity`** acceptent
  désormais les mobs (même sérialiseur).
- **Tests** : `data_entity_mob_get_merge_modify_remove_et_joueur_refuse`
  (lecture complète, `if data`, merge/modify/remove, source storage, refus
  joueur, sélecteur multiple, tellraw nbt mob) ; suites `data_` (46 verts) et
  `tellraw` (1 vert).

### Gameplay/audio : usure et sons d'enclume fidèles (`AnvilMenu.onTake` / `AnvilBlock.damage`)
- **`container/anvil.rs`** : constantes/transitions Vanilla
  `ANVIL_DEGRADE_CHANCE` (0,12), `AnvilDamage` et `damage_anvil`
  (`anvil` → `chipped_anvil` → `damaged_anvil` → détruit, `NotAnvil` sinon).
- **`app/containers.rs`** : à la prise effective d'un résultat d'enclume
  (`finish_container_action`), hors créatif, tirage de 12 % ; en cas d'usure
  le bloc est remplacé en conservant `facing` ou détruit en air (puis
  remaillage demandé), et le son de niveau 1030 (`block.anvil.use`) ou 1029
  (`block.anvil.destroy`) est joué au centre du bloc, comme
  `LevelRenderer` 1.20.1.
- **`audio/footsteps.rs`** : nouveaux `SoundEvent::AnvilUse`,
  `SoundEvent::AnvilDestroy` et `SoundEvent::AnvilLand` (réservé au futur
  câblage de la chute ; volume 1,0 / 1,0 / 0,3, pitch 0,9..1,0, fichiers
  `random/anvil_use`, `random/anvil_break`, `random/anvil_land`).
- **Tests** : `usure_de_l_enclume_et_transitions_vanilla`,
  `enclume_s_use_et_se_detruit_a_la_prise_hors_creatif` (usure en chaîne avec
  `facing` conservé, destruction, absence d'usure en créatif) ; suites
  `container::anvil::tests` (14 verts), `audio::footsteps::tests` (29 verts)
  et `audio::` (87 verts).

### Gameplay : enclume fidèle (`AnvilMenu.createResult` / `onTake`)
- **`container/anvil.rs`** : réécriture de `compute` selon `AnvilMenu.java`
  1.20.1 :
  · application d'un **livre enchanté** sur tout item (compatibilité
    `canEnchant` sauf créatif/livre, choix du niveau, plafond, coût de rareté
    `/2` pour un livre, coût d'incompatibilité +1 par conflit, refus si aucun
    enchantement n'est applicable) ;
  · fusion des enchantements à coût exact `poids × nouveau niveau` (et
    `i = 40` si pile > 1), durabilité combinée `+12 %` avec coût `+2` ;
  · réparation avec matériau : boucle Vanilla consommant plusieurs
    exemplaires (`repairItemCountCost`), couverture complète des outils
    (`TieredItem`), armures (`ArmorMaterial`), élytre et bouclier ;
  · renommage : retrait d'un nom personnalisé sur champ vide, refus au-delà
    de 50 caractères, coût d'un renommage seul plafonné à 39 et pénalité
    `RepairCost` non augmentée ; `AnvilState::take` vide la gauche et ne
    consomme à droite que les matériaux utilisés, en préservant les autres
    champs `ItemMeta` du résultat (`display_color`, carte, etc.).
- **Tests** : `livre_enchanté_applique_ses_enchantements_avec_cout_divise`,
  `livre_enchanté_incompatibilités_et_penalites`,
  `renommage_seul_est_plafonne_a_39_et_vide_retire_le_nom`,
  `take_laisse_les_materiaux_non_consumes_et_preserve_les_champs_meta` ;
  mise à jour des coûts Vanilla (`combining_same_items…`,
  `anvil_repair_rename_combine_and_cost`) ; suites `container::anvil::tests`
  (13 verts), tests `anvil` (25 verts) et
  `minecraft_data::item_meta::tests` (36 verts).

### Gameplay/NBT : livres enchantés `StoredEnchantments` fidèles
- **`minecraft_data/item_meta.rs`** : `ItemMeta::from_nbt` lit désormais
  `StoredEnchantments` (livres enchantés) en plus d'`Enchantments`, avec la
  même liste unifiée côté moteur ; un livre importé de Java conserve donc ses
  enchantements (affichage, enchantements, enclume).
  `write_to_nbt` conserve la clé `StoredEnchantments` déjà présente dans le
  tag (livre importé) au lieu de la réécrire en `Enchantments`, et vide les
  deux clés quand la liste est vidée. Nouvelle API
  `write_to_nbt_for_item`/`to_nbt_for_item` (`EnchantedBookItem` →
  `StoredEnchantments`, autres items → `Enchantments`), utilisée par
  l'export Java (`app::java_import::write_item_meta`), les piles de troc
  (`trades::item_stack_to_nbt_with_meta`) et les `BlockEntityTag.Items` /
  `RecordItem` imbriqués (`..`).
- **Tests** : `livre_enchanté_stored_enchantments_lu_ecrit_et_preserve`
  (lecture, conservation de la clé, forçage par type d'item, effacement) ;
  `write_item_meta_livre_enchanté_stored_enchantments` (export Java livre vs
  épée) ; suite `minecraft_data::item_meta::tests` (36 verts) et
  `minecraft_data::trades::tests` (24 verts).

### Gameplay hurleurs sculk : `WardenSpawnTracker` par joueur et commande dédiée
- **`world/block_entity/sculk_shrieker.rs`** : le tracker d'avertissement
  (`ticks_since_last_warning`, `warning_level`, `cooldown_ticks`, cooldown
  200 ticks, décroissance après 12000 ticks) n'est plus porté par chaque
  hurleur mais par le joueur local (`World::warden_tracker`), comme
  `ServerPlayer.getWardenSpawnTracker()` en 1.20.1 : plusieurs hurleurs
  partagent désormais le même niveau (1 → 2 → 3 → 4), le même cooldown et
  invoquent le Warden ensemble. `tryWarn` vérifie le joueur vivant non
  spectateur publié par l'app (`World::warden_player_position`/`alive`/
  `spectator`) et `hasNearbyWarden` ; `tick_world` avance le tracker **une
  fois par tick du monde** (et non une fois par hurleur). Le block entity
  persiste uniquement `warning_level` + `shrieking_ticks` (les anciennes clés
  natives sont ignorées à la lecture).
- **Persistance/import-export** : `player.json` (`PlayerSave::
  warden_spawn_tracker`), NBT Java `warden_spawn_tracker`
  (`WardenSpawnTracker.CODEC` ; `PlayerEdit::warden_spawn_tracker` dans
  `tools/mc-anvil`) avec aller-retour testé ; le `World` reste la source
  d'état unique côté simulation (`App` la synchronise au chargement/save).
- **Commande** `/warden_spawn_tracker clear | set <warning_level 0..4>`
  (`WardenSpawnTrackerCommand`) : messages Vanilla, bornes Brigadier et
  synchronisation immédiate avec le `World`.
- **Tests** : `deux_hurleurs_partagent_le_tracker_du_joueur`,
  `try_warn_exige_un_joueur_vivant_non_spectateur`,
  `tick_world_avance_le_tracker_une_fois_par_tick`,
  `warden_tracker_nbt_java_aller_retour`,
  `warden_spawn_tracker_clear_set_et_bornes`,
  `warden_spawn_tracker_java_import_export`,
  `patch_player_warden_spawn_tracker_tag`, cycle `player.json` et suite
  `world::block_entity::sculk_shrieker::tests` (18 verts).

### Moteur/gameplay : `InhabitedTime` des chunks et difficulté locale fidèle
- **`world/chunk.rs` / `world/tick.rs`** : ajout du champ
  `Chunk::inhabited_time` (`ChunkAccess.get/set/incrementInhabitedTime`,
  importé via `set_java_data` depuis le NBT Java `InhabitedTime`). À chaque
  tick du monde, `ServerChunkCache.tickChunks` est reproduit : +1 pour chaque
  chunk chargé dont le centre est à moins de 128 blocs du joueur
  (`ChunkMap.playerIsCloseEnoughForSpawning`, spectateurs exclus). Accès
  `World::inhabited_time_at` / `set_inhabited_time_at` ; export Anvil
  `InhabitedTime` réel au lieu de 0.
- **Difficulté locale (`DifficultyInstance`)** : `World::tick` incrémente
  l'`InhabitedTime`, consommé par la taille des slimes, l'armure/armes/
  enchantements des zombies et squelettes, les effets d'araignée
  (`entity::spawn::finalize_natural_spawn`), `PatrolSpawner`,
  `PhantomSpawner`, les pièges à squelettes/éclairs (`app::mobs`) et la ligne
  F3 de difficulté locale (`app::gui`), au lieu de `inhabited_time = 0`.
- **Stabilité/stack** : `LocalPlayerState` et les tampons de tick par chunk
  sont encadrés (`Box`) dans `World` (`TickScratch`) pour ne pas gonfler les
  frames de pile des tests ; le test multi-cas
  `traite_vache_mooshroom_et_bol` encadre ses `App` (`Box`) afin de rester
  sous la pile par défaut des threads de test (2 Mio).
- **Tests** : `inhabited_time_incremente_les_chunks_proches_du_joueur`,
  `inhabited_time_java_import_export` ; suites `world::tick::tests` (24
  verts, 4 ignorés), `world::custom_spawners::tests` (5 verts),
  `entity::spawn::tests` (37 verts) et
  `app::mobs::tests::traite_vache_mooshroom_et_bol`.

### Moteur block entities : index par type dense et cartes de tick à hachage rapide
- **`world/block_entity/mod.rs`** : le registre remplace son
  `HashMap<BlockEntityKind, PosSet>` par un vecteur dense indexé par
  `BlockEntityKind::index()`/`from_index()` (`COUNT` = 27) ; `insert`,
  `remove`, `forget_kind`, `positions_of` et `tick_filtered` n'ont plus de
  hachage SipHash sur le type et parcourent les types dans un ordre
  déterministe. La carte `entries`/`versions` de la copie hors verrou de
  `tick_filtered` (reconstruite à chaque tick) passe en `PosMap` (`ChunkHasher`)
  ainsi que les cartes de voisinage de `BlockEntity::tick*` et de
  `hopper::HopperState::tick*` (`neighbors: &mut PosMap<BlockEntity>`).
- **Mesure reproductible** (`#[ignore]`) :
  `bench_carte_travail_tick_hachage` (200 000 recherches sur 64 positions) :
  **SipHash 3,30 ms → ChunkHasher 0,93 ms (×3,54)**.
- **Tests** : `index_dense_des_types_et_positions` (aller-retour
  `index`/`from_index`, noms uniques, changement de type et retrait) ; suites
  `world::block_entity::tests` (46 verts, 7 ignorés),
  `world::block_entity::hopper::tests` (25 verts) et
  `app::shulker_ender_tests::shulker_hopper_et_distributeur`.

### Moteur rendu/mesher : caches de variantes/modèles et lots d'entités sans hachage SipHash
- **`world/mesher/models.rs`** : `VARIANTS` (clé `(bloc, état)`), `MODELS`
  (nom de modèle) et le cache worker `THREAD_VARIANTS` passent en tables à
  `ChunkHasher` (`VariantMap`/`ModelMap`), consultées pour chaque bloc non
  cubique maillé et chaque variante d'état résolue.
- **`render/entity/mod.rs`** : les index `lookup_opaque`/`lookup_atlas` de
  `EntityBatchScratch` (chemin `String` par couche, à chaque frame) passent en
  `FastStringMap` ; `batch_entity_layers` regroupe les couches par texture
  avec une recherche linéaire sur les lots uniques (1 à 4 par entité) au lieu
  d'un `HashMap` SipHash avec deux clones de `String` par couche.
- **Mesures reproductibles** (`#[ignore]`) :
  · `bench_cache_variantes_hachage_rapide` (200 000 recherches sur 64 clés) :
    **SipHash 2,29 ms → ChunkHasher 0,77 ms (×2,96)** ;
  · `bench_groupement_couches_entites` (300 couches / 12 textures) :
    **SipHash 0,070 ms → linéaire 0,049 ms (×1,45)**.
- **Tests** : `caches_modeles_hachage_rapide_equivalents`,
  `groupement_couches_entites_ordre_et_contenu` ; suites
  `world::mesher::models::` (25 verts, 3 ignorés) et
  `render::entity::tests` (27 verts, 2 ignorés).

### Moteur worldgen/features : caches de biomes, feuillages et templates à hachage rapide
- **`world/gen/feature/mod.rs`** : `WorldGenRegion::biome_cache` (clé
  `(qx, qy, qz)`, relue à chaque `BiomeFilter` et à chaque pose de feature)
  passe en `PosMap` (`ChunkHasher`) ; les tables `global_index`, `placed_all`,
  `configured_all` et les caches du `ConfiguredLoader` (`cache`,
  `placed_cache`) ainsi que `feature_index` passent en `FastStringMap`
  (`ChunkHasher`).
- **`world/gen/feature/tree.rs`** : les ensembles de positions du feuillage
  (`leaf_set`) et les deux ensembles du BFS `updateLeaves` (`shape`,
  `scheduled`) passent en `PosSet` à `ChunkHasher` — consultés pour chaque
  feuille et chaque pas de propagation de distance d'un arbre.
- **`world/gen/structure/template.rs`** : le dépôt des templates
  (`template_repository`, lu à chaque placement de pièce) et la file des block
  entities de structure (`pending_block_entities`, clé
  `(dimension, graine, position)`) passent en tables à `ChunkHasher`.
- **Mesure reproductible** (`#[ignore]`) :
  `bench_biome_quart_cache_hachage` (200 000 recherches sur 64 clés) :
  **SipHash 3,29 ms → ChunkHasher 0,88 ms (×3,76)**.
- **Tests** : `caches_hachage_rapide_equivalents` ; suites
  `world::gen::feature::` (8 verts, 1 ignoré) et
  `world::gen::structure::template::` (11 verts).

### Moteur worldgen/structures : caches chauds des générateurs et structures à hachage rapide
- **`world/gen/chunk_gen.rs`** : `structure_flags`, `fixed_biomes`,
  `world_presets`, `gradient_randoms`, le cache des starts
  (`structure_cache`) et celui des templates NBT (`templates`) passent de
  SipHash par défaut à `ChunkHasher` (`BuildHasherDefault`) ; leurs clés
  (dimension/graine, `(set, chunk)`, nom de règle/template) sont consultées à
  chaque génération de chunk et de structure.
- **`world/gen/mod.rs`** : cache thread-local `WORLDGEN` des générateurs
  (`WorldGenKey` → `Rc<OverworldGenerator>`) en `ChunkHasher`.
- **`world/gen/noise_chunk.rs`** : cache `PreliminarySurface`
  (`(x, z)` quart → hauteur préliminaire) en `ChunkHasher`.
- **`world/gen/structure/manager.rs`** : cache des hauteurs de structures
  (`(HeightmapKind, x, z)`, consulté des centaines de fois par pièce pour les
  mineshafts et décorations) en `ChunkHasher`.
- **`world/gen/structure/mod.rs`**, **`world/gen/structure/jigsaw.rs`**,
  **`world/gen/biome.rs`** : caches des rings de stronghold, pools/templates/
  boîtes jigsaw et index des biomes par clé en `ChunkHasher`.
- **Mesure reproductible** (`#[ignore]`) :
  `bench_structure_height_cache_hachage` (200 000 recherches sur 64 clés) :
  **SipHash 3,23 ms → ChunkHasher 0,89 ms (×3,65)**.
- **Tests** : `village_start_expose_centre_et_villageois`,
  `cell_cache_indexing_matches_java`,
  `interpolator_corners_match_raw_router_bit_for_bit`,
  `fixed_biome_source_matches_vanilla_overrides`, suites
  `world::gen::structure::jigsaw::tests` (2 verts) et
  `world::gen::tests_presets::` (4 verts).

### Moteur worldgen/météo : caches de colonnes de biomes, précipitations et hauteurs à hachage rapide
- **`world/gen/chunk_gen.rs`** : la table partagée `biome_column_cache`
  (clé `(Dimension, graine, WorldPreset, source, quart_x, quart_z)`), relue
  par chaque colonne de la région 3×3 des neuf passes de décoration, passe de
  SipHash par défaut à `ChunkHasher` (`BuildHasherDefault`) sans changer le
  contenu des colonnes ni l'isolation par graine/preset/dimension.
- **`render/weather.rs`** : `precip_cache` et `height_cache` (clé `(x, z)`,
  consultées pour chaque colonne de pluie/neige à chaque reconstruction) et
  **`render/overlay.rs`** : `head_block_cache` (`bloc → icône de particule`
  du rendu dans la tête) passent en `ChunkHasher`.
- **Mesure reproductible** (`#[ignore]`) :
  `bench_biome_column_cache_hachage` (200 000 recherches sur 64 clés) :
  **SipHash 6,40 ms → ChunkHasher 2,29 ms (×2,79)**.
- **Tests** : `biome_column_cache_is_isolated_per_seed_and_dimension`,
  `biome_caches_are_isolated_per_world_preset` et suites
  `world::gen::tests_presets::` (4 verts), `render::weather::tests` (20 verts,
  1 ignoré), `world::gen::tests_golden::biome_column_cache*`.

### Moteur rendu : caches d'icônes d'items et de transforms d'équipement en TLS direct-mapped
- **`render/item_atlas.rs`** : `icon_model` (icône isométrique d'un bloc,
  résolue pour chaque case GUI/hotbar) et `item_icon_layers` (couches
  `layer0..layer4` teintées) gagnent un cache thread-local direct-mapped
  (64/128 créneaux, mélange multiplicatif 32 bits) devant le cache global,
  lui-même passé en `ChunkHasher` ; les succès négatifs (modèle plat) sont
  mémorisés dans le TLS comme dans le global, et l'`Arc` est cloné hors de tout
  verrou.
- **`render/entity/equipment.rs`** : `item_hand_transforms` (transforms
  `thirdperson_*`, appelés par bras et par entité à chaque frame) passe en TLS
  direct-mapped 64 créneaux + table globale `ChunkHasher` ;
  `item_model_display_transform` n'alloue plus de clé `(String, String, bool)`
  par appel grâce à un TLS 128 créneaux qui compare le modèle par chaîne
  empruntée et le contexte par identifiant compact (`thirdperson`/`firstperson`/
  `fixed`), avec repli sur la table globale à hachage rapide.
- **Mesures reproductibles** (`#[ignore]`, 200 000 recherches cyclées sur
  16 items) :
  · `bench_caches_icones_items_tls` : icônes de blocs **5,99 ms → 2,93 ms
    (×2,04)**, couches d'items **4,99 ms → 2,04 ms (×2,44)** ;
  · `bench_caches_transforms_items_tls` : transforms de main **3,89 ms →
    2,57 ms (×1,51)**, transforms `display` avec allocation de clé **14,80 ms
    → 3,72 ms (×3,98)**.
- **Tests** : `caches_tls_icones_et_couches_identiques`,
  `caches_tls_transforms_items_et_mains` ; suites `render::item_atlas::` (25
  verts, 1 ignoré) et `render::entity::equipment::` (18 verts, 1 ignoré).

### Gameplay : œufs de spawn nommés et interaction avec les générateurs
- **`app/gameplay.rs`** : `use_spawn_egg` reproduit `SpawnEggItem.useOnBlock`
  sur deux points manquants :
  · clic sur un bloc `spawner` : `SpawnerBlockEntity.setEntityId` remplace
    l'entité générée via `spawner::set_entity` (entité du block entity
    persistée), émet `GameEvent.BLOCK_CHANGE` et consomme l'œuf sans créer de
    mob (branche Vanilla sans test `instabuild`) ;
  · `EntityType.appendCustomNameConfig` : le nom personnalisé de l'œuf
    (`display.Name`, `ItemMeta::custom_name`) est appliqué au mob après
    `finalizeSpawn` via `Mob::set_custom_name` (règle `Johnny` du vindicator
    comprise). Le relâchement d'un seau de mob utilise aussi
    `Mob::set_custom_name` plutôt qu'une écriture directe du champ.
- **Écart documenté** dans l'en-tête de `use_spawn_egg` : `getType(tag)` /
  `EntityTag.id` (surtype d'œuf) et `updateCustomEntityTag(EntityTag)` ne
  sont pas modélisés (`ItemMeta` ne conserve pas l'`EntityTag` brut d'un œuf).
- **Tests** : `oeuf_de_spawn_nom_et_spawner` (nom personnalisé, `Johnny`,
  remplacement d'entité de spawner, consommation, aucun mob créé) ; suites
  `oeuf_de_spawn*` (2 verts), `world::block_entity::spawner::` (11 verts) et
  `seau_de_mob*` (2 verts).

### Moteur rendu : tables de textures, glyphes et caches d'items à hachage rapide
- **`render/atlas_dynamic.rs`** : nouveaux alias `FastStringMap<V>`, `UvMap`
  et `AtlasEntryMap` (`HashMap` à `ChunkHasher`, style FxHash) ; les entrées de
  l'atlas dynamique (`entries`), l'atlas de textures du mesher
  (`world/mesher/atlas.rs`), les régions du GUI (`GuiRenderer::regions`), les
  régions d'overlay (`OverlayRenderer::regions`), le cache de bind groups
  d'entités (`Renderer::entity_texture_cache`) et les tables UV des block
  entities/décorations (`render/block_entity.rs`,
  `render/entity/decoration.rs`) quittent le SipHash par défaut, consulté par
  nom à chaque frame.
- **`render/gui/text.rs`** : la table des glyphes de la police bitmap
  (`GlyphMap`, `char → FontGlyph`) passe en `ChunkHasher` ; lookup par
  caractère au rendu du texte GUI/panneaux.
- **`render/models.rs`** : `item_faces` et `icon_faces` ajoutent un cache
  thread-local direct-mapped (64/128 créneaux) devant le cache global
  (désormais à hachage rapide), supprimant verrou et hachage par item rendu.
- **Mesure reproductible** (`#[ignore]`) :
  `bench_caches_faces_items_tls` (200 000 recherches cyclées sur 16 blocs,
  verrou global + SipHash contre TLS) : **5,80 ms → 2,92 ms (×1,99)**.
- **Tests** : `caches_tls_faces_items_et_icones_identiques` (même `Arc`,
  évictions TLS et teintes distinctes) ; suites `render::` (852 verts,
  10 ignorés) et `world::mesher::` (84 verts, 9 ignorés).

### Moteur teintes : cache des colonnes natives à hachage rapide et surcharges vides
- **`world/mesher/biome_color.rs`** : le cache global des colonnes natives
  (`seed, wx, wz, y, radius`) passe de SipHash par défaut à `ChunkHasher`
  (`NativeColumnMap`) ; il est relu pour chaque section maillée (24 × 256
  colonnes par chunk chargé).
- **`world/chunk.rs`** : `biome_override_local` retourne immédiatement `None`
  quand le chunk n'a aucune surcharge `/fillbiome` (cas courant), sans hacher
  une table vide.
- **Mesure reproductible** (`#[ignore]`) : `bench_native_column_cache_hachage`
  (2 000 clés puis 200 000 recherches) : **SipHash 5,37 ms → ChunkHasher
  1,87 ms (×2,87)**.
- **Tests** : suite `world::mesher::biome_color::tests` (12 verts, 2 mesures
  ignorées) et `world::chunk::tests` (14 verts, 1 mesure ignorée).

### Moteur mesher : cache thread-local des couches d'atlas
- **`world/mesher/greedy.rs`** : `register_atlas_layer` remplace son cache
  « dernière entrée » par un cache thread-local direct-mapped de 64 entrées
  (mélange multiplicatif 32 bits) : les faces alternées d'un même bloc
  (dessus/côtés/dessous) ne verrouillent plus la table globale ni ne la
  hachinent à chaque quad ; la table globale `AtlasLayerRegistry::map` passe
  en `ChunkHasher`.
- **Mesure reproductible** (`#[ignore]`) : `bench_register_atlas_layer_cache_tls`
  (200 000 appels cyclés sur 16 combinaisons bloc/face pré-enregistrées) :
  **verrou + table 4,24 ms → cache TLS 1,17 ms (×3,62)**.
- **Tests** : suite `world::mesher::greedy::tests` (16 verts, 1 mesure ignorée).

### Gameplay rendu : couleurs `DyeColor` exactes, mouton `jeb_` et entités `Dinnerbone`/`Grumm`
- **`render/entity/variants.rs`** : `SheepColor::rgb` reprend les constantes
  exactes `DyeColor.getTextureDiffuseColors` 1.20.1 (colliers chat/loup,
  poisson tropical) et `SheepColor::sheep_fur_rgb`/`sheep_fur_tint` portent
  `Sheep.createSheepColor` (blanc `0.9019608`, autres `rgb × 0.75`) pour la
  couche `sheep_fur.png` ; `EntityVisualData` gagne `upside_down`,
  `upside_down_height` et `sheep_fur_tint`.
- **`render/entity/model.rs`** : `world_transform_upside_down` insère
  `LivingEntityRenderer.setupRotations` tête en bas
  (`translate(0, bbHeight + 0.1, 0) · rotateZ(180°)`) entre le lacet et
  `scale(-1,-1,1)`.
- **`render/entity/mod.rs`** : `prepare_entity` inverse tangage/lacet relatif
  de la tête et applique la transformation retournée ; la couche de laine d'un
  mouton accepte la teinte dynamique `sheep_fur_tint`.
- **`entity/mob.rs`** : `render_visuals` détecte `Dinnerbone`/`Grumm` (codes
  `§` retirés comme `ChatFormatting.stripFormatting`) avec la hauteur de
  collision `getBbHeight` ; `render_visuals_at` calcule la teinte arc-en-ciel
  du mouton `jeb_` non tondu (`tickCount / 25 + getId()`, interpolation sur
  25 ticks, comme `SheepFurLayer`).
- **Tests** : `couleurs_dye_exactes_et_toison_mouton`,
  `entite_retournee_dinnerbone_et_grumm`,
  `noms_speciaux_dinnerbone_grumm_et_jeb_mouton` et mises à jour des tests de
  couches de variantes.

### Gameplay créatif : variantes de peintures et de blocs de lumière portées par les items
- **`minecraft_data/item_meta.rs`** : nouveaux champs `painting_variant`
  (`EntityTag.variant`, nom court) et `block_state_level`
  (`BlockStateTag.level`, 0..14 ; 15 par défaut omis comme
  `LightBlock.setLightOnStack`), lus/écrits en NBT (`from_nbt` /
  `write_to_nbt`) en préservant les sous-champs inconnus d'`EntityTag` et
  `BlockStateTag`, et conservés par la meule (`grindstone`).
- **`container/creative.rs`** : `CreativeVariant::item_meta` traduit
  `Painting(nom)` / `Light(niveau)` en `ItemMeta` ; les docs d'écart sont
  mis à jour.
- **`app/containers.rs`** : le picker créatif attache la variante au
  curseur (clic, shift-clic, clic molette) et compare les métadonnées pour
  distinguer deux piles du même item (`light:7` vs `light:0`, peintures
  entre elles) ; la poubelle vide aussi `cursor_meta`.
- **`app/gameplay.rs`** : la pose d'un `light` recopie `block_state_level`
  dans la propriété `level` de l'état ; la pose d'une peinture choisit la
  variante `EntityTag.variant` demandée (repli `kebab` si inconnue, refus si
  elle ne tient pas) au lieu d'un tirage aléatoire ; les trois chemins de
  drop d'un tableau (dégâts, support cassé, tick) conservent la variante
  dans l'item lâché (`spawn_painting_drop`).
- **Tests** : `variantes_peinture_et_lumiere_nbt_et_preservation`,
  `variantes_emettent_les_metadonnees_nbt_attendues`,
  `creative_variantes_attachent_les_metadonnees_au_curseur`,
  `variantes_creatives_posees_light_et_tableau`.

### Moteur rendu : atlas de particules à hachage rapide et cache d'UV
- **`render/particles.rs`** : `ParticleAtlas::regions` et `Renderer::item_uvs`
  passent en `FastUvMap` (`String → UV` avec `ChunkHasher`, style FxHash) ;
  `prepare` ne paie plus le SipHash par particule et par frame pour résoudre
  le sprite (`uv_at`, particules `Item`/`BlockBreak`).
- **Mesure reproductible** (`#[ignore]`) : `bench_particle_uv_map`
  (2 000 000 de recherches de sprites Vanilla) :
  **SipHash 30,19 ms → ChunkHasher 22,39 ms (×1,35)**.
- **Tests** : `chunk_hasher_bytes_stable_et_distincts` (stabilité et
  distinction du hachage d'octets des noms de textures) ; suite
  `render::particles::tests` (52 verts, 2 ignorés).

### Moteur hachage : cartes de positions du registre de block entities et du monde à hachage rapide
- **`world/world.rs`** : nouveaux alias `PosMap<V>` / `PosSet`
  (`(i32, i32, i32)` avec `ChunkHasher`, style FxHash) ; `village_starts_seen`
  passe en `ChunkSet`. Cinq cartes chaudes du monde migrent du SipHash par
  défaut : `sculk_sensors`, `sculk_shriekers`, `sculk_catalysts`,
  `end_gateways`, `fluid_update_visited`, `neighbor_removed_frosted`.
- **`world/block_entity/mod.rs`** : le registre interne (`entries`,
  `versions`, `by_kind` par type) et les tables latérales
  (`raw_item_metas`, `lock_codes`, `container_custom_names`, `owners`)
  utilisent `PosMap` / `PosSet` ; les fonctions publiques de tick conservent
  leur carte de travail en `HashMap` (aucun changement d'API).
- **`render/mod.rs`** : `upload_queued` passe en `SectionSet`.
- **`world/block_entity/sculk_*.rs`** : accesseurs `states` alignés sur
  `PosMap`.
- **Mesure reproductible** (`#[ignore]`) : `bench_pos_map_hachage_rapide`
  (insertion de 2000 positions puis 200 000 recherches/mises à jour) :
  **SipHash 8,65 ms → ChunkHasher 2,66 ms (×3,25)**.

### Moteur ticks : files de planification et de voisins à hachage rapide
- **`world/tick.rs`** : `TickScheduler::pending` (`(Pos, TickKind)`) et
  `NeighborQueue::queued` (`Pos`) passent du SipHash par défaut à
  `ChunkHasher` (style FxHash, déjà utilisé par les cartes de chunks) via
  `BuildHasherDefault`. Ces ensembles sont touchés à chaque tick planifié et
  à chaque neighbour update (`schedule`/`take_due_where_into`/
  `pop_due_where`, `push`/`pop`).
- **`world/world.rs`** : `ChunkHasher` implémente aussi `write_u16`,
  `write_i64`, `write_u64`, `write_isize` (les hachages existants de
  `ChunkKey`/`SectionKey` sont inchangés) pour hacher sans repli octet par
  octet les discriminants et entiers 64 bits des nouvelles clés.
- **Mesures reproductibles** (`#[ignore]`, machine de référence) :
  - `bench_take_due_where_into` (service de 128 ticks planifiés par round,
    20 000 rounds) : **129,71 ms → 91,93 ms** (×1,41) pour le service avec
    tampon réutilisé ;
  - nouveau `bench_neighbor_queue_hachage_rapide` (push 128 / pop 80 par
    round, 80 000 rounds) : SipHash **317,71 ms → 133,17 ms** (×2,39).
- **Tests** : suite `world::tick::tests` (22 verts, 4 mesures ignorées) et
  compilation `--profile test` verte.

### Moteur persistance : autosave périodique et indicateur HUD fidèles
- **`app/mod.rs`**, **`main.rs`**, **`app/frame.rs`** : compteur serveur
  `App::autosave_ticks` (`MinecraftServer.tickCount`) et
  `App::tick_autosave` appelé à chaque tick de jeu après `tick_world_clock`.
  Toutes les 6000 ticks (`AUTOSAVE_INTERVAL_TICKS` =
  `MinecraftServer.AUTOSAVE_INTERVAL`), `save_world` est appelé
  (`saveEverything(true, false, false)` → `saveAllChunks`) sauf si
  `/save-off` a posé `no_save` (`ServerLevel.noSave`, saut du niveau dans
  `saveAllChunks`) ou si aucun monde n'est ouvert. Le compteur et
  l'indicateur sont remis à zéro au chargement d'un monde
  (`finish_world_load`).
- **`ui/hud.rs`** : `AutosaveIndicator` (port de
  `Gui.autosaveIndicatorValue` / `lastAutosaveIndicatorValue` et
  `Gui.tickAutosaveIndicator` : lissage `Mth.lerp(0.2, valeur, cible)`),
  `alpha(frame_time)` (`floor(255 × clamp(lerp(frameTime, last, value)))`,
  seuil de dessin `> 8`), `saving_indicator_text_pos` et
  `draw_saving_indicator` (`Gui.renderSavingIndicator` : texte
  `menu.savingLevel` blanc avec ombre en bas à droite à
  `(screenWidth − largeur − 10, screenHeight − 15)` GUI px).
- **`app/gui.rs`** : dessin de l'indicateur en fin de `Gui.render` dans
  l'état `Playing`, conditionné à l'option `showAutosaveIndicator`
  (`Opt::ShowAutosave`, défaut ON) avec `frame_time` = fraction de tick.
  Écart documenté : sauvegarde synchrone dans le tick, l'état `saving` est
  donc maintenu le temps du tick d'indicateur pour que le texte apparaisse
  (le serveur intégré Java sauvegarde sur un autre thread).
- **`command/commands.rs`** : commentaire `/save-off` aligné (l'autosave
  périodique existe désormais et respecte `no_save`).
- **Tests** : `indicateur_autosave_lissage_alpha_et_position` (lissage,
  interpolation d'alpha, seuil, géométrie, reset) et
  `autosave_periodique_respecte_no_save_et_indicateur` (pas d'écriture à
  5999 ticks, écriture à 6000, montée 0,2 puis décroissance, `no_save`,
  absence de monde) ; suites `app::session::tests` (43 + 1 ignoré) et
  `ui::hud` (60) vertes.

### Gameplay conteneurs : `CustomName` (`copy_name`) persisté, affiché et exporté
- **`world/block_entity/mod.rs`** : table latérale `container_custom_names`
  par position (`container_custom_name`, `store_container_custom_name`,
  `clear_container_custom_name`, `clear_all_container_custom_names`) pour les
  conteneurs `Copy` de `BaseContainerBlockEntity` (coffre/coffre piégé,
  tonneau, entonnoir, fourneau/fumoir/haut fourneau, distributeur/goutteur,
  balise) et l'alambic ; vidée par `forget`, `forget_many`, `clear_registry`,
  `drop_at_with_meta` et au rechargement ; exportée en
  `SavedBlockEntity.extra["custom_name"]` (`export_all`) et restaurée par
  `import_all` (y compris les alambics).
- **`world/block_entity/structure.rs`** + **`world/gen/structure/template.rs`** :
  `block_entity_to_nbt`/`block_entity_from_nbt` écrivent/relisent
  `CustomName` (composant JSON 1.20) pour ces conteneurs (`/data`, templates
  de structure) ; `brewing_stand_to_anvil` l'écrit aussi et le chargement
  d'un template restaure le nom latéral de l'alambic.
- **`app/java_import.rs`** + **`world/java_block_entities.rs`** :
  `JavaBeKind::container_custom_name`/`is_side_nameable_container` ;
  l'import Java range le `CustomName` décodé dans la table latérale et
  l'export le réécrit dans le compound Anvil (`write_container_lock` et
  `brewing_stand_nbt`), y compris pour un coffre à butin non ouvert.
- **`container/mod.rs`**, **`container/stations.rs`**, **`ui/container.rs`** :
  `Container::custom_title` alimenté par `container_custom_name` dans les
  constructeurs de coffre, tonneau, fourneau, entonnoir, distributeur,
  alambic et balise ; `container_title` le préfère au titre par défaut
  (`BaseContainerBlockEntity.getName`).
- **`app/gameplay.rs`** + **`world/block_entity/explosion.rs`** : `copy_name`
  à la casse — le nom du bloc est capturé avant `drop_contents` puis posé sur
  l'item du conteneur lâché (le contenu séparé ne l'hérite pas) ; la casse
  par explosion attache aussi le nom latéral à l'item du bloc.
- **Tests** : `nom_personnalise_conteneur_persistance_et_structure`,
  `nom_personnalise_conteneur_titre_et_casse`,
  `custom_name_conteneurs_java_import_export`,
  `casse_coffre_nomme_conserve_copy_name` ; suites
  `world::block_entity::tests` (45), `app::containers::tests` (103),
  `world::java_block_entities::tests` (13),
  `world::block_entity::structure::tests` (20) et
  `world::block_entity::explosion::tests` (11) vertes.

### Moteur mesher : UV d'atlas mémoïsées par face et offset de plante par bloc
- **`world/block_model.rs`** : `ModelFace::cached_uv` (`OnceLock<UvRect>`)
  mémorise l'UV résolue dans l'atlas global au premier maillage réussi ; un
  échec (atlas absent) n'est pas mémoïsé pour laisser un test/chargement
  ultérieur installer l'atlas. Les faces d'un même `ResolvedModel` (partagé
  par `Arc` entre blocs/variantes) ne refont plus de hachage
  `HashMap<String, UvRect>` par face et par bloc.
- **`world/mesher/models.rs`** : `emit_model_part` calcule le nom de bloc et
  `plant_offset` (`Mth.getSeed`, `OffsetType`) **une fois par bloc** au lieu
  d'une fois par boîte/face ; lecture de l'UV mémoïsée par `ModelFace`.
- **Mesure reproductible** : `bench_emission_modeles_non_cubiques`
  (`#[ignore]`) maille une section de 2048 blocs non cubiques (escaliers,
  clôtures, vitres, torches, dalles, murs, herbe, porte) :
  `cargo test --bin minecraft_rs --profile test bench_emission_modeles_non_cubiques -- --ignored --nocapture`
  → **2,036 ms/section** (49 152 sommets) sur la machine de référence.
- **Tests** : suites `world::mesher::models::tests` (24), `world::block_model`
  (16), `render::destroy` (9) vertes.

### Gameplay entités : axolotl au seau, chat `all_black`, hoglin, lapin, panique
- **`entity/breeding.rs`** :
  - `Axolotl.usePlayerItem` : nourrir un axolotl (adulte en love ou bébé) avec
    un `tropical_fish_bucket` remplace la pile tenue par un `water_bucket`
    (quantité 1, créatif compris) au lieu de la décrémenter ;
  - `Hoglin.mobInteract` / `Hoglin.getBreedOffspring` : un hoglin nourri et
    tout petit hoglin naissent `PersistenceRequired` ;
  - `Rabbit.getBreedOffspring` : le tirage de variante du biome
    (`getRandomRabbitVariant`, `nextInt(100)`) est désormais consommé à chaque
    naissance via `resolve_breeding_with_biomes`, et le 1/20 garde la variante
    du biome du parent initiateur (au lieu du repli parent A) ;
  - `interact_with_item` et `resolve_breeding` conservent leur signature
    (repli biome ordinaire / appelant sans monde).
- **`render/entity/variants.rs`** : ajout de `CatVariant::AllBlack` (11 robes,
  `all_black.png`, NBT `minecraft:all_black`) ; `ALL` et sérialisation
  Java/JSON suivent automatiquement.
- **`app/mobs.rs`** :
  - `CatSpawner` : `FULL_MOON_SPAWNS` = `all_black` (pleine lune > 0,9),
    `DEFAULT_SPAWNS` = 10 robes (`black` inclus, hors `all_black`), hutte de
    sorcière force `all_black` + persistance ;
  - `finalize_structure_mob` (`Cat.finalizeSpawn` des templates jigsaw) :
    10 robes par défaut, et `CATS_SPAWN_AS_BLACK` (`is_in_swamp_hut`) force
    `all_black` + `setPersistenceRequired()` ;
  - reproduction : le biome est lu au bloc du parent initiateur (verrou monde
    non bloquant, repli biome ordinaire en cas de contention).
- **`entity/mob.rs`** :
  - `Mob::is_freezing` (`(isInPowderSnow || wasInPowderSnow) && canFreeze`) et
    prédicat commun `should_animal_panic` (`lastHurtByMob || isFreezing ||
    isOnFire`) ;
  - `Goal::Panic` : `shouldPanic` étendu (gel + feu ; Panda gel/feu uniquement,
    Fox jamais en défense) et `lookForWater` fidèle (recherche Manhattan
    `BlockPos.findClosestMatch(origin, 5, 1, ...)`, carré 2×2 pour
    `AnimalPanic` quand `ceil(bbWidth) == 2`, cible `atBottomCenterOf`) ;
  - branches `AnimalPanic` des cerveaux (Allay, Goat, Sniffer, Camel, Frog) :
    même prédicat gel/feu et fuite vers l'eau si en feu.
- **Tests** : `axolotl_seau_poisson_tropical_devient_seau_d_eau`,
  `hoglin_nourri_et_petit_deviennent_persistants`,
  `lapin_reproduction_variante_du_biome`, `chat_all_black_hutte_de_sorciere`,
  `panique_gel_feu_et_recherche_d_eau` ; suites `entity::breeding` (38),
  `entity::mob` ciblées, `world::java_entity` (57) et variantes vertes.

### Moteur météo : invalidation localisée des colonnes de pluie/neige
- **`world/world.rs`** : journal borné `edit_log` (`EDIT_LOG_CAPACITY = 4096`)
  des dernières éditions `(révision, x, z)` et
  `World::edits_in_rect_since(since_rev, min_x, max_x, min_z, max_z)` :
  détecte si une édition depuis la dernière synchronisation touche un
  rectangle, avec repli conservateur (`true`) quand le journal a débordé ou
  ne remonte plus jusqu'à la révision demandée.
- **`render/weather.rs`** : la reconstruction des colonnes de pluie/neige ne
  dépend plus du compteur global d'éditions (toute édition dans le monde
  forçait la reconstruction des 441 colonnes) ; `edits_affect_rain_columns`
  limite l'invalidation à la boîte des colonnes visibles (rayon `RAIN_RADIUS`,
  bornes incluses) et la révision est acquittée même quand l'édition est hors
  zone.
- **Tests** : `editions_hors_zone_meteo_n_invalident_pas_les_colonnes`
  (édition lointaine ignorée, édition/de-struction dans la boîte, bord inclus,
  débordement du journal) ; suite `render::weather` (20 tests + 1 ignoré)
  verte.

### Moteur LOD : capacité GPU accrue et workers adaptatifs
- **`render/lod_render.rs`** : `MAX_LOD_COLUMNS` passe de 8 192 à 32 768
  (buffer d'origines 512 Kio) : la capacité couvre désormais les colonnes hors
  zone pleine résolution jusqu'à un rayon de 90 chunks (181² − 33² = 31 672),
  soit toute la bande stride 2 et une large part de la bande stride 4 des
  réglages par défaut (auparavant plafonné vers le rayon 47).
- **`world/lod_worker.rs`** : nouveau `default_lod_workers()` dimensionné au
  parallélisme matériel (`available_parallelism`, borné 2..=8 comme les
  workers de streaming) ; `DistantLodWorkers` est créé avec ce nombre au lieu
  de 2 fixes. Le budget de constructions par frame et le plafond de tâches en
  vol restent inchangés (mémoire et temps bornés).
- **Tests** : `capacite_lod_couvre_le_rayon_utile_et_buffer_origines`,
  `workers_lod_par_defaut_adaptes_au_parallelisme` ; suites `lod` (39 tests)
  vertes.

### Gameplay : gel (`TicksFrozen`) persisté et ralentissement fidèle
- **`saves.rs`** : `SavedMob.ticks_frozen` (`TicksFrozen`, sérialisé seulement
  si > 0, compatibilité anciens fichiers) capturé par `from_mob` et restauré
  borné 0..=140 par `to_mob`.
- **`world/java_entity.rs`** : `apply_entity_base_nbt` lit `TicksFrozen`
  (`Entity.readAdditionalSaveData` : `setTicksFrozen(getInt(...))`, borné) ;
  `mob_entity_nbt` écrit `TicksFrozen` (Int) seulement s'il est > 0 et retire
  la clé à 0 (`Entity.saveWithoutId`).
- **`app/java_import.rs`** : `apply_java_player` restaure `TicksFrozen` du
  joueur Java sur `player_health.breath` (clé commune `Entity`, 0 si absente).
- **`entity/mob.rs`** : `Mob::tick_freeze` recalcule le modificateur
  transitoire `frost_speed_modifier` (`LivingEntity.tryAddFrost` :
  `-0,05 × percentFrozen`, seulement si le bloc sous les pieds n'est pas de
  l'air, `getBlockStateOnLegacy` à `floor(x)`, `floor(y - 0,2)`, `floor(z)`),
  consommé par `movement_speed` ; écart documenté : `mainSupportingBlockPos`
  non suivi (même approximation que le joueur).
- **Tests** : `ticks_frozen_java_import_export`,
  `gel_des_mobs_poudreuse_ralentissement_et_immunites` (assertion du
  modificateur transitoire), `saved_mob_persistance_etendue` ; suites
  `world::java_entity::tests` (57) et `saves::tests` (63) vertes.


### Moteur LOD : extraction asynchrone des colonnes de chunks chargés
- **`world/lod_worker.rs`** : `LodJob` porte une source `LodJobSource`
  (`Worldgen` ou `Loaded(Arc<Mutex<Chunk>>)`), les deux partageant la même
  file priorisée et le même pool de workers ; `LodJobResult::loaded` distingue
  le résultat. Un worker verrouille brièvement le chunk chargé et produit
  `build_column_lod_for_dimension_seed` (même mesh que l'ancien calcul
  synchrone). `World::build_lod_column` reste l'enveloppe synchrone.
- **`render/lod_render.rs`** : le balayage des chunks chargés ne construit
  plus les meshes sur le thread principal : il soumet des tâches
  `Loaded` (priorité Chebyshev, plafond `DEFAULT_MAX_LOD_IN_FLIGHT`), suit
  `pending_loaded`, annule/évince comme les tâches lointaines, valide
  (chunk toujours chargé, révision et stride inchangés) puis téléverse au
  budget `LOD_BUILDS_PER_FRAME` ; un résultat libère un créneau et relance
  le balayage des candidats restants.
- **Tests** :
  `workers_produisent_le_meme_mesh_pour_un_chunk_charge` (worker vs
  synchrone, `loaded == true`) ; suites `world::lod_worker` (7),
  `render::lod_render` (8) et `world::lod::` (15) vertes.


### Correctif import Java : `CustomName` des wagonnets préservé
- **`world/java_entity.rs`** : `minecart_entity_nbt` ne supprime plus
  `CustomName` sur les wagonnets non-`CommandBlock` : `CustomName` est un champ
  commun d'`Entity` (`Entity.saveWithoutId`), pas une donnée de
  `BaseCommandBlock` ; seules les clés propres au bloc de commande
  (`Command`, `SuccessCount`, `TrackOutput`, `LastOutput`,
  `UpdateLastExecution`, `LastExecution`) sont retirées.
- **Tests** : `vehicule_importe_preserve_sans_retrait` repasse (le test
  `replace_states_from_slice_equivaut_a_from_states`, flaky en parrallèle,
  repasse seul).

### Commandes : `/raid`, `/save-all` / `/save-off` / `/save-on`, `/teammsg`
- **`world/raid.rs`** :
  - `RaidManager::nearby_raid` / `nearby_raid_mut` : `Raids.getNearbyRaid`
    (raid actif le plus proche à moins de 96 blocs, distance 3D au carré
    `< VALID_RAID_RADIUS_SQR`), en plus de la recherche exacte `raid_at` ;
  - `Raid::bad_omen_level` / `set_bad_omen_level` / `max_bad_omen_level` /
    `total_raiders_alive` / `health_of_living_raiders` / `total_health` ;
    `total_health` cumule les PV maximaux des raiders à chaque vague.
- **`command/commands.rs`** :
  - `/raid start <omenlvl>|stop|check|sound <type>|spawnleader|setomen
    <level>|glow` (`RaidCommand`) : vérifications Vanilla (spectateur,
    `disableRaids`, dimension Overworld, raid déjà actif à moins de 96 blocs,
    niveau maximal 5), messages exacts, `Glowing` 1000 ticks amp. 1 sur les
    raiders du raid, pillard capitaine à bannière funeste invoqué par
    `spawnleader`, `event.raid.horn` pour `sound "local"` ;
  - `/save-all [flush]`, `/save-off`, `/save-on` (`SaveAllCommand` /
    `SaveOffCommand` / `SaveOnCommand`) : messages Vanilla, sauvegarde
    synchrone immédiate via `App::save_world`, bascule `App::no_save` ;
  - `/teammsg <message>` et alias `/tm` (`TeamMsgCommand`) :
    `chat.type.team.sent` si le joueur appartient à une équipe, sinon
    `commands.teammsg.failed.noteam`.
- **`main.rs` / `app/mod.rs` / `app/mobs.rs`** : champ `App::no_save`
  (`ServerLevel.noSave`), accès `pub(crate)` à `village_center_near` et
  `equip_ominous_banner` (réexport `equip_ominous_banner_on_mob`).
- **Écarts documentés** : santé des raiders dans `/raid check` fondée sur les
  PV maximaux des raiders listés (les dégâts des entités mobiles ne sont pas
  synchronisés dans l'état pur du raid) ; `/raid start 0` refusé (un raid à
  niveau 0 ne démarre pas) ; centre du village via `village_center_near`
  (approximation POI existante) ; `/save-all flush` identique à `/save-all`
  (écriture synchrone, pas de file disque) ; pas encore de sauvegarde
  automatique périodique côté moteur (`no_save` conservé comme état de
  référence) ; `/teammsg` mono-joueur (seul le joueur local reçoit).
- **Tests** : `commande_raid_et_cycle_complet`,
  `commandes_sauvegarde_save_all_off_on`, `commande_teammsg_et_alias_tm`,
  `raid_proche_dans_96_blocs` ; filtre `command::commands` et `command` verts.

### Rendu : ornementations d'armure (`HumanoidArmorLayer.renderTrim`)
- **`render/entity/equipment.rs`** : `TrimMaterial` (10 matériaux Vanilla) et
  `ArmorTrimSpec` (`ItemMeta.trim` → motif + matériau, 16 motifs de
  `TrimPatterns`), suffixes de palette `*_darker` sur armure du même matériau
  (`ArmorTrim.getColorPaletteSuffix`), chemin de texture synthétique
  `trims/models/armor/<motif>[_leggings]_<palette>.png` ; `ArmorPiece` porte
  `trim`, `ArmorPiece::from_stack_with_meta` lit `ItemMeta.trim` et
  `ArmorLayer::trim_texture_path` expose la couche supplémentaire (même
  géométrie que la pièce, teinte blanche) émise après la base par les couches
  d'équipement des entités et du joueur (`render/models.rs`).
- **`render/entity/texture.rs`** : portage de `PalettedPermutations`
  (`apply_palette_permutation` : permutation RGB + multiplication d'alpha,
  pixels transparents inchangés) et composition à la demande des textures
  d'ornementation depuis `trims/models/armor/*` et `color_palettes/*` ;
  `parse_trim_texture_path` reconnaît les chemins synthétiques ; repli
  transparent si masque/palette absents.
- **`app/frame.rs`** : l'aperçu du joueur passe par
  `ArmorPiece::from_stack_with_meta`, propageant teinte, reflet et
  ornementation depuis la métadonnée de pile.
- **Écarts documentés** : les armor stands ne conservent pas `ItemMeta` par
  pièce dans leur équipement (pas d'ornementation rendue sur les stands) ;
  les icônes 2D d'inventaire n'ajoutent pas l'overlay de trim.
- **Tests** : `ornementation_armure_couche_et_palette`,
  `permutation_palette_ornementation`, `chemins_textures_ornementation` ;
  suites `render::entity::equipment` (17) et `render::entity::texture` (4)
  vertes.

### Moteur rendu / particules : arrêt sur collision fidèle et flocons de poudreuse
- **`render/particles.rs`** :
  - `Particle` porte `on_ground` et `stopped_by_collision` : `particle_move`
    reproduit `Particle.move` (`if (!stoppedByCollision)`), pose
    `stoppedByCollision` quand `|dy avant| >= 1e-5` et `|dy après| < 1e-5`,
    et la particule reste ensuite figée (`onGround` conservé) au lieu de
    re-sonder la gravité à chaque tick ;
  - nouveau `ParticleSystem::spawn_powder_snow_snowflake(x, block_y, z)` :
    `PowderSnowBlock.entityInside` côté client — tirage `nextBoolean()` puis
    `SNOWFLAKE` à `(x, block_y + 1, z)`, vitesse horizontale
    `randomBetween(-1, 1) × 0.083333336`, `yd = 0.05`, sur le flux visuel
    `ambient_rng` (sans perturber le RNG de jeu).
- **`app/gameplay.rs` / `app/mobs.rs`** : émission des flocons pour le joueur
  (cellules de poudreuse exactes de l'AABB, déplacement `prev_position` →
  `position`) et pour les mobs en mouvement dans la poudreuse (hauteur de
  bloc approchée par `floor(position.y)`, écart documenté).
- **Écarts documentés** : pour les mobs, la hauteur de cellule émise est
  approchée par `floor(position.y)` (les cellules scannées ne sont pas
  conservées hors du tick) ; le flux RNG visuel est séparé du `RandomSource`
  de niveau, comme les autres émetteurs de ce module.
- **Tests** : `flocon_de_poudreuse_emis_selon_le_tirage` et extension
  `particule_collision_sol_has_physics_et_speed_up` (`stoppedByCollision`
  fige la position) ; `ticks_dedies_bulle_courant_et_cerisier` repasse seul
  (liaison de monde globale partagée entre tests parallèles).


### Audio / chutes : sons de chute du joueur et son du bloc d'atterrissage
- **`audio/sound_type.rs`** : `BlockAction::Fall` (`SoundType.getFallSound`),
  `fall_group()` (exceptions Vanilla `lily_pad` → `block.big_dripleaf`, `crop`/
  `sweet_berry_bush` → `block.grass`, `nether_wart` → `block.stone`,
  `small_amethyst_bud` → `block.amethyst_cluster`) et `fall_files()` (fichiers
  `*.fall` de `sounds.json` 1.20.1 : pas par défaut, fongus muet, lianes
  pleureuses `roots/break*`, ambre sans `step13`).
- **`audio/footsteps.rs` / `audio/mod.rs`** : `BlockAction::Fall` résolu avec
  volume `getVolume() × 0,5` et pitch `getPitch() × 0,75` (`fall_volume`/
  `fall_pitch`, `SoundSource.BLOCKS`) ; nouveaux événements
  `SoundEvent::PlayerBigFall` (`entity.player.big_fall`, `damage/fallbig`) et
  `SoundEvent::PlayerSmallFall` (`entity.player.small_fall`,
  `damage/fallsmall`, volume 1 / pitch 1).
- **`app/gameplay.rs`** : `LivingEntity.causeFallDamage` pour le joueur — son
  `big_fall` si dégâts > 4, sinon `small_fall`, puis `playBlockFallSound` du
  bloc d'atterrissage avant l'application des dégâts.
- **`entity/mob.rs` / `app/mobs.rs`** : `Mob::cause_fall_damage` prend l'id du
  bloc d'atterrissage et émet `pending_block_fall_sounds`
  (`playBlockFallSound`, silencieux si `Silent`/air), consommé par l'app en
  `SoundEvent::Block(ty, BlockAction::Fall)` ; suppression de l'écart
  documenté sur `playBlockFallSound`.
- **Écarts documentés** : les passagers d'une monture ne reçoivent toujours
  pas les dégâts de chute du véhicule ; les chutes dans l'eau/vol plané gardent
  leur chemin existant.
- **Tests** : `son_de_chute_des_types_de_bloc`, `sons_de_chute_du_joueur`,
  assertion bloc d'atterrissage dans
  `chute_des_mobs_degats_immunites_et_blocs_d_atterrissage` ; filtre `chute`
  (22 tests) vert.


### Gameplay / IA : recherche d'items au sol du renard (`FoxSearchForItemsGoal`)
- **`entity/ai/mod.rs` / `entity/ai/tables.rs`** : portage de
  `Fox.FoxSearchForItemsGoal` (Fox.java:1141-1179, priorité 11 dans la table
  `FOX`, drapeau MOVE, sans `requiresUpdateEveryTick`) :
  - `Goal::FoxSearchForItems` : `canUse` main vide, sans cible ni dernier
    attaquant, `Fox.canMove()`, tirage `nextInt(reducedTickDelay(10)) == 0`
    (1/5) et item autorisé à ≤ 8 blocs ; `canContinueToUse` retombe sur
    `canUse()` comme Vanilla (tirage rejoué au cleanup) ;
  - `start`/`tick` naviguent vers le premier item autorisé à 1,2× vitesse ;
  - `ai::assign_fox_context` (appelé par `app::mobs::update_mobs` avant les
    ticks) fournit la position du premier `ItemEntity` sans délai de
    ramassage et vivant dont l'AABB coupe celle du renard gonflée de 8 blocs.
- **Écarts documentés** : la liste d'items est un instantané par tick capturé
  avant la boucle des mobs (le tick d'un mob ne voit pas les items) ; le
  ramassage au contact reste `app::mobs::fox_pickup_items` (`Mob.aiStep`).
- **Tests** : `assign_fox_context_choisit_le_premier_item_autorise`,
  `renard_cherche_et_rejoint_un_item_au_sol` ; filtre `renard` (16 tests) et
  `fox` (6 tests) verts.


### Gameplay / bossbars : persistance des barres personnalisées et `CustomBossEvents` Java
- **`world/bossbar.rs`** : portage de `CustomBossEvent.save`/`load` et
  `CustomBossEvents.save`/`load` :
  - `CustomBossBar` porte les drapeaux Vanilla `darken_screen`,
    `play_boss_music` et `create_world_fog` (défauts `false`, exposés dans
    `BossBarState`/HUD) ;
  - `CustomBossBars::write_anvil_tag` / `from_anvil_tag` sérialisent et relisent
    le compound `Data.CustomBossEvents` (`Name`, `Visible`, `Value`, `Max`,
    `Color`, `Overlay`, `DarkenScreen`, `PlayBossMusic`, `CreateWorldFog`,
    `Players` en UUID `IntArray`) ; helpers `uuid_to_string` /
    `parse_uuid_string` (format canonique `8-4-4-4-12`).
- **Persistance** :
  - `level.json` natif : nouveau champ rétrocompatible `custom_bossbars`
    (`SavedBossBar`, absent = liste vide) ; `App::save_world` capture l'état du
    `World` et `finish_world_load`/`finish_portal_load` le restaurent (les
    portails inter-dimensions conservent les barres) ;
  - monde Java : `saves::parse_java_save` lit `Data.CustomBossEvents` (affiché
    et restauré au chargement) ; le chargement remappe l'UUID Java du joueur
    local vers son pseudo et ignore les UUID distants (écart documenté) ;
  - export Java : `java_level_edit` écrit `Data.CustomBossEvents` via
    `bossbar::write_anvil_tag` (UUID du joueur local depuis
    `java_player_source`, UUID déjà présents conservés) ; `mc-anvil` gagne le
    champ `LevelEdit::custom_boss_events` (`patch_level` écrit le compound).
- **Écarts documentés** : destinataires limités au joueur local (pas de liste
  de joueurs distants) ; les pseudos sans UUID Java connu ne sont pas exportés
  dans `Players` ; aucune commande `/bossbar` pour les drapeaux
  `DarkenScreen`/`PlayBossMusic`/`CreateWorldFog` (non exposés par Vanilla).
- **Tests** : `persistance_nbt_custom_boss_events_et_uuid`,
  `saved_bossbars_json_et_remap_uuid_local`,
  `save_world_persiste_les_bossbars_personnalisees`,
  `java_level_edit_exporte_les_custom_boss_events` ; `mc-anvil` (44 + 9 + 1)
  et filtres `bossbar` (10) verts.

### Gameplay / véhicules : wagonnets générateur et bloc de commande
- **`world/vehicle.rs`** : portage de `MinecartSpawner` et
  `MinecartCommandBlock` (Minecraft Java 1.20.1) :
  - `Minecart::spawner` porte un `BaseSpawner` (`SpawnerState`) ; l'application
    le ticke sur la position bloc du wagonnet (`BaseSpawner.serverTick`, même
    validation `noCollision`/`maxNearbyEntities` et `delay()` 200..800 que les
    spawners de bloc, portée joueur 16 blocs, gel hors portée) ;
  - `Minecart::command_block` porte un `BaseCommandBlock`
    (`CommandBlockData`) ; sur rail activateur alimenté,
    `activateMinecart`/`performCommand` déclenche l'exécution après un
    cooldown de 4 ticks (`tickCount - lastActivated >= 4`), refuse une
    commande déjà exécutée au même tick (`lastExecution`), gère le cas
    spécial `Searge` et remet `successCount` à 0 ;
  - les commandes partent dans `World::pending_commands`
    (`CommandSource::MinecartCommandBlock(id)`), sont exécutées hors verrou
    comme celles des blocs de commande et le retour met à jour
    `successCount`/`lastSuccess`/`executions`/`lastOutput` du wagonnet (retour
    `chat.type.admin` et `commandBlockOutput`/`sendCommandFeedback` comme les
    blocs).
- **`world/block_entity/spawner.rs`** : helpers NBT `from_anvil_tag` /
  `write_anvil_tag` partagés (`BaseSpawner.load`/`save` pour `mob_spawner` et
  `MinecartSpawner` : `Delay`, `MinSpawnDelay`, `MaxSpawnDelay`, `SpawnCount`,
  `MaxNearbyEntities`, `RequiredPlayerRange`, `SpawnRange`, `SpawnData`,
  `SpawnPotentials`).
- **`world/command_block.rs`** : helpers `write_base_command_nbt` /
  `read_base_command_nbt` (`BaseCommandBlock.save`/`load`), réutilisés par les
  blocs et le wagonnet de bloc de commande.
- **Persistance et import/export Java** : `SavedMinecart` persiste l'état
  `BaseSpawner` (`spawner`) et `BaseCommandBlock` (`command_block`) en JSON
  natif rétrocompatible ; `minecart_from_java` / `minecart_entity_nbt`
  importent et réexportent les mêmes champs NBT (`SpawnData`,
  `SpawnPotentials`, `Command`, `SuccessCount`, `CustomName`, `TrackOutput`,
  `LastOutput`, `UpdateLastExecution`, `LastExecution`), champs inconnus
  préservés.
- **Écarts documentés** : écran d'édition du wagonnet de bloc de commande non
  câblé côté UI ; `SpawnData` personnalisé approché par `MobKind` ; rotation
  cliente de l'entité affichée du `SpawnerRenderer` non portée pour le
  wagonnet ; `onlyOpCanSetNbt` non vérifié.
- **Tests** : `minecart_command_block_cooldown_et_activation`,
  `minecart_spawner_et_command_block_initialises_par_type`,
  `minecart_command_block_execute_sur_rail_activateur`,
  `minecart_spawner_genere_des_mobs_et_respecte_la_portee`,
  `saved_minecart_spawner_et_command_block_roundtrip`,
  `wagonnet_spawner_et_command_block_nbt_aller_retour` ; suite `minecart`
  (30 tests) verte.

### Moteur IA : navigation aquatique 3D (`WaterBoundPathNavigation` / `SwimNodeEvaluator`)
- **`entity/pathfinding.rs`** : portage de `WaterBoundPathNavigation` et
  `SwimNodeEvaluator` (Minecraft Java 1.20.1) :
  - `SwimAccess` classe chaque cellule dans la boîte d'entité
    `floor(bb+1)` comme Java (`WATER` si fluide eau/waterloggé, `BREACH` pour
    l'air sans fluide au-dessus d'eau, `BLOCKED` sinon) ;
  - `find_swim_path` / `find_swim_path_with` / `find_swim_path_budget` : A*
    aquatique avec `costMalus = max(0, malus)` + 8 si fluide vide
    (`BREACH` = 4 + 8), 6 cardinaux dans l'ordre Java (`DOWN, UP, NORTH,
    SOUTH, WEST, EAST`) puis 4 diagonales horizontales (`N+E, E+S, S+W, W+N`)
    conditionnées aux deux cardinaux acceptés, heuristique euclidienne ×1,5,
    `walkedDistance < 48`, budgets 256 puis 1024 (documentés) ;
  - `PathNavigation` gagne `water_bound` / `allow_breaching` :
    `canUpdatePath` = `allow_breaching` ou position dans un liquide,
    `getStart` = `floor(pos.y + 0.5)`, suivi 3D avec
    `maxDistanceToWaypoint` (`bbWidth > 0.75 ? bbWidth/2 : 0.75 - bbWidth/2`)
    et `|dy| < 1`, sans saut, pas borné à la distance du nœud pour éviter le
    dépassement ;
  - **câblage** : poissons (cod, saumon, poisson tropical, poisson-globe),
    têtard, calmars et poulpes luisants, dauphin (`allow_breaching`), gardien
    et gardien ancien utilisent la navigation aquatique ; `ai/behaviors.rs`
    valide les cibles de nage/fuite par `find_swim_path_budget` ;
    `Mob::apply_physics` consomme la composante verticale du chemin en eau.
  - **Écarts documentés** : tags d'eau via `fluid_of_state_or_waterlogged`,
    `canMoveDirectly` (coupe de coin) non utilisé par le suivi moteur,
    budgets fixes au lieu de `followRange × 16`, contrôles de déplacement
    aquatiques spécifiques (`FishMoveControl`, `GuardianMoveControl`,
    `SmoothSwimmingMoveControl`…) toujours approchés par la physique générique.
- **Tests** : `swim_evaluateur_classe_eau_breach_et_bloc`,
  `swim_chemin_3d_contourne_et_change_de_profondeur`,
  `swim_voisins_ordre_et_diagonales_conditionnees`,
  `path_navigation_water_bound_suit_le_chemin_3d` ; banc reproductible
  ignoré `swim_pathfinding_bench` (**~0,55 ms/recherche** sur 120 requêtes ×
  4 trajets, 1650 nœuds cumulés) ; suites `entity::pathfinding` (27 + 3
  ignorés), `entity::mob::tests` (274), `entity::ai` (33 + 1 ignoré) vertes.

### Gameplay / butin : cartes d'exploration des coffres d'épave et ruines
- **`minecraft_data/loot.rs`** : fonction `exploration_map`
  (`ExplorationMapFunction`) portée : transforme `minecraft:map` en
  `filled_map` avec `ItemMeta::map_id` quand le contexte fournit un résolveur
  (`LootContext::with_exploration_map`, câblé par l'ouverture des conteneurs) ;
  paramètres `decoration`, `zoom`, `search_radius`, `skip_existing_chunks`
  transmis exactement (`red_x`, zoom 1 des tables `shipwreck_map`/`underwater_ruin`).
  Écart documenté : pas de `Decorations`/`display.MapColor` sur l'item (la
  décoration est appliquée directement aux `MapItemSavedData`), destination
  `#minecraft:on_treasure_maps` (`buried_treasure`) uniquement.
- **`world/map.rs`** : recherche générique
  `find_nearest_mapped_structure` (partagée avec les cartes de cartographe),
  `create_exploration_map` (`MapItem.create` au zoom demandé + aperçu de biomes
  + décoration `+`), `MapDecorationType::by_name`.
- **`app/containers.rs`** : ouverture des coffres, tonneaux, boîtes de shulker
  et distributeurs/goutteurs fournit le résolveur (graine/dimension du monde,
  origine au bloc) via `unpack_loot_with_luck_at_resolved`.
- **Tests** : `exploration_map_transforme_la_carte_et_transmet_les_parametres`,
  `exploration_map_sans_resolveur_laisse_la_carte_vierge`,
  `world::map::tests::carte_d_exploration_trouve_un_tresor_enterre` ;
  suites `loot` (23), `world::map::tests` (26 + 1 ignoré) et
  `app::containers::tests` (102) vertes.

### Gameplay / butin : fonctions Vanilla complètes et métadonnées des conteneurs
- **`minecraft_data/loot.rs`** :
  - conditions portées par les **fonctions** (`LootItemConditionalFunction`,
    `conditions` du JSON) évaluées avant exécution : `set_count` de bougie
    selon `candles`, verrue du Nether à maturité (`age == 3`), `furnace_smelt`
    conditionné par `entity_properties flags.is_on_fire` (nouveau contexte
    `LootContext::with_entity_on_fire`, permissif si absent) ;
  - nouvelles fonctions : `limit_count` (`IntRange` min/max/plafond, melon ≤ 9
    et glowstone ≤ 4 même avec Fortune III), `set_name` (composant texte résolu
    dans la langue active), `furnace_smelt` (recette `smelting` 1.20.1,
    `copyWithCount`), `set_stew_effect` (effet tiré + durée × 20 sauf instantané),
    `set_instrument` (`#minecraft:regular_goat_horns`/`screaming_goat_horns`/
    `goat_horns`) ;
  - nouvelle fonction publique `fill_slots_drops` : répartit `LootDrop` dans les
    slots en conservant `ItemMeta` (pas de fusion d'une pile à métadonnées).
  - **Écarts documentés** : `set_nbt`, `copy_name`, `copy_nbt`, `copy_state`,
    `set_contents`, `exploration_map`, `set_attributes`, `set_banner_pattern`,
    `set_enchantments`, `set_lore`, `set_container_loot_table` restent ignorés.
- **Conteneurs** (`world/block_entity/{chest,barrel,shulker_box,dispenser}.rs`,
  `world/block_entity/{mod,explosion}.rs`, `app/containers.rs`) :
  - `unpack_loot_with_luck_at(Some(pos), …)` tire les tables avec
    `with_meta_functions()` et écrit les `ItemMeta` (enchantements, nom,
    potion, ragoût, instrument, fumage…) dans la table latérale du block
    entity ; utilisé par l'ouverture des coffres (clé canonique), tonneaux,
    boîtes de shulker, distributeurs/goutteurs, explosions, casse et
    `take_shulker_box_drop_meta` ;
  - `BlockEntity::drain_with_meta` / `drop_at_with_meta` : la casse et les
    explosions conservent les métadonnées NBT des piles de tous les conteneurs
    (y compris les fioles d'alambic et le livre d'un bureau de lecture) ; les
    slots masqués d'un coffre simple ne tombent toujours pas ; `drop_at` reste
    le wrapper historique `Vec<ItemStack>`.
- **Tests** : 6 nouveaux tests `minecraft_data::loot::tests` (conditions de
  fonction bougie/verrue, `limit_count`, `set_name`, `set_stew_effect`,
  `set_instrument`, `furnace_smelt`), test
  `world::block_entity::tests::butin_et_casse_conservent_les_metadonnees_des_piles` ;
  suites `loot` (21), `app::containers::tests` (102), `world::block_entity::`
  (350 + 5 ignorés) et `cargo check` verts.

### Moteur pathfinding : `FlyNodeEvaluator` 3D et `FlyingPathNavigation` complète
- **`entity/pathfinding.rs`** : portage de `FlyNodeEvaluator`, `BlockPathTypes`
  et du `PathFinder` volant (Minecraft 1.20.1) :
  - `BlockPathType` (25 variantes) avec la table de malus Vanilla exacte
    (`BLOCKED -1`, `WATER 8`, `DANGER_FIRE 8`, `DAMAGE_FIRE 16`, …) ;
  - classification des cellules (`getBlockPathTypeRaw` : air, trappes/
    nénuphar/grande fougère, poudreuse, cactus/baies, miel, cacao,
    rosier/flèche, lave, blocs en feu, portes bois/fer ouvertes/fermées,
    rails, feuilles, clôtures/murets/portails fermés ; tags approchés par
    noms Prismarine documentés), ajustement au-dessus d'un sol
    (`OPEN → WALKABLE`), `checkNeighbourBlocks` (danger feu/autre, bord d'eau,
    dégâts prudents), agrégation de la boîte d'entité
    `floor(bb+1)` × 3 dimensions (FENCE prioritaire, pire malus, boîte de
    largeur 1), `evaluateBlockPathType` (`canPassDoors = true`) ;
  - A* 3D à **26 voisins** dans l'ordre exact du Java (6 cardinaux, 12 arêtes
    conditionnées aux cardinaux, 8 coins conditionnés aux voisins
    précédents), `costMalus = max(0, malus) + 1` si `WALKABLE`, distance
    euclidienne, `h × 1.5` (départ sans le facteur), `walkedDistance < 48`,
    budgets `MAX_FLY_EXPLORED_NODES` (512) / `_RETRY` (2048), tampons
    `NodeMap` et liste de voisins réutilisés par thread ;
  - `FlyingPathNavigation` : ligne de vol libre conservée comme raccourci
    exact (`can_reach_direction`), sinon recherche 3D puis suivi des nœuds
    (`getEntityPosAtNode`, `maxDistanceToWaypoint = bbWidth > 0.75 ?
    bbWidth/2 : 0.75 − bbWidth/2`, `|dy| < 1`), arrêt si introuvable/épuisé ;
  - surcharges de malus par espèce : perroquet `DANGER_FIRE`/`DAMAGE_FIRE`/
    `COCOA = -1` (`Parrot` constructeur) ;
  - **Écarts documentés** : tags approchés par noms, pas de candidats de
    départ aléatoires, hauteur minimale `0`, raccourci de ligne directe.
- **Mesure reproductible** (`fly_pathfinding_bench`, ignoré, 4 requêtes × 30
  tours autour d'un mur x=10..11, y=300..308) : **~1,07 ms/recherche**
  (2190 nœuds cumulés, varies 0,89–1,07 ms selon charge).
- **Tests** : `fly_block_path_types_malus_vanilla`,
  `fly_classification_des_cellules_et_boite_d_entite`,
  `fly_path_3d_diagonales_et_obstacle`,
  `flying_path_navigation_suit_le_chemin_3d` ; test existant
  `ligne_de_vol_libre_et_flying_path_navigation` mis à jour (contournement
  du mur + cible scellée). Suite `entity::pathfinding` (23 + 2 ignorés),
  `entity::mob::tests` (274) et `cargo check` verts.

### Gameplay / moteur : règles de jeu restantes câblées
- **Conversion des fluides en source** (`world/fluid/sim.rs`, `world/world.rs`,
  `app/frame.rs`) : `FluidKind::can_convert_to_source_with` lit
  `World::water_source_conversion` / `World::lava_source_conversion`,
  synchronisés depuis `waterSourceConversion` / `lavaSourceConversion`
  (`WaterFluid`/`LavaFluid.canConvertToSource`) : désactiver l'eau empêche les
  sources infinies d'eau, activer la lave autorise les sources infinies de lave.
- **`doLimitedCrafting`** (`container/mod.rs`, `minecraft_data/recipes.rs`,
  `app/*`) : `match_any_crafting_ref` retourne la `RecipeRef` trouvée ; en
  `doLimitedCrafting=true`, `Container::refresh` (`ResultContainer.
  setRecipeUsed`) masque le résultat des recettes façonnées/sans forme non
  débloquées dans le livre ; les recettes spéciales (`CustomRecipe`) restent
  autorisées. Règle publiée au thread local par `install_container`,
  `App::frame` et `/gamerule` (rafraîchit la fenêtre ouverte).
- **`sendCommandFeedback` / `commandBlockOutput`** (`command/dispatcher.rs`,
  `command/commands.rs`, `app/frame.rs`) : `Context::system_feedback` sépare
  les `sendSystemMessage` directs (`/say`, `/me`, `/msg`, `/tellraw`) des
  retours `sendSuccess` ; `sendCommandFeedback=false` filtre ces derniers (et
  pas les erreurs). Les blocs de commande exécutent via `run_command_outcome`,
  écrivent `last_output` seulement si `sendCommandFeedback` et `trackOutput`,
  et publient la ligne admin dans le chat local si `commandBlockOutput` et
  `sendCommandFeedback` (catégorie grise, préfixe `[<nom>: …]`).
- **`doImmediateRespawn`** (`app/mod.rs`) : `check_player_death` enchaîne
  directement `respawn_player` sans écran de mort quand la règle est active.
- **Tests** : `world::fluid::sim::tests::regles_conversion_source_eau_et_lave`,
  `container::tests::limited_crafting_bloque_les_recettes_non_debloquees`,
  `app::tests::do_immediate_respawn_saute_ecran_de_mort`,
  `command::commands::attribute_command_tests::send_command_feedback_et_command_block_output`.

### Gameplay worldgen/croissance : pousse de bambou (`BambooSaplingBlock`)
- **`world/block/growth.rs`** : `bamboo_sapling` ajouté aux blocs à random tick
  (`candidate_blocks`) et à `BambooSaplingBlock.canSurvive` (`#bamboo_plantable_on`) ;
  nouveau plan pur `bamboo_sapling_plan` : `nextInt(3) == 0` (tirage consommé
  en premier), case au-dessus vide et lumière brute ≥ 9 → pose de
  `bamboo[leaves=small]` au-dessus (`BambooSaplingBlock.growBamboo`), la
  pousse restant en place.
- **`world/gen/shape_update.rs` (`bush_update_shape`)** : `updateShape` de la
  pousse → air si le support n'est plus `#bamboo_plantable_on`, et conversion
  en `bamboo` par défaut quand le voisin du dessus (`dir == UP`) est un
  `bamboo` (conversion appliquée au passage de voisinage après la pousse et
  aux bords de volume worldgen).
- **Tests** : `world::block::growth::tests::pousse_de_bambou_conditions_et_pousse_au_dessus`,
  `world::gen::shape_update::tests::pousse_de_bambou_convertie_par_un_bambou_au_dessus`.

### Gameplay : cirage manuel au miel et taille des citrouilles aux cisailles
- **`world/block/copper.rs`** : table publique `waxed_block_for` =
  `HoneycombItem.WAXABLES` (16 blocs de cuivre 1.20.1 → variantes `waxed_*`).
- **`app/gameplay.rs` (`try_use_tool_on_block`)** :
  - **miel** (`HoneycombItem.useOn`) : clic droit sur un bloc de cuivre non
    ciré → état ciré en conservant toutes les propriétés communes
    (`withPropertiesOf`), `ITEM_USED_ON_BLOCK` avant consommation, `shrink(1)`
    **même en créatif** (aucun test `instabuild` dans le Java),
    `GameEvent.BLOCK_CHANGE`, son `item.honeycomb.wax_on` (catégorie Blocks),
    statistique `ITEM_USED`, re-maillage ; `PASS` sans consommation sur un bloc
    déjà ciré ou non ciréable ;
  - **cisailles sur citrouille** (`PumpkinBlock.use`) : `carved_pumpkin[facing]`
    avec la face cliquée ou la direction horizontale **opposée** du joueur si
    la face est verticale, son `block.pumpkin.carve`, 4 `pumpkin_seeds` lâchées
    à `centre + direction × 0,65`, `y + 0,1`, vitesse
    `(0,05·dx + rand·0,02, 0,05, 0,05·dz + rand·0,02)` (deux tirages `rand`),
    durabilité 1 (Solidité), `GameEvent.SHEAR`, statistique `ITEM_USED`.
- **Tests** : `miel_cire_les_16_blocs_de_cuivre_et_conserve_les_proprietes`,
  `cisailles_taillent_la_citrouille_et_lachent_4_graines`,
  `world::block::copper::tests::table_waxables_couvre_les_16_blocs_de_cuivre` ;
  `world::block::copper` (10), `outils_hache_econce_decire_et_desoxyde` verts.

### Moteur rendu : snapshot des block entities invalidé uniquement par les types rendus
- **`world/block_entity/mod.rs`** : nouveau compteur `Registry::render_epoch`,
  distinct de l'`epoch` de version, et prédicat `render_visible_kind` (types
  réellement lus par `app/frame.rs` : coffre, panneau, feu de camp, générateur,
  balise, conduit, bannière, bloc de structure, crâne, pot décoré, cloche, table
  d'enchantement, boîte de shulker, bureau de lecture). Les mutations de valeur
  des fourneaux, hoppers, tonneaux, distributeurs, blocs de commande et
  capteurs sculk (cuisson/cooldown à chaque tick) ne bumpent plus que la version
  (`insert_if_changed`/`get_mut`) et n'invalident plus `snapshot_all_shared` :
  les panneaux/coffres ne sont plus clonés ni retriés à chaque tick en
  présence d'un fourneau ou d'un hopper actif. Les ajouts/retraits/changements
  de type et les mutations d'un type rendu invalident toujours le cache.
- **Écart documenté** : les valeurs des types non rendus peuvent rester celles
  du dernier instantané partagé ; `snapshot_all` reste la lecture complète
  fraîche.
- **Mesure reproductible** (`bench_snapshot_fourneau_actif`, 2 000 panneaux +
  10 fourneaux actifs, 100 itérations) : clone systématique 107,71 ms contre
  **1,63 ms (×66)** pour le cache partagé + `tick_all`, soit 0,016 ms/itération.
- **Tests** : `snapshot_partage_ignore_mutation_fourneau_mais_pas_panneau` ;
  `world::block_entity` (349 passés, 5 ignorés) verts.

### Gameplay : le Ravager détruit les feuilles et piétine les cultures (`Ravager.aiStep`, `CropBlock`/`PitcherCropBlock.entityInside`)
- **`world/block/crops.rs`** : `ravager_tramples(block)` identifie les cultures
  Vanilla 1.20.1 `CropBlock` (`wheat`, `carrots`, `potatoes`, `beetroots`,
  `torchflower_crop`) et `pitcher_crop` (PitcherCropBlock), hors tiges
  (`pumpkin_stem`/`melon_stem`) et `nether_wart`.
- **`entity/mob.rs`** :
  - `refresh_inside_blocks` collecte les cultures traversées par un Ravager
    avec `mobGriefing` dans `pending_ravager_destroy` (équivalent
    `entityInside` → `destroyBlock(pos, true, ravager)`), consommé par l'app ;
  - `ravager_horizontal_breaks(&World)` : en collision horizontale avec
    `mobGriefing`, scanne l'AABB gonflée de `0.2` et renvoie les feuilles
    (`LeavesBlock`, `leaves::is_leaves`) ainsi que le drapeau de saut
    (`jumpFromGround` si aucune feuille n'est cassée et que le Ravager est au
    sol).
- **`app/mobs.rs`** : détruit les positions (feuilles et cultures restantes)
  avec `world.set_state_world(..., AIR)`, tire le butin Vanilla via
  `resolve_block_drops_state` (PRNG `world.random_tick_rng`), pousse les
  `ItemEntity` avec `App::rng`, joue `dig_block` + particules `spawn_block_break`
  hors verrou et pose `ai.jump` pour le saut du Ravager.
- **Écart documenté** : le saut `jumpFromGround` est appliqué au déplacement du
  tick suivant (`ai.jump`), là où Java saute après `super.aiStep` dans le même
  tick (le `move` du moteur a déjà eu lieu avant le traitement de l'app).
- **Tests** : `world::block::crops::tests::ravager_detruit_les_cultures_mais_pas_les_tiges`,
  `entity::mob::tests::ravager_casse_feuilles_et_collecte_cultures`.

### Moteur worldgen : remplissage en lot, interpolateurs à la demande et aquifère sans divisions
- **`world/chunk.rs`** : nouveau `Chunk::replace_states_from_slice` (même
  table dense réutilisée par thread que `Chunk::from_states`) qui reconstruit
  palette, indices 8/16 bits, compteurs de section et `light_stale` en une
  passe ; `Chunk::set_state` ne relit plus filtre/émission de chaque état une
  fois que `light_stale` est déjà vrai (worldgen, chargement, démolitions en
  masse).
- **`world/gen/chunk_gen.rs` (`fill_from_noise`)** : les états remplis sont
  accumulés dans un tampon `thread_local` réutilisé puis écrits par
  `replace_states_from_slice` (plus de `set_state` par voxel) ; les
  interpolateurs `vein_toggle`/`vein_ridged` ne sont rafraîchis qu'aux blocs où
  `OreVeinifier` les lit réellement (plage y `-60..=50`), le contexte de
  position (`in_cell_*` + compteur d'interpolation) restant posé à chaque voxel
  par `NoiseChunk::set_block_pos` ; repli `density` sans cache dense :
  rafraîchissement explicite avant évaluation.
- **`world/gen/noise_chunk.rs`** : `set_block_pos` / `refresh_interpolators`
  (un seul passage y→x→z, mêmes `t` et mêmes opérations flottantes que
  `update_for_y/x/z` conservés pour les colonnes de hauteur).
- **`world/gen/aquifer.rs`** : divisions euclidiennes par 16 remplacées par
  des décalages arithmétiques (`>> 4`) pour les grilles X/Z (exact pour négatifs
  comme positifs), indexation `#[inline]` des fonctions chaudes.
- **Mesure reproductible** (`bench_generation_chunk`, 8 chunks graine 42 hors
  chargement du générateur, `--ignored --test-threads=1`) :
  **14,03 ms/chunk → 13,27 ms/chunk** (×1,06), digest identique (`165`).
- **Tests** : `world::gen::` (267 passés, 6 ignorés) dont
  `tests_surface::parallel_generation_matches_serial` ; nouveau
  `world::chunk::tests::replace_states_from_slice_equivaut_a_from_states`.

### Moteur : hachage rapide (`ChunkHasher`) des cartes chaudes du monde et du rendu
- **`world/world.rs`** : nouveaux alias `ChunkValueMap<V>`, `ChunkSet` et
  `SectionValueMap<V>` (table `HashMap`/`HashSet` avec
  `BuildHasherDefault<ChunkHasher>` au lieu du SipHash par défaut, comme
  `ChunkMap`/`SectionSet`). Toutes les cartes chaudes de `World` passent sur ce
  hachage : `portal_chunks`, `meshes`/`mesh_revisions`,
  `section_meshes`/`section_mesh_revisions`, `lod_revisions`,
  `meshed_sections`, `meshed_chunks`, `decorated`, `carving_masks`,
  `light_pending`, `decorate_candidates`, `decorate_in_flight`,
  `mesh_complete_chunks`, `mesh_requested_sections`,
  `village_chunks_scanned`, ainsi que `AsyncMesher::pending`, les lots de
  chargement/décoration et les ensembles `touched`/`received` de la lumière.
  `ChunkHasher` est déterministe et sans usage cryptographique.
- **Hors `World`** : `Streaming` (`in_flight`), cache LOD (`LodStore`),
  couche de rendu LOD (`LodLayer::columns`/`pending_distant`) et snapshots de
  la passerelle de l'End utilisent les mêmes alias rapides.
- **`render/draw.rs`** : `plan_chunk_sync`, `plan_chunk_sync_into` et
  `pending_upload_is_current` deviennent génériques sur le `BuildHasher` (`S:
  BuildHasher`) pour accepter `SectionValueMap` sans copie ; les tests et
  appelants existants avec `HashMap` par défaut restent compatibles.
- **Mesure reproductible** (`bench_plan_chunk_sync_4000`, 4 000 sections ×
  200 tours, `--ignored --test-threads=1`) : synchronisation à tampons
  réutilisés **0,214 ms** (SipHash) → **0,178 ms** (`ChunkHasher`), soit
  **×1,20** ; le banc compare désormais les deux hachages dans le même run.
- **Tests** : `world::world` (59), `world::light` (5), `world::streaming` (8),
  `render::draw` (41), `render::lod_render` (8), `world::lod` (21),
  `world::block_entity::end_gateway` (6) verts.

### Moteur lecture par lots : regroupement par table ouverte sans tri ni allocation
- **`world/world.rs` (`LightQueryScratch`)** : les lectures groupées
  `get_light_world_batch_into` (particules, entités, météo, rendu par frame) et
  `block_state_light_world_batch_into` (block entities) remplacent le tri
  `O(n log n)` du tampon thread-local par une **table ouverte** réutilisée
  `(cx, cz) → groupe` avec groupes à tampons recyclés. Un seul verrou par chunk
  touché, ordre de sortie identique (index d'origine), aucune allocation entre
  appels ; les positions hors bornes/chunks absents gardent leurs valeurs par
  défaut (`FULL_SKY` / `(BLOCK_AIR, 0, FULL_SKY)`).
- **Correction du banc ignoré `bench_be_lookup_batch`** (`app/frame.rs`) : il
  mesurait la variante allouante `block_state_light_world_batch` (et échouait
  sur son assertion quand l'allocation annulait le gain) ; il mesure désormais
  le chemin réel `block_state_light_world_batch_into` avec tampon réutilisé.
- **Mesures reproductibles** (même machine, `--ignored --test-threads=1`) :
  - `bench_be_lookup_batch` (2048 lectures) : unitaire 0,026 ms, groupé
    **0,015 ms (×1,7)** — avant : 0,028 vs 0,029 ms (assertion en échec) ;
  - `bench_block_state_light_batch_into` (5000 × 64 lectures) : réutilisé
    **4,735 ms** contre 10,260 ms avant (×2,17) ; alloué 4,843 ms contre
    14,395 ms (×2,97) ;
  - `bench_light_world_batch` (2048 positions × 200) : **2,20 ms** contre
    3,46 ms avant (×1,57 ; ×3,29 face à l'ancien `HashMap+Vec`).
- **Tests** : `get_light_world_batch_equivaut_get_light_world`,
  `block_state_light_world_batch_into_equivaut_et_reutilise`,
  `bloc_etat_lumiere_groupe_equivaut_aux_accesseurs` verts.

### Gameplay / moteur d'apparition : `LocalMobCapCalculator` et formule exacte des plafonds
- **`entity/spawn.rs`** : portage de `NaturalSpawner.SpawnState` et
  `LocalMobCapCalculator` (1.20.1) :
  - plafond global exact `maxInstancesPerChunk × spawnableChunkCount / 289`
    (`MAGIC_NUMBER`, `NATURAL_SPAWN_CHUNK_COUNT` = 289 pour un joueur unique via
    `FixedPlayerDistanceChunkTracker(8)`) ;
  - plafond **local par joueur** : compteurs par catégorie des mobs dont le
    chunk est à moins de 128 blocs du joueur (`ChunkMap.euclideanDistanceSquared`
    sur le centre `(cx·16+8, cz·16+8) < 16384`), incrémentés à chaque apparition
    (`afterSpawn` → `addMob`) ; un chunk sans joueur proche refuse l'apparition ;
  - `category_counts` et `LocalMobCapCalculator::new` **excluent** les mobs
    persistants et `requires_custom_persistence()` (`NaturalSpawner.createState`) ;
    `SpawnPotential::new` utilise désormais la méthode du mob au lieu du seul
    `java_uuid` ;
  - exclusion du rayon de 24 blocs autour du **point de spawn du monde**
    (`isRightDistanceToPlayerAndSpawnPoint`), avec `SpawnOptions { spawn_origin,
    spawnable_chunk_count }` et `spawn_tick_with_options` ; `spawn_tick` garde
    son interface historique (options par défaut) ;
  - **`app/mobs.rs`** transmet `self.spawn_pos` comme point de spawn du monde.
- **Écarts documentés** : un seul joueur local (pas de multi-joueurs) ; le
  moteur continue d'échantillonner `SPAWN_ATTEMPTS_PER_CYCLE` sections par
  cycle au lieu de parcourir les 289 chunks simulés par tick.
- **Tests** : `compteurs_excluent_persistants_et_custom_persistants`,
  `local_mob_cap_par_joueur_et_proximite`, `spawn_state_formule_chunks_spawnables`,
  `distance_joueur_et_point_de_spawn_exclu`,
  `plafond_local_integre_et_persistants_ignores` ; 48 tests `entity::spawn` verts.


### Gameplay : célébration de défaite de raid et obtention de la bannière de chef (`Raider`)
- **`entity/ai/mod.rs` / `entity/ai/tables.rs`** : buts Vanilla de la base
  `Raider` ajoutés à tous les raiders (`Pillager`, `Vindicator`, `Evoker`,
  `Illusioner`, `Ravager`, `Witch`) avec les priorités/ordre d'insertion
  exacts (`Raider.registerGoals` avant les buts de la sous-classe) :
  - `Goal::ObtainRaidLeaderBanner` (priorité 1, drapeau MOVE) : dans un raid
    actif, si `canBeLeader`, tête sans bannière funeste et aucun chef vivant
    (`Raid.getLeader(wave) == null`, approché par raid sans chef vivant), marche
    vers la première bannière funeste au sol dans l'AABB gonflée `(16, 8, 16)`
    (vitesse ×1,15) et la ramasse à ≤ 1,414 bloc ;
  - `Goal::RaiderCelebration` (priorité 5, drapeau MOVE) : raid en défaite
    (`isLoss`), vivant, sans cible → `IS_CELEBRATING` ; joue le son de
    célébration de l'espèce (`entity.pillager/vindicator/evoker/ravager/witch/
    illusioner.celebrate` ou `illusioner.ambient`, `1/50` par tick non
    silencieux) et saute `1/25` hors passager.
- **`entity/mob.rs`** : `Mob::head_is_ominous_banner` (`ItemStack.matches`
  bannière blanche + motifs funestes), `celebrate_sound`, champs runtime
  `raid_loss` / `raid_has_leader` / `raid_banner_item` /
  `pending_pickup_leader_banner` / `celebrating`, `set_patrol_leader` pose
  aussi `patrolling = true` (`PatrollingMonster.setPatrolLeader`), pose de bras
  `IllagerArmPose::Celebrating` du Vindicator.
- **`app/mobs.rs`** : `assign_raid_banner_contexts` (contexte raid/item avant
  le tick), `raider_pickup_banners` (port de `Raider.pickUpItem` : tête
  équipée avec `ItemMeta`, ancienne tête déposée selon la chance
  `max(rand − 0,1, 0) < dropChance`, `dropChance` tête 2,0 comme
  `Raid.setLeader`, `patrol_leader`/`patrolling`, item consommé).
- **`world/raid.rs` / `app/mobs.rs` / `saves.rs`** : un raid terminé n'est
  plus retiré immédiatement : `remove_finished` ne retire que les raids
  `stop()`-pés, le raid reste `CELEBRATION_TICKS` (600 ticks) avec sa barre de
  boss (« Raid - Victory »/« Raid - Defeat »), l'événement
  victoire/défaite (`finished_announced`) n'est émis qu'une fois (et marqué
  annoncé au rechargement d'une sauvegarde terminée).
- **Écarts documentés** : le moteur ne suit pas la vague de chaque raider ;
  `Raid.getLeader(wave)` est approché par « un chef vivant du raid porte la
  bannière » ; les entités item vivant côté app, la cible de bannière est
  fournie au mob avant le tick (`raid_banner_item`) et le ramassage est
  appliqué après la boucle des ticks.
- **Tests** : `raider_celebration_defaite_son_saut_et_pose_vindicator`,
  `obtain_raid_leader_banner_can_use_et_tick`,
  `set_patrol_leader_active_patrolling`,
  `raid_banniere_ramassee_et_celebration_de_defaite` ; modules
  `entity::mob::tests` (273), `entity::ai` (33), `app::mobs::tests` (116),
  `world::raid` (48) et `saves::tests` (61) verts.

### Moteur lumière : flush complet sans allocation par chunk (tampons recyclés + colonne de ciel en une passe)
- **`world/light.rs` (`FocusGrid`, `FocusBuffers`)** : le recalcul complet de
  lumière (préparation + BFS par chunk) réutilise désormais ses tampons
  (graines sky/block, graines « pull » de bordure, file BFS `VecDeque`) via le
  pool thread-local `FOCUS_BUFFER_POOL`, en plus des tampons déjà recyclés
  (palette, émission, écritures, grille, bordures). Les tampons sont vidés au
  recyclage comme au prélèvement (aucun état résiduel) et le pool reste borné
  à `FOCUS_BUFFER_POOL_CAP`.
- **`world/light.rs` (`FocusGrid::compute_focus`)** : la descente des colonnes
  de ciel remplit la lumière au passage et s'arrête au premier bloc occultant
  (une seule boucle au lieu de deux : recherche de `run_bottom` puis
  remplissage `rb..384`).
- **`world/light.rs` (`FocusGrid::increase`)** : chemin chaud local — les
  voisins dans le chunk focus écrivent directement `light`/`filter` sans
  repasser par `filter_at`/`get`/`set` (même point fixe, frontière traitée par
  le chemin existant).
- **`world/chunk.rs` (`Chunk::fill_light_filter_and_emitted`)** : le choix
  `indices`/`indices16` est fait une fois par chunk pour remplir le filtre de
  lumière et la liste des sources émettrices, au lieu d'un test par voxel.
- **Mesure reproductible** (`bench_light_flush_chunks`, 64 chunks, meilleur de
  5 passes, binaires comparés en alternance sous charge machine) :
  **110,4 ms → 104,6 ms (×1,06)**, soit 1,72 → 1,63 ms/chunk.
- **Tests** : `flush_complet_recycle_les_tampons` (tampons rendus vides au
  pool, capacité conservée, pool borné au flush suivant) ; module
  `world::chunk::light::tests` vert (19 passés, 3 ignorés).

### Moteur rendu : `texOffs` signé et UV bouclées des modèles d'entités
- **`render/entity/model.rs`** : `Cube.tex_offs` passe de `[u32; 2]` à
  `[i32; 2]` (et les helpers de modèles d'entités qui relayent des `texOffs`),
  ce qui permet de porter fidèlement les `texOffs` négatifs de Vanilla 1.20.1.
  Les UV en texels négatifs sont bouclées comme le `GL_REPEAT` des textures
  d'entités (`wrap_texel_pair` : intervalle `≤ 0` translaté de la taille de
  texture, ex. nageoire `[-2, 0]` → `[30, 32]` pour une texture 32×32).
- **Modèles restaurés** : `EnderDragon` (`left_wing`/`right_wing` et leurs
  pointes `texOffs(-56, 88)` / `texOffs(-56, 144)` : la membrane visible
  échantillonne `[0, 56]` au lieu de `[56, 112]`), `SalmonModel.right_fin`
  (`texOffs(-4, 0)`), `PufferfishSmallModel.back_fin` (`texOffs(-3, 0)`),
  `TropicalFishModelA.tail` (`texOffs(22, -6)`) et `top_fin` (`texOffs(10, -5)`),
  `CodModel.top_fin` (`texOffs(20, -6)`). Les écarts documentés correspondants
  sont retirés des en-têtes et les tests de modèles mis à jour.
- **Tests** : `model::tests::tex_offs_signe_et_bouclage_uv` + tests des cinq
  familles de modèles ; `cargo check --bin minecraft_rs --profile test` vert.

### Gameplay / IA : buts de raiders restants (`HoldGroundAttack`) et regards ciblés
- **`entity/ai/mod.rs` / `entity/ai/tables.rs` / `entity/ai/targeting.rs`** :
  `Goal::HoldGroundAttack` (port de `Raider.HoldGroundAttackGoal`,
  `Raider.java:278-341`) ajouté aux tables `PILLAGER` (priorité 2) et
  `VINDICATOR` (priorité 3, après `PathfindToRaid` comme l'ordre d'insertion
  Vanilla) : patrouilleur hors raid, avec cible, non agressif et dont le
  dernier attaquant n'est pas le joueur → `navigation.stop()`, cri
  `setTarget` aux autres raiders à ≤ 8 blocs (`TargetAlert::HoldGroundShout`,
  appliqué après la boucle des ticks comme les autres alertes), puis au-delà
  de 10 blocs regard vers la cible (`LookControl.setLookAt(30, 30)`) et
  ambiance 1/50 (`entity.pillager.ambient` / `entity.vindicator.ambient`) ;
  à ≤ 10 blocs `setAggressive(true)` ; à l'arrêt, cri
  `setTarget` + `setAggressive(true)`. `requiresUpdateEveryTick` et drapeaux
  MOVE|LOOK exacts.
- **`entity/mob.rs`** : drapeau générique `AiState::aggressive`
  (`Mob.DATA_MOB_FLAGS_ID` bit 4, `Mob::set_aggressive`/`is_aggressive`) posé
  par `MeleeAttack.start`/`stop` et `HoldGroundAttack`, remis à faux à la perte
  de cible, lu par `render_aggressive`. Champ `hold_ground_look` pour le regard
  de `HoldGroundAttack`. Écart documenté : `getCurrentRaid() == null` est
  approché par `!self.raid` (le mob ne porte pas de pointeur `Raid`).
- **`MoveTowardsRestrictionGoal`** câblé sur `BLAZE` (5) et `GUARDIAN` (5) avec
  la vitesse exacte par espèce (`behaviors::move_towards_restriction_speed` :
  Blaze/Gardien 1.0, marchand errant 0.35) ; `ElderGuardian` pose sa
  restriction `blockPosition ± 16` au premier tick de
  `customServerAiStep` (comme `ElderGuardian.java:65-67`).
- **`LookAtPlayerGoal` ciblés** : `Goal::LookAtMob` filtre désormais la
  sous-classe Vanilla — `Strider.class` pour le Strider (priorité 9 ajoutée),
  `Guardian.class` (Gardien + Gardien ancien) pour le Gardien (priorité 8
  ajoutée, portée 12, probabilité 0.01 via
  `behaviors::look_at_mob_probability`) — les autres mobs gardent
  `Mob.class` (portée 15 pour le Pillager, 8 sinon).
- **Écart documenté** : `Guardian` pose `MOVE|LOOK` sur sa restriction en
  Vanilla ; le moteur garde `MOVE` statique pour toutes les espèces
  (`GoalMeta::flags` par but). Restent non portés dans la base `Raider` :
  `ObtainRaidLeaderBannerGoal` 1 et `RaiderCelebration` 5.
- **Tests** : `pillard_en_patrouille_crie_a_ses_allies_et_tient_la_position`,
  `regard_vers_mob_filtre_strider_et_gardien`,
  `gardien_ancien_pose_sa_restriction_de_16_blocs` ; modules `entity::ai` et
  tests ciblés `entity::mob` verts.

### Gameplay : entonnoir — `entityInside` des items dans la forme SUCK exacte
- **`world/block_entity/hopper.rs` (`hopper_suck_shape_intersects`,
  `HopperState::entity_inside_items`, `HopperState::add_item_entity`,
  `HopperState::tick_with_world_items_carts`)** : port fidèle de
  `HopperBlockEntity.entityInside` + `tryMoveItems` : au tick du hopper, si le
  transfert planifié (`pushItemsTick` : éjection puis `suckInItems`) n'a rien
  changé et que le hopper n'est pas plein, un `ItemEntity` dont l'AABB
  intersecte la forme `Hopper.SUCK` est versé par `addItem(hopper, item)` sans
  consulter de conteneur au-dessus, et le premier succès pose le cooldown de 8
  ticks. Un item posé sur un hopper surmonté d'un conteneur (vide ou
  incompatible) est donc désormais aspiré comme Vanilla.
- **Forme SUCK exacte** : `INSIDE = (2,11,2)-(14,16,14)/16` ∪
  `ABOVE = (0,16,0)-(16,32,16)/16` (au lieu de la boîte englobante qui
  acceptait à tort les coins hors `INSIDE`), utilisée par `suckInItems`
  (items au sol) et `entityInside`. `add_item_entity` factorise l'insertion
  commune (`pickup_stack`, premier slot vide borné à `MAX_STACK`, fusion
  `isSameItemSameTags`, métadonnées `ItemMeta` conservées).
- **Tests** : `entity_inside_sucks_item_with_container_above` (remplace le
  test de l'écart documenté, qui vérifiait que le conteneur au-dessus bloquait
  l'aspiration au sol), `suck_shape_exacte_et_coin_hors_forme` ; filtre
  `hopper` (47 tests) vert.
- **Écart restant** : `entityInside` est déclenché au tick du hopper plutôt
  qu'au tick de l'entité (même tick de jeu, délai < 1 tick) ; le wagonnet-
  entonnoir conserve sa propre AABB gonflée de `0.25` (hors périmètre).

### Moteur lumière : tampons réutilisés pour les éditions incrémentales
- **`world/light.rs` (`LightScratch`, `LIGHT_SCRATCH`, `LightGrid`)** : les
  éditions incrémentales de lumière (pose/casse de bloc, tick aléatoire,
  sources, colonne de ciel) réutilisent un pool thread-local de tampons
  (chunks touchés, file BFS, file locale du lot par chunk, bordures, graines
  d'augmentation/retrait/pull) au lieu d'allouer `HashSet`/`VecDeque`/`Vec` à
  chaque édition. Les tampons sont rendus vides au pool (test
  `edition_incrementale_recycle_les_tampons`).
- **`world/light.rs` (`LightGrid::chunk_lock`)** : cache local des verrous de
  chunks en **tableau fixe de 16 entrées** (3×3 voisins + marge) sans
  `RefCell`/`Vec` : plus d'allocation ni d'emprunt dynamique par accès ; au-delà
  du cache, repli direct sur `World::chunks` (même comportement).
- **Mesures reproductibles** (`#[ignore]`, meilleur de 5 passes, 500
  allers-retours) : édition torche **75,72 ms → 75,0 ms (×1,01)** ; édition
  colonne de ciel **22,36 ms → 20,65 ms (×1,08)**. Les benchmarks
  `bench_incremental_torch_toggle`/`bench_incremental_sky_edit` prennent
  désormais le meilleur de 5 passes (la variance d'un passage unique sur
  machine partagée masquait les écarts).
- **Tests** : `world::chunk::light::tests` (18 passés, 3 ignorés) et
  `edition_incrementale_recycle_les_tampons` verts.

### Gameplay : raids (pathfind, mouvement dans le village, recrutement) et buts du golem de fer
- **`entity/ai/mod.rs` / `entity/ai/tables.rs`** : nouveaux buts fidèles
  `Goal::PathfindToRaid` (`PathfindToRaidGoal`, priorité 3 des six `Raider`
  — pillager, vindicator, évocateur, illusionniste, sorcière, ravager),
  `Goal::RaiderMoveThroughVillage` (`Raider.RaiderMoveThroughVillageGoal`,
  priorité 4, vitesse 1.05, `distanceToPoi = 1`, POI `HOME` non visité à
  ≤ 48 blocs choisi par le mélange `PoiManager.getRandom`, 3 derniers POI
  visités), `Goal::MoveTowardsTarget` (`MoveTowardsTargetGoal`, golem de fer
  priorité 2, portée 32, `DefaultRandomPos.getPosTowards(16, 7, π/2)`) et
  `Goal::MoveBackToVillage` (`MoveBackToVillageGoal`, golem priorité 2,
  section de village la plus proche dans ±2 sections recherchée par
  `World::find_section_closest_to_village`, `getPosTowards(10, 7, π/2)`).
  Les tables Vanilla conservent l'ordre d'insertion aux priorités ex æquo
  (Raider avant `MeleeAttack` 4 du vindicator/ravager, `PathfindToRaid` avant
  le regard 3 de la sorcière).
- **`entity/mob.rs`** : implémentation `canUse`/`canContinueToUse`/`start`/
  `stop`/`tick` de ces quatre buts (`DefaultRandomPos.getPosTowards` via le
  helper existant, `Path`/`PathNavigation` du moteur, `closerToCenterThan`
  exact, `setNoActionTime(0)` du départ de `RaiderMoveThroughVillageGoal`,
  mémorisation des POI visités) ; `PathfindToRaid` émet
  `pending_raid_recruit` toutes les 20 ticks (`tickCount > recruitmentTick`)
  et lit `Mob::raid_center` (centre du raid actif le plus proche, poussé par
  l'app).
- **`world/raid.rs` / `app/mobs.rs`** : `Raid::join_raider` /
  `RaidManager::join_raider_at` (`Raid.joinRaid(group, raider, null, true)`)
  et application de `recruitNearby` après la boucle des ticks : les raiders
  vivants non affiliés à ≤ 16 blocs (AABB gonflée) et `noActionTime <= 2400`
  rejoignent le raid actif sans être déplacés. `World::raid_center` est
  renseigné par mob raider à partir des raids actifs.
- **Tests** : `pillard_en_raid_marche_vers_le_centre_et_recrute`,
  `raider_traverse_le_village_et_visite_les_maisons`,
  `golem_de_fer_avance_vers_sa_cible`, `golem_de_fer_rentre_au_village`,
  `app::mobs::tests::recrutement_de_raid_integre_les_pillards_proches`,
  `world::raid::tests::join_raider_ajoute_un_raider_au_raid_actif` ; modules
  `entity::ai`, `entity::mob::tests`, `app::mobs::tests`, `world::raid`
  verts.
- **Écarts restants** : `GolemRandomStrollInVillageGoal` exact (POI/villageois
  `wantsToSpawnGolem` non modélisés dans `Mob::tick`) reste approché par
  `Wander` ; `raider_home_poi_unvisited` trie les POI par position avant le
  mélange (l'ordre de HashMap Java n'est pas garanti) ; le recrutement ajoute
  un `RaidSpawn` sans `totalHealth`/barre de vie détaillée (le raid du moteur
  ne suit que les vivants) ; `PathfindToRaid` ignore `isVehicle` hors
  `ravager_rider` (seul porteur de passager modélisé).

### Moteur ticks : service des ticks planifiés sans allocation
- **`world/tick.rs` (`TickScheduler::take_due_where_into`)** : variante sans
  allocation de `take_due_where` : vide le tampon `taken` fourni et y place
  les ticks échus dans l'ordre échéance/priorité/insertion ; les ticks échus
  refusés sont remis en tas via un tampon `kept_back` interne réutilisé (plus
  de `Vec` local par tick). `take_due_where` délègue (comportement identique).
- **`world/tick.rs` (`World::serve_due_block_ticks`)** : le service des ticks
  de blocs réutilise `World::last_served_ticks` comme tampon de sortie
  (`std::mem::take` puis restauration) au lieu d'allouer un `Vec` `served`
  à chaque tick ; les ticks de fluides continuent de s'ajouter au même
  vecteur.
- **Mesure reproductible** (`bench_take_due_where_into`, `#[ignore]`) :
  20 000 ticks × 128 ticks planifiés (planification comprise) :
  **131,07 ms → 128,65 ms (×1,02)** ; le gain porte sur l'allocation du
  tampon de service à chaque tick de monde.
- **Tests** : `world::tick::tests::take_due_where_into_equivaut_et_reutilise_le_tampon`
  (égalité stricte avec `take_due_where`, ticks refusés conservés, capacité du
  tampon réutilisée) ; 22 tests `world::tick::` verts.

### Tests : isolation graine de maillage et champignons géants sur support Vanilla
- **`world/mesher/mod.rs` (`fenetres_avec_teintes_partagees_identiques_par_fenetre`)** :
  la comparaison « teintes partagées / teintes recréées par fenêtre » fixe
  désormais la graine **explicite 123 des deux côtés** au lieu de laisser la
  seconde passe lire `WORLD_SEED`, graine globale modifiable par les tests
  parallèles (échec intermittent sur les sommets de section 7).
- **`world/block_entity/dispenser.rs`
  (`dispenser_bone_meal_azalea_mushrooms_and_fungi`)** : les champignons brun
  et rouge poussés en poudre d'os sont posés sur du **mycélium**
  (`#mushroom_grow_block`, aussi `#dirt`) ; sur terre nue en plein ciel la
  lumière 15 les fait correctement disparaître par `MushroomBlock.canSurvive`
  depuis le portage des petits champignons, ce qui rendait le test rouge.
  Les mêmes features `huge_brown_mushroom` / `huge_red_mushroom` sont exercées.
- **Tests** : les deux tests ciblés passent ; suite complète relancée verte.

### Moteur LOD : synchronisation de frame sans allocation par annulation/élagage
- **`world/lod_worker.rs` (`QueueState::cancel_where_into`,
  `DistantLodWorkers::cancel_queued_into` / `drain_ready_into`)** : la file des
  tâches LOD lointaines est compactée **en place** au lieu de reconstruire un
  `Vec` de conservation à chaque frame (même quand aucune tâche n'est annulée) ;
  les résultats prêts sont drainés dans un tampon réutilisé. Les wrappers
  allouants historiques (`cancel_queued`, `drain_ready`) délèguent.
- **`world/lod.rs` (`LodStore::prune_outside`)** : élagage en place via
  `HashMap::retain` avec recomptage des octets, sans `Vec` temporaire lors
  d'un déplacement.
- **`render/lod_render.rs` (`LodLayer`)** : tampons `cancelled_scratch` et
  `drained_scratch` conservés d'une frame à l'autre pour les annulations et
  les résultats du pool de workers lointains (capacité réutilisée).
- **Mesure reproductible** (`bench_cancel_where_en_place`, `#[ignore]`) :
  200 000 compactions d'une file de 24 tâches sans annulation :
  **29,82 ms → 2,06 ms** (×14,47).
- **Tests** : `world::lod_worker::tests::annulation_en_place_compacte_et_reutilise_le_tampon`
  (ordre des tâches conservées, tampon vidé/réutilisé, compteurs du pool) ;
  tests `lod_worker`, `render::lod_render` et `world::lod` verts.

### Moteur bordures : tampons `NeighborBorders` réutilisés (mesher asynchrone et lumière)
- **`world/world.rs` (`neighbor_borders_*_into`, `ensure_border_u16/u8`)** :
  nouveaux chemins de copie des 4 bordures dans une structure `NeighborBorders`
  **réutilisée** : les 12 tableaux `Box<[u16/u8]>` sont conservés quand la
  fenêtre verticale garde la même taille (aucune allocation par colonne
  remaillée ni par chunk éclairé), et réalloués uniquement si la fenêtre
  change. Les chemins historiques (`neighbor_borders*`) délèguent en gardant
  exactement les mêmes valeurs.
- **`world/world.rs` (`AsyncMesher`)** : le coordinateur du mesher asynchrone
  entretient un **pool de `NeighborBorders`** recyclé d'un lot au suivant
  (`into_par_iter` restitue la bordure du job) au lieu d'allouer 12 tableaux
  par colonne à chaque lot.
- **`world/light.rs` (`FocusBuffers` / `FocusGrid`)** : le pool de tampons
  `FocusGrid` inclut désormais la bordure `NeighborBorders` ; `prepare_focus`
  la remplit via `neighbor_borders_raw_into` et la restitue au pool, ce qui
  supprime l'allocation des 12 tableaux à chaque flush de lumière.
- **Mesure reproductible** (`bench_bordures_reutilisees`, `#[ignore]`) :
  4 000 copies d'une bande de 66 lignes : **25,03 ms → 22,05 ms** (×1,14) ;
  4 000 colonnes complètes (384 lignes) : **135,15 ms → 126,97 ms** (×1,06).
- **Tests** : `world::world::tests::neighbor_borders_into_identiques_et_reutilises`
  (égalité stricte avec la copie allouante pour plusieurs fenêtres, réemploi
  du même tampon à taille égale, voisin absent → `None` puis rechargé) ;
  tests `neighbor_borders*`, `light` et `async_mesher` verts.

### Moteur mesher : extras de section en un seul balayage
- **`world/mesher/mod.rs` (`emit_section_extras`) / `world/mesher/fluid.rs`** :
  la passe des fluides (`emit_fluid_blocks`, qui relisait les 4 096 cellules
  de la section) et la passe des modèles non cubiques (seconde lecture des
  4 096 cellules) sont fusionnées en **un seul balayage de la grille** : chaque
  cellule lit son état une fois et émet son fluide éventuel puis son modèle.
  L'ordre exact des couches est conservé (les modèles translucides sont
  différés après les fluides dans la même liste transparente ; opaque/cutout
  restent dans l'ordre de balayage). `emit_fluid_blocks` est retiré,
  `emit_fluid_block` exposé `pub(super)`.
- **Tests** : `world::mesher::tests::extras_fluides_et_modeles_en_un_seul_balayage`
  (dalle waterloggée → eau transparente + modèle, fleur croisée en cutout avec
  alpha test) ; 84 tests `world::mesher::` inchangés et verts.

### Moteur mesher asynchrone : bordures copiées par bande de runs demandée
- **`world/world.rs` (`AsyncMesher`, `World::neighbor_borders_window`,
  `World::mesh_border_window`)** : le coordinateur ne copie plus la colonne
  entière des 4 voisins (384 lignes × 4 × blocs/états/lumière = 12 tableaux)
  pour chaque lot, mais seulement la **fenêtre verticale minimale** couvrant
  les fenêtres de runs (±1 couche) des sections réellement demandées. Pour un
  lot d'éditions (1 à 3 sections voisines), une section isolée ne copie que
  66 lignes au lieu de 384 (×5,8 moins de cellules sous le verrou du monde).
  Les règles de flush de lumière locales hors streaming sont factorisées dans
  `maybe_flush_light_near` (comportement inchangé).
- **Mesure reproductible** (`bench_copier_bordures`, existant) :
  2000 copies complètes **76,34 ms** (0,038 ms/colonne) contre 2000 bandes de
  section **14,42 ms** (0,007 ms/section), acc=960336.
- **Tests** : `world::world::tests::async_mesher_bordures_en_bande_identiques_a_la_colonne_complete`
  (deux fenêtres disjointes, bordures de voisins riches en blocs/lumière/eau :
  géométrie, UV, AO, lumière, alpha et indices identiques au maillage avec
  colonne complète ; fenêtres exactes `[63, 321]`, `[63, 129]`, `[0, 65]`,
  `[319, 384]`) ; 4 tests `async_mesher` et `neighbor_borders_band` verts.

### Gameplay : colonnes de bulles et support différé des plantes hautes
- **`world/block/bubble_column.rs`** (nouveau) : portage de
  `BubbleColumnBlock`, `SoulSandBlock` et `MagmaBlock` — `canExistIn`
  (colonne ou eau source), `getColumnState` (`soul_sand` → montée
  `drag=false`, `magma_block` → descente `drag=true`), `updateColumn`
  (remplissage de la colonne vers le haut), ticks planifiés 20 ticks des
  sources et 5 ticks des colonnes (`canSurvive` : dessous colonne/magma/sable
  des âmes), `onPlace` et hooks de voisinage. Les effets d'entité
  `onAboveBubbleCol` / `onInsideBubbleColumn` (bornes et pas Vanilla,
  `resetFallDistance`) sont exposés purs et appliqués au joueur
  (`app::gameplay::update_environment`), aux mobs
  (`Mob::refresh_inside_blocks`, eau/bulle comprise), aux piles d'objets
  (`ItemEntity::tick`) et aux bateaux (`Boat::onAboveBubbleColumn`,
  `tickBubbleColumn` : décompte 60 ticks, poussée ±, éjection, angle de bulle
  interpolé dans `render/entity/vehicle.rs`).
- **`world/raycast.rs` / `app/gameplay.rs`** : `BucketPickup` d'une colonne
  de bulles — le seau vide la retire en `water_bucket`, la bouteille en verre
  la traite comme une source d'eau sans la retirer ; `GameEvent.FLUID_PICKUP`
  et statistiques inchangés.
- **`world/block/growth.rs` / `world/block/big_dripleaf.rs` /
  `world/block/mod.rs`** : support différé Vanilla — `updateShape` de
  `sugar_cane`, `cactus`, `bamboo` et `big_dripleaf_stem` planifie un tick à
  1 tick si `canSurvive` devient faux ; le `tick` détruit la plante ; le
  bambou cycle `AGE` quand le voisin du dessus a un âge supérieur. Écart
  documenté : la destruction par retrait de support retire le bloc sans
  émettre son butin (même convention que `coral`/`sapling`).
- **Tests** : 8 tests `world::block::bubble_column::tests`, 1 test joueur
  (poussée montante/descendante, reset de chute, seau/bouteille), 1 test
  `ItemEntity`, 1 test `Boat` (poussées 0,6/2,7/−0,7 et éjection), 1 test
  raycast, 1 test support différé (`growth`), 1 test tige (`big_dripleaf`).
  Écarts documentés : `entityInside` du joueur appliqué en fin de tick ;
  `updateShape` de colonne approché sans direction explicite.

### Moteur mesher asynchrone : teintes de biome partagées par colonne
- **`world/mesher/mod.rs`** : nouveaux `mesh_section_with_borders_and_tints`
  et `mesh_window_with_borders_and_tints` qui acceptent un `ChunkBiomeTints`
  déjà construit ; les variantes historiques (`mesh_window_with_borders`,
  `mesh_section_with_borders`) délèguent avec une instance par appel et
  produisent exactement les mêmes meshes.
- **`world/world.rs` (`AsyncMesher`)** : le worker construit **une** instance
  de `ChunkBiomeTints` par colonne et la partage entre toutes ses fenêtres de
  runs et sections isolées, au lieu d'en recréer une par fenêtre (qui
  reconstruisait les palettes Java et les résolutions de colonnes à chaque
  fenêtre, surtout avec des surcharges `/fillbiome` où le cache global est
  court-circuité).
- **Mesure reproductible** (`#[ignore]`) :
  `bench_fenetres_teintes_partagees` (16 colonnes avec surcharge de biome,
  meilleur sur 3) : **45,82 ms → 45,00 ms** (×1,02) ; gain structurel : une
  seule instance de teintes et mémo de biomes par colonne au lieu de 6.
- **Tests** : `fenetres_avec_teintes_partagees_identiques_par_fenetre` (égalité
  stricte sommets/indices opaques et eau pour toutes les fenêtres, avec
  surcharge de biome).

### Moteur mesher : états de bordure exacts pour le maillage et les fluides
- **`world/mesher/greedy.rs`** : `MeshCtx::state` et `state_and_block` lisent
  désormais les snapshots **par état** des bordures de chunks
  (`NeighborBorders::*_state`, déjà alimentés pour le moteur de lumière) au
  lieu de retomber sur l'état par défaut du bloc voisin. Les variantes
  orientées en bordure (escaliers, dalles, barrières, fluides de niveau N,
  blocs waterloggés) sont donc vues exactes pour la fusion greedy, l'AO,
  l'occlusion et les modèles connectés, comme Vanilla. Repli documenté
  inchangé (état par défaut du bloc) si le snapshot d'état est absent ou pour
  une diagonale de coin.
- **`world/mesher/fluid.rs`** : la hauteur aux coins, le flux (`getFlow`) et
  l'occultation des faces lisent les niveaux d'eau/lave exacts du voisin en
  bordure de chunk (un voisin `water[level=1]` crée une pente et non une
  source par défaut) ; écart retiré de l'en-tête.
- **`world/mesher/models.rs` / `world/fluid/mod.rs`** : limitations de
  bordure mises à jour dans les en-têtes.
- **Tests** : `greedy::tests::etat_de_bordure_exact_par_snapshot` (états exacts
  +, -z, repli sans snapshot d'état, diagonale, ancien appelant bloc seul) et
  `fluid::tests::flux_utilise_etat_de_bordure_exact`.

### Moteur LOD : construction des colonnes sans allocations intermédiaires
- **`world/lod.rs`** : nouveau scratch thread-local `LodScratch` (grille de
  cellules, masque de fusion, points et hauteurs worldgen, paquets par cellule)
  emprunté et restitué par `build_column_lod_*` et
  `build_worldgen_column_lod_cancelled` ; la grille et les tampons de travail
  sont réutilisés d'une colonne à l'autre. Le `LodMesh` final conserve son
  `Vec` déplacé (aucune copie supplémentaire, `shrink_to_fit` unique).
- **`world/gen/chunk_gen.rs`** : nouveaux
  `column_base_heights_batched_cancelled_into` et
  `column_base_heights_batched_cancelled_into_cells` (alias public
  `HeightBatchedPending`) qui écrivent dans un vecteur de résultats et des
  paquets par cellule fournis par l'appelant ; les variantes existantes
  délèguent et gardent exactement le même résultat bit à bit.
- **Mesures reproductibles** (`#[ignore]`) :
  `bench_lod_hauteurs_reutilisees` (hauteurs worldgen, allocation contre
  réutilisation : **9,050 ms → 9,049 ms** au stride 1, parité — le temps est
  dominé par le bruit de `NoiseChunk`, les allocations par colonne sont
  supprimées) et `bench_lod_colonne_accidentee` (colonnes chargées
  accidentées : **0,042–0,044 ms** au stride 1, 790 quads, dans le bruit).
- **Tests** : suite `world::lod` (20 tests + 2 nouveaux benchmarks ignorés).

### Gameplay : champignons, nylium et portails du Nether
- **`world/block/mushroom.rs`** (nouveau) : portage de
  `MushroomBlock.randomTick` (tirage `nextInt(25) == 0`, comptage des
  mêmes champignons dans `pos(-4,-1,-4)..=pos(4,1,4)` plafonné à 5,
  4 pas aléatoires `(nextInt(3)-1, nextInt(2)-nextInt(2), nextInt(3)-1)`
  depuis la position courante, pose finale via `setBlock(..., 2)`),
  `canSurvive` (`#minecraft:mushroom_grow_block` ou
  `getRawBrightness(pos, 0) < 13` + dessous `isSolidRender`) et
  `BushBlock.updateShape` (retrait si support perdu). Branché dans
  `random_tick_dispatch`/`random_tick_world`/`block_neighbor_update` et le
  pré-filtre de palette.
- **`world/gen/tags.rs`** : tag `#minecraft:mushroom_grow_block` 1.20.1
  (mycélium, podzol, nylium carmin/déformé).
- **`world/block/environment.rs`** : `NyliumBlock.randomTick` pour
  `crimson_nylium`/`warped_nylium` — retour en `netherrack` quand un bloc
  occultant au-dessus (`getLightBlockInto >= 15`) coupe la lumière ; ajoutés
  au dispatch et aux candidats de palette.
- **`world/block/portal.rs`** : `NetherPortalBlock.randomTick` — en Overworld
  (`Dimension::natural`), sous `doMobSpawning` et
  `nextInt(2000) < difficulté`, scan vers le bas jusqu'au bloc sous la colonne
  de portail puis `pending_portal_spawns` si `isValidSpawn` (approximation
  documentée des exceptions `always`/`never` et règle par défaut
  `isFaceSturdy(UP)` + lumière émise < 14).
- **`world/world.rs` / `app/frame.rs` / `app/gameplay.rs` / `app/mobs.rs`** :
  `World::do_mob_spawning` synchronisé depuis `gamerules`,
  `World::pending_portal_spawns` drainé par
  `App::spawn_pending_portal_spawns` (ZombifiedPiglin centré au-dessus du
  portail, lacet `nextFloat() × 360`, épée en or par défaut), appelé dans
  `App::update_mobs`.
- **Écarts documentés** : RNG xorshift du moteur au lieu de `RandomSource` ;
  `setPortalCooldown` sans effet observable côté mobs ; `finalizeSpawn`
  complet des piglins de portail non rejoué hors équipement par défaut.
- **Tests** : 5 tests `world::block::mushroom::tests`, 1 test nylium dans
  `environment`, 2 tests portail (`portal::tests`), 1 test app
  `portail_nether_fait_apparaitre_un_piglin_zombifie_dans_app`, assertions
  `mushroom_grow_block` dans `world::gen::tags`.

### Moteur rendu : géométrie des items au sol et reflet reconstruits en tampons réutilisés
- **`render/models.rs`** : nouveaux `build_item_vertices_lit_into` et
  `build_item_glint_vertices_lit_into` (sommets/indices écrits dans des `Vec`
  fournis, vidés et capacité conservée) ; les builders historiques restent des
  enveloppes compatibles. Plus aucune allocation de `Vec` par reconstruction
  des piles d'items au sol ni de leur passe de reflet.
- **`render/draw.rs` / `render/mod.rs`** : `Renderer::set_items_lit` emprunte
  quatre tampons persistants (`item_vertex_scratch`, `item_index_scratch`,
  `item_glint_vertex_scratch`, `item_glint_index_scratch`), puis les remet en
  place après téléversement (y compris sur sortie vide).
- **`render/entity/glint.rs`** : `GlintBuffers::upload_slices` et
  `GlintRenderer::set_items_slices` téléversent des tranches empruntées sans
  construire de `GlintMesh` propriétaire.
- **Mesure reproductible** (`bench_items_into_tampons_reutilises`, ignoré,
  800 piles × 120 frames, meilleur sur 3) : **6,438 ms → 5,772 ms**
  (**×1,12**) et suppression des quatre allocations par mise à jour.
- **Tests** : nouveau `items_into_equivaut_aux_builders_et_reutilise_les_tampons`
  (égalité stricte sommets/indices/reflet, capacités conservées après liste
  plus courte puis vide).

### Projectiles de mobs vers les mobs (arc, arbalète, trident, shulker)
- **`entity/projectile.rs`** : nouveaux constructeurs à cible arbitraire
  `arrow_from_mob_at`, `crossbow_arrow_from_mob_at`, `trident_from_mob_at` et
  `shulker_bullet_from_mob_at` (position + hauteur de cible, formule Vanilla
  `target.getY(1/3)` = `y + hauteur/3`) ; les constructeurs historiques
  délèguent avec `PlayerPhysics` (aucune régression). `ShulkerBullet` porte
  `shulker_target_uid` (uid stable d'un mob ciblé) : le guidage par segments
  (`tick_shulker_bullet`), la gravité de repli quand la cible meurt/disparaît
  et `select_next_move_direction_at` suivent le mob tick après tick, comme
  `finalTarget` Vanilla.
- **Crédit d'attaque** : `Mob::hurt_from_mob_projectile_entity` /
  `credit_mob_attacker` enregistrent `lastHurtByMob` (expiration 100 ticks) et
  les ripostes zoglin/hoglin/piglin brute sur les impacts de projectiles d'un
  mob (flèche, trident, boule de neige, projectile de shulker), conformément à
  `LivingEntity.hurt` (`setLastHurtByMob` quand `getEntity()` est vivant) ;
  `hurt_from_mob_index_inner` partage ce helper.
- **`entity/mob.rs`** : `RangedBowAttackGoal` (`ranged_attack_tick`) et
  `RangedCrossbowAttackGoal`/`CrossbowAttack` (`crossbow_attack_tick`)
  acceptent désormais une cible mob du `targetSelector` résolue dans
  l'`EntityView` (portée de poursuite, ligne de vue, strafe et armement
  inchangés) ; `DrownedTridentAttackGoal` (`canUse`/`canContinueToUse` et
  `ranged_goal_tick`) vise un mob vivant à portée ou le joueur ;
  `ShulkerAttackGoal` tire sur une cible mob (`shulker_target_uid`) ;
  `tick_rider_with_view` transmet la vue aux passagers tireurs (pillager sur
  Ravager, squelette de piège) et `app::mobs::update_mobs` la fournit.
- **Docs** : écarts retirés/mis à jour dans `entity/projectile.rs`,
  `entity/mob.rs`, `entity/ai/mod.rs` et `entity/drops.rs`.
- **Tests** : `squelette_tire_sur_une_cible_mob_via_le_selecteur`,
  `noye_tire_son_trident_sur_une_cible_mob`,
  `pillard_tire_a_l_arbalete_sur_une_cible_mob`,
  `shulker_tire_sur_une_cible_mob_et_projectile_guide` et assertion
  `lastHurtByMob` dans `fleche_de_mob_touche_un_autre_mob_et_ignore_le_tireur`.

### Gameplay : Frost Walker et glace givrée (`FrostedIceBlock`)
- **`world/block/frosted_ice.rs`** (nouveau) : portage fidèle de
  `FrostedIceBlock` (`age` 0..=3) : `randomTick`/`tick` avec
  `(nextInt(3) == 0 || fewerNeigboursThan(4))` et seuil de lumière
  `getMaxLocalRawBrightness > 11 - age - getLightBlock`, `slightlyMelt`
  (incrément d'âge flags 2, puis `melt` en eau source hors ultra-chaud et air
  au Nether), boucle des voisines qui vieillit/planifie les voisines encore
  gelées (`nextInt(20, 40)`), replanification sinon ;
  `neighborChanged` : sur retrait d'un `frosted_ice` (ancien bloc comme
  `Level.blockUpdated`), les 6 voisines givrées ayant moins de 2 voisines
  givrées fondent — l'ancien bloc est mémorisé par `set_state_world_no_update`
  (`World::neighbor_removed_frosted`) et traité dans `on_neighbor_changed`.
- **Frost Walker** (`FrostWalkerEnchantment.onEntityMoved`,
  `apply_frost_walker`) : entité au sol, rayon `min(16, 2 + niveau)`, eau
  source sous les pieds (`blockpos.y - 1`) convertie en `frosted_ice` si la
  cellule au-dessus est vide et dans le rayon (`closerToCenterThan`), tick de
  fonte planifié `nextInt(60, 120)`. Branché pour le joueur via
  `PlayerPhysics::last_block_pos` dans `App::update_environment`
  (`LivingEntity.onChangedBlock`) avec remaillage des chunks touchés.
- **`world/block/mod.rs`** : dispatch `random_tick`/`scheduled_tick` et
  pré-filtre de palette pour `frosted_ice`.
- **Écarts documentés** : `isUnobstructed` (aucune entité dans la case cible)
  non testé faute d'accès aux entités depuis `World` ; Frost Walker côté mobs
  non branché ; RNG xorshift du moteur au lieu de `RandomSource`.
- **Tests** : 9 tests `world::block::frosted_ice::tests` (comptage des
  voisines, fusion douce jusqu'à l'eau, fonte Nether, lumière/replanification,
  propagation aux voisines, `neighborChanged` isolement/préservation, Frost
  Walker eau source/eau courante et rayon par niveau) ; `world::block` étendu
  au pré-filtre `frosted_ice`.

### Moteur fluides : notifications et courants sans allocation par édition
### Moteur fluides : notifications et courants sans allocation par édition
- **`world/fluid/sim.rs`** : `on_neighbor_changed` et `notify_fluid_neighbors`
  passent leurs graines dans des tables sur pile (plus de `Vec` temporaire ni
  de `seeds.clone()` par édition) ; la cascade `process_fluid_updates` réutilise
  des tampons de travail (`World::fluid_update_queue`/`fluid_update_visited`,
  capacité conservée entre appels, vidés avant chaque passe) au lieu d'allouer
  un `Vec` et un `HashSet` par notification.
- **`get_spread`/`SlopeCache`** : la liste des directions d'étalement (4 max)
  est renvoyée sur pile (`SpreadList`, plus de `Vec` par étalement) et le cache
  de trous d'eau est une table ouverte sur pile 256 cases (hachage
  multiplicatif, sondage linéaire) au lieu d'un `HashMap` alloué à chaque
  `spreadToSides` ; en cas de table pleine le calcul est refait sans mise en
  cache (mêmes valeurs). Sémantique et déterminisme inchangés.
- **Mesure reproductible** (`bench_simulation_fluides`, ignoré, mieux sur 3,
  60 ticks eau + lave avec `flush_neighbor_updates` + `tick_fluids` par tick,
  même checksum) : **18,495 ms → 16,666 ms** (×1,11).
- **Tests** : nouveau `notifications_reutilisent_les_tampons_de_travail`
  (capacités stables après la première cascade) ; `world::fluid` 29 passés
  (1 ignoré).

### Gameplay : éponges — absorption de l'eau (`SpongeBlock`) et séchage au Nether (`WetSpongeBlock`)
- **`world/block/sponge.rs`** (nouveau) : portage fidèle de `SpongeBlock`
  (`tryAbsorbWater`/`removeWaterBreadthFirstSearch`) : parcours en largeur
  ordre `Direction.values()`, profondeur 6 et plafond de 65 positions
  (l'éponge + 64 blocs d'eau), eau source/fluide → air, eau courante → air,
  blocs `waterlogged=true` vidés sans casser l'hôte, plantes aquatiques
  (`kelp`/`kelp_plant`/`seagrass`/`tall_seagrass`) cassées avec butin déposé,
  autres blocs porteurs d'eau (`bubble_column`) non absorbés. Passage de
  l'éponge en `wet_sponge` sans notification (`setBlock(..., 2)`) et
  `levelEvent(2001, pos, Block.getId(water))`. Les notifications de voisinage
  des blocs retirés sont différées après le parcours (comme
  `CollectingNeighborUpdater`), ce qui préserve la limite Vanilla de 64 blocs.
  Hook `onPlace`/`neighborChanged` branché dans `world/block/mod.rs`.
- **`WetSpongeBlock.onPlace`** : en dimension ultra-chaude (Nether),
  l'éponge mouillée redevient `sponge` (`setBlock(..., 3)`), émet
  `levelEvent(2009)` (8 particules `CLOUD`) et joue `block.fire.extinguish`
  (volume 1,0, pitch `(1 + rand·0,2) × 0,7`).
- **`world/block_entity/dispenser.rs`** : nouvel événement de niveau
  `DispenserLevelEvent::WetSpongeDry` + émetteur `emit_wet_sponge_dry_event`.
- **`render/particles.rs`** : nouveau type `ParticleKind::Cloud` manquant
  (`ParticleTypes.CLOUD`, `PlayerCloudParticle.NormalProvider`) : textures
  `cloud.json` (`generic_7 → generic_0`), friction 0,96, gravité nulle, durée
  17..65, taille 0,375..0,75, gris `1 − rand·0,3` par particule, alpha 1.
- **`app/frame.rs`** : traite l'événement `2009` (8 nuages à
  `(x+rand, y+1,2, z+rand)`) ; le son `block.fire.extinguish` passe par
  `World::pending_block_sounds`.
- **Tests** : 9 nouveaux tests `world::block::sponge::tests` (absorption,
  profondeur 6, plafond 64, mur non-eau, plantes, waterlogging, séchage
  Nether/Overworld, pose via `block_neighbor_update`) et
  `render::particles::tests::particule_nuage_cloud_fidele` ; `sponge` 10,
  `render::weather` 19, `render::particules` 19 verts.

### Moteur météo : reconstruction des colonnes sans allocation par déplacement
- **`render/weather.rs`** : nouveau `WeatherScratch` et
  `build_columns_with_light_into` (pluie et neige écrites dans quatre `Vec`
  réutilisés), builder historique conservé comme enveloppe allouante
  équivalente ; table `rain_size_arrays` mise en cache dans `OnceLock`
  (plus de 1024 `sqrt` ni de deux `Vec` par reconstruction) ;
  `WeatherRenderer` réutilise ses tampons de géométrie, de positions/lumières
  de colonnes et une grille plate `(2r+1)²` au lieu d'un `HashMap<(x,z),u8>`
  à chaque déplacement de 2 blocs ; téléversement GPU en deux tranches
  (pluie, neige) sans assemblage combiné.
- **Mesure reproductible** (`bench_meteo_colonnes_tampons_reutilises`, ignoré,
  500 reconstructions rayon 10 pluie+neige, meilleur sur 3) : **8,189 ms →
  7,301 ms** (×1,12) et suppression des allocations par reconstruction.
- **Tests** : nouveau
  `scratch_into_equivaut_au_builder_et_reutilise_les_tampons` (égalité stricte
  sommets/indices/colonnes, capacités conservées) ; `render::weather::tests`
  19 passés (1 ignoré).

### Dripstone et chaudrons : événements de niveau 1504/1045/1046/1047 et `BLOCK_CHANGE`
- **`world/block/dripstone.rs`** : `maybe_transfer_fluid` émet désormais
  `GameEvent.BLOCK_CHANGE` au bloc source lors de `mud → clay` (contexte sans
  entité, état argile), puis `levelEvent(1504)` à la pointe de la stalactite
  (goutte suspendue eau/lave), dans les deux branches (argile et chaudron),
  comme `PointedDripstoneBlock.maybeTransferFluid` (l. 150-196).
- **`world/block/cauldron.rs`** : `scheduled_tick` (goutte reçue) émet
  `GameEvent.BLOCK_CHANGE` sur l'état résultant puis `levelEvent(1047)` (eau)
  / `1046` (lave) (`CauldronBlock`/`LayeredCauldronBlock.receiveStalactiteDrip`) ;
  `lower_water` (`lowerFillLevel`) et la fonte au feu de la neige poudreuse
  émettent aussi `BLOCK_CHANGE`. En-tête corrigé : le chaudron n'appelle pas
  `Block.pushEntitiesUp` en 1.20.1.
- **`world/block_entity/dispenser.rs`** : `DispenserLevelEvent` accueille
  `DripstoneDrip { pos, lava }`, `PointedDripstoneLand { pos }` et
  `CauldronDrip { pos, lava }`, avec les émetteurs
  `emit_dripstone_drip_event`, `emit_pointed_dripstone_land_event`,
  `emit_cauldron_drip_event`.
- **`app/frame.rs`** : la goutte `1504` est créée en `DrippingDripstoneWater`/
  `DrippingDripstoneLava` à `(x+0.5, y+0.25, z+0.5)` (formule Vanilla) ; les
  sons locaux 1045/1046/1047 sont joués en volume 2,0 avec pitch
  `0.9 + rand×0.1`.
- **`app/gameplay.rs`** : `update_falling_blocks` émet le son
  `PointedDripstoneLand` (1045) quand une stalactite `pointed_dripstone` se
  brise à l'atterrissage avec `doEntityDrops` (`onBrokenAfterFall`).
- **`audio/footsteps.rs`** : nouveaux `SoundEvent::PointedDripstoneLand`,
  `PointedDripstoneDripLavaIntoCauldron`,
  `PointedDripstoneDripWaterIntoCauldron` (fichiers et noms `sounds.json`
  exacts, catégorie `Blocks`, repli synthèse).
- **Tests** : nouveaux `transfert_fluide_emet_block_change_et_goutte_1504`,
  `goutte_dans_chaudron_emet_block_change_et_son` et assertions dans
  `spec_gouttes_dripstone_et_miel` ; `dripstone` 11, `cauldron` 15, `audio::footsteps`,
  `dispenser` et modules rendu/particules touchés verts (199 tests ciblés).

### Moteur particules : ticks sans allocation (enfants d'explosion et gouttes)
- **`render/particles.rs`** : `ParticleSystem` conserve trois tampons scratch
  (`explosion_children_scratch`, `drip_spawns_scratch`, `drip_sounds_scratch`) ;
  `tick_explosion_emitters` et la boucle `tick` des gouttes les vident puis
  les réutilisent (`std::mem::take`/`drain`/remise en place) au lieu
  d'allouer trois `Vec` à chaque tick, même sans goutte ni émetteur.
- **Mesure reproductible** (`bench_particules_tick_et_render`, ignoré, 8 000
  particules × 60 frames, meilleur sur 3) : tick **5,449 ms → 4,373 ms**
  (0,091 → 0,073 ms/frame, ×1,25) ; `render_data`/`render_data_into` inchangés.
- **Tests** : nouveau `tick_reutilise_les_tampons_scratch` (goutte suspendue,
  goutte tombante avec son local sur sol pierre, émetteur d'explosion : les
  trois tampons ont une capacité non nulle puis stable, et sont vidés après
  chaque pas) ; `render::particles::tests` 50 passés (1 ignoré).

### Moteur rendu : décorations et reflets reconstruits dans des tampons réutilisés
- **`render/entity/decoration.rs`** : nouveaux `decoration_vertices_into`,
  `build_decoration_vertices_into` et `build_decoration_glint_into` ; les
  builders historiques restent des enveloppes compatibles. Plus aucun `Vec`
  temporaire par décoration (cadre, tableau, cristal/faisceau) ni par frame
  dans `build_decoration_vertices_into` (indices décalés en place sur les
  tampons de sortie).
- **`render/block_entity.rs`** : le `BlockEntityRenderer` conserve
  `decoration_vertices_scratch` / `decoration_indices_scratch` et reconstruit
  le `GlintMesh` des cadres en place (`build_decoration_glint_into`) au lieu
  d'allouer un `Vec` et un mesh par préparation.
- **`render/passes.rs`** : `set_armor_stands` compare la liste entrante à la
  précédente (même court-circuit par valeur que `set_data`/`set_decorations`)
  et réutilise son tampon sans `to_vec()` par frame.
- **Mesure reproductible** (`bench_decoration_into`, ignoré, 300 décorations
  cadres+tableaux × 60 frames, meilleur sur 3) : **22,808 ms → 21,348 ms**
  (×1,07) et suppression des allocations par décoration/frame.
- **Tests** : nouveau `decoration_into_equivaut_aux_builders_et_reutilise_les_tampons`
  (égalité stricte sommets/indices/reflet, capacités conservées, tampon vidé
  identique au builder unitaire) ; `render::entity::decoration` + modules
  touchés verts.

### Gameplay : événements `BLOCK_CHANGE` du feu de camp et statistique de cloche par projectile
- **`world/block_entity/campfire.rs` / `world/block_entity/mod.rs`** :
  `CampfireState::tick` renvoie le nombre d'aliments terminés ce tick ;
  `tick_with_world_items_carts` émet un `GameEvent.BLOCK_CHANGE` par aliment
  cuit (`CampfireBlockEntity.cookTick`, l.57, contexte `Context.of(state)`
  sans entité) — les capteurs/hurleurs sculk et le journal de vibrations le
  reçoivent désormais.
- **`app/gameplay.rs`** : `use_campfire` émet `GameEvent.BLOCK_CHANGE` après un
  `placeFood` réussi (`CampfireBlockEntity.placeFood`, l.159). L'en-tête du
  module et celui de `waterlog`/`chorus` sont alignés sur le code réel.
- **`app/mobs.rs`** : un impact de projectile sur une cloche incrémente
  `Stats.BELL_RING` seulement si le projectile appartient au joueur
  (`BellBlock.onProjectileHit` → `onHit(..., player, true)`) ; les effets
  différés de `world::projectile_hit` (`bell_rings`, `target_hit`) sont
  consommés de bout en bout.
- **Tests** : nouveau
  `cuisson_retourne_le_nombre_cuit_et_emet_block_change` (retour de `tick`,
  événement BLOCK_CHANGE journalisé, drop cuit) ; assertions ajoutées à
  `feu_de_camp_pose_eteint_et_rallume` (vibration `BLOCK_CHANGE`) et
  `projectile_impact_cible_bougie_et_cloche_dans_update_projectiles`
  (`bell_ring` +1). Modules : campfire 26, projectile_hit 8, gameplay/mobs
  ciblés verts.

### Moteur random ticks : pré-filtre de palette mémorisé et tampons réutilisés
- **`world/chunk.rs`** : nouveau cache par chunk du pré-filtre `maybeHas`
  (`has_random_tick_candidates`, bits connus/trouvés par slot, invalidé dès que
  la longueur de palette change — la palette étant en ajout seul). Un chunk
  sans bloc candidat n'est plus re-scanné à chaque tick ; `section_has_candidates`
  utilise une table `palette -> bool` sur pile (≤ 256 entrées) au lieu d'un
  `Vec<bool>` alloué à la première interrogation de chaque section.
- **`world/tick.rs` / `world/world.rs`** : `random_tick_pass` réutilise les
  tampons `random_tick_world_scratch` / `random_tick_in_place_scratch` du monde
  d'un tick à l'autre (fin des `Vec` alloués/libérés à chaque tick dès qu'une
  culture pousse ou qu'un comportement monde se déclenche).
- **Mesure reproductible** (`bench_prefiltre_palette_random_ticks`, ignoré,
  289 chunks, palette 120 états sans candidat, verrouillage réel par chunk) :
  **0,1975 ms/tick → 0,0042 ms/tick** (×46,8) pour l'étape de pré-filtre.
- **Tests** : nouveau `cache_palette_random_ticks_invalide_a_l_ajout_d_etat`
  (faux → vrai après ajout d'un état candidat, cohérent avec
  `contains_any_block_sorted`) ; `world::tick::tests` 22 passés (2 ignorés),
  `world::chunk::` 30 passés (4 ignorés).

### Effets : `FactorCalculationData` des `hiddenEffect` conservé et promu (Darkness)
- **`entity/effect.rs`** : chaque maillon `EffectChain` porte désormais son
  propre `FactorData` (`MobEffectInstance.factorData`). La sérialisation NBT
  récursive écrit `FactorCalculationData` dans chaque compound `HiddenEffect`
  (et non plus sur la seule tête visible), `from_nbt` relit chaque rampe,
  et le relais à l'expiration de la tête visible (`setDetailsFrom`) transfère
  la rampe du maillon caché promu. Seule la tête visible voit sa rampe
  avancer par tick, comme Vanilla.
- **Tests** : nouveau `hidden_darkness_factor_data_conserve_et_promu`
  (création d'un caché, écriture/lecture NBT d'égalité stricte, promotion et
  premier pas de rampe) ; `entity::effect::tests` **24 passés**.

### Moteur lumière : tampons de préparation des grilles focus recyclés
- **`world/light.rs`** : `prepare_focus` réutilise un pool thread-local borné
  (16 entrées, ~3 Mio max) de `FocusBuffers` (`light`, `filter`, table de
  palette `(filtre, émission)`, `emitted`, `writes`) et recycle les tampons de
  chaque lot après application dans `compute_light_pass`. Fini les deux
  `Box<[u8]>` de 98 Kio + listes allouées/libérées par chunk à chaque flush de
  lumière (streaming : 4 chunks/lot, 8/frame). Les tables de filtre/émission
  par palette sont calculées une fois par chunk dans un tampon réutilisé au
  lieu de deux `Vec` temporaires.
- **Mesure reproductible** (`bench_light_flush_chunks`, ignoré, 64 chunks 8×8,
  meilleur sur 5) : **1,785 ms/chunk → 1,745 ms/chunk** (×1,02) et surtout
  suppression des allocations de 196 Kio × 64 par flush complet.
- **Tests** : `world::chunk::light::tests` 17 passés (3 ignorés).

### Moteur rendu : lots d'entités reconstruits dans un scratch réutilisé
- **`render/entity/mod.rs`** : nouveau `EntityBatchScratch` (`build`) et
  `entity_layer_batches_into` ; le slab de sommets/indices, les clés de
  texture, les tables de recherche, les listes par texture et les tampons de
  sortie (`vertices`, `indices`, `batches`) sont conservés d'une
  reconstruction à l'autre au lieu d'être alloués à chaque frame.
  `entity_layer_batches` reste l'enveloppe compatible.
- **`render/mod.rs` / `render/passes.rs`** : le `Renderer` conserve un
  `entity_batch_scratch` ; les armor stands et la conversion UV de l'atlas GUI
  sont écrits directement dans ses tampons, puis seules les plages de lots
  sont échangées avec le champ persistant `entity_layer_batches`.
- **Mesure reproductible** (`bench_entity_layer_batches_200`, ignoré, 200
  entités variées, meilleur sur 5×20) : **1,142 ms/appel → 1,094 ms/appel**
  (×1,04) avec scratch réutilisé, et suppression des allocations par frame
  (slab, maps, listes).
- **Tests** : nouveau `scratch_reutilise_equivaut_aux_lots_sans_allocation`
  (listes différentes puis vide, aucun résidu) ; `render::entity::tests`
  **25 passés** (1 ignoré).

### Rendu particules : ticks dédiés, `pickSprite` et animation exacte des frames
- **`render/particles.rs`** : `BubbleColumnUp` est retirée hors de l'eau
  (`FluidTags.WATER`, bloc waterloggé compris) ; `CurrentDown` suit la spirale
  `xd/zd += 0,6·cos/sin(angle)`, `*= 0,07`, sans collision ni gravité, et
  disparaît hors eau ou au sol ; `CherryLeaves` applique la dérive latérale
  `cos/sin(particleRandom·60°)·2·f^1,25·0,0025`, la gravité directe `7,5e-4`,
  la rotation `rotSpeed`/`spinAcceleration`/`roll` et le retrait au sol ou
  lorsque `xd`/`zd` est bloqué. Champs `sprite`/`roll`/`spin`/`spin_accel`/
  `particle_random` sur `Particle`, transmis dans `ParticleRenderData`.
- **Frames de sprite** : `SpriteSet.get(get(age, lifetime))` exact
  (`floor(age01 × (len − 1))`) ; `pickSprite` tire une frame à la naissance
  pour portail (generic 0..7), table d'enchantement (sga_a..sga_z), portail
  inversé/mycélium (generic 0..7) et pétales de cerisier (cherry 0..11) ;
  mycélium teinté gris `0,2..0,3` au lieu de `0,25` fixe. `roll` du cerisier
  appliqué au quad GPU.
- **Tests** : `pick_sprite_et_couleur_mycelium`,
  `ticks_dedies_bulle_courant_et_cerisier`, `textures_vanilla_et_animation`
  et `render::particles::tests` (77 passés, 1 ignoré).

### Blocs et block entity : événements de niveau 2001/2005 et capteur sculk calibré fidèles
- **`world/block_entity/dispenser.rs`** : nouveaux points d'émission publics
  `emit_growth_particles(world, pos, count)` (`levelEvent` 1505/2005 via
  `BoneMealItem.addGrowthParticles`, file de particules drainée par
  `app/frame.rs`) et `emit_block_break_level_event(world, pos, state)`
  (`levelEvent` 2001 `BlockBreak`, particules de destruction + son `SoundType`
  déjà traités par la frame).
- **`world/block/turtle_egg.rs`** : `on_place` émet `levelEvent(2005)` (15
  particules `HAPPY_VILLAGER`, `count = 0`) quand l'œuf est posé sur du sable ;
  `decrease_eggs` émet `levelEvent(2001)` avec l'ancien état au décrément
  `eggs > 1` comme au retrait du dernier œuf (`destroyBlock(pos, false)`) ;
  `random_tick` d'éclosion émet un `levelEvent(2001)` **par œuf** dans la boucle
  Vanilla, avant chaque tortue. Écarts correspondants retirés de l'en-tête.
- **`world/block/scaffolding.rs`** : la destruction par instabilité
  (`destroyBlock(pos, true)` → `levelEvent(2001)`) émet désormais l'événement
  2001 avec l'état d'échafaudage, en plus du son et du butin existants.
- **`world/block_entity/sculk_sensor.rs`** : `CalibratedSculkSensorBlock.
  getActiveTicks()` vaut **10** (et non 30) : nouveau `CALIBRATED_ACTIVE_TICKS`
  et `active_ticks_for(block)`, utilisés à l'activation
  (`receive_vibration`) et à la reprise d'état actif après rechargement. La
  sortie analogique, le filtrage arrière, le `facing` et le rayon 16 restent
  inchangés.
- **Tests** : `evenements_2005_et_2001_de_pose_et_casse` (pose, décrément,
  retrait, éclosion 3 œufs = 3 événements 2001),
  `calibrated_sensor_active_ticks_10`, `scaffolding::tests` (10) et
  `sculk_sensor::tests` (14) verts, `turtle_egg::tests` (8) verts.

### Moteur worldgen : cache de colonnes de biomes quart sans famine ni sérialisation
- **`world/gen/chunk_gen.rs`** : le cache partagé des colonnes de biomes quart
  (`region_biomes` / `biome_quart_column`, utilisées par la décoration) passe
  de `Mutex` à `RwLock` (lectures concurrentes entre workers rayon, verrou
  exclusif réservé aux insertions) et de 16 384 à 131 072 colonnes. Un
  préchargement rayon 32 couvre 71×71 chunks × 4×4 colonnes (80 656 colonnes,
  rayon maximal 40 : 104 976) : l'ancien cache était vidé plusieurs fois et
  les neuf passes de décoration par module 3 recalculent le bruit de biomes
  au lieu de relire les colonnes ; chaque lecture sérialisait en plus tous les
  workers. Les colonnes restent bit-à-bit identiques (`biome_at_quart`), seule
  la réutilisation mémoire du cache change.
- **Mesure reproductible** (`chargement_froid_chaud_32`, ignoré, 5 041 chunks,
  rayon de rendu 32, même machine) : froid **53,4 s → 38,2 s** (×1,40), chaud
  **40,9 s → 24,4 s** (×1,67) ; décoration 4 761 chunks **21,0 s → 7,2 s**
  (froid) et **21,0 s → 5,6 s** (chaud), soit **4,41 → 1,17 ms/chunk** à chaud.
  `[DECO-PROFILE]` : biomes 12,83 → 0,07 ms/chunk à chaud (features inchangées
  à 4,5 ms/chunk).
- **Tests** : `biome_quart_column_matches_point_sampling_seed91`,
  `region_biomes_matches_direct_sampling`,
  `biome_column_cache_is_isolated_per_seed_and_dimension`,
  `parallel_generation_matches_serial` et `world::gen::tests_presets` verts.

### Moteur boucle de rendu : lectures lumière/blocs sans allocation par frame
- **`world/world.rs`** : nouveau
  `block_state_light_world_batch_into(positions, out)` (même regroupement par
  chunk et un verrou par chunk que `block_state_light_world_batch`, qui devient
  une enveloppe) ; `get_light_world_batch_into` était déjà disponible.
- **`app/frame.rs` / `main.rs` / `app/mod.rs`** :
  `build_block_entity_render_data_partial_into` remplit des tampons réutilisés
  (positions, lignes bloc+état+lumière, sortie) ; `App` conserve trois tampons
  de frame (`frame_scratch_positions`, `frame_scratch_lights`,
  `frame_scratch_block_rows`) consommés par les items au sol, les mobs, les
  projectiles/véhicules/laisses et les block entities. Fini les `Vec` de
  positions et de résultats alloués à chaque frame pour ces lectures groupées.
- **Mesure reproductible** (`bench_block_state_light_batch_into`, ignoré,
  5 000 × 64 lectures sur 4 chunks, minimum sur 3 essais) : **4,998 ms** →
  **4,445 ms** (**×1,12**) et suppression des deux allocations par appel ; le
  gain principal est la disparition des allocations par frame dans
  `App::on_redraw`.
- **Tests** : nouveau
  `block_state_light_world_batch_into_equivaut_et_reutilise` (parité avec
  l'accesseur unitaire, ordre, bords/hors bornes et capacité conservée) ;
  `world::world::tests` **49 passés** (7 ignorés), `app::frame::tests`
  **14 passés**.
### Moteur rendu : préparation des block entities sans allocation par instance
- **`render/block_entity.rs`** : nouveaux
  `block_entity_instances_with_camera_into` (vide et remplit un `Vec`
  réutilisé) et `build_block_entity_mesh_into` (écrit sommets, indices et
  attributs `end_portal` directement à la suite dans trois tampons fournis) ;
  `BlockEntityRenderer` conserve ces tampons d'une reconstruction à l'autre
  (animations, portails, conduit, livre…) au lieu d'allouer trois `Vec` par
  instance puis de recopier/remapper dans un maillage agrégé. Les enveloppes
  publiques existantes (`block_entity_instances_with_camera`,
  `build_block_entity_mesh`) restent inchangées pour les tests et appelants.
  Mêmes sommets/indices/auxiliaires, `glow` et `GameTime` compris.
- **Mesure reproductible** (`bench_prepare_block_entities_rebuild`, ignoré,
  300 entités animées × 60 frames, minimum sur 3 essais) : **42,026 ms** →
  **12,055 ms** (**×3,49**).
- **Tests** : nouveau `mesh_into_identique_et_sans_reallocation` (parité exacte
  avec portail/passerelle mélangés + capacité conservée) ;
  `render::block_entity::tests` **40 passés** (2 ignorés).
### Rendu/audio : sons locaux `animateTick` fidèles (ancre, colonne à bulles, feu, bougie, portail, feu de camp)
- **`render/particles_ambient.rs`** : nouveaux sons locaux
  `RESPAWN_ANCHOR_AMBIENT` (ancre chargée, `nextInt(100) == 0`, centre du bloc ;
  tirage du son placé **avant** les coordonnées de la particule comme dans
  `RespawnAnchorBlock.animateTick`) et `BUBBLE_COLUMN_UPWARDS_AMBIENT` /
  `BUBBLE_COLUMN_WHIRLPOOL_AMBIENT` (`nextInt(200) == 0`, volume
  `0,2 + rand×0,2`, pitch `0,9 + rand×0,15`, position du coin du bloc).
  `AmbientSoundEvent` porte désormais `volume`/`pitch` (multiplicateurs
  d'instance) et les ambiances existantes transmettent leur tirage Vanilla :
  feu de camp (`0,5+rand`, pitch `rand×0,7+0,6`), bougie/feu (`1+rand`,
  pitch `rand×0,7+0,3`), portail (`0,5`, pitch `rand×0,4+0,8`).
- **`audio/footsteps.rs`** : nouveaux `SoundEvent::RespawnAnchorAmbient`,
  `BubbleColumnUpwardsAmbient`, `BubbleColumnWhirlpoolAmbient` (noms et
  fichiers `sounds.json`/`assets` 1.20.1 exacts) ; les volumes/pitch médians
  codés en dur dans les specs de `FireAmbient`, `CandleAmbient`,
  `PortalAmbient`, `CampfireCrackle` repassent à 1,0 pour ne pas multiplier
  deux fois le tirage d'instance.
- **`app/frame.rs`** : mappe les nouveaux sons et joue tous les
  `AmbientSoundEvent` via `AudioEngine::play_at_varied`.
- **Écarts documentés** : aucun comportement inventé ; les sons de
  `RespawnAnchorBlock`/`BubbleColumnBlock` sont ceux de `animateTick` 1.20.1.
- **Tests** : `render::particles_ambient::tests` **28 passés** dont
  `sons_ambiance_ancre_et_colonne_a_bulles`, `audio::footsteps::tests`
  **28 passés** (dont `nouveaux_evenements_ont_un_son`).

### Moteur streaming : plan de synchronisation des chunks sans allocation
- **`render/draw.rs`** : `plan_chunk_sync_into` remplit trois tampons
  `(add, update, remove)` fournis par le `Renderer` (réutilisés d'une frame à
  l'autre) ; `plan_chunk_sync` reste comme enveloppe compatible. Dans
  `sync_chunk_meshes`, l'ensemble de déduplication des candidats
  (`upload_queued`) et les trois tampons du plan vivent sur le `Renderer` :
  plus aucune `HashSet` ni `Vec` allouée par frame de streaming.
- **Mesure reproductible** (`bench_plan_chunk_sync_4000`, ignoré, 4 000
  sections, 32 mises à jour + 8 retraits + 8 ajouts, minimum sur 5 essais ×
  200 appels) : **0,218 ms** → **0,214 ms** (×1,02) pour le seul plan ; le gain
  principal est la disparition des allocations par frame pendant le streaming.
- **Tests** : `render::draw::translucent_sort_tests` verts.

### Moteur rendu : couches d'entités sans clones intermédiaires ni allocations par calque
- **`render/entity/mod.rs`** : `entity_layers_ext` et `entity_layer_batches`
  partagent désormais un même parcours (`prepare_entity` →
  `visit_entity_layers_scratch`) qui construit la géométrie de base une seule
  fois dans des tampons réutilisés d'une entité à l'autre. Les overlays qui
  reprennent la géométrie de base (selle, yeux d'Enderman, creeper chargé,
  fissures de golem, variantes) émettent directement des emprunts à cette
  couche déjà transformée au lieu de cloner sommets et indices par calque ;
  les transformations finales (panda, lumière, bascule de mort, teinte de
  dégâts, `render_transform`) sont factorisées dans
  `apply_visual_transforms`.
- **`render/entity/model.rs`** : nouveau
  `render_posed_extended_indices` qui ajoute sommets et indices d'un modèle
  dans des `Vec` réutilisables (aucune allocation de `Vec` par modèle/couche).
- **`render/entity/mod.rs`** : `entity_layer_batches` regroupe les calques via
  un slab contigu et des clés de texture internées (recherche par `&str`, sans
  allocation par calque) au lieu d'une `HashMap` de `Vec<EntityLayer>`
  temporaires ; `entity_vertices_ext`/`entities_vertices_ext` ne calculent que
  la couche de base (ni overlays ni équipement).
- **Mesure reproductible** (`bench_entity_layer_batches_200`, ignoré, 200
  entités variées, minimum sur 5 essais × 20 appels) : **1,331 ms** →
  **1,148 ms** par appel (**−13,8 %**, ×1,16), géométrie identique.
- **Tests** : nouveau `chemin_rapide_batches_identique_a_la_reference`
  (parité exacte sommets/indices/plages avec la référence
  `entity_layers_ext` + `batch_entity_layers` sur toutes les familles),
  `render::*` **832 passés** (3 ignorés, benchmarks).

### Tests : difficulté normale dans deux tests d'import Java
- **`app/java_import.rs`** : `mort_mob_importe_droppe_equipement_avec_tag` et
  `nouveau_mob_java_recu_uuid_et_exporte` fixent `worlds.difficulty = 2` :
  depuis le port de `Mob.checkDespawn`, la difficulté Paix par défaut de
  `App::new` purgéait le zombie mort ou vivant avant l'assertion (comportement
  Vanilla). Aucun changement du comportement moteur.

### Moteur mesher asynchrone : sections groupées par fenêtre de runs (×2,2)
- **`world/mesher/mod.rs`** : nouveau `GreedyMesher::mesh_window_with_borders`
  qui maille une fenêtre alignée de `RUN_SECTIONS` (4 sections / 64 blocs) en
  un seul balayage avec les teintes de biome calculées une seule fois et
  renvoie un mesh par section (vide à son origine exacte comprise).
- **`world/world.rs`** : le coordinateur de l'`AsyncMesher` regroupe les jobs
  par colonne (une prise de verrou de chunk par colonne au lieu d'une par
  section) puis par fenêtre de runs ; une section isolée garde
  `mesh_section_with_borders`, plusieurs sections d'une même fenêtre passent
  par `mesh_window_with_borders`. Fin de la redondance ×4 du scan de 64 blocs
  pendant le chargement/streaming.
- **Mesure reproductible** (`bench_mesh_window_vs_sections`, ignoré) : sur 16
  colonnes de terrain réel, sections isolées **92,56 ms** → fenêtres groupées
  **41,75 ms** (**×2,22**), nombre de quads identique.
- **Tests** : `mesh_window_with_borders_identique_aux_sections_isolees` et
  `async_mesher_fenetre_groupee_identique` verts, `async_mesher` **3 passés**.

### Moteur lumière et boucle de jeu : sources sparse et lectures groupées sans allocation
- **`world/light.rs`** : `FocusGrid` ne porte plus de tableau `emission` de
  98 Kio par chunk ; `prepare_focus` collecte les seules sources émettrices
  `(index, émission)` pendant la copie du filtre, et `compute_focus` démarre le
  BFS blocklight depuis cette liste sans re-scanner les 98 304 voxels. Mémoire
  en vol réduite (lot de 256 chunks : −24 Mio) et un balayage complet supprimé
  par chunk éclairé.
- **`world/world.rs`** : `get_light_world_batch_into` et
  `block_state_light_world_batch` abandonnent la `HashMap<(i32,i32), Vec<…>>`
  (une allocation par chunk touché et par frame) au profit d'un tampon
  `Vec<LightQueryEntry>` thread-local réutilisé, trié par clé de chunk, avec
  un seul verrou par chunk. Nouveau benchmark ignoré
  `bench_light_world_batch` : sur 2 048 positions dans 4 chunks, **7,88 ms →
  3,46 ms** (×2,27) sur 200 passages.
- **Tests** : `light::tests` **17 passés** (2 ignorés), `batch` **4 passés**
  (2 ignorés), `bench_light_world_batch` vert.

### Gameplay : poudre de béton, coraux morts hors de l'eau et étiquette sur porte-armure
- **`world/block/concrete_powder.rs`** (nouveau) : port de `ConcretePowderBlock`
  1.20.1 — `shouldSolidify`/`touchesLiquid` (eau dans la case ou voisin d'eau
  non pleine sur la face regardant la poudre), `getStateForPlacement` (pose
  directe en `<couleur>_concrete`), `onLand` (béton à l'atterrissage si
  l'ancien état est de l'eau ou contact d'eau), `updateShape` par
  `block_neighbor_update` (conversion dès qu'une eau arrive au contact).
  `FallingBlock::tick` détecte la chute dans l'eau (`flag1` de
  `FallingBlockEntity.tick`) et `App::update_falling_blocks` pose et fige la
  poudre même si le dessous est libre.
- **`world/block/coral.rs`** (nouveau) : port de `CoralBlock`, `CoralPlantBlock`,
  `CoralFanBlock` et `CoralWallFanBlock` — `scanForWater` (waterlogged ou eau
  dans un voisin, blocs waterlogged compris), `onPlace`/`updateShape`
  planifient `60 + rand(40)` ticks hors de l'eau, `tick` remplace par
  `dead_<nom>` (`waterlogged=false`, `facing` conservé pour l'éventail mural),
  `canSurvive` (support plein dessous ou face arrière pour le mur),
  `getStateForPlacement` (`waterlogged` = eau source amount 8, choix du
  `facing` mural via les directions du joueur). Branché dans `App::place_block`
  et `placement_can_survive`.
- **`app/gameplay.rs`** : `NameTagItem.interactLivingEntity` sur un porte-armure
  (`custom_name` posé, une étiquette consommée même en créatif ; une étiquette
  sans nom reste un PASS) — remplace le refus documenté.
- **Écarts documentés** : PRNG xorshift du moteur pour les délais de corail ;
  destruction du corail sans support sans dépôt de butin (convention des autres
  blocs) ; `getDustColor` reste la table de couleurs de carte existante.
- **Tests** : `world::block` **205 passés** (2 ignorés), dont
  `concrete_powder::tests` (2) et `coral::tests` (3), `falling_block` 13
  passés, `app::gameplay::tests::etiquette_renomme_un_porte_armure` vert.

### Gameplay : bruits de pas et événements `STEP`/`SWIM` fidèles à `Entity.move`
- **`physics/player.rs`** : nouveaux champs `PlayerPhysics::move_dist`
  (`Entity.moveDist`), `next_step` (`Entity.nextStep`, initial 1,0),
  `crystal_sound_intensity`/`last_crystal_sound_tick` et file
  `pending_step` (`StepTrigger`/`StepSoundCue`/`StepGameEvent`). À chaque tick,
  `record_movement_step` reproduit `Entity.move` : `moveDist += distance × 0,6`
  (composante Y comptée seulement sur bloc grimpable), émission uniquement si
  `Player.getMovementEmission()` n'est pas `NONE` (vol créatif ou accroupi au
  sol), déclenchement dès `moveDist > nextStep` et non plus sur un minuteur
  fixe (`step_timer` supprimé de `App`), `getOnPos`/`getOnPosLegacy` calculés
  en f64 (en f32, `300.0 - 1e-5` s'arrondit à `300.0`), puis
  `vibrationAndSoundEffectsFromBlock` avec les deux positions, `nextStep =
  floor(moveDist) + 1`, repli `isInWater` → natation + `GameEvent.Swim`.
  Sons `Player.playStepSound` : combinaison `INSIDE_STEP_SOUND_BLOCKS`/
  `COMBINATION_STEP_SOUND_BLOCKS` (tapis, neige, racines, pétales, etc. —
  son normal du dessus + son étouffé ×1/3 volume/×0,8 pitch du support),
  eau (bruit de nage + pas étouffé), tintement d'améthyste
  (`CRYSTAL_SOUND_BLOCKS`, délai 20 ticks, intensité `×0,997^Δt + 0,07`).
- **`app/gameplay.rs`** : `update_footsteps()` consomme les pas de la physique
  et traduit chaque `StepSoundCue` en `SoundEvent` (pas de bloc, `Swim`,
  `AmethystBlockChime` avec pitch aléatoire Vanilla) et émet
  `GameEvent::Step` (état affecté) ou `GameEvent::Swim`.
- **Tests** : `physics::player` **70 passés** (nouveaux
  `pas_declenche_en_distance_avec_son_et_evenement_step`,
  `accroupi_et_vol_creatif_silencieux`, `combinaison_tapis_et_bloc_support`,
  `tintement_amethyste_avec_delai_de_20_ticks`).

### Moteur rendu et physique : éclairage groupé des particules/météo et grille de collision partagée
- **`world/world.rs`** : `get_light_world_batch` regroupe désormais les
  positions par chunk dans une `HashMap` (O(n) au lieu d'une recherche linéaire
  par position) ; nouvelle variante `get_light_world_batch_into(positions, out)`
  qui réutilise le tampon d'appel (plus d'allocation `Vec<u8>` par frame).
- **`render/particles.rs`** : `ParticleRenderer::prepare` rassemble les
  positions des particules (jusqu'à 16 384) et échantillonne leur lumière en
  **un seul lot** par chunk via `get_light_world_batch_into`, au lieu d'un
  verrou de chunk par particule. Tampons `light_positions_scratch`/
  `light_scratch` réutilisés chaque frame. Nouvelle fonction pure
  `fill_particle_instances_lit` (les tests existants gardent la variante à
  closure). Tests : nouveau `fill_particle_instances_lit_indexe_les_lumieres`,
  `render::particles` **73 passés** (1 ignoré).
- **`render/weather.rs`** : `WeatherRenderer::prepare` pré-échantillonne la
  lumière de toutes les colonnes de pluie/neige (rayon `rain_radius`) en un lot
  par chunk avant `build_columns_with_light` ; un seul verrou par chunk touché
  au lieu d'un par colonne. Tests : `render::weather` **18 passés**.
- **`physics/collision.rs`** : `sweep_movement_ctx` pré-lit **une seule**
  grille d'états (union des boîtes des trois axes, `SweepGrid`) au lieu d'un
  `fill_states_box` par axe (Y, puis horizontal dominant, puis second
  horizontal) ; repli inchangé au-delà de `SWEEP_GRID_MAX_CELLS`. Bénéficie aux
  mobs, particules, items au sol, TNT, blocs tombants et wagons. Nouveau test
  `grille_partagee_equivaut_balayage_par_axe` et benchmark reproductible
  `bench_balayage_partage_vs_par_axe` (mesuré : **553 ns vs 728 ns** par
  déplacement, **×1,32**). Tests : `physics::collision` **22 passés** (1 ignoré),
  `get_light_world_batch_equivaut_get_light_world` vert.

### Moteur rendu : cache d'ordre des sections sans re-tri ni hachage par frame
- **`render/mod.rs`** : nouveau compteur `ChunkRenderer::chunk_layout_revision`
  distinct de `chunk_data_revision` ; seule une **disposition** modifiée
  (ajout/retrait de section, remplacement en échec, `clear`) l'incrémente.
- **`render/draw.rs`** : `sync_chunk_meshes`/`upload_chunk_mesh` et
  `update_chunk_mesh` remplacent désormais une section **en place** via
  `push_restoring_index` (`swap_remove` puis échange avec la fin) au lieu de
  retirer/empiler : l'index et l'ordre de `chunk_data` sont conservés pour un
  simple re-maillage, donc `ChunkOrderCache::ensure` n'est plus invalidé par un
  upload de géométrie. `cull_chunks` lit directement `chunk_layout_revision` :
  plus de parcours O(sections) + hachage FNV de toutes les clés à chaque frame.
- **Tests** : `render::` **830 passés** (2 ignorés), dont nouveau
  `render::draw::tests::remplacement_en_place_conserve_l_ordre_de_chunk_data`.

### Apparition naturelle : équipement, enchantements et attributs de spawn fidèles
- **`entity/mob.rs`** : nouveaux helpers de `finalizeSpawn` (1.20.1) :
  - `spawn_generic_armor_slots` (`Mob.populateDefaultEquipmentSlots`) : tirage
    `nextFloat < 0,15 × special`, palier `nextInt(2)` + 3 × `nextFloat < 0,095`,
    boucle `feet`→`legs`→`chest`→`head` avec arrêt `nextFloat < (hard ? 0,1 :
    0,25)` et `Mob.getEquipmentForSlot` (cuir/or/mailles/fer/diamant) ;
  - `spawn_zombie_weapon` (`Zombie.populateDefaultEquipmentSlots`) :
    `nextFloat < (hard ? 0,05 : 0,01)` puis `nextInt(3)` épée en fer (`0`) sinon
    pelle en fer ;
  - `spawn_enchant_equipment` (`Mob.populateDefaultEquipmentEnchantments`) :
    arme (`nextFloat < 0,25 × special`, niveau `5 + special × nextInt(18)`),
    puis armure `feet`→`head` (`nextFloat < 0,5 × special`), via
    `EnchantmentHelper.enchantItem(..., false)` (`enchant_item_with_levels`) ;
  - `handle_zombie_spawn_attributes` (`Zombie.handleAttributes`) : base
    `SPAWN_REINFORCEMENTS_CHANCE` (`nextDouble × 0,1`, forfait 0 sans tirage
    pour `ZombifiedPiglin`), recul `nextDouble × 0,05` (addition), portée de
    suivi `nextDouble × 1,5 × special > 1` (multiplication totale), chef
    (`nextFloat < special × 0,05`) : renforts, `MAX_HEALTH` ×
    `(1 + nextDouble × 3 + 1)`, `canBreakDoors` forcé (sauf `Drowned`) ;
  - `apply_halloween_head` (`Zombie`/`AbstractSkeleton`) : tête vide, 31/10,
    `nextFloat < 0,25` → lanterne de citrouille (`nextFloat < 0,1`) ou citrouille
    sculptée, chance de drop d'armure tête 0.
- **`entity/spawn.rs`** : `finalize_natural_spawn` exécute ces étapes dans
  l'ordre Vanilla pour la famille zombie (armure commune pour
  Zombie/Husk/ZombieVillager, arme déjà tirée pour `Drowned`, épée en or pour
  `ZombifiedPiglin`, enchantements pour tous) et ajoute la branche
  `AbstractSkeleton` (armure commune + enchantements + `canPickUpLoot`
  `nextFloat < 0,55 × special` + Halloween ; `WitherSkeleton` sans armure ni
  enchantement). Le squelette compagnon d'araignée passe aussi par
  `finalizeSpawn` (ordre Java avant les effets d'araignée). Date d'Halloween
  calculée en UTC (`current_utc_month_day`).
- **Écarts documentés** : date UTC au lieu de la date locale Java ; UUID fixes
  des modificateurs permanents (pas d'UUID aléatoires) ; l'équipement de base de
  `apply_spawn_equipment` reste tiré dans `Mob::new` (avant `finalizeSpawn`).
- **Tests** : `entity::spawn::tests` **32 passés** (nouveaux
  `finalize_spawn_zombie_et_squelette_equipement_enchantements_attributs`,
  `tete_halloween_conditionnelle_et_sans_tirage_hors_date`),
  `app::mobs::tests` **114 passés** (1 ignoré).


### Moteur rendu/IA : lumière des entités par lots et sorties rapides des contextes de tick
- **`world/world.rs`** : nouveau `World::get_light_world_batch(&[(i32,i32,i32)])`
  — variante groupée de `get_light_world` (regroupement par chunk, un seul
  verrou par chunk touché, résultat dans l'ordre d'entrée, `FULL_SKY` hors
  bornes/chunk absent).
- **`app/frame.rs`** : échantillonnage lightmap des items au sol, des mobs
  visibles et de toutes les entités non-vivantes (projectiles, laisses
  attachée/support, TNT amorcé, blocs tombants, orbes d'XP, bateaux, wagonnets)
  passe par `get_light_world_batch` en une seule passe par frame au lieu d'un
  hachage + verrou par entité/segment.
- **`entity/ai/mod.rs`** : sorties rapides sans allocation ni balayage O(n²)
  dans `assign_evoker_context` (sans Evoker), `assign_iron_golem_targets`
  (sans golem de fer), `assign_snow_golem_targets` (sans golem de neige) et
  `assign_parents` (adultes effacés puis retour immédiat sans bébé).
- **`entity/breeding.rs`** : `assign_mates` efface `mate_pos` puis ne construit
  l'instantané que des mobs éligibles (`in_love` actif) ; sans partenaire
  possible (< 2), aucune allocation ni double boucle (ordre des ex æquo
  conservé).
- **Tests** : `world::world` **47 passés** (5 ignorés, nouveau
  `get_light_world_batch_equivaut_get_light_world` : bords de chunk, chunks
  absents, y hors bornes, doublons), `app::frame` **20 passés** (3 ignorés),
  `entity::ai` **33 passés** (1 ignoré), `entity::breeding` **35 passés**.

### Gameplay et blocs : fidélité des cultures, vibrations, crédit joueur et extinction par potion
- **Cultures** (`world/block/crops.rs`, `neighbor_update`) : `CropBlock.canSurvive`
  complet — le support `farmland` **et** la lumière suffisante
  (`getRawBrightness >= 8 || canSeeSky`, même convention que `pitcher_crop` :
  max ciel/bloc du chunk ou ciel 15) sont vérifiés au `updateShape` ; poser un
  toit au-dessus d'un blé l'arrache désormais immédiatement.
- **Grande dripleaf** (`world/block/big_dripleaf.rs`, `set_tilt`) :
  `GameEvent.BLOCK_CHANGE` émis sur les bascules `causesVibration()`
  (`none`/`partial`/`full`, jamais `unstable`) au centre du bloc, comme
  `BigDripleafBlock.java:217-219` ; capteurs et hurleurs sculk réagissent.
- **Crédit joueur borné à 100 ticks** (`entity/mob.rs`) :
  `Mob::hurt_by_player_time` (`LivingEntity.lastHurtByPlayerTime`) décompté
  dans `Mob::tick` (`baseTick`), `hurt_by_player` retombe à `false` à
  expiration ; `hurt_from_player` et les projectiles du joueur réarment le
  timer via `Mob::mark_hurt_by_player` (butin `killed_by_player`/Looting,
  Bad Omen, catalyseur sculk ne restent plus crédités indéfiniment).
- **Potion d'eau** (`app/mobs.rs`, `ThrownPotion.dowseFire`) : extinction
  fidèle — feu de camp : son `block.fire.extinguish` (0,5 / `2,6 ± 0,8`),
  20 gerbes de fumée (`CampfireBlock.dowse`), `dowse()` du block entity et
  `GameEvent.BLOCK_CHANGE` ; bougie : fumée aux `PARTICLE_OFFSETS`, son
  `block.candle.extinguish` (1,0/1,0) et `BLOCK_CHANGE` (les feux de camp
  testés recevaient auparavant `lit=false` sans son ni particules).
- **Tests** : `world::block::crops` **12 passés** (nouveau
  `culture_supprimee_dans_l_obscurite_et_conservee_avec_lumiere`),
  `world::block::big_dripleaf` **5 passés** (nouveau
  `bascules_emettent_la_vibration_block_change`), `entity::mob::tests` (nouveau
  `credit_joueur_expire_apres_100_ticks`), `app::mobs` **114 passés** (dont
  `eau_eteint_les_feux`/`eau_eteint_bougie_avec_son_et_fumee`),
  `world::game_event` **5 passés**.

### Moteur : poussée des fluides — lectures groupées par chunk
- **`physics/fluid.rs`** (`update_fluid_height_and_do_fluid_pushing`) : les
  états lus par `fluid_height`/`get_flow` (cellule, dessus, 4 voisins
  horizontaux, dessous/faces de chute) sont chargés une fois dans une grille
  étendue d'un bloc via `World::fill_states_box` (un verrou par chunk touché,
  tampon pile de 2048 cellules, repli voxel pour les AABB géantes), au lieu
  d'environ 8-10 hachages + verrous par cellule de fluide à chaque tick.
  Sémantique Vanilla inchangée (ordre des sommes, dégonflage 0,001, seuils
  `0.4`/`0.0045`, normalisation joueur/mob).
- **Tests** : `physics::fluid` **9 passés** (nouveaux
  `lecture_groupee_equivaut_reference_sur_bord_de_chunk` — équivalence exacte
  avec la référence voxel par voxel sur 4 chunks, eau/lave, joueur/mob — et
  `repli_voxel_grande_aabb`).

### Spawners personnalisés : phantoms (insomnie), patrouilles de pillards, chats de village/hutte
- **`world/custom_spawners.rs`** (nouveau) : portage fidèle de `PhantomSpawner`,
  `PatrolSpawner` et `CatSpawner` (1.20.1) — minuteries (`nextTick`) et ordre
  exact des tirages :
  - `PhantomSpawner` : `60 + randInt(60)` × 20 ticks, `doInsomnia`,
    `skyDarken >= 5`, joueur non spectateur à `y >= sea_level` avec ciel
    visible, `DifficultyInstance.isHarderThan(rand × 3)`, `time_since_rest`
    (`nextInt(j) >= 72000`), position `+20..34` en Y et `±10` en X/Z,
    `isValidEmptySpawnBlock`, lot `1 + randInt(difficulty + 1)` au même point ;
  - `PatrolSpawner` : `12000 + randInt(1200)` ticks, `doPatrolSpawning`, jour
    ≥ 5 et `Level.isDay()` (`skyDarken < 4`), 1 chance sur 5, joueur hors
    village (≤ 2 sections), décalage `±(24..47)`, `hasChunksAt(±10)`, biome
    hors `#without_patrol_spawns`, hauteur
    `MOTION_BLOCKING_NO_LEAVES`, chef (`findPatrolTarget`, deux tirages
    `nextInt(1000)`) puis membres dispersés `nextInt(5) − nextInt(5)`, lumière
    de bloc ≤ 8 et difficulté non paisible ;
  - `CatSpawner` : délai 1200 ticks sous `doMobSpawning`, décalage `±(8..31)`,
    `hasChunksAt(±10)`, position `ON_GROUND` valide, village (POI `HOME`
    occupés à ≤ 48 blocs > 4, plafond 5 chats) ou structure `swamp_hut`
    (plafond 1 chat, pièce contenant le point via le gestionnaire de
    structures).
- **`app/mobs.rs`** : `tick_custom_spawners` dans l'ordre Vanilla
  `Phantom` → `Patrol` → `Cat` → `WanderingTrader`, uniquement en Overworld et
  sous la règle `doMobSpawning` comme `ServerChunkCache.tickChunks` ; création
  des entités (`MobKind::Phantom`, `Pillager`, `Cat`), bannière funeste +
  cible pour le chef de patrouille (`patrol_leader`, `patrolling`), robe de
  chat `DEFAULT_SPAWNS` (9 robes) ou `all_black` en pleine lune
  (`moonBrightness > 0.9`) / hutte des marais avec `persistence_required`.
- **`entity::mob`** : champs `patrolling` / `patrol_target` et
  `removeWhenFarAway` fidèle des raiders (`raid` → jamais ; sinon
  `!patrolling || d2 > 16384`).
- **Statistiques** : `time_since_rest` (`minecraft:time_since_rest`) suivi et
  persisté (`progress.json` / `SavedStatistics`), incrémenté hors sommeil,
  remis à zéro au coucher et à la mort ; ligne General formatée en temps.
- **Écarts documentés** : PRNG xorshift du moteur (ordre des tirages respecté,
  pas les valeurs Java) ; `inhabited_time = 0` pour `getCurrentDifficultyAt` ;
  pas de tirage `nextInt(1)` pour le joueur unique ; `isValidEmptySpawnBlock`
  simplifié (pas de distinction `isBlockDangerous`/tag
  `prevent_mob_spawning_inside`, sources de signal approchées) ;
  `LongDistancePatrolGoal` non porté (les patrouilles gardent leurs buts
  ordinaires) ; comptage des POI limité aux POI chargés.
- **Tests** : `world::custom_spawners` **5 passés** (minuteries/tirages,
  phantom, patrouille avec chef, chat, aides monde), `app::mobs` nouveaux
  `patrouille_pillards_spawner_custom_avec_chef` et
  `spawners_custom_coupes_par_domobspawning` (suites `app::mobs::tests` +
  `entity::spawn::tests` **143 passés**, 1 ignoré), `statistics::tests`
  **25 passés** (nouveau `time_since_rest_incremente_et_se_remet_a_zero`),
  `entity::mob::tests::pillard_patrouille_et_raid_deseepawn` **1 passé**.

### Moteur : déchargement ciblé, collisions groupées, cache d'env et ticks de sections
- **Déchargement des chunks** (`world/world.rs`, `update_around_player`) : au
  lieu de 5 `retain` balayant toutes les sections du monde à chaque
  déchargement, retrait ciblé des `SECTION_COUNT` clés de chaque colonne
  déchargée (`section_mesh_revisions`, `section_meshes`, `meshed_sections`,
  `dirty_sections`, `mesh_requested_sections`, `mesh_complete_chunks`).
  Complexité O(déchargés × sections) au lieu de O(sections totales) ; la
  génération de mesh de section n'est incrémentée que par colonne ayant
  effectivement une révision (même sémantique qu'avant).
- **Collisions** (`physics/collision.rs`, `check_aabb_collision`) : lecture
  groupée des états de la boîte via `World::fill_states_box` (un verrou par
  chunk touché au lieu d'un verrou + hachage par voxel), formes connectées
  (barrières/murets/vitres) résolues depuis la grille de pile avec repli
  `get_state_world` hors boîte — même résultat que l'accesseur voxel par
  voxel (utilisé par `maybe_back_off_from_edge` et `try_step_up_ctx`).
- **Frame** (`app/frame.rs`) : `MC_NO_SYNC_MESH`, `MC_PERF` et `MC_STATS` lus
  une seule fois (`OnceLock`) au lieu d'un `std::env::var` + allocation par
  frame ; le `HashSet` des chunks sales n'est plus construit quand le tick ne
  signale aucune clé (filtré sur ces seules clés, file entière toujours
  consultée).
- **Sections modifiées** (`world/world.rs`, `prepare_changed_sections`) : le
  drapeau `dirty` du chunk et les sections sales sont posés sous le verrou
  déjà pris (plus de second verrou/hachage par section via
  `prepare_section_remesh`).
- **Tests** : nouveau
  `world::world::tests::dechargement_retire_ciblement_les_sections_du_chunk`
  (toutes les maps de sections purgées pour la colonne déchargée, voisin
  conservé) ; `world::world` **48 passés** (5 ignorés), `physics::collision`
  **21 passés** (1 ignoré), `app::frame` **20 passés** (3 ignorés).

### Moteur : lectures bloc+état+lumière des block entities groupées par chunk
- **`World::block_state_light_world_batch`** (`world/world.rs`) : variante
  groupée de `block_state_light_world` pour le rendu des block entities ; les
  positions sont regroupées par chunk (liste à plat, recherche linéaire sur
  les seuls chunks présents) et chaque chunk n'est verrouillé qu'une fois au
  lieu d'un verrou + hachage de chunk par position. Même résultat que
  l'accesseur unitaire (position hors hauteur ou chunk absent → `air`, lumière
  plein ciel) et ordre d'entrée conservé.
- **`app/frame.rs`** : `build_block_entity_render_data_partial` lit bloc, état
  et lumière en un appel groupé par frame (plus de second `Vec` intermédiaire) ;
  suppression des verrous répétés par entrée du snapshot.
- **Mesure reproductible** (`bench_be_lookup_batch`, ignoré, même poste) :
  2048 lectures réparties sur 16 chunks — unitaire **0,027 ms**, groupé
  **0,022 ms** (×1,2 ; jusqu'à davantage sur un registre concentré dans
  quelques chunks).
- **Tests** : nouveau
  `app::frame::block_entity_batch_lookup_tests::batch_lookup_identique_au_lookup_unitaire`
  (égalité stricte avec l'accesseur unitaire, y compris Y hors bornes et chunk
  absent) ; `app::frame` **20 passés** (3 ignorés), `world::world` **53 passés**
  (5 ignorés).

### Rendu : entité affichée et particules des générateurs de monstres (`SpawnerRenderer`)
- **`world::block_entity::spawner`** : rotation cliente fidèle à
  `BaseSpawner.clientTick` dans une table latérale (`spin`/`oSpin`, sans
  invalidation du snapshot des block entities) : hors portée du joueur ou sans
  entité affichée, `oSpin = spin` ; sinon `spin += 1000 / (spawnDelay + 200)`
  modulo 360, à 20 Hz par `App::tick_block_entity_client_animations`. La
  fonction `client_tick_all` retourne les spawners actifs (émission des
  particules `SMOKE` puis `FLAME` à une position aléatoire du bloc) et
  `spin_degrees_at(pos, partial)` fournit `Mth.lerp(partial, oSpin, spin) × 10`.
  Nettoyage de la table sur `forget`/`forget_many`/`forget_kind`/`clear_registry`.
- **`render::entity::EntityVisualData::render_transform`** : transformation
  monde finale optionnelle appliquée à toutes les couches de l'entité après
  `world_transform`/bascule de mort, intégrée à l'empreinte GPU de
  `Renderer::set_entities_with_visuals` (ré-upload dès que la rotation change).
- **`app/frame.rs`** : `build_spawner_display_entities` reproduit
  `SpawnerRenderer.render` : entité par défaut de `SpawnData.id`
  (`state.entity`), transformation `T(bloc) · T(0.5,0,0.5) · T(0,0.4,0) ·
  Ry(spin × 10°) · T(0,−0.2,0) · Rx(−30°) · S(f)` avec
  `f = 0.53125 / max(bbWidth, bbHeight)` si > 1, échelle Giant 6.0 et
  `default_renderer_scale` par espèce (`entity::mob`), lumière du bloc du
  spawner. Le rendu passe par la passe entités existante (modèles/textures
  Vanilla des mobs) ; la passe atlas des block entities n'émet toujours aucun
  quad pour le spawner.
- **Écarts documentés** : le `spawnDelay` client distinct de Vanilla n'est pas
  dupliqué (le moteur n'a qu'un compteur serveur, utilisé pour la vitesse) ;
  l'aléa des particules clientes utilise le flux visuel `ambient_rng` séparé
  au lieu du `Level.random` partagé ; les propriétés NBT `SpawnData` d'entité
  (variantes, équipement, nom) ne sont pas reflétées par l'entité affichée.
- **Tests** : `world::block_entity::spawner::tests` **10 passés** (nouveau
  `client_spin_avance_a_portee_et_s_interpole`), `render::entity` **416
  passés** (nouveau `render_transform_applique_echelle_et_translation`),
  `app::frame::spawner_display_tests` **1 passé**, `block_entity` **406
  passés** (6 ignorés).

### Apparition naturelle : bébés zombies, jockeys poulet/araignée, effets d'araignée et squelettes armés
- **`Zombie.finalizeSpawn` / `ZombieGroupData`** : tirage bébé 5 %
  (`nextFloat() < 0.05`) partagé par le groupe (`zombie_baby`), tirage
  `canPickUpLoot` (`55 % × specialMultiplier`), `canBreakDoors`
  (`supportsBreakDoorGoal` hors Drowned, `special × 0,1`), jockeys poulet
  (`5 %` sur une poule existante vivante/non montée/non montante dans l'AABB
  gonflée `(5, 3, 5)` → `Chicken.isChickenJockey = true` et bébé zombie
  dessus ; sinon `5 %` de créer une nouvelle poule compagnon finalisée à la
  position du zombie et marquée jockey).
- **`Chicken`** : champ `chicken_jockey` persisté NBT `IsChickenJockey`
  (import/export), `removeWhenFarAway = isChickenJockey` (une poule normale
  reste, une poule jockey peut se désépawn) et XP de mort 10 pour un jockey.
- **`Spider.finalizeSpawn`** : squelette cavalier `1 %` (`nextInt(100) == 0`)
  équipé et monté sur l'araignée ; `SpiderEffectsGroupData` en difficulté
  Hard (`10 % × specialMultiplier`) : effet infini vitesse/force/
  régénération/invisibilité partagé par le groupe (`Spider` et `CaveSpider`).
- **Squelettes armés** : `AbstractSkeleton.populateDefaultEquipmentSlots` →
  arc en main (`Skeleton`, `Stray`) ; `WitherSkeleton` → épée en pierre.
- **Bébés non `AgeableMob`** : `MobKind::is_ageable()` (partagé avec
  `entity::spawn`) — un bébé zombie/piglin/hoglin ne grandit plus au tick
  (`AgeableMob.aiStep` réservé aux vrais `AgeableMob`).
- **Écarts restants documentés** : `Zombie.handleAttributes` (bonus de
  résistance/recul/portée/leader, renforts), décorations Halloween, tirage
  d'armes propre à `Zombie`/`AbstractSkeleton` (toujours via
  `apply_spawn_equipment`).
- **Tests** : `entity::spawn::tests` **30 passés** (nouveau
  `finalize_spawn_jockeys_et_effets_araignee`), `entity::mob::tests` **257
  passés** (nouveau `bebe_zombie_ne_grandit_pas_et_chicken_jockey_nbt`),
  `app::mobs::tests` **111 passés** (1 ignoré).

### Désépawn des mobs : `Mob.checkDespawn` fidèle (distance par catégorie, `noActionTime`, Paix)
- **`entity::mob`** : port de `Mob.checkDespawn` / `Mob.removeWhenFarAway` /
  `Mob.requiresCustomPersistence` / `Mob.shouldDespawnInPeaceful` et des
  surcharges 1.20.1 (`WitherBoss`, `EnderDragon`, `Raider`, `Cat`, `Ocelot`,
  `ZombieVillager`, `AbstractFish`, `Axolotl`, `Animal`, `AbstractGolem`,
  `Villager`, `WanderingTrader`, `Allay`, `Warden`…).
  - Champs `Mob::no_action_time` et `Mob::world_sky_darken` ; incréments
    `Monster.updateNoActionTime` (+2 si `getLightLevelDependentMagicValue`
    > 0,5, surcharges Blaze/Vex), `Raider.updateNoActionTime` (+2), remise à
    zéro par `LivingEntity.hurt`, cible joueur/golem d'un raider et
    `Piglin.onCrossbowAttackPerformed`, `Mob.serverAiStep` (+1) ;
  - distance de désépawn par catégorie (`MobCategory::despawn_distance` :
    64 pour `WaterAmbient`, 128 sinon ; `no_despawn_distance` = 32), retrait
    instantané au-delà, tirage 1/800 après 600 ticks sans action, reset sous
    32 blocs ; persistance `PersistenceRequired`/`requiresCustomPersistence`
    (passager, enderman porteur de bloc, poisson/axolotl sorti d'un seau,
    raider en raid, UUID Java conservé par politique d'import) ;
  - Paix : retrait des monstres (exceptions `Piglin`, `Hoglin`, `Shulker`,
    `EnderDragon`, slime de taille 0) ; le Wither n'est retiré qu'en Paix
    (sinon `noActionTime = 0`), le dragon ignore le désépawn.
- **`app::mobs`** : `check_despawn` appelé avant le tick de chaque mob (comme
  `ServerLevel.tickNonPassenger`), avec `sky_darken` du tick ; suppression de
  l'ancien `spawn::despawn_far` (seuils 128/160 et 1/800 non fidèles).
- **Écarts documentés** : jockeys poulet et patrouilles non engendrés
  (`Chicken`/`PatrollingMonster.removeWhenFarAway` simplifiés) ; mobs à UUID
  Java protégés ; cible golem de fer du `Raider` lue via le snapshot de tick.
- **Tests** : `entity::spawn::tests` **29 passés** (nouveaux
  `despawn_a_distance`, `despawn_paisible_et_exceptions`,
  `despawn_persistance_et_surcharges`, `villageois_ne_despawn_pas`),
  `entity::mob::tests` **256 passés** (nouveau
  `no_action_time_increments_et_blessure`), `app::mobs::tests` **111 passés**
  (1 ignoré).

### Moteur météo et ticks : chunks ticking de simulation, cache palette chaudron, tampon de clés
- **`world::tick::collect_tick_chunk_keys`** : liste triée des clés à ticker —
  carré `(2·simulation_distance+1)²` autour de `simulation_center` s'il est
  connu (Vanilla `ServerChunkCache.tickChunks` ne ticke que les chunks
  « ticking »), sinon tous les chunks chargés triés ; tampon
  `World::tick_keys_scratch` réutilisé entre ticks (aucune allocation/tri de
  la carte complète).
- **`precipitation_tick`** et **`ice_and_snow_tick`** restreints aux chunks
  ticking quand un joueur est connu (fidélité + performance : les chunks hors
  distance de simulation ne consomment plus de tirages RNG et ne sont plus
  verrouillés) ; `random_tick_pass` réutilise aussi le tampon et évite le
  clonage d'`Arc` par chunk.
- **`Chunk::cauldron_positions`** : pré-filtre de palette avant le balayage
  des sections (un chunk sans chaudron mémorise une liste vide sans parcourir
  98 304 voxels) ; `precipitation_tick` s'appuie directement sur ce cache.
- **Mesures reproductibles** : `bench_meteo_simulation_carre` (65×65 chunks
  RD 32, carré de simulation 289 chunks) : **0,272 → 0,010 ms/tick (×27,8)** ;
  `bench_precipitation_et_neige` reste à ~0,14 ms/tick (RNG identique).
- **Tests** : `world::block::environment::tests` **15 passés** (nouveau
  `precipitation_et_glace_restreints_aux_chunks_ticking`), `world::tick::tests`
  **20 passés** (1 ignoré, dont `random_ticks_bornees_par_le_rayon_de_simulation`).

### Apparition naturelle : règles aquatiques/slime et `finalizeSpawn` complet
- **`entity::spawn` — règles d'espèce fidèles (1.20.1)** :
  - `Slime.checkSlimeSpawnRules` : branche marais/mangrove (`y` Vanilla
    50..70, `nextFloat() < 0.5`, `nextFloat() < moonBrightness`,
    `getMaxLocalRawBrightness <= nextInt(8)`) et branche chunks slime
    (`WorldgenRandom.seedSlimeChunk(cx, cz, graine, 987234911)` avec
    arithmétique `int` Java, `nextInt(10) == 0`, `y < 40`) ; helpers publics
    [`slime_chunk_seed`], [`is_slime_chunk`], [`slime_surface_rule`],
    [`slime_chunk_rule`] ;
  - `WaterAnimal.checkSurfaceWaterAnimalSpawnRules` (calmar, morue, saumon,
    poisson-globe, dauphin) : `sea_level − 13 ..= sea_level`, eau dessous et
    au-dessus ; `TropicalFish.checkTropicalFishSpawnRules` avec
    `#allows_tropical_fish_spawns_at_any_height` (`lush_caves`) ;
  - `Drowned.checkDrownedSpawnRules` : `nextInt(15)` en rivière
    (`#more_frequent_drowned_spawns`), sinon `nextInt(40)` et
    `y < sea_level − 5`, après le test de luminosité ;
  - `Guardian.checkGuardianSpawnRules` (`nextInt(20) == 0` ou ciel caché via
    `canSeeSkyFromBelowWater`) ; `Turtle` (`y < sea_level + 4`) ;
    `Ocelot` (`nextInt(3) != 0`) ;
  - `SpawnEnv::day_time` (heure du monde) alimente `getMoonBrightness` et la
    difficulté locale ; câblé depuis `App::world_time`.
- **`finalizeSpawn` naturel** (`NaturalSpawner.spawnCategoryForPosition`) :
  `SpawnGroupData` partagé par tentative de marche — `AgeableMobGroupData`
  (5 % de bébé à partir du 2ᵉ membre), `RabbitGroupData` (100 %, variante
  partagée, tirage `nextInt(100)` conservé à chaque lapin), `FoxGroupData`
  (variante partagée, bébé à partir du 3ᵉ renard), `Panda` (gènes
  principal/caché + 20 % bébé), `Ocelot`/`PolarBear` (100 %) et `Parrot`
  (variante + jamais bébé) ; `Sheep.getRandomSheepColor`, gènes de panda
  (`PandaGene::get_random`, santé recalculée) et `Slime.finalizeSpawn`
  (`nextInt(3)` + bonus `0.5 × specialMultiplier`, tailles 1/2/4, PV
  taille²).
- **Écarts restants documentés** : équipements/objets de `finalizeSpawn`
  hors `apply_spawn_equipment` (coquille de nautile du noyé, jockeys
  zombie/poulet/araignée, effets d'araignée, renforts de zombie) ;
  `LocalMobCapCalculator` équivalent au plafond par catégorie à joueur
  unique ; blocs alternatifs des ours polaires et `Ocelot.checkSpawnObstruction`
  (feuilles au sol) inchangés.
- **Tests** : `entity::spawn::tests` **27 passés** (nouveaux
  `chunks_slime_graine_et_drapeau`, `regles_aquatiques_slime_et_gardien`,
  `slime_chunk_integration_et_surface_eau`,
  `finalize_spawn_naturel_groupes_et_variantes`), `app::mobs` **111 passés**
  (1 ignoré).

### Spawn naturel : surcharges de structures (`spawn_overrides`) et `mobSpawnCost`
- **`entity::spawn::spawners_at`** : `structure_spawn_override` (port de
  `StructureManager.getAllStructuresAt` + `ChunkGenerator.getMobsAt`) consulte
  les starts de structure référencés par le chunk et applique
  `spawn_overrides[catégorie]` (forteresse du Nether : blaze, zombified
  piglin, wither skeleton, squelette, magma cube ; monument : guardian ;
  avant-poste : pillager ; hutte des marais : chat/sorcière ; listes vides de
  la cité ancienne et des catégories interdites du monument) avec
  `bounding_box` `piece` (`structureHasPieceAt` par boîte de pièce) ou `full`
  (boîte du start) en coordonnées worldgen Vanilla. Les surcharges sont
  lues depuis le JSON `structure/*.json` (`StructureDef::spawn_overrides`).
- **Profils de structure** : `structure_spawn_profile` porte
  `SpawnPlacements` + règles Vanilla pour les mobs absents du spawn naturel
  en biome (WitherSkeleton, Guardian/ElderGuardian, Pillager avec
  `SpawnLight::Patrolling` : difficulté non paisible et lumière de bloc ≤ 8,
  Cat) ; `can_spawn_at` les utilise via `spawn_rules_profile` sans changer
  `spawn_profile` (tests existants préservés).
- **`mobSpawnCost`** : lecture de `spawn_costs` des biomes
  (`energy_budget`, `charge`) et port de `PotentialCalculator` /
  `NaturalSpawner.SpawnState` (`SpawnPotential`) : charges initiales des mobs
  existants non persistants, refus si `charge × Σ(charge_i / distance) >
  energy_budget` (infini à distance nulle), ajout de la charge après
  apparition.
- **Écarts documentés** : `LocalMobCapCalculator` (plafond local par chunk)
  non porté ; ordre déterministe des structures ; `Slime.checkSlimeSpawnRules`
  (slime chunks) reste simplifié en `BASE_MONSTER` ; `getMobsAt` ne parcourt
  que les starts référencés par le chunk courant (équivalent pratique à
  `getAllStructuresAt` pour les boîtes qui intersectent le chunk).
- **Tests** : `entity::spawn` **23 passés** ciblés `entity::spawn::tests`
  (nouveaux `surcharges_de_structure_parsee_et_profils_associes`,
  `couts_de_spawn_du_biome_et_energie_potentielle`,
  `forteresse_nether_surcharge_les_spawns_du_biome`).

### Moteur : profileur continu et pie chart F3+Maj (`ContinuousProfiler`/`renderFpsMeter`)
- **`render::profiler`** : portage de `ContinuousProfiler`/`ActiveProfiler`/
  `FilledProfileResults`/`ResultField` (1.20.1). Collecte hiérarchique par
  chemin (`root\u{1e}…`), durées cumulées/compteurs/max/min, calcul fidèle de
  `get_times(path)` (parts directes et globales, dénominateurs
  `max(enfants, parent)` puis `max(root, …)`, ligne `unspecified`,
  tri décroissant puis nom, couleur `(hashCode & 0xAAAAAA) + 0x444444`),
  `demangle_path`, navigation `debug_key_press` (0 remonte, 1..9 entre dans
  l'enfant direct, `unspecified` non navigable).
- **Rendu/UI** : `render::profiler::draw_fps_pie` reproduit
  `Minecraft.renderFpsMeter` (disque aplati 160×80 px, tranches
  `floor(percentage/4)+1` segments, bande inférieure de 10 px à moitié
  d'intensité, titre `[0] chemin` + `%` global, lignes `[n] nom` + parts
  directe/globale), via un nouveau `GuiRenderer::draw_triangle` (texel blanc
  de `widgets.gui`, conversion sRGB→linéaire).
- **Câblage app** : `App::pie_profiler`/`pie_results`/`pie_path` activés
  quand l'écran F3 est ouvert et Maj tenu (`renderDebugCharts`), entrées
  cumulées entre frames, résultats affichés de la frame précédente
  (`fpsPieResults`), sections `tick`, `gui`, `render` et `world` mesurées
  dans `on_redraw` ; touches `0..9` en F3+Maj dévient de la hotbar vers
  `debug_key_press` dans `app/keyboard.rs`.
- **Écarts documentés** : pas de `MetricsRecorder`/JFR ni de
  `SingleTickProfiler` ; pas de compteurs `incrementCounter` (aucun site
  d'appel moteur) ; fond rouge alpha 0 de Vanilla omis ; la bande inférieure
  du disque est approchée par triangles (segments à cheval sur l'équateur
  ignorés) ; instrumentation limitée aux grandes phases de frame, pas à
  chaque sous-système Vanilla.
- **Tests** : `render::profiler` **5 passés** (parts directes/globales,
  `unspecified`, couleur/démanglement, navigation clavier, cumul multi-ticks).

### Génération de monde : créatures initiales de chunk (`spawnMobsForChunkGeneration`)
- **`entity::spawn::initial_mob_spawns_for_chunk`** : portage fidèle de
  `NoiseBasedChunkGenerator.spawnOriginalMobs` / `NaturalSpawner.
  spawnMobsForChunkGeneration` (`ChunkStatus.SPAWN`, 1.20.1). Tirage des
  groupes avec le `WorldgenRandom` Legacy re-semencé par
  `setDecorationSeed(graine, minX, minZ)`, boucle `while nextFloat() <
  creature_spawn_probability`, tirage pondéré dans `spawners.creature` du
  biome (`creature_spawn_probability` désormais parsé dans
  `world::gen::biome::Biome`, défaut 0,1), groupe `minCount..=maxCount`,
  marche aléatoire `±5`/4 tentatives par membre avec retour dans le chunk
  (`j1`/`k1`), hauteur `MOTION_BLOCKING_NO_LEAVES` (+ descente sous toit du
  Nether), clamp horizontal `width/2`, règles de placement/blocs du profil
  (`ON_GROUND`/`IN_LAVA`, `Strider.checkStriderSpawnRules` sur toute la
  colonne de lave), puis `finalizeSpawn` : bébés `AgeableMob` 5 % à partir
  du 2ᵉ membre, lapin 100 % + variante de biome, renard `FoxGroupData`
  (bébé à partir du 3ᵉ), variante de grenouille. Flux de finalisation
  séparé (équivalent `ServerLevel.random`) pour ne pas perturber la
  séquence des positions.
- **Moteur/monde** : `NoiseGeneratorSettings::disable_mob_generation` parsé
  (`disable_mob_generation`, vrai pour l'End → aucune créature) ;
  `World::spawn_initial_mobs_for_chunk` appelé après la décoration
  synchrone et asynchrone (`finish_decoration`), file
  `pending_initial_mob_spawns` drainée par
  `App::spawn_pending_initial_mobs` dans `update_mobs` (indépendant de
  `doMobSpawning`, comme la génération Vanilla) avec application du lacet,
  de l'âge et des variantes ; exclus pour les mondes Java/dimensions
  custom/superflat.
- **Écarts documentés** : lumière de surface supposée 15 (les créatures ne
  naissent qu'au sommet `MOTION_BLOCKING_NO_LEAVES` ; pas de test de
  luminosité/biome secondaire) ; `isPathfindable(LAND)` approché par
  `is_passable` hors lave ; `finalizeSpawn` des variantes utilise un flux
  Legacy déterministe dérivé de la graine de décoration au lieu du
  `ServerLevel.random` non déterministe ; groupes `FoxGroupData`/
  `RabbitGroupData` réduits aux règles d'âge et de variante (pas de
  `SpawnGroupData` partagé entre entités d'un même groupe au-delà) ;
  génération initiale non rejouée pour un chunk importé/chargé depuis une
  sauvegarde.
- **Tests** : `entity::spawn` **30 passés** (nouveau
  `creatures_initiales_du_chunk_plaines`), `app::mobs` **111 passés**
  (1 ignoré ; nouveau
  `app_spawn_pending_initial_mobs_applique_age_et_variantes`),
  `world::gen::tests` **167 passés** (5 ignorés).

### Échafaudage : stabilité, waterlogging, chute et collision contextuelle (`ScaffoldingBlock`)
- **`world::block::scaffolding`** : portage fidèle de `ScaffoldingBlock` 1.20.1 —
  `getDistance` (`distance` 0..7 depuis le dessous rigide ou les voisins
  horizontaux), `bottom`, `waterlogged` à la pose, `canSurvive` (`distance < 7`),
  `onPlace`/`updateShape` (tick de stabilité à 1 tick + tick d'eau 5 ticks si
  waterloggé), `tick` (recalcul `distance`/`bottom` ; distance 7 avec ancienne
  distance 7 → `FallingBlockEntity.fall` avec `waterlogged=false` et état de
  fluide « legacy » ; sinon `destroyBlock(pos, true)` → butin, son
  `block.scaffolding.break`, `GameEvent.BLOCK_DESTROY`).
- **`physics::collision`** : `getCollisionShape` contextuel de l'échafaudage —
  forme stable (plateau supérieur + 4 coins) si l'entité est au-dessus et ne
  descend pas ; plaque de fond 2/16 si `distance != 0 && bottom` et au-dessus du
  bloc inférieur ; vide sinon (on descend à travers en s'accroupissant). Le
  contexte réutilise `EntityCollisionContext` (`descending`, `entity_bottom`).
- **Câblage app** : `resolve_placement` (`getStateForPlacement`), remplacement
  d'un échafaudage cliqué par un échafaudage tenu (`canBeReplaced`),
  `placement_can_survive`, `onPlace` à la pose et à l'atterrissage d'un bloc
  tombant, drainage de `World::pending_scaffolding_drops` vers
  `spawn_drops_state`.
- **Écarts documentés** : contour visuel/`getShape` dépendant de l'objet tenu
  non distingué (les appels sans contexte utilisent la forme stable),
  particules `levelEvent(2001)` de casse non émises par le module.
- **Tests** : `world::block::scaffolding` **10 passés**, test app
  `pose_echafaudage_distance_bottom_waterlogged_et_tick`, `world::block` **197
  passés** (1 ignoré), `physics::collision` **21 passés** (1 ignoré),
  `world::tick` **20 passés** (1 ignoré).

### Distributeur : `BucketTag` complet et nom personnalisé des seaux/œufs
- **`world::block_entity::dispenser`** (`Behavior::MobBucket`) : le
  distributeur relit désormais le `ItemMeta` du slot comme l'utilisation
  manuelle (`App::use_mob_bucket`) : `from_bucket = true` (`MobBucketItem.spawn`
  → `setFromBucket(true)`), `Mob::apply_bucket_tag` sur `ItemMeta::bucket_tag`
  (`BucketVariantTag` du poisson tropical/axolotl, `Variant`, `Health`, `Age`,
  `HuntingCooldown`, drapeaux `NoAI`/`Silent`/`NoGravity`/`Glowing`/
  `Invulnerable`) et nom personnalisé du seau (`display.Name` →
  `appendCustomNameConfig`).
- **`Behavior::SpawnEgg`** : un œuf de spawn renommé transmet aussi son
  `ItemMeta::custom_name` au mob créé (`EntityType.spawn(level, stack, …)` →
  `appendCustomNameConfig`).
- **Tests** : `world::block_entity::dispenser` **50 passés** (nouveau
  `dispenser_mob_bucket_applique_bucket_tag_et_nom`).

### Moteur rendu/mesher : fin du double rendu des blocs à block entity (BER)
- **`world::block_model::uses_block_entity_renderer`** : nouvelle table des
  blocs dont la géométrie Vanilla est entièrement produite par un
  `BlockEntityRenderer` (`blockstates` → `builtin/entity` vide) : coffres
  (`chest`/`trapped_chest`/`ender_chest`), boîtes de shulker, conduit,
  panneaux (debout, muraux et suspendus), bannières et crânes/têtes.
  Exceptions conservées en base statique : **lit** (le moteur n'émet pas de
  block entity `Bed` dans `app/frame.rs`) et **pot décoré** (son BER n'ajoute
  que les faces de motif par-dessus la base statique).
- **`world::mesher::models`** : `build_variant_entry` renvoie `None` quand le
  modèle JSON est vide pour ces familles (au lieu du repli `code_model`), et
  le repli sans `blockstate` de `emit_model_block` les ignore aussi. Résultat
  visible : plus de couvercle de coffre statique resté fermé sous le couvercle
  animé, plus de crânes/bannières/panneaux/shulkers/conduits dessinés en
  double en z-fighting. `code_model` reste utilisé pour les icônes d'item
  (`render/item_atlas`), les wagonnets et les tests `world::block_model`.
- **Documentation** : commentaires « glitch connu » corrigés dans
  `render/block_entity.rs`, `world/block_entity/ender_chest.rs` et
  `world/block_entity/skull.rs`.
- **Tests** : `world::mesher` **79 passés** (4 ignorés ; tests des familles
  BER mis à jour pour vérifier le maillage statique vide, lit et pot décoré
  conservés), `world::block_model` **16 passés**.

### Projectiles : collisions mob→mob complètes (`Projectile.canHitEntity`)
- **`entity::projectile::Projectile::find_hit_entity`** : la branche
  `ProjectileOwner::Mob` ne se limite plus au joueur ni aux exceptions
  boule de neige/crachat de lama. Comme Vanilla (`Projectile.canHitEntity`
  n'exclut que le tireur et les entités déjà percées), tout projectile de mob
  (flèches, trident du noyé, flèche d'arbalète, projectile de shulker, boules
  de feu, potion…) touche désormais les autres mobs vivants, en plus du
  joueur : le tireur est exclu par `owner_index` (repli `owner_pos` pour un
  constructeur direct) et `pierced_mobs` est respecté ; le joueur et les mobs
  sont comparés par distance de clip.
- **`app::mobs::update_mobs`** : `owner_index` est renseigné sur **tous** les
  projectiles de mob au moment du `take_pending_projectile` (auparavant seuls
  le lama et le golem de neige le posaient), ce qui permet d'exclure le
  tireur pour les flèches, tridents, shulkers et potions.
- **Écart restant documenté** : `owner_index`/`pierced_mobs` restent des index
  de slice `mobs` (pas d'UUID d'entité stable), sensibles au compactage des
  mobs entre deux ticks, comme avant.
- **Tests** : `entity::mob::projectile` **60 passés** (nouveaux
  `fleche_de_mob_touche_un_autre_mob_et_ignore_le_tireur`,
  `boule_de_feu_de_mob_touche_un_autre_mob`), tests `fleche_` **28 passés**,
  `app::mobs::tests` **110 passés** (1 ignoré).

### Moteur chargement : `Chunk::from_states` par table dense réutilisée (×2,0)
- **`world::chunk::Chunk::from_states`** : la construction de palette depuis
  98 304 états n'utilise plus de `HashMap` par voxel. Une table d'identités
  dense `u16 → index` (65 536 entrées `u32`, estampille de génération 16 bits)
  vit en `thread_local` par worker et est recyclée d'un chunk à l'autre (purge
  complète à la 65 535ᵉ génération) ; la table `état → index` de `set_state`
  est ensuite construite depuis la seule palette finale (8 bits ou 16 bits),
  au lieu d'un second `HashMap` intermédiaire.
- **Mesure reproductible** (`bench_palette_chunk`, profil test) :
  `from_states` sur un chunk réel de 98 304 états passe de **0,55 ms à 0,28
  ms/opération** (×1,96) ; `set_state` reste à ~15 ns/édition.
- **Tests** : `world::chunk::tests` **13 passés** (1 ignoré, bench), dont
  `from_states_builds_palette_and_16bit` (palette 8 bits, bascule 16 bits,
  unicité, air en index 0).

### Nuages d'effet : potion de base, NBT Java complet et persistance native (`entities.json`)
- **`entity::boss::AreaEffectCloud`** : ajout du champ `potion` (`setPotion` /
  `getPotion`) séparé des effets `addEffect`. Au tick, les effets de la potion
  de base sont reconstruits avec `mapDuration(d / 4)` puis suivis des effets
  ajoutés, comme `AreaEffectCloud.tick` ; `updateColor` suit
  `PotionUtils.getColor(getAllEffects)` (0 sans potion ni effet, couleur
  `NO_EFFECT_POTION_COLOR` pour une potion sans effet, `fixedColor` prioritaire).
  Nouveaux setters de persistance : `tick_count`, `reapplication_delay`,
  `rng_state`, `breath_cloud`, `is_fixed_color`. `ThrownPotion` d'une potion
  persistante enregistre désormais la potion de base dans `Potion` et ne
  recopie plus ses effets dans `Effects`.
- **Export/import Java** (`world::java_entity`) : `area_effect_cloud_nbt`
  écrit `Age`, `ReapplicationDelay`, `Potion` et `Color` (seulement si
  `fixedColor`) depuis l'état moteur ; `area_effect_cloud_from_java` restaure
  `Age`, `ReapplicationDelay` et `Potion` dans l'ordre Vanilla (couleur fixée
  avant potion/effets). Seul `Owner` (UUID) reste non modélisé et conservé brut.
- **Persistance native** (`saves::SavedAreaEffectCloud` / `SavedCloudEffect`,
  `entities.json`) : tous les champs Vanilla (position, rayon, `RadiusOnUse`,
  `RadiusPerTick`, durée, attente, réapplication, `DurationOnUse`, âge, couleur
  fixée ou dérivée, particule, potion, effets) + `rng_state` et `breath_cloud`
  moteur. Snapshot dans `App::native_entities_snapshot`, restauration dans
  `App::restore_native_entities` (sans doublon, après nettoyage du registre).
  Écart : `victims` reste transitoire, comme Vanilla.
- **Tests** : `entity::boss::tests` **57 passés** (nouveau
  `cloud_potion_de_base_et_couleur_aucun_effet`), `world::java_entity::tests`
  **55 passés** (nouveau `area_effect_cloud_potion_de_base_et_effets_separes`,
  préservation brute mise à jour), `saves::tests` **61 passés** (nouveau
  `saved_area_effect_cloud_round_trip`), `projectile::tests::potion` **7
  passés**, `app::session::tests::native_dynamic_state_snapshot_restore` OK.

### Moteur : voyage de portail chargé en arrière-plan (fin du gel de 2–4 s)
- **Chargement asynchrone des dimensions** (`app/session.rs`, `app/frame.rs`,
  `main.rs`) : `try_portal_travel` ne bloque plus le thread de rendu. Après
  détection du portail, cooldown et sauvegarde de la dimension quittée, il
  soumet le chargement (génération 5×5 + maillage + import Java éventuel) au
  worker du canal de monde, pose le nouvel état `WorldsUi::portal_load` et
  affiche l'écran modal `multiplayer.downloadingTerrain` (« Loading
  terrain... », `ReceivingLevelScreen`). `update_world_screens` récupère le
  monde sans bloquer puis `finish_portal_load` calcule le portail de sortie,
  téléporte le joueur, réinitialise l'état dynamique de la dimension et
  rétablit la capture souris.
- **Modalité réelle** : pendant le chargement, la boucle de physique 20 Hz, les
  entrées clavier/souris/molette, le glissement de conteneurs, les fourneaux,
  la synchro des bibliothèques et `MC_AUTOPLAY_CMDS` sont suspendus ; le
  brouillard/chargement reste animé au rythme des frames. En cas d'échec du
  worker, la dimension courante est conservée (retour en `Playing` pour un
  portail, menu pour un chargement initial).
- **Tests** : `app::session::tests`
  `portal_travel_java_overworld_vers_nether` (vérifie le démarrage
  asynchrone : la dimension courante reste Overworld avant la pompe de frames
  puis devient Nether) et `overworld_end_portal_travels_to_end_platform` ;
  `portal_cooldown_decroit_a_chaque_tick` inchangé ; les **29** tests
  `portal`/session ciblés passent (1 ignoré).

### Moteur mesher : grille de fenêtre recyclée et boucle greedy sans index
- **`world::mesher::greedy`** : la `MeshGrid` d'une fenêtre (18 × H+2 × 18,
  quatre vecteurs : états, blocs, lumière, opacité) est mise en scratch
  thread-local à la destruction et reprise (`clear`/`resize`) à la fenêtre
  suivante : plus d'allocation de ~107 Kio par fenêtre et par chunk. Les
  tranches du greedy reçoivent désormais l'index linéaire de base et les pas
  `u`/`v` (plus de `grid.index` ni de closure de coordonnées par cellule) ;
  la teinte de biome et la propriété du run restent indexées par `(u, v)`.
  Résultat octet pour octet identique (`mesh_column_sections_identique_aux_sections_isolees`).
- **Mesure reproductible** (`bench_mesh_column_sections_16`, profil test) :
  16 colonnes en **45,9 ms → 42,1 ms** (2,87 → 2,63 ms/colonne, −8,3 %),
  mêmes **84 717 quads**.
- **Tests** : `world::mesher` **79 passés** (4 ignorés).

### Jigsaw vivant : `FeaturePoolElement` posé réellement (décor des villages et sculk)
- **`world::gen::structure::runtime`** : `LiveJigsawWorld::place_feature`
  n'est plus un no-op. Le nouveau `place_feature_in_world` résout la
  `PlacedFeature` du registre (`minecraft:oak`, `flower_plain`, `pile_hay`,
  `sculk_patch_ancient_city`…) et la pose avec le RNG de la pièce via
  `place_placed_without_biome` (même aléa que le worldgen). Une
  `WorldGenRegion` 3×3 est construite sur les chunks **déjà chargés** autour
  de l'origine (repli sur le chunk central seul si un voisin manque, échec
  propre si le chunk central est absent). Les écritures sont ensuite
  restaurées puis rejouées par le chemin normal des éditions du `World`
  (`set_state_world_no_update` : retrait des block entities au changement de
  bloc, lumière incrémentale, révisions de maillage et `edit_revision`), avec
  préservation de `light_stale` pour ne pas forcer un recalcul complet.
- **Écarts restants** : le worldgen (génération de chunks) garde sa vue
  `WorldGenRegion` mono-chunk documentée (écritures hors chunk ignorées comme
  pour les templates) ; la vue vivante couvre désormais les voisins chargés.
- **Tests** : `world::gen::structure::runtime::tests`
  (`place_feature_in_world_pose_et_ecrit_dans_le_monde` : `pile_hay` en 3×3,
  débordement dans le chunk voisin avec révision d'édition, repli mono-chunk,
  chunk central absent, nom inconnu ; plus le test existant
  `generate_jigsaw_in_world_pose_pieces_et_keep_jigsaws`) et les **51**
  tests `world::gen::structure` passent.

### Dragon de l'End : phase `Dying` fidèle et destruction du nuage de souffle
- **`DragonDeathPhase`** (`entity/boss.rs`) : la phase `Dying` exécute
  désormais le vrai comportement Vanilla au lieu de sauter directement à
  `tickDeath`. Cible de vol = bas-centre du podium
  (`Vec3.atBottomCenterOf(getHeightmapPos(MOTION_BLOCKING,
  EndPodiumFeature.getLocation(fightOrigin)))`) fournie par
  `BossContext::podium` (repli `perch`), calculée par l'App depuis le monde
  réel (`motion_blocking_heightmap_y`) ; à chaque tick où le dragon est
  vivant, la santé vaut 1 si la distance² au podium est dans `[100, 22500]`
  (sans collisions horizontale/verticale, dragon `noPhysics`), sinon 0. Le
  dragon vole donc vers le podium (`aiStep` + `getFlyTargetLocation`,
  vitesse 3.0) et ne déclenche `tickDeath` qu'une fois à moins de 10 blocs
  (ou hors de la fenêtre). Les PV à 0 entrent bien dans la branche
  `isDeadOrDying()` sans re-exécuter `doServerTick`.
- **`DragonSittingFlamingPhase.end()`** : le nuage de souffle créé au tick 10
  est détruit dès que la phase se termine (`Takeoff` ou `SittingScanning`) :
  nouvel événement `BossEvent::DismissBreathCloud`, marqueur `breath_cloud`
  sur `AreaEffectCloud` et `dismiss_dragon_breath_clouds()` appelé par
  `app::mobs` — les nuages de `DragonFireball.onHit` ne sont pas touchés.
- **Hauteur `MOTION_BLOCKING`** (`app/mobs.rs`) : `motion_blocking_heightmap_y`
  convertit les Y Vanilla en Y local moteur par `Dimension::to_local_y` /
  `to_vanilla_y` (Overworld `+64`, Nether/End inchangé) ; corrige la hauteur
  de l'œuf du dragon et la cible de mort dans l'End et l'Overworld.
- **Écarts documentés** : collisions horizontale/verticale supposées fausses
  pendant `Dying` ; `DragonDeathPhase.doClientTick` (`EXPLOSION_EMITTER` tous
  les 10 ticks de phase) reste couvert par l'émetteur serveur `tickDeath`
  180..200 (pas de doublon).
- **Tests** : `entity::boss::tests` **56 passés** dont
  `dragon_dying_phase_podium_et_bascule_de_sante`,
  `sitting_flaming_end_dismisses_only_breath_cloud`,
  `dragon_death_animation_emits_xp_12000` (mort forcée via santé 0) ;
  `app::mobs::tests` **110 passés** (1 ignoré), dont les 4 tests `dragon_*`
  et `end_fight_*`.

### Export/import Java : Y local moteur par dimension (Nether/End sans décalage)
- **Export Anvil** (`world/java_chunk_export.rs`) :
  `engine_local_y_start(dimension, section_y)` utilise désormais
  `Dimension::to_local_y(section_y * 16)` — Overworld `y + 64`, Nether et End
  `y` (`min_y = 0`) — au lieu d'un `+64` universel qui décalait de 64 blocs les
  sections, la lumière et les heightmaps des chunks Nether/End générés. Les
  heightmaps balaient la vraie plage verticale de la dimension
  (`local_start..local_end` convertie par `to_local_y`/`to_vanilla_y`).
- **Import Java** (`world/java_runtime.rs`) : `engine_tick_pos` convertit le Y
  monde des `block_ticks`/`fluid_ticks` via `Dimension::to_local_y` (+64 en
  Overworld, inchangé en Nether/End). L'export des ticks
  (`scheduled_tick_to_java`/`ticks_by_chunk`) applique la conversion inverse
  `Dimension::to_vanilla_y` selon la dimension du monde exporté.
- **Import Anvil** (`world/java.rs`) : `import_chunk` reçoit le `min_y` de la
  dimension (`Dimension::min_y`) et calcule `base_y = section_y * 16 − min_y`
  (Overworld +64, Nether/End 0) ; `load_chunk`/`load_chunk_from_dir_with_min_y`
  propagent le `min_y` (dimensions custom : convention historique `-64`).
  Écart restant documenté : les positions du joueur et des entités Java
  (`parse_entity`, `player_pos`, POI) restent converties en `y + 64` universel
  dans ce module, à raccorder au `min_y` de la dimension dans une vague
  dédiée.
- **Tests** : `nether_and_end_export_use_engine_y_offset` corrigé (Y monde 0/1
  ↔ y moteur 0/1), `tick_y_is_converted_to_engine_space` couvre Overworld,
  Nether et End, `nether_end_export_import_roundtrip_preserves_y` (Y monde
  0/255) et `world::java` **166 passés** (1 ignoré) ;
  `scheduled_ticks_export_vanilla_shape_and_chunk_routing` et
  `export_java_ecrit_les_ticks_planifies_du_chunk` passent.

### Export Java : ticks planifiés (`block_ticks`/`fluid_ticks`) fidèles
- **Export Anvil** (`world/java_chunk_export.rs`, `app/java_import.rs`) : les
  ticks en attente de la file unifiée (`World::ticks`, snapshot trié
  `TickScheduler::pending_ticks`) sont répartis par chunk
  (`ticks_by_chunk`/`ticks_for_chunk`) et écrits au format `SavedTick` 1.20.1 :
  `i` (`minecraft:<bloc>` / `minecraft:water`/`lava`), `x`/`y`/`z` en Y
  **monde** (`y_moteur − 64`), `t` = délai restant `due_tick − now` (comme
  `ChunkSerializer.saveTicks` → `SavedTick.saveTick`), `p` = priorité Vanilla
  (`HIGH` = -1, `NORMAL` = 0). Les ticks de blocs et de fluides sont
  désormais exportés avec leurs chunks générés (au lieu de listes vides).
- **Import Java** (`world/java_ticks.rs`, `world/java_runtime.rs`) : `t` est
  correctement interprété comme un **délai restant** (`SavedTick.unpack`
  ajoute le délai au `gameTime`), et non comme une échéance absolue ; `p`
  négatif (`EXTREMELY_HIGH`/`VERY_HIGH`/`HIGH`) mappe sur
  `TickPriority::High`, sinon `Normal` (écart documenté pour LOW+).
- **`PostProcessing`** reste vide par section : le worldgen moteur n'émet pas
  de `markForPostProcessing` (écart documenté) ; les chunks importés
  conservent leur NBT brut.
- **Tests** : `java_ticks` **6 passés**, `java_runtime` **7 passés** (dont
  `delay_and_priority_mapping`), `java_chunk_export`
  `scheduled_ticks_export_vanilla_shape_and_chunk_routing`,
  `export_java_ecrit_les_ticks_planifies_du_chunk`.

### IA villages : `MoveThroughVillageGoal` (zombies) et `StrollThroughVillageGoal` (renards)
- **`Goal::MoveThroughVillage`** (`entity/ai/mod.rs`, `entity/mob.rs`,
  `entity/ai/tables.rs`) : but Vanilla 1.20.1 des zombies/husks/zombies
  villageois (priorité 6, vitesse 1.0, `onlyAtNight`, `distanceToPoi = 4`) —
  la nuit près d'un village (`isCloseToVillage(6)`), `LandRandomPos(15, 7)`
  scoré par `-distSqr(poi de village occupé non visité, mob)` (POI à ≤ 10
  blocs, `PoiTypeTags.VILLAGE` occupés), chemin A* vers le POI, arrêt à
  `bbWidth + 4`, mémorisation des 15 derniers POI visités (FIFO) et ajout à
  la visite à l'arrêt (< 4 blocs du centre ou chemin terminé). Table dédiée
  `ZOMBIFIED_PIGLIN` (surcharge`addBehaviourGoals` sans ce but).
- **`Goal::StrollThroughVillage`** (`FoxStrollThroughVillageGoal` priorité 9,
  `Fox.java:176/1181`) : la nuit près d'un village, intervalle 200 réduit =
  100, `LandRandomPos(15, 7)` scoré `-sectionsToVillage(section du candidat)`
  (distance Manhattan aux centres de village occupés), cible
  `wantedPos` ; tick Vanilla : si navigation terminée et cible à ≥ 10 blocs,
  point à 40 % du chemin vers la cible puis 10 blocs au-delà, hauteur
  `MOTION_BLOCKING_NO_LEAVES` (feuilles exclues), sinon erreur ±8×±8 ;
  `canFoxMove` (ni endormi, ni assis, ni en défense, sans cible) et
  `Fox.clearStates()` au `start`.
- **Helper** `behaviors::land_random_pos_scored` : port de
  `LandRandomPos.getPos(mob, xz, y, ToDoubleFunction<BlockPos>)` (10
  candidats, meilleur score strict).
- **Écarts documentés** : pas de repli `DefaultRandomPos.getPosTowards` ni
  de contrôle des portes en bois sur le chemin de `MoveThroughVillageGoal`
  (l'A* moteur traite les portes fermées comme bloquantes) ; `isVehicle` non
  modélisé.
- **Tests** : `entity::ai::` **33 passés** (1 ignoré), priorités Zombie/Husk/
  ZombifiedPiglin/Fox ; `entity::mob::tests::zombie_move_through_village_nuit_poi_et_visites`,
  `renard_stroll_through_village_nuit_et_can_fox_move` ; filtre `renard_`
  **15 passés** ; filtre `zombie` **3 passés** (dont les deux nouveaux).

### Moteur villages : `sectionsToVillage` fidèle (POI occupés, Manhattan 3D par sections)
- **`World::sections_to_village` / `is_village_at` / `is_close_to_village`**
  (`world/world.rs`) : portage du `PoiManager.DistanceTracker` /
  `ServerLevel.isVillage`/`isCloseToVillage` — distance de Manhattan 3D en
  sections 16³ au POI de village (`home`/`meeting`/`job_site`) **occupé** le
  plus proche (`isOccupied` : `free_tickets != max_tickets`, donc un POI
  libre ne crée plus de centre de village), plafond 7 et refus des distances
  > 6 comme Vanilla ; `nearby_village_section_center` ignore également les POI
  non occupés. `is_village_at` et `nearby_village_section_center` passent par
  `sections_to_village`.
- **Villageois** (`entity/villager.rs`, `is_close_to_village`) : délègue à
  `World::is_village_at` — corrige l'ancienne boîte `±31` en coordonnées de
  blocs qui comptait à tort les sections négatives (`-31 >> 4 == -2`) et les
  sections diagonales (Manhattan 2).
- **Tests** : `world::world::raid_world_tests` **2 passés** (nouveau
  `sections_to_village_manhattan_occupe_et_negatif` : POI libre ignoré,
  Manhattan/limites 6-7, section négative, POI non-village) ;
  filtre `raid` **43 passés** ; `app::mobs` seed de village occupé ajusté
  (`PoiManager::reserve`).

### Commandes : `/debug function` (trace synchrone des fonctions avec `DebugCommand.Tracer`)
- **`/debug function <nom|#tag>`** (`command/commands.rs`) : exécute les
  fonctions d'un data pack **synchroniquement** en écrivant une trace
  `debug/debug-trace-<horodatage>.txt` au format Vanilla (`Tracer` /
  `TraceCallbacks`) : `[C] <commande>`, ` -> <résultat>` sur la même ligne,
  `[R = <résultat>] <commande>` quand un message `[M] …` a coupé la ligne
  (retour de commande/succès), `[F] <id> size=<n>` pour un `/function`
  imbriqué différé (`delayFunctionCall`), `[E] <message>` à la profondeur +1
  sans interrompre la suite. `/return` abandonne la profondeur courante sans
  toucher à l'appelant ; un `/debug function` imbriqué rapporte
  `commands.debug.function.noRecursion` au traceur ; erreurs de fonction/tag
  inconnus identiques à `/function` ; messages et code de retour Vanilla
  (`commands.debug.function.success.single|multiple`, nombre de commandes
  exécutées, `FunctionEntry` imbriqué compté comme dans
  `ExecutionContext.runTopCommand`).
- **Écarts documentés** : dossier `saves/<monde>/debug/` (ou `saves/debug/`)
  au lieu de la racine serveur ; trace tamponnée en mémoire puis écrite en
  fin d'exécution plutôt qu'en flux `PrintWriter`.
- **Tests** : `command::commands::tests` **113 passés**, dont
  `debug_function_trace_une_fonction_synchroniquement`,
  `debug_function_imbrication_erreurs_et_return`,
  `debug_function_tag_et_fonction_inconnue`,
  `debug_function_imbrique_rapporte_no_recursion`.

### Rendu : chaîne complète des gouttes `DripParticle` et sons locaux
- **Particules `DripParticle`** (`render/particles.rs`) : les gouttes
  suspendues (`DrippingWater`, `DrippingDripstoneWater`,
  `DrippingDripstoneLava`, `DrippingHoney`, `DrippingObsidianTear`)
  relâchent maintenant leur enfant `FALLING_*` à expiration
  (`DripHangParticle.preMoveUpdate`) ; nouvelles particules `FallingWater`,
  `FallingLava`, `FallingDripstoneWater`, `FallingDripstoneLava`,
  `FallingHoney`, `FallingObsidianTear`, `LandingLava`, `LandingHoney`,
  `LandingObsidianTear` (`FALLING_*/LANDING_*`, sprites `drip_fall`/
  `drip_land`, larmes d'obsidienne lumineuses 240 comme en Vanilla).
- **Physique et atterrissage** : `DripParticle` soustrait sa gravité
  directement (`0.06` pour l'eau/lave, `0.01` pour miel/larme d'obsidienne,
  `0.005` pour la fleur de spore) — valeurs converties dans la convention
  moteur `0.04·gravity` (correction des gouttes existantes qui étaient 25×
  trop lentes) ; `postMoveUpdate` des gouttes suspendues amortit la vitesse
  par `×0.02` ; au contact du sol (`Particle.move`), les `Falling*` sont
  retirées et créent `SPLASH`/`LANDING_LAVA`/`LANDING_HONEY`/
  `LANDING_OBSIDIAN_TEAR` ; `FallingSporeBlossom` est retirée au sol ; les
  gouttes d'eau/lave disparaissent en entrant dans leur fluide
  (`fluidState.getType() == type && y < blockY + height`).
- **Sons locaux** (`audio/footsteps.rs`, `app/frame.rs`) : à l'atterrissage
  d'une goutte de dripstone ou de miel, `ParticleSystem` met en file un
  `ParticleLocalSound` (`take_sounds`) joué par l'audio :
  `block.pointed_dripstone.drip_water` (volume 0.3..1), `.drip_lava` et
  `block.beehive.drip` (`sounds.json` volume 0.3 × 0.3..1, atténuation 8).
- **Tests** : `render::particles::tests` **46 passés** (1 ignoré : bench),
  dont `gouttes_suspendues_relachent_leur_enfant_tombant`,
  `gravite_directe_des_gouttes_drip`,
  `goutte_suspendue_amortit_sa_vitesse_par_0_02` ;
  `render::particles_ambient::tests` **27 passés** ;
  `audio::footsteps::tests::spec_gouttes_dripstone_et_miel`.

### Moteur lumière : BFS incrémental par lots de chunk
- **`LightGrid::increase` / `LightGrid::decrease`** (`world/light.rs`) : la
  diffusion et le retrait de lumière verrouillaient le mutex du chunk à
  **chaque** voisin (`spread_cell` / `decrease_neighbor`) — plusieurs milliers
  de verrous par torche sur 384 blocs de hauteur. Les voisins d'un même chunk
  sont désormais traités sous **un seul verrou** (filtre, niveau et écriture en
  accès direct, émission de bloc restaurée dans le même verrou pour
  `decrease`) ; seuls les voisins de bordure passent encore par le chemin
  inter-chunk, après libération du verrou courant (jamais deux verrous de chunk
  tenus simultanément). Le point fixe maximal obtenu est identique à la
  diffusion Vanilla (`LightEngine.propagateIncrease`/`propagateDecrease`).
- **Mesure reproductible** (`world::chunk::light::tests::bench_incremental_torch_toggle`,
  `--ignored`, 500 allers-retours pose/casse d'une torche au centre d'une
  région 3×3 de chunks éclairés, même machine/profil test) : **310,4 ms →
  76,2–86,5 ms** (0,621 ms → 0,152–0,173 ms par aller-retour, ≈ ×3,6 à ×4,1).
  La colonne de ciel reste à ~26 ms (0,052 ms/aller-retour).
- **Tests** : `world::chunk::light::tests` **17 passés** (2 ignorés : benches),
  dont `pose_et_casse_de_torche_mise_a_jour_incrementale`,
  `blocklight_inter_chunks`, `flush_parallele_propage_entre_chunks` et
  `colonne_de_ciel_pose_et_casse`.

### Gameplay : résistance au recul (netherite et attributs des mobs) et amortissement d'explosion
- **Résistance au recul** (`LivingEntity.knockback`, `LivingEntity.java:1388`) :
  la force est multipliée par `1 − KNOCKBACK_RESISTANCE` avant la formule
  (`projectile::knockback_velocity_with_resistance`), laissant la vitesse
  inchangée à résistance 1.
  · **Joueur** : `ArmorInfo::knockback_resistance` lit `ArmorMaterials` (0,1 par
  pièce netherite), `Inventory::armor_knockback_resistance` somme les quatre
  pièces (borné à 1), transmise à `PlayerPhysics::knockback_resistance` avant
  chaque tick ; appliquée aux coups de mêlée des mobs (zombie, warden, vex,
  blaze, gardien, ravager, golem de fer…), aux flèches/projectiles, aux
  attaques de mouton… de chèvre (`RamTarget`) et aux poussées de hoglin/zoglin
  (`HoglinBase.throwTarget` : `ATTACK_KNOCKBACK − résistance`, aucune poussée
  si `d2 <= 0`).
  · **Mobs** : `Mob::knockback_resistance` combine l'attribut de l'espèce
  (golem de fer/warden 1,0, ravager 0,75, hoglin 0,60) et les pièces netherite
  équipées (0,1 chacune) ; appliquée aux coups du joueur (mêlée + Knockback
  d'enchantement/sprint, balayage), aux projectiles (flèches/tridents/lancers/
  crachats/boules du shulker), aux coups inter-mobs via `EntitySnapshot`
  (`knockback_resistance` capturée) et aux `PiglinTarget`/`IronGolemTarget`/
  `BrainTarget`.
- **Protection contre les explosions** (`ProtectionEnchantment.
  getExplosionKnockbackAfterDampener`) : `explosion_knockback_after_dampener`
  (`entity::enchant_effects`) réduit le recul de `clamp(1 − niveau × 0,15, 0, 1)`
  avec le niveau **maximal** de l'équipement (`Inventory::armor_max_enchant_level`,
  `Mob::equipment_max_enchant_level`), appliqué au recul d'explosion du joueur
  et des mobs dans `app/frame.rs`.
- **Tests** : `entity::enchant_effects::tests::amortissement_recul_explosion`,
  `entity::mob::projectile::tests::recul_vanilla_formule`,
  `inventory::tests::resistance_recul_netherite_et_max_enchantement`,
  `entity::mob::tests::resistance_au_recul_des_mobs_attribut_et_netherite`,
  `app::gameplay::tests::resistance_au_recul_netherite_transmise_a_la_physique` ;
  filtres `recul` **12 passés**, `inventory::tests` **28 passés**,
  `entity::enchant_effects::tests` **22 passés**,
  `entity::mob::projectile::tests` **58 passés**, `entity::ai::` **33 passés**
  (1 ignoré : bench).

### Moteur lumière : colonne de ciel mise à jour sous un seul verrou
- **`LightGrid::update_sky_column`** (`world/light.rs`) : la colonne de ciel
  appartient entièrement au chunk de `(x, z)` ; le scan du haut vers le premier
  bloc occultant, la remise à `15` des cellules au-dessus et la collecte des
  cellules à éteindre se font désormais sous **un seul verrou** de chunk (au
  lieu de `filter_at`/`get`/`set` qui verrouillaient chacun par voxel, soit
  ≈ 700 à 1 100 verrous par pose/casse en plein ciel sur 384 blocs). Le BFS
  `decrease`/`increase` reste inchangé, hors verrou.
- **Mesure reproductible** (`world::chunk::light::tests::bench_incremental_sky_edit`,
  `--ignored`, 500 allers-retours pose/casse d'un bloc de pierre dans une
  colonne ouverte, même machine/profil test) : **30,6 ms → 22,5 ms**
  (0,061 ms → 0,045 ms par aller-retour, ≈ ×1,36).
- **Tests** : `world::chunk::light::tests` **17 passés** (2 ignorés : benches),
  dont `colonne_de_ciel_pose_et_casse`, `skylight_colonne_sous_bloc_et_verre`,
  `blocklight_inter_chunks` et `recalcul_bordure_eclaire_le_voisin_charge`.

### Moteur collisions : tables denses et fin des allocations dans les connexions
- **Connexions / `is_face_full`** (`world/block_model.rs`) :
  `is_face_full` court-circuite le cas à une boîte (cube plein, dalle, escalier
  simple) sans allouer `axis_coords`/projections, et `boxes_cover_cube` rejette
  en O(n) avant toute allocation ; table dense `state_face_full[état][face]`
  précalculée (utilisée par `neighbor_face_sturdy` à chaque voisin de
  barrière/muret/vitre au lieu de recalculer `is_face_full` par appel) ;
  `set_props_if_changed` passe par un seul décodage/encodage `state_with_over`
  au lieu de plusieurs `property()` + un second décodage.
- **`state_with_over`** (`world/block/registry.rs`) : tableau d'indices sur la
  pile (`[usize; 16]`, les blocs Vanilla ont ≤ 7 propriétés) au lieu d'un
  `vec!` par cellule connectée (chemin chaud collisions/mesher).
- **Collisions** (`physics/collision.rs`, `world/block_model.rs`) : table dense
  `FastStateCollision` (boîtes, famille de connexion, drapeau poudreuse) lue en
  un accès dans `boxes_for_state_ctx` au lieu de quatre `OnceLock` /
  `state_count()` par voxel ; `connected_state_with_family` évite un second
  `state_connect_family`.
- **Mesure reproductible** (`physics::collision::tests::bench_collision_marche_et_obstacles`,
  `--ignored`, 200 000 `resolve_collision` sur terrain plat avec dalles,
  escaliers, barrière et muret, même machine/profil test) : **457,7 ms → 288,8 ms**
  (≈ ×1,58, 2,29 µs → 1,44 µs/appel).
- **Tests** : `physics::collision::tests` **21 passés** (1 ignoré : bench),
  `world::block_model::tests` **11 passés**.

### Audio : musique de biome (`Biome.getBackgroundMusic`) et `Musics.END_BOSS`
- **Données de biome** (`world/gen/biome.rs`) : `Biome::music_event` résout
  l'événement `music` des fichiers `worldgen/biome/*.json` en nom court sans
  namespace (`music.overworld.badlands`, `music.nether.crimson_forest`…) ;
  nouveau helper `biome_tag::plays_underwater_music` portant le tag
  `#minecraft:plays_underwater_music` (`#is_ocean` ∪ `#is_river`, résolution
  récursive des tags depuis `worldgen/tags/worldgen/biome/`).
- **Gestionnaire de musique** (`audio/music.rs`) : `MusicSituation` gagne
  `EndBoss` (`music.dragon`, 0..0 ticks, `replaceCurrentMusic = true`) et
  `Biome(&'static str)` (pistes chargées depuis `sounds.json` pour tous les
  événements `music.*`, silence de jeu 12 000–24 000 ticks,
  `replaceCurrentMusic = false`, évitement de répétition immédiate par
  événement) ; `MusicManager::is_playing_event` expose
  `MusicManager.isPlayingMusic` et `AudioEngine::is_playing_music_event` le
  relaie.
- **Sélection** (`app/frame.rs`, `situational_music`) : port de
  `Minecraft.getSituationalMusic` — End (boss → `END_BOSS`, sinon `END`) ;
  sous l'eau si le biome est dans `#plays_underwater_music` ou si la piste
  `music.under_water` est déjà en cours ; créatif hors Nether → `CREATIVE` ;
  sinon musique du biome (`Biome.getBackgroundMusic`) ou `Musics.GAME`.
- **Tests** : `audio::music::tests` **13 passés** (dont
  `musique_de_biome_et_boss_de_l_end`),
  `app::frame::situational_music_tests`,
  `world::gen::biome::tests::musique_de_biome_et_tag_sous_marin`.

### Gameplay : enchantements de déplacement (Depth Strider, Swift Sneak, Soul Speed)
- **Physique** (`physics/player.rs`) : les trois enchantements de bottes/jambières
  étaient calculés par `entity::enchant_effects` mais jamais consommés par la
  physique. `PlayerPhysics` porte désormais `depth_strider`, `swift_sneak` et
  `soul_speed` (renseignés par `App::update_physics`), et applique les formules
  Vanilla 1.20.1 :
  · **Depth Strider** (`LivingEntity.travel`, branche eau) : niveau borné à 3,
    ×0,5 hors sol ; traînée horizontale `f4 += (0.54600006 − f4) × f6/3`
    (sprint 0,9 / nage 0,8, puis `DOLPHINS_GRACE` 0,96 prioritaire) et impulsion
    `f5 += (getSpeed() − 0,02) × f6/3` ;
  · **Swift Sneak** (`LocalPlayer.aiStep` → `Input.tick`) : facteur accroupi
    `clamp(0.3 + 0.15 × niveau, 0, 1)` au lieu de 0,3 fixe (III = 75 %) ;
  · **Soul Speed** (`LivingEntity.baseTick` / `tryAddSoulSpeed` /
    `getBlockSpeedFactor`) : actif sur `soul_sand`/`soul_soil` sous
    `getBlockPosBelowThatAffectsMyMovement`, hors vol et hors vol plané, bloc des
    pieds non aérien ; annule le ×0,4 du sable des âmes et applique
    `1.3 + 0.105 × niveau` à l'attribut `MOVEMENT_SPEED` (I = 1,405).
- **Câblage app** (`app/gameplay.rs`) : niveaux relus sur l'armure avant chaque
  tick ; Soul Speed actif → usure des bottes 4 %/tick hors créatif
  (`tryAddSoulSpeed`, avec Solidité) et particules `SOUL` + son
  `particle.soul_escape` (`tickCount % 5 == 0`, vitesse horizontale non nulle,
  hors spectateur, volume 0/0,6 et pitch `0,6 + rand × 0,4`).
- **Tests** : `physics::player::tests::depth_strider_trainee_aquatique`,
  `swift_sneak_accelere_l_accroupi`,
  `soul_speed_annule_ralentissement_et_accelere`,
  `app::gameplay::tests::enchantements_de_deplacement_transmis_a_la_physique` ;
  `physics::player::tests` **66 passés**.

### Rendu : collisions de blocs et `move()` des particules (`Particle.move`)
- **Physique des particules** (`render/particles.rs`) : portage de
  `Particle.move` quand un monde est lié (`bind_world`, verrou `try_lock`
  non bloquant tenu une fois par tick) — AABB par type (`setSize` : 0.01 pour
  pluie/éclats/`DripParticle`, 0.02 pour bulles/villegeois, 0.25 pour fumée de
  feu de camp, `size/2` exact pour `CherryParticle`, 0.2 par défaut), balayage
  `physics::collision::sweep_movement` (`Entity.collideBoundingBox`), limite
  Vanilla `100²`, `xd`/`zd` remis à zéro sur blocage, `onGround` qui applique
  la traînée horizontale ×0.7 après la friction, `hasPhysics=false` respecté
  (`Crit`/`DamageIndicator`, `DragonBreath`, `Enchantment`, `Heart`/
  `AngryVillager`, `Sneeze`, `SculkCharge`/`SculkChargePop`, `EntityEffect`,
  `CurrentDown`, `SporeBlossomAir`, `Glow`/`WaxOn`/`WaxOff`/`ElectricSpark`)
  et `speedUpWhenYMotionIsBlocked` ×1.1 (`Smoke`/`LargeSmoke`/`Ash`, `Heart`/
  `AngryVillager`, `Note`, `Dust`/`DustColorTransition`, `EntityEffect`,
  `Glow`/`WaxOn`/`WaxOff`/`ElectricSpark`).
- **Écarts documentés** : `stoppedByCollision` n'est pas mémorisé (la vitesse
  verticale est annulée à l'impact, équivalent au repos tant que le sol reste
  présent) ; largeur dynamique de `WakeParticle` laissée à 0.01 ; types sans
  déplacement dans leur `tick` Java (`HugeExplosion`) inchangés.
- **Tests** : `render::particles::tests` **43 passés** (1 ignoré), dont
  `particule_collision_sol_has_physics_et_speed_up` (sol pierre, blocage
  horizontal, traversée `CritParticle`, `speedUp` de `NoteParticle`, intégration
  sans monde lié).

### Moteur éditions de blocs : chemin chaud de `set_state_world` accéléré
- **`set_state_world_no_update` / `mark_block_sections_dirty`**
  (`world/world.rs`) : les IDs spéciaux consultés à chaque édition
  (`lightning_rod`, `lodestone`, `end_gateway`, `end_portal`) sont résolus une
  fois dans `OnceLock` (fin des `id_by_name` / `block_name` par édition) ;
  `dirty_sections` passe sur `ChunkHasher` (`SectionSet` FxHash au lieu du
  SipHash par défaut, avec `write_u8` dédié) ; `light_props_differ` n'est
  évalué qu'une fois ; la liste des voisins sales et les fenêtres de runs
  utilisent des tableaux fixes sur la pile (fin des `Vec` par édition) ;
  `touch_chunk_dirty` verrouille le chunk sans cloner l'`Arc`.
- **Mesure reproductible** (`world::world::tests::bench_set_state_world`,
  `--ignored`, 200 000 éditions pierre ↔ terre dans un chunk éclairé, profil
  test) : édition intérieure **168 → 59 ns** (≈ ×2,8), édition en bord de chunk
  **406 → 140 ns** (≈ ×2,9).
- **Tests** : `world::world::tests` **45 passés** (5 ignorés),
  `world::chunk::` **30 passés** (2 ignorés), `physics::collision::tests`
  **21 passés** (1 ignoré), `world::tick::tests` **20 passés** (1 ignoré).

### Moteur chargement : `Chunk::from_states` en une seule passe
- **Import Anvil** (`world/chunk.rs`) : `Chunk::from_states` construisait la
  palette en un premier parcours de 98 304 états puis refaisait un second
  parcours avec une recherche `HashMap` et une division par section par voxel.
  Le chunk est désormais construit en **une seule passe** par section : la
  palette (état → index) et les indices 8/16 bits sont écrits ensemble, la
  bascule 16 bits (> 256 états) recopie le préfixe déjà écrit, et les compteurs
  `section_non_air`/`section_non_air_counts` sont accumulés par section sans
  division. Ordre de palette et invariant « air à l'index 0 » inchangés.
- **Mesure reproductible** (`world::chunk::tests::bench_palette_chunk`,
  `--ignored`, 50 × 98 304 états, même machine/profil test, mesures alternées) :
  `from_states` **0,87 ms → 0,72 ms** par chunk (≈ −17 %).
- **Tests** : `world::chunk::tests` **13 passés** (dont
  `from_states_builds_palette_and_16bit`), `world::java::` **30 passés**.

### Statistiques Vanilla : interactions, ouvertures et actions du joueur câblées
- **Module `statistics.rs` / `saves.rs`** : ajout des compteurs `minecraft:custom`
  1.20.1 encore absents du General (`interact_with_{anvil,beacon,brewingstand,campfire,cartography_table,grindstone,lectern,loom,smithing_table,stonecutter}`,
  `inspect_{dropper,hopper,dispenser}`, `open_{chest,barrel,enderchest,shulker_box}`,
  `trigger_trapped_chest`, `play_record`, `sleep_in_bed`, `bell_ring`,
  `target_hit`, `eat_cake_slice`, `fill_cauldron`, `use_cauldron`,
  `clean_{armor,banner,shulker_box}`, `pot_flower`,
  `talked_to_villager`, `traded_with_villager`, `enchant_item`,
  `raid_trigger`, `raid_win`), persistés dans `progress.json`
  (`SavedStatistics`, rétrocompatible via `serde(default)`) et affichés dans
  l'onglet General (libellés `stat.minecraft.*` triés).
- **Câblage fidèle** :
  · `app/containers.rs` : ouverture coffre/coffre piégé (`getOpenChestStat`),
  entonnoir (`inspect_hopper`), tonneau, boîte de shulker, coffre de l'Ender,
  distributeur/goutteur (`inspect_*`), balise, enchantement appliqué
  (`enchant_item`), commerce prélevé (`traded_with_villager`) ;
  · `app/gameplay.rs` : stations artisanales (`interact_with_*` sauf table
  d'enchantement, absente de `Stats.java`), pupitre, cloche, pot de fleurs,
  part de gâteau (gâteau et gâteau-bougie), juke-box (`play_record`),
  feu de camp (nourriture placée), chaudron (`fill_cauldron`/`use_cauldron` et
  `clean_*`), lit (`sleep_in_bed`), pêche (`fish_caught`), objet jeté par le
  joueur (`drop` : touche Q, clic hors fenêtre, curseur), dégâts infligés au
  corps à corps (`damage_dealt`, retirés réels comme `Player.attack`) ;
  · `app/mobs.rs` : villageois ouvert (`talked_to_villager`), cible touchée à
  l'arc (`target_hit`), raid déclenché/gagné (`raid_trigger`/`raid_win`),
  coup de poing de secours (`damage_dealt`).
- **Tests** : `statistics::tests::statistiques_interactions_et_actions_completes`,
  `app::containers::tests::open_containers_increment_vanilla_stats`,
  `app::gameplay::tests::clic_droit_stations_incrementent_statistiques`.

### Artisanat : restes d'ingrédients des recettes ordinaires (`craftRemainder`)
- **Module `container/special_recipes.rs` / `container/mod.rs`** :
  `crafting_remainder` porte les cinq `Item.Properties.craftRemainder` de
  `Items.java` 1.20.1 (seaux d'eau/de lave/lait → seau vide ; bouteille de miel
  et souffle du dragon → bouteille vide). `Container::refresh` alimente
  `craft_remaining` pour les recettes façonnées/sans forme ordinaires, et
  `consume_craft_ingredients` rend le reste dans la case vidée : un gâteau rend
  ses 3 seaux, un bloc de miel rend ses 4 bouteilles en verre (au lieu de les
  consommer).
- **Tests** : `container::tests::reste_d_ingredient_ordinaire_seau_et_bouteille`.

### Artisanat : recettes spéciales Vanilla (teinture, bannières, livres, feux d'artifice, cartes, réparation, shulker, flèches)
- **Module `container/special_recipes.rs`** : portage fidèle des 11 recettes
  spéciales `CustomRecipe` encore non simulées (14/14 avec bouclier, ragoût et
  pot décoré) :
  · `ArmorDyeRecipe` + `DyeableLeatherItem.dyeArmor` (armure en cuir et armure
    de cheval en cuir, table diffuse exacte, moyenne pondérée par le canal max,
    couleur existante incluse) ;
  · `BannerDuplicateRecipe` (même couleur, ≤ 6 motifs, bannière à motifs rendue
    dans la grille par `getRemainingItems`) ;
  · `BookCloningRecipe` (3×3, 1 livre écrit tagué + N livres vierges → N copies
    `generation + 1`, livre écrit original rendu, génération ≥ 2 refusée) ;
  · `FireworkRocketRecipe` (papier + 1..3 poudres + étoiles : ×3 fusées,
    `Flight` = poudre, explosions des étoiles dans l'ordre de la grille) ;
  · `FireworkStarRecipe` (forme `fire_charge`/`feather`/`gold_nugget`/têtes,
    `Trail` diamant, `Flicker` poussière lumineuse, `Colors` des teintures) ;
  · `FireworkStarFadeRecipe` (étoile + teintures → `FadeColors`, reste copié) ;
  · `MapCloningRecipe` (3×3, carte remplie + N cartes vierges → N+1 copies) ;
  · `MapExtendingRecipe` (couronne de 8 papiers + carte remplie échelle < 4 non
    d'exploration → `map_scale_direction = 1`) ;
  · `RepairItemRecipe` (deux outils/armures identiques non empilés :
    `damage = max − (a + b + 5 % max)`, seules les malédictions fusionnées au
    niveau max) ;
  · `ShulkerBoxColoring` (boîte + teinture → boîte colorée, tag/`ItemMeta`
    recopié) ;
  · `TippedArrowRecipe` (grille 3×3 exacte 8 flèches + potion persistante
    centrale → 8 flèches imprégnées `Potion` + `CustomPotionEffects`).
- **Conteneur** (`container/mod.rs`) : `Container::refresh` évalue ces recettes
  avant le matcher générique ; nouveau champ `craft_remaining` et
  `consume_craft_ingredients(inv)` reproduisent `ResultSlot.onTake` +
  `getRemainingItems` (reste remis dans la case vidée, cumulé si identique,
  sinon versé à l'inventaire). `advancement_craft_snapshot` transmet la
  source `<recette>.json` de ces recettes à `RecipeCraftedTrigger`.
- **Tests** : `container::special_recipes::tests` **7 passés**,
  `container::tests::recettes_speciales_duplication_banniere_et_copie_livre`,
  `container::` **241 passés**, `advancement` **97 passés**.

### Moteur mesher : bordures de voisins compactées sur la bande de section
- **Fenêtre compacte** (`world/world.rs`, `world/chunk.rs`, `world/mesher/greedy.rs`,
  `world/light.rs`) : `NeighborBorders` porte `y0`/`rows` et
  `cell_index(t, y)` ; `neighbor_borders_band` n'alloue plus 12 tableaux de
  `16 × 384` cellules (≈ 123 Kio) par re-maillage de section mais
  `16 × rows` (≈ 21 Kio pour une fenêtre de 66 couches, ×6 moins), et
  `copy_border_column`/`copy_border_row` écrivent l'index compact
  `[t * rows + (y − y0)]` avec la lumière copiée dans la même boucle. La copie
  complète (`y0 = 0`, `rows = 384`) garde exactement l'ancienne disposition
  `[t * 384 + y]` (aucun changement pour le mesher asynchrone ni la lumière).
  `MeshCtx::block`/`light` et `FocusGrid::border_cell` passent par
  `cell_index`.
- **Mesure reproductible**
  (`world::world::tests::bench_copier_bordures`, `--ignored`, 2 000 copies,
  même machine/profil test) : bande de section **14,31 ms → 11,95 ms**
  (≈ −17 %), copie complète inchangée (≈ 64 ms).
- **Tests** : `world::world::tests::neighbor_borders_band_egale_la_fenetre_du_complet`
  vérifie en plus `y0`/`rows`, la longueur compacte des tableaux et les bornes
  de `cell_index` ; `mesher::` **79 passés**, `world::chunk::` **30 passés**,
  `neighbor_borders` **3 passés**.

### Rendu : cœurs gelés, tremblement `isShaking` et brouillard de cécité
- **Cœurs gelés** (`ui/hud.rs`, `app/gui.rs`) : `heart_type_for_effects`
  prend `fully_frozen` (`Player.isFullyFrozen()` = `ticks_frozen >= 140`) après
  Poison et Wither, comme `Gui.HeartType.forPlayer` : un joueur entièrement
  gelé affiche les cœurs `Frozen` (`icons.png`, déjà cartographiés).
- **Tremblement `isShaking`** (`render/entity/animation.rs`,
  `render/entity/mod.rs`, `entity/mob.rs`) : nouvel état
  `EntityAnimationState::shaking` alimenté par `Mob::is_fully_frozen()` et
  `ZombieVillager.is_converting()` (comme `LivingEntityRenderer.isShaking` /
  `ZombieVillagerRenderer.isShaking`) ; `entity_layers_ext` applique
  `cos(tickCount × 3,25) × π × 0,4` degrés au lacet de tout mob concerné (le
  cas Strider `isSuffocating` reste combiné) et `is_idle` en tient compte.
- **Brouillard de cécité** (`render/sky.rs`, `render/mod.rs`,
  `app/frame.rs`) : `Renderer::set_blindness` publie la durée de l'effet
  `minecraft:blindness` (`-1` infini) ; `fog_parameters` applique
  `BlindnessFogFunction` (`f = 5` si infini, sinon `lerp(min(1, durée/20),
  distance·16, 5)`, `start = 0.25f`, `end = f`) avant Darkness et avant l'eau,
  lave/poudreuse gardant la priorité ; `effective_fog_color` applique
  `getModifiedVoidDarkness` (`(1 − durée/20)²` dans les 19 derniers ticks).
  L'ordre des priorités de `FogRenderer.setupFog` est désormais respecté
  (lave/poudreuse > effets > eau > dimension).
- **Tests** : `ui::hud::tests` **32 passés** (dont
  `etat_des_coeurs_depuis_les_effets` étendu à Frozen),
  `render::sky::tests` **19 passés** (dont `brouillard_cecite_vanilla`),
  `render::entity::tests` **22 passés** (tremblement générique sur un modèle
  autre que Strider), `gel_des_mobs_poudreuse_ralentissement_et_immunites`.

### Moteur mesher : cache de variantes multi-entrées par worker
- **Cache thread-local** (`world/mesher/models.rs`) : au-delà de
  `LAST_VARIANT` (dernier état), chaque worker de l'`AsyncMesher` garde un
  cache `RefCell<HashMap<(bloc, état), Arc<Vec<Arc<VariantEntry>>>>>`
  (borné à 8 192 entrées, vidé au-delà). Les sections alternant plusieurs
  états non cubiques (végétation, clôtures, murets, escaliers, vitres,
  portes…) ne prennent plus le `Mutex` global ni ne re-clonent la table à
  chaque appel ; la table globale reste construite/consultée à froid, les
  entrées renvoyées sont les mêmes `Arc`.
- **Mesure reproductible**
  (`world::mesher::models::tests::bench_variantes_par_thread`, `--ignored`,
  8 états non cubiques × 2 000 × 4 workers concurrents) : verrou global
  **7,16 ms** → cache worker **1,63 ms** (≈ ×4,4).
- **Tests** : `world::mesher::` **79 passés** (4 ignorés : benches), dont
  `world::mesher::models::tests` **24 passés**.

### Moteur streaming : sélection des chunks manquants sans tri complet
- **Sélection** (`world/streaming.rs`) : `limit_to_nearest` utilise
  `select_nth_unstable_by_key` (clé totale identique `(distance², x, z)`) pour
  isoler les `budget` clés les plus proches parmi toutes les clés manquantes,
  puis ne trie que ces `budget` clés (16 par défaut en jeu) au lieu de trier
  les ~2 000–2 600 clés du carré de streaming à chaque frame ; `budget == 0`
  vide directement la liste. `sort_by_distance` partage la même clé et passe
  en tri instable (déjà uniquement ordonné par clé totale). Ensemble et ordre
  finaux strictement identiques à l'ancien tri complet + troncature.
- **Mesure reproductible**
  (`world::streaming::tests::bench_limit_to_nearest`, `--ignored`, 2 209 clés
  47×47, budget 16, 50 itérations) : tri complet **4,79 ms** → sélection
  **1,20 ms** (≈ ×4), avec vérification d'égalité exacte de la liste obtenue.
- **Tests** : `world::streaming::tests` **8 passés** (1 ignoré : bench),
  dont `limit_to_nearest_orders_and_truncates`.

### Moteur block entities : ticks stables sans réécriture ni invalidation du snapshot de rendu
- **Registre** (`world/block_entity/mod.rs`) : `Registry::insert_if_changed`
  compare l'entité (dérivation `PartialEq`) et ne réécrit ni ne bumpe la
  version/`epoch` que si le tick a réellement changé l'état ; `tick_filtered`
  l'utilise à la réécriture. `registered_entries()` (couples position/type en
  un verrou) et `forget_many()` (retraits en un verrou, mêmes nettoyages
  latéraux que `forget`) réduisent les verrous globaux de l'élagage
  (`app/containers.rs::prune_block_entity_registry`, désormais un
  `registered_entries` + un `forget_many` au lieu d'un `registered_positions`,
  un `kind_at` et un `forget` par position).
- **Sculk** (`sculk_sensor.rs`, `sculk_shrieker.rs`, `sculk_catalyst.rs`) :
  l'état adopté est mémorisé avant tick et l'écriture persistée n'a lieu que
  s'il a changé (ou s'il n'était pas encore enregistré). Un capteur/hurleur/
  catalyseur au repos ne bumpe plus l'epoch du registre à 20 Hz, ce qui laisse
  le snapshot de rendu partagé valide (fin des clones/tris de toutes les block
  entities 20 fois par seconde).
- **Mesure reproductible**
  (`world::block_entity::tests::bench_snapshot_partage_apres_tick`, `--ignored`,
  2040 block entities, 100 itérations) : clone/tri systématique **88,21 ms**
  (0,882 ms/itération) → cache partagé + `tick_all` **2,32 ms**
  (0,023 ms/itération, ≈ ×38).
- **Tests** : `world::block_entity::tests::tick_sans_changement_ne_bumpe_pas_la_version`,
  `world::block_entity::sculk_sensor::tests::capteur_au_repos_ne_reecrit_pas_l_etat`,
  `sculk_` **48 passés**, `world::block_entity::tests` **41 passés** (les deux
  tests historiques sans `test_lock` repassent seuls, flakiness préexistante).

### Moteur météo : précipitation et hauteur de ciel accélérées (cache de chaudrons, tables denses)
- **Précipitation** (`world/block/mod.rs`, `world/block/cauldron.rs`,
  `world/chunk.rs`) : `precipitation_tick` ne trie plus toutes les clés de
  chunks chargés ni ne rescanne 98 304 voxels par chunk à chaudron et par
  tick ; il filtre d'abord les chunks par palette (`Chunk::contains_any_block_ids`,
  qui lit `palette_blocks` sans repasser par `block_of_state`), trie seulement
  ces clés (même ordre de tirages RNG que Vanilla) et lit les positions de
  chaudrons dans un cache par chunk (`Chunk::cauldron_positions`, invalidé par
  `set_state` quand un chaudron est posé ou retiré, seulement si le cache
  existe). Ajout de `cauldron::block_ids()` et d'une table dense
  `cauldron::is_cauldron` (au lieu d'une recherche de nom de bloc par appel).
- **Hauteur de ciel** (`world/block/environment.rs`, `world/chunk.rs`) :
  `ice_and_snow_tick` utilise `Chunk::highest_motion_blocking_y` (saut des
  sections 16³ vides) au lieu de balayer ~300 blocs d'air au-dessus du relief ;
  `sky_open` parcourt la colonne depuis le sommet en sautant les sections
  vides et s'arrête dès qu'il passe sous `y` (équivalent exact, y compris pour
  un cauldron à `y = 300`).
- **Mesure reproductible** (`world::block::environment::tests::bench_precipitation_et_neige`,
  `--ignored`, 10×10 chunks, terrain 80 blocs, 25 chaudrons, 100 ticks, même
  machine/profil test) : précipitation **3,717 ms/tick → 0,140 ms/tick**
  (≈ ×26) à suite RNG et état de chaudron identiques à l'ancien algorithme ;
  neige/glace 0,018 ms/tick.
- **Tests** : `world::block::` **187 passés** (1 ignoré),
  `world::chunk::` **30 passés** (2 ignorés), `world::tick::` **20 passés**
  (1 ignoré), `weather` **20 passés**, dont
  `cache_positions_chaudron_invalide_aux_editions` et
  `world::block::cauldron::tests::world_tick_applique_la_pluie`.

### Artisanat : recette spéciale du pot décoré (`DecoratedPotRecipe`)
- **Module `container/decorated_pot.rs`** : portage fidèle de
  `DecoratedPotRecipe` (3×3 uniquement, cases en croix 1/3/5/7 avec un item du
  tag `#minecraft:decorated_pot_ingredients` — brique ou fragment de poterie —
  et les cinq autres cases vides) ; le résultat `decorated_pot` porte
  `BlockEntityTag.sherds` dans l'ordre `Decorations(back, left, right, front)`
  = grille 1, 3, 5, 7, préfixé `minecraft:` comme `Decorations.save`. Le pot
  posé reprend ensuite ses quatre faces par le chemin existant
  (`DecoratedPotBlockEntity.setFromItem`).
- **Conteneur** (`container/mod.rs`) : `Container::refresh` évalue la recette
  spéciale après bouclier/ragoût et transmet `result_meta` jusqu'au curseur.
- **Advancement** (`app/containers.rs`) : `advancement_craft_snapshot`
  identifie `decorated_pot` et transmet les quatre ingrédients de la croix à
  `RecipeCraftedTrigger` (déclenche `adventure/craft_decorated_pot_using_only_sherds`
  uniquement quand les quatre sont des fragments, pas des briques).
- **Tests** : `container::decorated_pot::tests::` **2 passés**,
  `container::tests::pot_decore_recette_speciale_et_sherds`, `container::`
  **233 passés**, `ragoût_suspect` **5 passés**, `decorated_pot` **9 passés**.

### Moteur mesher : fenêtres entièrement vides ignorées dans `mesh_column_sections`
- **Court-circuit** (`world/mesher/mod.rs`) : `GreedyMesher::mesh_column_sections`
  ne construit plus la grille dense 18 × 66 × 18 ni n'extrait les six faces
  pour une fenêtre de [`RUN_SECTIONS`] sections dont toutes les sections sont
  vides (ciel au-dessus du terrain, profondeur sous le terrain) : elle émet
  directement ses sections `None`, résultat identique bit pour bit à
  `mesh_section_with_borders` (aucune face ne peut démarrer ni se fusionner
  dans une fenêtre vide).
- **Mesure reproductible** (`world::mesher::tests::bench_mesh_column_sections_16`,
  16 colonnes seed 42, même machine, profil test) : **3,76 ms/colonne →
  2,88 ms/colonne** (≈ −23 %) à nombre de quads identique (84 717).
- **Tests** : `world::mesher::tests::` **8 passés** (2 ignorés : benches),
  dont `mesh_column_sections_identique_aux_sections_isolees` qui vérifie
  l'identité exacte sommets/indices/sections avec le maillage section par
  section.

### Création de monde : coffre bonus posé une seule fois au spawn initial (`generateBonusChest`)
- **Champ `initialized`** (`saves.rs`) : `WorldSave` porte
  `PrimaryLevelData.isInitialized` (`serde(default = true)` : les anciens
  `level.json` et les mondes Java restent « initialisés ») ; `create_from` le
  met à `false` pour un monde natif neuf, ce qui déclenche le spawn initial au
  premier chargement puis sa persistance immédiate dans `level.json`.
- **Pose fidèle** (`world/gen/feature/types.rs`) : `BonusChestFeature.place`
  est factorisé en `place_bonus_chest_in` sur un trait `BonusChestLevel`
  (`WorldGenRegion` pour la décoration, adaptateur `World` au chargement) ;
  même ordre `Util.toShuffledList` (x puis z), heightmap
  `MOTION_BLOCKING_NO_LEAVES` du chunk de spawn, coffre + table
  `chests/spawn_bonus_chest` (`nextLong` consommé) et torches sur les côtés à
  support solide. Le coffre est enregistré comme vrai block entity
  `ChestState` portant la `LootTable` et ses écritures rejoignent
  `states.json` ; le RNG est dérivé de la graine du monde (écart documenté :
  le worker n'a pas le `serverlevel.random` partagé).
- **Tests** : `app::session::tests::bonus_chest_pose_une_fois_au_chargement_neuf`
  (coffre unique, torches, `LootTable`, `states.json`, pas de seconde pose au
  rechargement), `world::gen::tests_features::bonus_chest_places_chest_loot_table_and_torches`,
  `saves::tests::` **60 passés**, `load_world_blocking*` **7 passés**.

### Moteur worldgen : génération de terrain accélérée (veines hors plage, biomes de carvers en cache, surface sans recherche de noms)
- **Veines de minerai** (`world/gen/ore_veinifier.rs`) : garde de plage
  équivalente à Java (`cuivre y ∈ [0, 50]`, `fer y ∈ [-60, -8]`) — hors de
  `[-60, 50]`, `compute` renvoie `None` sans évaluer `vein_toggle` (71 % du
  monde vertical).
- **Boucle `fillFromNoise`** (`world/gen/chunk_gen.rs`) : quand la densité est
  positive, l'aquifère renvoie toujours `None` (`should_schedule_fluid_update`
  remis à faux sans autre effet) ; le remplissage consulte directement
  `ore_veinifier` sans dispatch dynamique ni sélection d'aquifère.
- **Biomes des carvers** (`world/gen/carver.rs`) : `apply_carvers` lit les
  biomes des 17×17 chunks voisins via `biome_at_quart_cached` (cache
  thread-local, mêmes valeurs, recoupement entre chunks) au lieu de recalculer
  le multi-noise 289 fois par chunk.
- **Surface `buildSurface`** (`world/gen/surface.rs`) : lecture groupée
  état + bloc (`state_and_block_in_bounds`) et tests air/fluide/pierre sur
  l'ID de bloc (table de palette), sans `block_of_state` ni comparaison de noms
  par voxel ; `is_fluid_block` (`world/gen/blocks.rs`) se réduit aux IDs
  `water`/`lava` (équivalent exact de `minecraft_data::is_fluid`).
- **Registre d'états** (`world/block/registry.rs`) : table dense
  `default_state_of_block` pour `default_state` (un appel par voxel non-air
  en génération) et raccourci `state == 0` dans `is_air_state`.
- **Mesure reproductible** (`world::gen::tests_structures::structures_performance`,
  16 chunks graine 42, même machine, profil test) : terrain + structures
  **15,20 ms/chunk → 13,86–13,87 ms/chunk** (≈ −9 %), sur la base du wave
  précédent à 15,20 ms/chunk.
- **Tests** : `world::gen::tests_structures::` **46 passés** (dont
  `structures_performance`), `world::gen::tests_surface::` **14 passés**
  (1 ignoré), `world::gen::tests_chunk::` **18 passés**,
  `world::gen::tests::` **21 passés**, `world::block::registry::` **7 passés**.


### Rendu : particules `SCULK_CHARGE`/`SCULK_CHARGE_POP`, `SONIC_BOOM` et `EGG_CRACK` (événements 3006/3009 et rotation des quads)
- **Particules sculk** (`render/particles.rs`) : ajout de
  `ParticleKind::SculkCharge { roll_bits }` (`SculkChargeParticle` : friction
  0,96, `scale(1.5)`, durée 8..19, sprites `sculk_charge_0..6`),
  `SculkChargePop` (`SculkChargePopParticle` : durée 6..9,
  `sculk_charge_pop_0..3`) et `SonicBoom` (`SonicBoomParticle` : durée 16,
  largeur 3, `sonic_boom_0..15`, lumière pleine). Éclairage `240`
  (`pack_light(0,15)`) pour les charges et pops, plein jour pour `SONIC_BOOM`.
- **`levelEvent(3006)`** (`render/particles.rs`,
  `world/block_entity/sculk_catalyst.rs`, `app/frame.rs`) :
  `SculkSpreader.updateCursors` met en file `SculkChargeEvent { pos, value,
  full_block }` dans `World::pending_sculk_charge_events` (pop à charge
  éteinte avec `isCollisionShapeFullBlock` lu sur le monde, charge
  `(i << 6) | pack(facings)` pour les curseurs survivants, tri déterministe
  des positions). `ParticleSystem::spawn_sculk_charge_event` rejoue
  `LevelRenderer.levelEvent(3006)` : 40 pops rayon 0,45 sur bloc plein ou 20
  rayon 0,25, faces `facings` à offset 0,35 ou six faces à 0,57/0,65 si `b0 ==
  0`, vitesses `±0,005`, son `block.sculk.charge` avec tirage
  `0,3 + 0,1·k` et volume/pitch Vanilla. Nouvelle entrée audio
  `SoundEvent::SculkBlockCharge` (`block/sculk/charge1..5`).
- **`SONIC_BOOM` du Warden** (`entity/mob.rs`, `app/mobs.rs`) :
  `MobParticleKind::SonicBoom`, une particule par bloc de `1` à
  `floor(distance) + 6` le long du rayon (de `position + 1,6` vers les yeux de
  la cible) ; nouveau tirage gris `r·0,6 + 0,4` dans le constructeur.
- **`EGG_CRACK`** (`render/particles.rs`, `world/block/sniffer_egg.rs`,
  `app/frame.rs`) : `ParticleKind::EggCrack`
  (`SuspendedTownParticle.EggCrackProvider`, durée 20..100, friction 0,99,
  vitesse ×0,02, sprite `glint`) ; `levelEvent(3009)` émis par
  `SnifferEggBlock.onPlace` sur mousse (`World::pending_egg_crack_events`) et
  rendu par `spawn_egg_crack_faces` (3..6 particules par face, six faces,
  vitesse uniforme ±0,5).
- **Rotation des quads** (`render/particles.wgsl`, `render/particles.rs`) :
  `ParticleInstance` porte `roll` (attribut GPU 7) ; le vertex shader applique
  `rotateZ(roll)` (`SingleQuadParticle.render`) — `SculkCharge` transmet le
  `roll` Vanilla (π pour DOWN ou pour UP selon la branche), les autres types
  restent à 0.
- **Tests** : `render::particles::` **42 passés** (1 ignoré), dont
  `level_event_3006_charge_pop_et_son`, `level_event_3009_egg_crack_six_faces`,
  `instance_gpu_porte_le_roll_sculk_charge` et
  `particules_sculk_charge_pop_sonic_boom_et_egg_crack` ;
  `world::block_entity::sculk_catalyst::` **14 passés** (dont
  `level_event_3006_emis_par_le_spreader`), `world::block::sniffer_egg::`
  **3 passés**, `warden_*` **16 passés**, `audio::footsteps::` **27 passés** ;
  `shader_validation::tous_les_shaders_wgsl_compilent` vert.


### Sauvegarde native : heure du monde, météo et point de spawn persistés
- **`level.json` enrichi** (`saves.rs`) : `WorldSave` porte désormais
  `world_time` (heure en ticks, `DayTime`/`Time`), `weather` (0 clair,
  1 pluie, 2 orage), `weather_time` (`rainTime`/`thunderTime`, défaut -1) et
  `spawn` (point de spawn/réapparition en coordonnées moteur, `None` = spawn
  généré). Tous ont des défauts Vanilla (`serde(default)`) : les anciens
  `level.json` restent lisibles.
- **Import Java** (`saves.rs`) : `load_java_save` lit `DayTime`/`Time`,
  `raining`/`thundering`, `rainTime`/`thunderTime` et `SpawnX/Y/Z` (convertis
  en coordonnées moteur `y + 64`) dans le `WorldSave` en lecture seule.
- **Session** (`app/session.rs`) : `finish_world_load` restaure l'horloge, la
  météo (avec `WeatherLevels::prepare_weather`) et le point de spawn (utilisé
  pour le joueur et l'autoplay) ; `save_world` réécrit ces champs dans
  `level.json` et le cache `world_saves` (lit, ancre, `/setworldspawn` et
  sommeil comprises). Les mondes Java restent en lecture seule.
- **Tests** : `save_world_persiste_heure_meteo_et_spawn` (aller-retour disque
  et compatibilité d'un `level.json` sans champs).

### Physique : friction, vitesse et saut des blocs (glace, slime, sable des âmes, miel)
- **Propriétés Vanilla des blocs** (`world/block/mod.rs`) : `block_friction`
  (glace/glace compactée/glace givrée 0,98, glace bleue 0,989, bloc de slime
  0,8, défaut 0,6), `block_speed_factor` (sable des âmes 0,4, bloc de miel
  0,4), `block_jump_factor` (miel 0,5), et lectures positionnelles fidèles à
  `Entity.getBlockPosBelowThatAffectsMyMovement` (`getOnPos(0.500001F)`) /
  `Entity.getBlockSpeedFactor` (eau et colonne de bulles sans repli sur le
  bloc du dessous). `world::vehicle::block_friction` délègue désormais à ce
  helper (bateaux, orbes d'XP, véhicules).
- **Joueur** (`physics/player.rs`) : la physique lit la friction du bloc sous
  les pieds pour l'accélération et la traînée au sol (glissade sur glace,
  glace bleue, slime), applique `speedFactor` au déplacement horizontal
  (ralentissement sable des âmes/miel) en marche et en vol créatif, et
  applique `jumpFactor` à la base 0,42 du saut (saut réduit sur miel, Jump
  Boost additif inchangé).
- **Mobs** (`entity/mob.rs`) : friction dynamique sous les pieds (déplacement
  libre, `LivingEntity.travel`, `FlyingMob.travel`), `jumpFactor` au saut des
  buts, et `speedFactor` appliqué au déplacement/vitesse horizontale dans
  `move_and_collide`.
- **Montures et items** (`app/mobs.rs`, `entity/mod.rs`) : les chevaux/chameaux
  montés utilisent la friction réelle du bloc sous eux ; `ItemEntity` lit la
  friction du bloc sous lui (`getBlockPosBelowThatAffectsMyMovement`) pour sa
  traînée au sol (0,98 × friction).
- **Tests** : `friction_glace_facteurs_sable_ames_et_miel` (propriétés,
  ralentissement sable des âmes, glissade sur glace, saut sur miel) ;
  `physics::` **91 passés** (1 ignoré) et `entity::mob::tests` **252 passés**.

### Moteur lumière : bordures par état et recalcul complet propagé aux voisins chargés
- **Bordures inter-chunks par état** (`world/chunk.rs`, `world/world.rs`,
  `world/light.rs`) : `copy_border_column`/`copy_border_row` copient aussi
  les **états** (`palette`) en plus des blocs, exposés dans
  `NeighborBorders` (`neg_x_state`, `pos_x_state`, `neg_z_state`,
  `pos_z_state`) ; `FocusGrid::border_cell`/`filter_at` lisent le filtre par
  état (`state_light_filter`) avec repli sur le bloc si l'état manque.
- **Propagation complète au recalcul** (`world/light.rs`) : après une passe,
  la seconde passe inclut désormais **tous les chunks chargés** ayant reçu
  une écriture de bordure (pas seulement ceux de la file), donc une source
  allumée en bordure d'un chunk recalculé éclaire l'intérieur du voisin déjà
  chargé. Un chunk **déjà éclairé** recalculé (écriture directe, décoration,
  aplatissement) réinclut ses 4 voisins chargés dans la même passe : les
  baisses inter-chunks (fourneau/source retiré en bordure) ne laissent plus
  de lumière résiduelle. Le chargement initial et le budget progressif ne
  s'étendent pas aux voisins non éclairés (comportement des budgets inchangé).
- **Tests** : `recalcul_bordure_eclaire_le_voisin_charge` (fourneau `lit=true`
  en bordure → blocklight 12/7/2 dans le voisin, puis extinction → 0 partout) ;
  `world::chunk::light` **17 passés** (1 ignoré, mesure manuelle).

### Moteur worldgen : boucle `fillFromNoise` accélérée (densité directe, aquifères précalculés, gradients paresseux)
- **Densité finale lue directement** (`world/gen/noise_chunk.rs`,
  `world/gen/chunk_gen.rs`) : le cache dense `cache_all_in_cell` de la
  densité finale est exposé (`density_cell_cache`/`borrow_values`) et
  `fill_from_noise` lit la valeur interpolée par index dans le tableau de la
  cellule au lieu de traverser le graphe `DensityFunction` à chaque voxel ;
  `state_from_density` applique ensuite la règle matériau (aquifère puis
  filons) sur cette densité déjà connue. Même valeur bit-à-bit
  (`cache_all_in_cell` + `fillFromNoise`).
- **Contexte `NoiseChunk` sans `RefCell`** (`noise_chunk.rs`) : `Ctx` passe
  de `Rc<RefCell<Ctx>>` à `Rc<Ctx>` avec champs `Cell` (valeurs `Copy`
  seulement) ; `update_for_y/x/z` et les caches dense/interpolateur lisent et
  écrivent les champs sans contrôle d'emprunt runtime (mêmes valeurs,
  `block_pos` inchangé).
- **Aquifères précalculés par nœud de grille** (`world/gen/aquifer.rs`) :
  les 12 centres `(x, y, z)` de chaque nœud 16×12×16 sont calculés une fois
  par chunk dans `candidate_positions` (`PositionalFactory::at` est sans état,
  aucun ordre de tirage partagé) ; `compute_substance` ne reconstruit plus
  les centres ni ne décode `BlockPos.asLong` à chaque voxel
  (`select_three_nearest_xyz`, mêmes comparaisons `>=` que Java) et
  `get_aquifer_status` prend les coordonnées décodées avec un seul emprunt
  mutable au cache.
- **Gradients verticaux paresseux** (`world/gen/chunk_gen.rs`) :
  `VerticalGradientRule::test_lazy` ne résout la fabrique positionnelle
  (`gradient_random`, emprunt `RefCell` + clonage) que dans la bande de
  transition `i < y < j` où un tirage est réellement consommé ; en dessous
  (`true`) / au-dessus (`false`) la fabrique n'est pas touchée. Tirages et
  résultats identiques.
- **Mesures reproductibles** (`structures_performance`, 16 chunks
  `generate_chunk` graine 42, même machine, test profile) :
  **18,24 ms/chunk → 15,21–15,30 ms/chunk** (≈ −17 %) ; ablation interne :
  `fill` ~13,2 → ~11,2 ms/chunk dont aquifère ~5,6 → ~3,7 ms/chunk.
- **Tests** : `world::gen::` **264 passés** (5 ignorés), dont déterminisme,
  cross-validation Java des aquifères/gradients et `aquifer_nearest_xyz_equivalent_a_packed` (32 jeux
  aléatoires × 3 points, égalités incluses) ; `world::gen::tests_structures::structures_performance` vert.

### Pêche : arrêt sans canne, accroche balayée et persistance de `fishAngle`
- **Arrêt de la ligne** (`world/fishing.rs`, `app/mobs.rs`) : portage de
  `FishingHook.shouldStopFishing` — nouvelle API
  `tick_with_owner_and_rod(world, owner, has_rod)` / `should_stop_fishing`.
  `App::tick_fishing` vérifie qu'une canne (`fishing_rod`) est tenue en main
  principale **ou** en seconde main (`Inventory.slots[OFFHAND_SLOT]`) ; sinon
  la ligne est remontée silencieusement (`discard()`, sans son ni usure),
  comme changer d'objet en main en jeu. L'ancienne
  `tick_with_owner` reste équivalente avec `has_rod = true`.
- **Accroche balayée** (`world/fishing.rs`, `app/mobs.rs`) : le bouchon
  expose `bobber_prev_pos` → `bobber_pos` (déplacement réel du tick) et
  `App::find_fishing_hook_collision` teste le segment contre chaque AABB
  d'entité gonflée de `0,3` (`clip_segment_aabb` / `swept_aabb_hit`, méthode
  des dalles, `Some(0)` si déjà dedans), en retenant l'intersection la plus
  proche du départ (`ProjectileUtil.getHitResultOnMoveVector` /
  `EntityHitResult`). Un bouchon rapide ne traverse plus une entité entre deux
  positions.
- **Persistance** (`saves.rs`) : `SavedFishing::fish_angle` (défaut `0.0`
  pour les anciennes sauvegardes) sauvegarde/restaure
  `FishingHook.fishAngle` ; la file de particules et le pitch de touche
  restent documentés comme non persistés.
- **Écarts mis à jour** : en-tête de `world/fishing.rs` (vanilla teste
  `position + deltaMovement` avant gravité/déplacement, écart < 1 tick de
  gravité ; l'état « joueur retiré/mort » reste évalué par l'appelant).
- **Tests** : `should_stop_fishing_exige_une_canne`,
  `accroche_balayee_segment_aabb`,
  `positions_balayees_du_bouchon_mises_a_jour`,
  `fishing_rod_changement_d_item_remonte_la_ligne`,
  `entities_round_trip_villager_item_boat_boss` (round-trip `fish_angle`) ;
  `world::fishing` 24 verts, pêche `app::mobs` 3 verts.

### Moteur : section vide du mesher court-circuitée (sans grille de fenêtre)
- **Mesher** (`world/mesher/mod.rs`) : `mesh_section_with_seed` renvoie
  directement un `GreedyMesh` vide à l'origine exacte de la section quand
  toute sa plage est vide (`Chunk::section_is_empty`) au lieu de construire la
  `MeshGrid` de la fenêtre `RUN_SECTIONS` (64 blocs) et de parcourir 6 faces.
  Les runs verticaux restent émis par la section de leur `y` de départ : le
  résultat est identique (aucun quad ne peut démarrer dans une section vide,
  aucun extra n'y existe), vérifié par le test d'équivalence
  `mesh_column_sections_identique_aux_sections_isolees`.
- **Mesure reproductible** (`bench_gain_32_colonnes`, 32 colonnes générées,
  `--ignored`) : maillage des 24 sections par colonne **327,0 ms → 198,1–202,2
  ms** (≈ −39 %) ; `bench_mesh_column_sections_16` inchangé à 3,74 ms/colonne
  (84 717 quads, même sortie). Les sections vidées par une édition ne coûtent
  plus qu'une allocation vide au lieu d'un scan de fenêtre.
- **Tests** : `section_vide_maillage_vide_sans_scan`,
  `mesh_column_sections_identique_aux_sections_isolees` ; `world::mesher`
  vert.


### Gameplay : clic gauche/droit sur blocs de note, minerais de redstone et œuf de dragon
- **Bloc de note** (`app/gameplay.rs`, `statistics.rs`, `saves.rs`) :
  `NoteBlock.attack` au clic gauche en survie (`MultiPlayerGameMode.startDestroyBlock`,
  hors créatif) rejoue la note sans la cycler et accorde `Stats.PLAY_NOTEBLOCK` ;
  le clic droit accorde `Stats.TUNE_NOTEBLOCK`. Nouvelles statistiques
  `tune_noteblock`/`play_noteblock` (écran General trié, `progress.json`).
- **Minerai de redstone** (`world/block/redstone_ore.rs`, `render/particles_ambient.rs`,
  `app/frame.rs`, `app/gameplay.rs`, `app/mobs.rs`) : portage de
  `RedStoneOreBlock` — `interact` pose `lit=true` et émet la poussière `DUST`
  `0xFF0000` sur les faces dont le voisin n'est pas `isSolidRender`
  (`is_solid_render_state` sur la forme d'état) ; `use` renvoie `SUCCESS` ou
  `PASS` (bloc plaçable sur la face) ; `attack` et `stepOn` (joueur et mobs
  au sol, sans accroupi) allument le minerai ; `randomTick` éteint `lit=true`
  (candidats de random tick + `RandomTickKind::World`) ; fichiers de
  particules `pending_dust_particles` drainés par la frame.
- **Œuf de dragon** (`world/block/dragon_egg.rs`, `app/gameplay.rs`) : portage
  de `DragonEggBlock.use`/`attack`/`teleport` — jusqu'à 1000 essais dans un
  cube 16×8×16 (`nextInt`), contrôle de la bordure du monde et de l'air,
  `setBlock(...,2)` sur la cible + retrait notifié à l'origine, 128 particules
  `PORTAL` par téléportation (`pending_portal_particles`) ; le minage s'arrête
  si l'œuf est déplacé.
- **Écarts documentés** : PRNG xorshift du moteur pour `nextFloat`/`nextDouble`
  (mêmes bornes, valeurs différentes) ; l'œuf ne distingue pas client/serveur
  (état + particules émis ensemble).
- **Tests** : `bloc_de_note_clic_droit_et_gauche_statistiques`,
  `minerai_de_redstone_allumage_clic_droit_gauche`,
  `oeuf_de_dragon_clic_droit_et_gauche_teleporte`,
  `world::block::redstone_ore` (4 verts), `world::block::dragon_egg` (3 verts),
  `statistics::tests` (dont persistance), `render::particles_ambient` 27 verts,
  `world::block::environment` 13 verts, `world::tick` 20 verts.

### Rendu : particules `FALLING_DUST` et `DUST_COLOR_TRANSITION` (blocs tombants, sable suspect, capteur sculk)
- **Nouveaux types** (`render/particles.rs`) :
  - `ParticleKind::FallingDust { block_id }` (`ParticleTypes.FALLING_DUST`,
    `BlockParticleOption` + `FallingDustParticle`) : sprites `generic_7→0`,
    durée `max((int)(32/(r·0.8+0.2)·0.9), 1)` (28..144), gravité `0.003`/tick
    (`0.075`), friction 0.98, `quadSize *= 0.675` (largeur 0.135..0.27),
    courbe `Grow32`. Couleur `falling_dust_color(block_id)` fidèle à
    `FallingDustParticle.Provider` : sable `14406560`, sable rouge `11098145`,
    gravier `0x807C7B`, œuf de dragon `0` (noir), ancre/béton en poudre via
    `MapColor` (`MAP_COLOR_RGB`), sable/gravier suspects blanc `0xFFFFFF`.
  - `ParticleKind::DustColorTransition { from, to }` (`DustColorTransitionParticle`) :
    `from`/`to` randomisés par particule (`f = r·0.4+0.6` partagé, puis par
    canal `(r·0.2+0.8)·canal·f`), durée `max((int)(8/(r·0.8+0.2)), 1)`,
    friction 0.96, courbe `Grow32`, couleur rendue interpolée `from → to` sur
    `age / (lifetime + 1)` (`lerpColors`).
  - `ParticleSystem::spawn_falling_dust` et `spawn_dust_color_transition`.
- **Émetteurs `animateTick`** (`render/particles_ambient.rs`) :
  - `FallingBlock.animateTick` et `BrushableBlock.animateTick` : tirage 1/16,
    si `FallingBlock.isFree(below)` (air/feu/fluide/remplaçable) →
    `FALLING_DUST` à `(x + rand, y − 0.05, z + rand)`
    (`ParticleUtils.spawnParticleBelow`) ;
  - `SculkSensorBlock.animateTick` (`sculk_sensor` et
    `calibrated_sculk_sensor`) : en phase `ACTIVE`, `Direction.getRandom`
    (`nextInt(6)`, UP/DOWN écartés), `DUST_COLOR_TRANSITION` `SCULK_TO_REDSTONE`
    (`from = 3790560`, `to = 0xFF0000`) sur la face latérale à `y + 0.25` avec
    `yd = nextFloat·0.04`.
- **Écarts mis à jour** : `BlockParticleOption` (`FALLING_DUST`) et
  `DustColorTransitionOptions` ne sont plus documentés comme absents ; restent
  documentés `BlockDust` générique (commande `/particle`), les gouttes
  suspendues sans enfant `FALLING_*` et la rotation (`roll`) de
  `FallingDustParticle`.
- **Tests** : `falling_dust_particle_vanille`,
  `dust_color_transition_interpole_from_vers_to`,
  `bloc_tombant_et_brushable_emettent_falling_dust`,
  `capteur_sculk_actif_emet_transition_de_couleur` ; `render::particles` 65
  verts (1 ignoré).

### Gameplay : attribution des dégâts d'explosion à leur auteur (`TrappedTnt`/creeper/projectile)
- **Source propagée** (`world/block_entity/explosion.rs`) : `EntityDamage` porte
  `source: Option<TntOwner>` (`Explosion.getDamageSource().getEntity()` =
  `getIndirectSourceEntity`) ; nouvelle `damage_for_target_with_source`
  (l'ancienne `damage_for_target` reste équivalente avec `None`), utilisée par
  `explode_impl` avec la source vive de l'explosion (propriétaire du TNT,
  tireur d'un projectile, mob explosif).
- **Application fidèle** (`entity/mob.rs`, `app/frame.rs`) : nouveau
  `Mob::hurt_from_explosion` : source joueur → `hurt_from_player`
  (`hurt_by_player`, `DamageKind::Player`, immunité de l'Allay aimé, ripostes),
  source mob → `hurt_from_mob` (`last_attacker_kind` pour le butin), source
  nulle → dégâts environnementaux `Generic`. Le tick monde applique désormais
  les dégâts d'explosion aux mobs par ce chemin (au lieu de `hurt` brut).
- **Documentation** (`tnt.rs`, `explosion.rs`) : l'écart « la source n'est pas
  transmise aux dégâts publiés » est fermé ; reste documenté le creeper chargé
  explosant (`TntOwner::Mob(Creeper)` sans drapeau chargé pour la tête de
  creeper) et Blast Protection non modélisée.
- **Tests** : `world::block_entity::explosion::tests::entity_damage_propagates_source`,
  `entity::mob::tests::degats_explosion_attribues_a_la_source`
  (joueur / creeper / nul / Allay aimé) ; 11 tests du module explosion verts.

### Moteur : extras du mesher sur la grille de fenêtre et tables denses de classification
- **Extras (fluides + modèles non cubiques)** (`world/mesher/mod.rs`,
  `world/mesher/fluid.rs`, `world/mesher/greedy.rs`) : `emit_section_extras` et
  `emit_fluid_blocks` relisent l'état/bloc depuis la `MeshGrid` de la fenêtre
  (`state_block`/`state`, index linéaire) au lieu de refaire un accès palette
  par cellule ; la grille est partagée avec le greedy (construite une fois par
  fenêtre, sections incluses). Même ordre d'émission, sortie identique.
- **Classification des blocs** (`world/chunk.rs`) : tables denses
  `NON_CUBE_TABLE` et `CROSS_TABLE` pour `is_non_cube`/`is_cross` (un appel par
  cellule non-air du mesher), avec repli direct tant que les données
  Prismarine ou le registre de rendu ne sont pas installés.
- **Mesure reproductible** (`bench_mesh_column_sections_16`, 16 colonnes 4×4,
  `--ignored`) : 4,89 ms/colonne avant la vague 1 → 3,93 ms après la vague 1 →
  **3,73–3,76 ms** après cette passe (59,7–60,1 ms), soit **~23 %** de gain
  total à 84 717 quads identiques.
- **Tests** : `world::mesher` 78 verts (3 ignorés) ; maillage identique
  section par section et grille égale à `MeshCtx` conservés.

### Moteur : mesher en grille dense de fenêtre et caches d'états (fluide, lumière, occlusion)
- **Mesher** (`world/mesher/greedy.rs`, `world/mesher/mod.rs`) : nouvelle
  `MeshGrid` construite une seule fois par fenêtre de maillage (18 × H+2 × 18,
  bordure de 1 bloc) qui préextrait état, bloc, lumière colorée
  (`getLightColor`, émissions comprises) et opacité AO pour chaque cellule
  (grille du chunk, snapshots `NeighborBorders`, bornes verticales et hors
  monde compris). Le greedy 2D et le calcul AO + lumière par coin lisent
  ensuite leurs voisins par simple index linéaire au lieu de ~35 accès
  palette/bornes par face visible ; AO et lumière sont calculés ensemble en
  une seule passe sur les 9 cellules. Sortie identique au maillage précédent
  (test de colonne section par section + nouveau test d'égalité exacte de la
  grille avec `MeshCtx` sur toutes les cellules/bornes).
- **Caches d'états** (`world/fluid/mod.rs`, `world/light.rs`,
  `world/chunk.rs`) : tables denses construites une fois par état
  `fluid + waterlogged` (1 octet : type de fluide, `waterlogged` vrai,
  présence de la propriété) et chemin rapide `OnceLock` des tables de lumière
  par état (plus de relecture de `REGISTRY`/`state_count` à chaque appel) ;
  table dense `bloc -> occulte ?` pour `is_occluding` (8 appels par face
  visible de l'AO + culling), avec repli sûr tant que le registre de rendu
  n'est pas installé.
- **Accès chauds** (`world/chunk.rs`, `world/mesher/greedy.rs`) : lecture
  combinée état/bloc/lumière en un seul calcul d'index
  (`state_block_light_in_bounds`/`state_block_light_at_index`,
  `state_and_light_in_bounds`), `MeshCtx::light_color` en accès direct dans le
  chunk, balayages fluides/modèles par index linéaire en sautant l'air.
- **Mesures reproductibles** (`bench_mesh_column_sections_16`, 16 colonnes
  4×4, `--ignored`) : **4,89 ms/colonne** (78,3 ms) avant → **3,91–3,97
  ms/colonne** (62,5–63,6 ms) après, soit **~19 %** de temps de maillage en
  moins, à nombre de quads identique (84 717) ; `extract` 64,1 → ~55 ms,
  `extras` 13,3 → 12,3 ms.
- **Stabilité des tests** : fixture de
  `render::particles_ambient::tests::passerelle_de_l_end_emet_ses_particules_portail`
  dégagée autour de la passerelle (le terrain du seed 44 pouvait être rocheux,
  donc occulter 2 faces dès que le registre de rendu était installé par un
  autre test du binaire).
- **Tests** : `grille_de_fenetre_egale_les_lectures_mesh_ctx` ;
  `world::mesher` 78 verts (3 ignorés), `world::chunk` 29, `world::light` 5,
  `world::fluid` 29, `physics::` 90 ; suite complète 4 888 verts (hors 33
  ignorés) après correction de la fixture ci-dessus.

### Rendu : particules paramétriques et `animateTick` manquants (feuilles, dripstone, passerelle de l'End)
- **Trajectoires fidèles** (`render/particles.rs`) : `Particle` porte sa
  position de naissance (`start`) ; `PortalParticle` (origine + vitesse ×
  `1-(-f+2f²)` + remontée `1-f`, sans gravité/friction), `ReversePortalParticle`
  (`+= velocity·f`, courbe de taille `1-t/1.5`), `EnchantmentTableParticle`
  (origine + vitesse·`1-f` − `t⁴·1.2`) ; `CritParticle` assombrit `g ×0.96`,
  `b ×0.9` par tick ; `SnowflakeParticle` applique la traînée supplémentaire
  `(0.95, 0.9, 0.95)`.
- **Nouveaux types** : `DrippingDripstoneWater` et `DrippingDripstoneLava`
  (`ParticleTypes.DRIPPING_DRIPSTONE_*`, `CoolingDripHangParticle` avec couleur
  qui refroidit à chaque tick, textures `drip_hang`).
- **`LeavesBlock.animateTick`** (`render/particles_ambient.rs`) : sous la pluie
  (`environment::is_raining_at(pos.above())`), tirage 1/15, goutte
  `DRIPPING_WATER` sous la feuille si le bloc dessous n'occulte pas / n'a pas
  une face du dessus pleine (`is_face_sturdy`).
- **`PointedDripstoneBlock.animateTick`** : stalactite `can_drip`, tirage
  `nextFloat <= 0.12`, fluide au-dessus via `dripstone::drip_fluid_source`
  (`f < 0.02 || canFillCauldron`), particule eau/lave à
  `(x+0.5, y+0.25, z+0.5)` (repli lave dans le Nether).
- **`EndGatewayBlock.animateTick`** : `end_gateway::particle_amount_at`
  (`getParticleAmount` = faces rendues) et particules `PORTAL` dans le cube de
  la passerelle avec les tirages exacts de Vanilla.
- **Tests** : `trajectoires_parametriques_portail_et_enchantement`,
  `critique_assombrit_et_flocon_traine`, `feuilles_sous_pluie_gouttent`,
  `stalactite_emet_une_goutte_dripstone`,
  `passerelle_de_l_end_emet_ses_particules_portail` ; `render::particles` 36
  verts (1 ignoré), `render::particles_ambient` 25 verts.

### Marchand errant : buts Vanilla complets (`WanderingTrader.registerGoals`) et restriction
- **Table de buts** (`entity/ai/mod.rs`, `entity/ai/tables.rs`) :
  `WANDERING_TRADER` reprend l'ordre et les priorités de
  `WanderingTrader.registerGoals()` — `FloatGoal` 0, `UseItemGoal` potion
  d'invisibilité 0 (nuit && non invisible), `UseItemGoal` seau de lait 0
  (jour && invisible), `TradeWithPlayerGoal` 1, `AvoidEntityGoal` 1,
  `PanicGoal` 1, `LookAtTradingPlayerGoal` 1, `WanderToPositionGoal` 2
  (arrêt 2.0, vitesse 0.35), `MoveTowardsRestrictionGoal` 4 (0.35),
  `WaterAvoidingRandomStrollGoal` 8 (0.35), `InteractGoal` 9 (portée 3,
  probabilité 1) et `LookAtPlayerGoal<Mob>` 10. Nouveaux buts
  `Goal::UseInvisibility`, `UseMilk`, `TradeWithPlayer`,
  `LookAtTradingPlayer`, `WanderToPosition`, `MoveTowardsRestriction`,
  `Interact` avec drapeaux Vanilla (`TradeWithPlayer` JUMP|MOVE,
  `Interact` LOOK|MOVE, `LookAtTradingPlayer` LOOK, etc.).
- **Consommation d'objet** (`entity/mob.rs`) : port `LivingEntity.
  updatingUsingItem`/`completeUsingItem` (`start_using_item`,
  `stop_using_item`, `tick_using_item`) avec durée 32 ticks, sons
  `entity.wandering_trader.drink_potion`/`drink_milk` tous les 4 ticks
  (volume 0.5, pitch `rand·0.1+0.9`), effet Invisibilité 3600 ticks pour la
  potion, `removeAllEffects` pour le lait, sons `disappeared`/`reappeared` au
  `stop` du `UseItemGoal` (volume 1.0, pitch `rand·0.2+0.9`) ; l'objet en main
  est équipé puis vidé, l'animation `using_item` (bras levé) est alimentée.
- **Commerce et regard** : `TradeWithPlayerGoal` immobilise le marchand au sol
  à ≤ 4 blocs du joueur qui commerce (vivant, hors eau, non blessé) et remet
  `trading=false` à l'arrêt ; `LookAtTradingPlayerGoal` et `InteractGoal`
  tournent la tête vers le joueur (regard actif dans `update_head`).
- **Restriction / `WanderTarget`** : `Mob::restrict_to`/`clear_restriction`/
  `is_within_restriction` (centre + rayon), `MoveTowardsRestrictionGoal` via
  `behaviors::default_random_pos_towards_restricted` (10 tentatives
  `DefaultRandomPos.getPosTowards`, rapprochement du centre, stabilité au sol,
  `GoalUtils.hasMalus`), filtre de restriction dans `pick_wander_target`
  (`GoalUtils.mobRestricted`) et vitesse d'errance 0.35 du marchand ;
  `WanderTarget` est persisté en NBT Java (`write_goal_nbt`/`apply_goal_nbt`)
  et `entities.json` (`SavedMob::wander_target`). À l'apparition,
  `App::tick_wandering_trader` applique `setWanderTarget` +
  `restrictTo(pos, 16)` comme `WanderingTraderSpawner.spawn`.
- **Brain villageois** : `villager::run_brain` est désormais réservé à
  `MobKind::Villager` ; le marchand errant (qui a `registerGoals` en Vanilla)
  passe par son `GoalSelector`.
- **Tests** : `marchand_errant_potion_invisibilite_et_lait`,
  `marchand_errant_commerce_et_regard`,
  `marchand_errant_wander_target_et_restriction`,
  `marchand_errant_wander_target_nbt`, drapeaux des nouveaux buts dans
  `flags_et_requires_every_tick_vanilla` ; `entity::ai::` 33 verts,
  `marchand_errant` 6 verts.

### Moteur : mise à jour générique des formes de blocs au voisinage (`updateShape`)
- **Moteur vivant** (`world/fluid/sim.rs`, `world/gen/shape_update.rs`) :
  `World::on_neighbor_changed` applique désormais `Block.updateFromNeighbourShapes`
  (`shape_update::update_from_neighbour_shapes` via la vue lecture seule
  `ReadOnlyShapeWorld`) à la position éditée et à ses 6 voisins, comme
  `Level.setBlock(..., 3)` → `updateNeighbourShapes`/`updateOrDestroy` :
  connexions des barrières/murets/barreaux/vignes, formes des escaliers,
  coffres doubles, portes/plantes, supports (torches, boutons, panneaux,
  neige…). Un état devenant de l'air dépose son butin
  (`World::pending_piston_drops`, équivalent `destroyBlock(pos, true)`) ; une
  forme modifiée est réécrite via `set_state_world_no_update`, marque le chunk
  sale et se propage par la file de neighbor updates (itératif, sans
  récursion). Les poses du joueur, `/setblock`/`/fill`/`/clone`, pistons et
  éditions de blocs bénéficient ainsi des formes de connexion exactes.
- **Pose joueur / commandes** : `shape_for_placement` (`BlockInput.place`
  avec repli sur l'état demandé si le résultat est de l'air) applique
  `updateFromNeighbourShapes` à la pose joueur (`app::gameplay`), `/setblock`
  et `/fill` ; `/clone` conserve la forme copiée mais les voisins sont mis à
  jour par le monde. Un bloc retiré par `updateShape` libère son block entity
  (`block_entity::take`) et dépose son butin.
- **Robustesse** : destruction groupée d'explosion drainée après le lot
  (`defer_neighbor_updates`) pour que les blocs tombés par support restent
  dans `destroyed`/`drops` ; `hear_bells` ignore les cloches du registre
  global absentes du `World` courant (cloche de test/monde précédent) ;
  `MangrovePropaguleBlock.canSurvive` suspendue vérifie bien les feuilles
  **au-dessus** (`pos.above()`).
- **Tests** : `voisinage_met_a_jour_les_formes_de_connexion` (barrière
  connectée/déconnectée, escalier `outer_right`, forme de pose),
  `casser_le_support_d_une_torche_la_retire_avec_butin` ; fixtures de tests
  recâlées sur des états Vanilla valides (porte haute/basse, lit tête/pied,
  supports des plantes, panneau suspendu, ramassage d'XP à ticks échelonnés) ;
  suite complète du binaire moteur : **4 878 tests passés, 0 échec**
  (33 ignorés).

### Redstone : `canSurvive` des composants (support, butin et retrait)
- **Formes de support** (`world/gen/shape_update.rs`) : helpers publics
  `is_face_sturdy`, `is_face_rigid` et `can_support_center_state` (exclusion
  `#fence_gates` vers le bas) ; `update_shape` porte désormais
  `DiodeBlock.canSurvive` (répéteur/comparateur sur support rigide dessous) et
  `FaceAttachedHorizontalDirectionalBlock` (boutons/leviers : face `floor`,
  `ceiling` ou `wall` selon `connected`).
- **Noyau redstone** (`redstone/mod.rs`) : nouveaux hooks `supports_face`,
  `supports_rigid`, `supports_center`, `supports_wire` (défaut `true` pour les
  grilles de test sans formes) ; `check_can_survive` casse avec son butin
  (`drop_block_resources`) et notifie le voisinage quand le support disparaît :
  poudre (`isFaceSturdy(UP)` ou `hopper` dessous, `RedStoneWireBlock.
  canSurviveOn`), torche au sol (`canSupportCenter(UP)`), torche murale (face
  `facing` du bloc d'accroche), répéteur/comparateur (support rigide dessous),
  bouton/levier (face `connected`), plaque (rigide ou centre dessous).
- **Intégration** (`redstone/integration.rs`) : `WorldRedstone` évalue les
  formes réelles du monde (`is_face_sturdy`/`is_face_rigid`/
  `can_support_center_state`, hopper pour la poudre).
- **Tests** : `poudre_tombe_sans_support_et_hopper_porte`,
  `torches_tombent_sans_support`, `diodes_boutons_leviers_plaques_tombent_sans_support`,
  `support_des_composants_sur_formes_reelles` (pierre, barrière CENTER, hopper),
  `boutons_leviers_et_diodes_exigent_un_support` ; `redstone::` 105 verts,
  `shape_update` 7 verts.

### Environnement : random ticks sur la lumière réelle du moteur
- **Lumière réelle** (`world/block/environment.rs`) : `block_light_at`,
  `sky_light_at`, `raw_brightness_at` et `max_local_raw_brightness` lisent le
  moteur `world::light` (packed `sky<<4|block`) quand le chunk est éclairé
  (`Chunk::light_init`), avec repli documenté « colonne ouverte au ciel +
  heure du jour » (15 jour / 4 nuit, 0 sous un occultant) pour les chunks non
  éclairés.
- **Glace / neige fidèles** : `IceBlock.randomTick` fond à la **lumière de
  bloc** (`blockLight > 11 - getLightBlock`, filtre d'état
  `state_light_filter`) et non plus au soleil ; `SnowLayerBlock.randomTick`
  fond si `blockLight > 11` avec dépôt du butin (`dropResources` →
  `World::pending_piston_drops`) avant retrait ; la glace ne fond plus au jour
  sans source et fond près d'une torche.
- **Végétation** : `canBeGrass` ne tue plus l'herbe sous un toit mais dégagée
  au-dessus (seule l'occultation pleine du bloc au-dessus compte,
  `state_light_filter < 15`) ; l'extension herbe/mycelium, les pousses
  (`SaplingBlock`, position au-dessus), la croissance des cultures/tiges
  (`GrowthView::brightness_at`) et `PitcherCropBlock.sufficientLight` lisent
  la lumière réelle (`getMaxLocalRawBrightness` / `getRawBrightness(pos, 0)`).
- **Tests** : `glace_fond_a_la_lumiere_de_bloc_et_pas_au_soleil`,
  `neige_fond_a_la_lumiere_de_bloc_et_pas_au_soleil` (jour sans fonte, torche
  → eau/air + butin, toit), `random_tick_monde_glace_fond` (torche + flush) ;
  `environment` 13 verts, `sapling` 16 verts, `growth` 17 verts, `tick` 20
  verts, `dispenser` 49 verts.

### Moteur : accès aux blocs/états/lumière sans divisions ni bornes redondantes
- **Décomposition rapide des coordonnées** (`world/world.rs`,
  `chunk_local_16`) : `get_state_world`, `get_block_world`, `get_light_world`,
  `shadow_cell_world` et `block_state_light_world` remplacent
  `div_euclid`/`rem_euclid(16)` par un décalage arithmétique et un masque
  (`>> 4`, `& 15`, exact pour les coordonnées négatives), retournent tôt hors
  bornes verticales sans verrouiller le chunk, et lisent la palette via les
  accesseurs **déjà validés** (`state_in_bounds`, `block_in_bounds`,
  `light_in_bounds`, `state_and_block_in_bounds`) au lieu de refaire les
  contrôles de bornes à chaque appel.
- **Balayage groupé** (`World::fill_states_box`, `Chunk::
  state_at_index_in_bounds`) : la boucle interne parcourt les lignes `z` en
  incrémentant l'index linéaire de `+16` (plus de `get_state` borné ni de
  multiplication par voxel), avec écriture contiguë dans la sortie ; équivalence
  exacte vérifiée par `fill_states_box_equivaut_get_state_world`.
- **Mesure reproductible** (`bench_acces_bloc_monde`, `--ignored`) : sur la
  même machine et 2 000 000 d'appels, `get_state_world` passe de 15,6 à
  13,4 ns/appel (−14 %) et `get_block_world` de 14,5 à 12,9 ns/appel (−11 %).
- **Tests** : `fill_states_box_equivaut_get_state_world`, `neighbor_borders_*`
  (3 verts), `world::world::tests` verts.

### Persistance native : orbes d'expérience et blocs tombants dans `entities.json`
- **Schéma** (`saves.rs`) : `SavedEntities` gagne `xp_orbs` (valeur, `count`,
  `health`, âge, position, vélocité, `on_ground`) et `falling_blocks`
  (`block_id`, `block_state`, position, vélocité, âge, `fall_distance`,
  `hurt_entities`, `fall_damage_per_distance`, `fall_damage_max`,
  `cancel_drop`) ; structs `SavedXpOrb`/`SavedFallingBlock` avec défauts
  Vanilla (`Count` 1, `Health` 5, `FallDamageMax` 40) et `extra` aplati, donc
  rétrocompatibles avec les anciens `entities.json` (champs absents → vides).
- **Câblage** (`app/mobs.rs`, `app/session.rs`) : `native_entities_snapshot`
  capture les deux registres thread-local (orbes et blocs tombants vivants) ;
  `restore_native_entities` les remplace sans doublon ; au changement de monde
  ou de dimension, `reset_native_dynamic_state` vide aussi les orbes et blocs
  tombants (aucune fuite d'état d'une dimension à l'autre). Les mondes Java
  restent en lecture seule (export Anvil inchangé).
- **Tests** : `xp_orbs_et_blocs_tombants_serialises_et_retrocompatibles`
  (aller-retour JSON, défauts, ancien fichier vide) ;
  `native_dynamic_state_snapshot_restore` étendu aux orbes (`Count` 2,
  `Health` 4, âge, vélocité) et au bloc tombant (`hurtEntities`, âge,
  distance de chute) ; `saves::tests` verts.

### Orbes d'expérience : physique, fusion, `Count`, `takeXpDelay` et Mending fidèles
- **Physique** (`entity/xp_orb.rs`) : portage complet de `ExperienceOrb.tick` :
  œil dans l'eau → poussée `(×0,99, +0,0005 borné à 0,06, ×0,99)` sans
  gravité (`isEyeInFluid(WATER)` via l'état de fluide réel, œil à
  `height × 0,85` = 0,425) ; gravité `-0,03` sinon ; bloc des pieds dans la
  lave → vitesse aléatoire `(rand−rand)×0,2, 0,2, (rand−rand)×0,2` (PRNG avancé
  de 4 tirages) ; déplacement par axes avec collision (`sweep_axis`), friction
  du bloc sous les pieds (`getOnPos(0,999999F)` : glace 0,98, blue ice 0,989,
  slime 0,8, défaut 0,6, `× 0,98` au sol), rebond vertical `× −0,9`, âge
  incrémenté après le déplacement (`>= 6000` → retrait).
- **Fusion et état** : `XpOrb` porte désormais `health` (5 par défaut),
  `count` (1 par défaut) et `on_ground` ; la fusion (`ExperienceOrb.merge`)
  n'accepte que la **même valeur** et additionne `count` en gardant l'âge
  minimum (au lieu d'additionner les valeurs) ; `experience_orb_nbt` écrit et
  relit `Health`/`Count`/`Age`/`Value` (bornes Vanilla, `Count` minimum 1).
- **Ramassage** (`app/gameplay.rs`, `physics/player.rs`) : `Player.takeXpDelay`
  porté (décrémenté au début de `update_physics`, posé à 2 par
  `ExperienceOrb.playerTouch`) : un seul ramassage par fenêtre de 2 ticks,
  `orb.count` décrémenté et orbe conservée tant que `count > 0`. L'orbe tick
  avant le test de ramassage ; `ExperienceOrb.award` reste découpé aux paliers
  Vanilla.
- **Mending** (`inventory.rs`, `app/gameplay.rs`) : `repair_mending_items`
  reproduit `ExperienceOrb.repairPlayerItems` + `EnchantmentHelper.
  getRandomItemWith(MENDING, …)`: tirage aléatoire parmi les six emplacements
  d'équipement endommagés (main principale, secondaire, pieds, jambes, torse,
  tête), réparation `min(value × 2, damage)`, coût `durabilité / 2`, récursion
  sur le reliquat avec le quirk Vanilla (bornage par la valeur de l'orbe), et
  seul le reliquat est crédité en XP. Mending ne s'applique plus au minage ni
  à la pêche (Vanilla ne le fait que sur les orbes) ; `apply_mending` et
  `mending_with_xp` (réparation sur l'XP bancaire, main + armure en ordre fixe)
  sont remplacés.
- **Tests** : `water_buoyancy_matches_experience_orb_tick`,
  `lava_gives_random_upward_pop`, `ground_friction_and_bounce_follow_block`,
  `merge_same_position_orbs` (mise à jour),
  `mending_repere_l_outil_avec_l_xp_d_une_orbe`,
  `mending_choisit_au_hasard_et_suit_le_quirk_du_java`,
  `mending_consomme_de_l_xp_et_repare_deux_points_par_xp` (mise à jour),
  `experience_orb_nbt_aller_retour` (Health/Count) ; `xp_orb` 14 verts,
  `mending` 5 verts, `experience_orb` 6 verts, `java_entity::tests` 54 verts.

### Rails : formes `RailState` fidèles (courbes, pentes, carrefours) et support
- **`RailState`/`BaseRailBlock`** (`redstone/rail.rs`) : portage de
  `RailState.updateConnections`/`removeSoftConnections`/`hasNeighborRail`/
  `countPotentialConnections`/`connectTo`/`place` et de `BaseRailBlock.onPlace`/
  `neighborChanged`/`updateDir`/`shouldBeRemoved`. Les quatre rails (`rail`,
  `powered_rail`, `detector_rail`, `activator_rail`) recalculent désormais leur
  forme à la pose et au voisinage : lignes, courbes (`south_east`,
  `south_west`, `north_west`, `north_east` pour le rail simple), pentes
  ascendantes (`ascending_*`) et propagation de la forme aux rails connectés ;
  les trois rails `isStraight` gardent leurs formes droites/ascendantes.
  `RailBlock.updateState` recalcule un carrefour à 3 connexions quand la source
  du changement est un émetteur (`registry::emits`) ; `PoweredRailBlock`/
  `ActivatorRailBlock` gardent la mise à jour de `powered` ; le rail détecteur
  re-vérifie `checkPressed` à la pose et refuse d'émettre sans support
  (`DetectorRailBlock.checkPressed`).
- **Support et butin** : `canSupportRigidBlock` réutilise la forme de collision
  réelle (`shape_update::can_support_rigid_block` : `isFaceSturdy(UP,
  SupportType.RIGID)` via les boîtes de collision, avec les exceptions
  Vanilla) ; un rail sans support dessous (ou sans support du côté de sa pente
  ascendante) est détruit avec son butin (`drop_block_resources` →
  `pending_piston_drops`, drainé par l'app).
- **Pose joueur** (`app/gameplay.rs`) : `BaseRailBlock.getStateForPlacement`
  (axe `east_west`/`north_south` selon la direction horizontale du joueur,
  `waterlogged` selon l'eau présente) et `canSurvive` (support rigide dessous
  et côté de pente) dans `resolve_placement`/`placement_can_survive`.
- **Câblage** (`redstone/integration.rs`) : `WorldRedstone::supports_rail` lit
  la forme de collision exacte ; nouveau hook `RedstoneWorld::drop_block_resources`.
- **Tests** : `rail_simple_courbe_au_carrefour_et_propage_la_forme`,
  `rail_pente_ascendante_et_destruction_sans_support`,
  `rails_propulses_se_alignent_sur_leur_axe_place`,
  `placement_graines_et_redstone_supports_vanilla` (rails) ; `redstone::` 115
  verts, intégration rails comprise.

### Rendu : ombres portées des entités fidèles (`EntityRenderDispatcher.renderShadow`)
- **Géométrie CPU** (`render/shadows.rs` `ShadowCaster`, `ShadowQuad`,
  `build_shadow_quads`, `World::shadow_cell_world`) : remplace le quad unique
  cuit sous l'entité par le portage de `renderShadow`/`renderBlockShadow` :
  atténuation par distance `f = (1 - d²/256) × shadowStrength`, rayon
  `shadowRadius` du renderer (moitié pour les bébés), boucles z → x → y sur
  les couches `floor(y - min(f/0.5, r))..=floor(y)`, filtre
  `isCollisionShapeFullBlock` (une boîte de collision pleine) et lumière
  locale brute > 3 (`max(blockLight, skyLight - skyDarken)` avec
  `skyDarken = (1 - sky_darken) × 11`), alpha `clamp(f2 × 0.5 × brightness)`
  via `LightTexture.getBrightness`, UV `-Δ/(2r) + 0.5` et quad au sommet du
  bloc du dessous. `RenderShape.INVISIBLE` (barrière, structure void, lumière)
  filtré par nom (écart documenté).
- **Rayons Vanilla** (`mob_shadow_radius`) : table complète des `shadowRadius`
  des renderers de mobs (Allay 0.4, Ravager 1.1, Ghast 1.5, Wither 1.0,
  Horse 1.1, ChestedHorse 0.87/0.92, ElderGuardian 1.2, Panda 0.9, Warden 0.9,
  Shulker/ArmorStand 0, Slime/MagmaCube `0.25 × taille`, Pufferfish
  `0.1 + 0.1 × puffState`, etc.), force 0.75 pour items/orbes, 1.0 sinon.
- **Shader et GPU** (`render/shadow.wgsl`, `render/shadows.rs`) : attribut
  d'alpha par sommet, texture noire × alpha de sommet (suppression du `0.55`
  inventé), `set_quads` avec empreinte (aucun upload si inchangé).
- **Câblage** (`app/frame.rs`, `render/draw.rs`, `render/passes.rs`,
  `app/settings.rs`) : casters collectés pour joueur 3ᵉ personne, mobs
  visibles, piles d'items, TNT, blocs tombants, orbes d'XP, bateaux et
  wagonnets ; option **`EntityShadows`** désormais appliquée
  (`Renderer::set_entity_shadows_enabled`) et documentée dans `app/settings.rs`
  (retirée des options sans effet).
- **Tests** : `ombre_projetee_sur_blocs_pleins_avec_uv_et_alpha_vanilla`,
  `ombre_atténuée_par_distance_bébé_et_lumière` ; `render::shadows` 2 verts,
  `render::entity::tests` 22 verts, `app::settings` 4 verts.

### Raids : spawn sur la surface réelle et défaite liée au village
- **Résolution du point de spawn** (`world/raid.rs` `RaidWorld`,
  `Raid::spawn_wave_in`/`tick_in`/`start_in`, `world/world.rs`
  `World::raid_spawn_y`) : `findRandomSpawnPos` tire jusqu'à 20 candidats par
  tentative (0..=3, facteur `2 - k`, jitter `nextInt(5)`), chacun résolu
  comme Vanilla : `hasChunksAt(±10)` (tous les chunks chargés),
  `WORLD_SURFACE`, `isSpawnPositionOk(ON_GROUND)` (ou neige sous air), et
  rejet des deux premières tentatives à l'intérieur d'un village
  (`!isVillage(blockpos) || attempt >= 2`). Sans colonne valide le raid
  s'arrête (`Raid.stop`). Les raiders ne sont plus enterrés au Y du centre.
- **Village et défaite** (`World::is_village_at`,
  `World::nearby_village_section_center`, `Raid::tick_in`) : approximation de
  `ServerLevel.isVillage` par les POI de village (`home`/`meeting`/`job_site`)
  de la section ou d'une section adjacente par une face ; hors village, le
  centre est déplacé vers la section de village la plus proche dans un cube
  de ±2 sections (`Raid.moveRaidCenterToNearbyVillageSection`), puis, s'il
  n'est toujours pas dans un village : `LOSS` si des groupes sont apparus,
  arrêt sinon. `RaidManager::tick_all_in` réindexe le raid si le centre change
  de chunk. Tuer un villageois ne provoque plus de défaite immédiate.
- **Câblage** (`app/mobs.rs` `AppRaidWorld`) : `tick_raids` et `start_raid_at`
  utilisent le monde réel. Écart documenté : seuls les POI chargés de
  `world.pois` comptent (pas de chargement à la demande ni de BFS > 1 section).
- **Tests** : `spawn_wave_in_utilise_la_hauteur_du_monde_et_echoue_proprement`,
  `tick_in_deplace_vers_village_et_perd_hors_village`,
  `raid_spawn_et_village_suivent_les_poi_et_les_chunks` ; `world::raid` 28
  verts, filtre `raid` 42 verts, `bad_omen` 5 verts.

### Table d'enchantement : graine joueur persistée, recomptage des bibliothèques et nouvelles offres
- **`Player.XpSeed`** (`app/containers.rs` `ensure_enchantment_seed`,
  `container/enchanting.rs` `next_enchantment_seed`) : la table lit désormais la
  graine persistée du joueur (`worlds.xp_seed`) au lieu d'une graine 0 fixe ;
  absente ou nulle (Vanilla `Player.readAdditionalSaveData` la retient comme
  non initialisée), une graine non nulle est dérivée de la graine du monde et
  de l'XP, mémorisée puis sauvegardée dans `player.json`. Au chargement,
  `XpSeed == 0` est normalisé en absence.
- **`EnchantmentMenu.slotsChanged`** (`sync_enchanting_after_action`) : tout
  changement de l'item ou du lapis dans la table ouverte recompte les
  bibliothèques autour de la table (le résultat n'est plus figé à
  l'ouverture) et régénère les offres ; après application d'une offre
  (`Player.onEnchantmentPerformed`), une nouvelle graine joueur est tirée,
  persistée et reportée sur la table (au lieu de `graine + 1`).
- **Tags** (`world/gen/tags.rs`) : `#minecraft:enchantment_power_provider`
  (bookshelf, chiseled_bookshelf) utilisé par le comptage ; le transmetteur
  reste `is_air_state` (air, cave_air, void_air).
- **Écart documenté** : le `RandomSource` du joueur Java n'étant ni persisté ni
  suivi, les nouveaux tirages sont dérivés de la graine précédente et d'un sel
  (XP, position de la table) plutôt que non déterministes.
- **Tests** : `table_enchantement_graine_joueur_recompte_et_change_apres_offre`,
  `enchantment_power_tags_resolve` ; `app::containers` 101 verts,
  `container::` 230 verts, `app::session` 39 verts (1 ignoré).

### Moteur : états de blocs lus par boîte en un verrou par chunk (collisions)
- **`World::fill_states_box`** (`world/world.rs`) : remplit une boîte inclusive
  d'états de blocs en regroupant par chunk (un seul hachage et un seul verrou
  par colonne touchée), résultat identique à `get_state_world` y compris
  chunks absents et `y` hors bornes.
- **Balayage de collision** (`physics/collision.rs` `sweep_axis_ctx`) : les
  états de la boîte balayée (marge d'un bloc Vanilla) sont lus dans un tampon
  de pile (≤ 1024 cellules, fallback voxel par voxel au-delà) ; les formes
  contextuelles poudreuse et les connexions virtuelles de clôtures/murets/
  vitres consultent la grille et retombent sur le monde hors grille. Aucun
  changement de résultat : même marge, même epsilon, même ordre.
- **Mesure reproductible** (`bench_collision_marche_et_obstacles`, ignoré,
  même poste) : 200 000 `resolve_collision` 791,83 ms → 528,76 ms
  (0,0040 → 0,0026 ms/appel, ×1,50), checksum identique `1287151.9`.
- **Tests** : `fill_states_box_equivaut_get_state_world` (bords de chunk,
  chunks absents, `y` négatif/≥384), `physics::` 90 verts (1 ignoré).

### Véhicules : wagonnet-fourneau (`MinecartFurnace`) complet
- **Interaction** (`world/vehicle.rs` `Minecart::furnace_interact`,
  `app/mobs.rs` `App::interact_nearest_furnace_minecart`, appelée par
  `app/gameplay.rs` avant la montée des véhicules) : charbon/charbon de bois
  → `+3600` ticks de carburant si `fuel + 3600 <= 32000`, consommé hors
  créatif, puis poussée `(xPush, zPush) = wagonnet − joueur` si `fuel > 0` ;
  une main vide réoriente la poussée sans consommer. Le wagonnet-fourneau ne
  se monte plus (`MinecartFurnace.interact` ne délègue pas à
  `super.interact` en 1.20.1) : `board_nearest_vehicle` l'ignore.
- **Tick et physique** : carburant décroissant de 1/tick, poussée remise à
  zéro à l'épuisement, `getMaxSpeed` fourneau `4/20` (`3/20` dans l'eau),
  `applyNaturalSlowdown` fourneau (poussée normalisée ajoutée à
  `vitesse × 0.8`, `×0.1` dans l'eau, puis friction commune `0.997/0.96` et
  `×0.95` dans l'eau, sinon `vitesse × 0.98`), réalignement de la poussée sur
  la direction du mouvement (`moveAlongTrack`), déplacement borné par la
  vitesse maximale. `VehicleEvent::Smoke` à `(x, y + 0.8, z)` tiré à 1/4
  (`nextTick(4) == 0`), consommé par `app/frame.rs` en `LARGE_SMOKE`.
- **Rendu** (`render/entity/vehicle.rs`) : `MinecartRenderData::lit` =
  `has_fuel()`, `display_state()` applique `lit=true` au fourneau de display,
  et `append_display_block_state` résout la variante de blockstate
  (`furnace_on`) au lieu du modèle par défaut.
- **Tests** : `furnace_interact_ajoute_carburant_et_orientee_poussee`,
  `furnace_carburant_decremente_poussee_et_fumee`,
  `furnace_vitesse_max_et_poussee_sur_rail`,
  `furnace_minecart_interact_et_non_montable`, état `lit` du rendu ;
  `world::vehicle` 21 verts, `render::entity::vehicle` 16 verts, filtre
  `vehicle` 42 verts.

### Moteur de rendu : lecture groupée bloc+état+lumière des block entities
- **`World::block_state_light_world`** (`world/world.rs`) : un seul hachage
  de chunk et un seul verrou donnent `(bloc, état, lumière)` ; équivalent exact
  des trois accesseurs séparés (chunk absent et `y` hors bornes → air / 0 /
  `FULL_SKY`).
- **Block entities** (`app/frame.rs`) : `build_block_entity_render_data_partial`
  ne fait plus 3 lectures monde par entrée ; le partenaire de double coffre
  compare l'id de bloc (plus de `block_name`), la lumière des deux moitiés vient
  de la lecture groupée. `build_piston_render_data` lit état + lumière du
  piston/des blocs tirés en une passe, et la boucle des coffres de l'End fait
  de même. `build_end_portal_render_data` sort immédiatement si
  `portal_chunks` est vide.
- **Mesure reproductible** (`bench_block_entity_lookup_groupe`, ignoré) :
  1024 lectures séparées 0,028 ms vs groupées 0,010 ms (×2,91, même poste).
- **Tests** : `bloc_etat_lumiere_groupe_equivaut_aux_accesseurs` (6 cas dont
  hors bornes/absent), `app::frame::tests` 14 verts.
### Moteur LOD : mémoires des colonnes compacte et éviction en masse
- **Capacités du `MeshBuilder`** (`world/lod.rs`) : l'indice de réservation
  passe de `cells × 16` sommets (`cells × 32` indices) à `cells × 4` sommets
  (`cells × 6` indices), et `finish` appelle `shrink_to_fit` sur les deux
  `Vec` avant la mise en cache : une colonne plate stride 1 ne retient plus
  ~98 Kio mais ~0,4 Kio (×~223), une colonne stride 4 ~6 Kio → ~0,4 Kio.
- **`LodMesh::byte_size`** compte désormais la **capacité** allouée des `Vec`
  (et non `len`), donc `LodStore` ne sous-estime plus le budget mémoire.
- **`LodStore::evict_until_fit`** : un seul tri des victimes par `last_used`
  puis retrait jusqu'à tenir dans le budget, au lieu d'un `min_by_key` sur
  toute la table par victime (O(n²) lors d'une baisse de budget/du
  rattrapage).
- **Tests** : capacité compacte vérifiée dans `maillage_plat_grosseur_et_bornes`,
  nouveau `eviction_en_masse_garde_les_plus_recentes` (200 colonnes, budget
  réduit à 10), `lod` 34 verts (5 ignorés) + bench `bench_lod_colonne_terrain`
  reproductible.
### Inventaire : malédiction du lien (`ArmorSlot.mayPickup`)
- **`Container::player_creative`** (`container/mod.rs`, `stations.rs`) :
  `set_station_creative` mémorise le mode créatif du joueur et
  `App::install_container` (`app/containers.rs`) le transmet désormais à
  **toutes** les fenêtres ouvertes (`Container::is_player_creative` =
  `player_creative || creative.is_some()`).
- **`cursed_armor_locked`** : une pièce dans un slot d'armure (`Player(36..40)`)
  non vide portant `binding_curse` est verrouillée en survie, fidèle à
  `InventoryMenu.ArmorSlot.mayPickup` : refusée au clic (`PICKUP`), au
  shift-clic (`QUICK_MOVE`), à l'échange hotbar/off-hand (`SWAP`), au jet
  (`THROW`) et au ramassage double-clic (`PICKUP_ALL`) ; elle reste retirable
  en créatif.
- **Tests** : `binding_curse_verrouille_armure_en_survie_seulement` (survie,
  créatif, objet maudit hors armure), `container::tests` + `ui::container`
  97 verts, `app::containers` 100 verts.
### Gameplay : toile d'araignée et Jump Boost sur les dégâts de chute
- **Toile d'araignée** (`world/block/environment.rs`) : `stuck_multiplier_for_block`
  renvoie le facteur `WebBlock.entityInside` `(0.25, 0.05, 0.25)` pour toute
  entité (joueur et mobs via `stuck_multiplier_in_aabb`/`consume_stuck_speed`),
  au lieu de ne rien faire.
- **Jump Boost** (`entity/effect.rs`, `entity/health.rs`, `app/gameplay.rs`) :
  `jump_boost_fall_bonus` (`amplifier + 1`, 0 si absent) est soustrait par
  `fall_damage_with_jump_boost` = `LivingEntity.calculateFallDamage`
  `ceil((distance − 3 − boost) × mult)`, y compris sur stalagmite
  (`stalagmite_fall_damage_with_jump_boost` = `causeFallDamage(distance + 2, 2)`).
- **Tests** : facteur `cobweb` (entité vivante ou non) dans
  `facteurs_make_stuck_in_block_vanilla`, barème `fall_damage_with_jump_boost`,
  et `jump_boost_reduit_les_degats_de_chute` (bloc normal, Jump Boost I/II,
  stalagmite) ; 18 tests « chute » verts.
### Entités : persistance native des TNT amorcés
- **`SavedPrimedTnt`** (`saves.rs`, `entities.json` `primed_tnt`) : position,
  vélocité, `fuse` et `on_ground` sont sérialisés (`serde(default)`,
  rétrocompatible avec les anciens `entities.json`), comme
  `PrimedTnt.addAdditionalSaveData` (`Fuse`) + la base `Entity`
  (`Pos`/`Motion`/`OnGround`). Le propriétaire n'est pas persisté (`None` au
  rechargement), fidèle au NBT Vanilla qui n'écrit que `Fuse`.
- **Registre TNT** (`world/block_entity/tnt.rs`) : `snapshot_primed` /
  `restore_primed` à côté de `clear_primed` ; `native_entities_snapshot`
  (`app/mobs.rs`) et `restore_native_entities` les utilisent ;
  `reset_native_dynamic_state` vide en plus les TNT amorcés et leurs effets
  en attente pour qu'un changement de monde n'hérite de rien.
- **Tests** : aller-retour JSON et disque de `primed_tnt` (`saves::tests`,
  59 verts), snapshot/restauration App avec TNT et propriétaire effacé
  (`native_dynamic_state_snapshot_restore`), `block_entity::tnt` 15 verts.

### Moteur et pêche : balayage de collision complet et bouchon sur formes réelles
- **Balayage directionnel + marge Vanilla** (`physics/collision.rs`,
  `sweep_axis_ctx`) : la requête de boîtes est étendue selon le signe du
  déplacement puis d'un bloc de chaque côté, comme `BlockCollisions`
  (`floor(min)-1 .. floor(max)+1`, `BlockCollisions.java:47-51`). Les formes
  de collision qui dépassent leur cellule (clôture/muret hauts de 1,5 bloc,
  pointe de stalagmite…) ne sont plus manquées par le balayage.
- **Bouchon de pêche** (`world/fishing.rs`) : `move_bobber` utilise
  `sweep_movement` sur l'AABB Vanilla `0,25 × 0,25` (`EntityType.FISHING_BOBBER`)
  au lieu de l'ancienne boîte pleine approchée par pas de 0,2 ; dalles,
  escaliers et clôtures sont respectés et les drapeaux `on_ground` /
  `horizontal_collision` suivent `Entity.move`. `open_water_type_for_block`
  vérifie désormais la forme de collision vide et l'eau source **ou**
  waterloggée (`FishingHook.getOpenWaterTypeForBlock`).
- **Tests** : `collision_formes_fines_cloture_et_dalle` (sommet de clôture à
  1,5 et dalle à 0,5), `world::fishing` 20 verts, `physics::` 90 verts
  (1 ignoré), `world::mesher` 77 verts.

### Moteur : teintes de biome en un passage et configuration worldgen sans verrou
- **`ChunkBiomeTints::resolve`** (`world/mesher/biome_color.rs`) calcule les
  teintes herbe/feuillage/eau dans un **seul** parcours de la grille
  `(2r+1)²` (au lieu de trois appels indépendants à `calculate_block_tint`) :
  chaque biome est lu une fois et les trois canaux RVB sont cumulés, résultat
  identique bit à bit (division entière Vanilla par `(2r+1)²`). Le mémo de
  biomes utilise `ChunkHasher` et le générateur `Rc<OverworldGenerator>` est
  résolu une seule fois par chunk au lieu d'un `world_gen_rc` par échantillon.
- **Configuration worldgen sans verrou** (`gen/chunk_gen.rs`) :
  `world_gen_config_for` met en cache par thread le couple
  `(preset, biome fixe)` et l'invalide par révision atomique à chaque
  `set_world_preset`/`set_fixed_biome` ; `biome_at_quart_cached` utilise un
  hachage rapide et un seul emprunt ; `world_gen_rc_dim_with_preset`
  (`gen/mod.rs`) garde un cache à une entrée du dernier générateur.
- **Mesure reproductible** (`bench_teintes_froides_16_chunks`, ignorée, même
  poste) : 16 chunks / 4 096 colonnes, teintes à froid 2,89 → 2,43 ms/chunk
  (46,22 → 38,94 ms au total, ×1,19).
- **Tests** : `world::mesher` 77 verts (3 ignorés), presets 4, biome unique 1,
  goldens 4 (dont isolation des caches par preset/graine).

### Correctifs : test de persistance du creeper allumé
- `saved_mob_persistance_etendue` (`saves.rs`) marque désormais le creeper
  `ignited` avant l'aller-retour : `Creeper.readAdditionalSaveData` rétablit
  `swell_dir = 1` depuis `Fuse` uniquement si `ignited` est vrai (sinon `-1`),
  ce qui alignait le test sur un état incohérent depuis le portage de
  l'allumage du creeper.

### Événements de jeu : explosions, consommation, utilisation d'item et équipement (capteurs sculk)
- **`Explosion.explode`** (`world/block_entity/explosion.rs`) : tout
  `explode_impl` (TNT, creepers, lits, crânes du Wither, fusées…) émet
  d'abord `GameEvent::Explode` (fréquence 15) au centre via
  `game_event::emit`, au lieu de ne jamais alimenter les capteurs sculk / le
  Warden.
- **Cycle d'utilisation d'item** (`app/gameplay.rs`) : `try_use_item` et
  `tick_item_use` deviennent des enveloppes autour de leur logique existante
  et émettent `ItemInteractStart` quand `use_item` démarre réellement
  (arc, bouclier, nourriture, arbalète, trident, pinceau…) et
  `ItemInteractFinish` (fréquence 3) quand une utilisation active s'arrête
  (fin naturelle, relâchement, changement d'item, pinceau terminé).
- **Consommation** : `finish_eating` émet `GameEvent::Drink` (fréquence 8)
  pour les potions bues (`PotionItem.finishUsingItem`) et `GameEvent::Eat`
  pour les aliments et le miel (`LivingEntity.eat`), avant la fin
  d'utilisation.
- **Équipement** : `equip_held_armor` réussi émet `GameEvent::Equip`
  (fréquence 5) comme `LivingEntity.onEquipItem`.
- **Contexte** : émission à la position du joueur avec le drapeau accroupi
  via un verrou non bloquant (`try_lock`) pour ne jamais risquer d'inter-blocage
  si le monde est déjà verrouillé par l'appelant.
- **Tests** : `evenements_de_jeu_consommation_et_equipement` (EAT puis
  ITEM_INTERACT_FINISH dans l'ordre, DRINK sur potion, EQUIP sur casque) et
  `explosion_emet_game_event_explode` (EXPLODE journalisé au centre, fréquence
  15) ; 10 tests explosion et tests de consommation verts.

### Moteur : arène GPU unique et multi-draw indirect pour la couche LOD lointaine
- **Arène LOD partagée** (`render/lod_render.rs`) : `LodArena` (vertex + index
  uniques, `ArenaAllocator` avec free-list, croissance par doublement avec
  copie GPU) remplace les deux buffers créés par colonne ; chaque colonne ne
  conserve que son `LodRange` (`first_index`, `base_vertex`, allocations
  libérées au déchargement/remplacement) et les téléversements écrivent
  directement dans l'arène (`queue.write_buffer` à l'offset alloué).
- **Dessin groupé** (`render/passes.rs`, `render/mod.rs`) : les colonnes
  visibles sont dessinées sur l'arène unique avec `multi_draw_indexed_indirect`
  (arguments `index_count, 1, first_index, base_vertex, instance = index
  d'ordre`) quand `MULTI_DRAW_INDIRECT` + `INDIRECT_FIRST_INSTANCE` sont
  disponibles, sinon repli `draw_indexed` par colonne sans changement de
  buffers ; le nombre de draws LOD est exposé (`lod_draw_calls_last_frame`)
  avec les statistiques d'arène (`lod_arena_stats`). Le nombre de draw calls
  passe de jusqu'à 8192 à 1 sur GPU compatible, sans changer le rendu.
- **Tests** : `arguments_indirects_et_ranges_d_arene` (offset → `first_index`/
  `base_vertex`, colonne vide ignorée, args indirects exacts), 8 tests
  `render::lod_render` verts.

### Ocelot : particules de confiance (événements 40/41)
- **`Ocelot.mobInteract`** (`entity/breeding.rs`) : après un poisson cru/cuit
  consommé, tirage 1/3 → `Trusting=true` + `spawnTrustingParticles(true)`
  (7 `HEART`, événement 41), sinon `spawnTrustingParticles(false)` (7 `SMOKE`,
  événement 40) via `Mob::spawn_particle_event` (positions `getRandomX(1)`/
  `getRandomY()+0,5`/`getRandomZ(1)` et vitesses gaussiennes ×0,02, comme
  Vanilla) ; l'écart documenté des événements 40/41 est levé.
- **Tests** : `ocelot_confiance_et_perroquet` (7 cœurs au succès, 7 fumées à
  l'échec, ocelot toujours sauvage).

### Moteur : palette de chunk à hachage rapide et `from_states` en une passe
- **Hasher de palette** (`world/chunk.rs`) : `StateHasher` (style FxHash) pour
  les tables `palette_index` / `palette_index16` (`u16 → u8/u16`), qui
  utilisaient SipHash à chaque `set_state` ; les 256 entrées de palette sont
  indexées sans hachage cryptographique.
- **`set_state` sans `block_of_state` redondant** : `set_at` /
  `index16_or_insert` renvoient l'ID de bloc depuis `palette_blocks`
  (calculé une seule fois à l'insertion dans la palette) ; l'ancien état lit
  `get_block_at` au lieu de `block_of_state(old)`.
- **`from_states` en une passe** : la palette, `palette_blocks`, les indices
  et les compteurs `section_non_air` sont construits dans un seul parcours
  des 98 304 états (au lieu de deux + conversion `HashMap`), avec la table
  rapide ; comportement identique (palette 8/16 bits, invariant air=0).
- **Mesure reproductible** (`bench_palette_chunk`, ignorée, même poste) :
  `from_states` 2,32 → 0,90 ms/chunk (×2,58) ; `set_state` (204 800 éditions)
  18,6 → 11,8 ns/édition (×1,58), compteur de contrôle identique (4 874 200).
- **Tests** : `from_states_builds_palette_and_16bit`,
  `section_videe_retrouve_section_is_empty`, round-trip palette, etc. verts.

### Dragon de l'End : effets client (particules, ailes, rugissements) et sons de boss fidèles
- **`doClientTick` émulé** (`entity/boss.rs`) : `EnderDragon` suit désormais
  `flapTime`/`oFlapTime` (`f9 = 0,2 / (vitesse horizontale × 10 + 1) × 2^vy`,
  +0,1 en phase assise, ×0,5 dans un mur) et émet `isFlapping()` → son
  d'ailes. `EnderDragon.growlTime` (100, puis `200 + rand(200)`) déclenche le
  rugissement d'ambiance hors phases assises.
- **Particules** : `BossEvent::Particle` (`BossParticleKind::DragonBreath` /
  `Explosion` / `ExplosionEmitter`) ; `DragonLandingPhase.doClientTick` émet
  8 particules `DRAGON_BREATH` par tick (anneau de 8 directions, gaussiennes
  `±0,5`, vitesse `-dir×0,08`/`-dir.y×0,3` + vitesse du dragon),
  `DragonSittingFlamingPhase` 8×6 particules aux ticks pairs `< 10`
  (vitesses `-dir.xz×0,08×j`, `-dir.y×0,6`).
- **Mort du dragon** (`tickDeath`) : `EXPLOSION_EMITTER` aux ticks 180..=200
  avec décalages `(rand−0,5)×8`, `(rand−0,5)×4`, `(rand−0,5)×8` à `y+2`
  (remplace l'ancien événement d'explosion factice), et montée de 0,1
  bloc/tick (`move(SELF, (0, 0,1, 0))`). Les tirages visuels utilisent un
  flux `fx_rng` distinct pour ne pas décaler les décisions de phase.
- **Sons de boss** (`app/mobs.rs`) : `boss_sound_event` résout les fichiers
  Vanilla via `audio::mob_event` (`enderdragon` : growl/wings/end ; `wither` :
  idle/shoot/death) au lieu des replis génériques `MobAmbient`/`MobDeath` ;
  les particules de boss sont injectées dans le `ParticleSystem`.
- **Tests** : `dragon_client_effects_particules_et_sons`,
  `dragon_death_animation_emits_xp_12000` (21 émetteurs, montée de 20 blocs) ;
  53 tests `entity::boss` verts, 107 tests `app::mobs` verts (1 test
  villageois connu instable en parallèle, vert seul).

### Moteur : révisions LOD agrégées O(1), cache de balayage et tampons de particules réutilisés
- **Révision LOD par colonne** (`world/world.rs`) : `World::lod_revisions`
  maintient la révision agrégée en O(1) à chaque `store_section_mesh`
  (ajout, remplacement, passage à un mesh vide) et `store_mesh`, et la retire
  au déchargement. `lod_column_revision` ne relit plus les 24 entrées de
  `section_mesh_revisions` par colonne à chaque frame.
- **Mesure reproductible** (`bench_lod_revision_agregee`, ignoré, même poste) :
  6 500 chunks × 200 passages — ancien parcours 734,76 ms → agrégé 16,79 ms
  (×43,8), sommes identiques.
- **Cache de balayage LOD** (`render/lod_render.rs`) : le balayage des chunks
  chargés (élagage + collecte/tri des candidats) n'est relancé que si le
  centre, les réglages, le nombre de chunks ou `section_mesh_generation`
  changent, si des candidats restent en attente (budget) ou tous les 60 frames
  (rescan de sécurité) ; tampons `doomed_scratch`/`candidates_scratch`
  réutilisés entre frames. Test `needs_loaded_scan_evite_le_balayage_au_repos`.
- **Particules** (`render/particles.rs`) : `ParticleRenderer::prepare` réutilise
  deux tampons d'instances persistants (`normal_scratch`/`item_scratch`) et
  écrit directement les tranches normales puis éclats d'item dans le buffer
  GPU (plus de `Vec` temporaires ni de recopie dans un troisième vecteur par
  frame). Extraction pure `fill_particle_instances` testée sans GPU
  (`fill_particle_instances_reutilise_les_tampons` : contenus, ordre, alpha,
  lumière et capacités inchangées après deux passes).
- **Tests** : `lod_column_revision_agregee_suit_les_meshs_et_le_dechargement`,
  `needs_loaded_scan_evite_le_balayage_au_repos`,
  `fill_particle_instances_reutilise_les_tampons` ; 32 tests `lod` ciblés verts.


### Entités : explosion complète du creeper et allumage au briquet/charge de feu
- **Explosion Vanilla** (`entity/mob.rs`, `app/mobs.rs`) : `Creeper.explodeCreeper`
  publie une `CreeperExplosionRequest` (position + rayon `explosionRadius ×
  (isPowered ? 2 : 1)`) au lieu de ne blesser que le joueur. `update_mobs`
  déclenche le moteur `explosion` commun (TNT/boules de feu) : destruction des
  blocs et butin sous `mobGriefing` (sinon `KEEP`), règle
  `mobExplosionDropDecay`, dégâts et recul des entités publiées (joueur et
  autres mobs, avec occlusion `getSeenPercent`), particules et
  `getIndirectSourceEntity` = creeper pour les TNT en chaîne.
- **Nuage persistant** : `Creeper.spawnLingeringCloud` — si le creeper porte
  des effets actifs à l'explosion, un `AreaEffectCloud` (rayon 2,5, rayon par
  utilisation −0,5, attente 10 ticks, durée `/ 2`, rayon par tick
  `−rayon / durée`, effets copiés avec leur couleur/visibilité/instantanéité)
  est poussé dans le registre `entity::boss` et tické par la boucle de jeu.
- **Allumage** (`Creeper.mobInteract`, `#minecraft:creeper_igniters`) : clic
  droit au briquet ou à la charge de feu sur un creeper → son d'utilisation,
  pitch aléatoire Vanilla, `DATA_IS_IGNITED` (`ignited` NBT persisté) ;
  briquet usé d'un point (pas en créatif), charge de feu consommée. Un creeper
  allumé force `swellDir = 1` et explose même sans cible à portée.
- **Tests** : `creeper_meche_1_5s_et_explosion` (requête, rayon, formule,
  allumage), `creeper_explosion_blocs_degats_butin_et_nuage` (blocs détruits,
  dégâts joueur, butin, nuage), `creeper_allumage_briquet_et_charge_de_feu` ;
  13 tests `creeper` ciblés verts.


### Moteur : tampons réutilisables du pathfinding A* et requêtes ponctuelles sans allocation
- **Tampons par thread** (`entity/pathfinding.rs`) : `SearchScratch` conserve
  entre deux recherches les tables `NodeMap` (`states`, `floors`, `infos`), le
  tas ouvert (`BinaryHeap`) et le tampon de lissage. Les deux essais partagent
  toujours les caches de lecture du monde ; le tas est vidé avant chaque
  tentative (aucune entrée résiduelle d'un appel à l'autre).
- **Requêtes ponctuelles sans allocation** : `aabb_collides`,
  `standable_mode`, `floor_node_mode`, `has_support`, `hazard_at`, `water_at`
  passent par `PathAccess::uncached` (tables vides, aucun `Vec` de 128 entrées
  par appel), au lieu d'un `PathAccess` complet.
- **Mesure reproductible** (`pathfinding_bench`, même poste, profil test) :
  200 recherches sur le banc 0,117 → 0,111 ms/recherche (×1,05) ; les appels
  ponctuels n'allouent plus. Résultats A* inchangés (nœuds identiques).
- **Tests** : `recherches_successives_sans_etat_residuel` (mêmes chemins après
  des recherches successives) ; 18 tests `entity::pathfinding::tests` verts.

### Entités et rendu : particules de repas et d'éternuement du panda (`ITEM`/`SNEEZE`)
- **`ParticleKind::Sneeze`** (`render/particles.rs`) : `PlayerCloudParticle` /
  `SneezeProvider` fidèle — frames `sneeze.json` `generic_7 → generic_0`,
  teinte `(200, 50, 120)`, alpha 0.4, friction 0.96, gravité nulle,
  durée `max((int)(8/(r·0.8+0.3)) × 2.5, 1)` = 17..65, largeur
  0.375..0.75 et courbe `clamp(t·32)`.
- **Panda** (`entity/mob.rs`) : `addEatingParticles` émet 6 éclats `ITEM` de
  la pile en main à `eatCounter % 5 == 0` (mêmes tirages/rotations
  `xRot`/`yRot`/`yBodyRot` et vitesse qu'en Java ; `Math.random()` de la
  composante Y est remplacé par un flux local déterministe, écart documenté) ;
  `afterSneeze` émet `SNEEZE` devant le panda à `getEyeY − 0.1` avec la
  vitesse horizontale courante.
- **Câblage** (`MobParticleKind::Sneeze`/`Item` → `app::mobs`) vers
  `ParticleSystem::spawn_with_velocity`/`spawn_item_particle`.
- **Tests** : `particule_eternuement_sneeze_fidele`,
  `panda_particules_repas_et_eternuement` ; 65 tests particules/pathfinding/panda
  ciblés verts.

### Correctifs : brûlure `ON_FIRE` hors armure et attentes d'armure des mobs
- **`DamageKind::OnFire`** (`entity/mob.rs`) : la brûlure continue
  (`LivingEntity.tick` → `hurt(1.0F, on_fire)`) suit le tag Vanilla
  `BYPASSES_ARMOR` (`DamageTypes.ON_FIRE`) et ignore désormais l'armure (les
  dégâts `in_fire`/`lava` restent réduits par l'armure, comme Vanilla).
- **Tests ajustés** pour l'armure de base Vanilla du Zombie (2 points) :
  projectiles (flèches, percement, flèche spectrale, flèche trempée, potion
  instantanée, flèche Flamme), mêlée (attribut `ATTACK_DAMAGE`, balayage,
  critique et Climbable/passager) et `/damage` — valeurs nettes via
  `damage_after_armor` ou chiffres documentés.

### Moteur : `EntityView` sans allocation par requête et hachage rapide
- **Tampon de candidats réutilisé** (`entity/ai/entity_view.rs`) :
  `for_each_in_aabb` ne crée plus de `Vec` à chaque requête ; un tampon
  `RefCell<Vec<usize>>` propre à la vue est sorti avant l'itération (appels
  réentrants sûrs) puis remis en place, sans allocation après la première
  requête du tick.
- **Hasher interne** : `ViewHasher` (style FxHash) pour la table
  `EntityId → indice` (`find`) et la grille spatiale `EntityGrid::cells`,
  qui utilisaient SipHash. Aucun changement d'ordre (indices triés) ni de
  sémantique.
- **Mesure reproductible** (`index_spatial_bench`, ignoré, même poste) :
  500 requêtes × 50 tours sur 500 mobs — grille 0,229 → 0,117 ms/tour
  (×1,96), `find` 0,007 → 0,002 ms/tour (×3,5) ; balayage linéaire de
  référence ~0,7 ms/tour (grille ×5,8).
- **Tests** : `requetes_spatiales_reentrantes_et_tampon_reutilise` (ordre,
  réutilisation du tampon, requête imbriquée, plage non finie) ;
  `index_spatial_equivalent_au_balayage_complet` reste vert.

### Entités et moteur : Shulker complet (état, armure, persistance, variante)
- **État** (`entity/mob.rs`) : `ShulkerState.color` (`Option<SheepColor>`
  pour `DATA_COLOR_ID`), AABB dynamique `makeBoundingBox` étirée le long de
  `opposite(attachFace)` par `getPhysicalPeek(currentPeekAmount)` (1×1 fermé,
  jusqu'à 2 blocs ouvert), œil à 0,5 (`getStandingEyeHeight`), poussée
  `onPeekAmountChange` exposée par `ShulkerPushEvent`/`take_shulker_push`
  (tranche balayée `getProgressDeltaAabb`, delta `step × f2`, appliquée aux
  mobs et au joueur par `app::mobs` — écart : déplacement direct sans
  balayage de collision), et `GameEvent::CONTAINER_OPEN`/`CONTAINER_CLOSE`
  (changement de pic) / `TELEPORT` (téléportation) émis effectivement.
- **Armure couverte** : modificateur permanent `Covered armor bonus` (+20
  `ARMOR`, UUID Vanilla `7E0292F2-9434-48D5-A29F-9583AF7DF27F`) présent
  fermé et retiré ouvert (`sync_shulker_covered_armor`) ; `Mob::armor_defense`
  additionne désormais l'attribut `ARMOR` (base d'espèce, modificateurs dont
  `/attribute`) aux pièces portées, et `effective_attribute` les reflète.
  Corollaire fidèle : le Zombie de base a 2 points d'armure Vanilla
  (`Zombie.createAttributes`), ce qui ajuste ses dégâts nets (feu, lave,
  projectiles) dans les tests concernés.
- **Variante et rendu** (`render/entity/variants.rs`) : `EntityVariant::Shulker
  { color }` résout `textures/entity/shulker/shulker[_<couleur>].png` (17
  textures) ; `Mob::render_visuals` expose la couleur ; le clone de
  `hitByShulkerBullet` recopie la variante (`setVariant(getVariant())`).
- **Persistance** (`saves.rs`) : `SavedShulker { attach_face, raw_peek, color }`
  dans `SavedMob` (JSON natif) ; resynchronisation de l'armure couverte au
  chargement.
- **Import/export Java** (`world/java_entity.rs`) : `AttachFace`, `Peek` et
  `Color` (byte 16 = incolore) relus et réécrits, avec armure couverte
  resynchronisée.
- **Tests** : `shulker_aabb_peek_armure_et_poussee`,
  `shulker_persiste_face_peek_couleur_et_armure`,
  `shulker_java_import_export_champs`, `variantes_shulker_textures` ;
  mises à jour des attentes d'armure des mobs et de la poussée de clone.

### IA : `LookAtPlayerGoal<Mob>` (`Goal::LookAtMob`)
- **But** (`entity/ai/mod.rs`, `entity/ai/tables.rs`, `entity/mob.rs`) :
  `Goal::LookAtMob` ajouté à la priorité 10 des tables `Ravager`,
  `Vindicator`, `Pillager`, `Evoker`, `Illusioner`, `Vex` et
  `WanderingTrader` (drapeau LOOK, cadence réduite). `canUse` tire
  `nextFloat() < 0.02` puis choisit le mob vivant le plus proche (hors soi,
  `Mob.class`) dans la boîte gonflée `(portée, 3, portée)` via
  `TargetingConditions::forNonCombat().range(portée)` (ligne de vue et
  visibilité comprises), mesuré depuis les yeux ; `canContinueToUse` exige
  cible vivante, `d² ≤ portée²`, `lookTime > 0` ; `start` arme
  `reducedTickDelay(40 + rand(40))` = 20..39 ; `tick` mémorise la position
  des yeux `getEyeY()` et décrémente `lookTime` ; `stop` efface cible et
  compteur ; `update_head` vise cette position des yeux (prise en compte
  dans l'ordre de priorité du regard).
- **Portées** (`entity/ai/behaviors.rs`) : `look_at_mob_range` = 15 pour le
  Pillager (`Pillager.java:72`), 8 pour les six autres (`Vex.java:95`,
  `Vindicator.java:75`, `Evoker.java:60`, `Ravager.java:71`,
  `Illusioner.java:70`, `WanderingTrader.java:79`).
- **Tests** : `regard_vers_le_mob_le_plus_proche_et_probabilite_0_02`
  (probabilité, choix du plus proche, `start`/`tick`/`stop`, portée,
  position des yeux), `regard_vers_mob_actif_apres_tick_du_selecteur`
  (démarrage réel via `tick_ctx_with_view`) ; `flags_et_requires_every_tick_vanilla`
  et priorités Vex mis à jour.

### Moteur : index `by_kind` du registre des block entities
- **Registre** (`world/block_entity/mod.rs`) : `Registry::by_kind`
  (`BlockEntityKind → HashSet<Pos>`, type rendu `Hash`) maintenu par
  `insert`/`remove`/`clear` (y compris remplacement d'une position par un
  autre type). `positions_of` (appelé plusieurs fois par tick par les
  conteneurs, particules, villageois, sculk…) et `forget_kind` ne parcourent
  plus tout le registre (des milliers de panneaux sans tick).
- **Tick** (`tick_filtered`) : ne sélectionne plus les block entities d'un
  type donné et les conteneurs voisins d'un hopper qu'à travers l'index
  (`block_entity_needs_tick` / `is_hopper_container_kind`), sans balayage
  complet des panneaux/bannières/crânes.
- **Mesure reproductible** (`bench_positions_of_registre`, ignoré) : 2 000
  panneaux + 40 coffres, 2 000 appels `positions_of(Chest)`/`Sign)` —
  0,006 ms/appel avant, 0,001 ms/appel après (×6) sur ce poste ;
  `bench_tick_registre_signes` reste à ~0,02 ms/tick.
- **Tests** : `index_par_type_coherent_apres_mutations` (remplacement de
  type, `forget`, `forget_kind`, `clear_registry`) ; les 40 tests
  `world::block_entity::tests` restent verts.

### IA : caravane de lamas (`LlamaFollowCaravanGoal`)
- **But** (`entity/ai/mod.rs`, `entity/ai/tables.rs`, `entity/mob.rs`) :
  `Goal::LlamaFollowCaravan` ajouté à la priorité 2 des tables `Llama` et
  `TraderLlama` (drapeau MOVE, cadence réduite comme Java). Un lama non
  attaché et hors caravane cherche dans la boîte gonflée `(9, 4, 9)` la tête
  de caravane la plus proche sans queue (`inCaravan && !hasCaravanTail`),
  sinon un lama attaché sans queue (`isLeashed && !hasCaravanTail`), avec la
  règle de distance `d² < 4` et `firstIsLeashed` (profondeur 8) ; il rejoint
  la tête (`joinCaravan`) puis la suit à `max(distance − 2, 0)` blocs, accélère
  de ×1,2 au-delà de 26 blocs (jusqu'à 3,0, compteur
  `reducedTickDelay(40)` = 20) et abandonne quand la tête meurt, perd la
  laisse ou reste trop loin (`stop` remet la vitesse à 2,1 et quitte la
  caravane).
- **Vue d'entités** (`entity/ai/entity_view.rs`) : `EntitySnapshot` porte
  `leashed`, `caravan_head` et `has_caravan_tail` (ce dernier dérivé à la
  capture `EntityView::capture` des relations montantes) ; snapshots de test
  mis à jour. Écart documenté : la queue est dérivée des têtes à la capture
  suivante (deux lamas qui rejoignent la même tête dans le même tick voient
  le snapshot de début de tick).
- **Tests** : `caravane_de_lamas_rejoint_la_tete_attachee_et_forme_une_chaine`,
  `caravane_de_lamas_continuation_acceleration_et_arret`,
  `caravane_de_lamas_suit_la_tete_en_marchant` ;
  `flags_et_requires_every_tick_vanilla` et `priorites_vanilla_par_mob` mis à
  jour pour la priorité 2.

### IA : `VexCopyOwnerTargetGoal` et propriétaire des Vex invoqués
- **Propriétaire** (`entity/mob.rs` `VexState::owner`, `app/mobs.rs`) :
  l'Évocateur transmet son uid stable (`Mob::uid`) aux Vex qu'il invoque
  (`EvokerSummonSpellGoal.performSpellCasting` → `Vex.setOwner`).
- **But de ciblage** (`entity/ai/targeting.rs`, `entity/mob.rs`,
  `entity/ai/tables.rs`) : `TargetGoalKind::VexCopyOwnerTarget` à la priorité
  2 de `T_VEX`, entre `HurtByTargetGoal` et `Nearest<Player>(true)`. Le Vex
  copie la cible de son propriétaire lorsque
  `TargetingConditions.forNonCombat().ignoreLineOfSight().ignoreInvisibilityTesting()`
  et `canAttack` la valident ; il la poursuit dans `FOLLOW_RANGE` et la
  perd avec la cible de l'Évocateur.
- **Tests** : `vex_recopie_la_cible_de_son_evocateur` (copie puis absence de
  cible propriétaire).

### Moteur et IA : poudreuse contextuelle et `ClimbOnTopOfPowderSnowGoal`
- **Collision contextuelle de la poudreuse** (`physics/collision.rs`) :
  `EntityCollisionContext` (`fall_distance`, `walk_on_powder_snow`,
  `descending`, `entity_bottom`) et `block_collision_boxes_for_state_at_ctx` /
  `sweep_axis_ctx` / `sweep_movement_ctx` / `resolve_collision_ctx`
  reproduisent `PowderSnowBlock.getCollisionShape` 1.20.1 : forme vide par
  défaut, boîte `0..0,9` si `fallDistance > 2,5`, forme pleine si l'entité
  peut marcher sur la poudreuse (`#powder_snow_walkable_mobs` ou bottes en
  cuir), est au-dessus du bloc (`entityBottom > y + 1 − 1e-5`, comparaison
  f64 comme Vanilla) et ne descend pas (accroupie). Les balayages sans
  contexte conservent la forme stockée.
- **Joueur** (`physics/player.rs`, `app/gameplay.rs`) : champ
  `wear_leather_boots` (bottes en cuir aux pieds, renseigné depuis
  l'inventaire) ; avec bottes le joueur marche sur la poudreuse, sans bottes
  ou accroupi il s'y enfonce. Escalade `handleRelativeFrictionAndCalculateMovement`
  (vitesse verticale 0,2 en collision horizontale ou saut avec les pieds dans
  la poudreuse).
- **Mobs** (`entity/mob.rs`) : `can_walk_on_powder_snow` (lapin, endermite,
  silverfish, renard ou bottes en cuir), `was_in_powder_snow` (mise à jour
  `Entity.baseTick`), drapeau `jumping` du tick et escalade à 0,2 avec
  collision contextuelle dans `move_and_collide` / `try_step_up`.
- **But** (`entity/ai/mod.rs`, `entity/ai/tables.rs`, `entity/mob.rs`) :
  `Goal::ClimbOnTopOfPowderSnow` (drapeau JUMP, tick chaque tick) ajouté aux
  tables du renard (0), du lapin (1), de l'endermite (1) et du silverfish (1) :
  si le mob était/est dans la poudreuse et que le bloc au-dessus est de la
  poudreuse ou a une collision vide, il saute chaque tick.
- **Tests** : `poudreuse_collision_contextuelle`,
  `bottes_en_cuir_marchent_sur_la_poudreuse`,
  `escalade_poudreuse_des_mobs_marcheurs`.

### Moteur : random ticks bornés au carré de simulation et streaming sans balayage global
- **Random ticks** (`world/tick.rs::random_tick_pass`) : avec un centre de
  simulation connu (jeu normal), la liste des clés est générée directement en
  parcourant le carré `(2·simulation_distance+1)²` dans l'ordre `(cx, cz)` —
  identique au tri de `ChunkKey` — au lieu de collecter, trier puis parcourir
  **tous** les chunks chargés (distance de rendu) à chaque tick. Les clés
  absentes restent ignorées par `chunks.get` ; les tirages RNG et les compteurs
  `random_tick_samples` sont inchangés (hors simulation : même chemin trié
  qu'avant, `crop_only` également).
- **Streaming** (`world/world.rs::has_pending_streaming`) : un seul parcours
  du carré de streaming (`render_distance + marge`) vérifie à la fois les
  chunks manquants et les chunks chargés sans mesh dans la distance de rendu ;
  le second balayage `chunks.keys()` O(N) à chaque frame du fast path
  disparaît.
- **Mesure reproductible** (`bench_collecte_cles_random_ticks`, ignoré) :
  4 225 chunks chargés, distance de simulation 8, 200 itérations —
  ancienne collecte+tri 0,0621 ms/tick (4 225 clés) contre 0,0003 ms/tick
  (289 clés) sur ce poste.
- **Tests** : `random_ticks_bornees_par_le_rayon_de_simulation`,
  `pre_filtre_palette_random_ticks_equivalents_et_plus_rapide`,
  `retain_pass_equivalence` (inchangés, verts).

### Sculk : garde `hasNearbyWarden` et advancement « It Spreads »
- **Hurleur sculk** (`world/block_entity/sculk_shrieker.rs`) :
  `has_nearby_warden` (`WardenSpawnTracker.hasNearbyWarden`) teste les boîtes
  des Wardens vivants (`World::warden_boxes`, cube de 48 blocs centré sur le
  bloc, soit ±24) ; `try_to_warn` renvoie faux quand un Warden est à portée,
  donc ni incrément de `warning_level` ni hurlement (`tryShriek`), comme
  Vanilla. L'app publie `world.warden_boxes` depuis `App::mobs` (Wardens
  vivants, AABB réelle) juste avant `world.tick()` (`app/frame.rs`).
- **Advancement « It Spreads »** (`world/game_event.rs`,
  `world/block_entity/sculk_catalyst.rs`, `app/mobs.rs`) :
  `EmitOutcome::catalyst_bloom` porte la position du catalyseur qui a reçu
  `ENTITY_DIE` et fleuri ; à la mort d'un mob tué par le joueur
  (`Mob::hurt_by_player`, approximation de `getLastHurtByMob() instanceof
  ServerPlayer`), l'app construit l'instantané complet de la victime et une
  source `minecraft:player_attack` puis déclenche
  `advancement_kill_mob_near_sculk_catalyst` — l'advancement
  `adventure/kill_mob_near_sculk_catalyst` est désormais atteignable.
- **Tests** : `nearby_warden_blocks_warning_increase` (AABB à 24 blocs
  bloque, 25 blocs laisse passer), `mort_pres_d_un_catalyseur_declenche_it_spreads`
  (avec et sans crédit joueur).
- **Écarts restants** : `World` ne porte toujours pas les entités ; la
  publication de `warden_boxes` se fait dans la boucle de frame, pas dans un
  `ServerLevel` unifié ; la source de dégâts exacte (`lastDamageSource`,
  flèche, etc.) reste approximée en `player_attack`.

### Blocs : `BlockEntityTag.Lock` des conteneurs appliqué à la pose
- **`place_block`** (`app/gameplay.rs`) : après `register_placed_block_entity`,
  si le bloc posé est un conteneur à `LockCode` (`BaseContainerBlockEntity`
  — coffre, coffre piégé, tonneau, hopper, fourneau/fumoir/haut fourneau,
  distributeur/goutteur -, alambic et balise `BeaconBlockEntity`), la clé
  `ItemMeta::lock` (`BlockEntityTag.Lock` de la pile tenue) est enregistrée
  dans la table latérale (`store_lock_key`) ; une pile sans verrou efface un
  éventuel verrou résiduel. La boîte de shulker reste gérée par son propre
  état (`ShulkerBoxState.lock`).
- **`world::block_entity::is_lockable_container_block`** : liste exacte des
  blocs concernés (le bibliothèque sculptée n'a pas de `LockCode` en 1.20.1).
- **Comportement** : `/give chest{BlockEntityTag:{Lock:"clef"}}` posé produit
  un coffre verrouillé : sans clé ou avec un autre nom d'item, l'ouverture est
  refusée ; avec un item nommé « clef » en main, elle passe
  (`can_unlock_at`) ; spectateur toujours autorisé.
- **Tests** : `pose_conteneur_applique_le_verrou_de_l_item` (les 11 blocs
  concernés : pose, verrou présent, refus sans clé/autre clé, ouverture avec
  la clé, spectateur).
- **Écarts restants** : à la casse, les conteneurs autres que la boîte de
  shulker ne transportent toujours pas `BlockEntityTag` dans l'item
  (Vanilla `BlockEntity.saveToItem` ne le fait pas pour eux ; seuls les
  champs que le jeu écrit explicitement sont concernés). `CustomName` de
  `BlockEntityTag` n'est toujours pas distingué de `display.Name` dans
  `ItemMeta`.

### Moteur : sections vidées retirées de `section_non_air` (compteur exact par section)
- **`Chunk`** (`world/chunk.rs`) : nouveau compteur `section_non_air_counts`
  (`[u16; 32]`) maintenu en O(1) par `set_state` (initialisé dans
  `from_states`) ; quand le dernier bloc non-air d'une section 16³ est
  remplacé par de l'air, le bit correspondant de `section_non_air` est effacé.
  Avant, le bit restait à 1 à vie : la section était re-maillée par
  `World::mark_chunk_sections_dirty`, scannée par la LOD
  (`sample_cell`) et `highest_non_air_y` parcourait 16 blocs d'air
  supplémentaires par colonne.
- **Tests** : `section_videe_retrouve_section_is_empty` (section 5 vidée après
  pose/retrait, section 4 à deux blocs, `from_states` puis retrait).

### Boîtes de shulker : `BlockEntityTag.Lock` transporté par l'item (`ItemMeta::lock`)
- **`ItemMeta`** (`minecraft_data/item_meta.rs`) : nouveau champ `lock`
  (`Option<String>`) lu depuis `BlockEntityTag.Lock` (`LockCode.fromTag`, clé
  vide ignorée = `NO_LOCK`), réécrit par `to_nbt`/`write_to_nbt` (avec `id`
  `minecraft:shulker_box` s'il ne reste que le verrou) et comparé par
  `is_empty`.
- **Boîte de shulker** (`world/block_entity/shulker_box.rs`) :
  `item_meta_from_state` (casse) recopie `state.lock` dans l'item ;
  `apply_item_meta_to_state` (pose, distributeur) restaure le verrou depuis
  l'item — un item `/give` avec `BlockEntityTag:{Lock:"…"}` verrouille donc la
  boîte posée, et une boîte verrouillée cassée puis reposée garde son cadenas.
- **Meule** (`container/grindstone.rs`) : `lock` conservé comme les autres
  champs non-enchantement.
- **Persistance** : `item_meta` voyage dans le NBT complet de `SavedItemMeta`
  et dans l'export Java `BlockEntityTag.Lock` (aller-retour).
- **Tests** : `lock_transporte_par_l_item_shulker` (casse → item → pose, NBT
  aller-retour, effacement de la clé, clé vide = `NO_LOCK`).
- **Écarts restants** : `BlockEntityTag.Lock` des autres conteneurs (coffre,
  tonneau, entonnoir, fourneau, distributeur) n'est toujours pas appliqué à la
  pose : seul le bloc `shulker_box` consomme les champs `BlockEntityTag` de
  l'item.

### Advancements : récompenses `AdvancementRewards.grant` (XP, butin, recettes, fonction)
- **XP** (`app/gameplay.rs`) : un advancement nouvellement obtenu (déclencheur,
  scan d'inventaire, `/advancement grant`) verse `rewards.experience` via
  `Experience::add_points` (`Player.giveExperiencePoints`) et joue
  `entity.player.levelup` quand un palier de 5 niveaux est franchi — une seule
  fois (rejouer le déclencheur ou re-granter ne redonne rien).
- **Butin** : tables `rewards.loot` tirées avec `LootContext::bare()` et
  `with_meta_functions()`, ajoutées à l'inventaire avec leur `ItemMeta`
  (surplus jeté via `drop_stack_with_meta`) et son `entity.item.pickup`
  (volume 0,2, pitch Vanilla) si au moins une pile est rangée.
- **Recettes** : `awardRecipesByKey` → `recipe_book::learn` puis
  `recipe_unlocked` pour chaque recette nouvellement débloquée.
- **Fonction** : `rewards.function` planifiée dans `World::data_packs`
  (`schedule_function`) ; si le mutex du monde était déjà tenu par l'appelant,
  la fonction est conservée dans `App::pending_advancement_functions` et
  planifiée par `flush_pending_advancement_functions` (appelé en tête de
  `run_pending_world_commands`).
- **Tests** : `advancement_recompense_xp_du_declencheur`,
  `advancement_recompense_recette_debloquee`,
  `advancement_recompense_fonction_differee`.
- **Écarts documentés** : `giveExperiencePoints` n'appelle pas Mending (comme
  Vanilla, qui ne le fait qu'au ramassage d'une orbe) ; le surplus de butin
  garde le délai de ramassage moteur au lieu d'être marqué sans délai et ciblé
  sur le joueur ; une fonction récompense s'exécute au tick suivant (file des
  data packs) au lieu d'immédiatement.

### Moteur : index des chunks à portail/passerelle de l'End (rendu sans scan verrouillé)
- **Index maintenu** (`world/world.rs`) : `World::portal_chunks` recense les
  chunks dont la palette contient un `end_portal` ou `end_gateway`, mis à jour
  à l'insertion des chunks (génération, chargement Java, asynchrone,
  dimensions custom), au déchargement, et sur les éditions de ces blocs dans
  `set_state_world_no_update` (vérification exacte des voxels pour retirer la
  clé quand le dernier portail/passerelle disparaît, la palette pouvant
  retenir un état inutilisé).
- **Rendu** (`app/frame.rs`) : `build_end_portal_render_data` ne verrouille
  plus tous les chunks chargés à chaque frame (2 extractions de palette par
  chunk) mais seule la liste triée de `portal_chunks`.
- **Mesure reproductible** (`bench_end_portal_render_data`, ignoré) : sur
  3 025 chunks sans portail, ancien balayage ≈ 0,042 ms/frame (verrous de
  tous les chunks) contre ≈ 0,000 ms avec l'index.
- **Tests** : `rendu_des_portails_end_utilise_l_index_des_chunks` (pose/retrait
  de portail et de passerelle, portails multiples dans un même chunk, données
  de rendu émises pour les seuls chunks concernés).

### Gameplay : œufs de tortue écrasés par les mobs et frai détruit par les blocs tombants
- **Œufs de tortue (`TurtleEggBlock.stepOn`/`fallOn`)** (`entity/mob.rs`,
  `entity/registry.rs`, `app/mobs.rs`) : `Mob::move_and_collide` émet vers
  `pending_turtle_egg_breaks` les demandes d'écrasement comme `Entity.move`
  (`getOnPosLegacy` = `y − 0,2` : `fallOn` d'abord si `fallDistance > 0` hors
  `Zombie` et sous-classes — `Zombie`, `Drowned`, `Husk`, `ZombieVillager`,
  `ZombifiedPiglin` via `MobKind::is_zombie` — puis `stepOn` au sol). L'app
  les consomme avec le PRNG du monde (`World::random_tick_rng`) et les
  règles Vanilla : 1/3 en chute, 1/100 en marche, `mobGriefing` requis pour
  les mobs, tortue et chauve-souris exemptées (`canDestroyEgg`), chunk
  re-maillé et son `entity.turtle.egg_break` émis par `decrease_eggs`.
- **Frai de grenouille (`FrogspawnBlock.entityInside`)** (`world/block/frogspawn.rs`,
  `app/gameplay.rs`) : nouveau `entity_inside_falling_block` appelé par
  `update_falling_blocks` pour chaque bloc tombant non retiré ; toute cellule
  de frai croisée par son AABB est détruite (`destroyBlock(pos, false)` : air
  sans têtards, son `block.frogspawn.break`, pitch `0,8 + rand × 0,4`), avec
  re-maillage du chunk.
- **Tests** : `mobs_demandent_ecrasement_des_oeufs_de_tortue` (demandes
  chute+marche, exemption zombie, marche seule sans chute),
  `un_mob_ecrase_un_oeuf_de_tortue_selon_mob_griefing` (intégration app avec
  et sans `mobGriefing`), `bloc_tombant_detruit_le_frai_dans_son_aabb` et
  `bloc_tombant_detruit_le_frai_de_grenouille` (chute réelle du sable).

### Entités : dégâts des mobs fidèles à `LivingEntity` — invulnérabilité, blocs traversés et gel
- **Fenêtre d'invulnérabilité** (`entity/mob.rs`) : `Mob` porte `invulnerable_time`
  et `last_hurt` (constante `INVULNERABLE_TIME = 20`). `hurt_kind_sourced`
  reproduit `LivingEntity.hurt` (1.20.1, l. 1077-1091) : tant que
  `invulnerable_time > 10`, un coup brut `<= last_hurt` est ignoré ; un coup
  plus fort n'inflige que la différence, sans relancer `hurt_time`/le flash ;
  sinon le coup est complet (`last_hurt` posé, `invulnerable_time = 20`,
  `hurt_time = HURT_DURATION`). Décrément de 1/tick dans `baseTick` (tick
  normal et `tick_rider`). Les dégâts continus (feu, lave, eau, cactus, magma,
  poison…) sont désormais bornés à un coup toutes les 10 ticks comme Vanilla
  au lieu de s'empiler chaque tick ; les dégâts instantanés dans la même
  fenêtre (flèche + Harming) ne dépassent plus le brut le plus fort.
- **Blocs traversés côté mobs** (`entity/mob.rs`) : `refresh_inside_blocks`
  applique `CactusBlock.entityInside` (1,0 dégât `cactus` au contact de la
  cellule), `SweetBerryBushBlock.entityInside` (`AGE > 0`, déplacement
  horizontal ≥ 0,003 depuis `prev_position`, renard/abeille exemptés) et
  `MagmaBlock.stepOn` (1,0 `hot_floor` au sol via `getOnPosLegacy` `y − 0,2`,
  sauté par l'immunité au feu, la Résistance au feu et Frost Walker).
- **Gel** (`entity/mob.rs`, constante `entity::breath`) : `ticks_frozen`
  (0..=140), `can_freeze` (`#freeze_immune_entity_types` : Stray, Polar Bear,
  Snow Golem, Wither ; armure `#freeze_immune_wearables` en cuir, y compris
  l'armure de cheval), +1/tick dans la poudreuse, −2/tick dehors, dégât
  `freeze` 1,0 tous les 40 ticks une fois entièrement gelé (source `Water`,
  sans armure, EPF conservés) et ralentissement `−0,05 × percentFrozen` sur
  `MOVEMENT_SPEED` (`tryAddFrost`, lu par `Mob::movement_speed`).
- **Tests** (`entity/mob.rs`, `entity/projectile.rs`, `app/gameplay.rs`,
  `command/commands.rs`) : nouveau `fenetre_invulnerabilite_et_coup_plus_fort`,
  `degats_environnementaux_des_mobs_cactus_baies_magma`,
  `gel_des_mobs_poudreuse_ralentissement_et_immunites` ; tests existants
  ajustés pour tenir compte de la fenêtre (flèche enflammée : 4 brûlures
  restantes, Harming en fenêtre = différence, coups successifs hors fenêtre).
- **Écarts documentés** : `TicksFrozen` n'est pas encore persisté/importé ;
  la latence d'un tick du gel en poudreuse (`isInPowderSnow` du `move`
  précédent) et le modificateur de gel appliqué dès `ticks_frozen > 0` sans
  vérifier le bloc sous les pieds (Vanilla l'omet si le bloc est de l'air) ;
  `DamageKind` ne distingue toujours pas les tags `IS_FIRE`/`IS_FREEZING`/
  `hot_floor` (garde-feu explicites sur le feu, magma et le gel) ; les
  `BYPASSES_COOLDOWN` (`out_of_world`/`generic_kill`) ne sont pas modélisés.

### Entités : renard complet — buts (`Fox.java`), confiance, variante biome et ramassage
- **Buts** (`entity/ai/mod.rs`, `entity/ai/tables.rs`, `entity/mob.rs`) : port des
  classes internes de `Fox.java` (1.20.1) dans le sélecteur moteur —
  `FoxFaceplant` 1 (20 ticks, LOOK|JUMP|MOVE), `FoxStalkPrey` 5 (approche
  discrète > 6 blocs puis accroupi/intéressé, MOVE|LOOK), `FoxPounce` 6
  (`JumpGoal` MOVE|JUMP, non interruptible : impulsion `(dir × 0,8, 0,9)`,
  morsure à 2 blocs, faceplant dans la neige, `Fox.isPathClear` 6×3 blocs),
  `FoxSleep` 7 (de jour, abri `hasShelter`, aucun menaçant, compte à rebours
  `reducedTickDelay(140)`), `FoxSeekShelter` 6 (orage ou soleil hors village,
  intervalle `reducedTickDelay(100)`, `getHidePos`), `FoxEatBerries` 10
  (`MoveToBlockGoal` 1,2 / portée 12 / verticale 1 / distance acceptée 2 /
  `tryTicks % 100`, attente 40 ticks : `sweet_berry_bush` âge ≥ 2 → âge 1 avec
  butin `1 + rand(2) + (âge == 3)`, `CaveVines` baies lumineuses) et
  `FoxPerchAndSearch` 13 (assis, 2..=4 regards `80 + rand(20)`).
- **Comportements existants ajustés** : `FoxFloatGoal.start`/`FoxBreedGoal`
  remettent les états à faux, `FoxPanicGoal`/`FoxMeleeAttackGoal`/
  `FoxLookAtPlayerGoal`/`FoxFollowParentGoal`/`FoxAvoidEntityGoal` respectent
  défense, confiance, sommeil/accroupissement/faceplant ; `Fox.aiStep` corrige
  la remise à zéro (sans cible, pas quand une cible existe), le réveil
  (eau/cible/orage), les particules `levelEvent(2001)` de faceplant et le son
  `entity.fox.aggro` 5 % en défense ; `ticksSinceEaten` et `finishUsingItem`
  (aliments 600 ticks, reste `bowl`/`glass_bottle`).
- **Confiance et variantes** : `Fox.Trusted` (deux UUID, NBT Java `Trusted`
  IntArray lu/écrit, `fox_trusted` local persisté), ajout des UUID des parents
  reproducteurs au renardeau (`FoxBreedGoal.breed`), tirage `Fox.Type.byBiome`
  au spawn naturel (`spawns_snow_foxes` : 10 biomes neige → `snow`), table de
  ciblage par variante (`DefendTrustedTargetGoal` 3 via `owner_last_hurt_by`
  miroité par l'app, poules/lapins 4 ou 6, tortueau `BABY_ON_LAND`, poissons
  d'école 6 ou 4 selon rouge/neige) et reconstruction du `targetSelector`
  après import/naissance.
- **App** (`app/mobs.rs`) : `fox_pickup_items` (`Fox.pickUpItem`/`canHoldItem`/
  `spitOutItem` : main vide ou aliment après `ticksSinceEaten > 0`, surplus
  relâché, ancien objet recraché `entity.fox.spit` avec délai 40, main
  garantie au drop) ; sons d'ambiance `entity.fox.sleep`/`fox.screech`
  (volume 2,0, 1/10 la nuit sans joueur à ≤ 16 blocs)/`fox.ambient`.
- **Écarts documentés** : `ClimbOnTopOfPowderSnowGoal`,
  `FoxStrollThroughVillageGoal` et `FoxSearchForItemsGoal` (recherche d'items
  au sol gérée côté app sans but dédié) non portés ; `FoxPounceGoal.tick` ne
  maintient pas `xRot` séparé du lacet ; `FoxBehaviorGoal.alertable` approxime
  les entités via `EntityView` et la confiance ne modélise que le joueur local
  (UUID distants conservés en NBT) ; `isVillage` de `SeekShelterGoal` approxime
  par les POI de village à ±31 blocs ; `Fox.Breed` ne remet les états du
  partenaire à faux que via `assign_mates` ; particules d'item `handleEntityEvent(45)`
  non émises.
- **Tests** : 6 tests `entity::mob` (`renard_table_de_buts_metadonnees_et_cibles_par_variante`,
  `renard_confiance_nbt_et_reproduction`,
  `renard_dort_de_jour_sous_abri_et_se_reveille`,
  `renard_croule_et_plonge_sur_la_proie`,
  `renard_cueille_les_baies_sucrees`,
  `renard_evite_le_joueur_seulement_sans_confiance_et_mange_en_main`),
  `entity::spawn::tests::variante_renard_par_biome` et
  `app::mobs::tests::renard_ramasse_item_surplus_et_recrache_l_ancien` ;
  suites `entity::mob::tests` (234), `entity::spawn`, `entity::ai`,
  `entity::breeding`, `world::java_entity`, `app::mobs` vertes (1 échec
  transitoire connu `villageois_ramassage_et_trade_with_villager_dans_update_mobs`,
  vert en repasse isolée).

### Gameplay et moteur : apparition naturelle éclairée par la lumière réelle du monde
- **Lumière de spawn réelle** (`entity/spawn.rs`, `app/mobs.rs`) : port de
  `Monster.isDarkEnoughToSpawn` (`sky > nextInt(32)`, limite de blocklight par
  dimension, `getMaxLocalRawBrightness(pos, skyDarken)` ou `(pos, 10)` en
  orage, seuil `UniformInt 0..=7` Overworld/End, constante 7 et limite 15 au
  Nether), `Animal.isBrightEnoughToSpawn` (`getRawBrightness(pos, 0) > 8`),
  `Bat.checkBatSpawnRules` (sous la mer, `nextBoolean` + `nextInt(4)`),
  `GlowSquid` (mer − 33, raw 0, eau), `Husk`/`Stray` (sombre + `canSeeSky`,
  skylight 15). Le `World` fournit la lumière packée du chunk
  (`get_light_world`) : les torches, plafonds et grottes suppriment ou
  autorisent réellement les apparitions.
- **Contexte serveur** (`entity/spawn.rs`, `app/mobs.rs`) : `SpawnEnv`
  (`difficulty`, `sky_darken`, `thunder_level`) remplace le booléen `daytime` ;
  `sky_darken_for_time` reproduit `Level.updateSkyBrightness` (heure, pluie,
  orage) et `dimension_time_of_day` `DimensionType.timeOfDay`. Difficulté
  Paix (`difficulty == 0`) bloque désormais tous les monstres
  (`Dark`/`DarkSky`/`Any`), conformément à `Monster.checkMonsterSpawnRules`.
- **Tests** (`entity/spawn.rs`) : lumière réelle (raw brightness, skyDarken,
  règles Overworld/Nether, orage, créatures), intégration `can_spawn_at`
  (jour/nuit, Paix, calmar lumineux en eau profonde), `spawn_tick` avec
  `SpawnEnv`, harnais `flat_app` éclairé (herbe + difficulté Normal dans les
  tests de spawn) ; 28 tests `entity::spawn` et les tests d'apparition
  `app::mobs` verts. Initialisation de données ajoutée au test de vague de
  spawner (`app/containers`).
- **Écarts documentés** : bonus Halloween des chauves-souris non porté ;
  `Stray` vérifie le ciel au sommet de la poudreuse ; pas de `mobSpawnCost`
  ni de structures ; chunk non chargé = `FULL_SKY`.

### Rendu : pluie/neige éclairées par la `LightTexture` (météo fidèle jour/nuit/gamma)
- **Vertices météo** (`render/weather.rs`) : `WeatherVertex` porte désormais
  `color = (1, 1, 1, alpha)` et un attribut `light = [block, sky]` (niveaux
  0..15 bruts en pluie, `0.75·niveau + 3.75` en neige selon
  `(niveau·3 + 240)/4` de `LevelRenderer.renderSnowAndRain`), au lieu de cuire
  la luminance dans la couleur RGB. La lumière reste échantillonnée à
  `l2 = max(sol, camY)` dans le `World`.
- **Pipeline GPU** (`render/weather.rs`, `render/weather.wgsl`, `render/mod.rs`,
  `render/passes.rs`) : le layout météo reçoit la lightmap en `@group(1)` et le
  pass lie `lightmap.bind_group` ; le fragment échantillonne la `LightTexture`
  16×16 au centre des texels, ce qui applique heure, météo, gamma, vision
  nocturne et `darkenWorldAmount` à la pluie et à la neige.
- **Écarts documentés** : `weather_light` reste le modèle monochrome CPU
  équivalent (tests/docs) ; l'échantillonnage se fait au centre de texel sans
  interpolation matérielle du nibble (comme les particules).
- **Tests** : `lumiere_appliquee_aux_colonnes` vérifie `light`/`color` (pluie
  sombre/clair, formule neige) ; 18 tests `render::weather` et validation WGSL
  verts.

### Rendu : éclairage des particules par la `LightTexture` (getLightColor Vanilla)
- **Lumière par particule** (`render/particles.rs`) : port de `Particle.getLightColor`
  et de ses surcharges 1.20.1 — lumière du bloc échantillonnée via
  `World::get_light_world` (`get_light_world` verrouillé une fois par frame,
  handle publié par `app/frame.rs` comme pour la météo) puis surcharges :
  plein bright `15728880` (`SimpleAnimatedParticle` : `EndRod`, `Firework`,
  `Totem`, `HugeExplosion`, `SweepAttack`), `240` bloc 15 seul (`Shriek`,
  `Vibration`, `SculkSoul` émissif, `DrippingObsidianTear`), `Lava` (bloc 15,
  ciel conservé), montée du blocklight avec l'âge pour `Flame`/`SmallFlame`/
  `SoulFlame`/`Glow`/`WaxOn`/`WaxOff`/`ElectricSpark`, montée du skylight en
  `f⁴` pour `Portal`/`ReversePortal`/`Enchantment`.
- **Pipeline GPU** (`render/particles.rs`, `render/particles.wgsl`,
  `render/mod.rs`, `render/passes.rs`) : le layout de pipeline particules
  reçoit la lightmap en `@group(1)`, l'instance porte `[block, sky]` (attribut
  `location 6`, stride 56 o) et le fragment multiplie la couleur par
  `textureSample(lightmap_tex, ...)` au centre des texels ; le pass particules
  lie `self.lightmap.bind_group` en groupe 1.
- **Écarts documentés** : sans monde lié (tests/rendu hors session) repli
  `FULL_SKY` ; âge sans `partialTick` ; `TerrainParticle` échantillonne la
  lumière au centre de la particule (comme `Particle.getLightColor`).
- **Tests** : 4 tests `render::particles` (`eclairage_par_defaut_conserve_la_lumiere_du_monde`,
  `eclairage_plein_bright_et_240_vanilla`,
  `eclairage_flamme_et_lueur_monte_avec_l_age`,
  `eclairage_portail_et_table_enchantement_monte_le_ciel`) + validation WGSL
  (`shader_validation`) ; 54 tests `render::particles`/`particles_ambient`
  verts.

### Gameplay, rendu et import/export Java : boussoles (magnétite, récupération, dernière mort) et icônes dynamiques
- **Boussole de magnétite** (`minecraft_data/item_meta.rs`, `app/gameplay.rs`,
  `world/world.rs`) : tags `LodestonePos` (coordonnées Java en NBT, conversion
  `y ± 64` au passage du moteur), `LodestoneDimension` et `LodestoneTracked`
  portés par `ItemMeta` (`is_lodestone_compass`, `set_lodestone`) et préservés
  par la meule ; `CompassItem.useOn` sur un bloc `lodestone` (clic droit,
  son `item.lodestone_compass.lock`, cas pile unique hors créatif vs nouvelle
  boussole avec copie du tag + consommation/lâcher si inventaire plein) ;
  `CompassItem.inventoryTick` vérifie chaque tick que la magnétite existe
  encore dans sa dimension (sauf `LodestoneTracked=false`) et retire
  `LodestonePos` sinon. `LodestoneBlock` crée/retire le POI `LODESTONE`
  (`PoiTypes`) dans `World::set_state_world`. Nom d'infobulle
  `item.minecraft.lodestone_compass` et reflet `CompassItem.isFoil` déduits du
  `ItemMeta` (`render/entity/glint.rs`, `ui/container.rs`, `ui/tooltip.rs`,
  surbrillance du nom tenu).
- **Boussole de récupération / `LastDeathLocation`** (`app/mod.rs`,
  `saves.rs`, `app/session.rs`, `app/java_import.rs`, `world/java_player.rs`,
  `tools/mc-anvil/src/world.rs`) : la mort enregistre la dimension et
  `blockPosition()` (coordonnées moteur) dans `WorldsUi::last_death_location`,
  persisté dans `player.json` (`SavedGlobalPos`) et le NBT Java
  (`LastDeathLocation` `{dimension, pos}` importé/exporté via `PlayerEdit`).
- **Propriétés d'items client** (`render/item_properties.rs`,
  `render/item_atlas.rs`, `app/frame.rs`, `ui/container.rs`, `ui/hud.rs`) :
  portage de `ItemProperties` / `CompassItemPropertyFunction` —
  `DimensionType.timeOfDay` et `Wobble` pour l'horloge (`clock_00..63` selon
  les seuils de `models/item/clock.json`), direction vers le spawn partagé ou
  la magnétite / la dernière mort pour les boussoles (`compass_00..31`,
  `recovery_compass_00..31`), wobble local 0,8, rotation aléatoire sans cible
  valide. Contexte monde/joueur publié une fois par frame (sans allocation par
  icône), routé pour les icônes GUI, hotbar, main 1ʳᵉ personne, items au sol et
  block entities ; variantes `*_meta` qui transmettent aussi le NBT des piles
  (boussole magnétisée, arbalète chargée).
- **Écarts documentés** : tirages `Math.random()` client remplacés par un
  hachage déterministe de `gameTime` ; un chunk porteur non chargé conserve le
  verrou de magnétite (pas d'effacement d'une boussole lointaine) ; un item au
  sol / dans un cadre utilise le contexte joueur publié (direction de boussole
  relative au joueur) ; `LodestonePos` validé par le bloc réel quand le chunk
  est chargé.
- **Tests** : `boussole_magnetisee_lodestone_nbt_aller_retour`,
  `boussole_magnetisee_nom_et_reflet`,
  `boussole_magnetisee_verrouillage_et_validation`,
  `mort_enregistre_la_derniere_position_de_mort`,
  `derniere_mort_java_convertie_en_coordonnees_moteur`,
  `player_save_derniere_mort_aller_retour`, 6 tests
  `render::item_properties`, `icones_horloge_et_boussole_dynamiques` ;
  suites ciblées `item_atlas`, `ui::tooltip`, `container::grindstone`,
  `mc-anvil` vertes ; suite moteur complète 4791/4792 (seul échec transitoire
  `villageois_ramassage_et_trade_with_villager_dans_update_mobs`, vert en
  repasse isolée).

### Moteur : lumière incrémentale — filtre par état dense et files BFS pré-dimensionnées (×1,07)
- **Filtre par état** (`world/light.rs`) : `LightGrid::spread_cell` et
  `LightGrid::filter_at` passent de `block_light_filter(chunk.get_block(..))`
  (recherche `block_by_id` par cellule) à
  `state_light_filter(chunk.get_state(..))` sur la table dense par état déjà
  utilisée par le mesher et `state_light_emission` ; même valeur en 1.20.1
  (le filtre est porté par le bloc), chemin d'accès unique et sans `Option`.
- **Files BFS** (`LightGrid::increase`/`decrease`) : `VecDeque` initialisé avec
  une capacité de `max(seeds, 64)` et `increases` de capacité 16 pour éviter
  les réallocations pendant la diffusion d'une torche.
- **Mesure reproductible** (`bench_incremental_torch_toggle`, 500 allers-retours
  torche) : **0,604 ms → 0,565 ms par aller-retour (×1,07)**.
- **Tests** : suite `world::chunk::light::tests` (16 verts, 1 ignoré).

### Gameplay, rendu et audio : corne de chèvre (`InstrumentItem`/`Instruments`)
- **Module des instruments** (`world/instrument.rs`) : les 8 instruments Vanilla
  (`ponder`, `sing`, `seek`, `feel`, `admire`, `call`, `yearn`, `dream`), durée
  140 ticks, portée 256 blocs (`range / 16` = volume 16,0), sons
  `item.goat_horn.sound.0..7`, tags `regular_goat_horns`/`screaming_goat_horns`/
  `goat_horns` et résolution `InstrumentItem.getInstrument` (tag `instrument`
  valide, sinon repli `ponder_goat_horn`). `Goat.createHorn` est porté :
  `UUID.hashCode()` (XOR des quatre `int` du tableau NBT) → graine
  `LegacyRandomSource` → tirage dans le tag régulier ou hurlant.
- **Métadonnée `instrument`** (`minecraft_data/item_meta.rs`) : lu/écrit en NBT
  de premier niveau (`instrument`), compté par `nbt_tag_count`, préservé par
  la meule ; `SavedItemMeta` le conserve via le compound complet.
- **Utilisation joueur** (`app/gameplay.rs`) : `InstrumentItem.use` joue
  l'événement `item.goat_horn.sound.<i>` en `SoundCategory::Records`, émet
  `GameEvent::InstrumentPlay`, démarre l'utilisation de 140 ticks, pose un
  cooldown de 140 ticks et accorde `ITEM_USED` sans consommer la corne. Le
  maintien (`tick_item_use`) décompte `remaining` sans `finishUsingItem` ni
  particules de nourriture.
- **Butin de la chèvre** (`entity/mob.rs`, `app/mobs.rs`) : `MobItemDrop`
  transporte désormais `meta: Option<ItemMeta>` ; la corne cassée sur un bloc
  `#minecraft:snaps_goat_horn` porte l'instrument tiré par UUID et
  l'`ItemEntity` déposée conserve la métadonnée.
- **Infobulle** (`ui/tooltip.rs`) : ligne grise `instrument.minecraft.<id>`
  ajoutée après le nom (`InstrumentItem.appendHoverText`), y compris sans
  métadonnées (repli `Ponder`) et sans être masquée par `HideFlags`.
- **Écarts documentés** : tags d'instruments figés (pas de rechargement data
  pack) ; mob sans `java_uuid` (création hors App) → hachage 0.
- **Tests** : 7 tests `world::instrument` (registre, tags, résolution, tirage
  LegacyRandomSource, volume), NBT `corne_instrument_nbt_aller_retour`,
  infobulle `corne_de_chevre_affiche_l_instrument`, gameplay
  `corne_de_chevre_utilisation_cooldown_et_maintien`, butin
  `goat_corne_lachee_porte_l_instrument_tire_par_uuid`.

### Moteur : copie des bordures voisins — verrou unique, extraction directe et bande de section (×1,62 à ×7,85)
- **Extraction directe** (`world/chunk.rs`) : `Chunk::copy_border_column` /
  `copy_border_row` copient blocs (`palette_blocks`) et lumière packée en un
  seul parcours (indexation directe, boucles `y` extérieures pour la localité
  mémoire, remplissage constant sans lecture d'indices pour une palette
  homogène), à la place de `get_block`/`get_light` par voxel avec contrôle de
  bornes et recherche de palette à chaque cellule.
- **Un verrou par voisin** (`world/world.rs`, `neighbor_borders_range`) :
  blocs + lumière du même voisin sont lus sous un seul verrou de chunk (4 au
  lieu de 8, sans clonage d'`Arc`), toujours jamais deux chunks verrouillés à
  la fois (anti-interblocage inchangé).
- **Bande de section au remaillage** (`World::neighbor_borders_band`,
  `render/draw.rs::update_chunk_mesh`) : le remaillage d'une section après
  édition ne copie plus que la fenêtre de runs `[RUN_SECTIONS×16 ± 1]` lignes
  (66 lignes au lieu de 384) ; les tableaux gardent leur indexation complète
  `[z*384+y]`/`[x*384+y]`, donc le mesher et les flux de streaming complets
  sont inchangés.
- **Tests** : `neighbor_borders_band_egale_la_fenetre_du_complet` (égalité
  exacte blocs/lumière sur la bande, zéros hors bande, monde 3×3),
  `maillage_section_bande_egale_maillage_complet` (mesh identique champ pour
  champ aux bordures complètes pour les 24 sections d'un terrain généré) ;
  suites `world::world::tests` (42 verts, 3 ignorés) et `render::draw`
  (40 verts) vertes.
- **Mesure reproductible** (`bench_copier_bordures`, 2 000 copies d'une
  colonne, 4 voisins) : **0,036 ms/colonne → 0,022 ms/colonne (×1,62)** pour
  la copie complète ; **0,005 ms/section (×7,85 vs colonne avant)** pour la
  bande de remaillage d'édition.
### Gameplay : rose du Wither (`WitherRoseBlock.entityInside`) et règle `doVinesSpread`
- **Rose du Wither** (`app/gameplay.rs`, `update_environment`) : le scan des
  blocs traversés reconnaît `wither_rose` ; hors Peaceful et pour un joueur
  non invulnérable (créatif/spectateur), applique `minecraft:wither` durée
  40 ticks, amplificateur 0 (`WitherRoseBlock.java:43-53`), via
  `add_player_effect` (synchro HUD/advancements, sans tenir le verrou du
  monde). Écart documenté : seuls le joueur local est couvert (les mobs n'ont
  pas de `checkInsideBlocks` d'effets dans ce moteur).
- **Règle `doVinesSpread`** (`app/frame.rs`) : synchronisée chaque tick monde
  vers `block::growth::set_do_vines_spread` (comme `doFireTick`), la règle
  Vanilla pilotait déjà `VineBlock.randomTick` mais n'était pas alimentée.
- **Tests** : `rose_du_wither_applique_wither_40_ticks` (Normal = 40 ticks /
  amplificateur 0, Peaceful = rien, Créatif = rien) ; suite
  `app::gameplay::tests` ciblée verte.
### Rendu : ambiances `animateTick` des blocs — alambic, redstone, spores, miel, bulles et portails
- **Émetteurs ajoutés** (`render/particles_ambient.rs`) : `BrewingStandBlock`
  (fumée), `CryingObsidianBlock`/`WetSpongeBlock` (goutte sur les faces non
  pleines), `RespawnAnchorBlock` (`REVERSE_PORTAL` si chargée),
  `RedStoneOreBlock`/`DeepslateRedstoneOreBlock` (poussières rouges sur les
  faces exposées si `lit`), `RepeaterBlock` (poussière rouge décalée selon
  `delay`/`facing`), `LeverBlock` (25 %, position `FACING`/`FACE`),
  `RedStoneWireBlock` (`spawnParticlesAlongLine` sur les quatre côtés
  `none`/`side`/`up`, couleur `COLORS[power]`), `WitherRoseBlock` (3 essais
  de fumée), `SporeBlossomBlock` (`FALLING_SPORE_BLOSSOM` + 14
  `SPORE_BLOSSOM_AIR` si le bloc tiré n'est pas plein), `EndRodBlock` (1/5,
  gaussienne ×0,005), `EndPortalBlock` (fumée à `y+0,8`), `MyceliumBlock`
  (1/10), `CherryLeavesBlock` (1/10 si le dessous n'a pas de face pleine),
  `BeehiveBlock`/`BeeNestBlock` (`honey_level >= 5`, miel sous la ruche) et
  `BubbleColumnBlock` (`CURRENT_DOWN` ou deux `BUBBLE_COLUMN_UP`).
- **Nouveaux types de particules** (`render/particles.rs`) : `DrippingHoney`,
  `DrippingObsidianTear`, `ReversePortal`, `BubbleColumnUp`, `CurrentDown`,
  `FallingSporeBlossom`, `SporeBlossomAir`, `CherryLeaves`, `Mycelium` —
  durées/gravités/frictions/couleurs des constructeurs Vanilla, sprites des
  `assets/minecraft/particles/*.json` (`drip_hang`, `drip_fall`, `bubble`,
  `cherry_0..11`, `generic_*`). Correction au passage de la gravité de
  `DrippingWater` (`DripHangParticle` : 0,06 × 0,02 = 0,0012, appliquée via
  `yd -= 0,04 · gravity`).
- **Écarts documentés** : sons locaux `RESPAWN_ANCHOR_AMBIENT` et
  `BUBBLE_COLUMN_*_AMBIENT` non émis ; `EndGatewayBlock` (particules lues sur
  le block entity), `LeavesBlock`/`PointedDripstoneBlock` (pluie/fluide),
  `FALLING_DUST` (brushable/falling block) et `DUST_COLOR_TRANSITION` (capteur
  sculk actif) restent hors module ; face pleine approchée par la boîte de
  collision ; gouttes suspendues sans enfant `FALLING_*` ; intégration
  balistique générique pour `ReversePortal`/`CurrentDown`/`BubbleColumnUp`.
- **Tests** : 15 nouveaux tests `render::particles_ambient::tests` (textures,
  chaque grand émetteur, états éteints, colonne de bulles, miel, ancre,
  spore, redstone) ; suites `render::particles` (50 verts + 1 ignoré) et
  `render::draw` (40 verts).
### Moteur : collisions — tables denses d'états, `connected_state` sans allocation et `state_with_over` rapide
- **Tables denses de collision** (`physics/collision.rs`) :
  `STATE_COLLISION_BOXES` précalcule une fois par état la tranche `'static` des
  boîtes (`block_collision_boxes_for_state` n'appelle plus `block_of_state` +
  `block_by_id` + `state_index` + cas neige à chaque voxel balayé) ;
  `block_collision_boxes_for_state_at` consulte `state_connect_family` (table
  dense `état → ConnectFamily`) au lieu de refaire `block_of_state` +
  `connect_family` (`block_name` + suffixes) par voxel. Repli direct si le
  registre n'est pas installé ou change de taille.
- **`connected_state` sans allocation** (`world/block_model.rs`,
  `world/mesher/models.rs`) : table dense `état → famille` partagée par le
  mesher et les collisions ; les tableaux de propriétés
  (`north`/`east`/`south`/`west`/`up`) sont empilés au lieu d'allouer un `Vec`
  par appel.
- **`state_with_over` sans chaînes** (`world/block/registry.rs`) : les indices
  de propriétés de l'état courant sont décodés directement depuis l'offset
  d'état (encodage mixte Prismarine) puis surchargés par indice — plus de
  clonage de `Vec<(String, String)>` ni de reconstruction de références à
  chaque changement de connexion ou de propriété.
- **Mesure reproductible** (`bench_collision_marche_et_obstacles`, 200 000
  `resolve_collision` sur terrain plat + dalle/escalier/barrière/muret) :
  **178,73 ms → 107,03 ms (×1,67)** ; étapes intermédiaires mesurées : tables
  denses ×1,15 (156,01 ms), déballage de `state_with_over` ×1,46 (107,03 ms).
  Une capture de grille de chunks par balayage a été testée puis rejetée
  (162,76 ms : copie + allocation plus coûteuses que les verrous de chunk sur
  les petites boîtes de balayage).
- **Tests** : `tables_denses_collision_et_connexions_equivalentes` (équivalence
  exacte avec le calcul direct pour tous les états du registre),
  `state_with_over_fidele_sur_plusieurs_blocs` ; suites
  `physics::collision::tests` (20 verts + 1 ignoré), `world::block_model` (16),
  `world::block::` (177) vertes.

### Livres : édition (`BookEditScreen`) et lecture en main (`BookViewScreen`)
- **Édition d'un livre modifiable** (`ui/screens/book.rs`, `app/containers.rs`,
  `app/keyboard.rs`) : portage de `WritableBookItem.use` →
  `LocalPlayer.openItemGui` → `BookEditScreen` (clic droit sur un
  `writable_book`) : fond `book.png`, texte sur 114 px / 14 lignes de 9 px,
  indicateur de page, curseur clignotant (`frameTick / 6 % 2 == 0`), boutons
  `PageButton`, `Sign`/`Done`, mode signature (`book.editTitle`,
  `book.byAuthor`, `book.finalizeWarning`, `Sign and Close` actif seulement si
  le titre `trim` est non vide, `Cancel`), caractères autorisés
  `SharedConstants.isAllowedChatCharacter`, validation de page
  (`length < 1024` UTF-16 et hauteur ≤ 128 px), titre `< 16` UTF-16, jusqu'à
  100 pages (`appendPageToBook`), navigation curseur/sélection (flèches,
  Ctrl=mot, Haut/Bas par ligne, Début/Fin, Maj, Page précédente/suivante,
  Ctrl+A, clic dans le texte), `Done` = `saveChanges(false)` (supprime les
  pages vides finales puis écrit `pages` dans `ItemMeta`), `Sign and Close` =
  `ServerGamePacketListenerImpl.signBook` (`written_book` avec `author` =
  nom du joueur, `title` trimé, pages converties en composants JSON
  `{"text":…}`), Échap ferme sans enregistrer.
- **Lecture en main** (`ui/screens/lectern.rs`, `app/containers.rs`,
  `app/keyboard.rs`) : `WrittenBookItem.use` / `WritableBookItem.use` →
  `BookViewScreen.BookAccess.fromItem` réutilise l'écran de lecture du bureau
  (sans `Take Book`, `open_pos()` nul), pages stylées JSON des livres écrits,
  `book.invalid.tag` en rouge, `PageUp/PageDown` et flèches tournent les pages
  (`item.book.page_turn`), `clickEvent` `change_page`/`run_command` gérés.
- **Résolution et métadonnées** (`world/block_entity/lectern.rs`,
  `minecraft_data/item_meta.rs`, `ui/tooltip.rs`) :
  `WrittenBookItem.resolveBookComponents` au clic droit (pose `resolved=true`,
  enveloppe les pages non JSON en littéraux `{"text":…}` si le tag est
  valide) ; `ItemMeta.book_generation`/`book_resolved` persistés en JSON
  natif et NBT Java (`generation`, `resolved`) ; infobulle d'un livre écrit
  (`WrittenBookItem.getName`, `book.byAuthor`, `book.generation.<n>`,
  masqués par `HideFlags.ADDITIONAL`).
- **Écarts documentés** : pas de presse-papiers (Ctrl+C/X/V consommés sans
  effet), pas de sélection par double-clic/glisser, index de curseur en
  `char` Rust (validation en UTF-16), pas de `filtered_pages`/`filtered_title`
  (filtrage serveur absent en solo), pages JSON valides non re-sérialisées à
  la résolution ; `updateLocalCopy` d'une liste vide reste sans page dans
  `ItemMeta` (limite commune documentée).
- **Tests** : `ui::screens::book::tests` (8 : validation, découpage,
  saisie/curseur/mots, limites de page, boutons/pages/clics, titre/signature,
  enregistrement/pages vides, clic texte), `livre_en_main_ecran_de_lecture`
  (`ui::screens::lectern::tests`, 7 verts),
  `livre_modifiable_edition_signature_et_lecture_en_main` (bout en bout),
  `infobulle_livre_ecrit_titre_auteur_generation` (`ui::tooltip::tests`, 12
  verts), `livre_generation_et_resolved_nbt`.

### Marchand errant : spawner naturel (`WanderingTraderSpawner`) et disparition (`DespawnDelay`)
- **Spawner** (`world/wandering_trader.rs`, `app/mobs.rs`) : port de
  `WanderingTraderSpawner` (1.20.1) — `tickDelay` 1200, `spawnDelay` 24000,
  `spawnChance` 25 bornée `+25` sur `[25, 75]` (tirage `nextInt(100) >
  ancienneChance`, succès → chance remise à 25), règle `doTraderSpawning`
  (retour immédiat sans décrément) et `doMobSpawning` (coupe après remise à
  24000 du délai). L'appel est branché chaque tick dans `update_mobs`
  (Overworld uniquement, comme le `CustomSpawner` de `ServerLevel`).
- **Apparition** : tirage 1/10, POI `meeting` le plus proche dans 48 blocs du
  joueur (repli position du joueur), `findSpawnPositionNear` (10 essais ±48,
  heightmap `WORLD_SURFACE`, placement `ON_GROUND` par formes de collision),
  volume 2×3×2 libre (`hasEnoughSpace`), biome hors
  `#minecraft:without_wandering_trader_spawns` ; création du marchand
  (`spawn_villager_kind`, offres 5+1, `DespawnDelay = 48000`) et de deux
  `TraderLlama` dans ±4 blocs.
- **Disparition** (`entity/mob.rs`) : `Mob::despawn_delay`, `maybeDespawn`
  hors commerce (`isTrading` lu sur `VillagerState::trading`) ; persistance
  native (`SavedMob.despawn_delay`), NBT Java `DespawnDelay`
  (`write_goal_nbt`/`apply_goal_nbt`).
- **Persistance du spawner** : `SavedEntities.wandering_trader`
  (`SavedWanderingTrader` : `spawn_delay`, `spawn_chance`, défauts 0 → 24000/25
  comme le constructeur Vanilla) écrit/relu dans `entities.json` (écart
  documenté : Vanilla range ces champs dans `level.dat`).
- **Écarts documentés** : laisse marchand→lama non attachée (`LeashHolder`
  sans support entité, les lamas sont créés à côté) ; `PoiManager.find`
  remplacé par le POI `Meeting` le plus proche chargé ; PRNG du spawner =
  `App::rng` au lieu d'un `RandomSource` dédié ; objectifs `UseItemGoal`
  (invisibilité nuit / lait le jour), `WanderToPositionGoal` et restriction
  restent hors table (déjà documentés).
- **Tests** : `chance_et_delais_du_spawner_fideles`,
  `montee_de_chance_et_remise_a_25_apres_succes`,
  `volume_has_enough_space_et_surface`,
  `spawn_trouve_un_emplacement_sur_le_sol`,
  `marchand_errant_spawn_et_etat_persistant`,
  `marchand_errant_disparait_apres_despawn_delay_hors_commerce`.

### Moteur : mesher par fenêtres de 4 sections, cache de blocs par palette et tables d'émission d'état
- **Fenêtre unique par 4 sections** (`world/mesher/mod.rs`) :
  `GreedyMesher::mesh_column_sections` (chemin du streaming) balaie désormais
  chaque fenêtre `RUN_SECTIONS` (64 blocs) **une seule fois par face** et
  répartit les quads vers la section de leur `y` de départ, au lieu de
  rescanner la fenêtre complète pour chacune des 4 sections. Sortie par
  section **identique octet pour octet** à `mesh_section_with_borders`
  (sommets, indices, compteurs, origines, fluides et modèles inclus) ; code
  d'émission des quads factorisé dans `MeshBuffers`.
  Mesure reproductible `bench_mesh_column_sections_16` (16 colonnes, 84 717
  quads) : **11,29 ms/colonne → 5,15 ms/colonne (×2,19)**.
- **Cache de blocs par palette** (`world/chunk.rs`) : `Chunk` maintient
  `palette_blocks` en parallèle de `palette` (mis à jour aux insertions 8/16
  bits, `new` et `from_states`) ; `get_block`, `block_at_index` et le nouveau
  `get_state_and_block` lisent le bloc sans repasser par `block_of_state` à
  chaque voxel. Accès « déjà bornés » (`state_in_bounds`, `block_in_bounds`,
  `state_and_block_in_bounds`, `light_in_bounds`) pour le mesher.
- **Tables denses de lumière par état** (`world/light.rs`) :
  `state_light_filter`/`state_light_emission` consultent une table
  `(filtre, émission)` précalculée pour tous les états (fourneaux/fumoir/
  haut-fourneau `lit` 13 et lampe de redstone `lit` 15 compris), au lieu de
  refaire `block_of_state` + `block_by_id` + lecture de propriété à chaque
  appel du mesher ou du moteur de lumière ; repli direct si le registre
  d'états n'est pas installé.
- **Tests** : `mesh_column_sections_identique_aux_sections_isolees` (égalité
  exacte avec les sections isolées, tour de pierre sur 4 sections, eau,
  bûche, fleur) et `tables_denses_filtre_emission_par_etat` ; suites
  `world::mesher::tests` (7 verts + 2 ignorés), `world::chunk::` (28 verts
  + 1 ignoré) et suite complète moteur verte.

### Projectiles de boss : physique et explosion des crânes du Wither (`WitherSkull`)
- **Physique `AbstractHurtingProjectile`** (`main.rs`, `app/mobs.rs`) :
  `BossProjectileRuntime` porte désormais `velocity` (`Entity.getDeltaMovement`) ;
  `DragonFireball` et `WitherSkull` partagent la même intégration fidèle :
  `v_0 = 0`, `v_{n+1} = (v_n + direction × 0.1) × inertie`, déplacement du tick
  par la vitesse précédente, test d'impact avant déplacement, inertie `< 1` ;
  inertie 0.95 (dragon, crâne normal), 0.73 pour le crâne bleu
  (`WitherSkull.getInertia`), 0.8 dans l'eau (`isInWater`).
- **Impact et explosion** (`app/mobs.rs`, `world/block_entity/explosion.rs`) :
  le crâne du Wither détecte le bloc devant sa trajectoire (raycast DDA +
  boîtes de collision de l'état) ou le joueur ; sur impact il applique
  `WitherSkull.onHitEntity` (8 dégâts, Wither II 10 s / 40 s en hard) puis
  `WitherSkull.onHit` : explosion de rayon 1.0 au centre courant, sans dégâts
  de feu, avec `ExplosionInteraction.MOB` (`mobGriefing` contrôle la
  destruction, `mobExplosionDropDecay` la décroissance du butin), source
  `TntOwner::Mob(Wither)` pour les TNT en chaîne, et `discard()`.
  `explode_wither_skull` implémente aussi la résistance plafonnée à 0.8 du
  crâne bleu pour tout état non-air hors `minecraft:wither_immune`
  (`WitherSkull.getBlockExplosionResistance`).
- **Écarts documentés** : pas de particules de traînée `SMOKE`/`DRAGON_BREATH`
  ni de bulles dans l'eau émises par ce runtime (rendu hors périmètre) ; les
  impacts sur d'autres mobs que le joueur ne sont pas testés par le projectile
  (l'explosion touche les mobs via les cibles publiées).
- **Docs** : en-têtes `entity/boss.rs` et `main.rs` mis à jour (l'écart
  « les crânes ne cassent pas de blocs » est retiré).
- **Tests** : `wither_skulls_physique_inertie_et_explosion_aux_impacts`
  (v_0/v_1/v_2, inertie 0.95 et 0.73), `wither_skull_detruit_les_blocs_a_l_impact_et_respecte_les_regles`
  (destruction + butin sous `mobGriefing`, conservation sinon, bedrock
  `wither_immune`), `wither_skull_explosion_dangerous_resistance_et_immunite`
  (pierre : crâne normal ≠ bleu, bedrock) ; suites
  `wither_skull` (5), `dragon_fireball` (3), `world::block_entity::explosion::tests`
  (9) et `entity::boss::tests` (53) vertes.

### Moteur : random ticks par section candidate (`isRandomlyTicking`) et cache invalidé par édition
- **Cache par section** (`world/chunk.rs`) : `Chunk` mémorise pour chaque
  section 16³ (deux créneaux : candidats random ticks généraux / cultures
  seules de `tick_crops`) si son `maybeHas` est vrai (`section_has_candidates`,
  calcul paresseux à la première interrogation : palette pré-filtrée en
  `Vec<bool>` puis 4 096 indices, O(1) ensuite). `Chunk::set_state` invalide
  uniquement la section modifiée ; `Chunk::new`/`from_states` partent sans
  cache.
- **Boucle random ticks** (`world/tick.rs::random_tick_pass`) : seules les
  sections contenant un bloc candidat tirent `randomTickSpeed` positions, comme
  `LevelChunkSection.isRandomlyTicking()` dans `ServerLevel.tickChunk` ; les
  sections vides ou minérales ne consomment plus ni tirages RNG ni lectures.
  Un chunk typique passe de 72 à 3 tirages par tick (÷24 d'échantillons) ; la
  croissance d'une culture isolée retrouve le taux Vanilla.
- **Tests** : `random_tick_sections_candidates_et_invalidation` (sections blé /
  pierre / feuilles, créneau `crop_only`, retrait puis ajout de candidat
  invalidant le cache), `random_tick_taux_par_section_partiel` ajusté
  (3 × 2 sections cultivées au lieu de 3 × 24) ; suites `random_tick` (15) et
  `world::chunk::` (27 + 1 ignoré) vertes.


### IA : `FloatGoal` 0,8, `TemptGoal.canScare`, `LookAtPlayer.onlyHorizontal` et `FollowMobGoal` du perroquet
- **Nage (`Float`)** (`entity/mob.rs`) : `FloatGoal.tick` / `Swim.tick` tire
  `nextFloat() < 0.8F` chaque tick (`float_jump`/`float_rolled` sur `AiState`) ;
  `apply_physics` et `apply_flying_control_physics` n'ajoutent la poussée
  `jumpInLiquid` +0,04 que les ticks réussis (les Brains qui posent
  `active = Some(Float)` hors sélecteur font le même tirage dans
  `float_swim_jump`).
- **Tentation (`Tempt`)** : `canScare` (chat/ocelot, `canScare = true`) porté
  par `goal_can_continue` : à moins de 6 blocs, un joueur qui bouge de plus de
  0,1 bloc ou tourne de plus de 5° interrompt la tentation ; position et
  rotations mémorisées dans `start` (`tempt_px/py/pz`, `tempt_p_rot_{x,y}`).
- **Regard (`LookAtPlayer`)** : `onlyHorizontal` (shulker,
  `behaviors::look_at_player_only_horizontal`) vise la hauteur des yeux du mob
  (tangage nul) au lieu des yeux du joueur.
- **`FollowMobGoal`** (`Goal::FollowMob`, table `PARROT` priorité 3, 1.0/3/7) :
  cible le premier mob vivant non invisible d'une autre classe (hors
  perroquet) dans l'AABB gonflée de 7, en ordre de vue ; suivi par
  `FlyingPathNavigation` (perroquet) ou `follow_target`, recalcul toutes les 5
  ticks (`adjustedTickDelay(10)`), arrêt/écart autour de 3 blocs, regard vers
  la cible (`follow_mob_pos`), ignoré en laisse ; `stop` libère cible et
  navigation.
- **Docs** : écarts `Float` 0,8, `canScare`, `onlyHorizontal`, `FollowMobGoal`
  et `NearestHealableRaiderTargetGoal` mis à jour dans `entity/ai/*`,
  `entity/mob.rs` et `entity/breeding.rs`.
- **Tests** : `float_goal_tire_80_pourcent_par_tick` (≈800/1000 et poussée
  conditionnée), `tempt_can_scare_chat_et_ocelot` (rotation > 5°, témoin
  vache), `look_at_player_only_horizontal_pour_le_shulker` (tangage nul vs
  vache), `follow_mob_perroquet_suit_un_autre_mob` (vache visible suivie,
  perroquet et mob invisible ignorés) ; suite `entity::` (1561 verts, 5
  ignorés) et suite complète moteur : **4726 passés, 0 échec, 24 ignorés**.


### IA et raids : sorcière soigneuse de raiders (`NearestHealableRaiderTargetGoal`)
- **Ciblage** (`entity/ai/targeting.rs`, `entity/ai/tables.rs`) :
  `TargetGoalKind::HealableRaider(NearestSpec)` câblé en priorité 2 de
  `T_WITCH` (`Raider`, `mustSee`, prédicat `TargetPredicate::RaidHealable`) et
  `NearestHealableRaiderTargetGoal.canUse` fidèle : cooldown nul, tirage
  `nextBoolean`, `Raider.hasActiveRaid()` (`mob.raid_active`, miroir runtime
  posé par `app::mobs` depuis `RaidManager`), cible raider différente d'une
  sorcière ; `start` arme le cooldown `reducedTickDelay(200)` = 100 ticks
  (`WitchState::heal_cooldown`, décrémenté à chaque tick comme `Witch.aiStep`,
  miroir dans `TargetGoalState::cooldown`) ; `TargetPredicate::RaidHealable`
  évalué par `MobTargetAccess::has_active_raid`.
- **Combat** (`entity/mob.rs::tick_witch`) : `RangedAttackGoal` sur la cible
  raider (suivi, arrêt à portée/ligne de vue ≥ 5 ticks, cadence 60) ;
  `perform_witch_raider_attack` reproduit la branche `target instanceof
  Raider` de `Witch.performRangedAttack` : potion jetable `healing` si
  PV ≤ 4, sinon `regeneration`, `shoot(dx, dy + d3×0.2, dz, 0.75, 8)`, son
  `entity.witch.throw`, puis `setTarget(null)` ; `EntitySnapshot` porte
  désormais `health`/`max_health`.
- **Verrouillage du joueur** : `NearestExtra::WitchNotDrinking` exige aussi
  `heal_cooldown <= 0` (`NearestAttackableWitchTargetGoal.canAttack`), et
  l'attaque de proximité du joueur dans `tick_witch` respecte ce cooldown ;
  la potion de Swiftness lit la distance de la cible active (`getTarget()`).
- **Docs** : écarts « raids absents »/« Witch soigneuse de raiders » retirés
  de `entity/ai/{mod,targeting,tables}.rs`.
- **Tests** : `witch_soigne_un_raider_et_bloque_le_joueur_pendant_le_cooldown`
  (ciblage, soin à ≤ 4 PV, `setTarget(null)`, cooldown 100, joueur bloqué puis
  réautorisé), `witch_soigne_avec_regeneration_au_dessus_de_4_pv`,
  `witch_soin_exige_un_raid_actif_et_exclut_les_sorcieres` ; suites
  `witch_` (9 verts), `entity::` (1557 verts, 5 ignorés) et
  `app::mobs::` (98 verts + 1 ignoré ; `villageois_ramassage_et_trade_with_villager_dans_update_mobs`
  connu flaky sous parallélisme, repasse seul vert).


### Entités : tirage gaucher 5 % de `Mob.finalizeSpawn` (`LeftHanded`)
- **Création** (`entity/mob.rs`) : `LEFT_HANDED_SPAWN_CHANCE = 0.05` et tirage
  `rand01(rng) < 0.05` dans `Mob::with_age` (après les tirages d'équipement
  existants pour ne pas décaler les séquences RNG historiques ; le NBT importé
  `LeftHanded` écrase ensuite la valeur, comme `Mob.readAdditionalSaveData`).
  Le rendu suit déjà `Mob::left_handed` (`main_arm_right`, piles tenues
  échangées).
- **Structures** (`app/mobs.rs`) : `finalize_structure_mob` rejoue aussi le
  tirage gaucher de `Mob.finalizeSpawn` quand `finalize_spawn` est vrai
  (`MobSpawnType.STRUCTURE`). Écart documenté restant : le bonus permanent de
  `FOLLOW_RANGE` (`triangle(0, 0.11485)`, `MULTIPLY_BASE`) n'est pas modélisé.
- **Docs** (`render/entity/animation.rs`) : l'écart « `main_arm_right` reste
  vrai (NBT `LeftHanded` non modélisé) » est retiré.
- **Tests** : `finalize_spawn_tire_5_pourcent_de_gauchers` (4000 zombies,
  ratio ~5 % dans [3 %, 7 %], `main_arm_right` cohérent) ; adaptations des
  tests sensibles à la séquence RNG : `render_visuals_cable_les_etats_animation`
  (bras principal du noyé fixé droit pour vérifier `ThrowSpear`),
  `heritage_lama_force_et_stockage` (borne 1..=5 conforme au bonus 3 % déjà
  documenté), `play_tag_poursuite_fuite_et_repli` (`behavior_rng` forcé sur le
  tirage `Stroll` du repli RunOne). Suites `entity::mob::tests` (220 verts),
  `world::java_entity::tests` (53), `entity::spawn::tests` (18),
  `structures_finalize_spawn_variantes_et_capture_entites` et suite complète
  moteur : **4719 passés, 0 échec, 24 ignorés**.


### Tortue : particules `levelEvent(2001)` de ponte (`Turtle.aiStep`)
- **Particules de casse** (`entity/mob.rs`) : `turtle_ai_step_particles` porte
  le bloc de `Turtle.aiStep` (l. 272-279) appelé en fin de tick (après le but
  qui incrémente `layEggCounter`) : tortue vivante, `laying_egg`,
  `layEggCounter >= 1` et multiple de 5, `TurtleEggBlock.onSand` vrai sur le
  bloc courant, puis `levelEvent(2001, blockpos, Block.getId(état du bloc
  dessous))`. Le bloc courant n'est pas l'air ; les particules naissent au
  centre du bloc courant (`blockPosition`) avec la texture du bloc **sous** la
  tortue. Nouvelle variante `MobParticleKind::BlockBreak` (état de bloc porté
  par `MobParticle::color`, aucun champ ajouté à la structure).
- **App** (`app/mobs.rs`) : drain des particules via
  `spawn_block_break_tinted` avec la teinte de biome du bloc (`block_break_tint`)
  sous `try_lock` non bloquant (repli blanc neutre si le monde est déjà verrouillé).
- **Docs** (`render/entity/animation.rs`) : l'écart « particules 2001 non
  émises » est retiré.
- **Tests** : `tortue_ponte_emets_particules_casse_toutes_les_5_ticks`
  (cadence 5 ticks, position/état du bloc dessous, hors ponte, mort, sol non
  sableux, sable remplacé par de l'air) ; suites `tortue_` (10 verts),
  `app::mobs::tests` (98 verts + 1 ignoré ; `villageois_ramassage_et_trade_with_villager_dans_update_mobs`
  connu flaky sous parallélisme, repasse seul vert).


### Moteur : échantillonnage LOD et teintes de biome par sections non vides, caches denses du mesher
- **LOD lointain** (`world/lod.rs`) : `sample_cell` parcourt les sections 16³
  de haut en bas et saute celles vides via `Chunk::section_is_empty`
  (`section_non_air`) au lieu de balayer les 384 blocs par échantillon ;
  sémantique identique (premier solide du haut, premier fluide au-dessus).
  Bench reproductible `bench_lod_colonne_terrain` (chunk terrain 16×16,
  meilleur de 40 passes) : stride 2 `0,082 → 0,041 ms` (×2,0), stride 4
  `0,021 → 0,011 ms` (×1,9), stride 8 `0,006 → 0,003 ms` (×2,0), stride 16
  `0,002 → 0,001 ms` (×2,0). Test `echantillonnage_saute_les_sections_vides`
  (sol bas, sol haut y=300, eau posée au-dessus).
- **Surface la plus haute** (`world/chunk.rs`) : nouvelle méthode
  `Chunk::highest_non_air_y(x, z)` (parcours par sections non vides, équivalent
  exact du balayage `(0..384).rev()`), utilisée par la résolution des teintes
  de biome (`world/mesher/biome_color.rs`) pour éviter de rescanner les
  sections d'air à chaque colonne ; test d'équivalence
  `highest_non_air_y_egale_le_balayage_naif` sur toutes les colonnes.
- **Mesher** (`world/mesher/{atlas,models,mod}.rs`) : table dense des faces
  d'atlas (`block_atlas_uv` sans hachage par quad), table dense `bloc ->
  feuilles` pour le routage Fancy/Fast (`render_layer` sans test de suffixe
  par quad), cache atomique dense des variantes tournées (fin du
  `Mutex<HashMap>` par quad à état non par défaut) et cache thread-local du
  dernier état dans `variant_entries`. Bench `bench_mesh_column_sections_16`
  neutre dans le bruit (11,44 vs 11,56 ms/colonne), suite `world::mesher::`
  (76 verts), `world::chunk::tests` (12) et `world::lod::tests` (14) verte.


### Joueur : soin de 1 PV tous les 20 ticks en Peaceful (`Player.aiStep`)
- **Santé** (`entity/health.rs`) : `PlayerHealth::tick_survival` applique
  désormais la moitié santé du bloc Peaceful de `Player.aiStep` (l.480-481) :
  sous `difficulty == Peaceful && naturalRegeneration`, si
  `health > 0 && health < max_health && tickCount % 20 == 0` →
  `heal(1.0)` **avant** `FoodData.tick` (comme `Player.tick` l.236 puis
  l.244), avec le `tickCount` de `Breath` ; aucun soin hors Peaceful, règle
  éteinte, PV pleins ou joueur mort.
- **Constante et docs** (`entity/hunger.rs`) : `PEACEFUL_HEAL_INTERVAL = 20` ;
  les écarts documentés « moitié santé hors périmètre » sont retirés.
- **Tests** : `soin_peaceful_tous_les_20_ticks` (pas de soin avant le 20e
  tick, +1 PV au tick 20, pas de double soin, règle éteinte, Normal, PV
  pleins) ; suites `entity::health` (42 verts), `entity::hunger` (11 verts)
  et `faim_peaceful_un_point_tous_les_10_ticks`.


### Rendu : fissures du golem de fer (`IronGolemCrackinessLayer`)
- **État de rendu** (`render/entity/animation.rs`) : nouveau champ
  `EntityAnimationState::iron_golem_crackiness` (encodage Vanilla 0 = HIGH,
  1 = MEDIUM, 2 = LOW, 3 = NONE, valeur par défaut 3) alimenté par
  `Mob::render_visuals` depuis `iron_golem_crackiness(health, max_health)`
  (désormais publique dans `entity/mob.rs`, seuils 0,25/0,5/0,75).
- **Couche** (`render/entity/mod.rs`) : `IronGolemCrackinessLayer` ajoute sur
  le modèle de base du golem la texture
  `iron_golem_crackiness_{high,medium,low}.png` (même géométrie, sans
  équipement), absente pour un golem intact.
- **Tests** : `couche_fissures_golem_de_fer` (absence à 3, trois textures et
  géométrie conforme aux seuils de santé) ; suite `render::entity` (415 verts).


### Rendu : champignons des vaches champignon (`MushroomCowMushroomLayer`)
- **Géométrie et couches** (`render/entity/projectile.rs`) : trois blocs croisés
  (`block/cross`, deux plans diagonaux `0.05..0.95` en `rescale` 45°, faces
  avant et arrière) émis en quads `GreedyVertex` texturés
  `block/red_mushroom` ou `block/brown_mushroom`. Chaînes de transformation
  Vanilla exactes : corps `T(0.2,−0.35,0.5)·Ry(−48°)·S(−1,−1,1)·T(−0.5)`,
  second corps `T(0.2,−0.35,0.5)·Ry(42°)·T(0.1,0,−0.6)·Ry(−48°)·S·T(−0.5)`,
  tête `head.translateAndRotate` (pivot `(0,4,−8)/16`, ZYX lacet/tangage)
  `·T(0,−0.7,−0.2)·Ry(−78°)·S·T(−0.5)` puis transformation racine de
  l'entité (`T(pos)·Ry(180−yaw)·S(−s)·T(0,−1.5,0)`). Nouveau
  `MooshroomMushroomRenderData` + champ `ProjectileFrame::mooshrooms`.
- **Câblage app** (`app/frame.rs`, `render/draw.rs`) : collecte des vaches
  champignon adultes visibles (variante rouge/brune, position/lacet/tête
  interpolés, lumière du corps) ; le pass des entités non-vivantes est sauté
  seulement quand aucune n'est présente.
- **Tests** : `couche_champignons_vache_champignon` (24 sommets / 72 indices,
  bornes, texture rouge/brune, sensibilité à la rotation de tête, culling
  hors fenêtre) ; suite `render::entity::projectile` (25 verts).

### Plantes : croissance par random ticks (baies sucrées, lianes lumineuses, fleur de torche, pitcher, chorus)
- **Buisson à baies sucrées** (`world/block/growth.rs`) :
  `SweetBerryBushBlock.randomTick` — `age < 3`, `nextInt(5) == 0` consommé
  avant le test de lumière brute ≥ 9 au-dessus, puis `age + 1`.
- **Lianes lumineuses** (`growth.rs`, `world/block/mod.rs`) :
  `CaveVinesBlock.randomTick` (`nextDouble() < 0,1`, âge < 25, air en dessous)
  → tête suivante `age + 1` avec baies `nextFloat() < 0,11`, ancienne tête
  convertie en `cave_vines_plant` en conservant ses baies ; support
  `canSurvive` (liane au-dessus ou face inférieure pleine), conversion
  tête ↔ corps (`updateShape`, âge `nextInt(25)` pour le retour en tête,
  uniquement si le corps est encore soutenu au-dessus — une pose isolée
  n'est pas convertie par un simple voisinage) et tick planifié de
  destruction (`GrowingPlantBlock.tick`).
- **Fleur de torche** (`world/block/crops.rs`, `world/block_entity/dispenser.rs`) :
  `torchflower_crop` intégrée aux cultures (`crop_max_age = 2`, pré-filtre,
  support farmland, `randomTick` avec tirage `nextInt(3) != 0` puis
  `CropBlock.randomTick`), âge 1 → bloc `torchflower` (`getStateForAge(2)`) ;
  poudre d'os +1 sans tirage (distributeur et joueur via `growCrop`).
- **Pitcher** (`world/block/pitcher.rs`) : `PitcherCropBlock` — `randomTick`
  surmoitié basse (`getGrowthSpeed`, `nextInt((int)(25/f)+1) == 0`), `grow`
  jusqu'à l'âge 4 et pose de la moitié haute à partir de l'âge 3 (écriture
  basse flag 2 puis haute), lumière `getRawBrightness ≥ 8` ou ciel visible
  approché, `updateShape`/`canSurvive` (farmland, lumière, moitié haute) avec
  retrait immédiat en air.
- **Chorus** (`world/block/chorus.rs`) : `ChorusFlowerBlock.randomTick` fidèle
  (croissance vers le haut sur `end_stone`/tige/air, comptage `j`/`flag1`,
  branches horizontales tirées `NORTH, EAST, SOUTH, WEST`, fleur morte âge 5,
  `getStateForPlacement` de `chorus_plant`), `canSurvive` fleur/tige,
  `updateShape` (connexions de tige, tick planifié 1 si support perdu),
  `scheduled_tick` de destruction, sons `block.chorus_flower.grow`/`.death`
  via `World::pending_block_sounds`.
- **Tests** : `buisson_a_baies_et_liane_lumineuse_croissance`,
  `liane_lumineuse_support_et_conversion`, `fleur_de_torche_age_et_transition`,
  `pitcher_croissance_et_moitie_haute`, `pitcher_support_et_moitie_haute`,
  `chorus_fleur_grandit_vers_le_haut`, `chorus_support_et_tick_planifie` ;
  suites `world::block::growth` (17), `crops` (11), `pitcher` (2),
  `chorus` (2), `dispenser` (49), `big_dripleaf` (4), `cargo check`.

### Poudre d'os : usage par le joueur et effets différés des distributeurs
- **`BoneMealItem.useOn` côté joueur** (`world/block_entity/dispenser.rs`,
  `app/gameplay.rs`) : clic droit avec de la poudre d'os → `growCrop` sur le
  bloc cliqué, sinon `growWaterPlant` sur la case devant une face pleine
  (`isFaceSturdy`). Succès → `levelEvent 1505` (particules `HAPPY_VILLAGER` +
  son `item.bone_meal.use` à `(volume 1, pitch 1)`), `shrink(1)` hors créatif
  (pile restaurée en créatif comme `ServerPlayerGameMode.useItemOn`),
  statistique `ITEM_USED` et re-maillage des chunks modifiés ; échec → PASS
  sans consommation. Les murs de coraux du joueur reçoivent la face cliquée
  (`growWaterPlant(..., direction)` : `i == 0` + face horizontale), le
  distributeur garde `direction = null`.
- **Effets différés du distributeur câblés** (`app/frame.rs`) :
  `take_dispenser_particles()` (`HAPPY_VILLAGER` → `HappyVillager`,
  `LARGE_SMOKE` → `LargeSmoke`) et `take_dispenser_level_events()` :
  `levelEvent 2000` (10 `SMOKE` selon la formule `LevelRenderer`, orientation
  de la face) et `levelEvent 2001` (particules de destruction teintées du
  biome + son de casse `SoundType` via `play_block`). Ces files n'étaient
  jusqu'ici jamais drainées par la frame.
- **Tests** : `poudre_d_os_joueur_culture_eau_et_creatif` (culture poussée,
  consommation/restauration créatif, particules/son, PASS sur pierre,
  `growWaterPlant`), suites `dispenser_bone_meal*` (7 verts) et
  `buisson_a_baies_et_lianes_lumineuses`, `cargo check`.

### Projectiles et rendu : particules `SPIT`/`END_ROD`/`EXPLOSION`/`CRIT`/`BUBBLE`
- **Nouveaux types** (`render/particles.rs`) : `ParticleKind::Spit`
  (`SpitParticle` = `ExplodeParticle` gravité 0,5, `friction 0,9`, durée
  `16/(r·0,8+0,2)+2`, sprites `generic_7..0`) et `ParticleKind::EndRod`
  (`EndRodParticle`, gravité 0,0125, friction 0,91, taille ×0,75, durée
  `60+rand(12)`, sprites `glitter_7..0`), avec tests de textures.
- **File pure `ProjectileParticle`** (`entity/projectile.rs`) :
  `take_particles()` draine les particules émises par les projectiles ;
  les dispersions de paquets (`ServerLevel.sendParticles` +
  `ClientPacketListener`) utilisent un flux visuel séparé `fx_rng` (aucun
  tirage sur le PRNG de jeu).
- **Émissions fidèles** :
  · `LlamaSpit` : 7 `SPIT` au premier tick (`age == 0`, vitesses
    `(v × (0,4+0,1·i), v.y, v.z × (0,4+0,1·i))`, `recreateFromPacket`) ;
  · `ShulkerBullet` : 1 `END_ROD` par tick à l'ancienne position `+0,15 Y`,
    2 `EXPLOSION` (dispersion 0,2) à l'impact bloc, 15 `CRIT` sur `hurt()` ;
  · flèches (`Arrow`/`SpectralArrow`/`Trident`) : 4 `CRIT` par tick si
    critique (positions le long de la vitesse, vitesse effective ×0,5) et
    4 `BUBBLE` par tick dans l'eau (vitesse effective ×0,2).
- **Câblage app** (`app/mobs.rs::update_projectiles`) : drainage par tick et
  injection dans le `ParticleSystem` du renderer (`ParticleKind` mappé).
- **Écarts documentés** : jitter `±0,05` de `ExplodeParticle`, jitter
  aléatoire des constructeurs `CritParticle`/`BubbleParticle`, particules
  `SpectralArrow` `INSTANT_EFFECT` et fondu de couleur d'`EndRod` non simulés.
- **Tests** : `particules_des_projectiles_spit_end_rod_explosion_crit_bubble`,
  suites `render::particles::tests` (28 verts, 1 ignoré),
  `shulker_bullet` (7 verts) et `cargo check`.

### Pêche : particules `FISHING`/`BUBBLE`/`SPLASH`, `catchingFish` fidèle et pitch d'éclaboussure
- **Particules** (`render/particles.rs`, `world/fishing.rs`) : nouveau type
  `ParticleKind::Fishing` (`WakeParticle`, `ParticleTypes.FISHING`, frames
  `splash_0..3`, taille 0,2..0,4, durée `8/(r·0,8+0,2)`, gravité nulle,
  friction 0,98) ; `FishingHook.catchingFish` émet les paquets Vanilla
  `BUBBLE`/`FISHING`/`SPLASH` (approche : deux `FISHING` par tick le long de
  `fishAngle` + `BUBBLE` 15 % ; attente : `SPLASH` probabilistes `f5` à
  `2+rand(2)` particules ; touche : 6 `BUBBLE` + 6 `FISHING`), avec contrôle du
  bloc d'eau sous chaque point d'effet et dispersions gaussiennes client de
  `ClientPacketListener` sur un flux visuel séparé (`fx_rng`, aucun tirage
  supplémentaire sur le PRNG de jeu).
- **Tick fidèle** : ordre Java `nibble → timeUntilHooked → timeUntilLured`,
  `fishAngle += triangle(0, 9.188)`, tirage `SPLASH` (`f6`, `f7`,
  `nextInt(2)`), `nibble = nextInt(20, 40)` et pitch Vanilla du son de touche
  `1 + (rand − rand) × 0,4` (`bite_sound_pitch`).
- **Câblage app** (`app/mobs.rs::tick_fishing`) : `take_particles()` →
  `ParticleSystem::spawn_with_velocity`, son `entity.fishing_bobber.splash`
  joué via `play_at_varied` avec le pitch calculé.
- **Flottaison** (`world/fishing.rs`) : la surface visée est le haut de la
  colonne d'eau contiguë (`top + 8/9`) au lieu du haut du bloc local, ce qui
  stabilise le bouchon lorsqu'il entre dans l'eau à grande vitesse.
- **Écarts documentés** : `fish_angle`, file de particules et pitch de touche
  non persistés dans `entities.json`.
- **Tests** : `particules_bulle_sillage_eclaboussure_et_pitch`,
  `particules_respectent_le_bloc_d_eau_du_monde`, suite
  `world::fishing::tests` (19 verts), suite `fishing` (23 verts), et
  `render::particles::tests` (28 verts, 1 ignoré).

### Moteur : particules — tick sans allocation de traînée et extraction GPU réutilisable
- **Tick** (`render/particles.rs`) : les étincelles de traînée des feux
  d'artifice (`SparkParticle.tick`) sont engendrées directement dans le
  `Vec` des particules à partir des parents présents en début de tick, sans
  `Vec` intermédiaire collecté chaque tick (même règle : pas de cascade dans
  le même tick).
- **Extraction de rendu** : `ParticleSystem::render_data_into(&mut Vec<...>)`
  vide et remplit un tampon réutilisé ; `render_data()` délègue avec une
  capacité pré-réservée. Le `Renderer` conserve `particle_scratch`
  (`render/mod.rs`) et le pass GPU (`render/passes.rs`) l'utilise : plus
  d'allocation d'un `Vec` de 8 000 instances à chaque frame.
- **Perf reproductible** (`bench_particules_tick_et_render`, ignoré, 8 000
  particules × 60 frames, profil test) : tick **2,22 ms → 2,02 ms** ;
  extraction **3,03 ms → 1,83 ms (×1,66)** ; avec tampon réutilisé **1,80 ms
  (×1,68)**.
- **Tests** : suite `render::particles::tests` (28 verts, 1 ignoré), dont le
  test déterministe de traînée des feux d'artifice et l'extraction.

### Moteur : snapshot de rendu des block entities partagé par frame (`snapshot_all_shared`)
- **Cache par `epoch`** (`world/block_entity/mod.rs`) : `snapshot_all_shared()`
  renvoie un `Arc` de la liste triée des états, réutilisé tant que le registre
  n'a pas changé (`Registry::epoch`, incrémenté par `insert`/`remove`/
  `get_mut`/`clear`). Le rendu (`app/frame.rs`) n'clone plus tous les
  panneaux/coffres ni ne retrie à chaque frame ; `snapshot_all()` reste
  disponible pour les appelants/tests existants.
- **Perf reproductible** (`bench_snapshot_all_partage`, ignoré) : 2000 panneaux
  × 60 frames à registre inchangé : **54,158 ms → 0,741 ms (×73,0)** en
  debug/test ; cache invalidé correctement sur `store` et `with_entity_mut`.
- **Tests** : `snapshot_all_shared_voit_les_mutations_triees` plus le test
  existant `snapshot_all_is_read_only_sorted_and_empty_safe`.

### Rendu : texte des panneaux en glyphes bitmap Vanilla (`SignRenderer.renderSignText`)
- **Glyphes réels** (`render/block_entity.rs`) : chaque ligne de panneau (debout,
  mural, suspendu, recto/verso) est rendue avec les glyphes de la police
  bitmap Vanilla (`font/ascii.png`, `accented.png`, `nonlatin_european.png`)
  au lieu d'un quad plat unique : `translateSignText` exact (`Ry(180°)` verso,
  `TEXT_OFFSET`, `scale(f, -f, f)` avec `f = 0,015625 × 2/3` ou `× 0,9`),
  centrage `font.width / 2` (division entière Java), avance par glyphe,
  première ligne de `Font.split` (`LineBreakFinder` : saut de ligne, dernier
  espace, coupure au débordement ; largeur max 90 / 60 px), teinte
  `getDarkColor` (`couleur × 0,4`) hors glow, plein jour + contour 8×
  `drawInBatch8xOutline` (crème `0xFFF0EBCC` pour du noir, `couleur × 0,4`
  sinon) en glow.
- **Police partagée** (`render/gui/text.rs`) : `FontGlyph::tex_size` (planche
  source en pixels) et `cached_font_glyphs()` (`OnceLock`) partagent la table
  des glyphes entre le GUI et les panneaux (chargement unique).
- **Écarts documentés** : le contour des textes lumineux colorés est toujours
  dessiné (la règle Vanilla de distance 16 blocs / lunette de visée n'est pas
  évaluée faute de position caméra dans cette passe pure) ; pas de filtrage
  Unicode/bidi ni de styles par caractère (les lignes de panneau sont du texte
  brut).
- **Tests** : `panneau_texte_glyphes_uv_largeur_et_glow` (UV de la planche
  ASCII, 4 sommets/glyphe, centrage, espace sans géométrie, contour crème +
  glyphe noir), `panneau_texte_premiere_ligne_et_coupure` (saut de ligne,
  dernier espace, débordement, largeur max suspendue), mise à jour de
  `transformations_texte_panneau` ; suite `render::block_entity::tests`
  (39 verts, 1 ignoré) et `app::frame::tests` (14 verts).

### Moteur : cache de géométrie des block entities statiques (`BlockEntityRenderer::prepare`)
- **Court-circuit par valeur** (`render/block_entity.rs`) : `set_data` et
  `set_decorations` comparent la liste à la précédente (`PartialEq`) et
  réutilisent le `Vec` existant ; plus de clonage ni de reconstruction quand
  l'app renvoie la même liste à la frame suivante.
- **Classification horloge** : `block_entity_kind_animates_with_time`
  (bannière, beacon, conduit, livre de table, shulker, portail/passerelle de
  l'End) et `decoration_animates_with_time` (cristaux/faisceaux de l'End) ;
  `block_entity_geometry_needs_rebuild` saute entièrement `prepare`
  (instances, maillage, glint des cadres) quand rien n'a changé et qu'aucun
  élément n'est animé par `time`/`game_time`. Les buffers GPU précédents
  restent valides ; compteur diagnostic `geometry_rebuild_count`.
- **Perf reproductible** (`bench_prepare_block_entities_statiques`, ignoré) :
  300 entités statiques (200 panneaux + 100 coffres) × 60 frames :
  **52,369 ms → 0,832 ms (×62,9)** en debug/test (une seule reconstruction).
- **Tests** : `cache_geometrie_block_entities_statiques` (classification
  animé/statique et décision de reconstruction), suite
  `render::block_entity::tests` (37 verts, 1 ignoré).

### Rendu : `CampfireRenderer` — items en cuisson des feux de camp
- **Géométrie** (`render/block_entity.rs::push_campfire`) : les items des 4
  slots (`CampfireBlockEntity.getItems`) sont rendus selon
  `CampfireRenderer.render` : pour chaque slot `j` occupé,
  `T(0,5, 0,44921875, 0,5) · Ry(facing − 90°·j) · Rx(90°) ·
  T(−0,3125, −0,3125, 0) · S(0,375) · display.fixed` (après
  `T(−0,5, −0,5, −0,5)` absorbé par le quad centré) ; faces recto/verso à
  l'icône d'atlas et teinte `ItemColors` de la pile (`stack_icon_candidates`).
- **Transformation `FIXED`** (`render/entity/equipment.rs`) : le contexte
  `item_model_display_transform("fixed")` et l'aide
  `stack_fixed_display_transform` résolvent `display.fixed` du modèle
  d'item/de bloc (`item/generated` : rotation Y 180° ; `block/block` :
  échelle 0,5), avec cache et repli identité sans asset JSON.
- **Câblage app** (`app/frame.rs`) : `BlockEntityKind::Campfire` porte les
  4 slots et le lacet `facing` du blockstate ; le livre/géométrie du feu de
  camp reste le modèle de bloc (`template_campfire`).
- **Écarts documentés** : les piles sont dessinées comme les items de cadre
  (quads plats, pas de cube de bloc extrudé ni de reflet d'enchantement —
  les repas cuits ne portent pas de `ItemMeta` dans `CampfireState`).
- **Tests** : `campfire_dessine_les_items_des_slots` (2 quads/slot, hauteur
  0,44921875, rotation `facing`), extension de
  `block_entity_render_data_maps_chest_sign_and_campfire` ; suite
  `render::block_entity::tests` (36 verts) et `block_entity_render_data_maps`
  (8 verts).

### Entités et rendu : perroquets sur l'épaule du joueur, danse et imitations (`ShoulderRidingEntity`/`Parrot`)
- **Module `entity::shoulder`** : `ShoulderParrot` (variante, `Silent`, nom
  personnalisé, compound NBT Java brut optionnel), conversions NBT
  `ShoulderEntityLeft`/`Right` (`id` perroquet, `Variant` borné par
  `ByIdMap.CLAMP`, `Silent`, `Owner`, `CustomName`) et sauvegarde native
  (`SavedShoulderParrot`), carte exacte des 33 imitations
  `entity.parrot.imitate.*` (dont `CaveSpider`/`Spider` → `spider`),
  `parrot_ambient_sound` (1/1000 hors Peaceful), `parrot_pitch`.
- **Pose sur l'épaule** (`app::mobs::update_mobs`) : `LandOnOwnersShoulderGoal`
  (perroquet apprivoisé du joueur, non assis, sans laisse, cooldown
  `rideCooldownCounter > 100`, AABB en intersection, propriétaire au sol hors
  eau/poudreuse/vol/spectateur, épaule gauche puis droite), retrait du mob.
- **Démontage et sons** (`app::gameplay::update_environment`) :
  `Player.removeEntitiesOnShoulder` (chute > 0,5, eau, vol, sommeil,
  poudreuse, grâce de 20 ticks puis réapparition à `(x, y + 0,7, z)` avec
  propriétaire réassigné), riptide `startAutoSpinAttack`, ambiance 1/200 par
  épaule (`imitateNearbyMobs` volume 0,7 prioritaire puis `getAmbient`
  volume 1,0).
- **Danse et imitations des perroquets** : `Parrot.aiStep` (jukebox en lecture
  à moins de 3,46 blocs → `partyParrot`, rendu `parrot_party`), tirage
  `nextInt(400)` d'imitation des mobs proches (20 blocs, volume 0,7) et
  ambiance `getAmbient` hors Peaceful.
- **Rendu** (`render/models.rs::player_shoulder_parrot_layers`) :
  `ParrotOnShoulderLayer` sur le modèle joueur 3ᵉ personne et l'aperçu
  d'inventaire (`Renderer::set_player_preview_shoulders`), modèle
  `ParrotModel` état `ON_SHOULDER`, `T(±0,4, accroupi ? −1,3 : −1,5, 0)` après
  `player_world_transform`, texture de variante, lumière d'entité.
- **Persistance et Java** : `player.json` (`shoulder_left`/`shoulder_right`),
  lecture `ShoulderEntityLeft`/`Right` à l'import Java et écriture via
  `mc_anvil::world::PlayerEdit` (`Some(compound)` remplace, compound vide
  retire la clé, `None` conserve).
- **Tests** : `entity::shoulder::tests` (4), `perroquet_sur_epaule_couche_joueur`,
  `perroquet_epaule_atterrissage_et_demontage`,
  `perroquet_danse_pres_du_jukebox_en_lecture`,
  `patch_player_shoulder_entity_tags` ; suites `perroquet` (11 verts) et
  `mc-anvil` (53 verts).

### Rendu : `CarriedBlockLayer` — bloc porté des Endermans
- **Géométrie** (`render/entity/projectile.rs::CarriedBlockRenderData`) : le
  bloc porté (`EnderMan.getCarriedBlock()`, cube `[0,1]³` 0,5, faces
  `top`/`bottom`/`side` de l'atlas, teinte biome) est transformé comme
  `CarriedBlockLayer.render` : `T(pos) · Ry(180−yaw) · S(−s,−s,s) ·
  T(0,−1,5,0) · T(0, 0,6875, −0,75) · Rx(20°) · Ry(45°) ·
  T(0,25, 0,1875, 0,25) · S(−0,5, −0,5, 0,5) · Ry(90°)` ; dessiné par la passe
  items/atlas existante (`append_block_cube_transformed`).
- **Câblage app** (`app/frame.rs`) : un `CarriedBlockRenderData` par Enderman
  visible portant un bloc, position/lacet interpolés au tick partiel, échelle
  `scale × renderer_scale`, lumière du corps (`CarriedBlockLayer` reçoit la
  lumière packée de l'entité) ; culling de fenêtre de packing conservé.
- **Doc** (`models/enderman.rs`) : l'écart `CarriedBlockLayer` est levé ; reste
  documenté le `getRenderOffset` aléatoire de `isCreepy`.
- **Tests** : `enderman_carried_block_layer` (24 sommets/36 indices, centre et
  enveloppe du cube tourné à yaw 0 et 90°, demi-échelle aux pieds) ; suites
  `render::entity::projectile::tests` et `render::entity::` vertes.

### Rendu : échelles des renderers Vanilla des mobs (`XxxRenderer.scale`)
- **Champ `EntityRenderData::renderer_scale: [f32; 3]`** (défaut
  `[1.0; 3]`) appliqué par `model::world_transform` entre `scale(-1,-1,1)` et
  `translate(0,-1,5,0)` comme `LivingEntityRenderer.render` ; la géométrie des
  équipements, les empreintes de cache (`draw.rs`/`passes.rs`) et les couches
  (`entity_layers_ext`) partagent la même transformation.
- **Table `Mob::renderer_scale`** (1.20.1) : villageois, commerçant errant,
  sorcière et illagers `0.9375` ; chat `0.8` ; araignée des cavernes `0.7` ;
  husk `1.0625` ; wither squelette et ours polaire `1.2` ; ghast `4.5` ;
  gardien ancien `1.9975 / 0.85 = 2.35` (`ELDER_SIZE_SCALE`) ; chauve-souris
  `0.35` ; cheval `1.1`, âne `0.87`, mule `0.92` ; phantom
  `1 + 0.15 × getPhantomSize()` ; slime/magma cube `0.999` ; wither `2.0`.
- **Slime / magma cube** : `render_data().scale` suit `SlimeRenderer.scale`
  (`× getSize()` du modèle 8 px) au lieu de l'échelle physique
  `0.255 × taille` (la physique `Mob::scale()`/AABB reste inchangée) ;
  l'écart `squish` anisotrope `f3`/`1/f3` est documenté.
- **Phantom** : l'échelle `getDimensions` reste physique (AABB) ; le rendu
  utilise `1 + 0.15 × taille` (l'ancien facteur `(0.9 + 0.2·taille)/0.9`
  n'est plus appliqué au modèle).
- **Écarts documentés** : `WitherBossRenderer` n'anime pas la croissance
  d'invulnérabilité de naissance (échelle fixe 2.0) ; `PhantomRenderer`
  n'applique pas la translation `(0, 1.3125, 0.1875)`.
- **Tests** : `echelles_renderer_vanilla` (table, slime, bébé villageois,
  phantom) ; `render::entity::` (412 verts), `phantom_phases_et_taille`,
  `render_visuals_*`.

### Joueur : élytre équipée au clic droit, malédiction du lien et sons d'équipement (`Equipable.swapWithEquipmentSlot`)
- **Élytre** (`inventory.rs::equip_swap_slot`, `equip_held_armor`) : le clic
  droit avec une élytre suit `ElytraItem.use` → `Equipable.swapWithEquipmentSlot`
  (torse, slot 38 ; la main se vide ou échange avec la pièce portée) ;
  `app::gameplay::try_use_item` route désormais armures **et** élytre.
- **Malédiction du lien** : `EnchantmentHelper.hasBindingCurse(itemstack1)` —
  une pièce portée avec `binding_curse` (métadonnées du slot) bloque l'échange
  (`InteractionResultHolder.fail`).
- **Sons d'équipement** (`inventory::equip_sound_for_name`/`equip_sound_for_stack`) :
  table unique `item.armor.equip_{leather,chain,iron,gold,diamond,netherite,turtle,elytra,generic}`
  partagée avec le distributeur ; `LivingEntity.onEquipItem` joue le son à la
  position du joueur (volume 1, pitch 1, catégorie `PLAYERS`) après un échange
  réussi.
- **Tests** : `elytra_equipee_au_clic_droit`, extension de
  `usure_et_equipement` (élytre, binding curse, table des sons) ; suites
  `inventory::tests` (26 verts) et `dispenser_armor_equips_mob_pickup_loot_and_refuses_panda`.

### Rendu : gonflement de cube par axe (`CubeDeformation` 3 axes) et pattes bébé des équidés
- **Modèle** (`render/entity/model.rs::Cube::grow`, `Cube::inflated_xyz`,
  `ModelPart::add_box_inflated_xyz`) : chaque face étend ses bornes X/Y/Z de la
  composante correspondante (`ModelPart.Cube` : `x0 = maxX + growX`,
  `y0 = minY - growY`…), UV et `size()` inchangés ; `inflate` reste l'alias
  uniforme historique (`grow[0]`), tous les modèles existants inchangés.
- **Cheval / âne / mule / armure** (`models/horse.rs`) : pattes bébé avec
  `p_170670_.extend(0, 5.5, 0)` (HorseModel.java l.84) — gonflement
  `[deform, deform + 5.5, deform]` (couche de base `[0, 5.5, 0]`, armure
  `[0.1, 5.6, 0.1]`), fin de l'écart documenté ; en-tête actualisé (les
  compteurs d'animation équin sont bien simulés par `HorseAnimState`).
- **Doc piglin** : clarification — `cloak` n'est pas rendu pour un piglin, et
  `1.0F, 0.5F` de `PlayerModel.createMesh` sont les échelles UV `uScale`/
  `vScale`, pas un gonflement non uniforme.
- **Tests** : `inflate_non_uniforme_par_axe`, assertions `grow` dans
  `boites_cheval_vanilla`/`boites_armure_cheval_vanilla` ; suites `horse`/
  `chested_horse` (7 verts) et `render::entity::model::tests` (11 verts).

### Moteur : `Block.pushEntitiesUp` aux conversions de blocs (mud → argile, farmland → terre, neige, sculk, cadre de portail)
- **Différence de formes de collision** (`physics/collision.rs::collision_only_second_boxes`) :
  calcul exact `new \ old` (`BooleanOp.ONLY_SECOND` de `Block.pushEntitiesUp`,
  `Block.java:120-132`) par soustraction booléenne de boîtes (découpage en
  tranches X/Y/Z), en coordonnées monde.
- **File monde** (`World::pending_entity_pushes` / `take_pending_entity_pushes`,
  `world::block::push_entities_up`) : chaque conversion ajoute les boîtes
  ajoutées ; `PendingEntityPush::displacement_for` reproduit
  `getEntities(null, shape.bounds())` puis
  `Shapes.collide(Y, bb.move(0,1,0), [shape], -1)` →
  `teleportRelative(0, 1 + d0, 0)` borné à 1 bloc.
- **Application app** (`App::apply_entity_pushes`, drainé juste après
  `World::tick` dans `app/frame.rs` et au début de `update_environment`) :
  joueur et mobs recouverts sont soulevés, `prev_position` recalée comme
  `Entity.moveTo` → `setOldPosAndRot`, vélocité conservée ; entités hors
  forme intactes.
- **Câblage fidèle** : `PointedDripstoneBlock` mud + eau → argile (`dripstone.rs`),
  `FarmBlock.turnToDirt` farmland/chemin → terre (`environment.rs`), couche de
  neige qui s'épaissit (`ServerLevel.tickChunk` `iceandsnow`), conversion en
  `sculk` par une veine (`SculkVeinBlock.attemptPlaceSculk`,
  `sculk_catalyst.rs`), œil de l'Ender dans un cadre de portail
  (`EnderEyeItem.useOn`, `portal.rs`).
- **Tests** : `push_entities_up_diff_et_deplacement`,
  `push_entities_up_soulève_joueur_et_mobs` ; suites `portal` (15 verts),
  `environment` (14 verts), `dripstone` (8 verts), `sculk_catalyst` (13 verts).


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


### Raids : équipement enchanté des pillagers et vindicateurs (`Raider.applyRaidBuffs`)
- **Table des chances** (`world/raid.rs::Raid::enchant_odds` /
  `enchant_odds_for_level`, `Raid.getEnchantOdds` l.780-791) : 0 pour Bad Omen
  0/1, 0,1 pour 2, 0,25 pour 3, 0,5 pour 4, 0,75 pour 5.
- **Pillager** (`entity/mob.rs::Mob::apply_raid_buffs`,
  `Pillager.applyRaidBuffs` l.218-235) : tirage `nextFloat() <= enchant_odds` ;
  si vrai, arbalète neuve avec Multishot I et Quick Charge II quand
  `vague > getNumGroups(NORMAL)` (=5), Quick Charge I quand
  `vague > getNumGroups(EASY)` (=3), sinon Multishot seul.
- **Vindicator** (`Vindicator.applyRaidBuffs` l.166-182) : hache en fer neuve
  en main principale ; si le tirage réussit, Sharpness II (vague > 5) ou
  Sharpness I (sinon). Le tirage `nextFloat` est consommé pour les deux
  espèces même quand les chances sont nulles, comme Vanilla.
- **Câblage** (`app/mobs.rs::spawn_raid_wave_with_enchant_odds`) : les buffs
  sont appliqués à chaque raider (y compris les cavaliers de ravager) au spawn
  de la vague, avec les chances du raid (`tick_raids` et `start_raid_at`).
  `Evoker`/`Illusioner`/`Witch`/`Ravager` restent sans buff (`applyRaidBuffs`
  vide en 1.20.1).
- **Tests** : `raid_buffs_equipent_pillagers_et_vindicators`,
  `enchant_odds_suit_le_niveau_de_bad_omen` ; suite `raid` (37 verts).


### Moteur : lumière incrémentale à verrou unique par cellule (×1,76)
- **Propagation incrémentale** (`world/chunk.rs::light`/`LightGrid`) : la
  diffusion d'augmentation (`LightGrid::spread_cell`) et le retrait
  (`LightGrid::decrease_neighbor`) lisent le filtre (`block_light_filter`), le
  niveau courant, l'émission éventuelle et écrivent la lumière **sous un seul
  verrou de chunk** au lieu de trois (`filter_at` + `get` + `set` ou
  `get` + `set` + `emission_at`). Les graines de propagation sont désormais
  renvoyées directement par `spread_cell`/`decrease_neighbor`, sans relecture
  du filtre. Comportement Vanilla inchangé : `nouveau = niveau − max(1,
  filtre)`, restauration d'émission de bloc au retrait, graines d'augmentation
  des voisins restés plus clairs, ensembles `touched` identiques.
- **Mesure reproductible** (`bench_incremental_torch_toggle`, 500
  allers-retours torche sur une région 3×3 éclairée, même machine) :
  **522,0 ms → 296,0 ms** (1,044 → 0,592 ms/aller-retour, **≈ ×1,76**).
- **Tests** : suite complète `world::chunk::light::tests` (15 tests verts,
  dont `pose_et_casse_de_torche_mise_a_jour_incrementale`,
  `blocklight_inter_chunks`, `colonne_de_ciel_pose_et_casse`,
  `light_flush_budget_finishes_progressively`).


### Entités : vache champignon brune (fleurs → ragoût suspect), tonte étendue (mooshroom, golem de neige)
- **Fleurs sur vache champignon brune** (`MushroomCow.mobInteract`,
  l.116-141 ; `app/mobs.rs::try_feed_brown_mooshroom`, appelé par
  `App::try_use_item` après le bol) : une fleur de `#minecraft:small_flowers`
  (table `container::suspicious_stew::flower_stew_effect`, 14 fleurs) sur une
  mooshroom brune à portée mémorise l'effet (`MobVariantData::
  mooshroom_effect_id`/`mooshroom_effect_duration`), consomme 1 fleur hors
  créatif, émet 4 particules `EFFECT` (`x + rand/2`, `y + 0.5`, `z + rand/2`,
  vélocité Y `rand/5`) et joue `entity.mooshroom.eat` (volume 2,0, NEUTRE) ;
  si un effet est déjà présent, 2 particules `SMOKE` et fleur conservée.
  Variante rouge ou item hors tag → `PASS`.
- **Bol** (`try_bowl_nearest_mooshroom`) : si un effet est mémorisé, rend un
  `suspicious_stew` avec `Effects: [{EffectId, EffectDuration}]`, vide
  l'effet et joue `entity.mooshroom.suspicious_milk` (au lieu de
  `mushroom_stew` + `entity.mooshroom.milk`).
- **Tonte manuelle étendue** (`try_shear_nearest_sheep`, `Shearable`) :
  cisailles sur mooshroom adulte → son `entity.mooshroom.shear` (PLAYERS),
  conversion en `Cow` (variante et effet effacés), 5 champignons rouge/brun à
  `y + bbHeight` (`new ItemEntity`, sans délai de ramassage), `GameEvent.SHEAR`,
  durabilité −1 ; bébé → `PASS`. Cisailles sur golem de neige avec citrouille
  → `snow_golem_pumpkin = Some(false)`, `carved_pumpkin` lâchée à `y + 1.7`
  (`spawnAtLocation(…, 1.7F)`), son `entity.snow_golem.shear` (PLAYERS),
  `GameEvent.SHEAR`, durabilité −1 ; sans citrouille → `PASS`. Le distributeur
  efface aussi l'effet mémorisé lors de la tonte d'une mooshroom.
- **Persistance** : `EffectId`/`EffectDuration` lus et réécrits en NBT Java
  (`apply_variant_nbt`/`write_variant_tags`, id inconnu ignoré) et dans les
  sauvegardes natives (`SavedMobVariants::mooshroom_effect_id`/
  `mooshroom_effect_duration`).
- **Tests** : `fleurs_mooshroom_brune_ragoût_suspect_et_tonte_etendue`
  (coquelicot → effet 16/100 ticks + 4 `EFFECT`, seconde fleur → 2 `SMOKE`
  sans consommation, bol → `suspicious_stew` avec `Effects`, mooshroom rouge
  `PASS`, tonte → vache + 5 champignons bruns à `y + 1,4` sans délai, bébé
  `PASS`, golem de neige → citrouille à `y + 1,7` puis `PASS`),
  `variantes_numeriques_et_templates` étendu (aller-retour NBT
  `EffectId`/`EffectDuration`, retrait à l'effet vidé, id inconnu ignoré) ;
  suites `world::java_entity::tests` (53), `saves::tests` (57),
  `dispenser_shears_mooshroom_and_snow_golem_via_app`, `traite_vache_mooshroom_et_bol`
  et `cisailles_tondent_mouton_adulte` vertes.


### Joueur : mort fidèle (chute de l'inventaire, malédiction de disparition, orbes d'XP)
- **Chute de l'inventaire** (`app/mod.rs`, `app/containers.rs`) :
  `App::check_player_death` reproduit `ServerPlayer.die` →
  `Player.dropEquipment` → `Inventory.dropAll()` hors `keepInventory` et hors
  spectateur. Chaque pile non vide est retirée de son slot (métadonnées
  comprises) et lâchée au sol via `App::drop_item_stack_on_death`
  (`Player.drop(stack, true, false)` : position `eyeY − 0.3`, vélocité
  aléatoire `(-sin(angle)·f, 0.2, cos(angle)·f)` avec `f = rand × 0.5`,
  `pickupDelay` 40 ticks, `ItemMeta` conservée). Avec `keepInventory` ou en
  spectateur, l'inventaire et l'XP sont conservés.
- **Malédiction de disparition** : `destroyVanishingCursedItems` retire sans
  les lâcher les piles dont `ItemMeta` porte `vanishing_curse` (niveau > 0).
- **XP de mort** : `Player.getExperienceReward` (`min(niveau × 7, 100)`) est
  dispersé en orbes (`ExperienceOrb.award`) sauf si un catalyseur sculk les a
  consommés (résultat `experience_consumed` de `GameEvent.EntityDie` exploité),
  puis `XpLevel`/`XpP`/`XpTotal` sont remis à zéro ; l'holobar revient à 0.
- **Tests** : `mort_joueur_lache_inventaire_detruit_vanishing_et_rend_xp`
  (3 piles lâchées dont 64 pierres + 3 diamants + bouclier, bottes maudites
  détruites, 49 orbes d'XP pour 7 niveaux, `pickupDelay` 40, cas
  `keepInventory` sans drop ni perte d'XP) ; suites `app::tests` (6) et
  `world::game_event` (5) vertes, `cargo check --bin minecraft_rs --profile test`.


### Moteur : pré-filtre de palette des random ticks accéléré (parcours unique + scratch réutilisés)
- **Pré-filtre par palette** (`world/chunk.rs`, `world/block/crops.rs`,
  `world/tick.rs`) : `Chunk::contains_any_block_sorted` parcourt la palette
  **une seule fois** avec une recherche binaire par entrée, au lieu de
  rescanner toute la palette pour chaque bloc candidat
  (`candidates.iter().any(contains_block)`). Les listes de candidats
  (`random_tick_candidate_blocks`, `crop_blocks`) sont triées pour cela et
  `contains_block` reste inchangé pour la compatibilité.
- **Scratch réutilisés** (`World::random_tick_pass`) : les vecteurs
  `world_ticks` et `in_place_changes` sont réutilisés d'un chunk à l'autre
  (plus d'allocation par chunk et par tick).
- **Tests / mesure** : `pre_filtre_palette_random_ticks_equivalents_et_plus_rapide`
  vérifie l'équivalence exacte des verdicts (candidats complets, cultures,
  liste vide, chunk sans candidat puis avec blé variante) et mesure le
  micro-bench reproductible (10 000 itérations, chunk 24 états, 55 candidats) :
  ancien 6,74 ms → nouveau 1,14 ms (≈ ×5,9). Suites `world::tick::tests`
  (19) et `world::chunk::tests` (11) vertes.


### Farmland et chemin de terre : survie sous un bloc solide (`FarmBlock`/`DirtPathBlock`)
- **`canSurvive` fidèle** (`world/block/environment.rs`) : calcul
  `BlockState.isSolid` / `legacySolid` de Vanilla à partir des boîtes de
  collision de l'état (`(x+y+z)/3 >= 35/48` ou hauteur `≥ 1`), en autorisant
  explicitement les barrières (`*_fence_gate`) et `moving_piston` comme
  `FarmBlock`/`DirtPathBlock.canSurvive`.
- **`updateShape`** (`block::block_neighbor_update`) : quand un bloc solide est
  posé au-dessus d'un `farmland` ou `dirt_path`, un tick de bloc à 1 tick est
  planifié (`scheduleTick(pos, this, 1)`).
- **`tick`** (`block::scheduled_tick` → `environment::scheduled_tick`) :
  `farmland` sans support redevient `dirt` (`FarmBlock.tick`), `dirt_path`
  redevient `dirt` (`DirtPathBlock.tick` → `FarmBlock.turnToDirt`) ; un
  `farmland` dont le support est revenu avant le tick survit. `turn_to_dirt`
  convertit désormais aussi `dirt_path`.
- **Tests** : `farmland_et_dirt_path_retournent_en_terre_sous_un_bloc_solide`
  (pierre au-dessus → conservation avant tick puis terre, `oak_fence_gate` et
  couche de neige laissent survivre) ; suite `world::block::environment` verte.


### Commandes et fonctions : `/return`, `/debug start|stop` et contexte d'appel
- **Contexte d'appel des fonctions** (`world/data_pack.rs`, `world/command_block.rs`,
  `world/tick.rs`, `app/frame.rs`) : chaque fonction planifiée porte un
  identifiant d'appel de haut niveau (`call`) et une profondeur (`depth`, +1
  par `/function` imbriqué) transmis dans `PendingCommand` ; `/function`
  imbriqué réutilise l'appel courant. `DataPackRegistry::take_tick_commands_ctx`
  expose ce contexte (l'ancien `take_tick_commands` reste compatible) et
  `abort_function(call, depth)`/`World::abort_function` retirent les lignes en
  attente de l'appel à profondeur ≥ cible, comme
  `ServerFunctionManager.ExecutionContext.abortCurrentDepth`.
- **`/return <valeur>`** (`command/commands.rs`, `ReturnCommand`) : renvoie la
  valeur comme compteur d'exécution ; dans une fonction, abandonne la suite de
  cette fonction et de ses appels imbriqués sans toucher aux autres appels ni
  à l'appelant (y compris dans le lot de commandes déjà retiré du monde).
  Écart documenté : les fonctions étant dépliées au tick suivant, la valeur de
  retour n'est pas encore le résultat immédiat du `/function` appelant.
- **`/debug start` / `/debug stop`** (`DebugCommand`) : profileur de ticks réel
  (instant de départ + compteur `World::ticks.now()`), messages Vanilla
  (`commands.debug.started`/`alreadyRunning`/`notRunning`/`stopped` avec durée
  `%.2f`, ticks écoulés, ticks/seconde) et codes de retour Vanilla. Écart
  documenté : `/debug function` (trace synchrone vers `debug/debug-trace-*.txt`)
  reste non porté.
- **Tests** : `return_hors_fonction_renvoie_la_valeur_sans_abandon`,
  `return_dans_une_fonction_abandonne_la_suite_et_preserve_les_autres_appels`,
  `return_imbrique_abandonne_la_profondeur_courante_seulement`,
  `debug_start_stop_profile_les_ticks_reels`,
  `return_abort_ne_touche_que_l_appel_et_la_profondeur_cibles` ; suites
  `world::data_pack` (8), `command::commands::tests` ciblés et
  `schedule_fonction_differee_append_replace_clear_et_tags` vertes.

### Gameplay et butin : `Player.getLuck()` (attribut + effets Luck/Unluck) consommé
- **Effets Luck/Unluck traités** (`entity/effect.rs`) : `MobEffects.LUCK` /
  `UNLUCK` (`AttributeModifier.Operation.ADDITION` `+1` / `−1` par niveau,
  amplificateur compris) via `luck_modifier`, additionnés aux effets actifs
  comme Vanilla.
- **`App::player_luck()`** (`app/mod.rs`) : `Player.getLuck()` =
  `(float) getAttributeValue(Attributes.LUCK)` ; la valeur de l'attribut
  `generic.luck` inclut désormais les modificateurs Luck/Unluck dans
  `player_attribute_value` (visible aussi par `/attribute … luck get`).
- **Pêche** (`world/fishing.rs`, `app/mobs.rs`) : `FishingState` porte
  `player_luck` (synchronisée chaque tick depuis `Player.getLuck()`) et
  `total_luck() = Luck of the Sea + Player.getLuck()` sans plafond.
  Catégories et table de butin utilisent la chance flottante exacte
  `floor(weight + quality × luck)` (`category_weights_with_luck`,
  `roll_category_with_luck`, `roll_loot_drops_with_luck`), comme
  `FishingHook.retrieve` (`withLuck((float)this.luck + player.getLuck())`).
- **Conteneurs et blocs suspects** : `unpack_loot_with_luck(luck, rng)` sur
  coffre, tonneau, boîte de shulker, distributeur et wagonnet-coffre (les
  ouvertures par le joueur transmettent `player_luck()`, les tirages sans
  joueur gardent 0) ; `BrushItem` transmet la chance du joueur à
  `brush_world` (`BrushableBlockEntity.unpackLootTable(player)`).
- **`bonus_rolls` des tables de butin** (`minecraft_data/loot.rs`) :
  `rolls + floor(bonus_rolls.getFloat × luck)` comme
  `LootPool.addRandomItems` (toutes les tables Vanilla 1.20.1 livrées portent
  `0.0` ; le terme agit sur les datapacks).
- **Tests** : `luck_et_unluck_modifient_attribut_luck`,
  `player_luck_attribut_et_effets`,
  `chance_du_joueur_ajoutee_au_luck_of_the_sea`,
  `bonus_rolls_depend_de_la_chance` ; suites `world::fishing` (17),
  `entity::effect` (23), `minecraft_data::loot` (15), `world::vehicle` (18),
  `app::tests` (5) et tests ciblés des conteneurs/pinceau verts.

### Moteur : échantillonnage des cartes accéléré (verrou unique par cellule, table de couleurs)
- **Cellule `i×i` sous un seul verrou** (`world/map.rs`) : `sample_cell`
  verrouille le chunk une fois par cellule (`i = 1..16`, alignée donc dans un
  seul chunk), calcule la section haute et l'état `bedrock` une fois, puis
  échantillonne les colonnes via `sample_column_in_chunk` sur le chunk déjà
  verrouillé. `counts`/`order` du multiset `MapColor` passent sur tableaux
  fixes 64 au lieu d'un `Vec` par cellule.
- **Table `(base, latérale)` indexée par id de bloc** (`map_color_of_state`) :
  plus de `block_name` + HashMap de noms par bloc lu ; repli documenté si le
  registre n'est pas encore chargé. Résultats strictement identiques
  (`sample_cell_equivaut_aux_colonnes_element_par_element`, cellules 1/2/4/8).
- **Mesure reproductible** (`bench_carte_echantillonnage_16x16`, `#[ignore]`,
  même machine) : 200 échantillonnages d'une cellule 16×16 d'un chunk de
  terrain : ancien chemin par colonne ~10,4 ms → 4,9 ms (≈ ×2,1 ; ×1,5 pour
  la seule partie verrou/chunk une fois avec la table de couleurs déjà
  chaude). Suite `world::map::tests` (25 tests + bench ignoré) verte.


### Attributs joueur : `ATTACK_DAMAGE` et `ATTACK_SPEED` consommés en combat
- **Calculs centralisés** (`app/mod.rs`) : `App::player_attack_damage()`
  (attribut `ATTACK_DAMAGE` — base + modificateurs `/attribute`, Force/
  Faiblesse — plus le bonus de l'arme tenue au-dessus de la base nue) et
  `App::player_attack_speed()` (attribut `ATTACK_SPEED` + modificateur d'arme
  au-dessus de 4,0, puis multiplicateur d'effets existant). Sans
  `/attribute`, les valeurs restent strictement identiques aux anciennes
  (`held_attack_damage + effets`, `held_attack_speed × multiplicateur`).
- **Câblage** : mêlée des mobs et des véhicules (`app/gameplay.rs`), recharge
  de l'attaque à la main (`tick_hand_heights`) et indicateur d'attaque du HUD
  (`app/gui.rs`). Écart restant documenté : `LUCK` n'est pas encore transmis
  aux contextes de butin/pêche.
- **Tests** : `attributs_attack_damage_et_attack_speed_consommes` (défauts,
  base, modificateur permanent, dégâts réels en mêlée, recharge accélérée) ;
  `degats_d_attaque_par_item`, `attribute` (11), `app::gui` (8) verts.


### Cartes et bannières : marqueurs de bannière fidèles (`MapItem.useOn`, `checkBanners`)
- **Nom personnalisé des bannières** (`world/block_entity/banner.rs`,
  `world/block_entity/structure.rs`, `app/java_import.rs`) : `BannerState`
  porte `custom_name` (posé depuis `ItemMeta.custom_name`, rendu par
  `item_meta()`, persisté en JSON natif `custom_name` et en NBT Java
  `CustomName` en composant texte, relu à l'import Java). Écart résiduel :
  le style riche d'un composant `CustomName` est réduit au texte brut comme
  les autres noms de block entities.
- **`MapBanner.fromWorld`** (`world/map.rs`) : lit le block entity bannière du
  registre (couleur de base `DyeColor`, nom personnalisé en composant JSON) ;
  `toggle_banner`/chargement NBT transmettent désormais le nom à la décoration
  (`add_decoration_named`), comme `MapItemSavedData.addDecoration(..., name)`.
- **`checkBanners` dans `MapItem.update`** (`world/map.rs`) : chaque colonne
  de bloc échantillonnée (hors Nether, chunk chargé) relit la bannière réelle
  (`check_banners_at_world`) et retire le marqueur + sa décoration si elle a
  changé (couleur/nom) ou disparu.
- **Clic droit carte remplie sur bannière** (`app/gameplay.rs::use_block`) :
  `MapItem.useOn` bascule le marqueur (`toggle_banner`) sans consommer la
  carte ni émettre de statistique `ITEM_USED`, comme Vanilla.
- **Tests** : `banniere_monde_marqueur_nom_et_controle_update`,
  `carte_remplie_sur_banniere_bascule_le_marqueur`, plus
  `block_entity::banner` (3), `world::map::tests` (24) et
  `app::java_import::tests` (48) verts.


### Moteur : tick des block entities sans clonage global (registre versionné)
- **Registre versionné** (`world/block_entity/mod.rs`) : `Registry` interne
  (`entries` + `versions` par position + époque monotone) ; `insert`, `remove`,
  `get_mut` et `clear` incrémentent la version de la position. Le tick
  (hors verrou) ne réécrit une entrée que si sa version n'a pas changé entre-
  temps : la concurrence `store`/`take` (fermeture de fenêtre, tests) reste
  protégée sans comparer des copies complètes.
- **Copie ciblée hors verrou** : `tick_filtered` ne clone plus tout le registre
  deux fois par tick. Seules sont copiées (une fois) les entités ayant un vrai
  tick serveur (`Chest`, `Hopper`, `Furnace`, `Barrel`, `Spawner`, `Campfire`,
  `Dispenser`/`Dropper`, `Beacon`, `ShulkerBox`, `Jukebox`, `Bell`) et, si un
  hopper tick, les conteneurs voisins qu'il peut lire/modifier. Les panneaux,
  bannières, crânes, blocs structure, sculptés et tables sans `serverTick`
  ne sont plus clonés ni réécrits.
- **Mesure reproductible** (`bench_tick_registre_signes`, `#[ignore]`, même
  machine) : 2 000 panneaux + 40 coffres, `tick_all` × 100 →
  **2,86 ms/tick → 0,02 ms/tick** (≈ ×140) ; test de non-régression
  `tick_all_preserve_les_panneaux_et_transfert_hopper` (panneau/sculpté
  conservés, hopper → coffre), suite `world::block_entity` (332 tests) verte.

### Commandes et entités : `/attribute` et attributs d'entité
- **Attributs d'entité** (`entity/attributes.rs`) : portage de `Attributes.java`,
  `AttributeModifier.java`, `AttributeInstance.java` et `AttributeMap.java` —
  13 attributs du registre 1.20.1, bornes `RangedAttribute`, opérations
  `ADDITION`/`MULTIPLY_BASE`/`MULTIPLY_TOTAL`, calcul exact, `sanitizeValue`,
  modificateurs permanents, NBT `Name`/`Base`/`Modifiers` et chargement filtré
  sur les attributs fournis par l'espèce (`DefaultAttributes`). Table des
  attributs par espèce (santé, vitesse, portée, dégâts, recul, armure,
  renforcement zombie, saut équin ; Slime/MagmaCube/Phantom par taille, bébés
  Hoglin/Zoglin, lapin tueur).
- **Intégration gameplay** : `Mob::max_health`, `movement_speed`,
  `follow_range` et `flying_speed` consultent l'attribut (modifié par
  `/attribute`), avec effets Speed/Slowness, Force/Faiblesse et Health Boost
  toujours appliqués ; joueur : `MAX_HEALTH` pilote `PlayerHealth.max_health`
  (base + Health Boost, bornage des PV), `MOVEMENT_SPEED` multiplie la vitesse
  de déplacement, `ARMOR`/`ARMOR_TOUGHNESS` s'ajoutent à l'équipement dans le
  contexte de dégâts et `get` inclut armure/robustesse/effets. Les remplacements
  de `follow_range` dans l'IA des mobs utilisent la valeur effective.
- **Commande `/attribute`** (`command/commands.rs`, `command/types.rs`) :
  `get [scale]`, `base set|get`, `modifier add <uuid> <name> <value>
  add|multiply|multiply_base`, `modifier remove`, `value get <uuid> [scale]` ;
  arguments `ResourceArgument<Attribute>` et `UuidArgument` (erreur
  `argument.uuid.invalid`, suggestions des 13 attributs), messages et
  compteurs `(int)(valeur × échelle)` Vanilla, refus des entités non vivantes
  (`commands.attribute.failed.entity`) et des attributs absents.
- **Persistance** : `SavedMob.attributes_nbt` / `PlayerSave.attributes_nbt`
  (NBT hexadécimal, rétrocompatibilité des anciennes sauvegardes), NBT Java
  `Attributes` des mobs relu par `apply_variant_nbt` (import, `/summon NBT`) et
  réécrit par `mob_entity_nbt` ; import `Attributes` du joueur Java.
  Écarts documentés : attributs du joueur non réécrits à l'export Java
  (NBT brut conservé), `attack_speed`/`luck`/`attack_damage` du joueur non
  consommés par la boucle d'attaque/pêche, modificateurs transitoires
  d'équipement/effets absents de la carte, bonus aléatoires de spawn du zombie
  et états dynamiques d'espèce (Shulker couvert, armure de cheval) non
  matérialisés en modificateurs.
- **Tests** : `entity::attributes` (6), `attribute_command_tests` (4 :
  joueur, mob/effets/attribut absent, suggestions/entités non vivantes,
  persistance native + Java), suites `command::` (164), `entity::mob::tests`
  (217), `entity::health` (41), `saves::tests` (57), `java_entity` (55) vertes.

### Moteur : météo ancrée sur le monde chargé, réactive aux éditions et formes d'état
- **Hauteur `MOTION_BLOCKING` réelle** (`render/weather.rs`) : les colonnes de
  pluie/neige utilisent d'abord `motion_blocking_height` du `World` chargé
  (blocs posés/détruits compris, collision et fluides évalués par **état** via
  `collision_boxes_for_state` ré-exporté), avec repli documenté sur la hauteur
  worldgen pour les chunks non chargés puis `camY ± 10`. La géométrie est
  reconstruite quand `World::edit_revision_value` change (nouvelle API) en plus
  du déplacement caméra : une édition sous la pluie déplace la colonne à la
  frame suivante. Le monde est verrouillé une seule fois par reconstruction
  (hauteur + lumière + compteur) au lieu d'un verrou par colonne.
- **Éclaboussures fidèles** (`splash_surface`) : la surface de pluie utilise la
  forme de l'**état** (`VoxelShape.max(Axis.Y, d0, d1)`) au lieu de la forme du
  bloc : dalles/escaliers ont leur hauteur réelle (écart supprimé).
- **Tests** : `hauteur_pluie_suit_le_monde_charge_et_ses_editions`,
  `eclaboussure_hauteur_de_dalle_par_etat` ; suite `render::weather` verte
  (20 passés).

### Entités : Illusioner (sorts miroir/cécité, arc) et Vindicator « Johnny »
- **Illusioner** (`entity/mob.rs`, `entity/ai/{mod,tables,behaviors,targeting}.rs`) :
  arc en main au spawn (`finalizeSpawn`) ; `RangedBowAttackGoal(0.5, 20, 15)`
  porté par `Mob::ranged_attack_tick` avec les paramètres propres à l'espèce
  (20 ticks d'armement + 20 d'intervalle, son `entity.skeleton.shoot`),
  `FOLLOW_RANGE` 18 et `LookAtPlayer` 1.0 ; automate `SpellcasterIllager`
  dédié (`Mob::tick_illusioner`) : miroir (priorité 4, 20 ticks de sort,
  Invisibilité 1200 ticks, cooldown 340, seulement sans Invisibilité active),
  cécité (priorité 5, 20 ticks, 400 ticks sur le joueur en difficulté Hard
  uniquement et une fois par cible, cooldown 180), sons
  `entity.illusioner.prepare_mirror`/`prepare_blindness`/`cast_spell`, particules
  `ENTITY_EFFECT` couleur du sort, gel du mob et regard sur la cible pendant
  l'incantation, pose de bras `SPELLCASTING`. Écarts documentés : les 4
  illusions client (`clientSideIllusionOffsets`), particules `CLOUD` et son
  `mirror_move` ne sont pas rendus.
- **Vindicator** (`entity/mob.rs`, `entity/ai/targeting.rs`, `saves.rs`,
  `world/java_entity.rs`) : hache en fer au spawn ; `is_johnny` (`Johnny`
  NBT) activé définitivement par le nom personnalisé « Johnny »
  (`set_custom_name`), cible `VindicatorJohnnyAttackGoal` priorité 4 via
  `NearestSpec::johnny_only` (toute entité vivante non alliée, `randomInterval`
  0, `mustSee`/`mustReach`), persistance native (`SavedMob::is_johnny`) et
  aller-retour Java `Johnny`. `SpellTicks` de `SpellcasterIllager` est
  désormais lu/écrit en NBT (Evoker et Illusioner). Écart documenté : les
  bonus de raid (`applyRaidBuffs`, Éclat selon `enchantOdds`) restent à câbler.
- **Tests** : `illusioner_miroir_invisibilite_et_pose_de_sort`,
  `illusioner_cecite_en_hard_une_fois_par_cible`,
  `illusioner_arc_cadence_20_ticks`, `vindicator_hache_fer_et_johnny_cible_tout`,
  `vindicator_johnny_et_spell_ticks_roundtrip`,
  `vindicator_johnny_roundtrip_natif` ; suites illagers/évocateur/squelette/
  sorcière/illager vertes.

### Rendu : lissage des ailes d'élytre du joueur (`elytraRotX/Y/Z`)
- **Rendu joueur** (`render/models.rs`, `app/frame.rs`) : la 3ᵉ personne passe
  par `player_extra_layers_smoothed` / `player_elytra_layer_smoothed` avec
  l'état persistant `App::player_elytra_rot`, appliquant exactement
  `elytraRot += (cible − courant) × 0,1` par frame comme
  `AbstractClientPlayer` 1.20.1; l'état est remis à zéro au chargement d'un
  monde et à la réapparition (`session.rs`/`respawn_player`). L'aperçu
  d'inventaire et les appels existants gardent la cible non lissée.
- **Tests** : `elytre_joueur_lisse_entre_les_frames` (premier pas 10 %,
  convergence, absence de couche sans élytre) ; suites
  `render::models::cape_elytra_tests` et `render::entity::models::elytra`.

### Entités : noms personnalisés des armor stands et `/summon armor_stand`
- **NBT et import/export** (`world/java_entity.rs`) : `armor_stand_from_java` lit
  `CustomName` (composant JSON → texte brut, `Entity.readAdditionalSaveData`) et
  `armor_stand_nbt` réécrit `CustomName` s'il diffère du NBT importé (même
  préservation que `mob_entity_nbt`), au lieu de laisser le nom ignoré.
- **Sauvegarde native** (`saves.rs`, `SavedArmorStand`) : champ
  `custom_name` rétrocompatible (`skip_serializing_if`) aller-retour JSON.
- **Commande** (`command/commands.rs`) : `/summon [minecraft:]armor_stand
  [<pos>] [<nbt>]` crée un `ArmorStand` via `armor_stand_from_java` (position
  de commande, `Rotation`/`Motion`/`Pose`/équipement/flags/`CustomName`, UUID
  v4 aléatoire si absent), bornes `Level.isInSpawnableBounds` et message
  `Summoned new Armor Stand` ; les entités non-mobs restent refusées hors ce
  type et `item`. Écart documenté : sélecteurs `@e[type=armor_stand]` et
  `/execute summon armor_stand` ne sont pas encore branchés.
- **Tests** : `summon_armor_stand_avec_nbt_et_nom`,
  `armor_stand_nbt_round_trip` (nom), `armor_stand_sauvegarde_native` (nom) ;
  suites `command::commands::tests::summon`, `saves::tests::armor_stand`,
  `world::java_entity::tests::armor_stand` et `entity::armor_stand` vertes.

### Moteur : LOD lointain teinté par biome, canopée et couches de neige
- **Teinte de biome** (`world/lod.rs`, `render/lod_render.rs`) : les colonnes
  LOD chargées appliquent la teinte Vanilla `BlockColors`/`BiomeColors`
  (`ChunkBiomeTints::face_tint`) aux surfaces teintées (dessus d'herbe,
  feuilles/lianes, eau/lave, nénuphar) au lieu de la seule couleur de carte ;
  les cellules lointaines générées par `build_worldgen_column_lod` prennent
  la couleur d'eau et d'herbe du biome (`Biome.getWaterColor`/`getGrassColor`),
  avec repli documenté sur la couleur de carte sans graine/colormap. Nouvelle
  API `build_column_lod_with_seed` / `build_column_lod_for_dimension_seed` ;
  `World::build_lod_column` transmet la graine du générateur.
- **Canopée et neige** (`world/lod.rs`) : la surface échantillonnée retient
  désormais les feuilles/lianes (forêts visibles de loin au lieu de l'herbe du
  sol) et la couche de neige (`layers / 8`, poudreuse pleine, non teintée) en
  plus des blocs opaques et des fluides ; plantes, vitres et clôtures restent
  ignorées. Écarts documentés : teinte pleine sans luminance de texture,
  structure/canopée non simulées dans le worldgen lointain.
- **Tests** : `teinte_biome_canopee_et_couche_de_neige_lod`,
  `worldgen_lod_lointain_et_palette_biome` (attendu teinté + repli sans biome) ;
  suites `world::lod` et `world::lod_worker` vertes.

### Scoreboard : critères dynamiques, morts, kills et score de l'écran de mort
- **Critères Vanilla** (`world/scoreboard.rs`) : `Scoreboard::on_player_death`
  incrémente tous les objectifs `deathCount` (`ServerPlayer.die`) ;
  `Scoreboard::on_kill` incrémente `totalKillCount` du tueur,
  `playerKillCount` si la victime est un joueur, `teamkill.<couleur>` du
  tueur (couleur de l'équipe de la victime) et `killedByTeam.<couleur>` de
  la victime (couleur de l'équipe du tueur), en ignorant les équipes sans
  couleur (`RESET`), comme `awardKillScore`/`handleTeamKill`.
  `set_criteria_value` reproduit `updateScoreForCriteria`.
- **Valeurs vivantes** (`ScoreboardCriteriaTracker`,
  `PlayerCriteriaValues`) : suivi des `lastRecorded*` de `ServerPlayer.doTick`
  (santé + absorption avec `Mth.ceil`, faim, air, armure, XP totale,
  niveau) ; `App::update_scoreboard_criteria` est appelé chaque tick de jeu
  après le tick du joueur, et le suivi est remis à zéro au chargement d'un
  monde et à la réapparition (`respawn_player`).
- **Branchement mort/kill** (`app/mod.rs`, `app/mobs.rs`,
  `app/gameplay.rs`, `app/session.rs`) : `check_player_death` compte une
  mort (une seule fois, garde idempotente) ; la mort d'un mob tué par le
  joueur crédite `on_kill` (hors creeper qui explose, retiré sans `die()`).
- **Écran de mort** (`app/frame.rs`, `death.rs`) : la ligne `Score: N` est
  désormais toujours dessinée comme `DeathScreen.render` (la source est
  l'XP totale du joueur en attendant `Player.Score` distinct) ; la cause de
  mort reste non modélisée (documenté dans `death.rs`).
- **Tests** : `criteres_dynamiques_mort_et_kills`,
  `suivi_criteres_lecture_seule_et_changements`,
  `criteres_scoreboard_mort_et_valeurs_vivantes`,
  `score_toujours_dessine` ; suites `world::scoreboard`, `app::tests`,
  `death` et `app::mobs` vertes (le test villageois
  `villageois_ramassage_et_trade_with_villager_dans_update_mobs`, instable
  en suite complète, repasse seul).

### Moteur : annulation coopérative des tâches LOD en cours de calcul
- **Hauteurs worldgen annulables** (`world/gen/chunk_gen.rs`) :
  `column_base_heights_batched_cancelled` consulte un prédicat
  d'annulation entre les colonnes et les tranches verticales et renvoie
  `None` dès qu'il est levé ; `column_base_heights_batched` délègue avec un
  prédicat toujours faux (résultat identique bit à bit, vérifié par les
  tests existants).
- **Colonnes LOD lointaines** (`world/lod.rs`) :
  `build_worldgen_column_lod_cancelled` vérifie l'annulation avant/pendant
  l'échantillonnage (hauteurs batchées ou ponctuelles, points de biome) et
  avant le maillage ; `build_worldgen_column_lod` garde son API et délègue.
- **Pool de workers** (`world/lod_worker.rs`) : chaque tâche en cours porte
  un jeton `AtomicBool` enregistré dans l'état partagé ; `cancel_running`
  lève le jeton des tâches devenues obsolètes (compteur
  `cancelled_running`, `running()` exposé pour les tests), le worker
  s'arrête au point de contrôle suivant et libère sa place normalement.
  `queue` reste priorisée/FIFO, `Drop` joint toujours les workers.
- **Rendu LOD** (`render/lod_render.rs`) : `cancel_running` est appelé avec
  le même prédicat que `cancel_queued` à chaque frame ; les résultats
  annulés restent filtrés par `matches`/`pending_distant`.
- **Tests** : `worldgen_lod_annulation_cooperative` (jeton levé avant,
  annulation en cours, parité bit à bit stride 1/8/16),
  `annulation_cooperative_des_taches_en_cours` (jeton d'une tâche en cours,
  non-recomptage, tâche non annulée inchangée) ; suites `world::lod` et
  `lod_worker` vertes (17 passés + 3 ignorés).
### IA : argenté (réveil des amis, fusion dans la pierre infestée) et cabrage aléatoire des équidés
- **Blocs infestés** (`world/block/infested.rs`) : correspondance fidèle
  `InfestedBlock` hôte ↔ infesté pour les 7 couples Vanilla (stone,
  cobblestone, stone_bricks, mossy/cracked/chiseled_stone_bricks, deepslate
  avec propriété `axis` conservée) : `is_compatible_host_block`,
  `is_infested_state`, `infested_state_by_host`, `host_state_by_infested`.
- **Argenté** (`entity/mob.rs`, `entity/ai/{mod,tables}.rs`) :
  `Goal::SilverfishWakeFriends` (priorité 3, aucun drapeau) — `Mob::hurt`
  arme `silverfish_look_for_friends = adjustedTickDelay(20) = 10` sur blessure
  par entité (joueur/projectile/créature), le tick décrémente puis scanne la
  boîte ±10×±5×±10 dans l'ordre Java exact (`0,1,-1,2,-2,3,-3,4,-4,5,-5`)
  et casse (`mobGriefing`) ou remet l'hôte sinon, en s'arrêtant sur
  `nextBoolean()` ; `Goal::SilverfishMerge` (priorité 5, MOVE, RandomStroll
  1.0 intervalle 10) — sans cible ni navigation, tirage 1/`reducedTickDelay(10)`
  d'une direction (`Direction.getRandom`, ordre DOWN/UP/NORTH/SOUTH/WEST/EAST),
  fusion immédiate dans `start` (bloc hôte → infesté, `discard()`), sinon
  errance à vitesse 1.0 (`run_wander_at`). Écarts documentés : pas de particule
  `spawnAnim`/événement de niveau 2001, table de butin infestée sans Silk Touch
  donc aucun butin lors de la casse par le réveil.
- **Équidés** (`entity/mob.rs`, `entity/ai/{mod,tables}.rs`) : `Goal::RandomStand`
  (priorité 9 pour Horse/Donkey/Mule/SkeletonHorse/ZombieHorse,
  `requires_update_every_tick`, aucun drapeau ; absent du lama/chameau comme
  Vanilla `canPerformRearing()`) : `nextStand` initialisé à −400
  (`getAmbientStandInterval`), incrément par `canUse`, tirage
  `nextInt(1000) < nextStand` puis reset, `!isImmobile()` (mort monté sellé,
  repas, cabré) et `nextInt(10) == 0` ; `start` cabre (`standIfPossible`) et
  pousse le son d'ambiance par espèce (`entity.horse/donkey/mule/zombie_horse/
  skeleton_horse(.ambient_water)/llama/camel.ambient`), `canContinueToUse`
  faux. Écart documenté : `ai.riding` tient le rôle de `isVehicle` (le joueur
  monté suspend l'IA côté app).
- **API** : `Mob::goal_start` prend `&mut World` (la fusion modifie le bloc) ;
  tests et appel `MobGoalRuntime::start` adaptés.
- **Tests** : `silverfish_reveille_les_amis_et_fusionne_dans_la_pierre`,
  `cheval_cabrage_aleatoire_et_son_ambiance`,
  `correspondance_hote_infeste_et_proprietes` ; suites `silverfish`,
  `cheval_cabrage`, `infeste` et `entity::ai::` vertes.

### Moteur : file LOD lointaine priorisée, annulation et éviction des tâches obsolètes
- **File priorisée** (`world/lod_worker.rs`) : `LodJob::priority` (plus petit =
  plus urgent, ex æquo FIFO par numéro de séquence) ; les workers prennent la
  meilleure tâche de la file au lieu d'un canal FIFO. `SubmitOutcome`
  (`Accepted`/`Replaced`/`Rejected`) et `DistantLodWorkers::submit_prioritized`
  remplacent la pire tâche **encore en file** par une plus urgente quand le
  plafond de tâches en vol est atteint ; `cancel_queued` retire les tâches
  devenues obsolètes avant calcul ; `reprioritize_queued` recalcule les
  priorités quand le centre change ; compteurs `cancelled`/`evicted`/`queued`.
  File `Vec<QueuedJob>` avec `Condvar` (capacité bornée par l'appelant) ;
  `Drop` ferme la file et réveille les workers.
- **Rendu LOD** (`render/lod_render.rs`) : priorité de Chebyshev
  `distant_job_priority` (anneau croissant, contrairement à la distance² qui
  inversait coins et côtés) ; à chaque frame, annulation des tâches devenues
  obsolètes (graine/dimension/révision/stride changés, chunk chargé, hors
  rayon), repriorisation si le centre a changé, et soumission avec éviction de
  la pire tâche en attente (`pending_distant` nettoyé des jobs annulés/évincés).
  Les tâches déjà en cours ne sont pas interrompues (écart documenté : pas de
  jeton coopératif dans `build_worldgen_column_lod`).
- **Tests** : `file_prioritaire_fifo_annulation_et_eviction` (ordre, annulation,
  éviction/repriorisation, compteurs), `priorite_chebyshev_par_anneau_croissant`
  (tout l'anneau 5 devant l'anneau 6) ; suites `lod` et `lod_worker` vertes
  (24 passés + 3 ignorés), calcul worker inchangé bit à bit vs synchrone.

### Véhicules : attaque au clic gauche, dégâts/destruction fidèles et secousse de rendu
- **Dégâts des véhicules** (`world/vehicle.rs`) : champs `hurt_time` (10 ticks,
  décrémenté par tick), `hurt_dir` (défaut `1`, inversé à chaque coup),
  `damage` (`+= dégâts × 10`, décroît de 1/tick, destruction si `> 40`) sur
  `Boat` et `Minecart` (`hurt_time`/`hurt_dir`/`damage` lus par
  `render/entity/vehicle.rs` au lieu de zéros) ; `Boat` avance aussi
  `paddle_positions` de π/8 par tick de rame active (comme `Boat.tick`) et le
  rendu consomme `paddle_state`/`paddle_positions`. `Minecart::aabb`
  (`0.98 × 0.7`) et noms d'items de destruction (`BoatKind::chest_item_name`,
  `MinecartKind::drop_item_name` : `MinecartSpawner`/`CommandBlock` →
  `minecart`) ajoutés.
- **Attaque joueur** (`app/gameplay.rs::attack_vehicle_with_item`, branchée
  dans la chaîne du clic gauche après les mobs/armor stands/décorations) :
  sélection par rayon sur les AABB des bateaux/wagonnets (portée 3 / 5 en
  créatif), dégâts `ATTACK_DAMAGE × (0,2 + force² × 0,8)` + Tranchant
  (`MobType.UNDEFINED`, pas de critique sur entité non vivante), recul
  d'enchantement (`push`), sons de coup forts/faibles et exhaustion 0,1.
  Destruction (`damage > 40` ou `instabuild` créatif) : item lâché selon
  `doEntityDrops` hors créatif (bateau/coffre-bateau, wagonnet, variantes
  coffre/entonnoir/fourneau/TNT/spawner/commande), contenu des coffres /
  wagonnets-coffres/entonnoirs lâché, passager éjecté, références d'index
  (monture du joueur, fenêtre de conteneur) recalées. `MinecartTNT.destroy` :
  à vitesse horizontale² ≥ 0,01 hors créatif, la destruction amorce la mèche
  (`primeFuse` puis `nextInt(20) + nextInt(20)` sur l'aléa de l'entité, son
  `entity.tnt.primed`) au lieu de lâcher l'item.
- **Écarts documentés** : le nom personnalisé d'un wagonnet n'est pas recopié
  sur l'item lâché, les métadonnées d'items du conteneur ne passent pas par
  `spawn_drop_at`, et un wagonnet TNT qui explose laisse toujours son entrée
  dans le vecteur (comportement antérieur, hors périmètre).
- **Tests** : `attaque_bateau_et_wagonnet_degats_drops_et_tnt` (bateau main nue
  en 5 coups, bateau-coffre + contenu, TNT à l'arrêt et en mouvement, wagonnet
  coffre, créatif sans drop + éjection), `etat_degrade_et_rames_lus_depuis_le_vehicule` ;
  suites ciblées `world::vehicle` (18), `render::entity::vehicle` (16),
  `app::gameplay::tests` (233) et `app::mobs::tests` (94 + test villageois
  repassé seul, vert) vertes.

### Moteur : LOD lointain du Nether et hauteurs worldgen groupées (×16,1 en stride 1)
- **Nether en LOD lointain** (`world/lod.rs`, `world/lod_worker.rs`) : le
  Nether n'est plus exclu (`None`). Les colonnes lointaines sont désormais
  maillées sous le toit de bedrock (`lod_top_y_exclusive` = `height − 5`,
  règle `bedrock_roof` du `surface_rule`), avec palette netherrack et lave
  sous le niveau de la mer de lave (`sea_level` 32). Les chunks Nether
  **chargés** ignorent aussi le toit de bedrock dans `sample_cell`
  (`build_column_lod_for_dimension`) au lieu de rendre un toit plat ; le
  documentaire de `render/lod_render.rs` et le test worker sont mis à jour.
- **Hauteurs worldgen groupées** (`world/gen/chunk_gen.rs`) :
  `column_base_heights_batched` calcule les hauteurs `WORLD_SURFACE_WG` de
  toute une colonne 16×16 avec un seul `NoiseChunk` (au lieu d'un par point),
  résultat identique bit à bit à `base_height_below` point par point (test
  `hauteurs_batch_identiques_au_ponctuel_et_toit_nether_ignore` sur
  Overworld/End/Nether). La LOD lointaine l'utilise pour `stride ≤ 4` et
  garde le chemin ponctuel au-delà (le batch y est plus lent : ×0,80).
- **Mesure reproductible** (`bench_lod_hauteurs_batch_vs_ponctuel`, ignoré) :
  sur 1 colonne (graine 42, Overworld), ponctuel → batch :
  stride 1 (256 points) **180,611 ms → 11,188 ms (×16,14)** ;
  stride 2 (64 points) **44,784 ms → 6,478 ms (×6,91)** ;
  stride 4 (16 points) **11,221 ms → 5,120 ms (×2,19)** ;
  stride 8 (4 points) **2,790 ms → 3,475 ms (×0,80, chemin ponctuel gardé)**.
- **Écart restant** : la LOD lointaine du Nether reste une coque de surface
  (pas de structures/forteresses, palette netherrack/lave approchée, pas de
  teinte de biome fine).

### Raids : pré-raid de 300 ticks fidèle (`Raid.raidCooldownTicks`) et persistance
- **Raid** (`world/raid.rs`) : remplacement de `next_wave_in` par
  `pre_raid_ticks` (`raidCooldownTicks`, initialisé à `PRE_RAID_TICKS = 300`
  comme le constructeur Vanilla). Nouvelle `Raid::begin()` fidèle (arme le
  raid, pré-raid 300 ticks avant la vague 1) ; `Raid::tick()` décrémente le
  compteur chaque tick, la barre de boss se remplit `(300 − restant) / 300`, et
  la vague n'apparaît que lorsque le compteur tombe à 0 (le tick même, comme
  `shouldSpawnGroup`). Entre deux vagues, la mort du dernier raider remet 300
  ticks. `start()` reste la commodité test/admin à vague immédiate (utilisée par
  les tests existants et `App::start_raid_at`), documentée comme telle.
- **API** : `Raid::pre_raid_ticks`/`set_pre_raid_ticks`,
  `next_wave_ticks`, `is_between_waves` (`Raid.isBetweenWaves`),
  `has_first_wave_spawned` ; `RaidManager::begin_raid_with_difficulty` /
  `begin_from_bad_omen_with_difficulty` renvoient le total de vagues sans
  synthétiser la première.
- **Câblage jeu** (`app/mobs.rs::tick_raids`) : le déclenchement par Bad Omen
  passe par `begin_from_bad_omen_with_difficulty` (événement `Started` immédiat,
  effacement de l'omen, aucune vague avant 300 ticks) ; la vague 1 est ensuite
  instanciée par `tick_all` avec `RaidEvent::Wave`.
- **Sauvegarde** (`saves.rs`) : `SavedRaid.pre_raid_ticks` (optionnel,
  rétrocompatible) persiste le compteur ; `SavedRaid::apply` réinsère le raid
  via `begin_raid_with_difficulty` puis restaure le compteur exact. Écart
  documenté restant : la difficulté n'est pas stockée dans `SavedRaid`
  (restauration en Normal, comportement précédent).
- **Tests** : `pre_raid_delay_300_ticks_and_boss_bar`,
  `manager_begin_delays_first_wave_until_tick_300`,
  `raid_pre_raid_persiste_et_reprend_au_meme_tick`, adaptations de
  `raid_triggers_waves_and_ends_with_hero` et
  `raid_captain_carries_and_drops_ominous_banner` (pré-raid vérifié puis 300
  ticks) ; suites `raid` (35) et `saves::tests` (56) vertes.

### Moteur : tables denses du registre de blocs (mesher ×2,2)
- **Registre de rendu** (`registry.rs`) : `set_registry` construit des tables
  denses indexées par ID de bloc (`DENSE` : drapeaux cube plein/opaque/
  transparent/modèle et teintes par face) ; `is_full_cube`/`is_opaque`/
  `is_transparent`/`has_model`/`is_cutout`/`tint` n'effectuent plus de hachage
  `HashMap` (SipHash) par appel — le mesher consulte ces prédicats des dizaines
  de fois par face visible et la lumière par cellule. Comportement inchangé
  pour tout ID enregistré, repli `false`/teinte blanche sinon.
- **Couche de rendu** (`registry::block_layer`) : table dense
  `Vec<RenderLayer>` au lieu d'un `Mutex<HashMap>` global.
- **Teinte biome** (`world/mesher/biome_color.rs::tint_class`) : table dense
  `Vec<TintClass>` construite une seule fois au lieu d'un `Mutex<HashMap>`
  verrouillé à chaque face candidate (`face_tint`), ce qui sérialisait aussi
  les workers de maillage.
- **Mesure reproductible** (`bench_mesh_column_sections_16`, ignoré) :
  `GreedyMesher::mesh_column_sections` sur 16 colonnes 4×4 déjà générées
  (meilleure de 3 passes), avant **23,09 ms/colonne** (369 ms), après
  **10,37 ms/colonne** (166 ms), gain **×2,23** à nombre de quads identique
  (84 717). Suites `world::mesher` (76 passés + 2 ignorés) et `registry` vertes.

### Biomes : `/fillbiome` et surcharges de biomes par chunk
- **Stockage** (`world/chunk.rs`) : surcharges quart 4×4×4 par chunk
  (`biome_overrides`, vide par défaut, index local `(qy*4+qz)*4+qx`),
  accesseurs locaux/globaux (`biome_override_world`,
  `biome_override_quart_global`, `set_biome_override_local`).
- **Résolution** (`world/world.rs`) : `World::biome_id_at_quart` /
  `biome_id_at` consultent la surcharge du chunk puis le générateur ;
  `worldgen_biome_id_at_quart` reste le biome d'origine (conversion y moteur →
  Vanilla). `biome_id_at_quart` est utilisé par `environment::biome_at`,
  `precipitation_at` (les cellules surchargées court-circuitent le cache),
  `/execute if|unless biome` (y Vanilla corrigé) et les teintes du mesher
  (`ChunkBiomeTints::worldgen_biome` ; cache de colonnes désactivé pour un
  chunk surchargé).
- **Commande** (`/fillbiome <from> <to> <biome> [replace <filtre>]`,
  `FillBiomeCommand`) : coins quantifiés `QuartPos.toBlock`, volume comparé à
  `commandModificationBlockLimit`, chunks chargés exigés, filtre biome exact ou
  tag (`#minecraft:…`), comptage Vanilla des cellules retenues avant écriture,
  retrait de la surcharge quand le biome cible est le biome du générateur,
  sections non vides marquées à re-mailler. Export Anvil : les palettes de
  biomes reflètent les surcharges.
- **Écarts documentés** : les surcharges ne sont pas persistées dans la
  sauvegarde native (`states.json` ne stocke que les états ; un rechargement
  régénère les biomes du générateur) ; `/locate biome` reste sur le worldgen ;
  l'import Java d'un chunk conserve sa palette importée jusqu'à une surcharge ;
  le format binaire exact des réseaux de biomes n'est pas simulé.
- **Tests** : `fillbiome_pose_filtre_et_erreurs` (multi-cellules, filtre par
  biome et tag, comptage 0, chunk non chargé, volume, tag refusé),
  `surcharge_fillbiome_change_la_teinte_du_mesher` ; suites `biome` (78/79
  avant correction du test d'`execute if biome` à la conversion y Vanilla,
  repassé vert), `world::block::environment` (13) et `java_chunk_export` (15)
  vertes.

### Mouton : `Mob.ate()` (laine repoussée, bébé grandi) et `mobGriefing`
- **`Mob::ate()`** (`entity/mob.rs`) : émet `GameEvent.EAT` à la position du
  mob (entendu par les capteurs sculk/wither) ; surcharge `Sheep.ate` :
  retire `Sheared` (`sheep_sheared = Some(false)`) et, pour un bébé, avance
  l'âge de 60 s (`age_up(60, false)`).
- **`EatBlockGoal.tick`** : la destruction de l'herbe haute et la conversion
  herbe → terre sont désormais conditionnées à `mob_griefing` (règle
  `mobGriefing`) ; `mob.ate()` reste appelé dans les deux cas comme Vanilla.
- **Écarts documentés** : `levelEvent(2001)` (son/particules de casse) et
  `GameEvent.EAT` porte un contexte sans entité source (pas d'identité d'entité
  dans `GameEventContext`).
- **Tests** : `mouton_mange_l_herbe` vérifie la repousse de laine,
  `mouton_bebe_mange_sans_mob_griefing` (bloc intact, âge +1200 ticks, laine
  repoussée) ; suite `entity::mob` ciblée verte.

### Moteur : mesher accéléré (état unique par voxel et émission de lumière rapide)
- **Extraction greedy** (`world/mesher/greedy.rs`) : `greedy_2d_slice` lit
  l'état une seule fois par voxel (`ctx.state`), en dérive le bloc
  (`block_of_state`) et le test de fluide (`FluidKind::of_block`) au lieu de
  refaire `ctx.block`, deux `ctx.state`, `fluid_of_state` et
  `should_render_face` (qui relisait la cellule). Nouvelle
  `MeshCtx::should_render_face_for_block` (même règle et même ordre de
  lectures voisines que `should_render_face`, qui délègue).
- **Lumière** (`world/mesher/greedy.rs`, `world/light.rs`) :
  `MeshCtx::light_color` court-circuite les cellules d'air (`state == 0`) sans
  consulter l'émission ; `state_light_emission` ne cherche plus la propriété
  `lit` que pour les quatre états concernés (fourneau/fumoir/haut-fourneau et
  lampe de redstone), au lieu de toute propriété pour chaque cellule.
- **Mesure reproductible** (`bench_mesh_column_sections_16`, ignoré) :
  `GreedyMesher::mesh_column_sections` sur 16 colonnes déjà générées
  (meilleure de 3 passes), avant **26,95 ms/colonne** (431 ms), après
  **22,10 ms/colonne** (354 ms), gain **×1,22** à nombre de quads identique
  (84 717). Suites `world::mesher` (75 passés + 2 ignorés) et
  `world::chunk::light` (15 passés + 1 ignoré) vertes.

### Villageois : `InteractWith`, `SetWalkTargetFromLookTarget` et `JumpOnBed`
- **`InteractWith`** (`entity/villager.rs`) : cibles villageois/chats visibles
  à ≤ 8 blocs (senseur 16 blocs + ligne de vue, `INTERACTION_TARGET`,
  `LOOK_TARGET`, `WALK_TARGET` 0.5 arrêt 2) dans le `RunOne` IDLE
  (adultes/bébés) et le repli PLAY ; l'`EntityTracker` suit la cible et
  `validate_social_interaction_targets` accepte chats et bébés (chat vivant
  tant que chargé, villageois visible comme `TradeWithVillager`).
- **`SetWalkTargetFromLookTarget`** : pose une marche 0.5 arrêt 2 vers
  `LOOK_TARGET` (`VillagerMoveGoal::LookTarget`).
- **`JumpOnBed`** : bébé + lit `HOME` à ≤ 48 blocs (`NearestBedSensor`
  simplifié), 100 ticks pour rejoindre, 3..=6 sauts espacés de 5 ticks,
  `jump_requested` consommé par `run_brain` (transmis à `Mob.ai.jump` même
  sans cible de marche), arrêt après le dernier saut ou sur lit invalide.
- **`RunOne` IDLE/PLAY** : tirage pondéré déterministe avec `behavior_rng`
  dédié (poids Vanilla 2/1/1/1/2/2, `DoNothing(20, 40)` en PLAY et
  `(30, 60)` en IDLE) ; le package WORK garde son ordre fixe documenté.
- **Écarts documentés** : ordre fixe des candidats au lieu du `ShufflingList`
  permuté, `NearestBedSensor` sans cache par lots ni `canReach` A*, `BedJump`
  toujours actif hors IDLE/PLAY arrêté proprement.
- **Tests** : `interact_with_villageois_et_chat` (chat suivi puis effacé,
  bébé vers villageois), `set_walk_target_from_look_target` (pose puis
  arrivée < 2 blocs), `jump_on_bed_bebe_saute_et_sarrete` (démarrage,
  décompte, saut/cooldown, `run_brain`, arrêt) ; suite
  `entity::villager::tests` (62) verte.

### Moteur : cache de chunks locaux pour la lumière incrémentale
- **Lumière incrémentale** (`world/light.rs`) : `LightGrid` mémorise pendant
  une édition (`update_light_on_edit`) les verrous `&Mutex<Chunk>` des chunks
  touchés (entrées positives et négatives), au lieu de refaire un hachage
  SipHash de `World::chunks` à chaque lecture/écriture/filtre du BFS. La table
  `World::chunks` est immuable pendant l'édition : le cache reste valide pour
  toute la durée du `LightGrid` (résultat strictement identique).
- **Mesure** (`bench_incremental_torch_toggle`, ignoré) : 500 allers-retours
  torche au centre d'une région 3×3 déjà éclairée, avant **1,971 ms/aller-retour**
  (985 ms), après **0,981 ms/aller-retour** (490 ms), gain **×2,01**. Suite
  `world::chunk::light::tests` (15 passés + 1 ignoré) verte.

### Moteur : recherche de chemin A* accélérée (caches et table plate)
- **Pathfinding** (`entity/pathfinding.rs`) : `PathAccess` mémorise par
  recherche les états de blocs lus (`World::get_state_world`) et les
  résultats de `floor_node_mode(x, z, from_y)` ; les deux essais de
  `find_path` (200 puis 512 nœuds) partagent ces caches (le monde est
  immuable pendant la recherche). `g`/parent passent de deux
  `HashMap<Node, _>` (SipHash) à une table plate `NodeMap` à adressage
  ouvert. `can_reach_direction` réutilise un `PathAccess` sur ses pas.
  Résultat strictement identique (mêmes voisins, coûts, ordre du tas et
  lissage).
- **Mesure** (`pathfinding_bench`, ignoré) : 200 recherches (mur de 20
  blocs + piliers, 5 requêtes × 40 tours) avant **0,381 ms/recherche**
  (76,28 ms total), après **0,133 ms/recherche** (26,55 ms total), gain
  **×2,9**. Suites `entity::pathfinding` (19 passés + 1 ignoré),
  `entity::boss::tests::dragon_node_graph_and_pathfinding` vertes.

### Villageois : `SocializeAtBell`, `PlayTagWithOtherKids` et `StrollToPoiList`
- **État** (`entity/villager.rs`) : `VillagerState::interaction_target`
  (mémoire `INTERACTION_TARGET`, uid stable), `last_stroll_to_secondary`,
  destinations `VillagerMoveGoal::SocializeBell`/`Play`/`PlayFlee`/
  `SecondaryJobSite`.
- **`SocializeAtBell`** (package MEET, passe inter-villageois) : 1/100 par
  tick, cloche à moins de 4 blocs du centre, au moins un villageois visible
  (capteur `NearestLivingEntitySensor`, AABB gonflée de 16 + ligne de vue),
  cible visible la plus proche à distance² ≤ 32 → `INTERACTION_TARGET`,
  `LOOK_TARGET` et marche 0.3 arrêt 1.
- **`PlayTagWithOtherKids`** (package PLAY des bébés) : capteur
  `VillagerBabiesSensor` reconstruit (bébés visibles triés par distance) ;
  sans bébé visible, repli `VillageBoundRandomStroll` 0.5 borné à l'ancre ou
  `DoNothing` (sans tirage 1/10) ; sinon 1/10 par tick sans `WALK_TARGET` :
  si un bébé visible me poursuit, fuite vers un `LandRandomPos(20, 8)` dans
  le village (10 essais) ; sinon poursuite d'un bébé chassé par 1..=5 amis
  (sinon du premier bébé visible), `EntityTracker` actualisé à chaque passe,
  vitesse 0.6 arrêt 1.
- **`StrollToPoiList`** (package WORK) : tire un `SECONDARY_JOB_SITE`
  (consomme le PRNG même si le compteur n'a pas expiré), exige l'établi à
  moins de 6 blocs du centre, marche 0.5 arrêt 1 et arme le compteur à
  +100 ticks (`game_time > last`).
- **`TradeWithVillager`** : respecte `INTERACTION_TARGET` (cible imposée)
  et efface la mémoire adulte quand la cible n'est plus une villageoise
  vivante et visible.
- **Écarts documentés** : restent non portés `InteractWith` bébés/adultes
  générique et chats, `JumpOnBed`, `SetWalkTargetFromLookTarget`, le repli
  pondéré exact du `RunOne` ; `isVillage` est approximé par un POI de
  village occupé dans la section courante ou adjacente (sans
  `DistanceTracker`), `LandRandomPos` sans `GoalUtils.mobRestricted`, et
  les égalités de comptage des poursuivants sont départagées par uid.
- **Tests** : `socialize_at_bell_approche_un_villageois_visible`,
  `stroll_to_poi_list_tire_un_poi_secondaire`,
  `play_tag_poursuite_fuite_et_repli` ; suite
  `entity::villager::tests` (59) verte.

### Moteur : index spatial et index par identifiant dans `EntityView`
- **Index spatial** (`entity/ai/entity_view.rs`) : `EntityGrid` interne à
  l'`EntityView` (cases cubiques de 16 blocs, entités insérées dans toutes
  les cases recouvrant leur AABB, repli balayage complet pour les AABB non
  finies ou démesurées, ordre d'origine garanti par tri et déduplication des
  indices). Nouvelle API `EntityView::for_each_in_aabb(aabb, f)` qui ne visite
  que les candidats des cases concernées ; `players()` expose les snapshots
  joueur.
- **Index par identifiant** : `EntityView::find`/`contains_entity` passent
  d'un balayage linéaire à une table `HashMap<EntityId, usize>` ; les
  joueurs-index sont mémorisés (`player_indices`).
- **Buts de ciblage et alertes** (`entity/mob.rs`) : `target_find_nearest`
  (branche `Player.class` sans AABB conservée via `players()`),
  `nearest_extra_allows` (ours polaire), `hurt_by_alert_others`,
  `DefendVillageTargetGoal`, `ResetUniversalAngerTargetGoal`,
  `puffer_scary_nearby`, `pufferfish_touch` et la boucle
  `AvoidEntityGoal` de `avoid_threat_tick` utilisent l'index spatial avec
  les mêmes filtres et le même ordre de candidats qu'avant.
- **Tests** : `index_spatial_equivalent_au_balayage_complet` (160 mobs
  aléatoires + entité multi-cases + coordonnées non finies, 201 requêtes,
  ordre strictement croissant, aucun intersecteur manquant, `find`/`players`
  cohérents) ; mesure reproductible ignorée `index_spatial_bench` : 500
  requêtes 16×8×16 sur 500 mobs, balayage **0,690 ms/tour** contre grille
  **0,234 ms/tour** (gain **×3,0**) ; `find` 500×50 : `HashMap`
  **0,007 ms/tour** contre linéaire **0,062 ms/tour** (gain **×9,4**).
  Suites `entity::ai::` (32 passés + 1 ignoré), `entity::mob::tests` (210),
  `entity::villager` (56), `saves::tests` (55), `world::java_entity` (52) et
  `app::mobs::tests` (94 passés + 1 ignoré, le test parallèle connu
  `villageois_ramassage_et_trade_...` repassé seul) vertes.

### Villageois : reproduction `VillagerMakeLove` et `FoodLevel`
- **État** (`entity/villager.rs`) : `VillagerState::food_level` (NBT
  `FoodLevel`), `breed_target` (uid stable, `BREED_TARGET`), `breed_birth_time`
  (`birthTimestamp`), `VillagerMoveGoal::Breeding` ; `can_breed_food`
  (`foodLevel + points de l'inventaire >= 12` et non endormi),
  `eat_until_full` (ordre des slots, `FOOD_POINTS` pain 4 / pomme de terre,
  carotte, betterave 1, arrêt dès 12), `digest_food(12)` et
  `eat_and_digest_food`.
- **Comportement** (`villager_breeding_tick`, appelée par `app/mobs` après
  `villager_social_tick`, dans le verrou du monde) : `InteractWith` IDLE
  (partenaire `canBreed` visible ≤ 8 blocs, ligne de vue, sans
  `WALK_TARGET`) ; démarrage `VillagerMakeLove` le même tick
  (`lockGazeAndWalkToEachOther` 0.5, `birthTimestamp = now + 275 +
  nextInt(50)`) ; à ≤ `sqrt(5)` blocs regard/marche mutuels, 1/35 par tick
  événement 12 (`HeartAroundSelf`, 5 cœurs) ; à l'échéance les deux
  `eatAndDigestFood()` puis naissance : POI `HOME` libre ≤ 48 blocs réservé
  (sinon événement 13 `AngryAroundSelf`), type de l'enfant 50 % biome du
  parent / 25 %/25 % types des parents, profession `None`, âge −24000,
  position/zéro rotation du parent, `setAge(6000)` des parents, événement 12
  sur le bébé, bébé poussé dans `summoned_mobs`. Les villageois hors chunks
  chargés sont ignorés.
- **Persistance** : `FoodLevel` relu/écrit dans le NBT Java
  (`entity/villager.rs::state_from_java`, `world/java_entity.rs`) et
  `food_level` ajouté à `SavedVillager` (JSON rétrocompatible, omis si nul).
- **Documentation** : en-tête `entity/villager.rs` mis à jour (écarts
  restants : `Brain`/`RunOne`, `PlayTagWithOtherKids`, `InteractWith` bébés,
  `canReach` du lit approché par la présence du POI, `BREED_TARGET` non
  persisté comme le codec Vanilla absent).
- **Tests** : `nourriture_can_breed_eat_and_digest_food`,
  `make_love_naissance_au_lit_et_cooldown` (délai 275..324, cœurs, bébé
  `None`/âge 24000/`HOME` = lit réservé, parents cooldown 6000, pain
  consommé), `make_love_sans_lit_angry_et_faim_consommee` (événement 13,
  nourriture consommée, aucun cooldown) ; assertions `FoodLevel` dans
  `villageois_round_trip_villager_data` et
  `saved_villager_gossips_offers_et_inventaire`.

### Entités : particules d'événements Vanilla (cœurs, fumée, `POOF`, villageois)
- **Pipeline** (`entity/mob.rs`, `app/mobs.rs`) : `MobParticle` porte une
  `velocity`, nouveaux `MobParticleKind::Heart`/`Smoke`, et `Poof` est
  désormais rendu avec `ParticleKind::Explosion` (`ParticleTypes.POOF` =
  `ExplodeParticle`, auparavant `LargeSmoke` par approximation). Helper
  `Mob::spawn_particle_event` (positions `getRandomX/Y/Z` de l'AABB, vitesse
  gaussienne ×0,02 via `entity::next_gaussian` Box-Muller, écart documenté sur
  le RNG Java) et `MobParticle::velocity` propagée aux particules GPU.
- **Déclencheurs** : `Animal.setInLove` et
  `Animal.finalizeSpawnChildFromBreeding` → 7 cœurs (événement 18) ;
  apprivoisement réussi (loup/chat/perroir/cheval) → 7 cœurs (événement 7),
  échec loup/chat/perroir → 7 fumées (événement 6) ;
  `LivingEntity.die` → 20 `POOF` (événement 60) ; villageois blessé vivant
  par le joueur → `VillagerParticleEvent::AngryAroundSelf` (5 `ANGRY_VILLAGER`,
  événement 13), variantes `HeartAroundSelf` et `VillagerParticleKind::Heart`
  prêtes pour `VillagerMakeLove` (toujours non porté).
- **Tests** : `particules_amour_apprivoisement_et_echec`,
  `villageois_blesse_par_joueur_emet_angry_villager`,
  `mort_mob_emet_poof_event_60` ; suites `entity::breeding` (35),
  `entity::villager` (53), `app::mobs::tests` (94 passés + 1 ignoré, le test
  parallèle `villageois_ramassage_et_trade_...` repassé seul) vertes.

### Entités et seaux : `Glowing`/`Invulnerable` communs et `BucketTag` complet
- **Champs `Mob`** (`entity/mob.rs`) : `glowing` (`Entity.hasGlowingTag`,
  NBT `Glowing`) et `invulnerable` (`Entity.isInvulnerable`, NBT
  `Invulnerable` qui annule les dégâts dans `hurt_kind_sourced`). Lus/écrits
  avec les autres champs communs à l'import/export Java
  (`apply_entity_base_nbt`/`mob_entity_nbt`) et persistés dans `SavedMob`
  (JSON rétrocompatible). Écart documenté : le contour lumineux de `Glowing`
  n'est pas encore dessiné par `render/entity` (l'état est porté pour le NBT,
  les seaux et `isCurrentlyGlowing`).
- **Seaux de mobs** (`minecraft_data/item_meta.rs`, `entity/mob.rs`,
  `entity/breeding.rs`, `app/gameplay.rs`) : `BucketTag` porte désormais
  `NoAI`, `Silent`, `NoGravity`, `Glowing`, `Invulnerable` (écrits seulement
  s'ils sont vrais à la capture, relus sur le mob au relâchement) ; le nom
  personnalisé passe par `ItemMeta::custom_name` (`Bucketable` →
  `ItemStack.setHoverName` → `display.Name`, réappliqué via
  `EntityType.appendCustomNameConfig` au relâchement). `is_empty`,
  sérialisation NBT et relecture des piles complétés ; `Health`/âge/variante
  inchangés.
- **Tests** : `filet_seau_de_mob_bucket_tag_roundtrip`,
  `mob_entity_champs_communs_base_roundtrip`,
  `mobs_champs_communs_persistent_nativement`,
  `seau_de_mob_relache_puis_recapture` (nom, cinq drapeaux, invulnérabilité,
  aller-retour seau) ; suites `minecraft_data::item_meta` (31), `saves::tests`
  (55), `world::java_entity` (52), `entity::breeding` (34) vertes.

### Moteur : grille spatiale des mobs pour le cramming (`pushEntities`)
- **Nouveau module dans `entity/mob.rs`** : `MobSpatialGrid` (cases uniformes de
  8 blocs, insertion des AABB en O(n), requêtes par AABB avec estampille de
  déduplication, repli automatique sur balayage complet pour les AABB non
  finies ou démesurées) et `cramming_passenger_flags` (drapeaux `isVehicle`
  précalculés en O(n) au lieu d'un balayage par paire). `count_cramming_neighbors` reste
  disponible comme référence exacte.
- **Intégration** (`app/mobs.rs::update_mobs`) : la grille est construite une
  fois par tick et remplace le balayage O(n²) (lui-même O(n³) avec
  `mob_has_passengers` dans les essaims denses) ; les compteurs et tirages
  `apply_cramming` sont rigoureusement identiques, l'ordre des mobs traités
  n'est pas modifié.
- **Tests** : `grille_cramming_identique_au_balayage_complet` (120 mobs,
  passagers/montures/joueur, égalité stricte par mob avec la référence) ;
  mesure reproductible ignorée `grille_cramming_bench` : 512 mobs × 20 ticks,
  balayage **2,49 ms/tick** contre grille **0,16 ms/tick** (gain **×15,9**),
  compteurs identiques.

### Entités : NBT commun `CustomName`/`Silent`/`NoAI`/`LeftHanded`, `/summon <nbt>` et étiquettes
- **Champs `Entity`/`Mob`** (`entity/mob.rs`, `world/java_entity.rs`, `saves.rs`) :
  `custom_name` (texte brut du composant, `CustomName` JSON 1.20),
  `custom_name_visible`, `silent`, `no_ai`, `left_handed`. Lus à l'import Java
  (`apply_entity_base_nbt`, appelé par `apply_variant_nbt`) et réécrits à
  l'export (`mob_entity_nbt` : `CustomName` préservé si le texte n'a pas changé,
  `CustomNameVisible`/`Silent`/`NoAI` écrits seulement si vrais, `LeftHanded`
  toujours) ; persistés dans `SavedMob` (JSON rétrocompatible, clés omises par
  défaut).
- **Effets en jeu** : `NoAI` saute buts/Brain/contrôles de déplacement mais
  conserve gravité, physique, effets et animations ; `Silent` vide les files de
  sons du mob (`take_*sounds`) ; `LeftHanded` inverse `main_arm_right` des
  animations et échange les piles tenues de l'équipement rendu ; `custom_name`
  affiche le nametag des mobs vivants (via `world_name_tags`, 64 blocs,
  équipe/invisibilité respectées) ; `NameTagItem` sur un mob nommé applique le
  nom, rend le mob persistant (`PersistenceRequired`) et consomme une unité.
- **Commande** : `/summon <entité> [x y z] [<nbt>]` avec un compound SNBT
  (`ArgumentType::NbtCompound`, équilibre accolades/guillemets) appliquant les
  champs communs, variantes/équipement, `Health`, `Rotation` et `Motion` ;
  erreurs de syntaxe rejetées sans invoquer l'entité.
- **Tests** : `mob_entity_champs_communs_base_roundtrip`,
  `mobs_champs_communs_persistent_nativement`, `no_ai_silent_et_gaucher`,
  `summon_mob_avec_nbt_et_champs_communs`,
  `etiquettes_nom_renomment_et_persistent_le_mob`,
  `nametags_monde_des_mobs_nommes` ; suites `world::java_entity` (52),
  `saves::tests` (55), `command::` (158), `entity::mob::tests` (210) et
  nametags GUI vertes.

### Moteur : génération LOD lointaine déportée sur workers + cache CPU borné
- **Pool de workers dédié** (`world/lod_worker.rs`, `world/mod.rs`) : nouveau
  module `DistantLodWorkers` (2 threads `mcrs-lod-*` par défaut, canal de
  tâches FIFO, `DEFAULT_MAX_LOD_IN_FLIGHT = 24` tâches en vol) qui exécute
  `build_worldgen_column_lod` hors du thread principal ; chaque worker réutilise
  son générateur worldgen thread-local. `LodJob`/`LodJobResult` portent
  `key/stride/revision/seed/dimension`, `matches` écarte les résultats obsolètes
  (graine, dimension, résolution ou révision changées) et `Drop` ferme le canal
  puis joint tous les workers (aucun thread orphelin).
- **Couche GPU LOD asynchrone** (`render/lod_render.rs`) : `LodLayer::sync`
  draine les résultats prêts sans jamais bloquer, les insère dans `LodStore`
  borné par `memory_budget_bytes` (`prune_outside` au rayon maximal), puis
  téléverse au plus `LOD_BUILDS_PER_FRAME` colonnes par frame ; les anneaux
  lointains soumettent des tâches (sans re-soumettre une clé en vol ni une clé
  prête en cache) au lieu de générer/pousser le terrain sur le thread
  principal. Un chunk réel chargé reprend toujours la main sur la colonne
  lointaine ; les scènes désactivées (`enabled = false`) n'utilisent aucun
  worker. Écarts mis à jour dans les en-têtes (`lod_render.rs`, `lod.rs`).
- **Tests** : `world::lod_worker::tests` (3 : meshes identiques au calcul
  synchrone, Nether sans LOD + capacité en vol bornée, `Drop` qui joint
  proprement) ; suites `lod` (21 passés, 2 benchs ignorés), `render::lod_render`
  (5) et `world::lod` (10) vertes.
- **Mesure reproductible** (`lod_worker_bench`, ignoré) : 8 colonnes stride 8 —
  calcul synchrone bloquant **59,37 ms** sur le thread appelant, contre
  **0,009 ms** de soumission (attente workers 50,75 ms en arrière-plan, 2
  workers). Le thread principal ne paie plus la génération worldgen LOD.

### Rendu : faisceau de passerelle de l'End (spawn magenta / cooldown violet)
- **Faisceau `TheEndGatewayRenderer`** (`render/block_entity.rs`, `app/frame.rs`,
  `world/block_entity/end_gateway.rs`) : la passerelle de l'End émet désormais
  le faisceau `end_gateway_beam` (auparavant écart documenté) quand
  `isSpawning()` (`age < 200`) ou `isCoolingDown()` (`teleportCooldown > 0`),
  avec les formules Vanilla : `percent` = `getSpawnPercent`/`getCooldownPercent`
  au `partialTick` de l'horloge d'animation, hauteur `sin(percent × π)` ×
  `getMaxBuildHeight` (256, End) ou 50, tube de `-i` à `+i`, rotation
  `(floorMod(gameTime, 40) + partial) × 2.25 − 45°`, rayons `0,15`/`0,175`,
  alphas `1,0`/`0,125` et couleurs `DyeColor.MAGENTA` (0xC74EBD) /
  `DyeColor.PURPLE` (0x8932B8). Le cube de portail reste rendu derrière/après,
  faces filtrées par `shouldRenderFace`.
- **État transmis** : `EndGatewayFaces`/`EndGateway` portent `teleport_cooldown`
  en plus de `age` ; `render_state_at` expose `(age, teleportCooldown)` et un
  état absent n'affiche que le cube (pas de faisceau permanent). Les
  attributs `end_portal` auxiliaires restent alignés (zéros pour le faisceau).
- **Tests** : `passerelle_end_faisceau_spawn_et_cooldown` (bornes ±256 au spawn
  à âge 100, couleurs/alpha et rayons, aucun faisceau à âge 200 sans cooldown,
  bornes ±50 et violet en cooldown 20), suites `render::block_entity::tests`
  (35) vertes.

### Pêche : ferrer les entités et usure fidèle de `FishingHook.retrieve`
- **Entité ferrée** (`world/fishing.rs`, `app/mobs.rs`, `app/gameplay.rs`) :
  `FishingState::hook_entity` (`HOOKED_IN_ENTITY`) accroche un `ItemEntity` ou
  un mob vivant quand le bouchon en vol touche leur AABB gonflée de 0,3 ; le
  bouchon suit alors l'ancre Vanilla `getY(0.8)` (pieds + 0,8 × hauteur),
  vitesse nulle et compteurs d'eau gelés. Si la cible disparaît,
  `clear_hooked_entity` repasse en vol (`FLYING`). Libellés et écarts
  (détection par proximité au lieu d'un raycast swept, entité ferrée non
  persistée) documentés dans l'en-tête.
- **Remontée fidèle** : `reel_with_rod_meta` applique les codes de retour de
  `FishingHook.retrieve` via `ItemStack.hurt_with` (`3` pour un item ferré,
  `5` pour un mob, `2` au sol, `0` en vol) ; `use_fishing_rod` tire la cible
  (`pullEntity` : `(joueur − bouchon) × 0,1` ajouté à la vélocité) et déclenche
  `fishing_rod_hooked` avec l'instantané de l'entité (item ou mob) et un butin
  vide, ainsi que `item_durability_changed`.
- **Tests** : `entite_ferree_physique_et_usure_retrieve` (gel des compteurs,
  suivi d'ancre, codes 3/5/2/0, casse et `Unbreakable`),
  `fishing_rod_hooks_item_and_pulls_on_reel` (intégration App : accroche,
  traction, usure, événement) ; suites `fishing` (20), `world::fishing::tests`
  (16) et `peche` (8) vertes.

### Moteur : éclairage lightmap fidèle de la couche LOD lointaine
- **Lumière échantillonnée** (`world/lod.rs`) : chaque cellule LOD lit la
  lumière Vanilla au-dessus de sa surface (`Chunk::get_light`, air au-dessus
  du sol ou de l'eau) et la stocke dans l'octet alpha du sommet compact
  `LodVertex` (`sky << 4 | block`) ; les colonnes lointaines générées depuis le
  worldgen utilisent le plein ciel (`FULL_SKY`). Les clés de fusion gloutonne
  (dessus et flancs) intègrent la lumière pour ne jamais mélanger deux
  cellules d'éclairage différent ; les flancs réutilisent la lumière de la
  cellule de surface (documenté).
- **Shader et pipeline** (`render/lod.wgsl`, `render/lod_render.rs`,
  `render/mod.rs`, `render/passes.rs`) : `lod.wgsl` décode la lumière packée et
  échantillonne la lightmap 16×16 `@group(1)` partagée (jour/nuit, pluie/orage,
  torches et lave, gamma, vision nocturne, Darkness), comme les chunks pleine
  résolution ; le pipeline LOD déclare le layout lightmap et la passe terrain
  lie le bind group lumière.
- **Tests** : `lumiere_echantillonnee_packee_et_non_fusionnee` (lecture exacte
  de la lumière, non-fusion inter-lumières, colonne par défaut en plein ciel),
  mise à jour de `maillage_plat_grosseur_et_bornes`, validation naga de
  `lod.wgsl` ; suites `lod` (19) et `tous_les_shaders_wgsl_compilent` vertes.

### Moteur : LOD lointain généré depuis le worldgen + alignement vertical corrigé
- **Alignement vertical LOD** (`world/lod.rs`) : le maillage LOD utilise
  désormais directement l'index local du chunk (`y = 0..384`, comme le mesher
  pleine résolution) au lieu d'ajouter `Dimension::min_y()` (décalage de −64
  blocs en Overworld). `build_column_lod` n'a plus de paramètre `min_y` ;
  tests mis à jour et nouveau test `lod_alignee_sur_le_mesher_pleine_resolution`
  comparant stride 1, stride 8 et le dessus du bloc local.
- **Colonnes lointaines sans chunk** (`world/lod.rs`) : nouveau
  `build_worldgen_column_lod(seed, dimension, key, stride, revision)` qui
  échantillonne le worldgen (`base_height` + `biome_at`, sans générer de chunk)
  sur la grille du stride, avec palette de surface par biome (herbe, sable,
  neige, pierre, terracotta, mycelium, end_stone) et eau si le biome est
  aquatique et le sommet sous le niveau de la mer (`sea_local`). Le Nether est
  exclu (toit de bedrock plat documenté).
- **Branchage GPU** (`render/lod_render.rs`) : `LodColumn.distant` distingue
  les colonnes worldgen des colonnes chargées ; `LodLayer::sync` complète les
  anneaux `near_radius+1..=max_radius` par `ring_columns` au budget
  `LOD_BUILDS_PER_FRAME`, avec `LOD_DISTANT_SCAN_BUDGET = 4096`, priorité aux
  anneaux proches, révision synthétique `distant_revision`, remplacement par
  le mesh exact dès qu'un chunk réel arrive, conservation au déchargement et
  réinitialisation après un saut > 2 chunks ; diagnostics `distant_built`.
- **Tests** : `worldgen_lod_lointain_et_palette_biome`,
  `lod_alignee_sur_le_mesher_pleine_resolution`,
  `revisions_lointaines_distinctes_et_budget_scan_borne` ; suites
  `world::lod::tests` (9 + 1 ignoré), `render::lod_render::tests` (5),
  `render::` (758) vertes.

### Rendu : lightmap Vanilla (Conduit Power, Darkness, barres de boss) et brouillard
- **Ordre Vanilla rétabli** (`render/lightmap.rs`) : le clamp est appliqué
  après la soustraction Darkness (et non avant) ; `forceBrightLightmap` (End)
  ignore Darkness et le voile `darkenWorldAmount`, comme
  `LightTexture.updateLightTexture`.
- **Conduit Power / vision sous l'eau** : `water_vision_scale` et
  `step_water_vision_time` reproduisent `LocalPlayer.getWaterVision` et
  `waterVisionTime` (0..600, +1/tick les yeux dans l'eau, +10 en spectateur,
  −10 hors de l'eau), `effective_light_vision` applique la priorité
  Night Vision > Conduit Power > aucun ; `PlayerPhysics.eye_in_water` est
  exposé, `App::player_water_vision_time` est avancé à chaque tick.
- **Barres de boss** (`render/mod.rs`, `app/frame.rs`) :
  `darkenWorldAmount`/`darkenWorldAmountO` (+0,05 / −0,0125 par tick,
  interpolation `partialTick`) alimentent `LightmapParams.darken_world` et le
  brouillard `effective_fog_color` (mélange `(0,7 ; 0,6 ; 0,6)`), avec
  `boss_overlay_darkens_screen()` aligné sur les barres HUD (dragon, wither,
  raid, `/bossbar`). Le brouillard est aussi éclairci par `water_vision` sous
  l'eau et par la vision nocturne hors Darkness (`FogRenderer.setupColor`).
- **Tests** : `conduit_power_water_vision_et_priorite`,
  `darken_world_assombrit_et_ignore_end`, `darkness_assombrit_la_lightmap`
  ajusté à l'ordre Vanilla ; suite `render::lightmap::tests` (13/13) verte.

### Pêche : durabilité de la canne fidèle (Solidité / Unbreakable)
- **Ferraille** (`world/fishing.rs`, `app/gameplay.rs`) :
  `FishingState::catch_with_rod_meta` applique `ItemStack.hurt_with` avec la
  métadonnée de la canne et le PRNG de l'app (Solidité `1/(niveau+1)` par
  point, `Unbreakable` annule, casse → pile vidée à durabilité maximale) ;
  `catch_with_rod` reste un raccourci sans métadonnée. `use_fishing_rod`
  l'utilise avec `rod_meta` et `self.rng` ; commentaires d'écart de
  `inventory.rs` et `fishing.rs` mis à jour.
- **Tests** : `catch_with_rod_unbreakable_et_solidite` (Unbreakable + Solidité
  III ≈ 25 % sur 100 prises) ; suites `world::fishing::tests` (15/15),
  `fishing` (18) et `peche` (8) vertes.

### Moteur : couche GPU LOD branchée dans le pipeline wgpu
- **Rendu LOD** (`render/lod_render.rs`, `render/lod.wgsl`, `render/mod.rs`,
  `render/passes.rs`, `app/frame.rs`) : `LodLayer` gère les colonnes LOD
  chargées (buffers vertex `LodVertex` 16 o + index u32 par colonne, allocation
  uniquement sur création/mise à jour), un pipeline opaque dédié (profondeur
  LessEqual, culling arrière) et un bind group à part (uniforme de scène
  partagé + buffer storage des origines `vec4<f32>` indexé par
  `instance_index`). Le shader `lod.wgsl` applique le même brouillard linéaire
  (ou exponentiel eau) que `shader.wgsl` et valide via naga
  (`tous_les_shaders_wgsl_compilent`, 16 shaders).
- **Sélection et budget** : `sync_lod_meshes(&World)` appelé après
  `sync_chunk_meshes` extrait `World::build_lod_column` pour les colonnes
  chargées hors rayon pleine résolution (`effective_settings` élargit
  `near_radius` à `render_distance` pour ne jamais recouvrir les chunks 1:1),
  à raison de `LOD_BUILDS_PER_FRAME = 4` colonnes/frame, triées par distance ;
  élagage immédiat des colonnes déchargées, hors rayon ou de stride changé ;
  révision par colonne `World::lod_column_revision` (max des révisions de
  sections + mesh de colonne) ; `MC_NO_LOD=1` désactive la couche.
- **Culling et dessin** : `LodLayer::cull` teste l'AABB de colonne
  (`column_aabb`) contre le frustum CPU (même `Frustum` que les chunks) et la
  distance de brouillard, puis la passe terrain dessine chaque colonne visible
  (`draw_indexed`, instance = index d'ordre) après les chunks et le cutout ;
  en mode panorama la visibilité LOD est vidée. Diagnostics :
  `lod_drawn_columns`/`lod_culled_columns`/`lod_drawn_triangles`/`lod_column_count`.
- **Tests** : `vertex_layout_compact_16_octets`, `origines_et_aabb_des_colonnes`,
  `parametres_effectifs_ne_recouvrent_pas_la_pleine_resolution`,
  `couche_vide_et_culling_sans_gpu` ; validation WGSL de `lod.wgsl`.
- **Écarts restants** : la génération/chargement de chunks au-delà de la zone
  streamée n'est pas encore branché (seules les colonnes déjà chargées sont
  maillées en LOD), et la couche garde la coque de surface sans teinte biome
  ni éclairage échantillonné (cf. `world/lod.rs`).

### Alambic : potions personnalisées, fioles vides et métadonnées de slot
- **Potions personnalisées conservées** (`container/brewing.rs`) :
  `PotionExtras` (`CustomPotionEffects` + `CustomPotionColor`) est attaché à
  chaque fiole (`BrewingState::bottle_extras`) et suit `PotionBrewing.mix`
  (qui ne réécrit que le tag `Potion` de la pile) à travers toutes les
  transformations : base/awkward, redstone/glowstone, œil d'araignée fermenté,
  poudre à canon (splash) et souffle de dragon (lingering).
  `brew_result_with_extras`, `BrewedPotion::potion_meta_with_extras`,
  `from_item_meta_with_extras` ; la consommation, les flèches trempées et
  l'export Java (`Item.tag.Potion` + `CustomPotionEffects` + `CustomPotionColor`)
  voient déjà ces champs via `ItemMeta`.
- **Fiole de verre vide** : `glass_bottles[3]` représente `Items.GLASS_BOTTLE`
  dans les emplacements 0..=2 (accepté par `canPlaceItem`/`slot_stack`,
  refusé au brassage, extrait tel quel, exclu de `has_bottle` seulement s'il
  est absent) ; `slot_stack` unifié pour fiole/potion/verre.
- **Ingrédient et carburant** : `ingredient_meta`/`fuel_meta` conservent les
  `ItemMeta` (nom, enchantements, NBT) au dépôt via clic, aux transferts
  hopper/goutteur/wagonnet-entonoir (`insert_item_into_slots` /
  `take_item_from_slot`), au retour d'inventaire, à la sauvegarde
  (`to_saved`/`from_saved`, JSON) et aux round-trips NBT de structure
  (`brewing_state_from_anvil`/`brewing_stand_to_anvil`) ; `ItemMeta`
  d'ingrédient/carburant désormais visible par `Container::slot_meta` et
  transféré par `slot_has_meta_state` (`SlotRef::Brew(0..=4)`).
- **Casse** : `drop_contents_with_partner` draine la table d'alambic avec
  `drain_with_meta` et dépose chaque pile avec ses métadonnées (`Potion`,
  effets personnalisés, NBT d'ingrédient/carburant), en libérant verrou et
  table latérale ; le comparateur compte aussi les bouteilles vides.
- **Import/export Java** : `potion_from_java_item` + `PotionExtras` à
  l'import, `brewing_slot_stack_nbt` réutilise `item_stack_to_anvil` pour les
  5 slots (verre vide, extras, champs inconnus préservés à l'export).
- **Tests** : `potion_personnalisee_conserve_ses_extras_au_brassage`,
  `fiole_verre_vide_et_metadonnees_ingredient_carburant`,
  `extras_fiole_verre_et_metas_round_trip_json`,
  `alambic_potion_personnalisee_verre_et_meta_ingredient`,
  `brewing_stand_java_custom_potion_glass_bottle_round_trip` ; suites
  `brewing` (24), `alambic` (5), `container::` (229), `structure`/`hopper` et
  `java_import` ciblés verts.

### Pêche : physique du bouchon (`FishingHook`) et ligne réelle
- **Lancer depuis le joueur** (`world/fishing.rs`, `app/gameplay.rs`) :
  `FishingState::start_cast_from_player` place le bouchon à
  `yeux + direction horizontale × 0,3` et lui donne la vitesse Vanilla
  `(horiz, clamp(-tan(pitch), -5, 5)) × (0,6 / |v| + triangle(0,5,
  0,0103365))` (un triangle indépendant par composante, trois tirages RNG
  avant celui de l'attente). Le lancer du joueur utilise ce point d'entrée à
  la place de l'ancien bouchon fictif posé 8 blocs devant.
- **Physique du bouchon** (`FishingState::tick_with_owner`,
  `tick_bobber_physics`, `move_bobber`) : gravité `-0,03` hors eau, traînée
  `0,92`, collisions balayées par axe (pas ≤ 0,2 bloc) contre les blocs
  solides avec boîte 0,25 ; au sol ou en collision horizontale la vitesse est
  annulée, compteur `bobber_life` et remontée automatique à 1200 ticks ;
  entrée dans l'eau : vitesse × `(0,3, 0,2, 0,3)` et état `BOBBING` ;
  flottaison sur la surface réelle (`floor(y) + 8/9`, ou `1,0` si de l'eau au
  dessus), rappel `d0 × rand × 0,2`, traînée horizontale 0,9,
  `bobber_out_of_water` (0..10). Les compteurs de pêche ne s'avancent que
  bouchon dans l'eau, comme Vanilla.
- **Propriétaire** (`app/mobs.rs`) : `tick_fishing` passe la position du
  joueur ; au-delà de 32 blocs (`distanceToSqr > 1024`) la ligne est remontée
  automatiquement. `start_cast` reste un bouchon ancré (sauvegardes, tests) ;
  `FishingState::tick` conserve son comportement.
- **Tests** : `bouchon_lance_physique_vol_eau_et_proprietaire` (départ,
  gravité, flottaison à la surface, avancée de la touche, remontée à > 32
  blocs, vie au sol et 1200 ticks, ancrage historique) ; suites
  `world::fishing::tests` (14/14), `peche`/`fishing_rod` (10/10),
  `saves::tests` (54/54).
- **Écarts restants** : pas de ferrer une entité/objet (`hookedIn`) ; hauteur
  d'eau constante `8/9`/`1,0` sans niveaux d'écoulement ; pas de particules
  `FISHING`/`BUBBLE`/`SPLASH` ; la canne changée en main n'est pas vérifiée
  par le module ; vitesse/état de vol non persistés dans `entities.json`.

### Moteur : couche LOD de rendu lointain (sélection, maillage grossier, cache LRU)
- **Sélection de résolution** (`world/lod.rs`, `world/mod.rs`) :
  `LodSettings` (activée par défaut, rayons `near=16`, `mid=48`, `far=96`,
  `max=192` chunks, normalisation des rayons incohérents) choisit `None`
  (pleine résolution 1:1) dans le rayon proche ou au-delà du maximum, puis
  `Some(2)`, `Some(4)` et `Some(8)` blocs par cellule dans les bandes
  suivantes (`stride_at`, `stride_for_key`).
- **Maillage grossier déterministe** (`build_column_lod`, `LodMesh`,
  `LodVertex` 16 octets) : échantillonnage du centre de chaque cellule
  (`normalize_stride` 1/2/4/8/16), sol opaque le plus haut ou surface d'eau /
  de lave (`y + 0,875`), couleur de carte Vanilla
  (`map_color_of_state`/`calculate_rgb_color`), faces supérieures fusionnées
  en rectangles gloutons, flancs de falaises fusionnés le long des arêtes et
  jupe de bord (`LOD_SKIRT_DEPTH = 16`) contre les fissures entre colonnes.
  `World::build_lod_column` extrait une colonne déjà chargée sans génération
  ni verrou global (réutilisable par les workers de streaming).
- **Cache borné** (`LodStore`) : budget par défaut 64 Mio, éviction LRU,
  invalidation par révision de colonne, élagage hors rayon
  (`prune_outside`), compteurs `hits`/`misses`/`evictions`.
- **Tests** : `selection_de_resolution_par_bandes_de_distance`,
  `maillage_plat_grosseur_et_bornes`, `resolution_grossiere_reduit_le_nombre_de_quads`,
  `falaise_et_flancs_fusionnes`, `eau_au_dessus_du_sol_et_couleur_de_carte`,
  `cache_lod_lru_budget_et_invalidation`,
  `world_build_lod_column_sur_chunk_charge` ; benchmark ignoré
  `lod_benchmark`.
- **Écarts restants** : buffers GPU/pipeline wgpu et culling des colonnes LOD
  pas encore branchés dans `render/` ; génération de chunks au-delà de la
  zone streamée non branchée à la LOD ; couleur de carte sans teinte biome ;
  coque de surface uniquement (pas de grottes/surplombs) et éclairage
  directionnel fixe.

### Commandes : `/datapack` et sélection `DataPacks.Enabled` des packs du monde
- **Commande `/datapack`** (`command/commands.rs`, `command/dispatcher.rs`,
  `command/types.rs`) : `list [available|enabled]`, `enable <name>
  [first|last|before <existing>|after <existing>]` et `disable <name>`
  (DataPackCommand 1.20.1), avec les identifiants `file/<nom>` (dossiers et
  `.zip` de `<monde>/datapacks/`), les messages Vanilla (`commands.datapack.*`,
  liste entre crochets), les erreurs `unknown`/`already enabled`/`not enabled`
  et les suggestions échappées `UNSELECTED_PACKS`/`SELECTED_PACKS`
  (`"file/Pack"`). L'ordre de `worlds.data_packs` (bas → haute priorité)
  pilote `before`/`after`/`first`/`last`.
- **Rechargement filtré** (`world/data_pack.rs`, `minecraft_data/datapack.rs`,
  `app/session.rs`, `command/commands.rs`) : nouveaux
  `DataPackRegistry::load_from_world_dir_selected`,
  `World::load_world_data_packs_selected` et
  `apply_world_datapacks_selected` ; seuls les packs activés sont chargés
  (fonctions, tags, prédicats, modificateurs d'item, recettes, butin, tags
  d'items) dans l'ordre exact de la liste, les packs désactivés restant dans
  `report.disabled_packs`. Le chargement d'un monde natif, `/reload` et
  `/datapack` utilisent cette sélection ; les événements `/schedule` en
  attente sont conservés. `worlds.data_packs` est relu au chargement du monde
  (`level.json`) et réécrit par `save_world` / `/datapack` (jamais pour un
  monde Java en lecture seule).
- **Correctif** : `/reload` et `/datapack` résolvent le vrai dossier du monde
  (`WorldSave.path` ou `./saves/<dir>`) au lieu de prendre `save.dir` brut.
- **Tests** : `datapack_list_enable_disable_ordre_et_suggestions`,
  `chargement_filtre_par_data_packs_actifs_et_ordre`,
  `apply_world_datapacks_selected_filtre_et_ordonne` ; suites
  `command::commands::tests`, `world::data_pack::tests`,
  `minecraft_data::datapack::tests`.
- **Écarts restants** : `FeatureFlags`/`Pack.getRequestedFeatures` non
  modélisés (pas de refus `enable.failed.no_flags`) ; seuls les packs intégrés
  `vanilla`/`bundle` sont connus ; un identifiant avec `/` s'écrit entre
  guillemets comme dans Brigadier.

### Chute des mobs et effets de statut physiques (Slow Falling, Lévitation, Grâce du dauphin)
- **Dégâts de chute des mobs** (`entity/mob.rs`) : nouveau `Mob::fall_distance`
  accumulé par `move_and_collide` (`Entity.checkFallDamage`), remis à zéro à
  l'atterrissage, dans l'eau et sous Slow Falling/Lévitation. `Mob::calculate_fall_damage`
  reproduit `LivingEntity.calculateFallDamage` (seuil 3, réduction de `amp+1`
  par Jump Boost), le tag `fall_damage_immune` (15 espèces : iron/snow golem,
  shulker, allay, bat, bee, blaze, cat, chicken, ghast, phantom, magma cube,
  ocelot, parrot, wither) et les surcharges d'espèce : renard (seuil 5), grenouille
  (−5), chèvre (−10), `AbstractHorse`/chameau (`d × 0,5 − 3`, lama blessé
  seulement à partir de 6 blocs), plus le gonflement du creeper
  (`swell += (int)(d × 1,5)`, plafond `maxSwell − 5`) et `entity.horse.land`.
  `DamageKind::Fall` ignore l'armure (comme `BYPASSES_ARMOR`) mais applique
  les EPF Chute/Protection, la Résistance et l'absorption.
- **Blocs d'atterrissage** (`entity/mob.rs`) : `hay_block` ×0,2, `honey_block`
  ×0,2 + son `block.honey_block.slide`, `slime_block` ×0 + rebond `−vy`,
  `*_bed` ×0,5 + rebond `−vy × 0,66`, stalagmite (`distance + 2`, ×2) ;
  sons `entity.hostile|generic.{small,big}_fall` (seuil 4).
- **Effets physiques sur les mobs** (`entity/mob.rs`) : Slow Falling (gravité
  0,01 en air), Lévitation (`0,05 × (amp+1)` avec lissage `× 0,2`, `× 0,98`,
  sans gravité ni vitesse terminale) pour la physique générique, le vol
  (`apply_flying_control_physics`) et la chauve-souris ; Grâce du dauphin
  (traînée d'eau horizontale 0,96 au lieu de 0,8) dans la physique de vol et
  de la chauve-souris.
- **Persistance** (`saves.rs`, `world/java_entity.rs`) : `SavedMob.fall_distance`
  (`serde(default)`, omis à 0) et NBT Java `FallDistance` (lecture
  `apply_variant_nbt`, écriture `mob_entity_nbt`/`new_mob_nbt`).
- **Tests** : `chute_des_mobs_degats_immunites_et_blocs_d_atterrissage`,
  `effets_slow_falling_levitation_et_dolphins_grace_sur_les_mobs`,
  `fall_distance_java_import_export`, `saved_mob_persistance_etendue` étendu ;
  suites `entity::mob::tests` (209/209), `saves::tests` (54/54),
  `world::java_entity::tests` (51/51).
- **Écarts restants** : `TurtleEggBlock.fallOn` (écrasement 1/3 hors zombie
  selon `mobGriefing`) et `playBlockFallSound` ne sont pas émis depuis
  `Mob::cause_fall_damage` (le `Mob` ne lit pas `mobGriefing`/le type de son
  du bloc) ; les dégâts aux passagers d'une monture qui chute ne sont pas
  propagés au cavalier ; `FlyingMob` (Ghast/Phantom) garde `checkFallDamage`
  vide comme Vanilla.

### Combat et environnement : foudre, armure des mobs, eau waterloggée et riposte des animaux
- **Foudre (`Entity.thunderHit` + surcharges)** (`entity/mob.rs`,
  `app/mobs.rs`) : nouveau `Mob::thunder_hit_with(difficulté, id_éclair)` ;
  le creeper est chargé puis la base applique l'embrasement 8 s (passage par
  0 du compteur) et `hurt(lightningBolt, 5,0)`. Le mooshroom bascule
  rouge ↔ brune une fois par éclair (`entity.mooshroom.convert`, sans dégâts),
  la tortue subit `Float.MAX_VALUE` sans feu, le cochon devient
  `ZombifiedPiglin` (épée en or, bébé conservé, vie pleine) et le villageois
  devient `Witch` (POI libérés par l'app via `release_pois`, persistance
  requise) hors Paix ; en Paix, cochon/villageois prennent les dégâts de base.
- **Armure des mobs** (`entity/mob.rs`) : `armor_defense` (points + robustesse
  des 4 pièces équipées via `inventory::armor_info`) et `armor_epf`
  (enchantements de protection des pièces) ; `hurt_kind_sourced` applique
  `CombatRules.getDamageAfterAbsorb` puis Résistance puis EPF, sans usure de
  l'armure (`LivingEntity.hurtArmor` est vide chez `Mob`). `DamageKind::Water`
  (noyade, gel, eau sensible) ignore l'armure.
- **Eau waterloggée** (`world/fluid/mod.rs`, `physics/player.rs`,
  `entity/mob.rs`, `entity/mod.rs`, `app/gameplay.rs`, `app/mobs.rs`) :
  nouveau `fluid::is_water_state` utilisé par `PlayerPhysics::water_state`,
  `landed_in_water`, `Mob::in_water`, `world_pos_in_water`, les buts
  grenouille/tortue/strider, la monture, l'item au sol et la détection d'eau
  du joueur (`update_environment`, statistiques de sprint, yeux). Une dalle
  ou un escalier `waterlogged=true` compte désormais comme source d'eau.
- **Riposte des animaux apprivoisés** (`app/gameplay.rs`) : un coup de mêlée
  réussi du joueur renseigne `AiState::owner_last_hurt_mob` (identifiant de la
  cible + horodatage du tick monde) sur tous les animaux apprivoisés, ce qui
  active réellement `OwnerHurtTargetGoal`.
- **Tests** : `foudre_transformations_et_degats_vanilla`,
  `armure_des_mobs_reduit_les_degats_et_epf`,
  `eau_waterlogged_compte_pour_la_nage_du_joueur`,
  `eau_waterlogged_reconnue_par_les_mobs`,
  `coup_joueur_alimente_owner_last_hurt_mob` ; suites `entity::mob::tests`
  (206/206 avant eau, tests ciblés après), `physics::player::tests` (61/61),
  `lightning` (18/18), `creeper` (11/11), `waterlog` (16/16).
- **Écarts restants** : `NoAI`/nom personnalisé ne sont pas des champs de
  `Mob` (la conversion en place conserve le NBT brut) ; pas encore
  d'`invulnerableTime`/i-frames sur `Mob` ; `DamageKind::Generic` regroupe
  feu/lave/cactus (armure appliquée) et cramming/wither/poison (qui
  l'ignorent chez Vanilla) et seuls les EPF Protection/Projectile sont
  distingués faute de types de dégâts dédiés ; l'AABB de fluide waterloggée
  (collision/nage fines) et la luminosité propre restent non modélisées.

### IA : squelettes évitent le soleil, striders rejoignent la lave
- **Squelette/Stray/Wither Skeleton** (`entity/ai/{mod,tables}.rs`,
  `entity/mob.rs`, `entity/ai/behaviors.rs`) : `RestrictSunGoal` (priorité 2)
  et `FleeSunGoal` 1.0 (priorité 3) ajoutés dans l'ordre Vanilla d'
  `AbstractSkeleton.registerGoals`. `RestrictSun` active
  `PathNavigation::avoid_sun` le jour sans casque (`GroundPathNavigation.
  trimPath` : tronque le chemin au premier nœud à ciel ouvert depuis un
  départ ombragé) ; `FleeSun` cherche un abri (`getHidePos` : 10 essais
  ±10/±3/±10, ciel non visible et `getWalkTargetValue < 0`) et suit la cible
  tant que le chemin reste actif. `walk_target_value` implémente
  `Monster.getWalkTargetValue` (`0,5 − getLightLevelDependentMagicValue`)
  pour les mobs de catégorie `Monster`.
- **Strider** : `StriderState::go_to_lava` (`MoveToBlockState`),
  `StriderGoToLavaGoal` priorité 4 (MoveToBlock 1.0/8/2, lave au bloc cible
  avec dessus franchissable LAND, recalcul toutes les 20 ticks, arrêt dès
  `isInLava`) ; `PathNavigation::walk_on_lava` (vrai pour le strider dans
  `AiState::new`) rend la lave franchissable et support valide dans
  `pathfinding.rs` (`StriderPathNavigation.hasValidPathType`/
  `isStableDestination`, `aabb_blocked` ignore les collisions de lave,
  nœud de surface de lave admissible), sans toucher au chemin des mobs
  terrestres.
- **Tests** : `lave_strider_et_evitement_du_soleil`,
  `squelette_restrict_sun_et_strider_go_to_lava` ; suites `pathfinding`
  (19/19), `squelette` (13/13), `strider` (12/12), `entity::ai::` (31/31).
- **Écarts restants** : `FleeSunGoal` ne tient pas compte du `getForcedSun`
  ni des casques enchantés (aucun enchantement n'y influe en 1.20.1) ;
  `RestrictSun` ne modélise pas `GoalUtils.hasGroundPathNavigation` plus fin
  que `!has_flying_move_control` ; le strider utilise toujours
  `StriderMoveControl` générique et ne pousse pas les entités sur la lave.

### Piston : butin des blocs détruits, bornes de construction et têtes orphelines
- **Butin des blocs `DESTROY`** (`redstone/piston.rs`, `redstone/mod.rs`,
  `redstone/integration.rs`, `world/world.rs`, `app/frame.rs`) : nouveau hook
  `RedstoneWorld::piston_drop_block` appelé par `move_structure` avant la mise
  en air de chaque bloc détruit (`PistonBaseBlock.moveBlocks` →
  `dropResources`) ; l'adaptateur l'empile dans
  `World::pending_piston_drops` (`take_piston_drops`), drainé par l'app qui
  crée les vrais items via `spawn_drops_state` (plantes, torches, redstone…).
  Les blocs poussés dans le néant ne disparaissent plus sans butin.
- **Bornes de construction** : `RedstoneWorld::min_build_y`/`max_build_y`
  (0 et `height - 1` du monde réel) vérifiés dans `pushable`
  (`PistonBaseBlock.isPushable`) y compris les refus aux extrémités (pousser
  vers le bas depuis `minBuildHeight`, vers le haut depuis
  `maxBuildHeight - 1`) ; `StructureResolver` transmet désormais la position
  testée à `pushable` (départ, chaîne collante, front, branchements et
  traction). La bordure du monde reste un écart documenté.
- **Têtes orphelines** : nouvelle branche `Kind::PistonHead` dans
  `neighbor_update` (`piston_head_neighbor_update`, `PistonHeadBlock.
  canSurvive`/`updateShape`) : une tête dont la base étendue/`moving_piston`
  a disparu est retirée. Casser la tête elle-même retire la base étendue
  correspondante (`PistonHeadBlock.onRemove`, `app/gameplay.rs`) avec butin
  hors créatif et notifications redstone/re-maillage.
- **Tests** : `piston_butin_bornes_et_tete_orpheline`,
  `piston_bornes_et_butin_dans_le_monde_reel` ; suite `redstone::` 98/98.
- **Écarts restants** : bordure du monde non vérifiée dans le noyau ;
  `moving_piston` toujours ni solide ni maillé ; bloc poussé dans un
  `DESTROY`/conflit en vol non modélisé ; blocs à block entity détruits par
  piston sans objet (aucun n'est `DESTROY`).

### Redstone : déclencheurs sensibles aux entités, wagonnets sur rails et détecteur de lumière
- **Plaques de pression et fils de déclenchement** (`redstone/mod.rs`,
  `redstone/integration.rs`, `app/frame.rs`, `app/mobs.rs`) : nouveau
  `RedstoneWorld::all_trigger_contacts` et `process_entity_triggers`
  (`Entity.checkInsideBlocks`) appelés par `World::tick_redstone` avant les
  ticks planifiés. L'app publie avant chaque `World::tick` un instantané
  (`App::publish_redstone_entity_snapshots`) des mobs vivants, items, armor
  stands, bateaux, wagonnets et projectiles (AABB Vanilla ; chauves-souris et
  armor stands marqueurs `isIgnoringBlockTriggers()` exclus). Les plaques
  pondérées comptent alors réellement les entités présentes (or/fer), les
  plaques pierre/pierre noire n'acceptent que les vivants, les plaques bois
  tout le monde, et les fils de déclenchement (pièges des temples de la
  jungle inclus) s'activent au passage puis se relâchent par leurs ticks
  planifiés (20/10 ticks). Suppression de l'ancien forçage joueur-seul
  `update_pressure_plates`/`last_pressure_plate` (qui saturait les plaques
  pondérées à 15).
- **Rails détecteurs/activateurs avec wagonnets** : `Minecart` mémorise
  `rail_pos` ; `tick_vehicles` appelle `World::redstone_minecart_pass`
  (`on_minecart_pass`) pour les rails détecteurs et activateurs traversés.
  Sondes thread-local `MinecartProbe` publiées par l'app
  (`set_minecart_probes`) : `minecart_on_rail` (AABB 0,98 × 0,7), sortie
  analogique des wagonnets-coffres/entonnoirs (`minecart_analog_output`,
  `signal_from_slots`) ; le rail détecteur écrit `powered=true` et reste
  alimenté tant que le wagonnet est présent (re-vérification 20 ticks), puis
  retombe. L'effet activateur (amorçage TNT, désactivation entonnoir) reste
  appliqué par `Minecart::tick` qui lit `powered`.
- **Détecteur de lumière du jour** : clic droit branché
  (`DaylightDetectorBlock.use` → `World::redstone_cycle_daylight` →
  `cycle_inverted`, `mayBuild` requis) ; `sun_angle` lit l'heure Vanilla
  réelle (`environment::time_of_day` × 2π, défaut midi 0,0) et
  `sky_darken` applique la formule `Level.updateSkyBrightness`
  (`(1 − d2 × d0 × d1) × 11`, pluie `d0 = 1 − 5/16`, orage non exposé = 1,0).
  La puissance suit désormais progressivement l'angle du soleil au lieu de
  sauter de 0 à 15.
- **Tests** : `process_entity_triggers_declenche_plaques_et_fils`,
  `rails_detecteurs_et_wagonnets_du_monde_reel`,
  `detecteur_lumiere_clic_et_angle_solaire_reel` ; suite complète
  4556 passés sur 4557 (l'unique échec
  `villageois_ramassage_et_trade_with_villager_dans_update_mobs` est un
  flaky parallèle, vert seul en 2,4 s).
- **Écarts restants** : la forme des rails n'est toujours pas recalculée
  automatiquement (`RailState`) ; pas de `canPlaceAt` pour poudre/torche sans
  support ; les wagonnets-restes (spawner/commande) n'ont pas de sortie
  analogique propre ; le joueur n'est pas marqué spectateur dans
  `all_trigger_contacts` (le mode spectateur n'a pas de collision, mais ses
  contacts ne sont pas filtrés par le noyau).

### Tortue : objectifs complets, ponte et persistance (`Turtle.java`)
- **Objectifs IA** (`entity/ai/mod.rs`, `ai/tables.rs`, `entity/mob.rs`) :
  `TurtleLayEgg` (priorité 1, `MoveToBlockGoal` 1.0/16 : cible sable + air
  au-dessus, compteur `layEggCounter`, pose d'un bloc `turtle_egg` 1..=4,
  son `entity.turtle.lay_egg`, `GameEvent.BlockPlace`, `setHasEgg(false)` puis
  `inLove = 600`), `TurtleGoToWater` (priorité 3, portée 24, vitesse bébé 2.0,
  `verticalSearchStart = -1`), `TurtleGoHome` (priorité 4 : `HasEgg` ou
  1/350 puis distance au nid > 64, cibles aléatoires `DefaultRandomPos`
  vers le nid, `stuck`, 300 ticks près du nid) et `TurtleTravel` (priorité 7,
  exploration aquatique ±512 avec contrôle des chunks chargés à ±34).
  `TurtleRandomStroll` passe par l'intervalle 100 et les gardes Vanilla
  (`!inWater && !goingHome && !hasEgg`).
- **Navigation et cibles** : `TurtleState` porte `home_pos`, `travel_pos`,
  `going_home`, `travelling`, les `MoveToBlockState` de ponte/eau et la cible
  de navigation ; `behaviors::default_random_pos_towards_scored` reproduit
  `DefaultRandomPos.getPosTowards` (10 candidats, stabilité tortue, score
  `Turtle.getWalkTargetValue` eau/sable/coût lumineux).
- **Reproduction** : `Turtle.TurtleBreedGoal` (pas de bébé direct :
  `HasEgg = true`, âges 6000, XP Vanilla) et `canFallInLove` refusé pour une
  tortue porteuse d'un œuf ; `Sniffer.spawnChildFromBreeding` dépose un item
  `sniffer_egg` et joue `block.sniffer_egg.plop` (pitch
  `(rand − rand)·0,2 + 0,5`), sans bébé direct.
- **Spawn et persistance** : `HomePos` initialisé à la position du bloc au
  spawn (`Turtle.finalizeSpawn`), `SavedMob.turtle` (`SavedTurtle`), NBT Java
  `HomePosX/Y/Z`, `TravelPosX/Y/Z` et `HasEgg` en import/export.
- **Tests** : `tortue_objectifs_ponte_et_persistance`,
  `tortue_et_sniffer_reproduction_par_oeuf`.
- **Écarts restants** : `Turtle.aiStep` `levelEvent(2001)` (particules de
  ponte) non émis ; `TurtleMoveControl`/`Turtle.travel` (vitesses et poussée
  aquatique propres) non différenciés du déplacement générique ; pas de
  `TurtleGoToWater`/`GoHome`/`Travel` synchronisés (états runtime seulement) ;
  `ZombieAttackTurtleEggGoal` non porté (les zombies n'écrasent pas les œufs).

### Œufs de tortue et de Sniffer (`TurtleEggBlock`, `SnifferEggBlock`)
- **Bloc `turtle_egg`** (`world/block/turtle_egg.rs`) : propriétés `eggs` 1..=4
  et `hatch` 0..=2, formes `ONE_EGG_AABB`/`MULTIPLE_EGGS_AABB`, support
  `#minecraft:sand`, empilement au clic droit (plafond 4, accroupi exclu),
  random tick fidèle (`getTimeOfDay` dans `(0,65 ; 0,69)` ou 1/500, sons
  `entity.turtle.egg_crack`/`egg_hatch` avec pitch aléatoire, éclosion en
  `eggs` bébés tortues `age = -24000` et `HomePos = pos`), `onPlace`,
  `playerDestroy` (`decreaseEggs` : tas décrémenté/restauré, son
  `entity.turtle.egg_break`), écrasement `stepOn` (1/100, accroupi exclu) et
  chute `fallOn` (1/3, zombies exclus) avec `canDestroyEgg` (tortue/chauve-
  souris exclus, `mobGriefing` requis hors joueur).
- **Bloc `sniffer_egg`** (`world/block/sniffer_egg.rs`) : `hatch` 0..=2,
  `SHAPE`, boost par `moss_block` (`#minecraft:sniffer_egg_hatch_boost`),
  planification `4000`/`8000 + rand(300)` ticks à la pose, fissure puis
  éclosion (`block.sniffer_egg.crack`/`hatch`) d'un bébé Sniffer
  (`setAge(-48000)`, lacet aléatoire).
- **Intégration** : `World::pending_egg_spawns` (`EggSpawn`) consommé par
  `App::spawn_pending_egg_spawns` (appelé dans `update_mobs`) ; `place_block`
  gère l'empilement des œufs, la pose (`on_place`) et la casse restaurée
  (`modified_blocks` = état restant) ; `update_environment` applique
  `stepOn`/`fallOn` du joueur ; `environment::set_time_of_day` /
  `dimension_time_of_day` alimentent l'heure Vanilla ; tag
  `sniffer_egg_hatch_boost` ajouté à `world/gen/tags.rs`.
- **Tests** : `turtle_egg` (7), `sniffer_egg` (3),
  `oeufs_de_tortue_pose_casse_et_eclosion_dans_app`.
- **Écarts restants** : particules `levelEvent(2005)`/`2001`/`3009` non
  émises ; `mobs` (hors joueur) n'appellent pas encore `stepOn`/`fallOn` sur
  les œufs (seul le joueur écrase) ; le bloc `turtle_egg` reste un cube de
  collision générique (pas de forme fine dans le moteur physique).

### Alambic : potions consommables et transferts (hoppers, goutteurs, wagonnets-entonnoirs)
- **Tag `Potion` des fioles** : `BrewedPotion::registry_name`/`potion_meta` et
  `from_item_meta` (relit `Potion` avec `long_`/`strong_`, eau par défaut si
  absent/inconnu ; `from_item_meta` remplace le repli « eau » de `stations`).
  `Container::slot_meta` dérive désormais une métadonnée possédée pour les
  fioles de l'alambic ; `set_slot_meta` met à jour la potion brassée, le
  transfert rapide (`quick_move`) et le clic (`reconcile_click_meta`)
  propagent le tag. Corrige un bug visible : une potion brassée sortie de
  l'alambic (curseur, inventaire, shift-clic) était une `potion` sans
  `Potion` et ne donnait aucun effet à la boisson.
  `station_set_slot` ne rétrograde plus une fiole existante en eau lors des
  réécritures globales de `quick_move`.
- **Faces et emplacements Vanilla** : `SLOTS_FOR_UP` (`[3]`),
  `SLOTS_FOR_DOWN` (`[0,1,2,3]`), `SLOTS_FOR_SIDES` (`[0,1,2,4]`),
  `can_place_in_slot` (`PotionBrewing.isIngredient`, poudre de blaze,
  fioles vides), `insert_item_into_slots` (empilement ingrédient/carburant) et
  `take_item_from_slot` (tag `Potion` sur les fioles) dans `container::brewing`.
- **Hoppers** (`world/block_entity/hopper.rs`) : poussée dans un alambic dans
  la direction `facing` (face opposée) et aspiration depuis un alambic
  au-dessus (`SLOTS_FOR_DOWN`, slot 3 uniquement bouteille de verre), avec
  priorité sur les wagonnets/items comme `getContainerAt` ; un alambic
  au-dessus bloque aussi le repli sur les `ItemEntity`. Métadonnée `Potion`
  conservée dans la table du hopper.
- **Wagonnet-entonnoir** : même détection d'un alambic au-dessus et
  prélèvement d'un exemplaire avec `Potion` conservé dans
  `inventory_meta`.
- **Goutteur** : insertion dans un alambic devant selon la face opposée au
  `facing` ; refus sans éjection (la pile reste dans le goutteur) ; tag
  `Potion` de la pile source transmis.
- **Tests** : `potion_meta_allers_retour_noms_registre`,
  `potion_brasse_conserve_son_effet_jusqu_a_la_consommation`,
  `brewing_quick_move_and_state_round_trip` (métadonnées),
  `hopper_pousse_et_aspire_l_alambic_avec_potion`,
  `wagonnet_entonnoir_aspire_l_alambic`,
  `dropper_insere_dans_l_alambic_selon_la_face`.
- **Écarts restants** : métadonnées d'ingrédient/carburant non conservées ;
  fiole de verre vide non représentable ; potions personnalisées
  (`CustomPotionEffects`) non portées par `BrewedPotion` ; le goutteur ne
  transmet pas la face aux autres conteneurs `WorldlyContainer` (comportement
  antérieur inchangé).

### Animations : coup de mêlée des mobs (`swingTime` / `attackAnim`)
- **`LivingEntity.swing` / `updateSwingTime` / `getAttackAnim`** portés sur
  `Mob` : champs `swing_time`, `swinging`, `attack_anim`, `o_attack_anim` ;
  amorce `-1` puis incrément par tick, remise à zéro à
  `getCurrentSwingDuration()` (6 ticks, `6 − (1 + amp)` avec Haste,
  `6 + (1 + amp) × 2` avec Mining Fatigue), réamorçage refusé dans la
  première moitié (`swingTime >= duration / 2`).
- **Déclenchement** : `Mob::melee_attack_damage` remplace les appels aux
  dégâts de mêlée des mobs (`MeleeAttackGoal.checkAndPerformAttack` /
  `MeleeAttack` : `swing(MAIN_HAND)` avant `doHurtTarget`) — mêlée générique,
  golem de fer, ravager, loup, zombie, piglin/brute, chèvre, blaze, slime,
  axolotl, warden (branche `MeleeAttack` ; le sonic boom ne balance pas).
- **Rendu** : `EntityAnimationState::attack_ticks` alimenté depuis
  `attack_anim` / `attack_anim_at(partial)` (les modèles humanoïdes, zombies,
  squelettes, illagers et piglins utilisent déjà l'API).
- **Test** : `animation_coup_de_melee_swing_time`.
- **Écarts restants** : les attaques scriptées hors mêlée (projectiles,
  souffle, langue de grenouille) ne déclenchent pas de swing ; `swing()`
  n'est pas persisté en NBT (comme un état d'animation Vanilla) ; le
  `LeftHanded` des mobs n'est toujours pas modélisé.

### Entonnoirs : block entity non conteneur ignoré et double coffre du wagonnet-entonnoir
- **`HopperBlockEntity.getContainerAt`** : un block entity au-dessus qui
  n'implémente pas `Container` (panneau, générateur, cloche, table
  d'enchantement…) n'est plus traité comme un conteneur vide ; le hopper
  retombe sur le wagonnet conteneur puis sur les `ItemEntity` de
  `Hopper.SUCK`, comme Vanilla (`container == null`).
- **Wagonnet-entonnoir** : nouvelle API
  `hopper::hopper_minecart_suck_with_world` (l'ancienne reste un wrapper sans
  monde) ; un double coffre au-dessus est résolu par sa moitié partenaire
  (`ChestBlock.getContainer` → clé canonique 54 slots, `take_chest`/
  `store_chest`), y compris depuis la moitié est. `App` transmet le monde au
  tick des wagonnets.
- **Tests** : `non_container_block_entity_above_falls_back_to_items`,
  `minecart_hopper_resolves_double_chest_partner`.
- **Écarts restants** : un alambic au-dessus (état géré hors registre
  générique) n'est pas reconnu comme conteneur par cette liste ; l'aspiration
  `entityInside` d'un item traversant `Hopper.SUCK` quand un conteneur
  existe reste couverte par le seul passage `suckInItems`.

### Commandes : `/spectate [<target> [<player>]]` (SpectateCommand)
- **Commande** : enregistrée avec les trois formes Vanilla ; erreurs
  `commands.spectate.self`, `commands.spectate.not_spectator`,
  `argument.entity.notfound.player` (cible `player` non joueur ou source non
  joueur), succès `success.started`/`success.stopped`. Sans cible, détache la
  caméra ; quitter le mode spectateur la détache aussi
  (`ServerPlayer.setCamera`).
- **Caméra** : `App.spectate_target` (`CommandEntity`) ; `.Camera.setup`
  utilise les yeux et la direction de visée de l'entité ciblée (mob interpolé
  via `prev_position`/`prev_yaw`/`head_pitch`, bateau, wagonnet), avec la vue
  F5 relative à la cible ; une cible disparue retombe sur le joueur.
- **Rendu spectateur** : le joueur n'est plus dessiné (corps ni bras 1ʳᵉ
  personne) en mode spectateur, comme `PlayerRenderer.render`
  (`isSpectator()`) et `GameRenderer.renderItemInHand`.
- **Tests** : `spectate_cible_et_arret`,
  `spectate_camera_pose_suit_la_cible`.
- **Écarts documentés** : un seul joueur local (`player` doit désigner le
  joueur local) ; hauteur des yeux des mobs `kind.height() × 0,85` et tangage
  `head_pitch` ; véhicules sans interpolation et wagonnet sans lacet.

### Entonnoirs : aspiration d'un conteneur-entité au-dessus (`getContainerAt`)
- **`HopperBlockEntity.getContainerAt` (branche entité)** : quand aucun block
  entity conteneur n'est présent au-dessus d'un hopper de bloc,
  `suck_in_items` cherche un wagonnet `Container` (`chest_minecart`,
  `hopper_minecart`, `furnace_minecart`) dont l'AABB `0,98 × 0,7` intersecte
  le cube `[x, x+1] × [y+1, y+2] × [z, z+1]`. Contrairement à l'ancien écart,
  le hopper aspire un exemplaire par transfert (métadonnées `ItemMeta`/NBT
  brut conservées) ; plusieurs candidats sont tirés via `World::fluid_rng`
  (équivalent `level.random`), et un conteneur-entité présent supprime le
  repli sur les `ItemEntity` comme Vanilla (`container != null`).
- **Tick unifié** : `BlockEntity::tick_with_world_items_carts` et
  `block_entity::tick_all_with_world_items_and_carts` (les anciennes API
  restent des wrappers sans wagonnets) ; `App::tick_block_entities` transmet
  `self.worlds.minecarts`. Le block entity conteneur au-dessus garde la
  priorité sur le wagonnet.
- **Test** : `sucks_from_container_minecart_above` (coffre wagonnet,
  hors cube, wagonnet fourneau, priorité du coffre de bloc).
- **Écarts restants** : un block entity **non conteneur** au-dessus (panneau,
  générateur…) est encore traité comme un conteneur vide sans repli sur les
  entités/items ; le wagonnet-entonnoir ne résout toujours pas la moitié
  canonique d'un double coffre au-dessus.

### Orage : cible entité vivante dans `findLightningTargetAround`
- **`ServerLevel.findLightningTargetAround`** : après la redirection par le
  paratonnerre POI, l'AABB `(colonne MOTION_BLOCKING .. haut du monde)`
  gonflée de 3 blocs collecte les entités vivantes dont la `blockPosition` est
  à ciel ouvert (`canSeeSky`), puis l'une d'elles est tirée par
  `random.nextInt(list.size())` et sa `blockPosition()` devient la cible de
  l'éclair (sinon repli sur la colonne, avec le décalage `above(2)` en bas du
  monde).
- **`entity::lightning`** : `LightningTargetCandidate` (blockPosition + AABB)
  et `find_lightning_target_around_with_candidates` /
  `try_spawn_with_candidates` ; l'API historique
  `find_lightning_target_around`/`try_spawn` reste un wrapper sans candidat.
- **`app::mobs::tick_lightning`** : fournit le joueur vivant non mort et les
  mobs vivants (AABB réelle) comme candidats ; un éclair peut donc frapper un
  mob ou le joueur sur une colonne voisine à ≤ 3 blocs, comme Vanilla.
- **Tests** :
  `cible_entite_vivante_a_ciel_ouvert_dans_l_aabb_gonflee_de_3` (candidat
  proche, hors AABB, sous plafond, tirage entre plusieurs candidats).
- **Écarts documentés** : le haut de l'AABB est fixé à 383 (stockage moteur) ;
  la sélection utilise le PRNG xorshift du moteur au lieu de `RandomSource`
  Java ; l'AABB d'entité est approchée par celle fournie par l'app (le joueur
  n'a pas de tableau d'entités dans `World`) ; les candidats sont ceux connus
  de l'app (mobs + joueur), pas d'autres entités vivantes.

### Wither : destruction des blocs (`destroyBlocksTick`, `wither_immune`, butin et son)
- **`WitherBoss.customServerAiStep`** : le compteur `destroy_blocks_ticks`
  (réarmé à 20 ticks par `WitherBoss.hurt` tant qu'il est à zéro) émet
  désormais `BossEvent::DestroyBlocks { center }` au tick où il atteint zéro.
- **Application dans `app::mobs`** : sous la règle `mobGriefing`, le volume
  `3×3×4` (`x/z = floor(pos) ± 1`, `y = floor(pos) ..= +3`) est parcouru ;
  chaque bloc non-air hors du tag `BlockTags.WITHER_IMMUNE`
  (`barrier`, `bedrock`, blocs de commande, `end_portal`/`end_gateway`,
  `structure_block`, `jigsaw`, `light`, `moving_piston`,
  `reinforced_deepslate`) est retiré comme `Level.destroyBlock(pos, true,
  wither)`. Les drops de table hors outil et les contenus de block entities
  (coffres, shulker, alambic, jukebox…) tombent sous `doTileDrops`, les
  moitiés de double coffre sont résolues ; `doTileDrops=false` retire les
  blocs et leurs états sans butin.
- **Son** : `levelEvent(1022)` joue `entity.wither.break_block` (source
  hostile, volume 2,0, pitch `(rand − rand) × 0,2 + 1`) dès qu'au moins un
  bloc a été détruit.
- **Tag** : `minecraft:wither_immune` ajouté à `world::gen::tags` (liste
  officielle 1.20.1).
- **Tests** : `wither_damage_arms_and_emits_destroy_blocks_after_20_ticks`,
  `wither_destroy_blocks_tick_decrements_vers_zero`,
  `wither_destroy_blocks_respecte_wither_immune_et_butin`.
- **Écarts restants** : `levelEvent(1022)` est joué sans le random client
  (pitch `rand − rand` du PRNG d'app) ; les crânes du Wither ne déclenchent
  toujours pas d'explosion de blocs (écart documenté dans `entity/boss.rs`) ;
  l'événement de jeu `BlockDestroy`/particules de casse par le Wither ne sont
  pas émis ; `GameRules.doMobGriefing` est lu avant la boucle de boss (comme
  le reste de la boucle).

### Orage : piège à squelettes (`SkeletonHorse` / `SkeletonTrapGoal`)
- **Apparition dans l'orage** : `app::mobs::tick_lightning` reproduit la
  branche `ServerLevel.tickChunk` : si `doMobSpawning`, difficulté locale
  (`ui::hud::difficulty_instance`, `inhabited_time = 0`, phase de lune
  courante) et tirage `rand01 < difficulté × 0,01` avec un bloc cible qui
  n'est pas un paratonnerre, l'éclair devient `visualOnly` et un
  `SkeletonHorse` `SkeletonTrap` est créé au bloc cible (`setAge(0)`).
- **Déclenchement (`SkeletonTrapGoal`)** : `App::trigger_skeleton_traps`,
  appelé chaque tick de mobs après la boucle, détecte un cheval-squelette
  piégé à ≤ 10 blocs d'un joueur vivant non spectateur ; il consomme le
  piège (`setTrap(false)`, `setTamed(true)`, `setAge(0)`), joue un éclair
  `visualOnly` à sa position et fait apparaître **quatre squelettes montés**
  (le cheval piégé + 3 chevaux-squelettes invoqués poussés par
  `triangle(0, 1,1485)`), chaque squelette équipé d'un arc et d'un casque en
  fer enchantés par `EnchantmentHelper.enchantItem` (niveau
  `5 + multiplicateur × rand(18)`, tirage séparé main/tête, `persistenceRequired`).
  Les cavaliers squelettes utilisent `RangedBowAttackGoal` via `tick_rider`.
- **Expiration** : `SkeletonHorse.aiStep` (`trapTime++ >= 18 000` → discard)
  porté dans `Mob::tick_ctx_with_view`.
- **Persistance** : champs `skeleton_trap`/`skeleton_trap_time` dans `Mob`,
  `SavedMob` (JSON natif, `serde(default)` pour les anciens saves) et NBT Java
  `SkeletonTrap`/`SkeletonTrapTime` (lecture/écriture via `apply_variant_nbt` /
  `mob_entity_nbt`).
- **Tests** : `piege_squelette_declenche_embuscade_et_expire`,
  `skeleton_horse_trap_nbt_roundtrip`,
  `skeleton_horse_trap_roundtrip_natif`.
- **Écarts restants** : `invulnerableTime = 60` des squelettes/chevaux
  invoqués n'a pas de champ moteur (même écart que `LivingEntity.hurt` des
  mobs) ; le tirage `nextDouble()` est approché par `rand01` (f32) ; la
  difficulté locale utilise `inhabited_time = 0` ; le cheval piégé initial
  n'est pas marqué `persistenceRequired` (comme Vanilla) et les chevaux
  invoqués partent à la même position avec la poussée en vitesse.

### Orage : redirection des éclairs vers les paratonnerres
- **`ServerLevel.findLightningRod` / `findLightningTargetAround`** portés dans
  `entity::lightning` : la cible de l'éclair utilise désormais la heightmap
  `MOTION_BLOCKING` **réelle** des chunks chargés (repli générateur si chunk
  absent), puis cherche le POI `LIGHTNING_ROD` le plus proche à ≤ 128 blocs
  dont le `y` est exactement `WORLD_SURFACE - 1` (bloc non-air le plus haut de
  sa colonne) et frappe `rod.above(1)` ; un paratonnerre recouvert ou hors
  rayon est ignoré.
- **POI `LIGHTNING_ROD`** : `World::set_state_world_no_update` crée le POI à
  la pose d'un `lightning_rod` et le retire quand le bloc change (hook
  équivalent `ServerLevel.onBlockStateChange`, couvre pose joueur, `/setblock`,
  structures et import).
- `isRainingAt` lit la hauteur de surface réelle de la colonne cible.
- **Tests** : `paratonnerre_poi_redirige_la_cible_de_la_foudre` (POI créé à la
  pose, redirection `above(1)`, limite 128 blocs, paratonnerre recouvert
  ignoré, POI retiré à la casse).
- **Écarts restants** : la sélection d'une entité vivante à ciel ouvert dans
  `findLightningTargetAround` n'est pas portée (cible = colonne ou
  paratonnerre) ; le test de visibilité du ciel reste approché par la hauteur
  de surface.

### Blocs de commande : ouverture de l'éditeur au clic droit
- **`CommandBlock.use` câblé** dans `app/gameplay.rs::use_block` : un clic
  droit sur `command_block`, `chain_command_block` ou `repeating_command_block`
  par un joueur créatif/op (`canUseGameMasterBlocks`) ouvre `CommandBlockEditScreen`
  (`App::open_command_block_editor_with_world`, variante sans re-lock du monde
  pour éviter le deadlock) ; en survie/aventure le clic reste `PASS`.
- L'état du bloc est créé à la demande dans `World.command_blocks`
  (`data_for_state`) pour un bloc importé ou édité hors pose, puis relu par
  l'éditeur ; `Done` applique commande, sortie, mode, conditionnel et
  Always Active comme avant.
- **Test** : `clic_droit_bloc_commande_ouvre_editeur_en_creatif` (survie :
  PASS, créatif ouvre l'éditeur, création de l'état, modification appliquée).
- **Écart restant** : le paquet de retour `advMode.setCommand.success` n'est
  toujours pas émis côté chat ; `/setblock` et import créent l'état comme
  documenté dans `world/command_block.rs`.

### Commandes Vanilla 4e passe : `/defaultgamemode`, `/stopsound`, `/spreadplayers`
- **`/defaultgamemode <gamemode>`** : `DefaultGameModeCommands` ; en solo le
  mode par défaut est appliqué au joueur local (`set_game_mode`, persistance
  `level.json` existante), message `commands.defaultgamemode.success` et
  retour = nombre de joueurs changés (comme Vanilla, message toujours émis).
- **`/stopsound <targets> [* <sound> | <source> [<sound>]]`** :
  `StopSoundCommand` complet (10 sources `SoundCategory`, `*` sans source,
  nom `ResourceLocation` normalisé `minecraft:`), messages Vanilla ; côté audio,
  `AudioEngine` suit désormais les instances one-shot/continues
  (`TrackedSound`, purge des terminées) et `stop_sounds` coupe par catégorie
  et/ou nom, musique (`stop_music`), disque (`stop_jukebox`) et boucles
  d'ambiance/sous-marines ; `stop_all` vide aussi les instances suivies.
- **`/spreadplayers <center> <spreadDistance> <maxRange> [under <maxHeight>]
  <respectTeams> <targets>`** : module pur `command::spreadplayers` portant
  `createInitialPositions`, `spreadPositions` (10 000 itérations max, `d0`
  minimum, bornes du carré, re-tirage des positions non sûres), `getSpawnY`
  (poche d'air au-dessus d'un solide depuis `maxHeight + 1`), `isSafe` (bloc
  ni liquide ni feu sous `maxHeight`) et `LegacyRandomSource` ; exécuteur
  `SpreadPlayersCommand` (cible `EntityArgument.entities`, `respectTeams` via
  l'équipe du joueur/`None` pour les non-joueurs, téléportation
  `x+0.5 / spawnY / z+0.5` joueur, mobs, bateaux et wagonnets, messages de
  succès/échec `%.2f`).
- **Écarts documentés** : `/defaultgamemode` ne distingue pas
  `forcedGameType`/serveur multijoueur ; `/stopsound` cible uniquement le
  joueur local et ne peut arrêter que les sons suivis par le moteur (les
  sons synthétisés sans sink ou coupés avant le suivi ne le sont pas) ;
  `/spreadplayers` travaille en coordonnées locales du monde moteur
  (`minHeight = 0`, `maxHeight` par défaut 384), ne charge pas les chunks non
  chargés (air) et ne gère pas les passagers d'une monture téléportée.

### Animations des mobs restants : équidés, calmar, renard, lapin, tortue et ours polaire
- **`AbstractHorse`** (`HorseAnimState`) : drapeaux `Eating`/`Standing`/
  `MouthOpen`, compteurs `eatingCounter`/`mouthCounter`/`standCounter`/
  `tailCounter`/`sprintCounter` et animations `eatAnim`/`standAnim`/`mouthAnim`
  (avec leurs `*O`) portés depuis `AbstractHorse.aiStep`/`tick` ; repas d'herbe
  (bloc `grass_block` dessous, `random.nextInt(300)`), queue (`1/200`), soin
  `1/900`, cabrage `makeMad`/`standIfPossible` (lama/chameau exemptés),
  blessure `1/3` (`AbstractHorse.hurt`), `handleEating` ouvre la bouche ;
  `render_visuals`/`render_visuals_at` alimentent `horse_eat_animation`,
  `horse_stand_animation`, `horse_mouth_animation`, `horse_tail_counter`,
  interpolation comprise ; NBT `EatingHaystack` lu/écrit ; clear à la monte
  (`doPlayerRide`) et tick des animations en monte (repas désactivé).
- **Calmar** (`SquidState`) : `tentacleMovement`/`tentacleAngle`/
  `oldTentacleAngle`/`tentacleSpeed`/`speed`/`rotateSpeed` (`Squid.aiStep`) :
  bouclage `2π`, retirage `1/10` de `tentacleSpeed`, formules eau (`sin(f²π)`)
  et hors eau (`|sin|`), alimentation de `squid_tentacle_angle` interpolé.
- **Ours polaire** (`PolarBearState`) : `DATA_STANDING_ID` piloté par
  `PolarBearMeleeAttackGoal.checkAndPerformAttack` (portée `4 + largeur`,
  double portée, `attack_cooldown <= 10`), avertissement
  `entity.polar_bear.warning` (cooldown 40 ticks), interpolation client
  `0..6` → `polar_bear_standing_scale` ; `setStanding(false)` à l'arrêt du but.
- **Renard** (`FoxAnimState`) : `interestedAngle`/`crouchAmount` (+`*O`),
  réveil eau/orage/cible, `faceplanted`/`legMotionPos` (approximation par
  tick documentée), rendu `fox_head_roll_angle`/`fox_crouch_amount` interpolés ;
  NBT `Sitting`/`Crouching` lu/écrit en plus de `Sleeping`.
- **Lapin** (`RabbitAnimState`) : `jumpTicks`/`jumpDuration`/`jumping`,
  `startJumping` (10 ticks), saut au sol (`RabbitMoveControl` simplifié :
  délai 10 ticks après atterrissage) et `rabbit_jump_completion` interpolé.
- **Tortue** (`TurtleState`) : `hasEgg`/`layingEgg`/`layEggCounter`,
  `setHasEgg`/`setLayingEgg`, rendu `turtle_has_egg`/`turtle_laying_egg` ;
  NBT `HasEgg` lu/écrit.
- **Écarts documentés** : buts `Fox Faceplant/StalkPrey/Sleep` et
  `TurtleLayEggGoal` toujours hors sélecteur (états posés par API/NBT) ;
  `legMotionPos` avance par tick (0,67) au lieu de la frame de rendu ;
  hitbox dynamique de l'ours debout non mise à l'échelle ; délai de saut du
  lapin fixé à 10 ticks (vitesse de navigation non exposée) ; tick d'animation
  d'une monture pilotée hors `tick_vehicles` non couvert.
### Rendu : couche extérieure du noyé (`DrownedOuterLayer`)
- **`DrownedModel.createBodyLayer(CubeDeformation)`** : `drowned.rs` expose
  `create_body_layer(deformation)` (`HumanoidModel.createMesh` gonflé, puis
  bras/jambe gauches remplacés par des boîtes gonflées **non miroitées**) ;
  `build_outer()` construit la couche `0.25F` de `DrownedOuterLayer`.
- **`render::entity::entity_layers_ext`** : pour `ModelKind::Drowned`, ajoute
  après l'équipement la couche `drowned_outer_layer.png` avec sa propre
  géométrie gonflée (même pose/animations que le modèle de base, 7 cubes).
- **Écart documenté** : la couche utilise le rendu standard (pas de
  `RenderType.entityCutoutNoCull` distinct) ; les tests d'équivalence de
  géométrie historique excluent désormais `Drowned` comme `Enderman`, et un
  test dédié couvre la couche.

### Commandes Vanilla 3e passe : chat, liste, triggers et recettes
- **`/say`, `/me`, `/msg` (`/tell`, `/w`)** : `SayCommand`, `EmoteCommands` et
  `MsgCommand` avec `MessageArgument` (`GreedyString`, sélecteurs `@p`/`@s`/
  `@a`/`@e[…]` résolus en noms d'affichage), messages `chat.type.announcement`
  / `chat.type.emote`, et messages privés sortant + entrant gris italique
  (`ChatTypeDecoration`). Seul le joueur local existe (cible `@e`/inconnue =
  `argument.entity.notfound.player`).
- **`/list [uuids]`** : `ListPlayersCommand` (`commands.list.players`, max 8
  joueurs du serveur intégré, variante `uuids` via `ender_player_uuid`).
- **`/trigger <objective> [add|set <value>]`** + **`/scoreboard players
  enable`** : verrou `Score.locked` par entité/objectif dans
  `ScoreboardObjective` (`locked` sur tout nouveau score, libéré par
  `enable`, re-verrouillé à chaque `/trigger`), critère `trigger` obligatoire,
  erreurs `commands.trigger.failed.invalid`/`unprimed`, messages et valeurs de
  retour Vanilla.
- **`/recipe give|take <targets> <recipe|*>`** : `RecipeCommand` +
  `recipe_book::{forget, forget_all}` et `minecraft_data::recipe_by_id`
  (résolution `minecraft:<fichier>` ; `source()` couvre désormais aussi
  stonecutting et smithing), déblocage/oubli, compteurs et erreurs Vanilla
  (`recipe.notFound`, `commands.recipe.give.failed`/`take.failed`).
- **Écarts documentés** : messages de chat en texte simple (pas de composants
  JSON dans `MessageArgument`), sélecteur invalide laissé littéral au lieu
  d'une erreur de parse, pas de filtrage/signature ; `/list` ne connaît que le
  joueur local (pas de multijoueur) ; `/recipe *` parcourt les recettes du
  livre (`book_recipes`) et pas les recettes spéciales/campfire hors registre
  de livre.

### Rendu : câblage des états d'animation des mobs (`Mob::render_visuals`)
- **États serveur → rendu** : `render_visuals`/`render_visuals_at` alimentent
  enfin les champs d'`EntityAnimationState` déjà portés par les modèles :
  eau/sol/monture/véhicule/agressivité/`delta_movement`, Enderman
  (`carrying`/`creepy`), shulker (`peek` interpolé), abeille (`has_stung`,
  `roll` interpolé), chauve-souris (`resting`), phantom (décalage `getId()*3`),
  chèvre (cornes/`lowerHeadTick`), golem de fer (attaque/offrande), hoglin et
  zoglin (animation d'attaque), ravager (attaque/étourdissement/rugissement,
  cou), warden (pose/ticks/attaque/tentacules/cœur), sorcière
  (`witch_nose_tick_factor`), perroquet (`parrot_flying`), vex (`charging`),
  axolotl (`playing_dead`/rotation changée), pufferfish, etc.
- **Équipement et poses** : `has_main_hand_item`/`has_offhand_item`/
  `main_hand_bow`, `using_item` + `use_item_ticks`/`use_item_duration`
  (arc/arbalète 25 ticks/potion de sorcière), `ThrowSpear` du noyé au trident,
  poses d'illagers (`Pillager` arbalète tenue/armée, `Vindicator` attaque,
  `Evoker` incantation, chapeau de l'`Illusioner`) et de piglins
  (`DANCING`/`ADMIRING_ITEM`/`ATTACKING_WITH_MELEE_WEAPON`/arbalète).
- **Animations nouvellement simulées** : `AllayState` (`holding_item_ticks`,
  danse/rotation `spinning_ticks`) ; `CamelState` (`idleAnimationTimeout`
  avec RNG client dédié, `sit`/`sitPose`/`standup`/`dash`/idle dérivés des
  poses) ; `FrogState` (`jumpAnimationState`, croassement/langue/nage
  stationnaire avec `partialTick`) ; `SnifferState` (états keyframés
  Digging/Rising/Sniffing/FeelingHappy/Scenting/Searching) ;
  `GuardianState` (queue/épines lorentées + œil orienté vers la cible du
  faisceau, ticker client séparé).
- **`vehicle`** : un mob monté par le joueur local (équidés, chameau, cochon,
  strider) ou portant un cavalier mob (ravager) expose `isVehicle()` pour les
  rênes et les poses de monture (`app/frame.rs`).
- **Écarts restants documentés** : `attack_ticks` (swing `attackAnim`) sans
  compteur dans `Mob` ; états d'animation Fox/Rabbit/Squid/Turtle/PolarBear et
  `AbstractHorse` (`stand/eat/mouth/tailCounter`) non simulés ; mémoire de
  rotations Axolotl non persistée par le rendu ; œil du gardien sans cible =
  repos (pas de caméra dans `Mob`) ; `LeftHanded`/`parrot_party` non modélisés.

### Cochon et Strider : selle, monte, pilotage à l'objet et boost
- **Selles Vanilla** (`Saddleable` / `ItemBasedSteering`, `Pig.java`/
  `Strider.java`) : `Pig` et `Strider` adultes vivants acceptent la selle
  (`Saddle` booléen, son `entity.pig.saddle`/`entity.strider.saddle` volume
  0,5), se montent sellés à main vide (ou tout item non alimentaire non
  accroupi), et ne sont contrôlés que sellés **avec** `carrot_on_a_stick`/
  `warped_fungus_on_a_stick` en main principale ou secondaire
  (`getControllingPassenger`).
- **Pilotage** (`tickRidden`/`getRiddenInput`/`getRiddenSpeed`) : lacet =
  caméra, tangage ÷ 2, avance continue `(0,0,1)` (pas de WASD latéral),
  vitesse `MOVEMENT_SPEED × 0,225` (cochon) ou `× 0,35/0,55` selon
  suffocation (strider), multipliée par `ItemBasedSteering.boostFactor` ;
  hauteur du cavalier `Strider.getPassengersRidingOffset` (balancement de
  marche) et `height × 0,75` pour le cochon.
- **Boost** (`FoodOnAStickItem.use`) : clic droit en selle → `boost()` tire
  `boostTimeTotal = 140 + nextInt(841)` (PRNG d'entité), `tickBoost` et
  facteur `1 + 1,15·sin(t/τ·π)`, usure de 1 point (`hurtAndBreak(1)`,
  Solidité/Unbreakable), remplacement par une `fishing_rod` portant le même
  tag si l'objet casse ; hors boost réussi, `awardStat(ITEM_USED)` et PASS.
  `carrot_on_a_stick` (25) et `warped_fungus_on_a_stick` (100) ont désormais
  leur durabilité Vanilla dans `item_max_damage`.
- **Persistance / mort** : `Saddle` relu/écrit en NBT Java
  (`write_goal_nbt`/`apply_goal_nbt`) et donc dans `SavedMob.goal_nbt`
  (JSON natif + import/export), et un mob sellé lâche sa selle à la mort
  (`Saddleable.dropEquipment`, `doMobLoot`).
- **Rendu** : couche `SaddleLayer` (`pig_saddle.png`/`strider_saddle.png`)
  superposée au modèle dès `isSaddled()` (couvre aussi l'état `saddled` des
  chevaux/chameaux) ; `EntityAnimationState::saddled` est enfin alimenté par
  `Mob::render_visuals`.
- **Écarts documentés** : en monte, l'IA du cochon/strider reste suspendue
  comme pour les équidés (sans objet de pilotage la monture garde une vitesse
  nulle au lieu de divaguer) ; le passager d'un strider qui suffoque
  (`flag2` de `Strider.tick`) n'est pas modélisé ; les sons `eat`/`step_lava`
  ne sont pas joués.

### Strider : lave, suffocation et sensibilité à l'eau
- **Lave / suffocation** (`Strider.tick`/`floatStrider`) : `DATA_SUFFOCATING`
  vrai hors bloc de lave aux pieds/juste dessous (`#minecraft:strider_warm_blocks`
  = lave) et hors lave ; modificateur `MOVEMENT_SPEED` × 0,66 ; dans la lave,
  `onGround = true` au-dessus de la forme stable (hauteur 0,5) sans lave
  au-dessus, sinon `vitesse × 0,5 + 0,05` vertical ; monture suspendue : même
  calcul/tick de flottement dans `tick_vehicles`.
- **Eau / pluie** : `isSensitiveToWater` inflige 1 dégât `drown` par tick au
  strider dans l'eau ou sous la pluie (`isInWaterRainOrBubble`).
- **Sons** : profil audio `strider` (`entity.strider.ambient`/`hurt`/`death`/
  `step`), muet en tentation/panique avec `happy` 1/140 et `retreat` 1/60
  (`Strider.tick`).
- **Rendu** : texture `strider_cold.png` et tremblement `isShaking`
  (`cos(tickCount·3,25)·π·0,4` ajouté au lacet du corps) quand
  `isSuffocating()`, alimentés par `EntityAnimationState::strider_suffocating`.

### Explosions : source indirecte des boules de feu (`LargeFireball.onHit`)
- **`FireballExplosionEvent`** porte désormais `owner: Option<TntOwner>`
  (`Projectile.getOwner` : joueur ou `Mob(kind)`) ; `App::update_projectiles`
  transmet cette source à `explode_with_decay_source`/`explode_keep_blocks_source`
  (`Explosion.getIndirectSourceEntity` → `TntBlock.wasExploded`). Un TNT
  détruit par une boule de feu de Ghast/Blaze naît donc avec le bon
  propriétaire (attribution des dégâts/butin et héritage des chaînes de TNT).
- **Écarts restants documentés** : les explosions de l'app sans entité source
  indirecte vivante (cristal/pilier de l'End, wagonnet TNT, ancre de
  réapparition) restent `owner = None`, comme `getIndirectSourceEntity` en
  Vanilla ; le creeper ne déclenche pas d'explosion de blocs dans ce moteur.

### Seaux de mobs : capture et relâchement (poissons, axolotl, têtards)
- **Capture joueur** (`Bucketable.bucketMobPickup`, `AbstractFish`/`Axolotl`/
  `Tadpole`) : un **seau d'eau** cliqué sur une morue, un saumon, un poisson
  tropical, un poisson-globe, un axolotl ou un têtard vivant produit le seau
  de mob correspondant (`cod_bucket`, `salmon_bucket`,
  `tropical_fish_bucket`, `pufferfish_bucket`, `axolotl_bucket`,
  `tadpole_bucket`), joue `item.bucket.fill_fish`/`fill_axolotl`/
  `fill_tadpole`, retire l'entité et déclenche `filled_bucket` (avancement
  `husbandry/tactical_fishing`, `axolotl_in_a_bucket`).
- **Relâchement** (`MobBucketItem.use`) : vide le seau dans la portée de
  5 blocs en posant une source d'eau (waterlogging d'un bloc compatible,
  évaporation en fumée + `block.fire.extinguish` dans le Nether mais entité
  bien relâchée), émet `ENTITY_PLACE` et le son
  `item.bucket.empty_fish`/`empty_axolotl`/`empty_tadpole`, recrée l'entité à
  `(x+0.5, y, z+0.5)` avec `loadFromBucketTag` + `FromBucket=true`, puis rend
  un seau vide hors créatif.
- **Métadonnées de seau** (`BucketTag` dans `ItemMeta`, NBT racine
  `Health`/`Age`/`Variant`/`BucketVariantTag`/`HuntingCooldown`) : PV,
  variante et âge de l'axolotl, cooldown de chasse (`HAS_HUNTING_COOLDOWN`),
  âge du têtard et variante empaquetée du poisson tropical sont conservés
  entre relâchement, recapture, `ItemMeta`/NBT et sauvegardes.
- **`FromBucket`** : nouveau champ `Mob::from_bucket` (têtard toujours vrai),
  persisté en sauvegarde native (`SavedMob.from_bucket`), lu/écrit en NBT Java
  (`AbstractFish`/`Axolotl`/`Tadpole`, avec `HuntingCooldown` de l'axolotl) et
  respecté par le désépawn (`requiresCustomPersistence`/`removeWhenFarAway`).
- **Écarts restants documentés** : `saveDefaultDataToBucketTag` ne conserve
  pas `CustomName`/`NoAI`/`Silent`/`NoGravity`/`Glowing`/`Invulnerable` (absents
  du modèle `Mob`/`ItemMeta`, préservés bruts dans `SavedItemMeta.nbt` pour les
  piles importées) ; le tooltip détaillé du poisson tropical
  (`MobBucketItem.appendHoverText`) n'est pas rendu.

### Distributeur : équipement d'armure sur les mobs (`ArmorItem.dispenseArmor`)
- **`App::resolve_dispenser_armor`** résout désormais les demandes sur les
  **mobs** dans le bloc devant après les armor stands : premier mob dont
  `Mob.canTakeItem` est vrai (`can_pick_up_loot` + emplacement vide), avec
  surcharges `Panda`/`Fox`/`Dolphin` (main principale uniquement, donc jamais
  armure/tête) et `Allay` (faux). Succès = `setItemSlot`, `setDropChance(2,0)`
  sur le slot, `setPersistenceRequired`, consommation d'un exemplaire et sons
  `dispense` (+ `fail` → `dispense` en mode optionnel) et `equip_sound`
  (`item.armor.equip_*`/`equip_generic`) ; échec = éjection par défaut ou tête
  conservée.
- **`Mob`** : nouveaux champs `can_pick_up_loot` (vrai pour pilleur, piglins,
  villageois, renard, dauphin et panda adulte) et `persistence_required`
  (respecté par `spawn::despawn_far`), relus/écrits en NBT Java
  (`CanPickUpLoot`/`PersistenceRequired`, import/export) et persistés dans
  `SavedMob` (`Option<bool>` rétrocompatibles) ; le ramassage nourriture du
  panda exige `can_pick_up_loot`.
- **Écarts restants documentés** : tirages aléatoires `canPickUpLoot` des
  zombies/squelettes au `finalizeSpawn` (difficulté) non modélisés ;
  `firstTick` de `LivingEntity.onEquipItem` non modélisé (le son
  d'équipement est joué) ; les armor stands sont prioritaires sur les mobs
  dans l'ordre de résolution de l'app.

### Chats et ocelots : buts félins, animations et attaque (`Cat`/`Ocelot`)
- **État chat** (`CatState`) : `IS_LYING`/`RELAX_STATE_ONE`, animations
  `lieDownAmount`/`lieDownAmountTail`/`relaxStateOneAmount` (et `*O`),
  `CatRelaxOnOwnerGoal` (`relax_goal_pos`, `onBedTicks`), états
  `MoveToBlockGoal` pour `CatLieOnBedGoal` et `CatSitOnBlockGoal`, cadeau du
  matin différé.
- **Buts Vanilla** : `CatRelaxOnOwnerGoal` 3 (chat apprivoisé, non assis,
  propriétaire endormi à ≤ 10 blocs sur un lit → se couche après 8 ticks,
  cadeau `gameplay/cat_morning_gift` 1/700-style à 70 % au réveil avec
  téléportation ±5/±2/±5), `CatLieOnBedGoal` 5, `CatSitOnBlockGoal` 7
  (coffre fermé, fourneau allumé, pied de lit ; `inSittingPose` à l'arrivée),
  `OcelotAttackGoal` 9 (chat) / 8 (ocelot) ; `CatAvoidEntityGoal` 4 (chat
  sauvage), `CatTemptGoal` (chat non apprivoisé), `OcelotAvoidEntityGoal`
  (ocelot non confiant). `CatSit`/`CatLie` implémentent
  `MoveToBlockGoal` (recherche en spirale exacte, `tryTicks`, `maxStayTicks`,
  recalcul, `nextStartTick` 40 pour le lit, 100+rand(100) sinon).
- **Tick / rendu / audio** : `Cat.handleLieDown` (purr toutes les 5 unités,
  incréments 0,15/0,08/0,1 et décroissances 0,22/0,13/0,13) et
  `beg_for_food` toutes les 100 unités en tentation ; animations
  `cat_lie_down_amount`/`tail`/`relax_state_one_amount` interpolées au
  `partialTick` ; pose accroupie (tentation 0,6) / sprint (fuite < 7 blocs)
  pour chat et ocelot ; `cat_ambient_sound` (purr/purreow/meow/stray) et
  profil audio `ocelot`.
- **Écarts documentés** : `CatRelaxOnOwnerGoal.spaceIsOccupied` n'est pas
  évalué (l'état `isLying`/`relaxStateOne` des autres chats n'est pas dans
  `EntityView`) ; `CatTemptGoal.selectedPlayer`/`canScare` non modélisés ;
  `giveMorningGift` téléporte via une approche de `LivingEntity.randomTeleport`
  (descente jusqu'au premier bloc porteur, collision/liquide vérifiés) et
  l'item est lâché avec les métadonnées de pile du moteur ; le quirk Vanilla
  de `CatLieOnBedGoal` (`verticalSearchStart = -2`, la boucle de
  `MoveToBlockGoal` ne visite que les décalages ≤ -3 ou ≥ 2) est reproduit
  fidèlement.

### Panda : IA complète, interaction bambou/gâteau et rendu (`Panda.java`)
- **État serveur** (`PandaState`) : compteurs synchronisés `unhappyCounter`,
  `sneezeCounter`, `eatCounter`, drapeaux `DATA_ID_FLAGS`
  (`SNEEZE`/`ROLL`/`SIT`/`ON_BACK`), `gotBamboo`/`didBite`, `rollCounter`/
  `rollDelta`, animations `sitAmount`/`onBackAmount`/`rollAmount` (avec `*O`),
  cooldowns de buts et contexte d'items.
- **Tick** (`Mob::tick_panda`, après le mouvement comme `Panda.tick`) :
  variante inquiète assise sous l'orage ou se relève hors repas ; compteur
  `unhappy` (regard vers la cible, sons `entity.panda.cant_breed` à 29/14) ;
  éternuement (`pre_sneeze`, `sneeze`, saut des pandas adultes ≤ 10 blocs
  appliqué par l'app, butin `slime_ball` 1/700 si `doMobLoot`) ; roulade
  (`handleRoll` : impulsion `0,27`, entretien de `rollDelta`, sauts à
  7/15/23, fin > 32) ; assise (`xRot = 0`), animations, repas (1/80 pour
  commencer, sons `entity.panda.eat` toutes les 5 unités, bambou/gâteau
  avalé > 80/100).
- **Buts Vanilla** : `PandaSitGoal` 7, `PandaLieOnBackGoal` 8 (paresseux),
  `PandaSneezeGoal` 8 (bébé, faible 1/250 puis 1/3000), `PandaRollGoal` 12
  (non interruptible) ajoutés au sélecteur des pandas ; `PandaMoveControl`
  n'applique le déplacement que si `canPerformAction()` ; gardes ajoutées à
  `PandaAttackGoal` (`MeleeAttack`), `PandaPanicGoal` (feu), `PandaAvoidGoal`
  (`isWorried && canPerformAction`), `PandaLookAtPlayerGoal`,
  `PandaBreedGoal` (bambou à ≤ (7,2,7) sinon plainte 32 +
  `unhappyCooldown = tickCount + 600`), `PandaHurtByTargetGoal`
  (`gotBamboo`/`didBite` relâchent la cible) ; morsure `entity.panda.bite`
  et `didBite` ; blessure → assis.
- **Interaction / ramassage** : `Panda.mobInteract` fidèle (effrayé → PASS,
  sur le dos → se relève, bambou → bébé +10 % via `ageUp`, adulte libre →
  love, sinon assis + mange + main remplacée et ancien item lâché) ;
  `Panda.pickUpItem` (bambou/gâteau, main vide, `setGuaranteedDrop`,
  métadonnées conservées) ; contexte `assign_panda_context` (items ≤ 6/8
  blocs pour `PandaSitGoal` et sa navigation à 1,2).
- **Rendu** : `render_visuals` alimente enfin `panda_sit_amount`,
  `panda_lie_on_back_amount`, `panda_roll_amount`, `panda_unhappy_counter`,
  `panda_sneezing`, `panda_sneeze_counter`, `panda_scared`,
  `panda_roll_counter` (interpolation `partialTick` dans
  `render_visuals_at`), `is_baby` ; `PandaRenderer.setupRotations` porté
  dans `entity_layers_ext` (roulade par paliers avec `getAngle`, assise,
  allongé sur le dos, tremblement effrayé + décalage bébé).
- **Audio** : profil `panda` (`entity.panda.ambient`/`hurt`/`death`/`step`/
  `bite`) et ambiance contextuelle `aggressive_ambient`/`worried_ambient`
  dans `app::mobs`.
- **Écarts documentés** : particules `ITEM` (repas) et `SNEEZE` non émises ;
  `Panda.isFreezing` non modélisé côté mobs (le `PandaPanicGoal` ne réagit
  qu'au feu) ; `Master`/`MobItemDrop` ne transportent pas les métadonnées de
  l'item relâché ; le regard `PandaLookAtPlayerGoal.setTarget` est approché
  par la cible joueur dynamique.

### Géant : échelle de rendu 6,0 (`GiantMobRenderer`)
- `EntityRenderers` enregistre `Giant` avec `GiantMobRenderer(context, 6,0F)`
  (`GiantZombieModel` = modèle zombie) : `Mob::render_data` applique
  désormais l'échelle 6,0 au rendu (hauteur visuelle ≈ 11,7 blocs) sans
  toucher aux dimensions physiques du registre (3,6 × 12) ni au facteur
  d'échelle utilisé par la physique.

### Poisson-globe : gonflement, piqûre et modèles (`Pufferfish`, small/mid/big)
- **État serveur** (`Pufferfish.java`) : `PufferfishState` (`puff_state` 0/1/2,
  `inflate_counter`, `deflate_timer`) ; `PufferfishPuffGoal` priorité 1 dans le
  sélecteur (`Goal::Pufferfish`, sans drapeau) sur `SCARY_MOB` à ≤ 2 blocs
  (axolotl ou `MobType != WATER`, joueur compris) ; `start` pose
  `inflateCounter = 1`, `deflateTimer = 0`, `stop` remet `inflateCounter = 0`.
- **Tick** : montée 0→1 puis 1→2 quand `inflateCounter > 40`, descente 2→1
  quand `deflateTimer > 60` puis 1→0 quand `> 100`, sons
  `entity.puffer_fish.blow_up`/`blow_out` (volume 1,0, pitch
  `(rand−rand)×0,2+1`).
- **Dimensions** : `getDimensions` = base 0,7×0,7 × 0,5/0,7/1,0 selon l'état
  (AABB, largeur/hauteur/yeux/cheminement).
- **Piqûres** : `Pufferfish.touch` cible tous les mobs « effrayants » dans
  l'AABB gonflée de 0,3 (`1 + état` dégâts, recul 0,4 `LivingEntity.hurt`,
  Poison `60 × état` ticks ampli 0, son `entity.puffer_fish.sting`) via
  `pending_puffer_attacks` ; `Player.touch` (AABB joueur gonflée 1,0/0,5/1,0)
  inflige `1 + état` au joueur, Poison `60 × état` et l'événement son 9.
- **Persistance / Java** : `PuffState` écrit et relu dans `write_goal_nbt`/
  `apply_goal_nbt` (borné à `min(v, 2)`), donc `entities.json`, `player`/export
  Java et coquilles de mobs.
- **Rendu** : `PufferfishSmallModel` (6 boîtes, `texOffs(-3,0)` de `back_fin`
  calé sur `[0,0]` comme le saumon — écart documenté) et
  `PufferfishMidModel` (11 boîtes) ajoutés ; `entity_layers_ext` choisit
  small/mid/big selon `EntityAnimationState::puffer_puff_state` (défaut 2 pour
  compatibilité), animation `zRot = ∓0,2 ± 0,4·sin(age×0,2)` sur
  `right_fin`/`left_fin` ou `right_blue_fin`/`left_blue_fin`, et bob
  `translate(0, cos(age×0,05)×0,08, 0)` dans `render_data_at`.
- **Écarts documentés** : le mode créatif du joueur n'étant pas porté par
  `EntitySnapshot`, un joueur créatif compte comme effrayant pour le
  `PufferfishPuffGoal` ; le Poison joueur est appliqué dès que le tick vise un
  joueur ciblable/non invulnérable (même convention que l'araignée des
  cavernes), sans attendre le retour de `PlayerHealth::apply_damage`.

### Crocs d'évocateur : modèle et rendu (`EvokerFangsRenderer`/`EvokerFangsModel`)
- **Géométrie Vanilla** : base 10×12×10 (`texOffs(0,0)`, pivot `(-5,24,-5)`)
  et deux mâchoires 4×14×8 (`texOffs(40,0)`, pivots `(1,5,24,-4)` et
  `(-1,5,24,4)` avec `yRot = π` initial), texture
  `textures/entity/illager/evoker_fangs.png` (64×32) liée à l'atlas.
- **Animation** : `getAnimationProgress(partial)` (`clientSideAttackStarted`
  faux avant l'événement 4 → aucun rendu ; puis `1 − (lifeTicks−2−partial)/20`,
  borné à 1), `setupAnim` (`f = 1 − min(2·limb,1)³`, `zRot = π ∓ f·0,35π`,
  `y = 24 − (limb + sin(2,7·limb))·0,6·12`), et transformation renderer
  `rotY(90 − yaw) · scale(−f1,−f1,f1) · translate(0,−0,626,0) · scale(0,5)`
  avec `f1 = 2` réduit à `2·(1−f)/0,1` au-delà de `f = 0,9`.
- **Données de rendu** : `ProjectileRenderData` expose `fang_started`
  (`clientSideAttackStarted`) et `fang_life` (`lifeTicks`), alimentés par
  `Projectile::render_data` ; `ProjectileKind::EvokerFangs` n'était jusqu'ici
  dessiné par aucun renderer (projectile sans icône d'item).
- Tests ciblés : 3 boîtes (72 sommets / 108 indices), texture demandée, aucun
  rendu avant l'armement, courbes d'animation et réduction d'échelle.

### Fiabilité des tests : registres redstone par thread
- En configuration `#[cfg(test)]`, le registre de blocs redstone et les
  accesseurs d'état sont désormais **thread-local** (réinstallables par test) :
  les tests `redstone::tests` (registre factice) et les tests d'intégration
  du monde (registre de production) ne se disputent plus le `OnceLock` global
  lors de la suite complète. Comportement de production inchangé (`OnceLock`
  global, premier appel gagne).

### Chameau : monte joueur, contrôle, dash et inventaire
- **Attributs** : `Camel.createAttributes` fixes (32 PV, vitesse 0,09, saut
  0,42), `horse_tamed=true` (`Camel.isTamed()`), `is_horse_saddleable`,
  stockage 0 (pas de coffre) et `max_health` sur l'attribut.
- **Monte** : montable sans selle (`Camel.mobInteract`), contrôle seulement
  sellé (`AbstractHorse.getControllingPassenger`) ; lacet/pitch caméra
  (`getRiddenRotation`), entrée gelée et rotation conservée assis/en
  transition (`refuseToMove`), `tickRidden` se lève à l'entrée avant,
  vitesse `MOVEMENT_SPEED + 0,1` si sprint et dash prêt (`getRiddenSpeed`),
  ancre de cavalier `getBodyAnchorAnimationYOffset` (debout/assis/transition
  40/52 ticks) ; collision verticale montée corrigée (atterrissage sur le
  dessus d'un bloc sans bloquer le déplacement horizontal).
- **Dash** : `execute_camel_dash` (`Camel.executeRidersJump`) — impulsion
  horizontale `22,2222 × échelle × vitesse`, verticale
  `1,4285 × échelle × (saut + Jump Boost)`, cooldown 55, `dashing`, son
  `entity.camel.dash` ; `Camel.tick` pendant la monte (horloge de pose,
  décrément du cooldown, `entity.camel.dash_ready`, relevage instantané dans
  l'eau).
- **Interaction/inventaire** : accroupi sur chameau ou équidé apprivoisé
  ouvre `HorseInventoryMenu` avant l'item (en app), armure refusée sur le
  chameau (menu et shift-clic), 2 slots + inventaire joueur.
- **Persistance** : `LastPoseTick` natif (`SavedMob::camel_last_pose_tick`)
  et Java (`Camel.readAdditionalSaveData`/`addAdditionalSaveData`),
  `Tame`/`SaddleItem`/`Attributes`/`LastPoseTick` relus et réécrits pour le
  chameau ; `/ride` et les relations `vehicle`/`passengers` des commandes
  reconnaissent le chameau.
- **Écarts restants documentés** : second siège (deux passagers) non
  représenté par `VehicleRef` ; `CamelMoveControl` 2 blocs de haut et
  `onLeashDistance` non modélisés ; horloge de pose interne réinitialisée au
  rechargement plutôt que `level.getGameTime()`.

### Grenouilles, têtards et frai (`FrogspawnBlock`)
- **Variante de grenouille** : `spawn::frog_variant_for_biome` /
  `frog_variant_at_world` appliquent `Frog.finalizeSpawn` (tags
  `spawns_cold_variant_frogs` / `spawns_warm_variant_frogs`, tags imbriqués
  dépliés, tempéré sinon) au spawn naturel, à l'œuf de grenouille et à la
  conversion d'un têtard ; rendu `EntityVariant::Frog` (textures
  `temperate`/`cold`/`warm_frog.png`), sous-prédicat d'advancement `frog`,
  persistance native `SavedMobVariants::frog` et import/export Java
  (`variant`).
- **Reproduction** : `Frog.spawnChildFromBreeding` marque la grenouille
  initiatrice `IS_PREGNANT` (aucun bébé direct, advancement `BredAnimals`
  avec `child: null`, XP/cooldown Vanilla) ; la ponte `LAY_SPAWN` pose le
  bloc `frogspawn` et planifie son éclosion.
- **Fraï** (`world/block/frogspawn.rs`) : support eau dessous / fluide vide
  dans le bloc (`canSurvive`, `updateShape` voisin), `onPlace` planifié
  3600..12000 ticks, `tick` qui détruit sans support ou éclot en 2..5
  têtards (`Pending tadpoles` drainés par `App::spawn_pending_tadpoles`),
  son `block.frogspawn.hatch` ; branchement `place_block`,
  `block_neighbor_update` et `scheduled_tick`.
- **Têtards** : `Tadpole.Age` (0..24000) avancé de +1/tick, conversion en
  `Frog` avec variante du biome, santé pleine et son `entity.tadpole.grow_up`
  (volume 0,15) ; nourrissage `slime_ball` (+10 % du temps restant, formule
  entière Vanilla) ; persistance native et Java (`Age`).
- **Froglight** : le coup de langue (`pending_mob_attack`) passe par
  `Mob::hurt_from_frog` avec la variante de la grenouille → un magma cube tué
  par la langue lâche le froglight correspondant.
- **Écarts restants documentés** : `FrogspawnBlock.entityInside` d'un bloc
  tombant non branché ; pas de `Bucketable` (seau de têtard) à
  l'interaction joueur ; IA `TadpoleAi` (nage/temptation) couverte par l'IA
  générique de poisson, pas par un Brain dédié ; PRNG xorshift du moteur au
  lieu de `RandomSource`.

### Entonnoirs : orientation, redstone, aspiration et wagonnet-entonnoir
- **`HopperBlock.FACING`** : `HopperState.facing` (`down` par défaut ou
  horizontale) est relu sur l'état de bloc à chaque tick ; la poussée va
  uniquement vers `facing` (`getAttachedContainer`), sans repli latéral
  contraire à Vanilla. Pose orientée sur `face cliquée opposée` (axe Y →
  `down`), `enabled=true` par défaut (`resolve_placement`/`placement_state`).
- **Redstone** : `Kind::Hopper` + `hopper_neighbor_update`
  (`HopperBlock.checkPoweredState`) : `enabled = !hasNeighborSignal`,
  notification des voisins à chaque changement ; le cooldown continue de
  décroître hopper désactivé.
- **Aspiration des items au sol** : sans conteneur au-dessus, le hopper
  absorbe les `ItemEntity` dont l'AABB intersecte `Hopper.SUCK`
  (bloc + partie haute, `(2,11,2)-(14,16,14)/16` ∪ `(0,16,0)-(16,32,16)/16`),
  fusion `isSameItemSameTags` et métadonnées (`ItemMeta`) conservées ;
  `tick_all_with_world_items` transmet `App.items`.
- **Wagonnet-entonnoir (`MinecartHopper`)** : `Minecart.enabled` (+ `Enabled`
  NBT natif/Java/import-export), rails activateurs alimentés/non alimentés
  qui désactivent/réactivent, `hopper_minecart_suck` (conteneur de bloc
  au-dessus, un exemplaire/tick avec métadonnées, sinon piles d'`ItemEntity`
  de l'AABB gonflée de 0,25, 5 slots) câblé dans `App::tick_vehicles`, et
  report des slots aspirés dans le menu ouvert.
- **Écarts restants documentés** : un hopper de bloc n'aspire pas depuis les
  conteneurs-entités (wagonnets) au-dessus ; le wagonnet-entonnoir ne résout
  pas la moitié est d'un double coffre au-dessus ; `entityInside` d'un item
  traversant un hopper déjà surmonté d'un conteneur reste approché.


### Impacts de projectiles sur les blocs et grande dripleaf
- **`Projectile.onHitBlock` complet** : `ProjectileBlockHit` porte désormais la
  face, le point d'impact, la vitesse, l'espèce de projectile et `channeling` ;
  il est publié par les flèches/lancés, les boules de feu (`Fireball`/
  `SmallFireball`), le crachat de lama et le projectile de shulker, puis
  dispatché par le nouveau module `world::projectile_hit` depuis
  `app::mobs::update_projectiles`.
- **Hooks `BlockBehaviour.onProjectileHit` Vanilla** :
  - cloche (`BellBlock.isProperHit` : face horizontale, `localY ≤ 0.8124`,
    axe selon `attachment`/`facing`, déclenche un tintement `pending_bells`) ;
  - bougies et gâteaux à bougie (`AbstractCandleBlock` : projectile en feu →
    `lit=true`, sans son) ;
  - améthyste (`amethyst_block`, `budding_amethyst`, cristaux/bourgeons) :
    `block.amethyst_block.hit` puis `.chime`, volume 1,0, pitch
    `0,5 + rand × 1,2` ;
  - fleur de chorus : destruction par un projectile du tag
    `#minecraft:impact_projectiles` avec `mayInteract` ;
  - pointe de dripstone : destruction par un trident à vitesse `> 0,6` ;
  - paratonnerre : orage + trident Channeling + ciel visible → éclair au-dessus
    du bloc et son `item.trident.thunder` (volume 5,0) ;
  - bloc cible : mise à jour redstone exacte (`power` 1..15, décroissance 20
    ticks pour une `AbstractArrow` sinon 8) et événement `target_hit`
    (advancement `bullseye`) quand le joueur est propriétaire.
- **Application (`app::mobs`)** : sons via `play_at_varied`, drops + son +
  particules de casse des blocs détruits, ajout des éclairs déclenchés,
  événement d'advancement `target_hit` et remaillage des chunks touchés.
- **Grande dripleaf** (`world/block/big_dripleaf.rs`) : états `tilt`
  `none`/`unstable`/`partial`/`full`, délais planifiés 10/10/100 ticks,
  `entityInside` pour le joueur au sol au-dessus de `y + 0,6875`, remise à zéro
  par signal voisin, impact de projectile direct en `full`, sons
  `block.big_dripleaf.tilt_down`/`tilt_up` via `World::pending_block_sounds`,
  placement et `performBonemeal` ; dispatch dans `block::scheduled_tick`,
  `block::block_neighbor_update` et le scan d'AABB du joueur.
- **Audio** : nouveaux `SoundEvent` `AmethystBlockHit`, `AmethystBlockChime`,
  `BigDripleafTiltDown`, `BigDripleafTiltUp`, `TridentThunder` avec fichiers
  `sounds.json` réels.
- **Écarts restants documentés** : statistiques `Stats.TARGET_HIT` et
  `Stats.BELL_RING` non incrémentées (pas de `StatsCounter` complet) ;
  `GameEvent.BLOCK_CHANGE` des bascules de dripleaf non émis ; projectiles du
  runtime de boss (`DragonFireball`/`WitherSkull`) sans `ProjectileBlockHit` ;
  `FireworkRocket` sans explosion ne publie pas `block_hit` ; `entityInside`
  de la grande dripleaf pour les mobs non câblé (joueur seulement).

### Foudre : paratonnerre et désoxydation du cuivre
- **`world/lightning_strike.rs`** : `LightningBolt.powerLightningRod` +
  `clearCopperOnLightningStrike` — alimentation du paratonnerre via
  `redstone::lightning_strike`, cible derrière le paratonnerre
  (`facing.getOpposite()`), remise du cuivre à `getFirst`, puis marches
  aléatoires `nextInt(3)+3` × `nextInt(8)+1` avec 10 tirages
  `randomInCube(±1)` et régression `getPrevious` d'une étape par pas ;
  événements de particules `levelEvent 3002`.
- **Cuivre** : `previous_block`, `previous_state`, `first_block`,
  `first_state` (`withPropertiesOf` conservé pour escaliers/dalles).
- **Application (`app::mobs::tick_lightning`)** : au premier tick de chaque
  éclair, déclenche le hook bloc, émet `GameEvent.LightningStrike`, demande le
  remaillage et émet les particules `ElectricSpark` (axe 10..=19 pour un
  paratonnerre, faces 3..=5 pour le cuivre nettoyé).
- **Écarts documentés** : PRNG xorshift du moteur au lieu de
  `LegacyRandomSource` ; redirection de la cible d'un éclair naturel vers un
  paratonnerre POI (`ServerLevel.findLightningRod`) non portée.

### Lamas : force (`Strength`), stockage `3 × force` et tapis dans le menu
- **Modèle** : `Mob::llama_strength` (1..=5, tir `nextFloat() < 0,04 ? 5 : 3`
  puis `1 + nextInt(base)` au spawn), `set_llama_strength` redimensionne le
  stockage `3 × force`, `horse_storage_columns`/`horse_storage_slots`,
  `Llama.isSaddleable()` faux ; héritage à la reproduction fidèle à l'ordre
  RNG Vanilla (`1..=max(parents)`, +1 à 3 %, borné 5, puis robe).
- **Menu `HorseInventoryMenu`** : `HorseState` porte `columns`/`is_llama`,
  grille dynamique 3 × colonnes (lama 1..=5), extension de fond et slots
  cliquables dimensionnés ; le slot armure accepte les tapis
  (`ItemTags.WOOL_CARPETS`) avec icône `(36, 220)`, affichés/reportés sur
  `LlamaDecor::Carpet` ; selle refusée sur un lama ; shift-clic et dispenser
  respectent la force ; interaction main droite (tapis, coffre) et ouverture
  du menu ajustées.
- **Persistance et import/export Java** : `SavedMob.llama_strength` +
  `horse_storage` dimensionné ; `Strength` et `Items` (slot 2..2+3×force,
  seulement si `ChestedHorse`) relus/réécrits par `world/java_entity.rs`.

### Projectiles enflammés & TNT : amorçage par projectile/pose et effets fidèles
- **`Projectile.onHitBlock`** : impact bloc exposé (`ProjectileBlockHit` +
  `take_block_hit`, `owner_kind` du mob tireur) et consommé par
  `app::mobs::update_projectiles` ; `mayInteract` reproduit `Projectile`
  (joueur → `GameMode`, mob → règle `mobGriefing`).
- **TNT** : `TntBlock.onProjectileHit` câblé (flèche/trident en feu → amorce
  fuse 80, propriétaire = tireur vivant, bloc retiré) et `TntBlock.onPlace`
  câblé dans `place_block` (TNT posé sous signal → amorce immédiat, état
  persisté air). Les effets `TntFx` (`entity.tnt.primed` à la position du TNT,
  fumée `SMOKE` par tick) sont drainés par `app::frame` ; les doublons de son
  du briquet et du distributeur sont retirés.
- **Feu de camp** : `CampfireBlock.onProjectileHit` (projectile en feu rallume
  un feu éteint non waterloggé, miroir block entity `light()`) et `updateShape`
  (`signal_fire` recalculé quand le foin sous le feu change, branché dans
  `block_neighbor_update`) portés ; `ThrownPotion.dowseFire` reconnaît aussi
  les `candle_cake`.

### Élevage — gènes de panda, chèvre hurlante et lapin par biome
- **Panda** : `PandaGene` complet (7 gènes Vanilla `NORMAL`..`AGGRESSIVE`,
  `id`/`name`/`by_id`/`by_name`, `get_random` pondéré `nextInt(16)`,
  `variant_from_genes` avec récessifs Brown/Weak), `MainGene`/`HiddenGene`
  tirés au spawn (`finalizeSpawn`), hérités à la reproduction
  (`setGeneFromParents` : tirages parents + mutations 1/32), persistés en
  sauvegarde native et import/export Java (`MainGene`/`HiddenGene`), attributs
  (`Weak` → 10 PV, `Lazy` → vitesse 0,07) et texture de variante
  (`PandaRenderer.TEXTURES`, `EntityVariant::Panda`).
- **Chèvre hurlante** : héritage `Goat.getBreedOffspring` (`initMemories`
  cooldowns long jump/ram, parent choisi puis 2 %), persistance native
  (`goat_screaming`) et NBT import/export `IsScreamingGoat`.
- **Lapin** : `rabbit_variant_for_biome` (`Rabbit.getRandomRabbitVariant`,
  `nextInt(100)`, tags `spawns_white_rabbits`/`spawns_gold_rabbits`) appliqué
  au spawn naturel par biome.
- **Écarts restants documentés** : IA/comportement du panda (objectifs
  sit/lie/sneeze/roll/avoid, bambou/gâteau, compteurs d'humeur et animations),
  force/stockage du lama, tirage 1/20 de variante de lapin à la reproduction
  (repli parent A, pas de biome dans `resolve_breeding`).

### Animaux apprivoisés — `SitWhenOrderedToGoal`, `FollowOwnerGoal` et `BegGoal`
- **Nouveaux buts Vanilla** : `SitWhenOrderedToGoal` (loup/chat/perroquet,
  drapeaux `MOVE|JUMP`, refus dans l'eau/en l'air ou propriétaire proche et
  attaqué), `FollowOwnerGoal` (paramètres par espèce : loup 1.0/10/2, chat
  1.0/10/5, perroquet volant 1.0/5/1, regard vers le propriétaire,
  téléportation à d² ≥ 144 dans `±3×±1×±3` hors carré `< 2` et hors feuilles
  si non volant, `canTeleportTo` avec collision AABB) et `BegGoal` (loup
  apprivoisé ou non, 8 blocs, `FOOD_WOLF` ou os si apprivoisé,
  `lookTime = adjustedTickDelay(40 + nextInt(40))`, `isInterested`).
- **Tables de buts** : `WOLF`, `CAT` et `PARROT` complétées avec les priorités
  et l'ordre d'insertion Vanilla ; le gel global du sélecteur des animaux
  assis est retiré (les buts de regard et le ciblage continuent, comme en
  Vanilla).
- **Pose assise fidèle** : `Mob::in_sitting_pose` (`isInSittingPose`) séparé
  de `Sitting` (`orderedToSit`), porté par `SitWhenOrderedToGoal.start/stop`,
  initialisé depuis NBT à l'import/sauvegarde et réellement transmis au rendu
  (`EntityAnimationState::sitting`) ; `Wolf.hurt` annule l'ordre de s'asseoir
  (`Wolf.java:287`) ; les interactions loup/chat/perroquet coupent navigation,
  cible et saut au basculement assis.
- **Écarts restants documentés** : `CatRelaxOnOwnerGoal`, `CatLieOnBedGoal`,
  `CatSitOnBlockGoal`, `OcelotAttackGoal`, `LandOnOwnersShoulderGoal`,
  `FollowMobGoal`, `NonTameRandomTargetGoal` et l'immunité d'attaque envers le
  propriétaire ; le `setPathfindingMalus(WATER, 0)` de `FollowOwnerGoal` n'a
  pas d'équivalent (pas de coût d'eau dans le pathfinding moteur).

### Commandes Vanilla — 2e passe
- **Nouvelles commandes** : `/tellraw` (composants JSON complets + placeholders
  `selector`/`score`/`nbt`), `/item` (`replace`/`modify` block|entity, 44 slots
  Vanilla, `from`, modificateurs `set_count`/`set_name`), `/damage` (44 types
  de dégâts, `at`/`by`/`from`, armure/EPF/Résistance, totem, mort), `/ride`
  (`mount`/`dismount` joueur/mobs/véhicules), `/schedule` (fonctions et tags
  de data packs, `append|replace`/`clear`, file tickée, non persistée),
  `/reload` (recharge des data packs, file conservée).
- **`/execute`** : `summon <entity>` (fork sur le mob créé), `on owner`,
  `if predicate <id>` (chargement des `predicates/*.json` des data packs,
  contexte `COMMAND`), sélecteurs étendus (`@e` + options `type`, `limit`,
  `sort`, `distance`, `name`, `gamemode`, `level`, `tag`) et relations
  `owner`/`vehicle`/`passengers`/`controller`/`leasher` ; `/function #tag`.
- **Data packs** : chargement `predicates/*.json`, `item_modifiers/*.json` et
  tags de fonctions ; `DataPackInfo` complété ; évaluateurs de prédicats
  exposés dans `advancements.rs`.

### Piles sauvegardées avec `ItemMeta`/Damage + verrou `Lock`
- **`SavedStack`** : champs `damage: Option<u16>` et `meta: Option<SavedItemMeta>`
  (enchantements, nom, réparation, trim, unbreakable, NBT hex) avec
  `serde(default)` rétrocompatibles ; priorité inline > `SavedBlockEntity.metas`
  legacy (miroir cohérent à l'écriture) ; conversions migrées (block entities,
  alambic, coffre de l'Ender, conteneurs) ; l'export Java écrit `Damage` dans
  `tag` et conserve `ItemMeta`/NBT inconnus.
- **`Lock`** : `LockCode` exposé (`BlockEntity::lock_code`, `lock_code_at`,
  `can_unlock_at`) ; ouverture des coffres/tonneaux/hoppers/fourneaux/
  distributeurs/balises/alambics/boîtes de shulker soumise à
  `BaseContainerBlockEntity.canUnlock` (spectateur autorisé, nom d'item en
  main requis sinon) ; persistance native (`extra.lock_key`) et export/import
  Java du `Lock`.

### Équipes & scoreboard — règles Vanilla + affichages `List`/`BelowName`
- **Équipes** : `Team` gagne `friendly_fire`, `see_friendly_invisibles`,
  `nametag_visibility`, `death_message_visibility` (16 couleurs `ChatFormatting`),
  NBT Vanilla (`AllowFriendlyFire`, `SeeFriendlyInvisibles`,
  `NameTagVisibility`, `DeathMessageVisibility`) + JSON rétrocompatible ;
  règles pures `team_can_harm`/`is_invisible_to`/`name_tag_visible`/
  `death_message_visible`.
- **`/team modify`** : `color`, `friendlyFire`, `seeFriendlyInvisibles`,
  `nametagVisibility`, `deathMessageVisibility` + messages/suggestions Vanilla.
- **Application** : friendly fire bloqué joueur→mob allié, invisibilité des
  alliés (`seeFriendlyInvisibles`), nametags (visibilité, préfixe/suffixe/
  couleur, 3ᵉ personne & armor stands), messages de mort filtrés.
- **HUD** : `DisplaySlot::List` complet (tri, préfixe/suffixe, score, cœurs,
  ping, 20 lignes/colonne, header/footer, `Tab`+objectif list) et
  `DisplaySlot::BelowName` (score rouge si négatif ou `♥ santé`), ligne Tab
  et nametag monde.

### Villageois — commerce fidèle + finitions de comportement
- **Offres** : `EnchantedItemForEmeralds` et `EnchantedBookForEmeralds`
  génèrent de vrais enchantements (tirage Vanilla, niveaux/prix, NBT
  `Enchantments`/`StoredEnchantments`) ; `TippedArrowForItemsAndEmeralds`
  teinte les flèches avec une potion brassable réelle ; `TreasureMapForEmeralds`
  produit une carte au trésor avec cible (`find_nearest_explorer_structure`,
  repérage Monster Room/Mansion, câblage à l'échange) ; application des
  métadonnées au résultat d'échange (curseur, shift-clic, hotbar) et tooltip
  marchand enrichi.
- **IA / finitions** : `ReactToBell`/`SetHiddenState`/`HIDE`
  (`HEARD_BELL_TIME`, `LocateHidingPlace`, activités `Hide`/`PreRaid`/`Raid`),
  `CelebrateVillagersSurvivedRaid` avec feu d'artifice 1/200,
  `TradeWithVillager`/`YieldJobSite` (passe inter-mobs `villager_social_tick`),
  ramassage d'items (`WANTED_ITEMS`/`pick_up_item`), cloches (`hear_bells`,
  `bell::ring_at`), particules `HAPPY_VILLAGER` (14) et `levelEvent 1505`.

### Bossbars unifiées (`BossBarState`) + commande `/bossbar`
- **Modèle runtime** (`world/bossbar.rs`, `World::custom_bossbars`) :
  `CustomBossEvent` (id, nom, couleur 7 valeurs Vanilla, style
  progress/notched_6/10/12/20, value/max bornés, visible, joueurs),
  non persisté ; diffusion au joueur local via `states_for_player`.
- **Commande `/bossbar`** : `add`, `remove`, `list`, `set <id>
  name|color|style|value|max|visible|players`, `get <id>
  value|max|visible|players`, messages Vanilla, suggestions Tab ;
  `store result|success bossbar <id> value|max` dans `/execute`.
- **HUD** : `draw_boss_bars` prend des `BossBarState` (couleur, overlay
  notched, remplissage `floor(progress×183)`, nom centré, empilement à
  y=12, coupure à hauteur/3) ; `app/frame.rs` construit les barres dragon
  (rose/progress), wither (violet), raids (rouge/notched_10) et
  personnalisées.

### Jigsaw runtime + templates fidèles
- **Templates** : `StructureTemplate.fillFromWorld` capture les entités
  (`StructureEntityCapture`, AABB, joueurs exclus, `include_entities`),
  block entities toujours capturés ; le LOAD repose les entités du template
  dans le monde vivant (`LiveStructureWorld` → `spawn_pending_structure_entities`).
- **`finalizeSpawn`** : chevaux (variante/marques), moutons (couleur Vanilla),
  chats (10 robes), villageois (`assignProfessionWhenSpawned`) rejoués pour les
  entités de templates/jigsaw.
- **Jigsaw** : clic droit ouvre l'éditeur en créatif/op ; bouton Generate
  exécute `JigsawPlacement.generateJigsaw` sur le monde vivant
  (`world/gen/structure/runtime.rs::generate_jigsaw_in_world`, profondeur
  `levels`, `keepJigsaws`, max 128, pièces/block entities/entités posées,
  tampon drainé par l'app) ; `keep_jigsaws` conserve les blocs jigsaw.

### Presets de monde `large_biomes` et `amplified`
- `WorldPreset` (`Normal`, `Flat`, `LargeBiomes`, `Amplified`, `SingleBiomeSurface`)
  mappé sur `saves::WORLD_TYPES` et propagé au générateur : `large_biomes`
  utilise `noise_settings/large_biomes.json` + bruits `*_large`/densités
  `overworld_large_biomes/*`, `amplified` utilise `noise_settings/amplified.json`
  + `overworld_amplified/*` (même source de biomes `multi_noise:overworld`).
  Nether/End inchangés ; caches de générateurs/biomes et pool asynchrone
  invalidés par le preset.

### Import/export Java — 2e passe (sans perte)
- **Coffre piégé** : `trapped_chest` importé comme `ChestState` (inventaire,
  `LootTable`, `metas`) et réexporté `minecraft:trapped_chest` ; paire
  `chest`/`trapped_chest` distinguée (`find_partner`).
- **Inventaires `InventoryCarrier`** : villageois (8 slots), Allay
  (`Inventory` + `DuplicationCooldown`/`CanDuplicate`), Piglin (8 slots) relus
  et réécrits à l'export ; `Pillager`/`WanderingTrader` préservés bruts.
- **Véhicules** : `MinecartFurnace` (`PushX`/`PushZ`/`Fuel`) modélisé et
  persisté ; `ItemMeta` + NBT brut par slot des bateaux/wagonnets conservés
  (enchantements, nom, `Damage`, champs inconnus) ; `Passengers` préservé brut.
- **Divers** : `JavaItemStack.damage` lit `tag.Damage` (1.20.1) avec repli ;
  `Lock` décodé typé (`LockCode`) ; `AreaEffectCloud` conserve les effets
  inconnus, `Owner`/`Potion`/`Age`/`ReapplicationDelay` bruts ; `Owner` des
  projectiles et `TileEntityData`/`DropItem` de `falling_block` vérifiés.

### Persistance native du joueur et de la progression
- **Sidecars du monde natif** : `player.json` (dimension, position/rotation,
  santé/absorption/invulnérabilité/feu/cooldowns/air-gel, faim avec `tickTimer`,
  XP + `XpSeed`, effets actifs avec chaîne `hiddenEffect`, inventaire complet
  41 slots + `ItemMeta` + slot sélectionné + curseur) et `progress.json`
  (advancements horodatés, statistiques, livre de recettes et réglages),
  rétrocompatibles (`serde(default)`, clés inconnues conservées). Les mondes
  Java importés/exportés n'y touchent pas.
- **Sauvegarde/chargement** : écriture dans `App::save_world`, restauration au
  chargement (`finish_world_load`/`start_world`, y compris réouverture directe
  dans le Nether/End), réinitialisation du livre de recettes au chargement,
  valeurs par défaut si sidecar absent.

### IA V3 — Brains restants (Allay, Axolotl, Camel, Frog, Goat, Sniffer)
- **Allay** (`Mob::tick_allay` + `ai::assign_allay_context`) : vol
  (`FlyingMoveControl`/`FlyingPathNavigation`), collecte d'items (`WANTED_ITEM`),
  dépôt (`GoAndGiveItemsToTarget`), blocs de note/danse, duplication par cœur
  (cooldown 6000) et interaction améthyste (`Allay.mobInteract`).
- **Axolotl** (`Mob::tick_axolotl`) : nage, chasse (`AXOLOTL_HUNT_TARGETS`,
  `MeleeAttack(20)` 2 dégâts + son), `PlayDead` 200 ticks (1/3 sur dégâts,
  régénération), recherche d'eau hors de l'eau, tentation.
- **Camel** (`Mob::tick_camel`) : panique avec lever instantané, `AnimalMakeLove`
  1.0, s'asseoir/se lever (`minimalPoseTicks` 400, sons), dash/cooldown.
- **Frog** (`Mob::tick_frog`) : `LongJumpToRandomPos`, langue (`ShootTongue`,
  mange les petits slimes), ponte `frogspawn` sur l'eau, préférence nénuphar.
- **Goat** (`Mob::tick_goat`) : charge (`Ram` 4+ blocs, dégâts/recul, sons),
  panique, tentation, saut long, choix de cible de charge.
- **Sniffer** (`Mob::tick_sniffer`) : `Sniff`/`Digging` (160 ticks, graines
  trouvées, marquage du sol exploré, `dropSeed`), tentation/panique interrompent
  le creusage.
- Écarts documentés dans `tables.rs` (vibrations `GameEvent` des Allay, variantes
  de température/regeneration/Froglight, contrôle de monture du Camel, œuf de
  Sniffer, etc.). Tests ciblés par mob ajoutés.

### Advancements Vanilla — 49 déclencheurs + prédicats étendus
- **Prédicats** : `ItemPredicate` (compte, durabilité, enchantements,
  `stored_enchantments`, potion, NBT), `EntityPredicate`/étendu (drapeaux,
  distance, équipement, effets, véhicule/passager, cible, équipe, origine),
  `LocationPredicate`, `DamageSourcePredicate` (coup fatal, direct, tags),
  `BlockPredicate` (état + NBT), `ItemUsedOnLocation`, `PlayerPredicate`.
- **Déclencheurs reconnus (49)** : ajout de `bred_animals`, `recipe_crafted`,
  `tame_animal`, `player_generates_container_loot`, `item_used_on_block`,
  `allay_drop_item_on_block`, `filled_bucket`, `player_interacted_with_entity`,
  `fishing_rod_hooked`, `using_item`, `player_hurt_entity`, `killed_by_crossbow`,
  `shot_crossbow`, `construct_beacon`, `item_durability_changed`, `target_hit`,
  `used_totem`, `cured_zombie_villager`, `brewed_potion`, `channeled_lightning`,
  `slept_in_bed`, `nether_travel`, `started_riding`, `bee_nest_destroyed`,
  `levitation`, `lightning_strike`, `slide_down_block`,
  `thrown_item_picked_up_by_player/entity`, `kill_mob_near_sculk_catalyst`,
  `used_ender_eye`, `avoid_vibration`, `fall_from_height`, `summoned_entity`,
  `ride_entity_in_lava`, etc.
- **Instantanés étendus** : `PlayerLocatedFull`/`EntityKilledFull` branchés,
  émission depuis `app/gameplay.rs`, `app/containers.rs`, `app/frame.rs`,
  `entity/breeding.rs` (`TameAnimal`, `BredAnimals`, `PlayerInteractedWithEntity`)
  et capture des triggers (`begin/end_advancement_capture`).

## [0.1.1] - 2026-12-02

### Fidélité 1.20.1 — gros lot de portages
- **HUD/UI** : indicateur d'attaque, cœurs (secousse/absorption/régénération),
  infobulles complètes, nom de l'item tenu, menu spectateur, ateliers
  (meule, métier à tisser, table de cartographie), balise, écran des progrès.
- **Caméra** : `bobView`/`bobHurt`, FOV, warp nausée/portail, sommeil dans un lit.
- **Entités** : armure sur porte-armure, laisse, bateaux/wagonnets, montures
  (cheval, inventaire, stats/élevage), cadres d'objet/tableaux, projectiles
  (flèches, items, boules de feu, shulker, crâne du wither, canne à pêche),
  blocs tombants, orbes d'XP, éclair, dragon de l'End (cristaux, respawn, œuf).
- **Rendu** : reflet d'enchantement (main, armure, items), élytre/cape/cuir
  teinté/têtes, cartes en main et décorations, motifs de bannière, piston en
  mouvement, overlays feu/viseur/bloc-dans-la-tête, pluie/neige éclairées,
  particules ambiantes et d'item, F3+B/G/2.
- **Gameplay** : waterlogging, racines de mangrove, fossiles, bouclier,
  balayage, totem, arbalète chargée, trident/riptide, bloc de structure,
  cartes persistantes, bordure du monde.
- **Commandes** : `/xp`, `/enchant`, `/title`, `/playsound`, `/execute`,
  `/particle`, `/tag`, `/data get`, `/advancement`, `/loot`, `/place`,
  `/setworldspawn`, `/spawnpoint`, `/difficulty`, `/forceload`,
  `/worldborder`.
- **Police** : mapping UV exact (glyphes nets) et glyphes pleine cellule 8 px.

## [0.2.5] - 2026-12-21

### Correctifs
- **Logo du menu principal** : retour du logo personnalisé « Minecraft Rust
  Edition » (`minecraft_rust_edition.png` fourni par le projet, déclinaison
  1024×215 `packaging/minecraft_rust_logo.png` embarquée dans le binaire) sur
  l'écran-titre et les crédits ; il s'affiche même sans aucun asset Mojang
  (dossier `assets/` vide d'un `.deb`), avec repli sur le logo Vanilla +
  sous-titre « RUST EDITION » si la texture est absente.
- **Panorama du menu (fond gris)** : le JAR 1.20.1 contient des
  `panorama_0..5.png` **placeholders 1×1** (< 512 o) qui étaient extraits en
  premier et bloquaient l'écriture des vrais panoramas (~500 Ko) de l'index
  d'assets (`dest_path.exists()` → `continue`) — le moteur étirait le pixel
  1×1. Les vrais objets écrasent désormais les placeholders, tous les index
  candidats existants sont essayés, les placeholders résiduels sont détectés
  et supprimés avec un message explicite, et `load_face` ignore les images
  factices (≤ 16×16) en logguant le chemin exact.

### Portage 1.20.1 — vagues IA / blocs & block entities / import Java
- **IA V2 (vol et mobs)** : `FlyingMoveControl`/`FlyingPathNavigation`,
  objectifs `HoverRandomPos`, `AirAndWaterRandomPos`, `LandRandomPos`,
  `WaterAvoidingRandomFlyingGoal`, `ParrotWanderGoal`, `BeeWanderGoal` ;
  chauve-souris (repos/vol, `Bat.tick`), wither, phantom, slimes/magma cubes,
  perroquet, abeille.
- **Blocs & block entities** : `VineBlock.randomTick`/`copyRandomFaces`,
  cultures/feu/pousses d'arbre (`growth.rs`, `crops.rs`, `sapling.rs`),
  dispenser/TNT, bloc de structure (sauvegarde/chargement de templates NBT,
  déclencheurs redstone), templates de structures (block entities hors
  registre, command blocks, alambics…), `block_entity_from_nbt`/`to_nbt`.
- **Import/export Java** : entités runtime non simulées (`FallingBlock`,
  `XpOrb`, bateaux/wagonnets, cadres/tableaux, armor stands…), block
  entities étendus (beacon, conteneurs, dispenser, structure block),
  préservation des `ItemStack`/NBT inconnus dans `saves.rs` et lors des
  allers-retours import/export (UUID stables, entités hors rayon chargé
  conservées).

## [0.2.4] - 2026-12-21

### Correctifs
- **Logo du menu principal** : retour du vrai logo Vanilla (`minecraft.png`,
  texture extraite des assets) sur l'écran-titre et les crédits ; le bandeau
  « Java Edition » (`edition.png`) est remplacé par un sous-titre discret
  « RUST EDITION » en texte pixel art sous le logo.
- **Panorama du menu** : extraction renforcée (tout `assets/indexes/*.json`
  pris en dernier recours) et diagnostics explicites — chemin exact du fichier
  manquant (`[PANORAMA] fichier manquant : ./assets/...`) et état de chaque
  racine testée (`~/.minecraft`, dossier du launcher). Le launcher télécharge
  désormais automatiquement le client 1.20.1 et les assets officiels (textures,
  panorama, langues, sons) dans `~/.local/share/mcrs-launcher` au lancement
  s'ils ne sont pas déjà exploitables (`launcher-core::engine::ensure_minecraft_assets`,
  sans JRE/Java) ; le moteur n'affiche plus de fond gris sur un PC sans
  `~/.minecraft` complet.

### Launcher (`launcher-ui`)
- **Interface façon Prism Launcher** : barre d'outils supérieure avec icônes
  (Ajouter une instance, Importer, Dossier, Comptes, Réglages, Aide,
  Lancer/Arrêter, Mise à jour), zone centrale en grille d'instances groupées
  par catégorie (sélection au clic, lancement au double-clic, menu contextuel au
  clic droit), panneau latéral droit avec résumé de l'instance sélectionnée
  (icône, nom, version/loader, groupe, temps de jeu) et boutons d'action
  verticaux (Lancer, Éditer, Ouvrir le dossier, Copier, Supprimer, Exporter,
  Renommer), barre de statut inférieure (phase, progression, nombre
  d'instances, sélection, version).
- **Thème sombre cuivré** (orange/copper Rust, graphite/slate, coins arrondis)
  à la place de l'ancien thème, toujours **moteur Rust uniquement** (zéro
  Java/JRE au lancement).
- **Temps de jeu** par instance (`play_seconds` persistant dans `instance.json`,
  incrémenté pendant les sessions du moteur, remis à zéro à la duplication).

## [0.2.3] - 2026-12-21

### Correctifs
- **Commande et entrée de menu uniques** : le `.deb` n'expose plus que
  `/usr/bin/rustasium` (qui ouvre le launcher `launcher-ui`) et une seule
  entrée de menu « Rustasium » (`Exec=rustasium`) ; plus de wrappers
  `minecraft-rust`/`mcrs-launcher*`/`mcrs-java` dans `/usr/bin`, le moteur
  `minecraft_rs` n'est plus exposé séparément.
- **Le launcher lance exclusivement le moteur Rust** : `launcher-core::engine`
  (`engine_executable`, `prepare_engine_data_dir`, `spawn_engine`) ; l'UI et
  `launcher-cli run` lancent `minecraft_rs` (binaire voisin, dossier de données
  `~/.local/share/minecraft-rust` amorcé depuis `/opt/minecraft-rust`), sans
  JRE, sans manifeste Mojang ni compte Microsoft ; le lancement Java/LWJGL
  n'est plus appelé par l'UI ni par la CLI.
- **Logo du menu principal** : le logo Vanilla « Minecraft / Java Edition »
  est remplacé par le texte pixel art doré **RUSTASIUM** + sous-titre
  « 1.20.1 » (écran-titre, accueil, crédits) ; plus de texture « Minecraft
  Rust Edition ».
- **Panorama** : les index d'assets du launcher (`meta/versions/<v>.json` →
  `assets/indexes/<id>.json`) sont désormais reconnus en plus de
  `~/.minecraft` ; message explicite si le panorama reste introuvable.
- **Console propre** : logs verbeux (`[GPU]`, `[WORLDGEN]`, `[LIGHT]`,
  `[PRELOAD]`, `[JOUEUR]`/`[ENTITÉ]`/`[CIEL]`/`[NUAGES]`/`[MÉTÉO]`…, FPS
  périodique, `assets : …`, `[RECETTES]`) coupés par défaut ; activables via
  `--verbose`, `MC_VERBOSE=1` ou `RUST_LOG=debug` ; overlay F3 inchangé.

## [0.2.2] - 2026-12-21

### Correctifs
- **Entrée de menu du launcher** : `rustasium-launcher.desktop`
  (« Rustasium Launcher », `Exec=mcrs-launcher`) est désormais installée par le
  `.deb` à côté de l'entrée « Rustasium » (le moteur, `minecraft-rust`).
- **Assets du launcher** : le moteur cherche aussi le client JAR et les objets
  d'assets (panorama du menu, langues, sons) dans le dossier de données du
  launcher (`$MCRS_LAUNCHER_DIR` ou `$XDG_DATA_HOME/mcrs-launcher`, où
  `mcrs-launcher-cli install` / le launcher téléchargent Minecraft 1.20.1),
  après `~/.minecraft`.

## [0.2.1] - 2026-12-21

### Correctifs
- **Binaires Linux portables** : `.cargo/config.toml` n'utilise plus
  `target-cpu=native` (les runners CI produisaient des instructions AVX-512 →
  `SIGILL` « Instruction non permise » sur les CPU sans AVX-512, ex. Ryzen
  Zen 3) mais `target-cpu=x86-64-v3` (AVX2/FMA/BMI2, compatible Zen 3 et
  x86_64 depuis ~2013), restreint à la cible Linux x86_64.
- **Dépendances sans AVX-512** : `image` restreint à `png`/`jpeg`/`webp`
  (sans les features par défaut `avif`/`exr`, qui tiraient `rav1e`/`pulp` et
  du SIMD AVX-512 à dispatch runtime), `zip` à `deflate` uniquement (moteur)
  et `deflate-zlib` pour le launcher (sans `zopfli`), `crc32fast` épinglé à
  1.4.2 (1.5.x embarque `calculate_avx512`) ; `zlib1g` ajouté aux `Depends`
  du `.deb` et `zlib1g-dev` aux workflows ; garde CI : le job Linux échoue si
  `objdump -d` détecte un registre `zmm` dans un binaire produit.

## [0.2.0] - 2026-12-21

### Launcher
- **Identité visuelle** : icône du projet (`icon.png`, 1024×1024) intégrée au
  launcher — icône de fenêtre (`ViewportBuilder::with_icon`), logo dans la
  barre latérale et la page À propos, accent cuivré assorti ; `packaging/`
  fournit aussi une déclinaison 256 px et un `.ico` multi-tailles (16..256)
  pour Windows (raccourci « Minecraft Rust.lnk »).
- **Multi-instances façon Prism/MultiMC** : création, renommage, duplication,
  suppression, groupes, notes, import Prism/MultiMC, `.minecraft` ou ZIP,
  export ZIP portable (sans credentials) en CLI et dans l'interface.
- **Loaders Java** : Fabric, Quilt, Forge et NeoForge (version stable ou
  exacte), avec progression d'installation.
- **Mods** : recherche Modrinth/CurseForge, versions compatibles, dépendances,
  mises à jour suivies et gestion des mods, packs de ressources et shaders
  locaux.
- **Interface** : navigation par onglets cliquables (Ctrl+1…8), icônes
  réelles PNG/JPEG/WebP, filtre par groupe, pages Mondes/Captures/Serveurs et
  Options du jeu, sauvegardes, import/export d'instance, chaînes i18n
  complètes et mise à jour automatique via `latest.json`.
- **Import Prism complet** : `instances import <racine PrismLauncher>` (CLI et
  dialogue UI) importe toutes les instances en une fois en conservant groupes
  (`instgroups.json`), icônes WebP, `JavaPath`, modpacks gérés (`ManagedPack*`),
  notes, arguments, mémoire et résolution (avec repli sur les valeurs globales
  de `prismlauncher.cfg`), tout en excluant strictement comptes/tokens/logs.
- **JRE locaux Prism** : découverte des runtimes (`release`, 8/17/21/25),
  sélection par version majeure et utilisation du Java d'instance au
  lancement (UI et CLI) et pour les installateurs Forge/NeoForge.
- **Contenu local** : scan des mondes, sauvegardes ZIP/restauration sûre avec
  préservation de l'ancien monde, suppression confirmée ; galerie de captures
  avec suppression ; lecture/écriture `servers.dat` compatible NBT Vanilla en
  préservant les champs inconnus ; éditeur `options.txt` préservant les lignes
  inconnues et les options non éditées.
- **Modpacks Modrinth `.mrpack`** : lecture/validation de `modrinth.index.json`,
  vérification SHA-1/SHA-512, planification et installation/mise à jour
  idempotente avec téléchargements atomiques et overrides client/serveur.
- **Lancement** : CLI `run --instance` aligné sur le flux UI (loader
  vérifié/installé, Java d'instance, compte Microsoft avec repli hors ligne
  `--offline`, résolution des chemins commune), `install`/`verify --version`,
  correctif `client.jar` des profils loader et golden aligné sur `0.1.3`.
- **Paquet** : `launcher/scripts/package-launcher.sh` produit le ZIP release
  (UI + CLI + scripts) et `latest.json` avec SHA-256 et taille vérifiés.
- **Launcher — reproduction 1:1 de Prism Launcher** : coque de fenêtre
  principale calquée sur Prism 12 (palette sombre exacte `#313131`/`#222222`/
  `#96db59`, barre d'outils *Ajouter une instance… / Dossiers / Paramètres… /
  Aide / Mettre à jour… / Miaou / Comptes*, grille `InstanceView` à tuiles
  48 px groupées/repliables avec badges et menu contextuel complet, barre
  d'outils d'instance verticale avec icône 80 px, nom cliquable et actions
  *Lancer / Forcer la fermeture / Modifier / Changer de groupe / Dossier /
  Exporter / Copier / Supprimer / Créer un raccourci*, barre d'actualités et
  barre d'état à temps de jeu total) ; fenêtre d'édition séparée
  `InstanceWindow` (`PageContainer` à catégories Journal, Version, Pack géré,
  Mods, Packs de ressources/shaders, Notes, Mondes, Serveurs, Captures,
  Options du jeu, Paramètres, Autres journaux et boutons Aide / Lancer /
  Redémarrer / Forcer la fermeture / Fermer) ; fenêtre modale *Paramètres* à
  neuf catégories (Comptes, Apparence, Langue, Java, Minecraft, Launcher,
  Clés API, Proxy, Outils externes) avec OK/Annuler ; dialogue *Nouvelle
  instance* façon Prism (icône, Nom, Groupe, Emplacement, pages Personnalisé
  et Importer, OK/Annuler/Aide) ; dialogues groupe, icône, à propos et
  confirmations ; raccourcis Prism Ctrl+N/I/K/G/D/Suppr/Ctrl+,/F5/Échap ;
  tri par nom/dernier lancement/temps de jeu, temps de jeu et dernière
  session persistés, `MCRS_LAUNCHER_DIR` transmis au moteur et panorama
  d'abord téléchargé dans les assets ; tests workspace launcher verts.
- **Launcher Rustasium dans la coque Prism** : logo Rustasium intégré
  (icône de fenêtre, barre d'outils cliquable vers À propos, icône par défaut
  des instances, dialogue Nouvelle instance et À propos) et palette cuivrée/
  slate Rustasium (`#101216`, `#171a20`, `#1f242c`, `#2a313c`, accent
  `#e0863c`/`#f29b50`, états succès/avertissement/erreur) appliquée à tous
  les panneaux, menus, fenêtres et contrôles de la reproduction Prism 1:1.

### Distribution / licence
- **Les assets Mojang ne sont plus suivis par git** : `/assets/` est ajouté au
  `.gitignore` et les 10 129 fichiers (textures, modèles, blockstates, langues,
  textes, shaders, sons, polices, particules, atlas, `.mcassetsroot`) sont
  retirés de l'index. Ils restent présents en local pour le développement et
  sont récupérés par `scripts/fetch_assets.py` / `scripts/fetch_sounds.py`, ou
  extraits d'une installation Minecraft 1.20.1 possédée (JAR + index d'assets).
- **Aucune release ne redistribue d'assets Mojang** : l'exclusion
  (`--no-mojang-assets`, `-NoMojangAssets` sous Windows) est désormais le
  **défaut** de tous les scripts d'empaquetage. Les scripts créent et
  vérifient un `assets/` vide (même si le dossier est absent du checkout), puis
  le moteur extrait les ressources de l'installation de l'utilisateur au
  premier lancement ou génère ses textures de secours.
- `--with-mojang-assets` (`-WithMojangAssets` sous Windows) est l'opt-in
  explicite réservé aux paquets de développement locaux ; `--no-mojang-assets`
  reste accepté pour rendre les commandes de publication auto-documentées.
- L'icône du projet `packaging/minecraft-rust.png` reste versionnée (fichier
  original, hors assets Mojang).
- **Réserve** : l'historique git contient encore les assets dans les anciens
  commits ; une réécriture d'historique serait nécessaire pour les purger
  complètement. Aucun nouveau commit ne les suit.

### Paquets
- **`.deb` durci** : `mcrs-java` embarqué à côté du launcher (l'import/export
  Java fonctionne après installation), wrappers `/usr/bin/mcrs-launcher-cli`
  et `/usr/bin/mcrs-java`, `strip --strip-unneeded` des binaires, permissions
  0755/0644, `copyright` DEP-5 et `changelog.Debian.gz` générés,
  `Installed-Size` hors `DEBIAN/`, `Depends: libasound2 | libasound2t64` +
  `libgl1`/`libegl1`, `scripts/fetch_assets.py` embarqué, vérifications
  d'absence d'assets Mojang et de modes dans `build_deb.sh` ; `package.sh`
  embarque aussi `mcrs-java` dans le ZIP portable.
- **Auto-update du launcher** : `update apply` refuse proprement, avant tout
  téléchargement, un dossier binaire non inscriptible (paquet `.deb` sous
  `/opt`).
- Ajout d'un build **AppImage** Linux (`scripts/package/build_appimage.sh`) :
  AppDir, `AppRun`, `.desktop`/icône, fusion des données dans
  `$XDG_DATA_HOME`, `appimagetool` téléchargé au besoin.
- Paquets `.deb`/Flatpak/AppImage : données Prismarine limitées aux dossiers
  lus (`data/pc/1.20`, `vanilla`, `worldgen`, `loot_tables`, `advancements`) ;
  le `.deb` passe d'environ 546 Mo à 161 Mo installés.
- Wrappers Linux/macOS : fusion versionnée des assets/données dans
  `$XDG_DATA_HOME` (ou Application Support), sans supprimer les mondes ;
  marqueur `.mcrs-bundle-version`.
- Flatpak : `--share=network`, icône alignée sur `Icon=`, wrapper `@VERSION@`.
- CI : job de lint packaging, AppImage optionnelle (`continue-on-error`,
  construite avec `--no-mojang-assets`) et release publiée si
  Linux/Windows/macOS réussissent. Les jobs partent d'un checkout sans
  `assets/`, clonent `minecraft_data_json/` et vérifient qu'aucun paquet Linux
  ne contient de fichier sous `assets/`.

### Gameplay
- **Portages intermédiaires (4–15 décembre 2026)** :
  - **Mobs/IA/monde** : Warden (états, colère, vibrations sonores, Darkness),
    Enderman/Piglin, illagers (Evoker, Vex, Witch, Ravager, crocs), creeper
    chargé, Phantom, abeille/ruche, golem de fer, pêche (tables, Luck/Lure,
    butin), raids, échanges villageois, enchantement réel, prédicats de
    progrès et `/execute in|on`, sculk shrieker/sensor, structure (NBT +
    redstone), fluides (`getFlow`), bouclier 3D, cartes, cadres/bannières NBT.
  - **Combat/objets** : effets de statut manquants et absorption, œil de
    l'Ender (recherche de stronghold), perle de l'Ender, bouteille
    d'expérience, fruit du chorus, cooldowns, flèches spectrales/trempées,
    percement d'arbalète, combat mêlée (charge, critiques, durabilité),
    enchantements d'arc, consommation (potions, miel, lait, ragoûts avec
    contenants), Looting sur quantités/chances, dégâts environnementaux des
    mobs, boules de feu des Blazes/Ghasts, briquet et charge de feu (TNT, feu
    de camp, bougies, feu au sol), gâteau (bouchées, bougies, gâteau-bougie),
    ragoût suspect (effets NBT des fleurs).
  - **Corrections/rendu** : attaque au clic gauche, collision joueur-mobs,
    riposte des mobs neutres, superflat natif sans décoration, particules de
    casse teintées par biome, identité des items créatifs, support de pose et
    orientation des blocs, aperçu joueur d'inventaire, limiteur de framerate,
    sons d'ambiance, interpolation, main 1ʳᵉ personne, panorama et menus.
- **Chaudrons** : bouteilles d'eau / vides et seaux d'eau, de lave et de neige
  poudreuse (`CauldronInteraction` : niveaux 1-3, sons dédiés,
  `GameEvent.FLUID_*`, potion d'eau `Potions.WATER`, contenant rendu via
  `ItemUtils.createFilledResult` y compris en créatif).
- **Composteurs** : dépôt d'objets compostables (montée garantie au niveau 0,
  objet consommé même si le tirage échoue), maturation 7 → 8 en 20 ticks
  (`block.composter.ready`), récolte du bone meal, sons et particules
  `COMPOSTER`, alimentation par un hopper au-dessus (`InputContainer`).
- **Seaux et bouteille dans le monde** : prélèvement et pose de sources d'eau
  et de lave, neige poudreuse, waterlogging d'un bloc, évaporation de l'eau
  dans le Nether, bouteille de verre remplie en potion d'eau sans assécher la
  source (`BottleItem`, `BucketItem`).
- **Interactions de blocs** : portillons au clic droit (`FenceGateBlock`),
  blocs de note (cycle 25 notes, instrument recalculé à la pose et au clic,
  sons/particules, tête posée au-dessus), cloches (coup « correct » selon
  l'attache et la face), pots de fleurs (pose/retrait, azaléas), récolte des
  buissons à baies et lianes lumineuses, ancres de réapparition (glowstone,
  explosion hors du Nether, point de réapparition), répéteurs et comparateurs
  (cycle délai/mode + sortie rafraîchie, son `block.comparator.click`) ;
  câblage redstone du bloc de note, de la cloche et des diodes ; sons dédiés
  (`sweet_berry_bush.pick_berries`, `cave_vines.pick_berries`,
  `respawn_anchor.charge` / `set_spawn`).
- **Dégâts de gel** (`LivingEntity.aiStep`) : 1,0 toutes les 40 ticks une fois
  entièrement gelé (140 ticks dans la poudreuse), règle `freezeDamage`, armure
  en cuir immunisée, réduction par l'armure et Protection (type de dégâts
  `Freeze`).
- **Réapparition** : `respawn_player` utilise enfin `spawn_pos` (lit, ancre du
  Nether, `/setworldspawn`) au lieu d'une colonne fixe ; les lits et l'ancre
  du Nether fixent ce point de réapparition.
- **Nettoyage au chaudron** : laver une bannière de son dernier motif
  (`BANNER`), décolorer une boîte de shulker colorée en `shulker_box` en
  conservant son tag (`SHULKER_BOX`), retirer la teinte d'une pièce en cuir
  (`DYED_ITEM`), un niveau d'eau consommé (`lower_level`), remise de la
  bannière lavée en main / inventaire / au sol, comportement créatif.
- **Distributeurs et goutteurs** : bouteille de verre (miel sur ruche pleine
  avec abeilles libérées, potion d'eau sur source d'eau, ajout au conteneur ou
  éjection), cisailles (3 rayons de miel + 1 de durabilité sur ruche pleine,
  échec sans éjection sinon), rayon de miel (cirage des blocs de cuivre en
  conservant leurs propriétés d'état, son `item.honeycomb.wax_on`), pierre
  lumineuse (charge d'une ancre de réapparition 0..4, échec sans consommation
  si pleine), seau de neige poudreuse (pose dans un air strict), briquet
  (feu, allumage des feux de camp et bougies, TNT, durabilité −1), potions
  jetables/persistantes (projectile `ThrownPotion`, contenu NBT conservé,
  lingering), bouteille d'expérience (`ExperienceBottle`), potion d'eau sur
  terre/terre grossière/terre racinaire → boue avec bouteille vide rendue ;
  sons `block.dispenser.{dispense,fail,launch}` et sons dédiés ; les items
  éjectés sont enfin ajoutés au monde et les abeilles des ruches vidées
  sortent.
- **Ruches et nids** : bouteille de verre sur miel niveau 5 → `honey_bottle`,
  cisailles → 3 rayons de miel + 1 de durabilité (`shears` : 238 pts), son
  `block.beehive.shear`, abeilles relâchées sauf feu de camp enfumé dessous
  (`CampfireBlock.isSmokeyPos`), `honey_level` recopié dans l'état du bloc
  (rendu + sortie analogique du comparateur) au fil du miel livré.
- **Persistance des ruches et nids** : `BeehiveBlockEntity.saveAdditional` /
  `load` (`Bees` avec `EntityData` sans UUID ni clés ignorées,
  `TicksInHive`/`MinOccupationTicks`, `FlowerPos` en Y Java ± 64) en NBT
  natif `"beehive"` de `block_entities.json` et en import/export Java (retrait
  quand le bloc n'est plus une ruche, champs inconnus conservés) ; ruche posée
  enregistrée à la pose, `/data get|merge|modify|remove block` lit/écrit son
  NBT en conservant `honey_level` et PRNG ; nectar, âge, santé, fleur et
  durées des occupants arrondis en aller-retour.
- **Outils et interactions d'entités** : houe (`HoeItem.useOn` :
  `grass_block`/`dirt`/`dirt_path` → `farmland`, `coarse_dirt` → `dirt`,
  `rooted_dirt` → `dirt` + drop `hanging_roots`, son `item.hoe.till`), pelle
  (les 6 blocs `FLATTENABLES` → `dirt_path`, feu de camp allumé prioritaire,
  son `item.shovel.flatten`), hache (21 blocs écorçables → `stripped_*` avec
  `axis`, dés-oxydation du cuivre, retrait de la cire des `waxed_*` en
  conservant les propriétés, sons `item.axe.*`), cisailles sur têtes de
  plantes grimpantes (`kelp`, `cave_vines`, `twisting_vines`,
  `weeping_vines` → âge max, son `block.growing_plant.crop`), tonte manuelle
  des moutons (laine `1..3` de la couleur, `sheared`, son
  `entity.sheep.shear`, `GameEvent.Shear`, durabilité −1), traite des
  vaches/mooshrooms (`milk_bucket`) et bol sur mooshroom (`mushroom_stew`) ;
  durabilité −1 hors créatif, clics consommés.
- **Générateurs et distributeurs** : `SpawnPotentials` pondérés (tirage au
  délai et à la vague, persistance `block_entities.json` compatible avec les
  anciennes sauvegardes, import/export NBT Java et structures) ; œufs de spawn
  au distributeur (`<mob>_spawn_egg` → mob devant le bloc, son
  `block.dispenser.dispense`, file dédiée distincte des abeilles de ruche,
  repli en éjection pour les mobs inconnus) ; cisailles sur mouton au
  distributeur (demande différée résolue par l'app : mouton tondu, laine
  `1..3` de sa couleur, son, durabilité +1, échec sans usure sinon).
- **Écran distributeur/goutteur** : `DispenserMenu` 3×3 + inventaire du joueur
  (`dispenser.png`, titres `Dispenser`/`Dropper`), ouverture au clic droit sur
  `dispenser`/`dropper`, aller-retour block entity et métadonnées par slot,
  transferts hoppers, tirage unique de la `loot_table`, casse du bloc ouvert
  sans résurrection.
- **Bureau de lecture (`lectern`)** : pose et retrait de
  `written_book`/`writable_book` (clic PASS/CONSUME, `split(1)`, son
  `item.book.put`), écran de lecture (`book.png`, pages, boutons et clavier,
  `Take Book`, fermeture Échap), changement de page avec `powered=true`
  pendant 2 ticks et son `item.book.page_turn`, sortie analogique = page,
  signaux redstone, drop du livre à la casse, persistance du block entity,
  `ItemMeta` de livre (pages/titre/auteur NBT) et import/export Java.
- **Dégâts environnementaux** : buisson à baies (`SweetBerryBushBlock`,
  déplacement horizontal ≥ 0,003 et âge > 0 → 1,0 + exhaustion 0,1),
  `cramming` (`maxEntityCramming`, 24 entités, tirage 1/4, 6,0 contournant
  l'armure), étouffement `in_wall` (1,0 contournant l'armure, un coup toutes
  les 10 ticks), `fly_into_wall` contourne désormais l'armure, extinction du
  feu par pluie ou poudreuse, EPF appliqué même avec `BYPASSES_ARMOR` (hors
  `BYPASSES_INVULNERABILITY`).
- **Fumoirs et hauts-fourneaux** : variantes de fourneau (`smoker`,
  `blast_furnace`) avec leurs recettes `smoking`/`blasting`, cuisson en
  100 ticks (contre 200 au four) et carburant consommé deux fois moins vite,
  clic droit et écrans dédiés (`smoker.png`, `blast_furnace.png`, titres
  localisés), livre de recettes filtré, statistiques `interact_with_smoker`
  et `interact_with_blast_furnace`, persistance du type dans le block entity
  et import/export Java/structures, lumière `lit` (13), sons et particules
  `animateTick`, tick ouvert/fermé, hoppers et goutteurs fonctionnels.
- **Catalyseur sculk** : `SculkCatalystBlockEntity`/`SculkSpreader`, réaction
  `ENTITY_DIE`, bloom sur 8 ticks, propagation et conversion en sculk,
  sons/particules dédiés.
- **Oxydation du cuivre** : paliers `WeatheringCopper` par random tick,
  blocs cirés exclus, propriétés d'état conservées.
- **Flèches** : percement, flèches trempées avec effets de potion et flèche
  spectrale (`Glowing` 200 ticks).
- **Améthyste, dripstone et propagule** : croissance du `budding_amethyst`,
  stalactites/stalagmites (croissance, fusion, chute, remplissage des
  chaudrons), `mangrove_propagule` et croissance/supports associés.
- **Butin et drops** : conditions creeper/tortue/gardien/grand gardien/mouton,
  division des slimes et règles de butin associées.
- **Distributeurs étendus** : fusées de feu d'artifice, bateaux, armures,
  golems de citrouille/fer, têtes de wither, tonte des champignons-vache et
  des golems, comportements et items éjectés complétés.
- **Reproduction et apprivoisement** : nourrissage, mode amour, bébés,
  loups/chats/chevaux et persistance NBT associée.
- **IA Brain** : Zoglin, Hoglin, PiglinBrute et Warden complets (riposte,
  colère, diffusion, états et objectifs), avec correctif du suivi de
  `disturbance` du Warden.
- **Panneaux suspendus et traitement du texte** : panneaux suspendus plafond
  et muraux, chaînage, waterlogging, cirage au miel, teinture, encre
  lumineuse/noire et édition, avec rendu et import/export NBT.
- **Worldgen** : fossiles (coal/diamond et Nether), jigsaw et gabarits
  associés, feuilles avec propriété `distance`, `end gateway` (recherche de
  sortie et téléportation).
- **Boîtes de shulker et coffre de l'Ender** : 17 variantes, 27 slots, butin
  de structure, drop du contenu via `BlockEntityTag`, interactions
  hopper/distributeur, coffre de l'Ender par joueur, NBT et sons.
- **Blocs suspects au pinceau** : `suspicious_sand`/`suspicious_gravel`,
  brossage progressif (`dusted`, reset planifié), particules de poussière,
  butin `archaeology/*`, processeurs de ruines océaniques et persistance
  Java/native.
- **Environnement et physique** : `makeStuckInBlock` (buissons à baies et
  poudreuse), destruction de la poudreuse par les entités en feu, cramming
  entre mobs, précipitations par biome (`RAIN`/`SNOW`/`NONE`) et
  respiration/apnée liées.
- **Crânes et têtes** : 7 types sol et muraux (`SkullBlock`/`WallSkullBlock`,
  `StandingAndWallBlockItem`), rotation 16 segments, `SkullBlockEntity`
  (`SkullOwner`, legacy `ExtraType`, `note_block_sound`), import/export Java
  avec champs inconnus préservés, drop `PlayerHead` avec `SkullOwner` et son
  `BlockEntityTag`, et apparition du Wither à la pose de la 3ᵉ tête
  (motif complet). Écarts documentés : animation cliente dragon/piglin et
  textures de skin des têtes de joueur.
- **Juke-box** : `JukeboxBlockEntity` avec table des 16 disques 1.20.1
  (durée, sortie comparateur, clé audio), minuterie de fin de morceau,
  événements `JUKEBOX_PLAY`/`JUKEBOX_STOP_PLAY`, particules `NOTE`, sortie
  analogique et signal 15 tant que le disque joue, arrêt du sink audio dédié,
  transferts hopper (insertion/aspiration), persistance native, import/export
  Java (`RecordItem` + compteurs), conservation des métadonnées du disque et
  pose depuis un item portant `BlockEntityTag.RecordItem` (disque chargé sans
  lecture, `has_record=true`, état sauvegardé).
- **Cloche** : `BellBlockEntity` (balancement 50 ticks, résonance 5+40 ticks,
  `Glowing` 60 ticks sur les raiders à moins de 48 blocs, particules
  `ENTITY_EFFECT` colorées, son `block.bell.resonate`), attachements sol /
  plafond / mur simple / double mur, support et `updateShape`, rendu BER
  `BellRenderer` (angle `sin(f/π)/(4+f/3)` et axe) et import/export Java.
- **Alambic** : état enregistré dès la pose, drops complets à la casse
  (fioles, ingrédient, carburant), synchronisation des propriétés de bloc
  `has_bottle_0..2` (y compris alambic ouvert) et sortie analogique du
  comparateur sur les 5 slots.
- **Table d'enchantement** : `EnchantmentTableBlockEntity` créé à la pose,
  nom personnalisé repris de l'item (`setPlacedBy`) et affiché en titre du
  menu, animation 20 Hz du livre (`bookAnimationTick` : ouverture/fermeture
  à 3 blocs, orientation vers le joueur, battement des pages), bibliothèques
  valides filtrées par support d'air, rendu BER interpolé complet
  (`rot/oRot`, `flip/oFlip`, `open/oOpen`, phase `time`), persistance native,
  import/export Java (`CustomName` + champs inconnus) et templates.
- **Bloc jigsaw** : `JigsawBlockEntity` (`name`, `target`, `pool`,
  `final_state`, `joint` rollable/aligned), pose orientée `ORIENTATION`
  (12 valeurs `front_top`), BE créé à la pose et retiré à la casse,
  persistance native et import/export Java avec champs inconnus préservés,
  templates de structure ; écarts documentés : GUI d'édition et repli
  `joint` dépendant de l'axe de la face avant.
- **Commandes `/data`** : `get`, `merge`, `remove` et `modify`
  (`set|merge|append|prepend|insert`) couvrent `block` et `storage` ;
  `modify` accepte `value <nbt>`, `from <block|entity|storage> … [sourcePath]`
  et `string <block|entity|storage> … [sourcePath] [start [end]]` (source lue
  avant l'accès à la cible, texte brut des tags valeurs, sous-chaîne en unités
  UTF-16 avec indices négatifs et erreurs Vanilla), et crée les cibles
  manquantes de `merge`/`append`/`prepend`/`insert` par `getOrCreate`.
  `block` lit et réécrit le block entity en NBT fidèle `saveWithFullMetadata` /
  `BlockEntity.load` (conteneurs, fourneaux, panneaux, juke-box, bureau de
  lecture, catalyseur sculk, blocs de commande via `World.command_blocks`,
  jigsaw, tables, etc.) en conservant l'état de bloc et le type existant
  lorsqu'on édite `id` ; le coffre double, sans NBT fidèle dans le registre,
  reste en lecture seule. `entity` échoue comme en Vanilla pour le joueur
  (`commands.data.entity.invalid`). `NbtPath` porte les clés simples/quotées,
  index `[n]` (négatifs compris), `[]`, `[{…}]`, `clé{…}` et `{…}` racine
  (motifs `NbtUtils.compareNbt`), avec `get` multi-valeurs, `set`/`merge`/
  `append`/`prepend`/`insert`/`remove` multi-cibles et lecture des motifs
  SNBT avec espaces ; écarts documentés : tableaux NBT non adressables par un
  chemin et erreurs intermédiaires `arguments.nbtpath.nothing_found` rendues
  par les messages de cible. Les erreurs de position
  reprennent `argument.pos.outofworld` / `argument.pos.unloaded`, les messages
  `commands.data.block.modified` et le reste brut des arguments `GreedyString`
  est analysé comme SNBT.
- **Blocs de commande** : état enregistré à la pose (`mode` impulse/chaîne/
  répétition, `facing`, `conditional`, `auto` du bloc chaîne, nom
  personnalisé), retiré à la casse ; `neighbor_changed` redstone avec
  `powered`, front montant impulse, `conditionMet` (succès du bloc derrière)
  et repeating actif si `powered`/Always Active ; sortie analogique
  `successCount` pour le comparateur ; persistance native dans
  `block_entities.json` et import/export Java (`CommandBlockEntity` +
  `BaseCommandBlock`, champs inconnus et retraits) ; au tick, le registre est
  resynchronisé sur l'état des blocs chargés (`facing`/`conditional`, variante
  remplacée ou entrée retirée si le bloc disparaît) ; écart documenté : pas
  d'écran d'édition.
- **Têtes et blocs de note** : `NoteBlock.getCustomSoundId` lit
  `note_block_sound` de la `SkullBlockEntity` au-dessus d'un bloc de note pour
  l'instrument `custom_head` (`player_head`) et joue le son personnalisé
  (source `RECORDS`, volume 3.0, pitch 1.0) ; une tête absente ou sans son
  laisse le bloc silencieux, les instruments normaux restent inchangés.
- **Minage et blocs infestés** : la règle `doTileDrops` conditionne les
  drops de blocs (`spawn_drops_state`), les contenus de block entities et
  l'XP de minage (états retirés même sans drop ; le disque du juke-box reste
  lâché comme `popOutRecord`) ; XP sculk (capteur/hurleur/catalyseur 5),
  générateur en deux tirages `15 + nextInt(15) + nextInt(15)`, Silk Touch
  supprimant l'XP des minerais et blocs sculk (sauf générateur) ; les blocs
  `infested_*` libèrent un silverfish à `(x+0.5, y, z+0.5)` sans Silk Touch
  et avec `doTileDrops`, et le bloc hôte tombe avec soie (animation
  d'apparition cliente non portée).
- **Règles `doMobLoot` et `doEntityDrops`** : `doMobLoot` conditionne le
  butin de table, le butin personnalisé (équipement Java, inventaire piglin,
  bannière funeste), l'XP des mobs ainsi que l'XP et l'étoile du Nether du
  Wither ; Bad Omen et l'œuf du dragon restent indépendants. `doEntityDrops`
  conditionne les drops des cadres/tableaux (item retiré, destruction,
  support perdu) et des blocs tombants (casse à l'atterrissage ou retrait par
  âge/vide).
- **Explosions et block entities** : les drops passent par `roll_block_drops`
  et transportent un `ItemMeta` (fusion uniquement à métadonnées égales) ;
  les contenus de conteneurs, alambic, feu de camp, bureau de lecture,
  juke-box (disque avec son tag) et bibliothèque sculptée tombent en piles
  séparées ; une boîte de shulker détruite conserve `BlockEntityTag.Items` et
  son nom personnalisé ; bannières (motifs), têtes de joueur et table
  d'enchantement (nom) recopient leur NBT avant l'oubli de l'état.
- **Décroissance du butin d'explosion** : `survives_explosion` et
  `explosion_decay` reçoivent `EXPLOSION_RADIUS` en `DESTROY_WITH_DECAY`
  (chance `1/rayon` par condition et par élément de pile) ; règles
  `blockExplosionDropDecay` (lits, ancres de réapparition, cristaux et
  piliers de l'End), `mobExplosionDropDecay` (boules de feu, crânes du
  Wither) et `tntExplosionDropDecay` (TNT amorcée, wagonnets de TNT,
  synchronisée dans `World`).
- **Drops d'explosion et `doTileDrops`** : les drops de table, contenus de
  conteneurs et boîtes de shulker sont supprimés quand la règle est à faux ;
  seuls le disque du juke-box (`popOutRecord`) et le livre du bureau
  (`popBook`, entités d'item directes) restent lâchés.
- **Chaudrons (`entityInside`)** : joueur en feu dans l'eau → extinction et
  niveau d'eau −1 ; dans la neige poudreuse → extinction et conversion en
  `water_cauldron` de même niveau ; chaudron de lave → 4,0 dégâts `lava` +
  15 s de feu (sans `isInLava`, donc pas de réduction de chute) ; au-dessus
  du contenu, aucun effet.
- **Tiges de citrouille et melon** : `StemBlock.randomTick` complet (lumière
  ≥ 9, vitesse de croissance `CropBlock.getGrowthSpeed`, âge 0..7) ; à l'âge
  7, pose du fruit `pumpkin`/`melon` sur une case d'air horizontale (ordre
  `Plane.HORIZONTAL` NORTH/EAST/SOUTH/WEST) au-dessus de `farmland` ou
  `#minecraft:dirt`, et remplacement de la tige par `attached_*_stem` avec
  `facing` vers le fruit ; le random tick des tiges passe par le chemin monde
  (voisins), y compris le wrapper `tick_crops`.
- **Blocs suspects qui tombent** : `BrushableBlock` (`suspicious_sand`,
  `suspicious_gravel`) implémente `Fallable` ; `block_neighbor_update` et la
  pose planifient le contrôle de chute à 2 ticks (`FallingBlockEntity.fall`
  + `disableDrop`), la source passe à l'air et sa block entity est oubliée,
  l'entité transporte l'état complet (`dusted` conservé) avec `cancel_drop` ;
  à l'atterrissage le bloc se brise sans se poser ni lâcher d'item
  (`onBrokenAfterFall` : son/particules de casse et
  `GameEvent.BLOCK_DESTROY`), sur support plein il reste en place.
- **Rendu des boîtes de shulker** : `ShulkerBoxRenderer` branché dans
  `app/frame.rs` avec couleur des 17 variantes, `FACING` six directions
  (`Direction.getRotation`), animation `progressOld`→`progress` interpolée
  (`getProgress(partial)`), transition ouverture/fermeture rendue dans
  `render/block_entity.rs` ; `canOpen` refuse l'ouverture si la zone balayée
  par le couvercle (0→0.5 dans `facing`) heurte un bloc, sauf si la boîte est
  déjà en mouvement ; `updateAnimation` signale les ticks `OPENING` (poussée
  `moveCollidedEntities` : zone `[1+min, 1+max]` le long de `facing`, delta
  `(taille + 0.01) × facing`, appliqué avec balayage de collision au joueur,
  aux items, mobs, armor stands — marqueur ignoré —, orbes d'XP, projectiles,
  blocs tombants, bateaux et wagonnets) et les arrivées `OPENED`/`CLOSED`
  (`doNeighborUpdates` : hook de forme des 6 voisins). Écarts documentés :
  cadres/tableaux et entités de boss non retirés par la poussée.
- **Pistons collants** : `PistonStructureResolver` complet — chaînes de blocs
  collants (`slime_block`/`honey_block` : slime↔slime, honey↔honey,
  collant↔quelconque, slime↔honey non collants), propagation en ligne et
  branchement (`addBlockLine`/`addBranchingBlocks`), limite de 12 blocs,
  réordonnancement des collisions, traction de la structure collée entière à
  la rétraction, terracotta vernie poussable uniquement dans son axe
  (`PUSH_ONLY`), blocs à entité détruits (`DESTROY`) ; conflit de structure →
  piston bloqué.
- **Mélange des biomes et fluides (mesher)** : `ClientLevel.calculateBlockTint`
  — grille `(2r+1)²` centrée sur la colonne, moyenne uniforme par canal, rayon
  `0..=7` (défaut 2) piloté par `biomeBlendRadius` (`Opt::BiomeBlend`), cache
  par colonne vidé au changement de rayon, sections remaillées ; rendu des
  fluides `LiquidBlockRenderer.tesselate` — rotation UV du dessus selon
  `getFlow`, courbure de surface (`getHeight`/`calculateAverageHeight`), dessus
  muté `-0.001`, côtés rentrés `0.001` avec UV `[0,1/2]`, face arrière du
  dessus, `water_overlay` devant verre/feuilles, occultation des faces par
  voisin/forme (`Shapes.blockOccudes`) et auto-occultation des blocs
  waterloggés.
- **Effets cachés et métadonnées de troc** : `MobEffectInstance.update` /
  `tick` / `setDetailsFrom` — chaîne `hiddenEffect` (amplificateur supérieur
  plus court, mise à jour récursive, relais à l'expiration, ticks, drapeaux),
  sérialisation NBT `HiddenEffect` + `FactorCalculationData` ;
  `SuspiciousStewItem.saveMobEffect` (`Effects: [{EffectId, EffectDuration}]`)
  sur les six ragoûts du fermier ; `DyeableLeatherItem.dyeArmor` (formule RGB,
  ordre des tirages RNG, seules les pièces `DyeableArmorItem`) ; cartes au
  trésor `filled_map.monument`/`mansion` avec `Decorations` et report dans
  `MapItemSavedData` ; tags NBT des piles de troc dans `MerchantOffer`.
- **Passerelles de l'End (`TheEndGatewayBlockEntity`)** : état par bloc
  (`age`, `teleportCooldown`, `exitPortal`, `exactTeleport`) dans `World`,
  tick (cooldown 100→40, palier 2400, âge réel pour le faisceau), sortie
  exacte (`x+0.5, y, z+0.5`) ou différée
  (`find_or_create_valid_teleport_pos`, île `end_island` avec graine
  `BlockPos.asLong`, `knownExit(pos, false)`), perle de l'Ender → propriétaire
  téléporté et perle retirée, choix aléatoire des entités du bloc, persistance
  `block_entities.json` + NBT (`Age`/`ExitPortal`/`ExactTeleport`), config de la
  feature `end_gateway_return` enregistrée dans le chunk ; docs obsolètes
  `dimension.rs`/`README.md` corrigées (dragon, cristaux, œuf et yeux déjà
  portés).
- **Durabilité et vitesse de minage** : **Solidité**
  (`DigDurabilityEnchantment.shouldIgnoreDurabilityDrop` : `1/(niveau+1)` par
  point pour outils/armes, `0,6 + 0,4/(niveau+1)` pour les `ArmorItem`) et
  `Unbreakable` dans `ItemStack::hurt_with`/`Inventory::damage_slot` ;
  `hurt_armor` limité aux pièces d'armure ; **Haste / Conduit Power / Mining
  Fatigue** dans `Inventory::held_destroy_speed` (`MobEffectUtil.hasDigSpeed`
  et facteurs `DIG_SLOWDOWN`, avant l'eau et le hors-sol).
- **Faim et sons de repas** : régénération de faim en Peaceful
  (`FoodData.tick_peaceful` : +1 toutes les 10 ticks) ; sons de consommation
  `LivingEntity.triggerItemUseEffects` (éclats tous les 4 ticks) et événement
  miel exact `item.honey_bottle.drink` ; effets `FoodProperties.effects`
  (`addEatEffect`, probabilité `chance`) et restes de conteneurs vérifiés
  ligne à ligne contre Java.
- **Projectiles de mobs : golem de neige et noyé** : `RangedAttackGoal`
  générique (`Goal::RangedAttack`, `Mob::ranged_goal_tick` : `attackTime`
  initial au lerp, cycle, `seeTime`, tir perdu sans LOS) ; golem de neige
  (`RangedAttackGoal(1.25, 20, 10)` + ciblage `Enemy` à 16 blocs,
  `snowball_from_mob` vitesse 1.6 / inaccuracy 12, 0 dégât + recul 0,4, 3,0
  sur blaze, collision mob→mob) ; noyé (équipement de spawn trident/canne
  10 %, nautile 3 % garanti, `trident_from_mob` 1.6 /
  `14 − 4 × difficulté`, `DrownedTridentAttackGoal` conditionné au trident,
  impact 8,0 fixes + `dealt_damage`, cohabitation avec la mêlée).
- **Fidélité `EndDragonFight` / `EnderDragon`** : `findOrCreateDragon`
  (dragon recréé après 1200 ticks sans dragon), `tryRespawn` par intersection
  AABB (tous les cristaux par côté), `respawnDragon` convertit le podium en
  `end_stone` (`ClearExitPortal`) avant `SpawnExitPortal(false)`,
  `update_crystal_count` borné aux boîtes des piliers (cristaux du joueur
  ignorés), `scan_state` fidèle (`DiscardDragon`, podium inactif), œuf à
  `getHeightmapPos`, `check_walls` (`dragon_immune`/`dragon_transparent`,
  `mobGriefing`), sources de dégâts filtrées (`is_sitting` = `BreathAttack`
  seul), XP de mort fractionnée (10 × 8 % + 20 %), `EndCrystal.time`
  aléatoire et feu sous le cristal, barre de boss dans un rayon de 192 blocs
  quand le dragon est vivant.
- **Distributeur / goutteur** : poudre d'os complète (`BoneMealItem.growCrop` :
  cultures, tiges, baies, cacao, algues, pickles, kelp, lianes, cave vines,
  herbes, fleurs, terre racinaire, pousses, bambou, pétales, propagule ;
  `levelEvent 1505` + son, échec = pile conservée + `fail`), boîtes de shulker
  (contenu `BlockEntityTag`, facing, son de pose), flèches tipped/spectral
  (`apply_arrow_item`), seaux de mobs (6 items → spawn, sons
  `item.bucket.empty_*`, seau vide rendu), seau de poudreuse et ramassage
  (`levelEvent 2001`), eau/lave (sons, `gameEvent`), équipement de mobs (file
  `take_dispenser_mob_armor`, `equip_sound`), noms personnalisés sur armor
  stands et wagonnets, événements 2000/2001 mis en file, `BlockActivate`
  quand vide.
- **TNT** : allumage par casse joueur hors créatif si `unstable=true`
  (`TntBlock.playerWillDestroy`, fuse 80, butin selon la table) ; propriétaire
  `TntOwner { Player, Mob }` propagé depuis le briquet et hérité par les
  explosions en chaîne (`death_killer`) ; `TNT_PRIMED` + fumée via
  `take_pending_fx` (`wasExploded` silencieux) ; poussée par courants de
  fluides dans l'ordre Java ; `wasExploded` fuse courte 10..29.
- **Feu de camp** : `entityInside` (1,0 `campfire` / 2,0 `soul_campfire`,
  Frost Walker, Fire Resistance, cadence 10 ticks), waterlogging (extinction,
  `canLight`), extinction à la pelle (`ToolKind::Shovel`, items conservés,
  `levelEvent 1009`, usure 1), `getStateForPlacement` complet (facing corrigé),
  fumée `makeParticles` + 4 colonnes de cuisson, sons d'extinction par l'eau.
- **Animations des modèles d'entités** : machine à états complète de l'axolotl
  (`setupAnim` : mort simulée, nage, vol stationnaire aquatique, reptation au
  sol, `rotLerp`, miroir des pattes, mémoire de rotations par entité) ;
  `isAutoSpinAttack` (Riptide) câblé ; couche des yeux d'enderman ; liste
  explicite des familles à `setupAnim` non neutre au repos ; nombreux
  commentaires « non porté » obsolètes corrigés (warden, ravager, illager,
  parrot, piglin, sniffer, polar bear, pufferfish, ghast, blaze, wither…).
- **Import Java `EndCrystal` et `end_gateway`** : mapper `EndCrystal`
  (`Pos`, `BeamTarget`, `ShowBottom`, UUID ; export symétrique préservant le
  NBT inconnu) ; `load_java_dragon_fight` lit les entités
  `minecraft:end_crystal` de `DIM1/entities` (repli sur les 10 piliers si
  aucune) ; import/export Anvil des block entities `minecraft:end_gateway`
  (`Age`/`ExitPortal`/`ExactTeleport`, bornes `isInSpawnableBounds`, retrait
  du NBT quand le bloc change).
- **Commandes** : `BlockInput`/`BlockPredicate` (`<bloc>[états]{nbt}`,
  `#tag`, comparaison NBT) ; `/fill replace <filter>` (comptes exacts) ;
  `/clone filtered <filter>` (`masked`/`replace`, `force`/`move`/`normal`,
  `ERROR_OVERLAP`, block entities) ; `/teleport` rotation absolue/relative et
  `facing <pos>`/`facing entity [feet|eyes]` ; `/execute if|unless
  block|biome|loaded|dimension` et `store (result|success)
  score|block|entity|storage`.
- **Prédicats d'advancements** : `EntityPredicate` complet (`effects`,
  `type_specific` : lightning, fishing hook, player, slime, variantes
  cat/frog/axolotl/boat/fox/mooshroom/painting/rabbit/horse/llama/villager/
  parrot/tropical_fish, `vehicle`, `passenger`, `targeted_entity`, `team`,
  tags d'entités) ; `BlockPredicate.nbt` (NBT de block entity) ;
  `FluidPredicate.tag` ; `ItemPredicate` (`potion`, `nbt`, `enchantments`,
  `stored_enchantments`, cas vides) ; `DamageSourcePredicate` sur
  `killing_blow` ; `EntityFlagsPredicate` ; déclencheur `EffectsChanged`.
- **Block entities (coffres, têtes, panneaux, hurleur sculk)** :
  `ChestLidController` exact (lissage 20 Hz, `getOpenness(partial)`, double
  coffre fusionné, `trigger_event`/sons), coffre de l'Ender (couvercle dédié +
  3 particules `PORTAL`), `SculkShriekerBlockEntity.tryRespond` → Darkness
  260 ticks à 40 blocs (rafraîchi), panneaux : `clickEvent` `run_command`
  exécuté au clic sur la face regardée avant `isWaxed`, édition des deux faces
  (`front_text`/`back_text`), têtes : animation dragon/piglin sous redstone
  (`getAnimation(partial)`).
- **Structures et butin (P1)** : entités des templates
  (`StructureTemplate.placeEntities` : position/rotation/mirroir, NBT
  `entities`, `UUID` retiré ; villageois réels des villages instanciés via
  `World::pending_structure_template_spawns`, l'heuristique reste en repli) ;
  wagonnet de butin de mineshaft (`chest_minecart` + rail,
  `LootTable`/`LootTableSeed` déballé à la première ouverture, import/export
  Java et persistance native) ; Stray : flèche empoisonnée `slowness` ;
  `Creeper.droppedSkulls` (une seule tête par creeper chargé).
- **IA V0 — socle `Goal`/`GoalSelector` Vanilla** : `GoalFlags`
  (`MOVE|LOOK|JUMP|TARGET`), `WrappedGoal` (préemption stricte par priorité,
  `is_interruptable`), `GoalSelector` en ordre d'insertion avec verrouillage
  par drapeaux et buts multiples simultanés, `adjustedTickDelay`
  (`positiveCeilDiv(d,2)`), cadence `serverAiStep` 1 tick/2 (parité
  `tick + entity_id`, `requiresUpdateEveryTick`), `update_control_flags`
  tous les 5 ticks, suppression du `rescan_in` inventé ; 19 buts migrés avec
  leurs flags et probabilités Vanilla (`Wander`/`Swim`
  `reducedTickDelay`, `LookAtPlayer` 0,02/espèce, `EatBlock` 1/1000,
  `Take`/`Leave`), `targetSelector` en place pour la suite.
- **Gel, critiques, équipes et bouclier (gameplay)** : `LivingEntity.tryAddFrost`
  (vitesse `1 − 0,5 × percentFrozen`, `removeFrost` hors sol), coups critiques
  excluant `onClimbable`/`isPassenger` (`on_climbable_at` : `CLIMBABLE` +
  trappe-échelle, poudreuse exclue), balayage excluant les alliés de la même
  équipe scoreboard (`isAlliedTo`), bouclier cassé : son `entity.item.break` +
  5 éclats `ITEM` (au lieu d'une casse de bloc), `triggerItemUseEffects(16)`
  en fin de consommation, sons de lancer d'œuf/boule de neige, cramming des
  passagers ; écarts `Team.CollisionRule`, `Stats.ITEM_USED`,
  `BlockEntityTag.sherds` précisés.
- **Audio, météo et debug F3** : `MusicManager`/`Musics` 1.20.1 sans fondu
  (arrêt net, `replaceCurrentMusic`, bornes 20–600 / 12 000–24 000 /
  End 6 000–24 000, premier morceau au 101ᵉ tick) ; `WeatherLevels`
  (`oRainLevel`/`rainLevel`, `oThunderLevel`/`thunderLevel`,
  `advanceWeatherCycle` ±0,01/tick, `getRainLevel(partial)` interpolés,
  `LevelRenderer.ticks`) ; `tickRain` unifié (RNG `ticks × 312987231`,
  particules et son `weather.rain`/`weather.rain.above` via `rainSoundTime`) ;
  hitboxes excluant les entités invisibles, notes F3+Maj/pie chart.
- **Projectiles : crachat de lama, flèches de shulker, faisceau du gardien** :
  `LlamaSpit` (gravité 0,06, traînée 0,99, 0,25×0,25, discard eau/bloc plein,
  1,0 dégât + recul 0,4, `llama_spit_from_mob` avec offset `yBodyRot`) ;
  `ShulkerBullet` (0,3125, vol guidé par segments `target_delta`/`flightSteps`,
  re-sélection, 4,0 dégâts + Lévitation 200, destructible, discard en
  Peaceful) ; rendu `guardian_beam.rs` (`GuardianRenderer` : échelle
  d'animation 80/60, couleur dynamique, UV défilantes, quads croisés) et
  branchement `build_projectile_geometry_with_beams`.
- **Dragon D9/D10 — phases distinctes** : 11 `DragonPhase` aux ids Vanilla
  exacts (0..10) avec `begin`/`end`, `fly_speed`/`turn_speed`/`on_hurt` par
  phase, graphe de vol à 24 nœuds + A* (`findPath`), phases `HoldingPattern`
  (décisions cristaux/strafe/landing), `StrafePlayer` (boule de feu
  `DragonFireball`), `LandingApproach`/`Landing`, `SittingScanning`
  (`scanningTime` 25/100), `SittingAttacking` (rugissement 41 ticks),
  `SittingFlaming` (`flameCount` ×4), `ChargingPlayer`, `Takeoff`,
  `Hovering`, `Dying` ; `onHurt` par phase ; `BossBarState`
  (`BossBarColor`/`Overlay`, 192 blocs, 20 ticks) ; `boss_phase_name`
  étendu dans `app/mobs.rs`.
- **IA V1 — `targetSelector`** : `TargetingConditions` (portée, visibilité,
  alliances, LOS via `Sensing` en cache par tick), `EntityView`/`EntityId`
  stable par tick, `TargetGoal` (`mustSee`, `unseenMemoryTicks` 60→30 et
  300→150, `stop → setTarget(null)`), `NearestAttackableTargetGoal`
  (`reducedTickDelay(10)=5`, AABB `inflate(range, 4, range)`),
  `HurtByTargetGoal` (`alertOthers`, `universalAnger`, `toIgnoreDamage`),
  `ResetUniversalAngerTargetGoal`, `OwnerHurtByTargetGoal`/
  `OwnerHurtTargetGoal`, `DefendVillageTargetGoal`,
  `NonTameRandomTargetGoal`, `AvoidEntityGoal` généralisé (joueur et mobs) ;
  tables `targetSelector` pour ~39 mobs ; `MeleeAttack`, `RangedAttack`,
  `Swell`, `Leap`, `SlimeJump` utilisent `AiState::target`.
- **Superflat, biome unique et Reset Icon** : `CreateFlatWorldScreen`/
  `PresetFlatWorldScreen` (`FlatLevelGeneratorSettings`/`FlatLayerInfo`,
  format JSON Vanilla, presets, export/import `couches;biome`, bornage 384),
  `CreateBuffetWorldScreen` (`single_biome.rs`), câblage `CreateWorldScreen`
  (Customize, modales, molette, Échap), persistance `flat_settings`/
  `single_biome` dans `WorldSave`, `World::set_flat_layers` + `AsyncGenerator`
  (couches superflat transmises à `generate_chunk`), `Reset Icon` dans
  `EditWorldScreen` (suppression de `icon.png`, bouton grisé après clic,
  lecture seule pour les mondes Java). Écarts : biome unique persisté mais
  `FixedBiomeSource` pas encore branché côté worldgen ; `Optimize World`
  grisé (pas de DataFixerUpper).
- **Options, touches, créatif, lectern et écrans bloc de commande / jigsaw** :
  `Options` : `forceUnicodeFont`, `resourcePacks`/`incompatibleResourcePacks`,
  `hideServerAddress`, `overrideWidth/Height`, `useNativeTransport`,
  `tutorialStep`, `glDebugVerbosity`, `skipMultiplayerWarning`,
  `skipRealms32bitWarning`, `joinedFirstServer`, `hideBundleTutorial`,
  `syncChunkWrites`, `telemetryOptInExtra`, `onboardAccessibility` (ordre et
  défauts Vanilla) ; touches : `scancode.<n>` distinct de
  `key.keyboard.<n>` ; créatif : variantes générées (26 peintures placeables
  + 4 OP, 16 niveaux de `light`) ; lectern : texte stylé (couleurs, gras,
  italique, souligné, barré, `StringSplitter`), `clickEvent`
  `change_page`/`run_command` ; écrans `CommandBlockEditScreen` et
  `JigsawBlockEditScreen` (champs, boutons, validité, Generate).
- **Villageois (métiers, IA et commerce)** : inventaire à 8 emplacements,
  `WorkAtComposter` (pain 3 blé → 1 pain ≤ 36, compostage 20 ops, niveau 8
  → bone meal, `levelEvent 1500`), `WorkAtPoi`/`useWorkstation`,
  `HarvestFarmland` (récolte + replantation, `GameEvent.BLOCK_DESTROY`),
  `UseBonemeal` (growCrops, cycle 40), commerce (réputation, remise Héros du
  Village, `rewardTradeXp`, montée différée, potins, `ShowTradesToPlayer`,
  `GiveGiftToHero`, `TradeWithVillager`), professions/POI
  (`Profession::None`, `AssignProfessionFromJobSite`, `ResetProfession`,
  `YieldJobSite`), mémoire de raid/pré-raid (cloche, célébration).
- **Worldgen P2** : `updateShapeAtEdge`/`updateFromNeighbourShapes`/
  `updateShape` (`shape_update.rs` : ordre des faces/directions, barrières,
  murets, escaliers, coffres doubles, portes, plantes, multifaces, torches,
  panneaux, cloches, feux de camp, etc.), appliqué aux templates non-jigsaw,
  arbres et fossiles (templates jigsaw en `knownShape` comme Vanilla) ;
  `findBiomeHorizontal` complet (8 paramètres, `findClosest`, réservoir)
  utilisé par les anneaux de strongholds avec goldens Java ; RNG
  `WorldgenRandom` verrouillé par golden ; `LootTableSeed` consommé pour les
  conteneurs de templates ; sortie analogique du cadre de portail de l'End
  (`end_portal_frame_analog_output`, 15 si œil) ; golden worldgen régénéré.
- **Redstone (finitions P1)** : sortie analogique du cadre de portail de l'End
  (`eye` → 15) ; plaques de pression (`BasePressurePlateBlock` : `TOUCH_AABB`,
  comptage d'entités `entity_contacts`, `MOBS`/`EVERYTHING`, pondérées or
  `ceil(min(15, n)/15 × 15)` / fer `ceil(min(150, n)/150 × 15)`, mise à jour
  différée) ; fil de déclenchement (entités, AABB attaché/non attaché,
  relâchement 10 ticks) ; comparateur : gâteau `(7 − bites) × 2`,
  gâteau-bougie 14, ancre de réapparition `floor(charge/4 × 15)` ; capteur
  sculk/lectern : sens du signal fort corrigé (vers le bas),
  `CalibratedSculkSensor`.
- **Statistiques, équipes et pots décorés** : `Stats.ITEM_USED`
  (`minecraft:used` par item, colonne « Utilisé », câblé sur une trentaine de
  sites : arc, composteur, bouclier, consommation, œufs/boules de neige,
  briquet, seaux, outils, pose de blocs…) ; `Team.CollisionRule`
  (`Always`/`Never`/`PushOtherTeams`/`PushOwnTeam`, NBT/JSON, poussée via
  `collision_rule_allows_push`, commande `/team` complète) ;
  `ItemMeta::sherds` (`BlockEntityTag.sherds`, drop et pose du pot décoré
  préservant ses 4 décorations).
- **Commandes, advancements et inventaire (finitions)** : `/execute positioned
  as` et `rotated as`, `if|unless blocks` comparant aussi les block entities
  (`saveWithoutMetadata`), `/clone from|to <dim>` (dimension chargée), `/data`
  sur tableaux NBT (`[n]`, index négatif, `[]`, `set`/`remove`,
  `append`/`prepend`/`insert`) ; advancements : `block_nbt` renseigné
  (`location`, `stepping_on`, `placed_block`), `effects_changed` câblé
  (`nether/all_potions`, `all_effects`) ; inventaire : `SWORD_EFFICIENT`
  (vitesse 1,5 ; toile 15,0), `hurt_armor` avec `IS_FIRE` (netherite
  ignifugée), `hurt_helmet` (`DAMAGES_HELMET` enclume/stalactite).
- **Import/export Java et sauvegardes (finitions)** : block entities feu de
  camp (`Items`/`CookingTimes`/`CookingTotalTimes`) et alambic (`BrewTime`,
  `Fuel`, potions `Potion` ↔ `BrewedPotion`) ; entités `falling_block`,
  `experience_orb`, `eye_of_ender`, `firework_rocket`, `evoker_fangs`,
  `area_effect_cloud` (aller-retour NBT), `MinecartFurnace`
  (`PushX`/`PushZ`/`Fuel`), `ActiveEffects.Id` en Int ; sauvegardes natives :
  laisse, absorption, timers, effets NBT, équipement + chances de drop,
  métadonnées d'`ArmorStand`, `custom_name` de wagonnet, `Gossips`/`Offers`
  de villageois complets ; `mcrs-java info` : `hardcore`, difficulté,
  `allow_commands`, `spawn`.
- **Worldgen P2 (suite)** : `FixedBiomeSource` complet (`single_biome_surface`
  branché au chargement : `BiomeSource::Fixed`, caches par source, features et
  structures filtrées, anneaux de strongholds) ; block entities NBT des
  templates matérialisées au worldgen (fourneaux, panneaux, générateurs,
  crânes, bannières, boîtes de shulker, blocs suspects…), `pending_loot`
  worldgen/local corrigé ; `bonus_chest` et `void_start_platform`, les 55
  types de `configured_feature` parsés.
- **Projectiles côté mobs et gardien** : lama (`RangedAttackGoal(1.25, 40, 20)`
  priorité 3, `llama_spit_from_mob`, `did_spit`, ciblage des loups non
  apprivoisés) ; shulker (`ShulkerAttack`/`ShulkerPeek`, ancrage,
  téléportation, `shulker_bullet_from_mob`, clone sous 50 % PV, immunité aux
  flèches fermé) ; gardien et ancien gardien (`GuardianAttack` 80/60 ticks,
  dégâts magiques + mêlée 6/8, `GuardianAttackSelector`, malédiction Mining
  Fatigue toutes les 1200 ticks, faisceau rendu via `build_guardian_beam_data`)
  ; araignée des cavernes (Poison 7 s / 15 s) ; golem de neige (fonte par
  biome, traînée de neige, `mobGriefing`) ; `DragonFireball` (physique
  Vanilla 0.1/0.95, nuage `AreaEffectCloud`) ; file de sons avec
  volume/pitch (`take_sound_events`).
- **Block entities et blocs (finitions)** : distributeur : poudre d'os
  complète (azalée, champignons, fungus, `moss_block`, `grass_block`,
  nyliums, glow lichen via `MultifaceSpreader`, dripleaf, `pitcher_crop`) et
  `growWaterPlant` avec coraux ; TNT : source indirecte (`explode_*_source`),
  `on_projectile_hit`, `on_place`, `GameEvent.PRIME_FUSE`, `eye_height` /
  `is_pickable` ; boîtes de shulker : `LockCode` (`Lock` NBT + persistance) ;
  structures : coffre double capturé/restauré en deux compounds ; pousses :
  variantes `_bees_005` (`has_flowers`) ; feu : `INCREASED_FIRE_BURNOUT`
  (`k = -50`) et `isNearRain` ; chaudron : précipitations par biome
  (pluie/neige).

### À venir
- Block entities non modélisées, structures et comportements de blocs encore
  hors périmètre.
- Stockage par sections et LOD 128 (génération asynchrone et mipmaps de
  l'atlas dynamique déjà en place).
- Effets et rendus encore partiels (invisibilité, glowing…).
- Installeur Windows (NSIS/MSI), signature/notarisation macOS.
- Chat/system messages bilingues (l'UI l'est déjà).

## [0.1.0] — 2026-10-26

### Import/export Java 1.20.1
- Import Anvil en lecture seule (chunks `full`, blocs, lumière, entités,
  block entities, playerdata, biomes, heightmaps, ticks).
- Sauvegarde en place sous `./saves/` avec backup ZIP obligatoire,
  `session.lock`, écritures atomiques ; export pour les mondes externes.
- Import de dossiers **ou d'archives `.zip`** ; `level.dat_old` en repli.
- `DataVersion 3465` strict ; refus des mondes moddés/datapacks non vanilla.
- Préservation NBT inconnu, suppression des block entities cassées.

### Entités et joueur
- Mobs/items avec UUID stables, équipement droppé à la mort, passagers,
  nouveaux mobs, positions/rotations/âge/santé aller-retour.
- Inventaire complet (armure 100..103, off-hand 150), slot de hotbar, XP,
  effets actifs.
- Effets : vitesse/lenteur, saut, apnée, résistance au feu, poison/wither,
  régénération.

### Interface
- Import/export Java, statistiques et advancements réels, barre d'XP, effets.
- Bilingue **anglais/français** (Vanilla `en_us`/`fr_fr`), `/lang en_us|fr_fr`.
- Thème/teintes de biomes Java dans le mesher.

### Worldgen
- Terrain noyau exact vs Java (0 mismatch sur stone/deepslate/bedrock/eau).
- Features : chunk (0,0) décoré à **274/98304** divergences, dont **35** hors
  artefacts de tick ; `tuff`/`granite`/`diorite`/`andesite` exacts.
- Corrections `setDecorationSeed`, flux de placement par position et
  `next_long` (moitiés 32 bits signées).

### Performance
- Budget de génération 16 chunks + 6 ms/frame, distance de rendu **1..128**,
  fast-path quand le joueur ne bouge pas.
- Tests : **2146 verts**, 0 échec, 5 ignorés (perf) ; `mc-anvil` 45 verts.

### Paquets
- ZIP portable Linux/macOS, `.deb`, Flatpak, AppImage, ZIP Windows, DMG macOS.
- CI GitHub Actions : build multi-plateformes et release sur tag `v*`.

