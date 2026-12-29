## [Unreleased]

### Gameplay/IA : dauphin (`Dolphin.java`) — humidité, apnée, saut, nage avec le joueur, trésor et poisson
- **`entity/mob.rs`** : nouvel état `DolphinState` (`Moistness` 2400,
  `GotFish`, `TreasurePosX/Y/Z`, `airSupply` 4800, saut, nage avec le joueur,
  cooldown). Tick dédié avant/après physique :
  · `Dolphin.tick` : humidité restaurée à 2400 dans l'eau/la pluie, −1/tick
    hors eau, 1 dégât `dry_out` par tick à ≤ 0, saut de plage (`yd +0,5`,
    dérive ±0,2, lacet aléatoire, `onGround=false`) ;
  · `BreathAirGoal` 0 (sous 140 d'apnée, recherche de poche d'air `x ±1`,
    `y..y+8`, `z ±1`) et `TryFindWaterGoal` 0 (au sol hors eau, eau à ±2) ;
  · `DolphinSwimToTreasureGoal` 1 : après un poisson, localisation de la
    structure `#dolphin_located` la plus proche (`shipwreck`/`ocean_ruin`,
    rayon 50 chunks via `map::find_nearest_mapped_structure_radius`), nage
    vers le trésor (vitesse 1,3, `DefaultRandomPos.getPosTowards` avec repli
    8×4 puis 8×5), particules `HAPPY_VILLAGER` (événement 38), arrêt à < 4
    blocs / blocage / apnée < 100 ;
  · `DolphinSwimWithPlayerGoal` 2 : joueur nageant à ≤ 10 blocs → suit à
    < 2,5 blocs et demande `DOLPHINS_GRACE` 100 ticks (start + 1 tick sur 6) ;
  · `DolphinJumpGoal` 5 : tirage 1/5, vérification eau+air des étapes
    `{0,1,4,5,6,7}`, impulsion `(±0,6 ; +0,7 ; ±0,6)`, tangage et son
    `entity.dolphin.jump` au franchissement ;
  · `DolphinState` branché dans `Mob::new`/`tick_ctx` et
    `Goal::MeleeAttack` 6 ajouté à la table `DOLPHIN`.
- **`entity/breeding.rs`** : interaction `Dolphin.mobInteract` (poissons
  `#fishes` : 6 items) → son `entity.dolphin.eat`, `GotFish=true`,
  consommation hors créatif.
- **`app/mobs.rs`** : `take_pending_player_dolphins_grace` → ajout de
  `DOLPHINS_GRACE` (100 ticks) aux effets du joueur ; particule
  `MobParticleKind::HappyVillager`.
- **`saves.rs` / `world/java_entity.rs`** : persistance `Moistness`,
  `GotFish`, `TreasurePosX/Y/Z` (JSON natif + NBT Java).
- Écarts documentés : `PlayWithItemsGoal`/`FollowBoatGoal` non portés ;
  `dry_out` via `DamageKind::Generic` ; physique de nage commune du moteur.
- **Tests** : `dauphin_humidite_secheresse_et_saut_de_plage`,
  `dauphin_nage_avec_le_joueur_et_grace`,
  `dauphin_mange_un_poisson_et_got_fish`, `dauphin_saute_hors_de_l_eau`,
  `app_dauphin_accorde_dolphins_grace`,
  `dauphin_moistness_gotfish_et_tresor_java_roundtrip`,
  `dauphin_etat_roundtrip_natif` verts.

