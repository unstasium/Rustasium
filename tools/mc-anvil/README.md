# mc-anvil — compatibilité des mondes Minecraft Java 1.20.1

Crate autonome (aucune dépendance au moteur de rendu) pour **ouvrir, vérifier,
réécrire et patcher sans perte** un monde Java 1.20.1.

Objectif : garantir qu'un monde produit par le client Rust s'ouvre dans
Minecraft Java, et inversement, y compris pour le contenu que le moteur ne
comprend pas encore (block entities inconnues, entités de mods, datapacks,
tags NBT exotiques).

## Principe : patcher, jamais reconstruire

- On lit l'arbre NBT **original**.
- On décode uniquement ce dont on a besoin (palettes, sections, blocs).
- À l'écriture, on repart de l'arbre original et on ne modifie que les champs
  concernés.
- Tout ce qui n'est pas compris est réécrit tel quel.
- Le monde source n'est **jamais** modifié : `patch` et `roundtrip` travaillent
  sur une copie.

## Modules

| Module | Rôle |
|---|---|
| `nbt` | Lecture/écriture NBT complète, ordre des compounds et type des listes préservés, gzip (level.dat/playerdata/data) et zlib (régions). |
| `region` | Régions Anvil `.mca` : en-tête, offsets, timestamps, compression, `.mcc` en lecture, reconstruction à l'écriture. |
| `chunk` | Sections, palettes `Name` + `Properties`, décodage/encodage des indices bit-packés, block entities, ticks, lumière, `Status`. |
| `world` | `info`, `verify`, `roundtrip`, `patch`, `block`, comptage entités/POI/playerdata. |

## CLI

```bash
# Fiche du monde (level.dat, dimensions, régions, taille)
cargo run -p mc-anvil -- info test_worlds/Minecraft_Rust

# Audit : chunks, statuts, sections, palettes, lumière, ticks, BE, entités, POI
cargo run -p mc-anvil -- verify test_worlds/Minecraft_Rust

# Aller-retour NBT : copie + ré-encodage de TOUS les NBT + comparaison
cargo run -p mc-anvil -- roundtrip test_worlds/Minecraft_Rust /tmp/rt

# Lire un bloc
cargo run -p mc-anvil -- block test_worlds/Minecraft_Rust -132 67 -34

# Patcher UN bloc dans une copie
cargo run -p mc-anvil -- patch test_worlds/Minecraft_Rust /tmp/patched \
    -132 67 -34 minecraft:glass

# Résumé d'un chunk
cargo run -p mc-anvil -- chunk test_worlds/Minecraft_Rust -9 -3

# Validation par le serveur Vanilla 1.20.1 (jar officiel requis)
tools/mc-anvil/validate_server.sh test_worlds/Minecraft_Rust \
    mcp_reborn/projects/mcp/build/mcp/downloadServer/server.jar \
    -132 67 -34 minecraft:glowstone
```

## Validation effectuée (20/10/2026)

Corpus : `test_worlds/Minecraft_Rust` (monde vanilla 1.20.1, `DataVersion`
3465, seed `2283676330622849061`), 18 Mo, 2 806 chunks.

- `verify` : **2 806 chunks**, 958 `full`, 67 344 sections, palette max 54,
  215 block entities, 215 entités, 8 POI, 15 194 ticks blocs + 4 337 ticks
  fluides, **0 erreur**.
- `roundtrip` : **2 922 chunks NBT identiques** (blocs + entités + POI) et
  7 fichiers NBT (level.dat, playerdata, data) identiques, en ~1,5 s.
- `patch` : `(-132, 67, -34)` `minecraft:glowstone` → `minecraft:glass`.
- **Validation serveur Vanilla 1.20.1** (jar officiel, Java 17) :
  - le monde ré-encodé s'ouvre, `Done (3.3s)`, aucune erreur de chunk ;
  - `execute if block -132 67 -34 minecraft:glass` → `GLASS_OK` ;
  - le monde non patché conserve bien `minecraft:glowstone`.

## M1 — import lecture seule (fait)

Intégration moteur : le crate est branché dans le moteur (`Cargo.toml` :
`mc-anvil = { path = "tools/mc-anvil" }`) comme source Anvil **lecture seule** :

- `world::java::JavaWorld` ouvre `level.dat`, met les régions en cache et ne
  renvoie que les chunks `Status = minecraft:full` ;
- `world::java_state::state_from_anvil` convertit les palettes
  `Name`/`Properties` en états internes (repli air / propriétés filtrées /
  état par défaut) ;
- `World::java_world` branche le chargement dans `get_or_create_chunk` et
  `generate_missing_chunks` ; les chunks absents ou partiels sont générés par
  le worldgen, **sans décoration** pour ne pas écrire dans les chunks importés ;
- `saves::list_in` détecte `level.dat` (`WorldFormat::Java`, suffixe `[Java]`)
  et `load_java_overworld` importe position, mode, difficulté, gamerules,
  graine et lumière ;
- aucune écriture : `save_world`, `rename`, `delete` et `write_in` refusent un
  monde Java ; `mc-anvil` n'écrit lui-même que sur copie.

```bash
# Ouvrir un monde Java en lecture seule, hors de ./saves
MC_OPEN_WORLD=/chemin/du/monde cargo run --release

# Ou le lier sous saves/ pour qu'il apparaisse dans la liste avec [Java]
ln -s /chemin/du/monde saves/MonMonde
```

Validation : smoke test `MC_OPEN_WORLD=test_worlds/Minecraft_Rust` → **958
chunks Java + 723 chunks de bordure générés**, joueur à
`(-124.4, 130.0, -32.5)` en coordonnées moteur, aucun panic. Tests unitaires :
`world::java::*`, `saves::list_detects_java_world`,
`app::session::load_java_overworld_blocking`.

Non importé en M1 : entités, block entities, playerdata complète (inventaire,
XP, effets), biomes, heightmaps, ticks planifiés, POI, datapacks. Détail dans
`docs/COMPATIBILITE_2026-10-20.md`.

## Export multi-blocs + joueur (M3)

En plus de `patch` (un bloc), la bibliothèque expose :

```rust
let edits = vec![BlockEdit {
    x: -132, y: 67, z: -34,
    name: "minecraft:glass".into(),
    properties: vec![],
    region: "region".into(), // Nether : "DIM-1/region", End : "DIM1/region"
}];
world.export_with_edits_and_player("/tmp/export", &edits, Some(&PlayerEdit {
    uuid: None,
    pos: [-120.0, 70.0, -30.0],
    rotation: [180.0, 5.0],
    health: Some(18.0),
    food: Some(15),
    saturation: Some(3.0),
    exhaustion: Some(1.0),
    xp_level: None, xp_progress: None, xp_total: None,
    selected_slot: None,
    inventory: None,
    dimension: Some("minecraft:overworld".into()),
}))?;
```

La source n'est jamais modifiée : tout est écrit dans la copie. `PlayerEdit`
réécrit `level.dat Data.Player` et `playerdata/<uuid>.dat` (Pos, Rotation,
Health, food, saturation, exhaustion, XP et `Inventory` si fourni). Un
`PlayerItem` avec `raw` réutilise le NBT d'origine (enchantements/nom/lore).

Les block entities se réécrivent avec `BlockEntityEdit` (compound NBT complet,
`id`/`x`/`y`/`z` inclus), par position ; les entrées inconnues du chunk sont
conservées :

```rust
world.export_with_state(out, &edits, Some(&player), &[BlockEntityEdit {
    x, y, z, region: "region".into(), nbt,
}])?;
```

Un bloc cassé peut aussi retirer son block entity via `BlockEntityRemove`
(retrait par position, appliqué **avant** les éditions) :

```rust
use mc_anvil::world::{BlockEntityEdit, BlockEntityRemove};

world.export_full_state_with_be_removals(
    out,
    &edits,
    Some(&player),
    &block_entities,
    &[BlockEntityRemove { x, y, z, region: "region".into() }],
    &entities,
    &entity_removals,
)?;

// En place (backup déjà créé par l'appelant) :
world.apply_full_state_in_place_with_be_removals(
    &edits, Some(&player), &block_entities, &block_entity_removals,
    &entities, &entity_removals,
)?;
```

Toutes les régions sont validées et préparées en mémoire avant la première
écriture : une position/chunk invalide annule l’opération complète. Seules les
entrées ciblées sont supprimées ; les autres BE, les autres tags et les autres
chunks restent identiques. `patch_block_entities_with_removals` est aussi
exposée directement pour les tests et les outils.

### Chunks générés et `level.dat` (sauvegarde complète)

`NewChunk` écrit un chunk **entier** (généré/exploré, absent de la source) et
crée la région si elle n'existe pas :

```rust
use mc_anvil::level_edit::LevelEdit;
use mc_anvil::world::NewChunk;

world.export_full_state_with_chunks(
    out,
    &edits, Some(&player), &block_entities, &be_removals,
    &entities, &entity_removals,
    &[NewChunk { x: 40, z: 40, region: "region".into(), nbt: chunk_nbt }],
    Some(&level_edit),
)?;

// En place (backup + session.lock gérés par l'appelant) :
world.apply_full_state_with_chunks(
    &edits, Some(&player), &block_entities, &be_removals,
    &entities, &entity_removals, &new_chunks, Some(&level_edit),
)?;

// Ou directement :
mc_anvil::world::patch_new_chunks(&world_dir, &new_chunks)?;
mc_anvil::world::patch_level_edit(&world_dir, &level_edit)?;
```

`NewChunk` refuse d'écraser un chunk existant `Status = minecraft:full`
(sécurité : la source reste la vérité) ; un chunk absent ou partiel est
remplacé, les autres chunks de la région restent intacts. `DataVersion` 3465 et
`xPos`/`zPos` internes sont validés avant toute écriture.

`LevelEdit` (`Time`, `DayTime`, météo et durées, `GameRules`, spawn,
difficulté, `LastPlayed`) patche uniquement les champs fournis et conserve tous
les champs inconnus de `level.dat` (voir `level_edit.rs`).

Les entités (régions `entities/`) se mettent à jour par UUID avec
`EntityEdit`/`EntityRemove` via `export_full_state` ou
`apply_full_state_in_place` : remplacement par UUID, ajout si absente,
suppression explicite. Un mob qui change de chunk doit fournir un `EntityEdit`
(nouveau chunk) **et** un `EntityRemove` (ancien chunk).

Pour une sauvegarde **en place** (monde de `./saves`), `apply_edits_in_place`
réécrit uniquement les régions touchées et `level.dat`/`playerdata`
atomiquement :

```rust
// Un backup zip DOIT être créé avant (responsabilité de l'appelant).
world.apply_state_in_place(&edits, Some(&player), &[])?;
```

### Sauvegarde en place transactionnelle

`apply_full_state_in_place*` est **fail-safe au niveau fichier** :

1. **Pré-validation** — toutes les régions cibles sont ouvertes/lues, tous les
   NBT (blocs, block entities, entités, `level.dat`, `playerdata`) sont parsés,
   et le contenu final de chaque fichier est calculé en mémoire. Seules les
   régions réellement touchées sont chargées, puis encodées une par une. Une
   position/chunk/région invalide, un `DataVersion` incohérent ou un NBT
   illisible annule l'opération **sans aucune écriture sur les cibles**.
2. **Staging** — chaque fichier final est écrit dans un sibling
   `<fichier>.mc-anvil.tmp`. Un échec de staging supprime les temporaires ; les
   fichiers cibles n'ont pas bougé.
3. **Commit** — pour chaque fichier : copie de l'original en
   `<fichier>.mc-anvil.bak`, puis `rename(tmp → cible)` atomique. L'ordre est
   déterministe (régions, `level.dat`, `playerdata`).
4. **Rollback** — si une copie/renommage échoue, tous les fichiers déjà
   remplacés sont restaurés dans l'ordre inverse depuis leur `.bak` (ou
   supprimés s'ils n'existaient pas), puis les `.tmp`/`.bak` restants sont
   nettoyés. L'erreur retournée mentionne un rollback incomplet si un original
   n'a pas pu être restauré (le `.bak` est alors conservé).
5. **Succès** — les `.bak` sont supprimés.

Garantie : atomicité multi-fichiers **best-effort** (pas d'atomicité du système
de fichiers au-delà d'un renommage). Une coupure de courant/process **entre
deux renommages** peut laisser un monde mixte (certains fichiers neufs, d'autres
anciens) ; les `.mc-anvil.bak` permettent alors une récupération manuelle, et le
backup zip créé par l'appelant reste l'ultime filet de sécurité. Les répertoires
ne sont pas `fsync`és.

## Limites assumées (v0.1)

- Pas d'écriture de chunks externes `.mcc` (> 255 secteurs) : erreur explicite.
- Pas de recalcul des heightmaps : `patch` les invalide (`Heightmaps` retiré),
  Java les recalcule au chargement.
- Pas de recalcul de lumière : `patch` met `isLightOn = 0`, Java recalcule.
- Les entités et block entities sont **préservées** par le crate ; leur
  décodage runtime est fait côté moteur (`world::java_*`).
- `patch` ne gère que l'Overworld et les blocs sans propriétés.
- Pas de migration `DataVersion` : 1.20.1 uniquement pour l'instant ; l'import
  moteur lit la `DataVersion` mais ne la contrôle pas encore.
- `export_with_edits*` n'écrit **jamais** la source ; `apply_edits_in_place`
  la modifie (l'appelant doit créer un backup avant). L'écriture en place est
  transactionnelle au mieux par fichier ; un crash entre deux renommages reste
  possible (voir « Sauvegarde en place transactionnelle »).

## Prochaines étapes

1. **Fait (M1)** : `mc-anvil` branché dans le moteur comme `ChunkSource` en
   lecture seule (chunks, états, lumière, métadonnées `level.dat`).
2. **Fait (M2/M3 v2)** : entités, block entities, playerdata et inventaire côté
   moteur ; export et sauvegarde en place avec backup.
3. Passer le stockage interne en sections 16³ alignées Anvil (biomes,
   heightmaps, lumière, ticks).
4. Reste : biomes/heightmaps runtime, ticks simulés, XP/effets, stats/POI,
   équipement/drops/nouveaux mobs, UI complète, parité features M4.
5. Politique de versions (`DataVersion` contrôlée, refus propre hors 1.20.1,
   puis migration).
6. UI d'import/export des mondes Java.
