# Notes moteur Minecraft (minecraft_rs)

Document de référence rassemblant les informations sur Minecraft Java Edition 1.20.1
utilisées pour implémenter ce moteur en Rust.

---

## 1. Boucle de jeu & Ticks

- **Fréquence de tick : 20 TPS** (1 tick = 50 ms). La logique du jeu (physique,
  IA, ticks de blocs) tourne à 20 Hz, **indépendamment** du rendu (FPS libres).
- **Interpolation** : le rendu interpole les positions d'entités entre le tick
  précédent et le tick courant via un `partialTick` ∈ [0,1], sinon le mouvement
  paraît saccadé.
  ```
  position_rendue = lerp(prev_position, position, partialTick)
  ```
- Implémentation : `src/physics.rs` (`tick()`, `render_position(alpha)`) +
  accumulateur dans `src/main.rs` (`tick_accumulator`, max 5 ticks/frame).

## 2. Physique du joueur (valeurs Vanilla exactes)

| Grandeur | Valeur Vanilla | Unité |
|----------|----------------|-------|
| Marche | 4.317 | m/s |
| Sprint | 5.612 | m/s |
| Sneak | 1.295 | m/s |
| Sprint-jump moyen | 7.127 | m/s |
| Vitesse de saut (initiale) | 0.42 | bloc/tick |
| Gravité | 0.08 | bloc/tick² |
| Drag vertical | 0.98 | par tick |
| Vitesse terminale | 3.92 | bloc/tick |
| Hauteur de saut | 1.2522 | bloc |
| Durée d'un saut | 12 | ticks (0.6 s) |
| Hitbox joueur | 1.8 × 0.6 × 0.6 | bloc (H×l×P) |
| Hauteur des yeux | 1.62 | bloc |

- Formule verticale par tick : `vy = (vy - 0.08) * 0.98`
- Collision : AABB contre blocs, résolution **axe par axe** (Y puis X puis Z) en
  utilisant la position progressivement mise à jour, pour permettre de sauter
  sur un bloc (sliding).

## 3. Coordonnées & Chunks

- **Chunk** : 16 × 16 en X/Z ; en hauteur, la plage monde est **Y = -64 .. 319**
  (384 blocs), divisée en **sections de 16** (24 sections).
- **Coordonnées** : `chunk_x = floor(world_x / 16)`, `local_x = world_x mod 16`
  (le code Rust utilise `div_euclid` / `rem_euclid` pour des restes positifs).
- **Stockage** : palette par section (bits par bloc) + tableau longueur ;
  ici simplifié en `u16` par bloc (`src/world/chunk.rs`).
- **Lighting** : 2 niveaux par bloc (light de bloc + light du ciel), 4 bits chacun.
  Non implémenté ici (éclairage directionnel + AO à la place).

## 4. Rendu

- **Greedy meshing** : fusion des faces coplanaires de même bloc → 1 quad par
  région rectangulaire, réduit énormément le nombre de triangles.
- **Ambient Occlusion (AO)** : par sommet, via les 3 blocs voisins de coin
  (0 → 0.25, 3 → 1.0), avec triangulation adaptative de la diagonale.
- **Texture Atlas** : toutes les textures dans un atlas 4096×4096 ;
  UVs d'une face = sous-rectangle de l'atlas + tiling via `quad_size`.
- **Depth** : `CompareFunction::LessEqual`, `depth_write_enabled` (opaque),
  désactivé pour la passe transparente (eau) et le contour.
- **Transparence** : deux passes (opaque puis eau/verre en `ALPHA_BLENDING`).
- **Brouillard** : exponentiel `exp(-density * dist^gradient)`.

## 5. Protocole réseau (Java Edition, résumé)

- **Handshake** (`packet 0x00`) → **Status/Login** → **Play**.
- Chiffrement AES/CFB8, compression zlib au-delà d'un seuil.
- En Play : `Chunk Data` (palette), `Block Change`, `Player Position`,
  `Keep Alive`, `Chat Message`, etc.
- Non implémenté ici (jeu local) ; `tokio` est présent pour la suite.

## 6. UI / GUI

- **GUI scale** entier auto : `scale` max tel que `width/scale ≥ 320` et
  `height/scale ≥ 240`.
- **widgets.png** : hotbar `(0,0) 182×22`, sélection `(0,22) 24×24`,
  boutons `(0,46) désactivé`, `(0,66) normal`, `(0,86) survol` (200×20, 9-slice).
- **icons.png** : cœurs `(16,0)` conteneur, `(52,0)` plein, `(61,0)` demi ;
  faim idem en `(…,27)`.
- **Police** : `font/ascii.png` (128×128, glyphes 8×8, 16 par ligne), largeur
  d'avance calculée depuis l'encre réelle de chaque glyphe.
- **Logo** : `title/minecraft.png` (1024×256) + `title/edition.png` (512×64).

## 7. Contrôles (implémentés)

| Touche | Action |
|--------|--------|
| ZQSD / WASD | déplacement (relatif caméra) |
| Espace | saut |
| Shift | sneak |
| Ctrl | sprint |
| Souris | regarder |
| Clic gauche / droit | casser / poser |
| 1–9, molette | hotbar |
| E | inventaire |
| T | chat |
| Tab | liste des joueurs |
| F3 | écran de debug |
| F5 | vue 1ʳᵉ / 3ᵉ personne |
| Échap | pause |

## 8. Constantes procédurales du monde (ce projet)

- Bruit : `Fbm<Perlin>` (4 octaves, fréquence 0.01) pour les collines.
- Hauteur de base Y = 64, amplitude ≈ 20.
- Couches : Grass (surface), 3× Dirt, puis Stone.
- Eau : `water_noise` + `water_level = 63`.

## 9. Arbres & végétation (ce projet)

- **Placement déterministe** : un PRNG (hash 64 bits de `(x, z, graine)`) décide
  si un arbre pousse à une colonne (≈ 1,2 % des colonnes). Aucun état n'est
  stocké : le même monde est régénéré à l'identique.
- **Génération inter-chunks** : lors de la génération d'un chunk, on échantillonne
  une zone **élargie de 2 blocs** pour capter les arbres dont le tronc est dans un
  chunk voisin mais dont le feuillage déborde ici.
- **Chêne** : tronc `oak_log` de 4–5 blocs, feuillage `oak_leaves` sur 2 couches de
  rayon 2 (+ coins retirés) puis 2 couches de rayon 1, avec une pointe.
- **Décoration** : ~18 % des colonnes d'herbe émergée reçoivent une plante en
  croix (`grass`, `poppy`, `dandelion`).

## 10. Modèles de blocs JSON (ce projet)

Minecraft décrit la géométrie des blocs non-cubiques dans
`assets/minecraft/models/block/*.json`. Le module `src/world/block_model.rs` :

1. charge le JSON brut (serde) ;
2. remonte la chaîne `parent` (jusqu'à 32 niveaux) ;
3. fusionne les `textures` (l'enfant surcharge le parent) ;
4. prend les `elements` du premier modèle de la chaîne qui en définit ;
5. résout les variables `#all`, `#side`, `#cross`… vers un chemin de texture ;
6. convertit `minecraft:block/oak_planks` → entrée d'atlas
   `minecraft_textures_block_oak_planks`.

Le mesher (`src/world/mesher.rs`) génère alors des quads explicites (hors greedy)
pour ces blocs, en appliquant la `rotation` éventuelle (les modèles en croix
utilisent une rotation Y de 45° avec `rescale`). Les croix sont émises
**double-face** pour rester visibles des deux côtés.

Blocs pris en charge : `oak_stairs`, `oak_slab`, `grass`, `poppy`, `dandelion`.

## 11. Rendu alpha-cutout

- `is_cutout(id)` (feuilles, herbes/fleurs) → le fragment shader `discard` les
  pixels dont l'alpha < 0.5.
- Culling raffiné : une face est cachée si le voisin est le **même bloc** ou un
  **cube opaque** ; elle reste visible devant l'air, l'eau, une croix, ou des
  feuilles d'un autre type (évite les trous).
- Les croix n'étaient pas fusionnables par le greedy meshing → maillage explicite.

## 12. Audio (ce projet)

- Crate `rodio = 0.17` (`src/audio.rs`), sortie via `OutputStream::try_default()`.
- **Best-effort** : sans périphérique audio, toutes les méthodes sont des no-ops.
- Cherche de vrais `.ogg` dans `assets/minecraft/sounds/{step,dig,place}/`
  (préfixe `grass`/`stone`/`wood`/`cloth`), sinon **synthèse** (`SamplesBuffer` :
  bruit blanc à enveloppe décroissante pour pas/casse, tonalité pour la pose).
- Déclencheurs : pas calés sur le déplacement au sol, `dig` à la casse,
  `place` à la pose.
- Sur Linux sans en-têtes ALSA, un shim `third_party/alsa-shim/alsa.pc` +
  `.cargo/config.toml` permet de lier `libasound.so.2` déjà présente.

## 13. Hotbar (rappel)

- Molette : `Inventory::scroll(delta)` (wrap-around 0..8).
- Touches `1`–`9` : `Action::HotbarSlot(i)` → `Inventory::select_slot(i)`.

## 14. Système de collision (spécification implémentée)

- **AABB joueur** (Vanilla) : `Min = (x-0.3, y, z-0.3)`, `Max = (x+0.3, y+1.8, z+0.3)`.
  Constante `EPSILON = 0.0001` pour éviter les erreurs d'arrondi flottant.
- **Résolution par axe, ordre imposé Y → X → Z** (`sweep_axis`) : on décale la boîte
  le long d'un axe et on s'arrête au premier contact (glissement le long des murs,
  montée possible pendant un saut). La composante de vitesse bloquée est annulée.
- **Pas automatique** (`STEP_HEIGHT = 0.6`) : si le joueur est bloqué horizontalement
  et au sol, on teste une surélévation ≤ 0.6 qui libère le déplacement (dalles,
  escaliers) puis on l'applique.
- **Boîtes de collision par type de bloc** (`block_collision_boxes`) :

  | Type | Boîte locale | Propriété |
  |------|--------------|-----------|
  | Plein (terre, pierre…) | `[0,0,0]→[1,1,1]` | opaque, solide |
  | Dalle basse | `[0,0,0]→[1,0.5,1]` | franchissable (step 0.5) |
  | Escalier | base `[0,0,0]→[1,0.5,1]` + marche `[0.5,0.5,0]→[1,1,1]` | montée fluide |
  | Fluides (eau) | aucune | traînée ×0.8 + flottabilité |
  | Végétation (herbe/fleurs) | aucune | traversable |

- **Eau** : traînée horizontale ×0.8, gravité réduite (0.02) + drag 0.8, nage possible
  (saut → vy = 0.20, limite de chute −0.5).

## 15. View-model (bloc en main, 1ère personne)

- Cube texturé affiché en bas à droite, en **espace caméra** (MVP = projection seule).
- Rendu dans une passe dédiée qui **réinitialise la profondeur** (toujours au-dessus).
- Chaque passe (monde / contour / joueur tiers / main) utilise un **buffer uniforme
  dédié** : dans un même command encoder, écrire plusieurs fois le même buffer ne
  fonctionne pas (seul le dernier write compte au submit).

## 16. Teinte biome (textures greyscale)

`oak_leaves`, `grass` et `grass_block_top` sont **grises** dans les resources et
attendent une teinte biome. Le shader applique `block_tint(id, face)` :
- feuilles `(0.55, 1.25, 0.42)`, herbe haute `(0.60, 1.35, 0.45)`,
- dessus du bloc d'herbe `(0.70, 1.40, 0.50)`.

## 17. Minerais & cavernes (ce projet)

- **Cavernes « spaghetti »** : deux bruits 3D ; creusage de la pierre quand
  `n1² + n2² < 0.055` (sous la couche de surface, y > 4).
- **Minerais** (par filons dans la pierre) : charbon, fer, or, redstone, diamant,
  avec distribution par profondeur (y 6..120 selon le minerai).

## 18. Bases de données Minecraft intégrées

Le moteur charge des registres JSON extraits du jeu pour piloter les propriétés
des blocs (et, à terme, items/recettes). Module : `src/minecraft_data.rs`.

### 18.1 Prismarine / minecraft-data (utilisé)
Clone local : `./minecraft_data_json` (https://github.com/PrismarineJS/minecraft-data).

```
git clone --depth 1 https://github.com/PrismarineJS/minecraft-data.git ./minecraft_data_json
```

Fichiers lus (`data/pc/1.20/`) :
- `blocks.json` : 1003 blocs — dureté, résistance, matériau, `transparent`,
  `emitLight`, `states` (orientations, types de dalle…), `drops`.
- `blockCollisionShapes.json` : **hitboxes exactes** — `blocks` (nom → indices
  d'état) + `shapes` (indice → liste de boîtes `[x1,y1,z1,x2,y2,z2]` en 0..1).
- `items.json` (1255 items) et `recipes.json` (2409 recettes) — chargés et exposés.

Usage dans le moteur : `minecraft_data::install_block_boxes(...)` bâtit la table
`block_id → boîtes de collision`, et `physics::block_collision_boxes(id)` la
consulte **en priorité** :
- dalle → la forme basse (`max_y ≤ 0.5`) ;
- escalier → la forme « base pleine + marche » alignée sur notre modèle (+X) ;
- sinon la 1ère forme (bloc plein, croix = vide, eau = vide).

Si `minecraft_data_json` est absent, le moteur retombe sur ses boîtes internes.

### 18.2 Mojang Data Generators (référence)
Les *data generators* officiels produisent les mêmes registres depuis les sources
Mojang :
```
java -cp <server.jar-avec-mappings> net.minecraft.data.Main --reports --server --dev
```
→ `generated/reports/blocks.json`, `generated/data/minecraft/loot_tables/`,
`generated/data/minecraft/worldgen/` (biomes, grottes, minerais, structures).
Nécessite un JAR avec **mappings officiels** (pas le JAR client obfusqué livré par
le launcher) ; Prismarine fournit déjà ces données extraites, c'est pourquoi on
l'utilise directement.

### 18.3 Wiki.vg (référence interne)
Spécifications de référence pour la suite : physique exacte des ticks (fluides,
pistons, feu), format de région Anvil (.mca, NBT), raycasting, protocole réseau
(packets). Voir https://wiki.vg — notre `protocol` provient de
`minecraft_data_json/data/pc/1.20/protocol.json` pour un futur multijoueur.

## 19. Branchement universel sur les IDs officiels (Prismarine)

Le moteur utilise désormais les **IDs officiels de bloc** (index de `blocks.json`,
`0..1002`) comme identifiants internes (`u16`).

### 19.1 Registre de blocs générique (`src/registry.rs`)
Au démarrage (dans `Renderer::new`), pour chacun des 1003 blocs :
1. lecture du **blockstate** `assets/minecraft/blockstates/<bloc>.json` ;
2. choix d'une variante représentative (dalle basse, escalier droit) ;
3. résolution du **modèle** (chaîne `parent`) ;
4. classification :
   - une boîte pleine `[0,0,0]→[16,16,16]` présente → **Cube** (top/side/bottom) ;
   - sinon → **Modèle** (maillage explicite) ;
   - sinon → **cube de secours** ou air.

Résultat type : `1003 blocs : 376 cubes, 572 modèles, 55 air`.

### 19.2 Rendu
- Teinte biome **par sommet** (`GreedyVertex::tint`, localisation 8) : plus besoin
  d'IDs codés en dur dans le shader (herbe/feuilles vertes partout, tous types).
- **Alpha-cutout global** dans le fragment shader (`discard` si alpha < 0.5) :
  feuilles, croix, verre, sans distinction d'ID.
- Culling : une face est cachée si le voisin est le même bloc ou un cube **opaque**
  (`registry::is_opaque`).

### 19.3 Physique
`physics::block_collision_boxes(id)` lit **directement** les hitboxes officielles
(`blockCollisionShapes.json`) : dalle basse, escalier (base+marche), plein, liquide
et végétation sans collision.

### 19.4 Durée de casse (hardness)
Minage à maintien : `temps = hardness * 1.5 s` (min 50 ms), dans
`App::update_mining`. La dureté vient de `minecraft_data::hardness(id)`.
(Ce projet n'ayant pas encore d'outils, le multiplicateur d'outil vaut 1.)

### 19.5 Drops réels (`blockLoot.json`)
`App::give_drops(id)` parcourt les entrées de loot (probabilité + quantité), ignore
les variantes `silkTouch` (pas de toucher soie), et ajoute à l'inventaire les items
qui correspondent à un bloc plaçable. Ex. : `stone` → `cobblestone`,
`grass_block` → `dirt`, `oak_leaves` → `oak_leaves` (50 %).

### 19.6 Crafting 3×3 (`recipes.json`)
- `container::find_recipe(grid)` teste les 2409 recettes : formes **shaped** (avec
  glissement/normalisation **et miroir**, comme `ShapedRecipe.matches`) et
  **shapeless** (multiset), en convertissant ids d'items ↔ ids de blocs.
- Écran de craft : grille 3×3 + résultat. Voir section 20 (portage Vanilla).

## 20. Portage strict des sources Java 1.20.1 (MCP-Reborn)

Sources désobfusquées générées localement (`~/mcp_reborn/src/main/java/net/minecraft/`,
MCP-Reborn, mappings officiels Mojang) et portées en Rust sans comportement inventé.

### 20.1 Fenêtres de conteneur (`container.rs`)
Portage de `InventoryMenu.java` (inventaire joueur, grille 2×2) et `CraftingMenu.java`
(établi, grille 3×3), plus le comportement de clic `PICKUP` de
`AbstractContainerMenu.doClick` et `ResultSlot.onTake`.

- **Coordonnées de slots exactes** (fond GUI 176×166, `gui/container/inventory.png`
  et `crafting_table.png`) :
  - 2×2 : résultat `(154,28)`, grille `(98+j·18, 18+i·18)`, armure `(8, 8+k·18)`
    (slots 39→36), off-hand `(77,62)`, sac `(8+j·18, 84+l·18)`, hotbar `(8+i·18, 142)`.
  - 3×3 : résultat `(124,35)`, grille `(30+j·18, 17+i·18)`, sac/hotbar idem.
- **Clic** (`Container::click`) : gauche = prend/dépose/échange/fusionne ; droite =
  prend la moitié haute (arrondi sup.), dépose un exemplaire, ou **échange** si l'item
  diffère (`cursor.count <= maxStack`). Le résultat se prend sur le **curseur** et
  consomme un exemplaire par case de grille non vide (`ResultSlot.onTake`).
- **Fermeture** : `return_grid` + `return_cursor` rendent les objets au joueur
  (`Container.removed` → `clearContainer`).
- Ouverture : touche `E` → fenêtre 2×2 ; **clic droit sur un établi** → fenêtre 3×3.

### 20.2 Entités d'items au sol (`entity.rs`)
Portage de `ItemEntity.java` :

| Grandeur | Valeur Vanilla |
|----------|----------------|
| Gravité | −0.04 / tick |
| Drag Y | 0.98 |
| Friction au sol | friction_bloc × 0.98 (0.6 par défaut) |
| Rebond au sol | `deltaY × −0.5` |
| `pickupDelay` par défaut | 10 ticks |
| Durée de vie | 6000 ticks (5 min) |
| Hitbox | 0.25 × 0.25 |
| Apparition (`Block.popResource`) | bloc + 0.5 ± 0.25, y − hauteur/2, vélocité ±0.1 (X/Z), +0.2 (Y) |
| Ramassage (`playerTouch`) | AABB joueur gonflée `(1.0, 0.5, 1.0)` ∩ AABB item, `pickupDelay == 0` |

Les drops proviennent de `blockLoot.json` (probabilité + quantité) ; les items sans
bloc plaçable (bâton, pomme…) sont ignorés (le moteur n'a que des blocs).

### 20.3 Rendu des items au sol
`render::build_item_vertices` génère un petit cube texturé (0.25) en **espace monde**
par item, avec rotation Y visuelle (`ItemEntity.getSpin`). Réutilise le pipeline de
chunks texturé via un bind group et un UBO dédiés (`item_ubo`), dessiné juste après
la passe opaque.

### 20.4 Tests
`cargo test` (8 tests) : recettes 2×2/shapeless, clics gauche/droite (demi-stack,
échange, consommation d'ingrédients), et physique/spawn de `ItemEntity`.

## 21. Menus Vanilla (fidélité 1.20.1)

Objectif : reproduire **tous** les écrans hors-jeu à l'identique. Portage strict des
sources Java désobfusquées.

### 21.1 Moteur de layout (`src/gui_layout.rs`)
Portage de `LayoutSettings`, `GridLayout` (+ `RowHelper`, `AbstractChildWrapper`),
`LinearLayout` et `FrameLayout.alignInRectangle`. Les écrans Vanilla positionnent
leurs widgets via ces layouts ; les reproduire garantit des coordonnées identiques à
toutes les résolutions. Tests : `align_in_rectangle`, grid 2 colonnes (padding/align),
spacer multi-colonnes.

### 21.2 TitleScreen (écran d'accueil)
`l = height/4 + 48` ; boutons Singleplayer/Multiplayer/Minecraft Realms 200×20 ;
rangée inférieure à `l + 72 + 12` : bouton image Langue (widgets.png 0,106),
Options… (98×20), Quit Game (98×20), bouton image Accessibilité (gui/accessibility.png).
Logo 256×44 à `y=30`, « Java Edition » 128×14, splash incliné à −20° (texte tiré de
`assets/minecraft/texts/splashes.txt`), « Minecraft 1.20.1 » en bas à gauche et
copyright en bas à droite (`y = height−10`).

> Note assets : le JAR 1.20.1 n'est plus présent (`~/.minecraft` vide) ; les textures
> locales utilisent l'ancien `widgets.png`. Positions/libellés/logique = exacts, mais
> certains texels de widgets seront ceux de `widgets.png` tant qu'on n'aura pas
> ré-extrait les sprites `gui/sprites/**` de 1.20.1.

### 21.3 OptionsScreen (écran Options)
`options_layout` (dans `menu.rs`) reproduit `OptionsScreen.init()` : `GridLayout` à
2 colonnes, `paddingHorizontal(5).paddingBottom(4).alignHorizontallyCenter()`, puis
`FrameLayout.alignInRectangle(grid, 0, height/6−12, width, height, 0.5, 0.0)`.
- Ligne 1 : slider **FOV** (150) + bouton **Online…** (150).
- Spacer de **26** sur 2 colonnes.
- 10 boutons d'écran (150×20) : Skin Customization…, Music & Sounds…, Video Settings…,
  Controls…, Language…, Chat Settings…, Resource Packs…, Accessibility Settings…,
  Telemetry…, Credits & Attribution…
- **Done** (200×20, span 2, padding haut 6).
Titre « Options » centré en `(width/2, 15)`. Test `options_layout_320x240_scale1`
verrouille les coordonnées (FOV `(5,28)`, Online `(165,28)`, Skin `(5,82)`, Done `(60,208)`).

### 21.4 Framework d'options + sous-écrans (`src/options.rs`)
Portage de la liste d'options et du modèle d'options.
- **`OptionsList` / `AbstractSelectionList`** : région `y0=32..y1=height−32`, pas de
  `25` ; ligne `i` en `y0+4−scroll+i*25` ; **big** = 1 widget `310×20` à
  `width/2−155` ; **small** = 2 widgets `150×20` ; scrollbar à `width/2+156` ;
  **Done** (`200×20`) à `(width/2−100, height−27)`.
- **`OptionInstance`** : chaque option a un `Widget` = `Slider{min,max,step,percent}`
  ou `Cycle{labels}` ; libellé `"Caption: valeur"` (`100%`, entier, `Off/On`…).
- `OptionsState` persiste les valeurs (maps `Opt → valeur/index`) ; le modèle est
  **piloté par des specs** (`spec(opt)` = slider/cycle + défaut), donc ajouter une
  option = une ligne dans `spec`/`caption` + l'`Opt`.
- Sous-écrans implémentés (tables Vanilla exactes) : **Music & Sounds**, **Video
  Settings**, **Chat Settings** (17 options), **Accessibility Settings** (21 options,
  pied de page double « Accessibility Guide… » + « Done »), **Mouse Settings**
  (6 options, titre en `y=5` comme Vanilla).
- Navigation : Options → boutons 1 (Sounds), 2 (Video), 5 (Chat), 7 (Accessibility).

### 21.5 Singleplayer — `SelectWorldScreen`
Titre « Select World » en `(width/2, 8)` ; champ de recherche (EditBox 200×20 à
`width/2−100, 22`) ; liste des mondes `y0=48..y1=height−64` (pas `36`) ; boutons :
**Play Selected World** (`width/2−154, height−52, 150×20`), **Create New World**
(`width/2+4, height−52, 150×20`), **Edit** (`width/2−154, height−28, 72×20`),
**Delete** (`width/2−76, …`), **Re-Create** (`width/2+4, …`), **Cancel**
(`width/2+82, …`). Accueil → Singleplayer ouvre cet écran ; Cancel/Échap revient.
(La liste est vide tant qu'il n'y a pas de sauvegardes ; CreateWorld à venir.)

### 21.6 Multiplayer — `JoinMultiplayerScreen`
Titre « Play Multiplayer » en `(width/2, 20)` ; liste `y0=32..y1=height−64` (pas `36`).
Pied de page `GridLayout(1 col)` centré dans `(0, height−64, width, 64)` :
- rangée 1 : `LinearLayout(308,20)` de 3 boutons `100×20` (**Join Server**,
  **Direct Connection**, **Add Server**) ;
- spacer 4 ;
- rangée 2 : `LinearLayout(308,20)` de 4 boutons `74×20` (**Edit**, **Delete**,
  **Refresh**, **Cancel**).
Accueil → Multiplayer ouvre cet écran ; Cancel/Échap revient. Sans serveur
sélectionné, Join/Edit/Delete sont grisés.

### 21.7 Singleplayer fonctionnel (sauvegardes + création + chargement)
- **`src/saves.rs`** : mondes stockés dans `./saves/<slug>/level.json`
  (`name`, `seed`, `game_mode`, `last_played`). `list` / `create` / `write` / `delete`.
- **SelectWorld** liste les mondes (lignes 36 px, filtrage par recherche, sélection
  surlignée). **Play Selected World** charge le monde ; **Delete** le supprime ;
  **Create New World** ouvre l'écran de création.
- **CreateWorldScreen** (simplifié) : nom (EditBox), graine (chiffres), mode de jeu
  (Survie/Créatif/Aventure/Spectateur) ; **Create New World** → `saves::create` +
  démarrage immédiat. Requiert `World::with_seed(seed)` (`src/world/world.rs`).
- **`App::start_world`** : régénère le terrain à la graine, le maille, recrée le
  `AsyncMesher`, place le joueur sur une colonne dégagée, réinitialise l'inventaire
  et passe en jeu.
- **Options appliquées au moteur** (`App::apply_options`, chaque frame) : sensibilité
  souris, distance de rendu, échelle GUI (forcée), plein écran.
- **Persistance des blocs modifiés** : les blocs minés/posés sont enregistrés dans un
  `HashMap<(x,y,z), id>` puis écrits dans `saves/<slug>/blocks.json` à la sortie vers
  le titre ; ils sont réappliqués (avant maillage) au chargement du monde.

### 21.8 Multiplayer fonctionnel (serveurs) + Online
- **`src/servers.rs`** : liste persistée dans `./servers.json` (`name`, `ip`, `pack`).
- Multiplayer liste les serveurs (lignes 36 px, sélection), **Add Server** ouvre
  `EditServerScreen` (nom `width/2−100,66`, adresse `…,106`, cycle *Server Resource
  Packs* à `height/4+72`, Done/Cancel), **Edit** réutilise l'écran pré-rempli,
  **Delete** retire + sauvegarde, **Direct Connection** ouvre
  `DirectJoinServerScreen` (adresse `…,116`, Join/Cancel). Sans réseau, Join reste local.
- **Online…** (Options) : sous-écran `OnlineOptionsScreen` (Realms Notifications,
  Allow Server Listings).

### 21.9 À porter (plan, suite)
Language, Telemetry, Resource Packs, Key Binds ; sauvegarde complète (inventaire,
position) ; Pause, Confirm/Dialog, Credits, divers.

## 22. Modules produits par sous-agents (parallélisation)

Pour accélérer la couverture des menus, des sous-agents ont été lancés en parallèle,
chacun sur un **fichier isolé** (aucun conflit), avec pour consigne : lire le Java,
copier le style de `menu.rs`, n'ajouter qu'une ligne `mod X;` dans `main.rs`, garder
le build vert.

| Module | Écran | Notes |
|---|---|---|
| `src/confirm.rs` | `ConfirmScreen` | boutons 150×20, `boutonY = clamp(msgBottom+20, h/6+96, h−24)`, wrap `w−50` |
| `src/keybinds.rs` | `KeyBindsScreen` | liste `y0=20..h−32` pas 20, ligne 252, change 75×20, reset 50×20, collision rouge, 32 binds |
| `src/language.rs` | `LanguageSelectScreen` | liste pas 18, ligne 270, Force Unicode + Done à `h−38`, scrollbar |
| `src/telemetry.rs` | `TelemetryInfoScreen` | (en cours) |
| `src/credits.rs` | `CreditsAndAttributionScreen` | crédits défilants depuis `texts/credits.json` |
| `src/pause.rs` | `PauseScreen` | menu pause en jeu |
| `src/listentry.rs` | entrées `WorldSelectionList`/`ServerSelectionList` | icône 32×32, nom, infos |

Le **câblage** (états, clics, clavier, scroll) reste dans `main.rs` et est fait par
l'agent principal pour éviter les éditions concurrentes.

## 23. Plan de refactorisation (moins de lignes par fichier)

Objectif : découper `main.rs` (~1500 l.), `menu.rs` (~1100 l.), `options.rs` (~700 l.)
en modules cohérents. Cible proposée :

```
src/
  main.rs            # boucle d'événements + App (état) uniquement
  app/               # impl blocks découpés par thème
    app_menu.rs      #   navigation / états des menus
    app_game.rs      #   gameplay (minage, pose, items, monde)
    app_render.rs    #   setup caméra / options appliquées
  ui/
    menu.rs          # helpers communs (dirt, titres, boutons)
    screens/         #   un fichier par écran (title, options, create_world, …)
    widgets.rs       #   boutons/sliders/edits
  render/            # (déjà découpé) + panorama.rs / items.rs
  world/ data/ …     # inchangés
```

Règle : **un fichier = un écran (ou un thème)**, < 400 lignes visé, et les données
(tables d'options, règles, binds) dans des modules `data/` dédiés.





