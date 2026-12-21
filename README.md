# Rustasium

> **Disclaimer:** *Rustasium is an independent open-source project and is **not**
> affiliated with, endorsed by, or associated with Mojang Studios or Microsoft.
> "Minecraft" is a trademark of Mojang Synergies AB. This repository does not
> contain any proprietary game assets; users must provide their own legally
> obtained copy of Minecraft Java Edition 1.20.1.*

**Rustasium** is a Rust client for Minecraft **Java Edition 1.20.1**, focused on
**lossless import/export of real Java worlds** and a playable single-player
experience.

**Rustasium** est un client Minecraft écrit en Rust pour **Java Edition 1.20.1**,
centré sur l'**import/export sans perte de vrais mondes Java** et une expérience
solo jouable.

> Status / État : import/export Anvil, entités, block entities, playerdata,
> UI Java, HUD, effets, parité terrain/features en cours. Version courante :
> `0.2.3` (`Cargo.toml` racine) ; lanceur : workspace séparé `0.1.3`.
> Tests moteur (basse priorité) :
> `nice -n 19 ionice -c 3 cargo test --bin minecraft_rs --profile test -j 2 -- --test-threads=4` ;
> `mc-anvil` : `53` tests (`cargo test -p mc-anvil`).

## Features / Fonctionnalités

- **Java worlds / Mondes Java**
  - Read-only Anvil import (`level.dat`, regions, entities, block entities,
    playerdata, biomes, heightmaps, scheduled ticks).
  - In-place save for worlds under `./saves/` with a mandatory zip backup,
    `session.lock`, atomic region writes; export copy for external worlds.
  - `DataVersion == 3465` enforced; `level.dat_old` fallback; no silent
    worldgen fallback on import errors.
  - Unknown NBT is preserved (patch, never rebuild).
  - Import a world folder **or a `.zip`**.
- **Entities** : mobs/items with UUIDs, equipment drops, passengers, new mobs,
  position/rotation/age/health round-trip.
- **Player** : health, hunger, inventory (armor/off-hand slots), hotbar slot,
  XP and status effects.
- **UI** : Java import/export screens, statistics and advancements from
  `playerdata`, XP bar, active effects.
- **English / French UI** : Vanilla `en_us` and `fr_fr` language files, selected
  in **Language…** or with `/lang en_us|fr_fr`.
- **Worldgen** : Java-like noise/surface/carving and features; decorated chunk
  diagnostics against a real Java chunk.
- **Contenu** : strongholds, nether fortresses, monuments, mansions, end cities;
  enchanting/brewing/stonecutter/smithing/anvil; villagers/trades/POI; boss
  mechanics; boats/minecarts/fishing; async chunk streaming.
- **Gameplay 1.20.1 récent** : chaudrons (bouteilles/seaux, nettoyage
  bannières/cuir), composteurs (+ hopper), seaux/bouteilles dans le monde
  (waterlogging, évaporation Nether, neige poudreuse), portillons, blocs de
  note, cloches, pots de fleurs, baies/lianes, ancres de réapparition,
  répéteurs/comparateurs, ruches/nids, distributeurs/goutteurs (bouteille,
  cisailles, cirage cuivre, ancre, neige poudreuse, briquet, potions/XP,
  boue), dégâts de gel, réapparition au point de spawn ; outils avec paliers
  et durabilité (cisailles : 238).

## Build / Compilation

```bash
cargo build --release
cargo run --release

# Lanceur (workspace autonome, séparé du moteur)
cd launcher && cargo build --release --bin launcher --bin launcher-ui
```

Optional / optionnel :
- `MC_OPEN_WORLD=/path/to/java/world cargo run --release` opens a world
  directly (lecture seule hors `./saves` ; export dans `backups/`).
- `MC_OPEN_SAVE=<nom>` ouvre une sauvegarde native (voir `run_game.sh`).
- Tests moteur (faible priorité, profil `test`) :
  `nice -n 19 ionice -c 3 cargo test --bin minecraft_rs --profile test -j 2 -- --test-threads=4`
- Tests `mc-anvil` : `cargo test -p mc-anvil` (53 tests).
- Diagnostics de performance ignorés : même commande moteur avec
  `-- --ignored --test-threads=4`.

## Java import/export / Import-export Java

- **CLI dédiée** : `tools/mcrs-java` (workspace autonome) —
  `cd tools/mcrs-java && cargo build --release -p mcrs-java`, puis
  `mcrs-java info|import|export …` (voir `tools/mcrs-java/README.md`).
  Le launcher expose aussi `launcher java info|import|export`, qui délègue à
  `mcrs-java` (résolu par `--mcrs-java`, `MCRS_JAVA_BIN` ou à côté du binaire).
- L'interface en jeu reste **1:1 Vanilla** : pas de boutons d'import/export
  spécifiques au moteur. `mcrs-java import` copie un monde (dossier ou `.zip`)
  dans `./saves/<Nom>` sans jamais modifier la source (`session.lock` ignoré,
  destination unique, refus des liens symboliques et chemins invalides).
- Un monde Java 1.20.1 listé sous `./saves/` est sauvegardé en place à la
  fermeture (backup ZIP obligatoire dans `backups/`, `session.lock`, écritures
  atomiques des régions) ; un monde externe ouvert via `MC_OPEN_WORLD` n'est
  jamais modifié et ses modifications sont exportées dans
  `backups/<nom>_rustexport/` (une dimension custom est export-only).
- `DataVersion 3465` est exigé ; `level.dat_old` sert de repli ; aucun repli
  worldgen silencieux en cas d'erreur d'import ; le NBT inconnu est préservé
  (patch, jamais reconstruction).
- `mcrs-java export` est une copie filesystem du monde sur disque (elle
  n'inclut pas d'état en mémoire d'un jeu en cours) ; voir ses limites dans
  `tools/mcrs-java/README.md`.

## Releases / Paquets

| Format | Commande |
|---|---|
| ZIP portable (Linux/macOS) | `./scripts/package/package.sh --skip-build --no-sounds --no-mojang-assets` (sans `--skip-build` : recompile moteur + lanceur) |
| `.deb` Debian/Ubuntu | `./scripts/package/build_deb.sh --no-mojang-assets` |
| Flatpak | `./scripts/package/build_flatpak.sh --no-mojang-assets` |
| AppImage Linux | `./scripts/package/build_appimage.sh --no-mojang-assets` |
| Windows ZIP + `.exe` | `scripts/package/package_windows.ps1 -NoMojangAssets` |
| macOS `.app` + `.dmg` | `./scripts/package/build_macos.sh --no-mojang-assets` |
| Tout Linux | `./scripts/package/release_all.sh --no-mojang-assets` |
| CI (tag `v*`) | `.github/workflows/release.yml` (ZIP, deb, AppImage, Flatpak, Windows, 2 DMG) |

Commande de paquet portable vérifiée localement (16/12/2026) :
`./scripts/package/package.sh --skip-build --no-sounds --no-mojang-assets`
→ `dist/minecraft_rs-portable-0.1.1-linux-x86_64.zip` (≈ 63,4 Mio, `assets/`
vide, binaires `minecraft_rs`, `launcher` et `launcher-ui` vérifiés octet à
octet). `--skip-build` réutilise les binaires `release` existants sans
recompiler : le lanceur n'est donc pas reconstruit par cette commande (les
binaires `launcher`/`launcher-ui` du paquet local proviennent d'un build
antérieur, tandis que `launcher/` est en `0.1.3`) ; reconstruire le lanceur
avant une release (`cd launcher && cargo build --release --bin launcher --bin launcher-ui`)
ou lancer `package.sh` sans `--skip-build`.

Détails et prérequis : `docs/RELEASES.md`. **Les paquets ne contiennent aucun
asset Mojang** : l'exclusion est le **défaut** de tous les scripts, et les
commandes de publication passent explicitement `--no-mojang-assets`
(`-NoMojangAssets` sous Windows). Les ressources sont extraites du `.minecraft`
de l'utilisateur (ou de son JAR 1.20.1 + index d'assets) au lancement ; un
`assets/` vide est créé dans le paquet pour rester valide. Les paquets
`.deb`/Flatpak/AppImage copient leurs données (et le dossier `assets/`, vide en
publication) dans `$XDG_DATA_HOME/minecraft-rust` (dossier inscriptible) au
premier lancement.

Pour le développement local, récupérer les assets une fois avec
`python3 scripts/fetch_assets.py` (et `scripts/fetch_sounds.py` pour les sons),
ou les extraire d'une installation Minecraft 1.20.1 possédée. Pour construire
un paquet de test **avec** ces assets locaux, l'opt-in explicite
`--with-mojang-assets` (`-WithMojangAssets` sous Windows) est requis : ne
jamais publier un tel paquet. `assets/` est **ignoré par git** : les anciens
commits en contiennent encore (une réécriture d'historique serait nécessaire
pour les purger), mais aucun nouveau commit ne les suit. La CI part donc d'un
checkout sans `assets/` et clone `minecraft_data_json/` avant l'empaquetage.

## Documentation

- `docs/COMPATIBILITE_2026-10-20.md` — compatibility status and roadmap
  (document daté).
- `docs/CONFORMITE_2026-10-21.md` — full compatibility matrix (document daté).
- `docs/ROADMAP_SINGLEPLAYER.md` — roadmap, état des phases et parité.
- `docs/PACKAGING.md` — packaging et auto-update du launcher.
- `docs/ETAT_2026-10-27.md` — snapshot historique (mises à jour en fin de
  document).
- `docs/JOURNAL_SESSION_2026-10-21.md` — session log (P0 fixes, modules,
  measurements).
- `tools/mc-anvil/README.md` — Anvil/NBT crate and CLI.
- `tools/mcrs-java/README.md` — CLI d'import/export des mondes Java.
- `docs/RELEASES.md` — formats de paquets et workflow de release.
- `docs/DEB_RELEASE.md` — notes détaillées `.deb`.
- `docs/GITHUB_PRIVE.md` — publish this repository privately.

## Crates / Crates

- `minecraft_rs` (root) — client, worldgen, rendering, UI.
- `tools/mc-anvil` — NBT/Anvil reader-writer, patch/export/in-place APIs.
- `mcp_reborn/` — Java 1.20.1 reference sources (gitignored, local).
- `minecraft_data_json/` — Prismarine data (gitignored, local).
- `assets/` — textures, sons, langues (assets Vanilla extraits localement,
  **ignorés par git** : voir `scripts/fetch_assets.py`).

## Notes

- `test_worlds/`, `mcp_reborn/`, `minecraft_data_json/`, `target/`, `backups/`
  and the whole `assets/` tree (Mojang assets) are gitignored.
- Java 1.20.1 only for now (`DataVersion 3465`); other versions are refused
  explicitly.
- Linux packages (`.deb`, Flatpak, AppImage), a Windows ZIP and a macOS DMG
  are produced by the scripts above; the Windows/macOS paths are not testable
  in this Linux environment.

## Licence / License

No license file is present yet. / Aucun fichier de licence n'est encore présent.

**Assets Mojang.** Les textures, modèles, blockstates, langues, textes, shaders,
polices, particules, atlas et sons extraits de Minecraft 1.20.1 sont la
propriété de Mojang/Microsoft et **ne sont pas couverts** par la licence du
projet. Ils ne sont ni versionnés ni redistribués : chaque utilisateur doit les
obtenir via `scripts/fetch_assets.py` ou depuis sa propre installation de
Minecraft 1.20.1 (JAR client + index d'assets). L'icône du projet
(`packaging/minecraft-rust.png`) est notre propre fichier et reste versionnée.
