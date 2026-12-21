# Packaging et mises à jour

Ce document décrit la fabrication des paquets portables MCRS, la publication du
manifeste de mise à jour `latest.json` et le fonctionnement de l'auto-update du
launcher. Il liste aussi les **limites** connues.

## 1. Artefacts

| Artefact | Produit par | Contenu |
| --- | --- | --- |
| `target/release/minecraft_rs` | `cargo build --release` (racine) | moteur Rust autonome |
| `launcher/target/release/launcher` | `cargo build --release` (dans `launcher/`) | launcher CLI (install/run/comptes/update) |
| `launcher/target/release/launcher-ui` | idem | interface graphique egui |
| `tools/mcrs-java/target/release/mcrs-java` | `cargo build --release -p mcrs-java` (dans `tools/mcrs-java/`, workspace séparé) | import/export de mondes Anvil |
| `dist/minecraft_rs-portable-<version>-<os>-<arch>.zip` | `scripts/package/package.sh` | paquet portable complet |
| `dist/minecraft-rust_<version>_<arch>.deb` | `scripts/package/build_deb.sh` | paquet Debian/Ubuntu (binaires strippés) |
| `dist/io.github.unstasium.MinecraftRust.flatpak` | `scripts/package/build_flatpak.sh` | bundle Flatpak |
| `dist/minecraft_rs-<version>-linux-<arch>.AppImage` | `scripts/package/build_appimage.sh` | AppImage Linux |
| `dist/mcrs-launcher-<version>-linux-x86_64.zip` | `launcher/scripts/package-launcher.sh` | launcher autonome (UI + CLI + scripts) |
| `latest.json` | `launcher/scripts/package-launcher.sh` / workflow `launcher-release.yml` | manifeste de mise à jour |
| archive ZIP de mise à jour | le paquet portable lui-même | remplace les fichiers du launcher |

`<os>` vaut `linux`, `macos` ou `windows` ; `<arch>` vaut `x86_64`,
`aarch64`, `armv7` ou `x86` (détection `uname`). La version du paquet moteur
provient de `Cargo.toml` à la racine (`0.1.1` actuellement), sauf `--version` ;
le launcher a sa propre version dans `launcher/Cargo.toml` (`0.1.3`).

Les formats Linux `.deb`, Flatpak et AppImage copient les données dans un
dossier utilisateur inscriptible au premier lancement (voir §2.1) car leur
répertoire d'installation est en lecture seule.

## 2. Fabrication du paquet

```bash
# Depuis la racine du dépôt :
# Publication : aucun asset Mojang (défaut, explicite pour la revue)
./scripts/package/package.sh --no-sounds --no-mojang-assets
# → dist/minecraft_rs-portable-0.1.1-linux-x86_64.zip

# Réutiliser les binaires release existants (moteur + lanceur non recompilés)
./scripts/package/package.sh --skip-build --no-sounds --no-mojang-assets

# Développement local uniquement : inclure assets/ (opt-in explicite)
./scripts/package/package.sh --with-mojang-assets
```

Le script compile le moteur (`cargo build --release`), le launcher
(`cd launcher && cargo build --release --bin launcher-ui --bin launcher`) et
`mcrs-java` (`cd tools/mcrs-java && cargo build --release -p mcrs-java`), sauf
avec `--skip-build` qui réutilise les binaires release déjà présents sans rien
recompiler. Il assemble le contenu, crée le ZIP puis le **vérifie** :
intégrité CRC (`unzip -t`), présence de chaque élément attendu (dont
`mcrs-java`), et comparaison octet à octet des binaires extraits avec les
originaux. Il termine par un récapitulatif (taille, empreinte SHA-256, nombre
de fichiers). Par défaut, `assets/` est créé **vide** : aucun asset Mojang
n'entre dans l'archive.

> **Tailles** : `dist/` ne contient à l'écriture de ces lignes que le ZIP
> portable `0.1.0` (56,5 Mio) et les `.deb` `0.1.0`/`0.1.1`. Les chiffres
> « ≈ 63,4 Mio » avancés par des versions précédentes de ce document ne sont
> plus vérifiables et ne doivent pas être recopiés : relevez la taille et le
> SHA-256 affichés par le script à chaque construction. Attention aussi :
> `--skip-build` ne recompile rien — un paquet construit ainsi peut réutiliser
> des binaires `launcher`/`launcher-ui`/`mcrs-java` d'un build antérieur (le
> binaire `launcher` d'un build ancien peut s'identifier à `0.1.0` alors que
> les sources `launcher/` sont en `0.1.3`). Pour une release, lancer
> `package.sh` sans `--skip-build` ou reconstruire les trois workspaces au
> préalable.

| Option | Effet |
| --- | --- |
| `--version <v>` | force la version publiée (défaut : `Cargo.toml`) |
| `--out <dir>` | dossier de sortie (défaut : `dist/`) |
| `--skip-build` | réutilise les binaires `release` existants (moteur + lanceur), sans recompiler |
| `--no-mojang-assets` | **défaut** : exclut tous les assets Mojang (licence) ; dossier `assets/` vide, le moteur les extrait de l'installation de l'utilisateur |
| `--with-mojang-assets` (`--with-assets`) | **opt-in explicite réservé au développement local** : inclut `assets/` local (non versionné) ; ne jamais utiliser pour publier |
| `--no-sounds` | quand les assets Mojang sont inclus (`--with-mojang-assets`), exclut `assets/minecraft/sounds` (529 Mo, ré-extractibles) ; sans effet avec le défaut `--no-mojang-assets` |
| `--minimal` | launcher (+ `mcrs-java`) seul : il téléchargera Minecraft, ses assets et son JRE |

Le script est idempotent : le ZIP de destination est remplacé, le dossier
`assets/` de l'étape est recréé vide (ou recopié), et le dossier de travail
temporaire est nettoyé, même en cas d'échec. Les métadonnées de gestion de
versions de `minecraft_data_json/` (`.git/`, `.github/`) sont exclues de
l'archive ; tout le reste est empaqueté tel quel, y compris quand `assets/`
est absent du checkout (le dossier vide est créé sans erreur).

Tous les scripts d'empaquetage excluent les assets Mojang **par défaut** :
`--no-mojang-assets` est le comportement de publication et
`--with-mojang-assets` (Windows : `-WithMojangAssets`) est l'opt-in explicite
réservé au développement local. `release_all.sh` propage ce choix à tous les
formats (ZIP, `.deb`, Flatpak, AppImage) et `-NoMojangAssets` reste accepté
sous Windows pour compatibilité. **Les assets Mojang ne doivent jamais être
publiés** : ils appartiennent à Mojang/Microsoft et ne sont couverts par aucune
licence du projet. `assets/` n'est **plus suivi par git** (`/assets/` est dans
`.gitignore`) ; il n'existe en local que pour le développement. Le `.gitignore`
n'efface pas l'historique : les anciens commits contiennent encore les assets,
et une réécriture d'historique serait nécessaire pour les purger. Les paquets
publiés ne doivent contenir que le code, les données Prismarine et les textures
de secours générées. À la première exécution, `src/assets.rs` extrait les
ressources du `.minecraft` de l'utilisateur (JAR + index `1.20`/`1.20.1`), ou
`scripts/fetch_assets.py` les télécharge depuis l'index officiel. L'icône du
projet `packaging/minecraft-rust.png` n'est pas un asset Mojang et reste
versionnée/empaquetée.

```bash
# Publication : aucun asset Mojang dans les paquets (défaut explicite)
./scripts/package/package.sh --no-sounds --no-mojang-assets
./scripts/package/build_deb.sh --no-mojang-assets
./scripts/package/build_appimage.sh --no-mojang-assets
./scripts/package/build_flatpak.sh --no-mojang-assets
./scripts/package/build_macos.sh --no-mojang-assets
./scripts/package/release_all.sh --no-mojang-assets
# Windows (PowerShell)
powershell -File scripts/package/package_windows.ps1 -NoMojangAssets

# Développement local seulement : inclure assets/ explicitement
./scripts/package/package.sh --with-mojang-assets --no-sounds
./scripts/package/build_deb.sh --with-mojang-assets
./scripts/package/build_appimage.sh --with-mojang-assets
./scripts/package/build_flatpak.sh --with-mojang-assets
./scripts/package/build_macos.sh --with-mojang-assets
./scripts/package/release_all.sh --with-mojang-assets
powershell -File scripts/package/package_windows.ps1 -WithMojangAssets
```

### Vérifications manuelles

```bash
unzip -t dist/minecraft_rs-portable-0.1.1-linux-x86_64.zip    # CRC
unzip -l dist/minecraft_rs-portable-0.1.1-linux-x86_64.zip    # contenu
sha256sum dist/minecraft_rs-portable-0.1.1-linux-x86_64.zip   # empreinte
```

Le ZIP contient `README.txt`, `run.sh`/`run.bat`, `minecraft_rs`,
`launcher`, `launcher-ui`, `mcrs-java`, `assets/` (vide par défaut / avec
`--no-mojang-assets`), `minecraft_data_json/` et le cas échéant
`scripts/fetch_assets.py`. Le moteur lit `assets/` et `minecraft_data_json/`
**relativement au dossier courant** : `run.sh` et `run.bat` se placent d'abord
dans le dossier du paquet. `mcrs-java` (import/export de mondes Anvil) est
présent dans les modes complet et minimal ; `launcher java …` le résout
automatiquement « à côté du launcher » (`--mcrs-java`/`MCRS_JAVA_BIN` pour
surcharger).

### 2.1 Paquets Linux (.deb, Flatpak, AppImage) et données en lecture seule

Les scripts partagent `scripts/package/lib.sh`, qui ne copie que les données
Prismarine réellement lues par le moteur : `data/pc/1.20`, `vanilla`,
`worldgen`, `loot_tables`, `advancements`. Le clone `minecraft-data` complet
(toutes les versions Java/Bedrock, ~436 Mo) n'est jamais embarqué.

`/opt` (`.deb`), `/app` (Flatpak) et le montage d'une AppImage étant en
lecture seule, le wrapper de chaque format applique la même stratégie :

```text
DATA = ${XDG_DATA_HOME:-$HOME/.local/share}/minecraft-rust
si assets/ ou minecraft_data_json/ manque, ou si .mcrs-bundle-version
diffère de la version du paquet :
    mkdir -p "$DATA"/{assets,minecraft_data_json}
    cp -R "$INSTALL/assets/." "$DATA/assets/"
    cp -R "$INSTALL/minecraft_data_json/." "$DATA/minecraft_data_json/"
    écrire la version dans "$DATA/.mcrs-bundle-version"
cd "$DATA"
exec "$INSTALL/minecraft_rs" "$@"
```

La fusion ne supprime jamais un fichier utilisateur : `saves/`, `backups/`,
`options.txt`, les sons extraits du JAR et les ressources ajoutées survivent
aux mises à jour du paquet. Sur macOS, `DATA` vaut
`~/Library/Application Support/minecraft-rust`.

```bash
# .deb (sans assets Mojang ; défaut explicite)
./scripts/package/build_deb.sh --skip-build --no-mojang-assets
# Flatpak (manifeste packaging/flatpak/*.yml, runtime 24.08)
./scripts/package/build_flatpak.sh --skip-build --no-mojang-assets
# AppImage (télécharge appimagetool si absent)
./scripts/package/build_appimage.sh --skip-build --no-mojang-assets
# Inspection du manifeste/AppDir sans outil de bundle
./scripts/package/build_flatpak.sh --skip-build --stage-only --no-mojang-assets
./scripts/package/build_appimage.sh --skip-build --stage-only --no-mojang-assets \
  --stage-dir /tmp/mcrs-appdir
```

Détails et limites : `docs/RELEASES.md` (AppImage, CI) et
`docs/DEB_RELEASE.md` (contenu du `.deb`).

## 3. Format du manifeste `latest.json`

```json
{
  "version": "0.2.0",
  "date": "2026-10-13",
  "notes": "Corrections de bugs et meilleure gestion du JRE.",
  "url": "https://exemple.invalid/mcrs/minecraft_rs-portable-0.2.0-linux-x86_64.zip",
  "sha256": "13635de96fa3b27cef9c837677fd80825b1fce76cfb45020dc5715415a423f94",
  "size": 60713120
}
```

| Champ | Obligatoire | Contraintes |
| --- | --- | --- |
| `version` | oui | semver simple : `0.2.0`, `v0.2.0`, `1.2.3-rc.1` ; préfixe `v` accepté |
| `url` | oui | `http://` ou `https://`, archive ZIP |
| `sha256` | oui | exactement 64 caractères hexadécimaux |
| `size` | non | octets (> 0) ; contrôle la progression et le téléchargement |
| `date` | non | texte libre, affiché tel quel |
| `notes` | non | texte libre, affiché au survol dans l'interface |

Toute réponse valide mais incohérente (version illisible, hash mal formé, URL
non HTTP, champ obligatoire manquant) est refusée avec un message explicite.
L'archive de mise à jour peut être le paquet portable complet : si son contenu
est regroupé dans un unique dossier racine, ce dossier est « aplati » et ses
fichiers remplacent ceux de l'installation.

## 4. Publication d'une mise à jour

1. Fabriquer et vérifier le paquet (§2) :

   ```bash
   ./scripts/package/package.sh --version 0.2.0 --no-sounds --no-mojang-assets
   ```

2. Relever la taille et le SHA-256 du ZIP (affichés par le script, ou) :

   ```bash
   ZIP=dist/minecraft_rs-portable-0.2.0-linux-x86_64.zip
   stat -c%s "$ZIP"        # ou : stat -f%z "$ZIP" sous macOS
   sha256sum "$ZIP"        # ou : shasum -a 256 "$ZIP"
   ```

3. Envoyer l'archive sur un hébergement HTTPS et écrire `latest.json` à côté
   (URL stable, par exemple `.../releases/latest/download/latest.json`) :

   ```bash
   SHA=$(sha256sum "$ZIP" | awk '{print $1}')
   SIZE=$(stat -c%s "$ZIP")
   cat > latest.json <<EOF
   {
     "version": "0.2.0",
     "date": "$(date -u +%F)",
     "notes": "…",
     "url": "https://exemple.invalid/mcrs/$(basename "$ZIP")",
     "sha256": "$SHA",
     "size": $SIZE
   }
   EOF
   ```

4. **Publier le ZIP avant le manifeste** : un manifeste qui pointe vers une
   archive absente provoque une erreur de téléchargement chez les clients.

5. Publication GitHub : le workflow `launcher-release.yml` fait tout ce qui
   précède pour le launcher (tag `launcher-v*`) et téléverse le ZIP et
   `latest.json` dans la release. L'URL par défaut du binaire est
   `https://github.com/unstasium/Minecraft_Rust/releases/latest/download/latest.json`.
   Elle peut être figée à la compilation avec
   `MCRS_RELEASE_MANIFEST_URL=https://…/latest.json cargo build --release`
   ou fournie à l'exécution par `MCRS_UPDATE_URL` (ou `--url` en CLI) ; les
   surcharges restent utiles pour un miroir ou un test local.

Côté client :

- GUI : bouton « Vérifier les mises à jour » dans la barre de titre ; si le
  manifeste annonce une version supérieure, un bandeau
  « Mise à jour disponible (x.y.z) » apparaît avec un bouton
  « Mettre à jour » et une barre de progression.
- CLI : `launcher update check` puis `launcher update apply`
  (`--force` applique même une version non supérieure, `--url`/`--dest`
  surchargent le manifeste et le dossier cible).
- La mise à jour s'applique au **dossier de l'exécutable** ; il faut
  redémarrer le launcher ensuite. Ce dossier doit être **inscriptible** :
  sur une installation système (`.deb` dans `/opt/minecraft-rust`, Flatpak,
  AppImage) la mise à jour est refusée **avant tout téléchargement**, avec un
  message renvoyant vers le gestionnaire de paquets (limite détaillée dans
  `docs/DEB_RELEASE.md`). L'auto-update n'est donc prévu que pour les ZIP
  portables placés dans un dossier utilisateur.

## 5. Stratégie de remplacement par plateforme

1. L'archive est téléchargée dans un sous-dossier temporaire
   (`.mcrs-update-<pid>-<horodatage>`) du dossier d'installation, puis son
   SHA-256 est comparé au manifeste. En cas d'écart, **rien** n'est écrit.
2. L'archive est extraite dans ce dossier temporaire (les entrées `..` ou à
   chemin absolu sont ignorées, comme pour les natives).
3. Chaque fichier remplace son homologue via un fichier voisin
   `<nom>.mcrs-new` puis un renommage ; sous Unix, le renommage atomique
   fonctionne même si le binaire est en cours d'exécution (l'ancien inode
   reste ouvert), et le bit exécutable est restauré (permissions du ZIP,
   complétées pour `minecraft_rs`, `launcher`, `launcher-ui`, `run.sh`).
4. Le dossier temporaire est supprimé dans tous les cas.

Sous **Windows**, un exécutable en cours d'exécution est verrouillé : ni
écrasement ni renommage ne sont possibles. `apply_update` renvoie alors une
erreur explicite demandant de fermer le launcher. La stratégie recommandée
pour une mise à jour « en une fois » est un petit script de remplacement (ou
un exécutable d'amorçage) qui :

1. télécharge et vérifie l'archive pendant que le launcher tourne ;
2. attend la fin du processus (`taskkill /wait` ou attente du PID) ;
3. déplace l'ancien dossier, décompresse la nouvelle version ;
4. relance `launcher-ui.exe`.

Ce chemin n'est **pas encore implémenté** (voir limites).

## 6. Limites

- **Release GitHub Linux x86_64 uniquement.** `launcher-release.yml` publie le
  ZIP Linux et son `latest.json` ; les builds Windows/macOS ne sont pas encore
  produits par ce workflow. Le manifeste ne décrit donc qu'un seul asset par
  release.
- **Pas de relance automatique sous Windows** : `apply_update_and_relaunch`
  est disponible et compile sur Windows, mais le remplacement d'un exécutable
  en cours d'exécution y reste impossible ; le launcher doit être fermé puis
  relancé (le chemin par script de remplacement n'est pas implémenté).
- **Pas de signature cryptographique.** L'intégrité repose sur le SHA-256 du
  manifeste et la confidentialité du transport sur TLS. Si le serveur qui
  héberge `latest.json` est compromis, un manifeste falsifié peut faire
  exécuter n'importe quel code : hébergez les archives et le manifeste sur une
  infrastructure de confiance (par exemple GitHub Releases), et n'exposez
  jamais `latest.json` en HTTP clair. Une signature Ed25519/minisign des
  archives reste à ajouter.
- **Pas de retour arrière.** Une mise à jour appliquée ne peut pas être
  annulée par le launcher ; conservez les paquets précédents si vous voulez
  pouvoir revenir en arrière.
- **Pas de mise à jour différentielle** : l'archive complète est téléchargée
  à chaque fois (le ZIP portable complet pèse plusieurs dizaines de Mo).
- **Pas de nettoyage des fichiers obsolètes** : seuls les fichiers présents
  dans l'archive sont remplacés ; un fichier retiré d'une version à l'autre
  reste sur le disque.
- **Windows et macOS ne sont pas testés** dans cet environnement : la
  détection d'OS et la génération des paquets sont prévues, mais seuls Linux
  et le chemin de remplacement Unix sont validés par des tests.
- **Flatpak non testé localement** (`flatpak-builder` absent) : le manifeste,
  l'archive source et les chemins sont validés, mais le bundle doit être
  construit sur une machine avec les runtimes Flathub 24.08.
- **AppImage** : `appimagetool` est téléchargé au build (réseau) ; pas de
  signature AppImage, pas de mise à jour intégrée. L'AppImage exige
  `mksquashfs` et est optionnelle dans `release_all.sh`/la CI.
- **Portable ZIP et `.deb`** ont été construits et vérifiés sous Linux
  x86_64 (`dist/` contient le ZIP `0.1.0` et les `.deb` `0.1.0`/`0.1.1`) ;
  l'AppImage est validée par la CI. Les tailles changent à chaque build
  (le `.deb` strippe ses binaires) : les tailles/SHA-256 à publier sont ceux
  **affichés par le script au moment de la construction**, jamais ceux des
  documents.
- **Auto-update limité aux dossiers inscriptibles** : une installation
  système (`.deb` → `/opt/minecraft-rust`, Flatpak, AppImage) est refusée
  avant tout téléchargement (`ensure_install_dir_writable`) ; la mise à jour
  se fait alors par le gestionnaire de paquets (voir `docs/DEB_RELEASE.md`).
- Le launcher ne se met pas à jour **automatiquement** : la vérification est
  proposée (au démarrage si une URL est configurée, ou à la demande) et
  l'application de la mise à jour est déclenchée par l'utilisateur.
- La mise à jour ne touche que les fichiers du paquet ; les données
  utilisateur (`instances/`, comptes, réglages) ne sont pas modifiées.

## 7. Tests

```bash
# Tests moteur (hors launcher, faible priorité)
nice -n 19 ionice -c 3 cargo test --bin minecraft_rs --profile test -j 2 -- --test-threads=4

cd launcher
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Les tests du module `update` couvrent sans accès réseau externe (serveur
HTTP local `std::net` et archives ZIP construites en mémoire) :

- comparaison de versions : `1.0.0 < 1.0.1 < 1.1.0`, préfixe `v`, versions
  égales ou inférieures, pré-versions (`1.0.0-rc.1 < 1.0.0`) ;
- URL de manifeste : valeur GitHub par défaut, priorité
  compilation > exécution > défaut, surcharges vides ignorées ; parsing d'un
  manifeste de release GitHub réaliste ;
- modes `Silent` (hors-ligne sans alerte) et `Manual` (erreur réseau
  détaillée), relance : choix du binaire `launcher-ui` puis `launcher` ;
- analyse du manifeste : champs manquants, version illisible, hash mal formé,
  URL non HTTP → erreurs ;
- SHA-256 : fichier correct, fichier corrompu, casse tolérée, vecteur connu ;
- application : remplacement des fichiers, dossiers créés, fichiers
  utilisateur conservés, dossier `unique` aplati, bits exécutables (Unix),
  hash invalide → aucun fichier modifié, archive vide → refus, nettoyage du
  dossier temporaire, dossier non inscriptible (installation système) → refus
  explicite avant tout téléchargement ;
- manifeste sérialisé relisible (contrat de publication).
