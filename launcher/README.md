# launcher MCRS — multi-instances, Minecraft Java

Workspace Cargo **autonome** (son propre `[workspace]`) qui installe et lance
**Minecraft Java** depuis zéro, sans aucun autre launcher : manifeste Mojang,
JSON de version, bibliothèques Maven, natives, assets vérifiés SHA-1,
**JRE officiel téléchargé automatiquement** et **connexion Microsoft (device
code flow)**. Une interface graphique egui est fournie à côté de la CLI.

Le launcher gère un **catalogue d'instances** façon Prism/MultiMC : création,
renommage, duplication, suppression, import/export ZIP, import d'une instance
Prism/MultiMC, d'un dossier `.minecraft` ou **d'une installation Prism
complète en une fois** (toutes les instances, groupes, icônes WebP, chemins
Java, modpacks gérés), groupes, notes et mémoire par instance. Chaque instance
peut utiliser **Vanilla, Fabric, Quilt, Forge ou NeoForge** ; l'onglet **Mods**
recherche et installe des projets **Modrinth/CurseForge** (versions
compatibles, dépendances, mises à jour) et gère les mods, packs de ressources
et shaders locaux. Les pages **Mondes** (sauvegardes ZIP, restauration,
suppression), **Captures**, **Serveurs** (`servers.dat`) et **Options du jeu**
(`options.txt`) sont intégrées, avec les JRE locaux Prism, l'installation des
`.mrpack` et le lancement par loader/Java d'instance. La version par défaut
reste **1.20.1** (`SUPPORTED_VERSION`), mais une instance peut viser une autre
version publiée par Mojang.

## Interface Prism Launcher 1:1 (21/12/2026)

La coque graphique reproduit désormais Prism Launcher 12 :

- **Fenêtre principale** : barre d'outils *Ajouter une instance…*,
  *Dossiers*, *Paramètres…*, *Aide*, *Mettre à jour…*, *Miaou* et *Comptes* ;
  grille `InstanceView` (tuiles 48 px, groupes repliables, badge en cours,
  double-clic = lancer ou éditer selon les réglages, menu contextuel complet) ;
  barre d'outils d'instance verticale (icône 80 px, nom, Lancer, Forcer la
  fermeture, Modifier, Changer de groupe, Dossier, Exporter, Copier,
  Supprimer, Créer un raccourci) ; barre d'actualités et barre d'état avec le
  temps de jeu total. Identité **Rustasium** : logo intégré (icône de fenêtre,
  barre d'outils, icône d'instance par défaut, Nouvelle instance, À propos) et
  palette cuivrée/slate (`#101216`, `#171a20`, `#1f242c`, `#2a313c`, accent
  `#e0863c`/`#f29b50`) avec icônes vectorielles intégrées.
- **Fenêtre d'édition (`InstanceWindow`)** : navigation verticale façon
  `PageContainer` (Journal, Version, Pack géré, Mods, Packs de ressources,
  Packs de shaders, Notes, Mondes, Serveurs, Captures d'écran, Options du jeu,
  Paramètres, Autres journaux) et boutons Aide / Lancer (ou Redémarrer) /
  Forcer la fermeture / Fermer.
- **Paramètres globaux** : `PageDialog` à catégories Comptes, Apparence,
  Langue, Java, Minecraft, Launcher, Clés API, Proxy, Outils externes.
- **Nouvelle instance** : dialogue Prism (icône, Nom, Groupe, Emplacement,
  pages Personnalisé et Importer), dialogues groupe / icône / à propos.
- **Persistance** : tri Prism (`Name`, `LastLaunched`, `Playtime`), temps de
  jeu total et durée de la dernière session, date du dernier lancement,
  préférences d'apparence/console ; `MCRS_LAUNCHER_DIR` transmis au moteur et
  téléchargement prioritaire du panorama des assets.

Audit de parité avec l'installation Prism Launcher réelle, écarts et roadmap :
[`docs/LAUNCHER_PRISM_PARITE.md`](../docs/LAUNCHER_PRISM_PARITE.md).

```text
launcher/
├── Cargo.toml                 # workspace autonome
└── crates/
    ├── launcher-core/         # 100 % logique, testable, zéro UI
    │   ├── src/
    │   │   ├── assets.rs      # index + objets d'assets (CDN officiel)
    │   │   ├── auth/          # UUID v3 hors ligne + Microsoft (OAuth/XBL/XSTS/MC)
    │   │   ├── download.rs    # téléchargement vérifié, atomique, borné
    │   │   ├── error.rs       # erreurs actionnables (URL + hash attendu/obtenu)
    │   │   ├── install.rs     # orchestration install / --verify / natives
    │   │   ├── instance.rs    # format instance.json (compatibilité historique)
    │   │   ├── instances.rs   # gestionnaire multi-instances + import/export ZIP
    │   │   ├── prism.rs       # lecture/import complet installation Prism
    │   │   ├── prism_java.rs  # JRE locaux Prism et sélection par version
    │   │   ├── jre.rs         # résolution JRE + téléchargement Mojang (all.json)
    │   │   ├── launch.rs      # substitution ${…}, préparation, spawn Java
    │   │   ├── loader/        # Fabric, Quilt, Forge, NeoForge
    │   │   ├── meta/          # manifeste, version JSON, rules, natives, héritage
    │   │   ├── mods/          # Modrinth, CurseForge, contenu local
    │   │   ├── modpacks.rs    # index .mrpack Modrinth (lecture/validation)
    │   │   ├── modpack_install.rs # installation/mise à jour .mrpack
    │   │   ├── content.rs     # mondes, sauvegardes ZIP, captures
    │   │   ├── servers.rs     # servers.dat NBT (préservation des inconnues)
    │   │   ├── game_options.rs # options.txt (lecture/écriture sûre)
    │   │   ├── paths.rs       # arborescence de données
    │   │   └── settings.rs    # réglages globaux settings.json
    │   └── tests/             # tests sans réseau + fixtures réelles
    ├── launcher-cli/          # clap + indicatif (java → délègue à mcrs-java)
    │   └── src/main.rs
    └── launcher-ui/           # eframe/egui (backend wgpu), binaire launcher-ui
        └── src/
            ├── app.rs         # état global, boucle de messages, thème
            ├── backend.rs     # runtime tokio + canal std::sync::mpsc
            ├── i18n.rs        # dictionnaire français/anglais
            ├── state.rs       # logique d'UI pure (testable sans affichage)
            └── ui/            # instances, mods, mondes, captures, serveurs, options, console…
```

## Commandes

### Interface graphique

```sh
cargo run -p launcher-ui                      # ou target/release/launcher-ui
cargo run -p launcher-ui -- --dir /donnees    # surcharge du dossier de données
```

* **Instances** : liste latérale avec icônes réelles (PNG/JPEG/WebP) ou
  initiales, recherche et **filtre par groupe**, création (nom, version,
  loader), import Prism/MultiMC unitaire ou **installation Prism entière**
  (racine contenant `instances/`), `.minecraft` ou ZIP, export ZIP, renommage,
  duplication et suppression depuis le menu contextuel.
* **Vue d'ensemble** : résumé de l'instance, notes éditables, compte hors
  ligne ou Microsoft, Java résolu, boutons **Lancer**/**Arrêter** et
  progression d'installation en direct.
* **Mods** : recherche **Modrinth/CurseForge**, versions compatibles,
  dépendances, mises à jour des mods suivis, activation/suppression des mods,
  packs de ressources et shaders locaux.
* **Journaux** : sortie **live** du jeu (flux du lancement), arrêt propre
  (SIGTERM), effacement, défilement auto ; le journal `game/logs/latest.log`
  est écrit en parallèle.
* **Mondes** : liste des mondes (`level.dat`, icône, taille, date), sauvegarde
  ZIP, restauration avec préservation de l'ancien monde, suppression confirmée,
  gestion des archives et import/export ZIP d'instance.
* **Captures** : liste des captures d'écran avec taille/date, ouverture du
  dossier et suppression. **Serveurs** : liste `servers.dat`, ajout/suppression
  en préservant les champs NBT inconnus et serveurs masqués.
* **Options du jeu** : éditeur `options.txt` (langue, distances, graphismes,
  plein écran, FPS, FOV, échelle GUI, pause focus, saut auto, chat, packs de
  ressources) qui préserve les options inconnues et lignes brutes.
* **Réglages d'instance** : mémoire, résolution, arguments JVM/jeu, dossier de
  jeu, loader ; **réglages globaux** : dossier de données, chemin Java forcé,
  langue français/anglais, client ID Microsoft, clé CurseForge.
* **Sauvegardes** : mondes locaux de l'instance, import/export ZIP d'instance.
* **Comptes** : pseudo hors ligne + connexion Microsoft (device code) avec
  stockage du refresh token.
* **Navigation** : pages d'instance par clic ou Ctrl+1…8, réglages globaux par
  Ctrl+,.

L'interface ne bloque **jamais** le thread de rendu : tokio tourne en
arrière-plan et tous les messages passent par un canal `std::sync::mpsc`
(`app.rs` ne fait que drainer les messages dans sa boucle).

### CLI

```sh
cargo build --release                      # binaires : launcher, launcher-ui

launcher install [--version 1.20.1]       # client.jar + libs + assets vérifiés
launcher verify [--version 1.20.1]        # recalcule tous les SHA-1 et répare
launcher accounts list                     # pseudo hors ligne + compte Microsoft enregistré
launcher accounts login --client-id <id>   # device code OAuth (ou client ID des réglages)
launcher accounts logout                   # supprime le compte Microsoft
launcher run                               # installe si besoin puis lance le jeu
launcher run --instance <id>                # lance une instance précise (loader, Java, compte)
launcher run --offline-user Steve --memory 4096
launcher run --instance <id> --offline      # force le mode hors ligne (sans compte MS)
launcher instances list                    # catalogue d'instances
launcher instances create "Pack créatif" --version 1.20.1 --loader "fabric 0.16.9"
launcher instances import <dossier|zip>    # instance ou racine Prism, .minecraft ou ZIP MCRS
launcher instances export <id> <dest.zip>  # archive portable sans credentials
launcher instances delete <id> --force     # suppression définitive
launcher update check                      # manifeste latest.json → version disponible ?
launcher update apply                      # télécharge, vérifie SHA-256 et remplace
launcher update apply --dest <dossier>     # cible un autre dossier que celui de l'exécutable
launcher java info <monde>                 # monde Java 1.20.1 : nom, DataVersion, seed…
launcher java import <dossier|zip> [--saves <dossier>]
launcher java export <monde> <destination>
```

### Import/export de mondes Java (CLI)

L'import/export de mondes **Minecraft Java 1.20.1** passe uniquement par la
CLI du launcher, qui délègue à l'outil autonome **`mcrs-java`** (le launcher ne
réimplémente aucune copie de monde et l'interface graphique reste 1:1 Vanilla,
sans bouton ni texte supplémentaire) :

```sh
# Construire une fois l'outil autonome (workspace séparé)
cd tools/mcrs-java && cargo build --release -p mcrs-java

launcher java info /chemin/du/monde
launcher java import /chemin/du/monde       # → ./saves/<nom>
launcher java import /chemin/monde.zip --saves ~/.minecraft/saves
launcher java export /chemin/du/monde ./exports   # → ./exports/<nom>_rustexport
```

`java` transmet au binaire les arguments, la sortie standard, la sortie
d'erreur et le **code de sortie** (1 = erreur, 2 = usage). Le binaire
`mcrs-java` est recherché dans cet ordre :

1. `--mcrs-java <chemin>` (option globale à `launcher java`) ;
2. variable d'environnement `MCRS_JAVA_BIN` (ignorée si vide) ;
3. à côté de l'exécutable du launcher (`mcrs-java` ou `mcrs-java.exe`).

Si aucun binaire n'est trouvé, la commande affiche où elle a cherché, la
commande de compilation et les deux façons de fournir le chemin, puis sort avec
un code non nul. Voir `tools/mcrs-java/README.md` pour les règles de sûreté
(ZIP, liens symboliques, `session.lock`, non-écrasement, DataVersion 3465).

La racine de données est `dirs::data_dir()/mcrs-launcher`, surchargeable par
`MCRS_LAUNCHER_DIR` ou `--dir` (priorité : `--dir` > `MCRS_LAUNCHER_DIR` >
réglages > défaut) :

```text
<racine>/
  meta/version_manifest_v2.json       # manifeste mis en cache
  meta/versions/<id>.json             # JSON de version (cache)
  meta/java_runtime_all.json          # index officiel des JRE
  meta/java-runtime-<composant>.json  # manifeste d'un JRE
  assets/indexes/<id>.json            # index d'assets
  assets/objects/<2 hex>/<sha1>       # objets d'assets
  libraries/<group>/<artifact>/…      # bibliothèques Maven
  versions/<id>/<id>.jar              # client.jar
  java/<composant>/bin/java           # JRE Mojang vérifié (.mcrs-complete)
  instances/<id>/instance.json        # configuration d'une instance
  instances/<id>/natives/             # natives extraites
  instances/<id>/game/                # mods/, config/, saves/, resourcepacks/, shaderpacks/, logs/
  instances/1.20.1/                   # instance historique créée au premier lancement
  exports/<id>.zip                    # export ZIP produit par l'interface
  accounts/microsoft.json             # métadonnées du compte (0600)
```

Les réglages globaux vivent dans
`dirs::config_dir()/mcrs-launcher/settings.json` (surcharge :
`MCRS_LAUNCHER_CONFIG`) et couvrent : `data_dir`, `java_path`, `language`,
`microsoft_client_id`, `curseforge_api_key`.

## Comportements clés

* **Versions** : la constante `SUPPORTED_VERSION` vaut `1.20.1` (valeur par
  défaut et version validée par les tests golden) ; le JSON de version est
  résolu via le manifeste Mojang, comme le reste de l'installation.
* **Multi-instances** : au premier lancement, le launcher crée l'instance
  historique `instances/1.20.1/instance.json` (2048 Mo, 1280×720, dossier
  `game/`) et l'arborescence `mods/`, `saves/`, `resourcepacks/`,
  `shaderpacks/`, `logs/`. Chaque instance possède son `instance.json`, son
  dossier de jeu et ses natives. Création, renommage, duplication,
  suppression, import Prism/MultiMC, `.minecraft` ou ZIP et export ZIP sont
  disponibles en CLI et dans l'interface ; aucun credentials n'est exporté.
* **Loaders et mods** : Fabric, Quilt, Forge et NeoForge sont installés dans
  l'instance choisie (version stable ou exacte). L'onglet Mods interroge
  Modrinth et, si une clé API est configurée, CurseForge ; il installe les
  versions compatibles avec la version Minecraft et le loader de l'instance,
  résout les dépendances et suit les mises à jour.
* **Rules** : aucune règle ⇒ autorisé ; sinon refusé par défaut, la dernière
  règle correspondante gagne (`os.name`, `os.arch`, `os.version` en regex,
  `features` dont `is_demo_user`, `has_custom_resolution`,
  `has_quick_plays_support`). Identique au launcher Mojang.
* **inheritsFrom** : scalaires hérités si absents, bibliothèques concaténées
  parent d'abord puis dédoublonnées par `group:artifact[:classifier]` (la
  définition enfant gagne), arguments `jvm`/`game` concaténés,
  `minecraftArguments` (≤ 1.12) converti en arguments `game`.
* **Téléchargements** : écriture `<dest>.tmp` + `rename` atomique, reprise
  `Range` quand le serveur la supporte, parallélisme borné (16 par défaut),
  vérification SHA-1 **et** taille, erreurs avec URL + hash attendu/obtenu.
* **Mode hors ligne** : UUID v3 dérivé de `OfflinePlayer:<pseudo>`
  (`5627dd98-e6be-3c21-b8a8-e92344183641` pour `Steve`), jeton `"0"`,
  `userType=legacy`.
* **Comptes Microsoft** : device code OAuth 2.0 complet
  (`devicecode` → polling `authorization_pending` → Xbox Live → XSTS →
  `login_with_xbox` → profil), client ID **configurable dans les réglages**
  (aucun secret en dur ; vide = connexion désactivée). Le jeton Minecraft
  rafraîchi est injecté dans `${auth_access_token}`, `${auth_uuid}`,
  `${auth_xuid}`, `${clientid}` et `user_type=msa` ; le mode hors ligne n'est
  jamais affecté. Le refresh token part dans le trousseau système
  (`keyring`, feature par défaut) et, si le trousseau est indisponible
  (pas de Secret Service/DBus), dans `accounts/microsoft.json` en **0600**
  avec un avertissement affiché.
* **JRE automatique** : Java de l'instance importée de Prism
  (`Instance::java_path`) → chemin forcé des réglages → JRE sous
  `<données>/java/` → téléchargement du composant officiel
  (`java-runtime-gamma`…) depuis
  `https://launchermeta.mojang.com/v1/products/java-runtime/…/all.json`
  (fichiers `raw` vérifiés SHA-1, liens symboliques et bit exécutable recréés,
  marqueur `.mcrs-complete`) → repli sur le `java` du PATH avec avertissement.
  Les JRE locaux Prism (`prism_java`) peuvent aussi être scannés et choisis
  par version majeure ; l'installateur Forge/NeoForge respecte le Java
  d'instance ou `settings.java_path`.
* **Assets** : uniquement le CDN officiel
  `https://resources.download.minecraft.net` et le CDN Mojang
  `piston-*` — jamais de miroir ni de redistribution.
* **Lancement** : `-Xmx<memory>M -Xms<min(memory,512)>M`, substitution exacte
  de `${auth_player_name}`, `${version_name}`, `${game_directory}`,
  `${assets_root}`, `${assets_index_name}`, `${auth_uuid}`,
  `${auth_access_token}`, `${user_type}`, `${version_type}`,
  `${natives_directory}`, `${launcher_name}`, `${launcher_version}`,
  `${classpath}`, `${resolution_width}`, `${resolution_height}` (+
  `${auth_session}`, `${game_assets}`, `${clientid}`, `${auth_xuid}`…),
  classpath = bibliothèques applicables + `client.jar`. stdout/stderr vont
  vers la console **et** `game/logs/latest.log`. Ctrl-C ou « Arrêter »
  envoie `SIGTERM` (sauvegarde des mondes) puis `SIGKILL` après 10 s ; code de
  sortie non nul ⇒ erreur « crash » avec renvoi au journal.
* **Console live** : `launch::spawn_game` expose un flux
  `tokio::sync::broadcast<GameEvent>` (lignes, fin, erreur) consommé par l'UI ;
  la CLI utilise toujours `run_game` (même cœur).
* **Mises à jour** : manifeste `latest.json` (version semver, URL d'archive,
  SHA-256, taille) lu par défaut depuis la dernière release GitHub
  (`https://github.com/unstasium/Minecraft_Rust/releases/latest/download/latest.json`),
  surchargeable par `MCRS_UPDATE_URL` ou l'URL compilée
  (`MCRS_RELEASE_MANIFEST_URL`). L'archive est vérifiée par SHA-256 avant
  extraction puis ses fichiers remplacent ceux du dossier de l'exécutable
  (renommage atomique et bit exécutable sous Unix ; sous Windows, un
  exécutable verrouillé provoque une erreur explicite). Le cœur expose
  `UpdateMode::Silent` (vérification au démarrage, hors-ligne sans alerte),
  `UpdateMode::Manual` (détail de l'erreur) et
  `apply_update_and_relaunch` (application puis relance détachée du launcher).
  L'UI affiche un bandeau « Mise à jour disponible (x.y.z) » avec bouton et
  progression ; `docs/PACKAGING.md` décrit la publication et les limites (pas
  de signature cryptographique, Windows/macOS non testés).

Le paquet de release du launcher est produit par
`launcher/scripts/package-launcher.sh` (UI + CLI + `README.txt`/`run.sh`/
`run.bat`, ZIP, SHA-256 et `latest.json`) et publié par
`.github/workflows/launcher-release.yml` sur un tag `launcher-v*`.

## Tests (sans réseau)

Fixtures réelles dans `crates/launcher-core/tests/fixtures/` :
`version_manifest_v2.json`, `1.20.1.json`, `1.6.4.json`, `1.12.2.json`
(piston-meta), `assets-index-5.json`, `java-runtime-all.json` (index JRE
Mojang), `java-runtime-sample.json` (manifeste de composant) et
`msa/*.json` (réponses OAuth/Xbox/Minecraft réalistes).

```sh
cargo test --workspace        # tests core, CLI et UI sans réseau
cargo clippy --workspace --all-targets
cargo build --release
```

Couverture : parsing des manifestes/versions/index, héritage `inheritsFrom`
(chaîne à trois niveaux, doublons écrasés, cycles), règles
Linux/Windows/macOS + features + regex `os.version`, sélection des classifiers
natifs (avec `${arch}`), extraction ZIP avec exclusions `META-INF`, fusion des
arguments, **golden test** de la ligne de commande complète 1.20.1
(`expected_command_1.20.1.txt`), substitution legacy 1.6.4, vérification
SHA-1 sur fichiers temporaires, UUID hors ligne, **résolution JRE**
(plateformes, composants, versions `java -version`, plan de fichiers avec
chemins malveillants rejetés, priorité des chemins), **OAuth Microsoft**
(device code, erreurs de polling, chaîne Xbox/XSTS/Minecraft, erreurs XSTS
actionnables, stockage 0600), **flux de lancement** (script factice : lignes,
PID, arrêt SIGTERM), **multi-instances** (création, notes, renommage,
duplication, suppression, import Prism/MultiMC, `.minecraft` et ZIP,
export ZIP), **loaders** (Fabric/Quilt/Forge/NeoForge, versions stables ou
exactes, plans de fichiers et reprise), **mods** (Modrinth/CurseForge,
versions compatibles, dépendances, mises à jour, contenu local), **mises à
jour** (comparaison semver, manifeste incomplet refusé, SHA-256
correct/corrompu, application sur dossier temporaire avec permissions
exécutables, via un serveur HTTP local sans réseau externe), **canal d'UI des
mises à jour** (progression + vérification), **logique d'UI pure** (journal
borné, progression, phases, formulaires, raccourcis) + **canal du backend UI**
(instances, loaders, mods, réglages, comptes), et **CLI `java`** (aide des
sous-commandes, erreur si `mcrs-java` est absent, transmission des arguments
et du code de sortie via un script factice).

## Limitations assumées

* **Import/export Java** : nécessite le binaire séparé **`mcrs-java`**
  (`cd tools/mcrs-java && cargo build --release -p mcrs-java`) ; il est résolu
  par `--mcrs-java`, `MCRS_JAVA_BIN` ou à côté du launcher. Sans lui, les
  commandes `launcher java …` échouent avec la commande de compilation. Seuls
  les mondes **1.20.1** (`DataVersion 3465`) sont acceptés.
* **Mods** : Modrinth fonctionne sans clé ; CurseForge nécessite une clé API
  (réglages ou `MCRS_CURSEFORGE_API_KEY`). Les téléchargements réels et
  l'installation des loaders nécessitent un accès réseau ; seuls les flux
  hors ligne (fixtures, plans, imports/exports) sont couverts par la suite de
  tests. Les mods sont des jars Java chargés par le loader de l'instance, pas
  des mods Rust.
* `logging` (log4j) n'est pas encore injecté dans les JVM args.
* Les assets « virtual/legacy » (≤ 1.6.4) ne sont pas copiés dans
  `assets/virtual/legacy/` ; `${game_assets}` pointe vers `assets/`.
* La connexion Microsoft nécessite un **client ID OAuth personnel** (réglages) ;
  aucun client ID n'est fourni par défaut. Le trousseau système est utilisé
  quand il est disponible, sinon un fichier 0600 avec avertissement.
* L'UI utilise le backend **wgpu** d'eframe (X11/Wayland) : un GPU ou
  Lavapipe est nécessaire pour l'affichage ; la logique est couverte par les
  tests unitaires (`state.rs`, `i18n.rs`), le canal du backend et le binaire
  est vérifié à la compilation.
* Le JRE téléchargé n'est pas vérifié par `java -version` après extraction au
  premier lancement suivant (le marqueur `.mcrs-complete` fait foi).

## Régénérer le golden

```sh
cargo run -p launcher-core --example golden_plan \
  > crates/launcher-core/tests/fixtures/expected_command_1.20.1.txt
```
