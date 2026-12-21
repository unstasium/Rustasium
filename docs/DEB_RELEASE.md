# Release `.deb` Debian/Ubuntu

Le paquet `.deb` est produit par `scripts/package/build_deb.sh` (pas par
`cargo-deb`). Ce document décrit le contenu, le comportement du wrapper, la
limite de l'auto-update et la procédure de vérification.

## 1. Build

```bash
# Depuis la racine du dépôt
sudo apt-get install -y \
  libasound2-dev libx11-dev libxi-dev libxcursor-dev \
  libxrandr-dev libxinerama-dev libwayland-dev libxkbcommon-dev

# Publication : aucun asset Mojang (défaut, explicite pour la revue)
./scripts/package/build_deb.sh --no-mojang-assets
# → dist/minecraft-rust_<version>_<arch>.deb

# Réutiliser des binaires déjà compilés (moteur + launcher + mcrs-java)
./scripts/package/build_deb.sh --skip-build --no-mojang-assets

# Forcer une version / un dossier de sortie
./scripts/package/build_deb.sh --version 0.2.0 --out /tmp/mcrs-deb --no-mojang-assets

# Développement local uniquement : inclure assets/ (opt-in explicite)
./scripts/package/build_deb.sh --with-mojang-assets

# Inclure aussi les sons Vanilla (529 Mo) : paquet très lourd, déconseillé
# et réservé au développement local
./scripts/package/build_deb.sh --with-mojang-assets --with-sounds
```

Le script compile `minecraft_rs`, `launcher`/`launcher-ui` **et `mcrs-java`**
(`cd tools/mcrs-java && cargo build --release -p mcrs-java`, workspace séparé),
**strippe** les binaires (`strip --strip-unneeded` ; binutils est donc requis),
assemble le paquet, puis le vérifie : lisible, wrapper et
`minecraft_data_json/data/pc/1.20/blocks.json` présents, `mcrs-java` présent,
aucun asset Mojang, permissions 0755/0644, `.desktop` validé par
`desktop-file-validate` quand l'outil existe. Avec `--no-mojang-assets`
(défaut), `assets/` est créé vide et contrôlé vide : aucun asset Mojang n'entre
dans le `.deb`. Le checkout CI ne contient pas `assets/`, ce qui ne bloque donc
pas la construction.

Aucun profil Cargo n'est modifié pour le strip : les workspaces gardent leurs
paramètres actuels et c'est le script qui allège les binaires au moment de les
installer dans le paquet.

## 2. Contenu du paquet

```
/usr/bin/minecraft-rust                  wrapper du moteur
/usr/bin/mcrs-launcher                   interface du launcher
/usr/bin/mcrs-launcher-cli               launcher en ligne de commande
/usr/bin/mcrs-java                       import/export de mondes Anvil
/opt/minecraft-rust/minecraft_rs        moteur (strippé)
/opt/minecraft-rust/launcher            launcher CLI (strippé)
/opt/minecraft-rust/launcher-ui         launcher graphique (strippé)
/opt/minecraft-rust/mcrs-java           outil Anvil (strippé)
/opt/minecraft-rust/assets/             vide par défaut (aucun asset Mojang) ;
                                         avec --with-mojang-assets : textures,
                                         modèles, langues (sans sons)
/opt/minecraft-rust/minecraft_data_json/ data/pc/1.20, vanilla, worldgen,
                                          loot_tables, advancements
/opt/minecraft-rust/scripts/fetch_assets.py  aide au téléchargement des assets
/usr/share/applications/minecraft-rust.desktop
/usr/share/icons/hicolor/256x256/apps/minecraft-rust.png
/usr/share/doc/minecraft-rust/README.md
/usr/share/doc/minecraft-rust/copyright          licence MIT + mentions
/usr/share/doc/minecraft-rust/changelog.Debian.gz  généré depuis CHANGELOG.md
```

Le dossier `assets/` vide est intentionnel : les wrappers restent valides et le
moteur extrait les ressources du `.minecraft` de l'utilisateur (JAR 1.20.1 +
index d'assets) ou génère ses textures de secours au premier lancement. Pour un
utilisateur sans `~/.minecraft`, le script
`/opt/minecraft-rust/scripts/fetch_assets.py` permet de remplir
`~/.local/share/minecraft-rust/assets/` depuis l'index officiel (le script est
installé exécutable ; `python3 /opt/minecraft-rust/scripts/fetch_assets.py`
fonctionne aussi).

Les données Prismarine sont volontairement limitées aux dossiers lus par le
moteur : le dépôt `minecraft-data` complet (~436 Mo, toutes les versions
Java/Bedrock) n'est pas embarqué (environ 11 Mo de données utiles).

### Tailles (mesures sur le build 0.1.1, x86_64)

| binaire | avant strip | après `strip --strip-unneeded` |
| --- | --- | --- |
| `minecraft_rs` | 176,2 Mio | 26,5 Mio |
| `launcher-ui` | 32,8 Mio | 24,2 Mio |
| `launcher` | 12,7 Mio | 9,3 Mio |
| `mcrs-java` | 725 Kio | 559 Kio |
| **total binaires** | **222,4 Mio** | **60,6 Mio** |

Le `.deb` 0.1.1 **non strippé** (et sans `mcrs-java`) mesure 43,3 Mio pour
272,7 Mio installés (`Installed-Size: 279232`, 184 Mio pour le seul
`minecraft_rs`). Avec le strip appliqué par le script, comptez **environ
20 Mo compressés / 112 Mio installés** : la taille exacte est affichée par le
script à chaque construction (`Taille : … MiB`), reportez celle-ci plutôt que
les chiffres de ce document.

## 3. Wrapper et dossier de données

`/opt` appartient à root et n'est pas inscriptible par l'utilisateur. Au
lancement, `/usr/bin/minecraft-rust` :

1. calcule `DATA="${XDG_DATA_HOME:-$HOME/.local/share}/minecraft-rust"` ;
2. si `assets/` ou `minecraft_data_json/` manque, ou si
   `DATA/.mcrs-bundle-version` diffère de la version du paquet, **fusionne**
   les deux dossiers avec `cp -R` (aucune suppression) ;
3. écrit le marqueur de version ;
4. `cd "$DATA"` puis exécute `/opt/minecraft-rust/minecraft_rs "$@"`.

Conséquences :

- `saves/`, `backups/` et `options.txt` sont créés dans
  `~/.local/share/minecraft-rust` (ou `$XDG_DATA_HOME/minecraft-rust`) ;
- une mise à jour du `.deb` rafraîchit les assets/données sans effacer les
  mondes ni les fichiers ajoutés par l'utilisateur ;
- les sons extraits du `.minecraft` de l'utilisateur sont conservés dans ce
  dossier ;
- le launcher (`mcrs-launcher`) utilise `dirs::data_dir()/mcrs-launcher` et
  n'est pas affecté par ce wrapper.

## 4. `mcrs-java` dans le paquet

`mcrs-java` est l'outil d'import/export des mondes Minecraft Java 1.20.1
(Anvil, DataVersion 3465) : il est installé en
`/opt/minecraft-rust/mcrs-java`, avec un wrapper `/usr/bin/mcrs-java` :

```bash
mcrs-java info <monde>                       # résumé d'un monde
mcrs-java import <archive.zip|dossier> [--saves <dossier>]
mcrs-java export <monde> <destination.zip>
```

La sous-commande `launcher java …` du launcher CLI le résout automatiquement :
`--mcrs-java <chemin>`, puis la variable `MCRS_JAVA_BIN`, puis **à côté du
binaire du launcher**. Comme `launcher` est installé dans
`/opt/minecraft-rust/` et que `mcrs-java` l'y est aussi, aucune variable
d'environnement n'est nécessaire.

## 5. Installation et vérifications

```bash
sudo dpkg -i dist/minecraft-rust_<version>_amd64.deb
sudo apt-get install -f          # si des dépendances manquent
minecraft-rust                   # moteur
mcrs-launcher                    # interface du launcher
mcrs-launcher-cli                # launcher en ligne de commande
mcrs-java                        # import/export Anvil
```

Vérifier le paquet avant installation :

```bash
dpkg-deb --info dist/minecraft-rust_<version>_amd64.deb
dpkg-deb -c   dist/minecraft-rust_<version>_amd64.deb | less
dpkg-deb -f   dist/minecraft-rust_<version>_amd64.deb Depends

# Publication : vérifier qu'aucun asset Mojang n'est présent
! dpkg-deb -c dist/minecraft-rust_<version>_amd64.deb |
    grep -E 'opt/minecraft-rust/assets/.+'
```

Ces contrôles (et ceux des permissions, de `mcrs-java`, du `.desktop`) sont
aussi exécutés automatiquement par `build_deb.sh` à la fin du build.

Vérifier les dépendances dynamiques du moteur (les wrappers sont des scripts
`/bin/sh` : `ldd` ne s'applique pas à eux) :

```bash
ldd /opt/minecraft-rust/minecraft_rs
ldd /opt/minecraft-rust/launcher-ui
```

Test « installation propre » (sans dépôt de dev) :

1. supprimer/renommer `~/.local/share/minecraft-rust` ;
2. lancer `minecraft-rust` et vérifier que `minecraft_data_json/` est recopié
   et que `assets/` est créé (vide pour un paquet `--no-mojang-assets`) ;
3. ouvrir un monde Java importé (`mcrs-java import …`) et tester `/lang fr_fr`
   ainsi que la sauvegarde en place avec backup ZIP dans `backups/` (hors
   `./saves/`, l'export se fait dans `backups/<nom>_rustexport/`) ;
4. désinstaller : `sudo dpkg -r minecraft-rust` (les données utilisateur dans
   `~/.local/share/minecraft-rust` sont conservées).

## 6. Dépendances

Le champ `Depends` couvre l'audio, X11/Wayland, xkbcommon, Vulkan et le repli
OpenGL :

```
libasound2 | libasound2t64, libx11-6, libxi6, libxcursor1, libxrandr2,
libxinerama1, libwayland-client0, libxkbcommon0, libvulkan1, libgl1, libegl1
```

- `libasound2 | libasound2t64` : le nom `libasound2` a été renommé
  `libasound2t64` sur Ubuntu ≥ 24.10 et Debian trixie (transition 64-bit
  `time_t`) ; l'alternative couvre les deux.
- `libgl1, libegl1` sont nécessaires au rendu (repli OpenGL de wgpu) : ils
  sont en `Depends`.
- `mesa-vulkan-drivers` reste en `Recommends` : le moteur a besoin d'un *pilote*
  Vulkan (Mesa, ou le pilote propriétaire NVIDIA/AMD), que le gestionnaire de
  paquets installe d'ordinaire avec le bureau. `libvulkan1` (le *loader*) est
  lui en `Depends`. Sur une machine sans aucun ICD Vulkan, installer
  `mesa-vulkan-drivers` (ou le pilote du constructeur).

Adapter ces listes si le pilote/la distribution change.

## 7. Limites

- **L'auto-update du launcher ne fonctionne pas sur ce paquet.** Il remplace
  les fichiers « au dossier de l'exécutable », or `/opt/minecraft-rust`
  appartient à root. `launcher update apply` **refuse proprement** avant tout
  téléchargement avec un message renvoyant vers le gestionnaire de paquets
  (vérification par fichier sonde, voir
  `launcher/crates/launcher-core/src/update.rs`
  (``ensure_install_dir_writable``)). La mise à jour d'une installation `.deb`
  se fait donc par `sudo apt install ./minecraft-rust_<version>_<arch>.deb`
  (ou `sudo dpkg -i`), **pas** par `launcher update apply`. Le bouton
  « Mettre à jour » de l'interface affiche le même refus. Pour un usage de
  l'auto-update, préférer le ZIP portable (`docs/PACKAGING.md`) placé dans un
  dossier utilisateur inscriptible.
- Pas de signature GPG du dépôt ni du `.deb` ; SHA-256 affiché par le script.
- Pas de test ARM dans la CI (le script mappe `arm64`/`armhf` si lancé sur la
  machine correspondante).
- Les assets Mojang restent non redistribués ; les sons sont extraits du
  `.minecraft` de l'utilisateur.
- Le paquet n'installe pas de service, ni de lanceur de bureau pour le launcher
  CLI/UI ni pour `mcrs-java` (seule l'entrée du moteur est fournie ; les
  wrappers `/usr/bin` couvrent la ligne de commande).
