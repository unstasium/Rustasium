# Rapport de journée — 13 octobre 2026

Journée complète en autonomie. Objectifs utilisateur : **menus 100 %**, puis priorité
**génération + biomes + blocs + recettes** (mobs secondaires).
**813 tests verts · release OK · ~2 560 FPS (VSync off) · démarrage ~4 s.**

> **Mise à jour (soirée)** : voir `ETAT_2026-10-13_soir.md` — le test du livre de
> recettes était cassé (983/984 mesurés en fin de journée) et les blocs orientés
> n'étaient pas persistés. Corrigés : **987 tests verts, 0 échec**, vie du joueur
> branchée. Les chiffres « 984 verts » de ce document sont antérieurs.

---

## 1. Menus — complétion (audit exhaustif → P0/P1)

| Écran | Livré |
|---|---|
| **Titre** | boutons **Langue** et **Accessibilité** branchés |
| **Pause** | **Statistics** dégrisé |
| **Mort** | **clics souris** (Respawn / Title Screen), **ConfirmScreen** `deathScreen.quit.confirm`, délai **20 ticks**, score si > 0 |
| **Popup** | géométrie **partagée dessin/clic** (bug « OK → Cancel »), titre rouge, `%s` substitués |
| **LAN** | champ port focus/saisie/validation Vanilla, `commands.publish.started` |
| **Mondes** | **EditWorldScreen** (renommer, ouvrir dossier, backup zip), **Re-Create** conforme au Java, **types de monde** (Superflat généré), `level.json` **étendu** (difficulté/cheats/structures/bonus/type/game rules/packs), **chargement non bloquant** (693 ms → 28,5 µs) + écran « Generating world… », seed textuelle (hachage Java) |
| **Options** | titres/captions Vanilla, **volumes**, **VSync**, **Invert Y**, modes vidéo réels, HighContrast grisé, **`options.txt`** (83 options + binds, ordre Vanilla, debounce, `Drop`) et **binds effectifs** (rebind testé W→Z) |
| **Multiplayer** | **ping réel** (thread), statuts, **double-clic**, **LAN multicast**, MOTD, scrollbar |
| **Chat** | **options appliquées** (échelle/largeur/hauteurs/opacités/visibilité/couleurs), **défilement** (molette/PageUp/Down/Home/End), curseur clignotant, `chatDelay` |
| **Conteneurs** | titres Vanilla (x=97/29, 0x404040, « Inventory »), **fourneau complet** (cuisson 200 ticks, carburants, flamme/flèche), shift-clic, **1-9**, jet, tooltips, **coffres (27/54) + hoppers** (transferts 8 ticks, **persistance** `block_entities.json`) |
| **Statistiques** | **19 lignes General** (tri alpha, libellés/format Vanilla), **Items (1254)** / **Mobs (10)** avec icônes et compteurs, scroll |
| **Avancements** | **1 271 JSON**, **5 onglets**, positionnement **exact** (`TreeNodePosition`), cadres/icônes/liaisons, tooltips, défilement, fonds |
| **Livre de recettes** | **déblocage** par ingrédient, craftable/max_crafts, **placement ghost** (alignement exact), **shift-craft**, pagination, onglets, UI complète |

## 2. Génération (priorité n°1)

- **Carvers** : grottes/canyons (1,9-9,4 % d'air souterrain selon la graine).
- **Décorations** : **30 types de features** depuis les JSON du jar — arbres (2 086 troncs /
  8 960 feuilles sur 49 chunks), minerais (plages Y Vanilla), lacs, bambous, cactus, canne,
  champignons géants, glace, végétation.
- **Structures** : **8 types** (pyramide du désert, igloo + laboratoire, épaves 8 palettes,
  ruines océaniques, portails en ruine avec processeurs, trésor enterré, **mineshaft** complet),
  **lecteur NBT** (1 010 `.nbt`), **moteur de placement** (random_spread, concentric_rings,
  réducteurs), **complétude multi-chunks**, **beardifier réel**.
- **Nether (P7)** : dimension complète (stockage séparé + migration), **5 biomes**,
  **`legacy_random_source` cross-validé bit-à-bit avec Java**, carver `nether_cave`,
  9 types de features (glowstone, champignons géants, basaltes, deltas…), lacs de lave,
  bedrock sol **et** toit. **Portails** : cadres 2×3→21×21, activation au **briquet**,
  voyage **÷8 / ×8**, recherche/création du portail d'arrivée, cooldown 300 ticks.
- **Perf** : terrain **3,3 ms/chunk** + décoration **0,8 ms/chunk** (parallèle),
  Nether **5-8 ms/chunk**, démarrage 625 chunks **~2,6 s**.

## 3. Biomes (priorité n°2)

- **Couleurs exactes** : herbe/feuillage depuis les **colormaps réelles**
  (`colormap/grass.png`/`foliage.png`), modificateurs **dark_forest**/**marais** (bruit),
  overrides JSON, groupes Vanilla (herbe, plantes, feuilles, lianes, eau).
- **Teinte par colonne** dans le mesher (entre dans la clé de fusion du greedy) ; l'eau
  prend la couleur de son biome ; +0,8 ms/chunk.
- Ciel/brouillard **par biome** (déjà au point caméra).

## 4. Blocs (priorité n°3)

- **Multipart** (67 blocs) : barrières, murets, vitres, barreaux **connectés**.
- Portes (double porte, fer refusé), trappes, torches sol/murales, échelles, lanternes,
  chaînes, **neige par couches** (fusion), cultures (**tick planifié**), cactus, lits,
  plaques/boutons/leviers.
- **Fluides (P1)** : niveaux 0-15, propagation **eau 5 / lave 30 ticks**, **descente
  prioritaire**, **sources infinies**, **eau+lave → obsidienne/cobblestone/pierre**,
  **surfaces à hauteur variable** (moyennage aux coins), **nage/flottabilité** —
  *validé visuellement : le joueur flotte en rivière*.
- **Block entities (P3)** : fourneau, **coffres** (54 slots double), **hoppers**
  (transferts 8 ticks), persistance `block_entities.json`, ouverture au clic droit,
  contenu qui tombe à la casse.
- **Redstone (P6)** : noyau pur complet (poudre 0-15, torches + anti-spam, répéteurs,
  comparateurs, levier/bouton/plaque, lampe, **pistons** (collant, limite 12, non poussables),
  observateurs) **intégré** : tick 20 Hz, notifications pose/casse, leviers/boutons,
  plaques de pression.

## 5. Recettes & butin (priorité n°4)

- **1 174 recettes** réelles (590 façonnées, 232 sans forme, 70 fonte, 24 grillage,
  9 fumage, 9 feu de camp, 201 taille de pierre, 9 forge, 16 trim, 14 spéciales) +
  **99 tags** (n'importe quelle bûche → planches…).
- API de correspondance complète + **index inverse** (490 items) pour le livre.
- **Livre de recettes** (voir §1) : déblocage, ghost, shift-craft.
- **Tables de butin** : **1 091 JSON** extraits du jar, parseur (pools/rolls
  uniformes/binomiaux, alternatives/séquences/groupes, tags, tables imbriquées,
  conditions `random_chance`/`block_state_property`/`location_check`/`table_bonus`,
  `set_count`) ; **coffres des structures remplis au premier tirage** (pyramide,
  épaves ×3 tables, mineshaft, igloo, ruines océaniques, portail en ruine via NBT,
  trésor enterré) avec **persistance** de la table en attente ; **drops complétés**
  (portes/trappes, **neige 1-8 selon `layers`**, lits via `facing`, herbe → graines
  12,5 %, canne/cactus/bambou/champignons/racines, verre/liane → rien sans cisailles,
  fidèle).

## 6. Mesures (release)

| Métrique | Valeur |
|---|---|
| FPS (VSync off, 625 chunks, 75 dessinés) | **~2 576** |
| FPS (VSync on) | 144 (plafond écran) |
| Démarrage (625 chunks générés + maillés) | **~4 s** (dont worldgen ~2,6 s) |
| RSS | **~806 Mo** (optimisé, voir ci-dessous) |
| Tests | **837 verts, 0 échec** |

**Optimisation RAM livrée** : libération des **meshes CPU après l'upload GPU**
(281 Mo libérés, compteur `released=281MB`, `cpuverts=0`) + **indices u16**
(1 207/1 207 buffers, 22,3 Mo de GPU économisés) → **RSS 1 011 → 806 Mo (−205 Mo)**,
FPS neutre, démarrage identique. Reste ~70 Mo dans l'arène de l'allocateur glibc
(piste : jemalloc/mimalloc).

## 7. Reste à faire

1. **Fins de lot** : alambic, pistons mobiles (animation), villages (jigsaw), stronghold,
   End (génération), coffre du donjon (`monster_room`), wagonnet de mineshaft.
2. **HUD** : cœurs/faim réels (la vie joueur existe côté mobs), barre d'XP, armure, air.
3. **Divers** : `biomeBlendRadius` 5×5, chargement de dimension en tâche de fond,
   persistance des statistiques, recettes spéciales (feux d'artifice, teintures),
   allocateur (jemalloc/mimalloc) pour récupérer ~70 Mo d'arène glibc.

---

# Soirée — vague de 7 agents (gamemodes, items, ticks, Brigadier, audio, End, packaging)

**984 tests, 0 échec** · release OK · `cargo check` 0 warning.

## Modes de jeu (`GameMode`)
`enum GameMode { Survival, Creative, Adventure, Spectator }` + helpers (`can_break`/`can_place`/
`can_interact`/`has_collision`/`can_fly`/`is_invulnerable`/`targetable`/`block_reach`).
- **Créatif** : casse instantanée sans drops, pose sans consommation, portée 5,0, **vol**
  (double-tap saut ; saut = monter, accroupi = descendre, vitesses Vanilla 10,89 b/s,
  21,78 en sprint), **invulnérable**, **E → inventaire créatif**.
- **Aventure** : **ni casse ni pose**, interactions conservées (portes, leviers, coffres,
  fourneaux, briquet), contour affiché.
- **Spectateur** : **noclip** (aucune collision), vol permanent, **aucune interaction**,
  pas de ramassage, **mobs qui l'ignorent**, immortel.
- **`/gamemode`** : 4 valeurs + **alias `s/c/a/sp`**, suggestions, message Vanilla, persistance.
- **`doMobSpawning`** (défaut **false** selon la demande, écart documenté) : aucun spawn +
  **purge des mobs existants** ; `true` les réactive.

## Items & inventaire créatif
- **1 255 items** : nom affiché (`item.minecraft.*`), **icône** (100 % résolues : 582 PNG
  d'items + icônes de blocs + alias + repli), **taille de pile Vanilla** (64/16/1), bloc posable.
- **Icônes réelles partout** (inventaire, hotbar, conteneurs, livre, fantômes, tooltips) ;
  **items au sol** en quad plat à l'icône d'item ; **ramassage en vraie identité d'item**
  (charbon/diamant/graines).
- **Inventaire créatif** : 12 onglets, **1 254 items atteignables**, recherche, défilement
  (molette + barre), **Destroy Item**, clic → pile complète sur le curseur, shift-clic →
  inventaire, onglet inventaire survie (41 slots).

## Ticks unifiés (`src/world/tick.rs`)
File unique (échéance → **priorité** → insertion, dédup), **neighbor updates** dédupliqués et
bornés, **random ticks Vanilla par section 16³** avec **`randomTickSpeed`** (mesuré : 3×24 = 72
tirages/tick sur un chunk cultivé), phases dans l'ordre Vanilla (planifiés → voisins → random →
fluides → redstone), **`World::tick()`** renvoyant l'union des chunks à re-mailler. Les cultures
passent au vrai random tick ; la **redstone vit dans le `World`** (file unique).

## Brigadier (parser/suggestions/formatage)
Nombres **bornés** (messages Vanilla + curseur reculé), **resource locations** validées,
suggestions **en place du token**, **tags `#minecraft:…`**, alias gamemode, coordonnées `~`/`^`,
**cycle Tab Vanilla** ; composants JSON : **styles + héritage `Style.applyTo`**, **clickEvent**
(5 actions), **hoverEvent** (texte/item/entité), `translatable` avec arguments, `score`/
`selector`/`keybind`, **legacy `§` aller-retour**.

## Audio spatialisé
Atténuation **16 blocs** Vanilla, **panoramique** (yaw), pitch ±10 %, **71 `SoundType`** + mapping
bloc → type (pas/casse/pose), sons d'eau/lave (filtre sous-marin), **musique aléatoire** avec
silences Vanilla (jeu/menu) et volume `soundCategory_music` ; **câblé** : auditeur aux yeux,
musique jeu/menu, pas/casse/pose/interaction spatialisés.

## Dimension End
`Dimension::End` (min_y 0, hauteur 256, pas de skylight, `legacy_random_source`), **île centrale**
(end_stone y≈12-61, rayon ~100), **îles extérieures** (5 biomes), **10 piliers d'obsidienne
cross-validés Java**, chorus, **podium de sortie + `end_portal`**, voyage de retour, stockage
`dimensions/end/`. 5,0 ms/chunk.

## Packaging & auto-update
`scripts/package/package.sh` → **ZIP portable 57,9 Mio** (moteur + launcher + UI + scripts +
assets, `--minimal` 13,7 Mo), vérifié (CRC + `cmp` + SHA-256). **`update.rs`** : manifeste
`latest.json` (semver + SHA-256), application **atomique** testée de bout en bout (ZIP servi en
HTTP → appliqué en 5,9 s). **107 tests launcher**, clippy 0 warning.

## Reste
End : `end_city` (jigsaw) et le **portail de stronghold** (Overworld → End) ; dragon/cristaux ;
alambic ; pistons mobiles animés ; villages ; toasts d'avancements ; particules ; F3 complet ;
**modèle/skin joueur** ; perf Low-Spec (< 500 Mo) ; le brouillard à 32 chunks est un peu dense.

## Notes techniques (rappel)
- **Cross-validations Java** tout au long : Xoroshiro/Perlin/splines (bit-à-bit), biomes
  (7 593 entrées ligne à ligne), aquifères (IEEE-754), `legacy_random_source` du Nether,
  hachage de seed (`String.hashCode`), positions d'avancements.
- **Données extraites du client.jar** : `worldgen/**` (844 fichiers), `advancements/**`
  (1 271), `structures/*.nbt` (1 010), tags de biomes (69).
- **Build vert à chaque étape** ; aucun `unsafe`, aucun `#[allow(dead_code)]` ajouté.
