# Releases multi-plateformes

| Format | Commande locale | Où |
|---|---|---|
| **Portable ZIP Linux/macOS** | `./scripts/package/package.sh --skip-build --no-sounds --no-mojang-assets` (sans `--skip-build` : recompile moteur + lanceur) | `dist/minecraft_rs-portable-<v>-<os>-<arch>.zip` |
| **Debian/Ubuntu `.deb`** | `./scripts/package/build_deb.sh --no-mojang-assets` | `dist/minecraft-rust_<v>_<arch>.deb` |
| **Flatpak** | `./scripts/package/build_flatpak.sh --no-mojang-assets` | `dist/io.github.unstasium.MinecraftRust.flatpak` |
| **AppImage Linux** | `./scripts/package/build_appimage.sh --no-mojang-assets` | `dist/minecraft_rs-<v>-linux-<arch>.AppImage` |
| **Windows ZIP + `.exe`** | `powershell -File scripts/package/package_windows.ps1 -NoMojangAssets` | `dist/minecraft_rs-portable-<v>-windows-<arch>.zip` |
| **macOS `.app` + `.dmg`** | `./scripts/package/build_macos.sh --no-mojang-assets [--target <triple>]` (sur macOS) | `dist/minecraft_rs-<v>-macos-<arch>.dmg` |
| **Tout Linux** | `./scripts/package/release_all.sh --no-mojang-assets [--no-appimage]` | ZIP + `.deb` (+ Flatpak/AppImage si les outils sont là) |
| **Tout, via GitHub** | tag `v*` (ex. `v0.1.1`) → workflow `Release` | GitHub Release (ZIP, deb, AppImage, Flatpak et 2 DMG optionnels, Windows) |

Toutes les commandes se lancent depuis la racine du dépôt. `--version <v>`
surcharge la version lue dans `Cargo.toml` (version courante : `0.1.1`) ; le
préfixe `v` est accepté. `--skip-build` réutilise les binaires `release`
existants sans recompiler : le lanceur n'est alors pas reconstruit (le
workspace `launcher/` est en `0.1.3`). Les ZIP portable et `.deb` embarquent
aussi `mcrs-java` (outil d'import/export Anvil, compilé depuis le workspace
séparé `tools/mcrs-java`). Les artefacts réellement présents dans `dist/` sont
les seuls vérifiables : à l'écriture de ces lignes, `dist/` contient le ZIP
portable `0.1.0` (56,5 Mio) et les `.deb` `0.1.0`/`0.1.1`. **Les tailles
varient à chaque build** (et nettement avec le strip des binaires du `.deb`,
voir `docs/DEB_RELEASE.md`) : relevez la taille et le SHA-256 affichés par les
scripts au moment de la publication plutôt que ceux de ce document.

L'exclusion des assets Mojang est le **défaut** de tous les scripts ;
`--no-mojang-assets` / `-NoMojangAssets` est conservé explicitement dans les
commandes de publication, et `--with-mojang-assets` / `-WithMojangAssets` est
l'opt-in réservé au développement local.

> Les textures, modèles, sons, langues et autres
> ressources du client Minecraft ne sont **pas redistribuables** : elles
> appartiennent à Mojang/Microsoft et ne sont couvertes par aucune licence du
> projet. Les paquets publiés doivent donc être construits avec
> `--no-mojang-assets` (`-NoMojangAssets` sous Windows) : le ZIP/`.deb`/
> AppImage/Flatpak/DMG ne contient alors aucun asset Mojang et le moteur les
> extrait du `.minecraft` de l'utilisateur (ou via `scripts/fetch_assets.py`).
> `assets/` n'est **plus suivi par git** (voir `.gitignore`) ; les anciens
> commits en contiennent encore, une réécriture d'historique serait nécessaire
> pour les purger. L'icône `packaging/minecraft-rust.png` reste versionnée :
> c'est un fichier original du projet, pas un asset Mojang.

## CI (`release.yml`)

`.github/workflows/release.yml` se déclenche sur un tag `v*` ou manuellement
(`Actions → Release → Run workflow`) :

- **Checkout CI** : `assets/` est gitignoré et donc **absent**. Les jobs
  clonent `PrismarineJS/minecraft-data` dans `minecraft_data_json/` puis
  construisent les paquets avec `--no-mojang-assets` ; aucun `cp -a assets`
  n'est exécuté sur le checkout (le dossier `assets/` vide est créé dans
  l'étape de packaging). Les jobs ne doivent jamais empaqueter d'assets Mojang.
- **Linux** : ZIP portable + `.deb` (tous deux avec `--no-mojang-assets`) ;
  tentative **AppImage** avec `continue-on-error: true` et
  `--no-mojang-assets` (appimagetool est téléchargé, la CI installe
  `squashfs-tools`). Un échec AppImage n'empêche pas la release des autres
  formats. Une étape finale vérifie qu'aucun paquet Linux (ZIP, `.deb`,
  AppImage) ne contient de fichier sous `assets/`.
- **Flatpak** : bundle `io.github.unstasium.MinecraftRust` (runtime
  `org.freedesktop.Platform//24.08`) construit avec `--no-mojang-assets` ;
  job `continue-on-error` car le téléchargement des runtimes Flatpak est
  volumineux.
- **Windows** : ZIP contenant `minecraft_rs.exe`, `launcher*.exe`, `run.bat`,
  construit avec `-NoMojangAssets` ; le script vérifie aussi l'archive et
  échoue si un asset Mojang y a été ajouté.
- **macOS** : deux DMG (`aarch64-apple-darwin` et `x86_64-apple-darwin`),
  construits sur `macos-14` (cross-compilation x86_64) avec
  `--no-mojang-assets` ; job `continue-on-error` (runners macOS pas toujours
  disponibles), hors du gate de publication.
- **Release** : publication uniquement pour un tag `v*`, et seulement si
  Linux **et** Windows réussissent ; Flatpak et macOS sont non bloquants
  (`continue-on-error`), AppImage déjà optionnelle côté job Linux.

`.github/workflows/ci.yml` lance `cargo check -p minecraft_rs` et
`cargo test -p mc-anvil` (la suite moteur complète n'est pas exécutée en CI),
puis valide la syntaxe des scripts (`bash -n`), le YAML des
workflows/manifeste et lance ShellCheck (informatif). Sur un push `main`, un
job **AppImage** optionnel (`continue-on-error`) construit un vrai bundle avec
`scripts/package/build_appimage.sh --no-mojang-assets`.

## Prérequis de build

- Rust stable.
- Linux : `libasound2-dev libx11-dev libxi-dev libxcursor-dev libxrandr-dev
  libxinerama-dev libwayland-dev libxkbcommon-dev`, `zip`, `unzip`,
  `dpkg-deb`.
- AppImage : `squashfs-tools` (`mksquashfs`) et `curl` ou `wget` ;
  `appimagetool` est téléchargé automatiquement dans
  `${XDG_CACHE_HOME:-~/.cache}/mcrs-tools` s'il n'est pas dans `PATH`. Il est
  aussi possible de le fournir avec `--tool /chemin/appimagetool`.
- Flatpak : `flatpak`, `flatpak-builder`, runtimes Flathub `24.08`
  (`flatpak install flathub org.freedesktop.Platform//24.08 org.freedesktop.Sdk//24.08`).
- macOS : Xcode Command Line Tools (`sips`, `iconutil`, `hdiutil`, `codesign`).
- Windows : PowerShell 5.1+, Git for Windows (pour cloner les données).

## Données et assets

- `minecraft_data_json/` et `assets/` sont **nécessaires au runtime**. Les
  scripts n'embarquent que les données réellement lues :
  `data/pc/1.20`, `vanilla`, `worldgen`, `loot_tables`, `advancements`
  (~11 Mo). Le dépôt Prismarine complet (~436 Mo, toutes les versions
  Java/Bedrock) n'est **pas** copié. Sur le `.deb`, les binaires sont en plus
  **strippés** (`strip --strip-unneeded`) par `build_deb.sh` : les
  222,4 Mio de binaires du build 0.1.1 deviennent 60,6 Mio (détails et mesures
  dans `docs/DEB_RELEASE.md`). Les tailles finales sont affichées par les
  scripts à chaque construction.
- Les **sons Vanilla (529 Mo)** sont exclus par défaut : avec le mode
  publication (`--no-mojang-assets`, défaut) aucun asset Mojang n'est embarqué ;
  en développement local avec `--with-mojang-assets`, `--no-sounds` les exclut
  du ZIP portable et les autres formats les excluent toujours. Ils sont
  extraits du `.minecraft` de l'utilisateur au lancement. `build_deb.sh
  --with-mojang-assets --with-sounds` est disponible pour le développement
  local mais produit un paquet très lourd, non publiable.
- En CI, `minecraft_data_json` est cloné depuis
  `PrismarineJS/minecraft-data` ; le dossier `vanilla/` (recettes extraites du
  client.jar) et les données `worldgen/` ajoutées localement n'y sont pas
  toujours, donc le moteur utilise ses registres de secours. Les scripts
  affichent un avertissement mais ne bloquent pas.
- **Les assets Mojang ne sont pas redistribuables.** Ils ne sont **plus suivis
  par git** (`/assets/` est dans `.gitignore`) et ne doivent jamais entrer dans
  un paquet : les releases utilisent `--no-mojang-assets`
  (`scripts/package/package.sh`, `build_deb.sh`, `build_appimage.sh`,
  `build_flatpak.sh`, `build_macos.sh`, `release_all.sh`) ou
  `-NoMojangAssets` (Windows), et c'est le **défaut** de tous ces scripts.
  Les scripts créent alors un dossier `assets/` vide ; au lancement le moteur
  extrait les ressources de l'installation Minecraft 1.20.1 de l'utilisateur
  (JAR + index d'assets) ou de `scripts/fetch_assets.py`, ou génère ses
  textures de secours. Seuls le code, les données Prismarine et les assets de
  secours générés sont alors embarqués. L'état de développement local (assets
  présents sur disque) n'autorise aucune redistribution : `--with-mojang-assets`
  est un opt-in explicite, réservé aux tests locaux.

## Comportement des paquets installés

`/opt` (`.deb`), `/app` (Flatpak), le point de montage AppImage et
`/Applications` (macOS) sont **en lecture seule**. Au premier lancement — et
après une mise à jour du paquet — le wrapper :

1. crée `${XDG_DATA_HOME:-~/.local/share}/minecraft-rust` (ou
   `~/Library/Application Support/minecraft-rust` sur macOS) ;
2. **fusionne** `assets/` et `minecraft_data_json/` dans ce dossier
   (`cp -R`, jamais de suppression) ;
3. écrit un marqueur `.mcrs-bundle-version` pour ne recopier que lorsque la
   version change ;
4. se place dans ce dossier (les `saves/`, `backups/` et `options.txt` y vivent)
   puis lance le moteur.

Les sauvegardes et réglages existants ne sont jamais supprimés par une mise à
jour du paquet. Lorsque le paquet publié contient un `assets/` vide
(`--no-mojang-assets`), la fusion ne crée qu'un dossier vide : au premier
lancement, le moteur lit le JAR/index de l'installation Minecraft de
l'utilisateur (ou `scripts/fetch_assets.py`) et génère des textures de secours
si aucune ressource n'est disponible.

## AppImage en détail

```bash
# Build complet de publication (compile le moteur + le launcher, sans assets Mojang)
./scripts/package/build_appimage.sh --no-mojang-assets

# Réutilise target/release et launcher/target/release
./scripts/package/build_appimage.sh --skip-build --no-mojang-assets

# Prépare seulement l'AppDir (inspection, sans appimagetool)
./scripts/package/build_appimage.sh --skip-build --stage-only \
  --no-mojang-assets --stage-dir /tmp/mcrs-appdir
```

L'AppImage contient `AppRun`, `minecraft-rust.desktop`, `minecraft-rust.png`,
`usr/bin/{minecraft_rs,launcher-ui,minecraft-rust}` et
`usr/share/minecraft-rust/{assets,minecraft_data_json}`. Avec le mode
publication, `assets/` est vide et le moteur extrait les ressources du
`.minecraft` de l'utilisateur au premier lancement. `AppRun` applique la
fusion XDG décrite ci-dessus. Le fichier `.desktop` peut être installé par
l'intégration bureau de l'AppImage (`Exec=minecraft-rust`).

Limites AppImage : pas de signature AppImage ni de mise à jour intégrée ;
`appimagetool` est une dépendance de build (téléchargement réseau) ; l'AppImage
n'est pas construite si `mksquashfs` est absent. `release_all.sh` tente
l'AppImage mais n'échoue pas si elle ne peut pas être produite ; utilisez
`build_appimage.sh` directement pour un échec strict.

## Limites actuelles

- Pas encore d'**installeur `.exe`** (NSIS/MSI) : le ZIP Windows contient
  l'exécutable et `run.bat`.
- Pas de paquet **ARM Linux** dans le workflow (les scripts `.deb`/AppImage
  gèrent `arm64`/`armhf`/`aarch64` s'ils sont lancés sur la machine
  correspondante ; seuls x86_64 et aarch64 sont acceptés par l'AppImage).
- Pas de signature de code Windows/macOS (SmartScreen/Gatekeeper), pas de
  notarisation macOS. Le script macOS applique seulement une signature
  ad-hoc.
- Pas de signature cryptographique des artefacts (SHA-256 affiché par chaque
  script ; à reporter dans `latest.json` pour l'auto-update).
- Windows et macOS ne peuvent pas être testés dans l'environnement Linux de
  développement : leurs scripts sont fournis et validés syntaxiquement autant
  que possible, mais doivent être exécutés sur les runners/OS cibles.
- Le dernier portable ZIP présent localement dans `dist/` est le `0.1.0`
  (56,5 Mio, `assets/` vide) ; les `.deb` `0.1.0` et `0.1.1` y sont aussi.
  Aucune taille de ce document ne fait foi : relevez celles affichées par les
  scripts à la construction.
- L'auto-update du launcher passe par le workflow séparé
  `.github/workflows/launcher-release.yml` (tag `launcher-v*`) qui publie
  `mcrs-launcher-<v>-linux-x86_64.zip` et `latest.json` ; il n'est pas branché
  sur le workflow `Release` du moteur.
- **L'auto-update ne couvre pas les installations système** : sur un `.deb`,
  `/opt/minecraft-rust` appartient à root et `launcher update apply` refuse la
  mise à jour avant tout téléchargement (mise à jour par `apt`/`dpkg` ; détail
  dans `docs/DEB_RELEASE.md`). Il ne vaut que pour les ZIP portables placés
  dans un dossier utilisateur inscriptible.
