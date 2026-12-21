# Roadmap « Singleplayer complet » — Vanilla 1.20.1

Document de pilotage : phases, dépendances, propriété des fichiers et état d'avancement.
Objectif : parité fonctionnelle avec le mode solo de Minecraft 1.20.1, en gardant
la fidélité aux données officielles (assets, `minecraft_data_json`, `client.jar`).

## Principe directeur

Les **états de blocs** (`BlockState`) sont la clé de voûte : orientations
(escaliers, bûches), niveaux d'eau/lave, puissance redstone, connexions de
barrières, orientation des coffres/fourneaux. Tout le reste en dépend.

Les données nécessaires sont **déjà disponibles** :

| Besoin | Source |
|---|---|
| États + propriétés (`states`, `minStateId`, `maxStateId`, `defaultState`) | `minecraft_data_json/blocks.json` (Prismarine) |
| Boîtes de collision **par état** | `minecraft_data_json/blockCollisionShapes.json` |
| Modèles orientés (variantes) | `minecraft_data_json/models.json` |
| Bruits, densités, biomes, features, structures | `client.jar` officiel → `data/minecraft/worldgen/**` |

## Phases

| Phase | Contenu | Dépend de | État |
|---|---|---|---|
| **P0a** | Registre d'états, stockage chunk, sauvegardes (`states.json` + migration) | — | ✅ |
| **P0b** | Mesher : variantes de modèles par état ; collisions/raycast/outline par état ; pose orientée | P0a | ✅ |
| **P1** | Fluides : niveaux eau/lave, propagation 5/30 ticks, sources infinies, nage | P0a | ✅ (surfaces à hauteur variable, nage, waterlogging) |
| **P2a** | Moteur de densité Vanilla (Xoroshiro, Perlin, splines, NoiseRouter) | — | ✅ (bit-à-bit Java) |
| **P2b** | `NoiseChunk` (4×8×4), aquifères, filons, remplissage, biomes multi-noise | P2a | ✅ |
| **P2c** | Règles de surface (matériaux par biome), spawn sur terre, génération parallèle | P2b | ✅ |
| **P2d** | Carvers (grottes/canyons) + décorations (arbres, minerais, végétation) | P2c | ✅ |
| **P2e** | Structures (pyramide, igloo, épaves, ruines, portails, trésor, mineshaft, villages/jigsaw, stronghold, forteresse, monument, manoir, cité de l'End) | P2d | ✅ |
| **P3** | Block entities : coffres, fourneaux/fumoirs, hoppers, alambics, stations, etc. | P0a | ✅ |
| **P4** | Commandes Brigadier + console (Tab, historique, composants colorés) | — | ✅ |
| **P5a** | Framework entités + physique + IA (4 goals) + spawn/despawn + 6 modèles de mobs | P0a, P4 | ✅ |
| **P5b** | IA avancée & pathfinding A\*, mobs agressifs complets, dégâts joueur | P5a | ✅ |
| **P5c** | Reproduction/élevage, caps affinés, bébés | P5b | ✅ |
| **P6** | Redstone : propagation 0-15, poudre/torche/levier/bouton/répéteur/comparateur, pistons/observateurs | P0a, P1 | ✅ (pistons mobiles/animés inclus) |
| **P7** | Dimensions Nether/End, portails, ratio 1:8, sauvegardes multi-dimensions | P2 | ✅ |
| **P8** | Système de mods Rust natif (API, chargement, launcher) | — | ⏳ (non commencé) |

## Règles de conduite des chantiers

- **Un seul écrivain par fichier** à un instant donné ; les modules sont
  cloisonnés (`world/block/**`, `world/gen/**`, `command/**`, `entity/**`,
  `redstone/**`) et les interfaces sont figées avant de paralléliser.
- **Le build reste vert** à chaque étape : `cargo check`,
  `nice -n 19 ionice -c 3 cargo test --bin minecraft_rs --profile test -j 2 -- --test-threads=4`
  (commande basse priorité ; `cargo test -p mc-anvil` pour le crate Anvil),
  `cargo build --release`.
- **Fidélité avant tout** : les valeurs et structures viennent des sources
  décompilées (`~/mcp_reborn`) et des données officielles ; tout écart est
  documenté dans le code (et non « inventé »).
- **Preuves** : chaque agent fournit des tests (unitaires + bout-en-bout) et
  des chiffres mesurés (pas d'estimation). Les compteurs de tests ne sont plus
  figés ici : voir `README.md` et `CHANGELOG.md`.

## Launcher (état décembre 2026)

Le launcher est un workspace Cargo autonome (`launcher/`, version `0.1.3`).
Il gère désormais :

- **Multi-instances façon Prism/MultiMC** : création, renommage, duplication,
  suppression, groupes, notes, import Prism/MultiMC, `.minecraft` ou ZIP,
  export ZIP portable sans credentials (CLI et interface) ;
- **Loaders Java** : Fabric, Quilt, Forge et NeoForge (version stable ou
  exacte), avec progression d'installation ;
- **Mods et packs** : recherche Modrinth/CurseForge, versions compatibles,
  dépendances, mises à jour suivies, gestion des mods, packs de ressources et
  shaders locaux ;
- réglages (mémoire, résolution, JVM, dossier de jeu), comptes hors ligne +
  Microsoft, console live, JRE automatique, sauvegardes, installation et
  vérification des fichiers, mise à jour via `latest.json`
  (`launcher-release.yml`).

Les mods installés par le launcher sont des **jars Java** chargés par le loader
de l'instance. Le dossier `mods/` du moteur n'est pas un loader Java : les
**mods Rust natifs** restent la phase P8 (non implémentée).

## Phase P8 — Système de mods Rust natif (futur)

- **API de mods** dans le moteur : traits Rust stables (`on_init`, `on_tick`,
  `register_block`, `register_item`, `register_recipe`, événements), chargement
  depuis `mods/` (plugins dynamiques `libloading` ou mods compilés-in), version
  d'API + manifeste (`mod.toml` : id, version, api_version, dépendances).
- Le moteur appliquerait les registres au démarrage (blocs/items/recettes/
  entités) ; cette couche native n'est pas encore commencée et reste
  indépendante des loaders Java du launcher.
- Objectif : permettre de porter des mods Java en Rust sans loader ni JVM.

## Blocs interactifs et outils (état décembre 2026)

Couvert et testé dans le moteur (détails dans `CHANGELOG.md`,
`[Unreleased] / Gameplay`) :

- **Chaudrons** : bouteilles d'eau/vides et seaux d'eau, de lave et de neige
  poudreuse (niveaux 1-3, sons dédiés, `GameEvent.FLUID_*`, potion d'eau),
  remplissage par la pluie, sortie analogique pour comparateur, nettoyage des
  bannières (dernier motif) et du cuir teinté (`BANNER` / `DYED_ITEM`).
- **Composteurs** : dépôt d'objets compostables, maturation 7 → 8 en 20 ticks,
  récolte du bone meal, sons/particules, alimentation par un hopper au-dessus.
- **Seaux et bouteille dans le monde** : prélèvement/pose de sources d'eau et
  de lave, neige poudreuse, waterlogging, évaporation de l'eau dans le Nether,
  bouteille de verre remplie en potion d'eau sans assécher la source.
- **Interactions de blocs** : portillons, blocs de note (25 notes, instrument,
  têtes posées), cloches (coup correct selon attache/face), pots de fleurs
  (pose/retrait, azaléas), buissons à baies et lianes lumineuses, ancres de
  réapparition (charges 0..4, explosion hors du Nether, point de
  réapparition), répéteurs/comparateurs (cycle délai/mode, sortie rafraîchie),
  ruches/nids (miel/cisailles, fumée du feu de camp, `honey_level` et sortie
  analogique), distributeurs/goutteurs (bouteille, cisailles, cirage cuivre,
  ancre, neige poudreuse, briquet, potions/XP, potion d'eau → boue),
  briquet/charge de feu (TNT, feu de camp, bougies, feu au sol), gâteau et
  bougies, ragoût suspect.
- **Dégâts de gel** : 1,0 toutes les 40 ticks une fois entièrement gelé
  (140 ticks de froid), règle `freezeDamage`, armure en cuir, réduction par
  armure/Protection, type de dégâts `Freeze`.
- **Réapparition** : `respawn_player` utilise `spawn_pos` (lit, ancre du
  Nether, `/setworldspawn`).
- **Outils et minage** : paliers Vanilla (`wooden` à `netherite`), tags
  `mineable/*` et niveau requis pour le butin (`held_correct_tool` /
  `requiresCorrectToolForDrops`), vitesses de minage par tier et effets,
  `hardness == 0` instantané, durabilité (`item_max_damage` : cisailles 238,
  briquet 64, etc.), usure à la casse/attaque, réparation et enchantements.

Limites connues documentées dans le code : les distributeurs/goutteurs n'ont
pas d'écran d'inventaire ouvrable et certains comportements spécifiques
retombent sur l'éjection par défaut (`src/world/block_entity/dispenser.rs`) ;
le reste du chantier de parité est suivi dans `CHANGELOG.md` (`À venir`) et
`docs/ROADMAP_2026-10-27.md`.

## Notes de fidélité (décisions actées)

- **Worldgen** : port du NoiseRouter réel (Xoroshiro128++ + hachage MD5 des
  seeds) → terrain **identique au Vanilla** pour la même seed. Cross-validation
  par programme Java autonome pour les primitives (aléa, bruit, splines).
- **Outils et minage** : les outils et leurs tiers sont simulés (voir section
  précédente) ; le minage à la main reste régi par `requiresCorrectToolForDrops`
  (pierre 7,5 s à la main, terre 0,75 s, herbe 0,9 s, instantané si
  `hardness == 0`).
- **Physique** : vitesses terminales mesurées 4,3172 / 5,6123 / 1,2952 m/s
  (marche/sprint/sneak), inertie `0.546` au sol / `0.91` en l'air.
- **Sauvegardes** : les anciens `blocks.json` (ids de blocs) restent lisibles et
  sont convertis en états par défaut ; l'écriture passe à `states.json` (format 2).
