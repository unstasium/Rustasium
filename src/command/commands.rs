// command/commands.rs — Enregistrement des commandes (équivalent
// `net.minecraft.server.commands.Commands.register`) + exécuteurs sur `App`.
//
// Commandes implémentées (syntaxe Vanilla 1.20.1) :
//   /gamemode <survival|creative|adventure|spectator> [joueur]
//   /teleport <location> | /teleport <targets> <location>
//     [<rotation> | facing <facingLocation> | facing entity <facingEntity>
//     [<feet|eyes>]] | /teleport <destination>  (alias `/tp`)
//   /give <joueur> <item> [nombre]
//   /summon <entité> [x y z] [<nbt SNBT>]
//     (+ extension /summon item <item> [nombre] [x y z])
//   /effect give|clear ...
//   /time set <day|noon|night|midnight|<ticks>>, /time add <ticks>,
//   /time query <daytime|gametime|day>
//   /weather <clear|rain|thunder> [durée]
//   /kill [joueur]
//   /setblock <x> <y> <z> <bloc>[<états>]{<nbt>} [destroy|keep|replace]
//   /fill <x1> <y1> <z1> <x2> <y2> <z2> <bloc>[<états>]{<nbt>}
//     [replace [<prédicat>]|keep|outline|hollow|destroy]
//   /clone <begin> <end> <destination>
//     [replace|masked|filtered <prédicat>] [force|move|normal]
//     (+ `from <dim>` / `to <dim>` : seule la dimension chargée est acceptée)
//   /locate structure <structure>, /locate biome <biome>
//   /gamerule <règle> [valeur]
//   /clear [<targets> [<item> [<maxCount>]]], /help [commande], /seed
//   /execute … (sous-ensemble, voir ci-dessous)
//   /particle <nom> [pos] [delta] [speed] [count] [normal|force] [viewers]
//   /tag <targets> add|remove <nom> | /tag <targets> list
//   /data get|merge|remove|modify <block|entity|storage> …
//   /team list|add|remove|empty|join|leave,
//   /team modify <team> displayName|prefix|suffix|collisionRule|color|
//     friendlyFire|seeFriendlyInvisibles|nametagVisibility|
//     deathMessageVisibility …
//   /bossbar add|remove|list|set|get … (BossBarCommands 1.20.1)
//   /tellraw <targets> <message> (TellRawCommand)
//   /item replace block|entity … / item modify block|entity … (ItemCommands)
//   /damage <target> <amount> [<damageType> [at <location>|by <entity>
//     [from <cause>]]] (DamageCommand)
//   /ride <target> mount <vehicle> | /ride <target> dismount (RideCommand)
//   /warden_spawn_tracker clear | set <warning_level 0..4>
//     (WardenSpawnTrackerCommand ; tracker du joueur local partagé entre
//     tous les hurleurs sculk, synchronisé avec le `World` et persisté)
//   /schedule function <name> <time> [append|replace] ;
//     /schedule clear <function> (ScheduleCommand)
//   /reload (ReloadCommand)
//   /say <message>, /me <action>, /msg|/tell|/w <targets> <message>
//     (SayCommand, EmoteCommands, MsgCommand)
//   /list [uuids] (ListPlayersCommand ; un seul joueur local, max 8)
//   /trigger <objective> [add|set <value>] (TriggerCommand + verrou
//     `Score.locked` et `/scoreboard players enable`)
//   /recipe give|take <targets> <recipe|*> (RecipeCommand ; livre du joueur)
//   /datapack list [available|enabled] | enable <nom> [first|last|before|after
//     <existant>] | disable <nom> (DataPackCommand)
//   /defaultgamemode <gamemode> (DefaultGameModeCommands)
//   /stopsound <targets> [* <sound> | <source> [<sound>]] (StopSoundCommand)
//   /spreadplayers <center> <spreadDistance> <maxRange> [under <maxHeight>]
//     <respectTeams> <targets> (SpreadPlayersCommand)
//   /spectate [<target> [<player>]] (SpectateCommand ; caméra détachée sur
//     l'entité ciblée, un seul joueur local)
//   /return <valeur> (ReturnCommand) ; /debug start|stop|function
//     (DebugCommand)
//   /raid start|stop|check|sound|spawnleader|setomen|glow (RaidCommand)
//   /save-all [flush], /save-off, /save-on (SaveAllCommand/SaveOn/SaveOff)
//   /teammsg <message> | /tm (TeamMsgCommand)
//
// Commandes Vanilla 1.20.1 encore non portées : les commandes
// d'administration serveur (/kick, /ban, /op…) et les commandes de
// diagnostic serveur (/jfr, /perf, /reset-chunks, /debug path…).
//
// ── `/raid` (RaidCommand) ───────────────────────────────────────────────────
// `start <omenlvl>` crée le raid au centre du village le plus proche
// (`RaidManager::nearby_raid` cherche l'actif à moins de 96 blocs, comme
// `Raids.getNearbyRaid`), `stop` l'arrête, `setomen` fixe le niveau (≤ 5),
// `glow` applique `Glowing` 1000 ticks amp. 1 aux raiders du raid,
// `spawnleader` invoque un pillard capitaine à bannière funeste, `sound`
// joue `event.raid.horn` pour le composant `local`, `check` affiche les deux
// messages Vanilla. Écarts documentés : `health_of_living_raiders` utilise
// les PV maximaux des raiders listés (les dégâts des entités ne sont pas
// synchronisés dans l'état pur du raid) ; `start 0` est refusé (un raid à
// niveau 0 ne démarre pas dans `Raid::begin`) ; le centre du village suit
// `village_center_near` (approximation POI existante) ; les messages
// d'échec passent par le retour d'erreur rouge du chat.
//
// ── `/save-all`, `/save-off`, `/save-on` ────────────────────────────────────
// `save-all [flush]` affiche les deux messages Vanilla puis appelle
// `App::save_world` en synchrone (`flush` sans effet, pas de file disque) ;
// `save-off`/`save-on` basculent `App::no_save` (`ServerLevel.noSave`), que
// respecte l'autosave périodique de l'App (`App::tick_autosave`, toutes les
// 6000 ticks serveur comme `MinecraftServer.AUTOSAVE_INTERVAL`) ;
// `/save-all` force toujours l'écriture comme Vanilla
// (`saveAllChunks(..., force = true)`).
//
// ── `/teammsg` / `/tm` (TeamMsgCommand) ─────────────────────────────────────
// `chat.type.team.sent` (`-> [équipe] <joueur> message`) si le joueur
// appartient à une équipe du scoreboard, sinon `commands.teammsg.failed.noteam`.
// Écart documenté : mono-joueur, seul le joueur local reçoit le message
// (aucune destination distante).
//
// ── `/return` (ReturnCommand) ───────────────────────────────────────────────
// `return <valeur>` : renvoie la valeur comme compteur d'exécution et, quand
// la commande s'exécute dans une fonction différée, abandonne les commandes
// restantes de cette fonction et de ses appels imbriqués (`call`/`depth`,
// comme `ServerFunctionManager.ExecutionContext.abortCurrentDepth`) sans
// toucher aux autres appels ni à l'appelant. Écart documenté : les fonctions
// sont dépliées au tick suivant (`World::tick`), donc la valeur de retour
// n'est pas encore propagée comme résultat immédiat du `/function` appelant.
//
// ── `/debug` (DebugCommand) ─────────────────────────────────────────────────
// `/debug start` et `/debug stop` : profileur de ticks réel (durée écoulée,
// compteur de ticks du monde, ticks/seconde), messages et code de retour
// Vanilla (`commands.debug.started`/`alreadyRunning`/`notRunning`/`stopped`).
// `/debug function <nom|#tag>` : exécution **synchrone** des fonctions avec
// trace (DebugCommand.Tracer + ServerFunctionManager.TraceCallbacks) :
//   - chaque commande tracée imprime `[C] <commande>`, puis ` -> <résultat>`
//     sur la même ligne (`onCommand` + `onReturn`) ; un message de la commande
//     passe par `sendSystemMessage` (`[M] …`, qui coupe la ligne en cours) et
//     le retour s'imprime alors `[R = <résultat>] <commande>` ;
//   - un `/function` imbriqué est différé comme dans `ServerFunctionManager`
//     (`delayFunctionCall`) : la ligne rend ` -> 0`, puis `[F] <id> size=<n>`
//     et ses commandes suivent à la profondeur +1 ; `/return` abandonne les
//     commandes restantes de la profondeur courante sans toucher l'appelant ;
//   - une erreur de commande s'imprime `[E] <message>` à la profondeur +1 et
//     n'interrompt pas les lignes suivantes de la même fonction ;
//   - fichier `debug/debug-trace-<horodatage>.txt` (même format de nom
//     `Util.getFilenameFormattedDateTime`), messages de succès
//     `commands.debug.function.success.single|multiple`, code de retour =
//     nombre de commandes exécutées (`ExecutionContext.runTopCommand`).
// Écarts documentés : le dossier `debug/` est créé sous `saves/<monde>/debug/`
// (ou `saves/debug/` hors monde actif) au lieu de la racine du serveur ; la
// trace est écrite depuis un tampon mémoire en fin d'exécution (pas de
// `PrintWriter` en flux) ; `/debug function` imbriqué dans une trace rapporte
// `commands.debug.function.noRecursion` au traceur sans exécuter la fonction.
//
// ── `/attribute` (AttributeCommand) ─────────────────────────────────────────
// `attribute <target> <attribute> get [<scale>]`, `base set <value>`,
// `base get [<scale>]`, `modifier add <uuid> <name> <value> add|multiply|
// multiply_base`, `modifier remove <uuid>`, `value get <uuid> [<scale>]`.
// Cible : joueur local ou un mob vivant (bateau/wagonnet refusé avec
// `commands.attribute.failed.entity`) ; attributs du registre `Attributes.java`
// (`entity::attributes`) ; messages et compteurs `(int)(valeur × échelle)`
// Vanilla. La base/modificateurs sont persistés (natif `entities.json` /
// `player.json` ; NBT Java `Attributes` importé et exporté pour les mobs,
// importé pour le joueur — l'export Java du joueur conserve son NBT brut
// d'origine). Écarts documentés : les
// modificateurs transitoires (équipement/effets) ne figurent pas dans la
// carte d'attributs mais sont inclus dans `get` (armure/robustesse joueur,
// Force/Faiblesse, Vitesse/Lenteur, Health Boost) ; `attack_damage` et
// `attack_speed` du joueur sont consommés par la mêlée, les véhicules, la
// recharge d'attaque et l'indicateur du HUD (`App::player_attack_damage` /
// `player_attack_speed`, bonus d'arme ajouté par-dessus l'attribut) ; `luck`
// alimente `Player.getLuck()` (attribut + effets Luck/Unluck), consommé par
// la pêche (`FishingHook`), le butin des conteneurs à l'ouverture et le
// brossage des blocs suspects. Les groupes d'UUID plus courts que
// la forme canonique sont acceptés comme `UUID.fromString`.
//
// ── `/execute` : sous-ensemble porté ────────────────────────────────────────
// Porté : `as`, `at`, `positioned <pos>`, `positioned as <targets>`,
// `positioned over <heightmap>`, `positioned in <dimension>`,
// `rotated`, `rotated as <targets>`, `on <relation>` (vehicle, owner,
// attacker, controller, leasher, target, origin, passengers),
// `summon <entity>`, `facing <pos>`, `facing entity <targets> <feet|eyes>`,
// `align`, `anchored`, `run`,
// `store result|success score|block|entity|storage <…> <path> <type> <scale>`,
// `store result|success bossbar <id> value|max`,
// et `if|unless` pour `block` (prédicat de bloc), `biome`, `loaded`,
// `dimension`, `blocks` (`all`/`masked`, états **et** block entities),
// `entity`, `score` (`=`,`<`,`<=`,`>`,`>=`,`matches`), `data` et
// `predicate <id>` (prédicats `predicates/*.json` des data packs).
// Sélecteurs : `@s`, `@p`, `@a`, `@r`, `@e` (joueur, mobs, bateaux,
// wagonnets) et options `type`, `limit`, `sort`, `distance`, `x/y/z/dx/dy/dz`,
// `name`, `gamemode`, `level`, `tag` ; une option inconnue est refusée.
// Limites du modèle (pas de simulation) :
//   · `as`/`at`/`positioned as`/`rotated as`/`facing entity`/`on` sont des
//     `fork` multi-entités fidèles à Brigadier : chaque entité retenue par le
//     sélecteur devient une source séparée, les conditions `if`/`unless` sont
//     évaluées par source, les commandes s'exécutent une fois par source et
//     les résultats (et `store`) sont cumulés/appliqués par source ; les
//     entités adressables restent le joueur local, les mobs vivants, les
//     bateaux et les wagonnets ;
//   · `positioned in <dimension>` (alias de `in <dimension>`, la syntaxe
//     Vanilla 1.20.1) : la dimension est résolue via `world.dimension_key`
//     (Overworld/Nether/End ou clé custom du monde chargé). Le moteur ne
//     charge qu'un `World` à la fois : une dimension différente échoue
//     explicitement (`Cannot execute in dimension …`) au lieu d'exécuter dans
//     le niveau courant. Même dimension = position/rotation inchangées
//     (`withLevel` est un no-op), donc aucune mise à l'échelle x/z à appliquer ;
//     les coordonnées moteur sont déjà locales à la dimension
//     (`y = y_vanilla + 64`, cf. `Dimension::to_local_y`) ;
//   · `on <relation>` : pour le joueur local, `vehicle` lit
//     `PlayerPhysics.riding` ; `attacker`/`target`/`leasher`/`origin` n'ont
//     pas de champ moteur pour le joueur (fork vide comme Vanilla quand la
//     relation est absente). Pour un véhicule, `passengers` (fork un-à-plusieurs
//     des sièges : id `0` = joueur local, id `index + 1` = mob vivant) et
//     `controller` sont représentables, et `leasher` pour un cheval attaché
//     (`Mob.leash`) ; un wagonnet n'expose pas de lacet, donc `at`/`facing`
//     sur lui ne s'exécute pas. Pour un mob : `owner` résout le propriétaire
//     s'il est le joueur local (UUID local/importé), `vehicle` lit `ai.riding`
//     ou un siège de bateau/wagonnet (passager `index + 1`), `passengers`
//     (plusieurs passagers), `controller` et `leasher` sont portés ;
//     `attacker`/`target`/`origin` restent absents (pas de champ moteur
//     générique) ;
//   · `summon <entity>` crée un mob (`MobKind`) à la position de la source et
//     fork sur lui ; `/summon <entity> <pos> <nbt>` lit un compound SNBT
//     (champs `Entity`/`Mob`/variantes/équipement/`Health`/`Rotation`/`Motion`).
//     L'armor stand (`minecraft:armor_stand`) est porté via
//     `armor_stand_from_java` (position de commande, NBT `Rotation`/`Motion`/
//     `Pose`/équipement/flags/`CustomName`, UUID aléatoire si absent) ; les
//     autres entités non-mobs hors extension (`item`) échouent avec
//     `commands.summon.failed` (au lieu de l'erreur de registre au parse) ;
//   · `if predicate <id>` : charge `data/<ns>/predicates/**/*.json`
//     (`DataPackRegistry::predicates`) et évalue avec le moteur de prédicats
//     d'advancements (`location_check`/`LocationPredicate`,
//     `entity_properties` `entity: this`/`EntityPredicate`, `block_state_property`,
//     `all_of`/`any_of`/`inverted`, conditions racine en tableau). Contexte
//     `COMMAND` : `ORIGIN` = position de la source, `THIS_ENTITY` = entité
//     source (joueur ou mob). Les conditions dont le paramètre manque
//     (`match_tool`, `killed_by_player`, `damage_source_properties`,
//     `weather_check`, `time_check`, `value_check`, `reference`,
//     `random_chance*`, `table_bonus`, `survives_explosion`) et les champs
//     inconnus rendent faux (aucun faux positif). Prédicat absent ou JSON
//     invalide (ignoré au chargement, consigné dans `issues`) ⇒ erreur
//     `Unknown predicate: <id>` ;
//   · `if loaded <pos>` : le chunk existe-t-il (Vanilla exige aussi
//     `ENTITY_TICKING` + entités chargées) ;
//   · `if biome <pos> <biome>` : biome réel du générateur (`biome_at_quart`),
//     tag de biome résolu par `BiomeTags` (registre de tags limité) ;
//   · `if dimension <dimension>` : comparaison avec la clé du niveau courant
//     (un identifiant valide mais non chargé est simplement faux) ;
//   · `store … block|entity|storage` écrit avec `NbtPath.set` : `entity`
//     cible échoue comme `/data modify entity` sur le joueur (erreur avalée
//     par le callback Java), et `block` ne garde que les champs du NBT fidèle
//     des block entities (`block_entity_from_nbt`) — une clé inconnue est
//     perdue à l'écriture ;
//   · `if blocks` compare les **états** et les block entities présents
//     (`block_nbt_in`, NBT sans métadonnées) ; un block entity non stocké par
//     le moteur compte comme absent ;
//   · `anchored` ne déplace que l'origine des coordonnées `^` (l'offset des
//     yeux sert aussi aux `~` relatives, cf. `player_pose`).
//
// ── `/tellraw` ──────────────────────────────────────────────────────────────
// `ComponentArgument` + `components::from_json` (styles, couleurs, `translate`
// avec `with`/`fallback`, `extra`, `hoverEvent`/`clickEvent` exposés sur
// `TextSegment`). `ComponentUtils.updateForEntity` est simulé avant rendu :
// `selector` (noms verts, séparateur gris « , » ou `separator`), `score`
// (`name`/`objective`, `*` = joueur cible, valeur vide si absent), `nbt`
// (`block`/`entity`/`storage`, chemin `NbtPath`, `interpret`, `separator`).
// `nbt` `entity` résout le joueur local et les mobs vivants
// (`mob_data_nbt` : `Entity.saveWithoutId`, même sérialiseur que `/data get
// entity`) ; les `clickEvent`/`hoverEvent` sont conservés dans `TextSegment`
// mais le chat n'affiche que texte/couleurs/styles.
//
// ── `/item` (ItemCommands) ──────────────────────────────────────────────────
// `replace block|entity … with <item> [count]`, `from block|entity …
// [modifier]` et `modify block|entity … <modifier>` ; noms de slots exacts de
// `SlotArgument` (`container.N`, `hotbar.N`, `inventory.N`, `enderchest.N`,
// `villager.N`, `horse.N`, `weapon(.mainhand|.offhand)`, `armor.*`,
// `horse.saddle/armor/chest`). `horse.chest` (499) reste sans slot comme en
// 1.20.1 (`AbstractHorse.getSlot` renvoie `SlotAccess.NULL`) ; `horse.N`
// exige un coffre équin équipé. Équipement des mobs (mains/armure), selle,
// armure et coffre de cheval, inventaire Ender (table `App::ender_chests`).
// Les modificateurs d'item viennent de `data/<ns>/item_modifiers/**` ; fonctions
// portées : `set_count` (`count` nombre/constante/uniforme, `add`),
// `set_name`, `set_lore` (`lore`, `replace`), `set_damage` (`damage`, `add`),
// `set_enchantments` (`enchantments`, `add`), `enchant_randomly` (liste
// blanche optionnelle), `enchant_with_levels` (`levels`, `treasure`),
// `set_potion` (`id`) et `set_nbt` (fusion des champs connus d'`ItemMeta` via
// SNBT). Écarts : `conditions` d'un modificateur non évaluées (no-op),
// autres fonctions en erreur explicite (`copy_*`, `set_contents`…) ; un
// `set_nbt` dont les clés ne sont pas modélisées par `ItemMeta` perd ces
// clés (pas de compound brut dans le modèle) ; le lore et le nom conservent
// le texte résolu des composants sans styles fins (italique/couleur de
// composant) ; `meta` d'item préservée pour joueur/
// Ender/mob/block entity, non portée pour selle/armure/stockage de cheval ;
// un bloc conteneur sans block entity au registre (ex. `/setblock … chest`
// sans NBT) reçoit un état par défaut à la première utilisation par `/item`.
//
// ── `/damage` (DamageCommand) ───────────────────────────────────────────────
// `target` entité unique, `amount` flottant ≥ 0, `damageType` du registre
// `DamageTypes.java` (44 types), `at <location>` / `by <entity> [from
// <cause>]`. Joueur : armure/EPF/Résistance, durabilité d'armure, gamerules
// `fireDamage`/`fallDamage`/`freezeDamage`/`drowningDamage`, bouclier, totem,
// mort/écran de mort/message, invulnérabilité créatif/spectateur sauf
// `out_of_world`/`generic_kill`, son `PlayerHurt`. Mobs : `hurt_kind`/attribut
// au joueur ou mob (`hurt_from_player`/`hurt_from_mob`) ; le modèle de mobs ne
// simule ni armure/EPF ni la fenêtre `lastHurt` (seule la mort/absorption/
// Résistance du mob s'appliquent), et les bateaux/wagonnets n'ont pas de vie
// (échec `invulnerable`). `from` est validé mais le modèle de dégâts ne
// distingue pas entité directe/causale ; pas de recul ni de stats Vanilla.
//
// ── `/ride` (RideCommand) ───────────────────────────────────────────────────
// Conditions : déjà monté, monture joueur interdite, cycle (chaîne des
// véhicules), échec de montée. Joueur : bateau/wagonnet (`passengers` id 0 +
// `PlayerPhysics.riding`), équidés et chameau (`VehicleRef::Horse`) ; un autre
// mob n'a pas de représentation montée dans le moteur (échec générique). Mobs :
// mob sur mob (`ai.riding`, champs `ravager_rider`), mob passager d'un
// bateau/wagonnet via un id `index + 1` (position non synchronisée par
// `tick_vehicles`). Capacités fixes des sièges (bateau 2, wagonnet 1) :
// `startRiding(force=true)` au-delà échoue. Une seule dimension chargée.

// ── `/schedule` (ScheduleCommand) ───────────────────────────────────────────
// `schedule function <name> <time> [append|replace]` et `schedule clear
// <function>` ; `<name>` accepte `#tag` de fonctions (`tags/functions/…`,
// tags imbriqués dépliés). File runtime dans `DataPackRegistry`
// (`scheduled_functions`, non persistée), horloge `DataPackRegistry::game_time()`
// (un pas par `World::tick` via `take_tick_commands`, alignée sur
// `World::ticks.now()`, indépendante de `doDaylightCycle`) ; les événements
// échus enfilent leurs fonctions dans `function_queue` avant le dépliage du
// tick et s'exécutent via `pending_commands` (donc depuis `app/frame.rs`).
// `replace` (défaut) remplace les événements de même clé, `append` les
// cumule ; `clear` compare la clé textuelle exacte (comme `TimerQueue.remove`).
// Écart : plafond moteur `MAX_QUEUED_FUNCTIONS` (4096) sur les événements en
// attente. `/function #tag` est également accepté.
//
// ── `/reload` (ReloadCommand) ───────────────────────────────────────────────
// Recharge les data packs du monde (`app.world_dir`) et réapplique les
// surcharges globales (recettes, butin, tags) ; les événements `/schedule` en
// attente sont conservés. Écart : les erreurs de pack sont consignées dans
// `issues` sans basculer sur « keeping old data » (succès `Reloading!`).
//
// ── Blocs : `BlockStateParser` / `BlockInput` / `BlockPredicateArgument` ────
// Les arguments `block` (`/setblock`, `/fill <bloc>`) lisent
// `<bloc>[<états>]{<nbt>}` (`BlockStateArgument`) et les prédicats
// (`/fill … replace <filter>`, `/clone … filtered <filter>`, `/execute if
// block`) `<bloc>[<états>]{<nbt>}` ou `#<tag>[<états>]{<nbt>}`
// (`BlockPredicateArgument`) — cf. `block_predicate` pour la grammaire et les
// erreurs Vanilla.
// Comptes exacts : `/setblock` et `/fill` ne retiennent que les blocs dont
// l'état **change** réellement (`Level.setBlock` renvoie `false` sinon) —
// `/setblock` sur un bloc identique échoue avec `Could not set the block`, et
// `/fill … hollow` ne compte que sa coque. `/clone` compte tous les blocs
// clonés (la pré-passe « barrière » de `CloneCommands` rend chaque pose
// effective).
// Écarts documentés :
//   · `/clone` / `from <dim>` / `to <dim>` : la syntaxe Vanilla est acceptée,
//     mais le moteur ne charge qu'un `World` à la fois ; une dimension autre
//     que celle du niveau courant échoue explicitement (même limite que
//     `/execute in`) ;
//   · `/fill`/`/clone` refusent si **un chunk** de la zone n'est pas chargé
//     (Vanilla ne vérifie que les positions extrêmes et charge le reste) ;
//   · `Block.updateFromNeighbourShapes` (formes de connexion) n'est pas
//     appliqué à la pose : l'état est posé tel quel ;
//   · `Clearable.tryClear` devient un retrait du block entity (`take`) avant
//     chaque pose ;
//   · `BlockInput.place` crée le block entity **par défaut** dès que l'état
//     change (`Level.setBlock` → `EntityBlock.newBlockEntity`, y compris pour
//     `/fill` et `/clone`), puis `BlockEntity.load` fusionne le NBT de
//     l'entrée (`BlockInput.tag`) dans ce block entity neuf ;
//   · les blocs copiés par `/clone` reprennent leur NBT de block entity
//     (`saveWithFullMetadata`/`load`), les `x/y/z/id` de la source sont
//     neutralisés par la recréation ;
//   · rotation des commandes : les angles sont ceux de la caméra moteur
//     (yaw = yaw Java + 90, cf. `java_entity::java_yaw_to_engine`) ; les
//     formules de `facing`/`Entity.lookAt` sont les formules Java dans cette
//     convention.
//
// ── `/particle` : options de type portées ───────────────────────────────────
// Le registre complet de 1.20.1 (`ParticleTypes.java`) est accepté pour le
// parse et les suggestions. `ParticleArgument` consomme le **préfixe nu** de
// particules (`flame`, `crit`, …) et les options à paramètres :
//   · `block <état>` / `block_marker <état>` → `TerrainParticle` coloré par
//     `0,6 × BlockColors` (`BlockDust`), `falling_dust <état>` →
//     `FallingDustParticle` (gravité 0,003, taille/durée `Grow32`) ;
//   · `dust <r> <g> <b> <échelle>` → `DustParticle` (échelle bornée
//     0,01..4, vitesse ×0,1, durée et taille ×échelle) ;
//   · `dust_color_transition <r> <g> <b> <échelle> <r2> <g2> <b2>` ;
//   · `item <pile>` → `BreakingItemParticle` (`item_id` moteur, NBT du jeton
//     consommé et ignoré : seule l'icône compte).
// Les couleurs flottantes `0..1` sont quantifiées en 8 bits par canal
// (`rgb_to_rgba`/`u32`), comme les autres particules du moteur. Les noms sans
// `ParticleKind` correspondant échouent avec `commands.particle.failed`
// (aucun client ne les affiche). Les options des particules à paramètres non
// résolues (`sculk_charge`, `vibration`, `shriek`…) ne sont pas consommées et
// échouent faute de rendu ; tous les types simples de `ParticleTypes` sont
// désormais résolus (dont `poof`, `enchanted_hit`, `nautilus`,
// `instant_effect`, `bubble_pop`, `underwater`, `crimson_spore`,
// `warped_spore`, `white_ash`, `falling_nectar`, `glow_squid_ink`, `scrape`,
// `dolphin`, `witch`, `flash`). La distribution `pos ± delta` / `count` suit la
// convention du moteur (`ParticleSystem::spawn`, pas de tirage gaussien).
// `normal`/`force` sont acceptés : le moteur n'a pas de culling par distance
// (les deux modes émettent identiquement), `viewers` se limite au joueur local.
//
// ── `/tag` ──────────────────────────────────────────────────────────────────
// Le moteur n'a qu'un joueur local et `Mob` n'expose pas de champ `Tags` : les
// tags sont conservés par nom d'entité (joueur), et `@e` est refusé
// (« No player was found »). Les messages sont ceux de `TagCommand`.
//
// ── `/data` ─────────────────────────────────────────────────────────────────
// `get` est porté pour `block` (block entity : id/pos/Items/compteurs),
// `entity` (joueur : Pos/Motion/Rotation/Health/Tags/Invulnerable/Dimension)
// et `storage` (registre en mémoire, non persisté), avec chemin NBT
// (clés/index) et facteur d'échelle. Les tableaux NBT sont rendus
// `[B; …]`/`[I; …]`/`[L; …]`, comptés comme `CollectionTag` et adressables
// par un chemin (`[n]`, `[]`, `set`/`remove` conversion numérique comme la
// `CollectionTag` Java ; `append`/`prepend`/`insert` acceptent les valeurs
// numériques).
// `block` est lu et écrit en NBT fidèle : lecture via
// `structure::block_entity_to_nbt` (équivalent `saveWithFullMetadata`, blocs
// de commande compris depuis `World.command_blocks`) et écriture via
// `structure::block_entity_from_nbt` / `CommandBlockEntity.load`. Le coffre
// double, sans NBT fidèle dans ce registre, reste en lecture seule.
// `merge`/`remove`/`modify` sont portés pour `block`, `entity` (mobs vivants :
// `EntityDataAccessor.setData` → `Entity.load` puis restauration de l'UUID ;
// un joueur échoue toujours avec `commands.data.entity.invalid`) et `storage` ;
// `modify` accepte `value <nbt>`, `from <block|entity|storage> … [sourcePath]`
// et `string <block|entity|storage> … [sourcePath] [start [end]]` (sous-chaîne
// Java en unités UTF-16). `NbtPath` porte clés
// simples/quotées, index `[n]` (négatifs compris), `[]`, `[{…}]`, `clé{…}`,
// `{…}` racine et les motifs `NbtUtils.compareNbt` ; `modify` agit sur toutes
// les cibles (`set`, `merge`, `append`/`prepend`/`insert` multi-cibles) et les
// sources `from`/`string` lisent les chemins avec ces mêmes sélecteurs.
// Écart documenté : les erreurs intermédiaires
// `arguments.nbtpath.nothing_found` sont rendues par les messages de cible
// (`tag doesn't exist` / `Nothing changed`).
//
// Les messages sont les clés de traduction Vanilla (`minecraft_data::lang`,
// repli en dur anglais identique à `en_us.json`), colorés comme le client :
// succès en blanc, informations en gris, erreurs en rouge (gérées par
// `run_command`).
use std::collections::HashSet;
use std::sync::OnceLock;

use cgmath::{Point3, Vector3};

use super::components::{self, TextSegment};
use super::dispatcher::{
    CommandDispatcher, CommandFn, CommandSyntaxException, Condition, ConditionKind, Context,
    DataTargetKind, DataTargetRef, RedirectAction, Relation, ScoreOp, SourceEntity, SourceOp,
    StoreDataType, StoreKind,
};
use super::types::{mob_effect, ArgumentType, GameMode, SuggestionCtx, Weather};
use crate::chatscreen::ChatLine;
use crate::entity::mob::Mob;
use crate::entity::registry::MobKind;
use crate::world::bossbar::CustomBossBar;
use crate::world::chunk::CHUNK_SIZE_Y;
use crate::world::scoreboard::{DisplaySlot, ScoreboardCriterion};
use crate::App;

/// Volume maximal d'un `/fill` (Vanilla `commandModificationBlockLimit` = 32768).
pub const MAX_FILL_VOLUME: i64 = 32768;

/// `Entity.MAX_ENTITY_TAG_COUNT` (Entity.java l.131) : plafond de tags d'une
/// entité (`/tag … add` échoue au-delà).
pub const MAX_ENTITY_TAG_COUNT: usize = 1024;

/// Résout une clé de traduction (repli en dur).
pub(super) fn msg(key: &str, fallback: &'static str) -> String {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

/// Message formaté (`%s` séquentiels, comme les composants translatable).
pub(super) fn fmt_msg(key: &str, fallback: &'static str, args: &[String]) -> String {
    let mut out = msg(key, fallback);
    // Les traductions 1.20.1 mélangent `%s` et les formes positionnelles
    // `%1$s`, `%2$s` (ex. `commands.advancement.criterionNotFound`).
    for (index, arg) in args.iter().enumerate() {
        out = out.replace(&format!("%{}$s", index + 1), arg);
    }
    for arg in args {
        out = out.replacen("%s", arg, 1);
    }
    out
}

fn simple(text: impl Into<String>) -> CommandSyntaxException {
    CommandSyntaxException::simple(text)
}

fn success(ctx: &mut Context, text: String) {
    ctx.success(vec![TextSegment::new(text, None)]);
}

fn info(ctx: &mut Context, text: String) {
    ctx.success(vec![TextSegment::new(text, Some(components::GRAY))]);
}

/// Position/vélocité de la source (le joueur). Erreur Vanilla si absent.
fn player_pose(app: &App, ctx: &Context) -> Result<([f64; 3], f32, f32), CommandSyntaxException> {
    if let Some(source) = &ctx.source {
        return Ok((source.anchor_position(), source.yaw, source.pitch));
    }
    match &app.player {
        Some(p) => Ok((
            [
                p.position.x as f64,
                p.position.y as f64,
                p.position.z as f64,
            ],
            p.camera.yaw,
            p.camera.pitch,
        )),
        None => Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        ))),
    }
}

/// La cible désigne-t-elle le joueur local ? (`@s`/`@p`/`@a` ou son pseudo.)
///
/// `@s` suit l'entité source : sous `/execute on vehicle`, `@s` n'est **pas**
/// le joueur et ne doit donc pas agir sur lui. Les sélecteurs `@p`/`@a`
/// désignent toujours le joueur local (seul joueur du moteur).
fn is_self(app: &App, ctx: &Context, target: &str) -> bool {
    if target == "@s" {
        return app.player.is_some()
            && ctx
                .source
                .as_ref()
                .and_then(|s| s.entity.as_ref())
                .map(|e| e.is_player())
                .unwrap_or(true);
    }
    target.eq_ignore_ascii_case(&app.player_name) || matches!(target, "@p" | "@a")
}

/// Déclenche le re-maillage asynchrone des chunks touchés (les voisins de
/// bordure sont élargis par l'`AsyncMesher` lui-même).
fn request_remesh(app: &App, keys: &HashSet<(i32, i32)>) {
    if let Some(mesher) = &app.mesher {
        for &key in keys {
            mesher.request_mesh(key);
        }
    }
}

/// Nom affiché d'un item (`item.minecraft.*`, sinon nom de bloc, sinon nom brut).
fn item_display_name(name: &str, block_id: u16) -> String {
    let key = format!("item.minecraft.{}", name);
    let s = crate::minecraft_data::lang(&key);
    if !s.is_empty() {
        return s.to_string();
    }
    if block_id != 0 {
        let d = crate::minecraft_data::display_name(block_id);
        if !d.is_empty() && d != "Unknown" {
            return d.to_string();
        }
    }
    name.to_string()
}

/// Valeur affichable d'une règle de jeu (`true`/`false` pour les booléens).
fn format_rule_value(rule: &str, value: i64) -> String {
    if rule_is_bool(rule) {
        if value != 0 {
            "true".to_string()
        } else {
            "false".to_string()
        }
    } else {
        value.to_string()
    }
}

fn rule_is_bool(rule: &str) -> bool {
    for (_, rules) in crate::gamerules::CATEGORIES {
        for r in *rules {
            if r.id == rule {
                return matches!(r.kind, crate::gamerules::Kind::Bool(_));
            }
        }
    }
    false
}

// ─────────────────────────── Arbre de commandes ──────────────────────────────

/// Dispatcheur global (construit une seule fois).
pub fn dispatcher() -> &'static CommandDispatcher {
    static DISPATCHER: OnceLock<CommandDispatcher> = OnceLock::new();
    DISPATCHER.get_or_init(build)
}

/// Branches `from` / `string` des sources de `/data modify`
/// (`DataCommands.decorateModification`) sous le nœud d'opération (ou son
/// nœud `index` pour `insert`).
fn attach_data_modify_sources(d: &mut CommandDispatcher, op_node: usize) {
    for (kind_lit, arg_name) in [
        ("entity", "source"),
        ("block", "sourcePos"),
        ("storage", "source"),
    ] {
        let arg_type = || match kind_lit {
            "block" => ArgumentType::BlockPos,
            "entity" => ArgumentType::Entity,
            _ => ArgumentType::ResourceLocation,
        };
        let from = d.literal(op_node, "from");
        let k = d.literal(from, kind_lit);
        let arg = d.argument(k, arg_name, arg_type());
        d.executes(arg, exec_data_modify_source);
        let sp = d.argument(arg, "sourcePath", ArgumentType::NbtPath);
        d.executes(sp, exec_data_modify_source);

        let string = d.literal(op_node, "string");
        let k = d.literal(string, kind_lit);
        let arg = d.argument(k, arg_name, arg_type());
        d.executes(arg, exec_data_modify_source);
        let sp = d.argument(arg, "sourcePath", ArgumentType::NbtPath);
        d.executes(sp, exec_data_modify_source);
        let start = d.argument(
            sp,
            "start",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(start, exec_data_modify_source);
        let end = d.argument(
            start,
            "end",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(end, exec_data_modify_source);
    }
}

/// Sous-arbre `/teleport` (`TeleportCommand.register`) :
///   - `<location>` — teleport soi-même (rotation conservée) ;
///   - `<destination>` — sur une entité (position **et** rotation) ;
///   - `<targets> <location> [<rotation>|facing <facingLocation>|
///     facing entity <facingEntity> [<facingAnchor>]]`.
fn register_tp(d: &mut CommandDispatcher, parent: usize, name: &str) {
    let n = d.literal(parent, name);
    let loc = d.argument(n, "location", ArgumentType::Pos);
    d.executes(loc, exec_tp);
    let dest = d.argument(n, "destination", ArgumentType::Entity);
    d.executes(dest, exec_tp_destination);
    let t = d.argument(n, "targets", ArgumentType::Entity);
    let loc = d.argument(t, "location", ArgumentType::Pos);
    d.executes(loc, exec_tp_target);
    let dest = d.argument(t, "destination", ArgumentType::Entity);
    d.executes(dest, exec_tp_target_destination);
    let rot = d.argument(loc, "rotation", ArgumentType::Rotation);
    d.executes(rot, exec_tp_rotation);
    let facing = d.literal(loc, "facing");
    let entity = d.literal(facing, "entity");
    let fe = d.argument(entity, "facingEntity", ArgumentType::Entity);
    d.executes(fe, exec_tp_facing_entity);
    let fa = d.argument(fe, "facingAnchor", ArgumentType::Anchor);
    d.executes(fa, exec_tp_facing_entity);
    let fl = d.argument(facing, "facingLocation", ArgumentType::Pos);
    d.executes(fl, exec_tp_facing_location);
}

fn build() -> CommandDispatcher {
    let mut d = CommandDispatcher::new();
    let root = d.root();

    // /gamemode <gamemode> [target]
    {
        let n = d.literal(root, "gamemode");
        let g = d.argument(n, "gamemode", ArgumentType::GameMode);
        d.executes(g, exec_gamemode);
        let t = d.argument(g, "target", ArgumentType::Entity);
        d.executes(t, exec_gamemode_target);
    }

    // /teleport <location> | /teleport <targets> <location> [rotation|facing …]
    // | /teleport <destination> — et son alias `/tp` (`TeleportCommand` :
    // `teleport` est le nom canonique, `tp` redirige dessus).
    register_tp(&mut d, root, "teleport");
    register_tp(&mut d, root, "tp");

    // /give <targets> <item> [count] (GiveCommand)
    {
        let n = d.literal(root, "give");
        let targets = d.argument(n, "targets", ArgumentType::Entity);
        let item = d.argument(targets, "item", ArgumentType::Item);
        d.executes(item, exec_give);
        let count = d.argument(
            item,
            "count",
            ArgumentType::Integer {
                min: Some(1),
                max: None,
            },
        );
        d.executes(count, exec_give);
    }

    // /summon <entity> [x y z] [<nbt>] + extension /summon item <item> [count] [pos]
    {
        let n = d.literal(root, "summon");
        let e = d.argument(n, "entity", ArgumentType::EntitySummon);
        d.executes(e, exec_summon_entity);
        let pos = d.argument(e, "pos", ArgumentType::Pos);
        d.executes(pos, exec_summon_entity);
        let nbt = d.argument(pos, "nbt", ArgumentType::NbtCompound);
        d.executes(nbt, exec_summon_entity);
        let item = d.argument(e, "item", ArgumentType::Item);
        d.executes(item, exec_summon_item);
        let count = d.argument(
            item,
            "count",
            ArgumentType::Integer {
                min: Some(1),
                max: None,
            },
        );
        d.executes(count, exec_summon_item);
        let pos = d.argument(count, "pos", ArgumentType::Pos);
        d.executes(pos, exec_summon_item);
    }

    // /time set <day|noon|night|midnight|<ticks>> ; /time add <ticks> ;
    // /time query <daytime|gametime|day> (TimeCommand)
    {
        let n = d.literal(root, "time");
        let set = d.literal(n, "set");
        for lit in ["day", "noon", "night", "midnight"] {
            let l = d.literal(set, lit);
            d.executes(l, exec_time_set);
        }
        let ticks = d.argument(set, "time", ArgumentType::Time { min: None });
        d.executes(ticks, exec_time_set);
        let add = d.literal(n, "add");
        let ticks = d.argument(add, "time", ArgumentType::Time { min: None });
        d.executes(ticks, exec_time_add);
        let query = d.literal(n, "query");
        for lit in ["daytime", "gametime", "day"] {
            let l = d.literal(query, lit);
            d.executes(l, exec_time_query);
        }
    }

    // /weather <clear|rain|thunder> [duration]
    {
        let n = d.literal(root, "weather");
        let w = d.argument(n, "weather", ArgumentType::Weather);
        d.executes(w, exec_weather);
        let duration = d.argument(w, "duration", ArgumentType::Time { min: Some(1) });
        d.executes(duration, exec_weather);
    }

    // /defaultgamemode <gamemode> (DefaultGameModeCommands).
    {
        let n = d.literal(root, "defaultgamemode");
        let g = d.argument(n, "gamemode", ArgumentType::GameMode);
        d.executes(g, exec_defaultgamemode);
    }

    // /spectate [<target> [<player>]] (SpectateCommand).
    {
        let n = d.literal(root, "spectate");
        d.executes(n, exec_spectate);
        let target = d.argument(n, "target", ArgumentType::Entity);
        d.executes(target, exec_spectate);
        let player = d.argument(target, "player", ArgumentType::Entity);
        d.executes(player, exec_spectate);
    }

    // /stopsound <targets> [* <sound> | <source> [<sound>]]
    // (StopSoundCommand). Les sources sont les littéraux `SoundSource`.
    {
        let n = d.literal(root, "stopsound");
        let targets = d.argument(n, "targets", ArgumentType::Entity);
        d.executes(targets, exec_stopsound);
        let star = d.literal(targets, "*");
        let sound = d.argument(star, "sound", ArgumentType::Sound);
        d.executes(sound, exec_stopsound);
        for category in crate::audio::SoundCategory::ALL {
            let c = d.literal(targets, category.name());
            d.executes(c, exec_stopsound);
            let sound = d.argument(c, "sound", ArgumentType::Sound);
            d.executes(sound, exec_stopsound);
        }
    }

    // /spreadplayers <center> <spreadDistance> <maxRange>
    //   <respectTeams> <targets> | ... under <maxHeight> <respectTeams> <targets>
    // (SpreadPlayersCommand).
    {
        let n = d.literal(root, "spreadplayers");
        let center = d.argument(n, "center", ArgumentType::Vec2);
        let spread = d.argument(
            center,
            "spreadDistance",
            ArgumentType::Float {
                min: Some(0.0),
                max: None,
            },
        );
        let range = d.argument(
            spread,
            "maxRange",
            ArgumentType::Float {
                min: Some(1.0),
                max: None,
            },
        );
        let teams = d.argument(range, "respectTeams", ArgumentType::Bool);
        let targets = d.argument(teams, "targets", ArgumentType::Entity);
        d.executes(targets, exec_spreadplayers);
        let under = d.literal(range, "under");
        let max_h = d.argument(under, "maxHeight", ArgumentType::Integer { min: None, max: None });
        let teams = d.argument(max_h, "respectTeams", ArgumentType::Bool);
        let targets = d.argument(teams, "targets", ArgumentType::Entity);
        d.executes(targets, exec_spreadplayers);
    }

    // /worldborder add|set <distance> [time] ; center <pos> ;
    //   damage amount|buffer <valeur> ; get ; warning distance|time <valeur>
    // (WorldBorderCommand)
    {
        let n = d.literal(root, "worldborder");
        let max_size = Some(crate::world::world_border::MAX_SIZE);
        let min_size = Some(-crate::world::world_border::MAX_SIZE);

        let add = d.literal(n, "add");
        let distance = d.argument(add, "distance", ArgumentType::Double { min: min_size, max: max_size });
        d.executes(distance, exec_worldborder_add);
        let time = d.argument(distance, "time", ArgumentType::Integer { min: Some(0), max: None });
        d.executes(time, exec_worldborder_add);

        let set = d.literal(n, "set");
        let distance = d.argument(set, "distance", ArgumentType::Double { min: min_size, max: max_size });
        d.executes(distance, exec_worldborder_set);
        let time = d.argument(distance, "time", ArgumentType::Integer { min: Some(0), max: None });
        d.executes(time, exec_worldborder_set);

        let center = d.literal(n, "center");
        let pos = d.argument(center, "pos", ArgumentType::Vec2);
        d.executes(pos, exec_worldborder_center);

        let damage = d.literal(n, "damage");
        let amount = d.literal(damage, "amount");
        let v = d.argument(amount, "damagePerBlock", ArgumentType::Float { min: Some(0.0), max: None });
        d.executes(v, exec_worldborder_damage_amount);
        let buffer = d.literal(damage, "buffer");
        let v = d.argument(buffer, "distance", ArgumentType::Float { min: Some(0.0), max: None });
        d.executes(v, exec_worldborder_damage_buffer);

        let get = d.literal(n, "get");
        d.executes(get, exec_worldborder_get);

        let warning = d.literal(n, "warning");
        let wdistance = d.literal(warning, "distance");
        let v = d.argument(
            wdistance,
            "distance",
            ArgumentType::Integer { min: Some(0), max: None },
        );
        d.executes(v, exec_worldborder_warning_distance);
        let wtime = d.literal(warning, "time");
        let v = d.argument(
            wtime,
            "time",
            ArgumentType::Integer { min: Some(0), max: None },
        );
        d.executes(v, exec_worldborder_warning_time);
    }

    // /effect clear [targets] [effect] ; /effect give <targets> <effect>
    //   [seconds] [amplifier] [hideParticles] ; /effect give <targets>
    //   <effect> infinite [amplifier] [hideParticles] (EffectCommands)
    {
        let n = d.literal(root, "effect");
        let clear = d.literal(n, "clear");
        d.executes(clear, exec_effect_clear_all);
        let targets = d.argument(clear, "targets", ArgumentType::Entity);
        d.executes(targets, exec_effect_clear_all);
        let effect = d.argument(targets, "effect", ArgumentType::MobEffect);
        d.executes(effect, exec_effect_clear_specific);

        let give = d.literal(n, "give");
        let targets = d.argument(give, "targets", ArgumentType::Entity);
        let effect = d.argument(targets, "effect", ArgumentType::MobEffect);
        d.executes(effect, exec_effect_give);
        let seconds = d.argument(
            effect,
            "seconds",
            ArgumentType::Integer {
                min: Some(1),
                max: Some(1_000_000),
            },
        );
        d.executes(seconds, exec_effect_give);
        let amplifier = d.argument(
            seconds,
            "amplifier",
            ArgumentType::Integer {
                min: Some(0),
                max: Some(255),
            },
        );
        d.executes(amplifier, exec_effect_give);
        let hide = d.argument(amplifier, "hideParticles", ArgumentType::Bool);
        d.executes(hide, exec_effect_give);

        let infinite = d.literal(effect, "infinite");
        d.executes(infinite, exec_effect_give);
        let amplifier = d.argument(
            infinite,
            "amplifier",
            ArgumentType::Integer {
                min: Some(0),
                max: Some(255),
            },
        );
        d.executes(amplifier, exec_effect_give);
        let hide = d.argument(amplifier, "hideParticles", ArgumentType::Bool);
        d.executes(hide, exec_effect_give);
    }

    // /kill [target]
    {
        let n = d.literal(root, "kill");
        d.executes(n, exec_kill);
        let t = d.argument(n, "target", ArgumentType::Entity);
        d.executes(t, exec_kill);
    }

    // /setblock <pos> <block> [destroy|keep|replace] (SetBlockCommand)
    {
        let n = d.literal(root, "setblock");
        let pos = d.argument(n, "pos", ArgumentType::BlockPos);
        let b = d.argument(pos, "block", ArgumentType::Block);
        d.executes(b, exec_setblock);
        for mode in ["destroy", "keep", "replace"] {
            let l = d.literal(b, mode);
            d.executes(l, exec_setblock);
        }
    }

    // /fill <from> <to> <block> [replace [<filter>]|keep|outline|hollow|destroy]
    // (FillCommand ; `replace <filter>` = `BlockPredicateArgument`).
    {
        let n = d.literal(root, "fill");
        let from = d.argument(n, "from", ArgumentType::BlockPos);
        let to = d.argument(from, "to", ArgumentType::BlockPos);
        let b = d.argument(to, "block", ArgumentType::Block);
        d.executes(b, exec_fill);
        let replace = d.literal(b, "replace");
        d.executes(replace, exec_fill);
        // `fill <from> <to> <block> replace <filter>` (`BlockPredicateArgument` :
        // bloc ou tag, propriétés, NBT).
        let filter = d.argument(replace, "filter", ArgumentType::BlockPredicate);
        d.executes(filter, exec_fill);
        for mode in ["keep", "outline", "hollow", "destroy"] {
            let l = d.literal(b, mode);
            d.executes(l, exec_fill);
        }
    }

    // /clone <begin> <end> <destination> [replace|masked|filtered <filter>]
    //   [force|move|normal] (+ `from <sourceDimension>` / `to <targetDimension>`
    //   de CloneCommands ; seule la dimension chargée est acceptée).
    {
        let n = d.literal(root, "clone");
        register_clone_body(&mut d, n);
        let from = d.literal(n, "from");
        let source_dimension = d.argument(from, "sourceDimension", ArgumentType::Dimension);
        register_clone_body(&mut d, source_dimension);
    }

    // /fillbiome <from> <to> <biome> [replace <filter>] (FillBiomeCommand).
    {
        let n = d.literal(root, "fillbiome");
        let from = d.argument(n, "from", ArgumentType::BlockPos);
        let to = d.argument(from, "to", ArgumentType::BlockPos);
        let biome = d.argument(to, "biome", ArgumentType::Biome);
        d.executes(biome, exec_fillbiome);
        let replace = d.literal(biome, "replace");
        let filter = d.argument(replace, "filter", ArgumentType::Biome);
        d.executes(filter, exec_fillbiome);
    }

    // /gamerule <règle> [valeur] — un littéral par règle (comme Vanilla).
    {
        let n = d.literal(root, "gamerule");
        for (_, rules) in crate::gamerules::CATEGORIES {
            for r in *rules {
                let rn = d.literal(n, r.id);
                d.executes(rn, exec_gamerule_query);
                match r.kind {
                    crate::gamerules::Kind::Bool(_) => {
                        let v = d.argument(rn, "value", ArgumentType::Bool);
                        d.executes(v, exec_gamerule_set);
                    }
                    crate::gamerules::Kind::Int(_) => {
                        let v = d.argument(
                            rn,
                            "value",
                            ArgumentType::Integer {
                                min: None,
                                max: None,
                            },
                        );
                        d.executes(v, exec_gamerule_set);
                    }
                }
            }
        }
    }

    // /clear [<targets> [<item> [<maxCount>]]] (ClearInventoryCommands)
    {
        let n = d.literal(root, "clear");
        d.executes(n, exec_clear);
        let targets = d.argument(n, "targets", ArgumentType::Entity);
        d.executes(targets, exec_clear);
        let item = d.argument(targets, "item", ArgumentType::Item);
        d.executes(item, exec_clear);
        let max_count = d.argument(
            item,
            "maxCount",
            ArgumentType::Integer {
                min: Some(0),
                max: None,
            },
        );
        d.executes(max_count, exec_clear);
    }

    // /help [commande]
    {
        let n = d.literal(root, "help");
        d.executes(n, exec_help);
        let c = d.argument(n, "command", ArgumentType::Word);
        d.executes(c, exec_help_command);
    }

    // /seed
    {
        let n = d.literal(root, "seed");
        d.executes(n, exec_seed);
    }

    // /save-all [flush], /save-off, /save-on (SaveAllCommand/SaveOn/SaveOff).
    {
        let n = d.literal(root, "save-all");
        d.executes(n, exec_save_all);
        let flush = d.literal(n, "flush");
        d.executes(flush, exec_save_all);
        let off = d.literal(root, "save-off");
        d.executes(off, exec_save_off);
        let on = d.literal(root, "save-on");
        d.executes(on, exec_save_on);
    }

    // /raid start <omenlvl> | stop | check | sound <type> | spawnleader |
    // setomen <level> | glow (RaidCommand).
    {
        let n = d.literal(root, "raid");
        let start = d.literal(n, "start");
        let omen = d.argument(
            start,
            "omenlvl",
            ArgumentType::Integer {
                min: Some(0),
                max: None,
            },
        );
        d.executes(omen, exec_raid_start);
        let stop = d.literal(n, "stop");
        d.executes(stop, exec_raid_stop);
        let check = d.literal(n, "check");
        d.executes(check, exec_raid_check);
        let sound = d.literal(n, "sound");
        let component = d.argument(sound, "type", ArgumentType::Component);
        d.executes(component, exec_raid_sound);
        let spawnleader = d.literal(n, "spawnleader");
        d.executes(spawnleader, exec_raid_spawnleader);
        let setomen = d.literal(n, "setomen");
        let level = d.argument(
            setomen,
            "level",
            ArgumentType::Integer {
                min: Some(0),
                max: None,
            },
        );
        d.executes(level, exec_raid_setomen);
        let glow = d.literal(n, "glow");
        d.executes(glow, exec_raid_glow);
    }

    // /reload (ReloadCommand) : recharge les data packs du monde courant.
    {
        let n = d.literal(root, "reload");
        d.executes(n, exec_reload);
    }

    // /datapack list [available|enabled] | enable <name> [first|last|before
    // <existing>|after <existing>] | disable <name> (DataPackCommand).
    {
        let n = d.literal(root, "datapack");
        let list = d.literal(n, "list");
        d.executes(list, exec_datapack_list);
        let available = d.literal(list, "available");
        d.executes(available, exec_datapack_list_available);
        let enabled = d.literal(list, "enabled");
        d.executes(enabled, exec_datapack_list_enabled);

        let enable = d.literal(n, "enable");
        let name = d.argument(enable, "name", ArgumentType::String);
        d.executes(name, exec_datapack_enable);
        for (lit, exec) in [
            ("first", exec_datapack_enable_first as CommandFn),
            ("last", exec_datapack_enable_last),
        ] {
            let m = d.literal(name, lit);
            d.executes(m, exec);
        }
        for (lit, exec) in [
            ("before", exec_datapack_enable_before as CommandFn),
            ("after", exec_datapack_enable_after),
        ] {
            let m = d.literal(name, lit);
            let existing = d.argument(m, "existing", ArgumentType::String);
            d.executes(existing, exec);
        }

        let disable = d.literal(n, "disable");
        let name = d.argument(disable, "name", ArgumentType::String);
        d.executes(name, exec_datapack_disable);
    }

    // /locate structure <structure> | /locate biome <biome>
    // (Vanilla `LocateCommand` : `Commands.literal("locate")` +
    // `ResourceOrTagKeyArgument` structure / `ResourceOrTagArgument` biome).
    {
        let n = d.literal(root, "locate");
        let structure = d.literal(n, "structure");
        let arg = d.argument(structure, "structure", ArgumentType::Structure);
        d.executes(arg, exec_locate_structure);
        let biome = d.literal(n, "biome");
        let arg = d.argument(biome, "biome", ArgumentType::Biome);
        d.executes(arg, exec_locate_biome);
        let poi = d.literal(n, "poi");
        let arg = d.argument(poi, "poi", ArgumentType::Poi);
        d.executes(arg, exec_locate_poi);
    }

    // /function <name> [#tag] - exécute une fonction/tag d'un data pack
    // (FunctionArgument.functions()).
    {
        let n = d.literal(root, "function");
        let fname = d.argument(n, "name", ArgumentType::Function);
        d.executes(fname, exec_function);
    }

    // /return <value> (ReturnCommand) : valeur de retour + abandon de la
    // fonction courante (cf. en-tête).
    {
        let n = d.literal(root, "return");
        let value = d.argument(
            n,
            "value",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(value, exec_return);
    }

    // /debug start|stop|function (DebugCommand) : profileur de ticks et
    // trace synchrone d'une fonction/tag.
    {
        let n = d.literal(root, "debug");
        let start = d.literal(n, "start");
        d.executes(start, exec_debug_start);
        let stop = d.literal(n, "stop");
        d.executes(stop, exec_debug_stop);
        let function = d.literal(n, "function");
        let name = d.argument(function, "name", ArgumentType::Function);
        d.executes(name, exec_debug_function);
    }

    // /scoreboard objectives add|remove|list|setdisplay
    // /scoreboard players set|get|add|remove|reset|list
    {
        let sb = d.literal(root, "scoreboard");
        let objectives = d.literal(sb, "objectives");
        {
            let add = d.literal(objectives, "add");
            let objective = d.argument(add, "objective", ArgumentType::Word);
            let criterion = d.argument(objective, "criterion", ArgumentType::Word);
            d.executes(criterion, exec_scoreboard_objectives_add);
            let display = d.argument(criterion, "displayName", ArgumentType::String);
            d.executes(display, exec_scoreboard_objectives_add);

            let remove = d.literal(objectives, "remove");
            let objective = d.argument(remove, "objective", ArgumentType::Objective);
            d.executes(objective, exec_scoreboard_objectives_remove);

            let list = d.literal(objectives, "list");
            d.executes(list, exec_scoreboard_objectives_list);

            let setdisplay = d.literal(objectives, "setdisplay");
            let slot = d.argument(setdisplay, "slot", ArgumentType::Word);
            d.executes(slot, exec_scoreboard_setdisplay);
            let objective = d.argument(slot, "objective", ArgumentType::Objective);
            d.executes(objective, exec_scoreboard_setdisplay);
        }

        let players = d.literal(sb, "players");
        {
            let set = d.literal(players, "set");
            let targets = d.argument(set, "targets", ArgumentType::ScoreHolder);
            let objective = d.argument(targets, "objective", ArgumentType::Objective);
            let score = d.argument(
                objective,
                "score",
                ArgumentType::Integer {
                    min: None,
                    max: None,
                },
            );
            d.executes(score, exec_scoreboard_players_set);

            let get = d.literal(players, "get");
            let targets = d.argument(get, "targets", ArgumentType::ScoreHolder);
            let objective = d.argument(targets, "objective", ArgumentType::Objective);
            d.executes(objective, exec_scoreboard_players_get);

            let add = d.literal(players, "add");
            let targets = d.argument(add, "targets", ArgumentType::ScoreHolder);
            let objective = d.argument(targets, "objective", ArgumentType::Objective);
            let score = d.argument(
                objective,
                "score",
                ArgumentType::Integer {
                    min: None,
                    max: None,
                },
            );
            d.executes(score, exec_scoreboard_players_add);

            let remove = d.literal(players, "remove");
            let targets = d.argument(remove, "targets", ArgumentType::ScoreHolder);
            let objective = d.argument(targets, "objective", ArgumentType::Objective);
            let score = d.argument(
                objective,
                "score",
                ArgumentType::Integer {
                    min: None,
                    max: None,
                },
            );
            d.executes(score, exec_scoreboard_players_remove);

            let reset = d.literal(players, "reset");
            let targets = d.argument(reset, "targets", ArgumentType::ScoreHolder);
            d.executes(targets, exec_scoreboard_players_reset);
            let objective = d.argument(targets, "objective", ArgumentType::Objective);
            d.executes(objective, exec_scoreboard_players_reset);

            // `/scoreboard players enable <targets> <objective>` (trigger).
            let enable = d.literal(players, "enable");
            let targets = d.argument(enable, "targets", ArgumentType::ScoreHolder);
            let objective = d.argument(targets, "objective", ArgumentType::Objective);
            d.executes(objective, exec_scoreboard_players_enable);

            let list = d.literal(players, "list");
            d.executes(list, exec_scoreboard_players_list);
            let targets = d.argument(list, "targets", ArgumentType::ScoreHolder);
            d.executes(targets, exec_scoreboard_players_list);
        }
    }

    // /team list|add|remove|empty|join|leave|modify … (TeamCommand 1.20.1).
    {
        let team = d.literal(root, "team");
        let list = d.literal(team, "list");
        d.executes(list, exec_team_list);
        let team_arg = d.argument(list, "team", ArgumentType::Word);
        d.executes(team_arg, exec_team_list_members);

        let add = d.literal(team, "add");
        let team_arg = d.argument(add, "team", ArgumentType::Word);
        d.executes(team_arg, exec_team_add);
        let display = d.argument(team_arg, "displayName", ArgumentType::Component);
        d.executes(display, exec_team_add);

        let remove = d.literal(team, "remove");
        let team_arg = d.argument(remove, "team", ArgumentType::Word);
        d.executes(team_arg, exec_team_remove);

        let empty = d.literal(team, "empty");
        let team_arg = d.argument(empty, "team", ArgumentType::Word);
        d.executes(team_arg, exec_team_empty);

        let join = d.literal(team, "join");
        let team_arg = d.argument(join, "team", ArgumentType::Word);
        d.executes(team_arg, exec_team_join_self);
        let members = d.argument(team_arg, "members", ArgumentType::ScoreHolder);
        d.executes(members, exec_team_join);

        let leave = d.literal(team, "leave");
        let members = d.argument(leave, "members", ArgumentType::ScoreHolder);
        d.executes(members, exec_team_leave);

        let modify = d.literal(team, "modify");
        let team_arg = d.argument(modify, "team", ArgumentType::Word);
        let display = d.literal(team_arg, "displayName");
        let display_arg = d.argument(display, "displayName", ArgumentType::Component);
        d.executes(display_arg, exec_team_modify_display_name);
        let prefix = d.literal(team_arg, "prefix");
        let prefix_arg = d.argument(prefix, "prefix", ArgumentType::Component);
        d.executes(prefix_arg, exec_team_modify_prefix);
        let suffix = d.literal(team_arg, "suffix");
        let suffix_arg = d.argument(suffix, "suffix", ArgumentType::Component);
        d.executes(suffix_arg, exec_team_modify_suffix);
        let collision = d.literal(team_arg, "collisionRule");
        for rule in ["never", "pushOwnTeam", "pushOtherTeams", "always"] {
            let r = d.literal(collision, rule);
            d.executes(r, exec_team_modify_collision);
        }
        let color = d.literal(team_arg, "color");
        let color_arg = d.argument(color, "value", ArgumentType::Word);
        d.executes(color_arg, exec_team_modify_color);
        let friendly = d.literal(team_arg, "friendlyFire");
        let friendly_arg = d.argument(friendly, "allowed", ArgumentType::Bool);
        d.executes(friendly_arg, exec_team_modify_friendly_fire);
        let see_invis = d.literal(team_arg, "seeFriendlyInvisibles");
        let see_invis_arg = d.argument(see_invis, "allowed", ArgumentType::Bool);
        d.executes(see_invis_arg, exec_team_modify_see_friendly_invisibles);
        let nametag = d.literal(team_arg, "nametagVisibility");
        for mode in ["never", "hideForOtherTeams", "hideForOwnTeam", "always"] {
            let m = d.literal(nametag, mode);
            d.executes(m, exec_team_modify_nametag_visibility);
        }
        let death = d.literal(team_arg, "deathMessageVisibility");
        for mode in ["never", "hideForOtherTeams", "hideForOwnTeam", "always"] {
            let m = d.literal(death, mode);
            d.executes(m, exec_team_modify_death_message_visibility);
        }
    }

    // /bossbar add|remove|list|set|get (BossBarCommands 1.20.1).
    {
        let n = d.literal(root, "bossbar");

        let add = d.literal(n, "add");
        let id = d.argument(add, "id", ArgumentType::ResourceLocation);
        let name = d.argument(id, "name", ArgumentType::Component);
        d.executes(name, exec_bossbar_add);

        let remove = d.literal(n, "remove");
        let id = d.argument(remove, "id", ArgumentType::ResourceLocation);
        d.executes(id, exec_bossbar_remove);

        let list = d.literal(n, "list");
        d.executes(list, exec_bossbar_list);

        let set = d.literal(n, "set");
        let id = d.argument(set, "id", ArgumentType::ResourceLocation);

        let name_lit = d.literal(id, "name");
        let name_arg = d.argument(name_lit, "name", ArgumentType::Component);
        d.executes(name_arg, exec_bossbar_set_name);

        let color = d.literal(id, "color");
        for color_name in ["pink", "blue", "red", "green", "yellow", "purple", "white"] {
            let c = d.literal(color, color_name);
            d.executes(c, exec_bossbar_set_color);
        }

        let style = d.literal(id, "style");
        for style_name in ["progress", "notched_6", "notched_10", "notched_12", "notched_20"] {
            let s = d.literal(style, style_name);
            d.executes(s, exec_bossbar_set_style);
        }

        let value = d.literal(id, "value");
        let value_arg = d.argument(
            value,
            "value",
            ArgumentType::Integer {
                min: Some(0),
                max: None,
            },
        );
        d.executes(value_arg, exec_bossbar_set_value);

        let max = d.literal(id, "max");
        let max_arg = d.argument(
            max,
            "max",
            ArgumentType::Integer {
                min: Some(1),
                max: None,
            },
        );
        d.executes(max_arg, exec_bossbar_set_max);

        let visible = d.literal(id, "visible");
        let visible_arg = d.argument(visible, "visible", ArgumentType::Bool);
        d.executes(visible_arg, exec_bossbar_set_visible);

        let players = d.literal(id, "players");
        d.executes(players, exec_bossbar_set_players);
        // Extension pratique alignée sur la syntaxe demandée : `players
        // get|add|remove …` en plus du `players [<targets>]` Vanilla 1.20.1.
        let players_get = d.literal(players, "get");
        d.executes(players_get, exec_bossbar_players_get);
        let players_add = d.literal(players, "add");
        let add_targets = d.argument(players_add, "targets", ArgumentType::Entity);
        d.executes(add_targets, exec_bossbar_players_add);
        let players_remove = d.literal(players, "remove");
        let remove_targets = d.argument(players_remove, "targets", ArgumentType::Entity);
        d.executes(remove_targets, exec_bossbar_players_remove);
        let targets = d.argument(players, "targets", ArgumentType::Entity);
        d.executes(targets, exec_bossbar_set_players);

        let get = d.literal(n, "get");
        let id = d.argument(get, "id", ArgumentType::ResourceLocation);
        for field in ["value", "max", "visible", "players"] {
            let f = d.literal(id, field);
            d.executes(f, exec_bossbar_get);
        }
    }

    // /experience (et alias /xp) : add|set|query points|levels
    // (ExperienceCommand).
    for name in ["experience", "xp"] {
        let n = d.literal(root, name);
        let add = d.literal(n, "add");
        let targets = d.argument(add, "targets", ArgumentType::Entity);
        let amount = d.argument(
            targets,
            "amount",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(amount, exec_xp_add);
        for kind in ["points", "levels"] {
            let k = d.literal(amount, kind);
            d.executes(k, exec_xp_add);
        }

        let set = d.literal(n, "set");
        let targets = d.argument(set, "targets", ArgumentType::Entity);
        let amount = d.argument(
            targets,
            "amount",
            ArgumentType::Integer {
                min: Some(0),
                max: None,
            },
        );
        d.executes(amount, exec_xp_set);
        for kind in ["points", "levels"] {
            let k = d.literal(amount, kind);
            d.executes(k, exec_xp_set);
        }

        let query = d.literal(n, "query");
        let targets = d.argument(query, "targets", ArgumentType::Entity);
        for kind in ["points", "levels"] {
            let k = d.literal(targets, kind);
            d.executes(k, exec_xp_query);
        }
    }

    // /attribute <target> <attribute> get [<scale>] | base set|get |
    // modifier add|remove | value get (AttributeCommand, 1.20.1).
    {
        let n = d.literal(root, "attribute");
        let target = d.argument(n, "target", ArgumentType::Entity);
        let attr = d.argument(target, "attribute", ArgumentType::Attribute);

        let get = d.literal(attr, "get");
        d.executes(get, exec_attribute);
        let scale = d.argument(
            get,
            "scale",
            ArgumentType::Double {
                min: None,
                max: None,
            },
        );
        d.executes(scale, exec_attribute);

        let base = d.literal(attr, "base");
        let set = d.literal(base, "set");
        let value = d.argument(
            set,
            "value",
            ArgumentType::Double {
                min: None,
                max: None,
            },
        );
        d.executes(value, exec_attribute);
        let base_get = d.literal(base, "get");
        d.executes(base_get, exec_attribute);
        let base_scale = d.argument(
            base_get,
            "scale",
            ArgumentType::Double {
                min: None,
                max: None,
            },
        );
        d.executes(base_scale, exec_attribute);

        let modifier = d.literal(attr, "modifier");
        let add = d.literal(modifier, "add");
        let uuid = d.argument(add, "uuid", ArgumentType::Uuid);
        let name = d.argument(uuid, "name", ArgumentType::String);
        let amount = d.argument(
            name,
            "value",
            ArgumentType::Double {
                min: None,
                max: None,
            },
        );
        for operation in ["add", "multiply", "multiply_base"] {
            let op = d.literal(amount, operation);
            d.executes(op, exec_attribute);
        }
        let remove = d.literal(modifier, "remove");
        let remove_uuid = d.argument(remove, "uuid", ArgumentType::Uuid);
        d.executes(remove_uuid, exec_attribute);

        let value_node = d.literal(attr, "value");
        let value_get = d.literal(value_node, "get");
        let value_uuid = d.argument(value_get, "uuid", ArgumentType::Uuid);
        d.executes(value_uuid, exec_attribute);
        let value_scale = d.argument(
            value_uuid,
            "scale",
            ArgumentType::Double {
                min: None,
                max: None,
            },
        );
        d.executes(value_scale, exec_attribute);
    }

    // /enchant <targets> <enchantment> [level] (EnchantCommand).
    {
        let n = d.literal(root, "enchant");
        let targets = d.argument(n, "targets", ArgumentType::Entity);
        let ench = d.argument(targets, "enchantment", ArgumentType::Enchantment);
        d.executes(ench, exec_enchant);
        let level = d.argument(
            ench,
            "level",
            ArgumentType::Integer {
                min: Some(1),
                max: Some(255),
            },
        );
        d.executes(level, exec_enchant);
    }

    // /title <targets> clear|reset|title|subtitle|actionbar|times
    // (TitleCommand ; composants texte JSON).
    {
        let n = d.literal(root, "title");
        let targets = d.argument(n, "targets", ArgumentType::Entity);

        let clear = d.literal(targets, "clear");
        d.executes(clear, exec_title_clear);
        let reset = d.literal(targets, "reset");
        d.executes(reset, exec_title_reset);

        for (kind, exec) in [
            ("title", exec_title_show_title as fn(&mut App, &mut Context) -> Result<i32, CommandSyntaxException>),
            ("subtitle", exec_title_show_subtitle),
            ("actionbar", exec_title_show_actionbar),
        ] {
            let l = d.literal(targets, kind);
            let component = d.argument(l, "title", ArgumentType::Component);
            d.executes(component, exec);
        }

        let times = d.literal(targets, "times");
        let fade_in = d.argument(times, "fadeIn", ArgumentType::Time { min: Some(0) });
        let stay = d.argument(fade_in, "stay", ArgumentType::Time { min: Some(0) });
        let fade_out = d.argument(stay, "fadeOut", ArgumentType::Time { min: Some(0) });
        d.executes(fade_out, exec_title_times);
    }

    // /playsound <sound> <source> <targets> [pos] [volume] [pitch] [minVolume]
    // (PlaySoundCommand ; catégories `SoundSource.getName`).
    {
        let n = d.literal(root, "playsound");
        let sound = d.argument(n, "sound", ArgumentType::Sound);
        for category in crate::audio::SoundCategory::ALL {
            let c = d.literal(sound, category.name());
            let targets = d.argument(c, "targets", ArgumentType::Entity);
            d.executes(targets, exec_playsound);
            let pos = d.argument(targets, "pos", ArgumentType::Pos);
            d.executes(pos, exec_playsound);
            let volume = d.argument(
                pos,
                "volume",
                ArgumentType::Double {
                    min: Some(0.0),
                    max: None,
                },
            );
            d.executes(volume, exec_playsound);
            let pitch = d.argument(
                volume,
                "pitch",
                ArgumentType::Double {
                    min: Some(0.0),
                    max: Some(2.0),
                },
            );
            d.executes(pitch, exec_playsound);
            let min_volume = d.argument(
                pitch,
                "minVolume",
                ArgumentType::Double {
                    min: Some(0.0),
                    max: Some(1.0),
                },
            );
            d.executes(min_volume, exec_playsound);
        }
    }

    // /execute … (ExecuteCommand ; sous-commandes non portées documentées en
    // tête de fichier). Les modificateurs reviennent au nœud `execute`
    // (`redirect`), `run` revient à la racine avec la source transformée.
    {
        let e = d.literal(root, "execute");

        let run = d.literal(e, "run");
        d.redirect(run, root);

        // as <targets>
        let as_lit = d.literal(e, "as");
        let targets = d.argument(as_lit, "targets", ArgumentType::Entity);
        d.redirect_with(targets, e, act_as);

        // at <targets>
        let at_lit = d.literal(e, "at");
        let targets = d.argument(at_lit, "targets", ArgumentType::Entity);
        d.redirect_with(targets, e, act_at);

        // positioned <pos> | positioned as <targets> | positioned over <heightmap>
        // | positioned in <dimension>
        let positioned = d.literal(e, "positioned");
        let pos = d.argument(positioned, "pos", ArgumentType::Pos);
        d.redirect_with(pos, e, act_positioned);
        let positioned_as = d.literal(positioned, "as");
        let targets = d.argument(positioned_as, "targets", ArgumentType::Entity);
        d.redirect_with(targets, e, act_positioned_as);
        let over = d.literal(positioned, "over");
        let heightmap = d.argument(over, "heightmap", ArgumentType::Heightmap);
        d.redirect_with(heightmap, e, act_positioned_over);
        let in_dim = d.literal(positioned, "in");
        let dimension = d.argument(in_dim, "dimension", ArgumentType::Dimension);
        d.redirect_with(dimension, e, act_positioned_in);

        // in <dimension> (`CommandSourceStack.withLevel`, syntaxe Vanilla) —
        // `positioned in` ci-dessus est un alias accepté pour la même opération.
        let in_mod = d.literal(e, "in");
        let dimension = d.argument(in_mod, "dimension", ArgumentType::Dimension);
        d.redirect_with(dimension, e, act_positioned_in);

        // on <vehicle|attacker|controller|leasher|target|origin|passengers>
        let on = d.literal(e, "on");
        for (name, action) in [
            ("vehicle", act_on_vehicle as RedirectAction),
            ("attacker", act_on_attacker),
            ("controller", act_on_controller),
            ("leasher", act_on_leasher),
            ("target", act_on_target),
            ("origin", act_on_origin),
            ("passengers", act_on_passengers),
            ("owner", act_on_owner),
        ] {
            let literal = d.literal(on, name);
            d.redirect_with(literal, e, action);
        }

        // summon <entity> (`ExecuteCommand.spawnEntityAndRedirect`).
        let summon = d.literal(e, "summon");
        let summoned = d.argument(summon, "entity", ArgumentType::EntitySummon);
        d.redirect_with(summoned, e, act_summon);

        // rotated <rot> | rotated as <targets>
        let rotated = d.literal(e, "rotated");
        let rot = d.argument(rotated, "rot", ArgumentType::Rotation);
        d.redirect_with(rot, e, act_rotated);
        let rotated_as = d.literal(rotated, "as");
        let targets = d.argument(rotated_as, "targets", ArgumentType::Entity);
        d.redirect_with(targets, e, act_rotated_as);

        // facing <pos> | facing entity <targets> <anchor>
        let facing = d.literal(e, "facing");
        let entity = d.literal(facing, "entity");
        let targets = d.argument(entity, "targets", ArgumentType::Entity);
        let anchor = d.argument(targets, "anchor", ArgumentType::Anchor);
        d.redirect_with(anchor, e, act_facing_entity);
        let pos = d.argument(facing, "pos", ArgumentType::Pos);
        d.redirect_with(pos, e, act_facing_pos);

        // align <axes>
        let align = d.literal(e, "align");
        let axes = d.argument(align, "axes", ArgumentType::Swizzle);
        d.redirect_with(axes, e, act_align);

        // anchored <feet|eyes>
        let anchored = d.literal(e, "anchored");
        let anchor = d.argument(anchored, "anchor", ArgumentType::Anchor);
        d.redirect_with(anchor, e, act_anchored);

        // store (result|success) <score|bossbar|block|entity|storage> …
        let store = d.literal(e, "store");
        for name in ["result", "success"] {
            let s = d.literal(store, name);
            let score = d.literal(s, "score");
            let targets = d.argument(score, "targets", ArgumentType::ScoreHolder);
            let obj = d.argument(targets, "objective", ArgumentType::Objective);
            d.redirect_with(obj, e, act_store_score);
            // `bossbar <id> value|max` (`ExecuteCommand.wrapStores`).
            let bossbar = d.literal(s, "bossbar");
            let id = d.argument(bossbar, "id", ArgumentType::ResourceLocation);
            let value = d.literal(id, "value");
            d.redirect_with(value, e, act_store_bossbar);
            let max = d.literal(id, "max");
            d.redirect_with(max, e, act_store_bossbar);
            // <block|entity|storage> <cible> <path> <type> <scale>
            for (kind, arg, ty) in [
                ("block", "targetPos", ArgumentType::BlockPos),
                ("entity", "target", ArgumentType::Entity),
                ("storage", "target", ArgumentType::ResourceLocation),
            ] {
                let p = d.literal(s, kind);
                let target = d.argument(p, arg, ty);
                let path = d.argument(target, "path", ArgumentType::NbtPath);
                for dtype in ["byte", "short", "int", "long", "float", "double"] {
                    let t = d.literal(path, dtype);
                    let scale = d.argument(
                        t,
                        "scale",
                        ArgumentType::Double {
                            min: None,
                            max: None,
                        },
                    );
                    d.redirect_with(scale, e, act_store_data);
                }
            }
        }

        // if <condition> | unless <condition>
        for (negate, name) in [(false, "if"), (true, "unless")] {
            let l = d.literal(e, name);

            // `block <pos> <prédicat>` (`BlockPredicateArgument`).
            let block = d.literal(l, "block");
            let pos = d.argument(block, "pos", ArgumentType::BlockPos);
            let b = d.argument(pos, "block", ArgumentType::BlockPredicate);
            if negate {
                d.redirect_with(b, e, act_unless_block);
                d.condition_executes(b, exec_unless_report);
            } else {
                d.redirect_with(b, e, act_if_block);
                d.condition_executes(b, exec_if_report);
            }

            // `biome <pos> <biome|tag>`.
            let biome = d.literal(l, "biome");
            let pos = d.argument(biome, "pos", ArgumentType::BlockPos);
            let bi = d.argument(pos, "biome", ArgumentType::Biome);
            if negate {
                d.redirect_with(bi, e, act_unless_biome);
                d.condition_executes(bi, exec_unless_report);
            } else {
                d.redirect_with(bi, e, act_if_biome);
                d.condition_executes(bi, exec_if_report);
            }

            // `predicate <id>` (`ResourceLocationArgument.getPredicate`).
            let predicate = d.literal(l, "predicate");
            let pred_id = d.argument(predicate, "predicate", ArgumentType::ResourceLocation);
            if negate {
                d.redirect_with(pred_id, e, act_unless_predicate);
                d.condition_executes(pred_id, exec_unless_report);
            } else {
                d.redirect_with(pred_id, e, act_if_predicate);
                d.condition_executes(pred_id, exec_if_report);
            }

            // `loaded <pos>`.
            let loaded = d.literal(l, "loaded");
            let pos = d.argument(loaded, "pos", ArgumentType::BlockPos);
            if negate {
                d.redirect_with(pos, e, act_unless_loaded);
                d.condition_executes(pos, exec_unless_report);
            } else {
                d.redirect_with(pos, e, act_if_loaded);
                d.condition_executes(pos, exec_if_report);
            }

            // `dimension <dimension>`.
            let dimension = d.literal(l, "dimension");
            let dim = d.argument(dimension, "dimension", ArgumentType::Dimension);
            if negate {
                d.redirect_with(dim, e, act_unless_dimension);
                d.condition_executes(dim, exec_unless_report);
            } else {
                d.redirect_with(dim, e, act_if_dimension);
                d.condition_executes(dim, exec_if_report);
            }

            let blocks = d.literal(l, "blocks");
            let start = d.argument(blocks, "start", ArgumentType::BlockPos);
            let end = d.argument(start, "end", ArgumentType::BlockPos);
            let destination = d.argument(end, "destination", ArgumentType::BlockPos);
            for mode in ["all", "masked"] {
                let m = d.literal(destination, mode);
                if negate {
                    d.redirect_with(m, e, act_unless_blocks);
                    d.condition_executes(m, exec_unless_report);
                } else {
                    d.redirect_with(m, e, act_if_blocks);
                    d.condition_executes(m, exec_if_report);
                }
            }

            let ent = d.literal(l, "entity");
            let targets = d.argument(ent, "entities", ArgumentType::Entity);
            if negate {
                d.redirect_with(targets, e, act_unless_entity);
                d.condition_executes(targets, exec_unless_report);
            } else {
                d.redirect_with(targets, e, act_if_entity);
                d.condition_executes(targets, exec_if_report);
            }

            let score = d.literal(l, "score");
            let target = d.argument(score, "target", ArgumentType::ScoreHolder);
            let target_obj = d.argument(target, "targetObjective", ArgumentType::Objective);
            for (lit, op) in [
                ("=", ScoreOp::Eq),
                ("<", ScoreOp::Lt),
                ("<=", ScoreOp::Le),
                (">", ScoreOp::Gt),
                (">=", ScoreOp::Ge),
            ] {
                let cmp = d.literal(target_obj, lit);
                let source = d.argument(cmp, "source", ArgumentType::ScoreHolder);
                let source_obj = d.argument(source, "sourceObjective", ArgumentType::Objective);
                if negate {
                    let action = match op {
                        ScoreOp::Eq => act_unless_score_eq,
                        ScoreOp::Lt => act_unless_score_lt,
                        ScoreOp::Le => act_unless_score_le,
                        ScoreOp::Gt => act_unless_score_gt,
                        ScoreOp::Ge => act_unless_score_ge,
                    };
                    d.redirect_with(source_obj, e, action);
                    d.condition_executes(source_obj, exec_unless_report);
                } else {
                    let action = match op {
                        ScoreOp::Eq => act_if_score_eq,
                        ScoreOp::Lt => act_if_score_lt,
                        ScoreOp::Le => act_if_score_le,
                        ScoreOp::Gt => act_if_score_gt,
                        ScoreOp::Ge => act_if_score_ge,
                    };
                    d.redirect_with(source_obj, e, action);
                    d.condition_executes(source_obj, exec_if_report);
                }
            }
            let matches = d.literal(target_obj, "matches");
            let range = d.argument(matches, "range", ArgumentType::IntRange);
            if negate {
                d.redirect_with(range, e, act_unless_score_matches);
                d.condition_executes(range, exec_unless_report);
            } else {
                d.redirect_with(range, e, act_if_score_matches);
                d.condition_executes(range, exec_if_report);
            }

            // if data <block|entity|storage> … <path>
            let data = d.literal(l, "data");
            let providers: [(&str, DataTargetKind); 3] = [
                ("block", DataTargetKind::Block),
                ("entity", DataTargetKind::Entity),
                ("storage", DataTargetKind::Storage),
            ];
            for (lit, kind) in providers {
                let p = d.literal(data, lit);
                let target = match kind {
                    DataTargetKind::Block => d.argument(p, "sourcePos", ArgumentType::BlockPos),
                    DataTargetKind::Entity => d.argument(p, "source", ArgumentType::Entity),
                    DataTargetKind::Storage => {
                        d.argument(p, "source", ArgumentType::ResourceLocation)
                    }
                };
                let path = d.argument(target, "path", ArgumentType::NbtPath);
                let action: super::dispatcher::RedirectAction = match (negate, kind) {
                    (false, DataTargetKind::Block) => act_if_data_block,
                    (true, DataTargetKind::Block) => act_unless_data_block,
                    (false, DataTargetKind::Entity) => act_if_data_entity,
                    (true, DataTargetKind::Entity) => act_unless_data_entity,
                    (false, DataTargetKind::Storage) => act_if_data_storage,
                    (true, DataTargetKind::Storage) => act_unless_data_storage,
                };
                d.redirect_with(path, e, action);
                if negate {
                    d.condition_executes(path, exec_unless_report);
                } else {
                    d.condition_executes(path, exec_if_report);
                }
            }
        }
    }

    // /particle <name> [pos] [delta] [speed] [count] [force|normal] [viewers]
    // (ParticleCommand)
    {
        let n = d.literal(root, "particle");
        let name = d.argument(n, "name", ArgumentType::Particle);
        d.executes(name, exec_particle);
        let pos = d.argument(name, "pos", ArgumentType::Pos);
        d.executes(pos, exec_particle);
        let delta = d.argument(pos, "delta", ArgumentType::Pos);
        let speed = d.argument(delta, "speed", ArgumentType::Float { min: Some(0.0), max: None });
        let count = d.argument(speed, "count", ArgumentType::Integer { min: Some(0), max: None });
        d.executes(count, exec_particle);
        for (lit, force) in [("normal", false), ("force", true)] {
            let m = d.literal(count, lit);
            d.executes(m, exec_particle);
            let viewers = d.argument(m, "viewers", ArgumentType::Entity);
            d.executes(viewers, exec_particle);
            let _ = force;
        }
    }

    // /tag <targets> add|remove <name> ; /tag <targets> list (TagCommand)
    {
        let n = d.literal(root, "tag");
        let targets = d.argument(n, "targets", ArgumentType::Entity);
        let add = d.literal(targets, "add");
        let name = d.argument(add, "name", ArgumentType::Word);
        d.executes(name, exec_tag_add);
        let remove = d.literal(targets, "remove");
        let name = d.argument(remove, "name", ArgumentType::TagName);
        d.executes(name, exec_tag_remove);
        let list = d.literal(targets, "list");
        d.executes(list, exec_tag_list);
    }

    // /data get|merge|remove|modify … (DataCommands).
    //
    // `get`, `merge`, `remove` et `modify` couvrent `block|entity|storage` ;
    // `entity` lit et réécrit les mobs vivants (`EntityDataAccessor.setData`
    // -> `Entity.load` puis restauration de l'UUID), mais refuse toujours le
    // joueur (`commands.data.entity.invalid`). `block` lit et recharge le
    // block entity (`block_entity_to_nbt`/`block_entity_from_nbt` ou
    // `CommandBlockEntity.load`) ; seul le coffre double reste en lecture
    // seule (pas de NBT fidèle) — écart documenté.
    {
        let n = d.literal(root, "data");
        let providers: [(&str, DataTargetKind); 3] = [
            ("block", DataTargetKind::Block),
            ("entity", DataTargetKind::Entity),
            ("storage", DataTargetKind::Storage),
        ];
        let get = d.literal(n, "get");
        for (lit, kind) in providers {
            let p = d.literal(get, lit);
            let target = match kind {
                DataTargetKind::Block => d.argument(p, "targetPos", ArgumentType::BlockPos),
                DataTargetKind::Entity => d.argument(p, "target", ArgumentType::Entity),
                DataTargetKind::Storage => d.argument(p, "target", ArgumentType::ResourceLocation),
            };
            d.executes(target, exec_data_get);
            let path = d.argument(target, "path", ArgumentType::NbtPath);
            d.executes(path, exec_data_get_path);
            let scale = d.argument(
                path,
                "scale",
                ArgumentType::Double {
                    min: None,
                    max: None,
                },
            );
            d.executes(scale, exec_data_get_path);
        }

        // merge <block|storage|entity> ...
        let merge = d.literal(n, "merge");
        for (lit, kind) in [
            ("block", DataTargetKind::Block),
            ("entity", DataTargetKind::Entity),
            ("storage", DataTargetKind::Storage),
        ] {
            let p = d.literal(merge, lit);
            let target = match kind {
                DataTargetKind::Block => d.argument(p, "targetPos", ArgumentType::BlockPos),
                DataTargetKind::Entity => d.argument(p, "target", ArgumentType::Entity),
                DataTargetKind::Storage => {
                    d.argument(p, "target", ArgumentType::ResourceLocation)
                }
            };
            let nbt = d.argument(target, "nbt", ArgumentType::GreedyString);
            match kind {
                DataTargetKind::Block => d.executes(nbt, exec_data_merge_block),
                DataTargetKind::Entity => d.executes(nbt, exec_data_merge_entity),
                DataTargetKind::Storage => d.executes(nbt, exec_data_merge),
            }
        }

        // remove <block|storage|entity> <path>
        let remove = d.literal(n, "remove");
        for (lit, kind) in [
            ("block", DataTargetKind::Block),
            ("entity", DataTargetKind::Entity),
            ("storage", DataTargetKind::Storage),
        ] {
            let p = d.literal(remove, lit);
            let target = match kind {
                DataTargetKind::Block => d.argument(p, "targetPos", ArgumentType::BlockPos),
                DataTargetKind::Entity => d.argument(p, "target", ArgumentType::Entity),
                DataTargetKind::Storage => {
                    d.argument(p, "target", ArgumentType::ResourceLocation)
                }
            };
            let path = d.argument(target, "path", ArgumentType::NbtPath);
            match kind {
                DataTargetKind::Block => d.executes(path, exec_data_remove_block),
                DataTargetKind::Entity => d.executes(path, exec_data_remove_entity),
                DataTargetKind::Storage => d.executes(path, exec_data_remove),
            }
        }

        // modify <block|storage|entity> <targetPath> <set|merge|append|prepend|insert> …
        // Sources : `value <nbt>` et `from|string <block|entity|storage> …`
        // (DataCommands.decorateModification). Les branches `from`/`string`
        // sont ajoutées par `attach_data_modify_sources`.
        let modify = d.literal(n, "modify");
        for (lit, kind) in [
            ("block", DataTargetKind::Block),
            ("entity", DataTargetKind::Entity),
            ("storage", DataTargetKind::Storage),
        ] {
            let p = d.literal(modify, lit);
            let target = match kind {
                DataTargetKind::Block => d.argument(p, "targetPos", ArgumentType::BlockPos),
                DataTargetKind::Entity => d.argument(p, "target", ArgumentType::Entity),
                DataTargetKind::Storage => {
                    d.argument(p, "target", ArgumentType::ResourceLocation)
                }
            };
            let target_path = d.argument(target, "targetPath", ArgumentType::NbtPath);

            let ops: [(&str, fn(&mut App, &mut Context) -> Result<i32, CommandSyntaxException>); 3] = [
                ("set", exec_data_modify_set),
                ("merge", exec_data_modify_merge),
                ("append", exec_data_modify_append),
            ];
            for (op, exec) in ops {
                let op_lit = d.literal(target_path, op);
                let value = d.literal(op_lit, "value");
                let nbt = d.argument(value, "value", ArgumentType::GreedyString);
                d.executes(nbt, exec);
                attach_data_modify_sources(&mut d, op_lit);
            }
            let prepend = d.literal(target_path, "prepend");
            let value = d.literal(prepend, "value");
            let nbt = d.argument(value, "value", ArgumentType::GreedyString);
            d.executes(nbt, exec_data_modify_prepend);
            attach_data_modify_sources(&mut d, prepend);

            let insert = d.literal(target_path, "insert");
            let index = d.argument(
                insert,
                "index",
                ArgumentType::Integer {
                    min: None,
                    max: None,
                },
            );
            let value = d.literal(index, "value");
            let nbt = d.argument(value, "value", ArgumentType::GreedyString);
            d.executes(nbt, exec_data_modify_insert);
            attach_data_modify_sources(&mut d, index);
        }
    }

    // /advancement grant|revoke <targets> only|from|until|through|everything
    // (AdvancementCommands)
    {
        let n = d.literal(root, "advancement");
        for action in ["grant", "revoke"] {
            let a = d.literal(n, action);
            let targets = d.argument(a, "targets", ArgumentType::Entity);
            let only = d.literal(targets, "only");
            let advancement = d.argument(only, "advancement", ArgumentType::Advancement);
            d.executes(advancement, exec_advancement);
            let criterion = d.argument(advancement, "criterion", ArgumentType::GreedyString);
            d.executes(criterion, exec_advancement);
            for mode in ["from", "until", "through"] {
                let m = d.literal(targets, mode);
                let advancement = d.argument(m, "advancement", ArgumentType::Advancement);
                d.executes(advancement, exec_advancement);
            }
            let everything = d.literal(targets, "everything");
            d.executes(everything, exec_advancement);
        }
    }

    // /loot give|insert|spawn|replace entity|block <...> <source>
    // (LootCommand 1.20.1 ; `replace storage` n'existe pas dans cette version)
    {
        let n = d.literal(root, "loot");

        let replace = d.literal(n, "replace");
        let entity = d.literal(replace, "entity");
        let entities = d.argument(entity, "entities", ArgumentType::Entity);
        let slot = d.argument(
            entities,
            "slot",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(slot, exec_loot);
        let count = d.argument(
            slot,
            "count",
            ArgumentType::Integer {
                min: Some(0),
                max: None,
            },
        );
        d.executes(count, exec_loot);
        add_loot_source(&mut d, slot);
        add_loot_source(&mut d, count);

        let block = d.literal(replace, "block");
        let target_pos = d.argument(block, "targetPos", ArgumentType::BlockPos);
        let slot = d.argument(
            target_pos,
            "slot",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(slot, exec_loot);
        let count = d.argument(
            slot,
            "count",
            ArgumentType::Integer {
                min: Some(0),
                max: None,
            },
        );
        d.executes(count, exec_loot);
        add_loot_source(&mut d, slot);
        add_loot_source(&mut d, count);

        let insert = d.literal(n, "insert");
        let target_pos = d.argument(insert, "targetPos", ArgumentType::BlockPos);
        add_loot_source(&mut d, target_pos);

        let give = d.literal(n, "give");
        let players = d.argument(give, "players", ArgumentType::Entity);
        add_loot_source(&mut d, players);

        let spawn = d.literal(n, "spawn");
        let target_pos = d.argument(spawn, "targetPos", ArgumentType::Pos);
        add_loot_source(&mut d, target_pos);
    }

    // /place feature|jigsaw|structure|template (PlaceCommand)
    {
        let n = d.literal(root, "place");

        let feature = d.literal(n, "feature");
        let name = d.argument(feature, "feature", ArgumentType::Feature);
        d.executes(name, exec_place);
        let pos = d.argument(name, "pos", ArgumentType::BlockPos);
        d.executes(pos, exec_place);

        let jigsaw = d.literal(n, "jigsaw");
        let pool = d.argument(jigsaw, "pool", ArgumentType::TemplatePool);
        let target = d.argument(pool, "target", ArgumentType::ResourceLocation);
        let depth = d.argument(
            target,
            "max_depth",
            ArgumentType::Integer {
                min: Some(1),
                max: Some(7),
            },
        );
        d.executes(depth, exec_place);
        let position = d.argument(depth, "position", ArgumentType::BlockPos);
        d.executes(position, exec_place);

        let structure = d.literal(n, "structure");
        let name = d.argument(structure, "structure", ArgumentType::Structure);
        d.executes(name, exec_place);
        let pos = d.argument(name, "pos", ArgumentType::BlockPos);
        d.executes(pos, exec_place);

        let template = d.literal(n, "template");
        let name = d.argument(template, "template", ArgumentType::Template);
        d.executes(name, exec_place);
        let pos = d.argument(name, "pos", ArgumentType::BlockPos);
        d.executes(pos, exec_place);
        let rotation = d.argument(pos, "rotation", ArgumentType::TemplateRotation);
        d.executes(rotation, exec_place);
        let mirror = d.argument(rotation, "mirror", ArgumentType::TemplateMirror);
        d.executes(mirror, exec_place);
        let integrity = d.argument(
            mirror,
            "integrity",
            ArgumentType::Float {
                min: Some(0.0),
                max: Some(1.0),
            },
        );
        d.executes(integrity, exec_place);
        let seed = d.argument(
            integrity,
            "seed",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(seed, exec_place);
    }

    // /setworldspawn [pos] [angle] (SetWorldSpawnCommand)
    {
        let n = d.literal(root, "setworldspawn");
        d.executes(n, exec_setworldspawn);
        let pos = d.argument(n, "pos", ArgumentType::BlockPos);
        d.executes(pos, exec_setworldspawn);
        let angle = d.argument(pos, "angle", ArgumentType::Angle);
        d.executes(angle, exec_setworldspawn);
    }

    // /spawnpoint [targets] [pos] [angle] (SetSpawnCommand)
    {
        let n = d.literal(root, "spawnpoint");
        d.executes(n, exec_spawnpoint);
        let targets = d.argument(n, "targets", ArgumentType::Entity);
        d.executes(targets, exec_spawnpoint);
        let pos = d.argument(targets, "pos", ArgumentType::BlockPos);
        d.executes(pos, exec_spawnpoint);
        let angle = d.argument(pos, "angle", ArgumentType::Angle);
        d.executes(angle, exec_spawnpoint);
    }

    // /difficulty [peaceful|easy|normal|hard] (DifficultyCommand)
    {
        let n = d.literal(root, "difficulty");
        d.executes(n, exec_difficulty);
        for mode in ["peaceful", "easy", "normal", "hard"] {
            let m = d.literal(n, mode);
            d.executes(m, exec_difficulty);
        }
    }

    // /warden_spawn_tracker clear | set <warning_level 0..4>
    // (WardenSpawnTrackerCommand ; source = joueur local unique).
    {
        let n = d.literal(root, "warden_spawn_tracker");
        let clear = d.literal(n, "clear");
        d.executes(clear, exec_warden_spawn_tracker);
        let set = d.literal(n, "set");
        let level = d.argument(
            set,
            "warning_level",
            ArgumentType::Integer {
                min: Some(0),
                max: Some(4),
            },
        );
        d.executes(level, exec_warden_spawn_tracker);
    }

    // /forceload add|remove|query|all (ForceLoadCommand)
    {
        let n = d.literal(root, "forceload");
        for action in ["add", "remove"] {
            let a = d.literal(n, action);
            let from = d.argument(a, "from", ArgumentType::ColumnPos);
            d.executes(from, exec_forceload);
            let to = d.argument(from, "to", ArgumentType::ColumnPos);
            d.executes(to, exec_forceload);
        }
        let all = d.literal(n, "all");
        d.executes(all, exec_forceload);
        let query = d.literal(n, "query");
        d.executes(query, exec_forceload);
        let pos = d.argument(query, "pos", ArgumentType::ColumnPos);
        d.executes(pos, exec_forceload);
    }

    // /tellraw <targets> <message> (TellRawCommand).
    {
        let n = d.literal(root, "tellraw");
        let targets = d.argument(n, "targets", ArgumentType::Entity);
        let message = d.argument(targets, "message", ArgumentType::Component);
        d.executes(message, exec_tellraw);
    }

    // /say <message> (SayCommand), /me <action> (EmoteCommands),
    // /msg|/tell|/w <targets> <message> (MsgCommand).
    {
        let n = d.literal(root, "say");
        let message = d.argument(n, "message", ArgumentType::GreedyString);
        d.executes(message, exec_say);

        let n = d.literal(root, "me");
        let action = d.argument(n, "action", ArgumentType::GreedyString);
        d.executes(action, exec_me);

        for alias in ["msg", "tell", "w"] {
            let n = d.literal(root, alias);
            let targets = d.argument(n, "targets", ArgumentType::Entity);
            let message = d.argument(targets, "message", ArgumentType::GreedyString);
            d.executes(message, exec_msg);
        }

        // /teammsg <message> et alias /tm (TeamMsgCommand).
        for alias in ["teammsg", "tm"] {
            let n = d.literal(root, alias);
            let message = d.argument(n, "message", ArgumentType::GreedyString);
            d.executes(message, exec_teammsg);
        }
    }

    // /list [uuids] (ListPlayersCommand).
    {
        let n = d.literal(root, "list");
        d.executes(n, exec_list_players);
        let uuids = d.literal(n, "uuids");
        d.executes(uuids, exec_list_players_uuids);
    }

    // /trigger <objective> [add|set <value>] (TriggerCommand).
    {
        let n = d.literal(root, "trigger");
        let objective = d.argument(n, "objective", ArgumentType::Objective);
        d.executes(objective, exec_trigger);
        let add = d.literal(objective, "add");
        let value = d.argument(
            add,
            "value",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(value, exec_trigger);
        let set = d.literal(objective, "set");
        let value = d.argument(
            set,
            "value",
            ArgumentType::Integer {
                min: None,
                max: None,
            },
        );
        d.executes(value, exec_trigger);
    }

    // /recipe give|take <targets> <recipe|*> (RecipeCommand).
    {
        let n = d.literal(root, "recipe");
        for action in ["give", "take"] {
            let a = d.literal(n, action);
            let targets = d.argument(a, "targets", ArgumentType::Entity);
            let all = d.literal(targets, "*");
            d.executes(all, exec_recipe);
            let recipe = d.argument(targets, "recipe", ArgumentType::ResourceLocation);
            d.executes(recipe, exec_recipe);
        }
    }

    // /item replace block|entity … with|from ; modify … (ItemCommands).
    {
        let n = d.literal(root, "item");
        let replace = d.literal(n, "replace");

        let block = d.literal(replace, "block");
        let pos = d.argument(block, "pos", ArgumentType::BlockPos);
        let slot = d.argument(pos, "slot", ArgumentType::Slot);
        let with = d.literal(slot, "with");
        let item = d.argument(with, "item", ArgumentType::Item);
        d.executes(item, exec_item_set_block);
        let count = d.argument(
            item,
            "count",
            ArgumentType::Integer {
                min: Some(1),
                max: Some(64),
            },
        );
        d.executes(count, exec_item_set_block);
        // Extension tolérante : `<item>` sans le littéral `with`.
        let direct_item = d.argument(slot, "item", ArgumentType::Item);
        d.executes(direct_item, exec_item_set_block);
        let direct_count = d.argument(
            direct_item,
            "count",
            ArgumentType::Integer {
                min: Some(1),
                max: Some(64),
            },
        );
        d.executes(direct_count, exec_item_set_block);
        let from = d.literal(slot, "from");
        let from_block = d.literal(from, "block");
        let source = d.argument(from_block, "source", ArgumentType::BlockPos);
        let source_slot = d.argument(source, "sourceSlot", ArgumentType::Slot);
        d.executes(source_slot, exec_item_from_block_to_block);
        let modifier = d.argument(source_slot, "modifier", ArgumentType::ResourceLocation);
        d.executes(modifier, exec_item_from_block_to_block);
        let from_entity = d.literal(from, "entity");
        let source = d.argument(from_entity, "source", ArgumentType::Entity);
        let source_slot = d.argument(source, "sourceSlot", ArgumentType::Slot);
        d.executes(source_slot, exec_item_from_entity_to_block);
        let modifier = d.argument(source_slot, "modifier", ArgumentType::ResourceLocation);
        d.executes(modifier, exec_item_from_entity_to_block);

        let entity = d.literal(replace, "entity");
        let targets = d.argument(entity, "targets", ArgumentType::Entity);
        let slot = d.argument(targets, "slot", ArgumentType::Slot);
        let with = d.literal(slot, "with");
        let item = d.argument(with, "item", ArgumentType::Item);
        d.executes(item, exec_item_set_entity);
        let count = d.argument(
            item,
            "count",
            ArgumentType::Integer {
                min: Some(1),
                max: Some(64),
            },
        );
        d.executes(count, exec_item_set_entity);
        let direct_item = d.argument(slot, "item", ArgumentType::Item);
        d.executes(direct_item, exec_item_set_entity);
        let direct_count = d.argument(
            direct_item,
            "count",
            ArgumentType::Integer {
                min: Some(1),
                max: Some(64),
            },
        );
        d.executes(direct_count, exec_item_set_entity);
        let from = d.literal(slot, "from");
        let from_block = d.literal(from, "block");
        let source = d.argument(from_block, "source", ArgumentType::BlockPos);
        let source_slot = d.argument(source, "sourceSlot", ArgumentType::Slot);
        d.executes(source_slot, exec_item_from_block_to_entity);
        let modifier = d.argument(source_slot, "modifier", ArgumentType::ResourceLocation);
        d.executes(modifier, exec_item_from_block_to_entity);
        let from_entity = d.literal(from, "entity");
        let source = d.argument(from_entity, "source", ArgumentType::Entity);
        let source_slot = d.argument(source, "sourceSlot", ArgumentType::Slot);
        d.executes(source_slot, exec_item_from_entity_to_entity);
        let modifier = d.argument(source_slot, "modifier", ArgumentType::ResourceLocation);
        d.executes(modifier, exec_item_from_entity_to_entity);

        let modify = d.literal(n, "modify");
        let block = d.literal(modify, "block");
        let pos = d.argument(block, "pos", ArgumentType::BlockPos);
        let slot = d.argument(pos, "slot", ArgumentType::Slot);
        let modifier = d.argument(slot, "modifier", ArgumentType::ResourceLocation);
        d.executes(modifier, exec_item_modify_block);
        let entity = d.literal(modify, "entity");
        let targets = d.argument(entity, "targets", ArgumentType::Entity);
        let slot = d.argument(targets, "slot", ArgumentType::Slot);
        let modifier = d.argument(slot, "modifier", ArgumentType::ResourceLocation);
        d.executes(modifier, exec_item_modify_entity);
    }

    // /damage <target> <amount> [<damageType> [at <location>|by <entity> [from <cause>]]]
    // (DamageCommand).
    {
        let n = d.literal(root, "damage");
        let target = d.argument(n, "target", ArgumentType::Entity);
        let amount = d.argument(target, "amount", ArgumentType::Float { min: Some(0.0), max: None });
        d.executes(amount, exec_damage);
        let damage_type = d.argument(amount, "damageType", ArgumentType::DamageType);
        d.executes(damage_type, exec_damage);
        let at = d.literal(damage_type, "at");
        let location = d.argument(at, "location", ArgumentType::Pos);
        d.executes(location, exec_damage);
        let by = d.literal(damage_type, "by");
        let entity = d.argument(by, "entity", ArgumentType::Entity);
        d.executes(entity, exec_damage);
        let from = d.literal(entity, "from");
        let cause = d.argument(from, "cause", ArgumentType::Entity);
        d.executes(cause, exec_damage);
    }

    // /ride <target> mount <vehicle> | /ride <target> dismount (RideCommand).
    {
        let n = d.literal(root, "ride");
        let target = d.argument(n, "target", ArgumentType::Entity);
        let mount = d.literal(target, "mount");
        let vehicle = d.argument(mount, "vehicle", ArgumentType::Entity);
        d.executes(vehicle, exec_ride_mount);
        let dismount = d.literal(target, "dismount");
        d.executes(dismount, exec_ride_dismount);
    }

    // /schedule function <name> <time> [append|replace] ;
    // /schedule clear <function> (ScheduleCommand).
    {
        let n = d.literal(root, "schedule");
        let function = d.literal(n, "function");
        let name = d.argument(function, "function", ArgumentType::Function);
        let time = d.argument(name, "time", ArgumentType::Time { min: Some(0) });
        d.executes(time, exec_schedule_function);
        let append = d.literal(time, "append");
        d.executes(append, exec_schedule_function);
        let replace = d.literal(time, "replace");
        d.executes(replace, exec_schedule_function);
        let clear = d.literal(n, "clear");
        let name = d.argument(clear, "function", ArgumentType::GreedyString);
        d.executes(name, exec_schedule_clear);
    }

    d
}

/// Ajoute les quatre sources de butin (`loot`, `kill`, `mine`, `fish`) sous
/// un nœud de destination (`LootCommand.addTargets`).
fn add_loot_source(d: &mut CommandDispatcher, parent: usize) {
    let loot = d.literal(parent, "loot");
    let table = d.argument(loot, "loot_table", ArgumentType::LootTable);
    d.executes(table, exec_loot);

    let kill = d.literal(parent, "kill");
    let target = d.argument(kill, "target", ArgumentType::Entity);
    d.executes(target, exec_loot);

    let mine = d.literal(parent, "mine");
    let pos = d.argument(mine, "pos", ArgumentType::BlockPos);
    d.executes(pos, exec_loot);
    let tool = d.argument(pos, "tool", ArgumentType::Item);
    d.executes(tool, exec_loot);
    for hand in ["mainhand", "offhand"] {
        let h = d.literal(pos, hand);
        d.executes(h, exec_loot);
    }

    let fish = d.literal(parent, "fish");
    let table = d.argument(fish, "loot_table", ArgumentType::LootTable);
    let pos = d.argument(table, "pos", ArgumentType::BlockPos);
    d.executes(pos, exec_loot);
    let tool = d.argument(pos, "tool", ArgumentType::Item);
    d.executes(tool, exec_loot);
    for hand in ["mainhand", "offhand"] {
        let h = d.literal(pos, hand);
        d.executes(h, exec_loot);
    }
}

// ── `/advancement` (AdvancementCommands) ───────────────────────────────────

fn advancement_location(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_string()
    } else {
        format!("minecraft:{}", raw)
    }
}

/// Nom affiché d'un advancement (`Advancement.getChatComponent` : titre du
/// `display`, sinon identifiant complet).
fn advancement_chat_name(id: &str) -> String {
    let short = id.strip_prefix("minecraft:").unwrap_or(id);
    crate::minecraft_data::advancement_registry()
        .get(short)
        .map(|def| match &def.display {
            Some(display) => display.title.resolve(),
            None => format!("minecraft:{}", short),
        })
        .unwrap_or_else(|| format!("minecraft:{}", short))
}

/// Collecte les advancements d'un mode (`AdvancementCommands.getAdvancements`).
fn advancement_mode_ids(short: &str, mode: &str) -> Vec<String> {
    let registry = crate::minecraft_data::advancement_registry();
    let mut out: Vec<String> = Vec::new();
    match mode {
        "only" => out.push(short.to_string()),
        "everything" => out.extend(registry.iter().map(|def| def.id.clone())),
        _ => {
            // `AdvancementCommands.Mode` : FROM = enfants seulement,
            // UNTIL = parents seulement, THROUGH = les deux.
            let add_parents = matches!(mode, "until" | "through");
            let add_children = matches!(mode, "from" | "through");
            if add_parents {
                let mut cursor = registry.get(short).and_then(|def| def.parent.clone());
                let mut guard = 0usize;
                while let Some(parent) = cursor {
                    if guard > registry.len() {
                        break;
                    }
                    guard += 1;
                    out.push(parent.clone());
                    cursor = registry.get(&parent).and_then(|def| def.parent.clone());
                }
            }
            out.push(short.to_string());
            if add_children {
                fn walk(registry: &crate::minecraft_data::AdvancementRegistry, id: &str, out: &mut Vec<String>) {
                    if let Some(def) = registry.get(id) {
                        for child in &def.children {
                            out.push(child.clone());
                            walk(registry, child, out);
                        }
                    }
                }
                walk(registry, short, &mut out);
            }
        }
    }
    out
}

fn exec_advancement(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    if !is_self(app, ctx, &targets) || targets == "@e" {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let action = if ctx.path.iter().any(|p| p == "grant") {
        "grant"
    } else {
        "revoke"
    };
    let raw = arg_str(ctx, "advancement").unwrap_or_default();
    let short = raw.strip_prefix("minecraft:").unwrap_or(&raw).to_string();
    if crate::minecraft_data::advancement_registry().get(&short).is_none() {
        return Err(simple(fmt_msg(
            "advancement.advancementNotFound",
            "Unknown advancement: %s",
            &[advancement_location(&raw)],
        )));
    }
    let criterion = arg_str(ctx, "criterion");
    let mode = if ctx.path.iter().any(|p| p == "only") {
        "only"
    } else if ctx.path.iter().any(|p| p == "from") {
        "from"
    } else if ctx.path.iter().any(|p| p == "until") {
        "until"
    } else if ctx.path.iter().any(|p| p == "through") {
        "through"
    } else {
        "everything"
    };
    let ids = advancement_mode_ids(&short, mode);
    let player_name = app.player_name.clone();

    if let Some(criterion) = criterion {
        let def = crate::minecraft_data::advancement_registry()
            .get(&short)
            .expect("advancement vérifié");
        if !def.criteria.iter().any(|c| c == &criterion) {
            return Err(simple(fmt_msg(
                "commands.advancement.criterionNotFound",
                "The advancement %s does not contain the criterion '%s'",
                &[advancement_chat_name(&short), criterion.clone()],
            )));
        }
        let changed = if action == "grant" {
            app.advancement_grant_criterion(&short, &criterion)
        } else {
            app.advancement_revoke_criterion(&short, &criterion)
        };
        let outcome = if changed { "success" } else { "failure" };
        let key = format!("commands.advancement.{action}.criterion.to.one.{outcome}");
        let fallback = match (action, changed) {
            ("grant", true) => "Granted criterion '%s' of advancement %s to %s",
            ("grant", false) => {
                "Couldn't grant criterion '%s' of advancement %s to %s as they already have it"
            }
            (_, true) => "Revoked criterion '%s' of advancement %s from %s",
            (_, false) => {
                "Couldn't revoke criterion '%s' of advancement %s from %s as they don't have it"
            }
        };
        let message = fmt_msg(
            &key,
            fallback,
            &[criterion, advancement_chat_name(&short), player_name],
        );
        if changed {
            success(ctx, message);
            return Ok(1);
        }
        return Err(simple(message));
    }

    let mut changed = 0i32;
    for id in &ids {
        let did = if action == "grant" {
            app.advancement_grant_all(id)
        } else {
            app.advancement_revoke_all(id)
        };
        if did {
            changed += 1;
        }
    }
    let one = ids.len() == 1;
    let outcome = if changed > 0 { "success" } else { "failure" };
    let key = format!(
        "commands.advancement.{action}.{}.to.one.{outcome}",
        if one { "one" } else { "many" }
    );
    let first = ids.first().map(|id| advancement_chat_name(id)).unwrap_or_default();
    let fallback = match (action, one, changed > 0) {
        ("grant", true, true) => "Granted the advancement %s to %s",
        ("grant", true, false) => {
            "Couldn't grant advancement %s to %s as they already have it"
        }
        ("grant", false, true) => "Granted %s advancements to %s",
        ("grant", false, false) => {
            "Couldn't grant %s advancements to %s as they already have them"
        }
        (_, true, true) => "Revoked the advancement %s from %s",
        (_, true, false) => {
            "Couldn't revoke advancement %s from %s as they don't have it"
        }
        (_, false, true) => "Revoked %s advancements from %s",
        (_, false, false) => {
            "Couldn't revoke %s advancements from %s as they don't have them"
        }
    };
    let (first_arg, second_arg) = if one {
        (first, player_name)
    } else {
        (ids.len().to_string(), player_name)
    };
    let message = fmt_msg(&key, fallback, &[first_arg, second_arg]);
    if changed > 0 {
        success(ctx, message);
        Ok(changed)
    } else {
        Err(simple(message))
    }
}

// ── `/loot` (LootCommand 1.20.1) ────────────────────────────────────────────

/// Nom affiché d'une pile de butin (`ItemStack.getDisplayName`).
fn loot_stack_name(stack: &crate::inventory::ItemStack) -> String {
    if stack.is_empty() {
        return "Air".to_string();
    }
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
            .map(|s| s.to_string())
            .unwrap_or_else(|| stack.id.to_string())
    } else {
        crate::minecraft_data::block_name(stack.id).to_string()
    };
    let block_id = if stack.item {
        0
    } else {
        stack.id
    };
    item_display_name(&name, block_id)
}

/// Source de butin demandée (`loot`/`kill`/`mine`/`fish`).
enum LootSource {
    Table(String),
    Kill(String),
    /// Position, nom d'outil (`tool`/mainhand/offhand), cisailles.
    Mine([i32; 3], Option<String>, bool),
    Fish(String, [i32; 3], Option<String>, bool),
}

/// Nom court d'une pile de la main (`getSourceHandItem`).
fn held_stack_name(app: &App, offhand: bool) -> Option<String> {
    let slot = if offhand {
        crate::inventory::OFFHAND_SLOT
    } else {
        app.inventory.selected_slot()
    };
    let stack = app.inventory.slots.get(slot)?;
    if stack.is_empty() {
        return None;
    }
    Some(if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)?.to_string()
    } else {
        crate::minecraft_data::block_name(stack.id).to_string()
    })
}

fn loot_source(
    app: &App,
    ctx: &Context,
    tool_arg: Option<&str>,
) -> Result<LootSource, CommandSyntaxException> {
    let origin_pose = player_pose(app, ctx)?;
    let source_kind = ctx
        .path
        .iter()
        .enumerate()
        .find(|(i, p)| {
            *i > 0 && matches!(p.as_str(), "loot" | "kill" | "mine" | "fish")
        })
        .map(|(_, p)| p.clone())
        .unwrap_or_default();
    match source_kind.as_str() {
        "loot" => Ok(LootSource::Table(
            arg_str(ctx, "loot_table").unwrap_or_default(),
        )),
        "kill" => Ok(LootSource::Kill(arg_entity(ctx, "target").unwrap_or_default())),
        "mine" => {
            let coords = ctx
                .pos("pos")
                .ok_or_else(|| simple("Missing position"))?;
            let p = coords.resolve_block(origin_pose.0, origin_pose.1, origin_pose.2);
            let item = if let Some(name) = tool_arg {
                Some(name.to_string())
            } else if ctx.path.iter().any(|p| p == "mainhand") {
                held_stack_name(app, false)
            } else if ctx.path.iter().any(|p| p == "offhand") {
                held_stack_name(app, true)
            } else {
                None
            };
            let shears = item.as_deref() == Some("shears");
            Ok(LootSource::Mine(p, item, shears))
        }
        _ => {
            let table = arg_str(ctx, "loot_table").unwrap_or_default();
            let coords = ctx
                .pos("pos")
                .ok_or_else(|| simple("Missing position"))?;
            let p = coords.resolve_block(origin_pose.0, origin_pose.1, origin_pose.2);
            let item = if let Some(name) = tool_arg {
                Some(name.to_string())
            } else if ctx.path.iter().any(|p| p == "mainhand") {
                held_stack_name(app, false)
            } else if ctx.path.iter().any(|p| p == "offhand") {
                held_stack_name(app, true)
            } else {
                None
            };
            let shears = item.as_deref() == Some("shears");
            Ok(LootSource::Fish(table, p, item, shears))
        }
    }
}

/// Distribute une pile dans le premier conteneur (slots fusionnés) —
/// `LootCommand.distributeToContainer`.
fn distribute_to_container(
    slots: &mut [crate::inventory::ItemStack],
    mut stack: crate::inventory::ItemStack,
) -> bool {
    let mut moved = false;
    for slot in slots.iter_mut() {
        if stack.is_empty() {
            break;
        }
        if slot.is_empty() {
            *slot = stack;
            moved = true;
            break;
        }
        if slot.same_kind(stack) && slot.count < crate::inventory::MAX_STACK {
            let space = crate::inventory::MAX_STACK - slot.count;
            let n = space.min(stack.count);
            slot.count += n;
            stack.count -= n;
            moved = true;
        }
    }
    moved
}

fn drop_loot_in_world(app: &mut App, stacks: &[crate::inventory::ItemStack], pos: [f64; 3]) {
    for stack in stacks {
        if stack.is_empty() {
            continue;
        }
        let (item_id, block_id) = if stack.item {
            (
                stack.id,
                crate::minecraft_data::item_for_block(stack.id).unwrap_or(0),
            )
        } else {
            (
                crate::minecraft_data::item_for_block(stack.id).unwrap_or(0),
                stack.id,
            )
        };
        let entity = crate::entity::ItemEntity::spawn_item(
            item_id,
            block_id,
            stack.count as u32,
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
            &mut app.rng,
        );
        app.items.push(entity);
    }
}

fn exec_loot(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let tool_arg = ctx.item("tool").map(|s| s.to_string());
    let source = loot_source(app, ctx, tool_arg.as_deref())?;
    let mut table_name: Option<String> = None;
    let stacks: Vec<crate::inventory::ItemStack> = match &source {
        LootSource::Table(table) => crate::minecraft_data::loot::roll(table, &mut app.rng),
        LootSource::Kill(entity) => {
            if !is_self(app, ctx, entity) {
                return Err(simple(msg(
                    "argument.entity.notfound.entity",
                    "No entity was found",
                )));
            }
            // Le joueur (seule entité sélectionnable du moteur) n'a pas de
            // table de butin : `ERROR_NO_LOOT_TABLE` Vanilla.
            let name = app.player_name.clone();
            return Err(simple(fmt_msg(
                "commands.drop.no_loot_table",
                "Entity %s has no loot table",
                &[name],
            )));
        }
        LootSource::Mine(pos, item, shears) => {
            let world = app
                .world
                .lock()
                .map_err(|_| simple("World lock poisoned"))?;
            if world.get_chunk(pos[0].div_euclid(16), pos[2].div_euclid(16)).is_none() {
                return Err(simple(msg(
                    "argument.pos.unloaded",
                    "That position is not loaded",
                )));
            }
            let state = world.get_state_world(pos[0], pos[1], pos[2]);
            let block = crate::world::block::block_of_state(state);
            let name = crate::minecraft_data::block_name(block).to_string();
            drop(world);
            table_name = Some(format!("minecraft:blocks/{}", name));
            let neighbors = |_dx: i32, _dy: i32, _dz: i32| None;
            let tool = crate::minecraft_data::loot::HeldTool {
                item: item.as_deref(),
                enchantments: &[],
                shears: *shears,
                correct_for_drops: true,
            };
            let lctx = crate::minecraft_data::loot::LootContext::with_neighbor_tool(
                state, &neighbors, tool,
            );
            crate::minecraft_data::loot::roll_block(&name, &lctx, &mut app.rng)
        }
        LootSource::Fish(table, _pos, item, shears) => {
            let tool = crate::minecraft_data::loot::HeldTool {
                item: item.as_deref(),
                enchantments: &[],
                shears: *shears,
                correct_for_drops: true,
            };
            let lctx = crate::minecraft_data::loot::LootContext::with_state_tool(0, tool);
            crate::minecraft_data::loot::roll_with(table, &lctx, &mut app.rng)
        }
    };

    let destination = ctx
        .path
        .iter()
        .find(|p| matches!(p.as_str(), "replace" | "insert" | "give" | "spawn"))
        .cloned()
        .unwrap_or_default();
    let mut accepted: Vec<crate::inventory::ItemStack> = Vec::new();

    match destination.as_str() {
        "give" => {
            let players = arg_entity(ctx, "players").unwrap_or_default();
            if !is_self(app, ctx, &players) || players == "@e" {
                return Err(simple(msg(
                    "argument.entity.notfound.player",
                    "No player was found",
                )));
            }
            for stack in &stacks {
                let rem = app.inventory.add_stack_remainder(*stack);
                if rem.is_empty() {
                    accepted.push(*stack);
                }
            }
        }
        "spawn" => {
            let pose = player_pose(app, ctx)?;
            let coords = ctx
                .pos("targetPos")
                .ok_or_else(|| simple("Missing position"))?;
            let p = coords.resolve(pose.0, pose.1, pose.2);
            drop_loot_in_world(app, &stacks, p);
            accepted = stacks.clone();
        }
        "insert" => {
            let pose = player_pose(app, ctx)?;
            let coords = ctx
                .pos("targetPos")
                .ok_or_else(|| simple("Missing position"))?;
            let p = coords.resolve_block(pose.0, pose.1, pose.2);
            let mut container = crate::world::block_entity::get((p[0], p[1], p[2])).ok_or_else(|| {
                simple(fmt_msg(
                    "commands.item.target.not_a_container",
                    "Target position %s, %s, %s is not a container",
                    &[p[0].to_string(), p[1].to_string(), p[2].to_string()],
                ))
            })?;
            let mut any = false;
            {
                let slots = container.slots_mut();
                for stack in &stacks {
                    if distribute_to_container(slots, *stack) {
                        any = true;
                        accepted.push(*stack);
                    }
                }
            }
            if any {
                crate::world::block_entity::store((p[0], p[1], p[2]), container);
            }
        }
        "replace" if ctx.path.iter().any(|p| p == "entity") => {
            let entities = arg_entity(ctx, "entities").unwrap_or_default();
            if !is_self(app, ctx, &entities) || entities == "@e" {
                return Err(simple(msg(
                    "argument.entity.notfound.player",
                    "No player was found",
                )));
            }
            let slot = ctx.int("slot").unwrap_or(0);
            let count = ctx.int("count").unwrap_or(stacks.len() as i32).max(0);
            if slot < 0 || slot as usize >= crate::inventory::INVENTORY_TOTAL {
                return Err(simple(fmt_msg(
                    "commands.item.target.no_such_slot",
                    "The target does not have slot %s",
                    &[slot.to_string()],
                )));
            }
            for i in 0..count {
                let target = slot + i;
                if target as usize >= crate::inventory::INVENTORY_TOTAL {
                    break;
                }
                let stack = stacks
                    .get(i as usize)
                    .copied()
                    .unwrap_or(crate::inventory::ItemStack::EMPTY);
                app.inventory.slots[target as usize] = stack;
                accepted.push(stack);
            }
        }
        "replace" => {
            let pose = player_pose(app, ctx)?;
            let coords = ctx
                .pos("targetPos")
                .ok_or_else(|| simple("Missing position"))?;
            let p = coords.resolve_block(pose.0, pose.1, pose.2);
            let slot = ctx.int("slot").unwrap_or(0);
            let count = ctx.int("count").unwrap_or(stacks.len() as i32).max(0);
            let mut container = crate::world::block_entity::get((p[0], p[1], p[2])).ok_or_else(|| {
                simple(fmt_msg(
                    "commands.item.target.not_a_container",
                    "Target position %s, %s, %s is not a container",
                    &[p[0].to_string(), p[1].to_string(), p[2].to_string()],
                ))
            })?;
            let size = container.slots().len();
            if slot < 0 || slot as usize >= size {
                return Err(simple(fmt_msg(
                    "commands.item.target.no_such_slot",
                    "The target does not have slot %s",
                    &[slot.to_string()],
                )));
            }
            {
                let slots = container.slots_mut();
                for i in 0..count {
                    let target = (slot + i) as usize;
                    if target >= slots.len() {
                        break;
                    }
                    let stack = stacks
                        .get(i as usize)
                        .copied()
                        .unwrap_or(crate::inventory::ItemStack::EMPTY);
                    slots[target] = stack;
                    accepted.push(stack);
                }
            }
            crate::world::block_entity::store((p[0], p[1], p[2]), container);
        }
        _ => {
            return Err(simple(msg(
                "commands.drop.no_loot_table",
                "Entity has no loot table",
            )))
        }
    }

    let table_suffix = table_name.is_some();
    let message = match (accepted.len(), table_suffix) {
        (1, false) => fmt_msg(
            "commands.drop.success.single",
            "Dropped %s %s",
            &[
                accepted[0].count.to_string(),
                loot_stack_name(&accepted[0]),
            ],
        ),
        (1, true) => fmt_msg(
            "commands.drop.success.single_with_table",
            "Dropped %s %s from loot table %s",
            &[
                accepted[0].count.to_string(),
                loot_stack_name(&accepted[0]),
                table_name.clone().unwrap_or_default(),
            ],
        ),
        (n, false) => fmt_msg(
            "commands.drop.success.multiple",
            "Dropped %s items",
            &[n.to_string()],
        ),
        (n, true) => fmt_msg(
            "commands.drop.success.multiple_with_table",
            "Dropped %s items from loot table %s",
            &[n.to_string(), table_name.clone().unwrap_or_default()],
        ),
    };
    success(ctx, message);
    Ok(accepted.len() as i32)
}

// ── `/place` (PlaceCommand) ─────────────────────────────────────────────────

fn command_block_pos(app: &App, ctx: &Context) -> Result<[i32; 3], CommandSyntaxException> {
    let origin = ctx
        .source
        .as_ref()
        .map(|s| s.position)
        .or_else(|| {
            app.player.as_ref().map(|p| {
                [
                    p.position.x as f64,
                    p.position.y as f64,
                    p.position.z as f64,
                ]
            })
        })
        .ok_or_else(|| {
            simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            ))
        })?;
    Ok([
        origin[0].floor() as i32,
        origin[1].floor() as i32,
        origin[2].floor() as i32,
    ])
}

/// Vue monde vivante pour `StructureWorld` : les écritures passent par
/// `World::set_state_world` et sont mémorisées pour `modified_blocks`.
struct LiveStructureWorld<'a> {
    world: &'a mut crate::world::world::World,
    generator: &'a crate::world::gen::chunk_gen::OverworldGenerator,
    modified: Vec<((i32, i32, i32), u16)>,
}

impl crate::world::gen::structure::piece::StructureWorld for LiveStructureWorld<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        self.world.get_state_world(x, y, z)
    }

    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if self.world.get_chunk(x.div_euclid(16), z.div_euclid(16)).is_none() {
            return;
        }
        self.world.set_state_world(x, y, z, state);
        self.modified.push(((x, y, z), state));
    }

    fn get_height(
        &self,
        kind: crate::world::gen::chunk_gen::HeightmapKind,
        x: i32,
        z: i32,
    ) -> i32 {
        self.generator.base_height_of(x, z, kind)
    }

    fn min_y(&self) -> i32 {
        self.generator.settings.min_y
    }

    fn max_y(&self) -> i32 {
        self.generator.settings.min_y + self.generator.settings.height
    }

    fn seed(&self) -> i64 {
        self.generator.seed
    }

    fn set_chest_loot(&mut self, x: i32, y: i32, z: i32, table: &str) {
        crate::world::block_entity::pending_loot::set_pending_chest_loot((x, y, z), table);
    }

    fn template(
        &self,
        name: &str,
    ) -> Option<std::rc::Rc<crate::world::gen::structure::template::StructureTemplate>> {
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        self.generator.template(short).ok()
    }
}

fn place_pieces_live(
    app: &mut App,
    generator: &crate::world::gen::chunk_gen::OverworldGenerator,
    pieces: &mut [crate::world::gen::structure::structures::Piece],
    rng: &mut crate::world::gen::rng::Rng,
    seed: i64,
) -> bool {
    if pieces.is_empty() {
        return false;
    }
    let boxes: Vec<crate::world::gen::structure::bounding::BoundingBox> =
        pieces.iter().map(|p| p.base().bounding_box).collect();
    let Some(bbox) = crate::world::gen::structure::bounding::BoundingBox::encapsulating(&boxes)
    else {
        return false;
    };
    let first = pieces[0].base().bounding_box;
    let (cx0, _, cz0) = first.center();
    let original_pos = (cx0, first.min_y, cz0);
    let min_chunk = (bbox.min_x.div_euclid(16), bbox.min_z.div_euclid(16));
    let max_chunk = (bbox.max_x.div_euclid(16), bbox.max_z.div_euclid(16));
    let min_y = generator.settings.min_y;
    let max_y = min_y + generator.settings.height;
    let mut guard = match app.world.lock() {
        Ok(w) => w,
        Err(_) => return false,
    };
    // Tous les chunks touchés doivent être chargés (`checkLoaded`).
    for cx in min_chunk.0..=max_chunk.0 {
        for cz in min_chunk.1..=max_chunk.1 {
            if guard.get_chunk(cx, cz).is_none() {
                return false;
            }
        }
    }
    let mut live = LiveStructureWorld {
        world: &mut guard,
        generator,
        modified: Vec::new(),
    };
    for cx in min_chunk.0..=max_chunk.0 {
        for cz in min_chunk.1..=max_chunk.1 {
            let mut writable = crate::world::gen::structure::bounding::BoundingBox::new(
                cx * 16,
                min_y + 1,
                cz * 16,
                cx * 16 + 15,
                max_y - 1,
                cz * 16 + 15,
            );
            for piece in pieces.iter_mut() {
                if piece.base().bounding_box.intersects(&writable) {
                    piece.post_process(&mut live, rng, &mut writable, original_pos, seed);
                }
            }
        }
    }
    let modified = std::mem::take(&mut live.modified);
    drop(live);
    drop(guard);
    for (pos, state) in modified {
        app.modified_blocks.insert(pos, state);
    }
    true
}

fn place_feature_live(
    app: &mut App,
    feature_name: &str,
    origin: [i32; 3],
    seed: i64,
) -> bool {
    use crate::world::gen::feature::{place_feature, Pos, WorldGenRegion};
    let Some(generator) = crate::world::gen::world_gen_rc_dim(
        seed,
        app.world
            .lock()
            .map(|w| w.dimension)
            .unwrap_or(crate::world::gen::dimension::Dimension::Overworld),
    ) else {
        return false;
    };
    let short = feature_name
        .strip_prefix("minecraft:")
        .unwrap_or(feature_name);
    let Some(feature) = generator
        .features
        .configured_all
        .get(short)
        .or_else(|| generator.features.configured_all.get(feature_name))
        .cloned()
    else {
        return false;
    };
    let center = (origin[0].div_euclid(16), origin[2].div_euclid(16));
    let mut arcs = Vec::with_capacity(9);
    let mut keys = [(0i32, 0i32); 9];
    let mut guard = match app.world.lock() {
        Ok(w) => w,
        Err(_) => return false,
    };
    for dz in -1..=1 {
        for dx in -1..=1 {
            let key = (center.0 + dx, center.1 + dz);
            let Some(arc) = guard.chunks.get(&key).cloned() else {
                return false;
            };
            keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
            arcs.push(arc);
        }
    }
    let before: Vec<Vec<u16>> = arcs
        .iter()
        .map(|arc| {
            let chunk = arc.lock().expect("chunk");
            let mut states = Vec::with_capacity(
                crate::world::chunk::CHUNK_SIZE_X
                    * crate::world::chunk::CHUNK_SIZE_Y
                    * crate::world::chunk::CHUNK_SIZE_Z,
            );
            for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
                for z in 0..crate::world::chunk::CHUNK_SIZE_Z {
                    for x in 0..crate::world::chunk::CHUNK_SIZE_X {
                        states.push(chunk.get_state(x, y, z));
                    }
                }
            }
            states
        })
        .collect();
    let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().expect("chunk")).collect();
    let mask = crate::world::gen::carver::CarvingMask::new(
        generator.settings.min_y,
        generator.settings.height,
    );
    let vanilla = Pos::new(
        origin[0],
        origin[1] + generator.settings.min_y,
        origin[2],
    );
    let mut region = WorldGenRegion::new(guards, keys, center, &generator, &mask);
    let mut rng =
        crate::world::gen::rng::Rng::legacy_positional_at(seed, origin[0], vanilla.y, origin[2]);
    let placed = place_feature(&feature, &mut region, &mut rng, vanilla);
    let written = region.written_chunks();
    drop(region);
    if !placed {
        return false;
    }
    let mut changes = Vec::new();
    for key in written {
        let Some(index) = keys.iter().position(|k| *k == key) else {
            continue;
        };
        let Some(arc) = guard.chunks.get(&key).cloned() else {
            continue;
        };
        let chunk = arc.lock().expect("chunk");
        let mut i = 0usize;
        for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
            for z in 0..crate::world::chunk::CHUNK_SIZE_Z {
                for x in 0..crate::world::chunk::CHUNK_SIZE_X {
                    let state = chunk.get_state(x, y, z);
                    if before[index][i] != state {
                        changes.push((
                            (key.0 * 16 + x as i32, y as i32, key.1 * 16 + z as i32),
                            state,
                        ));
                    }
                    i += 1;
                }
            }
        }
    }
    drop(guard);
    for (pos, state) in changes {
        app.modified_blocks.insert(pos, state);
    }
    true
}

fn exec_place(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let sub = ctx
        .path
        .iter()
        .find(|p| matches!(p.as_str(), "feature" | "jigsaw" | "structure" | "template"))
        .cloned()
        .unwrap_or_default();
    let default_pos = command_block_pos(app, ctx)?;
    let (seed, dimension) = {
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        (world.generator.seed(), world.dimension)
    };
    let Some(generator) = crate::world::gen::world_gen_rc_dim(seed, dimension) else {
        return Err(simple(msg("commands.place.structure.failed", "Failed to place structure")));
    };

    match sub.as_str() {
        "feature" => {
            let raw = arg_str(ctx, "feature").unwrap_or_default();
            let short = raw.strip_prefix("minecraft:").unwrap_or(&raw);
            let feature_file = std::path::Path::new(
                crate::world::gen::router::DEFAULT_DATA_ROOT,
            )
            .join("configured_feature")
            .join(format!("{}.json", short));
            if !feature_file.is_file() {
                return Err(simple(fmt_msg(
                    "commands.place.feature.invalid",
                    "There is no feature with type \"%s\"",
                    &[advancement_location(&raw)],
                )));
            }
            let pos = match ctx.pos("pos") {
                Some(coords) => {
                    let (origin, yaw, pitch) = player_pose(app, ctx)?;
                    coords.resolve_block(origin, yaw, pitch)
                }
                None => default_pos,
            };
            if !place_feature_live(app, short, pos, seed) {
                return Err(simple(msg(
                    "commands.place.feature.failed",
                    "Failed to place feature",
                )));
            }
            success(
                ctx,
                fmt_msg(
                    "commands.place.feature.success",
                    "Placed \"%s\" at %s, %s, %s",
                    &[
                        advancement_location(&raw),
                        pos[0].to_string(),
                        pos[1].to_string(),
                        pos[2].to_string(),
                    ],
                ),
            );
            Ok(1)
        }
        "structure" => {
            let raw = arg_str(ctx, "structure").unwrap_or_default();
            let short = raw.strip_prefix("minecraft:").unwrap_or(&raw);
            let Some(&structure_index) = generator.structures.by_short.get(short) else {
                return Err(simple(fmt_msg(
                    "commands.place.structure.invalid",
                    "There is no structure with type \"%s\"",
                    &[advancement_location(&raw)],
                )));
            };
            let pos = match ctx.pos("pos") {
                Some(coords) => {
                    let (origin, yaw, pitch) = player_pose(app, ctx)?;
                    coords.resolve_block(origin, yaw, pitch)
                }
                None => default_pos,
            };
            let def = &generator.structures.structures[structure_index];
            let mut random = crate::world::gen::rng::Rng::legacy_seed(0);
            random.set_large_feature_seed(seed, pos[0].div_euclid(16), pos[2].div_euclid(16));
            let mut gctx = crate::world::gen::structure::GenContext {
                gen: &generator,
                chunk: (pos[0].div_euclid(16), pos[2].div_euclid(16)),
                random,
                seed,
            };
            let Some((_stub, mut pieces)) =
                crate::world::gen::structure::structures::find_valid_generation_point(
                    &mut gctx,
                    &def.kind,
                    &def.biomes,
                )
            else {
                return Err(simple(msg(
                    "commands.place.structure.failed",
                    "Failed to place structure",
                )));
            };
            let mut rng = crate::world::gen::rng::Rng::legacy_seed(
                crate::world::gen::rng::mth_get_seed(pos[0], pos[1], pos[2]) as i64,
            );
            if !place_pieces_live(app, &generator, &mut pieces, &mut rng, seed) {
                return Err(simple(msg(
                    "commands.place.structure.failed",
                    "Failed to place structure",
                )));
            }
            success(
                ctx,
                fmt_msg(
                    "commands.place.structure.success",
                    "Generated structure \"%s\" at %s, %s, %s",
                    &[
                        advancement_location(&raw),
                        pos[0].to_string(),
                        pos[1].to_string(),
                        pos[2].to_string(),
                    ],
                ),
            );
            Ok(1)
        }
        "jigsaw" => {
            let pool_raw = arg_str(ctx, "pool").unwrap_or_default();
            let pool_short = pool_raw.strip_prefix("minecraft:").unwrap_or(&pool_raw);
            if generator.structures.pools.get(pool_short).is_none() {
                return Err(simple(fmt_msg(
                    "commands.place.jigsaw.invalid",
                    "There is no template pool with type \"%s\"",
                    &[advancement_location(&pool_raw)],
                )));
            }
            let target = arg_str(ctx, "target").unwrap_or_default();
            let target_short = target.strip_prefix("minecraft:").unwrap_or(&target);
            let depth = ctx.int("max_depth").unwrap_or(1).clamp(1, 7);
            let pos = match ctx.pos("position") {
                Some(coords) => {
                    let (origin, yaw, pitch) = player_pose(app, ctx)?;
                    coords.resolve_block(origin, yaw, pitch)
                }
                None => default_pos,
            };
            let config = crate::world::gen::structure::jigsaw::JigsawConfig {
                start_pool: pool_short.to_string(),
                start_jigsaw_name: Some(target_short.to_string()),
                max_depth: depth,
                start_height: pos[1],
                use_expansion_hack: false,
                project_start_to_heightmap: None,
                max_distance_from_center: 128,
            };
            let mut random = crate::world::gen::rng::Rng::legacy_seed(0);
            random.set_large_feature_seed(seed, pos[0].div_euclid(16), pos[2].div_euclid(16));
            let mut gctx = crate::world::gen::structure::GenContext {
                gen: &generator,
                chunk: (pos[0].div_euclid(16), pos[2].div_euclid(16)),
                random,
                seed,
            };
            let Some((stub, mut pieces)) =
                crate::world::gen::structure::jigsaw::add_pieces(&mut gctx, &config)
            else {
                return Err(simple(msg(
                    "commands.place.jigsaw.failed",
                    "Failed to generate jigsaw",
                )));
            };
            let (dx, dz) = (pos[0] - stub.0, pos[2] - stub.2);
            for piece in &mut pieces {
                if let crate::world::gen::structure::structures::Piece::Jigsaw(jigsaw) = piece {
                    jigsaw.move_(dx, 0, dz);
                }
            }
            let mut rng = crate::world::gen::rng::Rng::legacy_seed(
                crate::world::gen::rng::mth_get_seed(pos[0], pos[1], pos[2]) as i64,
            );
            if !place_pieces_live(app, &generator, &mut pieces, &mut rng, seed) {
                return Err(simple(msg(
                    "commands.place.jigsaw.failed",
                    "Failed to generate jigsaw",
                )));
            }
            success(
                ctx,
                fmt_msg(
                    "commands.place.jigsaw.success",
                    "Generated jigsaw at %s, %s, %s",
                    &[
                        pos[0].to_string(),
                        pos[1].to_string(),
                        pos[2].to_string(),
                    ],
                ),
            );
            Ok(1)
        }
        _ => {
            let raw = arg_str(ctx, "template").unwrap_or_default();
            let short = raw.strip_prefix("minecraft:").unwrap_or(&raw);
            let template = match generator.template(short) {
                Ok(template) => template,
                Err(_) => {
                    return Err(simple(fmt_msg(
                        "commands.place.template.invalid",
                        "There is no template with id \"%s\"",
                        &[advancement_location(&raw)],
                    )))
                }
            };
            let pos = match ctx.pos("pos") {
                Some(coords) => {
                    let (origin, yaw, pitch) = player_pose(app, ctx)?;
                    coords.resolve_block(origin, yaw, pitch)
                }
                None => default_pos,
            };
            let size = template.size;
            let min_chunk = (pos[0].div_euclid(16), pos[2].div_euclid(16));
            let max_chunk = (
                (pos[0] + size.0 - 1).div_euclid(16),
                (pos[2] + size.2 - 1).div_euclid(16),
            );
            if let Ok(world) = app.world.lock() {
                for cx in min_chunk.0..=max_chunk.0 {
                    for cz in min_chunk.1..=max_chunk.1 {
                        if world.get_chunk(cx, cz).is_none() {
                            return Err(simple(msg(
                                "argument.pos.unloaded",
                                "That position is not loaded",
                            )));
                        }
                    }
                }
            }
            let rotation = match arg_str(ctx, "rotation").as_deref() {
                Some("clockwise_90") => crate::world::gen::structure::piece::Rotation::Clockwise90,
                Some("180") => crate::world::gen::structure::piece::Rotation::Clockwise180,
                Some("counterclockwise_90") => {
                    crate::world::gen::structure::piece::Rotation::CounterClockwise90
                }
                _ => crate::world::gen::structure::piece::Rotation::None,
            };
            let mirror = match arg_str(ctx, "mirror").as_deref() {
                Some("left_right") => crate::world::gen::structure::piece::Mirror::LeftRight,
                Some("front_back") => crate::world::gen::structure::piece::Mirror::FrontBack,
                _ => crate::world::gen::structure::piece::Mirror::None,
            };
            let integrity = ctx.double("integrity").unwrap_or(1.0) as f32;
            let template_seed = ctx.int("seed").unwrap_or(0);
            let mut settings = crate::world::gen::structure::template::StructurePlaceSettings::default()
                .set_rotation(rotation)
                .set_mirror(mirror);
            if integrity < 1.0 {
                settings.processors.push(
                    crate::world::gen::structure::template::Processor::BlockRot {
                        integrity,
                        rottable: None,
                    },
                );
            }
            let mut rng = crate::world::gen::rng::Rng::legacy_seed(template_seed as i64);
            let mut guard = app
                .world
                .lock()
                .map_err(|_| simple("World lock poisoned"))?;
            let mut live = LiveStructureWorld {
                world: &mut guard,
                generator: &generator,
                modified: Vec::new(),
            };
            let placed = template.place_in_world(&mut live, (pos[0], pos[1], pos[2]), (pos[0], pos[1], pos[2]), &settings, &mut rng);
            let modified = std::mem::take(&mut live.modified);
            drop(live);
            drop(guard);
            if !placed {
                return Err(simple(msg(
                    "commands.place.template.failed",
                    "Failed to place template",
                )));
            }
            for (pos, state) in modified {
                app.modified_blocks.insert(pos, state);
            }
            success(
                ctx,
                fmt_msg(
                    "commands.place.template.success",
                    "Loaded template \"%s\" at %s, %s, %s",
                    &[
                        advancement_location(&raw),
                        pos[0].to_string(),
                        pos[1].to_string(),
                        pos[2].to_string(),
                    ],
                ),
            );
            Ok(1)
        }
    }
}

// ── `/setworldspawn`, `/spawnpoint`, `/difficulty`, `/forceload` ────────────

fn resolve_angle(app: &App, ctx: &Context) -> Result<f32, CommandSyntaxException> {
    let Some(super::types::ArgValue::Angle(coord)) = ctx.args.get("angle") else {
        return Ok(0.0);
    };
    let value = coord.value() as f32;
    let angle = if coord.is_relative() {
        value + player_pose(app, ctx)?.1
    } else {
        value
    };
    // `Mth.wrapDegrees`.
    let mut wrapped = angle % 360.0;
    if wrapped >= 180.0 {
        wrapped -= 360.0;
    }
    if wrapped < -180.0 {
        wrapped += 360.0;
    }
    Ok(wrapped)
}

fn check_spawnable(pos: [i32; 3]) -> Result<(), CommandSyntaxException> {
    let in_bounds = pos[0] >= -30_000_000
        && pos[0] < 30_000_000
        && pos[2] >= -30_000_000
        && pos[2] < 30_000_000
        && pos[1] >= -20_000_000
        && pos[1] < 20_000_000;
    if in_bounds {
        Ok(())
    } else {
        Err(simple(msg(
            "argument.pos.outofbounds",
            "That position is outside the allowed boundaries.",
        )))
    }
}

fn exec_setworldspawn(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let pos = match ctx.pos("pos") {
        Some(coords) => {
            let (origin, yaw, pitch) = player_pose(app, ctx)?;
            coords.resolve_block(origin, yaw, pitch)
        }
        None => command_block_pos(app, ctx)?,
    };
    check_spawnable(pos)?;
    let angle = resolve_angle(app, ctx)?;
    app.spawn_pos = Point3::new(pos[0] as f32 + 0.5, pos[1] as f32, pos[2] as f32 + 0.5);
    success(
        ctx,
        fmt_msg(
            "commands.setworldspawn.success",
            "Set the world spawn point to %s, %s, %s [%s]",
            &[
                pos[0].to_string(),
                pos[1].to_string(),
                pos[2].to_string(),
                format!("{:.1}", angle),
            ],
        ),
    );
    Ok(1)
}

fn exec_spawnpoint(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if let Some(targets) = arg_entity(ctx, "targets") {
        if !is_self(app, ctx, &targets) || targets == "@e" {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    let pos = match ctx.pos("pos") {
        Some(coords) => {
            let (origin, yaw, pitch) = player_pose(app, ctx)?;
            coords.resolve_block(origin, yaw, pitch)
        }
        None => command_block_pos(app, ctx)?,
    };
    check_spawnable(pos)?;
    let angle = resolve_angle(app, ctx)?;
    app.spawn_pos = Point3::new(pos[0] as f32 + 0.5, pos[1] as f32, pos[2] as f32 + 0.5);
    let dimension = app
        .world
        .lock()
        .map(|w| w.dimension.key().to_string())
        .unwrap_or_else(|_| "minecraft:overworld".to_string());
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.spawnpoint.success.single",
            "Set spawn point to %s, %s, %s [%s] in %s for %s",
            &[
                pos[0].to_string(),
                pos[1].to_string(),
                pos[2].to_string(),
                format!("{:.1}", angle),
                dimension,
                player,
            ],
        ),
    );
    Ok(1)
}

/// `/warden_spawn_tracker clear|set <warning_level>` (`WardenSpawnTrackerCommand`,
/// 1.20.1) : cible le joueur local (`getPlayerOrException`), remet à zéro ou
/// borne le niveau 0..=4 dans le tracker partagé par les hurleurs sculk.
fn exec_warden_spawn_tracker(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    if app.player.is_none() {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let player_name = app.player_name.clone();
    let Ok(mut world) = app.world.lock() else {
        return Err(simple(
            "command.failed",
        ));
    };
    if ctx.last_node_name == "clear" {
        world.local_player.tracker.reset();
        success(
            ctx,
            fmt_msg(
                "commands.warden_spawn_tracker.clear.success.single",
                "Reset spawn tracker for %s",
                &[player_name],
            ),
        );
        return Ok(1);
    }
    let level = match ctx.args.get("warning_level") {
        Some(crate::command::types::ArgValue::Int(v)) => *v,
        _ => 0,
    }
    .clamp(0, crate::world::block_entity::sculk_shrieker::MAX_WARNING_LEVEL);
    world.local_player.tracker.set_warning_level(level);
    success(
        ctx,
        fmt_msg(
            "commands.warden_spawn_tracker.set.success.single",
            "Set spawn tracker warning level to %s for %s",
            &[level.to_string(), player_name],
        ),
    );
    Ok(1)
}

fn exec_difficulty(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let mode = ctx.last_node_name.clone();
    let (index, key) = match mode.as_str() {
        "peaceful" => (0usize, "peaceful"),
        "easy" => (1, "easy"),
        "normal" => (2, "normal"),
        "hard" => (3, "hard"),
        _ => {
            let display = match app.worlds.difficulty {
                0 => "Peaceful",
                1 => "Easy",
                2 => "Normal",
                _ => "Hard",
            };
            success(
                ctx,
                fmt_msg(
                    "commands.difficulty.query",
                    "The difficulty is %s",
                    &[display.to_string()],
                ),
            );
            return Ok(app.worlds.difficulty as i32);
        }
    };
    let display = msg(&format!("options.difficulty.{}", key), "");
    if app.worlds.difficulty == index {
        return Err(simple(fmt_msg(
            "commands.difficulty.failure",
            "The difficulty did not change; it is already set to %s",
            &[key.to_string()],
        )));
    }
    app.worlds.difficulty = index;
    success(
        ctx,
        fmt_msg(
            "commands.difficulty.success",
            "The difficulty has been set to %s",
            &[display],
        ),
    );
    Ok(0)
}

fn forceload_store() -> &'static std::sync::Mutex<std::collections::BTreeSet<(String, i32, i32)>> {
    static FORCELOAD: OnceLock<
        std::sync::Mutex<std::collections::BTreeSet<(String, i32, i32)>>,
    > = OnceLock::new();
    FORCELOAD.get_or_init(|| std::sync::Mutex::new(std::collections::BTreeSet::new()))
}

fn chunk_to_string(x: i32, z: i32) -> String {
    format!("[{}, {}]", x, z)
}

fn exec_forceload(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let action = ctx
        .path
        .iter()
        .find(|p| matches!(p.as_str(), "add" | "remove" | "query" | "all"))
        .cloned()
        .unwrap_or_default();
    let dimension = app
        .world
        .lock()
        .map(|w| w.dimension.key().to_string())
        .unwrap_or_else(|_| "minecraft:overworld".to_string());
    let mut marks = forceload_store()
        .lock()
        .map_err(|_| simple("Force load unavailable"))?;
    match action.as_str() {
        "all" => {
            marks.retain(|(dim, _, _)| dim != &dimension);
            success(
                ctx,
                fmt_msg(
                    "commands.forceload.removed.all",
                    "Unmarked all force loaded chunks in %s",
                    &[dimension],
                ),
            );
            Ok(0)
        }
        "query" => {
            if let Some(coords) = ctx.pos("pos") {
                let origin = command_block_pos(app, ctx)?;
                let p = coords.resolve_block(
                    [origin[0] as f64, origin[1] as f64, origin[2] as f64],
                    0.0,
                    0.0,
                );
                let (cx, cz) = (p[0].div_euclid(16), p[2].div_euclid(16));
                let chunk = chunk_to_string(cx, cz);
                if marks.contains(&(dimension.clone(), cx, cz)) {
                    success(
                        ctx,
                        fmt_msg(
                            "commands.forceload.query.success",
                            "Chunk at %s in %s is marked for force loading",
                            &[chunk, dimension],
                        ),
                    );
                    Ok(1)
                } else {
                    Err(simple(fmt_msg(
                        "commands.forceload.query.failure",
                        "Chunk at %s in %s is not marked for force loading",
                        &[chunk, dimension],
                    )))
                }
            } else {
                let chunks: Vec<(i32, i32)> = marks
                    .iter()
                    .filter(|(dim, _, _)| dim == &dimension)
                    .map(|(_, x, z)| (*x, *z))
                    .collect();
                if chunks.is_empty() {
                    return Err(simple(fmt_msg(
                        "commands.forceload.added.none",
                        "No force loaded chunks were found in %s",
                        &[dimension],
                    )));
                }
                let list = chunks
                    .iter()
                    .map(|(x, z)| chunk_to_string(*x, *z))
                    .collect::<Vec<_>>()
                    .join(", ");
                let message = if chunks.len() == 1 {
                    fmt_msg(
                        "commands.forceload.list.single",
                        "A force loaded chunk was found in %s at: %s",
                        &[dimension, list],
                    )
                } else {
                    fmt_msg(
                        "commands.forceload.list.multiple",
                        "%s force loaded chunks were found in %s at: %s",
                        &[chunks.len().to_string(), dimension, list],
                    )
                };
                success(ctx, message);
                Ok(chunks.len() as i32)
            }
        }
        _ => {
            let from_coords = ctx
                .pos("from")
                .ok_or_else(|| simple("Missing position"))?;
            let origin = command_block_pos(app, ctx)?;
            let origin = [origin[0] as f64, origin[1] as f64, origin[2] as f64];
            let from = from_coords.resolve_block(origin, 0.0, 0.0);
            let to = match ctx.pos("to") {
                Some(coords) => coords.resolve_block(origin, 0.0, 0.0),
                None => from,
            };
            let min_x = from[0].min(to[0]);
            let min_z = from[2].min(to[2]);
            let max_x = from[0].max(to[0]);
            let max_z = from[2].max(to[2]);
            if min_x < -30_000_000
                || min_z < -30_000_000
                || max_x >= 30_000_000
                || max_z >= 30_000_000
            {
                return Err(simple(msg(
                    "argument.pos.outofworld",
                    "That position is out of this world!",
                )));
            }
            let cx0 = min_x.div_euclid(16);
            let cz0 = min_z.div_euclid(16);
            let cx1 = max_x.div_euclid(16);
            let cz1 = max_z.div_euclid(16);
            let total = ((cx1 - cx0 + 1) as i64) * ((cz1 - cz0 + 1) as i64);
            if total > 256 {
                return Err(simple(fmt_msg(
                    "commands.forceload.toobig",
                    "Too many chunks in the specified area (maximum %s, specified %s)",
                    &["256".to_string(), total.to_string()],
                )));
            }
            let add = action == "add";
            let mut changed = 0i32;
            let mut first = None;
            for cx in cx0..=cx1 {
                for cz in cz0..=cz1 {
                    let key = (dimension.clone(), cx, cz);
                    let did = if add {
                        marks.insert(key)
                    } else {
                        marks.remove(&key)
                    };
                    if did {
                        changed += 1;
                        first.get_or_insert((cx, cz));
                    }
                }
            }
            if changed == 0 {
                return Err(simple(msg(
                    if add {
                        "commands.forceload.added.failure"
                    } else {
                        "commands.forceload.removed.failure"
                    },
                    if add {
                        "No chunks were marked for force loading"
                    } else {
                        "No chunks were removed from force loading"
                    },
                )));
            }
            let first = first.unwrap_or((cx0, cz0));
            let message = if changed == 1 {
                fmt_msg(
                    &format!(
                        "commands.forceload.{}.single",
                        if add { "added" } else { "removed" }
                    ),
                    "Changed one force loaded chunk",
                    &[chunk_to_string(first.0, first.1), dimension],
                )
            } else {
                fmt_msg(
                    &format!(
                        "commands.forceload.{}.multiple",
                        if add { "added" } else { "removed" }
                    ),
                    "Changed force loaded chunks",
                    &[
                        changed.to_string(),
                        dimension,
                        chunk_to_string(cx0, cz0),
                        chunk_to_string(cx1, cz1),
                    ],
                )
            };
            success(ctx, message);
            Ok(changed)
        }
    }
}

// ── `/execute` : actions de redirection (RedirectModifier) ──────────────────

fn arg_entity(ctx: &Context, name: &str) -> Option<String> {
    match ctx.args.get(name) {
        Some(super::types::ArgValue::Entity(v)) => Some(v.clone()),
        _ => None,
    }
}

fn arg_str(ctx: &Context, name: &str) -> Option<String> {
    match ctx.args.get(name) {
        Some(super::types::ArgValue::Str(v)) | Some(super::types::ArgValue::Word(v)) => {
            Some(v.clone())
        }
        _ => None,
    }
}

fn arg_block(ctx: &Context, name: &str) -> Option<super::block_predicate::BlockInput> {
    ctx.block_input(name).cloned()
}

fn act_as(ctx: &mut Context) {
    if let Some(t) = arg_entity(ctx, "targets") {
        ctx.source_ops.push(SourceOp::As(t));
    }
}

fn act_at(ctx: &mut Context) {
    if let Some(t) = arg_entity(ctx, "targets") {
        ctx.source_ops.push(SourceOp::At(t));
    }
}

fn act_positioned(ctx: &mut Context) {
    if let Some(coords) = ctx.pos("pos").copied() {
        ctx.source_ops.push(SourceOp::Positioned(coords));
    }
}

fn act_positioned_as(ctx: &mut Context) {
    if let Some(targets) = arg_entity(ctx, "targets") {
        ctx.source_ops.push(SourceOp::PositionedAs(targets));
    }
}

fn act_positioned_over(ctx: &mut Context) {
    if let Some(heightmap) = arg_str(ctx, "heightmap") {
        ctx.source_ops.push(SourceOp::PositionedOver(heightmap));
    }
}

fn act_positioned_in(ctx: &mut Context) {
    if let Some(dimension) = arg_str(ctx, "dimension") {
        ctx.source_ops.push(SourceOp::PositionedIn(dimension));
    }
}

fn act_on_vehicle(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Vehicle));
}

fn act_on_attacker(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Attacker));
}

fn act_on_controller(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Controller));
}

fn act_on_leasher(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Leasher));
}

fn act_on_target(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Target));
}

fn act_on_origin(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Origin));
}

fn act_on_passengers(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Passengers));
}

fn act_on_owner(ctx: &mut Context) {
    ctx.source_ops.push(SourceOp::On(Relation::Owner));
}

fn act_summon(ctx: &mut Context) {
    if let Some(entity) = arg_entity(ctx, "entity") {
        ctx.source_ops.push(SourceOp::Summon(entity));
    }
}

fn act_rotated(ctx: &mut Context) {
    if let Some((yaw, pitch)) = ctx.rotation("rot") {
        ctx.source_ops.push(SourceOp::Rotated(yaw, pitch));
    }
}

fn act_rotated_as(ctx: &mut Context) {
    if let Some(targets) = arg_entity(ctx, "targets") {
        ctx.source_ops.push(SourceOp::RotatedAs(targets));
    }
}

fn act_facing_pos(ctx: &mut Context) {
    if let Some(coords) = ctx.pos("pos").copied() {
        ctx.source_ops.push(SourceOp::FacingPos(coords));
    }
}

fn act_facing_entity(ctx: &mut Context) {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    let anchor = arg_str(ctx, "anchor").unwrap_or_else(|| "feet".into());
    ctx.source_ops.push(SourceOp::FacingEntity(targets, anchor));
}

fn act_align(ctx: &mut Context) {
    if let Some(a) = arg_str(ctx, "axes") {
        ctx.source_ops.push(SourceOp::Align(a));
    }
}

fn act_anchored(ctx: &mut Context) {
    if let Some(a) = arg_str(ctx, "anchor") {
        ctx.source_ops.push(SourceOp::Anchored(a));
    }
}

/// `/execute store (result|success) score <targets> <objective>`
/// (`ExecuteCommand.storeValue`) : le sens `result`/`success` est lu dans le
/// chemin de nœuds.
fn act_store_score(ctx: &mut Context) {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    let objective = arg_str(ctx, "objective").unwrap_or_default();
    ctx.stores.push(StoreKind::Score {
        targets,
        objective,
        result: ctx.path.iter().any(|p| p == "result"),
    });
}

fn push_condition(ctx: &mut Context, negate: bool, kind: ConditionKind) {
    ctx.conditions.push(Condition { negate, kind });
}

fn block_condition(ctx: &Context) -> Option<ConditionKind> {
    let pos = ctx.pos("pos").copied()?;
    let block = ctx.block_predicate("block")?.clone();
    Some(ConditionKind::Block { pos, block })
}

fn act_if_block(ctx: &mut Context) {
    if let Some(kind) = block_condition(ctx) {
        push_condition(ctx, false, kind);
    }
}

fn act_unless_block(ctx: &mut Context) {
    if let Some(kind) = block_condition(ctx) {
        push_condition(ctx, true, kind);
    }
}

fn blocks_condition(ctx: &Context) -> Option<ConditionKind> {
    Some(ConditionKind::Blocks {
        start: ctx.pos("start").copied()?,
        end: ctx.pos("end").copied()?,
        destination: ctx.pos("destination").copied()?,
        masked: ctx.last_node_name == "masked",
    })
}

fn act_if_blocks(ctx: &mut Context) {
    if let Some(kind) = blocks_condition(ctx) {
        push_condition(ctx, false, kind);
    }
}

fn act_unless_blocks(ctx: &mut Context) {
    if let Some(kind) = blocks_condition(ctx) {
        push_condition(ctx, true, kind);
    }
}

fn act_if_entity(ctx: &mut Context) {
    let targets = arg_entity(ctx, "entities").unwrap_or_default();
    push_condition(ctx, false, ConditionKind::Entity { targets });
}

fn act_unless_entity(ctx: &mut Context) {
    let targets = arg_entity(ctx, "entities").unwrap_or_default();
    push_condition(ctx, true, ConditionKind::Entity { targets });
}

fn score_condition(ctx: &Context, op: ScoreOp) -> ConditionKind {
    ConditionKind::Score {
        target: arg_entity(ctx, "target").unwrap_or_else(|| "@s".into()),
        target_objective: arg_str(ctx, "targetObjective").unwrap_or_default(),
        op,
        source: arg_entity(ctx, "source").unwrap_or_default(),
        source_objective: arg_str(ctx, "sourceObjective").unwrap_or_default(),
    }
}

macro_rules! score_actions {
    ($($name:ident, $negate:expr, $op:expr;)*) => {
        $(fn $name(ctx: &mut Context) {
            let kind = score_condition(ctx, $op);
            push_condition(ctx, $negate, kind);
        })*
    };
}

score_actions! {
    act_if_score_eq, false, ScoreOp::Eq;
    act_if_score_lt, false, ScoreOp::Lt;
    act_if_score_le, false, ScoreOp::Le;
    act_if_score_gt, false, ScoreOp::Gt;
    act_if_score_ge, false, ScoreOp::Ge;
    act_unless_score_eq, true, ScoreOp::Eq;
    act_unless_score_lt, true, ScoreOp::Lt;
    act_unless_score_le, true, ScoreOp::Le;
    act_unless_score_gt, true, ScoreOp::Gt;
    act_unless_score_ge, true, ScoreOp::Ge;
}

fn act_if_score_matches(ctx: &mut Context) {
    let (min, max) = match ctx.args.get("range") {
        Some(super::types::ArgValue::IntRange(r)) => (r.min, r.max),
        _ => (None, None),
    };
    push_condition(
        ctx,
        false,
        ConditionKind::ScoreMatches {
            target: arg_entity(ctx, "target").unwrap_or_else(|| "@s".into()),
            objective: arg_str(ctx, "targetObjective").unwrap_or_default(),
            min,
            max,
        },
    );
}

fn act_unless_score_matches(ctx: &mut Context) {
    let (min, max) = match ctx.args.get("range") {
        Some(super::types::ArgValue::IntRange(r)) => (r.min, r.max),
        _ => (None, None),
    };
    push_condition(
        ctx,
        true,
        ConditionKind::ScoreMatches {
            target: arg_entity(ctx, "target").unwrap_or_else(|| "@s".into()),
            objective: arg_str(ctx, "targetObjective").unwrap_or_default(),
            min,
            max,
        },
    );
}

fn data_condition(ctx: &Context, kind: DataTargetKind) -> Option<ConditionKind> {
    let target = match kind {
        DataTargetKind::Block => DataTargetRef::Block(ctx.pos("sourcePos").copied()?),
        DataTargetKind::Entity => DataTargetRef::Entity(arg_entity(ctx, "source")?),
        DataTargetKind::Storage => DataTargetRef::Storage(arg_str(ctx, "source")?),
    };
    Some(ConditionKind::Data {
        target,
        path: arg_str(ctx, "path")?,
    })
}

macro_rules! data_actions {
    ($($name:ident, $negate:expr, $kind:expr;)*) => {
        $(fn $name(ctx: &mut Context) {
            if let Some(kind) = data_condition(ctx, $kind) {
                push_condition(ctx, $negate, kind);
            }
        })*
    };
}

data_actions! {
    act_if_data_block, false, DataTargetKind::Block;
    act_unless_data_block, true, DataTargetKind::Block;
    act_if_data_entity, false, DataTargetKind::Entity;
    act_unless_data_entity, true, DataTargetKind::Entity;
    act_if_data_storage, false, DataTargetKind::Storage;
    act_unless_data_storage, true, DataTargetKind::Storage;
}

// ── `/execute if|unless` : biome / loaded / dimension ──────────────────────

fn loaded_condition(ctx: &Context) -> Option<ConditionKind> {
    Some(ConditionKind::Loaded(ctx.pos("pos").copied()?))
}

fn act_if_loaded(ctx: &mut Context) {
    if let Some(kind) = loaded_condition(ctx) {
        push_condition(ctx, false, kind);
    }
}

fn act_unless_loaded(ctx: &mut Context) {
    if let Some(kind) = loaded_condition(ctx) {
        push_condition(ctx, true, kind);
    }
}

fn dimension_condition(ctx: &Context) -> Option<ConditionKind> {
    Some(ConditionKind::Dimension(arg_str(ctx, "dimension")?))
}

fn act_if_dimension(ctx: &mut Context) {
    if let Some(kind) = dimension_condition(ctx) {
        push_condition(ctx, false, kind);
    }
}

fn act_unless_dimension(ctx: &mut Context) {
    if let Some(kind) = dimension_condition(ctx) {
        push_condition(ctx, true, kind);
    }
}

fn biome_condition(ctx: &Context) -> Option<ConditionKind> {
    Some(ConditionKind::Biome {
        pos: ctx.pos("pos").copied()?,
        biome: arg_str(ctx, "biome")?,
    })
}

fn act_if_biome(ctx: &mut Context) {
    if let Some(kind) = biome_condition(ctx) {
        push_condition(ctx, false, kind);
    }
}

fn act_unless_biome(ctx: &mut Context) {
    if let Some(kind) = biome_condition(ctx) {
        push_condition(ctx, true, kind);
    }
}

fn predicate_condition(ctx: &Context) -> Option<ConditionKind> {
    let id = arg_str(ctx, "predicate")?;
    Some(ConditionKind::Predicate {
        id: crate::world::data_pack::normalize_function_id(&id),
    })
}

fn act_if_predicate(ctx: &mut Context) {
    if let Some(kind) = predicate_condition(ctx) {
        push_condition(ctx, false, kind);
    }
}

fn act_unless_predicate(ctx: &mut Context) {
    if let Some(kind) = predicate_condition(ctx) {
        push_condition(ctx, true, kind);
    }
}

// ── `/execute store … block|entity|storage` ────────────────────────────────

/// Destination + valeur d'un `/execute store <result|success>
/// <block|entity|storage> <cible> <path> <type> <scale>` : tout est lu dans le
/// chemin de nœuds (`ExecuteCommand.storeData`, un seul exécuteur).
fn act_store_data(ctx: &mut Context) {
    let use_result = ctx.path.iter().any(|p| p == "result");
    let dtype = ctx
        .path
        .iter()
        .find_map(|p| match p.as_str() {
            "byte" => Some(StoreDataType::Byte),
            "short" => Some(StoreDataType::Short),
            "int" => Some(StoreDataType::Int),
            "long" => Some(StoreDataType::Long),
            "float" => Some(StoreDataType::Float),
            "double" => Some(StoreDataType::Double),
            _ => None,
        })
        .unwrap_or(StoreDataType::Int);
    let target = if ctx.path.iter().any(|p| p == "block") {
        ctx.pos("targetPos").copied().map(DataTargetRef::Block)
    } else if ctx.path.iter().any(|p| p == "entity") {
        arg_entity(ctx, "target").map(DataTargetRef::Entity)
    } else {
        arg_str(ctx, "target").map(DataTargetRef::Storage)
    };
    let (Some(target), Some(path)) = (target, arg_str(ctx, "path")) else {
        return;
    };
    let scale = ctx.double("scale").unwrap_or(1.0);
    ctx.stores.push(StoreKind::Data {
        target,
        path,
        dtype,
        scale,
        result: use_result,
    });
}

/// `/execute store (result|success) bossbar <id> value|max`
/// (`ExecuteCommand.storeValue(CommandSourceStack, CustomBossEvent, …)`).
fn act_store_bossbar(ctx: &mut Context) {
    let Some(id) = arg_str(ctx, "id") else {
        return;
    };
    ctx.stores.push(StoreKind::BossBar {
        id,
        max: ctx.path.iter().any(|p| p == "max"),
        result: ctx.path.iter().any(|p| p == "result"),
    });
}

/// `/execute if …` sans `run` : rapporte « Test passed » / erreur Vanilla.
fn exec_if_report(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    report_condition(app, ctx, false)
}

fn exec_unless_report(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    report_condition(app, ctx, true)
}

fn report_condition(
    app: &mut App,
    ctx: &mut Context,
    negate: bool,
) -> Result<i32, CommandSyntaxException> {
    let Some(condition) = ctx.conditions.last().cloned() else {
        return Err(simple(msg(
            "commands.execute.conditional.fail",
            "Test failed",
        )));
    };
    let holds = super::dispatcher::condition_matches(app, ctx, &condition)?;
    let pass = holds != negate;
    if !pass {
        // `createNumericConditionalHandler` : le décompte n'apparaît que pour
        // les conditions numériques (`entity`, `blocks`, `data`) — les autres
        // (`block`, `score`, `biome`…) échouent avec `Test failed` nu.
        if negate {
            if let Some(count) = condition_count(app, ctx, &condition.kind) {
                return Err(simple(fmt_msg(
                    "commands.execute.conditional.fail_count",
                    "Test failed, count: %s",
                    &[count.to_string()],
                )));
            }
        }
        return Err(simple(msg(
            "commands.execute.conditional.fail",
            "Test failed",
        )));
    }
    if let Some(count) = condition_count(app, ctx, &condition.kind) {
        if negate {
            success(ctx, msg("commands.execute.conditional.pass", "Test passed"));
            return Ok(1);
        }
        success(
            ctx,
            fmt_msg(
                "commands.execute.conditional.pass_count",
                "Test passed, count: %s",
                &[count.to_string()],
            ),
        );
        return Ok(count);
    }
    success(ctx, msg("commands.execute.conditional.pass", "Test passed"));
    Ok(1)
}

fn condition_count(app: &App, ctx: &Context, kind: &ConditionKind) -> Option<i32> {
    match kind {
        ConditionKind::Entity { targets } => {
            Some(super::dispatcher::entity_count_in_context(app, ctx, targets) as i32)
        }
        ConditionKind::Blocks {
            start,
            end,
            destination,
            masked,
        } => super::dispatcher::check_regions(app, ctx, start, end, destination, *masked),
        ConditionKind::Data { target, path } => nbt_condition_count(app, ctx, target, path),
        _ => None,
    }
}

// ── `/particle` ─────────────────────────────────────────────────────────────

/// Type moteur correspondant au nom du registre, `None` si le rendu n'a pas
/// encore de `ParticleKind` pour cette particule.
fn particle_kind(name: &str) -> Option<crate::render::particles::ParticleKind> {
    use crate::render::particles::ParticleKind as K;
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "ambient_entity_effect" => K::AmbientEntityEffect,
        "entity_effect" => K::EntityEffect,
        "angry_villager" => K::AngryVillager,
        "ash" => K::Ash,
        "white_ash" => K::WhiteAsh,
        "bubble" => K::Bubble,
        "bubble_pop" => K::BubblePop,
        "crimson_spore" => K::CrimsonSpore,
        "dolphin" => K::Dolphin,
        "flash" => K::FireworkFlash,
        "witch" => K::Witch,
        "enchanted_hit" => K::EnchantedHit,
        "falling_nectar" => K::FallingNectar,
        "glow_squid_ink" => K::GlowSquidInk,
        "instant_effect" => K::InstantEffect,
        "nautilus" => K::Nautilus,
        "poof" => K::Poof,
        "scrape" => K::Scrape,
        "underwater" => K::Underwater,
        "warped_spore" => K::WarpedSpore,
        "bubble_column_up" => K::BubbleColumnUp,
        "campfire_cosy_smoke" => K::CampfireSmoke,
        "campfire_signal_smoke" => K::CampfireSignalSmoke,
        "cherry_leaves" => K::CherryLeaves,
        "cloud" => K::Cloud,
        "composter" => K::Composter,
        "crit" => K::CriticalHit,
        "current_down" => K::CurrentDown,
        "damage_indicator" => K::DamageIndicator,
        "dragon_breath" => K::DragonBreath,
        "dripping_honey" => K::DrippingHoney,
        "dripping_obsidian_tear" => K::DrippingObsidianTear,
        "dripping_water" => K::DrippingWater,
        "dripping_dripstone_water" => K::DrippingDripstoneWater,
        "dripping_lava" => K::DrippingLava,
        "dripping_dripstone_lava" => K::DrippingDripstoneLava,
        "falling_water" => K::FallingWater,
        "falling_lava" => K::FallingLava,
        "falling_dripstone_water" => K::FallingDripstoneWater,
        "falling_dripstone_lava" => K::FallingDripstoneLava,
        "falling_honey" => K::FallingHoney,
        "falling_obsidian_tear" => K::FallingObsidianTear,
        "falling_spore_blossom" => K::FallingSporeBlossom,
        "landing_lava" => K::LandingLava,
        "landing_honey" => K::LandingHoney,
        "landing_obsidian_tear" => K::LandingObsidianTear,
        // `dust`/`dust_color_transition` exigent une couleur (`DustParticleOptions`)
        // portée par `ParticleArg`, jamais ici.
        "egg_crack" => K::EggCrack,
        "electric_spark" => K::ElectricSpark,
        "enchant" => K::Enchantment,
        "end_rod" => K::EndRod,
        "explosion" => K::Explosion,
        "explosion_emitter" => K::ExplosionEmitter,
        "fishing" => K::Fishing,
        "flame" => K::Flame,
        "glow" => K::Glow,
        "happy_villager" => K::HappyVillager,
        "heart" => K::Heart,
        "large_smoke" => K::LargeSmoke,
        "lava" => K::Lava,
        "mycelium" => K::Mycelium,
        "note" => K::Note,
        "portal" => K::Portal,
        "reverse_portal" => K::ReversePortal,
        "rain" => K::Rain,
        "sculk_charge_pop" => K::SculkChargePop,
        "sculk_soul" => K::SculkSoul,
        "small_flame" => K::SmallFlame,
        "smoke" => K::Smoke,
        "sneeze" => K::Sneeze,
        "snowflake" => K::Snowflake,
        "sonic_boom" => K::SonicBoom,
        "soul" => K::Soul,
        "soul_fire_flame" => K::SoulFlame,
        "spit" => K::Spit,
        "splash" => K::Splash,
        "spore_blossom_air" => K::SporeBlossomAir,
        "squid_ink" => K::SquidInk,
        "sweep_attack" => K::SweepAttack,
        "totem_of_undying" => K::Totem,
        "wax_off" => K::WaxOff,
        "wax_on" => K::WaxOn,
        // Types à options (`vibration`, `shriek`, `sculk_charge`, `firework`,
        // `block`, `dust`, `item`, …) : refus explicite sans option résolue
        // (aucune particule inventée).
        _ => return None,
    })
}

fn exec_particle(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    use super::types::ParticleArg;
    let arg = match ctx.args.get("name") {
        Some(super::types::ArgValue::Particle(v)) => v.clone(),
        _ => return Err(simple(msg("commands.particle.failed", "The particle was not visible for anybody"))),
    };
    let short = arg
        .name()
        .strip_prefix("minecraft:")
        .unwrap_or(arg.name())
        .to_string();
    // `viewers` : seul le joueur local existe ; vide si autre joueur demandé.
    if let Some(viewers) = arg_entity(ctx, "viewers") {
        if !is_self(app, ctx, &viewers) && viewers != "@a" && viewers != "@e" {
            return Err(simple(msg(
                "commands.particle.failed",
                "The particle was not visible for anybody",
            )));
        }
    }
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let pos = match ctx.pos("pos") {
        Some(c) => c.resolve(origin, yaw, pitch),
        None => origin,
    };
    let delta = match ctx.pos("delta") {
        Some(c) => c.resolve(origin, yaw, pitch),
        None => [0.0, 0.0, 0.0],
    };
    let speed = ctx.double("speed").unwrap_or(0.0) as f32;
    // `ClientPacketListener.handleParticleEvent` : `count == 0` émet **une**
    // particule (`addParticle`), pas zéro.
    let count = (ctx.int("count").unwrap_or(0).max(0) as usize).max(1);
    let spread = delta[0].abs().max(delta[1].abs()).max(delta[2].abs()) as f32;
    let position = Vector3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32);
    let Some(renderer) = app.renderer.as_mut() else {
        return Err(simple(msg(
            "commands.particle.failed",
            "The particle was not visible for anybody",
        )));
    };
    let particles = renderer.particles_mut();
    match &arg {
        ParticleArg::Simple(_) => {
            let Some(kind) = particle_kind(&short) else {
                // Particule du registre sans équivalent dans le moteur :
                // aucun client ne l'affiche (documenté dans l'en-tête).
                return Err(simple(msg(
                    "commands.particle.failed",
                    "The particle was not visible for anybody",
                )));
            };
            // `speed` = vitesse ; `count` = nombre ; `delta` = dispersion.
            particles.spawn(kind, position, count, spread, speed);
        }
        ParticleArg::Block { block_id, .. } => {
            if short == "falling_dust" {
                particles.spawn_falling_dust_burst(*block_id, position, count, spread);
            } else {
                particles.spawn_block_dust_burst(*block_id, position, count, spread, speed);
            }
        }
        ParticleArg::Dust { rgb, scale, .. } => {
            particles.spawn_dust_burst(position, *rgb, *scale, count, spread, speed);
        }
        ParticleArg::DustColorTransition { from, to, scale, .. } => {
            particles.spawn_dust_color_transition_burst(
                position, *from, *to, *scale, count, spread, speed,
            );
        }
        ParticleArg::Item { item_id, .. } => {
            particles.spawn_item_burst(*item_id, position, count, spread, speed);
        }
    }
    success(
        ctx,
        fmt_msg(
            "commands.particle.success",
            "Displaying particle %s",
            &[format!("minecraft:{}", short)],
        ),
    );
    Ok(1)
}

// ── `/tag` ──────────────────────────────────────────────────────────────────

/// Tags NBT des entités. Le moteur n'a qu'un joueur local et aucun champ
/// `Tags` sur `Mob` : les tags sont conservés par nom d'entité (joueur).
/// Tags NBT du joueur local (partagé avec les sélecteurs `tag=`).
pub(super) fn player_tags(app: &App) -> std::collections::BTreeSet<String> {
    tag_store()
        .lock()
        .ok()
        .and_then(|t| t.get(&app.player_name).cloned())
        .unwrap_or_default()
}

pub(super) fn tag_store() -> &'static std::sync::Mutex<std::collections::HashMap<String, std::collections::BTreeSet<String>>> {
    static TAGS: OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, std::collections::BTreeSet<String>>>,
    > = OnceLock::new();
    TAGS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn exec_tag_add(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    if !is_self(app, ctx, &targets) || targets == "@e" {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let name = arg_str(ctx, "name").unwrap_or_default();
    let player = app.player_name.clone();
    let mut tags = tag_store().lock().map_err(|_| simple("Tags unavailable"))?;
    let set = tags.entry(player.clone()).or_default();
    // `Entity.addTag` (Entity.java l.310) : refus au-delà de
    // `MAX_ENTITY_TAG_COUNT` (1024) **et** si le tag existe déjà.
    if set.len() >= MAX_ENTITY_TAG_COUNT || !set.insert(name.clone()) {
        return Err(simple(msg(
            "commands.tag.add.failed",
            "Target either already has the tag or has too many tags",
        )));
    }
    success(
        ctx,
        fmt_msg(
            "commands.tag.add.success.single",
            "Added tag '%s' to %s",
            &[name, player],
        ),
    );
    Ok(1)
}

fn exec_tag_remove(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    if !is_self(app, ctx, &targets) || targets == "@e" {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let name = arg_str(ctx, "name").unwrap_or_default();
    let player = app.player_name.clone();
    let mut tags = tag_store().lock().map_err(|_| simple("Tags unavailable"))?;
    let removed = tags
        .get_mut(&player)
        .map(|set| set.remove(&name))
        .unwrap_or(false);
    if !removed {
        return Err(simple(msg(
            "commands.tag.remove.failed",
            "Target does not have this tag",
        )));
    }
    success(
        ctx,
        fmt_msg(
            "commands.tag.remove.success.single",
            "Removed tag '%s' from %s",
            &[name, player],
        ),
    );
    Ok(1)
}

fn exec_tag_list(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    if !is_self(app, ctx, &targets) || targets == "@e" {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let player = app.player_name.clone();
    let tags = tag_store().lock().map_err(|_| simple("Tags unavailable"))?;
    let set = tags.get(&player).cloned().unwrap_or_default();
    if set.is_empty() {
        success(
            ctx,
            fmt_msg(
                "commands.tag.list.single.empty",
                "%s has no tags",
                &[player],
            ),
        );
        return Ok(0);
    }
    let list = set.iter().cloned().collect::<Vec<_>>().join(", ");
    success(
        ctx,
        fmt_msg(
            "commands.tag.list.single.success",
            "%s has %s tags: %s",
            &[player, set.len().to_string(), list],
        ),
    );
    Ok(set.len() as i32)
}

// ── `/data` ─────────────────────────────────────────────────────────────────

use mc_anvil::nbt::Tag as NbtTag;

/// Segment de chemin NBT (`NbtPathArgument.Node` : clés et sélecteurs).
#[derive(Clone, Debug, PartialEq)]
enum NbtSeg {
    Key(String),
    Index(i32),
    /// `[]` : tous les éléments d'une liste (`AllElementsNode`).
    AllElements,
    /// `[{…}]` : éléments de liste correspondant au motif (`MatchElementNode`).
    MatchElement(NbtTag),
    /// `clé{…}` : champ de compound correspondant au motif (`MatchObjectNode`).
    MatchObject(String, NbtTag),
    /// `{…}` en tête de chemin (`MatchRootObjectNode`).
    MatchRoot(NbtTag),
}

fn path_invalid() -> CommandSyntaxException {
    simple("Invalid NBT path")
}

fn path_index(index: i32, len: usize) -> Option<usize> {
    let len_i = len as i64;
    let at = if index < 0 {
        len_i + index as i64
    } else {
        index as i64
    };
    (at >= 0 && at < len_i).then_some(at as usize)
}

fn read_path_quoted(raw: &str, i: &mut usize) -> Result<String, CommandSyntaxException> {
    let bytes = raw.as_bytes();
    let quote = bytes[*i];
    *i += 1;
    let start = *i;
    let mut out = String::new();
    let mut chars = raw[start..].char_indices();
    while let Some((off, c)) = chars.next() {
        if c == quote as char {
            *i = start + off + c.len_utf8();
            return Ok(out);
        }
        if c == '\\' {
            let Some((_, escaped)) = chars.next() else {
                return Err(path_invalid());
            };
            out.push(match escaped {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                other => other,
            });
        } else {
            out.push(c);
        }
    }
    Err(path_invalid())
}

fn read_path_unquoted(raw: &str, i: &mut usize) -> Result<String, CommandSyntaxException> {
    let bytes = raw.as_bytes();
    let start = *i;
    while *i < bytes.len() {
        let b = bytes[*i];
        if b == b' '
            || b == b'"'
            || b == b'\''
            || b == b'['
            || b == b']'
            || b == b'.'
            || b == b'{'
            || b == b'}'
        {
            break;
        }
        *i += 1;
    }
    if *i == start {
        return Err(path_invalid());
    }
    Ok(raw[start..*i].to_string())
}

fn read_path_compound(raw: &str, i: &mut usize) -> Result<NbtTag, CommandSyntaxException> {
    let (tag, consumed) = SnbtParser::parse_value_prefix(&raw[*i..])?;
    if !matches!(tag, NbtTag::Compound(_)) {
        return Err(path_invalid());
    }
    *i += consumed;
    Ok(tag)
}

fn path_object_or_key(
    raw: &str,
    i: &mut usize,
    name: String,
) -> Result<NbtSeg, CommandSyntaxException> {
    if raw.as_bytes().get(*i) == Some(&b'{') {
        let pattern = read_path_compound(raw, i)?;
        Ok(NbtSeg::MatchObject(name, pattern))
    } else {
        Ok(NbtSeg::Key(name))
    }
}

/// `NbtPathArgument` : clés `a.b`, index `[0]`/`[-1]`, tous les éléments
/// `[]`, motifs `[{…}]`, `clé{…}`, `{…}` racine et clés quotées `"a b"` /
/// `'a b'` (échappements simples).
fn parse_nbt_path(raw: &str) -> Result<Vec<NbtSeg>, CommandSyntaxException> {
    let bytes = raw.as_bytes();
    let mut i = 0;
    let mut out: Vec<NbtSeg> = Vec::new();
    while i < bytes.len() {
        if bytes[i] == b' ' {
            break;
        }
        let first = out.is_empty();
        let node = match bytes[i] {
            b'"' | b'\'' => {
                let name = read_path_quoted(raw, &mut i)?;
                path_object_or_key(raw, &mut i, name)?
            }
            b'[' => {
                i += 1;
                if i >= bytes.len() {
                    return Err(path_invalid());
                }
                match bytes[i] {
                    b'{' => {
                        let pattern = read_path_compound(raw, &mut i)?;
                        if bytes.get(i) != Some(&b']') {
                            return Err(path_invalid());
                        }
                        i += 1;
                        NbtSeg::MatchElement(pattern)
                    }
                    b']' => {
                        i += 1;
                        NbtSeg::AllElements
                    }
                    _ => {
                        let start = i;
                        if bytes[i] == b'-' {
                            i += 1;
                        }
                        let digits = i;
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        if i == digits || bytes.get(i) != Some(&b']') {
                            return Err(path_invalid());
                        }
                        let index: i32 =
                            raw[start..i].parse().map_err(|_| path_invalid())?;
                        i += 1;
                        NbtSeg::Index(index)
                    }
                }
            }
            b'{' => {
                if !first {
                    return Err(path_invalid());
                }
                let pattern = read_path_compound(raw, &mut i)?;
                NbtSeg::MatchRoot(pattern)
            }
            _ => {
                let name = read_path_unquoted(raw, &mut i)?;
                path_object_or_key(raw, &mut i, name)?
            }
        };
        out.push(node);
        if i < bytes.len() {
            match bytes[i] {
                b' ' => break,
                b'[' | b'{' => {}
                b'.' => {
                    i += 1;
                    if i >= bytes.len() {
                        return Err(path_invalid());
                    }
                }
                _ => return Err(path_invalid()),
            }
        }
    }
    if out.is_empty() {
        return Err(path_invalid());
    }
    Ok(out)
}

/// `NbtUtils.compareNbt(motif, cible, true)` : correspondance partielle des
/// compounds (le motif peut omettre des clés) et des listes (chaque élément
/// du motif doit correspondre à un élément de la cible, ordre libre).
pub(super) fn nbt_matches_pattern(pattern: &NbtTag, target: &NbtTag) -> bool {
    match (pattern, target) {
        (NbtTag::Compound(p), NbtTag::Compound(t)) => p.iter().all(|(key, pv)| {
            t.iter()
                .find(|(k, _)| k == key)
                .is_some_and(|(_, tv)| nbt_matches_pattern(pv, tv))
        }),
        (
            NbtTag::List { items: p, .. },
            NbtTag::List { items: t, .. },
        ) => {
            if p.is_empty() {
                t.is_empty()
            } else {
                p.iter()
                    .all(|pv| t.iter().any(|tv| nbt_matches_pattern(pv, tv)))
            }
        }
        _ => pattern == target,
    }
}

/// `NumericTag.getAsByte/Int/Long` : conversion numérique d'un tag pour les
/// tableaux NBT (`ByteArrayTag.setTag`/`addTag` acceptent tout `NumericTag`).
fn nbt_numeric_i64(tag: &NbtTag) -> Option<i64> {
    match tag {
        NbtTag::Byte(v) => Some(i64::from(*v)),
        NbtTag::Short(v) => Some(i64::from(*v)),
        NbtTag::Int(v) => Some(i64::from(*v)),
        NbtTag::Long(v) => Some(*v),
        NbtTag::Float(v) => Some(*v as i64),
        NbtTag::Double(v) => Some(*v as i64),
        _ => None,
    }
}

/// `CollectionTag.get(index)` : listes et tableaux NBT (`ByteArray`/`IntArray`/
/// `LongArray`), avec index négatif depuis la fin (borné par `path_index`).
fn nbt_collection_get(tag: &NbtTag, index: i32) -> Option<NbtTag> {
    let len = match tag {
        NbtTag::List { items, .. } => items.len(),
        NbtTag::ByteArray(v) => v.len(),
        NbtTag::IntArray(v) => v.len(),
        NbtTag::LongArray(v) => v.len(),
        _ => return None,
    };
    let i = path_index(index, len)?;
    Some(match tag {
        NbtTag::List { items, .. } => items[i].clone(),
        NbtTag::ByteArray(v) => NbtTag::Byte(v[i] as i8),
        NbtTag::IntArray(v) => NbtTag::Int(v[i]),
        NbtTag::LongArray(v) => NbtTag::Long(v[i]),
        _ => unreachable!(),
    })
}

/// `CollectionTag` énuméré (`AllElementsNode.getTag`).
fn nbt_collection_all(tag: &NbtTag) -> Vec<NbtTag> {
    match tag {
        NbtTag::List { items, .. } => items.clone(),
        NbtTag::ByteArray(v) => v.iter().map(|b| NbtTag::Byte(*b as i8)).collect(),
        NbtTag::IntArray(v) => v.iter().map(|n| NbtTag::Int(*n)).collect(),
        NbtTag::LongArray(v) => v.iter().map(|n| NbtTag::Long(*n)).collect(),
        _ => Vec::new(),
    }
}

/// Toutes les valeurs désignées par un chemin (`NbtPath.get`), en clones
/// possédés (les tableaux NBT rendent des tags scalaires synthétiques).
fn nbt_resolve(tag: &NbtTag, path: &[NbtSeg]) -> Vec<NbtTag> {
    let mut current = vec![tag.clone()];
    for seg in path {
        let mut next = Vec::new();
        for t in &current {
            match seg {
                NbtSeg::Key(key) => {
                    if let Some(v) = t.get(key) {
                        next.push(v.clone());
                    }
                }
                NbtSeg::Index(index) => {
                    if let Some(v) = nbt_collection_get(t, *index) {
                        next.push(v);
                    }
                }
                NbtSeg::AllElements => {
                    next.extend(nbt_collection_all(t));
                }
                NbtSeg::MatchElement(pattern) => {
                    if let Some(items) = t.as_list() {
                        for item in items {
                            if nbt_matches_pattern(pattern, item) {
                                next.push(item.clone());
                            }
                        }
                    }
                }
                NbtSeg::MatchObject(key, pattern) => {
                    if let Some(v) = t.get(key) {
                        if nbt_matches_pattern(pattern, v) {
                            next.push(v.clone());
                        }
                    }
                }
                NbtSeg::MatchRoot(pattern) => {
                    if matches!(t, NbtTag::Compound(_)) && nbt_matches_pattern(pattern, t) {
                        next.push(t.clone());
                    }
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}

/// `Float.toString` / `Double.toString` : toujours un point décimal, exposant
/// `E` majuscule (`String.valueOf(float)` de `TextComponentTagVisitor`).
fn java_float_text(text: String) -> String {
    match text.as_str() {
        "NaN" => return "NaN".to_string(),
        "inf" => return "Infinity".to_string(),
        "-inf" => return "-Infinity".to_string(),
        _ => {}
    }
    if let Some((mantissa, exponent)) = text.split_once(['e', 'E']) {
        let mantissa = if mantissa.contains('.') {
            mantissa.to_string()
        } else {
            format!("{mantissa}.0")
        };
        return format!("{mantissa}E{exponent}");
    }
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

/// Rendu texte de `NbtUtils.toPrettyComponent` (indentation vide).
fn nbt_pretty(tag: &NbtTag) -> String {
    match tag {
        NbtTag::End => String::new(),
        NbtTag::Byte(v) => format!("{}b", v),
        NbtTag::Short(v) => format!("{}s", v),
        NbtTag::Int(v) => v.to_string(),
        NbtTag::Long(v) => format!("{}L", v),
        NbtTag::Float(v) => format!("{}f", java_float_text(format!("{:?}", v))),
        NbtTag::Double(v) => format!("{}d", java_float_text(format!("{:?}", v))),
        NbtTag::String(v) => format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")),
        NbtTag::ByteArray(v) => {
            let items: Vec<String> = v.iter().map(|b| format!("{}b", *b as i8)).collect();
            format!("[B; {}]", items.join(", "))
        }
        NbtTag::IntArray(v) => {
            let items: Vec<String> = v.iter().map(|n| n.to_string()).collect();
            format!("[I; {}]", items.join(", "))
        }
        NbtTag::LongArray(v) => {
            let items: Vec<String> = v.iter().map(|n| format!("{}L", n)).collect();
            format!("[L; {}]", items.join(", "))
        }
        NbtTag::List { items, .. } => {
            let values: Vec<String> = items.iter().map(nbt_pretty).collect();
            format!("[{}]", values.join(", "))
        }
        NbtTag::Compound(entries) => {
            let values: Vec<String> = entries
                .iter()
                .map(|(k, v)| {
                    let key = if k.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c)) {
                        k.clone()
                    } else {
                        format!("\"{}\"", k.replace('\\', "\\\\").replace('"', "\\\""))
                    };
                    format!("{}: {}", key, nbt_pretty(v))
                })
                .collect();
            format!("{{{}}}", values.join(", "))
        }
    }
}

fn nbt_number(tag: &NbtTag) -> Option<f64> {
    match tag {
        NbtTag::Byte(v) => Some(*v as f64),
        NbtTag::Short(v) => Some(*v as f64),
        NbtTag::Int(v) => Some(*v as f64),
        NbtTag::Long(v) => Some(*v as f64),
        NbtTag::Float(v) => Some(*v as f64),
        NbtTag::Double(v) => Some(*v),
        _ => None,
    }
}

fn nbt_size(tag: &NbtTag) -> Option<i32> {
    match tag {
        // `CollectionTag.size()` : listes **et** tableaux NBT.
        NbtTag::List { items, .. } => Some(items.len() as i32),
        NbtTag::ByteArray(v) => Some(v.len() as i32),
        NbtTag::IntArray(v) => Some(v.len() as i32),
        NbtTag::LongArray(v) => Some(v.len() as i32),
        NbtTag::Compound(entries) => Some(entries.len() as i32),
        NbtTag::String(s) => Some(s.len() as i32),
        _ => nbt_number(tag).map(|v| v.floor() as i32),
    }
}

/// `DataCommands.getAsText` : `Tag.getAsString()` pour une valeur NBT
/// (`TagType.isValue`), sinon `commands.data.modify.expected_value`.
fn nbt_as_text(tag: &NbtTag) -> Result<String, CommandSyntaxException> {
    match tag {
        NbtTag::String(s) => Ok(s.clone()),
        NbtTag::Byte(_)
        | NbtTag::Short(_)
        | NbtTag::Int(_)
        | NbtTag::Long(_)
        | NbtTag::Float(_)
        | NbtTag::Double(_) => Ok(nbt_pretty(tag)),
        _ => Err(simple(fmt_msg(
            "commands.data.modify.expected_value",
            "Expected value, got: %s",
            &[nbt_pretty(tag)],
        ))),
    }
}

/// `DataCommands.substring` : indices en unités UTF-16 (`String.length()` /
/// `String.substring`), négatifs comptés depuis la fin.
fn java_utf16_substring(
    text: &str,
    start: i32,
    end: Option<i32>,
) -> Result<String, CommandSyntaxException> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let len = units.len() as i32;
    let offset = |i: i32| if i >= 0 { i } else { len.wrapping_add(i) };
    let s = offset(start);
    let e = match end {
        Some(end) => offset(end),
        None => len,
    };
    if s >= 0 && e <= len && s <= e {
        Ok(String::from_utf16_lossy(&units[s as usize..e as usize]))
    } else {
        Err(simple(fmt_msg(
            "commands.data.modify.invalid_substring",
            "Invalid substring indices: %s to %s",
            &[s.to_string(), e.to_string()],
        )))
    }
}

/// Stockage de commande (`commandStorage`), en mémoire (non persisté).
fn data_storage() -> &'static std::sync::Mutex<std::collections::HashMap<String, NbtTag>> {
    static STORAGE: OnceLock<std::sync::Mutex<std::collections::HashMap<String, NbtTag>>> =
        OnceLock::new();
    STORAGE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Vue NBT d'une cible `/data`.
enum DataView {
    Block([i32; 3]),
    Entity(String),
    Storage(String),
}

/// Type de fournisseur (`block|entity|storage`) qui suit le littéral `anchor`
/// dans le chemin de nœuds parcouru par Brigadier.
fn data_provider_kind_after(ctx: &Context, anchor: &str) -> Option<DataTargetKind> {
    let idx = ctx.path.iter().position(|p| p == anchor)?;
    ctx.path[idx + 1..].iter().find_map(|p| match p.as_str() {
        "block" => Some(DataTargetKind::Block),
        "entity" => Some(DataTargetKind::Entity),
        "storage" => Some(DataTargetKind::Storage),
        _ => None,
    })
}

fn data_kind_of(ctx: &Context) -> Option<DataTargetKind> {
    data_provider_kind_after(ctx, "data")
}

/// Fournisseur source après `from` ou `string` (`DataCommands.SOURCE_PROVIDERS`).
fn data_source_kind_of(ctx: &Context) -> Option<DataTargetKind> {
    let idx = ctx
        .path
        .iter()
        .position(|p| p == "from" || p == "string")?;
    ctx.path[idx + 1..].iter().find_map(|p| match p.as_str() {
        "block" => Some(DataTargetKind::Block),
        "entity" => Some(DataTargetKind::Entity),
        "storage" => Some(DataTargetKind::Storage),
        _ => None,
    })
}

fn player_nbt(app: &App) -> NbtTag {
    let (pos, motion, yaw, pitch) = match &app.player {
        Some(p) => (
            [p.position.x as f64, p.position.y as f64, p.position.z as f64],
            [
                p.velocity.x as f64,
                p.velocity.y as f64,
                p.velocity.z as f64,
            ],
            p.camera.yaw,
            p.camera.pitch,
        ),
        None => ([0.0; 3], [0.0; 3], 0.0, 0.0),
    };
    let tags = tag_store()
        .lock()
        .ok()
        .and_then(|t| t.get(&app.player_name).cloned())
        .unwrap_or_default();
    let invulnerable = i8::from(app.game_mode.is_invulnerable());
    NbtTag::Compound(vec![
        ("id".into(), NbtTag::String("minecraft:player".into())),
        (
            "Pos".into(),
            NbtTag::List {
                elem_type: 6,
                items: pos.iter().map(|v| NbtTag::Double(*v)).collect(),
            },
        ),
        (
            "Motion".into(),
            NbtTag::List {
                elem_type: 6,
                items: motion.iter().map(|v| NbtTag::Double(*v)).collect(),
            },
        ),
        (
            "Rotation".into(),
            NbtTag::List {
                elem_type: 5,
                items: vec![NbtTag::Float(yaw), NbtTag::Float(pitch)],
            },
        ),
        (
            "Health".into(),
            NbtTag::Float(app.player_health.health),
        ),
        (
            "Tags".into(),
            NbtTag::List {
                elem_type: 8,
                items: tags.into_iter().map(NbtTag::String).collect(),
            },
        ),
        ("Invulnerable".into(), NbtTag::Byte(invulnerable)),
        (
            "Dimension".into(),
            NbtTag::String("minecraft:overworld".into()),
        ),
    ])
}

/// NBT complet d'un block entity à `key` (`BlockDataAccessor.getData` =
/// `BlockEntity.saveWithFullMetadata`), à partir d'un `World` **déjà**
/// verrouillé (les prédicats de bloc le testent sous le verrou).
/// Utilise `crate::world::block_entity::structure::block_entity_to_nbt`
/// (sérialiseurs Anvil fidèles des champs Vanilla connus) ; repli sur la vue
/// synthétique id/pos/Items/compteurs pour les types sans NBT fidèle (coffre
/// double).
pub(crate) fn block_nbt_in(
    world: &crate::world::world::World,
    key: (i32, i32, i32),
) -> Option<NbtTag> {
    // Bloc de commande : état dans `World.command_blocks` (hors registre
    // global), même sérialisation `saveWithFullMetadata`.
    if let Some(data) = world.command_blocks.get(&key) {
        return Some(crate::world::command_block::to_anvil(None, key, data));
    }
    // Ruche/nid : registre dédié (`beehive`), NBT `saveAdditional` (`Bees` +
    // `FlowerPos`) et entrée vide par défaut si le bloc existe sans état.
    let hive_pos = crate::world::gen::feature::Pos::new(key.0, key.1, key.2);
    if crate::world::block_entity::beehive::is_beehive_block(
        world.get_block_world(key.0, key.1, key.2),
    ) {
        let state = crate::world::block_entity::beehive::state(hive_pos).unwrap_or_default();
        return Some(crate::world::block_entity::beehive::to_anvil(
            None, hive_pos, &state,
        ));
    }
    let be = crate::world::block_entity::get(key)?;
    let block_id = world.get_block_world(key.0, key.1, key.2);
    if let Some(tag) =
        crate::world::block_entity::structure::block_entity_to_nbt(key, &be, block_id)
    {
        return Some(tag);
    }
    let saved = be.to_saved(key);
    let mut entries = vec![
        (
            "id".into(),
            NbtTag::String(format!("minecraft:{}", saved.kind)),
        ),
        ("x".into(), NbtTag::Int(key.0)),
        ("y".into(), NbtTag::Int(key.1)),
        ("z".into(), NbtTag::Int(key.2)),
    ];
    let mut items = Vec::new();
    for (slot, stack) in saved.slots.iter().enumerate() {
        if let Some(stack) = stack {
            let name = if stack.item {
                crate::minecraft_data::item_name_by_id(stack.id as u32)
                    .unwrap_or("unknown")
                    .to_string()
            } else {
                crate::minecraft_data::block_name(stack.id).to_string()
            };
            items.push(NbtTag::Compound(vec![
                ("Slot".into(), NbtTag::Byte(slot as i8)),
                ("id".into(), NbtTag::String(format!("minecraft:{}", name))),
                ("Count".into(), NbtTag::Byte(stack.count as i8)),
            ]));
        }
    }
    if !items.is_empty() {
        entries.push((
            "Items".into(),
            NbtTag::List {
                elem_type: 10,
                items,
            },
        ));
    }
    for (k, v) in saved.data {
        entries.push((k, NbtTag::Int(v as i32)));
    }
    Some(NbtTag::Compound(entries))
}

/// Variante de [`block_nbt_in`] qui verrouille le monde (`block_nbt_at`).
fn block_nbt_at(app: &App, pos: [i32; 3]) -> Option<NbtTag> {
    let key = (pos[0], pos[1], pos[2]);
    match app.world.lock() {
        Ok(world) => block_nbt_in(&world, key),
        Err(_) => None,
    }
}

/// Résout `targetPos`/`sourcePos` des commandes `/data` : position relative
/// au joueur/source, bornes de hauteur et chunk chargé (mêmes erreurs que
/// `BlockPosArgument.getLoadedBlockPos`).
fn resolve_data_block_arg(
    app: &App,
    ctx: &Context,
    key: &str,
) -> Result<[i32; 3], CommandSyntaxException> {
    let coords = *ctx
        .pos(key)
        .ok_or_else(|| simple("Missing position"))?;
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let p = coords.resolve_block(origin, yaw, pitch);
    if p[1] < 0 || p[1] >= CHUNK_SIZE_Y as i32 {
        return Err(simple(msg(
            "argument.pos.outofworld",
            "That position is out of this world!",
        )));
    }
    if let Ok(world) = app.world.lock() {
        if world
            .get_chunk(p[0].div_euclid(16), p[2].div_euclid(16))
            .is_none()
        {
            return Err(simple(msg(
                "argument.pos.unloaded",
                "That position is not loaded",
            )));
        }
    }
    Ok(p)
}

/// `BlockDataAccessor.access` : position de bloc + NBT `getData()`
/// (`saveWithFullMetadata`).
fn block_data_access(
    app: &App,
    ctx: &Context,
    key: &str,
) -> Result<(DataView, NbtTag), CommandSyntaxException> {
    let p = resolve_data_block_arg(app, ctx, key)?;
    match block_nbt_at(app, p) {
        Some(tag) => Ok((DataView::Block(p), tag)),
        None => Err(simple(msg(
            "commands.data.block.invalid",
            "The target block is not a block entity",
        ))),
    }
}

/// `BlockDataAccessor.setData` : recharge le block entity depuis le compound
/// modifié (`BlockEntity.load` + `setChanged` + `sendBlockUpdated`).
///
/// Blocs de commande : `CommandBlockEntity.load` + état de bloc
/// (`facing`/`conditional`). Block entities du registre : sérialiseurs
/// `block_entity_from_nbt` (coffres, fourneaux, panneaux, bibliothèques,
/// tables, blocs jigsaw, etc.). Écart documenté : un coffre double (pas de
/// NBT fidèle) reste en lecture seule.
fn write_block_nbt(
    app: &mut App,
    pos: [i32; 3],
    root: &NbtTag,
) -> Result<(), CommandSyntaxException> {
    let key = (pos[0], pos[1], pos[2]);
    let command_mode = app
        .world
        .lock()
        .ok()
        .and_then(|world| world.command_blocks.get(&key).map(|data| data.mode));
    if let Some(mode) = command_mode {
        let Some(mut data) =
            crate::world::command_block::from_anvil(mode.java_id(), root)
        else {
            return Err(simple(msg(
                "commands.data.block.invalid",
                "The target block is not a block entity",
            )));
        };
        let mut world = app.world.lock().map_err(|_| {
            simple(msg(
                "commands.data.block.invalid",
                "The target block is not a block entity",
            ))
        })?;
        let state = world.get_state_world(key.0, key.1, key.2);
        crate::world::command_block::apply_block_state(&mut data, state);
        world.command_blocks.register(key, data);
        return Ok(());
    }
    let block_id = app
        .world
        .lock()
        .map_err(|_| {
            simple(msg(
                "commands.data.block.invalid",
                "The target block is not a block entity",
            ))
        })?
        .get_block_world(key.0, key.1, key.2);
    if crate::world::block_entity::beehive::is_beehive_block(block_id) {
        let hive_pos = crate::world::gen::feature::Pos::new(key.0, key.1, key.2);
        let mut state = crate::world::block_entity::beehive::from_anvil(root);
        // `BlockEntity.load` ne touche pas `honey_level` (propriété du bloc) :
        // conserver le niveau et le PRNG de la ruche existante (ou du bloc).
        if let Some(old) = crate::world::block_entity::beehive::state(hive_pos) {
            state.honey_level = old.honey_level;
            state.rng = old.rng;
        } else if let Ok(world) = app.world.lock() {
            let world_state = world.get_state_world(key.0, key.1, key.2);
            state.honey_level = crate::world::block::property(world_state, "honey_level")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0)
                .min(crate::entity::mob::BEEHIVE_MAX_HONEY);
        }
        crate::world::block_entity::beehive::store_state(hive_pos, state);
        return Ok(());
    }
    let Some(be) = crate::world::block_entity::get(key) else {
        return Err(simple(msg(
            "commands.data.block.invalid",
            "The target block is not a block entity",
        )));
    };
    let Some(existing_tag) =
        crate::world::block_entity::structure::block_entity_to_nbt(key, &be, block_id)
    else {
        return Err(simple(msg(
            "commands.data.block.invalid",
            "The target block is not a block entity",
        )));
    };
    // `BlockEntity.load` recharge le type existant et ignore `Id` : forcer
    // l'id canonique du type avant `block_entity_from_nbt` (qui, lui,
    // dispatche sur `id` comme `loadStatic`) évite qu'un `/data merge`
    // touchant `id` ne convertisse le block entity en un autre type.
    let canonical_id = existing_tag
        .get("id")
        .and_then(|tag| tag.as_str())
        .unwrap_or_default()
        .to_string();
    let mut normalized;
    let load_root = if root.get("id").and_then(|tag| tag.as_str())
        == Some(canonical_id.as_str())
    {
        root
    } else {
        normalized = root.clone();
        normalized.set("id", NbtTag::String(canonical_id));
        &normalized
    };
    let Some(be) =
        crate::world::block_entity::structure::block_entity_from_nbt(key, load_root, block_id)
    else {
        return Err(simple(msg(
            "commands.data.block.invalid",
            "The target block is not a block entity",
        )));
    };
    crate::world::block_entity::store(key, be);
    Ok(())
}

/// Accès NBT d'une cible (`DataAccessor.getData`) ou d'une source
/// (`from`/`string`) : `source` sélectionne les arguments `sourcePos`/`source`.
fn data_access(
    app: &App,
    ctx: &Context,
    kind: DataTargetKind,
) -> Result<(DataView, NbtTag), CommandSyntaxException> {
    data_access_as(app, ctx, kind, false)
}

fn data_access_as(
    app: &App,
    ctx: &Context,
    kind: DataTargetKind,
    source: bool,
) -> Result<(DataView, NbtTag), CommandSyntaxException> {
    let name = if source { "source" } else { "target" };
    match kind {
        DataTargetKind::Block => {
            let pos_arg = if source { "sourcePos" } else { "targetPos" };
            block_data_access(app, ctx, pos_arg)
        }
        DataTargetKind::Entity => {
            let raw = arg_entity(ctx, name).unwrap_or_default();
            data_entity_access(app, ctx, &raw)
        }
        DataTargetKind::Storage => {
            let id = arg_str(ctx, name).unwrap_or_default();
            let tag = data_storage()
                .lock()
                .ok()
                .and_then(|s| s.get(&id).cloned())
                .unwrap_or(NbtTag::Compound(Vec::new()));
            Ok((DataView::Storage(id), tag))
        }
    }
}

/// UUID stable pour le NBT d'un mob natif (sans UUID Java) : dérivé de `uid`,
/// d'`entity_id` et de l'espèce, afin que `/data get entity` reste stable
/// entre deux lectures (seul le NBT Java persisté porte un vrai `UUID`).
fn mob_data_uuid(mob: &Mob) -> [i32; 4] {
    mob.java_uuid.unwrap_or([
        0x4d43_5253, // "MCRS"
        mob.uid as i32,
        mob.entity_id,
        mob.kind as i32,
    ])
}

/// NBT `Entity.saveWithoutId` d'un mob vivant, pour `/data entity` et
/// `nbt` des composants (`NbtPredicate.getEntityTagToCompare`). Réutilise le
/// sérialiseur d'export Java (`mob_entity_nbt`) et complète les clés communes
/// qu'il n'écrit pas encore : `Fire`, `Air`, `PortalCooldown`, `Invulnerable`
/// (faux si absent), `NoGravity` et `ActiveEffects` issus de l'état runtime.
fn mob_data_nbt(app: &App, index: usize) -> Option<NbtTag> {
    let mob = app.mobs.get(index)?;
    let uuid = mob_data_uuid(mob);
    let raw = mob
        .java_uuid
        .and_then(|u| app.java_entity_raw.get(&u));
    let mut tag = match raw {
        Some(raw) => crate::world::java_entity::mob_entity_nbt(Some(raw), uuid, mob),
        None => crate::world::java_entity::new_mob_nbt(uuid, mob),
    };
    tag.set(
        "Fire",
        NbtTag::Short(mob.fire_ticks.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    // Écart documenté : la réserve d'air des mobs n'est pas simulée par le
    // moteur ; `Entity.airSupply` par défaut vaut 300.
    tag.set("Air", NbtTag::Short(crate::entity::breath::MAX_AIR_SUPPLY as i16));
    tag.set("PortalCooldown", NbtTag::Int(0));
    if tag.get("Invulnerable").is_none() {
        tag.set("Invulnerable", NbtTag::Byte(0));
    }
    if mob.no_gravity {
        tag.set("NoGravity", NbtTag::Byte(1));
    } else {
        tag.remove("NoGravity");
    }
    if mob.effects.iter().next().is_some() {
        tag.set("ActiveEffects", mob.effects.to_nbt());
    } else {
        tag.remove("ActiveEffects");
    }
    Some(tag)
}

/// `Entity.getDisplayName().getString()` pour un mob (nom personnalisé sinon
/// description localisée de l'espèce).
fn mob_display_name(mob: &Mob) -> String {
    mob.custom_name
        .clone()
        .unwrap_or_else(|| mob.kind.display_name())
}

/// Accès `/data get|source entity <cible>` : joueur local (lecture seule) ou
/// mob vivant (résolu par `EntityArgument.getEntity`, donc sélecteur unique
/// obligatoire). Les bateaux/wagonnets ne sont pas portés par
/// `EntityDataAccessor` ici (`commands.data.entity.invalid`).
fn data_entity_access(
    app: &App,
    ctx: &Context,
    raw: &str,
) -> Result<(DataView, NbtTag), CommandSyntaxException> {
    let entity = super::dispatcher::resolve_command_entity(app, ctx, raw)?;
    match entity {
        super::dispatcher::CommandEntity::Player => {
            Ok((DataView::Entity(app.player_name.clone()), player_nbt(app)))
        }
        super::dispatcher::CommandEntity::Mob(index) => {
            let Some(mob) = app.mobs.get(index) else {
                return Err(simple(msg(
                    "argument.entity.notfound.entity",
                    "No entity was found",
                )));
            };
            let tag = mob_data_nbt(app, index).ok_or_else(|| {
                simple(msg("argument.entity.notfound.entity", "No entity was found"))
            })?;
            Ok((DataView::Entity(mob_display_name(mob)), tag))
        }
        super::dispatcher::CommandEntity::Boat(_)
        | super::dispatcher::CommandEntity::Minecart(_) => Err(simple(msg(
            "commands.data.entity.invalid",
            "Unable to modify player data",
        ))),
    }
}

fn mob_data_int(tag: &NbtTag) -> Option<i64> {
    nbt_numeric_i64(tag)
}

fn mob_data_bool(tag: &NbtTag) -> Option<bool> {
    match tag {
        NbtTag::Byte(v) => Some(*v != 0),
        NbtTag::Short(v) => Some(*v != 0),
        NbtTag::Int(v) => Some(*v != 0),
        NbtTag::Long(v) => Some(*v != 0),
        _ => None,
    }
}

/// `EntityDataAccessor.setData` sur un mob : `Entity.load` (relecture complète
/// des champs communs, variantes, équipement, attributs et effets) puis
/// `setUUID` restaure l'UUID d'origine. Les champs `Pos`/`Motion`/`Rotation`
/// suivent la convention NBT Vanilla (`Y` monde = `Y` moteur − 64, yaw Java =
/// yaw moteur − 90°).
fn apply_mob_data_nbt(root: &NbtTag, mob: &mut Mob) {
    use crate::entity::attributes::AttributeMap;
    use crate::entity::effect::ActiveEffects;
    // Champs communs à valeur par défaut quand la clé est absente
    // (`Entity.readAdditionalSaveData`/`LivingEntity.readAdditionalSaveData`).
    mob.set_custom_name(
        root.get("CustomName")
            .and_then(|t| t.as_str())
            .map(crate::minecraft_data::component_plain_text),
    );
    mob.custom_name_visible = root
        .get("CustomNameVisible")
        .and_then(mob_data_bool)
        .unwrap_or(false);
    mob.silent = root.get("Silent").and_then(mob_data_bool).unwrap_or(false);
    mob.left_handed = root
        .get("LeftHanded")
        .and_then(mob_data_bool)
        .unwrap_or(false);
    mob.no_ai = root.get("NoAI").and_then(mob_data_bool).unwrap_or(false);
    mob.glowing = root.get("Glowing").and_then(mob_data_bool).unwrap_or(false);
    mob.invulnerable = root
        .get("Invulnerable")
        .and_then(mob_data_bool)
        .unwrap_or(false);
    mob.no_gravity = root
        .get("NoGravity")
        .and_then(mob_data_bool)
        .unwrap_or(false);
    mob.on_ground = root.get("OnGround").and_then(mob_data_bool).unwrap_or(false);
    mob.fire_ticks = root
        .get("Fire")
        .and_then(mob_data_int)
        .unwrap_or(0)
        .clamp(0, i32::MAX as i64) as i32;
    if let Some(distance) = root.get("FallDistance").and_then(nbt_number) {
        mob.fall_distance = (distance as f32).max(0.0);
    }
    mob.ticks_frozen = root
        .get("TicksFrozen")
        .and_then(mob_data_int)
        .unwrap_or(0)
        .clamp(0, crate::entity::breath::TICKS_REQUIRED_TO_FREEZE as i64)
        as i32;
    // `AttributeMap.load` remplace la carte ; `apply_variant_nbt` recharge
    // les attributs filtrés depuis la liste `Attributes`.
    mob.attributes = AttributeMap::new();
    mob.effects = root
        .get("ActiveEffects")
        .map(ActiveEffects::from_nbt)
        .unwrap_or_default();
    crate::world::java_entity::apply_variant_nbt(root, mob);
    // Position (`Pos` en coordonnées Vanilla : Y moteur = Y Java + 64).
    if let Some(list) = root.get("Pos").and_then(|t| t.as_list()) {
        if list.len() >= 3 {
            if let (Some(x), Some(y), Some(z)) = (
                list.get(0).and_then(nbt_number),
                list.get(1).and_then(nbt_number),
                list.get(2).and_then(nbt_number),
            ) {
                let p = Vector3::new(x as f32, y as f32 + 64.0, z as f32);
                mob.position = p;
                mob.prev_position = p;
            }
        }
    }
    if let Some(list) = root.get("Motion").and_then(|t| t.as_list()) {
        if list.len() >= 3 {
            if let (Some(x), Some(y), Some(z)) = (
                list.get(0).and_then(nbt_number),
                list.get(1).and_then(nbt_number),
                list.get(2).and_then(nbt_number),
            ) {
                mob.velocity = Vector3::new(x as f32, y as f32, z as f32);
            }
        }
    }
    if let Some(list) = root.get("Rotation").and_then(|t| t.as_list()) {
        if list.len() >= 2 {
            if let (Some(java_yaw), Some(pitch)) = (
                list.get(0).and_then(nbt_number),
                list.get(1).and_then(nbt_number),
            ) {
                let yaw =
                    crate::world::java_entity::java_yaw_to_engine(java_yaw as f32);
                mob.yaw = yaw;
                mob.prev_yaw = yaw;
                mob.head_yaw = yaw;
                mob.prev_head_yaw = yaw;
                mob.head_pitch = pitch as f32;
                mob.prev_head_pitch = pitch as f32;
            }
        }
    }
    if let Some(health) = root.get("Health").and_then(nbt_number) {
        let max = mob.max_health();
        mob.health = (health as f32).clamp(0.0, max);
    }
}

/// `EntityDataAccessor.setData` : refuse le joueur (`commands.data.entity.invalid`)
/// et réécrit un mob vivant (y compris son NBT brut Java pour préserver les
/// champs inconnus d'un monde importé).
fn write_entity_nbt(
    app: &mut App,
    ctx: &Context,
    raw: &str,
    root: &NbtTag,
) -> Result<String, CommandSyntaxException> {
    let entity = super::dispatcher::resolve_command_entity(app, ctx, raw)?;
    match entity {
        super::dispatcher::CommandEntity::Player
        | super::dispatcher::CommandEntity::Boat(_)
        | super::dispatcher::CommandEntity::Minecart(_) => Err(simple(msg(
            "commands.data.entity.invalid",
            "Unable to modify player data",
        ))),
        super::dispatcher::CommandEntity::Mob(index) => {
            let Some(mob) = app.mobs.get_mut(index) else {
                return Err(simple(msg(
                    "argument.entity.notfound.entity",
                    "No entity was found",
                )));
            };
            // `setUUID` restaure l'UUID d'origine après `Entity.load`.
            let mut normalized = root.clone();
            if let Some(uuid) = mob.java_uuid {
                normalized.set("UUID", NbtTag::IntArray(uuid.to_vec()));
            }
            normalized.set("id", NbtTag::String(mob.kind.name().to_string()));
            apply_mob_data_nbt(&normalized, mob);
            let display = mob_display_name(mob);
            let uuid = mob.java_uuid;
            if let Some(uuid) = uuid {
                if app.java_entity_raw.contains_key(&uuid) {
                    app.java_entity_raw.insert(uuid, normalized);
                }
            }
            Ok(display)
        }
    }
}

fn data_modified_entity_message(ctx: &mut Context, name: &str) {
    success(
        ctx,
        fmt_msg(
            "commands.data.entity.modified",
            "Modified entity data of %s",
            &[name.to_string()],
        ),
    );
}

fn data_print_message(view: &DataView, tag: &NbtTag) -> String {
    match view {
        DataView::Block(p) => fmt_msg(
            "commands.data.block.query",
            "%s, %s, %s has the following block data: %s",
            &[
                p[0].to_string(),
                p[1].to_string(),
                p[2].to_string(),
                nbt_pretty(tag),
            ],
        ),
        DataView::Entity(name) => fmt_msg(
            "commands.data.entity.query",
            "%s has the following entity data: %s",
            &[name.clone(), nbt_pretty(tag)],
        ),
        DataView::Storage(id) => fmt_msg(
            "commands.data.storage.query",
            "Storage %s has the following contents: %s",
            &[id.clone(), nbt_pretty(tag)],
        ),
    }
}

fn data_path_message(view: &DataView, path: &str, scale: f64, value: i32) -> String {
    let scale = format!("{:.2}", scale);
    match view {
        DataView::Block(p) => fmt_msg(
            "commands.data.block.get",
            "%s on block %s, %s, %s after scale factor of %s is %s",
            &[
                path.to_string(),
                p[0].to_string(),
                p[1].to_string(),
                p[2].to_string(),
                scale,
                value.to_string(),
            ],
        ),
        DataView::Entity(name) => fmt_msg(
            "commands.data.entity.get",
            "%s on %s after scale factor of %s is %s",
            &[path.to_string(), name.clone(), scale, value.to_string()],
        ),
        DataView::Storage(id) => fmt_msg(
            "commands.data.storage.get",
            "%s in storage %s after scale factor of %s is %s",
            &[path.to_string(), id.clone(), scale, value.to_string()],
        ),
    }
}

fn data_get(
    app: &mut App,
    ctx: &mut Context,
    path: Option<(String, Option<f64>)>,
) -> Result<i32, CommandSyntaxException> {
    let Some(kind) = data_kind_of(ctx) else {
        return Err(simple("Invalid data target"));
    };
    let (view, root) = data_access(app, ctx, kind)?;
    let Some((raw_path, scale)) = path else {
        success(ctx, data_print_message(&view, &root));
        return Ok(1);
    };
    let segments = parse_nbt_path(&raw_path)?;
    let values = nbt_resolve(&root, &segments);
    if values.is_empty() {
        return Err(simple(fmt_msg(
            "commands.data.get.unknown",
            "Can't get %s; tag doesn't exist",
            &[raw_path],
        )));
    }
    if values.len() > 1 {
        return Err(simple(msg(
            "commands.data.get.multiple",
            "This argument accepts a single NBT value",
        )));
    }
    let tag = &values[0];
    match scale {
        None => {
            success(ctx, data_print_message(&view, tag));
            Ok(nbt_size(tag).unwrap_or(1))
        }
        Some(scale) => {
            let Some(number) = nbt_number(tag) else {
                return Err(simple(fmt_msg(
                    "commands.data.get.invalid",
                    "Can't get %s; only numeric tags are allowed",
                    &[raw_path],
                )));
            };
            let value = (number * scale).floor() as i32;
            success(ctx, data_path_message(&view, &raw_path, scale, value));
            Ok(value)
        }
    }
}

fn exec_data_get(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    data_get(app, ctx, None)
}

fn exec_data_get_path(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let path = arg_str(ctx, "path").unwrap_or_default();
    let scale = ctx.double("scale");
    data_get(app, ctx, Some((path, scale)))
}

// ── `/data` : parsing SNBT (sous-ensemble de `TagParser`) ───────────────────

/// Erreur SNBT Vanilla (`TagParser`).
fn nbt_error(key: &str, fallback: &'static str) -> CommandSyntaxException {
    simple(msg(key, fallback))
}

/// `TagParser` réduit : compounds, listes (dont `[B;]`/`[I;]`/`[L;]`),
/// chaînes quotées, nombres suffixés (`b`,`s`,`L`,`f`,`d`) et booléens.
/// Les octets Unicode sont acceptés dans les chaînes (UTF-8).
pub(super) struct SnbtParser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> SnbtParser<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, pos: 0 }
    }

    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.pos += self.peek().unwrap().len_utf8();
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), CommandSyntaxException> {
        if self.peek() == Some(expected) {
            self.bump();
            Ok(())
        } else {
            Err(nbt_error("argument.nbt.expected.value", "Expected value"))
        }
    }

    fn parse_root(&mut self) -> Result<NbtTag, CommandSyntaxException> {
        self.skip_ws();
        let tag = self.parse_value()?;
        self.skip_ws();
        if self.peek().is_some() {
            return Err(nbt_error(
                "argument.nbt.trailing",
                "Unexpected trailing data",
            ));
        }
        Ok(tag)
    }

    /// Analyse une valeur SNBT au début de `text` et renvoie le nombre
    /// d'octets consommés (motifs de `NbtPathArgument` dans une commande,
    /// NBT `{…}` de `BlockStateParser.readNbt`).
    pub(super) fn parse_value_prefix(text: &str) -> Result<(NbtTag, usize), CommandSyntaxException> {
        let mut parser = SnbtParser::new(text);
        parser.skip_ws();
        let tag = parser.parse_value()?;
        Ok((tag, parser.pos))
    }

    fn parse_value(&mut self) -> Result<NbtTag, CommandSyntaxException> {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.parse_compound(),
            Some('[') => self.parse_list(),
            Some('"') | Some('\'') => Ok(NbtTag::String(self.parse_quoted()?)),
            Some(_) => self.parse_bare(),
            None => Err(nbt_error(
                "argument.nbt.expected.value",
                "Expected value",
            )),
        }
    }

    fn parse_quoted(&mut self) -> Result<String, CommandSyntaxException> {
        let quote = self.bump().unwrap();
        let mut out = String::new();
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    let escaped = self.bump().ok_or_else(|| {
                        nbt_error("argument.nbt.expected.value", "Expected value")
                    })?;
                    out.push(match escaped {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        'b' => '\u{8}',
                        'f' => '\u{c}',
                        other => other,
                    });
                }
                c if c == quote => return Ok(out),
                c => out.push(c),
            }
        }
        Err(nbt_error("argument.nbt.expected.value", "Expected value"))
    }

    fn parse_key(&mut self) -> Result<String, CommandSyntaxException> {
        self.skip_ws();
        if matches!(self.peek(), Some('"') | Some('\'')) {
            return self.parse_quoted();
        }
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == ':' || c.is_whitespace() || matches!(c, '{' | '}' | '[' | ']' | ',' | '=') {
                break;
            }
            self.bump();
        }
        if self.pos == start {
            return Err(nbt_error("argument.nbt.expected.key", "Expected key"));
        }
        Ok(self.text[start..self.pos].to_string())
    }

    fn parse_compound(&mut self) -> Result<NbtTag, CommandSyntaxException> {
        self.expect('{')?;
        let mut entries: Vec<(String, NbtTag)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.bump();
            return Ok(NbtTag::Compound(entries));
        }
        loop {
            let key = self.parse_key()?;
            self.skip_ws();
            // Vanilla accepte `:` et `=` comme séparateur clé/valeur.
            match self.peek() {
                Some(':') | Some('=') => {
                    self.bump();
                }
                _ => {
                    return Err(nbt_error(
                        "argument.nbt.expected.value",
                        "Expected value",
                    ))
                }
            }
            let value = self.parse_value()?;
            if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k.as_str() == key.as_str()) {
                *slot = value;
            } else {
                entries.push((key, value));
            }
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.bump();
                    self.skip_ws();
                    if self.peek() == Some('}') {
                        self.bump();
                        return Ok(NbtTag::Compound(entries));
                    }
                }
                Some('}') => {
                    self.bump();
                    return Ok(NbtTag::Compound(entries));
                }
                _ => {
                    return Err(nbt_error(
                        "argument.nbt.expected.value",
                        "Expected value",
                    ))
                }
            }
        }
    }

    fn parse_list(&mut self) -> Result<NbtTag, CommandSyntaxException> {
        self.expect('[')?;
        self.skip_ws();
        // Tableaux : `[B; …]`, `[I; …]`, `[L; …]`.
        if let Some(kind) = self.peek() {
            if matches!(kind, 'B' | 'I' | 'L') {
                let save = self.pos;
                self.bump();
                if self.peek() == Some(';') {
                    self.bump();
                    return self.parse_array(kind);
                }
                self.pos = save;
            }
        }
        let mut items = Vec::new();
        let mut elem_type = 0u8;
        self.skip_ws();
        if self.peek() == Some(']') {
            self.bump();
            return Ok(NbtTag::List { elem_type, items });
        }
        loop {
            let value = self.parse_value()?;
            let ty = value.type_id();
            if elem_type == 0 {
                elem_type = ty;
            } else if elem_type != ty {
                return Err(simple(fmt_msg(
                    "argument.nbt.list.mixed",
                    "Can't insert %s into list of %s",
                    &[type_name(ty).to_string(), type_name(elem_type).to_string()],
                )));
            }
            items.push(value);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.bump();
                    self.skip_ws();
                    if self.peek() == Some(']') {
                        self.bump();
                        return Ok(NbtTag::List { elem_type, items });
                    }
                }
                Some(']') => {
                    self.bump();
                    return Ok(NbtTag::List { elem_type, items });
                }
                _ => {
                    return Err(nbt_error(
                        "argument.nbt.expected.value",
                        "Expected value",
                    ))
                }
            }
        }
    }

    fn parse_array(&mut self, kind: char) -> Result<NbtTag, CommandSyntaxException> {
        let mut bytes = Vec::new();
        let mut ints = Vec::new();
        let mut longs = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.bump();
        } else {
            loop {
                self.skip_ws();
                let token = self.read_bare_token();
                if token.is_empty() {
                    return Err(nbt_error(
                        "argument.nbt.expected.value",
                        "Expected value",
                    ));
                }
                let clean = token.trim_end_matches(['b', 'B', 's', 'S', 'l', 'L']);
                let number: i64 = clean.parse().map_err(|_| {
                    simple(fmt_msg(
                        "argument.nbt.array.invalid",
                        "Invalid array type '%s'",
                        &[kind.to_string()],
                    ))
                })?;
                match kind {
                    'B' => bytes.push(number as i8 as u8),
                    'I' => ints.push(number as i32),
                    _ => longs.push(number),
                }
                self.skip_ws();
                match self.peek() {
                    Some(',') => {
                        self.bump();
                    }
                    Some(']') => {
                        self.bump();
                        break;
                    }
                    _ => {
                        return Err(nbt_error(
                            "argument.nbt.expected.value",
                            "Expected value",
                        ))
                    }
                }
            }
        }
        Ok(match kind {
            'B' => NbtTag::ByteArray(bytes),
            'I' => NbtTag::IntArray(ints),
            _ => NbtTag::LongArray(longs),
        })
    }

    fn read_bare_token(&mut self) -> String {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_whitespace() || matches!(c, ',' | ']' | '}' | '{' | '[') {
                break;
            }
            self.bump();
        }
        self.text[start..self.pos].to_string()
    }

    fn parse_bare(&mut self) -> Result<NbtTag, CommandSyntaxException> {
        let token = self.read_bare_token();
        if token.is_empty() {
            return Err(nbt_error(
                "argument.nbt.expected.value",
                "Expected value",
            ));
        }
        // `TagParser.type` : un jeton non numérique devient une chaîne.
        if token.eq_ignore_ascii_case("true") {
            return Ok(NbtTag::Byte(1));
        }
        if token.eq_ignore_ascii_case("false") {
            return Ok(NbtTag::Byte(0));
        }
        let (body, kind) = match token.chars().last() {
            Some('b') | Some('B') => (&token[..token.len() - 1], Some('b')),
            Some('s') | Some('S') => (&token[..token.len() - 1], Some('s')),
            Some('l') | Some('L') => (&token[..token.len() - 1], Some('l')),
            Some('f') | Some('F') => (&token[..token.len() - 1], Some('f')),
            Some('d') | Some('D') => (&token[..token.len() - 1], Some('d')),
            _ => (token.as_str(), None),
        };
        let parsed = match kind {
            Some('b') => body.parse::<i8>().ok().map(NbtTag::Byte),
            Some('s') => body.parse::<i16>().ok().map(NbtTag::Short),
            Some('l') => body.parse::<i64>().ok().map(NbtTag::Long),
            Some('f') => body.parse::<f32>().ok().map(NbtTag::Float),
            Some('d') => body.parse::<f64>().ok().map(NbtTag::Double),
            _ => {
                if token.contains('.') || token.contains('e') || token.contains('E') {
                    token.parse::<f64>().ok().map(NbtTag::Double)
                } else if let Ok(v) = token.parse::<i32>() {
                    Some(NbtTag::Int(v))
                } else {
                    token.parse::<i64>().ok().map(NbtTag::Long)
                }
            }
        };
        Ok(parsed.unwrap_or_else(|| NbtTag::String(token)))
    }
}

fn parse_snbt(text: &str) -> Result<NbtTag, CommandSyntaxException> {
    SnbtParser::new(text).parse_root()
}

/// Nom Vanilla d'un type NBT (`Tag.TAG_NAMES`, pour `argument.nbt.*.mixed`).
fn type_name(id: u8) -> &'static str {
    match id {
        0 => "END",
        1 => "BYTE",
        2 => "SHORT",
        3 => "INT",
        4 => "LONG",
        5 => "FLOAT",
        6 => "DOUBLE",
        7 => "BYTE[]",
        8 => "STRING",
        9 => "LIST",
        10 => "COMPOUND",
        11 => "INT[]",
        _ => "LONG[]",
    }
}

fn parse_snbt_compound(text: &str) -> Result<NbtTag, CommandSyntaxException> {
    let tag = parse_snbt(text)?;
    if !matches!(tag, NbtTag::Compound(_)) {
        return Err(nbt_error(
            "argument.nbt.expected.value",
            "Expected value",
        ));
    }
    Ok(tag)
}

/// `CompoundTag.merge` récursif (les compounds communs fusionnent, les autres
/// valeurs sont remplacées). Renvoie vrai si la cible a changé.
fn nbt_merge_compound(target: &mut NbtTag, source: &NbtTag) -> bool {
    let Some(source_entries) = source.as_compound() else {
        return false;
    };
    let Some(target_entries) = target.as_compound_mut() else {
        return false;
    };
    let mut changed = false;
    for (key, value) in source_entries {
        if let Some((_, slot)) = target_entries.iter_mut().find(|(k, _)| k.as_str() == key.as_str()) {
            let both_compounds =
                matches!(slot, NbtTag::Compound(_)) && matches!(value, NbtTag::Compound(_));
            if both_compounds {
                changed |= nbt_merge_compound(slot, value);
            } else if slot != value {
                *slot = value.clone();
                changed = true;
            }
        } else {
            target_entries.push((key.clone(), value.clone()));
            changed = true;
        }
    }
    changed
}

/// `NbtPath.isTooDeep` (profondeur ≥ 512).
fn nbt_too_deep(tag: &NbtTag, depth: usize) -> bool {
    if depth >= 512 {
        return true;
    }
    match tag {
        NbtTag::Compound(entries) => entries
            .iter()
            .any(|(_, value)| nbt_too_deep(value, depth + 1)),
        NbtTag::List { items, .. } => items
            .iter()
            .any(|value| nbt_too_deep(value, depth + 1)),
        _ => false,
    }
}

/// `Node.createPreferredParentTag` : compound pour une clé, liste pour un
/// sélecteur d'élément.
fn nbt_preferred_parent(node: &NbtSeg) -> NbtTag {
    match node {
        NbtSeg::Key(_) | NbtSeg::MatchObject(..) | NbtSeg::MatchRoot(_) => {
            NbtTag::Compound(Vec::new())
        }
        NbtSeg::Index(_) | NbtSeg::AllElements | NbtSeg::MatchElement(_) => NbtTag::List {
            elem_type: 0,
            items: Vec::new(),
        },
    }
}

/// Applique `visit` à chaque enfant sélectionné par `node` (`Node.getTag` ou
/// `Node.getOrCreateTag` si `create_supplier` est fourni). Les mutations de
/// `visit` portent sur le sous-arbre de l'enfant et ne modifient pas la liste
/// d'éléments parcourue.
fn nbt_node_visit_get_mut<F>(
    tag: &mut NbtTag,
    node: &NbtSeg,
    create_supplier: Option<&NbtTag>,
    visit: &mut F,
) -> Result<i32, CommandSyntaxException>
where
    F: FnMut(&mut NbtTag) -> Result<i32, CommandSyntaxException>,
{
    let mut changed = 0;
    match node {
        NbtSeg::Key(key) => {
            if let NbtTag::Compound(entries) = tag {
                if let Some(i) = entries.iter().position(|(k, _)| k == key) {
                    changed += visit(&mut entries[i].1)?;
                } else if let Some(supplier) = create_supplier {
                    entries.push((key.clone(), supplier.clone()));
                    let last = entries.len() - 1;
                    changed += visit(&mut entries[last].1)?;
                }
            }
        }
        NbtSeg::Index(index) => match tag {
            NbtTag::List { items, .. } => {
                if let Some(i) = path_index(*index, items.len()) {
                    changed += visit(&mut items[i])?;
                }
            }
            // `CollectionTag.get(j)` d'un tableau rend un tag scalaire neuf :
            // seule la visite par `getOrCreate` (merge/append sur un scalaire,
            // qui échoue en `expected_object`/`expected_list`) l'utilise.
            NbtTag::ByteArray(_) | NbtTag::IntArray(_) | NbtTag::LongArray(_) => {
                if let Some(mut elem) = nbt_collection_get(tag, *index) {
                    changed += visit(&mut elem)?;
                }
            }
            _ => {}
        },
        NbtSeg::AllElements => match tag {
            NbtTag::List { elem_type, items } => {
                if create_supplier.is_some() && items.is_empty() {
                    let supplier = create_supplier.unwrap();
                    let ty = supplier.type_id();
                    if ty != 0 {
                        *elem_type = ty;
                        items.push(supplier.clone());
                        changed += visit(&mut items[0])?;
                    }
                } else {
                    for item in items.iter_mut() {
                        changed += visit(item)?;
                    }
                }
            }
            NbtTag::ByteArray(_) | NbtTag::IntArray(_) | NbtTag::LongArray(_) => {
                for mut elem in nbt_collection_all(tag) {
                    changed += visit(&mut elem)?;
                }
            }
            _ => {}
        },
        NbtSeg::MatchElement(pattern) => {
            if let NbtTag::List { elem_type, items } = tag {
                let mut matched = false;
                let len = items.len();
                for i in 0..len {
                    if nbt_matches_pattern(pattern, &items[i]) {
                        changed += visit(&mut items[i])?;
                        matched = true;
                    }
                }
                if !matched {
                    if let Some(_supplier) = create_supplier {
                        // `MatchElementNode.getOrCreateTag` ajoute le motif
                        // lui-même (pas le fournisseur) quand rien ne
                        // correspond.
                        let ty = pattern.type_id();
                        if ty != 0 && (*elem_type == 0 || *elem_type == ty) {
                            if *elem_type == 0 {
                                *elem_type = ty;
                            }
                            items.push(pattern.clone());
                            let last = items.len() - 1;
                            changed += visit(&mut items[last])?;
                        }
                    }
                }
            }
        }
        NbtSeg::MatchObject(key, pattern) => {
            if let NbtTag::Compound(entries) = tag {
                if let Some(i) = entries.iter().position(|(k, _)| k == key) {
                    if nbt_matches_pattern(pattern, &entries[i].1) {
                        changed += visit(&mut entries[i].1)?;
                    }
                } else if create_supplier.is_some() {
                    // Même règle que `MatchElementNode` : le motif est inséré.
                    entries.push((key.clone(), pattern.clone()));
                    let last = entries.len() - 1;
                    changed += visit(&mut entries[last].1)?;
                }
            }
        }
        NbtSeg::MatchRoot(pattern) => {
            if matches!(tag, NbtTag::Compound(_)) && nbt_matches_pattern(pattern, tag) {
                changed += visit(tag)?;
            }
        }
    }
    Ok(changed)
}

/// `Node.setTag` : remplace les cibles du dernier segment (le parent est
/// `parent`). Les types incompatibles sont ignorés comme `ListTag.setTag`.
fn nbt_node_set_tag(parent: &mut NbtTag, node: &NbtSeg, value: &NbtTag) -> i32 {
    match node {
        NbtSeg::Key(key) => {
            if let NbtTag::Compound(entries) = parent {
                if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k == key) {
                    if slot == value {
                        return 0;
                    }
                    *slot = value.clone();
                    return 1;
                }
                entries.push((key.clone(), value.clone()));
                return 1;
            }
            0
        }
        NbtSeg::Index(index) => match parent {
            NbtTag::List { elem_type, items } => {
                let Some(i) = path_index(*index, items.len()) else {
                    return 0;
                };
                if items[i] == *value {
                    return 0;
                }
                let ty = value.type_id();
                if ty == 0 || (*elem_type != 0 && *elem_type != ty) {
                    return 0;
                }
                if *elem_type == 0 {
                    *elem_type = ty;
                }
                items[i] = value.clone();
                1
            }
            // `IndexedElementNode.setTag` : `CollectionTag.setTag(j, tag1)`
            // accepte tout `NumericTag` et le convertit.
            NbtTag::ByteArray(v) => {
                let Some(i) = path_index(*index, v.len()) else {
                    return 0;
                };
                if NbtTag::Byte(v[i] as i8) == *value {
                    return 0;
                }
                let Some(num) = nbt_numeric_i64(value) else {
                    return 0;
                };
                v[i] = (num as i8) as u8;
                1
            }
            NbtTag::IntArray(v) => {
                let Some(i) = path_index(*index, v.len()) else {
                    return 0;
                };
                if NbtTag::Int(v[i]) == *value {
                    return 0;
                }
                let Some(num) = nbt_numeric_i64(value) else {
                    return 0;
                };
                v[i] = num as i32;
                1
            }
            NbtTag::LongArray(v) => {
                let Some(i) = path_index(*index, v.len()) else {
                    return 0;
                };
                if NbtTag::Long(v[i]) == *value {
                    return 0;
                }
                let Some(num) = nbt_numeric_i64(value) else {
                    return 0;
                };
                v[i] = num;
                1
            }
            _ => 0,
        },
        NbtSeg::AllElements => match parent {
            NbtTag::List { elem_type, items } => {
                let n = items.len();
                if n == 0 {
                    let ty = value.type_id();
                    if ty != 0 {
                        *elem_type = ty;
                        items.push(value.clone());
                    }
                    return 1;
                }
                let equal = items.iter().filter(|item| *item == value).count();
                let changed = n - equal;
                if changed == 0 {
                    return 0;
                }
                let ty = value.type_id();
                items.clear();
                *elem_type = 0;
                if ty == 0 {
                    return 0;
                }
                *elem_type = ty;
                for _ in 0..n {
                    items.push(value.clone());
                }
                changed as i32
            }
            NbtTag::ByteArray(v) => {
                let n = v.len();
                let numeric = nbt_numeric_i64(value);
                if n == 0 {
                    if let Some(num) = numeric {
                        v.push((num as i8) as u8);
                    }
                    return 1;
                }
                let changed = v
                    .iter()
                    .filter(|b| NbtTag::Byte(**b as i8) != *value)
                    .count();
                if changed == 0 {
                    return 0;
                }
                v.clear();
                if let Some(num) = numeric {
                    let b = (num as i8) as u8;
                    v.extend(std::iter::repeat(b).take(n));
                }
                changed as i32
            }
            NbtTag::IntArray(v) => {
                let n = v.len();
                let numeric = nbt_numeric_i64(value);
                if n == 0 {
                    if let Some(num) = numeric {
                        v.push(num as i32);
                    }
                    return 1;
                }
                let changed = v
                    .iter()
                    .filter(|x| NbtTag::Int(**x) != *value)
                    .count();
                if changed == 0 {
                    return 0;
                }
                v.clear();
                if let Some(num) = numeric {
                    v.extend(std::iter::repeat(num as i32).take(n));
                }
                changed as i32
            }
            NbtTag::LongArray(v) => {
                let n = v.len();
                let numeric = nbt_numeric_i64(value);
                if n == 0 {
                    if let Some(num) = numeric {
                        v.push(num);
                    }
                    return 1;
                }
                let changed = v
                    .iter()
                    .filter(|x| NbtTag::Long(**x) != *value)
                    .count();
                if changed == 0 {
                    return 0;
                }
                v.clear();
                if let Some(num) = numeric {
                    v.extend(std::iter::repeat(num).take(n));
                }
                changed as i32
            }
            _ => 0,
        },
        NbtSeg::MatchElement(pattern) => {
            if let NbtTag::List { elem_type, items } = parent {
                let len = items.len();
                if len == 0 {
                    let ty = value.type_id();
                    if ty != 0 {
                        *elem_type = ty;
                        items.push(value.clone());
                    }
                    return 1;
                }
                let mut count = 0;
                for i in 0..len {
                    if nbt_matches_pattern(pattern, &items[i]) && items[i] != *value {
                        let ty = value.type_id();
                        if ty != 0 && (*elem_type == 0 || *elem_type == ty) {
                            if *elem_type == 0 {
                                *elem_type = ty;
                            }
                            items[i] = value.clone();
                            count += 1;
                        }
                    }
                }
                return count;
            }
            0
        }
        NbtSeg::MatchObject(key, pattern) => {
            if let NbtTag::Compound(entries) = parent {
                if let Some(i) = entries.iter().position(|(k, _)| k == key) {
                    if nbt_matches_pattern(pattern, &entries[i].1) {
                        if entries[i].1 == *value {
                            return 0;
                        }
                        entries[i].1 = value.clone();
                        return 1;
                    }
                }
            }
            0
        }
        NbtSeg::MatchRoot(_) => 0,
    }
}

/// `NbtPath.set` : remplace chaque cible, en créant les parents intermédiaires
/// (`getOrCreateParents`) et en clonant la valeur pour chaque cible.
fn nbt_set_path(tag: &mut NbtTag, path: &[NbtSeg], value: &NbtTag) -> i32 {
    let Some((first, rest)) = path.split_first() else {
        return 0;
    };
    if rest.is_empty() {
        return nbt_node_set_tag(tag, first, value);
    }
    let supplier = nbt_preferred_parent(&rest[0]);
    let mut recurse =
        |child: &mut NbtTag| -> Result<i32, CommandSyntaxException> {
            Ok(nbt_set_path(child, rest, value))
        };
    nbt_node_visit_get_mut(tag, first, Some(&supplier), &mut recurse).unwrap_or(0)
}

/// `Node.removeTag` : retire les cibles du dernier segment.
fn nbt_node_remove_tag(parent: &mut NbtTag, node: &NbtSeg) -> i32 {
    match node {
        NbtSeg::Key(key) => i32::from(parent.remove(key).is_some()),
        NbtSeg::Index(index) => match parent {
            NbtTag::List { elem_type, items } => {
                let Some(i) = path_index(*index, items.len()) else {
                    return 0;
                };
                items.remove(i);
                if items.is_empty() {
                    *elem_type = 0;
                }
                return 1;
            }
            NbtTag::ByteArray(v) => {
                if let Some(i) = path_index(*index, v.len()) {
                    v.remove(i);
                    return 1;
                }
                0
            }
            NbtTag::IntArray(v) => {
                if let Some(i) = path_index(*index, v.len()) {
                    v.remove(i);
                    return 1;
                }
                0
            }
            NbtTag::LongArray(v) => {
                if let Some(i) = path_index(*index, v.len()) {
                    v.remove(i);
                    return 1;
                }
                0
            }
            _ => 0,
        },
        NbtSeg::AllElements => match parent {
            NbtTag::List { elem_type, items } => {
                let n = items.len();
                if n > 0 {
                    items.clear();
                    *elem_type = 0;
                    return n as i32;
                }
                0
            }
            NbtTag::ByteArray(v) => {
                let n = v.len();
                v.clear();
                n as i32
            }
            NbtTag::IntArray(v) => {
                let n = v.len();
                v.clear();
                n as i32
            }
            NbtTag::LongArray(v) => {
                let n = v.len();
                v.clear();
                n as i32
            }
            _ => 0,
        },
        NbtSeg::MatchElement(pattern) => {
            if let NbtTag::List { elem_type, items } = parent {
                let mut count = 0;
                for i in (0..items.len()).rev() {
                    if nbt_matches_pattern(pattern, &items[i]) {
                        items.remove(i);
                        count += 1;
                    }
                }
                if items.is_empty() {
                    *elem_type = 0;
                }
                return count;
            }
            0
        }
        NbtSeg::MatchObject(key, pattern) => {
            if let NbtTag::Compound(entries) = parent {
                if let Some(i) = entries.iter().position(|(k, _)| k == key) {
                    if nbt_matches_pattern(pattern, &entries[i].1) {
                        entries.remove(i);
                        return 1;
                    }
                }
            }
            0
        }
        NbtSeg::MatchRoot(_) => 0,
    }
}

/// `NbtPath.remove` : supprime la/les cibles terminales après `getTag` des
/// parents (aucune création).
fn nbt_remove_path(tag: &mut NbtTag, path: &[NbtSeg]) -> i32 {
    let Some((first, rest)) = path.split_first() else {
        return 0;
    };
    if rest.is_empty() {
        return nbt_node_remove_tag(tag, first);
    }
    let mut recurse =
        |child: &mut NbtTag| -> Result<i32, CommandSyntaxException> {
            Ok(nbt_remove_path(child, rest))
        };
    nbt_node_visit_get_mut(tag, first, None, &mut recurse).unwrap_or(0)
}

/// `NbtPath.getOrCreate` puis application de `leaf` à chaque cible (insertion
/// de liste, fusion de compound). Le fournisseur terminal est `leaf_supplier`
/// (`CompoundTag::new` pour merge, `ListTag::new` pour append/prepend/insert).
fn nbt_path_get_or_create_apply<F>(
    tag: &mut NbtTag,
    path: &[NbtSeg],
    leaf_supplier: &NbtTag,
    leaf: &mut F,
) -> Result<i32, CommandSyntaxException>
where
    F: FnMut(&mut NbtTag) -> Result<i32, CommandSyntaxException>,
{
    let Some((first, rest)) = path.split_first() else {
        return leaf(tag);
    };
    if rest.is_empty() {
        return nbt_node_visit_get_mut(tag, first, Some(leaf_supplier), leaf);
    }
    let supplier = nbt_preferred_parent(&rest[0]);
    let mut recurse = |child: &mut NbtTag| -> Result<i32, CommandSyntaxException> {
        nbt_path_get_or_create_apply(child, rest, leaf_supplier, &mut *leaf)
    };
    nbt_node_visit_get_mut(tag, first, Some(&supplier), &mut recurse)
}

/// `NbtPath.insert` / `ListTag.addTag` : insertion d'une ou plusieurs valeurs
/// à `index` (négatif = depuis la fin, `-1` = append). Un type incompatible
/// est ignoré (`updateType` faux) ; renvoie 1 si au moins une valeur a été
/// insérée dans cette liste.
fn nbt_list_insert(
    tag: &mut NbtTag,
    index: i32,
    values: &[NbtTag],
) -> Result<i32, CommandSyntaxException> {
    let expected_list = |tag: &NbtTag| {
        simple(fmt_msg(
            "commands.data.modify.expected_list",
            "Expected list, got: %s",
            &[nbt_pretty(tag)],
        ))
    };
    let invalid_index = |at: i64| {
        simple(fmt_msg(
            "commands.data.modify.invalid_index",
            "Invalid list index: %s",
            &[at.to_string()],
        ))
    };
    // `CollectionTag.addTag(i, tag)` : les tableaux NBT acceptent tout
    // `NumericTag` (converti) et ignorent les types incompatibles.
    fn insert_array<T>(
        items: &mut Vec<T>,
        index: i32,
        values: &[NbtTag],
        mut convert: impl FnMut(&NbtTag) -> Option<T>,
    ) -> Result<i32, CommandSyntaxException> {
        let mut at = if index < 0 {
            items.len() as i64 + i64::from(index) + 1
        } else {
            i64::from(index)
        };
        let mut inserted = false;
        for value in values {
            let Some(converted) = convert(value) else {
                continue;
            };
            if at < 0 || at > items.len() as i64 {
                return Err(simple(fmt_msg(
                    "commands.data.modify.invalid_index",
                    "Invalid list index: %s",
                    &[at.to_string()],
                )));
            }
            items.insert(at as usize, converted);
            at += 1;
            inserted = true;
        }
        Ok(i32::from(inserted))
    }
    match tag {
        NbtTag::ByteArray(items) => {
            return insert_array(items, index, values, |v| {
                nbt_numeric_i64(v).map(|n| (n as i8) as u8)
            });
        }
        NbtTag::IntArray(items) => {
            return insert_array(items, index, values, |v| nbt_numeric_i64(v).map(|n| n as i32));
        }
        NbtTag::LongArray(items) => {
            return insert_array(items, index, values, nbt_numeric_i64);
        }
        _ => {}
    }
    let (elem_type, items) = match tag {
        NbtTag::List { elem_type, items } => (elem_type, items),
        other => return Err(expected_list(other)),
    };
    let mut at = if index < 0 {
        items.len() as i64 + i64::from(index) + 1
    } else {
        i64::from(index)
    };
    let mut inserted = false;
    for value in values {
        let ty = value.type_id();
        if ty == 0 || (*elem_type != 0 && *elem_type != ty) {
            continue;
        }
        if at < 0 || at > items.len() as i64 {
            return Err(invalid_index(at));
        }
        if *elem_type == 0 {
            *elem_type = ty;
        }
        items.insert(at as usize, value.clone());
        at += 1;
        inserted = true;
    }
    Ok(i32::from(inserted))
}

fn data_storage_get(id: &str) -> NbtTag {
    data_storage()
        .lock()
        .ok()
        .and_then(|s| s.get(id).cloned())
        .unwrap_or(NbtTag::Compound(Vec::new()))
}

fn data_storage_set(id: &str, tag: NbtTag) {
    if let Ok(mut storage) = data_storage().lock() {
        storage.insert(id.to_string(), tag);
    }
}

fn data_modified_message(ctx: &mut Context, id: &str) {
    success(
        ctx,
        fmt_msg(
            "commands.data.storage.modified",
            "Modified storage %s",
            &[id.to_string()],
        ),
    );
}

fn data_modified_block_message(ctx: &mut Context, pos: [i32; 3]) {
    success(
        ctx,
        fmt_msg(
            "commands.data.block.modified",
            "Modified block data of %s, %s, %s",
            &[pos[0].to_string(), pos[1].to_string(), pos[2].to_string()],
        ),
    );
}

/// `/data merge storage <target> <nbt>`.
fn exec_data_merge(_app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = arg_str(ctx, "target").unwrap_or_default();
    let source = parse_snbt_compound(&arg_str(ctx, "nbt").unwrap_or_default())?;
    let mut root = data_storage_get(&id);
    let mut merged = root.clone();
    if !nbt_merge_compound(&mut merged, &source) || merged == root {
        return Err(simple(msg(
            "commands.data.merge.failed",
            "Nothing changed. The specified properties already have these values",
        )));
    }
    root = merged;
    data_storage_set(&id, root);
    data_modified_message(ctx, &id);
    Ok(1)
}

/// `/data merge block <targetPos> <nbt>` : fusion dans le compound complet du
/// block entity puis `BlockDataAccessor.setData`.
fn exec_data_merge_block(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let (view, root) = block_data_access(app, ctx, "targetPos")?;
    let DataView::Block(pos) = view else {
        return Err(simple("Invalid data target"));
    };
    let source = parse_snbt_compound(&arg_str(ctx, "nbt").unwrap_or_default())?;
    let mut merged = root.clone();
    if !nbt_merge_compound(&mut merged, &source) || merged == root {
        return Err(simple(msg(
            "commands.data.merge.failed",
            "Nothing changed. The specified properties already have these values",
        )));
    }
    write_block_nbt(app, pos, &merged)?;
    data_modified_block_message(ctx, pos);
    Ok(1)
}

/// `/data remove storage <target> <path>`.
fn exec_data_remove(_app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = arg_str(ctx, "target").unwrap_or_default();
    let path = parse_nbt_path(&arg_str(ctx, "path").unwrap_or_default())?;
    let mut root = data_storage_get(&id);
    let removed = nbt_remove_path(&mut root, &path);
    if removed == 0 {
        return Err(simple(msg(
            "commands.data.merge.failed",
            "Nothing changed. The specified properties already have these values",
        )));
    }
    data_storage_set(&id, root);
    data_modified_message(ctx, &id);
    Ok(removed)
}

/// `/data remove block <targetPos> <path>`.
fn exec_data_remove_block(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let (view, mut root) = block_data_access(app, ctx, "targetPos")?;
    let DataView::Block(pos) = view else {
        return Err(simple("Invalid data target"));
    };
    let path = parse_nbt_path(&arg_str(ctx, "path").unwrap_or_default())?;
    let removed = nbt_remove_path(&mut root, &path);
    if removed == 0 {
        return Err(simple(msg(
            "commands.data.merge.failed",
            "Nothing changed. The specified properties already have these values",
        )));
    }
    write_block_nbt(app, pos, &root)?;
    data_modified_block_message(ctx, pos);
    Ok(removed)
}

/// `/data merge entity <target> <nbt>` : fusion dans le NBT complet du mob puis
/// `EntityDataAccessor.setData`.
fn exec_data_merge_entity(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = arg_entity(ctx, "target").unwrap_or_default();
    let (_, root) = data_entity_access(app, ctx, &target)?;
    let source = parse_snbt_compound(&arg_str(ctx, "nbt").unwrap_or_default())?;
    let mut merged = root.clone();
    if !nbt_merge_compound(&mut merged, &source) || merged == root {
        return Err(simple(msg(
            "commands.data.merge.failed",
            "Nothing changed. The specified properties already have these values",
        )));
    }
    let name = write_entity_nbt(app, ctx, &target, &merged)?;
    data_modified_entity_message(ctx, &name);
    Ok(1)
}

/// `/data remove entity <target> <path>`.
fn exec_data_remove_entity(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = arg_entity(ctx, "target").unwrap_or_default();
    let (_, mut root) = data_entity_access(app, ctx, &target)?;
    let path = parse_nbt_path(&arg_str(ctx, "path").unwrap_or_default())?;
    let removed = nbt_remove_path(&mut root, &path);
    if removed == 0 {
        return Err(simple(msg(
            "commands.data.merge.failed",
            "Nothing changed. The specified properties already have these values",
        )));
    }
    let name = write_entity_nbt(app, ctx, &target, &root)?;
    data_modified_entity_message(ctx, &name);
    Ok(removed)
}

/// `EntityDataAccessor.setData` : toute écriture sur un joueur est refusée.
fn exec_data_entity_invalid(_app: &mut App, _ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    Err(simple(msg(
        "commands.data.entity.invalid",
        "Unable to modify player data",
    )))
}

#[derive(Clone, Copy)]
enum DataModifyOp {
    Set,
    Merge,
    Append,
    Prepend,
    Insert(i32),
}

fn apply_data_modify(
    root: &mut NbtTag,
    path: &[NbtSeg],
    values: &[NbtTag],
    op: DataModifyOp,
) -> Result<i32, CommandSyntaxException> {
    let too_deep = || {
        nbt_error(
            "arguments.nbtpath.too_deep",
            "Resulting NBT too deeply nested",
        )
    };
    match op {
        DataModifyOp::Set => match values.last() {
            Some(value) => {
                if nbt_too_deep(value, path.len()) {
                    return Err(too_deep());
                }
                Ok(nbt_set_path(root, path, value))
            }
            None => Ok(0),
        },
        DataModifyOp::Merge => {
            // `merge` : chaque source doit être un compound ; chaque cible
            // créée si besoin (`getOrCreate`, compound par défaut) fusionne le
            // compound combiné, et chaque cible modifiée compte pour 1.
            let mut combined = NbtTag::Compound(Vec::new());
            for value in values {
                if nbt_too_deep(value, 0) {
                    return Err(too_deep());
                }
                if !matches!(value, NbtTag::Compound(_)) {
                    return Err(simple(fmt_msg(
                        "commands.data.modify.expected_object",
                        "Expected object, got: %s",
                        &[nbt_pretty(value)],
                    )));
                }
                nbt_merge_compound(&mut combined, value);
            }
            let empty = NbtTag::Compound(Vec::new());
            let mut op = |target: &mut NbtTag| -> Result<i32, CommandSyntaxException> {
                if !matches!(target, NbtTag::Compound(_)) {
                    return Err(simple(fmt_msg(
                        "commands.data.modify.expected_object",
                        "Expected object, got: %s",
                        &[nbt_pretty(target)],
                    )));
                }
                let before = target.clone();
                nbt_merge_compound(target, &combined);
                Ok(i32::from(before != *target))
            };
            nbt_path_get_or_create_apply(root, path, &empty, &mut op)
        }
        DataModifyOp::Append | DataModifyOp::Prepend | DataModifyOp::Insert(_) => {
            for value in values {
                if nbt_too_deep(value, path.len()) {
                    return Err(too_deep());
                }
            }
            let index = match op {
                DataModifyOp::Append => -1,
                DataModifyOp::Prepend => 0,
                DataModifyOp::Insert(index) => index,
                _ => unreachable!(),
            };
            let empty = NbtTag::List {
                elem_type: 0,
                items: Vec::new(),
            };
            let mut op = |target: &mut NbtTag| nbt_list_insert(target, index, values);
            nbt_path_get_or_create_apply(root, path, &empty, &mut op)
        }
    }
}

fn data_modify(
    app: &mut App,
    ctx: &mut Context,
    op: DataModifyOp,
) -> Result<i32, CommandSyntaxException> {
    let path = parse_nbt_path(&arg_str(ctx, "targetPath").unwrap_or_default())?;
    let value = parse_snbt(&arg_str(ctx, "value").unwrap_or_default())?;
    data_modify_values(app, ctx, op, &path, &[value])
}

/// `DataCommands.manipulateData` : modifie le compound cible par l'opération
/// choisie puis `setData` / message `getModifiedSuccess`.
fn data_modify_values(
    app: &mut App,
    ctx: &mut Context,
    op: DataModifyOp,
    path: &[NbtSeg],
    values: &[NbtTag],
) -> Result<i32, CommandSyntaxException> {
    let Some(kind) = data_kind_of(ctx) else {
        return Err(simple("Invalid data target"));
    };
    if kind == DataTargetKind::Entity {
        let target = arg_entity(ctx, "target").unwrap_or_default();
        let (_, mut root) = data_entity_access(app, ctx, &target)?;
        let changed = apply_data_modify(&mut root, path, values, op)?;
        if changed == 0 {
            return Err(simple(msg(
                "commands.data.merge.failed",
                "Nothing changed. The specified properties already have these values",
            )));
        }
        let name = write_entity_nbt(app, ctx, &target, &root)?;
        data_modified_entity_message(ctx, &name);
        return Ok(changed);
    }
    if kind == DataTargetKind::Block {
        let (view, mut root) = block_data_access(app, ctx, "targetPos")?;
        let DataView::Block(pos) = view else {
            return Err(simple("Invalid data target"));
        };
        let changed = apply_data_modify(&mut root, path, values, op)?;
        if changed == 0 {
            return Err(simple(msg(
                "commands.data.merge.failed",
                "Nothing changed. The specified properties already have these values",
            )));
        }
        write_block_nbt(app, pos, &root)?;
        data_modified_block_message(ctx, pos);
        return Ok(changed);
    }
    let id = arg_str(ctx, "target").unwrap_or_default();
    let mut root = data_storage_get(&id);
    let changed = apply_data_modify(&mut root, path, values, op)?;
    if changed == 0 {
        return Err(simple(msg(
            "commands.data.merge.failed",
            "Nothing changed. The specified properties already have these values",
        )));
    }
    data_storage_set(&id, root);
    data_modified_message(ctx, &id);
    Ok(changed)
}

/// Opération `set|merge|append|prepend|insert` lue dans le chemin de nœuds
/// parcouru par `/data modify …` (pour les branches `from`/`string`).
fn data_modify_op_of(ctx: &Context) -> Option<DataModifyOp> {
    let idx = ctx.path.iter().position(|p| p == "modify")?;
    ctx.path[idx + 1..].iter().find_map(|p| match p.as_str() {
        "set" => Some(DataModifyOp::Set),
        "merge" => Some(DataModifyOp::Merge),
        "append" => Some(DataModifyOp::Append),
        "prepend" => Some(DataModifyOp::Prepend),
        "insert" => Some(DataModifyOp::Insert(ctx.int("index").unwrap_or(0))),
        _ => None,
    })
}

/// Source d'un `/data modify … from|string` : accès au fournisseur source,
/// résolution du `sourcePath` éventuel, puis conversion en chaînes et
/// sous-chaîne UTF-16 pour `string`. La source est lue avant l'accès à la
/// cible (ordre d'évaluation des lambdas Java).
fn data_modify_source_values(
    app: &App,
    ctx: &Context,
) -> Result<Vec<NbtTag>, CommandSyntaxException> {
    let Some(kind) = data_source_kind_of(ctx) else {
        return Err(simple("Invalid data target"));
    };
    let (_, data) = data_access_as(app, ctx, kind, true)?;
    let mut tags: Vec<NbtTag> = match arg_str(ctx, "sourcePath") {
        Some(raw) => {
            let path = parse_nbt_path(&raw)?;
            let resolved = nbt_resolve(&data, &path);
            if resolved.is_empty() {
                return Err(simple(fmt_msg(
                    "arguments.nbtpath.nothing_found",
                    "Found no elements matching %s",
                    &[raw],
                )));
            }
            resolved
        }
        None => vec![data],
    };
    if ctx.path.iter().any(|p| p == "string") {
        let start = ctx.int("start");
        let end = ctx.int("end");
        let mut out = Vec::with_capacity(tags.len());
        for tag in &tags {
            let mut text = nbt_as_text(tag)?;
            if let Some(start) = start {
                text = java_utf16_substring(&text, start, end)?;
            }
            out.push(NbtTag::String(text));
        }
        tags = out;
    }
    Ok(tags)
}

fn exec_data_modify_source(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let Some(op) = data_modify_op_of(ctx) else {
        return Err(simple("Invalid data target"));
    };
    let path = parse_nbt_path(&arg_str(ctx, "targetPath").unwrap_or_default())?;
    let values = data_modify_source_values(app, ctx)?;
    data_modify_values(app, ctx, op, &path, &values)
}

fn exec_data_entity_invalid_dummy() -> Result<i32, CommandSyntaxException> {
    Err(simple(msg(
        "commands.data.entity.invalid",
        "Unable to modify player data",
    )))
}

fn exec_data_modify_set(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    data_modify(app, ctx, DataModifyOp::Set)
}

fn exec_data_modify_merge(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    data_modify(app, ctx, DataModifyOp::Merge)
}

fn exec_data_modify_append(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    data_modify(app, ctx, DataModifyOp::Append)
}

fn exec_data_modify_prepend(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    data_modify(app, ctx, DataModifyOp::Prepend)
}

fn exec_data_modify_insert(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let index = ctx.int("index").unwrap_or(0);
    data_modify(app, ctx, DataModifyOp::Insert(index))
}

/// `ExecuteCommand.storeData` : écrit la valeur NBT d'un `/execute store …
/// block|entity|storage` au chemin demandé (`NbtPathArgument.NbtPath.set`).
///
/// `entity` cible échoue comme `/data modify entity` sur le joueur
/// (`commands.data.entity.invalid`) ; l'exception est avalée par le callback
/// Java (`storeData`), cf. `apply_store`.
pub(super) fn store_nbt_value(
    app: &mut App,
    ctx: &Context,
    target: &DataTargetRef,
    path: &str,
    value: &NbtTag,
) -> Result<(), CommandSyntaxException> {
    let segments = parse_nbt_path(path)?;
    match target {
        DataTargetRef::Block(coords) => {
            let (origin, yaw, pitch) = player_pose(app, ctx)?;
            let p = coords.resolve_block(origin, yaw, pitch);
            // `BlockPosArgument.getLoadedBlockPos`.
            if p[1] < 0 || p[1] >= CHUNK_SIZE_Y as i32 {
                return Err(simple(msg(
                    "argument.pos.outofworld",
                    "That position is out of this world!",
                )));
            }
            if app
                .world
                .lock()
                .map(|w| w.get_chunk(p[0].div_euclid(16), p[2].div_euclid(16)).is_none())
                .unwrap_or(true)
            {
                return Err(simple(msg(
                    "argument.pos.unloaded",
                    "That position is not loaded",
                )));
            }
            let Some(mut root) = block_nbt_at(app, p) else {
                return Err(simple(msg(
                    "commands.data.block.invalid",
                    "The target block is not a block entity",
                )));
            };
            apply_data_modify(&mut root, &segments, &[value.clone()], DataModifyOp::Set)?;
            write_block_nbt(app, p, &root)?;
            Ok(())
        }
        DataTargetRef::Entity(raw) => {
            let (_, mut root) = data_entity_access(app, ctx, raw)?;
            apply_data_modify(&mut root, &segments, &[value.clone()], DataModifyOp::Set)?;
            let _ = write_entity_nbt(app, ctx, raw, &root)?;
            Ok(())
        }
        DataTargetRef::Storage(id) => {
            let mut root = data_storage_get(id);
            apply_data_modify(&mut root, &segments, &[value.clone()], DataModifyOp::Set)?;
            data_storage_set(id, root);
            Ok(())
        }
    }
}

/// Condition `/execute if data` : nombre de valeurs appariées
/// (`NbtPath.countMatching`) — `None` si le chemin est invalide.
pub fn nbt_condition_count(
    app: &App,
    ctx: &Context,
    target: &DataTargetRef,
    path: &str,
) -> Option<i32> {
    let (root, _view) = match target {
        DataTargetRef::Block(coords) => {
            let origin = ctx.source_position();
            let (yaw, pitch) = ctx.source_rotation();
            let p = coords.resolve_block(origin, yaw, pitch);
            match block_nbt_at(app, p) {
                Some(tag) => (tag, DataView::Block(p)),
                None => return Some(0),
            }
        }
        DataTargetRef::Entity(raw) => {
            let Ok((_, tag)) = data_entity_access(app, ctx, raw) else {
                return Some(0);
            };
            (tag, DataView::Entity(raw.clone()))
        }
        DataTargetRef::Storage(id) => {
            let tag = data_storage()
                .lock()
                .ok()
                .and_then(|s| s.get(id).cloned())
                .unwrap_or(NbtTag::Compound(Vec::new()));
            (tag, DataView::Storage(id.clone()))
        }
    };
    let segments = parse_nbt_path(path).ok()?;
    Some(nbt_resolve(&root, &segments).len() as i32)
}

/// Condition `/execute if data` : nombre de valeurs appariées > 0.
pub fn nbt_condition_holds(
    app: &App,
    ctx: &Context,
    target: &DataTargetRef,
    path: &str,
) -> bool {
    nbt_condition_count(app, ctx, target, path).unwrap_or(0) > 0
}

/// `/execute if score` : nom de cible scoreboard (partagé avec `/scoreboard`).
pub fn scoreboard_target_pub(app: &App, raw: &str) -> String {
    scoreboard_target(app, raw)
}

fn exec_gamemode(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let mode = ctx
        .gamemode("gamemode")
        .ok_or_else(|| simple("Missing gamemode"))?;
    apply_gamemode(app, ctx, mode, None)
}

fn exec_gamemode_target(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let target = ctx.word("target").unwrap_or("").to_string();
    if !is_self(app, ctx, &target) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let mode = ctx
        .gamemode("gamemode")
        .ok_or_else(|| simple("Missing gamemode"))?;
    let name = app.player_name.clone();
    apply_gamemode(app, ctx, mode, Some(&name))
}

fn apply_gamemode(
    app: &mut App,
    ctx: &mut Context,
    mode: GameMode,
    target: Option<&str>,
) -> Result<i32, CommandSyntaxException> {
    // `ServerPlayer.setGameMode` renvoie faux si le mode est inchangé :
    // aucune exécution, aucun message (`setMode` ne compte que les vrais
    // changements).
    if app.game_mode == mode {
        return Ok(0);
    }
    // **Application immédiate** (`ServerPlayer.setGameMode`) : le vol est coupé
    // en quittant le créatif/spectateur (permanent en spectateur), l'inventaire
    // est conservé, et les comportements (casse/pose/interaction/collision)
    // suivent les helpers de `GameMode`.
    app.set_game_mode(mode);
    let message = match target {
        None => fmt_msg(
            "commands.gamemode.success.self",
            "Set own game mode to %s",
            &[mode.display()],
        ),
        Some(name) => fmt_msg(
            "commands.gamemode.success.other",
            "Set %s's game mode to %s",
            &[name.to_string(), mode.display()],
        ),
    };
    success(ctx, message);
    Ok(1)
}

/// `TeleportCommand.formatDouble` : `String.format(Locale.ROOT, "%f", v)`
/// (six décimales).
fn format_double(v: f64) -> String {
    format!("{:.6}", v)
}

fn check_teleport_bounds(p: [f64; 3]) -> Result<(), CommandSyntaxException> {
    let block = (
        p[0].floor() as i64,
        p[1].floor() as i64,
        p[2].floor() as i64,
    );
    // `Level.isInSpawnableBounds`.
    if block.1 < -20_000_000
        || block.1 >= 20_000_000
        || block.0 < -30_000_000
        || block.0 >= 30_000_000
        || block.2 < -30_000_000
        || block.2 >= 30_000_000
    {
        return Err(simple(msg(
            "commands.teleport.invalidPosition",
            "Invalid position for teleport",
        )));
    }
    Ok(())
}

/// `Mth.wrapDegrees` : ramène un angle dans ]-180, 180].
fn wrap_degrees(v: f32) -> f32 {
    let mut f = v % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

/// `TeleportCommand.performTeleport` : pose l'entité aux coordonnées données
/// (bornes `Level.isInSpawnableBounds`, rotation `Mth.wrapDegrees` quand elle
/// est fournie), puis — sauf en vol plané — conserve la vélocité horizontale
/// (`getDeltaMovement().multiply(1, 0, 1)`) et pose `setOnGround(true)`.
fn teleport_player(
    app: &mut App,
    p: [f64; 3],
    rotation: Option<(f32, f32)>,
) -> Result<(), CommandSyntaxException> {
    check_teleport_bounds(p)?;
    if let Some(player) = app.player.as_mut() {
        player.position = Point3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        player.prev_position = player.position;
        if let Some((yaw, pitch)) = rotation {
            // `Entity.teleportTo(..., yRot, xRot)` + `setRot`.
            let yaw = wrap_degrees(yaw);
            let pitch = wrap_degrees(pitch);
            player.camera.yaw = yaw;
            player.camera.pitch = pitch;
            player.prev_yaw = yaw;
            player.prev_pitch = pitch;
            player.body_yaw = yaw;
            player.prev_body_yaw = yaw;
        }
        if !player.fall_flying {
            player.velocity.y = 0.0;
            player.on_ground = true;
        }
    }
    Ok(())
}

/// `Entity.lookAt(Anchor, Vec3)` : oriente le joueur vers `to`.
///
/// Formules Java exactes (`Entity.lookAt`) :
/// `xRot = wrapDegrees(-atan2(dy, √(dx²+dz²)))`,
/// `yRot = wrapDegrees(atan2(dz, dx) - 90)` — le décalage −90° est absorbé par
/// la convention moteur (yaw = yaw Java + 90, cf. `java_entity`).
fn look_at(app: &mut App, from: [f64; 3], to: [f64; 3]) {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let horizontal = (d[0] * d[0] + d[2] * d[2]).sqrt();
    let pitch = wrap_degrees(-(d[1].atan2(horizontal).to_degrees() as f32));
    let yaw = wrap_degrees(d[2].atan2(d[0]).to_degrees() as f32);
    if let Some(p) = app.player.as_mut() {
        p.camera.yaw = yaw;
        p.camera.pitch = pitch;
        p.prev_yaw = yaw;
        p.prev_pitch = pitch;
        p.body_yaw = yaw;
        p.prev_body_yaw = yaw;
    }
}

/// Origine du `LookAt` : `source.getAnchor().apply(entity)` — l'ancre du
/// joueur **téléporté** (pieds, ou yeux selon `anchored <eyes>`).
fn look_origin(app: &App, ctx: &Context) -> Option<[f64; 3]> {
    let p = app.player.as_ref()?;
    let eyes = ctx.source.as_ref().map(|s| s.eyes).unwrap_or(false);
    let base = [p.position.x as f64, p.position.y as f64, p.position.z as f64];
    Some(if eyes {
        // `Player.getEyeHeight()` = 1.62.
        [base[0], base[1] + 1.62, base[2]]
    } else {
        base
    })
}

fn exec_tp(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let coords = *ctx
        .pos("location")
        .ok_or_else(|| simple("Missing position"))?;
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let p = coords.resolve(origin, yaw, pitch);
    // Sans `<rotation>` : `RelativeMovement.X_ROT/Y_ROT` (rotation conservée).
    teleport_player(app, p, None)?;
    let name = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.teleport.success.location.single",
            "Teleported %s to %s, %s, %s",
            &[
                name,
                format_double(p[0]),
                format_double(p[1]),
                format_double(p[2]),
            ],
        ),
    );
    Ok(1)
}

fn exec_tp_target(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let target = ctx.word("targets").unwrap_or("").to_string();
    if !is_self(app, ctx, &target) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let coords = *ctx
        .pos("location")
        .ok_or_else(|| simple("Missing position"))?;
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let p = coords.resolve(origin, yaw, pitch);
    teleport_player(app, p, None)?;
    let name = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.teleport.success.location.single",
            "Teleported %s to %s, %s, %s",
            &[
                name,
                format_double(p[0]),
                format_double(p[1]),
                format_double(p[2]),
            ],
        ),
    );
    Ok(1)
}

fn resolve_tp_rotation(
    app: &mut App,
    ctx: &Context,
    yaw: crate::command::parser::Coord,
    pitch: crate::command::parser::Coord,
) -> Result<(f32, f32), CommandSyntaxException> {
    let (_, cy, cp) = player_pose(app, ctx)?;
    Ok((
        if yaw.is_relative() {
            (cy as f64 + yaw.value()) as f32
        } else {
            yaw.value() as f32
        },
        if pitch.is_relative() {
            (cp as f64 + pitch.value()) as f32
        } else {
            pitch.value() as f32
        },
    ))
}

fn teleport_success(
    ctx: &mut Context,
    app: &App,
    p: [f64; 3],
) {
    let name = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.teleport.success.location.single",
            "Teleported %s to %s, %s, %s",
            &[
                name,
                format_double(p[0]),
                format_double(p[1]),
                format_double(p[2]),
            ],
        ),
    );
}

fn exec_tp_rotation(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let target = ctx.word("targets").unwrap_or("").to_string();
    if !is_self(app, ctx, &target) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let coords = *ctx
        .pos("location")
        .ok_or_else(|| simple("Missing position"))?;
    let Some((yaw_c, pitch_c)) = ctx.rotation("rotation") else {
        return Err(simple("Missing rotation"));
    };
    let (origin, cy, cp) = player_pose(app, ctx)?;
    let p = coords.resolve(origin, cy, cp);
    let (yaw, pitch) = resolve_tp_rotation(app, ctx, yaw_c, pitch_c)?;
    // `performTeleport(..., vec2.y, vec2.x, …)` : rotation appliquée puis
    // normalisée par `Mth.wrapDegrees`.
    teleport_player(app, p, Some((yaw, pitch)))?;
    teleport_success(ctx, app, p);
    Ok(1)
}

fn exec_tp_facing_location(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = ctx.word("targets").unwrap_or("").to_string();
    if !is_self(app, ctx, &target) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let coords = *ctx
        .pos("location")
        .ok_or_else(|| simple("Missing position"))?;
    let look = *ctx
        .pos("facingLocation")
        .ok_or_else(|| simple("Missing position"))?;
    let (origin, cy, cp) = player_pose(app, ctx)?;
    let p = coords.resolve(origin, cy, cp);
    let face = look.resolve(origin, cy, cp);
    teleport_player(app, p, None)?;
    // `LookAt(Vec3).perform` : `Entity.lookAt(source.getAnchor(), position)`.
    if let Some(from) = look_origin(app, ctx) {
        look_at(app, from, face);
    }
    teleport_success(ctx, app, p);
    Ok(1)
}

/// `/tp <targets> <location> facing entity <facingEntity> [feet|eyes]`
/// (`TeleportCommand.LookAt(Entity, Anchor)`) : l'ancre de visée vaut `feet`
/// quand `facingAnchor` est absent.
fn exec_tp_facing_entity(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let target = ctx.word("targets").unwrap_or("").to_string();
    if !is_self(app, ctx, &target) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let facing = ctx.word("facingEntity").unwrap_or("").to_string();
    if !is_self(app, ctx, &facing) {
        return Err(simple(msg(
            "argument.entity.notfound.entity",
            "No entity was found",
        )));
    }
    let coords = *ctx
        .pos("location")
        .ok_or_else(|| simple("Missing position"))?;
    let anchor = ctx.word("facingAnchor").unwrap_or("feet");
    let (origin, cy, cp) = player_pose(app, ctx)?;
    let p = coords.resolve(origin, cy, cp);
    teleport_player(app, p, None)?;
    // `EntityAnchorArgument.Anchor.apply(entity)` : pieds ou yeux de la cible.
    let to = app.player.as_ref().map(|pl| {
        let base = [pl.position.x as f64, pl.position.y as f64, pl.position.z as f64];
        if anchor == "eyes" {
            [base[0], base[1] + 1.62, base[2]]
        } else {
            base
        }
    });
    if let (Some(from), Some(to)) = (look_origin(app, ctx), to) {
        look_at(app, from, to);
    }
    teleport_success(ctx, app, p);
    Ok(1)
}

/// `/tp <targets> <destination>` : téléporte les cibles sur une entité
/// (`TeleportCommand.teleportToEntity`) — seul le joueur local existe.
fn exec_tp_target_destination(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = ctx.word("targets").unwrap_or("").to_string();
    if !is_self(app, ctx, &target) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    exec_tp_destination(app, ctx)
}

fn exec_tp_destination(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let destination = ctx.word("destination").unwrap_or("").to_string();
    // Seule entité du moteur : le joueur local. Vanilla accepte toute entité
    // (`EntityArgument.entity`) ; un nom inconnu échoue à la résolution.
    if !is_self(app, ctx, &destination) {
        return Err(simple(msg(
            "argument.entity.notfound.entity",
            "No entity was found",
        )));
    }
    // Se téléporter sur soi-même est un no-op positionnel mais reste un succès
    // Vanilla (mêmes coordonnées, message `success.entity.single`).
    let name = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.teleport.success.entity.single",
            "Teleported %s to %s",
            &[name.clone(), name],
        ),
    );
    Ok(1)
}

fn exec_give(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    // `GiveCommand` : `give <targets> <item> [count]` — seule source de
    // commande du moteur : le joueur local.
    let target = ctx.word("targets").unwrap_or("").to_string();
    if !is_self(app, ctx, &target) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let name = ctx.item("item").unwrap_or("").to_string();
    let count = ctx.int("count").unwrap_or(1).max(1) as u32;
    // Résolution Vanilla : item du registre `items.json` ; bloc homonyme →
    // pile **posable**, sinon pile d'**item pur** (même politique que
    // `CraftResult::to_stack`) — plus de « bloc visuel » (coal → coal_block).
    let Some(item_id) = crate::minecraft_data::item_id_by_name(&name) else {
        return Err(simple(fmt_msg(
            "argument.item.id.invalid",
            "Unknown item '%s'",
            &[name.clone()],
        )));
    };
    let (id, is_item) = match crate::minecraft_data::id_by_name(&name) {
        Some(block) if block != 0 => (block, false),
        _ => (item_id as u16, true),
    };
    let make = |n: u8| {
        if is_item {
            crate::inventory::ItemStack::new_item(id, n)
        } else {
            crate::inventory::ItemStack::new(id, n)
        }
    };
    let max = make(1).max_stack().max(1) as u32;
    let block_id = crate::app::item_render_block(&name);
    let display = item_display_name(&name, block_id);
    // `MAX_ALLOWED_ITEMSTACKS = 100` : `i = maxStackSize * 100`, au-delà
    // `commands.give.failed.toomanyitems`.
    let limit = max.saturating_mul(100);
    if count > limit {
        return Err(simple(fmt_msg(
            "commands.give.failed.toomanyitems",
            "Can't give more than %s of %s",
            &[limit.to_string(), display],
        )));
    }
    let mut remaining = count;
    let mut added = 0u32;
    while remaining > 0 {
        let n = remaining.min(max) as u8;
        let rem = app.inventory.add_stack_remainder(make(n));
        added += n as u32 - rem.count as u32;
        if !rem.is_empty() {
            // Inventaire plein : Vanilla **droppe au sol** (`GiveCommand`).
            if let Some(player) = &app.player {
                let (bx, by, bz) = (
                    player.position.x.floor() as i32,
                    player.position.y.floor() as i32,
                    player.position.z.floor() as i32,
                );
                let mut drop = crate::entity::ItemEntity::spawn_item(
                    item_id as u16,
                    block_id,
                    rem.count as u32,
                    bx,
                    by,
                    bz,
                    &mut app.rng,
                );
                // `GiveCommand` : `setNoPickUpDelay()` + `setTarget(player
                // .getUUID())` sur la pile lâchée au sol.
                drop.pickup_delay = 0;
                drop.target = Some(app.ender_player_uuid());
                app.items.push(drop);
            }
            break;
        }
        remaining -= n as u32;
    }
    // Le livre de recettes se débloque en obtenant un ingrédient
    // (`ServerRecipeBook` : un item obtenu débloque ses recettes).
    if added > 0 {
        app.recipe_book_note_gained(make(1));
    }
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.give.success.single",
            "Gave %s %s to %s",
            &[count.to_string(), display, player],
        ),
    );
    // Vanilla renvoie le nombre de cibles (`targets.size()`), pas le nombre
    // de piles ajoutées.
    Ok(1)
}

fn exec_summon_entity(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("entity").unwrap_or("").to_string();
    let path = name.strip_prefix("minecraft:").unwrap_or(&name);
    if path == "item" {
        // Extension : `/summon item <item> [count] [pos]`.
        return Err(simple(
            "Expected item (syntax: /summon item <item> [count] [pos])",
        ));
    }
    // Mobs vivants (P5a) : `minecraft:zombie`, `cow`… (cf. `MobKind::from_name`).
    // L'armor stand (`ArmorStand`, hors `MobKind`) est accepté comme entité
    // décorative (`ArmorStandItem`/`EntityType.ARMOR_STAND`).
    let is_armor_stand = crate::entity::registry::is_armor_stand(path);
    let kind_opt = MobKind::from_name(path);
    if !is_armor_stand && kind_opt.is_none() {
        return Err(simple(msg(
            "commands.summon.failed",
            "Unable to summon entity",
        )));
    }
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let pos = match ctx.pos("pos") {
        Some(c) => c.resolve(origin, yaw, pitch),
        None => origin,
    };
    let position = Vector3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32);
    // `Level.isInSpawnableBounds` (SummonCommand.INVALID_POSITION).
    let (bx, by, bz) = (
        pos[0].floor() as i64,
        pos[1].floor() as i64,
        pos[2].floor() as i64,
    );
    if by < -20_000_000
        || by >= 20_000_000
        || bx < -30_000_000
        || bx >= 30_000_000
        || bz < -30_000_000
        || bz >= 30_000_000
    {
        return Err(simple(msg(
            "commands.summon.invalidPosition",
            "Invalid position for summon",
        )));
    }
    if is_armor_stand {
        // `SummonCommand.createEntity` : compound `{id}` + NBT éventuel chargé
        // via `Entity.load` (les champs `Pos` de la commande priment sur `Pos`
        // du NBT, `Rotation`/`Motion`/équipement/`Pose` sont lus par
        // `armor_stand_from_java`) ; UUID aléatoire v4 si absent.
        let raw_nbt = match ctx.word("nbt").map(str::to_string) {
            Some(raw) => parse_snbt_compound(&raw)?,
            None => NbtTag::Compound(vec![]),
        };
        let uuid = match raw_nbt.get("UUID") {
            Some(NbtTag::IntArray(values)) if values.len() == 4 => {
                [values[0], values[1], values[2], values[3]]
            }
            _ => crate::entity::new_java_uuid(&mut app.rng),
        };
        let health = raw_nbt.get("Health").and_then(|t| match t {
            NbtTag::Float(v) => Some(*v),
            NbtTag::Double(v) => Some(*v as f32),
            _ => None,
        });
        let java_entity = crate::world::java::JavaEntity {
            id: "minecraft:armor_stand".to_string(),
            pos: cgmath::Point3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32),
            health,
            item: None,
            item_meta: None,
            uuid: Some(uuid),
            raw: raw_nbt,
        };
        let Some(stand) =
            crate::world::java_entity::armor_stand_from_java(&java_entity)
        else {
            return Err(simple(msg(
                "commands.summon.failed",
                "Unable to summon entity",
            )));
        };
        app.worlds.armor_stands.push(stand);
        success(
            ctx,
            fmt_msg("commands.summon.success", "Summoned new %s", &["Armor Stand".to_string()]),
        );
        return Ok(1);
    }
    let Some(kind) = kind_opt else {
        return Err(simple(msg(
            "commands.summon.failed",
            "Unable to summon entity",
        )));
    };
    let mut mob = Mob::new(kind, position, &mut app.rng);
    // `SingleCommand` / `SummonCommand.createEntity` : `CompoundTag` du
    // summon chargé via `Entity.load` puis `moveTo` (Pos/Rotation de la
    // commande priment sur Pos, Rotation du NBT reste lue avant `moveTo`).
    if let Some(raw_nbt) = ctx.word("nbt").map(str::to_string) {
        let tag = parse_snbt_compound(&raw_nbt)?;
        crate::world::java_entity::apply_variant_nbt(&tag, &mut mob);
        if let Some(health) = tag.get("Health").and_then(|t| match t {
            NbtTag::Float(v) => Some(*v),
            NbtTag::Double(v) => Some(*v as f32),
            _ => None,
        }) {
            mob.health = health.min(mob.max_health()).max(0.0);
        }
        if let Some(rotation) = tag.get("Rotation").and_then(|t| t.as_list()) {
            let axis = |i: usize| match rotation.get(i) {
                Some(NbtTag::Float(v)) => Some(*v),
                Some(NbtTag::Double(v)) => Some(*v as f32),
                _ => None,
            };
            if let (Some(java_yaw), Some(pitch)) = (axis(0), axis(1)) {
                let engine_yaw = crate::world::java_entity::java_yaw_to_engine(java_yaw);
                mob.yaw = engine_yaw;
                mob.prev_yaw = engine_yaw;
                mob.head_yaw = engine_yaw;
                mob.prev_head_yaw = engine_yaw;
                mob.head_pitch = pitch;
                mob.prev_head_pitch = pitch;
            }
        }
        if let Some(motion) = tag.get("Motion").and_then(|t| t.as_list()) {
            let axis = |i: usize| match motion.get(i) {
                Some(NbtTag::Double(v)) => Some(*v as f32),
                Some(NbtTag::Float(v)) => Some(*v),
                _ => None,
            };
            if let (Some(x), Some(y), Some(z)) = (axis(0), axis(1), axis(2)) {
                mob.velocity = Vector3::new(x, y, z);
            }
        }
    }
    app.mobs.push(mob);
    success(
        ctx,
        fmt_msg(
            "commands.summon.success",
            "Summoned new %s",
            &[kind.display_name()],
        ),
    );
    Ok(1)
}

fn exec_summon_item(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let name = ctx.item("item").unwrap_or("").to_string();
    let count = ctx.int("count").unwrap_or(1).max(1) as u32;
    let block_id = crate::app::item_render_block(&name);
    if block_id == 0 {
        return Err(simple(format!("Unknown item '{}'", name)));
    }
    let item_id = crate::minecraft_data::item_id_by_name(&name)
        .and_then(|i| u16::try_from(i).ok())
        .unwrap_or(block_id);
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let pos = match ctx.pos("pos") {
        Some(c) => c.resolve(origin, yaw, pitch),
        None => origin,
    };
    let (bx, by, bz) = (
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    );
    let entity =
        crate::entity::ItemEntity::spawn_item(item_id, block_id, count, bx, by, bz, &mut app.rng);
    app.items.push(entity);
    let display = item_display_name(&name, block_id);
    success(
        ctx,
        fmt_msg("commands.summon.success", "Summoned new %s", &[display]),
    );
    Ok(1)
}

fn exec_time_set(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let ticks = match ctx.last_node_name.as_str() {
        "day" => 1000,
        "noon" => 6000,
        "night" => 13000,
        "midnight" => 18000,
        _ => ctx.time("time").ok_or_else(|| simple("Missing time"))?,
    };
    app.world_time = ticks as i64;
    success(
        ctx,
        fmt_msg(
            "commands.time.set",
            "Set the time to %s",
            &[ticks.to_string()],
        ),
    );
    Ok(ticks.rem_euclid(24000))
}

fn exec_time_add(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let ticks = ctx.time("time").ok_or_else(|| simple("Missing time"))?;
    app.world_time += ticks as i64;
    let day = app.world_time.rem_euclid(24000) as i32;
    success(
        ctx,
        fmt_msg(
            "commands.time.set",
            "Set the time to %s",
            &[day.to_string()],
        ),
    );
    Ok(day)
}

/// `TimeCommand.queryTime` : `daytime` (`getDayTime() % 24000`), `gametime`
/// (`getGameTime() % Integer.MAX_VALUE`), `day` (`getDayTime() / 24000`).
/// Le moteur ne suit qu'une horloge `world_time` (jour + ticks) : elle sert
/// aux trois requêtes.
fn exec_time_query(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let value = match ctx.last_node_name.as_str() {
        "daytime" => app.world_time.rem_euclid(24000) as i32,
        "gametime" => (app.world_time % i32::MAX as i64) as i32,
        "day" => (app.world_time.div_euclid(24000) % i32::MAX as i64) as i32,
        _ => app.world_time.rem_euclid(24000) as i32,
    };
    success(
        ctx,
        fmt_msg(
            "commands.time.query",
            "The time is %s",
            &[value.to_string()],
        ),
    );
    Ok(value)
}

fn exec_weather(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let weather = ctx
        .weather("weather")
        .ok_or_else(|| simple("Missing weather"))?;
    let duration = ctx.time("duration").unwrap_or(-1) as i64;
    // `WeatherCommand.getDuration` : `duration == -1` échantillonne
    // `IntProvider` (`ServerLevel.RAIN_DELAY` / `RAIN_DURATION` /
    // `THUNDER_DURATION`, `UniformInt` inclusif).
    let stored = if duration == -1 {
        let (min, max) = match weather {
            Weather::Clear => (12_000, 180_000),
            Weather::Rain => (12_000, 24_000),
            Weather::Thunder => (3_600, 15_600),
        };
        let span = (max - min + 1) as u32;
        (app.next_rng() % span) as i64 + min
    } else {
        duration
    };
    app.weather_time = stored;
    app.weather = weather.id();
    let (key, fallback) = match weather {
        Weather::Clear => ("commands.weather.set.clear", "Set the weather to clear"),
        Weather::Rain => ("commands.weather.set.rain", "Set the weather to rain"),
        Weather::Thunder => (
            "commands.weather.set.thunder",
            "Set the weather to rain & thunder",
        ),
    };
    success(ctx, msg(key, fallback));
    Ok(duration as i32)
}

// ── /worldborder (WorldBorderCommand) ───────────────────────────────────────

/// `String.format(Locale.ROOT, "%.2f", v)`.
fn fmt2(v: f64) -> String {
    format!("{:.2}", v)
}

/// `Mth.floor(d0 + 0.5)` pour le compteur de `/worldborder get`.
fn floor_half(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

fn exec_worldborder_get(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    // `getSize` lit l'instant mural (`Util.getMillis`).
    let size = app
        .world_border
        .size(crate::world::world_border::now_ms());
    success(
        ctx,
        fmt_msg(
            "commands.worldborder.get",
            "The world border is currently %s block(s) wide",
            &[format!("{:.0}", size)],
        ),
    );
    Ok(floor_half(size))
}

fn exec_worldborder_center(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let coords = *ctx
        .pos("pos")
        .ok_or_else(|| simple("Missing position"))?;
    let (origin, _, _) = player_pose(app, ctx)?;
    let p = coords.resolve(origin, 0.0, 0.0);
    let (x, z) = (p[0], p[2]);
    if app.world_border.center_x() == x && app.world_border.center_z() == z {
        return Err(simple(msg(
            "commands.worldborder.center.failed",
            "Nothing changed. The world border is already centered there",
        )));
    }
    if x.abs() > crate::world::world_border::MAX_CENTER_COORDINATE
        || z.abs() > crate::world::world_border::MAX_CENTER_COORDINATE
    {
        return Err(simple(fmt_msg(
            "commands.worldborder.set.failed.far",
            "World border cannot be further out than %s blocks",
            &[format!("{:.1}", crate::world::world_border::MAX_CENTER_COORDINATE)],
        )));
    }
    app.world_border.set_center(x, z);
    success(
        ctx,
        fmt_msg(
            "commands.worldborder.center.success",
            "Set the center of the world border to %s, %s",
            &[fmt2(x), fmt2(z)],
        ),
    );
    Ok(0)
}

/// `WorldBorderCommand.setSize` partagé par `add` et `set`.
fn worldborder_set_size(
    app: &mut App,
    ctx: &mut Context,
    new_size: f64,
    duration_ms: u64,
) -> Result<i32, CommandSyntaxException> {
    let now = crate::world::world_border::now_ms();
    let old = app.world_border.size(now);
    if old == new_size {
        return Err(simple(msg(
            "commands.worldborder.set.failed.nochange",
            "Nothing changed. The world border is already that size",
        )));
    }
    if new_size < 1.0 {
        return Err(simple(msg(
            "commands.worldborder.set.failed.small",
            "World border cannot be smaller than 1 block wide",
        )));
    }
    if new_size > crate::world::world_border::MAX_SIZE {
        return Err(simple(fmt_msg(
            "commands.worldborder.set.failed.big",
            "World border cannot be bigger than %s blocks wide",
            &[format!("{:.1}", crate::world::world_border::MAX_SIZE)],
        )));
    }
    if duration_ms > 0 {
        app.world_border.lerp_size_between(old, new_size, duration_ms, now);
        let seconds = (duration_ms / 1000).to_string();
        let (key, fallback) = if new_size > old {
            (
                "commands.worldborder.set.grow",
                "Growing the world border to %s blocks wide over %s seconds",
            )
        } else {
            (
                "commands.worldborder.set.shrink",
                "Shrinking the world border to %s block(s) wide over %s second(s)",
            )
        };
        success(ctx, fmt_msg(key, fallback, &[format!("{:.1}", new_size), seconds]));
    } else {
        app.world_border.set_size(new_size);
        success(
            ctx,
            fmt_msg(
                "commands.worldborder.set.immediate",
                "Set the world border to %s block(s) wide",
                &[format!("{:.1}", new_size)],
            ),
        );
    }
    Ok((new_size - old) as i32)
}

fn exec_worldborder_set(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let distance = ctx
        .double("distance")
        .ok_or_else(|| simple("Missing distance"))?;
    let duration_ms = ctx.int("time").unwrap_or(0).max(0) as u64 * 1000;
    worldborder_set_size(app, ctx, distance, duration_ms)
}

fn exec_worldborder_add(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let distance = ctx
        .double("distance")
        .ok_or_else(|| simple("Missing distance"))?;
    let now = crate::world::world_border::now_ms();
    let size = app.world_border.size(now);
    // `add <distance> [time]` : la durée s'ajoute au temps d'interpolation
    // restant (`getLerpRemainingTime() + time * 1000`).
    let duration_ms = match ctx.int("time") {
        Some(time) => {
            app.world_border.lerp_remaining_time(now) + time.max(0) as u64 * 1000
        }
        None => 0,
    };
    worldborder_set_size(app, ctx, size + distance, duration_ms)
}

fn exec_worldborder_damage_amount(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let value = ctx
        .double("damagePerBlock")
        .ok_or_else(|| simple("Missing damagePerBlock"))? as f32;
    if app.world_border.damage_per_block() == value as f64 {
        return Err(simple(msg(
            "commands.worldborder.damage.amount.failed",
            "Nothing changed. The world border damage is already that amount",
        )));
    }
    app.world_border.set_damage_per_block(value as f64);
    success(
        ctx,
        fmt_msg(
            "commands.worldborder.damage.amount.success",
            "Set the world border damage to %s per block each second",
            &[fmt2(value as f64)],
        ),
    );
    Ok(value as i32)
}

fn exec_worldborder_damage_buffer(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let value = ctx
        .double("distance")
        .ok_or_else(|| simple("Missing distance"))? as f32;
    if app.world_border.damage_safe_zone() == value as f64 {
        return Err(simple(msg(
            "commands.worldborder.damage.buffer.failed",
            "Nothing changed. The world border damage buffer is already that distance",
        )));
    }
    app.world_border.set_damage_safe_zone(value as f64);
    success(
        ctx,
        fmt_msg(
            "commands.worldborder.damage.buffer.success",
            "Set the world border damage buffer to %s block(s)",
            &[fmt2(value as f64)],
        ),
    );
    Ok(value as i32)
}

fn exec_worldborder_warning_time(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let value = ctx.int("time").ok_or_else(|| simple("Missing time"))?;
    if app.world_border.warning_time() == value {
        return Err(simple(msg(
            "commands.worldborder.warning.time.failed",
            "Nothing changed. The world border warning is already that amount of time",
        )));
    }
    app.world_border.set_warning_time(value);
    success(
        ctx,
        fmt_msg(
            "commands.worldborder.warning.time.success",
            "Set the world border warning time to %s second(s)",
            &[value.to_string()],
        ),
    );
    Ok(value)
}

fn exec_worldborder_warning_distance(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let value = ctx
        .int("distance")
        .ok_or_else(|| simple("Missing distance"))?;
    if app.world_border.warning_blocks() == value {
        return Err(simple(msg(
            "commands.worldborder.warning.distance.failed",
            "Nothing changed. The world border warning is already that distance",
        )));
    }
    app.world_border.set_warning_blocks(value);
    success(
        ctx,
        fmt_msg(
            "commands.worldborder.warning.distance.success",
            "Set the world border warning distance to %s block(s)",
            &[value.to_string()],
        ),
    );
    Ok(value)
}

/// Nom affiché d'un effet (`MobEffect.getDisplayName()`).
fn effect_display_name(full: &str) -> String {
    let short = full.strip_prefix("minecraft:").unwrap_or(full);
    let key = format!("effect.minecraft.{}", short);
    let s = crate::minecraft_data::lang(&key);
    if !s.is_empty() {
        return s.to_string();
    }
    short
        .split('_')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn effect_target(app: &App, ctx: &Context) -> Result<(), CommandSyntaxException> {
    if let Some(target) = ctx.word("targets") {
        if !is_self(app, ctx, target) {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    Ok(())
}

fn exec_effect_clear_all(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    effect_target(app, ctx)?;
    if app.worlds.effects.iter().next().is_none() {
        return Err(simple(msg(
            "commands.effect.clear.everything.failed",
            "Target has no effects to remove",
        )));
    }
    app.clear_player_effects();
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.effect.clear.everything.success.single",
            "Removed every effect from %s",
            &[player],
        ),
    );
    Ok(1)
}

fn exec_effect_clear_specific(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    effect_target(app, ctx)?;
    let effect = ctx.word("effect").unwrap_or("").to_string();
    if !app.remove_player_effect(&effect) {
        return Err(simple(msg(
            "commands.effect.clear.specific.failed",
            "Target doesn't have the requested effect",
        )));
    }
    let display = effect_display_name(&effect);
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.effect.clear.specific.success.single",
            "Removed effect %s from %s",
            &[display, player],
        ),
    );
    Ok(1)
}

fn exec_effect_give(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    effect_target(app, ctx)?;
    let effect = ctx.word("effect").unwrap_or("").to_string();
    let Some((_, instant)) = mob_effect(&effect) else {
        return Err(simple(format!("Unknown effect '{}'", effect)));
    };
    let seconds = ctx.int("seconds");
    let infinite = ctx.path.iter().any(|name| name.as_str() == "infinite");
    // `EffectCommands.giveEffect` : secondes × 20 (sauf instantané), `-1`
    // pour infini, 600 ticks (30 s) par défaut, 1 tick pour un instantané.
    let duration = match seconds {
        Some(s) if instant => s,
        Some(s) => s.saturating_mul(20),
        None if infinite => -1,
        None if instant => 1,
        None => 600,
    };
    let amplifier = ctx.int("amplifier").unwrap_or(0);
    let hide_particles = ctx.bool("hideParticles").unwrap_or(false);
    if instant {
        // `MobEffect.applyInstantenousEffect` : application immédiate, l'effet
        // n'est **pas** conservé dans la liste des effets actifs.
        let amp = amplifier.clamp(0, 16) as u32;
        match effect.as_str() {
            "minecraft:instant_health" => {
                app.player_health.heal((4u32 << amp) as f32);
            }
            "minecraft:instant_damage" => {
                let applied = app.player_health.apply_damage_typed(
                    (6u32 << amp) as f32,
                    crate::entity::enchant_effects::DamageType::Generic,
                    0.0,
                );
                if applied {
                    app.player_health.record_damage_source(
                        crate::entity::damage_source::DamageSource::new(
                            crate::entity::damage_source::DamageCause::Magic,
                        ),
                    );
                }
            }
            "minecraft:saturation" => {
                app.player_health.food.eat(amp as i32 + 1, 1.0);
            }
            _ => {}
        }
    } else {
        app.add_player_effect(crate::entity::effect::ActiveEffect {
            id: effect.clone(),
            amplifier,
            duration,
            ambient: false,
            show_particles: !hide_particles,
            show_icon: true,
        });
    }
    let display = effect_display_name(&effect);
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.effect.give.success.single",
            "Applied effect %s to %s",
            &[display, player, (duration / 20).to_string()],
        ),
    );
    Ok(1)
}

fn exec_kill(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if let Some(target) = ctx.word("target") {
        let target = target.to_string();
        if !is_self(app, ctx, &target) {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    // **Invulnérabilité lumineuse** (`Abilities.invulnerable`, Vanilla
    // `Player.isInvulnerableTo` : créatif et spectateur) : `/kill` rapporte son
    // succès mais ne déclenche pas l'écran de mort.
    if app.game_mode.is_invulnerable() {
        let name = app.player_name.clone();
        success(
            ctx,
            fmt_msg("commands.kill.success.single", "Killed %s", &[name]),
        );
        return Ok(1);
    }
    // Chemin de mort partagé avec les dégâts des mobs (P5b) : PV à 0 puis
    // `App::check_player_death` (écran de mort `death.rs`, respawn Entrée/R,
    // Échap = Title Screen).
    let was_dead = app.dead;
    app.player_health.record_damage_source(
        crate::entity::damage_source::DamageSource::new(
            crate::entity::damage_source::DamageCause::GenericKill,
        ),
    );
    app.player_health.kill();
    app.check_player_death();
    if !was_dead && app.dead {
        app.announce_player_death();
    }
    let name = app.player_name.clone();
    success(
        ctx,
        fmt_msg("commands.kill.success.single", "Killed %s", &[name]),
    );
    Ok(1)
}

/// Type de block entity d'un bloc (`BlockEntityKind::matches_block`), pour
/// créer le block entity neuf d'une pose avec NBT (`BlockInput.place`).
fn block_entity_kind_of(
    block_id: u16,
) -> Option<crate::world::block_entity::BlockEntityKind> {
    const NAMES: [&str; 31] = [
        "chest",
        "hopper",
        "furnace",
        "sign",
        "hanging_sign",
        "barrel",
        "spawner",
        "campfire",
        "dispenser",
        "dropper",
        "beacon",
        "conduit",
        "banner",
        "structure_block",
        "sculk_sensor",
        "sculk_shrieker",
        "sculk_catalyst",
        "chiseled_bookshelf",
        "decorated_pot",
        "lectern",
        "shulker_box",
        "brushable_block",
        "skull",
        "jukebox",
        "bell",
        "enchanting_table",
        "jigsaw",
        "bed",
        "comparator",
        "daylight_detector",
        "end_portal",
    ];
    NAMES
        .iter()
        .filter_map(|n| crate::world::block_entity::BlockEntityKind::from_name(n))
        .find(|k| k.matches_block(block_id))
}

/// `Level.setBlock` → `EntityBlock.newBlockEntity` : crée le block entity
/// **par défaut** d'un bloc dont l'état vient d'être posé (block entities du
/// registre global + bloc de commande dans `World::command_blocks`).
fn register_default_block_entity(app: &mut App, pos: [i32; 3], state: u16) {
    if let Some(data) = crate::world::command_block::data_for_state(state) {
        if let Ok(mut world) = app.world.lock() {
            world.command_blocks.register((pos[0], pos[1], pos[2]), data);
        }
    }
    app.register_placed_block_entity(pos[0], pos[1], pos[2], state);
}

/// `BlockInput.place` : `BlockEntity.load(tag)` après la pose — fusionne le
/// NBT dans le block entity de `pos`, ou le crée depuis le type du bloc.
///
/// Écart documenté : Vanilla charge le NBT dans le block entity neuf créé par
/// `setBlock` ; le moteur recrée le block entity depuis le NBT (champs connus
/// seulement), ce qui est équivalent pour `load`.
fn load_block_nbt(app: &mut App, pos: [i32; 3], block_id: u16, nbt: &NbtTag) {
    let key = (pos[0], pos[1], pos[2]);
    // Block entity existant : `load` = fusion dans le NBT courant.
    if let Some(mut root) = block_nbt_at(app, pos) {
        if matches!(root, NbtTag::Compound(_)) {
            nbt_merge_compound(&mut root, nbt);
            let _ = write_block_nbt(app, pos, &root);
        }
        return;
    }
    let Some(kind) = block_entity_kind_of(block_id) else {
        return;
    };
    let NbtTag::Compound(entries) = nbt else {
        return;
    };
    let mut entries = entries.clone();
    entries.retain(|(k, _)| k != "id");
    entries.push((
        "id".into(),
        NbtTag::String(format!("minecraft:{}", kind.name())),
    ));
    if let Some(be) =
        crate::world::block_entity::structure::block_entity_from_nbt(
            key,
            &NbtTag::Compound(entries),
            block_id,
        )
    {
        crate::world::block_entity::store(key, be);
    }
}

/// `/setblock` (`SetBlockCommand`) : pose un bloc (états + NBT) avec les modes
/// `replace` (défaut), `keep` et `destroy`.
///
/// Comme Vanilla (`BlockInput.place` → `Level.setBlock`), une pose qui ne
/// **change** pas l'état du bloc échoue avec `commands.setblock.failed`.
fn exec_setblock(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let coords = *ctx.pos("pos").ok_or_else(|| simple("Missing position"))?;
    let input = arg_block(ctx, "block").ok_or_else(|| simple("Missing block"))?;
    let mode = ctx.last_node_name.as_str();
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let p = coords.resolve_block(origin, yaw, pitch);
    if p[1] < 0 || p[1] >= CHUNK_SIZE_Y as i32 {
        return Err(simple(msg(
            "argument.pos.outofworld",
            "That position is out of this world!",
        )));
    }
    let key = (p[0].div_euclid(16), p[2].div_euclid(16));
    let mut old_drop: Option<(u16, u16)> = None;
    // `Mode.DESTROY` : `destroyBlock` jette l'ancien bloc ; `flag` devient
    // faux quand le bloc est déjà celui demandé (`air destroy`).
    let mut flag = true;
    let mut changed = false;
    let mut placed_state = input.state;
    {
        let world_arc = app.world.clone();
        let mut world = world_arc
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        if world.get_chunk(key.0, key.1).is_none() {
            return Err(simple(msg(
                "argument.pos.unloaded",
                "That position is not loaded",
            )));
        }
        // `Mode.REPLACE` avec prédicat `keep` : ne remplace qu'un bloc vide
        // (`ServerLevel.isEmptyBlock` = état d'air).
        if mode == "keep"
            && !crate::world::block::is_air_state(world.get_state_world(p[0], p[1], p[2]))
        {
            return Err(simple(msg(
                "commands.setblock.failed",
                "Could not set the block",
            )));
        }
        if mode == "destroy" {
            let old = world.get_block_world(p[0], p[1], p[2]);
            if !crate::world::block::is_air_state(world.get_state_world(p[0], p[1], p[2])) {
                old_drop = Some((old, world.get_state_world(p[0], p[1], p[2])));
            }
            // `Level.destroyBlock` : le bloc devient son fluide résiduel (air).
            world.set_state_world(p[0], p[1], p[2], 0);
            // `flag = !input.isAir() || !blockState.isAir()` (après destruction).
            flag = !crate::world::block::is_air_state(input.state)
                || !crate::world::block::is_air_state(world.get_state_world(p[0], p[1], p[2]));
        } else {
            // `Clearable.tryClear(blockentity)`.
            crate::world::block_entity::take((p[0], p[1], p[2]));
        }
        // `BlockInput.place` : `Block.updateFromNeighbourShapes` (repli sur
        // l'état demandé si le résultat est de l'air), puis `Level.setBlock`
        // ne compte que les **changements**.
        {
            let view = crate::world::gen::shape_update::ReadOnlyShapeWorld(&world);
            placed_state = crate::world::gen::shape_update::shape_for_placement(
                input.state,
                &view,
                (p[0], p[1], p[2]),
            );
        }
        let old_state = world.get_state_world(p[0], p[1], p[2]);
        changed = old_state != placed_state;
        if changed {
            world.set_state_world(p[0], p[1], p[2], placed_state);
        }
    }
    if let Some((old_id, old_state)) = old_drop {
        app.spawn_drops_state(old_id, old_state, None, p[0], p[1], p[2]);
    }
    if flag && !changed {
        return Err(simple(msg(
            "commands.setblock.failed",
            "Could not set the block",
        )));
    }
    // `Level.setBlock` → `EntityBlock.newBlockEntity` : le block entity par
    // défaut du bloc existe dès que l'état change (avant `BlockEntity.load`).
    register_default_block_entity(app, p, placed_state);
    // `BlockInput.tag` : `BlockEntity.load` après la pose.
    if let Some(nbt) = &input.nbt {
        load_block_nbt(app, p, input.block, nbt);
    }
    // `modified_blocks` stocke des **états** (état réellement posé, formé).
    app.modified_blocks.insert((p[0], p[1], p[2]), placed_state);
    let mut keys = HashSet::new();
    keys.insert(key);
    request_remesh(app, &keys);
    success(
        ctx,
        fmt_msg(
            "commands.setblock.success",
            "Changed the block at %s, %s, %s",
            &[p[0].to_string(), p[1].to_string(), p[2].to_string()],
        ),
    );
    Ok(1)
}

/// `FillCommand.HOLLOW_CORE` : cœur d'air d'un `/fill … hollow`.
fn hollow_core() -> super::block_predicate::BlockInput {
    super::block_predicate::BlockInput {
        block: 0,
        name: "air".to_string(),
        state: 0,
        props: Vec::new(),
        nbt: None,
    }
}

/// `/fill` (`FillCommand`) : remplit une boîte de blocs (états + NBT), avec
/// `replace [<prédicat>]`, `keep`, `outline`, `hollow` et `destroy`.
///
/// Comptes exacts (`BlockInput.place` → `Level.setBlock`) : seuls les blocs
/// dont l'**état change** réellement sont comptés, comme Vanilla.
fn exec_fill(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let from = *ctx.pos("from").ok_or_else(|| simple("Missing position"))?;
    let to = *ctx.pos("to").ok_or_else(|| simple("Missing position"))?;
    let input = arg_block(ctx, "block").ok_or_else(|| simple("Missing block"))?;
    let filter = ctx.block_predicate("filter").cloned();
    let mode = if filter.is_some() {
        "replace".to_string()
    } else {
        ctx.last_node_name.clone()
    };
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let a = from.resolve_block(origin, yaw, pitch);
    let b = to.resolve_block(origin, yaw, pitch);
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    let (z0, z1) = (a[2].min(b[2]), a[2].max(b[2]));
    let volume = (x1 - x0 + 1) as i64 * (y1 - y0 + 1) as i64 * (z1 - z0 + 1) as i64;
    if volume > MAX_FILL_VOLUME {
        return Err(simple(fmt_msg(
            "commands.fill.toobig",
            "Too many blocks in the specified area (maximum %s, specified %s)",
            &[MAX_FILL_VOLUME.to_string(), volume.to_string()],
        )));
    }
    if y0 < 0 || y1 >= CHUNK_SIZE_Y as i32 {
        return Err(simple(msg(
            "argument.pos.outofworld",
            "That position is out of this world!",
        )));
    }
    let mut keys: HashSet<(i32, i32)> = HashSet::new();
    for cx in x0.div_euclid(16)..=x1.div_euclid(16) {
        for cz in z0.div_euclid(16)..=z1.div_euclid(16) {
            keys.insert((cx, cz));
        }
    }
    let mut count = 0i64;
    // `modified_blocks` stocke des **états**.
    let mut modified: Vec<((i32, i32, i32), u16)> = Vec::new();
    let mut destroy_drops: Vec<(i32, i32, i32, u16, u16)> = Vec::new();
    // `BlockInput.tag` : chargé **seulement** pour les poses effectives
    // (`place` ne charge le NBT que si `setBlock` a changé le bloc).
    let mut nbt_jobs: Vec<([i32; 3], u16, NbtTag)> = Vec::new();
    let core = hollow_core();
    {
        let world_arc = app.world.clone();
        let mut world = world_arc
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        for &key in &keys {
            if world.get_chunk(key.0, key.1).is_none() {
                return Err(simple(msg(
                    "argument.pos.unloaded",
                    "That position is not loaded",
                )));
            }
        }
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let edge = x == x0
                        || x == x1
                        || y == y0
                        || y == y1
                        || z == z0
                        || z == z1;
                    // `replace <filter>` : `BlockPredicateArgument` sur le bloc
                    // **source** (état + NBT du block entity).
                    if let Some(pred) = &filter {
                        let state = world.get_state_world(x, y, z);
                        let holds = if pred.requires_nbt() {
                            let nbt = block_nbt_in(&world, (x, y, z));
                            pred.test(state, nbt.as_ref())
                        } else {
                            pred.matches_state(state)
                        };
                        if !holds {
                            continue;
                        }
                    }
                    // `FillCommand.Mode.filter` (1.20.1).
                    let target: Option<&super::block_predicate::BlockInput> = match mode.as_str() {
                        "keep" => {
                            // `ServerLevel.isEmptyBlock` : état d'air.
                            if crate::world::block::is_air_state(world.get_state_world(x, y, z)) {
                                Some(&input)
                            } else {
                                None
                            }
                        }
                        "outline" => {
                            if edge {
                                Some(&input)
                            } else {
                                None
                            }
                        }
                        "hollow" => {
                            if edge {
                                Some(&input)
                            } else {
                                Some(&core)
                            }
                        }
                        "replace" => Some(&input),
                        // `destroy` : `destroyBlock(pos, true)` jette l'ancien bloc.
                        _ => Some(&input),
                    };
                    let Some(target) = target else {
                        continue;
                    };
                    if mode == "destroy" {
                        let old = world.get_block_world(x, y, z);
                        if !crate::world::block::is_air_state(world.get_state_world(x, y, z)) {
                            destroy_drops.push((x, y, z, old, world.get_state_world(x, y, z)));
                        }
                    }
                    // `Clearable.tryClear(blockentity)`.
                    crate::world::block_entity::take((x, y, z));
                    // `BlockInput.place` : formes de voisinage
                    // (`Block.updateFromNeighbourShapes`, repli air → état
                    // demandé), puis `Level.setBlock` ne compte que les
                    // **changements** d'état.
                    let placed_state = {
                        let view =
                            crate::world::gen::shape_update::ReadOnlyShapeWorld(&world);
                        crate::world::gen::shape_update::shape_for_placement(
                            target.state,
                            &view,
                            (x, y, z),
                        )
                    };
                    let old_state = world.get_state_world(x, y, z);
                    if old_state != placed_state {
                        world.set_state_world(x, y, z, placed_state);
                        modified.push(((x, y, z), placed_state));
                        count += 1;
                        if let Some(nbt) = &target.nbt {
                            nbt_jobs.push(([x, y, z], target.block, nbt.clone()));
                        }
                    }
                }
            }
        }
    }
    for (x, y, z, old_id, old_state) in destroy_drops {
        app.spawn_drops_state(old_id, old_state, None, x, y, z);
    }
    for &(pos, state) in &modified {
        register_default_block_entity(app, [pos.0, pos.1, pos.2], state);
    }
    for (pos, block_id, nbt) in nbt_jobs {
        load_block_nbt(app, pos, block_id, &nbt);
    }
    for (pos, state) in modified {
        app.modified_blocks.insert(pos, state);
    }
    if count == 0 {
        return Err(simple(msg(
            "commands.fill.failed",
            "No blocks were filled",
        )));
    }
    request_remesh(app, &keys);
    success(
        ctx,
        fmt_msg(
            "commands.fill.success",
            "Successfully filled %s block(s)",
            &[count.to_string()],
        ),
    );
    Ok(count as i32)
}

/// `/fillbiome <from> <to> <biome> [replace <filter>]` (`FillBiomeCommand`,
/// 1.20.1) : quantifie les coins sur la grille quart (`QuartPos.toBlock`),
/// vérifie le volume contre `commandModificationBlockLimit`, exige tous les
/// chunks de la boîte chargés, puis pose les surcharges de biome cellule par
/// cellule (celles revenant au biome du générateur sont retirées). Compte
/// comme Vanilla les cellules dont le biome **avant** remplissage satisfait le
/// filtre, même si le biome cible est déjà le même.
fn exec_fillbiome(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw_biome = arg_str(ctx, "biome").ok_or_else(|| simple("Missing biome"))?;
    let (is_tag, name) = split_resource_or_tag(&raw_biome);
    if is_tag {
        return Err(simple(format!("Invalid ID '{}'", raw_biome)));
    }
    let biome_registry =
        crate::world::gen::biome::biome_registry().map_err(|e| simple(e.to_string()))?;
    let target = biome_registry
        .id(&name)
        .ok_or_else(|| simple(format!("Can't find element '{}'", name)))?;

    let filter_raw = arg_str(ctx, "filter");
    let filter_tag = filter_raw
        .as_deref()
        .and_then(|raw| raw.strip_prefix('#').map(|_| raw.to_string()));
    let filter_name = filter_raw
        .as_deref()
        .filter(|raw| !raw.starts_with('#'))
        .map(|raw| split_resource_or_tag(raw).1);

    let a = loaded_block_pos(app, ctx, "from")?;
    let b = loaded_block_pos(app, ctx, "to")?;
    // `FillBiomeCommand.quantize` : `QuartPos.toBlock(QuartPos.fromBlock(x))`.
    let quantize = |v: i32| (v >> 2) << 2;
    let (x0, x1) = (quantize(a[0]).min(quantize(b[0])), quantize(a[0]).max(quantize(b[0])));
    let (y0, y1) = (quantize(a[1]).min(quantize(b[1])), quantize(a[1]).max(quantize(b[1])));
    let (z0, z1) = (quantize(a[2]).min(quantize(b[2])), quantize(a[2]).max(quantize(b[2])));
    let volume = (x1 - x0 + 1) as i64 * (y1 - y0 + 1) as i64 * (z1 - z0 + 1) as i64;
    let limit = app.game_rules.get("commandModificationBlockLimit");
    if volume > limit {
        return Err(simple(fmt_msg(
            "commands.fillbiome.toobig",
            "Too many blocks in the specified volume (maximum %s, specified %s)",
            &[limit.to_string(), volume.to_string()],
        )));
    }

    let (qx0, qx1) = (x0 >> 2, x1 >> 2);
    let (qy0, qy1) = (y0 >> 2, y1 >> 2);
    let (qz0, qz1) = (z0 >> 2, z1 >> 2);
    let mut keys: Vec<(i32, i32)> = Vec::new();
    for cx in (x0.div_euclid(16))..=(x1.div_euclid(16)) {
        for cz in (z0.div_euclid(16))..=(z1.div_euclid(16)) {
            keys.push((cx, cz));
        }
    }

    let mut modified = 0i64;
    let mut changed_chunks: Vec<(i32, i32)> = Vec::new();
    {
        let world_arc = app.world.clone();
        let mut world = world_arc
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        for &key in &keys {
            if world.get_chunk(key.0, key.1).is_none() {
                return Err(simple(msg(
                    "argument.pos.unloaded",
                    "That position is not loaded",
                )));
            }
        }
        let seed = world.generator.seed();
        let dimension = world.dimension;
        let filter_ids: Option<Vec<crate::world::gen::biome::BiomeId>> =
            filter_tag.as_ref().map(|raw| {
                let (_, tag) = split_resource_or_tag(raw);
                crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
                    gen.structures.biome_tags.get(&tag).to_vec()
                })
                .unwrap_or_default()
            });
        for &(cx, cz) in &keys {
            let Some(arc) = world.get_chunk(cx, cz) else {
                continue;
            };
            let mut chunk = arc
                .lock()
                .map_err(|_| simple("Chunk lock poisoned"))?;
            let mut changed = false;
            for qz in qz0..=qz1 {
                if qz.div_euclid(4) != cz {
                    continue;
                }
                for qy in qy0..=qy1 {
                    for qx in qx0..=qx1 {
                        if qx.div_euclid(4) != cx {
                            continue;
                        }
                        let base = world.worldgen_biome_id_at_quart(qx, qy, qz);
                        let current = chunk
                            .biome_override_quart_global(qx, qy, qz)
                            .or(base);
                        let Some(current) = current else {
                            continue;
                        };
                        let accepted = if filter_ids.is_some() || filter_name.is_some() {
                            if let Some(ids) = &filter_ids {
                                ids.contains(&current)
                            } else if let Some(want) = &filter_name {
                                crate::world::gen::biome::biome_key(current) == want
                            } else {
                                true
                            }
                        } else {
                            true
                        };
                        if !accepted {
                            continue;
                        }
                        modified += 1;
                        if current != target {
                            let replacement = if base == Some(target) {
                                None
                            } else {
                                Some(target)
                            };
                            let lqx = qx.rem_euclid(4) as usize;
                            let lqz = qz.rem_euclid(4) as usize;
                            if chunk.set_biome_override_local(lqx, qy as usize, lqz, replacement) {
                                changed = true;
                            }
                        }
                    }
                }
            }
            if changed {
                chunk.dirty = true;
                changed_chunks.push((cx, cz));
            }
        }
        for key in &changed_chunks {
            world.mark_chunk_sections_dirty(*key);
        }
    }
    let changed_set: HashSet<(i32, i32)> = changed_chunks.into_iter().collect();
    request_remesh(app, &changed_set);
    let coords: Vec<String> = [x0, y0, z0, x1, y1, z1]
        .iter()
        .map(|v| v.to_string())
        .collect();
    let mut args = vec![modified.to_string()];
    args.extend(coords);
    success(
        ctx,
        fmt_msg(
            "commands.fillbiome.success.count",
            "%s biome entry/entries set between %s, %s, %s and %s, %s, %s",
            &args,
        ),
    );
    Ok(modified as i32)
}

/// `BoundingBox.intersects` (3D).
fn boxes_intersect(a: [i32; 6], b: [i32; 6]) -> bool {
    a[0] <= b[3] && a[3] >= b[0] && a[1] <= b[4] && a[4] >= b[1] && a[2] <= b[5] && a[5] >= b[2]
}

/// Enregistre la fin de `/clone` : `<begin> <end>` puis destination et modes,
/// avec `to <targetDimension>` optionnel (`CloneCommands.destinationAndModeSuffix`).
fn register_clone_body(d: &mut CommandDispatcher, parent: usize) {
    let begin = d.argument(parent, "begin", ArgumentType::BlockPos);
    let end = d.argument(begin, "end", ArgumentType::BlockPos);
    register_clone_destination(d, end);
    let to = d.literal(end, "to");
    let target_dimension = d.argument(to, "targetDimension", ArgumentType::Dimension);
    register_clone_destination(d, target_dimension);
}

/// `<destination> [replace|masked|filtered <filtre>] [force|move|normal]`.
fn register_clone_destination(d: &mut CommandDispatcher, parent: usize) {
    let destination = d.argument(parent, "destination", ArgumentType::BlockPos);
    d.executes(destination, exec_clone);
    for mode in ["replace", "masked"] {
        let m = d.literal(destination, mode);
        d.executes(m, exec_clone);
        for action in ["force", "move", "normal"] {
            let a = d.literal(m, action);
            d.executes(a, exec_clone);
        }
    }
    let filtered = d.literal(destination, "filtered");
    let f = d.argument(filtered, "filter", ArgumentType::BlockPredicate);
    d.executes(f, exec_clone);
    for action in ["force", "move", "normal"] {
        let a = d.literal(f, action);
        d.executes(a, exec_clone);
    }
}

/// Valide un argument `<dimension>` de `/clone` : seul la dimension chargée
/// existe dans le moteur (`DimensionArgument.getDimension` côté Vanilla).
fn check_clone_dimension(app: &App, raw: &str, role: &str) -> Result<(), CommandSyntaxException> {
    let normalized = if raw.contains(':') {
        raw.to_string()
    } else {
        format!("minecraft:{raw}")
    };
    let Some(key) = crate::world::dimension_key::DimensionKey::parse(&normalized) else {
        return Err(simple(format!("Unknown dimension '{}'", raw)));
    };
    let current = app
        .world
        .lock()
        .map(|w| w.dimension_key)
        .unwrap_or(crate::world::dimension_key::DimensionKey::OVERWORLD);
    if key != current {
        return Err(simple(format!(
            "Cannot clone {} dimension '{}': only '{}' is loaded",
            role, key, current
        )));
    }
    Ok(())
}

/// `/clone` (`CloneCommands.clone`) : copie une boîte de blocs (états et
/// block entities) vers une destination, avec `replace` (défaut) / `masked` /
/// `filtered <prédicat>` et `normal` (défaut) / `force` / `move`.
///
/// Le prédicat porte sur les blocs **source** (`FILTER_AIR` pour `masked`) ;
/// `move` ne vide que les blocs effectivement clonés. Le décompte suit
/// `CloneCommands` : la pré-passe « barrière » de Vanilla rend chaque pose
/// effective (sauf un état `barrier` lui-même), d'où un compte égal au nombre
/// de blocs clonés.
fn exec_clone(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if let Some(raw) = arg_str(ctx, "sourceDimension") {
        check_clone_dimension(app, &raw, "from")?;
    }
    if let Some(raw) = arg_str(ctx, "targetDimension") {
        check_clone_dimension(app, &raw, "to")?;
    }
    let begin = *ctx.pos("begin").ok_or_else(|| simple("Missing position"))?;
    let end = *ctx.pos("end").ok_or_else(|| simple("Missing position"))?;
    let destination = *ctx
        .pos("destination")
        .ok_or_else(|| simple("Missing position"))?;
    let masked = ctx.path.iter().any(|name| name.as_str() == "masked");
    let filter = ctx.block_predicate("filter").cloned();
    let action = match ctx.last_node_name.as_str() {
        "force" => "force",
        "move" => "move",
        _ => "normal",
    };
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let a = begin.resolve_block(origin, yaw, pitch);
    let b = end.resolve_block(origin, yaw, pitch);
    let d = destination.resolve_block(origin, yaw, pitch);
    for p in [a, b, d] {
        // `BlockPosArgument.getLoadedBlockPos` : hors monde → `ERROR_OUT_OF_WORLD`.
        if p[1] < 0 || p[1] >= CHUNK_SIZE_Y as i32 {
            return Err(simple(msg(
                "argument.pos.outofworld",
                "That position is out of this world!",
            )));
        }
    }
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    let (z0, z1) = (a[2].min(b[2]), a[2].max(b[2]));
    let span = (x1 - x0 + 1, y1 - y0 + 1, z1 - z0 + 1);
    let volume = span.0 as i64 * span.1 as i64 * span.2 as i64;
    if volume > MAX_FILL_VOLUME {
        return Err(simple(fmt_msg(
            "commands.clone.toobig",
            "Too many blocks in the specified area (maximum %s, specified %s)",
            &[MAX_FILL_VOLUME.to_string(), volume.to_string()],
        )));
    }
    // `BoundingBox.fromCorners(destination, destination.offset(length))`.
    let target = [
        d[0],
        d[1],
        d[2],
        d[0] + (x1 - x0),
        d[1] + (y1 - y0),
        d[2] + (z1 - z0),
    ];
    let source_box = [x0, y0, z0, x1, y1, z1];
    // `CloneCommands.Mode.canOverlap` : `force` et `move` autorisent le
    // chevauchement ; `normal` le refuse (`commands.clone.overlap`).
    if action == "normal" && boxes_intersect(source_box, target) {
        return Err(simple(msg(
            "commands.clone.overlap",
            "The source and destination areas cannot overlap",
        )));
    }
    let mut keys: HashSet<(i32, i32)> = HashSet::new();
    for (bx0, bx1, bz0, bz1) in [
        (x0, x1, z0, z1),
        (target[0], target[3], target[2], target[5]),
    ] {
        for cx in bx0.div_euclid(16)..=bx1.div_euclid(16) {
            for cz in bz0.div_euclid(16)..=bz1.div_euclid(16) {
                keys.insert((cx, cz));
            }
        }
    }
    // État `Blocks.BARRIER` de la pré-passe Vanilla (comptage des poses).
    let barrier_state = crate::minecraft_data::id_by_name("barrier")
        .map(crate::world::block::default_state)
        .unwrap_or(u16::MAX);
    let mut updated: Vec<((i32, i32, i32), u16)> = Vec::new();
    let mut nbt_jobs: Vec<([i32; 3], u16, NbtTag)> = Vec::new();
    let mut default_jobs: Vec<([i32; 3], u16)> = Vec::new();
    let mut count = 0usize;
    {
        let world_arc = app.world.clone();
        let mut world = world_arc
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        for &key in &keys {
            if world.get_chunk(key.0, key.1).is_none() {
                return Err(simple(msg(
                    "argument.pos.unloaded",
                    "That position is not loaded",
                )));
            }
        }
        // Instantané de la source (indispensable pour `move`/chevauchement) :
        // `(source, destination, état, NBT du block entity)`.
        let mut snapshot: Vec<((i32, i32, i32), (i32, i32, i32), u16, Option<NbtTag>)> =
            Vec::new();
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let state = world.get_state_world(x, y, z);
                    // Prédicat source : `FILTER_AIR` (`masked`) ou
                    // `BlockPredicateArgument` (`filtered <filter>`).
                    let holds = match &filter {
                        Some(pred) => {
                            if pred.requires_nbt() {
                                let nbt = block_nbt_in(&world, (x, y, z));
                                pred.test(state, nbt.as_ref())
                            } else {
                                pred.matches_state(state)
                            }
                        }
                        // `replace` : tous les blocs (`(p) -> true`).
                        None => !masked || !crate::world::block::is_air_state(state),
                    };
                    if !holds {
                        continue;
                    }
                    let be = block_nbt_in(&world, (x, y, z));
                    snapshot.push(((x, y, z), (x + (d[0] - x0), y + (d[1] - y0), z + (d[2] - z0)), state, be));
                }
            }
        }
        if snapshot.is_empty() {
            return Err(simple(msg(
                "commands.clone.failed",
                "No blocks were cloned",
            )));
        }
        if action == "move" {
            // `Mode.MOVE` : vide la source (seulement les blocs clonés) et
            // leurs block entities (`Clearable.tryClear`).
            for (src, _, _, _) in &snapshot {
                crate::world::block_entity::take(*src);
                world.set_state_world(src.0, src.1, src.2, 0);
                updated.push((*src, 0));
            }
        }
        // Équivalent de la pré-passe `setBlock(BARRIER, 2)` de Vanilla : les
        // block entities de destination sont vidés et chaque pose suivante
        // compte comme un changement.
        for (_, dst, _, _) in &snapshot {
            crate::world::block_entity::take(*dst);
        }
        for (_, dst, state, be) in &snapshot {
            world.set_state_world(dst.0, dst.1, dst.2, *state);
            updated.push((*dst, *state));
            // Après la pré-passe, `Level.setBlock` réussit sauf pour `barrier`.
            if *state != barrier_state {
                count += 1;
            }
            if let Some(nbt) = be {
                nbt_jobs.push(([dst.0, dst.1, dst.2], crate::world::block::block_of_state(*state), nbt.clone()));
            } else if !crate::world::block::is_air_state(*state) {
                // `cloneBlock` recopie le block entity de la source ; une
                // source sans état sérialisé (bloc neuf/jamais ouvert) garde
                // le block entity par défaut de `newBlockEntity`.
                default_jobs.push(([dst.0, dst.1, dst.2], *state));
            }
        }
    }
    for (pos, state) in default_jobs {
        register_default_block_entity(app, pos, state);
    }
    for (pos, block_id, nbt) in nbt_jobs {
        // `BlockEntity.load(tag)` sur les blocs copiés.
        load_block_nbt(app, pos, block_id, &nbt);
    }
    for (pos, state) in updated {
        app.modified_blocks.insert(pos, state);
    }
    if count == 0 {
        // `j1 == 0` (`CloneCommands.ERROR_FAILED`) : aucune pose effective.
        return Err(simple(msg(
            "commands.clone.failed",
            "No blocks were cloned",
        )));
    }
    request_remesh(app, &keys);
    success(
        ctx,
        fmt_msg(
            "commands.clone.success",
            "Successfully cloned %s block(s)",
            &[count.to_string()],
        ),
    );
    Ok(count as i32)
}

/// Nom de la règle de jeu visée : `["gamerule", <règle>]` en requête,
/// `["gamerule", <règle>, "value"]` en écriture.
fn gamerule_name(ctx: &Context) -> String {
    let n = ctx.path.len();
    if n >= 2 && ctx.path[n - 1] == "value" {
        ctx.path[n - 2].clone()
    } else {
        ctx.path.last().cloned().unwrap_or_default()
    }
}

fn exec_gamerule_query(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let rule = gamerule_name(ctx);
    let value = app.game_rules.get(&rule);
    success(
        ctx,
        fmt_msg(
            "commands.gamerule.query",
            "Gamerule %s is currently set to: %s",
            &[rule.clone(), format_rule_value(&rule, value)],
        ),
    );
    Ok(value as i32)
}

fn exec_gamerule_set(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let rule = gamerule_name(ctx);
    let value = if rule_is_bool(&rule) {
        if ctx.bool("value").unwrap_or(false) {
            1
        } else {
            0
        }
    } else {
        ctx.int("value").unwrap_or(0) as i64
    };
    app.game_rules.set(&rule, value);
    // `doMobSpawning` : effet immédiat sur les mobs existants (retrait à
    // l'extinction, réactivation du cycle sinon — cf. `app/mobs.rs`).
    if rule == "doMobSpawning" {
        app.sync_mob_spawning_rule();
    }
    if rule == "doLimitedCrafting" {
        crate::container::set_limited_crafting(value != 0);
        if let Some(c) = app.container.as_mut() {
            c.refresh();
        }
    }
    success(
        ctx,
        fmt_msg(
            "commands.gamerule.set",
            "Gamerule %s is now set to: %s",
            &[rule.clone(), format_rule_value(&rule, value)],
        ),
    );
    Ok(value as i32)
}

fn exec_clear(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    // `clear <targets>` (EntityArgument.players()) : seule la source locale
    // est représentable.
    if let Some(targets) = arg_entity(ctx, "targets") {
        if !is_self(app, ctx, &targets) || targets == "@e" {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    // `ItemPredicateArgument.itemPredicate` : le moteur ne modélise que
    // l'identité item (id + `item`), pas les composants/NBT de l'argument.
    let filter = ctx.item("item").map(|name| {
        let item_id = crate::minecraft_data::item_id_by_name(name).unwrap_or(0) as u16;
        match crate::minecraft_data::id_by_name(name) {
            Some(block) if block != 0 => crate::inventory::ItemStack::new(block, 1),
            _ => crate::inventory::ItemStack::new_item(item_id, 1),
        }
    });
    // `maxCount` absent = -1 (tout retirer) ; 0 = test sans retrait.
    let max_count = ctx.int("maxCount").unwrap_or(-1);
    let mut count = 0i32;
    for slot in app.inventory.slots.iter_mut() {
        if slot.is_empty() || filter.is_some_and(|f| !slot.same_kind(f)) {
            continue;
        }
        if max_count == 0 {
            // `ContainerHelper.clearOrCountMatchingItems` avec `flag = true` :
            // compte la pile entière sans la modifier.
            count += slot.count as i32;
        } else if max_count < 0 {
            count += slot.count as i32;
            *slot = crate::inventory::ItemStack::EMPTY;
        } else {
            let take = (max_count - count).min(slot.count as i32);
            if take <= 0 {
                break;
            }
            count += take;
            slot.count -= take as u8;
            if slot.count == 0 {
                *slot = crate::inventory::ItemStack::EMPTY;
            }
            if count >= max_count {
                break;
            }
        }
    }
    // Métadonnées des slots vidés (`Inventory.metas` hors `ItemStack`).
    if max_count != 0 {
        for i in 0..app.inventory.slots.len() {
            if app.inventory.slots[i].is_empty() {
                app.inventory.set_meta(i, None);
            }
        }
    }
    let player = app.player_name.clone();
    if count == 0 {
        return Err(simple(fmt_msg(
            "clear.failed.single",
            "No items were found on player %s",
            &[player],
        )));
    }
    let key = if max_count == 0 {
        "commands.clear.test.single"
    } else {
        "commands.clear.success.single"
    };
    let fallback = if max_count == 0 {
        "Found %s matching item(s) on player %s"
    } else {
        "Removed %s item(s) from player %s"
    };
    success(
        ctx,
        fmt_msg(key, fallback, &[count.to_string(), player]),
    );
    Ok(count)
}

fn exec_help(_app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let usages = dispatcher().smart_usage(dispatcher().root());
    for usage in &usages {
        success(ctx, format!("/{}", usage));
    }
    Ok(usages.len() as i32)
}

fn exec_help_command(_app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let arg = ctx.word("command").unwrap_or("").to_string();
    let (node, _) = dispatcher().walk(&arg);
    if node == dispatcher().root() {
        return Err(simple(msg(
            "commands.help.failed",
            "Unknown command or insufficient permissions",
        )));
    }
    let usages = dispatcher().smart_usage(node);
    for usage in &usages {
        success(ctx, format!("/{} {}", arg, usage));
    }
    Ok(usages.len() as i32)
}

fn exec_seed(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    // `SeedCommand` : `level.getSeed()` (`World.generator.seed`).
    let seed = app
        .world
        .lock()
        .map(|world| world.generator.seed())
        .map_err(|_| simple("World lock poisoned"))?;
    // `ComponentUtils.copyOnClickText(String.valueOf(i))` : texte cliquable
    // (`clickEvent: copy_to_clipboard`), couleur verte Vanilla.
    let mut segment = TextSegment::new(seed.to_string(), Some(components::GREEN));
    segment.click = Some(components::ClickEvent {
        action: components::ClickAction::CopyToClipboard,
        value: seed.to_string(),
    });
    let mut segments = Vec::new();
    let template = msg("commands.seed.success", "Seed: %s");
    if let Some((prefix, _)) = template.split_once("%s") {
        segments.push(TextSegment::new(prefix.to_string(), None));
    }
    segments.push(segment);
    if let Some((_, suffix)) = template.split_once("%s") {
        if !suffix.is_empty() {
            segments.push(TextSegment::new(suffix.to_string(), None));
        }
    }
    ctx.success(segments);
    Ok(seed as i32)
}

// ── /locate (LocateCommand) ──────────────────────────────────────────────────

/// Découpe un argument `ResourceOrTag` : `(est_tag, identifiant complet)`.
pub(super) fn split_resource_or_tag(raw: &str) -> (bool, String) {
    match raw.strip_prefix('#') {
        Some(rest) => {
            let full = if rest.contains(':') {
                rest.to_string()
            } else {
                format!("minecraft:{}", rest)
            };
            (true, full)
        }
        None => {
            let full = if raw.contains(':') {
                raw.to_string()
            } else {
                format!("minecraft:{}", raw)
            };
            (false, full)
        }
    }
}

fn locate_invalid(name: &str) -> CommandSyntaxException {
    simple(fmt_msg(
        "commands.locate.structure.invalid",
        "There is no structure with type \"%s\"",
        &[name.to_string()],
    ))
}

fn locate_structure_not_found(name: &str) -> CommandSyntaxException {
    simple(fmt_msg(
        "commands.locate.structure.not_found",
        "Could not find a structure of type \"%s\" nearby",
        &[name.to_string()],
    ))
}

fn locate_biome_not_found(name: &str) -> CommandSyntaxException {
    simple(fmt_msg(
        "commands.locate.biome.not_found",
        "Could not find a biome of type \"%s\" within reasonable distance",
        &[name.to_string()],
    ))
}

/// `LocateCommand.showLocateResult` : message translatable avec les
/// coordonnées cliquables (`chat.coordinates`, vert, `suggest_command`)
/// et la distance entière.
fn locate_success(
    ctx: &mut Context,
    key: &str,
    fallback: &'static str,
    name: &str,
    pos: (i32, i32, i32),
    y_display: &str,
    distance: i64,
) {
    let template = msg(key, fallback);
    let parts: Vec<&str> = template.split("%s").collect();
    let mut segments = Vec::new();
    if let Some(prefix) = parts.first() {
        segments.push(TextSegment::new(format!("{}{}", prefix, name), None));
    }
    if let Some(prefix) = parts.get(1) {
        segments.push(TextSegment::new(prefix.to_string(), None));
    }
    let (x, _, z) = pos;
    let coordinates = fmt_msg(
        "chat.coordinates",
        "%s, %s, %s",
        &[x.to_string(), y_display.to_string(), z.to_string()],
    );
    let mut coordinate_segment = TextSegment::new(
        format!("[{}]", coordinates),
        Some(components::GREEN),
    );
    coordinate_segment.click = Some(components::ClickEvent {
        action: components::ClickAction::SuggestCommand,
        value: format!("/tp @s {} {} {}", x, y_display, z),
    });
    coordinate_segment.hover = Some(components::HoverEvent::ShowText(vec![TextSegment::new(
        msg("chat.coordinates.tooltip", "Click to teleport"),
        None,
    )]));
    segments.push(coordinate_segment);
    if let Some(prefix) = parts.get(2) {
        segments.push(TextSegment::new(
            format!("{}{}", prefix, distance),
            None,
        ));
    }
    if let Some(suffix) = parts.get(3) {
        segments.push(TextSegment::new(suffix.to_string(), None));
    }
    ctx.success(segments);
}

/// `Mth.outFromOrigin(origin, lower, upper, step)`.
fn out_from_origin(origin: i32, lower: i32, upper: i32, step: i32) -> Vec<i32> {
    if origin < lower || origin > upper || step < 1 {
        return Vec::new();
    }
    let mut out = vec![origin];
    let mut current = origin;
    loop {
        let distance = (origin - current).abs();
        let flag = current <= origin;
        let flag1 = origin + distance + step <= upper;
        let next = if !flag || !flag1 {
            let j = origin - distance - if flag { step } else { 0 };
            if j >= lower {
                j
            } else {
                origin + distance + step
            }
        } else {
            origin + distance + step
        };
        if next < lower || next > upper {
            break;
        }
        if out.contains(&next) {
            break;
        }
        out.push(next);
        current = next;
    }
    out
}

/// `BlockPos.spiralAround(ZERO, radius, EAST, SOUTH)` : décalages (x, z) du
/// carré en spirale, dans l'ordre Vanilla.
fn spiral_around(radius: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    if radius < 0 {
        return out;
    }
    let directions = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let legs = 4 * radius;
    let (mut x, mut z) = (0, 1);
    let mut leg: i32 = -1;
    let mut leg_size: i32 = 0;
    let mut leg_index: i32 = 0;
    loop {
        let (dx, dz) = directions[((leg + 4) % 4) as usize];
        x += dx;
        z += dz;
        if leg_index >= leg_size {
            if leg >= legs {
                break;
            }
            leg += 1;
            leg_index = 0;
            leg_size = leg / 2 + 1;
        }
        leg_index += 1;
        out.push((x, z));
    }
    out
}

fn distance_sqr_xz(a: (i32, i32, i32), b: (i32, i32, i32)) -> i64 {
    let dx = (a.0 - b.0) as i64;
    let dz = (a.2 - b.2) as i64;
    dx * dx + dz * dz
}

fn distance_sqr_3d(a: (i32, i32, i32), b: (i32, i32, i32)) -> i64 {
    let dx = (a.0 - b.0) as i64;
    let dy = (a.1 - b.1) as i64;
    let dz = (a.2 - b.2) as i64;
    dx * dx + dy * dy + dz * dz
}

/// `LocateCommand.locateStructure` : recherche le start le plus proche dans
/// les placements de la structure (`ChunkGenerator.findNearestMapStructure`).
fn locate_structure_in_world(
    gen: &crate::world::gen::chunk_gen::OverworldGenerator,
    raw: &str,
    origin: (i32, i32, i32),
) -> Result<(String, (i32, i32, i32), i64), CommandSyntaxException> {
    let (is_tag, name) = split_resource_or_tag(raw);
    if is_tag {
        // Aucun tag de structure n'est porté par le registre actuel.
        return Err(locate_invalid(&format!("#{}", name)));
    }
    let short = name.strip_prefix("minecraft:").unwrap_or(&name);
    let Some(&structure_index) = gen.structures.by_short.get(short) else {
        return Err(locate_invalid(&name));
    };
    let def = &gen.structures.structures[structure_index];
    if matches!(
        &def.kind,
        crate::world::gen::structure::structures::StructureKind::Unsupported(_)
    ) {
        return Err(locate_invalid(&name));
    }

    // Placements (`ChunkGeneratorStructureState.getPlacementsForStructure`) :
    // tous les sets contenant cette structure.
    let mut sets: Vec<usize> = Vec::new();
    for (set_index, set) in gen.structures.sets.iter().enumerate() {
        if set.entries.iter().any(|(index, _)| *index == structure_index) {
            sets.push(set_index);
        }
    }

    let seed = gen.seed;
    let player_chunk = (origin.0.div_euclid(16), origin.2.div_euclid(16));
    let mut best: Option<((i32, i32, i32), i64)> = None;

    // 1) Anneaux concentriques (`ConcentricRingsStructurePlacement`) :
    //    Vanilla les évalue avant la boucle `random_spread`. À l'intérieur
    //    d'un set, la position la plus proche est choisie au centre du chunk
    //    (`getNearestGeneratedStructure`), puis comparée aux autres
    //    placements par `placement.getLocatePos`.
    let mut best: Option<((i32, i32, i32), i64)> = None;
    for &set_index in &sets {
        let crate::world::gen::structure::placement::StructurePlacement::ConcentricRings {
            ..
        } = gen.structures.sets[set_index].placement
        else {
            continue;
        };
        let mut ring_best: Option<((i32, i32, i32), i64)> = None;
        for (cx, cz) in gen.ring_chunks_for_set(set_index) {
            let Some(start) = gen.structure_start_for_set(set_index, cx, cz) else {
                continue;
            };
            if start.structure != structure_index || !start.is_valid() {
                continue;
            }
            let center = (cx * 16 + 8, 32, cz * 16 + 8);
            let select = distance_sqr_3d(center, origin);
            if ring_best.map(|(_, bd)| select < bd).unwrap_or(true) {
                let pos = gen.structures.sets[set_index]
                    .placement
                    .locate_pos(cx, cz);
                ring_best = Some((pos, select));
            }
        }
        if let Some((pos, _)) = ring_best {
            let d = distance_sqr_3d(pos, origin);
            if best.map(|(_, bd)| d < bd).unwrap_or(true) {
                best = Some((pos, d));
            }
        }
    }

    // 2) `RandomSpreadStructurePlacement` : anneaux de chunks potentiels
    //    `k = 0..=100` ; tous les sets sont scannés au même anneau et la
    //    recherche s'arrête au premier anneau qui trouve un start.
    let random_sets: Vec<usize> = sets
        .iter()
        .copied()
        .filter(|&set_index| {
            matches!(
                gen.structures.sets[set_index].placement,
                crate::world::gen::structure::placement::StructurePlacement::RandomSpread { .. }
            )
        })
        .collect();
    for radius in 0..=100i32 {
        let mut found_this_radius = false;
        for &set_index in &random_sets {
            let placement = &gen.structures.sets[set_index].placement;
            let crate::world::gen::structure::placement::StructurePlacement::RandomSpread {
                spacing,
                ..
            } = placement
            else {
                continue;
            };
            let spacing = *spacing;
            // `getNearestGeneratedStructure` renvoie le **premier** start trouvé
            // dans l'ordre `j` puis `k` de l'anneau, pas le plus proche.
            'ring: for j in -radius..=radius {
                let edge_j = j == -radius || j == radius;
                for k in -radius..=radius {
                    if !(edge_j || k == -radius || k == radius) {
                        continue;
                    }
                    let chunk_x = player_chunk.0 + spacing * j;
                    let chunk_z = player_chunk.1 + spacing * k;
                    let (cx, cz) = placement.potential_chunk(seed, chunk_x, chunk_z);
                    let Some(start) = gen.structure_start_for_set(set_index, cx, cz) else {
                        continue;
                    };
                    if start.structure != structure_index || !start.is_valid() {
                        continue;
                    }
                    found_this_radius = true;
                    let pos = placement.locate_pos(cx, cz);
                    let d = distance_sqr_3d(pos, origin);
                    if best.map(|(_, bd)| d < bd).unwrap_or(true) {
                        best = Some((pos, d));
                    }
                    break 'ring;
                }
            }
        }
        if found_this_radius {
            let (pos, _) = best.expect("un start trouvé");
            let distance = distance_sqr_xz(pos, origin) as f64;
            return Ok((name, pos, distance.sqrt().floor() as i64));
        }
    }

    if let Some((pos, _)) = best {
        let distance = distance_sqr_xz(pos, origin) as f64;
        return Ok((name, pos, distance.sqrt().floor() as i64));
    }
    Err(locate_structure_not_found(&name))
}

/// `LocateCommand.locateBiome` (`BiomeSource.findClosestBiome3d`) : spirale
/// de carrés de 32 blocs, échantillons verticaux tous les 64 blocs.
fn locate_biome_in_world(
    gen: &crate::world::gen::chunk_gen::OverworldGenerator,
    raw: &str,
    origin: (i32, i32, i32),
) -> Result<(String, (i32, i32, i32), i64), CommandSyntaxException> {
    let (is_tag, name) = split_resource_or_tag(raw);
    let registry = crate::world::gen::biome::biome_registry()
        .map_err(|e| simple(e.to_string()))?;
    let mut ids: Vec<crate::world::gen::biome::BiomeId> = if is_tag {
        gen.structures.biome_tags.get(&name).to_vec()
    } else {
        registry.id(&name).into_iter().collect()
    };
    let possible = gen.biomes.possible_biomes();
    ids.retain(|id| possible.contains(id));
    ids.sort_by_key(|id| id.0);
    ids.dedup();
    let printable = if is_tag {
        format!("#{}", name)
    } else {
        name.clone()
    };
    if ids.is_empty() {
        return Err(locate_biome_not_found(&printable));
    }

    let horizontal = 32;
    let radius = 6400 / horizontal;
    let min_y = gen.settings.min_y;
    let max_y = gen.settings.min_y + gen.settings.height;
    let levels = out_from_origin(origin.1, min_y + 1, max_y, 64);
    for (dx, dz) in spiral_around(radius) {
        let x = origin.0 + dx * horizontal;
        let z = origin.2 + dz * horizontal;
        let quart_x = x >> 2;
        let quart_z = z >> 2;
        for &y in &levels {
            let id = gen.biome_at_quart_cached(quart_x, y >> 2, quart_z);
            if ids.contains(&id) {
                let found_name = if is_tag {
                    format!(
                        "{} ({})",
                        printable,
                        crate::world::gen::biome::biome_key(id)
                    )
                } else {
                    printable.clone()
                };
                let distance =
                    (distance_sqr_3d((x, y, z), origin) as f64).sqrt().floor() as i64;
                return Ok((found_name, (x, y, z), distance));
            }
        }
    }
    Err(locate_biome_not_found(&printable))
}

fn exec_locate_structure(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = ctx
        .word("structure")
        .ok_or_else(|| simple("Missing structure"))?
        .to_string();
    let (pose, _, _) = player_pose(app, ctx)?;
    let origin = (
        pose[0].floor() as i32,
        pose[1].floor() as i32,
        pose[2].floor() as i32,
    );
    let (seed, dimension) = {
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        (world.generator.seed(), world.dimension)
    };
    let found = crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
        locate_structure_in_world(gen, &raw, origin)
    })
    .unwrap_or_else(|| Err(locate_structure_not_found(&raw)))?;
    let (name, pos, distance) = found;
    locate_success(
        ctx,
        "commands.locate.structure.success",
        "The nearest %s is at %s (%s blocks away)",
        &name,
        pos,
        "~",
        distance,
    );
    Ok(distance as i32)
}

fn exec_locate_poi(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    use crate::world::gen::feature::Pos;
    let raw = ctx
        .word("poi")
        .ok_or_else(|| simple("Missing poi"))?
        .to_string();
    let (is_tag, name) = split_resource_or_tag(&raw);
    let short = name.strip_prefix("minecraft:").unwrap_or(&name);
    // Pas de tags de POI dans les données du moteur : un tag est introuvable.
    let Some(kind) = (!is_tag)
        .then(|| crate::world::poi::PoiType::from_id(short))
        .flatten()
    else {
        return Err(simple(fmt_msg(
            "commands.locate.poi.not_found",
            "Could not find a point of interest of type \"%s\" nearby",
            &[format!("minecraft:{}", short)],
        )));
    };
    let (pose, _, _) = player_pose(app, ctx)?;
    let origin = (
        pose[0].floor() as i32,
        pose[1].floor() as i32,
        pose[2].floor() as i32,
    );
    // `PoiManager.findClosestWithType(..., 256, ANY)` : rayon horizontal 256.
    let found = {
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        world
            .pois()
            .iter()
            .filter(|r| r.kind == kind)
            .map(|r| {
                let dx = (r.pos.x - origin.0) as i64;
                let dz = (r.pos.z - origin.2) as i64;
                (r.pos, dx * dx + dz * dz)
            })
            .filter(|(_, d)| *d <= 256 * 256)
            .min_by_key(|(_, d)| *d)
    };
    let Some((pos, dist_sq)) = found else {
        return Err(simple(fmt_msg(
            "commands.locate.poi.not_found",
            "Could not find a point of interest of type \"%s\" nearby",
            &[format!("minecraft:{}", short)],
        )));
    };
    let pos: Pos = pos;
    // Distances horizontales (`showLocateResult(..., absoluteY = false)`).
    let distance = (dist_sq as f64).sqrt().floor() as i64;
    locate_success(
        ctx,
        "commands.locate.poi.success",
        "The nearest %s is at %s (%s blocks away)",
        &format!("minecraft:{}", short),
        (pos.x, pos.y, pos.z),
        "~",
        distance,
    );
    Ok(distance as i32)
}

fn exec_locate_biome(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = ctx
        .word("biome")
        .ok_or_else(|| simple("Missing biome"))?
        .to_string();
    let (pose, _, _) = player_pose(app, ctx)?;
    let origin = (
        pose[0].floor() as i32,
        pose[1].floor() as i32,
        pose[2].floor() as i32,
    );
    let (seed, dimension) = {
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        (world.generator.seed(), world.dimension)
    };
    let found = crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
        locate_biome_in_world(gen, &raw, origin)
    })
    .unwrap_or_else(|| Err(locate_biome_not_found(&raw)))?;
    let (name, pos, distance) = found;
    locate_success(
        ctx,
        "commands.locate.biome.success",
        "The nearest %s is at %s (%s blocks away)",
        &name,
        pos,
        &pos.1.to_string(),
        distance,
    );
    Ok(distance as i32)
}


fn exec_function(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = arg_str(ctx, "name").unwrap_or_default();
    // `/debug function` actif : `FunctionCommand.run` passe par
    // `ServerFunctionManager.execute` qui, contexte déjà ouvert, diffère
    // l'appel (`delayFunctionCall`) et renvoie 0 ; la fonction imbriquée est
    // ensuite tracée à la profondeur +1.
    if debug_trace_active() {
        let depth = app.command_function_depth.unwrap_or(0);
        let targets = resolve_debug_function_targets(app, &raw)?;
        debug_trace_push_call(targets, depth);
        return Ok(0);
    }
    // `/function` imbriqué : même appel (`call`), profondeur +1 ; hors fonction
    // il s'agit d'un nouvel appel de profondeur 0.
    let nested = app
        .command_function_call
        .map(|call| (call, app.command_function_depth.unwrap_or(0) + 1));
    let scheduled = if let Some(tag) = raw.strip_prefix('#') {
        let id = crate::world::data_pack::normalize_function_id(tag);
        let mut world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        if world.data_packs.function_tag(&id).is_none() {
            return Err(simple(fmt_msg(
                "arguments.function.tag.unknown",
                "Unknown function tag '%s'",
                &[id],
            )));
        }
        match nested {
            Some((call, depth)) => world.data_packs.schedule_tag_in_call(&id, call, depth),
            None => world.data_packs.schedule_tag(&id),
        }
    } else {
        // Le registre normalise le namespace (`foo` → `minecraft:foo`).
        match nested {
            Some((call, depth)) => app
                .world
                .lock()
                .map(|mut world| {
                    world
                        .data_packs
                        .schedule_function_in_call(&raw, call, depth)
                })
                .unwrap_or(false),
            None => app
                .world
                .lock()
                .map(|mut world| world.data_packs.schedule_function(&raw))
                .unwrap_or(false),
        }
    };
    if !scheduled {
        return Err(simple(fmt_msg(
            "commands.function.unknown",
            "Unknown function %s",
            &[crate::world::data_pack::normalize_function_id(&raw)],
        )));
    }
    // Exécution au tick suivant (`World::tick` déplie la file), sans ligne
    // de chat : la sortie d'une fonction n'est pas un retour utilisateur.
    Ok(1)
}



fn exec_return(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let value = ctx.int("value").unwrap_or(0);
    // `AbortingReturnValueConsumer` n'est installé que dans une fonction ; hors
    // fonction le consommateur est `ReturnValueConsumer.EMPTY` : la valeur est
    // simplement retournée, sans abandon.
    if let (Some(call), Some(depth)) = (app.command_function_call, app.command_function_depth) {
        app.function_return_abort = Some((call, depth));
        if let Ok(mut world) = app.world.lock() {
            world.abort_function(call, depth);
        }
    }
    Ok(value)
}

// ── `/debug function` : trace synchrone (DebugCommand.Tracer) ───────────────

use std::cell::RefCell;

/// État du traceur courant (thread-local : le dispatcher est réentrant sur le
/// thread appelant, comme le `ServerFunctionManager.ExecutionContext` unique).
struct DebugTrace {
    /// Tampon de sortie (écrit dans `debug/debug-trace-*.txt` en fin de trace).
    output: String,
    /// `Tracer.lastIndent`.
    last_indent: usize,
    /// `Tracer.waitingForResult`.
    waiting_for_result: bool,
    /// Appels `/function` différés par la commande en cours
    /// (`nestedCalls`, `(identifiants cibles, profondeur d'appel)`).
    pending_calls: Vec<(Vec<String>, u32)>,
    /// Identifiant synthétique de l'appel de fonction de plus haut niveau
    /// (`ExecutionContext` / `abortCurrentDepth`).
    call_id: u64,
}

thread_local! {
    static DEBUG_TRACE: RefCell<Option<DebugTrace>> = const { RefCell::new(None) };
}

fn debug_trace_active() -> bool {
    DEBUG_TRACE.with(|slot| slot.borrow().is_some())
}

/// Garde RAII : nettoie l'état thread-local de trace même sur panique.
struct DebugTraceGuard;

impl Drop for DebugTraceGuard {
    fn drop(&mut self) {
        DEBUG_TRACE.with(|slot| *slot.borrow_mut() = None);
    }
}

fn debug_trace_with<R>(f: impl FnOnce(&mut DebugTrace) -> R) -> R {
    DEBUG_TRACE.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let trace = borrow.as_mut().expect("trace active");
        f(trace)
    })
}

impl DebugTrace {
    fn new(call_id: u64) -> Self {
        Self {
            output: String::new(),
            last_indent: 0,
            waiting_for_result: false,
            pending_calls: Vec::new(),
            call_id,
        }
    }

    fn reset_tracer(&mut self) {
        self.last_indent = 0;
        self.waiting_for_result = false;
        self.pending_calls.clear();
    }

    /// `Tracer.newLine`.
    fn new_line(&mut self) {
        if self.waiting_for_result {
            self.output.push('\n');
            self.waiting_for_result = false;
        }
    }

    /// `Tracer.printIndent(depth)` : `depth + 1` groupes de 4 espaces.
    fn write_indent(&mut self, depth: usize) {
        for _ in 0..=depth {
            self.output.push_str("    ");
        }
    }

    fn indent_and_save(&mut self, depth: usize) {
        self.write_indent(depth);
        self.last_indent = depth;
    }

    /// `Tracer.onCommand` (`TraceCallbacks.onCommand`).
    fn on_command(&mut self, depth: u32, command: &str) {
        self.new_line();
        self.indent_and_save(depth as usize);
        self.output.push_str("[C] ");
        self.output.push_str(command);
        self.waiting_for_result = true;
    }

    /// `Tracer.onReturn`.
    fn on_return(&mut self, depth: u32, command: &str, result: i32) {
        if self.waiting_for_result {
            self.output.push_str(&format!(" -> {result}\n"));
            self.waiting_for_result = false;
        } else {
            self.new_line();
            self.indent_and_save(depth as usize);
            self.output
                .push_str(&format!("[R = {result}] {command}\n"));
        }
    }

    /// `Tracer.onCall` (`FunctionEntry.execute`).
    fn on_call(&mut self, depth: u32, id: &str, size: i32) {
        self.new_line();
        self.indent_and_save(depth as usize);
        self.output
            .push_str(&format!("[F] {id} size={size}\n"));
    }

    /// `Tracer.onError` : indentation `depth + 1` (`Traced.onError`).
    fn on_error(&mut self, depth: u32, message: &str) {
        self.new_line();
        self.indent_and_save(depth as usize + 1);
        self.output.push_str(&format!("[E] {message}\n"));
    }

    /// `Tracer.sendSystemMessage` : indentation `lastIndent + 1` → `[M]`.
    fn on_message(&mut self, message: &str) {
        self.new_line();
        self.write_indent(self.last_indent + 1);
        self.output.push_str(&format!("[M] {message}\n"));
    }
}

fn debug_trace_push_call(targets: Vec<String>, depth: u32) {
    debug_trace_with(|trace| trace.pending_calls.push((targets, depth)));
}

fn debug_trace_take_pending() -> Vec<(Vec<String>, u32)> {
    debug_trace_with(|trace| std::mem::take(&mut trace.pending_calls))
}

/// Résout un argument `FunctionArgument` (`debug function <name>`) en liste
/// d'identifiants normalisés ; mêmes erreurs que `/function`.
fn resolve_debug_function_targets(
    app: &App,
    raw: &str,
) -> Result<Vec<String>, CommandSyntaxException> {
    if let Some(tag) = raw.strip_prefix('#') {
        let id = crate::world::data_pack::normalize_function_id(tag);
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        match world.data_packs.function_tag(&id) {
            Some(list) => Ok(list),
            None => Err(simple(fmt_msg(
                "arguments.function.tag.unknown",
                "Unknown function tag '%s'",
                &[id],
            ))),
        }
    } else {
        let id = crate::world::data_pack::normalize_function_id(raw);
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        if world.data_packs.get_function(&id).is_some() {
            Ok(vec![id])
        } else {
            Err(simple(fmt_msg(
                "commands.function.unknown",
                "Unknown function %s",
                &[id],
            )))
        }
    }
}

/// Exécute une ligne de commande dans le contexte du traceur et renvoie son
/// résultat ou le message d'erreur Vanilla (`CommandSyntaxException.message`).
fn debug_trace_dispatch(app: &mut App, command: &str) -> Result<i32, String> {
    let command = normalize_command(command);
    let d = dispatcher();
    let mut parse = d.parse(&command);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        d.execute(app, &mut parse)
    }));
    // Les messages émis par la commande passent par `sendSystemMessage` du
    // traceur (`[M]`), avant `onReturn`.
    for segments in parse
        .context
        .feedback
        .iter()
        .chain(parse.context.system_feedback.iter())
    {
        let text = components::to_plain_text(segments);
        debug_trace_with(|trace| trace.on_message(&text));
    }
    match outcome {
        Ok(Ok(count)) => Ok(count),
        Ok(Err(e)) => Err(e.message),
        Err(_) => Err(msg(
            "command.failed",
            "An unexpected error occurred trying to execute that command",
        )),
    }
}

/// Exécute récursivement les lignes d'une fonction sous trace et renvoie le
/// nombre de commandes exécutées (`ExecutionContext.runTopCommand`).
fn debug_trace_execute_entries(app: &mut App, commands: &[String], depth: u32) -> i32 {
    let max_command_chain = app
        .game_rules
        .get("maxCommandChainLength")
        .clamp(0, i64::from(i32::MAX)) as i32;
    let mut executed = 0;
    for command in commands {
        if executed >= max_command_chain {
            break;
        }
        debug_trace_with(|trace| trace.on_command(depth, command));
        app.command_function_call = None;
        app.command_function_depth = Some(depth);
        debug_trace_with(|trace| {
            app.command_function_call = Some(trace.call_id);
        });
        app.function_return_abort = None;
        let result = debug_trace_dispatch(app, command);
        match result {
            Ok(count) => debug_trace_with(|trace| trace.on_return(depth, command, count)),
            Err(message) => debug_trace_with(|trace| trace.on_error(depth, &message)),
        }
        executed += 1;
        let abort = app.function_return_abort.take();
        app.command_function_call = None;
        app.command_function_depth = None;

        // `nestedCalls` vides → sinon ajoutés en tête de file : les appels
        // `/function` de la ligne sont traités à la profondeur +1.
        for (targets, call_depth) in debug_trace_take_pending() {
            for id in targets {
                if executed >= max_command_chain {
                    break;
                }
                // Entrée `FunctionEntry` comptée par `runTopCommand`.
                executed += 1;
                let function = app
                    .world
                    .lock()
                    .ok()
                    .and_then(|world| world.data_packs.get_function(&id).cloned());
                match function {
                    Some(function) => {
                        debug_trace_with(|trace| {
                            trace.on_call(call_depth, &id, function.commands.len() as i32);
                            // Le nouvel appel garde le même `call_id` (même
                            // `ExecutionContext`), seule la profondeur change.
                            trace.pending_calls.clear();
                        });
                        executed += debug_trace_execute_entries(app, &function.commands, call_depth + 1);
                    }
                    None => {
                        debug_trace_with(|trace| trace.on_call(call_depth, &id, -1));
                    }
                }
            }
        }
        // `/return` : abandonne la profondeur courante (et au-delà) sans
        // toucher aux appelants (`abortCurrentDepth`).
        if let Some((_, abort_depth)) = abort {
            if abort_depth <= depth {
                break;
            }
        }
    }
    executed
}

/// Horodatage `yyyy-MM-dd_HH.mm.ss` (`Util.getFilenameFormattedDateTime`).
fn debug_trace_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // `LocalDate.ofEpochDay` (Howard Hinnant), identique à `saves::timestamp`.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}_{h:02}.{m:02}.{s:02}")
}

fn exec_debug_function(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    // `ExecutionContext` déjà ouvert : une trace imbriquée rapporte
    // `NO_RECURSIVE_TRACES` au traceur (`ServerFunctionManager.execute`).
    if debug_trace_active() {
        let depth = app.command_function_depth.unwrap_or(0);
        let message = msg(
            "commands.debug.function.noRecursion",
            "Can't trace from inside of function",
        );
        debug_trace_with(|trace| trace.on_error(depth, &message));
        return Ok(0);
    }
    let raw = arg_str(ctx, "name").unwrap_or_default();
    let targets = resolve_debug_function_targets(app, &raw)?;

    // Fonctions résolues avant d'ouvrir la trace (`FunctionArgument`).
    let functions: Vec<(String, Vec<String>)> = {
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        targets
            .iter()
            .filter_map(|id| {
                world
                    .data_packs
                    .get_function(id)
                    .map(|f| (id.clone(), f.commands.clone()))
            })
            .collect()
    };

    // Identifiant d'appel hors file du monde (aucun chevauchement avec les
    // appels planifiés par `DataPackRegistry`).
    let call_id = u64::MAX;
    DEBUG_TRACE.with(|slot| {
        *slot.borrow_mut() = Some(DebugTrace::new(call_id));
    });
    let _guard = DebugTraceGuard;
    let mut total = 0i32;
    for (id, commands) in &functions {
        debug_trace_with(|trace| {
            trace.reset_tracer();
            trace.output.push_str(id);
            trace.output.push('\n');
        });
        total = total.saturating_add(debug_trace_execute_entries(app, commands, 0));
    }
    let trace_content = debug_trace_with(|trace| std::mem::take(&mut trace.output));

    // Écriture du fichier (`MinecraftServer.getFile("debug")`).
    let timestamp = debug_trace_timestamp();
    let filename = format!("debug-trace-{timestamp}.txt");
    let base = match app.world_dir.as_deref() {
        Some(dir) => crate::saves::world_path(dir),
        None => crate::saves::saves_root(),
    };
    let dir = base.join("debug");
    let written = std::fs::create_dir_all(&dir).and_then(|_| {
        std::fs::write(dir.join(&filename), trace_content.as_bytes())
    });
    if let Err(e) = written {
        eprintln!("Tracing failed: {e}");
        let failed = msg(
            "commands.debug.function.traceFailed",
            "Failed to trace function",
        );
        ctx.feedback
            .push(vec![TextSegment::new(failed, Some(components::RED))]);
    }

    if targets.len() == 1 {
        success(
            ctx,
            fmt_msg(
                "commands.debug.function.success.single",
                "Traced %s command(s) from function '%s' to output file %s",
                &[
                    total.to_string(),
                    targets[0].clone(),
                    filename.clone(),
                ],
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.debug.function.success.multiple",
                "Traced %s command(s) from %s functions to output file %s",
                &[
                    total.to_string(),
                    targets.len().to_string(),
                    filename.clone(),
                ],
            ),
        );
    }
    Ok(total)
}

fn exec_debug_start(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if app.debug_profiler.is_some() {
        return Err(simple(msg(
            "commands.debug.alreadyRunning",
            "The tick profiler is already started",
        )));
    }
    let ticks = app
        .world
        .lock()
        .map(|world| world.ticks.now() as i64)
        .unwrap_or(0);
    app.debug_profiler = Some((std::time::Instant::now(), ticks));
    // `DebugCommand.start` : `sendSuccess(..., true)` et code de retour 0.
    success(ctx, msg("commands.debug.started", "Started tick profiling"));
    Ok(0)
}

fn exec_debug_stop(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let Some((started, start_ticks)) = app.debug_profiler.take() else {
        return Err(simple(msg(
            "commands.debug.notRunning",
            "The tick profiler hasn't started",
        )));
    };
    let end_ticks = app
        .world
        .lock()
        .map(|world| world.ticks.now() as i64)
        .unwrap_or(start_ticks);
    // `ProfileResults` : durée murale en secondes, nombre de ticks écoulés,
    // moyenne de ticks par seconde (`d1 = tickDuration / d0`).
    let seconds = started.elapsed().as_secs_f64();
    let tick_duration = (end_ticks - start_ticks).max(0);
    let tps = if seconds > 0.0 {
        tick_duration as f64 / seconds
    } else {
        0.0
    };
    success(
        ctx,
        fmt_msg(
            "commands.debug.stopped",
            "Stopped tick profiling after %s seconds and %s ticks (%s ticks per second)",
            &[
                format!("{:.2}", seconds),
                tick_duration.to_string(),
                format!("{:.2}", tps),
            ],
        ),
    );
    Ok(tps as i32)
}

// ── Scoreboard ───────────────────────────────────────────────────────────────

/// Cible scoreboard : `@p`/`@s`/`@a`/`@r` = joueur local, sinon nom brut
/// (les entités non-joueurs gardent leur nom Vanilla).
fn scoreboard_target(app: &App, raw: &str) -> String {
    match raw {
        "@p" | "@s" | "@a" | "@r" => app.player_name.clone(),
        other => other.to_string(),
    }
}

fn unknown_objective(name: &str) -> CommandSyntaxException {
    simple(fmt_msg(
        "commands.scoreboard.objectiveNotFound",
        "Unknown objective '%s'",
        &[name.to_string()],
    ))
}

fn exec_scoreboard_objectives_add(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("objective").unwrap_or("").to_string();
    let criterion_name = ctx.word("criterion").unwrap_or("").to_string();
    let Some(criterion) = ScoreboardCriterion::from_name(&criterion_name) else {
        return Err(simple(fmt_msg(
            "commands.scoreboard.objectives.add.unknownCriteria",
            "Unknown criterion '%s'",
            &[criterion_name],
        )));
    };
    let display = ctx
        .word("displayName")
        .map(str::to_string)
        .unwrap_or_else(|| name.clone());
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    if !world.scoreboard.add_objective(&name, criterion, &display) {
        return Err(simple(msg(
            "commands.scoreboard.objectives.add.duplicate",
            "An objective already exists by that name",
        )));
    }
    Ok(1)
}

fn exec_scoreboard_objectives_remove(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("objective").unwrap_or("").to_string();
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    if !world.scoreboard.remove_objective(&name) {
        return Err(unknown_objective(&name));
    }
    Ok(1)
}

fn exec_scoreboard_objectives_list(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let names = match app.world.lock() {
        Ok(world) => world.scoreboard.objective_names(),
        Err(_) => return Err(simple("World unavailable")),
    };
    for name in &names {
        info(ctx, name.clone());
    }
    Ok(names.len() as i32)
}

fn exec_scoreboard_setdisplay(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let slot_name = ctx.word("slot").unwrap_or("").to_string();
    let Some(slot) = DisplaySlot::from_name(&slot_name) else {
        return Err(simple(fmt_msg(
            "commands.scoreboard.displaySlot.invalid",
            "Invalid display slot '%s'",
            &[slot_name],
        )));
    };
    let objective = ctx.word("objective").map(str::to_string);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    match objective {
        Some(objective) => {
            if world.scoreboard.objective(&objective).is_none() {
                return Err(unknown_objective(&objective));
            }
            world.scoreboard.set_display(slot, objective);
        }
        // `setdisplay <slot>` sans objectif : emplacement vidé (Vanilla).
        None => world.scoreboard.clear_display(&slot),
    }
    Ok(1)
}

fn exec_scoreboard_players_set(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = scoreboard_target(app, ctx.word("targets").unwrap_or(""));
    let objective = ctx.word("objective").unwrap_or("").to_string();
    let score = ctx.int("score").unwrap_or(0);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    if !world.scoreboard.set_score(&objective, &target, score) {
        return Err(unknown_objective(&objective));
    }
    Ok(1)
}

fn exec_scoreboard_players_get(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = scoreboard_target(app, ctx.word("targets").unwrap_or(""));
    let objective = ctx.word("objective").unwrap_or("").to_string();
    let score = match app.world.lock() {
        Ok(world) => world.scoreboard.get_score(&objective, &target),
        Err(_) => return Err(simple("World unavailable")),
    };
    match score {
        Some(score) => {
            info(ctx, format!("{target} has {score} [{objective}]"));
            Ok(1)
        }
        None => Err(unknown_objective(&objective)),
    }
}

fn exec_scoreboard_players_add(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = scoreboard_target(app, ctx.word("targets").unwrap_or(""));
    let objective = ctx.word("objective").unwrap_or("").to_string();
    let delta = ctx.int("score").unwrap_or(0);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    match world.scoreboard.add_score(&objective, &target, delta) {
        Some(_) => Ok(1),
        None => Err(unknown_objective(&objective)),
    }
}

fn exec_scoreboard_players_remove(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = scoreboard_target(app, ctx.word("targets").unwrap_or(""));
    let objective = ctx.word("objective").unwrap_or("").to_string();
    let delta = ctx.int("score").unwrap_or(0);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    match world.scoreboard.remove_score(&objective, &target, delta) {
        Some(_) => Ok(1),
        None => Err(unknown_objective(&objective)),
    }
}

fn exec_scoreboard_players_reset(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = scoreboard_target(app, ctx.word("targets").unwrap_or(""));
    let objective = ctx.word("objective").map(str::to_string);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let removed = match objective {
        Some(objective) => {
            if world.scoreboard.objective(&objective).is_none() {
                return Err(unknown_objective(&objective));
            }
            world.scoreboard.reset_score(&objective, &target)
        }
        None => world.scoreboard.reset_entity(&target) > 0,
    };
    if !removed {
        return Err(simple(format!("Could not find score for {target}")));
    }
    Ok(1)
}

fn exec_scoreboard_players_enable(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = scoreboard_target(app, ctx.word("targets").unwrap_or(""));
    let objective = ctx.word("objective").unwrap_or("").to_string();
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(obj) = world.scoreboard.objectives.get(&objective) else {
        return Err(unknown_objective(&objective));
    };
    if !matches!(obj.criterion, ScoreboardCriterion::Trigger) {
        return Err(simple(msg(
            "commands.scoreboard.players.enable.invalid",
            "Enable only works on trigger-objectives",
        )));
    }
    let display = if obj.display_name.is_empty() {
        objective.clone()
    } else {
        obj.display_name.clone()
    };
    match world.scoreboard.enable_trigger(&objective, &target) {
        Some(true) => {
            success(
                ctx,
                fmt_msg(
                    "commands.scoreboard.players.enable.success.single",
                    "Enabled trigger %s for %s",
                    &[display, target],
                ),
            );
            Ok(1)
        }
        _ => Err(simple(msg(
            "commands.scoreboard.players.enable.failed",
            "Nothing changed. That trigger is already enabled",
        ))),
    }
}

fn exec_scoreboard_players_list(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let target = ctx.word("targets").map(|raw| scoreboard_target(app, raw));
    let Ok(world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    match target {
        Some(target) => {
            let scores = world.scoreboard.objectives_with_score(&target);
            for (objective, score) in &scores {
                info(ctx, format!("{target}: {score} [{objective}]"));
            }
            Ok(scores.len() as i32)
        }
        None => {
            let mut entities: Vec<String> = world
                .scoreboard
                .objectives
                .values()
                .flat_map(|objective| objective.scores.keys().cloned())
                .collect();
            entities.sort();
            entities.dedup();
            info(ctx, format!("{} tracked entities", entities.len()));
            Ok(entities.len() as i32)
        }
    }
}

// ── /bossbar (BossBarCommands) ──────────────────────────────────────────────

/// `BossBarCommands.ERROR_DOESNT_EXIST` (`BossBarCommands.getBossBar`).
pub(crate) fn bossbar_unknown_error(id: &str) -> CommandSyntaxException {
    simple(fmt_msg(
        "commands.bossbar.unknown",
        "No bossbar exists with the ID '%s'",
        &[id.to_string()],
    ))
}

/// Texte brut d'un argument `ComponentArgument` (nom de barre de boss).
fn bossbar_component_text(raw: &str) -> String {
    crate::command::components::to_plain_text(&crate::command::components::from_json_str(raw))
}

fn bossbar_arg_id(ctx: &Context) -> String {
    ctx.word("id").unwrap_or("").to_string()
}

fn exec_bossbar_add(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let raw_name = ctx.word("name").unwrap_or("").to_string();
    let name = bossbar_component_text(&raw_name);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    if !world.custom_bossbars.create(&id, name) {
        return Err(simple(fmt_msg(
            "commands.bossbar.create.failed",
            "A bossbar already exists with the ID '%s'",
            &[id],
        )));
    }
    let display = world
        .custom_bossbars
        .get(&id)
        .map(|bar| bar.display_name())
        .unwrap_or_default();
    let count = world.custom_bossbars.len() as i32;
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.create.success",
            "Created custom bossbar %s",
            &[display],
        ),
    );
    Ok(count)
}

fn exec_bossbar_remove(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(removed) = world.custom_bossbars.remove(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    let display = removed.display_name();
    let count = world.custom_bossbars.len() as i32;
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.remove.success",
            "Removed custom bossbar %s",
            &[display],
        ),
    );
    Ok(count)
}

fn exec_bossbar_list(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let Ok(world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let count = world.custom_bossbars.len();
    if count == 0 {
        info(
            ctx,
            msg(
                "commands.bossbar.list.bars.none",
                "There are no custom bossbars active",
            ),
        );
        return Ok(0);
    }
    let names: Vec<String> = world
        .custom_bossbars
        .iter()
        .map(|bar| bar.display_name())
        .collect();
    info(
        ctx,
        fmt_msg(
            "commands.bossbar.list.bars.some",
            "There are %s custom bossbar(s) active: %s",
            &[count.to_string(), names.join(", ")],
        ),
    );
    Ok(count as i32)
}

fn exec_bossbar_set_name(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let raw_name = ctx.word("name").unwrap_or("").to_string();
    let name = bossbar_component_text(&raw_name);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if bar.name == name {
        return Err(simple(msg(
            "commands.bossbar.set.name.unchanged",
            "Nothing changed. That's already the name of this bossbar",
        )));
    }
    bar.set_name(name);
    let display = bar.display_name();
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.set.name.success",
            "Custom bossbar %s has been renamed",
            &[display],
        ),
    );
    Ok(0)
}

fn exec_bossbar_set_color(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let color = crate::entity::boss::BossBarColor::by_name(&ctx.last_node_name);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if bar.color == color {
        return Err(simple(msg(
            "commands.bossbar.set.color.unchanged",
            "Nothing changed. That's already the color of this bossbar",
        )));
    }
    bar.set_color(color);
    let display = bar.display_name();
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.set.color.success",
            "Custom bossbar %s has changed color",
            &[display],
        ),
    );
    Ok(0)
}

fn exec_bossbar_set_style(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let overlay = crate::entity::boss::BossBarOverlay::by_name(&ctx.last_node_name);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if bar.overlay == overlay {
        return Err(simple(msg(
            "commands.bossbar.set.style.unchanged",
            "Nothing changed. That's already the style of this bossbar",
        )));
    }
    bar.set_overlay(overlay);
    let display = bar.display_name();
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.set.style.success",
            "Custom bossbar %s has changed style",
            &[display],
        ),
    );
    Ok(0)
}

fn exec_bossbar_set_value(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let value = ctx.int("value").unwrap_or(0);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if bar.value == value {
        return Err(simple(msg(
            "commands.bossbar.set.value.unchanged",
            "Nothing changed. That's already the value of this bossbar",
        )));
    }
    bar.set_value(value);
    let display = bar.display_name();
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.set.value.success",
            "Custom bossbar %s has changed value to %s",
            &[display, value.to_string()],
        ),
    );
    Ok(value)
}

fn exec_bossbar_set_max(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let max = ctx.int("max").unwrap_or(1);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if bar.max == max {
        return Err(simple(msg(
            "commands.bossbar.set.max.unchanged",
            "Nothing changed. That's already the max of this bossbar",
        )));
    }
    bar.set_max(max);
    let display = bar.display_name();
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.set.max.success",
            "Custom bossbar %s has changed maximum to %s",
            &[display, max.to_string()],
        ),
    );
    Ok(max)
}

fn exec_bossbar_set_visible(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let visible = ctx.bool("visible").unwrap_or(false);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if bar.visible == visible {
        let (key, fallback) = if visible {
            (
                "commands.bossbar.set.visibility.unchanged.visible",
                "Nothing changed. The bossbar is already visible",
            )
        } else {
            (
                "commands.bossbar.set.visibility.unchanged.hidden",
                "Nothing changed. The bossbar is already hidden",
            )
        };
        return Err(simple(msg(key, fallback)));
    }
    bar.set_visible(visible);
    let display = bar.display_name();
    let (key, fallback) = if visible {
        (
            "commands.bossbar.set.visible.success.visible",
            "Custom bossbar %s is now visible",
        )
    } else {
        (
            "commands.bossbar.set.visible.success.hidden",
            "Custom bossbar %s is now hidden",
        )
    };
    success(ctx, fmt_msg(key, fallback, &[display]));
    Ok(0)
}

fn exec_bossbar_set_players(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    // `set <id> players [<targets>]` : sans cible, ensemble vide ; sinon
    // `EntityArgument.players()` résolu sur le joueur local uniquement.
    let targets: Vec<String> = match ctx.word("targets").map(str::to_string) {
        Some(raw) => {
            // `EntityArgument.players()` : @e est interdit ; @r tire le joueur
            // local (seul joueur du moteur).
            if raw == "@e" || !(is_self(app, ctx, &raw) || raw == "@r") {
                return Err(simple(msg(
                    "argument.entity.notfound.player",
                    "No player was found",
                )));
            }
            vec![app.player_name.clone()]
        }
        None => Vec::new(),
    };
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if !bar.set_players(&targets) {
        return Err(simple(msg(
            "commands.bossbar.set.players.unchanged",
            "Nothing changed. Those players are already on the bossbar with nobody to add or remove",
        )));
    }
    let display = bar.display_name();
    let count = bar.players.len() as i32;
    if bar.players.is_empty() {
        success(
            ctx,
            fmt_msg(
                "commands.bossbar.set.players.success.none",
                "Custom bossbar %s no longer has any players",
                &[display],
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.bossbar.set.players.success.some",
                "Custom bossbar %s now has %s player(s): %s",
                &[display, count.to_string(), targets.join(", ")],
            ),
        );
    }
    Ok(count)
}

fn bossbar_report_players(ctx: &mut Context, display: &str, bar: &CustomBossBar) -> i32 {
    let count = bar.players.len();
    if count == 0 {
        success(
            ctx,
            fmt_msg(
                "commands.bossbar.get.players.none",
                "Custom bossbar %s has no players currently online",
                &[display.to_string()],
            ),
        );
    } else {
        let list = bar.player_names().join(", ");
        success(
            ctx,
            fmt_msg(
                "commands.bossbar.get.players.some",
                "Custom bossbar %s has %s player(s) currently online: %s",
                &[display.to_string(), count.to_string(), list],
            ),
        );
    }
    count as i32
}

/// Résout le joueur local unique pour `players … <targets>` (extension) ;
/// même validation que `EntityArgument.players()` du moteur.
fn bossbar_player_target(app: &App, ctx: &Context) -> Result<String, CommandSyntaxException> {
    let raw = ctx.word("targets").unwrap_or("").to_string();
    if raw == "@e" || !(is_self(app, ctx, &raw) || raw == "@r") {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    Ok(app.player_name.clone())
}

fn exec_bossbar_players_get(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let Ok(world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    let display = bar.display_name();
    Ok(bossbar_report_players(ctx, &display, bar))
}

fn exec_bossbar_players_add(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let player = bossbar_player_target(app, ctx)?;
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if !bar.add_player(&player) {
        return Err(simple(msg(
            "commands.bossbar.set.players.unchanged",
            "Nothing changed. Those players are already on the bossbar with nobody to add or remove",
        )));
    }
    let display = bar.display_name();
    let count = bar.players.len() as i32;
    let list = bar.player_names().join(", ");
    success(
        ctx,
        fmt_msg(
            "commands.bossbar.set.players.success.some",
            "Custom bossbar %s now has %s player(s): %s",
            &[display, count.to_string(), list],
        ),
    );
    Ok(count)
}

fn exec_bossbar_players_remove(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let player = bossbar_player_target(app, ctx)?;
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get_mut(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    if !bar.remove_player(&player) {
        return Err(simple(msg(
            "commands.bossbar.set.players.unchanged",
            "Nothing changed. Those players are already on the bossbar with nobody to add or remove",
        )));
    }
    let display = bar.display_name();
    let count = bar.players.len() as i32;
    if count == 0 {
        success(
            ctx,
            fmt_msg(
                "commands.bossbar.set.players.success.none",
                "Custom bossbar %s no longer has any players",
                &[display],
            ),
        );
    } else {
        let list = bar.player_names().join(", ");
        success(
            ctx,
            fmt_msg(
                "commands.bossbar.set.players.success.some",
                "Custom bossbar %s now has %s player(s): %s",
                &[display, count.to_string(), list],
            ),
        );
    }
    Ok(count)
}

fn exec_bossbar_get(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let id = bossbar_arg_id(ctx);
    let field = ctx.last_node_name.clone();
    let Ok(world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(bar) = world.custom_bossbars.get(&id) else {
        return Err(bossbar_unknown_error(&id));
    };
    let display = bar.display_name();
    match field.as_str() {
        "value" => {
            let value = bar.value;
            success(
                ctx,
                fmt_msg(
                    "commands.bossbar.get.value",
                    "Custom bossbar %s has a value of %s",
                    &[display, value.to_string()],
                ),
            );
            Ok(value)
        }
        "max" => {
            let max = bar.max;
            success(
                ctx,
                fmt_msg(
                    "commands.bossbar.get.max",
                    "Custom bossbar %s has a maximum of %s",
                    &[display, max.to_string()],
                ),
            );
            Ok(max)
        }
        "visible" => {
            if bar.visible {
                success(
                    ctx,
                    fmt_msg(
                        "commands.bossbar.get.visible.visible",
                        "Custom bossbar %s is currently shown",
                        &[display],
                    ),
                );
                Ok(1)
            } else {
                success(
                    ctx,
                    fmt_msg(
                        "commands.bossbar.get.visible.hidden",
                        "Custom bossbar %s is currently hidden",
                        &[display],
                    ),
                );
                Ok(0)
            }
        }
        "players" => Ok(bossbar_report_players(ctx, &display, bar)),
        _ => Err(simple("Unknown bossbar query")),
    }
}

// ── Team ────────────────────────────────────────────────────────────────────

/// `team.notFound` (`TeamArgument.getTeam`).
fn team_not_found(name: &str) -> CommandSyntaxException {
    simple(fmt_msg(
        "team.notFound",
        "Unknown team '%s'",
        &[name.to_string()],
    ))
}

/// Texte brut d'un argument `ComponentArgument` (composant JSON 1.20.1).
fn team_component_text(raw: &str) -> String {
    crate::command::components::to_plain_text(&crate::command::components::from_json_str(raw))
}

/// `ScoreHolderArgument.getNamesWithDefaultWildcard` : sélecteurs `@s`/`@p`/
/// `@a`/`@r`/`*` → joueur local ; noms/`a,b` séparés par des virgules.
/// Limite du moteur : un seul joueur local (pas de second joueur à nommer).
fn team_member_names(raw: &str, player_name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        match part {
            "@s" | "@p" | "@a" | "@r" | "*" => out.push(player_name.to_string()),
            other => out.push(other.to_string()),
        }
    }
    out
}

fn exec_team_list(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let Ok(world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    if world.scoreboard.teams.is_empty() {
        info(
            ctx,
            msg("commands.team.list.teams.empty", "There are no teams"),
        );
        return Ok(0);
    }
    let mut teams: Vec<&crate::world::scoreboard::Team> =
        world.scoreboard.teams.values().collect();
    teams.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<String> = teams.iter().map(|t| t.formatted_display_name()).collect();
    info(
        ctx,
        fmt_msg(
            "commands.team.list.teams.success",
            "There are %s team(s): %s",
            &[names.len().to_string(), names.join(", ")],
        ),
    );
    Ok(names.len() as i32)
}

fn exec_team_list_members(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let Ok(world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team(&name) else {
        return Err(team_not_found(&name));
    };
    let formatted = team.formatted_display_name();
    if team.members.is_empty() {
        info(
            ctx,
            fmt_msg(
                "commands.team.list.members.empty",
                "There are no members on team %s",
                &[formatted],
            ),
        );
        return Ok(0);
    }
    let mut members = team.members.clone();
    members.sort();
    info(
        ctx,
        fmt_msg(
            "commands.team.list.members.success",
            "Team %s has %s member(s): %s",
            &[
                formatted,
                members.len().to_string(),
                members.join(", "),
            ],
        ),
    );
    Ok(members.len() as i32)
}

fn exec_team_add(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let display = ctx
        .word("displayName")
        .map(team_component_text)
        .unwrap_or_else(|| name.clone());
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    if world.scoreboard.team(&name).is_some() {
        return Err(simple(msg(
            "commands.team.add.duplicate",
            "A team already exists by that name",
        )));
    }
    let team = crate::world::scoreboard::Team {
        name: name.clone(),
        display_name: display,
        ..Default::default()
    };
    let formatted = team.formatted_display_name();
    world.scoreboard.add_team(team);
    let count = world.scoreboard.teams.len() as i32;
    success(
        ctx,
        fmt_msg(
            "commands.team.add.success",
            "Created team %s",
            &[formatted],
        ),
    );
    Ok(count)
}

fn exec_team_remove(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.remove_team(&name) else {
        return Err(team_not_found(&name));
    };
    let count = world.scoreboard.teams.len() as i32;
    success(
        ctx,
        fmt_msg(
            "commands.team.remove.success",
            "Removed team %s",
            &[team.formatted_display_name()],
        ),
    );
    Ok(count)
}

fn exec_team_empty(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team(&name) else {
        return Err(team_not_found(&name));
    };
    let members = team.members.clone();
    let formatted = team.formatted_display_name();
    if members.is_empty() {
        return Err(simple(msg(
            "commands.team.empty.unchanged",
            "Nothing changed. That team is already empty",
        )));
    }
    for member in &members {
        world.scoreboard.remove_player_from_team(member);
    }
    success(
        ctx,
        fmt_msg(
            "commands.team.empty.success",
            "Removed %s member(s) from team %s",
            &[members.len().to_string(), formatted],
        ),
    );
    Ok(members.len() as i32)
}

fn team_join(
    app: &mut App,
    ctx: &mut Context,
    name: &str,
    members: &[String],
) -> Result<i32, CommandSyntaxException> {
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team(name) else {
        return Err(team_not_found(name));
    };
    let formatted = team.formatted_display_name();
    for member in members {
        world.scoreboard.add_player_to_team(member, name);
    }
    if members.len() == 1 {
        success(
            ctx,
            fmt_msg(
                "commands.team.join.success.single",
                "Added %s to team %s",
                &[members[0].clone(), formatted],
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.team.join.success.multiple",
                "Added %s members to team %s",
                &[members.len().to_string(), formatted],
            ),
        );
    }
    Ok(members.len() as i32)
}

fn exec_team_join_self(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let member = app.player_name.clone();
    team_join(app, ctx, &name, std::slice::from_ref(&member))
}

fn exec_team_join(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let raw = ctx.word("members").unwrap_or("").to_string();
    let members = team_member_names(&raw, &app.player_name.clone());
    team_join(app, ctx, &name, &members)
}

fn exec_team_leave(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = ctx.word("members").unwrap_or("").to_string();
    let members = team_member_names(&raw, &app.player_name.clone());
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    for member in &members {
        world.scoreboard.remove_player_from_team(member);
    }
    if members.len() == 1 {
        success(
            ctx,
            fmt_msg(
                "commands.team.leave.success.single",
                "Removed %s from any team",
                &[members[0].clone()],
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.team.leave.success.multiple",
                "Removed %s members from any team",
                &[members.len().to_string()],
            ),
        );
    }
    Ok(members.len() as i32)
}

fn exec_team_modify_collision(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let Some(rule) = crate::world::scoreboard::CollisionRule::by_name(&ctx.last_node_name) else {
        return Err(simple("Incorrect argument for command"));
    };
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    if team.collision_rule == rule {
        return Err(simple(msg(
            "commands.team.option.collisionRule.unchanged",
            "Nothing changed. Collision rule is already that value",
        )));
    }
    team.collision_rule = rule;
    let formatted = team.formatted_display_name();
    success(
        ctx,
        fmt_msg(
            "commands.team.option.collisionRule.success",
            "Collision rule for team %s is now \"%s\"",
            &[formatted, rule.display_name()],
        ),
    );
    Ok(0)
}

/// `/team modify <team> color <value>` (`TeamCommand.setColor` +
/// `ColorArgument.color`) : 16 couleurs `ChatFormatting` + `reset`.
fn exec_team_modify_color(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    use crate::world::scoreboard::{chat_color_by_name, is_reset_color};
    let name = ctx.word("team").unwrap_or("").to_string();
    let value = ctx.word("value").unwrap_or("").to_string();
    let Some(color) = chat_color_by_name(&value) else {
        return Err(simple(fmt_msg(
            "argument.color.invalid",
            "Unknown color '%s'",
            &[value],
        )));
    };
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    let new_is_reset = color == "reset";
    let unchanged = if new_is_reset {
        is_reset_color(&team.color)
    } else {
        !is_reset_color(&team.color) && chat_color_by_name(&team.color) == Some(color)
    };
    if unchanged {
        return Err(simple(msg(
            "commands.team.option.color.unchanged",
            "Nothing changed. That team already has that color",
        )));
    }
    team.color = if new_is_reset {
        String::new()
    } else {
        color.to_string()
    };
    let formatted = team.formatted_display_name();
    success(
        ctx,
        fmt_msg(
            "commands.team.option.color.success",
            "Updated the color for team %s to %s",
            &[formatted, color.to_string()],
        ),
    );
    Ok(0)
}

/// `/team modify <team> friendlyFire <true|false>` (`setFriendlyFire`).
fn exec_team_modify_friendly_fire(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let allowed = ctx.bool("allowed").unwrap_or(false);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    if team.friendly_fire == allowed {
        let (key, fallback) = if allowed {
            (
                "commands.team.option.friendlyfire.alreadyEnabled",
                "Nothing changed. Friendly fire is already enabled for that team",
            )
        } else {
            (
                "commands.team.option.friendlyfire.alreadyDisabled",
                "Nothing changed. Friendly fire is already disabled for that team",
            )
        };
        return Err(simple(msg(key, fallback)));
    }
    team.friendly_fire = allowed;
    let formatted = team.formatted_display_name();
    let (key, fallback) = if allowed {
        (
            "commands.team.option.friendlyfire.enabled",
            "Enabled friendly fire for team %s",
        )
    } else {
        (
            "commands.team.option.friendlyfire.disabled",
            "Disabled friendly fire for team %s",
        )
    };
    success(ctx, fmt_msg(key, fallback, &[formatted]));
    Ok(0)
}

/// `/team modify <team> seeFriendlyInvisibles <true|false>` (`setFriendlySight`).
fn exec_team_modify_see_friendly_invisibles(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let allowed = ctx.bool("allowed").unwrap_or(false);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    if team.see_friendly_invisibles == allowed {
        let (key, fallback) = if allowed {
            (
                "commands.team.option.seeFriendlyInvisibles.alreadyEnabled",
                "Nothing changed. That team can already see invisible teammates",
            )
        } else {
            (
                "commands.team.option.seeFriendlyInvisibles.alreadyDisabled",
                "Nothing changed. That team already can't see invisible teammates",
            )
        };
        return Err(simple(msg(key, fallback)));
    }
    team.see_friendly_invisibles = allowed;
    let formatted = team.formatted_display_name();
    let (key, fallback) = if allowed {
        (
            "commands.team.option.seeFriendlyInvisibles.enabled",
            "Team %s can now see invisible teammates",
        )
    } else {
        (
            "commands.team.option.seeFriendlyInvisibles.disabled",
            "Team %s can no longer see invisible teammates",
        )
    };
    success(ctx, fmt_msg(key, fallback, &[formatted]));
    Ok(0)
}

/// `/team modify <team> nametagVisibility <always|never|hideForOtherTeams|
/// hideForOwnTeam>` (`setNametagVisibility`).
fn exec_team_modify_nametag_visibility(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    use crate::world::scoreboard::Visibility;
    let name = ctx.word("team").unwrap_or("").to_string();
    let Some(visibility) = Visibility::by_name(&ctx.last_node_name) else {
        return Err(simple("Incorrect argument for command"));
    };
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    if team.nametag_visibility == visibility {
        return Err(simple(msg(
            "commands.team.option.nametagVisibility.unchanged",
            "Nothing changed. Nametag visibility is already that value",
        )));
    }
    team.nametag_visibility = visibility;
    let formatted = team.formatted_display_name();
    success(
        ctx,
        fmt_msg(
            "commands.team.option.nametagVisibility.success",
            "Nametag visibility for team %s is now \"%s\"",
            &[formatted, visibility.display_name()],
        ),
    );
    Ok(0)
}

/// `/team modify <team> deathMessageVisibility <always|never|
/// hideForOtherTeams|hideForOwnTeam>` (`setDeathMessageVisibility`).
fn exec_team_modify_death_message_visibility(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    use crate::world::scoreboard::Visibility;
    let name = ctx.word("team").unwrap_or("").to_string();
    let Some(visibility) = Visibility::by_name(&ctx.last_node_name) else {
        return Err(simple("Incorrect argument for command"));
    };
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    if team.death_message_visibility == visibility {
        return Err(simple(msg(
            "commands.team.option.deathMessageVisibility.unchanged",
            "Nothing changed. Death message visibility is already that value",
        )));
    }
    team.death_message_visibility = visibility;
    let formatted = team.formatted_display_name();
    success(
        ctx,
        fmt_msg(
            "commands.team.option.deathMessageVisibility.success",
            "Death message visibility for team %s is now \"%s\"",
            &[formatted, visibility.display_name()],
        ),
    );
    Ok(0)
}

fn exec_team_modify_display_name(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let display = team_component_text(ctx.word("displayName").unwrap_or(""));
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    if team.display_name == display {
        return Err(simple(msg(
            "commands.team.option.name.unchanged",
            "Nothing changed. That team already has that name",
        )));
    }
    team.display_name = display;
    let formatted = team.formatted_display_name();
    success(
        ctx,
        fmt_msg(
            "commands.team.option.name.success",
            "Updated the name of team %s",
            &[formatted],
        ),
    );
    Ok(0)
}

fn exec_team_modify_prefix(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let prefix = team_component_text(ctx.word("prefix").unwrap_or(""));
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    team.prefix = prefix.clone();
    success(
        ctx,
        fmt_msg(
            "commands.team.option.prefix.success",
            "Team prefix set to %s",
            &[prefix],
        ),
    );
    Ok(1)
}

fn exec_team_modify_suffix(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let name = ctx.word("team").unwrap_or("").to_string();
    let suffix = team_component_text(ctx.word("suffix").unwrap_or(""));
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(team) = world.scoreboard.team_mut(&name) else {
        return Err(team_not_found(&name));
    };
    team.suffix = suffix.clone();
    success(
        ctx,
        fmt_msg(
            "commands.team.option.suffix.success",
            "Team suffix set to %s",
            &[suffix],
        ),
    );
    Ok(1)
}

// ─────────────────────────── Entrée du chat ──────────────────────────────────

/// Normalise une commande comme `ChatScreen.normalizeChatMessage` :
/// espaces multiples réduits à un seul (espaces de tête retirés), puis `/`
/// retiré s'il est présent.
// ─────────────────────── /experience (`/xp`) ───────────────────────────────

/// Type d'expérience de la sous-commande courante (`ExperienceCommand.Type`) :
/// `true` = niveaux, `false` = points. Le littéral `levels` est le seul
/// distinguant (les deux arbres sont identiques sinon).
fn xp_levels(ctx: &Context) -> bool {
    ctx.path.iter().any(|p| p == "levels")
}

fn xp_check_target(app: &App, ctx: &Context) -> Result<(), CommandSyntaxException> {
    if let Some(target) = ctx.word("targets") {
        if !is_self(app, ctx, target) {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    Ok(())
}

/// `ServerPlayer.setExperiencePoints` : refusé si `amount ≥ xpNeededForNextLevel`
/// (`ERROR_SET_POINTS_INVALID`), sinon progression bornée à `(f−1)/f`.
fn xp_set_points(exp: &mut crate::entity::experience::Experience, amount: i32) -> bool {
    let needed = crate::entity::experience::Experience::xp_needed_for_next_level(exp.level);
    if amount >= needed {
        return false;
    }
    let f = needed as f32;
    exp.progress = (amount as f32 / f).clamp(0.0, (f - 1.0) / f);
    true
}

/// `Player.giveExperienceLevels` : ajoute des niveaux ; sous 0, niveau,
/// progression et total sont remis à 0.
fn xp_add_levels(exp: &mut crate::entity::experience::Experience, amount: i32) {
    exp.level = exp.level.saturating_add(amount);
    if exp.level < 0 {
        exp.level = 0;
        exp.progress = 0.0;
        exp.total = 0;
    }
}

/// `ExperienceCommand.Type.query` pour les points :
/// `Mth.floor(experienceProgress × getXpNeededForNextLevel())`.
fn xp_query_points(exp: &crate::entity::experience::Experience) -> i32 {
    let needed = crate::entity::experience::Experience::xp_needed_for_next_level(exp.level);
    (exp.progress * needed as f32).floor() as i32
}

fn exec_xp_add(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    xp_check_target(app, ctx)?;
    let levels = xp_levels(ctx);
    let amount = ctx.int("amount").unwrap_or(0);
    if levels {
        xp_add_levels(&mut app.worlds.experience, amount);
    } else {
        app.worlds.experience.add_points(amount);
    }
    let kind = if levels { "levels" } else { "points" };
    let key = format!("commands.experience.add.{}.success.single", kind);
    let fallback = if levels {
        "Gave %s experience levels to %s"
    } else {
        "Gave %s experience points to %s"
    };
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(&key, fallback, &[amount.to_string(), player]),
    );
    Ok(1)
}

fn exec_xp_set(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    xp_check_target(app, ctx)?;
    let levels = xp_levels(ctx);
    let amount = ctx.int("amount").unwrap_or(0);
    let changed = if levels {
        // `ServerPlayer.setExperienceLevels` (aucune autre remise à zéro).
        app.worlds.experience.level = amount.max(0);
        true
    } else {
        xp_set_points(&mut app.worlds.experience, amount)
    };
    if !changed {
        return Err(simple(msg(
            "commands.experience.set.points.invalid",
            "Cannot set experience points above the maximum points for the player's current level",
        )));
    }
    let kind = if levels { "levels" } else { "points" };
    let key = format!("commands.experience.set.{}.success.single", kind);
    let fallback = if levels {
        "Set %s experience levels on %s"
    } else {
        "Set %s experience points on %s"
    };
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(&key, fallback, &[amount.to_string(), player]),
    );
    Ok(1)
}

fn exec_xp_query(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    xp_check_target(app, ctx)?;
    let levels = xp_levels(ctx);
    let value = if levels {
        app.worlds.experience.level
    } else {
        xp_query_points(&app.worlds.experience)
    };
    let kind = if levels { "levels" } else { "points" };
    let key = format!("commands.experience.query.{}", kind);
    let fallback = if levels {
        "%s has %s experience levels"
    } else {
        "%s has %s experience points"
    };
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(&key, fallback, &[player, value.to_string()]),
    );
    Ok(value)
}

// ─────────────────────────── /enchant ──────────────────────────────────────

/// Nom court du registre d'un item tenu (`diamond_sword`, `stone`…).
fn stack_item_name(stack: crate::inventory::ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (name != "unknown").then_some(name)
    }
}

/// `Enchantment.getFullname(level)` : nom traduit + niveau romain, sauf
/// `level == 1` sur un enchantement de niveau max 1.
fn enchant_fullname(name: &str, level: i32, max_level: i32) -> String {
    let key = format!("enchantment.minecraft.{}", name);
    let base = crate::minecraft_data::lang(&key);
    let base = if base.is_empty() {
        name.to_string()
    } else {
        base.to_string()
    };
    if level == 1 && max_level == 1 {
        return base;
    }
    let level_key = format!("enchantment.level.{}", level);
    let numeral = crate::minecraft_data::lang(&level_key);
    let numeral = if numeral.is_empty() {
        level.to_string()
    } else {
        numeral.to_string()
    };
    format!("{} {}", base, numeral)
}

/// Cible de `/attribute` : joueur local ou mob vivant.
enum AttributeTarget {
    Player,
    Mob(usize),
}

/// Résout `target` (`EntityArgument.entity()`), rejette les entités non
/// vivantes avec `commands.attribute.failed.entity`, et fournit le nom
/// d'affichage Vanilla.
fn attribute_resolve_target(
    app: &App,
    ctx: &Context,
) -> Result<(AttributeTarget, String), CommandSyntaxException> {
    use crate::command::dispatcher::CommandEntity;
    let raw = arg_entity(ctx, "target").ok_or_else(|| simple("Missing target"))?;
    let entity = crate::command::dispatcher::resolve_command_entity(app, ctx, &raw)?;
    let display = crate::command::dispatcher::command_entity_display_name(app, &entity);
    match entity {
        CommandEntity::Player => Ok((AttributeTarget::Player, display)),
        CommandEntity::Mob(index) => Ok((AttributeTarget::Mob(index), display)),
        CommandEntity::Boat(_) | CommandEntity::Minecart(_) => Err(simple(fmt_msg(
            "commands.attribute.failed.entity",
            "%s is not a valid entity for this command",
            &[display],
        ))),
    }
}

/// `AttributeCommand.getAttributeDescription` : nom traduit de l'attribut.
fn attribute_description(attr: crate::entity::attributes::Attribute) -> String {
    attr.display_name()
}

/// Erreur `commands.attribute.failed.no_attribute`.
fn attribute_no_attribute(display: &str, attr: crate::entity::attributes::Attribute) -> CommandSyntaxException {
    let desc = attribute_description(attr);
    simple(fmt_msg(
        "commands.attribute.failed.no_attribute",
        "Entity %s has no attribute %s",
        &[display.to_string(), desc],
    ))
}

/// Erreur `commands.attribute.failed.no_modifier`.
fn attribute_no_modifier(
    display: &str,
    attr: crate::entity::attributes::Attribute,
    uuid: [i32; 4],
) -> CommandSyntaxException {
    let desc = attribute_description(attr);
    let uuid_text = crate::entity::attributes::format_uuid(uuid);
    simple(fmt_msg(
        "commands.attribute.failed.no_modifier",
        "Attribute %s for entity %s has no modifier %s",
        &[desc, display.to_string(), uuid_text],
    ))
}

/// `Double.toString` / `String.valueOf(double)` des composants Vanilla.
fn java_double_text(v: f64) -> String {
    java_float_text(format!("{:?}", v))
}

fn attribute_target_has(
    app: &App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
) -> bool {
    match target {
        AttributeTarget::Player => app.player_has_attribute(attr),
        AttributeTarget::Mob(index) => app
            .mobs
            .get(*index)
            .is_some_and(|mob| mob.has_attribute(attr)),
    }
}

fn attribute_target_base(
    app: &App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
) -> Option<f64> {
    match target {
        AttributeTarget::Player => app.player_attribute_base(attr),
        AttributeTarget::Mob(index) => app.mobs.get(*index).and_then(|m| m.attribute_base(attr)),
    }
}

fn attribute_target_value(
    app: &App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
) -> Option<f64> {
    match target {
        AttributeTarget::Player => app.player_attribute_value(attr),
        AttributeTarget::Mob(index) => app
            .mobs
            .get(*index)
            .and_then(|m| m.effective_attribute(attr)),
    }
}

fn attribute_target_set_base(
    app: &mut App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
    value: f64,
) -> bool {
    match target {
        AttributeTarget::Player => app.player_set_attribute_base(attr, value),
        AttributeTarget::Mob(index) => app
            .mobs
            .get_mut(*index)
            .is_some_and(|mob| mob.set_attribute_base(attr, value)),
    }
}

fn attribute_target_has_modifier(
    app: &App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
    uuid: [i32; 4],
) -> bool {
    match target {
        AttributeTarget::Player => app.player_has_attribute_modifier(attr, uuid),
        AttributeTarget::Mob(index) => app
            .mobs
            .get(*index)
            .is_some_and(|mob| mob.attributes.has_modifier(attr, uuid)),
    }
}

fn attribute_target_modifier_value(
    app: &App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
    uuid: [i32; 4],
) -> Option<f64> {
    match target {
        AttributeTarget::Player => app.player_attribute_modifier_value(attr, uuid),
        AttributeTarget::Mob(index) => app
            .mobs
            .get(*index)
            .and_then(|mob| mob.attributes.modifier_value(attr, uuid)),
    }
}

fn attribute_target_add_modifier(
    app: &mut App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
    modifier: crate::entity::attributes::AttributeModifier,
) -> bool {
    match target {
        AttributeTarget::Player => app.player_add_attribute_modifier(attr, modifier),
        AttributeTarget::Mob(index) => app
            .mobs
            .get_mut(*index)
            .is_some_and(|mob| mob.add_attribute_modifier(attr, modifier)),
    }
}

fn attribute_target_remove_modifier(
    app: &mut App,
    target: &AttributeTarget,
    attr: crate::entity::attributes::Attribute,
    uuid: [i32; 4],
) -> bool {
    match target {
        AttributeTarget::Player => app.player_remove_attribute_modifier(attr, uuid),
        AttributeTarget::Mob(index) => app
            .mobs
            .get_mut(*index)
            .is_some_and(|mob| mob.remove_attribute_modifier(attr, uuid)),
    }
}

/// `/attribute` (AttributeCommand, 1.20.1).
fn exec_attribute(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    use crate::entity::attributes::{Attribute, AttributeModifier, Operation};

    let (target, display) = attribute_resolve_target(app, ctx)?;
    let raw_attr = arg_str(ctx, "attribute").unwrap_or_default();
    let Some(attr) = Attribute::from_id(&raw_attr) else {
        return Err(simple(format!(
            "Can't find element '{}' of type 'minecraft:attribute'",
            raw_attr
        )));
    };
    let desc = attribute_description(attr);
    let has_modifier_node = ctx.path.iter().any(|p| p == "modifier");
    let is_base = ctx.path.iter().any(|p| p == "base");
    let is_value = ctx.path.iter().any(|p| p == "value");
    let is_set = ctx.path.iter().any(|p| p == "set");
    let is_remove = ctx.path.iter().any(|p| p == "remove");
    let is_add = has_modifier_node && ctx.path.iter().any(|p| p == "add");

    if has_modifier_node && is_add {
        let uuid_text = arg_str(ctx, "uuid").unwrap_or_default();
        let Some(uuid) = crate::entity::attributes::parse_uuid(&uuid_text) else {
            return Err(simple(msg("argument.uuid.invalid", "Invalid UUID")));
        };
        if !attribute_target_has(app, &target, attr) {
            return Err(attribute_no_attribute(&display, attr));
        }
        let name = arg_str(ctx, "name").unwrap_or_default();
        let amount = ctx.double("value").unwrap_or(0.0);
        let operation = match ctx.path.last().map(String::as_str) {
            Some("multiply_base") => Operation::MultiplyBase,
            Some("multiply") => Operation::MultiplyTotal,
            _ => Operation::Addition,
        };
        let modifier = AttributeModifier::new(uuid, name, amount, operation);
        let uuid_out = crate::entity::attributes::format_uuid(uuid);
        if attribute_target_has_modifier(app, &target, attr, uuid) {
            return Err(simple(fmt_msg(
                "commands.attribute.failed.modifier_already_present",
                "Modifier %s is already present on attribute %s for entity %s",
                &[uuid_out, desc, display],
            )));
        }
        if !attribute_target_add_modifier(app, &target, attr, modifier) {
            return Err(attribute_no_attribute(&display, attr));
        }
        success(
            ctx,
            fmt_msg(
                "commands.attribute.modifier.add.success",
                "Added modifier %s to attribute %s for entity %s",
                &[uuid_out, desc, display],
            ),
        );
        return Ok(1);
    }

    if has_modifier_node && is_remove {
        let uuid_text = arg_str(ctx, "uuid").unwrap_or_default();
        let Some(uuid) = crate::entity::attributes::parse_uuid(&uuid_text) else {
            return Err(simple(msg("argument.uuid.invalid", "Invalid UUID")));
        };
        if !attribute_target_has(app, &target, attr) {
            return Err(attribute_no_attribute(&display, attr));
        }
        let uuid_out = crate::entity::attributes::format_uuid(uuid);
        if !attribute_target_remove_modifier(app, &target, attr, uuid) {
            return Err(attribute_no_modifier(&display, attr, uuid));
        }
        success(
            ctx,
            fmt_msg(
                "commands.attribute.modifier.remove.success",
                "Removed modifier %s from attribute %s for entity %s",
                &[uuid_out, desc, display],
            ),
        );
        return Ok(1);
    }

    // `getAttributeInstance` : la valeur de base `set` exige l'attribut.
    if is_base && is_set {
        if !attribute_target_has(app, &target, attr) {
            return Err(attribute_no_attribute(&display, attr));
        }
        let value = ctx.double("value").unwrap_or(0.0);
        if !attribute_target_set_base(app, &target, attr, value) {
            return Err(attribute_no_attribute(&display, attr));
        }
        let value_text = java_double_text(value);
        success(
            ctx,
            fmt_msg(
                "commands.attribute.base_value.set.success",
                "Base value for attribute %s for entity %s set to %s",
                &[desc, display, value_text],
            ),
        );
        return Ok(1);
    }

    // `get`, `base get`, `value get <uuid>`.
    let scale = ctx.double("scale").unwrap_or(1.0);
    let (value, translation, fallback, args): (f64, &str, &str, Vec<String>) = if is_value {
        let uuid_text = arg_str(ctx, "uuid").unwrap_or_default();
        let Some(uuid) = crate::entity::attributes::parse_uuid(&uuid_text) else {
            return Err(simple(msg("argument.uuid.invalid", "Invalid UUID")));
        };
        if !attribute_target_has(app, &target, attr) {
            return Err(attribute_no_attribute(&display, attr));
        }
        let Some(v) = attribute_target_modifier_value(app, &target, attr, uuid) else {
            return Err(attribute_no_modifier(&display, attr, uuid));
        };
        (
            v,
            "commands.attribute.modifier.value.get.success",
            "Value of modifier %s on attribute %s for entity %s is %s",
            vec![
                crate::entity::attributes::format_uuid(uuid),
                desc,
                display,
                java_double_text(v),
            ],
        )
    } else if is_base {
        if !attribute_target_has(app, &target, attr) {
            return Err(attribute_no_attribute(&display, attr));
        }
        let Some(v) = attribute_target_base(app, &target, attr) else {
            return Err(attribute_no_attribute(&display, attr));
        };
        (
            v,
            "commands.attribute.base_value.get.success",
            "Base value of attribute %s for entity %s is %s",
            vec![desc, display, java_double_text(v)],
        )
    } else {
        if !attribute_target_has(app, &target, attr) {
            return Err(attribute_no_attribute(&display, attr));
        }
        let Some(v) = attribute_target_value(app, &target, attr) else {
            return Err(attribute_no_attribute(&display, attr));
        };
        (
            v,
            "commands.attribute.value.get.success",
            "Value of attribute %s for entity %s is %s",
            vec![desc, display, java_double_text(v)],
        )
    };
    success(ctx, fmt_msg(translation, fallback, &args));
    Ok((value * scale) as i32)
}

fn exec_enchant(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if let Some(target) = ctx.word("targets") {
        if !is_self(app, ctx, target) {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    let full = ctx.word("enchantment").unwrap_or("").to_string();
    let short = full.strip_prefix("minecraft:").unwrap_or(&full).to_string();
    let Some(enchantment) = crate::minecraft_data::enchantment(&full) else {
        return Err(simple(format!(
            "Can't find element '{}' of type 'minecraft:enchantment'",
            full
        )));
    };
    let level = ctx.int("level").unwrap_or(1);
    if level > enchantment.max_level {
        return Err(simple(fmt_msg(
            "commands.enchant.failed.level",
            "%s is higher than the maximum level of %s supported by that enchantment",
            &[level.to_string(), enchantment.max_level.to_string()],
        )));
    }

    let slot = app.inventory.hotbar_selected;
    let stack = app.inventory.selected_stack();
    let Some(item_name) = stack_item_name(stack) else {
        let player = app.player_name.clone();
        return Err(simple(fmt_msg(
            "commands.enchant.failed.itemless",
            "%s is not holding any item",
            &[player],
        )));
    };
    let block_id = crate::app::item_render_block(item_name);
    let item_display = item_display_name(item_name, block_id);
    if !crate::minecraft_data::can_enchant(item_name, &short) {
        return Err(simple(fmt_msg(
            "commands.enchant.failed.incompatible",
            "%s cannot support that enchantment",
            &[item_display],
        )));
    }

    let mut meta = app.inventory.meta(slot).cloned().unwrap_or_default();
    // `EnchantmentHelper.isEnchantmentCompatible` + `ItemStack.enchant` :
    // `ItemMeta::add` applique l'exclusivité et le plafond de niveau.
    if !meta.add(&short, level) {
        return Err(simple(fmt_msg(
            "commands.enchant.failed.incompatible",
            "%s cannot support that enchantment",
            &[item_display],
        )));
    }
    app.inventory.set_meta(slot, Some(meta));

    let name = enchant_fullname(&short, level, enchantment.max_level);
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.enchant.success.single",
            "Applied enchantment %s to %s's item",
            &[name, player],
        ),
    );
    Ok(1)
}

// ─────────────────────────── /title ────────────────────────────────────────

fn title_check_target(app: &App, ctx: &Context) -> Result<(), CommandSyntaxException> {
    if let Some(target) = ctx.word("targets") {
        if !is_self(app, ctx, target) {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    Ok(())
}

/// Convertit le composant JSON de la commande en segments du HUD.
fn title_segments(ctx: &Context) -> Result<Vec<TextSegment>, CommandSyntaxException> {
    let raw = ctx.word("title").unwrap_or("");
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(value) => Ok(components::from_json(&value)),
        Err(e) => Err(simple(format!("Invalid chat component: {}", e))),
    }
}

fn exec_title_clear(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    title_check_target(app, ctx)?;
    app.title_display.clear();
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg("commands.title.cleared.single", "Cleared titles for %s", &[player]),
    );
    Ok(1)
}

fn exec_title_reset(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    title_check_target(app, ctx)?;
    app.title_display.reset();
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.title.reset.single",
            "Reset title options for %s",
            &[player],
        ),
    );
    Ok(1)
}

fn exec_title_show_title(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    title_check_target(app, ctx)?;
    let segments = title_segments(ctx)?;
    app.title_display.set_title(segments);
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.title.show.title.single",
            "Showing new title for %s",
            &[player],
        ),
    );
    Ok(1)
}

fn exec_title_show_subtitle(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    title_check_target(app, ctx)?;
    let segments = title_segments(ctx)?;
    app.title_display.set_subtitle(segments);
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.title.show.subtitle.single",
            "Showing new subtitle for %s",
            &[player],
        ),
    );
    Ok(1)
}

fn exec_title_show_actionbar(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    title_check_target(app, ctx)?;
    let segments = title_segments(ctx)?;
    app.title_display.set_actionbar(segments);
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.title.show.actionbar.single",
            "Showing new actionbar title for %s",
            &[player],
        ),
    );
    Ok(1)
}

fn exec_title_times(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    title_check_target(app, ctx)?;
    let fade_in = ctx.time("fadeIn").unwrap_or(0);
    let stay = ctx.time("stay").unwrap_or(0);
    let fade_out = ctx.time("fadeOut").unwrap_or(0);
    app.title_display.set_times(fade_in, stay, fade_out);
    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.title.times.single",
            "Changed title display times for %s",
            &[player],
        ),
    );
    Ok(1)
}

// ─────────────────────────── /playsound ────────────────────────────────────

fn exec_playsound(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if let Some(target) = ctx.word("targets") {
        if !is_self(app, ctx, target) {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    }
    let sound = ctx.word("sound").unwrap_or("").to_string();
    let Some(category) = ctx
        .path
        .iter()
        .find_map(|p| crate::audio::SoundCategory::parse(p))
    else {
        return Err(simple("Missing sound source"));
    };
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let pos = match ctx.pos("pos") {
        Some(coords) => coords.resolve(origin, yaw, pitch),
        None => origin,
    };
    let volume = ctx.double("volume").unwrap_or(1.0) as f32;
    let pitch = ctx.double("pitch").unwrap_or(1.0) as f32;
    let min_volume = ctx.double("minVolume").unwrap_or(0.0) as f32;

    // `PlaySoundCommand` : portée `16 × max(volume, 1)` ; au-delà, silence sauf
    // `minVolume > 0` (son ramené à 2 blocs du joueur, joué à `minVolume`).
    let range = 16.0 * volume.max(1.0);
    let d = [
        pos[0] - origin[0],
        pos[1] - origin[1],
        pos[2] - origin[2],
    ];
    let distance_sq = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    if distance_sq > (range * range) as f64 {
        if min_volume <= 0.0 {
            return Err(simple(msg(
                "commands.playsound.failed",
                "The sound is too far away to be heard",
            )));
        }
        let distance = distance_sq.sqrt();
        let factor = 2.0 / distance;
        let play_pos = [
            (origin[0] + d[0] * factor) as f32,
            (origin[1] + d[1] * factor) as f32,
            (origin[2] + d[2] * factor) as f32,
        ];
        if let Some(audio) = &mut app.audio {
            audio.play_named(&sound, category, play_pos, min_volume, pitch);
        }
    } else if let Some(audio) = &mut app.audio {
        audio.play_named(
            &sound,
            category,
            [pos[0] as f32, pos[1] as f32, pos[2] as f32],
            volume,
            pitch,
        );
    }

    let player = app.player_name.clone();
    success(
        ctx,
        fmt_msg(
            "commands.playsound.success.single",
            "Played sound %s to %s",
            &[sound, player],
        ),
    );
    Ok(1)
}


// ────────────────────── /datapack (DataPackCommand) ─────────────────────────
//
// Port de `DataPackCommand` (1.20.1) pour les packs du monde
// (`<monde>/datapacks/`, dossiers et `.zip`) :
//   · `list [available|enabled]` : respectivement les deux listes puis le
//     total (`listPacks`), messages `commands.datapack.list.*`, identifiants
//     affichés entre crochets ;
//   · `enable <name> [first|last|before <existing>|after <existing>]` :
//     ajoute l'identifiant `file/<nom>` (ou interne `vanilla`/`bundle`) à
//     `worlds.data_packs` (ordre bas → haute priorité), `enable` seul et
//     `last` ajoutent en fin, `first` en tête, `before`/`after` autour du pack
//     existant ; erreurs `unknown`, `enable.failed` (déjà activé) et
//     `disable.failed` (existant non sélectionné pour before/after) ;
//   · `disable <name>` : retire le pack sélectionné ; `disable.failed` s'il
//     n'est pas activé ;
//   · après chaque modification : `apply_world_datapacks_selected` (recettes,
//     butin, tags d'items dans l'ordre exact), rechargement du
//     `DataPackRegistry` (fonctions/tags/prédicats/modificateurs) en
//     conservant les `/schedule` en attente, et écriture de `level.json` pour
//     un monde natif (jamais de monde Java, lecture seule) ;
//   · suggestions `UNSELECTED_PACKS`/`SELECTED_PACKS` échappées
//     (`StringArgumentType.escapeIfRequired`, ex. `"file/Pack"`).
// Écart documenté : `Pack.getRequestedFeatures()`/`FeatureFlags` et les packs
// intégrés autres que `vanilla`/`bundle` ne sont pas modélisés ; un identifiant
// contenant `/` doit être saisi entre guillemets comme dans Brigadier.

/// Chemin réel du dossier du monde courant : `WorldSave.path` s'il est
/// renseigné (monde hors `./saves` ou liste), sinon `./saves/<dir>` ; un
/// chemin absolu existant est utilisé tel quel.
fn world_dir_path(app: &App) -> Option<std::path::PathBuf> {
    let dir = app.world_dir.as_deref()?;
    if let Some(save) = app.world_saves.iter().find(|s| s.dir == dir) {
        if !save.path.as_os_str().is_empty() {
            return Some(save.path.clone());
        }
    }
    let direct = std::path::PathBuf::from(dir);
    if direct.is_absolute() || direct.join("datapacks").is_dir() || direct.join("level.json").is_file() {
        return Some(direct);
    }
    Some(crate::saves::world_path(dir))
}

/// `DataPacks.Enabled` courant du monde (liste basse → haute priorité, comme
/// `PackRepository.getSelectedPacks`). Vide = défaut Vanilla `["vanilla"]`.
fn datapack_enabled_ids(app: &App) -> Vec<String> {
    if app.worlds.data_packs.is_empty() {
        vec!["vanilla".to_string()]
    } else {
        app.worlds.data_packs.clone()
    }
}

/// Data packs disponibles dans `<monde>/datapacks/` non sélectionnés :
/// identifiants `file/<nom>` comme `FolderRepositorySource` (dossiers et
/// archives `.zip`). Les erreurs de scan sont ignorées ici (elles restent dans
/// `DataPackRegistry::issues` lors du rechargement).
fn datapack_available_ids(app: &App) -> Vec<String> {
    let Some(world_dir) = world_dir_path(app) else {
        return Vec::new();
    };
    let enabled = datapack_enabled_ids(app);
    let scan = crate::minecraft_data::discover_datapacks_in_dir(world_dir.join("datapacks"));
    scan.packs
        .into_iter()
        .filter(|pack| {
            let id = format!("file/{}", pack.name);
            !enabled.iter().any(|e| e == &id || e == &pack.name)
        })
        .map(|pack| format!("file/{}", pack.name))
        .collect()
}

fn datapack_list_text(ids: &[String]) -> String {
    ids.iter()
        .map(|id| format!("[{id}]"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn datapack_error(key: &str, fallback: &'static str, arg: &str) -> CommandSyntaxException {
    simple(fmt_msg(key, fallback, &[arg.to_string()]))
}

/// Recharge les registres globaux (recettes/butin/tags) et le
/// `DataPackRegistry` du monde avec la sélection `enabled` (ordre exact),
/// en conservant les événements `/schedule` en attente.
fn reload_datapacks_selected(app: &mut App, enabled: &[String]) -> bool {
    let Some(path) = world_dir_path(app) else {
        return false;
    };
    let _report = crate::minecraft_data::apply_world_datapacks_selected(&path, enabled);
    let Ok(mut world) = app.world.lock() else {
        return false;
    };
    let pending_schedules = world.data_packs.scheduled_functions.clone();
    world.load_world_data_packs_selected(&path, enabled);
    world
        .data_packs
        .restore_scheduled_functions(pending_schedules);
    true
}

/// Persiste `DataPacks.Enabled` dans `level.json` pour un monde natif (jamais
/// pour un monde Java, lecture seule). L'écriture est best-effort comme la
/// sauvegarde du monde.
fn persist_datapack_selection(app: &mut App, enabled: &[String]) {
    let Some(dir) = app.world_dir.clone() else {
        return;
    };
    if crate::saves::is_java_world(&dir) {
        return;
    }
    if let Some(mut save) = app
        .world_saves
        .iter()
        .find(|s| s.dir == dir)
        .cloned()
    {
        if save.data_packs != enabled {
            save.data_packs = enabled.to_vec();
            let _ = crate::saves::write(&save);
        }
    } else if let Some(world_dir) = world_dir_path(app) {
        // Appel sans entrée en cache (tests/import direct) : réécrit le
        // `level.json` existant s'il est présent.
        if let Ok(txt) = std::fs::read_to_string(world_dir.join("level.json")) {
            if let Ok(mut save) = serde_json::from_str::<crate::saves::WorldSave>(&txt) {
                if save.data_packs != enabled {
                    save.data_packs = enabled.to_vec();
                    save.dir = dir.clone();
                    let _ = crate::saves::write(&save);
                }
            }
        }
    }
    if let Some(entry) = app.world_saves.iter_mut().find(|s| s.dir == dir) {
        entry.data_packs = enabled.to_vec();
    }
}

/// Résout un identifiant de pack (`vanilla`, `bundle`, `file/<nom>`) parmi
/// les packs sélectionnés puis disponibles (`PackRepository.getPack`).
fn resolve_datapack_id(app: &App, raw: &str) -> Result<String, CommandSyntaxException> {
    if datapack_enabled_ids(app).iter().any(|id| id == raw) {
        return Ok(raw.to_string());
    }
    if datapack_available_ids(app).iter().any(|id| id == raw) {
        return Ok(raw.to_string());
    }
    Err(datapack_error(
        "commands.datapack.unknown",
        "Unknown data pack '%s'",
        raw,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DatapackInsert {
    /// `enable <name>` : position par défaut `Pack.Position.TOP` → en fin de
    /// liste (haute priorité), comme `enable … last`.
    Default,
    First,
    Last,
    Before,
    After,
}

fn datapack_enable_mode(
    app: &mut App,
    ctx: &mut Context,
    mode: DatapackInsert,
) -> Result<i32, CommandSyntaxException> {
    let raw = arg_str(ctx, "name").unwrap_or_default();
    let id = resolve_datapack_id(app, &raw)?;
    let mut enabled = datapack_enabled_ids(app);
    if enabled.iter().any(|e| e == &id) {
        return Err(datapack_error(
            "commands.datapack.enable.failed",
            "Pack '%s' is already enabled!",
            &raw,
        ));
    }
    let position = match mode {
        DatapackInsert::Default | DatapackInsert::Last => {
            enabled.push(id.clone());
            None
        }
        DatapackInsert::First => {
            enabled.insert(0, id.clone());
            None
        }
        DatapackInsert::Before | DatapackInsert::After => {
            let existing_raw = arg_str(ctx, "existing").unwrap_or_default();
            let existing_id = resolve_datapack_id(app, &existing_raw)?;
            if !enabled.iter().any(|e| e == &existing_id) {
                return Err(datapack_error(
                    "commands.datapack.disable.failed",
                    "Pack '%s' is not enabled!",
                    &existing_raw,
                ));
            }
            let index = enabled
                .iter()
                .position(|e| e == &existing_id)
                .unwrap_or(enabled.len());
            let insert = if mode == DatapackInsert::Before {
                index
            } else {
                index + 1
            };
            enabled.insert(insert, id.clone());
            Some(enabled.len())
        }
    };
    app.worlds.data_packs = enabled.clone();
    persist_datapack_selection(app, &enabled);
    let _ = reload_datapacks_selected(app, &enabled);
    success(
        ctx,
        fmt_msg(
            "commands.datapack.modify.enable",
            "Enabling data pack %s",
            &[format!("[{id}]")],
        ),
    );
    Ok(position.unwrap_or(enabled.len()) as i32)
}

fn exec_datapack_enable(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    datapack_enable_mode(app, ctx, DatapackInsert::Default)
}

fn exec_datapack_enable_first(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    datapack_enable_mode(app, ctx, DatapackInsert::First)
}

fn exec_datapack_enable_last(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    datapack_enable_mode(app, ctx, DatapackInsert::Last)
}

fn exec_datapack_enable_before(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    datapack_enable_mode(app, ctx, DatapackInsert::Before)
}

fn exec_datapack_enable_after(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    datapack_enable_mode(app, ctx, DatapackInsert::After)
}

fn exec_datapack_disable(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let raw = arg_str(ctx, "name").unwrap_or_default();
    let id = resolve_datapack_id(app, &raw)?;
    let mut enabled = datapack_enabled_ids(app);
    let Some(index) = enabled.iter().position(|e| e == &id) else {
        return Err(datapack_error(
            "commands.datapack.disable.failed",
            "Pack '%s' is not enabled!",
            &raw,
        ));
    };
    enabled.remove(index);
    app.worlds.data_packs = enabled.clone();
    persist_datapack_selection(app, &enabled);
    let _ = reload_datapacks_selected(app, &enabled);
    success(
        ctx,
        fmt_msg(
            "commands.datapack.modify.disable",
            "Disabling data pack %s",
            &[format!("[{id}]")],
        ),
    );
    Ok(enabled.len() as i32)
}

fn exec_datapack_list_enabled(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let ids = datapack_enabled_ids(app);
    if ids.is_empty() {
        success(
            ctx,
            msg(
                "commands.datapack.list.enabled.none",
                "There are no data packs enabled",
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.datapack.list.enabled.success",
                "There are %s data pack(s) enabled: %s",
                &[ids.len().to_string(), datapack_list_text(&ids)],
            ),
        );
    }
    Ok(ids.len() as i32)
}

fn exec_datapack_list_available(
    app: &mut App,
    ctx: &mut Context,
) -> Result<i32, CommandSyntaxException> {
    let ids = datapack_available_ids(app);
    if ids.is_empty() {
        success(
            ctx,
            msg(
                "commands.datapack.list.available.none",
                "There are no more data packs available",
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.datapack.list.available.success",
                "There are %s data pack(s) available: %s",
                &[ids.len().to_string(), datapack_list_text(&ids)],
            ),
        );
    }
    Ok(ids.len() as i32)
}

fn exec_datapack_list(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let enabled = exec_datapack_list_enabled(app, ctx)?;
    let available = exec_datapack_list_available(app, ctx)?;
    Ok(enabled + available)
}

// ─────────────────────────── /reload (ReloadCommand) ───────────────────────

/// `/reload` : recharge les data packs du monde courant (fonctions, tags,
/// prédicats, modificateurs d'item) et réapplique les surcharges globales
/// (recettes, tables de butin, tags d'items). Un monde natif respecte sa
/// sélection `DataPacks.Enabled` (`worlds.data_packs`/`level.json`), un monde
/// Java son `level.dat`. Les événements `/schedule` en attente sont conservés
/// (ils vivent dans `WorldData` côté Vanilla).
fn exec_reload(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let Some(dir) = app.world_dir.clone() else {
        return Err(simple(msg(
            "commands.reload.failure",
            "Reload failed; keeping old data",
        )));
    };
    let Some(path) = world_dir_path(app) else {
        return Err(simple(msg(
            "commands.reload.failure",
            "Reload failed; keeping old data",
        )));
    };
    let is_java = crate::saves::is_java_world(&dir);
    let enabled = datapack_enabled_ids(app);
    // `apply_world_datapacks` modifie les registres globaux (recettes, butin,
    // tags d'items) ; les erreurs par fichier sont consignées sans panic. Un
    // monde natif applique sa sélection `DataPacks.Enabled` (`level.json`).
    let report = if is_java {
        crate::minecraft_data::datapack::apply_world_datapacks(&path)
    } else {
        crate::minecraft_data::apply_world_datapacks_selected(&path, &enabled)
    };
    let loaded = {
        let Ok(mut world) = app.world.lock() else {
            return Err(simple(msg(
                "commands.reload.failure",
                "Reload failed; keeping old data",
            )));
        };
        let pending_schedules = world.data_packs.scheduled_functions.clone();
        let count = if is_java {
            world.load_world_data_packs(&path)
        } else {
            world.load_world_data_packs_selected(&path, &enabled)
        };
        // Conserve les événements planifiés (même s'ils référencent une
        // fonction rechargée ou supprimée).
        world
            .data_packs
            .restore_scheduled_functions(pending_schedules);
        let _ = report;
        count
    };
    let _ = loaded;
    success(ctx, msg("commands.reload.success", "Reloading!"));
    Ok(1)
}

// ─────────────────────────── /tellraw (TellRawCommand) ─────────────────────

/// `/tellraw <targets> <message>` : envoie le composant JSON formaté au joueur
/// local (`sendSystemMessage`). Les placeholders dynamiques (`selector`,
/// `score`, `nbt`) sont résolus avec `ComponentUtils.updateForEntity` avant le
/// rendu (`components::from_json` → `TextSegment` → `ChatLine`).
fn require_local_player_target(
    app: &App,
    ctx: &Context,
    raw: &str,
) -> Result<(), CommandSyntaxException> {
    if raw == "@e" || !is_self(app, ctx, raw) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    Ok(())
}

/// Nom d'affichage de la source (`CommandSourceStack.getDisplayName`) : pseudo
/// du joueur, nom du mob/véhicule, ou pseudo local si la source n'en a pas.
fn command_source_display_name(app: &App, ctx: &Context) -> String {
    use super::dispatcher::CommandEntity;
    match ctx.source.as_ref() {
        Some(source) => match &source.entity {
            Some(SourceEntity::Player(name)) => name.clone(),
            Some(SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Boat(i))) => {
                super::dispatcher::command_entity_display_name(app, &CommandEntity::Boat(*i))
            }
            Some(SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Minecart(i))) => {
                super::dispatcher::command_entity_display_name(app, &CommandEntity::Minecart(*i))
            }
            Some(SourceEntity::Vehicle(crate::world::vehicle::VehicleRef::Horse(i))) => {
                super::dispatcher::command_entity_display_name(app, &CommandEntity::Mob(*i))
            }
            Some(SourceEntity::Mob { index, .. }) => {
                super::dispatcher::command_entity_display_name(app, &CommandEntity::Mob(*index))
            }
            None => app.player_name.clone(),
        },
        None => app.player_name.clone(),
    }
}

/// `MessageArgument.Message.resolveComponent` simplifié : un message brut
/// (`GreedyString`) dont les sélecteurs `@p`/`@s`/`@a`/`@e[…]` reconnus sont
/// remplacés par les noms d'affichage des entités (séparés par « , »). Un
/// sélecteur invalide ou vide est laissé littéral (écart documenté avec
/// `MessageArgument.parseText`, qui propage les erreurs d'analyse).
fn resolve_message_selectors(app: &App, ctx: &Context, raw: &str) -> String {
    let source_pos = ctx
        .source
        .as_ref()
        .map(|s| s.position)
        .or_else(|| {
            app.player.as_ref().map(|p| {
                [
                    p.position.x as f64,
                    p.position.y as f64,
                    p.position.z as f64,
                ]
            })
        })
        .unwrap_or([0.0; 3]);
    let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
    let mut out = String::new();
    let mut i = 0;
    while i < raw.len() {
        let rest = &raw[i..];
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch == '@' {
            let mut end = 0usize;
            let mut depth = 0i32;
            let mut first = true;
            for (off, c) in rest.char_indices() {
                if !first && depth == 0 && c.is_whitespace() {
                    break;
                }
                match c {
                    '[' | '{' => depth += 1,
                    ']' | '}' => depth -= 1,
                    _ => {}
                }
                end = off + c.len_utf8();
                first = false;
            }
            let token = &rest[..end];
            if let Ok(entities) = super::dispatcher::select_entities(app, source, source_pos, token)
            {
                let names: Vec<String> = entities
                    .iter()
                    .map(|e| super::dispatcher::command_entity_display_name(app, e))
                    .collect();
                if !names.is_empty() {
                    out.push_str(&names.join(", "));
                    i += end;
                    continue;
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

// ────────────────────── /say, /me, /msg, /list ──────────────────────────────

/// `/say <message>` (`SayCommand`) : broadcast `chat.type.announcement`
/// (`[source] message`) aux joueurs (journal de chat local).
fn exec_say(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = arg_str(ctx, "message").unwrap_or_default();
    if raw.is_empty() {
        return Err(simple("Message is empty"));
    }
    let message = resolve_message_selectors(app, ctx, &raw);
    let source = command_source_display_name(app, ctx);
    ctx.system(vec![TextSegment::new(
        fmt_msg(
            "chat.type.announcement",
            "[%s] %s",
            &[source, message],
        ),
        None,
    )]);
    Ok(1)
}

/// `/me <action>` (`EmoteCommands`) : `chat.type.emote` (`* source action`).
fn exec_me(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = arg_str(ctx, "action").unwrap_or_default();
    if raw.is_empty() {
        return Err(simple("Message is empty"));
    }
    let action = resolve_message_selectors(app, ctx, &raw);
    let source = command_source_display_name(app, ctx);
    ctx.system(vec![TextSegment::new(
        fmt_msg("chat.type.emote", "* %s %s", &[source, action]),
        None,
    )]);
    Ok(1)
}

/// `/msg|tell|w <targets> <message>` (`MsgCommand`) : messages privés.
/// Mono-joueur : seul le joueur local est adressable, il reçoit le message
/// sortant puis le message entrant (comme Vanilla quand source = cible),
/// tous deux en gris italique (`ChatTypeDecoration`).
fn exec_msg(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    require_local_player_target(app, ctx, &targets)?;
    let raw = arg_str(ctx, "message").unwrap_or_default();
    if raw.is_empty() {
        return Err(simple("Message is empty"));
    }
    let content = resolve_message_selectors(app, ctx, &raw);
    let source = command_source_display_name(app, ctx);
    let target_name = app.player_name.clone();
    let mut outgoing = TextSegment::new(
        fmt_msg(
            "commands.message.display.outgoing",
            "You whisper to %s: %s",
            &[target_name.clone(), content.clone()],
        ),
        Some(components::GRAY),
    );
    outgoing.style.italic = true;
    ctx.system(vec![outgoing]);
    let mut incoming = TextSegment::new(
        fmt_msg(
            "commands.message.display.incoming",
            "%s whispers to you: %s",
            &[source, content],
        ),
        Some(components::GRAY),
    );
    incoming.style.italic = true;
    ctx.system(vec![incoming]);
    Ok(1)
}

fn list_players_line(app: &App, with_uuids: bool) -> (String, i32) {
    let count = if app.player.is_some() { 1 } else { 0 };
    let names = if count == 0 {
        String::new()
    } else if with_uuids {
        let uuid = crate::world::java_stats::java_uuid_string(app.ender_player_uuid());
        fmt_msg(
            "commands.list.nameAndId",
            "%s (%s)",
            &[app.player_name.clone(), uuid],
        )
    } else {
        app.player_name.clone()
    };
    let text = fmt_msg(
        "commands.list.players",
        "There are %s of a max of %s players online: %s",
        &[count.to_string(), "8".to_string(), names],
    );
    (text, count)
}

fn exec_list_players(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let (text, count) = list_players_line(app, false);
    success(ctx, text);
    Ok(count)
}

fn exec_list_players_uuids(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let (text, count) = list_players_line(app, true);
    success(ctx, text);
    Ok(count)
}

// ────────────────────────────── /trigger ────────────────────────────────────

/// `/trigger <objective> [add|set <value>]` (`TriggerCommand`) : modifie le
/// score `trigger` du joueur local, seulement si le score existe et n'est pas
/// verrouillé (`/scoreboard players enable`), puis le re-verrouille.
fn exec_trigger(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let player_name = app.player_name.clone();
    if app.player.is_none()
        || (!ctx
            .source
            .as_ref()
            .and_then(|s| s.entity.as_ref())
            .map(|e| e.is_player())
            .unwrap_or(true))
    {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let objective = ctx.word("objective").unwrap_or("").to_string();
    let action = if ctx.path.iter().any(|p| p == "add") {
        "add"
    } else if ctx.path.iter().any(|p| p == "set") {
        "set"
    } else {
        "simple"
    };
    let value = ctx.int("value").unwrap_or(0);
    let Ok(mut world) = app.world.lock() else {
        return Err(simple("World unavailable"));
    };
    let Some(obj) = world.scoreboard.objectives.get_mut(&objective) else {
        return Err(unknown_objective(&objective));
    };
    if !matches!(obj.criterion, ScoreboardCriterion::Trigger) {
        return Err(simple(msg(
            "commands.trigger.failed.invalid",
            "You can only trigger objectives that are 'trigger' type",
        )));
    }
    if !obj.scores.contains_key(&player_name) || obj.locked.contains(&player_name) {
        return Err(simple(msg(
            "commands.trigger.failed.unprimed",
            "You cannot trigger this objective yet",
        )));
    }
    obj.locked.insert(player_name.clone());
    let display = if obj.display_name.is_empty() {
        objective.clone()
    } else {
        obj.display_name.clone()
    };
    let score_after = obj.scores.get(&player_name).copied().unwrap_or(0);
    let result_score = match action {
        "add" => {
            let next = score_after.saturating_add(value);
            obj.scores.insert(player_name.clone(), next);
            next
        }
        "set" => {
            obj.scores.insert(player_name.clone(), value);
            value
        }
        _ => {
            let next = score_after.saturating_add(1);
            obj.scores.insert(player_name.clone(), next);
            next
        }
    };
    match action {
        "add" => success(
            ctx,
            fmt_msg(
                "commands.trigger.add.success",
                "Triggered %s (added %s to value)",
                &[display, value.to_string()],
            ),
        ),
        "set" => success(
            ctx,
            fmt_msg(
                "commands.trigger.set.success",
                "Triggered %s (set value to %s)",
                &[display, value.to_string()],
            ),
        ),
        _ => success(
            ctx,
            fmt_msg("commands.trigger.simple.success", "Triggered %s", &[display]),
        ),
    }
    Ok(result_score)
}

// ────────────────────────────── /recipe ─────────────────────────────────────

/// `/recipe give|take <targets> <recipe|*>` (`RecipeCommand`) : débloque ou
/// oublie des recettes du livre du joueur local (`ServerRecipeBook`).
fn exec_recipe(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    require_local_player_target(app, ctx, &targets)?;
    let give = ctx.path.iter().any(|p| p == "give");
    let recipes: Vec<crate::minecraft_data::RecipeRef> = match ctx.word("recipe") {
        Some(raw) => {
            let Some(recipe) = crate::minecraft_data::recipe_by_id(raw) else {
                return Err(simple(fmt_msg(
                    "recipe.notFound",
                    "Unknown recipe: %s",
                    &[raw.to_string()],
                )));
            };
            vec![recipe]
        }
        None => crate::minecraft_data::book_recipes(),
    };
    let mut changed = 0usize;
    if give {
        for recipe in &recipes {
            if crate::container::recipe_book::learn(*recipe) {
                changed += 1;
            }
        }
    } else {
        for recipe in &recipes {
            if crate::container::recipe_book::forget(*recipe) {
                changed += 1;
            }
        }
    }
    if changed == 0 {
        return Err(simple(msg(
            if give {
                "commands.recipe.give.failed"
            } else {
                "commands.recipe.take.failed"
            },
            if give {
                "No new recipes were learned"
            } else {
                "No recipes could be forgotten"
            },
        )));
    }
    let player = app.player_name.clone();
    let (key, fallback) = if give {
        (
            "commands.recipe.give.success.single",
            "Unlocked %s recipes for %s",
        )
    } else {
        (
            "commands.recipe.take.success.single",
            "Took %s recipes from %s",
        )
    };
    success(
        ctx,
        fmt_msg(
            key,
            fallback,
            &[recipes.len().to_string(), player],
        ),
    );
    Ok(changed as i32)
}

fn exec_tellraw(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    if let Some(selector) = targets.strip_prefix('@') {
        if selector.starts_with('e') {
            return Err(simple(msg(
                "argument.player.entities",
                "Only players may be affected by this command, but the provided selector includes entities",
            )));
        }
        // `EntityArgument.players()` : sélecteur valide ou pseudo ; seule la
        // source `@s` suit l'entité source.
        let source_pos = ctx
            .source
            .as_ref()
            .map(|s| s.position)
            .unwrap_or([0.0; 3]);
        let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
        let entities = super::dispatcher::select_entities(app, source, source_pos, &targets)?;
        let player_ok = if targets.starts_with("@s") {
            source.map(|s| s.is_player()).unwrap_or(true) && app.player.is_some()
        } else {
            app.player.is_some()
        };
        if !player_ok || !entities.iter().all(|e| matches!(e, super::dispatcher::CommandEntity::Player)) {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
        if entities.is_empty() {
            return Err(simple(msg(
                "argument.entity.notfound.player",
                "No player was found",
            )));
        }
    } else if target_name_matches_player(app, &targets) {
        // joueur local
    } else {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let raw = ctx.word("message").unwrap_or("").to_string();
    let value: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| simple(format!("Invalid chat component: {}", e)))?;
    let player_name = app.player_name.clone();
    let resolved = resolve_component_json(app, ctx, &value, &player_name)?;
    let segments = components::from_json(&resolved);
    ctx.system(segments);
    Ok(1)
}

fn target_name_matches_player(app: &App, raw: &str) -> bool {
    app.player.is_some() && app.player_name.eq_ignore_ascii_case(raw)
}

/// Résout récursivement les composants dynamiques d'un JSON (`selector`,
/// `score`, `nbt`, `with`, `extra`, `hoverEvent.show_text`) en composant JSON
/// statique consommable par `components::from_json`.
fn resolve_component_json(
    app: &App,
    ctx: &Context,
    value: &serde_json::Value,
    target_player: &str,
) -> Result<serde_json::Value, CommandSyntaxException> {
    use serde_json::Value;
    match value {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_component_json(app, ctx, item, target_player)?);
            }
            Ok(Value::Array(out))
        }
        Value::Object(obj) => {
            let mut out = serde_json::Map::new();
            for (key, val) in obj {
                match key.as_str() {
                    "with" => {
                        if let Some(items) = val.as_array() {
                            let mut resolved = Vec::with_capacity(items.len());
                            for item in items {
                                resolved.push(resolve_component_json(
                                    app,
                                    ctx,
                                    item,
                                    target_player,
                                )?);
                            }
                            out.insert(key.clone(), Value::Array(resolved));
                        } else {
                            out.insert(key.clone(), val.clone());
                        }
                    }
                    "extra" => {
                        if let Some(items) = val.as_array() {
                            let mut resolved = Vec::with_capacity(items.len());
                            for item in items {
                                resolved.push(resolve_component_json(
                                    app,
                                    ctx,
                                    item,
                                    target_player,
                                )?);
                            }
                            out.insert(key.clone(), Value::Array(resolved));
                        } else {
                            out.insert(key.clone(), val.clone());
                        }
                    }
                    "hoverEvent" => {
                        let mut hover = val.clone();
                        if let Some(hover_obj) = hover.as_object_mut() {
                            if hover_obj.get("action").and_then(Value::as_str)
                                == Some("show_text")
                            {
                                if let Some(contents) = hover_obj
                                    .get("contents")
                                    .or_else(|| hover_obj.get("value"))
                                    .cloned()
                                {
                                    let resolved = resolve_component_json(
                                        app,
                                        ctx,
                                        &contents,
                                        target_player,
                                    )?;
                                    hover_obj.insert("contents".to_string(), resolved);
                                    hover_obj.remove("value");
                                }
                            }
                        }
                        out.insert(key.clone(), hover);
                    }
                    "selector" | "score" | "nbt" => {}
                    _ => {
                        out.insert(key.clone(), val.clone());
                    }
                }
            }
            // Contenu dynamique : un seul champ racine par composant.
            if let Some(sel) = obj.get("selector").and_then(Value::as_str) {
                let sep = obj.get("separator");
                let mut parts = resolve_selector_json_parts(app, ctx, sel, sep, target_player)?;
                if let Some(existing) = out.get("extra").and_then(Value::as_array) {
                    parts.extend(existing.iter().cloned());
                }
                out.insert("text".to_string(), Value::String(String::new()));
                if !parts.is_empty() {
                    out.insert("extra".to_string(), Value::Array(parts));
                }
            } else if let Some(score) = obj.get("score").and_then(Value::as_object) {
                let resolved = resolve_score_component(app, ctx, score, target_player)?;
                out.insert("text".to_string(), Value::String(resolved));
            } else if obj.contains_key("nbt") {
                let sep = obj.get("separator");
                let mut parts = resolve_nbt_json_parts(app, ctx, obj, sep, target_player)?;
                if let Some(existing) = out.get("extra").and_then(Value::as_array) {
                    parts.extend(existing.iter().cloned());
                }
                out.insert("text".to_string(), Value::String(String::new()));
                if !parts.is_empty() {
                    out.insert("extra".to_string(), Value::Array(parts));
                }
            } else if let Some(existing) = out.get("extra").and_then(Value::as_array) {
                // Rien de dynamique : `extra` déjà résolu ci-dessus.
                let _ = existing;
            }
            Ok(Value::Object(out))
        }
        other => Ok(other.clone()),
    }
}

/// `SelectorContents.resolve` : liste des noms d'affichage (vert), séparés par
/// le composant `separator` ou `ComponentUtils.DEFAULT_SEPARATOR` (gris « , »).
fn resolve_selector_json_parts(
    app: &App,
    ctx: &Context,
    pattern: &str,
    separator: Option<&serde_json::Value>,
    target_player: &str,
) -> Result<Vec<serde_json::Value>, CommandSyntaxException> {
    use serde_json::Value;
    let source_pos = ctx
        .source
        .as_ref()
        .map(|s| s.position)
        .or_else(|| app.player.as_ref().map(|p| {
            [p.position.x as f64, p.position.y as f64, p.position.z as f64]
        }))
        .unwrap_or([0.0; 3]);
    let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
    let entities = super::dispatcher::select_entities(app, source, source_pos, pattern)
        .unwrap_or_default();
    if entities.is_empty() {
        return Ok(Vec::new());
    }
    let separator_value = match separator {
        Some(value) => Some(resolve_component_json(app, ctx, value, target_player)?),
        None => None,
    };
    let mut out = Vec::new();
    for (i, entity) in entities.iter().enumerate() {
        if i > 0 {
            let sep = separator_value.clone().unwrap_or_else(|| {
                serde_json::json!({"text": ", ", "color": "gray"})
            });
            out.push(sep);
        }
        let name = super::dispatcher::command_entity_display_name(app, entity);
        out.push(serde_json::json!({"text": name, "color": "green"}));
    }
    Ok(out)
}

/// `ScoreContents.resolve` : valeur de score (chaîne vide si objectif ou
/// score absent), `*` = joueur cible, sélecteur résolu en nom unique.
fn resolve_score_component(
    app: &App,
    ctx: &Context,
    score: &serde_json::Map<String, serde_json::Value>,
    target_player: &str,
) -> Result<String, CommandSyntaxException> {
    let Some(name) = score.get("name").and_then(|v| v.as_str()) else {
        return Ok(String::new());
    };
    let Some(objective) = score.get("objective").and_then(|v| v.as_str()) else {
        return Ok(String::new());
    };
    let target = if name == "*" {
        target_player.to_string()
    } else if name.starts_with('@') {
        let source_pos = ctx
            .source
            .as_ref()
            .map(|s| s.position)
            .unwrap_or([0.0; 3]);
        let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
        let entities = super::dispatcher::select_entities(app, source, source_pos, name)?;
        if entities.len() > 1 {
            return Err(simple(msg(
                "argument.entity.toomany",
                "Only one entity is allowed, but the provided selector allows more than one",
            )));
        }
        match entities.first() {
            Some(super::dispatcher::CommandEntity::Player) => app.player_name.clone(),
            Some(other) => super::dispatcher::command_entity_display_name(app, other),
            None => name.to_string(),
        }
    } else {
        name.to_string()
    };
    let value = app
        .world
        .lock()
        .ok()
        .and_then(|world| world.scoreboard.get_score(objective, &target));
    Ok(value.map(|v| v.to_string()).unwrap_or_default())
}

/// `NbtContents.resolve` : source `block`/`entity`/`storage`, chemin NBT
/// (`NbtPathArgument`), `interpret` (composants JSON), `separator`. Écart :
/// seul le joueur local est adressable pour `entity` (les mobs n'ont pas de
/// NBT d'entité exposé par `/data`).
fn resolve_nbt_json_parts(
    app: &App,
    ctx: &Context,
    obj: &serde_json::Map<String, serde_json::Value>,
    separator: Option<&serde_json::Value>,
    target_player: &str,
) -> Result<Vec<serde_json::Value>, CommandSyntaxException> {
    use serde_json::Value;
    let Some(path_raw) = obj.get("nbt").and_then(Value::as_str) else {
        return Ok(Vec::new());
    };
    let Ok(path) = parse_nbt_path(path_raw) else {
        return Ok(Vec::new());
    };
    let interpret = obj
        .get("interpret")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut roots: Vec<NbtTag> = Vec::new();
    if let Some(raw) = obj.get("entity").and_then(Value::as_str) {
        let source_pos = ctx
            .source
            .as_ref()
            .map(|s| s.position)
            .unwrap_or([0.0; 3]);
        let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
        let entities = super::dispatcher::select_entities(app, source, source_pos, raw)
            .unwrap_or_default();
        for entity in entities {
            match entity {
                super::dispatcher::CommandEntity::Player => roots.push(player_nbt(app)),
                super::dispatcher::CommandEntity::Mob(index) => {
                    if let Some(tag) = mob_data_nbt(app, index) {
                        roots.push(tag);
                    }
                }
                super::dispatcher::CommandEntity::Boat(_)
                | super::dispatcher::CommandEntity::Minecart(_) => {}
            }
        }
    } else if let Some(raw) = obj.get("block").and_then(Value::as_str) {
        let mut reader = super::parser::StringReader::new(raw);
        if let Ok(super::types::ArgValue::BlockPos(coords)) =
            ArgumentType::BlockPos.parse(&mut reader)
        {
            if reader.remaining().trim().is_empty() {
                let (origin, yaw, pitch) = player_pose(app, ctx)?;
                let p = coords.resolve_block(origin, yaw, pitch);
                if let Ok(world) = app.world.lock() {
                    if world
                        .get_chunk(p[0].div_euclid(16), p[2].div_euclid(16))
                        .is_some()
                    {
                        if let Some(tag) = block_nbt_in(&world, (p[0], p[1], p[2])) {
                            roots.push(tag);
                        }
                    }
                }
            }
        }
    } else if let Some(raw) = obj.get("storage").and_then(Value::as_str) {
        if let Some(location) = super::parser::ResourceLocation::parse(raw) {
            roots.push(data_storage_get(&location.to_string()));
        }
    }
    let mut values: Vec<String> = Vec::new();
    for root in &roots {
        for tag in nbt_resolve(root, &path) {
            values.push(nbt_pretty(&tag));
        }
    }
    if values.is_empty() {
        return Ok(Vec::new());
    }
    let separator_part = match separator {
        Some(value) => Some(resolve_component_json(app, ctx, value, target_player)?),
        None => None,
    };
    if interpret {
        let mut parts = Vec::new();
        for (i, text) in values.iter().enumerate() {
            let parsed = serde_json::from_str::<Value>(text)
                .ok()
                .and_then(|value| match value {
                    // `Tag::getAsString` d'un StringTag cite la chaîne :
                    // un composant JSON encodé dans une chaîne NBT est
                    // déquoté puis parsé.
                    Value::String(inner) => serde_json::from_str::<Value>(&inner).ok(),
                    other => Some(other),
                });
            let Some(parsed) = parsed else {
                continue;
            };
            if !parts.is_empty() {
                parts.push(
                    separator_part
                        .clone()
                        .unwrap_or_else(|| serde_json::json!({"text": ", "})),
                );
            }
            parts.push(resolve_component_json(app, ctx, &parsed, target_player)?);
        }
        return Ok(parts);
    }
    if let Some(sep) = separator_part {
        let mut parts = Vec::new();
        for (i, text) in values.iter().enumerate() {
            if i > 0 {
                parts.push(sep.clone());
            }
            parts.push(serde_json::json!({"text": text}));
        }
        Ok(parts)
    } else {
        Ok(vec![serde_json::json!({"text": values.join(", ")})])
    }
}

// ─────────────────────────── /schedule (ScheduleCommand) ───────────────────

fn exec_schedule_function(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = arg_str(ctx, "function").unwrap_or_default();
    let time = ctx.time("time").unwrap_or(0);
    if time == 0 {
        return Err(simple(msg(
            "commands.schedule.same_tick",
            "Can't schedule for current tick",
        )));
    }
    let (is_tag, id) = match raw.strip_prefix('#') {
        Some(tag) => (
            true,
            crate::world::data_pack::normalize_function_id(tag),
        ),
        None => (
            false,
            crate::world::data_pack::normalize_function_id(&raw),
        ),
    };
    let replace = ctx.last_node_name != "append";
    let (due, count) = {
        let mut world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        if is_tag {
            if world.data_packs.function_tag(&id).is_none() {
                return Err(simple(fmt_msg(
                    "arguments.function.tag.unknown",
                    "Unknown function tag '%s'",
                    &[id.clone()],
                )));
            }
        } else if world.data_packs.get_function(&id).is_none() {
            return Err(simple(fmt_msg(
                "arguments.function.unknown",
                "Unknown function %s",
                &[id.clone()],
            )));
        }
        let now = world.data_packs.game_time();
        let due = now + i64::from(time);
        let key = if is_tag { format!("#{id}") } else { id.clone() };
        if !world
            .data_packs
            .schedule_event(&key, due, replace)
        {
            return Err(simple(format!("Could not schedule function '{id}'")));
        }
        let count = due.rem_euclid(i32::MAX as i64) as i32;
        (due, count)
    };
    let message = if is_tag {
        fmt_msg(
            "commands.schedule.created.tag",
            "Scheduled tag '%s' in %s ticks at gametime %s",
            &[id, time.to_string(), due.to_string()],
        )
    } else {
        fmt_msg(
            "commands.schedule.created.function",
            "Scheduled function '%s' in %s tick(s) at gametime %s",
            &[id, time.to_string(), due.to_string()],
        )
    };
    success(ctx, message);
    Ok(count)
}

fn exec_schedule_clear(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = arg_str(ctx, "function").unwrap_or_default();
    let removed = app
        .world
        .lock()
        .map(|mut world| world.data_packs.clear_scheduled(&raw))
        .unwrap_or(0);
    if removed == 0 {
        return Err(simple(fmt_msg(
            "commands.schedule.cleared.failure",
            "No schedules with id %s",
            &[raw],
        )));
    }
    success(
        ctx,
        fmt_msg(
            "commands.schedule.cleared.success",
            "Removed %s schedule(s) with id %s",
            &[removed.to_string(), raw],
        ),
    );
    Ok(removed as i32)
}


// ─────────────────────────── /item (ItemCommands) ──────────────────────────

#[derive(Clone)]
struct SlotValue {
    stack: crate::inventory::ItemStack,
    meta: Option<crate::minecraft_data::ItemMeta>,
}

#[derive(Clone, Copy, Debug)]
enum EquipSlot {
    Feet,
    Legs,
    Chest,
    Head,
    MainHand,
    OffHand,
}

#[derive(Clone, Copy, Debug)]
enum SlotTarget {
    PlayerInventory(usize),
    PlayerEnder(usize),
    MobEquip { mob: usize, equip: EquipSlot },
    MobHorseSaddle(usize),
    MobHorseArmor(usize),
    MobHorseStorage { mob: usize, index: usize },
}

fn command_stack_name(stack: crate::inventory::ItemStack) -> Option<String> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).map(str::to_string)
    } else {
        Some(crate::minecraft_data::block_name(stack.id).to_string())
    }
}

fn command_stack_display_name(value: &SlotValue) -> String {
    if let Some(meta) = &value.meta {
        if let Some(name) = &meta.custom_name {
            if !name.is_empty() {
                return name.clone();
            }
        }
    }
    if value.stack.is_empty() {
        "Air".to_string()
    } else {
        crate::ui::container::stack_display_name(value.stack)
    }
}

fn item_overstacked(name: &str, max: u8) -> CommandSyntaxException {
    simple(fmt_msg(
        "arguments.item.overstacked",
        "%s can only stack up to %s",
        &[format!("minecraft:{name}"), max.to_string()],
    ))
}

/// `ItemArgument.getItem(...).createItemStack(count, explicit)` : pile du
/// registre (bloc homonyme → pile posable, sinon item pur) et contrôle
/// `arguments.item.overstacked` quand le compteur est explicite.
fn item_arg_value(ctx: &Context) -> Result<SlotValue, CommandSyntaxException> {
    let name = ctx
        .item("item")
        .ok_or_else(|| simple("Missing item"))?
        .to_string();
    let Some(item_id) = crate::minecraft_data::item_id_by_name(&name) else {
        return Err(simple(fmt_msg(
            "argument.item.id.invalid",
            "Unknown item '%s'",
            &[name.clone()],
        )));
    };
    let (id, is_item) = match crate::minecraft_data::id_by_name(&name) {
        Some(block) if block != 0 => (block, false),
        _ => (item_id as u16, true),
    };
    let count = ctx.int("count").unwrap_or(1).max(1);
    let stack = if is_item {
        crate::inventory::ItemStack::new_item(id, count as u8)
    } else {
        crate::inventory::ItemStack::new(id, count as u8)
    };
    if ctx.int("count").is_some() {
        let max = stack.max_stack();
        if count > i32::from(max) {
            return Err(item_overstacked(&name, max));
        }
    }
    Ok(SlotValue { stack, meta: None })
}

fn resolve_player_slot(app: &App, slot: i32) -> Option<SlotTarget> {
    match slot {
        0..=35 => Some(SlotTarget::PlayerInventory(slot as usize)),
        98 => Some(SlotTarget::PlayerInventory(app.inventory.selected_slot())),
        99 => Some(SlotTarget::PlayerInventory(crate::inventory::OFFHAND_SLOT)),
        100..=103 => Some(SlotTarget::PlayerInventory(
            crate::inventory::Inventory::armor_slot((slot - 100) as usize),
        )),
        200..=226 => Some(SlotTarget::PlayerEnder((slot - 200) as usize)),
        _ => None,
    }
}

fn resolve_mob_slot(app: &App, mob_index: usize, slot: i32) -> Option<SlotTarget> {
    let mob = app.mobs.get(mob_index)?;
    match slot {
        98 => Some(SlotTarget::MobEquip {
            mob: mob_index,
            equip: EquipSlot::MainHand,
        }),
        99 => Some(SlotTarget::MobEquip {
            mob: mob_index,
            equip: EquipSlot::OffHand,
        }),
        100..=103 => {
            let equip = match slot {
                100 => EquipSlot::Feet,
                101 => EquipSlot::Legs,
                102 => EquipSlot::Chest,
                _ => EquipSlot::Head,
            };
            Some(SlotTarget::MobEquip {
                mob: mob_index,
                equip,
            })
        }
        400 if crate::entity::mob::is_horse_like(mob.kind) => {
            Some(SlotTarget::MobHorseSaddle(mob_index))
        }
        401 if mob.kind == MobKind::Horse => Some(SlotTarget::MobHorseArmor(mob_index)),
        500..=514 if crate::entity::mob::is_horse_like(mob.kind) && mob.horse_chest => {
            let index = (slot - 500) as usize;
            (index < mob.horse_storage.len())
                .then_some(SlotTarget::MobHorseStorage { mob: mob_index, index })
        }
        _ => None,
    }
}

fn resolve_entity_slot(app: &App, entity: super::dispatcher::CommandEntity, slot: i32) -> Option<SlotTarget> {
    match entity {
        super::dispatcher::CommandEntity::Player => resolve_player_slot(app, slot),
        super::dispatcher::CommandEntity::Mob(index) => resolve_mob_slot(app, index, slot),
        super::dispatcher::CommandEntity::Boat(_)
        | super::dispatcher::CommandEntity::Minecart(_) => None,
    }
}

fn horse_armor_stack(armor: crate::render::entity::variants::HorseArmor) -> crate::inventory::ItemStack {
    let name = match armor {
        crate::render::entity::variants::HorseArmor::Leather => "leather_horse_armor",
        crate::render::entity::variants::HorseArmor::Iron => "iron_horse_armor",
        crate::render::entity::variants::HorseArmor::Gold => "golden_horse_armor",
        crate::render::entity::variants::HorseArmor::Diamond => "diamond_horse_armor",
    };
    let id = crate::minecraft_data::item_id_by_name(name).unwrap_or(0) as u16;
    crate::inventory::ItemStack::new_item(id, 1)
}

fn command_slot_get(app: &App, target: SlotTarget) -> Option<SlotValue> {
    match target {
        SlotTarget::PlayerInventory(slot) => {
            if slot >= crate::inventory::INVENTORY_TOTAL {
                return None;
            }
            Some(SlotValue {
                stack: app.inventory.slots[slot],
                meta: app.inventory.meta(slot).cloned(),
            })
        }
        SlotTarget::PlayerEnder(slot) => {
            if slot >= crate::world::block_entity::ender_chest::ENDER_CHEST_SLOTS {
                return None;
            }
            let uuid = super::dispatcher::local_player_uuid(app);
            let state = app.ender_chests.get(uuid);
            Some(SlotValue {
                stack: state.map(|s| s.slots[slot]).unwrap_or(crate::inventory::ItemStack::EMPTY),
                meta: state.and_then(|s| s.metas[slot].clone()),
            })
        }
        SlotTarget::MobEquip { mob, equip } => {
            let mob = app.mobs.get(mob)?;
            let item = match equip {
                EquipSlot::Feet => &mob.equipment.feet,
                EquipSlot::Legs => &mob.equipment.legs,
                EquipSlot::Chest => &mob.equipment.chest,
                EquipSlot::Head => &mob.equipment.head,
                EquipSlot::MainHand => &mob.equipment.main_hand,
                EquipSlot::OffHand => &mob.equipment.off_hand,
            };
            Some(SlotValue {
                stack: item.stack,
                meta: item.meta.clone(),
            })
        }
        SlotTarget::MobHorseSaddle(mob) => {
            let mob = app.mobs.get(mob)?;
            let stack = if mob.horse_saddled {
                let id = crate::minecraft_data::item_id_by_name("saddle").unwrap_or(0) as u16;
                crate::inventory::ItemStack::new_item(id, 1)
            } else {
                crate::inventory::ItemStack::EMPTY
            };
            Some(SlotValue { stack, meta: None })
        }
        SlotTarget::MobHorseArmor(mob) => {
            let mob = app.mobs.get(mob)?;
            let stack = mob
                .variants
                .horse_armor
                .map(horse_armor_stack)
                .unwrap_or(crate::inventory::ItemStack::EMPTY);
            Some(SlotValue { stack, meta: None })
        }
        SlotTarget::MobHorseStorage { mob, index } => {
            let mob = app.mobs.get(mob)?;
            let stack = mob
                .horse_storage
                .get(index)
                .copied()
                .unwrap_or(crate::inventory::ItemStack::EMPTY);
            Some(SlotValue { stack, meta: None })
        }
    }
}

fn horse_armor_of_item(stack: crate::inventory::ItemStack) -> Option<crate::render::entity::variants::HorseArmor> {
    match command_stack_name(stack)?.as_str() {
        "leather_horse_armor" => Some(crate::render::entity::variants::HorseArmor::Leather),
        "iron_horse_armor" => Some(crate::render::entity::variants::HorseArmor::Iron),
        "golden_horse_armor" | "gold_horse_armor" => {
            Some(crate::render::entity::variants::HorseArmor::Gold)
        }
        "diamond_horse_armor" => Some(crate::render::entity::variants::HorseArmor::Diamond),
        _ => None,
    }
}

/// Contrôle `SlotAccess.set` (`createEquipmentSlotAccess`) : les slots
/// pieds/jambes/torse n'acceptent qu'une pièce d'armure compatible (ou vide).
fn slot_accepts_item(target: SlotTarget, stack: crate::inventory::ItemStack) -> bool {
    if stack.is_empty() {
        return true;
    }
    let armor_filter = |armor_index: usize| {
        armor_index == 3
            || crate::inventory::armor_slot_index_for(stack) == Some(armor_index)
    };
    match target {
        SlotTarget::PlayerInventory(slot) if (36..40).contains(&slot) => {
            armor_filter(slot - 36)
        }
        SlotTarget::MobEquip { equip, .. } => match equip {
            EquipSlot::Feet => armor_filter(0),
            EquipSlot::Legs => armor_filter(1),
            EquipSlot::Chest => armor_filter(2),
            EquipSlot::Head => true,
            EquipSlot::MainHand | EquipSlot::OffHand => true,
        },
        SlotTarget::MobHorseSaddle(_) => {
            command_stack_name(stack).as_deref() == Some("saddle")
        }
        SlotTarget::MobHorseArmor(_) => horse_armor_of_item(stack).is_some(),
        _ => true,
    }
}

fn command_slot_set(app: &mut App, target: SlotTarget, value: SlotValue) -> bool {
    if !slot_accepts_item(target, value.stack) {
        return false;
    }
    match target {
        SlotTarget::PlayerInventory(slot) => {
            if slot >= crate::inventory::INVENTORY_TOTAL {
                return false;
            }
            app.inventory.slots[slot] = value.stack;
            app.inventory.set_meta(slot, value.meta);
            true
        }
        SlotTarget::PlayerEnder(slot) => {
            if slot >= crate::world::block_entity::ender_chest::ENDER_CHEST_SLOTS {
                return false;
            }
            let uuid = super::dispatcher::local_player_uuid(app);
            let mut state = app
                .ender_chests
                .get(uuid)
                .cloned()
                .unwrap_or_default();
            state.slots[slot] = value.stack;
            state.metas[slot] = value.meta;
            state.raw[slot] = None;
            app.ender_chests.insert(uuid, state);
            true
        }
        SlotTarget::MobEquip { mob, equip } => {
            let Some(mob) = app.mobs.get_mut(mob) else {
                return false;
            };
            let item = match equip {
                EquipSlot::Feet => &mut mob.equipment.feet,
                EquipSlot::Legs => &mut mob.equipment.legs,
                EquipSlot::Chest => &mut mob.equipment.chest,
                EquipSlot::Head => &mut mob.equipment.head,
                EquipSlot::MainHand => &mut mob.equipment.main_hand,
                EquipSlot::OffHand => &mut mob.equipment.off_hand,
            };
            item.stack = value.stack;
            item.meta = value.meta;
            item.raw = None;
            true
        }
        SlotTarget::MobHorseSaddle(mob) => {
            let Some(mob) = app.mobs.get_mut(mob) else {
                return false;
            };
            mob.horse_saddled = !value.stack.is_empty();
            true
        }
        SlotTarget::MobHorseArmor(mob) => {
            let Some(mob) = app.mobs.get_mut(mob) else {
                return false;
            };
            mob.variants.horse_armor = if value.stack.is_empty() {
                None
            } else {
                horse_armor_of_item(value.stack)
            };
            true
        }
        SlotTarget::MobHorseStorage { mob, index } => {
            let Some(mob) = app.mobs.get_mut(mob) else {
                return false;
            };
            if index >= mob.horse_storage.len() {
                return false;
            }
            mob.horse_storage[index] = value.stack;
            true
        }
    }
}

/// Crée paresseusement le block entity par défaut d'un bloc conteneur du
/// monde sans état au registre (un `/setblock … chest` sans NBT ne crée pas
/// de block entity dans ce moteur, cf. `BlockInput.place` ; Vanilla en a
/// toujours un). Sans effet sur les blocs non conteneurs.
fn ensure_block_container(app: &App, pos: [i32; 3]) {
    use crate::world::block_entity::BlockEntity;
    let key = (pos[0], pos[1], pos[2]);
    if crate::world::block_entity::get(key).is_some() {
        return;
    }
    let Ok(world) = app.world.lock() else {
        return;
    };
    let block_id = world.get_block_world(pos[0], pos[1], pos[2]);
    let name = crate::minecraft_data::block_name(block_id);
    let be = match name {
        "chest" | "trapped_chest" => Some(BlockEntity::Chest(
            crate::world::block_entity::ChestState::single(),
        )),
        "barrel" => Some(BlockEntity::Barrel(
            crate::world::block_entity::BarrelState::single(),
        )),
        "hopper" => Some(BlockEntity::Hopper(
            crate::world::block_entity::HopperState::default(),
        )),
        "furnace" | "smoker" | "blast_furnace" => {
            let kind = crate::container::furnace::FurnaceKind::from_name(name)
                .unwrap_or_default();
            Some(BlockEntity::Furnace(
                crate::container::furnace::FurnaceState::new(kind),
            ))
        }
        "dispenser" => Some(BlockEntity::Dispenser(
            crate::world::block_entity::DispenserState::new(false),
        )),
        "dropper" => Some(BlockEntity::Dispenser(
            crate::world::block_entity::DispenserState::new(true),
        )),
        _ => None,
    };
    drop(world);
    if let Some(be) = be {
        crate::world::block_entity::store(key, be);
    }
}

fn block_target_value(
    app: &App,
    pos: [i32; 3],
    slot: i32,
    value: SlotValue,
) -> Result<(), CommandSyntaxException> {
    let key = (pos[0], pos[1], pos[2]);
    ensure_block_container(app, pos);
    let Some(be) = crate::world::block_entity::get(key) else {
        return Err(simple(fmt_msg(
            "commands.item.target.not_a_container",
            "Target position %s, %s, %s is not a container",
            &[pos[0].to_string(), pos[1].to_string(), pos[2].to_string()],
        )));
    };
    let size = be.slots().len();
    if size == 0 {
        return Err(simple(fmt_msg(
            "commands.item.target.not_a_container",
            "Target position %s, %s, %s is not a container",
            &[pos[0].to_string(), pos[1].to_string(), pos[2].to_string()],
        )));
    }
    if slot < 0 || slot as usize >= size {
        return Err(simple(fmt_msg(
            "commands.item.target.no_such_slot",
            "The target does not have slot %s",
            &[slot.to_string()],
        )));
    }
    let slot = slot as usize;
    // Vérifie la pile avant d'écrire (les conteneurs acceptent tout).
    let mut be = be;
    be.slots_mut()[slot] = value.stack;
    crate::world::block_entity::store(key, be);
    crate::world::block_entity::clear_item_meta_slot(key, slot);
    if let Some(meta) = value.meta {
        let mut metas = crate::container::block_entity_meta_at(key).unwrap_or_default();
        if metas.len() <= slot {
            metas.resize(slot + 1, None);
        }
        metas[slot] = Some(meta);
        crate::container::store_block_entity_meta(key, metas);
    }
    Ok(())
}

fn block_source_value(app: &App, pos: [i32; 3], slot: i32) -> Result<SlotValue, CommandSyntaxException> {
    let key = (pos[0], pos[1], pos[2]);
    ensure_block_container(app, pos);
    let Some(be) = crate::world::block_entity::get(key) else {
        return Err(simple(fmt_msg(
            "commands.item.source.not_a_container",
            "Source position %s, %s, %s is not a container",
            &[pos[0].to_string(), pos[1].to_string(), pos[2].to_string()],
        )));
    };
    let size = be.slots().len();
    if size == 0 {
        return Err(simple(fmt_msg(
            "commands.item.source.not_a_container",
            "Source position %s, %s, %s is not a container",
            &[pos[0].to_string(), pos[1].to_string(), pos[2].to_string()],
        )));
    }
    if slot < 0 || slot as usize >= size {
        return Err(simple(fmt_msg(
            "commands.item.source.no_such_slot",
            "The source does not have slot %s",
            &[slot.to_string()],
        )));
    }
    let slot = slot as usize;
    Ok(SlotValue {
        stack: be.slots()[slot],
        meta: crate::world::block_entity::item_meta_at(key, slot),
    })
}

fn loaded_block_pos(
    app: &App,
    ctx: &Context,
    key: &str,
) -> Result<[i32; 3], CommandSyntaxException> {
    resolve_data_block_arg(app, ctx, key)
}

fn entity_slot_value(
    app: &App,
    entity: super::dispatcher::CommandEntity,
    slot: i32,
) -> Option<SlotValue> {
    resolve_entity_slot(app, entity, slot).and_then(|target| command_slot_get(app, target))
}

/// Applique le modificateur `modifier` (data pack `item_modifiers`) si présent
/// dans le contexte (`replace … from … <modifier>` ou `modify`).
fn apply_item_modifier_arg(
    app: &mut App,
    ctx: &Context,
    value: &mut SlotValue,
) -> Result<(), CommandSyntaxException> {
    let Some(id) = arg_str(ctx, "modifier") else {
        return Ok(());
    };
    let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
    apply_item_modifier_by_id(app, &id, value, source)
}

fn apply_item_modifier_by_id(
    app: &mut App,
    id: &str,
    value: &mut SlotValue,
    source: Option<&super::dispatcher::SourceEntity>,
) -> Result<(), CommandSyntaxException> {
    let normalized = crate::world::data_pack::normalize_function_id(id);
    let modifier = app
        .world
        .lock()
        .ok()
        .and_then(|world| world.data_packs.item_modifier(&normalized).cloned())
        .ok_or_else(|| {
            simple(fmt_msg(
                "item_modifier.unknown",
                "Unknown item modifier: %s",
                &[normalized.clone()],
            ))
        })?;
    apply_item_modifier_json(app, &modifier, value, source)
}

fn number_provider_float(app: &mut App, value: &serde_json::Value) -> Result<f32, CommandSyntaxException> {
    use serde_json::Value;
    match value {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0) as f32),
        Value::Object(obj) => {
            let kind = obj
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("minecraft:constant");
            match kind.strip_prefix("minecraft:").unwrap_or(kind) {
                "constant" => Ok(obj
                    .get("value")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f32),
                "uniform" => {
                    let min = number_provider_float(
                        app,
                        obj.get("min").ok_or_else(|| simple("Missing uniform min"))?,
                    )?;
                    let max = number_provider_float(
                        app,
                        obj.get("max").ok_or_else(|| simple("Missing uniform max"))?,
                    )?;
                    let lo = min.round() as i32;
                    let hi = max.round() as i32;
                    if hi <= lo {
                        return Ok(lo as f32);
                    }
                    let span = (hi as i64 - lo as i64 + 1).max(1) as u64;
                    let roll = crate::entity::rand_int(&mut app.rng, span.min(u32::MAX as u64) as u32);
                    Ok((lo + roll as i32) as f32)
                }
                other => Err(simple(format!(
                    "Unsupported number provider '{}'",
                    other
                ))),
            }
        }
        _ => Err(simple("Invalid number provider")),
    }
}

/// Fusion récursive de compounds NBT (`CompoundTag.merge`, utilisé par
/// `SetNbtFunction`) : les clés absentes sont ajoutées, les compounds
/// fusionnent récursivement, les autres valeurs sont remplacées.
fn merge_nbt_compound(dst: &mut NbtTag, src: &NbtTag) {
    if let NbtTag::Compound(dst_entries) = dst {
        if let NbtTag::Compound(src_entries) = src {
            for (key, value) in src_entries {
                if let Some(pos) = dst_entries.iter().position(|(k, _)| k == key) {
                    merge_nbt_compound(&mut dst_entries[pos].1, value);
                } else {
                    dst_entries.push((key.clone(), value.clone()));
                }
            }
            return;
        }
    }
    *dst = src.clone();
}

fn apply_item_modifier_json(
    app: &mut App,
    modifier: &serde_json::Value,
    value: &mut SlotValue,
    source: Option<&super::dispatcher::SourceEntity>,
) -> Result<(), CommandSyntaxException> {
    use serde_json::Value;
    match modifier {
        Value::Array(items) => {
            for item in items {
                apply_item_modifier_json(app, item, value, source)?;
            }
            Ok(())
        }
        Value::Object(obj) => {
            // Conditions d'un modificateur : non évaluées dans ce contexte
            // (documenté) — un modificateur conditionnel est un no-op.
            if obj
                .get("conditions")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
            {
                return Ok(());
            }
            let function = obj
                .get("function")
                .and_then(Value::as_str)
                .unwrap_or("");
            let short = function.strip_prefix("minecraft:").unwrap_or(function);
            match short {
                // `LimitCount` + `IntRange` (`LimitCount.java`, `IntRange.java`) :
                // `limit` est un scalaire (`exact`) ou `{min?, max?}` de
                // `NumberProvider` ; `getInt = round(getFloat)`.
                "limit_count" => {
                    let limit = obj
                        .get("limit")
                        .ok_or_else(|| simple("Missing limit_count limit"))?;
                    let (lo, hi) = match limit {
                        Value::Number(n) => {
                            let v = n.as_f64().unwrap_or(0.0) as i32;
                            (Some(v), Some(v))
                        }
                        Value::Object(range) => {
                            // Ordre d'évaluation `Mth.clamp(v, min.getInt, max.getInt)` :
                            // min d'abord, max ensuite.
                            let min = match range.get("min") {
                                Some(v) => Some(
                                    number_provider_float(app, v)?.round() as i32,
                                ),
                                None => None,
                            };
                            let max = match range.get("max") {
                                Some(v) => Some(
                                    number_provider_float(app, v)?.round() as i32,
                                ),
                                None => None,
                            };
                            (min, max)
                        }
                        _ => return Err(simple("Invalid limit_count limit")),
                    };
                    let count = i32::from(value.stack.count);
                    let clamped = match (lo, hi) {
                        (None, None) => count,
                        (Some(min), None) => count.max(min),
                        (None, Some(max)) => count.min(max),
                        (Some(min), Some(max)) => {
                            if count < min {
                                min
                            } else if count > max {
                                max
                            } else {
                                count
                            }
                        }
                    };
                    let clamped = clamped.clamp(0, i32::from(u8::MAX)) as u8;
                    value.stack.count = clamped;
                    if clamped == 0 {
                        value.meta = None;
                    }
                }
                // `CopyNameFunction` : seule la source `this` (`THIS_ENTITY`)
                // est fournie par `ItemCommands.applyModifier` (`ORIGIN` +
                // `THIS_ENTITY`) ; seuls les mobs du moteur portent un nom
                // personnalisé (`Mob.custom_name`, joueur non modélisable ici).
                "copy_name" => {
                    let from = obj
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or("this");
                    if from == "this" {
                        if let Some(super::dispatcher::SourceEntity::Mob { index, .. }) = source {
                            if let Some(name) = app
                                .mobs
                                .get(*index)
                                .and_then(|mob| mob.custom_name.clone())
                            {
                                let mut meta = value.meta.clone().unwrap_or_default();
                                meta.custom_name = Some(name);
                                value.meta = Some(meta);
                            }
                        }
                    }
                }
                "set_count" => {
                    let count = number_provider_float(
                        app,
                        obj.get("count")
                            .ok_or_else(|| simple("Missing set_count count"))?,
                    )?
                    .round() as i32;
                    let add = obj.get("add").and_then(Value::as_bool).unwrap_or(false);
                    let base = if add { i32::from(value.stack.count) } else { 0 };
                    let max = i32::from(value.stack.max_stack().max(1));
                    let new_count = (base + count).clamp(0, max);
                    value.stack.count = new_count as u8;
                    if new_count == 0 {
                        value.meta = None;
                    }
                }
                "set_name" => {
                    if let Some(name) = obj.get("name") {
                        let text = components::to_plain_text(&components::from_json(name));
                        if !text.is_empty() {
                            let mut meta = value.meta.clone().unwrap_or_default();
                            meta.custom_name = Some(text);
                            value.meta = Some(meta);
                        }
                    }
                }
                "set_lore" => {
                    let replace = obj
                        .get("replace")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    let lines: Vec<String> = obj
                        .get("lore")
                        .and_then(Value::as_array)
                        .map(|list| {
                            list.iter()
                                .map(|line| {
                                    components::to_plain_text(&components::from_json(line))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if replace || !lines.is_empty() {
                        let mut meta = value.meta.clone().unwrap_or_default();
                        if replace {
                            meta.lore.clear();
                        }
                        meta.lore.extend(lines);
                        value.meta = if meta.is_empty() { None } else { Some(meta) };
                    }
                }
                "set_damage" => {
                    if value.stack.is_damageable() {
                        let max = value.stack.max_damage();
                        if max > 0 {
                            let damage = number_provider_float(
                                app,
                                obj.get("damage")
                                    .ok_or_else(|| simple("Missing set_damage damage"))?,
                            )?;
                            let add = obj
                                .get("add")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let base = if add {
                                1.0 - value.stack.damage as f32 / max as f32
                            } else {
                                0.0
                            };
                            let lost = 1.0 - (damage + base).clamp(0.0, 1.0);
                            let new_damage = (lost * max as f32).floor().max(0.0) as u16;
                            value.stack.damage = new_damage;
                            let mut meta = value.meta.clone().unwrap_or_default();
                            meta.damage = new_damage as i32;
                            value.meta = if meta.is_empty() { None } else { Some(meta) };
                        }
                    }
                }
                "set_enchantments" => {
                    let map = obj
                        .get("enchantments")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    let add = obj
                        .get("add")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let is_book = command_stack_name(value.stack).as_deref() == Some("book");
                    if is_book {
                        if let Some(id) = crate::minecraft_data::item_id_by_name("enchanted_book") {
                            value.stack.id = id as u16;
                            value.stack.item = true;
                        }
                    }
                    let mut meta = value.meta.clone().unwrap_or_default();
                    for (raw_id, level_value) in map {
                        let level = number_provider_float(app, &level_value)?.round() as i32;
                        let short = raw_id.strip_prefix("minecraft:").unwrap_or(&raw_id);
                        let current = meta.level(short);
                        let new_level = if add {
                            (current + level).max(0)
                        } else {
                            level.max(0)
                        };
                        if new_level == 0 {
                            meta.remove(short);
                        } else if let Some(slot) = meta
                            .enchantments
                            .iter_mut()
                            .find(|e| e.id.strip_prefix("minecraft:").unwrap_or(&e.id) == short)
                        {
                            slot.level = new_level;
                        } else {
                            meta.enchantments.push(
                                crate::minecraft_data::EnchantmentInstance::new(short, new_level),
                            );
                        }
                    }
                    value.meta = if meta.is_empty() { None } else { Some(meta) };
                }
                "enchant_randomly" => {
                    use crate::minecraft_data::{all_enchantments, can_enchant, enchantment};
                    let original_name = command_stack_name(value.stack).unwrap_or_default();
                    let is_book = original_name == "book";
                    let whitelist: Vec<&str> = obj
                        .get("enchantments")
                        .and_then(Value::as_array)
                        .map(|list| {
                            list.iter()
                                .filter_map(Value::as_str)
                                .map(|s| s.strip_prefix("minecraft:").unwrap_or(s))
                                .collect()
                        })
                        .unwrap_or_default();
                    let candidates: Vec<(&str, i32)> = if whitelist.is_empty() {
                        all_enchantments()
                            .iter()
                            .filter(|e| {
                                e.discoverable
                                    && (is_book || can_enchant(&original_name, &e.name))
                            })
                            .map(|e| (e.name.as_str(), e.max_level))
                            .collect()
                    } else {
                        whitelist
                            .into_iter()
                            .filter_map(enchantment)
                            .map(|e| (e.name.as_str(), e.max_level))
                            .collect()
                    };
                    if !candidates.is_empty() {
                        let idx = crate::entity::rand_int(&mut app.rng, candidates.len() as u32)
                            as usize;
                        let (name, max_level) = candidates[idx.min(candidates.len() - 1)];
                        let level = 1 + crate::entity::rand_int(
                            &mut app.rng,
                            max_level.max(1) as u32,
                        ) as i32;
                        if is_book {
                            if let Some(id) =
                                crate::minecraft_data::item_id_by_name("enchanted_book")
                            {
                                value.stack.id = id as u16;
                                value.stack.item = true;
                            }
                        }
                        let mut meta = value.meta.clone().unwrap_or_default();
                        if let Some(slot) = meta
                            .enchantments
                            .iter_mut()
                            .find(|e| e.id.strip_prefix("minecraft:").unwrap_or(&e.id) == name)
                        {
                            slot.level = level;
                        } else {
                            meta.enchantments
                                .push(crate::minecraft_data::EnchantmentInstance::new(name, level));
                        }
                        value.meta = Some(meta);
                    }
                }
                "enchant_with_levels" => {
                    let levels = number_provider_float(
                        app,
                        obj.get("levels")
                            .ok_or_else(|| simple("Missing enchant_with_levels levels"))?,
                    )?
                    .round() as i32;
                    let treasure = obj
                        .get("treasure")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    crate::minecraft_data::loot::enchant_item_with_levels(
                        &mut value.stack,
                        &mut value.meta,
                        levels,
                        treasure,
                        &mut app.rng,
                    );
                }
                "set_potion" => {
                    let id = obj.get("id").and_then(Value::as_str).unwrap_or("");
                    let short = id.strip_prefix("minecraft:").unwrap_or(id);
                    if !short.is_empty() {
                        let mut meta = value.meta.clone().unwrap_or_default();
                        meta.potion = Some(short.to_string());
                        value.meta = Some(meta);
                    }
                }
                "set_nbt" => {
                    let raw = obj.get("nbt").and_then(Value::as_str).unwrap_or("");
                    let source = parse_snbt(raw)?;
                    if !matches!(source, NbtTag::Compound(_)) {
                        return Err(simple("set_nbt requires a compound tag"));
                    }
                    let mut base = value.meta.clone().unwrap_or_default().to_nbt();
                    merge_nbt_compound(&mut base, &source);
                    let meta = crate::minecraft_data::ItemMeta::from_nbt(&base);
                    value.stack.damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
                    value.meta = if meta.is_empty() { None } else { Some(meta) };
                }
                other => {
                    return Err(simple(format!(
                        "Unsupported item modifier function '{}'",
                        if other.is_empty() { function } else { other }
                    )))
                }
            }
            Ok(())
        }
        _ => Err(simple("Invalid item modifier")),
    }
}

fn exec_item_set_block(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let pos = loaded_block_pos(app, ctx, "pos")?;
    let slot = ctx.int("slot").unwrap_or(0);
    let value = item_arg_value(ctx)?;
    let display = command_stack_display_name(&value);
    block_target_value(app, pos, slot, value)?;
    success(
        ctx,
        fmt_msg(
            "commands.item.block.set.success",
            "Replaced a slot at %s, %s, %s with %s",
            &[
                pos[0].to_string(),
                pos[1].to_string(),
                pos[2].to_string(),
                display,
            ],
        ),
    );
    Ok(1)
}

fn exec_item_set_entity(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = arg_entity(ctx, "targets").unwrap_or_default();
    let entities = super::dispatcher::resolve_command_entities(app, ctx, &raw)?;
    if entities.is_empty() {
        return Err(simple(msg(
            "argument.entity.notfound.entity",
            "No entity was found",
        )));
    }
    let slot = ctx.int("slot").unwrap_or(0);
    let value = item_arg_value(ctx)?;
    let display = command_stack_display_name(&value);
    let mut accepted: Vec<super::dispatcher::CommandEntity> = Vec::new();
    for entity in entities {
        if let Some(target) = resolve_entity_slot(app, entity, slot) {
            if command_slot_set(app, target, value.clone()) {
                accepted.push(entity);
            }
        }
    }
    if accepted.is_empty() {
        return Err(simple(fmt_msg(
            "commands.item.target.no_changed.known_item",
            "No targets accepted item %s into slot %s",
            &[display, slot.to_string()],
        )));
    }
    if accepted.len() == 1 {
        let name = super::dispatcher::command_entity_display_name(app, &accepted[0]);
        success(
            ctx,
            fmt_msg(
                "commands.item.entity.set.success.single",
                "Replaced a slot on %s with %s",
                &[name, display],
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.item.entity.set.success.multiple",
                "Replaced a slot on %s entities with %s",
                &[accepted.len().to_string(), display],
            ),
        );
    }
    Ok(accepted.len() as i32)
}

fn item_source_block(app: &App, ctx: &Context) -> Result<SlotValue, CommandSyntaxException> {
    let pos = loaded_block_pos(app, ctx, "source")?;
    let slot = ctx.int("sourceSlot").unwrap_or(0);
    block_source_value(app, pos, slot)
}

fn item_source_entity(app: &App, ctx: &Context) -> Result<SlotValue, CommandSyntaxException> {
    let raw = arg_entity(ctx, "source").unwrap_or_default();
    let entity = super::dispatcher::resolve_command_entity(app, ctx, &raw)?;
    let slot = ctx.int("sourceSlot").unwrap_or(0);
    entity_slot_value(app, entity, slot).ok_or_else(|| {
        simple(fmt_msg(
            "commands.item.source.no_such_slot",
            "The source does not have slot %s",
            &[slot.to_string()],
        ))
    })
}

fn item_set_block_from_value(
    app: &mut App,
    ctx: &mut Context,
    mut value: SlotValue,
) -> Result<i32, CommandSyntaxException> {
    let pos = loaded_block_pos(app, ctx, "pos")?;
    let slot = ctx.int("slot").unwrap_or(0);
    apply_item_modifier_arg(app, ctx, &mut value)?;
    let display = command_stack_display_name(&value);
    block_target_value(app, pos, slot, value)?;
    success(
        ctx,
        fmt_msg(
            "commands.item.block.set.success",
            "Replaced a slot at %s, %s, %s with %s",
            &[
                pos[0].to_string(),
                pos[1].to_string(),
                pos[2].to_string(),
                display,
            ],
        ),
    );
    Ok(1)
}

fn item_set_entity_from_value(
    app: &mut App,
    ctx: &mut Context,
    mut value: SlotValue,
) -> Result<i32, CommandSyntaxException> {
    let raw = arg_entity(ctx, "targets").unwrap_or_default();
    let entities = super::dispatcher::resolve_command_entities(app, ctx, &raw)?;
    if entities.is_empty() {
        return Err(simple(msg(
            "argument.entity.notfound.entity",
            "No entity was found",
        )));
    }
    let slot = ctx.int("slot").unwrap_or(0);
    // `applyModifier` est appliqué avant la copie dans chaque cible.
    apply_item_modifier_arg(app, ctx, &mut value)?;
    let display = command_stack_display_name(&value);
    let mut accepted: Vec<super::dispatcher::CommandEntity> = Vec::new();
    for entity in entities {
        if let Some(target) = resolve_entity_slot(app, entity, slot) {
            if command_slot_set(app, target, value.clone()) {
                accepted.push(entity);
            }
        }
    }
    if accepted.is_empty() {
        return Err(simple(fmt_msg(
            "commands.item.target.no_changed.known_item",
            "No targets accepted item %s into slot %s",
            &[display, slot.to_string()],
        )));
    }
    if accepted.len() == 1 {
        let name = super::dispatcher::command_entity_display_name(app, &accepted[0]);
        success(
            ctx,
            fmt_msg(
                "commands.item.entity.set.success.single",
                "Replaced a slot on %s with %s",
                &[name, display],
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.item.entity.set.success.multiple",
                "Replaced a slot on %s entities with %s",
                &[accepted.len().to_string(), display],
            ),
        );
    }
    Ok(accepted.len() as i32)
}

fn exec_item_from_block_to_block(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let value = item_source_block(app, ctx)?;
    item_set_block_from_value(app, ctx, value)
}

fn exec_item_from_entity_to_block(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let value = item_source_entity(app, ctx)?;
    item_set_block_from_value(app, ctx, value)
}

fn exec_item_from_block_to_entity(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let value = item_source_block(app, ctx)?;
    item_set_entity_from_value(app, ctx, value)
}

fn exec_item_from_entity_to_entity(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let value = item_source_entity(app, ctx)?;
    item_set_entity_from_value(app, ctx, value)
}

fn exec_item_modify_block(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let pos = loaded_block_pos(app, ctx, "pos")?;
    let slot = ctx.int("slot").unwrap_or(0);
    // `ResourceLocationArgument.getItemModifier` est résolu avant l'accès au
    // conteneur (ordre d'évaluation des arguments Java).
    let id = arg_str(ctx, "modifier").unwrap_or_default();
    let normalized = crate::world::data_pack::normalize_function_id(&id);
    if app
        .world
        .lock()
        .ok()
        .and_then(|world| world.data_packs.item_modifier(&normalized).cloned())
        .is_none()
    {
        return Err(simple(fmt_msg(
            "item_modifier.unknown",
            "Unknown item modifier: %s",
            &[normalized],
        )));
    }
    let key = (pos[0], pos[1], pos[2]);
    ensure_block_container(app, pos);
    let Some(be) = crate::world::block_entity::get(key) else {
        return Err(simple(fmt_msg(
            "commands.item.target.not_a_container",
            "Target position %s, %s, %s is not a container",
            &[pos[0].to_string(), pos[1].to_string(), pos[2].to_string()],
        )));
    };
    if be.slots().is_empty() {
        return Err(simple(fmt_msg(
            "commands.item.target.not_a_container",
            "Target position %s, %s, %s is not a container",
            &[pos[0].to_string(), pos[1].to_string(), pos[2].to_string()],
        )));
    }
    if slot < 0 || slot as usize >= be.slots().len() {
        return Err(simple(fmt_msg(
            "commands.item.target.no_such_slot",
            "The target does not have slot %s",
            &[slot.to_string()],
        )));
    }
    let mut value = SlotValue {
        stack: be.slots()[slot as usize],
        meta: crate::world::block_entity::item_meta_at(key, slot as usize),
    };
    let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
    apply_item_modifier_by_id(app, &id, &mut value, source)?;
    let display = command_stack_display_name(&value);
    block_target_value(app, pos, slot, value)?;
    success(
        ctx,
        fmt_msg(
            "commands.item.block.set.success",
            "Replaced a slot at %s, %s, %s with %s",
            &[
                pos[0].to_string(),
                pos[1].to_string(),
                pos[2].to_string(),
                display,
            ],
        ),
    );
    Ok(1)
}

fn exec_item_modify_entity(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = arg_entity(ctx, "targets").unwrap_or_default();
    let entities = super::dispatcher::resolve_command_entities(app, ctx, &raw)?;
    if entities.is_empty() {
        return Err(simple(msg(
            "argument.entity.notfound.entity",
            "No entity was found",
        )));
    }
    let slot = ctx.int("slot").unwrap_or(0);
    let id = arg_str(ctx, "modifier").unwrap_or_default();
    // Valide le modificateur même si les cibles n'ont pas de slot.
    let normalized = crate::world::data_pack::normalize_function_id(&id);
    if app
        .world
        .lock()
        .ok()
        .and_then(|world| world.data_packs.item_modifier(&normalized).cloned())
        .is_none()
    {
        return Err(simple(fmt_msg(
            "item_modifier.unknown",
            "Unknown item modifier: %s",
            &[normalized],
        )));
    }
    let mut accepted: Vec<(super::dispatcher::CommandEntity, SlotValue)> = Vec::new();
    for entity in entities {
        let Some(target) = resolve_entity_slot(app, entity, slot) else {
            continue;
        };
        let Some(mut value) = command_slot_get(app, target) else {
            continue;
        };
        let source = ctx.source.as_ref().and_then(|s| s.entity.as_ref());
        apply_item_modifier_by_id(app, &id, &mut value, source)?;
        if command_slot_set(app, target, value.clone()) {
            accepted.push((entity, value));
        }
    }
    if accepted.is_empty() {
        return Err(simple(fmt_msg(
            "commands.item.target.no_changes",
            "No targets accepted item into slot %s",
            &[slot.to_string()],
        )));
    }
    if accepted.len() == 1 {
        let (entity, value) = &accepted[0];
        let name = super::dispatcher::command_entity_display_name(app, entity);
        let display = command_stack_display_name(value);
        success(
            ctx,
            fmt_msg(
                "commands.item.entity.set.success.single",
                "Replaced a slot on %s with %s",
                &[name, display],
            ),
        );
    } else {
        success(
            ctx,
            fmt_msg(
                "commands.item.entity.set.success.multiple",
                "Replaced a slot on %s entities with %s",
                &[accepted.len().to_string(), super::dispatcher::command_entity_display_name(app, &accepted[0].0)],
            ),
        );
    }
    Ok(accepted.len() as i32)
}


// ─────────────────────────── /damage (DamageCommand) ───────────────────────

fn damage_type_short(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

fn damage_type_is_fire(short: &str) -> bool {
    matches!(
        short,
        "in_fire" | "on_fire" | "lava" | "hot_floor" | "unattributed_fireball" | "fireball"
    )
}

fn damage_type_bypasses_armor(short: &str) -> bool {
    matches!(
        short,
        "on_fire"
            | "in_wall"
            | "cramming"
            | "drown"
            | "fly_into_wall"
            | "generic"
            | "wither"
            | "dragon_breath"
            | "starve"
            | "fall"
            | "freeze"
            | "stalagmite"
            | "magic"
            | "indirect_magic"
            | "out_of_world"
            | "generic_kill"
            | "sonic_boom"
            | "outside_border"
    )
}

fn damage_type_bypasses_invulnerability(short: &str) -> bool {
    matches!(short, "out_of_world" | "generic_kill")
}

fn damage_type_bypasses_shield(short: &str) -> bool {
    damage_type_bypasses_armor(short) || matches!(short, "falling_anvil" | "falling_stalactite")
}

fn damage_type_damages_helmet(short: &str) -> bool {
    matches!(
        short,
        "falling_anvil" | "falling_block" | "falling_stalactite"
    )
}

fn damage_type_exhaustion(short: &str) -> f32 {
    if damage_type_is_fire(short) {
        return 0.1;
    }
    match short {
        "lightning_bolt" | "cactus" | "dry_out" | "sweet_berry_bush" | "sting"
        | "mob_attack" | "mob_attack_no_aggro" | "player_attack" | "arrow" | "trident"
        | "mob_projectile" | "fireworks" | "fireball" | "unattributed_fireball"
        | "wither_skull" | "thrown" | "thorns" | "explosion" | "player_explosion"
        | "bad_respawn_point" => 0.1,
        _ => 0.0,
    }
}

fn damage_type_family(short: &str) -> crate::entity::enchant_effects::DamageType {
    use crate::entity::enchant_effects::DamageType;
    if damage_type_is_fire(short) {
        DamageType::Fire
    } else if matches!(short, "fall" | "stalagmite") {
        DamageType::Fall
    } else if matches!(
        short,
        "fireworks" | "explosion" | "player_explosion" | "bad_respawn_point"
    ) {
        DamageType::Explosion
    } else if matches!(
        short,
        "arrow" | "trident" | "mob_projectile" | "wither_skull" | "thrown"
    ) {
        DamageType::Projectile
    } else if short == "freeze" {
        DamageType::Freeze
    } else {
        DamageType::Generic
    }
}

/// Source de dégâts d'une commande `/damage` : type Vanilla (msgId du message
/// de mort), entité `by <entity>` comme auteur et arme renommée éventuelle.
fn damage_source_for_command(
    app: &App,
    short: &str,
    attacker: Option<super::dispatcher::CommandEntity>,
) -> crate::entity::damage_source::DamageSource {
    use crate::entity::damage_source::{DamageCause, DamageSource, FixedName};
    let cause = DamageCause::from_vanilla_id(short).unwrap_or(DamageCause::Generic);
    let mut source = DamageSource::new(cause);
    match attacker {
        Some(super::dispatcher::CommandEntity::Player) => {
            source.attacker = Some(FixedName::new(&app.player_name));
            source.custom_weapon = app
                .inventory
                .held_meta()
                .and_then(|m| m.custom_name.clone())
                .filter(|n| !n.is_empty())
                .map(|n| FixedName::new(&n));
        }
        Some(super::dispatcher::CommandEntity::Mob(index)) => {
            if let Some(mob) = app.mobs.get(index) {
                source.attacker = Some(FixedName::new(
                    &mob
                        .custom_name
                        .clone()
                        .unwrap_or_else(|| mob.kind.display_name()),
                ));
                source.custom_weapon = mob
                    .equipment
                    .main_hand
                    .meta
                    .as_ref()
                    .and_then(|m| m.custom_name.clone())
                    .filter(|n| !n.is_empty())
                    .map(|n| FixedName::new(&n));
            }
        }
        _ => {}
    }
    source
}

fn exec_damage(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let target_raw = arg_entity(ctx, "target").unwrap_or_default();
    let target = super::dispatcher::resolve_command_entity(app, ctx, &target_raw)?;
    let amount = ctx.double("amount").unwrap_or(0.0) as f32;
    let type_id = arg_str(ctx, "damageType")
        .unwrap_or_else(|| "minecraft:generic".to_string());
    let short = damage_type_short(&type_id).to_string();
    // Position / entités de la source (`at <location>` / `by <entity>`).
    let mut source_pos: Option<[f32; 3]> = None;
    let mut attacker: Option<super::dispatcher::CommandEntity> = None;
    if let Some(coords) = ctx.pos("location") {
        let (origin, yaw, pitch) = player_pose(app, ctx)?;
        let p = coords.resolve(origin, yaw, pitch);
        source_pos = Some([p[0] as f32, p[1] as f32, p[2] as f32]);
    }
    if let Some(raw) = arg_entity(ctx, "entity") {
        let entity = super::dispatcher::resolve_command_entity(app, ctx, &raw)?;
        if let Some(pos) = super::dispatcher::command_entity_position(app, &entity) {
            source_pos = Some([pos[0] as f32, pos[1] as f32, pos[2] as f32]);
        }
        attacker = Some(entity);
    }
    // `from <cause>` : entité causale ; le modèle de dégâts ne distingue pas
    // `direct`/`causing` — on valide la cause comme Vanilla.
    if let Some(raw) = arg_entity(ctx, "cause") {
        let _ = super::dispatcher::resolve_command_entity(app, ctx, &raw)?;
    }
    let bypass_invulnerability = damage_type_bypasses_invulnerability(&short);
    let bypass_armor = damage_type_bypasses_armor(&short);
    let bypass_shield = damage_type_bypasses_shield(&short);
    let damage_source = damage_source_for_command(app, &short, attacker);
    let applied = match target {
        super::dispatcher::CommandEntity::Player => {
            let enabled = match short.as_str() {
                "drown" => app.game_rules.get("drowningDamage") != 0,
                "fall" | "stalagmite" => app.game_rules.get("fallDamage") != 0,
                "freeze" => app.game_rules.get("freezeDamage") != 0,
                s if damage_type_is_fire(s) => app.game_rules.get("fireDamage") != 0,
                _ => true,
            };
            if !enabled || amount <= 0.0 {
                false
            } else if let Some(src) = source_pos.filter(|_| !bypass_shield) {
                // `LivingEntity.hurt` : bouclier bloquant → `Player.hurt` voit
                // un montant nul et retourne faux (`commands.damage.invulnerable`).
                if app.try_block_damage(amount, src, bypass_shield, false) {
                    false
                } else {
                    app.sync_armor_context();
                    let applied = app.apply_environment_damage_with_helmet_cause(
                        amount,
                        damage_type_exhaustion(&short),
                        true,
                        bypass_armor,
                        bypass_invulnerability,
                        damage_type_family(&short),
                        damage_type_damages_helmet(&short),
                        damage_source.clone(),
                    );
                    if applied && app.player_health.is_dead()
                        && !app.check_totem_death_protection()
                    {
                        let was_dead = app.dead;
                        app.check_player_death();
                        if !was_dead && app.dead {
                            app.announce_player_death();
                        }
                    }
                    applied
                }
            } else {
                app.sync_armor_context();
                let applied = app.apply_environment_damage_with_helmet_cause(
                    amount,
                    damage_type_exhaustion(&short),
                    true,
                    bypass_armor,
                    bypass_invulnerability,
                    damage_type_family(&short),
                    damage_type_damages_helmet(&short),
                    damage_source.clone(),
                );
                if applied && app.player_health.is_dead()
                    && !app.check_totem_death_protection()
                {
                    let was_dead = app.dead;
                    app.check_player_death();
                    if !was_dead && app.dead {
                        app.announce_player_death();
                    }
                }
                applied
            }
        }
        super::dispatcher::CommandEntity::Mob(index) => {
            if index >= app.mobs.len() {
                false
            } else {
                match attacker {
                    Some(super::dispatcher::CommandEntity::Player) => {
                        app.mobs[index].hurt_from_player(amount)
                    }
                    Some(super::dispatcher::CommandEntity::Mob(attacker_index))
                        if attacker_index != index =>
                    {
                        let kind = app.mobs[attacker_index].kind;
                        app.mobs[index].hurt_from_mob(amount, kind)
                    }
                    _ => {
                        if matches!(
                            short.as_str(),
                            "arrow" | "trident" | "mob_projectile" | "thrown" | "wither_skull"
                        ) {
                            app.mobs[index].hurt_from_projectile(amount)
                        } else if matches!(short.as_str(), "in_fire" | "on_fire" | "lava" | "hot_floor") {
                            app.mobs[index].hurt_kind(amount, crate::entity::mob::DamageKind::Generic)
                        } else if matches!(short.as_str(), "drown" | "freeze") {
                            app.mobs[index].hurt_kind(amount, crate::entity::mob::DamageKind::Water)
                        } else {
                            app.mobs[index].hurt(amount)
                        }
                    }
                }
            }
        }
        super::dispatcher::CommandEntity::Boat(_)
        | super::dispatcher::CommandEntity::Minecart(_) => false,
    };
    if !applied {
        return Err(simple(msg(
            "commands.damage.invulnerable",
            "Target is invulnerable to the given damage type",
        )));
    }
    // Son de blessure Vanilla (`LivingEntity.playHurtSound`).
    let sound_event = match target {
        super::dispatcher::CommandEntity::Player => {
            Some(crate::audio::SoundEvent::PlayerHurt)
        }
        super::dispatcher::CommandEntity::Mob(_) => Some(crate::audio::SoundEvent::MobHurt),
        _ => None,
    };
    let sound_pos = super::dispatcher::command_entity_position(app, &target)
        .map(|p| [p[0] as f32, p[1] as f32 + 1.0, p[2] as f32]);
    if let (Some(audio), Some(event), Some(pos)) =
        (&mut app.audio, sound_event, sound_pos)
    {
        audio.play_at(event, pos);
    }
    let display = super::dispatcher::command_entity_display_name(app, &target);
    let amount_text = java_float_text(format!("{:?}", amount));
    success(
        ctx,
        fmt_msg(
            "commands.damage.success",
            "Applied %s damage to %s",
            &[amount_text, display],
        ),
    );
    Ok(1)
}


// ─────────────────────────── /ride (RideCommand) ───────────────────────────

fn vehicle_ref_entity(vehicle: crate::world::vehicle::VehicleRef) -> super::dispatcher::CommandEntity {
    use super::dispatcher::CommandEntity;
    match vehicle {
        crate::world::vehicle::VehicleRef::Boat(i) => CommandEntity::Boat(i),
        crate::world::vehicle::VehicleRef::Minecart(i) => CommandEntity::Minecart(i),
        crate::world::vehicle::VehicleRef::Horse(i) => CommandEntity::Mob(i),
    }
}

fn mob_passenger_id(index: usize) -> crate::world::vehicle::PassengerId {
    // `0` est réservé au joueur local dans `Boat`/`Minecart::passengers` ;
    // les mobs utilisent `index + 1`.
    index as crate::world::vehicle::PassengerId + 1
}

/// `Entity.getVehicle()` dans le modèle moteur (véhicule du joueur, `ai.riding`
/// des mobs, ou siège de bateau/wagonnet).
fn ride_vehicle_of(
    app: &App,
    entity: super::dispatcher::CommandEntity,
) -> Option<super::dispatcher::CommandEntity> {
    use super::dispatcher::CommandEntity;
    match entity {
        CommandEntity::Player => app
            .player
            .as_ref()
            .and_then(|p| p.riding)
            .map(vehicle_ref_entity),
        CommandEntity::Mob(index) => {
            let mob = app.mobs.get(index)?;
            if let Some(vehicle) = mob.ai.riding {
                return Some(CommandEntity::Mob(vehicle));
            }
            let passenger = mob_passenger_id(index);
            if let Some(i) = app
                .worlds
                .boats
                .iter()
                .position(|boat| boat.passengers.iter().any(|p| *p == Some(passenger)))
            {
                return Some(CommandEntity::Boat(i));
            }
            if let Some(i) = app
                .worlds
                .minecarts
                .iter()
                .position(|cart| cart.passengers.iter().any(|p| *p == Some(passenger)))
            {
                return Some(CommandEntity::Minecart(i));
            }
            None
        }
        CommandEntity::Boat(_) | CommandEntity::Minecart(_) => None,
    }
}

/// `Entity.startRiding(vehicle, true)` (force) dans le modèle moteur. Faux si
/// la monture n'est pas représentable (joueur sur mob non équin, entité sur
/// bateau/wagonnet complet, etc.).
fn ride_force_mount(
    app: &mut App,
    target: super::dispatcher::CommandEntity,
    vehicle: super::dispatcher::CommandEntity,
) -> bool {
    use super::dispatcher::CommandEntity;
    match (target, vehicle) {
        (CommandEntity::Player, CommandEntity::Boat(i)) => {
            let Some(boat) = app.worlds.boats.get_mut(i) else {
                return false;
            };
            if !boat.add_passenger(0) {
                return false;
            }
            if let Some(player) = &mut app.player {
                player.riding = Some(crate::world::vehicle::VehicleRef::Boat(i));
            }
            true
        }
        (CommandEntity::Player, CommandEntity::Minecart(i)) => {
            let Some(cart) = app.worlds.minecarts.get_mut(i) else {
                return false;
            };
            if !cart.add_passenger(0) {
                return false;
            }
            if let Some(player) = &mut app.player {
                player.riding = Some(crate::world::vehicle::VehicleRef::Minecart(i));
            }
            true
        }
        (CommandEntity::Player, CommandEntity::Mob(i)) => {
            let Some(mob) = app.mobs.get(i) else {
                return false;
            };
            // Seuls les chevaux (équidés) et le chameau ont une représentation
            // montée dans `PlayerPhysics::riding` (`VehicleRef::Horse`).
            if (!crate::entity::mob::is_horse_like(mob.kind)
                && mob.kind != crate::entity::registry::MobKind::Camel)
                || mob.is_dead()
            {
                return false;
            }
            if let Some(player) = &mut app.player {
                player.riding = Some(crate::world::vehicle::VehicleRef::Horse(i));
            }
            true
        }
        (CommandEntity::Mob(rider), CommandEntity::Mob(mounted)) => {
            if rider == mounted
                || rider >= app.mobs.len()
                || mounted >= app.mobs.len()
                || app.mobs[rider].is_dead()
                || app.mobs[mounted].is_dead()
            {
                return false;
            }
            let rider_kind = app.mobs[rider].kind;
            let position = {
                let vehicle_mob = &app.mobs[mounted];
                let rider_mob = &app.mobs[rider];
                Mob::riding_position_on(vehicle_mob.position, vehicle_mob, rider_mob)
            };
            let is_ravager = app.mobs[mounted].kind == MobKind::Ravager;
            {
                let rider_mob = &mut app.mobs[rider];
                if rider_mob.leash.is_some() {
                    // `Mob.startRiding` : `dropLeash(true, true)`.
                    rider_mob.drop_leash(true);
                }
                rider_mob.ai.riding = Some(mounted);
                rider_mob.position = position;
                rider_mob.velocity = Vector3::new(0.0, 0.0, 0.0);
            }
            if is_ravager {
                if let Some(ravager) = app.mobs.get_mut(mounted) {
                    ravager.ai.ravager_rider = Some(rider);
                    ravager.ai.ravager_rider_is_raider =
                        crate::entity::mob::is_raider_kind(rider_kind);
                }
            }
            true
        }
        (CommandEntity::Mob(rider), CommandEntity::Boat(i)) => {
            let passenger = mob_passenger_id(rider);
            app.worlds
                .boats
                .get_mut(i)
                .map(|boat| boat.add_passenger(passenger))
                .unwrap_or(false)
        }
        (CommandEntity::Mob(rider), CommandEntity::Minecart(i)) => {
            let passenger = mob_passenger_id(rider);
            app.worlds
                .minecarts
                .get_mut(i)
                .map(|cart| cart.add_passenger(passenger))
                .unwrap_or(false)
        }
        _ => false,
    }
}

/// `Entity.stopRiding()` : renvoie le véhicule quitté (s'il existait).
fn ride_stop_riding(
    app: &mut App,
    target: super::dispatcher::CommandEntity,
) -> Option<super::dispatcher::CommandEntity> {
    use super::dispatcher::CommandEntity;
    match target {
        CommandEntity::Player => {
            let previous = app
                .player
                .as_ref()
                .and_then(|p| p.riding)
                .map(vehicle_ref_entity)?;
            if app.dismount_vehicle() {
                Some(previous)
            } else {
                None
            }
        }
        CommandEntity::Mob(index) => {
            let previous = ride_vehicle_of(app, target)?;
            if app
                .mobs
                .get(index)
                .is_some_and(|mob| mob.ai.riding.is_some())
            {
                app.mobs.get_mut(index)?.stop_riding();
                return Some(previous);
            }
            let passenger = mob_passenger_id(index);
            match previous {
                CommandEntity::Boat(i) => {
                    app.worlds.boats.get_mut(i)?.eject_passenger(passenger);
                    Some(previous)
                }
                CommandEntity::Minecart(i) => {
                    app.worlds.minecarts.get_mut(i)?.eject_passenger(passenger);
                    Some(previous)
                }
                _ => Some(previous),
            }
        }
        CommandEntity::Boat(_) | CommandEntity::Minecart(_) => None,
    }
}

fn exec_ride_mount(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    use super::dispatcher::CommandEntity;
    let target_raw = arg_entity(ctx, "target").unwrap_or_default();
    let vehicle_raw = arg_entity(ctx, "vehicle").unwrap_or_default();
    let target = super::dispatcher::resolve_command_entity(app, ctx, &target_raw)?;
    let vehicle = super::dispatcher::resolve_command_entity(app, ctx, &vehicle_raw)?;
    if let Some(current) = ride_vehicle_of(app, target) {
        return Err(simple(fmt_msg(
            "commands.ride.already_riding",
            "%s is already riding %s",
            &[
                super::dispatcher::command_entity_display_name(app, &target),
                super::dispatcher::command_entity_display_name(app, &current),
            ],
        )));
    }
    if matches!(vehicle, CommandEntity::Player) {
        return Err(simple(msg(
            "commands.ride.mount.failure.cant_ride_players",
            "Players can't be ridden",
        )));
    }
    // Cycle : la cible ne peut pas monter une entité qui est déjà sa passagère
    // (directe ou indirecte).
    let mut cursor = Some(vehicle);
    let mut guard = 0usize;
    while let Some(entity) = cursor {
        if entity == target {
            return Err(simple(msg(
                "commands.ride.mount.failure.loop",
                "Can't mount entity on itself or any of its passengers",
            )));
        }
        cursor = ride_vehicle_of(app, entity);
        guard += 1;
        if guard > 64 {
            break;
        }
    }
    // `target.level() != vehicle.level()` : le moteur ne charge qu'un niveau à
    // la fois (toutes les entités adressables sont dans le même niveau).
    if !ride_force_mount(app, target, vehicle) {
        return Err(simple(fmt_msg(
            "commands.ride.mount.failure.generic",
            "%s couldn't start riding %s",
            &[
                super::dispatcher::command_entity_display_name(app, &target),
                super::dispatcher::command_entity_display_name(app, &vehicle),
            ],
        )));
    }
    success(
        ctx,
        fmt_msg(
            "commands.ride.mount.success",
            "%s started riding %s",
            &[
                super::dispatcher::command_entity_display_name(app, &target),
                super::dispatcher::command_entity_display_name(app, &vehicle),
            ],
        ),
    );
    Ok(1)
}

fn exec_ride_dismount(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let target_raw = arg_entity(ctx, "target").unwrap_or_default();
    let target = super::dispatcher::resolve_command_entity(app, ctx, &target_raw)?;
    let Some(previous) = ride_stop_riding(app, target) else {
        return Err(simple(fmt_msg(
            "commands.ride.not_riding",
            "%s is not riding any vehicle",
            &[super::dispatcher::command_entity_display_name(app, &target)],
        )));
    };
    success(
        ctx,
        fmt_msg(
            "commands.ride.dismount.success",
            "%s stopped riding %s",
            &[
                super::dispatcher::command_entity_display_name(app, &target),
                super::dispatcher::command_entity_display_name(app, &previous),
            ],
        ),
    );
    Ok(1)
}

// ──────────────────────── /defaultgamemode ──────────────────────────────────

/// `/defaultgamemode <gamemode>` (`DefaultGameModeCommands.setMode`) : en
/// solo, le mode par défaut est aussi appliqué au joueur local (`setGameMode`
/// ne compte que les changements réels), message toujours envoyé.
/// Écart : pas de `forcedGameType`/serveur multijoueur distinct.
/// `/spectate [<target> [<player>]]` (`SpectateCommand`) : bascule la caméra
/// du joueur spectateur sur une entité cible (`Player.setCamera`), ou la
/// détache quand `target` est absent.
///
/// Écarts documentés : un seul joueur local, donc `player` doit désigner
/// `@s`/`@p`/`@a`/le pseudo local (sinon `argument.entity.notfound.player`).
fn exec_spectate(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    use super::dispatcher::CommandEntity;
    use super::dispatcher::SourceEntity;
    let no_player = || simple(msg("argument.entity.notfound.player", "No player was found"));
    if app.player.is_none() {
        return Err(no_player());
    }
    // `player` : `getPlayerOrException()` (cible explicite ou source).
    if let Some(raw) = arg_entity(ctx, "player") {
        match super::dispatcher::resolve_command_entity(app, ctx, &raw)? {
            CommandEntity::Player => {}
            _ => return Err(no_player()),
        }
    } else {
        match ctx.source.as_ref().and_then(|s| s.entity.as_ref()) {
            Some(SourceEntity::Player(_)) | None => {}
            Some(_) => return Err(no_player()),
        }
    }
    let target = match arg_entity(ctx, "target") {
        Some(raw) => Some(super::dispatcher::resolve_command_entity(app, ctx, &raw)?),
        None => None,
    };
    if target == Some(CommandEntity::Player) {
        return Err(simple(msg(
            "commands.spectate.self",
            "Cannot spectate yourself",
        )));
    }
    if app.game_mode != crate::gamerules::GameMode::Spectator {
        return Err(simple(fmt_msg(
            "commands.spectate.not_spectator",
            "%s is not in spectator mode",
            &[app.player_name.clone()],
        )));
    }
    app.spectate_target = target;
    let message = match target {
        Some(entity) => fmt_msg(
            "commands.spectate.success.started",
            "Spectating %s",
            &[super::dispatcher::command_entity_display_name(app, &entity)],
        ),
        None => msg("commands.spectate.success.stopped", "Stopped spectating"),
    };
    success(ctx, message);
    Ok(1)
}

fn exec_defaultgamemode(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let mode = ctx
        .gamemode("gamemode")
        .ok_or_else(|| simple("Missing gamemode"))?;
    let mut changed = 0;
    if app.game_mode != mode {
        app.set_game_mode(mode);
        changed = 1;
    }
    success(
        ctx,
        fmt_msg(
            "commands.defaultgamemode.success",
            "The default game mode is now %s",
            &[mode.display()],
        ),
    );
    Ok(changed)
}

// ──────────────────────────── /stopsound ───────────────────────────────────

/// `/stopsound <targets> [* <sound> | <source> [<sound>]]` (`StopSoundCommand`) :
/// seul le joueur local est ciblable (`EntityArgument.players`). Le moteur
/// coupe les instances suivies (`AudioEngine::stop_sounds`) ; sans périphérique
/// audio (`audio == None`) la commande réussit quand même (aucun son à couper).
fn exec_stopsound(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let targets = arg_entity(ctx, "targets").unwrap_or_default();
    if !is_self(app, ctx, &targets) {
        return Err(simple(msg(
            "argument.entity.notfound.player",
            "No player was found",
        )));
    }
    let category = ctx
        .path
        .iter()
        .find_map(|p| crate::audio::SoundCategory::parse(p));
    let sound = ctx.word("sound").map(|s| s.to_string());
    if let Some(audio) = app.audio.as_mut() {
        audio.stop_sounds(category, sound.as_deref());
    }
    let message = match (category, sound.as_deref()) {
        (Some(cat), Some(sound)) => fmt_msg(
            "commands.stopsound.success.source.sound",
            "Stopped sound '%s' on source '%s'",
            &[sound.to_string(), cat.name().to_string()],
        ),
        (Some(cat), None) => fmt_msg(
            "commands.stopsound.success.source.any",
            "Stopped all '%s' sounds",
            &[cat.name().to_string()],
        ),
        (None, Some(sound)) => fmt_msg(
            "commands.stopsound.success.sourceless.sound",
            "Stopped sound '%s'",
            &[sound.to_string()],
        ),
        (None, None) => msg(
            "commands.stopsound.success.sourceless.any",
            "Stopped all sounds",
        ),
    };
    success(ctx, message);
    Ok(1)
}

// ─────────────────────────── /spreadplayers ─────────────────────────────────

/// `/spreadplayers` (`SpreadPlayersCommand`) : répartit les entités ciblées
/// autour de `center` sur les blocs sûrs, en respectant les équipes si
/// demandé. Utilise `command::spreadplayers` (algorithme pur testé).
fn exec_spreadplayers(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    use super::dispatcher::CommandEntity;
    use super::spreadplayers::{
        create_initial_positions, spread_positions, SpreadPosition,
    };
    use crate::world::gen::rng::LegacyRandomSource;

    let center_coords = *ctx
        .pos("center")
        .ok_or_else(|| simple("Missing center"))?;
    let (origin, yaw, pitch) = player_pose(app, ctx)?;
    let center_pt = center_coords.resolve(origin, yaw, pitch);
    let center = (center_pt[0], center_pt[2]);
    let spread_distance = ctx.double("spreadDistance").unwrap_or(0.0);
    let max_range = ctx.double("maxRange").unwrap_or(1.0);
    let respect_teams = ctx.bool("respectTeams").unwrap_or(false);
    let targets_raw = arg_entity(ctx, "targets").unwrap_or_default();
    let entities = super::dispatcher::resolve_command_entities(app, ctx, &targets_raw)?;
    if entities.is_empty() {
        return Err(simple(msg(
            "argument.entity.notfound.entity",
            "No entity was found",
        )));
    }
    let min_height = 0i32;
    let max_height = match ctx.int("maxHeight") {
        Some(h) => {
            if h < min_height {
                return Err(simple(fmt_msg(
                    "commands.spreadplayers.failed.invalid.height",
                    "Invalid maxHeight. The minimum is %s, the maximum is %s",
                    &[h.to_string(), min_height.to_string()],
                )));
            }
            h
        }
        None => crate::world::chunk::CHUNK_SIZE_Y as i32,
    };

    // `getNumberOfTeams` : le joueur local est groupé par son équipe, les
    // autres entités partagent la clé `None` (comme `Team == null` Vanilla).
    let keys: Vec<Option<String>> = entities
        .iter()
        .map(|entity| match entity {
            CommandEntity::Player => app
                .world
                .lock()
                .ok()
                .and_then(|w| {
                    w.scoreboard
                        .player_team(&app.player_name)
                        .map(|t| t.name.clone())
                }),
            _ => None,
        })
        .collect();
    let mut unique_keys: Vec<Option<String>> = Vec::new();
    if respect_teams {
        for key in &keys {
            if !unique_keys.contains(key) {
                unique_keys.push(key.clone());
            }
        }
    }
    let count = if respect_teams {
        unique_keys.len()
    } else {
        entities.len()
    };
    let seed = ((app.next_rng() as u64) << 32 | app.next_rng() as u64) as i64;
    let mut rng = LegacyRandomSource::new(seed);
    let min_x = center.0 - max_range;
    let min_z = center.1 - max_range;
    let max_x = center.0 + max_range;
    let max_z = center.1 + max_range;
    let mut positions = create_initial_positions(&mut rng, count, min_x, min_z, max_x, max_z);
    let result = {
        let world = app
            .world
            .lock()
            .map_err(|_| simple("World lock poisoned"))?;
        let r = spread_positions(
            &world,
            center,
            max_range,
            spread_distance,
            min_height,
            max_height,
            &mut rng,
            &mut positions,
        );
        let spawn_ys: Vec<i32> = positions
            .iter()
            .map(|p| p.spawn_y(&world, max_height, min_height))
            .collect();
        (r, spawn_ys)
    };
    let (res, spawn_ys) = result;
    // `Vec2` Java est un `float` ; `Component` `%s` imprime `Float.toString`.
    let cx_fmt = format!("{:?}", center.0 as f32);
    let cz_fmt = format!("{:?}", center.1 as f32);
    if let Err(distance) = res {
        let key = if respect_teams {
            "commands.spreadplayers.failed.teams"
        } else {
            "commands.spreadplayers.failed.entities"
        };
        let fallback = if respect_teams {
            "Could not spread %s team(s) around %s, %s (too many entities for space - try using spread of at most %s)"
        } else {
            "Could not spread %s entity/entities around %s, %s (too many entities for space - try using spread of at most %s)"
        };
        return Err(simple(fmt_msg(
            key,
            fallback,
            &[
                count.to_string(),
                cx_fmt,
                cz_fmt,
                fmt2(distance),
            ],
        )));
    }

    // Attribution entité → position (`setPlayerPositions`).
    let mut assigned: Vec<usize> = vec![0; entities.len()];
    if respect_teams {
        let mut assigned_keys: Vec<Option<String>> = Vec::new();
        for (i, key) in keys.iter().enumerate() {
            let idx = match assigned_keys.iter().position(|k| k == key) {
                Some(idx) => idx,
                None => {
                    let idx = assigned_keys.len();
                    assigned_keys.push(key.clone());
                    idx
                }
            };
            assigned[i] = idx;
        }
    } else {
        for (i, slot) in assigned.iter_mut().enumerate() {
            *slot = i;
        }
    }
    // Distance moyenne (`d0`) : min distance de chaque entité à une autre
    // position (0 si une seule entité).
    let avg_distance = if entities.len() < 2 {
        0.0
    } else {
        let mut sum = 0.0;
        for &idx in &assigned {
            let mine = positions[idx];
            let mut best = f64::MAX;
            for (j, other) in positions.iter().enumerate() {
                if j != idx {
                    best = best.min(mine.dist(*other));
                }
            }
            if best != f64::MAX {
                sum += best;
            }
        }
        sum / entities.len() as f64
    };

    // Téléportation (`Entity.teleportTo` : x+0.5, spawnY, z+0.5, rotation
    // conservée).
    for (i, entity) in entities.iter().enumerate() {
        let slot = assigned[i];
        let pos = positions[slot];
        let x = pos.x.floor() as f64 + 0.5;
        let z = pos.z.floor() as f64 + 0.5;
        let y = spawn_ys[slot] as f64;
        match entity {
            CommandEntity::Player => {
                teleport_player(app, [x, y, z], None)?;
            }
            CommandEntity::Mob(index) => {
                if let Some(mob) = app.mobs.get_mut(*index) {
                    mob.position = Vector3::new(x as f32, y as f32, z as f32);
                    mob.prev_position = mob.position;
                    mob.velocity = Vector3::new(0.0, 0.0, 0.0);
                    mob.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                    mob.ai.jump = false;
                    mob.ai.nav.stop();
                }
            }
            CommandEntity::Boat(index) => {
                if let Some(boat) = app.worlds.boats.get_mut(*index) {
                    boat.position = Vector3::new(x as f32, y as f32, z as f32);
                    boat.velocity = Vector3::new(0.0, 0.0, 0.0);
                }
            }
            CommandEntity::Minecart(index) => {
                if let Some(cart) = app.worlds.minecarts.get_mut(*index) {
                    cart.position = Vector3::new(x as f32, y as f32, z as f32);
                    cart.velocity = Vector3::new(0.0, 0.0, 0.0);
                }
            }
        }
    }
    let key = if respect_teams {
        "commands.spreadplayers.success.teams"
    } else {
        "commands.spreadplayers.success.entities"
    };
    let fallback = if respect_teams {
        "Spread %s team(s) around %s, %s with an average distance of %s blocks apart"
    } else {
        "Spread %s player(s) around %s, %s with an average distance of %s blocks apart"
    };
    success(
        ctx,
        fmt_msg(
            key,
            fallback,
            &[
                count.to_string(),
                cx_fmt,
                cz_fmt,
                fmt2(avg_distance),
            ],
        ),
    );
    Ok(count as i32)
}

pub fn normalize_command(input: &str) -> String {
    let collapsed = input.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.strip_prefix('/') {
        Some(rest) => rest.to_string(),
        None => collapsed,
    }
}

/// Lignes de chat d'une erreur Vanilla : message rouge, puis ligne de contexte
/// grise avec le reste en rouge et `<--[HERE]>` au pointeur.
fn error_lines(e: &CommandSyntaxException) -> Vec<ChatLine> {
    let mut lines = vec![ChatLine::colored(e.message.clone(), Some(components::RED))];
    if let Some((prefix, rest)) = e.context_parts() {
        lines.push(ChatLine::from_segments(
            &[
                TextSegment::new(prefix, Some(components::GRAY)),
                TextSegment::new(format!("{}<--[HERE]", rest), Some(components::RED)),
            ],
            ChatLine::DEFAULT_TIME,
        ));
    }
    lines
}

/// Exécute une commande du chat (`input` peut commencer par `/`).
///
/// Ne panique jamais : toute panique interne est convertie en message d'échec
/// (« command.failed »), comme le client Vanilla.
pub fn run_command(app: &mut App, input: &str) -> Vec<ChatLine> {
    run_command_outcome(app, input).1
}

/// Variante sans retour chat : utilisée pour les blocs de commande et les
/// fonctions de data packs (le retour est stocké/ignoré, pas affiché).
/// Renvoie vrai si le compteur Vanilla d'exécution est positif (`successCount`).
pub fn run_command_silent(app: &mut App, input: &str) -> bool {
    run_command_outcome(app, input).0 > 0
}

/// Exécute une commande et renvoie `(compteur de succès, lignes de chat)`.
pub fn run_command_outcome(app: &mut App, input: &str) -> (i32, Vec<ChatLine>) {
    run_command_outcome_with_source(app, input, None)
}

/// Comme [`run_command_outcome`], avec une source initiale imposée
/// (`SignBlockEntity.createCommandSourceStack` : centre du panneau, rotation
/// nulle, entité = joueur). Les modificateurs `/execute` s'appliquent ensuite
/// à partir de cette source.
pub fn run_command_outcome_with_source(
    app: &mut App,
    input: &str,
    source: Option<crate::command::dispatcher::CommandSource>,
) -> (i32, Vec<ChatLine>) {
    let command = normalize_command(input);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let d = dispatcher();
        let mut parse = d.parse(&command);
        parse.context.source_override = source;
        match d.execute(app, &mut parse) {
            Ok(count) => (
                count,
                {
                    let show_feedback = app.game_rules.get("sendCommandFeedback") != 0;
                    let mut lines = Vec::new();
                    if show_feedback {
                        lines.extend(
                            parse
                                .context
                                .feedback
                                .iter()
                                .map(|segments| {
                                    ChatLine::from_segments(segments, ChatLine::DEFAULT_TIME)
                                }),
                        );
                    }
                    lines.extend(
                        parse
                            .context
                            .system_feedback
                            .iter()
                            .map(|segments| {
                                ChatLine::from_segments(segments, ChatLine::DEFAULT_TIME)
                            }),
                    );
                    lines
                },
            ),
            Err(e) => (0, error_lines(&e)),
        }
    }));
    match result {
        Ok(outcome) => outcome,
        Err(_) => (
            0,
            vec![ChatLine::colored(
                msg(
                    "command.failed",
                    "An unexpected error occurred trying to execute that command",
                ),
                Some(components::RED),
            )],
        ),
    }
}

/// Suggestions du Tab pour la ligne de chat (avec le `/` éventuel).
pub fn suggestions_for_app(app: &App, input: &str) -> (usize, Vec<String>) {
    let ctx = SuggestionCtx {
        player_name: app.player_name.clone(),
        player_pos: app
            .player
            .as_ref()
            .map(|p| {
                [
                    p.position.x as f64,
                    p.position.y as f64,
                    p.position.z as f64,
                ]
            })
            .unwrap_or([0.0, 0.0, 0.0]),
        player_tags: tag_store()
            .lock()
            .ok()
            .and_then(|t| t.get(&app.player_name).cloned())
            .map(|set| set.into_iter().collect())
            .unwrap_or_default(),
        objectives: app
            .world
            .lock()
            .map(|w| w.scoreboard.objective_names())
            .unwrap_or_default(),
        bossbars: app
            .world
            .lock()
            .map(|w| w.custom_bossbars.ids())
            .unwrap_or_default(),
        datapacks_enabled: datapack_enabled_ids(app),
        datapacks_available: datapack_available_ids(app),
    };
    dispatcher().suggestions(input, &ctx)
}

/// Variante sans état d'application (tests, suggestions de base).
pub fn suggestions_for_input(input: &str) -> (usize, Vec<String>) {
    dispatcher().suggestions(input, &SuggestionCtx::default())
}

// ─────────────────────────── /save-all /save-off /save-on ──────────────────

/// `/save-all [flush]` (`SaveAllCommand`) : sauvegarde immédiate du monde.
/// `save_world` écrit de façon synchrone (pas de file disque asynchrone) :
/// `flush` ne change donc rien au comportement, écart documenté.
fn exec_save_all(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    success(
        ctx,
        msg(
            "commands.save.saving",
            "Saving the game (this may take a moment!)",
        ),
    );
    app.save_world();
    success(ctx, msg("commands.save.success", "Saved the game"));
    Ok(1)
}

/// `/save-off` (`SaveOffCommand`) : `ServerLevel.noSave = true`.
fn exec_save_off(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if app.no_save {
        return Err(simple(msg(
            "commands.save.alreadyOff",
            "Saving is already turned off",
        )));
    }
    app.no_save = true;
    success(
        ctx,
        msg(
            "commands.save.disabled",
            "Automatic saving is now disabled",
        ),
    );
    Ok(1)
}

/// `/save-on` (`SaveOnCommand`) : `ServerLevel.noSave = false`.
fn exec_save_on(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    if !app.no_save {
        return Err(simple(msg(
            "commands.save.alreadyOn",
            "Saving is already turned on",
        )));
    }
    app.no_save = false;
    success(
        ctx,
        msg("commands.save.enabled", "Automatic saving is now enabled"),
    );
    Ok(1)
}

// ─────────────────────────── /raid (RaidCommand) ────────────────────────────

/// Position du bloc du joueur local (`getPlayerOrException().blockPosition()`).
fn raid_player_pos(app: &App, ctx: &Context) -> Result<crate::world::gen::feature::Pos, CommandSyntaxException> {
    let (origin, _, _) = player_pose(app, ctx)?;
    Ok(crate::world::gen::feature::Pos::new(
        origin[0].floor() as i32,
        origin[1].floor() as i32,
        origin[2].floor() as i32,
    ))
}

/// `/raid start <omenlvl>` (`RaidCommand.start`) : crée le raid du village
/// local (`Raids.createOrExtendRaid`) puis fixe son niveau de Bad Omen.
fn exec_raid_start(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    use crate::world::raid::Difficulty;
    let pos = raid_player_pos(app, ctx)?;
    // `Raids.createOrExtendRaid` : spectateur, `disableRaids` ou dimension
    // sans raids → aucun raid créé.
    let dimension = app
        .world
        .lock()
        .ok()
        .map(|world| world.dimension)
        .unwrap_or(crate::world::gen::dimension::Dimension::Overworld);
    let can_create = app.game_mode != crate::gamerules::GameMode::Spectator
        && app.game_rules.get("disableRaids") == 0
        && dimension == crate::world::gen::dimension::Dimension::Overworld;
    if app.worlds.raids.nearby_raid(pos).is_some() {
        return Err(simple("Raid already started close by"));
    }
    let omen_level = ctx.int("omenlvl").unwrap_or(0).max(0);
    if !can_create || omen_level <= 0 || omen_level > 5 {
        return Err(simple("Failed to create a raid in your local village"));
    }
    let player_vec = Vector3::new(pos.x as f32, pos.y as f32, pos.z as f32);
    let center = app.village_center_near(player_vec);
    let difficulty = Difficulty::from_u8(app.worlds.difficulty.min(3) as u8);
    if difficulty == Difficulty::Peaceful {
        return Err(simple("Failed to create a raid in your local village"));
    }
    let seed = if app.worlds.raid_seed != 0 {
        app.worlds.raid_seed
    } else {
        let seed =
            crate::entity::rand_int(&mut app.rng, u32::MAX - 1) as u64 + 1;
        app.worlds.raid_seed = seed;
        seed
    };
    let Some(total_waves) = app.worlds.raids.begin_raid_with_difficulty(
        center,
        omen_level as u8,
        difficulty,
        seed,
    ) else {
        return Err(simple("Failed to create a raid in your local village"));
    };
    app.worlds.raid_events.push(crate::RaidEvent::Started {
        center: [center.x, center.y, center.z],
        level: omen_level as u8,
        total_waves,
    });
    crate::statistics::stats().add_raid_trigger();
    success(ctx, "Created a raid in your local village".to_string());
    Ok(1)
}

/// `/raid stop` (`RaidCommand.stop`) : arrête le raid actif couvrant le joueur.
fn exec_raid_stop(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let pos = raid_player_pos(app, ctx)?;
    let Some(raid) = app.worlds.raids.nearby_raid_mut(pos) else {
        return Err(simple("No raid here"));
    };
    raid.stop();
    success(ctx, "Stopped raid".to_string());
    Ok(1)
}

/// `/raid check` (`RaidCommand.check`) : deux messages de succès, comme Java.
fn exec_raid_check(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let pos = raid_player_pos(app, ctx)?;
    let Some(raid) = app.worlds.raids.nearby_raid(pos) else {
        return Err(simple("Found no started raids"));
    };
    let groups = raid.groups_spawned();
    let omen = raid.bad_omen_level();
    let total = raid.total_raiders_alive();
    let health = raid.health_of_living_raiders();
    let total_health = raid.total_health();
    success(ctx, "Found a started raid!".to_string());
    success(
        ctx,
        format!(
            "Num groups spawned: {groups} Bad omen level: {omen} Num mobs: {total} Raid health: {health} / {total_health}"
        ),
    );
    Ok(1)
}

/// `/raid sound <type>` (`RaidCommand.playSound`) : seul `local` déclenche
/// `event.raid.horn` à `position + (5, 0, 0)`, volume 2, pitch 1.
fn exec_raid_sound(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let raw = ctx.word("type").unwrap_or("").to_string();
    let text = crate::command::components::to_plain_text(
        &crate::command::components::from_json_str(&raw),
    );
    if text == "local" {
        let (origin, _, _) = player_pose(app, ctx)?;
        if let Some(audio) = app.audio.as_mut() {
            audio.play_named(
                "event.raid.horn",
                crate::audio::SoundCategory::Neutral,
                [
                    origin[0] as f32 + 5.0,
                    origin[1] as f32,
                    origin[2] as f32,
                ],
                2.0,
                1.0,
            );
        }
    }
    Ok(1)
}

/// `/raid spawnleader` (`RaidCommand.spawnLeader`) : pillard capitaine de
/// patrouille équipé de la bannière funeste à la position de la source.
fn exec_raid_spawnleader(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let (origin, _, _) = player_pose(app, ctx)?;
    success(ctx, "Spawned a raid captain".to_string());
    let mut mob = crate::entity::mob::Mob::new(
        crate::entity::registry::MobKind::Pillager,
        Vector3::new(origin[0] as f32, origin[1] as f32, origin[2] as f32),
        &mut app.rng,
    );
    crate::app::equip_ominous_banner_on_mob(&mut mob);
    app.mobs.push(mob);
    Ok(1)
}

/// `/raid setomen <level>` (`RaidCommand.setBadOmenLevel`).
fn exec_raid_setomen(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let pos = raid_player_pos(app, ctx)?;
    let level = ctx.int("level").unwrap_or(0).max(0);
    let Some(raid) = app.worlds.raids.nearby_raid_mut(pos) else {
        return Err(simple("No raid found here"));
    };
    let max = raid.max_bad_omen_level();
    if level > max as i32 {
        return Err(simple(format!(
            "Sorry, the max bad omen level you can set is {max}"
        )));
    }
    let old = raid.bad_omen_level();
    raid.set_bad_omen_level(level as u8);
    success(
        ctx,
        format!("Changed village's bad omen level from {old} to {level}"),
    );
    Ok(1)
}

/// `/raid glow` (`RaidCommand.glow`) : `Glowing` 1000 ticks, amplificateur 1,
/// sur tous les raiders du raid couvrant le joueur.
fn exec_raid_glow(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let pos = raid_player_pos(app, ctx)?;
    let Some(center) = app.worlds.raids.nearby_raid(pos).map(|raid| raid.center) else {
        return Ok(1);
    };
    let center_arr = [center.x, center.y, center.z];
    for mob in app.mobs.iter_mut() {
        if mob.raid
            && crate::entity::mob::is_raider_kind(mob.kind)
            && mob.raid_center.map_or(true, |c| c == center_arr)
        {
            mob.add_effect(crate::entity::effect::ActiveEffect {
                id: crate::entity::effect::GLOWING_EFFECT.to_string(),
                amplifier: 1,
                duration: 1000,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
    }
    Ok(1)
}

// ─────────────────────────── /teammsg (TeamMsgCommand) ─────────────────────

/// `/teammsg <message>` et alias `/tm` : message aux membres de l'équipe du
/// joueur (`chat.type.team.sent`, mono-joueur : seul le joueur local reçoit).
fn exec_teammsg(app: &mut App, ctx: &mut Context) -> Result<i32, CommandSyntaxException> {
    let player = app.player_name.clone();
    let display = {
        let Ok(world) = app.world.lock() else {
            return Err(simple("World unavailable"));
        };
        world
            .scoreboard
            .player_team(&player)
            .map(|team| team.formatted_display_name())
    };
    let Some(team_display) = display else {
        return Err(simple(msg(
            "commands.teammsg.failed.noteam",
            "You must be on a team to message your team",
        )));
    };
    let raw = arg_str(ctx, "message").unwrap_or_default();
    if raw.is_empty() {
        return Err(simple("Message is empty"));
    }
    let content = resolve_message_selectors(app, ctx, &raw);
    let source = command_source_display_name(app, ctx);
    ctx.system(vec![TextSegment::new(
        fmt_msg(
            "chat.type.team.sent",
            "-> %s <%s> %s",
            &[team_display, source, content],
        ),
        None,
    )]);
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::components::{parse_legacy_spans, to_plain_text};
    use crate::gamerules::GameMode;
    use crate::physics::PlayerPhysics;
    use crate::world::chunk::BLOCK_STONE;

    fn test_app() -> App {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let mut app = App::new();
        app.audio = None;
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 100.0, 8.5)));
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(0, 0);
        }
        app
    }

    /// Texte brut d'une ligne (codes `§` retirés).
    fn plain(line: &ChatLine) -> String {
        to_plain_text(&parse_legacy_spans(&line.text))
    }

    /// Texte brut de toutes les lignes (codes `§` retirés).
    fn text(lines: &[ChatLine]) -> String {
        lines
            .iter()
            .map(|l| to_plain_text(&parse_legacy_spans(&l.text)))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn stone_count(app: &App) -> u32 {
        app.inventory
            .slots
            .iter()
            .filter(|s| s.id == BLOCK_STONE)
            .map(|s| s.count as u32)
            .sum()
    }

    #[test]
    fn gamemode_quatre_modes_et_alias() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/gamemode creative");
        assert_eq!(app.game_mode, GameMode::Creative);
        assert_eq!(text(&lines), "Set own game mode to Creative Mode");

        let lines = run_command(&mut app, "/gamemode adventure");
        assert_eq!(app.game_mode, GameMode::Adventure);
        assert_eq!(text(&lines), "Set own game mode to Adventure Mode");

        let lines = run_command(&mut app, "/gamemode spectator");
        assert_eq!(app.game_mode, GameMode::Spectator);
        assert_eq!(text(&lines), "Set own game mode to Spectator Mode");

        // Alias Vanilla `s`/`c`/`a`/`sp` (mode identique : aucun retour,
        // `ServerPlayer.setGameMode` renvoie faux).
        let lines = run_command(&mut app, "/gamemode sp");
        assert_eq!(app.game_mode, GameMode::Spectator);
        assert!(lines.is_empty(), "mode inchangé : pas de message");
        run_command(&mut app, "/gamemode c");
        assert_eq!(app.game_mode, GameMode::Creative);
        run_command(&mut app, "/gamemode a");
        assert_eq!(app.game_mode, GameMode::Adventure);
        run_command(&mut app, "/gamemode s");
        assert_eq!(app.game_mode, GameMode::Survival);

        // Alias inconnu → erreur Vanilla.
        let lines = run_command(&mut app, "/gamemode x");
        assert!(
            text(&lines).contains("Unknown game mode: x"),
            "{}",
            text(&lines)
        );
        assert_eq!(app.game_mode, GameMode::Survival);

        // Cible = le joueur local : Vanilla émet `success.other` si la cible
        // n'est pas la source ; il faut donc un vrai changement de mode.
        run_command(&mut app, "/gamemode creative");
        assert_eq!(app.game_mode, GameMode::Creative);
        let lines = run_command(&mut app, "/gamemode survival Player");
        assert_eq!(app.game_mode, GameMode::Survival);
        assert_eq!(text(&lines), "Set Player's game mode to Survival Mode");
        // Cible inconnue.
        let lines = run_command(&mut app, "/gamemode survival Bob");
        assert!(text(&lines).contains("No player was found"));
    }

    /// **Application immédiate** : vol coupé en quittant le créatif/spectateur,
    /// vol permanent en spectateur, inventaire conservé.
    #[test]
    fn gamemode_application_immediate_vol_et_inventaire() {
        let mut app = test_app();
        app.inventory.slots[0] = crate::inventory::ItemStack::new(BLOCK_STONE, 3);

        run_command(&mut app, "/gamemode creative");
        assert!(
            !app.player.as_ref().unwrap().flying,
            "vol créatif non démarré"
        );
        app.player.as_mut().unwrap().flying = true; // double-tap simulé

        run_command(&mut app, "/gamemode survival");
        assert!(!app.player.as_ref().unwrap().flying, "vol coupé en survie");

        run_command(&mut app, "/gamemode spectator");
        assert!(
            app.player.as_ref().unwrap().flying,
            "vol permanent en spectateur"
        );

        // L'inventaire survit à tous les changements de mode.
        assert_eq!(app.inventory.slots[0].count, 3, "inventaire conservé");
    }

    /// `/kill` : sans effet sur un créatif/spectateur (`is_invulnerable`),
    /// l'écran de mort ne s'ouvre jamais en spectateur.
    #[test]
    fn kill_sans_effet_sur_invulnerable() {
        let mut app = test_app();
        run_command(&mut app, "/gamemode spectator");
        let lines = run_command(&mut app, "/kill");
        assert!(!app.dead, "le spectateur ne peut pas mourir");
        assert!(
            text(&lines).contains("Killed Player"),
            "succès rapporté (Vanilla)"
        );

        run_command(&mut app, "/gamemode creative");
        run_command(&mut app, "/kill");
        assert!(!app.dead, "le créatif est invulnérable");

        // Survie : le chemin de mort normal fonctionne toujours.
        run_command(&mut app, "/gamemode survival");
        run_command(&mut app, "/kill");
        assert!(app.dead, "la survie meurt");
    }

    /// `/gamerule doMobSpawning` : défaut false (écart documenté), retrait
    /// immédiat des mobs à l'extinction, réactivation du cycle ensuite.
    #[test]
    fn gamerule_do_mob_spawning_retire_et_reactive() {
        let mut app = test_app();
        assert_eq!(
            app.game_rules.get("doMobSpawning"),
            0,
            "défaut projet : false"
        );

        let p = app.player.as_ref().unwrap().position;
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(p.x, p.y, p.z),
            &mut app.rng,
        ));
        let lines = run_command(&mut app, "/gamerule doMobSpawning false");
        // Vanilla (`NaturalSpawner`) : la règle coupe les nouveaux spawns mais
        // ne retire jamais les entités existantes.
        assert_eq!(app.mobs.len(), 1, "les mobs existants survivent");
        assert_eq!(text(&lines), "Gamerule doMobSpawning is now set to: false");

        let lines = run_command(&mut app, "/gamerule doMobSpawning true");
        assert_eq!(text(&lines), "Gamerule doMobSpawning is now set to: true");
        // Règle rallumée : un mob invoqué est conservé (les deux).
        run_command(&mut app, "/summon cow");
        assert_eq!(app.mobs.len(), 2);
        app.update_mobs();
        assert_eq!(app.mobs.len(), 2, "pas de purge règle allumée");
    }

    #[test]
    fn give_ajoute_a_l_inventaire() {
        let mut app = test_app();
        let before = stone_count(&app);
        let lines = run_command(&mut app, "/give @s minecraft:stone 64");
        assert_eq!(stone_count(&app), before + 64);
        assert_eq!(text(&lines), "Gave 64 Stone to Player");
        // Item pur : pile d'**item** (coal), plus de « bloc visuel » coal_block.
        let lines = run_command(&mut app, "/give @s coal 3");
        assert!(text(&lines).contains("Gave 3 Coal to Player"));
        let coal_item = crate::minecraft_data::item_id_by_name("coal").expect("coal") as u16;
        assert!(
            app.inventory
                .slots
                .iter()
                .any(|s| s.item && s.id == coal_item && s.count == 3),
            "coal stocké en item pur (posable ? non)"
        );
    }

    #[test]
    fn tp_rotation_et_facing() {
        let mut app = test_app();
        // Rotation absolue `yaw pitch` (`Vec2Argument.vec2(false)`).
        let lines = run_command(&mut app, "/tp @s 1 2 3 90 45");
        assert_eq!(
            text(&lines),
            "Teleported Player to 1.500000, 2.000000, 3.500000"
        );
        {
            let p = app.player.as_ref().unwrap();
            assert!((p.camera.yaw - 90.0).abs() < 1e-4);
            assert!((p.camera.pitch - 45.0).abs() < 1e-4);
        }
        // Rotation relative `~` : `WorldCoordinate.get` (rotation courante + x).
        let lines = run_command(&mut app, "/teleport @s ~ ~ ~ ~5 ~-10");
        assert!(text(&lines).starts_with("Teleported Player to"), "{}", text(&lines));
        {
            let p = app.player.as_ref().unwrap();
            assert!((p.camera.yaw - 95.0).abs() < 1e-4, "yaw {}", p.camera.yaw);
            assert!((p.camera.pitch - 35.0).abs() < 1e-4, "pitch {}", p.camera.pitch);
        }
        // `Mth.wrapDegrees` : 270° → -90°.
        run_command(&mut app, "/tp @s ~ ~ ~ 270 0");
        assert!((app.player.as_ref().unwrap().camera.yaw + 90.0).abs() < 1e-4);

        // `facing <facingLocation>` : direction des yeux vers le point
        // (`Entity.lookAt`, +Z → yaw 90).
        let lines = run_command(&mut app, "/tp @s 1 60 1 facing 1 60 5");
        assert_eq!(
            text(&lines),
            "Teleported Player to 1.500000, 60.000000, 1.500000"
        );
        {
            let p = app.player.as_ref().unwrap();
            assert!((p.camera.yaw - 90.0).abs() < 1e-3, "yaw {}", p.camera.yaw);
            // Regard horizontal : pitch nul.
            assert!(p.camera.pitch.abs() < 1e-3, "pitch {}", p.camera.pitch);
        }

        // `facing entity <facingEntity> [feet|eyes]` : ancre `feet` par défaut
        // (vers ses propres pieds : aucun déplacement du regard), `eyes` regarde
        // vers le haut depuis les pieds (pitch -90).
        run_command(&mut app, "/tp @s 1 60 1 facing entity @s");
        {
            let p = app.player.as_ref().unwrap();
            assert!(p.camera.yaw.abs() < 1e-3, "yaw {}", p.camera.yaw);
            assert!(p.camera.pitch.abs() < 1e-3, "pitch {}", p.camera.pitch);
        }
        run_command(&mut app, "/tp @s 1 60 1 facing entity @s eyes");
        {
            let p = app.player.as_ref().unwrap();
            assert!(p.camera.yaw.abs() < 1e-3, "yaw {}", p.camera.yaw);
            assert!((p.camera.pitch + 90.0).abs() < 1e-3, "pitch {}", p.camera.pitch);
        }
    }

    #[test]
    fn tp_relatif() {
        let mut app = test_app();
        app.player.as_mut().unwrap().velocity = Vector3::new(1.0, 1.0, 1.0);
        let lines = run_command(&mut app, "/tp ~ ~10 ~");
        let p = app.player.as_ref().unwrap();
        assert_eq!(
            (p.position.x, p.position.y, p.position.z),
            (8.5, 110.0, 8.5)
        );
        // `performTeleport` : vélocité horizontale conservée, verticale nulle
        // (`getDeltaMovement().multiply(1, 0, 1)`) et `setOnGround(true)`.
        assert_eq!(p.velocity, Vector3::new(1.0, 0.0, 1.0));
        assert!(p.on_ground);
        assert!(
            text(&lines).starts_with("Teleported Player to 8.500000, 110.000000, 8.500000"),
            "{}",
            text(&lines)
        );
    }

    #[test]
    fn setblock_et_fill() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/setblock 1 100 1 minecraft:stone");
        assert_eq!(text(&lines), "Changed the block at 1, 100, 1");
        let world = app.world.lock().unwrap();
        assert_eq!(world.get_block_world(1, 100, 1), BLOCK_STONE);
        drop(world);
        assert!(app.modified_blocks.contains_key(&(1, 100, 1)));

        // Comptes exacts : `(1, 100, 1)` est déjà en pierre (`/setblock` ci-dessus),
        // `BlockInput.place` ne compte que les 8 changements réels.
        let lines = run_command(&mut app, "/fill 1 100 1 3 100 3 stone");
        assert_eq!(text(&lines), "Successfully filled 8 block(s)");
        let world = app.world.lock().unwrap();
        assert_eq!(world.get_block_world(3, 100, 3), BLOCK_STONE);
        drop(world);

        // Chunk non chargé : erreur Vanilla.
        let lines = run_command(&mut app, "/setblock 500 100 500 stone");
        assert!(text(&lines).contains("That position is not loaded"));
    }

    #[test]
    fn fill_trop_gros_refuse() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/fill 0 0 0 100 100 100 stone");
        let t = text(&lines);
        assert!(
            t.contains("Too many blocks in the specified area (maximum 32768, specified 1030301)"),
            "{t}"
        );
    }

    #[test]
    fn time_set_et_add() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/time set night");
        assert_eq!(app.world_time, 13000);
        assert_eq!(text(&lines), "Set the time to 13000");
        let lines = run_command(&mut app, "/time add 1000");
        assert_eq!(app.world_time, 14000);
        assert_eq!(text(&lines), "Set the time to 14000");
        let lines = run_command(&mut app, "/time set 24000");
        assert_eq!(app.world_time, 24000);
        assert_eq!(text(&lines), "Set the time to 24000");
    }

    #[test]
    fn weather_et_clear_et_seed() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/weather rain 6000");
        assert_eq!(app.weather, 1);
        assert_eq!(app.weather_time, 6000);
        assert_eq!(text(&lines), "Set the weather to rain");

        run_command(&mut app, "/give @s stone 5");
        let total: u32 = app.inventory.slots.iter().map(|s| s.count as u32).sum();
        let lines = run_command(&mut app, "/clear");
        assert_eq!(
            text(&lines),
            format!("Removed {} item(s) from player Player", total)
        );
        assert!(app.inventory.slots.iter().all(|s| s.is_empty()));

        let lines = run_command(&mut app, "/seed");
        assert_eq!(text(&lines), "Seed: 42");
    }

    #[test]
    fn clear_cible_item_et_max_count() {
        let mut app = test_app();
        run_command(&mut app, "/give @s stone 64");
        run_command(&mut app, "/give @s dirt 10");

        // maxCount = 0 : test seul, aucun retrait (`commands.clear.test.single`).
        let lines = run_command(&mut app, "/clear @s stone 0");
        assert_eq!(text(&lines), "Found 64 matching item(s) on player Player");
        assert_eq!(stone_count(&app), 64);

        // maxCount > 0 : retire au plus N, réparti sur les piles.
        let lines = run_command(&mut app, "/clear @s stone 10");
        assert_eq!(text(&lines), "Removed 10 item(s) from player Player");
        assert_eq!(stone_count(&app), 54);

        // Filtre item : la terre reste.
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        let dirt_count: u32 = app
            .inventory
            .slots
            .iter()
            .filter(|s| s.id == dirt)
            .map(|s| s.count as u32)
            .sum();
        assert_eq!(dirt_count, 10);

        // Aucun item correspondant : `clear.failed.single`.
        let lines = run_command(&mut app, "/clear @s diamond");
        assert_eq!(text(&lines), "No items were found on player Player");
        assert_eq!(stone_count(&app), 54);

        // Sans item : tout l'inventaire.
        let lines = run_command(&mut app, "/clear @s");
        assert_eq!(
            text(&lines),
            "Removed 64 item(s) from player Player",
            "54 stone + 10 dirt"
        );
        assert!(app.inventory.slots.iter().all(|s| s.is_empty()));

        // Inventaire déjà vide : échec Vanilla (et non « Removed 0 »).
        let lines = run_command(&mut app, "/clear");
        assert_eq!(text(&lines), "No items were found on player Player");

        // Cible non joueur : `EntityArgument.players` refuse.
        let lines = run_command(&mut app, "/clear @e stone");
        assert_eq!(text(&lines), "No player was found");
    }

    #[test]
    fn summon_mob_avec_nbt_et_champs_communs() {
        let mut app = test_app();
        let lines = run_command(
            &mut app,
            "/summon zombie 10 70 10 {CustomName:\"Garde\",CustomNameVisible:1b,Silent:1b,LeftHanded:1b,NoAI:1b,Health:12.5f}",
        );
        assert!(
            text(&lines).contains("Summoned new Zombie"),
            "{}",
            text(&lines)
        );
        let mob = app.mobs.last().expect("zombie invoqué");
        // `Vec3Argument.vec3()` centre les entiers : 10 → 10,5.
        assert_eq!(mob.position.x, 10.5);
        assert_eq!(mob.position.y, 70.0);
        assert_eq!(mob.position.z, 10.5);
        assert_eq!(mob.custom_name.as_deref(), Some("Garde"));
        assert!(mob.custom_name_visible);
        assert!(mob.silent);
        assert!(mob.left_handed);
        assert!(mob.no_ai);
        assert!((mob.health - 12.5).abs() < 1e-4);

        // NBT invalide : erreur de syntaxe, aucun mob ajouté.
        let before = app.mobs.len();
        let lines = run_command(&mut app, "/summon zombie 10 70 10 {NoAI:1b");
        assert!(text(&lines).contains("Expected value"), "{}", text(&lines));
        assert_eq!(app.mobs.len(), before);
    }

    #[test]
    fn kill_active_l_ecran_de_mort() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/kill");
        assert!(app.dead);
        assert_eq!(text(&lines), "Killed Player");
        // Cible inconnue : pas de mort.
        app.dead = false;
        let lines = run_command(&mut app, "/kill Bob");
        assert!(!app.dead);
        assert!(text(&lines).contains("No player was found"));
    }

    #[test]
    fn gamerule_set_et_query() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/gamerule keepInventory true");
        assert_eq!(app.game_rules.get("keepInventory"), 1);
        assert_eq!(text(&lines), "Gamerule keepInventory is now set to: true");
        let lines = run_command(&mut app, "/gamerule keepInventory");
        assert_eq!(
            text(&lines),
            "Gamerule keepInventory is currently set to: true"
        );
        let lines = run_command(&mut app, "/gamerule randomTickSpeed 0");
        assert_eq!(app.game_rules.get("randomTickSpeed"), 0);
        assert_eq!(text(&lines), "Gamerule randomTickSpeed is now set to: 0");
    }

    #[test]
    fn summon_item_extension() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/summon item minecraft:stone 2 8 100 8");
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].count, 2);
        assert_eq!(app.items[0].block_id, BLOCK_STONE);
        assert!(
            text(&lines).contains("Summoned new Stone"),
            "{}",
            text(&lines)
        );

        // Entité inconnue (les mobs implémentés sont acceptés depuis P5a).
        let lines = run_command(&mut app, "/summon dragon");
        assert!(text(&lines).contains("Unable to summon entity"));
        // Extension incomplète : message d'usage.
        let lines = run_command(&mut app, "/summon item");
        assert!(text(&lines).contains("Expected item (syntax: /summon item <item> [count] [pos])"));
    }

    /// Bout-en-bout `/summon minecraft:cow` (+ variantes de nom et position).
    #[test]
    fn summon_mobs_bout_en_bout() {
        let mut app = test_app();
        // Nom complet, position par défaut = celle du joueur.
        let lines = run_command(&mut app, "/summon minecraft:cow");
        assert_eq!(app.mobs.len(), 1, "{}", text(&lines));
        assert_eq!(app.mobs[0].kind, MobKind::Cow);
        assert_eq!(app.mobs[0].position, Vector3::new(8.5, 100.0, 8.5));
        assert_eq!(text(&lines), "Summoned new Cow");

        // Position explicite (Vec3 centré : x/z entiers → +0.5).
        let lines = run_command(&mut app, "/summon zombie 10 70 10");
        assert_eq!(app.mobs.len(), 2, "{}", text(&lines));
        assert_eq!(app.mobs[1].kind, MobKind::Zombie);
        assert_eq!(app.mobs[1].position, Vector3::new(10.5, 70.0, 10.5));

        // Nom court sans namespace.
        let lines = run_command(&mut app, "/summon pig");
        assert_eq!(app.mobs.len(), 3, "{}", text(&lines));
        assert_eq!(app.mobs[2].kind, MobKind::Pig);
        assert!(text(&lines).contains("Summoned new Pig"));
    }

    /// `/summon minecraft:armor_stand` : entité décorative hors `MobKind`,
    /// position de commande, NBT (`CustomName`, flags, `Pose`, équipement,
    /// `Rotation`, `Motion`) et UUID aléatoire si absent.
    #[test]
    fn summon_armor_stand_avec_nbt_et_nom() {
        let mut app = test_app();
        let lines = run_command(
            &mut app,
            "/summon minecraft:armor_stand 10 70 10 {CustomName:\"Sentinelle\",ShowArms:1b,Small:1b,Marker:1b,Rotation:[180f,15f],Motion:[0.0,0.5,0.0],Pose:{Head:[10f,20f,30f]},HandItems:[{id:\"minecraft:stick\",Count:1b},{}]}",
        );
        assert!(
            text(&lines).contains("Summoned new Armor Stand"),
            "{}",
            text(&lines)
        );
        assert_eq!(app.worlds.armor_stands.len(), 1);
        let stand = &app.worlds.armor_stands[0];
        assert_eq!(stand.position, Vector3::new(10.5, 70.0, 10.5));
        assert_eq!(
            stand.custom_name.as_deref(),
            Some("Sentinelle"),
            "CustomName doit être lu pour l'armor stand"
        );
        assert!(stand.show_arms && stand.small && stand.marker);
        // `Rotation` Java [180°, 15°] → lacet moteur +90° = 270°, pitch 15°.
        assert!((stand.yaw - 270.0).abs() < 1e-4, "yaw {}", stand.yaw);
        assert!((stand.pitch - 15.0).abs() < 1e-4);
        assert!((stand.velocity.y - 0.5).abs() < 1e-4);
        assert_eq!(
            stand.pose(crate::entity::armor_stand::PosePart::Head),
            crate::entity::armor_stand::Rotations::new(10.0, 20.0, 30.0)
        );
        assert!(!stand.item(crate::entity::armor_stand::EquipSlot::MainHand).is_empty());
        let first_uuid = stand.uuid;
        assert!(first_uuid.is_some());

        // Sans NBT ni position : position du joueur, rotation par défaut
        // (Java 0° → moteur 90°), UUID généré.
        let lines = run_command(&mut app, "/summon armor_stand");
        assert!(text(&lines).contains("Summoned new Armor Stand"));
        assert_eq!(app.worlds.armor_stands.len(), 2);
        let second = &app.worlds.armor_stands[1];
        assert_eq!(second.position, Vector3::new(8.5, 100.0, 8.5));
        assert!((second.yaw - 90.0).abs() < 1e-4, "yaw {}", second.yaw);
        assert!(second.custom_name.is_none());
        assert!(second.uuid.is_some());
        assert_ne!(second.uuid, first_uuid);

        // Position hors bornes (`Level.isInSpawnableBounds`).
        let before = app.worlds.armor_stands.len();
        let lines = run_command(&mut app, "/summon armor_stand 0 20000000 0");
        assert!(text(&lines).contains("Invalid position for summon"));
        assert_eq!(app.worlds.armor_stands.len(), before);

        // NBT invalide : erreur de syntaxe, aucune entité ajoutée.
        let lines = run_command(&mut app, "/summon armor_stand 0 100 0 {NoAI:1b");
        assert!(text(&lines).contains("Expected value"), "{}", text(&lines));
        assert_eq!(app.worlds.armor_stands.len(), before);
    }

    /// Bout-en-bout `/summon chicken` (mob P5b) : registre, position, message.
    #[test]
    fn summon_chicken_bout_en_bout() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/summon chicken");
        assert_eq!(app.mobs.len(), 1, "{}", text(&lines));
        assert_eq!(app.mobs[0].kind, MobKind::Chicken);
        assert_eq!(app.mobs[0].position, Vector3::new(8.5, 100.0, 8.5));
        assert_eq!(app.mobs[0].health, 4.0);
        assert_eq!(text(&lines), "Summoned new Chicken");

        // Autres mobs P5b : araignée, enderman, lapin.
        let lines = run_command(&mut app, "/summon minecraft:spider 12 70 12");
        assert_eq!(app.mobs.len(), 2, "{}", text(&lines));
        assert_eq!(app.mobs[1].kind, MobKind::Spider);
        assert_eq!(app.mobs[1].position, Vector3::new(12.5, 70.0, 12.5));
        assert!(text(&lines).contains("Summoned new Spider"));
        let lines = run_command(&mut app, "/summon enderman");
        assert_eq!(app.mobs[2].kind, MobKind::Enderman);
        assert!(text(&lines).contains("Summoned new Enderman"));
        let lines = run_command(&mut app, "/summon rabbit");
        assert_eq!(app.mobs[3].kind, MobKind::Rabbit);
        assert!(text(&lines).contains("Summoned new Rabbit"));
        // Entité toujours inconnue.
        let lines = run_command(&mut app, "/summon spider_pig");
        assert!(text(&lines).contains("Unable to summon entity"));
    }

    #[test]
    fn help_liste_et_commande() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/help");
        let t = text(&lines);
        assert!(t.contains("/gamemode <gamemode> [<target>]"), "{t}");
        assert!(t.contains("/give <targets> <item> [<count>]"), "{t}");
        let lines = run_command(&mut app, "/help tp");
        let tp_help = text(&lines);
        assert!(tp_help.contains("/tp <location>"), "{tp_help}");
        assert!(tp_help.contains("/tp <targets>"), "{tp_help}");
        // Syntaxe Vanilla : `facing`/`rotation` sont des enfants de
        // `<location>` sous `<targets>`, `<destination>` en alternative.
        assert!(tp_help.contains("(<location>|<destination>)"), "{tp_help}");
        assert!(tp_help.contains("/tp <destination>"), "{tp_help}");
        let lines = run_command(&mut app, "/help inconnu");
        assert!(text(&lines).contains("Unknown command or insufficient permissions"));
    }

    #[test]
    fn erreurs_avec_pointeur_here() {
        let mut app = test_app();
        // Commande inconnue : 2 lignes, la seconde porte le pointeur.
        let lines = run_command(&mut app, "/blah");
        assert_eq!(lines.len(), 2);
        assert_eq!(
            plain(&lines[0]),
            "Unknown or incomplete command, see below for error"
        );
        assert_eq!(lines[0].color, Some(components::RED));
        let t = text(&lines);
        assert!(t.contains("blah<--[HERE]"), "{t}");

        // Argument unique en échec.
        let lines = run_command(&mut app, "/give @s blob");
        assert_eq!(plain(&lines[0]), "Unknown item 'blob'");
        // Vanilla tronque le contexte aux 10 caractères avant le pointeur.
        assert!(text(&lines).contains("blob<--[HERE]"));

        // Plusieurs enfants en échec → « Incorrect argument for command ».
        let lines = run_command(&mut app, "/time xyz");
        assert_eq!(plain(&lines[0]), "Incorrect argument for command");
        assert!(text(&lines).contains("time xyz<--[HERE]"));

        // « Expected … » : `/time add` n'a que l'argument time comme enfant,
        // donc l'unique exception de l'enfant est relayée (comme Vanilla).
        let lines = run_command(&mut app, "/time add xyz");
        assert_eq!(plain(&lines[0]), "Expected float");
        assert!(text(&lines).contains("time add xyz<--[HERE]"));
    }

    #[test]
    fn suggestions_des_commandes() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        // `/gamemode ` → les 4 modes.
        let (start, cands) = suggestions_for_input("/gamemode ");
        assert_eq!(start, 10);
        assert_eq!(
            cands,
            vec![
                "adventure".to_string(),
                "creative".to_string(),
                "spectator".to_string(),
                "survival".to_string()
            ]
        );
        // `/gamemode cr` → préfixe.
        let (_, cands) = suggestions_for_input("/gamemode cr");
        assert_eq!(cands, vec!["creative".to_string()]);
        // `/give @s minecraft:` → items avec namespace.
        let (_, cands) = suggestions_for_input("/give @s minecraft:");
        assert!(cands.iter().any(|c| c == "minecraft:stone"));
        assert!(cands.iter().all(|c| c.starts_with("minecraft:")));
        // `/time set ` → littéraux.
        let (_, cands) = suggestions_for_input("/time set ");
        assert_eq!(
            cands,
            vec![
                "day".to_string(),
                "midnight".to_string(),
                "night".to_string(),
                "noon".to_string()
            ]
        );
        // `/weather ` → les 3 météos.
        let (_, cands) = suggestions_for_input("/weather ");
        assert_eq!(
            cands,
            vec![
                "clear".to_string(),
                "rain".to_string(),
                "thunder".to_string()
            ]
        );
        // `/` → toutes les commandes.
        let (start, cands) = suggestions_for_input("/");
        assert_eq!(start, 1);
        assert!(cands.contains(&"gamemode".to_string()));
        assert!(cands.contains(&"help".to_string()));
    }

    #[test]
    fn chaine_quotee_dans_une_commande() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/summon \"item\" minecraft:stone 1 8 100 8");
        assert_eq!(app.items.len(), 1);
        assert!(text(&lines).contains("Summoned new Stone"));
    }

    #[test]
    fn commande_vide_ou_incomplete() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/give");
        assert_eq!(
            plain(&lines[0]),
            "Unknown or incomplete command, see below for error"
        );
        assert!(text(&lines).contains("give<--[HERE]"));
        // L'entrée est normalisée (espaces multiples, `/` conservé).
        let lines = run_command(&mut app, "   /gamemode   creative   ");
        assert_eq!(app.game_mode, GameMode::Creative);
        assert_eq!(text(&lines), "Set own game mode to Creative Mode");
    }

    #[test]
    fn scoreboard_objectifs_et_scores() {
        use crate::world::scoreboard::DisplaySlot;

        let mut app = test_app();
        let player = app.player_name.clone();

        let lines = run_command(&mut app, "/scoreboard objectives add deaths deathCount");
        assert!(
            lines.is_empty(),
            "création silencieuse : {:?}",
            text(&lines)
        );
        assert!(
            !run_command(&mut app, "/scoreboard objectives add deaths dummy").is_empty(),
            "doublon refusé"
        );
        assert!(
            !run_command(&mut app, "/scoreboard objectives add broken nope").is_empty(),
            "critère inconnu refusé"
        );

        assert!(run_command(&mut app, "/scoreboard players set @p deaths 7").is_empty());
        assert!(run_command(&mut app, "/scoreboard players add @p deaths 3").is_empty());
        assert!(run_command(&mut app, "/scoreboard players remove @p deaths 5").is_empty());
        {
            let world = app.world.lock().expect("monde");
            assert_eq!(world.scoreboard.get_score("deaths", &player), Some(5));
        }

        assert!(
            text(&run_command(&mut app, "/scoreboard players get @p deaths")).contains("has 5")
        );
        assert!(text(&run_command(&mut app, "/scoreboard players list @p")).contains("deaths"));
        assert!(text(&run_command(&mut app, "/scoreboard objectives list")).contains("deaths"));

        assert!(
            run_command(&mut app, "/scoreboard objectives setdisplay sidebar deaths").is_empty()
        );
        {
            let world = app.world.lock().expect("monde");
            assert_eq!(
                world.scoreboard.display_objective(&DisplaySlot::Sidebar),
                Some("deaths")
            );
        }

        assert!(run_command(&mut app, "/scoreboard players reset @p").is_empty());
        {
            let world = app.world.lock().expect("monde");
            assert_eq!(world.scoreboard.get_score("deaths", &player), None);
        }
        assert!(
            !run_command(&mut app, "/scoreboard players set @p missing 1").is_empty(),
            "objectif inconnu refusé"
        );
        assert!(run_command(&mut app, "/scoreboard objectives remove deaths").is_empty());
        {
            let world = app.world.lock().expect("monde");
            assert!(world.scoreboard.objective("deaths").is_none());
        }
    }

    #[test]
    fn commande_team_collision_rule_et_membres() {
        use crate::world::scoreboard::CollisionRule;

        let mut app = test_app();
        let player = app.player_name.clone();

        let lines = run_command(&mut app, "/team add bleu");
        assert!(
            text(&lines).contains("Created team [bleu]"),
            "{}",
            text(&lines)
        );
        assert!(text(&run_command(&mut app, "/team add bleu")).contains("already exists"));
        let lines = run_command(&mut app, "/team add rouge {\"text\":\"Rouge\"}");
        assert!(
            text(&lines).contains("Created team [Rouge]"),
            "{}",
            text(&lines)
        );

        // `join <team>` sans membres : joueur source.
        assert!(text(&run_command(&mut app, "/team join bleu")).contains(&player));
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.scoreboard.team("bleu").unwrap().members, vec![player.clone()]);
        }
        assert!(text(&run_command(&mut app, "/team list")).contains("[bleu]"));
        assert!(text(&run_command(&mut app, "/team list bleu")).contains(&player));

        // `modify <team> collisionRule <never|pushOwnTeam|pushOtherTeams|always>`.
        for (lit, expected) in [
            ("never", CollisionRule::Never),
            ("pushOwnTeam", CollisionRule::PushOwnTeam),
            ("pushOtherTeams", CollisionRule::PushOtherTeams),
            ("always", CollisionRule::Always),
        ] {
            let lines = run_command(
                &mut app,
                &format!("/team modify bleu collisionRule {lit}"),
            );
            assert!(!lines.is_empty(), "message de succès {lit}");
            assert!(
                text(&lines).contains("Collision rule for team [bleu]"),
                "{}",
                text(&lines)
            );
            let world = app.world.lock().unwrap();
            assert_eq!(world.scoreboard.team("bleu").unwrap().collision_rule, expected);
        }
        // Valeur inchangée : erreur `commands.team.option.collisionRule.unchanged`.
        let lines = run_command(&mut app, "/team modify bleu collisionRule always");
        assert!(
            text(&lines).contains("Nothing changed"),
            "{}",
            text(&lines)
        );
        let lines = run_command(&mut app, "/team modify absente collisionRule never");
        assert!(
            text(&lines).contains("Unknown team 'absente'"),
            "{}",
            text(&lines)
        );

        // `modify … displayName` (composant JSON).
        let lines = run_command(&mut app, "/team modify bleu displayName {\"text\":\"Bleue\"}");
        assert!(!lines.is_empty());
        assert_eq!(
            app.world.lock().unwrap().scoreboard.team("bleu").unwrap().display_name,
            "Bleue"
        );

        // `leave` / `empty` / `remove`.
        let lines = run_command(&mut app, &format!("/team leave {player}"));
        assert!(text(&lines).contains("Removed"), "{}", text(&lines));
        assert!(app
            .world
            .lock()
            .unwrap()
            .scoreboard
            .team("bleu")
            .unwrap()
            .members
            .is_empty());
        let lines = run_command(&mut app, "/team empty bleu");
        assert!(text(&lines).contains("Nothing changed"), "{}", text(&lines));
        run_command(&mut app, "/team join bleu");
        assert!(text(&run_command(&mut app, "/team empty bleu")).contains("Removed"));
        assert!(text(&run_command(&mut app, "/team remove rouge")).contains("Removed team [Rouge]"));
        assert!(app.world.lock().unwrap().scoreboard.team("rouge").is_none());
    }

    #[test]
    fn commande_team_modify_couleur_friendlyfire_visibilites() {
        use crate::world::scoreboard::Visibility;
        let mut app = test_app();
        run_command(&mut app, "/team add bleu");

        // Couleur : success + valeur inchangée + couleur invalide.
        let lines = run_command(&mut app, "/team modify bleu color red");
        assert!(
            text(&lines).contains("Updated the color for team [bleu] to red"),
            "{}",
            text(&lines)
        );
        assert_eq!(
            app.world.lock().unwrap().scoreboard.team("bleu").unwrap().color,
            "red"
        );
        let lines = run_command(&mut app, "/team modify bleu color red");
        assert!(text(&lines).contains("Nothing changed"), "{}", text(&lines));
        let lines = run_command(&mut app, "/team modify bleu color magenta");
        assert!(
            text(&lines).contains("Unknown color 'magenta'"),
            "{}",
            text(&lines)
        );
        // Normalisation `ChatFormatting.cleanName` + `reset`.
        run_command(&mut app, "/team modify bleu color DARK_BLUE");
        assert_eq!(
            app.world.lock().unwrap().scoreboard.team("bleu").unwrap().color,
            "dark_blue"
        );
        run_command(&mut app, "/team modify bleu color reset");
        assert_eq!(
            app.world.lock().unwrap().scoreboard.team("bleu").unwrap().color,
            ""
        );
        let lines = run_command(&mut app, "/team modify bleu color reset");
        assert!(text(&lines).contains("Nothing changed"), "{}", text(&lines));
        // `bold` est un format, pas une couleur (`ColorArgument`).
        let lines = run_command(&mut app, "/team modify bleu color bold");
        assert!(text(&lines).contains("Unknown color"), "{}", text(&lines));

        // friendlyFire (défaut Vanilla true).
        let lines = run_command(&mut app, "/team modify bleu friendlyFire false");
        assert!(
            text(&lines).contains("Disabled friendly fire for team [bleu]"),
            "{}",
            text(&lines)
        );
        assert!(
            !app.world
                .lock()
                .unwrap()
                .scoreboard
                .team("bleu")
                .unwrap()
                .friendly_fire
        );
        let lines = run_command(&mut app, "/team modify bleu friendlyFire false");
        assert!(text(&lines).contains("already disabled"), "{}", text(&lines));
        let lines = run_command(&mut app, "/team modify bleu friendlyFire true");
        assert!(
            text(&lines).contains("Enabled friendly fire for team [bleu]"),
            "{}",
            text(&lines)
        );
        let lines = run_command(&mut app, "/team modify bleu friendlyFire true");
        assert!(text(&lines).contains("already enabled"), "{}", text(&lines));

        // seeFriendlyInvisibles (défaut Vanilla true).
        let lines = run_command(&mut app, "/team modify bleu seeFriendlyInvisibles true");
        assert!(text(&lines).contains("can already see"), "{}", text(&lines));
        let lines = run_command(&mut app, "/team modify bleu seeFriendlyInvisibles false");
        assert!(
            text(&lines).contains("can no longer see invisible teammates"),
            "{}",
            text(&lines)
        );
        assert!(
            !app.world
                .lock()
                .unwrap()
                .scoreboard
                .team("bleu")
                .unwrap()
                .see_friendly_invisibles
        );
        let lines = run_command(&mut app, "/team modify bleu seeFriendlyInvisibles false");
        assert!(text(&lines).contains("can't see"), "{}", text(&lines));
        let lines = run_command(&mut app, "/team modify bleu seeFriendlyInvisibles true");
        assert!(
            text(&lines).contains("can now see invisible teammates"),
            "{}",
            text(&lines)
        );

        // nametagVisibility : les 4 modes + inchangé.
        for (mode, expected, label) in [
            ("never", Visibility::Never, "Never"),
            (
                "hideForOtherTeams",
                Visibility::HideForOtherTeams,
                "Hide for other teams",
            ),
            (
                "hideForOwnTeam",
                Visibility::HideForOwnTeam,
                "Hide for own team",
            ),
            ("always", Visibility::Always, "Always"),
        ] {
            let lines = run_command(
                &mut app,
                &format!("/team modify bleu nametagVisibility {mode}"),
            );
            assert!(
                text(&lines).contains(&format!(
                    "Nametag visibility for team [bleu] is now \"{label}\""
                )),
                "{}",
                text(&lines)
            );
            assert_eq!(
                app.world
                    .lock()
                    .unwrap()
                    .scoreboard
                    .team("bleu")
                    .unwrap()
                    .nametag_visibility,
                expected
            );
            let lines = run_command(
                &mut app,
                &format!("/team modify bleu nametagVisibility {mode}"),
            );
            assert!(text(&lines).contains("Nothing changed"), "{}", text(&lines));
        }

        // deathMessageVisibility : les 4 modes + inchangé.
        for (mode, expected, label) in [
            ("never", Visibility::Never, "Never"),
            (
                "hideForOtherTeams",
                Visibility::HideForOtherTeams,
                "Hide for other teams",
            ),
            (
                "hideForOwnTeam",
                Visibility::HideForOwnTeam,
                "Hide for own team",
            ),
            ("always", Visibility::Always, "Always"),
        ] {
            let lines = run_command(
                &mut app,
                &format!("/team modify bleu deathMessageVisibility {mode}"),
            );
            assert!(
                text(&lines).contains(&format!(
                    "Death message visibility for team [bleu] is now \"{label}\""
                )),
                "{}",
                text(&lines)
            );
            assert_eq!(
                app.world
                    .lock()
                    .unwrap()
                    .scoreboard
                    .team("bleu")
                    .unwrap()
                    .death_message_visibility,
                expected
            );
        }
        let lines = run_command(&mut app, "/team modify bleu deathMessageVisibility always");
        assert!(text(&lines).contains("Nothing changed"), "{}", text(&lines));

        // Équipe inconnue.
        for sub in [
            "color red",
            "friendlyFire false",
            "seeFriendlyInvisibles false",
            "nametagVisibility never",
            "deathMessageVisibility never",
        ] {
            let lines = run_command(&mut app, &format!("/team modify absente {sub}"));
            assert!(
                text(&lines).contains("Unknown team 'absente'"),
                "{sub}: {}",
                text(&lines)
            );
        }

        // Suggestions Tab : couleurs et booléens/littéraux.
        let (_, colors) = suggestions_for_input("/team modify bleu color ");
        assert_eq!(colors.len(), 16, "{colors:?}");
        assert!(colors.contains(&"dark_blue".to_string()));
        assert!(!colors.contains(&"bold".to_string()));
        let (_, filtered) = suggestions_for_input("/team modify bleu color da");
        assert_eq!(
            filtered,
            vec![
                "dark_aqua",
                "dark_blue",
                "dark_gray",
                "dark_green",
                "dark_purple",
                "dark_red"
            ]
        );
        let (_, opts) = suggestions_for_input("/team modify bleu ");
        for lit in [
            "color",
            "friendlyFire",
            "seeFriendlyInvisibles",
            "nametagVisibility",
            "deathMessageVisibility",
        ] {
            assert!(opts.iter().any(|o| o == lit), "{lit} dans {opts:?}");
        }
        let (_, vis) = suggestions_for_input("/team modify bleu nametagVisibility ");
        assert_eq!(
            vis,
            vec!["always", "hideForOtherTeams", "hideForOwnTeam", "never"]
        );
        let (_, bools) = suggestions_for_input("/team modify bleu friendlyFire ");
        assert_eq!(bools, vec!["false", "true"]);
    }

    #[test]
    fn function_inconnue_est_une_erreur() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/function demo:missing");
        assert!(!lines.is_empty());
        assert!(text(&lines).contains("Unknown function"));
    }

    #[test]
    fn function_planifiee_puis_executee_apres_le_tick() {
        let mut app = test_app();
        {
            let mut world = app.world.lock().expect("monde");
            world.data_packs.add_function(
                "demo:hello",
                vec!["scoreboard objectives add from_fn dummy".to_string()],
            );
        }
        assert!(run_command(&mut app, "/function demo:hello").is_empty());

        let pending = {
            let mut world = app.world.lock().expect("monde");
            world.tick();
            world.drain_pending_commands(16)
        };
        assert_eq!(pending.len(), 1);
        assert_eq!(
            pending[0].source,
            crate::world::command_block::CommandSource::Function
        );
        assert!(run_command_silent(&mut app, &pending[0].command));
        let world = app.world.lock().expect("monde");
        assert!(world.scoreboard.objective("from_fn").is_some());
    }

    #[test]
    fn return_hors_fonction_renvoie_la_valeur_sans_abandon() {
        let mut app = test_app();
        let (count, lines) = run_command_outcome(&mut app, "/return 7");
        assert_eq!(count, 7);
        assert!(lines.is_empty(), "{}", text(&lines));
        let (count, _) = run_command_outcome(&mut app, "/return -3");
        assert_eq!(count, -3);
    }

    #[test]
    fn return_dans_une_fonction_abandonne_la_suite_et_preserve_les_autres_appels() {
        let mut app = test_app();
        {
            let mut world = app.world.lock().expect("monde");
            world.data_packs.add_function(
                "demo:ret",
                vec![
                    "scoreboard objectives add avant dummy".to_string(),
                    "return 42".to_string(),
                    "scoreboard objectives add apres dummy".to_string(),
                ],
            );
            world.data_packs.add_function(
                "demo:autre",
                vec!["scoreboard objectives add autre dummy".to_string()],
            );
        }
        assert!(run_command(&mut app, "/function demo:ret").is_empty());
        assert!(run_command(&mut app, "/function demo:autre").is_empty());
        let batch = {
            let mut world = app.world.lock().expect("monde");
            world.tick();
            world.drain_pending_commands(64)
        };
        assert_eq!(batch.len(), 4, "3 lignes + autre fonction : {batch:?}");
        assert_eq!(app.execute_pending_batch(batch), 3, "avant + return + autre");
        let world = app.world.lock().expect("monde");
        assert!(world.scoreboard.objective("avant").is_some());
        assert!(world.scoreboard.objective("apres").is_none(), "avortée par /return");
        assert!(world.scoreboard.objective("autre").is_some(), "autre appel intact");
    }

    #[test]
    fn return_imbrique_abandonne_la_profondeur_courante_seulement() {
        let mut app = test_app();
        {
            let mut world = app.world.lock().expect("monde");
            world.data_packs.add_function(
                "demo:outer",
                vec![
                    "function demo:inner".to_string(),
                    "scoreboard objectives add outer_after dummy".to_string(),
                ],
            );
            world.data_packs.add_function(
                "demo:inner",
                vec![
                    "return 5".to_string(),
                    "scoreboard objectives add inner_after dummy".to_string(),
                ],
            );
        }
        assert!(run_command(&mut app, "/function demo:outer").is_empty());
        // Tick 1 : `function demo:inner` (profondeur 0) puis outer_after.
        let batch = {
            let mut world = app.world.lock().expect("monde");
            world.tick();
            world.drain_pending_commands(64)
        };
        assert_eq!(batch.len(), 2);
        app.execute_pending_batch(batch);
        // Tick 2 : `return 5` puis inner_after (profondeur 1, call identique).
        let batch = {
            let mut world = app.world.lock().expect("monde");
            world.tick();
            world.drain_pending_commands(64)
        };
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].function_depth, 1);
        assert_eq!(batch[1].function_depth, 1);
        assert_eq!(app.execute_pending_batch(batch), 1, "return exécuté, suite sautée");
        let world = app.world.lock().expect("monde");
        assert!(world.scoreboard.objective("outer_after").is_some());
        assert!(world.scoreboard.objective("inner_after").is_none());
    }

    #[test]
    fn debug_start_stop_profile_les_ticks_reels() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/debug stop");
        assert!(
            text(&lines).contains("hasn't started"),
            "{}",
            text(&lines)
        );
        let (code, lines) = run_command_outcome(&mut app, "/debug start");
        assert_eq!(code, 0);
        assert_eq!(plain(&lines[0]), "Started tick profiling");
        let lines = run_command(&mut app, "/debug start");
        assert!(
            text(&lines).contains("already started"),
            "{}",
            text(&lines)
        );
        {
            let mut world = app.world.lock().expect("monde");
            world.tick();
            world.tick();
        }
        let (_, lines) = run_command_outcome(&mut app, "/debug stop");
        let message = plain(&lines[0]);
        assert!(
            message.starts_with("Stopped tick profiling after ") && message.contains(" and 2 ticks ("),
            "{message}"
        );
        let lines = run_command(&mut app, "/debug stop");
        assert!(text(&lines).contains("hasn't started"));
    }

    /// Prépare une application avec un dossier de monde jetable sous `saves/`
    /// et les fonctions fournies (`id`, lignes).
    fn debug_trace_app(name: &str, functions: &[(&str, &[&str])], tags: &[(&str, &[&str])]) -> (App, String) {
        let mut app = test_app();
        let dir = format!("__test_debug_trace_{}_{}", name, std::process::id());
        let root = crate::saves::world_path(&dir);
        let _ = std::fs::remove_dir_all(&root);
        app.world_dir = Some(dir.clone());
        {
            let mut world = app.world.lock().expect("monde");
            for (id, lines) in functions {
                world
                    .data_packs
                    .add_function(id, lines.iter().map(|s| s.to_string()).collect());
            }
            for (tag, members) in tags {
                world
                    .data_packs
                    .add_function_tag(tag, members.iter().map(|s| s.to_string()).collect());
            }
        }
        // Réinitialise le traceur thread-local entre deux scénarios.
        DEBUG_TRACE.with(|slot| *slot.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(root);
        (app, dir)
    }

    fn read_trace(app: &App, dir: &str) -> String {
        let debug_dir = crate::saves::world_path(dir).join("debug");
        let mut entries: Vec<_> = std::fs::read_dir(&debug_dir)
            .expect("dossier debug")
            .map(|e| e.expect("entrée").path())
            .collect();
        entries.sort();
        assert_eq!(entries.len(), 1, "un seul fichier de trace: {entries:?}");
        let name = entries[0].file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("debug-trace-") && name.ends_with(".txt"),
            "nom Vanilla debug-trace-<date>.txt : {name}"
        );
        std::fs::read_to_string(&entries[0]).expect("trace lisible")
    }

    /// `/debug function` : trace synchrone d'une fonction (lignes `[C]`,
    /// `[M]` pour le message de `say`, `[R = n]` après le message), fichier
    /// `debug/debug-trace-*.txt` et message de succès Vanilla.
    #[test]
    fn debug_function_trace_une_fonction_synchroniquement() {
        let (mut app, dir) = debug_trace_app(
            "simple",
            &[("test:hello", &["say hello", "setblock 1 100 1 stone"])],
            &[],
        );
        let (code, lines) = run_command_outcome(&mut app, "/debug function test:hello");
        assert_eq!(code, 2, "deux commandes tracées: {}", text(&lines));
        let msg_line = plain(&lines[0]);
        assert!(
            msg_line.starts_with("Traced 2 command(s) from function 'test:hello' to output file debug-trace-")
                && msg_line.ends_with(".txt"),
            "{msg_line}"
        );
        let trace = read_trace(&app, &dir);
        assert!(trace.starts_with("test:hello\n"), "{trace}");
        assert!(trace.contains("    [C] say hello\n"), "{trace}");
        assert!(trace.contains("        [M] [Player] hello\n"), "{trace}");
        assert!(trace.contains("    [R = 1] say hello\n"), "{trace}");
        assert!(
            trace.contains("    [C] setblock 1 100 1 stone\n        [M] Changed the block at 1, 100, 1\n    [R = 1] setblock 1 100 1 stone\n"),
            "{trace}"
        );
        // La fonction n'est pas planifiée dans la file du monde (trace synchrone).
        let world = app.world.lock().expect("monde");
        assert!(world.data_packs.function_queue.is_empty());
        drop(world);
        let _ = std::fs::remove_dir_all(crate::saves::world_path(&dir));
    }

    /// `/debug function` : appel imbriqué différé (`[F] id size=n`), `[E]`
    /// sur commande en échec, et `/return` qui n'abandonne que la profondeur
    /// courante (l'appelant poursuit).
    #[test]
    fn debug_function_imbrication_erreurs_et_return() {
        let (mut app, dir) = debug_trace_app(
            "imbrique",
            &[
                (
                    "test:outer",
                    &["function test:inner", "say outer"],
                ),
                ("test:inner", &["return 7", "say jamais", "commande_inconnue"]),
            ],
            &[],
        );
        let (code, lines) = run_command_outcome(&mut app, "/debug function test:outer");
        assert_eq!(code, 4, "outer + FunctionEntry + return + outer say: {}", text(&lines));
        let trace = read_trace(&app, &dir);
        assert!(trace.contains("    [C] function test:inner -> 0\n"), "{trace}");
        assert!(trace.contains("    [F] test:inner size=3\n"), "{trace}");
        assert!(trace.contains("        [C] return 7 -> 7\n"), "{trace}");
        assert!(!trace.contains("jamais"), "/return coupe la fonction: {trace}");
        assert!(trace.contains("    [C] say outer"), "l'appelant continue: {trace}");

        // Commande inconnue : `[E]` à la profondeur +1, la suite continue.
        let (mut app2, dir2) = debug_trace_app(
            "erreur",
            &[("test:err", &["commande_inconnue", "say apres"])],
            &[],
        );
        let (code2, _) = run_command_outcome(&mut app2, "/debug function test:err");
        assert_eq!(code2, 2);
        let trace2 = read_trace(&app2, &dir2);
        assert!(trace2.contains("        [E] "), "{trace2}");
        assert!(trace2.contains("    [C] say apres"), "{trace2}");
        let _ = std::fs::remove_dir_all(crate::saves::world_path(&dir));
        let _ = std::fs::remove_dir_all(crate::saves::world_path(&dir2));
    }

    /// `/debug function #tag` : plusieurs fonctions tracées dans l'ordre,
    /// message de succès « multiple » ; fonction inconnue → erreur Vanilla.
    #[test]
    fn debug_function_tag_et_fonction_inconnue() {
        let (mut app, dir) = debug_trace_app(
            "tag",
            &[("test:a", &["say a"]), ("test:b", &["say b"])],
            &[("test:groupe", &["test:a", "test:b"])],
        );
        let (code, lines) = run_command_outcome(&mut app, "/debug function #test:groupe");
        assert_eq!(code, 2);
        let msg_line = plain(&lines[0]);
        assert!(
            msg_line.starts_with("Traced 2 command(s) from 2 functions to output file debug-trace-"),
            "{msg_line}"
        );
        let trace = read_trace(&app, &dir);
        let a = trace.find("test:a\n").expect("en-tête a");
        let b = trace.find("test:b\n").expect("en-tête b");
        assert!(a < b, "ordre des fonctions du tag: {trace}");
        assert!(trace.contains("[C] say a"));
        assert!(trace.contains("[C] say b"));
        let _ = std::fs::remove_dir_all(crate::saves::world_path(&dir));

        let lines = run_command(&mut app, "/debug function test:absente");
        assert_eq!(plain(&lines[0]), "Unknown function test:absente");
        let lines = run_command(&mut app, "/debug function #test:absent");
        assert_eq!(plain(&lines[0]), "Unknown function tag 'test:absent'");
    }

    /// `/debug function` imbriqué dans une trace : `noRecursion` rapporté au
    /// traceur, la fonction n'est pas exécutée.
    #[test]
    fn debug_function_imbrique_rapporte_no_recursion() {
        let (mut app, dir) = debug_trace_app(
            "recursion",
            &[
                ("test:outer", &["debug function test:inner", "say apres"]),
                ("test:inner", &["say interdit"]),
            ],
            &[],
        );
        let (code, _) = run_command_outcome(&mut app, "/debug function test:outer");
        assert_eq!(code, 2);
        let trace = read_trace(&app, &dir);
        assert!(
            trace.contains("[E] Can't trace from inside of function"),
            "{trace}"
        );
        assert!(!trace.contains("interdit"), "{trace}");
        assert!(trace.contains("[C] say apres"), "{trace}");
        let _ = std::fs::remove_dir_all(crate::saves::world_path(&dir));
    }

    /// `/locate structure` : erreur Vanilla pour un identifiant inconnu et
    /// pour une structure du registre non portée (`Unsupported`).
    #[test]
    fn locate_structure_invalide_ou_non_portee() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/locate structure inconnue");
        assert_eq!(
            plain(&lines[0]),
            "There is no structure with type \"minecraft:inconnue\""
        );
        assert_eq!(lines[0].color, Some(components::RED));
    }

    /// `/locate structure` : recherche réelle dans les placements
    /// (`mineshaft`, commun) et message Vanilla avec coordonnées/distance.
    #[test]
    fn locate_structure_success() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/locate structure mineshaft");
        let message = text(&lines);
        assert!(
            message.starts_with("The nearest minecraft:mineshaft is at ["),
            "{message}"
        );
        assert!(message.contains("blocks away)"), "{message}");
    }

    /// `/locate biome` : le biome sous les pieds est trouvé à distance 0 ;
    /// un biome absent de la dimension renvoie l'erreur Vanilla.
    #[test]
    fn locate_poi_success_et_not_found() {
        let mut app = test_app();
        if let Ok(mut world) = app.world.lock() {
            world
                .pois_mut()
                .add_default(
                    crate::world::gen::feature::Pos {
                        x: 20,
                        y: 101,
                        z: 8,
                    },
                    crate::world::poi::PoiType::Bed,
                )
                .unwrap();
        }
        // Joueur en (8.5, 100, 8.5) : distance horizontale 12.
        let lines = run_command(&mut app, "/locate poi minecraft:bed");
        assert_eq!(
            text(&lines),
            "The nearest minecraft:bed is at [20, ~, 8] (12 blocks away)"
        );
        let lines = run_command(&mut app, "/locate poi minecraft:bell");
        assert_eq!(
            plain(&lines[0]),
            "Could not find a point of interest of type \"minecraft:bell\" within reasonable distance"
        );
    }

    #[test]
    fn locate_biome_success_et_not_found() {
        let mut app = test_app();
        let biome = crate::world::gen::with_world_gen(42, |gen| {
            crate::world::gen::biome::biome_key(gen.biome_at(8, 100, 8)).to_string()
        })
        .expect("worldgen");
        let lines = run_command(&mut app, &format!("/locate biome {}", biome));
        let message = text(&lines);
        assert!(
            message.starts_with(&format!("The nearest {} is at [", biome)),
            "{message}"
        );
        assert!(message.contains("(0 blocks away)"), "{message}");

        let lines = run_command(&mut app, "/locate biome minecraft:nether_wastes");
        assert_eq!(
            plain(&lines[0]),
            "Could not find a biome of type \"minecraft:nether_wastes\" within reasonable distance"
        );
    }

    /// `/fillbiome <from> <to> <biome> [replace <filtre>]` : surcharges quart
    /// 4×4×4, comptage Vanilla, filtre par biome ou tag, erreurs de volume et
    /// de chunk non chargé.
    #[test]
    fn fillbiome_pose_filtre_et_erreurs() {
        use crate::world::gen::biome::{biome, biome_key, biome_registry};
        let mut app = test_app();
        let desert = biome_registry().unwrap().id("minecraft:desert").unwrap();
        let snowy = biome_registry()
            .unwrap()
            .id("minecraft:snowy_plains")
            .unwrap();

        // 0..7 → coins quantifiés 0 et 4 → 2×2×2 = 8 cellules quart.
        let lines = run_command(&mut app, "/fillbiome 0 0 0 7 7 7 minecraft:desert");
        assert_eq!(
            text(&lines),
            "8 biome entry/entries set between 0, 0, 0 and 4, 4, 4"
        );
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.biome_id_at(0, 0, 0), Some(desert));
            assert_eq!(world.biome_id_at(7, 7, 7), Some(desert));
            assert_eq!(
                crate::world::block::environment::biome_at(&world, (4, 4, 4)).map(|b| b.key),
                Some("minecraft:desert")
            );
        }

        // Filtre : seule la cellule (0,0,0) encore désert parmi les cellules
        // 0..=1 en x/z et y=0/4 ? On remet d'abord une seule cellule.
        let lines = run_command(&mut app, "/fillbiome 0 0 0 3 3 3 minecraft:plains");
        assert!(text(&lines).starts_with("1 biome entry/entries"), "{}", text(&lines));
        // Tag `#minecraft:is_overworld` couvre plains parmi les 8 cellules.
        let lines = run_command(
            &mut app,
            "/fillbiome 0 0 0 7 7 7 minecraft:snowy_plains replace #minecraft:is_overworld",
        );
        assert!(
            text(&lines).starts_with("8 biome entry/entries"),
            "{}",
            text(&lines)
        );
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.biome_id_at(0, 0, 0), Some(snowy));
            assert_eq!(
                biome_key(world.biome_id_at(4, 4, 4).unwrap()),
                "minecraft:snowy_plains"
            );
        }
        // `replace` par biome exact.
        let lines = run_command(
            &mut app,
            "/fillbiome 0 0 0 7 7 7 minecraft:desert replace minecraft:snowy_plains",
        );
        assert!(
            text(&lines).starts_with("8 biome entry/entries"),
            "{}",
            text(&lines)
        );
        // Rien à remplacer : 0 cellule comptée (Vanilla renvoie 0).
        let lines = run_command(
            &mut app,
            "/fillbiome 0 0 0 7 7 7 minecraft:plains replace minecraft:snowy_plains",
        );
        assert!(
            text(&lines).starts_with("0 biome entry/entries"),
            "{}",
            text(&lines)
        );
        let world = app.world.lock().unwrap();
        assert_eq!(world.biome_id_at(0, 0, 0), Some(desert));
        assert_eq!(biome(biome_registry().unwrap().id("minecraft:plains").unwrap()).unwrap().key, "minecraft:plains");
        drop(world);

        // Chunk voisin non chargé.
        let lines = run_command(&mut app, "/fillbiome -3 0 0 3 3 3 minecraft:desert");
        assert_eq!(plain(&lines[0]), "That position is not loaded");
        // Volume > `commandModificationBlockLimit` (32768 par défaut).
        app.game_rules.set("commandModificationBlockLimit", 100);
        let lines = run_command(&mut app, "/fillbiome 0 0 0 7 7 7 minecraft:desert");
        assert!(
            plain(&lines[0])
                .starts_with("Too many blocks in the specified volume"),
            "{}",
            plain(&lines[0])
        );
        // Biome cible en tag refusé (`ResourceArgument` non-tag).
        let lines = run_command(&mut app, "/fillbiome 0 0 0 3 3 3 #minecraft:is_overworld");
        assert!(plain(&lines[0]).contains("Invalid ID"), "{}", plain(&lines[0]));
    }

    #[test]
    fn locate_suggestions_structures_et_biomes() {
        let (_, structures) = suggestions_for_input("/locate structure ");
        assert!(
            structures
                .iter()
                .any(|c| c == "minecraft:desert_pyramid"),
            "{structures:?}"
        );
        assert!(
            structures
                .iter()
                .all(|c| c.starts_with("minecraft:")),
            "{structures:?}"
        );
        let (_, biomes) = suggestions_for_input("/locate biome minecraft:pl");
        assert!(biomes.iter().any(|c| c == "minecraft:plains"), "{biomes:?}");
    }

    #[test]
    fn time_query_vanilla() {
        let mut app = test_app();
        app.world_time = 24_000 * 3 + 6_000;
        let lines = run_command(&mut app, "/time query daytime");
        assert_eq!(text(&lines), "The time is 6000");
        let lines = run_command(&mut app, "/time query day");
        assert_eq!(text(&lines), "The time is 3");
        let lines = run_command(&mut app, "/time query gametime");
        assert_eq!(text(&lines), "The time is 78000");
    }

    #[test]
    fn tp_targets_destination_et_bornes() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/tp @s 1 2 3");
        // `Vec3Argument` centre les entiers absolus (`WorldCoordinate` +0.5).
        assert_eq!(
            text(&lines),
            "Teleported Player to 1.500000, 2.000000, 3.500000"
        );
        assert_eq!(app.player.as_ref().unwrap().position.x, 1.5);
        let lines = run_command(&mut app, "/tp @s");
        assert_eq!(text(&lines), "Teleported Player to Player");
        let lines = run_command(&mut app, "/tp @s 30000000 0 0");
        assert_eq!(plain(&lines[0]), "Invalid position for teleport");
        // Mode inchangé : aucun message (`ServerPlayer.setGameMode` faux).
        run_command(&mut app, "/gamemode creative");
        assert!(run_command(&mut app, "/gamemode creative").is_empty());
    }

    #[test]
    fn effect_give_clear_et_erreurs() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/effect give @s speed 5 1");
        assert_eq!(text(&lines), "Applied effect Speed to Player");
        let effect = app
            .worlds
            .effects
            .get("minecraft:speed")
            .expect("effet appliqué");
        assert_eq!(effect.duration, 100);
        assert_eq!(effect.amplifier, 1);
        assert!(effect.show_particles);

        let lines = run_command(&mut app, "/effect give @s speed infinite 2 true");
        let effect = app.worlds.effects.get("minecraft:speed").unwrap();
        assert_eq!(effect.duration, -1);
        assert_eq!(effect.amplifier, 2);
        assert!(!effect.show_particles);
        assert_eq!(text(&lines), "Applied effect Speed to Player");

        let lines = run_command(&mut app, "/effect clear @s speed");
        assert_eq!(text(&lines), "Removed effect Speed from Player");
        let lines = run_command(&mut app, "/effect clear @s speed");
        assert_eq!(
            plain(&lines[0]),
            "Target doesn't have the requested effect"
        );

        run_command(&mut app, "/effect give @s absorption 5 1");
        assert_eq!(app.player_health.absorption_amount(), 8.0);
        let lines = run_command(&mut app, "/effect clear @s absorption");
        assert_eq!(text(&lines), "Removed effect Absorption from Player");
        assert_eq!(app.player_health.absorption_amount(), 0.0);
        run_command(&mut app, "/effect give @s absorption 5 0");
        assert_eq!(app.player_health.absorption_amount(), 4.0);
        let lines = run_command(&mut app, "/effect clear");
        assert_eq!(text(&lines), "Removed every effect from Player");
        assert_eq!(app.player_health.absorption_amount(), 0.0);

        run_command(&mut app, "/effect give @s poison");
        let lines = run_command(&mut app, "/effect clear");
        assert_eq!(text(&lines), "Removed every effect from Player");

        let lines = run_command(&mut app, "/effect give @s inconnu");
        assert_eq!(plain(&lines[0]), "Unknown effect 'minecraft:inconnu'");
    }

    #[test]
    fn effect_instantane_applique_sans_etre_stocke() {
        let mut app = test_app();
        app.player_health.health = 10.0;
        let lines = run_command(&mut app, "/effect give @s instant_health 1 1");
        assert_eq!(text(&lines), "Applied effect Instant Health to Player");
        assert_eq!(app.player_health.health, 18.0, "4 << 1 = 8 PV");
        assert!(
            app.worlds.effects.get("minecraft:instant_health").is_none(),
            "un effet instantané n'est pas conservé"
        );

        app.player_health.health = 20.0;
        app.player_health.invulnerable = 0;
        run_command(&mut app, "/effect give @s instant_damage 1 0");
        assert_eq!(app.player_health.health, 14.0, "6 << 0 = 6 dégâts");
    }

    #[test]
    fn give_targets_et_limite_vanilla() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/give @s stone 64");
        assert_eq!(text(&lines), "Gave 64 Stone to Player");
        let lines = run_command(&mut app, "/give @s stone 6401");
        assert_eq!(
            plain(&lines[0]),
            "Can't give more than 6400 of Stone"
        );
        let lines = run_command(&mut app, "/give @e stone");
        assert_eq!(plain(&lines[0]), "No player was found");
    }

    /// `GiveCommand` : quand l'inventaire est plein, la pile lâchée au sol a
    /// `PickupDelay = 0` (`setNoPickUpDelay`) et `target = player.getUUID()`
    /// (`setTarget`) ; elle n'est donc ramassable que par le joueur local.
    #[test]
    fn give_inventaire_plein_cible_le_joueur_sans_delai() {
        let mut app = test_app();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        for slot in app.inventory.slots.iter_mut() {
            *slot = crate::inventory::ItemStack::new(stone, 64);
        }
        let lines = run_command(&mut app, "/give @s coal 1");
        assert!(text(&lines).contains("Gave 1 Coal to Player"));
        let dropped = app.items.last().expect("pile lâchée au sol");
        assert_eq!(dropped.pickup_delay, 0, "setNoPickUpDelay");
        assert_eq!(dropped.target, Some(app.ender_player_uuid()));
    }

    #[test]
    fn setblock_et_fill_modes() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/setblock 2 150 2 stone");
        assert_eq!(text(&lines), "Changed the block at 2, 150, 2");
        let lines = run_command(&mut app, "/setblock 2 150 2 dirt keep");
        assert_eq!(plain(&lines[0]), "Could not set the block");
        let lines = run_command(&mut app, "/setblock 3 150 3 dirt keep");
        assert_eq!(text(&lines), "Changed the block at 3, 150, 3");

        // `hollow` : coque de pierre + intérieur d'air. Comptes exacts
        // (`BlockInput.place` ne compte que les **changements**) : 26 blocs
        // posés, le cœur d'air est déjà en place.
        let lines = run_command(&mut app, "/fill 4 150 4 6 152 6 stone hollow");
        assert_eq!(text(&lines), "Successfully filled 26 block(s)");
        let world = app.world.lock().unwrap();
        assert_eq!(world.get_block_world(5, 151, 5), 0, "centre creux");
        assert_ne!(world.get_block_world(4, 150, 4), 0, "coque posée");
        drop(world);

        // `destroy` : l'ancien bloc est jeté (`destroyBlock(pos, true)`).
        let items_before = app.items.len();
        let lines = run_command(&mut app, "/setblock 3 150 3 air destroy");
        assert_eq!(text(&lines), "Changed the block at 3, 150, 3");
        assert!(
            app.items.len() > items_before,
            "destroy jette l'ancien bloc"
        );

        // `outline` : uniquement la surface (26 blocs pour 3×3×3).
        let lines = run_command(&mut app, "/fill 8 150 8 10 152 10 stone outline");
        assert_eq!(text(&lines), "Successfully filled 26 block(s)");

        // `replace <filter>` : seuls les blocs correspondants sont remplacés.
        run_command(&mut app, "/fill 12 150 12 13 150 12 stone");
        run_command(&mut app, "/setblock 12 150 12 dirt");
        let lines =
            run_command(&mut app, "/fill 12 150 12 13 150 12 diamond_block replace dirt");
        assert_eq!(text(&lines), "Successfully filled 1 block(s)");
        {
            let world = app.world.lock().unwrap();
            let diamond = crate::minecraft_data::id_by_name("diamond_block").unwrap();
            let stone = crate::minecraft_data::id_by_name("stone").unwrap();
            assert_eq!(world.get_block_world(12, 150, 12), diamond);
            assert_eq!(world.get_block_world(13, 150, 12), stone, "filtre respecté");
        }
    }

    #[test]
    fn clone_normal_force_et_move() {
        let mut app = test_app();
        run_command(&mut app, "/fill 0 150 0 1 150 1 stone");
        let lines = run_command(&mut app, "/clone 0 150 0 1 150 1 10 150 10");
        assert_eq!(text(&lines), "Successfully cloned 4 block(s)");
        {
            let world = app.world.lock().unwrap();
            assert_ne!(world.get_block_world(10, 150, 10), 0);
            assert_ne!(world.get_block_world(11, 150, 11), 0);
            assert_ne!(world.get_block_world(0, 150, 0), 0, "normal conserve");
        }
        // Chevauchement refusé en mode normal.
        let lines = run_command(&mut app, "/clone 0 150 0 1 150 1 1 150 1");
        assert_eq!(
            plain(&lines[0]),
            "The source and destination areas cannot overlap"
        );
        // `force` autorise le chevauchement.
        let lines = run_command(&mut app, "/clone 0 150 0 1 150 1 1 150 1 replace force");
        assert_eq!(text(&lines), "Successfully cloned 4 block(s)");
        // `move` vide la source.
        let lines = run_command(&mut app, "/clone 10 150 10 11 150 11 12 150 12 replace move");
        assert_eq!(text(&lines), "Successfully cloned 4 block(s)");
        let world = app.world.lock().unwrap();
        assert_eq!(world.get_block_world(10, 150, 10), 0);
        assert_ne!(world.get_block_world(12, 150, 12), 0);
        drop(world);

        // `filtered <filter>` : ne clone que les blocs **source** correspondants
        // (`BlockPredicateArgument` sur la source, comme `FILTER_AIR` pour
        // `masked`).
        run_command(&mut app, "/fill 0 153 0 1 153 0 stone");
        run_command(&mut app, "/setblock 0 153 0 dirt");
        let lines = run_command(&mut app, "/clone 0 153 0 1 153 0 5 153 5 filtered dirt");
        assert_eq!(text(&lines), "Successfully cloned 1 block(s)");
        {
            let world = app.world.lock().unwrap();
            let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
            assert_eq!(world.get_block_world(5, 153, 5), dirt, "bloc filtré copié");
            assert_eq!(
                world.get_block_world(6, 153, 5),
                0,
                "source non filtrée ignorée"
            );
        }

        // `masked` : l'air source n'est pas copié (`FILTER_AIR`).
        run_command(&mut app, "/setblock 3 153 0 stone");
        let lines = run_command(&mut app, "/clone 2 153 0 3 153 0 5 153 7 masked");
        assert_eq!(text(&lines), "Successfully cloned 1 block(s)");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.get_block_world(5, 153, 7), 0, "air non copié");
            assert_ne!(world.get_block_world(6, 153, 7), 0, "bloc copié");
        }
    }

    /// `BlockStateArgument`/`BlockInput` : états `[...]`, NBT `{...}` (chargé
    /// dans le block entity) et compte exact — rejouer la même pose échoue
    /// avec `commands.setblock.failed` (`Level.setBlock` ne change rien).
    #[test]
    fn setblock_etats_nbt_et_pose_inchangee() {
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut app = test_app();
        // États de bloc (`BlockStateParser.readProperties`).
        let lines = run_command(&mut app, "/setblock 0 150 0 oak_stairs[facing=east,half=top]");
        assert_eq!(text(&lines), "Changed the block at 0, 150, 0");
        {
            let world = app.world.lock().unwrap();
            let state = world.get_state_world(0, 150, 0);
            assert_eq!(crate::world::block::property(state, "facing"), Some("east"));
            assert_eq!(crate::world::block::property(state, "half"), Some("top"));
        }
        // Pose identique : `BlockInput.place` renvoie `false` → échec Vanilla.
        let lines = run_command(&mut app, "/setblock 0 150 0 oak_stairs[facing=east,half=top]");
        assert_eq!(plain(&lines[0]), "Could not set the block");
        // Propriété différente : changement accepté.
        let lines = run_command(&mut app, "/setblock 0 150 0 oak_stairs[facing=west,half=top]");
        assert_eq!(text(&lines), "Changed the block at 0, 150, 0");

        // NBT de l'entrée de bloc (`BlockInput.tag` → `BlockEntity.load`).
        let lines = run_command(
            &mut app,
            "/setblock 0 151 0 chest{Items:[{Slot:0b,id:\"minecraft:stone\",Count:2b}]}",
        );
        assert_eq!(text(&lines), "Changed the block at 0, 151, 0");
        // Prédicat NBT : `NbtUtils.compareNbt` sur `saveWithFullMetadata`.
        let lines = run_command(
            &mut app,
            "/execute if block 0 151 0 chest{Items:[{id:\"minecraft:stone\"}]}",
        );
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(
            &mut app,
            "/execute if block 0 151 0 chest{Items:[{id:\"minecraft:dirt\"}]}",
        );
        assert_eq!(text(&lines), "Test failed");
        crate::world::block_entity::clear_registry();
    }

    /// `BlockInput.place` : `/setblock`, `/fill` et `/clone` créent le block
    /// entity par défaut du bloc dès que l'état change (`newBlockEntity`),
    /// avant de charger un éventuel NBT ; `/clone` sans état sérialisé recrée
    /// aussi le block entity par défaut.
    #[test]
    fn setblock_fill_clone_creent_les_block_entities_par_defaut() {
        use crate::world::block_entity::{self, BlockEntity};
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let mut app = test_app();

        // `/setblock … chest` sans NBT : coffre vide présent au registre.
        assert_eq!(
            text(&run_command(&mut app, "/setblock 0 152 0 chest")),
            "Changed the block at 0, 152, 0"
        );
        assert!(matches!(
            block_entity::get((0, 152, 0)),
            Some(BlockEntity::Chest(_))
        ));
        // Fourneau par défaut, prêt à cuire au tick suivant.
        run_command(&mut app, "/setblock 1 152 0 furnace");
        assert!(matches!(
            block_entity::get((1, 152, 0)),
            Some(BlockEntity::Furnace(_))
        ));
        // Spawner : état par défaut puis `BlockEntity.load` fusionne le NBT.
        assert_eq!(
            text(&run_command(
                &mut app,
                "/setblock 2 152 0 spawner{SpawnData:{entity:{id:\"minecraft:zombie\"}},Delay:100}"
            )),
            "Changed the block at 2, 152, 0"
        );
        match block_entity::get((2, 152, 0)) {
            Some(BlockEntity::Spawner(s)) => {
                assert_eq!(s.entity, Some(crate::entity::registry::MobKind::Zombie));
                assert_eq!(s.spawn_delay, 100);
            }
            other => panic!("spawner attendu, obtenu {other:?}"),
        }
        // Bloc de commande : NBT `Command` chargé dans `World.command_blocks`.
        assert_eq!(
            text(&run_command(
                &mut app,
                "/setblock 3 152 0 command_block[facing=east]{Command:\"say hi\"}"
            )),
            "Changed the block at 3, 152, 0"
        );
        {
            let world = app.world.lock().unwrap();
            let data = world
                .command_blocks
                .get(&(3, 152, 0))
                .expect("block entity de bloc de commande");
            assert_eq!(data.command, "say hi");
            assert_eq!(
                data.facing,
                crate::world::command_block::DIRECTION_EAST,
                "orientation reprise de l'état posé"
            );
        }
        // Bannière, bibliothèque sculptée, pot décoré, boîte de shulker.
        run_command(&mut app, "/setblock 4 152 0 white_banner");
        assert!(matches!(
            block_entity::get((4, 152, 0)),
            Some(BlockEntity::Banner(_))
        ));
        run_command(&mut app, "/setblock 5 152 0 chiseled_bookshelf");
        assert!(matches!(
            block_entity::get((5, 152, 0)),
            Some(BlockEntity::ChiseledBookShelf(_))
        ));
        run_command(&mut app, "/setblock 6 152 0 decorated_pot");
        assert!(matches!(
            block_entity::get((6, 152, 0)),
            Some(BlockEntity::DecoratedPot(_))
        ));
        run_command(&mut app, "/setblock 7 152 0 white_shulker_box");
        assert!(matches!(
            block_entity::get((7, 152, 0)),
            Some(BlockEntity::ShulkerBox(_))
        ));

        // `/fill … barrel` : un block entity par bloc réellement changé.
        assert_eq!(
            text(&run_command(&mut app, "/fill 0 153 0 2 153 0 barrel")),
            "Successfully filled 3 block(s)"
        );
        for x in 0..=2 {
            assert!(
                matches!(
                    block_entity::get((x, 153, 0)),
                    Some(BlockEntity::Barrel(_))
                ),
                "tonneau par défaut en x={x}"
            );
        }

        // `/clone` : le NBT du coffre source (Items) est chargé dans la copie.
        run_command(
            &mut app,
            "/setblock 8 152 0 chest{Items:[{Slot:0b,id:\"minecraft:stone\",Count:2b}]}",
        );
        assert_eq!(
            text(&run_command(&mut app, "/clone 8 152 0 8 152 0 9 152 0")),
            "Successfully cloned 1 block(s)"
        );
        match block_entity::get((9, 152, 0)) {
            Some(BlockEntity::Chest(c)) => {
                let slot = c.slots[0];
                assert_eq!(slot.count, 2);
                assert_eq!(
                    crate::minecraft_data::item_name_by_id(slot.id as u32),
                    Some("stone")
                );
            }
            other => panic!("coffre cloné attendu, obtenu {other:?}"),
        }
        // Source volontairement sans block entity : la copie reçoit le block
        // entity par défaut du type (comme `newBlockEntity` de Vanilla).
        run_command(&mut app, "/setblock 10 152 0 barrel");
        block_entity::take((10, 152, 0));
        assert_eq!(
            text(&run_command(&mut app, "/clone 10 152 0 10 152 0 11 152 0")),
            "Successfully cloned 1 block(s)"
        );
        assert!(matches!(
            block_entity::get((11, 152, 0)),
            Some(BlockEntity::Barrel(_))
        ));
        block_entity::clear_registry();
    }

    /// `/fill replace <filter>` : prédicat de bloc (`BlockPredicateArgument`) —
    /// bloc, états de bloc et tag `#ns:nom`.
    #[test]
    fn fill_replace_predicats_etats_et_tags() {
        let mut app = test_app();
        // Tag : `#minecraft:logs` ne remplace que les bûches.
        run_command(&mut app, "/setblock 0 160 0 oak_log");
        run_command(&mut app, "/setblock 1 160 0 stone");
        let lines = run_command(
            &mut app,
            "/fill 0 160 0 1 160 0 diamond_block replace #minecraft:logs",
        );
        assert_eq!(text(&lines), "Successfully filled 1 block(s)");
        {
            let world = app.world.lock().unwrap();
            let diamond = crate::minecraft_data::id_by_name("diamond_block").unwrap();
            let stone = crate::minecraft_data::id_by_name("stone").unwrap();
            assert_eq!(world.get_block_world(0, 160, 0), diamond);
            assert_eq!(world.get_block_world(1, 160, 0), stone, "filtre tag respecté");
        }
        // États : `oak_stairs[facing=east]` ne vaut que pour cette orientation.
        run_command(&mut app, "/setblock 0 161 0 oak_stairs[facing=east]");
        run_command(&mut app, "/setblock 1 161 0 oak_stairs[facing=north]");
        let lines = run_command(
            &mut app,
            "/fill 0 161 0 1 161 0 diamond_block replace oak_stairs[facing=east]",
        );
        assert_eq!(text(&lines), "Successfully filled 1 block(s)");
        {
            let world = app.world.lock().unwrap();
            let diamond = crate::minecraft_data::id_by_name("diamond_block").unwrap();
            assert_eq!(world.get_block_world(0, 161, 0), diamond);
            assert_ne!(world.get_block_world(1, 161, 0), diamond, "état respecté");
        }
        // Aucun bloc correspondant : `commands.fill.failed`.
        let lines = run_command(
            &mut app,
            "/fill 0 162 0 1 162 0 diamond_block replace #minecraft:logs",
        );
        assert_eq!(plain(&lines[0]), "No blocks were filled");
    }

    /// `/execute if|unless` : prédicat de bloc (`block`), `loaded`, `dimension`
    /// et `biome`.
    #[test]
    fn execute_if_block_predicat_loaded_dimension_biome() {
        let mut app = test_app();
        run_command(&mut app, "/setblock 0 170 0 oak_log");
        let lines = run_command(&mut app, "/execute if block 0 170 0 #minecraft:logs");
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(&mut app, "/execute unless block 0 170 0 stone");
        assert_eq!(text(&lines), "Test passed");
        run_command(&mut app, "/setblock 1 170 0 oak_stairs[facing=east]");
        let lines = run_command(&mut app, "/execute if block 1 170 0 oak_stairs[facing=east]");
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(&mut app, "/execute if block 1 170 0 oak_stairs[facing=west]");
        assert_eq!(text(&lines), "Test failed");

        // `loaded` (`ExecuteCommand.isChunkLoaded`).
        let lines = run_command(&mut app, "/execute if loaded 0 0 0");
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(&mut app, "/execute if loaded 500 0 500");
        assert_eq!(text(&lines), "Test failed");
        let lines = run_command(&mut app, "/execute unless loaded 500 0 500");
        assert_eq!(text(&lines), "Test passed");

        // `dimension` : comparaison avec le niveau courant.
        let lines = run_command(&mut app, "/execute if dimension minecraft:overworld");
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(&mut app, "/execute if dimension minecraft:the_nether");
        assert_eq!(text(&lines), "Test failed");

        // `biome` : le biome réel de la colonne (`y` moteur → y Vanilla).
        let (seed, dimension) = {
            let world = app.world.lock().unwrap();
            (world.generator.seed(), world.dimension)
        };
        let vanilla_quart_y = dimension.to_vanilla_y(100) >> 2;
        let key = crate::world::gen::with_world_gen_dim(seed, dimension, |gen| {
            crate::world::gen::biome::biome_key(gen.biome_at_quart_cached(0, vanilla_quart_y, 0))
        })
        .expect("générateur");
        let lines = run_command(&mut app, &format!("/execute if biome 0 100 0 {key}"));
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(&mut app, &format!("/execute unless biome 0 100 0 {key}"));
        assert_eq!(text(&lines), "Test failed");
        // `ResourceOrTagArgument` : identifiant inconnu → erreur de parse.
        let lines = run_command(&mut app, "/execute if biome 0 100 0 minecraft:zzz_inconnu");
        assert!(
            text(&lines).contains("Can't find element"),
            "{}",
            text(&lines)
        );
    }

    /// `/execute store (result|success) <score|block|entity|storage>` avec type
    /// et facteur d'échelle (`ExecuteCommand.storeData` / `storeValue`).
    #[test]
    fn execute_store_score_block_storage() {
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut app = test_app();
        run_command(&mut app, "/scoreboard objectives add obj dummy");
        // `store result` : le résultat de la commande (ici 1 pour `/setblock`).
        run_command(
            &mut app,
            "/execute store result score @s obj run setblock 0 180 0 stone",
        );
        let lines = run_command(&mut app, "/execute if score @s obj matches 1");
        assert_eq!(text(&lines), "Test passed");

        // `store success` : 0 quand la commande échoue (pose inchangée).
        run_command(
            &mut app,
            "/execute store success score @s obj run setblock 0 180 0 stone",
        );
        let lines = run_command(&mut app, "/execute if score @s obj matches 0");
        assert_eq!(text(&lines), "Test passed");

        // `store result block <pos> <path> <type> <scale>` : écriture NBT.
        run_command(&mut app, "/setblock 0 181 0 furnace");
        crate::world::block_entity::store(
            (0, 181, 0),
            crate::world::block_entity::BlockEntity::Furnace(
                crate::container::furnace::FurnaceState::new(
                    crate::container::furnace::FurnaceKind::Furnace,
                ),
            ),
        );
        run_command(
            &mut app,
            "/execute store result block 0 181 0 BurnTime int 2 run setblock 1 181 0 stone",
        );
        let lines = run_command(&mut app, "/data get block 0 181 0 BurnTime 1");
        assert!(
            text(&lines).contains("after scale factor of 1.00 is 2"),
            "BurnTime stocké : {}",
            text(&lines)
        );

        // `store result storage <id> <path> <type> <scale>`.
        run_command(
            &mut app,
            "/execute store result storage demo:count Counter int 1 run setblock 2 181 0 stone",
        );
        let lines = run_command(&mut app, "/data get storage demo:count Counter 1");
        assert!(
            text(&lines).contains("after scale factor of 1.00 is 1"),
            "storage stocké : {}",
            text(&lines)
        );
        crate::world::block_entity::clear_registry();
    }

    // ── /worldborder (`WorldBorderCommand`) ─────────────────────────────────

    #[test]
    fn worldborder_get_set_add_et_messages() {
        let mut app = test_app();
        let now = crate::world::world_border::now_ms();

        // `get` : `%.0f` de la taille par défaut (float Vanilla 5.999997E7F).
        let lines = run_command(&mut app, "/worldborder get");
        assert_eq!(
            text(&lines),
            "The world border is currently 59999968 block(s) wide"
        );

        // `set` immédiat : message `set.immediate`, compteur = delta tronqué.
        let lines = run_command(&mut app, "/worldborder set 10");
        assert_eq!(text(&lines), "Set the world border to 10.0 block(s) wide");
        assert_eq!(app.world_border.size(now), 10.0);

        // Taille identique : erreur `set.failed.nochange`.
        let lines = run_command(&mut app, "/worldborder set 10");
        assert_eq!(
            plain(&lines[0]),
            "Nothing changed. The world border is already that size"
        );

        // `set <distance> <time>` : interpolation (`set.grow`), la taille lue
        // immédiatement est encore l'ancienne.
        let lines = run_command(&mut app, "/worldborder set 30 2");
        assert_eq!(
            text(&lines),
            "Growing the world border to 30.0 blocks wide over 2 seconds"
        );
        let now = crate::world::world_border::now_ms();
        assert_eq!(app.world_border.size(now), 10.0);
        assert!(app.world_border.status() == crate::world::world_border::BorderStatus::Growing);
        // À mi-durée, la taille vaut 20.
        let target = app.world_border.lerp_target();
        assert_eq!(target, 30.0);

        // `add -5` **sans** temps : immédiat (Vanilla passe 0L), même si une
        // interpolation est en cours.
        let lines = run_command(&mut app, "/worldborder add -5");
        assert_eq!(text(&lines), "Set the world border to 5.0 block(s) wide");
        assert_eq!(app.world_border.size(crate::world::world_border::now_ms()), 5.0);

        // `add -5 2` : interpolation, durée = temps restant + 2 s.
        run_command(&mut app, "/worldborder set 50");
        let lines = run_command(&mut app, "/worldborder add -5 2");
        assert!(
            text(&lines).starts_with("Shrinking the world border to 45.0"),
            "{:?}",
            text(&lines)
        );
        assert_eq!(app.world_border.lerp_target(), 45.0);

        // `add 5` sans interpolation restante finit statique. Un passage par
        // 49 puis 50 évite la course au milliseconde où `set 50` (juste après
        // le début de l'interpolation 50→45) serait un no-op « déjà 50 ».
        run_command(&mut app, "/worldborder set 49");
        let lines = run_command(&mut app, "/worldborder set 50");
        assert_eq!(text(&lines), "Set the world border to 50.0 block(s) wide");
        let lines = run_command(&mut app, "/worldborder add 5");
        assert_eq!(text(&lines), "Set the world border to 55.0 block(s) wide");
        assert_eq!(app.world_border.size(crate::world::world_border::now_ms()), 55.0);
        assert_eq!(app.world_border.status(), crate::world::world_border::BorderStatus::Stationary);

        // Bornes : trop petite / trop grande.
        let lines = run_command(&mut app, "/worldborder set 0");
        assert_eq!(
            plain(&lines[0]),
            "World border cannot be smaller than 1 block wide"
        );
        // La borne Brigadier (`DoubleArgumentType.doubleArg(±MAX_SIZE)`) rejette
        // cette valeur au parse, avant `setSize` (comme Vanilla).
        let lines = run_command(&mut app, "/worldborder set 59999999");
        assert!(
            plain(&lines[0]).starts_with("Double must not be more than"),
            "{}",
            text(&lines)
        );
    }

    #[test]
    fn worldborder_center_damage_et_warning() {
        let mut app = test_app();
        // `center` : Vec2Argument.vec2() centre les entiers absolus (+0.5).
        let lines = run_command(&mut app, "/worldborder center 1 2");
        assert_eq!(
            text(&lines),
            "Set the center of the world border to 1.50, 2.50"
        );
        assert_eq!(app.world_border.center_x(), 1.5);
        assert_eq!(app.world_border.center_z(), 2.5);
        // Même centre : erreur `center.failed`.
        let lines = run_command(&mut app, "/worldborder center 1 2");
        assert_eq!(
            plain(&lines[0]),
            "Nothing changed. The world border is already centered there"
        );
        // Centre relatif (`~ ~`) : résolu sur la position du joueur (8.5, 8.5).
        let lines = run_command(&mut app, "/worldborder center ~ ~");
        assert_eq!(
            text(&lines),
            "Set the center of the world border to 8.50, 8.50"
        );
        // Trop loin : `set.failed.far`.
        let lines = run_command(&mut app, "/worldborder center 30000000 0");
        assert!(
            plain(&lines[0]).starts_with("World border cannot be further out than"),
            "{}",
            text(&lines)
        );

        // `damage amount` / `buffer` : messages `%.2f`, refus si inchangé.
        let lines = run_command(&mut app, "/worldborder damage amount 0.5");
        assert_eq!(
            text(&lines),
            "Set the world border damage to 0.50 per block each second"
        );
        assert_eq!(app.world_border.damage_per_block(), 0.5);
        let lines = run_command(&mut app, "/worldborder damage amount 0.5");
        assert_eq!(
            plain(&lines[0]),
            "Nothing changed. The world border damage is already that amount"
        );
        let lines = run_command(&mut app, "/worldborder damage buffer 12.5");
        assert_eq!(
            text(&lines),
            "Set the world border damage buffer to 12.50 block(s)"
        );
        assert_eq!(app.world_border.damage_safe_zone(), 12.5);

        // `warning time` / `warning distance` : refus si inchangé.
        let lines = run_command(&mut app, "/worldborder warning time 20");
        assert_eq!(
            text(&lines),
            "Set the world border warning time to 20 second(s)"
        );
        assert_eq!(app.world_border.warning_time(), 20);
        let lines = run_command(&mut app, "/worldborder warning time 20");
        assert_eq!(
            plain(&lines[0]),
            "Nothing changed. The world border warning is already that amount of time"
        );
        let lines = run_command(&mut app, "/worldborder warning distance 3");
        assert_eq!(
            text(&lines),
            "Set the world border warning distance to 3 block(s)"
        );
        assert_eq!(app.world_border.warning_blocks(), 3);

        // Suggestion Tab : littéraux et argument Vec2.
        let (_, cands) = suggestions_for_input("/worldborder ");
        for lit in ["add", "set", "center", "damage", "get", "warning"] {
            assert!(cands.contains(&lit.to_string()), "{cands:?}");
        }
        let (_, cands) = suggestions_for_input("/worldborder warning ");
        assert_eq!(
            cands,
            vec!["distance".to_string(), "time".to_string()]
        );
    }

    // ─────────────────────────── /xp ───────────────────────────────────────

    #[test]
    fn xp_parsing_execution_et_messages() {
        let mut app = test_app();
        app.worlds.experience = Default::default();

        // Alias `/experience` et `/xp` : mêmes sous-commandes.
        let (_, cands) = suggestions_for_input("/xp ");
        for lit in ["add", "set", "query"] {
            assert!(cands.contains(&lit.to_string()), "{cands:?}");
        }
        let (_, cands) = suggestions_for_input("/experience ");
        for lit in ["add", "set", "query"] {
            assert!(cands.contains(&lit.to_string()), "{cands:?}");
        }

        let lines = run_command(&mut app, "/xp add @s 7");
        assert_eq!(app.worlds.experience.level, 1);
        assert_eq!(
            text(&lines),
            "Gave 7 experience points to Player",
            "{}",
            text(&lines)
        );

        let lines = run_command(&mut app, "/xp add @s 2 levels");
        assert_eq!(app.worlds.experience.level, 3);
        assert_eq!(text(&lines), "Gave 2 experience levels to Player");

        // `set points` : la progression est `amount / needed`, refusée au-delà.
        app.worlds.experience = Default::default();
        let lines = run_command(&mut app, "/xp set @s 3 points");
        assert_eq!(text(&lines), "Set 3 experience points on Player");
        assert!((app.worlds.experience.progress - 3.0 / 7.0).abs() < 1e-6);

        let lines = run_command(&mut app, "/xp query @s points");
        assert_eq!(text(&lines), "Player has 3 experience points");
        let lines = run_command(&mut app, "/xp query @s levels");
        assert_eq!(text(&lines), "Player has 0 experience levels");

        let lines = run_command(&mut app, "/xp set @s 7 points");
        assert!(
            text(&lines).contains("Cannot set experience points above the maximum"),
            "{}",
            text(&lines)
        );

        let lines = run_command(&mut app, "/xp set @s 12 levels");
        assert_eq!(text(&lines), "Set 12 experience levels on Player");
        assert_eq!(app.worlds.experience.level, 12);
        // `set levels` ne touche ni la progression ni le total.
        assert_eq!(app.worlds.experience.total, 0);
        assert!((app.worlds.experience.progress - 3.0 / 7.0).abs() < 1e-6);
    }

    // ─────────────────────────── /enchant ──────────────────────────────────

    #[test]
    fn enchant_registre_compatibilite_et_messages() {
        let mut app = test_app();
        run_command(&mut app, "/clear");
        run_command(&mut app, "/give @s diamond_sword");
        run_command(&mut app, "/enchant @s sharpness 3");
        let meta = app.inventory.held_meta().expect("métadonnées posées");
        assert_eq!(meta.level("sharpness"), 3);

        let lines = run_command(&mut app, "/enchant @s sharpness 3");
        assert_eq!(
            text(&lines),
            "Applied enchantment Sharpness III to Player's item",
            "{}",
            text(&lines)
        );

        // Niveau au-delà du maximum du registre.
        let lines = run_command(&mut app, "/enchant @s sharpness 6");
        assert!(
            text(&lines).contains("higher than the maximum level of 5"),
            "{}",
            text(&lines)
        );

        // Exclusivité (`EnchantmentHelper.isEnchantmentCompatible`).
        let lines = run_command(&mut app, "/enchant @s smite 1");
        assert!(
            text(&lines).contains("cannot support that enchantment"),
            "{}",
            text(&lines)
        );

        // Item incompatible (catégorie de l'enchantement).
        run_command(&mut app, "/clear");
        run_command(&mut app, "/give @s stone");
        let lines = run_command(&mut app, "/enchant @s sharpness 1");
        assert!(
            text(&lines).contains("Stone cannot support that enchantment"),
            "{}",
            text(&lines)
        );

        // Main vide.
        run_command(&mut app, "/clear");
        let lines = run_command(&mut app, "/enchant @s sharpness 1");
        assert!(
            text(&lines).contains("Player is not holding any item"),
            "{}",
            text(&lines)
        );

        // Enchantement inconnu : erreur de registre au parsing.
        let lines = run_command(&mut app, "/enchant @s does_not_exist 1");
        assert!(
            text(&lines).contains("Can't find element 'minecraft:does_not_exist'"),
            "{}",
            text(&lines)
        );

        // Suggestions depuis le registre réel.
        let (_, cands) = suggestions_for_input("/enchant @s sharp");
        assert!(
            cands.contains(&"minecraft:sharpness".to_string()),
            "{cands:?}"
        );
    }

    // ─────────────────────────── /title ────────────────────────────────────

    #[test]
    fn title_times_rendu_et_clear_reset() {
        let mut app = test_app();
        app.title_display = crate::ui::hud::TitleDisplay::default();

        let lines = run_command(&mut app, "/title @s times 5 10 15");
        assert_eq!(text(&lines), "Changed title display times for Player");
        assert_eq!(app.title_display.fade_in, 5);
        assert_eq!(app.title_display.stay, 10);
        assert_eq!(app.title_display.fade_out, 15);

        let lines = run_command(&mut app, "/title @s title {\"text\":\"Hello\"}");
        assert_eq!(text(&lines), "Showing new title for Player");
        assert_eq!(app.title_display.time, 30);
        let plain_title = to_plain_text(app.title_display.title.as_ref().unwrap());
        assert_eq!(plain_title, "Hello");

        // Fondu : alpha 0 au premier tick, plein après le fade in, puis sortant.
        assert_eq!(app.title_display.alpha(0.0), 0);
        assert_eq!(app.title_display.alpha(5.0), 255);
        app.title_display.time = 10;
        assert_eq!(app.title_display.alpha(0.0), 170);
        app.title_display.time = 1;
        assert_eq!(app.title_display.alpha(0.0), 17);
        assert_eq!(app.title_display.alpha(1.0), 0);

        let lines = run_command(&mut app, "/title @s subtitle {\"text\":\"Sub\"}");
        assert_eq!(text(&lines), "Showing new subtitle for Player");
        assert_eq!(
            to_plain_text(app.title_display.subtitle.as_ref().unwrap()),
            "Sub"
        );

        let lines = run_command(&mut app, "/title @s actionbar {\"text\":\"Bar\"}");
        assert_eq!(text(&lines), "Showing new actionbar title for Player");
        assert_eq!(app.title_display.actionbar_time, 60);
        app.title_display.tick();
        assert_eq!(app.title_display.actionbar_time, 59);

        // `clear` efface titre + sous-titre sans toucher aux durées.
        let lines = run_command(&mut app, "/title @s clear");
        assert_eq!(text(&lines), "Cleared titles for Player");
        assert!(app.title_display.title.is_none());
        assert!(app.title_display.subtitle.is_none());
        assert_eq!(app.title_display.time, 0);
        assert_eq!(app.title_display.fade_in, 5);

        // `reset` restaure 10 / 70 / 20.
        let lines = run_command(&mut app, "/title @s reset");
        assert_eq!(text(&lines), "Reset title options for Player");
        assert_eq!(app.title_display.fade_in, 10);
        assert_eq!(app.title_display.stay, 70);
        assert_eq!(app.title_display.fade_out, 20);

        // Composant invalide : message Vanilla.
        let lines = run_command(&mut app, "/title @s title notjson");
        assert!(
            text(&lines).contains("Invalid chat component:"),
            "{}",
            text(&lines)
        );
    }

    // ─────────────────────────── /playsound ────────────────────────────────

    #[test]
    fn playsound_parsing_portee_et_messages() {
        let mut app = test_app();
        app.audio = None; // pas de périphérique : la commande reste valide

        let lines = run_command(
            &mut app,
            "/playsound minecraft:entity.player.levelup player @s",
        );
        assert_eq!(
            text(&lines),
            "Played sound minecraft:entity.player.levelup to Player",
            "{}",
            text(&lines)
        );

        // Hors de portée (portée 16 blocs) sans minVolume : erreur Vanilla.
        let lines = run_command(
            &mut app,
            "/playsound minecraft:entity.player.levelup player @s 1000 100 1000",
        );
        assert_eq!(text(&lines), "The sound is too far away to be heard");

        // minVolume > 0 : le son est ramené près du joueur, succès.
        let lines = run_command(
            &mut app,
            "/playsound minecraft:entity.player.levelup player @s 1000 100 1000 1 1 0.5",
        );
        assert_eq!(
            text(&lines),
            "Played sound minecraft:entity.player.levelup to Player"
        );

        // Bornes Vanilla : pitch ∈ [0, 2].
        let lines = run_command(
            &mut app,
            "/playsound minecraft:entity.player.levelup player @s ~ ~ ~ 1 3",
        );
        assert!(
            text(&lines).contains("Double must not be more than 2, found 3"),
            "{}",
            text(&lines)
        );

        // Suggestions : registre `sounds.json` réel.
        let (_, cands) = suggestions_for_input("/playsound ");
        assert!(
            cands.contains(&"minecraft:entity.player.levelup".to_string()),
            "{cands:?}"
        );
        let (_, cands) = suggestions_for_input("/playsound minecraft:entity.player.");
        assert!(
            cands.contains(&"minecraft:entity.player.levelup".to_string()),
            "{cands:?}"
        );
        let (_, cands) = suggestions_for_input("/playsound minecraft:entity.player.levelup ");
        assert!(
            cands.contains(&"player".to_string()),
            "catégories attendues : {cands:?}"
        );
    }

    // ── /execute ─────────────────────────────────────────────────────────────

    #[test]
    fn execute_positioned_et_run() {
        let mut app = test_app();
        let lines = run_command(
            &mut app,
            "/execute positioned 0 0 0 run setblock ~ ~ ~ stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let world = app.world.lock().unwrap();
        assert_eq!(world.get_block_world(0, 0, 0), stone);
    }

    #[test]
    fn execute_positioned_as_et_rotated_as() {
        let mut app = test_app();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        // `positioned as <targets>` : `withPosition(entity.position())`,
        // même avec un `positioned` antérieur (le fork l'écrase).
        {
            let mut world = app.world.lock().unwrap();
            world.set_state_world(4, 200, 8, 0);
            world.set_state_world(9, 200, 8, 0);
            world.set_state_world(8, 200, 9, 0);
        }
        app.player.as_mut().unwrap().position = Point3::new(4.5, 200.0, 8.5);
        let lines = run_command(
            &mut app,
            "/execute positioned 0 0 0 positioned as @s run setblock ~ ~ ~ stone",
        );
        assert!(text(&lines).contains("Changed the block"), "{}", text(&lines));
        assert_eq!(app.world.lock().unwrap().get_block_world(4, 200, 8), stone);
        assert_ne!(app.world.lock().unwrap().get_block_world(0, 0, 0), stone);

        // `rotated as <targets>` : `withRotation(entity.getRotationVector())`,
        // même avec une rotation forcée avant. Yaw joueur 0 → `^ ^ ^1` = +X.
        {
            let p = app.player.as_mut().unwrap();
            p.position = Point3::new(8.5, 200.0, 8.5);
            p.camera.yaw = 0.0;
            p.camera.pitch = 0.0;
        }
        let lines = run_command(
            &mut app,
            "/execute rotated 90 0 rotated as @s positioned ^ ^ ^1 run setblock ~ ~ ~ stone",
        );
        assert!(text(&lines).contains("Changed the block"), "{}", text(&lines));
        assert_eq!(app.world.lock().unwrap().get_block_world(9, 200, 8), stone);
        assert_ne!(app.world.lock().unwrap().get_block_world(8, 200, 9), stone);

        // `@e` = joueur + vache : `positioned as` est un fork Brigadier, une
        // source par entité (chacune à sa propre position).
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(1.5, 200.0, 1.5),
            &mut app.rng,
        ));
        let lines = run_command(
            &mut app,
            "/execute positioned as @e run setblock ~ ~ ~ stone",
        );
        assert_eq!(
            text(&lines).matches("Changed the block").count(),
            2,
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(8, 200, 8), stone);
        assert_eq!(app.world.lock().unwrap().get_block_world(1, 200, 1), stone);
        // Sélection vide : fork vide, silence.
        let lines = run_command(
            &mut app,
            "/execute rotated as NoSuchPlayer run setblock 1 200 1 stone",
        );
        assert_eq!(text(&lines), "");
    }

    /// `/execute` : `fork` multi-entités (Brigadier `RedirectModifier` en
    /// liste) pour `as`/`at`/`on passengers` et somme des résultats ; une
    /// condition `if`/`unless` filtre chaque source indépendamment.
    #[test]
    fn execute_fork_multi_entites_et_passagers() {
        use crate::world::vehicle::{Boat, BoatKind};
        let mut app = test_app();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let gold = crate::minecraft_data::id_by_name("gold_block").unwrap();
        {
            let mut world = app.world.lock().unwrap();
            for (x, z) in [(2, 2), (6, 6), (8, 8)] {
                world.set_state_world(x, 100, z, 0);
            }
        }
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(2.5, 100.0, 2.5),
            &mut app.rng,
        ));
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(6.5, 100.0, 6.5),
            &mut app.rng,
        ));

        // `as <plusieurs> at @s` : une exécution par entité, au bon endroit.
        let lines = run_command(
            &mut app,
            "/execute as @e[type=zombie] at @s run setblock ~ ~ ~ stone",
        );
        assert_eq!(
            text(&lines).matches("Changed the block").count(),
            2,
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(2, 100, 2), stone);
        assert_eq!(app.world.lock().unwrap().get_block_world(6, 100, 6), stone);

        // La condition est évaluée source par source : seul le zombie de
        // (6,100,6) voit `stone` sous ses pieds.
        {
            let mut world = app.world.lock().unwrap();
            world.set_block_world(2, 100, 2, gold);
        }
        let lines = run_command(
            &mut app,
            "/execute as @e[type=zombie] at @s if block ~ ~ ~ stone run setblock ~ ~ ~ gold_block",
        );
        assert_eq!(
            text(&lines).matches("Changed the block").count(),
            1,
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(6, 100, 6), gold);
        assert_eq!(app.world.lock().unwrap().get_block_world(2, 100, 2), gold);

        // Un `summon` par source : deux cochons créés et résultats cumulés
        // (`summon` renvoie 1 par source, Brigadier additionne les forks).
        let (count, _) = run_command_outcome(
            &mut app,
            "/execute as @e[type=zombie] run summon pig ~ ~ ~",
        );
        assert_eq!(count, 2);
        assert_eq!(
            app.mobs
                .iter()
                .filter(|m| m.kind == MobKind::Pig)
                .count(),
            2
        );

        // `on passengers` multi : sièges 0 (joueur) et 1 (mob d'index 0).
        let mut boat = Boat::new(BoatKind::Oak, Vector3::new(5.5, 100.0, 5.5));
        assert!(boat.add_passenger(0));
        assert!(boat.add_passenger(1));
        app.worlds.boats.push(boat);
        {
            let mut world = app.world.lock().unwrap();
            world.set_state_world(8, 100, 8, 0);
            world.set_state_world(2, 100, 2, 0);
        }
        let lines = run_command(
            &mut app,
            "/execute as @e[type=boat] on passengers at @s run setblock ~ ~ ~ stone",
        );
        assert_eq!(
            text(&lines).matches("Changed the block").count(),
            2,
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(8, 100, 8), stone);
        assert_eq!(app.world.lock().unwrap().get_block_world(2, 100, 2), stone);
    }

    #[test]
    fn execute_if_unless_block_et_entity() {
        let mut app = test_app();
        run_command(&mut app, "/setblock 0 0 0 stone");

        let lines = run_command(&mut app, "/execute if block 0 0 0 stone");
        assert_eq!(text(&lines), "Test passed");

        let lines = run_command(&mut app, "/execute if block 0 0 0 dirt");
        assert_eq!(text(&lines), "Test failed");

        let lines = run_command(&mut app, "/execute unless block 0 0 0 dirt");
        assert_eq!(text(&lines), "Test passed");

        // `run` avec condition fausse : silencieux et commande non exécutée.
        let lines = run_command(
            &mut app,
            "/execute if block 0 0 0 dirt run setblock 0 0 0 dirt",
        );
        assert_eq!(text(&lines), "");
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.get_block_world(0, 0, 0), stone);
        }

        let lines = run_command(&mut app, "/execute if entity @s");
        assert_eq!(text(&lines), "Test passed, count: 1");
        let lines = run_command(&mut app, "/execute unless entity @e");
        assert_eq!(text(&lines), "Test failed, count: 1");
    }

    #[test]
    fn clone_from_to_dimension() {
        let mut app = test_app();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        run_command(&mut app, "/setblock 0 150 0 stone");

        // Même dimension : la syntaxe Vanilla complète s'exécute.
        // (`from <sourceDimension>` vient avant `<begin>`, `to <targetDimension>`
        // après `<end>`.)
        let lines = run_command(
            &mut app,
            "/clone from minecraft:overworld 0 150 0 0 150 0 2 150 0",
        );
        assert_eq!(text(&lines), "Successfully cloned 1 block(s)");
        assert_eq!(app.world.lock().unwrap().get_block_world(2, 150, 0), stone);

        let lines = run_command(
            &mut app,
            "/clone 0 150 0 0 150 0 to minecraft:overworld 3 150 0",
        );
        assert_eq!(text(&lines), "Successfully cloned 1 block(s)");
        assert_eq!(app.world.lock().unwrap().get_block_world(3, 150, 0), stone);

        let lines = run_command(
            &mut app,
            "/clone from minecraft:overworld 0 150 0 0 150 0 to minecraft:overworld 4 150 0 replace force",
        );
        assert_eq!(text(&lines), "Successfully cloned 1 block(s)");
        assert_eq!(app.world.lock().unwrap().get_block_world(4, 150, 0), stone);

        // Dimension non chargée : échec explicite (un seul `World` en mémoire).
        let lines = run_command(
            &mut app,
            "/clone from minecraft:the_nether 0 150 0 0 150 0 5 150 0",
        );
        assert_eq!(
            text(&lines),
            "Cannot clone from dimension 'minecraft:the_nether': only 'minecraft:overworld' is loaded"
        );
        let lines = run_command(
            &mut app,
            "/clone 0 150 0 0 150 0 to minecraft:the_nether 5 150 0",
        );
        assert_eq!(
            text(&lines),
            "Cannot clone to dimension 'minecraft:the_nether': only 'minecraft:overworld' is loaded"
        );
        let lines = run_command(
            &mut app,
            "/clone from minecraft:nowhere 0 150 0 0 150 0 5 150 0",
        );
        assert_eq!(
            text(&lines),
            "Cannot clone from dimension 'minecraft:nowhere': only 'minecraft:overworld' is loaded"
        );
        assert_ne!(app.world.lock().unwrap().get_block_world(5, 150, 0), stone);
    }

    #[test]
    fn execute_if_blocks() {
        let mut app = test_app();
        run_command(&mut app, "/setblock 0 0 0 stone");
        run_command(&mut app, "/setblock 1 0 0 stone");
        let lines = run_command(
            &mut app,
            "/execute if blocks 0 0 0 0 0 0 1 0 0 all",
        );
        assert_eq!(text(&lines), "Test passed, count: 1");

        run_command(&mut app, "/setblock 1 0 0 dirt");
        let lines = run_command(
            &mut app,
            "/execute if blocks 0 0 0 0 0 0 1 0 0 all",
        );
        assert_eq!(text(&lines), "Test failed");

        // Block entities : `BlockEntity.saveWithoutMetadata()` comparé (même
        // type + même compound sans id/x/y/z).
        run_command(
            &mut app,
            "/setblock 0 150 0 chest{Items:[{Slot:0b,id:\"minecraft:stone\",Count:2b}]}",
        );
        run_command(
            &mut app,
            "/setblock 1 150 0 chest{Items:[{Slot:0b,id:\"minecraft:stone\",Count:2b}]}",
        );
        let lines = run_command(
            &mut app,
            "/execute if blocks 0 150 0 0 150 0 1 150 0 all",
        );
        assert_eq!(text(&lines), "Test passed, count: 1");
        run_command(
            &mut app,
            "/setblock 1 150 0 chest{Items:[{Slot:0b,id:\"minecraft:dirt\",Count:1b}]}",
        );
        let lines = run_command(
            &mut app,
            "/execute if blocks 0 150 0 0 150 0 1 150 0 all",
        );
        assert_eq!(text(&lines), "Test failed");
        // Cible sans block entity alors que la source en a un : faux.
        run_command(&mut app, "/setblock 2 150 0 chest");
        let lines = run_command(
            &mut app,
            "/execute if blocks 0 150 0 0 150 0 2 150 0 all",
        );
        assert_eq!(text(&lines), "Test failed");
    }

    #[test]
    fn execute_score_et_store() {
        let mut app = test_app();
        run_command(&mut app, "/scoreboard objectives add obj dummy");
        run_command(&mut app, "/scoreboard objectives add other dummy");
        run_command(&mut app, "/scoreboard players set @s other 0");
        let lines = run_command(
            &mut app,
            "/execute store result score @s obj run setblock 0 0 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        let lines = run_command(&mut app, "/execute if score @s obj matches 1");
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(&mut app, "/execute if score @s obj > @s other");
        assert_eq!(text(&lines), "Test passed");
        let lines = run_command(&mut app, "/execute if score @s inconnu matches 1");
        assert_eq!(text(&lines), "Unknown scoreboard objective 'inconnu'");

        // `store success` : 1 si la commande ne lève pas d'erreur.
        run_command(&mut app, "/scoreboard players set @s obj 7");
        run_command(
            &mut app,
            "/execute store success score @s obj run setblock 1 0 0 stone",
        );
        let lines = run_command(&mut app, "/execute if score @s obj matches 1");
        assert_eq!(text(&lines), "Test passed");
    }

    #[test]
    fn execute_rotated_facing_align_anchored_parse() {
        let mut app = test_app();
        // Une position différente par modificateur : `/setblock` échoue quand
        // l'état est déjà celui demandé (`BlockInput.place`).
        for (i, modifier) in [
            "rotated 0 0 positioned 0 0 0",
            "facing 0 0 0 positioned 0 0 0",
            "facing entity @s eyes positioned 0 0 0",
            "align xyz positioned 0 0 0",
            "anchored eyes positioned 0 0 0",
            "as @s at @s",
        ]
        .into_iter()
        .enumerate()
        {
            let lines = run_command(
                &mut app,
                &format!("/execute {modifier} run setblock {i} 0 0 stone"),
            );
            assert!(
                text(&lines).contains("Changed the block"),
                "{modifier} → {}",
                text(&lines)
            );
        }
    }

    #[test]
    fn execute_positioned_over_heightmap() {
        let mut app = test_app();
        // Colonne artificielle très au-dessus du terrain généré.
        run_command(&mut app, "/setblock 0 200 0 stone");
        let lines = run_command(
            &mut app,
            "/execute positioned 0 0 0 positioned over world_surface run setblock ~ ~ ~ stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.get_block_world(0, 200, 0), stone);
            // `getHeight` = premier Y disponible au-dessus du bloc (201).
            assert_eq!(world.get_block_world(0, 201, 0), stone);
        }

        // `motion_blocking_no_leaves` ignore les feuilles : une feuille à 210
        // est franchie, le premier bloc bloquant reste 201 (stone) → 202.
        run_command(&mut app, "/setblock 0 210 0 oak_leaves");
        let lines = run_command(
            &mut app,
            "/execute positioned 0 0 0 positioned over motion_blocking_no_leaves run setblock ~ ~ ~ stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.get_block_world(0, 202, 0), stone);
        }

        // Position non chargée : erreur Vanilla avant le `run`.
        let lines = run_command(
            &mut app,
            "/execute positioned 10000 0 10000 positioned over world_surface run seed",
        );
        assert_eq!(text(&lines), "That position is not loaded");

        // Type inconnu : `argument.enum.invalid`.
        let lines = run_command(
            &mut app,
            "/execute positioned over not_a_heightmap run seed",
        );
        assert!(
            text(&lines).starts_with("Invalid value \"not_a_heightmap\""),
            "{}",
            text(&lines)
        );

        let (_, cands) = suggestions_for_input("/execute positioned over ");
        for hm in [
            "world_surface",
            "ocean_floor",
            "motion_blocking",
            "motion_blocking_no_leaves",
        ] {
            assert!(cands.contains(&hm.to_string()), "{hm} absent: {cands:?}");
        }
    }

    #[test]
    fn execute_dimension_meme_niveau_et_erreurs() {
        let mut app = test_app();
        // Syntaxe Vanilla `in <dimension>` : même niveau → no-op, exécution.
        let lines = run_command(
            &mut app,
            "/execute in minecraft:overworld run setblock 0 0 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        assert_eq!(app.world.lock().unwrap().get_block_world(0, 0, 0), stone);

        // Alias demandé `positioned in` (même opération).
        let lines = run_command(
            &mut app,
            "/execute positioned in minecraft:overworld run setblock 1 0 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(1, 0, 0), stone);

        // Un autre niveau n'est pas charge : échec explicite, pas d'exécution.
        let lines = run_command(
            &mut app,
            "/execute in minecraft:the_nether run setblock 2 0 0 stone",
        );
        assert_eq!(
            text(&lines),
            "Cannot execute in dimension 'minecraft:the_nether': only 'minecraft:overworld' is loaded"
        );
        assert_ne!(app.world.lock().unwrap().get_block_world(2, 0, 0), stone);

        // Identifiant de dimension valide mais non chargé : même échec
        // explicite (le moteur n'a pas de registre multi-niveaux en mémoire).
        let lines = run_command(
            &mut app,
            "/execute in minecraft:nowhere run setblock 3 0 0 stone",
        );
        assert_eq!(
            text(&lines),
            "Cannot execute in dimension 'minecraft:nowhere': only 'minecraft:overworld' is loaded"
        );
        assert_ne!(app.world.lock().unwrap().get_block_world(3, 0, 0), stone);

        // Identifiant syntaxiquement invalide : erreur de parse Vanilla.
        let lines = run_command(
            &mut app,
            "/execute in Minecraft:Bad run setblock 3 0 0 stone",
        );
        assert!(text(&lines).contains("Invalid ID"), "{}", text(&lines));

        // Suggestions : les trois clés Vanilla.
        let (_, cands) = suggestions_for_input("/execute in ");
        for dim in [
            "minecraft:overworld",
            "minecraft:the_nether",
            "minecraft:the_end",
        ] {
            assert!(cands.contains(&dim.to_string()), "{dim} absent: {cands:?}");
        }
        let (_, cands) = suggestions_for_input("/execute positioned in ");
        assert!(
            cands.contains(&"minecraft:the_end".to_string()),
            "{cands:?}"
        );

        // La dimension active n'est pas codée en dur : dans le Nether,
        // `the_nether` est un no-op et `overworld` est refusé.
        {
            let mut world = app.world.lock().unwrap();
            world.dimension = crate::world::gen::dimension::Dimension::Nether;
            world.dimension_key = crate::world::dimension_key::DimensionKey::NETHER;
        }
        let lines = run_command(
            &mut app,
            "/execute in minecraft:the_nether run setblock 4 0 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        let lines = run_command(
            &mut app,
            "/execute in minecraft:overworld run setblock 5 0 0 stone",
        );
        assert_eq!(
            text(&lines),
            "Cannot execute in dimension 'minecraft:overworld': only 'minecraft:the_nether' is loaded"
        );
    }

    #[test]
    fn execute_on_vehicle_relations() {
        use crate::world::vehicle::{Boat, BoatKind, VehicleRef};

        let mut app = test_app();
        app.worlds
            .boats
            .push(Boat::new(BoatKind::Oak, Vector3::new(1.5, 100.0, 8.5)));
        app.player.as_mut().unwrap().riding = Some(VehicleRef::Boat(0));
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();

        // `on` ne change ni position ni rotation (`withEntity`) : la source
        // reste à la position du joueur (8.5, 100, 8.5).
        let lines = run_command(&mut app, "/execute on vehicle run setblock ~ ~ ~ stone");
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(8, 100, 8), stone);

        // `at @s` depuis le véhicule : position du bateau (1.5, 100, 8.5).
        let lines = run_command(&mut app, "/execute on vehicle at @s run setblock ~ ~ ~ stone");
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(1, 100, 8), stone);

        // `@s` sous `on vehicle` n'est pas le joueur : pas de faux tp.
        let before = app.player.as_ref().unwrap().position;
        let lines = run_command(&mut app, "/execute on vehicle run tp @s 1 2 3");
        assert_eq!(text(&lines), "No player was found");
        assert_eq!(app.player.as_ref().unwrap().position, before);

        // Relations absentes : fork vide, aucune exécution (Vanilla).
        for relation in ["attacker", "target", "leasher", "origin", "passengers"] {
            let lines = run_command(
                &mut app,
                &format!("/execute on {relation} run setblock 4 0 0 stone"),
            );
            assert_eq!(text(&lines), "", "{relation} devrait être vide");
            assert_ne!(app.world.lock().unwrap().get_block_world(4, 0, 0), stone);
        }

        // Passager (id `0` = joueur) : `passengers` et `controller` le rendent.
        app.worlds.boats[0].add_passenger(0);
        let lines = run_command(
            &mut app,
            "/execute on vehicle on passengers run setblock 5 0 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        let lines = run_command(
            &mut app,
            "/execute on vehicle on controller run setblock 6 0 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );

        // Cheval monté et attaché au joueur : `leasher` rend le joueur.
        let mut rng = 1u32;
        app.mobs.push(crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Horse,
            Vector3::new(2.5, 100.0, 8.5),
            &mut rng,
        ));
        app.player.as_mut().unwrap().riding = Some(VehicleRef::Horse(0));
        app.mobs[0].set_leashed_to(crate::entity::leash::LeashHolder::Player { uuid: None });
        let lines = run_command(
            &mut app,
            "/execute on vehicle on leasher run setblock 8 0 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );

        // Sans véhicule, `on vehicle` est vide.
        app.player.as_mut().unwrap().riding = None;
        let lines = run_command(&mut app, "/execute on vehicle run setblock 7 0 0 stone");
        assert_eq!(text(&lines), "");
        assert_ne!(app.world.lock().unwrap().get_block_world(7, 0, 0), stone);
    }

    #[test]
    fn execute_on_mob_target_et_attacker() {
        use crate::entity::ai::EntityId;
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;

        let mut app = test_app();
        let mut rng = 7u32;
        let zombie = Mob::new(
            MobKind::Zombie,
            Vector3::new(3.5, 100.0, 8.5),
            &mut rng,
        );
        let skeleton = Mob::new(
            MobKind::Skeleton,
            Vector3::new(5.5, 100.0, 8.5),
            &mut rng,
        );
        let skeleton_uid = skeleton.uid;
        app.mobs.push(zombie);
        app.mobs.push(skeleton);
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();

        // `Mob.getTarget()` : `target` devient la source `@s` (squelette).
        app.mobs[0].ai.target = Some(EntityId::mob(skeleton_uid));
        let lines = run_command(
            &mut app,
            "/execute as @e[type=zombie] on target at @s run setblock ~ ~ ~ stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        assert_eq!(app.world.lock().unwrap().get_block_world(5, 100, 8), stone);

        // Cible absente (mob mort/retiré) : fork vide, aucune exécution.
        app.mobs[0].ai.target = None;
        let lines = run_command(
            &mut app,
            "/execute as @e[type=zombie] on target run setblock 6 100 8 stone",
        );
        assert_eq!(text(&lines), "");
        assert_ne!(app.world.lock().unwrap().get_block_world(6, 100, 8), stone);

        // `getLastAttacker()` = `getLastHurtByMob()` : joueur local.
        app.mobs[0].ai.last_hurt_by_mob = Some(EntityId::PLAYER);
        let lines = run_command(
            &mut app,
            "/execute as @e[type=zombie] on attacker run item replace entity @s hotbar.0 with stick",
        );
        assert!(
            text(&lines).contains("on Player"),
            "{}",
            text(&lines)
        );
        let stick = crate::minecraft_data::item_id_by_name("stick").unwrap() as u16;
        assert_eq!(app.inventory.slots[0].id, stick);

        // Attaquant mob : la source devient le squelette.
        app.mobs[0].ai.last_hurt_by_mob = Some(EntityId::mob(skeleton_uid));
        let lines = run_command(
            &mut app,
            "/execute as @e[type=zombie] on attacker run item replace entity @s weapon.mainhand with dirt",
        );
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        assert_eq!(app.mobs[1].equipment.main_hand.stack.id, dirt);

        // Identifiant d'attaquant obsolète (mob disparu) : relation absente.
        app.mobs[0].ai.last_hurt_by_mob = Some(EntityId::mob(999_999));
        let lines = run_command(
            &mut app,
            "/execute as @e[type=zombie] on attacker run seed",
        );
        assert_eq!(text(&lines), "");
    }

    #[test]
    fn execute_suggestions_et_erreurs() {
        let (_, cands) = suggestions_for_input("/execute ");
        for sub in ["as", "at", "positioned", "rotated", "facing", "align", "anchored", "in", "on", "if", "unless", "store", "run"] {
            assert!(cands.contains(&sub.to_string()), "{sub} absent: {cands:?}");
        }
        let (_, cands) = suggestions_for_input("/execute align ");
        assert!(cands.contains(&"xyz".to_string()), "{cands:?}");
        let (_, cands) = suggestions_for_input("/execute anchored ");
        assert!(cands.contains(&"eyes".to_string()), "{cands:?}");
        // `if`/`unless` : toutes les conditions portées.
        let (_, cands) = suggestions_for_input("/execute if ");
        for sub in [
            "block",
            "blocks",
            "entity",
            "score",
            "data",
            "biome",
            "loaded",
            "dimension",
        ] {
            assert!(cands.contains(&sub.to_string()), "{sub} absent: {cands:?}");
        }
        // `store` : score et les cibles NBT.
        let (_, cands) = suggestions_for_input("/execute store result ");
        for sub in ["score", "block", "entity", "storage"] {
            assert!(cands.contains(&sub.to_string()), "{sub} absent: {cands:?}");
        }

        let mut app = test_app();
        let lines = run_command(&mut app, "/execute align w positioned 0 0 0 run seed");
        assert!(
            text(&lines).contains("Invalid swizzle, expected combination of 'x', 'y' and 'z'"),
            "{}",
            text(&lines)
        );
        let lines = run_command(&mut app, "/execute anchored head run seed");
        assert!(
            text(&lines).contains("Invalid entity anchor position head"),
            "{}",
            text(&lines)
        );
    }

    // ── /tag ─────────────────────────────────────────────────────────────────

    #[test]
    fn tag_add_remove_list() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/tag @s add foo");
        assert_eq!(text(&lines), "Added tag 'foo' to Player");
        let lines = run_command(&mut app, "/tag @s add foo");
        assert_eq!(
            text(&lines),
            "Target either already has the tag or has too many tags"
        );
        let lines = run_command(&mut app, "/tag @s list");
        assert_eq!(text(&lines), "Player has 1 tags: foo");
        let lines = run_command(&mut app, "/tag @s remove foo");
        assert_eq!(text(&lines), "Removed tag 'foo' from Player");
        let lines = run_command(&mut app, "/tag @s remove foo");
        assert_eq!(text(&lines), "Target does not have this tag");
        let lines = run_command(&mut app, "/tag @s list");
        assert_eq!(text(&lines), "Player has no tags");
    }

    #[test]
    fn tag_suggestions_et_cible_inconnue() {
        let (_, cands) = suggestions_for_input("/tag @s ");
        for sub in ["add", "remove", "list"] {
            assert!(cands.contains(&sub.to_string()), "{cands:?}");
        }
        let mut app = test_app();
        let lines = run_command(&mut app, "/tag @e add foo");
        assert_eq!(text(&lines), "No player was found");
        let lines = run_command(&mut app, "/tag Notch add foo");
        assert_eq!(text(&lines), "No player was found");

        // Suggestions `remove` limitées aux tags de la cible.
        run_command(&mut app, "/tag @s add alpha");
        run_command(&mut app, "/tag @s add beta");
        let (_, cands) = suggestions_for_app(&app, "/tag @s remove ");
        assert!(cands.contains(&"alpha".to_string()), "{cands:?}");
        assert!(cands.contains(&"beta".to_string()), "{cands:?}");
        let (_, cands) = suggestions_for_app(&app, "/tag @s remove al");
        assert_eq!(cands, vec!["alpha".to_string()]);
    }

    #[test]
    fn tag_plafond_1024() {
        let mut app = test_app();
        app.player_name = "TagCapTester".to_string();
        {
            let mut tags = tag_store().lock().unwrap();
            let set = tags.entry(app.player_name.clone()).or_default();
            set.clear();
            for i in 0..MAX_ENTITY_TAG_COUNT {
                set.insert(format!("t{i}"));
            }
            assert_eq!(set.len(), 1024);
        }
        let lines = run_command(&mut app, "/tag @s add one_more");
        assert_eq!(
            text(&lines),
            "Target either already has the tag or has too many tags"
        );
        // Retrait possible, puis ajout accepté (1024 → 1023 → 1024).
        assert!(run_command(&mut app, "/tag @s remove t0")
            .first()
            .is_some());
        let lines = run_command(&mut app, "/tag @s add one_more");
        assert_eq!(text(&lines), "Added tag 'one_more' to TagCapTester");
        {
            let mut tags = tag_store().lock().unwrap();
            if let Some(set) = tags.get_mut("TagCapTester") {
                set.clear();
            }
        }
    }

    // ── /particle ────────────────────────────────────────────────────────────

    #[test]
    fn particle_parse_et_registre() {
        let (_, cands) = suggestions_for_input("/particle ");
        assert!(
            cands.contains(&"minecraft:flame".to_string()),
            "{cands:?}"
        );
        assert!(
            cands.contains(&"minecraft:dust".to_string()),
            "{cands:?}"
        );
        let mut app = test_app();
        let (_, cands) = suggestions_for_app(&app, "/particle minecraft:flame ");
        assert!(cands.iter().any(|c| c.starts_with("8")), "{cands:?}");
        let lines = run_command(&mut app, "/particle minecraft:inconnu");
        assert_eq!(
            text(&lines).lines().next().unwrap_or(""),
            "Unknown particle: minecraft:inconnu"
        );

        // Sans renderer (tests), aucune particule visible (message Vanilla).
        let lines = run_command(&mut app, "/particle minecraft:flame 0 0 0 0 0 0 1");
        assert_eq!(text(&lines), "The particle was not visible for anybody");
        // Les options de `ParticleArgument` sont parsées avant l'échec de
        // visibilité (renderer absent) : le message n'est pas une erreur de
        // syntaxe.
        for cmd in [
            "/particle minecraft:block minecraft:stone 0 0 0 0 0 1",
            "/particle minecraft:block_marker minecraft:oak_stairs[facing=east] 0 0 0 0 0 1",
            "/particle minecraft:dust 1 0 0 1.5 0 0 0 0 0 1",
            "/particle minecraft:dust_color_transition 1 0 0 1 0 1 0 0 0 0 0 0 1",
            "/particle minecraft:item minecraft:apple 0 0 0 0 0 1",
            "/particle minecraft:falling_dust minecraft:sand 0 0 0 0 0 1",
        ] {
            let lines = run_command(&mut app, cmd);
            assert_eq!(
                text(&lines),
                "The particle was not visible for anybody",
                "{cmd}"
            );
        }
        // Option manquante ou invalide : erreur d'argument.
        let lines = run_command(&mut app, "/particle minecraft:block");
        assert!(
            text(&lines).to_lowercase().contains("invalid"),
            "{}",
            text(&lines)
        );
        let lines = run_command(&mut app, "/particle minecraft:item minecraft:inconnu");
        assert!(text(&lines).to_lowercase().contains("unknown"), "{}", text(&lines));
    }

    /// `/particle` : les types sans option du registre 1.20.1 portés par
    /// `ParticleKind` sont tous résolus vers leur variante exacte (et non un
    /// repli), tandis que `reverse_portal` n'est plus confondu avec `portal`
    /// ni `dripping_water` avec `dripping_dripstone_water`.
    #[test]
    fn particle_kind_couvre_les_types_portes_et_distingue_les_variantes() {
        use crate::render::particles::ParticleKind as K;
        let cases: &[(&str, K)] = &[
            ("spit", K::Spit),
            ("end_rod", K::EndRod),
            ("fishing", K::Fishing),
            ("sneeze", K::Sneeze),
            ("cloud", K::Cloud),
            ("composter", K::Composter),
            ("portal", K::Portal),
            ("reverse_portal", K::ReversePortal),
            ("dripping_water", K::DrippingWater),
            ("dripping_dripstone_water", K::DrippingDripstoneWater),
            ("dripping_lava", K::DrippingLava),
            ("dripping_dripstone_lava", K::DrippingDripstoneLava),
            ("falling_water", K::FallingWater),
            ("falling_lava", K::FallingLava),
            ("falling_dripstone_water", K::FallingDripstoneWater),
            ("falling_dripstone_lava", K::FallingDripstoneLava),
            ("falling_honey", K::FallingHoney),
            ("falling_obsidian_tear", K::FallingObsidianTear),
            ("landing_lava", K::LandingLava),
            ("landing_honey", K::LandingHoney),
            ("landing_obsidian_tear", K::LandingObsidianTear),
            ("bubble_column_up", K::BubbleColumnUp),
            ("current_down", K::CurrentDown),
            ("cherry_leaves", K::CherryLeaves),
            ("mycelium", K::Mycelium),
            ("egg_crack", K::EggCrack),
            ("sonic_boom", K::SonicBoom),
            ("sculk_charge_pop", K::SculkChargePop),
            ("spore_blossom_air", K::SporeBlossomAir),
            ("falling_spore_blossom", K::FallingSporeBlossom),
            ("dripping_honey", K::DrippingHoney),
            ("dripping_obsidian_tear", K::DrippingObsidianTear),
            ("poof", K::Poof),
            ("enchanted_hit", K::EnchantedHit),
            ("nautilus", K::Nautilus),
            ("instant_effect", K::InstantEffect),
            ("bubble_pop", K::BubblePop),
            ("underwater", K::Underwater),
            ("crimson_spore", K::CrimsonSpore),
            ("warped_spore", K::WarpedSpore),
            ("white_ash", K::WhiteAsh),
            ("falling_nectar", K::FallingNectar),
            ("glow_squid_ink", K::GlowSquidInk),
            ("scrape", K::Scrape),
            ("dolphin", K::Dolphin),
            ("flash", K::FireworkFlash),
            ("witch", K::Witch),
        ];
        for (name, expected) in cases {
            assert_eq!(
                particle_kind(name),
                Some(*expected),
                "particule /particle {name}"
            );
            assert_eq!(
                particle_kind(&format!("minecraft:{name}")),
                Some(*expected),
                "namespace {name}"
            );
        }
        // Tous les noms résolus existent dans le registre de `ParticleArgument`.
        assert!(super::super::types::particle("minecraft:spit").is_some());
        assert!(super::super::types::particle("minecraft:reverse_portal").is_some());
        assert!(super::super::types::particle("minecraft:cloud").is_some());
    }

    /// `/data entity` sur un mob vivant : lecture du NBT `saveWithoutId`
    /// (mob ajouté par `/summon`), `if data`, `merge`/`modify`/`remove`
    /// (`EntityDataAccessor.setData`), refus du joueur conservé.
    #[test]
    fn data_entity_mob_get_merge_modify_remove_et_joueur_refuse() {
        let mut app = test_app();
        let lines = run_command(
            &mut app,
            "/summon minecraft:zombie 10 100 8.5 {CustomName:'{\"text\":\"Zed\"}',Health:12.0f}",
        );
        assert!(text(&lines).contains("Summoned new Zombie"), "{}", text(&lines));
        assert_eq!(app.mobs.len(), 1);

        // Lecture complète : toutes les clés communes d'`Entity.saveWithoutId`.
        let lines = run_command(&mut app, "/data get entity @e[type=zombie,limit=1]");
        let out = text(&lines);
        assert!(
            out.contains("Zed has the following entity data:")
                && out.contains("id: \"minecraft:zombie\"")
                && out.contains("Health: 12.0f")
                && out.contains("Pos: [10.5d, 36.0d, 8.5d]")
                && out.contains("Fire: 0s")
                && out.contains("Air: 300s")
                && out.contains("Invulnerable: 0b")
                && out.contains("UUID: [I;"),
            "{out}"
        );

        let lines = run_command(&mut app, "/data get entity @e[type=zombie,limit=1] Health");
        assert_eq!(
            text(&lines),
            "Zed has the following entity data: 12.0f"
        );
        let lines = run_command(&mut app, "/execute if data entity @e[type=zombie,limit=1] Health");
        assert_eq!(text(&lines), "Test passed, count: 1");
        let lines = run_command(&mut app, "/execute if data entity @e[type=zombie,limit=1] Absent");
        assert_eq!(text(&lines), "Test failed");

        // `merge` : nom, NoAI, santé, position Vanilla (Y 36 -> moteur 100).
        let lines = run_command(
            &mut app,
            "/data merge entity @e[type=zombie,limit=1] {NoAI:1b,Health:7.5f,CustomName:'{\"text\":\"Bob\"}'}",
        );
        assert_eq!(text(&lines), "Modified entity data of Bob");
        assert_eq!(app.mobs[0].custom_name.as_deref(), Some("Bob"));
        assert!(app.mobs[0].no_ai);
        assert_eq!(app.mobs[0].health, 7.5);
        assert_eq!(app.mobs[0].position.y, 100.0);

        // `modify` : chemin imbriqué (Pos[1]) et valeur numérique.
        let lines = run_command(
            &mut app,
            "/data modify entity @e[type=zombie,limit=1] Pos[1] set value 50.0d",
        );
        assert_eq!(text(&lines), "Modified entity data of Bob");
        assert_eq!(app.mobs[0].position.y, 114.0);
        assert_eq!(app.mobs[0].prev_position.y, 114.0);

        // `modify` depuis une source storage et `remove`.
        run_command(&mut app, "/data merge storage test:src {NoAI:0b}");
        let lines = run_command(
            &mut app,
            "/data modify entity @e[type=zombie,limit=1] NoAI set from storage test:src NoAI",
        );
        assert_eq!(text(&lines), "Modified entity data of Bob");
        assert!(!app.mobs[0].no_ai);
        let lines = run_command(
            &mut app,
            "/data remove entity @e[type=zombie,limit=1] CustomName",
        );
        assert_eq!(text(&lines), "Modified entity data of Zombie");
        assert!(app.mobs[0].custom_name.is_none());

        // Le joueur reste en lecture seule (`EntityDataAccessor.setData`).
        let lines = run_command(&mut app, "/data merge entity @s {Health:1.0f}");
        assert_eq!(text(&lines), "Unable to modify player data");
        let lines = run_command(&mut app, "/data modify entity @s Health set value 1.0f");
        assert_eq!(text(&lines), "Unable to modify player data");

        // Sélecteur multiple : `EntityArgument.getEntity` exige une entité.
        run_command(&mut app, "/summon minecraft:zombie 12 100 8.5");
        let lines = run_command(&mut app, "/data get entity @e[type=zombie]");
        assert!(
            text(&lines).contains("Only one entity is allowed"),
            "{}",
            text(&lines)
        );

        // `/tellraw` `nbt` `entity` lit désormais le NBT d'un mob.
        let lines = run_command(
            &mut app,
            "/data merge entity @e[type=zombie,limit=1] {CustomName:'{\"text\":\"Bob\"}'}",
        );
        assert_eq!(text(&lines), "Modified entity data of Bob");
        let lines = run_command(
            &mut app,
            "/tellraw @s {\"nbt\":\"CustomName\",\"entity\":\"@e[type=zombie,limit=1]\"}",
        );
        assert!(text(&lines).contains("Bob"), "{:?}", text(&lines));
    }

    // ── /data ────────────────────────────────────────────────────────────────

    #[test]
    fn data_get_entity_et_storage() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/data get entity @s");
        let out = text(&lines);
        assert!(
            out.contains("Player has the following entity data:")
                && out.contains("id: \"minecraft:player\"")
                && out.contains("Health:")
                && out.contains("Pos: [8.5d, 100.0d, 8.5d]"),
            "{out}"
        );

        let lines = run_command(&mut app, "/data get entity @s Pos[0]");
        assert_eq!(
            text(&lines),
            "Player has the following entity data: 8.5d"
        );

        let lines = run_command(&mut app, "/data get entity @s Pos[0] 2");
        assert_eq!(
            text(&lines),
            "Pos[0] on Player after scale factor of 2.00 is 17"
        );

        let lines = run_command(&mut app, "/data get entity @s Pos[9]");
        assert_eq!(text(&lines), "Can't get Pos[9]; tag doesn't exist");

        let lines = run_command(&mut app, "/data get storage test:foo");
        assert_eq!(
            text(&lines),
            "Storage test:foo has the following contents: {}"
        );

        // Bloc sans block entity : erreur Vanilla (`BlockDataAccessor`).
        let lines = run_command(&mut app, "/data get block 0 0 0");
        assert_eq!(
            text(&lines),
            "The target block is not a block entity"
        );

        // `if data` lit le NBT réel du joueur (condition numérique : le
        // décompte des valeurs appariées est rapporté).
        let lines = run_command(&mut app, "/execute if data entity @s Pos");
        assert_eq!(text(&lines), "Test passed, count: 1");
        let lines = run_command(&mut app, "/execute if data entity @s Absent");
        assert_eq!(text(&lines), "Test failed");
    }

    /// `/data get block` et `/execute if data block` lisent le NBT complet
    /// (`saveWithFullMetadata`) des block entities : champs des blocs jigsaw
    /// et table d'enchantement, plus `Items` d'un coffre.
    #[test]
    fn data_get_block_nbt_fidele_des_block_entities() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut app = test_app();
        {
            let mut world = app.world.lock().unwrap();
            world.get_or_create_chunk(0, 0);
        }
        let jigsaw_pos = (4, 100, 4);
        let mut jigsaw = crate::world::block_entity::JigsawState::new();
        jigsaw.name = "minecraft:village/plains/town_centers".into();
        jigsaw.target = "minecraft:village/plains/houses".into();
        jigsaw.pool = "minecraft:village/plains/houses".into();
        jigsaw.final_state = "minecraft:oak_planks".into();
        jigsaw.joint = crate::world::block_entity::JigsawJoint::Aligned;
        crate::world::block_entity::store(
            jigsaw_pos,
            crate::world::block_entity::BlockEntity::Jigsaw(jigsaw),
        );
        let lines = run_command(&mut app, "/data get block 4 100 4");
        let out = text(&lines);
        assert!(out.contains("4, 100, 4 has the following block data:"), "{out}");
        assert!(
            out.contains("name: \"minecraft:village/plains/town_centers\"")
                && out.contains("target: \"minecraft:village/plains/houses\"")
                && out.contains("pool: \"minecraft:village/plains/houses\"")
                && out.contains("final_state: \"minecraft:oak_planks\"")
                && out.contains("joint: \"aligned\""),
            "{out}"
        );
        let lines = run_command(&mut app, "/execute if data block 4 100 4 joint");
        assert_eq!(text(&lines), "Test passed, count: 1");
        let lines = run_command(&mut app, "/execute if data block 4 100 4 absent");
        assert_eq!(text(&lines), "Test failed");

        let table_pos = (5, 100, 4);
        let mut table = crate::world::block_entity::EnchantingTableState::new();
        table.custom_name = Some("Table NBT".into());
        crate::world::block_entity::store(
            table_pos,
            crate::world::block_entity::BlockEntity::EnchantingTable(table),
        );
        let lines = run_command(&mut app, "/data get block 5 100 4 CustomName");
        assert!(
            text(&lines).contains("Table NBT"),
            "CustomName fidèle : {}",
            text(&lines)
        );

        let chest_pos = (6, 100, 4);
        let mut chest = crate::world::block_entity::ChestState::single();
        chest.slots[0] = crate::inventory::ItemStack::new(
            crate::world::chunk::BLOCK_STONE,
            3,
        );
        crate::world::block_entity::store(
            chest_pos,
            crate::world::block_entity::BlockEntity::Chest(chest),
        );
        let lines = run_command(&mut app, "/data get block 6 100 4 Items");
        let out = text(&lines);
        assert!(
            out.contains("Slot: 0b") && out.contains("Count: 3b") && out.contains("stone"),
            "{out}"
        );
        crate::world::block_entity::clear_registry();
    }

    /// `/data merge|modify|remove block` : blocs de commande (registre du
    /// monde avec état de bloc conservé), blocs jigsaw (champs chaînes) et
    /// conteneurs du registre global (hopper).
    #[test]
    fn data_write_block_command_block_jigsaw_et_hopper() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut app = test_app();
        // Bloc de commande à (4, 100, 4).
        let cmd_pos = (4, 100, 4);
        {
            let mut world = app.world.lock().unwrap();
            let cmd = crate::minecraft_data::id_by_name("command_block").unwrap();
            world.set_state_world(
                cmd_pos.0,
                cmd_pos.1,
                cmd_pos.2,
                crate::world::block::state_with(
                    cmd,
                    &[("facing", "east"), ("conditional", "false")],
                )
                .unwrap(),
            );
            world.command_blocks.register(
                cmd_pos,
                crate::world::command_block::CommandBlockData {
                    command: "say avant".into(),
                    ..Default::default()
                },
            );
        }
        let lines = run_command(
            &mut app,
            "/data merge block 4 100 4 {Command:\"say apres\",SuccessCount:7}",
        );
        assert_eq!(text(&lines), "Modified block data of 4, 100, 4");
        {
            let world = app.world.lock().unwrap();
            let data = world.command_blocks.get(&cmd_pos).expect("bloc de commande");
            assert_eq!(data.command, "say apres");
            assert_eq!(data.success_count, 7);
            assert_eq!(
                data.facing,
                crate::world::command_block::DIRECTION_EAST,
                "facing du blockstate conservé"
            );
            assert!(!data.conditional);
        }
        let lines = run_command(
            &mut app,
            "/data modify block 4 100 4 Command set value \"say mod\"",
        );
        assert_eq!(text(&lines), "Modified block data of 4, 100, 4");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(
                world.command_blocks.get(&cmd_pos).unwrap().command,
                "say mod"
            );
        }
        let lines = run_command(&mut app, "/data remove block 4 100 4 SuccessCount");
        assert_eq!(text(&lines), "Modified block data of 4, 100, 4");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.command_blocks.get(&cmd_pos).unwrap().success_count, 0);
        }

        // Bloc jigsaw dans le registre global.
        let jigsaw_pos = (5, 100, 4);
        {
            let mut world = app.world.lock().unwrap();
            let jigsaw = crate::minecraft_data::id_by_name("jigsaw").unwrap();
            world.set_state_world(
                jigsaw_pos.0,
                jigsaw_pos.1,
                jigsaw_pos.2,
                crate::world::block::default_state(jigsaw),
            );
        }
        crate::world::block_entity::store(
            jigsaw_pos,
            crate::world::block_entity::BlockEntity::Jigsaw(
                crate::world::block_entity::JigsawState::new(),
            ),
        );
        let lines = run_command(
            &mut app,
            "/data merge block 5 100 4 {pool:\"minecraft:village/plains/houses\",joint:\"aligned\"}",
        );
        assert_eq!(text(&lines), "Modified block data of 5, 100, 4");
        match crate::world::block_entity::get(jigsaw_pos) {
            Some(crate::world::block_entity::BlockEntity::Jigsaw(state)) => {
                assert_eq!(state.pool, "minecraft:village/plains/houses");
                assert_eq!(
                    state.joint,
                    crate::world::block_entity::JigsawJoint::Aligned
                );
                assert_eq!(state.final_state, "minecraft:air", "champ non touché");
            }
            other => panic!("jigsaw attendu, obtenu {other:?}"),
        }

        // Conteneur global : hopper (compteur `TransferCooldown`).
        let hopper_pos = (6, 100, 4);
        crate::world::block_entity::store(
            hopper_pos,
            crate::world::block_entity::BlockEntity::Hopper(
                crate::world::block_entity::HopperState::default(),
            ),
        );
        let lines = run_command(
            &mut app,
            "/data modify block 6 100 4 TransferCooldown set value 7",
        );
        assert_eq!(text(&lines), "Modified block data of 6, 100, 4");
        match crate::world::block_entity::get(hopper_pos) {
            Some(crate::world::block_entity::BlockEntity::Hopper(state)) => {
                assert_eq!(state.cooldown, 7);
            }
            other => panic!("hopper attendu, obtenu {other:?}"),
        }
        let lines = run_command(&mut app, "/data remove block 6 100 4 TransferCooldown");
        assert_eq!(text(&lines), "Modified block data of 6, 100, 4");
        match crate::world::block_entity::get(hopper_pos) {
            Some(crate::world::block_entity::BlockEntity::Hopper(state)) => {
                assert_eq!(state.cooldown, 0);
            }
            other => panic!("hopper attendu, obtenu {other:?}"),
        }
        // Éditer `id` ne convertit pas le type du block entity (Vanilla
        // recharge le type existant dans `BlockEntity.load`).
        let lines = run_command(
            &mut app,
            "/data merge block 6 100 4 {id:\"minecraft:sign\",CustomData:1}",
        );
        assert_eq!(text(&lines), "Modified block data of 6, 100, 4");
        match crate::world::block_entity::get(hopper_pos) {
            Some(crate::world::block_entity::BlockEntity::Hopper(_)) => {}
            other => panic!("hopper conservé attendu, obtenu {other:?}"),
        }
        crate::world::block_entity::clear_registry();
    }

    /// `/data get|merge|remove block` sur une ruche : NBT `Bees` + `FlowerPos`
    /// (Y Java), niveau de miel et PRNG conservés à l'écriture.
    #[test]
    fn data_beehive_block_nbt() {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        use crate::world::block_entity::beehive;
        use crate::world::gen::feature::Pos as WorldPos;
        use cgmath::Vector3;

        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut app = test_app();
        let pos = (4, 100, 4);
        let hive_id = crate::minecraft_data::id_by_name("beehive").unwrap();
        {
            let mut world = app.world.lock().unwrap();
            let st = crate::world::block::state_with(hive_id, &[("honey_level", "2")])
                .unwrap();
            world.set_state_world(pos.0, pos.1, pos.2, st);
        }
        let hive_pos = WorldPos::new(pos.0, pos.1, pos.2);
        let mut rng = 5u32;
        let mut bee = Mob::new(
            MobKind::Bee,
            Vector3::new(pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5),
            &mut rng,
        );
        bee.set_has_nectar(true);
        if let Some(b) = bee.bee.as_mut() {
            b.saved_flower_pos = Some((1, 70, 3));
        }
        assert!(beehive::add_occupant_with_preset_ticks(
            hive_pos, bee, true, 77
        ));
        let mut st = beehive::state(hive_pos).unwrap();
        st.saved_flower_pos = Some(WorldPos::new(1, 70, 3));
        st.honey_level = 2;
        let saved_rng = st.rng;
        beehive::store_state(hive_pos, st);

        let lines = run_command(&mut app, "/data get block 4 100 4");
        let out = text(&lines);
        for expected in [
            "id: \"minecraft:beehive\"",
            "Bees:",
            "TicksInHive: 77",
            "HasNectar: 1b",
            "FlowerPos: {X: 1, Y: 6, Z: 3}",
        ] {
            assert!(out.contains(expected), "{expected} absent de {out}");
        }

        let lines =
            run_command(&mut app, "/data merge block 4 100 4 {FlowerPos:{X:2,Y:9,Z:4}}");
        assert_eq!(text(&lines), "Modified block data of 4, 100, 4");
        let after = beehive::state(hive_pos).unwrap();
        assert_eq!(after.saved_flower_pos, Some(WorldPos::new(2, 9 + 64, 4)));
        assert_eq!(after.honey_level, 2, "niveau de miel conservé");
        assert_eq!(after.rng, saved_rng, "PRNG conservé");
        assert_eq!(after.occupants.len(), 1);

        let lines = run_command(&mut app, "/data remove block 4 100 4 Bees");
        assert_eq!(text(&lines), "Modified block data of 4, 100, 4");
        assert!(beehive::state(hive_pos).unwrap().occupants.is_empty());
        crate::world::block_entity::clear_registry();
    }

    /// Chemins NBT sur les tableaux (`ByteArray`/`IntArray`/`LongArray`),
    /// équivalent `CollectionTag` Java : index, négatif, `[]`, `set` avec
    /// conversion numérique, `remove`, `append`/`prepend`/`insert`.
    #[test]
    fn data_chemins_tableaux_nbt() {
        let mut app = test_app();
        let key = "test:arrays_path";
        run_command(
            &mut app,
            &format!(
                "/data merge storage {key} {{bytes:[B; 1b, 2b], ints:[I; 5, -6], longs:[L; 7L, 8L]}}"
            ),
        );
        let lines = run_command(&mut app, &format!("/data get storage {key} bytes[0]"));
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: 1b")
        );
        let lines = run_command(&mut app, &format!("/data get storage {key} ints[-1]"));
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: -6")
        );
        // `set` sur un index : accepte tout NumericTag et le convertit.
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {key} bytes[1] set value 42"),
        );
        assert_eq!(text(&lines), format!("Modified storage {key}"));
        let lines = run_command(&mut app, &format!("/data get storage {key} bytes"));
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: [B; 1b, 42b]")
        );
        // `[]` : remplace tous les éléments (compté comme le Java).
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {key} ints[] set value 3"),
        );
        assert_eq!(text(&lines), format!("Modified storage {key}"));
        let lines = run_command(&mut app, &format!("/data get storage {key} ints"));
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: [I; 3, 3]")
        );
        // `remove` par index puis `append`/`prepend`/`insert` numériques.
        let lines = run_command(&mut app, &format!("/data remove storage {key} ints[0]"));
        assert_eq!(text(&lines), format!("Modified storage {key}"));
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {key} ints append value 7L"),
        );
        assert_eq!(text(&lines), format!("Modified storage {key}"));
        let lines = run_command(&mut app, &format!("/data get storage {key} ints"));
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: [I; 3, 7]")
        );
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {key} longs insert 0 value 9"),
        );
        assert_eq!(text(&lines), format!("Modified storage {key}"));
        let lines = run_command(&mut app, &format!("/data get storage {key} longs"));
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: [L; 9L, 7L, 8L]")
        );
        // `[]` en `remove` vide le tableau et renvoie le compte.
        let lines = run_command(&mut app, &format!("/data remove storage {key} longs[]"));
        assert_eq!(text(&lines), format!("Modified storage {key}"));
        let lines = run_command(&mut app, &format!("/data get storage {key} longs"));
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: [L; ]")
        );
        // Valeur non numérique ignorée à l'insertion d'un tableau.
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {key} bytes append value {{a:1}}"),
        );
        assert_eq!(
            text(&lines),
            "Nothing changed. The specified properties already have these values"
        );
    }

    #[test]
    fn data_merge_modify_remove_storage() {
        let (_, cands) = suggestions_for_input("/data ");
        for sub in ["get", "merge", "remove", "modify"] {
            assert!(cands.contains(&sub.to_string()), "{sub} absent: {cands:?}");
        }
        let (_, cands) = suggestions_for_input("/data merge ");
        assert!(cands.contains(&"storage".to_string()), "{cands:?}");
        assert!(cands.contains(&"entity".to_string()), "{cands:?}");
        let (_, cands) = suggestions_for_input("/data modify storage test:x foo ");
        for sub in ["set", "merge", "append", "prepend", "insert"] {
            assert!(cands.contains(&sub.to_string()), "{sub} absent: {cands:?}");
        }

        let mut app = test_app();
        let lines = run_command(&mut app, "/data merge storage test:data_edit {a:1,b:\"x\"}");
        assert_eq!(text(&lines), "Modified storage test:data_edit");

        let lines = run_command(&mut app, "/data get storage test:data_edit");
        assert_eq!(
            text(&lines),
            "Storage test:data_edit has the following contents: {a: 1, b: \"x\"}"
        );

        // Fusion récursive et tableau : `Items` n'existe pas, `b` reste.
        let lines = run_command(
            &mut app,
            "/data merge storage test:data_edit {a:2, bytes:[B; 1b, 2b], ints:[I; 5, -6], longs:[L; 7L]}",
        );
        assert_eq!(text(&lines), "Modified storage test:data_edit");
        // Tableaux NBT : rendu SNBT exact + taille (`CollectionTag.size`).
        assert_eq!(
            nbt_size(&NbtTag::ByteArray(vec![1, 2])),
            Some(2),
            "taille d'un tableau NBT"
        );
        assert_eq!(nbt_size(&NbtTag::IntArray(vec![5, -6])), Some(2));
        assert_eq!(nbt_size(&NbtTag::LongArray(vec![7])), Some(1));
        let lines = run_command(&mut app, "/data get storage test:data_edit ints");
        assert_eq!(
            text(&lines),
            "Storage test:data_edit has the following contents: [I; 5, -6]"
        );
        let lines = run_command(&mut app, "/data get storage test:data_edit bytes");
        assert_eq!(
            text(&lines),
            "Storage test:data_edit has the following contents: [B; 1b, 2b]"
        );

        // `modify set value` (création d'un parent), `append`, `prepend`.
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_edit nested.value set value 3.5d",
        );
        assert_eq!(text(&lines), "Modified storage test:data_edit");
        let lines = run_command(&mut app, "/data get storage test:data_edit nested.value");
        let out = text(&lines);
        assert!(out.contains("3.5d"), "{out}");

        run_command(
            &mut app,
            "/data modify storage test:data_edit list set value [1, 2]",
        );
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_edit list append value 3",
        );
        assert_eq!(text(&lines), "Modified storage test:data_edit");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_edit list prepend value 0",
        );
        assert_eq!(text(&lines), "Modified storage test:data_edit");
        let lines = run_command(&mut app, "/data get storage test:data_edit list");
        let out = text(&lines);
        assert!(out.contains("[0, 1, 2, 3]"), "{out}");

        // `modify merge value` sur un compound cible.
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_edit cfg set value {x:1}",
        );
        assert_eq!(text(&lines), "Modified storage test:data_edit");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_edit cfg merge value {y:2}",
        );
        assert_eq!(text(&lines), "Modified storage test:data_edit");
        let lines = run_command(&mut app, "/data get storage test:data_edit cfg");
        let out = text(&lines);
        assert!(out.contains("{x: 1, y: 2}"), "{out}");

        // Aucun changement : `commands.data.merge.failed`.
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_edit cfg merge value {y:2}",
        );
        assert_eq!(
            text(&lines),
            "Nothing changed. The specified properties already have these values"
        );
        let lines = run_command(
            &mut app,
            "/data merge storage test:data_edit {a:2}",
        );
        assert_eq!(
            text(&lines),
            "Nothing changed. The specified properties already have these values"
        );

        // `remove` puis cible absente.
        let lines = run_command(&mut app, "/data remove storage test:data_edit cfg.x");
        assert_eq!(text(&lines), "Modified storage test:data_edit");
        let lines = run_command(&mut app, "/data get storage test:data_edit cfg");
        let out = text(&lines);
        assert!(out.contains("{y: 2}") && !out.contains("x:"), "{out}");
        let lines = run_command(&mut app, "/data remove storage test:data_edit cfg.x");
        assert_eq!(
            text(&lines),
            "Nothing changed. The specified properties already have these values"
        );

        // SNBT invalide.
        let lines = run_command(&mut app, "/data merge storage test:data_edit {a:}");
        assert_eq!(text(&lines), "Expected value");
        let lines = run_command(&mut app, "/data merge storage test:data_edit [1, 2]");
        assert_eq!(text(&lines), "Expected value");

        // `entity` : écriture refusée comme Vanilla pour un joueur.
        let lines = run_command(&mut app, "/data merge entity @s {Health:1.0f}");
        assert_eq!(text(&lines), "Unable to modify player data");
        let lines = run_command(&mut app, "/data remove entity @s Health");
        assert_eq!(text(&lines), "Unable to modify player data");
        let lines = run_command(
            &mut app,
            "/data modify entity @s Health set value 1.0f",
        );
        assert_eq!(text(&lines), "Unable to modify player data");

        // Nettoyage du registre global (tests parallèles).
        if let Ok(mut storage) = data_storage().lock() {
            storage.remove("test:data_edit");
        }
    }

    /// Sélecteurs `NbtPath` (`[]`, index négatif, `[{…}]`, `clé{…}`, `{…}`
    /// racine, clés quotées) et `/data modify` multi-cibles (`set`, `merge`,
    /// `append`/`prepend`/`insert`, `remove`).
    #[test]
    fn data_nbt_path_selecteurs_et_multi_cibles() {
        let mut app = test_app();
        let key = "test:path_wave";
        let root_key = "test:path_root_wave";
        let merge = format!(
            "/data merge storage {key} {{players:[{{name:\"Alex\",score:1}},{{name:\"Steve\",score:2}},{{name:\"Alex\",score:3}}],lists:[[1,2],[3]],empty:[],empty_match:[],\"x.y\":7,\"a b\":8,cfg:{{name:\"Alex\",count:1}}}}"
        );
        assert_eq!(
            text(&run_command(&mut app, &merge)),
            format!("Modified storage {key}")
        );

        // Clés quotées (point et espace), index négatif, sélecteur `[]` :
        // plusieurs valeurs pour `get` → erreur Vanilla.
        let lines = run_command(&mut app, &format!("/data get storage {key} \"x.y\""));
        assert!(text(&lines).ends_with(": 7"), "{}", text(&lines));
        let lines = run_command(&mut app, &format!("/data get storage {key} 'a b'"));
        assert!(text(&lines).ends_with(": 8"), "{}", text(&lines));
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} players[-1].name"),
        );
        assert!(text(&lines).ends_with(": \"Alex\""), "{}", text(&lines));
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} players[]"),
        );
        assert_eq!(text(&lines), "This argument accepts a single NBT value");

        // `set` multi-cibles : chaque joueur reçoit 9.
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {key} players[].score set value 9"),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {key}")
        );
        for idx in 0..3 {
            let lines = run_command(
                &mut app,
                &format!("/data get storage {key} players[{idx}].score"),
            );
            assert!(text(&lines).ends_with(": 9"), "{}", text(&lines));
        }

        // Motif d'élément `[{ name: "Alex" }]` : seuls les deux Alex passent
        // à 5 (Steve reste à 9), avec espaces dans le motif SNBT.
        let lines = run_command(
            &mut app,
            &format!(
                "/data modify storage {key} players[{{ name: \"Alex\" }}].score set value 5"
            ),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {key}")
        );
        for (idx, expected) in [(0, "5"), (1, "9"), (2, "5")] {
            let lines = run_command(
                &mut app,
                &format!("/data get storage {key} players[{idx}].score"),
            );
            assert!(
                text(&lines).ends_with(&format!(": {expected}")),
                "{}",
                text(&lines)
            );
        }

        // `merge` multi-cibles avec création du parent `meta` manquant.
        let lines = run_command(
            &mut app,
            &format!(
                "/data modify storage {key} players[].meta merge value {{active:1b}}"
            ),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {key}")
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} players[2].meta.active"),
        );
        assert!(text(&lines).ends_with(": 1b"), "{}", text(&lines));

        // Motif d'objet `cfg{name:"Alex"}` : correspondance partielle,
        // et aucun changement si le motif ne correspond pas.
        let lines = run_command(
            &mut app,
            &format!(
                "/data modify storage {key} cfg{{name: \"Alex\"}}.count set value 2"
            ),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {key}")
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} cfg.count"),
        );
        assert!(text(&lines).ends_with(": 2"), "{}", text(&lines));
        let lines = run_command(
            &mut app,
            &format!(
                "/data modify storage {key} cfg{{name: \"Steve\"}}.count set value 3"
            ),
        );
        assert_eq!(
            text(&lines),
            "Nothing changed. The specified properties already have these values"
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} cfg.count"),
        );
        assert!(text(&lines).ends_with(": 2"), "{}", text(&lines));

        // Motif racine `{a:1}` : `.b` crée le champ sur le compound racine,
        // et un motif non correspondant ne modifie rien.
        let lines = run_command(
            &mut app,
            &format!("/data merge storage {root_key} {{a:1}}"),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {root_key}")
        );
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {root_key} {{a:1}}.b set value 2"),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {root_key}")
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {root_key} {{a:1}}"),
        );
        assert!(text(&lines).contains("{a: 1, b: 2}"), "{}", text(&lines));
        let lines = run_command(
            &mut app,
            &format!("/data modify storage {root_key} {{a:9}}.b set value 3"),
        );
        assert_eq!(
            text(&lines),
            "Nothing changed. The specified properties already have these values"
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {root_key} b"),
        );
        assert!(text(&lines).ends_with(": 2"), "{}", text(&lines));

        // `append`/`prepend`/`insert` sur toutes les listes internes.
        for (cmd, expected) in [
            ("lists[] append value 4", "[[1, 2, 4], [3, 4]]"),
            ("lists[] prepend value 0", "[[0, 1, 2, 4], [0, 3, 4]]"),
            ("lists[] insert 1 value 9", "[[0, 9, 1, 2, 4], [0, 9, 3, 4]]"),
        ] {
            let lines = run_command(
                &mut app,
                &format!("/data modify storage {key} {cmd}"),
            );
            assert_eq!(
                text(&lines),
                format!("Modified storage {key}"),
                "{cmd}"
            );
            let lines = run_command(
                &mut app,
                &format!("/data get storage {key} lists"),
            );
            assert!(
                text(&lines).contains(expected),
                "{cmd}: {}",
                text(&lines)
            );
        }
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} lists[-1]"),
        );
        assert!(text(&lines).contains("[0, 9, 3, 4]"), "{}", text(&lines));

        // `set` sur liste vide via `[]` ajoute un élément ; motif d'élément
        // sur liste vide ajoute la valeur fournie.
        run_command(
            &mut app,
            &format!("/data modify storage {key} empty[] set value 7"),
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} empty"),
        );
        assert!(text(&lines).ends_with(": [7]"), "{}", text(&lines));
        run_command(
            &mut app,
            &format!(
                "/data modify storage {key} empty_match[{{k:1}}] set value {{k:2}}"
            ),
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} empty_match"),
        );
        assert!(
            text(&lines).contains("[{k: 2}]"),
            "{}",
            text(&lines)
        );

        // `remove` multi-cibles : retire les deux Alex, puis tous les
        // éléments de `lists` et le motif d'objet `cfg`.
        let lines = run_command(
            &mut app,
            &format!("/data remove storage {key} players[{{name:\"Alex\"}}]"),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {key}")
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} players"),
        );
        let players = text(&lines);
        assert!(
            players.contains("Steve") && !players.contains("Alex"),
            "{players}"
        );
        let lines = run_command(
            &mut app,
            &format!("/data remove storage {key} lists[]"),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {key}")
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} lists"),
        );
        assert_eq!(
            text(&lines),
            format!("Storage {key} has the following contents: []")
        );
        let lines = run_command(
            &mut app,
            &format!("/data remove storage {key} cfg{{name:\"Alex\"}}"),
        );
        assert_eq!(
            text(&lines),
            format!("Modified storage {key}")
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} cfg"),
        );
        assert_eq!(text(&lines), "Can't get cfg; tag doesn't exist");

        // Clé composée modifiée via guillemets ; chemin invalide.
        run_command(
            &mut app,
            &format!("/data modify storage {key} \"x.y\" set value 9"),
        );
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} \"x.y\""),
        );
        assert!(text(&lines).ends_with(": 9"), "{}", text(&lines));
        let lines = run_command(
            &mut app,
            &format!("/data get storage {key} players[abc]"),
        );
        assert_eq!(text(&lines), "Invalid NBT path");

        if let Ok(mut storage) = data_storage().lock() {
            storage.remove(key);
            storage.remove(root_key);
        }
    }

    /// `/data modify … from|string` : sources `block|entity|storage`, chemin
    /// source, copie de compound entier, sous-chaînes UTF-16, erreurs de
    /// valeur/indices, lecture de la source avant l'accès à la cible.
    #[test]
    fn data_modify_sources_from_string() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut app = test_app();

        // Suggestions des branches source.
        let (_, cands) = suggestions_for_input("/data modify storage test:x foo set ");
        for sub in ["value", "from", "string"] {
            assert!(cands.contains(&sub.to_string()), "{sub} absent: {cands:?}");
        }
        let (_, cands) = suggestions_for_input("/data modify storage test:x foo set from ");
        for sub in ["block", "entity", "storage"] {
            assert!(cands.contains(&sub.to_string()), "{sub} absent: {cands:?}");
        }

        let lines = run_command(
            &mut app,
            "/data merge storage test:data_src {text:\"abcdef\",num:42,byte:7b,nested:{a:1},list:[1,2,3]}",
        );
        assert_eq!(text(&lines), "Modified storage test:data_src");

        // `from storage <sourcePath>` et copie du compound entier.
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst copied set from storage test:data_src nested",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(&mut app, "/data get storage test:data_dst copied");
        assert_eq!(
            text(&lines),
            "Storage test:data_dst has the following contents: {a: 1}"
        );
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst all set from storage test:data_src",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(&mut app, "/data get storage test:data_dst all.num");
        assert_eq!(
            text(&lines),
            "Storage test:data_dst has the following contents: 42"
        );

        // `merge` crée une cible absente (`getOrCreate`), `append`/`prepend`/
        // `insert` créent une liste absente et acceptent une source `from`.
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst created.deep merge from storage test:data_src nested",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(&mut app, "/data get storage test:data_dst created.deep");
        assert_eq!(
            text(&lines),
            "Storage test:data_dst has the following contents: {a: 1}"
        );
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst nums append from storage test:data_src num",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst nums prepend from storage test:data_src num",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst nums insert 1 from storage test:data_src num",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(&mut app, "/data get storage test:data_dst nums");
        assert!(
            text(&lines).contains("[42, 42, 42]"),
            "{}",
            text(&lines)
        );

        // `string` : texte brut, entiers suffixés (`getAsString`), indices
        // UTF-16 positifs/négatifs, erreurs d'indices et de valeur.
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst whole set string storage test:data_src text",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst slice set string storage test:data_src text 1 3",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst tail set string storage test:data_src text -2",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst numtext set string storage test:data_src byte",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        for (key, expected) in [
            ("whole", "\"abcdef\""),
            ("slice", "\"bc\""),
            ("tail", "\"ef\""),
            ("numtext", "\"7b\""),
        ] {
            let lines = run_command(
                &mut app,
                &format!("/data get storage test:data_dst {key}"),
            );
            assert!(
                text(&lines).contains(expected),
                "{key}: {}",
                text(&lines)
            );
        }
        // UTF-16 : un emoji compte deux unités ; couper entre les deux
        // substitue le demi-surrogate (comme côté Java, sans panic).
        let lines = run_command(
            &mut app,
            "/data merge storage test:data_src {emoji:\"a😀b\"}",
        );
        assert_eq!(text(&lines), "Modified storage test:data_src");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst emoji set string storage test:data_src emoji 1 2",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(&mut app, "/data get storage test:data_dst emoji");
        assert!(
            text(&lines).contains("\"\u{FFFD}\""),
            "{}",
            text(&lines)
        );
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst bad set string storage test:data_src text 4 2",
        );
        assert_eq!(text(&lines), "Invalid substring indices: 4 to 2");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst bad set string storage test:data_src text -99",
        );
        assert_eq!(text(&lines), "Invalid substring indices: -93 to 6");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst bad set string storage test:data_src nested",
        );
        assert_eq!(text(&lines), "Expected value, got: {a: 1}");

        // Chemin source absent.
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst missing set from storage test:data_src nope",
        );
        assert_eq!(text(&lines), "Found no elements matching nope");
        let lines = run_command(&mut app, "/data get storage test:data_dst missing");
        assert_eq!(text(&lines), "Can't get missing; tag doesn't exist");

        // Source `entity` : lecture du NBT joueur (Pos).
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst pos set from entity @s Pos",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(&mut app, "/data get storage test:data_dst pos");
        assert_eq!(
            text(&lines),
            "Storage test:data_dst has the following contents: [8.5d, 100.0d, 8.5d]"
        );

        // Source et cible `block` (bloc de commande dans `World.command_blocks`).
        let cmd_pos = (4, 100, 4);
        {
            let mut world = app.world.lock().unwrap();
            let cmd = crate::minecraft_data::id_by_name("command_block").unwrap();
            world.set_state_world(
                cmd_pos.0,
                cmd_pos.1,
                cmd_pos.2,
                crate::world::block::state_with(
                    cmd,
                    &[("facing", "east"), ("conditional", "false")],
                )
                .unwrap(),
            );
            world.command_blocks.register(
                cmd_pos,
                crate::world::command_block::CommandBlockData {
                    command: "say avant".into(),
                    ..Default::default()
                },
            );
        }
        let lines = run_command(
            &mut app,
            "/data modify block 4 100 4 Command set from storage test:data_src text",
        );
        assert_eq!(text(&lines), "Modified block data of 4, 100, 4");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(
                world.command_blocks.get(&cmd_pos).unwrap().command,
                "abcdef"
            );
        }
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst cmd set from block 4 100 4 Command",
        );
        assert_eq!(text(&lines), "Modified storage test:data_dst");
        let lines = run_command(&mut app, "/data get storage test:data_dst cmd");
        assert!(
            text(&lines).contains("\"abcdef\""),
            "{}",
            text(&lines)
        );
        let lines = run_command(
            &mut app,
            "/data modify block 4 100 4 Command set string storage test:data_src text 0 3",
        );
        assert_eq!(text(&lines), "Modified block data of 4, 100, 4");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.command_blocks.get(&cmd_pos).unwrap().command, "abc");
        }

        // La source est lue avant l'accès à la cible : cible absente mais
        // erreur de source d'abord (ordre d'évaluation Vanilla).
        let lines = run_command(
            &mut app,
            "/data modify block 5 100 4 Command set from storage test:data_src nope",
        );
        assert_eq!(text(&lines), "Found no elements matching nope");
        let lines = run_command(
            &mut app,
            "/data modify storage test:data_dst missing set from block 5 100 4 Command",
        );
        assert_eq!(
            text(&lines),
            "The target block is not a block entity"
        );

        // Cible `entity` toujours refusée pour un joueur.
        let lines = run_command(
            &mut app,
            "/data modify entity @s Health set from storage test:data_src num",
        );
        assert_eq!(text(&lines), "Unable to modify player data");

        if let Ok(mut storage) = data_storage().lock() {
            storage.remove("test:data_src");
            storage.remove("test:data_dst");
        }
        crate::world::block_entity::clear_registry();
    }

    #[test]
    fn data_get_types_nbt_complets() {
        let mut app = test_app();
        run_command(
            &mut app,
            "/data merge storage test:data_types {b:1b,s:2s,i:3,l:4L,f:1.5f,d:2.5d,str:\"ok\",arr:[I; 1, 2],list:[{k:1}]}",
        );
        let lines = run_command(&mut app, "/data get storage test:data_types");
        let out = text(&lines);
        for expected in [
            "b: 1b",
            "s: 2s",
            "i: 3",
            "l: 4L",
            "f: 1.5f",
            "d: 2.5d",
            "str: \"ok\"",
            "arr: [I; 1, 2]",
            "list: [{k: 1}]",
        ] {
            assert!(out.contains(expected), "{expected} absent de {out}");
        }
        if let Ok(mut storage) = data_storage().lock() {
            storage.remove("test:data_types");
        }
    }

    // ── /advancement ────────────────────────────────────────────────────────

    #[test]
    fn advancement_grant_revoke_et_erreurs() {
        let mut app = test_app();
        run_command(&mut app, "/advancement revoke @s everything");
        assert!(!app.advancement_done("story/root"));

        let lines = run_command(&mut app, "/advancement grant @s only minecraft:story/root");
        assert_eq!(text(&lines), "Granted the advancement Minecraft to Player");
        assert!(app.advancement_done("story/root"));

        // Déjà obtenu : échec Vanilla.
        let lines = run_command(&mut app, "/advancement grant @s only story/root");
        assert_eq!(
            text(&lines),
            "Couldn't grant advancement Minecraft to Player as they already have it"
        );

        let lines = run_command(&mut app, "/advancement revoke @s only story/root");
        assert_eq!(text(&lines), "Revoked the advancement Minecraft from Player");
        assert!(!app.advancement_done("story/root"));

        let lines = run_command(&mut app, "/advancement revoke @s only story/root");
        assert_eq!(
            text(&lines),
            "Couldn't revoke advancement Minecraft from Player as they don't have it"
        );

        let lines = run_command(&mut app, "/advancement grant @s only minecraft:nope");
        assert_eq!(text(&lines), "Unknown advancement: minecraft:nope");

        // Cible inconnue.
        let lines = run_command(&mut app, "/advancement grant Alex only story/root");
        assert_eq!(text(&lines), "No player was found");
    }

    /// `AdvancementCommands.Mode` : FROM = soi + enfants, UNTIL = parents +
    /// soi, THROUGH = les deux.
    #[test]
    fn advancement_modes_from_until_through() {
        if !crate::minecraft_data::init() {
            return;
        }
        let from = advancement_mode_ids("story/mine_stone", "from");
        assert!(from.contains(&"story/mine_stone".to_string()));
        assert!(
            !from.contains(&"story/root".to_string()),
            "FROM n'inclut pas les parents : {from:?}"
        );

        let until = advancement_mode_ids("story/mine_stone", "until");
        assert!(until.contains(&"story/mine_stone".to_string()));
        assert!(
            until.contains(&"story/root".to_string()),
            "UNTIL inclut les parents : {until:?}"
        );

        let through = advancement_mode_ids("story/mine_stone", "through");
        assert!(through.contains(&"story/root".to_string()));
        assert!(through.contains(&"story/mine_stone".to_string()));
        assert!(
            through.len() >= until.len() && through.len() >= from.len(),
            "THROUGH = parents + soi + enfants"
        );
    }

    #[test]
    fn advancement_critere_et_suggestions() {
        let mut app = test_app();
        run_command(&mut app, "/advancement revoke @s everything");
        let def = crate::minecraft_data::advancement_registry()
            .get("story/mine_stone")
            .expect("advancement");
        let criterion = def.criteria.first().cloned().expect("critère");
        let lines = run_command(
            &mut app,
            &format!("/advancement grant @s only story/mine_stone {criterion}"),
        );
        assert!(text(&lines).contains("Granted criterion"), "{:?}", text(&lines));

        let lines = run_command(
            &mut app,
            &format!("/advancement grant @s only story/mine_stone {criterion}"),
        );
        assert!(text(&lines).contains("Couldn't grant criterion"), "{:?}", text(&lines));

        let lines = run_command(
            &mut app,
            "/advancement grant @s only story/mine_stone absent",
        );
        assert_eq!(
            text(&lines),
            "The advancement Stone Age does not contain the criterion 'absent'"
        );

        let (_start, candidates) =
            suggestions_for_input("/advancement grant @s only story");
        assert!(
            candidates.contains(&"minecraft:story/mine_stone".to_string()),
            "{candidates:?}"
        );
    }

    // ── /loot ──────────────────────────────────────────────────────────────

    #[test]
    fn loot_give_spawn_et_mine() {
        let mut app = test_app();
        let total_before: u32 = app.inventory.slots.iter().map(|s| s.count as u32).sum();
        let lines = run_command(&mut app, "/loot give @s loot minecraft:blocks/stone");
        assert!(text(&lines).starts_with("Dropped "), "{:?}", text(&lines));
        let total_after: u32 = app.inventory.slots.iter().map(|s| s.count as u32).sum();
        assert!(total_after > total_before || !app.items.is_empty());

        let lines = run_command(
            &mut app,
            "/loot spawn 8 100 8 loot minecraft:chests/simple_dungeon",
        );
        assert!(text(&lines).starts_with("Dropped "), "{:?}", text(&lines));

        {
            let mut world = app.world.lock().expect("monde");
            world.get_or_create_chunk(0, 0);
            world.set_block_world(8, 99, 8, BLOCK_STONE);
        }
        let lines = run_command(&mut app, "/loot spawn 8 100 8 mine 8 99 8");
        let message = text(&lines);
        assert!(message.contains("from loot table minecraft:blocks/stone"), "{message}");
    }

    #[test]
    fn loot_erreurs_et_insert() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/loot give @s kill @s");
        assert_eq!(text(&lines), "Entity Player has no loot table");

        let lines = run_command(&mut app, "/loot insert 0 0 0 loot minecraft:blocks/stone");
        assert_eq!(
            text(&lines),
            "Target position 0, 0, 0 is not a container"
        );

        // Coffre vide : `insert` y dépose la table tirée.
        let chest = crate::world::block_entity::chest::chest_block_id();
        {
            let mut world = app.world.lock().expect("monde");
            world.set_block_world(4, 100, 4, chest);
        }
        crate::world::block_entity::store(
            (4, 100, 4),
            crate::world::block_entity::BlockEntity::Chest(
                crate::world::block_entity::ChestState::single(),
            ),
        );
        let lines = run_command(&mut app, "/loot insert 4 100 4 loot minecraft:blocks/stone");
        assert!(text(&lines).starts_with("Dropped "), "{:?}", text(&lines));
        let chest = crate::world::block_entity::get((4, 100, 4)).expect("coffre");
        assert!(chest.slots().iter().any(|s| !s.is_empty()));

        let lines = run_command(
            &mut app,
            "/loot replace entity @s 0 loot minecraft:blocks/stone",
        );
        assert!(text(&lines).starts_with("Dropped "), "{:?}", text(&lines));
        assert!(!app.inventory.slots[0].is_empty());

        let lines = run_command(
            &mut app,
            "/loot replace block 4 100 4 1 loot minecraft:blocks/stone",
        );
        assert!(text(&lines).starts_with("Dropped "), "{:?}", text(&lines));
        let chest = crate::world::block_entity::get((4, 100, 4)).expect("coffre");
        assert!(!chest.slots()[1].is_empty());
    }

    // ── /place ─────────────────────────────────────────────────────────────

    #[test]
    fn place_erreurs_et_template() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/place feature inconnue");
        assert_eq!(
            text(&lines),
            "There is no feature with type \"minecraft:inconnue\""
        );
        let lines = run_command(&mut app, "/place structure inconnue");
        assert_eq!(
            text(&lines),
            "There is no structure with type \"minecraft:inconnue\""
        );
        let lines = run_command(&mut app, "/place template inconnu");
        assert_eq!(
            text(&lines),
            "There is no template with id \"minecraft:inconnu\""
        );

        // Modèle NBT réel (petit fossile) dans le chunk chargé.
        if let Ok(mut world) = app.world.lock() {
            for cx in -1..=1 {
                for cz in -1..=1 {
                    world.get_or_create_chunk(cx, cz);
                }
            }
        }
        let lines = run_command(
            &mut app,
            "/place template minecraft:fossil/skull_1_coal 8 100 8",
        );
        let message = text(&lines);
        assert!(
            message.starts_with("Loaded template \"minecraft:fossil/skull_1_coal\"")
                || message == "Failed to place template",
            "{message}"
        );
    }

    #[test]
    fn place_feature_et_suggestions() {
        let mut app = test_app();
        {
            let mut world = app.world.lock().expect("monde");
            for cx in -1..=1 {
                for cz in -1..=1 {
                    world.get_or_create_chunk(cx, cz);
                }
            }
        }
        let lines = run_command(&mut app, "/place feature minecraft:oak 8 100 8");
        let message = text(&lines);
        assert!(
            message.starts_with("Placed \"minecraft:oak\" at 8, 100, 8")
                || message == "Failed to place feature",
            "{message}"
        );

        let (_start, candidates) = suggestions_for_input("/place template foss");
        assert!(
            candidates.iter().any(|c| c.contains("fossil")),
            "{candidates:?}"
        );
        let (_start, candidates) = suggestions_for_input("/place jigsaw village/plains");
        assert!(!candidates.is_empty(), "{candidates:?}");
    }

    #[test]
    fn place_structure_et_jigsaw_ne_paniquent_pas() {
        let mut app = test_app();
        {
            let mut world = app.world.lock().expect("monde");
            for cx in -1..=1 {
                for cz in -1..=1 {
                    world.get_or_create_chunk(cx, cz);
                }
            }
        }
        // Trésor enterré : petite structure d'un chunk (peut échouer si le
        // biome ou les pièces ne sont pas valides pour cette position).
        let lines = run_command(&mut app, "/place structure buried_treasure 8 100 8");
        let message = text(&lines);
        assert!(
            message.starts_with("Generated structure \"minecraft:buried_treasure\"")
                || message == "Failed to place structure",
            "{message}"
        );

        let lines = run_command(
            &mut app,
            "/place jigsaw village/plains/town_centers minecraft:bottom 1 8 100 8",
        );
        let message = text(&lines);
        assert!(
            message.starts_with("Generated jigsaw at 8, 100, 8")
                || message == "Failed to generate jigsaw",
            "{message}"
        );
    }

    // ── /setworldspawn, /spawnpoint, /difficulty, /forceload ────────────────

    #[test]
    fn setworldspawn_et_spawnpoint() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/setworldspawn 10 70 10 90");
        assert_eq!(
            text(&lines),
            "Set the world spawn point to 10, 70, 10 [90.0]"
        );
        assert_eq!(app.spawn_pos, Point3::new(10.5, 70.0, 10.5));

        let lines = run_command(&mut app, "/spawnpoint @s 12 71 12 180");
        assert_eq!(
            text(&lines),
            "Set spawn point to 12, 71, 12 [-180.0] in minecraft:overworld for Player"
        );
        assert_eq!(app.spawn_pos, Point3::new(12.5, 71.0, 12.5));

        let lines = run_command(&mut app, "/spawnpoint Alex");
        assert_eq!(text(&lines), "No player was found");
        let lines = run_command(&mut app, "/setworldspawn 40000000 70 0");
        assert_eq!(
            text(&lines),
            "That position is outside the allowed boundaries."
        );
    }

    #[test]
    fn difficulty_query_set_et_erreur() {
        let mut app = test_app();
        app.worlds.difficulty = 1;
        let lines = run_command(&mut app, "/difficulty");
        assert_eq!(text(&lines), "The difficulty is Easy");

        let lines = run_command(&mut app, "/difficulty hard");
        assert_eq!(text(&lines), "The difficulty has been set to Hard");
        assert_eq!(app.worlds.difficulty, 3);

        let lines = run_command(&mut app, "/difficulty hard");
        assert_eq!(
            text(&lines),
            "The difficulty did not change; it is already set to hard"
        );

        let (_start, candidates) = suggestions_for_input("/difficulty ");
        assert_eq!(
            candidates,
            vec![
                "easy".to_string(),
                "hard".to_string(),
                "normal".to_string(),
                "peaceful".to_string()
            ]
        );
    }

    #[test]
    fn warden_spawn_tracker_clear_set_et_bornes() {
        let mut app = test_app();
        // `/set 2` : niveau 2 synchronisé dans le monde immédiatement.
        let lines = run_command(&mut app, "/warden_spawn_tracker set 2");
        assert_eq!(
            text(&lines),
            "Set spawn tracker warning level to 2 for Player"
        );
        assert_eq!(
            app.world.lock().unwrap().local_player.tracker.warning_level,
            2
        );
        // Hors bornes 0..=4 : erreur de syntaxe Brigadier, état inchangé.
        let (count, lines) = run_command_outcome(&mut app, "/warden_spawn_tracker set 5");
        assert_eq!(count, 0);
        assert!(!lines.is_empty());
        assert_eq!(
            app.world.lock().unwrap().local_player.tracker.warning_level,
            2
        );
        let lines = run_command(&mut app, "/warden_spawn_tracker clear");
        assert_eq!(text(&lines), "Reset spawn tracker for Player");
        assert_eq!(
            app.world.lock().unwrap().local_player.tracker,
            Default::default()
        );
        // Suggestions des deux branches et de l'argument.
        let (_start, candidates) = suggestions_for_input("/warden_spawn_tracker ");
        assert_eq!(candidates, vec!["clear".to_string(), "set".to_string()]);
    }

    #[test]
    fn forceload_add_query_remove() {
        let mut app = test_app();
        // Coordonnées éloignées pour ne pas dépendre des autres tests.
        let lines = run_command(&mut app, "/forceload add 16000 16000");
        assert_eq!(
            text(&lines),
            "Marked chunk [1000, 1000] in minecraft:overworld to be force loaded"
        );
        let lines = run_command(&mut app, "/forceload query 16000 16000");
        assert_eq!(
            text(&lines),
            "Chunk at [1000, 1000] in minecraft:overworld is marked for force loading"
        );
        let lines = run_command(&mut app, "/forceload remove 16000 16000");
        assert_eq!(
            text(&lines),
            "Unmarked chunk [1000, 1000] in minecraft:overworld for force loading"
        );
        let lines = run_command(&mut app, "/forceload query 16000 16000");
        assert_eq!(
            text(&lines),
            "Chunk at [1000, 1000] in minecraft:overworld is not marked for force loading"
        );

        let (_start, candidates) = suggestions_for_input("/forceload add ");
        assert_eq!(
            candidates,
            vec!["0".to_string(), "0 0".to_string()]
        );
    }

    // ── /bossbar (`BossBarCommands`) ─────────────────────────────────────────

    #[test]
    fn bossbar_add_remove_list_et_erreurs_id() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/bossbar list");
        assert_eq!(text(&lines), "There are no custom bossbars active");

        let lines = run_command(&mut app, "/bossbar add demo:bar {\"text\":\"Boss\"}");
        assert_eq!(text(&lines), "Created custom bossbar [Boss]");
        let (count, _) = run_command_outcome(
            &mut app,
            "/bossbar add demo:bar {\"text\":\"Autre\"}",
        );
        assert_eq!(count, 0);
        let lines = run_command(&mut app, "/bossbar add demo:bar {\"text\":\"Autre\"}");
        assert_eq!(
            text(&lines),
            "A bossbar already exists with the ID 'demo:bar'"
        );

        // Identifiant sans namespace normalisé en `minecraft:<id>`.
        run_command(&mut app, "/bossbar add two {\"text\":\"Deux\"}");
        let lines = run_command(&mut app, "/bossbar list");
        assert_eq!(
            text(&lines),
            "There are 2 custom bossbar(s) active: [Boss], [Deux]"
        );

        let lines = run_command(&mut app, "/bossbar remove demo:bar");
        assert_eq!(text(&lines), "Removed custom bossbar [Boss]");
        let lines = run_command(&mut app, "/bossbar remove demo:bar");
        assert_eq!(
            text(&lines),
            "No bossbar exists with the ID 'demo:bar'"
        );

        let lines = run_command(&mut app, "/bossbar remove minecraft:two");
        assert_eq!(text(&lines), "Removed custom bossbar [Deux]");
        assert_eq!(
            text(&run_command(&mut app, "/bossbar list")),
            "There are no custom bossbars active"
        );

        // Composant JSON chaîne simple avec espace (`"Boss Quoted"`).
        let lines = run_command(&mut app, "/bossbar add demo:quoted \"Boss Quoted\"");
        assert_eq!(text(&lines), "Created custom bossbar [Boss Quoted]");
        run_command(&mut app, "/bossbar remove demo:quoted");

        // ID inconnu sur les autres sous-commandes.
        for command in [
            "/bossbar set demo:absent name {\"text\":\"X\"}",
            "/bossbar set demo:absent color red",
            "/bossbar set demo:absent style notched_10",
            "/bossbar set demo:absent value 3",
            "/bossbar set demo:absent max 10",
            "/bossbar set demo:absent visible false",
            "/bossbar set demo:absent players @s",
            "/bossbar get demo:absent value",
            "/bossbar get demo:absent max",
            "/bossbar get demo:absent visible",
            "/bossbar get demo:absent players",
        ] {
            let lines = run_command(&mut app, command);
            assert_eq!(
                text(&lines),
                "No bossbar exists with the ID 'demo:absent'",
                "{command}"
            );
        }
    }

    #[test]
    fn bossbar_etat_par_defaut_et_set_get() {
        let mut app = test_app();
        run_command(&mut app, "/bossbar add demo:bar {\"text\":\"Boss\"}");

        // Valeurs Vanilla par défaut (`CustomBossEvent`).
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar value")),
            "Custom bossbar [Boss] has a value of 0"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar max")),
            "Custom bossbar [Boss] has a maximum of 100"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar visible")),
            "Custom bossbar [Boss] is currently shown"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar players")),
            "Custom bossbar [Boss] has no players currently online"
        );
        {
            let world = app.world.lock().unwrap();
            let bar = world.custom_bossbars.get("demo:bar").unwrap();
            assert_eq!(bar.color, crate::entity::boss::BossBarColor::White);
            assert_eq!(bar.overlay, crate::entity::boss::BossBarOverlay::Progress);
            assert!(bar.visible);
            assert_eq!(bar.value, 0);
            assert_eq!(bar.max, 100);
            assert_eq!(bar.progress, 0.0);
            assert!(bar.players.is_empty());
        }

        // `set value` : retourne la valeur, refuse valeur négative, inchangée.
        let (count, lines) = run_command_outcome(
            &mut app,
            "/bossbar set demo:bar value 30",
        );
        assert_eq!(count, 30);
        assert_eq!(
            text(&lines),
            "Custom bossbar [Boss] has changed value to 30"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar value 30");
        assert_eq!(
            text(&lines),
            "Nothing changed. That's already the value of this bossbar"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar value -1");
        assert!(
            text(&lines).contains("Integer must not be less than 0"),
            "{}",
            text(&lines)
        );

        // `set max` : borne `>= 1`, progression recomposée.
        let (count, lines) =
            run_command_outcome(&mut app, "/bossbar set demo:bar max 50");
        assert_eq!(count, 50);
        assert_eq!(
            text(&lines),
            "Custom bossbar [Boss] has changed maximum to 50"
        );
        {
            let world = app.world.lock().unwrap();
            let bar = world.custom_bossbars.get("demo:bar").unwrap();
            assert_eq!(bar.max, 50);
            assert!((bar.progress - 0.6).abs() < 1e-5);
            assert_eq!(bar.value, 30);
        }
        let lines = run_command(&mut app, "/bossbar set demo:bar max 50");
        assert_eq!(
            text(&lines),
            "Nothing changed. That's already the max of this bossbar"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar max 0");
        assert!(
            text(&lines).contains("Integer must not be less than 1"),
            "{}",
            text(&lines)
        );

        // Une valeur supérieure au maximum est conservée par Vanilla ; seule
        // la progression est bornée à 1.
        let lines = run_command(&mut app, "/bossbar set demo:bar value 999");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Boss] has changed value to 999"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar value")),
            "Custom bossbar [Boss] has a value of 999"
        );
        {
            let world = app.world.lock().unwrap();
            let bar = world.custom_bossbars.get("demo:bar").unwrap();
            assert_eq!(bar.value, 999);
            assert_eq!(bar.max, 50);
            assert_eq!(bar.progress, 1.0);
        }

        // `set name` (composant JSON, espaces internes compris), refus si
        // inchangé.
        let lines = run_command(
            &mut app,
            "/bossbar set demo:bar name {\"text\":\"Monstre Fort\"}",
        );
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] has been renamed"
        );
        let lines = run_command(
            &mut app,
            "/bossbar set demo:bar name {\"text\":\"Monstre Fort\"}",
        );
        assert_eq!(
            text(&lines),
            "Nothing changed. That's already the name of this bossbar"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar max")),
            "Custom bossbar [Monstre Fort] has a maximum of 50"
        );

        // `set color` / `set style`.
        let lines = run_command(&mut app, "/bossbar set demo:bar color red");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] has changed color"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar color red");
        assert_eq!(
            text(&lines),
            "Nothing changed. That's already the color of this bossbar"
        );
        let lines =
            run_command(&mut app, "/bossbar set demo:bar style notched_10");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] has changed style"
        );
        let lines =
            run_command(&mut app, "/bossbar set demo:bar style notched_10");
        assert_eq!(
            text(&lines),
            "Nothing changed. That's already the style of this bossbar"
        );
        {
            let world = app.world.lock().unwrap();
            let bar = world.custom_bossbars.get("demo:bar").unwrap();
            assert_eq!(bar.color, crate::entity::boss::BossBarColor::Red);
            assert_eq!(
                bar.overlay,
                crate::entity::boss::BossBarOverlay::Notched10
            );
        }

        // `set visible` / `get visible`, erreurs « unchanged ».
        let lines = run_command(&mut app, "/bossbar set demo:bar visible false");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] is now hidden"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar visible")),
            "Custom bossbar [Monstre Fort] is currently hidden"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar visible false");
        assert_eq!(
            text(&lines),
            "Nothing changed. The bossbar is already hidden"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar visible true");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] is now visible"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar visible")),
            "Custom bossbar [Monstre Fort] is currently shown"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar visible true");
        assert_eq!(
            text(&lines),
            "Nothing changed. The bossbar is already visible"
        );

        // `set players [<targets>]` / `get players` (joueur local seul).
        let lines = run_command(&mut app, "/bossbar set demo:bar players @s");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] now has 1 player(s): Player"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar players")),
            "Custom bossbar [Monstre Fort] has 1 player(s) currently online: Player"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar players Player");
        assert_eq!(
            text(&lines),
            "Nothing changed. Those players are already on the bossbar with nobody to add or remove"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar players @e");
        assert_eq!(text(&lines), "No player was found");
        let lines = run_command(&mut app, "/bossbar set demo:bar players");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] no longer has any players"
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar players")),
            "Custom bossbar [Monstre Fort] has no players currently online"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar players");
        assert_eq!(
            text(&lines),
            "Nothing changed. Those players are already on the bossbar with nobody to add or remove"
        );

        // Alias pratiques `players add|remove|get` (en plus de Vanilla).
        let lines =
            run_command(&mut app, "/bossbar set demo:bar players add @s");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] now has 1 player(s): Player"
        );
        let lines = run_command(&mut app, "/bossbar set demo:bar players get");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] has 1 player(s) currently online: Player"
        );
        let lines =
            run_command(&mut app, "/bossbar set demo:bar players remove @s");
        assert_eq!(
            text(&lines),
            "Custom bossbar [Monstre Fort] no longer has any players"
        );
        let lines =
            run_command(&mut app, "/bossbar set demo:bar players remove @s");
        assert_eq!(
            text(&lines),
            "Nothing changed. Those players are already on the bossbar with nobody to add or remove"
        );
    }

    #[test]
    fn bossbar_suggestions_ids() {
        let mut app = test_app();
        run_command(&mut app, "/bossbar add demo:bar {\"text\":\"Boss\"}");
        let (_, candidates) = suggestions_for_app(&app, "/bossbar set ");
        assert!(
            candidates.contains(&"demo:bar".to_string()),
            "{candidates:?}"
        );
        let (_, candidates) = suggestions_for_app(&app, "/bossbar remove ");
        assert!(
            candidates.contains(&"demo:bar".to_string()),
            "{candidates:?}"
        );
        let (_, candidates) =
            suggestions_for_app(&app, "/execute store result bossbar ");
        assert!(
            candidates.contains(&"demo:bar".to_string()),
            "{candidates:?}"
        );
        // Sous-commandes et couleurs/styles suggérés par les littéraux.
        let (_, candidates) = suggestions_for_app(&app, "/bossbar ");
        for sub in ["add", "remove", "list", "set", "get"] {
            assert!(candidates.contains(&sub.to_string()), "{candidates:?}");
        }
    }

    #[test]
    fn execute_store_bossbar_value_max_et_erreur() {
        let mut app = test_app();
        run_command(&mut app, "/bossbar add demo:bar {\"text\":\"Boss\"}");

        // `store result bossbar <id> value` : `/setblock` renvoie 1.
        let lines = run_command(
            &mut app,
            "/execute store result bossbar demo:bar value run setblock 0 180 0 stone",
        );
        assert!(
            text(&lines).contains("Changed the block"),
            "{}",
            text(&lines)
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar value")),
            "Custom bossbar [Boss] has a value of 1"
        );

        // `store result bossbar <id> max`.
        run_command(
            &mut app,
            "/execute store result bossbar demo:bar max run setblock 1 180 0 stone",
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar max")),
            "Custom bossbar [Boss] has a maximum of 1"
        );

        // `store success` : 1 si la commande réussit, 0 sinon.
        run_command(
            &mut app,
            "/execute store success bossbar demo:bar value run setblock 2 180 0 stone",
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar value")),
            "Custom bossbar [Boss] has a value of 1"
        );
        run_command(
            &mut app,
            "/execute store success bossbar demo:bar value run setblock 2 180 0 stone",
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar value")),
            "Custom bossbar [Boss] has a value of 0"
        );

        // Barre inconnue : erreur `commands.bossbar.unknown` avant exécution.
        let lines = run_command(
            &mut app,
            "/execute store result bossbar demo:absent value run setblock 3 180 0 stone",
        );
        assert_eq!(
            text(&lines),
            "No bossbar exists with the ID 'demo:absent'"
        );

        // `store result` avec une commande en échec écrit 0 (`ResultConsumer`).
        run_command(
            &mut app,
            "/execute store result bossbar demo:bar value run setblock 2 180 0 stone",
        );
        assert_eq!(
            text(&run_command(&mut app, "/bossbar get demo:bar value")),
            "Custom bossbar [Boss] has a value of 0"
        );
    }
    // ─────────────────── Commandes Vanilla 2e passe ────────────────────────

    #[test]
    fn tellraw_rendu_couleurs_styles_et_cibles() {
        let mut app = test_app();
        let lines = run_command(&mut app, r#"/tellraw @s {"text":"Hello","color":"red"}"#);
        assert_eq!(plain(&lines[0]), "Hello");
        assert_eq!(lines[0].color, Some(components::RED));
        assert!(lines[0].text.contains("\u{00A7}cHello"), "{}", lines[0].text);

        // Styles et héritage `extra`.
        let lines = run_command(
            &mut app,
            r#"/tellraw @s {"text":"A","bold":true,"extra":[{"text":"B","color":"green"}]}"#,
        );
        assert_eq!(plain(&lines[0]), "AB");
        assert!(lines[0].text.contains("\u{00A7}lA"), "{}", lines[0].text);
        assert!(lines[0].text.contains("\u{00A7}a"), "{}", lines[0].text);
        assert!(lines[0].text.ends_with('B'), "{}", lines[0].text);

        // `translate` + `with`.
        let lines = run_command(
            &mut app,
            r#"/tellraw @a {"translate":"commands.seed.success","with":["12345"]}"#,
        );
        assert_eq!(plain(&lines[0]), "Seed: 12345");

        // `selector` (vert), `score`, `nbt`.
        let lines = run_command(&mut app, r#"/tellraw @p {"selector":"@s"}"#);
        assert_eq!(plain(&lines[0]), "Player");
        assert!(lines[0].text.contains('\u{00A7}'), "{}", lines[0].text);

        run_command(&mut app, "/scoreboard objectives add points dummy");
        run_command(&mut app, "/scoreboard players set @s points 7");
        let lines = run_command(
            &mut app,
            r#"/tellraw @s {"score":{"name":"@s","objective":"points"}}"#,
        );
        assert_eq!(plain(&lines[0]), "7");
        let lines = run_command(
            &mut app,
            r#"/tellraw @s {"score":{"name":"*","objective":"absent"}}"#,
        );
        assert_eq!(plain(&lines[0]), "");

        let lines = run_command(
            &mut app,
            r#"/tellraw @s {"nbt":"Health","entity":"@s"}"#,
        );
        assert_eq!(plain(&lines[0]), "20.0f");

        // Cibles / erreurs Vanilla.
        let lines = run_command(&mut app, r#"/tellraw @r {"text":"x"}"#);
        assert_eq!(plain(&lines[0]), "x");
        let lines = run_command(&mut app, r#"/tellraw NoSuch {"text":"x"}"#);
        assert_eq!(plain(&lines[0]), "No player was found");
        let lines = run_command(&mut app, r#"/tellraw @e {"text":"x"}"#);
        assert_eq!(
            plain(&lines[0]),
            "Only players may be affected by this command, but the provided selector includes entities"
        );
        let lines = run_command(&mut app, "/tellraw @s notjson");
        assert!(plain(&lines[0]).contains("Invalid chat component:"));
    }

    #[test]
    fn item_replace_entity_block_slots_et_messages() {
        let mut app = test_app();
        let lines = run_command(
            &mut app,
            "/item replace entity @s weapon.mainhand with diamond_sword",
        );
        assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Diamond Sword");
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        assert_eq!(app.inventory.selected_stack().id, sword);
        assert!(app.inventory.selected_stack().item);

        // Slots nommés Vanilla : hotbar.0 = 0, inventory.0 = 9, armor.head = 39,
        // weapon.offhand = 40, enderchest.0.
        let lines = run_command(&mut app, "/item replace entity @s hotbar.0 with stone 5");
        assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Stone");
        assert_eq!(app.inventory.slots[0].id, BLOCK_STONE);
        assert_eq!(app.inventory.slots[0].count, 5);
        let lines = run_command(&mut app, "/item replace entity @s inventory.0 with dirt 3");
        assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Dirt");
        assert_eq!(app.inventory.slots[9].count, 3);
        let lines = run_command(
            &mut app,
            "/item replace entity @s armor.head with diamond_helmet",
        );
        assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Diamond Helmet");
        assert_eq!(
            app.inventory.slots[crate::inventory::Inventory::armor_slot(3)].id,
            crate::minecraft_data::item_id_by_name("diamond_helmet").unwrap() as u16
        );
        let lines = run_command(&mut app, "/item replace entity @s weapon.offhand with stick");
        assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Stick");
        assert_eq!(app.inventory.slots[crate::inventory::OFFHAND_SLOT].id, crate::minecraft_data::item_id_by_name("stick").unwrap() as u16);
        let lines = run_command(&mut app, "/item replace entity @s enderchest.0 with stone 2");
        assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Stone");
        let ender = app
            .ender_chests
            .get(crate::world::block_entity::ender_chest::LOCAL_PLAYER_UUID)
            .expect("coffre de l'Ender");
        assert_eq!(ender.slots[0].id, BLOCK_STONE);
        assert_eq!(ender.slots[0].count, 2);

        // Échecs : slot inapplicable, armure incompatible, overstack, item inconnu.
        let lines = run_command(&mut app, "/item replace entity @s container.50 with stone");
        assert_eq!(
            plain(&lines[0]),
            "No targets accepted item Stone into slot 50"
        );
        let lines = run_command(&mut app, "/item replace entity @s armor.chest with stone");
        assert_eq!(
            plain(&lines[0]),
            "No targets accepted item Stone into slot 102"
        );
        let lines = run_command(
            &mut app,
            "/item replace entity @s inventory.0 with diamond_sword 2",
        );
        assert_eq!(
            plain(&lines[0]),
            "minecraft:diamond_sword can only stack up to 1"
        );
        let lines = run_command(&mut app, "/item replace entity @s inventory.0 with blob");
        assert!(plain(&lines[0]).contains("Unknown item 'blob'"));

        // Bloc : coffre, slots `container.N` et erreurs.
        {
            let _guard = crate::world::block_entity::test_lock();
            crate::world::block_entity::clear_registry();
            run_command(&mut app, "/setblock 4 150 4 chest{}");
            let lines = run_command(
                &mut app,
                "/item replace block 4 150 4 container.0 with stone 3",
            );
            assert_eq!(
                plain(&lines[0]),
                "Replaced a slot at 4, 150, 4 with Stone",
                "{}",
                plain(&lines[0])
            );
            let be = crate::world::block_entity::get((4, 150, 4)).unwrap();
            assert_eq!(be.slots()[0].id, BLOCK_STONE);
            assert_eq!(be.slots()[0].count, 3);
            let lines = run_command(
                &mut app,
                "/item replace block 4 150 4 container.30 with stone",
            );
            assert_eq!(
                plain(&lines[0]),
                "The target does not have slot 30"
            );
            run_command(&mut app, "/setblock 5 150 4 stone");
            let lines = run_command(
                &mut app,
                "/item replace block 5 150 4 container.0 with stone",
            );
            assert_eq!(
                plain(&lines[0]),
                "Target position 5, 150, 4 is not a container"
            );
            // Coffre posé sans NBT (pas de block entity au registre) : état
            // conteneur par défaut créé paresseusement par `/item`.
            run_command(&mut app, "/setblock 6 150 4 chest");
            let lines = run_command(
                &mut app,
                "/item replace block 6 150 4 container.0 with dirt 2",
            );
            assert_eq!(plain(&lines[0]), "Replaced a slot at 6, 150, 4 with Dirt");
            let be = crate::world::block_entity::get((6, 150, 4)).unwrap();
            assert_eq!(be.slots()[0].id, crate::minecraft_data::id_by_name("dirt").unwrap());
            assert_eq!(be.slots()[0].count, 2);

            // `from block` + modificateur `set_count`.
            {
                let mut world = app.world.lock().unwrap();
                world.data_packs.item_modifiers.insert(
                    "test:two".to_string(),
                    serde_json::json!({"function": "minecraft:set_count", "count": 2}),
                );
            }
            let lines = run_command(
                &mut app,
                "/item replace entity @s hotbar.2 from block 4 150 4 container.0",
            );
            assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Stone");
            assert_eq!(app.inventory.slots[2].id, BLOCK_STONE);
            assert_eq!(app.inventory.slots[2].count, 3);

            let lines = run_command(
                &mut app,
                "/item modify block 4 150 4 container.0 test:two",
            );
            assert_eq!(plain(&lines[0]), "Replaced a slot at 4, 150, 4 with Stone");
            let be = crate::world::block_entity::get((4, 150, 4)).unwrap();
            assert_eq!(be.slots()[0].count, 2);

            // `modify entity` + modifier inconnu.
            run_command(&mut app, "/item replace entity @s hotbar.3 with stone 5");
            let lines = run_command(&mut app, "/item modify entity @s hotbar.3 test:two");
            assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Stone");
            assert_eq!(app.inventory.slots[3].count, 2);
            let lines = run_command(
                &mut app,
                "/item modify entity @s hotbar.3 missing:mod",
            );
            assert_eq!(plain(&lines[0]), "Unknown item modifier: missing:mod");
            crate::world::block_entity::clear_registry();
        }
    }

    #[test]
    fn item_slots_de_monture() {
        let mut app = test_app();
        let mut rng = 7u32;
        app.mobs.push(Mob::new(
            MobKind::Horse,
            Vector3::new(10.5, 100.0, 8.5),
            &mut rng,
        ));
        let lines = run_command(
            &mut app,
            "/item replace entity @e[type=horse,limit=1] horse.saddle with saddle",
        );
        assert_eq!(plain(&lines[0]), "Replaced a slot on Horse with Saddle");
        assert!(app.mobs[0].horse_saddled);
        let lines = run_command(
            &mut app,
            "/item replace entity @e[type=horse,limit=1] horse.armor with diamond_horse_armor",
        );
        assert_eq!(
            plain(&lines[0]),
            "Replaced a slot on Horse with Diamond Horse Armor"
        );
        assert_eq!(
            app.mobs[0].variants.horse_armor,
            Some(crate::render::entity::variants::HorseArmor::Diamond)
        );
        // Coffre équin non équipé : `horse.0` inapplicable.
        let lines = run_command(
            &mut app,
            "/item replace entity @e[type=horse,limit=1] horse.0 with stone",
        );
        assert_eq!(
            plain(&lines[0]),
            "No targets accepted item Stone into slot 500"
        );
    }

    #[test]
    fn damage_vie_types_invulnerabilite_et_mobs() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/damage @s 5");
        assert_eq!(plain(&lines[0]), "Applied 5.0 damage to Player");
        assert_eq!(app.player_health.health, 15.0);

        // Pendant l'invulnérabilité : échec Vanilla.
        let lines = run_command(&mut app, "/damage @s 3");
        assert_eq!(
            plain(&lines[0]),
            "Target is invulnerable to the given damage type"
        );
        assert_eq!(app.player_health.health, 15.0);

        app.player_health.invulnerable = 0;
        app.player_health.health = 20.0;
        let lines = run_command(&mut app, "/damage @s 4 minecraft:magic");
        assert_eq!(plain(&lines[0]), "Applied 4.0 damage to Player");
        assert_eq!(app.player_health.health, 16.0);

        // `at` / `by` / `from` et types.
        app.player_health.invulnerable = 0;
        app.player_health.health = 20.0;
        let lines = run_command(
            &mut app,
            "/damage @s 1.5 minecraft:generic at 0 200 0",
        );
        assert_eq!(plain(&lines[0]), "Applied 1.5 damage to Player");
        assert_eq!(app.player_health.health, 18.5);
        app.player_health.invulnerable = 0;
        app.player_health.health = 20.0;
        let lines = run_command(
            &mut app,
            "/damage @s 2 minecraft:generic by @s from @s",
        );
        assert_eq!(plain(&lines[0]), "Applied 2.0 damage to Player");
        assert_eq!(app.player_health.health, 18.0);

        // Créatif : invulnérable sauf `bypasses_invulnerability`.
        app.player_health.invulnerable = 0;
        app.player_health.health = 20.0;
        app.set_game_mode(GameMode::Creative);
        let lines = run_command(&mut app, "/damage @s 5");
        assert_eq!(
            plain(&lines[0]),
            "Target is invulnerable to the given damage type"
        );
        assert_eq!(app.player_health.health, 20.0);
        let lines = run_command(&mut app, "/damage @s 5 minecraft:out_of_world");
        assert_eq!(plain(&lines[0]), "Applied 5.0 damage to Player");
        assert_eq!(app.player_health.health, 15.0);
        app.set_game_mode(GameMode::Survival);

        // Type de dégâts inconnu (parse).
        let lines = run_command(&mut app, "/damage @s 1 minecraft:nope");
        assert!(
            plain(&lines[0]).contains("Can't find element 'minecraft:nope' of type 'minecraft:damage_type'"),
            "{}",
            plain(&lines[0])
        );

        // Mort (sans totem) : écran de mort + message.
        app.player_health.invulnerable = 0;
        app.player_health.health = 2.0;
        app.dead = false;
        let lines = run_command(&mut app, "/damage @s 5");
        assert_eq!(plain(&lines[0]), "Applied 5.0 damage to Player");
        assert!(app.player_health.is_dead());
        assert!(app.dead);

        // Mobs : ciblage `@e[type=...,limit=1]`, santé et message.
        let mut rng = 11u32;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(12.5, 100.0, 8.5),
            &mut rng,
        ));
        let lines = run_command(&mut app, "/damage @e[type=zombie,limit=1] 5");
        assert_eq!(plain(&lines[0]), "Applied 5.0 damage to Zombie");
        // 5 bruts ; Zombie `ARMOR` 2 → 4,92 nets.
        assert!((app.mobs[0].health - 15.08).abs() < 1e-4, "{}", app.mobs[0].health);
        let lines = run_command(&mut app, "/damage @e[type=zombie] 5");
        assert_eq!(
            plain(&lines[0]),
            "Only one entity is allowed, but the provided selector allows more than one"
        );
        // Hors fenêtre d'invulnérabilité de 10 ticks du coup précédent.
        app.mobs[0].invulnerable_time = 0;
        let lines = run_command(
            &mut app,
            "/damage @e[type=zombie,limit=1] 1 minecraft:player_attack by @s",
        );
        assert_eq!(plain(&lines[0]), "Applied 1.0 damage to Zombie");
        // 1 brut ; Zombie `ARMOR` 2 → 0,94 net → 15,08 − 0,94 = 14,14.
        assert!((app.mobs[0].health - 14.14).abs() < 1e-4, "{}", app.mobs[0].health);
        assert!(app.mobs[0].hurt_by_player);
    }

    #[test]
    fn ride_monture_demontage_et_erreurs() {
        use crate::world::vehicle::{Boat, BoatKind, VehicleRef};
        let mut app = test_app();
        app.worlds
            .boats
            .push(Boat::new(BoatKind::Oak, Vector3::new(8.5, 100.0, 8.5)));

        let lines = run_command(&mut app, "/ride @s mount @e[type=boat,limit=1]");
        assert_eq!(plain(&lines[0]), "Player started riding Oak Boat");
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Boat(0)));
        assert_eq!(app.worlds.boats[0].passengers[0], Some(0));

        let lines = run_command(&mut app, "/ride @s mount @e[type=boat,limit=1]");
        assert_eq!(plain(&lines[0]), "Player is already riding Oak Boat");
        let lines = run_command(&mut app, "/ride @s mount @s");
        assert_eq!(plain(&lines[0]), "Player is already riding Oak Boat");

        let lines = run_command(&mut app, "/ride @s dismount");
        assert_eq!(plain(&lines[0]), "Player stopped riding Oak Boat");
        assert!(app.player.unwrap().riding.is_none());
        assert_eq!(app.worlds.boats[0].passengers[0], None);
        let lines = run_command(&mut app, "/ride @s dismount");
        assert_eq!(plain(&lines[0]), "Player is not riding any vehicle");

        let lines = run_command(&mut app, "/ride @s mount @s");
        assert_eq!(plain(&lines[0]), "Players can't be ridden");

        // Cheval (mob équin) : `VehicleRef::Horse`.
        let mut rng = 5u32;
        app.mobs.push(Mob::new(
            MobKind::Horse,
            Vector3::new(6.5, 100.0, 8.5),
            &mut rng,
        ));
        let lines = run_command(&mut app, "/ride @s mount @e[type=horse,limit=1]");
        assert_eq!(plain(&lines[0]), "Player started riding Horse");
        assert_eq!(app.player.unwrap().riding, Some(VehicleRef::Horse(0)));
        let lines = run_command(&mut app, "/ride @s dismount");
        assert_eq!(plain(&lines[0]), "Player stopped riding Horse");
        assert!(app.player.unwrap().riding.is_none());

        // Mob sur mob (`ai.riding`) + cycle + passager déjà monté.
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(2.5, 100.0, 8.5),
            &mut rng,
        ));
        app.mobs.push(Mob::new(
            MobKind::Pig,
            Vector3::new(3.5, 100.0, 8.5),
            &mut rng,
        ));
        let lines = run_command(
            &mut app,
            "/ride @e[type=pig,limit=1] mount @e[type=cow,limit=1]",
        );
        assert_eq!(plain(&lines[0]), "Pig started riding Cow");
        assert_eq!(app.mobs[2].ai.riding, Some(1));
        let lines = run_command(
            &mut app,
            "/ride @e[type=pig,limit=1] mount @e[type=cow,limit=1]",
        );
        assert_eq!(plain(&lines[0]), "Pig is already riding Cow");
        let lines = run_command(
            &mut app,
            "/ride @e[type=cow,limit=1] mount @e[type=pig,limit=1]",
        );
        assert_eq!(
            plain(&lines[0]),
            "Can't mount entity on itself or any of its passengers"
        );
        let lines = run_command(&mut app, "/ride @e[type=cow,limit=1] mount @e[type=cow,limit=1]");
        assert_eq!(
            plain(&lines[0]),
            "Can't mount entity on itself or any of its passengers"
        );
        let lines = run_command(&mut app, "/ride @e[type=pig,limit=1] dismount");
        assert_eq!(plain(&lines[0]), "Pig stopped riding Cow");
        assert!(app.mobs[2].ai.riding.is_none());
        let lines = run_command(&mut app, "/ride @e[type=pig,limit=1] dismount");
        assert_eq!(plain(&lines[0]), "Pig is not riding any vehicle");

        // Mob passager d'un bateau.
        let lines = run_command(
            &mut app,
            "/ride @e[type=pig,limit=1] mount @e[type=boat,limit=1]",
        );
        assert_eq!(plain(&lines[0]), "Pig started riding Oak Boat");
        let pig_id = 3u32;
        assert!(app.worlds.boats[0]
            .passengers
            .iter()
            .any(|p| *p == Some(pig_id)));
        let lines = run_command(&mut app, "/ride @e[type=pig,limit=1] dismount");
        assert_eq!(plain(&lines[0]), "Pig stopped riding Oak Boat");
        assert!(app.worlds.boats[0]
            .passengers
            .iter()
            .all(|p| *p != Some(pig_id)));

        // Sélection multiple interdite (`EntityArgument.entity()`).
        let lines = run_command(&mut app, "/ride @e mount @e[type=boat,limit=1]");
        assert_eq!(
            plain(&lines[0]),
            "Only one entity is allowed, but the provided selector allows more than one"
        );
    }

    #[test]
    fn schedule_fonction_differee_append_replace_clear_et_tags() {
        let mut app = test_app();
        {
            let mut world = app.world.lock().unwrap();
            world.data_packs.add_function(
                "demo:once",
                vec!["scoreboard objectives add from_sched dummy".to_string()],
            );
            world.data_packs.add_function(
                "demo:other",
                vec!["scoreboard objectives add from_sched2 dummy".to_string()],
            );
            world.data_packs.tags.insert(
                "demo:functions/group".to_string(),
                vec!["demo:once".to_string(), "demo:other".to_string()],
            );
        }

        let lines = run_command(&mut app, "/schedule function demo:once 0t");
        assert_eq!(plain(&lines[0]), "Can't schedule for current tick");
        let lines = run_command(&mut app, "/schedule function demo:missing 1t");
        assert_eq!(plain(&lines[0]), "Unknown function demo:missing");
        let lines = run_command(&mut app, "/schedule function #demo:missing 1t");
        assert_eq!(plain(&lines[0]), "Unknown function tag 'demo:missing'");

        let lines = run_command(&mut app, "/schedule function demo:once 2t");
        assert!(
            plain(&lines[0]).starts_with("Scheduled function 'demo:once' in 2 tick(s) at gametime 2"),
            "{}",
            plain(&lines[0])
        );
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.data_packs.scheduled_functions.len(), 1);
            assert_eq!(world.data_packs.scheduled_functions[0].due_tick, 2);
        }
        // Tick 1 : pas encore échu.
        {
            let mut world = app.world.lock().unwrap();
            world.tick();
            assert!(world.drain_pending_commands(16).is_empty());
        }
        // Tick 2 : la fonction est dépliée et exécutable.
        let pending = {
            let mut world = app.world.lock().unwrap();
            world.tick();
            world.drain_pending_commands(16)
        };
        assert_eq!(pending.len(), 1);
        assert_eq!(
            pending[0].source,
            crate::world::command_block::CommandSource::Function
        );
        assert!(run_command_silent(&mut app, &pending[0].command));
        assert!(app.world.lock().unwrap().scoreboard.objective("from_sched").is_some());

        // append / replace / clear.
        run_command(&mut app, "/schedule function demo:once 2t");
        run_command(&mut app, "/schedule function demo:once 4t append");
        {
            let world = app.world.lock().unwrap();
            let dues: Vec<i64> = world
                .data_packs
                .scheduled_functions
                .iter()
                .map(|e| e.due_tick)
                .collect();
            assert_eq!(dues, vec![world.ticks.now() as i64 + 2, world.ticks.now() as i64 + 4]);
        }
        let lines = run_command(&mut app, "/schedule clear demo:once");
        assert_eq!(plain(&lines[0]), "Removed 2 schedule(s) with id demo:once");
        let lines = run_command(&mut app, "/schedule clear demo:once");
        assert_eq!(plain(&lines[0]), "No schedules with id demo:once");

        run_command(&mut app, "/schedule function demo:once 2t");
        run_command(&mut app, "/schedule function demo:once 5t replace");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.data_packs.scheduled_functions.len(), 1);
            assert_eq!(
                world.data_packs.scheduled_functions[0].due_tick,
                world.ticks.now() as i64 + 5
            );
        }
        run_command(&mut app, "/schedule clear demo:once");

        // Tag de fonctions planifié (et inversement `#tag` via `/function`).
        let lines = run_command(&mut app, "/schedule function #demo:group 1t");
        assert_eq!(
            plain(&lines[0]),
            format!(
                "Scheduled tag 'demo:group' in 1 ticks at gametime {}",
                {
                    let world = app.world.lock().unwrap();
                    world.ticks.now() as i64 + 1
                }
            )
        );
        let pending = {
            let mut world = app.world.lock().unwrap();
            world.tick();
            world.drain_pending_commands(16)
        };
        assert_eq!(pending.len(), 2);
        for command in &pending {
            let _ = run_command_silent(&mut app, &command.command);
        }
        {
            let world = app.world.lock().unwrap();
            assert!(world.scoreboard.objective("from_sched").is_some());
            assert!(world.scoreboard.objective("from_sched2").is_some());
        }
    }

    #[test]
    fn say_me_msg_et_list() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/say Bonjour @s et @p");
        assert_eq!(plain(&lines[0]), "[Player] Bonjour Player et Player");

        let lines = run_command(&mut app, "/me danse");
        assert_eq!(plain(&lines[0]), "* Player danse");

        let lines = run_command(&mut app, "/msg Player coucou @s");
        assert_eq!(lines.len(), 2, "sortant + entrant : {:?}", text(&lines));
        assert_eq!(plain(&lines[0]), "You whisper to Player: coucou Player");
        assert_eq!(plain(&lines[1]), "Player whispers to you: coucou Player");
        assert_eq!(lines[0].color, Some(components::GRAY));
        assert_eq!(lines[1].color, Some(components::GRAY));

        let lines = run_command(&mut app, "/tell @s test");
        assert_eq!(plain(&lines[1]), "Player whispers to you: test");
        let lines = run_command(&mut app, "/w Bob test");
        assert!(text(&lines).contains("No player was found"));

        let lines = run_command(&mut app, "/list");
        assert_eq!(
            plain(&lines[0]),
            "There are 1 of a max of 8 players online: Player"
        );
        let lines = run_command(&mut app, "/list uuids");
        assert!(
            plain(&lines[0]).contains("Player (") && plain(&lines[0]).contains(")"),
            "{}",
            plain(&lines[0])
        );
    }

    #[test]
    fn trigger_et_scoreboard_enable() {
        let mut app = test_app();
        run_command(&mut app, "/scoreboard objectives add t trigger");
        run_command(&mut app, "/scoreboard objectives add d dummy");

        // Non armé : le score n'existe pas encore.
        let lines = run_command(&mut app, "/trigger t");
        assert_eq!(plain(&lines[0]), "You cannot trigger this objective yet");

        let lines = run_command(&mut app, "/scoreboard players enable @s t");
        assert_eq!(plain(&lines[0]), "Enabled trigger t for Player");

        let lines = run_command(&mut app, "/trigger t");
        assert_eq!(plain(&lines[0]), "Triggered t");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.scoreboard.get_score("t", "Player"), Some(1));
            assert_eq!(world.scoreboard.score_locked("t", "Player"), Some(true));
        }
        // Re-verrouillé : il faut ré-armer.
        let lines = run_command(&mut app, "/trigger t");
        assert_eq!(plain(&lines[0]), "You cannot trigger this objective yet");
        run_command(&mut app, "/scoreboard players enable @s t");
        let lines = run_command(&mut app, "/trigger t add 5");
        assert_eq!(plain(&lines[0]), "Triggered t (added 5 to value)");
        run_command(&mut app, "/scoreboard players enable @s t");
        let lines = run_command(&mut app, "/trigger t set 10");
        assert_eq!(plain(&lines[0]), "Triggered t (set value to 10)");
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.scoreboard.get_score("t", "Player"), Some(10));
        }
        // Objectif non trigger : refusé.
        let lines = run_command(&mut app, "/scoreboard players enable @s d");
        assert_eq!(
            plain(&lines[0]),
            "Enable only works on trigger-objectives"
        );
        let lines = run_command(&mut app, "/trigger d");
        assert_eq!(
            plain(&lines[0]),
            "You can only trigger objectives that are 'trigger' type"
        );
        // Déjà déverrouillé : échec de `enable`.
        run_command(&mut app, "/scoreboard players enable @s t");
        let lines = run_command(&mut app, "/scoreboard players enable @s t");
        assert_eq!(
            plain(&lines[0]),
            "Nothing changed. That trigger is already enabled"
        );
    }

    #[test]
    fn recipe_give_take_et_ids() {
        use crate::container::recipe_book;
        recipe_book::reset_session();
        let mut app = test_app();
        assert!(crate::minecraft_data::recipe_by_id("minecraft:stick").is_some());
        assert!(crate::minecraft_data::recipe_by_id("stick").is_some());
        assert!(crate::minecraft_data::recipe_by_id("minecraft:not_a_recipe").is_none());

        let lines = run_command(&mut app, "/recipe give @s minecraft:stick");
        assert!(
            plain(&lines[0]).starts_with("Unlocked 1 recipes for Player"),
            "{}",
            plain(&lines[0])
        );
        let stick = crate::minecraft_data::recipe_by_id("stick").unwrap();
        assert!(recipe_book::is_known(stick));
        // Déjà connue : aucune nouvelle recette.
        let lines = run_command(&mut app, "/recipe give @s minecraft:stick");
        assert_eq!(plain(&lines[0]), "No new recipes were learned");

        let lines = run_command(&mut app, "/recipe take @s stick");
        assert!(
            plain(&lines[0]).starts_with("Took 1 recipes from Player"),
            "{}",
            plain(&lines[0])
        );
        assert!(!recipe_book::is_known(stick));
        let lines = run_command(&mut app, "/recipe take @s stick");
        assert_eq!(plain(&lines[0]), "No recipes could be forgotten");

        let lines = run_command(&mut app, "/recipe give @s nope:nope");
        assert_eq!(plain(&lines[0]), "Unknown recipe: nope:nope");

        // `*` donne puis oublie toutes les recettes du livre.
        let total = crate::minecraft_data::book_recipes().len();
        let lines = run_command(&mut app, "/recipe give @s *");
        assert_eq!(
            plain(&lines[0]),
            format!("Unlocked {} recipes for Player", total)
        );
        assert!(recipe_book::known_count() > 0);
        let lines = run_command(&mut app, "/recipe take @s *");
        assert_eq!(
            plain(&lines[0]),
            format!("Took {} recipes from Player", total)
        );
        assert_eq!(recipe_book::known_count(), 0);
        recipe_book::reset_session();
    }

    #[test]
    fn execute_summon_on_owner_et_if_predicate() {
        let mut app = test_app();
        // `summon` : fork sur le mob créé (`@s` = cow).
        let lines = run_command(
            &mut app,
            "/execute summon minecraft:cow run item replace entity @s weapon.mainhand with stone",
        );
        assert_eq!(plain(&lines[0]), "Replaced a slot on Cow with Stone");
        assert_eq!(app.mobs.len(), 1);
        assert_eq!(app.mobs[0].kind, MobKind::Cow);
        assert_eq!(app.mobs[0].equipment.main_hand.stack.id, BLOCK_STONE);
        let lines = run_command(
            &mut app,
            "/execute summon minecraft:not_a_mob run seed",
        );
        assert_eq!(plain(&lines[0]), "Unable to summon entity");

        // `on owner` : loup apprivoisé par le joueur local.
        let mut rng = 13u32;
        let mut wolf = Mob::new(
            MobKind::Wolf,
            Vector3::new(10.5, 100.0, 8.5),
            &mut rng,
        );
        wolf.tame = true;
        wolf.owner = Some(crate::entity::villager::LOCAL_PLAYER_UUID);
        app.mobs.push(wolf);
        let lines = run_command(
            &mut app,
            "/execute as @e[type=wolf] on owner run item replace entity @s hotbar.4 with stick",
        );
        assert_eq!(plain(&lines[0]), "Replaced a slot on Player with Stick");
        assert_eq!(
            app.inventory.slots[4].id,
            crate::minecraft_data::item_id_by_name("stick").unwrap() as u16
        );
        // Sans propriétaire : fork vide, silence.
        app.mobs[1].owner = None;
        let lines = run_command(
            &mut app,
            "/execute as @e[type=wolf] on owner run item replace entity @s hotbar.4 with dirt",
        );
        assert!(lines.is_empty());
        assert_eq!(app.inventory.slots[4].id, crate::minecraft_data::item_id_by_name("stick").unwrap() as u16);

        // `if predicate` : chargement et évaluation par le moteur de prédicats.
        {
            let mut world = app.world.lock().unwrap();
            world.data_packs.predicates.insert(
                "demo:dim".to_string(),
                serde_json::json!({
                    "condition": "minecraft:location_check",
                    "predicate": {"dimension": "minecraft:overworld"}
                }),
            );
            world.data_packs.predicates.insert(
                "demo:false".to_string(),
                serde_json::json!({
                    "condition": "minecraft:location_check",
                    "predicate": {"dimension": "minecraft:the_nether"}
                }),
            );
            world.data_packs.predicates.insert(
                "demo:entity".to_string(),
                serde_json::json!({
                    "condition": "minecraft:entity_properties",
                    "entity": "this",
                    "predicate": {"type": "minecraft:player"}
                }),
            );
            world.data_packs.predicates.insert(
                "demo:bad".to_string(),
                serde_json::json!({
                    "condition": "minecraft:location_check",
                    "predicate": {"unknown_field": 1}
                }),
            );
            world.data_packs.predicates.insert(
                "demo:unsupported".to_string(),
                serde_json::json!({"condition": "minecraft:weather_check", "raining": true}),
            );
            world.data_packs.predicates.insert(
                "demo:all".to_string(),
                serde_json::json!([
                    {"condition": "minecraft:location_check", "predicate": {"dimension": "minecraft:overworld"}},
                    {"condition": "minecraft:entity_properties", "entity": "this", "predicate": {"type": "minecraft:player"}}
                ]),
            );
        }
        let lines = run_command(&mut app, "/execute if predicate demo:dim");
        assert_eq!(plain(&lines[0]), "Test passed");
        let lines = run_command(&mut app, "/execute if predicate demo:entity");
        assert_eq!(plain(&lines[0]), "Test passed");
        let lines = run_command(&mut app, "/execute if predicate demo:all");
        assert_eq!(plain(&lines[0]), "Test passed");
        let lines = run_command(&mut app, "/execute if predicate demo:false");
        assert_eq!(plain(&lines[0]), "Test failed");
        let lines = run_command(&mut app, "/execute unless predicate demo:false");
        assert_eq!(plain(&lines[0]), "Test passed");
        let lines = run_command(&mut app, "/execute if predicate demo:bad");
        assert_eq!(plain(&lines[0]), "Test failed");
        let lines = run_command(&mut app, "/execute if predicate demo:unsupported");
        assert_eq!(plain(&lines[0]), "Test failed");
        let lines = run_command(&mut app, "/execute if predicate demo:missing");
        assert_eq!(plain(&lines[0]), "Unknown predicate: demo:missing");
        // `run` avec condition fausse : silencieux, commande non exécutée.
        let lines = run_command(
            &mut app,
            "/execute if predicate demo:false run item replace entity @s hotbar.4 with dirt",
        );
        assert!(lines.is_empty());
        assert_eq!(
            app.inventory.slots[4].id,
            crate::minecraft_data::item_id_by_name("stick").unwrap() as u16
        );
    }


    #[test]
    fn defaultgamemode_et_stopsound_commandes() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/defaultgamemode creative");
        assert_eq!(app.game_mode, GameMode::Creative);
        assert_eq!(text(&lines), "The default game mode is now Creative Mode");
        // Mode inchangé : message toujours émis, compteur nul.
        let lines = run_command(&mut app, "/defaultgamemode creative");
        assert_eq!(text(&lines), "The default game mode is now Creative Mode");
        assert!(!run_command_silent(&mut app, "/defaultgamemode creative"));

        // `/stopsound` : quatre formes + source.
        let lines = run_command(&mut app, "/stopsound @s");
        assert_eq!(text(&lines), "Stopped all sounds");
        let lines = run_command(&mut app, "/stopsound @a block");
        assert_eq!(text(&lines), "Stopped all 'block' sounds");
        let lines = run_command(&mut app, "/stopsound @s record minecraft:music_disc.cat");
        assert_eq!(
            text(&lines),
            "Stopped sound 'minecraft:music_disc.cat' on source 'record'"
        );
        let lines = run_command(&mut app, "/stopsound @p * entity.cow.ambient");
        assert_eq!(
            text(&lines),
            "Stopped sound 'minecraft:entity.cow.ambient'"
        );
        // Cible non-joueur / inconnue : erreur Vanilla.
        let lines = run_command(&mut app, "/stopsound @e");
        assert!(text(&lines).contains("No player was found"), "{}", text(&lines));
        let lines = run_command(&mut app, "/stopsound Bob");
        assert!(text(&lines).contains("No player was found"), "{}", text(&lines));
        // Catégorie inconnue : refusée au parse.
        let lines = run_command(&mut app, "/stopsound @s bogus");
        assert!(!lines.is_empty());
    }

    /// `/spectate [<target> [<player>]]` (`SpectateCommand`) : erreurs
    /// (auto-spectateur, mode non spectateur, cible `player` non joueur),
    /// démarrage/arrêt de la caméra et détachement en quittant le mode.
    #[test]
    fn spectate_cible_et_arret() {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        let mut app = test_app();
        let mut rng = 5u32;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(4.0, 100.0, 4.0),
            &mut rng,
        ));
        // Hors mode spectateur : erreur Vanilla.
        let lines = run_command(&mut app, "/spectate @e[type=zombie,limit=1]");
        assert!(
            text(&lines).contains("Player is not in spectator mode"),
            "{}",
            text(&lines)
        );
        assert!(app.spectate_target.is_none());
        // En spectateur, se cibler soi-même est refusé.
        run_command(&mut app, "/gamemode spectator");
        let lines = run_command(&mut app, "/spectate @s");
        assert!(text(&lines).contains("Cannot spectate yourself"), "{}", text(&lines));
        // `player` explicite doit être un joueur.
        let lines = run_command(&mut app, "/spectate @e[type=zombie,limit=1] @e[type=zombie,limit=1]");
        assert!(text(&lines).contains("No player was found"), "{}", text(&lines));
        // Cible zombie : caméra attachée à l'entité.
        let lines = run_command(&mut app, "/spectate @e[type=zombie,limit=1] Player");
        let started = text(&lines);
        assert!(started.contains("spectating Zombie"), "{started}");
        assert_eq!(
            app.spectate_target,
            Some(super::super::dispatcher::CommandEntity::Mob(0))
        );
        // Sans cible : détachement (avec ou sans `player`).
        let lines = run_command(&mut app, "/spectate");
        let stopped = text(&lines);
        assert!(
            stopped.contains("Stopped spectating") || stopped.contains("No longer spectating"),
            "{stopped}"
        );
        assert!(app.spectate_target.is_none());
        run_command(&mut app, "/spectate @e[type=zombie,limit=1]");
        assert!(app.spectate_target.is_some());
        // Quitter le mode spectateur détache la caméra.
        run_command(&mut app, "/gamemode creative");
        assert!(app.spectate_target.is_none());
    }

    fn flat_spread_world(app: &App) {
        let mut world = app.world.lock().unwrap();
        for x in -8i32..32 {
            for z in -8i32..32 {
                world.get_or_create_chunk(x.div_euclid(16), z.div_euclid(16));
            }
        }
        for x in -8i32..32 {
            for z in -8i32..32 {
                world.set_block_world(x, 90, z, BLOCK_STONE);
                for y in 91..=112 {
                    world.set_block_world(x, y, z, crate::world::chunk::BLOCK_AIR);
                }
            }
        }
    }

    #[test]
    fn spreadplayers_teleporte_joueur_et_mobs_sur_bloc_sur() {
        let mut app = test_app();
        flat_spread_world(&app);
        let lines = run_command(&mut app, "/spreadplayers 8 8 2 4 under 95 false @a");
        let msg = text(&lines);
        assert!(
            msg.contains("Spread 1 player(s) around 8.5, 8.5 with an average distance of 0.00 blocks apart"),
            "{msg}"
        );
        let p = app.player.unwrap();
        assert_eq!(p.position.y, 91.0, "spawnY au-dessus du bloc de pierre (y=90)");
        assert_eq!(p.position.x.fract(), 0.5);
        assert_eq!(p.position.z.fract(), 0.5);
        assert!((0.5..=15.5).contains(&p.position.x));
        assert!((0.5..=15.5).contains(&p.position.z));

        // Deux zombies : positions distinctes dans le carré [3, 13]², y=91.
        let mut rng = 99u32;
        for _ in 0..2 {
            app.mobs.push(crate::entity::mob::Mob::new(
                crate::entity::registry::MobKind::Zombie,
                Vector3::new(0.0, 91.0, 0.0),
                &mut rng,
            ));
        }
        // `@e[type=zombie]` (les deux zombies uniquement).
        let lines = run_command(&mut app, "/spreadplayers 8 8 3 5 under 95 false @e[type=zombie]");
        let msg = text(&lines);
        assert!(msg.contains("Spread 2 player(s) around 8.5, 8.5"), "{msg}");
        let positions: Vec<_> = app.mobs.iter().map(|m| m.position).collect();
        for m in &app.mobs {
            assert_eq!(m.position.y, 91.0);
            assert!((3.5..=13.5).contains(&m.position.x));
            assert!((3.5..=13.5).contains(&m.position.z));
            assert_eq!(m.position.x.fract(), 0.5);
            assert_eq!(m.position.z.fract(), 0.5);
            assert_eq!(m.velocity, Vector3::new(0.0, 0.0, 0.0));
        }
        let dist = ((positions[0].x - positions[1].x).powi(2)
            + (positions[0].z - positions[1].z).powi(2))
            .sqrt();
        assert!(dist >= 3.0 - 1e-6, "distance finale >= spreadDistance : {dist}");

        // `respectTeams` : le joueur dans une équipe et les zombies sans
        // équipe forment deux groupes distincts (les zombies partagent une
        // position, le joueur en a une autre).
        run_command(&mut app, "/team add rouge");
        run_command(&mut app, "/team join rouge Player");
        let lines = run_command(&mut app, "/spreadplayers 8 8 3 5 under 95 true @e");
        let msg = text(&lines);
        assert!(msg.contains("Spread 2 team(s) around 8.5, 8.5"), "{msg}");
        assert_eq!(app.mobs[0].position.x, app.mobs[1].position.x);
        assert_eq!(app.mobs[0].position.z, app.mobs[1].position.z);
        let p = app.player.unwrap();
        assert!(
            p.position.x != app.mobs[0].position.x
                || p.position.z != app.mobs[0].position.z
        );

        // `maxHeight` invalide.
        let lines = run_command(&mut app, "/spreadplayers 8 8 2 4 under -1 false @a");
        assert!(text(&lines).contains("Invalid maxHeight"), "{}", text(&lines));

        // Espace insuffisant : 2 entités ne peuvent pas s'écarter de 50 dans
        // un carré de rayon 1 → 10 000 itérations puis erreur Vanilla.
        let lines = run_command(&mut app, "/spreadplayers 8 8 50 1 under 95 false @e[type=zombie]");
        let msg = text(&lines);
        assert!(
            msg.contains("Could not spread 2 entity/entities"),
            "{msg}"
        );
    }

    // ── /datapack (DataPackCommand) ─────────────────────────────────────────

    fn write_dp_pack(root: &std::path::Path, name: &str, function: &str, body: &str) {
        let pack = root.join("datapacks").join(name);
        std::fs::create_dir_all(pack.join("data/demo/functions")).unwrap();
        std::fs::write(
            pack.join("pack.mcmeta"),
            r#"{"pack":{"pack_format":15,"description":"Test"}}"#,
        )
        .unwrap();
        std::fs::write(
            pack.join("data/demo/functions").join(function),
            body,
        )
        .unwrap();
    }

    #[test]
    fn datapack_list_enable_disable_ordre_et_suggestions() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = format!("__test_datapack_cmd_{}_{}", std::process::id(), {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        });
        let root = crate::saves::world_path(&dir);
        std::fs::create_dir_all(&root).unwrap();
        write_dp_pack(&root, "PackA", "a.mcfunction", "say A\n");
        write_dp_pack(&root, "PackB", "b.mcfunction", "say B\n");
        let save = crate::saves::WorldSave {
            dir: dir.clone(),
            path: root.clone(),
            data_packs: vec!["vanilla".to_string()],
            ..Default::default()
        };
        crate::saves::write(&save).unwrap();

        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world_saves = vec![save];
        app.worlds.data_packs = vec!["vanilla".to_string()];

        // `list available` liste les deux dossiers en `file/<nom>`.
        let lines = run_command(&mut app, "/datapack list available");
        let msg = text(&lines);
        assert!(msg.contains("2 data pack(s) available"), "{msg}");
        assert!(msg.contains("file/PackA") && msg.contains("file/PackB"), "{msg}");
        assert_eq!(
            suggestions_for_app(&mut app, "/datapack enable file/").1,
            vec!["\"file/PackA\"".to_string(), "\"file/PackB\"".to_string()]
        );

        // `enable file/PackA` : ajout en fin (haute priorité), fonction
        // rechargée dans le `DataPackRegistry`, `level.json` mis à jour.
        let lines = run_command(&mut app, "/datapack enable \"file/PackA\"");
        assert!(
            text(&lines).contains("Enabling data pack [file/PackA]"),
            "{}",
            text(&lines)
        );
        assert_eq!(
            app.worlds.data_packs,
            vec!["vanilla".to_string(), "file/PackA".to_string()]
        );
        assert!(app
            .world
            .lock()
            .unwrap()
            .data_packs
            .get_function("demo:a")
            .is_some());
        let persisted = crate::saves::list()
            .into_iter()
            .find(|s| s.dir == dir)
            .expect("level.json relu");
        assert_eq!(
            persisted.data_packs,
            vec!["vanilla".to_string(), "file/PackA".to_string()]
        );
        let lines = run_command(&mut app, "/datapack list enabled");
        let msg = text(&lines);
        assert!(msg.contains("2 data pack(s) enabled"), "{msg}");
        assert!(msg.contains("vanilla") && msg.contains("file/PackA"), "{msg}");

        // Déjà activé / inconnu.
        let lines = run_command(&mut app, "/datapack enable \"file/PackA\"");
        assert!(text(&lines).contains("already enabled"), "{}", text(&lines));
        let lines = run_command(&mut app, "/datapack enable \"file/Absent\"");
        assert!(text(&lines).contains("Unknown data pack 'file/Absent'"), "{}", text(&lines));

        // Suggestions : `disable` montre les packs sélectionnés, `enable`
        // seulement les packs disponibles.
        let disable_sugg = suggestions_for_app(&mut app, "/datapack disable ").1;
        assert!(disable_sugg.contains(&"\"file/PackA\"".to_string()));
        assert!(disable_sugg.contains(&"vanilla".to_string()));
        let enable_sugg = suggestions_for_app(&mut app, "/datapack enable file/").1;
        assert_eq!(enable_sugg, vec!["\"file/PackB\"".to_string()]);

        // Ordre : `first`, `after`, `before`.
        run_command(&mut app, "/datapack enable \"file/PackB\" first");
        assert_eq!(
            app.worlds.data_packs,
            vec![
                "file/PackB".to_string(),
                "vanilla".to_string(),
                "file/PackA".to_string()
            ]
        );
        run_command(&mut app, "/datapack disable \"file/PackB\"");
        run_command(&mut app, "/datapack disable \"file/PackA\"");
        run_command(&mut app, "/datapack enable \"file/PackA\"");
        run_command(&mut app, "/datapack enable \"file/PackB\" after \"file/PackA\"");
        assert_eq!(
            app.worlds.data_packs,
            vec![
                "vanilla".to_string(),
                "file/PackA".to_string(),
                "file/PackB".to_string()
            ]
        );
        run_command(&mut app, "/datapack disable \"file/PackB\"");
        run_command(&mut app, "/datapack enable \"file/PackB\" before \"file/PackA\"");
        assert_eq!(
            app.worlds.data_packs,
            vec![
                "vanilla".to_string(),
                "file/PackB".to_string(),
                "file/PackA".to_string()
            ]
        );

        // `disable` retire le pack et sa fonction du registre.
        let lines = run_command(&mut app, "/datapack disable \"file/PackA\"");
        assert!(
            text(&lines).contains("Disabling data pack [file/PackA]"),
            "{}",
            text(&lines)
        );
        assert!(app
            .world
            .lock()
            .unwrap()
            .data_packs
            .get_function("demo:a")
            .is_none());
        let lines = run_command(&mut app, "/datapack disable \"file/PackA\"");
        assert!(text(&lines).contains("is not enabled"), "{}", text(&lines));
        run_command(&mut app, "/datapack disable \"file/PackB\"");
        let lines = run_command(&mut app, "/datapack enable \"file/PackB\" after \"file/PackA\"");
        assert!(text(&lines).contains("is not enabled"), "{}", text(&lines));

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod attribute_command_tests {
    use super::*;
    use crate::entity::attributes::{Attribute, AttributeModifier, Operation};
    use crate::entity::mob::Mob;
    use crate::entity::registry::MobKind;
    use crate::physics::PlayerPhysics;
    use cgmath::{Point3, Vector3};

    fn app_with_zombie() -> App {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let mut app = App::new();
        app.audio = None;
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 100.0, 8.5)));
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(0, 0);
        }
        let mut rng = 0x1234_5678u32;
        app.mobs.push(Mob::new(
            MobKind::Zombie,
            Vector3::new(10.0, 100.0, 8.5),
            &mut rng,
        ));
        app
    }

    fn plain(lines: &[crate::chatscreen::ChatLine]) -> String {
        use crate::command::components::{parse_legacy_spans, to_plain_text};
        lines
            .iter()
            .map(|l| to_plain_text(&parse_legacy_spans(&l.text)))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn attribute_joueur_get_base_modificateur_et_echelle() {
        let mut app = app_with_zombie();
        let lines = run_command_outcome(&mut app, "/attribute @s minecraft:generic.max_health get");
        assert_eq!(
            plain(&lines.1),
            "Value of attribute Max Health for entity Player is 20.0"
        );
        assert_eq!(lines.0, 20, "compteur (int)(20.0 × 1.0)");

        // Échelle : `get 2` → message 20.0, retour 40.
        let lines =
            run_command_outcome(&mut app, "/attribute @s minecraft:generic.max_health get 2");
        assert!(plain(&lines.1).ends_with("is 20.0"), "{}", plain(&lines.1));
        assert_eq!(lines.0, 40);

        // base get / base set.
        let lines = run_command_outcome(
            &mut app,
            "/attribute @s minecraft:generic.max_health base get 0.5",
        );
        assert_eq!(
            plain(&lines.1),
            "Base value of attribute Max Health for entity Player is 20.0"
        );
        assert_eq!(lines.0, 10);
        let lines = run_command_outcome(
            &mut app,
            "/attribute @s minecraft:generic.max_health base set 40",
        );
        assert_eq!(
            plain(&lines.1),
            "Base value for attribute Max Health for entity Player set to 40.0"
        );
        assert_eq!(lines.0, 1);
        assert_eq!(app.player_health.max_health(), 40.0);
        let lines = run_command_outcome(&mut app, "/attribute @s minecraft:generic.max_health get");
        assert_eq!(
            plain(&lines.1),
            "Value of attribute Max Health for entity Player is 40.0"
        );

        // Modificateur MULTIPLY_TOTAL 0.5 → 40 × 1.5 = 60.
        let uuid = "dd12be42-52a9-4a91-a8a1-11c01849e498";
        let lines = run_command_outcome(
            &mut app,
            &format!(
                "/attribute @s minecraft:generic.max_health modifier add {uuid} \"bonus\" 0.5 multiply"
            ),
        );
        assert_eq!(
            plain(&lines.1),
            format!("Added modifier {uuid} to attribute Max Health for entity Player")
        );
        assert_eq!(lines.0, 1);
        let lines = run_command_outcome(&mut app, "/attribute @s minecraft:generic.max_health get");
        assert!(plain(&lines.1).ends_with("is 60.0"), "{}", plain(&lines.1));
        assert_eq!(app.player_health.max_health(), 60.0);

        // Doublon refusé.
        let lines = run_command_outcome(
            &mut app,
            &format!(
                "/attribute @s minecraft:generic.max_health modifier add {uuid} \"bonus\" 0.5 multiply"
            ),
        );
        assert_eq!(
            plain(&lines.1),
            format!(
                "Modifier {uuid} is already present on attribute Max Health for entity Player"
            )
        );
        assert_eq!(lines.0, 0);

        // value get.
        let lines = run_command_outcome(
            &mut app,
            &format!(
                "/attribute @s minecraft:generic.max_health value get {uuid} 2"
            ),
        );
        assert_eq!(
            plain(&lines.1),
            format!(
                "Value of modifier {uuid} on attribute Max Health for entity Player is 0.5"
            )
        );
        assert_eq!(lines.0, 1);

        // Suppression puis erreur « no modifier ».
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute @s minecraft:generic.max_health modifier remove {uuid}"),
        );
        assert_eq!(
            plain(&lines.1),
            format!("Removed modifier {uuid} from attribute Max Health for entity Player")
        );
        assert_eq!(app.player_health.max_health(), 40.0);
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute @s minecraft:generic.max_health modifier remove {uuid}"),
        );
        assert_eq!(
            plain(&lines.1),
            format!("Attribute Max Health for entity Player has no modifier {uuid}")
        );
        assert_eq!(lines.0, 0);
    }

    #[test]
    fn attribute_mob_effets_et_attribut_absent() {
        let mut app = app_with_zombie();
        let target = "@e[type=minecraft:zombie,limit=1]";
        // Zombie : MAX_HEALTH 20, FOLLOW_RANGE 35, ATTACK_DAMAGE 3, ARMOR 2.
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.follow_range get"),
        );
        assert_eq!(
            plain(&lines.1),
            "Value of attribute Mob Follow Range for entity Zombie is 35.0"
        );
        assert_eq!(lines.0, 35);
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.attack_damage get"),
        );
        assert_eq!(
            plain(&lines.1),
            "Value of attribute Attack Damage for entity Zombie is 3.0"
        );
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.armor get"),
        );
        assert_eq!(
            plain(&lines.1),
            "Value of attribute Armor for entity Zombie is 2.0"
        );

        // base set vitesse + effet Speed I : 0.5 × 1.2 = 0.6.
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.movement_speed base set 0.5"),
        );
        assert_eq!(lines.0, 1);
        assert!((app.mobs[0].movement_speed() - 0.5).abs() < 1e-6);
        app.mobs[0].effects.add(crate::entity::effect::ActiveEffect {
            id: "minecraft:speed".to_string(),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!((app.mobs[0].movement_speed() - 0.6).abs() < 1e-5);
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.movement_speed get"),
        );
        assert!(
            plain(&lines.1).starts_with("Value of attribute Speed for entity Zombie is 0.6"),
            "{}",
            plain(&lines.1)
        );

        // max_health : base 40 + modificateur MULTIPLY_BASE 0.25 → 50.
        run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.max_health base set 40"),
        );
        assert_eq!(app.mobs[0].max_health(), 40.0);
        let uuid = "11111111-2222-4333-8444-555555555555";
        run_command_outcome(
            &mut app,
            &format!(
                "/attribute {target} minecraft:generic.max_health modifier add {uuid} test 0.25 multiply_base"
            ),
        );
        assert_eq!(app.mobs[0].max_health(), 50.0);
        assert_eq!(
            app.mobs[0].attributes.value_or(Attribute::MaxHealth, 20.0),
            50.0
        );

        // Attribut absent pour un mob : Luck.
        let lines = run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.luck get"),
        );
        assert_eq!(
            plain(&lines.1),
            "Entity Zombie has no attribute Luck"
        );
        assert_eq!(lines.0, 0);

        // UUID invalide : `argument.uuid.invalid`.
        let lines = run_command_outcome(
            &mut app,
            &format!(
                "/attribute {target} minecraft:generic.max_health modifier remove pas-un-uuid"
            ),
        );
        assert_eq!(plain(&lines.1), "Invalid UUID");
    }

    #[test]
    fn attribute_suggestions_et_entites_non_vivantes() {
        let (_, attrs) = suggestions_for_input("/attribute @s minecraft:generic.ma");
        assert_eq!(attrs, vec!["minecraft:generic.max_health".to_string()]);
        let (_, attrs) = suggestions_for_input("/attribute @s minecraft:horse.");
        assert_eq!(attrs, vec!["minecraft:horse.jump_strength".to_string()]);

        let mut app = app_with_zombie();
        // Un wagonnet n'est pas une entité vivante.
        app.worlds.minecarts.push(crate::world::vehicle::Minecart::new(
            crate::world::vehicle::MinecartKind::Chest,
            Vector3::new(0.0, 100.0, 0.0),
        ));
        let lines = run_command_outcome(
            &mut app,
            "/attribute @e[type=minecraft:chest_minecart,limit=1] minecraft:generic.max_health get",
        );
        assert!(
            plain(&lines.1).contains("is not a valid entity for this command"),
            "{}",
            plain(&lines.1)
        );
    }

    #[test]
    fn attribute_modificateur_et_base_persistes_natif_et_java() {
        let mut app = app_with_zombie();
        let target = "@e[type=minecraft:zombie,limit=1]";
        let uuid = "22222222-3333-4444-8555-666666666666";
        run_command_outcome(
            &mut app,
            &format!("/attribute {target} minecraft:generic.max_health base set 30"),
        );
        run_command_outcome(
            &mut app,
            &format!(
                "/attribute {target} minecraft:generic.follow_range modifier add {uuid} fueite 0.5 multiply"
            ),
        );
        let mob = &app.mobs[0];

        // Sauvegarde native `SavedMob` JSON.
        let saved = crate::saves::SavedMob::from_mob(mob);
        assert!(saved.attributes_nbt.is_some());
        let json = serde_json::to_string(&saved).unwrap();
        let parsed: crate::saves::SavedMob = serde_json::from_str(&json).unwrap();
        let mut rng = 7u32;
        let back = parsed.to_mob(&mut rng).unwrap();
        assert_eq!(back.max_health(), 30.0);
        assert_eq!(back.attribute_base(Attribute::MaxHealth), Some(30.0));
        assert!((back.follow_range() - 35.0 * 1.5).abs() < 1e-5);
        let parsed_uuid = crate::entity::attributes::parse_uuid(uuid).unwrap();
        assert_eq!(
            back.attributes.modifier_value(Attribute::FollowRange, parsed_uuid),
            Some(0.5)
        );

        // Ancien fichier sans `attributes_nbt` : valeurs par défaut.
        let old: crate::saves::SavedMob = serde_json::from_str("{}").unwrap();
        assert!(old.attributes_nbt.is_none());

        // NBT Java : `Attributes` écrit et relu par `apply_variant_nbt`.
        let nbt = crate::world::java_entity::mob_entity_nbt(None, [1, 2, 3, 4], mob);
        assert!(nbt.get("Attributes").and_then(|t| t.as_list()).is_some());
        let mut imported = Mob::new(MobKind::Zombie, Vector3::new(0.0, 100.0, 0.0), &mut rng);
        crate::world::java_entity::apply_variant_nbt(&nbt, &mut imported);
        assert_eq!(imported.max_health(), 30.0);
        assert_eq!(
            imported.attributes.modifier_value(Attribute::FollowRange, parsed_uuid),
            Some(0.5)
        );

        // Attribut inconnu ou non possédé dans le NBT : ignoré.
        let stray = mc_anvil::nbt::Tag::List {
            elem_type: 10,
            items: vec![mc_anvil::nbt::Tag::Compound(vec![
                (
                    "Name".to_string(),
                    mc_anvil::nbt::Tag::String("minecraft:generic.luck".into()),
                ),
                ("Base".to_string(), mc_anvil::nbt::Tag::Double(5.0)),
            ])],
        };
        let mut cow = Mob::new(MobKind::Cow, Vector3::new(0.0, 100.0, 0.0), &mut rng);
        cow.load_attributes_nbt(&stray);
        assert!(!cow.has_attribute(Attribute::Luck));
        assert!(!cow.attributes.has_instance(Attribute::Luck));
    }

    /// `sendCommandFeedback=false` supprime le retour de succès
    /// (`sendSuccess`) mais pas les erreurs ni les `sendSystemMessage` directs
    /// (`/say`) ; `commandBlockOutput` et `trackOutput` pilotent la sortie
    /// chat et `last_output` des blocs de commande.
    #[test]
    fn send_command_feedback_et_command_block_output() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = App::new();
        app.audio = None;
        app.game_rules.set("sendCommandFeedback", 0);
        let (count, lines) = run_command_outcome(&mut app, "/time set day");
        assert!(count > 0, "la commande réussit toujours");
        assert!(lines.is_empty(), "sendSuccess filtré par sendCommandFeedback=false");
        let (_, say) = run_command_outcome(&mut app, "/say bonjour");
        assert!(
            say.iter().any(|l| l.text.contains("bonjour")),
            "/say passe par sendSystemMessage, non filtré"
        );
        // Erreur de syntaxe : toujours affichée (acceptsFailure = true).
        let (_, syntax) = run_command_outcome(&mut app, "/time set");
        assert!(!syntax.is_empty(), "erreur affichée malgré le filtre");
        app.game_rules.set("sendCommandFeedback", 1);
        let (_, lines) = run_command_outcome(&mut app, "/time set day");
        assert!(!lines.is_empty(), "retour restauré");

        // Bloc de commande : `last_output` et sortie admin dans le chat.
        let pos = (4, 100, 4);
        {
            let mut world = app.world.lock().unwrap();
            world.command_blocks.register(
                pos,
                crate::world::command_block::CommandBlockData::default(),
            );
        }
        let pending = || {
            vec![crate::world::command_block::PendingCommand {
                source: crate::world::command_block::CommandSource::CommandBlock(pos),
                command: "/say bonjour".to_string(),
                function_call: 0,
                function_depth: 0,
            }]
        };
        app.chat_messages.clear();
        app.execute_pending_batch(pending());
        assert!(app
            .chat_messages
            .lines()
            .iter()
            .any(|l| l.text.contains("[@: ") && l.text.contains("bonjour")));
        assert!(
            app.world
                .lock()
                .unwrap()
                .command_blocks
                .get(&pos)
                .and_then(|d| d.last_output.clone())
                .is_some_and(|o| o.contains("bonjour")),
            "last_output enregistré"
        );
        // `commandBlockOutput=false` : pas de ligne admin, last_output conservé.
        app.game_rules.set("commandBlockOutput", 0);
        app.chat_messages.clear();
        app.execute_pending_batch(pending());
        assert!(app.chat_messages.lines().is_empty(), "commandBlockOutput=false");
        assert!(app
            .world
            .lock()
            .unwrap()
            .command_blocks
            .get(&pos)
            .and_then(|d| d.last_output.clone())
            .is_some());
        // `sendCommandFeedback=false` : ni chat admin ni last_output.
        app.game_rules.set("sendCommandFeedback", 0);
        app.chat_messages.clear();
        {
            let mut world = app.world.lock().unwrap();
            world.command_blocks.set_last_output(pos, Some("ancien".into()));
            world.command_blocks.begin_command(pos);
        }
        app.execute_pending_batch(pending());
        assert!(app.chat_messages.lines().is_empty());
        assert_eq!(
            app.world
                .lock()
                .unwrap()
                .command_blocks
                .get(&pos)
                .and_then(|d| d.last_output.clone()),
            None,
            "last_output effacé par begin_command et non réécrit"
        );
    }
    fn test_app() -> App {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let mut app = App::new();
        app.audio = None;
        app.player = Some(PlayerPhysics::new(Point3::new(8.5, 100.0, 8.5)));
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(0, 0);
        }
        app
    }

    fn text(lines: &[crate::chatscreen::ChatLine]) -> String {
        plain(lines)
    }

    /// `/raid` : création, doublon à proximité, `setomen`, `check`, `glow`,
    /// `sound local`, `stop`, restrictions spectateur/règles ; `spawnleader`.
    #[test]
    fn commande_raid_et_cycle_complet() {
        let mut app = test_app();
        app.worlds.difficulty = 2; // Normal
        // `spawnleader` : pillard capitaine avec bannière funeste.
        let lines = run_command(&mut app, "/raid spawnleader");
        assert!(text(&lines).contains("Spawned a raid captain"));
        assert_eq!(app.mobs.len(), 1);
        let leader = &app.mobs[0];
        assert_eq!(leader.kind, crate::entity::registry::MobKind::Pillager);
        assert!(leader.patrol_leader);
        assert!(leader.head_is_ominous_banner());

        let lines = run_command(&mut app, "/raid start 3");
        assert!(
            text(&lines).contains("Created a raid in your local village"),
            "{}",
            text(&lines)
        );
        let center = app
            .worlds
            .raids
            .raids()
            .values()
            .next()
            .expect("raid créé")
            .center;
        assert_eq!(center.x, 8);
        assert_eq!(center.z, 8);
        let raid = app.worlds.raids.raid_at(center).unwrap();
        assert_eq!(raid.bad_omen_level(), 3);
        assert_eq!(raid.pre_raid_ticks(), crate::world::raid::PRE_RAID_TICKS);
        assert!(app
            .worlds
            .raid_events
            .iter()
            .any(|e| matches!(e, crate::RaidEvent::Started { level: 3, .. })));

        // Un raid actif dans 96 blocs bloque `start`.
        let lines = run_command(&mut app, "/raid start 1");
        assert!(text(&lines).contains("Raid already started close by"));

        // `check` : deux lignes de succès (groupes, niveau, mobs, santé).
        let lines = run_command(&mut app, "/raid check");
        let out = text(&lines);
        assert!(out.contains("Found a started raid!"), "{out}");
        assert!(out.contains("Num groups spawned: 0 Bad omen level: 3"), "{out}");
        assert!(out.contains("Num mobs: 0"), "{out}");
        assert!(out.contains("Raid health: 0 / 0"), "{out}");

        // Un raider associé au raid reçoit `Glowing` 1000 ticks amp. 1.
        {
            let mut mob = Mob::new(
                MobKind::Pillager,
                Vector3::new(8.0, 100.0, 8.0),
                &mut app.rng,
            );
            mob.raid = true;
            mob.raid_active = true;
            mob.raid_center = Some([center.x, center.y, center.z]);
            app.mobs.push(mob);
        }
        let lines = run_command(&mut app, "/raid glow");
        assert!(lines.is_empty());
        let glowing = app
            .mobs
            .iter()
            .find(|m| m.raid)
            .and_then(|m| m.effects.get(crate::entity::effect::GLOWING_EFFECT))
            .expect("Glowing appliqué");
        assert_eq!(glowing.amplifier, 1);
        assert_eq!(glowing.duration, 1000);

        // `setomen` : borne à 5, met à jour le niveau.
        let lines = run_command(&mut app, "/raid setomen 5");
        assert!(text(&lines).contains("Changed village's bad omen level from 3 to 5"));
        assert_eq!(app.worlds.raids.raid_at(center).unwrap().bad_omen_level(), 5);
        let lines = run_command(&mut app, "/raid setomen 6");
        assert!(text(&lines).contains("Sorry, the max bad omen level you can set is 5"));
        assert_eq!(app.worlds.raids.raid_at(center).unwrap().bad_omen_level(), 5);

        // `sound local` : toujours 1, sans erreur même sans moteur audio.
        let (count, _) = run_command_outcome(&mut app, "/raid sound \"local\"");
        assert_eq!(count, 1);
        let (count, _) = run_command_outcome(&mut app, "/raid sound \"other\"");
        assert_eq!(count, 1);

        // `stop` : arrête le raid ; un second `stop` échoue.
        let lines = run_command(&mut app, "/raid stop");
        assert!(text(&lines).contains("Stopped raid"));
        assert!(app
            .worlds
            .raids
            .raid_at(center)
            .is_some_and(|r| r.is_stopped()));
        let lines = run_command(&mut app, "/raid stop");
        assert!(text(&lines).contains("No raid here"));
        let lines = run_command(&mut app, "/raid check");
        assert!(text(&lines).contains("Found no started raids"));
        let lines = run_command(&mut app, "/raid setomen 2");
        assert!(text(&lines).contains("No raid found here"));

        // Spectateur et `disableRaids` : création refusée.
        app.worlds.raids = Default::default();
        run_command(&mut app, "/gamemode spectator");
        let lines = run_command(&mut app, "/raid start 2");
        assert!(text(&lines).contains("Failed to create a raid in your local village"));
        run_command(&mut app, "/gamemode survival");
        app.game_rules.set("disableRaids", 1);
        let lines = run_command(&mut app, "/raid start 2");
        assert!(text(&lines).contains("Failed to create a raid in your local village"));
        app.game_rules.set("disableRaids", 0);
        let lines = run_command(&mut app, "/raid start 0");
        assert!(text(&lines).contains("Failed to create a raid in your local village"));
    }

    /// `/save-all [flush]`, `/save-off` / `/save-on` : messages Vanilla et
    /// bascule de `noSave`.
    #[test]
    fn commandes_sauvegarde_save_all_off_on() {
        let mut app = test_app();
        assert!(!app.no_save);
        let lines = run_command(&mut app, "/save-all");
        let out = text(&lines);
        assert!(out.contains("Saving the game (this may take a moment!)"), "{out}");
        assert!(out.contains("Saved the game"), "{out}");
        let (count, lines) = run_command_outcome(&mut app, "/save-all flush");
        assert_eq!(count, 1);
        assert!(text(&lines).contains("Saved the game"));
        assert!(!app.no_save, "save-all ne modifie pas noSave");

        let lines = run_command(&mut app, "/save-on");
        assert!(text(&lines).contains("Saving is already turned on"));
        let lines = run_command(&mut app, "/save-off");
        assert!(text(&lines).contains("Automatic saving is now disabled"));
        assert!(app.no_save);
        let lines = run_command(&mut app, "/save-off");
        assert!(text(&lines).contains("Saving is already turned off"));
        let lines = run_command(&mut app, "/save-on");
        assert!(text(&lines).contains("Automatic saving is now enabled"));
        assert!(!app.no_save);
    }

    /// `/teammsg <message>` : erreur hors équipe, envoi `chat.type.team.sent`
    /// en équipe ; alias `/tm`.
    #[test]
    fn commande_teammsg_et_alias_tm() {
        let mut app = test_app();
        let lines = run_command(&mut app, "/teammsg bonjour");
        assert!(text(&lines).contains("You must be on a team to message your team"));
        run_command(&mut app, "/team add blue");
        run_command(&mut app, "/team join blue Player");
        let lines = run_command(&mut app, "/teammsg bonjour l'equipe");
        assert_eq!(text(&lines), "-> [blue] <Player> bonjour l'equipe");
        let lines = run_command(&mut app, "/tm salut");
        assert_eq!(text(&lines), "-> [blue] <Player> salut");
    }

    /// Modificateurs d'item étendus : `set_lore`, `set_damage`,
    /// `set_enchantments`, `enchant_randomly`, `enchant_with_levels`,
    /// `set_potion` et `set_nbt`.
    #[test]
    fn item_modifiers_lore_degats_enchantements_potion_nbt() {
        let mut app = test_app();
        {
            let mut world = app.world.lock().unwrap();
            world.data_packs.item_modifiers.insert(
                "test:lore".to_string(),
                serde_json::json!({
                    "function": "minecraft:set_lore",
                    "lore": [{"text": "Ligne A"}, {"text": "Ligne B"}]
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:lore_add".to_string(),
                serde_json::json!({
                    "function": "minecraft:set_lore",
                    "replace": false,
                    "lore": [{"text": "Ligne C"}]
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:damage".to_string(),
                serde_json::json!({"function": "minecraft:set_damage", "damage": 0.25}),
            );
            world.data_packs.item_modifiers.insert(
                "test:ench".to_string(),
                serde_json::json!({
                    "function": "minecraft:set_enchantments",
                    "enchantments": {"minecraft:sharpness": 3}
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:random".to_string(),
                serde_json::json!({
                    "function": "minecraft:enchant_randomly",
                    "enchantments": ["minecraft:mending"]
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:levels".to_string(),
                serde_json::json!({
                    "function": "minecraft:enchant_with_levels",
                    "levels": 30
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:potion".to_string(),
                serde_json::json!({
                    "function": "minecraft:set_potion",
                    "id": "minecraft:swiftness"
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:nbt".to_string(),
                serde_json::json!({
                    "function": "minecraft:set_nbt",
                    "nbt": "{display:{Name:'{\"text\":\"Arme NBT\"}'},Unbreakable:1b}"
                }),
            );
        }
        run_command(
            &mut app,
            "/item replace entity @s weapon.mainhand with diamond_sword",
        );
        run_command(&mut app, "/item modify entity @s weapon.mainhand test:lore");
        run_command(&mut app, "/item modify entity @s weapon.mainhand test:lore_add");
        let slot = app.inventory.selected_slot();
        let meta = app.inventory.meta(slot).cloned().expect("métadonnées de lore");
        assert_eq!(meta.lore, vec!["Ligne A", "Ligne B", "Ligne C"]);

        run_command(&mut app, "/item modify entity @s weapon.mainhand test:damage");
        let max = app.inventory.slots[slot].max_damage() as f32;
        let damage = app.inventory.slots[slot].damage;
        assert_eq!(damage, (0.75 * max).floor() as u16);
        assert_eq!(app.inventory.meta(slot).unwrap().damage, damage as i32);

        run_command(&mut app, "/item modify entity @s weapon.mainhand test:ench");
        run_command(&mut app, "/item modify entity @s weapon.mainhand test:random");
        let meta = app.inventory.meta(slot).unwrap();
        assert_eq!(meta.level("sharpness"), 3);
        assert_eq!(meta.level("mending"), 1);

        // `set_nbt` fusionne les champs connus (nom + incassable) sans perdre
        // les enchantements déjà présents.
        run_command(&mut app, "/item modify entity @s weapon.mainhand test:nbt");
        let meta = app.inventory.meta(slot).unwrap();
        assert_eq!(meta.custom_name.as_deref(), Some("Arme NBT"));
        assert!(meta.unbreakable);
        assert_eq!(meta.level("sharpness"), 3);

        // Livre : `set_enchantments` transforme `book` en `enchanted_book`.
        run_command(&mut app, "/item replace entity @s hotbar.1 with book");
        run_command(&mut app, "/item modify entity @s hotbar.1 test:ench");
        assert_eq!(
            crate::minecraft_data::item_name_by_id(app.inventory.slots[1].id as u32),
            Some("enchanted_book")
        );
        assert_eq!(app.inventory.meta(1).unwrap().level("sharpness"), 3);

        // `enchant_with_levels` sur un livre enchanté ajoute au moins un
        // enchantement ; `set_potion` pose l'identifiant court.
        run_command(&mut app, "/item replace entity @s hotbar.1 with potion");
        run_command(&mut app, "/item modify entity @s hotbar.1 test:potion");
        assert_eq!(app.inventory.meta(1).unwrap().potion.as_deref(), Some("swiftness"));
        run_command(&mut app, "/item replace entity @s hotbar.2 with diamond_chestplate");
        run_command(&mut app, "/item modify entity @s hotbar.2 test:levels");
        assert!(!app.inventory.meta(2).unwrap().enchantments.is_empty());
        crate::world::block_entity::clear_registry();
    }

    /// `/item` : `limit_count` (`IntRange` scalaire / min / max) et `copy_name`
    /// (`source: this` sur un mob nommé).
    #[test]
    fn item_modifiers_limit_count_et_copy_name() {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;

        let mut app = test_app();
        {
            let mut world = app.world.lock().unwrap();
            world.data_packs.item_modifiers.insert(
                "test:limit5".to_string(),
                serde_json::json!({"function": "minecraft:limit_count", "limit": 5}),
            );
            world.data_packs.item_modifiers.insert(
                "test:limit2_3".to_string(),
                serde_json::json!({
                    "function": "minecraft:limit_count",
                    "limit": {"min": 2, "max": 3}
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:limit_min10".to_string(),
                serde_json::json!({
                    "function": "minecraft:limit_count",
                    "limit": {"min": 10}
                }),
            );
            world.data_packs.item_modifiers.insert(
                "test:copy_name".to_string(),
                serde_json::json!({"function": "minecraft:copy_name", "source": "this"}),
            );
        }

        run_command(&mut app, "/item replace entity @s hotbar.0 with stone 1");
        run_command(&mut app, "/item modify entity @s hotbar.0 test:limit5");
        assert_eq!(app.inventory.slots[0].count, 5);

        run_command(&mut app, "/item replace entity @s hotbar.0 with stone 1");
        run_command(&mut app, "/item modify entity @s hotbar.0 test:limit2_3");
        assert_eq!(app.inventory.slots[0].count, 2, "min 2 relève la pile de 1");

        run_command(&mut app, "/item modify entity @s hotbar.0 test:limit_min10");
        assert_eq!(app.inventory.slots[0].count, 10);

        // `copy_name` sur un mob nommé : le nom personnalisé suit dans l'item.
        let mut rng = 11u32;
        let mut zombie = Mob::new(MobKind::Zombie, Vector3::new(3.5, 100.0, 8.5), &mut rng);
        zombie.set_custom_name(Some("Boss".to_string()));
        app.mobs.push(zombie);
        run_command(
            &mut app,
            "/execute as @e[type=zombie] run item replace entity @s weapon.mainhand with stick",
        );
        run_command(
            &mut app,
            "/execute as @e[type=zombie] run item modify entity @s weapon.mainhand test:copy_name",
        );
        assert_eq!(
            app.mobs[0]
                .equipment
                .main_hand
                .meta
                .as_ref()
                .and_then(|m| m.custom_name.as_deref()),
            Some("Boss")
        );

        // Sans nom personnalisé : la pile est inchangée (aucun nom inventé).
        let mut rng = 12u32;
        let mut skeleton = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 100.0, 8.5), &mut rng);
        skeleton.set_custom_name(None);
        app.mobs.push(skeleton);
        run_command(
            &mut app,
            "/execute as @e[type=skeleton] run item replace entity @s weapon.mainhand with stick",
        );
        run_command(
            &mut app,
            "/execute as @e[type=skeleton] run item modify entity @s weapon.mainhand test:copy_name",
        );
        assert!(app.mobs[1].equipment.main_hand.meta.is_none());
        crate::world::block_entity::clear_registry();
    }
}
