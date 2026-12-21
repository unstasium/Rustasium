# Parité Prism Launcher — audit du launcher Rust (`launcher/`, 0.1.3)

Audit statique daté du **17/12/2026** : lecture du code sous `launcher/` et de
l'installation Prism réelle en lecture seule (aucune compilation ni test lourd
lancé). **Aucune donnée de compte, aucun token ni secret n'est recopié ici** ;
les noms d'instances sont ceux de leurs dossiers.

> Note : l'énoncé annonce 10 instances, l'arborescence Prism en contient **9**
> au moment de l'audit (`instances/` ne contient que ces 9 dossiers).
>
> **Suivi (17/12/2026, après-midi)** : les points P0/P1 de la vague 1 sont
> désormais portés dans `main` (import Prism complet multi-instances, JRE
> locaux Prism, lancement CLI avec loaders/Java d'instance/compte Microsoft,
> mondes/sauvegardes/captures, `servers.dat`, `.mrpack` lecture+installation,
> `options.txt`) ainsi qu'une partie de la vague 2 (icônes WebP, filtre de
> groupe, pages Mondes/Captures/Serveurs/Options du jeu). Les sections
> ci-dessous conservent l'état constaté lors de l'audit initial ; voir
> `launcher/README.md` pour l'état courant.

> **Suivi (21/12/2026)** : reproduction 1:1 de la coque Prism Launcher 12
> livrée dans `launcher/` (fenêtre principale `InstanceView` + barre d'outils
> d'instance, `InstanceWindow` à `PageContainer`, `PageDialog` Paramètres à
> 9 catégories, dialogue Nouvelle instance façon Prism, thème sombre Prism
> exact, raccourcis et tri Prism). Voir `launcher/README.md` et le
> `CHANGELOG.md` racine. Les écarts ci-dessous décrivent l'audit initial.

## 1. Installation Prism observée

Racine inspectée :
`/home/eliott/.var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher`

### 1.1 Vue d'ensemble

- **9 instances** dans `instances/`, toutes `InstanceType=OneSix` avec
  `minecraft/` (mods, config, saves, resourcepacks, shaderpacks, screenshots,
  `options.txt` quand présent, `servers.dat` dans 7/9) et `mmc-pack.json`.
- **4 packs Modrinth gérés** (`ManagedPack=true`, `ManagedPackType=modrinth`,
  `mrpack/modrinth.index.json`) : Create+, Fabulously Optimized (2 dossiers),
  The Broken Script Enhanced. `Modpack Create` (nom affiché « Unicraft »)
  contient `.packignore` mais `ManagedPack=false` : classé manuel/importé.
- **Groupes** : `instgroups.json` racine et `instances/instgroups.json` vides
  (`groups: {}`), aucun `group=` dans les `instance.cfg` observés.
- **Icônes** : `icons/` contient 5 WebP (`modrinth_battlearmorytacz`,
  `modrinth_create_plus`, `modrinth_fabulously-optimized`,
  `modrinth_netherite-the-broken-script-enhanced`, `modrinth_realisticcraft`) ;
  3 de ces 5 fichiers sont référencés par 4 instances via `iconKey=modrinth_*`.
- **JRE locaux** dans `java/` (537 Mio au total) : 4 runtimes, utilisés par
  les instances via un `JavaPath` absolu et `OverrideJavaLocation=true`
  (8/9 instances ; Create+ n'en définit pas et suit le Java global).
- **Comptes** : 1 entrée MSA dans `accounts.json` (aucun pseudo, UUID ni jeton
  recopié ; ces fichiers ne doivent jamais être importés).
- **Tailles racine** (approximatives, `du -sh`) : `instances` 5,1 Gio,
  `assets` 2,5 Gio, `libraries` 937 Mio, `cache` 795 Mio, `java` 537 Mio,
  `meta` 6,9 Mio, `icons` 88 Kio.
- **Configuration globale** (`prismlauncher.cfg`) : `Language=fr`,
  `ApplicationTheme=system`, `IconTheme=pe_colored`,
  `AutomaticJavaDownload=true`, `AutomaticJavaSwitch=true`,
  `MinMemAlloc=512`, `MaxMemAlloc=4096`, `InstanceDir=instances`,
  `JavaDir=java`, `IconsDir=icons`, `MinecraftWinWidth=854`,
  `MinecraftWinHeight=480`, console masquée mais affichée en cas d'erreur.

### 1.2 Instances

| Dossier | Nom affiché | MC | Loader (`mmc-pack.json`) | Groupe | Type modpack | Mods (actifs/total) | Mondes | Captures | Taille |
|---|---|---|---:|---|---|---:|---:|---:|---:|
| `1.20.6 Fabric` | 1.20.6 Fabric | 1.20.6 | Fabric 0.20.1 | — | manuel | 11 / 11 | 1 | 3 | 329,9 Mio |
| `26.3 Fabric chem` | 26.3 Fabric chem | 26.3 | Fabric 0.20.1 | — | manuel | 3 / 3 | 1 | 0 | 98,4 Mio |
| `Bornagen` | Bornagen | 1.20.1 | Fabric 0.19.5 | — | manuel | 82 / 82 | 1 | 0 | 1 340,2 Mio |
| `Create+` | Create+ Create+ 6.0.0 Alpha f | 1.21.1 | NeoForge 21.1.233 | — | Modrinth géré | 149 / 149 | 0 | 0 | 293,8 Mio |
| `Fabulously Optimized` | Fabulously Optimized 14.1.2 for 26.2 | 26.2 | Fabric 0.20.1 | — | Modrinth géré | 49 / 49 | 0 | 0 | 67,4 Mio |
| `Fabulously Optimized 14.1.2 for 26.2` | Serv Potes | 26.3 | Fabric 0.20.1 | — | Modrinth géré | 52 / 52 | 1 | 0 | 177,7 Mio |
| `Modpack Create` | Unicraft | 1.20.1 | Fabric 0.20.1 | — | manuel/importé | 113 / 114 | 1 | 1 | 1 283,0 Mio |
| `The Broken Script Enhanced` | The Broken Script Enhanced The Broken Script Enhanced 2.1.0 | 1.21.1 | NeoForge 21.1.268 | — | Modrinth géré | 58 / 58 | 2 | 1 | 951,6 Mio |
| `Unilasalle` | Unilasalle | 26.3 | Fabric 0.20.1 | — | manuel | 35 / 36 | 2 | 1 | 496,9 Mio |

Totaux : **552 mods actifs sur 554 jars** (2 `.jar.disabled`), **9 mondes**,
**6 captures**, 16 packs de ressources et 19 archives de shaders observées.

Détails utiles à la copie :

- Les 4 packs gérés portent `ManagedPackID`, `ManagedPackVersionID`,
  `ManagedPackName`, `ManagedPackVersionName` dans `instance.cfg`.
- `MaxMemAlloc` n'est présent que dans 5/9 `instance.cfg` (4 096 Mio, ou
  8 000 Mio pour Unicraft et The Broken Script Enhanced) ; les 4 autres
  retombent sur le défaut global Prism 4 096 Mio.
- `JavaPath` pointe un JRE local pour 8/9 instances : Java 17
  (`java-runtime-gamma` 17.0.15), Java 21 (`java-runtime-delta` 21.0.7,
  aussi Java global) ou Java 25 (`java-runtime-epsilon` 25.0.1) ; le
  `jre-legacy` 1.8.0_202 est présent mais non référencé par ces instances.
- Les composants `mmc-pack.json` réels sont `org.lwjgl3`, `net.minecraft`,
  `net.fabricmc.intermediary`, `net.fabricmc.fabric-loader` et
  `net.neoforged` ; aucun Forge ni Quilt dans cette installation.

## 2. Matrice de parité Prism Launcher / launcher Rust

Légende des priorités : **P0** indispensable pour copier l'installation,
**P1** écart fonctionnel majeur, **P2** confort/parité, **P3** finition.
Légende d'état : **Fait**, **Partiel**, **Absent**. Les chemins sont relatifs à
`launcher/` ; par raccourci, `ui/…`, `app.rs`, `backend.rs`, `state.rs`,
`i18n.rs` désignent `crates/launcher-ui/src/…`, et `lib.rs` désigne
`crates/launcher-core/src/lib.rs`.

### 2.1 Instances, import, groupes, icônes

| Fonctionnalité | Prism Launcher | Launcher Rust (état + code) | Prio | Action recommandée |
|---|---|---|---|---|
| Catalogue, création, renommage, duplication, suppression, recherche, notes | CRUD complet, notes, tri par temps de jeu, statistiques | **Fait/partiel** — CRUD, notes, recherche (nom/version/loader/groupe), tri `last_used` puis nom : `crates/launcher-core/src/instances.rs`, `instance.rs`, `crates/launcher-cli/src/main.rs`, `crates/launcher-ui/src/app.rs`, `ui/sidebar.rs`. Pas de temps de jeu cumulé ni tri playtime ; le dialogue de création UI n'expose ni groupe, ni icône, ni notes (`ui/dialogs.rs`, `state.rs`). | P2 | Ajouter durée/temps de jeu et tri Prism ; exposer groupe/icône/notes à la création et à l'édition. |
| Import instance Prism/MultiMC unitaire | Dossier `instances/<nom>/` (`instance.cfg`, `mmc-pack.json`, `minecraft/`) | **Fait/partiel** — `InstanceManager::import_prism` (`crates/launcher-core/src/instances.rs`) lit `name`, `MaxMemAlloc`, `JvmArgs`, `group`, `notes`, `iconKey` et mappe Fabric/Quilt/Forge/NeoForge (LiteLoader mémorisé mais non relancé) ; copie `minecraft/` avec exclusions credentials/logs/libs/versions/assets/runtime. **Pertes** : `ManagedPack*`, `JavaPath`/`OverrideJavaLocation`, `instgroups.json` ignorés ; `iconKey=modrinth_*` non résolu (les WebP sont dans `icons/` racine) ; sans `MaxMemAlloc` ⇒ 2 048 Mio au lieu du global Prism 4 096 (4/9 cas ici). | P1 | Lire et conserver ces clés ; résoudre `icons/<iconKey>.webp` ; utiliser le max mémoire global Prism en repli ; tests sur fixtures Prism réelles. |
| Import complet de la racine Prism / en masse | Racine complète : instances, groupes, icônes, Java, méta/libs/assets | **Absent dans le code actuel — en cours / prévu vague 1** (sous-agents). Aujourd'hui : import seulement instance par instance (`import_prism`), `.minecraft` ou ZIP ; `InstanceManager::list` exige `instances/<id>/instance.json` (`instances.rs`). Pointer `--dir` sur la racine Prism ne liste donc rien et l'UI créerait `instances/1.20.1`. | P0 | Vague 1 : assistant d'import racine multi-sélection, mapping complet, réutilisation/copie sans aucun secret (`accounts.json`, `accounts/`, `launcher_accounts.json`, tokens, logs, cache), rapport de conflits. |
| Groupes | `instgroups.json`, arborescence/affichage, assignation UI | **Partiel** — champ libre `group` par instance (`instance.rs`, `instances.rs`), import `group=` d'`instance.cfg`, `--group` CLI, badge et recherche UI (`ui/sidebar.rs`, `state.rs::InstanceSummary::matches`). Pas de lecture/écriture d'`instgroups.json`, pas d'édition UI ni de filtre par groupe. | P2 (import vague 1) | Parser/écrire `instgroups.json`, proposer filtre/arbre et assignation dans l'UI. |
| Icônes | WebP dans `icons/`, icône de pack/serveur, sélecteur | **Partiel** — champ `icon` stocké/importé (`instance.rs`, `instances.rs`), copie seulement un `icon.png` ou un chemin relatif présent dans le dossier d'instance ; l'UI ne rend jamais d'image (initiales : `ui/sidebar.rs::instance_row`, `ui/mod.rs::instance_icon`) ; pas de sélecteur ; WebP racine non lus. | P2 (import vague 1, rendu vague 2) | Décoder WebP/PNG, résoudre `iconKey`, sélecteur d'icône, repli initiales. |
| Dossiers de jeu personnalisés, instances liées | Dossiers personnalisés, instances liées, partage de mods | **Partiel** — `Instance.dir` relatif imposé sous `instances/<id>/` et validé (`instance.rs`), affiché non modifiable (`ui/settings.rs`) ; pas d'instances liées ni de dossier de mods central ; import ZIP force `dir=game`. | P3 | Éditer/choisir le dossier de jeu si le besoin apparaît, sinon documenter la limite. |
| Import/export ZIP d'instance | Export/import d'instance ou de modpack | **Fait/partiel** — `export_zip` (`instances.rs`) archive portable sans credentials (exclut `launcher_*`, `*credential*`, `usercache.json`, `authlib-injector.jar`, logs/natives/cache/crash) ; `import_zip` avec staging et protection zip-slip ; imports Prism et `.minecraft`. Pas d'export `.mrpack`, pas de sauvegarde planifiée, pas d'import ZIP de monde depuis l'UI. | P1/P2 | Vague 1 : import racine et sauvegardes ; vague 2 : export de packs et restauration. |

### 2.2 Versions, loaders, mods et packs

| Fonctionnalité | Prism Launcher | Launcher Rust (état + code) | Prio | Action recommandée |
|---|---|---|---|---|
| Versions Minecraft | Toutes versions publiées et composants | **Fait/partiel** — manifeste Mojang et héritage (`crates/launcher-core/src/install.rs`, `meta/`) ; chaque instance porte sa version (`Instance.mc_version`), défaut 1.20.1 (`lib.rs::SUPPORTED_VERSION`). La CLI `install` et `verify` restent figées sur 1.20.1 (`crates/launcher-cli/src/main.rs`). | P2 | Ajouter `--version` à `install`/`verify` et une liste des versions disponibles. |
| Loaders Fabric, Quilt, Forge, NeoForge | Installation, versionnés, par instance | **Fait (cœur/UI) / partiel CLI** — `crates/launcher-core/src/loader/mod.rs` : Fabric/Quilt par profils meta+Maven, Forge/NeoForge par installateur officiel Java, `ensure_base_runtime`, `verify_loader`, `list_loader_versions`. L'UI crée/installe le loader et le réinstalle au lancement si absent (`app.rs::apply_loader_change`, `backend.rs::create_instance_flow`, `launch_flow`). **Écarts** : `launcher instances create --loader` ne fait que stocker la chaîne, et `launcher run --instance` **ignore le loader** (lance la version de base, `run_command`) ; l'installateur Forge/NeoForge (`loader/mod.rs::detect_java`) ignore `settings.java_path` ; LiteLoader non relancé ; pas de liste déroulante des versions dans l'UI. | P1 (P0 pour la CLI `run`) | Factoriser le chemin de lancement UI/CLI (installation + profil loader), utiliser `java_path` pour les installateurs, proposer les versions via `list_loader_versions`. |
| Recherche/installation de mods Modrinth/CurseForge, versions compatibles, dépendances | Modrinth, CurseForge, import local, dépendances obligatoires/optionnelles | **Fait/partiel** — `mods/modrinth.rs` (sans clé), `mods/curseforge.rs` (clé API requise : réglages ou `MCRS_CURSEFORGE_API_KEY`/`CURSEFORGE_API_KEY`), `mods/mod.rs`, `ui/mods.rs`, `backend.rs::install_mod_flow` : versions compatibles version+loader, dépendances Modrinth obligatoires (optionnelles désactivées en UI). CurseForge sans résolution de dépendances ni mises à jour ; pas de jeton Modrinth ; pas d'import d'un jar local par fichier (scan seulement). | P1/P2 | Dépendances et MAJ CurseForge, bascule dépendances optionnelles, import local de jar, jeton Modrinth optionnel. |
| Activation/désactivation/suppression des mods locaux, conflits | Activer/désactiver/supprimer, métadonnées, conflits/incompatibilités | **Fait/partiel** — scan jars/dossiers et métadonnées Fabric/Quilt/Forge, renommage `.disabled`, suppression (`mods/local.rs`), onglet Local UI (`ui/mods.rs`, `backend.rs`). La détection de doublons/dépendances manquantes existe en cœur (`detect_conflicts`, `ModsManager::conflicts`) mais n'est pas exposée dans l'UI. | P2 | Afficher conflits et dépendances manquantes ; ajouter l'import de mod local. |
| Mises à jour de mods | Par mod et par pack, journal/rollback | **Partiel** — lockfile `.mcrs/mods.lock.json` (`mods/lock.rs`), mise à jour Modrinth uniquement (`ModsManager::update_modrinth`, bouton UI via `backend.rs::update_mods`) ; pas de suivi ni MAJ CurseForge, pas de rollback. | P1/P2 | Suivi des fichiers CurseForge, MAJ par mod et journal/rollback. |
| Modpacks gérés (`.mrpack`, `ManagedPack*`) | Installation, suivi de version, mise à jour des packs Modrinth | **Absent** — `ManagedPack*` ignorés à l'import Prism ; `mods` gère les mods individuels et les packs ressource/shader (`install_modrinth_pack` vise ressource/shader, pas `.mrpack`) ; `mrpack/modrinth.index.json` et overrides non lus, pas de MAJ de pack (4/9 instances observées sont concernées). | P1 | Vague 2/3 : lire/installer `.mrpack` (index + overrides), conserver `ManagedPack*`, suivre version/hash et mettre à jour le pack. |
| Resource packs et shaders | Recherche/installation, activation, options shaders, sélection en jeu | **Fait/partiel** — recherche/installation Modrinth/CurseForge dans `resourcepacks/` et `shaderpacks/` (`ui/mods.rs`, `backend.rs`, `mods/mod.rs`), scan local, activation `.disabled`, suppression. Ne touche pas `options.txt` (sélection en jeu) ni aux options shaders, pas de prévisualisation. | P2 | Éditer `options.txt` (`resourcePacks`, `incompatibleResourcePacks`), options shaders, import local. |

### 2.3 Mondes, captures, serveurs, journaux

| Fonctionnalité | Prism Launcher | Launcher Rust (état + code) | Prio | Action recommandée |
|---|---|---|---|---|
| Mondes, sauvegardes, restauration | Gestion complète des mondes (copie, sauvegarde, import/export, restauration) | **Partiel** — la page Sauvegardes liste seulement les noms de dossiers `saves/` (`ui/backups.rs`, `app.rs::load_worlds`), ouvre le dossier et importe/exporte l'instance en ZIP. Côté CLI, `launcher java info/import/export` délègue à `mcrs-java` externe (README : 1.20.1 / DataVersion 3465 seulement), absent de l'UI. **Mondes/captures : en cours / prévu vague 1** (sous-agents). | P1/P2 | Vague 1 : UI de sauvegarde/restauration/import/export de monde sûre (ZIP, métadonnées `level.dat`) ; vague 2 : hors 1.20.1 et sauvegardes planifiées. |
| Captures d'écran | Galerie, ouvrir, supprimer, copier | **Absent dans le code actuel — en cours / prévu vague 1** (sous-agents). L'import Prism unitaire copie `screenshots/` avec le dossier `minecraft/`, mais l'UI ne les liste pas. | P2 | Vague 1/2 : galerie, ouverture, suppression, export. |
| Liste des serveurs (`servers.dat`) | Liste des serveurs, ajout/suppression, connexion directe | **Absent dans le code actuel — en cours / prévu vague 1** (liste `servers.dat` par sous-agents). `servers.dat` n'est jamais lu ; les variables `quickPlay*` sont vidées (`launch.rs`) et `has_quick_plays_support=false` (`meta/rules.rs`). | P2 | Vague 1 : parser/lister `servers.dat` (sans copier de secret) ; vague 3 : lancement direct/quick play. |
| Journaux et console live | Console live, logs, recherche/partage, historique | **Fait/partiel** — flux `broadcast` de `launch.rs::spawn_game`, console UI bornée à 2 000 lignes avec coloration, effacer, autoscroll et arrêt (`ui/console.rs`, `state.rs`), écriture de `game/logs/latest.log` (stdout/stderr, écrasé à chaque lancement), arrêt propre. Pas de recherche/filtre/copie/partage, pas de logs du launcher à la racine ni de visionneuse de crash-reports. | P2 | Recherche/copie/export de logs, rotation, accès aux crash-reports et logs launcher. |

### 2.4 Comptes, Java, lancement, réglages globaux, UI

| Fonctionnalité | Prism Launcher | Launcher Rust (état + code) | Prio | Action recommandée |
|---|---|---|---|---|
| Comptes | Multi-comptes Microsoft/hors ligne, compte par instance, skins | **Partiel** — pseudo hors ligne par instance (`instance.rs`, validation 3–16 alphanumérique/underscore), **un seul** compte Microsoft par device code OAuth (`auth/microsoft.rs`, client ID personnel requis dans les réglages), refresh token en trousseau système ou fichier `accounts/microsoft.json` 0600 ; UI Comptes + radio hors ligne/Microsoft dans Vue d'ensemble ; CLI `accounts list/login/logout` mais `run` reste toujours hors ligne. Pas de multi-comptes, compte par instance, skin ni authlib-injector ; les comptes Prism ne sont jamais copiés. | P1 (vague 3) | Multi-comptes et compte par instance, aligner la CLI sur le compte Microsoft, skins/authlib optionnels ; continuer à exclure strictement les credentials Prism. |
| Java / JRE locaux et téléchargement auto | JRE locaux multiples, Java par instance, téléchargement/switch auto | **Fait/partiel** — `crates/launcher-core/src/jre.rs` : priorité `java_path` des réglages → JRE local sous `<données>/java/<composant>/bin/java` (version exacte puis supérieure) → téléchargement Mojang vérifié SHA-1 (`all.json`, composants 8/16/17/21/25, marqueur `.mcrs-complete`) → repli PATH. **Écarts** : pas de Java par instance (`JavaPath` Prism ignoré à l'import), l'installateur Forge/NeoForge ignore `java_path` (`loader/mod.rs::detect_java`), JRE locaux Prism non repris aujourd'hui — **en cours / prévu vague 1** (sous-agents). | P1/P2 | Vague 1 : importer/déclarer les JRE locaux Prism ; vague 3 : Java par instance, `java_path` pour les installateurs, vérification `java -version` après téléchargement. |
| Mémoire, arguments, résolution | Overrides par instance + défauts globaux (min/max, préréglages JVM, plein écran, env/commandes) | **Fait/partiel** — `Instance.memory_mb`, `width`/`height`, `jvm_args`, `game_args` (`instance.rs`, `launch.rs` avec `-Xmx`, `-Xms min(mémoire,512)`, substitution `${resolution_width/height}` et feature `has_custom_resolution`), UI réglages d'instance (`ui/settings.rs`). Pas de min/max mémoire globaux, préréglages JVM, variables d'environnement, commandes pré/post/wrapper, plein écran/maximisé, ni d'éditeur `options.txt` ; l'import sans `MaxMemAlloc` met 2 048 Mio au lieu de 4 096. | P1/P2 | Aligner la mémoire globale Prism au repli d'import, ajouter l'éditeur `options.txt` et les options avancées par instance. |
| Lancement, arrêt, multi-sessions, lancement rapide | Plusieurs instances en parallèle, quick launch serveur/monde, console, fermeture auto | **Fait/partiel** — UI : `backend.rs::launch_flow` (installation idempotente, loader, Java, natives, rafraîchissement MSA, plan, événements, arrêt SIGTERM puis SIGKILL après 10 s via `launch.rs`), code de sortie non nul = crash ; CLI : `run` toujours hors ligne et sans loader, sur la version de base. Un seul jeu à la fois (`game_slot` dans `backend.rs`), pas de lancement rapide (variables `quickPlay*` vides), ni fermeture auto, ni temps de jeu cumulé. | P0/P1 (CLI) puis P2 (multi-sessions/quick launch) | Unifier le chemin lancement UI/CLI ; autoriser plusieurs sessions si besoin ; ajouter quick play (serveur/monde) et statistiques de jeu. |
| Réglages globaux | Thème, Java auto, mémoire min/max, console, réseau/proxy, etc. | **Partiel** — `crates/launcher-core/src/settings.rs` : `data_dir`, `java_path`, langue fr/en, `microsoft_client_id`, `curseforge_api_key` dans `config_dir/mcrs-launcher/settings.json` (0600, surcharge `MCRS_LAUNCHER_CONFIG`). Pas de thème, proxy, concurrence (16 fixe), mémoire globale, options console ni jeton Modrinth. Côté CLI, `paths_from` (`crates/launcher-cli/src/main.rs`) utilise `--dir` ou `MCRS_LAUNCHER_DIR` ou le défaut et **ignore `data_dir` des réglages** (l'UI le résout via `settings.rs::resolve_root`). | P2/P3 | Compléter les réglages globaux et harmoniser la résolution du dossier de données CLI/UI. |
| Mise à jour du launcher | Updater/paquet de la distribution | **Fait (mécanisme propre)** — `update.rs` : manifeste `latest.json` (version semver, URL, SHA-256), vérification silencieuse au démarrage, bandeau/bouton/redémarrage (`app.rs`, `toolbar.rs`, `about.rs`), CLI `update check` / `apply` (`--url`, `--dest`, `--force`), paquet `scripts/package-launcher.sh`. Pas de canal bêta ni de signature cryptographique. | P3 | Conserver ; tester le packaging, hors priorité de copie Prism. |
| Thème et ergonomie | Thèmes système/clair/sombre, packs d'icônes, géométrie mémorisée, glisser-déposer | **Partiel** — thème sombre fixe egui (`ui/theme.rs`), barre d'outils + liste latérale + onglets, toasts, i18n fr/en (`i18n.rs`), raccourcis Ctrl+1…5, Ctrl+, F5, Échap pour vider la recherche (`app.rs`). Pas de thème clair/système, géométrie non persistée, pas de glisser-déposer, pas de sélecteur de fichier natif (chemins saisis au clavier). | P3 | Vague 2 : thème système, persistance de fenêtre, drag-and-drop d'import. |

## 3. Écarts critiques pour « copier mon installation Prism »

- **P0 — import complet de la racine Prism (en cours / prévu vague 1, non
  livré)** : sans lui, il faut importer les 9 instances une par une ; les
  4 packs Modrinth gérés perdent leurs métadonnées `ManagedPack*`, les 5 icônes
  WebP et les 4 JRE locaux ne sont pas repris, et les groupes/mondes/captures/
  serveurs ne sont pas pris en charge de bout en bout. La base actuelle sait
  importer une instance Prism isolée (fichiers de jeu compris) et le launcher
  retélécharge ensuite libs/assets/Java selon son propre cache.
- **P1 — fidélité de lancement et d'import** : `launcher run --instance`
  ignore le loader (et le compte Microsoft), l'import perd `JavaPath` et
  `ManagedPack*`, la mémoire sans `MaxMemAlloc` tombe à 2 048 Mio au lieu de
  4 096 Mio (4/9 instances), et Forge/NeoForge ne respecte pas `java_path`
  des réglages pour son installateur.
- **P1 — modpacks gérés et mods** : les 4 instances Modrinth gérées ne
  peuvent pas être suivies/mises à jour (`.mrpack` absent) ; mises à jour
  limitées aux mods Modrinth suivis (pas CurseForge), pas de dépendances
  CurseForge.
- **P1 — Java et comptes** : JRE locaux Prism en cours / prévu vague 1, pas de
  Java par instance ; un seul compte Microsoft, pas de compte par instance
  (l'installation observée n'a qu'un compte MSA, mais c'est une fonction Prism
  structurante).
- **P2 — UI Prism** : icônes réelles (actuellement initiales), groupes non
  éditables dans l'UI, captures/serveurs/mondes absents ou minimaux (vague 1
  en cours), `options.txt` non éditable, sélection des packs dans le jeu non
  gérée, journaux sans recherche/partage, pas de multi-sessions ni de lancement
  rapide.
- **Sécurité** : l'import/export actuel exclut déjà `launcher_*`,
  `*credential*`, `usercache.json` et `authlib-injector.jar`
  (`instances.rs::is_credential_file`, `default_exclusions`,
  `import_exclusions`). L'import racine à venir devra en plus exclure
  explicitement `accounts.json`, `accounts/`, les logs et le cache Prism : ne
  jamais copier de token ni de compte.

## 4. Plan de vagues proposé

### Vague 1 — import Prism complet et données de jeu (en cours, sous-agents)

1. **Import racine Prism multi-instances** : scanner `instances/*`, mapper
   `instance.cfg` + `mmc-pack.json` + `ManagedPack*` + `JavaPath`, lire
   `instgroups.json` et `icons/*.webp`, enregistrer/réutiliser les JRE locaux
   de `java/`, proposer réutilisation ou copie de `assets/` et `libraries/`,
   exclure strictement les credentials et secrets.
2. **Mondes, sauvegardes, captures** : lister, importer/exporter et
   sauvegarder/restaurer les mondes par instance (ZIP contrôlé, `level.dat`,
   chemins sûrs) ; galerie de captures (ouvrir/supprimer/exporter).
3. **Serveurs** : lire et afficher la liste `servers.dat` sans la modifier
   dans un premier temps.
4. **Critères de sortie** : import hors réseau de l'installation observée dans
   un dossier temporaire ⇒ 9 instances visibles, versions/loaders corrects,
   4 packs signalés gérés, 4 JRE locaux détectés, aucune entrée de compte/token
   copiée ; tests avec fixtures réelles Prism.

### Vague 2 — interface et parité fonctionnelle quotidienne

- Icônes réelles + sélecteur, groupes (`instgroups.json` ou mapping) avec
  filtre/arbre, temps de jeu et tri Prism, indicateur d'instance lancée.
- Éditeur `options.txt` (résolution, packs de ressources, langue, options
  graphiques), sélection des packs/shader packs, page Java par instance.
- Modpacks gérés `.mrpack` : lecture de `modrinth.index.json` + overrides,
  suivi de version et mise à jour ; page Mods : conflits, dépendances
  optionnelles, import local, dépendances et MAJ CurseForge.
- Journaux : recherche/copie/partage, accès crash-reports ; sauvegardes
  planifiées et restauration ; thème clair/système, géométrie de fenêtre,
  glisser-déposer, sélecteur de fichiers natif.

### Vague 3 — comptes, Java et lancement

- Multi-comptes Microsoft/hors ligne, compte par instance, peaux et
  authlib-injector optionnels ; aligner `launcher run` sur le compte choisi ;
  ne jamais importer les credentials Prism.
- Java par instance, sélection des JRE locaux Prism, `java_path` respecté par
  les installateurs Forge/NeoForge, vérification `java -version` après
  téléchargement ; min/max mémoire globaux et options avancées (env, pré/post,
  wrapper, plein écran).
- Unifier le chemin de lancement UI/CLI (installation, loader, Java, compte),
  lancement rapide serveur/monde (quick play), multi-sessions et fermeture
  automatique, statistiques de jeu.

### Vague 4 — finitions (P3)

LiteLoader legacy si nécessaire, canaux de mise à jour/signature, packs
d'icônes et de thèmes, élargissement des langues, durcissement et tests de
non-régression de l'import Prism.

## 5. Commandes utiles et façons de tester

Commandes vérifiées dans `launcher/README.md` et le code (clap pour la CLI,
`main.rs` pour l'UI) ; **ne pas lancer de compilation lourde pour ce document**
et toujours travailler dans un dossier temporaire isolé, jamais directement
sur la racine Prism.

```sh
cd launcher

# Interface graphique (dossier de données isolé)
cargo run -p launcher-ui -- --dir /tmp/mcrs-test
cargo run -p launcher-ui -- --help

# CLI : --dir est global (ou MCRS_LAUNCHER_DIR)
cargo run -p launcher-cli -- --dir /tmp/mcrs-test instances list
cargo run -p launcher-cli -- --dir /tmp/mcrs-test instances create "Test" \
  --version 1.20.1 --loader "fabric 0.16.9" --memory 4096 --group Test
cargo run -p launcher-cli -- --dir /tmp/mcrs-test instances import \
  "/chemin/vers/PrismLauncher/instances/Bornagen"
cargo run -p launcher-cli -- --dir /tmp/mcrs-test instances export <id> /tmp/export
cargo run -p launcher-cli -- --dir /tmp/mcrs-test instances delete <id> --force
cargo run -p launcher-cli -- --dir /tmp/mcrs-test accounts list
cargo run -p launcher-cli -- --dir /tmp/mcrs-test run --instance <id> --offline-user Steve
cargo run -p launcher-cli -- update check
cargo run -p launcher-cli -- --dir /tmp/mcrs-test install --verify

# Tests et qualité annoncés par le README (non exécutés pendant cet audit)
cargo test --workspace
cargo clippy --workspace --all-targets
cargo build --release
```

- **Chemins et variables** : dossier de données par défaut
  `dirs::data_dir()/mcrs-launcher`, surchargé par `MCRS_LAUNCHER_DIR` ou
  `--dir` ; côté UI, `settings.json::data_dir` s'insère après
  `MCRS_LAUNCHER_DIR` (priorité `--dir` > env > réglages > défaut) ; côté CLI,
  `--dir` > `MCRS_LAUNCHER_DIR` > défaut (`paths_from` ignore `data_dir`).
  Réglages : `dirs::config_dir()/mcrs-launcher/settings.json`, surchargeables
  par `MCRS_LAUNCHER_CONFIG`.
- **Import Java** : `launcher java info|import|export` nécessite le binaire
  séparé `mcrs-java` (`cd tools/mcrs-java && cargo build --release -p mcrs-java`,
  ou `--mcrs-java`, `MCRS_JAVA_BIN`, binaire à côté du launcher) ; seuls les
  mondes 1.20.1 (DataVersion 3465) sont annoncés par le README.
- **Environnement utile** : `MCRS_JAVA_BIN` (CLI `java`), `MCRS_JAVA` /
  `JAVA_HOME` (installateurs Forge/NeoForge), `MCRS_CURSEFORGE_API_KEY`,
  `MCRS_UPDATE_URL` (ou `MCRS_RELEASE_MANIFEST_URL` à la compilation).
- **Raccourcis UI** : Ctrl+1…5 (Vue d'ensemble, Mods, Journaux, Réglages
  instance, Sauvegardes), Ctrl+, (réglages globaux), F5 (vérifier la mise à
  jour), Échap (vider la recherche d'instances). L'UI utilise le backend wgpu
  (GPU ou Lavapipe requis, cf. README).
- **Sécurité de test** : ne jamais pointer `--dir` ou `MCRS_LAUNCHER_DIR` sur
  la racine Prism réelle (le launcher y créerait son `instances/1.20.1` et
  écrirait son `instance.json`) ; copier ou utiliser une racine temporaire.
  Les fixtures hors ligne sont dans
  `crates/launcher-core/tests/fixtures/` (manifestes, JRE, OAuth, loaders,
  mods) ; `cargo run -p launcher-core --example golden_plan` régénère le
  golden de ligne de commande 1.20.1.
